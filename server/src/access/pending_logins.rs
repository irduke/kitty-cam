//! Logins that have started and not finished.

use std::{
    collections::VecDeque,
    time::{Duration, SystemTime},
};

use super::secret::{SecretHash, new_secret};

const LIFETIME: Duration = Duration::from_secs(5 * 60);

/// Anyone can start a login, so when there are too many, the oldest makes way.
const MAX_PENDING: usize = 1000;

pub struct PendingLogins<Challenge>(VecDeque<Pending<Challenge>>);

struct Pending<Challenge> {
    id: SecretHash,
    expires_at: SystemTime,
    challenge: Challenge,
}

impl<Challenge> PendingLogins<Challenge> {
    pub fn new() -> Self {
        Self(VecDeque::new())
    }

    /// Remembers the challenge, and returns the id to finish with.
    pub fn add(&mut self, challenge: Challenge, now: SystemTime) -> String {
        self.0.retain(|pending| now < pending.expires_at);
        if self.0.len() == MAX_PENDING {
            self.0.pop_front();
        }
        let (secret, id) = new_secret();
        self.0.push_back(Pending {
            id,
            expires_at: now + LIFETIME,
            challenge,
        });
        secret
    }

    /// Returns the challenge, which works only once.
    pub fn take(&mut self, id: &str, now: SystemTime) -> Option<Challenge> {
        let index = self.0.iter().position(|pending| pending.id.matches(id))?;
        let pending = self.0.remove(index)?;
        (now < pending.expires_at).then_some(pending.challenge)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_login_can_be_finished_only_once() {
        let now = SystemTime::now();
        let mut logins = PendingLogins::new();
        let (one, two) = (logins.add("one", now), logins.add("two", now));
        assert_eq!(logins.take(&two, now), Some("two"));
        assert_eq!(logins.take(&two, now), None);
        assert_eq!(logins.take(&one, now), Some("one"));
    }

    #[test]
    fn a_login_expires_after_five_minutes() {
        let now = SystemTime::now();
        let mut logins = PendingLogins::new();
        let (one, two) = (logins.add("one", now), logins.add("two", now));
        let almost = now + Duration::from_secs(5 * 60 - 1);
        assert_eq!(logins.take(&one, almost), Some("one"));
        assert_eq!(logins.take(&two, now + LIFETIME), None);
    }

    #[test]
    fn a_flood_pushes_out_the_oldest_and_takes_no_more_memory() {
        let now = SystemTime::now();
        let mut logins = PendingLogins::new();
        let oldest = logins.add(0, now);
        let ids: Vec<_> = (1..=MAX_PENDING).map(|n| logins.add(n, now)).collect();
        assert_eq!(logins.0.len(), MAX_PENDING);
        assert_eq!(logins.take(&oldest, now), None);
        assert_eq!(logins.take(&ids[0], now), Some(1));
    }
}
