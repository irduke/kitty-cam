//! What must hold when someone tries to get in, or when the disk fails.

mod support;

use std::{fs, path::PathBuf, sync::Arc, time::Duration};

use axum::http::StatusCode;
use kittycam::access::{Access, RevokeError};
use serde_json::{Value, json};
use support::{ORIGIN, Phone, Pi, Response};

fn data(pi: &Pi) -> PathBuf {
    pi.data_dir.path().join("data")
}

/// Makes every save fail while `task` runs, even for root.
async fn without_a_disk<T>(pi: &Pi, task: impl Future<Output = T>) -> T {
    let elsewhere = pi.data_dir.path().join("elsewhere");
    fs::rename(data(pi), &elsewhere).unwrap();
    let result = task.await;
    fs::rename(&elsewhere, data(pi)).unwrap();
    result
}

async fn start_login(pi: &Pi) -> Value {
    pi.post_json("/api/login/start", &json!({})).await.json()
}

async fn finish_login(pi: &Pi, id: &Value, credential: &Value) -> Response {
    let body = json!({ "id": id, "credential": credential });
    pi.post_json("/api/login/finish", &body).await
}

#[tokio::test]
async fn a_phone_that_cannot_be_saved_is_not_paired_and_can_try_again() {
    let pi = Pi::start().await;
    let code = pi.access.new_pairing_code();
    let mut phone = Phone::new();
    let response = without_a_disk(&pi, phone.pair(&pi, &code, "Mine")).await;
    assert_eq!(response.code, StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(response.session(), None);
    assert!(pi.access.phones().is_empty());

    let response = phone.pair(&pi, &code, "Mine").await;
    assert_eq!(response.code, StatusCode::NO_CONTENT);
}

#[tokio::test]
async fn a_login_that_cannot_be_saved_fails() {
    let pi = Pi::start().await;
    let (mut phone, _) = Phone::paired(&pi, "Mine").await;
    let response = without_a_disk(&pi, phone.log_in(&pi)).await;
    assert_eq!(response.code, StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(response.session(), None);
}

#[tokio::test]
async fn revoking_says_so_when_it_could_not_be_saved() {
    let pi = Pi::start().await;
    let (_, session) = Phone::paired(&pi, "Lost").await;
    let result = without_a_disk(&pi, async { pi.access.revoke("Lost") }).await;
    assert!(matches!(result, Err(RevokeError::NotSaved(_))));
    assert_eq!(pi.watch(Some(&session)).await.code, StatusCode::CREATED);

    assert_eq!(pi.access.revoke("Lost"), Ok(()));
    assert_eq!(
        pi.watch(Some(&session)).await.code,
        StatusCode::UNAUTHORIZED
    );
}

#[tokio::test]
async fn revoking_a_phone_takes_back_only_its_own_pass() {
    let pi = Pi::start().await;
    let (_, lost) = Phone::paired(&pi, "Lost").await;
    let (_, kept) = Phone::paired(&pi, "Kept").await;
    let pass = |session: &str| pi.access.pass(session.split_once('=').unwrap().1).unwrap();
    let (lost, kept) = (pass(&lost), pass(&kept));
    pi.access.revoke("Lost").unwrap();
    assert!(lost.is_revoked());
    assert!(!kept.is_revoked());
}

#[tokio::test]
async fn logging_in_again_does_not_change_the_pass() {
    let pi = Pi::start().await;
    let (mut phone, first) = Phone::paired(&pi, "Mine").await;
    let second = phone.log_in(&pi).await.session().unwrap();
    let pass = |session: &str| pi.access.pass(session.split_once('=').unwrap().1).unwrap();
    assert!(pass(&first).is_same_as(&pass(&second)));
}

#[tokio::test]
async fn a_login_attempt_can_be_finished_only_once() {
    let pi = Pi::start().await;
    let (mut phone, _) = Phone::paired(&pi, "Mine").await;
    let start = start_login(&pi).await;
    let credential = phone.use_passkey(start["options"].clone()).await;
    let finish = || finish_login(&pi, &start["id"], &credential);
    assert_eq!(finish().await.code, StatusCode::NO_CONTENT);
    assert_eq!(finish().await.code, StatusCode::GONE);
}

#[tokio::test]
async fn unknown_and_expired_login_attempts_are_gone() {
    let pi = Pi::start().await;
    let (mut phone, _) = Phone::paired(&pi, "Mine").await;
    let start = start_login(&pi).await;
    let credential = phone.use_passkey(start["options"].clone()).await;
    let unknown = finish_login(&pi, &json!("unknown"), &credential).await;
    assert_eq!(unknown.code, StatusCode::GONE);
    pi.wait(Duration::from_secs(5 * 60));
    let expired = finish_login(&pi, &start["id"], &credential).await;
    assert_eq!(expired.code, StatusCode::GONE);
}

#[tokio::test]
async fn a_passkey_does_not_answer_another_attempt() {
    let pi = Pi::start().await;
    let (mut phone, _) = Phone::paired(&pi, "Mine").await;
    let (one, two) = (start_login(&pi).await, start_login(&pi).await);
    let credential = phone.use_passkey(one["options"].clone()).await;
    let response = finish_login(&pi, &two["id"], &credential).await;
    assert_eq!(response.code, StatusCode::UNAUTHORIZED);
    assert_eq!(response.session(), None);
}

#[tokio::test]
async fn only_one_of_two_phones_racing_with_the_same_code_gets_in() {
    for _ in 0..20 {
        let pi = Pi::start().await;
        let code = pi.access.new_pairing_code();
        let start = json!({ "code": code });
        let options = pi.post_json("/api/pairing/start", &start).await.json();
        let finish = async |name: &str| {
            let credential = Phone::new().create_passkey(options.clone()).await;
            let body = json!({ "code": code, "name": name, "credential": credential });
            pi.post_json("/api/pairing/finish", &body).await.code
        };
        let (one, two) = tokio::join!(finish("One"), finish("Two"));
        let mut results = [one, two];
        results.sort();
        assert_eq!(results, [StatusCode::NO_CONTENT, StatusCode::FORBIDDEN]);
        assert_eq!(pi.access.phones().len(), 1);
    }
}

#[tokio::test]
async fn trying_a_code_again_replaces_the_passkey_on_the_phone() {
    let pi = Pi::start().await;
    let user = async |code: &str| {
        let body = json!({ "code": code });
        let options = pi.post_json("/api/pairing/start", &body).await.json();
        options["publicKey"]["user"]["id"].clone()
    };
    let code = pi.access.new_pairing_code();
    let first = user(&code).await;
    assert!(first.is_string());
    assert_eq!(user(&code).await, first);
    assert_ne!(user(&pi.access.new_pairing_code()).await, first);
}

#[tokio::test]
async fn large_requests_are_refused_everywhere() {
    let pi = Pi::start().await;
    let (_, session) = Phone::paired(&pi, "Mine").await;
    let large = "x".repeat(40 * 1024);
    for path in [
        "/api/pairing/start",
        "/api/pairing/finish",
        "/api/login/finish",
    ] {
        let response = pi.post_json(path, &json!({ "code": large })).await;
        assert_eq!(response.code, StatusCode::PAYLOAD_TOO_LARGE, "{path}");
    }
    let sdp = "application/sdp";
    let response = pi.post_offer(Some(&session), sdp, &large).await;
    assert_eq!(response.code, StatusCode::PAYLOAD_TOO_LARGE);
    let response = pi.post_offer(None, "text/plain", &large).await;
    assert_eq!(response.code, StatusCode::UNAUTHORIZED, "checked first");
}

#[tokio::test]
async fn damaged_data_stops_the_service_instead_of_forgetting_phones() {
    let pi = Pi::start().await;
    Phone::paired(&pi, "Mine").await;
    let file = data(&pi).join("phones.json");
    let saved = fs::read(&file).unwrap();
    fs::write(&file, &saved[..saved.len() / 2]).unwrap();
    let clock = Arc::new(std::time::SystemTime::now);
    let error = Access::open(&data(&pi), &ORIGIN.parse().unwrap(), clock).err();
    let message = error.expect("the file is damaged").to_string();
    assert!(message.contains("phones.json"), "{message}");
}
