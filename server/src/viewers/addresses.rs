//! Where phones can send packets to reach this machine.

use std::net::{IpAddr, SocketAddr};

/// The addresses to give phones when the socket is bound to `bound`. Listening on every
/// interface gives each one's address, or none if the machine has no network yet. Listening on
/// IPv6 includes IPv4.
pub fn reachable(bound: SocketAddr) -> Vec<SocketAddr> {
    let interfaces = if_addrs::get_if_addrs().unwrap_or_default();
    among(bound, interfaces.iter().map(|interface| interface.ip()))
}

fn among(bound: SocketAddr, interfaces: impl IntoIterator<Item = IpAddr>) -> Vec<SocketAddr> {
    if !bound.ip().is_unspecified() {
        return vec![bound];
    }
    interfaces
        .into_iter()
        .filter(|ip| (ip.is_ipv4() || bound.is_ipv6()) && is_usable_by_others(ip))
        .map(|ip| SocketAddr::new(ip, bound.port()))
        .collect()
}

fn is_usable_by_others(ip: &IpAddr) -> bool {
    let is_link_local = match ip {
        IpAddr::V4(ip) => ip.is_link_local(),
        IpAddr::V6(ip) => ip.is_unicast_link_local(),
    };
    !is_link_local && !ip.is_loopback()
}

#[cfg(test)]
mod tests {
    use super::*;

    const INTERFACES: [&str; 6] = [
        "127.0.0.1",
        "169.254.7.7",
        "192.168.1.20",
        "::1",
        "fe80::1",
        "2001:db8::20",
    ];

    fn addresses(bound: &str) -> Vec<String> {
        let interfaces = INTERFACES.map(|ip| ip.parse().unwrap());
        among(bound.parse().unwrap(), interfaces)
            .iter()
            .map(SocketAddr::to_string)
            .collect()
    }

    #[test]
    fn a_specific_address_is_used_as_is() {
        assert_eq!(addresses("127.0.0.1:8080"), ["127.0.0.1:8080"]);
    }

    #[test]
    fn listening_everywhere_gives_the_addresses_other_machines_can_use() {
        assert_eq!(addresses("0.0.0.0:8080"), ["192.168.1.20:8080"]);
        assert_eq!(
            addresses("[::]:8080"),
            ["192.168.1.20:8080", "[2001:db8::20]:8080"],
            "listening on IPv6 includes IPv4"
        );
    }
}
