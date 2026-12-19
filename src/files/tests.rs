use super::*;
#[test]
fn listing_preserves_names_and_rejects_traversal() -> Result<()> {
    let rows = ftp_entries(
        vec![
            "type=cdir; .".into(),
            "type=dir;modify=20260201081500; docs".into(),
            "type=file;size=41;modify=20260201081501; a b; 雪.txt".into(),
        ],
        true,
    )?;
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].kind, Kind::Folder);
    assert!(rows[1].modified.is_some());
    assert_eq!(rows[1].name, "a b; 雪.txt");
    assert_eq!(rows[1].size, 41);
    assert!(ftp_entries(vec!["type=file; ../outside".into()], true).is_err());
    let rows = ftp_entries(
        vec!["-rw-r--r-- 1 user group 18 Nov 05 2025 hello world".into()],
        false,
    )?;
    assert_eq!(rows[0].name, "hello world");
    Ok(())
}
use crate::{
    plan::plan,
    storage::Location,
    transfer::{Cancelled, Conflict, Progress, Transfer},
};
use std::{fs, path::PathBuf, sync::atomic::Ordering::Relaxed};

fn fixture() -> Result<PathBuf> {
    Ok(std::env::var_os("OBJECTWATCH_FILE_FIXTURE")
        .context("Start tests/file_servers.py and run the printed command")?
        .into())
}

fn profile(protocol: Protocol) -> Result<Profile> {
    let dir = fixture()?;
    let name = match protocol {
        Protocol::Ftp => "ftp",
        Protocol::Ftps => "ftps",
        Protocol::ImplicitFtps => "implicit",
        Protocol::Sftp => "sftp",
    };
    Ok(Profile {
        name: name.into(),
        endpoint: "127.0.0.1".into(),
        server: Some(ServerSettings {
            protocol,
            port: fs::read_to_string(dir.join(format!("{name}.port")))?.parse()?,
            username: "tester".into(),
            folder: String::new(),
            key_file: String::new(),
            fingerprint: if protocol == Protocol::Sftp {
                fs::read_to_string(dir.join("fingerprint"))?
            } else {
                String::new()
            },
        }),
        ..Default::default()
    })
}

async fn connect(p: Profile) -> Result<Location> {
    let server = FileServer::connect(p, "fixture-only".into()).await?;
    let start = server.start.clone();
    Ok(Location::Files(server, start))
}

async fn folder(protocol: Protocol) -> Result<Location> {
    let root = connect(profile(protocol)?).await?;
    let name = uuid::Uuid::new_v4().to_string();
    root.create(&name).await?;
    let dir = root.child(&name)?;
    assert!(dir.parent().unwrap().same_folder(&root));
    Ok(dir)
}

#[tokio::test]
#[ignore = "requires tests/file_servers.py"]
async fn ssh_trust_and_encrypted_private_key() -> Result<()> {
    let mut p = profile(Protocol::Sftp)?;
    let server = p.server.as_mut().unwrap();
    let fingerprint = std::mem::take(&mut server.fingerprint);
    let error = connect(p.clone())
        .await
        .err()
        .context("Untrusted server accepted")?;
    assert_eq!(error.downcast::<UnknownHost>()?.fingerprint, fingerprint);
    p.server.as_mut().unwrap().fingerprint = "SHA256:wrong".into();
    let error = connect(p.clone())
        .await
        .err()
        .context("Changed host accepted")?;
    assert!(error.to_string().contains("host key changed"), "{error:#}");
    let server = p.server.as_mut().unwrap();
    server.fingerprint = fingerprint;
    server.key_file = fixture()?.join("id_ed25519").display().to_string();
    connect(p).await?.list().await?;
    Ok(())
}

#[tokio::test]
#[ignore = "requires tests/file_servers.py"]
async fn file_server_round_trips() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let local = Location::Local(tmp.path().into());
    let name = "a b; 雪.txt";
    let content = "sample data\n".repeat(34_000);
    fs::write(tmp.path().join(name), &content)?;
    let file = local.list().await?.remove(0);
    for protocol in [
        Protocol::Ftp,
        Protocol::Ftps,
        Protocol::ImplicitFtps,
        Protocol::Sftp,
    ] {
        eprintln!("Testing {protocol:?}");
        let dir = folder(protocol).await?;
        let mut job = Transfer::new(local.clone(), file.clone(), dir.clone());
        job.run(&Progress::default()).await?;
        let item = dir.list().await?.remove(0);
        assert_eq!(item.name, name);
        assert_eq!(item.size, file.size);
        assert!(job.matches(&item).await?);
        assert!(
            plan(local.clone(), dir.clone(), None, false, true)
                .await?
                .is_empty()
        );
        assert_eq!(
            dir.preview(&item).await?.len(),
            crate::inspect::PREVIEW_LIMIT as usize
        );
        assert!(
            job.run(&Progress::default())
                .await
                .unwrap_err()
                .is::<Conflict>()
        );
        job.replace = Some(item);
        job.run(&Progress::default()).await?;
        let item = dir.list().await?.remove(0);
        dir.rename(&item, "renamed").await?;
        let item = dir.list().await?.remove(0);
        let mut download = Transfer::new(dir.clone(), item, local.clone());
        download.move_source = true;
        download.run(&Progress::default()).await?;
        assert_eq!(fs::read_to_string(tmp.path().join("renamed"))?, content);
        fs::remove_file(tmp.path().join("renamed"))?;
        assert!(dir.list().await?.is_empty());
        assert!(dir.remove_empty().await?);
    }
    Ok(())
}

#[tokio::test]
#[ignore = "requires tests/file_servers.py"]
async fn cancelled_upload_preserves_source_and_cleans_up() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let local = Location::Local(tmp.path().into());
    fs::write(tmp.path().join("file"), vec![1; 32_768])?;
    for protocol in [Protocol::Ftp, Protocol::Sftp] {
        let dir = folder(protocol).await?;
        let mut job = Transfer::new(local.clone(), local.list().await?.remove(0), dir.clone());
        job.move_source = true;
        let progress = Progress::default();
        progress.limit.store(16_384, Relaxed);
        let cancel = async {
            while progress.bytes.load(Relaxed) == 0 {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            progress.cancelled.store(true, Relaxed);
            std::future::pending::<Result<()>>().await
        };
        let err = tokio::select! {
            result = job.run(&progress) => result.unwrap_err(),
            _ = cancel => unreachable!(),
        };
        assert!(err.is::<Cancelled>(), "{err:#}");
        assert!(dir.list().await?.is_empty());
        assert!(dir.remove_empty().await?);
        assert!(tmp.path().join("file").exists());
    }
    Ok(())
}
