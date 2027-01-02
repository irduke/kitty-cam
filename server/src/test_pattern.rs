//! A camera that needs no hardware: it loops a short clip in each quality.

use std::{iter::from_fn, time::Duration};

use tokio::{
    sync::{broadcast, watch},
    time::{interval, sleep},
};

use crate::{
    camera::{Feeds, Frame, LiveCamera},
    cats::Cat,
    h264::{Picture, Pictures},
    quality::Quality,
    switch::Switch,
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

/// The cat that is always in the picture, for trying things out without one.
pub const CAT: Cat = Cat {
    x: 0.5,
    y: 0.25,
    width: 0.375,
    height: 0.5,
};

/// Starts the clip. Must be called within a Tokio runtime.
pub fn start(switch: Switch) -> LiveCamera {
    LiveCamera::start(switch.clone(), |frames, watched| {
        play(switch, frames, watched)
    })
}

/// Reports the pretend cat five times a second, and no cat while `switch` is off. Must be called
/// within a Tokio runtime.
pub fn cats(switch: Switch) -> watch::Receiver<Vec<Cat>> {
    let (detector, cats) = watch::channel(vec![]);
    tokio::spawn(async move {
        loop {
            let _in_use = switch.on().await;
            tokio::select! {
                () = switch.off() => {}
                () = report(&detector) => return,
            }
            detector.send_replace(vec![]);
        }
    });
    cats
}

/// Goes on until nobody listens any more.
async fn report(detector: &watch::Sender<Vec<Cat>>) {
    while detector.send(vec![CAT]).is_ok() {
        sleep(Duration::from_millis(200)).await;
    }
}

/// Loops both clips in real time while `switch` is on. They cost next to nothing, so it never
/// rests.
async fn play(
    switch: Switch,
    frames: Feeds<broadcast::Sender<Frame>>,
    _watched: Feeds<watch::Receiver<bool>>,
) {
    let pictures = looped(Quality::High).zip(looped(Quality::Low));
    // Goes on from where it was, so that timestamps always increase.
    let mut pictures = (0..).zip(pictures);
    loop {
        let _in_use = switch.on().await;
        tokio::select! {
            () = switch.off() => {}
            () = send(&mut pictures, &frames) => return,
        }
    }
}

async fn send(
    pictures: &mut impl Iterator<Item = (u32, (Picture, Picture))>,
    frames: &Feeds<broadcast::Sender<Frame>>,
) {
    let frame_time = Duration::from_secs(1) / FRAMES_PER_SECOND;
    let mut clock = interval(frame_time);
    loop {
        clock.tick().await;
        let Some((index, (high, low))) = pictures.next() else {
            return;
        };
        for (frames, picture) in [(&frames.high, high), (&frames.low, low)] {
            // Sending only fails when nobody is watching, which is fine.
            let _ = frames.send(Frame {
                data: picture.data,
                timestamp: frame_time * index,
                is_keyframe: picture.is_keyframe,
            });
        }
    }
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
    use crate::camera::Camera;
    use tokio::{
        sync::broadcast::error::RecvError,
        time::{Instant, timeout, timeout_at},
    };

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

    #[tokio::test(start_paused = true)]
    async fn reports_its_pretend_cat_five_times_a_second() {
        let mut cats = cats(Switch::default());
        let end = Instant::now() + Duration::from_secs(2);
        let mut reports = 0;
        while let Ok(report) = timeout_at(end, cats.changed()).await {
            report.expect("it goes on");
            assert_eq!(*cats.borrow_and_update(), [CAT]);
            reports += 1;
        }
        assert!((9..=11).contains(&reports), "{reports} in two seconds");
    }

    #[tokio::test]
    async fn stops_when_dropped() {
        let camera = start(Switch::default());
        let mut frames = camera.watch(Quality::High);
        frames.recv().await.expect("a running camera sends frames");

        drop(camera);

        let stopped = async { while frames.recv().await != Err(RecvError::Closed) {} };
        timeout(Duration::from_secs(1), stopped)
            .await
            .expect("no more frames after those already sent");
    }
}
