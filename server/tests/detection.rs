//! How a command's pictures reach the detector, and that the video never suffers from it.

mod video;
mod watcher;

use std::{
    error::Error,
    path::{Path, PathBuf},
    sync::{
        Arc, LazyLock,
        atomic::{AtomicBool, AtomicUsize, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};

use kittycam::camera::{Still, Stills};
use kittycam::{
    access::{Access, Clock, Moment},
    camera::{Camera, LiveCamera},
    cats::{
        self, Cat, Detector, PictureSize, Sighting, Thresholds, When, history::History,
        kept::Keeper, visits,
    },
    command_camera,
    notifications::Notifier,
    quality::Quality,
    switch::Switch,
};
use tempfile::TempDir;
use tokio::{
    sync::{
        mpsc::{UnboundedReceiver, unbounded_channel},
        watch::{self, Receiver},
    },
    time::{sleep, timeout},
};
use video::{film, next, next_within, rest, skip, wait_for};
use watcher::{PICTURE_SIZE, Watcher, joined, jpeg};

const PICTURE_BYTES: usize = PICTURE_SIZE.bytes();

/// A JPEG file for each character that a test uses, of nothing but grey of that value.
static GREYS: LazyLock<PathBuf> = LazyLock::new(|| {
    let directory = Path::new(env!("CARGO_TARGET_TMPDIR")).join("greys");
    std::fs::create_dir_all(&directory).unwrap();
    for character in *b"abcdef12" {
        let file = jpeg(416, 234, |_, _| [character; 3]);
        std::fs::write(directory.join((character as char).to_string()), file).unwrap();
    }
    directory
});

const CAT: Cat = Cat {
    x: 0.25,
    y: 0.25,
    width: 0.5,
    height: 0.5,
};

type Seen = Result<Vec<Sighting>, Box<dyn Error>>;

fn a_cat() -> Seen {
    Ok(vec![Sighting {
        cat: CAT,
        score: 0.9,
    }])
}

fn sh(script: &str) -> Vec<String> {
    ["sh", "-c", script].map(str::to_owned).to_vec()
}

/// Shell that writes a picture of nothing but this character.
fn picture(character: &str) -> String {
    format!("cat {}/{character} >&3", GREYS.display())
}

/// Films in the high quality, and takes about ten pictures a second.
fn film_and_take_pictures() -> Vec<String> {
    let (film, picture) = (film(), picture("a"));
    sh(&format!(
        "while {picture}; do sleep 0.1; done & exec {film}"
    ))
}

fn lines(file: &Path) -> usize {
    std::fs::read_to_string(file).map_or(0, |text| text.lines().count())
}

async fn shows(found: &mut Receiver<Vec<Cat>>, expected: &[Cat]) {
    let limit = Duration::from_secs(8);
    let shown = timeout(limit, found.wait_for(|cats| cats == expected)).await;
    assert!(matches!(shown, Ok(Ok(_))), "{expected:?} in time");
}

#[tokio::test]
async fn cats_are_looked_for_until_the_camera_rests() {
    let looks = Arc::new(AtomicUsize::new(0));
    let detector = {
        let looks = Arc::clone(&looks);
        Watcher(move |_: &[u8]| {
            looks.fetch_add(1, Ordering::Relaxed);
            a_cat()
        })
    };
    let (send, mut found) = watch::channel(vec![]);
    let camera = joined(
        command_camera::start(
            film_and_take_pictures(),
            Stills::WhileFilming,
            Switch::default(),
        ),
        detector,
        send,
        None,
    );
    shows(&mut found, &[CAT]).await;

    rest(&camera).await;
    shows(&mut found, &[]).await;
    let before = looks.load(Ordering::Relaxed);
    sleep(Duration::from_millis(500)).await;
    assert_eq!(looks.load(Ordering::Relaxed), before, "it rests too");

    camera.set_watched(Quality::High, true);
    shows(&mut found, &[CAT]).await;
}

#[tokio::test]
async fn a_cat_found_after_the_camera_went_to_rest_is_not_shown() {
    let (looking, mut started) = tokio::sync::mpsc::unbounded_channel();
    let (go_on, wait) = mpsc::channel::<()>();
    let detector = Watcher(move |_: &[u8]| {
        looking.send(()).unwrap();
        let _ = wait.recv();
        a_cat()
    });
    let (send, found) = watch::channel(vec![]);
    let camera = joined(
        command_camera::start(
            film_and_take_pictures(),
            Stills::WhileFilming,
            Switch::default(),
        ),
        detector,
        send,
        None,
    );
    let look = timeout(Duration::from_secs(8), started.recv()).await;
    look.expect("it looks").unwrap();
    rest(&camera).await;
    go_on.send(()).unwrap();
    sleep(Duration::from_millis(500)).await;
    assert_eq!(*found.borrow(), []);
}

#[tokio::test]
async fn a_detector_in_trouble_does_not_disturb_the_video() {
    tokio::join!(
        trouble_does_not_disturb_the_video(|| Err("on purpose".into()), true),
        trouble_does_not_disturb_the_video(|| panic!("on purpose"), true),
        trouble_does_not_disturb_the_video(
            || loop {
                thread::park();
            },
            false
        ),
    );
}

/// The detector sees a cat, and then there is trouble. GStreamer ends when it cannot write its
/// pictures, as the command does here.
async fn trouble_does_not_disturb_the_video(trouble: fn() -> Seen, returns: bool) {
    let dir = TempDir::new().unwrap();
    let (runs, pictures) = (dir.path().join("runs"), dir.path().join("pictures"));
    let script = format!(
        "echo run >>{runs}
         (while {picture}; do echo picture >>{pictures}; sleep 0.1; done; kill -KILL 0) &
         {film} &
         exec {film} >&0 </dev/null",
        picture = picture("a"),
        film = film(),
        runs = runs.display(),
        pictures = pictures.display(),
    );
    let mut looks = 0;
    let detector = Watcher(move |_: &[u8]| {
        looks += 1;
        if looks == 1 { a_cat() } else { trouble() }
    });
    let (send, mut found) = watch::channel(vec![]);
    let camera = joined(
        command_camera::start(sh(&script), Stills::WhileFilming, Switch::default()),
        detector,
        send,
        None,
    );
    camera.set_watched(Quality::Low, true);
    shows(&mut found, &[CAT]).await;
    if returns {
        shows(&mut found, &[]).await;
    }

    let before = lines(&pictures);
    let (mut high, mut low) = (camera.watch(Quality::High), camera.watch(Quality::Low));
    for _ in 0..45 {
        tokio::join!(next(&mut high), next(&mut low));
    }
    wait_for(|| (lines(&pictures) > before + 5).then_some(())).await;
    assert_eq!(lines(&runs), 1, "it never started again");
}

#[tokio::test]
async fn a_slow_detector_looks_at_the_newest_picture_next() {
    let dir = TempDir::new().unwrap();
    let taken = dir.path().join("taken");
    let script = format!(
        "(for name in a b c d e f; do {picture}; echo $name >>{taken}; done; sleep 60) &
         exec {film}",
        picture = picture("$name"),
        taken = taken.display(),
        film = film(),
    );
    let (send, mut looks) = tokio::sync::mpsc::unbounded_channel();
    let (go_on, wait) = mpsc::channel::<()>();
    let detector = Watcher(move |picture: &[u8]| {
        send.send(picture[0]).unwrap();
        let _ = wait.recv();
        a_cat()
    });
    let found = watch::Sender::new(vec![]);
    let _camera = joined(
        command_camera::start(sh(&script), Stills::WhileFilming, Switch::default()),
        detector,
        found,
        None,
    );
    wait_for(|| (lines(&taken) == 6).then_some(())).await;
    sleep(Duration::from_millis(500)).await; // The end of the last one may still be in the pipe.
    drop(go_on);
    let first = looks.recv().await.unwrap();
    let second = timeout(Duration::from_secs(8), looks.recv()).await;
    if first != b'f' {
        assert_eq!(second.expect("another look"), Some(b'f'));
    }
}

/// The command stops in the middle of a picture.
#[tokio::test]
async fn the_detector_gets_only_whole_pictures_also_after_a_restart() {
    let dir = TempDir::new().unwrap();
    let runs = dir.path().join("runs");
    let film = film().replace("-t 60", "-t 1");
    let script = format!(
        "echo run >>{runs}
         run=$(wc -l <{runs})
         ({picture}; head -c 100 {greys}/1 >&3) &
         exec {film}",
        picture = picture("$run"),
        greys = GREYS.display(),
        runs = runs.display(),
    );
    let (send, mut looks) = tokio::sync::mpsc::unbounded_channel();
    let detector = Watcher(move |picture: &[u8]| {
        let _ = send.send(picture.to_vec());
        a_cat()
    });
    let found = watch::Sender::new(vec![]);
    let _camera = joined(
        command_camera::start(sh(&script), Stills::WhileFilming, Switch::default()),
        detector,
        found,
        None,
    );
    for run in *b"12" {
        let picture = timeout(Duration::from_secs(8), looks.recv()).await;
        let picture = picture.expect("a picture in time").unwrap();
        assert!(picture == [run; PICTURE_BYTES], "run {}", run as char);
    }
}

#[tokio::test]
async fn a_command_without_pictures_films_on() {
    let dir = TempDir::new().unwrap();
    let start = |name: &str, pictures: &str| {
        let runs = dir.path().join(name);
        // It ends at once if there is nowhere to write pictures to.
        let script = format!(
            ": >&3 && echo run >>{} && exec {} {pictures}",
            runs.display(),
            film()
        );
        let detector = Watcher(|_: &[u8]| panic!("there are no pictures"));
        let found = watch::Sender::new(vec![]);
        let camera = joined(
            command_camera::start(sh(&script), Stills::WhileFilming, Switch::default()),
            detector,
            found,
            None,
        );
        (runs, camera)
    };
    let (silent, closed) = (start("silent", ""), start("closed", "3>&-"));
    for (_, camera) in [&silent, &closed] {
        next(&mut camera.watch(Quality::High)).await;
    }
    for _ in 0..9 {
        skip(5).await;
        for (runs, camera) in [&silent, &closed] {
            next(&mut camera.watch(Quality::High)).await;
            assert_eq!(lines(runs), 1, "{runs:?}");
        }
    }
}

#[tokio::test]
async fn a_command_has_a_place_for_pictures_only_when_cats_are_looked_for() {
    let dir = TempDir::new().unwrap();
    let [plain, with_cats] = ["plain", "with-cats"].map(|name| dir.path().join(name));
    let script = |notes: &Path| {
        let notes = notes.display();
        sh(&format!(
            "test -e /proc/$$/fd/3 && echo yes >{notes} || echo no >{notes}; exec sleep 60"
        ))
    };
    let detector = Watcher(|_: &[u8]| a_cat());
    let found = watch::Sender::new(vec![]);
    let _cameras = (
        command_camera::start(script(&plain), Stills::Never, Switch::default()).0,
        joined(
            command_camera::start(script(&with_cats), Stills::WhileFilming, Switch::default()),
            detector,
            found,
            None,
        ),
    );
    for (notes, expected) in [(plain, "no\n"), (with_cats, "yes\n")] {
        let answer = || {
            std::fs::read_to_string(&notes)
                .ok()
                .filter(|answer| !answer.is_empty())
        };
        assert_eq!(wait_for(answer).await, expected, "{notes:?}");
    }
}

#[tokio::test]
async fn the_detector_gives_way_to_everything_else() {
    let (send, mut priorities) = tokio::sync::mpsc::unbounded_channel();
    let detector = Watcher(move |_: &[u8]| {
        let _ = send.send(std::fs::read_to_string("/proc/thread-self/stat").unwrap());
        a_cat()
    });
    let found = watch::Sender::new(vec![]);
    let _camera = joined(
        command_camera::start(
            film_and_take_pictures(),
            Stills::WhileFilming,
            Switch::default(),
        ),
        detector,
        found,
        None,
    );
    let stat = timeout(Duration::from_secs(8), priorities.recv()).await;
    let stat = stat.expect("a look in time").unwrap();
    // After the name in brackets, which can be anything, it is the 17th.
    let nice = stat
        .rsplit(") ")
        .next()
        .unwrap()
        .split(' ')
        .nth(16)
        .unwrap();
    assert!(nice.parse::<i32>().unwrap() > 0, "{stat}");
}

fn seen_at(score: f32) -> Seen {
    Ok(vec![Sighting { cat: CAT, score }])
}

#[tokio::test]
async fn a_box_survives_a_missed_look_at_any_pace() {
    // Slower than one look a second, as a slow detector or a resting camera looks.
    let script = format!(
        "(while {picture}; do sleep 1.2; done) & exec {film}",
        picture = picture("a"),
        film = film(),
    );
    let (looked, mut looks) = tokio::sync::mpsc::unbounded_channel();
    let mut count = 0;
    let detector = Watcher(move |_: &[u8]| {
        count += 1;
        let _ = looked.send(());
        if count == 1 { a_cat() } else { Ok(vec![]) }
    });
    let (send, mut found) = watch::channel(vec![]);
    let _camera = joined(
        command_camera::start(sh(&script), Stills::WhileFilming, Switch::default()),
        detector,
        send,
        None,
    );
    shows(&mut found, &[CAT]).await;
    for _ in 0..2 {
        timeout(Duration::from_secs(8), looks.recv()).await.unwrap();
    }
    sleep(Duration::from_millis(200)).await; // The second look has had its say.
    assert_eq!(*found.borrow(), [CAT]);
    shows(&mut found, &[]).await;
}

#[tokio::test]
async fn a_box_from_an_earlier_run_does_not_come_back() {
    let film = film();
    let script = format!(
        "(while {picture}; do sleep 0.1; done) & exec {film}",
        picture = picture("a"),
    );
    let run = Arc::new(AtomicUsize::new(1));
    let (looked, mut looks) = tokio::sync::mpsc::unbounded_channel();
    let detector = {
        let run = Arc::clone(&run);
        // Likely at first, and later only enough to keep a box that is on show.
        Watcher(move |_: &[u8]| {
            let _ = looked.send(());
            seen_at(if run.load(Ordering::Relaxed) == 1 {
                0.9
            } else {
                0.2
            })
        })
    };
    let (send, mut found) = watch::channel(vec![]);
    let camera = joined(
        command_camera::start(sh(&script), Stills::WhileFilming, Switch::default()),
        detector,
        send,
        None,
    );
    shows(&mut found, &[CAT]).await;

    rest(&camera).await;
    shows(&mut found, &[]).await;
    run.store(2, Ordering::Relaxed);
    while looks.try_recv().is_ok() {}
    camera.set_watched(Quality::High, true);
    for _ in 0..3 {
        timeout(Duration::from_secs(8), looks.recv()).await.unwrap();
    }
    assert_eq!(*found.borrow(), []);
}

/// Looks all day with a detector that always sees the cat.
fn look_all_day(script: &str) -> (LiveCamera, Receiver<Vec<Cat>>) {
    let (send, found) = watch::channel(vec![]);
    let detector = Watcher(|_: &[u8]| a_cat());
    let camera = joined(
        command_camera::start(sh(script), Stills::AllDay, Switch::default()),
        detector,
        send,
        None,
    );
    (camera, found)
}

#[tokio::test]
async fn one_command_goes_on_through_looking_filming_and_looking_again() {
    let dir = TempDir::new().unwrap();
    let runs = dir.path().join("runs");
    let script = format!(
        "echo run >>{}; {}",
        runs.display(),
        film_and_take_pictures()[2]
    );
    let (camera, mut found) = look_all_day(&script);
    let mut last = next(&mut camera.watch(Quality::High)).await;

    for _ in 0..2 {
        rest(&camera).await;
        // Past the silence that would count against a camera that stopped.
        for _ in 0..3 {
            skip(5).await;
            sleep(Duration::from_millis(500)).await;
        }
        shows(&mut found, &[CAT]).await;

        let mut frames = camera.watch(Quality::High);
        camera.set_watched(Quality::High, true);
        let first = next_within(Duration::from_secs(8), &mut frames).await;
        assert!(first.timestamp > last.timestamp);
        assert_eq!(*found.borrow(), [CAT], "the box stays");
        last = first;
    }
    assert_eq!(lines(&runs), 1);
}

#[tokio::test]
async fn about_two_looks_a_second_are_taken_while_nobody_watches() {
    let looks = Arc::new(AtomicUsize::new(0));
    let detector = {
        let looks = Arc::clone(&looks);
        Watcher(move |_: &[u8]| {
            looks.fetch_add(1, Ordering::Relaxed);
            a_cat()
        })
    };
    let looks_in_three_seconds = async || {
        let before = looks.load(Ordering::Relaxed);
        sleep(Duration::from_secs(3)).await;
        looks.load(Ordering::Relaxed) - before
    };
    let command = film_and_take_pictures();
    let found = watch::Sender::new(vec![]);
    let camera = joined(
        command_camera::start(command, Stills::AllDay, Switch::default()),
        detector,
        found,
        None,
    );
    next(&mut camera.watch(Quality::High)).await;
    let watched = looks_in_three_seconds().await;
    assert!(watched > 15, "{watched} while somebody watches");

    rest(&camera).await;
    let resting = looks_in_three_seconds().await;
    assert!((4..=9).contains(&resting), "{resting} while nobody does");

    camera.set_watched(Quality::High, true);
    sleep(Duration::from_millis(100)).await;
    let again = looks_in_three_seconds().await;
    assert!(again > 15, "{again} when somebody is back");
}

/// Takes pictures until there is a file called stop, and then does `then`.
fn pictures_until_told(dir: &Path, then: &str) -> String {
    format!(
        "echo run >>{runs}
         (while [ ! -e {stop} ]; do {picture}; sleep 0.1; done; : >{stopped}; {then}) &
         exec {film} 3>&-",
        runs = dir.join("runs").display(),
        stop = dir.join("stop").display(),
        stopped = dir.join("stopped").display(),
        picture = picture("a"),
        film = film(),
    )
}

/// The pictures end or stop, while somebody watches or while nobody does.
#[tokio::test]
async fn a_command_without_pictures_is_started_again_once_nobody_watches() {
    for (then, while_watched) in [
        ("exit", true),
        ("exit", false),
        ("exec sleep 60", true),
        ("exec sleep 60", false),
    ] {
        let dir = TempDir::new().unwrap();
        let runs = dir.path().join("runs");
        let stop = async || {
            std::fs::write(dir.path().join("stop"), "").unwrap();
            wait_for(|| dir.path().join("stopped").exists().then_some(())).await;
        };
        let (camera, mut found) = look_all_day(&pictures_until_told(dir.path(), then));
        next(&mut camera.watch(Quality::High)).await;
        shows(&mut found, &[CAT]).await;
        if while_watched {
            stop().await;
            for _ in 0..4 {
                skip(5).await;
                next(&mut camera.watch(Quality::High)).await;
            }
            assert_eq!(lines(&runs), 1, "{then}: the video goes on");
            rest(&camera).await;
        } else {
            rest(&camera).await;
            assert_eq!(lines(&runs), 1, "{then}");
            stop().await;
            sleep(Duration::from_millis(300)).await;
            skip(11).await;
        }
        sleep(Duration::from_millis(300)).await;
        // Silence counts from when the camera began to rest.
        skip(11).await;
        // A command that ends at once may have been tried more than once by now.
        wait_for(|| (lines(&runs) >= 2).then_some(())).await;
    }
}

/// Lets a command that keeps failing do so for long enough that its pauses stop growing.
async fn fail_for_a_long_time() {
    for _ in 0..30 {
        sleep(Duration::from_millis(50)).await;
        skip(310).await;
    }
    sleep(Duration::from_millis(100)).await;
}

#[tokio::test]
async fn a_broken_camera_that_nobody_watches_is_tried_every_five_minutes() {
    // Whichever quality somebody comes for in the end.
    for (quality, output) in [(Quality::High, ""), (Quality::Low, ">&0 </dev/null")] {
        let dir = TempDir::new().unwrap();
        let (notes, working) = (dir.path().join("notes"), dir.path().join("working"));
        let script = format!(
            "test -e {} && exec {} {output}; echo run >>{}",
            working.display(),
            film(),
            notes.display()
        );
        let (camera, _found) = look_all_day(&script);
        camera.set_watched(Quality::High, false);
        fail_for_a_long_time().await;

        let before = lines(&notes);
        skip(200).await;
        sleep(Duration::from_millis(200)).await;
        assert_eq!(lines(&notes), before, "not yet");
        skip(110).await;
        wait_for(|| (lines(&notes) == before + 1).then_some(())).await;
        sleep(Duration::from_millis(100)).await;

        // With somebody watching, the next try comes at once, and then soon.
        camera.set_watched(quality, true);
        wait_for(|| (lines(&notes) == before + 2).then_some(())).await;
        sleep(Duration::from_millis(100)).await;
        std::fs::write(&working, "").unwrap();
        skip(11).await;
        next_within(Duration::from_secs(8), &mut camera.watch(quality)).await;
    }
}

#[tokio::test]
async fn a_silent_camera_that_nobody_watches_is_tried_ever_less_often() {
    let dir = TempDir::new().unwrap();
    let runs = dir.path().join("runs");
    let script = format!("echo run >>{}; exec sleep 60", runs.display());
    let (camera, _found) = look_all_day(&script);
    camera.set_watched(Quality::High, false);
    fail_for_a_long_time().await;
    skip(11).await; // The last one is given up.
    sleep(Duration::from_millis(100)).await;

    let before = lines(&runs);
    assert!(before > 5, "it has been tried");
    // In steps, so that a command which is given up has the time to run again.
    for _ in 0..12 {
        skip(5).await;
        sleep(Duration::from_millis(700)).await;
    }
    assert_eq!(lines(&runs), before);
}

#[tokio::test]
async fn a_camera_whose_detector_has_crashed_rests() {
    let dir = TempDir::new().unwrap();
    let runs = dir.path().join("runs");
    let script = format!(
        "echo run >>{}; {}",
        runs.display(),
        film_and_take_pictures()[2]
    );
    let detector = Watcher(|_: &[u8]| panic!("on purpose"));
    let found = watch::Sender::new(vec![]);
    let camera = joined(
        command_camera::start(sh(&script), Stills::AllDay, Switch::default()),
        detector,
        found,
        None,
    );
    next(&mut camera.watch(Quality::High)).await;
    rest(&camera).await;
    sleep(Duration::from_millis(300)).await;
    camera.set_watched(Quality::High, true);
    next(&mut camera.watch(Quality::High)).await;
    assert_eq!(lines(&runs), 2, "it had stopped");
}

/// Sees one cat, around all that is bright in a picture of its size.
struct Bright(PictureSize);

impl Detector for Bright {
    fn picture_size(&self) -> PictureSize {
        self.0
    }

    fn thresholds(&self) -> Thresholds {
        Watcher(|_: &[u8]| a_cat()).thresholds()
    }

    fn sightings(&mut self, picture: &[u8]) -> Result<Vec<Sighting>, Box<dyn Error>> {
        let PictureSize { width, height } = self.0;
        assert_eq!(picture.len(), self.0.bytes());
        let (pixels, _) = picture.as_chunks::<3>();
        let bright = pixels
            .iter()
            .enumerate()
            .filter(|(_, pixel)| pixel[0] > 127);
        let places = bright.map(|(index, _)| (index % width, index / width));
        let (xs, ys): (Vec<_>, Vec<_>) = places.unzip();
        let (Some(&left), Some(&right)) = (xs.iter().min(), xs.iter().max()) else {
            return Ok(vec![]);
        };
        // Row by row, so the first is at the top.
        let (top, bottom) = (ys[0], ys[ys.len() - 1]);
        let share = |place: usize, of: usize| place as f32 / of as f32;
        let cat = Cat {
            x: share(left, width),
            y: share(top, height),
            width: share(right + 1 - left, width),
            height: share(bottom + 1 - top, height),
        };
        Ok(vec![Sighting { cat, score: 0.9 }])
    }
}

/// Any camera goes with any detector: the box is where the thing is in the video.
#[tokio::test]
async fn cameras_and_detectors_of_any_size_and_shape_give_a_box_in_the_same_place() {
    // Where the thing is, in shares of the video, which is 16:9.
    let cat = Cat {
        x: 0.25,
        y: 0.25,
        width: 0.25,
        height: 0.5,
    };
    // A 16:9 camera fills the video, and a 4:3 one the middle three quarters of its width.
    for (width, height, left, filled) in [(1280, 720, 0.0, 1.0), (960, 720, 0.125, 0.75)] {
        let inside = |place: u16, of: u16, from: f32, length: f32| {
            let share = (f32::from(place) + 0.5) / f32::from(of);
            share >= from && share < from + length
        };
        let picture = jpeg(width, height, |x, y| {
            let thing = inside(x, width, (cat.x - left) / filled, cat.width / filled)
                && inside(y, height, cat.y, cat.height);
            [if thing { 255 } else { 0 }; 3]
        });
        for (detector_width, detector_height) in [(416, 234), (100, 160)] {
            let size = PictureSize {
                width: detector_width,
                height: detector_height,
            };
            let dir = TempDir::new().unwrap();
            let file = dir.path().join("picture");
            std::fs::write(&file, &picture).unwrap();
            let script = format!(
                "while cat {} >&3; do sleep 0.1; done & exec {}",
                file.display(),
                film()
            );
            let (send, mut found) = watch::channel(vec![]);
            let _camera = joined(
                command_camera::start(sh(&script), Stills::WhileFilming, Switch::default()),
                Bright(size),
                send,
                None,
            );
            let shown = timeout(Duration::from_secs(8), found.wait_for(|c| !c.is_empty())).await;
            let shown = shown.unwrap_or_else(|_| panic!("no box from {width} to {size:?}"));
            let shown = shown.unwrap()[0];
            let close = |a: f32, b: f32| (a - b).abs() < 0.02;
            assert!(
                close(shown.x, cat.x)
                    && close(shown.y, cat.y)
                    && close(shown.width, cat.width)
                    && close(shown.height, cat.height),
                "{shown:?} from {width}x{height} to {size:?}"
            );
        }
    }
}

/// It counts as seeing nothing.
#[tokio::test]
async fn a_picture_that_cannot_be_decoded_is_neither_looked_at_nor_kept() {
    let dir = TempDir::new().unwrap();
    let good = dir.path().join("good");
    std::fs::write(&good, jpeg(64, 36, |_, _| [9; 3])).unwrap();
    // The start and the end of a JPEG file, with nothing in between.
    let script = format!(
        "(printf '\\377\\330\\377\\331' >&3; sleep 0.5; cat {good} >&3; sleep 60) &
         exec {film}",
        good = good.display(),
        film = film()
    );
    let (send, mut looks) = tokio::sync::mpsc::unbounded_channel();
    let detector = Watcher(move |picture: &[u8]| {
        let _ = send.send(picture[0]);
        a_cat()
    });
    let keeper = Keeper::start(dir.path(), Arc::new(Moment::now));
    let _camera = joined(
        command_camera::start(sh(&script), Stills::WhileFilming, Switch::default()),
        detector,
        watch::channel(vec![]).0,
        Some(keeper),
    );
    let first = timeout(Duration::from_secs(8), looks.recv()).await;
    assert_eq!(first.expect("a look in time"), Some(9));
    let pictures = dir.path().join("pictures");
    let kept = || {
        let files = std::fs::read_dir(&pictures).ok()?;
        let files: Vec<_> = files.map(|file| file.unwrap().path()).collect();
        (!files.is_empty()).then_some(files)
    };
    wait_for(kept).await;
    sleep(Duration::from_millis(100)).await;
    for file in kept().unwrap() {
        assert!(std::fs::read(file).unwrap() == std::fs::read(&good).unwrap());
    }
}

/// Nobody looks any more then, so the cat is not seen again.
#[tokio::test]
async fn a_visit_still_ends_when_the_detector_has_crashed_during_it() {
    let data = TempDir::new().unwrap();
    let clock: Clock = Arc::new(Moment::now);
    let origin = "http://localhost:8080".parse().unwrap();
    let access = Access::open(data.path(), &origin, clock.clone()).unwrap();
    let notifier = Notifier::open(data.path(), access);
    let history = History::open(data.path(), clock);
    let crash = Arc::new(AtomicBool::new(false));
    let detector = {
        let crash = Arc::clone(&crash);
        Watcher(move |_: &[u8]| {
            assert!(!crash.load(Ordering::Relaxed), "on purpose");
            a_cat()
        })
    };
    let (send, mut found) = watch::channel(vec![]);
    tokio::spawn(visits::announce(
        send.subscribe(),
        notifier,
        history.clone(),
        None,
    ));
    let _camera = joined(
        command_camera::start(
            sh(&film_and_take_pictures()[2]),
            Stills::AllDay,
            Switch::default(),
        ),
        detector,
        send,
        None,
    );
    let is_ongoing = || history.recent().first().map(|visit| visit.is_ongoing);
    wait_for(|| (is_ongoing() == Some(true)).then_some(())).await;
    crash.store(true, Ordering::Relaxed);
    // Until nothing looks for cats any more.
    let crashed = async { while found.changed().await.is_ok() {} };
    timeout(Duration::from_secs(8), crashed).await.unwrap();
    sleep(Duration::from_millis(100)).await;
    assert_eq!(is_ongoing(), Some(true), "not at once");

    skip(11 * 60).await;
    wait_for(|| (is_ongoing() == Some(false)).then_some(())).await;
}

/// Bytes that are no JPEG file are skipped, and the pictures after them arrive.
#[tokio::test]
async fn bytes_between_pictures_are_skipped_without_a_new_run() {
    let dir = TempDir::new().unwrap();
    let runs = dir.path().join("runs");
    // The command ends, as GStreamer does, when it cannot write its pictures.
    let script = format!(
        "echo run >>{runs}
         ({a}; printf '\\\\0\\\\0' >&3; while {b}; do sleep 0.1; done; kill -KILL 0) &
         exec {film}",
        runs = runs.display(),
        a = picture("a"),
        b = picture("b"),
        film = film(),
    );
    let (send, mut looks) = tokio::sync::mpsc::unbounded_channel();
    let detector = Watcher(move |picture: &[u8]| {
        let _ = send.send(picture[0]);
        a_cat()
    });
    let _camera = joined(
        command_camera::start(sh(&script), Stills::WhileFilming, Switch::default()),
        detector,
        watch::channel(vec![]).0,
        None,
    );
    let mut later = 0;
    while later < 10 {
        let look = timeout(Duration::from_secs(8), looks.recv()).await;
        later += u32::from(look.expect("a look in time") == Some(b'b'));
    }
    assert_eq!(lines(&runs), 1);
}

#[tokio::test]
async fn pictures_that_are_no_jpeg_files_leave_the_video_alone() {
    let dir = TempDir::new().unwrap();
    let runs = dir.path().join("runs");
    let script = format!(
        "echo run >>{runs}
         (while head -c 1000 /dev/zero >&3; do sleep 0.1; done; kill -KILL 0) &
         exec {film}",
        runs = runs.display(),
        film = film(),
    );
    let camera = joined(
        command_camera::start(sh(&script), Stills::WhileFilming, Switch::default()),
        Watcher(|_: &[u8]| panic!("there are no pictures")),
        watch::channel(vec![]).0,
        None,
    );
    let mut video = camera.watch(Quality::High);
    for _ in 0..45 {
        next(&mut video).await;
    }
    assert_eq!(lines(&runs), 1);
}

/// A camera that gives one picture, and then only films.
fn one_picture() -> (LiveCamera, Receiver<Still>) {
    let script = format!("{} && exec {}", picture("a"), film());
    command_camera::start(sh(&script), Stills::WhileFilming, Switch::default())
}

#[tokio::test]
async fn boxes_go_when_watching_ends_and_come_back_with_it() {
    let (camera, stills) = one_picture();
    let (send, mut found) = watch::channel(vec![]);
    let when = When::WhileWatched(camera.watched());
    cats::watch(stills, Watcher(|_: &[u8]| a_cat()), when, send, None);
    shows(&mut found, &[CAT]).await;

    // Without a further picture.
    camera.set_watched(Quality::High, false);
    shows(&mut found, &[]).await;
    found.mark_unchanged();

    // And with the same one, which is the newest.
    camera.set_watched(Quality::Low, true);
    shows(&mut found, &[CAT]).await;
}

#[tokio::test]
async fn a_detector_of_boxes_is_asked_nothing_while_nobody_watches() {
    let looks = Arc::new(AtomicUsize::new(0));
    let detector = {
        let looks = Arc::clone(&looks);
        Watcher(move |_: &[u8]| {
            looks.fetch_add(1, Ordering::Relaxed);
            a_cat()
        })
    };
    let command = film_and_take_pictures();
    let (camera, stills) = command_camera::start(command, Stills::AllDay, Switch::default());
    camera.set_watched(Quality::High, false);
    let (send, mut found) = watch::channel(vec![]);
    let when = When::WhileWatched(camera.watched());
    cats::watch(stills, detector, when, send, None);
    sleep(Duration::from_millis(700)).await;
    assert_eq!(looks.load(Ordering::Relaxed), 0);
    assert!(!found.has_changed().unwrap(), "nothing to tell anybody");

    camera.set_watched(Quality::High, true);
    shows(&mut found, &[CAT]).await;
    camera.set_watched(Quality::High, false);
    shows(&mut found, &[]).await;
    found.mark_unchanged();
    let before = looks.load(Ordering::Relaxed);
    sleep(Duration::from_millis(700)).await;
    // One may have been under way.
    assert!(looks.load(Ordering::Relaxed) <= before + 1);
    assert!(!found.has_changed().unwrap(), "emptied only once");
}

#[tokio::test]
async fn a_box_found_after_watching_ended_is_not_shown() {
    let (camera, stills) = one_picture();
    let (looking, mut started) = tokio::sync::mpsc::unbounded_channel();
    let (go_on, wait) = mpsc::channel::<()>();
    let detector = Watcher(move |_: &[u8]| {
        looking.send(()).unwrap();
        let _ = wait.recv();
        a_cat()
    });
    let (send, found) = watch::channel(vec![]);
    let when = When::WhileWatched(camera.watched());
    cats::watch(stills, detector, when, send, None);
    let look = timeout(Duration::from_secs(8), started.recv()).await;
    look.expect("it looks").unwrap();
    camera.set_watched(Quality::High, false);
    go_on.send(()).unwrap();
    sleep(Duration::from_millis(500)).await;
    assert_eq!(*found.borrow(), []);
}

/// The time from the end of each of a few looks to the start of the next.
async fn pauses(looks: &mut UnboundedReceiver<(Instant, Instant)>) -> Vec<Duration> {
    while looks.try_recv().is_ok() {}
    let mut taken = vec![];
    // The first may have started before what is measured.
    for _ in 0..5 {
        let look = timeout(Duration::from_secs(8), looks.recv()).await;
        taken.push(look.expect("it goes on looking").unwrap());
    }
    let pauses = taken[1..].windows(2);
    pauses.map(|two| two[1].0 - two[0].1).collect()
}

#[tokio::test]
async fn a_detector_of_visits_rests_after_each_look_while_somebody_watches() {
    const LOOK: Duration = Duration::from_millis(500);
    let (looked, mut looks) = unbounded_channel();
    let detector = Watcher(move |_: &[u8]| {
        let began = Instant::now();
        thread::sleep(LOOK);
        let _ = looked.send((began, Instant::now()));
        a_cat()
    });
    let command = film_and_take_pictures();
    let (camera, stills) = command_camera::start(command, Stills::AllDay, Switch::default());
    let (send, _found) = watch::channel(vec![]);
    let when = When::RestingWhileWatched(camera.watched());
    cats::watch(stills, detector, when, send, None);

    let watched = pauses(&mut looks).await;
    assert!(watched.iter().all(|pause| *pause >= LOOK), "{watched:?}");

    camera.set_watched(Quality::High, false);
    // The rest that may be under way.
    sleep(2 * LOOK).await;
    let alone = pauses(&mut looks).await;
    assert!(alone.iter().all(|pause| *pause < LOOK), "{alone:?}");
}

/// As the service joins them: one detector for visits and one for boxes.
#[tokio::test]
async fn a_detector_in_trouble_disturbs_neither_the_other_nor_the_video() {
    let hangs = || -> Seen {
        loop {
            thread::park();
        }
    };
    tokio::join!(other_goes_on(|| panic!("on purpose")), other_goes_on(hangs),);
}

async fn other_goes_on(trouble: fn() -> Seen) {
    for trouble_draws_boxes in [false, true] {
        let command = film_and_take_pictures();
        let (camera, stills) = command_camera::start(command, Stills::AllDay, Switch::default());
        let looks = Arc::new(AtomicUsize::new(0));
        let good = {
            let looks = Arc::clone(&looks);
            Watcher(move |_: &[u8]| {
                looks.fetch_add(1, Ordering::Relaxed);
                a_cat()
            })
        };
        let bad = Watcher(move |_: &[u8]| trouble());
        let (send_good, mut found) = watch::channel(vec![]);
        let (send_bad, _found) = watch::channel(vec![]);
        let visits = When::RestingWhileWatched(camera.watched());
        let boxes = When::WhileWatched(camera.watched());
        if trouble_draws_boxes {
            cats::watch(stills.clone(), good, visits, send_good, None);
            cats::watch(stills, bad, boxes, send_bad, None);
        } else {
            cats::watch(stills.clone(), bad, visits, send_bad, None);
            cats::watch(stills, good, boxes, send_good, None);
        }
        shows(&mut found, &[CAT]).await;
        let before = looks.load(Ordering::Relaxed);
        let mut video = camera.watch(Quality::High);
        for _ in 0..45 {
            next(&mut video).await;
        }
        wait_for(|| (looks.load(Ordering::Relaxed) > before + 5).then_some(())).await;
    }
}
