//! Commands from the owner, sent to the running service over a socket in its data directory.

use std::{io, path::Path, sync::Arc};

use qrcode::{QrCode, render::unicode::Dense1x2};
use serde::{Deserialize, Serialize};
use tokio::runtime::Handle;
use url::Url;

use crate::{
    access::{Access, RevokeError},
    cats::history::History,
    command_socket::{self, Reply},
    https::Certificate,
    notifications::Notifier,
    wrap_up::wrap_up,
};

const SOCKET: &str = "admin.sock";

const NO_CERTIFICATE: &str = "

There is no certificate yet, so the link does not open. Getting one takes about a minute.
If it takes longer, the log of the service says why.";

#[derive(Serialize, Deserialize)]
pub enum Command {
    Pair,
    Phones,
    Revoke { name: String },
    WrapUp { silent: bool },
}

/// Runs a command in the service that uses `data_dir`, and returns what to tell the owner.
pub fn send(data_dir: &Path, command: &Command) -> io::Result<String> {
    command_socket::send(&data_dir.join(SOCKET), command)
}

/// Starts obeying commands. Only the user that runs the service can give them. `certificate` is
/// what phones need to see first, if anything, and `history` holds the cats' visits, if they are
/// kept. Must be called within a Tokio runtime.
pub fn listen(
    data_dir: &Path,
    access: Access,
    certificate: Option<Arc<Certificate>>,
    notifier: Notifier,
    history: Option<History>,
) -> io::Result<()> {
    let runtime = Handle::current();
    command_socket::listen(&data_dir.join(SOCKET), 0o600, move |command, _| {
        // The socket takes one command at a time, so two wrap-ups cannot both tell a visit.
        let wrap_up = |silent| runtime.block_on(wrap_up(history.as_ref(), &notifier, silent));
        Ok(obey(command, &access, certificate.as_deref(), wrap_up))
    })
}

fn obey(
    command: Command,
    access: &Access,
    certificate: Option<&Certificate>,
    wrap_up: impl FnOnce(bool) -> Reply,
) -> Reply {
    match command {
        Command::Pair => {
            let mut reply = invitation(access.origin(), &access.new_pairing_code())?;
            if certificate.is_some_and(|certificate| !certificate.is_ready()) {
                reply.push_str(NO_CERTIFICATE);
            }
            Ok(reply)
        }
        Command::WrapUp { silent } => wrap_up(silent),
        Command::Phones => Ok(access.phones().join("\n")),
        Command::Revoke { name } => match access.revoke(&name) {
            Ok(()) => Ok(format!("{name:?} can no longer watch.")),
            Err(RevokeError::NoSuchPhone) => Err(format!("No phone is called {name:?}.")),
            Err(RevokeError::NotSaved(error)) => Err(format!(
                "{name:?} is locked out now, but may return after a restart, because that could not \
                 be saved: {error}. Try again."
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
