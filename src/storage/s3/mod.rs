//! S3-specific operations are scoped to a bucket or object.
mod archive;
mod bucket;
mod cors;
mod history;
mod inspect;
mod lifecycle;
mod tags;

pub use super::connection::Remote;
pub(crate) use super::connection::data_request;
pub use archive::Archive;
pub use bucket::{Encryption, Usage, parse_policy};
pub use cors::parse_cors;
pub use history::{Cursor, Page, Record, RecordKind};
pub use lifecycle::{Lifecycle, describe as describe_rule};
pub use tags::Tags;
pub(crate) use tags::encoded_tags;

use crate::{model::validate_name, storage::Location};
use anyhow::{Context, Result, ensure};
use std::sync::Arc;

#[derive(Clone)]
pub struct Target {
    pub remote: Arc<Remote>,
    pub bucket: String,
    pub key: String,
}

impl Location {
    pub fn object(&self, name: &str) -> Result<Target> {
        let Location::S3(remote, bucket, prefix) = self else {
            anyhow::bail!("Choose a remote file")
        };
        validate_name(name)?;
        ensure!(!bucket.is_empty(), "Choose a remote file");
        Ok(Target {
            remote: remote.clone(),
            bucket: bucket.clone(),
            key: format!("{prefix}{name}"),
        })
    }
}

pub(crate) fn checked_etag(tag: Option<&str>) -> Result<&str> {
    let tag = tag.context("Missing object ETag")?;
    // If-Match must name one object revision. A wildcard only tests for existence.
    let value = tag
        .strip_prefix('"')
        .and_then(|v| v.strip_suffix('"'))
        .unwrap_or(tag);
    ensure!(
        !value.is_empty()
            && value != "*"
            && !value.contains([',', '"'])
            && value.bytes().all(|b| b.is_ascii_graphic()),
        "Expected a single, strong S3 ETag"
    );
    Ok(tag)
}

pub(crate) fn copy_source(bucket: &str, key: &str, version: Option<&str>) -> String {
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
