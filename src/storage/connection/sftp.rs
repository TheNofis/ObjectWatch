use super::TIMEOUT;
use crate::model::ServerSettings;
use anyhow::{Context, Result, ensure};
use russh::{
    client,
    keys::{self, HashAlg, PrivateKeyWithHashAlg, PublicKeyOrCertificate},
};
use russh_sftp::client::SftpSession;
use std::{sync::Arc, time::Duration};

#[derive(Clone, Debug)]
pub struct UnknownHost {
    pub host: String,
    pub port: u16,
    pub fingerprint: String,
}

impl std::fmt::Display for UnknownHost {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "Verify the SSH host key {}", self.fingerprint)
    }
}
impl std::error::Error for UnknownHost {}

struct HostKey {
    host: String,
    port: u16,
    expected: String,
}

impl client::Handler for HostKey {
    type Error = anyhow::Error;
    async fn check_server_key(&mut self, presented: &PublicKeyOrCertificate) -> Result<bool> {
        let key = presented.public_key();
        let fingerprint = key.fingerprint(HashAlg::Sha256).to_string();
        if self.expected.is_empty() {
            if keys::known_hosts::check_known_hosts(&self.host, self.port, &key)
                .context("SSH host key conflicts with known_hosts")?
            {
                return Ok(true);
            }
            return Err(UnknownHost {
                host: self.host.clone(),
                port: self.port,
                fingerprint,
            }
            .into());
        }
        ensure!(
            self.expected == fingerprint,
            "SSH host key changed. Expected {}. Received {fingerprint}. Verify with the administrator before reconnecting.",
            self.expected
        );
        Ok(true)
    }
}

pub(super) async fn connect(
    host: &str,
    settings: &ServerSettings,
    password: &str,
) -> Result<SftpSession> {
    let handler = HostKey {
        host: host.into(),
        port: settings.port,
        expected: settings.fingerprint.clone(),
    };
    let config = client::Config {
        keepalive_interval: Some(Duration::from_secs(20)),
        ..Default::default()
    };
    let mut ssh = client::connect(Arc::new(config), (host, settings.port), handler).await?;
    let user = settings.username.as_str();
    let result = if settings.key_file.is_empty() {
        ssh.authenticate_password(user, password).await?
    } else {
        let path = settings.key_file.clone();
        let passphrase = (!password.is_empty()).then(|| password.to_owned());
        let key =
            tokio::task::spawn_blocking(move || keys::load_secret_key(path, passphrase.as_deref()))
                .await?
                .context("Could not read the SSH private key. Check its path and passphrase")?;
        let hash = ssh.best_supported_rsa_hash().await?.flatten();
        ssh.authenticate_publickey(user, PrivateKeyWithHashAlg::new(Arc::new(key), hash))
            .await?
    };
    ensure!(
        result.success(),
        "SSH authentication failed. Check the username and password or private key"
    );
    let channel = ssh.channel_open_session().await?;
    channel.request_subsystem(true, "sftp").await?;
    let session = SftpSession::new(channel.into_stream()).await?;
    session.set_timeout(TIMEOUT.as_secs());
    Ok(session)
}
