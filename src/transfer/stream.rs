use super::{Progress, Transfer};
use crate::{
    model::Entry,
    storage::{Location, ServerFile, s3::checked_etag},
};
use anyhow::{Context, Result, ensure};
use std::{collections::HashMap, sync::atomic::Ordering::Relaxed, time::Duration};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt};

pub(super) struct Input {
    stream: Source,
    pub(super) headers: Headers,
}

pub(super) enum Output {
    Local(tokio::fs::File),
    Server(ServerFile),
}

enum Source {
    Reader(Box<dyn AsyncRead + Unpin + Send>),
    Server(Option<ServerFile>),
}

impl Input {
    pub(super) async fn read_limited(
        &mut self,
        buf: &mut [u8],
        progress: &Progress,
    ) -> Result<usize> {
        progress.ready().await?;
        let limit = progress.limit.load(Relaxed);
        let len = if limit == 0 {
            buf.len()
        } else {
            buf.len().min((limit / 10).max(1) as usize)
        };
        let n = self.read(&mut buf[..len]).await?;
        if limit != 0 {
            tokio::time::sleep(Duration::from_secs_f64(n as f64 / limit as f64)).await;
        }
        Ok(n)
    }

    pub(super) async fn read(&mut self, buf: &mut [u8]) -> Result<usize> {
        match &mut self.stream {
            Source::Reader(reader) => Ok(reader.read(buf).await?),
            Source::Server(file) => {
                let Some(stream) = file.as_mut() else {
                    return Ok(0);
                };
                let n = stream.read(buf).await?;
                if n == 0 {
                    // FTP reports transfer failures on the control connection after data EOF.
                    file.take().unwrap().finish().await?;
                }
                Ok(n)
            }
        }
    }
}

#[derive(Default)]
pub(super) struct Headers {
    pub(super) content_type: Option<String>,
    pub(super) metadata: Option<HashMap<String, String>>,
    pub(super) encoding: Option<String>,
    pub(super) language: Option<String>,
    pub(super) disposition: Option<String>,
    pub(super) cache: Option<String>,
    pub(super) tagged: bool,
    pub(super) version: Option<String>,
}

impl Transfer {
    pub(super) async fn input(&self) -> Result<Input> {
        let name = &self.item.name;
        let stream = match &self.from {
            Location::Files(server, dir) => {
                server.check(dir, &self.item).await?;
                Source::Server(Some(server.open(dir, name, false).await?))
            }
            Location::Local(dir) => Source::Reader(Box::new(self.item.open_local(dir).await?)),
            Location::S3(remote, bucket, prefix) => {
                let object = remote
                    .client
                    .get_object()
                    .bucket(bucket)
                    .key(format!("{prefix}{name}"))
                    .set_version_id(self.version.clone())
                    .if_match(checked_etag(self.item.etag.as_deref())?)
                    .send()
                    .await?;
                return Ok(Input {
                    stream: Source::Reader(Box::new(object.body.into_async_read())),
                    headers: Headers {
                        content_type: object.content_type,
                        metadata: object.metadata,
                        encoding: object.content_encoding,
                        language: object.content_language,
                        disposition: object.content_disposition,
                        cache: object.cache_control,
                        tagged: object.tag_count.unwrap_or(0) > 0,
                        version: object.version_id,
                    },
                });
            }
        };
        Ok(Input {
            stream,
            headers: Headers {
                content_type: mime_guess::from_path(name).first_raw().map(String::from),
                ..Headers::default()
            },
        })
    }

    pub(super) async fn check_source(&self) -> Result<()> {
        if let Location::Files(server, dir) = &self.from {
            return server.check(dir, &self.item).await;
        }
        if let Location::Local(dir) = &self.from {
            let meta = tokio::fs::symlink_metadata(dir.join(&self.item.name)).await?;
            self.item.check_local(&meta)?;
        }
        Ok(())
    }

    pub(super) async fn copy_to(
        &self,
        input: &mut Input,
        progress: &Progress,
        mut output: Output,
    ) -> Result<()> {
        let mut buf = vec![0; 256 * 1024];
        loop {
            let n = input.read_limited(&mut buf, progress).await?;
            if n == 0 {
                break;
            }
            ensure!(
                n as u64 <= self.item.size.saturating_sub(progress.bytes.load(Relaxed)),
                "Source exceeded its listed size"
            );
            match &mut output {
                Output::Local(file) => file.write_all(&buf[..n]).await?,
                Output::Server(file) => file.write_all(&buf[..n]).await?,
            }
            progress.bytes.fetch_add(n as u64, Relaxed);
        }
        ensure!(
            progress.bytes.load(Relaxed) == self.item.size,
            "Source size changed during transfer"
        );
        match output {
            Output::Server(file) => file.finish().await?,
            Output::Local(mut file) => {
                file.flush().await?;
                file.sync_all().await?;
            }
        }
        self.check_source().await?;
        progress.ready().await
    }

    pub(crate) async fn matches(&self, other: &Entry) -> Result<bool> {
        if self.item.size != other.size {
            return Ok(false);
        }
        let opposite = Self::new(self.to.clone(), other.clone(), self.from.clone());
        let (mut left, mut right) = tokio::try_join!(self.input(), opposite.input())?;
        let mut remaining = self.item.size;
        let mut a = vec![0; 128 * 1024];
        let mut b = vec![0; a.len()];
        loop {
            let n = left.read(&mut a).await?;
            if n == 0 {
                ensure!(
                    remaining == 0 && right.read(&mut b[..1]).await? == 0,
                    "File size changed during comparison"
                );
                tokio::try_join!(self.check_source(), opposite.check_source())?;
                return Ok(true);
            }
            remaining = remaining
                .checked_sub(n as u64)
                .context("Source grew during comparison")?;
            let mut used = 0;
            while used < n {
                let count = right.read(&mut b[used..n]).await?;
                ensure!(count > 0, "Destination size changed during comparison");
                used += count;
            }
            if a[..n] != b[..n] {
                return Ok(false);
            }
        }
    }
}
