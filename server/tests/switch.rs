//! What turning the camera off does to the cameras themselves.

mod video;
mod watcher;

use std::{fs, path::Path, sync::Arc, time::Duration};

use kittycam::camera::Stills;
use kittycam::{
    camera::{Camera, LiveCamera},
    cats::{Cat, Sighting},
    command_camera,
    quality::Quality,
    switch::Switch,
    test_pattern,
    viewers::Viewers,
};
use tempfile::TempDir;
use tokio::{
    sync::{broadcast::error::TryRecvError, watch},
    time::{sleep, timeout},
};
use video::{film, next, skip, wait_for};
use watcher::{Watcher, joined, jpeg};

const HOUR: u64 = 60 * 60;

/// A command that notes each run, and films and takes pictures for cats, with a process of its own
/// besides.
struct Noted {
    notes: TempDir,
}

impl Noted {
    fn new() -> Self {
        Self {
            notes: TempDir::new().unwrap(),
        }
    }

    fn file(&self) -> std::path::PathBuf {
        self.notes.path().join("runs")
    }

    fn command(&self, then: &str) -> Vec<String> {
        let script = format!("sleep 60 & echo $$ $! >>{}; {then}", self.file().display());
        ["sh", "-c", &script].map(str::to_owned).to_vec()
    }

    fn filming(&self) -> Vec<String> {
        let film = film();
        let picture = self.notes.path().join("picture");
        fs::write(&picture, jpeg(416, 234, |_, _| [0; 3])).unwrap();
        let picture = picture.display();
        self.command(&format!(
            "while cat {picture} >&3; do sleep 0.1; done & exec {film}"
        ))
    }

    fn runs(&self) -> usize {
        fs::read_to_string(self.file()).map_or(0, |runs| runs.lines().count())
    }

    /// How many of all the processes that were noted still run.
    fn running(&self) -> usize {
        let runs = fs::read_to_string(self.file()).unwrap_or_default();
        let pids = runs.split_whitespace();
        pids.filter(|pid| is_running(pid)).count()
    }
}

fn is_running(pid: &str) -> bool {
    // One that has ended but is not yet waited for does nothing any more.
    fs::read_to_string(Path::new("/proc").join(pid).join("stat"))
        .is_ok_and(|stat| !stat.rsplit(')').next().unwrap().starts_with(" Z"))
}

fn all_day(command: Vec<String>, switch: &Switch) -> LiveCamera {
    let (found, _) = watch::channel(vec![]);
    let detector = Watcher(|_: &[u8]| Ok(Vec::<Sighting>::new()));
    joined(
        command_camera::start(command, Stills::AllDay, switch.clone()),
        detector,
        found,
        None,
    )
}

async fn turn(switch: &Switch, on: bool) {
    let turned = timeout(Duration::from_secs(5), switch.turn(on)).await;
    turned.expect("in time").1.expect("saved");
}

/// Long after any pause has ended.
async fn an_hour_passes() {
    for _ in 0..4 {
        sleep(Duration::from_millis(100)).await;
        skip(HOUR / 4).await;
    }
    sleep(Duration::from_millis(200)).await;
}

#[tokio::test]
async fn a_camera_that_is_on_all_day_ends_when_turned_off_and_nothing_starts_it() {
    let noted = Noted::new();
    let switch = Switch::default();
    let camera = Arc::new(all_day(noted.filming(), &switch));
    let (_, no_cats) = watch::channel(vec![]);
    let address = "127.0.0.1:0".parse().unwrap();
    let viewers = Viewers::bind(address, camera.clone(), no_cats);
    let viewers = viewers.await.unwrap();
    // Somebody has watched.
    camera.set_watched(Quality::High, true);
    next(&mut camera.watch(Quality::High)).await;

    turn(&switch, false).await;

    assert_eq!(noted.running(), 0);
    let mut frames = camera.watch(Quality::High);
    assert!(viewers.film(Duration::from_secs(600)).await.is_err());
    let _recording = viewers.record();
    camera.set_watched(Quality::High, true);
    camera.set_watched(Quality::Low, true);
    an_hour_passes().await;
    assert_eq!(noted.runs(), 1);
    assert_eq!(frames.try_recv(), Err(TryRecvError::Empty));

    turn(&switch, true).await;
    next(&mut frames).await;
    assert_eq!(noted.runs(), 2);
}

#[tokio::test]
async fn no_cat_is_left_on_show_once_the_camera_is_off() {
    let noted = Noted::new();
    let switch = Switch::default();
    let (found, mut cats) = watch::channel(vec![]);
    let detector = Watcher(|_: &[u8]| {
        let (x, y, width, height) = (0.25, 0.25, 0.5, 0.5);
        let cat = Cat {
            x,
            y,
            width,
            height,
        };
        Ok(vec![Sighting { cat, score: 0.9 }])
    });
    let command = noted.filming();
    let _camera = joined(
        command_camera::start(command, Stills::AllDay, switch.clone()),
        detector,
        found,
        None,
    );
    let seen = cats.wait_for(|cats| !cats.is_empty());
    timeout(Duration::from_secs(8), seen)
        .await
        .unwrap()
        .unwrap();

    turn(&switch, false).await;

    assert!(cats.borrow_and_update().is_empty());
    sleep(Duration::from_millis(500)).await;
    assert!(!cats.has_changed().unwrap(), "nothing looks any more");
}

#[tokio::test]
async fn a_camera_that_is_off_at_the_start_is_not_opened() {
    let noted = Noted::new();
    let switch = Switch::default();
    turn(&switch, false).await;

    let camera = all_day(noted.filming(), &switch);
    camera.set_watched(Quality::High, true);
    an_hour_passes().await;

    assert_eq!(noted.runs(), 0);
    turn(&switch, true).await;
    next(&mut camera.watch(Quality::High)).await;
}

#[tokio::test]
async fn a_camera_that_kept_failing_is_tried_at_once_when_turned_on() {
    let noted = Noted::new();
    let switch = Switch::default();
    let script = format!("echo run >>{}", noted.file().display());
    let command = ["sh", "-c", &script].map(str::to_owned).to_vec();
    let camera = all_day(command, &switch);
    camera.set_watched(Quality::High, false);
    // Long pauses by now.
    for runs in 1..=11 {
        wait_for(|| (noted.runs() >= runs).then_some(())).await;
        sleep(Duration::from_millis(100)).await;
        skip(5 * 60).await;
    }
    wait_for(|| (noted.runs() >= 12).then_some(())).await;

    turn(&switch, false).await;
    let before = noted.runs();
    an_hour_passes().await;
    assert_eq!(noted.runs(), before, "no retries while off");

    turn(&switch, true).await;
    wait_for(|| (noted.runs() > before).then_some(())).await;
    // And soon after, as for a camera that fails for the first time.
    wait_for(|| (noted.runs() > before + 2).then_some(())).await;
}

#[tokio::test]
async fn a_camera_that_rests_while_unwatched_waits_for_somebody_after_turning_on() {
    let noted = Noted::new();
    let switch = Switch::default();
    let command = noted.command(&format!("exec {}", film()));
    let camera = command_camera::start(command, Stills::Never, switch.clone()).0;
    next(&mut camera.watch(Quality::High)).await;

    turn(&switch, false).await;
    assert_eq!(noted.running(), 0, "without filming on for a while");
    // As the viewers do once everybody has been hung up on.
    camera.set_watched(Quality::High, false);
    turn(&switch, true).await;
    an_hour_passes().await;
    assert_eq!(noted.runs(), 1, "nobody wants it");

    camera.set_watched(Quality::High, true);
    wait_for(|| (noted.runs() == 2).then_some(())).await;
}

#[tokio::test]
async fn the_test_pattern_and_its_cat_are_not_there_while_off() {
    let switch = Switch::default();
    let camera = test_pattern::start(switch.clone());
    let mut cats = test_pattern::cats(switch.clone());
    let mut frames = camera.watch(Quality::High);
    next(&mut frames).await;
    cats.wait_for(|cats| !cats.is_empty()).await.unwrap();

    turn(&switch, false).await;

    let mut frames = camera.watch(Quality::High);
    assert!(cats.borrow_and_update().is_empty());
    sleep(Duration::from_millis(500)).await;
    assert_eq!(frames.try_recv(), Err(TryRecvError::Empty));
    assert!(!cats.has_changed().unwrap());

    turn(&switch, true).await;
    next(&mut frames).await;
    cats.wait_for(|cats| !cats.is_empty()).await.unwrap();
}
