//! Locations share navigation and file operations across all backends.
mod connection;
mod delete;
mod editor;
mod files;
mod listing;
mod local;
mod mutation;
mod preview;
pub mod s3;
mod settings;

pub use connection::{Connection, UnknownHost};
pub use delete::{delete, removals};
pub use editor::{EDIT_LIMIT, TextFile};
pub(crate) use files::ServerFile;
pub use listing::SearchPage;
pub(crate) use local::ensure_directory;
pub use preview::PREVIEW_LIMIT;

use crate::model::{Bookmark, Profile, validate_name};
use anyhow::Result;
use connection::{FileServer, Remote};
use std::{path::PathBuf, sync::Arc};

#[cfg(test)]
mod tests;
#[cfg(test)]
pub(crate) use tests::{minio_fixture, test_root};

#[derive(Clone)]
pub enum Location {
    Local(PathBuf),
    S3(Arc<Remote>, String, String),
    Files(Arc<FileServer>, String),
}

impl Location {
    pub fn profile(&self) -> Option<&Profile> {
        match self {
            Self::Local(_) => None,
            Self::Files(r, _) => Some(&r.profile),
            Self::S3(r, ..) => Some(&r.profile),
        }
    }

    pub fn profile_id(&self) -> Option<&str> {
        self.profile().map(|p| p.id.as_str())
    }

    pub fn same_folder(&self, other: &Self) -> bool {
        self.contains(other) && other.contains(self)
    }

    pub(crate) fn contains(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Local(a), Self::Local(b)) => b.starts_with(a),
            (Self::Files(a, pa), Self::Files(b, pb)) => a.same_server(b) && pb.starts_with(pa),
            (Self::S3(a, ba, pa), Self::S3(b, bb, pb)) => {
                a.profile.endpoint.trim_end_matches('/') == b.profile.endpoint.trim_end_matches('/')
                    && ba == bb
                    && pb.starts_with(pa)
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
