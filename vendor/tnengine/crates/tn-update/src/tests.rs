use super::*;
use ed25519_dalek::{Signer, SigningKey};
use github::Latest;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::io::Cursor;

const REPO: &str = "sample/test-app";
const APP: &str = "com.test.sample";
const TAG: &str = "v2.0.0";
const BINARY: &str = "test-app";

struct Fixture {
    metadata: Value,
    sig: Vec<u8>,
    payload: Vec<u8>,
    publisher: GitHubReleases,
}

impl Source for Fixture {
    fn latest(&self, repository: &str) -> Result<Latest> {
        assert_eq!(repository, REPO);
        github::decode(self.metadata.to_string().as_bytes())
    }
    fn asset(&self, repository: &str, id: u64) -> Result<Box<dyn Read>> {
        assert_eq!(repository, REPO);
        let data = match id {
            100 => self.payload.clone(),
            101 => self.sig.clone(),
            _ => panic!("unexpected asset ID"),
        };
        Ok(Box::new(Cursor::new(data)))
    }
}

impl Fixture {
    fn new(payload: Vec<u8>) -> Self {
        let key = SigningKey::from_bytes(&[17; 32]);
        let public = hex::encode(key.verifying_key().as_bytes());
        let publisher = GitHubReleases::new(REPO, BINARY, &public).unwrap();
        let name = &publisher.asset;
        let size = payload.len() as u64;
        let hash = Sha256::digest(&payload).into();
        let message = signed_message(REPO, APP, TAG, name, size, &hash);
        let sig = key.sign(message.as_bytes()).to_bytes().to_vec();
        let metadata = json!({
            "tag_name": TAG, "draft":false,"prerelease":false,
            "assets":[
                {"id": 99,"name":"other-target","size":12,"state":"uploaded"},
                {"id":100,"name":name,"size":size,"state":"uploaded","digest": format!("sha256:{}",hex::encode(hash))},
                {"id":101,"name":format!("{name}.sig"),"size":64,"state":"uploaded"}
            ]
        });
        Self {
            metadata,
            sig,
            payload,
            publisher,
        }
    }

    fn check(&self) -> Result<Option<Release>> {
        self.publisher.check_with(self, APP, "1.9.9")
    }
}

#[test]
fn uses_app_version_and_exact_target_instead_of_engine_version() {
    let source = Fixture::new(vec![8; 90]);
    let release = source.check().unwrap().unwrap();
    assert_eq!(release.version(), "2.0.0");
    assert_eq!(release.size(), 90);
    for current in ["2.0.0", "2.0.0+build", "2.1.0"] {
        assert!(
            source
                .publisher
                .check_with(&source, APP, current)
                .unwrap()
                .is_none()
        );
    }
    assert!(
        source
            .publisher
            .check_with(&source, APP, "2.0.0-rc.3")
            .unwrap()
            .is_some()
    );
    assert!(source.publisher.validate_app(APP, "not-semver").is_err());
    assert!(source.publisher.validate_app("com.-", "1.0.0").is_err());
    assert_eq!(
        asset_name("hello", "x86_64-pc-windows-gnu").unwrap(),
        "hello-x86_64-pc-windows-gnu.exe"
    );
    for repo in [
        "",
        "owner",
        "a/..",
        "../name",
        "a/b/c",
        "https://example.org/r",
        "o/p?q",
        "a/b%0a",
    ] {
        assert!(validate_repo(repo).is_err());
    }
    assert!(GitHubReleases::new(REPO, "bin", &"00".repeat(32)).is_err());
}

#[test]
fn skips_drafts_and_previews_rejects_bad_tags_and_ambiguous_assets() {
    for flag in ["draft", "prerelease"] {
        let mut source = Fixture::new(vec![8; 90]);
        source.metadata[flag] = json!(true);
        assert!(source.check().unwrap().is_none());
    }
    let mut source = Fixture::new(vec![8; 90]);
    source.metadata["tag_name"] = json!("2.2.0-beta.1");
    assert!(source.check().unwrap().is_none());
    source.metadata["tag_name"] = json!("latest");
    assert!(matches!(source.check(), Err(UpdateError::Metadata)));
    source.metadata["tag_name"] = json!(TAG);
    let assets = source.metadata["assets"].as_array_mut().unwrap();
    assets.push(assets[1].clone());
    assert!(matches!(source.check(), Err(UpdateError::Asset)));
    source.metadata["assets"]
        .as_array_mut()
        .unwrap()
        .truncate(2);
    assert!(matches!(source.check(), Err(UpdateError::Asset)));
}

#[test]
fn binds_the_signature_to_the_application_tag_and_digest() {
    let mut source = Fixture::new(vec![8; 90]);
    assert!(matches!(
        source.publisher.check_with(&source, "other.app", "1.0.0"),
        Err(UpdateError::Signature)
    ));
    source.metadata["tag_name"] = json!("v8.4.0");
    assert!(matches!(source.check(), Err(UpdateError::Signature)));
    source.metadata["tag_name"] = json!(TAG);
    source.sig[0] ^= 1;
    assert!(matches!(source.check(), Err(UpdateError::Signature)));
    source.sig[0] ^= 1;
    source.metadata["assets"][1]["digest"] = json!(format!("sha256:{}", "00".repeat(32)));
    assert!(matches!(source.check(), Err(UpdateError::Signature)));
    source.metadata["assets"][1]["digest"] = Value::Null;
    assert!(matches!(source.check(), Err(UpdateError::Integrity)));
    source.metadata["assets"][1]["size"] = json!(MAX_SIZE + 1);
    assert!(matches!(source.check(), Err(UpdateError::Asset)));
}

#[test]
fn enforces_exact_size_and_cancellation_during_streaming() {
    let data = vec![1; 200_000];
    for size in [0, 199_999, 200_001, MAX_SIZE + 1] {
        assert!(matches!(
            install::receive(&data[..], io::sink(), size, |_| true),
            Err(UpdateError::Integrity)
        ));
    }
    let mut out = Vec::new();
    assert!(matches!(
        install::receive(&data[..], &mut out, data.len() as u64, |p| p < 50),
        Err(UpdateError::Cancelled)
    ));
    assert!(!out.is_empty() && out.len() < data.len());
    let mut progress = Vec::new();
    let (size, digest) = install::receive(&data[..], io::sink(), data.len() as u64, |p| {
        progress.push(p);
        true
    })
    .unwrap();
    assert_eq!(size, data.len() as u64);
    assert_eq!(&digest[..], &Sha256::digest(&data)[..]);
    assert_eq!(progress.first(), Some(&0));
    assert_eq!(progress.last(), Some(&100));
    assert!(progress.is_sorted());
}

#[cfg(all(
    any(target_arch = "aarch64", target_arch = "x86_64"),
    any(target_os = "linux", target_os = "windows", target_os = "macos")
))]
#[test]
fn accepts_a_native_program_only_for_its_architecture() {
    let file = std::fs::File::open(std::env::current_exe().unwrap()).unwrap();
    install::check_binary(&file, TARGET).unwrap();
    let other = if cfg!(target_arch = "aarch64") {
        TARGET.replacen("aarch64", "x86_64", 1)
    } else {
        TARGET.replacen("x86_64", "aarch64", 1)
    };
    assert!(matches!(
        install::check_binary(&file, &other),
        Err(UpdateError::Unsupported)
    ));
}

#[cfg(target_os = "linux")]
#[test]
fn requires_an_entry_point_in_executable_code() {
    use std::{fs, io::Write};
    let check = |data: &[u8], target| {
        let mut file = tempfile::tempfile().unwrap();
        file.write_all(data).unwrap();
        install::check_binary(&file, target)
    };
    let mut image = fs::read("/bin/echo").unwrap();
    check(&image, TARGET).unwrap();
    assert!(matches!(
        check(&image, "x86_64-pc-windows-msvc"),
        Err(UpdateError::Unsupported)
    ));
    assert!(matches!(
        check(&image[..64], TARGET),
        Err(UpdateError::Unsupported)
    ));
    // У библиотек и PIE одинаковый e_type. Проверяем отсутствие точки
    // входа и адрес за пределами всех сегментов.
    image[16..18].copy_from_slice(&3u16.to_le_bytes());
    for entry in [0, u64::MAX] {
        image[24..32].copy_from_slice(&entry.to_le_bytes());
        assert!(matches!(
            check(&image, TARGET),
            Err(UpdateError::Unsupported)
        ));
    }
}

#[cfg(target_os = "linux")]
#[test]
fn installs_only_on_a_copy_and_runs_the_new_executable() {
    use std::{fs, process::Command};
    const HELPER: &str = "TN_UPDATE_TEST_HELPER_PATH";
    let current = std::env::current_exe().unwrap();
    if let Some(copy) = std::env::var_os(HELPER) {
        assert_eq!(current, std::path::PathBuf::from(copy));
        assert_eq!(current.file_name().unwrap(), "isolated-update-probe");
        let before = fs::read(&current).unwrap();
        let mut source = Fixture::new(fs::read("/bin/echo").unwrap());
        let release = source.check().unwrap().unwrap();
        let apply = |source: &Fixture| release.installer().run_with(source, |_| true);
        let locked = fs::File::open(&current).unwrap();
        locked.try_lock().unwrap();
        assert!(matches!(apply(&source), Err(UpdateError::Busy)));
        drop(locked);
        assert!(matches!(
            release.installer().run_with(&source, |_| false),
            Err(UpdateError::Cancelled)
        ));
        let files = || fs::read_dir(current.parent().unwrap()).unwrap().count();
        let interrupted = release.installer();
        let failure = std::panic::catch_unwind(|| {
            interrupted.run_with(&source, |percent| {
                assert_ne!(percent, 99, "test progress callback");
                true
            })
        });
        assert!(failure.is_err());
        assert!(!interrupted.cancel());
        assert_eq!(files(), 1);
        for shutdown in [true, false] {
            let installer = release.installer();
            let (ready, paused) = std::sync::mpsc::channel();
            let (resume, next) = std::sync::mpsc::channel();
            let worker = &installer;
            let fixture = &source;
            let running = std::thread::scope(|worker_scope| {
                let handle = worker_scope.spawn(move || {
                    worker.run_with(fixture, |percent| {
                        if percent == 99 {
                            ready.send(()).unwrap();
                            next.recv_timeout(std::time::Duration::from_secs(5))
                                .unwrap();
                        }
                        true
                    })
                });
                paused
                    .recv_timeout(std::time::Duration::from_secs(5))
                    .unwrap();
                assert_eq!(files(), 2);
                assert!(matches!(
                    installer.run_with(&source, |_| true),
                    Err(UpdateError::Busy)
                ));
                if shutdown {
                    installer.shutdown();
                } else {
                    assert!(installer.cancel());
                }
                assert_eq!(files(), 1);
                assert!(!installer.cancel());
                resume.send(()).unwrap();
                handle.join().unwrap()
            });
            assert!(matches!(running, Err(UpdateError::Cancelled)));
        }
        assert_eq!(fs::read(&current).unwrap(), before);
        source.payload[100] ^= 1;
        assert!(matches!(apply(&source), Err(UpdateError::Integrity)));
        assert_eq!(fs::read(&current).unwrap(), before);
        let wrong = Fixture::new(vec![9; 256]);
        assert!(matches!(
            wrong
                .check()
                .unwrap()
                .unwrap()
                .installer()
                .run_with(&wrong, |_| true),
            Err(UpdateError::Unsupported)
        ));
        assert_eq!(fs::read(&current).unwrap(), before);
        source.payload[100] ^= 1;
        apply(&source).unwrap();
        assert_eq!(fs::read(current).unwrap(), source.payload);
        return;
    }
    let temp = tempfile::tempdir().unwrap();
    let copy = temp.path().join("isolated-update-probe");
    fs::copy(current, &copy).unwrap();
    let child = Command::new(&copy)
        .env(HELPER, &copy)
        .args([
            "--exact",
            "tests::installs_only_on_a_copy_and_runs_the_new_executable",
            "--nocapture",
        ])
        .output()
        .unwrap();
    assert!(
        child.status.success(),
        "{}",
        String::from_utf8_lossy(&child.stderr)
    );
    let now = Command::new(&copy).arg("updated").output().unwrap();
    assert_eq!(now.stdout, b"updated\n");
    assert_eq!(fs::read_dir(temp.path()).unwrap().count(), 1);
}

#[cfg(all(feature = "signing", target_os = "linux"))]
#[test]
fn publisher_and_client_interoperate_without_network() {
    use std::fs;
    let temp = tempfile::tempdir().unwrap();
    let secret = temp.path().join("issuer.key");
    let public = signing::generate(&secret).unwrap();
    assert!(signing::generate(&secret).is_err());
    assert_eq!(signing::public_key(&secret).unwrap(), public);
    let package = signing::Package {
        repository: REPO,
        app_id: APP,
        tag: TAG,
        binary: BINARY,
        target: TARGET,
    };
    let input = std::path::Path::new("/bin/echo");
    let (file, sig) = package.sign(&secret, input, temp.path()).unwrap();
    let mut source = Fixture::new(fs::read(file).unwrap());
    source.sig = fs::read(sig).unwrap();
    source.publisher = GitHubReleases::new(REPO, BINARY, &public).unwrap();
    assert_eq!(source.check().unwrap().unwrap().version(), "2.0.0");
    assert!(package.sign(&secret, input, temp.path()).is_err());
}
