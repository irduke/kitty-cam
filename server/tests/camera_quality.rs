//! How every camera adapter films in two qualities at once, and only in those that are watched.

mod video;

use std::time::{Duration, Instant};

use kittycam::{
    camera::Camera,
    gstreamer_camera::{self, Rotation},
    quality::Quality,
    test_pattern,
};
use tokio::{
    sync::broadcast::error::RecvError,
    time::{advance, pause, resume, sleep, timeout},
};
use video::{next, size};

/// Noise, because simple pictures take so few bytes that a pipe holds minutes of them.
fn gstreamer() -> impl Camera {
    let source = "videotestsrc is-live=true pattern=snow ! video/x-raw,width=1280,height=720";
    gstreamer_camera::start(source.parse().unwrap(), Rotation::None, 30)
}

#[tokio::test]
async fn test_pattern_films_in_both_qualities_at_once() {
    films_in_both_qualities_at_once(&test_pattern::start()).await;
}

#[tokio::test]
async fn gstreamer_films_in_both_qualities_at_once() {
    films_in_both_qualities_at_once(&gstreamer()).await;
}

#[tokio::test]
async fn test_pattern_comes_back_fresh_after_a_rest() {
    comes_back_fresh_after_a_rest(&test_pattern::start(), false).await;
}

#[tokio::test]
async fn gstreamer_comes_back_fresh_after_a_rest() {
    comes_back_fresh_after_a_rest(&gstreamer(), true).await;
}

async fn films_in_both_qualities_at_once(camera: &dyn Camera) {
    let (mut high, mut low) = (camera.watch(Quality::High), camera.watch(Quality::Low));
    camera.set_watched(Quality::High, true);
    let first = next(&mut high).await;
    assert!(first.is_keyframe);
    assert_eq!(size(&first), "1280x720");

    camera.set_watched(Quality::Low, true);
    let first = next(&mut low).await;
    assert!(first.is_keyframe);
    assert_eq!(size(&first), "640x360");

    // From now on, so that nothing older is waiting to be read.
    let (mut high, mut low) = (camera.watch(Quality::High), camera.watch(Quality::Low));
    let (high, low) = tokio::join!(next(&mut high), next(&mut low));
    let apart = high.timestamp.abs_diff(low.timestamp);
    assert!(apart < Duration::from_millis(300), "one clock for both");
}

/// While somebody else goes on watching the high quality, and notices nothing. A camera that does
/// not really rest may come back in the middle of a group of pictures.
async fn comes_back_fresh_after_a_rest(camera: &dyn Camera, rests: bool) {
    camera.set_watched(Quality::High, true);
    let watching = watch_without_a_gap(camera);
    let resting = async {
        for _ in 0..2 {
            // In steps too short for the high quality to be taken for silent.
            for _ in 0..10 {
                camera.set_watched(Quality::Low, false);
                // It hears so before the clock moves.
                sleep(Duration::from_millis(50)).await;
                pause();
                advance(Duration::from_secs(4)).await;
                resume();
                sleep(Duration::from_millis(250)).await;
            }

            camera.set_watched(Quality::Low, true);
            let mut frames = camera.watch(Quality::Low);
            let mut first = next(&mut frames).await;
            assert!(first.is_keyframe || !rests, "it begins where a viewer can");
            while !first.is_keyframe {
                first = next(&mut frames).await;
            }
            assert_eq!(size(&first), "640x360");

            let mut last = first.clone();
            for _ in 0..15 {
                let frame = next(&mut frames).await;
                assert!(last.timestamp < frame.timestamp, "time never goes back");
                last = frame;
            }
            let shown = last.timestamp - first.timestamp;
            let old_ones_come_all_at_once = Duration::from_millis(300);
            assert!(shown > old_ones_come_all_at_once, "15 in {shown:?}");
        }
    };
    tokio::select! {
        () = watching => {}
        () = resting => {}
    }
}

/// Never ends. Besides a gap, it notices a keyframe that comes too early, because the camera
/// started again.
async fn watch_without_a_gap(camera: &dyn Camera) {
    let mut frames = camera.watch(Quality::High);
    let mut since_keyframe: Option<usize> = None;
    let mut between_keyframes = vec![];
    loop {
        let waiting = Instant::now();
        // Long, because the clock moves faster than time does here.
        let received = timeout(Duration::from_secs(60), frames.recv()).await;
        let gap = waiting.elapsed();
        assert!(gap < Duration::from_secs(1), "a gap of {gap:?}");
        let frame = match received.expect("a frame in time") {
            // The clock moved on faster than the frames could be read.
            Err(RecvError::Lagged(_)) => {
                since_keyframe = None;
                continue;
            }
            frame => frame.expect("the camera keeps running"),
        };
        if frame.is_keyframe {
            between_keyframes.extend(since_keyframe.replace(0));
            let regular = between_keyframes.windows(2).all(|pair| pair[0] == pair[1]);
            assert!(regular, "it started again: {between_keyframes:?}");
        }
        since_keyframe = since_keyframe.map(|pictures| pictures + 1);
    }
}
