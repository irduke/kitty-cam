//! Any camera that has a command which writes H.264 video to its standard output.

use tokio::sync::broadcast;

use crate::camera::{Camera, Frame};

pub struct CommandCamera;

impl CommandCamera {
    /// Runs `command`, a program and its arguments, and runs it again whenever it stops.
    /// Must be called within a Tokio runtime.
    pub fn start(_command: Vec<String>) -> Self {
        Self
    }
}

impl Camera for CommandCamera {
    fn watch(&self) -> broadcast::Receiver<Frame> {
        unimplemented!()
    }
}
