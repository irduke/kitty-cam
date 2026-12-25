//! `kittycam notify`, over a socket of its own, `notify.sock`, that other users may be allowed to
//! open. It understands nothing else.

use std::{
    io,
    path::Path,
    sync::{Mutex, PoisonError},
    time::Duration,
};

use serde::{Deserialize, Serialize};

use crate::{
    allowance::Allowance,
    command_socket::{self, Reply},
    notifications::{Delivery, Notification, Notifier},
    problem_log::write_line,
    shared_socket::{self, user_name},
};

const SOCKET: &str = "notify.sock";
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
    command_socket::send(&shared_socket::path(data_dir, SOCKET), request)
}

/// Starts taking requests from every user who may open the socket.
pub fn listen(data_dir: &Path, notifier: Notifier) -> io::Result<()> {
    let desk = Desk::new(notifier);
    shared_socket::listen(data_dir, SOCKET, async move |uid, request| {
        desk.answer(uid, request).await
    })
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
