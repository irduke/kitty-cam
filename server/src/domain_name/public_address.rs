//! Tells public addresses, which anyone can reach, from all the others.

use std::net::Ipv4Addr;

pub fn is_public(ip: Ipv4Addr) -> bool {
    let is_reserved = match ip.octets() {
        // This network, and the future.
        [0 | 240..=255, ..] => true,
        // Shared between a provider's customers, who are behind the provider's own router.
        [100, 64..=127, ..] => true,
        // Set aside for protocols, and for measuring networks.
        [192, 0, 0, _] | [198, 18 | 19, ..] => true,
        _ => false,
    };
    !(is_reserved
        || ip.is_private()
        || ip.is_loopback()
        || ip.is_link_local()
        || ip.is_multicast()
        || ip.is_documentation())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_that_only_work_at_home_are_not_public() {
        for ip in [
            "0.0.0.0",
            "10.1.2.3",
            "100.64.0.1",
            "100.127.255.255",
            "127.0.0.1",
            "169.254.1.1",
            "172.16.0.1",
            "192.0.0.8",
            "192.168.1.20",
            "198.18.0.1",
            "198.19.255.255",
            "203.0.113.7",
            "224.0.0.1",
            "240.0.0.1",
            "255.255.255.255",
        ] {
            assert!(!is_public(ip.parse().unwrap()), "{ip}");
        }
    }

    #[test]
    fn ordinary_addresses_are_public() {
        for ip in [
            "1.1.1.1",
            "100.63.0.1",
            "100.128.0.1",
            "172.32.0.1",
            "198.20.0.1",
        ] {
            assert!(is_public(ip.parse().unwrap()), "{ip}");
        }
    }
}
