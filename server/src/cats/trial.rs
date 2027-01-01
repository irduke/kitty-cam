//! Tries a detector on pictures that were kept, with the same looks and visits as for the camera's.

use std::{
    error::Error,
    fs,
    io::{self, Write},
    path::Path,
    time::{Duration, Instant},
};

use image::{ImageFormat, imageops::FilterType};

use super::{Detector, PictureSize, kept, lookout::Lookout, visits::Visits};

/// After a longer time without a picture, nobody knows what was to be seen meanwhile.
const LONGEST_GAP: Duration = Duration::from_secs(5);

struct Picture {
    /// Since 1970.
    taken: Duration,
    name: String,
}

/// What came of the pictures so far.
#[derive(Default)]
struct Outcome {
    looks: u32,
    with_a_cat: u32,
    visits: u32,
    time: Duration,
    longest: Duration,
}

/// Looks at the kept pictures in `directory`, oldest first, and tells `output` of the visits that
/// it would have reported, and how long a look takes.
pub fn run(
    detector: impl Detector,
    directory: &Path,
    output: &mut impl Write,
) -> Result<(), Box<dyn Error>> {
    let size = detector.picture_size();
    let (pictures, mut skipped) = find(directory)?;
    let mut lookout = Lookout::new(detector);
    let mut visits = Visits::default();
    let mut outcome = Outcome::default();
    // Names of the first and the last picture of a visit, or of what may become one.
    let mut shown: Option<(&str, &str)> = None;
    let mut last: Option<Duration> = None;

    for Picture { taken, name } in &pictures {
        let pixels = match read(&directory.join(name), size) {
            Ok(pixels) => pixels,
            Err(problem) => {
                eprintln!("cannot read {name}: {problem}");
                skipped += 1;
                continue;
            }
        };
        if let Some(last) = last.filter(|last| *taken - *last > LONGEST_GAP) {
            // As when the camera stops.
            lookout.forget_boxes();
            visits.look(last, false);
            shown = shown.filter(|_| visits.is_ongoing());
        }
        last = Some(*taken);
        if visits.end_if_over(*taken).is_some() {
            tell_of_visit(output, shown.take())?;
        }

        let began = Instant::now();
        let has_cat = !lookout.look(&pixels).is_empty();
        let time = began.elapsed();
        outcome.looks += 1;
        outcome.time += time;
        outcome.longest = outcome.longest.max(time);
        if visits.look(*taken, has_cat) {
            outcome.visits += 1;
        }
        if has_cat {
            outcome.with_a_cat += 1;
            let first = shown.map_or(name.as_str(), |(first, _)| first);
            shown = Some((first, name));
        } else if !visits.is_ongoing() {
            shown = None;
        }
    }
    if visits.is_ongoing() {
        tell_of_visit(output, shown)?;
    }
    sum_up(output, &outcome, skipped)
}

fn tell_of_visit(output: &mut impl Write, shown: Option<(&str, &str)>) -> io::Result<()> {
    shown.map_or(Ok(()), |(first, last)| {
        writeln!(output, "Visit from {first} to {last}")
    })
}

fn sum_up(
    output: &mut impl Write,
    outcome: &Outcome,
    skipped: usize,
) -> Result<(), Box<dyn Error>> {
    let Outcome {
        looks,
        with_a_cat,
        visits,
        time,
        longest,
    } = outcome;
    if skipped > 0 {
        eprintln!("skipped {skipped} files that are not pictures kept by kitty-cam");
    }
    if *looks == 0 {
        return Err("there are no pictures kept by kitty-cam".into());
    }
    let milliseconds = |time: Duration| time.as_secs_f64() * 1000.0;
    writeln!(
        output,
        "Visits: {visits}\nPictures: {looks}, {with_a_cat} of them with a cat on show\n\
         Time for a look: {:.1} ms, at most {:.1} ms",
        milliseconds(*time / *looks),
        milliseconds(*longest)
    )?;
    Ok(())
}

/// The kept pictures, oldest first, and how many other files there are.
fn find(directory: &Path) -> io::Result<(Vec<Picture>, usize)> {
    let (mut pictures, mut others) = (vec![], 0);
    for file in fs::read_dir(directory)? {
        let name = file?.file_name();
        let name = name.to_string_lossy();
        if let Some((taken, true)) = kept::parse_name(&name) {
            pictures.push(Picture {
                taken: Duration::from_millis(taken),
                name: name.into_owned(),
            });
        } else {
            others += 1;
        }
    }
    pictures.sort_by(|a, b| (a.taken, &a.name).cmp(&(b.taken, &b.name)));
    Ok((pictures, others))
}

/// The pixels of a JPEG file as the camera would give them, blue, green and red. A picture of
/// another size is stretched, as the camera's are.
fn read(file: &Path, size: PictureSize) -> Result<Vec<u8>, Box<dyn Error>> {
    let picture = image::load_from_memory_with_format(&fs::read(file)?, ImageFormat::Jpeg)?;
    let (width, height) = (u32::try_from(size.width)?, u32::try_from(size.height)?);
    let picture = if (picture.width(), picture.height()) == (width, height) {
        picture
    } else {
        picture.resize_exact(width, height, FilterType::Triangle)
    };
    let mut pixels = picture.into_rgb8().into_raw();
    for pixel in pixels.as_chunks_mut::<3>().0 {
        pixel.reverse();
    }
    Ok(pixels)
}

#[cfg(test)]
mod tests {
    use jpeg_encoder::{ColorType, Encoder};
    use tempfile::TempDir;

    use super::*;
    use crate::cats::{PICTURE_SIZE, Sighting, TEST_THRESHOLDS, Thresholds};
    use crate::test_pattern::CAT;

    const NOW: u64 = 1_798_761_600_000;

    /// Sees a cat in every picture that is red at the top left.
    struct SeesRed;

    impl Detector for SeesRed {
        fn picture_size(&self) -> PictureSize {
            PICTURE_SIZE
        }

        fn thresholds(&self) -> Thresholds {
            TEST_THRESHOLDS
        }

        fn sightings(&mut self, picture: &[u8]) -> Result<Vec<Sighting>, Box<dyn Error>> {
            assert_eq!(picture.len(), PICTURE_SIZE.bytes());
            let is_red = picture[0] < 50 && picture[2] > 200;
            let cat = Sighting {
                cat: CAT,
                score: 0.9,
            };
            Ok(Vec::from_iter(is_red.then_some(cat)))
        }
    }

    struct Folder(TempDir);

    impl Folder {
        fn new() -> Self {
            Self(TempDir::new().unwrap())
        }

        /// Keeps a picture from this many milliseconds after the first, and returns its name.
        fn keep(&self, after: u64, has_cat: bool, (width, height): (u16, u16)) -> String {
            let name = format!("{}-cat.jpg", NOW + after);
            let colour = if has_cat { [255, 0, 0] } else { [0, 0, 255] };
            let pixels = colour.repeat(usize::from(width) * usize::from(height));
            let encoder = Encoder::new_file(self.0.path().join(&name), 95).unwrap();
            encoder
                .encode(&pixels, width, height, ColorType::Rgb)
                .unwrap();
            name
        }

        /// The names of this many pictures, 400 milliseconds apart.
        fn keep_some(&self, after: u64, count: u64, has_cat: bool) -> Vec<String> {
            (0..count)
                .map(|index| self.keep(after + index * 400, has_cat, (416, 234)))
                .collect()
        }

        /// What is said of them, without the times.
        fn run(&self) -> Vec<String> {
            let mut output = vec![];
            run(SeesRed, self.0.path(), &mut output).unwrap();
            let output = String::from_utf8(output).unwrap();
            let lines = output.lines().filter(|line| !line.starts_with("Time"));
            lines.map(str::to_owned).collect()
        }
    }

    #[test]
    fn tells_of_each_visit_with_its_first_and_last_picture() {
        let folder = Folder::new();
        folder.keep_some(0, 3, false);
        let first = folder.keep_some(2000, 10, true);
        // The same visit, as it is not gone for long enough.
        let again = folder.keep_some(300_000, 2, true);
        let second = folder.keep_some(1_200_000, 8, true);
        let expected = [
            format!("Visit from {} to {}", first[0], again[1]),
            format!("Visit from {} to {}", second[0], second[7]),
            "Visits: 2".to_owned(),
            "Pictures: 23, 20 of them with a cat on show".to_owned(),
        ];
        assert_eq!(folder.run(), expected);
    }

    #[test]
    fn looks_on_both_sides_of_a_gap_do_not_make_a_visit_together() {
        let folder = Folder::new();
        folder.keep_some(0, 7, true);
        folder.keep_some(10_000, 7, true);
        assert_eq!(folder.run()[0], "Visits: 0");
        folder.keep_some(12_800, 1, true);
        assert_eq!(
            folder.run()[0],
            format!(
                "Visit from {}-cat.jpg to {}-cat.jpg",
                NOW + 10_000,
                NOW + 12_800
            )
        );
    }

    #[test]
    fn a_glimpse_before_a_visit_is_not_part_of_it() {
        let folder = Folder::new();
        folder.keep_some(0, 1, true);
        folder.keep_some(400, 6, false);
        let visit = folder.keep_some(2800, 8, true);
        let expected = format!("Visit from {} to {}", visit[0], visit[7]);
        assert_eq!(folder.run()[0], expected);
    }

    #[test]
    fn pictures_of_another_size_are_scaled_and_other_files_skipped() {
        let folder = Folder::new();
        folder.keep(0, true, (640, 360));
        folder.keep(400, true, (200, 200));
        for name in ["holiday.jpg", "1-cat.jpg", "2-cat.jpg.new"] {
            fs::write(folder.0.path().join(name), "no picture").unwrap();
        }
        let expected = "Pictures: 2, 2 of them with a cat on show";
        assert_eq!(folder.run()[1], expected);
    }

    #[test]
    fn a_folder_without_kept_pictures_is_a_mistake() {
        let folder = Folder::new();
        fs::write(folder.0.path().join("holiday.jpg"), "no picture").unwrap();
        let result = run(SeesRed, folder.0.path(), &mut vec![]);
        assert!(result.is_err());
    }
}
