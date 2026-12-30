mod support;

use std::time::Duration;

use axum::http::StatusCode;
use kittycam::access::NoSuchPhone;
use serde_json::json;
use support::{Phone, Server};

const HOUR: Duration = Duration::from_secs(60 * 60);

#[tokio::test]
async fn nobody_watches_without_a_session() {
    let server = Server::start().await;
    let (_, session) = Phone::paired(&server, "My iPhone").await;
    let name = session.split('=').next().unwrap();
    let forged = format!("{name}=forged");
    let empty = format!("{name}=");
    for session in [None, Some(forged.as_str()), Some(empty.as_str())] {
        assert_eq!(server.watch(session).await.code, StatusCode::UNAUTHORIZED);
        let probe = server.post_offer(session, "text/plain", "not sdp").await;
        assert_eq!(probe.code, StatusCode::UNAUTHORIZED, "login comes first");
    }
}

#[tokio::test]
async fn a_paired_phone_logs_in() {
    let server = Server::start().await;
    let (mut phone, first) = Phone::paired(&server, "My iPhone").await;
    let response = phone.log_in(&server).await;
    assert_eq!(response.code, StatusCode::NO_CONTENT);
    let second = response.session().unwrap();
    assert_ne!(first, second);
    assert_eq!(server.watch(Some(&second)).await.code, StatusCode::CREATED);
}

#[tokio::test]
async fn the_session_cookie_is_locked_down() {
    let server = Server::start().await;
    let (mut phone, _) = Phone::paired(&server, "My iPhone").await;
    let response = phone.log_in(&server).await;
    let cookie = response.headers["set-cookie"].to_str().unwrap();
    assert!(cookie.starts_with("__Host-"), "{cookie}");
    let attributes: Vec<_> = cookie.split("; ").skip(1).collect();
    for wanted in [
        "HttpOnly",
        "Secure",
        "SameSite=Strict",
        "Path=/",
        "Max-Age=86400",
    ] {
        assert!(attributes.contains(&wanted), "{wanted} in {cookie}");
    }
}

#[tokio::test]
async fn a_login_lasts_a_day() {
    let server = Server::start().await;
    let (mut phone, session) = Phone::paired(&server, "My iPhone").await;
    server.wait(HOUR * 23);
    assert_eq!(server.watch(Some(&session)).await.code, StatusCode::CREATED);
    server.wait(HOUR);
    assert_eq!(
        server.watch(Some(&session)).await.code,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(phone.log_in(&server).await.code, StatusCode::NO_CONTENT);
}

#[tokio::test]
async fn login_does_not_reveal_who_is_paired() {
    let server = Server::start().await;
    let nobody = server.post_json("/api/login/start", &json!({})).await;
    Phone::paired(&server, "My iPhone").await;
    let somebody = server.post_json("/api/login/start", &json!({})).await;
    for response in [nobody, somebody] {
        assert_eq!(response.code, StatusCode::OK);
        let body = response.json();
        assert!(body["id"].is_string());
        let options = &body["options"]["publicKey"];
        assert_eq!(options["userVerification"], "required");
        assert!(
            options["allowCredentials"]
                .as_array()
                .is_none_or(Vec::is_empty)
        );
    }
}

#[tokio::test]
async fn a_phone_paired_elsewhere_cannot_log_in() {
    let (server, other) = (Server::start().await, Server::start().await);
    let (mut phone, _) = Phone::paired(&other, "My iPhone").await;
    let response = phone.log_in(&server).await;
    assert_eq!(response.code, StatusCode::UNAUTHORIZED);
    assert_eq!(response.session(), None);
}

#[tokio::test]
async fn a_revoked_phone_is_locked_out_for_good() {
    let server = Server::start().await;
    let (mut lost, lost_session) = Phone::paired(&server, "Lost").await;
    let (_, kept_session) = Phone::paired(&server, "Kept").await;

    assert_eq!(server.access.revoke("Lost"), Ok(()));
    assert_eq!(server.access.revoke("Lost"), Err(NoSuchPhone));

    let server = server.restart().await;
    assert_eq!(server.access.phones(), ["Kept"]);
    let watch = server.watch(Some(&lost_session)).await;
    assert_eq!(watch.code, StatusCode::UNAUTHORIZED);
    assert_eq!(lost.log_in(&server).await.code, StatusCode::UNAUTHORIZED);
    assert_eq!(
        server.watch(Some(&kept_session)).await.code,
        StatusCode::CREATED
    );
}
