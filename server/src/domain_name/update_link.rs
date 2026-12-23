//! Calls a domain provider's update link. The link holds a secret, so no error may quote it.

use std::{error::Error, net::Ipv4Addr, time::Duration};

use axum::http::{Request, header::USER_AGENT};
use bytes::Bytes;
use http_body_util::{BodyExt, Empty, Limited};
use hyper_rustls::HttpsConnectorBuilder;
use hyper_util::{
    client::legacy::{Client, connect::HttpConnector},
    rt::TokioExecutor,
};
use rustls::crypto::aws_lc_rs;
use tokio::time::timeout;
use url::Url;

use crate::serving::is_this_machine;

const PATIENCE: Duration = Duration::from_secs(30);
const LONGEST_ANSWER: usize = 64 * 1024;
/// How providers refuse with a successful status: DuckDNS with the first, and those that speak
/// the DynDNS protocol with the others.
const REFUSALS: [&str; 12] = [
    "ko", "badauth", "nohost", "notfqdn", "numhost", "abuse", "badagent", "badsys", "!donator",
    "!yours", "dnserr", "911",
];

/// Refuses links that are not safe. Says why without quoting the link, even if it has a typo.
pub fn parse(typed: &str) -> Result<Url, String> {
    let link =
        Url::parse(typed).map_err(|problem| format!("the update link is not usable: {problem}"))?;
    let is_private = match link.scheme() {
        "https" => true,
        "http" => link.host().is_some_and(|host| is_this_machine(&host)),
        _ => false,
    };
    match is_private {
        true => Ok(link),
        false => Err("the update link must start with https, to keep it secret".into()),
    }
}

/// Asks the provider to point the name at whoever is calling.
pub async fn call(link: &Url) -> Result<(), String> {
    let answer = timeout(PATIENCE, fetch(link))
        .await
        .map_err(|_| "no answer".to_owned())?
        .map_err(|error| root_cause(&*error))?;
    match is_refusal(&answer) {
        true => Err("the provider refused the update link".into()),
        false => Ok(()),
    }
}

fn is_refusal(answer: &[u8]) -> bool {
    let answer = String::from_utf8_lossy(answer).to_lowercase();
    let first_word = answer.split_whitespace().next();
    first_word.is_some_and(|word| REFUSALS.contains(&word))
}

async fn fetch(link: &Url) -> Result<Bytes, Box<dyn Error + Send + Sync>> {
    let mut tcp = HttpConnector::new();
    tcp.enforce_http(false);
    // The provider must see the IPv4 address, because that is the one the router passes on.
    tcp.set_local_address(Some(Ipv4Addr::UNSPECIFIED.into()));
    let connector = HttpsConnectorBuilder::new()
        .with_provider_and_webpki_roots(aws_lc_rs::default_provider())?
        .https_or_http()
        .enable_http1()
        .wrap_connector(tcp);
    let client = Client::builder(TokioExecutor::new()).build(connector);

    let request = Request::get(link.as_str())
        .header(USER_AGENT, env!("CARGO_PKG_NAME"))
        .body(Empty::<Bytes>::new())?;
    let response = client.request(request).await?;
    if !response.status().is_success() {
        return Err(response.status().to_string().into());
    }
    let body = Limited::new(response.into_body(), LONGEST_ANSWER);
    Ok(body.collect().await?.to_bytes())
}

/// The error behind an error, which says more than "client error".
fn root_cause(error: &(dyn Error + 'static)) -> String {
    let mut cause = error;
    while let Some(deeper) = cause.source() {
        cause = deeper;
    }
    cause.to_string()
}

#[cfg(test)]
mod tests {
    use std::{net::SocketAddr, sync::Arc};

    use axum::{Router, http::StatusCode, routing::get};
    use rcgen::{CertifiedKey, generate_simple_self_signed};
    use rustls::{ServerConfig, pki_types::PrivateKeyDer};
    use tokio::net::TcpListener;
    use tokio_rustls::TlsAcceptor;

    use super::*;

    async fn provider(status: StatusCode, body: &'static str) -> SocketAddr {
        let app = Router::new().route("/update", get(move || async move { (status, body) }));
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await });
        address
    }

    async fn call_at(address: &str) -> Result<(), String> {
        let link = format!("http://{address}/update?domains=cam&token=secret");
        call(&link.parse().unwrap()).await
    }

    #[tokio::test]
    async fn succeeds_when_the_provider_agrees() {
        for body in ["OK", "good 192.0.2.1", ""] {
            let address = provider(StatusCode::OK, body).await;
            assert_eq!(call_at(&address.to_string()).await, Ok(()));
        }
    }

    #[tokio::test]
    async fn says_what_went_wrong_without_the_secret() {
        let refused = provider(StatusCode::OK, "KO").await.to_string();
        let broken = provider(StatusCode::BAD_GATEWAY, "").await.to_string();
        for (address, reason) in [
            (refused.as_str(), "refused"),
            (&broken, "502"),
            ("127.0.0.1:1", "Connection refused"),
            ("no-such-host.invalid", "lookup"),
        ] {
            let problem = call_at(address).await.unwrap_err();
            assert!(problem.contains(reason), "{problem}");
            assert!(!problem.contains("secret"), "{problem}");
        }
    }

    #[test]
    fn only_links_that_keep_the_secret_are_accepted() {
        for link in ["https://example.com/a?token=TOKEN", "http://127.0.0.1:80/"] {
            assert_eq!(parse(link).unwrap().as_str(), link.replace(":80/", "/"));
        }
        for link in [
            "",
            "example.com/TOKEN",
            "http://example.com/TOKEN",
            "ftp://localhost/",
        ] {
            let problem = parse(link).unwrap_err();
            assert!(!problem.contains("TOKEN"), "{problem}");
        }
    }

    #[tokio::test]
    async fn knows_every_way_to_refuse() {
        for answer in [
            "KO", "badauth", "nohost", "notfqdn", "numhost", "abuse", "badagent", "!donator",
            "!yours", "dnserr", "911\n", "BadAuth",
        ] {
            let address = provider(StatusCode::OK, answer).await;
            let result = call_at(&address.to_string()).await;
            assert!(result.is_err(), "{answer}");
        }
    }

    #[tokio::test]
    async fn never_tells_the_secret_to_a_server_without_a_trusted_certificate() {
        let CertifiedKey { cert, key_pair } =
            generate_simple_self_signed(["localhost".to_owned()]).unwrap();
        let key = PrivateKeyDer::try_from(key_pair.serialize_der()).unwrap();
        let tls = ServerConfig::builder_with_provider(aws_lc_rs::default_provider().into())
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_no_client_auth()
            .with_single_cert(vec![cert.der().clone()], key)
            .unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = tokio::spawn(async move {
            let (client, _) = listener.accept().await.unwrap();
            TlsAcceptor::from(Arc::new(tls))
                .accept(client)
                .await
                .is_ok()
        });
        let link = format!("https://localhost:{port}/update?token=secret");
        let problem = call(&link.parse().unwrap()).await.unwrap_err();
        assert!(problem.contains("certificate"), "{problem}");
        assert!(!server.await.unwrap(), "the connection was refused");
    }
}
