//! Keeps some of the pictures that were looked at, in `pictures/` in the data directory, to test
//! and improve the detector with. People may be in them.

use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::mpsc::{self, Receiver, SyncSender, TrySendError},
    thread,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use bytes::Bytes;
use jpeg_encoder::{ColorType, Encoder, SamplingFactor};
use rustix::{fs::statvfs, process::nice};
use tokio::{
    task::spawn_blocking,
    time::{Instant, MissedTickBehavior, interval},
};

use super::PictureSize;
use crate::{
    access::Clock,
    allowance::Allowance,
    private_files::{PrivateFiles, unless_missing},
    problem_log::ProblemLog,
};

/// Where they are, in the data directory.
pub const DIRECTORY: &str = "pictures";

/// How long after a cat was last on show pictures are still kept.
const AFTER_A_CAT: Duration = Duration::from_secs(10);
/// How many pictures of possible cats may be kept at once, and how often one more. Something that
/// is taken for a cat all day must not fill the disk.
const AT_ONCE: u32 = 300;
const ONE_MORE_AFTER: Duration = Duration::from_secs(10);
const RANDOM_EVERY: Duration = Duration::from_secs(5 * 60);
/// How many pictures may wait to be written. What does not fit is dropped.
const WAITING: usize = 8;
/// After this many in a row that fit, the writing has caught up, and dropping one is news again.
const CAUGHT_UP_AFTER: usize = 2 * WAITING;
/// Writing gives way to looking, and to the rest of the machine.
const NICENESS: i32 = 15;
const QUALITY: u8 = 95;
/// No picture is kept while the disk has less than this free, which pairings, visits and the rest
/// of the machine need more.
const LEFT_FREE: u64 = 500_000_000;
const TIDIED_EVERY: Duration = Duration::from_secs(60 * 60);
/// A file that has been in the making for longer was left behind.
const LONGEST_WRITE: Duration = Duration::from_secs(60);

/// How long kept pictures stay, and how much space they may take together.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    pub days: u32,
    pub megabytes: u64,
}

/// Why a picture is kept, which its name says.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    /// The detector saw something in it, or a cat was on show just before it.
    Cat,
    /// One now and then, whatever is in it, to find the cats that the detector misses.
    Random,
}

impl Kind {
    fn name(self) -> &'static str {
        match self {
            Self::Cat => "cat",
            Self::Random => "random",
        }
    }
}

/// Decides which of the pictures that are looked at are kept.
struct Choice {
    budget: Allowance,
    cats_until: Option<Instant>,
    next_random: Instant,
}

impl Default for Choice {
    fn default() -> Self {
        Self {
            budget: Allowance::new(AT_ONCE, ONE_MORE_AFTER),
            cats_until: None,
            next_random: Instant::now(),
        }
    }
}

impl Choice {
    /// Why to keep the picture just looked at, if at all. `sighting` says whether anything was seen
    /// in it, however faint, and `on_show` whether there is a box around a cat after it. Only the
    /// latter keeps the pictures that follow too, or something faintly like a cat now and then
    /// would use up the budget that real visits need.
    fn choose(&mut self, sighting: bool, on_show: bool) -> Option<Kind> {
        let now = Instant::now();
        if on_show {
            self.cats_until = Some(now + AFTER_A_CAT);
        }
        if now >= self.next_random {
            self.next_random = now + RANDOM_EVERY;
            return Some(Kind::Random);
        }
        let follows_a_cat = self.cats_until.is_some_and(|until| now <= until);
        let may_be_a_cat = sighting || follows_a_cat;
        (may_be_a_cat && self.budget.try_take().is_ok()).then_some(Kind::Cat)
    }

    /// The random picture just chosen was not taken after all.
    fn random_is_still_due(&mut self) {
        self.next_random = Instant::now();
    }
}

struct Picture {
    /// As the camera gave them, blue, green and red for each pixel.
    pixels: Bytes,
    size: PictureSize,
    taken: SystemTime,
    kind: Kind,
}

/// Chooses pictures and hands them to a thread of its own, which writes them.
pub struct Keeper {
    size: PictureSize,
    choice: Choice,
    clock: Clock,
    queue: SyncSender<Picture>,
    problems: ProblemLog,
    taken_since_a_drop: usize,
}

impl Keeper {
    /// Keeps them in `data_dir`. All are of this `size`. The thread ends when this is dropped.
    pub fn start(data_dir: &Path, size: PictureSize, clock: Clock) -> Self {
        let (queue, waiting) = mpsc::sync_channel(WAITING);
        let directory = data_dir.join(DIRECTORY);
        thread::spawn(move || {
            // On Linux this is for this thread only. Giving way is always allowed.
            let _ = nice(NICENESS);
            write(&directory, &waiting, free_space);
        });
        Self {
            size,
            choice: Choice::default(),
            clock,
            queue,
            problems: ProblemLog::default(),
            taken_since_a_drop: 0,
        }
    }

    /// Never waits, so that the looks go on whatever the disk does.
    pub(crate) fn looked_at(&mut self, picture: &Bytes, sighting: bool, on_show: bool) {
        let Some(kind) = self.choice.choose(sighting, on_show) else {
            return;
        };
        let taken = (self.clock)().date;
        let pixels = picture.clone();
        match self.queue.try_send(Picture {
            pixels,
            size: self.size,
            taken,
            kind,
        }) {
            Ok(()) => {
                self.taken_since_a_drop = self.taken_since_a_drop.saturating_add(1);
                if self.taken_since_a_drop >= CAUGHT_UP_AFTER {
                    self.problems.solved();
                }
            }
            Err(problem) => {
                self.taken_since_a_drop = 0;
                if kind == Kind::Random {
                    self.choice.random_is_still_due();
                }
                let why = match problem {
                    TrySendError::Full(_) => "writing them is too slow, so some are dropped",
                    TrySendError::Disconnected(_) => "the thread that writes them has stopped",
                };
                self.problems.log(format!("cannot keep pictures: {why}"));
            }
        }
    }
}

/// Bytes that may still be written to the disk that holds `directory`.
fn free_space(directory: &Path) -> io::Result<u64> {
    let disk = statvfs(directory)?;
    Ok(disk.f_bavail.saturating_mul(disk.f_frsize))
}

fn write(
    directory: &Path,
    waiting: &Receiver<Picture>,
    mut free_space: impl FnMut(&Path) -> io::Result<u64>,
) {
    let mut problems = ProblemLog::default();
    for picture in waiting {
        match store(directory, &picture, &mut free_space) {
            Ok(()) => problems.solved(),
            Err(problem) => problems.log(format!("cannot keep pictures: {problem}")),
        }
    }
}

fn store(
    directory: &Path,
    picture: &Picture,
    free_space: impl FnOnce(&Path) -> io::Result<u64>,
) -> io::Result<()> {
    let mut jpeg = vec![];
    let mut encoder = Encoder::new(&mut jpeg, QUALITY);
    // Colour for every pixel, not for every four.
    encoder.set_sampling_factor(SamplingFactor::F_1_1);
    let PictureSize { width, height } = picture.size;
    encoder
        .encode(&picture.pixels, width as u16, height as u16, ColorType::Bgr)
        .map_err(io::Error::other)?;
    let taken = milliseconds(picture.taken);
    let name = format!("{taken}-{}.jpg", picture.kind.name());
    // Again each time, as the directory may have been deleted.
    let files = PrivateFiles::in_directory(directory)?;
    if free_space(directory)? < LEFT_FREE {
        return Err(io::Error::other("less than 500 MB are free on the disk"));
    }
    files.add(&name, &jpeg)
}

/// Since 1970, or 0 for a clock that is set before then.
fn milliseconds(time: SystemTime) -> u64 {
    let since = time.duration_since(UNIX_EPOCH).unwrap_or_default();
    u64::try_from(since.as_millis()).unwrap_or(u64::MAX)
}

/// When the picture in a file was taken, and whether the file is finished, if its name is one that
/// we give.
pub(super) fn parse_name(name: &str) -> Option<(u64, bool)> {
    let (name, finished) = match name.strip_suffix(".new") {
        Some(name) => (name, false),
        None => (name, true),
    };
    let (taken, kind) = name.strip_suffix(".jpg")?.split_once('-')?;
    let is_kind = [Kind::Cat, Kind::Random].iter().any(|k| k.name() == kind);
    let is_number = taken.bytes().all(|byte| byte.is_ascii_digit());
    (is_kind && is_number).then_some((taken.parse().ok()?, finished))
}

/// Deletes pictures that are too old or, the oldest first, too many, and files left unfinished.
/// Other files stay.
fn tidy(directory: &Path, limits: Limits, now: SystemTime) -> io::Result<()> {
    let files = match fs::read_dir(directory) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        files => files?,
    };
    let now = milliseconds(now);
    let longest = u64::from(limits.days) * 24 * 60 * 60 * 1000;
    let mut outcome = Ok(());
    let mut delete = |path: PathBuf| {
        let deleted = unless_missing(fs::remove_file(path));
        // One that cannot be deleted does not keep the others.
        if outcome.is_ok() {
            outcome = deleted;
        }
    };
    let mut young = vec![];
    for file in files {
        let file = file?;
        let Some((taken, finished)) = file.file_name().to_str().and_then(parse_name) else {
            continue;
        };
        // It may be gone by now.
        let Ok(metadata) = file.metadata() else {
            continue;
        };
        if !metadata.is_file() {
            continue;
        }
        if !finished {
            if u128::from(now.abs_diff(taken)) > LONGEST_WRITE.as_millis() {
                delete(file.path());
            }
        // One from the future, by a clock that has been set back, has no age.
        } else if now.saturating_sub(taken) > longest {
            delete(file.path());
        } else {
            young.push((taken, file.path(), metadata.len()));
        }
    }
    young.sort();
    let most = limits.megabytes.saturating_mul(1_000_000);
    let mut space = 0_u64;
    for (_, path, length) in young.into_iter().rev() {
        space = space.saturating_add(length);
        if space > most {
            delete(path);
        }
    }
    outcome
}

/// Tidies the pictures in `data_dir` now and every hour, also while none are kept any more.
pub async fn tidy_regularly(data_dir: PathBuf, limits: Limits, clock: Clock) {
    let directory = data_dir.join(DIRECTORY);
    let mut problems = ProblemLog::default();
    let mut hourly = interval(TIDIED_EVERY);
    hourly.set_missed_tick_behavior(MissedTickBehavior::Delay);
    loop {
        hourly.tick().await;
        let (directory, now) = (directory.clone(), clock().date);
        let tidied = spawn_blocking(move || tidy(&directory, limits, now)).await;
        match tidied.map_err(io::Error::other).flatten() {
            Ok(()) => problems.solved(),
            Err(problem) => problems.log(format!("cannot delete old pictures: {problem}")),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{
        fs,
        os::unix::fs::symlink,
        sync::Arc,
        time::{Duration, UNIX_EPOCH},
    };

    use tempfile::TempDir;
    use tokio::time::{Instant, advance, sleep};

    use super::*;
    use crate::{access::Moment, cats::PICTURE_SIZE};

    const SECOND: Duration = Duration::from_secs(1);
    const DAY: Duration = Duration::from_secs(24 * 60 * 60);
    const LIMITS: Limits = Limits {
        days: 3,
        megabytes: 100,
    };

    /// What is kept of looks a second apart, and whether a cat was on show in each.
    async fn choose(choice: &mut Choice, sightings: &[bool]) -> Vec<Option<Kind>> {
        let mut chosen = vec![];
        for &sighting in sightings {
            chosen.push(choice.choose(sighting, sighting));
            advance(SECOND).await;
        }
        chosen
    }

    #[tokio::test(start_paused = true)]
    async fn keeps_every_picture_until_10_seconds_after_a_cat_was_last_on_show() {
        let mut choice = Choice::default();
        choose(&mut choice, &[false]).await;
        assert_eq!(choose(&mut choice, &[false; 5]).await, [None; 5]);

        let mut looks = [false; 24];
        looks[0] = true;
        looks[5] = true;
        let chosen = choose(&mut choice, &looks).await;

        let cat = Some(Kind::Cat);
        assert_eq!(chosen[..=15], [cat; 16], "10 seconds after the second");
        assert_eq!(chosen[16..], [None; 8]);
    }

    #[tokio::test(start_paused = true)]
    async fn a_faint_sighting_keeps_only_its_own_picture() {
        let mut choice = Choice::default();
        choose(&mut choice, &[false]).await;
        assert_eq!(choice.choose(true, false), Some(Kind::Cat));
        advance(SECOND).await;
        assert_eq!(choice.choose(false, false), None);
    }

    /// Something that is faintly like a cat now and then must leave the budget for real visits.
    #[tokio::test(start_paused = true)]
    async fn a_visit_is_kept_in_full_after_hours_of_faint_sightings() {
        /// As often as the detector looks while nobody watches.
        const LOOK: Duration = Duration::from_millis(400);
        let mut choice = Choice::default();
        // Two hours, with one every 30 seconds.
        for look in 0..18_000 {
            choice.choose(look % 75 == 0, false);
            advance(LOOK).await;
        }
        // A minute.
        for look in 0..150 {
            assert!(choice.choose(true, true).is_some(), "look {look}");
            advance(LOOK).await;
        }
    }

    #[tokio::test(start_paused = true)]
    async fn keeps_one_at_the_start_and_then_every_5_minutes_whatever_is_in_it() {
        let mut choice = Choice::default();
        let chosen = choose(&mut choice, &[false; 901]).await;
        let random: Vec<_> = (0..901).filter(|&look| chosen[look].is_some()).collect();
        assert_eq!(random, [0, 300, 600, 900]);
        assert_eq!(chosen[300], Some(Kind::Random));
    }

    #[tokio::test(start_paused = true)]
    async fn a_cat_that_stays_is_kept_within_a_budget_that_random_pictures_ignore() {
        let mut choice = Choice::default();
        assert_eq!(
            choice.choose(true, true),
            Some(Kind::Random),
            "both at once"
        );
        let at_once = (0..1000)
            .filter(|_| choice.choose(true, true) == Some(Kind::Cat))
            .count();
        assert_eq!(at_once, 300);

        advance(9 * SECOND).await;
        assert_eq!(choice.choose(true, true), None);
        advance(SECOND).await;
        assert_eq!(choice.choose(true, true), Some(Kind::Cat));
        assert_eq!(choice.choose(true, true), None);

        // At 5 minutes there is a random one, which leaves the one more for a possible cat.
        advance(289 * SECOND).await;
        while choice.choose(true, true) == Some(Kind::Cat) {}
        advance(SECOND).await;
        assert_eq!(choice.choose(true, true), Some(Kind::Random));
        assert_eq!(choice.choose(true, true), Some(Kind::Cat));
        assert_eq!(choice.choose(true, true), None);
    }

    #[tokio::test(start_paused = true)]
    async fn a_full_queue_drops_pictures_and_never_waits() {
        let (queue, waiting) = mpsc::sync_channel(2);
        let mut keeper = Keeper {
            size: PICTURE_SIZE,
            choice: Choice::default(),
            clock: Arc::new(Moment::now),
            queue,
            problems: ProblemLog::default(),
            taken_since_a_drop: 0,
        };
        let picture = Bytes::from(vec![0; PICTURE_SIZE.bytes()]);
        for _ in 0..10 {
            keeper.looked_at(&picture, true, true);
        }
        assert_eq!(waiting.try_iter().count(), 2);
    }

    fn keeper(queue: SyncSender<Picture>) -> Keeper {
        Keeper {
            size: PICTURE_SIZE,
            choice: Choice::default(),
            clock: Arc::new(Moment::now),
            queue,
            problems: ProblemLog::default(),
            taken_since_a_drop: 0,
        }
    }

    #[tokio::test(start_paused = true)]
    async fn a_random_picture_stays_due_until_the_queue_takes_it() {
        let (queue, waiting) = mpsc::sync_channel(1);
        let mut keeper = keeper(queue);
        let picture = Bytes::from(vec![0; PICTURE_SIZE.bytes()]);
        let filler = Picture {
            size: PICTURE_SIZE,
            pixels: picture.clone(),
            taken: UNIX_EPOCH,
            kind: Kind::Cat,
        };
        assert!(keeper.queue.try_send(filler).is_ok(), "there is room");
        keeper.looked_at(&picture, false, false);
        advance(SECOND).await;
        keeper.looked_at(&picture, false, false);
        waiting.try_recv().expect("the filler");

        keeper.looked_at(&picture, false, false);
        let taken = waiting.try_recv().expect("it is still due");
        assert_eq!(taken.kind, Kind::Random);
        keeper.looked_at(&picture, false, false);
        assert!(waiting.try_recv().is_err(), "the next one in 5 minutes");
    }

    #[tokio::test(start_paused = true)]
    async fn says_once_that_pictures_are_dropped_and_again_after_it_has_passed() {
        let (queue, waiting) = mpsc::sync_channel(1);
        let mut keeper = keeper(queue);
        let picture = Bytes::from(vec![0; PICTURE_SIZE.bytes()]);
        keeper.looked_at(&picture, true, true);
        assert_eq!(keeper.problems.current(), None);
        keeper.looked_at(&picture, true, true);
        let dropping = keeper.problems.current().map(str::to_owned);
        assert!(
            dropping
                .as_ref()
                .is_some_and(|said| said.contains("dropped"))
        );

        // A writer that is only a little too slow is one problem, not a new one each time.
        for _ in 0..20 {
            waiting.try_recv().unwrap();
            keeper.looked_at(&picture, true, true);
            assert_eq!(keeper.problems.current(), dropping.as_deref());
            keeper.looked_at(&picture, true, true);
            assert_eq!(keeper.problems.current(), dropping.as_deref());
        }
        for _ in 0..2 * WAITING {
            waiting.try_recv().unwrap();
            keeper.looked_at(&picture, true, true);
        }
        assert_eq!(keeper.problems.current(), None, "it has caught up");
    }

    #[test]
    fn keeps_none_while_the_disk_is_nearly_full_and_goes_on_once_there_is_room() {
        let home = TempDir::new().unwrap();
        let directory = home.path().join("pictures");
        let (queue, waiting) = mpsc::sync_channel(3);
        for number in 1..=3 {
            queue
                .send(Picture {
                    size: PICTURE_SIZE,
                    pixels: Bytes::from(vec![0; PICTURE_SIZE.bytes()]),
                    taken: at(number),
                    kind: Kind::Cat,
                })
                .ok()
                .unwrap();
        }
        drop(queue);
        let mut free = [499_999_999, 0, 500_000_000].into_iter();

        write(&directory, &waiting, |_| Ok(free.next().unwrap()));

        assert_eq!(names(&directory), ["3-cat.jpg"]);
    }

    /// A day long after 1970, in milliseconds.
    const NOW: u64 = 1_800_000_000_000;

    fn at(milliseconds: u64) -> SystemTime {
        UNIX_EPOCH + Duration::from_millis(milliseconds)
    }

    fn ago(time: Duration) -> u64 {
        NOW - u64::try_from(time.as_millis()).unwrap()
    }

    fn names(directory: &Path) -> Vec<String> {
        let mut names: Vec<_> = fs::read_dir(directory)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    #[test]
    fn deletes_old_pictures_and_leftovers_but_no_others() {
        let directory = TempDir::new().unwrap();
        let old = ago(3 * DAY + SECOND);
        let young = ago(3 * DAY - SECOND);
        let ahead = NOW + 1_000_000_000;
        let deleted = [
            format!("{old}-cat.jpg"),
            format!("{old}-random.jpg"),
            format!("{}-cat.jpg.new", ago(DAY)),
        ];
        let mut kept = [
            format!("{young}-cat.jpg"),
            // From before the clock was set back.
            format!("{ahead}-random.jpg"),
            format!("{ahead}-cat.jpg"),
            // Being written.
            format!("{NOW}-cat.jpg.new"),
            format!("{old}-dog.jpg"),
            format!("{old}-cat.png"),
            format!("holiday-{old}-cat.jpg"),
            "-cat.jpg".to_owned(),
            "+1-cat.jpg".to_owned(),
            "notes.txt".to_owned(),
        ];
        for name in deleted.iter().chain(&kept) {
            fs::write(directory.path().join(name), "x").unwrap();
        }

        tidy(directory.path(), LIMITS, at(NOW)).unwrap();

        kept.sort();
        assert_eq!(names(directory.path()), kept);
    }

    #[test]
    fn leaves_links_and_directories_alone() {
        let directory = TempDir::new().unwrap();
        let old = ago(4 * DAY);
        let target = directory.path().join("notes.txt");
        fs::write(&target, "x").unwrap();
        let mut left = vec!["notes.txt".to_owned()];
        for name in [format!("{old}-random.jpg"), format!("{old}-cat.jpg.new")] {
            symlink(&target, directory.path().join(&name)).unwrap();
            left.push(name);
        }
        let name = format!("{old}-cat.jpg");
        fs::create_dir(directory.path().join(&name)).unwrap();
        left.push(name);

        tidy(directory.path(), LIMITS, at(NOW)).unwrap();

        left.sort();
        assert_eq!(names(directory.path()), left);
    }

    #[test]
    fn keeps_them_for_as_many_days_as_set() {
        let directory = TempDir::new().unwrap();
        let name = format!("{}-cat.jpg", ago(5 * DAY));
        fs::write(directory.path().join(&name), "x").unwrap();
        let days = |days| Limits { days, ..LIMITS };
        tidy(directory.path(), days(6), at(NOW)).unwrap();
        assert_eq!(names(directory.path()), [name]);
        tidy(directory.path(), days(4), at(NOW)).unwrap();
        assert_eq!(names(directory.path()), [""; 0]);
    }

    #[test]
    fn the_oldest_go_once_all_together_take_more_space_than_set() {
        let directory = TempDir::new().unwrap();
        let name = |number: u64| format!("{}-cat.jpg", ago(DAY) + number);
        for number in 0..5 {
            let file = fs::File::create(directory.path().join(name(number))).unwrap();
            file.set_len(30_000_000).unwrap();
        }
        tidy(directory.path(), LIMITS, at(NOW)).unwrap();
        assert_eq!(names(directory.path()), [name(2), name(3), name(4)]);
    }

    #[test]
    fn does_not_create_the_directory() {
        let home = TempDir::new().unwrap();
        let directory = home.path().join("pictures");
        tidy(&directory, LIMITS, at(NOW)).unwrap();
        assert!(!directory.exists());
    }

    /// The clock here follows Tokio's, so that a day passes at once.
    #[tokio::test(start_paused = true)]
    async fn tidies_at_the_start_and_then_every_hour() {
        let home = TempDir::new().unwrap();
        let directory = home.path().join("pictures");
        fs::create_dir(&directory).unwrap();
        let (old, aging) = (ago(4 * DAY), ago(3 * DAY - 30 * 60 * SECOND));
        for taken in [old, aging] {
            fs::write(directory.join(format!("{taken}-cat.jpg")), "x").unwrap();
        }
        let started = Instant::now();
        let clock: Clock = Arc::new(move || Moment {
            date: at(NOW) + started.elapsed(),
            elapsed: std::time::Instant::now(),
        });
        let tidying = tokio::spawn(tidy_regularly(home.path().to_owned(), LIMITS, clock));

        sleep(SECOND).await;
        assert_eq!(names(&directory), [format!("{aging}-cat.jpg")]);
        sleep(60 * 60 * SECOND).await;
        assert_eq!(names(&directory), [""; 0]);
        tidying.abort();
    }
}
