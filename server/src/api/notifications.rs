//! Turning notifications on and off.

use axum::{Json, extract::State, http::StatusCode};
use serde::Deserialize;
use serde_json::{Value, json};

use super::{not_saved, unblocked};
use crate::{
    access::Access,
    notifications::{Notifier, Subscription},
    pass::Pass,
};

#[derive(Deserialize)]
pub struct Unwanted {
    endpoint: String,
}

/// The pass comes first here too, though the key is no secret.
pub async fn key(_: Pass, State(notifier): State<Notifier>) -> Json<Value> {
    Json(json!({ "publicKey": notifier.public_key() }))
}

pub async fn subscribe(
    pass: Pass,
    State(access): State<Access>,
    Json(subscription): Json<Subscription>,
) -> Result<StatusCode, StatusCode> {
    if !subscription.is_usable(access.origin()) {
        return Err(StatusCode::BAD_REQUEST);
    }
    let saved = unblocked(move || access.subscribe(&pass, subscription)).await?;
    match saved.map_err(|error| not_saved(&error))? {
        true => Ok(StatusCode::NO_CONTENT),
        // Revoked a moment ago.
        false => Err(StatusCode::UNAUTHORIZED),
    }
}

pub async fn unsubscribe(
    pass: Pass,
    State(access): State<Access>,
    Json(Unwanted { endpoint }): Json<Unwanted>,
) -> Result<StatusCode, StatusCode> {
    let saved = unblocked(move || access.unsubscribe(&pass, &endpoint)).await?;
    saved.map_err(|error| not_saved(&error))?;
    Ok(StatusCode::NO_CONTENT)
}
