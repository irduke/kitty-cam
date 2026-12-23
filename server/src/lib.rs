//! The kitty-cam API and web app, served over HTTP.

pub mod access;
pub mod camera;
pub mod domain_name;
pub mod https;
mod private_files;
pub mod router_ports;
pub mod serving;
pub mod test_pattern;
pub mod upnp;
pub mod viewers;
mod wanted;

use axum::{
    Json, Router,
    extract::{Path, State},
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use serde_json::json;

use crate::{
    access::Access,
    viewers::{UnusableOffer, Viewers},
};

const SDP: &str = "application/sdp";

/// A web app file, ready to send.
pub struct Asset {
    pub content_type: String,
    pub bytes: Vec<u8>,
}

impl IntoResponse for Asset {
    fn into_response(self) -> Response {
        ([(header::CONTENT_TYPE, self.content_type)], self.bytes).into_response()
    }
}

/// Builds the service. `find_asset` looks up a web app file by path, such as `index.html`.
pub fn router(find_asset: fn(&str) -> Option<Asset>, viewers: Viewers, _access: Access) -> Router {
    let serve = move |path: &str| find_asset(path).ok_or(StatusCode::NOT_FOUND);

    Router::new()
        .route("/api/status", get(status))
        .route("/api/stream", post(stream))
        .route("/", get(move || async move { serve("index.html") }))
        .route(
            "/{*path}",
            get(move |Path(path): Path<String>| async move { serve(&path) }),
        )
        .with_state(viewers)
}

async fn status() -> impl IntoResponse {
    (
        [(header::CACHE_CONTROL, "no-store")],
        Json(json!({ "status": "online" })),
    )
}

async fn stream(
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
    match viewers.add(&offer).await {
        Ok(answer) => Ok((StatusCode::CREATED, [(header::CONTENT_TYPE, SDP)], answer)),
        Err(UnusableOffer) => Err(StatusCode::BAD_REQUEST),
    }
}
