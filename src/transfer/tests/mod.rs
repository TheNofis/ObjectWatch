mod s3;
use super::stream::Output;
use super::*;
use crate::model::Conflict;
use std::{fs, time::Duration};

#[cfg(unix)]
#[tokio::test]
async fn swapped_source_with_the_same_size_and_timestamp_is_rejected() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("item");
    fs::write(&path, b"old")?;
    let modified = fs::metadata(&path)?.modified()?;
    let from = Location::Local(temp.path().into());
    let item = from.list().await?.remove(0);
    fs::rename(&path, temp.path().join("previous"))?;
    fs::write(&path, b"new")?;
    fs::File::options()
        .write(true)
        .open(&path)?
        .set_modified(modified)?;
    let job = Transfer::new(from.clone(), item.clone(), from.child("out")?);
    assert!(job.run(&Progress::default()).await.is_err());
    assert!(from.preview(&item).await.is_err());
    assert!(from.remove(&item).await.is_err());
    assert_eq!(fs::read(path)?, b"new");
    assert!(!temp.path().join("out/item").exists());
    Ok(())
}

#[tokio::test]
async fn oversized_stream_stops_before_writing_extra_bytes() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("item");
    fs::write(&path, b"123")?;
    let from = Location::Local(temp.path().into());
    let job = Transfer::new(
        from.clone(),
        from.list().await?.remove(0),
        from.child("out")?,
    );
    let mut input = job.input().await?;
    fs::write(path, b"1234")?;
    let dest = temp.path().join("partial");
    let output = Output::Local(tokio::fs::File::create(&dest).await?);
    let error = job
        .copy_to(&mut input, &Progress::default(), output)
        .await
        .unwrap_err();
    assert!(error.to_string().contains("exceeded"));
    assert!(fs::metadata(dest)?.len() <= 3);
    Ok(())
}

#[tokio::test]
async fn empty_folder_move_preserves_source_if_destination_disappears() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let from = Location::Local(temp.path().into());
    from.create("folder").await?;
    let items = from.list().await?;
    from.create("out").await?;
    let to = from.child("out")?;
    let jobs = crate::transfer::plan(from, to, Some(items), true, false).await?;
    let progress = Progress::default();
    let published = jobs[0].publish(&progress).await?;
    fs::remove_dir(temp.path().join("out/folder"))?;
    assert!(jobs[0].finish_move(&progress, published).await.is_err());
    assert!(temp.path().join("folder").is_dir());
    Ok(())
}

#[cfg(unix)]
#[tokio::test]
async fn move_cleanup_leaves_a_replaced_folder_alone() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let from = Location::Local(temp.path().into());
    from.create("folder").await?;
    let items = from.list().await?;
    from.create("out").await?;
    let to = from.child("out")?;
    let jobs = crate::transfer::plan(from.clone(), to, Some(items), true, false).await?;
    fs::rename(temp.path().join("folder"), temp.path().join("old"))?;
    from.create("folder").await?;
    let error = jobs[0].run(&Progress::default()).await.unwrap_err();
    assert!(error.is::<IncompleteMove>());
    assert!(temp.path().join("folder").is_dir());
    Ok(())
}

#[tokio::test]
async fn move_keeps_source_when_the_published_file_is_lost_or_changed() -> Result<()> {
    let temp = tempfile::tempdir_in(std::env::temp_dir().canonicalize()?)?;
    let source = temp.path().join("item");
    let dest = temp.path().join("out/item");
    fs::write(&source, b"original")?;
    let from = Location::Local(temp.path().into());
    let mut job = Transfer::new(
        from.clone(),
        from.list().await?.remove(0),
        from.child("out")?,
    );
    job.move_source = true;
    for replace in [false, true] {
        let progress = Progress::default();
        let published = job.publish(&progress).await?;
        assert_eq!(fs::read(&dest)?, b"original");
        fs::remove_file(&dest)?;
        if replace {
            fs::write(&dest, b"newer")?;
        }
        assert!(job.finish_move(&progress, published).await.is_err());
        assert_eq!(fs::read(&source)?, b"original");
    }
    assert_eq!(fs::read(dest)?, b"newer");
    Ok(())
}

#[tokio::test]
async fn cancellation_and_conflicts_preserve_destination() -> Result<()> {
    let temp = tempfile::tempdir_in(std::env::temp_dir().canonicalize()?)?;
    let source = temp.path().join("source");
    fs::create_dir(&source)?;
    fs::write(source.join("item"), vec![1; 1024])?;
    let dest = temp.path().join("item");
    fs::write(&dest, b"original")?;
    let from = Location::Local(source);
    let mut job = Transfer::new(
        from.clone(),
        from.list().await?.remove(0),
        Location::Local(temp.path().into()),
    );
    let progress = Progress::default();
    let conflict = job
        .run(&progress)
        .await
        .unwrap_err()
        .downcast::<Conflict>()?;
    job.replace = Some(conflict.0);
    progress.limit.store(512, Relaxed);
    let (r, ()) = tokio::join!(job.run(&progress), async {
        tokio::time::sleep(Duration::from_millis(150)).await;
        progress.cancel();
    });
    assert!(r.unwrap_err().is::<Cancelled>());
    assert_eq!(fs::read(&dest)?, b"original");

    let progress = Progress::default();
    progress.limit.store(8192, Relaxed);
    let (r, ()) = tokio::join!(job.run(&progress), async {
        tokio::time::sleep(Duration::from_millis(40)).await;
        let file = fs::File::options()
            .write(true)
            .open(temp.path().join("source/item"))
            .unwrap();
        file.set_modified(std::time::SystemTime::now() + Duration::from_secs(3))
            .unwrap();
    });
    assert!(r.unwrap_err().to_string().contains("File changed"));
    assert_eq!(fs::read(dest)?, b"original");
    assert_eq!(fs::read_dir(temp.path())?.count(), 2);
    Ok(())
}
