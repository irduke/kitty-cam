//! What GStreamer makes of a source, in both qualities. It behaves like a camera in other tests.

mod video;
mod watcher;

use std::time::{Duration, Instant};

use kittycam::{
    camera::{Camera, Frame},
    cats::{Cat, Sighting},
    gstreamer_camera::{self, Rotation, Source},
    quality::Quality,
};
use tokio::{
    join,
    sync::{mpsc, watch},
    time::timeout,
};
use video::{brightness, next, probe, rest, size};
use watcher::Watcher;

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

/// Films what the source gives, and returns the first small pictures from it and when they came.
async fn small_pictures(
    source: &str,
    rotation: Rotation,
    frame_rate: u32,
) -> Vec<(Instant, Vec<u8>)> {
    let (send, mut pictures) = mpsc::unbounded_channel();
    let detector = Watcher(move |picture: &[u8]| {
        let _ = send.send((Instant::now(), picture.to_vec()));
        // Seeing something, it never tries to turn the picture.
        Ok(vec![Sighting {
            cat: SOMEWHERE,
            score: 1.0,
        }])
    });
    let source = source.parse().unwrap();
    let found = watch::Sender::new(vec![]);
    let _camera = gstreamer_camera::start_with_cats(source, rotation, frame_rate, detector, found);
    let mut first = vec![];
    while first.len() < 6 {
        let picture = timeout(Duration::from_secs(30), pictures.recv()).await;
        first.push(picture.expect("a picture in time").unwrap());
    }
    first
}

const SOMEWHERE: Cat = Cat {
    x: 0.4,
    y: 0.4,
    width: 0.2,
    height: 0.2,
};

#[tokio::test]
async fn cats_are_looked_for_in_small_pictures_that_are_the_right_way_up() {
    for (_, picture) in small_pictures(BARS, Rotation::Half, 30).await {
        assert_eq!(picture.len(), 416 * 234 * 3);
        // Near the top left of the bars, which is now at the bottom right.
        let row = &picture[220 * 416 * 3..][..416 * 3];
        let bars = [0, 1, 2, 3, 4, 5, 6].map(|bar| {
            let middle = &row[(bar * 2 + 1) * 416 / 14 * 3..][..3];
            [0, 1, 2].map(|colour| middle[colour] > 100)
        });
        let [blue, green, red] = [
            [true, false, false],
            [false, true, false],
            [false, false, true],
        ];
        let [magenta, cyan, yellow] = [
            [true, false, true],
            [true, true, false],
            [false, true, true],
        ];
        let grey = [true; 3];
        assert_eq!(bars, [blue, red, magenta, green, cyan, yellow, grey]);
    }
}

#[tokio::test]
async fn cats_are_looked_for_about_five_times_a_second() {
    // A camera that films only twice a second gives all it has.
    let (pictures, _slow) = join!(
        small_pictures(BARS, Rotation::None, 30),
        small_pictures(BARS, Rotation::None, 2)
    );
    // Without the first, which may come late. A busy machine may catch up a little.
    let lasted = pictures[5].0 - pictures[1].0;
    assert!(lasted > Duration::from_millis(400), "{lasted:?}");
}

#[test]
fn a_source_has_at_least_one_word() {
    for nothing in ["", "  ", "\n"] {
        assert!(nothing.parse::<Source>().is_err(), "{nothing:?}");
    }
}

#[tokio::test]
async fn the_detector_gets_the_same_pictures_about_twice_a_second_while_nobody_watches() {
    // Nothing moves in it.
    let still = "videotestsrc is-live=true pattern=smpte75 ! video/x-raw,width=1280,height=720";
    let (send, mut pictures) = mpsc::unbounded_channel();
    let detector = Watcher(move |picture: &[u8]| {
        let _ = send.send((Instant::now(), picture.to_vec()));
        Ok(vec![Sighting {
            cat: SOMEWHERE,
            score: 1.0,
        }])
    });
    let camera = gstreamer_camera::start_looking_all_day(
        still.parse().unwrap(),
        Rotation::Half,
        30,
        detector,
        watch::Sender::new(vec![]),
    );
    let mut take = async || {
        let picture = timeout(Duration::from_secs(30), pictures.recv()).await;
        picture.expect("a picture in time").unwrap()
    };
    next(&mut camera.watch(Quality::High)).await;
    let filmed = take().await.1;

    rest(&camera).await;
    // Those that were taken while it was still watched.
    while timeout(Duration::from_millis(1), take()).await.is_ok() {}
    let mut looked = vec![];
    for _ in 0..4 {
        looked.push(take().await);
    }
    // About twice a second. A busy machine may catch up a little.
    let lasted = looked[3].0 - looked[1].0;
    assert!(lasted > Duration::from_millis(700), "{lasted:?}");
    for (_, picture) in looked {
        assert!(picture == filmed, "the same bytes");
    }
}
