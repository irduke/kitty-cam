//! What GStreamer makes of a source, in both qualities. It behaves like a camera in other tests.

mod video;

use std::time::Duration;

use kittycam::{
    camera::{Camera, Frame},
    gstreamer_camera::{self, Rotation, Source},
    quality::Quality,
};
use tokio::join;
use video::{brightness, next, probe, size};

/// Colour bars, brightest at the top left. Camera links often have a & or a $ in them too.
const BARS: &str =
    "videotestsrc is-live=true name=cat&kitty$cat ! video/x-raw,width=1280,height=720";

/// The video from one keyframe up to, but without, the one after the next.
async fn two_groups(camera: &dyn Camera, quality: Quality) -> Vec<Frame> {
    camera.set_watched(quality, true);
    let mut frames = camera.watch(quality);
    let mut film: Vec<Frame> = vec![];
    let mut keyframes = 0;
    loop {
        let frame = next(&mut frames).await;
        keyframes += usize::from(frame.is_keyframe);
        match keyframes {
            0 => {}
            1 | 2 => film.push(frame),
            _ => return film,
        }
    }
}

async fn film(
    source: &str,
    rotation: Rotation,
    frame_rate: u32,
) -> [(&'static str, Vec<Frame>); 2] {
    let camera = gstreamer_camera::start(source.parse().unwrap(), rotation, frame_rate);
    let (high, low) = join!(
        two_groups(&camera, Quality::High),
        two_groups(&camera, Quality::Low)
    );
    [("1280x720", high), ("640x360", low)]
}

fn data(film: &[Frame]) -> Vec<u8> {
    film.iter().flat_map(|frame| frame.data.to_vec()).collect()
}

#[tokio::test]
async fn both_qualities_have_the_right_size_and_rate_and_a_keyframe_each_second() {
    let (normal, slow) = join!(
        film(BARS, Rotation::None, 30),
        film(BARS, Rotation::None, 15)
    );
    for (films, rate) in [(normal, 30), (slow, 15)] {
        for (expected, film) in films {
            assert_eq!(size(&film[0]), expected);
            assert_eq!(film.len(), 2 * rate, "a keyframe each second");
            let video_says = probe("stream=r_frame_rate", &data(&film));
            // In half pictures, as H.264 counts.
            assert_eq!(video_says, format!("{}/1", 2 * rate));
            // About two seconds, but a busy machine takes longer, or catches up at first.
            let lasted = film.last().unwrap().timestamp - film[0].timestamp;
            assert!(lasted > Duration::from_secs(1), "{lasted:?} at {rate}");
        }
    }
}

#[tokio::test]
async fn the_picture_can_be_turned_upside_down() {
    let (normal, turned) = join!(
        film(BARS, Rotation::None, 30),
        film(BARS, Rotation::Half, 30)
    );
    for (films, brightest) in [(normal, 0), (turned, 3)] {
        for (size, film) in films {
            let quarters = brightness(&data(&film), 2, 2);
            let most = quarters.iter().max().unwrap();
            assert_eq!(
                quarters.iter().position(|q| q == most),
                Some(brightest),
                "{size}: {quarters:?}"
            );
        }
    }
}

/// Such a camera is not as wide as the film, so there is black on both sides.
#[tokio::test]
async fn a_narrow_picture_is_not_stretched() {
    let narrow = "videotestsrc is-live=true pattern=white ! video/x-raw,width=640,height=480";
    for (size, film) in film(narrow, Rotation::None, 30).await {
        let film = data(&film);
        let pixel = probe("stream=sample_aspect_ratio", &film);
        assert!(["1:1", "N/A"].contains(&&*pixel), "{size}: {pixel}");
        let bright: Vec<_> = brightness(&film, 8, 1).iter().map(|b| *b > 200).collect();
        let expected = [false, true, true, true, true, true, true, false];
        assert_eq!(bright, expected, "{size}");
    }
}

#[test]
fn a_source_has_at_least_one_word() {
    for nothing in ["", "  ", "\n"] {
        assert!(nothing.parse::<Source>().is_err(), "{nothing:?}");
    }
}
