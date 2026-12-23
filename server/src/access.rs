//! Who may watch: paired phones, their logins, and the codes that pair new ones.

use std::{io, path::Path, sync::Arc, time::SystemTime};

use url::Url;

/// Tells the time. Tests use one they control.
pub type Clock = Arc<dyn Fn() -> SystemTime + Send + Sync>;

/// No phone has this name.
#[derive(Debug, PartialEq, Eq)]
pub struct NoSuchPhone;

/// Decides who may watch. Clones refer to the same phones.
#[derive(Clone)]
pub struct Access;

impl Access {
    /// Loads the paired phones from `data_dir`, which is created if needed.
    /// `origin` is the address that phones open, and passkeys only work there.
    pub fn open(_data_dir: &Path, _origin: &Url, _clock: Clock) -> io::Result<Self> {
        Ok(Self)
    }

    /// Makes a code that pairs one phone within 10 minutes. Any earlier code stops working.
    pub fn new_pairing_code(&self) -> String {
        unimplemented!()
    }

    /// The names of the paired phones, in the order they were paired.
    pub fn phones(&self) -> Vec<String> {
        unimplemented!()
    }

    /// Whether anyone could be on their way in: a phone is paired, or a pairing code is live.
    pub fn expects_visitors(&self) -> bool {
        unimplemented!()
    }

    /// Forgets a phone, ends its logins and cuts its live video.
    pub fn revoke(&self, _name: &str) -> Result<(), NoSuchPhone> {
        unimplemented!()
    }
}
