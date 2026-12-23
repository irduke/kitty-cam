//! Asks the home router to open ports over UPnP, which most routers understand.

mod default_route;
#[cfg(test)]
pub mod fake_gateway;
mod search;

use std::{
    collections::HashSet,
    io::{self, ErrorKind},
    net::{IpAddr, SocketAddr},
    sync::Arc,
    time::Duration,
};

use igd_next::{
    AddPortError, GetGenericPortMappingEntryError, PortMappingEntry, PortMappingProtocol,
    RemovePortError,
    aio::{Gateway, tokio::Tokio},
};
use tokio::{net::UdpSocket, sync::Mutex};

use self::search::Search;
use crate::{
    problem_log::ProblemLog,
    router_ports::{HomeRouter, Protocol},
};

/// How the open ports are listed on the router's own settings page.
const DESCRIPTION: &str = "kitty-cam";
const FOR_GOOD: u32 = 0;
/// The router wants a permanent lease, and the port is taken.
const REASONS_TO_TRY_AGAIN: usize = 2;
/// Routers have far fewer, so one that claims more is not making sense.
const MOST_MAPPINGS: u32 = 200;
const LONGEST_PROBLEM: usize = 200;

/// The home router, wherever it is. Clones share what is known about it.
#[derive(Clone, Default)]
pub struct UpnpRouter {
    search: Search,
    memory: Arc<Mutex<Memory>>,
}

#[derive(Default)]
struct Memory {
    /// The router, unless it has not been found yet or has stopped answering.
    gateway: Option<Gateway<Tokio>>,
    /// What this program opened and has not closed.
    opened: HashSet<(Protocol, u16)>,
    warnings: ProblemLog,
}

impl UpnpRouter {
    /// Closes what is still open. Call this before the program ends.
    pub async fn close_opened(&self) -> io::Result<()> {
        let opened = self.memory.lock().await.opened.clone();
        let mut result = Ok(());
        for (protocol, port) in opened {
            result = result.and(self.close(protocol, port).await);
        }
        result
    }
}

impl HomeRouter for UpnpRouter {
    async fn open(&self, protocol: Protocol, port: u16, lease: Duration) -> io::Result<()> {
        let mut memory = self.memory.lock().await;
        let gateway = memory.gateway(&self.search).await?;
        let result = open(&gateway, protocol.into(), port, lease).await;
        match &result {
            Ok(granted) => {
                memory.opened.insert((protocol, port));
                if *granted == FOR_GOOD {
                    memory.warnings.log(format!(
                        "the router only opens ports for good, so port {port} stays open if this \
                         machine loses power"
                    ));
                }
            }
            Err(problem) if problem.kind() == ErrorKind::AddrInUse => {
                memory.opened.remove(&(protocol, port));
            }
            Err(_) => {}
        }
        memory.check(result.map(drop))
    }

    /// Leaves the port alone if another machine has it, or if the router cannot say whose it is
    /// and this program did not open it. In that case a crash has left it open at worst until
    /// its lease ends.
    async fn close(&self, protocol: Protocol, port: u16) -> io::Result<()> {
        let mut memory = self.memory.lock().await;
        let gateway = memory.gateway(&self.search).await?;
        let was_opened = memory.opened.contains(&(protocol, port));
        let result = close(&gateway, protocol.into(), port, was_opened).await;
        if result.is_ok() {
            memory.opened.remove(&(protocol, port));
        }
        memory.check(result)
    }
}

impl Memory {
    async fn gateway(&mut self, search: &Search) -> io::Result<Gateway<Tokio>> {
        if let Some(gateway) = &self.gateway {
            return Ok(gateway.clone());
        }
        let gateway = search.run().await?;
        Ok(self.gateway.insert(gateway).clone())
    }

    /// Forgets the router if something went wrong, because it may have moved.
    fn check(&mut self, result: io::Result<()>) -> io::Result<()> {
        if result.is_err() {
            self.gateway = None;
        }
        result
    }
}

/// Returns the lease that the router agreed to, in seconds.
async fn open(
    gateway: &Gateway<Tokio>,
    protocol: PortMappingProtocol,
    port: u16,
    lease: Duration,
) -> io::Result<u32> {
    let here = SocketAddr::new(address_facing(gateway).await?, port);
    let mut lease = u32::try_from(lease.as_secs()).unwrap_or(u32::MAX);
    let add = |lease| gateway.add_port(protocol, port, here, lease, DESCRIPTION);
    for _ in 0..REASONS_TO_TRY_AGAIN {
        match add(lease).await {
            Err(AddPortError::OnlyPermanentLeasesSupported) => lease = FOR_GOOD,
            Err(AddPortError::PortInUse) => make_room(gateway, protocol, port, here.ip()).await?,
            result => return result.map(|()| lease).map_err(problem),
        }
    }
    add(lease).await.map(|()| lease).map_err(problem)
}

/// Removes a mapping from before this machine changed address, but not another machine's.
async fn make_room(
    gateway: &Gateway<Tokio>,
    protocol: PortMappingProtocol,
    port: u16,
    here: IpAddr,
) -> io::Result<()> {
    let user = match find_mapping(gateway, protocol, port).await {
        Listed::Mapping(mapping) if is_ours(&mapping, here) => {
            return remove(gateway, protocol, port).await;
        }
        Listed::Mapping(mapping) => format!(
            "{} uses the port for {:?}",
            mapping.internal_client, mapping.port_mapping_description
        ),
        Listed::Nothing | Listed::Unknown => "another machine uses the port".to_owned(),
    };
    Err(io::Error::new(ErrorKind::AddrInUse, problem(user)))
}

async fn close(
    gateway: &Gateway<Tokio>,
    protocol: PortMappingProtocol,
    port: u16,
    was_opened: bool,
) -> io::Result<()> {
    let here = address_facing(gateway).await?;
    let is_ours = match find_mapping(gateway, protocol, port).await {
        Listed::Mapping(mapping) => is_ours(&mapping, here),
        // Some routers leave out mappings.
        Listed::Nothing | Listed::Unknown => was_opened,
    };
    match is_ours {
        true => remove(gateway, protocol, port).await,
        false => Ok(()),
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

/// What the router's list says about a port.
enum Listed {
    Mapping(PortMappingEntry),
    Nothing,
    /// The router did not show its whole list.
    Unknown,
}

async fn find_mapping(
    gateway: &Gateway<Tokio>,
    protocol: PortMappingProtocol,
    port: u16,
) -> Listed {
    for index in 0..MOST_MAPPINGS {
        match gateway.get_generic_port_mapping_entry(index).await {
            Ok(mapping) if mapping.protocol == protocol && mapping.external_port == port => {
                return Listed::Mapping(mapping);
            }
            Ok(_) => {}
            Err(GetGenericPortMappingEntryError::SpecifiedArrayIndexInvalid) => {
                return Listed::Nothing;
            }
            Err(_) => return Listed::Unknown,
        }
    }
    Listed::Unknown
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
    use tokio::time::timeout;

    use super::{
        fake_gateway::{FakeGateway, Mapping, start},
        *,
    };

    const HOUR: Duration = Duration::from_secs(60 * 60);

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

    #[tokio::test]
    async fn never_closes_a_port_that_may_belong_to_another_machine() {
        let theirs = mapping("TCP", "192.168.1.30", "Photo server", "0");
        let mut game = mapping("UDP", "192.168.1.40", "Game", "0");
        game.port = "3074".into();
        for (others, list_breaks_at) in [(0, Some(0)), (1, Some(1)), (300, None)] {
            let (gateway, router) = start().await;
            let mappings = [vec![game.clone(); others], vec![theirs.clone()]].concat();
            gateway.settings().mappings = mappings.clone();
            gateway.settings().list_breaks_at = list_breaks_at;
            router.close(Protocol::Tcp, 443).await.unwrap();
            assert_eq!(gateway.settings().mappings, mappings);
        }
    }

    #[tokio::test]
    async fn closes_what_it_opened_even_if_the_router_lists_nothing() {
        let (gateway, router) = start().await;
        gateway.settings().list_breaks_at = Some(0);
        router.open(Protocol::Tcp, 443, HOUR).await.unwrap();
        router.close(Protocol::Tcp, 443).await.unwrap();
        assert!(gateway.settings().mappings.is_empty());
    }

    #[tokio::test]
    async fn no_longer_closes_a_port_that_another_machine_has_taken() {
        let (gateway, router) = start().await;
        gateway.settings().list_breaks_at = Some(0);
        router.open(Protocol::Tcp, 443, HOUR).await.unwrap();
        let theirs = mapping("TCP", "192.168.1.30", "Photo server", "0");
        gateway.settings().mappings = vec![theirs.clone()];
        router.open(Protocol::Tcp, 443, HOUR).await.unwrap_err();
        router.close(Protocol::Tcp, 443).await.unwrap();
        assert_eq!(gateway.settings().mappings, [theirs]);
    }

    #[tokio::test]
    async fn finds_a_router_that_only_answers_searches_for_everyone() {
        let (gateway, mut router) = start().await;
        router.search.port = 1;
        router.open(Protocol::Tcp, 443, HOUR).await.unwrap();
        assert_eq!(gateway.settings().mappings.len(), 1);
    }

    #[tokio::test]
    async fn is_not_fooled_or_held_up_by_a_machine_that_poses_as_the_router() {
        let (gateway, mut router) = start().await;
        let (impostor, address) = FakeGateway::start_at([127, 0, 0, 2].into()).await;
        router.search.everyone = address;
        router.open(Protocol::Tcp, 443, HOUR).await.unwrap();
        assert_eq!(gateway.settings().mappings.len(), 1);

        let (_, mut router) = start().await;
        router.search.port = 1;
        router.search.everyone = address;
        let open = router.open(Protocol::Tcp, 443, HOUR);
        let opened = timeout(Duration::from_secs(1), open).await;
        assert!(opened.is_err(), "the real router did not answer");
        assert_eq!(impostor.settings().mappings, []);
    }
}
