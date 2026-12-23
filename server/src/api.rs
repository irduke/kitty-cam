//! The HTTP API described in `api/openapi.yaml`.

mod passkeys;
mod session_cookie;

use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, FromRef, FromRequestParts, State},
    http::{HeaderMap, StatusCode, header, request::Parts},
    response::IntoResponse,
    routing::{get, post},
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use tokio::task::spawn_blocking;

use crate::{
    access::Access,
    pass::Pass,
    quality::Quality,
    viewers::{CannotWatch, Viewers},
};

const SDP: &str = "application/sdp";

/// Several times what any browser sends.
const MAX_BODY_SIZE: usize = 32 * 1024;

#[derive(Clone, FromRef)]
struct Service {
    viewers: Viewers,
    access: Access,
}

pub fn routes(viewers: Viewers, access: Access) -> Router {
    Router::new()
        .route("/api/status", get(status))
        .route("/api/stream", post(stream))
        .route("/api/quality", get(quality).put(change_quality))
        .route("/api/pairing/start", post(passkeys::start_pairing))
        .route("/api/pairing/finish", post(passkeys::finish_pairing))
        .route("/api/login/start", post(passkeys::start_login))
        .route("/api/login/finish", post(passkeys::finish_login))
        .layer(DefaultBodyLimit::max(MAX_BODY_SIZE))
        .with_state(Service { viewers, access })
}

async fn status() -> impl IntoResponse {
    Json(json!({ "status": "online" }))
}

/// The pass comes first, so that nothing else about the request is looked at without a login.
async fn stream(
    pass: Pass,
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
    let answer = viewers.watch(&offer, pass).await?;
    Ok((StatusCode::CREATED, [(header::CONTENT_TYPE, SDP)], answer))
}

#[derive(Deserialize, Serialize)]
struct VideoQuality {
    quality: Quality,
}

async fn quality(_: Pass, State(viewers): State<Viewers>) -> impl IntoResponse {
    let quality = viewers.camera().quality();
    Json(VideoQuality { quality })
}

async fn change_quality(
    _: Pass,
    State(viewers): State<Viewers>,
    Json(VideoQuality { quality }): Json<VideoQuality>,
) -> StatusCode {
    viewers.camera().set_quality(quality);
    StatusCode::NO_CONTENT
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

impl From<CannotWatch> for StatusCode {
    fn from(reason: CannotWatch) -> Self {
        match reason {
            CannotWatch::UnusableOffer => Self::BAD_REQUEST,
            CannotWatch::PassRevoked => Self::UNAUTHORIZED,
            CannotWatch::NoRoom | CannotWatch::CameraStopped => Self::SERVICE_UNAVAILABLE,
        }
    }
}

/// Runs a task that may wait for the disk without holding up the video.
async fn unblocked<T: Send + 'static>(
    task: impl FnOnce() -> T + Send + 'static,
) -> Result<T, StatusCode> {
    let result = spawn_blocking(task).await;
    result.map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)
}
