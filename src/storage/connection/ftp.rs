use super::ftps;
use crate::model::{Protocol, ServerSettings};
use anyhow::{Context, Result, ensure};
use suppaftp::{tokio::AsyncRustlsFtpStream, types::FileType};

pub(super) async fn connect(
    host: &str,
    settings: &ServerSettings,
    password: &str,
) -> Result<AsyncRustlsFtpStream> {
    ensure!(
        !password.contains(['\r', '\n', '\0']),
        "Invalid FTP password"
    );
    let mut ftp = match settings.protocol {
        Protocol::Ftp => AsyncRustlsFtpStream::connect((host, settings.port)).await?,
        Protocol::Ftps => ftps::explicit(host, settings.port).await?,
        Protocol::ImplicitFtps => ftps::implicit(host, settings.port).await?,
        Protocol::Sftp => anyhow::bail!("SFTP requires an SSH connection"),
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
