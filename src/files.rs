//! FTP and SFTP use absolute, slash-separated paths. Directories end in a slash.
use crate::{
    profile::{Profile, Protocol, ServerSettings, server_folder},
    storage::{Entry, Kind, validate_name},
};
use anyhow::{Context, Result, ensure};
use russh::{
    client,
    keys::{self, HashAlg, PrivateKeyWithHashAlg, PublicKeyOrCertificate},
};
use russh_sftp::{
    client::{
        SftpSession,
        error::Error as SftpError,
        fs::{File, Metadata},
    },
    protocol::{OpenFlags, StatusCode},
};
use std::{
    sync::Arc,
    time::{Duration, SystemTime},
};
use suppaftp::{
    FtpError, Status,
    list::ListParser,
    tokio::{AsyncRustlsConnector, AsyncRustlsFtpStream, AsyncRustlsStream, TransferStream},
    tokio_rustls::{
        TlsConnector,
        rustls::{self, ClientConfig, RootCertStore},
    },
    types::FileType,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    sync::Mutex,
    time::timeout,
};

const TIMEOUT: Duration = Duration::from_secs(30);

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

async fn sftp(host: &str, settings: &ServerSettings, password: &str) -> Result<SftpSession> {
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

fn tls_connector() -> Result<AsyncRustlsConnector> {
    let mut roots = RootCertStore::empty();
    roots.add_parsable_certificates(rustls_native_certs::load_native_certs().certs);
    ensure!(!roots.is_empty(), "No trusted TLS certificates found");
    let config = ClientConfig::builder_with_provider(Arc::new(
        rustls::crypto::aws_lc_rs::default_provider(),
    ))
    .with_safe_default_protocol_versions()?
    .with_root_certificates(roots)
    .with_no_client_auth();
    Ok(TlsConnector::from(Arc::new(config)).into())
}

async fn ftp(
    host: &str,
    settings: &ServerSettings,
    password: &str,
) -> Result<AsyncRustlsFtpStream> {
    let addr = (host, settings.port);
    let mut ftp = match settings.protocol {
        Protocol::Ftp => AsyncRustlsFtpStream::connect(addr).await?,
        Protocol::Ftps => {
            AsyncRustlsFtpStream::connect(addr)
                .await?
                .into_secure(tls_connector()?, host)
                .await?
        }
        Protocol::ImplicitFtps => {
            #[allow(deprecated)]
            let mut client =
                AsyncRustlsFtpStream::connect_secure_implicit(addr, tls_connector()?, host).await?;
            client
                .custom_command("PBSZ 0", &[Status::CommandOk])
                .await?;
            client
                .custom_command("PROT P", &[Status::CommandOk])
                .await?;
            client
        }
        Protocol::Sftp => unreachable!(),
    };
    // A PASV reply may advertise a different host. Only use the control peer.
    ftp.set_passive_nat_workaround(true);
    if host.contains(':') {
        ftp.set_mode(suppaftp::Mode::ExtendedPassive);
    }
    ftp.login(settings.username.as_str(), password)
        .await
        .context("FTP login failed")?;
    ftp.transfer_type(FileType::Binary).await?;
    Ok(ftp)
}

enum Session {
    Ftp(Box<AsyncRustlsFtpStream>),
    Sftp(SftpSession),
}

pub enum ServerFile {
    Ftp(TransferStream<AsyncRustlsStream>),
    Sftp(Box<File>),
}

impl ServerFile {
    pub async fn read(&mut self, bytes: &mut [u8]) -> Result<usize> {
        Ok(timeout(TIMEOUT, async {
            match self {
                Self::Ftp(f) => f.read(bytes).await,
                Self::Sftp(f) => f.read(bytes).await,
            }
        })
        .await
        .context("Server read timed out")??)
    }
    pub async fn write_all(&mut self, bytes: &[u8]) -> Result<()> {
        timeout(TIMEOUT, async {
            match self {
                Self::Ftp(f) => f.write_all(bytes).await,
                Self::Sftp(f) => f.write_all(bytes).await,
            }
        })
        .await
        .context("Server write timed out")??;
        Ok(())
    }
    pub async fn finish(self) -> Result<()> {
        timeout(TIMEOUT, async {
            match self {
                Self::Ftp(f) => f.finish().await?,
                Self::Sftp(f) => f.close().await?,
            }
            Ok(())
        })
        .await
        .context("Waiting for the server to confirm the transfer timed out")?
    }
}

fn file_entry(
    name: String,
    folder: bool,
    size: u64,
    modified: Option<SystemTime>,
) -> Result<Entry> {
    validate_name(&name)?;
    Ok(Entry {
        name,
        kind: if folder { Kind::Folder } else { Kind::File },
        size: if folder { 0 } else { size },
        modified: modified.and_then(|m| m.try_into().ok()),
        etag: None,
    })
}

fn ssh_entry(name: String, meta: Metadata) -> Result<Entry> {
    let ty = meta.file_type();
    ensure!(
        ty.is_dir() || ty.is_file(),
        "Cannot follow a server symlink or special file"
    );
    ensure!(
        ty.is_dir() || meta.size.is_some(),
        "Server did not return the size of {name}"
    );
    file_entry(name, ty.is_dir(), meta.len(), meta.modified().ok())
}

fn ftp_entry(name: &str, file: &suppaftp::list::File) -> Result<Entry> {
    ensure!(!file.is_symlink(), "Cannot follow a server symlink");
    let modified = (file.modified() != SystemTime::UNIX_EPOCH).then_some(file.modified());
    file_entry(
        name.to_owned(),
        file.is_directory(),
        file.size() as u64,
        modified,
    )
}

fn unsupported(status: Status) -> bool {
    matches!(
        status,
        Status::BadCommand
            | Status::BadArguments
            | Status::NotImplemented
            | Status::NotImplementedParameter
    )
}

fn ftp_entries(lines: Vec<String>, mlsd: bool, lookup: Option<&str>) -> Result<Vec<Entry>> {
    let mut rows = vec![];
    for line in lines {
        if line.is_empty() || (!mlsd && line.starts_with("total ")) {
            continue;
        }
        let file = if mlsd {
            let (facts, name) = line
                .split_once("; ")
                .context("Invalid FTP directory entry")?;
            if lookup.is_some_and(|wanted| wanted != name) {
                continue;
            }
            if facts
                .split(';')
                .any(|v| v.eq_ignore_ascii_case("type=cdir") || v.eq_ignore_ascii_case("type=pdir"))
            {
                continue;
            }
            if facts
                .split(';')
                .any(|v| v.to_ascii_lowercase().starts_with("type=os.unix=slink"))
            {
                ensure!(lookup.is_none(), "Cannot follow a server symlink");
                continue;
            }
            ListParser::parse_mlsd(&line)
        } else {
            ListParser::parse_posix(&line).or_else(|_| ListParser::parse_dos(&line))
        }
        .map_err(|_| anyhow::anyhow!("Cannot safely read a server directory entry"))?;
        if matches!(file.name(), "." | "..")
            || lookup.is_some_and(|name| file.name() != name)
            || (lookup.is_none() && file.is_symlink())
        {
            continue;
        }
        rows.push(ftp_entry(file.name(), &file)?);
    }
    Ok(rows)
}

async fn ftp_list(
    ftp: &mut AsyncRustlsFtpStream,
    dir: &str,
    lookup: Option<&str>,
) -> Result<Vec<Entry>> {
    ftp.cwd(dir).await?;
    match ftp.mlsd(None).await {
        Ok(lines) => ftp_entries(lines, true, lookup),
        Err(FtpError::UnexpectedResponse(r)) if unsupported(r.status) => {
            ftp_entries(ftp.list(None).await?, false, lookup)
        }
        Err(e) => Err(e.into()),
    }
}

impl Session {
    async fn connect(profile: &Profile, password: &str) -> Result<Self> {
        let settings = profile
            .server
            .as_ref()
            .context("Missing file server settings")?;
        let host = ServerSettings::host(&profile.endpoint)?;
        timeout(TIMEOUT, async {
            Ok(if settings.protocol == Protocol::Sftp {
                Self::Sftp(sftp(&host, settings, password).await?)
            } else {
                Self::Ftp(Box::new(ftp(&host, settings, password).await?))
            })
        })
        .await
        .context("Connection timed out")?
    }

    async fn list(&mut self, dir: &str) -> Result<Vec<Entry>> {
        match self {
            Self::Sftp(s) => s
                .read_dir(dir)
                .await?
                .filter_map(|row| {
                    let t = row.file_type();
                    (t.is_dir() || t.is_file()).then(|| ssh_entry(row.file_name(), row.metadata()))
                })
                .collect(),
            Self::Ftp(f) => ftp_list(f, dir, None).await,
        }
    }

    async fn entry(&mut self, dir: &str, name: &str) -> Result<Option<Entry>> {
        validate_name(name)?;
        match self {
            Self::Sftp(s) => match s.symlink_metadata(format!("{dir}{name}")).await {
                Ok(meta) => Ok(Some(ssh_entry(name.into(), meta)?)),
                Err(SftpError::Status(e)) if e.status_code == StatusCode::NoSuchFile => Ok(None),
                Err(e) => Err(e.into()),
            },
            Self::Ftp(ftp) => {
                // MLST avoids downloading an entire folder for each file in a large transfer.
                let path = format!("{dir}{name}");
                match ftp.mlst(Some(&path)).await {
                    Ok(line) => {
                        if let Ok(file) = ListParser::parse_mlst(&line)
                            && (file.name() == path || file.name() == name)
                        {
                            return Ok(Some(ftp_entry(name, &file)?));
                        }
                    }
                    // A 550 can mean permission denied. Confirm absence in the parent listing.
                    Err(FtpError::UnexpectedResponse(r))
                        if unsupported(r.status) || r.status == Status::FileUnavailable => {}
                    Err(e) => return Err(e.into()),
                }
                Ok(ftp_list(ftp, dir, Some(name)).await?.pop())
            }
        }
    }

    async fn mkdir(&mut self, path: &str) -> Result<()> {
        match self {
            Self::Ftp(f) => f.mkdir(path).await?,
            Self::Sftp(s) => s.create_dir(path).await?,
        }
        Ok(())
    }
    async fn rename(&mut self, from: &str, to: &str, replace: bool) -> Result<()> {
        match self {
            Self::Ftp(f) => f.rename(from, to).await?,
            Self::Sftp(s) if replace => {
                ensure!(
                    s.posix_rename(from, to).await?,
                    "This server cannot atomically replace files. Use Keep both."
                );
            }
            Self::Sftp(s) => s.rename(from, to).await?,
        }
        Ok(())
    }

    async fn remove(&mut self, path: &str, folder: bool) -> Result<()> {
        match self {
            Self::Ftp(f) if folder => f.rmdir(path).await?,
            Self::Ftp(f) => f.rm(path).await?,
            Self::Sftp(s) if folder => s.remove_dir(path).await?,
            Self::Sftp(s) => s.remove_file(path).await?,
        }
        Ok(())
    }
}

pub struct FileServer {
    pub profile: Profile,
    pub start: String,
    password: String,
    control: Mutex<Option<Session>>,
}

impl FileServer {
    pub async fn connect(profile: Profile, password: String) -> Result<Arc<Self>> {
        profile.validate()?;
        let settings = profile.server.as_ref().context("Missing file server")?;
        ensure!(
            !password.is_empty() || !settings.key_file.is_empty(),
            "Enter your password"
        );
        ensure!(
            settings.protocol == Protocol::Sftp || !password.contains(['\r', '\n', '\0']),
            "Invalid FTP password"
        );
        let mut session = Session::connect(&profile, &password).await?;
        let start = if settings.folder.is_empty() {
            let home = timeout(TIMEOUT, async {
                Ok::<_, anyhow::Error>(match &mut session {
                    Session::Ftp(f) => f.pwd().await?,
                    Session::Sftp(s) => s.canonicalize(".").await?,
                })
            })
            .await??;
            server_folder(&home)?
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

    pub fn same_server(&self, other: &Self) -> bool {
        self.profile
            .endpoint
            .eq_ignore_ascii_case(&other.profile.endpoint)
            && self.settings().port == other.settings().port
    }

    // Only return a synchronized control channel to the pool. A cancelled command may leave an unread reply.
    async fn command<T>(&self, f: impl AsyncFnOnce(&mut Session) -> Result<T>) -> Result<T> {
        let mut slot = self.control.lock().await;
        let mut conn = match slot.take() {
            Some(client) => client,
            None => Session::connect(&self.profile, &self.password).await?,
        };
        let value = timeout(TIMEOUT, f(&mut conn))
            .await
            .context("Server operation timed out")??;
        *slot = Some(conn);
        Ok(value)
    }

    pub async fn list(&self, dir: &str) -> Result<Vec<Entry>> {
        self.command(async |s| s.list(dir).await).await
    }

    pub async fn entry(&self, dir: &str, name: &str) -> Result<Option<Entry>> {
        self.command(async |s| s.entry(dir, name).await).await
    }

    pub async fn check(&self, dir: &str, item: &Entry) -> Result<()> {
        ensure!(
            self.entry(dir, &item.name).await?.as_ref() == Some(item),
            "Server item changed. Refresh and retry"
        );
        Ok(())
    }

    pub async fn create(&self, dir: &str, name: &str) -> Result<()> {
        validate_name(name)?;
        self.command(async |s| s.mkdir(&format!("{dir}{name}")).await)
            .await
    }

    pub async fn ensure_directory(&self, dir: &str) -> Result<()> {
        self.command(async |s| {
            let mut parent = String::from("/");
            for name in dir.split('/').filter(|v| !v.is_empty()) {
                validate_name(name)?;
                let path = format!("{parent}{name}");
                match s.entry(&parent, name).await? {
                    Some(e) => ensure!(e.kind == Kind::Folder, "{path} is not a directory"),
                    None => s.mkdir(&path).await?,
                }
                parent = path + "/";
            }
            Ok(())
        })
        .await
    }

    pub async fn rename(&self, dir: &str, item: &Entry, new: &str) -> Result<()> {
        validate_name(new)?;
        self.command(async |s| {
            ensure!(
                s.entry(dir, &item.name).await?.as_ref() == Some(item),
                "The source changed. Refresh and retry"
            );
            ensure!(
                s.entry(dir, new).await?.is_none(),
                "Destination already exists"
            );
            s.rename(
                &format!("{dir}{}", item.name),
                &format!("{dir}{new}"),
                false,
            )
            .await
        })
        .await
    }

    pub async fn remove(&self, dir: &str, item: &Entry) -> Result<()> {
        self.command(async |s| {
            ensure!(
                s.entry(dir, &item.name).await?.as_ref() == Some(item),
                "Server item changed. Refresh and retry"
            );
            s.remove(&format!("{dir}{}", item.name), item.kind == Kind::Folder)
                .await
        })
        .await
    }

    pub async fn remove_empty(&self, dir: &str) -> Result<bool> {
        ensure!(dir != "/", "Cannot delete the server root");
        self.command(async |s| {
            if !s.list(dir).await?.is_empty() {
                return Ok(false);
            }
            if let Session::Ftp(f) = s {
                f.cwd("/").await?;
            }
            s.remove(dir.trim_end_matches('/'), true).await?;
            Ok(true)
        })
        .await
    }

    pub async fn open(&self, dir: &str, name: &str, write: bool) -> Result<ServerFile> {
        validate_name(name)?;
        let path = format!("{dir}{name}");
        // Data streams use independent FTP control channels, so a paused job cannot stall browsing.
        if self.settings().protocol == Protocol::Sftp {
            return self
                .command(async |s| {
                    let Session::Sftp(session) = s else {
                        unreachable!()
                    };
                    let flags = if write {
                        OpenFlags::WRITE | OpenFlags::CREATE | OpenFlags::EXCLUDE
                    } else {
                        OpenFlags::READ
                    };
                    Ok(ServerFile::Sftp(Box::new(
                        session.open_with_flags(path, flags).await?,
                    )))
                })
                .await;
        }
        let Session::Ftp(mut session) = Session::connect(&self.profile, &self.password).await?
        else {
            unreachable!()
        };
        timeout(TIMEOUT, async {
            Ok(ServerFile::Ftp(if write {
                session.put_with_stream(path).await?
            } else {
                session.retr_as_stream(path).await?
            }))
        })
        .await
        .context("Opening the FTP data channel timed out")?
    }

    pub async fn discard(&self, dir: &str, name: &str) -> Result<()> {
        self.command(async |s| s.remove(&format!("{dir}{name}"), false).await)
            .await
    }

    pub async fn publish(
        &self,
        dir: &str,
        temp: &str,
        name: &str,
        size: u64,
        replace: Option<&Entry>,
    ) -> Result<()> {
        self.command(async |s| {
            let saved = s.entry(dir, temp).await?.context("Upload is missing")?;
            ensure!(
                saved.kind == Kind::File && saved.size == size,
                "Server reported a different upload size"
            );
            let current = s.entry(dir, name).await?;
            if current.as_ref() != replace {
                let entry = current.context("Destination was removed. Retry to copy again")?;
                ensure!(entry.kind == Kind::File, "Destination is a folder");
                return Err(crate::transfer::Conflict(entry).into());
            }
            s.rename(
                &format!("{dir}{temp}"),
                &format!("{dir}{name}"),
                replace.is_some(),
            )
            .await
        })
        .await
    }
}

#[cfg(test)]
mod tests;
