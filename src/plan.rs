use crate::{
    storage::{Entry, Kind, Location, validate_name},
    transfer::Transfer,
};
use anyhow::{Result, ensure};
use std::collections::HashMap;

fn overlaps(from: &Location, to: &Location) -> bool {
    match (from, to) {
        (Location::Local(src), Location::Local(dest)) => dest.starts_with(src),
        (Location::Files(a, pa), Location::Files(b, pb)) => a.same_server(b) && pb.starts_with(pa),
        (Location::S3(a, ba, pa), Location::S3(b, bb, pb)) => {
            a.profile.endpoint.trim_end_matches('/') == b.profile.endpoint.trim_end_matches('/')
                && ba == bb
                && pb.starts_with(pa)
        }
        _ => false,
    }
}

pub async fn plan(
    from: Location,
    to: Location,
    selection: Option<Vec<Entry>>,
    move_source: bool,
    show_hidden: bool,
) -> Result<Vec<Transfer>> {
    build(from, to, selection, move_source, show_hidden, None).await
}

pub async fn removals(from: Location, items: Vec<Entry>) -> Result<Vec<(Location, Entry)>> {
    let mut pending = vec![(from, items)];
    let mut plan = vec![];
    while let Some((location, items)) = pending.pop() {
        for item in items {
            validate_name(&item.name)?;
            if matches!(location, Location::S3(..)) {
                if item.kind == Kind::Folder {
                    ensure!(!location.is_root(), "Open the bucket first");
                    let dir = location.child(&item.name)?;
                    let children = dir.list().await?;
                    pending.push((dir, children));
                } else if item.kind == Kind::File {
                    ensure!(item.etag.is_some(), "Missing ETag for {}", item.name);
                }
            }
            plan.push((location.clone(), item));
        }
    }
    // Remove empty folder markers only after their approved children.
    plan.reverse();
    Ok(plan)
}

pub async fn rename_remote(loc: Location, item: Entry, name: String) -> Result<Vec<Transfer>> {
    validate_name(&name)?;
    ensure!(
        matches!(loc, Location::S3(..)) && !loc.is_root(),
        "Choose an object or folder"
    );
    ensure!(item.name != name, "Choose a different name");
    if item.kind == Kind::Folder {
        let target = loc.child(&name)?;
        let Location::S3(r, b, p) = &target else {
            unreachable!()
        };
        let found = r
            .client
            .list_objects_v2()
            .bucket(b)
            .prefix(p)
            .max_keys(1)
            .send()
            .await?;
        ensure!(found.contents().is_empty(), "This folder already exists");
    }
    build(loc.clone(), loc, Some(vec![item]), true, true, Some(name)).await
}

async fn build(
    mut from: Location,
    mut to: Location,
    selection: Option<Vec<Entry>>,
    move_source: bool,
    show_hidden: bool,
    mut rename: Option<String>,
) -> Result<Vec<Transfer>> {
    for location in [&mut from, &mut to] {
        if let Location::Local(dir) = location {
            *dir = tokio::fs::canonicalize(&*dir).await?;
        }
    }
    ensure!(
        !from.is_root() && !to.is_root(),
        "Open a folder or bucket in each pane"
    );
    ensure!(
        rename.is_some() || !from.same_folder(&to),
        "Choose a different destination"
    );
    let sync = selection.is_none();
    if sync {
        ensure!(
            !overlaps(&from, &to) && !overlaps(&to, &from),
            "Choose two separate folders"
        );
    }
    let mut files = vec![];
    let mut cleanup = vec![];
    let mut dirs = vec![(from, to, selection, true, None)];
    while let Some((from, to, selection, exists, folder)) = dirs.pop() {
        let items = match selection {
            Some(items) => items,
            None => {
                let mut items = from.list().await?;
                if !show_hidden && matches!(from, Location::Local(_)) {
                    items.retain(|i| !i.name.starts_with('.'))
                }
                items
            }
        };
        let mut dest = HashMap::new();
        if sync && exists {
            for entry in to.list().await? {
                dest.insert((entry.name.clone(), entry.kind == Kind::File), entry);
            }
        }
        if items.is_empty()
            && (!sync || !exists)
            && let Some(task) = folder
        {
            files.push(task)
        }
        for item in items {
            validate_name(&item.name)?;
            ensure!(
                item.kind != Kind::Bucket,
                "Open the bucket before transferring files"
            );
            let mut task = Transfer::new(from.clone(), item, to.clone());
            task.move_source = move_source;
            if let Some(name) = rename.take() {
                task.name = name
            }
            let name = &task.item.name;
            if task.item.kind == Kind::Folder {
                let src = from.child(name)?;
                if let Location::Local(dir) = &src {
                    task.item
                        .check_local(&tokio::fs::symlink_metadata(dir).await?)?;
                }
                let dst = to.child(&task.name)?;
                ensure!(
                    !overlaps(&src, &dst) && (!move_source || !overlaps(&dst, &src)),
                    "Cannot move or copy overlapping folders"
                );
                if move_source {
                    cleanup.push(src.clone())
                }
                let exists = dest.contains_key(&(name.clone(), false));
                dirs.push((src, dst, None, exists, Some(task)));
            } else {
                if let Some(other) = dest.get(&(name.clone(), true)) {
                    if task.matches(other).await? {
                        continue;
                    }
                    task.replace = Some(other.clone());
                }
                files.push(task);
            }
        }
    }
    Transfer::clean_up_after_move(&mut files, cleanup);
    Ok(files)
}

#[cfg(test)]
mod tests {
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
        assert!(error.is::<crate::transfer::Conflict>());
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

    #[tokio::test]
    #[ignore = "requires the local S3 test server (see README)"]
    async fn folder_deletion_leaves_new_and_unrelated_objects_alone() -> Result<()> {
        let root = crate::storage::test_root().await?;
        let bucket = format!("ow-delete-{}", uuid::Uuid::new_v4());
        root.create(&bucket).await?;
        let base = root.child(&bucket)?;
        let Location::S3(r, ..) = &base else {
            unreachable!()
        };
        base.create("cut").await?;
        let put = |key| r.client.put_object().bucket(&bucket).key(key).send();
        put("cut/nested/.file").await?;
        put("cut-backup/file").await?;
        let planned = removals(base.clone(), vec![Entry::folder("cut")]).await?;
        assert_eq!(planned.len(), 3);
        assert_eq!(planned[0].1.name, ".file");
        put("cut/new").await?;
        for (i, (loc, item)) in planned.into_iter().enumerate() {
            assert_eq!(loc.remove(&item).await.is_ok(), i != 2);
        }
        let remaining = base.child("cut")?.list().await?;
        assert_eq!(remaining.len(), 1);
        assert_eq!(remaining[0].name, "new");
        assert_eq!(base.child("cut-backup")?.list().await?.len(), 1);
        for (loc, item) in removals(base.clone(), base.list().await?).await? {
            loc.remove(&item).await?;
        }
        r.client.delete_bucket().bucket(bucket).send().await?;
        Ok(())
    }
}
