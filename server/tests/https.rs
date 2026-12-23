//! Gets real certificates from Pebble, Let's Encrypt's test server. Run with
//! `make test-certificates`.

use std::{
    fs,
    net::{Ipv4Addr, SocketAddr},
    os::unix::fs::PermissionsExt,
    path::Path,
    process::{Child, Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering::SeqCst},
    },
    time::Duration,
};

use axum::{Router, routing::get};
use kittycam::https::{Settings, serve};
use rcgen::{CertifiedKey, generate_simple_self_signed};
use rustls::{
    ClientConfig, RootCertStore,
    crypto::aws_lc_rs,
    pki_types::{CertificateDer, ServerName, pem::PemObject},
};
use serde_json::json;
use tempfile::TempDir;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    time::{sleep, timeout},
};
use tokio_rustls::TlsConnector;

/// Short, so that the test sees a renewal, which comes after two thirds of it.
const SECONDS_VALID: u64 = 30;

struct Pebble {
    process: Child,
    acme: u16,
    management: u16,
    roots: RootCertStore,
}

impl Pebble {
    /// Starts an authority that checks domains by connecting to `port`.
    async fn start(home: &Path, port: u16) -> Self {
        let CertifiedKey { cert, key_pair } =
            generate_simple_self_signed(["localhost".to_owned()]).unwrap();
        let [certificate, key, config] = ["cert.pem", "key.pem", "config"].map(|f| home.join(f));
        fs::write(&certificate, cert.pem()).unwrap();
        fs::write(&key, key_pair.serialize_pem()).unwrap();
        let (acme, management) = (free_port().await, free_port().await);
        let settings = json!({ "pebble": {
            "listenAddress": format!("127.0.0.1:{acme}"),
            "managementListenAddress": format!("127.0.0.1:{management}"),
            "certificate": certificate,
            "privateKey": key,
            "httpPort": 1,
            "tlsPort": port,
            "profiles": { "default": { "description": "", "validityPeriod": SECONDS_VALID } },
        }});
        fs::write(&config, settings.to_string()).unwrap();
        let process = Command::new("pebble")
            .arg("-config")
            .arg(config)
            .env("PEBBLE_VA_NOSLEEP", "1")
            .env("PEBBLE_WFE_NONCEREJECT", "0")
            .stdout(Stdio::null())
            .spawn()
            .expect("pebble is installed");
        let mut roots = RootCertStore::empty();
        roots.add(cert.der().clone()).unwrap();
        Self {
            process,
            acme,
            management,
            roots,
        }
    }

    /// What phones would have built in, if this were a real authority.
    async fn root(&self) -> RootCertStore {
        let (_, answer) =
            eventually(async || fetch(self.management, "/roots/0", &self.roots).await).await;
        let pem = &answer[answer.find("-----BEGIN").unwrap()..];
        let mut roots = RootCertStore::empty();
        roots
            .add(CertificateDer::from_pem_slice(pem.as_bytes()).unwrap())
            .unwrap();
        roots
    }

    fn settings(&self, directory: &Path) -> Settings {
        Settings {
            authority: format!("https://localhost:{}/dir", self.acme),
            trusted_roots: self.roots.clone(),
            ..Settings::new("localhost".into(), directory.to_owned())
        }
    }
}

impl Drop for Pebble {
    fn drop(&mut self) {
        self.process.kill().unwrap();
        self.process.wait().unwrap();
    }
}

async fn free_port() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    listener.local_addr().unwrap().port()
}

async fn eventually<T>(attempt: impl AsyncFn() -> Option<T>) -> T {
    timeout(Duration::from_secs(60), async {
        loop {
            if let Some(result) = attempt().await {
                return result;
            }
            sleep(Duration::from_millis(100)).await;
        }
    })
    .await
    .expect("it works in time")
}

/// Returns the server's certificate and answer, if it has a certificate that `roots` vouch for.
async fn fetch(
    port: u16,
    path: &str,
    roots: &RootCertStore,
) -> Option<(CertificateDer<'static>, String)> {
    let tls = ClientConfig::builder_with_provider(aws_lc_rs::default_provider().into())
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_root_certificates(roots.clone())
        .with_no_client_auth();
    let address = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    let tcp = TcpStream::connect(address).await.ok()?;
    let name = ServerName::try_from("localhost").unwrap();
    let mut server = TlsConnector::from(Arc::new(tls))
        .connect(name, tcp)
        .await
        .ok()?;
    let certificate = server.get_ref().1.peer_certificates()?[0]
        .clone()
        .into_owned();
    let request = format!("GET {path} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n");
    server.write_all(request.as_bytes()).await.unwrap();
    let mut answer = String::new();
    server.read_to_string(&mut answer).await.unwrap();
    Some((certificate, answer))
}

#[tokio::test]
#[ignore = "needs Pebble: make test-certificates"]
async fn gets_keeps_and_renews_a_certificate() {
    let home = TempDir::new().unwrap();
    let saved = home.path().join("certificates");
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let pebble = Pebble::start(home.path(), port).await;
    let root = pebble.root().await;
    let app = Router::new().route("/", get("hello"));
    let wanted = Arc::new(AtomicBool::new(false));
    let is_wanted = || {
        let wanted = Arc::clone(&wanted);
        move || wanted.load(SeqCst)
    };

    let serving = serve(listener, app.clone(), pebble.settings(&saved), is_wanted());
    let serving = tokio::spawn(serving);
    sleep(Duration::from_secs(2)).await;
    assert!(fetch(port, "/", &root).await.is_none());
    assert_eq!(
        saved.read_dir().unwrap().count(),
        0,
        "nothing was asked for"
    );

    wanted.store(true, SeqCst);
    let (first, answer) = eventually(async || fetch(port, "/", &root).await).await;
    assert!(answer.ends_with("hello"), "{answer}");
    for file in saved.read_dir().unwrap() {
        let mode = file.unwrap().metadata().unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }

    let second = eventually(async || {
        let (certificate, _) = fetch(port, "/", &root).await.expect("no gap");
        (certificate != first).then_some(certificate)
    })
    .await;

    serving.abort();
    assert!(serving.await.unwrap_err().is_cancelled());
    let listener = TcpListener::bind(("127.0.0.1", port)).await.unwrap();
    tokio::spawn(serve(listener, app, pebble.settings(&saved), is_wanted()));
    let (after_restart, _) = eventually(async || fetch(port, "/", &root).await).await;
    assert_eq!(after_restart, second, "the saved certificate is used");
}
