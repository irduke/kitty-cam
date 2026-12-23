//! Sends the camera's video to everyone watching, over WebRTC.

mod addresses;
#[cfg(test)]
mod away_from_home;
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

use str0m::net::Transmit;
use tokio::{
    net::UdpSocket,
    sync::{broadcast::error::RecvError, mpsc, watch},
    time::sleep_until,
};

use self::viewer::Viewer;
use crate::camera::Camera;

/// More than fits in one packet on any ordinary network.
const MAX_PACKET_SIZE: usize = 2000;
const MAX_WAITING_TO_JOIN: usize = 8;

/// The offer is not valid SDP, or does not accept H.264 video.
#[derive(Debug, PartialEq, Eq)]
pub struct UnusableOffer;

/// Everyone watching, sharing one UDP port. Clones refer to the same viewers.
#[derive(Clone)]
pub struct Viewers {
    address: SocketAddr,
    public_ip: watch::Sender<Option<IpAddr>>,
    joining: mpsc::Sender<Viewer>,
}

impl Viewers {
    /// Starts serving `camera` on the UDP address `addr`.
    pub async fn bind(addr: SocketAddr, camera: Arc<dyn Camera>) -> io::Result<Self> {
        let socket = UdpSocket::bind(addr).await?;
        let address = socket.local_addr()?;
        let (joining, joined) = mpsc::channel(MAX_WAITING_TO_JOIN);
        tokio::spawn(serve(socket, camera, joined));
        Ok(Self {
            address,
            public_ip: watch::Sender::default(),
            joining,
        })
    }

    /// Sets the address that phones away from home can reach, which the router passes on to this
    /// port. Later answers offer it alongside the local ones.
    pub fn set_public_ip(&self, ip: Option<IpAddr>) {
        self.public_ip.send_replace(ip);
    }

    /// Adds a viewer from its SDP offer, and returns the SDP answer.
    pub async fn add(&self, offer: &str) -> Result<String, UnusableOffer> {
        let mut addresses = addresses::reachable(self.address);
        let public_ip = *self.public_ip.borrow();
        addresses.extend(public_ip.map(|ip| SocketAddr::new(ip, self.address.port())));
        let (viewer, answer) = Viewer::from_offer(offer, &addresses, Instant::now())?;
        // This only fails once the camera has stopped, and then the phone finds nobody to
        // connect to.
        let _ = self.joining.send(viewer).await;
        Ok(answer)
    }
}

/// Runs until the camera stops or every `Viewers` is dropped.
async fn serve(socket: UdpSocket, camera: Arc<dyn Camera>, mut joined: mpsc::Receiver<Viewer>) {
    let mut frames = camera.watch();
    let mut viewers = vec![];
    let mut buffer = [0; MAX_PACKET_SIZE];

    loop {
        tokio::select! {
            // In this order, so that a viewer has joined before its first packet is read.
            biased;
            viewer = joined.recv() => match viewer {
                Some(viewer) => viewers.push(viewer),
                None => return,
            },
            frame = frames.recv() => match frame {
                Ok(frame) => for viewer in &mut viewers {
                    viewer.show(&frame, Instant::now());
                },
                Err(RecvError::Lagged(_)) => viewers.iter_mut().for_each(Viewer::skip_to_keyframe),
                Err(RecvError::Closed) => return,
            },
            Ok((length, from)) = socket.recv_from(&mut buffer) => {
                let packet = &buffer[..length];
                // Stops at the viewer whose packet it is, if any.
                viewers.iter_mut().any(|viewer| viewer.receive(from, packet, Instant::now()));
            }
            () = next_wake(&viewers) => {}
        }

        for packet in advance(&mut viewers, Instant::now()) {
            // An unsendable packet is as good as lost, which video over UDP allows for.
            let _ = socket.send_to(&packet.contents, packet.destination).await;
        }
    }
}

async fn next_wake(viewers: &[Viewer]) {
    match viewers.iter().map(Viewer::wake_at).min() {
        Some(wake_at) => sleep_until(wake_at.into()).await,
        None => pending().await,
    }
}

/// Brings every viewer up to date, forgets those who have gone, and returns the packets to send.
fn advance(viewers: &mut Vec<Viewer>, now: Instant) -> Vec<Transmit> {
    viewers.iter_mut().for_each(|viewer| viewer.advance(now));
    let packets = viewers.iter_mut().flat_map(Viewer::take_packets).collect();
    viewers.retain(Viewer::is_present);
    packets
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use tokio::{
        sync::broadcast::{self, error::TryRecvError},
        time::{sleep, timeout},
    };

    use super::*;
    use crate::{
        camera::Frame,
        test_pattern::TestPattern,
        viewers::testing::{Phone, change, keyframe},
    };

    /// A camera that films only what the test tells it to.
    struct FakeCamera(broadcast::Sender<Frame>);

    impl Camera for FakeCamera {
        fn watch(&self) -> broadcast::Receiver<Frame> {
            self.0.subscribe()
        }
    }

    /// A phone watching over a real network connection.
    struct Watching {
        phone: Phone,
        socket: UdpSocket,
    }

    impl Watching {
        async fn start(viewers: &Viewers) -> Self {
            let socket = UdpSocket::bind("127.0.0.1:0").await.unwrap();
            let address = socket.local_addr().unwrap();
            let (mut phone, offer) = Phone::new(address, Instant::now());
            phone.accept(&viewers.add(&offer).await.unwrap());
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
        let camera = TestPattern::start();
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
        let viewers = serve(FakeCamera(camera.clone())).await;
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
        let viewers = serve(FakeCamera(camera.clone())).await;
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

    #[test]
    fn viewers_who_have_gone_are_forgotten() {
        let now = Instant::now();
        let address = "192.0.2.1:8080".parse().unwrap();
        let (_, offer) = Phone::new("192.0.2.2:5000".parse().unwrap(), now);
        let (viewer, _) = Viewer::from_offer(&offer, &[address], now).unwrap();
        let mut viewers = vec![viewer];

        advance(&mut viewers, now);
        assert_eq!(viewers.len(), 1);

        advance(&mut viewers, now + Duration::from_secs(60));
        assert!(viewers.is_empty(), "it never connected");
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
