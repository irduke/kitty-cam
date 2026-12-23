//! The kitty-cam API and web app, served over HTTP.

pub mod access;
pub mod admin;
mod api;
pub mod camera;
pub mod command_camera;
mod h264;
pub mod pass;
pub mod quality;
pub mod test_pattern;
pub mod viewers;

use axum::{
    Router,
    extract::Path,
    http::{StatusCode, header},
    response::{IntoResponse, Response},
    routing::get,
};

use crate::{access::Access, viewers::Viewers};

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
pub fn router(find_asset: fn(&str) -> Option<Asset>, viewers: Viewers, access: Access) -> Router {
    let serve = move |path: &str| find_asset(path).ok_or(StatusCode::NOT_FOUND);

    api::routes(viewers, access)
        .route("/", get(move || async move { serve("index.html") }))
        .route(
            "/{*path}",
            get(move |Path(path): Path<String>| async move { serve(&path) }),
        )
}
