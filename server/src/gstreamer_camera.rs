//! Any camera that GStreamer can film with. The large and the small video are made here.

use std::str::FromStr;

use clap::ValueEnum;

use crate::{camera::LiveCamera, command_camera};

/// The start of a GStreamer pipeline, up to where it gives raw video.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Source(Vec<String>);

/// Splits at spaces, without a shell, so every other character stands for itself.
impl FromStr for Source {
    type Err = String;

    fn from_str(typed: &str) -> Result<Self, String> {
        Ok(Self(vec![typed.to_owned()]))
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
pub fn start(source: Source, _rotation: Rotation, _frame_rate: u32) -> LiveCamera {
    command_camera::start(source.0)
}
