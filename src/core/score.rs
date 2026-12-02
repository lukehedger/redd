//! Weighted score, MUST caps and tier (SPEC §4).

use super::level::Level;
use super::tier::Tier;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cap {
    pub at: u32,
    /// MUST / MUST NOT results below 1.0.
    pub failing: usize,
    /// MUST / MUST NOT results at exactly 0.0.
    pub zeroed: usize,
}

impl Cap {
    pub fn reason(&self) -> String {
        let s = if self.failing == 1 { "" } else { "s" };
        let mut r = format!("{} MUST{s} failing", self.failing);
        // At 59 with fewer than three failing, a MUST must be at 0.0.
        if self.at == 59 && self.failing < 3 {
            r.push_str(&format!(", {} at 0.0", self.zeroed));
        }
        r
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Score {
    /// Weighted score before any cap, 0–100.
    pub raw: f64,
    /// Final integer percentage.
    pub value: u32,
    pub cap: Option<Cap>,
    pub tier: Tier,
}

/// Computes the score over `(level, result)` pairs, where `result` is `None`
/// for n/a. An empty applicable set scores 0: readiness is unproven.
pub fn compute(results: &[(Level, Option<f64>)]) -> Score {
    let applicable = results.iter().filter_map(|(l, r)| r.map(|r| (*l, r)));
    let (mut num, mut den) = (0.0_f64, 0_u32);
    let (mut failing, mut zeroed) = (0, 0);
    for (level, r) in applicable {
        num += f64::from(level.weight()) * r;
        den += level.weight();
        if level.is_must() && r < 1.0 {
            failing += 1;
            if r <= 0.0 {
                zeroed += 1;
            }
        }
    }
    let raw = if den == 0 {
        0.0
    } else {
        100.0 * num / f64::from(den)
    };
    let cap = match (failing, zeroed) {
        (0, _) => None,
        (f, z) if f >= 3 || z > 0 => Some(Cap {
            at: 59,
            failing,
            zeroed,
        }),
        _ => Some(Cap {
            at: 84,
            failing,
            zeroed,
        }),
    };
    // A cap scales the raw score into 0..=cap rather than clamping it, so
    // how far below full marks a capped repo sits still shows, and every
    // fix still raises the score.
    let ceiling = cap.map_or(100.0, |c| f64::from(c.at));
    // The epsilon absorbs float error such as 84.99999999 for an exact 85.
    let value = (raw * ceiling / 100.0 + 1e-9).floor().clamp(0.0, 100.0) as u32;
    Score {
        raw,
        value,
        cap,
        tier: Tier::from_score(value),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Level::*;

    #[test]
    fn all_passing_is_100() {
        let s = compute(&[(Must, Some(1.0)), (Should, Some(1.0)), (May, None)]);
        assert_eq!(s.value, 100);
        assert_eq!(s.cap, None);
        assert_eq!(s.tier, Tier::Ready);
    }

    #[test]
    fn weighted_average() {
        // (2*1 + 1*0) / 3 = 66.67
        let s = compute(&[(Should, Some(1.0)), (May, Some(0.0))]);
        assert_eq!(s.value, 66);
        assert_eq!(s.tier, Tier::Steady);
    }

    #[test]
    fn na_is_excluded() {
        let s = compute(&[(Should, Some(1.0)), (Must, None)]);
        assert_eq!(s.value, 100);
    }

    #[test]
    fn one_partial_must_caps_at_84() {
        // (4.95 + 40) / 45 = 99.89, scaled by 0.84 = 83.9
        let mut r = vec![(Must, Some(0.99))];
        r.extend(std::iter::repeat_n((Should, Some(1.0)), 20));
        let s = compute(&r);
        assert_eq!(s.value, 83);
        assert_eq!(s.cap.unwrap().at, 84);
        assert_eq!(s.cap.unwrap().reason(), "1 MUST failing");
    }

    #[test]
    fn zero_must_caps_at_59() {
        // 80 / 85 = 94.1, scaled by 0.59 = 55.5
        let mut r = vec![(MustNot, Some(0.0))];
        r.extend(std::iter::repeat_n((Should, Some(1.0)), 40));
        let s = compute(&r);
        assert_eq!(s.value, 55);
        assert_eq!(s.cap.unwrap().at, 59);
        assert_eq!(s.cap.unwrap().reason(), "1 MUST failing, 1 at 0.0");
    }

    #[test]
    fn three_partial_musts_cap_at_59() {
        // (13.5 + 80) / 95 = 98.4, scaled by 0.59 = 58.1
        let mut r = vec![(Must, Some(0.9)); 3];
        r.extend(std::iter::repeat_n((Should, Some(1.0)), 40));
        let s = compute(&r);
        assert_eq!(s.value, 58);
        assert_eq!(s.cap.unwrap().at, 59);
        assert_eq!(s.cap.unwrap().reason(), "3 MUSTs failing");
    }

    #[test]
    fn a_cap_scales_rather_than_clamps() {
        // (3 + 2) / 7 = 71.4, scaled by 0.84 = 60.0
        let s = compute(&[(Must, Some(0.6)), (Should, Some(1.0))]);
        assert!((s.raw - 500.0 / 7.0).abs() < 1e-9);
        assert_eq!(s.value, 60);
        assert_eq!(s.cap.unwrap().at, 84);
    }

    /// The default set has 14 MUSTs and 8 SHOULDs.
    fn default_shape(musts_at_zero: usize, shoulds_at_zero: usize) -> Vec<(Level, Option<f64>)> {
        let mut r = vec![(Must, Some(0.0)); musts_at_zero];
        r.extend(vec![(Must, Some(1.0)); 14 - musts_at_zero]);
        r.extend(vec![(Should, Some(0.0)); shoulds_at_zero]);
        r.extend(vec![(Should, Some(1.0)); 8 - shoulds_at_zero]);
        r
    }

    #[test]
    fn capped_repos_keep_their_distance() {
        // 71 / 86 = 82.6, scaled by 0.59 = 48.7
        let three = compute(&default_shape(3, 0));
        // 34 / 86 = 39.5, scaled by 0.59 = 23.3
        let eight = compute(&default_shape(8, 6));
        assert_eq!((three.value, eight.value), (48, 23));
    }

    #[test]
    fn fixes_under_a_cap_still_count() {
        // Fixing a SHOULD, or one of two zeroed MUSTs, used to gain nothing
        // at 59.
        let base = compute(&default_shape(2, 1)).value;
        assert!(compute(&default_shape(2, 0)).value > base);
        assert!(compute(&default_shape(1, 1)).value > base);
    }

    #[test]
    fn empty_scores_zero() {
        assert_eq!(compute(&[]).value, 0);
        assert_eq!(compute(&[(Must, None)]).value, 0);
    }

    #[test]
    fn exact_boundary_survives_float_error() {
        // 17 SHOULDs at 1.0 and 3 SHOULDs at 0.0 → exactly 85.
        let mut r = vec![(Should, Some(1.0)); 17];
        r.extend(vec![(Should, Some(0.0)); 3]);
        assert_eq!(compute(&r).value, 85);
        // 0.1-based results that sum with float error.
        let r = vec![(May, Some(0.7)), (May, Some(1.0)), (May, Some(0.85))];
        assert_eq!(compute(&r).value, 85);
    }

    mod properties {
        use super::*;
        use proptest::prelude::*;

        fn level() -> impl Strategy<Value = Level> {
            prop_oneof![
                Just(Must),
                Just(MustNot),
                Just(Should),
                Just(ShouldNot),
                Just(May)
            ]
        }

        fn result() -> impl Strategy<Value = Option<f64>> {
            prop_oneof![
                1 => Just(None),
                1 => Just(Some(0.0)),
                2 => Just(Some(1.0)),
                4 => (0.0..=1.0_f64).prop_map(Some),
            ]
        }

        fn results() -> impl Strategy<Value = Vec<(Level, Option<f64>)>> {
            prop::collection::vec((level(), result()), 0..30)
        }

        fn musts_below(rs: &[(Level, Option<f64>)], bar: f64) -> usize {
            rs.iter()
                .filter(|(l, r)| l.is_must() && r.is_some_and(|r| r < bar))
                .count()
        }

        proptest! {
            #[test]
            fn score_is_a_percentage_and_tier_follows_it(rs in results()) {
                let s = compute(&rs);
                prop_assert!(s.value <= 100);
                prop_assert_eq!(s.tier, Tier::from_score(s.value));
            }

            #[test]
            fn a_failing_must_blocks_the_top_tier(rs in results()) {
                let s = compute(&rs);
                if musts_below(&rs, 1.0) > 0 {
                    prop_assert!(s.value <= 84);
                    prop_assert_ne!(s.tier, Tier::Ready);
                }
            }

            #[test]
            fn a_zeroed_or_third_failing_must_caps_at_59(rs in results()) {
                let s = compute(&rs);
                let zeroed = rs.iter().any(|(l, r)| l.is_must() && *r == Some(0.0));
                if zeroed || musts_below(&rs, 1.0) >= 3 {
                    prop_assert!(s.value <= 59);
                }
            }

            #[test]
            fn raising_a_result_never_lowers_the_score(
                rs in results(),
                i in any::<prop::sample::Index>(),
                to in 0.0..=1.0_f64,
            ) {
                prop_assume!(!rs.is_empty());
                let i = i.index(rs.len());
                let Some(from) = rs[i].1 else { return Ok(()) };
                prop_assume!(to >= from);
                let mut raised = rs.clone();
                raised[i].1 = Some(to);
                prop_assert!(compute(&raised).value >= compute(&rs).value);
            }

            #[test]
            fn na_results_do_not_count(rs in results(), l in level()) {
                let mut with_na = rs.clone();
                with_na.push((l, None));
                prop_assert_eq!(compute(&with_na), compute(&rs));
            }
        }
    }

    #[test]
    fn cap_reason_mentions_zeroes_only_below_three_failing() {
        let s = compute(&[(Must, Some(0.0)), (Must, Some(0.5)), (Must, Some(0.5))]);
        assert_eq!(s.cap.unwrap().reason(), "3 MUSTs failing");
        let s = compute(&[(Must, Some(0.0)), (Must, Some(0.5))]);
        assert_eq!(s.cap.unwrap().reason(), "2 MUSTs failing, 1 at 0.0");
    }
}
