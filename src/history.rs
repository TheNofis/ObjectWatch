use crate::{
    inspect::Target,
    storage::{Entry, Kind, Location, copy_source, validate_name},
    transfer::Transfer,
};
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

    pub async fn set_versioning(&self, status: BucketVersioningStatus) -> Result<()> {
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

    pub fn download_version(&self, record: &Record, dest: &std::path::Path) -> Result<Transfer> {
        let RecordKind::Version(size) = record.kind else {
            anyhow::bail!("Choose an object version")
        };
        ensure!(dest.is_absolute(), "Enter an absolute file path");
        let parent = dest.parent().context("Choose a destination folder")?;
        let name = dest
            .file_name()
            .and_then(|v| v.to_str())
            .context("Choose a destination filename")?;
        validate_name(name)?;
        let key = record.key.rsplit('/').next().unwrap_or_default();
        validate_name(key)?;
        let prefix = &record.key[..record.key.len() - key.len()];
        let from = Location::S3(self.remote.clone(), self.bucket.clone(), prefix.into());
        let item = Entry {
            name: key.into(),
            size,
            kind: Kind::File,
            etag: record.etag.clone(),
            modified: None,
        };
        let mut job = Transfer::new(from, item, Location::Local(parent.into()));
        job.version = Some(record.id.clone());
        job.name = name.into();
        Ok(job)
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
            .set_copy_source_if_match(record.etag.clone())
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
                request = request.if_match(
                    record
                        .etag
                        .as_deref()
                        .context("No ETag for unversioned object")?,
                );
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
mod tests {
    use super::*;
    use crate::storage::Location;
    use aws_sdk_s3::primitives::ByteStream;

    #[test]
    fn version_copy_encodes_reserved_characters() {
        assert_eq!(
            copy_source("b", "one/雪 +?#%.txt", Some("v+/=")),
            "b/one/%E9%9B%AA%20%2B%3F%23%25.txt?versionId=v%2B%2F%3D"
        );
    }

    #[tokio::test]
    #[ignore = "requires the local S3 test server (see README)"]
    async fn restore_deleted_version_and_abort_upload() -> Result<()> {
        let root = crate::storage::test_root().await?;
        let bucket = format!("ow-history-{}", uuid::Uuid::new_v4());
        root.create(&bucket).await?;
        let Location::S3(remote, ..) = root else {
            unreachable!()
        };
        let client = &remote.client;
        let key = "folder/café 1.txt";
        let target = Target {
            remote: remote.clone(),
            bucket: bucket.clone(),
            key: key.into(),
        };
        assert!(target.versioning().await?.is_none());
        target
            .set_versioning(BucketVersioningStatus::Enabled)
            .await?;
        for data in ["first", "second"] {
            client
                .put_object()
                .bucket(&bucket)
                .key(key)
                .body(ByteStream::from_static(data.as_bytes()))
                .send()
                .await?;
        }
        client
            .delete_object()
            .bucket(&bucket)
            .key(key)
            .send()
            .await?;
        let page = target.versions(None).await?;
        assert_eq!(page.records.len(), 3);
        assert!(page.records[0].kind == RecordKind::DeleteMarker && page.records[0].latest);
        let old = page
            .records
            .iter()
            .find(|r| r.kind == RecordKind::Version(5))
            .unwrap();
        let dir = tempfile::tempdir()?;
        let dest = dir.path().join("previous.txt");
        assert!(target.download_version(&page.records[0], &dest).is_err());
        let download = target.download_version(old, &dest)?;
        download.run(&Default::default()).await?;
        assert_eq!(std::fs::read(&dest)?, b"first");
        assert_eq!(target.versions(None).await?.records.len(), 3);
        target.restore_version(old).await?;
        let body = client
            .get_object()
            .bucket(&bucket)
            .key(key)
            .send()
            .await?
            .body
            .collect()
            .await?
            .into_bytes();
        assert_eq!(body.as_ref(), b"first");
        for r in target.versions(None).await?.records {
            target.remove_record(&r).await?;
        }
        assert!(target.versions(None).await?.records.is_empty());
        client
            .create_multipart_upload()
            .bucket(&bucket)
            .key(key)
            .send()
            .await?;
        let uploads = target.uploads(None).await?;
        assert_eq!(uploads.records.len(), 1);
        target.remove_record(&uploads.records[0]).await?;
        assert!(target.uploads(None).await?.records.is_empty());
        target
            .set_versioning(BucketVersioningStatus::Suspended)
            .await?;
        assert!(target.restore_version(old).await.is_err());
        client.delete_bucket().bucket(bucket).send().await?;
        Ok(())
    }
}
