//! What tests want to know about video. ffmpeg looks at it.
#![allow(dead_code)] // Each test file uses only some of this.

use std::{
    io::Write,
    process::{Command, Stdio},
    time::Duration,
};

use kittycam::camera::Frame;
use tokio::{
    sync::broadcast::{Receiver, error::RecvError},
    time::timeout,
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

fn run(command: &mut Command, video: &[u8]) -> Vec<u8> {
    let command = command.stdin(Stdio::piped()).stdout(Stdio::piped());
    let mut running = command.spawn().unwrap();
    let mut input = running.stdin.take().unwrap();
    // It may have seen enough before reading everything.
    let _ = input.write_all(video);
    drop(input);
    running.wait_with_output().unwrap().stdout
}
