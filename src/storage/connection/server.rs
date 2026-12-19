use super::{TIMEOUT, ftp, sftp};
use crate::model::{Profile, Protocol, ServerSettings, server_folder};
use anyhow::{Context, Result, ensure};
use russh_sftp::client::SftpSession;
use std::sync::Arc;
use suppaftp::tokio::AsyncRustlsFtpStream;
use tokio::{sync::Mutex, time::timeout};

pub struct FileServer {
    pub profile: Profile,
    pub(super) start: String,
    password: String,
    control: Mutex<Option<Session>>,
}

impl FileServer {
    pub(super) async fn connect(profile: Profile, password: String) -> Result<Arc<Self>> {
        profile.validate()?;
        let settings = profile.server.as_ref().context("Missing file server")?;
        ensure!(
            !password.is_empty() || !settings.key_file.is_empty(),
            "Enter your password"
        );
        let mut session = Session::connect(&profile, &password).await?;
        let start = if settings.folder.is_empty() {
            server_folder(&session.home().await?)?
        } else {
            server_folder(&settings.folder)?
        };
        Ok(Arc::new(Self {
            profile,
            start,
            password,
            control: Mutex::new(Some(session)),
        }))
    }

    pub fn settings(&self) -> &ServerSettings {
        self.profile.server.as_ref().unwrap()
    }

    pub(crate) fn same_server(&self, other: &Self) -> bool {
        self.profile
            .endpoint
            .eq_ignore_ascii_case(&other.profile.endpoint)
            && self.settings().port == other.settings().port
    }

    pub(in crate::storage) async fn new_session(&self) -> Result<Session> {
        Session::connect(&self.profile, &self.password).await
    }

    // Only return a synchronized control channel to the pool. A cancelled command may leave an unread reply.
    pub(in crate::storage) async fn command<T>(
        &self,
        f: impl AsyncFnOnce(&mut Session) -> Result<T>,
    ) -> Result<T> {
        let mut slot = self.control.lock().await;
        let mut conn = match slot.take() {
            Some(client) => client,
            None => self.new_session().await?,
        };
        let value = timeout(TIMEOUT, f(&mut conn))
            .await
            .context("Server operation timed out")??;
        *slot = Some(conn);
        Ok(value)
    }
}

pub(in crate::storage) enum Session {
    Ftp(Box<AsyncRustlsFtpStream>),
    Sftp(SftpSession),
}

impl Session {
    async fn connect(profile: &Profile, password: &str) -> Result<Self> {
        let settings = profile
            .server
            .as_ref()
            .context("Missing file server settings")?;
        let host = ServerSettings::host(&profile.endpoint)?;
        timeout(TIMEOUT, async {
            match settings.protocol {
                Protocol::Sftp => Ok(Self::Sftp(sftp::connect(&host, settings, password).await?)),
                Protocol::Ftp | Protocol::Ftps | Protocol::ImplicitFtps => {
                    let stream = ftp::connect(&host, settings, password).await?;
                    Ok(Self::Ftp(Box::new(stream)))
                }
            }
        })
        .await
        .context("Connection timed out")?
    }

    async fn home(&mut self) -> Result<String> {
        timeout(TIMEOUT, async {
            Ok(match self {
                Self::Ftp(f) => f.pwd().await?,
                Self::Sftp(s) => s.canonicalize(".").await?,
            })
        })
        .await
        .context("Reading the server home folder timed out")?
    }
}
