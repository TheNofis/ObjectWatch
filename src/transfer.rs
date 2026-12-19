use crate::storage::{Entry, Kind, Location, file_time, validate_name};
use anyhow::{Context, Result, bail, ensure};
use aws_sdk_s3::{
    error::ProvideErrorMetadata,
    primitives::ByteStream,
    types::{CompletedMultipartUpload, CompletedPart},
};
use std::{
    collections::HashMap,
    io::ErrorKind,
    path::Path,
    sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed},
    time::Duration,
};
use tempfile::NamedTempFile;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt};

#[derive(Default)]
pub struct Progress {
    pub bytes: AtomicU64,
    pub paused: AtomicBool,
    pub cancelled: AtomicBool,
    pub limit: AtomicU64,
}

impl Progress {
    async fn ready(&self) -> Result<()> {
        while self.paused.load(Relaxed) && !self.cancelled.load(Relaxed) {
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        ensure!(!self.cancelled.load(Relaxed), "Cancelled");
        Ok(())
    }

    async fn read(&self, source: &mut Input, buf: &mut [u8]) -> Result<usize> {
        self.ready().await?;
        let limit = self.limit.load(Relaxed);
        let len = if limit == 0 {
            buf.len()
        } else {
            buf.len().min((limit / 10).max(1) as usize)
        };
        let n = source.stream.read(&mut buf[..len]).await?;
        if limit != 0 {
            tokio::time::sleep(Duration::from_secs_f64(n as f64 / limit as f64)).await;
        }
        Ok(n)
    }
}

#[derive(Clone)]
pub struct Transfer {
    pub from: Location,
    pub item: Entry,
    pub to: Location,
    pub name: String,
    pub replace: bool,
    pub move_source: bool,
}

struct Input {
    stream: Box<dyn AsyncRead + Unpin + Send>,
    content_type: Option<String>,
    metadata: Option<HashMap<String, String>>,
}

#[derive(Debug)]
pub struct Conflict;
impl std::fmt::Display for Conflict {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("File exists")
    }
}
impl std::error::Error for Conflict {}

async fn ensure_directory(path: &Path) -> Result<()> {
    let parents = path.ancestors().collect::<Vec<_>>();
    for dir in parents.into_iter().rev() {
        if dir.as_os_str().is_empty() {
            continue;
        }
        if let Err(e) = tokio::fs::create_dir(dir).await
            && e.kind() != ErrorKind::AlreadyExists
        {
            return Err(e.into());
        }
        ensure!(
            tokio::fs::symlink_metadata(dir).await?.is_dir(),
            "{} is not a regular directory",
            dir.display()
        );
    }
    Ok(())
}

impl Transfer {
    pub fn new(from: Location, item: Entry, to: Location) -> Self {
        Self {
            from,
            to,
            name: item.name.clone(),
            item,
            replace: false,
            move_source: false,
        }
    }

    async fn input(&self) -> Result<Input> {
        let name = &self.item.name;
        match &self.from {
            Location::Local(dir) => {
                let path = dir.join(name);
                let meta = tokio::fs::symlink_metadata(&path).await?;
                ensure!(
                    meta.is_file()
                        && meta.len() == self.item.size
                        && file_time(&meta) == self.item.modified,
                    "Source changed. Refresh and retry"
                );
                Ok(Input {
                    stream: Box::new(tokio::fs::File::open(path).await?),
                    content_type: mime_guess::from_path(name).first_raw().map(String::from),
                    metadata: None,
                })
            }
            Location::S3(remote, bucket, prefix) => {
                let object = remote
                    .client
                    .get_object()
                    .bucket(bucket)
                    .key(format!("{prefix}{name}"))
                    .set_if_match(self.item.etag.clone())
                    .send()
                    .await?;
                Ok(Input {
                    stream: Box::new(object.body.into_async_read()),
                    content_type: object.content_type,
                    metadata: object.metadata,
                })
            }
        }
    }

    pub async fn run(&self, progress: &Progress) -> Result<()> {
        validate_name(&self.item.name)?;
        validate_name(&self.name)?;
        ensure!(
            !self.to.is_root() && self.item.kind != Kind::Bucket,
            "Choose a destination folder"
        );
        ensure!(
            !self.from.same_folder(&self.to) || self.item.name != self.name,
            "Source and destination are identical"
        );
        progress.ready().await?;
        if self.item.kind == Kind::Folder {
            match &self.to {
                Location::Local(p) => ensure_directory(&p.join(&self.name)).await?,
                _ => self.to.create(&self.name).await?,
            }
            return Ok(());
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
                if dest.try_exists()? && !self.replace {
                    return Err(Conflict.into());
                }
                let mut input = self.input().await?;
                let temp = NamedTempFile::new_in(dir)?;
                let mut out = tokio::fs::File::from_std(temp.reopen()?);
                let mut buf = vec![0; 256 * 1024];
                loop {
                    let n = progress.read(&mut input, &mut buf).await?;
                    if n == 0 {
                        break;
                    }
                    out.write_all(&buf[..n]).await?;
                    progress.bytes.fetch_add(n as u64, Relaxed);
                }
                ensure!(
                    progress.bytes.load(Relaxed) == self.item.size,
                    "Source size changed during transfer"
                );
                out.flush().await?;
                out.sync_all().await?;
                drop(out);
                progress.ready().await?;
                if self.replace {
                    temp.persist(dest)?;
                } else if let Err(err) = temp.persist_noclobber(dest) {
                    if err.error.kind() == ErrorKind::AlreadyExists {
                        return Err(Conflict.into());
                    }
                    return Err(err.into());
                }
            }
            Location::S3(remote, bucket, prefix) => {
                let key = format!("{prefix}{}", self.name);
                let client = &remote.client;
                if !self.replace {
                    match client.head_object().bucket(bucket).key(&key).send().await {
                        Ok(_) => return Err(Conflict.into()),
                        Err(e) if e.raw_response().is_some_and(|r| r.status().as_u16() == 404) => {
                            ()
                        }
                        Err(e) => return Err(e.into()),
                    }
                }
                let input = self.input().await?;
                self.upload(input, progress).await?;
            }
        }
        if self.move_source {
            progress.ready().await?;
            if let Location::Local(dir) = &self.from {
                let meta = tokio::fs::symlink_metadata(dir.join(&self.item.name)).await?;
                ensure!(
                    meta.is_file()
                        && meta.len() == self.item.size
                        && file_time(&meta) == self.item.modified,
                    "Copied, but the original file changed. It was kept."
                );
            }
            self.from
                .remove(&self.item)
                .await
                .context("Copied, but could not delete source")?;
        }
        Ok(())
    }

    pub async fn matches(&self, other: &Entry) -> Result<bool> {
        if self.item.size != other.size {
            return Ok(false);
        }
        let opposite = Self::new(self.to.clone(), other.clone(), self.from.clone());
        let (mut left, mut right) = tokio::try_join!(self.input(), opposite.input())?;
        let mut a = vec![0; 128 * 1024];
        let mut b = vec![0; a.len()];
        loop {
            let n = left.stream.read(&mut a).await?;
            if n == 0 {
                return Ok(right.stream.read(&mut b[..1]).await? == 0);
            }
            right.stream.read_exact(&mut b[..n]).await?;
            if a[..n] != b[..n] {
                return Ok(false);
            }
        }
    }

    async fn upload(&self, mut input: Input, progress: &Progress) -> Result<()> {
        let Location::S3(remote, bucket, prefix) = &self.to else {
            unreachable!()
        };
        let client = &remote.client;
        let key = format!("{prefix}{}", self.name);
        let guard = (!self.replace).then(|| "*".to_string());
        let size = self.item.size;
        let part_size = size.div_ceil(10_000).max(8 * 1024 * 1024);
        ensure!(
            part_size <= 512 * 1024 * 1024,
            "Object exceeds the supported part size"
        );
        let mut buf = vec![0; part_size.min(size) as usize];
        if size <= part_size {
            read_part(&mut input, &mut buf, progress, true).await?;
            let result = client
                .put_object()
                .bucket(bucket)
                .key(&key)
                .set_content_type(input.content_type)
                .set_metadata(input.metadata)
                .set_if_none_match(guard)
                .body(ByteStream::from(buf))
                .send()
                .await;
            if let Err(e) = &result
                && e.as_service_error().and_then(|e| e.code()) == Some("PreconditionFailed")
            {
                return Err(Conflict.into());
            }
            result?;
            progress.bytes.store(size, Relaxed);
            return Ok(());
        }
        let upload = client
            .create_multipart_upload()
            .bucket(bucket)
            .key(&key)
            .set_content_type(input.content_type.take())
            .set_metadata(input.metadata.take())
            .send()
            .await?;
        let id = upload.upload_id().context("Missing multipart upload ID")?;
        let result: Result<()> = async {
            let mut completed = CompletedMultipartUpload::builder();
            let mut remaining = size;
            for number in 1..=size.div_ceil(part_size) {
                let len = part_size.min(remaining);
                buf.resize(len as usize, 0);
                read_part(&mut input, &mut buf, progress, len == remaining).await?;
                let part = client
                    .upload_part()
                    .bucket(bucket)
                    .key(&key)
                    .upload_id(id)
                    .part_number(number as i32)
                    .body(ByteStream::from(std::mem::take(&mut buf)))
                    .send()
                    .await?;
                completed = completed.parts(
                    CompletedPart::builder()
                        .set_e_tag(part.e_tag)
                        .set_checksum_crc32(part.checksum_crc32)
                        .set_checksum_crc32_c(part.checksum_crc32_c)
                        .set_checksum_crc64_nvme(part.checksum_crc64_nvme)
                        .set_checksum_sha1(part.checksum_sha1)
                        .set_checksum_sha256(part.checksum_sha256)
                        .part_number(number as i32)
                        .build(),
                );
                progress.bytes.fetch_add(len, Relaxed);
                remaining -= len;
            }
            progress.ready().await?;
            let result = client
                .complete_multipart_upload()
                .bucket(bucket)
                .key(&key)
                .upload_id(id)
                .set_if_none_match(guard)
                .multipart_upload(completed.build())
                .send()
                .await;
            if let Err(error) = &result
                && error
                    .raw_response()
                    .is_some_and(|r| r.status().as_u16() == 412)
            {
                return Err(Conflict.into());
            }
            result?;
            Ok(())
        }
        .await;
        if let Err(error) = result {
            client
                .abort_multipart_upload()
                .bucket(bucket)
                .key(&key)
                .upload_id(id)
                .send()
                .await
                .with_context(|| format!("{error:#}. Failed to abort upload {id}"))?;
            return Err(error);
        }
        Ok(())
    }
}

async fn read_part(
    input: &mut Input,
    buf: &mut [u8],
    progress: &Progress,
    last: bool,
) -> Result<()> {
    let mut offset = 0;
    while offset < buf.len() {
        let n = progress.read(input, &mut buf[offset..]).await?;
        ensure!(n != 0, "Source file became shorter during upload");
        offset += n;
    }
    if last && input.stream.read(&mut [0]).await? != 0 {
        bail!("Source file grew during upload")
    }
    progress.ready().await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        profile::{Keys, Profile},
        storage::Remote,
    };
    use std::{fs, sync::Arc};

    #[tokio::test]
    async fn cancellation_and_conflicts_preserve_destination() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let source = temp.path().join("source");
        fs::create_dir(&source)?;
        fs::write(source.join("item"), vec![1; 1024])?;
        let dest = temp.path().join("item");
        fs::write(&dest, b"original")?;
        let from = Location::Local(source);
        let mut job = Transfer::new(
            from.clone(),
            from.list().await?.remove(0),
            Location::Local(temp.path().into()),
        );
        let progress = Progress::default();
        assert!(job.run(&progress).await.unwrap_err().is::<Conflict>());
        job.replace = true;
        progress.limit.store(512, Relaxed);
        let (r, ()) = tokio::join!(job.run(&progress), async {
            tokio::time::sleep(Duration::from_millis(150)).await;
            progress.cancelled.store(true, Relaxed);
        });
        assert!(r.is_err());
        assert_eq!(fs::read(dest)?, b"original");
        assert_eq!(fs::read_dir(temp.path())?.count(), 2);
        Ok(())
    }

    #[tokio::test]
    #[ignore = "requires moto_server on 127.0.0.1:19856"]
    async fn s3_round_trip() -> Result<()> {
        let profile = Profile {
            name: "Test".into(),
            endpoint: "http://127.0.0.1:19856".into(),
            region: "us-east-1".into(),
            path_style: true,
            ..Profile::default()
        };
        let client = profile
            .connect(Some(Keys {
                access: "test".into(),
                secret: "test".into(),
                token: String::new(),
            }))
            .await?;
        let root = Location::S3(
            Arc::new(Remote { client, profile }),
            String::new(),
            String::new(),
        );
        let bucket = format!("ow-test-{}", uuid::Uuid::new_v4());
        root.create(&bucket).await?;
        let bucket_item = root
            .list()
            .await?
            .into_iter()
            .find(|f| f.name == bucket)
            .unwrap();
        let base = root.child(&bucket)?;
        base.create("folder").await?;
        let folder = base.list().await?.remove(0);
        let remote = base.child(&folder.name)?;
        let temp = tempfile::tempdir()?;
        let local = Location::Local(temp.path().into());
        for size in [0, 1234, 9_000_000] {
            let name = "snow + 雪.bin";
            let path = temp.path().join(name);
            let data = vec![42; size];
            fs::write(&path, &data)?;
            let item = local.list().await?.remove(0);
            let upload = Transfer::new(local.clone(), item, remote.clone());
            upload.run(&Progress::default()).await?;
            assert!(
                upload
                    .run(&Progress::default())
                    .await
                    .unwrap_err()
                    .is::<Conflict>()
            );
            let object = remote.list().await?.remove(0);
            assert_eq!(object.name, name);
            assert_eq!(object.size, size as u64);
            let url = remote.link(name, 300).await?;
            assert!(url.contains("X-Amz-Signature=") && url.contains("X-Amz-Expires=300"));
            fs::remove_file(&path)?;
            Transfer::new(remote.clone(), object.clone(), local.clone())
                .run(&Progress::default())
                .await?;
            assert_eq!(fs::read(&path)?, data);
            remote.remove(&object).await?;
        }
        base.remove(&folder).await?;
        root.remove(&bucket_item).await?;
        Ok(())
    }
}
