//! The behaviour every camera adapter must have.

mod video;

use std::time::Duration;

use kittycam::{
    camera::{Camera, LiveCamera},
    command_camera,
    gstreamer_camera::{self, Rotation},
    quality::Quality,
    test_pattern,
};
use tokio::time::{Instant, advance, pause, resume, sleep, timeout};
use video::{next, next_within};

const SPS: u8 = 7;
const PPS: u8 = 8;
const SLICE: u8 = 1;
const KEYFRAME_SLICE: u8 = 5;

/// Of every camera whose film is looked at here.
const FRAMES_PER_SECOND: usize = 30;

#[tokio::test]
async fn test_pattern_behaves_like_a_camera() {
    // Longer than one loop of the clip, so that the join is covered too.
    behaves_like_a_camera(&test_pattern::start(), Duration::from_secs(3)).await;
}

#[tokio::test]
async fn gstreamer_behaves_like_a_camera() {
    let source = "videotestsrc is-live=true ! video/x-raw,width=1280,height=720";
    let camera = gstreamer_camera::start(source.parse().unwrap(), Rotation::None, 30);
    behaves_like_a_camera(&camera, Duration::from_secs(3)).await;
}

#[tokio::test]
async fn a_command_behaves_like_a_camera() {
    let camera = command_camera::start(ffmpeg("-t 60", "-x264-params keyint=15:repeat-headers=1"));
    films_well(&camera, Quality::High, Duration::from_secs(3)).await;
}

#[tokio::test]
async fn pictures_made_of_several_slices_stay_whole() {
    let several = "-x264-params keyint=15:repeat-headers=1:slices=4:aud=0";
    let camera = command_camera::start(ffmpeg("-t 60", several));
    films_well(&camera, Quality::High, Duration::from_secs(3)).await;
}

#[tokio::test]
async fn a_command_that_stops_is_started_again() {
    let short = command_camera::start(ffmpeg("-t 0.5", "-x264-params keyint=15:repeat-headers=1"));
    let mut frames = short.watch(Quality::High);
    let mut last = next(&mut frames).await;
    for _ in 0..40 {
        let frame = next(&mut frames).await;
        assert!(
            last.timestamp < frame.timestamp,
            "timestamps always increase"
        );
        last = frame;
    }
}

#[tokio::test]
async fn a_camera_can_be_plugged_in_later() {
    let dir = tempfile::TempDir::new().unwrap();
    let program = dir.path().join("camera");
    let camera = command_camera::start(vec!["sh".into(), program.display().to_string()]);
    let mut frames = camera.watch(Quality::High);
    let early = timeout(Duration::from_secs(1), frames.recv()).await;
    assert!(early.is_err(), "viewers wait");

    let clip = concat!(env!("CARGO_MANIFEST_DIR"), "/assets/test-pattern.h264");
    let film = format!("exec ffmpeg -loglevel error -re -i {clip} -c copy -f h264 -");
    std::fs::write(&program, film).unwrap();
    next(&mut frames).await;
}

#[tokio::test]
async fn everything_the_command_started_ends_with_the_camera() {
    let dir = tempfile::TempDir::new().unwrap();
    let pid_file = dir.path().join("pids");
    let script = format!("sleep 60 & echo $$ $! > {}; wait", pid_file.display());
    let camera = command_camera::start(vec!["sh".into(), "-c".into(), script]);
    let pids = wait_for(|| {
        std::fs::read_to_string(&pid_file)
            .ok()
            .filter(|pids| pids.ends_with('\n'))
    })
    .await;
    let running = || {
        pids.split_whitespace()
            .filter(|pid| is_running(pid))
            .count()
    };
    assert_eq!(running(), 2);
    drop(camera);
    wait_for(|| (running() == 0).then_some(())).await;
}

/// Cameras demand to be used by one program at a time, as the lock does here.
#[tokio::test]
async fn everything_a_failed_command_started_has_ended_before_the_next_run() {
    let dir = tempfile::TempDir::new().unwrap();
    let notes = dir.path().join("notes");
    let script = format!(
        "exec 9>{}; flock -n 9 && echo free >>{notes} || echo busy >>{notes}; sleep 60 >&9 &",
        dir.path().join("camera").display(),
        notes = notes.display()
    );
    let _camera = command_camera::start(vec!["sh".into(), "-c".into(), script]);
    let runs = || std::fs::read_to_string(&notes).unwrap_or_default();
    wait_for(|| (runs().lines().count() >= 3).then_some(())).await;
    assert!(!runs().contains("busy"), "{}", runs());
}

#[tokio::test]
async fn a_command_rests_once_nobody_has_watched_for_half_a_minute() {
    let dir = tempfile::TempDir::new().unwrap();
    let notes = dir.path().join("notes");
    let script = format!("sleep 60 & echo $$ $! >>{}; {}", notes.display(), film());
    let camera = command_camera::start(vec!["sh".into(), "-c".into(), script]);
    let runs = || std::fs::read_to_string(&notes).unwrap_or_default();
    let running = || {
        let runs = runs();
        let words = runs.split_whitespace();
        words.filter(|pid| is_running(pid)).count()
    };
    let last = next(&mut camera.watch(Quality::High)).await;

    for _ in 0..2 {
        camera.set_watched(Quality::High, false);
        film_for(&camera, Quality::High, 25).await;
        camera.set_watched(Quality::High, true);
        film_for(&camera, Quality::High, 5).await;
    }
    assert_eq!(runs().lines().count(), 1, "short absences do not add up");
    assert_eq!(running(), 2);

    rest(&camera).await;
    assert_eq!(runs().lines().count(), 1);
    wait_for(|| (running() == 0).then_some(())).await; // Nobody watches it film.

    let mut frames = camera.watch(Quality::High);
    camera.set_watched(Quality::High, true);
    let first = next(&mut frames).await;
    assert!(first.is_keyframe && first.timestamp > last.timestamp);
    assert_eq!(runs().lines().count(), 2);
}

/// It leaves through the command's standard input. The high one is not read any more after a while.
#[tokio::test]
async fn the_low_quality_alone_keeps_the_command_running() {
    let dir = tempfile::TempDir::new().unwrap();
    let pid_file = dir.path().join("pids");
    let film = film();
    let script = format!(
        "{film} & echo $$ >>{}; exec {film} >&0 </dev/null",
        pid_file.display()
    );
    let camera = command_camera::start(vec!["sh".into(), "-c".into(), script]);
    let runs = || std::fs::read_to_string(&pid_file).unwrap_or_default();
    next(&mut camera.watch(Quality::High)).await;
    camera.set_watched(Quality::High, false);
    camera.set_watched(Quality::Low, true);
    sleep(Duration::from_millis(50)).await; // It hears so before the clock moves.
    for _ in 0..5 {
        // The high one is still wanted, so it may not seem silent either.
        film_for(&camera, Quality::Low, 5).await;
        next(&mut camera.watch(Quality::High)).await;
    }
    film_for(&camera, Quality::Low, 35).await;
    assert_eq!(runs().lines().count(), 1, "it runs on for the low one");

    let killed = std::process::Command::new("kill")
        .args(["-KILL", runs().trim()])
        .status();
    assert!(killed.unwrap().success());
    wait_for(|| (runs().lines().count() == 2).then_some(())).await;
    next(&mut camera.watch(Quality::Low)).await;
}

/// Here the low one stays open, but nothing comes.
#[tokio::test]
async fn only_a_quality_that_somebody_watches_can_be_silent_for_too_long() {
    let dir = tempfile::TempDir::new().unwrap();
    let notes = dir.path().join("notes");
    let film = film();
    let script = format!(
        "echo run >>{}; exec {film} 3>&0 </dev/null",
        notes.display()
    );
    let runs = || std::fs::read_to_string(&notes).map_or(0, |notes| notes.lines().count());
    let camera = command_camera::start(vec!["sh".into(), "-c".into(), script]);
    next(&mut camera.watch(Quality::High)).await;
    film_for(&camera, Quality::High, 45).await;
    assert_eq!(runs(), 1, "nobody misses the low one");

    camera.set_watched(Quality::Low, true);
    sleep(Duration::from_millis(100)).await;
    film_for(&camera, Quality::High, 5).await;
    assert_eq!(runs(), 1, "it may still come");
    skip(6).await;
    wait_for(|| (runs() == 2).then_some(())).await;
}

#[tokio::test]
async fn a_failing_command_runs_once_and_then_not_until_somebody_watches() {
    let dir = tempfile::TempDir::new().unwrap();
    let notes = dir.path().join("notes");
    let script = format!("echo run >>{}", notes.display());
    let runs = || std::fs::read_to_string(&notes).map_or(0, |notes| notes.lines().count());
    let camera = command_camera::start(vec!["sh".into(), "-c".into(), script]);
    // The service says so at once, before the command has started.
    camera.set_watched(Quality::High, false);
    wait_for(|| (runs() > 0).then_some(())).await;

    for _ in 0..3 {
        sleep(Duration::from_millis(100)).await;
        skip(20).await;
    }
    sleep(Duration::from_millis(100)).await;
    assert_eq!(runs(), 1, "nobody needs it");

    camera.set_watched(Quality::High, true);
    wait_for(|| (runs() > 1).then_some(())).await;
}

#[tokio::test]
async fn a_new_viewer_does_not_wait_for_the_next_try() {
    let unreliable = UnreliableCamera::that_keeps_failing().await;
    unreliable.camera.set_watched(Quality::High, false);
    sleep(Duration::from_millis(50)).await;
    unreliable.plug_in();
    unreliable.camera.set_watched(Quality::High, true);
    unreliable.films_soon().await;
}

#[tokio::test]
async fn a_command_that_worked_until_it_rested_is_soon_tried_again() {
    let unreliable = UnreliableCamera::that_keeps_failing().await;
    unreliable.plug_in();
    skip(20).await;
    unreliable.films_soon().await;
    rest(&unreliable.camera).await;

    unreliable.unplug();
    unreliable.camera.set_watched(Quality::High, true);
    sleep(Duration::from_millis(50)).await; // It fails once.
    unreliable.plug_in();
    unreliable.films_soon().await;
}

/// A command whose program is missing while it is unplugged, so that it fails without delay.
struct UnreliableCamera {
    dir: tempfile::TempDir,
    camera: LiveCamera,
}

impl UnreliableCamera {
    /// It has failed so often that it is now tried only every 10 seconds.
    async fn that_keeps_failing() -> Self {
        let dir = tempfile::TempDir::new().unwrap();
        let program = dir.path().join("sh").display().to_string();
        let camera = command_camera::start(vec![program, "-c".into(), film()]);
        for _ in 0..8 {
            sleep(Duration::from_millis(10)).await;
            skip(20).await;
        }
        sleep(Duration::from_millis(10)).await;
        Self { dir, camera }
    }

    fn plug_in(&self) {
        std::os::unix::fs::symlink("/bin/sh", self.dir.path().join("sh")).unwrap();
    }

    fn unplug(&self) {
        std::fs::remove_file(self.dir.path().join("sh")).unwrap();
    }

    /// Sooner than after those 10 seconds.
    async fn films_soon(&self) {
        let limit = Duration::from_secs(8);
        next_within(limit, &mut self.camera.watch(Quality::High)).await;
    }
}

/// Leaves the camera alone until it rests.
async fn rest(camera: &dyn Camera) {
    camera.set_watched(Quality::High, false);
    sleep(Duration::from_millis(50)).await; // It hears so before the clock moves.
    film_for(camera, Quality::High, 25).await;
    for _ in 0..3 {
        skip(5).await;
        sleep(Duration::from_millis(100)).await;
    }
}

/// Lets the camera film for this long, in steps too short for it to be taken for a silent one.
async fn film_for(camera: &dyn Camera, quality: Quality, seconds: u64) {
    for _ in 0..seconds / 5 {
        skip(5).await;
        next(&mut camera.watch(quality)).await;
    }
}

/// Moves the clock on without waiting. What the command does still takes real time.
async fn skip(seconds: u64) {
    pause();
    advance(Duration::from_secs(seconds)).await;
    resume();
}

/// Whether a process still runs, rather than only waiting for its parent to notice its end.
fn is_running(pid: &str) -> bool {
    std::fs::read_to_string(format!("/proc/{pid}/stat")).is_ok_and(|stat| !stat.contains(") Z "))
}

/// What a shell runs to film.
fn film() -> String {
    ffmpeg("-t 60", "-x264-params keyint=15:repeat-headers=1").join(" ")
}

/// A command that films a moving picture in real time.
fn ffmpeg(length: &str, encoding: &str) -> Vec<String> {
    format!(
        "ffmpeg -loglevel error -re -f lavfi {length} -i testsrc2=size=320x180:rate=30 \
         -pix_fmt yuv420p -c:v libx264 -profile:v baseline -tune zerolatency {encoding} \
         -flush_packets 1 -f h264 -"
    )
    .split_whitespace()
    .map(str::to_owned)
    .collect()
}

/// Less than the 10 seconds after which a camera is taken for silent.
async fn wait_for<T>(mut check: impl FnMut() -> Option<T>) -> T {
    timeout(Duration::from_secs(8), async {
        loop {
            if let Some(found) = check() {
                return found;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("it happens in time")
}

async fn behaves_like_a_camera(camera: &dyn Camera, watch_for: Duration) {
    for quality in [Quality::High, Quality::Low] {
        camera.set_watched(quality, true);
    }
    tokio::join!(
        films_well(camera, Quality::High, watch_for),
        films_well(camera, Quality::Low, watch_for)
    );
}

async fn films_well(camera: &dyn Camera, quality: Quality, watch_for: Duration) {
    let (mut one, mut two) = (camera.watch(quality), camera.watch(quality));
    // When each one after the first came.
    let mut arrivals = vec![];
    let mut frames = vec![next(&mut one).await];
    let started = Instant::now(); // after the camera has warmed up
    assert_eq!(next(&mut two).await, frames[0], "viewers share frames");

    while started.elapsed() < watch_for || frames.len() < 2 * FRAMES_PER_SECOND {
        frames.push(next(&mut one).await);
        arrivals.push(started.elapsed());
    }

    for frame in &frames {
        let units = nal_unit_types(&frame.data);
        assert_eq!(first_slices(&frame.data), 1, "one whole picture each");
        assert!(!units.is_empty(), "frames are Annex B");
        assert_eq!(units.contains(&KEYFRAME_SLICE), frame.is_keyframe);
        if frame.is_keyframe {
            assert!(units.contains(&SPS) && units.contains(&PPS), "{units:?}");
        }
    }

    assert!(
        frames
            .windows(2)
            .all(|pair| pair[0].timestamp < pair[1].timestamp),
        "timestamps always increase"
    );

    // The least of the last few, because any one may come late on a busy machine.
    let drifts = frames[1..].iter().zip(&arrivals).map(|(frame, arrival)| {
        let filmed = frame.timestamp - frames[0].timestamp;
        filmed.abs_diff(*arrival)
    });
    let drift = drifts.rev().take(10).min().unwrap();
    assert!(drift < Duration::from_millis(300), "drifted by {drift:?}");

    // Counted, because a busy machine needs longer for them.
    let mut between_keyframes = frames.split(|frame| frame.is_keyframe);
    assert!(
        between_keyframes.all(|others| others.len() < FRAMES_PER_SECOND),
        "a new viewer waits a second at most for a picture"
    );
}

/// How many pictures begin here. Only a picture's first slice starts at macroblock 0, which H.264
/// writes as a leading 1 bit.
fn first_slices(data: &[u8]) -> usize {
    data.windows(5)
        .filter(|bytes| bytes.starts_with(&[0, 0, 1]))
        .filter(|bytes| matches!(bytes[3] & 0x1f, SLICE | KEYFRAME_SLICE) && bytes[4] & 0x80 != 0)
        .count()
}

fn nal_unit_types(data: &[u8]) -> Vec<u8> {
    data.windows(4)
        .filter(|bytes| bytes.starts_with(&[0, 0, 1]))
        .map(|bytes| bytes[3] & 0x1f)
        .collect()
}
