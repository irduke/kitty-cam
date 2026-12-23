//! A camera that needs no hardware: it loops a short clip.

use tokio::sync::broadcast;

use crate::camera::{Camera, Frame};

pub struct TestPattern;

impl TestPattern {
    /// Starts the clip. Must be called within a Tokio runtime.
    pub fn start() -> Self {
        Self
    }
}

impl Camera for TestPattern {
    fn watch(&self) -> broadcast::Receiver<Frame> {
        unimplemented!()
    }
}
