//! How good, and so how large, the video is.

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Quality {
    /// 1280x720.
    #[default]
    High,
    /// 640x360, for slow connections.
    Low,
}

impl Quality {
    /// Width and height, in pixels.
    pub fn size(self) -> (u32, u32) {
        match self {
            Self::High => (1280, 720),
            Self::Low => (640, 360),
        }
    }

    /// Bits per second, for cameras that let us choose.
    pub fn bitrate(self) -> u32 {
        match self {
            Self::High => 3_000_000,
            Self::Low => 600_000,
        }
    }
}
