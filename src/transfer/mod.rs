//! Copy and move execution. A successful write must be verified before source removal.
mod destination;
mod plan;
mod progress;
mod queue;
mod s3;
mod stream;
#[cfg(test)]
mod tests;

use crate::{
    model::{Entry, Kind, validate_name},
    storage::{Location, s3::checked_etag},
};
use anyhow::{Context, Result, bail, ensure};
pub use plan::{download_version, external, plan, rename_remote};
pub(crate) use progress::{Cancelled, Progress};
pub use queue::{Job, Operation, Queue, QueueSummary, Retry, Status};
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering::Relaxed},
};

#[derive(Debug)]
struct IncompleteMove;

impl std::fmt::Display for IncompleteMove {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("Destination was written. Check both locations before continuing")
    }
}

enum Published {
    Folder,
    File(Entry),
    S3(Option<String>),
}

#[derive(Clone)]
pub struct Transfer {
    pub from: Location,
    pub item: Entry,
    pub to: Location,
    pub name: String,
    pub replace: Option<Entry>,
    pub version: Option<String>,
    pub move_source: bool,
    cleanup: Option<Arc<MoveCleanup>>,
}

struct MoveCleanup {
    remaining: AtomicUsize,
    folders: Vec<(Location, Entry)>,
}

impl Transfer {
    fn interferes_with(&self, other: &Self) -> bool {
        (self.name == other.name && self.to.same_folder(&other.to))
            || (self.name == other.item.name && self.to.same_folder(&other.from))
            || (self.item.name == other.name && self.from.same_folder(&other.to))
            || ((self.move_source || other.move_source)
                && self.item.name == other.item.name
                && self.from.same_folder(&other.from))
    }

    pub(crate) fn new(from: Location, item: Entry, to: Location) -> Self {
        Self {
            from,
            to,
            name: item.name.clone(),
            item,
            replace: None,
            version: None,
            move_source: false,
            cleanup: None,
        }
    }

    fn clean_up_after_move(files: &mut [Transfer], folders: Vec<(Location, Entry)>) {
        if folders.is_empty() {
            return;
        }
        let group = Arc::new(MoveCleanup {
            remaining: AtomicUsize::new(files.len()),
            folders,
        });
        for file in files {
            file.cleanup = Some(group.clone())
        }
    }

    pub(crate) async fn run(&self, progress: &Progress) -> Result<()> {
        let published = self.publish(progress).await?;
        if self.move_source {
            self.finish_move(progress, published)
                .await
                .context(IncompleteMove)?;
        }
        Ok(())
    }

    fn validate(&self) -> Result<()> {
        validate_name(&self.item.name)?;
        validate_name(&self.name)?;
        ensure!(
            self.version.is_none() || (matches!(self.to, Location::Local(_)) && !self.move_source),
            "A specific version can only be downloaded"
        );
        ensure!(
            !self.to.is_root() && self.item.kind != Kind::Bucket,
            "Choose a destination folder"
        );
        ensure!(
            !self.from.same_folder(&self.to) || self.item.name != self.name,
            "Source and destination are identical"
        );
        if let Location::S3(_, bucket, prefix) = &self.from
            && self.item.kind == Kind::File
        {
            checked_etag(self.item.etag.as_deref())?;
            // Two different endpoints can address the same underlying bucket.
            if self.move_source
                && let Location::S3(_, other, path) = &self.to
                && bucket == other
                && prefix == path
                && self.item.name == self.name
                && self
                    .replace
                    .as_ref()
                    .is_some_and(|e| self.item.etag == e.etag)
            {
                bail!(
                    "These connections may point to the same object. Copy to a different key first"
                )
            }
        }
        Ok(())
    }

    async fn finish_move(&self, progress: &Progress, published: Published) -> Result<()> {
        progress.ready().await?;
        if self.item.kind == Kind::Folder {
            self.to.check_folder(&self.name).await?;
        } else {
            let changed = "Destination changed after copying. Source kept";
            match published {
                Published::File(saved) => {
                    #[cfg(target_os = "linux")]
                    if let Location::Local(dir) = &self.to {
                        tokio::fs::File::open(dir).await?.sync_all().await?;
                    }
                    ensure!(
                        saved.size == self.item.size && self.destination().await? == Some(saved),
                        changed
                    )
                }
                Published::S3(etag) => {
                    let etag = etag.context("No ETag returned for the copy. Source kept")?;
                    let current = self.destination().await?.context(changed)?;
                    ensure!(
                        current.etag == Some(etag) && current.size == self.item.size,
                        changed
                    );
                }
                Published::Folder => unreachable!(),
            }
            ensure!(!progress.cancelled(), Cancelled);
            self.from
                .remove(&self.item)
                .await
                .context("Copied, but could not delete source")?;
        }
        if let Some(cleanup) = &self.cleanup
            && cleanup.remaining.fetch_sub(1, Relaxed) == 1
        {
            for (dir, original) in cleanup.folders.iter().rev() {
                progress.ready().await?;
                if let Location::Local(path) = dir {
                    // Removing children changes the parent timestamp and size.
                    let current = Entry::local(
                        original.name.clone(),
                        &tokio::fs::symlink_metadata(path).await?,
                    )?;
                    ensure!(
                        current.kind == Kind::Folder,
                        "Source folder changed. Check {}",
                        dir.describe()
                    );
                    #[cfg(unix)]
                    ensure!(
                        current.file_id == original.file_id,
                        "Source folder changed. Check {}",
                        dir.describe()
                    );
                }
                dir.remove_empty().await.with_context(|| {
                    format!("Moved files but could not clean up {}", dir.describe())
                })?;
            }
        }
        Ok(())
    }
}
