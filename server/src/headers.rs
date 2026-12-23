//! Headers that limit what browsers do with any response.

use axum::{
    http::{
        HeaderValue,
        header::{
            CACHE_CONTROL, CONTENT_SECURITY_POLICY, REFERRER_POLICY, STRICT_TRANSPORT_SECURITY,
            X_CONTENT_TYPE_OPTIONS,
        },
    },
    response::Response,
};

/// The app needs only its own files. Snapshots and live video are made in the page, as blobs.
const POLICY: &str = "default-src 'none'; script-src 'self'; style-src 'self'; \
    img-src 'self' data: blob:; media-src 'self' blob:; connect-src 'self'; \
    manifest-src 'self'; frame-ancestors 'none'; base-uri 'none'; form-action 'none'";

/// Adds the headers. `is_https` says whether phones open the app over HTTPS.
pub async fn secure(is_https: bool, mut response: Response) -> Response {
    let headers = response.headers_mut();
    let value = HeaderValue::from_static;
    headers.insert(CONTENT_SECURITY_POLICY, value(POLICY));
    headers.insert(X_CONTENT_TYPE_OPTIONS, value("nosniff"));
    headers.insert(REFERRER_POLICY, value("no-referrer"));
    if is_https {
        headers.insert(STRICT_TRANSPORT_SECURITY, value("max-age=31536000"));
    }
    headers.entry(CACHE_CONTROL).or_insert(value("no-store"));
    response
}
