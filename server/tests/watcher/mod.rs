//! Looks at pictures in place of the model.

use std::error::Error;

use kittycam::cats::{Detector, PictureSize, Sighting, Thresholds};

pub const PICTURE_SIZE: PictureSize = PictureSize {
    width: 416,
    height: 234,
};

/// What it sees in a picture is up to the test.
pub struct Watcher<Look>(pub Look);

impl<Look> Detector for Watcher<Look>
where
    Look: FnMut(&[u8]) -> Result<Vec<Sighting>, Box<dyn Error>> + Send + 'static,
{
    fn picture_size(&self) -> PictureSize {
        PICTURE_SIZE
    }

    fn thresholds(&self) -> Thresholds {
        Thresholds {
            appears_at: 0.3,
            appears_at_when_turned: 0.5,
            stays_at: 0.1,
        }
    }

    fn sightings(&mut self, picture: &[u8]) -> Result<Vec<Sighting>, Box<dyn Error>> {
        self.0(picture)
    }
}
