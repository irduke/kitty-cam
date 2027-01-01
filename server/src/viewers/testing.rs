//! A phone and a few pictures to test with.

use std::{
    net::SocketAddr,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use bytes::Bytes;
use str0m::{
    Candidate, Event, Input, Output, Rtc,
    change::{SdpAnswer, SdpPendingOffer},
    channel::{ChannelConfig, ChannelId, Reliability},
    media::{Direction, MediaData, MediaKind},
    net::{Protocol, Receive, Transmit},
};

use crate::camera::Frame;

/// The browser's side of a call. Like the web app, its offer has no addresses in it.
pub struct Phone {
    pub address: SocketAddr,
    pub pictures: Vec<MediaData>,
    /// Every message about cats, as it came.
    pub cats: Vec<String>,
    /// Every message about how many are watching, as it came.
    pub counts: Vec<String>,
    pub outbox: Vec<Transmit>,
    pub has_been_hung_up_on: bool,
    rtc: Rtc,
    pending: Option<SdpPendingOffer>,
    /// With their labels.
    channels: Vec<(String, ChannelId)>,
}

impl Phone {
    /// Returns the phone and its offer. It only wants video, like a page from before there were
    /// boxes around cats.
    pub fn new(address: SocketAddr, now: Instant) -> (Self, String) {
        Self::offering(&[Direction::RecvOnly], address, now)
    }

    /// Wants to know where the cats are, too.
    pub fn with_boxes(address: SocketAddr, now: Instant) -> (Self, String) {
        Self::offering_with(&["cats"], &[Direction::RecvOnly], address, now)
    }

    /// Wants to know how many are watching, too.
    pub fn with_count(address: SocketAddr, now: Instant) -> (Self, String) {
        Self::offering_with(&["viewers"], &[Direction::RecvOnly], address, now)
    }

    /// Offers one video in each of the given directions.
    pub fn offering(directions: &[Direction], address: SocketAddr, now: Instant) -> (Self, String) {
        Self::offering_with(&[], directions, address, now)
    }

    /// Offers channels with the given labels, too.
    pub fn offering_with(
        labels: &[&str],
        directions: &[Direction],
        address: SocketAddr,
        now: Instant,
    ) -> (Self, String) {
        let mut rtc = Rtc::builder().clear_codecs().enable_h264(true).build(now);
        let mut change = rtc.sdp_api();
        for direction in directions {
            change.add_media(MediaKind::Video, *direction, None, None, None);
        }
        let channels = labels.iter().map(|&label| {
            let mut config = ChannelConfig {
                label: label.to_owned(),
                ..ChannelConfig::default()
            };
            // As the web app asks: the count must arrive, and the rest may be lost.
            if label != "viewers" {
                config.ordered = false;
                config.reliability = Reliability::MaxRetransmits { retransmits: 0 };
            }
            (config.label.clone(), change.add_channel_with_config(config))
        });
        let channels = channels.collect();
        let (offer, pending) = change.apply().unwrap();
        rtc.add_local_candidate(Candidate::host(address, "udp").unwrap());
        let phone = Self {
            address,
            pictures: vec![],
            cats: vec![],
            counts: vec![],
            outbox: vec![],
            has_been_hung_up_on: false,
            rtc,
            pending: Some(pending),
            channels,
        };
        (phone, offer.to_sdp_string())
    }

    pub fn accept(&mut self, answer: &str) {
        let answer = SdpAnswer::from_sdp_string(answer).unwrap();
        let pending = self.pending.take().unwrap();
        self.rtc.sdp_api().accept_answer(pending, answer).unwrap();
        self.drain();
    }

    pub fn receive(&mut self, from: SocketAddr, packet: &[u8], now: Instant) {
        let received = Receive {
            proto: Protocol::Udp,
            source: from,
            destination: self.address,
            contents: packet.try_into().unwrap(),
        };
        self.rtc
            .handle_input(Input::Receive(now, received))
            .unwrap();
        self.drain();
    }

    pub fn advance(&mut self, now: Instant) {
        self.rtc.handle_input(Input::Timeout(now)).unwrap();
        self.drain();
    }

    pub fn hang_up(&mut self) {
        self.rtc.close().unwrap();
        self.drain();
    }

    /// Sends `text` through its first channel, which must be open.
    pub fn say(&mut self, text: &str) {
        let mut channel = self.rtc.channel(self.channels[0].1).expect("it is open");
        assert!(channel.write(false, text.as_bytes()).unwrap());
        self.drain();
    }

    pub fn open_channel(&mut self, label: &str) {
        let config = ChannelConfig {
            label: label.to_owned(),
            ..ChannelConfig::default()
        };
        let channel = self.rtc.direct_api().create_data_channel(config);
        self.channels.push((label.to_owned(), channel));
        self.drain();
    }

    pub fn close_last_channel(&mut self) {
        let (_, channel) = self.channels.pop().expect("it has one");
        self.rtc.direct_api().close_data_channel(channel);
        self.drain();
    }

    /// The first channel with this label, which is the one that the server uses.
    fn channel(&self, label: &str) -> Option<ChannelId> {
        let mut channels = self.channels.iter();
        channels.find(|(l, _)| l == label).map(|(_, id)| *id)
    }

    /// Whether each picture received so far was a keyframe.
    pub fn keyframes_seen(&self) -> Vec<bool> {
        self.pictures.iter().map(MediaData::is_keyframe).collect()
    }

    /// The time that each picture received so far was sent with, as a browser sees it.
    pub fn rtp_times(&self) -> Vec<u32> {
        let times = self.pictures.iter().map(|picture| picture.time.numer());
        times.map(|time| time as u32).collect()
    }

    fn drain(&mut self) {
        loop {
            match self.rtc.poll_output().unwrap() {
                Output::Transmit(packet) => self.outbox.push(packet),
                Output::Event(Event::MediaData(picture)) => self.pictures.push(picture),
                Output::Event(Event::ChannelData(message)) => {
                    assert!(!message.binary, "it is text");
                    let heard = if Some(message.id) == self.channel("cats") {
                        &mut self.cats
                    } else {
                        assert_eq!(Some(message.id), self.channel("viewers"), "for news");
                        &mut self.counts
                    };
                    heard.push(String::from_utf8(message.data).unwrap());
                }
                Output::Event(Event::Closed) => self.has_been_hung_up_on = true,
                Output::Event(_) => {}
                Output::Timeout(_) => return,
            }
        }
    }
}

/// What the wall clock says when a test begins.
pub fn christmas() -> SystemTime {
    UNIX_EPOCH + Duration::from_secs(1_798_191_127)
}

/// A time of day as pictures carry it: 90 ticks for each millisecond since 1970, of which only the
/// lowest 32 bits are sent.
pub fn rtp_time(wall_clock: SystemTime) -> u32 {
    let since_1970 = wall_clock.duration_since(UNIX_EPOCH).unwrap();
    (since_1970.as_millis() * 90) as u32
}

const SPS_PPS_AND_KEYFRAME: &[u8] = &[
    0, 0, 0, 1, 0x67, 1, 2, 0, 0, 0, 1, 0x68, 3, 4, 0, 0, 0, 1, 0x65, 5, 6,
];
const CHANGE_ONLY: &[u8] = &[0, 0, 0, 1, 0x41, 7, 8];

pub fn keyframe(index: u32) -> Frame {
    frame(index, SPS_PPS_AND_KEYFRAME, true)
}

/// A picture that only makes sense after the one before it.
pub fn change(index: u32) -> Frame {
    frame(index, CHANGE_ONLY, false)
}

fn frame(index: u32, data: &'static [u8], is_keyframe: bool) -> Frame {
    Frame {
        data: Bytes::from_static(data),
        timestamp: Duration::from_millis(33) * index,
        is_keyframe,
    }
}
