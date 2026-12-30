//! What each user may send, and learns about it.

mod support;

use std::time::Duration;

use axum::http::{Method, StatusCode};
use kittycam::notify_command::{Desk, Request};
use support::{
    Phone, Server,
    push_service::{Answer, Browser, PushService},
};
use tokio::time::{advance, pause};

const ROOT: u32 = 0;
const CLAUDE: u32 = 1000;
const SOMEONE_ELSE: u32 = 1001;

fn cat_spotted() -> Request {
    Request {
        title: "Cat spotted".into(),
        body: String::new(),
        silent: false,
    }
}

#[tokio::test]
async fn everybody_but_root_shares_a_limit() {
    let server = Server::start().await;
    let desk = Desk::new(server.notifier.clone());
    let send = |uid| desk.answer(uid, cat_spotted());
    let wait = async |time| {
        server.wait(time);
        advance(time).await;
    };
    pause();
    for _ in 0..20 {
        assert!(send(ROOT).await.is_ok());
    }
    for uid in [CLAUDE, SOMEONE_ELSE].repeat(5) {
        assert!(send(uid).await.is_ok());
    }
    assert!(send(CLAUDE).await.is_err());
    assert!(send(SOMEONE_ELSE).await.is_err());
    assert!(send(ROOT).await.is_ok());

    wait(Duration::from_secs(2 * 60)).await;
    assert!(send(CLAUDE).await.is_err());
    wait(Duration::from_secs(61)).await;
    assert!(send(CLAUDE).await.is_ok(), "one more after three minutes");
    assert!(send(CLAUDE).await.is_err());
}

#[tokio::test]
async fn only_root_learns_about_each_phone() {
    let server = Server::start().await;
    let (good, bad) = (PushService::start().await, PushService::start().await);
    let refusal = r#"{"reason":"BadJwtToken"}"#;
    bad.answers(Answer::Status(StatusCode::FORBIDDEN, refusal));
    for (name, service) in [("Mine", &good), ("Old iPhone", &bad)] {
        let (_, session) = Phone::paired(&server, name).await;
        let subscription = Browser::new().subscription(&service.endpoint("phone"));
        let path = "/api/notifications/subscription";
        let put = server.send_json(Method::PUT, path, Some(&session), &subscription);
        assert_eq!(put.await.code, StatusCode::NO_CONTENT);
    }
    let desk = Desk::new(server.notifier.clone());

    let answer = desk.answer(ROOT, cat_spotted()).await.unwrap();
    for detail in ["Mine", "Old iPhone", "BadJwtToken"] {
        assert!(answer.contains(detail), "{detail} in {answer}");
    }
    let answer = desk.answer(CLAUDE, cat_spotted()).await.unwrap();
    assert!(answer.contains("1 of 2 phones"), "{answer}");
    for secret in ["Mine", "Old iPhone", "127.0.0.1"] {
        assert!(!answer.contains(secret), "{secret} in {answer}");
    }
}

#[tokio::test]
async fn text_that_cannot_be_shown_is_refused() {
    let server = Server::start().await;
    let desk = Desk::new(server.notifier.clone());
    let send = |title: &str, body: &str| {
        let (title, body) = (title.to_owned(), body.to_owned());
        let silent = false;
        desk.answer(
            ROOT,
            Request {
                title,
                body,
                silent,
            },
        )
    };
    let longest = send(&"🐈".repeat(60), &"🐈".repeat(200)).await;
    assert!(longest.is_ok(), "{longest:?}");
    for (title, body) in [
        ("", "In the kitchen"),
        (" ", "In the kitchen"),
        (&"x".repeat(61), ""),
        ("Cat spotted", &"x".repeat(201)),
        ("Cat spotted\nroot sent", ""),
        ("\u{1b}[2J", ""),
        ("Cat spotted", "a\u{9b}2J"),
    ] {
        assert!(send(title, body).await.is_err(), "{title:?} {body:?}");
    }
}
