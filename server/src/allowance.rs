//! Keeps attempts to get a certificate within the limits of Let's Encrypt.

use std::time::Duration;

use tokio::time::{Instant, sleep};

/// It allows five failures, and one more every twelve minutes.
const AT_ONCE: u32 = 5;
const ONE_MORE_AFTER: Duration = Duration::from_secs(12 * 60);

pub struct Allowance {
    /// When there will be as many attempts left as there can be.
    full_at: Instant,
}

impl Allowance {
    pub fn new() -> Self {
        Self {
            full_at: Instant::now(),
        }
    }

    /// Waits until another attempt is allowed.
    pub async fn take(&mut self) {
        let used = self.full_at.saturating_duration_since(Instant::now());
        sleep(used.saturating_sub(ONE_MORE_AFTER * (AT_ONCE - 1))).await;
        self.full_at = self.full_at.max(Instant::now()) + ONE_MORE_AFTER;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn allows_a_few_attempts_at_once_and_then_one_at_a_time() {
        let mut allowance = Allowance::new();
        let start = Instant::now();
        for _ in 0..AT_ONCE {
            allowance.take().await;
        }
        assert_eq!(start.elapsed(), Duration::ZERO);
        for more in 1..=3 {
            allowance.take().await;
            assert!(start.elapsed() >= ONE_MORE_AFTER * more);
            assert!(start.elapsed() < ONE_MORE_AFTER * more + Duration::from_secs(1));
        }

        sleep(ONE_MORE_AFTER * 100).await;
        let later = Instant::now();
        for _ in 0..AT_ONCE {
            allowance.take().await;
        }
        assert_eq!(later.elapsed(), Duration::ZERO);
    }
}
