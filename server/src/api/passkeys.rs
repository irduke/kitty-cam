//! Pairing and login over HTTP.

use std::io;

use axum::{
    Json,
    extract::State,
    http::{StatusCode, header::SET_COOKIE},
    response::IntoResponse,
};
use serde::{Deserialize, Serialize};
use webauthn_rs::prelude::{
    CreationChallengeResponse, PublicKeyCredential, RegisterPublicKeyCredential,
    RequestChallengeResponse,
};

use super::{session_cookie, unblocked};
use crate::access::{Access, LoginError, PairingError, Source};

#[derive(Deserialize)]
pub struct StartPairing {
    code: String,
}

#[derive(Deserialize)]
pub struct FinishPairing {
    code: String,
    name: String,
    credential: RegisterPublicKeyCredential,
}

#[derive(Serialize)]
pub struct LoginStarted {
    id: String,
    options: RequestChallengeResponse,
}

#[derive(Deserialize)]
pub struct FinishLogin {
    id: String,
    credential: PublicKeyCredential,
}

pub async fn start_pairing(
    State(access): State<Access>,
    Json(StartPairing { code }): Json<StartPairing>,
) -> Result<Json<CreationChallengeResponse>, StatusCode> {
    let options = unblocked(move || access.start_pairing(&code)).await?;
    Ok(Json(options?))
}

pub async fn finish_pairing(
    State(access): State<Access>,
    Json(request): Json<FinishPairing>,
) -> Result<impl IntoResponse, StatusCode> {
    let FinishPairing {
        code,
        name,
        credential,
    } = request;
    let session = unblocked(move || access.finish_pairing(&code, &name, &credential)).await?;
    Ok(logged_in(&session?))
}

pub async fn start_login(
    source: Source,
    State(access): State<Access>,
) -> Result<Json<LoginStarted>, StatusCode> {
    let (id, options) = unblocked(move || access.start_login(source)).await??;
    Ok(Json(LoginStarted { id, options }))
}

pub async fn finish_login(
    State(access): State<Access>,
    Json(FinishLogin { id, credential }): Json<FinishLogin>,
) -> Result<impl IntoResponse, StatusCode> {
    let session = unblocked(move || access.finish_login(&id, &credential)).await?;
    Ok(logged_in(&session?))
}

fn logged_in(session: &str) -> impl IntoResponse + use<> {
    let cookie = session_cookie::containing(session);
    (StatusCode::NO_CONTENT, [(SET_COOKIE, cookie)])
}

impl From<PairingError> for StatusCode {
    fn from(error: PairingError) -> Self {
        match error {
            PairingError::Refused => Self::FORBIDDEN,
            PairingError::UnusableName => Self::BAD_REQUEST,
            PairingError::NameTaken => Self::CONFLICT,
            PairingError::NotSaved(error) => not_saved(&error),
        }
    }
}

impl From<LoginError> for StatusCode {
    fn from(error: LoginError) -> Self {
        match error {
            LoginError::Expired => Self::GONE,
            LoginError::Refused => Self::UNAUTHORIZED,
            LoginError::NotSaved(error) => not_saved(&error),
        }
    }
}

fn not_saved(error: &io::Error) -> StatusCode {
    eprintln!("The paired phones could not be saved: {error}");
    StatusCode::INTERNAL_SERVER_ERROR
}
