//! The behaviour every camera adapter must have.

use std::time::Duration;

use kittycam::{
    camera::{Camera, Frame},
    command_camera::CommandCamera,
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

#[tokio::test]
async fn a_command_behaves_like_a_camera() {
    let camera = CommandCamera::start(ffmpeg("-t 60", "-x264-params keyint=15:repeat-headers=1"));
    behaves_like_a_camera(&camera, Duration::from_secs(3)).await;
}

#[tokio::test]
async fn pictures_made_of_several_slices_stay_whole() {
    let several = "-x264-params keyint=15:repeat-headers=1:slices=4:aud=0";
    let camera = CommandCamera::start(ffmpeg("-t 60", several));
    behaves_like_a_camera(&camera, Duration::from_secs(3)).await;
}

#[tokio::test]
async fn a_command_that_stops_is_started_again() {
    let short = CommandCamera::start(ffmpeg("-t 0.5", "-x264-params keyint=15:repeat-headers=1"));
    let mut frames = short.watch();
    let mut last = next(&mut frames).await;
    for _ in 0..40 {
        let frame = next(&mut frames).await;
        assert!(
            last.timestamp < frame.timestamp,
            "timestamps always increase"
        );
        last = frame;
    }
}

#[tokio::test]
async fn a_command_that_cannot_run_is_not_the_end() {
    let camera = CommandCamera::start(vec!["/no/such/camera".into()]);
    let silence = timeout(Duration::from_secs(2), camera.watch().recv()).await;
    assert!(
        silence.is_err(),
        "viewers wait for the camera to be plugged in"
    );
}

#[tokio::test]
async fn the_command_ends_with_the_camera() {
    let dir = tempfile::TempDir::new().unwrap();
    let pid_file = dir.path().join("pid");
    let script = format!("echo $$ > {}; exec sleep 60", pid_file.display());
    let camera = CommandCamera::start(vec!["sh".into(), "-c".into(), script]);
    let pid = wait_for(|| {
        std::fs::read_to_string(&pid_file)
            .ok()
            .filter(|pid| pid.ends_with('\n'))
    })
    .await;
    let process = std::path::PathBuf::from("/proc").join(pid.trim());
    assert!(process.exists());
    drop(camera);
    wait_for(|| (!process.exists()).then_some(())).await;
}

/// A command that films a moving picture in real time.
fn ffmpeg(length: &str, encoding: &str) -> Vec<String> {
    format!(
        "ffmpeg -loglevel error -re -f lavfi {length} -i testsrc2=size=320x180:rate=30 \
         -pix_fmt yuv420p -c:v libx264 -profile:v baseline -tune zerolatency {encoding} \
         -flush_packets 1 -f h264 -"
    )
    .split_whitespace()
    .map(str::to_owned)
    .collect()
}

async fn wait_for<T>(mut check: impl FnMut() -> Option<T>) -> T {
    timeout(Duration::from_secs(5), async {
        loop {
            if let Some(found) = check() {
                return found;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("it happens in time")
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
