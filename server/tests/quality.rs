mod support;

use axum::{
    body::Body,
    http::{Method, Request, StatusCode},
};
use serde_json::{Value, json};
use support::{Phone, Pi, Response};

async fn quality(pi: &Pi, method: Method, session: Option<&str>, body: &Value) -> Response {
    let mut request = Request::builder()
        .method(method)
        .uri("/api/quality")
        .header("content-type", "application/json");
    if let Some(session) = session {
        request = request.header("cookie", session);
    }
    pi.send(request.body(Body::from(body.to_string())).unwrap())
        .await
}

#[tokio::test]
async fn quality_starts_high_and_can_be_changed() {
    let pi = Pi::start().await;
    let (_, session) = Phone::paired(&pi, "My iPhone").await;
    let session = Some(session.as_str());

    let before = quality(&pi, Method::GET, session, &Value::Null).await;
    assert_eq!(before.code, StatusCode::OK);
    let example = include_str!("../../api/examples/quality.json");
    assert_eq!(
        before.json(),
        serde_json::from_str::<Value>(example).unwrap()
    );

    let low = json!({ "quality": "low" });
    let changed = quality(&pi, Method::PUT, session, &low).await;
    assert_eq!(changed.code, StatusCode::NO_CONTENT);
    let after = quality(&pi, Method::GET, session, &Value::Null).await;
    assert_eq!(after.json(), low);
}

#[tokio::test]
async fn only_known_qualities_are_accepted() {
    let pi = Pi::start().await;
    let (_, session) = Phone::paired(&pi, "My iPhone").await;
    let odd = json!({ "quality": "huge; rm -rf /" });
    let response = quality(&pi, Method::PUT, Some(&session), &odd).await;
    assert_eq!(response.code, StatusCode::UNPROCESSABLE_ENTITY);
}

#[tokio::test]
async fn strangers_cannot_see_or_change_the_quality() {
    let pi = Pi::start().await;
    for method in [Method::GET, Method::PUT] {
        let body = json!({ "quality": "low" });
        let response = quality(&pi, method, None, &body).await;
        assert_eq!(response.code, StatusCode::UNAUTHORIZED);
    }
}
