//! Serves over HTTPS, with a certificate that it gets and renews by itself.

mod allowance;
mod cache;
mod certificate;
mod connections;

use std::{io, path::PathBuf, sync::Arc};

use axum::Router;
use rustls::{
    ClientConfig, RootCertStore, ServerConfig,
    crypto::{CryptoProvider, aws_lc_rs},
};
use rustls_acme::acme::ACME_TLS_ALPN_NAME;
use tokio::net::TcpListener;

pub use self::certificate::Certificate;
use self::certificate::Request;
use crate::private_files::PrivateFiles;

/// The directory of the authority whose certificates every phone trusts.
pub const LETS_ENCRYPT: &str = rustls_acme::acme::LETS_ENCRYPT_PRODUCTION_DIRECTORY;

/// What to get a certificate for, and how.
pub struct Settings {
    pub domain: String,
    /// The link to the certificate authority's ACME directory.
    pub authority: String,
    /// Who vouches for the authority itself.
    pub trusted_roots: RootCertStore,
    /// Where to keep the certificate and its key. Only this program's user can open it.
    pub directory: PathBuf,
    /// Tells whether there is a certificate yet.
    pub certificate: Arc<Certificate>,
}

impl Settings {
    /// The usual settings, with a certificate from Let's Encrypt.
    pub fn new(domain: String, directory: PathBuf) -> Self {
        Self {
            domain,
            authority: LETS_ENCRYPT.into(),
            trusted_roots: webpki_roots::TLS_SERVER_ROOTS.iter().cloned().collect(),
            directory,
            certificate: Arc::default(),
        }
    }
}

/// Serves `app` on `listener`, which the internet must reach at port 443 while `wanted`. No
/// certificate is asked for otherwise, because authorities limit failed attempts. Returns only
/// if it cannot start.
pub async fn serve(
    listener: TcpListener,
    app: Router,
    settings: Settings,
    wanted: impl Fn() -> bool,
) -> io::Result<()> {
    let files = PrivateFiles::in_directory(&settings.directory)?;
    let provider = Arc::new(aws_lc_rs::default_provider());
    let server = server_tls(&provider, &settings.certificate).map_err(io::Error::other)?;
    let client = client_tls(&provider, settings.trusted_roots).map_err(io::Error::other)?;
    let request = Request {
        domain: settings.domain,
        authority: settings.authority,
        client: Arc::new(client),
    };
    tokio::join!(
        connections::serve(listener, Arc::new(server), app),
        certificate::keep(request, files, settings.certificate, wanted),
    );
    Ok(())
}

/// The default versions are TLS 1.3 and, for older phones, TLS 1.2.
fn server_tls(
    provider: &Arc<CryptoProvider>,
    certificate: &Arc<Certificate>,
) -> Result<ServerConfig, rustls::Error> {
    let mut tls = ServerConfig::builder_with_provider(Arc::clone(provider))
        .with_safe_default_protocol_versions()?
        .with_no_client_auth()
        .with_cert_resolver(Arc::clone(certificate) as _);
    tls.alpn_protocols = protocols();
    Ok(tls)
}

fn client_tls(
    provider: &Arc<CryptoProvider>,
    trusted_roots: RootCertStore,
) -> Result<ClientConfig, rustls::Error> {
    let tls = ClientConfig::builder_with_provider(Arc::clone(provider))
        .with_safe_default_protocol_versions()?
        .with_root_certificates(trusted_roots)
        .with_no_client_auth();
    Ok(tls)
}

const HTTP_2: &[u8] = b"h2";
const HTTP_1: &[u8] = b"http/1.1";

/// What to speak once a connection is secure, best first. The last is only for the authority
/// that gives out certificates.
fn protocols() -> Vec<Vec<u8>> {
    [HTTP_2, HTTP_1, ACME_TLS_ALPN_NAME]
        .map(<[u8]>::to_vec)
        .into()
}
