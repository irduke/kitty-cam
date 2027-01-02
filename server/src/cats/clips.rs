//! A short clip of the start of each visit, in `clips/` in the data directory, named after the
//! visit's start. People may be in them.

mod mp4;

use std::{
    fs::File,
    io,
    path::{Path, PathBuf},
    pin::pin,
    sync::Arc,
    time::Duration,
};

use tokio::{
    sync::broadcast::{self, error::RecvError},
    task::spawn_blocking,
    time::{Instant, timeout_at},
};

use super::{
    files::{self, LEFT_FREE, Rules, free_space},
    history::LISTED_FOR,
};
use crate::{
    access::Clock,
    camera::{Camera, Frame},
    private_files::{PrivateFiles, unless_missing},
    problem_log::write_line,
    quality::Quality,
    viewers::Viewers,
};

/// Where they are, in the data directory.
pub const DIRECTORY: &str = "clips";

/// How long a clip is, from its first keyframe.
const LENGTH: Duration = Duration::from_secs(10);
/// How long to wait for all of it.
const GIVE_UP_AFTER: Duration = Duration::from_secs(20);
/// Less than this is not worth keeping.
const SHORTEST: Duration = Duration::from_secs(1);
/// How many bytes they may take together.
const MOST_BYTES: u64 = 1_000_000_000;

/// Where the clip of the visit that started at `start` is, if there is one.
fn path(data_dir: &Path, start: u64) -> PathBuf {
    data_dir.join(DIRECTORY).join(name(start))
}

fn name(start: u64) -> String {
    format!("{start}.mp4")
}

/// Whether the visit that started at `start` has a clip. Reads the disk.
pub(crate) fn exists(data_dir: &Path, start: u64) -> bool {
    path(data_dir, start).is_file()
}

/// The clip of the visit that started at `start` and how many bytes it has, if there is one. Reads
/// the disk. Once open, it can be read in full also after it has been deleted.
pub(crate) fn open(data_dir: &Path, start: u64) -> io::Result<Option<(File, u64)>> {
    let opened = File::open(path(data_dir, start))
        .and_then(|clip| clip.metadata().map(|metadata| (clip, metadata.len())));
    match opened {
        Ok(opened) => Ok(Some(opened)),
        Err(error) => unless_missing(Err(error)).map(|()| None),
    }
}

/// When the visit of the clip in a file started, in milliseconds, and whether the file is finished,
/// if its name is one that we give.
fn parse_name(file: &str) -> Option<(u64, bool)> {
    let (file, finished) = match file.strip_suffix(".new") {
        Some(file) => (file, false),
        None => (file, true),
    };
    let start = file.strip_suffix(".mp4")?;
    let is_number = start.bytes().all(|byte| byte.is_ascii_digit());
    let start: u64 = start.parse().ok().filter(|_| is_number)?;
    Some((start.saturating_mul(1000), finished))
}

/// Deletes old clips in `data_dir` now and every hour, also while none are kept any more.
pub async fn tidy_regularly(data_dir: PathBuf, clock: Clock) {
    let rules = Rules {
        parse_name,
        // As long as phones see the visit.
        longest: LISTED_FOR,
        most_bytes: MOST_BYTES,
        what: "clips",
    };
    files::tidy_regularly(data_dir.join(DIRECTORY), rules, clock).await;
}

/// Films the start of visits.
#[derive(Clone)]
pub struct Recorder {
    camera: Arc<dyn Camera>,
    viewers: Viewers,
    data_dir: PathBuf,
}

impl Recorder {
    /// Records from `camera`, which `viewers` serves, into `data_dir`.
    pub fn new(camera: Arc<dyn Camera>, viewers: Viewers, data_dir: &Path) -> Self {
        Self {
            camera,
            viewers,
            data_dir: data_dir.to_owned(),
        }
    }

    /// Keeps a clip of the visit that started at `start`, in seconds since 1970. A problem only goes
    /// to the log, as the video and the rest go on without clips.
    pub(super) async fn record(&self, start: u64) {
        let switch = self.viewers.switch();
        // Turning the camera off ends the clip with what has come, and waits until it has.
        let Some(in_use) = switch.try_use() else {
            return;
        };
        // Listens before it asks, so that the first keyframe is not missed.
        let mut frames = self.camera.watch(Quality::High);
        let recording = self.viewers.record();
        let (frames, end) = collect(&mut frames, switch.off()).await;
        let turned_off = !switch.is_on();
        drop((recording, in_use));

        let length = frames
            .first()
            .map(|first| end.saturating_sub(first.timestamp));
        if length.is_none_or(|length| length < SHORTEST) {
            // Then the camera is not to blame.
            if turned_off {
                return;
            }
            let problem = "no clip of the visit, as the camera gave less than a second of video";
            write_line(io::stderr(), problem);
            return;
        }
        let data_dir = self.data_dir.clone();
        let stored = spawn_blocking(move || {
            let clip = mp4::file(&frames, end, Quality::High)?;
            store(&data_dir, start, &clip, free_space)
        });
        if let Err(problem) = stored.await.map_err(io::Error::other).flatten() {
            let problem = format_args!("no clip of the visit could be kept: {problem}");
            write_line(io::stderr(), problem);
        }
    }
}

/// The pictures of a clip, from a keyframe on, and when the last one ends. Takes no more once
/// `ended` is.
async fn collect(
    frames: &mut broadcast::Receiver<Frame>,
    ended: impl Future<Output = ()>,
) -> (Vec<Frame>, Duration) {
    let mut ended = pin!(ended);
    let give_up = Instant::now() + GIVE_UP_AFTER;
    let mut clip: Vec<Frame> = vec![];
    // Whether pictures are missing, so that only a keyframe makes sense.
    let mut needs_keyframe = true;
    while let Some(Ok(received)) = tokio::select! {
        biased;
        () = &mut ended => None,
        received = timeout_at(give_up, frames.recv()) => Some(received),
    } {
        match received {
            Ok(frame) => {
                if needs_keyframe && !frame.is_keyframe {
                    continue;
                }
                needs_keyframe = false;
                let end = clip.first().map(|first| first.timestamp + LENGTH);
                if let Some(end) = end.filter(|end| frame.timestamp >= *end) {
                    return (clip, end);
                }
                clip.push(frame);
            }
            Err(RecvError::Lagged(_)) => needs_keyframe = true,
            // The camera has stopped.
            Err(RecvError::Closed) => break,
        }
    }
    // The last one stays as long as the one before it did, which after a gap must not make the clip
    // longer than any other.
    let end = match clip.as_slice() {
        [.., before, last] => last.timestamp + last.timestamp.saturating_sub(before.timestamp),
        [only] => only.timestamp,
        [] => Duration::ZERO,
    };
    let longest = clip.first().map(|first| first.timestamp + LENGTH);
    (clip, longest.map_or(end, |longest| end.min(longest)))
}

fn store(
    data_dir: &Path,
    start: u64,
    clip: &[u8],
    free_space: impl FnOnce(&Path) -> io::Result<u64>,
) -> io::Result<()> {
    let directory = data_dir.join(DIRECTORY);
    // Again each time, as the directory may have been deleted.
    let files = PrivateFiles::in_directory(&directory)?;
    if free_space(&directory)? < LEFT_FREE {
        return Err(io::Error::other("less than 500 MB are free on the disk"));
    }
    // Waits for the disk, as a clip cut short by a power cut would be offered for days. What a
    // failed write leaves, the tidying deletes.
    files.write(&name(start), clip)
}

#[cfg(test)]
mod tests {
    use std::{
        fs,
        time::{Duration, SystemTime, UNIX_EPOCH},
    };

    use bytes::Bytes;
    use mp4_atom::{Any, DecodeMaybe, StszSamples};
    use tempfile::TempDir;
    use tokio::{
        sync::{broadcast, watch},
        task::JoinHandle,
        time::{Instant, sleep},
    };

    use super::*;
    use crate::{access::Moment, camera::Frame, quality::Quality, switch::Switch};

    const SECOND: Duration = Duration::from_secs(1);
    const DAY: Duration = Duration::from_secs(24 * 60 * 60);
    /// The time between the pictures of the fake camera.
    const PICTURE: Duration = Duration::from_millis(100);
    const START: u64 = 1_800_000_000;

    /// A picture that says which one it is. Every tenth is a keyframe.
    fn picture(number: u8) -> Frame {
        let is_keyframe = number % 10 == 0;
        let parameters: &[u8] = &[0, 0, 0, 1, 0x67, 0x42, 0xc0, 0x1f, 0, 0, 0, 1, 0x68, 0xce];
        let data = if is_keyframe {
            [parameters, &[0, 0, 0, 1, 0x65, 0x88, number, 0x80]].concat()
        } else {
            vec![0, 0, 0, 1, 0x41, 0x9a, number, 0x80]
        };
        Frame {
            data: Bytes::from(data),
            timestamp: PICTURE * u32::from(number),
            is_keyframe,
        }
    }

    /// A camera that films what the test sends, and stops when the test drops it.
    struct Fake {
        high: broadcast::WeakSender<Frame>,
        low: broadcast::Sender<Frame>,
        watched: watch::Sender<bool>,
        switch: Switch,
    }

    impl Camera for Fake {
        fn watch(&self, quality: Quality) -> broadcast::Receiver<Frame> {
            match quality {
                Quality::High => self
                    .high
                    .upgrade()
                    .map_or_else(|| broadcast::channel(1).1, |frames| frames.subscribe()),
                Quality::Low => self.low.subscribe(),
            }
        }

        fn switch(&self) -> Switch {
            self.switch.clone()
        }

        fn set_watched(&self, quality: Quality, watched: bool) {
            if quality == Quality::High {
                self.watched.send_replace(watched);
            }
        }
    }

    struct Home {
        data: TempDir,
        camera: broadcast::Sender<Frame>,
        /// Whether the high video is wanted.
        wanted: watch::Receiver<bool>,
        recorder: Recorder,
    }

    impl Home {
        async fn new() -> Self {
            let data = TempDir::new().unwrap();
            let camera = broadcast::Sender::new(8);
            let watched = watch::Sender::new(true);
            let wanted = watched.subscribe();
            let fake = Arc::new(Fake {
                high: camera.downgrade(),
                low: broadcast::Sender::new(1),
                watched,
                switch: Switch::default(),
            });
            let (_, no_cats) = watch::channel(vec![]);
            let address = "127.0.0.1:0".parse().unwrap();
            let viewers = Viewers::bind(address, fake.clone(), no_cats);
            let viewers = viewers.await.unwrap();
            let recorder = Recorder::new(fake, viewers, data.path());
            sleep(SECOND).await;
            assert!(!*wanted.borrow(), "nobody watches yet");
            Self {
                data,
                camera,
                wanted,
                recorder,
            }
        }

        /// Starts recording, and gives the camera time to hear of it.
        async fn start(&self) -> JoinHandle<()> {
            let recorder = self.recorder.clone();
            let recording = tokio::spawn(async move { recorder.record(START).await });
            sleep(PICTURE).await;
            recording
        }

        /// Films these pictures, one after the other.
        async fn films(&self, numbers: impl IntoIterator<Item = u8>) {
            for number in numbers {
                // Fails once nobody records.
                let _ = self.camera.send(picture(number));
                sleep(PICTURE).await;
            }
        }

        fn file(&self) -> PathBuf {
            self.data.path().join(format!("clips/{START}.mp4"))
        }

        fn clip(&self) -> (Vec<u8>, u64) {
            parts(&fs::read(self.file()).expect("there is a clip"))
        }
    }

    /// The numbers of the pictures in a clip, and how long it is in milliseconds.
    fn parts(file: &[u8]) -> (Vec<u8>, u64) {
        let mut rest = file;
        let atoms: Vec<_> = std::iter::from_fn(|| Any::decode_maybe(&mut rest).unwrap()).collect();
        let [_, Any::Moov(moov), Any::Mdat(mdat)] = &atoms[..] else {
            panic!("not a clip");
        };
        let StszSamples::Different { sizes } = &moov.trak[0].mdia.minf.stbl.stsz.samples else {
            panic!("pictures of one size");
        };
        let mut data = &mdat.data[..];
        let numbers = sizes.iter().map(|&size| {
            let (sample, after) = data.split_at(size as usize);
            data = after;
            sample[sample.len() - 2]
        });
        let numbers = numbers.collect();
        (numbers, moov.mvhd.duration.unwrap())
    }

    #[tokio::test(start_paused = true)]
    async fn records_ten_seconds_from_the_first_keyframe_and_wants_the_video_only_meanwhile() {
        let home = Home::new().await;
        let recording = home.start().await;
        assert!(*home.wanted.borrow(), "wanted while it records");

        home.films(3..=109).await;
        assert!(!recording.is_finished(), "10 seconds are not over");
        home.films(110..=111).await;
        recording.await.unwrap();

        assert_eq!(home.clip(), ((10..110).collect(), 10_000));
        sleep(SECOND).await;
        assert!(!*home.wanted.borrow(), "no longer wanted");
        assert_eq!(super::super::files::mode(&home.file()), 0o600);
    }

    #[tokio::test(start_paused = true)]
    async fn keeps_what_came_of_a_camera_that_stops_if_that_is_a_second() {
        for (pictures, expected) in [(30, Some(3000)), (10, Some(1000)), (9, None), (0, None)] {
            let home = Home::new().await;
            let recording = home.start().await;
            home.films(0..pictures).await;
            let Home {
                data,
                camera,
                wanted,
                recorder,
            } = home;
            drop(camera);
            recording.await.unwrap();
            let home = Home {
                data,
                camera: broadcast::Sender::new(1),
                wanted,
                recorder,
            };
            let length = home.file().exists().then(|| home.clip().1);
            assert_eq!(length, expected, "{pictures} pictures");
        }
    }

    #[tokio::test(start_paused = true)]
    async fn a_camera_that_stops_after_a_gap_gives_no_longer_clip() {
        let home = Home::new().await;
        let recording = home.start().await;
        // At 0, 1 and 9 seconds.
        home.films([0, 10, 90]).await;
        let Home { data, camera, .. } = home;
        drop(camera);
        recording.await.unwrap();
        let file = fs::read(data.path().join(format!("clips/{START}.mp4"))).unwrap();
        assert_eq!(parts(&file).1, 10_000);
    }

    #[tokio::test(start_paused = true)]
    async fn gives_up_on_a_camera_that_gives_too_little_after_20_seconds() {
        for (pictures, expected) in [(40, Some(4000)), (5, None), (0, None)] {
            let home = Home::new().await;
            let started = Instant::now();
            let recording = home.start().await;
            home.films(0..pictures).await;
            recording.await.unwrap();
            assert_eq!(started.elapsed().as_secs(), 20, "{pictures} pictures");
            let length = home.file().exists().then(|| home.clip().1);
            assert_eq!(length, expected, "{pictures} pictures");
            sleep(SECOND).await;
            assert!(!*home.wanted.borrow());
        }
    }

    #[tokio::test(start_paused = true)]
    async fn goes_on_from_the_next_keyframe_after_falling_behind() {
        let home = Home::new().await;
        let recording = home.start().await;
        home.films(0..15).await;
        // More than the camera holds, while nothing else runs.
        for number in 15..25 {
            home.camera.send(picture(number)).unwrap();
        }
        home.films(25..=120).await;
        recording.await.unwrap();

        let (numbers, length) = home.clip();
        let expected: Vec<u8> = (0..15).chain(20..100).collect();
        assert_eq!(numbers, expected);
        assert_eq!(length, 10_000, "the pictures keep their times");
    }

    #[tokio::test(start_paused = true)]
    async fn turning_the_camera_off_ends_the_clip_with_what_came() {
        let home = Home::new().await;
        let switch = home.recorder.viewers.switch().clone();
        let started = Instant::now();
        let recording = home.start().await;
        home.films(0..30).await;

        switch.turn(false).await.1.unwrap();
        recording.await.unwrap();

        assert!(started.elapsed() < 5 * SECOND, "not waiting for the rest");
        assert_eq!(home.clip().1, 3000);
        assert!(!*home.wanted.borrow());
    }

    #[test]
    fn keeps_none_while_the_disk_is_nearly_full() {
        let data = TempDir::new().unwrap();
        let refused = store(data.path(), START, b"clip", |_| Ok(499_999_999));
        assert!(refused.unwrap_err().to_string().contains("500 MB"));
        assert_eq!(names(&data.path().join(DIRECTORY)), [""; 0]);
        store(data.path(), START, b"clip", |_| Ok(500_000_000)).unwrap();
        assert_eq!(
            names(&data.path().join(DIRECTORY)),
            [format!("{START}.mp4")]
        );
    }

    fn names(directory: &Path) -> Vec<String> {
        let mut names: Vec<_> = fs::read_dir(directory)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    /// The clock here follows Tokio's, so that a day passes at once.
    fn clock() -> Clock {
        let started = Instant::now();
        Arc::new(move || {
            let date: SystemTime = UNIX_EPOCH + Duration::from_secs(START) + started.elapsed();
            Moment {
                date,
                ..Moment::now()
            }
        })
    }

    #[tokio::test(start_paused = true)]
    async fn deletes_clips_after_a_week_and_leftovers_but_no_others() {
        let data = TempDir::new().unwrap();
        let directory = data.path().join(DIRECTORY);
        fs::create_dir(&directory).unwrap();
        let ago = |time: Duration| START - time.as_secs();
        let old = ago(7 * DAY + SECOND);
        let aging = ago(7 * DAY - 30 * 60 * SECOND);
        let young = ago(DAY);
        let stays = [
            format!("{young}.mp4"),
            // Being written.
            format!("{START}.mp4.new"),
            format!("{old}.mov"),
            format!("holiday-{old}.mp4"),
            format!("+{old}.mp4"),
            ".mp4".to_owned(),
        ];
        let goes = [
            format!("{old}.mp4"),
            format!("{young}.mp4.new"),
            // Later.
            format!("{aging}.mp4"),
        ];
        for name in stays.iter().chain(&goes) {
            fs::write(directory.join(name), "x").unwrap();
        }
        let tidying = tokio::spawn(tidy_regularly(data.path().to_owned(), clock()));

        sleep(SECOND).await;
        assert_eq!(names(&directory).len(), stays.len() + 1);
        sleep(60 * 60 * SECOND).await;
        let mut stays = stays.to_vec();
        // By now it has been in the making for too long.
        stays.retain(|name| !name.ends_with(".new"));
        stays.sort();
        assert_eq!(names(&directory), stays);
        tidying.abort();
    }

    #[tokio::test(start_paused = true)]
    async fn the_oldest_go_once_all_together_take_more_than_a_gigabyte() {
        let data = TempDir::new().unwrap();
        let directory = data.path().join(DIRECTORY);
        fs::create_dir(&directory).unwrap();
        let name = |number: u64| format!("{}.mp4", START - 100 + number);
        for number in 0..5 {
            let file = fs::File::create(directory.join(name(number))).unwrap();
            file.set_len(300_000_000).unwrap();
        }
        let tidying = tokio::spawn(tidy_regularly(data.path().to_owned(), clock()));
        sleep(SECOND).await;
        assert_eq!(names(&directory), [name(2), name(3), name(4)]);
        tidying.abort();
    }
}
