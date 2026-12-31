//! The visits of the last 7 days, kept in `visits.json` in the data directory, so that they last
//! through a restart. Also remembers which of them a wrap-up has told of.

use std::{
    cmp::Reverse,
    io,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use serde::{Deserialize, Serialize};

use crate::{access::Clock, private_files::PrivateFiles, problem_log::write_line};

const FILE: &str = "visits.json";
const KEPT_FOR: Duration = Duration::from_secs(7 * 24 * 60 * 60);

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
    pub id: u64,
    /// How long it lasted, or has lasted so far, if that is known.
    pub length: Option<Duration>,
}

#[derive(Clone, Serialize, Deserialize)]
struct Kept {
    /// Tells visits apart while the program runs. The clock cannot, as it may jump.
    #[serde(skip)]
    id: u64,
    start: u64,
    end: Option<u64>,
    told: bool,
}

#[derive(Default)]
struct State {
    visits: Vec<Kept>,
    last_id: u64,
    /// The visit that goes on, and when it started by the clock that never jumps.
    ongoing: Option<(u64, Instant)>,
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
        let mut state = State::default();
        for visit in visits {
            state.add(visit);
        }
        Self {
            data_dir: data_dir.to_owned(),
            clock,
            state: Arc::new(Mutex::new(state)),
            saving: Arc::default(),
        }
    }

    pub fn started(&self) {
        let now = (self.clock)();
        let visit = Kept {
            id: 0,
            start: seconds(now.date),
            end: None,
            told: false,
        };
        let mut state = self.state();
        let id = state.add(visit);
        state.ongoing = Some((id, now.elapsed));
    }

    /// Ends the visit that goes on. Its cat was last on show this long ago.
    pub fn ended(&self, last_seen_ago: Duration) {
        let date = (self.clock)().date;
        let end = seconds(date.checked_sub(last_seen_ago).unwrap_or(UNIX_EPOCH));
        let mut state = self.state();
        let Some((id, _)) = state.ongoing.take() else {
            return;
        };
        if let Some(visit) = state.visits.iter_mut().find(|visit| visit.id == id) {
            // The clock may have been set back meanwhile.
            visit.end = Some(end.max(visit.start));
        }
    }

    /// Writes the visits to disk, which may take a while. A failure only goes to the log.
    pub fn save(&self) {
        // Else a slower, older save could undo this one.
        let _one_at_a_time = self.saving.lock().unwrap_or_else(PoisonError::into_inner);
        let visits = {
            let mut state = self.state();
            let now = seconds((self.clock)().date);
            state.visits.retain(|visit| visit.is_recent(now));
            state.visits.clone()
        };
        if let Err(error) = store(&self.data_dir, &visits) {
            let problem = format_args!("The cats' visits could not be saved: {error}");
            write_line(io::stderr(), problem);
        }
    }

    /// Newest first.
    pub fn recent(&self) -> Vec<Recent> {
        let now = seconds((self.clock)().date);
        let state = self.state();
        let ongoing = state.ongoing.map(|(id, _)| id);
        let visits = state.visits.iter().filter(|visit| visit.is_recent(now));
        let mut recent: Vec<_> = visits
            .map(|visit| Recent {
                start: visit.start,
                end: visit.end,
                is_ongoing: ongoing == Some(visit.id),
            })
            .collect();
        recent.sort_by_key(|visit| Reverse(visit.start));
        recent
    }

    pub(crate) fn untold(&self) -> Vec<Untold> {
        let now = (self.clock)();
        let date = seconds(now.date);
        let state = self.state();
        let visits = state.visits.iter();
        visits
            .filter(|visit| !visit.told && visit.is_recent(date))
            .map(|visit| {
                let so_far = state
                    .ongoing
                    .filter(|&(id, _)| id == visit.id)
                    .map(|(_, since)| now.elapsed.saturating_duration_since(since));
                let lasted = visit
                    .end
                    .map(|end| Duration::from_secs(end.saturating_sub(visit.start)));
                Untold {
                    id: visit.id,
                    length: so_far.or(lasted),
                }
            })
            .collect()
    }

    /// Notes that a wrap-up has told of these visits. Save afterwards.
    pub(crate) fn tell(&self, told: &[Untold]) {
        let mut state = self.state();
        for visit in &mut state.visits {
            visit.told |= told.iter().any(|told| told.id == visit.id);
        }
    }

    /// Every change to the state is made in one step, so it is sound even after a panic.
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl State {
    fn add(&mut self, mut visit: Kept) -> u64 {
        self.last_id += 1;
        visit.id = self.last_id;
        self.visits.push(visit);
        self.last_id
    }
}

impl Kept {
    /// Whether it started within the last week, at `now` in seconds since 1970.
    fn is_recent(&self, now: u64) -> bool {
        now.saturating_sub(self.start) <= KEPT_FOR.as_secs()
    }
}

fn seconds(date: SystemTime) -> u64 {
    let since = date.duration_since(UNIX_EPOCH);
    since.unwrap_or_default().as_secs()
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
    use std::fs;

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
        let ongoing = Recent {
            start: NOON + 16 * 60,
            end: None,
            is_ongoing: true,
        };
        assert_eq!(history.recent(), [ongoing, over(NOON, NOON + 5 * 60)]);
        history.save();

        let cut_short = Recent {
            start: NOON + 16 * 60,
            end: None,
            is_ongoing: false,
        };
        assert_eq!(
            home.history().recent(),
            [cut_short, over(NOON, NOON + 5 * 60)]
        );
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
    fn visits_that_started_over_a_week_ago_are_dropped() {
        let home = Home::new();
        let history = home.history();
        history.started();
        history.ended(Duration::ZERO);
        home.wait(7 * DAY);
        assert_eq!(history.recent().len(), 1);
        home.wait(MINUTE);
        assert_eq!(history.recent(), []);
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
}
