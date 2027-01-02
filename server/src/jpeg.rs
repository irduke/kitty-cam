//! Splits JPEG files that come one after the other, as from a camera's pipe, into each file.

use std::io::{Error, ErrorKind, Result};

use bytes::Bytes;

/// Far more than any real picture, so whatever is arriving is not a JPEG file.
const LARGEST: usize = 32_000_000;

/// The bytes of a stream as they arrive, from which the files are taken.
#[derive(Default)]
pub struct Jpegs {
    buffer: Vec<u8>,
    /// How far into the buffer the first file has been walked.
    walked: usize,
    /// Whether that is in a scan's data, and not at a marker.
    in_scan: bool,
}

impl Jpegs {
    pub fn push(&mut self, bytes: &[u8]) {
        self.buffer.extend_from_slice(bytes);
    }

    /// The next file, once all of it has come. Fails when what comes is no JPEG file.
    pub fn next(&mut self) -> Result<Option<Bytes>> {
        let end = self.end()?;
        if end.unwrap_or(self.buffer.len()) > LARGEST {
            return Err(no_jpeg());
        }
        Ok(end.map(|end| {
            let file = Bytes::copy_from_slice(&self.buffer[..end]);
            self.buffer.drain(..end);
            self.walked = 0;
            file
        }))
    }

    /// Where the first file ends, if all of it has come. Walks its markers from where it was left:
    /// header segments are skipped by their length, so that nothing in them counts.
    fn end(&mut self) -> Result<Option<usize>> {
        if self.walked == 0 {
            match self.buffer[..] {
                [0xFF, 0xD8, ..] => (self.walked, self.in_scan) = (2, false),
                [] | [0xFF] => return Ok(None),
                _ => return Err(no_jpeg()),
            }
        }
        loop {
            if self.in_scan {
                // In a scan's data, FF is followed by 00 or a restart marker. Anything else is
                // the next marker: the end, or in a progressive file what leads to another scan.
                let rest = &self.buffer[self.walked..];
                let marker = rest.windows(2).position(|pair| {
                    pair[0] == 0xFF && !matches!(pair[1], 0x00 | 0xD0..=0xD7 | 0xFF)
                });
                let Some(marker) = marker else {
                    // The last byte may be the FF of one.
                    self.walked = self.buffer.len().max(self.walked + 1) - 1;
                    return Ok(None);
                };
                self.walked += marker;
                self.in_scan = false;
            }
            let [first, marker, ref rest @ ..] = self.buffer[self.walked..] else {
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
                        return Err(no_jpeg());
                    }
                    if self.buffer.len() < self.walked + 2 + length {
                        return Ok(None);
                    }
                    self.walked += 2 + length;
                    self.in_scan = marker == 0xDA;
                }
                _ => return Err(no_jpeg()),
            }
        }
    }
}

fn no_jpeg() -> Error {
    Error::new(ErrorKind::InvalidData, "the pictures are not JPEG files")
}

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
        for piece in pieces {
            jpegs.push(piece);
            while let Some(file) = jpegs.next().unwrap() {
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

    /// Whether it gives up on this stream.
    fn refuses(stream: &[u8]) -> bool {
        let mut jpegs = Jpegs::default();
        jpegs.push(stream);
        jpegs.next().is_err()
    }

    #[test]
    fn gives_up_on_what_is_no_jpeg() {
        for garbage in [
            &[0, 0, 0, 0][..],
            b"GIF89a",
            &[0xFF, 0x00],
            // No marker after the start, and a segment shorter than its own length.
            &[0xFF, 0xD8, 1, 2],
            &[0xFF, 0xD8, 0xFF, 0xE0, 0, 1],
            &[0xFF, 0xD8, 0xFF, 0xD8],
        ] {
            assert!(refuses(garbage), "{garbage:?}");
        }
    }

    #[test]
    fn gives_up_on_a_file_that_never_ends() {
        let mut jpegs = Jpegs::default();
        jpegs.push(&[0xFF, 0xD8, 0xFF, 0xDA, 0, 2]);
        let more = vec![0; 1_000_000];
        let mut pieces = 0;
        while jpegs.next().is_ok() {
            jpegs.push(&more);
            pieces += 1;
            assert!(pieces <= 33, "it takes all of them");
        }
        assert!(pieces >= 32, "{pieces}");
    }
}
