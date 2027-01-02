//! Turns what the detector sees into visits, and tells the phones when one starts.

use std::{io, time::Duration};

use tokio::{
    sync::watch,
    task::spawn_blocking,
    time::{Instant, sleep_until, timeout_at},
};

use super::{Cat, clips::Recorder, history::History, steady::MOST_MISSES};
use crate::{
    notifications::{Notification, Notifier},
    notify_command::summary,
    problem_log::write_line,
};

/// A visit starts once a cat has been on show without a break for this long,
const SHOWN_FOR: Duration = Duration::from_secs(3);
/// and for this many looks. A single glimpse stays on show for one look fewer, the one that saw it
/// and those that may miss it, so a visit needs a second sighting, however slow the looks are.
const LOOKS_TO_START: u32 = MOST_MISSES + 2;
/// A visit ends once no cat has been on show for this long.
const GONE_AFTER: Duration = Duration::from_secs(10 * 60);
/// How often a cat that stays is noted, so that a restart costs a visit at most this much of its
/// length. Each time writes to the disk.
const NOTED_EVERY: Duration = Duration::from_secs(60);

#[derive(Debug, PartialEq)]
enum Visit {
    Started,
    /// The cat is still on show.
    GoesOn,
    Ended,
}

/// Sends a notification for each visit in what `cats` hears, keeps the visit in `history`, has
/// `recorder` keep a clip of its start, if there is one, and logs when each starts and ends. A visit
/// that a restart cut short goes on. Returns once the sender of `cats` is gone and no visit goes on.
pub async fn announce(
    cats: watch::Receiver<Vec<Cat>>,
    notifier: Notifier,
    history: History,
    recorder: Option<Recorder>,
) {
    let cut_short = history.resume(GONE_AFTER);
    follow(cats, cut_short, |visit, since_the_cat| {
        match visit {
            Visit::Started => {
                let start = history.started();
                // By itself too, as it takes a while.
                if let Some(recorder) = recorder.clone() {
                    drop(tokio::spawn(async move { recorder.record(start).await }));
                }
                // By itself, so that slow sending does not hold up following the looks.
                drop(tokio::spawn(tell_phones(notifier.clone())));
            }
            Visit::GoesOn => history.seen(),
            Visit::Ended => {
                history.ended(since_the_cat);
                write_line(io::stdout(), "The cat's visit has ended.");
            }
        }
        // Nor the disk.
        let history = history.clone();
        drop(spawn_blocking(move || history.save()));
    })
    .await;
}

async fn tell_phones(notifier: Notifier) {
    let notification = Notification::new("Cat spotted", "Tap to watch.", false);
    let notification = notification.expect("short enough to be shown");
    let deliveries = notifier.send(&notification).await;
    let outcome = notifier
        .problem()
        .map_or_else(|| summary(&deliveries), str::to_owned);
    let line = format_args!("A cat has come to visit: {outcome}");
    write_line(io::stdout(), line);
}

/// Makes visits of looks. All times are since one moment, whichever it is.
#[derive(Default)]
pub(super) struct Visits {
    /// Since when a cat has been on show without a break before a visit, and for how many looks.
    on_show: Option<(Duration, u32)>,
    is_ongoing: bool,
    /// Since when no cat has been on show during a visit, if none is.
    gone_since: Option<Duration>,
}

impl Visits {
    /// Takes in whether a cat was on show after a look. Returns whether that starts a visit.
    pub fn look(&mut self, now: Duration, has_cat: bool) -> bool {
        if self.is_ongoing {
            self.gone_since = (!has_cat).then(|| self.gone_since.unwrap_or(now));
            return false;
        }
        let before = self.on_show.unwrap_or((now, 0));
        self.on_show = has_cat.then(|| (before.0, before.1 + 1));
        self.is_ongoing = self
            .on_show
            .is_some_and(|(since, looks)| looks >= LOOKS_TO_START && now - since >= SHOWN_FOR);
        self.is_ongoing
    }

    pub fn is_ongoing(&self) -> bool {
        self.is_ongoing
    }

    /// When the visit is over, unless a cat is seen before.
    fn over_at(&self) -> Option<Duration> {
        self.gone_since.map(|since| since + GONE_AFTER)
    }

    /// Ends the visit if it is over by now. Returns how long ago the cat was last on show.
    pub fn end_if_over(&mut self, now: Duration) -> Option<Duration> {
        let since = self.gone_since.filter(|since| *since + GONE_AFTER <= now)?;
        *self = Self::default();
        Some(now - since)
    }
}

/// Reports the visits in what `cats` hears after every look, until its sender is gone and a visit
/// that goes on then is over. With each
/// comes how long ago the cat was last on show. Starts with a visit that goes on if `cut_short` says
/// how long ago its cat was on show.
async fn follow(
    mut cats: watch::Receiver<Vec<Cat>>,
    cut_short: Option<Duration>,
    mut report: impl FnMut(Visit, Duration),
) {
    let began = Instant::now() - cut_short.unwrap_or_default();
    let mut visits = Visits {
        is_ongoing: cut_short.is_some(),
        gone_since: cut_short.map(|_| Duration::ZERO),
        ..Visits::default()
    };
    let mut noted = Duration::ZERO;
    loop {
        let look = match visits.over_at() {
            Some(over) => match timeout_at(began + over, cats.changed()).await {
                Ok(look) => look,
                Err(_) => {
                    if let Some(since_the_cat) = visits.end_if_over(began.elapsed()) {
                        report(Visit::Ended, since_the_cat);
                    }
                    continue;
                }
            },
            None => cats.changed().await,
        };
        if look.is_err() {
            break;
        }
        let has_cat = !cats.borrow_and_update().is_empty();
        let now = began.elapsed();
        if visits.look(now, has_cat) {
            noted = now;
            report(Visit::Started, Duration::ZERO);
        } else if visits.is_ongoing() && has_cat && now - noted >= NOTED_EVERY {
            noted = now;
            report(Visit::GoesOn, Duration::ZERO);
        }
    }
    // Nothing looks any more, as after the detector crashed, so the cat is not seen again.
    visits.look(began.elapsed(), false);
    if let Some(over) = visits.over_at() {
        sleep_until(began + over).await;
        if let Some(since_the_cat) = visits.end_if_over(began.elapsed()) {
            report(Visit::Ended, since_the_cat);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{sync::Arc, time::UNIX_EPOCH};

    use tempfile::TempDir;
    use tokio::{sync::mpsc, time::sleep};

    use super::*;
    use crate::{
        access::{Access, Clock, Moment},
        cats::{Sighting, clips, history::Recent, steady::Steady},
        switch::Switch,
        test_pattern::{self, CAT},
        viewers::Viewers,
    };

    const MINUTE: Duration = Duration::from_secs(60);
    /// At five looks a second, the fewest looks that start a visit and the most that do not.
    const ENOUGH: u32 = 16;
    const TOO_FEW: u32 = ENOUGH - 1;

    /// A detector's reports, and the starts and ends of visits that come of them.
    struct Home {
        looks: watch::Sender<Vec<Cat>>,
        visits: mpsc::UnboundedReceiver<Visit>,
    }

    impl Home {
        fn new() -> Self {
            let (looks, cats) = watch::channel(vec![]);
            let (report, visits) = mpsc::unbounded_channel();
            tokio::spawn(follow(cats, None, move |visit, _| {
                if visit != Visit::GoesOn {
                    let _ = report.send(visit);
                }
            }));
            Self { looks, visits }
        }

        async fn look(&self, times: u32, cats: &[Cat]) {
            for _ in 0..times {
                self.looks.send(cats.to_vec()).expect("still followed");
                sleep(Duration::from_millis(200)).await;
            }
        }

        async fn sees_a_cat(&self, times: u32) {
            self.look(times, &[CAT]).await;
        }

        async fn sees_none(&self) {
            self.look(1, &[]).await;
        }

        /// What has happened since the last time.
        fn visits(&mut self) -> Vec<Visit> {
            std::iter::from_fn(|| self.visits.try_recv().ok()).collect()
        }
    }

    /// The first of the looks at this pace, all with a cat on show, that starts a visit.
    fn starts_at(every: Duration) -> u32 {
        let mut visits = Visits::default();
        (1..100)
            .find(|look| visits.look(every * (look - 1), true))
            .expect("a visit")
    }

    #[test]
    fn a_slow_detector_starts_a_visit_at_its_sixth_look() {
        assert_eq!(starts_at(Duration::from_secs(1)), 6);
    }

    #[test]
    fn a_fast_detector_starts_a_visit_only_after_three_seconds() {
        assert_eq!(starts_at(Duration::from_millis(200)), ENOUGH);
    }

    #[test]
    fn a_single_glimpse_starts_no_visit_at_a_slow_pace() {
        let mut boxes = Steady::default();
        let mut visits = Visits::default();
        let glimpse = Sighting {
            cat: CAT,
            score: 0.9,
        };
        for second in 0..20 {
            let seen = [glimpse];
            let seen = if second == 0 { &seen[..] } else { &[] };
            boxes.update(seen, 0.3, 0.1);
            let has_cat = !boxes.cats().is_empty();
            assert!(!visits.look(Duration::from_secs(second), has_cat));
        }
    }

    #[tokio::test(start_paused = true)]
    async fn a_glimpse_starts_no_visit() {
        let mut home = Home::new();
        home.sees_a_cat(TOO_FEW).await;
        home.sees_none().await;
        home.sees_a_cat(TOO_FEW).await;
        assert_eq!(home.visits(), []);
    }

    #[tokio::test(start_paused = true)]
    async fn a_cat_that_stays_makes_one_visit() {
        let mut home = Home::new();
        home.sees_a_cat(ENOUGH).await;
        assert_eq!(home.visits(), [Visit::Started]);
        home.sees_a_cat(1000).await;
        // Also without a further look, it counts as still there.
        sleep(60 * MINUTE).await;
        assert_eq!(home.visits(), []);
    }

    #[tokio::test(start_paused = true)]
    async fn a_visit_ends_once_no_cat_has_been_seen_for_ten_minutes() {
        let mut home = Home::new();
        home.sees_a_cat(ENOUGH).await;
        home.sees_none().await;
        sleep(10 * MINUTE - Duration::from_secs(1)).await;
        home.sees_a_cat(ENOUGH).await;
        assert_eq!(home.visits(), [Visit::Started], "it is the same visit");
        // The detector goes on looking, five times a second.
        home.look(2990, &[]).await;
        assert_eq!(home.visits(), []);
        home.look(20, &[]).await;
        assert_eq!(home.visits(), [Visit::Ended]);
        home.sees_a_cat(ENOUGH).await;
        assert_eq!(home.visits(), [Visit::Started]);
    }

    #[tokio::test(start_paused = true)]
    async fn a_glimpse_is_enough_for_a_visit_to_go_on() {
        let mut home = Home::new();
        home.sees_a_cat(ENOUGH).await;
        home.sees_none().await;
        sleep(6 * MINUTE).await;
        home.sees_a_cat(1).await;
        home.sees_none().await;
        sleep(6 * MINUTE).await;
        assert_eq!(home.visits(), [Visit::Started]);
        sleep(4 * MINUTE).await;
        assert_eq!(home.visits(), [Visit::Ended]);
    }

    #[tokio::test(start_paused = true)]
    async fn a_visit_is_kept_until_the_cat_was_last_on_show() {
        let data = TempDir::new().unwrap();
        // Both clocks run with the paused time.
        let began = Moment::now();
        let paused = Instant::now();
        let clock: Clock = Arc::new(move || {
            let mut now = began;
            now += paused.elapsed();
            now
        });
        let origin = "http://localhost:8080".parse().unwrap();
        let access = Access::open(data.path(), &origin, clock.clone()).unwrap();
        let notifier = Notifier::open(data.path(), access);
        let history = History::open(data.path(), clock.clone());
        let (looks, cats) = watch::channel(vec![]);
        tokio::spawn(announce(cats, notifier, history.clone(), None));
        let look = async |cats: &[Cat]| {
            looks.send(cats.to_vec()).expect("still followed");
            sleep(Duration::from_millis(200)).await;
        };

        for _ in 0..ENOUGH {
            look(&[CAT]).await;
        }
        let since_epoch = began.date.duration_since(UNIX_EPOCH).unwrap();
        let second = |time: Duration| (since_epoch + time).as_secs();
        let start = second(Duration::from_secs(3));
        let ongoing = Recent {
            start,
            end: None,
            is_ongoing: true,
        };
        assert_eq!(history.recent(), [ongoing]);

        sleep(3 * MINUTE).await;
        let gone = paused.elapsed();
        look(&[]).await;
        sleep(11 * MINUTE).await;
        let over = Recent {
            start,
            end: Some(second(gone)),
            is_ongoing: false,
        };
        assert_eq!(history.recent(), [over]);
        // Saved on another thread.
        let mut saved = vec![];
        while saved
            .first()
            .is_none_or(|visit: &Recent| visit.end == Some(start))
        {
            tokio::task::yield_now().await;
            saved = History::open(data.path(), clock.clone()).recent();
        }
        assert_eq!(saved[0].end, Some(second(gone)));
    }

    #[tokio::test(start_paused = true)]
    async fn a_visit_that_a_restart_cuts_short_keeps_its_length() {
        let data = TempDir::new().unwrap();
        let began = Moment::now();
        let paused = Instant::now();
        let clock: Clock = Arc::new(move || {
            let mut now = began;
            now += paused.elapsed();
            now
        });
        let origin = "http://localhost:8080".parse().unwrap();
        let access = Access::open(data.path(), &origin, clock.clone()).unwrap();
        let notifier = Notifier::open(data.path(), access);
        let history = History::open(data.path(), clock.clone());
        let (looks, cats) = watch::channel(vec![]);
        tokio::spawn(announce(cats, notifier, history.clone(), None));
        // Five minutes, and then the cat is gone, but not for long enough to end the visit.
        for _ in 0..5 * 60 * 5 {
            looks.send(vec![CAT]).unwrap();
            sleep(Duration::from_millis(200)).await;
        }
        looks.send(vec![]).unwrap();
        sleep(5 * MINUTE).await;
        assert!(history.recent()[0].is_ongoing);

        history.save();
        let cut_short = &History::open(data.path(), clock).recent()[0];
        let length = cut_short.end.expect("a known end") - cut_short.start;
        assert!((4 * 60..=5 * 60).contains(&length), "{length} s");
    }

    #[tokio::test(start_paused = true)]
    async fn a_visit_goes_on_after_a_restart_and_ends_when_the_cat_has_gone() {
        for cat_is_still_there in [true, false] {
            let data = TempDir::new().unwrap();
            let began = Moment::now();
            let paused = Instant::now();
            let clock: Clock = Arc::new(move || {
                let mut now = began;
                now += paused.elapsed();
                now
            });
            let origin = "http://localhost:8080".parse().unwrap();
            let access = Access::open(data.path(), &origin, clock.clone()).unwrap();
            let notifier = Notifier::open(data.path(), access);
            let before = History::open(data.path(), clock.clone());
            let start = before.started();
            sleep(5 * MINUTE).await;
            before.seen();
            let mut end = start + 5 * 60;
            before.save();
            sleep(2 * MINUTE).await;

            let history = History::open(data.path(), clock);
            let (looks, cats) = watch::channel(vec![]);
            tokio::spawn(announce(cats, notifier, history.clone(), None));
            looks.send(vec![]).unwrap();
            sleep(MINUTE).await;
            if cat_is_still_there {
                for _ in 0..20 {
                    looks.send(vec![CAT]).unwrap();
                    sleep(Duration::from_millis(200)).await;
                }
                looks.send(vec![]).unwrap();
                end = start + 8 * 60 + 4;
            }
            sleep(6 * MINUTE).await;
            assert!(history.recent()[0].is_ongoing, "not gone for 10 minutes");
            sleep(5 * MINUTE).await;
            let visits = history.recent();
            assert_eq!(visits.len(), 1, "it is the same visit");
            assert_eq!(visits[0].start, start);
            let ended = visits[0].end.expect("it is over");
            assert!(ended.abs_diff(end) <= 1, "{ended} instead of {end}");
        }
    }

    #[tokio::test(start_paused = true)]
    async fn a_visit_that_starts_gets_a_clip_named_after_its_start() {
        let data = TempDir::new().unwrap();
        let clock: Clock = Arc::new(Moment::now);
        let origin = "http://localhost:8080".parse().unwrap();
        let access = Access::open(data.path(), &origin, clock.clone()).unwrap();
        let notifier = Notifier::open(data.path(), access);
        let history = History::open(data.path(), clock);
        let camera = Arc::new(test_pattern::start(Switch::default()));
        let (looks, cats) = watch::channel(vec![]);
        let address = "127.0.0.1:0".parse().unwrap();
        let viewers = Viewers::bind(address, camera.clone(), cats.clone());
        let recorder = Recorder::new(camera, viewers.await.unwrap(), data.path());
        tokio::spawn(announce(cats, notifier, history.clone(), Some(recorder)));

        for _ in 0..ENOUGH {
            looks.send(vec![CAT]).unwrap();
            sleep(Duration::from_millis(200)).await;
        }
        let start = history.recent()[0].start;
        assert!(!clips::exists(data.path(), start), "it takes 10 seconds");
        sleep(Duration::from_secs(11)).await;
        assert!(clips::exists(data.path(), start));
    }
}
