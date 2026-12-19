use crate::profile::{Bookmark, Profile};
use anyhow::{Context, Result, bail, ensure};
use aws_sdk_s3::{
    Client,
    presigning::PresigningConfig,
    types::{BucketLocationConstraint, CreateBucketConfiguration},
};
use std::{
    path::{Component, Path, PathBuf},
    sync::Arc,
    time::{Duration, UNIX_EPOCH},
};

pub struct Remote {
    pub profile: Profile,
    pub client: Client,
}

#[derive(Clone)]
pub enum Location {
    Local(PathBuf),
    S3(Arc<Remote>, String, String),
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    Bucket,
    Folder,
    File,
}

#[derive(Clone)]
pub struct Entry {
    pub name: String,
    pub kind: Kind,
    pub size: u64,
    pub modified: Option<i64>,
    pub etag: Option<String>,
}

impl Entry {
    pub fn folder(name: &str) -> Self {
        Self {
            name: name.into(),
            kind: Kind::Folder,
            size: 0,
            modified: None,
            etag: None,
        }
    }
}

pub fn validate_name(name: &str) -> Result<()> {
    ensure!(
        !name.trim().is_empty()
            && !name.contains(['/', '\\'])
            && !name.chars().any(char::is_control)
            && matches!(
                Path::new(name).components().next(),
                Some(Component::Normal(_))
            ),
        "Invalid path component {name:?}"
    );
    #[cfg(windows)]
    {
        let stem = name
            .split('.')
            .next()
            .unwrap()
            .trim_end()
            .to_ascii_uppercase();
        ensure!(
            !name.ends_with([' ', '.'])
                && !name.contains([':', '*', '?', '"', '<', '>', '|'])
                && !matches!(stem.as_str(), "CON" | "NUL" | "PRN" | "AUX")
                && !(stem.len() == 4
                    && (stem.starts_with("COM") || stem.starts_with("LPT"))
                    && stem.as_bytes()[3].is_ascii_digit()),
            "Not a valid Windows filename: {name:?}"
        );
    }
    Ok(())
}

pub fn file_time(meta: &std::fs::Metadata) -> Option<i64> {
    Some(
        meta.modified()
            .ok()?
            .duration_since(UNIX_EPOCH)
            .ok()?
            .as_secs() as i64,
    )
}

impl Location {
    pub fn same_folder(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Local(a), Self::Local(b)) => a == b,
            (Self::S3(a, ba, pa), Self::S3(b, bb, pb)) => {
                a.profile.endpoint.trim_end_matches('/') == b.profile.endpoint.trim_end_matches('/')
                    && ba == bb
                    && pa == pb
            }
            _ => false,
        }
    }

    pub fn describe(&self) -> String {
        match self {
            Self::Local(path) => path.display().to_string(),
            Self::S3(remote, bucket, prefix) => {
                format!("{} / {bucket}/{prefix}", remote.profile.name)
            }
        }
    }

    pub fn label(&self) -> &str {
        match self {
            Self::Local(_) => "Local",
            Self::S3(remote, ..) => &remote.profile.name,
        }
    }

    pub fn bookmark(&self) -> Bookmark {
        match self {
            Self::Local(p) => Bookmark::Local(p.clone()),
            Self::S3(remote, bucket, prefix) => Bookmark::Remote {
                profile: remote.profile.id.clone(),
                bucket: bucket.clone(),
                prefix: prefix.clone(),
            },
        }
    }

    pub fn is_root(&self) -> bool {
        matches!(self, Self::S3(_,b,_) if b.is_empty())
    }

    pub fn parent(&self) -> Option<Self> {
        match self {
            Self::Local(p) => p.parent().map(|p| Self::Local(p.to_owned())),
            Self::S3(r, b, p) if !p.is_empty() => {
                let parent = p
                    .trim_end_matches('/')
                    .rsplit_once('/')
                    .map(|(key, _)| format!("{key}/"))
                    .unwrap_or_default();
                Some(Self::S3(r.clone(), b.clone(), parent))
            }
            Self::S3(r, b, _) if !b.is_empty() => {
                Some(Self::S3(r.clone(), String::new(), String::new()))
            }
            _ => None,
        }
    }

    pub fn child(&self, name: &str) -> Result<Self> {
        validate_name(name)?;
        Ok(match self {
            Self::Local(path) => Self::Local(path.join(name)),
            Self::S3(r, b, _) if b.is_empty() => Self::S3(r.clone(), name.into(), String::new()),
            Self::S3(r, b, p) => Self::S3(r.clone(), b.clone(), format!("{p}{name}/")),
        })
    }

    pub async fn list(&self) -> Result<Vec<Entry>> {
        let mut rows = vec![];
        match self {
            Self::Local(path) => {
                let mut dir = tokio::fs::read_dir(path).await?;
                while let Some(item) = dir.next_entry().await? {
                    let meta = match item.metadata().await {
                        Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
                        result => result?,
                    };
                    if !meta.is_dir() && !meta.is_file() {
                        continue;
                    }
                    let Ok(name) = item.file_name().into_string() else {
                        continue;
                    };
                    rows.push(Entry {
                        name,
                        kind: if meta.is_file() {
                            Kind::File
                        } else {
                            Kind::Folder
                        },
                        size: meta.len(),
                        modified: file_time(&meta),
                        etag: None,
                    });
                }
            }
            Self::S3(remote, bucket, _) if bucket.is_empty() => {
                let mut pages = remote.client.list_buckets().into_paginator().send();
                while let Some(page) = pages.next().await {
                    for b in page?.buckets() {
                        if let Some(name) = b.name() {
                            rows.push(Entry {
                                kind: Kind::Bucket,
                                modified: b.creation_date().map(|v| v.secs()),
                                ..Entry::folder(name)
                            });
                        }
                    }
                }
            }
            Self::S3(remote, bucket, prefix) => {
                let mut pages = remote
                    .client
                    .list_objects_v2()
                    .bucket(bucket)
                    .prefix(prefix)
                    .delimiter("/")
                    .into_paginator()
                    .send();
                while let Some(page) = pages.next().await {
                    let page = page?;
                    for folder in page.common_prefixes() {
                        let name = folder
                            .prefix()
                            .and_then(|p| p.strip_prefix(prefix))
                            .and_then(|p| p.strip_suffix('/'))
                            .context("Invalid folder prefix")?;
                        rows.push(Entry::folder(name));
                    }
                    for object in page.contents() {
                        let name = object
                            .key()
                            .and_then(|s| s.strip_prefix(prefix))
                            .context("Invalid object key")?;
                        if name.is_empty() {
                            continue;
                        }
                        rows.push(Entry {
                            name: name.into(),
                            kind: Kind::File,
                            size: object.size().unwrap_or_default().max(0) as u64,
                            modified: object.last_modified().map(|v| v.secs()),
                            etag: object.e_tag().map(str::to_owned),
                        });
                    }
                }
            }
        }
        Ok(rows)
    }

    pub async fn create(&self, name: &str) -> Result<()> {
        validate_name(name)?;
        match self {
            Self::Local(path) => tokio::fs::create_dir(path.join(name)).await?,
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

    pub async fn remove(&self, item: &Entry) -> Result<()> {
        validate_name(&item.name)?;
        match self {
            Self::Local(p) if item.kind == Kind::Folder => {
                tokio::fs::remove_dir(p.join(&item.name)).await?
            }
            Self::Local(p) => tokio::fs::remove_file(p.join(&item.name)).await?,
            Self::S3(r, _, _) if item.kind == Kind::Bucket => {
                r.client.delete_bucket().bucket(&item.name).send().await?;
            }
            Self::S3(r, b, p) => {
                let mut key = format!("{p}{}", item.name);
                if item.kind == Kind::Folder {
                    ensure!(
                        self.child(&item.name)?.list().await?.is_empty(),
                        "Folder is not empty"
                    );
                    key.push('/');
                }
                r.client
                    .delete_object()
                    .bucket(b)
                    .key(key)
                    .set_if_match(item.etag.clone())
                    .send()
                    .await?;
            }
        }
        Ok(())
    }

    pub async fn link(&self, name: &str, seconds: u64) -> Result<String> {
        let Self::S3(r, b, p) = self else {
            bail!("Select a remote file")
        };
        validate_name(name)?;
        ensure!(
            (1..=604800).contains(&seconds),
            "Choose a duration of at most 7 days"
        );
        let req = r
            .client
            .get_object()
            .bucket(b)
            .key(format!("{p}{name}"))
            .presigned(PresigningConfig::expires_in(Duration::from_secs(seconds))?)
            .await?;
        Ok(req.uri().to_string())
    }
}

#[cfg(test)]
pub async fn test_root() -> Result<Location> {
    use crate::profile::Keys;
    let profile = Profile {
        name: "Test".into(),
        endpoint: "http://127.0.0.1:19856".into(),
        region: "us-east-1".into(),
        path_style: true,
        ..Profile::default()
    };
    let client = profile
        .connect(Some(Keys {
            access: "test".into(),
            secret: "test".into(),
            token: String::new(),
        }))
        .await?;
    Ok(Location::S3(
        Arc::new(Remote { client, profile }),
        String::new(),
        String::new(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn path_boundaries() {
        for name in ["..", ".", "../file", "a/b", "a\\b", "/abs", "a\0b", ""] {
            assert!(validate_name(name).is_err());
        }
        validate_name("résumé + 40%.txt").unwrap();
    }
}
