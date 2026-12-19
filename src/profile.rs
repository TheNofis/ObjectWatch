use anyhow::{Context, Result, ensure};
use aws_sdk_s3::{
    Client,
    config::{BehaviorVersion, Credentials, Region, RequestChecksumCalculation},
};
use serde::{Deserialize, Serialize};
use std::{fs, path::PathBuf};
use tempfile::NamedTempFile;

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub profiles: Vec<Profile>,
    pub bookmarks: Vec<Bookmark>,
    pub show_hidden: bool,
    pub speed_limit: u64,
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub enum Bookmark {
    Local(PathBuf),
    Remote {
        profile: String,
        bucket: String,
        prefix: String,
    },
}

#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Profile {
    pub id: String,
    pub name: String,
    pub endpoint: String,
    pub region: String,
    pub bucket: String,
    pub path_style: bool,
    pub aws_profile: String,
    pub stored_key: bool,
}

#[derive(Serialize, Deserialize)]
pub struct Keys {
    pub access: String,
    pub secret: String,
    pub token: String,
}

impl Settings {
    fn path() -> Result<PathBuf> {
        Ok(dirs::config_dir()
            .context("No configuration directory")?
            .join("objectwatch")
            .join("settings.json"))
    }

    pub fn load() -> Result<Self> {
        let path = Self::path()?;
        if !path.try_exists()? {
            return Ok(Self::default());
        }
        let settings: Self = serde_json::from_slice(&fs::read(&path)?)
            .with_context(|| format!("Cannot read {}", path.display()))?;
        for profile in &settings.profiles {
            profile.validate()?;
        }
        Ok(settings)
    }

    pub fn save(&self) -> Result<()> {
        let path = Self::path()?;
        let dir = path.parent().unwrap();
        fs::create_dir_all(dir)?;
        let file = NamedTempFile::new_in(dir)?;
        serde_json::to_writer_pretty(&file, self)?;
        file.as_file().sync_all()?;
        file.persist(path)?;
        Ok(())
    }
}

impl Profile {
    pub fn validate(&self) -> Result<()> {
        ensure!(!self.name.trim().is_empty(), "Enter a connection name");
        ensure!(
            !self.name.chars().any(char::is_control),
            "Invalid connection name"
        );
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
            !self.stored_key || self.aws_profile.is_empty(),
            "Choose either access keys or an AWS profile"
        );
        Ok(())
    }

    pub fn key_id(&self) -> String {
        format!("objectwatch://{}/{}", self.id, self.endpoint)
    }

    pub async fn connect(&self, keys: Option<Keys>) -> Result<Client> {
        self.validate()?;
        let mut config = aws_config::defaults(BehaviorVersion::latest());
        if !self.region.is_empty() {
            config = config.region(Region::new(self.region.clone()));
        }
        if let Some(keys) = keys {
            ensure!(
                !keys.access.is_empty() && !keys.secret.is_empty(),
                "Both access key and secret key are required"
            );
            ensure!(
                self.aws_profile.is_empty(),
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
                !self.stored_key,
                "Access keys are missing from the system keychain"
            );
            if !self.aws_profile.is_empty() {
                config = config.profile_name(&self.aws_profile);
            }
        }
        let shared = config.load().await;
        let mut s3 = aws_sdk_s3::config::Builder::from(&shared).force_path_style(self.path_style);
        if shared.region().is_none() {
            s3 = s3.region(Region::new("us-east-1"));
        }
        if !self.endpoint.is_empty() {
            s3 = s3
                .endpoint_url(&self.endpoint)
                .request_checksum_calculation(RequestChecksumCalculation::WhenRequired);
        }
        Ok(Client::from_conf(s3.build()))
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
