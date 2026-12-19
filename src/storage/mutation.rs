use super::{Location, s3::checked_etag};
use crate::model::{Entry, Kind, validate_name};
use anyhow::{Context, Result, ensure};
use aws_sdk_s3::types::{BucketLocationConstraint, CreateBucketConfiguration};

impl Location {
    pub async fn create(&self, name: &str) -> Result<()> {
        validate_name(name)?;
        match self {
            Self::Local(path) => tokio::fs::create_dir(path.join(name)).await?,
            Self::Files(server, path) => server.create(path, name).await?,
            Self::S3(r, b, _) if b.is_empty() => {
                let mut req = r.client.create_bucket().bucket(name);
                if let Some(region) = r.client.config().region()
                    && region.as_ref() != "us-east-1"
                    && region.as_ref() != "auto"
                {
                    req = req.create_bucket_configuration(
                        CreateBucketConfiguration::builder()
                            .location_constraint(BucketLocationConstraint::from(region.as_ref()))
                            .build(),
                    );
                }
                req.send().await?;
            }
            Self::S3(r, b, p) => {
                r.client
                    .put_object()
                    .bucket(b)
                    .key(format!("{p}{name}/"))
                    .if_none_match("*")
                    .send()
                    .await?;
            }
        }
        Ok(())
    }

    pub(crate) async fn check_folder(&self, name: &str) -> Result<()> {
        let exists = match self {
            Self::Local(path) => tokio::fs::symlink_metadata(path.join(name)).await?.is_dir(),
            Self::Files(server, dir) => server
                .entry(dir, name)
                .await?
                .is_some_and(|e| e.kind == Kind::Folder),
            Self::S3(r, bucket, prefix) => {
                r.client
                    .head_object()
                    .bucket(bucket)
                    .key(format!("{prefix}{name}/"))
                    .send()
                    .await?
                    .content_length()
                    == Some(0)
            }
        };
        ensure!(exists, "Destination folder changed. Source kept");
        Ok(())
    }

    pub(crate) async fn remove_empty(&self) -> Result<bool> {
        match self {
            Self::Local(path) => match tokio::fs::remove_dir(path).await {
                Err(e) if e.kind() == std::io::ErrorKind::DirectoryNotEmpty => return Ok(false),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => (),
                result => result?,
            },
            Self::Files(server, path) => return server.remove_empty(path).await,
            Self::S3(r, b, p) => {
                ensure!(
                    !b.is_empty() && !p.is_empty() && p.ends_with('/'),
                    "Choose a folder"
                );
                let page = r
                    .client
                    .list_objects_v2()
                    .bucket(b)
                    .prefix(p)
                    .max_keys(2)
                    .send()
                    .await?;
                if page.is_truncated() == Some(true) || page.contents().len() > 1 {
                    return Ok(false);
                }
                if let Some(marker) = page.contents().first() {
                    if marker.key() != Some(p.as_str()) || marker.size() != Some(0) {
                        return Ok(false);
                    }
                    r.client
                        .delete_object()
                        .bucket(b)
                        .key(p)
                        .if_match(checked_etag(marker.e_tag())?)
                        .send()
                        .await?;
                }
            }
        }
        Ok(true)
    }

    pub async fn remove(&self, item: &Entry) -> Result<()> {
        validate_name(&item.name)?;
        if let Self::Local(dir) = self {
            item.check_local(&tokio::fs::symlink_metadata(dir.join(&item.name)).await?)?;
        }
        if item.kind == Kind::Folder {
            if let Self::Files(server, dir) = self {
                server.check(dir, item).await?;
            }
            ensure!(
                self.child(&item.name)?.remove_empty().await?,
                "Folder is not empty"
            );
            return Ok(());
        }
        match self {
            Self::Files(server, path) => server.remove(path, item).await?,
            Self::Local(p) => tokio::fs::remove_file(p.join(&item.name)).await?,
            Self::S3(r, b, _) if item.kind == Kind::Bucket => {
                ensure!(b.is_empty(), "Choose a bucket from the bucket list");
                r.client.delete_bucket().bucket(&item.name).send().await?;
            }
            Self::S3(r, b, p) => {
                r.client
                    .delete_object()
                    .bucket(b)
                    .key(format!("{p}{}", item.name))
                    .if_match(checked_etag(item.etag.as_deref())?)
                    .send()
                    .await?;
            }
        }
        Ok(())
    }

    pub async fn rename(&self, item: &Entry, new_name: &str) -> Result<()> {
        validate_name(&item.name)?;
        validate_name(new_name)?;
        let dir = match self {
            Self::Files(server, path) => return server.rename(path, item, new_name).await,
            Self::Local(dir) => dir,
            Self::S3(..) => anyhow::bail!("S3 renames require a transfer"),
        };
        let source = dir.join(&item.name);
        let target = dir.join(new_name);
        let meta = tokio::fs::symlink_metadata(&source).await?;
        item.check_local(&meta)?;
        if meta.is_dir() {
            ensure!(
                !tokio::fs::try_exists(&target).await?,
                "The destination already exists"
            );
            tokio::fs::rename(source, target).await?;
        } else {
            // A hard link preserves local metadata and refuses an existing target.
            tokio::fs::hard_link(source, target).await?;
            self.remove(item)
                .await
                .context("New name created, but the original was kept")?;
        }
        Ok(())
    }
}
