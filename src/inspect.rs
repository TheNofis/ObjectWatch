use crate::storage::{Entry, Kind, Location, Remote, validate_name};
use anyhow::{Context, Result, ensure};
use aws_sdk_s3::{
    error::ProvideErrorMetadata,
    types::{
        ArchiveStatus, GlacierJobParameters, RestoreRequest, StorageClass, Tag, Tagging, Tier,
    },
};
use std::{collections::BTreeMap, sync::Arc};
use tokio::io::AsyncReadExt;

pub type Tags = BTreeMap<String, String>;

#[derive(Clone)]
pub struct Target {
    pub remote: Arc<Remote>,
    pub bucket: String,
    pub key: String,
}

#[derive(Clone, PartialEq)]
pub struct Archive {
    pub class: StorageClass,
    pub status: Option<ArchiveStatus>,
    pub size: u64,
    etag: String,
    version: Option<String>,
}

impl Archive {
    pub fn request(&self, days: i32, tier: Tier) -> Result<RestoreRequest> {
        if tier == Tier::Expedited {
            ensure!(
                self.class != StorageClass::DeepArchive
                    && self.status != Some(ArchiveStatus::DeepArchiveAccess),
                "Expedited retrieval is unavailable for Deep Archive"
            );
        }
        let temporary = self.class != StorageClass::IntelligentTiering;
        ensure!(!temporary || days > 0, "Enter a positive number of days");
        Ok(RestoreRequest::builder()
            .set_days(temporary.then_some(days))
            .glacier_job_parameters(GlacierJobParameters::builder().tier(tier).build()?)
            .build())
    }
}

impl Target {
    pub async fn archive(&self) -> Result<Archive> {
        let head = self
            .remote
            .client
            .head_object()
            .bucket(&self.bucket)
            .key(&self.key)
            .send()
            .await?;
        if let Some(state) = head.restore() {
            if state.contains("ongoing-request=\"true\"") {
                anyhow::bail!("Retrieval already in progress. Check Metadata for updates.")
            }
            anyhow::bail!("A restored copy is already available. {state}");
        }
        let class = head.storage_class.unwrap_or(StorageClass::Standard);
        ensure!(
            matches!(class, StorageClass::DeepArchive | StorageClass::Glacier)
                || (class == StorageClass::IntelligentTiering && head.archive_status.is_some()),
            "This object is not in an archive tier. You can download it directly."
        );
        Ok(Archive {
            class,
            status: head.archive_status,
            version: head.version_id,
            etag: head.e_tag.context("Missing archive ETag")?,
            size: head.content_length.unwrap_or_default().max(0) as u64,
        })
    }

    pub async fn retrieve(&self, before: &Archive, request: RestoreRequest) -> Result<()> {
        ensure!(
            self.archive().await? == *before,
            "The archive changed. Review it again."
        );
        self.remote
            .client
            .restore_object()
            .bucket(&self.bucket)
            .key(&self.key)
            .set_version_id(before.version.clone())
            .restore_request(request)
            .send()
            .await?;
        Ok(())
    }

    pub fn uri(&self) -> String {
        format!("s3://{}/{}", self.bucket, self.key)
    }

    pub async fn link(&self, expiry: Option<u64>, version: Option<String>) -> Result<String> {
        use aws_sdk_s3::presigning::PresigningConfig;
        use std::time::Duration;
        ensure!(!self.key.is_empty(), "Choose one remote file to share");
        let seconds = expiry.unwrap_or(60);
        ensure!(
            (1..=604800).contains(&seconds),
            "Choose a duration of at most 7 days"
        );
        let req = self
            .remote
            .client
            .get_object()
            .bucket(&self.bucket)
            .key(&self.key)
            .set_version_id(version.clone())
            .presigned(PresigningConfig::expires_in(Duration::from_secs(seconds))?)
            .await?;
        if expiry.is_some() {
            return Ok(req.uri().to_string());
        }
        // Keep the SDK's endpoint and path, discarding all signing parameters.
        let mut url = url::Url::parse(req.uri())?;
        url.set_query(None);
        if let Some(id) = version {
            url.query_pairs_mut().append_pair("versionId", &id);
        }
        Ok(url.into())
    }

    pub async fn metadata(&self) -> Result<Vec<(String, String)>> {
        let head = self
            .remote
            .client
            .head_object()
            .bucket(&self.bucket)
            .key(&self.key)
            .send()
            .await?;
        let mut fields = Vec::new();
        for (label, value) in [
            ("Content type", head.content_type()),
            (
                "Storage class",
                Some(head.storage_class().map_or("STANDARD", |s| s.as_str())),
            ),
            (
                "Encryption",
                head.server_side_encryption().map(|s| s.as_str()),
            ),
            ("KMS key", head.ssekms_key_id()),
            ("ETag", head.e_tag()),
            ("Version ID", head.version_id()),
            ("Cache control", head.cache_control()),
            ("Content encoding", head.content_encoding()),
            ("Disposition", head.content_disposition()),
            ("Language", head.content_language()),
            ("Expires", head.expires_string()),
            ("Website redirect", head.website_redirect_location()),
            ("Archive tier", head.archive_status().map(|s| s.as_str())),
            ("Archive restore", head.restore()),
            ("Replication", head.replication_status().map(|s| s.as_str())),
            ("Lock mode", head.object_lock_mode().map(|s| s.as_str())),
            (
                "Legal hold",
                head.object_lock_legal_hold_status().map(|s| s.as_str()),
            ),
        ] {
            if let Some(value) = value {
                fields.push((label.to_owned(), value.to_owned()));
            }
        }
        if let Some(until) = head.object_lock_retain_until_date() {
            fields.push(("Retain until".into(), until.to_string()));
        }
        if let Some(meta) = head.metadata {
            fields.extend(
                meta.into_iter()
                    .map(|(k, v)| (format!("x-amz-meta-{k}"), v)),
            );
        }
        Ok(fields)
    }

    pub async fn permissions(&self) -> Result<Vec<(String, String)>> {
        let client = &self.remote.client;
        let grants = if self.key.is_empty() {
            client
                .get_bucket_acl()
                .bucket(&self.bucket)
                .send()
                .await?
                .grants
        } else {
            client
                .get_object_acl()
                .bucket(&self.bucket)
                .key(&self.key)
                .send()
                .await?
                .grants
        };
        let mut rows = vec![];
        for grant in grants.unwrap_or_default() {
            let grantee = grant.grantee().context("Missing grantee")?;
            let label = grantee
                .uri()
                .or(grantee.id())
                .or(grantee.email_address())
                .or(grantee.display_name())
                .unwrap_or("Unknown");
            rows.push((
                grant
                    .permission()
                    .map_or("Unknown", |p| p.as_str())
                    .to_string(),
                label.to_string(),
            ));
        }
        Ok(rows)
    }

    pub async fn tags(&self) -> Result<Tags> {
        let client = &self.remote.client;
        let tags = if self.key.is_empty() {
            match client
                .get_bucket_tagging()
                .bucket(&self.bucket)
                .send()
                .await
            {
                Err(e) if e.as_service_error().and_then(|e| e.code()) == Some("NoSuchTagSet") => {
                    return Ok(Tags::new());
                }
                result => result?.tag_set,
            }
        } else {
            client
                .get_object_tagging()
                .bucket(&self.bucket)
                .key(&self.key)
                .send()
                .await?
                .tag_set
        };
        Ok(tags.into_iter().map(|t| (t.key, t.value)).collect())
    }

    pub async fn set_tags(&self, before: &Tags, after: Tags) -> Result<()> {
        ensure!(
            after.len() <= if self.key.is_empty() { 50 } else { 10 },
            "Too many tags"
        );
        ensure!(
            &self.tags().await? == before,
            "Tags changed since opening this dialog. Reopen it and try again."
        );
        let client = &self.remote.client;
        if after.is_empty() {
            if self.key.is_empty() {
                client
                    .delete_bucket_tagging()
                    .bucket(&self.bucket)
                    .send()
                    .await?;
            } else {
                client
                    .delete_object_tagging()
                    .bucket(&self.bucket)
                    .key(&self.key)
                    .send()
                    .await?;
            }
        } else {
            let mut tags = Tagging::builder();
            for (key, value) in after {
                ensure!(!key.is_empty(), "Tag keys cannot be empty");
                tags = tags.tag_set(Tag::builder().key(key).value(value).build()?);
            }
            if self.key.is_empty() {
                client
                    .put_bucket_tagging()
                    .bucket(&self.bucket)
                    .tagging(tags.build()?)
                    .send()
                    .await?;
            } else {
                client
                    .put_object_tagging()
                    .bucket(&self.bucket)
                    .key(&self.key)
                    .tagging(tags.build()?)
                    .send()
                    .await?;
            }
        }
        Ok(())
    }
}

pub const PREVIEW_LIMIT: u64 = 64 * 1024;

impl Location {
    pub fn object(&self, name: &str) -> Result<Target> {
        let Location::S3(remote, bucket, prefix) = self else {
            anyhow::bail!("Choose a remote file")
        };
        validate_name(name)?;
        ensure!(!bucket.is_empty(), "Choose a remote file");
        Ok(Target {
            remote: remote.clone(),
            bucket: bucket.clone(),
            key: format!("{prefix}{name}"),
        })
    }

    pub async fn preview(&self, item: &Entry) -> Result<String> {
        ensure!(item.kind == Kind::File, "Select a file");
        validate_name(&item.name)?;
        if item.size == 0 {
            return Ok(String::new());
        }
        let mut data = vec![];
        match self {
            Self::Files(server, dir) => {
                server.check(dir, item).await?;
                let mut file = server.open(dir, &item.name, false).await?;
                data.resize(item.size.min(PREVIEW_LIMIT) as usize, 0);
                let mut rest = &mut data[..];
                while !rest.is_empty() {
                    let n = file.read(rest).await?;
                    ensure!(n > 0, "Server file ended unexpectedly");
                    rest = &mut rest[n..];
                }
                if item.size <= PREVIEW_LIMIT {
                    file.finish().await?;
                }
            }
            Self::Local(dir) => {
                let path = dir.join(&item.name);
                ensure!(
                    tokio::fs::symlink_metadata(&path).await?.is_file(),
                    "Choose a regular file"
                );
                tokio::fs::File::open(path)
                    .await?
                    .take(PREVIEW_LIMIT)
                    .read_to_end(&mut data)
                    .await?;
            }
            Self::S3(remote, bucket, prefix) => {
                remote
                    .client
                    .get_object()
                    .bucket(bucket)
                    .key(format!("{prefix}{}", item.name))
                    .set_if_match(item.etag.clone())
                    .range(format!("bytes=0-{}", PREVIEW_LIMIT - 1))
                    .send()
                    .await?
                    .body
                    .into_async_read()
                    .take(PREVIEW_LIMIT)
                    .read_to_end(&mut data)
                    .await?;
            }
        }
        let content = match std::str::from_utf8(&data) {
            Ok(s) => s,
            Err(e) if e.error_len().is_none() && item.size > PREVIEW_LIMIT => {
                std::str::from_utf8(&data[..e.valid_up_to()])?
            }
            Err(_) => anyhow::bail!("Preview supports UTF-8 text files"),
        };
        ensure!(!content.contains('\0'), "Preview supports text files only");
        Ok(content.to_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn archive_retrieval_respects_tier_and_duration() -> Result<()> {
        let mut a = Archive {
            class: StorageClass::DeepArchive,
            status: None,
            size: 0,
            version: None,
            etag: "test".into(),
        };
        assert!(a.request(1, Tier::Expedited).is_err());
        assert!(a.request(-1, Tier::Standard).is_err());
        assert_eq!(a.request(3, Tier::Bulk)?.days, Some(3));
        a.class = StorageClass::IntelligentTiering;
        a.status = Some(ArchiveStatus::ArchiveAccess);
        assert!(a.request(2, Tier::Standard)?.days.is_none());
        Ok(())
    }

    #[tokio::test]
    async fn preview_stops_at_a_character_boundary_and_rejects_binary() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let local = Location::Local(temp.path().into());
        let file = temp.path().join("preview");
        let body = "a".repeat(PREVIEW_LIMIT as usize - 1);
        std::fs::write(&file, format!("{body}雪"))?;
        assert_eq!(local.preview(&local.list().await?[0]).await?, body);
        std::fs::write(&file, b"a\0b")?;
        assert!(local.preview(&local.list().await?[0]).await.is_err());
        Ok(())
    }

    #[tokio::test]
    #[ignore = "requires the local S3 test server (see README)"]
    async fn object_and_bucket_tags_permissions_and_metadata() -> Result<()> {
        let root = crate::storage::test_root().await?;
        let bucket = format!("ow-props-{}", uuid::Uuid::new_v4());
        root.create(&bucket).await?;
        let folder = root.child(&bucket)?;
        let Location::S3(remote, ..) = &folder else {
            unreachable!()
        };
        let mut target = Target {
            remote: remote.clone(),
            bucket: bucket.clone(),
            key: String::new(),
        };
        for key in ["", "café.txt"] {
            target.key = key.into();
            if !key.is_empty() {
                remote
                    .client
                    .put_object()
                    .bucket(&bucket)
                    .key(key)
                    .content_type("text/plain")
                    .metadata("author", "OW")
                    .body(aws_sdk_s3::primitives::ByteStream::from_static(b"preview"))
                    .send()
                    .await?;
                assert!(target.archive().await.is_err());
                let rows = target.metadata().await?;
                assert!(rows.contains(&("x-amz-meta-author".into(), "OW".into())));
                let item = folder.list().await?.remove(0);
                assert_eq!(folder.preview(&item).await?, "preview");
            }
            assert!(!target.permissions().await?.is_empty());
            let empty = Tags::new();
            let tags = Tags::from([("format".into(), "English".into())]);
            target.set_tags(&empty, tags.clone()).await?;
            assert_eq!(target.tags().await?, tags);
            assert!(target.set_tags(&empty, empty.clone()).await.is_err());
            target.set_tags(&tags, empty.clone()).await?;
            assert_eq!(target.tags().await?, empty);
        }
        if !crate::storage::minio_fixture() {
            remote
                .client
                .put_object()
                .bucket(&bucket)
                .key(&target.key)
                .storage_class(StorageClass::Glacier)
                .body(aws_sdk_s3::primitives::ByteStream::from_static(b"frozen"))
                .send()
                .await?;
            let a = target.archive().await?;
            assert_eq!(a.size, 6);
            target.retrieve(&a, a.request(3, Tier::Standard)?).await?;
            assert!(
                target
                    .metadata()
                    .await?
                    .iter()
                    .any(|(k, _)| k == "Archive restore")
            );
        }
        folder.remove(&folder.list().await?[0]).await?;
        remote.client.delete_bucket().bucket(bucket).send().await?;
        Ok(())
    }
}
