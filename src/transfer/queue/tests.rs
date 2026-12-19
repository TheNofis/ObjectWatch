use super::*;
use crate::{
    model::{Entry, Kind},
    storage::Location,
};
use std::{fs, time::Duration};

fn file(name: &str) -> Entry {
    Entry {
        kind: Kind::File,
        size: 4096,
        ..Entry::folder(name)
    }
}

fn task(name: &str) -> Transfer {
    Transfer::new(
        Location::Local("in".into()),
        file(name),
        Location::Local("out".into()),
    )
}

#[test]
fn limits_workers_and_serializes_clashing_paths_without_blocking_others() {
    let mut q = Queue::default();
    let mut writer = task("other");
    writer.name = "same".into();
    let mut reader = task("same");
    reader.from = writer.to.clone();
    reader.to = Location::Local("archive".into());
    let mut mover = task("same");
    mover.move_source = true;
    mover.to = reader.to.clone();
    q.enqueue([
        task("same"),
        writer,
        reader,
        mover,
        task("b"),
        task("c"),
        task("d"),
    ]);
    assert_eq!(q.start_next(0).unwrap().0, 0);
    assert_eq!(q.start_next(0).unwrap().0, 4);
    assert_eq!(q.start_next(0).unwrap().0, 5);
    assert!(q.start_next(0).is_none());
    q.finish(4, Ok(()));
    q.clear_history();
    q.cancel(4);
    assert_eq!(q.start_next(0).unwrap().0, 6);
    q.finish(0, Ok(()));
    assert_eq!(q.start_next(0).unwrap().0, 1);
    assert_eq!(q.active(), 5);
    assert_eq!(q.attention(), 0);
}

#[tokio::test]
async fn conflict_retries_are_bound_to_one_attempt() -> Result<()> {
    let dir = tempfile::tempdir_in(std::env::temp_dir().canonicalize()?)?;
    let from = Location::Local(dir.path().into());
    fs::write(dir.path().join("item"), b"new")?;
    let item = from.list().await?.remove(0);
    let to = from.child("out")?;
    fs::create_dir(dir.path().join("out"))?;
    let existing = dir.path().join("out/item");
    fs::write(&existing, b"old")?;
    let mut q = Queue::default();
    q.enqueue([Transfer::new(from, item, to)]);
    let (first, work) = q.start_next(0).unwrap();
    q.finish(first, work.await);
    assert_eq!(q.job(first, false).unwrap().state, Status::Conflict);
    assert_eq!(q.attention(), 1);
    assert!(q.retry(first, Retry::Restart).is_err());
    assert!(
        q.retry(first, Retry::KeepBoth("../outside".into()))
            .is_err()
    );
    q.retry(first, Retry::Replace)?;
    let (second, work) = q.start_next(0).unwrap();
    q.finish(first, Ok(()));
    q.cancel(first);
    assert_eq!(q.job(second, false).unwrap().state, Status::Running);
    fs::write(&existing, b"changed")?;
    q.finish(second, work.await);
    assert_eq!(q.job(second, false).unwrap().state, Status::Conflict);
    q.retry(second, Retry::KeepBoth("copy".into()))?;
    let (third, work) = q.start_next(0).unwrap();
    q.finish(third, work.await);
    assert_eq!(q.job(third, true).unwrap().state, Status::Complete);
    assert_eq!(fs::read(&existing)?, b"changed");
    assert_eq!(fs::read(dir.path().join("out/copy"))?, b"new");
    Ok(())
}

#[tokio::test]
async fn shutdown_cancels_waiters_and_drains_paused_work() -> Result<()> {
    let mut q = Queue::default();
    q.enqueue([task("running"), task("waiting")]);
    q.toggle(None);
    assert!(q.all_paused() && q.start_next(0).is_none());
    q.toggle(None);
    let (id, work) = q.start_next(30).unwrap();
    q.set_limit(60);
    assert_eq!(q.current[&id].progress.limit.load(Relaxed), 60);
    q.toggle(Some(id));
    let work = tokio::spawn(work);
    tokio::task::yield_now().await;
    assert!(!work.is_finished());
    q.shutdown();
    assert_eq!(q.active(), 1);
    assert!(q.start_next(0).is_none());
    q.enqueue([task("late")]);
    assert!(q.retry(1, Retry::Restart).is_err());
    q.finish(
        id,
        tokio::time::timeout(Duration::from_secs(2), work).await??,
    );
    assert_eq!(q.active(), 0);
    assert!(q.closing());
    assert_eq!(q.ids(true).len(), 2);
    assert!(q.history.values().all(|j| j.state == Status::Cancelled));
    Ok(())
}

#[test]
fn a_published_move_never_restarts_as_a_fresh_copy() {
    let mut q = Queue::default();
    q.enqueue([task("item")]);
    let id = q.start_next(0).unwrap().0;
    q.shutdown();
    q.finish(
        id,
        Err(anyhow::Error::new(Cancelled).context(IncompleteMove)),
    );
    assert!(matches!(
        q.job(id, false).unwrap().state,
        Status::Incomplete(_)
    ));
    assert!(!q.closing());
    assert!(q.retry(id, Retry::Restart).is_err());
    q.cancel(id);
    assert_eq!(q.attention(), 1);
    q.acknowledge(id);
    assert_eq!(q.attention(), 0);
    assert!(q.retry(id, Retry::Restart).is_err());
    assert!(q.start_next(0).is_none());
}

#[tokio::test]
async fn summary_tracks_active_rows_by_attempt_without_counting_history() -> Result<()> {
    let remote = crate::storage::test_root().await?.child("bucket")?;
    let mut upload = task("one");
    upload.to = remote.clone();
    let mut download = task("two");
    download.from = remote;
    let mut q = Queue::default();
    q.enqueue([upload, download, task("three"), task("four")]);
    let first = q.start_next(0).unwrap().0;
    let second = q.start_next(0).unwrap().0;
    for id in [first, second] {
        q.current[&id].progress.bytes.store(4096, Relaxed);
    }
    assert!(q.summary().upload_rate > 0);
    q.toggle(Some(first));
    q.toggle(Some(2));
    let state = q.summary();
    assert_eq!(state.upload_rate, 0);
    assert!(state.download_rate > 0);
    assert_eq!((state.running, state.queued, state.paused), (1, 1, 2));
    q.finish(second, Err(Conflict(file("two")).into()));
    assert_eq!(q.summary().conflicts, 1);
    assert_eq!(q.summary().download_rate, 0);
    q.skip(Some(second));
    assert_eq!(q.summary().conflicts, 0);
    assert!(q.job(second, false).is_none());
    assert_eq!(q.ids(false).collect::<Vec<_>>(), [0, 2, 3]);
    assert_eq!(q.job(second, true).unwrap().state, Status::Skipped);
    Ok(())
}
