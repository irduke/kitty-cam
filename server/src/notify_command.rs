//! `kittycam notify`, over a socket of its own that other users may be allowed to open. It
//! understands nothing else.
//!
//! The socket is `notify.sock` in the data directory, except that the usual one,
//! `/var/lib/kittycam`, is closed to others, so its socket is `/run/kittycam/notify.sock`.

use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::{Mutex, PoisonError},
    time::Duration,
};

use rustix::net::sockopt::socket_peercred;
use serde::{Deserialize, Serialize};
use tokio::runtime::Handle;

use crate::{
    USUAL_DATA_DIR,
    allowance::Allowance,
    command_socket::{self, Reply},
    notifications::{Delivery, Notification, Notifier},
    problem_log::write_line,
};

const SOCKET: &str = "notify.sock";
/// Made by systemd, and open to the service's group.
const RUNTIME_DIR: &str = "/run/kittycam";
const ROOT: u32 = 0;
/// Enough to try things out, and too little to be a nuisance for long.
const AT_ONCE: u32 = 10;
const ONE_MORE_AFTER: Duration = Duration::from_secs(3 * 60);

/// A notification as someone typed it.
#[derive(Clone, Serialize, Deserialize)]
pub struct Request {
    pub title: String,
    pub body: String,
    pub silent: bool,
}

/// Sends the request to the service that uses `data_dir`, and returns what to tell the sender.
pub fn send(data_dir: &Path, request: &Request) -> io::Result<String> {
    // Much too long a text would not even reach the service, so this says why at once.
    Notification::new(&request.title, &request.body, request.silent).map_err(io::Error::other)?;
    command_socket::send(&socket(data_dir), request)
}

/// Starts taking requests from every user who may open the socket.
pub fn listen(data_dir: &Path, notifier: Notifier) -> io::Result<()> {
    let desk = Desk::new(notifier);
    let runtime = Handle::current();
    command_socket::listen(&socket(data_dir), 0o660, move |request, sender| {
        // The kernel says who is there, so nobody can pretend to be someone else.
        let uid = socket_peercred(sender)?.uid.as_raw();
        Ok(runtime.block_on(desk.answer(uid, request)))
    })
}

fn socket(data_dir: &Path) -> PathBuf {
    let is_usual = data_dir == Path::new(USUAL_DATA_DIR);
    let directory = if is_usual {
        Path::new(RUNTIME_DIR)
    } else {
        data_dir
    };
    directory.join(SOCKET)
}

/// Decides what each user may send, and learns about it.
pub struct Desk {
    notifier: Notifier,
    /// Shared by everyone but root.
    allowance: Mutex<Allowance>,
}

impl Desk {
    pub fn new(notifier: Notifier) -> Self {
        Self {
            notifier,
            allowance: Mutex::new(Allowance::new(AT_ONCE, ONE_MORE_AFTER)),
        }
    }

    /// Does what the user with this id asks for. Root has the id 0.
    pub async fn answer(&self, uid: u32, request: Request) -> Reply {
        let Request {
            title,
            body,
            silent,
        } = request;
        let notification = Notification::new(&title, &body, silent)?;
        if let Some(problem) = self.notifier.problem() {
            return Err(problem.to_owned());
        }
        if uid != ROOT {
            self.allow_one_more()?;
        }
        let deliveries = self.notifier.send(&notification).await;
        let summary = summary(&deliveries);
        let sender = user_name(uid);
        let line = format_args!("{sender} sent {title:?}: {summary}");
        write_line(io::stdout(), line);
        let reply = format!("{title:?}: {summary}");
        // Others may not list the phones, so they only learn how many there are.
        Ok(match uid {
            ROOT => reply + &each(&deliveries),
            _ => reply,
        })
    }

    fn allow_one_more(&self) -> Result<(), String> {
        let mut allowance = self
            .allowance
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        allowance.try_take().map_err(|wait| {
            let minutes = wait.as_secs_f64() / 60.0;
            format!(
                "Too many notifications. Try again in {} min.",
                minutes.ceil()
            )
        })
    }
}

fn summary(deliveries: &[Delivery]) -> String {
    if deliveries.is_empty() {
        return "no phone has notifications on".into();
    }
    let accepted = deliveries.iter().filter(|delivery| delivery.result.is_ok());
    let (accepted, all) = (accepted.count(), deliveries.len());
    let phones = if all == 1 { "phone" } else { "phones" };
    format!("accepted for {accepted} of {all} {phones}")
}

/// One line for each phone.
fn each(deliveries: &[Delivery]) -> String {
    let lines = deliveries.iter().map(|Delivery { phone, result }| {
        let outcome = result.as_ref().map_or_else(String::as_str, |()| "accepted");
        format!("\n{phone}: {outcome}")
    });
    lines.collect()
}

fn user_name(uid: u32) -> String {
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
            assert_eq!(socket(Path::new(data_dir)), Path::new(expected));
        }
    }

    #[test]
    fn users_are_named_in_the_log() {
        let users = "root:x:0:0::/root:/bin/sh\nclaude:x:1000:100::/home/claude:/bin/sh\n";
        assert_eq!(name_in(users, 1000), Some("claude"));
        assert_eq!(name_in(users, 100), None);
    }
}
