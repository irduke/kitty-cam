//! The program as its owner uses it, over SSH on the server.

mod support;

use std::{
    fs::{self, File},
    io::{BufRead, BufReader, Read, Write},
    net::Shutdown,
    os::unix::{fs::PermissionsExt, net::UnixStream},
    path::Path,
    process::{Child, Command, Output, Stdio},
    thread::sleep,
    time::{Duration, Instant},
};

use axum::http::Method;
use support::{Phone, Server, mode, push_service::Browser};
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
        Self::start_writing(data_dir, Stdio::null(), Stdio::inherit())
    }

    fn start_logging(data_dir: &Path, log: impl Into<Stdio>) -> Self {
        Self::start_writing(data_dir, Stdio::null(), log)
    }

    fn start_writing(data_dir: &Path, output: impl Into<Stdio>, log: impl Into<Stdio>) -> Self {
        Self::start_command(program(), data_dir, output, log)
    }

    fn start_command(
        mut command: Command,
        data_dir: &Path,
        output: impl Into<Stdio>,
        log: impl Into<Stdio>,
    ) -> Self {
        let service = command
            .arg("--data-dir")
            .arg(data_dir)
            .args(["serve", "--addr", "127.0.0.1:0"])
            .args(["--origin", "https://cam.invalid"])
            .stdout(output)
            .stderr(log)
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
        &["film", "--minutes", "1"],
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
    let for_others = ["notify.sock", "film.sock"].map(|socket| data.path().join(socket));
    for socket in &for_others {
        assert!(socket.exists(), "{socket:?}");
        assert_eq!(mode(socket), 0o660, "{socket:?}");
    }
    assert_eq!(mode(data.path()), 0o700);
    assert!(data.path().join("notifications.key").exists());
    for file in data.path().read_dir().unwrap() {
        let path = file.unwrap().path();
        if !for_others.contains(&path) {
            assert_eq!(mode(&path), 0o600, "{path:?}");
        }
    }
}

/// Sends raw bytes to a socket of the service, and returns the raw answer.
fn send_raw(data_dir: &Path, socket: &str, request: &str) -> String {
    let mut socket = UnixStream::connect(data_dir.join(socket)).unwrap();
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
        let answer = send_raw(data.path(), "notify.sock", command);
        // What the commands for the owner answer.
        for secret in ["Ok", "#pair=", "No phone is called"] {
            assert!(!answer.contains(secret), "{command}: {answer}");
        }
    }
}

#[test]
fn the_socket_for_filming_understands_nothing_else() {
    let data = TempDir::new().unwrap();
    let _service = Service::start(data.path());
    for command in [
        r#""Pair""#,
        r#""Phones""#,
        r#"{"Revoke":{"name":"Nobody"}}"#,
        r#"{"title":"Cat spotted","body":"","silent":true}"#,
    ] {
        let answer = send_raw(data.path(), "film.sock", command);
        assert_eq!(answer, "", "{command}");
    }
}

#[test]
fn filming_is_confirmed_at_once_and_logged_once() {
    let data = TempDir::new().unwrap();
    let logs = TempDir::new().unwrap();
    let log = logs.path().join("log");
    let output = File::create(&log).unwrap();
    let _service = Service::start_writing(data.path(), output, Stdio::inherit());

    let output = kittycam(data.path(), &["film", "--minutes", "3"]);

    let problem = String::from_utf8(output.stderr).unwrap();
    assert!(output.status.success(), "{problem}");
    let reply = String::from_utf8(output.stdout).unwrap();
    assert_eq!(reply.trim(), "Filming for 3 min.");
    let log = fs::read_to_string(log).unwrap();
    let about_filming = log.lines().filter(|line| line.contains("3 min"));
    assert_eq!(about_filming.count(), 1, "{log}");
}

#[test]
fn the_command_line_films_for_1_to_10_whole_minutes() {
    let data = TempDir::new().unwrap();
    for minutes in ["0", "11", "1.5", "many"] {
        let output = kittycam(data.path(), &["film", "--minutes", minutes]);
        assert!(!output.status.success());
        let problem = String::from_utf8(output.stderr).unwrap();
        let refusal = format!("invalid value '{minutes}' for '--minutes");
        assert!(problem.contains(&refusal), "{problem}");
    }
}

#[test]
fn text_for_a_notification_may_start_with_a_dash() {
    let data = TempDir::new().unwrap();
    let _service = Service::start(data.path());
    let text = ["notify", "--title", "-5 degrees", "--body", "-5"];
    let output = kittycam(data.path(), &text);
    let problem = String::from_utf8(output.stderr).unwrap();
    assert!(output.status.success(), "{problem}");
    let reply = String::from_utf8(output.stdout).unwrap();
    assert!(reply.contains("-5 degrees"), "{reply}");
}

/// Some who may not list the phones can read the log.
#[tokio::test]
async fn the_log_does_not_name_phones() {
    let server = Server::start().await;
    let (_, session) = Phone::paired(&server, "Old iPhone").await;
    let nobody_there = Browser::new().subscription("http://127.0.0.1:9/a");
    let path = "/api/notifications/subscription";
    let turn_on = server.send_json(Method::PUT, path, Some(&session), &nobody_there);
    assert!(turn_on.await.code.is_success());

    let data = server.data_dir.path().join("data");
    let log = server.data_dir.path().join("log");
    let _service = Service::start_logging(&data, File::create(&log).unwrap());
    let output = kittycam(&data, &["notify", "--title", "Cat spotted"]);
    let reply = String::from_utf8(output.stdout).unwrap();
    assert!(reply.contains("accepted for 0 of 1 phone"), "{reply}");
    let log = fs::read_to_string(log).unwrap();
    assert!(log.contains("notification"), "it logs the failure: {log}");
    assert!(!log.contains("Old iPhone"), "{log}");
}

#[test]
fn nonsense_does_not_fill_the_log() {
    let data = TempDir::new().unwrap();
    let logs = TempDir::new().unwrap();
    let log = logs.path().join("log");
    let _service = Service::start_logging(data.path(), File::create(&log).unwrap());
    for socket in ["notify.sock", "admin.sock"] {
        for length in 1000..1005 {
            let nonsense = format!("{:?}", "x".repeat(length));
            send_raw(data.path(), socket, &nonsense);
        }
    }
    // The thread writes to the log once the sender is gone.
    sleep(Duration::from_millis(300));
    let log = fs::read_to_string(log).unwrap();
    assert!(!log.contains("xxx"), "{log}");
    let about_commands = log.lines().filter(|line| line.contains("command"));
    assert_eq!(about_commands.count(), 2, "one for each socket: {log}");
}

/// As when the system's log restarts.
#[test]
fn commands_still_work_when_nobody_reads_the_log() {
    let data = TempDir::new().unwrap();
    let mut service = program()
        .arg("--data-dir")
        .arg(data.path())
        .args(["serve", "--addr", "127.0.0.1:0"])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut output = BufReader::new(service.stdout.take().unwrap());
    drop(service.stderr.take());
    let _service = Service(service);
    output.read_line(&mut String::new()).unwrap();
    drop(output);

    for socket in ["notify.sock", "admin.sock"] {
        send_raw(data.path(), socket, "nonsense");
    }
    for command in [
        &["notify", "--title", "Cat spotted"][..],
        &["film", "--minutes", "1"],
        &["phones"],
    ] {
        for _again in [false, true] {
            let output = kittycam(data.path(), command);
            let problem = String::from_utf8(output.stderr).unwrap();
            assert!(output.status.success(), "{command:?}: {problem}");
        }
    }
}

#[test]
fn only_notifications_stop_when_their_key_is_unusable() {
    for (file, contents) in [
        ("notifications.key", Some("")),
        ("notifications.key", Some("damaged")),
        // A directory where the new key is prepared, so that it cannot be written, even by root.
        ("notifications.key.new", None),
    ] {
        let data = TempDir::new().unwrap();
        let logs = TempDir::new().unwrap();
        let log = logs.path().join("log");
        let path = data.path().join(file);
        match contents {
            Some(contents) => fs::write(&path, contents).unwrap(),
            None => fs::create_dir(&path).unwrap(),
        }

        let _service = Service::start_logging(data.path(), File::create(&log).unwrap());
        let output = kittycam(data.path(), &["notify", "--title", "Cat spotted"]);
        assert!(!output.status.success());
        let problem = String::from_utf8(output.stderr).unwrap();
        for part in ["otifications do not work", "notifications.key"] {
            assert!(problem.contains(part), "{file} {contents:?}: {problem}");
        }
        let log = fs::read_to_string(log).unwrap();
        assert!(log.contains("notifications.key"), "{log}");
        if let Some(contents) = contents {
            // The phones that subscribed with it need it back.
            assert_eq!(fs::read_to_string(&path).unwrap(), contents);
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

#[test]
fn wrap_up_reaches_the_service_that_looks_for_cats_all_day() {
    for (detection, works) in [("all-day", true), ("off", false)] {
        let data = TempDir::new().unwrap();
        let mut command = program();
        command
            .env("KITTYCAM_CAT_DETECTION", detection)
            // A camera that shows nothing, so that no cat comes.
            .env("KITTYCAM_CAMERA", "videotestsrc");
        let _service = Service::start_command(command, data.path(), Stdio::null(), Stdio::null());
        let output = kittycam(data.path(), &["wrap-up", "--silent"]);
        let said = if works { output.stdout } else { output.stderr };
        let said = String::from_utf8(said).unwrap();
        assert_eq!(output.status.success(), works, "{detection}: {said}");
        let expected = if works { "No visits" } else { "all day" };
        assert!(said.contains(expected), "{detection}: {said}");
    }
}

#[test]
fn a_model_can_be_tried_on_kept_pictures_without_the_service() {
    let dir = TempDir::new().unwrap();
    let grey = vec![128; 416 * 234 * 3];
    jpeg_encoder::Encoder::new_file(dir.path().join("1798761600000-random.jpg"), 95)
        .unwrap()
        .encode(&grey, 416, 234, jpeg_encoder::ColorType::Rgb)
        .unwrap();
    let pictures = dir.path().to_str().unwrap();
    let assets = concat!(env!("CARGO_MANIFEST_DIR"), "/assets/yolox-nano-416x234");
    let model = format!("{assets}.onnx");
    for arguments in [
        &["try", pictures][..],
        &["try", "--model", &model, pictures],
    ] {
        let output = kittycam(dir.path(), arguments);
        assert!(output.status.success(), "{output:?}");
        let text = String::from_utf8(output.stdout).unwrap();
        let expected = "Visits: 0\nPictures: 1, 0 of them with a cat on show\nTime for a look: ";
        assert!(text.starts_with(expected), "{text}");
    }

    // Another model in its place would make the result worthless.
    let no_model = format!("{assets}.txt");
    let output = kittycam(dir.path(), &["try", "--model", &no_model, pictures]);
    assert!(!output.status.success());
    assert!(output.stdout.is_empty(), "{output:?}");
}

#[test]
fn a_camera_that_was_left_off_is_not_opened_at_the_start() {
    let dir = TempDir::new().unwrap();
    let (data, notes) = (dir.path().join("data"), dir.path().join("runs"));
    // Stands in for GStreamer, and notes that it ran.
    let gstreamer = dir.path().join("gst-launch-1.0");
    let script = format!("#!/bin/sh\necho run >>{}\nexec sleep 60\n", notes.display());
    fs::write(&gstreamer, script).unwrap();
    fs::set_permissions(&gstreamer, fs::Permissions::from_mode(0o755)).unwrap();
    let path = std::env::var("PATH").unwrap();
    let start = || {
        let mut command = program();
        command
            .env("PATH", format!("{}:{path}", dir.path().display()))
            .env("KITTYCAM_CAMERA", "videotestsrc");
        Service::start_command(command, &data, Stdio::null(), Stdio::inherit())
    };
    fs::create_dir(&data).unwrap();
    fs::write(data.join("camera-off"), "").unwrap();

    let service = start();
    sleep(Duration::from_millis(500));
    assert!(!notes.exists(), "it was opened");
    drop(service);

    fs::remove_file(data.join("camera-off")).unwrap();
    let _service = start();
    for _ in 0..100 {
        if notes.exists() {
            return;
        }
        sleep(Duration::from_millis(50));
    }
    panic!("a camera that is on is opened at the start");
}
