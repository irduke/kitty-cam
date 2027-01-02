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

use crate::{quality::Quality, switch::Switch};

/// One encoded picture.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Frame {
    /// A complete H.264 access unit in Annex B format. Keyframes include their SPS and PPS.
    pub data: Bytes,
    /// When the picture was taken, counted from when the camera started.
    pub timestamp: Duration,
    pub is_keyframe: bool,
}

/// When a camera is to give still pictures, besides its video.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stills {
    Never,
    /// While it films for its video.
    WhileFilming,
    /// It goes on filming for them while its video is not wanted, as long as somebody receives them.
    AllDay,
}

/// The newest still picture from a camera.
#[derive(Clone, Debug, Default)]
pub struct Still {
    /// Counts the runs of the camera that are over, whose pictures are of no interest any more.
    pub runs_over: u64,
    /// A JPEG file, of whatever size the camera gives. There is none between runs.
    pub jpeg: Option<Bytes>,
}

/// A source of live video. Each kind of camera has its own adapter.
pub trait Camera: Send + Sync + 'static {
    /// The feed in this quality, which all its viewers share. Slow viewers skip frames. The
    /// timestamps of both feeds come from one clock.
    fn watch(&self, quality: Quality) -> broadcast::Receiver<Frame>;

    /// Says whether this feed is wanted, by someone who watches or asked to film. It may rest
    /// while it is not, and then goes on with a keyframe. At first the high one counts as watched
    /// and the low one does not.
    fn set_watched(&self, quality: Quality, watched: bool);

    /// The switch that it obeys: it does not film while that is off.
    fn switch(&self) -> Switch;
}

/// One of something for each quality.
pub struct Feeds<T> {
    pub high: T,
    pub low: T,
}

impl<T> Feeds<T> {
    fn get(&self, quality: Quality) -> &T {
        match quality {
            Quality::High => &self.high,
            Quality::Low => &self.low,
        }
    }
}

/// How long nothing may come from a camera before it counts as stopped.
pub const LONGEST_SILENCE: Duration = Duration::from_secs(10);

/// About a second of video.
const FRAMES_KEPT: usize = 30;

/// A camera whose video is made by a task. When either ends, so does the other.
pub struct LiveCamera {
    frames: Feeds<WeakSender<Frame>>,
    watched: Feeds<watch::Sender<bool>>,
    /// Whether either of `watched` is true, worked out from them whenever one is set.
    any_watched: watch::Sender<bool>,
    filming: JoinHandle<()>,
    switch: Switch,
}

impl LiveCamera {
    /// Starts `film`, which sends the pictures of both qualities and hears which of them are
    /// watched. It must obey `switch`. Must be called within a Tokio runtime.
    pub fn start<Filming>(
        switch: Switch,
        film: impl FnOnce(Feeds<broadcast::Sender<Frame>>, Feeds<watch::Receiver<bool>>) -> Filming,
    ) -> Self
    where
        Filming: Future<Output = ()> + Send + 'static,
    {
        let frames = Feeds {
            high: broadcast::Sender::new(FRAMES_KEPT),
            low: broadcast::Sender::new(FRAMES_KEPT),
        };
        let watched = Feeds {
            high: watch::Sender::new(true),
            low: watch::Sender::new(false),
        };
        let weak = Feeds {
            high: frames.high.downgrade(),
            low: frames.low.downgrade(),
        };
        let heard = Feeds {
            high: watched.high.subscribe(),
            low: watched.low.subscribe(),
        };
        Self {
            frames: weak,
            filming: tokio::spawn(film(frames, heard)),
            watched,
            any_watched: watch::Sender::new(true),
            switch,
        }
    }
}

impl LiveCamera {
    /// Says while either feed is watched.
    pub fn watched(&self) -> watch::Receiver<bool> {
        self.any_watched.subscribe()
    }
}

impl Camera for LiveCamera {
    fn watch(&self, quality: Quality) -> broadcast::Receiver<Frame> {
        let frames = self.frames.get(quality).upgrade();
        // Without the task there is only the end of the video to receive.
        frames.map_or_else(|| broadcast::channel(1).1, |frames| frames.subscribe())
    }

    fn set_watched(&self, quality: Quality, watched: bool) {
        self.watched.get(quality).send_if_modified(|was| {
            let changed = *was != watched;
            *was = watched;
            changed
        });
        // Read under the lock of what it writes, so that the last one to write has seen all.
        self.any_watched.send_if_modified(|any| {
            let now = *self.watched.high.borrow() || *self.watched.low.borrow();
            let changed = *any != now;
            *any = now;
            changed
        });
    }

    fn switch(&self) -> Switch {
        self.switch.clone()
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
    async fn says_while_either_feed_is_watched() {
        let camera = LiveCamera::start(Switch::default(), async |_frames, _wanted| {});
        let watched = camera.watched();
        assert!(*watched.borrow(), "the high one is at first");
        for (quality, set, expected) in [
            (Quality::High, false, false),
            (Quality::Low, true, true),
            (Quality::High, true, true),
            (Quality::Low, false, true),
            (Quality::High, false, false),
        ] {
            camera.set_watched(quality, set);
            assert_eq!(*watched.borrow(), expected, "{quality:?} {set}");
        }
    }

    #[tokio::test]
    async fn the_video_ends_when_filming_goes_wrong() {
        let camera = LiveCamera::start(Switch::default(), async |_frames, _wanted| {
            panic!("on purpose")
        });
        for quality in [Quality::High, Quality::Low, Quality::High] {
            assert_eq!(camera.watch(quality).recv().await, Err(RecvError::Closed));
        }
    }
}
