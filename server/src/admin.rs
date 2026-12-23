//! Commands from the owner, sent to the running service over a socket in its data directory.

use std::{
    fs::{self, DirBuilder, Permissions},
    io::{self, ErrorKind, Read},
    net::Shutdown,
    os::unix::{
        fs::{DirBuilderExt, PermissionsExt},
        net::{UnixListener, UnixStream},
    },
    path::Path,
    sync::Arc,
    thread,
    time::Duration,
};

use qrcode::{QrCode, render::unicode::Dense1x2};
use serde::{Deserialize, Serialize};
use url::Url;

use crate::{
    access::{Access, RevokeError},
    https::Certificate,
};

const SOCKET: &str = "admin.sock";
const MAX_COMMAND_SIZE: u64 = 4096;
const PATIENCE: Duration = Duration::from_secs(5);

const NO_CERTIFICATE: &str = "

There is no certificate yet, so the link does not open. Getting one takes about a minute.
If it takes longer, the log of the service says why.";

#[derive(Serialize, Deserialize)]
pub enum Command {
    Pair,
    Phones,
    Revoke { name: String },
}

/// What to tell the owner, or why the command failed.
type Reply = Result<String, String>;

/// Runs a command in the service that uses `data_dir`, and returns what to tell the owner.
pub fn send(data_dir: &Path, command: &Command) -> io::Result<String> {
    let mut service =
        UnixStream::connect(data_dir.join(SOCKET)).map_err(|error| match error.kind() {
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

/// Starts obeying commands. Only the user that runs the service can give them. `certificate` is
/// what phones need to see first, if anything.
pub fn listen(
    data_dir: &Path,
    access: Access,
    origin: Url,
    certificate: Option<Arc<Certificate>>,
) -> io::Result<()> {
    let listener = private_socket(data_dir)?;
    thread::spawn(move || {
        for owner in listener.incoming() {
            let answered =
                owner.and_then(|owner| answer(&owner, &access, &origin, certificate.as_deref()));
            if let Err(error) = answered {
                eprintln!("A command failed: {error}");
                // Some errors, such as too many open files, would only repeat at once.
                thread::sleep(Duration::from_millis(100));
            }
        }
    });
    Ok(())
}

/// Replaces any socket that a crash left behind. The new one appears in `data_dir` only once
/// nobody else can open it.
fn private_socket(data_dir: &Path) -> io::Result<UnixListener> {
    let socket = data_dir.join(SOCKET);
    if UnixStream::connect(&socket).is_ok() {
        let message = "kitty-cam is already running.";
        return Err(io::Error::new(ErrorKind::AddrInUse, message));
    }
    let hidden = data_dir.join("admin.new");
    match fs::remove_dir_all(&hidden) {
        Err(error) if error.kind() != ErrorKind::NotFound => return Err(error),
        _ => {}
    }
    DirBuilder::new().mode(0o700).create(&hidden)?;
    let unfinished = hidden.join(SOCKET);
    let listener = UnixListener::bind(&unfinished)?;
    fs::set_permissions(&unfinished, Permissions::from_mode(0o600))?;
    fs::rename(&unfinished, &socket)?;
    fs::remove_dir(&hidden)?;
    Ok(listener)
}

fn answer(
    owner: &UnixStream,
    access: &Access,
    origin: &Url,
    certificate: Option<&Certificate>,
) -> io::Result<()> {
    owner.set_read_timeout(Some(PATIENCE))?;
    owner.set_write_timeout(Some(PATIENCE))?;
    let command = serde_json::from_reader(owner.take(MAX_COMMAND_SIZE))?;
    serde_json::to_writer(owner, &obey(command, access, origin, certificate))?;
    Ok(())
}

fn obey(
    command: Command,
    access: &Access,
    origin: &Url,
    certificate: Option<&Certificate>,
) -> Reply {
    match command {
        Command::Pair => {
            let mut reply = invitation(origin, &access.new_pairing_code())?;
            if certificate.is_some_and(|certificate| !certificate.is_ready()) {
                reply.push_str(NO_CERTIFICATE);
            }
            Ok(reply)
        }
        Command::Phones => Ok(access.phones().join("\n")),
        Command::Revoke { name } => match access.revoke(&name) {
            Ok(()) => Ok(format!("{name:?} can no longer watch.")),
            Err(RevokeError::NoSuchPhone) => Err(format!("No phone is called {name:?}.")),
            Err(RevokeError::NotSaved(error)) => Err(format!(
                "{name:?} can still watch, because the change could not be saved: {error}."
            )),
        },
    }
}

/// A link that pairs the phone that opens it, also as a QR code for its camera.
fn invitation(origin: &Url, code: &str) -> Reply {
    let mut link = origin.clone();
    link.set_fragment(Some(&format!("pair={code}")));
    let qr_code = QrCode::new(link.as_str()).map_err(|error| error.to_string())?;
    // Terminals usually have light text on a dark background.
    let qr_code = qr_code
        .render::<Dense1x2>()
        .dark_color(Dense1x2::Light)
        .light_color(Dense1x2::Dark)
        .build();
    Ok(format!(
        "{qr_code}\n\nScan this with the phone, or open {link}\nIt works once, within 10 minutes."
    ))
}
