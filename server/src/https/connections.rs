//! Serves connections, without letting slow or silent clients tie up the server.

use std::{net::SocketAddr, sync::Arc, time::Duration};

use axum::{Extension, Router, extract::ConnectInfo};
use hyper_util::{
    rt::{TokioExecutor, TokioIo, TokioTimer},
    server::conn::auto::Builder,
    service::TowerToHyperService,
};
use rustls::ServerConfig;
use rustls_acme::acme::ACME_TLS_ALPN_NAME;
use tokio::{
    net::{TcpListener, TcpStream},
    task::{AbortHandle, JoinSet},
    time::{sleep, timeout},
};
use tokio_rustls::TlsAcceptor;

use super::HTTP_2;
use crate::source::Source;

/// How long a client may take over one step, such as sending its request's headers.
const PATIENCE: Duration = Duration::from_secs(10);
/// Every request is short, so a client that stays longer is asked to connect again.
const LONGEST_CONNECTION: Duration = Duration::from_secs(60);
const MOST_CONNECTIONS: usize = 100;
/// Phones at home may share one address, and each needs only a connection or two.
const MOST_PER_SOURCE: usize = 16;
/// The app makes only a few requests at a time.
const MOST_REQUESTS_AT_ONCE: u32 = 16;

/// The usual reason for not getting a connection is having too many open files.
const PAUSE_AFTER_PROBLEM: Duration = Duration::from_secs(1);

/// Serves `app` to everyone who connects, except those over a limit, who are hung up on at once.
/// Never returns.
pub async fn serve(listener: TcpListener, tls: Arc<ServerConfig>, app: Router) {
    let tls = TlsAcceptor::from(tls);
    let mut connections = JoinSet::new();
    let mut sources: Vec<(Source, AbortHandle)> = vec![];
    loop {
        tokio::select! {
            accepted = listener.accept() => match accepted {
                Ok((client, peer)) => {
                    let source = Source::from(peer.ip());
                    sources.retain(|(_, connection)| !connection.is_finished());
                    let from_same = sources.iter().filter(|(other, _)| *other == source).count();
                    if sources.len() < MOST_CONNECTIONS && from_same < MOST_PER_SOURCE {
                        let connection = serve_one(client, peer, tls.clone(), app.clone());
                        sources.push((source, connections.spawn(connection)));
                    }
                }
                Err(problem) => {
                    eprintln!("cannot accept a connection: {problem}");
                    sleep(PAUSE_AFTER_PROBLEM).await;
                }
            },
            Some(_) = connections.join_next() => {}
        }
    }
}

/// Serves one client until it leaves or its time is up. Trouble with it is not worth a mention.
async fn serve_one(client: TcpStream, peer: SocketAddr, tls: TlsAcceptor, app: Router) {
    let Ok(Ok(client)) = timeout(PATIENCE, tls.accept(client)).await else {
        return;
    };
    let mut http = Builder::new(TokioExecutor::new());
    http.http1()
        .timer(TokioTimer::new())
        .header_read_timeout(PATIENCE);
    http.http2().max_concurrent_streams(MOST_REQUESTS_AT_ONCE);
    let http = match client.get_ref().1.alpn_protocol() {
        // Connecting was all the authority needed.
        Some(ACME_TLS_ALPN_NAME) => return,
        Some(HTTP_2) => http.http2_only(),
        _ => http.http1_only(),
    };

    let connection = http.serve_connection(
        TokioIo::new(client),
        TowerToHyperService::new(app.layer(Extension(ConnectInfo(peer)))),
    );
    tokio::pin!(connection);
    if timeout(LONGEST_CONNECTION, connection.as_mut())
        .await
        .is_err()
    {
        connection.as_mut().graceful_shutdown();
        let _ = timeout(PATIENCE, connection).await;
    }
}

#[cfg(test)]
mod tests {
    use std::{
        io,
        sync::atomic::{AtomicU32, Ordering::SeqCst},
    };

    use axum::{
        http::{Request, Version},
        routing::get,
    };
    use bytes::Bytes;
    use futures_util::future::join_all;
    use http_body_util::{BodyExt, Empty};
    use hyper::client::conn::http2;
    use hyper_rustls::HttpsConnectorBuilder;
    use hyper_util::client::legacy::Client;
    use rcgen::{CertifiedKey, generate_simple_self_signed};
    use rustls::{
        ClientConfig, RootCertStore, SupportedProtocolVersion,
        crypto::aws_lc_rs,
        pki_types::{PrivateKeyDer, ServerName},
        version::{TLS12, TLS13},
    };
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::TcpSocket,
        time::{Instant, pause, resume},
    };
    use tokio_rustls::{TlsConnector, client::TlsStream};

    use super::*;

    #[derive(Clone)]
    struct Server {
        address: SocketAddr,
        roots: RootCertStore,
    }

    impl Server {
        async fn start() -> Self {
            Self::serving(Router::new().route("/", get("hello"))).await
        }

        async fn serving(app: Router) -> Self {
            let CertifiedKey { cert, key_pair } =
                generate_simple_self_signed(["localhost".to_owned()]).unwrap();
            let key = PrivateKeyDer::try_from(key_pair.serialize_der()).unwrap();
            let mut roots = RootCertStore::empty();
            roots.add(cert.der().clone()).unwrap();
            let mut tls = ServerConfig::builder_with_provider(aws_lc_rs::default_provider().into())
                .with_safe_default_protocol_versions()
                .unwrap()
                .with_no_client_auth()
                .with_single_cert(vec![cert.der().clone()], key)
                .unwrap();
            tls.alpn_protocols = super::super::protocols();

            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let address = listener.local_addr().unwrap();
            tokio::spawn(serve(listener, tls.into(), app));
            Self { address, roots }
        }

        fn client(&self, version: &'static SupportedProtocolVersion) -> ClientConfig {
            ClientConfig::builder_with_provider(aws_lc_rs::default_provider().into())
                .with_protocol_versions(&[version])
                .unwrap()
                .with_root_certificates(self.roots.clone())
                .with_no_client_auth()
        }

        /// Connects like a client that offers to speak `protocol`.
        async fn connect(&self, protocol: &[u8]) -> TlsStream<TcpStream> {
            let tcp = TcpStream::connect(self.address).await.unwrap();
            self.secure(protocol, tcp).await.unwrap()
        }

        async fn secure(
            &self,
            protocol: &[u8],
            tcp: TcpStream,
        ) -> io::Result<TlsStream<TcpStream>> {
            let mut tls = self.client(&TLS13);
            tls.alpn_protocols = vec![protocol.to_vec()];
            let name = ServerName::try_from("localhost").unwrap();
            let connector = TlsConnector::from(Arc::new(tls));
            connector.connect(name, tcp).await
        }

        async fn get(&self, tls: ClientConfig) -> (Version, Bytes) {
            let connector = HttpsConnectorBuilder::new()
                .with_tls_config(tls)
                .https_only()
                .enable_all_versions()
                .build();
            let client = Client::builder(TokioExecutor::new()).build(connector);
            let request = Request::get(format!("https://localhost:{}", self.address.port()))
                .body(Empty::<Bytes>::new())
                .unwrap();
            let response = client.request(request).await.unwrap();
            let version = response.version();
            (version, response.collect().await.unwrap().to_bytes())
        }
    }

    /// How long the server takes to hang up, without really waiting that long.
    async fn time_until_hung_up_on(mut client: impl AsyncReadExt + Unpin) -> Duration {
        pause();
        let start = Instant::now();
        let mut answer = vec![];
        let hang_up = timeout(LONGEST_CONNECTION * 10, client.read_to_end(&mut answer));
        // Some hang up without a goodbye, which is an error but still an end.
        let _ = hang_up.await.expect("the server hangs up");
        let time = start.elapsed();
        resume();
        time
    }

    #[tokio::test]
    async fn answers_new_and_old_clients() {
        let server = Server::start().await;
        for version in [&TLS12, &TLS13] {
            let hello = (Version::HTTP_2, Bytes::from("hello"));
            assert_eq!(server.get(server.client(version)).await, hello);
        }

        let mut client = server.connect(b"http/1.1").await;
        let request = b"GET / HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n";
        client.write_all(request).await.unwrap();
        let mut answer = String::new();
        client.read_to_string(&mut answer).await.unwrap();
        assert!(answer.starts_with("HTTP/1.1 200 OK"), "{answer}");
        assert!(answer.ends_with("hello"), "{answer}");
    }

    #[tokio::test]
    async fn hangs_up_on_clients_that_never_say_anything() {
        let server = Server::start().await;
        let silent = TcpStream::connect(server.address).await.unwrap();
        assert!(time_until_hung_up_on(silent).await <= PATIENCE * 2);
        let silent = server.connect(b"http/1.1").await;
        assert!(time_until_hung_up_on(silent).await <= PATIENCE * 2);
        let silent = server.connect(b"h2").await;
        assert!(time_until_hung_up_on(silent).await <= LONGEST_CONNECTION + PATIENCE * 2);
    }

    #[tokio::test]
    async fn hangs_up_on_clients_that_stop_halfway() {
        let server = Server::start().await;
        let mut client = server.connect(b"http/1.1").await;
        client.write_all(b"GET / HTTP/1.1\r\nHos").await.unwrap();
        assert!(time_until_hung_up_on(client).await <= PATIENCE * 2);
    }

    /// Opens connections from a made-up machine that then say nothing.
    async fn silent_clients(server: &Server, machine: u8, count: usize) -> Vec<TcpStream> {
        let mut clients = vec![];
        for _ in 0..count {
            clients.push(connect_from(machine, server).await);
        }
        clients
    }

    async fn connect_from(machine: u8, server: &Server) -> TcpStream {
        let socket = TcpSocket::new_v4().unwrap();
        socket.bind(([127, 0, 0, machine], 0).into()).unwrap();
        socket.connect(server.address).await.unwrap()
    }

    #[tokio::test]
    async fn a_crowd_of_silent_clients_does_not_lock_others_out_for_long() {
        let server = Server::start().await;
        let mut crowd = vec![];
        for machine in 0..MOST_CONNECTIONS.div_ceil(MOST_PER_SOURCE) {
            let machine = u8::try_from(machine).unwrap() + 2;
            crowd.extend(silent_clients(&server, machine, MOST_PER_SOURCE).await);
        }
        let mut one_too_many = TcpStream::connect(server.address).await.unwrap();
        let hang_up = timeout(PATIENCE / 2, one_too_many.read_to_end(&mut vec![])).await;
        assert!(hang_up.is_ok(), "nobody is kept waiting");

        pause();
        sleep(PATIENCE * 2).await;
        resume();
        assert_eq!(server.get(server.client(&TLS13)).await.1, "hello");
    }

    /// Holds as many connections as it can from a made-up machine, and opens a new one for each
    /// that it loses.
    fn reconnecting_crowd(server: &Server, finishes_tls: bool) -> JoinSet<()> {
        let mut crowd = JoinSet::new();
        for _ in 0..MOST_CONNECTIONS * 3 {
            let server = server.clone();
            crowd.spawn(async move {
                loop {
                    let tcp = connect_from(2, &server).await;
                    // Being hung up on is what it expects.
                    let _ = match finishes_tls {
                        true => greet_over_tls(&server, tcp).await,
                        false => { tcp }.read_to_end(&mut vec![]).await,
                    };
                }
            });
        }
        crowd
    }

    async fn greet_over_tls(server: &Server, tcp: TcpStream) -> io::Result<usize> {
        let mut client = server.secure(b"h2", tcp).await?;
        let settings = [0, 0, 0, 4, 0, 0, 0, 0, 0];
        client
            .write_all(b"PRI * HTTP/2.0\r\n\r\nSM\r\n\r\n")
            .await?;
        client.write_all(&settings).await?;
        client.read_to_end(&mut vec![]).await
    }

    #[tokio::test]
    async fn a_reconnecting_crowd_at_one_address_does_not_hold_up_others() {
        let server = Server::start().await;
        for finishes_tls in [false, true] {
            let _crowd = reconnecting_crowd(&server, finishes_tls);
            sleep(Duration::from_secs(1)).await;
            for _ in 0..5 {
                let answer = timeout(PATIENCE / 2, server.get(server.client(&TLS13))).await;
                assert_eq!(answer.expect("others are served").1, "hello");
            }
        }
    }

    #[tokio::test]
    async fn one_connection_gets_only_so_many_answers_at_once() {
        let most = Arc::new(AtomicU32::new(0));
        let seen = Arc::clone(&most);
        let working = Arc::new(AtomicU32::new(0));
        let app = Router::new().fallback(async move || {
            seen.fetch_max(working.fetch_add(1, SeqCst) + 1, SeqCst);
            sleep(Duration::from_millis(50)).await;
            working.fetch_sub(1, SeqCst);
        });
        let server = Server::serving(app).await;
        let tls = server.connect(b"h2").await;
        let (sender, connection) = http2::handshake(TokioExecutor::new(), TokioIo::new(tls))
            .await
            .unwrap();
        tokio::spawn(connection);
        let ask = || {
            let request = Request::get("https://localhost/").body(Empty::<Bytes>::new());
            sender.clone().send_request(request.unwrap())
        };
        ask().await.expect("the client now knows the limit");
        for answer in join_all((0..MOST_REQUESTS_AT_ONCE * 3).map(|_| ask())).await {
            assert!(answer.unwrap().status().is_success());
        }
        assert_eq!(most.load(SeqCst), MOST_REQUESTS_AT_ONCE);
    }

    #[tokio::test]
    async fn the_app_knows_who_asks() {
        let app = Router::new().route(
            "/",
            get(async |ConnectInfo(peer): ConnectInfo<SocketAddr>| peer.ip().to_string()),
        );
        let server = Server::serving(app).await;
        assert_eq!(server.get(server.client(&TLS13)).await.1, "127.0.0.1");
    }

    #[tokio::test]
    async fn the_certificate_authority_gets_its_proof_and_nothing_more() {
        let server = Server::start().await;
        let mut authority = server.connect(b"acme-tls/1").await;
        authority
            .write_all(b"GET / HTTP/1.1\r\nHost: localhost\r\n\r\n")
            .await
            .unwrap();
        let mut answer = vec![];
        let _ = authority.read_to_end(&mut answer).await;
        assert!(answer.is_empty());
    }
}
