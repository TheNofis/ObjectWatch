use super::Target;
use anyhow::{Context, Result, ensure};
use aws_sdk_s3::{
    error::ProvideErrorMetadata,
    types::{
        PublicAccessBlockConfiguration, ServerSideEncryption, ServerSideEncryptionByDefault,
        ServerSideEncryptionConfiguration, ServerSideEncryptionRule,
    },
};
use std::collections::BTreeMap;

pub type Usage = BTreeMap<String, (u64, u64)>;
pub type Encryption = Option<ServerSideEncryptionRule>;

pub fn parse_policy(text: &str) -> Result<String> {
    ensure!(!text.trim().is_empty(), "Enter a JSON policy");
    let policy: serde_json::Value = serde_json::from_str(text)?;
    let statements = &policy["Statement"];
    ensure!(
        statements.is_object()
            || statements
                .as_array()
                .is_some_and(|s| !s.is_empty() && s.iter().all(|v| v.is_object())),
        "A policy needs a Statement object or a non-empty list of statements"
    );
    Ok(serde_json::to_string(&policy)?)
}

impl Target {
    pub async fn usage(&self) -> Result<Usage> {
        let mut totals = Usage::new();
        let mut pages = self
            .remote
            .client
            .list_objects_v2()
            .bucket(&self.bucket)
            .prefix(&self.key)
            .into_paginator()
            .send();
        while let Some(page) = pages.next().await {
            for object in page?.contents() {
                let class = object.storage_class().map_or("STANDARD", |c| c.as_str());
                let (count, bytes) = totals.entry(class.into()).or_default();
                *count += 1;
                *bytes = bytes
                    .checked_add(object.size().unwrap_or_default().max(0) as u64)
                    .context("Bucket size overflow")?;
            }
        }
        Ok(totals)
    }

    pub async fn public_block(&self) -> Result<[bool; 4]> {
        let result = self
            .remote
            .client
            .get_public_access_block()
            .bucket(&self.bucket)
            .send()
            .await;
        let config = match result {
            Err(e)
                if e.as_service_error().and_then(|e| e.code())
                    == Some("NoSuchPublicAccessBlockConfiguration") =>
            {
                return Ok([false; 4]);
            }
            other => other?
                .public_access_block_configuration
                .context("Missing public access settings")?,
        };
        Ok([
            config.block_public_acls(),
            config.ignore_public_acls(),
            config.block_public_policy(),
            config.restrict_public_buckets(),
        ]
        .map(|flag| flag.unwrap_or_default()))
    }

    pub async fn set_public_block(&self, before: [bool; 4], after: [bool; 4]) -> Result<()> {
        ensure!(
            self.public_block().await? == before,
            "Public access settings changed. Review them again."
        );
        self.remote
            .client
            .put_public_access_block()
            .bucket(&self.bucket)
            .public_access_block_configuration(
                PublicAccessBlockConfiguration::builder()
                    .block_public_acls(after[0])
                    .ignore_public_acls(after[1])
                    .block_public_policy(after[2])
                    .restrict_public_buckets(after[3])
                    .build(),
            )
            .send()
            .await?;
        Ok(())
    }

    pub async fn policy(&self) -> Result<Option<String>> {
        match self
            .remote
            .client
            .get_bucket_policy()
            .bucket(&self.bucket)
            .send()
            .await
        {
            Err(e) if e.as_service_error().and_then(|e| e.code()) == Some("NoSuchBucketPolicy") => {
                Ok(None)
            }
            other => Ok(other?.policy),
        }
    }

    pub async fn set_policy(&self, before: &Option<String>, after: Option<String>) -> Result<()> {
        ensure!(
            &self.policy().await? == before,
            "Bucket policy changed. Review it again."
        );
        let client = &self.remote.client;
        if let Some(text) = after {
            client
                .put_bucket_policy()
                .bucket(&self.bucket)
                .policy(parse_policy(&text)?)
                .send()
                .await?;
        } else {
            client
                .delete_bucket_policy()
                .bucket(&self.bucket)
                .send()
                .await?;
        }
        Ok(())
    }

    pub async fn encryption(&self) -> Result<Encryption> {
        let response = self
            .remote
            .client
            .get_bucket_encryption()
            .bucket(&self.bucket)
            .send()
            .await;
        let config = match response {
            Err(e)
                if e.as_service_error().and_then(|e| e.code())
                    == Some("ServerSideEncryptionConfigurationNotFoundError") =>
            {
                return Ok(None);
            }
            other => other?
                .server_side_encryption_configuration
                .context("Missing encryption settings")?,
        };
        ensure!(
            config.rules.len() == 1,
            "This provider has multiple encryption rules. Edit them in its console."
        );
        Ok(config.rules.into_iter().next())
    }

    pub async fn set_encryption(
        &self,
        before: &Encryption,
        algorithm: ServerSideEncryption,
        key: Option<String>,
        bucket_key: bool,
    ) -> Result<()> {
        ensure!(
            matches!(
                algorithm,
                ServerSideEncryption::Aes256
                    | ServerSideEncryption::AwsKms
                    | ServerSideEncryption::AwsKmsDsse
            ),
            "Unsupported encryption type"
        );
        ensure!(
            key.is_none() || algorithm != ServerSideEncryption::Aes256,
            "KMS key requires a KMS algorithm"
        );
        ensure!(
            !bucket_key || algorithm == ServerSideEncryption::AwsKms,
            "Bucket keys require SSE-KMS"
        );
        ensure!(
            &self.encryption().await? == before,
            "Default encryption changed. Review it again."
        );
        let mut rule = before
            .clone()
            .unwrap_or_else(|| ServerSideEncryptionRule::builder().build());
        rule.bucket_key_enabled = (algorithm == ServerSideEncryption::AwsKms).then_some(bucket_key);
        rule.apply_server_side_encryption_by_default = Some(
            ServerSideEncryptionByDefault::builder()
                .sse_algorithm(algorithm)
                .set_kms_master_key_id(key)
                .build()?,
        );
        self.remote
            .client
            .put_bucket_encryption()
            .bucket(&self.bucket)
            .server_side_encryption_configuration(
                ServerSideEncryptionConfiguration::builder()
                    .rules(rule)
                    .build()?,
            )
            .send()
            .await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests;
