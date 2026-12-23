//! Keeps the home's domain name pointing at its current address.

mod public_address;
mod update_link;

use std::{
    io,
    net::{IpAddr, Ipv4Addr},
    time::Duration,
};

use tokio::{net::lookup_host, time::sleep};
use url::Url;

use self::public_address::is_public;

const UPDATE_EVERY: Duration = Duration::from_secs(5 * 60);
const RETRY_AFTER: Duration = Duration::from_secs(60);
const LOOK_UP_EVERY: Duration = Duration::from_secs(60);

/// Calls the domain provider's update link now and every five minutes. The provider sees where
/// the call comes from. Never returns.
pub async fn keep_updated(update_link: Url) {
    loop {
        let pause = match update_link::call(&update_link).await {
            Ok(()) => UPDATE_EVERY,
            Err(problem) => {
                // The rest of the link is secret.
                let host = update_link.host_str().unwrap_or_default();
                eprintln!("cannot update the domain name at {host}: {problem}, trying again");
                RETRY_AFTER
            }
        };
        sleep(pause).await;
    }
}

/// Looks up `name` now and every minute, and reports the public address it has. When there is
/// none, whatever was reported before still counts. Never returns.
pub async fn watch_public_ip(name: String, report: impl Fn(Ipv4Addr)) {
    watch(|| look_up(name.clone()), report).await;
}

async fn look_up(name: String) -> io::Result<Vec<IpAddr>> {
    let addresses = lookup_host((name, 0)).await?;
    Ok(addresses.map(|address| address.ip()).collect())
}

async fn watch<Answer>(look_up: impl Fn() -> Answer, report: impl Fn(Ipv4Addr))
where
    Answer: Future<Output = io::Result<Vec<IpAddr>>>,
{
    loop {
        match look_up().await.map(first_public) {
            Ok(Some(ip)) => report(ip),
            Ok(None) => eprintln!("the domain name has no public IPv4 address yet"),
            Err(problem) => eprintln!("cannot look up the domain name: {problem}"),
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
    use std::{cell::RefCell, collections::VecDeque, future::ready};

    use tokio::time::timeout;

    use super::*;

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
        timeout(five_minutes_and_a_bit, watch(look_up, report))
            .await
            .expect_err("it never returns");

        assert!(answers.borrow().is_empty());
        assert_eq!(reported.take(), ["1.1.1.1", "1.0.0.1"]);
    }

    #[tokio::test]
    async fn a_name_that_leads_home_reports_nothing() {
        let report = |ip| panic!("{ip} is not public");
        let watching = tokio::spawn(watch_public_ip("localhost".into(), report));
        sleep(Duration::from_millis(200)).await;
        assert!(!watching.is_finished());
    }
}
