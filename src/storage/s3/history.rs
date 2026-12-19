use super::{Target, checked_etag, copy_source, data_request};
use anyhow::{Context, Result, ensure};
use aws_sdk_s3::types::{BucketVersioningStatus, VersioningConfiguration};

pub type Cursor = (String, Option<String>);

#[derive(Clone, Copy, PartialEq)]
pub enum RecordKind {
    Version(u64),
    DeleteMarker,
    Upload,
}

#[derive(Clone)]
pub struct Record {
    pub key: String,
    pub id: String,
    pub modified: String,
    pub latest: bool,
    pub etag: Option<String>,
    pub kind: RecordKind,
}

pub struct Page {
    pub records: Vec<Record>,
    pub next: Option<Cursor>,
}

impl Target {
    pub async fn versioning(&self) -> Result<Option<BucketVersioningStatus>> {
        Ok(self
            .remote
            .client
            .get_bucket_versioning()
            .bucket(&self.bucket)
            .send()
            .await?
            .status)
    }

    pub async fn set_versioning(
        &self,
        before: Option<BucketVersioningStatus>,
        status: BucketVersioningStatus,
    ) -> Result<()> {
        ensure!(
            self.versioning().await? == before,
            "Versioning changed. Check the bucket again."
        );
        self.remote
            .client
            .put_bucket_versioning()
            .bucket(&self.bucket)
            .versioning_configuration(VersioningConfiguration::builder().status(status).build())
            .send()
            .await?;
        Ok(())
    }

    pub async fn versions(&self, cursor: Option<Cursor>) -> Result<Page> {
        let (key, version) = cursor.unzip();
        let data = self
            .remote
            .client
            .list_object_versions()
            .bucket(&self.bucket)
            .prefix(&self.key)
            .max_keys(50)
            .set_key_marker(key)
            .set_version_id_marker(version.flatten())
            .send()
            .await?;
        let mut records = vec![];
        for v in data.versions() {
            let key = v.key().context("Missing version key")?;
            if self.key.is_empty() || self.key == key {
                records.push(Record {
                    key: key.into(),
                    id: v.version_id().context("Missing version ID")?.into(),
                    etag: v.e_tag().map(str::to_owned),
                    latest: v.is_latest().unwrap_or_default(),
                    modified: v
                        .last_modified()
                        .map(ToString::to_string)
                        .unwrap_or_default(),
                    kind: RecordKind::Version(v.size().unwrap_or_default().max(0) as u64),
                });
            }
        }
        for marker in data.delete_markers() {
            let key = marker.key().context("Missing marker key")?;
            if self.key.is_empty() || self.key == key {
                records.push(Record {
                    key: key.into(),
                    id: marker.version_id().context("Missing marker ID")?.into(),
                    etag: None,
                    latest: marker.is_latest().unwrap_or_default(),
                    modified: marker
                        .last_modified()
                        .map(ToString::to_string)
                        .unwrap_or_default(),
                    kind: RecordKind::DeleteMarker,
                })
            }
        }
        records.sort_by(|a, b| {
            a.key
                .cmp(&b.key)
                .then(b.latest.cmp(&a.latest))
                .then(b.modified.cmp(&a.modified))
        });
        let next = if data.is_truncated() == Some(true) {
            let key = data
                .next_key_marker
                .context("Missing version pagination key")?;
            (self.key.is_empty() || self.key == key).then_some((key, data.next_version_id_marker))
        } else {
            None
        };
        Ok(Page { records, next })
    }

    pub async fn uploads(&self, cursor: Option<Cursor>) -> Result<Page> {
        let (key, upload) = cursor.unzip();
        let data = self
            .remote
            .client
            .list_multipart_uploads()
            .bucket(&self.bucket)
            .max_uploads(50)
            .set_key_marker(key)
            .set_upload_id_marker(upload.flatten())
            .send()
            .await?;
        let mut records = vec![];
        for item in data.uploads() {
            records.push(Record {
                key: item.key().context("Missing upload key")?.into(),
                id: item.upload_id().context("Missing upload ID")?.into(),
                modified: item
                    .initiated()
                    .map(ToString::to_string)
                    .unwrap_or_default(),
                etag: None,
                latest: false,
                kind: RecordKind::Upload,
            });
        }
        let next = if data.is_truncated() == Some(true) {
            Some((
                data.next_key_marker
                    .context("Missing upload pagination key")?,
                data.next_upload_id_marker,
            ))
        } else {
            None
        };
        Ok(Page { records, next })
    }

    pub async fn restore_version(&self, record: &Record) -> Result<()> {
        ensure!(
            matches!(record.kind, RecordKind::Version(_)) && !record.latest,
            "Choose a previous object version"
        );
        ensure!(
            self.versioning().await? == Some(BucketVersioningStatus::Enabled),
            "Enable versioning before restoring an object"
        );
        self.remote
            .client
            .copy_object()
            .bucket(&self.bucket)
            .key(&record.key)
            .copy_source(copy_source(&self.bucket, &record.key, Some(&record.id)))
            .copy_source_if_match(checked_etag(record.etag.as_deref())?)
            .customize()
            .config_override(data_request())
            .send()
            .await?;
        Ok(())
    }

    pub async fn remove_record(&self, record: &Record) -> Result<()> {
        let client = &self.remote.client;
        ensure!(!record.id.is_empty(), "Missing record ID");
        if record.kind == RecordKind::Upload {
            client
                .abort_multipart_upload()
                .bucket(&self.bucket)
                .key(&record.key)
                .upload_id(&record.id)
                .send()
                .await?;
        } else {
            let mut request = client.delete_object();
            if record.id == "null" && matches!(record.kind, RecordKind::Version(_)) {
                request = request.if_match(checked_etag(record.etag.as_deref())?);
            }
            request
                .bucket(&self.bucket)
                .key(&record.key)
                .version_id(&record.id)
                .send()
                .await?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
