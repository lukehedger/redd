//! Tiers come only from the final score (SPEC §5).

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Tier {
    NotYet,
    Steady,
    Ready,
}

impl Tier {
    pub fn from_score(score: u32) -> Tier {
        match score {
            85.. => Tier::Ready,
            60..=84 => Tier::Steady,
            _ => Tier::NotYet,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Tier::Ready => "Ready",
            Tier::Steady => "Steady",
            Tier::NotYet => "Not Yet",
        }
    }

    pub fn slug(self) -> &'static str {
        match self {
            Tier::Ready => "ready",
            Tier::Steady => "steady",
            Tier::NotYet => "not-yet",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn boundaries() {
        assert_eq!(Tier::from_score(100), Tier::Ready);
        assert_eq!(Tier::from_score(85), Tier::Ready);
        assert_eq!(Tier::from_score(84), Tier::Steady);
        assert_eq!(Tier::from_score(60), Tier::Steady);
        assert_eq!(Tier::from_score(59), Tier::NotYet);
        assert_eq!(Tier::from_score(0), Tier::NotYet);
    }
}
