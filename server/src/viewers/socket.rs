//! The UDP socket that all video goes through.

use std::{
    io,
    net::{IpAddr, SocketAddr},
};

use tokio::net::UdpSocket;

/// More than fits in one packet on any ordinary network.
const MAX_PACKET_SIZE: usize = 2000;

/// Listening on every IPv6 address takes in IPv4 too, which the operating system then
/// disguises as IPv6. This hides the disguise.
pub struct Socket {
    socket: UdpSocket,
    address: SocketAddr,
    buffer: [u8; MAX_PACKET_SIZE],
}

impl Socket {
    pub async fn bind(address: SocketAddr) -> io::Result<Self> {
        let socket = UdpSocket::bind(address).await?;
        Ok(Self {
            address: socket.local_addr()?,
            socket,
            buffer: [0; MAX_PACKET_SIZE],
        })
    }

    pub fn address(&self) -> SocketAddr {
        self.address
    }

    /// Returns who sent the next packet, and its contents.
    pub async fn receive(&mut self) -> io::Result<(SocketAddr, &[u8])> {
        let (length, from) = self.socket.recv_from(&mut self.buffer).await?;
        Ok((undisguised(from), &self.buffer[..length]))
    }

    pub async fn send(&self, packet: &[u8], to: SocketAddr) -> io::Result<()> {
        let to = if self.address.is_ipv6() {
            disguised(to)
        } else {
            to
        };
        self.socket.send_to(packet, to).await.map(drop)
    }
}

fn undisguised(address: SocketAddr) -> SocketAddr {
    SocketAddr::new(address.ip().to_canonical(), address.port())
}

fn disguised(address: SocketAddr) -> SocketAddr {
    match address.ip() {
        IpAddr::V4(ip) => SocketAddr::new(ip.to_ipv6_mapped().into(), address.port()),
        IpAddr::V6(_) => address,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ipv4_goes_in_and_out_of_its_disguise() {
        let plain = "192.0.2.1:5000".parse().unwrap();
        let mapped = "[::ffff:192.0.2.1]:5000".parse().unwrap();
        assert_eq!(disguised(plain), mapped);
        assert_eq!(undisguised(mapped), plain);
    }

    #[test]
    fn real_ipv6_is_left_alone() {
        let address = "[2001:db8::1]:5000".parse().unwrap();
        assert_eq!(disguised(address), address);
        assert_eq!(undisguised(address), address);
    }
}
