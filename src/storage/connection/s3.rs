use crate::model::{Keys, Profile};
use anyhow::{Context, Result, ensure};
use aws_config::timeout::TimeoutConfig;
use aws_sdk_s3::{
    Client,
    config::{BehaviorVersion, Credentials, Region, RequestChecksumCalculation},
};
use std::{sync::Arc, time::Duration};

pub struct Remote {
    pub profile: Profile,
    pub(crate) client: Client,
}

impl Remote {
    pub fn region(&self) -> &str {
        self.client
            .config()
            .region()
            .map(|r| r.as_ref())
            .unwrap_or_default()
    }

    pub(super) async fn probe(&self) -> Result<()> {
        if self.profile.bucket.is_empty() {
            self.client
                .list_buckets()
                .max_buckets(1)
                .send()
                .await
                .context("Cannot list buckets. Try a starting bucket")?;
        } else {
            self.client
                .list_objects_v2()
                .bucket(&self.profile.bucket)
                .max_keys(1)
                .send()
                .await
                .context("Cannot list the starting bucket")?;
        }
        Ok(())
    }

    pub(super) async fn connect(profile: Profile, keys: Option<Keys>) -> Result<Arc<Self>> {
        profile.validate()?;
        ensure!(
            profile.server.is_none(),
            "This connection is not an S3 endpoint"
        );
        let mut config = aws_config::defaults(BehaviorVersion::latest()).timeout_config(
            TimeoutConfig::builder()
                .operation_attempt_timeout(Duration::from_secs(30))
                .operation_timeout(Duration::from_secs(90))
                .build(),
        );
        if !profile.region.is_empty() {
            config = config.region(Region::new(profile.region.clone()));
        }
        if let Some(keys) = keys {
            ensure!(
                !keys.access.is_empty() && !keys.secret.is_empty(),
                "Both access key and secret key are required"
            );
            ensure!(
                profile.aws_profile.is_empty(),
                "Clear AWS profile when using access keys"
            );
            config = config.credentials_provider(Credentials::new(
                keys.access,
                keys.secret,
                (!keys.token.is_empty()).then_some(keys.token),
                None,
                "ObjectWatch",
            ));
        } else {
            ensure!(
                !profile.stored_key,
                "Access keys are missing from the system keychain"
            );
            ensure!(
                !profile.ask_for_keys,
                "Enter the access keys for this session"
            );
            if !profile.aws_profile.is_empty() {
                config = config.profile_name(&profile.aws_profile);
            }
        }
        let shared = config.load().await;
        let region = shared
            .region()
            .cloned()
            .unwrap_or_else(|| Region::new("us-east-1"));
        let mut s3 = aws_sdk_s3::config::Builder::from(&shared)
            .region(region.clone())
            .force_path_style(profile.path_style);
        if !profile.aws_profile.is_empty() {
            // A named profile must override environment credentials and sign STS requests in the resolved region.
            let provider =
                aws_config::provider_config::ProviderConfig::default().with_region(Some(region));
            let credentials = aws_config::profile::ProfileFileCredentialsProvider::builder()
                .configure(&provider)
                .profile_name(&profile.aws_profile)
                .build();
            s3 = s3.credentials_provider(credentials);
        }
        if !profile.endpoint.is_empty() {
            s3 = s3
                .endpoint_url(&profile.endpoint)
                .request_checksum_calculation(RequestChecksumCalculation::WhenRequired);
        }
        Ok(Arc::new(Self {
            client: Client::from_conf(s3.build()),
            profile,
        }))
    }
}

// S3 may send no response until the entire part has arrived or a server-side copy finishes.
pub(crate) fn data_request() -> aws_sdk_s3::config::Builder {
    aws_sdk_s3::config::Builder::new().timeout_config(
        TimeoutConfig::builder()
            .operation_attempt_timeout(Duration::from_secs(15 * 60))
            .operation_timeout(Duration::from_secs(30 * 60))
            .build(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[tokio::test]
    async fn s3_requests_have_separate_control_and_data_deadlines() -> Result<()> {
        let p = Profile {
            name: "Local".into(),
            region: "us-east-1".into(),
            ..Profile::default()
        };
        let remote = Remote::connect(
            p,
            Some(Keys {
                access: "test".into(),
                secret: "test".into(),
                token: String::new(),
            }),
        )
        .await?;
        let control = remote.client.config().timeout_config().unwrap();
        let data = data_request().build();
        let data = data.timeout_config().unwrap();
        for policy in [control, data] {
            assert!(
                policy.operation_attempt_timeout().unwrap() < policy.operation_timeout().unwrap()
            );
        }
        assert!(control.operation_timeout() < data.operation_attempt_timeout());
        Ok(())
    }

    #[tokio::test]
    async fn named_profile_wins_over_environment() -> Result<()> {
        // Keep the AWS environment private to a child process even when tests run in parallel.
        if std::env::var_os("OBJECTWATCH_PROFILE_FIXTURE").is_none() {
            let tmp = tempfile::tempdir()?;
            let credentials = tmp.path().join("credentials");
            fs::write(
                &credentials,
                "[spec]\naws_access_key_id = PROFILE_TEST\naws_secret_access_key = dummy\n",
            )?;
            fs::write(
                tmp.path().join("config"),
                "[profile role]\nregion = eu-west-2\nsource_profile = spec\nrole_arn = arn:aws:iam::111111111111:role/Example\n",
            )?;
            let sts = std::net::TcpListener::bind("127.0.0.1:0")?;
            let endpoint = format!("http://{}", sts.local_addr()?);
            let request = std::thread::spawn(move || -> Result<String> {
                use std::io::{BufRead, BufReader, Write};
                let (mut stream, _) = sts.accept()?;
                let mut reader = BufReader::new(&stream);
                let mut headers = String::new();
                while reader.read_line(&mut headers)? != 0 && !headers.ends_with("\r\n\r\n") {}
                let body = "<AssumeRoleResponse><AssumeRoleResult><Credentials><AccessKeyId>ROLE_TEST</AccessKeyId><SecretAccessKey>dummy</SecretAccessKey><SessionToken>temporary</SessionToken><Expiration>2099-01-01T00:00:00Z</Expiration></Credentials></AssumeRoleResult></AssumeRoleResponse>";
                write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Type: text/xml\r\nContent-Length: {}\r\n\r\n{body}",
                    body.len()
                )?;
                Ok(headers)
            });
            let result = std::process::Command::new(std::env::current_exe()?)
                .arg("named_profile_wins_over_environment")
                .env("OBJECTWATCH_PROFILE_FIXTURE", "1")
                .env("AWS_CONFIG_FILE", tmp.path().join("config"))
                .env("AWS_ENDPOINT_URL_STS", endpoint)
                .env("AWS_MAX_ATTEMPTS", "1")
                .env_remove("AWS_REGION")
                .env_remove("AWS_DEFAULT_REGION")
                .env("AWS_SHARED_CREDENTIALS_FILE", credentials)
                .env("AWS_ACCESS_KEY_ID", "ENV_TEST")
                .env("AWS_SECRET_ACCESS_KEY", "dummy")
                .env("AWS_EC2_METADATA_DISABLED", "true")
                .output()?;
            ensure!(
                result.status.success(),
                "{}",
                String::from_utf8_lossy(&result.stdout)
            );
            let headers = request.join().unwrap()?;
            assert!(headers.contains("Credential=PROFILE_TEST/"));
            assert!(headers.contains("/eu-west-2/sts/aws4_request"));
            return Ok(());
        }
        for (name, key) in [("spec", "PROFILE_TEST"), ("role", "ROLE_TEST")] {
            let profile = Profile {
                name: "Profile".into(),
                aws_profile: name.into(),
                endpoint: "http://127.0.0.1:19856".into(),
                path_style: true,
                ..Profile::default()
            };
            let remote = Remote::connect(profile, None).await?;
            let loc = crate::storage::Location::S3(remote, "sample".into(), String::new());
            let url = loc.object("file")?.link(Some(30), None).await?;
            assert!(url.contains(&format!("X-Amz-Credential={key}")));
        }
        Ok(())
    }

    #[tokio::test]
    async fn session_profiles_require_keys_after_restart() -> Result<()> {
        let p = Profile {
            name: "Session".into(),
            ask_for_keys: true,
            ..Profile::default()
        };
        let json = serde_json::to_string(&p)?;
        let saved: Profile = serde_json::from_str(&json)?;
        assert!(Remote::connect(saved, None).await.is_err());
        Ok(())
    }
}
