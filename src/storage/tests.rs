use super::*;
use crate::{
    model::{Entry, Keys},
    storage::s3::checked_etag,
};

pub fn minio_fixture() -> bool {
    std::env::var("OBJECTWATCH_TEST_MINIO").as_deref() == Ok("1")
}

pub async fn test_root() -> Result<Location> {
    // Integration tests create and delete buckets. Only allow the local fixtures.
    let port = if minio_fixture() { 19857 } else { 19856 };
    let profile = Profile {
        name: "Test".into(),
        endpoint: format!("http://127.0.0.1:{port}"),
        region: "us-east-1".into(),
        path_style: true,
        ..Profile::default()
    };
    let keys = Keys {
        access: "objectwatch".into(),
        secret: "objectwatch-test-secret".into(),
        token: String::new(),
    };
    Connection::connect(profile, Some(keys))
        .await?
        .location(None)
}

#[test]
fn a_condition_must_match_one_object_revision() {
    assert!(checked_etag(None).is_err());
    for value in ["", "*", " * ", "\"\"", "W/\"weak\"", "\"x\", \"y\"", "a\nb"] {
        assert!(checked_etag(Some(value)).is_err());
    }
    for value in ["\"abcdef-3\"", "abcdef"] {
        assert_eq!(checked_etag(Some(value)).unwrap(), value);
    }
}

#[tokio::test]
#[ignore = "requires the local S3 test server (see README)"]
async fn search_is_scoped_and_resolves_nested_results() -> Result<()> {
    let root = test_root().await?;
    let bucket = format!("ow-find-{}", uuid::Uuid::new_v4());
    root.create(&bucket).await?;
    let base = root.child(&bucket)?;
    let Location::S3(remote, ..) = &base else {
        unreachable!()
    };
    for key in [
        "data/inner/FILE.txt",
        "data/FILE/",
        "data/other",
        "elsewhere/file",
    ] {
        remote
            .client
            .put_object()
            .bucket(&bucket)
            .key(key)
            .send()
            .await?;
    }
    let data = base.child("data")?;
    let results = data.search("file", None).await?;
    assert_eq!(results.scanned, 3);
    assert!(results.next.is_none());
    assert_eq!(results.rows.len(), 1);
    let (parent, entry) = data.locate(results.rows.into_iter().next().unwrap())?;
    assert!(parent.same_folder(&data.child("inner")?));
    assert_eq!(entry, parent.list().await?.remove(0));
    assert!(data.locate(Entry::folder("../wrong")).is_err());
    for (dir, item) in removals(base.clone(), base.list().await?).await? {
        dir.remove(&item).await?;
    }
    remote.client.delete_bucket().bucket(&bucket).send().await?;
    Ok(())
}
