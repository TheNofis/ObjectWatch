use super::{FileServer, ServerFile, Session, TIMEOUT, file_entry};
use crate::model::Entry;
use anyhow::{Context, Result, ensure};
use std::time::SystemTime;
use suppaftp::{FtpError, Status, list::ListParser, tokio::AsyncRustlsFtpStream};
use tokio::time::timeout;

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

pub(super) async fn list(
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

pub(super) async fn entry(
    ftp: &mut AsyncRustlsFtpStream,
    dir: &str,
    name: &str,
) -> Result<Option<Entry>> {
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
    Ok(list(ftp, dir, Some(name)).await?.pop())
}

pub(super) async fn open(server: &FileServer, path: String, write: bool) -> Result<ServerFile> {
    // Data streams use independent FTP control channels, so a paused job cannot stall browsing.
    let Session::Ftp(mut session) = server.new_session().await? else {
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Kind;
    #[test]
    fn listing_preserves_names_and_rejects_traversal() -> Result<()> {
        let rows = ftp_entries(
            vec![
                "type=cdir; .".into(),
                "type=OS.unix=slink:/other; link".into(),
                "type=dir;modify=20260201081500; docs".into(),
                "type=file;size=41;modify=20260201081501; a b; 雪.txt".into(),
            ],
            true,
            None,
        )?;
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].kind, Kind::Folder);
        assert!(rows[1].modified.is_some());
        assert_eq!(rows[1].name, "a b; 雪.txt");
        assert_eq!(rows[1].size, 41);
        assert!(ftp_entries(vec!["type=file; ../outside".into()], true, None).is_err());
        let rows = ftp_entries(
            vec!["-rw-r--r-- 1 user group 18 Nov 05 2025 hello world".into()],
            false,
            None,
        )?;
        assert_eq!(rows[0].name, "hello world");
        Ok(())
    }

    #[test]
    fn hidden_symlinks_still_block_writes() -> Result<()> {
        for (line, mlsd) in [
            (
                "lrwxrwxrwx 1 user group 5 Nov 05 2025 alias -> other",
                false,
            ),
            ("type=link; alias", true),
            ("type=OS.unix=slink:other; alias", true),
        ] {
            assert!(ftp_entries(vec![line.into()], mlsd, None)?.is_empty());
            assert!(ftp_entries(vec![line.into()], mlsd, Some("other"))?.is_empty());
            assert!(ftp_entries(vec![line.into()], mlsd, Some("alias")).is_err());
        }
        Ok(())
    }
}
