//! Turning the camera off and on from a phone.

mod support;

use std::{convert::Infallible, fs};

use axum::{
    body::Body,
    http::{Method, Request, StatusCode},
};
use futures_util::stream;
use serde_json::{Value, json};
use support::{Phone, Server};

const OFF: &str = include_str!("../../api/examples/camera.json");

async fn put(server: &Server, session: Option<&str>, body: &Value) -> StatusCode {
    let path = "/api/camera";
    server
        .send_json(Method::PUT, path, session, body)
        .await
        .code
}

async fn turn(server: &Server, session: &str, on: bool) -> StatusCode {
    put(server, Some(session), &json!({ "on": on })).await
}

async fn watch(server: &Server, session: &str) -> StatusCode {
    server.watch(Some(session)).await.code
}

#[tokio::test]
async fn a_phone_turns_the_camera_off_and_on_again_for_everybody() {
    let server = Server::start().await;
    let (_, mine) = Phone::paired(&server, "My iPhone").await;
    let (_, other) = Phone::paired(&server, "Another").await;
    assert_eq!(watch(&server, &other).await, StatusCode::CREATED);

    let off: Value = serde_json::from_str(OFF).unwrap();
    assert_eq!(off, json!({ "on": false }));
    assert_eq!(
        put(&server, Some(&mine), &off).await,
        StatusCode::NO_CONTENT
    );

    assert_eq!(watch(&server, &mine).await, StatusCode::CONFLICT);
    assert_eq!(watch(&server, &other).await, StatusCode::CONFLICT);

    assert_eq!(turn(&server, &other, true).await, StatusCode::NO_CONTENT);
    assert_eq!(watch(&server, &mine).await, StatusCode::CREATED);
}

#[tokio::test]
async fn only_a_logged_in_phone_learns_of_the_switch_or_uses_it() {
    let server = Server::start().await;
    let (_, session) = Phone::paired(&server, "My iPhone").await;
    for on in [false, true] {
        let refused = put(&server, None, &json!({ "on": on })).await;
        assert_eq!(refused, StatusCode::UNAUTHORIZED);
    }
    assert_eq!(watch(&server, &session).await, StatusCode::CREATED);

    assert_eq!(turn(&server, &session, false).await, StatusCode::NO_CONTENT);
    let stranger = server.watch(None).await.code;
    assert_eq!(stranger, StatusCode::UNAUTHORIZED);
    let nonsense = put(&server, Some(&session), &json!({ "on": "yes" })).await;
    assert_eq!(nonsense, StatusCode::UNPROCESSABLE_ENTITY);
}

#[tokio::test]
async fn it_stays_off_after_a_restart() {
    let server = Server::start().await;
    let (mut phone, session) = Phone::paired(&server, "My iPhone").await;
    assert_eq!(turn(&server, &session, false).await, StatusCode::NO_CONTENT);

    let server = server.restart().await;

    let session = phone.log_in(&server).await.session().unwrap();
    assert_eq!(watch(&server, &session).await, StatusCode::CONFLICT);
}

#[tokio::test]
async fn the_log_tells_of_each_change_once_and_who_made_it() {
    let server = Server::start().await;
    let (_, session) = Phone::paired(&server, "My iPhone").await;
    server.log.lock().unwrap().clear();

    for on in [true, false, false, true, true] {
        assert_eq!(turn(&server, &session, on).await, StatusCode::NO_CONTENT);
    }

    let lines = server.log.lock().unwrap().clone();
    assert_eq!(
        lines,
        [
            r#""My iPhone" turned the camera off"#,
            r#""My iPhone" turned the camera on"#,
        ]
    );
}

#[tokio::test]
async fn a_switch_that_cannot_be_saved_errs_on_the_side_of_privacy() {
    let server = Server::start().await;
    let (_, session) = Phone::paired(&server, "My iPhone").await;
    let data = server.data_dir.path().join("data");
    // Nothing can be written in place of a directory, not even by root.
    fs::create_dir(data.join("camera-off.new")).unwrap();

    let failed = turn(&server, &session, false).await;

    assert_eq!(failed, StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(watch(&server, &session).await, StatusCode::CONFLICT);

    // Nor can a directory be removed as a file.
    fs::create_dir(data.join("camera-off")).unwrap();
    let failed = turn(&server, &session, true).await;
    assert_eq!(failed, StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(watch(&server, &session).await, StatusCode::CONFLICT);
}

#[tokio::test]
async fn a_phone_that_is_revoked_while_it_asks_changes_nothing() {
    let server = Server::start().await;
    let (_, mine) = Phone::paired(&server, "Mine").await;
    let (_, lost) = Phone::paired(&server, "Lost").await;
    assert_eq!(turn(&server, &mine, false).await, StatusCode::NO_CONTENT);
    // The rest of the request arrives only after the phone has been locked out.
    let access = server.access.clone();
    let body = Body::from_stream(stream::once(async move {
        access.revoke("Lost").unwrap();
        Ok::<_, Infallible>(r#"{"on":true}"#)
    }));
    let request = Request::put("/api/camera")
        .header("cookie", lost)
        .header("content-type", "application/json");

    let answer = server.send(request.body(body).unwrap()).await;

    assert_eq!(answer.code, StatusCode::UNAUTHORIZED);
    assert_eq!(watch(&server, &mine).await, StatusCode::CONFLICT);
}
