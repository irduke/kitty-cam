//! Stub of `kittycam film`: `answer` does nothing yet.

use serde::{Deserialize, Serialize};

use crate::{command_socket::Reply, viewers::Viewers};

#[derive(Clone, Serialize, Deserialize)]
pub struct Request {
    pub minutes: u8,
}

/// Does what the user with this id asks for.
pub async fn answer(_viewers: &Viewers, _uid: u32, _request: Request) -> Reply {
    Ok(String::new())
}
