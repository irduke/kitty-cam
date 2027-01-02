//! Fits a JPEG file of any size to the pictures that a detector takes.

use std::error::Error;

use fast_image_resize::{
    FilterType, PixelType, ResizeAlg, ResizeOptions, Resizer,
    images::{Image, ImageRef},
};
use image::ImageFormat;

use super::PictureSize;
use crate::quality::Quality;

/// The picture as blue, green and red bytes of this `size`. Boxes are shares of the video, so the
/// picture is placed as in the video, with black borders if it has another shape, and the whole of
/// that is stretched to `size`.
pub fn fit(jpeg: &[u8], size: PictureSize) -> Result<Vec<u8>, Box<dyn Error>> {
    let picture = image::load_from_memory_with_format(jpeg, ImageFormat::Jpeg)?.into_rgb8();
    let (width, height) = picture.dimensions();
    // The smallest frame in the shape of the video that holds the picture.
    let (video_width, video_height) = Quality::High.size();
    let shape = f64::from(video_width) / f64::from(video_height);
    let frame_width = f64::from(width).max(f64::from(height) * shape);
    let frame_height = f64::from(height).max(f64::from(width) / shape);
    // How many of the fitted picture's pixels the picture takes, across and down.
    let taken = |side: u32, frame: f64, of: usize| {
        let taken = (f64::from(side) / frame * of as f64).round() as usize;
        taken.clamp(1, of)
    };
    let inner_width = taken(width, frame_width, size.width);
    let inner_height = taken(height, frame_height, size.height);

    let source = ImageRef::new(width, height, picture.as_raw(), PixelType::U8x3)?;
    let mut scaled = Image::new(
        u32::try_from(inner_width)?,
        u32::try_from(inner_height)?,
        PixelType::U8x3,
    );
    // Averages all pixels that become one, and is smooth when there are more than before.
    let how = ResizeOptions::new().resize_alg(ResizeAlg::Convolution(FilterType::Bilinear));
    Resizer::new().resize(&source, &mut scaled, &how)?;

    let mut fitted = vec![0; size.bytes()];
    let left = (size.width - inner_width) / 2;
    let top = (size.height - inner_height) / 2;
    let rows = fitted.chunks_exact_mut(size.width * 3).skip(top);
    for (row, scaled) in rows.zip(scaled.buffer().chunks_exact(inner_width * 3)) {
        let pixels = row[left * 3..][..inner_width * 3].as_chunks_mut::<3>().0;
        for (pixel, &[red, green, blue]) in pixels.iter_mut().zip(scaled.as_chunks::<3>().0) {
            *pixel = [blue, green, red];
        }
    }
    Ok(fitted)
}

#[cfg(test)]
mod tests {
    use jpeg_encoder::{ColorType, Encoder};

    use super::*;

    /// Red, green and blue of a JPEG file.
    fn jpeg(width: u16, height: u16, colour: impl Fn(u16, u16) -> [u8; 3]) -> Vec<u8> {
        let pixels: Vec<u8> = (0..height)
            .flat_map(|y| (0..width).map(move |x| (x, y)))
            .flat_map(|(x, y)| colour(x, y))
            .collect();
        let mut jpeg = vec![];
        let encoder = Encoder::new(&mut jpeg, 100);
        encoder
            .encode(&pixels, width, height, ColorType::Rgb)
            .unwrap();
        jpeg
    }

    /// The first byte of the pixel at each place, of a picture that fits.
    fn fitted(jpeg: &[u8], width: usize, height: usize) -> impl Fn(usize, usize) -> u8 + use<> {
        let picture = fit(jpeg, PictureSize { width, height }).unwrap();
        assert_eq!(picture.len(), width * height * 3);
        move |x, y| picture[(y * width + x) * 3]
    }

    #[test]
    fn gives_blue_green_and_red_row_by_row() {
        let red_above_blue = jpeg(32, 18, |_, y| if y < 9 { [200, 0, 0] } else { [0, 0, 100] });
        let size = PictureSize {
            width: 32,
            height: 18,
        };
        let picture = fit(&red_above_blue, size).unwrap();
        let close = |pixel: &[u8], colour: [u8; 3]| {
            pixel.iter().zip(colour).all(|(a, b)| a.abs_diff(b) < 4)
        };
        assert!(close(&picture[..3], [0, 0, 200]), "{:?}", &picture[..3]);
        let last = &picture[picture.len() - 3..];
        assert!(close(last, [100, 0, 0]), "{last:?}");
    }

    #[test]
    fn a_picture_of_another_shape_than_the_video_has_black_borders() {
        let white = |width, height| jpeg(width, height, |_, _| [255; 3]);
        // 4:3 fills three quarters of the width, 8:3 two thirds of the height.
        let narrow = fitted(&white(640, 480), 64, 64);
        for (x, value) in [(0, 0), (7, 0), (8, 255), (55, 255), (56, 0), (63, 0)] {
            assert_eq!((narrow(x, 0), narrow(x, 63)), (value, value), "at {x}");
        }
        let wide = fitted(&white(960, 360), 48, 60);
        for (y, value) in [(0, 0), (9, 0), (10, 255), (49, 255), (50, 0), (59, 0)] {
            assert_eq!((wide(0, y), wide(47, y)), (value, value), "at {y}");
        }
    }

    #[test]
    fn a_picture_in_the_shape_of_the_video_fills_any_detectors_picture() {
        let white = jpeg(1280, 720, |_, _| [255; 3]);
        for (width, height) in [(416, 234), (64, 64), (101, 300), (1920, 1080), (1, 1)] {
            let picture = fit(&white, PictureSize { width, height }).unwrap();
            assert_eq!(picture, vec![255; width * height * 3], "{width}x{height}");
        }
    }

    #[test]
    fn scaling_down_averages_and_scaling_up_is_smooth() {
        // Every other column is white.
        let stripes = jpeg(640, 360, |x, _| [if x % 2 == 0 { 255 } else { 0 }; 3]);
        let small = fitted(&stripes, 64, 36);
        for x in 1..63 {
            assert!(small(x, 18).abs_diff(128) < 10, "{x}: {}", small(x, 18));
        }
        let halves = jpeg(16, 9, |x, _| [if x < 8 { 0 } else { 255 }; 3]);
        let large = fitted(&halves, 160, 90);
        let steps: Vec<_> = (0..159)
            .map(|x| large(x + 1, 45).abs_diff(large(x, 45)))
            .collect();
        assert!(steps.iter().all(|&step| step < 40), "{steps:?}");
    }

    #[test]
    fn what_is_no_jpeg_file_is_an_error() {
        let size = PictureSize {
            width: 64,
            height: 36,
        };
        assert!(fit(&[0xFF, 0xD8, 0xFF, 0xD9], size).is_err());
    }
}
