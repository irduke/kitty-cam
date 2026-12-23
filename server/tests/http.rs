use axum::{
    body::{Body, to_bytes},
    http::{HeaderMap, Request, StatusCode},
};
use kittycam::{Asset, router};
use serde_json::Value;
use tower::ServiceExt;

fn fake_asset(path: &str) -> Option<Asset> {
    (path == "index.html").then(|| Asset {
        content_type: "text/html".into(),
        bytes: b"<h1>kitty</h1>".to_vec(),
    })
}

async fn send(method: &str, path: &str) -> (StatusCode, HeaderMap, Vec<u8>) {
    let request = Request::builder()
        .method(method)
        .uri(path)
        .body(Body::empty())
        .unwrap();
    let response = router(fake_asset).oneshot(request).await.unwrap();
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
