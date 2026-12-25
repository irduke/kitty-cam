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
use crate::{
    allowance::Allowance, private_files::PrivateFiles, problem_log::ProblemLog, wanted::until,
};

/// The router opens the port at about the same moment that a certificate is first wanted.
const TIME_TO_OPEN_PORT: Duration = Duration::from_secs(5);
const FIRST_RETRY_AFTER: Duration = Duration::from_secs(30);
const LONGEST_RETRY_AFTER: Duration = Duration::from_secs(60 * 60);
/// Requests to the authority have no time limit of their own.
const LONGEST_ORDER: Duration = Duration::from_secs(5 * 60);
const DAY: Duration = Duration::from_secs(24 * 60 * 60);
/// Let's Encrypt allows five failures, and one more every twelve minutes.
const ATTEMPTS_AT_ONCE: u32 = 5;
const ONE_MORE_ATTEMPT_AFTER: Duration = Duration::from_secs(12 * 60);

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
    let mut allowance = Allowance::new(ATTEMPTS_AT_ONCE, ONE_MORE_ATTEMPT_AFTER);
    let mut failures = 0;
    let mut log = ProblemLog::default();
    loop {
        if !wanted() {
            until(&wanted, true).await;
            sleep(TIME_TO_OPEN_PORT).await;
        }
        allowance.take().await;
        let problem = tokio::select! {
            problem = get_and_renew(&request, &files, &certificate, &mut failures) => problem,
            () = until(&wanted, false) => continue,
        };
        log.log(format!("cannot get a certificate: {problem}, trying again"));
        let pause = retry_after(failures);
        failures += 1;
        // A new pairing code only works for a few minutes, so it ends the pause.
        if timeout(pause, until(&wanted, false)).await.is_ok() {
            failures = 0;
        }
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
                Err(
                    problem @ (EventError::CachedCertParse(_)
                    | EventError::CertCacheLoad(_)
                    | EventError::CertCacheStore(_)),
                ) => eprintln!("cannot keep the certificate: {problem}"),
                Err(problem) => return problem.to_string(),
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
        fs,
        slice::from_ref,
        sync::atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst},
    };

    use rcgen::{CertificateParams, KeyPair, date_time_ymd};
    use rustls::{RootCertStore, crypto::aws_lc_rs};
    use rustls_acme::{AccountCache, CertCache};
    use tempfile::TempDir;
    use tokio::{
        net::TcpListener,
        time::{pause, resume},
    };

    use super::{super::client_tls, *};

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
            let provider = aws_lc_rs::default_provider().into();
            let client = client_tls(&provider, RootCertStore::empty()).unwrap();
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

        async fn save_account(&self, account: &[u8]) {
            Cache(self.files())
                .store_account(&[], &self.request.authority, account)
                .await
                .unwrap();
        }

        fn keep(&self, wanted: bool) {
            self.keep_while(&Arc::new(AtomicBool::new(wanted)));
        }

        fn keep_while(&self, wanted: &Arc<AtomicBool>) {
            let wanted = Arc::clone(wanted);
            let request = self.request.clone();
            let certificate = Arc::clone(&self.certificate);
            let wanted = move || wanted.load(SeqCst);
            tokio::spawn(keep(request, self.files(), certificate, wanted));
        }

        /// Waits until it has called the authority this often, and then a little for one more call.
        async fn calls(&self, expected: usize) {
            eventually(|| self.calls.load(SeqCst) >= expected).await;
            self.calls_no_more_than(expected).await;
        }

        async fn calls_no_more_than(&self, expected: usize) {
            sleep(Duration::from_millis(500)).await;
            assert_eq!(self.calls.load(SeqCst), expected);
        }
    }

    /// As long as a slow machine may need.
    async fn eventually(is_so: impl Fn() -> bool) {
        let passes = async {
            while !is_so() {
                sleep(Duration::from_millis(10)).await;
            }
        };
        timeout(Duration::from_secs(10), passes)
            .await
            .expect("it happens in time");
    }

    fn certificate_until(year: i32) -> String {
        let key = KeyPair::generate().unwrap();
        let mut parameters = CertificateParams::new(["cam.example.com".to_owned()]).unwrap();
        parameters.not_before = date_time_ymd(2020, 1, 1);
        parameters.not_after = date_time_ymd(year, 1, 1);
        let certificate = parameters.self_signed(&key).unwrap();
        [key.serialize_pem(), certificate.pem()].concat()
    }

    #[tokio::test]
    async fn asks_for_nothing_until_wanted() {
        let (test, other) = (Test::new().await, Test::new().await);
        test.keep(false);
        other.keep(true);
        // By then this one would have called too.
        other.calls(1).await;
        test.calls_no_more_than(0).await;

        pause();
        sleep(HOUR).await;
        resume();
        test.calls_no_more_than(0).await;
    }

    #[tokio::test]
    async fn asks_once_and_then_waits() {
        let test = Test::new().await;
        test.keep(true);
        test.calls(1).await;
        sleep(Duration::from_secs(3)).await;
        test.calls(1).await;
        assert!(!test.certificate.is_ready());
    }

    #[tokio::test]
    async fn uses_the_saved_certificate_without_asking() {
        let test = Test::new().await;
        test.save(&certificate_until(4000)).await;
        test.keep(true);
        eventually(|| test.certificate.is_ready()).await;
        test.calls_no_more_than(0).await;
    }

    #[tokio::test]
    async fn keeps_using_an_old_certificate_while_it_cannot_be_renewed() {
        let test = Test::new().await;
        test.save(&certificate_until(2021)).await;
        test.keep(true);
        test.calls(1).await;
        assert!(test.certificate.is_ready());
    }

    #[tokio::test]
    async fn asks_for_a_new_certificate_if_the_saved_one_is_damaged() {
        let test = Test::new().await;
        test.save("damaged").await;
        test.keep(true);
        test.calls(1).await;
    }

    #[tokio::test]
    async fn a_new_pairing_ends_the_wait_after_a_failure() {
        let test = Test::new().await;
        let wanted = Arc::new(AtomicBool::new(true));
        test.keep_while(&wanted);
        test.calls(1).await;

        pause();
        for next in [false, true] {
            wanted.store(next, SeqCst);
            sleep(Duration::from_secs(2)).await;
        }
        sleep(TIME_TO_OPEN_PORT).await;
        resume();
        test.calls(2).await;
    }

    #[tokio::test]
    async fn orders_nothing_that_it_could_not_save() {
        let (test, other) = (Test::new().await, Test::new().await);
        for test in [&test, &other] {
            test.save_account(&KeyPair::generate().unwrap().serialize_der())
                .await;
        }
        let account = test.home.path().read_dir().unwrap().next();
        let account = account.unwrap().unwrap().path();
        // A directory is in the way of the next version.
        fs::create_dir_all(format!("{}.new/full", account.display())).unwrap();
        test.keep(true);
        other.keep(true);
        // By then this one would have called too.
        other.calls(1).await;
        test.calls_no_more_than(0).await;
    }

    #[tokio::test]
    async fn replaces_a_damaged_account() {
        let test = Test::new().await;
        for damaged in ["", "damaged"] {
            test.save_account(damaged.as_bytes()).await;
            let authority = &test.request.authority;
            let account = Cache(test.files()).load_account(&[], authority).await;
            assert_eq!(account.unwrap(), None);
        }
    }
}
