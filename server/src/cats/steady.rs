//! Keeps the boxes around cats from flickering.

use std::mem;

use super::{Cat, Sighting};

/// The score that keeps a box on show, where a cat is likely still to be.
const STAYS_AT: f32 = 0.1;
/// Boxes that overlap this much are taken to be around the same cat.
const SAME_CAT: f32 = 0.3;
/// How many looks a box stays without being seen: more than a missed look, one the other way round
/// and the next one. Counted, so that it holds at any pace.
const MOST_MISSES: u32 = 4;

struct Shown {
    cat: Cat,
    /// Looks since it was last seen.
    missed: u32,
}

/// The boxes on show.
#[derive(Default)]
pub struct Steady {
    shown: Vec<Shown>,
}

impl Steady {
    /// Takes in what one look saw. A new cat needs a score of `appears_at`, and one on show much
    /// less. Returns whether the look found any cat, new or on show.
    pub fn update(&mut self, seen: &[Sighting], appears_at: f32) -> bool {
        let mut unseen = mem::take(&mut self.shown);
        unseen.retain(|shown| shown.missed < MOST_MISSES);
        let mut new = vec![];
        for sighting in seen {
            match same_cat(&unseen, &sighting.cat) {
                Some(index) if sighting.score >= STAYS_AT => {
                    unseen.remove(index);
                    self.show(sighting.cat);
                }
                None if sighting.score >= appears_at => new.push(sighting.cat),
                _ => {}
            }
        }
        // A new cat may be one that ran out of its box.
        for cat in new {
            if let Some(index) = nearest(&unseen, &cat) {
                unseen.remove(index);
            }
            self.show(cat);
        }
        let found = !self.shown.is_empty();
        for shown in &mut unseen {
            shown.missed += 1;
        }
        self.shown.append(&mut unseen);
        found
    }

    fn show(&mut self, cat: Cat) {
        self.shown.push(Shown { cat, missed: 0 });
    }

    pub fn cats(&self) -> Vec<Cat> {
        self.shown.iter().map(|shown| shown.cat).collect()
    }
}

/// The box that `cat` overlaps most, if it does so enough to be the same cat.
fn same_cat(boxes: &[Shown], cat: &Cat) -> Option<usize> {
    let overlaps = boxes.iter().map(|shown| shown.cat.overlap(cat));
    overlaps
        .enumerate()
        .filter(|&(_, overlap)| overlap >= SAME_CAT)
        .max_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(index, _)| index)
}

/// The box whose centre is nearest to that of `cat`.
fn nearest(boxes: &[Shown], cat: &Cat) -> Option<usize> {
    let distances = boxes.iter().map(|shown| distance(&shown.cat, cat));
    distances
        .enumerate()
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(index, _)| index)
}

/// How far apart the centres of two boxes are.
fn distance(a: &Cat, b: &Cat) -> f32 {
    let centre = |cat: &Cat| (cat.x + cat.width / 2.0, cat.y + cat.height / 2.0);
    let ((ax, ay), (bx, by)) = (centre(a), centre(b));
    (ax - bx).hypot(ay - by)
}

#[cfg(test)]
mod tests {
    use super::*;

    const APPEARS_AT: f32 = 0.3;

    fn cat(x: f32) -> Cat {
        Cat {
            x,
            y: 0.2,
            width: 0.2,
            height: 0.4,
        }
    }

    /// The boxes after these looks, each of which saw cats at x with a score.
    fn after(looks: &[&[(f32, f32)]]) -> Vec<Cat> {
        let mut steady = Steady::default();
        for seen in looks {
            let seen: Vec<_> = seen
                .iter()
                .map(|&(x, score)| Sighting { cat: cat(x), score })
                .collect();
            steady.update(&seen, APPEARS_AT);
        }
        steady.cats()
    }

    fn from_the_left(mut cats: Vec<Cat>) -> Vec<Cat> {
        cats.sort_by(|a, b| a.x.total_cmp(&b.x));
        cats
    }

    #[test]
    fn a_cat_appears_only_when_it_is_likely() {
        assert_eq!(after(&[&[(0.1, 0.29)]]), []);
        assert_eq!(after(&[&[(0.1, 0.3)]]), [cat(0.1)]);
    }

    #[test]
    fn a_cat_on_show_is_followed_even_when_it_is_hard_to_see() {
        let looks: &[&[(f32, f32)]] = &[&[(0.1, 0.9)], &[(0.12, 0.1), (0.7, 0.2)]];
        assert_eq!(after(looks), [cat(0.12)], "the other one is not on show");
    }

    #[test]
    fn a_missed_cat_stays_for_a_few_looks() {
        let start: &[(f32, f32)] = &[(0.1, 0.9)];
        let missed = |times| [vec![start], vec![&[][..]; times]].concat();
        assert_eq!(after(&missed(4)), [cat(0.1)]);
        assert_eq!(after(&missed(5)), []);
        let mut too_weak = missed(3);
        too_weak.extend([&[(0.1, 0.09)][..], &[]]);
        assert_eq!(after(&too_weak), []);
        let mut last_chance = missed(3);
        last_chance.push(&[(0.1, 0.2)]);
        assert_eq!(after(&last_chance), [cat(0.1)]);
        let mut too_late = missed(4);
        too_late.push(&[(0.1, 0.2)]);
        assert_eq!(after(&too_late), [], "it has to appear again");
        let mut seen_again = missed(3);
        seen_again.push(&[(0.1, 0.1)]);
        seen_again.extend([&[][..]; 4]);
        assert_eq!(after(&seen_again), [cat(0.1)]);
    }

    #[test]
    fn each_cat_comes_and_goes_by_itself() {
        let other: &[(f32, f32)] = &[(0.6, 0.9)];
        let mut looks = vec![&[(0.1, 0.9), (0.6, 0.9)][..]];
        assert_eq!(after(&looks).len(), 2);
        looks.extend([other; 5]);
        assert_eq!(after(&looks), [cat(0.6)]);
    }

    #[test]
    fn a_running_cat_leaves_no_boxes_behind() {
        // Too far from one look to the next for its boxes to overlap much.
        let mut looks: Vec<&[(f32, f32)]> = vec![&[(0.1, 0.9)], &[(0.25, 0.9)], &[(0.4, 0.9)]];
        assert_eq!(after(&looks), [cat(0.4)]);
        looks.extend([&[][..], &[(0.55, 0.9)]]);
        assert_eq!(after(&looks), [cat(0.55)], "also after a missed look");
    }

    #[test]
    fn a_running_cat_does_not_take_the_box_of_another() {
        let start: &[(f32, f32)] = &[(0.6, 0.9), (0.1, 0.9)];
        let missed = after(&[start, &[(0.25, 0.9)]]);
        assert_eq!(from_the_left(missed), [cat(0.25), cat(0.6)]);
        // Nearer to the other cat's box than to its own.
        let hard_to_see = after(&[start, &[(0.4, 0.9), (0.6, 0.1)]]);
        assert_eq!(from_the_left(hard_to_see), [cat(0.4), cat(0.6)]);
    }

    #[test]
    fn a_cat_keeps_its_own_box_next_to_another() {
        let looks: &[&[(f32, f32)]] = &[&[(0.1, 0.9), (0.19, 0.9)], &[(0.19, 0.9)]];
        assert_eq!(from_the_left(after(looks)), [cat(0.1), cat(0.19)]);
    }

    #[test]
    fn says_whether_a_look_found_a_cat() {
        let mut steady = Steady::default();
        let mut found = |score| {
            let seen = Sighting {
                cat: cat(0.1),
                score,
            };
            steady.update(&[seen], APPEARS_AT)
        };
        assert!(!found(0.2), "too weak to appear");
        assert!(found(0.9));
        assert!(found(0.2), "enough to stay");
        assert!(!found(0.05), "on show, but not seen");
    }
}
