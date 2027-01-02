//! Sends the camera's video to everyone watching, over WebRTC.

mod addresses;
mod audience;
#[cfg(test)]
mod away_from_home;
mod socket;
#[cfg(test)]
mod testing;
mod viewer;

use std::{
    future::pending,
    io,
    net::{IpAddr, SocketAddr},
    ops::ControlFlow,
    sync::Arc,
    time::{Duration, Instant, SystemTime},
};

use str0m::net::Transmit;
use tokio::{
    sync::{broadcast::error::RecvError, mpsc, oneshot, watch},
    time::{self, sleep_until},
};

use self::{audience::Audience, socket::Socket, viewer::Viewer};
use crate::{
    camera::{Camera, Frame},
    cats::Cat,
    pass::Pass,
    quality::Quality,
    switch::Switch,
};

const MAX_WAITING_TO_JOIN: usize = 8;

/// The offer is not valid SDP, does not accept H.264 video, or holds more than one video and one
/// section for data channels.
#[derive(Debug, PartialEq, Eq)]
pub struct UnusableOffer;

/// Why a phone may not watch.
#[derive(Debug, PartialEq, Eq)]
pub enum CannotWatch {
    UnusableOffer,
    NotAllowed,
    NoRoom,
    /// The camera is turned off.
    Off,
    CameraStopped,
}

impl From<UnusableOffer> for CannotWatch {
    fn from(UnusableOffer: UnusableOffer) -> Self {
        Self::UnusableOffer
    }
}

/// Everyone watching, sharing one UDP port. Nobody watches while the camera's switch is off. Clones
/// refer to the same viewers.
#[derive(Clone)]
pub struct Viewers {
    address: SocketAddr,
    public_ip: watch::Sender<Option<IpAddr>>,
    joining: mpsc::Sender<Newcomer>,
    /// The camera films until then, whether anyone watches or not, unless it is turned off after
    /// the switch's period in which that was asked.
    film_until: watch::Sender<(time::Instant, u64)>,
    /// How many `Recording`s there are, which the camera films for too.
    recordings: watch::Sender<usize>,
    /// The camera's.
    switch: Switch,
}

/// Keeps the camera filming the high quality, for a clip, until it is dropped.
pub struct Recording(watch::Sender<usize>);

impl Drop for Recording {
    fn drop(&mut self) {
        self.0.send_modify(|recordings| *recordings -= 1);
    }
}

struct Newcomer {
    viewer: Viewer,
    quality: Quality,
    pass: Pass,
    decision: oneshot::Sender<Result<(), CannotWatch>>,
}

impl Viewers {
    /// Starts serving `camera` on the UDP address `addr`. Phones that ask for it also get each new
    /// value of `cats`, for as long as there are any.
    pub async fn bind(
        addr: SocketAddr,
        camera: Arc<dyn Camera>,
        cats: watch::Receiver<Vec<Cat>>,
    ) -> io::Result<Self> {
        let socket = Socket::bind(addr).await?;
        let address = socket.address();
        let (joining, newcomers) = mpsc::channel(MAX_WAITING_TO_JOIN);
        let (film_until, filming) = watch::channel((time::Instant::now(), 0));
        let recordings = watch::Sender::new(0);
        let recording = recordings.subscribe();
        let switch = camera.switch();
        tokio::spawn(serve(socket, camera, cats, newcomers, filming, recording));
        Ok(Self {
            address,
            public_ip: watch::Sender::default(),
            joining,
            film_until,
            recordings,
            switch,
        })
    }

    /// The switch that turns the camera off and on.
    pub fn switch(&self) -> &Switch {
        &self.switch
    }

    /// Sets the address that phones away from home can reach, which the router passes on to this
    /// port. Later answers offer it alongside the local ones.
    pub fn set_public_ip(&self, ip: IpAddr) {
        self.public_ip.send_replace(Some(ip));
    }

    /// Waits until nobody can watch any more, because the camera has stopped or something broke.
    pub async fn stopped(&self) {
        self.joining.closed().await;
    }

    /// Adds a viewer from its SDP offer, and returns the SDP answer. The video keeps its quality,
    /// and ends when the pass does.
    pub async fn watch(
        &self,
        offer: &str,
        quality: Quality,
        pass: Pass,
    ) -> Result<String, CannotWatch> {
        if !self.switch.is_on() {
            return Err(CannotWatch::Off);
        }
        let mut addresses = addresses::reachable(self.address);
        let public_ip = *self.public_ip.borrow();
        addresses.extend(public_ip.map(|ip| SocketAddr::new(ip, self.address.port())));
        let (viewer, answer) = Viewer::from_offer(offer, &addresses, Instant::now())?;
        let (decision, decided) = oneshot::channel();
        let newcomer = Newcomer {
            viewer,
            quality,
            pass,
            decision,
        };
        let sent = self.joining.send(newcomer).await;
        sent.map_err(|_| CannotWatch::CameraStopped)?;
        decided.await.map_err(|_| CannotWatch::CameraStopped)??;
        Ok(answer)
    }

    /// Has the camera film the high quality until what it returns is dropped, without showing it
    /// to anyone new. It neither shortens nor extends what `film` asked for.
    pub fn record(&self) -> Recording {
        self.recordings.send_modify(|recordings| *recordings += 1);
        Recording(self.recordings.clone())
    }

    /// Films the high quality for `duration` from now, in place of any time still left, without
    /// showing it to anyone new.
    pub async fn film(&self, duration: Duration) -> Result<(), CannotWatch> {
        let period = self.switch.period().ok_or(CannotWatch::Off)?;
        let until = time::Instant::now() + duration;
        let sent = self.film_until.send((until, period));
        sent.map_err(|_| CannotWatch::CameraStopped)
    }
}

/// Runs until the camera stops or every `Viewers` is dropped.
async fn serve(
    mut socket: Socket,
    camera: Arc<dyn Camera>,
    mut cats: watch::Receiver<Vec<Cat>>,
    mut newcomers: mpsc::Receiver<Newcomer>,
    mut film_until: watch::Receiver<(time::Instant, u64)>,
    mut recordings: watch::Receiver<usize>,
) {
    let mut high = camera.watch(Quality::High);
    let mut low = camera.watch(Quality::Low);
    let mut audience = Audience::default();
    let switch = camera.switch();
    // Held while viewers may be let in. Turning off waits until it is let go of.
    let mut in_use = None;

    loop {
        let period = switch.period();
        if period.is_none() {
            audience.hang_up_all();
            send(&socket, audience.advance(Instant::now())).await;
        } else if in_use.is_none() {
            in_use = switch.try_use();
        }
        let (until, asked_in) = *film_until.borrow_and_update();
        let is_due = period == Some(asked_in) && time::Instant::now() < until;
        let filming = is_due.then_some(until);
        let recording = period.is_some() && *recordings.borrow_and_update() > 0;
        for quality in [Quality::High, Quality::Low] {
            let asked_for = quality == Quality::High && (filming.is_some() || recording);
            camera.set_watched(quality, asked_for || audience.watches(quality));
        }
        // Only now that everybody has gone and the camera has been told.
        if period.is_none() {
            in_use = None;
        }
        tokio::select! {
            // In this order, so that nobody joins once the camera has stopped, and everybody
            // has joined before their first packet is read.
            biased;
            () = flipped(&switch, period.is_some()) => {}
            frame = high.recv() => match show(&mut audience, Quality::High, frame) {
                ControlFlow::Continue(()) => {}
                ControlFlow::Break(()) => return,
            },
            frame = low.recv() => match show(&mut audience, Quality::Low, frame) {
                ControlFlow::Continue(()) => {}
                ControlFlow::Break(()) => return,
            },
            newcomer = newcomers.recv() => match newcomer {
                Some(Newcomer { viewer, quality, pass, decision }) => {
                    if in_use.is_none() {
                        in_use = switch.try_use();
                    }
                    let admitted = if in_use.is_some() && switch.is_on() {
                        audience.admit(viewer, quality, pass, Instant::now())
                    } else {
                        Err(CannotWatch::Off)
                    };
                    // Whoever asked may have given up. The viewer then never connects.
                    let _ = decision.send(admitted);
                }
                None => return,
            },
            // Once nothing looks for cats any more, this fails and the others are waited for.
            Ok(()) = cats.changed() => audience.show_cats(&cats.borrow_and_update()),
            Ok((from, packet)) = socket.receive() => audience.receive(from, packet, Instant::now()),
            Ok(()) = film_until.changed() => {}
            Ok(()) = recordings.changed() => {}
            () = reach(filming) => {}
            () = reach(audience.wake_at().map(Into::into)) => {}
        }

        send(&socket, audience.advance(Instant::now())).await;
    }
}

async fn send(socket: &Socket, packets: Vec<Transmit>) {
    for packet in packets {
        // An unsendable packet is as good as lost, which video over UDP allows for.
        let _ = socket.send(&packet.contents, packet.destination).await;
    }
}

/// Waits until `switch` is no longer as it was.
async fn flipped(switch: &Switch, was_on: bool) {
    if was_on {
        switch.off().await;
    } else {
        drop(switch.on().await);
    }
}

/// Shows what came from one of the camera's feeds, and breaks once the camera has stopped.
fn show(
    audience: &mut Audience,
    quality: Quality,
    frame: Result<Frame, RecvError>,
) -> ControlFlow<()> {
    match frame {
        Ok(frame) => audience.show(quality, &frame, Instant::now(), SystemTime::now()),
        Err(RecvError::Lagged(_)) => audience.skip_to_keyframe(quality),
        Err(RecvError::Closed) => return ControlFlow::Break(()),
    }
    ControlFlow::Continue(())
}

/// Waits until `time`, or forever if there is none.
async fn reach(time: Option<time::Instant>) {
    match time {
        Some(time) => sleep_until(time).await,
        None => pending().await,
    }
}

#[cfg(test)]
mod tests {
    use std::{
        net::IpAddr,
        sync::atomic::{AtomicUsize, Ordering},
    };

    use tokio::{
        net::UdpSocket,
        sync::broadcast::{self, error::TryRecvError},
        time::{sleep, timeout},
    };

    use super::*;
    use crate::{
        switch::Switch,
        test_pattern,
        viewers::testing::{Phone, change, keyframe},
    };

    /// A camera that films only what the test sends, and stops when the test drops its sender.
    struct FakeCamera {
        film: broadcast::WeakSender<Frame>,
        low_film: broadcast::Sender<Frame>,
        watched: watch::Sender<Watched>,
        /// How often it was told whether a quality is watched.
        times_told: Arc<AtomicUsize>,
        switch: Switch,
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    struct Watched {
        high: bool,
        low: bool,
    }

    const MINUTE: Duration = Duration::from_secs(60);

    const NOTHING: Watched = Watched {
        high: false,
        low: false,
    };
    const HIGH: Watched = Watched {
        high: true,
        low: false,
    };
    const LOW: Watched = Watched {
        high: false,
        low: true,
    };
    const BOTH: Watched = Watched {
        high: true,
        low: true,
    };

    impl FakeCamera {
        fn new(film: &broadcast::Sender<Frame>) -> Self {
            Self {
                film: film.downgrade(),
                low_film: broadcast::Sender::new(2),
                watched: watch::Sender::new(BOTH),
                times_told: Arc::default(),
                switch: Switch::default(),
            }
        }
    }

    impl Camera for FakeCamera {
        fn watch(&self, quality: Quality) -> broadcast::Receiver<Frame> {
            match quality {
                Quality::High => {
                    let film = self.film.upgrade().expect("the test is still filming");
                    film.subscribe()
                }
                Quality::Low => self.low_film.subscribe(),
            }
        }

        fn switch(&self) -> Switch {
            self.switch.clone()
        }

        fn set_watched(&self, quality: Quality, watched: bool) {
            self.times_told.fetch_add(1, Ordering::Relaxed);
            self.watched.send_modify(|feeds| match quality {
                Quality::High => feeds.high = watched,
                Quality::Low => feeds.low = watched,
            });
        }
    }

    /// A phone watching over a real network connection.
    struct Watching {
        phone: Phone,
        socket: UdpSocket,
    }

    impl Watching {
        async fn start(viewers: &Viewers) -> Self {
            Self::start_with(viewers, Pass::new()).await
        }

        async fn start_with(viewers: &Viewers, pass: Pass) -> Self {
            Self::start_in(viewers, Quality::High, pass).await
        }

        async fn start_in(viewers: &Viewers, quality: Quality, pass: Pass) -> Self {
            Self::start_at(viewers, viewers.address.ip(), quality, pass).await
        }

        async fn start_at(viewers: &Viewers, ip: IpAddr, quality: Quality, pass: Pass) -> Self {
            let socket = UdpSocket::bind((ip, 0)).await.unwrap();
            let address = socket.local_addr().unwrap();
            let call = Phone::new(address, Instant::now());
            Self::join(viewers, socket, call, quality, pass).await
        }

        async fn start_with_boxes(viewers: &Viewers) -> Self {
            let socket = UdpSocket::bind("127.0.0.1:0").await.unwrap();
            let call = Phone::with_boxes(socket.local_addr().unwrap(), Instant::now());
            Self::join(viewers, socket, call, Quality::High, Pass::new()).await
        }

        async fn join(
            viewers: &Viewers,
            socket: UdpSocket,
            (mut phone, offer): (Phone, String),
            quality: Quality,
            pass: Pass,
        ) -> Self {
            let answer = viewers.watch(&offer, quality, pass).await;
            phone.accept(&answer.unwrap());
            Self { phone, socket }
        }

        async fn until(&mut self, done: impl Fn(&Phone) -> bool) {
            timeout(Duration::from_secs(5), self.keep_going(done))
                .await
                .expect("the phone gets what it is waiting for");
        }

        async fn keep_going(&mut self, done: impl Fn(&Phone) -> bool) {
            let mut buffer = [0; 2000];
            while !done(&self.phone) {
                for packet in self.phone.outbox.split_off(0) {
                    let sent = self.socket.send_to(&packet.contents, packet.destination);
                    sent.await.unwrap();
                }
                tokio::select! {
                    received = self.socket.recv_from(&mut buffer) => {
                        let (length, from) = received.unwrap();
                        self.phone.receive(from, &buffer[..length], Instant::now());
                    }
                    () = sleep(Duration::from_millis(5)) => {
                        self.phone.advance(Instant::now());
                    }
                }
            }
        }
    }

    async fn serve(camera: impl Camera) -> Viewers {
        serve_with(camera, watch::channel(vec![]).1).await
    }

    async fn serve_with(camera: impl Camera, cats: watch::Receiver<Vec<Cat>>) -> Viewers {
        let address = "127.0.0.1:0".parse().unwrap();
        let viewers = Viewers::bind(address, Arc::new(camera), cats).await;
        viewers.unwrap()
    }

    #[tokio::test]
    async fn every_phone_gets_the_pictures_exactly_as_filmed_in_its_own_quality() {
        let camera = test_pattern::start(Switch::default());
        let mut high_film = camera.watch(Quality::High);
        let mut low_film = camera.watch(Quality::Low);
        let viewers = serve(camera).await;
        let mut one = Watching::start(&viewers).await;
        let mut two = Watching::start(&viewers).await;
        let mut small = Watching::start_in(&viewers, Quality::Low, Pass::new()).await;

        let enough = |phone: &Phone| phone.pictures.len() >= 20;
        tokio::join!(one.until(enough), two.until(enough), small.until(enough));

        let (high, low) = (filmed(&mut high_film), filmed(&mut low_film));
        assert!(!high.contains(&low[0]), "the clips differ");
        for (phone, filmed) in [(one.phone, &high), (two.phone, &high), (small.phone, &low)] {
            assert!(phone.pictures[0].is_keyframe());
            let seen: Vec<_> = phone.pictures.iter().map(|p| nal_units(&p.data)).collect();
            assert!(filmed.windows(seen.len()).any(|frames| frames == seen));
        }
    }

    /// Everything filmed so far, except the oldest frames, which may be gone.
    fn filmed(frames: &mut broadcast::Receiver<Frame>) -> Vec<Vec<Vec<u8>>> {
        std::iter::repeat_with(|| frames.try_recv())
            .take_while(|frame| *frame != Err(TryRecvError::Empty))
            .filter_map(Result::ok)
            .map(|frame| nal_units(&frame.data))
            .collect()
    }

    /// The parts of a picture, without the delimiters and padding that are not sent.
    fn nal_units(picture: &[u8]) -> Vec<Vec<u8>> {
        const DELIMITER: u8 = 9;
        let starts = picture.windows(3).enumerate();
        let mut bounds: Vec<_> = starts
            .filter(|(_, bytes)| *bytes == [0, 0, 1])
            .map(|(position, _)| position)
            .collect();
        bounds.push(picture.len());
        bounds
            .windows(2)
            .map(|bounds| picture[bounds[0] + 3..bounds[1]].to_vec())
            .map(|unit| {
                let end = unit.iter().rposition(|byte| *byte != 0).unwrap();
                unit[..=end].to_vec()
            })
            .filter(|unit| unit[0] & 0x1f != DELIMITER)
            .collect()
    }

    #[tokio::test]
    async fn resumes_at_a_keyframe_after_falling_behind_the_camera() {
        let camera = broadcast::Sender::new(2);
        let viewers = serve(FakeCamera::new(&camera)).await;
        let mut watching = Watching::start(&viewers).await;
        film_until(&camera, watching.until(has_a_picture)).await;

        for index in 1000..1010 {
            camera.send(change(index)).unwrap();
        }
        sleep(Duration::from_millis(50)).await;
        camera.send(keyframe(1010)).unwrap();

        // Connecting took far fewer pictures than this.
        let many_pictures = keyframe(500).timestamp;
        watching
            .until(|phone| {
                let (first, latest) = (&phone.pictures[0], phone.pictures.last().unwrap());
                Duration::from(latest.time - first.time) > many_pictures
            })
            .await;
        let seen = watching.phone.keyframes_seen();
        assert!(seen.iter().all(|is_keyframe| *is_keyframe), "{seen:?}");
    }

    #[tokio::test]
    async fn every_report_of_the_detector_reaches_the_phone_also_when_nothing_changed() {
        let (detector, cats) = watch::channel(vec![]);
        let camera = broadcast::Sender::new(2);
        let viewers = serve_with(FakeCamera::new(&camera), cats).await;
        let mut watching = Watching::start_with_boxes(&viewers).await;
        film_until(&camera, watching.until(has_a_picture)).await;
        // The channel for cats opens a moment after the video.
        let report = async {
            loop {
                detector.send(vec![]).unwrap();
                sleep(Duration::from_millis(100)).await;
            }
        };
        tokio::select! {
            () = watching.until(|phone| !phone.cats.is_empty()) => {}
            () = report => {}
        }
        let leftovers = watching.keep_going(|_| false);
        let _ = timeout(Duration::from_millis(200), leftovers).await;

        for cats in [
            vec![test_pattern::CAT],
            vec![test_pattern::CAT],
            vec![],
            vec![],
        ] {
            let expected = serde_json::to_string(&cats).unwrap();
            watching.phone.cats.clear();
            detector.send(cats).unwrap();
            watching.until(|phone| !phone.cats.is_empty()).await;
            assert_eq!(watching.phone.cats, [expected]);
        }
    }

    #[tokio::test]
    async fn a_detector_that_stops_leaves_the_video_running_and_the_service_at_rest() {
        let (detector, cats) = watch::channel(vec![]);
        let camera = broadcast::Sender::new(2);
        let fake = FakeCamera::new(&camera);
        let times_told = Arc::clone(&fake.times_told);
        let viewers = serve_with(fake, cats).await;

        drop(detector);

        sleep(Duration::from_millis(300)).await;
        let times_told = times_told.load(Ordering::Relaxed);
        assert!(times_told < 20, "it is busy: {times_told}");
        let mut watching = Watching::start_with_boxes(&viewers).await;
        film_until(&camera, watching.until(has_a_picture)).await;
    }

    #[tokio::test]
    async fn trouble_with_one_viewer_leaves_the_others_watching() {
        let camera = broadcast::Sender::new(2);
        let viewers = serve(FakeCamera::new(&camera)).await;
        let _never_connects = Watching::start(&viewers).await;
        let mut leaving = Watching::start(&viewers).await;
        let mut staying = Watching::start(&viewers).await;
        film_until(&camera, async {
            tokio::join!(leaving.until(has_a_picture), staying.until(has_a_picture));
        })
        .await;

        let stranger = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        for junk in [&[][..], &[0; 100], &[22; 100], &[128; 5000]] {
            for socket in [&stranger, &leaving.socket] {
                socket.send_to(junk, viewers.address).await.unwrap();
            }
        }
        drop(leaving);

        let seen_before = staying.phone.pictures.len();
        camera.send(change(1000)).unwrap();
        staying
            .until(|phone| {
                phone.pictures.len() > seen_before && !phone.keyframes_seen().ends_with(&[true])
            })
            .await;
    }

    #[tokio::test]
    async fn revoking_a_pass_cuts_the_live_video() {
        let camera = broadcast::Sender::new(2);
        let viewers = serve(FakeCamera::new(&camera)).await;
        let pass = Pass::new();
        let mut watching = Watching::start_with(&viewers, pass.clone()).await;
        film_until(&camera, watching.until(has_a_picture)).await;

        pass.revoke();

        film_until(&camera, watching.until(|phone| phone.has_been_hung_up_on)).await;
        let offer = Phone::new(viewers.address, Instant::now()).1;
        let refused = viewers.watch(&offer, Quality::High, pass).await;
        assert_eq!(refused, Err(CannotWatch::NotAllowed));
    }

    #[tokio::test]
    async fn the_camera_hears_which_qualities_are_watched() {
        let camera = broadcast::Sender::new(2);
        let fake = FakeCamera::new(&camera);
        let mut watched = fake.watched.subscribe();
        let viewers = serve(fake).await;
        hears(&mut watched, NOTHING, 1).await;

        let lost = Pass::new();
        let mut one = Watching::start_with(&viewers, lost.clone()).await;
        hears(&mut watched, HIGH, 1).await; // It has not connected yet.
        let mut other = Watching::start(&viewers).await;
        film_until(&camera, async {
            tokio::join!(one.until(has_a_picture), other.until(has_a_picture));
        })
        .await;

        lost.revoke();
        film_until(&camera, one.until(|phone| phone.has_been_hung_up_on)).await;
        assert_eq!(*watched.borrow(), HIGH, "the other phone still watches");

        let saver = Pass::new();
        let _small = Watching::start_in(&viewers, Quality::Low, saver.clone()).await;
        hears(&mut watched, BOTH, 1).await;
        other.phone.hang_up();
        other.until(|phone| phone.outbox.is_empty()).await;
        hears(&mut watched, LOW, 1).await;
        saver.revoke();
        film_until(&camera, hears(&mut watched, NOTHING, 1)).await;
    }

    #[tokio::test]
    async fn a_phone_that_never_connects_does_not_count_as_watching_for_long() {
        let camera = broadcast::Sender::new(2);
        let fake = FakeCamera::new(&camera);
        let mut watched = fake.watched.subscribe();
        let viewers = serve(fake).await;
        let _never_connects = Watching::start(&viewers).await;
        hears(&mut watched, HIGH, 1).await;
        hears(&mut watched, NOTHING, 15).await;
    }

    #[tokio::test(start_paused = true)]
    async fn films_without_a_viewer_and_rests_afterwards() {
        let camera = broadcast::Sender::new(2);
        let fake = FakeCamera::new(&camera);
        let mut watched = fake.watched.subscribe();
        let viewers = serve(fake).await;
        hears(&mut watched, NOTHING, 1).await;

        viewers.film(MINUTE).await.unwrap();

        hears(&mut watched, HIGH, 1).await;
        rests_after(&mut watched, MINUTE).await;
    }

    #[tokio::test(start_paused = true)]
    async fn a_new_request_to_film_replaces_the_time_that_is_left() {
        let camera = broadcast::Sender::new(2);
        let fake = FakeCamera::new(&camera);
        let mut watched = fake.watched.subscribe();
        let viewers = serve(fake).await;
        hears(&mut watched, NOTHING, 1).await;

        for (first, second) in [(MINUTE, 3 * MINUTE), (3 * MINUTE, MINUTE)] {
            viewers.film(first).await.unwrap();
            hears(&mut watched, HIGH, 1).await;
            sleep(MINUTE / 2).await;
            viewers.film(second).await.unwrap();
            rests_after(&mut watched, second).await;
        }
    }

    #[tokio::test]
    async fn a_phone_that_comes_and_goes_does_not_end_the_filming() {
        let camera = broadcast::Sender::new(2);
        let fake = FakeCamera::new(&camera);
        let mut watched = fake.watched.subscribe();
        let viewers = serve(fake).await;
        hears(&mut watched, NOTHING, 1).await;
        viewers.film(MINUTE).await.unwrap();
        hears(&mut watched, HIGH, 1).await;

        let mut watching = Watching::start(&viewers).await;
        film_until(&camera, watching.until(has_a_picture)).await;
        watching.phone.hang_up();
        watching.until(|phone| phone.outbox.is_empty()).await;

        let rests = watched.wait_for(|watched| *watched != HIGH);
        let rests = timeout(Duration::from_millis(500), rests).await;
        assert!(rests.is_err(), "it stopped with the phone");
    }

    #[tokio::test]
    async fn a_phone_goes_on_watching_when_the_filming_ends() {
        let camera = broadcast::Sender::new(2);
        let fake = FakeCamera::new(&camera);
        let mut watched = fake.watched.subscribe();
        let viewers = serve(fake).await;
        hears(&mut watched, NOTHING, 1).await;
        viewers.film(MINUTE).await.unwrap();
        hears(&mut watched, HIGH, 1).await;
        let mut watching = Watching::start(&viewers).await;
        film_until(&camera, watching.until(has_a_picture)).await;

        viewers.film(Duration::from_millis(100)).await.unwrap();

        let rests = watched.wait_for(|watched| *watched != HIGH);
        let rests = timeout(Duration::from_millis(500), rests).await;
        assert!(rests.is_err(), "it stopped although a phone watches");
        let seen_before = watching.phone.pictures.len();
        let sees_more = watching.until(|phone| phone.pictures.len() > seen_before);
        film_until(&camera, sees_more).await;
    }

    #[tokio::test(start_paused = true)]
    async fn a_recording_makes_the_high_video_wanted_until_it_ends() {
        let camera = broadcast::Sender::new(2);
        let fake = FakeCamera::new(&camera);
        let mut watched = fake.watched.subscribe();
        let viewers = serve(fake).await;
        hears(&mut watched, NOTHING, 1).await;

        let one = viewers.record();
        hears(&mut watched, HIGH, 1).await;
        let other = viewers.record();
        drop(one);
        sleep(MINUTE).await;
        assert_eq!(*watched.borrow(), HIGH, "the other one goes on");
        drop(other);
        hears(&mut watched, NOTHING, 1).await;
    }

    #[tokio::test(start_paused = true)]
    async fn a_recording_neither_shortens_nor_extends_filming_nor_the_other_way_round() {
        let camera = broadcast::Sender::new(2);
        let fake = FakeCamera::new(&camera);
        let mut watched = fake.watched.subscribe();
        let viewers = serve(fake).await;
        hears(&mut watched, NOTHING, 1).await;

        viewers.film(MINUTE).await.unwrap();
        let recording = viewers.record();
        hears(&mut watched, HIGH, 1).await;
        sleep(MINUTE / 4).await;
        drop(recording);
        rests_after(&mut watched, MINUTE * 3 / 4).await;

        let recording = viewers.record();
        viewers.film(MINUTE / 4).await.unwrap();
        sleep(MINUTE).await;
        assert_eq!(*watched.borrow(), HIGH, "the recording goes on");
        drop(recording);
        hears(&mut watched, NOTHING, 1).await;
    }

    #[tokio::test]
    async fn turning_the_camera_off_hangs_up_on_everybody_and_lets_nobody_in() {
        let camera = broadcast::Sender::new(2);
        let fake = FakeCamera::new(&camera);
        let (switch, watched) = (fake.switch.clone(), fake.watched.subscribe());
        let viewers = serve(fake).await;
        let mut one = Watching::start(&viewers).await;
        let mut two = Watching::start(&viewers).await;
        film_until(&camera, async {
            tokio::join!(one.until(has_a_picture), two.until(has_a_picture));
        })
        .await;

        switch.turn(false).await.1.unwrap();

        assert_eq!(*watched.borrow(), NOTHING, "by the time that it is off");
        let offer = Phone::new(viewers.address, Instant::now()).1;
        let refused = viewers.watch(&offer, Quality::High, Pass::new()).await;
        assert_eq!(refused, Err(CannotWatch::Off));
        let gone = |phone: &Phone| phone.has_been_hung_up_on;
        tokio::join!(one.until(gone), two.until(gone));

        switch.turn(true).await.1.unwrap();

        let mut again = Watching::start(&viewers).await;
        film_until(&camera, again.until(has_a_picture)).await;
    }

    #[tokio::test(start_paused = true)]
    async fn turning_the_camera_off_ends_filming_that_was_asked_for() {
        let camera = broadcast::Sender::new(2);
        let fake = FakeCamera::new(&camera);
        let switch = fake.switch.clone();
        let mut watched = fake.watched.subscribe();
        let viewers = serve(fake).await;
        viewers.film(10 * MINUTE).await.unwrap();
        hears(&mut watched, HIGH, 1).await;

        switch.turn(false).await.1.unwrap();

        assert_eq!(*watched.borrow(), NOTHING);
        assert_eq!(viewers.film(MINUTE).await, Err(CannotWatch::Off));
        let _recording = viewers.record();
        sleep(Duration::from_secs(1)).await;
        assert_eq!(*watched.borrow(), NOTHING, "not for a recording either");
        drop(_recording);

        switch.turn(true).await.1.unwrap();

        sleep(Duration::from_secs(1)).await;
        assert_eq!(*watched.borrow(), NOTHING, "the filming does not resume");
    }

    /// Checks that the camera films for `time` from now, and no longer.
    async fn rests_after(watched: &mut watch::Receiver<Watched>, time: Duration) {
        let started = tokio::time::Instant::now();
        hears(watched, NOTHING, 2 * time.as_secs()).await;
        assert_eq!(started.elapsed().as_secs(), time.as_secs());
    }

    async fn hears(watched: &mut watch::Receiver<Watched>, expected: Watched, seconds: u64) {
        let heard = watched.wait_for(|watched| *watched == expected);
        timeout(Duration::from_secs(seconds), heard)
            .await
            .unwrap_or_else(|_| panic!("the camera is not told: {expected:?}"))
            .unwrap();
    }

    #[tokio::test]
    async fn nobody_can_watch_a_camera_that_has_stopped() {
        let camera = broadcast::Sender::new(2);
        let viewers = serve(FakeCamera::new(&camera)).await;
        let offer = Phone::new(viewers.address, Instant::now()).1;
        assert!(
            viewers
                .watch(&offer, Quality::High, Pass::new())
                .await
                .is_ok()
        );
        let stopped = timeout(Duration::from_millis(100), viewers.stopped());
        assert!(stopped.await.is_err(), "it is still filming");

        drop(camera);

        let stopped = timeout(Duration::from_secs(1), viewers.stopped());
        stopped.await.expect("the service must hear of it");
        let refused = viewers.watch(&offer, Quality::High, Pass::new()).await;
        assert_eq!(refused, Err(CannotWatch::CameraStopped));
        let refused = viewers.film(MINUTE).await;
        assert_eq!(refused, Err(CannotWatch::CameraStopped));
    }

    #[tokio::test]
    async fn listening_everywhere_in_ipv6_serves_ipv4_phones_too() {
        let everywhere = "[::]:0".parse().unwrap();
        if UdpSocket::bind(everywhere).await.is_err() {
            eprintln!("not tested, because this machine has no IPv6");
            return;
        }
        let camera = Arc::new(test_pattern::start(Switch::default()));
        let (_, no_cats) = watch::channel(vec![]);
        let viewers = Viewers::bind(everywhere, camera, no_cats).await.unwrap();
        let addresses = addresses::reachable(viewers.address);
        let ipv4 = addresses.iter().find(|address| address.is_ipv4());
        let nearby = ipv4.expect("this machine has an IPv4 network").ip();
        let mut watching = Watching::start_at(&viewers, nearby, Quality::High, Pass::new()).await;
        watching.until(has_a_picture).await;
    }

    fn has_a_picture(phone: &Phone) -> bool {
        !phone.pictures.is_empty()
    }

    /// Films keyframes until `done`, because connecting takes an unknown time.
    async fn film_until(camera: &broadcast::Sender<Frame>, done: impl Future<Output = ()>) {
        let film = async {
            for index in 0..u32::MAX {
                // Fails until `viewers` starts watching.
                let _ = camera.send(keyframe(index));
                sleep(Duration::from_millis(20)).await;
            }
        };
        tokio::select! {
            () = done => {}
            () = film => {}
        }
    }
}
