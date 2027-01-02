use std::sync::Arc;

use kittycam::{
    pass::Pass,
    quality::Quality,
    switch::Switch,
    test_pattern,
    viewers::{CannotWatch, Viewers},
};
use tokio::sync::watch;

const OFFER: &str = include_str!("../../api/examples/offer.sdp");
const OFFER_WITH_CATS: &str = include_str!("../../api/examples/offer-with-cats.sdp");

async fn answer_from(addr: &str, offer: &str) -> Result<String, CannotWatch> {
    let camera = Arc::new(test_pattern::start(Switch::default()));
    let (_, no_cats) = watch::channel(vec![]);
    let viewers = Viewers::bind(addr.parse().unwrap(), camera, no_cats)
        .await
        .unwrap();
    viewers.watch(offer, Quality::High, Pass::new()).await
}

#[tokio::test]
async fn the_answer_only_sends_h264_video() {
    let answer = answer_from("127.0.0.1:0", OFFER).await.unwrap();
    assert!(answer.contains("a=sendonly"), "{answer}");
    let codecs: Vec<_> = answer
        .lines()
        .filter(|line| line.starts_with("a=rtpmap:"))
        .filter(|line| !line.contains(" rtx/"))
        .collect();
    assert!(!codecs.is_empty(), "{answer}");
    assert!(
        codecs.iter().all(|line| line.contains(" H264/90000")),
        "{codecs:?}"
    );
}

#[tokio::test]
async fn the_answer_says_where_to_connect() {
    let answer = answer_from("127.0.0.1:0", OFFER).await.unwrap();
    let addresses = candidate_addresses(&answer);
    assert_eq!(addresses.len(), 1, "{answer}");
    assert_eq!(addresses[0].0, "127.0.0.1");
    assert_ne!(addresses[0].1, "0", "the real port, not the requested one");
}

#[tokio::test]
async fn listening_everywhere_still_gives_reachable_addresses() {
    let answer = answer_from("0.0.0.0:0", OFFER).await.unwrap();
    let addresses = candidate_addresses(&answer);
    assert!(!addresses.is_empty(), "{answer}");
    assert!(
        addresses.iter().all(|(ip, _)| ip != "0.0.0.0"),
        "{addresses:?}"
    );
}

#[tokio::test]
async fn unusable_offers_are_refused() {
    let without_h264 = OFFER.replace("H264", "OTHER");
    for offer in ["", "not sdp", without_h264.as_str()] {
        assert_eq!(
            answer_from("127.0.0.1:0", offer).await,
            Err(CannotWatch::UnusableOffer)
        );
    }
}

#[tokio::test]
async fn an_offer_holds_one_video_and_perhaps_one_channel_for_cats() {
    let (start, channel) = OFFER_WITH_CATS.split_once("m=application").unwrap();
    let (session, video) = start.split_once("m=video").unwrap();
    let video = |mid| format!("m=video{video}").replace("a=mid:0", &format!("a=mid:{mid}"));
    let audio = |mid| video(mid).replace("m=video", "m=audio");
    let channel =
        |mid| format!("m=application{channel}").replace("a=mid:1", &format!("a=mid:{mid}"));
    let offer = |sections: &[String]| {
        let mids: String = (0..sections.len()).map(|mid| format!(" {mid}")).collect();
        session.replace("BUNDLE 0 1", &format!("BUNDLE{mids}")) + &sections.concat()
    };

    for usable in [offer(&[video(0)]), offer(&[video(0), channel(1)])] {
        let answer = answer_from("127.0.0.1:0", &usable).await;
        let answer = answer.unwrap_or_else(|_| panic!("refused: {usable}"));
        let kinds = |sdp: &str| sdp.matches("\nm=application").count();
        assert_eq!(kinds(&answer), kinds(&usable), "{answer}");
    }
    for unusable in [
        offer(&[channel(0)]),
        offer(&[video(0), video(1)]),
        offer(&[video(0), audio(1)]),
        offer(&[video(0), channel(1), channel(2)]),
        offer(&[video(0), video(1), channel(2)]),
    ] {
        let answer = answer_from("127.0.0.1:0", &unusable).await;
        assert_eq!(answer, Err(CannotWatch::UnusableOffer), "{unusable}");
    }
}

/// The IP address and port of each candidate in an SDP answer.
fn candidate_addresses(sdp: &str) -> Vec<(String, String)> {
    sdp.lines()
        .filter(|line| line.starts_with("a=candidate:"))
        .map(|line| {
            let fields: Vec<_> = line.split(' ').collect();
            (fields[4].to_owned(), fields[5].to_owned())
        })
        .collect()
}

#[tokio::test]
async fn the_answer_includes_the_public_address_once_known() {
    let camera = Arc::new(test_pattern::start(Switch::default()));
    let (_, no_cats) = watch::channel(vec![]);
    let viewers = Viewers::bind("127.0.0.1:0".parse().unwrap(), camera, no_cats)
        .await
        .unwrap();
    let home = candidate_addresses(
        &viewers
            .watch(OFFER, Quality::High, Pass::new())
            .await
            .unwrap(),
    );

    viewers.set_public_ip("203.0.113.7".parse().unwrap());
    let everywhere = candidate_addresses(
        &viewers
            .watch(OFFER, Quality::High, Pass::new())
            .await
            .unwrap(),
    );
    let public = ("203.0.113.7".to_owned(), home[0].1.clone());
    assert_eq!(everywhere.len(), 2);
    assert!(everywhere.contains(&home[0]) && everywhere.contains(&public));
}
