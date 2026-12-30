//! Turns what the detector sees into visits, and tells the phones when one starts.

use std::{io, time::Duration};

use tokio::{
    sync::watch,
    time::{Instant, timeout_at},
};

use super::Cat;
use crate::{
    notifications::{Notification, Notifier},
    notify_command::summary,
    problem_log::write_line,
};

/// How many looks in a row must have a cat on show before a visit starts. A single glimpse stays
/// on show for fewer.
const LOOKS_TO_START: u32 = 8;
/// A visit ends once no cat has been on show for this long.
const GONE_AFTER: Duration = Duration::from_secs(10 * 60);

#[derive(Debug, PartialEq)]
enum Visit {
    Started,
    Ended,
}

/// Sends a notification for each visit in what `cats` hears, and logs when each starts and ends.
/// Goes on until the sender of `cats` is gone.
pub async fn announce(cats: watch::Receiver<Vec<Cat>>, notifier: Notifier) {
    follow(cats, |visit| match visit {
        // By itself, so that slow sending does not hold up following the looks.
        Visit::Started => drop(tokio::spawn(tell_phones(notifier.clone()))),
        Visit::Ended => write_line(io::stdout(), "The cat's visit has ended."),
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

/// Reports the visits in what `cats` hears after every look, until its sender is gone.
async fn follow(mut cats: watch::Receiver<Vec<Cat>>, mut report: impl FnMut(Visit)) {
    loop {
        let mut looks_with_a_cat = 0;
        while looks_with_a_cat < LOOKS_TO_START {
            if cats.changed().await.is_err() {
                return;
            }
            let is_empty = cats.borrow_and_update().is_empty();
            looks_with_a_cat = if is_empty { 0 } else { looks_with_a_cat + 1 };
        }
        report(Visit::Started);
        // When the visit ends, unless a cat is seen again. There is no end while one is on show.
        let mut end = None;
        loop {
            let look = match end {
                Some(end) => match timeout_at(end, cats.changed()).await {
                    Ok(look) => look,
                    Err(_) => break,
                },
                None => cats.changed().await,
            };
            if look.is_err() {
                return;
            }
            end = if cats.borrow_and_update().is_empty() {
                end.or_else(|| Some(Instant::now() + GONE_AFTER))
            } else {
                None
            };
        }
        report(Visit::Ended);
    }
}

#[cfg(test)]
mod tests {
    use tokio::{sync::mpsc, time::sleep};

    use super::*;
    use crate::test_pattern::CAT;

    const MINUTE: Duration = Duration::from_secs(60);

    /// A detector's reports, and the visits that come of them.
    struct Home {
        looks: watch::Sender<Vec<Cat>>,
        visits: mpsc::UnboundedReceiver<Visit>,
    }

    impl Home {
        fn new() -> Self {
            let (looks, cats) = watch::channel(vec![]);
            let (report, visits) = mpsc::unbounded_channel();
            tokio::spawn(follow(cats, move |visit| {
                let _ = report.send(visit);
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

    #[tokio::test(start_paused = true)]
    async fn a_glimpse_starts_no_visit() {
        let mut home = Home::new();
        home.sees_a_cat(7).await;
        home.sees_none().await;
        home.sees_a_cat(7).await;
        assert_eq!(home.visits(), []);
    }

    #[tokio::test(start_paused = true)]
    async fn a_cat_that_stays_makes_one_visit() {
        let mut home = Home::new();
        home.sees_a_cat(8).await;
        assert_eq!(home.visits(), [Visit::Started]);
        home.sees_a_cat(1000).await;
        // Also without a further look, it counts as still there.
        sleep(60 * MINUTE).await;
        assert_eq!(home.visits(), []);
    }

    #[tokio::test(start_paused = true)]
    async fn a_visit_ends_once_no_cat_has_been_seen_for_ten_minutes() {
        let mut home = Home::new();
        home.sees_a_cat(8).await;
        home.sees_none().await;
        sleep(10 * MINUTE - Duration::from_secs(1)).await;
        home.sees_a_cat(8).await;
        assert_eq!(home.visits(), [Visit::Started], "it is the same visit");
        // The detector goes on looking, five times a second.
        home.look(2990, &[]).await;
        assert_eq!(home.visits(), []);
        home.look(20, &[]).await;
        assert_eq!(home.visits(), [Visit::Ended]);
        home.sees_a_cat(8).await;
        assert_eq!(home.visits(), [Visit::Started]);
    }

    #[tokio::test(start_paused = true)]
    async fn a_glimpse_is_enough_for_a_visit_to_go_on() {
        let mut home = Home::new();
        home.sees_a_cat(8).await;
        home.sees_none().await;
        sleep(6 * MINUTE).await;
        home.sees_a_cat(1).await;
        home.sees_none().await;
        sleep(6 * MINUTE).await;
        assert_eq!(home.visits(), [Visit::Started]);
        sleep(4 * MINUTE).await;
        assert_eq!(home.visits(), [Visit::Ended]);
    }
}
