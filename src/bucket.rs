use crate::inspect::Target;
use anyhow::{Context, Result, ensure};
use aws_sdk_s3::{
    error::ProvideErrorMetadata,
    types::{
        CorsConfiguration, CorsRule, PublicAccessBlockConfiguration, ServerSideEncryption,
        ServerSideEncryptionByDefault, ServerSideEncryptionConfiguration, ServerSideEncryptionRule,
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

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "PascalCase", deny_unknown_fields)]
struct Cors {
    #[serde(rename = "ID", alias = "Id", skip_serializing_if = "Option::is_none")]
    id: Option<String>,
    allowed_origins: Vec<String>,
    allowed_methods: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    allowed_headers: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    expose_headers: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    max_age_seconds: Option<i32>,
}

pub fn parse_cors(text: &str) -> Result<CorsConfiguration> {
    let rules = serde_json::from_str::<Vec<Cors>>(text)?;
    ensure!(
        (1..=100).contains(&rules.len()),
        "Enter an array of 1 to 100 CORS rules"
    );
    let mut config = CorsConfiguration::builder();
    for (index, r) in rules.into_iter().enumerate() {
        let n = index + 1;
        ensure!(
            !r.allowed_methods.is_empty()
                && r.allowed_methods
                    .iter()
                    .all(|v| matches!(v.as_str(), "GET" | "HEAD" | "PUT" | "POST" | "DELETE")),
            "Rule {n} needs at least one valid method (GET, HEAD, PUT, POST, DELETE)"
        );
        ensure!(
            !r.allowed_origins.is_empty()
                && r.allowed_origins
                    .iter()
                    .chain(r.allowed_headers.iter().flatten())
                    .all(|v| !v.trim().is_empty()
                        && !v.chars().any(char::is_control)
                        && v.matches('*').count() <= 1),
            "Check the origins and allowed headers in rule {n}"
        );
        ensure!(
            r.max_age_seconds.is_none_or(|v| v >= 0),
            "Negative MaxAgeSeconds in rule {n}"
        );
        config = config.cors_rules(
            CorsRule::builder()
                .set_id(r.id)
                .set_allowed_origins(Some(r.allowed_origins))
                .set_allowed_methods(Some(r.allowed_methods))
                .set_allowed_headers(r.allowed_headers)
                .set_expose_headers(r.expose_headers)
                .set_max_age_seconds(r.max_age_seconds)
                .build()?,
        );
    }
    Ok(config.build()?)
}

impl Target {
    pub async fn cors(&self) -> Result<Option<String>> {
        let response = self
            .remote
            .client
            .get_bucket_cors()
            .bucket(&self.bucket)
            .send()
            .await;
        let rules = match response {
            Err(e)
                if e.as_service_error().and_then(|e| e.code())
                    == Some("NoSuchCORSConfiguration") =>
            {
                return Ok(None);
            }
            other => other?.cors_rules.context("Missing CORS rules")?,
        };
        let rules = rules
            .into_iter()
            .map(|r| Cors {
                id: r.id,
                allowed_origins: r.allowed_origins,
                allowed_methods: r.allowed_methods,
                allowed_headers: r.allowed_headers,
                expose_headers: r.expose_headers,
                max_age_seconds: r.max_age_seconds,
            })
            .collect::<Vec<_>>();
        Ok(Some(serde_json::to_string(&rules)?))
    }

    pub async fn set_cors(&self, before: &Option<String>, after: Option<String>) -> Result<()> {
        ensure!(
            &self.cors().await? == before,
            "CORS rules changed. Review them again."
        );
        let client = &self.remote.client;
        if let Some(text) = after {
            client
                .put_bucket_cors()
                .bucket(&self.bucket)
                .cors_configuration(parse_cors(&text)?)
                .send()
                .await?;
        } else {
            client
                .delete_bucket_cors()
                .bucket(&self.bucket)
                .send()
                .await?;
        }
        Ok(())
    }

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
mod tests {
    use super::*;
    use crate::storage::Location;

    #[test]
    fn rejects_invalid_cors_without_dropping_unknown_fields() {
        for invalid in [
            "[]",
            r#"[{"AllowedOrigins":["*"],"AllowedMethods":["TRACE"]}]"#,
            r#"[{"AllowedOrigins":["https://**.example.org"],"AllowedMethods":["GET"]}]"#,
            r#"[{"AllowedOrigins":["*"],"AllowedMethods":["GET"],"Extra":42}]"#,
        ] {
            assert!(parse_cors(invalid).is_err());
        }
    }

    #[test]
    fn rejects_incomplete_policies() {
        for invalid in [
            "",
            "[]",
            "{}",
            r#"{"Statement":[]}"#,
            r#"{"Statement":[false]}"#,
        ] {
            assert!(parse_policy(invalid).is_err());
        }
    }

    #[tokio::test]
    #[ignore = "requires the local S3 test server (see README)"]
    async fn bucket_controls_are_scoped_and_guard_against_stale_edits() -> Result<()> {
        let root = crate::storage::test_root().await?;
        let bucket = format!("ow-controls-{}", uuid::Uuid::new_v4());
        root.create(&bucket).await?;
        let Location::S3(remote, ..) = root else {
            unreachable!()
        };
        let t = Target {
            remote,
            bucket,
            key: String::new(),
        };
        assert!(t.usage().await?.is_empty());
        let keys = ["audio/voice/clip.wav", "audio-old/clip.wav"];
        for key in keys {
            t.remote
                .client
                .put_object()
                .bucket(&t.bucket)
                .key(key)
                .body(aws_sdk_s3::primitives::ByteStream::from_static(b"sound"))
                .send()
                .await?;
        }
        let folder = Target {
            key: "audio/".into(),
            ..t.clone()
        };
        assert_eq!(folder.usage().await?["STANDARD"], (1, 5));
        assert_eq!(t.usage().await?["STANDARD"], (2, 10));
        for key in keys {
            t.remote
                .client
                .delete_object()
                .bucket(&t.bucket)
                .key(key)
                .send()
                .await?;
        }
        assert!(t.cors().await?.is_none());
        let cors = r#"[{"AllowedOrigins":["https://example.org"],"AllowedMethods":["GET","HEAD"],"ExposeHeaders":["ETag"],"MaxAgeSeconds":120}]"#;
        if crate::storage::minio_fixture() {
            for error in [
                t.set_cors(&None, Some(cors.into())).await.unwrap_err(),
                t.public_block().await.unwrap_err(),
                t.set_encryption(&None, ServerSideEncryption::Aes256, None, false)
                    .await
                    .unwrap_err(),
            ] {
                let reason = crate::storage::error_message(&error);
                assert!(reason.contains("NotImplemented"), "{reason}");
                assert!(!reason.contains("request_id"), "{reason}");
            }
        } else {
            t.set_cors(&None, Some(cors.into())).await?;
            let current = t.cors().await?;
            assert_eq!(parse_cors(current.as_deref().unwrap())?, parse_cors(cors)?);
            assert!(t.set_cors(&None, None).await.is_err());
            t.set_cors(&current, None).await?;
            assert!(t.cors().await?.is_none());
            let access = t.public_block().await?;
            t.set_public_block(access, [true; 4]).await?;
            assert_eq!(t.public_block().await?, [true; 4]);
            assert!(t.set_public_block([false; 4], [true; 4]).await.is_err());
            let initial = t.encryption().await?;
            t.set_encryption(&initial, ServerSideEncryption::Aes256, None, false)
                .await?;
            assert_eq!(
                t.encryption()
                    .await?
                    .unwrap()
                    .apply_server_side_encryption_by_default
                    .unwrap()
                    .sse_algorithm,
                ServerSideEncryption::Aes256
            );
        }
        let policy = serde_json::json!({"Version":"2012-10-17","Statement":[{"Effect":"Deny","Principal":"*","Action":"s3:GetObject","Resource":format!("arn:aws:s3:::{}/*",t.bucket),"Condition":{"Bool":{"aws:SecureTransport":"false"}}}]});
        t.set_policy(&None, Some(policy.to_string())).await?;
        let current = t.policy().await?;
        assert!(current.is_some());
        assert!(t.set_policy(&None, None).await.is_err());
        t.set_policy(&current, None).await?;
        assert!(t.policy().await?.is_none());
        t.remote
            .client
            .delete_bucket()
            .bucket(&t.bucket)
            .send()
            .await?;
        Ok(())
    }
}
