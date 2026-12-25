//! Keeps the boxes around cats from flickering.

use std::time::Instant;

use super::{Cat, Sighting};

/// The boxes on show.
#[derive(Default)]
pub struct Steady {}

impl Steady {
    /// Takes in what one look saw. A new cat needs a score of `appears_at`, and one on show much
    /// less. Returns whether the look found any cat, new or on show.
    pub fn update(&mut self, _seen: &[Sighting], _appears_at: f32, _now: Instant) -> bool {
        false
    }

    pub fn cats(&self) -> Vec<Cat> {
        vec![]
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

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

    /// The boxes after looks at these milliseconds, each of which saw cats at x with a score.
    fn after(looks: &[(u64, &[(f32, f32)])]) -> Vec<Cat> {
        let start = Instant::now();
        let mut steady = Steady::default();
        for (time, seen) in looks {
            let seen: Vec<_> = seen
                .iter()
                .map(|&(x, score)| Sighting { cat: cat(x), score })
                .collect();
            steady.update(&seen, APPEARS_AT, start + Duration::from_millis(*time));
        }
        steady.cats()
    }

    #[test]
    fn a_cat_appears_only_when_it_is_likely() {
        assert_eq!(after(&[(0, &[(0.1, 0.29)])]), []);
        assert_eq!(after(&[(0, &[(0.1, 0.3)])]), [cat(0.1)]);
    }

    #[test]
    fn a_cat_on_show_is_followed_even_when_it_is_hard_to_see() {
        let looks: &[(u64, &[(f32, f32)])] =
            &[(0, &[(0.1, 0.9)]), (200, &[(0.12, 0.1), (0.7, 0.2)])];
        assert_eq!(after(looks), [cat(0.12)], "the other one is not on show");
    }

    #[test]
    fn a_missed_cat_stays_for_less_than_a_second() {
        let start = (0, &[(0.1, 0.9)][..]);
        assert_eq!(after(&[start, (650, &[])]), [cat(0.1)]);
        assert_eq!(after(&[start, (1000, &[])]), []);
        let too_weak = after(&[start, (650, &[(0.1, 0.09)]), (1000, &[])]);
        assert_eq!(too_weak, []);
        let too_late = after(&[start, (1000, &[(0.1, 0.2)])]);
        assert_eq!(too_late, [], "it has to appear again");
        let seen_again = after(&[start, (650, &[(0.1, 0.1)]), (1300, &[])]);
        assert_eq!(seen_again, [cat(0.1)]);
    }

    #[test]
    fn each_cat_comes_and_goes_by_itself() {
        let looks: &[(u64, &[(f32, f32)])] = &[
            (0, &[(0.1, 0.9), (0.6, 0.9)]),
            (600, &[(0.6, 0.9)]),
            (1200, &[(0.6, 0.9)]),
        ];
        assert_eq!(after(&looks[..1]).len(), 2);
        assert_eq!(after(looks), [cat(0.6)]);
    }

    #[test]
    fn says_whether_a_look_found_a_cat() {
        let mut steady = Steady::default();
        let mut found = |score| {
            let seen = Sighting {
                cat: cat(0.1),
                score,
            };
            steady.update(&[seen], APPEARS_AT, Instant::now())
        };
        assert!(!found(0.2), "too weak to appear");
        assert!(found(0.9));
        assert!(found(0.2), "enough to stay");
        assert!(!found(0.05), "on show, but not seen");
    }
}
