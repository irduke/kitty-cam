//! Cats in the camera's picture.

use serde::Serialize;

/// Where a cat is, in shares of the picture's width and height, from its top left corner.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Cat {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}
