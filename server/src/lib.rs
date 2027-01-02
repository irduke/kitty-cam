//! The kitty-cam API and web app, served over HTTP.

pub mod access;
pub mod admin;
mod allowance;
mod api;
pub mod camera;
pub mod cats;
pub mod command_camera;
mod command_socket;
pub mod domain_name;
pub mod film_command;
pub mod gstreamer_camera;
mod h264;
mod headers;
pub mod https;
mod jpeg;
pub mod notifications;
pub mod notify_command;
mod outgoing;
pub mod pass;
mod private_files;
mod problem_log;
pub mod quality;
pub mod remote;
pub mod router_ports;
pub mod serving;
mod shared_socket;
mod source;
pub mod switch;
pub mod test_pattern;
pub mod upnp;
pub mod viewers;
mod wanted;
mod web_app;
pub mod wrap_up;

use axum::{Router, extract::Path, http::StatusCode, middleware::map_response, routing::get};

pub use crate::web_app::Asset;
use crate::{access::Access, cats::history::History, notifications::Notifier, viewers::Viewers};

/// Where the service keeps its data, unless told otherwise.
pub const USUAL_DATA_DIR: &str = "/var/lib/kittycam";

/// Builds the service. `find_asset` looks up a web app file by path, such as `index.html`.
/// `history` holds the cats' visits, if they are kept.
pub fn router(
    find_asset: fn(&str) -> Option<Asset>,
    viewers: Viewers,
    access: Access,
    notifier: Notifier,
    history: Option<History>,
) -> Router {
    let is_https = access.origin().scheme() == "https";
    let serve = move |path: &str| web_app::serve(find_asset, path).ok_or(StatusCode::NOT_FOUND);

    api::routes(viewers, access, notifier, history)
        .route("/", get(move || async move { serve("index.html") }))
        .route(
            "/{*path}",
            get(move |Path(path): Path<String>| async move { serve(&path) }),
        )
        .layer(map_response(move |response| {
            headers::secure(is_https, response)
        }))
}
