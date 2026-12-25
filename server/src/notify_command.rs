//! `kittycam notify`, over a socket of its own that other users may be allowed to open. It
//! understands nothing else.
//!
//! The socket is `notify.sock` in the data directory, except that the usual one,
//! `/var/lib/kittycam`, is closed to others, so its socket is `/run/kittycam/notify.sock`.

use std::{io, path::Path};

use serde::{Deserialize, Serialize};

use crate::notifications::Notifier;

/// A notification as someone typed it.
#[derive(Clone, Serialize, Deserialize)]
pub struct Request {
    pub title: String,
    pub body: String,
    pub silent: bool,
}

/// What to tell the sender, or why the command failed.
type Reply = Result<String, String>;

/// Sends the request to the service that uses `data_dir`, and returns what to tell the sender.
pub fn send(_data_dir: &Path, _request: &Request) -> io::Result<String> {
    Err(io::Error::other("notify does not work yet"))
}

/// Starts taking requests from every user who may open the socket.
pub fn listen(_data_dir: &Path, _notifier: Notifier) -> io::Result<()> {
    Ok(())
}

/// Decides what each user may send, and learns about it.
pub struct Desk {
    notifier: Notifier,
}

impl Desk {
    pub fn new(notifier: Notifier) -> Self {
        Self { notifier }
    }

    /// Does what the user with this id asks for. Root has the id 0.
    pub async fn answer(&self, _uid: u32, _request: Request) -> Reply {
        Ok(String::new())
    }
}
