//! A server and a phone for tests, connected without a network.
#![allow(dead_code)] // Each test file uses only some of this.

pub mod push_service;

use std::{
    path::Path,
    sync::{Arc, Mutex},
    time::{Duration, SystemTime},
};

use axum::{
    Router,
    body::{Body, to_bytes},
    http::{HeaderMap, Method, Request, StatusCode},
};
use kittycam::{
    Asset,
    access::{Access, Clock, Moment},
    cats::history::History,
    notifications::Notifier,
    router,
    switch::Switch,
    test_pattern,
    viewers::Viewers,
};
use passkey::{
    authenticator::{Authenticator, UiHint, UserCheck, UserValidationMethod},
    client::{Client, DefaultClientData},
    crypto::rust_crypto::RustCryptoBackend,
    types::{
        Passkey,
        ctap2::{Aaguid, Ctap2Error},
    },
};
use serde_json::{Value, json};
use tempfile::TempDir;
use tokio::sync::watch;
use tower::ServiceExt;
use url::Url;

pub const OFFER: &str = include_str!("../../../api/examples/offer.sdp");
pub const ORIGIN: &str = "http://localhost:8080";

pub struct Response {
    pub code: StatusCode,
    pub headers: HeaderMap,
    pub body: Vec<u8>,
}

impl Response {
    pub fn json(&self) -> Value {
        serde_json::from_slice(&self.body).expect("a JSON body")
    }

    /// The session cookie that this response sets, as the phone would send it back.
    pub fn session(&self) -> Option<String> {
        let cookie = self.headers.get("set-cookie")?.to_str().unwrap();
        Some(cookie.split(';').next().unwrap().to_owned())
    }
}

pub struct Server {
    pub access: Access,
    pub notifier: Notifier,
    /// The cats' visits, unless the server does not look for cats all day.
    pub history: Option<History>,
    pub data_dir: TempDir,
    /// What the log says of who got in and who was refused.
    pub log: Arc<Mutex<Vec<String>>>,
    now: Arc<Mutex<Moment>>,
    app: Router,
}

impl Server {
    pub async fn start() -> Self {
        Self::start_at(ORIGIN).await
    }

    /// A server that phones open at another address than usual.
    pub async fn start_at(origin: &str) -> Self {
        let origin = origin.parse().unwrap();
        Self::start_with(&origin, TempDir::new().unwrap(), Moment::now(), true).await
    }

    /// A server that does not look for cats all day.
    pub async fn start_without_visits() -> Self {
        let origin = ORIGIN.parse().unwrap();
        Self::start_with(&origin, TempDir::new().unwrap(), Moment::now(), false).await
    }

    /// Switches the server off and on again.
    pub async fn restart(self) -> Self {
        let now = self.now();
        let all_day = self.history.is_some();
        Self::start_with(self.access.origin(), self.data_dir, now, all_day).await
    }

    async fn start_with(origin: &Url, data_dir: TempDir, now: Moment, all_day: bool) -> Self {
        let now = Arc::new(Mutex::new(now));
        let clock = Arc::clone(&now);
        let data = data_dir.path().join("data");
        let clock: Clock = Arc::new(move || *clock.lock().unwrap());
        let log = Arc::new(Mutex::new(vec![]));
        let lines = Arc::clone(&log);
        let access = Access::open(&data, origin, clock.clone())
            .unwrap()
            .logging_to(Arc::new(move |line| {
                lines.lock().unwrap().push(line.to_owned())
            }));
        let history = all_day.then(|| History::open(&data, clock));
        let notifier = Notifier::open(&data, access.clone());
        let switch = Switch::open(&data).unwrap();
        let camera = Arc::new(test_pattern::start(switch));
        let (_, no_cats) = watch::channel(vec![]);
        let viewers = Viewers::bind("127.0.0.1:0".parse().unwrap(), camera, no_cats)
            .await
            .unwrap();
        let app = router(
            fake_asset,
            viewers,
            access.clone(),
            notifier.clone(),
            history.clone(),
        );
        Self {
            access,
            notifier,
            history,
            data_dir,
            log,
            now,
            app,
        }
    }

    pub fn now(&self) -> Moment {
        *self.now.lock().unwrap()
    }

    pub fn wait(&self, time: Duration) {
        *self.now.lock().unwrap() += time;
    }

    /// As happens when a server whose clock has no battery hears the right time after it started.
    pub fn set_clock_forward(&self, by: Duration) {
        self.now.lock().unwrap().date += by;
    }

    pub fn set_date(&self, date: SystemTime) {
        self.now.lock().unwrap().date = date;
    }

    pub fn set_clock_back(&self, by: Duration) {
        self.now.lock().unwrap().date -= by;
    }

    /// The answer as it is sent, without waiting for all of it.
    pub async fn respond(&self, request: Request<Body>) -> axum::response::Response {
        self.app.clone().oneshot(request).await.unwrap()
    }

    pub async fn send(&self, request: Request<Body>) -> Response {
        let response = self.respond(request).await;
        let (parts, body) = response.into_parts();
        Response {
            code: parts.status,
            headers: parts.headers,
            body: to_bytes(body, usize::MAX).await.unwrap().to_vec(),
        }
    }

    pub async fn get(&self, path: &str) -> Response {
        self.send(Request::get(path).body(Body::empty()).unwrap())
            .await
    }

    pub async fn post_json(&self, path: &str, body: &Value) -> Response {
        let request = Request::post(path).header("content-type", "application/json");
        self.send(request.body(Body::from(body.to_string())).unwrap())
            .await
    }

    /// Sends JSON as a phone with the given session cookie.
    pub async fn send_json(
        &self,
        method: Method,
        path: &str,
        session: Option<&str>,
        body: &Value,
    ) -> Response {
        let mut request = Request::builder().method(method).uri(path);
        if let Some(session) = session {
            request = request.header("cookie", session);
        }
        let request = request.header("content-type", "application/json");
        self.send(request.body(Body::from(body.to_string())).unwrap())
            .await
    }

    /// Asks to watch, with the given session cookie.
    pub async fn watch(&self, session: Option<&str>) -> Response {
        self.post_offer(session, "application/sdp", OFFER).await
    }

    pub async fn post_offer(
        &self,
        session: Option<&str>,
        content_type: &str,
        offer: &str,
    ) -> Response {
        self.post_offer_to("/api/stream", session, content_type, offer)
            .await
    }

    pub async fn post_offer_to(
        &self,
        path: &str,
        session: Option<&str>,
        content_type: &str,
        offer: &str,
    ) -> Response {
        let mut request = Request::post(path).header("content-type", content_type);
        if let Some(session) = session {
            request = request.header("cookie", session);
        }
        self.send(request.body(Body::from(offer.to_owned())).unwrap())
            .await
    }
}

fn fake_asset(path: &str) -> Option<Asset> {
    (path == "index.html").then(|| Asset {
        content_type: "text/html".into(),
        bytes: b"<h1>kitty</h1>".to_vec(),
    })
}

/// A phone with a passkey made in software. Every call goes through the public API.
pub struct Phone {
    /// Without it, the phone still answers, but admits that it checked nobody's face.
    pub has_face_id: bool,
    /// The address that the browser shows.
    origin: Url,
    passkey: Option<Passkey>,
}

impl Phone {
    pub fn new() -> Self {
        Self::at(&ORIGIN.parse().unwrap())
    }

    fn at(origin: &Url) -> Self {
        Self {
            has_face_id: true,
            origin: origin.clone(),
            passkey: None,
        }
    }

    /// Goes through pairing, and returns the server's last response.
    pub async fn pair(&mut self, server: &Server, code: &str, name: &str) -> Response {
        let start = server
            .post_json("/api/pairing/start", &json!({ "code": code, "name": name }))
            .await;
        if start.code != StatusCode::OK {
            return start;
        }
        let credential = self.create_passkey(start.json()).await;
        let finish = json!({ "code": code, "credential": credential });
        server.post_json("/api/pairing/finish", &finish).await
    }

    pub fn has_passkey(&self) -> bool {
        self.passkey.is_some()
    }

    /// Goes through login, and returns the server's last response.
    pub async fn log_in(&mut self, server: &Server) -> Response {
        let start = server
            .post_json("/api/login/start", &json!({}))
            .await
            .json();
        let credential = self.use_passkey(start["options"].clone()).await;
        let finish = json!({ "id": start["id"], "credential": credential });
        server.post_json("/api/login/finish", &finish).await
    }

    /// Does what `navigator.credentials.create` does, with Face ID succeeding if there is one.
    pub async fn create_passkey(&mut self, options: Value) -> Value {
        let options = serde_json::from_value(options).unwrap();
        let mut browser = Client::new(self.secure_enclave()).allows_insecure_localhost(true);
        let credential = browser
            .register(&self.origin, options, DefaultClientData)
            .await;
        self.passkey = browser.authenticator().store().clone();
        serde_json::to_value(credential.unwrap()).unwrap()
    }

    /// Does what `navigator.credentials.get` does, with Face ID succeeding if there is one.
    pub async fn use_passkey(&mut self, options: Value) -> Value {
        let options = serde_json::from_value(options).unwrap();
        let mut browser = Client::new(self.secure_enclave()).allows_insecure_localhost(true);
        let credential = browser
            .authenticate(&self.origin, options, DefaultClientData)
            .await;
        self.passkey = browser.authenticator().store().clone();
        serde_json::to_value(credential.unwrap()).unwrap()
    }

    /// Holds the passkey until the browser is done.
    fn secure_enclave(&mut self) -> SecureEnclave {
        let face_id = FaceId {
            works: self.has_face_id,
        };
        let passkey = self.passkey.take();
        Authenticator::new(Aaguid::new_empty(), passkey, face_id, RustCryptoBackend)
    }

    /// Pairs with a new code, and returns the session.
    pub async fn paired(server: &Server, name: &str) -> (Self, String) {
        let mut phone = Self::at(server.access.origin());
        let response = phone
            .pair(server, &server.access.new_pairing_code(), name)
            .await;
        assert_eq!(response.code, StatusCode::NO_CONTENT);
        let session = response.session().expect("pairing logs in");
        (phone, session)
    }
}

type SecureEnclave = Authenticator<Option<Passkey>, FaceId, RustCryptoBackend>;

/// Recognises everyone, if it works.
struct FaceId {
    works: bool,
}

#[async_trait::async_trait]
impl UserValidationMethod for FaceId {
    type PasskeyItem = Passkey;

    async fn check_user<'a>(
        &self,
        _hint: UiHint<'a, Passkey>,
        _presence: bool,
        _verification: bool,
    ) -> Result<UserCheck, Ctap2Error> {
        Ok(UserCheck {
            presence: true,
            verification: self.works,
        })
    }

    fn is_presence_enabled(&self) -> bool {
        true
    }

    fn is_verification_enabled(&self) -> Option<bool> {
        Some(self.works)
    }
}

/// The permission bits of a file.
pub fn mode(path: &Path) -> u32 {
    use std::os::unix::fs::PermissionsExt;
    path.metadata().unwrap().permissions().mode() & 0o777
}
