mod support;

use axum::{
    body::Body,
    http::{Request, StatusCode},
};
use serde_json::Value;
use support::{OFFER, Phone, Server};

#[tokio::test]
async fn status_matches_the_shared_contract_example() {
    let response = Server::start().await.get("/api/status").await;

    assert_eq!(response.code, StatusCode::OK);
    assert_eq!(response.headers["content-type"], "application/json");
    assert_eq!(response.headers["cache-control"], "no-store");
    let want: Value = serde_json::from_str(include_str!("../../api/examples/status.json")).unwrap();
    assert_eq!(response.json(), want);
}

#[tokio::test]
async fn status_is_read_only() {
    let request = Request::post("/api/status").body(Body::empty()).unwrap();
    let response = Server::start().await.send(request).await;
    assert_eq!(response.code, StatusCode::METHOD_NOT_ALLOWED);
}

#[tokio::test]
async fn serves_the_web_app_at_the_root() {
    let response = Server::start().await.get("/").await;
    assert_eq!(response.code, StatusCode::OK);
    assert_eq!(response.headers["content-type"], "text/html");
    assert_eq!(response.body, b"<h1>kitty</h1>");
}

#[tokio::test]
async fn unknown_paths_are_not_found() {
    let server = Server::start().await;
    for path in ["/api/nope", "/nope.js"] {
        assert_eq!(server.get(path).await.code, StatusCode::NOT_FOUND, "{path}");
    }
}

#[tokio::test]
async fn a_valid_offer_gets_an_sdp_answer() {
    let server = Server::start().await;
    let (_, session) = Phone::paired(&server, "My iPhone").await;
    let response = server.watch(Some(&session)).await;
    assert_eq!(response.code, StatusCode::CREATED);
    assert_eq!(response.headers["content-type"], "application/sdp");
    assert!(response.body.starts_with(b"v=0"));
}

#[tokio::test]
async fn an_unusable_offer_is_a_bad_request() {
    let server = Server::start().await;
    let (_, session) = Phone::paired(&server, "My iPhone").await;
    let response = server
        .post_offer(Some(&session), "application/sdp", "not sdp")
        .await;
    assert_eq!(response.code, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn an_offer_must_be_labelled_as_sdp() {
    let server = Server::start().await;
    let (_, session) = Phone::paired(&server, "My iPhone").await;
    let response = server.post_offer(Some(&session), "text/plain", OFFER).await;
    assert_eq!(response.code, StatusCode::UNSUPPORTED_MEDIA_TYPE);
}

#[tokio::test]
async fn a_phone_may_ask_for_either_quality_and_no_other() {
    let server = Server::start().await;
    let (_, session) = Phone::paired(&server, "My iPhone").await;
    for (quality, logged_in) in [
        ("high", StatusCode::CREATED),
        ("low", StatusCode::CREATED),
        ("huge", StatusCode::BAD_REQUEST),
        ("", StatusCode::BAD_REQUEST),
    ] {
        let path = format!("/api/stream?quality={quality}");
        for (session, expected) in [
            (Some(session.as_str()), logged_in),
            (None, StatusCode::UNAUTHORIZED),
        ] {
            let response = server
                .post_offer_to(&path, session, "application/sdp", OFFER)
                .await;
            assert_eq!(response.code, expected, "{quality:?}");
        }
    }
}
