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
    sync::Arc,
    time::Instant,
};

use tokio::{
    sync::{broadcast::error::RecvError, mpsc, oneshot, watch},
    time::sleep_until,
};

use self::{audience::Audience, socket::Socket, viewer::Viewer};
use crate::{camera::Camera, pass::Pass};

const MAX_WAITING_TO_JOIN: usize = 8;

/// The offer is not valid SDP, or does not accept H.264 video.
#[derive(Debug, PartialEq, Eq)]
pub struct UnusableOffer;

/// Why a phone may not watch.
#[derive(Debug, PartialEq, Eq)]
pub enum CannotWatch {
    UnusableOffer,
    NotAllowed,
    NoRoom,
    CameraStopped,
}

impl From<UnusableOffer> for CannotWatch {
    fn from(UnusableOffer: UnusableOffer) -> Self {
        Self::UnusableOffer
    }
}

/// Everyone watching, sharing one UDP port. Clones refer to the same viewers.
#[derive(Clone)]
pub struct Viewers {
    camera: Arc<dyn Camera>,
    address: SocketAddr,
    public_ip: watch::Sender<Option<IpAddr>>,
    joining: mpsc::Sender<Newcomer>,
}

struct Newcomer {
    viewer: Viewer,
    pass: Pass,
    decision: oneshot::Sender<Result<(), CannotWatch>>,
}

impl Viewers {
    /// Starts serving `camera` on the UDP address `addr`.
    pub async fn bind(addr: SocketAddr, camera: Arc<dyn Camera>) -> io::Result<Self> {
        let socket = Socket::bind(addr).await?;
        let address = socket.address();
        let (joining, newcomers) = mpsc::channel(MAX_WAITING_TO_JOIN);
        tokio::spawn(serve(socket, Arc::clone(&camera), newcomers));
        Ok(Self {
            camera,
            address,
            public_ip: watch::Sender::default(),
            joining,
        })
    }

    /// Sets the address that phones away from home can reach, which the router passes on to this
    /// port. Later answers offer it alongside the local ones.
    pub fn set_public_ip(&self, ip: IpAddr) {
        self.public_ip.send_replace(Some(ip));
    }

    /// The camera that everyone is watching.
    pub fn camera(&self) -> &dyn Camera {
        &*self.camera
    }

    /// Waits until nobody can watch any more, because the camera has stopped or something broke.
    pub async fn stopped(&self) {
        self.joining.closed().await;
    }

    /// Adds a viewer from its SDP offer, and returns the SDP answer. The video
    /// ends when the pass does.
    pub async fn watch(&self, offer: &str, pass: Pass) -> Result<String, CannotWatch> {
        let mut addresses = addresses::reachable(self.address);
        let public_ip = *self.public_ip.borrow();
        addresses.extend(public_ip.map(|ip| SocketAddr::new(ip, self.address.port())));
        let (viewer, answer) = Viewer::from_offer(offer, &addresses, Instant::now())?;
        let (decision, decided) = oneshot::channel();
        let newcomer = Newcomer {
            viewer,
            pass,
            decision,
        };
        let sent = self.joining.send(newcomer).await;
        sent.map_err(|_| CannotWatch::CameraStopped)?;
        decided.await.map_err(|_| CannotWatch::CameraStopped)??;
        Ok(answer)
    }
}

/// Runs until the camera stops or every `Viewers` is dropped.
async fn serve(
    mut socket: Socket,
    camera: Arc<dyn Camera>,
    mut newcomers: mpsc::Receiver<Newcomer>,
) {
    let mut frames = camera.watch();
    let mut audience = Audience::default();

    loop {
        camera.set_watched(!audience.is_empty());
        tokio::select! {
            // In this order, so that nobody joins once the camera has stopped, and everybody
            // has joined before their first packet is read.
            biased;
            frame = frames.recv() => match frame {
                Ok(frame) => audience.show(&frame, Instant::now()),
                Err(RecvError::Lagged(_)) => audience.skip_to_keyframe(),
                Err(RecvError::Closed) => return,
            },
            newcomer = newcomers.recv() => match newcomer {
                Some(Newcomer { viewer, pass, decision }) => {
                    // Whoever asked may have given up. The viewer then never connects.
                    let _ = decision.send(audience.admit(viewer, pass, Instant::now()));
                }
                None => return,
            },
            Ok((from, packet)) = socket.receive() => audience.receive(from, packet, Instant::now()),
            () = reach(audience.wake_at()) => {}
        }

        for packet in audience.advance(Instant::now()) {
            // An unsendable packet is as good as lost, which video over UDP allows for.
            let _ = socket.send(&packet.contents, packet.destination).await;
        }
    }
}

/// Waits until `time`, or forever if there is none.
async fn reach(time: Option<Instant>) {
    match time {
        Some(time) => sleep_until(time.into()).await,
        None => pending().await,
    }
}

#[cfg(test)]
mod tests {
    use std::{net::IpAddr, time::Duration};

    use tokio::{
        net::UdpSocket,
        sync::broadcast::{self, error::TryRecvError},
        time::{sleep, timeout},
    };

    use super::*;
    use crate::{
        camera::Frame,
        quality::Quality,
        test_pattern,
        viewers::testing::{Phone, change, keyframe},
    };

    /// A camera that films only what the test sends, and stops when the test drops its sender.
    struct FakeCamera {
        film: broadcast::WeakSender<Frame>,
        watched: watch::Sender<bool>,
    }

    impl FakeCamera {
        fn new(film: &broadcast::Sender<Frame>) -> Self {
            Self {
                film: film.downgrade(),
                watched: watch::Sender::new(true),
            }
        }
    }

    impl Camera for FakeCamera {
        fn watch(&self) -> broadcast::Receiver<Frame> {
            let film = self.film.upgrade().expect("the test is still filming");
            film.subscribe()
        }

        fn quality(&self) -> Quality {
            Quality::default()
        }

        fn set_quality(&self, _: Quality) {}

        fn set_watched(&self, watched: bool) {
            self.watched.send_replace(watched);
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
            Self::start_at(viewers, viewers.address.ip(), pass).await
        }

        async fn start_at(viewers: &Viewers, ip: IpAddr, pass: Pass) -> Self {
            let socket = UdpSocket::bind((ip, 0)).await.unwrap();
            let address = socket.local_addr().unwrap();
            let (mut phone, offer) = Phone::new(address, Instant::now());
            phone.accept(&viewers.watch(&offer, pass).await.unwrap());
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
        let address = "127.0.0.1:0".parse().unwrap();
        Viewers::bind(address, Arc::new(camera)).await.unwrap()
    }

    #[tokio::test]
    async fn every_phone_gets_the_pictures_exactly_as_filmed() {
        let camera = test_pattern::start();
        let mut filmed = camera.watch();
        let viewers = serve(camera).await;
        let mut one = Watching::start(&viewers).await;
        let mut two = Watching::start(&viewers).await;

        let enough = |phone: &Phone| phone.pictures.len() >= 20;
        tokio::join!(one.until(enough), two.until(enough));

        let filmed: Vec<_> = std::iter::repeat_with(|| filmed.try_recv())
            .take_while(|frame| *frame != Err(TryRecvError::Empty))
            // The oldest frames may be gone, but the phones saw recent ones.
            .filter_map(Result::ok)
            .map(|frame| nal_units(&frame.data))
            .collect();
        for phone in [one.phone, two.phone] {
            assert!(phone.pictures[0].is_keyframe());
            let seen: Vec<_> = phone.pictures.iter().map(|p| nal_units(&p.data)).collect();
            assert!(filmed.windows(seen.len()).any(|frames| frames == seen));
        }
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
        let resumed = keyframe(1010);
        camera.send(resumed.clone()).unwrap();

        watching
            .until(|phone| {
                let latest = phone.pictures.last();
                latest.is_some_and(|picture| Duration::from(picture.time) == resumed.timestamp)
            })
            .await;
        let seen = watching.phone.keyframes_seen();
        assert!(seen.iter().all(|is_keyframe| *is_keyframe), "{seen:?}");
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
        let refused = viewers.watch(&offer, pass).await;
        assert_eq!(refused, Err(CannotWatch::NotAllowed));
    }

    #[tokio::test]
    async fn the_camera_hears_whether_anybody_watches() {
        let camera = broadcast::Sender::new(2);
        let fake = FakeCamera::new(&camera);
        let mut watched = fake.watched.subscribe();
        let viewers = serve(fake).await;
        hears(&mut watched, false, 1).await;

        let lost = Pass::new();
        let mut one = Watching::start_with(&viewers, lost.clone()).await;
        hears(&mut watched, true, 1).await; // It has not connected yet.
        let mut other = Watching::start(&viewers).await;
        film_until(&camera, async {
            tokio::join!(one.until(has_a_picture), other.until(has_a_picture));
        })
        .await;

        lost.revoke();
        film_until(&camera, one.until(|phone| phone.has_been_hung_up_on)).await;
        assert!(*watched.borrow(), "the other phone still watches");

        other.phone.hang_up();
        other.until(|phone| phone.outbox.is_empty()).await;
        hears(&mut watched, false, 1).await;
    }

    #[tokio::test]
    async fn a_phone_that_never_connects_does_not_count_as_watching_for_long() {
        let camera = broadcast::Sender::new(2);
        let fake = FakeCamera::new(&camera);
        let mut watched = fake.watched.subscribe();
        let viewers = serve(fake).await;
        let _never_connects = Watching::start(&viewers).await;
        hears(&mut watched, true, 1).await;
        hears(&mut watched, false, 15).await;
    }

    async fn hears(watched: &mut watch::Receiver<bool>, expected: bool, seconds: u64) {
        let heard = watched.wait_for(|watched| *watched == expected);
        timeout(Duration::from_secs(seconds), heard)
            .await
            .unwrap_or_else(|_| panic!("the camera is not told: watched = {expected}"))
            .unwrap();
    }

    #[tokio::test]
    async fn nobody_can_watch_a_camera_that_has_stopped() {
        let camera = broadcast::Sender::new(2);
        let viewers = serve(FakeCamera::new(&camera)).await;
        let offer = Phone::new(viewers.address, Instant::now()).1;
        assert!(viewers.watch(&offer, Pass::new()).await.is_ok());
        let stopped = timeout(Duration::from_millis(100), viewers.stopped());
        assert!(stopped.await.is_err(), "it is still filming");

        drop(camera);

        let stopped = timeout(Duration::from_secs(1), viewers.stopped());
        stopped.await.expect("the service must hear of it");
        let refused = viewers.watch(&offer, Pass::new()).await;
        assert_eq!(refused, Err(CannotWatch::CameraStopped));
    }

    #[tokio::test]
    async fn listening_everywhere_in_ipv6_serves_ipv4_phones_too() {
        let everywhere = "[::]:0".parse().unwrap();
        if UdpSocket::bind(everywhere).await.is_err() {
            eprintln!("not tested, because this machine has no IPv6");
            return;
        }
        let camera = Arc::new(test_pattern::start());
        let viewers = Viewers::bind(everywhere, camera).await.unwrap();
        let addresses = addresses::reachable(viewers.address);
        let ipv4 = addresses.iter().find(|address| address.is_ipv4());
        let nearby = ipv4.expect("this machine has an IPv4 network").ip();
        let mut watching = Watching::start_at(&viewers, nearby, Pass::new()).await;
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
