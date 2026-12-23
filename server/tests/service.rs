//! The service as systemd runs it, with every setting in its environment.

use std::{
    fs,
    io::{BufRead, BufReader, ErrorKind},
    net::UdpSocket,
    path::Path,
    process::{Child, Command, Stdio},
    thread::sleep,
    time::{Duration, Instant},
};

use serde_json::{Value, json};
use tempfile::TempDir;

/// A service that gets every setting from its environment.
fn service(data_dir: &Path) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_kittycam"));
    command
        .arg("serve")
        .env("KITTYCAM_DATA_DIR", data_dir)
        .env("KITTYCAM_ADDR", "127.0.0.1:0")
        .env("KITTYCAM_ORIGIN", "http://localhost:8099");
    command
}

fn start(service: &mut Command) -> Child {
    start_with_address(service).0
}

fn start_with_address(service: &mut Command) -> (Child, String) {
    let mut service = service.stdout(Stdio::piped()).spawn().unwrap();
    let mut greeting = String::new();
    let mut output = BufReader::new(service.stdout.take().unwrap());
    output.read_line(&mut greeting).unwrap();
    let address = greeting.trim().rsplit('/').next().unwrap().to_owned();
    assert!(address.starts_with("127.0.0.1:"), "{greeting}");
    (service, address)
}

fn stop(service: &mut Child) {
    let pid = service.id().to_string();
    assert!(Command::new("kill").arg(pid).status().unwrap().success());
    let asked = Instant::now();
    while asked.elapsed() < Duration::from_secs(2) {
        if let Some(status) = service.try_wait().unwrap() {
            assert!(status.success(), "{status}");
            return;
        }
        sleep(Duration::from_millis(10));
    }
    service.kill().unwrap();
    panic!("it did not stop when asked");
}

fn is_running(pid: &str) -> bool {
    fs::read_to_string(format!("/proc/{pid}/stat")).is_ok_and(|stat| !stat.contains(") Z "))
}

#[test]
fn stopping_the_service_ends_its_camera_command_too() {
    let dir = TempDir::new().unwrap();
    // The space shows that the command is split the way a shell would.
    let pid_file = dir.path().join("camera pid");
    let camera = format!(
        "sh -c 'echo $$ >\"$1\"; exec sleep 60' camera '{}'",
        pid_file.display()
    );
    let mut service = start(service(dir.path()).env("KITTYCAM_CAMERA", camera));
    let filming = Instant::now();
    let pid = loop {
        let pid = fs::read_to_string(&pid_file).unwrap_or_default();
        if pid.ends_with('\n') {
            break pid.trim().to_owned();
        }
        assert!(filming.elapsed() < Duration::from_secs(5), "no camera");
        sleep(Duration::from_millis(10));
    };
    assert!(is_running(&pid));

    stop(&mut service);

    sleep(Duration::from_millis(100));
    assert!(!is_running(&pid));
}

#[test]
fn a_port_chosen_by_the_system_is_used_for_video_too() {
    let dir = TempDir::new().unwrap();
    let (mut service, address) = start_with_address(&mut service(dir.path()));
    let video = UdpSocket::bind(address);
    stop(&mut service);
    let taken = video.expect_err("video should be using this port").kind();
    assert_eq!(taken, ErrorKind::AddrInUse);
}

#[test]
fn commands_find_the_data_directory_in_the_environment() {
    let dir = TempDir::new().unwrap();
    let mut service = start(&mut service(dir.path()));
    let pair = Command::new(env!("CARGO_BIN_EXE_kittycam"))
        .arg("pair")
        .env("KITTYCAM_DATA_DIR", dir.path())
        .output()
        .unwrap();
    stop(&mut service);
    let text = String::from_utf8(pair.stdout).unwrap();
    assert!(text.contains("http://localhost:8099/#pair="), "{text}");
}

#[test]
fn unusable_camera_commands_are_refused() {
    let dir = TempDir::new().unwrap();
    for camera in ["", "  ", "film 'without end"] {
        let output = service(dir.path())
            .args(["--camera", camera])
            .output()
            .unwrap();
        assert!(!output.status.success(), "{camera:?}");
        let text = String::from_utf8(output.stderr).unwrap();
        assert!(text.contains("--camera"), "{text}");
    }
}

#[test]
fn says_which_directory_it_cannot_use() {
    let output = service(Path::new("/proc/kittycam")).output().unwrap();
    assert!(!output.status.success());
    let text = String::from_utf8(output.stderr).unwrap();
    assert!(text.contains("/proc/kittycam"), "{text}");
}

/// Posts JSON from an address of this machine, and returns the status code and the body.
fn post(from: &str, url: &str, body: &str) -> (String, String) {
    let output = Command::new("curl")
        .args(["--silent", "--show-error", "--interface", from])
        .args(["--header", "content-type: application/json"])
        .args(["--data", body, "--write-out", "\n%{http_code}", url])
        .output()
        .unwrap();
    let output = String::from_utf8(output.stdout).unwrap();
    let (body, code) = output.rsplit_once('\n').unwrap();
    (code.to_owned(), body.to_owned())
}

#[test]
fn a_flood_of_logins_only_affects_the_address_that_it_comes_from() {
    let dir = TempDir::new().unwrap();
    let (mut service, address) = start_with_address(&mut service(dir.path()));
    let start = |from| {
        let (code, body) = post(from, &format!("http://{address}/api/login/start"), "");
        assert_eq!(code, "200", "{body}");
        serde_json::from_str::<Value>(&body).unwrap()["id"].clone()
    };
    let finish = |from, id: &Value| {
        let credential = json!({
            "id": "AA", "rawId": "AA", "type": "public-key",
            "response": { "authenticatorData": "AA", "clientDataJSON": "AA", "signature": "AA" },
        });
        let body = json!({ "id": id, "credential": credential }).to_string();
        post(from, &format!("http://{address}/api/login/finish"), &body).0
    };
    let (owner, stranger) = ("127.0.0.1", "127.0.0.2");
    let owners = start(owner);
    let strangers: Vec<_> = (0..20).map(|_| start(stranger)).collect();

    let still_pending = finish(owner, &owners);
    let pushed_out = finish(stranger, &strangers[0]);
    stop(&mut service);

    assert_eq!(still_pending, "401", "only the passkey was wrong");
    assert_eq!(pushed_out, "410");
}
