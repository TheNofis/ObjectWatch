use super::{Location, s3::checked_etag};
use crate::model::{Entry, Kind, validate_name};
use anyhow::{Context, Result, ensure};
use std::io::ErrorKind;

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
            #[cfg(unix)]
            file_id: None,
        }
    }
}

pub struct SearchPage {
    pub rows: Vec<Entry>,
    pub scanned: usize,
    pub next: Option<String>,
}

impl Location {
    pub(crate) async fn file_entry(&self, name: &str) -> Result<Option<Entry>> {
        validate_name(name)?;
        let current = match self {
            Location::Files(server, dir) => server.entry(dir, name).await?,
            Location::Local(dir) => match tokio::fs::symlink_metadata(dir.join(name)).await {
                Err(e) if e.kind() == ErrorKind::NotFound => None,
                result => {
                    let meta = result?;
                    ensure!(meta.is_file(), "Destination is not a regular file");
                    let entry = Entry::local(name.to_owned(), &meta)?;
                    ensure!(
                        entry.modified.is_some(),
                        "Cannot check destination modification time"
                    );
                    Some(entry)
                }
            },
            Location::S3(remote, bucket, prefix) => {
                match remote
                    .client
                    .head_object()
                    .bucket(bucket)
                    .key(format!("{prefix}{name}"))
                    .send()
                    .await
                {
                    Err(e) if e.raw_response().is_some_and(|r| r.status().as_u16() == 404) => None,
                    result => {
                        let head = result?;
                        Some(Entry {
                            #[cfg(unix)]
                            file_id: None,
                            name: name.to_owned(),
                            kind: Kind::File,
                            size: head
                                .content_length()
                                .context("Missing object size")?
                                .try_into()?,
                            modified: head
                                .last_modified()
                                .and_then(|v| jiff::Timestamp::from_second(v.secs()).ok()),
                            etag: Some(checked_etag(head.e_tag())?.to_owned()),
                        })
                    }
                }
            }
        };
        Ok(current)
    }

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

    pub async fn list(&self) -> Result<Vec<Entry>> {
        let mut rows = vec![];
        match self {
            Self::Files(server, path) => return server.list(path).await,
            Self::Local(path) => {
                let mut dir = tokio::fs::read_dir(path).await?;
                while let Some(item) = dir.next_entry().await? {
                    // Windows directory entries can cache stale timestamps for recently changed folders.
                    let meta = match tokio::fs::symlink_metadata(item.path()).await {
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
}
