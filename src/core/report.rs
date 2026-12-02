//! Evaluates criteria over a snapshot and assembles the report.

use std::cmp::Reverse;

use super::checks::{self, Evidence};
use super::criteria::Criterion;
use super::score::{self, Score};
use super::snapshot::Snapshot;

/// Maximum entries in "Top fixes".
pub const TOP_FIXES: usize = 3;

#[derive(Debug, Clone, PartialEq)]
pub struct Item<'a> {
    pub criterion: &'a Criterion,
    /// Final result after `NOT` inversion; `None` is n/a.
    pub result: Option<f64>,
    pub evidence: Vec<Evidence>,
    pub note: Option<String>,
    /// Score points gained if this criterion passed and nothing else changed.
    pub gain: u32,
}

impl Item<'_> {
    pub fn failed(&self) -> bool {
        self.result.is_some_and(|r| r < 1.0)
    }

    pub fn passed(&self) -> bool {
        self.result.is_some_and(|r| r >= 1.0)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Report<'a> {
    pub score: Score,
    /// In criteria-set order.
    pub items: Vec<Item<'a>>,
}

impl<'a> Report<'a> {
    /// Failures first (by level, then gain), then passes, then n/a.
    pub fn sorted(&self) -> Vec<&Item<'a>> {
        let mut v: Vec<(usize, &Item)> = self.items.iter().enumerate().collect();
        v.sort_by_key(|(i, it)| {
            let group = if it.failed() {
                0
            } else if it.passed() {
                1
            } else {
                2
            };
            (
                group,
                Reverse(it.criterion.level.weight()),
                Reverse(it.gain),
                *i,
            )
        });
        v.into_iter().map(|(_, it)| it).collect()
    }

    /// Up to three failing criteria, ranked by score gain.
    pub fn top_fixes(&self) -> Vec<&Item<'a>> {
        let mut v: Vec<(usize, &Item)> = self
            .items
            .iter()
            .enumerate()
            .filter(|(_, it)| it.gain > 0)
            .collect();
        v.sort_by_key(|(i, it)| (Reverse(it.gain), Reverse(it.criterion.level.weight()), *i));
        v.into_iter().take(TOP_FIXES).map(|(_, it)| it).collect()
    }
}

/// Rounds to 4 decimal places so displayed and scored values agree.
fn round(r: f64) -> f64 {
    (r * 10_000.0).round() / 10_000.0
}

/// Evaluates one criterion. Its `gain` is 0 until [`assemble`] sets it.
pub fn evaluate_one<'a>(snapshot: &Snapshot, c: &'a Criterion) -> Item<'a> {
    let in_scope = !c.has_applies() || snapshot.files().any(|f| c.applies_to(&f.path));
    let outcome = match checks::lookup(&c.check) {
        Some(check) if in_scope => check(snapshot, c),
        _ => checks::Outcome::na(),
    };
    let result = outcome.result.map(|r| {
        let r = if r.is_nan() { 0.0 } else { r.clamp(0.0, 1.0) };
        round(if c.level.is_negated() { 1.0 - r } else { r })
    });
    Item {
        criterion: c,
        result,
        evidence: outcome.evidence,
        note: outcome.note,
        gain: 0,
    }
}

/// Evaluates every criterion and assembles the report.
pub fn evaluate<'a>(snapshot: &Snapshot, criteria: &'a [Criterion]) -> Report<'a> {
    assemble(criteria.iter().map(|c| evaluate_one(snapshot, c)).collect())
}

/// Scores items from [`evaluate_one`], in criteria-set order, and sets each
/// failure's gain.
pub fn assemble(mut items: Vec<Item<'_>>) -> Report<'_> {
    let results: Vec<_> = items
        .iter()
        .map(|it| (it.criterion.level, it.result))
        .collect();
    let base = score::compute(&results);
    for (i, item) in items.iter_mut().enumerate() {
        if item.failed() {
            let mut what_if = results.clone();
            what_if[i].1 = Some(1.0);
            item.gain = score::compute(&what_if).value.saturating_sub(base.value);
        }
    }
    Report { score: base, items }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::criteria::parse;
    use crate::core::tier::Tier;

    const SET: &str = r#"
[[criterion]]
id = "docs.architecture"
level = "SHOULD"
title = "Architecture"
check = "docs.architecture"

[[criterion]]
id = "secrets.none"
level = "MUST NOT"
title = "No committed secrets"
check = "secrets.committed"

[[criterion]]
id = "arch.functional-core"
level = "MUST"
title = "Functional core"
check = "arch.functional_core"
applies = ["**/*.ts"]

[[criterion]]
id = "docs.drift"
level = "MAY"
title = "Drift"
check = "docs.drift"
applies = ["docs/**"]
"#;

    #[test]
    fn end_to_end_over_fixture() {
        let criteria = parse(SET).unwrap();
        let snap = Snapshot::from_texts([
            ("ARCHITECTURE.md", "# demo\n"),
            ("src/core/a.ts", "export const a = 1;\n"),
            ("src/core/billing.ts", "import fs from 'fs';\n"),
        ]);
        let r = evaluate(&snap, &criteria);
        let by_id = |id: &str| r.items.iter().find(|i| i.criterion.id == id).unwrap();
        assert_eq!(by_id("docs.architecture").result, Some(1.0));
        // MUST NOT inverts: no secrets present → passes.
        assert_eq!(by_id("secrets.none").result, Some(1.0));
        assert_eq!(by_id("arch.functional-core").result, Some(0.5));
        // applies matches nothing → n/a.
        assert_eq!(by_id("docs.drift").result, None);
        // (2 + 5 + 2.5) / 12 = 79.17, scaled by the 84 cap = 66.5.
        assert_eq!(r.score.value, 66);
        assert_eq!(r.score.tier, Tier::Steady);
        assert_eq!(r.score.cap.unwrap().at, 84);
        assert_eq!(by_id("arch.functional-core").gain, 100 - 66);

        let order: Vec<&str> = r.sorted().iter().map(|i| i.criterion.id.as_str()).collect();
        assert_eq!(
            order,
            vec![
                "arch.functional-core",
                "secrets.none",
                "docs.architecture",
                "docs.drift"
            ]
        );
        let fixes: Vec<&str> = r
            .top_fixes()
            .iter()
            .map(|i| i.criterion.id.as_str())
            .collect();
        assert_eq!(fixes, vec!["arch.functional-core"]);
    }

    #[test]
    fn evaluate_is_assemble_over_evaluate_one() {
        let criteria = parse(SET).unwrap();
        let snap = Snapshot::from_texts([("src/core/billing.ts", "import fs from 'fs';\n")]);
        let items = criteria.iter().map(|c| evaluate_one(&snap, c)).collect();
        assert_eq!(assemble(items), evaluate(&snap, &criteria));
    }

    #[test]
    fn deterministic() {
        let criteria = parse(crate::core::criteria::BUILTIN).unwrap();
        let snap = Snapshot::from_texts([
            ("README.md", "x"),
            ("src/core/x.rs", "use std::fs;"),
            ("Cargo.toml", ""),
        ]);
        assert_eq!(evaluate(&snap, &criteria), evaluate(&snap, &criteria));
    }

    #[test]
    fn scope_gates_checks() {
        use crate::core::level::Level;
        let unscoped = Criterion::new("t", Level::Must, "test.present", &[]).unwrap();
        let scoped = Criterion::new("t", Level::Must, "test.present", &["**/*.py"]).unwrap();
        let snap = Snapshot::from_texts([("src/a.ts", "export const a = 1;\n")]);
        // No tests, so an in-scope check fails rather than being n/a.
        assert_eq!(evaluate_one(&snap, &unscoped).result, Some(0.0));
        assert_eq!(
            evaluate_one(&Snapshot::default(), &unscoped).result,
            Some(0.0)
        );
        // Nothing matches `applies`, so the check does not run.
        assert_eq!(evaluate_one(&snap, &scoped).result, None);
    }
}
