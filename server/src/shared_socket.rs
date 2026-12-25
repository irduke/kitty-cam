//! Command sockets that users besides the service's own may be allowed to open.
//!
//! Each is in the data directory, except that the usual one, `/var/lib/kittycam`, is closed to
//! others, so its sockets are in `/run/kittycam`.

use std::{
    fs, io,
    path::{Path, PathBuf},
};

use rustix::net::sockopt::socket_peercred;
use serde::de::DeserializeOwned;
use tokio::runtime::Handle;

use crate::{
    USUAL_DATA_DIR,
    command_socket::{self, Reply},
};

/// Made by systemd, and open to the service's group.
const RUNTIME_DIR: &str = "/run/kittycam";
/// The user id that no limit holds back.
pub const ROOT: u32 = 0;

/// Where the socket called `name` is, for the service that uses `data_dir`.
pub fn path(data_dir: &Path, name: &str) -> PathBuf {
    let is_usual = data_dir == Path::new(USUAL_DATA_DIR);
    let directory = if is_usual {
        Path::new(RUNTIME_DIR)
    } else {
        data_dir
    };
    directory.join(name)
}

/// Starts answering every user who may open the socket called `name`, and tells `answer` the id of
/// whoever asks.
pub fn listen<Request: DeserializeOwned>(
    data_dir: &Path,
    name: &str,
    answer: impl AsyncFn(u32, Request) -> Reply + Send + 'static,
) -> io::Result<()> {
    let runtime = Handle::current();
    command_socket::listen(&path(data_dir, name), 0o660, move |request, sender| {
        // The kernel says who is there, so nobody can pretend to be someone else.
        let uid = socket_peercred(sender)?.uid.as_raw();
        Ok(runtime.block_on(answer(uid, request)))
    })
}

pub fn user_name(uid: u32) -> String {
    let users = fs::read_to_string("/etc/passwd").unwrap_or_default();
    name_in(&users, uid).map_or_else(|| format!("user {uid}"), str::to_owned)
}

/// Finds the name in the format of `/etc/passwd`.
fn name_in(users: &str, uid: u32) -> Option<&str> {
    users.lines().find_map(|line| {
        let mut fields = line.split(':');
        let name = fields.next()?;
        (fields.nth(1)?.parse() == Ok(uid)).then_some(name)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_usual_data_directory_has_its_socket_elsewhere() {
        for (data_dir, expected) in [
            ("/var/lib/kittycam", "/run/kittycam/notify.sock"),
            ("/var/lib/kittycam/", "/run/kittycam/notify.sock"),
            ("/tmp/data", "/tmp/data/notify.sock"),
        ] {
            assert_eq!(
                path(Path::new(data_dir), "notify.sock"),
                Path::new(expected)
            );
        }
    }

    #[test]
    fn users_are_named_in_the_log() {
        let users = "root:x:0:0::/root:/bin/sh\nclaude:x:1000:100::/home/claude:/bin/sh\n";
        assert_eq!(name_in(users, 1000), Some("claude"));
        assert_eq!(name_in(users, 100), None);
    }
}
