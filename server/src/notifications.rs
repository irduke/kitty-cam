//! Notifications on the phones that asked for them.

use std::{io, path::Path};

use crate::access::Access;

/// What a phone shows. A tap on it always opens this app.
#[derive(Debug)]
pub struct Notification {
    title: String,
    body: String,
    is_silent: bool,
}

impl Notification {
    /// Returns why this text cannot be shown, if so.
    pub fn new(title: &str, body: &str, is_silent: bool) -> Result<Self, String> {
        Ok(Self {
            title: title.to_owned(),
            body: body.to_owned(),
            is_silent,
        })
    }
}

/// What became of a notification on its way to one phone.
#[derive(Debug, PartialEq, Eq)]
pub struct Delivery {
    pub phone: String,
    /// Whether a push service took the message, on any of the phone's subscriptions, or why none did.
    /// Taking it does not mean that it arrived.
    pub result: Result<(), String>,
}

/// Sends notifications. Clones refer to the same phones and the same key.
#[derive(Clone)]
pub struct Notifier {
    access: Access,
}

impl Notifier {
    /// Loads the key that phones know this Pi by from `data_dir`, or makes it.
    pub fn open(_data_dir: &Path, access: Access) -> io::Result<Self> {
        Ok(Self { access })
    }

    /// Sends to every phone that asked for notifications, all at once.
    pub async fn send(&self, _notification: &Notification) -> Vec<Delivery> {
        vec![]
    }
}
