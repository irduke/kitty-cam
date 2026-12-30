//! Has a detector look at the pictures from a pipe, without ever holding up whoever writes them.

use std::{convert::Infallible, future::pending, thread};

use bytes::Bytes;
use rustix::process::nice;
use tokio::{
    io::{AsyncRead, AsyncReadExt},
    runtime::Handle,
    sync::watch,
};

use super::{Cat, Detector, PICTURE_BYTES, lookout::Lookout};

/// How much the detector gives way to the rest of the machine.
const NICENESS: i32 = 10;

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

    /// Reads pictures from `output` for the detector, which takes the newest whenever it is free.
    /// Goes on until dropped, and then there are no cats.
    pub async fn watch(&self, mut output: impl AsyncRead + Unpin) -> Infallible {
        let _until_dropped = GiveUp(self);
        loop {
            let mut picture = vec![0; PICTURE_BYTES];
            if output.read_exact(&mut picture).await.is_err() {
                // There will be no more.
                pending::<()>().await;
            }
            let picture = Some(picture.into());
            self.latest.send_modify(|latest| latest.picture = picture);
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
