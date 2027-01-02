//! What browsers may keep, and the headers that depend on how the app is reached.

mod support;

use std::sync::Arc;

use axum::{
    body::Body,
    http::{HeaderMap, Method, Request, StatusCode},
};
use kittycam::{
    Asset,
    access::{Access, Moment},
    notifications::Notifier,
    router,
    switch::Switch,
    test_pattern,
    viewers::Viewers,
};
use support::Server;
use tempfile::TempDir;
use tokio::sync::watch;
use tower::ServiceExt;

fn asset(path: &str) -> Option<Asset> {
    ["index.html", "assets/index-abc123.js", "icon.svg"]
        .contains(&path)
        .then(|| Asset {
            content_type: "text/plain".into(),
            bytes: vec![],
        })
}

async fn headers(origin: &str, method: Method, path: &str) -> HeaderMap {
    let data = TempDir::new().unwrap();
    let clock = Arc::new(Moment::now);
    let access = Access::open(data.path(), &origin.parse().unwrap(), clock).unwrap();
    let notifier = Notifier::open(data.path(), access.clone());
    let camera = Arc::new(test_pattern::start(Switch::default()));
    let address = "127.0.0.1:0".parse().unwrap();
    let (_, no_cats) = watch::channel(vec![]);
    let viewers = Viewers::bind(address, camera, no_cats).await.unwrap();
    let request = Request::builder().method(method).uri(path);
    let request = request.body(Body::empty()).unwrap();
    let response = router(asset, viewers, access, notifier, None)
        .oneshot(request)
        .await;
    response.unwrap().headers().clone()
}

async fn caching(method: Method, path: &str) -> String {
    let headers = headers("http://localhost:8080", method, path).await;
    headers["cache-control"].to_str().unwrap().to_owned()
}

#[tokio::test]
async fn hashed_files_are_kept_and_others_are_checked_every_time() {
    let hashed = caching(Method::GET, "/assets/index-abc123.js").await;
    assert_eq!(hashed, "public, max-age=31536000, immutable");
    for path in ["/", "/index.html", "/icon.svg"] {
        assert_eq!(caching(Method::GET, path).await, "no-cache", "{path}");
    }
}

#[tokio::test]
async fn nothing_else_is_kept() {
    for (method, path) in [
        (Method::GET, "/api/status"),
        (Method::GET, "/api/nope"),
        (Method::POST, "/api/login/start"),
        (Method::POST, "/api/stream"),
        (Method::DELETE, "/api/status"),
        (Method::GET, "/assets/index-old.js"),
    ] {
        assert_eq!(caching(method, path).await, "no-store", "{path}");
    }
}

#[tokio::test]
async fn browsers_are_told_to_insist_on_https_only_where_there_is_https() {
    let name = "strict-transport-security";
    let secure = headers("https://cam.example.com", Method::GET, "/").await;
    assert_eq!(secure[name], "max-age=31536000");
    let local = headers("http://localhost:8080", Method::GET, "/").await;
    assert!(!local.contains_key(name));
}

#[tokio::test]
async fn refusals_carry_the_security_headers_too() {
    let server = Server::start().await;
    for (method, path, code) in [
        (Method::POST, "/api/stream", StatusCode::UNAUTHORIZED),
        (
            Method::DELETE,
            "/api/status",
            StatusCode::METHOD_NOT_ALLOWED,
        ),
        (Method::POST, "/", StatusCode::METHOD_NOT_ALLOWED),
    ] {
        let request = Request::builder().method(method).uri(path);
        let response = server.send(request.body(Body::empty()).unwrap()).await;
        assert_eq!(response.code, code, "{path}");
        assert!(response.headers.contains_key("content-security-policy"));
    }
}
