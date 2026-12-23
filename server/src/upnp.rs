//! Asks the home router to open ports over UPnP, which most routers understand.

#[cfg(test)]
mod fake_gateway;

use std::{
    io,
    net::{IpAddr, SocketAddr},
    sync::Arc,
    time::Duration,
};

use igd_next::{
    AddPortError, PortMappingEntry, PortMappingProtocol, RemovePortError, SearchOptions,
    aio::{
        Gateway,
        tokio::{Tokio, search_gateway},
    },
};
use tokio::{net::UdpSocket, sync::Mutex};

use crate::router_ports::{Protocol, Router};

/// How the open ports are listed on the router's own settings page.
const DESCRIPTION: &str = "kitty-cam";
const FOR_GOOD: u32 = 0;
/// The router wants a permanent lease, and the port is taken.
const REASONS_TO_TRY_AGAIN: usize = 2;
/// Routers have far fewer, so one that claims more is not making sense.
const MOST_MAPPINGS: u32 = 200;
const LONGEST_PROBLEM: usize = 200;

/// The home router, wherever it is. Clones share what is known about it.
#[derive(Clone)]
pub struct UpnpRouter {
    search_address: SocketAddr,
    trusted: Vec<IpAddr>,
    /// The router, unless it has not been found yet or has stopped answering.
    found: Arc<Mutex<Option<Gateway<Tokio>>>>,
}

impl Default for UpnpRouter {
    fn default() -> Self {
        let usual = SearchOptions::default();
        Self::searching(usual.broadcast_address, usual.allowed_gateway_ips)
    }
}

impl UpnpRouter {
    /// Searches at `search_address`, and believes a router that says it is at one of the
    /// `trusted` addresses even if the answer came from elsewhere.
    fn searching(search_address: SocketAddr, trusted: Vec<IpAddr>) -> Self {
        Self {
            search_address,
            trusted,
            found: Arc::default(),
        }
    }

    async fn gateway(&self) -> io::Result<Gateway<Tokio>> {
        let mut found = self.found.lock().await;
        if let Some(gateway) = &*found {
            return Ok(gateway.clone());
        }
        let mut options = SearchOptions::default();
        options.broadcast_address = self.search_address;
        options.allowed_gateway_ips = self.trusted.clone();
        let gateway = search_gateway(options).await.map_err(problem)?;
        Ok(found.insert(gateway).clone())
    }

    /// Forgets the router if something went wrong, because it may have moved.
    async fn check<T>(&self, result: io::Result<T>) -> io::Result<T> {
        if result.is_err() {
            *self.found.lock().await = None;
        }
        result
    }
}

impl Router for UpnpRouter {
    async fn open(&self, protocol: Protocol, port: u16, lease: Duration) -> io::Result<()> {
        let gateway = self.gateway().await?;
        self.check(open(&gateway, protocol.into(), port, lease).await)
            .await
    }

    async fn close(&self, protocol: Protocol, port: u16) -> io::Result<()> {
        let gateway = self.gateway().await?;
        self.check(close(&gateway, protocol.into(), port).await)
            .await
    }
}

async fn open(
    gateway: &Gateway<Tokio>,
    protocol: PortMappingProtocol,
    port: u16,
    lease: Duration,
) -> io::Result<()> {
    let here = SocketAddr::new(address_facing(gateway).await?, port);
    let mut lease = u32::try_from(lease.as_secs()).unwrap_or(u32::MAX);
    let add = |lease| gateway.add_port(protocol, port, here, lease, DESCRIPTION);
    for _ in 0..REASONS_TO_TRY_AGAIN {
        match add(lease).await {
            Err(AddPortError::OnlyPermanentLeasesSupported) => lease = FOR_GOOD,
            Err(AddPortError::PortInUse) => make_room(gateway, protocol, port, here.ip()).await?,
            result => return result.map_err(problem),
        }
    }
    add(lease).await.map_err(problem)
}

/// Removes a mapping from before this machine changed address, but not another machine's.
async fn make_room(
    gateway: &Gateway<Tokio>,
    protocol: PortMappingProtocol,
    port: u16,
    here: IpAddr,
) -> io::Result<()> {
    match find_mapping(gateway, protocol, port).await {
        Some(mapping) if !is_ours(&mapping, here) => Err(problem(format!(
            "{} uses the port for {:?}",
            mapping.internal_client, mapping.port_mapping_description
        ))),
        Some(_) => remove(gateway, protocol, port).await,
        None => Err(problem("another machine uses the port")),
    }
}

async fn close(
    gateway: &Gateway<Tokio>,
    protocol: PortMappingProtocol,
    port: u16,
) -> io::Result<()> {
    let here = address_facing(gateway).await?;
    match find_mapping(gateway, protocol, port).await {
        Some(mapping) if !is_ours(&mapping, here) => Ok(()),
        // Some routers do not list their mappings, so try even if there seems to be none.
        _ => remove(gateway, protocol, port).await,
    }
}

async fn remove(
    gateway: &Gateway<Tokio>,
    protocol: PortMappingProtocol,
    port: u16,
) -> io::Result<()> {
    match gateway.remove_port(protocol, port).await {
        Ok(()) | Err(RemovePortError::NoSuchPortMapping) => Ok(()),
        Err(error) => Err(problem(error)),
    }
}

async fn find_mapping(
    gateway: &Gateway<Tokio>,
    protocol: PortMappingProtocol,
    port: u16,
) -> Option<PortMappingEntry> {
    for index in 0..MOST_MAPPINGS {
        // The first error means the end of the list.
        let mapping = gateway.get_generic_port_mapping_entry(index).await.ok()?;
        if mapping.protocol == protocol && mapping.external_port == port {
            return Some(mapping);
        }
    }
    None
}

fn is_ours(mapping: &PortMappingEntry, here: IpAddr) -> bool {
    mapping.port_mapping_description == DESCRIPTION || mapping.internal_client == here.to_string()
}

/// This machine's address on the network it shares with the router.
async fn address_facing(gateway: &Gateway<Tokio>) -> io::Result<IpAddr> {
    // Connecting a UDP socket sends nothing, but picks the network to send from.
    let socket = UdpSocket::bind("0.0.0.0:0").await?;
    socket.connect(gateway.addr).await?;
    Ok(socket.local_addr()?.ip())
}

/// Some errors quote the router's whole answer, so this keeps only the start.
fn problem(error: impl ToString) -> io::Error {
    let message = error.to_string();
    io::Error::other(message.chars().take(LONGEST_PROBLEM).collect::<String>())
}

impl From<Protocol> for PortMappingProtocol {
    fn from(protocol: Protocol) -> Self {
        match protocol {
            Protocol::Tcp => Self::TCP,
            Protocol::Udp => Self::UDP,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        fake_gateway::{FakeGateway, Mapping},
        *,
    };

    const HOUR: Duration = Duration::from_secs(60 * 60);

    async fn start() -> (FakeGateway, UpnpRouter) {
        let (gateway, address) = FakeGateway::start().await;
        let this_machine = "127.0.0.1".parse().unwrap();
        (gateway, UpnpRouter::searching(address, vec![this_machine]))
    }

    fn mapping(protocol: &str, client: &str, description: &str, lease: &str) -> Mapping {
        Mapping {
            protocol: protocol.into(),
            port: "443".into(),
            client: client.into(),
            client_port: "443".into(),
            description: description.into(),
            lease: lease.into(),
        }
    }

    #[tokio::test]
    async fn opens_and_closes_ports_to_this_machine() {
        let (gateway, router) = start().await;
        for _ in 0..2 {
            router.open(Protocol::Tcp, 443, HOUR).await.unwrap();
            router.open(Protocol::Udp, 443, HOUR).await.unwrap();
        }
        let [tcp, udp] = ["TCP", "UDP"].map(|p| mapping(p, "127.0.0.1", "kitty-cam", "3600"));
        assert_eq!(gateway.settings().mappings, [tcp, udp.clone()]);

        router.close(Protocol::Tcp, 443).await.unwrap();
        assert_eq!(gateway.settings().mappings, [udp]);
        router
            .close(Protocol::Tcp, 443)
            .await
            .expect("it is closed already");
    }

    #[tokio::test]
    async fn makes_do_with_a_router_that_only_opens_ports_for_good() {
        let (gateway, router) = start().await;
        gateway.settings().only_permanent_leases = true;
        router.open(Protocol::Tcp, 443, HOUR).await.unwrap();
        assert_eq!(gateway.settings().mappings[0].lease, "0");
        router.close(Protocol::Tcp, 443).await.unwrap();
        assert!(gateway.settings().mappings.is_empty());
    }

    #[tokio::test]
    async fn finds_the_router_again_after_it_moves() {
        let (gateway, router) = start().await;
        router.open(Protocol::Tcp, 443, HOUR).await.unwrap();
        gateway.change_address().await;
        gateway.settings().mappings.clear();

        assert!(router.open(Protocol::Tcp, 443, HOUR).await.is_err());
        router.open(Protocol::Tcp, 443, HOUR).await.unwrap();
        assert_eq!(gateway.settings().mappings.len(), 1);
    }

    #[tokio::test]
    async fn takes_over_a_port_opened_before_this_machine_changed_address() {
        for (only_permanent_leases, lease) in [(false, "3600"), (true, "0")] {
            let (gateway, router) = start().await;
            gateway.settings().only_permanent_leases = only_permanent_leases;
            let old = mapping("TCP", "192.168.1.20", "kitty-cam", "0");
            gateway.settings().mappings.push(old);
            router.open(Protocol::Tcp, 443, HOUR).await.unwrap();
            let new = mapping("TCP", "127.0.0.1", "kitty-cam", lease);
            assert_eq!(gateway.settings().mappings, [new]);
        }
    }

    #[tokio::test]
    async fn leaves_the_ports_of_other_machines_alone() {
        let (gateway, router) = start().await;
        let theirs = mapping("TCP", "192.168.1.30", "Photo server", "0");
        gateway.settings().mappings.push(theirs.clone());

        let problem = router.open(Protocol::Tcp, 443, HOUR).await.unwrap_err();
        assert!(problem.to_string().contains("Photo server"), "{problem}");
        router.close(Protocol::Tcp, 443).await.unwrap();
        assert_eq!(gateway.settings().mappings, [theirs]);
    }
}
