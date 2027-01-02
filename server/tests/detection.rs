//! How a command's pictures reach the detector, and that the video never suffers from it.

mod video;
mod watcher;

use std::{
    error::Error,
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
        mpsc,
    },
    thread,
    time::Duration,
};

use kittycam::{
    camera::{Camera, LiveCamera},
    cats::{Cat, Sighting},
    command_camera,
    quality::Quality,
    switch::Switch,
};
use tempfile::TempDir;
use tokio::{
    sync::watch::{self, Receiver},
    time::{sleep, timeout},
};
use video::{film, next, next_within, rest, skip, wait_for};
use watcher::{PICTURE_SIZE, Watcher};

const PICTURE_BYTES: usize = PICTURE_SIZE.bytes();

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
    format!("head -c {PICTURE_BYTES} /dev/zero | tr '\\0' {character} >&3")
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
    let camera = command_camera::start_with_cats(
        film_and_take_pictures(),
        detector,
        send,
        false,
        None,
        Switch::default(),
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
    let camera = command_camera::start_with_cats(
        film_and_take_pictures(),
        detector,
        send,
        false,
        None,
        Switch::default(),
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
    let camera = command_camera::start_with_cats(
        sh(&script),
        detector,
        send,
        false,
        None,
        Switch::default(),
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
    let _camera = command_camera::start_with_cats(
        sh(&script),
        detector,
        found,
        false,
        None,
        Switch::default(),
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
         ({picture}; head -c 1000 /dev/zero >&3) &
         exec {film}",
        picture = picture("$run"),
        runs = runs.display(),
    );
    let (send, mut looks) = tokio::sync::mpsc::unbounded_channel();
    let detector = Watcher(move |picture: &[u8]| {
        let _ = send.send(picture.to_vec());
        a_cat()
    });
    let found = watch::Sender::new(vec![]);
    let _camera = command_camera::start_with_cats(
        sh(&script),
        detector,
        found,
        false,
        None,
        Switch::default(),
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
        let camera = command_camera::start_with_cats(
            sh(&script),
            detector,
            found,
            false,
            None,
            Switch::default(),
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
        command_camera::start(script(&plain), Switch::default()),
        command_camera::start_with_cats(
            script(&with_cats),
            detector,
            found,
            false,
            None,
            Switch::default(),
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
    let _camera = command_camera::start_with_cats(
        film_and_take_pictures(),
        detector,
        found,
        false,
        None,
        Switch::default(),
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
    let _camera = command_camera::start_with_cats(
        sh(&script),
        detector,
        send,
        false,
        None,
        Switch::default(),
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
    let camera = command_camera::start_with_cats(
        sh(&script),
        detector,
        send,
        false,
        None,
        Switch::default(),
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
    let camera =
        command_camera::start_with_cats(sh(script), detector, send, true, None, Switch::default());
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
    let camera =
        command_camera::start_with_cats(command, detector, found, true, None, Switch::default());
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
    let camera = command_camera::start_with_cats(
        sh(&script),
        detector,
        found,
        true,
        None,
        Switch::default(),
    );
    next(&mut camera.watch(Quality::High)).await;
    rest(&camera).await;
    sleep(Duration::from_millis(300)).await;
    camera.set_watched(Quality::High, true);
    next(&mut camera.watch(Quality::High)).await;
    assert_eq!(lines(&runs), 2, "it had stopped");
}
