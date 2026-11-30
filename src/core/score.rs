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
        if self.at == 59 && self.zeroed > 0 && self.failing < 3 {
            r.push_str(&format!(", {} at 0.0", self.zeroed));
        }
        r
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Score {
    /// Uncapped weighted score, 0–100.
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
    let ceiling = cap.map_or(100.0, |c| f64::from(c.at));
    // The epsilon absorbs float error such as 84.99999999 for an exact 85.
    let value = (raw.min(ceiling) + 1e-9).floor().clamp(0.0, 100.0) as u32;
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
        assert_eq!(s.tier, Tier::LifesAShip);
    }

    #[test]
    fn weighted_average() {
        // (2*1 + 1*0) / 3 = 66.67
        let s = compute(&[(Should, Some(1.0)), (May, Some(0.0))]);
        assert_eq!(s.value, 66);
        assert_eq!(s.tier, Tier::ReviewMeMore);
    }

    #[test]
    fn na_is_excluded() {
        let s = compute(&[(Should, Some(1.0)), (Must, None)]);
        assert_eq!(s.value, 100);
    }

    #[test]
    fn one_partial_must_caps_at_84() {
        // 5*0.99 + 2*1 + ... raw well above 84
        let mut r = vec![(Must, Some(0.99))];
        r.extend(std::iter::repeat_n((Should, Some(1.0)), 20));
        let s = compute(&r);
        assert!(s.raw > 84.0);
        assert_eq!(s.value, 84);
        assert_eq!(s.cap.unwrap().at, 84);
        assert_eq!(s.cap.unwrap().reason(), "1 MUST failing");
    }

    #[test]
    fn zero_must_caps_at_59() {
        let mut r = vec![(MustNot, Some(0.0))];
        r.extend(std::iter::repeat_n((Should, Some(1.0)), 40));
        let s = compute(&r);
        assert_eq!(s.value, 59);
        assert_eq!(s.cap.unwrap().reason(), "1 MUST failing, 1 at 0.0");
    }

    #[test]
    fn three_partial_musts_cap_at_59() {
        let mut r = vec![(Must, Some(0.9)); 3];
        r.extend(std::iter::repeat_n((Should, Some(1.0)), 40));
        let s = compute(&r);
        assert_eq!(s.value, 59);
        assert_eq!(s.cap.unwrap().reason(), "3 MUSTs failing");
    }

    #[test]
    fn cap_reported_even_when_raw_is_lower() {
        let s = compute(&[(Must, Some(0.6)), (Should, Some(1.0))]);
        // (3 + 2) / 7 = 71.4
        assert_eq!(s.value, 71);
        assert_eq!(s.cap.unwrap().at, 84);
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
}
