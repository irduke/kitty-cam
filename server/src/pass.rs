//! Permission to watch.

use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

/// Lets its holder watch until it is revoked. Clones are the same pass.
#[derive(Clone, Default)]
pub struct Pass {
    revoked: Arc<AtomicBool>,
}

impl Pass {
    pub fn new() -> Self {
        Self::default()
    }

    /// Takes the permission back for good.
    pub fn revoke(&self) {
        self.revoked.store(true, Ordering::Release);
    }

    pub fn is_revoked(&self) -> bool {
        self.revoked.load(Ordering::Acquire)
    }

    pub fn is_same_as(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.revoked, &other.revoked)
    }
}
