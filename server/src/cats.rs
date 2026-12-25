//! Cats in the camera's picture.

#[cfg_attr(not(test), expect(dead_code))] // Not built yet.
mod lookout;
#[cfg_attr(not(test), expect(dead_code))] // Not built yet.
mod steady;
#[cfg_attr(not(test), expect(dead_code))] // Not built yet.
pub mod yolox;

use std::error::Error;

use serde::Serialize;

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
