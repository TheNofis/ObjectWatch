use super::{Session, TIMEOUT, ftp, sftp};
use crate::model::{Entry, validate_name};
use anyhow::{Context, Result, ensure};
use russh_sftp::client::fs::File;
use suppaftp::tokio::{AsyncRustlsStream, TransferStream};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    time::timeout,
};

pub(crate) enum ServerFile {
    Ftp(TransferStream<AsyncRustlsStream>),
    Sftp(Box<File>),
}

impl ServerFile {
    pub(crate) async fn read(&mut self, bytes: &mut [u8]) -> Result<usize> {
        Ok(timeout(TIMEOUT, async {
            match self {
                Self::Ftp(f) => f.read(bytes).await,
                Self::Sftp(f) => f.read(bytes).await,
            }
        })
        .await
        .context("Server read timed out")??)
    }
    pub(crate) async fn write_all(&mut self, bytes: &[u8]) -> Result<()> {
        timeout(TIMEOUT, async {
            match self {
                Self::Ftp(f) => f.write_all(bytes).await,
                Self::Sftp(f) => f.write_all(bytes).await,
            }
        })
        .await
        .context("Server write timed out")??;
        Ok(())
    }
    pub(crate) async fn finish(self) -> Result<()> {
        timeout(TIMEOUT, async {
            match self {
                Self::Ftp(f) => f.finish().await?,
                Self::Sftp(f) => f.close().await?,
            }
            Ok(())
        })
        .await
        .context("Waiting for the server to confirm the transfer timed out")?
    }
}

impl Session {
    pub(super) async fn list(&mut self, dir: &str) -> Result<Vec<Entry>> {
        match self {
            Self::Sftp(s) => sftp::list(s, dir).await,
            Self::Ftp(f) => ftp::list(f, dir, None).await,
        }
    }

    pub(super) async fn entry(&mut self, dir: &str, name: &str) -> Result<Option<Entry>> {
        validate_name(name)?;
        match self {
            Self::Sftp(s) => sftp::entry(s, dir, name).await,
            Self::Ftp(f) => ftp::entry(f, dir, name).await,
        }
    }

    pub(super) async fn mkdir(&mut self, path: &str) -> Result<()> {
        match self {
            Self::Ftp(f) => f.mkdir(path).await?,
            Self::Sftp(s) => s.create_dir(path).await?,
        }
        Ok(())
    }
    pub(super) async fn rename(&mut self, from: &str, to: &str, replace: bool) -> Result<()> {
        match self {
            Self::Ftp(f) => f.rename(from, to).await?,
            Self::Sftp(s) if replace => {
                ensure!(
                    s.posix_rename(from, to).await?,
                    "This server cannot atomically replace files. Use Keep both."
                );
            }
            Self::Sftp(s) => s.rename(from, to).await?,
        }
        Ok(())
    }

    pub(super) async fn remove_empty(&mut self, path: &str) -> Result<()> {
        if let Self::Ftp(f) = self {
            f.cwd("/").await?;
        }
        self.remove(path, true).await
    }

    pub(super) async fn remove(&mut self, path: &str, folder: bool) -> Result<()> {
        match self {
            Self::Ftp(f) if folder => f.rmdir(path).await?,
            Self::Ftp(f) => f.rm(path).await?,
            Self::Sftp(s) if folder => s.remove_dir(path).await?,
            Self::Sftp(s) => s.remove_file(path).await?,
        }
        Ok(())
    }
}
