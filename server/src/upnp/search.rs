//! Finds the home router. Any machine at home can pose as one, so only the router that this
//! machine reaches the internet through is believed.

use std::{
    io,
    net::{Ipv4Addr, SocketAddr},
};

use igd_next::{
    SearchOptions,
    aio::{
        Gateway,
        tokio::{Tokio, search_gateway},
    },
};
use tokio::net::UdpSocket;

use super::{default_route, problem};

const LONGEST_MESSAGE: usize = 2048;

/// Whom to ask.
#[derive(Clone)]
pub struct Search {
    pub router: fn() -> io::Result<Ipv4Addr>,
    /// Where the router itself listens.
    pub port: u16,
    /// Where every router listens. Some only answer here.
    pub everyone: SocketAddr,
}

impl Default for Search {
    fn default() -> Self {
        let everyone = SearchOptions::default().broadcast_address;
        Self {
            router: default_route::router,
            port: everyone.port(),
            everyone,
        }
    }
}

impl Search {
    pub async fn run(&self) -> io::Result<Gateway<Tokio>> {
        let router = (self.router)()?;
        let relay = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).await?;
        let mut options = SearchOptions::default();
        options.bind_addr = (Ipv4Addr::LOCALHOST, 0).into();
        options.broadcast_address = relay.local_addr()?;
        options.allowed_gateway_ips = vec![router.into()];
        tokio::select! {
            found = search_gateway(options) => found.map_err(problem),
            Err(problem) = self.relay(relay, router) => Err(problem),
        }
    }

    /// Passes the library's questions on, and only the router's answers back. The library would
    /// listen to anyone, and wait for a machine that never finishes its answer.
    async fn relay(&self, library: UdpSocket, router: Ipv4Addr) -> io::Result<()> {
        let network = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).await?;
        let relay = library.local_addr()?.to_string();
        let mut question = [0; LONGEST_MESSAGE];
        let mut answer = [0; LONGEST_MESSAGE];
        let mut asker = None;
        loop {
            tokio::select! {
                asked = library.recv_from(&mut question) => {
                    let (length, from) = asked?;
                    asker = Some(from);
                    let question = String::from_utf8_lossy(&question[..length]);
                    let question = question.replace(&relay, &self.everyone.to_string());
                    let to_router = network.send_to(question.as_bytes(), (router, self.port)).await;
                    let to_everyone = network.send_to(question.as_bytes(), self.everyone).await;
                    to_router.or(to_everyone)?;
                }
                answered = network.recv_from(&mut answer) => {
                    let (length, from) = answered?;
                    if let Some(asker) = asker && from.ip() == router {
                        library.send_to(&answer[..length], asker).await?;
                    }
                }
            }
        }
    }
}
