//! One phone watching the camera. It does no networking itself: packets go in and come out.

use std::{
    mem,
    net::SocketAddr,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use str0m::{
    Candidate, Event, IceConnectionState, Input, Output, Rtc,
    change::SdpOffer,
    channel::ChannelId,
    media::{Direction, MediaKind, Mid, Pt},
    net::{Protocol, Receive, Transmit},
};

use super::UnusableOffer;
use crate::camera::Frame;

/// How long a phone has to connect after making its offer.
const TIME_TO_CONNECT: Duration = Duration::from_secs(10);

/// How many addresses a phone may send from during one call. Networks change, but not this often,
/// and each one takes time to keep track of.
const MOST_ADDRESSES: usize = 32;

/// How many bytes about cats may be on their way to a phone before it is told no more. News of
/// cats is only worth something while it is new, so it must not queue up.
const MOST_UNACKNOWLEDGED: usize = 4096;

/// How many data channels a phone may open during one call. Each makes every packet cost more time
/// in the task that serves all phones.
const MOST_CHANNELS: usize = 16;

pub struct Viewer {
    rtc: Rtc,
    video: Mid,
    format: Pt,
    /// The open channel that the phone wants to hear about cats on.
    cats: Option<ChannelId>,
    /// The open channel that the phone wants to hear how many are watching on.
    viewers: Option<ChannelId>,
    /// The last count that the phone was told.
    told_count: Option<usize>,
    channels_opened: usize,
    addresses: Vec<SocketAddr>,
    phone_addresses: Vec<SocketAddr>,
    stage: Stage,
    /// The time of day, since 1970, that the camera's timestamps count from. It is kept for the
    /// whole call, so that setting the clock does not disturb how the pictures are spaced.
    camera_start: Option<Duration>,
    rtc_wake_at: Instant,
    outbox: Vec<Transmit>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Stage {
    Connecting { give_up_at: Instant },
    WaitingForKeyframe,
    Watching,
}

impl Viewer {
    /// Returns the viewer and the SDP answer to its offer. Phones are told to send to `addresses`.
    pub fn from_offer(
        offer: &str,
        addresses: &[SocketAddr],
        now: Instant,
    ) -> Result<(Self, String), UnusableOffer> {
        if !asks_for_no_more_than_we_send(offer) {
            return Err(UnusableOffer);
        }
        let mut rtc = new_rtc(now);
        for address in addresses {
            if let Ok(candidate) = Candidate::host(*address, Protocol::Udp) {
                rtc.add_local_candidate(candidate);
            }
        }
        let answer = SdpOffer::from_sdp_string(offer)
            .ok()
            .and_then(|offer| rtc.sdp_api().accept_offer(offer).ok())
            .ok_or(UnusableOffer)?;
        let (video, format) = negotiated_video(&mut rtc, offer).ok_or(UnusableOffer)?;

        let mut viewer = Self {
            rtc,
            video,
            format,
            cats: None,
            viewers: None,
            told_count: None,
            channels_opened: 0,
            addresses: addresses.to_vec(),
            phone_addresses: vec![],
            stage: Stage::Connecting {
                give_up_at: now + TIME_TO_CONNECT,
            },
            camera_start: None,
            rtc_wake_at: now,
            outbox: vec![],
        };
        viewer.drain();
        Ok((viewer, answer.to_sdp_string()))
    }

    /// Whether the viewer has connected, or still might, and has not left.
    pub fn is_present(&self) -> bool {
        self.rtc.is_alive()
    }

    pub fn is_connecting(&self) -> bool {
        matches!(self.stage, Stage::Connecting { .. })
    }

    /// Ends the call, and returns the packets that tell the phone so.
    pub fn hang_up(mut self) -> Vec<Transmit> {
        // What is still waiting to be sent is no longer for this phone to see.
        self.outbox.clear();
        // An error here means there is nobody to tell.
        let _ = self.rtc.close();
        self.drain();
        self.outbox
    }

    /// When to call `advance`, if nothing else happens first.
    pub fn wake_at(&self) -> Instant {
        match self.stage {
            Stage::Connecting { give_up_at } => self.rtc_wake_at.min(give_up_at),
            Stage::WaitingForKeyframe | Stage::Watching => self.rtc_wake_at,
        }
    }

    pub fn advance(&mut self, now: Instant) {
        if matches!(self.stage, Stage::Connecting { give_up_at } if give_up_at <= now) {
            self.rtc.disconnect();
        }
        self.handle(Input::Timeout(now));
    }

    /// Takes a packet if this viewer's phone sent it, and says whether it did.
    pub fn receive(&mut self, from: SocketAddr, packet: &[u8], now: Instant) -> bool {
        // The socket does not say which address a packet was sent to. Any one of the right kind
        // will do, because replies leave through the same socket.
        let mut addresses = self.addresses.iter();
        let destination = addresses.find(|address| address.is_ipv4() == from.is_ipv4());
        let (Some(&destination), Ok(contents)) = (destination, packet.try_into()) else {
            return false;
        };
        let input = Input::Receive(
            now,
            Receive {
                proto: Protocol::Udp,
                source: from,
                destination,
                contents,
            },
        );
        let is_ours = self.rtc.accepts(&input);
        if is_ours && self.remembers(from) {
            self.handle(input);
        }
        is_ours
    }

    /// Whether this is one of the few addresses that the phone has sent from.
    fn remembers(&mut self, from: SocketAddr) -> bool {
        let is_known = self.phone_addresses.contains(&from);
        let has_room = self.phone_addresses.len() < MOST_ADDRESSES;
        if !is_known && has_room {
            self.phone_addresses.push(from);
        }
        is_known || has_room
    }

    pub fn show(&mut self, frame: &Frame, now: Instant, wall_clock: SystemTime) {
        if self.stage == Stage::WaitingForKeyframe && frame.is_keyframe {
            self.stage = Stage::Watching;
        }
        if self.stage != Stage::Watching {
            return;
        }
        let Some(writer) = self.rtc.writer(self.video) else {
            return;
        };
        let camera_start = *self.camera_start.get_or_insert_with(|| {
            let since_1970 = wall_clock.duration_since(UNIX_EPOCH).unwrap_or_default();
            since_1970.saturating_sub(frame.timestamp)
        });
        let taken = camera_start + frame.timestamp;
        let picture = &*frame.data;
        if writer
            .write(self.format, now, taken.into(), picture)
            .is_err()
        {
            self.rtc.disconnect();
        }
        self.drain();
    }

    /// Sends `cats`, a list in JSON, if the phone wants to know and can take it in right now.
    pub fn show_cats(&mut self, cats: &str) {
        let Some(mut channel) = self.cats.and_then(|id| self.rtc.channel(id)) else {
            return;
        };
        if channel.buffered_amount() < MOST_UNACKNOWLEDGED {
            // A list that cannot be sent is as good as lost, and another follows soon.
            let _ = channel.write(false, cats.as_bytes());
            self.drain();
        }
    }

    /// Tells the phone how many are watching, unless that is what it was last told. One that
    /// cannot be told yet is told at a later call.
    pub fn show_count(&mut self, count: usize) {
        if self.told_count == Some(count) {
            return;
        }
        let Some(mut channel) = self.viewers.and_then(|id| self.rtc.channel(id)) else {
            return;
        };
        let news = serde_json::json!({ "count": count }).to_string();
        if matches!(channel.write(false, news.as_bytes()), Ok(true)) {
            self.told_count = Some(count);
        }
        self.drain();
    }

    /// Shows nothing more until a keyframe, because pictures were missed.
    pub fn skip_to_keyframe(&mut self) {
        if self.stage == Stage::Watching {
            self.stage = Stage::WaitingForKeyframe;
        }
    }

    /// The packets to send, in order.
    pub fn take_packets(&mut self) -> Vec<Transmit> {
        mem::take(&mut self.outbox)
    }

    fn handle(&mut self, input: Input) {
        // An error here means a malformed packet, which is as good as lost.
        let _ = self.rtc.handle_input(input);
        self.drain();
    }

    /// Collects everything `rtc` has to say, which it requires after every change to it.
    fn drain(&mut self) {
        loop {
            match self.rtc.poll_output() {
                Ok(Output::Transmit(packet)) => self.outbox.push(packet),
                Ok(Output::Event(event)) => self.react_to(&event),
                Ok(Output::Timeout(wake_at)) => {
                    self.rtc_wake_at = wake_at;
                    return;
                }
                Err(_) => self.rtc.disconnect(),
            }
        }
    }

    fn react_to(&mut self, event: &Event) {
        match event {
            Event::Connected => self.stage = Stage::WaitingForKeyframe,
            Event::ChannelOpen(id, label) => self.note_channel(*id, label),
            Event::ChannelClose(id) if self.cats == Some(*id) => self.cats = None,
            Event::ChannelClose(id) if self.viewers == Some(*id) => {
                self.viewers = None;
                self.told_count = None;
            }
            Event::IceConnectionStateChange(IceConnectionState::Disconnected) => {
                self.rtc.disconnect();
            }
            _ => {}
        }
    }

    fn note_channel(&mut self, id: ChannelId, label: &str) {
        self.channels_opened += 1;
        if self.channels_opened > MOST_CHANNELS {
            self.rtc.disconnect();
        } else if label == "cats" {
            self.cats.get_or_insert(id);
        } else if label == "viewers" {
            self.viewers.get_or_insert(id);
        }
    }
}

fn new_rtc(now: Instant) -> Rtc {
    let mut config = Rtc::builder().set_ice_lite(true).clear_codecs();
    // Constrained baseline, level 3.1, with pictures split across packets. Every browser accepts it.
    let (format, resend_format, splits_pictures, profile) = (96, 97, true, 0x42e01f);
    config.codec_config().add_h264(
        format.into(),
        Some(resend_format.into()),
        splits_pictures,
        profile,
    );
    config.build(now)
}

/// One video, and at most one section for data channels.
fn asks_for_no_more_than_we_send(offer: &str) -> bool {
    let sections = offer.lines().filter_map(|line| line.strip_prefix("m="));
    let mut kinds: Vec<_> = sections.filter_map(|s| s.split(' ').next()).collect();
    kinds.sort_unstable();
    matches!(kinds[..], ["video"] | ["application", "video"])
}

/// The video that the phone agreed to receive, and the format to send it in.
fn negotiated_video(rtc: &mut Rtc, offer: &str) -> Option<(Mid, Pt)> {
    let video = offer
        .lines()
        .filter_map(|line| line.strip_prefix("a=mid:"))
        .map(Mid::from)
        .find(|mid| {
            rtc.media(*mid).is_some_and(|media| {
                media.kind() == MediaKind::Video && media.direction() == Direction::SendOnly
            })
        })?;
    let format = rtc.writer(video)?.payload_params().next()?.pt();
    Some((video, format))
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use str0m::media::Direction;

    use super::*;
    use crate::viewers::testing::{Phone, change, christmas, keyframe, rtp_time};

    const SERVER: &str = "192.0.2.1:8080";
    const SERVER_ON_ANOTHER_NETWORK: &str = "198.51.100.1:8080";
    const PHONE: &str = "192.0.2.2:5000";
    const CATS: &str = include_str!("../../../api/examples/cats.json").trim_ascii();

    /// A viewer and its phone, joined by a perfect network with its own clocks.
    struct Call {
        viewer: Viewer,
        phone: Phone,
        now: Instant,
        wall_clock: SystemTime,
    }

    impl Call {
        fn start() -> Self {
            Self::start_from(Phone::new)
        }

        fn start_from(phone: fn(SocketAddr, Instant) -> (Phone, String)) -> Self {
            let now = Instant::now();
            let (mut phone, offer) = phone(PHONE.parse().unwrap(), now);
            let addresses = [SERVER_ON_ANOTHER_NETWORK, SERVER].map(|a| a.parse().unwrap());
            let (viewer, answer) = Viewer::from_offer(&offer, &addresses, now).unwrap();
            phone.accept(&answer);
            Self {
                viewer,
                phone,
                now,
                wall_clock: christmas(),
            }
        }

        fn connected() -> Self {
            let mut call = Self::start();
            call.run_for(Duration::from_secs(1));
            call
        }

        fn with_boxes() -> Self {
            let mut call = Self::start_from(Phone::with_boxes);
            call.run_for(Duration::from_secs(1));
            call
        }

        /// Returns what the phone hears.
        fn show_cats(&mut self, cats: &str) -> Vec<String> {
            self.viewer.show_cats(cats);
            self.run_for(Duration::from_millis(200));
            mem::take(&mut self.phone.cats)
        }

        fn run_for(&mut self, time: Duration) {
            let end = self.now + time;
            while self.now < end {
                self.now += Duration::from_millis(5);
                self.wall_clock += Duration::from_millis(5);
                self.phone.advance(self.now);
                self.viewer.advance(self.now);
                self.exchange_packets();
            }
        }

        fn exchange_packets(&mut self) {
            for packet in self.phone.outbox.split_off(0) {
                self.viewer
                    .receive(self.phone.address, &packet.contents, self.now);
            }
            for packet in self.viewer.take_packets() {
                self.phone
                    .receive(SERVER.parse().unwrap(), &packet.contents, self.now);
            }
        }

        fn show(&mut self, frame: Frame) {
            self.viewer.show(&frame, self.now, self.wall_clock);
            self.run_for(Duration::from_millis(33));
        }

        /// Time passes for the viewer, and nothing arrives from the phone.
        fn lose_the_phone_for(&mut self, time: Duration) {
            self.now += time;
            self.viewer.advance(self.now);
        }
    }

    #[test]
    fn begins_at_a_keyframe() {
        let mut call = Call::connected();
        for frame in [change(0), keyframe(1), change(2)] {
            call.show(frame);
        }
        assert_eq!(call.phone.keyframes_seen(), [true, false]);
    }

    #[test]
    fn a_keyframe_from_before_the_phone_connected_does_not_count() {
        let mut call = Call::start();
        call.show(keyframe(0));
        call.run_for(Duration::from_secs(1));
        for frame in [change(1), keyframe(2)] {
            call.show(frame);
        }
        assert_eq!(call.phone.keyframes_seen(), [true]);
    }

    #[test]
    fn resumes_at_a_keyframe_after_missing_pictures() {
        let mut call = Call::connected();
        call.show(keyframe(0));
        call.viewer.skip_to_keyframe();
        for frame in [change(5), keyframe(6), change(7)] {
            call.show(frame);
        }
        assert_eq!(call.phone.keyframes_seen(), [true, true, false]);
    }

    #[test]
    fn missing_pictures_does_not_start_video_before_the_phone_connects() {
        let mut call = Call::start();
        call.viewer.skip_to_keyframe();
        call.show(keyframe(0));
        call.run_for(Duration::from_secs(1));
        call.show(change(1));
        assert!(call.phone.keyframes_seen().is_empty());
    }

    #[test]
    fn a_picture_carries_the_time_of_day_that_it_was_taken() {
        let mut call = Call::connected();
        let taken = call.wall_clock;
        call.show(keyframe(100));
        assert_eq!(call.phone.rtp_times(), [rtp_time(taken)]);
    }

    #[test]
    fn pictures_keep_their_spacing_when_they_are_late_or_the_wall_clock_is_set() {
        let mut call = Call::connected();
        let first = call.wall_clock;
        call.show(keyframe(100));
        call.run_for(Duration::from_millis(20));
        call.show(change(101));
        call.wall_clock += Duration::from_secs(3600);
        call.show(change(105));

        let expected = [0, 33, 5 * 33].map(|ms| rtp_time(first + Duration::from_millis(ms)));
        assert_eq!(call.phone.rtp_times(), expected);
    }

    #[test]
    fn a_phone_that_wants_boxes_hears_where_the_cats_are_and_gets_video() {
        let mut call = Call::with_boxes();
        for cats in [CATS, "[]", "[]", CATS] {
            assert_eq!(call.show_cats(cats), [cats]);
        }
        call.show(keyframe(0));
        assert_eq!(call.phone.keyframes_seen(), [true]);
    }

    #[test]
    fn a_phone_that_wants_no_boxes_only_gets_video() {
        let mut call = Call::connected();
        assert!(call.show_cats(CATS).is_empty());
        call.show(keyframe(0));
        assert_eq!(call.phone.keyframes_seen(), [true]);
    }

    #[test]
    fn a_phone_never_hears_where_the_cats_were_before_it_connected() {
        let mut call = Call::start_from(Phone::with_boxes);
        call.viewer.show_cats("[]");
        call.run_for(Duration::from_secs(1));
        assert_eq!(call.show_cats(CATS), [CATS]);
    }

    /// The phone checks that nothing comes through its second channel.
    #[test]
    fn only_the_channel_for_cats_is_used_and_nothing_that_the_phone_says_matters() {
        let mut call = Call::start_from(|address, now| {
            Phone::offering_with(&["cats", "dogs"], &[Direction::RecvOnly], address, now)
        });
        call.run_for(Duration::from_secs(1));
        assert_eq!(call.show_cats(CATS), [CATS]);
        for text in ["", "[]", "stop"] {
            call.phone.say(text);
            assert_eq!(call.show_cats(CATS), [CATS]);
        }
        call.show(keyframe(0));
        assert_eq!(call.phone.keyframes_seen(), [true]);
    }

    #[test]
    fn a_second_channel_for_cats_that_closes_does_not_silence_the_first() {
        let mut call = Call::start_from(|address, now| {
            Phone::offering_with(&["cats", "cats"], &[Direction::RecvOnly], address, now)
        });
        call.run_for(Duration::from_secs(1));
        call.phone.close_last_channel();
        call.run_for(Duration::from_secs(1));
        assert_eq!(call.show_cats(CATS), [CATS]);
    }

    /// Every open channel makes every packet cost more time, which all viewers share.
    #[test]
    fn a_phone_that_opens_far_more_channels_than_a_page_needs_is_sent_away() {
        let mut call = Call::start_from(|address, now| {
            Phone::offering_with(&["dogs"; 200], &[Direction::RecvOnly], address, now)
        });
        call.run_for(Duration::from_secs(2));
        assert!(!call.viewer.is_connecting(), "it did connect");
        assert!(!call.viewer.is_present());
    }

    #[test]
    fn old_cats_do_not_pile_up_for_a_phone_that_takes_nothing_in() {
        let mut call = Call::with_boxes();
        let old = |index| CATS.replace("0.1", &format!("0.{index}"));
        for index in 0..20_000 {
            call.viewer.show_cats(&old(index));
        }
        let packets = call.viewer.take_packets(); // All lost.
        assert!(packets.len() < 100, "{} packets", packets.len());

        call.show(keyframe(0));
        assert_eq!(call.phone.keyframes_seen(), [true], "video does not wait");
        let mut heard = vec![];
        for _ in 0..25 {
            heard.extend(call.show_cats(CATS));
        }
        let old = heard.iter().filter(|cats| *cats != CATS).count();
        assert!(old < 100, "{old} old lists");
        assert!(heard.ends_with(&[CATS.to_owned()]), "it goes on");
    }

    /// What could not be sent must not count as told.
    #[test]
    fn a_count_from_before_the_phone_connected_is_told_once_it_can_be() {
        let mut call = Call::start_from(Phone::with_count);
        call.viewer.show_count(2);
        call.run_for(Duration::from_secs(1));
        assert!(call.phone.counts.is_empty());

        for _ in 0..2 {
            call.viewer.show_count(2);
            call.run_for(Duration::from_millis(200));
        }
        assert_eq!(call.phone.counts, [r#"{"count":2}"#]);
    }

    #[test]
    fn a_phone_that_opens_its_channel_again_is_told_the_count_again() {
        let mut call = Call::start_from(Phone::with_count);
        call.run_for(Duration::from_secs(1));
        call.viewer.show_count(2);
        call.phone.close_last_channel();
        call.run_for(Duration::from_secs(1));
        call.phone.open_channel("viewers");
        call.run_for(Duration::from_secs(1));
        call.phone.counts.clear();

        call.viewer.show_count(2);
        call.run_for(Duration::from_millis(200));

        assert_eq!(call.phone.counts, [r#"{"count":2}"#]);
    }

    #[test]
    fn stays_while_the_phone_is_connected() {
        let mut call = Call::connected();
        call.run_for(TIME_TO_CONNECT * 2);
        assert!(call.viewer.is_present());
    }

    #[test]
    fn answers_only_so_many_addresses() {
        let mut call = Call::start();
        call.phone.advance(call.now);
        let check = call.phone.outbox[0].contents.to_vec();
        call.run_for(Duration::from_secs(1));
        for port in 6000..7000 {
            let from = SocketAddr::new(call.phone.address.ip(), port);
            assert!(call.viewer.receive(from, &check, call.now), "it is ours");
        }
        call.viewer.advance(call.now);
        let packets = call.viewer.take_packets();
        let answered: HashSet<_> = packets.iter().map(|packet| packet.destination).collect();
        assert_eq!(answered.len(), MOST_ADDRESSES - 1, "one is its own");
    }

    #[test]
    fn leaves_when_the_phone_hangs_up() {
        let mut call = Call::connected();
        call.phone.hang_up();
        call.run_for(Duration::from_secs(1));
        assert!(!call.viewer.is_present());
    }

    #[test]
    fn leaves_when_the_phone_goes_quiet() {
        let mut call = Call::connected();
        call.lose_the_phone_for(Duration::from_secs(5));
        assert!(call.viewer.is_present(), "a short gap is fine");
        call.lose_the_phone_for(Duration::from_secs(30));
        assert!(!call.viewer.is_present());
    }

    #[test]
    fn leaves_when_the_phone_never_connects() {
        let mut call = Call::start();
        assert!(call.viewer.wake_at() <= call.now + TIME_TO_CONNECT);
        call.lose_the_phone_for(TIME_TO_CONNECT);
        assert!(!call.viewer.is_present());
    }

    #[test]
    fn ignores_packets_from_strangers() {
        let mut call = Call::connected();
        let stranger = "192.0.2.3:5000".parse().unwrap();
        for packet in garbage() {
            assert!(!call.viewer.receive(stranger, &packet, call.now));
        }
    }

    #[test]
    fn survives_garbage_from_its_phone() {
        let mut call = Call::connected();
        for packet in garbage() {
            call.viewer.receive(call.phone.address, &packet, call.now);
        }
        call.show(keyframe(0));
        assert_eq!(call.phone.keyframes_seen(), [true]);
    }

    /// Junk that starts like each kind of packet WebRTC uses, and an empty packet.
    fn garbage() -> Vec<Vec<u8>> {
        let (stun, dtls, rtp) = (0, 22, 128);
        let mut packets: Vec<_> = [stun, dtls, rtp].map(|first| vec![first; 100]).into();
        packets.push(vec![]);
        packets
    }

    #[test]
    fn the_answer_names_a_stream_for_the_page_to_play() {
        let (_, offer) = Phone::new(PHONE.parse().unwrap(), Instant::now());
        let (_, answer) =
            Viewer::from_offer(&offer, &[SERVER.parse().unwrap()], Instant::now()).unwrap();
        let stream = answer.lines().find_map(|line| line.strip_prefix("a=msid:"));
        let stream = stream.expect(&answer).split(' ').next().unwrap();
        assert!(!["", "-"].contains(&stream), "{answer}");
    }

    #[test]
    fn an_offer_of_more_than_one_video_is_refused() {
        let now = Instant::now();
        let videos = [Direction::RecvOnly; 2];
        let (_, offer) = Phone::offering(&videos, PHONE.parse().unwrap(), now);
        let viewer = Viewer::from_offer(&offer, &[SERVER.parse().unwrap()], now);
        assert_eq!(viewer.err(), Some(UnusableOffer));
    }

    #[test]
    fn a_phone_that_will_not_receive_video_is_refused() {
        for direction in [Direction::SendOnly, Direction::Inactive] {
            let (_, offer) = Phone::offering(&[direction], PHONE.parse().unwrap(), Instant::now());
            let viewer = Viewer::from_offer(&offer, &[SERVER.parse().unwrap()], Instant::now());
            assert_eq!(viewer.err(), Some(UnusableOffer), "{direction}");
        }
    }
}
