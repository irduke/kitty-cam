//! A camera that needs no hardware: it loops a short clip.

use std::time::Duration;

use bytes::Bytes;
use tokio::{
    sync::broadcast::{self, WeakSender},
    time::interval,
};

use crate::camera::{Camera, Frame};

/// H.264 in Annex B format, starting with a keyframe and with no B-frames.
const CLIP: &[u8] = include_bytes!("../assets/test-pattern.h264");
const FRAMES_PER_SECOND: u32 = 30;

/// Every picture in the clip starts with this access unit delimiter.
const PICTURE_START: &[u8] = &[0, 0, 0, 1, 9];
const NAL_UNIT_START: &[u8] = &[0, 0, 1];
const KEYFRAME_SLICE: u8 = 5;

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
    let pictures: Vec<_> = split_pictures(CLIP)
        .into_iter()
        .map(|picture| (is_keyframe(&picture), picture))
        .collect();
    let mut clock = interval(frame_time);

    for (index, (is_keyframe, picture)) in (0..).zip(pictures.iter().cycle()) {
        clock.tick().await;
        let Some(frames) = camera.upgrade() else {
            return;
        };
        // Sending only fails when nobody is watching, which is fine.
        let _ = frames.send(Frame {
            data: picture.clone(),
            timestamp: frame_time * index,
            is_keyframe: *is_keyframe,
        });
    }
}

fn split_pictures(clip: &'static [u8]) -> Vec<Bytes> {
    let mut starts: Vec<_> = clip
        .windows(PICTURE_START.len())
        .enumerate()
        .filter(|(_, bytes)| *bytes == PICTURE_START)
        .map(|(position, _)| position)
        .collect();
    starts.push(clip.len());

    starts
        .windows(2)
        .map(|bounds| Bytes::from_static(&clip[bounds[0]..bounds[1]]))
        .collect()
}

fn is_keyframe(picture: &[u8]) -> bool {
    picture
        .windows(NAL_UNIT_START.len() + 1)
        .filter_map(|bytes| bytes.strip_prefix(NAL_UNIT_START))
        .any(|header| header[0] & 0x1f == KEYFRAME_SLICE)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::{sync::broadcast::error::RecvError, time::timeout};

    #[test]
    fn splits_the_clip_into_every_picture_without_losing_a_byte() {
        let pictures = split_pictures(CLIP);
        assert_eq!(pictures.len(), 60);
        assert_eq!(pictures.concat(), CLIP);
    }

    #[test]
    fn finds_a_keyframe_every_half_second() {
        let keyframes: Vec<_> = split_pictures(CLIP)
            .iter()
            .enumerate()
            .filter(|(_, picture)| is_keyframe(picture))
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
