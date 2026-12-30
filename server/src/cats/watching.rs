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

use super::{Cat, Detector, PICTURE_BYTES, lookout::Lookout};

/// How much the detector gives way to the rest of the machine.
const NICENESS: i32 = 10;

/// While no video is wanted, one look in this time is enough, which saves processor time. Of five
/// pictures a second it takes about two.
const RESTING_GAP: Duration = Duration::from_millis(400);
/// How long there may be no picture before the camera counts as stopped, while nothing else shows
/// that it works.
const LONGEST_SILENCE: Duration = Duration::from_secs(10);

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
    /// `found` hears after every look which cats to show. Must be called within a Tokio runtime.
    pub fn start(detector: impl Detector, found: watch::Sender<Vec<Cat>>) -> Self {
        let latest = watch::Sender::default();
        let (pictures, theirs, runtime) = (latest.subscribe(), found.clone(), Handle::current());
        thread::spawn(move || look(detector, pictures, &theirs, &runtime));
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
                until(resting.clone(), true).await;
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
        loop {
            // All are read, also when not all are looked at, so that the one looked at is new.
            let mut picture = vec![0; PICTURE_BYTES];
            if let Err(problem) = output.read_exact(&mut picture).await {
                return problem;
            }
            let now = Instant::now();
            came.send_replace(now);
            if !*resting.borrow() || now >= next_look {
                next_look = now + RESTING_GAP;
                let picture = Some(picture.into());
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

/// Waits until there has been no picture for too long while `resting`, counted from when that
/// began at the earliest.
async fn silence(came: watch::Receiver<Instant>, resting: watch::Receiver<bool>) {
    loop {
        until(resting.clone(), true).await;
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

async fn until(mut answer: watch::Receiver<bool>, awaited: bool) {
    if answer.wait_for(|answer| *answer == awaited).await.is_err() {
        // Whoever asks has gone, and this with it.
        std::future::pending().await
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
    runtime: &Handle,
) {
    // On Linux this is for this thread only. Giving way is always allowed.
    let _ = nice(NICENESS);
    let _at_the_end = EmptyAtTheEnd(found);
    let mut lookout = Lookout::new(detector);
    let mut run = 0;
    while runtime.block_on(pictures.changed()).is_ok() {
        let Latest { given_up, picture } = pictures.borrow_and_update().clone();
        let Some(picture) = picture else { continue };
        if given_up != run {
            run = given_up;
            lookout.forget_boxes();
        }
        let cats = lookout.look(&picture);
        found.send_if_modified(|shown| {
            let in_time = pictures.borrow().given_up == given_up;
            if in_time {
                *shown = cats;
            }
            in_time
        });
    }
}
