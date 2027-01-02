//! What GStreamer makes of a source, in both qualities. It behaves like a camera in other tests.

mod video;
mod watcher;

use std::{
    error::Error,
    time::{Duration, Instant},
};

use kittycam::{
    camera::{Camera, Frame, Stills},
    cats::{Cat, Detector, PictureSize, Sighting, Thresholds},
    gstreamer_camera::{self, Rotation, Source},
    quality::Quality,
    switch::Switch,
};
use tokio::{
    join,
    sync::{mpsc, watch},
    time::{sleep, timeout},
};
use video::{brightness, brightness_of_each, next, probe, rest, size, skip};
use watcher::{Watcher, joined};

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
    let camera = gstreamer_camera::start(
        source.parse().unwrap(),
        rotation,
        frame_rate,
        Stills::Never,
        Switch::default(),
    )
    .0;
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
    let _camera = joined(
        gstreamer_camera::start(
            source,
            rotation,
            frame_rate,
            Stills::WhileFilming,
            Switch::default(),
        ),
        detector,
        found,
        None,
    );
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

/// Looks at square pictures, and passes them on.
struct Square(mpsc::UnboundedSender<Vec<u8>>);

impl Detector for Square {
    fn picture_size(&self) -> PictureSize {
        PictureSize {
            width: 64,
            height: 64,
        }
    }

    fn thresholds(&self) -> Thresholds {
        Watcher(|_: &[u8]| Ok(vec![])).thresholds()
    }

    fn sightings(&mut self, picture: &[u8]) -> Result<Vec<Sighting>, Box<dyn Error>> {
        let _ = self.0.send(picture.to_vec());
        Ok(vec![])
    }
}

/// With borders, the boxes would be in the wrong place.
#[tokio::test]
async fn a_detector_gets_the_whole_picture_in_the_size_that_it_asks_for() {
    let white = "videotestsrc is-live=true pattern=white ! video/x-raw,width=1280,height=720";
    let (send, mut pictures) = mpsc::unbounded_channel();
    let _camera = joined(
        gstreamer_camera::start(
            white.parse().unwrap(),
            Rotation::None,
            30,
            Stills::WhileFilming,
            Switch::default(),
        ),
        Square(send),
        watch::Sender::new(vec![]),
        None,
    );
    let picture = timeout(Duration::from_secs(30), pictures.recv()).await;
    let picture = picture.expect("a picture in time").unwrap();
    assert_eq!(picture.len(), 64 * 64 * 3);
    assert!(
        picture.iter().all(|&value| value > 200),
        "there are borders"
    );
}

/// Films `source`, and returns the first picture that the detector gets of it.
async fn first_picture(source: &str) -> Vec<u8> {
    small_pictures(source, Rotation::None, 30).await.remove(0).1
}

/// Boxes are shares of the video, so a camera of another shape has its borders there too.
#[tokio::test]
async fn a_detector_sees_a_camera_of_another_shape_with_the_borders_of_the_video() {
    let white = "videotestsrc is-live=true pattern=white ! video/x-raw,width";
    let (narrow, wide) = (
        format!("{white}=640,height=480"),
        format!("{white}=1920,height=720"),
    );
    let (narrow, wide) = join!(first_picture(&narrow), first_picture(&wide));
    let at = |picture: &[u8], x: usize, y: usize| picture[(y * 416 + x) * 3];
    // 4:3 fills three quarters of the width: from 52 to 364.
    for (x, white) in [
        (0, false),
        (48, false),
        (56, true),
        (360, true),
        (415, false),
    ] {
        let value = at(&narrow, x, 117);
        assert_eq!(value > 200, white, "narrow at {x}: {value}");
        assert!(white || value < 20, "black at {x}: {value}");
    }
    // 8:3 fills two thirds of the height: from 39 to 195.
    for (y, white) in [
        (0, false),
        (35, false),
        (43, true),
        (191, true),
        (233, false),
    ] {
        let value = at(&wide, 208, y);
        assert_eq!(value > 200, white, "wide at {y}: {value}");
        assert!(white || value < 20, "black at {y}: {value}");
    }
}

/// A camera's video has a narrower range than a JPEG file.
#[tokio::test]
async fn black_and_white_reach_the_detector_as_black_and_white() {
    let camera = "videotestsrc is-live=true pattern";
    let shape = "video/x-raw,format=NV12,width=1280,height=720";
    let (black, white) = (
        format!("{camera}=black ! {shape}"),
        format!("{camera}=white ! {shape}"),
    );
    let (black, white) = join!(first_picture(&black), first_picture(&white));
    assert!(black.iter().all(|&value| value < 5), "{}", black[0]);
    assert!(white.iter().all(|&value| value > 250), "{}", white[0]);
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
    let camera = joined(
        gstreamer_camera::start(
            still.parse().unwrap(),
            Rotation::Half,
            30,
            Stills::AllDay,
            Switch::default(),
        ),
        detector,
        watch::Sender::new(vec![]),
        None,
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

    // Video starts soon, although it waited.
    let mut frames = camera.watch(Quality::High);
    camera.set_watched(Quality::High, true);
    let asked = Instant::now();
    assert!(next(&mut frames).await.is_keyframe);
    assert!(
        asked.elapsed() < Duration::from_millis(1500),
        "{:?}",
        asked.elapsed()
    );
}

/// The source reads its picture from a file for every frame, so that what it shows can be changed.
/// The video waits until no pipe can take more, while the picture is white. Then it turns black,
/// and nothing white may be seen. At one frame a second every frame is a keyframe. These have just
/// enough detail to fill the pipe soon, and are still under 4 KB, which a pipe takes whole or not at
/// all: so one that GStreamer could not yet write is one that a viewer could show.
#[tokio::test]
async fn no_old_picture_is_shown_after_a_long_wait() {
    let dir = tempfile::TempDir::new().unwrap();
    let file = dir.path().join("picture");
    let show = |luma: u8| {
        let mut picture = vec![luma; 1280 * 720];
        for (index, pixel) in picture[..1280 * 48].iter_mut().enumerate() {
            let (row, column) = (index / 1280 / 16, index % 1280 / 16);
            // Blocks in no order that could be compressed well.
            if (row * 80 + column).wrapping_mul(2_654_435_761) >> 20 & 1 == 1 {
                *pixel = luma / 2;
            }
        }
        picture.resize(1280 * 720 * 3 / 2, 128);
        let new = dir.path().join("new");
        std::fs::write(&new, picture).unwrap();
        std::fs::rename(new, &file).unwrap();
    };
    show(235);
    let source = format!(
        "multifilesrc location={} blocksize=1382400 ! rawvideoparse width=1280 height=720 \
         format=i420 framerate=30/1 ! clocksync",
        file.display()
    );
    let camera = joined(
        gstreamer_camera::start(
            source.parse().unwrap(),
            Rotation::None,
            1,
            Stills::AllDay,
            Switch::default(),
        ),
        Watcher(|_: &[u8]| Ok(vec![])),
        watch::Sender::new(vec![]),
        None,
    );
    camera.set_watched(Quality::Low, true);
    for quality in [Quality::High, Quality::Low] {
        next(&mut camera.watch(quality)).await;
    }
    for quality in [Quality::High, Quality::Low] {
        camera.set_watched(quality, false);
    }
    sleep(Duration::from_millis(50)).await; // It hears so before the clock moves.
    // Past the time it films on, with both videos read between the steps.
    for _ in 0..8 {
        skip(5).await;
        sleep(Duration::from_millis(1200)).await;
    }
    // About 20 frames fill a pipe.
    sleep(Duration::from_secs(30)).await;
    show(16);
    sleep(Duration::from_secs(3)).await;

    let see = async |quality| {
        let mut frames = camera.watch(quality);
        camera.set_watched(quality, true);
        for _ in 0..3 {
            let frame = next(&mut frames).await;
            let brightest = brightness_of_each(&frame.data)[0];
            assert!(brightest < 60, "{quality:?}: {brightest}");
        }
    };
    join!(see(Quality::High), see(Quality::Low));
}

/// As cameras that send JPEG files over HTTP do. Without a rate, GStreamer limits nothing.
#[tokio::test]
async fn a_camera_that_does_not_say_its_rate_gives_no_more_stills_than_another() {
    let source = "videotestsrc is-live=true ! video/x-raw,width=1280,height=720,framerate=30/1 \
                  ! jpegenc ! multipartmux ! multipartdemux ! jpegdec";
    let (_camera, mut stills) = gstreamer_camera::start(
        source.parse().unwrap(),
        Rotation::None,
        30,
        Stills::WhileFilming,
        Switch::default(),
    );
    let first = timeout(Duration::from_secs(30), stills.changed()).await;
    first.expect("a still in time").unwrap();
    let mut count = 0;
    let _ = timeout(Duration::from_secs(3), async {
        while stills.changed().await.is_ok() {
            count += 1;
        }
    })
    .await;
    // Five a second. A busy machine may catch up a little.
    assert!((5..25).contains(&count), "{count} in 3 seconds");
}
