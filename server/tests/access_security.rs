//! What must hold when someone tries to get in, or when the disk fails.

mod support;

use std::{
    fs,
    net::SocketAddr,
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};

use axum::{
    body::Body,
    extract::ConnectInfo,
    http::{Method, Request, StatusCode},
};
use kittycam::{
    access::{Access, NoSuchPhone, RevokeError},
    pass::Pass,
};
use serde_json::{Value, json};
use support::{ORIGIN, Phone, Response, Server, push_service::Browser};

const HOUR: Duration = Duration::from_secs(60 * 60);

fn data(server: &Server) -> PathBuf {
    server.data_dir.path().join("data")
}

/// Makes every save fail while `task` runs, even for root.
async fn without_a_disk<T>(server: &Server, task: impl Future<Output = T>) -> T {
    let elsewhere = server.data_dir.path().join("elsewhere");
    fs::rename(data(server), &elsewhere).unwrap();
    let result = task.await;
    fs::rename(&elsewhere, data(server)).unwrap();
    result
}

async fn start_login(server: &Server) -> Value {
    server
        .post_json("/api/login/start", &json!({}))
        .await
        .json()
}

async fn start_login_from(server: &Server, address: &str) -> Value {
    let address: SocketAddr = address.parse().unwrap();
    let request = Request::post("/api/login/start").extension(ConnectInfo(address));
    server
        .send(request.body(Body::empty()).unwrap())
        .await
        .json()
}

async fn finish_login(server: &Server, id: &Value, credential: &Value) -> Response {
    let body = json!({ "id": id, "credential": credential });
    server.post_json("/api/login/finish", &body).await
}

#[tokio::test]
async fn a_phone_that_cannot_be_saved_is_not_paired_and_can_try_again() {
    let server = Server::start().await;
    let code = server.access.new_pairing_code();
    let mut phone = Phone::new();
    let response = without_a_disk(&server, phone.pair(&server, &code, "Mine")).await;
    assert_eq!(response.code, StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(response.session(), None);
    assert!(server.access.phones().is_empty());

    let response = phone.pair(&server, &code, "Mine").await;
    assert_eq!(response.code, StatusCode::NO_CONTENT);
}

#[tokio::test]
async fn a_login_that_cannot_be_saved_fails() {
    let server = Server::start().await;
    let (mut phone, _) = Phone::paired(&server, "Mine").await;
    let response = without_a_disk(&server, phone.log_in(&server)).await;
    assert_eq!(response.code, StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(response.session(), None);
}

#[tokio::test]
async fn notifications_that_cannot_be_saved_are_not_on() {
    let server = Server::start().await;
    let (_, session) = Phone::paired(&server, "Mine").await;
    let subscription = Browser::new().subscription("http://127.0.0.1:9/mine");
    let path = "/api/notifications/subscription";
    let turn_on = server.send_json(Method::PUT, path, Some(&session), &subscription);
    let response = without_a_disk(&server, turn_on).await;
    assert_eq!(response.code, StatusCode::INTERNAL_SERVER_ERROR);
}

/// The app sends its subscription each time it opens, and an SD card wears out.
#[tokio::test]
async fn a_subscription_is_only_saved_when_it_changes() {
    let server = Server::start().await;
    let (_, session) = Phone::paired(&server, "Mine").await;
    let endpoint = "http://127.0.0.1:9/mine";
    let subscription = Browser::new().subscription(endpoint);
    let with_new_keys = Browser::new().subscription(endpoint);
    let turn_on = async |subscription| {
        let path = "/api/notifications/subscription";
        let turn_on = server.send_json(Method::PUT, path, Some(&session), subscription);
        turn_on.await.code
    };
    assert_eq!(turn_on(&subscription).await, StatusCode::NO_CONTENT);
    without_a_disk(&server, async {
        let unchanged = turn_on(&subscription).await;
        assert_eq!(
            unchanged,
            StatusCode::NO_CONTENT,
            "there is nothing to save"
        );
        let changed = turn_on(&with_new_keys).await;
        assert_eq!(changed, StatusCode::INTERNAL_SERVER_ERROR);
    })
    .await;
}

#[tokio::test]
async fn revoking_locks_the_phone_out_even_if_it_cannot_be_saved() {
    let server = Server::start().await;
    let (mut lost, session) = Phone::paired(&server, "Lost").await;
    let live_video = pass(&server, &session);
    let revoke = async { server.access.revoke("Lost") };
    let result = without_a_disk(&server, revoke).await;
    assert!(matches!(result, Err(RevokeError::NotSaved(_))));
    assert!(!live_video.is_valid(Instant::now()));
    let watch = server.watch(Some(&session)).await;
    assert_eq!(watch.code, StatusCode::UNAUTHORIZED);
    assert_eq!(lost.log_in(&server).await.code, StatusCode::UNAUTHORIZED);

    assert_eq!(server.access.revoke("Nobody"), Err(NoSuchPhone));
    assert_eq!(
        server.access.revoke("Lost"),
        Ok(()),
        "it can be tried again"
    );
    assert_eq!(server.access.revoke("Lost"), Err(NoSuchPhone));
    let server = server.restart().await;
    assert!(server.access.phones().is_empty());
}

fn pass(server: &Server, session: &str) -> Pass {
    let (_, token) = session.split_once('=').unwrap();
    server.access.pass(token).unwrap()
}

#[tokio::test]
async fn revoking_a_phone_takes_back_only_its_own_pass() {
    let server = Server::start().await;
    let (_, lost) = Phone::paired(&server, "Lost").await;
    let (_, kept) = Phone::paired(&server, "Kept").await;
    let (lost, kept) = (pass(&server, &lost), pass(&server, &kept));
    server.access.revoke("Lost").unwrap();
    assert!(!lost.is_valid(Instant::now()));
    assert!(kept.is_valid(Instant::now()));
}

#[tokio::test]
async fn logging_in_again_gives_the_same_pass() {
    let server = Server::start().await;
    let (mut phone, first) = Phone::paired(&server, "Mine").await;
    let second = phone.log_in(&server).await.session().unwrap();
    assert!(pass(&server, &first).is_same_as(&pass(&server, &second)));
}

#[tokio::test]
async fn a_pass_ends_with_the_session_that_it_came_from() {
    let server = Server::start().await;
    let (mut phone, early) = Phone::paired(&server, "Mine").await;
    server.wait(HOUR * 23);
    let late = phone.log_in(&server).await.session().unwrap();
    let (early, late) = (pass(&server, &early), pass(&server, &late));
    let now = Instant::now();
    assert!(early.is_valid(now + HOUR - HOUR / 60));
    assert!(!early.is_valid(now + HOUR + HOUR / 60));
    assert!(late.is_valid(now + HOUR * 23));
}

#[tokio::test]
async fn a_login_attempt_can_be_finished_only_once() {
    let server = Server::start().await;
    let (mut phone, _) = Phone::paired(&server, "Mine").await;
    let start = start_login(&server).await;
    let credential = phone.use_passkey(start["options"].clone()).await;
    let finish = || finish_login(&server, &start["id"], &credential);
    assert_eq!(finish().await.code, StatusCode::NO_CONTENT);
    assert_eq!(finish().await.code, StatusCode::GONE);
}

#[tokio::test]
async fn unknown_and_expired_login_attempts_are_gone() {
    let server = Server::start().await;
    let (mut phone, _) = Phone::paired(&server, "Mine").await;
    let start = start_login(&server).await;
    let credential = phone.use_passkey(start["options"].clone()).await;
    let unknown = finish_login(&server, &json!("unknown"), &credential).await;
    assert_eq!(unknown.code, StatusCode::GONE);
    server.wait(Duration::from_secs(5 * 60));
    let expired = finish_login(&server, &start["id"], &credential).await;
    assert_eq!(expired.code, StatusCode::GONE);
}

#[tokio::test]
async fn a_passkey_does_not_answer_another_attempt() {
    let server = Server::start().await;
    let (mut phone, _) = Phone::paired(&server, "Mine").await;
    let (one, two) = (start_login(&server).await, start_login(&server).await);
    let credential = phone.use_passkey(one["options"].clone()).await;
    let response = finish_login(&server, &two["id"], &credential).await;
    assert_eq!(response.code, StatusCode::UNAUTHORIZED);
    assert_eq!(response.session(), None);
}

#[tokio::test]
async fn only_one_of_two_phones_racing_with_the_same_code_gets_in() {
    for _ in 0..20 {
        let server = Server::start().await;
        let code = server.access.new_pairing_code();
        let start = json!({ "code": code, "name": "Mine" });
        let options = server.post_json("/api/pairing/start", &start).await.json();
        let finish = async || {
            let credential = Phone::new().create_passkey(options.clone()).await;
            let body = json!({ "code": code, "credential": credential });
            server.post_json("/api/pairing/finish", &body).await.code
        };
        let (one, two) = tokio::join!(finish(), finish());
        let mut results = [one, two];
        results.sort();
        assert_eq!(results, [StatusCode::NO_CONTENT, StatusCode::FORBIDDEN]);
        assert_eq!(server.access.phones().len(), 1);
    }
}

#[tokio::test]
async fn trying_a_code_again_replaces_the_passkey_on_the_phone() {
    let server = Server::start().await;
    let user = async |code: &str| {
        let body = json!({ "code": code, "name": "Mine" });
        let options = server.post_json("/api/pairing/start", &body).await.json();
        options["publicKey"]["user"]["id"].clone()
    };
    let code = server.access.new_pairing_code();
    let first = user(&code).await;
    assert!(first.is_string());
    assert_eq!(user(&code).await, first);
    assert_ne!(user(&server.access.new_pairing_code()).await, first);
}

#[tokio::test]
async fn large_requests_are_refused_everywhere() {
    let server = Server::start().await;
    let (_, session) = Phone::paired(&server, "Mine").await;
    let large = "x".repeat(40 * 1024);
    for path in [
        "/api/pairing/start",
        "/api/pairing/finish",
        "/api/login/finish",
    ] {
        let response = server.post_json(path, &json!({ "code": large })).await;
        assert_eq!(response.code, StatusCode::PAYLOAD_TOO_LARGE, "{path}");
    }
    let sdp = "application/sdp";
    let response = server.post_offer(Some(&session), sdp, &large).await;
    assert_eq!(response.code, StatusCode::PAYLOAD_TOO_LARGE);
    let response = server.post_offer(None, "text/plain", &large).await;
    assert_eq!(response.code, StatusCode::UNAUTHORIZED, "checked first");
}

#[tokio::test]
async fn damaged_data_stops_the_service_instead_of_forgetting_phones() {
    let server = Server::start().await;
    Phone::paired(&server, "Mine").await;
    let file = data(&server).join("phones.json");
    let saved = fs::read(&file).unwrap();
    fs::write(&file, &saved[..saved.len() / 2]).unwrap();
    let clock = Arc::new(kittycam::access::Moment::now);
    let error = Access::open(&data(&server), &ORIGIN.parse().unwrap(), clock).err();
    let message = error.expect("the file is damaged").to_string();
    assert!(message.contains("phones.json"), "{message}");
}

#[tokio::test]
async fn strangers_cannot_push_out_the_login_of_the_owner() {
    let server = Server::start().await;
    let (mut phone, _) = Phone::paired(&server, "Mine").await;
    let start = start_login_from(&server, "192.0.2.1:5000").await;
    for port in 1..=1500 {
        start_login_from(&server, &format!("203.0.113.9:{port}")).await;
        // One home gets a whole /64 to choose addresses from.
        start_login_from(&server, &format!("[2001:db8::{port}]:5000")).await;
    }
    let credential = phone.use_passkey(start["options"].clone()).await;
    let response = finish_login(&server, &start["id"], &credential).await;
    assert_eq!(response.code, StatusCode::NO_CONTENT);
}

#[tokio::test]
async fn names_cannot_hide_or_reorder_letters() {
    let server = Server::start().await;
    let code = server.access.new_pairing_code();
    for name in ["Mi\u{200b}ne", "\u{202e}eniM", "Mine\u{feff}"] {
        let response = Phone::new().pair(&server, &code, name).await;
        assert_eq!(response.code, StatusCode::BAD_REQUEST, "{name:?}");
    }
}

#[tokio::test]
async fn only_the_newest_logins_of_a_phone_are_kept() {
    let server = Server::start().await;
    let (mut phone, first) = Phone::paired(&server, "Mine").await;
    let mut sessions = vec![first];
    for _ in 0..4 {
        sessions.push(phone.log_in(&server).await.session().unwrap());
    }
    let oldest = server.watch(Some(&sessions[0])).await;
    assert_eq!(oldest.code, StatusCode::UNAUTHORIZED);
    for session in &sessions[1..] {
        assert_eq!(server.watch(Some(session)).await.code, StatusCode::CREATED);
    }
}

/// Makes the browser agree to use a passkey without Face ID, which only the server can then refuse.
fn without_verification(mut options: Value) -> Value {
    let wanted = match options["publicKey"].get_mut("authenticatorSelection") {
        Some(pairing) => pairing,
        None => &mut options["publicKey"],
    };
    wanted["userVerification"] = json!("discouraged");
    options
}

#[tokio::test]
async fn pairing_needs_face_id() {
    for (has_face_id, expected) in [
        (false, StatusCode::FORBIDDEN),
        (true, StatusCode::NO_CONTENT),
    ] {
        let server = Server::start().await;
        let mut phone = Phone::new();
        phone.has_face_id = has_face_id;
        let code = server.access.new_pairing_code();
        let start = json!({ "code": code, "name": "Mine" });
        let options = server.post_json("/api/pairing/start", &start).await.json();
        let credential = phone.create_passkey(without_verification(options)).await;
        let finish = json!({ "code": code, "credential": credential });
        let response = server.post_json("/api/pairing/finish", &finish).await;
        assert_eq!(response.code, expected);
    }
}

#[tokio::test]
async fn login_needs_face_id() {
    let server = Server::start().await;
    let (mut phone, _) = Phone::paired(&server, "Mine").await;
    for (has_face_id, expected) in [
        (false, StatusCode::UNAUTHORIZED),
        (true, StatusCode::NO_CONTENT),
    ] {
        phone.has_face_id = has_face_id;
        let start = start_login(&server).await;
        let options = without_verification(start["options"].clone());
        let credential = phone.use_passkey(options).await;
        let response = finish_login(&server, &start["id"], &credential).await;
        assert_eq!(response.code, expected);
    }
}

#[tokio::test]
async fn a_passkey_cannot_log_in_as_another_phone() {
    let server = Server::start().await;
    let (mut mine, _) = Phone::paired(&server, "Mine").await;
    let (mut other, _) = Phone::paired(&server, "Other").await;
    let start = start_login(&server).await;
    let other = other.use_passkey(start["options"].clone()).await;
    for stolen in [&["userHandle"][..], &["userHandle", "id", "rawId"]] {
        let start = start_login(&server).await;
        let mut credential = mine.use_passkey(start["options"].clone()).await;
        for part in stolen {
            if *part == "userHandle" {
                assert_ne!(credential["response"][part], other["response"][part]);
                credential["response"][part] = other["response"][part].clone();
            } else {
                credential[part] = other[part].clone();
            }
        }
        let response = finish_login(&server, &start["id"], &credential).await;
        assert_eq!(response.code, StatusCode::UNAUTHORIZED, "{stolen:?}");
    }
}

/// Sends JSON from an address on the internet.
async fn post_from(server: &Server, address: &str, path: &str, body: &Value) -> Response {
    let address: SocketAddr = address.parse().unwrap();
    let request = Request::post(path)
        .header("content-type", "application/json")
        .extension(ConnectInfo(address));
    server
        .send(request.body(Body::from(body.to_string())).unwrap())
        .await
}

#[tokio::test]
async fn the_log_tells_who_got_in_and_who_was_refused() {
    let (server, elsewhere) = (Server::start().await, Server::start().await);
    let (mut owner, session) = Phone::paired(&server, "Mine").await;
    let (mut stranger, _) = Phone::paired(&elsewhere, "Strange").await;
    for (phone, address) in [
        (&mut owner, "192.0.2.1:5000"),
        (&mut stranger, "[2001:db8::7]:5000"),
    ] {
        let start = start_login(&server).await;
        let credential = phone.use_passkey(start["options"].clone()).await;
        let body = json!({ "id": start["id"], "credential": credential });
        post_from(&server, address, "/api/login/finish", &body).await;
        post_from(&server, address, "/api/login/finish", &body).await;
    }
    let guess = json!({ "code": "a guess", "name": "Strange" });
    post_from(&server, "203.0.113.9:5000", "/api/pairing/start", &guess).await;

    let log = server.log.lock().unwrap();
    assert_eq!(
        *log,
        [
            "\"Mine\" was paired, from an unknown address",
            "\"Mine\" logged in, from 192.0.2.1",
            "refused a login that was unknown or too late, from 192.0.2.1",
            "refused a login, from 2001:db8::/64",
            "refused a login that was unknown or too late, from 2001:db8::/64",
            "refused to pair a phone, from 203.0.113.9",
        ]
    );
    let token = session.split('=').nth(1).unwrap();
    assert!(!log.concat().contains(token));
}
