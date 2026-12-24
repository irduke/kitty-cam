//! What the rest of the service knows about cameras.

use std::time::Duration;

use bytes::Bytes;
use tokio::{
    sync::{
        broadcast::{self, WeakSender},
        watch,
    },
    task::JoinHandle,
};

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

    /// Says whether anybody watches. A camera may rest while nobody does, and keeps its quality.
    fn set_watched(&self, watched: bool);
}

/// What a camera should do now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Wanted {
    pub quality: Quality,
    pub watched: bool,
}

/// About a second of video.
const FRAMES_KEPT: usize = 30;

/// A camera whose video is made by a task. When either ends, so does the other.
pub struct LiveCamera {
    frames: WeakSender<Frame>,
    wanted: watch::Sender<Wanted>,
    filming: JoinHandle<()>,
}

impl LiveCamera {
    /// Starts `film`, which sends every picture and follows what is wanted. Must be called within
    /// a Tokio runtime.
    pub fn start<Filming>(
        film: impl FnOnce(broadcast::Sender<Frame>, watch::Receiver<Wanted>) -> Filming,
    ) -> Self
    where
        Filming: Future<Output = ()> + Send + 'static,
    {
        let frames = broadcast::Sender::new(FRAMES_KEPT);
        // Filming at first shows in the log whether the camera works, before anybody needs it.
        let wanted = watch::Sender::new(Wanted {
            quality: Quality::default(),
            watched: true,
        });
        Self {
            frames: frames.downgrade(),
            filming: tokio::spawn(film(frames, wanted.subscribe())),
            wanted,
        }
    }
}

impl Camera for LiveCamera {
    fn watch(&self) -> broadcast::Receiver<Frame> {
        let frames = self.frames.upgrade();
        // Without the task there is only the end of the video to receive.
        frames.map_or_else(|| broadcast::channel(1).1, |frames| frames.subscribe())
    }

    fn quality(&self) -> Quality {
        self.wanted.borrow().quality
    }

    fn set_quality(&self, quality: Quality) {
        self.wanted.send_modify(|wanted| wanted.quality = quality);
    }

    fn set_watched(&self, watched: bool) {
        self.wanted.send_if_modified(|wanted| {
            let changed = wanted.watched != watched;
            wanted.watched = watched;
            changed
        });
    }
}

impl Drop for LiveCamera {
    fn drop(&mut self) {
        self.filming.abort();
    }
}

#[cfg(test)]
mod tests {
    use tokio::sync::broadcast::error::RecvError;

    use super::*;

    #[tokio::test]
    async fn the_video_ends_when_filming_goes_wrong() {
        let camera = LiveCamera::start(async |_frames, _wanted| panic!("on purpose"));
        assert_eq!(camera.watch().recv().await, Err(RecvError::Closed));
        assert_eq!(camera.watch().recv().await, Err(RecvError::Closed));
    }
}
