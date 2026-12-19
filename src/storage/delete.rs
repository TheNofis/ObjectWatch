use super::{Location, s3::checked_etag};
use crate::model::{Entry, Kind, validate_name};
use anyhow::{Context, Result, ensure};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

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
                    checked_etag(item.etag.as_deref())
                        .with_context(|| format!("Cannot safely delete {}", item.name))?;
                }
            }
            plan.push((location.clone(), item));
        }
    }
    // Remove empty folder markers only after their approved children.
    plan.reverse();
    Ok(plan)
}

pub async fn delete(plan: &[(Location, Entry)], stop: &AtomicBool) -> Result<()> {
    let total = plan.len();
    for (i, (loc, item)) in plan.iter().enumerate() {
        ensure!(
            !stop.load(Relaxed),
            "Stopped after deleting {i} of {total} items"
        );
        loc.remove(item).await.with_context(|| {
            format!(
                "Deleted {i} of {total} items. Could not delete {} in {}",
                item.name,
                loc.describe()
            )
        })?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[tokio::test]
    async fn deletion_stops_on_cancel_or_first_change() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let location = Location::Local(temp.path().into());
        for name in ["a", "b", "c"] {
            fs::write(temp.path().join(name), b"item")?;
        }
        let items = location.list().await?;
        let plan = removals(location.clone(), items).await?;
        let stop = AtomicBool::new(true);
        assert!(delete(&plan, &stop).await.is_err());
        assert_eq!(location.list().await?.len(), 3);
        stop.store(false, Relaxed);
        let path = |i: usize| temp.path().join(&plan[i].1.name);
        fs::write(path(1), b"changed")?;
        let error = delete(&plan, &stop).await.unwrap_err();
        assert!(error.to_string().contains("Deleted 1 of 3"));
        assert!(!path(0).exists());
        assert_eq!(fs::read(path(1))?, b"changed");
        assert_eq!(fs::read(path(2))?, b"item");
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
