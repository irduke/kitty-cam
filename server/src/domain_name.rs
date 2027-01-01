//! Keeps the home's domain name pointing at its current address.

mod public_address;
mod public_ipv6;
mod update_link;

use std::{
    io,
    net::{IpAddr, Ipv4Addr, Ipv6Addr},
    sync::{Mutex, PoisonError},
    time::Duration,
};

use tokio::{net::lookup_host, time::sleep};
use url::Url;

use self::public_address::is_public;
pub use self::update_link::parse as parse_update_link;
use crate::problem_log::ProblemLog;

const UPDATE_EVERY: Duration = Duration::from_secs(5 * 60);
const RETRY_AFTER: Duration = Duration::from_secs(60);
const LOOK_UP_EVERY: Duration = Duration::from_secs(60);

/// Calls the domain provider's update link now and every five minutes. The provider sees where
/// the call comes from, and is told this machine's IPv6 address if the link asks for it. Never
/// returns.
pub async fn keep_updated(update_link: Url) {
    keep_updated_with(update_link, public_ipv6::find).await;
}

async fn keep_updated_with(update_link: Url, find_ipv6: impl Fn() -> Option<Ipv6Addr>) {
    // The rest of the link is secret.
    let host = update_link.host_str().unwrap_or_default();
    let log = Mutex::new(ProblemLog::default());
    let find_and_tell = || {
        let found = find_ipv6();
        let mut log = log.lock().unwrap_or_else(PoisonError::into_inner);
        match found {
            Some(_) => log.solved(),
            None => log.log("this machine has no public IPv6 address for the update link".into()),
        }
        found
    };
    keep_calling(host, || {
        let links = update_link::filled_in(&update_link, find_and_tell);
        async move {
            // One that fails does not stop the next. The first problem is the one to tell.
            let mut result = Ok(());
            for link in &links {
                result = result.and(update_link::call(link).await);
            }
            result
        }
    })
    .await;
}

async fn keep_calling<Answer>(host: &str, call: impl Fn() -> Answer)
where
    Answer: Future<Output = Result<(), String>>,
{
    let mut log = ProblemLog::default();
    loop {
        let pause = match call().await {
            Ok(()) => {
                log.solved();
                UPDATE_EVERY
            }
            Err(problem) => {
                log.log(format!(
                    "cannot update the domain name at {host}: {problem}, trying again"
                ));
                RETRY_AFTER
            }
        };
        sleep(pause).await;
    }
}

pub async fn look_up(name: String) -> io::Result<Vec<IpAddr>> {
    let addresses = lookup_host((name, 0)).await?;
    Ok(addresses.map(|address| address.ip()).collect())
}

/// Looks up the home's name now and every minute, and reports the public address it has. When there
/// is none, whatever was reported before still counts. Never returns.
pub async fn watch_public_ip<Answer>(look_up: impl Fn() -> Answer, report: impl Fn(Ipv4Addr))
where
    Answer: Future<Output = io::Result<Vec<IpAddr>>>,
{
    let mut log = ProblemLog::default();
    loop {
        match look_up().await.map(first_public) {
            Ok(Some(ip)) => {
                log.solved();
                report(ip);
            }
            Ok(None) => log.log("the domain name has no public IPv4 address yet".into()),
            Err(problem) => log.log(format!("cannot look up the domain name: {problem}")),
        }
        sleep(LOOK_UP_EVERY).await;
    }
}

fn first_public(addresses: Vec<IpAddr>) -> Option<Ipv4Addr> {
    addresses.into_iter().find_map(|ip| match ip {
        IpAddr::V4(ip) => is_public(ip).then_some(ip),
        IpAddr::V6(_) => None,
    })
}

#[cfg(test)]
mod tests {
    use std::{
        cell::{Cell, RefCell},
        collections::VecDeque,
        future::ready,
        sync::Arc,
    };

    use axum::{Router, extract::RawQuery, routing::get};
    use tokio::{net::TcpListener, sync::mpsc, time, time::timeout};

    use super::*;

    const MINUTE: Duration = Duration::from_secs(60);

    #[tokio::test(start_paused = true)]
    async fn the_provider_is_called_every_five_minutes_and_sooner_after_a_failure() {
        for (answer, minutes_between) in [(Ok(()), 5), (Err("no answer".to_owned()), 1)] {
            let calls = Cell::new(0_i32);
            let call = || {
                calls.set(calls.get() + 1);
                ready(answer.clone())
            };
            let calling = timeout(MINUTE * 60, keep_calling("example.com", call));
            calling.await.expect_err("it never returns");
            assert!((calls.get() - 60 / minutes_between).abs() <= 1, "{calls:?}");
        }
    }

    /// A domain provider that tells what each call asked for, and gives each the same answer.
    async fn provider(answer: &'static str) -> (Url, mpsc::UnboundedReceiver<String>) {
        let (calls, called) = mpsc::unbounded_channel();
        let answer = move |RawQuery(query): RawQuery| async move {
            calls.send(query.unwrap_or_default()).unwrap();
            answer
        };
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let app = Router::new().route("/update", get(answer));
        tokio::spawn(async move { axum::serve(listener, app).await });
        let link = format!("http://{address}/update?token=secret&ipv6={{ipv6}}");
        (link.parse().unwrap(), called)
    }

    async fn next(called: &mut mpsc::UnboundedReceiver<String>) -> String {
        let call = timeout(Duration::from_secs(5), called.recv()).await;
        call.expect("the provider is called").unwrap()
    }

    /// Skips the wait for the next round, once the calls of this one have been answered.
    async fn five_minutes_later() {
        sleep(Duration::from_secs(1)).await;
        time::pause();
        time::advance(UPDATE_EVERY).await;
        time::resume();
    }

    #[tokio::test]
    async fn the_provider_gets_the_ipv6_address_that_the_machine_has_at_each_call() {
        let (link, mut called) = provider("OK").await;
        let address = Arc::new(Mutex::new("2606:4700::1".parse().unwrap()));
        let current = Arc::clone(&address);
        let find = move || Some(*current.lock().unwrap());
        tokio::spawn(keep_updated_with(link, find));
        // IPv4 first: a provider may not look for it in a call that names an IPv6 address.
        assert_eq!(next(&mut called).await, "token=secret&ipv6=");
        assert_eq!(next(&mut called).await, "token=secret&ipv6=2606:4700::1");

        *address.lock().unwrap() = "2606:4700::2".parse().unwrap();
        five_minutes_later().await;
        assert_eq!(next(&mut called).await, "token=secret&ipv6=");
        assert_eq!(next(&mut called).await, "token=secret&ipv6=2606:4700::2");
    }

    #[tokio::test]
    async fn a_refused_call_does_not_keep_the_ipv6_address_from_the_provider() {
        let (link, mut called) = provider("KO").await;
        tokio::spawn(keep_updated_with(link, || "2606:4700::1".parse().ok()));
        assert_eq!(next(&mut called).await, "token=secret&ipv6=");
        assert_eq!(next(&mut called).await, "token=secret&ipv6=2606:4700::1");
    }

    #[tokio::test]
    async fn without_an_ipv6_address_the_provider_is_still_called() {
        let (link, mut called) = provider("OK").await;
        tokio::spawn(keep_updated_with(link, || None));
        assert_eq!(next(&mut called).await, "token=secret&ipv6=");
        five_minutes_later().await;
        assert_eq!(next(&mut called).await, "token=secret&ipv6=");
        assert!(called.is_empty());
    }

    #[tokio::test(start_paused = true)]
    async fn only_public_addresses_are_reported() {
        let answers = RefCell::new(VecDeque::from([
            Err(io::Error::other("no network yet")),
            Ok(vec!["192.168.1.20", "2606:4700::1111"]),
            Ok(vec!["192.168.1.20", "1.1.1.1"]),
            Err(io::Error::other("the network is down")),
            Ok(vec![]),
            Ok(vec!["1.0.0.1"]),
        ]));
        let look_up = || {
            let answer = answers.borrow_mut().pop_front().unwrap();
            ready(answer.map(|ips| ips.iter().map(|ip| ip.parse().unwrap()).collect()))
        };
        let reported = RefCell::new(vec![]);
        let report = |ip: Ipv4Addr| reported.borrow_mut().push(ip.to_string());

        let five_minutes_and_a_bit = LOOK_UP_EVERY * 11 / 2;
        timeout(five_minutes_and_a_bit, watch_public_ip(look_up, report))
            .await
            .expect_err("it never returns");

        assert!(answers.borrow().is_empty());
        assert_eq!(reported.take(), ["1.1.1.1", "1.0.0.1"]);
    }

    #[tokio::test]
    async fn a_name_that_leads_home_reports_nothing() {
        let report = |ip| panic!("{ip} is not public");
        let watching = tokio::spawn(watch_public_ip(|| look_up("localhost".into()), report));
        sleep(Duration::from_millis(200)).await;
        assert!(!watching.is_finished());
    }
}
