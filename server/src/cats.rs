//! Cats in the camera's picture.

pub mod clips;
mod files;
mod fit;
pub mod history;
pub mod kept;
mod lookout;
pub mod model;
mod steady;
pub mod trial;
pub mod visits;
mod watching;

use std::error::Error;

use serde::Serialize;

pub(crate) use watching::Watching;

/// Width and height of the pictures that cats are looked for in, in pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PictureSize {
    pub width: usize,
    pub height: usize,
}

impl PictureSize {
    /// Each pixel is a byte of blue, one of green and one of red, row by row from the top left.
    pub const fn bytes(self) -> usize {
        self.width * self.height * 3
    }
}

/// The scores that count with a detector. The same score does not mean the same with another.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Thresholds {
    /// The score at which a cat appears.
    pub appears_at: f32,
    /// The same in a picture turned upside down, where more of what looks like a cat may be none.
    pub appears_at_when_turned: f32,
    /// The score that keeps a box on show, where a cat is likely still to be.
    pub stays_at: f32,
}

/// Where a cat is, in shares of the picture's width and height, from its top left corner.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Cat {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl Cat {
    /// The area that both boxes cover, as a share of the area that either covers.
    fn overlap(&self, other: &Self) -> f32 {
        let shared = |start: f32, length: f32, other_start: f32, other_length: f32| {
            ((start + length).min(other_start + other_length) - start.max(other_start)).max(0.0)
        };
        let both = shared(self.x, self.width, other.x, other.width)
            * shared(self.y, self.height, other.y, other.height);
        both / (self.width * self.height + other.width * other.height - both)
    }
}

/// What may be a cat.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sighting {
    pub cat: Cat,
    /// How sure the detector is, from 0 to 1.
    pub score: f32,
}

/// Finds cats that are the right way up.
pub trait Detector: Send + 'static {
    /// The size of the pictures that it looks at.
    fn picture_size(&self) -> PictureSize;

    fn thresholds(&self) -> Thresholds;

    /// Looks at one picture. Also returns unlikely cats, with a low score.
    fn sightings(&mut self, picture: &[u8]) -> Result<Vec<Sighting>, Box<dyn Error>>;
}

#[cfg(test)]
const PICTURE_SIZE: PictureSize = PictureSize {
    width: 416,
    height: 234,
};
#[cfg(test)]
const TEST_THRESHOLDS: Thresholds = Thresholds {
    appears_at: 0.3,
    appears_at_when_turned: 0.5,
    stays_at: 0.1,
};
