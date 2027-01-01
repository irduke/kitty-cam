//! Cuts an H.264 stream in Annex B format into pictures.

use std::iter::{from_fn, successors};

use bytes::{Bytes, BytesMut};

const START_CODE: &[u8] = &[0, 0, 1];
/// A start code, the header byte, and the byte that tells whether a slice begins a picture.
const UNIT_START_LENGTH: usize = START_CODE.len() + 2;

const SLICE: u8 = 1;
const KEYFRAME_SLICE: u8 = 5;
const EXTRA_INFORMATION: u8 = 6;
const SEQUENCE_PARAMETERS: u8 = 7;
const PICTURE_PARAMETERS: u8 = 8;
const DELIMITER: u8 = 9;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Picture {
    /// A complete access unit. Keyframes include their SPS and PPS.
    pub data: Bytes,
    pub is_keyframe: bool,
}

/// The pictures in a stream, from the first keyframe that has an SPS and PPS.
#[derive(Default)]
pub struct Pictures {
    access_units: AccessUnits,
    /// The latest SPS and PPS, for keyframes that come without them.
    parameters: Vec<u8>,
    has_begun: bool,
}

impl Pictures {
    /// Adds what arrived next. It may start and end anywhere in the stream.
    pub fn push(&mut self, stream: &[u8]) {
        self.access_units.arriving.extend_from_slice(stream);
    }

    /// How many bytes of the picture that is still arriving are held.
    pub fn unfinished(&self) -> usize {
        self.access_units.arriving.len()
    }

    /// Makes an access unit into a picture, unless no viewer could show it yet.
    fn complete(&mut self, access_unit: &Bytes) -> Option<Picture> {
        let units: Vec<_> = nal_units(access_unit).collect();
        let has = |kind| units.iter().any(|unit| unit.kind == kind);
        let is_keyframe = has(KEYFRAME_SLICE);
        let has_parameters = has(SEQUENCE_PARAMETERS) && has(PICTURE_PARAMETERS);

        if has_parameters {
            self.parameters = copy_parameters(access_unit, &units);
        }
        self.has_begun |= is_keyframe && !self.parameters.is_empty();
        if !self.has_begun {
            return None;
        }

        let picture = access_unit.slice(units.first()?.start..);
        let data = if is_keyframe && !has_parameters {
            let (delimiter, rest) = split_delimiter(&picture);
            [delimiter, &self.parameters, rest].concat().into()
        } else {
            picture
        };
        Some(Picture { data, is_keyframe })
    }
}

/// Gives the pictures that have fully arrived, and then `None` until more are pushed.
impl Iterator for Pictures {
    type Item = Picture;

    fn next(&mut self) -> Option<Picture> {
        loop {
            let access_unit = self.access_units.next()?;
            if let Some(picture) = self.complete(&access_unit) {
                return Some(picture);
            }
        }
    }
}

/// Cuts a stream into access units, each one a whole picture. It gives a picture up once
/// the next one begins, which is the only sign that it is complete.
#[derive(Default)]
struct AccessUnits {
    /// The stream from the start of the picture that is still arriving.
    arriving: BytesMut,
    /// Where in `arriving` to look for the next NAL unit.
    searched: usize,
    has_slice: bool,
}

impl Iterator for AccessUnits {
    type Item = Bytes;

    fn next(&mut self) -> Option<Bytes> {
        while let Some(unit) = find_nal_unit(&self.arriving, self.searched) {
            if self.has_slice && unit.can_begin_picture() {
                self.searched = 0;
                self.has_slice = false;
                return Some(self.arriving.split_to(unit.start).freeze());
            }
            self.has_slice |= unit.is_slice();
            self.searched = unit.header;
        }
        // The next unit may have started in the last few bytes.
        let unsearchable = self.arriving.len().saturating_sub(UNIT_START_LENGTH - 1);
        self.searched = self.searched.max(unsearchable);
        None
    }
}

/// The start of a NAL unit, the parts that a stream is made of.
struct NalUnit {
    /// The position of its start code.
    start: usize,
    /// The position of the header, just after the start code.
    header: usize,
    kind: u8,
    first_byte: u8,
}

impl NalUnit {
    fn is_slice(&self) -> bool {
        matches!(self.kind, SLICE | KEYFRAME_SLICE)
    }

    /// Whether this can only belong to a new picture when it comes after a slice.
    fn can_begin_picture(&self) -> bool {
        match self.kind {
            // A slice starts with the number of its first block, and only zero sets the top bit.
            SLICE | KEYFRAME_SLICE => self.first_byte & 0x80 != 0,
            EXTRA_INFORMATION | SEQUENCE_PARAMETERS | PICTURE_PARAMETERS | DELIMITER => true,
            _ => false,
        }
    }
}

/// Finds the first NAL unit whose start code is at `from` or later.
fn find_nal_unit(stream: &[u8], from: usize) -> Option<NalUnit> {
    let position = stream[from..]
        .windows(UNIT_START_LENGTH)
        .position(|bytes| bytes.starts_with(START_CODE))?;
    let start_code = from + position;
    let header = start_code + START_CODE.len();
    // The longer form of the start code has one more zero in front.
    let has_long_start_code = stream[..start_code].ends_with(&[0]);
    Some(NalUnit {
        start: start_code - usize::from(has_long_start_code),
        header,
        kind: stream[header] & 0x1f,
        first_byte: stream[header + 1],
    })
}

fn nal_units(stream: &[u8]) -> impl Iterator<Item = NalUnit> {
    successors(find_nal_unit(stream, 0), |unit| {
        find_nal_unit(stream, unit.header)
    })
}

/// The NAL units of a picture, each without its start code and any zeros after it.
pub(crate) fn units(picture: &[u8]) -> impl Iterator<Item = &[u8]> {
    let mut units = nal_units(picture).peekable();
    from_fn(move || {
        let unit = units.next()?;
        let end = units.peek().map_or(picture.len(), |next| next.start);
        let unit = &picture[unit.header..end];
        let length = unit
            .iter()
            .rposition(|byte| *byte != 0)
            .map_or(0, |last| last + 1);
        Some(&unit[..length])
    })
}

/// Copies the SPS and PPS, which always come before another unit: the slices they describe.
fn copy_parameters(access_unit: &[u8], units: &[NalUnit]) -> Vec<u8> {
    units
        .windows(2)
        .filter(|pair| matches!(pair[0].kind, SEQUENCE_PARAMETERS | PICTURE_PARAMETERS))
        .flat_map(|pair| &access_unit[pair[0].start..pair[1].start])
        .copied()
        .collect()
}

/// Separates the delimiter that a picture may start with, because nothing may go before it.
fn split_delimiter(picture: &[u8]) -> (&[u8], &[u8]) {
    let rest = nal_units(picture).find(|unit| unit.kind != DELIMITER);
    picture.split_at(rest.map_or(0, |unit| unit.start))
}

#[cfg(test)]
mod tests {
    use super::*;

    const AUD: &[u8] = &[0, 0, 0, 1, 0x09, 0x10];
    const SPS: &[u8] = &[0, 0, 0, 1, 0x67, 0x42, 0x1f];
    const PPS: &[u8] = &[0, 0, 0, 1, 0x68, 0xce, 0x38];
    const KEYFRAME: &[u8] = &[0, 0, 1, 0x65, 0x88, 0x84];
    const CHANGE: &[u8] = &[0, 0, 0, 1, 0x41, 0x9a, 0x24];
    /// These carry on with the picture that the slice before them began.
    const MORE_KEYFRAME: &[u8] = &[0, 0, 1, 0x65, 0x04, 0x22];
    const MORE_CHANGE: &[u8] = &[0, 0, 0, 1, 0x41, 0x06, 0x89];

    /// Cuts `stream` after it arrives in reads of `read_size` bytes.
    fn cut(stream: &[u8], read_size: usize) -> Vec<Bytes> {
        let mut units = AccessUnits::default();
        let mut pictures = vec![];
        for read in stream.chunks(read_size) {
            units.arriving.extend_from_slice(read);
            pictures.extend(&mut units);
        }
        pictures
    }

    /// Checks that a stream of `pictures` is cut into just those, however it arrives.
    fn stay_whole(pictures: &[Vec<u8>]) {
        let mut stream = pictures.concat();
        stream.extend_from_slice(CHANGE);
        for read_size in 1..=stream.len() {
            assert_eq!(cut(&stream, read_size), pictures, "reads of {read_size}");
        }
    }

    #[test]
    fn cuts_pictures_that_start_with_a_delimiter() {
        stay_whole(&[
            [AUD, SPS, PPS, KEYFRAME].concat(),
            [AUD, CHANGE].concat(),
            [AUD, CHANGE].concat(),
        ]);
    }

    #[test]
    fn cuts_pictures_without_delimiters() {
        stay_whole(&[
            [SPS, PPS, KEYFRAME].concat(),
            CHANGE.to_vec(),
            CHANGE.to_vec(),
            KEYFRAME.to_vec(),
            [SPS, PPS, KEYFRAME].concat(),
        ]);
    }

    #[test]
    fn keeps_the_slices_of_a_picture_together() {
        stay_whole(&[
            [SPS, PPS, KEYFRAME, MORE_KEYFRAME, MORE_KEYFRAME].concat(),
            [CHANGE, MORE_CHANGE, MORE_CHANGE].concat(),
            [CHANGE, MORE_CHANGE].concat(),
        ]);
    }

    #[test]
    fn a_picture_is_ready_as_soon_as_the_next_one_begins() {
        let next_begins = &CHANGE[..CHANGE.len() - 1];
        assert_eq!(cut(&[CHANGE, next_begins].concat(), 1), [CHANGE]);
    }

    /// Checks which `pictures` come out of a stream, and which of those are keyframes.
    fn check(stream: &[&[u8]], expected: &[(Vec<u8>, bool)]) {
        let mut pictures = Pictures::default();
        pictures.push(&stream.concat());
        // Completes the last picture.
        pictures.push(CHANGE);
        let seen: Vec<_> = pictures.map(|p| (p.data.to_vec(), p.is_keyframe)).collect();
        assert_eq!(seen, expected);
    }

    #[test]
    fn begins_at_the_first_keyframe_that_has_an_sps_and_pps() {
        check(
            &[
                &CHANGE[5..],
                CHANGE,
                KEYFRAME,
                CHANGE,
                SPS,
                KEYFRAME,
                CHANGE,
                SPS,
                PPS,
                KEYFRAME,
                CHANGE,
            ],
            &[
                ([SPS, PPS, KEYFRAME].concat(), true),
                (CHANGE.to_vec(), false),
            ],
        );
    }

    #[test]
    fn leaves_out_anything_before_the_first_nal_unit() {
        check(
            &[b"hello", SPS, PPS, KEYFRAME],
            &[([SPS, PPS, KEYFRAME].concat(), true)],
        );
    }

    #[test]
    fn repeats_the_latest_sps_and_pps_for_keyframes_without_them() {
        let new_pps = &[0, 0, 0, 1, 0x68, 0xff, 0x38];
        check(
            &[
                SPS, PPS, KEYFRAME, CHANGE, KEYFRAME, SPS, new_pps, KEYFRAME, KEYFRAME,
            ],
            &[
                ([SPS, PPS, KEYFRAME].concat(), true),
                (CHANGE.to_vec(), false),
                ([SPS, PPS, KEYFRAME].concat(), true),
                ([SPS, new_pps, KEYFRAME].concat(), true),
                ([SPS, new_pps, KEYFRAME].concat(), true),
            ],
        );
    }

    #[test]
    fn a_delimiter_stays_in_front_of_a_repeated_sps_and_pps() {
        check(
            &[AUD, SPS, PPS, KEYFRAME, AUD, KEYFRAME],
            &[
                ([AUD, SPS, PPS, KEYFRAME].concat(), true),
                ([AUD, SPS, PPS, KEYFRAME].concat(), true),
            ],
        );
    }
}
