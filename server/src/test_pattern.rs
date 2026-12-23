//! A camera that needs no hardware: it loops a short clip.

use std::{iter::from_fn, time::Duration};

use tokio::{
    sync::broadcast::{self, WeakSender},
    time::interval,
};

use crate::{
    camera::{Camera, Frame},
    h264::{Picture, Pictures},
};

/// H.264 in Annex B format, starting with a keyframe and with no B-frames.
const CLIP: &[u8] = include_bytes!("../assets/test-pattern.h264");
const FRAMES_PER_SECOND: u32 = 30;

pub struct TestPattern {
    frames: broadcast::Sender<Frame>,
}

impl TestPattern {
    /// Starts the clip. Must be called within a Tokio runtime.
    pub fn start() -> Self {
        let one_second = FRAMES_PER_SECOND as usize;
        let frames = broadcast::Sender::new(one_second);
        tokio::spawn(play(frames.downgrade()));
        Self { frames }
    }
}

impl Camera for TestPattern {
    fn watch(&self) -> broadcast::Receiver<Frame> {
        self.frames.subscribe()
    }
}

/// Loops the clip in real time until the camera is dropped.
async fn play(camera: WeakSender<Frame>) {
    let frame_time = Duration::from_secs(1) / FRAMES_PER_SECOND;
    let mut clock = interval(frame_time);

    for (index, picture) in (0..).zip(looped_pictures()) {
        clock.tick().await;
        let Some(frames) = camera.upgrade() else {
            return;
        };
        // Sending only fails when nobody is watching, which is fine.
        let _ = frames.send(Frame {
            data: picture.data,
            timestamp: frame_time * index,
            is_keyframe: picture.is_keyframe,
        });
    }
}

/// The clip's pictures, over and over.
fn looped_pictures() -> impl Iterator<Item = Picture> {
    let mut pictures = Pictures::default();
    from_fn(move || {
        pictures.next().or_else(|| {
            pictures.push(CLIP);
            pictures.next()
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::{sync::broadcast::error::RecvError, time::timeout};

    #[test]
    fn splits_the_clip_into_every_picture_without_losing_a_byte() {
        let pictures: Vec<_> = looped_pictures().take(60).map(|p| p.data).collect();
        assert_eq!(pictures.concat(), CLIP);
    }

    #[test]
    fn finds_a_keyframe_every_half_second() {
        let keyframes: Vec<_> = looped_pictures()
            .take(60)
            .enumerate()
            .filter(|(_, picture)| picture.is_keyframe)
            .map(|(index, _)| index)
            .collect();
        assert_eq!(keyframes, [0, 15, 30, 45]);
    }

    #[tokio::test]
    async fn stops_when_dropped() {
        let camera = TestPattern::start();
        let mut frames = camera.watch();
        frames.recv().await.expect("a running camera sends frames");

        drop(camera);

        let stopped = async { while frames.recv().await != Err(RecvError::Closed) {} };
        timeout(Duration::from_secs(1), stopped)
            .await
            .expect("no more frames after those already sent");
    }
}
