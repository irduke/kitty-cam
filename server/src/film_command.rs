//! `kittycam film`, over a socket of its own, `film.sock`, that other users may be allowed to
//! open. It understands nothing else, and gives nobody a picture.

use std::{io, path::Path, sync::Mutex, time::Duration};

use serde::{Deserialize, Serialize};

use crate::{
    allowance::{Allowance, take_shared},
    command_socket::{self, Reply},
    problem_log::write_line,
    shared_socket::{self, ROOT, user_name},
    viewers::{CannotWatch, Viewers},
};

const SOCKET: &str = "film.sock";
pub const MOST_MINUTES: u8 = 10;
/// Plenty for looking now and then, and too little to fill the log.
const AT_ONCE: u32 = 20;
const ONE_MORE_AFTER: Duration = Duration::from_secs(60);

/// How long someone wants the camera to film.
#[derive(Clone, Serialize, Deserialize)]
pub struct Request {
    pub minutes: u8,
}

/// Sends the request to the service that uses `data_dir`, and returns what to tell the sender.
pub fn send(data_dir: &Path, request: &Request) -> io::Result<String> {
    command_socket::send(&shared_socket::path(data_dir, SOCKET), request)
}

/// Starts taking requests from every user who may open the socket.
pub fn listen(data_dir: &Path, viewers: Viewers) -> io::Result<()> {
    let desk = Desk::new(viewers);
    shared_socket::listen(data_dir, SOCKET, async move |uid, request| {
        desk.answer(uid, request).await
    })
}

/// Does what users ask for.
pub struct Desk {
    viewers: Viewers,
    /// Shared by everyone but root.
    allowance: Mutex<Allowance>,
}

impl Desk {
    pub fn new(viewers: Viewers) -> Self {
        Self {
            viewers,
            allowance: Mutex::new(Allowance::new(AT_ONCE, ONE_MORE_AFTER)),
        }
    }

    /// Does what the user with this id asks for.
    pub async fn answer(&self, uid: u32, request: Request) -> Reply {
        let Request { minutes } = request;
        if !(1..=MOST_MINUTES).contains(&minutes) {
            return Err(format!("Ask for 1 to {MOST_MINUTES} minutes."));
        }
        if uid != ROOT {
            take_shared(&self.allowance, "requests to film")?;
        }
        let time = Duration::from_secs(u64::from(minutes) * 60);
        let filming = self.viewers.film(time).await;
        filming.map_err(|reason| match reason {
            CannotWatch::Off => "The camera is turned off. Turn it on in the app.".to_owned(),
            _ => "The camera has stopped.".to_owned(),
        })?;
        let sender = user_name(uid);
        write_line(
            io::stdout(),
            format_args!("{sender} asked to film for {minutes} min"),
        );
        Ok(format!("Filming for {minutes} min."))
    }
}
