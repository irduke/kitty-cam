//! Has a detector look at the pictures from a pipe, without ever holding up whoever writes them.

use std::{
    io::{Error, ErrorKind},
    thread,
    time::Duration,
};

use bytes::Bytes;
use rustix::process::nice;
use tokio::{
    io::{AsyncRead, AsyncReadExt},
    runtime::Handle,
    sync::watch,
    time::{Instant, sleep_until},
};

use super::{Cat, Detector, fit::fit, kept::Keeper, lookout::Lookout};
use crate::{camera::LONGEST_SILENCE, jpeg::Jpegs, problem_log::ProblemLog, wanted::until_told};

/// How much the detector gives way to the rest of the machine.
const NICENESS: i32 = 10;

/// While no video is wanted, one look in this time is enough, which saves processor time. Of five
/// pictures a second it takes about two.
const RESTING_GAP: Duration = Duration::from_millis(400);

const READ_SIZE: usize = 64 * 1024;

/// What the detector is to look at next.
#[derive(Clone, Default)]
struct Latest {
    /// Counts the pipes that have been given up, whose pictures are of no interest any more.
    given_up: u64,
    picture: Option<Bytes>,
}

/// A detector on its own thread, which ends when this is dropped.
pub struct Watching {
    latest: watch::Sender<Latest>,
    found: watch::Sender<Vec<Cat>>,
}

impl Watching {
    /// `found` hears after every look which cats to show, and `keeper` of every picture looked at.
    /// Must be called within a Tokio runtime.
    pub fn start(
        detector: impl Detector,
        found: watch::Sender<Vec<Cat>>,
        keeper: Option<Keeper>,
    ) -> Self {
        let latest = watch::Sender::default();
        let (pictures, theirs, runtime) = (latest.subscribe(), found.clone(), Handle::current());
        thread::spawn(move || look(detector, pictures, &theirs, keeper, &runtime));
        Self { latest, found }
    }

    /// Reads pictures from `output` for the detector, which takes the newest whenever it is free,
    /// and less often while `resting`, which is while no video is wanted. Goes on until dropped,
    /// or until the pictures have ended or stayed away for too long while resting, and then there
    /// are no cats. Returns what was wrong, and when the last picture came.
    pub async fn watch(
        &self,
        output: impl AsyncRead + Unpin,
        resting: watch::Receiver<bool>,
    ) -> (Error, Instant) {
        let _until_dropped = GiveUp(self);
        let came = watch::Sender::new(Instant::now());
        let problem = tokio::select! {
            problem = async {
                let problem = self.pass_on(output, &came, &resting).await;
                // While there is video, it shows that the camera works.
                until_told(&resting, true).await;
                problem
            } => problem,
            () = silence(came.subscribe(), resting.clone()) => {
                Error::new(ErrorKind::TimedOut, "no pictures for cats for too long")
            }
        };
        let last = *came.borrow();
        (problem, last)
    }

    /// Hands the pictures on to the detector until there is a problem with them.
    async fn pass_on(
        &self,
        mut output: impl AsyncRead + Unpin,
        came: &watch::Sender<Instant>,
        resting: &watch::Receiver<bool>,
    ) -> Error {
        let mut next_look = Instant::now();
        let mut jpegs = Jpegs::default();
        loop {
            // All are read, also when not all are looked at, so that the one looked at is new.
            let picture = match next_picture(&mut output, &mut jpegs).await {
                Ok(picture) => picture,
                Err(problem) => return problem,
            };
            let now = Instant::now();
            came.send_replace(now);
            if !*resting.borrow() || now >= next_look {
                next_look = now + RESTING_GAP;
                let picture = Some(picture);
                self.latest.send_modify(|latest| latest.picture = picture);
            }
        }
    }

    /// Whether the detector has crashed, after which nobody looks at pictures any more.
    pub fn has_stopped(&self) -> bool {
        self.latest.is_closed()
    }

    /// Waits until it has.
    pub async fn stopped(&self) {
        self.latest.closed().await;
    }
}

async fn next_picture(
    output: &mut (impl AsyncRead + Unpin),
    jpegs: &mut Jpegs,
) -> Result<Bytes, Error> {
    let mut buffer = vec![0; READ_SIZE];
    loop {
        if let Some(picture) = jpegs.next()? {
            return Ok(picture);
        }
        match output.read(&mut buffer).await? {
            0 => return Err(ErrorKind::UnexpectedEof.into()),
            length => jpegs.push(&buffer[..length]),
        }
    }
}

/// Waits until there has been no picture for too long while `resting`, counted from when that
/// began at the earliest.
async fn silence(came: watch::Receiver<Instant>, resting: watch::Receiver<bool>) {
    loop {
        until_told(&resting, true).await;
        let since = Instant::now();
        while *resting.borrow() {
            let due = since.max(*came.borrow()) + LONGEST_SILENCE;
            if due <= Instant::now() {
                return;
            }
            sleep_until(due).await;
        }
    }
}

struct GiveUp<'a>(&'a Watching);

impl Drop for GiveUp<'_> {
    fn drop(&mut self) {
        // In this order, so that a look that is still going on cannot show its cats afterwards.
        self.0.latest.send_modify(|latest| {
            latest.given_up += 1;
            latest.picture = None;
        });
        self.0.found.send_replace(vec![]);
    }
}

/// Empties the list when the thread ends, which it also does when the detector panics.
struct EmptyAtTheEnd<'a>(&'a watch::Sender<Vec<Cat>>);

impl Drop for EmptyAtTheEnd<'_> {
    fn drop(&mut self) {
        self.0.send_replace(vec![]);
    }
}

fn look(
    detector: impl Detector,
    mut pictures: watch::Receiver<Latest>,
    found: &watch::Sender<Vec<Cat>>,
    mut keeper: Option<Keeper>,
    runtime: &Handle,
) {
    // On Linux this is for this thread only. Giving way is always allowed.
    let _ = nice(NICENESS);
    let _at_the_end = EmptyAtTheEnd(found);
    let size = detector.picture_size();
    let mut unreadable = ProblemLog::default();
    let mut lookout = Lookout::new(detector);
    let mut run = 0;
    while runtime.block_on(pictures.changed()).is_ok() {
        let Latest { given_up, picture } = pictures.borrow_and_update().clone();
        let Some(picture) = picture else { continue };
        if given_up != run {
            run = given_up;
            lookout.forget_boxes();
        }
        let (cats, decoded) = match fit(&picture, size) {
            Ok(pixels) => {
                unreadable.solved();
                (lookout.look(&pixels), true)
            }
            Err(problem) => {
                unreadable.log(format!("cannot read the camera's picture: {problem}"));
                (lookout.saw_nothing(), false)
            }
        };
        if let Some(keeper) = keeper.as_mut().filter(|_| decoded) {
            // Held while the keeper takes it, which never waits, so that the run cannot be given
            // up meanwhile.
            let latest = pictures.borrow();
            if latest.given_up == given_up {
                keeper.looked_at(&picture, lookout.saw_something(), !cats.is_empty());
            }
        }
        found.send_if_modified(|shown| {
            let in_time = pictures.borrow().given_up == given_up;
            if in_time {
                *shown = cats;
            }
            in_time
        });
    }
}
