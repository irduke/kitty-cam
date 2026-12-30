use std::{
    collections::HashMap,
    io,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering::SeqCst},
    },
    time::Duration,
};

use kittycam::router_ports::{HomeRouter, Protocol, guard};
use tokio::time::{Instant, sleep};

const SECOND: Duration = Duration::from_secs(1);
const HOUR: Duration = Duration::from_secs(60 * 60);

/// A router that forgets a port when its lease ends, as real ones do.
#[derive(Clone, Default)]
struct FakeRouter {
    leases: Arc<Mutex<HashMap<(bool, u16), Instant>>>,
    broken: Arc<AtomicBool>,
    requests: Arc<Mutex<usize>>,
}

impl FakeRouter {
    fn is_open(&self) -> [bool; 2] {
        let leases = self.leases.lock().unwrap();
        [true, false].map(|tcp| {
            leases
                .get(&(tcp, 443))
                .is_some_and(|end| *end > Instant::now())
        })
    }

    fn check(&self) -> io::Result<()> {
        *self.requests.lock().unwrap() += 1;
        match self.broken.load(SeqCst) {
            true => Err(io::Error::other("the router does not answer")),
            false => Ok(()),
        }
    }
}

impl HomeRouter for FakeRouter {
    async fn open(&self, protocol: Protocol, port: u16, lease: Duration) -> io::Result<()> {
        self.check()?;
        let key = (protocol == Protocol::Tcp, port);
        self.leases
            .lock()
            .unwrap()
            .insert(key, Instant::now() + lease);
        Ok(())
    }

    async fn close(&self, protocol: Protocol, port: u16) -> io::Result<()> {
        self.check()?;
        self.leases
            .lock()
            .unwrap()
            .remove(&(protocol == Protocol::Tcp, port));
        Ok(())
    }
}

fn start(wanted: bool) -> (FakeRouter, Arc<AtomicBool>) {
    let router = FakeRouter::default();
    let wanted = Arc::new(AtomicBool::new(wanted));
    let asked = Arc::clone(&wanted);
    tokio::spawn(guard(router.clone(), 443, move || asked.load(SeqCst)));
    (router, wanted)
}

#[tokio::test(start_paused = true)]
async fn ports_stay_closed_until_wanted() {
    let (router, wanted) = start(false);
    sleep(HOUR).await;
    assert_eq!(router.is_open(), [false, false]);
    wanted.store(true, SeqCst);
    sleep(SECOND * 2).await;
    assert_eq!(router.is_open(), [true, true]);
}

#[tokio::test(start_paused = true)]
async fn ports_close_when_no_longer_wanted() {
    let (router, wanted) = start(true);
    sleep(SECOND * 2).await;
    assert_eq!(router.is_open(), [true, true]);
    wanted.store(false, SeqCst);
    sleep(SECOND * 2).await;
    assert_eq!(router.is_open(), [false, false]);
}

#[tokio::test(start_paused = true)]
async fn ports_left_open_by_a_crash_are_closed() {
    let router = FakeRouter::default();
    for protocol in [Protocol::Tcp, Protocol::Udp] {
        router.open(protocol, 443, HOUR * 24).await.unwrap();
    }
    tokio::spawn(guard(router.clone(), 443, || false));
    sleep(SECOND * 2).await;
    assert_eq!(router.is_open(), [false, false]);
}

#[tokio::test(start_paused = true)]
async fn leases_are_short_and_renewed_without_bothering_the_router() {
    let (router, _wanted) = start(true);
    sleep(SECOND * 2).await;
    for _ in 0..24 * 60 {
        sleep(SECOND * 60).await;
        assert_eq!(router.is_open(), [true, true]);
    }
    let longest = *router.leases.lock().unwrap().values().max().unwrap();
    assert!(
        longest <= Instant::now() + HOUR,
        "a dead server is not left open for long"
    );
    assert!(*router.requests.lock().unwrap() < 700);
}

#[tokio::test(start_paused = true)]
async fn ports_open_again_soon_after_the_router_forgets_them() {
    let (router, _wanted) = start(true);
    sleep(SECOND * 2).await;
    router.leases.lock().unwrap().clear();
    sleep(SECOND * 60 * 5).await;
    assert_eq!(router.is_open(), [true, true]);
}

#[tokio::test(start_paused = true)]
async fn a_closed_port_needs_no_more_requests() {
    let (router, _wanted) = start(false);
    sleep(HOUR * 24).await;
    assert_eq!(*router.requests.lock().unwrap(), 2);
}

#[tokio::test(start_paused = true)]
async fn a_failing_router_is_tried_again() {
    let (router, wanted) = start(false);
    router.broken.store(true, SeqCst);
    wanted.store(true, SeqCst);
    sleep(HOUR).await;
    assert!(
        *router.requests.lock().unwrap() < 200,
        "without flooding it"
    );
    router.broken.store(false, SeqCst);
    sleep(SECOND * 61).await;
    assert_eq!(router.is_open(), [true, true]);

    router.broken.store(true, SeqCst);
    wanted.store(false, SeqCst);
    sleep(SECOND * 5).await;
    router.broken.store(false, SeqCst);
    sleep(SECOND * 61).await;
    assert_eq!(router.is_open(), [false, false], "closing is retried too");
}
