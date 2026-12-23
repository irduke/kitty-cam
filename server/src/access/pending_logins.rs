//! Logins that have started and not finished. Anyone can start one, so there are limits.

use std::{
    collections::HashMap,
    time::{Duration, SystemTime},
};

use super::{
    secret::{SecretHash, new_secret},
    source::Source,
};

const LIFETIME: Duration = Duration::from_secs(5 * 60);

/// Enough for a household behind one address. More push out the oldest from that source.
const MAX_PER_SOURCE: usize = 8;
/// More push out the oldest from whichever source has the most.
const MAX_PENDING: usize = 1000;

/// In the order they started.
pub struct PendingLogins<Challenge>(Vec<Pending<Challenge>>);

struct Pending<Challenge> {
    id: SecretHash,
    source: Source,
    expires_at: SystemTime,
    challenge: Challenge,
}

impl<Challenge> PendingLogins<Challenge> {
    pub fn new() -> Self {
        Self(vec![])
    }

    /// Remembers the challenge, and returns the id to finish with.
    pub fn add(&mut self, challenge: Challenge, source: Source, now: SystemTime) -> String {
        self.0.retain(|pending| now < pending.expires_at);
        self.make_room_for(source);
        let (typed, id) = new_secret();
        self.0.push(Pending {
            id,
            source,
            expires_at: now + LIFETIME,
            challenge,
        });
        typed
    }

    /// Returns the challenge, which works only once.
    pub fn take(&mut self, id: &str, now: SystemTime) -> Option<Challenge> {
        let id = SecretHash::of(id)?;
        let index = self.0.iter().position(|pending| pending.id == id)?;
        let pending = self.0.remove(index);
        (now < pending.expires_at).then_some(pending.challenge)
    }

    fn make_room_for(&mut self, source: Source) {
        let mut counts = HashMap::<Source, usize>::new();
        for pending in &self.0 {
            *counts.entry(pending.source).or_default() += 1;
        }
        let pushed_out = if counts.get(&source) >= Some(&MAX_PER_SOURCE) {
            self.oldest(|from| from == source)
        } else if self.0.len() >= MAX_PENDING {
            let most = counts.values().max();
            self.oldest(|from| counts.get(&from) == most)
        } else {
            None
        };
        if let Some(index) = pushed_out {
            self.0.remove(index);
        }
    }

    fn oldest(&self, is_from: impl Fn(Source) -> bool) -> Option<usize> {
        self.0.iter().position(|pending| is_from(pending.source))
    }
}

#[cfg(test)]
mod tests {
    use std::net::{IpAddr, Ipv4Addr};

    use super::*;

    fn source(number: usize) -> Source {
        IpAddr::from(Ipv4Addr::from_bits(number as u32)).into()
    }

    #[test]
    fn a_login_can_be_finished_only_once() {
        let now = SystemTime::now();
        let mut logins = PendingLogins::new();
        let [one, two] = ["one", "two"].map(|login| logins.add(login, source(1), now));
        assert_eq!(logins.take(&two, now), Some("two"));
        assert_eq!(logins.take(&two, now), None);
        assert_eq!(logins.take(&one, now), Some("one"));
    }

    #[test]
    fn a_login_expires_after_five_minutes() {
        let now = SystemTime::now();
        let mut logins = PendingLogins::new();
        let [one, two] = ["one", "two"].map(|login| logins.add(login, source(1), now));
        let almost = now + Duration::from_secs(5 * 60 - 1);
        assert_eq!(logins.take(&one, almost), Some("one"));
        assert_eq!(logins.take(&two, now + LIFETIME), None);
    }

    #[test]
    fn a_source_pushes_out_only_its_own_oldest() {
        let now = SystemTime::now();
        let mut logins = PendingLogins::new();
        let owner = logins.add(0, source(0), now);
        let flood: Vec<_> = (1..=MAX_PER_SOURCE + 1)
            .map(|login| logins.add(login, source(1), now))
            .collect();
        assert_eq!(logins.0.len(), 1 + MAX_PER_SOURCE);
        assert_eq!(logins.take(&flood[0], now), None);
        assert_eq!(logins.take(&flood[1], now), Some(2));
        assert_eq!(logins.take(&owner, now), Some(0));
    }

    #[test]
    fn a_flood_from_many_sources_pushes_out_those_with_the_most() {
        let now = SystemTime::now();
        let mut logins = PendingLogins::new();
        let owner = logins.add(0, source(0), now);
        for login in 1..=MAX_PENDING * 2 {
            logins.add(login, source(1 + login % 200), now);
        }
        assert_eq!(logins.0.len(), MAX_PENDING, "memory is limited");
        assert_eq!(logins.take(&owner, now), Some(0));
    }
}
