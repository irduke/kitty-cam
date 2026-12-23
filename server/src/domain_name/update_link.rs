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

const PATIENCE: Duration = Duration::from_secs(30);
const LONGEST_ANSWER: usize = 64 * 1024;
/// DuckDNS says this with a successful status.
const REFUSAL: &[u8] = b"KO";

/// Asks the provider to point the name at whoever is calling.
pub async fn call(link: &Url) -> Result<(), String> {
    let answer = timeout(PATIENCE, fetch(link))
        .await
        .map_err(|_| "no answer".to_owned())?
        .map_err(|error| root_cause(&*error))?;
    match answer.starts_with(REFUSAL) {
        true => Err("the provider refused the update link".into()),
        false => Ok(()),
    }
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
    use std::net::SocketAddr;

    use axum::{Router, http::StatusCode, routing::get};
    use tokio::net::TcpListener;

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

    #[tokio::test]
    async fn calls_https_links_securely() {
        let not_https = provider(StatusCode::OK, "OK").await;
        let link = format!("https://{not_https}/update?token=secret");
        assert!(call(&link.parse().unwrap()).await.is_err());
    }
}
