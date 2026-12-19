use super::{Cancelled, Progress, Published, Transfer, stream::Output};
use crate::{
    model::{Conflict, Entry, Kind},
    storage::{Location, ensure_directory, s3::checked_etag},
};
use anyhow::{Context, Result, bail, ensure};
use std::io::ErrorKind;
use tempfile::NamedTempFile;

impl Transfer {
    pub(super) async fn destination(&self) -> Result<Option<Entry>> {
        let current = match &self.to {
            Location::Files(server, dir) => server.entry(dir, &self.name).await?,
            Location::Local(dir) => match tokio::fs::symlink_metadata(dir.join(&self.name)).await {
                Err(e) if e.kind() == ErrorKind::NotFound => None,
                result => {
                    let meta = result?;
                    ensure!(meta.is_file(), "Destination is not a regular file");
                    let entry = Entry::local(self.name.clone(), &meta)?;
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
                    .key(format!("{prefix}{}", self.name))
                    .send()
                    .await
                {
                    Err(e) if e.raw_response().is_some_and(|r| r.status().as_u16() == 404) => None,
                    result => {
                        let head = result?;
                        Some(Entry {
                            #[cfg(unix)]
                            file_id: None,
                            name: self.name.clone(),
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

    async fn check_destination(&self) -> Result<()> {
        Conflict::check(self.destination().await?, self.replace.as_ref())
    }

    pub(super) async fn publish(&self, progress: &Progress) -> Result<Published> {
        self.validate()?;
        progress.ready().await?;
        if self.item.kind == Kind::Folder {
            match &self.to {
                Location::Local(p) => ensure_directory(&p.join(&self.name)).await?,
                Location::Files(server, path) => {
                    server
                        .ensure_directory(&format!("{path}{}/", self.name))
                        .await?
                }
                _ => self.to.create(&self.name).await?,
            }
            return Ok(Published::Folder);
        }
        match &self.to {
            Location::Local(dir) => {
                ensure_directory(dir).await?;
                let dest = dir.join(&self.name);
                if let Location::Local(src) = &self.from
                    && let Ok(actual) = tokio::fs::canonicalize(&dest).await
                {
                    ensure!(
                        tokio::fs::canonicalize(src.join(&self.item.name)).await? != actual,
                        "Source and destination are identical"
                    );
                }
                self.check_destination().await?;
                let mut input = self.input().await?;
                let temp = NamedTempFile::new_in(dir)?;
                let out = tokio::fs::File::from_std(temp.reopen()?);
                self.copy_to(&mut input, progress, Output::Local(out))
                    .await?;
                let saved = Entry::local(self.name.clone(), &temp.as_file().metadata()?)?;
                if self.replace.is_some() {
                    self.check_destination().await?;
                    ensure!(!progress.cancelled(), Cancelled);
                    temp.persist(dest)?;
                } else {
                    temp.persist_noclobber(dest)?;
                }
                Ok(Published::File(saved))
            }
            Location::Files(server, dir) => {
                server.ensure_directory(dir).await?;
                self.check_destination().await?;
                // Multiple hostnames or protocols can expose the same underlying file.
                if self.move_source
                    && let Location::Files(_, source) = &self.from
                    && source == dir
                    && self.name == self.item.name
                    && let Some(existing) = &self.replace
                    && self.matches(existing).await?
                {
                    bail!(
                        "These connections may point to the same file. Copy to a different name first"
                    );
                }
                let mut input = self.input().await?;
                let temp = format!("ow-{}.part", uuid::Uuid::new_v4());
                let out = server.open(dir, &temp, true).await?;
                let result = async {
                    self.copy_to(&mut input, progress, Output::Server(out))
                        .await?;
                    server
                        .publish(
                            dir,
                            &temp,
                            &self.name,
                            self.item.size,
                            self.replace.as_ref(),
                        )
                        .await
                }
                .await;
                match result {
                    Ok(saved) => Ok(Published::File(saved)),
                    Err(err) => {
                        if let Err(cleanup) = server.discard(dir, &temp).await {
                            bail!("{err}. Could not clean up {temp}: {cleanup}");
                        }
                        Err(err)
                    }
                }
            }
            Location::S3(..) => {
                self.check_destination().await?;
                Ok(Published::S3(self.upload(progress).await?))
            }
        }
    }
}
