use crate::{
    files::ServerFile,
    storage::{Entry, Kind, Location, copy_source, validate_name},
};
use anyhow::{Context, Result, bail, ensure};
use aws_sdk_s3::{
    primitives::ByteStream,
    types::{CompletedMultipartUpload, CompletedPart},
};
use std::{
    collections::HashMap,
    io::ErrorKind,
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::Relaxed},
    },
    time::Duration,
};
use tempfile::NamedTempFile;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt};

#[derive(Debug)]
pub struct Cancelled;
impl std::fmt::Display for Cancelled {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("Cancelled")
    }
}
impl std::error::Error for Cancelled {}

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
        ensure!(!self.cancelled.load(Relaxed), Cancelled);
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
        let n = source.read(&mut buf[..len]).await?;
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
    pub replace: Option<Entry>,
    pub version: Option<String>,
    pub move_source: bool,
    cleanup: Option<Arc<MoveCleanup>>,
}

struct MoveCleanup {
    remaining: AtomicUsize,
    folders: Vec<Location>,
}

struct Input {
    stream: Source,
    headers: Headers,
}

enum Output {
    Local(tokio::fs::File),
    Server(ServerFile),
}

enum Source {
    Reader(Box<dyn AsyncRead + Unpin + Send>),
    Server(Option<ServerFile>),
}

impl Input {
    async fn read(&mut self, buf: &mut [u8]) -> Result<usize> {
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
struct Headers {
    content_type: Option<String>,
    metadata: Option<HashMap<String, String>>,
    encoding: Option<String>,
    language: Option<String>,
    disposition: Option<String>,
    cache: Option<String>,
    tagged: bool,
    version: Option<String>,
}

async fn encoded_tags(
    client: &aws_sdk_s3::Client,
    bucket: &str,
    key: &str,
    version: Option<String>,
) -> Result<Option<String>> {
    let tags = client
        .get_object_tagging()
        .bucket(bucket)
        .key(key)
        .set_version_id(version)
        .send()
        .await?
        .tag_set;
    Ok((!tags.is_empty()).then(|| {
        url::form_urlencoded::Serializer::new(String::new())
            .extend_pairs(tags.iter().map(|t| (t.key(), t.value())))
            .finish()
    }))
}

#[derive(Debug)]
pub struct Conflict(pub Entry);
impl std::fmt::Display for Conflict {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("File exists")
    }
}
impl std::error::Error for Conflict {}

async fn ensure_directory(path: &Path) -> Result<()> {
    let parents = path.ancestors().collect::<Vec<_>>();
    for dir in parents.into_iter().rev() {
        if dir.parent().is_none() {
            continue;
        }
        if !tokio::fs::try_exists(dir).await?
            && let Err(e) = tokio::fs::create_dir(dir).await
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
            replace: None,
            version: None,
            move_source: false,
            cleanup: None,
        }
    }

    pub fn clean_up_after_move(files: &mut [Transfer], folders: Vec<Location>) {
        if folders.is_empty() {
            return;
        }
        let group = Arc::new(MoveCleanup {
            remaining: AtomicUsize::new(files.len()),
            folders,
        });
        for file in files {
            file.cleanup = Some(group.clone())
        }
    }

    async fn input(&self) -> Result<Input> {
        let name = &self.item.name;
        let stream = match &self.from {
            Location::Files(server, dir) => {
                server.check(dir, &self.item).await?;
                Source::Server(Some(server.open(dir, name, false).await?))
            }
            Location::Local(dir) => {
                let path = dir.join(name);
                let meta = tokio::fs::symlink_metadata(&path).await?;
                self.item.check_local(&meta)?;
                let file = tokio::fs::File::open(path).await?;
                self.item.check_local(&file.metadata().await?)?;
                Source::Reader(Box::new(file))
            }
            Location::S3(remote, bucket, prefix) => {
                let object = remote
                    .client
                    .get_object()
                    .bucket(bucket)
                    .key(format!("{prefix}{name}"))
                    .set_version_id(self.version.clone())
                    .set_if_match(self.item.etag.clone())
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

    async fn check_source(&self) -> Result<()> {
        if let Location::Files(server, dir) = &self.from {
            return server.check(dir, &self.item).await;
        }
        if let Location::Local(dir) = &self.from {
            let meta = tokio::fs::symlink_metadata(dir.join(&self.item.name)).await?;
            self.item.check_local(&meta)?;
        }
        Ok(())
    }

    async fn check_destination(&self) -> Result<()> {
        let current = match &self.to {
            Location::Files(server, dir) => {
                let found = server.entry(dir, &self.name).await?;
                ensure!(
                    found.as_ref().is_none_or(|e| e.kind == Kind::File),
                    "Destination is a folder"
                );
                found
            }
            Location::Local(dir) => match tokio::fs::symlink_metadata(dir.join(&self.name)).await {
                Err(e) if e.kind() == ErrorKind::NotFound => None,
                result => {
                    let meta = result?;
                    ensure!(meta.is_file(), "Destination is not a regular file");
                    let entry = Entry::local(self.name.clone(), &meta)?;
                    ensure!(
                        entry.modified.is_some(),
                        "Cannot check destination modification time"
                    );
                    Some(entry)
                }
            },
            Location::S3(remote, bucket, prefix) => {
                match remote
                    .client
                    .head_object()
                    .bucket(bucket)
                    .key(format!("{prefix}{}", self.name))
                    .send()
                    .await
                {
                    Err(e) if e.raw_response().is_some_and(|r| r.status().as_u16() == 404) => None,
                    result => {
                        let head = result?;
                        Some(Entry {
                            name: self.name.clone(),
                            kind: Kind::File,
                            size: head.content_length().unwrap_or_default().max(0) as u64,
                            modified: head
                                .last_modified()
                                .and_then(|v| jiff::Timestamp::from_second(v.secs()).ok()),
                            etag: Some(
                                head.e_tag
                                    .context("Cannot safely replace an object without an ETag")?,
                            ),
                        })
                    }
                }
            }
        };
        if current != self.replace {
            let item = current.context("Destination was removed. Retry to copy again")?;
            return Err(Conflict(item).into());
        }
        Ok(())
    }

    async fn copy_to(
        &self,
        input: &mut Input,
        progress: &Progress,
        mut output: Output,
    ) -> Result<()> {
        let mut buf = vec![0; 256 * 1024];
        loop {
            let n = progress.read(input, &mut buf).await?;
            if n == 0 {
                break;
            }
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

    pub async fn run(&self, progress: &Progress) -> Result<()> {
        validate_name(&self.item.name)?;
        validate_name(&self.name)?;
        ensure!(
            self.version.is_none() || (matches!(self.to, Location::Local(_)) && !self.move_source),
            "A specific version can only be downloaded"
        );
        ensure!(
            !self.to.is_root() && self.item.kind != Kind::Bucket,
            "Choose a destination folder"
        );
        ensure!(
            !self.from.same_folder(&self.to) || self.item.name != self.name,
            "Source and destination are identical"
        );
        if let Location::S3(_, bucket, prefix) = &self.from
            && self.item.kind == Kind::File
        {
            ensure!(
                self.item.etag.is_some(),
                "Cannot check the source without an ETag"
            );
            // Two different endpoints can address the same underlying bucket.
            if self.move_source
                && let Location::S3(_, other, path) = &self.to
                && bucket == other
                && prefix == path
                && self.item.name == self.name
                && self
                    .replace
                    .as_ref()
                    .is_some_and(|e| self.item.etag == e.etag)
            {
                bail!(
                    "These connections may point to the same object. Copy to a different key first"
                )
            }
        }
        progress.ready().await?;
        if self.item.kind == Kind::Folder {
            match &self.to {
                Location::Local(p) => ensure_directory(&p.join(&self.name)).await?,
                Location::Files(server, path) => {
                    server
                        .ensure_directory(&format!("{path}{}/", self.name))
                        .await?
                }
                _ => self.to.create(&self.name).await?,
            }
            return self.finish_move(progress).await;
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
                self.check_destination().await?;
                let mut input = self.input().await?;
                let temp = NamedTempFile::new_in(dir)?;
                let out = tokio::fs::File::from_std(temp.reopen()?);
                self.copy_to(&mut input, progress, Output::Local(out))
                    .await?;
                if self.replace.is_some() {
                    self.check_destination().await?;
                    temp.persist(dest)?;
                } else {
                    temp.persist_noclobber(dest)?;
                }
            }
            Location::Files(server, dir) => {
                server.ensure_directory(dir).await?;
                self.check_destination().await?;
                // Multiple hostnames or protocols can expose the same underlying file.
                if self.move_source
                    && let Location::Files(_, source) = &self.from
                    && source == dir
                    && self.name == self.item.name
                    && let Some(existing) = &self.replace
                    && self.matches(existing).await?
                {
                    bail!(
                        "These connections may point to the same file. Copy to a different name first"
                    );
                }
                let mut input = self.input().await?;
                let temp = format!("ow-{}.part", uuid::Uuid::new_v4());
                let out = server.open(dir, &temp, true).await?;
                let result = async {
                    self.copy_to(&mut input, progress, Output::Server(out))
                        .await?;
                    server
                        .publish(
                            dir,
                            &temp,
                            &self.name,
                            self.item.size,
                            self.replace.as_ref(),
                        )
                        .await
                }
                .await;
                if let Err(err) = result {
                    if let Err(cleanup) = server.discard(dir, &temp).await {
                        bail!("{err}. Could not clean up {temp}: {cleanup}");
                    }
                    return Err(err);
                }
            }
            Location::S3(..) => {
                self.check_destination().await?;
                self.upload(progress).await?;
            }
        }
        self.finish_move(progress).await
    }

    async fn finish_move(&self, progress: &Progress) -> Result<()> {
        if !self.move_source {
            return Ok(());
        }
        progress.ready().await?;
        if self.item.kind == Kind::File {
            self.from
                .remove(&self.item)
                .await
                .context("Copied, but could not delete source")?;
        }
        if let Some(cleanup) = &self.cleanup
            && cleanup.remaining.fetch_sub(1, Relaxed) == 1
        {
            for dir in cleanup.folders.iter().rev() {
                dir.remove_empty().await.with_context(|| {
                    format!("Moved files but could not clean up {}", dir.describe())
                })?;
            }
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
            let n = left.read(&mut a).await?;
            if n == 0 {
                return Ok(right.read(&mut b[..1]).await? == 0);
            }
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

    async fn source_tags(&self, headers: &Headers) -> Result<Option<String>> {
        if headers.tagged
            && let Location::S3(remote, b, p) = &self.from
        {
            return encoded_tags(
                &remote.client,
                b,
                &format!("{p}{}", self.item.name),
                headers.version.clone(),
            )
            .await;
        }
        Ok(None)
    }

    async fn upload(&self, progress: &Progress) -> Result<()> {
        let Location::S3(remote, bucket, prefix) = &self.to else {
            unreachable!()
        };
        let client = &remote.client;
        let key = format!("{prefix}{}", self.name);
        let guard = self.replace.is_none().then(|| "*".to_string());
        let etag = self.replace.as_ref().and_then(|e| e.etag.clone());
        let size = self.item.size;
        let source = match &self.from {
            Location::S3(src, b, p) if std::sync::Arc::ptr_eq(src, remote) => {
                let name = format!("{p}{}", self.item.name);
                Some((b.as_str(), name))
            }
            _ => None,
        };
        progress.ready().await?;
        if let Some((b, name)) = &source
            && size <= 5_000_000_000
        {
            client
                .copy_object()
                .bucket(bucket)
                .key(key)
                .copy_source(copy_source(b, name, None))
                .set_copy_source_if_match(self.item.etag.clone())
                .set_if_none_match(guard)
                .set_if_match(etag)
                .send()
                .await?;
            progress.bytes.store(size, Relaxed);
            return Ok(());
        }
        if source.is_none() && size <= 8 * 1024 * 1024 {
            let mut input = self.input().await?;
            let mut buf = vec![0; size as usize];
            read_part(&mut input, &mut buf, progress, true).await?;
            let tags = self.source_tags(&input.headers).await?;
            progress.ready().await?;
            self.check_source().await?;
            client
                .put_object()
                .bucket(bucket)
                .key(&key)
                .set_tagging(tags)
                .set_content_type(input.headers.content_type)
                .set_metadata(input.headers.metadata)
                .set_content_encoding(input.headers.encoding)
                .set_content_language(input.headers.language)
                .set_content_disposition(input.headers.disposition)
                .set_cache_control(input.headers.cache)
                .set_if_none_match(guard)
                .set_if_match(etag)
                .body(ByteStream::from(buf))
                .send()
                .await?;
            progress.bytes.store(size, Relaxed);
            return Ok(());
        }
        self.multipart(progress, source).await
    }

    async fn multipart(&self, progress: &Progress, source: Option<(&str, String)>) -> Result<()> {
        let Location::S3(remote, bucket, prefix) = &self.to else {
            unreachable!()
        };
        let client = &remote.client;
        let key = format!("{prefix}{}", self.name);
        let size = self.item.size;
        let part_size = size.div_ceil(10_000).max(8 * 1024 * 1024);
        let mut request = client.create_multipart_upload().bucket(bucket).key(&key);
        let mut input;
        let copy;
        if let Some((b, name)) = source {
            ensure!(
                part_size <= 5 * 1024 * 1024 * 1024,
                "Object exceeds the supported copy size"
            );
            let head = client
                .head_object()
                .bucket(b)
                .key(&name)
                .set_if_match(self.item.etag.clone())
                .send()
                .await?;
            request = request
                .set_tagging(encoded_tags(client, b, &name, head.version_id).await?)
                .set_content_type(head.content_type)
                .set_metadata(head.metadata)
                .set_content_encoding(head.content_encoding)
                .set_content_language(head.content_language)
                .set_cache_control(head.cache_control)
                .set_content_disposition(head.content_disposition)
                .set_website_redirect_location(head.website_redirect_location);
            copy = Some(copy_source(b, &name, None));
            input = None;
        } else {
            ensure!(
                part_size <= 512 * 1024 * 1024,
                "Object exceeds the supported part size"
            );
            let mut data = self.input().await?;
            let headers = std::mem::take(&mut data.headers);
            request = request
                .set_tagging(self.source_tags(&headers).await?)
                .set_content_type(headers.content_type)
                .set_metadata(headers.metadata)
                .set_content_encoding(headers.encoding)
                .set_content_language(headers.language)
                .set_content_disposition(headers.disposition)
                .set_cache_control(headers.cache);
            input = Some(data);
            copy = None;
        }
        let upload = request.send().await?;
        let id = upload.upload_id().context("Missing multipart upload ID")?;
        let result: Result<()> = async {
            let mut completed = CompletedMultipartUpload::builder();
            let mut remaining = size;
            for number in 1..=size.div_ceil(part_size) {
                let len = part_size.min(remaining);
                progress.ready().await?;
                let part = if let Some(source) = &copy {
                    let start = size - remaining;
                    let result = client
                        .upload_part_copy()
                        .bucket(bucket)
                        .key(&key)
                        .upload_id(id)
                        .part_number(number as i32)
                        .copy_source(source)
                        .set_copy_source_if_match(self.item.etag.clone())
                        .copy_source_range(format!("bytes={start}-{}", start + len - 1))
                        .send()
                        .await?
                        .copy_part_result
                        .context("Missing copy result")?;
                    CompletedPart::builder()
                        .set_e_tag(result.e_tag)
                        .set_checksum_crc32(result.checksum_crc32)
                        .set_checksum_crc32_c(result.checksum_crc32_c)
                        .set_checksum_crc64_nvme(result.checksum_crc64_nvme)
                        .set_checksum_sha1(result.checksum_sha1)
                        .set_checksum_sha256(result.checksum_sha256)
                } else {
                    let mut buf = vec![0; len as usize];
                    read_part(
                        input.as_mut().unwrap(),
                        &mut buf,
                        progress,
                        len == remaining,
                    )
                    .await?;
                    let part = client
                        .upload_part()
                        .bucket(bucket)
                        .key(&key)
                        .upload_id(id)
                        .part_number(number as i32)
                        .body(ByteStream::from(buf))
                        .send()
                        .await?;
                    CompletedPart::builder()
                        .set_e_tag(part.e_tag)
                        .set_checksum_crc32(part.checksum_crc32)
                        .set_checksum_crc32_c(part.checksum_crc32_c)
                        .set_checksum_crc64_nvme(part.checksum_crc64_nvme)
                        .set_checksum_sha1(part.checksum_sha1)
                        .set_checksum_sha256(part.checksum_sha256)
                };
                completed = completed.parts(part.part_number(number as i32).build());
                remaining -= len;
                if copy.is_some() {
                    progress.bytes.store(size - remaining, Relaxed);
                }
            }
            progress.ready().await?;
            self.check_source().await?;
            client
                .complete_multipart_upload()
                .bucket(bucket)
                .key(&key)
                .upload_id(id)
                .set_if_none_match(self.replace.is_none().then(|| "*".to_string()))
                .set_if_match(self.replace.as_ref().and_then(|e| e.etag.clone()))
                .multipart_upload(completed.build())
                .send()
                .await?;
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
        progress.bytes.fetch_add(n as u64, Relaxed);
    }
    if last && input.read(&mut [0]).await? != 0 {
        bail!("Source file grew during upload")
    }
    progress.ready().await
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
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
        let conflict = job
            .run(&progress)
            .await
            .unwrap_err()
            .downcast::<Conflict>()?;
        job.replace = Some(conflict.0);
        progress.limit.store(512, Relaxed);
        let (r, ()) = tokio::join!(job.run(&progress), async {
            tokio::time::sleep(Duration::from_millis(150)).await;
            progress.cancelled.store(true, Relaxed);
        });
        assert!(r.unwrap_err().is::<Cancelled>());
        assert_eq!(fs::read(&dest)?, b"original");

        let progress = Progress::default();
        progress.limit.store(8192, Relaxed);
        let (r, ()) = tokio::join!(job.run(&progress), async {
            tokio::time::sleep(Duration::from_millis(40)).await;
            let file = fs::File::options()
                .write(true)
                .open(temp.path().join("source/item"))
                .unwrap();
            file.set_modified(std::time::SystemTime::now() + Duration::from_secs(3))
                .unwrap();
        });
        assert!(r.unwrap_err().to_string().contains("File changed"));
        assert_eq!(fs::read(dest)?, b"original");
        assert_eq!(fs::read_dir(temp.path())?.count(), 2);
        Ok(())
    }

    #[tokio::test]
    #[ignore = "requires the local S3 test server (see README)"]
    async fn cancelling_an_upload_cleans_up_uncommitted_parts() -> Result<()> {
        let root = crate::storage::test_root().await?;
        let bucket = format!("ow-cancel-{}", uuid::Uuid::new_v4());
        root.create(&bucket).await?;
        let target = root.child(&bucket)?;
        let Location::S3(remote, ..) = &target else {
            unreachable!()
        };
        let temp = tempfile::tempdir()?;
        fs::File::create(temp.path().join("large"))?.set_len(9_000_000)?;
        let source = Location::Local(temp.path().into());
        let item = source.list().await?.remove(0);
        let upload = Transfer::new(source, item, target.clone());
        let progress = Progress::default();
        progress.limit.store(1_000_000, Relaxed);
        let uploads = || {
            remote
                .client
                .list_multipart_uploads()
                .bucket(&bucket)
                .send()
        };
        let (result, cancelled) = tokio::join!(upload.run(&progress), async {
            for _ in 0..100 {
                if !uploads().await?.uploads().is_empty() {
                    while progress.bytes.load(Relaxed) == 0 {
                        tokio::time::sleep(Duration::from_millis(10)).await;
                        if uploads().await?.uploads().is_empty() {
                            bail!("Upload finished without reporting progress")
                        }
                    }
                    assert!(progress.bytes.load(Relaxed) < 8 * 1024 * 1024);
                    progress.cancelled.store(true, Relaxed);
                    return Ok(());
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            bail!("No upload in progress")
        });
        cancelled?;
        assert!(result.unwrap_err().is::<Cancelled>());
        assert!(uploads().await?.uploads().is_empty());
        assert!(target.list().await?.is_empty());
        remote.client.delete_bucket().bucket(bucket).send().await?;
        Ok(())
    }

    #[tokio::test]
    #[ignore = "requires the local S3 test server (see README)"]
    async fn s3_round_trip() -> Result<()> {
        let root = crate::storage::test_root().await?;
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
            let progress = Progress::default();
            upload.run(&progress).await?;
            assert_eq!(progress.bytes.load(Relaxed), size as u64);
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
            let target = remote.object(name)?;
            let url = target.link(Some(300), None).await?;
            let plain = target.link(None, None).await?;
            assert!(
                plain.starts_with(&format!("{}/", target.remote.profile.endpoint))
                    && !plain.contains('?')
            );
            let plain = target.link(None, Some("v+/=".into())).await?;
            assert!(plain.ends_with("?versionId=v%2B%2F%3D") && !plain.contains("X-Amz-"));
            assert!(target.link(Some(604801), None).await.is_err());
            assert!(url.contains("X-Amz-Signature=") && url.contains("X-Amz-Expires=300"));
            fs::remove_file(&path)?;
            Transfer::new(remote.clone(), object.clone(), local.clone())
                .run(&Progress::default())
                .await?;
            assert_eq!(fs::read(&path)?, data);
            let mut replace = upload.clone();
            replace.replace = Some(object.clone());
            let Location::S3(r, b, p) = &remote else {
                unreachable!()
            };
            r.client
                .put_object()
                .bucket(b)
                .key(format!("{p}{name}"))
                .body(ByteStream::from_static(b"later"))
                .send()
                .await?;
            let result = replace.run(&Progress::default()).await.unwrap_err();
            let conflict = result.downcast::<Conflict>()?;
            assert_eq!(conflict.0.size, 5);
            replace.replace = Some(conflict.0);
            replace.item = local.list().await?.remove(0);
            replace.run(&Progress::default()).await?;
            let current = remote.list().await?.remove(0);
            assert_eq!(current.size, size as u64);
            remote.remove(&current).await?;
        }
        base.remove(&folder).await?;
        root.remove(&bucket_item).await?;
        Ok(())
    }

    #[tokio::test]
    #[ignore = "requires the local S3 test server (see README)"]
    async fn server_copy_multipart_and_cross_profile_move() -> Result<()> {
        let root = crate::storage::test_root().await?;
        let bucket = format!("ow-copy-{}", uuid::Uuid::new_v4());
        root.create(&bucket).await?;
        let base = root.child(&bucket)?;
        let Location::S3(remote, ..) = &base else {
            unreachable!()
        };
        let client = &remote.client;
        let key = "archive + 雪%.bin";
        let data = vec![0x44; 9_000_000];
        client
            .put_object()
            .bucket(&bucket)
            .key(key)
            .tagging("spec=copy")
            .cache_control("no-cache")
            .content_disposition("attachment")
            .content_type("application/octet-stream")
            .metadata("copy", "sample")
            .body(ByteStream::from(data.clone()))
            .send()
            .await?;
        let item = base.list().await?.remove(0);
        let mut copy = Transfer::new(base.clone(), item, base.clone());
        let mut alias = copy.clone();
        let mut profile = remote.profile.clone();
        profile.endpoint = profile.endpoint.replace("127.0.0.1", "localhost");
        alias.to = Location::S3(
            Arc::new(crate::storage::Remote {
                profile,
                client: client.clone(),
            }),
            bucket.clone(),
            String::new(),
        );
        alias.move_source = true;
        alias.replace = Some(alias.item.clone());
        assert!(
            alias
                .run(&Progress::default())
                .await
                .unwrap_err()
                .to_string()
                .contains("same object")
        );

        copy.name = "server.bin".into();
        copy.run(&Progress::default()).await?;
        assert!(
            copy.run(&Progress::default())
                .await
                .unwrap_err()
                .is::<Conflict>()
        );
        copy.name = "large.bin".into();
        copy.multipart(&Progress::default(), Some((&bucket, key.into())))
            .await?;
        for name in ["server.bin", "large.bin"] {
            let tags = client
                .get_object_tagging()
                .bucket(&bucket)
                .key(name)
                .send()
                .await?;
            assert_eq!(tags.tag_set()[0].value(), "copy");
        }
        let other = crate::storage::test_root().await?.child(&bucket)?;
        copy.to = other;
        copy.name = "cross.bin".into();
        copy.move_source = true;
        copy.run(&Progress::default()).await?;
        let items = base.list().await?;
        assert_eq!(items.len(), 3);
        for item in items {
            assert_ne!(item.name, key);
            let obj = client
                .get_object()
                .bucket(&bucket)
                .key(&item.name)
                .send()
                .await?;
            assert_eq!(obj.metadata().unwrap()["copy"], "sample");
            assert_eq!(obj.cache_control(), Some("no-cache"));
            assert_eq!(obj.content_disposition(), Some("attachment"));
            let tags = client
                .get_object_tagging()
                .bucket(&bucket)
                .key(&item.name)
                .send()
                .await?;
            assert_eq!(tags.tag_set().len(), 1, "tags on {}", item.name);
            assert_eq!(obj.body.collect().await?.into_bytes().as_ref(), data);
            base.remove(&item).await?;
        }
        client.delete_bucket().bucket(bucket).send().await?;
        Ok(())
    }
}
