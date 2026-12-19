use super::{
    Progress, Transfer,
    stream::{Headers, Input},
};
use crate::storage::{
    Location,
    s3::{copy_source, data_request},
};

use anyhow::{Context, Result, bail, ensure};
use aws_sdk_s3::{
    primitives::ByteStream,
    types::{CompletedMultipartUpload, CompletedPart},
};
use std::sync::atomic::Ordering::Relaxed;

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

impl Transfer {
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

    pub(super) async fn upload(&self, progress: &Progress) -> Result<Option<String>> {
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
            let copy = client
                .copy_object()
                .bucket(bucket)
                .key(key)
                .copy_source(copy_source(b, name, None))
                .set_copy_source_if_match(self.item.etag.clone())
                .set_if_none_match(guard)
                .set_if_match(etag)
                .customize()
                .config_override(data_request())
                .send()
                .await?;
            progress.bytes.store(size, Relaxed);
            return Ok(copy.copy_object_result.and_then(|r| r.e_tag));
        }
        if source.is_none() && size <= 8 * 1024 * 1024 {
            let mut input = self.input().await?;
            let mut buf = vec![0; size as usize];
            read_part(&mut input, &mut buf, progress, true).await?;
            let tags = self.source_tags(&input.headers).await?;
            progress.ready().await?;
            self.check_source().await?;
            let put = client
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
                .customize()
                .config_override(data_request())
                .send()
                .await?;
            progress.bytes.store(size, Relaxed);
            return Ok(put.e_tag);
        }
        self.multipart(progress, source).await
    }

    pub(super) async fn multipart(
        &self,
        progress: &Progress,
        source: Option<(&str, String)>,
    ) -> Result<Option<String>> {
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
        let result: Result<Option<String>> = async {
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
                        .customize()
                        .config_override(data_request())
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
                        .customize()
                        .config_override(data_request())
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
            let completed = client
                .complete_multipart_upload()
                .bucket(bucket)
                .key(&key)
                .upload_id(id)
                .set_if_none_match(self.replace.is_none().then(|| "*".to_string()))
                .set_if_match(self.replace.as_ref().and_then(|e| e.etag.clone()))
                .multipart_upload(completed.build())
                .customize()
                .config_override(data_request())
                .send()
                .await?;
            Ok(completed.e_tag)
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
        result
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
        let n = input.read_limited(&mut buf[offset..], progress).await?;
        ensure!(n != 0, "Source file became shorter during upload");
        offset += n;
        progress.bytes.fetch_add(n as u64, Relaxed);
    }
    if last && input.read(&mut [0]).await? != 0 {
        bail!("Source file grew during upload")
    }
    progress.ready().await
}
