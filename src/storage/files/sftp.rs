use super::{ServerFile, Session, file_entry};
use crate::model::Entry;
use anyhow::{Result, ensure};
use russh_sftp::{
    client::{SftpSession, error::Error as SftpError, fs::Metadata},
    protocol::{OpenFlags, StatusCode},
};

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

pub(super) async fn list(s: &SftpSession, dir: &str) -> Result<Vec<Entry>> {
    s.read_dir(dir)
        .await?
        .filter_map(|row| {
            let t = row.file_type();
            (t.is_dir() || t.is_file()).then(|| ssh_entry(row.file_name(), row.metadata()))
        })
        .collect()
}

pub(super) async fn entry(s: &SftpSession, dir: &str, name: &str) -> Result<Option<Entry>> {
    match s.symlink_metadata(format!("{dir}{name}")).await {
        Ok(meta) => Ok(Some(ssh_entry(name.into(), meta)?)),
        Err(SftpError::Status(e)) if e.status_code == StatusCode::NoSuchFile => Ok(None),
        Err(e) => Err(e.into()),
    }
}

pub(super) async fn open(session: &mut Session, path: String, write: bool) -> Result<ServerFile> {
    let Session::Sftp(session) = session else {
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
}
