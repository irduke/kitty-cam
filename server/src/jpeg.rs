//! Splits JPEG files that come one after the other, as from a camera's pipe, into each file.

use std::io::Error;

use bytes::{Buf, Bytes, BytesMut};
use tokio_util::codec::Decoder;

/// Far more than any real picture, so whatever is arriving is not a JPEG file.
const LARGEST: usize = 32_000_000;

/// Takes the files from the bytes of a stream, and skips whatever is no JPEG file.
#[derive(Default)]
pub struct Jpegs {
    /// How far into the buffer the first file has been walked.
    walked: usize,
    /// Whether that is in a scan's data, and not at a marker.
    in_scan: bool,
}

impl Decoder for Jpegs {
    type Item = Bytes;
    type Error = Error;

    /// The next file, once all of it has come.
    fn decode(&mut self, buffer: &mut BytesMut) -> Result<Option<Bytes>, Error> {
        loop {
            if self.walked == 0 && !self.find_start(buffer) {
                return Ok(None);
            }
            match self.end(buffer) {
                Ok(Some(end)) => {
                    let file = (end <= LARGEST).then(|| Bytes::copy_from_slice(&buffer[..end]));
                    buffer.advance(end);
                    self.walked = 0;
                    if file.is_some() {
                        return Ok(file);
                    }
                }
                Ok(None) if buffer.len() <= LARGEST => return Ok(None),
                // Too large, or its markers are broken. What has been walked is let go, and the
                // next start is looked for in what follows.
                Ok(None) | Err(Broken) => {
                    buffer.advance(self.walked);
                    self.walked = 0;
                }
            }
        }
    }
}

impl Jpegs {
    /// Drops what comes before the next start of a file, and says whether there is one.
    fn find_start(&mut self, buffer: &mut BytesMut) -> bool {
        let start = buffer.windows(2).position(|pair| pair == [0xFF, 0xD8]);
        let Some(start) = start else {
            // The last byte may be the FF of one.
            let kept = usize::from(buffer.ends_with(&[0xFF]));
            buffer.advance(buffer.len() - kept);
            return false;
        };
        buffer.advance(start);
        (self.walked, self.in_scan) = (2, false);
        true
    }

    /// Where the first file ends, if all of it has come. Walks its markers from where it was left:
    /// header segments are skipped by their length, so that nothing in them counts.
    fn end(&mut self, buffer: &[u8]) -> Result<Option<usize>, Broken> {
        loop {
            if self.in_scan {
                // In a scan's data, FF is followed by 00 or a restart marker. Anything else is
                // the next marker: the end, or in a progressive file what leads to another scan.
                let rest = &buffer[self.walked..];
                let marker = rest.windows(2).position(|pair| {
                    pair[0] == 0xFF && !matches!(pair[1], 0x00 | 0xD0..=0xD7 | 0xFF)
                });
                let Some(marker) = marker else {
                    // The last byte may be the FF of one.
                    self.walked = buffer.len().max(self.walked + 1) - 1;
                    return Ok(None);
                };
                self.walked += marker;
                self.in_scan = false;
            }
            let [first, marker, ref rest @ ..] = buffer[self.walked..] else {
                return Ok(None);
            };
            match (first, marker) {
                (0xFF, 0xD9) => return Ok(Some(self.walked + 2)),
                // A fill byte.
                (0xFF, 0xFF) => self.walked += 1,
                (0xFF, 0xC0..=0xCF | 0xDA..=0xFE) => {
                    let [high, low, ..] = *rest else {
                        return Ok(None);
                    };
                    let length = usize::from(u16::from_be_bytes([high, low]));
                    if length < 2 {
                        return Err(Broken);
                    }
                    if buffer.len() < self.walked + 2 + length {
                        return Ok(None);
                    }
                    self.walked += 2 + length;
                    self.in_scan = marker == 0xDA;
                }
                _ => return Err(Broken),
            }
        }
    }
}

/// What follows is no marker of a JPEG file.
struct Broken;

#[cfg(test)]
mod tests {
    use jpeg_encoder::{ColorType, Encoder};

    use super::*;

    /// With detail, so that the scan has bytes of every kind.
    fn picture(progressive: bool) -> Vec<u8> {
        let pixels: Vec<u8> = (0..64 * 48 * 3).map(|i: u32| (i * i % 251) as u8).collect();
        let mut jpeg = vec![];
        let mut encoder = Encoder::new(&mut jpeg, 95);
        encoder.set_progressive(progressive);
        encoder.encode(&pixels, 64, 48, ColorType::Rgb).unwrap();
        jpeg
    }

    /// A file with an end marker inside a header segment, as a thumbnail in it would have, and with
    /// what may stand in and after a scan: a stuffed FF, a restart marker and fill bytes.
    const AWKWARD: &[u8] = &[
        0xFF, 0xD8, // Start.
        0xFF, 0xE1, 0, 6, 0xFF, 0xD9, 0xFF, 0xD8, // A header segment.
        0xFF, 0xFF, 0xDA, 0, 2, // Start of scan, after a fill byte.
        1, 0xFF, 0x00, 2, 0xFF, 0xD0, 0xD9, 3, // Scan data.
        0xFF, 0xFF, 0xD9, // End.
    ];

    /// The files in what comes in these pieces.
    fn split<'a>(pieces: impl IntoIterator<Item = &'a [u8]>) -> Vec<Bytes> {
        let mut jpegs = Jpegs::default();
        let mut files = vec![];
        let mut buffer = BytesMut::new();
        for piece in pieces {
            buffer.extend_from_slice(piece);
            while let Some(file) = jpegs.decode(&mut buffer).unwrap() {
                files.push(file);
            }
        }
        files
    }

    #[test]
    fn finds_each_file_wherever_the_stream_is_cut() {
        for file in [picture(false), picture(true), AWKWARD.to_vec()] {
            let stream = [&file[..], &file].concat();
            for cut in 0..=stream.len() {
                let found = split([&stream[..cut], &stream[cut..]]);
                assert_eq!(found, [&file[..], &file], "cut at {cut}");
            }
            assert_eq!(split(stream.chunks(1)), [&file[..], &file]);
        }
    }

    #[test]
    fn an_unfinished_file_is_not_given() {
        let file = picture(false);
        assert!(split([&file[..file.len() - 1]]).is_empty());
    }

    #[test]
    fn skips_whatever_is_no_jpeg_file() {
        let file = picture(false);
        for garbage in [
            &[0, 0][..],
            b"GIF89a",
            &[0xFF],
            &[0xFF, 0x00],
            // No marker after the start, a segment shorter than its own length, and two starts.
            &[0xFF, 0xD8, 1, 2],
            &[0xFF, 0xD8, 0xFF, 0xE0, 0, 1],
            &[0xFF, 0xD8],
            // Cut short in its scan.
            &file[..file.len() - 10],
        ] {
            let stream = [garbage, &file, garbage, &file].concat();
            assert_eq!(split([&stream[..]]), [&file[..], &file], "{garbage:?}");
            assert_eq!(split(stream.chunks(1)), [&file[..], &file], "{garbage:?}");
        }
    }

    /// Takes in `piece` this many times, and returns the most bytes that it held meanwhile.
    fn held(jpegs: &mut Jpegs, buffer: &mut BytesMut, piece: &[u8], times: usize) -> usize {
        let mut most = 0;
        for _ in 0..times {
            buffer.extend_from_slice(piece);
            assert_eq!(jpegs.decode(buffer).unwrap(), None);
            most = most.max(buffer.len());
        }
        most
    }

    #[test]
    fn holds_none_of_endless_garbage() {
        let (mut jpegs, mut buffer) = (Jpegs::default(), BytesMut::new());
        assert_eq!(held(&mut jpegs, &mut buffer, &[0; 100_000], 400), 0);
        assert!(held(&mut jpegs, &mut buffer, &[0xFF; 100_000], 400) <= 1);
    }

    #[test]
    fn lets_a_file_that_is_too_large_go_and_finds_the_next() {
        let mut jpegs = Jpegs::default();
        let mut buffer = BytesMut::from(&[0xFF, 0xD8, 0xFF, 0xDA, 0, 2][..]);
        let most = held(&mut jpegs, &mut buffer, &[0; 1_000_000], 100);
        assert!((31_000_000..=LARGEST).contains(&most), "{most}");
        let file = picture(false);
        buffer.extend_from_slice(&file);
        let found = jpegs.decode(&mut buffer).unwrap();
        assert_eq!(found.as_deref(), Some(&file[..]));
    }
}
