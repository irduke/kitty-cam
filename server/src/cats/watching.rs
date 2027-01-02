//! Has a detector look at a camera's still pictures, without ever holding up the camera.

use std::{future::pending, mem, thread, time::Instant};

use rustix::process::nice;
use tokio::{
    runtime::Handle,
    sync::{oneshot, watch},
};

use super::{Cat, Detector, fit::fit, kept::Keeper, lookout::Lookout};
use crate::{camera::Still, problem_log::ProblemLog};

/// How much the detector gives way to the rest of the machine.
const NICENESS: i32 = 10;

/// When a detector looks at the stills. Those that give way to the video hear whether it is watched.
pub enum When {
    /// Whenever it is free, for one detector that does both jobs.
    WheneverFree,
    /// Only while the video is watched, for one that only draws boxes. Else it shows none.
    WhileWatched(watch::Receiver<bool>),
    /// Also while nobody watches, for one that only finds visits. While somebody does, it rests
    /// after each look for as long as that took, which leaves processor time for the video.
    RestingWhileWatched(watch::Receiver<bool>),
}

/// Starts `detector` on a thread of its own, which takes the newest of the `stills` whenever `when`
/// lets it. `found` hears after every look which cats to show, and that there are none once the run
/// of the camera is over, and `keeper` hears of every picture looked at. It goes on until the stills
/// end, or the detector panics, after which nobody receives them. Must be called within a Tokio
/// runtime.
pub fn watch(
    stills: watch::Receiver<Still>,
    detector: impl Detector,
    when: When,
    found: watch::Sender<Vec<Cat>>,
    keeper: Option<Keeper>,
) {
    let (looking, stopped) = oneshot::channel::<()>();
    // Apart from the looks, as one of them may take for ever.
    let watched = match &when {
        When::WhileWatched(watched) => Some(watched.clone()),
        When::WheneverFree | When::RestingWhileWatched(_) => None,
    };
    let emptying = empty_when_outdated(stills.clone(), watched, found.clone(), stopped);
    tokio::spawn(emptying);
    let runtime = Handle::current();
    thread::spawn(move || {
        let _looking = looking;
        look(detector, stills, when, &found, keeper, &runtime);
    });
}

/// Empties the list when what it shows is outdated, until the detector has `stopped`: when a run of
/// the camera is over, and when watching ends, for a detector that looks only while `watched`.
async fn empty_when_outdated(
    mut stills: watch::Receiver<Still>,
    mut watched: Option<watch::Receiver<bool>>,
    found: watch::Sender<Vec<Cat>>,
    mut stopped: oneshot::Receiver<()>,
) {
    let mut runs_over = 0;
    loop {
        // Lets the still go at once, as a look takes these two locks the other way round.
        let run_over = async {
            let next = stills.wait_for(|still| still.runs_over != runs_over).await;
            next.map(|still| still.runs_over)
        };
        tokio::select! {
            next = run_over => match next {
                Ok(next) => runs_over = next,
                Err(_) => return,
            },
            () = watching_ends(watched.as_mut()) => {}
            _ = &mut stopped => return,
        }
        empty(&found);
    }
}

/// Waits until nobody watches any more, or for ever if that is of no concern.
async fn watching_ends(watched: Option<&mut watch::Receiver<bool>>) {
    if let Some(watched) = watched {
        while watched.changed().await.is_ok() {
            if !*watched.borrow_and_update() {
                return;
            }
        }
    }
    pending().await
}

/// Tells nobody anything if there was no cat already.
fn empty(found: &watch::Sender<Vec<Cat>>) {
    found.send_if_modified(|shown| !mem::take(shown).is_empty());
}

/// Empties the list when the thread ends, which it also does when the detector panics.
struct EmptyAtTheEnd<'a>(&'a watch::Sender<Vec<Cat>>);

impl Drop for EmptyAtTheEnd<'_> {
    fn drop(&mut self) {
        self.0.send_replace(vec![]);
    }
}

/// Waits for the next still to look at. Returns `None` once the stills have ended, and otherwise
/// whether watching has started or ended meanwhile, for a detector that looks only while watched.
/// When it starts, the newest still is the next one, also if that was here before.
async fn next_still(stills: &mut watch::Receiver<Still>, when: &mut When) -> Option<bool> {
    let When::WhileWatched(watched) = when else {
        return stills.changed().await.ok().map(|()| false);
    };
    let mut anew = false;
    loop {
        tokio::select! {
            // First, so that a still is judged by what is watched now. Fails only once the camera
            // is gone, and then the stills end too.
            biased;
            Ok(()) = watched.changed() => {
                anew = true;
                if *watched.borrow_and_update() {
                    stills.mark_changed();
                }
            }
            still = stills.changed() => {
                still.ok()?;
                if *watched.borrow() {
                    return Some(anew);
                }
            }
        }
    }
}

impl When {
    /// Whether a look that has just ended was for nobody, as watching ended since it began.
    fn is_too_late(&self) -> bool {
        match self {
            Self::WhileWatched(watched) => {
                watched.has_changed().unwrap_or(false) || !*watched.borrow()
            }
            Self::WheneverFree | Self::RestingWhileWatched(_) => false,
        }
    }

    /// Whether to rest now, after a look.
    fn rests(&self) -> bool {
        matches!(self, Self::RestingWhileWatched(watched) if *watched.borrow())
    }
}

fn look(
    detector: impl Detector,
    mut stills: watch::Receiver<Still>,
    mut when: When,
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
    while let Some(watched_anew) = runtime.block_on(next_still(&mut stills, &mut when)) {
        if watched_anew {
            lookout.forget_boxes();
        }
        let Still { runs_over, jpeg } = stills.borrow_and_update().clone();
        let Some(jpeg) = jpeg else { continue };
        if runs_over != run {
            run = runs_over;
            lookout.forget_boxes();
        }
        let began = Instant::now();
        let (cats, decoded) = match fit(&jpeg, size) {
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
            // Held while the keeper takes it, which never waits, so that the run cannot end
            // meanwhile.
            let newest = stills.borrow();
            if newest.runs_over == run {
                keeper.looked_at(&jpeg, lookout.saw_something(), !cats.is_empty());
            }
        }
        found.send_if_modified(|shown| {
            let in_time = stills.borrow().runs_over == run && !when.is_too_late();
            if in_time {
                *shown = cats;
            }
            in_time
        });
        if when.rests() {
            thread::sleep(began.elapsed());
        }
    }
}
