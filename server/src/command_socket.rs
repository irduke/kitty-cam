//! Commands for the running service, each sent over its own connection to a Unix socket.

use std::{
    fs::{self, DirBuilder, Permissions},
    io::{self, ErrorKind, Read},
    net::Shutdown,
    os::unix::{
        fs::{DirBuilderExt, PermissionsExt},
        net::{UnixListener, UnixStream},
    },
    path::Path,
    thread,
    time::Duration,
};

use serde::{Serialize, de::DeserializeOwned};

use crate::private_files::unless_missing;

const MAX_COMMAND_SIZE: u64 = 4096;
const PATIENCE: Duration = Duration::from_secs(5);

/// What to tell whoever gave a command, or why it failed.
pub type Reply = Result<String, String>;

/// Runs a command in the service that listens on `socket`, and returns what to tell the sender.
pub fn send(socket: &Path, command: &impl Serialize) -> io::Result<String> {
    let mut service = UnixStream::connect(socket).map_err(|error| match error.kind() {
        ErrorKind::NotFound | ErrorKind::ConnectionRefused => {
            io::Error::new(error.kind(), "kitty-cam is not running.")
        }
        _ => error,
    })?;
    serde_json::to_writer(&service, command)?;
    service.shutdown(Shutdown::Write)?;
    let mut reply = vec![];
    service.read_to_end(&mut reply)?;
    serde_json::from_slice::<Reply>(&reply)?.map_err(io::Error::other)
}

/// Starts obeying the commands that arrive on `socket`, one at a time, in a thread of its own.
pub fn listen<Command: DeserializeOwned>(
    socket: &Path,
    obey: impl Fn(Command) -> Reply + Send + 'static,
) -> io::Result<()> {
    let listener = private_socket(socket)?;
    thread::spawn(move || {
        for sender in listener.incoming() {
            let answered = sender.and_then(|sender| answer(&sender, &obey));
            if let Err(error) = answered {
                eprintln!("A command failed: {error}");
                // Some errors, such as too many open files, would only repeat at once.
                thread::sleep(Duration::from_millis(100));
            }
        }
    });
    Ok(())
}

/// Replaces any socket that a crash left behind. The new one appears only once nobody else can
/// open it.
fn private_socket(socket: &Path) -> io::Result<UnixListener> {
    if UnixStream::connect(socket).is_ok() {
        let message = "kitty-cam is already running.";
        return Err(io::Error::new(ErrorKind::AddrInUse, message));
    }
    let hidden = socket.with_extension("new");
    unless_missing(fs::remove_dir_all(&hidden))?;
    DirBuilder::new().mode(0o700).create(&hidden)?;
    let unfinished = hidden.join(socket.file_name().ok_or(ErrorKind::InvalidInput)?);
    let listener = UnixListener::bind(&unfinished)?;
    fs::set_permissions(&unfinished, Permissions::from_mode(0o600))?;
    fs::rename(&unfinished, socket)?;
    fs::remove_dir(&hidden)?;
    Ok(listener)
}

fn answer<Command: DeserializeOwned>(
    sender: &UnixStream,
    obey: impl Fn(Command) -> Reply,
) -> io::Result<()> {
    sender.set_read_timeout(Some(PATIENCE))?;
    sender.set_write_timeout(Some(PATIENCE))?;
    let command = serde_json::from_reader(sender.take(MAX_COMMAND_SIZE))?;
    serde_json::to_writer(sender, &obey(command))?;
    Ok(())
}
