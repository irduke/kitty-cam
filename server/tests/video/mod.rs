//! How tests film, and what they want to know about video. ffmpeg makes it and looks at it.
#![allow(dead_code)] // Each test file uses only some of this.

use std::{
    io::Write,
    process::{Command, Stdio},
    time::Duration,
};

use kittycam::{
    camera::{Camera, Frame},
    quality::Quality,
};
use tokio::{
    sync::broadcast::{Receiver, error::RecvError},
    time::{advance, pause, resume, sleep, timeout},
};

/// Waits long, because GStreamer looks through all its plugins when it runs for the first time.
pub async fn next(frames: &mut Receiver<Frame>) -> Frame {
    next_within(Duration::from_secs(30), frames).await
}

pub async fn next_within(limit: Duration, frames: &mut Receiver<Frame>) -> Frame {
    let frame = async {
        loop {
            match frames.recv().await {
                // A slow machine may read too late.
                Err(RecvError::Lagged(_)) => {}
                frame => return frame.expect("the camera keeps running"),
            }
        }
    };
    timeout(limit, frame).await.expect("a frame in time")
}

/// The size of the picture in a keyframe.
pub fn size(keyframe: &Frame) -> String {
    probe("stream=width,height", &keyframe.data)
}

/// What ffprobe says about H.264 video, with an `x` between the answers.
pub fn probe(entries: &str, video: &[u8]) -> String {
    let mut ffprobe = Command::new("ffprobe");
    ffprobe.args(["-loglevel", "error", "-f", "h264"]).args([
        "-show_entries",
        entries,
        "-of",
        "csv=p=0:s=x",
        "-",
    ]);
    let output = String::from_utf8(run(&mut ffprobe, video)).unwrap();
    output.trim().to_owned()
}

/// How bright the first picture is, averaged over each cell of a grid, row by row.
pub fn brightness(video: &[u8], columns: u32, rows: u32) -> Vec<u8> {
    let mut ffmpeg = Command::new("ffmpeg");
    ffmpeg
        .args(["-loglevel", "error", "-f", "h264", "-i", "-"])
        .args(["-frames:v", "1", "-pix_fmt", "gray", "-f", "rawvideo"])
        .args(["-vf", &format!("scale={columns}:{rows}:flags=area"), "-"]);
    run(&mut ffmpeg, video)
}

/// How bright each picture is, on average.
pub fn brightness_of_each(video: &[u8]) -> Vec<u8> {
    let mut ffmpeg = Command::new("ffmpeg");
    ffmpeg
        .args(["-loglevel", "error", "-f", "h264", "-i", "-"])
        .args(["-pix_fmt", "gray", "-f", "rawvideo"])
        .args(["-vf", "scale=1:1:flags=area", "-"]);
    run(&mut ffmpeg, video)
}

fn run(command: &mut Command, video: &[u8]) -> Vec<u8> {
    let command = command.stdin(Stdio::piped()).stdout(Stdio::piped());
    let mut running = command.spawn().unwrap();
    let mut input = running.stdin.take().unwrap();
    // It may have seen enough before reading everything.
    let _ = input.write_all(video);
    drop(input);
    running.wait_with_output().unwrap().stdout
}

/// Leaves the camera alone until it rests.
pub async fn rest(camera: &dyn Camera) {
    camera.set_watched(Quality::High, false);
    sleep(Duration::from_millis(50)).await; // It hears so before the clock moves.
    film_for(camera, Quality::High, 25).await;
    for _ in 0..3 {
        skip(5).await;
        // Long enough for another of the pictures that cats are looked for in.
        sleep(Duration::from_millis(300)).await;
    }
}

/// Lets the camera film for this long, in steps too short for it to be taken for a silent one.
pub async fn film_for(camera: &dyn Camera, quality: Quality, seconds: u64) {
    for _ in 0..seconds / 5 {
        skip(5).await;
        next(&mut camera.watch(quality)).await;
    }
}

/// Moves the clock on without waiting. What the command does still takes real time.
pub async fn skip(seconds: u64) {
    pause();
    advance(Duration::from_secs(seconds)).await;
    resume();
}

/// What a shell runs to film.
pub fn film() -> String {
    ffmpeg("-t 60", "-x264-params keyint=15:repeat-headers=1").join(" ")
}

/// A command that films a moving picture in real time.
pub fn ffmpeg(length: &str, encoding: &str) -> Vec<String> {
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
pub async fn wait_for<T>(mut check: impl FnMut() -> Option<T>) -> T {
    timeout(Duration::from_secs(8), async {
        loop {
            if let Some(found) = check() {
                return found;
            }
            sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("it happens in time")
}
