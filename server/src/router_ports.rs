//! Opens the home router's ports to the Pi, only while someone may be on their way in.

use std::{io, time::Duration};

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

/// Keeps `port` open for both protocols while `wanted`, and closed otherwise. Never returns.
pub async fn guard(_router: impl Router, _port: u16, _wanted: impl Fn() -> bool + Send) {
    unimplemented!()
}
