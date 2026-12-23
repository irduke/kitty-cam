//! The program as its owner uses it, over SSH on the Pi.

mod support;

use std::{
    path::Path,
    process::{Child, Command, Output, Stdio},
    thread::sleep,
    time::Duration,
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
            .args(["--origin", "https://cam.example.com"])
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
    assert!(text.contains("https://cam.example.com/#pair="), "{text}");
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
    for command in [&["pair"][..], &["phones"], &["revoke", "Nobody"]] {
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
    for file in data.path().read_dir().unwrap() {
        let path = file.unwrap().path();
        assert_eq!(mode(&path), 0o600, "{path:?}");
    }
}

#[test]
fn unencrypted_addresses_are_refused() {
    let data = TempDir::new().unwrap();
    let serve = ["serve", "--addr", "127.0.0.1:0", "--origin"];
    for origin in ["http://cam.example.com", "https://192.0.2.1"] {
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
        .args(["--origin", "https://cam.example.com"])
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
