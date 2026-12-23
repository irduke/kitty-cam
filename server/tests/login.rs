mod support;

use std::time::Duration;

use axum::http::StatusCode;
use kittycam::access::NoSuchPhone;
use serde_json::json;
use support::{Phone, Pi};

const HOUR: Duration = Duration::from_secs(60 * 60);

#[tokio::test]
async fn nobody_watches_without_a_session() {
    let pi = Pi::start().await;
    let (_, session) = Phone::paired(&pi, "My iPhone").await;
    let name = session.split('=').next().unwrap();
    let forged = format!("{name}=forged");
    let empty = format!("{name}=");
    for session in [None, Some(forged.as_str()), Some(empty.as_str())] {
        assert_eq!(pi.watch(session).await.code, StatusCode::UNAUTHORIZED);
        let probe = pi.post_offer(session, "text/plain", "not sdp").await;
        assert_eq!(probe.code, StatusCode::UNAUTHORIZED, "login comes first");
    }
}

#[tokio::test]
async fn a_paired_phone_logs_in() {
    let pi = Pi::start().await;
    let (mut phone, first) = Phone::paired(&pi, "My iPhone").await;
    let response = phone.log_in(&pi).await;
    assert_eq!(response.code, StatusCode::NO_CONTENT);
    let second = response.session().unwrap();
    assert_ne!(first, second);
    assert_eq!(pi.watch(Some(&second)).await.code, StatusCode::CREATED);
}

#[tokio::test]
async fn the_session_cookie_is_locked_down() {
    let pi = Pi::start().await;
    let (mut phone, _) = Phone::paired(&pi, "My iPhone").await;
    let response = phone.log_in(&pi).await;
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
    let pi = Pi::start().await;
    let (mut phone, session) = Phone::paired(&pi, "My iPhone").await;
    pi.wait(HOUR * 23);
    assert_eq!(pi.watch(Some(&session)).await.code, StatusCode::CREATED);
    pi.wait(HOUR);
    assert_eq!(
        pi.watch(Some(&session)).await.code,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(phone.log_in(&pi).await.code, StatusCode::NO_CONTENT);
}

#[tokio::test]
async fn login_does_not_reveal_who_is_paired() {
    let pi = Pi::start().await;
    let nobody = pi.post_json("/api/login/start", &json!({})).await;
    Phone::paired(&pi, "My iPhone").await;
    let somebody = pi.post_json("/api/login/start", &json!({})).await;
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
    let (pi, other) = (Pi::start().await, Pi::start().await);
    let (mut phone, _) = Phone::paired(&other, "My iPhone").await;
    let response = phone.log_in(&pi).await;
    assert_eq!(response.code, StatusCode::UNAUTHORIZED);
    assert_eq!(response.session(), None);
}

#[tokio::test]
async fn a_revoked_phone_is_locked_out_for_good() {
    let pi = Pi::start().await;
    let (mut lost, lost_session) = Phone::paired(&pi, "Lost").await;
    let (_, kept_session) = Phone::paired(&pi, "Kept").await;

    assert_eq!(pi.access.revoke("Lost"), Ok(()));
    assert_eq!(pi.access.revoke("Lost"), Err(NoSuchPhone));

    let pi = pi.restart().await;
    assert_eq!(pi.access.phones(), ["Kept"]);
    let watch = pi.watch(Some(&lost_session)).await;
    assert_eq!(watch.code, StatusCode::UNAUTHORIZED);
    assert_eq!(lost.log_in(&pi).await.code, StatusCode::UNAUTHORIZED);
    assert_eq!(
        pi.watch(Some(&kept_session)).await.code,
        StatusCode::CREATED
    );
}
