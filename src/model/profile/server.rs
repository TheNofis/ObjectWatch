use crate::model::validate_name;
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};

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

    pub(super) fn validate(&self, host: &str) -> Result<()> {
        ServerSettings::host(host)?;
        ensure!(self.port != 0, "Enter a port between 1 and 65535");
        ensure!(
            !self.username.trim().is_empty() && !self.username.chars().any(char::is_control),
            "Enter a valid username"
        );
        if !self.folder.is_empty() {
            server_folder(&self.folder)?;
        }
        if !self.key_file.is_empty() {
            ensure!(
                self.protocol == Protocol::Sftp
                    && std::path::Path::new(&self.key_file).is_absolute(),
                "Enter an absolute path to the SSH private key"
            );
        }
        ensure!(
            self.fingerprint.is_empty()
                || (self.protocol == Protocol::Sftp && self.fingerprint.starts_with("SHA256:")),
            "Invalid SSH host key fingerprint"
        );
        Ok(())
    }
}

pub fn server_folder(path: &str) -> Result<String> {
    ensure!(
        path.starts_with('/'),
        "Enter an absolute server folder starting with /"
    );
    let mut result = String::from("/");
    for part in path.split('/').filter(|s| !s.is_empty()) {
        validate_name(part)?;
        result.push_str(part);
        result.push('/');
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Bookmark, Profile, Settings};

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
}
