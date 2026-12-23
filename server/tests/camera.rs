//! The behaviour every camera adapter must have.

use std::time::Duration;

use kittycam::{
    camera::{Camera, Frame},
    test_pattern::TestPattern,
};
use tokio::{
    sync::broadcast::Receiver,
    time::{Instant, timeout},
};

const SPS: u8 = 7;
const PPS: u8 = 8;
const KEYFRAME_SLICE: u8 = 5;

#[tokio::test]
async fn test_pattern_behaves_like_a_camera() {
    // Longer than one loop of the clip, so that the join is covered too.
    behaves_like_a_camera(&TestPattern::start(), Duration::from_secs(3)).await;
}

async fn behaves_like_a_camera(camera: &dyn Camera, watch_for: Duration) {
    let (mut one, mut two) = (camera.watch(), camera.watch());
    let started = Instant::now();
    let mut frames = vec![next(&mut one).await];
    assert_eq!(next(&mut two).await, frames[0], "viewers share frames");

    while started.elapsed() < watch_for {
        frames.push(next(&mut one).await);
    }

    for frame in &frames {
        let units = nal_unit_types(&frame.data);
        assert!(!units.is_empty(), "frames are Annex B");
        assert_eq!(units.contains(&KEYFRAME_SLICE), frame.is_keyframe);
        if frame.is_keyframe {
            assert!(units.contains(&SPS) && units.contains(&PPS), "{units:?}");
        }
    }

    assert!(
        frames
            .windows(2)
            .all(|pair| pair[0].timestamp < pair[1].timestamp),
        "timestamps always increase"
    );

    let filmed = frames.last().unwrap().timestamp - frames[0].timestamp;
    let drift = filmed.abs_diff(watch_for);
    assert!(drift < Duration::from_millis(300), "drifted by {drift:?}");

    let keyframes: Vec<_> = frames.iter().filter(|frame| frame.is_keyframe).collect();
    assert!(
        keyframes
            .windows(2)
            .all(|pair| pair[1].timestamp - pair[0].timestamp <= Duration::from_secs(1))
            && keyframes.len() as u64 >= watch_for.as_secs(),
        "a new viewer waits at most a second for a picture"
    );
}

async fn next(frames: &mut Receiver<Frame>) -> Frame {
    timeout(Duration::from_secs(2), frames.recv())
        .await
        .expect("a frame in time")
        .expect("the camera keeps running")
}

fn nal_unit_types(data: &[u8]) -> Vec<u8> {
    data.windows(4)
        .filter(|bytes| bytes.starts_with(&[0, 0, 1]))
        .map(|bytes| bytes[3] & 0x1f)
        .collect()
}
