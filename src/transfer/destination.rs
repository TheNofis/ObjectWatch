use super::{Cancelled, Progress, Published, Transfer, stream::Output};
use crate::{
    model::{Conflict, Entry, Kind},
    storage::{Location, ensure_directory},
};
use anyhow::{Result, bail, ensure};
use tempfile::NamedTempFile;

impl Transfer {
    pub(super) async fn destination(&self) -> Result<Option<Entry>> {
        self.to.file_entry(&self.name).await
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
                let saved = server
                    .upload(
                        dir,
                        &self.name,
                        self.item.size,
                        self.replace.as_ref(),
                        async |out| {
                            self.copy_to(&mut input, progress, Output::Server(out))
                                .await
                        },
                    )
                    .await?;
                Ok(Published::File(saved))
            }
            Location::S3(..) => {
                self.check_destination().await?;
                Ok(Published::S3(self.upload(progress).await?))
            }
        }
    }
}
