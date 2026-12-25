//! Allows a few attempts at once, and then one now and then.

use std::{
    sync::{Mutex, PoisonError},
    time::Duration,
};

use tokio::time::{Instant, sleep};

#[derive(Clone)]
pub struct Allowance {
    at_once: u32,
    one_more_after: Duration,
    /// When there will be as many attempts left as there can be.
    full_at: Instant,
}

impl Allowance {
    pub fn new(at_once: u32, one_more_after: Duration) -> Self {
        Self {
            at_once,
            one_more_after,
            full_at: Instant::now(),
        }
    }

    /// Waits until another attempt is allowed.
    pub async fn take(&mut self) {
        while let Err(wait) = self.try_take() {
            sleep(wait).await;
        }
    }

    /// Takes an attempt if one is allowed now, or says how long until then.
    pub fn try_take(&mut self) -> Result<(), Duration> {
        let now = Instant::now();
        let used = self.full_at.saturating_duration_since(now);
        let wait = used.saturating_sub(self.one_more_after * (self.at_once - 1));
        if !wait.is_zero() {
            return Err(wait);
        }
        self.full_at = self.full_at.max(now) + self.one_more_after;
        Ok(())
    }
}

/// Takes an attempt from an allowance that several senders share, or tells the sender of too many
/// `things` when to try again.
pub fn take_shared(allowance: &Mutex<Allowance>, things: &str) -> Result<(), String> {
    let mut allowance = allowance.lock().unwrap_or_else(PoisonError::into_inner);
    allowance.try_take().map_err(|wait| {
        let minutes = (wait.as_secs_f64() / 60.0).ceil();
        format!("Too many {things}. Try again in {minutes} min.")
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const AT_ONCE: u32 = 5;
    const ONE_MORE_AFTER: Duration = Duration::from_secs(12 * 60);

    #[tokio::test(start_paused = true)]
    async fn allows_a_few_attempts_at_once_and_then_one_at_a_time() {
        let mut allowance = Allowance::new(AT_ONCE, ONE_MORE_AFTER);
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

    #[tokio::test(start_paused = true)]
    async fn refuses_at_once_and_says_how_long_to_wait() {
        let mut allowance = Allowance::new(1, ONE_MORE_AFTER);
        assert_eq!(allowance.try_take(), Ok(()));
        sleep(Duration::from_secs(60)).await;
        let wait = ONE_MORE_AFTER - Duration::from_secs(60);
        assert_eq!(allowance.try_take(), Err(wait));
        sleep(wait).await;
        assert_eq!(allowance.try_take(), Ok(()), "refusals cost nothing");
    }
}
