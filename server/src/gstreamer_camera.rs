//! Any camera that GStreamer can film with. The large and the small video are made here.

use std::str::FromStr;

use clap::ValueEnum;
use tokio::sync::watch;

use crate::{
    camera::LiveCamera,
    cats::{Cat, Detector, PICTURE_SIZE},
    command_camera,
    quality::Quality,
};

/// The start of a GStreamer pipeline, up to where it gives raw video.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Source(Vec<String>);

/// Splits at spaces, without a shell, so every other character stands for itself.
impl FromStr for Source {
    type Err = String;

    fn from_str(typed: &str) -> Result<Self, String> {
        let words: Vec<_> = typed.split_whitespace().map(str::to_owned).collect();
        if words.is_empty() {
            return Err("the source is empty".to_owned());
        }
        Ok(Self(words))
    }
}

/// How far to turn the picture.
#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub enum Rotation {
    #[value(name = "0")]
    None,
    /// For a camera that hangs upside down.
    #[value(name = "180")]
    Half,
}

/// Films with `gst-launch-1.0`, at `frame_rate` pictures a second. Must be called within a Tokio
/// runtime.
pub fn start(source: Source, rotation: Rotation, frame_rate: u32) -> LiveCamera {
    command_camera::start(command(source, rotation, frame_rate, false))
}

/// Like `start`, and has `detector` look for cats while it films. `found` hears after every look
/// which ones to show, and that there are none when the camera rests.
pub fn start_with_cats(
    source: Source,
    rotation: Rotation,
    frame_rate: u32,
    detector: impl Detector,
    found: watch::Sender<Vec<Cat>>,
) -> LiveCamera {
    let command = command(source, rotation, frame_rate, true);
    command_camera::start_with_cats(command, detector, found)
}

/// Like `start_with_cats`, and goes on looking for them while nobody watches.
pub fn start_looking_all_day(
    source: Source,
    rotation: Rotation,
    frame_rate: u32,
    detector: impl Detector,
    found: watch::Sender<Vec<Cat>>,
) -> LiveCamera {
    let command = command(source, rotation, frame_rate, true);
    command_camera::start_looking_all_day(command, detector, found)
}

/// The start of a branch from the `tee`, which keeps only the newest picture.
const BRANCH: &str =
    "both. ! queue leaky=downstream max-size-buffers=1 max-size-bytes=0 max-size-time=0";

fn command(source: Source, rotation: Rotation, frame_rate: u32, with_cats: bool) -> Vec<String> {
    let mut command = vec!["gst-launch-1.0".to_owned(), "-q".to_owned()];
    command.extend(source.0);
    let rest = both_qualities(rotation, frame_rate);
    command.extend(rest.split_whitespace().map(str::to_owned));
    if with_cats {
        command.extend(small_pictures().split_whitespace().map(str::to_owned));
    }
    command
}

/// One more branch, for the pictures that cats are looked for in, five a second at most.
fn small_pictures() -> String {
    let (width, height) = PICTURE_SIZE;
    format!(
        "{BRANCH} ! videorate drop-only=true max-rate=5 ! videoscale ! videoconvert \
         ! video/x-raw,format=BGR,width={width},height={height},pixel-aspect-ratio=1/1 \
         ! fdsink fd=3"
    )
}

/// The rest of the pipeline, which makes both videos from the source's pictures. A video that is
/// not read holds up only its own branch, where old pictures make way for new ones.
fn both_qualities(rotation: Rotation, frame_rate: u32) -> String {
    let method = match rotation {
        Rotation::None => "none",
        Rotation::Half => "rotate-180",
    };
    let shape = |quality: Quality| {
        let (width, height) = quality.size();
        format!(
            "video/x-raw,format=I420,width={width},height={height},framerate={frame_rate}/1,\
             pixel-aspect-ratio=1/1"
        )
    };
    let encoded = |quality: Quality, descriptor: u8| {
        let kilobits = quality.bitrate() / 1000;
        format!(
            "x264enc tune=zerolatency speed-preset=ultrafast bitrate={kilobits} \
             key-int-max={frame_rate} \
             ! video/x-h264,profile=baseline,stream-format=byte-stream,alignment=au \
             ! fdsink fd={descriptor}"
        )
    };
    format!(
        "! videorate ! videoconvert ! videoscale ! videoflip method={method} \
         ! {large} ! tee name=both \
         {BRANCH} ! {high} \
         {BRANCH} ! videoscale ! {small} ! {low}",
        large = shape(Quality::High),
        small = shape(Quality::Low),
        high = encoded(Quality::High, 1),
        // Standard input, the other pipe to kitty-cam.
        low = encoded(Quality::Low, 0),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn looking_for_cats_only_adds_to_the_command() {
        let command = |with_cats| {
            let source = "videotestsrc is-live=true".parse().unwrap();
            command(source, Rotation::Half, 30, with_cats)
        };
        let outputs = |command: &[String]| -> Vec<String> {
            let outputs = command.iter().filter(|word| word.starts_with("fd="));
            outputs.cloned().collect()
        };
        let (plain, with_cats) = (command(false), command(true));
        assert_eq!(outputs(&plain), ["fd=1", "fd=0"]);
        assert_eq!(outputs(&with_cats), ["fd=1", "fd=0", "fd=3"]);
        assert!(with_cats.starts_with(&plain));
    }
}
