//! Keeps the certificate and the account that asks for it between runs, because the authority
//! limits how often it gives out new ones.

use std::io;

use async_trait::async_trait;
use rustls::{crypto::aws_lc_rs::sign::any_ecdsa_type, pki_types::PrivatePkcs8KeyDer};
use rustls_acme::{AccountCache, CertCache};

use crate::private_files::PrivateFiles;

pub struct Cache(pub PrivateFiles);

#[async_trait]
impl CertCache for Cache {
    type EC = io::Error;

    async fn load_cert(&self, domains: &[String], authority: &str) -> io::Result<Option<Vec<u8>>> {
        self.0.read(&certificate_name(domains, authority))
    }

    async fn store_cert(
        &self,
        domains: &[String],
        authority: &str,
        certificate: &[u8],
    ) -> io::Result<()> {
        let name = certificate_name(domains, authority);
        self.0.write(&name, certificate)
    }
}

#[async_trait]
impl AccountCache for Cache {
    type EA = io::Error;

    async fn load_account(
        &self,
        _contact: &[String],
        authority: &str,
    ) -> io::Result<Option<Vec<u8>>> {
        let name = account_name(authority);
        let account = self.0.read(&name)?.filter(|account| is_key(account));
        if let Some(account) = &account {
            // If this fails, so would saving a certificate, and then every restart of the service
            // would order another one.
            self.0.write(&name, account)?;
        }
        Ok(account)
    }

    async fn store_account(
        &self,
        _contact: &[String],
        authority: &str,
        account: &[u8],
    ) -> io::Result<()> {
        self.0.write(&account_name(authority), account)
    }
}

fn is_key(account: &[u8]) -> bool {
    any_ecdsa_type(&PrivatePkcs8KeyDer::from(account).into()).is_ok()
}

fn certificate_name(domains: &[String], authority: &str) -> String {
    file_name(&format!("certificate_{}_{authority}", domains.join("_")))
}

fn account_name(authority: &str) -> String {
    file_name(&format!("account_{authority}"))
}

/// Replaces what may not be in a file name, such as the slashes in a link.
fn file_name(text: &str) -> String {
    text.replace(
        |c: char| !c.is_ascii_alphanumeric() && !".-_".contains(c),
        "_",
    )
}
