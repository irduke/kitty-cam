//! How every camera adapter changes its quality.

use std::{
    fs,
    io::Write,
    process::{Command, Stdio},
    time::Duration,
};

use kittycam::{
    camera::{Camera, Frame},
    command_camera,
    quality::Quality,
    test_pattern,
};
use tempfile::TempDir;
use tokio::{
    sync::broadcast::{Receiver, error::RecvError},
    time::{Instant, advance, pause, resume, sleep, timeout},
};

#[tokio::test]
async fn test_pattern_changes_quality() {
    changes_quality(&test_pattern::start()).await;
}

#[tokio::test]
async fn a_command_changes_quality() {
    changes_quality(&command_camera::start(in_any_quality())).await;
}

#[tokio::test]
async fn test_pattern_can_change_quality_while_nobody_watches() {
    can_change_quality_while_nobody_watches(&test_pattern::start()).await;
}

#[tokio::test]
async fn a_command_can_change_quality_while_nobody_watches() {
    can_change_quality_while_nobody_watches(&command_camera::start(in_any_quality())).await;
}

fn in_any_quality() -> Vec<String> {
    let command = "ffmpeg -loglevel error -re -f lavfi -i testsrc2=size={width}x{height}:rate=30 \
                   -pix_fmt yuv420p -c:v libx264 -profile:v baseline -tune zerolatency \
                   -b:v {bitrate} -g 15 -flush_packets 1 -f h264 -";
    command.split_whitespace().map(str::to_owned).collect()
}

async fn changes_quality(camera: &dyn Camera) {
    let mut frames = camera.watch();
    assert_eq!(camera.quality(), Quality::High);
    let first = next(&mut frames).await;
    assert_eq!(size(&first), "1280x720");

    let mut last = first;
    for (quality, expected) in [(Quality::Low, "640x360"), (Quality::High, "1280x720")] {
        camera.set_quality(quality);
        assert_eq!(camera.quality(), quality);
        let changed = Instant::now();
        loop {
            let frame = next(&mut frames).await;
            assert!(last.timestamp < frame.timestamp, "time never goes back");
            last = frame;
            if last.is_keyframe && size(&last) == expected {
                break;
            }
            assert!(changed.elapsed() < Duration::from_secs(3), "too slow");
        }
    }
}

/// Also when the camera rests meanwhile.
async fn can_change_quality_while_nobody_watches(camera: &dyn Camera) {
    let mut last = next(&mut camera.watch()).await;
    camera.set_watched(false);
    pause();
    advance(Duration::from_secs(60)).await;
    resume();
    camera.set_quality(Quality::Low);
    sleep(Duration::from_millis(100)).await;

    let mut frames = camera.watch();
    camera.set_watched(true);
    let picture_to_start_with = async {
        loop {
            let frame = match frames.recv().await {
                Err(RecvError::Lagged(_)) => continue, // It caught up with the clock.
                frame => frame.expect("the camera keeps running"),
            };
            assert!(last.timestamp < frame.timestamp, "time never goes back");
            last = frame;
            if last.is_keyframe && size(&last) == "640x360" {
                return;
            }
        }
    };
    timeout(Duration::from_secs(5), picture_to_start_with)
        .await
        .expect("a picture to start with, in the new quality");
}

/// A command that films only while no other one does, as cameras demand. It notes when it has filmed.
struct FussyCamera {
    dir: TempDir,
}

impl FussyCamera {
    fn new() -> Self {
        Self {
            dir: TempDir::new().unwrap(),
        }
    }

    /// `linger` is what keeps the command running after its first pictures.
    fn command(&self, note: &str, linger: &str) -> Vec<String> {
        let clip = concat!(env!("CARGO_MANIFEST_DIR"), "/assets/test-pattern.h264");
        let dir = self.dir.path().display();
        let script = format!(
            "exec 9>{dir}/camera; flock -n 9 || {{ echo busy >>{dir}/notes; exit; }}
             cat {clip}; echo {note} >>{dir}/notes; {linger}"
        );
        vec!["sh".into(), "-c".into(), script]
    }

    fn notes(&self) -> Vec<String> {
        let notes = fs::read_to_string(self.dir.path().join("notes")).unwrap_or_default();
        notes.lines().map(str::to_owned).collect()
    }

    async fn notes_after(&self, starts: usize, limit: Duration) -> Vec<String> {
        let started = async {
            while self.notes().len() < starts {
                sleep(Duration::from_millis(5)).await;
            }
        };
        timeout(limit, started).await.expect("it starts in time");
        self.notes()
    }

    /// Changes the quality back and forth, and checks that each command runs once, alone.
    async fn check_changes(&self, linger: &str, limit: Duration) {
        let command = self.command("{width}x{height} {bitrate}", linger);
        let camera = command_camera::start(command);
        let (high, low) = ("1280x720 3000000", "640x360 600000");
        let mut expected = vec![high];
        assert_eq!(self.notes_after(1, limit).await, expected);
        for (quality, note) in [(Quality::Low, low), (Quality::High, high)].repeat(3) {
            camera.set_quality(quality);
            expected.push(note);
            assert_eq!(self.notes_after(expected.len(), limit).await, expected);
        }
    }
}

#[tokio::test]
async fn the_command_runs_again_without_a_pause() {
    let shorter_than_after_a_failure = Duration::from_millis(400);
    let alone = "exec sleep 60";
    let fussy = FussyCamera::new();
    fussy
        .check_changes(alone, shorter_than_after_a_failure)
        .await;
}

#[tokio::test]
async fn everything_the_old_command_started_has_ended_before_the_new_one_starts() {
    let with_a_helper = "sleep 60 & wait";
    let fussy = FussyCamera::new();
    let limit = Duration::from_secs(3);
    fussy.check_changes(with_a_helper, limit).await;
}

#[tokio::test]
async fn a_command_that_has_only_one_quality_is_left_running() {
    let fussy = FussyCamera::new();
    let camera = command_camera::start(fussy.command("only one", "exec sleep 60"));
    fussy.notes_after(1, Duration::from_secs(3)).await;
    camera.set_quality(Quality::Low);
    sleep(Duration::from_millis(300)).await;
    assert_eq!(fussy.notes(), ["only one"]);
}

#[tokio::test]
async fn choosing_the_same_quality_again_changes_nothing() {
    let fussy = FussyCamera::new();
    let camera = command_camera::start(fussy.command("{width}", "exec sleep 60"));
    fussy.notes_after(1, Duration::from_secs(3)).await;
    camera.set_quality(Quality::High);
    sleep(Duration::from_millis(300)).await;
    assert_eq!(fussy.notes(), ["1280"]);
}

#[tokio::test]
async fn a_failing_command_is_tried_at_once_in_a_new_quality() {
    let dir = TempDir::new().unwrap();
    let notes = dir.path().join("notes");
    let script = format!("echo {{width}} >>{}", notes.display());
    let camera = command_camera::start(vec!["sh".into(), "-c".into(), script]);
    // It has failed twice by now, and pauses for a second.
    sleep(Duration::from_millis(800)).await;
    camera.set_quality(Quality::Low);
    sleep(Duration::from_millis(200)).await;
    assert_eq!(fs::read_to_string(notes).unwrap(), "1280\n1280\n640\n");
}

async fn next(frames: &mut Receiver<Frame>) -> Frame {
    timeout(Duration::from_secs(5), frames.recv())
        .await
        .expect("a frame in time")
        .expect("the camera keeps running")
}

/// The size of the picture in a keyframe, according to ffprobe.
fn size(keyframe: &Frame) -> String {
    let mut probe = Command::new("ffprobe")
        .args(["-loglevel", "error", "-f", "h264"])
        .args(["-show_entries", "stream=width,height"])
        .args(["-of", "csv=p=0:s=x", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = probe.stdin.take().unwrap();
    // It may have seen enough before reading everything.
    let _ = input.write_all(&keyframe.data);
    drop(input);
    let output = probe.wait_with_output().unwrap();
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}
