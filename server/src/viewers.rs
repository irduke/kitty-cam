//! Sends the camera's video to everyone watching, over WebRTC.

use std::{io, net::SocketAddr, sync::Arc};

use crate::camera::Camera;

/// The offer is not valid SDP, or does not accept H.264 video.
#[derive(Debug, PartialEq, Eq)]
pub struct UnusableOffer;

/// Everyone watching, sharing one UDP port. Clones refer to the same viewers.
#[derive(Clone)]
pub struct Viewers;

impl Viewers {
    /// Starts serving `camera` on the UDP address `addr`.
    pub async fn bind(_addr: SocketAddr, _camera: Arc<dyn Camera>) -> io::Result<Self> {
        Ok(Self)
    }

    /// Adds a viewer from its SDP offer, and returns the SDP answer.
    pub async fn add(&self, _offer: &str) -> Result<String, UnusableOffer> {
        unimplemented!()
    }
}
