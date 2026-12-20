//! File server operations use absolute paths. Directory names end in a slash.
mod ftp;
mod session;
mod sftp;

use super::connection::{FileServer, Session, TIMEOUT};
use crate::model::{Conflict, Entry, Kind, Protocol, validate_name};
use anyhow::{Context, Result, bail, ensure};
pub(crate) use session::ServerFile;
use std::time::SystemTime;

fn file_entry(
    name: String,
    folder: bool,
    size: u64,
    modified: Option<SystemTime>,
) -> Result<Entry> {
    validate_name(&name)?;
    Ok(Entry {
        name,
        kind: if folder { Kind::Folder } else { Kind::File },
        size: if folder { 0 } else { size },
        modified: modified.and_then(|m| m.try_into().ok()),
        etag: None,
        #[cfg(unix)]
        file_id: None,
    })
}

impl FileServer {
    pub(crate) async fn list(&self, dir: &str) -> Result<Vec<Entry>> {
        self.command(async |s| s.list(dir).await).await
    }

    pub(crate) async fn entry(&self, dir: &str, name: &str) -> Result<Option<Entry>> {
        self.command(async |s| s.entry(dir, name).await).await
    }

    pub(crate) async fn check(&self, dir: &str, item: &Entry) -> Result<()> {
        ensure!(
            self.entry(dir, &item.name).await?.as_ref() == Some(item),
            "Server item changed. Refresh and retry"
        );
        Ok(())
    }

    pub(crate) async fn create(&self, dir: &str, name: &str) -> Result<()> {
        validate_name(name)?;
        self.command(async |s| s.mkdir(&format!("{dir}{name}")).await)
            .await
    }

    pub(crate) async fn ensure_directory(&self, dir: &str) -> Result<()> {
        self.command(async |s| {
            let mut parent = String::from("/");
            for name in dir.split('/').filter(|v| !v.is_empty()) {
                validate_name(name)?;
                let path = format!("{parent}{name}");
                match s.entry(&parent, name).await? {
                    Some(e) => ensure!(e.kind == Kind::Folder, "{path} is not a directory"),
                    None => s.mkdir(&path).await?,
                }
                parent = path + "/";
            }
            Ok(())
        })
        .await
    }

    pub(crate) async fn rename(&self, dir: &str, item: &Entry, new: &str) -> Result<()> {
        validate_name(new)?;
        self.command(async |s| {
            ensure!(
                s.entry(dir, &item.name).await?.as_ref() == Some(item),
                "The source changed. Refresh and retry"
            );
            ensure!(
                s.entry(dir, new).await?.is_none(),
                "Destination already exists"
            );
            s.rename(
                &format!("{dir}{}", item.name),
                &format!("{dir}{new}"),
                false,
            )
            .await
        })
        .await
    }

    pub(crate) async fn remove(&self, dir: &str, item: &Entry) -> Result<()> {
        self.command(async |s| {
            ensure!(
                s.entry(dir, &item.name).await?.as_ref() == Some(item),
                "Server item changed. Refresh and retry"
            );
            s.remove(&format!("{dir}{}", item.name), item.kind == Kind::Folder)
                .await
        })
        .await
    }

    pub(crate) async fn remove_empty(&self, dir: &str) -> Result<bool> {
        ensure!(dir != "/", "Cannot delete the server root");
        self.command(async |s| {
            if !s.list(dir).await?.is_empty() {
                return Ok(false);
            }
            s.remove_empty(dir.trim_end_matches('/')).await?;
            Ok(true)
        })
        .await
    }

    pub(crate) async fn open(&self, dir: &str, name: &str, write: bool) -> Result<ServerFile> {
        validate_name(name)?;
        let path = format!("{dir}{name}");
        match self.settings().protocol {
            Protocol::Sftp => {
                self.command(async |session| sftp::open(session, path, write).await)
                    .await
            }
            Protocol::Ftp | Protocol::Ftps | Protocol::ImplicitFtps => {
                ftp::open(self, path, write).await
            }
        }
    }

    pub(super) async fn preserve_mode(
        &self,
        dir: &str,
        name: &str,
        out: &mut ServerFile,
    ) -> Result<()> {
        if let ServerFile::Sftp(file) = out {
            self.command(async |s| {
                let Session::Sftp(session) = s else {
                    unreachable!()
                };
                let original = session.symlink_metadata(format!("{dir}{name}")).await?;
                let mode = original
                    .permissions
                    .context("Missing SFTP file permissions")?;
                let mut attrs = russh_sftp::client::fs::Metadata::empty();
                attrs.permissions = Some(mode & 0o777);
                file.set_metadata(attrs).await?;
                Ok(())
            })
            .await?;
        }
        Ok(())
    }

    pub(crate) async fn upload(
        &self,
        dir: &str,
        name: &str,
        size: u64,
        replace: Option<&Entry>,
        write: impl AsyncFnOnce(ServerFile) -> Result<()>,
    ) -> Result<Entry> {
        let temp = format!("ow-{}.part", uuid::Uuid::new_v4());
        let out = self.open(dir, &temp, true).await?;
        let result = async {
            write(out).await?;
            self.publish(dir, &temp, name, size, replace).await
        }
        .await;
        if let Err(err) = &result
            && let Err(cleanup) = self.discard(dir, &temp).await
        {
            bail!("{err}. Could not clean up {temp}: {cleanup}");
        }
        result
    }

    async fn discard(&self, dir: &str, name: &str) -> Result<()> {
        self.command(async |s| s.remove(&format!("{dir}{name}"), false).await)
            .await
    }

    async fn publish(
        &self,
        dir: &str,
        temp: &str,
        name: &str,
        size: u64,
        replace: Option<&Entry>,
    ) -> Result<Entry> {
        self.command(async |s| {
            let saved = s.entry(dir, temp).await?.context("Upload is missing")?;
            ensure!(
                saved.kind == Kind::File && saved.size == size,
                "Server reported a different upload size"
            );
            Conflict::check(s.entry(dir, name).await?, replace)?;
            s.rename(
                &format!("{dir}{temp}"),
                &format!("{dir}{name}"),
                replace.is_some(),
            )
            .await?;
            Ok(Entry {
                name: name.into(),
                ..saved
            })
        })
        .await
    }
}

#[cfg(test)]
mod tests;
