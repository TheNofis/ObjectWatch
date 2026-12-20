use super::*;
use std::time::Duration;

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
            progress.cancel();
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

#[tokio::test]
#[ignore = "requires tests/file_servers.py"]
async fn edit_server_file_checks_content_and_cleans_up() -> Result<()> {
    for protocol in [
        Protocol::Ftp,
        Protocol::Ftps,
        Protocol::ImplicitFtps,
        Protocol::Sftp,
    ] {
        let loc = folder(protocol).await?;
        let Location::Files(server, dir) = &loc else {
            unreachable!()
        };
        let name = "config.yml";
        let mut file = server.open(dir, name, true).await?;
        if let ServerFile::Sftp(handle) = &file {
            let mut attrs = russh_sftp::client::fs::Metadata::empty();
            attrs.permissions = Some(0o700);
            handle.set_metadata(attrs).await?;
        }
        file.write_all(b"a: 1").await?;
        file.finish().await?;
        let first = loc.read_text(name).await?.unwrap();
        let second = first.save("a: 2".into()).await?;
        if protocol == Protocol::Sftp {
            let file = server.open(dir, name, false).await?;
            if let ServerFile::Sftp(handle) = &file {
                assert_eq!(handle.metadata().await?.permissions.unwrap() & 0o777, 0o700);
            }
            file.finish().await?;
        }
        assert!(first.save("a: 3".into()).await.is_err());
        assert_eq!(loc.read_text(name).await?.unwrap().text(), "a: 2");
        second.save(String::new()).await?;
        assert_eq!(loc.read_text(name).await?.unwrap().text(), "");
        let entries = loc.list().await?;
        assert_eq!(entries.len(), 1);
        loc.remove(&entries[0]).await?;
        assert!(loc.remove_empty().await?);
    }
    Ok(())
}
