//! The program as its owner uses it, over SSH on the Pi.

mod support;

use std::{
    io::{Read, Write},
    net::Shutdown,
    os::unix::net::UnixStream,
    path::Path,
    process::{Child, Command, Output, Stdio},
    thread::sleep,
    time::{Duration, Instant},
};

use support::mode;
use tempfile::TempDir;

/// The program, kept away from the real router and certificate authority.
fn program() -> Command {
    let mut program = Command::new(env!("CARGO_BIN_EXE_kittycam"));
    program
        .env("KITTYCAM_ROUTER", "manual")
        .env("KITTYCAM_ACME_DIRECTORY", "https://127.0.0.1:9/directory");
    program
}

fn kittycam(data_dir: &Path, arguments: &[&str]) -> Output {
    program()
        .arg("--data-dir")
        .arg(data_dir)
        .args(arguments)
        .output()
        .unwrap()
}

struct Service(Child);

impl Service {
    fn start(data_dir: &Path) -> Self {
        let service = program()
            .arg("--data-dir")
            .arg(data_dir)
            .args(["serve", "--addr", "127.0.0.1:0"])
            .args(["--origin", "https://cam.invalid"])
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        let service = Self(service);
        for _ in 0..100 {
            if kittycam(data_dir, &["phones"]).status.success() {
                return service;
            }
            sleep(Duration::from_millis(50));
        }
        panic!("the service did not start");
    }
}

impl Drop for Service {
    fn drop(&mut self) {
        self.0.kill().unwrap();
        self.0.wait().unwrap();
    }
}

#[test]
fn pair_prints_a_qr_code_and_its_link() {
    let data = TempDir::new().unwrap();
    let _service = Service::start(data.path());
    let output = kittycam(data.path(), &["pair"]);
    assert!(output.status.success());
    let text = String::from_utf8(output.stdout).unwrap();
    assert!(text.contains("https://cam.invalid/#pair="), "{text}");
    assert!(
        text.contains('█') || text.contains('▀'),
        "a QR code: {text}"
    );
    assert!(text.contains("10 minutes"), "{text}");
}

#[test]
fn unknown_phones_cannot_be_revoked() {
    let data = TempDir::new().unwrap();
    let _service = Service::start(data.path());
    let output = kittycam(data.path(), &["revoke", "Nobody"]);
    assert!(!output.status.success());
    let text = String::from_utf8(output.stderr).unwrap();
    assert_eq!(text.trim(), "No phone is called \"Nobody\".");
}

#[test]
fn commands_say_when_the_service_is_not_running() {
    let data = TempDir::new().unwrap();
    for command in [
        &["pair"][..],
        &["phones"],
        &["revoke", "Nobody"],
        &["notify", "--title", "Cat spotted"],
    ] {
        let output = kittycam(data.path(), command);
        assert!(!output.status.success());
        let text = String::from_utf8(output.stderr).unwrap();
        assert_eq!(text.trim(), "kitty-cam is not running.");
    }
}

#[test]
fn only_the_service_user_can_give_commands_and_a_crash_does_not_block_restarting() {
    let data = TempDir::new().unwrap();
    drop(Service::start(data.path())); // killed, so it cannot tidy up
    let _service = Service::start(data.path());
    // Others may be let in to where this one is, but nobody else gets into the data directory.
    let for_others = data.path().join("notify.sock");
    assert_eq!(mode(&for_others), 0o660);
    assert_eq!(mode(data.path()), 0o700);
    assert!(data.path().join("notifications.key").exists());
    for file in data.path().read_dir().unwrap() {
        let path = file.unwrap().path();
        if path != for_others {
            assert_eq!(mode(&path), 0o600, "{path:?}");
        }
    }
}

/// Sends raw bytes to the socket for notifications, and returns the raw answer.
fn send_to_notify_socket(data_dir: &Path, request: &str) -> String {
    let mut socket = UnixStream::connect(data_dir.join("notify.sock")).unwrap();
    socket.write_all(request.as_bytes()).unwrap();
    socket.shutdown(Shutdown::Write).unwrap();
    let mut answer = String::new();
    socket.read_to_string(&mut answer).unwrap();
    answer
}

#[test]
fn the_socket_for_notifications_understands_nothing_else() {
    let data = TempDir::new().unwrap();
    let _service = Service::start(data.path());
    let text = ["--title", "Cat spotted", "--body", "In the kitchen"];
    let output = kittycam(
        data.path(),
        &[&["notify"], &text[..], &["--silent"]].concat(),
    );
    let problem = String::from_utf8(output.stderr).unwrap();
    assert!(output.status.success(), "{problem}");

    for command in [
        r#""Pair""#,
        r#""Phones""#,
        r#"{"Pair":null}"#,
        r#"{"Revoke":{"name":"Nobody"}}"#,
    ] {
        let answer = send_to_notify_socket(data.path(), command);
        // What the commands for the owner answer.
        for secret in ["Ok", "#pair=", "No phone is called"] {
            assert!(!answer.contains(secret), "{command}: {answer}");
        }
    }
}

#[test]
fn whoever_blocks_the_socket_for_notifications_does_not_delay_the_owner() {
    let data = TempDir::new().unwrap();
    let _service = Service::start(data.path());
    let _says_nothing = UnixStream::connect(data.path().join("notify.sock")).unwrap();
    let asked = Instant::now();
    assert!(kittycam(data.path(), &["phones"]).status.success());
    assert!(asked.elapsed() < Duration::from_secs(2));
}

#[test]
fn unencrypted_addresses_are_refused() {
    let data = TempDir::new().unwrap();
    let serve = ["serve", "--addr", "127.0.0.1:0", "--origin"];
    for origin in ["http://cam.invalid", "https://192.0.2.1"] {
        let output = kittycam(data.path(), &[&serve[..], &[origin]].concat());
        assert!(!output.status.success());
        let text = String::from_utf8(output.stderr).unwrap();
        assert!(text.contains(origin), "{text}");
    }
}

#[test]
fn the_secret_update_link_is_never_shown() {
    let data = TempDir::new().unwrap();
    let mut service = program()
        .arg("--data-dir")
        .arg(data.path())
        .args(["serve", "--addr", "127.0.0.1:0"])
        .args(["--origin", "https://cam.invalid"])
        .env(
            "KITTYCAM_UPDATE_LINK",
            "https://127.0.0.1:9/update?token=SECRET",
        )
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    sleep(Duration::from_secs(1));
    service.kill().unwrap();
    let output = service.wait_with_output().unwrap();
    let help = program()
        .args(["serve", "--help"])
        .env(
            "KITTYCAM_UPDATE_LINK",
            "https://127.0.0.1:9/update?token=SECRET",
        )
        .output()
        .unwrap();
    let logs = String::from_utf8([output.stdout, output.stderr].concat()).unwrap();
    assert!(logs.contains("cannot update the domain name"), "{logs}");
    let help = String::from_utf8(help.stdout).unwrap();
    assert!(help.contains("KITTYCAM_UPDATE_LINK"), "{help}");
    assert!(!logs.contains("SECRET") && !help.contains("SECRET"));
}
