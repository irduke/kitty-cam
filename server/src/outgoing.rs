//! HTTP requests to others, over TLS that only trusts the usual authorities. Redirects are not
//! followed.

use std::{error::Error, time::Duration};

use axum::http::{HeaderValue, Request, Response, header::USER_AGENT};
use bytes::Bytes;
use http_body_util::{BodyExt, Limited};
use hyper::body::{Body, Incoming};
use hyper_rustls::HttpsConnectorBuilder;
use hyper_util::{
    client::legacy::{Client, connect::HttpConnector},
    rt::TokioExecutor,
};
use rustls::crypto::aws_lc_rs;
use tokio::time::timeout;

pub type Failure = Box<dyn Error + Send + Sync>;

/// Sends a request over a connection that `tcp` makes.
pub async fn send<Content>(
    mut tcp: HttpConnector,
    mut request: Request<Content>,
) -> Result<Response<Incoming>, Failure>
where
    Content: Body<Data = Bytes> + Send + Unpin + 'static,
    Content::Error: Into<Failure>,
{
    tcp.enforce_http(false);
    let connector = HttpsConnectorBuilder::new()
        .with_provider_and_webpki_roots(aws_lc_rs::default_provider())?
        .https_or_http()
        .enable_http1()
        .wrap_connector(tcp);
    let client = Client::builder(TokioExecutor::new()).build(connector);
    let name = HeaderValue::from_static(env!("CARGO_PKG_NAME"));
    request.headers_mut().insert(USER_AGENT, name);
    Ok(client.request(request).await?)
}

/// The whole answer, unless it is longer than `longest`.
pub async fn read(response: Response<Incoming>, longest: usize) -> Result<Bytes, Failure> {
    let body = Limited::new(response.into_body(), longest);
    Ok(body.collect().await?.to_bytes())
}

/// Waits this long for an exchange, and says in few words what went wrong.
pub async fn within<Answer>(
    patience: Duration,
    exchange: impl Future<Output = Result<Answer, Failure>>,
) -> Result<Answer, String> {
    let answer = timeout(patience, exchange).await;
    let answer = answer.map_err(|_| "no answer".to_owned())?;
    answer.map_err(|error| root_cause(&*error))
}

/// The error behind an error, which says more than "client error".
fn root_cause(error: &(dyn Error + 'static)) -> String {
    let mut cause = error;
    while let Some(deeper) = cause.source() {
        cause = deeper;
    }
    cause.to_string()
}
