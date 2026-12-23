use std::{
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering::SeqCst},
    },
    time::Duration,
};

use axum::{Router, http::StatusCode, routing::get};
use kittycam::domain_name::keep_updated;
use tokio::{net::TcpListener, time::sleep};

/// A domain provider whose first calls fail, and the number of calls it has had.
async fn provider(failures: usize) -> (String, Arc<AtomicUsize>) {
    let calls = Arc::new(AtomicUsize::new(0));
    let counted = Arc::clone(&calls);
    let answer = move || async move {
        match counted.fetch_add(1, SeqCst) < failures {
            true => StatusCode::INTERNAL_SERVER_ERROR,
            false => StatusCode::OK,
        }
    };
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let app = Router::new().route("/update", get(answer));
    tokio::spawn(async move { axum::serve(listener, app).await });
    (
        format!("http://{address}/update?domains=cam&token=secret"),
        calls,
    )
}

#[tokio::test]
async fn updates_straight_away_but_not_constantly() {
    let (link, calls) = provider(0).await;
    tokio::spawn(keep_updated(link.parse().unwrap()));
    sleep(Duration::from_secs(1)).await;
    assert_eq!(calls.load(SeqCst), 1);
}

#[tokio::test]
async fn a_failure_is_not_the_end_nor_the_start_of_a_flood() {
    let (link, calls) = provider(usize::MAX).await;
    let updating = tokio::spawn(keep_updated(link.parse().unwrap()));
    sleep(Duration::from_secs(1)).await;
    assert_eq!(calls.load(SeqCst), 1);
    assert!(!updating.is_finished());
}
