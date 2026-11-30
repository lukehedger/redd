//! RFC 2119 requirement levels and their weights.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Level {
    #[serde(rename = "MUST")]
    Must,
    #[serde(rename = "MUST NOT")]
    MustNot,
    #[serde(rename = "SHOULD")]
    Should,
    #[serde(rename = "SHOULD NOT")]
    ShouldNot,
    #[serde(rename = "MAY")]
    May,
}

impl Level {
    /// Scoring weight (SPEC §4).
    pub fn weight(self) -> u32 {
        match self {
            Level::Must | Level::MustNot => 5,
            Level::Should | Level::ShouldNot => 2,
            Level::May => 1,
        }
    }

    /// `NOT` levels pass when the thing the check measures is absent.
    pub fn is_negated(self) -> bool {
        matches!(self, Level::MustNot | Level::ShouldNot)
    }

    /// MUST and MUST NOT both count towards the score cap.
    pub fn is_must(self) -> bool {
        matches!(self, Level::Must | Level::MustNot)
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Level::Must => "MUST",
            Level::MustNot => "MUST NOT",
            Level::Should => "SHOULD",
            Level::ShouldNot => "SHOULD NOT",
            Level::May => "MAY",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn weights_follow_spec() {
        assert_eq!(Level::Must.weight(), 5);
        assert_eq!(Level::MustNot.weight(), 5);
        assert_eq!(Level::Should.weight(), 2);
        assert_eq!(Level::ShouldNot.weight(), 2);
        assert_eq!(Level::May.weight(), 1);
    }

    #[test]
    fn negation_and_must() {
        assert!(Level::MustNot.is_negated());
        assert!(Level::ShouldNot.is_negated());
        assert!(!Level::Must.is_negated());
        assert!(Level::MustNot.is_must());
        assert!(!Level::Should.is_must());
    }
}
