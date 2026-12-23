//! How the service starts and stops, as systemd does it.

use std::{
    fs,
    io::{BufRead, BufReader},
    path::Path,
    process::{Child, Command, Stdio},
    thread::sleep,
    time::{Duration, Instant},
};

use tempfile::TempDir;

/// A service that gets every setting from its environment, kept away from the real router and
/// certificate authority.
fn service(data_dir: &Path) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_kittycam"));
    command
        .arg("serve")
        .env("KITTYCAM_DATA_DIR", data_dir)
        .env("KITTYCAM_ADDR", "127.0.0.1:0")
        .env("KITTYCAM_ORIGIN", "https://cam.example.com")
        .env("KITTYCAM_ROUTER", "manual")
        .env("KITTYCAM_ACME_DIRECTORY", "https://127.0.0.1:9/directory");
    command
}

fn start(service: &mut Command) -> Child {
    let mut service = service.stdout(Stdio::piped()).spawn().unwrap();
    let mut greeting = String::new();
    let mut output = BufReader::new(service.stdout.take().unwrap());
    output.read_line(&mut greeting).unwrap();
    assert!(greeting.contains("127.0.0.1:"), "{greeting}");
    service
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
    assert!(text.contains("https://cam.example.com/#pair="), "{text}");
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
