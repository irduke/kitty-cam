//! Finds this machine's lasting public IPv6 address, which phones at home connect to.

use std::{
    fs,
    net::{IpAddr, Ipv6Addr, UdpSocket},
};

/// Addresses that are temporary, failed as duplicates, deprecated or not ready yet, as Linux's
/// `linux/if_addr.h` numbers them.
const NOT_LASTING: u8 = 0x01 | 0x08 | 0x20 | 0x40;
/// Any public address will do to ask which address the way to the internet starts at. This one
/// is Cloudflare's.
const ON_THE_INTERNET: Ipv6Addr = Ipv6Addr::new(0x2606, 0x4700, 0x4700, 0, 0, 0, 0, 0x1111);

/// Returns nothing if there is none, or on a system other than Linux.
pub fn find() -> Option<Ipv6Addr> {
    let listed = fs::read_to_string("/proc/net/if_inet6").ok()?;
    choose(&listed, source())
}

/// The address that this machine sends from to the internet. Nothing is sent to find out.
fn source() -> Option<Ipv6Addr> {
    let socket = UdpSocket::bind((Ipv6Addr::UNSPECIFIED, 0)).ok()?;
    socket.connect((ON_THE_INTERNET, 53)).ok()?;
    match socket.local_addr().ok()?.ip() {
        IpAddr::V6(ip) => Some(ip),
        IpAddr::V4(_) => None,
    }
}

/// One line of Linux's `/proc/net/if_inet6`.
struct Listed<'a> {
    ip: Ipv6Addr,
    flags: u8,
    device: &'a str,
}

/// Chooses from `listed`, the text of Linux's `/proc/net/if_inet6`. Of several addresses, `source`
/// comes first, then one on its device, such as the cable and not the Wi-Fi, then one in its network
/// (/64), and then the lowest, whatever the order.
fn choose(listed: &str, source: Option<Ipv6Addr>) -> Option<Ipv6Addr> {
    let all = || listed.lines().filter_map(read);
    // Often a temporary address, so this looks at those too.
    let device = all().find(|one| Some(one.ip) == source);
    let device = device.map(|one| one.device);
    let network = |ip: Ipv6Addr| ip.to_bits() >> 64;
    let usable = all().filter(is_lasting_and_public);
    let best = usable.min_by_key(|one| {
        (
            source != Some(one.ip),
            device != Some(one.device),
            source.map(network) != Some(network(one.ip)),
            one.ip,
        )
    });
    best.map(|one| one.ip)
}

fn read(line: &str) -> Option<Listed<'_>> {
    // Address, device number, prefix length, scope, flags and device name, all numbers in hex.
    let [address, _, _, _, flags, device] = line.split_whitespace().collect::<Vec<_>>()[..] else {
        return None;
    };
    let ip = Ipv6Addr::from_bits(u128::from_str_radix(address, 16).ok()?);
    let flags = u8::from_str_radix(flags, 16).ok()?;
    (address.len() == 32).then_some(Listed { ip, flags, device })
}

fn is_lasting_and_public(one: &Listed<'_>) -> bool {
    let [first, second, ..] = one.ip.segments();
    // Only 2000::/3 is for the public internet, and 2001:db8::/32 of it for documentation.
    let is_public = first & 0xe000 == 0x2000 && (first, second) != (0x2001, 0x0db8);
    is_public && one.flags & NOT_LASTING == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A line as Linux writes it: address, device number, prefix length, scope, flags and device.
    fn line(address: &str, flags: u8) -> String {
        line_on("eth0", address, flags)
    }

    fn line_on(device: &str, address: &str, flags: u8) -> String {
        let address: Ipv6Addr = address.parse().unwrap();
        format!(
            "{:032x} 02 40 00 {flags:02x} {device:>8}\n",
            address.to_bits()
        )
    }

    fn chosen(listed: &str, source: Option<&str>) -> Option<String> {
        let source = source.map(|ip| ip.parse().unwrap());
        choose(listed, source).map(|ip| ip.to_string())
    }

    #[test]
    fn only_a_lasting_public_address_will_do() {
        let others = [
            line("::1", 0x80),
            line("fe80::1", 0x80),
            line("fd00::1", 0x80),
            line("ff02::1", 0x80),
            line("2001:db8::1", 0x00),
            // Temporary, deprecated, tentative and failed.
            line("2606:4700::1", 0x01),
            line("2606:4700::2", 0x20),
            line("2606:4700::3", 0x40),
            line("2606:4700::4", 0x08),
        ]
        .concat();
        assert_eq!(chosen(&others, Some("2606:4700::1")), None);
        assert_eq!(chosen("", None), None);
        let listed = others + &line("2606:4700::5", 0x00);
        assert_eq!(chosen(&listed, None).as_deref(), Some("2606:4700::5"));
    }

    #[test]
    fn of_several_the_one_on_the_way_to_the_internet_is_chosen_in_any_order() {
        let low = line("2600::1", 0x00);
        let high = line("2a00::9", 0x80);
        let higher = line("2a00::a", 0x00);
        for listed in [
            [&low, &high, &higher].map(String::as_str).concat(),
            [&higher, &high, &low].map(String::as_str).concat(),
        ] {
            // The source is often a temporary address, in the same network as a lasting one.
            let chosen_from = |source| chosen(&listed, source);
            assert_eq!(chosen_from(Some("2a00::ffff")).as_deref(), Some("2a00::9"));
            assert_eq!(chosen_from(Some("2a00::a")).as_deref(), Some("2a00::a"));
            assert_eq!(chosen_from(Some("2a01::1")).as_deref(), Some("2600::1"));
            assert_eq!(chosen_from(None).as_deref(), Some("2600::1"));
        }
    }

    #[test]
    fn with_cable_and_wifi_at_home_the_one_in_use_is_chosen() {
        let listed = [
            line_on("wlan0", "2a00::5", 0x00),
            line_on("end0", "2a00::ffff", 0x01),
            line_on("end0", "2a00::9", 0x00),
        ]
        .concat();
        // The source is a temporary address of the cable.
        let chosen_one = chosen(&listed, Some("2a00::ffff"));
        assert_eq!(chosen_one.as_deref(), Some("2a00::9"));
    }

    #[test]
    fn lines_that_make_no_sense_are_skipped() {
        let listed = [
            "",
            "nonsense",
            "26064700 02 40 00 00 eth0",
            "zz064700000000000000000000000001 02 40 00 00 eth0",
            "26064700000000000000000000000001 02 40 00",
            "26064700000000000000000000000002 02 40 00 zz eth0",
            &line("2606:4700::3", 0x00),
        ]
        .join("\n");
        assert_eq!(chosen(&listed, None).as_deref(), Some("2606:4700::3"));
    }
}
