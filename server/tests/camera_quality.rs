//! How every camera adapter films in two qualities at once, and only in those that are watched.

mod video;

use std::{
    convert::Infallible,
    time::{Duration, Instant},
};

use kittycam::camera::Stills;
use kittycam::{
    camera::{Camera, Frame},
    gstreamer_camera::{self, Rotation},
    quality::Quality,
    switch::Switch,
    test_pattern,
};
use tokio::{
    sync::broadcast::{Receiver, error::RecvError},
    time::{advance, pause, resume, sleep, timeout},
};
use video::{next, size};

/// Noise, because simple pictures take so few bytes that a pipe holds minutes of them.
fn gstreamer() -> impl Camera {
    let source = "videotestsrc is-live=true pattern=snow ! video/x-raw,width=1280,height=720";
    gstreamer_camera::start(
        source.parse().unwrap(),
        Rotation::None,
        30,
        Stills::Never,
        Switch::default(),
    )
    .0
}

#[tokio::test]
async fn test_pattern_films_in_both_qualities_at_once() {
    films_in_both_qualities_at_once(&test_pattern::start(Switch::default()), false).await;
}

#[tokio::test]
async fn gstreamer_films_in_both_qualities_at_once() {
    films_in_both_qualities_at_once(&gstreamer(), true).await;
}

#[tokio::test]
async fn test_pattern_comes_back_fresh_after_a_rest() {
    comes_back_fresh_after_a_rest(&test_pattern::start(Switch::default()), false).await;
}

#[tokio::test]
async fn gstreamer_comes_back_fresh_after_a_rest() {
    comes_back_fresh_after_a_rest(&gstreamer(), true).await;
}

async fn films_in_both_qualities_at_once(camera: &dyn Camera, rests: bool) {
    let (mut high, mut low) = (camera.watch(Quality::High), camera.watch(Quality::Low));
    camera.set_watched(Quality::High, true);
    let first = next(&mut high).await;
    assert!(first.is_keyframe);
    assert_eq!(size(&first), "1280x720");

    // A clock that began only now would be this far behind.
    sleep(Duration::from_secs(1)).await;
    camera.set_watched(Quality::Low, true);
    let first = first_to_show(&mut low, rests).await;
    assert_eq!(size(&first), "640x360");

    // More than once, because one of them may come late on a busy machine.
    let mut apart = vec![];
    for _ in 0..10 {
        let (mut high, mut low) = (camera.watch(Quality::High), camera.watch(Quality::Low));
        let (high, low) = tokio::join!(next(&mut high), next(&mut low));
        apart.push(high.timestamp.abs_diff(low.timestamp));
    }
    let least = apart.iter().min().unwrap();
    assert!(*least < Duration::from_millis(300), "two clocks: {apart:?}");
}

/// The first keyframe. A camera that does not really rest may come back in the middle of a group
/// of pictures.
async fn first_to_show(frames: &mut Receiver<Frame>, rests: bool) -> Frame {
    let mut first = next(frames).await;
    assert!(first.is_keyframe || !rests, "it begins where a viewer can");
    while !first.is_keyframe {
        first = next(frames).await;
    }
    first
}

/// While somebody else goes on watching the high quality, and notices nothing.
async fn comes_back_fresh_after_a_rest(camera: &dyn Camera, rests: bool) {
    camera.set_watched(Quality::High, true);
    let watching = watch_without_a_gap(camera);
    let resting = async {
        let mut firsts = vec![];
        for _ in 0..2 {
            // In steps too short for the high quality to be taken for silent.
            for _ in 0..10 {
                camera.set_watched(Quality::Low, false);
                // It hears so before the clock moves.
                sleep(Duration::from_millis(50)).await;
                pause();
                advance(Duration::from_secs(4)).await;
                resume();
                next(&mut camera.watch(Quality::High)).await;
                sleep(Duration::from_millis(250)).await;
            }

            camera.set_watched(Quality::Low, true);
            let mut frames = camera.watch(Quality::Low);
            let first = first_to_show(&mut frames, rests).await;

            let mut last = first.clone();
            for _ in 0..45 {
                let frame = next(&mut frames).await;
                assert!(last.timestamp < frame.timestamp, "time never goes back");
                last = frame;
            }
            let shown = last.timestamp - first.timestamp;
            // They last one and a half, but old ones come all at once.
            assert!(shown > Duration::from_secs(1), "45 in {shown:?}");
            firsts.push(first);
        }
        firsts
    };
    let firsts = tokio::select! {
        never = watching => match never {},
        firsts = resting => firsts,
    };
    // Only now, because looking takes time in which nobody reads.
    for first in &firsts {
        assert_eq!(size(first), "640x360");
    }
}

/// Never ends. Besides a gap, it notices a keyframe that comes too early, because the camera
/// started again.
async fn watch_without_a_gap(camera: &dyn Camera) -> Infallible {
    let mut frames = camera.watch(Quality::High);
    next(&mut frames).await;
    let mut since_keyframe: Option<usize> = None;
    let mut between_keyframes = vec![];
    loop {
        let waiting = Instant::now();
        // Long, because the clock moves faster than time does here.
        let received = timeout(Duration::from_secs(60), frames.recv()).await;
        let gap = waiting.elapsed();
        // Shorter ones are the fault of a busy machine.
        assert!(gap < Duration::from_secs(3), "a gap of {gap:?}");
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
