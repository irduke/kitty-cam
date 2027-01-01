//! Tells apart who requests come from, for limits that one visitor may not use up for everyone.

use std::{
    fmt::{self, Display, Formatter},
    net::{IpAddr, Ipv6Addr},
};

/// The part of an IPv6 address that one home or phone has to itself is the last half.
const NETWORK: u128 = u128::MAX << 64;

/// One visitor, the same for all the addresses it can choose. Those whose address is not known all
/// count as one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Source(Option<IpAddr>);

impl From<IpAddr> for Source {
    fn from(address: IpAddr) -> Self {
        Self(Some(match address.to_canonical() {
            IpAddr::V6(address) => Ipv6Addr::from_bits(address.to_bits() & NETWORK).into(),
            address => address,
        }))
    }
}

impl Display for Source {
    fn fmt(&self, formatter: &mut Formatter) -> fmt::Result {
        match self.0 {
            Some(IpAddr::V6(network)) => write!(formatter, "{network}/64"),
            Some(address) => write!(formatter, "{address}"),
            None => write!(formatter, "an unknown address"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_visitor_cannot_look_like_several() {
        for (address, expected) in [
            ("192.0.2.1", "192.0.2.1"),
            ("::ffff:192.0.2.1", "192.0.2.1"),
            ("2001:db8:1:2::1", "2001:db8:1:2::"),
            ("2001:db8:1:2:ffff:ffff:ffff:ffff", "2001:db8:1:2::"),
            ("2001:db8:1:3::1", "2001:db8:1:3::"),
        ] {
            let found = Source::from(address.parse::<IpAddr>().unwrap());
            assert_eq!(found, Source(Some(expected.parse().unwrap())), "{address}");
        }
    }
}
