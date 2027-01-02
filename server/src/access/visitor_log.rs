//! Tells the log who got in and who was refused.

use std::{
    io,
    sync::{Arc, Mutex, PoisonError},
    time::Duration,
};

use crate::{allowance::Allowance, problem_log::write_line, source::Source};

/// Takes a line for the log.
pub type Log = Arc<dyn Fn(&str) + Send + Sync>;

/// Anyone can be refused as often as they like, and must not fill the disk with it.
const REFUSALS_AT_ONCE: u32 = 20;
const ONE_MORE_REFUSAL_AFTER: Duration = Duration::from_secs(60);

pub struct VisitorLog {
    log: Log,
    refusals: Mutex<Refusals>,
}

struct Refusals {
    allowance: Allowance,
    left_out: u64,
}

impl VisitorLog {
    pub fn new(log: Log) -> Self {
        Self {
            log,
            refusals: Mutex::new(Refusals {
                allowance: Allowance::new(REFUSALS_AT_ONCE, ONE_MORE_REFUSAL_AFTER),
                left_out: 0,
            }),
        }
    }

    /// `what` the phone called `name` did.
    /// A line about what a phone that is in did.
    pub fn did(&self, name: &str, what: &str) {
        (self.log)(&format!("{name:?} {what}"));
    }

    pub fn let_in(&self, name: &str, what: &str, source: Source) {
        (self.log)(&format!("{name:?} {what}, from {source}"));
    }

    /// Says nothing if there were too many lately, and counts them for the next line.
    pub fn refused(&self, what: &str, source: Source) {
        let mut refusals = self.refusals.lock().unwrap_or_else(PoisonError::into_inner);
        if refusals.allowance.try_take().is_err() {
            refusals.left_out += 1;
            return;
        }
        let others = match std::mem::take(&mut refusals.left_out) {
            0 => String::new(),
            count => format!(" ({count} more were refused since the last line about it)"),
        };
        (self.log)(&format!("refused {what}, from {source}{others}"));
    }
}

impl Default for VisitorLog {
    fn default() -> Self {
        Self::new(Arc::new(|line| write_line(io::stderr(), line)))
    }
}

#[cfg(test)]
mod tests {
    use tokio::time::sleep;

    use super::*;

    #[tokio::test(start_paused = true)]
    async fn a_flood_of_refusals_does_not_fill_the_log_but_is_counted() {
        let lines = Arc::new(Mutex::new(vec![]));
        let log = Arc::clone(&lines);
        let visitors = VisitorLog::new(Arc::new(move |line| {
            log.lock().unwrap().push(line.to_owned());
        }));
        for _ in 0..1000 {
            visitors.refused("a login", Source::default());
        }
        assert_eq!(lines.lock().unwrap().len(), REFUSALS_AT_ONCE as usize);

        visitors.let_in("My iPhone", "logged in", Source::default());
        let last = lines.lock().unwrap().pop().unwrap();
        assert!(last.contains("My iPhone"), "a flood hides no login: {last}");

        sleep(ONE_MORE_REFUSAL_AFTER).await;
        visitors.refused("a login", Source::default());
        let last = lines.lock().unwrap().pop().unwrap();
        assert!(last.contains("980 more"), "{last}");
    }
}
