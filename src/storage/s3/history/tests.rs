use super::*;
use crate::storage::Location;
use aws_sdk_s3::primitives::ByteStream;

#[test]
fn version_copy_encodes_reserved_characters() {
    assert_eq!(
        copy_source("b", "one/雪 +?#%.txt", Some("v+/=")),
        "b/one/%E9%9B%AA%20%2B%3F%23%25.txt?versionId=v%2B%2F%3D"
    );
}

#[tokio::test]
#[ignore = "requires the local S3 test server (see README)"]
async fn restore_deleted_version_and_abort_upload() -> Result<()> {
    let root = crate::storage::test_root().await?;
    let bucket = format!("ow-history-{}", uuid::Uuid::new_v4());
    root.create(&bucket).await?;
    let Location::S3(remote, ..) = root else {
        unreachable!()
    };
    let client = &remote.client;
    let key = "folder/café 1.txt";
    let target = Target {
        remote: remote.clone(),
        bucket: bucket.clone(),
        key: key.into(),
    };
    assert!(target.versioning().await?.is_none());
    target
        .set_versioning(None, BucketVersioningStatus::Enabled)
        .await?;
    assert!(
        target
            .set_versioning(None, BucketVersioningStatus::Suspended)
            .await
            .is_err()
    );
    for data in ["first", "second"] {
        client
            .put_object()
            .bucket(&bucket)
            .key(key)
            .body(ByteStream::from_static(data.as_bytes()))
            .send()
            .await?;
    }
    client
        .delete_object()
        .bucket(&bucket)
        .key(key)
        .send()
        .await?;
    let page = target.versions(None).await?;
    assert_eq!(page.records.len(), 3);
    assert!(page.records[0].kind == RecordKind::DeleteMarker && page.records[0].latest);
    let old = page
        .records
        .iter()
        .find(|r| r.kind == RecordKind::Version(5))
        .unwrap();
    let dir = tempfile::tempdir()?;
    let dest = dir.path().join("previous.txt");
    assert!(crate::transfer::download_version(&target, &page.records[0], &dest).is_err());
    let download = crate::transfer::download_version(&target, old, &dest)?;
    download.run(&Default::default()).await?;
    assert_eq!(std::fs::read(&dest)?, b"first");
    assert_eq!(target.versions(None).await?.records.len(), 3);
    target.restore_version(old).await?;
    let body = client
        .get_object()
        .bucket(&bucket)
        .key(key)
        .send()
        .await?
        .body
        .collect()
        .await?
        .into_bytes();
    assert_eq!(body.as_ref(), b"first");
    for r in target.versions(None).await?.records {
        target.remove_record(&r).await?;
    }
    assert!(target.versions(None).await?.records.is_empty());
    client
        .create_multipart_upload()
        .bucket(&bucket)
        .key(key)
        .send()
        .await?;
    let uploads = target.uploads(None).await?;
    assert_eq!(uploads.records.len(), 1);
    target.remove_record(&uploads.records[0]).await?;
    assert!(target.uploads(None).await?.records.is_empty());
    target
        .set_versioning(
            Some(BucketVersioningStatus::Enabled),
            BucketVersioningStatus::Suspended,
        )
        .await?;
    assert!(target.restore_version(old).await.is_err());
    client.delete_bucket().bucket(bucket).send().await?;
    Ok(())
}
