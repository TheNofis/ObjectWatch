use super::Target;
use anyhow::{Context, Result, ensure};
use aws_sdk_s3::{
    error::ProvideErrorMetadata,
    types::{CorsConfiguration, CorsRule},
};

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
}
