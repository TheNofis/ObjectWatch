use super::Target;
use anyhow::{Context, Result, ensure};

impl Target {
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
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::{Location, s3::Tags};
    use aws_sdk_s3::types::{StorageClass, Tier};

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
