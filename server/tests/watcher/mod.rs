//! Looks at pictures in place of the model.

use std::error::Error;

use kittycam::cats::{Detector, Sighting};

/// What it sees in a picture is up to the test.
pub struct Watcher<Look>(pub Look);

impl<Look> Detector for Watcher<Look>
where
    Look: FnMut(&[u8]) -> Result<Vec<Sighting>, Box<dyn Error>> + Send + 'static,
{
    fn sightings(&mut self, picture: &[u8]) -> Result<Vec<Sighting>, Box<dyn Error>> {
        self.0(picture)
    }
}
