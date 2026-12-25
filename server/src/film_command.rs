//! `kittycam film`, over a socket of its own, `film.sock`, that other users may be allowed to
//! open. It understands nothing else, and gives nobody a picture.

use std::{io, path::Path, time::Duration};

use serde::{Deserialize, Serialize};

use crate::{
    command_socket::{self, Reply},
    problem_log::write_line,
    shared_socket::{self, user_name},
    viewers::Viewers,
};

const SOCKET: &str = "film.sock";
pub const MOST_MINUTES: u8 = 10;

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
    shared_socket::listen(data_dir, SOCKET, async move |uid, request| {
        answer(&viewers, uid, request).await
    })
}

/// Does what the user with this id asks for.
pub async fn answer(viewers: &Viewers, uid: u32, request: Request) -> Reply {
    let Request { minutes } = request;
    if !(1..=MOST_MINUTES).contains(&minutes) {
        return Err(format!("Ask for 1 to {MOST_MINUTES} minutes."));
    }
    let time = Duration::from_secs(u64::from(minutes) * 60);
    let filming = viewers.film(time).await;
    filming.map_err(|_| "The camera has stopped.".to_owned())?;
    let sender = user_name(uid);
    write_line(
        io::stdout(),
        format_args!("{sender} asked to film for {minutes} min"),
    );
    Ok(format!("Filming for {minutes} min."))
}
