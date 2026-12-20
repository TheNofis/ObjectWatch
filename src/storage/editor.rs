use super::{
    Location,
    s3::{checked_etag, encoded_tags},
};
use crate::model::{Entry, Kind};
use anyhow::{Context, Result, ensure};
use aws_sdk_s3::primitives::{ByteStream, DateTime, DateTimeFormat};
use tempfile::NamedTempFile;
use tokio::io::AsyncWriteExt;

pub const EDIT_LIMIT: u64 = 5 * 1024 * 1024;

/// A complete, versioned snapshot. A preview must never be used for writes.
pub struct TextFile {
    location: Location,
    item: Entry,
    text: String,
    bom: bool,
    crlf: bool,
}

impl Location {
    /// Non-text files return None so the browser can show their properties.
    pub async fn read_text(&self, name: &str) -> Result<Option<TextFile>> {
        ensure!(!self.is_root(), "Select a file");
        let item = self
            .file_entry(name)
            .await?
            .context("File no longer exists")?;
        ensure!(item.kind == Kind::File, "Select a file");
        ensure!(
            item.size <= EDIT_LIMIT,
            "Files over 5 MiB can only be previewed"
        );
        let data = self.read_bytes(&item, EDIT_LIMIT).await?;
        let Ok(mut text) = String::from_utf8(data) else {
            return Ok(None);
        };
        if text.contains('\0') {
            return Ok(None);
        }
        let bom = text.starts_with('\u{feff}');
        if bom {
            text.remove(0);
        }
        // Keep mixed line endings intact. Only uniform CRLF documents need conversion.
        let crlf = text.contains("\r\n")
            && text
                .split_inclusive('\n')
                .all(|line| !line.ends_with('\n') || line.ends_with("\r\n"));
        if crlf {
            text = text.replace("\r\n", "\n");
        }
        Ok(Some(TextFile {
            location: self.clone(),
            item,
            text,
            bom,
            crlf,
        }))
    }
}

impl TextFile {
    pub fn entry(&self) -> &Entry {
        &self.item
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    fn encode(&self, text: &str) -> Vec<u8> {
        let mut bytes = if self.bom {
            vec![0xef, 0xbb, 0xbf]
        } else {
            Vec::new()
        };
        if self.crlf {
            bytes.extend_from_slice(text.replace("\r\n", "\n").replace('\n', "\r\n").as_bytes());
        } else {
            bytes.extend_from_slice(text.as_bytes());
        }
        bytes
    }

    async fn check_original(&self) -> Result<()> {
        // Server timestamps can miss same-size changes within one second.
        let current = self.location.read_bytes(&self.item, EDIT_LIMIT).await?;
        ensure!(
            current == self.encode(&self.text),
            "File changed since opening"
        );
        Ok(())
    }

    pub async fn save(&self, text: String) -> Result<Self> {
        ensure!(!text.contains('\0'), "Cannot save binary data as text");
        ensure!(
            text.len() <= EDIT_LIMIT as usize,
            "The edited file exceeds 5 MiB"
        );
        let bytes = self.encode(&text);
        let size = bytes.len() as u64;
        ensure!(size <= EDIT_LIMIT, "The edited file exceeds 5 MiB");
        let name = &self.item.name;
        let item = match &self.location {
            Location::Local(dir) => {
                let path = dir.join(name);
                let metadata = tokio::fs::symlink_metadata(&path).await?;
                self.item.check_local(&metadata)?;
                ensure!(!metadata.permissions().readonly(), "File is read-only");
                let writable = tokio::fs::OpenOptions::new()
                    .write(true)
                    .open(&path)
                    .await?;
                self.item.check_local(&writable.metadata().await?)?;
                drop(writable);
                let temp = NamedTempFile::new_in(dir)?;
                let mut out = tokio::fs::File::from_std(temp.reopen()?);
                out.write_all(&bytes).await?;
                out.flush().await?;
                out.set_permissions(metadata.permissions()).await?;
                out.sync_all().await?;
                drop(out);
                self.check_original().await?;
                self.item
                    .check_local(&tokio::fs::symlink_metadata(&path).await?)?;
                let saved = temp.persist(path)?;
                Entry::local(name.clone(), &saved.metadata()?)?
            }
            Location::Files(server, dir) => {
                server
                    .upload(dir, name, size, Some(&self.item), async |mut file| {
                        server.preserve_mode(dir, name, &mut file).await?;
                        file.write_all(&bytes).await?;
                        file.finish().await?;
                        self.check_original().await
                    })
                    .await?
            }
            Location::S3(remote, bucket, prefix) => {
                let client = &remote.client;
                let key = format!("{prefix}{name}");
                let etag = checked_etag(self.item.etag.as_deref())?;
                let head = client
                    .head_object()
                    .bucket(bucket)
                    .key(&key)
                    .if_match(etag)
                    .send()
                    .await?;
                let tags = encoded_tags(client, bucket, &key, head.version_id).await?;
                let saved = client
                    .put_object()
                    .bucket(bucket)
                    .key(key)
                    .if_match(etag)
                    .set_metadata(head.metadata)
                    .set_content_type(head.content_type)
                    .set_content_encoding(head.content_encoding)
                    .set_content_language(head.content_language)
                    .set_content_disposition(head.content_disposition)
                    .set_cache_control(head.cache_control)
                    .set_website_redirect_location(head.website_redirect_location)
                    .set_expires(
                        head.expires_string
                            .as_deref()
                            .map(|s| DateTime::from_str(s, DateTimeFormat::HttpDate))
                            .transpose()?,
                    )
                    .set_storage_class(head.storage_class)
                    .set_server_side_encryption(head.server_side_encryption)
                    .set_ssekms_key_id(head.ssekms_key_id)
                    .set_bucket_key_enabled(head.bucket_key_enabled)
                    .set_tagging(tags)
                    .body(ByteStream::from(bytes))
                    .send()
                    .await?;
                Entry {
                    etag: Some(checked_etag(saved.e_tag())?.to_owned()),
                    size,
                    modified: None,
                    ..self.item.clone()
                }
            }
        };
        Ok(Self {
            location: self.location.clone(),
            item,
            text,
            bom: self.bom,
            crlf: self.crlf,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[tokio::test]
    async fn save_never_recreates_a_removed_file_or_replaces_a_readonly_file() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let dir = Location::Local(temp.path().into());
        let path = temp.path().join("settings");
        fs::write(&path, "original")?;
        let file = dir.read_text("settings").await?.unwrap();
        let permissions = fs::metadata(&path)?.permissions();
        let mut readonly = permissions.clone();
        readonly.set_readonly(true);
        fs::set_permissions(&path, readonly)?;
        assert!(file.save("changed".into()).await.is_err());
        assert_eq!(fs::read_to_string(&path)?, "original");
        fs::set_permissions(&path, permissions)?;
        fs::remove_file(&path)?;
        assert!(file.save("changed".into()).await.is_err());
        assert!(dir.list().await?.is_empty());
        Ok(())
    }

    #[tokio::test]
    async fn full_document_round_trip_preserves_encoding_permissions_and_stale_edits() -> Result<()>
    {
        let temp = tempfile::tempdir()?;
        let dir = Location::Local(temp.path().into());
        let path = temp.path().join("test");
        let body = "ключ=雪\r\n".repeat(9000);
        fs::write(&path, format!("\u{feff}{body}"))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&path, fs::Permissions::from_mode(0o750))?;
        }
        let file = dir.read_text("test").await?.unwrap();
        assert_eq!(file.text(), body.replace('\r', ""));
        let saved = file.save(format!("{}ok\n", file.text())).await?;
        assert_eq!(fs::read_to_string(&path)?, format!("\u{feff}{body}ok\r\n"));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(fs::metadata(&path)?.permissions().mode() & 0o777, 0o750);
        }
        assert!(file.save("stale".into()).await.is_err());
        let next = saved.save("second\n".into()).await?;
        fs::write(&path, "\u{feff}edited\r\n")?;
        assert!(next.save("stale".into()).await.is_err());
        assert_eq!(fs::read_to_string(&path)?, "\u{feff}edited\r\n");
        assert_eq!(dir.list().await?.len(), 1);
        Ok(())
    }

    #[tokio::test]
    async fn editing_empty_binary_and_oversize_files() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let dir = Location::Local(temp.path().into());
        let path = temp.path().join("test");
        for binary in [b"\x00".as_slice(), b"\xff"] {
            fs::write(&path, binary)?;
            assert!(dir.read_text("test").await?.is_none());
        }
        fs::write(&path, "")?;
        let empty = dir.read_text("test").await?.unwrap();
        assert_eq!(empty.text(), "");
        let huge = "x".repeat(EDIT_LIMIT as usize + 1);
        assert!(empty.save(huge.clone()).await.is_err());
        assert!(empty.save("x\0y".into()).await.is_err());
        assert_eq!(fs::read(&path)?, b"");
        empty.save("ok".into()).await?;
        fs::write(&path, huge)?;
        assert!(dir.read_text("test").await.is_err());
        assert!(dir.read_text("../test").await.is_err());
        Ok(())
    }

    #[tokio::test]
    #[ignore = "requires the local S3 test server"]
    async fn edit_object_preserves_metadata_and_checks_revision() -> Result<()> {
        let root = crate::storage::test_root().await?;
        let bucket = format!("ow-edit-{}", uuid::Uuid::new_v4());
        root.create(&bucket).await?;
        let dir = root.child(&bucket)?;
        let target = dir.object("file.json")?;
        let client = &target.remote.client;
        client
            .put_object()
            .bucket(&bucket)
            .key(&target.key)
            .metadata("author", "OW")
            .content_type("application/json")
            .tagging("env=test")
            .cache_control("no-cache")
            .body(ByteStream::from_static(b"{}"))
            .send()
            .await?;
        let file = dir.read_text(&target.key).await?.unwrap();
        let updated = file.save("[]".into()).await?;
        assert!(file.save("stale".into()).await.is_err());
        updated.save("[1]".into()).await?;
        assert_eq!(dir.read_text(&target.key).await?.unwrap().text(), "[1]");
        assert_eq!(target.tags().await?["env"], "test");
        let meta = target.metadata().await?;
        for (k, v) in [
            ("Content type", "application/json"),
            ("Cache control", "no-cache"),
            ("x-amz-meta-author", "OW"),
        ] {
            assert!(meta.contains(&(k.into(), v.into())));
        }
        dir.remove(&dir.list().await?[0]).await?;
        client.delete_bucket().bucket(&bucket).send().await?;
        Ok(())
    }
}
