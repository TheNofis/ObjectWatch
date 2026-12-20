use super::Target;
use anyhow::{Result, ensure};
use aws_sdk_s3::{
    error::ProvideErrorMetadata,
    types::{Tag, Tagging},
};
use std::collections::BTreeMap;

pub type Tags = BTreeMap<String, String>;

pub(crate) async fn encoded_tags(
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

impl Target {
    pub async fn tags(&self) -> Result<Tags> {
        let client = &self.remote.client;
        let tags = if self.key.is_empty() {
            match client
                .get_bucket_tagging()
                .bucket(&self.bucket)
                .send()
                .await
            {
                Err(e) if e.as_service_error().and_then(|e| e.code()) == Some("NoSuchTagSet") => {
                    return Ok(Tags::new());
                }
                result => result?.tag_set,
            }
        } else {
            client
                .get_object_tagging()
                .bucket(&self.bucket)
                .key(&self.key)
                .send()
                .await?
                .tag_set
        };
        Ok(tags.into_iter().map(|t| (t.key, t.value)).collect())
    }

    pub async fn set_tags(&self, before: &Tags, after: Tags) -> Result<()> {
        ensure!(
            after.len() <= if self.key.is_empty() { 50 } else { 10 },
            "Too many tags"
        );
        ensure!(
            &self.tags().await? == before,
            "Tags changed since opening this dialog. Reopen it and try again."
        );
        let client = &self.remote.client;
        if after.is_empty() {
            if self.key.is_empty() {
                client
                    .delete_bucket_tagging()
                    .bucket(&self.bucket)
                    .send()
                    .await?;
            } else {
                client
                    .delete_object_tagging()
                    .bucket(&self.bucket)
                    .key(&self.key)
                    .send()
                    .await?;
            }
        } else {
            let mut tags = Tagging::builder();
            for (key, value) in after {
                ensure!(!key.is_empty(), "Tag keys cannot be empty");
                tags = tags.tag_set(Tag::builder().key(key).value(value).build()?);
            }
            if self.key.is_empty() {
                client
                    .put_bucket_tagging()
                    .bucket(&self.bucket)
                    .tagging(tags.build()?)
                    .send()
                    .await?;
            } else {
                client
                    .put_object_tagging()
                    .bucket(&self.bucket)
                    .key(&self.key)
                    .tagging(tags.build()?)
                    .send()
                    .await?;
            }
        }
        Ok(())
    }
}
