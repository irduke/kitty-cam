//! Turning notifications on and off.

use axum::{Json, extract::State, http::StatusCode};
use serde::Deserialize;
use serde_json::{Value, json};

use super::{not_saved, unblocked};
use crate::{
    access::{Access, SubscribeError},
    notifications::{Notifier, Subscription},
    pass::Pass,
};

#[derive(Deserialize)]
pub struct Unwanted {
    endpoint: String,
}

/// The pass comes first here too, though the key is no secret.
pub async fn key(_: Pass, State(notifier): State<Notifier>) -> Result<Json<Value>, StatusCode> {
    let key = notifier.public_key();
    let key = key.ok_or(StatusCode::SERVICE_UNAVAILABLE)?;
    Ok(Json(json!({ "publicKey": key })))
}

pub async fn subscribe(
    pass: Pass,
    State(access): State<Access>,
    Json(subscription): Json<Subscription>,
) -> Result<StatusCode, StatusCode> {
    if !subscription.is_usable(access.origin()) {
        return Err(StatusCode::BAD_REQUEST);
    }
    unblocked(move || access.subscribe(&pass, subscription)).await??;
    Ok(StatusCode::NO_CONTENT)
}

impl From<SubscribeError> for StatusCode {
    fn from(error: SubscribeError) -> Self {
        match error {
            // Revoked a moment ago.
            SubscribeError::NoSuchPhone => Self::UNAUTHORIZED,
            SubscribeError::TooOften => Self::TOO_MANY_REQUESTS,
            SubscribeError::NotSaved(error) => not_saved(&error),
        }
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
