//! The switch that turns the camera off and on, for everybody.

use std::time::Instant;

use axum::{Json, extract::State, http::StatusCode};
use serde::Deserialize;
use tokio::task::spawn_blocking;

use crate::{access::Access, pass::Pass, viewers::Viewers};

#[derive(Deserialize)]
pub struct Wish {
    on: bool,
}

/// The pass comes first, so that only a logged-in phone can do this.
pub async fn switch(
    pass: Pass,
    State(viewers): State<Viewers>,
    State(access): State<Access>,
    Json(Wish { on }): Json<Wish>,
) -> Result<StatusCode, StatusCode> {
    // A task of its own, so that a phone that goes away does not leave the change half done.
    let turning = tokio::spawn(async move {
        // The phone may have been locked out since it asked.
        let may = || pass.is_valid(Instant::now());
        let turned = viewers.switch().turn_if(on, may).await;
        let (changed, saved) = turned.ok_or(StatusCode::UNAUTHORIZED)?;
        if changed {
            let what = if on {
                "turned the camera on"
            } else {
                "turned the camera off"
            };
            // May wait for whoever writes the paired phones.
            let _ = spawn_blocking(move || access.tell(&pass, what)).await;
        }
        saved.map_err(|error| {
            eprintln!("The camera's switch could not be saved: {error}");
            StatusCode::INTERNAL_SERVER_ERROR
        })
    });
    turning
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)??;
    Ok(StatusCode::NO_CONTENT)
}
