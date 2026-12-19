mod transfers;
use super::*;
use crate::{
    model::{Keys, Profile, ServerSettings},
    storage::{Connection, Location, UnknownHost},
    transfer::{Cancelled, Progress, Transfer, plan},
};

use std::{fs, path::PathBuf, sync::atomic::Ordering::Relaxed};

fn fixture() -> Result<PathBuf> {
    Ok(std::env::var_os("OBJECTWATCH_FILE_FIXTURE")
        .context("Start tests/file_servers.py and run the printed command")?
        .into())
}

fn profile(protocol: Protocol) -> Result<Profile> {
    let dir = fixture()?;
    let name = match protocol {
        Protocol::Ftp => "ftp",
        Protocol::Ftps => "ftps",
        Protocol::ImplicitFtps => "implicit",
        Protocol::Sftp => "sftp",
    };
    Ok(Profile {
        name: name.into(),
        endpoint: "127.0.0.1".into(),
        server: Some(ServerSettings {
            protocol,
            port: fs::read_to_string(dir.join(format!("{name}.port")))?.parse()?,
            username: "tester".into(),
            folder: String::new(),
            key_file: String::new(),
            fingerprint: if protocol == Protocol::Sftp {
                fs::read_to_string(dir.join("fingerprint"))?
            } else {
                String::new()
            },
        }),
        ..Default::default()
    })
}

async fn connect(p: Profile) -> Result<Location> {
    let keys = Keys::password("fixture-only".into());
    Connection::connect(p, Some(keys)).await?.location(None)
}

async fn folder(protocol: Protocol) -> Result<Location> {
    let root = connect(profile(protocol)?).await?;
    let name = uuid::Uuid::new_v4().to_string();
    root.create(&name).await?;
    let dir = root.child(&name)?;
    assert!(dir.parent().unwrap().same_folder(&root));
    Ok(dir)
}

#[tokio::test]
#[ignore = "requires tests/file_servers.py"]
async fn ssh_trust_and_encrypted_private_key() -> Result<()> {
    let mut p = profile(Protocol::Sftp)?;
    let server = p.server.as_mut().unwrap();
    let fingerprint = std::mem::take(&mut server.fingerprint);
    let error = connect(p.clone())
        .await
        .err()
        .context("Untrusted server accepted")?;
    assert_eq!(error.downcast::<UnknownHost>()?.fingerprint, fingerprint);
    p.server.as_mut().unwrap().fingerprint = "SHA256:wrong".into();
    let error = connect(p.clone())
        .await
        .err()
        .context("Changed host accepted")?;
    assert!(error.to_string().contains("host key changed"), "{error:#}");
    let server = p.server.as_mut().unwrap();
    server.fingerprint = fingerprint;
    server.key_file = fixture()?.join("id_ed25519").display().to_string();
    connect(p).await?.list().await?;
    Ok(())
}

#[tokio::test]
#[ignore = "requires tests/file_servers.py"]
async fn file_server_round_trips() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let local = Location::Local(tmp.path().into());
    let name = "a b; 雪.txt";
    let content = "sample data\n".repeat(34_000);
    fs::write(tmp.path().join(name), &content)?;
    let file = local.list().await?.remove(0);
    for protocol in [
        Protocol::Ftp,
        Protocol::Ftps,
        Protocol::ImplicitFtps,
        Protocol::Sftp,
    ] {
        eprintln!("Testing {protocol:?}");
        let dir = folder(protocol).await?;
        let mut job = Transfer::new(local.clone(), file.clone(), dir.clone());
        job.run(&Progress::default()).await?;
        let item = dir.list().await?.remove(0);
        assert_eq!(item.name, name);
        assert_eq!(item.size, file.size);
        assert!(job.matches(&item).await?);
        assert!(
            plan(local.clone(), dir.clone(), None, false, true)
                .await?
                .is_empty()
        );
        assert_eq!(
            dir.preview(&item).await?.len(),
            crate::storage::PREVIEW_LIMIT as usize
        );
        assert!(
            job.run(&Progress::default())
                .await
                .unwrap_err()
                .is::<Conflict>()
        );
        job.replace = Some(item);
        job.run(&Progress::default()).await?;
        let item = dir.list().await?.remove(0);
        dir.rename(&item, "renamed").await?;
        let item = dir.list().await?.remove(0);
        let mut download = Transfer::new(dir.clone(), item, local.clone());
        download.move_source = true;
        download.run(&Progress::default()).await?;
        assert_eq!(fs::read_to_string(tmp.path().join("renamed"))?, content);
        fs::remove_file(tmp.path().join("renamed"))?;
        assert!(dir.list().await?.is_empty());
        assert!(dir.remove_empty().await?);
    }
    Ok(())
}

#[tokio::test]
#[ignore = "requires tests/file_servers.py"]
async fn ftps_rejects_an_unrelated_certificate_name() -> Result<()> {
    for protocol in [Protocol::Ftps, Protocol::ImplicitFtps] {
        let mut p = profile(protocol)?;
        // The fixture certificate only covers the numeric loopback address.
        p.endpoint = "localhost".into();
        let err = connect(p)
            .await
            .err()
            .context("FTPS accepted the wrong hostname")?;
        assert!(format!("{err:#}").contains("certificate"), "{err:#}");
    }
    Ok(())
}
