//! Folders of files that are named after their time, and deleted as they get old or many.

use std::{
    fs, io,
    path::{Path, PathBuf},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use rustix::fs::statvfs;
use tokio::{
    task::spawn_blocking,
    time::{MissedTickBehavior, interval},
};

use crate::{access::Clock, private_files::unless_missing, problem_log::ProblemLog};

/// Nothing is kept while the disk has less than this free, which pairings, visits and the rest
/// of the machine need more.
pub(super) const LEFT_FREE: u64 = 500_000_000;
const TIDIED_EVERY: Duration = Duration::from_secs(60 * 60);
/// A file that has been in the making for longer was left behind.
const LONGEST_WRITE: Duration = Duration::from_secs(60);

/// Which files in a folder are ours, and which of those stay.
#[derive(Clone, Copy)]
pub(super) struct Rules {
    /// When the file in a name is from, in milliseconds since 1970, and whether the file is
    /// finished, if the name is one that we give.
    pub parse_name: fn(&str) -> Option<(u64, bool)>,
    /// How old they may get.
    pub longest: Duration,
    /// How many bytes they may take together.
    pub most_bytes: u64,
    /// What they are, for the log.
    pub what: &'static str,
}

/// Bytes that may still be written to the disk that holds `directory`.
pub(super) fn free_space(directory: &Path) -> io::Result<u64> {
    let disk = statvfs(directory)?;
    Ok(disk.f_bavail.saturating_mul(disk.f_frsize))
}

/// Since 1970, or 0 for a clock that is set before then.
pub(super) fn milliseconds(time: SystemTime) -> u64 {
    let since = time.duration_since(UNIX_EPOCH).unwrap_or_default();
    u64::try_from(since.as_millis()).unwrap_or(u64::MAX)
}

/// Deletes files that are too old or, the oldest first, too many, and files left unfinished.
/// Other files stay.
pub(super) fn tidy(directory: &Path, rules: Rules, now: SystemTime) -> io::Result<()> {
    let files = match fs::read_dir(directory) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        files => files?,
    };
    let now = milliseconds(now);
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
        let name = file.file_name();
        let Some((taken, finished)) = name.to_str().and_then(rules.parse_name) else {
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
        } else if u128::from(now.saturating_sub(taken)) > rules.longest.as_millis() {
            delete(file.path());
        } else {
            young.push((taken, file.path(), metadata.len()));
        }
    }
    young.sort();
    let mut space = 0_u64;
    for (_, path, length) in young.into_iter().rev() {
        space = space.saturating_add(length);
        if space > rules.most_bytes {
            delete(path);
        }
    }
    outcome
}

/// Tidies `directory` now and every hour.
pub(super) async fn tidy_regularly(directory: PathBuf, rules: Rules, clock: Clock) {
    let mut problems = ProblemLog::default();
    let mut hourly = interval(TIDIED_EVERY);
    hourly.set_missed_tick_behavior(MissedTickBehavior::Delay);
    loop {
        hourly.tick().await;
        let (directory, now) = (directory.clone(), clock().date);
        let tidied = spawn_blocking(move || tidy(&directory, rules, now)).await;
        match tidied.map_err(io::Error::other).flatten() {
            Ok(()) => problems.solved(),
            Err(problem) => {
                let what = rules.what;
                problems.log(format!("cannot delete old {what}: {problem}"));
            }
        }
    }
}

#[cfg(test)]
pub(super) fn mode(path: &Path) -> u32 {
    use std::os::unix::fs::PermissionsExt;
    path.metadata().unwrap().permissions().mode() & 0o777
}
