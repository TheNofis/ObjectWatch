use crate::profile::{Bookmark, Profile};
use anyhow::{Context, Result, ensure};
use aws_sdk_s3::{
    Client,
    types::{BucketLocationConstraint, CreateBucketConfiguration},
};
use std::{
    path::{Component, Path, PathBuf},
    sync::Arc,
};

pub struct Remote {
    pub profile: Profile,
    pub client: Client,
}

#[derive(Clone)]
pub enum Location {
    Local(PathBuf),
    S3(Arc<Remote>, String, String),
    Files(Arc<crate::files::FileServer>, String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Kind {
    Bucket,
    Folder,
    File,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Entry {
    pub name: String,
    pub kind: Kind,
    pub size: u64,
    pub modified: Option<jiff::Timestamp>,
    pub etag: Option<String>,
}

impl Entry {
    fn object(name: &str, object: &aws_sdk_s3::types::Object) -> Self {
        Self {
            name: name.into(),
            kind: Kind::File,
            size: object.size().unwrap_or_default().max(0) as u64,
            modified: object
                .last_modified()
                .and_then(|v| jiff::Timestamp::from_second(v.secs()).ok()),
            etag: object.e_tag().map(str::to_owned),
        }
    }

    pub fn local(name: String, meta: &std::fs::Metadata) -> Result<Self> {
        ensure!(
            meta.is_dir() || meta.is_file(),
            "Cannot transfer symbolic links or special files"
        );
        Ok(Self {
            name,
            kind: if meta.is_file() {
                Kind::File
            } else {
                Kind::Folder
            },
            size: meta.len(),
            modified: meta.modified().ok().and_then(|v| v.try_into().ok()),
            etag: None,
        })
    }

    pub fn check_local(&self, meta: &std::fs::Metadata) -> Result<()> {
        ensure!(
            self.modified.is_some() && self == &Self::local(self.name.clone(), meta)?,
            "File changed. Refresh and retry"
        );
        Ok(())
    }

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

pub fn copy_source(bucket: &str, key: &str, version: Option<&str>) -> String {
    fn encode(value: &str) -> String {
        url::form_urlencoded::byte_serialize(value.as_bytes())
            .collect::<String>()
            .replace('+', "%20")
            .replace('*', "%2A")
    }
    let path = encode(key).replace("%2F", "/");
    let mut source = format!("{bucket}/{path}");
    if let Some(version) = version {
        source.push_str("?versionId=");
        source.push_str(&encode(version));
    }
    source
}

pub struct SearchPage {
    pub rows: Vec<Entry>,
    pub scanned: usize,
    pub next: Option<String>,
}

impl Location {
    pub async fn search(&self, query: &str, mut cursor: Option<String>) -> Result<SearchPage> {
        let Self::S3(remote, bucket, prefix) = self else {
            anyhow::bail!("Choose a remote folder")
        };
        ensure!(
            !bucket.is_empty() && !query.trim().is_empty(),
            "Choose a bucket and enter a search term"
        );
        let needle = query.to_lowercase();
        let mut rows = vec![];
        let mut scanned = 0;
        // Bound each scan even when a large bucket has no matches.
        for _ in 0..10 {
            let page = remote
                .client
                .list_objects_v2()
                .bucket(bucket)
                .prefix(prefix)
                .set_continuation_token(cursor.clone())
                .send()
                .await?;
            scanned += page.contents().len();
            for object in page.contents() {
                let key = object
                    .key()
                    .and_then(|key| key.strip_prefix(prefix))
                    .context("Invalid object key")?;
                if !key.ends_with('/') && key.to_lowercase().contains(&needle) {
                    rows.push(Entry::object(key, object));
                }
            }
            if page.is_truncated() != Some(true) {
                cursor = None;
                break;
            }
            let next = page
                .next_continuation_token
                .context("Missing search continuation token")?;
            ensure!(
                Some(&next) != cursor.as_ref(),
                "Server repeated the same search results"
            );
            cursor = Some(next);
            if !rows.is_empty() {
                break;
            }
        }
        Ok(SearchPage {
            rows,
            scanned,
            next: cursor,
        })
    }

    pub fn locate(&self, mut entry: Entry) -> Result<(Self, Entry)> {
        let mut folder = self.clone();
        let mut parts = entry.name.split('/').peekable();
        while let Some(part) = parts.next() {
            if parts.peek().is_none() {
                validate_name(part)?;
                entry.name = part.into();
                break;
            }
            folder = folder.child(part)?;
        }
        Ok((folder, entry))
    }

    pub fn same_folder(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Local(a), Self::Local(b)) => a == b,
            (Self::Files(a, pa), Self::Files(b, pb)) => a.same_server(b) && pa == pb,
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
            Self::Files(server, path) => format!("{} · {path}", server.profile.name),
            Self::S3(remote, bucket, prefix) => {
                format!("{} / {bucket}/{prefix}", remote.profile.name)
            }
        }
    }

    pub fn label(&self) -> &str {
        match self {
            Self::Local(_) => "Local",
            Self::Files(server, _) => &server.profile.name,
            Self::S3(remote, ..) => &remote.profile.name,
        }
    }

    pub fn bookmark(&self) -> Bookmark {
        match self {
            Self::Local(p) => Bookmark::Local(p.clone()),
            Self::Files(server, path) => Bookmark::Remote {
                profile: server.profile.id.clone(),
                bucket: String::new(),
                prefix: path.clone(),
            },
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
            Self::Files(server, path) => path
                .trim_end_matches('/')
                .rsplit_once('/')
                .map(|(p, _)| Self::Files(server.clone(), format!("{p}/"))),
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
            Self::Files(server, path) => Self::Files(server.clone(), format!("{path}{name}/")),
            Self::S3(r, b, _) if b.is_empty() => Self::S3(r.clone(), name.into(), String::new()),
            Self::S3(r, b, p) => Self::S3(r.clone(), b.clone(), format!("{p}{name}/")),
        })
    }

    pub async fn list(&self) -> Result<Vec<Entry>> {
        let mut rows = vec![];
        match self {
            Self::Files(server, path) => return server.list(path).await,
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
                    rows.push(Entry::local(name, &meta)?);
                }
            }
            Self::S3(remote, bucket, _) if bucket.is_empty() => {
                let mut pages = remote.client.list_buckets().into_paginator().send();
                while let Some(page) = pages.next().await {
                    for b in page?.buckets() {
                        if let Some(name) = b.name() {
                            rows.push(Entry {
                                kind: Kind::Bucket,
                                modified: b
                                    .creation_date()
                                    .and_then(|v| jiff::Timestamp::from_second(v.secs()).ok()),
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
                        rows.push(Entry::object(name, object));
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

    pub async fn remove_empty(&self) -> Result<bool> {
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
                        .if_match(marker.e_tag().context("Missing ETag for folder marker")?)
                        .send()
                        .await?;
                }
            }
        }
        Ok(true)
    }

    pub async fn remove(&self, item: &Entry) -> Result<()> {
        validate_name(&item.name)?;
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
            Self::Local(p) => {
                let path = p.join(&item.name);
                item.check_local(&tokio::fs::symlink_metadata(&path).await?)?;
                tokio::fs::remove_file(path).await?
            }
            Self::S3(r, b, _) if item.kind == Kind::Bucket => {
                ensure!(b.is_empty(), "Choose a bucket from the bucket list");
                r.client.delete_bucket().bucket(&item.name).send().await?;
            }
            Self::S3(r, b, p) => {
                r.client
                    .delete_object()
                    .bucket(b)
                    .key(format!("{p}{}", item.name))
                    .if_match(
                        item.etag
                            .as_deref()
                            .context("Missing ETag. Cannot safely delete this object")?,
                    )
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

pub fn error_message(error: &anyhow::Error) -> String {
    use aws_sdk_s3::error::ErrorMetadata;
    let Some(meta) = error.root_cause().downcast_ref::<ErrorMetadata>() else {
        return format!("{error:#}");
    };
    let code = meta.code().unwrap_or("S3");
    let hint = match code {
        "NotImplemented"
            if meta
                .message()
                .is_none_or(|s| s.starts_with("A header you provided")) =>
        {
            "This server does not support the requested operation or one of its options."
        }
        "PreconditionFailed" => "The object changed. Refresh the folder before trying again.",
        "InvalidAccessKeyId" => "Check the access key and the selected endpoint.",
        "SignatureDoesNotMatch" => "Check the secret key, region and system clock.",
        "ExpiredToken" => "Renew the session credentials and reconnect.",
        _ => meta.message().unwrap_or("Request failed"),
    };
    let context = error.to_string();
    if context == "service error" {
        format!("{code} · {hint}")
    } else {
        format!("{context} · {code} · {hint}")
    }
}

#[cfg(test)]
pub fn minio_fixture() -> bool {
    std::env::var("OBJECTWATCH_TEST_MINIO").as_deref() == Ok("1")
}

#[cfg(test)]
pub async fn test_root() -> Result<Location> {
    use crate::profile::Keys;
    // Integration tests create and delete buckets. Only allow the local fixtures.
    let port = if minio_fixture() { 19857 } else { 19856 };
    let profile = Profile {
        name: "Test".into(),
        endpoint: format!("http://127.0.0.1:{port}"),
        region: "us-east-1".into(),
        path_style: true,
        ..Profile::default()
    };
    let client = profile
        .connect(Some(Keys {
            access: "objectwatch".into(),
            secret: "objectwatch-test-secret".into(),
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
    #[tokio::test]
    #[ignore = "requires the local S3 test server (see README)"]
    async fn search_is_scoped_and_resolves_nested_results() -> Result<()> {
        let root = test_root().await?;
        let bucket = format!("ow-find-{}", uuid::Uuid::new_v4());
        root.create(&bucket).await?;
        let base = root.child(&bucket)?;
        let Location::S3(remote, ..) = &base else {
            unreachable!()
        };
        for key in [
            "data/inner/FILE.txt",
            "data/FILE/",
            "data/other",
            "elsewhere/file",
        ] {
            remote
                .client
                .put_object()
                .bucket(&bucket)
                .key(key)
                .send()
                .await?;
        }
        let data = base.child("data")?;
        let results = data.search("file", None).await?;
        assert_eq!(results.scanned, 3);
        assert!(results.next.is_none());
        assert_eq!(results.rows.len(), 1);
        let (parent, entry) = data.locate(results.rows.into_iter().next().unwrap())?;
        assert!(parent.same_folder(&data.child("inner")?));
        assert_eq!(entry, parent.list().await?.remove(0));
        assert!(data.locate(Entry::folder("../wrong")).is_err());
        for (dir, item) in crate::plan::removals(base.clone(), base.list().await?).await? {
            dir.remove(&item).await?;
        }
        remote.client.delete_bucket().bucket(&bucket).send().await?;
        Ok(())
    }

    #[test]
    fn path_boundaries() {
        for name in ["..", ".", "../file", "a/b", "a\\b", "/abs", "a\0b", ""] {
            assert!(validate_name(name).is_err());
        }
        validate_name("résumé + 40%.txt").unwrap();
    }
}
