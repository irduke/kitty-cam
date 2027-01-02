//! The service as systemd runs it, with every setting in its environment.

use std::{
    fs,
    io::{BufRead, BufReader, ErrorKind},
    net::UdpSocket,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    thread::sleep,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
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
    while asked.elapsed() < Duration::from_secs(5) {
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

/// The process id and the arguments of the stand-in for GStreamer, once it has started.
fn started(notes: &Path) -> Option<(String, Vec<String>)> {
    let waiting = Instant::now();
    while waiting.elapsed() < Duration::from_secs(10) {
        if let Ok(notes) = fs::read_to_string(notes) {
            let mut lines = notes.lines().map(str::to_owned);
            return Some((lines.next()?, lines.collect()));
        }
        sleep(Duration::from_millis(10));
    }
    None
}

#[test]
fn the_camera_settings_reach_gstreamer_which_ends_with_the_service() {
    let dir = TempDir::new().unwrap();
    let notes = dir.path().join("notes");
    let stand_in = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/stand-in");
    let path = format!("{stand_in}:{}", std::env::var("PATH").unwrap());
    let link = "location=rtsp://cat.local/a%20b?c=1&d=$e'f";
    let mut service = start(
        service(dir.path())
            .env("PATH", path)
            .env("STAND_IN_NOTES", &notes)
            .env("KITTYCAM_CAMERA", format!("rtspsrc  {link} ! decodebin"))
            .env("KITTYCAM_CAMERA_ROTATION", "180")
            .env("KITTYCAM_CAMERA_FRAME_RATE", "7"),
    );
    let started = started(&notes);
    let ran = started.as_ref().is_some_and(|(pid, _)| is_running(pid));
    stop(&mut service);
    let (pid, words) = started.expect("it starts GStreamer");
    assert!(ran);
    let stopped = Instant::now();
    while is_running(&pid) {
        assert!(stopped.elapsed() < Duration::from_secs(5), "it goes on");
        sleep(Duration::from_millis(10));
    }

    let source = ["rtspsrc", link, "!", "decodebin", "!"].map(str::to_owned);
    assert!(words.windows(5).any(|some| some == source), "{words:?}");
    let has = |setting: &str| words.iter().any(|word| word.contains(setting));
    assert!(has("rotate-180") && has("framerate=7/1"), "{words:?}");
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
fn unusable_camera_settings_are_refused() {
    let dir = TempDir::new().unwrap();
    for (option, value) in [
        ("--camera", ""),
        ("--camera", "  "),
        ("--camera-rotation", "90"),
        ("--camera-frame-rate", "0"),
        ("--camera-frame-rate", "31"),
    ] {
        let output = service(dir.path()).args([option, value]).output().unwrap();
        assert!(!output.status.success(), "{option} {value:?}");
        let text = String::from_utf8(output.stderr).unwrap();
        let complaint = format!("'{option} <");
        assert!(text.contains(&complaint), "{text}");
    }
}

#[test]
fn cat_detection_takes_three_values_and_refuses_any_other() {
    let dir = TempDir::new().unwrap();
    for value in ["off", "while-watched", "all-day"] {
        let mut asked = service(dir.path());
        asked.args(["--cat-detection", value]);
        stop(&mut start(&mut asked));
        let mut asked = service(dir.path());
        asked.env("KITTYCAM_CAT_DETECTION", value);
        stop(&mut start(&mut asked));
    }

    let mut option = service(dir.path());
    option.args(["--cat-detection", "always"]);
    let mut environment = service(dir.path());
    environment.env("KITTYCAM_CAT_DETECTION", "true");
    for mut asked in [option, environment] {
        let output = asked.output().unwrap();
        assert!(!output.status.success());
        let text = String::from_utf8(output.stderr).unwrap();
        assert!(text.contains("'--cat-detection <"), "{text}");
    }
}

#[test]
fn a_camera_gives_pictures_for_the_detector_only_when_cats_are_looked_for() {
    for (detection, expected) in [("off", false), ("while-watched", true), ("all-day", true)] {
        let dir = TempDir::new().unwrap();
        let notes = dir.path().join("notes");
        let stand_in = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/stand-in");
        let path = format!("{stand_in}:{}", std::env::var("PATH").unwrap());
        let mut service = start(
            service(dir.path())
                .env("PATH", path)
                .env("STAND_IN_NOTES", &notes)
                .env("KITTYCAM_CAMERA", "videotestsrc")
                .env("KITTYCAM_CAT_DETECTION", detection),
        );
        let started = started(&notes);
        stop(&mut service);
        let (_, words) = started.expect("it starts GStreamer");
        // Where the detector reads, next to the two videos.
        let has_pictures = words.iter().any(|word| word == "fd=3");
        assert_eq!(has_pictures, expected, "{detection}: {words:?}");
    }
}

#[test]
fn a_model_that_cannot_be_used_makes_way_for_the_one_that_is_built_in() {
    let assets = concat!(env!("CARGO_MANIFEST_DIR"), "/assets");
    let usable = format!("{assets}/yolox-nano-416x234.onnx");
    let no_model = format!("{assets}/yolox-nano-416x234.txt");
    let stand_in = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/stand-in");
    let path = format!("{stand_in}:{}", std::env::var("PATH").unwrap());
    for (model, line) in [
        (&*usable, "looking for cats with the model in"),
        (&*no_model, "cannot use the model in"),
        ("/nowhere/cats.onnx", "cannot use the model in"),
    ] {
        let dir = TempDir::new().unwrap();
        let notes = dir.path().join("notes");
        let mut service = start(
            service(dir.path())
                .env("PATH", &path)
                .env("STAND_IN_NOTES", &notes)
                .env("KITTYCAM_CAMERA", "videotestsrc")
                .env("KITTYCAM_CAT_DETECTION", "all-day")
                .env("KITTYCAM_MODEL", model)
                .stderr(Stdio::piped()),
        );
        let started = started(&notes);
        stop(&mut service);
        let log = std::io::read_to_string(service.stderr.take().unwrap()).unwrap();
        assert!(log.contains(&format!("{line} {model}")), "{log}");
        assert!(!log.contains("cannot look for cats"), "{log}");
        let (_, words) = started.expect("it starts GStreamer");
        assert!(
            words.iter().any(|word| word == "fd=3"),
            "{model}: {words:?}"
        );
    }
}

/// Which model does what is told by the log, as the stand-in gives no pictures.
#[test]
fn says_which_model_looks_for_visits_and_which_draws_the_boxes() {
    let model = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/assets/yolox-nano-416x234.onnx"
    );
    let stand_in = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/stand-in");
    let path = format!("{stand_in}:{}", std::env::var("PATH").unwrap());
    let own = format!("the model in {model}");
    let built_in = "the model that comes with kitty-cam";
    let both = "for visits and for boxes on the live video";
    let (visits, boxes) = ("for visits", "for boxes on the live video");
    // With each, what the log says, each on a line of its own.
    for (detection, model, live_boxes, lines) in [
        (
            "all-day",
            Some(model),
            None,
            vec![(&*own, visits), (built_in, boxes)],
        ),
        (
            "all-day",
            Some(model),
            Some("true"),
            vec![(&*own, visits), (built_in, boxes)],
        ),
        ("all-day", Some(model), Some("false"), vec![(&*own, visits)]),
        ("all-day", None, None, vec![(built_in, both)]),
        ("all-day", None, Some("false"), vec![(built_in, visits)]),
        ("while-watched", Some(model), None, vec![(&*own, boxes)]),
        ("while-watched", None, None, vec![(built_in, boxes)]),
        ("while-watched", Some(model), Some("false"), vec![]),
        ("off", Some(model), None, vec![]),
    ] {
        let dir = TempDir::new().unwrap();
        let notes = dir.path().join("notes");
        let mut asked = service(dir.path());
        asked
            .env("PATH", &path)
            .env("STAND_IN_NOTES", &notes)
            .env("KITTYCAM_CAMERA", "videotestsrc")
            .env("KITTYCAM_CAT_DETECTION", detection)
            .stderr(Stdio::piped());
        if let Some(model) = model {
            asked.env("KITTYCAM_MODEL", model);
        }
        if let Some(live_boxes) = live_boxes {
            asked.env("KITTYCAM_LIVE_BOXES", live_boxes);
        }
        let mut service = start(&mut asked);
        let started = started(&notes);
        stop(&mut service);
        let log = std::io::read_to_string(service.stderr.take().unwrap()).unwrap();
        let said: Vec<_> = log
            .lines()
            .filter(|line| line.starts_with("looking for cats"))
            .collect();
        let expected: Vec<_> = lines
            .iter()
            .map(|(which, job)| format!("looking for cats with {which} {job}"))
            .collect();
        let case = format!("{detection} {model:?} {live_boxes:?}");
        assert_eq!(said, expected, "{case}: {log}");
        let (_, words) = started.expect("it starts GStreamer");
        let has_pictures = words.iter().any(|word| word == "fd=3");
        assert_eq!(has_pictures, !lines.is_empty(), "{case}: {words:?}");
    }
}

#[test]
fn live_boxes_can_be_turned_off_with_an_option_and_only_yes_or_no_is_taken() {
    for value in ["true", "false"] {
        let dir = TempDir::new().unwrap();
        let mut asked = service(dir.path());
        asked.args(["--live-boxes", value]);
        stop(&mut start(&mut asked));
    }

    let dir = TempDir::new().unwrap();
    let mut option = service(dir.path());
    option.args(["--live-boxes", "maybe"]);
    let mut environment = service(dir.path());
    environment.env("KITTYCAM_LIVE_BOXES", "maybe");
    for mut asked in [option, environment] {
        let output = asked.output().unwrap();
        assert!(!output.status.success());
        let text = String::from_utf8(output.stderr).unwrap();
        assert!(text.contains("'--live-boxes <"), "{text}");
    }
}

/// A camera that fails is otherwise left alone until somebody watches.
#[test]
fn a_camera_that_looks_all_day_is_tried_again_while_nobody_watches() {
    for (detection, tried_again) in [("off", false), ("while-watched", false), ("all-day", true)] {
        let dir = TempDir::new().unwrap();
        let runs = dir.path().join("runs");
        let stand_in = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/stand-in");
        let path = format!("{stand_in}:{}", std::env::var("PATH").unwrap());
        let mut service = start(
            service(dir.path())
                .env("PATH", path)
                .env("STAND_IN_RUNS", &runs)
                .env("KITTYCAM_CAMERA", "videotestsrc")
                .env("KITTYCAM_CAT_DETECTION", detection),
        );
        let count = || fs::read_to_string(&runs).map_or(0, |runs| runs.lines().count());
        let waiting = Instant::now();
        while count() < 3 && waiting.elapsed() < Duration::from_secs(6) {
            sleep(Duration::from_millis(100));
        }
        stop(&mut service);
        assert_eq!(count() >= 3, tried_again, "{detection}: {}", count());
    }
}

/// A picture as if kept this many days ago.
fn old_picture(data_dir: &Path, days: u64, bytes: u64) -> PathBuf {
    let directory = data_dir.join("pictures");
    fs::create_dir_all(&directory).unwrap();
    let taken = SystemTime::now() - Duration::from_secs(days * 24 * 60 * 60);
    let taken = taken.duration_since(UNIX_EPOCH).unwrap().as_millis();
    let picture = directory.join(format!("{taken}-cat.jpg"));
    fs::File::create(&picture).unwrap().set_len(bytes).unwrap();
    picture
}

/// Waits until `service` has deleted a picture, and stops it before failing otherwise.
fn goes(picture: &Path, service: &mut Child) {
    let waiting = Instant::now();
    while picture.exists() {
        if waiting.elapsed() >= Duration::from_secs(5) {
            stop(service);
            panic!("still there: {picture:?}");
        }
        sleep(Duration::from_millis(10));
    }
}

#[test]
fn old_pictures_are_deleted_also_while_none_are_kept() {
    let dir = TempDir::new().unwrap();
    let old = old_picture(dir.path(), 4, 1);
    let mut service = start(&mut service(dir.path()));
    goes(&old, &mut service);
    stop(&mut service);
}

#[test]
fn the_limits_for_kept_pictures_can_be_set() {
    let dir = TempDir::new().unwrap();
    let too_old = old_picture(dir.path(), 8, 1);
    let too_much = old_picture(dir.path(), 5, 60_000_000);
    let young = old_picture(dir.path(), 4, 60_000_000);
    let mut service = start(
        service(dir.path())
            .env("KITTYCAM_PICTURE_DAYS", "7")
            .env("KITTYCAM_PICTURE_MEGABYTES", "100"),
    );
    goes(&too_old, &mut service);
    goes(&too_much, &mut service);
    sleep(Duration::from_millis(100));
    stop(&mut service);
    assert!(young.exists());
}

#[test]
fn unusable_limits_for_kept_pictures_are_refused() {
    let dir = TempDir::new().unwrap();
    for (option, value) in [
        ("--picture-days", "0"),
        ("--picture-days", "3651"),
        ("--picture-megabytes", "99"),
    ] {
        let mut asked = service(dir.path());
        asked.args([option, value]);
        asked.stdout(Stdio::null()).stderr(Stdio::piped());
        let mut asked = asked.spawn().unwrap();
        // One that takes the value would go on as a server.
        let waiting = Instant::now();
        while asked.try_wait().unwrap().is_none() && waiting.elapsed() < Duration::from_secs(5) {
            sleep(Duration::from_millis(10));
        }
        let _ = asked.kill();
        let output = asked.wait_with_output().unwrap();
        let text = String::from_utf8(output.stderr).unwrap();
        let complaint = format!("'{option} <");
        assert!(text.contains(&complaint), "{option} {value}: {text}");
    }
}

#[test]
fn says_whether_pictures_are_kept_when_asked_to_keep_them() {
    let stand_in = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/stand-in");
    let path = format!("{stand_in}:{}", std::env::var("PATH").unwrap());
    // How often it says that it keeps them, and that it keeps none.
    for (camera, detection, keep, kept, none) in [
        (Some("videotestsrc"), "all-day", "true", 1, 0),
        (Some("videotestsrc"), "all-day", "false", 0, 0),
        (Some("videotestsrc"), "off", "true", 0, 1),
        // The test pattern has no detector.
        (None, "all-day", "true", 0, 1),
        (None, "off", "false", 0, 0),
    ] {
        let dir = TempDir::new().unwrap();
        let mut asked = service(dir.path());
        asked
            .env("PATH", &path)
            .env("STAND_IN_NOTES", dir.path().join("notes"))
            .env("KITTYCAM_CAT_DETECTION", detection)
            .env("KITTYCAM_KEEP_PICTURES", keep)
            .stderr(Stdio::piped());
        if let Some(camera) = camera {
            asked.env("KITTYCAM_CAMERA", camera);
        }
        let mut service = start(&mut asked);
        stop(&mut service);
        let log = std::io::read_to_string(service.stderr.take().unwrap()).unwrap();
        let directory = dir.path().join("pictures");
        let line = format!(
            "keeping pictures of what it looks at in {}",
            directory.display()
        );
        assert_eq!(
            log.matches(&line).count(),
            kept,
            "{detection} {keep}: {log}"
        );
        let refusal = "no pictures are kept";
        assert_eq!(
            log.matches(refusal).count(),
            none,
            "{detection} {keep}: {log}"
        );
        if kept == 0 {
            assert!(!directory.exists());
        }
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
