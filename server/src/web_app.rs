//! The web app's files.

use axum::{
    http::header::{CACHE_CONTROL, CONTENT_TYPE},
    response::{IntoResponse, Response},
};

/// A web app file, ready to send.
pub struct Asset {
    pub content_type: String,
    pub bytes: Vec<u8>,
}

impl IntoResponse for Asset {
    fn into_response(self) -> Response {
        ([(CONTENT_TYPE, self.content_type)], self.bytes).into_response()
    }
}

/// Finds the file for a request.
pub fn serve(
    find_asset: fn(&str) -> Option<Asset>,
    path: &str,
) -> Option<impl IntoResponse + use<>> {
    // These files have a hash of their contents in their names, so they never change.
    let caching = if path.starts_with("assets/") {
        "public, max-age=31536000, immutable"
    } else {
        "no-cache"
    };
    find_asset(path).map(|asset| ([(CACHE_CONTROL, caching)], asset))
}
