//! The cats' visits, and the clips of them.

use axum::{
    Json,
    body::Body,
    extract::{Path, State},
    http::{StatusCode, header},
    response::IntoResponse,
};
use serde::Serialize;
use serde_json::{Value, json};
use tokio_util::io::ReaderStream;

use super::unblocked;
use crate::{
    cats::{
        clips,
        history::{History, Recent},
    },
    pass::Pass,
    problem_log::write_line,
};

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Listed {
    #[serde(flatten)]
    visit: Recent,
    has_clip: bool,
}

/// The pass comes first, so that only a logged-in phone learns whether there are any.
pub async fn list(
    _: Pass,
    State(history): State<Option<History>>,
) -> Result<Json<Value>, StatusCode> {
    let history = history.ok_or(StatusCode::NOT_FOUND)?;
    let visits = history.recent();
    let visits: Vec<_> = unblocked(move || {
        let listed = visits.into_iter().map(|visit| Listed {
            has_clip: clips::exists(history.data_dir(), visit.start),
            visit,
        });
        listed.collect()
    })
    .await?;
    Ok(Json(json!({ "visits": visits })))
}

/// How much of a clip is held in memory for each who asks for it.
const PIECE: usize = 64 * 1024;

/// The pass comes first here too. The start is only ever read as a number, so that it cannot name
/// any other file.
pub async fn clip(
    _: Pass,
    State(history): State<Option<History>>,
    Path(start): Path<String>,
) -> Result<impl IntoResponse, StatusCode> {
    let history = history.ok_or(StatusCode::NOT_FOUND)?;
    let start: u64 = start.parse().map_err(|_| StatusCode::NOT_FOUND)?;
    let clip = unblocked(move || clips::open(history.data_dir(), start)).await?;
    let clip = clip.map_err(|error| {
        let problem = format_args!("A clip could not be read: {error}");
        write_line(std::io::stderr(), problem);
        StatusCode::INTERNAL_SERVER_ERROR
    })?;
    let (clip, length) = clip.ok_or(StatusCode::NOT_FOUND)?;
    let headers = [
        (header::CONTENT_TYPE, "video/mp4".to_owned()),
        (header::CONTENT_LENGTH, length.to_string()),
    ];
    let clip = ReaderStream::with_capacity(tokio::fs::File::from_std(clip), PIECE);
    Ok((headers, Body::from_stream(clip)))
}
