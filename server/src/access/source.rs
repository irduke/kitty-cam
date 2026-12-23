//! Who starts a login, as far as limits are concerned.

use std::net::IpAddr;

use crate::source::source;

/// One visitor. Those whose address is not known all count as one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Source(Option<IpAddr>);

impl From<IpAddr> for Source {
    fn from(address: IpAddr) -> Self {
        Self(Some(source(address)))
    }
}
