//! The code that lets one new phone in.

use std::time::{Duration, SystemTime};

use webauthn_rs::prelude::{PasskeyRegistration, Uuid};

use super::secret::{SecretHash, new_secret};

const LIFETIME: Duration = Duration::from_secs(10 * 60);

pub struct PairingCode {
    secret: SecretHash,
    expires_at: SystemTime,
    /// The same for every attempt, so that a phone which tries again replaces its passkey
    /// instead of keeping a second one that does not work.
    pub user_id: Uuid,
    pub attempt: Option<Attempt>,
}

/// A phone that has begun to pair, under a name that is free to use.
pub struct Attempt {
    pub name: String,
    pub registration: PasskeyRegistration,
}

impl PairingCode {
    /// Returns the code to type and what to remember of it.
    pub fn new(now: SystemTime) -> (String, Self) {
        let (typed, secret) = new_secret();
        let code = Self {
            secret,
            expires_at: now + LIFETIME,
            user_id: Uuid::new_v4(),
            attempt: None,
        };
        (typed, code)
    }

    pub fn accepts(&self, typed: &str, now: SystemTime) -> bool {
        self.is_live(now) && SecretHash::of(typed).as_ref() == Some(&self.secret)
    }

    pub fn is_live(&self, now: SystemTime) -> bool {
        now < self.expires_at
    }
}
