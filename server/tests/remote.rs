//! The settings that let phones in from anywhere, as the owner gives them.

use std::{
    io::{BufRead, BufReader},
    path::Path,
    process::{Command, Stdio},
};

use tempfile::TempDir;

/// The program, kept away from the real router and certificate authority.
fn kittycam(data_dir: &Path, arguments: &[&str]) -> Command {
    let mut program = Command::new(env!("CARGO_BIN_EXE_kittycam"));
    program
        .env("KITTYCAM_ROUTER", "manual")
        .env("KITTYCAM_ACME_DIRECTORY", "https://127.0.0.1:9/directory")
        .arg("--data-dir")
        .arg(data_dir)
        .args(arguments);
    program
}

fn serve(data_dir: &Path, origin: &str) -> Command {
    let arguments = ["serve", "--addr", "127.0.0.1:0", "--origin", origin];
    kittycam(data_dir, &arguments)
}

/// What `pair` says when the service has just started for the first time.
fn invitation(origin: &str) -> String {
    let data = TempDir::new().unwrap();
    let mut service = serve(data.path(), origin)
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut greeting = String::new();
    BufReader::new(service.stdout.take().unwrap())
        .read_line(&mut greeting)
        .unwrap();
    let pair = kittycam(data.path(), &["pair"]).output().unwrap();
    service.kill().unwrap();
    service.wait().unwrap();
    assert!(pair.status.success());
    String::from_utf8(pair.stdout).unwrap()
}

#[test]
fn pair_says_when_there_is_no_certificate_yet() {
    let text = invitation("https://cam.example.com");
    assert!(text.contains("no certificate yet"), "{text}");
    let text = invitation("http://localhost:8080");
    assert!(!text.contains("certificate"), "{text}");
}

#[test]
fn an_unusable_update_link_is_refused_without_showing_it() {
    let data = TempDir::new().unwrap();
    for link in ["", "example.com/SECRET", "http://example.com/SECRET"] {
        let output = serve(data.path(), "https://cam.example.com")
            .env("KITTYCAM_UPDATE_LINK", link)
            .output()
            .unwrap();
        assert!(!output.status.success());
        let text = String::from_utf8([output.stdout, output.stderr].concat()).unwrap();
        assert!(text.contains("update link"), "{text}");
        assert!(!text.contains("SECRET"), "{text}");
    }
}
