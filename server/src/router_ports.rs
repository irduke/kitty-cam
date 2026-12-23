//! Opens the home router's ports to the Pi, only while someone may be on their way in.

use std::{io, time::Duration};

use tokio::time::{sleep, timeout};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Protocol {
    Tcp,
    Udp,
}

/// A router that can pass a port on to this machine.
pub trait Router: Send + Sync + 'static {
    /// Opens the port for `lease`. Opening an open port renews it.
    fn open(
        &self,
        protocol: Protocol,
        port: u16,
        lease: Duration,
    ) -> impl Future<Output = io::Result<()>> + Send;

    fn close(&self, protocol: Protocol, port: u16) -> impl Future<Output = io::Result<()>> + Send;
}

/// How long the ports stay open if this machine dies.
const LEASE: Duration = Duration::from_secs(60 * 60);
const REPEAT_AFTER: Duration = Duration::from_secs(30 * 60);
const RETRY_AFTER: Duration = Duration::from_secs(60);
const CHECK_EVERY: Duration = Duration::from_secs(1);

/// Keeps `port` open for both protocols while `wanted`, and closed otherwise. Never returns.
pub async fn guard(router: impl Router, port: u16, wanted: impl Fn() -> bool + Send) {
    loop {
        let is_wanted = wanted();
        let result = match is_wanted {
            true => open(&router, port).await,
            false => close(&router, port).await,
        };
        let pause = match result {
            Ok(()) => REPEAT_AFTER,
            Err(problem) => {
                let action = if is_wanted { "open" } else { "close" };
                eprintln!("cannot {action} port {port} on the router: {problem}, trying again");
                RETRY_AFTER
            }
        };
        let until_changed = async {
            while wanted() == is_wanted {
                sleep(CHECK_EVERY).await;
            }
        };
        // Either way, it is time to act again.
        let _ = timeout(pause, until_changed).await;
    }
}

async fn open(router: &impl Router, port: u16) -> io::Result<()> {
    let tcp = router.open(Protocol::Tcp, port, LEASE).await;
    let udp = router.open(Protocol::Udp, port, LEASE).await;
    tcp.and(udp)
}

/// Closes `port` for both protocols. Call this before the service ends, once `guard` has been
/// dropped.
pub async fn close(router: &impl Router, port: u16) -> io::Result<()> {
    let tcp = router.close(Protocol::Tcp, port).await;
    let udp = router.close(Protocol::Udp, port).await;
    tcp.and(udp)
}
