//! Any camera that GStreamer can film with. The large and the small video are made here.

use std::str::FromStr;

use clap::ValueEnum;
use tokio::sync::watch;

use crate::{
    camera::{LiveCamera, Still, Stills},
    command_camera,
    quality::Quality,
    switch::Switch,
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

/// Films with `gst-launch-1.0`, at `frame_rate` pictures a second, and gives still pictures when
/// `stills` says, as `command_camera::start` does. Must be called within a Tokio runtime.
pub fn start(
    source: Source,
    rotation: Rotation,
    frame_rate: u32,
    stills: Stills,
    switch: Switch,
) -> (LiveCamera, watch::Receiver<Still>) {
    let with_stills = stills != Stills::Never;
    let command = command(source, rotation, frame_rate, with_stills);
    command_camera::start(command, stills, switch)
}

/// The start of a branch from a `tee` of this name, which keeps only the newest picture.
fn branch(tee: &str) -> String {
    format!("{tee}. ! queue leaky=downstream max-size-buffers=1 max-size-bytes=0 max-size-time=0")
}

fn command(source: Source, rotation: Rotation, frame_rate: u32, stills: bool) -> Vec<String> {
    let mut command = vec!["gst-launch-1.0".to_owned(), "-q".to_owned()];
    command.extend(source.0);
    let videos = both_qualities(rotation, frame_rate);
    command.extend(videos.split_whitespace().map(str::to_owned));
    if stills {
        let stills = still_pictures(rotation);
        command.extend(stills.split_whitespace().map(str::to_owned));
    }
    command
}

fn flip(rotation: Rotation) -> &'static str {
    match rotation {
        Rotation::None => "videoflip method=none",
        Rotation::Half => "videoflip method=rotate-180",
    }
}

/// One more branch, for still pictures: JPEG files in the size that the source gives, five a second
/// at most. They hold the full range of values, which video mostly does not. Their planes are in an
/// order that cameras hardly ever give, as GStreamer would otherwise leave the range as it is.
fn still_pictures(rotation: Rotation) -> String {
    format!(
        "{branch} ! videorate drop-only=true max-rate=5 ! videoconvert \
         ! video/x-raw,format=YV12,colorimetry=1:4:7:1 ! {flip} ! jpegenc quality=90 \
         ! fdsink fd=3",
        branch = branch("camera"),
        flip = flip(rotation),
    )
}

/// The rest of the pipeline, which makes both videos from the source's pictures. A video that is
/// not read holds up only its own branch, where old pictures make way for new ones.
fn both_qualities(rotation: Rotation, frame_rate: u32) -> String {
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
        "! videorate ! tee name=camera ! videoscale ! videoconvert ! {flip} \
         ! {large} ! tee name=both \
         {branch} ! {high} \
         {branch} ! videoscale ! {small} ! {low}",
        flip = flip(rotation),
        branch = branch("both"),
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
    fn still_pictures_only_add_to_the_command() {
        let command = |stills| {
            let source = "videotestsrc is-live=true".parse().unwrap();
            command(source, Rotation::Half, 30, stills)
        };
        let outputs = |command: &[String]| -> Vec<String> {
            let outputs = command.iter().filter(|word| word.starts_with("fd="));
            outputs.cloned().collect()
        };
        let (plain, with_stills) = (command(false), command(true));
        assert_eq!(outputs(&plain), ["fd=1", "fd=0"]);
        assert_eq!(outputs(&with_stills), ["fd=1", "fd=0", "fd=3"]);
        assert!(with_stills.starts_with(&plain));
    }
}
