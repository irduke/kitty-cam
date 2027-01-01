//! Logs a problem when it starts or changes, and not every time that it comes back.

use std::{
    fmt::Display,
    io::{self, Write},
};

/// Writes a line to the log. Unlike `println!`, this does not panic when nobody reads it anymore.
pub fn write_line(mut log: impl Write, line: impl Display) {
    // There is nowhere left to say that it failed.
    let _ = writeln!(log, "{line}");
}

#[derive(Default)]
pub struct ProblemLog(Option<String>);

impl ProblemLog {
    pub fn log(&mut self, problem: String) {
        if self.is_news(&problem) {
            write_line(io::stderr(), problem);
        }
    }

    /// The next problem is news again, even if it is the same one.
    pub fn solved(&mut self) {
        self.0 = None;
    }

    /// The problem that was logged last, unless it has been solved.
    #[cfg(test)]
    pub fn current(&self) -> Option<&str> {
        self.0.as_deref()
    }

    fn is_news(&mut self, problem: &str) -> bool {
        let is_news = self.0.as_deref() != Some(problem);
        self.0 = Some(problem.to_owned());
        is_news
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_problem_is_news_until_it_stays_the_same() {
        let mut log = ProblemLog::default();
        assert!(log.is_news("no answer"));
        assert!(!log.is_news("no answer"));
        assert!(log.is_news("refused"));
        log.solved();
        assert!(log.is_news("refused"));
    }
}
