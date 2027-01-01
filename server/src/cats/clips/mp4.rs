//! Puts H.264 pictures into an MP4 file as they are, for a phone to play.

use std::{io, time::Duration};

use mp4_atom::{
    Avc1, Avcc, Codec, Dinf, Dref, DrefEntry, Encode, Ftyp, Hdlr, Matrix, Mdat, Mdhd, Mdia, Minf,
    Moov, Mvhd, Stbl, Stco, Stsc, StscEntry, Stsd, Stss, Stsz, StszSamples, Stts, SttsEntry, Tkhd,
    Trak, Url, Visual, Vmhd,
};

use crate::{camera::Frame, h264::units, quality::Quality};

/// Ticks a second of the clock of the pictures, as video usually has.
const TICKS: u64 = 90_000;
/// The same for the file as a whole.
const MILLISECONDS: u32 = 1000;

const SEQUENCE_PARAMETERS: u8 = 7;
const PICTURE_PARAMETERS: u8 = 8;
const DELIMITER: u8 = 9;

/// A file that shows `frames`, which begin with a keyframe. The last one stays until `end`.
///
/// The index comes before the pictures, which iOS needs to play it from memory.
pub(super) fn file(frames: &[Frame], end: Duration, quality: Quality) -> io::Result<Vec<u8>> {
    let begin = frames.first().ok_or_else(|| unusable("no pictures"))?;
    // Counted from the start, so that rounding does not add up.
    let tick = |time: Duration| {
        let since = time.saturating_sub(begin.timestamp).as_micros();
        u64::try_from(since * u128::from(TICKS) / 1_000_000).unwrap_or(u64::MAX)
    };
    let ends = frames
        .iter()
        .skip(1)
        .map(|next| next.timestamp)
        .chain([end]);
    let mut data = vec![];
    let (mut sizes, mut durations, mut keyframes) = (vec![], vec![], vec![]);
    for (number, (frame, until)) in (1..).zip(frames.iter().zip(ends)) {
        let before = data.len();
        for unit in units(&frame.data) {
            // The parameters are in the index, and delimiters mean nothing in a file.
            if !matches!(
                kind(unit),
                Some(SEQUENCE_PARAMETERS | PICTURE_PARAMETERS | DELIMITER) | None
            ) {
                let length = u32::try_from(unit.len()).map_err(unusable)?;
                data.extend_from_slice(&length.to_be_bytes());
                data.extend_from_slice(unit);
            }
        }
        sizes.push(u32::try_from(data.len() - before).map_err(unusable)?);
        let duration = tick(until).saturating_sub(tick(frame.timestamp));
        durations.push(u32::try_from(duration).map_err(unusable)?);
        if frame.is_keyframe {
            keyframes.push(number);
        }
    }

    let parameters = |wanted| {
        let found = units(&begin.data).find(|unit| kind(unit) == Some(wanted));
        found.ok_or_else(|| unusable("the first picture has no parameters"))
    };
    let avcc = Avcc::new(
        parameters(SEQUENCE_PARAMETERS)?,
        parameters(PICTURE_PARAMETERS)?,
    )
    .map_err(unusable)?;

    let ftyp = Ftyp {
        major_brand: b"isom".into(),
        minor_version: 512,
        compatible_brands: [b"isom", b"iso2", b"avc1", b"mp41"]
            .map(Into::into)
            .to_vec(),
    };
    let mut moov = index(avcc, quality, sizes, &durations, keyframes, tick(end));
    let mut file = vec![];
    ftyp.encode(&mut file).map_err(unusable)?;
    // Where the pictures begin depends on the size of the index, which this number does not change.
    let mut measured = vec![];
    moov.encode(&mut measured).map_err(unusable)?;
    const HEADER: usize = 8;
    let offset = file.len() + measured.len() + HEADER;
    let offset = u32::try_from(offset).map_err(unusable)?;
    let stbl = &mut moov.trak[0].mdia.minf.stbl;
    stbl.stco = Some(Stco {
        entries: vec![offset],
    });
    moov.encode(&mut file).map_err(unusable)?;
    Mdat { data }.encode(&mut file).map_err(unusable)?;
    Ok(file)
}

/// The `moov` box: one video track, with all its pictures in one piece.
fn index(
    avcc: Avcc,
    quality: Quality,
    sizes: Vec<u32>,
    durations: &[u32],
    keyframes: Vec<u32>,
    ticks: u64,
) -> Moov {
    let (width, height) = quality.size();
    let (width, height) = (width as u16, height as u16);
    let duration = ticks * u64::from(MILLISECONDS) / TICKS;
    // Neither turned nor scaled.
    let matrix = Matrix {
        a: 0x0001_0000,
        b: 0,
        u: 0,
        c: 0,
        d: 0x0001_0000,
        v: 0,
        x: 0,
        y: 0,
        w: 0x4000_0000,
    };
    let mut times: Vec<SttsEntry> = vec![];
    for &sample_delta in durations {
        match times.last_mut() {
            Some(last) if last.sample_delta == sample_delta => last.sample_count += 1,
            _ => times.push(SttsEntry {
                sample_count: 1,
                sample_delta,
            }),
        }
    }
    let one_piece = StscEntry {
        first_chunk: 1,
        samples_per_chunk: sizes.len() as u32,
        sample_description_index: 1,
    };
    let avc1 = Avc1 {
        visual: Visual {
            data_reference_index: 1,
            width,
            height,
            ..Visual::default()
        },
        avcc,
        ..Avc1::default()
    };
    Moov {
        mvhd: Mvhd {
            creation_time: 0,
            modification_time: 0,
            timescale: MILLISECONDS,
            duration: Some(duration),
            rate: 1.into(),
            volume: 1.into(),
            matrix: matrix.clone(),
            next_track_id: 2,
        },
        trak: vec![Trak {
            tkhd: Tkhd {
                track_id: 1,
                duration: Some(duration),
                enabled: true,
                in_movie: true,
                matrix,
                width: width.into(),
                height: height.into(),
                ..Tkhd::default()
            },
            mdia: Mdia {
                mdhd: Mdhd {
                    timescale: TICKS as u32,
                    duration: Some(ticks),
                    language: "und".into(),
                    ..Mdhd::default()
                },
                hdlr: Hdlr {
                    handler: b"vide".into(),
                    name: "VideoHandler".into(),
                },
                minf: Minf {
                    vmhd: Some(Vmhd::default()),
                    dinf: Dinf {
                        dref: Dref {
                            // The pictures are in this file.
                            entries: vec![DrefEntry::Url(Url::default())],
                        },
                    },
                    stbl: Stbl {
                        stsd: Stsd {
                            codecs: vec![Codec::Avc1(avc1)],
                        },
                        stts: Stts { entries: times },
                        stss: Some(Stss { entries: keyframes }),
                        stsc: Stsc {
                            entries: vec![one_piece],
                        },
                        stsz: Stsz {
                            samples: StszSamples::Different { sizes },
                        },
                        stco: Some(Stco { entries: vec![0] }),
                        ..Stbl::default()
                    },
                    ..Minf::default()
                },
                ..Mdia::default()
            },
            ..Trak::default()
        }],
        ..Moov::default()
    }
}

/// What kind of NAL unit this is.
fn kind(unit: &[u8]) -> Option<u8> {
    unit.first().map(|header| header & 0x1f)
}

fn unusable(problem: impl Into<Box<dyn std::error::Error + Send + Sync>>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, problem)
}

#[cfg(test)]
mod tests {
    use std::{fs, process::Command};

    use mp4_atom::{Any, DecodeMaybe};
    use tempfile::TempDir;

    use super::*;
    use crate::h264::Pictures;

    /// Pictures of the test pattern, with a keyframe every 15. The time between them is uneven, as
    /// from a real camera.
    fn filmed(count: u32) -> (Vec<Frame>, Duration) {
        let mut pictures = Pictures::default();
        pictures.push(include_bytes!("../../../assets/test-pattern.h264"));
        let time = |index: u32| {
            let late = if index % 2 == 0 { 0 } else { 10 };
            Duration::from_millis(u64::from(index) * 40 + late + 5000)
        };
        let frames = (0..count)
            .zip(pictures)
            .map(|(index, picture)| Frame {
                data: picture.data,
                timestamp: time(index),
                is_keyframe: picture.is_keyframe,
            })
            .collect();
        (frames, time(count))
    }

    fn atoms(mut file: &[u8]) -> Vec<Any> {
        std::iter::from_fn(|| Any::decode_maybe(&mut file).expect("only whole boxes")).collect()
    }

    fn output(command: &mut Command) -> String {
        let output = command.output().expect("ffmpeg is installed");
        let problems = String::from_utf8_lossy(&output.stderr).into_owned();
        assert!(output.status.success() && problems.is_empty(), "{problems}");
        String::from_utf8(output.stdout).unwrap()
    }

    #[test]
    fn ffmpeg_plays_every_picture_at_its_time() {
        let (frames, end) = filmed(40);
        let home = TempDir::new().unwrap();
        let path = home.path().join("clip.mp4");
        fs::write(&path, file(&frames, end, Quality::High).unwrap()).unwrap();

        output(
            Command::new("ffmpeg")
                .args(["-v", "error", "-xerror", "-i"])
                .arg(&path)
                // As they are, not at a steady rate.
                .args(["-fps_mode", "passthrough", "-enc_time_base", "1/90000"])
                .args(["-f", "null", "-"]),
        );
        let probe = |entries: &str| {
            output(
                Command::new("ffprobe")
                    .args(["-v", "error", "-count_frames", "-show_entries", entries])
                    .args(["-of", "csv=p=0"])
                    .arg(&path),
            )
        };
        let stream = probe("stream=codec_name,width,height,nb_read_frames");
        assert_eq!(stream.trim(), "h264,1280,720,40");
        let times: Vec<u64> = probe("frame=pts_time")
            .split_whitespace()
            .map(|time| {
                (time.trim_end_matches(',').parse::<f64>().unwrap() * 1000.0).round() as u64
            })
            .collect();
        let expected: Vec<_> = frames
            .iter()
            .map(|frame| (frame.timestamp - frames[0].timestamp).as_millis() as u64)
            .collect();
        assert_eq!(times, expected);
        let length: f64 = probe("format=duration").trim().parse().unwrap();
        assert!((length - 1.6).abs() < 0.001, "{length} s");
    }

    /// What iOS is particular about.
    #[test]
    fn the_index_comes_first_and_says_what_the_video_is() {
        let (frames, end) = filmed(40);
        let file = file(&frames, end, Quality::High).unwrap();
        let [Any::Ftyp(ftyp), Any::Moov(moov), Any::Mdat(mdat)] = &atoms(&file)[..] else {
            panic!("ftyp, moov and mdat, in this order");
        };
        let brands: Vec<_> = ftyp
            .compatible_brands
            .iter()
            .map(|b| b.to_string())
            .collect();
        assert_eq!(brands, ["isom", "iso2", "avc1", "mp41"]);
        assert_eq!(ftyp.major_brand.to_string(), "isom");

        let track = &moov.trak[0];
        assert!(track.edts.is_none(), "no edit list");
        assert_eq!(
            moov.mvhd.duration,
            Some(1600 * u64::from(moov.mvhd.timescale) / 1000)
        );
        assert_eq!(track.mdia.mdhd.timescale, 90_000);
        let stbl = &track.mdia.minf.stbl;
        let [Codec::Avc1(avc1)] = &stbl.stsd.codecs[..] else {
            panic!("H.264 as avc1");
        };
        assert_eq!((avc1.visual.width, avc1.visual.height), (1280, 720));
        let sps = &avc1.avcc.sequence_parameter_sets[0];
        assert_eq!(sps[0] & 0x1f, 7);
        let profile = [
            avc1.avcc.avc_profile_indication,
            avc1.avcc.profile_compatibility,
            avc1.avcc.avc_level_indication,
        ];
        assert_eq!(profile, sps[1..4]);
        assert_eq!(avc1.avcc.picture_parameter_sets[0][0] & 0x1f, 8);
        let keyframes = &stbl
            .stss
            .as_ref()
            .expect("not every picture is one")
            .entries;
        assert_eq!(keyframes, &[1, 16, 31]);

        // Each picture is a list of units with their lengths, without what the index holds.
        let StszSamples::Different { sizes } = &stbl.stsz.samples else {
            panic!("pictures differ in size");
        };
        assert_eq!(sizes.len(), 40);
        let mut rest = &mdat.data[..];
        for &size in sizes {
            let (mut sample, after) = rest.split_at(size as usize);
            rest = after;
            while let Some((length, unit)) = sample.split_first_chunk::<4>() {
                let (unit, next) = unit.split_at(u32::from_be_bytes(*length) as usize);
                assert!(![7, 8, 9].contains(&(unit[0] & 0x1f)), "{:?}", unit[0]);
                sample = next;
            }
            assert!(sample.is_empty());
        }
        assert!(rest.is_empty());
        let offset = stbl.stco.as_ref().unwrap().entries[0] as usize;
        assert_eq!(file[offset..], mdat.data);
    }
}
