//! Connection setup. FTP and FTPS share commands once their transports are established.
mod ftp;
mod ftps;
mod s3;
mod server;
mod sftp;

pub use s3::Remote;
pub(crate) use s3::data_request;
pub use server::FileServer;
pub(super) use server::Session;
pub use sftp::UnknownHost;

use super::Location;
use crate::model::{Keys, Profile, server_folder, validate_name};
use anyhow::{Result, ensure};
use std::{sync::Arc, time::Duration};

pub(super) const TIMEOUT: Duration = Duration::from_secs(30);

#[derive(Clone)]
pub enum Connection {
    S3(Arc<Remote>),
    Files(Arc<FileServer>),
}

impl Connection {
    pub async fn connect(profile: Profile, keys: Option<Keys>) -> Result<Self> {
        if profile.server.is_some() {
            let password = match keys {
                Some(keys) => keys.into_password()?,
                None => String::new(),
            };
            Ok(Self::Files(FileServer::connect(profile, password).await?))
        } else {
            Ok(Self::S3(Remote::connect(profile, keys).await?))
        }
    }

    pub fn profile(&self) -> &Profile {
        match self {
            Self::S3(r) => &r.profile,
            Self::Files(r) => &r.profile,
        }
    }

    pub fn location(&self, target: Option<(String, String)>) -> Result<Location> {
        Ok(match self {
            Self::S3(r) => {
                let (bucket, prefix) =
                    target.unwrap_or_else(|| (r.profile.bucket.clone(), String::new()));
                if !bucket.is_empty() {
                    validate_name(&bucket)?;
                }
                if !prefix.is_empty() {
                    ensure!(
                        !bucket.is_empty() && prefix.ends_with('/'),
                        "Invalid S3 folder bookmark"
                    );
                    for part in prefix.split_terminator('/') {
                        validate_name(part)?;
                    }
                }
                Location::S3(r.clone(), bucket, prefix)
            }
            Self::Files(r) => {
                let path = match target {
                    None => r.start.clone(),
                    Some((bucket, path)) => {
                        ensure!(bucket.is_empty(), "This bookmark requires S3");
                        server_folder(&path)?
                    }
                };
                Location::Files(r.clone(), path)
            }
        })
    }

    pub async fn probe(&self) -> Result<()> {
        match self {
            Self::Files(r) => r.list(&r.start).await.map(|_| ()),
            Self::S3(r) => r.probe().await,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn reject_malformed_s3_bookmarks_before_listing() -> Result<()> {
        let Location::S3(remote, ..) = crate::storage::test_root().await? else {
            unreachable!()
        };
        let connection = Connection::S3(remote);
        for (bucket, path) in [
            ("", "dir/"),
            ("a/b", ""),
            ("a", "file"),
            ("a", "../"),
            ("a", "dir//"),
        ] {
            assert!(
                connection
                    .location(Some((bucket.into(), path.into())))
                    .is_err()
            );
        }
        connection.location(Some(("a".into(), "dir/path/".into())))?;
        connection.location(Some((String::new(), String::new())))?;
        Ok(())
    }
}
