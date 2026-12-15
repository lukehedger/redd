//! Checks are pure functions `(snapshot, criterion) → Outcome`.
//!
//! A check measures how far the thing a criterion describes is *present* in the
//! repo (`1.0` = fully present). For `NOT` levels the evaluator inverts it, so
//! the same check can back a positive or a negative criterion.
//!
//! `applies` gates a criterion (no matching files → n/a) and narrows the files
//! a check treats as its subject. Checks may still read any file in the
//! snapshot, e.g. config files.

use std::fmt;

use super::criteria::Criterion;
use super::snapshot::Snapshot;

mod agents;
mod arch;
mod boundaries;
mod ci;
mod core_imports;
mod deps;
mod docs;
pub mod lexer;
mod lint;
mod review;
mod secrets;
mod tasks;
mod test_files;
mod test_quality;
mod types;

/// Limit on evidence entries per criterion, to keep output readable.
pub const MAX_EVIDENCE: usize = 50;

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Evidence {
    pub path: String,
    pub line: Option<usize>,
}

impl Evidence {
    pub fn file(path: &str) -> Self {
        Evidence {
            path: path.to_string(),
            line: None,
        }
    }

    pub fn at(path: &str, line: usize) -> Self {
        Evidence {
            path: path.to_string(),
            line: Some(line),
        }
    }
}

impl fmt::Display for Evidence {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.line {
            Some(l) => write!(f, "{}:{l}", self.path),
            None => f.write_str(&self.path),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Outcome {
    /// `0.0..=1.0`, or `None` for n/a.
    pub result: Option<f64>,
    pub evidence: Vec<Evidence>,
    /// Short human summary, e.g. "I/O in core".
    pub note: Option<String>,
}

impl Outcome {
    pub fn na() -> Self {
        Outcome {
            result: None,
            evidence: vec![],
            note: None,
        }
    }

    pub fn present() -> Self {
        Outcome {
            result: Some(1.0),
            evidence: vec![],
            note: None,
        }
    }

    pub fn absent(note: &str) -> Self {
        Outcome {
            result: Some(0.0),
            evidence: vec![],
            note: Some(note.to_string()),
        }
    }

    pub fn value(v: f64) -> Self {
        Outcome {
            result: Some(v.clamp(0.0, 1.0)),
            evidence: vec![],
            note: None,
        }
    }

    /// `num / den`, or n/a when `den == 0`.
    pub fn ratio(num: usize, den: usize) -> Self {
        if den == 0 {
            Outcome::na()
        } else {
            Outcome::value(num as f64 / den as f64)
        }
    }

    pub fn with_evidence(mut self, mut evidence: Vec<Evidence>) -> Self {
        evidence.sort();
        evidence.dedup();
        evidence.truncate(MAX_EVIDENCE);
        self.evidence = evidence;
        self
    }

    pub fn with_note(mut self, note: impl Into<String>) -> Self {
        self.note = Some(note.into());
        self
    }
}

pub type Check = fn(&Snapshot, &Criterion) -> Outcome;

/// Every check, by the name criteria refer to in `check = "..."`.
const REGISTRY: &[(&str, Check)] = &[
    ("agents.duplication", agents::duplication),
    ("agents.guardrails", agents::guardrails),
    ("agents.instructions", agents::instructions),
    ("agents.review_instructions", review::instructions),
    ("agents.rules_owned", agents::rules_owned),
    ("agents.worktree", agents::worktree),
    ("arch.boundaries_enforced", boundaries::enforced),
    ("arch.functional_core", arch::functional_core),
    ("arch.nondeterminism", arch::nondeterminism),
    ("arch.outward_imports", core_imports::outward_imports),
    ("ci.pinned_actions", ci::pinned_actions),
    ("ci.verify", ci::verify),
    ("deps.lockfile", deps::lockfile),
    ("docs.anti_patterns_checked", review::anti_patterns),
    ("docs.architecture", docs::architecture),
    ("docs.domain", docs::domain),
    ("docs.drift", docs::drift),
    ("lint.suppressions", lint::suppressions),
    ("secrets.committed", secrets::committed),
    ("tasks.verify", tasks::verify),
    ("test.mutation", test_quality::mutation),
    ("test.present", test_files::present),
    ("test.property", test_quality::property),
    ("test.retries", test_quality::retries),
    ("types.strict", types::strict),
];

pub fn lookup(name: &str) -> Option<Check> {
    REGISTRY.iter().find(|(n, _)| *n == name).map(|(_, c)| *c)
}

pub fn names() -> impl Iterator<Item = &'static str> {
    REGISTRY.iter().map(|(n, _)| *n)
}

#[cfg(test)]
pub(crate) mod testing {
    use super::*;
    use crate::core::level::Level;

    /// Runs a registered check against an in-memory fixture repo.
    pub fn run(check: &str, applies: &[&str], files: &[(&str, &str)]) -> Outcome {
        let c = Criterion::new("t", Level::Should, check, applies).unwrap();
        let s = Snapshot::from_texts(files.iter().copied());
        lookup(check).unwrap()(&s, &c)
    }
}

#[cfg(test)]
mod registry_tests {
    use super::*;

    #[test]
    fn registry_is_sorted_and_unique() {
        let n: Vec<_> = names().collect();
        let mut sorted = n.clone();
        sorted.sort();
        sorted.dedup();
        assert_eq!(n, sorted);
    }

    #[test]
    fn ratio_and_clamp() {
        assert_eq!(Outcome::ratio(1, 4).result, Some(0.25));
        assert_eq!(Outcome::ratio(0, 0).result, None);
        assert_eq!(Outcome::value(2.0).result, Some(1.0));
    }

    #[test]
    fn names_lists_every_check() {
        assert_eq!(names().count(), REGISTRY.len());
        assert!(names().any(|n| n == "test.present"));
    }
}
