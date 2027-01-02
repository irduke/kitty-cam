//! Any camera that GStreamer can film with. The large and the small video are made here.

use std::str::FromStr;

use clap::ValueEnum;
use tokio::sync::watch;

use crate::{
    camera::LiveCamera,
    cats::{Cat, Detector, PictureSize, kept::Keeper},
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

/// Films with `gst-launch-1.0`, at `frame_rate` pictures a second. Must be called within a Tokio
/// runtime.
pub fn start(source: Source, rotation: Rotation, frame_rate: u32, switch: Switch) -> LiveCamera {
    command_camera::start(command(source, rotation, frame_rate, None), switch)
}

/// Like `start`, and has `detector` look for cats while it films. `found` hears after every look
/// which ones to show, and that there are none when the camera rests. With `all_day`, it never does.
/// `keeper`, if there is one, keeps some of the pictures that were looked at.
#[expect(clippy::too_many_arguments, reason = "each is a setting of its own")]
pub fn start_with_cats(
    source: Source,
    rotation: Rotation,
    frame_rate: u32,
    detector: impl Detector,
    found: watch::Sender<Vec<Cat>>,
    all_day: bool,
    keeper: Option<Keeper>,
    switch: Switch,
) -> LiveCamera {
    let command = command(source, rotation, frame_rate, Some(detector.picture_size()));
    command_camera::start_with_cats(command, detector, found, all_day, keeper, switch)
}

/// The start of a branch from the `tee`, which keeps only the newest picture.
const BRANCH: &str =
    "both. ! queue leaky=downstream max-size-buffers=1 max-size-bytes=0 max-size-time=0";

fn command(
    source: Source,
    rotation: Rotation,
    frame_rate: u32,
    for_cats: Option<PictureSize>,
) -> Vec<String> {
    let mut command = vec!["gst-launch-1.0".to_owned(), "-q".to_owned()];
    command.extend(source.0);
    let rest = both_qualities(rotation, frame_rate);
    command.extend(rest.split_whitespace().map(str::to_owned));
    if let Some(size) = for_cats {
        command.extend(small_pictures(size).split_whitespace().map(str::to_owned));
    }
    command
}

/// One more branch, for the pictures that cats are looked for in, five a second at most. One of
/// another shape is stretched, as borders would move the boxes.
fn small_pictures(size: PictureSize) -> String {
    let PictureSize { width, height } = size;
    format!(
        "{BRANCH} ! videorate drop-only=true max-rate=5 \
         ! videoscale add-borders=false ! videoconvert \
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
        let size = PictureSize {
            width: 416,
            height: 234,
        };
        let command = |for_cats| {
            let source = "videotestsrc is-live=true".parse().unwrap();
            command(source, Rotation::Half, 30, for_cats)
        };
        let outputs = |command: &[String]| -> Vec<String> {
            let outputs = command.iter().filter(|word| word.starts_with("fd="));
            outputs.cloned().collect()
        };
        let (plain, with_cats) = (command(None), command(Some(size)));
        assert_eq!(outputs(&plain), ["fd=1", "fd=0"]);
        assert_eq!(outputs(&with_cats), ["fd=1", "fd=0", "fd=3"]);
        assert!(with_cats.starts_with(&plain));
    }
}
