//! What the rest of the service knows about cameras.

use std::time::Duration;

use bytes::Bytes;
use tokio::sync::broadcast;

use crate::quality::Quality;

/// One encoded picture.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Frame {
    /// A complete H.264 access unit in Annex B format. Keyframes include their SPS and PPS.
    pub data: Bytes,
    /// When the picture was taken, counted from when the camera started.
    pub timestamp: Duration,
    pub is_keyframe: bool,
}

/// A source of live video. Each kind of camera has its own adapter.
pub trait Camera: Send + Sync + 'static {
    /// Starts watching. All viewers share one encoding, and slow viewers skip frames.
    fn watch(&self) -> broadcast::Receiver<Frame>;

    /// The quality that was chosen last. Cameras start with the default one.
    fn quality(&self) -> Quality;

    /// Changes the quality for every viewer. The first picture in it is a keyframe.
    fn set_quality(&self, quality: Quality);
}
