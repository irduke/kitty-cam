//! Looks at pictures in place of the model.

use std::error::Error;

use kittycam::{
    camera::{LiveCamera, Still},
    cats::{self, Cat, Detector, PictureSize, Sighting, Thresholds, When, kept::Keeper},
};
use tokio::sync::watch;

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

/// A JPEG file whose pixel at each place has the red, green and blue that `colour` says.
#[allow(dead_code, reason = "not every test makes pictures")]
pub fn jpeg(width: u16, height: u16, colour: impl Fn(u16, u16) -> [u8; 3]) -> Vec<u8> {
    let pixels: Vec<u8> = (0..height)
        .flat_map(|y| (0..width).map(move |x| (x, y)))
        .flat_map(|(x, y)| colour(x, y))
        .collect();
    let mut jpeg = vec![];
    jpeg_encoder::Encoder::new(&mut jpeg, 100)
        .encode(&pixels, width, height, jpeg_encoder::ColorType::Rgb)
        .unwrap();
    jpeg
}

/// Has `detector` look for cats in a camera's stills, as the service does.
#[allow(dead_code, reason = "not every test joins the two")]
pub fn joined(
    (camera, stills): (LiveCamera, watch::Receiver<Still>),
    detector: impl Detector,
    found: watch::Sender<Vec<Cat>>,
    keeper: Option<Keeper>,
) -> LiveCamera {
    cats::watch(stills, detector, When::WheneverFree, found, keeper);
    camera
}
