//! The cats' visits, as the app lists them and as `kittycam wrap-up` tells of them.

mod support;

use std::{
    fs,
    time::{Duration, UNIX_EPOCH},
};

use axum::{
    body::Body,
    http::{Method, Request, StatusCode},
};
use futures_util::StreamExt;
use kittycam::wrap_up::wrap_up;
use serde_json::{Value, json};
use support::{
    ORIGIN, Phone, Server,
    push_service::{ACCEPTED, Answer, Browser, PushService},
};
use tokio::time::{advance, pause, resume, sleep, timeout};

const VISITS: &str = "/api/visits";
/// The start of the example's visit with a clip.
const FILMED: u64 = NOW - 312 * 60;
const EXAMPLE: &str = include_str!("../../api/examples/visits.json");
/// When the example's ongoing visit starts, in seconds since 1970.
const NOW: u64 = 1_798_738_920;
const MINUTE: Duration = Duration::from_secs(60);

/// How many minutes ago each visit started, and how many minutes it lasted, if that is known.
type Visits = [(u64, Option<u64>)];

/// A server at `NOW` that starts up with these visits, none of them told yet.
async fn server_with(visits: &Visits) -> Server {
    let mut server = Server::start().await;
    server.set_date(UNIX_EPOCH + Duration::from_secs(NOW));
    let visits: Vec<_> = visits
        .iter()
        .map(|&(ago, lasted)| {
            let start = NOW - ago * 60;
            let end = lasted.map(|lasted| start + lasted * 60);
            json!({ "start": start, "end": end, "told": false })
        })
        .collect();
    let file = server.data_dir.path().join("data/visits.json");
    fs::write(file, Value::from(visits).to_string()).unwrap();
    server = server.restart().await;
    server
}

/// Pairs a phone that turns its notifications on.
async fn phone_with_bell(server: &Server, name: &str, service: &PushService) -> Browser {
    let (_, session) = Phone::paired(server, name).await;
    let browser = Browser::new();
    let subscription = browser.subscription(&service.endpoint(name));
    let path = "/api/notifications/subscription";
    let put = server.send_json(Method::PUT, path, Some(&session), &subscription);
    assert_eq!(put.await.code, StatusCode::NO_CONTENT);
    browser
}

async fn run(server: &Server) -> Result<String, String> {
    wrap_up(server.history.as_ref(), &server.notifier, true).await
}

async fn get(server: &Server, session: Option<&str>) -> support::Response {
    server
        .send_json(Method::GET, VISITS, session, &json!(null))
        .await
}

/// Puts a clip of the visit that started at `start` where the service keeps them.
fn films(server: &Server, start: u64, clip: &[u8]) {
    let directory = server.data_dir.path().join("data/clips");
    fs::create_dir_all(&directory).unwrap();
    fs::write(directory.join(format!("{start}.mp4")), clip).unwrap();
}

async fn clip(server: &Server, session: Option<&str>, start: &str) -> support::Response {
    let path = format!("{VISITS}/{start}/clip");
    server
        .send_json(Method::GET, &path, session, &json!(null))
        .await
}

#[tokio::test]
async fn a_logged_in_phone_gets_the_clip_of_a_visit() {
    let server = Server::start().await;
    films(&server, NOW, b"clip");
    let (_, session) = Phone::paired(&server, "Mine").await;
    let response = clip(&server, Some(&session), &NOW.to_string()).await;
    assert_eq!(response.code, StatusCode::OK);
    assert_eq!(response.headers["content-type"], "video/mp4");
    assert_eq!(response.headers["cache-control"], "no-store");
    assert_eq!(response.body, b"clip");
}

/// So that answers that nobody reads cannot use up the memory.
#[tokio::test]
async fn a_clip_is_sent_piece_by_piece_and_in_full_also_when_it_is_deleted_meanwhile() {
    let server = Server::start().await;
    let contents: Vec<u8> = (0..=250).cycle().take(1_000_000).collect();
    films(&server, NOW, &contents);
    let (_, session) = Phone::paired(&server, "Mine").await;
    let request = Request::get(format!("{VISITS}/{NOW}/clip")).header("cookie", session);
    let response = server.respond(request.body(Body::empty()).unwrap()).await;
    assert_eq!(response.headers()["content-length"], "1000000");

    fs::remove_file(server.data_dir.path().join(format!("data/clips/{NOW}.mp4"))).unwrap();
    let mut body = response.into_body().into_data_stream();
    let mut received = vec![];
    while let Some(piece) = body.next().await {
        let piece = piece.unwrap();
        assert!(piece.len() <= 64 * 1024, "{} bytes at once", piece.len());
        received.extend_from_slice(&piece);
    }
    assert!(received == contents);
}

#[tokio::test]
async fn a_stranger_learns_nothing_about_clips() {
    let with = Server::start().await;
    films(&with, NOW, b"clip");
    for server in [with, Server::start_without_visits().await] {
        for start in [NOW.to_string(), "1".into(), "what".into()] {
            for session in [None, Some("__Host-session=guess")] {
                let response = clip(&server, session, &start).await;
                assert_eq!(response.code, StatusCode::UNAUTHORIZED, "{start}");
            }
        }
    }
}

#[tokio::test]
async fn there_is_nothing_but_clips_to_get() {
    let server = Server::start().await;
    films(&server, NOW, b"clip");
    let data = server.data_dir.path().join("data");
    fs::write(data.join("7.mp4"), "not a clip").unwrap();
    let (_, session) = Phone::paired(&server, "Mine").await;
    for start in [
        "7",
        "1",
        "what",
        "-1",
        "..%2F7",
        "%2E%2E%2F7",
        "18446744073709551616",
    ] {
        let response = clip(&server, Some(&session), start).await;
        assert_eq!(response.code, StatusCode::NOT_FOUND, "{start}");
    }
}

#[tokio::test]
async fn there_are_no_clips_without_cat_detection_all_day() {
    let server = Server::start_without_visits().await;
    films(&server, NOW, b"clip left from before");
    let (_, session) = Phone::paired(&server, "Mine").await;
    let response = clip(&server, Some(&session), &NOW.to_string()).await;
    assert_eq!(response.code, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn a_wrap_up_with_clips_opens_them_from_the_first_visit_that_it_tells_of() {
    let cases: &[(&[u64], &str, &str)] = &[
        (&[], "#visits", ""),
        // A clip of a visit that is not told of.
        (&[NOW - 5 * 24 * 60 * 60], "#visits", ""),
        (&[NOW - 30 * 60], "#clips=FIRST", " Tap to watch."),
        (
            &[NOW - 60 * 60, NOW - 30 * 60],
            "#clips=FIRST",
            " Tap to watch.",
        ),
    ];
    for &(clips, part, more) in cases {
        let server = server_with(&[(60, Some(5)), (30, Some(7))]).await;
        for &start in clips {
            films(&server, start, b"clip");
        }
        let service = PushService::start().await;
        let phone = phone_with_bell(&server, "mine", &service).await;
        run(&server).await.unwrap();
        let message = phone.read(&service.received()[0]);
        let part = part.replace("FIRST", &(NOW - 60 * 60).to_string());
        let expected = json!({
            "title": "Cat wrap-up",
            "body": format!("2 visits, the longest 7 min.{more}"),
            "navigate": format!("{ORIGIN}/{part}"),
            "silent": true,
        });
        assert_eq!(message["notification"], expected, "{clips:?}");
    }
}

#[tokio::test]
async fn a_phone_gets_the_visits_that_the_contract_shows() {
    let server = server_with(&[(1482, None), (312, Some(12))]).await;
    server.history.as_ref().unwrap().started();
    films(&server, FILMED, b"clip");
    let (_, session) = Phone::paired(&server, "Mine").await;
    let response = get(&server, Some(&session)).await;
    assert_eq!(response.code, StatusCode::OK);
    assert_eq!(response.headers["cache-control"], "no-store");
    let example: Value = serde_json::from_str(EXAMPLE).unwrap();
    assert_eq!(response.json(), example);
}

#[tokio::test]
async fn only_a_logged_in_phone_learns_about_visits_or_that_there_are_none() {
    for server in [Server::start().await, Server::start_without_visits().await] {
        assert_eq!(get(&server, None).await.code, StatusCode::UNAUTHORIZED);
        let stranger = get(&server, Some("__Host-session=guess")).await;
        assert_eq!(stranger.code, StatusCode::UNAUTHORIZED);
    }
}

#[tokio::test]
async fn there_are_no_visits_to_list_or_tell_of_without_cat_detection_all_day() {
    let server = Server::start_without_visits().await;
    let (_, session) = Phone::paired(&server, "Mine").await;
    let response = get(&server, Some(&session)).await;
    assert_eq!(response.code, StatusCode::NOT_FOUND);
    let problem = run(&server).await.unwrap_err();
    assert!(problem.contains("all day"), "{problem}");
}

#[tokio::test]
async fn the_wrap_up_counts_the_visits_and_names_the_longest() {
    let cases: &[(&Visits, &str)] = &[
        (&[(60, Some(42))], "1 visit, 42 min."),
        (&[(60, Some(0))], "1 visit, under a minute."),
        (&[(600, Some(125))], "1 visit, 2 h 5 min."),
        (&[(600, Some(120))], "1 visit, 2 h."),
        (
            &[
                (500, Some(3)),
                (400, Some(42)),
                (300, None),
                (200, Some(7)),
                (100, Some(1)),
            ],
            "5 visits, the longest 42 min.",
        ),
        (
            &[(60, Some(0)), (30, Some(0))],
            "2 visits, the longest under a minute.",
        ),
        (&[(60, None)], "1 visit."),
        (&[(90, None), (60, None), (30, None)], "3 visits."),
    ];
    for &(visits, body) in cases {
        let server = server_with(visits).await;
        let service = PushService::start().await;
        let phone = phone_with_bell(&server, "mine", &service).await;
        run(&server).await.unwrap();
        let message = phone.read(&service.received()[0]);
        let expected = json!({
            "title": "Cat wrap-up",
            "body": body,
            "navigate": format!("{ORIGIN}/#visits"),
            "silent": true,
        });
        assert_eq!(message["notification"], expected);
    }
}

#[tokio::test]
async fn a_visit_that_goes_on_counts_with_its_length_so_far() {
    let server = Server::start().await;
    server.history.as_ref().unwrap().started();
    server.wait(42 * MINUTE);
    let service = PushService::start().await;
    let phone = phone_with_bell(&server, "mine", &service).await;
    run(&server).await.unwrap();
    let message = phone.read(&service.received()[0]);
    assert_eq!(message["notification"]["body"], "1 visit, 42 min.");
}

#[tokio::test]
async fn each_visit_is_told_once_also_after_a_restart() {
    let server = server_with(&[(60, Some(5))]).await;
    let service = PushService::start().await;
    let phone = phone_with_bell(&server, "mine", &service).await;
    run(&server).await.unwrap();
    assert_eq!(service.received().len(), 1);
    let reply = run(&server).await.unwrap();
    assert!(reply.contains("No visits"), "{reply}");
    let server = server.restart().await;
    run(&server).await.unwrap();
    assert!(service.received().is_empty());

    server.history.as_ref().unwrap().started();
    run(&server).await.unwrap();
    let message = phone.read(&service.received()[0]);
    assert_eq!(message["notification"]["body"], "1 visit, under a minute.");
}

#[tokio::test]
async fn a_wrap_up_that_reaches_no_phone_is_not_counted_as_told() {
    let server = server_with(&[(60, Some(5))]).await;
    let service = PushService::start().await;
    phone_with_bell(&server, "mine", &service).await;
    service.answers(Answer::Status(StatusCode::INTERNAL_SERVER_ERROR, ""));
    let problem = run(&server).await.unwrap_err();
    assert!(problem.contains("0 of 1 phone"), "{problem}");
    service.received();
    service.answers(ACCEPTED);
    run(&server).await.unwrap();
    assert_eq!(service.received().len(), 1);
}

#[tokio::test]
async fn a_wrap_up_is_told_once_at_least_one_phone_takes_it() {
    let server = server_with(&[(60, Some(5))]).await;
    let (good, bad) = (PushService::start().await, PushService::start().await);
    bad.answers(Answer::Status(StatusCode::INTERNAL_SERVER_ERROR, ""));
    phone_with_bell(&server, "good", &good).await;
    phone_with_bell(&server, "bad", &bad).await;
    let reply = run(&server).await.unwrap();
    assert!(reply.contains("1 of 2 phones"), "{reply}");
    good.received();
    run(&server).await.unwrap();
    assert!(good.received().is_empty());
}

#[tokio::test]
async fn without_any_phone_to_tell_the_visits_count_as_told() {
    let server = server_with(&[(60, Some(5))]).await;
    let reply = run(&server).await.unwrap();
    assert!(reply.contains("no phone"), "{reply}");
    let service = PushService::start().await;
    phone_with_bell(&server, "mine", &service).await;
    run(&server).await.unwrap();
    assert!(service.received().is_empty());
}

#[tokio::test]
async fn a_wrap_up_is_not_counted_as_told_while_notifications_do_not_work() {
    let server = server_with(&[(60, Some(5))]).await;
    let key = server.data_dir.path().join("data/notifications.key");
    let good_key = fs::read(&key).unwrap();
    fs::write(&key, "not a key").unwrap();
    let server = server.restart().await;
    let problem = run(&server).await.unwrap_err();
    assert!(problem.contains("notifications.key"), "{problem}");

    fs::write(&key, good_key).unwrap();
    let server = server.restart().await;
    let service = PushService::start().await;
    phone_with_bell(&server, "mine", &service).await;
    run(&server).await.unwrap();
    assert_eq!(service.received().len(), 1);
}

#[tokio::test]
async fn a_visit_that_starts_while_the_wrap_up_is_sent_is_told_next_time() {
    let server = server_with(&[(60, Some(5))]).await;
    let (good, slow) = (PushService::start().await, PushService::start().await);
    slow.answers(Answer::Silence);
    let phone = phone_with_bell(&server, "good", &good).await;
    phone_with_bell(&server, "slow", &slow).await;
    let history = server.history.clone().unwrap();
    let notifier = server.notifier.clone();
    let sending = tokio::spawn(async move { wrap_up(Some(&history), &notifier, true).await });
    let both = async { tokio::join!(good.wait_for_message(), slow.wait_for_message()) };
    timeout(Duration::from_secs(5), both)
        .await
        .expect("sent to both");
    server.history.as_ref().unwrap().started();
    // Lets the answer of the good one arrive before the other runs out of time.
    sleep(Duration::from_millis(100)).await;
    pause();
    advance(MINUTE).await;
    resume();
    sending.await.unwrap().unwrap();

    good.received();
    slow.answers(ACCEPTED);
    run(&server).await.unwrap();
    let message = phone.read(&good.received()[0]);
    assert_eq!(message["notification"]["body"], "1 visit, under a minute.");
}
