//! The switch that turns the camera off and on, for everybody. What films or shows pictures holds
//! an `InUse` while it does, and lets go of it once the camera is turned off.

use std::{io, path::Path, sync::Arc};

use tokio::{
    sync::{Mutex, watch},
    task::spawn_blocking,
};

use crate::private_files::PrivateFiles;

/// In the data directory. The camera is off for as long as it is there.
const OFF: &str = "camera-off";

#[derive(Clone)]
pub struct Switch {
    state: watch::Sender<State>,
    saved_in: Option<PrivateFiles>,
    /// Held through each change, so that what is saved and what is so stay the same.
    changing: Arc<Mutex<()>>,
}

struct State {
    is_on: bool,
    times_off: u64,
    users: usize,
}

/// Whoever holds this may film or show pictures. Turning off waits until all are gone.
pub struct InUse(watch::Sender<State>);

impl Drop for InUse {
    fn drop(&mut self) {
        self.0.send_modify(|state| state.users -= 1);
    }
}

/// A switch that is on and not saved, as tests need it.
impl Default for Switch {
    fn default() -> Self {
        Self::new(true, None)
    }
}

impl Switch {
    /// As it was left, as saved in `data_dir`. If that cannot be told, it is off.
    pub fn open(data_dir: &Path) -> io::Result<Self> {
        let files = PrivateFiles::in_directory(data_dir)?;
        let is_on = match files.read(OFF) {
            Ok(None) => true,
            Ok(Some(_)) => {
                eprintln!("the camera is off, as it was left");
                false
            }
            Err(error) => {
                eprintln!("the camera stays off, as its switch cannot be read: {error}");
                false
            }
        };
        Ok(Self::new(is_on, Some(files)))
    }

    fn new(is_on: bool, saved_in: Option<PrivateFiles>) -> Self {
        let state = State {
            is_on,
            times_off: 0,
            users: 0,
        };
        Self {
            state: watch::Sender::new(state),
            saved_in,
            changing: Arc::default(),
        }
    }

    pub fn is_on(&self) -> bool {
        self.state.borrow().is_on
    }

    /// Which time of being on this is, if it is on. What was asked for in an earlier one, before
    /// the camera was turned off, no longer counts.
    pub fn period(&self) -> Option<u64> {
        let state = self.state.borrow();
        state.is_on.then_some(state.times_off)
    }

    /// None while it is off.
    pub fn try_use(&self) -> Option<InUse> {
        let taken = self.state.send_if_modified(|state| {
            state.users += usize::from(state.is_on);
            state.is_on
        });
        taken.then(|| InUse(self.state.clone()))
    }

    /// Waits until it is on.
    pub async fn on(&self) -> InUse {
        loop {
            self.wait_for(|state| state.is_on).await;
            if let Some(in_use) = self.try_use() {
                return in_use;
            }
        }
    }

    /// Waits until it is off.
    pub async fn off(&self) {
        self.wait_for(|state| !state.is_on).await;
    }

    async fn wait_for(&self, mut is_so: impl FnMut(&State) -> bool) {
        let mut state = self.state.subscribe();
        // The sender is right here, so this cannot fail.
        let _ = state.wait_for(|state| is_so(state)).await;
    }

    /// Turns the camera off or on, and saves that. Returns whether this changed anything, and
    /// whether it was saved. Turning off happens either way, and returns once nothing is in use
    /// any more. Turning on only happens if it can be saved. Must not be given up halfway.
    pub async fn turn(&self, on: bool) -> (bool, io::Result<()>) {
        let _one_at_a_time = self.changing.lock().await;
        self.change(on).await
    }

    /// Like `turn`, unless `may` says no once it is this change's turn. It then changes nothing.
    pub async fn turn_if(
        &self,
        on: bool,
        may: impl FnOnce() -> bool,
    ) -> Option<(bool, io::Result<()>)> {
        let _one_at_a_time = self.changing.lock().await;
        if !may() {
            return None;
        }
        Some(self.change(on).await)
    }

    /// Only for whoever holds `changing`.
    async fn change(&self, on: bool) -> (bool, io::Result<()>) {
        let changes = self.is_on() != on;
        // Off at once, without waiting for the disk.
        if !on {
            self.set(false);
        }
        let saved = self.save(on).await;
        let happens = !on || saved.is_ok();
        if on && happens {
            self.set(true);
        }
        if !on {
            self.wait_for(|state| state.users == 0).await;
        }
        (changes && happens, saved)
    }

    fn set(&self, on: bool) {
        self.state.send_modify(|state| {
            state.times_off += u64::from(state.is_on && !on);
            state.is_on = on;
        });
    }

    async fn save(&self, on: bool) -> io::Result<()> {
        let Some(files) = self.saved_in.clone() else {
            return Ok(());
        };
        let saved = spawn_blocking(move || {
            if on {
                // Back in place if it is not sure to be gone, as it stays off then.
                let removed = files.remove(OFF);
                removed.or_else(|error| files.write(OFF, b"").and(Err(error)))
            } else {
                files.write(OFF, b"")
            }
        });
        saved.await.map_err(io::Error::other).flatten()
    }
}

#[cfg(test)]
mod tests {
    use std::{
        fs,
        sync::atomic::{AtomicBool, Ordering},
        time::Duration,
    };

    use tempfile::TempDir;
    use tokio::time::{sleep, timeout};

    use super::*;

    fn open(data: &TempDir) -> Switch {
        Switch::open(data.path()).unwrap()
    }

    #[tokio::test]
    async fn it_is_on_until_turned_off_and_stays_so_through_restarts() {
        let data = TempDir::new().unwrap();
        let switch = open(&data);
        assert!(switch.is_on());
        for on in [false, true] {
            for changes in [true, false] {
                let (changed, saved) = switch.turn(on).await;
                saved.unwrap();
                assert_eq!(changed, changes);
            }
            assert_eq!(switch.is_on(), on);
            assert_eq!(open(&data).is_on(), on);
        }
    }

    #[tokio::test]
    async fn stays_off_if_it_cannot_tell_what_was_saved() {
        let data = TempDir::new().unwrap();
        // Reading a directory fails, also for root.
        fs::create_dir(data.path().join("camera-off")).unwrap();
        let switch = open(&data);
        assert!(!switch.is_on());
        // Nor can this be removed, so it does not turn on.
        switch.turn(true).await.1.unwrap_err();
        assert!(!switch.is_on());
    }

    #[tokio::test]
    async fn turns_off_also_if_that_cannot_be_saved() {
        let data = TempDir::new().unwrap();
        fs::create_dir(data.path().join("camera-off.new")).unwrap();
        let switch = open(&data);
        switch.turn(false).await.1.unwrap_err();
        assert!(!switch.is_on());
    }

    #[tokio::test]
    async fn turning_off_waits_for_whoever_still_uses_the_camera() {
        let data = TempDir::new().unwrap();
        let switch = open(&data);
        let in_use = switch.try_use().expect("it is on");
        let mut off = tokio::spawn({
            let switch = switch.clone();
            async move { switch.turn(false).await }
        });

        switch.off().await;
        assert!(switch.try_use().is_none(), "nobody starts now");
        let early = timeout(Duration::from_millis(100), &mut off).await;
        assert!(early.is_err(), "still in use");

        drop(in_use);
        off.await.unwrap().1.unwrap();
    }

    #[tokio::test]
    async fn one_who_may_no_longer_change_it_by_its_turn_changes_nothing() {
        let data = TempDir::new().unwrap();
        let switch = open(&data);
        let in_use = switch.try_use().expect("it is on");
        let off = tokio::spawn({
            let switch = switch.clone();
            async move { switch.turn(false).await }
        });
        switch.off().await;
        let may = Arc::new(AtomicBool::new(true));
        let on = tokio::spawn({
            let (switch, may) = (switch.clone(), Arc::clone(&may));
            async move {
                switch
                    .turn_if(true, move || may.load(Ordering::Relaxed))
                    .await
            }
        });
        // It waits for its turn.
        sleep(Duration::from_millis(100)).await;

        may.store(false, Ordering::Relaxed);
        drop(in_use);

        assert!(on.await.unwrap().is_none());
        off.await.unwrap().1.unwrap();
        assert!(!switch.is_on() && !open(&data).is_on());
    }

    #[tokio::test]
    async fn changes_that_come_together_leave_what_is_saved_as_it_is() {
        let data = TempDir::new().unwrap();
        let switch = open(&data);
        let changes: Vec<_> = (0..40)
            .map(|number| {
                let switch = switch.clone();
                tokio::spawn(async move { switch.turn(number % 3 == 0).await })
            })
            .collect();
        for change in changes {
            change.await.unwrap().1.unwrap();
        }
        assert_eq!(switch.is_on(), open(&data).is_on());
    }
}
