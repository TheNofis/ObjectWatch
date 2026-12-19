use super::*;
use crate::{
    plan::plan,
    storage::Location,
    transfer::{Cancelled, Conflict, Progress, Transfer},
};
use std::{fs, path::PathBuf, sync::atomic::Ordering::Relaxed};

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

#[tokio::test]
#[ignore = "requires tests/file_servers.py"]
async fn move_tree_between_servers_with_empty_files_and_folders() -> Result<()> {
    let source = folder(Protocol::Ftps).await?;
    let target = folder(Protocol::Sftp).await?;
    let temp = tempfile::tempdir()?;
    fs::create_dir_all(temp.path().join("tree/empty"))?;
    fs::write(temp.path().join("tree/zero"), [])?;
    fs::write(temp.path().join("tree/file"), "payload")?;
    let local = Location::Local(temp.path().into());
    for job in plan(local.clone(), source.clone(), None, false, true).await? {
        job.run(&Progress::default()).await?;
    }
    let tree = source.child("tree")?;
    assert!(!tree.remove_empty().await?);
    assert!(plan(source.clone(), tree, None, false, true).await.is_err());
    let tasks = plan(
        source.clone(),
        target.clone(),
        Some(source.list().await?),
        true,
        true,
    )
    .await?;
    assert_eq!(tasks.len(), 3);
    let mut group = tokio::task::JoinSet::new();
    for task in tasks {
        group.spawn(async move { task.run(&Progress::default()).await });
    }
    while let Some(done) = group.join_next().await {
        done??;
    }
    assert!(source.list().await?.is_empty());
    assert!(
        plan(local, target.clone(), None, false, true)
            .await?
            .is_empty()
    );
    let tree = target.child("tree")?;
    for child in tree.list().await? {
        tree.remove(&child).await?;
    }
    assert!(tree.remove_empty().await?);
    assert!(target.remove_empty().await?);
    assert!(source.remove_empty().await?);
    Ok(())
}

#[tokio::test]
#[ignore = "requires tests/file_servers.py and a local S3 test server"]
async fn bridge_s3_multipart() -> Result<()> {
    let root = crate::storage::test_root().await?;
    let bucket = format!("ow-bridge-{}", uuid::Uuid::new_v4());
    root.create(&bucket).await?;
    let s3 = root.child(&bucket)?;
    let temp = tempfile::tempdir()?;
    let local = Location::Local(temp.path().into());
    fs::write(
        temp.path().join("data.bin"),
        vec![0x9b; 8 * 1024 * 1024 + 19],
    )?;
    let ftp = folder(Protocol::Ftp).await?;
    let sftp = folder(Protocol::Sftp).await?;
    for (from, to) in [(&local, &ftp), (&ftp, &s3), (&s3, &sftp)] {
        let mut job = Transfer::new(from.clone(), from.list().await?.remove(0), to.clone());
        job.move_source = !matches!(from, Location::Local(_));
        job.run(&Progress::default()).await?;
    }
    assert!(s3.list().await?.is_empty());
    let item = sftp.list().await?.remove(0);
    assert!(
        Transfer::new(sftp.clone(), item.clone(), local.clone())
            .matches(&local.list().await?.remove(0))
            .await?
    );
    sftp.remove(&item).await?;
    assert!(ftp.remove_empty().await?);
    assert!(sftp.remove_empty().await?);
    if let Location::S3(r, ..) = root {
        r.client.delete_bucket().bucket(bucket).send().await?;
    }
    Ok(())
}

#[tokio::test]
#[ignore = "requires tests/file_servers.py"]
async fn ftps_rejects_an_unrelated_certificate_name() -> Result<()> {
    for protocol in [Protocol::Ftps, Protocol::ImplicitFtps] {
        let mut p = profile(protocol)?;
        // The fixture certificate only covers the numeric loopback address.
        p.endpoint = "localhost".into();
        let err = connect(p)
            .await
            .err()
            .context("FTPS accepted the wrong hostname")?;
        assert!(format!("{err:#}").contains("certificate"), "{err:#}");
    }
    Ok(())
}

#[tokio::test]
#[ignore = "requires tests/file_servers.py"]
async fn moving_through_a_second_hostname_preserves_the_file() -> Result<()> {
    let loc = folder(Protocol::Ftp).await?;
    let Location::Files(server, dir) = &loc else {
        unreachable!()
    };
    let mut file = server.open(dir, "shared", true).await?;
    file.write_all(b"keep").await?;
    file.finish().await?;

    let mut p = profile(Protocol::Ftp)?;
    p.endpoint = "localhost".into();
    p.server.as_mut().unwrap().folder = dir.clone();
    let alias = connect(p).await?;
    let item = loc.list().await?.remove(0);
    let mut job = Transfer::new(loc.clone(), item.clone(), alias.clone());
    job.move_source = true;
    job.replace = Some(alias.list().await?.remove(0));
    let err = job.run(&Progress::default()).await.unwrap_err();
    assert!(err.to_string().contains("same file"), "{err:#}");
    assert_eq!(loc.preview(&item).await?, "keep");
    loc.remove(&item).await?;
    assert!(loc.remove_empty().await?);
    Ok(())
}

#[tokio::test]
#[ignore = "requires tests/file_servers.py"]
async fn publishing_checks_for_newer_files_after_upload() -> Result<()> {
    for protocol in [Protocol::Ftp, Protocol::Sftp] {
        let loc = folder(protocol).await?;
        let Location::Files(server, dir) = &loc else {
            unreachable!()
        };
        for (name, data) in [("partial", "sent"), ("target", "newer")] {
            let mut file = server.open(dir, name, true).await?;
            file.write_all(data.as_bytes()).await?;
            file.finish().await?;
        }
        let err = server
            .publish(dir, "partial", "target", 4, None)
            .await
            .unwrap_err();
        assert!(err.is::<Conflict>(), "{err:#}");
        server.discard(dir, "partial").await?;
        let item = loc.list().await?.remove(0);
        assert_eq!(loc.preview(&item).await?, "newer");
        loc.remove(&item).await?;
        assert!(loc.remove_empty().await?);
    }
    Ok(())
}
