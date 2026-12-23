//! Permission to watch.

use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

/// Lets its holder watch until it is revoked or its time is up.
#[derive(Clone, Default)]
pub struct Pass {
    revoked: Arc<AtomicBool>,
    ends_at: Option<Instant>,
}

impl Pass {
    /// A pass that lasts until it is revoked.
    pub fn new() -> Self {
        Self::default()
    }

    /// The same pass, for a limited time.
    pub fn ending_in(&self, time: Duration) -> Self {
        Self {
            revoked: Arc::clone(&self.revoked),
            ends_at: Some(Instant::now() + time),
        }
    }

    /// Takes the permission back for good, from everyone with the same pass.
    pub fn revoke(&self) {
        self.revoked.store(true, Ordering::Release);
    }

    pub fn is_valid(&self, now: Instant) -> bool {
        !self.revoked.load(Ordering::Acquire) && self.ends_at.is_none_or(|end| now < end)
    }

    /// Whether revoking one also revokes the other.
    pub fn is_same_as(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.revoked, &other.revoked)
    }
}
