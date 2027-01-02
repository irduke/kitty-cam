//! Proves that a phone can watch through a home router.

use std::{net::SocketAddr, sync::Arc, time::Duration};

use tokio::{
    net::UdpSocket,
    sync::watch,
    time::{Instant, sleep, timeout},
};

use super::{Viewers, testing::Phone};
use crate::{pass::Pass, quality::Quality, test_pattern};

const PUBLIC_IP: &str = "203.0.113.7";

/// The router between a phone and home. It passes packets for its public address on to the
/// camera, and gives the replies its public address. Nothing else gets through.
struct HomeRouter {
    public: SocketAddr,
    camera: SocketAddr,
    socket: UdpSocket,
}

impl HomeRouter {
    async fn send(&self, packet: &[u8], to: SocketAddr) {
        if to == self.public {
            self.socket.send_to(packet, self.camera).await.unwrap();
        }
    }

    async fn receive(&self, buffer: &mut [u8]) -> (usize, SocketAddr) {
        let (length, from) = self.socket.recv_from(buffer).await.unwrap();
        assert_eq!(from, self.camera);
        (length, self.public)
    }
}

#[tokio::test]
async fn a_phone_away_from_home_can_watch() {
    let camera = Arc::new(test_pattern::start(Default::default()));
    let (_, no_cats) = watch::channel(vec![]);
    let viewers = Viewers::bind("127.0.0.1:0".parse().unwrap(), camera, no_cats)
        .await
        .unwrap();
    let public_ip = PUBLIC_IP.parse().unwrap();
    viewers.set_public_ip(public_ip);
    let router = HomeRouter {
        public: SocketAddr::new(public_ip, viewers.address.port()),
        camera: viewers.address,
        socket: UdpSocket::bind("127.0.0.1:0").await.unwrap(),
    };
    let phone_address = router.socket.local_addr().unwrap();
    let (mut phone, offer) = Phone::new(phone_address, Instant::now().into());
    phone.accept(
        &viewers
            .watch(&offer, Quality::High, Pass::new())
            .await
            .unwrap(),
    );

    let watch = async {
        let mut buffer = [0; 2000];
        while phone.pictures.len() < 10 {
            for packet in phone.outbox.split_off(0) {
                router.send(&packet.contents, packet.destination).await;
            }
            tokio::select! {
                (length, from) = router.receive(&mut buffer) => {
                    phone.receive(from, &buffer[..length], Instant::now().into());
                }
                () = sleep(Duration::from_millis(5)) => phone.advance(Instant::now().into()),
            }
        }
    };
    timeout(Duration::from_secs(5), watch)
        .await
        .expect("pictures arrive through the router");
}
