use super::*;
use std::fs;

#[tokio::test]
async fn preview_is_read_only_and_compares_content() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let a = dir.path().join("src");
    let b = dir.path().join("dst");
    fs::create_dir_all(a.join("new/empty"))?;
    fs::create_dir_all(&b)?;
    fs::write(a.join("same"), b"same")?;
    fs::write(a.join("diff"), b"1234")?;
    fs::write(a.join("new/file"), b"hello")?;
    fs::write(a.join(".private"), b"secret")?;
    fs::write(b.join("same"), b"same")?;
    fs::write(b.join("diff"), b"4321")?;
    fs::write(b.join("extra"), b"keep")?;
    let source = Location::Local(a);
    let dest = Location::Local(b.clone());
    let changes = plan(source.clone(), dest.clone(), None, false, false).await?;
    assert_eq!(changes.len(), 3);
    assert!(
        changes
            .iter()
            .any(|t| t.name == "diff" && t.replace.is_some())
    );
    assert_eq!(fs::read(b.join("diff"))?, b"4321");
    assert!(!b.join("new").exists());
    for task in changes {
        task.run(&Default::default()).await?;
    }
    assert!(b.join("new/empty").is_dir());
    assert_eq!(fs::read(b.join("extra"))?, b"keep");
    assert!(!b.join(".private").exists());
    assert!(
        plan(source.clone(), dest, None, false, false)
            .await?
            .is_empty()
    );
    assert!(
        plan(source.clone(), source.child("new")?, None, false, false)
            .await
            .is_err()
    );
    Ok(())
}

#[tokio::test]
async fn stale_sync_plan_cannot_replace_a_newer_file() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let source = temp.path().join("source");
    let target = temp.path().join("target");
    fs::create_dir(&source)?;
    fs::create_dir(&target)?;
    fs::write(source.join("item"), b"replace")?;
    let file = target.join("item");
    fs::write(&file, b"initial")?;
    let mut jobs = plan(
        Location::Local(source),
        Location::Local(target),
        None,
        false,
        false,
    )
    .await?;
    assert_eq!(jobs.len(), 1);
    let job = jobs.pop().unwrap();
    fs::write(&file, b"changed")?;
    let new_time = fs::metadata(&file)?.modified()? + std::time::Duration::from_secs(3);
    fs::File::options()
        .write(true)
        .open(&file)?
        .set_modified(new_time)?;
    let error = job.run(&Default::default()).await.unwrap_err();
    assert!(error.is::<crate::model::Conflict>());
    assert_eq!(fs::read(&file)?, b"changed");
    fs::remove_file(&file)?;
    assert!(job.run(&Default::default()).await.is_err());
    assert!(!file.exists());
    Ok(())
}

#[cfg(unix)]
#[tokio::test]
async fn refuses_a_selected_folder_swapped_for_a_symlink() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let source = temp.path().join("source");
    let outside = temp.path().join("outside");
    let target = temp.path().join("target");
    fs::create_dir_all(source.join("folder"))?;
    fs::create_dir(&outside)?;
    fs::create_dir(&target)?;
    fs::write(outside.join("private"), b"keep")?;
    let from = Location::Local(source.clone());
    let selected = from.list().await?;
    fs::remove_dir(source.join("folder"))?;
    std::os::unix::fs::symlink(&outside, source.join("folder"))?;
    assert!(
        plan(from, Location::Local(target), Some(selected), true, false)
            .await
            .is_err()
    );
    Ok(())
}

#[cfg(unix)]
#[tokio::test]
async fn refuses_to_write_through_a_nested_symlink() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let source = temp.path().join("source");
    let target = temp.path().join("target");
    let outside = temp.path().join("outside");
    fs::create_dir_all(source.join("escape"))?;
    fs::write(source.join("escape/file"), b"private")?;
    fs::create_dir(&outside)?;
    fs::create_dir(&target)?;
    std::os::unix::fs::symlink(&outside, target.join("escape"))?;
    let jobs = plan(
        Location::Local(source),
        Location::Local(target),
        None,
        false,
        false,
    )
    .await?;
    assert_eq!(jobs.len(), 1);
    assert!(jobs[0].run(&Default::default()).await.is_err());
    assert!(!outside.join("file").exists());
    Ok(())
}

#[tokio::test]
async fn moving_a_tree_keeps_unselected_files_and_cleans_empty_parents() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let source = temp.path().join("source");
    let target = temp.path().join("target");
    fs::create_dir_all(source.join("folder/empty"))?;
    fs::create_dir_all(source.join("folder/nested"))?;
    fs::create_dir(&target)?;
    fs::write(source.join("folder/nested/data"), b"data")?;
    fs::write(source.join("folder/.private"), b"private")?;
    let from = Location::Local(source.clone());
    let to = Location::Local(target.clone());
    let jobs = plan(from.clone(), to, Some(from.list().await?), true, false).await?;
    assert_eq!(jobs.len(), 2);
    for task in jobs {
        task.run(&Default::default()).await?;
    }
    assert!(target.join("folder/empty").is_dir());
    assert_eq!(fs::read(target.join("folder/nested/data"))?, b"data");
    assert!(source.join("folder/.private").exists());
    assert!(!source.join("folder/nested").exists());
    assert!(!source.join("folder/empty").exists());
    let item = from.list().await?.remove(0);
    from.rename(&item, "new").await?;
    assert!(source.join("new/.private").exists());
    Ok(())
}

#[tokio::test]
#[ignore = "requires the local S3 test server (see README)"]
async fn rename_remote_folder_preserves_data_and_refuses_a_merge() -> Result<()> {
    let root = crate::storage::test_root().await?;
    let bucket = format!("ow-rename-{}", uuid::Uuid::new_v4());
    root.create(&bucket).await?;
    let base = root.child(&bucket)?;
    let Location::S3(r, ..) = &base else {
        unreachable!()
    };
    base.create("old").await?;
    base.child("old")?.create("empty").await?;
    r.client
        .put_object()
        .bucket(&bucket)
        .key("old/item")
        .body(aws_sdk_s3::primitives::ByteStream::from_static(b"content"))
        .send()
        .await?;
    base.create("other").await?;
    let old = Entry::folder("old");
    assert!(
        rename_remote(base.clone(), old.clone(), "other".into())
            .await
            .is_err()
    );
    let tasks = rename_remote(base.clone(), old, "new".into()).await?;
    assert_eq!(tasks.len(), 2);
    for task in tasks {
        task.run(&Default::default()).await?;
    }
    let folders = base.list().await?;
    assert_eq!(folders.len(), 2);
    assert!(folders.iter().all(|e| e.name != "old"));
    let renamed = base.child("new")?;
    let items = renamed.list().await?;
    assert_eq!(items.len(), 2);
    for item in items {
        if item.kind == Kind::File {
            assert_eq!(renamed.preview(&item).await?, "content");
        }
        renamed.remove(&item).await?;
    }
    for item in folders {
        base.remove(&item).await?;
    }
    r.client.delete_bucket().bucket(bucket).send().await?;
    Ok(())
}
