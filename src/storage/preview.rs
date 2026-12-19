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
        let mut data = vec![];
        match self {
            Self::Files(server, dir) => {
                server.check(dir, item).await?;
                let mut file = server.open(dir, &item.name, false).await?;
                data.resize(item.size.min(PREVIEW_LIMIT) as usize, 0);
                let mut rest = &mut data[..];
                while !rest.is_empty() {
                    let n = file.read(rest).await?;
                    ensure!(n > 0, "Server file ended unexpectedly");
                    rest = &mut rest[n..];
                }
                if item.size <= PREVIEW_LIMIT {
                    file.finish().await?;
                }
            }
            Self::Local(dir) => {
                item.open_local(dir)
                    .await?
                    .take(PREVIEW_LIMIT)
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
                    .range(format!("bytes=0-{}", PREVIEW_LIMIT - 1))
                    .send()
                    .await?
                    .body
                    .into_async_read()
                    .take(PREVIEW_LIMIT)
                    .read_to_end(&mut data)
                    .await?;
            }
        }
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
