//! Cats in the camera's picture.

pub mod history;
pub mod kept;
mod lookout;
mod steady;
pub mod visits;
mod watching;
pub mod yolox;

use std::error::Error;

use serde::Serialize;

pub(crate) use watching::Watching;

/// Width and height of the pictures that cats are looked for in, in pixels.
pub const PICTURE_SIZE: (usize, usize) = (416, 234);
/// Each pixel is a byte of blue, one of green and one of red, row by row from the top left.
pub const PICTURE_BYTES: usize = PICTURE_SIZE.0 * PICTURE_SIZE.1 * 3;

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
    /// Looks at one picture of `PICTURE_BYTES`. Also returns unlikely cats, with a low score.
    fn sightings(&mut self, picture: &[u8]) -> Result<Vec<Sighting>, Box<dyn Error>>;
}
