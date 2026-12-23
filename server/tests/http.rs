use axum::{
    body::{Body, to_bytes},
    http::{HeaderMap, Request, StatusCode},
};
use kittycam::{Asset, router, test_pattern::TestPattern, viewers::Viewers};
use serde_json::Value;
use std::sync::Arc;
use tower::ServiceExt;

const OFFER: &str = include_str!("../../api/examples/offer.sdp");

fn fake_asset(path: &str) -> Option<Asset> {
    (path == "index.html").then(|| Asset {
        content_type: "text/html".into(),
        bytes: b"<h1>kitty</h1>".to_vec(),
    })
}

async fn send(method: &str, path: &str) -> (StatusCode, HeaderMap, Vec<u8>) {
    let request = Request::builder().method(method).uri(path);
    send_request(request.body(Body::empty()).unwrap()).await
}

async fn post_offer(content_type: &str, offer: &'static str) -> (StatusCode, HeaderMap, Vec<u8>) {
    let request = Request::post("/api/stream").header("content-type", content_type);
    send_request(request.body(Body::from(offer)).unwrap()).await
}

async fn send_request(request: Request<Body>) -> (StatusCode, HeaderMap, Vec<u8>) {
    let camera = Arc::new(TestPattern::start());
    let viewers = Viewers::bind("127.0.0.1:0".parse().unwrap(), camera)
        .await
        .unwrap();
    let response = router(fake_asset, viewers).oneshot(request).await.unwrap();
    let (parts, body) = response.into_parts();
    let bytes = to_bytes(body, usize::MAX).await.unwrap();
    (parts.status, parts.headers, bytes.to_vec())
}

#[tokio::test]
async fn status_matches_the_shared_contract_example() {
    let (code, headers, body) = send("GET", "/api/status").await;

    assert_eq!(code, StatusCode::OK);
    assert_eq!(headers["content-type"], "application/json");
    assert_eq!(headers["cache-control"], "no-store");
    let want: Value = serde_json::from_str(include_str!("../../api/examples/status.json")).unwrap();
    assert_eq!(serde_json::from_slice::<Value>(&body).unwrap(), want);
}

#[tokio::test]
async fn status_is_read_only() {
    let (code, _, _) = send("POST", "/api/status").await;
    assert_eq!(code, StatusCode::METHOD_NOT_ALLOWED);
}

#[tokio::test]
async fn serves_the_web_app_at_the_root() {
    let (code, headers, body) = send("GET", "/").await;
    assert_eq!(code, StatusCode::OK);
    assert_eq!(headers["content-type"], "text/html");
    assert_eq!(body, b"<h1>kitty</h1>");
}

#[tokio::test]
async fn unknown_paths_are_not_found() {
    for path in ["/api/nope", "/nope.js"] {
        let (code, _, _) = send("GET", path).await;
        assert_eq!(code, StatusCode::NOT_FOUND, "{path}");
    }
}

#[tokio::test]
async fn a_valid_offer_gets_an_sdp_answer() {
    let (code, headers, body) = post_offer("application/sdp", OFFER).await;
    assert_eq!(code, StatusCode::CREATED);
    assert_eq!(headers["content-type"], "application/sdp");
    assert!(body.starts_with(b"v=0"));
}

#[tokio::test]
async fn an_unusable_offer_is_a_bad_request() {
    let (code, _, _) = post_offer("application/sdp", "not sdp").await;
    assert_eq!(code, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn an_offer_must_be_labelled_as_sdp() {
    let (code, _, _) = post_offer("text/plain", OFFER).await;
    assert_eq!(code, StatusCode::UNSUPPORTED_MEDIA_TYPE);
}
