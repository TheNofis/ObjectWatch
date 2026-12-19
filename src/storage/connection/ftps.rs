use anyhow::{Result, ensure};
use std::sync::Arc;
use suppaftp::{
    Status,
    tokio::{AsyncRustlsConnector, AsyncRustlsFtpStream},
    tokio_rustls::{
        TlsConnector,
        rustls::{self, ClientConfig, RootCertStore},
    },
};

fn tls_connector() -> Result<AsyncRustlsConnector> {
    let mut roots = RootCertStore::empty();
    roots.add_parsable_certificates(rustls_native_certs::load_native_certs().certs);
    ensure!(!roots.is_empty(), "No trusted TLS certificates found");
    let config = ClientConfig::builder_with_provider(Arc::new(
        rustls::crypto::aws_lc_rs::default_provider(),
    ))
    .with_safe_default_protocol_versions()?
    .with_root_certificates(roots)
    .with_no_client_auth();
    Ok(TlsConnector::from(Arc::new(config)).into())
}

pub(super) async fn explicit(host: &str, port: u16) -> Result<AsyncRustlsFtpStream> {
    Ok(AsyncRustlsFtpStream::connect((host, port))
        .await?
        .into_secure(tls_connector()?, host)
        .await?)
}

pub(super) async fn implicit(host: &str, port: u16) -> Result<AsyncRustlsFtpStream> {
    #[allow(deprecated)]
    let mut client =
        AsyncRustlsFtpStream::connect_secure_implicit((host, port), tls_connector()?, host).await?;
    client
        .custom_command("PBSZ 0", &[Status::CommandOk])
        .await?;
    client
        .custom_command("PROT P", &[Status::CommandOk])
        .await?;
    Ok(client)
}
