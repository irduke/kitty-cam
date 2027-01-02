//! What whoever may use the socket for filming can ask for, and is told.

use std::{future::pending, sync::Arc, time::Duration};

use kittycam::{
    camera::{Camera, LiveCamera},
    film_command::{Desk, Request},
    switch::Switch,
    viewers::Viewers,
};
use tokio::{
    sync::watch,
    time::{Instant, sleep, timeout},
};

const ROOT: u32 = 0;
const CLAUDE: u32 = 1000;
const SOMEONE_ELSE: u32 = 1001;
const HOUR: Duration = Duration::from_secs(60 * 60);

/// A camera at rest, and whether it has to film in high quality.
async fn resting_camera() -> (Viewers, watch::Receiver<bool>) {
    let mut watched = None;
    let camera = LiveCamera::start(Switch::default(), |frames, heard| {
        watched = Some(heard.high);
        async move {
            let _still_works = frames;
            pending().await
        }
    });
    let mut watched = watched.unwrap();
    let viewers = serve(camera).await;
    hears(&mut watched, false).await;
    (viewers, watched)
}

#[tokio::test(start_paused = true)]
async fn a_camera_that_is_turned_off_is_not_filmed_with() {
    let switch = Switch::default();
    let camera = LiveCamera::start(switch.clone(), async |frames, _watched| {
        let _still_works = frames;
        pending().await
    });
    let desk = Desk::new(serve(camera).await);
    switch.turn(false).await.1.unwrap();

    let answer = desk.answer(CLAUDE, Request { minutes: 3 }).await;

    let refusal = "The camera is turned off. Turn it on in the app.";
    assert_eq!(answer, Err(refusal.to_owned()));
}

async fn serve(camera: impl Camera) -> Viewers {
    let (_, no_cats) = watch::channel(vec![]);
    let address = "127.0.0.1:0".parse().unwrap();
    let viewers = Viewers::bind(address, Arc::new(camera), no_cats).await;
    viewers.unwrap()
}

async fn hears(watched: &mut watch::Receiver<bool>, expected: bool) {
    let heard = timeout(HOUR, watched.wait_for(|watched| *watched == expected)).await;
    heard.expect("the camera is told").unwrap();
}

#[tokio::test(start_paused = true)]
async fn it_films_for_as_many_minutes_as_asked() {
    let (viewers, mut watched) = resting_camera().await;
    let desk = Desk::new(viewers);
    for (minutes, reply) in [
        (1, "Filming for 1 min."),
        (3, "Filming for 3 min."),
        (10, "Filming for 10 min."),
    ] {
        let asked = Instant::now();
        let answer = desk.answer(CLAUDE, Request { minutes }).await;
        assert_eq!(answer.as_deref(), Ok(reply));
        hears(&mut watched, true).await;
        hears(&mut watched, false).await;
        assert_eq!(asked.elapsed().as_secs(), u64::from(minutes) * 60);
    }
}

/// Whoever may open the socket can write to it without our command line.
#[tokio::test(start_paused = true)]
async fn the_service_refuses_other_times_too() {
    let (viewers, mut watched) = resting_camera().await;
    let desk = Desk::new(viewers);
    for minutes in [0, 11, u8::MAX] {
        let answer = desk.answer(CLAUDE, Request { minutes }).await;
        assert!(answer.is_err(), "{minutes}: {answer:?}");
        let films = timeout(HOUR, watched.wait_for(|watched| *watched)).await;
        assert!(films.is_err(), "it films anyway: {minutes}");
    }
}

/// Each request is a line in the log, so nobody may send them without end.
#[tokio::test(start_paused = true)]
async fn everybody_but_root_shares_a_limit() {
    let (viewers, _watched) = resting_camera().await;
    let desk = Desk::new(viewers);
    let ask = async |uid| desk.answer(uid, Request { minutes: 1 }).await;
    for uid in [CLAUDE, SOMEONE_ELSE].repeat(10) {
        assert!(ask(uid).await.is_ok());
    }
    let refusal = Err("Too many requests to film. Try again in 1 min.".to_owned());
    assert_eq!(ask(CLAUDE).await, refusal);
    assert!(ask(ROOT).await.is_ok());
    sleep(Duration::from_secs(59)).await;
    assert!(ask(CLAUDE).await.is_err());
    sleep(Duration::from_secs(1)).await;
    assert!(ask(CLAUDE).await.is_ok(), "one more after a minute");
    assert!(ask(SOMEONE_ELSE).await.is_err());
}

#[tokio::test]
async fn a_camera_that_has_stopped_is_an_error() {
    let viewers = serve(LiveCamera::start(Switch::default(), async |_, _| {})).await;
    viewers.stopped().await;
    let answer = Desk::new(viewers)
        .answer(CLAUDE, Request { minutes: 1 })
        .await;
    let problem = answer.expect_err("it cannot film");
    assert!(problem.contains("camera"), "{problem}");
}
