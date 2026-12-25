//! Commands for the running service, each sent over its own connection to a Unix socket.

use std::{
    fs::{self, DirBuilder, Permissions},
    io::{self, BufReader, ErrorKind, Read},
    net::Shutdown,
    os::unix::{
        fs::{DirBuilderExt, PermissionsExt},
        net::{UnixListener, UnixStream},
    },
    panic::{AssertUnwindSafe, catch_unwind},
    path::Path,
    thread,
    time::{Duration, Instant},
};

use serde::{Serialize, de::DeserializeOwned};

use crate::{private_files::unless_missing, problem_log::ProblemLog};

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
/// `mode` says who may open the socket.
pub fn listen<Command: DeserializeOwned>(
    socket: &Path,
    mode: u32,
    obey: impl Fn(Command, &UnixStream) -> io::Result<Reply> + Send + 'static,
) -> io::Result<()> {
    let listener = new_socket(socket, mode)?;
    let name = socket.display().to_string();
    thread::spawn(move || {
        // Never solved, or whoever may open the socket could fill the log by taking turns.
        let mut log = ProblemLog::default();
        for sender in listener.incoming() {
            let answered = sender.and_then(|sender| answer_whatever_happens(&sender, &obey));
            if let Err(error) = answered {
                log.log(format!("A command on {name} failed: {error}"));
                // Some errors, such as too many open files, would only repeat at once.
                thread::sleep(Duration::from_millis(100));
            }
        }
    });
    Ok(())
}

/// Replaces any socket that a crash left behind. The new one appears only once it has its mode.
fn new_socket(socket: &Path, mode: u32) -> io::Result<UnixListener> {
    if UnixStream::connect(socket).is_ok() {
        let message = "kitty-cam is already running.";
        return Err(io::Error::new(ErrorKind::AddrInUse, message));
    }
    let hidden = socket.with_extension("new");
    unless_missing(fs::remove_dir_all(&hidden))?;
    DirBuilder::new().mode(0o700).create(&hidden)?;
    let unfinished = hidden.join(socket.file_name().ok_or(ErrorKind::InvalidInput)?);
    let listener = UnixListener::bind(&unfinished)?;
    fs::set_permissions(&unfinished, Permissions::from_mode(mode))?;
    fs::rename(&unfinished, socket)?;
    fs::remove_dir(&hidden)?;
    Ok(listener)
}

/// One command that panics must not end the socket for all that follow.
fn answer_whatever_happens<Command: DeserializeOwned>(
    sender: &UnixStream,
    obey: impl Fn(Command, &UnixStream) -> io::Result<Reply>,
) -> io::Result<()> {
    let answered = catch_unwind(AssertUnwindSafe(|| answer(sender, obey)));
    answered.unwrap_or_else(|_| Err(io::Error::other("it panicked")))
}

fn answer<Command: DeserializeOwned>(
    sender: &UnixStream,
    obey: impl Fn(Command, &UnixStream) -> io::Result<Reply>,
) -> io::Result<()> {
    sender.set_write_timeout(Some(PATIENCE))?;
    let command = Hurried::new(sender, PATIENCE).take(MAX_COMMAND_SIZE);
    let command = serde_json::from_reader(BufReader::new(command)).map_err(without_its_text)?;
    serde_json::to_writer(sender, &obey(command, sender)?)?;
    Ok(())
}

/// The parser may quote what was sent, and the log must not.
fn without_its_text(error: serde_json::Error) -> io::Error {
    match error.is_io() {
        true => error.into(),
        false => io::Error::new(ErrorKind::InvalidData, "it was not understood"),
    }
}

/// Reads until a deadline, however slowly the bytes come.
struct Hurried<'a> {
    stream: &'a UnixStream,
    deadline: Instant,
}

impl<'a> Hurried<'a> {
    fn new(stream: &'a UnixStream, time: Duration) -> Self {
        let deadline = Instant::now() + time;
        Self { stream, deadline }
    }
}

impl Read for Hurried<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let time_left = self.deadline.saturating_duration_since(Instant::now());
        if time_left.is_zero() {
            return Err(ErrorKind::TimedOut.into());
        }
        self.stream.set_read_timeout(Some(time_left))?;
        self.stream.read(buffer)
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use tempfile::TempDir;

    use super::*;

    #[test]
    fn a_command_that_fails_badly_does_not_end_the_others() {
        let directory = TempDir::new().unwrap();
        let socket = directory.path().join("test.sock");
        let obey = |command: String, _: &UnixStream| match command.as_str() {
            "break" => panic!("as asked"),
            _ => Ok(Ok(command)),
        };
        listen(&socket, 0o600, obey).unwrap();
        assert!(send(&socket, &"break").is_err());
        assert_eq!(send(&socket, &"hello").unwrap(), "hello");
    }

    #[test]
    fn a_sender_that_trickles_is_cut_off() {
        let (mut sender, receiver) = UnixStream::pair().unwrap();
        let trickle = thread::spawn(move || {
            while sender.write_all(b" ").is_ok() {
                thread::sleep(Duration::from_millis(20));
            }
        });
        let started = Instant::now();
        let mut command = Hurried::new(&receiver, Duration::from_millis(200));
        assert!(command.read_to_end(&mut vec![]).is_err());
        assert!(started.elapsed() < Duration::from_secs(2));
        drop(receiver);
        trickle.join().unwrap();
    }
}
