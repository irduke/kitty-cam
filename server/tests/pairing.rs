mod support;

use std::time::Duration;

use axum::http::StatusCode;
use serde_json::json;
use support::{Phone, Pi, mode};

const MINUTE: Duration = Duration::from_secs(60);

async fn start_pairing(pi: &Pi, code: &str) -> StatusCode {
    let body = json!({ "code": code, "name": "My iPhone" });
    pi.post_json("/api/pairing/start", &body).await.code
}

#[tokio::test]
async fn pairing_logs_the_phone_in() {
    let pi = Pi::start().await;
    let (_, session) = Phone::paired(&pi, "My iPhone").await;
    assert_eq!(pi.access.phones(), ["My iPhone"]);
    assert_eq!(pi.watch(Some(&session)).await.code, StatusCode::CREATED);
}

#[tokio::test]
async fn pairing_asks_for_a_passkey_that_needs_face_id() {
    let pi = Pi::start().await;
    let body = json!({ "code": pi.access.new_pairing_code(), "name": "My iPhone" });
    let options = pi.post_json("/api/pairing/start", &body).await.json();
    let options = &options["publicKey"];
    assert_eq!(options["rp"]["id"], "localhost");
    assert_eq!(
        options["user"]["name"], "My iPhone",
        "tells apart the passkeys that a phone keeps"
    );
    assert_eq!(
        options["authenticatorSelection"]["userVerification"],
        "required"
    );
    assert_eq!(
        options["authenticatorSelection"]["residentKey"], "required",
        "login finds the passkey without a user name"
    );
}

#[tokio::test]
async fn wrong_codes_are_rejected() {
    let pi = Pi::start().await;
    assert_eq!(start_pairing(&pi, "").await, StatusCode::FORBIDDEN);
    let code = pi.access.new_pairing_code();
    for wrong in ["", "wrong", &code[1..]] {
        assert_eq!(start_pairing(&pi, wrong).await, StatusCode::FORBIDDEN);
    }
    assert_eq!(start_pairing(&pi, &code).await, StatusCode::OK);
}

#[tokio::test]
async fn codes_are_unguessable_and_fit_in_a_link() {
    let pi = Pi::start().await;
    let (one, two) = (pi.access.new_pairing_code(), pi.access.new_pairing_code());
    assert_ne!(one, two);
    assert!(one.len() >= 22, "at least 128 random bits");
    assert!(
        one.chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    );
}

#[tokio::test]
async fn a_new_code_replaces_the_last() {
    let pi = Pi::start().await;
    let (old, new) = (pi.access.new_pairing_code(), pi.access.new_pairing_code());
    assert_eq!(start_pairing(&pi, &old).await, StatusCode::FORBIDDEN);
    assert_eq!(start_pairing(&pi, &new).await, StatusCode::OK);
}

#[tokio::test]
async fn a_code_expires_after_ten_minutes() {
    let pi = Pi::start().await;
    let code = pi.access.new_pairing_code();
    pi.wait(MINUTE * 9);
    assert_eq!(start_pairing(&pi, &code).await, StatusCode::OK);
    pi.wait(MINUTE);
    assert_eq!(start_pairing(&pi, &code).await, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn setting_the_clock_does_not_change_how_long_a_code_lasts() {
    for set_clock in [Pi::set_clock_forward, Pi::set_clock_back] {
        let pi = Pi::start().await;
        let code = pi.access.new_pairing_code();
        set_clock(&pi, MINUTE * 60 * 48);
        assert_eq!(start_pairing(&pi, &code).await, StatusCode::OK);
        pi.wait(MINUTE * 10);
        assert_eq!(start_pairing(&pi, &code).await, StatusCode::FORBIDDEN);
    }
}

#[tokio::test]
async fn a_code_pairs_only_one_phone() {
    let pi = Pi::start().await;
    let code = pi.access.new_pairing_code();
    let paired = Phone::new().pair(&pi, &code, "First").await;
    assert_eq!(paired.code, StatusCode::NO_CONTENT);
    let refused = Phone::new().pair(&pi, &code, "Second").await;
    assert_eq!(refused.code, StatusCode::FORBIDDEN);
    assert_eq!(refused.session(), None);
    assert_eq!(pi.access.phones(), ["First"]);
}

#[tokio::test]
async fn an_unusable_name_is_refused_before_a_passkey_is_made_and_leaves_the_code_usable() {
    let pi = Pi::start().await;
    Phone::paired(&pi, "Taken").await;
    let code = pi.access.new_pairing_code();
    let too_long = "x".repeat(41);
    for (name, expected) in [
        ("Taken", StatusCode::CONFLICT),
        ("", StatusCode::BAD_REQUEST),
        ("  ", StatusCode::BAD_REQUEST),
        ("two\nlines", StatusCode::BAD_REQUEST),
        ("\u{1b}[2J", StatusCode::BAD_REQUEST),
        (&too_long, StatusCode::BAD_REQUEST),
        ("Free 🐈", StatusCode::NO_CONTENT),
    ] {
        let mut phone = Phone::new();
        let response = phone.pair(&pi, &code, name).await;
        assert_eq!(response.code, expected, "{name:?}");
        let is_paired = expected == StatusCode::NO_CONTENT;
        assert_eq!(phone.has_passkey(), is_paired, "{name:?}");
    }
    assert_eq!(pi.access.phones(), ["Taken", "Free 🐈"]);
}

#[tokio::test]
async fn phones_are_remembered_in_files_only_the_service_can_read() {
    let pi = Pi::start().await;
    let (_, session) = Phone::paired(&pi, "My iPhone").await;
    let pi = pi.restart().await;
    assert_eq!(pi.access.phones(), ["My iPhone"]);
    assert_eq!(pi.watch(Some(&session)).await.code, StatusCode::CREATED);

    let data = pi.data_dir.path().join("data");
    assert_eq!(mode(&data), 0o700);
    let token = session.split('=').nth(1).unwrap();
    let mut files = 0;
    for file in data.read_dir().unwrap() {
        let path = file.unwrap().path();
        assert_eq!(mode(&path), 0o600, "{path:?}");
        let contents = String::from_utf8_lossy(&std::fs::read(&path).unwrap()).into_owned();
        assert!(
            !contents.contains(token),
            "only a hash of the session is stored"
        );
        files += 1;
    }
    assert!(files > 0);
}

#[tokio::test]
async fn visitors_are_expected_only_while_pairing_or_paired() {
    let pi = Pi::start().await;
    assert!(!pi.access.expects_visitors(), "nobody is paired yet");

    let code = pi.access.new_pairing_code();
    assert!(pi.access.expects_visitors());
    pi.wait(MINUTE * 10);
    assert!(!pi.access.expects_visitors(), "the code expired");
    assert_eq!(start_pairing(&pi, &code).await, StatusCode::FORBIDDEN);

    Phone::paired(&pi, "My iPhone").await;
    pi.wait(MINUTE * 60);
    assert!(pi.access.expects_visitors());
    pi.access.revoke("My iPhone").unwrap();
    assert!(!pi.access.expects_visitors(), "the last phone is gone");
}
