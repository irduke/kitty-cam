//! Finds cats with the YOLOX-Nano model, on one processor core.

use std::error::Error;

use tract_onnx::prelude::{Tensor, TractResult};

use super::{Detector, Sighting};

/// For each cell: the box, whether anything is there, and how much it is like each of 80 things.
const NUMBERS: usize = 85;
/// The cat among those things.
const CAT: usize = 15;

pub struct Yolox;

impl Yolox {
    /// Prepares the model that is part of the program, which takes a moment.
    pub fn load() -> TractResult<Self> {
        Ok(Self)
    }

    fn run(&self, _picture: &[u8]) -> TractResult<Tensor> {
        Ok(Tensor::from(0.0_f32))
    }
}

impl Detector for Yolox {
    fn sightings(&mut self, _picture: &[u8]) -> Result<Vec<Sighting>, Box<dyn Error>> {
        Ok(vec![])
    }
}

/// The picture as the model wants it, at the top left, with all of the blue first.
fn input(_picture: &[u8]) -> Vec<f32> {
    vec![]
}

/// Reads the model's output, `NUMBERS` for each cell. Each cat is there once.
fn sightings(_output: &[f32]) -> Vec<Sighting> {
    vec![]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cats::Cat;

    /// 52x32, 26x16 and 13x8 cells.
    const CELLS: usize = 1664 + 416 + 104;
    const DOG: usize = 16;

    /// Output in which only these cells have anything to say.
    fn output(cells: &[(usize, [f32; 4], f32, usize, f32)]) -> Vec<f32> {
        let mut output = vec![0.0; CELLS * NUMBERS];
        for &(cell, place, something, thing, likeness) in cells {
            let numbers = &mut output[cell * NUMBERS..][..NUMBERS];
            numbers[..4].copy_from_slice(&place);
            numbers[4] = something;
            numbers[5 + thing] = likeness;
        }
        output
    }

    /// A likely cat in the grid of 8 pixels, with its centre in the corner of this cell.
    fn cat_at(column: usize, row: usize, size: (f32, f32), score: f32) -> Vec<f32> {
        let size = [(size.0 / 8.0).ln(), (size.1 / 8.0).ln()];
        let place = [0.0, 0.0, size[0], size[1]];
        output(&[(row * 52 + column, place, 1.0, CAT, score)])
    }

    /// Left, top, right and bottom in pixels.
    fn pixels(sighting: &Sighting) -> [i32; 4] {
        let Cat {
            x,
            y,
            width,
            height,
        } = sighting.cat;
        [
            (x * 416.0).round() as i32,
            (y * 234.0).round() as i32,
            ((x + width) * 416.0).round() as i32,
            ((y + height) * 234.0).round() as i32,
        ]
    }

    #[test]
    fn the_picture_is_at_the_top_left_of_the_input_one_colour_after_the_other() {
        let mut picture = vec![0; 416 * 234 * 3];
        picture[..3].copy_from_slice(&[10, 20, 30]);
        // The pixel at the bottom right.
        picture[416 * 234 * 3 - 3..].copy_from_slice(&[40, 50, 60]);

        let input = input(&picture);

        assert_eq!(input.len(), 3 * 256 * 416);
        for (colour, plane) in input.chunks(256 * 416).enumerate() {
            let step = 10.0 * colour as f32;
            assert_eq!(plane[..2], [10.0 + step, 0.0]);
            assert_eq!(plane[416 * 234 - 2..][..3], [0.0, 40.0 + step, 114.0]);
            assert!(plane[416 * 234..].iter().all(|&value| value == 114.0));
        }
    }

    #[test]
    fn finds_cats_in_the_cells_of_every_size() {
        let double = 2_f32.ln();
        let cells = [
            // Column 10 and row 5 of each grid.
            (5 * 52 + 10, [0.5, 0.25, double, 0.0], 0.9, CAT, 0.5),
            (1664 + 5 * 26 + 10, [0.5, 0.25, double, 0.0], 0.8, CAT, 0.5),
            (2080 + 5 * 13 + 10, [0.5, 0.25, double, 0.0], 0.7, CAT, 0.5),
        ];
        let found = sightings(&output(&cells));
        let boxes: Vec<_> = found.iter().map(pixels).collect();
        // Centres at 84, 42 and 168, 84 and 336, 168.
        let expected = [[76, 38, 92, 46], [152, 76, 184, 92], [304, 152, 368, 184]];
        assert_eq!(boxes, expected);
        let scores = [0.45, 0.4, 0.35];
        for (sighting, score) in found.iter().zip(scores) {
            assert!((sighting.score - score).abs() < 1e-6, "{sighting:?}");
        }
    }

    #[test]
    fn leaves_out_other_things_and_very_unlikely_cats() {
        let anywhere = [0.0, 0.0, 1.0, 1.0];
        for (something, thing, likeness) in [(0.9, DOG, 0.9), (0.9, CAT, 0.1), (0.1, CAT, 0.9)] {
            let output = output(&[(700, anywhere, something, thing, likeness)]);
            assert_eq!(sightings(&output), [], "{something} {thing} {likeness}");
        }
        let faint = output(&[(700, anywhere, 0.4, CAT, 0.3)]);
        assert_eq!(sightings(&faint).len(), 1, "it may be on show already");
    }

    #[test]
    fn a_cat_that_several_cells_see_is_there_once() {
        let two = |apart: usize| {
            let better = cat_at(20 + apart, 10, (80.0, 40.0), 0.8);
            let worse = cat_at(20, 10, (80.0, 40.0), 0.6);
            let both: Vec<_> = better.iter().zip(&worse).map(|(a, b)| a + b).collect();
            sightings(&both).iter().map(pixels).collect::<Vec<_>>()
        };
        // They share 56 of 104 pixels across, and then 48 of 112.
        assert_eq!(two(3), [[144, 60, 224, 100]], "the likelier one");
        assert_eq!(two(4), [[152, 60, 232, 100], [120, 60, 200, 100]]);
    }

    #[test]
    fn boxes_end_where_the_picture_does() {
        let found = |column, row, size| {
            let found = sightings(&cat_at(column, row, size, 0.9));
            found.iter().map(pixels).collect::<Vec<_>>()
        };
        assert_eq!(found(1, 1, (40.0, 24.0)), [[0, 0, 28, 20]]);
        assert_eq!(found(51, 28, (40.0, 40.0)), [[388, 204, 416, 234]]);
        let below = found(20, 31, (20.0, 20.0));
        assert_eq!(below, [[0; 4]; 0], "in the padding");
    }

    /// We cut the model to this size ourselves.
    #[test]
    fn the_model_takes_our_input_and_gives_what_we_read() {
        let output = Yolox::load().unwrap().run(&[0; 416 * 234 * 3]).unwrap();
        assert_eq!(output.shape(), [1, CELLS, NUMBERS]);
    }
}
