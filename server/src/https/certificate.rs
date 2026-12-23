//! Gets the certificate and renews it in time.

use std::{sync::Arc, time::Duration};

use futures_util::StreamExt;
use rustls::{
    ClientConfig,
    server::{ClientHello, ResolvesServerCert},
    sign::CertifiedKey,
};
use rustls_acme::{AcmeConfig, EventError, EventOk, ResolvesServerCertAcme, is_tls_alpn_challenge};
use tokio::{
    sync::watch,
    time::{sleep, timeout},
};

use super::cache::Cache;
use crate::{private_files::PrivateFiles, wanted::until};

/// The router opens the port at about the same moment that a certificate is first wanted.
const TIME_TO_OPEN_PORT: Duration = Duration::from_secs(5);
/// Let's Encrypt allows five failures an hour, and one more every twelve minutes.
const FIRST_RETRY_AFTER: Duration = Duration::from_secs(30);
const LONGEST_RETRY_AFTER: Duration = Duration::from_secs(60 * 60);
/// Requests to the authority have no time limit of their own.
const LONGEST_ORDER: Duration = Duration::from_secs(5 * 60);
const DAY: Duration = Duration::from_secs(24 * 60 * 60);

/// Where a certificate comes from and what it is for.
#[derive(Clone)]
pub struct Request {
    pub domain: String,
    pub authority: String,
    pub client: Arc<ClientConfig>,
}

/// Keeps `certificate` up to date while `wanted`. Never returns.
pub async fn keep(
    request: Request,
    files: PrivateFiles,
    certificate: Arc<Certificate>,
    wanted: impl Fn() -> bool,
) {
    let mut failures = 0;
    loop {
        if !wanted() {
            until(&wanted, true).await;
            sleep(TIME_TO_OPEN_PORT).await;
        }
        let problem = tokio::select! {
            problem = get_and_renew(&request, &files, &certificate, &mut failures) => problem,
            () = until(&wanted, false) => continue,
        };
        let pause = retry_after(failures);
        failures += 1;
        eprintln!("cannot get a certificate: {problem}, trying again in {pause:?}");
        sleep(pause).await;
    }
}

/// Gets a certificate and renews it until something goes wrong, and returns what did.
async fn get_and_renew(
    request: &Request,
    files: &PrivateFiles,
    certificate: &Certificate,
    failures: &mut u32,
) -> String {
    loop {
        let domains = [&request.domain];
        let mut events = AcmeConfig::new_with_client_config(domains, Arc::clone(&request.client))
            .directory(&request.authority)
            .cache(Cache(files.clone()))
            .state();
        let latest = events.resolver();
        certificate.proof.send_replace(Some(Arc::clone(&latest)));

        let mut is_in_use = false;
        while let Ok(Some(event)) = timeout(patience(is_in_use), events.next()).await {
            match event {
                Ok(event @ (EventOk::DeployedCachedCert | EventOk::DeployedNewCert)) => {
                    is_in_use = true;
                    certificate.in_use.send_replace(Some(Arc::clone(&latest)));
                    if matches!(event, EventOk::DeployedNewCert) {
                        *failures = 0;
                    }
                }
                Ok(EventOk::CertCacheStore | EventOk::AccountCacheStore) => {}
                Err(problem @ (EventError::Order(_) | EventError::NewCertParse(_))) => {
                    return problem.to_string();
                }
                Err(problem) => eprintln!("cannot keep the certificate: {problem}"),
            }
        }
        if !is_in_use {
            return "the authority does not answer".into();
        }
        // Starting afresh every day gets a renewal going again if it is stuck.
    }
}

/// How long the next event may take. With a certificate, it is usually months away.
fn patience(has_certificate: bool) -> Duration {
    match has_certificate {
        true => DAY,
        false => LONGEST_ORDER,
    }
}

/// How long to wait after a number of failures in a row.
fn retry_after(failures: u32) -> Duration {
    FIRST_RETRY_AFTER
        .saturating_mul(2_u32.saturating_pow(failures))
        .min(LONGEST_RETRY_AFTER)
}

/// The certificate in use, if there is one yet.
#[derive(Debug, Default)]
pub struct Certificate {
    in_use: watch::Sender<Option<Arc<ResolvesServerCertAcme>>>,
    /// Proves to the authority that the domain leads here.
    proof: watch::Sender<Option<Arc<ResolvesServerCertAcme>>>,
}

impl Certificate {
    pub fn is_ready(&self) -> bool {
        self.in_use.borrow().is_some()
    }
}

impl ResolvesServerCert for Certificate {
    fn resolve(&self, hello: ClientHello) -> Option<Arc<CertifiedKey>> {
        let answer = match is_tls_alpn_challenge(&hello) {
            true => &self.proof,
            false => &self.in_use,
        };
        answer.borrow().as_ref()?.resolve(hello)
    }
}

#[cfg(test)]
mod tests {
    use std::{
        slice::from_ref,
        sync::atomic::{AtomicUsize, Ordering::SeqCst},
    };

    use rcgen::{CertificateParams, KeyPair, date_time_ymd};
    use rustls::{RootCertStore, crypto::aws_lc_rs};
    use rustls_acme::CertCache;
    use tempfile::TempDir;
    use tokio::net::TcpListener;

    use super::*;

    const HOUR: Duration = Duration::from_secs(60 * 60);

    /// An authority that hangs up on everyone, and what it takes to ask it for a certificate.
    struct Test {
        home: TempDir,
        request: Request,
        calls: Arc<AtomicUsize>,
        certificate: Arc<Certificate>,
    }

    impl Test {
        async fn new() -> Self {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let port = listener.local_addr().unwrap().port();
            let calls = Arc::new(AtomicUsize::new(0));
            let counted = Arc::clone(&calls);
            tokio::spawn(async move {
                while listener.accept().await.is_ok() {
                    counted.fetch_add(1, SeqCst);
                }
            });
            let client = ClientConfig::builder_with_provider(aws_lc_rs::default_provider().into())
                .with_safe_default_protocol_versions()
                .unwrap()
                .with_root_certificates(RootCertStore::empty())
                .with_no_client_auth();
            Self {
                home: TempDir::new().unwrap(),
                request: Request {
                    domain: "cam.example.com".into(),
                    authority: format!("https://localhost:{port}/directory"),
                    client: client.into(),
                },
                calls,
                certificate: Arc::default(),
            }
        }

        fn files(&self) -> PrivateFiles {
            PrivateFiles::in_directory(self.home.path()).unwrap()
        }

        async fn save(&self, certificate: &str) {
            Cache(self.files())
                .store_cert(
                    from_ref(&self.request.domain),
                    &self.request.authority,
                    certificate.as_bytes(),
                )
                .await
                .unwrap();
        }

        fn keep(&self, wanted: bool) {
            let request = self.request.clone();
            let certificate = Arc::clone(&self.certificate);
            tokio::spawn(keep(request, self.files(), certificate, move || wanted));
        }
    }

    fn certificate_until(year: i32) -> String {
        let key = KeyPair::generate().unwrap();
        let mut parameters = CertificateParams::new(["cam.example.com".to_owned()]).unwrap();
        parameters.not_before = date_time_ymd(2020, 1, 1);
        parameters.not_after = date_time_ymd(year, 1, 1);
        let certificate = parameters.self_signed(&key).unwrap();
        [key.serialize_pem(), certificate.pem()].concat()
    }

    #[tokio::test(start_paused = true)]
    async fn asks_for_nothing_until_wanted() {
        let test = Test::new().await;
        test.keep(false);
        sleep(HOUR).await;
        assert_eq!(test.calls.load(SeqCst), 0);
    }

    #[tokio::test]
    async fn asks_once_and_then_waits() {
        let test = Test::new().await;
        test.keep(true);
        sleep(Duration::from_secs(3)).await;
        assert_eq!(test.calls.load(SeqCst), 1);
        assert!(!test.certificate.is_ready());
    }

    #[tokio::test]
    async fn uses_the_saved_certificate_without_asking() {
        let test = Test::new().await;
        test.save(&certificate_until(4000)).await;
        test.keep(true);
        sleep(Duration::from_millis(500)).await;
        assert!(test.certificate.is_ready());
        assert_eq!(test.calls.load(SeqCst), 0);
    }

    #[tokio::test]
    async fn keeps_using_an_old_certificate_while_it_cannot_be_renewed() {
        let test = Test::new().await;
        test.save(&certificate_until(2021)).await;
        test.keep(true);
        sleep(Duration::from_millis(500)).await;
        assert!(test.certificate.is_ready());
        assert_eq!(test.calls.load(SeqCst), 1);
    }

    #[tokio::test]
    async fn asks_for_a_new_certificate_if_the_saved_one_is_damaged() {
        let test = Test::new().await;
        test.save("damaged").await;
        test.keep(true);
        sleep(Duration::from_millis(500)).await;
        assert_eq!(test.calls.load(SeqCst), 1);
    }

    #[test]
    fn failures_stay_within_the_limit_of_lets_encrypt() {
        let one_more_every = 12.0 * 60.0;
        let mut allowed = 5.0;
        for failures in 0..100 {
            allowed -= 1.0;
            assert!(allowed >= 0.0, "failure {failures}");
            let pause = retry_after(failures);
            assert!(pause <= HOUR);
            allowed = f64::min(5.0, allowed + pause.as_secs_f64() / one_more_every);
        }
    }
}
