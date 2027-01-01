//! `kittycam wrap-up`, one notification about the cats' visits that none has told of yet.

use std::{io, time::Duration};

use tokio::task::spawn_blocking;

use crate::{
    cats::{
        clips,
        history::{History, Untold},
    },
    command_socket::Reply,
    notifications::{Notification, Notifier},
    notify_command::summary,
    problem_log::write_line,
};

const NOT_KEPT: &str = "kitty-cam only keeps visits while it looks for cats all day.";

/// Sends one notification about the visits in `history`, which is there while cats are looked for
/// all day. They count as told once a phone's push service takes it, or no phone wants it. Else
/// they are left for another try. Two at once could tell a visit twice.
pub async fn wrap_up(history: Option<&History>, notifier: &Notifier, silent: bool) -> Reply {
    let history = history.ok_or(NOT_KEPT)?.clone();
    let untold = history.untold();
    if untold.is_empty() {
        return Ok("No visits to tell of.".into());
    }
    if let Some(problem) = notifier.problem() {
        return Err(problem.to_owned());
    }
    let mut body = in_words(&untold);
    // With clips to see, a tap plays them from the first of these visits on.
    let part = if any_has_clip(&history, &untold).await {
        body.push_str(" Tap to watch.");
        let first = untold.iter().map(|visit| visit.start).min();
        format!("clips={}", first.unwrap_or_default())
    } else {
        "visits".to_owned()
    };
    let notification = Notification::new("Cat wrap-up", &body, silent)?;
    let deliveries = notifier.send(&notification.opening(part)).await;
    let outcome = format!("Cat wrap-up: {}", summary(&deliveries));
    write_line(io::stdout(), &outcome);
    let is_taken = deliveries.iter().any(|delivery| delivery.result.is_ok());
    if !is_taken && !deliveries.is_empty() {
        return Err(outcome);
    }
    history.tell(&untold);
    // A failure to save is logged, and does not undo that the phones were told.
    let _ = spawn_blocking(move || history.save()).await;
    Ok(outcome)
}

async fn any_has_clip(history: &History, visits: &[Untold]) -> bool {
    let data_dir = history.data_dir().to_owned();
    let starts: Vec<_> = visits.iter().map(|visit| visit.start).collect();
    let found = spawn_blocking(move || {
        starts
            .into_iter()
            .any(|start| clips::exists(&data_dir, start))
    });
    // Without an answer, the list is still there to open.
    found.await.unwrap_or_default()
}

/// Such as "5 visits, the longest 42 min.".
fn in_words(visits: &[Untold]) -> String {
    let longest = visits.iter().filter_map(|visit| visit.length).max();
    let (count, which) = match visits.len() {
        1 => ("1 visit".to_owned(), ""),
        more => (format!("{more} visits"), "the longest "),
    };
    match longest {
        Some(longest) => format!("{count}, {which}{}.", lasting(longest)),
        None => format!("{count}."),
    }
}

fn lasting(length: Duration) -> String {
    let minutes = length.as_secs() / 60;
    match (minutes / 60, minutes % 60) {
        (0, 0) => "under a minute".into(),
        (0, minutes) => format!("{minutes} min"),
        (hours, 0) => format!("{hours} h"),
        (hours, minutes) => format!("{hours} h {minutes} min"),
    }
}
