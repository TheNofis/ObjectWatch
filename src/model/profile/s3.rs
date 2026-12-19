use super::Profile;
use anyhow::{Context, Result, ensure};

impl Profile {
    pub(super) fn validate_s3(&self) -> Result<()> {
        ensure!(
            self.region
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || c == b'-'),
            "Invalid region"
        );
        ensure!(
            !self.bucket.contains(['/', '\\']) && !matches!(self.bucket.as_str(), "." | ".."),
            "Enter a bucket name without a path"
        );
        if !self.endpoint.is_empty() {
            let url = url::Url::parse(&self.endpoint).context("Enter a full endpoint URL")?;
            ensure!(
                matches!(url.scheme(), "https" | "http")
                    && url.has_host()
                    && url.username().is_empty()
                    && url.password().is_none()
                    && url.query().is_none()
                    && url.fragment().is_none(),
                "Use an HTTP(S) endpoint without credentials or query parameters"
            );
            ensure!(
                url.scheme() == "https"
                    || matches!(url.host_str(), Some("localhost" | "127.0.0.1" | "[::1]")),
                "Use HTTPS outside localhost"
            );
        }
        ensure!(
            !(self.stored_key || self.ask_for_keys) || self.aws_profile.is_empty(),
            "Choose either access keys or an AWS profile"
        );
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rejects_credentials_and_insecure_remote_endpoints() {
        let mut p = Profile {
            name: "Test".into(),
            ..Profile::default()
        };
        for url in [
            "file:///tmp",
            "https://key:secret@example.com",
            "https://host/?signature=x",
            "http://example.org",
        ] {
            p.endpoint = url.into();
            assert!(p.validate().is_err());
        }
        for url in ["https://s3.example.org", "http://127.0.0.1:19856", ""] {
            p.endpoint = url.into();
            p.validate().unwrap();
        }
    }
}
