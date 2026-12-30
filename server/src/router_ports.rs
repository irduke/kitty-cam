//! Opens the home router's ports to the server, only while someone may be on their way in.

use std::{convert::Infallible, io, time::Duration};

use tokio::time::timeout;

use crate::{problem_log::ProblemLog, wanted::until};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Protocol {
    Tcp,
    Udp,
}

/// A router that can pass a port on to this machine.
pub trait HomeRouter: Send + Sync + 'static {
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
/// Renewing this often also opens the ports again after the router has restarted, or this machine
/// has a new address.
const RENEW_AFTER: Duration = Duration::from_secs(5 * 60);
const RETRY_AFTER: Duration = Duration::from_secs(60);

/// Keeps `port` open for both protocols while `wanted`, and closed otherwise.
pub async fn guard(
    router: impl HomeRouter,
    port: u16,
    wanted: impl Fn() -> bool + Send,
) -> Infallible {
    let mut log = ProblemLog::default();
    loop {
        let is_wanted = wanted();
        let result = match is_wanted {
            true => open(&router, port).await,
            false => close(&router, port).await,
        };
        let pause = match result {
            Ok(()) => {
                log.solved();
                if is_wanted {
                    RENEW_AFTER
                } else {
                    Duration::MAX
                }
            }
            Err(problem) => {
                let action = if is_wanted { "open" } else { "close" };
                log.log(format!(
                    "cannot {action} port {port} on the router: {problem}, trying again"
                ));
                RETRY_AFTER
            }
        };
        // Either way, it is time to act again.
        let _ = timeout(pause, until(&wanted, !is_wanted)).await;
    }
}

async fn open(router: &impl HomeRouter, port: u16) -> io::Result<()> {
    let tcp = router.open(Protocol::Tcp, port, LEASE).await;
    let udp = router.open(Protocol::Udp, port, LEASE).await;
    tcp.and(udp)
}

async fn close(router: &impl HomeRouter, port: u16) -> io::Result<()> {
    let tcp = router.close(Protocol::Tcp, port).await;
    let udp = router.close(Protocol::Udp, port).await;
    tcp.and(udp)
}
