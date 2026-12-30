//! Waiting for a yes-or-no question to get another answer.

use std::{future::pending, time::Duration};

use tokio::{sync::watch, time::sleep};

const ASK_EVERY: Duration = Duration::from_secs(1);

/// Waits until `wanted` answers `answer`.
pub async fn until(wanted: &impl Fn() -> bool, answer: bool) {
    while wanted() != answer {
        sleep(ASK_EVERY).await;
    }
}

/// Waits until `answer` is `awaited`, for an answer that says when it changes. Waits for ever once
/// nobody can change it any more.
pub async fn until_told(answer: &watch::Receiver<bool>, awaited: bool) {
    let mut answer = answer.clone();
    if answer.wait_for(|answer| *answer == awaited).await.is_err() {
        pending().await
    }
}
