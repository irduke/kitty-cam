//! Everyone watching right now, and who may join them. Like `Viewer`, it does no networking.

use std::{
    mem,
    net::SocketAddr,
    time::{Instant, SystemTime},
};

use str0m::net::Transmit;

use super::{CannotWatch, viewer::Viewer};
use crate::{camera::Frame, cats::Cat, pass::Pass, quality::Quality};

/// Enough for ten people, each of whom takes two places for a moment when reloading or changing
/// quality, and few enough for a small computer to serve them all smoothly.
const MAX_VIEWERS: usize = 16;

/// A passkey may be shared by a phone and a tablet, each with both Safari and the Home Screen app.
const MAX_VIEWERS_PER_PASS: usize = 4;

#[derive(Default)]
pub struct Audience {
    /// In the order they joined.
    members: Vec<Member>,
    outbox: Vec<Transmit>,
}

struct Member {
    viewer: Viewer,
    quality: Quality,
    pass: Pass,
}

impl Audience {
    /// Lets a viewer in. When there are too many, another with the same pass makes way, so a phone
    /// that keeps reconnecting is never locked out by its own earlier attempts.
    pub fn admit(
        &mut self,
        viewer: Viewer,
        quality: Quality,
        pass: Pass,
        now: Instant,
    ) -> Result<(), CannotWatch> {
        if !pass.is_valid(now) {
            return Err(CannotWatch::NotAllowed);
        }
        let same_phone = self.members.iter().filter(|m| m.pass.is_same_as(&pass));
        let is_at_own_limit = same_phone.count() == MAX_VIEWERS_PER_PASS;
        if is_at_own_limit || self.members.len() == MAX_VIEWERS {
            let leaving = self.least_useful(&pass).ok_or(CannotWatch::NoRoom)?;
            let leaving = self.members.remove(leaving);
            self.outbox.extend(leaving.viewer.hang_up());
        }

        self.members.push(Member {
            viewer,
            quality,
            pass,
        });
        Ok(())
    }

    /// The oldest viewer with this pass that has not connected, or else the oldest that has.
    fn least_useful(&self, pass: &Pass) -> Option<usize> {
        let members = self.members.iter().enumerate();
        members
            .filter(|(_, member)| member.pass.is_same_as(pass))
            .min_by_key(|(_, member)| !member.viewer.is_connecting())
            .map(|(index, _)| index)
    }

    /// Sends everybody away. The packets that tell them so go out with the next `advance`.
    pub fn hang_up_all(&mut self) {
        self.dismiss(|_| true);
    }

    pub fn watches(&self, quality: Quality) -> bool {
        self.members.iter().any(|member| member.quality == quality)
    }

    /// `wall_clock` is the time of day at `now`.
    pub fn show(&mut self, quality: Quality, frame: &Frame, now: Instant, wall_clock: SystemTime) {
        for viewer in self.viewers_of(quality) {
            viewer.show(frame, now, wall_clock);
        }
    }

    /// Tells every phone that wants to know where the cats are now.
    pub fn show_cats(&mut self, cats: &[Cat]) {
        let cats = serde_json::to_string(cats).expect("a list of numbers is always JSON");
        for member in &mut self.members {
            member.viewer.show_cats(&cats);
        }
    }

    pub fn skip_to_keyframe(&mut self, quality: Quality) {
        for viewer in self.viewers_of(quality) {
            viewer.skip_to_keyframe();
        }
    }

    fn viewers_of(&mut self, quality: Quality) -> impl Iterator<Item = &mut Viewer> {
        let members = self.members.iter_mut();
        members
            .filter(move |member| member.quality == quality)
            .map(|member| &mut member.viewer)
    }

    /// Gives the packet to the viewer whose phone sent it, if any. The newest comes first, because
    /// a page that is loaded again may call from the address that its previous viewer still claims.
    pub fn receive(&mut self, from: SocketAddr, packet: &[u8], now: Instant) {
        for member in self.members.iter_mut().rev() {
            if member.viewer.receive(from, packet, now) {
                return;
            }
        }
    }

    /// When to call `advance`, if nothing else happens first.
    pub fn wake_at(&self) -> Option<Instant> {
        self.members
            .iter()
            .map(|member| member.viewer.wake_at())
            .min()
    }

    /// Brings every viewer up to date, sends away those whose pass is no longer valid, forgets
    /// those who have gone, and tells the rest how many are watching. Returns the packets to send.
    pub fn advance(&mut self, now: Instant) -> Vec<Transmit> {
        self.dismiss(|member| !member.pass.is_valid(now));
        for member in &mut self.members {
            member.viewer.advance(now);
        }
        let gone = self.members.extract_if(.., |m| !m.viewer.is_present());
        self.outbox
            .extend(gone.flat_map(|mut member| member.viewer.take_packets()));
        let count = self.phones_watching();
        for member in &mut self.members {
            member.viewer.show_count(count);
            self.outbox.extend(member.viewer.take_packets());
        }
        mem::take(&mut self.outbox)
    }

    /// How many different passes are connected. One phone may have two calls for a moment.
    fn phones_watching(&self) -> usize {
        let connected = self.members.iter().filter(|m| !m.viewer.is_connecting());
        let mut passes: Vec<&Pass> = vec![];
        for member in connected {
            if !passes.iter().any(|pass| pass.is_same_as(&member.pass)) {
                passes.push(&member.pass);
            }
        }
        passes.len()
    }

    fn dismiss(&mut self, is_leaving: impl Fn(&Member) -> bool) {
        let leaving = self.members.extract_if(.., |member| is_leaving(member));
        self.outbox
            .extend(leaving.flat_map(|member| member.viewer.hang_up()));
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::viewers::testing::{Phone, change, christmas, keyframe, rtp_time};

    const SERVER: &str = "192.0.2.1:8080";

    /// In which the audience advances once.
    const ONE_TURN: Duration = Duration::from_millis(5);

    /// An audience and the phones that ever joined it, on a perfect network.
    struct Party {
        phone: fn(SocketAddr, Instant) -> (Phone, String),
        audience: Audience,
        phones: Vec<Phone>,
        now: Instant,
        wall_clock: SystemTime,
    }

    impl Party {
        fn new() -> Self {
            Self::of(Phone::new)
        }

        fn of(phone: fn(SocketAddr, Instant) -> (Phone, String)) -> Self {
            Self {
                phone,
                audience: Audience::default(),
                phones: vec![],
                now: Instant::now(),
                wall_clock: christmas(),
            }
        }

        /// Returns the index of the phone that asked to join.
        fn invite(&mut self, pass: &Pass) -> Result<usize, CannotWatch> {
            self.invite_to(Quality::High, pass)
        }

        fn invite_to(&mut self, quality: Quality, pass: &Pass) -> Result<usize, CannotWatch> {
            let index = self.phones.len();
            let address = SocketAddr::from(([198, 51, 100, 1], 5000 + index as u16));
            let (phone, viewer) = self.call_from(address);
            self.phones.push(phone);
            self.audience
                .admit(viewer, quality, pass.clone(), self.now)?;
            Ok(index)
        }

        /// The phone goes away without a word, and calls again from the same address.
        fn reload(&mut self, index: usize, pass: &Pass) {
            let (phone, viewer) = self.call_from(self.phones[index].address);
            self.phones[index] = phone;
            self.audience
                .admit(viewer, Quality::High, pass.clone(), self.now)
                .unwrap();
            self.run_for(Duration::from_millis(500));
        }

        fn call_from(&self, address: SocketAddr) -> (Phone, Viewer) {
            let (mut phone, offer) = (self.phone)(address, self.now);
            let addresses = [SERVER.parse().unwrap()];
            let (viewer, answer) = Viewer::from_offer(&offer, &addresses, self.now).unwrap();
            phone.accept(&answer);
            (phone, viewer)
        }

        fn watch(&mut self, pass: &Pass) -> usize {
            let index = self.invite(pass).unwrap();
            self.run_for(Duration::from_millis(500));
            index
        }

        fn run_for(&mut self, time: Duration) {
            let end = self.now + time;
            while self.now < end {
                self.now += ONE_TURN;
                self.wall_clock += ONE_TURN;
                for phone in &mut self.phones {
                    phone.advance(self.now);
                    for packet in mem::take(&mut phone.outbox) {
                        self.audience
                            .receive(phone.address, &packet.contents, self.now);
                    }
                }
                self.deliver();
            }
        }

        fn deliver(&mut self) {
            for packet in self.audience.advance(self.now) {
                let phone = self.phones.iter_mut();
                let phone = phone.into_iter().find(|p| p.address == packet.destination);
                let from = SERVER.parse().unwrap();
                phone.unwrap().receive(from, &packet.contents, self.now);
            }
        }

        /// Which phones hear where the cats are now, exactly as in the example.
        fn who_hears_of_cats(&mut self) -> Vec<usize> {
            let cat = Cat {
                x: 0.1,
                y: 0.2,
                width: 0.3,
                height: 0.4,
            };
            let example = include_str!("../../../api/examples/cats.json").trim();
            self.audience.show_cats(&[cat]);
            self.run_for(Duration::from_millis(33));
            (0..self.phones.len())
                .filter(|index| mem::take(&mut self.phones[*index].cats) == [example])
                .collect()
        }

        /// What the phone has been told about how many are watching, since it was last asked.
        fn counts(&mut self, index: usize) -> Vec<String> {
            mem::take(&mut self.phones[index].counts)
        }

        /// Which phones get the next picture.
        fn who_sees(&mut self, frame: Frame) -> Vec<usize> {
            self.who_sees_in(Quality::High, frame)
        }

        fn who_sees_in(&mut self, quality: Quality, frame: Frame) -> Vec<usize> {
            let before: Vec<_> = self.phones.iter().map(|p| p.pictures.len()).collect();
            self.audience
                .show(quality, &frame, self.now, self.wall_clock);
            self.run_for(Duration::from_millis(33));
            (0..self.phones.len())
                .filter(|index| self.phones[*index].pictures.len() > before[*index])
                .collect()
        }
    }

    #[test]
    fn revoking_a_pass_cuts_every_viewer_with_it_and_nobody_else() {
        let mut party = Party::new();
        let (lost, kept) = (Pass::new(), Pass::new());
        let one = party.watch(&lost);
        let other = party.watch(&kept);
        let two = party.watch(&lost);
        assert_eq!(party.who_sees(keyframe(0)), [one, other, two]);

        lost.revoke();

        assert_eq!(party.who_sees(change(1)), [other]);
        assert!(party.phones[one].has_been_hung_up_on);
        assert!(party.phones[two].has_been_hung_up_on);
        assert!(!party.phones[other].has_been_hung_up_on);
    }

    #[test]
    fn each_viewer_sees_only_the_quality_that_it_asked_for() {
        let mut party = Party::new();
        // The same phone may watch in both for a moment, while it changes.
        let pass = Pass::new();
        let [high, low] =
            [Quality::High, Quality::Low].map(|quality| party.invite_to(quality, &pass).unwrap());
        party.run_for(Duration::from_millis(500));

        assert_eq!(party.who_sees_in(Quality::High, keyframe(0)), [high]);
        assert_eq!(party.who_sees_in(Quality::Low, keyframe(1)), [low]);

        party.audience.skip_to_keyframe(Quality::Low);
        assert_eq!(party.who_sees_in(Quality::High, change(2)), [high]);
        assert!(party.who_sees_in(Quality::Low, change(3)).is_empty());
        assert_eq!(party.who_sees_in(Quality::Low, keyframe(4)), [low]);
    }

    #[test]
    fn every_phone_hears_of_the_cats_until_its_pass_is_revoked() {
        let mut party = Party::of(Phone::with_boxes);
        let lost = Pass::new();
        let high = party.watch(&Pass::new());
        let low = party.invite_to(Quality::Low, &Pass::new()).unwrap();
        let revoked = party.watch(&lost);
        assert_eq!(party.who_hears_of_cats(), [high, low, revoked]);

        lost.revoke();

        assert_eq!(party.who_hears_of_cats(), [high, low]);
    }

    #[test]
    fn every_phone_is_told_how_many_are_watching_once_per_change() {
        let mut party = Party::of(Phone::with_count);
        let lost = Pass::new();
        let one = party.watch(&Pass::new());
        assert_eq!(party.counts(one), [count(1)]);

        let other = party.invite_to(Quality::Low, &lost).unwrap();
        party.run_for(Duration::from_millis(500));
        let example = include_str!("../../../api/examples/viewers.json").trim();
        assert_eq!(party.counts(one), [example]);
        assert_eq!(party.counts(other), [example]);
        party.run_for(Duration::from_secs(3));
        assert!(party.counts(one).is_empty(), "nothing has changed");

        lost.revoke();
        party.run_for(ONE_TURN);

        assert_eq!(party.counts(one), [count(1)]);
        assert!(party.counts(other).is_empty());
    }

    #[test]
    fn a_phone_that_hangs_up_stops_counting() {
        let mut party = Party::of(Phone::with_count);
        let one = party.watch(&Pass::new());
        let other = party.watch(&Pass::new());
        party.counts(one);

        party.phones[other].hang_up();
        party.run_for(ONE_TURN);

        assert_eq!(party.counts(one), [count(1)]);
    }

    /// As for a moment when a phone reloads or changes quality.
    #[test]
    fn two_calls_of_one_phone_count_once() {
        let mut party = Party::of(Phone::with_count);
        let pass = Pass::new();
        let high = party.watch(&pass);
        let low = party.invite_to(Quality::Low, &pass).unwrap();
        party.run_for(Duration::from_millis(500));

        assert_eq!(party.counts(high), [count(1)]);
        assert_eq!(party.counts(low), [count(1)]);
    }

    #[test]
    fn a_viewer_does_not_count_before_it_connects() {
        let mut party = Party::of(Phone::with_count);
        let one = party.watch(&Pass::new());
        // Its phone never hears the answer.
        let (_, connecting) = party.call_from("198.51.100.2:5000".parse().unwrap());
        party
            .audience
            .admit(connecting, Quality::High, Pass::new(), party.now)
            .unwrap();
        party.run_for(Duration::from_millis(500));

        assert_eq!(party.counts(one), [count(1)]);
    }

    fn count(count: usize) -> String {
        format!(r#"{{"count":{count}}}"#)
    }

    #[test]
    fn a_phone_that_joins_later_gets_the_same_time_for_the_same_picture() {
        let mut party = Party::new();
        let early = party.watch(&Pass::new());
        let began = party.wall_clock;
        party.who_sees(keyframe(0));
        let late = party.watch(&Pass::new());

        let picture = keyframe(20);
        let taken = began + picture.timestamp;
        party.run_for(taken.duration_since(party.wall_clock).unwrap());
        assert_eq!(party.who_sees(picture), [early, late]);

        for phone in [early, late] {
            let latest = party.phones[phone].rtp_times().pop();
            assert_eq!(latest, Some(rtp_time(taken)));
        }
    }

    #[test]
    fn ten_people_can_watch_while_some_of_them_reload_or_change_quality() {
        let mut party = Party::new();
        let people = [(); 10].map(|()| Pass::new());
        for person in &people {
            party.watch(person);
        }
        for person in &people[..5] {
            party.watch(person);
        }
        assert_eq!(party.who_sees(keyframe(0)).len(), 15);
    }

    /// Such as Safari and the Home Screen app, or a page that was just loaded again.
    #[test]
    fn two_calls_from_one_phone_can_connect_at_the_same_time() {
        let mut party = Party::new();
        let pass = Pass::new();
        let calls = [(); 2].map(|()| party.invite(&pass).unwrap());
        party.run_for(Duration::from_millis(500));
        assert_eq!(party.who_sees(keyframe(0)), calls);
    }

    #[test]
    fn a_phone_that_calls_again_from_the_same_address_is_answered() {
        let mut party = Party::new();
        let pass = Pass::new();
        let phone = party.watch(&pass);
        party.reload(phone, &pass);
        assert_eq!(party.who_sees(keyframe(0)), [phone]);
    }

    #[test]
    fn a_viewer_is_sent_away_when_its_time_is_up() {
        let mut party = Party::new();
        let phone = Pass::new();
        let brief = phone.ending_in(Duration::from_secs(5));
        let (early, late) = (party.watch(&brief), party.watch(&phone));
        party.run_for(Duration::from_secs(3));
        assert_eq!(party.who_sees(keyframe(0)), [early, late]);

        party.run_for(Duration::from_secs(2));

        assert_eq!(party.who_sees(change(1)), [late]);
        assert!(party.phones[early].has_been_hung_up_on);
        assert_eq!(party.invite(&brief), Err(CannotWatch::NotAllowed));
    }

    #[test]
    fn a_revoked_pass_does_not_let_anyone_in() {
        let mut party = Party::new();
        let pass = Pass::new();
        pass.revoke();
        assert_eq!(party.invite(&pass), Err(CannotWatch::NotAllowed));
    }

    #[test]
    fn a_pass_revoked_while_connecting_never_shows_anything() {
        let mut party = Party::new();
        let pass = Pass::new();
        party.invite(&pass).unwrap();
        pass.revoke();
        party.run_for(Duration::from_secs(1));
        assert!(party.who_sees(keyframe(0)).is_empty());
    }

    #[test]
    fn there_is_a_limit_that_revoked_and_gone_viewers_do_not_count_towards() {
        let mut party = Party::new();
        let passes: Vec<_> = (0..MAX_VIEWERS).map(|_| Pass::new()).collect();
        for pass in &passes {
            party.watch(pass);
        }
        assert_eq!(party.invite(&Pass::new()), Err(CannotWatch::NoRoom));
        passes[3].revoke();
        party.deliver();
        assert!(party.invite(&Pass::new()).is_ok());
    }

    #[test]
    fn someone_already_watching_can_reconnect_when_it_is_full() {
        let mut party = Party::new();
        let pass = Pass::new();
        let first = party.watch(&pass);
        for _ in 1..MAX_VIEWERS {
            party.watch(&Pass::new());
        }
        let again = party.watch(&pass);
        let seen_by = party.who_sees(keyframe(0));
        assert!(seen_by.contains(&again) && !seen_by.contains(&first));
        assert_eq!(seen_by.len(), MAX_VIEWERS);
    }

    #[test]
    fn offers_that_never_connect_push_nobody_out() {
        let mut party = Party::new();
        let flooding = Pass::new();
        let other = party.watch(&Pass::new());
        let same_phone = party.watch(&flooding);
        for _ in 0..50 {
            party.invite(&flooding).unwrap();
            assert!(party.audience.members.len() <= 1 + MAX_VIEWERS_PER_PASS);
        }
        let seen_by = party.who_sees(keyframe(0));
        assert!(seen_by.contains(&other) && seen_by.contains(&same_phone));
    }

    #[test]
    fn devices_that_share_a_passkey_watch_together_until_the_oldest_makes_way() {
        let mut party = Party::new();
        let pass = Pass::new();
        let oldest = party.watch(&pass);
        let others = [(); 3].map(|()| party.watch(&pass));
        assert_eq!(party.who_sees(keyframe(0)).len(), 4);
        let newest = party.watch(&pass);
        assert_eq!(
            party.who_sees(keyframe(30)),
            [others.as_slice(), &[newest]].concat()
        );
        assert!(party.phones[oldest].has_been_hung_up_on);
    }

    #[test]
    fn viewers_who_have_gone_are_forgotten() {
        let mut party = Party::new();
        party.invite(&Pass::new()).unwrap();
        assert!(party.audience.wake_at().is_some());
        party.audience.advance(party.now + Duration::from_secs(60));
        assert!(party.audience.members.is_empty(), "it never connected");
        assert_eq!(party.audience.wake_at(), None);
    }
}
