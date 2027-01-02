//! Looks for cats whichever way up they lie, one look at each picture.

use super::{Cat, Detector, Sighting, Thresholds, steady::Steady};
use crate::problem_log::ProblemLog;

/// A detector that keeps looking the way that last found a cat. After a look that finds none, it
/// looks at the next picture the other way round.
pub struct Lookout<D> {
    detector: D,
    turned: bool,
    boxes: Steady,
    saw_something: bool,
    problems: ProblemLog,
}

impl<D: Detector> Lookout<D> {
    pub fn new(detector: D) -> Self {
        Self {
            detector,
            turned: false,
            boxes: Steady::default(),
            saw_something: false,
            problems: ProblemLog::default(),
        }
    }

    /// Lets the boxes go, which are of no use for pictures from a later run of the camera. The way
    /// up stays, as the camera does.
    pub fn forget_boxes(&mut self) {
        self.boxes = Steady::default();
    }

    /// The boxes to show after this picture. A detector that fails has seen nothing.
    pub fn look(&mut self, picture: &[u8]) -> Vec<Cat> {
        let Thresholds {
            appears_at,
            appears_at_when_turned,
            stays_at,
        } = self.detector.thresholds();
        let (seen, appears_at) = if self.turned {
            let seen = self.sightings(&turn_picture(picture));
            (
                seen.into_iter().map(turn_back).collect(),
                appears_at_when_turned,
            )
        } else {
            (self.sightings(picture), appears_at)
        };
        self.saw_something = !seen.is_empty();
        if !self.boxes.update(&seen, appears_at, stays_at) {
            self.turned = !self.turned;
        }
        self.boxes.cats()
    }

    /// The boxes to show after a picture that could not be looked at.
    pub fn saw_nothing(&mut self) -> Vec<Cat> {
        let stays_at = self.detector.thresholds().stays_at;
        self.saw_something = false;
        self.boxes.update(&[], stays_at, stays_at);
        self.boxes.cats()
    }

    /// Whether the detector saw anything in the last picture, however unlikely a cat.
    pub fn saw_something(&self) -> bool {
        self.saw_something
    }

    fn sightings(&mut self, picture: &[u8]) -> Vec<Sighting> {
        match self.detector.sightings(picture) {
            Ok(seen) => {
                self.problems.solved();
                seen
            }
            Err(problem) => {
                self.problems
                    .log(format!("cannot look for cats: {problem}"));
                vec![]
            }
        }
    }
}

/// Turns a picture by 180 degrees: its pixels in reverse order, each as it was.
fn turn_picture(picture: &[u8]) -> Vec<u8> {
    picture.rchunks_exact(3).flatten().copied().collect()
}

/// Where the camera sees what was found in a turned picture.
fn turn_back(sighting: Sighting) -> Sighting {
    let cat = sighting.cat;
    Sighting {
        cat: Cat {
            x: 1.0 - cat.x - cat.width,
            y: 1.0 - cat.y - cat.height,
            ..cat
        },
        ..sighting
    }
}

#[cfg(test)]
mod tests {
    use std::{collections::VecDeque, error::Error};

    use super::*;
    use crate::cats::{PICTURE_SIZE, PictureSize, Sighting, TEST_THRESHOLDS};

    /// The cat as the camera sees it, and in the picture turned by 180 degrees.
    const CAT: Cat = Cat {
        x: 0.125,
        y: 0.25,
        width: 0.5,
        height: 0.125,
    };
    const TURNED_CAT: Cat = Cat {
        x: 0.375,
        y: 0.625,
        ..CAT
    };

    /// Says what it was told to, and remembers which way up each picture was.
    struct Scripted {
        answers: VecDeque<Vec<Sighting>>,
        looks: Vec<&'static str>,
    }

    impl Detector for Scripted {
        fn picture_size(&self) -> PictureSize {
            PICTURE_SIZE
        }

        fn thresholds(&self) -> Thresholds {
            TEST_THRESHOLDS
        }

        fn sightings(&mut self, seen: &[u8]) -> Result<Vec<Sighting>, Box<dyn Error>> {
            let mut turned = picture();
            // Only the corner is not black.
            turned.rotate_left(3);
            let look = match seen {
                _ if seen == picture() => "upright",
                _ if seen == turned => "turned",
                _ => "neither",
            };
            self.looks.push(look);
            Ok(self.answers.pop_front().expect("no further look"))
        }
    }

    /// Black, with one pixel at the top left whose blue, green and red differ.
    fn picture() -> Vec<u8> {
        let mut picture = vec![0; PICTURE_SIZE.bytes()];
        picture[..3].copy_from_slice(&[1, 2, 3]);
        picture
    }

    /// The way of each look, and the boxes after it, for a detector that sees these cats.
    fn looks(seen: &[Option<(Cat, f32)>]) -> (Vec<&'static str>, Vec<Vec<Cat>>) {
        let sightings = |seen: &Option<(Cat, f32)>| {
            seen.iter()
                .map(|&(cat, score)| Sighting { cat, score })
                .collect()
        };
        let mut lookout = Lookout::new(Scripted {
            answers: seen.iter().map(sightings).collect(),
            looks: vec![],
        });
        let boxes = seen.iter().map(|_| lookout.look(&picture())).collect();
        (lookout.detector.looks, boxes)
    }

    #[test]
    fn looks_the_other_way_round_until_it_finds_a_cat() {
        let (ways, _) = looks(&[
            None,
            None,
            None,
            Some((TURNED_CAT, 0.9)),
            Some((TURNED_CAT, 0.1)),
            None,
            Some((CAT, 0.9)),
            Some((CAT, 0.1)),
        ]);
        let expected = [
            "upright", "turned", "upright", "turned", "turned", "turned", "upright", "upright",
        ];
        assert_eq!(ways, expected);
    }

    #[test]
    fn a_cat_in_a_turned_picture_is_shown_where_the_camera_sees_it() {
        let (_, boxes) = looks(&[None, Some((TURNED_CAT, 0.5))]);
        assert_eq!(boxes, [vec![], vec![CAT]]);
    }

    #[test]
    fn a_cat_in_a_turned_picture_must_be_more_likely_to_appear() {
        let (ways, boxes) = looks(&[Some((CAT, 0.29)), Some((TURNED_CAT, 0.49)), None]);
        assert_eq!(boxes, [[], [], []]);
        assert_eq!(ways, ["upright", "turned", "upright"], "neither is a find");
        assert_eq!(looks(&[Some((CAT, 0.3))]).1, [[CAT]]);
    }

    #[test]
    fn a_box_stays_while_one_look_misses_the_cat() {
        let (ways, boxes) = looks(&[Some((CAT, 0.9)), None, None, Some((CAT, 0.1))]);
        assert_eq!(ways, ["upright", "upright", "turned", "upright"]);
        assert_eq!(boxes, [[CAT]; 4]);
    }
}
