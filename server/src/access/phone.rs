//! A paired phone and its logins.

use std::time::{Duration, SystemTime};

use serde::{Deserialize, Serialize};
use webauthn_rs::prelude::{Passkey, Uuid};

use super::secret::{SecretHash, new_secret};
use crate::{allowance::Allowance, notifications::Subscription, pass::Pass};

pub const SESSION_LIFETIME: Duration = Duration::from_secs(24 * 60 * 60);
const MAX_NAME_LENGTH: usize = 40;
/// Logging in again usually means that the last session is gone.
const MAX_SESSIONS: usize = 4;
/// Subscribing again usually means that the last subscription is gone.
const MAX_SUBSCRIPTIONS: usize = 4;
/// A phone needs a new subscription only now and then.
const CHANGES_AT_ONCE: u32 = 10;
const ONE_MORE_CHANGE_AFTER: Duration = Duration::from_secs(60);

#[derive(Clone, Serialize, Deserialize)]
pub struct Phone {
    pub name: String,
    pub user_id: Uuid,
    pub passkey: Passkey,
    sessions: Vec<Session>,
    /// Where this phone gets notifications, oldest first.
    #[serde(default)]
    pub subscriptions: Vec<Subscription>,
    /// Limits how often the phone may change them.
    #[serde(skip, default = "allowance_for_changes")]
    pub changes: Allowance,
    /// Lets the phone watch. Every copy of the phone has the same one.
    #[serde(skip)]
    pass: Pass,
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
            subscriptions: vec![],
            changes: allowance_for_changes(),
            pass: Pass::new(),
        }
    }

    /// Starts a session and returns its token. Only the newest few sessions are kept.
    pub fn log_in(&mut self, now: SystemTime) -> String {
        let (secret, token) = new_secret();
        self.sessions.retain(|session| now < session.expires_at);
        let excess = (self.sessions.len() + 1).saturating_sub(MAX_SESSIONS);
        self.sessions.drain(..excess);
        self.sessions.push(Session {
            token,
            expires_at: now + SESSION_LIFETIME,
        });
        secret
    }

    /// Lets the holder of this session watch for as long as it lasts.
    pub fn pass(&self, token: &SecretHash, now: SystemTime) -> Option<Pass> {
        let mut sessions = self.sessions.iter();
        let session = sessions.find(|session| session.token == *token)?;
        let time_left = session.expires_at.duration_since(now).ok()?;
        (!time_left.is_zero()).then(|| self.pass.ending_in(time_left))
    }

    /// Whether the holder of this pass is this phone.
    pub fn holds(&self, pass: &Pass) -> bool {
        self.pass.is_same_as(pass)
    }

    /// Replaces a subscription for the same endpoint. Only the newest few are kept.
    pub fn subscribe(&mut self, new: Subscription) {
        self.subscriptions
            .retain(|old| old.endpoint != new.endpoint);
        let excess = (self.subscriptions.len() + 1).saturating_sub(MAX_SUBSCRIPTIONS);
        self.subscriptions.drain(..excess);
        self.subscriptions.push(new);
    }

    /// Ends every session, and all that was allowed because of them.
    pub fn lock_out(self) {
        self.pass.revoke();
    }
}

fn allowance_for_changes() -> Allowance {
    Allowance::new(CHANGES_AT_ONCE, ONE_MORE_CHANGE_AFTER)
}

/// Tidies a name that someone typed, or returns nothing if it cannot be used. Names are
/// printed in the owner's terminal, where control characters could do harm, and where invisible
/// ones could make a phone look like another.
pub fn usable_name(typed: &str) -> Option<String> {
    let name = typed.trim();
    let is_usable = !name.is_empty()
        && name.chars().count() <= MAX_NAME_LENGTH
        && !typed.contains(|c: char| c.is_control() || is_invisible(c));
    is_usable.then(|| name.to_owned())
}

/// Whether a character takes no space, or changes the direction of those around it.
fn is_invisible(character: char) -> bool {
    matches!(
        character,
        '\u{ad}'
            | '\u{34f}'
            | '\u{61c}'
            | '\u{180e}'
            | '\u{200b}'..='\u{200f}'
            | '\u{202a}'..='\u{202e}'
            | '\u{2060}'..='\u{206f}'
            | '\u{feff}'
            | '\u{fff9}'..='\u{fffb}'
            | '\u{e0000}'..='\u{e007f}'
    )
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

    #[test]
    fn characters_that_hide_or_reorder_others_are_refused() {
        for name in [
            "Mi\u{200b}ne",
            "\u{202e}eniM",
            "\u{2067}Mine",
            "Mine\u{feff}",
        ] {
            assert_eq!(usable_name(name), None, "{name:?}");
        }
        for name in ["Zoë", "קטי", "猫", "❤\u{fe0f}"] {
            assert!(usable_name(name).is_some(), "{name}");
        }
    }
}
