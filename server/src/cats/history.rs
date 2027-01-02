//! The latest visits, kept in `visits.json` in the data directory, so that they last
//! through a restart. Also remembers which of them a wrap-up has told of.

use std::{
    cmp::Reverse,
    io,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::{Duration, UNIX_EPOCH},
};

use serde::{Deserialize, Serialize};

use crate::{access::Clock, private_files::PrivateFiles, problem_log::write_line};

const FILE: &str = "visits.json";
const WEEK: Duration = Duration::from_secs(7 * 24 * 60 * 60);
/// How long phones see a visit.
pub(super) const LISTED_FOR: Duration = WEEK;
/// Longer, so that a weekly wrap-up that comes late still tells of every visit.
const KEPT_FOR: Duration = WEEK.saturating_mul(2);

/// A visit as phones hear of it, with its times in seconds since 1970.
#[derive(Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Recent {
    pub start: u64,
    /// When the cat was last on show, if the visit is over and that is known.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub end: Option<u64>,
    pub is_ongoing: bool,
}

/// A visit that no wrap-up has told of yet.
pub(crate) struct Untold {
    pub start: u64,
    /// How long it lasted, or has lasted so far, if that is known.
    pub length: Option<Duration>,
}

#[derive(Clone, Serialize, Deserialize)]
struct Kept {
    /// Also tells visits apart, as they are at least minutes from each other.
    start: u64,
    /// When the cat was last on show, as far as noted. Unknown for some from before this was noted
    /// while a visit goes on.
    end: Option<u64>,
    told: bool,
}

#[derive(Default)]
struct State {
    visits: Vec<Kept>,
    /// The start of the visit that goes on.
    ongoing: Option<u64>,
}

/// Clones refer to the same visits.
#[derive(Clone)]
pub struct History {
    data_dir: PathBuf,
    clock: Clock,
    /// Never held while the disk is busy, so that it can be taken anywhere.
    state: Arc<Mutex<State>>,
    saving: Arc<Mutex<()>>,
}

impl History {
    /// Loads the visits from `data_dir`. A file that cannot be used counts as empty, as nothing here
    /// is worth stopping the camera for.
    pub fn open(data_dir: &Path, clock: Clock) -> Self {
        let visits = load(data_dir).unwrap_or_else(|error| {
            let problem =
                format_args!("The cats' visits so far are lost, as {FILE} cannot be used: {error}");
            write_line(io::stderr(), problem);
            vec![]
        });
        let state = State {
            visits,
            ongoing: None,
        };
        Self {
            data_dir: data_dir.to_owned(),
            clock,
            state: Arc::new(Mutex::new(state)),
            saving: Arc::default(),
        }
    }

    /// Returns when it started, which also names it.
    pub fn started(&self) -> u64 {
        let start = self.now();
        let mut state = self.state();
        state.visits.push(Kept {
            start,
            end: Some(start),
            told: false,
        });
        state.ongoing = Some(start);
        start
    }

    /// Goes on with the latest visit if its cat was on show less than `gone_after` ago: only a
    /// restart can have cut that one short. Returns how long ago that was.
    pub(super) fn resume(&self, gone_after: Duration) -> Option<Duration> {
        let now = self.now();
        let mut state = self.state();
        let latest = state.visits.iter().max_by_key(|visit| visit.start)?;
        // None if the clock was set back, as nobody knows then how long ago it was.
        let ago = Duration::from_secs(now.checked_sub(latest.end?)?);
        if ago >= gone_after {
            return None;
        }
        state.ongoing = Some(latest.start);
        Some(ago)
    }

    /// Where the visits are kept, and what else belongs to them.
    pub(crate) fn data_dir(&self) -> &Path {
        &self.data_dir
    }

    /// Notes that the cat of the visit that goes on is on show, in case a restart cuts it short.
    /// Save afterwards.
    pub fn seen(&self) {
        let now = self.now();
        let mut state = self.state();
        let ongoing = state.ongoing;
        state.note_end(ongoing, now);
    }

    /// Ends the visit that goes on. Its cat was last on show this long ago.
    pub fn ended(&self, last_seen_ago: Duration) {
        let end = self.now().saturating_sub(last_seen_ago.as_secs());
        let mut state = self.state();
        let ongoing = state.ongoing.take();
        state.note_end(ongoing, end);
    }

    /// Writes the visits to disk, which may take a while. A failure only goes to the log.
    pub fn save(&self) {
        // Else a slower, older save could undo this one.
        let _one_at_a_time = self.saving.lock().unwrap_or_else(PoisonError::into_inner);
        let visits = {
            let now = self.now();
            let mut state = self.state();
            state
                .visits
                .retain(|visit| visit.started_within(KEPT_FOR, now));
            state.visits.clone()
        };
        if let Err(error) = store(&self.data_dir, &visits) {
            let problem = format_args!("The cats' visits could not be saved: {error}");
            write_line(io::stderr(), problem);
        }
    }

    /// Newest first.
    pub fn recent(&self) -> Vec<Recent> {
        let now = self.now();
        let state = self.state();
        let visits = state.visits.iter();
        let mut recent: Vec<_> = visits
            .filter(|visit| visit.started_within(LISTED_FOR, now))
            .map(|visit| {
                let is_ongoing = state.ongoing == Some(visit.start);
                Recent {
                    start: visit.start,
                    end: visit.end.filter(|_| !is_ongoing),
                    is_ongoing,
                }
            })
            .collect();
        recent.sort_by_key(|visit| Reverse(visit.start));
        recent
    }

    pub(crate) fn untold(&self) -> Vec<Untold> {
        let now = self.now();
        let state = self.state();
        let visits = state.visits.iter();
        visits
            .filter(|visit| !visit.told && visit.started_within(KEPT_FOR, now))
            .map(|visit| {
                let is_ongoing = state.ongoing == Some(visit.start);
                let end = if is_ongoing { Some(now) } else { visit.end };
                Untold {
                    start: visit.start,
                    length: end.map(|end| Duration::from_secs(end.saturating_sub(visit.start))),
                }
            })
            .collect()
    }

    /// Notes that a wrap-up has told of these visits. Save afterwards.
    pub(crate) fn tell(&self, told: &[Untold]) {
        let mut state = self.state();
        for visit in &mut state.visits {
            visit.told |= told.iter().any(|told| told.start == visit.start);
        }
    }

    /// In seconds since 1970.
    fn now(&self) -> u64 {
        let since = (self.clock)().date.duration_since(UNIX_EPOCH);
        since.unwrap_or_default().as_secs()
    }

    /// Every change to the state is made in one step, so it is sound even after a panic.
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl State {
    /// Notes when the cat of the visit that started at `start` was last on show.
    fn note_end(&mut self, start: Option<u64>, end: u64) {
        for visit in &mut self.visits {
            if Some(visit.start) == start {
                // The clock may have been set back meanwhile.
                visit.end = Some(end.max(visit.start));
            }
        }
    }
}

impl Kept {
    fn started_within(&self, time: Duration, now: u64) -> bool {
        now.saturating_sub(self.start) <= time.as_secs()
    }
}

fn load(data_dir: &Path) -> io::Result<Vec<Kept>> {
    let saved = PrivateFiles::in_directory(data_dir)?.read(FILE)?;
    let visits = saved.map(|saved| serde_json::from_slice(&saved));
    Ok(visits.transpose()?.unwrap_or_default())
}

fn store(data_dir: &Path, visits: &[Kept]) -> io::Result<()> {
    let contents = serde_json::to_vec(visits)?;
    PrivateFiles::in_directory(data_dir)?.write(FILE, &contents)
}

#[cfg(test)]
mod tests {
    use std::{fs, time::Instant};

    use tempfile::TempDir;

    use super::*;
    use crate::access::Moment;

    const MINUTE: Duration = Duration::from_secs(60);
    const DAY: Duration = Duration::from_secs(24 * 60 * 60);
    /// Where the tests' clock starts, in seconds since 1970.
    const NOON: u64 = 1_800_000_000;

    struct Home {
        data: TempDir,
        now: Arc<Mutex<Moment>>,
    }

    impl Home {
        fn new() -> Self {
            let date = UNIX_EPOCH + Duration::from_secs(NOON);
            let elapsed = Instant::now();
            Self {
                data: TempDir::new().unwrap(),
                now: Arc::new(Mutex::new(Moment { date, elapsed })),
            }
        }

        /// As the service does when it starts.
        fn history(&self) -> History {
            let now = Arc::clone(&self.now);
            History::open(self.data.path(), Arc::new(move || *now.lock().unwrap()))
        }

        fn wait(&self, time: Duration) {
            *self.now.lock().unwrap() += time;
        }

        fn set_clock(&self, seconds: u64) {
            let date = UNIX_EPOCH + Duration::from_secs(seconds);
            self.now.lock().unwrap().date = date;
        }

        fn file(&self) -> PathBuf {
            self.data.path().join(FILE)
        }
    }

    fn over(start: u64, end: u64) -> Recent {
        Recent {
            start,
            end: Some(end),
            is_ongoing: false,
        }
    }

    #[test]
    fn visits_last_through_a_restart_with_the_time_the_cat_was_last_on_show() {
        let home = Home::new();
        let history = home.history();
        history.started();
        home.wait(15 * MINUTE);
        history.ended(10 * MINUTE);
        home.wait(MINUTE);
        history.started();
        home.wait(3 * MINUTE);
        history.seen();
        home.wait(MINUTE);
        let ongoing = Recent {
            start: NOON + 16 * 60,
            end: None,
            is_ongoing: true,
        };
        assert_eq!(history.recent(), [ongoing, over(NOON, NOON + 5 * 60)]);
        history.save();

        let cut_short = over(NOON + 16 * 60, NOON + 19 * 60);
        assert_eq!(
            home.history().recent(),
            [cut_short, over(NOON, NOON + 5 * 60)]
        );
    }

    #[test]
    fn only_a_visit_whose_cat_was_just_on_show_goes_on_after_a_restart() {
        let home = Home::new();
        assert_eq!(home.history().resume(10 * MINUTE), None, "no visit yet");
        let history = home.history();
        history.started();
        home.wait(5 * MINUTE);
        history.seen();
        history.save();

        home.set_clock(NOON + 60);
        assert_eq!(home.history().resume(10 * MINUTE), None, "a clock set back");
        home.set_clock(NOON + 14 * 60);
        let history = home.history();
        assert_eq!(history.resume(10 * MINUTE), Some(9 * MINUTE));
        assert!(history.recent()[0].is_ongoing);
        home.set_clock(NOON + 15 * 60);
        let history = home.history();
        assert_eq!(history.resume(10 * MINUTE), None, "gone for too long");
        assert_eq!(history.recent(), [over(NOON, NOON + 5 * 60)]);
    }

    #[test]
    fn a_damaged_file_counts_as_empty_and_is_replaced() {
        let home = Home::new();
        fs::write(home.file(), "[{\"start\":").unwrap();
        let history = home.history();
        assert_eq!(history.recent(), []);
        history.started();
        history.save();
        assert_eq!(home.history().recent().len(), 1);
    }

    #[test]
    fn a_disk_that_refuses_does_not_lose_the_list() {
        let home = Home::new();
        fs::create_dir(home.file()).unwrap();
        let history = home.history();
        history.started();
        history.save();
        assert_eq!(history.recent().len(), 1);
    }

    #[test]
    fn old_visits_leave_the_list_after_a_week_and_the_file_after_two() {
        let home = Home::new();
        let history = home.history();
        history.started();
        history.ended(Duration::ZERO);
        home.wait(7 * DAY);
        assert_eq!(history.recent().len(), 1);
        home.wait(MINUTE);
        assert_eq!(history.recent(), []);
        home.wait(7 * DAY);
        history.started();
        history.save();
        let file = fs::read_to_string(home.file()).unwrap();
        assert!(!file.contains(&NOON.to_string()), "{file}");
    }

    #[test]
    fn a_clock_that_jumps_back_gives_no_negative_length() {
        let home = Home::new();
        let history = home.history();
        history.started();
        home.set_clock(NOON - 60 * 60);
        history.ended(10 * MINUTE);
        assert_eq!(history.recent(), [over(NOON, NOON)]);
    }

    #[test]
    fn a_wrap_up_that_comes_late_still_tells_of_a_visit_that_the_list_has_dropped() {
        let home = Home::new();
        let history = home.history();
        history.started();
        history.ended(Duration::ZERO);
        // A week with a change of the clocks, or a server that was off at the time.
        home.wait(8 * DAY);
        history.save();
        assert_eq!(history.recent(), []);
        assert_eq!(home.history().untold().len(), 1);
    }
}
