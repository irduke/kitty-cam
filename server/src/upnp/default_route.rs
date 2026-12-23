//! Asks Linux which router this machine reaches the internet through.

use std::{fs, io, net::Ipv4Addr};

const ROUTES: &str = "/proc/net/route";
/// Flag of a route that leads through a router.
const THROUGH_ROUTER: u32 = 2;

pub fn router() -> io::Result<Ipv4Addr> {
    let routes = fs::read_to_string(ROUTES)?;
    preferred(&routes).ok_or_else(|| io::Error::other("this machine has no route to a router"))
}

/// The router of the default route with the lowest metric.
fn preferred(routes: &str) -> Option<Ipv4Addr> {
    let defaults = routes.lines().skip(1).filter_map(default_route);
    let (_, router) = defaults.min_by_key(|(metric, _)| *metric)?;
    Some(router)
}

/// The metric and router of a line, if it is a default route.
fn default_route(line: &str) -> Option<(u32, Ipv4Addr)> {
    let columns: Vec<&str> = line.split_whitespace().collect();
    let [_, destination, router, flags, _, _, metric, mask, ..] = columns[..] else {
        return None;
    };
    let hex = |column| u32::from_str_radix(column, 16).ok();
    let is_default = hex(destination)? == 0 && hex(mask)? == 0;
    // Linux prints the address as this machine would read it from memory.
    let router = Ipv4Addr::from(hex(router)?.to_ne_bytes());
    (is_default && hex(flags)? & THROUGH_ROUTER != 0).then_some((metric.parse().ok()?, router))
}

#[cfg(all(test, target_endian = "little"))]
mod tests {
    use super::*;

    const HEADING: &str =
        "Iface Destination Gateway Flags RefCnt Use Metric Mask MTU Window IRTT\n";

    #[test]
    fn finds_the_preferred_default_route() {
        let routes = [
            HEADING,
            "wlan0 00000000 FE01A8C0 0003 0 0 600 00000000 0 0 0\n",
            "eth0 00000000 0101A8C0 0003 0 0 100 00000000 0 0 0\n",
            "tun0 00000000 00000000 0001 0 0 50 00000000 0 0 0\n",
            "eth0 0001A8C0 00000000 0001 0 0 0 00FFFFFF 0 0 0\n",
        ]
        .concat();
        assert_eq!(preferred(&routes), Some(Ipv4Addr::new(192, 168, 1, 1)));
    }

    #[test]
    fn there_may_be_none() {
        for routes in ["", HEADING, "nonsense\nmore nonsense\n"] {
            assert_eq!(preferred(routes), None);
        }
    }
}
