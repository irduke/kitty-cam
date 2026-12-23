//! A camera that needs no hardware: it loops a short clip.

use std::{iter::from_fn, time::Duration};

use tokio::{
    sync::{
        broadcast::{self, WeakSender},
        watch,
    },
    time::interval,
};

use crate::{
    camera::{Camera, Frame},
    h264::{Picture, Pictures},
    quality::Quality,
};

/// Both clips are two seconds of H.264 in Annex B format, start with a keyframe and have no
/// B-frames. Made with:
/// `ffmpeg -f lavfi -i testsrc2=size=1280x720:rate=30 -t 2 -pix_fmt yuv420p -c:v libx264
/// -profile:v baseline -level 3.1 -preset veryslow -crf 28
/// -x264-params keyint=15:scenecut=0:bframes=0:repeat-headers=1:aud=1 test-pattern.h264`,
/// and the low one with `size=640x360` and `-b:v 800k` in place of `-crf 28`.
const HIGH_CLIP: &[u8] = include_bytes!("../assets/test-pattern.h264");
const LOW_CLIP: &[u8] = include_bytes!("../assets/test-pattern-low.h264");
const FRAMES_PER_SECOND: u32 = 30;

pub struct TestPattern {
    frames: broadcast::Sender<Frame>,
    quality: watch::Sender<Quality>,
}

impl TestPattern {
    /// Starts the clip. Must be called within a Tokio runtime.
    pub fn start() -> Self {
        let one_second = FRAMES_PER_SECOND as usize;
        let frames = broadcast::Sender::new(one_second);
        let quality = watch::Sender::default();
        tokio::spawn(play(frames.downgrade(), quality.subscribe()));
        Self { frames, quality }
    }
}

impl Camera for TestPattern {
    fn watch(&self) -> broadcast::Receiver<Frame> {
        self.frames.subscribe()
    }

    fn quality(&self) -> Quality {
        *self.quality.borrow()
    }

    fn set_quality(&self, quality: Quality) {
        self.quality.send_replace(quality);
    }
}

/// Loops the clip in real time until the camera is dropped.
async fn play(camera: WeakSender<Frame>, quality: watch::Receiver<Quality>) {
    let frame_time = Duration::from_secs(1) / FRAMES_PER_SECOND;
    let mut clock = interval(frame_time);

    for (index, picture) in (0..).zip(pictures(quality)) {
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

/// The pictures of the clip in the chosen quality, over and over. A new choice starts its clip
/// from the beginning.
fn pictures(quality: watch::Receiver<Quality>) -> impl Iterator<Item = Picture> {
    let mut playing = *quality.borrow();
    let mut pictures = looped(playing);
    from_fn(move || {
        let chosen = *quality.borrow();
        if chosen != playing {
            playing = chosen;
            pictures = looped(playing);
        }
        pictures.next()
    })
}

fn looped(quality: Quality) -> impl Iterator<Item = Picture> {
    let clip = match quality {
        Quality::High => HIGH_CLIP,
        Quality::Low => LOW_CLIP,
    };
    let mut pictures = Pictures::default();
    from_fn(move || {
        pictures.next().or_else(|| {
            pictures.push(clip);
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
        for (quality, clip) in [(Quality::High, HIGH_CLIP), (Quality::Low, LOW_CLIP)] {
            let pictures: Vec<_> = looped(quality).take(60).map(|p| p.data).collect();
            assert_eq!(pictures.concat(), clip);
        }
    }

    #[test]
    fn finds_a_keyframe_every_half_second() {
        for quality in [Quality::High, Quality::Low] {
            let keyframes: Vec<_> = looped(quality)
                .take(60)
                .enumerate()
                .filter(|(_, picture)| picture.is_keyframe)
                .map(|(index, _)| index)
                .collect();
            assert_eq!(keyframes, [0, 15, 30, 45]);
        }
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
