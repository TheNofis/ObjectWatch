use super::{Location, s3::checked_etag};
use crate::model::{Entry, Kind, validate_name};
use anyhow::{Result, ensure};
use tokio::io::AsyncReadExt;

pub const PREVIEW_LIMIT: u64 = 64 * 1024;

impl Location {
    pub async fn preview(&self, item: &Entry) -> Result<String> {
        ensure!(item.kind == Kind::File, "Select a file");
        validate_name(&item.name)?;
        if item.size == 0 {
            return Ok(String::new());
        }
        let data = self.read_bytes(item, PREVIEW_LIMIT).await?;
        let content = match std::str::from_utf8(&data) {
            Ok(s) => s,
            Err(e) if e.error_len().is_none() && item.size > PREVIEW_LIMIT => {
                std::str::from_utf8(&data[..e.valid_up_to()])?
            }
            Err(_) => anyhow::bail!("Preview supports UTF-8 text files"),
        };
        ensure!(!content.contains('\0'), "Preview supports text files only");
        Ok(content.to_owned())
    }

    pub(super) async fn read_bytes(&self, item: &Entry, limit: u64) -> Result<Vec<u8>> {
        let complete = item.size <= limit;
        let read_limit = if complete { item.size + 1 } else { limit };
        let mut data = vec![];
        match self {
            Self::Files(server, dir) => {
                server.check(dir, item).await?;
                let mut file = server.open(dir, &item.name, false).await?;
                data.resize(item.size.min(limit) as usize, 0);
                let mut rest = &mut data[..];
                while !rest.is_empty() {
                    let n = file.read(rest).await?;
                    ensure!(n > 0, "Server file ended unexpectedly");
                    rest = &mut rest[n..];
                }
                if complete {
                    ensure!(
                        file.read(&mut [0]).await? == 0,
                        "Server file grew during read"
                    );
                    file.finish().await?;
                }
            }
            Self::Local(dir) => {
                item.open_local(dir)
                    .await?
                    .take(read_limit)
                    .read_to_end(&mut data)
                    .await?;
            }
            Self::S3(remote, bucket, prefix) => {
                remote
                    .client
                    .get_object()
                    .bucket(bucket)
                    .key(format!("{prefix}{}", item.name))
                    .if_match(checked_etag(item.etag.as_deref())?)
                    .set_range((!complete).then(|| format!("bytes=0-{}", limit - 1)))
                    .send()
                    .await?
                    .body
                    .into_async_read()
                    .take(read_limit)
                    .read_to_end(&mut data)
                    .await?;
            }
        }
        ensure!(
            data.len() as u64 == item.size.min(limit),
            "File size changed during read"
        );
        Ok(data)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn preview_stops_at_a_character_boundary_and_rejects_binary() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let local = Location::Local(temp.path().into());
        let file = temp.path().join("preview");
        let body = "a".repeat(PREVIEW_LIMIT as usize - 1);
        std::fs::write(&file, format!("{body}雪"))?;
        assert_eq!(local.preview(&local.list().await?[0]).await?, body);
        std::fs::write(&file, b"a\0b")?;
        assert!(local.preview(&local.list().await?[0]).await.is_err());
        Ok(())
    }
}
