//! A push service like Apple's on this machine, and the browser that it delivers to.

use std::{
    net::SocketAddr,
    sync::{Arc, Mutex},
    time::Duration,
};

use axum::{
    Router,
    extract::{Request, State},
    http::{HeaderMap, Method, StatusCode, header::LOCATION},
    response::{IntoResponse, Response},
};
use base64ct::{Base64UrlUnpadded, Encoding};
use serde_json::{Value, json};
use tokio::{net::TcpListener, time::sleep};
use web_push_native::{
    Auth, decrypt,
    p256::{
        SecretKey,
        elliptic_curve::{Generate, sec1::ToSec1Point},
    },
};

/// What the service answers to every message.
#[derive(Clone)]
pub enum Answer {
    Status(StatusCode, &'static str),
    Redirect(String),
    /// It takes the message, and never answers.
    Silence,
}

pub const ACCEPTED: Answer = Answer::Status(StatusCode::CREATED, "");

/// A message as it reached the service.
pub struct Push {
    pub method: Method,
    pub path: String,
    pub headers: HeaderMap,
    pub body: Vec<u8>,
}

#[derive(Clone)]
pub struct PushService {
    address: SocketAddr,
    answer: Arc<Mutex<Answer>>,
    received: Arc<Mutex<Vec<Push>>>,
}

impl PushService {
    pub async fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let service = Self {
            address: listener.local_addr().unwrap(),
            answer: Arc::new(Mutex::new(ACCEPTED)),
            received: Arc::default(),
        };
        let app = Router::new().fallback(receive).with_state(service.clone());
        tokio::spawn(async move { axum::serve(listener, app).await });
        service
    }

    pub fn origin(&self) -> String {
        format!("http://{}", self.address)
    }

    pub fn endpoint(&self, name: &str) -> String {
        format!("{}/{name}", self.origin())
    }

    pub fn answers(&self, answer: Answer) {
        *self.answer.lock().unwrap() = answer;
    }

    /// Every message since the last look.
    pub fn received(&self) -> Vec<Push> {
        std::mem::take(&mut self.received.lock().unwrap())
    }

    /// Which endpoints got a message since the last look, in alphabetical order.
    pub fn reached(&self) -> Vec<String> {
        let names = self.received().into_iter();
        let mut names: Vec<_> = names.map(|push| push.path[1..].to_owned()).collect();
        names.sort();
        names
    }

    pub async fn wait_for_message(&self) {
        while self.received.lock().unwrap().is_empty() {
            sleep(Duration::from_millis(10)).await;
        }
    }
}

async fn receive(State(service): State<PushService>, request: Request) -> Response {
    let (parts, body) = request.into_parts();
    let body = axum::body::to_bytes(body, usize::MAX).await.unwrap();
    service.received.lock().unwrap().push(Push {
        method: parts.method,
        path: parts.uri.path().to_owned(),
        headers: parts.headers,
        body: body.to_vec(),
    });
    let answer = service.answer.lock().unwrap().clone();
    match answer {
        Answer::Status(status, body) => (status, body).into_response(),
        Answer::Redirect(to) => (StatusCode::TEMPORARY_REDIRECT, [(LOCATION, to)]).into_response(),
        Answer::Silence => std::future::pending().await,
    }
}

/// The part of a phone's browser that subscribes, and that alone can read the messages.
pub struct Browser {
    key: SecretKey,
    auth: Auth,
}

impl Browser {
    pub fn new() -> Self {
        Self {
            key: SecretKey::generate(),
            auth: [7; 16],
        }
    }

    /// What `pushManager.subscribe` gives, in JSON form.
    pub fn subscription(&self, endpoint: &str) -> Value {
        let key = self.key.public_key().as_affine().to_sec1_point(false);
        json!({
            "endpoint": endpoint,
            "expirationTime": null,
            "keys": {
                "p256dh": Base64UrlUnpadded::encode_string(key.as_bytes()),
                "auth": Base64UrlUnpadded::encode_string(&self.auth),
            },
        })
    }

    pub fn read(&self, push: &Push) -> Value {
        let message = decrypt(push.body.clone(), &self.key, &self.auth);
        serde_json::from_slice(&message.expect("a message for this browser")).unwrap()
    }
}
