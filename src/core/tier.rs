//! Tiers come only from the final score (SPEC §5).

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Tier {
    WhoNeedsTests,
    ReviewMeMore,
    LifesAShip,
}

impl Tier {
    pub const ALL: [Tier; 3] = [Tier::LifesAShip, Tier::ReviewMeMore, Tier::WhoNeedsTests];

    pub fn from_score(score: u32) -> Tier {
        match score {
            85.. => Tier::LifesAShip,
            60..=84 => Tier::ReviewMeMore,
            _ => Tier::WhoNeedsTests,
        }
    }

    /// Lowest score in this tier.
    pub fn floor(self) -> u32 {
        match self {
            Tier::LifesAShip => 85,
            Tier::ReviewMeMore => 60,
            Tier::WhoNeedsTests => 0,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Tier::LifesAShip => "Life's a Ship",
            Tier::ReviewMeMore => "Review Me More",
            Tier::WhoNeedsTests => "Who Needs Tests",
        }
    }

    pub fn slug(self) -> &'static str {
        match self {
            Tier::LifesAShip => "lifes-a-ship",
            Tier::ReviewMeMore => "review-me-more",
            Tier::WhoNeedsTests => "who-needs-tests",
        }
    }

    /// Accepts the slug or the display name, case-insensitively.
    pub fn parse(s: &str) -> Option<Tier> {
        let norm = |x: &str| {
            x.to_ascii_lowercase()
                .replace(['\'', '’'], "")
                .replace([' ', '_'], "-")
        };
        let want = norm(s.trim());
        Tier::ALL
            .into_iter()
            .find(|t| norm(t.slug()) == want || norm(t.name()) == want)
    }
}

/// Parses a `--min` value: a percentage (`70`, `70%`) or a tier name.
/// Returns the minimum passing score.
pub fn parse_min(s: &str) -> Result<u32, String> {
    let t = s.trim();
    let num = t.strip_suffix('%').unwrap_or(t);
    if let Ok(n) = num.parse::<u32>() {
        return if n <= 100 {
            Ok(n)
        } else {
            Err(format!("--min {s}: percentage must be 0-100"))
        };
    }
    Tier::parse(t).map(Tier::floor).ok_or_else(|| {
        let tiers: Vec<&str> = Tier::ALL.iter().map(|t| t.slug()).collect();
        format!(
            "--min {s}: expected a percentage (0-100) or a tier ({})",
            tiers.join(", ")
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn boundaries() {
        assert_eq!(Tier::from_score(100), Tier::LifesAShip);
        assert_eq!(Tier::from_score(85), Tier::LifesAShip);
        assert_eq!(Tier::from_score(84), Tier::ReviewMeMore);
        assert_eq!(Tier::from_score(60), Tier::ReviewMeMore);
        assert_eq!(Tier::from_score(59), Tier::WhoNeedsTests);
        assert_eq!(Tier::from_score(0), Tier::WhoNeedsTests);
    }

    #[test]
    fn parse_tiers() {
        assert_eq!(Tier::parse("lifes-a-ship"), Some(Tier::LifesAShip));
        assert_eq!(Tier::parse("Life's a Ship"), Some(Tier::LifesAShip));
        assert_eq!(Tier::parse("REVIEW_ME_MORE"), Some(Tier::ReviewMeMore));
        assert_eq!(Tier::parse("nope"), None);
    }

    #[test]
    fn parse_min_values() {
        assert_eq!(parse_min("70"), Ok(70));
        assert_eq!(parse_min("70%"), Ok(70));
        assert_eq!(parse_min("review-me-more"), Ok(60));
        assert_eq!(parse_min("lifes-a-ship"), Ok(85));
        assert!(parse_min("101").is_err());
        assert!(parse_min("great").is_err());
    }
}
