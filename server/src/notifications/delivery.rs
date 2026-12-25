//! Gets one message to one subscription.

use std::{
    ops::Range,
    time::{Duration, SystemTime},
};

use axum::http::{StatusCode, Uri, header::AUTHORIZATION};
use bytes::Bytes;
use http_body_util::Full;
use hyper_util::client::legacy::connect::HttpConnector;
use serde::Deserialize;
use url::Url;
use web_push_native::WebPushBuilder;

use super::{subscription::Subscription, vapid::Signer};
use crate::outgoing;

const PATIENCE: Duration = Duration::from_secs(10);
/// How long the push service keeps a message for a phone that it cannot reach.
const KEPT_FOR: Duration = Duration::from_secs(60 * 60);
/// Apple's reasons take a few dozen bytes.
const LONGEST_ANSWER: usize = 1024;
const LONGEST_REASON: usize = 100;
/// RFC 8291 section 4 wants the record size to be greater than the only record, but
/// web-push-native writes exactly its length. Every push service takes 4096.
const RECORD_SIZE: u32 = 4096;
/// Where the header has it, after the salt.
const RECORD_SIZE_AT: Range<usize> = 16..20;

/// Why a message was not taken, in a few plain words.
pub enum Failure {
    /// The subscription no longer exists.
    Gone(String),
    Other(String),
}

/// Encrypts `message` for one browser and hands it to that browser's push service.
pub async fn deliver(
    subscription: &Subscription,
    message: &[u8],
    app: &Url,
    signer: &Signer,
    now: SystemTime,
) -> Result<(), Failure> {
    let exchange = post(subscription, message, app, signer, now);
    let (status, reason) = outgoing::within(PATIENCE, exchange)
        .await
        .map_err(|problem| Failure::Other(plain(&problem)))?;
    if status.is_success() {
        return Ok(());
    }
    let problem = plain(&format!("{status} {reason}"));
    match status {
        StatusCode::NOT_FOUND | StatusCode::GONE => Err(Failure::Gone(problem)),
        _ => Err(Failure::Other(problem)),
    }
}

/// Returns the status, and the reason that came with a refusal.
async fn post(
    subscription: &Subscription,
    message: &[u8],
    app: &Url,
    signer: &Signer,
    now: SystemTime,
) -> Result<(StatusCode, String), outgoing::Failure> {
    // Checked again, in case the file or the settings changed since it was saved.
    let address = subscription
        .address(app)
        .ok_or("the address is not usable")?;
    let (key, secret) = subscription.keys().ok_or("the keys are not usable")?;
    let endpoint: Uri = address.as_str().parse()?;
    let mut request = WebPushBuilder::new(endpoint, key, secret)
        .with_valid_duration(KEPT_FOR)
        .build(message)?;
    let headers = request.headers_mut();
    headers.insert("urgency", "high".parse()?);
    let authorization = signer.authorization(&address, app, now)?;
    headers.insert(AUTHORIZATION, authorization.parse()?);
    let request = request.map(|mut body| {
        body[RECORD_SIZE_AT].copy_from_slice(&RECORD_SIZE.to_be_bytes());
        Full::new(Bytes::from(body))
    });

    let response = outgoing::send(HttpConnector::new(), request).await?;
    let status = response.status();
    if status.is_success() {
        return Ok((status, String::new()));
    }
    let answer = outgoing::read(response, LONGEST_ANSWER).await;
    Ok((status, answer.map_or_else(|_| String::new(), reason_in)))
}

fn reason_in(answer: Bytes) -> String {
    #[derive(Deserialize)]
    struct Refusal {
        reason: String,
    }
    serde_json::from_slice(&answer).map_or_else(|_| String::new(), |it: Refusal| it.reason)
}

/// Makes text from outside safe to show in a terminal or a log.
fn plain(text: &str) -> String {
    let is_plain = |c: &char| c.is_ascii_graphic() || *c == ' ';
    let text: String = text.chars().filter(is_plain).take(LONGEST_REASON).collect();
    text.trim().to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_from_outside_cannot_harm_a_terminal_or_flood_a_log() {
        let hostile = "Bad\u{1b}[2J\n\u{9b}\u{202e}Token";
        assert_eq!(plain(hostile), "Bad[2JToken");
        assert_eq!(plain(&"x".repeat(5000)).len(), LONGEST_REASON);
    }
}
