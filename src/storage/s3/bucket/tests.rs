use super::*;
use crate::storage::Location;
use crate::storage::s3::parse_cors;

#[test]
fn rejects_invalid_cors_without_dropping_unknown_fields() {
    for invalid in [
        "[]",
        r#"[{"AllowedOrigins":["*"],"AllowedMethods":["TRACE"]}]"#,
        r#"[{"AllowedOrigins":["https://**.example.org"],"AllowedMethods":["GET"]}]"#,
        r#"[{"AllowedOrigins":["*"],"AllowedMethods":["GET"],"Extra":42}]"#,
    ] {
        assert!(parse_cors(invalid).is_err());
    }
}

#[test]
fn rejects_incomplete_policies() {
    for invalid in [
        "",
        "[]",
        "{}",
        r#"{"Statement":[]}"#,
        r#"{"Statement":[false]}"#,
    ] {
        assert!(parse_policy(invalid).is_err());
    }
}

#[tokio::test]
#[ignore = "requires the local S3 test server (see README)"]
async fn bucket_controls_are_scoped_and_guard_against_stale_edits() -> Result<()> {
    let root = crate::storage::test_root().await?;
    let bucket = format!("ow-controls-{}", uuid::Uuid::new_v4());
    root.create(&bucket).await?;
    let Location::S3(remote, ..) = root else {
        unreachable!()
    };
    let t = Target {
        remote,
        bucket,
        key: String::new(),
    };
    assert!(t.usage().await?.is_empty());
    let keys = ["audio/voice/clip.wav", "audio-old/clip.wav"];
    for key in keys {
        t.remote
            .client
            .put_object()
            .bucket(&t.bucket)
            .key(key)
            .body(aws_sdk_s3::primitives::ByteStream::from_static(b"sound"))
            .send()
            .await?;
    }
    let folder = Target {
        key: "audio/".into(),
        ..t.clone()
    };
    assert_eq!(folder.usage().await?["STANDARD"], (1, 5));
    assert_eq!(t.usage().await?["STANDARD"], (2, 10));
    for key in keys {
        t.remote
            .client
            .delete_object()
            .bucket(&t.bucket)
            .key(key)
            .send()
            .await?;
    }
    assert!(t.cors().await?.is_none());
    let cors = r#"[{"AllowedOrigins":["https://example.org"],"AllowedMethods":["GET","HEAD"],"ExposeHeaders":["ETag"],"MaxAgeSeconds":120}]"#;
    if crate::storage::minio_fixture() {
        for error in [
            t.set_cors(&None, Some(cors.into())).await.unwrap_err(),
            t.public_block().await.unwrap_err(),
            t.set_encryption(&None, ServerSideEncryption::Aes256, None, false)
                .await
                .unwrap_err(),
        ] {
            let reason = crate::storage::error_message(&error);
            assert!(reason.contains("NotImplemented"), "{reason}");
            assert!(!reason.contains("request_id"), "{reason}");
        }
    } else {
        t.set_cors(&None, Some(cors.into())).await?;
        let current = t.cors().await?;
        assert_eq!(parse_cors(current.as_deref().unwrap())?, parse_cors(cors)?);
        assert!(t.set_cors(&None, None).await.is_err());
        t.set_cors(&current, None).await?;
        assert!(t.cors().await?.is_none());
        let access = t.public_block().await?;
        t.set_public_block(access, [true; 4]).await?;
        assert_eq!(t.public_block().await?, [true; 4]);
        assert!(t.set_public_block([false; 4], [true; 4]).await.is_err());
        let initial = t.encryption().await?;
        t.set_encryption(&initial, ServerSideEncryption::Aes256, None, false)
            .await?;
        assert_eq!(
            t.encryption()
                .await?
                .unwrap()
                .apply_server_side_encryption_by_default
                .unwrap()
                .sse_algorithm,
            ServerSideEncryption::Aes256
        );
    }
    let policy = serde_json::json!({"Version":"2012-10-17","Statement":[{"Effect":"Deny","Principal":"*","Action":"s3:GetObject","Resource":format!("arn:aws:s3:::{}/*",t.bucket),"Condition":{"Bool":{"aws:SecureTransport":"false"}}}]});
    t.set_policy(&None, Some(policy.to_string())).await?;
    let current = t.policy().await?;
    assert!(current.is_some());
    assert!(t.set_policy(&None, None).await.is_err());
    t.set_policy(&current, None).await?;
    assert!(t.policy().await?.is_none());
    t.remote
        .client
        .delete_bucket()
        .bucket(&t.bucket)
        .send()
        .await?;
    Ok(())
}
