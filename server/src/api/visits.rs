//! The cats' visits.

use axum::{Json, extract::State, http::StatusCode};
use serde_json::{Value, json};

use crate::{cats::history::History, pass::Pass};

/// The pass comes first, so that only a logged-in phone learns whether there are any.
pub async fn list(
    _: Pass,
    State(history): State<Option<History>>,
) -> Result<Json<Value>, StatusCode> {
    let history = history.ok_or(StatusCode::NOT_FOUND)?;
    Ok(Json(json!({ "visits": history.recent() })))
}
