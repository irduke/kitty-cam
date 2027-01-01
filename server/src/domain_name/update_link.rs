//! Calls a domain provider's update link. The link holds a secret, so no error may quote it.

use std::{
    net::{Ipv4Addr, Ipv6Addr},
    time::Duration,
};

use axum::http::Request;
use bytes::Bytes;
use http_body_util::Empty;
use hyper_util::client::legacy::connect::HttpConnector;
use url::{Position, Url};

use crate::{
    outgoing::{self, Failure},
    serving::is_this_machine,
};

const PATIENCE: Duration = Duration::from_secs(30);
const LONGEST_ANSWER: usize = 64 * 1024;
/// Stands for this machine's IPv6 address. The second is how it reads in a link's path.
const PLACEHOLDERS: [&str; 2] = ["{ipv6}", "%7Bipv6%7D"];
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

/// The links to call for one update, in order. Without the placeholder, that is the link itself.
/// With it, the link is first called with nothing in its place, and then with the address, if there
/// is one. The first call is for the IPv4 address, which a provider such as DuckDNS does not look
/// for in a call that names an IPv6 address.
pub fn filled_in(link: &Url, find_ipv6: impl FnOnce() -> Option<Ipv6Addr>) -> Vec<Url> {
    // The placeholder only counts after the server's name, so it cannot change who is called.
    let server = &link[..Position::BeforePath];
    let rest = &link[Position::BeforePath..];
    if !PLACEHOLDERS.iter().any(|&name| rest.contains(name)) {
        return vec![link.clone()];
    }
    let with = |value: &str| {
        let rest = PLACEHOLDERS
            .iter()
            .fold(rest.to_owned(), |rest, &name| rest.replace(name, value));
        Url::parse(&format!("{server}{rest}")).expect("the server is the same as before")
    };
    let mut links = vec![with("")];
    links.extend(find_ipv6().map(|ip| with(&ip.to_string())));
    links
}

/// Asks the provider to point the name at whoever is calling.
pub async fn call(link: &Url) -> Result<(), String> {
    let answer = outgoing::within(PATIENCE, fetch(link)).await?;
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

async fn fetch(link: &Url) -> Result<Bytes, Failure> {
    let mut tcp = HttpConnector::new();
    // The provider must see the IPv4 address, because that is the one the router passes on.
    tcp.set_local_address(Some(Ipv4Addr::UNSPECIFIED.into()));
    let request = Request::get(link.as_str()).body(Empty::<Bytes>::new())?;
    let response = outgoing::send(tcp, request).await?;
    if !response.status().is_success() {
        return Err(response.status().to_string().into());
    }
    outgoing::read(response, LONGEST_ANSWER).await
}

#[cfg(test)]
mod tests {
    use std::{net::SocketAddr, sync::Arc};

    use axum::{Router, http::StatusCode, routing::get};
    use rcgen::{CertifiedKey, generate_simple_self_signed};
    use rustls::{ServerConfig, crypto::aws_lc_rs, pki_types::PrivateKeyDer};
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

    fn filled(link: &str, ipv6: Option<&str>) -> Vec<String> {
        let link = parse(link).unwrap();
        let links = filled_in(&link, || ipv6.map(|ip| ip.parse().unwrap()));
        links.into_iter().map(String::from).collect()
    }

    #[test]
    fn the_address_can_go_in_the_query_and_in_the_path() {
        let links = filled(
            "https://example.com/{ipv6}/update?token=T&ipv6={ipv6}",
            Some("2606:4700::1"),
        );
        assert_eq!(
            links,
            [
                "https://example.com//update?token=T&ipv6=",
                "https://example.com/2606:4700::1/update?token=T&ipv6=2606:4700::1",
            ]
        );
    }

    #[test]
    fn the_address_never_changes_who_is_called() {
        for link in [
            "https://{ipv6}.example.com/update",
            "https://{ipv6}@example.com/update",
            "https://example.com{ipv6}",
        ] {
            let parsed = parse(link).unwrap();
            let links = filled_in(&parsed, || panic!("{link} asks for no address"));
            assert_eq!(links, [parsed]);
        }
    }

    #[test]
    fn a_link_without_the_placeholder_is_left_alone() {
        for link in [
            "https://example.com/update?domains=cam&token=a%20b&ip=",
            "https://example.com/{ip}?x=ipv6",
        ] {
            let parsed = parse(link).unwrap();
            let links = filled_in(&parsed, || panic!("nothing to look up"));
            assert_eq!(links, [parsed]);
        }
    }

    #[tokio::test]
    async fn a_filled_in_link_is_not_quoted_either() {
        let address = provider(StatusCode::OK, "KO").await;
        let link = format!("http://{address}/update?token=secret&ipv6={{ipv6}}");
        let links = filled_in(&parse(&link).unwrap(), || "2606:4700::1".parse().ok());
        assert_eq!(links.len(), 2);
        for link in links {
            let problem = call(&link).await.unwrap_err();
            assert!(!problem.contains("secret"), "{problem}");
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
