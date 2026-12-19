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
    pub sync_pairs: Vec<[Bookmark; 2]>,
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

#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Profile {
    pub id: String,
    pub name: String,
    pub endpoint: String,
    pub region: String,
    pub bucket: String,
    pub path_style: bool,
    pub aws_profile: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub server: Option<ServerSettings>,
    pub stored_key: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub credential_id: Option<String>,
    #[serde(default)]
    pub ask_for_keys: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Debug)]
pub enum Protocol {
    Ftp,
    Ftps,
    ImplicitFtps,
    Sftp,
}

impl Protocol {
    pub fn label(self) -> &'static str {
        match self {
            Self::Ftp => "FTP",
            Self::Ftps => "FTPS",
            Self::ImplicitFtps => "Implicit FTPS",
            Self::Sftp => "SFTP",
        }
    }

    pub fn port(self) -> u16 {
        match self {
            Self::Ftp | Self::Ftps => 21,
            Self::ImplicitFtps => 990,
            Self::Sftp => 22,
        }
    }
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct ServerSettings {
    pub protocol: Protocol,
    pub port: u16,
    pub username: String,
    pub folder: String,
    #[serde(default)]
    pub key_file: String,
    #[serde(default)]
    pub fingerprint: String,
}

impl ServerSettings {
    pub fn host(host: &str) -> Result<String> {
        ensure!(
            !host.is_empty()
                && !host.chars().any(|c| c.is_whitespace() || c.is_control())
                && !host.contains(['/', '\\', '@', '#', '?', '%']),
            "Enter a hostname or IP address without a scheme, port or path"
        );
        if let Ok(ip) = host.parse::<std::net::IpAddr>() {
            return Ok(ip.to_string());
        }
        Ok(
            match url::Host::parse(host).context("Invalid server hostname")? {
                url::Host::Ipv6(ip) => ip.to_string(),
                h => h.to_string(),
            },
        )
    }
}

pub fn server_folder(path: &str) -> Result<String> {
    ensure!(
        path.starts_with('/'),
        "Enter an absolute server folder starting with /"
    );
    let mut result = String::from("/");
    for part in path.split('/').filter(|s| !s.is_empty()) {
        crate::storage::validate_name(part)?;
        result.push_str(part);
        result.push('/');
    }
    Ok(result)
}

#[derive(Serialize, Deserialize)]
pub struct Keys {
    pub access: String,
    pub secret: String,
    pub token: String,
}

impl Settings {
    pub fn forget_profile(&mut self, id: &str) {
        let keep = |m: &Bookmark| !matches!(m,Bookmark::Remote{profile,..} if profile==id);
        self.profiles.retain(|p| p.id != id);
        self.bookmarks.retain(keep);
        self.sync_pairs.retain(|pair| pair.iter().all(keep));
    }

    pub fn describe(&self, mark: &Bookmark) -> String {
        match mark {
            Bookmark::Local(path) => path.display().to_string(),
            Bookmark::Remote {
                profile,
                bucket,
                prefix,
            } => {
                let name = self
                    .profiles
                    .iter()
                    .find(|p| p.id == *profile)
                    .map_or("Missing profile", |p| &p.name);
                if bucket.is_empty() && prefix.starts_with('/') {
                    format!("{name} · {prefix}")
                } else {
                    format!("{name} / {bucket}/{prefix}")
                }
            }
        }
    }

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
        let mut ids = std::collections::HashSet::new();
        for profile in &settings.profiles {
            profile.validate()?;
            ensure!(
                !profile.id.is_empty() && ids.insert(&profile.id),
                "Missing or duplicate connection ID"
            );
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
            !(self.stored_key && self.ask_for_keys),
            "Choose a single credential source"
        );
        if let Some(server) = &self.server {
            ServerSettings::host(&self.endpoint)?;
            ensure!(server.port != 0, "Enter a port between 1 and 65535");
            ensure!(
                !server.username.trim().is_empty()
                    && !server.username.chars().any(char::is_control),
                "Enter a valid username"
            );
            ensure!(
                self.aws_profile.is_empty() && self.bucket.is_empty() && self.region.is_empty(),
                "File servers cannot use AWS configuration"
            );
            if !server.folder.is_empty() {
                server_folder(&server.folder)?;
            }
            if !server.key_file.is_empty() {
                ensure!(
                    server.protocol == Protocol::Sftp
                        && std::path::Path::new(&server.key_file).is_absolute(),
                    "Enter an absolute path to the SSH private key"
                );
            }
            ensure!(
                server.fingerprint.is_empty()
                    || (server.protocol == Protocol::Sftp
                        && server.fingerprint.starts_with("SHA256:")),
                "Invalid SSH host key fingerprint"
            );
            return Ok(());
        }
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

    pub fn key_id(&self) -> String {
        let id = self.credential_id.as_ref().unwrap_or(&self.id);
        if let Some(s) = &self.server {
            return format!(
                "objectwatch://{id}/{:?}/{}/{}",
                s.protocol, self.endpoint, s.port
            );
        }
        format!("objectwatch://{id}/{}", self.endpoint)
    }

    pub async fn connect(&self, keys: Option<Keys>) -> Result<Client> {
        self.validate()?;
        ensure!(
            self.server.is_none(),
            "This connection is not an S3 endpoint"
        );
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
            ensure!(!self.ask_for_keys, "Enter the access keys for this session");
            if !self.aws_profile.is_empty() {
                config = config.profile_name(&self.aws_profile);
            }
        }
        let shared = config.load().await;
        let region = shared
            .region()
            .cloned()
            .unwrap_or_else(|| Region::new("us-east-1"));
        let mut s3 = aws_sdk_s3::config::Builder::from(&shared)
            .region(region.clone())
            .force_path_style(self.path_style);
        if !self.aws_profile.is_empty() {
            // A named profile must override environment credentials and sign STS requests in the resolved region.
            let provider =
                aws_config::provider_config::ProviderConfig::default().with_region(Some(region));
            let credentials = aws_config::profile::ProfileFileCredentialsProvider::builder()
                .configure(&provider)
                .profile_name(&self.aws_profile)
                .build();
            s3 = s3.credentials_provider(credentials);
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
    fn file_profiles_separate_credentials_and_validate_server_paths() -> Result<()> {
        assert_eq!(ServerSettings::host("[::1]")?, "::1");
        for bad in [
            "ftp://host",
            "user:secret@host",
            "host:42",
            "host\r\nQUIT",
            "",
        ] {
            assert!(ServerSettings::host(bad).is_err(), "{bad:?}");
        }
        assert_eq!(server_folder("/Documents//été")?, "/Documents/été/");
        for bad in ["relative", "/../../etc", "/a\\b", "/a\r\nQUIT"] {
            assert!(server_folder(bad).is_err());
        }
        let mut p = Profile {
            name: "Library".into(),
            endpoint: "localhost".into(),
            server: Some(ServerSettings {
                protocol: Protocol::Ftps,
                port: Protocol::Ftps.port(),
                username: "test".into(),
                folder: "/docs".into(),
                key_file: String::new(),
                fingerprint: String::new(),
            }),
            ..Default::default()
        };
        p.validate()?;
        let settings = Settings {
            profiles: vec![p.clone()],
            ..Settings::default()
        };
        let root = Bookmark::Remote {
            profile: p.id.clone(),
            bucket: String::new(),
            prefix: "/".into(),
        };
        assert_eq!(settings.describe(&root), "Library · /");
        let id = p.key_id();
        p.server.as_mut().unwrap().protocol = Protocol::Ftp;
        assert_ne!(id, p.key_id());
        p.aws_profile = "default".into();
        assert!(p.validate().is_err());
        Ok(())
    }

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
                .args([
                    "--exact",
                    "profile::tests::named_profile_wins_over_environment",
                ])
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
            let client = profile.connect(None).await?;
            let remote = std::sync::Arc::new(crate::storage::Remote { client, profile });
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
        assert!(saved.connect(None).await.is_err());
        Ok(())
    }
    #[test]
    fn original_profile_keeps_its_authentication_method() -> Result<()> {
        let json = r#"{"id":"id","name":"Old","endpoint":"","region":"","bucket":"","path_style":false,"aws_profile":"","stored_key":true}"#;
        let p: Profile = serde_json::from_str(json)?;
        assert!(p.stored_key && !p.ask_for_keys);
        assert_eq!(p.key_id(), format!("objectwatch://{}/{}", p.id, p.endpoint));
        let next = Profile {
            credential_id: Some("new".into()),
            ..p.clone()
        };
        assert_ne!(p.key_id(), next.key_id());
        Ok(())
    }

    #[test]
    fn forgetting_a_profile_removes_only_its_own_pairs() -> Result<()> {
        let a = Bookmark::Local("one".into());
        let b = Bookmark::Local("two".into());
        let remote = Bookmark::Remote {
            profile: "session".into(),
            bucket: "test".into(),
            prefix: String::new(),
        };
        let settings = Settings {
            bookmarks: vec![a.clone(), remote.clone()],
            sync_pairs: vec![
                [a.clone(), remote.clone()],
                [remote, b.clone()],
                [b.clone(), a.clone()],
            ],
            ..Settings::default()
        };
        let mut saved: Settings = serde_json::from_slice(&serde_json::to_vec(&settings)?)?;
        saved.forget_profile("session");
        assert!(saved.bookmarks == [a.clone()]);
        assert!(saved.sync_pairs == [[b, a]]);
        Ok(())
    }
}
