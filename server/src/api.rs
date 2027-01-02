//! The HTTP API described in `api/openapi.yaml`.

mod camera;
mod notifications;
mod passkeys;
mod session_cookie;
mod visits;

use std::{convert::Infallible, io, net::SocketAddr};

use axum::{
    Json, Router,
    extract::{ConnectInfo, DefaultBodyLimit, FromRef, FromRequestParts, Query, State},
    http::{HeaderMap, StatusCode, header, request::Parts},
    response::IntoResponse,
    routing::{get, post, put},
};
use serde::Deserialize;
use serde_json::json;
use tokio::task::spawn_blocking;

use crate::{
    access::Access,
    cats::history::History,
    notifications::Notifier,
    pass::Pass,
    quality::Quality,
    source::Source,
    viewers::{CannotWatch, Viewers},
};

const SDP: &str = "application/sdp";

/// Several times what any browser sends.
const MAX_BODY_SIZE: usize = 32 * 1024;

#[derive(Clone, FromRef)]
struct Service {
    viewers: Viewers,
    access: Access,
    notifier: Notifier,
    history: Option<History>,
}

pub fn routes(
    viewers: Viewers,
    access: Access,
    notifier: Notifier,
    history: Option<History>,
) -> Router {
    Router::new()
        .route("/api/status", get(status))
        .route("/api/stream", post(stream))
        .route("/api/camera", put(camera::switch))
        .route("/api/pairing/start", post(passkeys::start_pairing))
        .route("/api/pairing/finish", post(passkeys::finish_pairing))
        .route("/api/login/start", post(passkeys::start_login))
        .route("/api/login/finish", post(passkeys::finish_login))
        .route("/api/notifications/key", get(notifications::key))
        .route(
            "/api/notifications/subscription",
            put(notifications::subscribe).delete(notifications::unsubscribe),
        )
        .route("/api/visits", get(visits::list))
        .route("/api/visits/{start}/clip", get(visits::clip))
        .layer(DefaultBodyLimit::max(MAX_BODY_SIZE))
        .with_state(Service {
            viewers,
            access,
            notifier,
            history,
        })
}

async fn status() -> impl IntoResponse {
    Json(json!({ "status": "online" }))
}

/// What the phone asks of its video.
#[derive(Deserialize)]
struct Wish {
    #[serde(default)]
    quality: Quality,
}

/// The pass comes first, so that nothing else about the request is looked at without a login.
async fn stream(
    pass: Pass,
    Query(Wish { quality }): Query<Wish>,
    State(viewers): State<Viewers>,
    headers: HeaderMap,
    offer: String,
) -> Result<impl IntoResponse, StatusCode> {
    if headers
        .get(header::CONTENT_TYPE)
        .is_none_or(|kind| kind != SDP)
    {
        return Err(StatusCode::UNSUPPORTED_MEDIA_TYPE);
    }
    let answer = viewers.watch(&offer, quality, pass).await?;
    Ok((StatusCode::CREATED, [(header::CONTENT_TYPE, SDP)], answer))
}

/// The pass of the phone that sent the request, which must be logged in.
impl FromRequestParts<Service> for Pass {
    type Rejection = StatusCode;

    async fn from_request_parts(
        request: &mut Parts,
        service: &Service,
    ) -> Result<Self, StatusCode> {
        let session = session_cookie::token(&request.headers).map(str::to_owned);
        let session = session.ok_or(StatusCode::UNAUTHORIZED)?;
        let access = service.access.clone();
        let pass = unblocked(move || access.pass(&session)).await?;
        pass.ok_or(StatusCode::UNAUTHORIZED)
    }
}

/// Whoever serves the app says which address each request comes from.
impl<S: Sync> FromRequestParts<S> for Source {
    type Rejection = Infallible;

    async fn from_request_parts(request: &mut Parts, _: &S) -> Result<Self, Infallible> {
        let client = request.extensions.get::<ConnectInfo<SocketAddr>>();
        Ok(client.map_or_else(Self::default, |client| client.ip().into()))
    }
}

impl From<CannotWatch> for StatusCode {
    fn from(reason: CannotWatch) -> Self {
        match reason {
            CannotWatch::UnusableOffer => Self::BAD_REQUEST,
            CannotWatch::NotAllowed => Self::UNAUTHORIZED,
            CannotWatch::Off => Self::CONFLICT,
            CannotWatch::NoRoom | CannotWatch::CameraStopped => Self::SERVICE_UNAVAILABLE,
        }
    }
}

fn not_saved(error: &io::Error) -> StatusCode {
    eprintln!("The paired phones could not be saved: {error}");
    StatusCode::INTERNAL_SERVER_ERROR
}

/// Runs a task that may wait for the disk without holding up the video.
async fn unblocked<T: Send + 'static>(
    task: impl FnOnce() -> T + Send + 'static,
) -> Result<T, StatusCode> {
    let result = spawn_blocking(task).await;
    result.map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)
}
