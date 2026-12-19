use super::*;
use aws_sdk_s3::primitives::ByteStream;

#[tokio::test]
#[ignore = "requires the local S3 test server (see README)"]
async fn move_checks_the_written_etag_before_deleting_the_source() -> Result<()> {
    let root = crate::storage::test_root().await?;
    let bucket = format!("ow-guard-{}", uuid::Uuid::new_v4());
    root.create(&bucket).await?;
    let to = root.child(&bucket)?;
    let Location::S3(remote, ..) = &to else {
        unreachable!()
    };
    let temp = tempfile::tempdir()?;
    let source = temp.path().join("item");
    fs::write(&source, b"first")?;
    let from = Location::Local(temp.path().into());
    let mut job = Transfer::new(from.clone(), from.list().await?.remove(0), to.clone());
    job.move_source = true;
    let progress = Progress::default();
    let published = job.publish(&progress).await?;
    remote
        .client
        .put_object()
        .bucket(&bucket)
        .key("item")
        .body(ByteStream::from_static(b"later"))
        .send()
        .await?;
    assert!(job.finish_move(&progress, published).await.is_err());
    assert_eq!(fs::read(&source)?, b"first");
    let item = to.list().await?.remove(0);
    assert_eq!(to.preview(&item).await?, "later");
    for size in [4, 6] {
        let mut stale = item.clone();
        stale.size = size;
        let check = Transfer::new(to.clone(), stale.clone(), to.clone());
        assert!(check.matches(&stale).await.is_err());
    }
    to.remove(&item).await?;
    remote.client.delete_bucket().bucket(bucket).send().await?;
    Ok(())
}

#[tokio::test]
#[ignore = "requires the local S3 test server (see README)"]
async fn cancelling_an_upload_cleans_up_uncommitted_parts() -> Result<()> {
    let root = crate::storage::test_root().await?;
    let bucket = format!("ow-cancel-{}", uuid::Uuid::new_v4());
    root.create(&bucket).await?;
    let target = root.child(&bucket)?;
    let Location::S3(remote, ..) = &target else {
        unreachable!()
    };
    let temp = tempfile::tempdir()?;
    fs::File::create(temp.path().join("large"))?.set_len(9_000_000)?;
    let source = Location::Local(temp.path().into());
    let item = source.list().await?.remove(0);
    let upload = Transfer::new(source, item, target.clone());
    let progress = Progress::default();
    progress.limit.store(1_000_000, Relaxed);
    let uploads = || {
        remote
            .client
            .list_multipart_uploads()
            .bucket(&bucket)
            .send()
    };
    let (result, cancelled) = tokio::join!(upload.run(&progress), async {
        for _ in 0..100 {
            if !uploads().await?.uploads().is_empty() {
                while progress.bytes.load(Relaxed) == 0 {
                    tokio::time::sleep(Duration::from_millis(10)).await;
                    if uploads().await?.uploads().is_empty() {
                        bail!("Upload finished without reporting progress")
                    }
                }
                assert!(progress.bytes.load(Relaxed) < 8 * 1024 * 1024);
                progress.cancel();
                return Ok(());
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        bail!("No upload in progress")
    });
    cancelled?;
    assert!(result.unwrap_err().is::<Cancelled>());
    assert!(uploads().await?.uploads().is_empty());
    assert!(target.list().await?.is_empty());
    remote.client.delete_bucket().bucket(bucket).send().await?;
    Ok(())
}

#[tokio::test]
#[ignore = "requires the local S3 test server (see README)"]
async fn s3_round_trip() -> Result<()> {
    let root = crate::storage::test_root().await?;
    let bucket = format!("ow-test-{}", uuid::Uuid::new_v4());
    root.create(&bucket).await?;
    let bucket_item = root
        .list()
        .await?
        .into_iter()
        .find(|f| f.name == bucket)
        .unwrap();
    let base = root.child(&bucket)?;
    base.create("folder").await?;
    let folder = base.list().await?.remove(0);
    let remote = base.child(&folder.name)?;
    let temp = tempfile::tempdir()?;
    let local = Location::Local(temp.path().into());
    for size in [0, 1234, 9_000_000] {
        let name = "snow + 雪.bin";
        let path = temp.path().join(name);
        let data = vec![42; size];
        fs::write(&path, &data)?;
        let item = local.list().await?.remove(0);
        let upload = Transfer::new(local.clone(), item, remote.clone());
        let progress = Progress::default();
        upload.run(&progress).await?;
        assert_eq!(progress.bytes.load(Relaxed), size as u64);
        assert!(
            upload
                .run(&Progress::default())
                .await
                .unwrap_err()
                .is::<Conflict>()
        );
        let object = remote.list().await?.remove(0);
        assert_eq!(object.name, name);
        assert_eq!(object.size, size as u64);
        let target = remote.object(name)?;
        let url = target.link(Some(300), None).await?;
        let plain = target.link(None, None).await?;
        assert!(
            plain.starts_with(&format!("{}/", target.remote.profile.endpoint))
                && !plain.contains('?')
        );
        let plain = target.link(None, Some("v+/=".into())).await?;
        assert!(plain.ends_with("?versionId=v%2B%2F%3D") && !plain.contains("X-Amz-"));
        assert!(target.link(Some(604801), None).await.is_err());
        assert!(url.contains("X-Amz-Signature=") && url.contains("X-Amz-Expires=300"));
        fs::remove_file(&path)?;
        Transfer::new(remote.clone(), object.clone(), local.clone())
            .run(&Progress::default())
            .await?;
        assert_eq!(fs::read(&path)?, data);
        let mut replace = upload.clone();
        replace.replace = Some(object.clone());
        let Location::S3(r, b, p) = &remote else {
            unreachable!()
        };
        r.client
            .put_object()
            .bucket(b)
            .key(format!("{p}{name}"))
            .body(ByteStream::from_static(b"later"))
            .send()
            .await?;
        let result = replace.run(&Progress::default()).await.unwrap_err();
        let conflict = result.downcast::<Conflict>()?;
        assert_eq!(conflict.0.size, 5);
        replace.replace = Some(conflict.0);
        replace.item = local.list().await?.remove(0);
        replace.run(&Progress::default()).await?;
        let current = remote.list().await?.remove(0);
        assert_eq!(current.size, size as u64);
        remote.remove(&current).await?;
    }
    base.remove(&folder).await?;
    root.remove(&bucket_item).await?;
    Ok(())
}

#[tokio::test]
#[ignore = "requires the local S3 test server (see README)"]
async fn server_copy_multipart_and_cross_profile_move() -> Result<()> {
    let root = crate::storage::test_root().await?;
    let bucket = format!("ow-copy-{}", uuid::Uuid::new_v4());
    root.create(&bucket).await?;
    let base = root.child(&bucket)?;
    let Location::S3(remote, ..) = &base else {
        unreachable!()
    };
    let client = &remote.client;
    let key = "archive + 雪%.bin";
    let data = vec![0x44; 9_000_000];
    client
        .put_object()
        .bucket(&bucket)
        .key(key)
        .tagging("spec=copy")
        .cache_control("no-cache")
        .content_disposition("attachment")
        .content_type("application/octet-stream")
        .metadata("copy", "sample")
        .body(ByteStream::from(data.clone()))
        .send()
        .await?;
    let item = base.list().await?.remove(0);
    let mut copy = Transfer::new(base.clone(), item, base.clone());
    let mut alias = copy.clone();
    let mut profile = remote.profile.clone();
    profile.endpoint = profile.endpoint.replace("127.0.0.1", "localhost");
    alias.to = Location::S3(
        Arc::new(crate::storage::s3::Remote {
            profile,
            client: client.clone(),
        }),
        bucket.clone(),
        String::new(),
    );
    alias.move_source = true;
    alias.replace = Some(alias.item.clone());
    assert!(
        alias
            .run(&Progress::default())
            .await
            .unwrap_err()
            .to_string()
            .contains("same object")
    );

    copy.name = "server.bin".into();
    copy.run(&Progress::default()).await?;
    assert!(
        copy.run(&Progress::default())
            .await
            .unwrap_err()
            .is::<Conflict>()
    );
    copy.name = "large.bin".into();
    copy.multipart(&Progress::default(), Some((&bucket, key.into())))
        .await?;
    for name in ["server.bin", "large.bin"] {
        let tags = client
            .get_object_tagging()
            .bucket(&bucket)
            .key(name)
            .send()
            .await?;
        assert_eq!(tags.tag_set()[0].value(), "copy");
    }
    let other = crate::storage::test_root().await?.child(&bucket)?;
    copy.to = other;
    copy.name = "cross.bin".into();
    copy.move_source = true;
    copy.run(&Progress::default()).await?;
    let items = base.list().await?;
    assert_eq!(items.len(), 3);
    for item in items {
        assert_ne!(item.name, key);
        let obj = client
            .get_object()
            .bucket(&bucket)
            .key(&item.name)
            .send()
            .await?;
        assert_eq!(obj.metadata().unwrap()["copy"], "sample");
        assert_eq!(obj.cache_control(), Some("no-cache"));
        assert_eq!(obj.content_disposition(), Some("attachment"));
        let tags = client
            .get_object_tagging()
            .bucket(&bucket)
            .key(&item.name)
            .send()
            .await?;
        assert_eq!(tags.tag_set().len(), 1, "tags on {}", item.name);
        assert_eq!(obj.body.collect().await?.into_bytes().as_ref(), data);
        base.remove(&item).await?;
    }
    client.delete_bucket().bucket(bucket).send().await?;
    Ok(())
}
