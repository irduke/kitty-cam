//! A paired phone and its logins.

use std::time::{Duration, SystemTime};

use serde::{Deserialize, Serialize};
use webauthn_rs::prelude::{Passkey, Uuid};

use super::secret::{SecretHash, new_secret};
use crate::pass::Pass;

pub const SESSION_LIFETIME: Duration = Duration::from_secs(24 * 60 * 60);
const MAX_NAME_LENGTH: usize = 40;

#[derive(Clone, Serialize, Deserialize)]
pub struct Phone {
    pub name: String,
    pub user_id: Uuid,
    pub passkey: Passkey,
    sessions: Vec<Session>,
    /// Lets the phone watch. Every copy of the phone has the same one.
    #[serde(skip)]
    pub pass: Pass,
}

#[derive(Clone, Serialize, Deserialize)]
struct Session {
    token: SecretHash,
    expires_at: SystemTime,
}

impl Phone {
    pub fn new(name: String, user_id: Uuid, passkey: Passkey) -> Self {
        Self {
            name,
            user_id,
            passkey,
            sessions: vec![],
            pass: Pass::new(),
        }
    }

    /// Starts a session and returns its token.
    pub fn log_in(&mut self, now: SystemTime) -> String {
        let (secret, token) = new_secret();
        self.sessions.retain(|session| now < session.expires_at);
        self.sessions.push(Session {
            token,
            expires_at: now + SESSION_LIFETIME,
        });
        secret
    }

    pub fn is_logged_in(&self, token: &str, now: SystemTime) -> bool {
        self.sessions
            .iter()
            .any(|session| now < session.expires_at && session.token.matches(token))
    }
}

/// Tidies a name that someone typed, or returns nothing if it cannot be used. Names are
/// printed in the owner's terminal, where control characters could do harm.
pub fn usable_name(typed: &str) -> Option<String> {
    let name = typed.trim();
    let is_usable = !name.is_empty()
        && name.chars().count() <= MAX_NAME_LENGTH
        && !typed.contains(char::is_control);
    is_usable.then(|| name.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_tidied() {
        assert_eq!(usable_name(" My iPhone "), Some("My iPhone".to_owned()));
    }

    #[test]
    fn the_length_limit_counts_characters() {
        assert!(usable_name(&"🐈".repeat(40)).is_some());
        assert!(usable_name(&"x".repeat(41)).is_none());
    }

    #[test]
    fn control_characters_are_refused_anywhere() {
        for name in ["\u{1b}[2J", "a\nb", "a\u{9b}2J", "a\u{7f}", "a\n"] {
            assert_eq!(usable_name(name), None, "{name:?}");
        }
    }
}
