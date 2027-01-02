//! The pictures that are kept of what was looked at.

mod video;
mod watcher;

use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::Command,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};

use kittycam::camera::Stills;
use kittycam::{
    access::Moment,
    camera::Camera,
    cats::{PictureSize, Sighting, kept::Keeper, trial},
    command_camera,
    gstreamer_camera::{self, Rotation},
    quality::Quality,
    switch::Switch,
};
use tempfile::TempDir;
use tokio::{
    sync::{mpsc, watch},
    time::sleep,
};
use video::{film, next, wait_for};
use watcher::{PICTURE_SIZE, Watcher, joined, jpeg};

const PICTURE_BYTES: usize = PICTURE_SIZE.bytes();

/// Blue, green and red.
const TOP: [u8; 3] = [200, 100, 30];
const BOTTOM: [u8; 3] = [20, 60, 220];

/// Films, and takes about ten pictures a second, with one colour above and another below.
fn film_and_take_pictures(directory: &Path) -> Vec<String> {
    let picture = directory.join("picture");
    let colours = |_, y| {
        let [blue, green, red] = if y < 117 { TOP } else { BOTTOM };
        [red, green, blue]
    };
    fs::write(&picture, jpeg(416, 234, colours)).unwrap();
    let script = format!(
        "while cat {picture} >&3; do sleep 0.1; done & exec {film}",
        picture = picture.display(),
        film = film()
    );
    ["sh", "-c", &script].map(str::to_owned).to_vec()
}

/// A detector that sees something faint in every picture, which is not enough for a box. So each
/// look is the other way round from the last.
fn faint(looks: Arc<AtomicUsize>) -> Watcher<impl FnMut(&[u8]) -> Seen + Send + 'static> {
    Watcher(move |_: &[u8]| {
        looks.fetch_add(1, Ordering::Relaxed);
        let cat = kittycam::test_pattern::CAT;
        Ok(vec![Sighting { cat, score: 0.1 }])
    })
}

type Seen = Result<Vec<Sighting>, Box<dyn std::error::Error>>;

/// The finished pictures, oldest first.
fn kept(data_dir: &Path) -> Vec<PathBuf> {
    let files = fs::read_dir(data_dir.join("pictures"))
        .into_iter()
        .flatten();
    let mut files: Vec<_> = files
        .map(|file| file.unwrap().path())
        .filter(|path| path.extension().is_some_and(|extension| extension == "jpg"))
        .collect();
    files.sort();
    files
}

/// The pixels of a JPEG file, as blue, green and red.
fn pixels(jpeg: &Path) -> Vec<u8> {
    let output = Command::new("ffmpeg")
        .args(["-loglevel", "error", "-i"])
        .arg(jpeg)
        .args(["-pix_fmt", "bgr24", "-f", "rawvideo", "-"])
        .output()
        .unwrap();
    output.stdout
}

fn mode(path: &Path) -> u32 {
    fs::metadata(path).unwrap().permissions().mode() & 0o777
}

#[tokio::test]
async fn keeps_private_pictures_as_the_camera_sees_them() {
    let home = TempDir::new().unwrap();
    let directory = home.path().join("pictures");
    // It may have been made by hand.
    fs::create_dir(&directory).unwrap();
    fs::set_permissions(&directory, fs::Permissions::from_mode(0o755)).unwrap();
    let keeper = Keeper::start(home.path(), Arc::new(Moment::now));
    let _camera = joined(
        command_camera::start(
            film_and_take_pictures(home.path()),
            Stills::WhileFilming,
            Switch::default(),
        ),
        faint(Arc::default()),
        watch::channel(vec![]).0,
        Some(keeper),
    );

    // Two of them at least were looked at upside down.
    let files = wait_for(|| Some(kept(home.path())).filter(|files| files.len() >= 4)).await;

    assert_eq!(mode(&directory), 0o700);
    let name = |file: &PathBuf| file.file_name().unwrap().to_str().unwrap().to_owned();
    assert!(name(&files[0]).ends_with("-random.jpg"), "{files:?}");
    assert!(name(&files[1]).ends_with("-cat.jpg"), "{files:?}");
    let PictureSize { width, height } = PICTURE_SIZE;
    for file in &files {
        assert_eq!(mode(file), 0o600);
        let pixels = pixels(file);
        assert_eq!(pixels.len(), PICTURE_BYTES);
        for (row, colour) in [(height / 4, TOP), (height * 3 / 4, BOTTOM)] {
            let pixel = &pixels[(row * width + width / 2) * 3..][..3];
            let close = pixel.iter().zip(colour).all(|(a, b)| a.abs_diff(b) <= 4);
            assert!(close, "{pixel:?} instead of {colour:?} in {file:?}");
        }
    }
}

#[tokio::test]
async fn the_pictures_after_a_cat_that_is_on_show_are_kept_too() {
    let home = TempDir::new().unwrap();
    let mut first = true;
    // A clear cat once, and then nothing.
    let detector = Watcher(move |_: &[u8]| {
        let cat = kittycam::test_pattern::CAT;
        let sighting = Sighting { cat, score: 0.9 };
        Ok(Vec::from_iter(
            std::mem::take(&mut first).then_some(sighting),
        ))
    });
    let keeper = Keeper::start(home.path(), Arc::new(Moment::now));
    let _camera = joined(
        command_camera::start(
            film_and_take_pictures(home.path()),
            Stills::WhileFilming,
            Switch::default(),
        ),
        detector,
        watch::channel(vec![]).0,
        Some(keeper),
    );

    wait_for(|| (kept(home.path()).len() >= 10).then_some(())).await;
}

#[tokio::test]
async fn the_pictures_after_something_faint_are_not_kept() {
    let home = TempDir::new().unwrap();
    let looks = Arc::new(AtomicUsize::new(0));
    let counted = Arc::clone(&looks);
    // Something faint once, and then nothing.
    let detector = Watcher(move |_: &[u8]| {
        let cat = kittycam::test_pattern::CAT;
        let sighting = Sighting { cat, score: 0.1 };
        let first = counted.fetch_add(1, Ordering::Relaxed) == 0;
        Ok(Vec::from_iter(first.then_some(sighting)))
    });
    let keeper = Keeper::start(home.path(), Arc::new(Moment::now));
    let _camera = joined(
        command_camera::start(
            film_and_take_pictures(home.path()),
            Stills::WhileFilming,
            Switch::default(),
        ),
        detector,
        watch::channel(vec![]).0,
        Some(keeper),
    );

    wait_for(|| (looks.load(Ordering::Relaxed) >= 20).then_some(())).await;
    sleep(Duration::from_millis(100)).await;
    // The faint one, and perhaps a random one.
    let files = kept(home.path());
    assert!((1..=2).contains(&files.len()), "{files:?}");
}

#[tokio::test]
async fn a_disk_that_fails_stops_nothing_and_pictures_are_kept_once_it_works() {
    let home = TempDir::new().unwrap();
    // A file where the directory belongs.
    let in_the_way = home.path().join("pictures");
    fs::write(&in_the_way, "in the way").unwrap();
    let looks = Arc::new(AtomicUsize::new(0));
    let keeper = Keeper::start(home.path(), Arc::new(Moment::now));
    let camera = joined(
        command_camera::start(
            film_and_take_pictures(home.path()),
            Stills::WhileFilming,
            Switch::default(),
        ),
        faint(Arc::clone(&looks)),
        watch::channel(vec![]).0,
        Some(keeper),
    );

    wait_for(|| (looks.load(Ordering::Relaxed) >= 20).then_some(())).await;
    sleep(Duration::from_millis(100)).await;
    next(&mut camera.watch(Quality::High)).await;

    fs::remove_file(in_the_way).unwrap();
    wait_for(|| (!kept(home.path()).is_empty()).then_some(())).await;
}

#[tokio::test]
async fn no_picture_is_kept_of_a_look_that_ends_after_the_camera_is_turned_off() {
    let home = TempDir::new().unwrap();
    let (looking, mut looks) = mpsc::unbounded_channel();
    let (finish, finished) = std::sync::mpsc::channel();
    // Takes as long over its first look as the test wants.
    let detector = Watcher(move |_: &[u8]| {
        let _ = looking.send(());
        let _ = finished.recv();
        Ok(vec![])
    });
    let keeper = Keeper::start(home.path(), Arc::new(Moment::now));
    let switch = Switch::default();
    let _camera = joined(
        command_camera::start(
            film_and_take_pictures(home.path()),
            Stills::WhileFilming,
            switch.clone(),
        ),
        detector,
        watch::channel(vec![]).0,
        Some(keeper),
    );
    looks.recv().await.unwrap();

    switch.turn(false).await.1.unwrap();
    finish.send(()).unwrap();

    sleep(Duration::from_millis(500)).await;
    assert_eq!(kept(home.path()), Vec::<PathBuf>::new());
}

/// Kept pictures are in the size of the camera's source, whatever size the detector takes.
#[tokio::test]
async fn a_kept_picture_has_the_size_of_the_source() {
    for (width, height) in [(1280, 720), (2304, 1296)] {
        let home = TempDir::new().unwrap();
        let source =
            format!("videotestsrc is-live=true ! video/x-raw,width={width},height={height}");
        let keeper = Keeper::start(home.path(), Arc::new(Moment::now));
        let _camera = joined(
            gstreamer_camera::start(
                source.parse().unwrap(),
                Rotation::None,
                30,
                Stills::WhileFilming,
                Switch::default(),
            ),
            faint(Arc::default()),
            watch::channel(vec![]).0,
            Some(keeper),
        );
        let files = wait_for(|| Some(kept(home.path())).filter(|files| !files.is_empty())).await;
        let size = image::image_dimensions(&files[0]).unwrap();
        assert_eq!(size, (width, height));
    }
}

#[tokio::test]
async fn a_kept_picture_is_byte_for_byte_what_came_from_the_camera() {
    let home = TempDir::new().unwrap();
    let file = home.path().join("picture");
    // Detail that another encoding would change.
    let detail = |x: u16, y: u16| [(x * 7 % 256) as u8, (y * 11 % 256) as u8, 99];
    let picture = jpeg(640, 480, detail);
    fs::write(&file, &picture).unwrap();
    let script = format!(
        "while cat {file} >&3; do sleep 0.1; done & exec {film}",
        file = file.display(),
        film = film()
    );
    let keeper = Keeper::start(home.path(), Arc::new(Moment::now));
    let _camera = joined(
        command_camera::start(
            ["sh", "-c", &script].map(str::to_owned).to_vec(),
            Stills::WhileFilming,
            Switch::default(),
        ),
        faint(Arc::default()),
        watch::channel(vec![]).0,
        Some(keeper),
    );
    let files = wait_for(|| Some(kept(home.path())).filter(|files| files.len() >= 2)).await;
    for file in files {
        assert!(fs::read(&file).unwrap() == picture, "{file:?}");
    }
}

/// Sees a cat clearly, so that it never turns the picture, and passes on what it was given.
fn recording(
    seen: mpsc::UnboundedSender<Vec<u8>>,
) -> Watcher<impl FnMut(&[u8]) -> Seen + Send + 'static> {
    Watcher(move |picture: &[u8]| {
        let _ = seen.send(picture.to_vec());
        let cat = kittycam::test_pattern::CAT;
        Ok(vec![Sighting { cat, score: 0.9 }])
    })
}

/// So that `kittycam try` says what the service would have.
#[tokio::test]
async fn a_kept_picture_gives_the_detector_the_same_bytes_as_the_camera_did() {
    let home = TempDir::new().unwrap();
    let source = "videotestsrc is-live=true ! video/x-raw,width=1024,height=768";
    let keeper = Keeper::start(home.path(), Arc::new(Moment::now));
    let (seen, mut live) = mpsc::unbounded_channel();
    let camera = joined(
        gstreamer_camera::start(
            source.parse().unwrap(),
            Rotation::Half,
            30,
            Stills::WhileFilming,
            Switch::default(),
        ),
        recording(seen),
        watch::channel(vec![]).0,
        Some(keeper),
    );
    wait_for(|| (kept(home.path()).len() >= 3).then_some(())).await;
    drop(camera);
    let live: Vec<_> = std::iter::from_fn(|| live.try_recv().ok()).collect();

    let (seen, mut tried) = mpsc::unbounded_channel();
    let directory = home.path().join("pictures");
    trial::run(recording(seen), &directory, &mut vec![]).unwrap();
    let tried: Vec<_> = std::iter::from_fn(|| tried.try_recv().ok()).collect();
    assert!(tried.len() >= 3);
    for picture in tried {
        assert!(live.contains(&picture), "not what the camera gave");
    }
}
