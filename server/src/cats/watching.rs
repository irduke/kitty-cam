//! Has a detector look at a camera's still pictures, without ever holding up the camera.

use std::thread;

use rustix::process::nice;
use tokio::{
    runtime::Handle,
    sync::{oneshot, watch},
};

use super::{Cat, Detector, fit::fit, kept::Keeper, lookout::Lookout};
use crate::{camera::Still, problem_log::ProblemLog};

/// How much the detector gives way to the rest of the machine.
const NICENESS: i32 = 10;

/// Starts `detector` on a thread of its own, which takes the newest of the `stills` whenever it is
/// free. `found` hears after every look which cats to show, and that there are none once the run of
/// the camera is over, and `keeper` hears of every picture looked at. It goes on until the stills
/// end, or the detector panics, after which nobody receives them. Must be called within a Tokio
/// runtime.
pub fn watch(
    stills: watch::Receiver<Still>,
    detector: impl Detector,
    found: watch::Sender<Vec<Cat>>,
    keeper: Option<Keeper>,
) {
    let (looking, stopped) = oneshot::channel::<()>();
    // Apart from the looks, as one of them may take for ever.
    tokio::spawn(empty_after_each_run(stills.clone(), found.clone(), stopped));
    let runtime = Handle::current();
    thread::spawn(move || {
        let _looking = looking;
        look(detector, stills, &found, keeper, &runtime);
    });
}

/// Empties the list when a run of the camera is over, until the detector has `stopped`.
async fn empty_after_each_run(
    mut stills: watch::Receiver<Still>,
    found: watch::Sender<Vec<Cat>>,
    stopped: oneshot::Receiver<()>,
) {
    let emptying = async {
        let mut runs_over = 0;
        loop {
            // Lets the still go at once, as a look takes these two locks the other way round.
            let next = stills.wait_for(|still| still.runs_over != runs_over).await;
            let Ok(next) = next.map(|still| still.runs_over) else {
                return;
            };
            runs_over = next;
            found.send_replace(vec![]);
        }
    };
    tokio::select! {
        () = emptying => {}
        _ = stopped => {}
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
    mut stills: watch::Receiver<Still>,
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
    while runtime.block_on(stills.changed()).is_ok() {
        let Still { runs_over, jpeg } = stills.borrow_and_update().clone();
        let Some(jpeg) = jpeg else { continue };
        if runs_over != run {
            run = runs_over;
            lookout.forget_boxes();
        }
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
            let in_time = stills.borrow().runs_over == run;
            if in_time {
                *shown = cats;
            }
            in_time
        });
    }
}
