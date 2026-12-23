//! Waiting for a yes-or-no question to get another answer.

use std::time::Duration;

use tokio::time::sleep;

const ASK_EVERY: Duration = Duration::from_secs(1);

/// Waits until `wanted` answers `answer`.
pub async fn until(wanted: &impl Fn() -> bool, answer: bool) {
    while wanted() != answer {
        sleep(ASK_EVERY).await;
    }
}
