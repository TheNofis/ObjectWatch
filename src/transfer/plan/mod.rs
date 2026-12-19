use super::Transfer;
use crate::{
    model::{Entry, Kind, validate_name},
    storage::{
        Location,
        s3::{Record, RecordKind, Target},
    },
};
use anyhow::{Context, Result, ensure};
use std::{collections::HashMap, path::PathBuf};
#[cfg(test)]
mod tests;

pub async fn plan(
    from: Location,
    to: Location,
    selection: Option<Vec<Entry>>,
    move_source: bool,
    show_hidden: bool,
) -> Result<Vec<Transfer>> {
    build(from, to, selection, move_source, show_hidden, None).await
}

pub async fn external(
    paths: Vec<PathBuf>,
    dest: Location,
    show_hidden: bool,
) -> Result<Vec<Transfer>> {
    let mut rows = vec![];
    for path in paths {
        let name = path
            .file_name()
            .and_then(|v| v.to_str())
            .context("Unsupported name")?;
        let parent = path.parent().context("Select a folder or file")?.to_owned();
        let meta = tokio::fs::symlink_metadata(&path).await?;
        let item = Entry::local(name.into(), &meta)?;
        rows.extend(
            plan(
                Location::Local(parent),
                dest.clone(),
                Some(vec![item]),
                false,
                show_hidden,
            )
            .await?,
        );
    }
    Ok(rows)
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
            !from.contains(&to) && !to.contains(&from),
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
                    !src.contains(&dst) && (!move_source || !dst.contains(&src)),
                    "Cannot move or copy overlapping folders"
                );
                if move_source {
                    cleanup.push((src.clone(), task.item.clone()))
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

pub fn download_version(
    target: &Target,
    record: &Record,
    dest: &std::path::Path,
) -> Result<Transfer> {
    let RecordKind::Version(size) = record.kind else {
        anyhow::bail!("Choose an object version")
    };
    ensure!(dest.is_absolute(), "Enter an absolute file path");
    let parent = dest.parent().context("Choose a destination folder")?;
    let name = dest
        .file_name()
        .and_then(|v| v.to_str())
        .context("Choose a destination filename")?;
    validate_name(name)?;
    let key = record.key.rsplit('/').next().unwrap_or_default();
    validate_name(key)?;
    let prefix = &record.key[..record.key.len() - key.len()];
    let from = Location::S3(target.remote.clone(), target.bucket.clone(), prefix.into());
    let item = Entry {
        name: key.into(),
        size,
        kind: Kind::File,
        etag: record.etag.clone(),
        modified: None,
        #[cfg(unix)]
        file_id: None,
    };
    let mut job = Transfer::new(from, item, Location::Local(parent.into()));
    job.version = Some(record.id.clone());
    job.name = name.into();
    Ok(job)
}
