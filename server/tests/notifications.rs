//! Notifications from the server to a phone, through a push service on this machine.

mod support;

use std::{
    fs,
    time::{Duration, SystemTime},
};

use aws_lc_rs::signature::{ECDSA_P256_SHA256_FIXED, UnparsedPublicKey};
use axum::http::{Method, StatusCode};
use base64ct::{Base64UrlUnpadded, Encoding};
use kittycam::notifications::{Delivery, Notification};
use serde_json::{Value, json};
use support::{
    ORIGIN, Phone, Response, Server,
    push_service::{ACCEPTED, Answer, Browser, Push, PushService},
};
use tokio::time::{advance, pause, resume, timeout};

const KEY: &str = "/api/notifications/key";
const SUBSCRIPTION: &str = "/api/notifications/subscription";
const MINUTE: Duration = Duration::from_secs(60);
const DAY: Duration = Duration::from_secs(24 * 60 * 60);

async fn subscribe(server: &Server, session: &str, subscription: &Value) -> StatusCode {
    let response = server.send_json(Method::PUT, SUBSCRIPTION, Some(session), subscription);
    response.await.code
}

/// Pairs a phone that turns its notifications on.
async fn phone_with_bell(server: &Server, name: &str, endpoint: &str) -> (Browser, String) {
    let (_, session) = Phone::paired(server, name).await;
    let browser = Browser::new();
    let subscribed = subscribe(server, &session, &browser.subscription(endpoint)).await;
    assert_eq!(subscribed, StatusCode::NO_CONTENT);
    (browser, session)
}

async fn notify(server: &Server) -> Vec<Delivery> {
    let cat = Notification::new("Cat spotted", "In the kitchen", false).unwrap();
    server.notifier.send(&cat).await
}

fn accepted(phone: &str) -> Delivery {
    Delivery {
        phone: phone.to_owned(),
        result: Ok(()),
    }
}

async fn public_key(server: &Server, session: &str) -> Vec<u8> {
    let response = server.send_json(Method::GET, KEY, Some(session), &json!(null));
    let response = response.await;
    assert_eq!(response.code, StatusCode::OK);
    let key = response.json()["publicKey"].as_str().unwrap().to_owned();
    Base64UrlUnpadded::decode_vec(&key).unwrap()
}

#[tokio::test]
async fn a_phone_gets_the_message_that_the_contract_shows() {
    let server = Server::start().await;
    let service = PushService::start().await;
    let (browser, _) = phone_with_bell(&server, "Mine", &service.endpoint("mine")).await;
    let example = include_str!("../../api/examples/notification.json");
    let mut message: Value = serde_json::from_str(example).unwrap();
    message["notification"]["navigate"] = json!(format!("{ORIGIN}/"));

    for silent in [false, true] {
        let cat = Notification::new("Cat spotted", "In the kitchen", silent).unwrap();
        assert_eq!(server.notifier.send(&cat).await, [accepted("Mine")]);
        let [push] = &service.received()[..] else {
            panic!("exactly one message");
        };
        assert_eq!((&push.method, &*push.path), (&Method::POST, "/mine"));
        assert_eq!(push.headers["content-encoding"], "aes128gcm");
        assert_eq!(push.headers["ttl"], "3600");
        assert_eq!(push.headers["urgency"], "high");
        // After the salt, the record size (RFC 8188). It must exceed what is in the only record
        // (RFC 8291), which follows the header with its key of 65 bytes.
        let record_size = u32::from_be_bytes(push.body[16..20].try_into().unwrap());
        assert!(record_size as usize > push.body[21 + 65..].len());
        message["notification"]["silent"] = json!(silent);
        assert_eq!(browser.read(push), message);
    }
}

/// The signed token (RFC 8292) that says who sends a message.
fn token(push: &Push) -> String {
    let header = push.headers["authorization"].to_str().unwrap();
    let fields = header.strip_prefix("vapid ").unwrap().split(',');
    let mut tokens = fields.filter_map(|field| field.trim().strip_prefix("t="));
    tokens.next().unwrap().to_owned()
}

/// Checks a token as a push service does.
fn assert_valid(token: &str, key: &[u8], audience: &str, now: SystemTime) {
    let (signed, signature) = token.rsplit_once('.').unwrap();
    let signature = Base64UrlUnpadded::decode_vec(signature).unwrap();
    UnparsedPublicKey::new(&ECDSA_P256_SHA256_FIXED, key)
        .verify(signed.as_bytes(), &signature)
        .unwrap();
    let parts = signed.split('.');
    let parts = parts.map(|part| Base64UrlUnpadded::decode_vec(part).unwrap());
    let parts: Vec<Value> = parts
        .map(|part| serde_json::from_slice(&part).unwrap())
        .collect();
    let [header, claims] = &parts[..] else {
        panic!("{token}");
    };
    assert_eq!(header["alg"], "ES256");
    assert_eq!(claims["aud"], audience);
    assert_eq!(claims["sub"], format!("{ORIGIN}/"));
    let expiry = SystemTime::UNIX_EPOCH + Duration::from_secs(claims["exp"].as_u64().unwrap());
    let time_left = expiry.duration_since(now).expect("it has not expired");
    assert!(!time_left.is_zero() && time_left <= DAY, "{time_left:?}");
}

#[tokio::test]
async fn each_push_service_gets_a_valid_token_which_is_kept_for_a_while() {
    let server = Server::start().await;
    let (one, two) = (PushService::start().await, PushService::start().await);
    let (_, session) = phone_with_bell(&server, "Mine", &one.endpoint("mine")).await;
    phone_with_bell(&server, "Other", &two.endpoint("other")).await;
    let key = public_key(&server, &session).await;
    let send = async || {
        notify(&server).await;
        [&one, &two].map(|service| {
            let push = &service.received()[0];
            let header = push.headers["authorization"].to_str().unwrap();
            let shown = format!("k={}", Base64UrlUnpadded::encode_string(&key));
            assert!(header.contains(&shown), "{header}");
            let token = token(push);
            assert_valid(&token, &key, &service.origin(), server.now().date);
            token
        })
    };

    let first = send().await;
    server.wait(MINUTE * 59);
    assert_eq!(send().await, first, "Apple wants few new ones");
    server.wait(DAY);
    assert_ne!(send().await, first);
    // A server whose clock has no battery hears the right time only after it started.
    server.set_clock_forward(DAY * 30);
    send().await;
    server.set_clock_back(DAY * 60);
    send().await;
}

#[tokio::test]
async fn nothing_works_without_a_login() {
    let server = Server::start().await;
    Phone::paired(&server, "Mine").await;
    for (method, path) in [
        (Method::GET, KEY),
        (Method::PUT, SUBSCRIPTION),
        (Method::DELETE, SUBSCRIPTION),
    ] {
        for session in [None, Some("__Host-session=forged")] {
            let response: Response = server
                .send_json(method.clone(), path, session, &json!("nonsense"))
                .await;
            assert_eq!(response.code, StatusCode::UNAUTHORIZED, "{method} {path}");
        }
    }
}

#[tokio::test]
async fn only_apples_push_service_is_accepted() {
    let server = Server::start_at("https://cam.example.com").await;
    let (_, session) = Phone::paired(&server, "Mine").await;
    let example = include_str!("../../api/examples/subscription.json");
    let example: Value = serde_json::from_str(example).unwrap();
    let accepted = subscribe(&server, &session, &example).await;
    assert_eq!(accepted, StatusCode::NO_CONTENT);

    for endpoint in [
        "",
        "web.push.apple.com/a",
        "http://web.push.apple.com/a",
        "ftp://web.push.apple.com/a",
        "https://web.push.apple.com:8443/a",
        "https://user@web.push.apple.com/a",
        "https://:password@web.push.apple.com/a",
        // Others that look like it.
        "https://push.apple.com.example.com/a",
        "https://web.push.apple.com.example.com/a",
        "https://web.push.apple.com%2eexample.com/a",
        "https://webpush.apple.com/a",
        "https://example-push.apple.com/a",
        "https://www.apple.com/a",
        "https://web.push.apple.com@example.com/a",
        "https://example.com/.push.apple.com",
        "https://example.com?.push.apple.com",
        "https://example.com#.push.apple.com",
        r"https://example.com\.push.apple.com",
        // This machine, and others at home.
        "http://127.0.0.1:8080/a",
        "https://127.0.0.1/a",
        "https://localhost/a",
        "https://[::1]/a",
        "https://192.168.1.1/a",
        "https://3232235777/a",
        "https://[fe80::1]/a",
        "https://router.local/a",
        "https://router/a",
    ] {
        let mut subscription = example.clone();
        subscription["endpoint"] = json!(endpoint);
        let code = subscribe(&server, &session, &subscription).await;
        assert_eq!(code, StatusCode::BAD_REQUEST, "{endpoint}");
    }
}

#[tokio::test]
async fn a_server_on_localhost_still_reaches_no_other_machine() {
    let server = Server::start().await;
    let (_, session) = Phone::paired(&server, "Mine").await;
    let subscribe = async |endpoint| {
        let subscription = Browser::new().subscription(endpoint);
        subscribe(&server, &session, &subscription).await
    };
    for endpoint in ["http://127.0.0.1:9/a", "http://localhost:9/a"] {
        assert_eq!(subscribe(endpoint).await, StatusCode::NO_CONTENT);
    }
    for endpoint in [
        "http://192.168.1.1/a",
        "http://localhost.example.com/a",
        "http://web.push.apple.com/a",
        "https://example.com/a",
    ] {
        let code = subscribe(endpoint).await;
        assert_eq!(code, StatusCode::BAD_REQUEST, "{endpoint}");
    }
}

#[tokio::test]
async fn a_push_service_cannot_send_the_server_elsewhere() {
    let server = Server::start().await;
    let (service, elsewhere) = (PushService::start().await, PushService::start().await);
    service.answers(Answer::Redirect(elsewhere.endpoint("inside")));
    phone_with_bell(&server, "Mine", &service.endpoint("mine")).await;
    let deliveries = notify(&server).await;
    assert_eq!(service.reached(), ["mine"]);
    assert!(elsewhere.reached().is_empty());
    assert!(deliveries[0].result.is_err());
}

#[tokio::test]
async fn unusable_subscriptions_are_refused() {
    let server = Server::start().await;
    let (_, session) = Phone::paired(&server, "Mine").await;
    let good = Browser::new().subscription("http://127.0.0.1:9/a");
    let not_on_the_curve = Base64UrlUnpadded::encode_string(&[4; 65]);
    let too_long = "A".repeat(23);
    for (key, broken) in [
        ("p256dh", ""),
        ("p256dh", "not base64!"),
        ("p256dh", "BCVxsr7N"),
        ("p256dh", &not_on_the_curve),
        ("auth", ""),
        ("auth", "not base64!"),
        ("auth", "BTBZMqHH"),
        ("auth", &too_long),
    ] {
        let mut subscription = good.clone();
        subscription["keys"][key] = json!(broken);
        let code = subscribe(&server, &session, &subscription).await;
        assert_eq!(code, StatusCode::BAD_REQUEST, "{key} {broken}");
    }
    let endpoint = format!("http://127.0.0.1:9/{}", "x".repeat(40 * 1024));
    let huge = Browser::new().subscription(&endpoint);
    let code = subscribe(&server, &session, &huge).await;
    assert_eq!(code, StatusCode::PAYLOAD_TOO_LARGE);
    let endpoint = |length| format!("{:x<length$}", "http://127.0.0.1:9/");
    let too_long = Browser::new().subscription(&endpoint(1025));
    let code = subscribe(&server, &session, &too_long).await;
    assert_eq!(code, StatusCode::BAD_REQUEST);
    assert_eq!(notify(&server).await, [], "nothing was saved");
    let longest = Browser::new().subscription(&endpoint(1024));
    let code = subscribe(&server, &session, &longest).await;
    assert_eq!(code, StatusCode::NO_CONTENT);
    assert_eq!(
        subscribe(&server, &session, &good).await,
        StatusCode::NO_CONTENT
    );
}

#[tokio::test]
async fn a_passkey_keeps_its_four_newest_subscriptions_also_after_a_restart() {
    let server = Server::start().await;
    let service = PushService::start().await;
    let (_, session) = Phone::paired(&server, "Mine").await;
    let browser = Browser::new();
    for name in ["1", "2", "3", "3", "4", "5"] {
        let subscription = browser.subscription(&service.endpoint(name));
        let code = subscribe(&server, &session, &subscription).await;
        assert_eq!(code, StatusCode::NO_CONTENT);
    }
    let key = public_key(&server, &session).await;
    let server = server.restart().await;
    assert_eq!(notify(&server).await, [accepted("Mine")]);
    assert_eq!(service.reached(), ["2", "3", "4", "5"]);
    assert_eq!(public_key(&server, &session).await, key);
}

/// Each change is written to the SD card, while others wait to log in.
#[tokio::test]
async fn a_phone_can_only_change_its_subscription_now_and_then() {
    let server = Server::start().await;
    let (mut phone, mut session) = Phone::paired(&server, "Mine").await;
    let (_, other) = Phone::paired(&server, "Other").await;
    let browser = Browser::new();
    let subscription = |name| browser.subscription(&format!("http://127.0.0.1:9/{name}"));
    pause();
    for name in 1..=10 {
        for _unchanged in [false, true] {
            let code = subscribe(&server, &session, &subscription(name)).await;
            assert_eq!(code, StatusCode::NO_CONTENT, "{name}");
        }
        if name < 10 {
            let body = subscription(name);
            let off = server.send_json(Method::DELETE, SUBSCRIPTION, Some(&session), &body);
            assert_eq!(off.await.code, StatusCode::NO_CONTENT);
        }
    }

    let too_often = StatusCode::TOO_MANY_REQUESTS;
    assert_eq!(
        subscribe(&server, &session, &subscription(11)).await,
        too_often
    );
    session = phone.log_in(&server).await.session().unwrap();
    assert_eq!(
        subscribe(&server, &session, &subscription(11)).await,
        too_often,
        "a new login is still the same phone"
    );
    for (session, name) in [(&session, 10), (&other, 12)] {
        let code = subscribe(&server, session, &subscription(name)).await;
        assert_eq!(code, StatusCode::NO_CONTENT, "{name}");
    }

    server.wait(MINUTE);
    advance(MINUTE).await;
    let code = subscribe(&server, &session, &subscription(11)).await;
    assert_eq!(code, StatusCode::NO_CONTENT, "one more after a minute");
    assert_eq!(
        subscribe(&server, &session, &subscription(13)).await,
        too_often
    );
}

#[tokio::test]
async fn subscriptions_outlive_a_time_without_the_key() {
    let server = Server::start().await;
    let service = PushService::start().await;
    let (browser, session) = phone_with_bell(&server, "Mine", &service.endpoint("mine")).await;
    let file = server.data_dir.path().join("data/notifications.key");
    let key = fs::read(&file).unwrap();
    fs::write(&file, "").unwrap();

    let server = server.restart().await;
    let response = server.send_json(Method::GET, KEY, Some(&session), &json!(null));
    assert_eq!(response.await.code, StatusCode::SERVICE_UNAVAILABLE);
    // The app sends this each time it opens.
    let subscription = browser.subscription(&service.endpoint("mine"));
    let code = subscribe(&server, &session, &subscription).await;
    assert_eq!(code, StatusCode::NO_CONTENT);

    fs::write(&file, key).unwrap();
    let server = server.restart().await;
    assert_eq!(notify(&server).await, [accepted("Mine")]);
}

/// Happens when an iPhone is paired once more, under a new name.
#[tokio::test]
async fn a_subscription_belongs_to_whoever_sent_it_last() {
    let server = Server::start().await;
    let service = PushService::start().await;
    phone_with_bell(&server, "Before", &service.endpoint("same")).await;
    let (browser, _) = phone_with_bell(&server, "After", &service.endpoint("same")).await;
    assert_eq!(notify(&server).await, [accepted("After")]);
    let [push] = &service.received()[..] else {
        panic!("exactly one message");
    };
    browser.read(push);
}

#[tokio::test]
async fn turning_notifications_off_only_affects_this_phone() {
    let server = Server::start().await;
    let service = PushService::start().await;
    let (_, session) = phone_with_bell(&server, "Mine", &service.endpoint("mine")).await;
    phone_with_bell(&server, "Other", &service.endpoint("other")).await;
    for already_off in [false, true] {
        let body = json!({ "endpoint": service.endpoint("mine") });
        let off = server.send_json(Method::DELETE, SUBSCRIPTION, Some(&session), &body);
        assert_eq!(off.await.code, StatusCode::NO_CONTENT, "{already_off}");
    }
    let server = server.restart().await;
    assert_eq!(notify(&server).await, [accepted("Other")]);
    assert_eq!(service.reached(), ["other"]);
}

#[tokio::test]
async fn a_revoked_phone_gets_no_more_notifications() {
    let server = Server::start().await;
    let service = PushService::start().await;
    phone_with_bell(&server, "Lost", &service.endpoint("lost")).await;
    phone_with_bell(&server, "Kept", &service.endpoint("kept")).await;
    server.access.revoke("Lost").unwrap();
    assert_eq!(notify(&server).await, [accepted("Kept")]);
    let server = server.restart().await;
    notify(&server).await;
    assert_eq!(service.reached(), ["kept", "kept"]);
}

#[tokio::test]
async fn phones_paired_before_there_were_notifications_can_turn_them_on() {
    let server = Server::start().await;
    let (_, session) = Phone::paired(&server, "Mine").await;
    let file = server.data_dir.path().join("data/phones.json");
    let mut phones: Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
    let phone = phones[0].as_object_mut().unwrap();
    phone.retain(|key, _| ["name", "user_id", "passkey", "sessions"].contains(&&**key));
    fs::write(&file, phones.to_string()).unwrap();

    let server = server.restart().await;
    let subscription = Browser::new().subscription("http://127.0.0.1:9/a");
    let code = subscribe(&server, &session, &subscription).await;
    assert_eq!(code, StatusCode::NO_CONTENT);
}

#[tokio::test]
async fn a_subscription_that_is_gone_is_forgotten() {
    for gone in [StatusCode::NOT_FOUND, StatusCode::GONE] {
        let server = Server::start().await;
        let (service, other) = (PushService::start().await, PushService::start().await);
        phone_with_bell(&server, "Mine", &service.endpoint("mine")).await;
        phone_with_bell(&server, "Other", &other.endpoint("other")).await;
        service.answers(Answer::Status(gone, ""));
        let [mine, others] = &notify(&server).await[..] else {
            panic!("a result for each phone");
        };
        assert!(mine.phone == "Mine" && mine.result.is_err(), "{mine:?}");
        assert_eq!(*others, accepted("Other"));

        service.answers(ACCEPTED);
        let server = server.restart().await;
        assert_eq!(notify(&server).await, [accepted("Other")]);
        assert_eq!(service.reached(), ["mine"], "only the first time");
    }
}

#[tokio::test]
async fn any_other_failure_is_reported_and_the_subscription_stays() {
    let server = Server::start().await;
    let service = PushService::start().await;
    phone_with_bell(&server, "Mine", &service.endpoint("mine")).await;
    let refusal = r#"{"reason":"BadJwtToken"}"#;
    for (answer, reason) in [
        (
            Answer::Status(StatusCode::FORBIDDEN, refusal),
            "BadJwtToken",
        ),
        (Answer::Status(StatusCode::INTERNAL_SERVER_ERROR, ""), "500"),
        (Answer::Silence, "no answer"),
    ] {
        service.answers(answer);
        // Time then jumps to the end of any wait.
        pause();
        let deliveries = timeout(MINUTE, notify(&server)).await;
        resume();
        let deliveries = deliveries.expect("it does not wait for ever");
        let problem = deliveries[0].result.as_ref().unwrap_err();
        assert!(problem.contains(reason), "{problem}");
    }
    service.received();
    service.answers(ACCEPTED);
    assert_eq!(notify(&server).await, [accepted("Mine")]);
    assert_eq!(
        service.reached(),
        ["mine"],
        "and nothing is sent again later"
    );
}

#[tokio::test]
async fn a_slow_phone_does_not_hold_up_another() {
    let server = Server::start().await;
    let (slow, quick) = (PushService::start().await, PushService::start().await);
    slow.answers(Answer::Silence);
    phone_with_bell(&server, "Slow", &slow.endpoint("slow")).await;
    phone_with_bell(&server, "Quick", &quick.endpoint("quick")).await;
    tokio::select! {
        deliveries = notify(&server) => panic!("too early: {deliveries:?}"),
        arrived = timeout(Duration::from_secs(5), quick.wait_for_message()) => arrived.unwrap(),
    }
}
