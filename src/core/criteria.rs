//! Criteria are data (SPEC §3). This module parses and validates a TOML
//! criteria set.

use std::collections::BTreeSet;
use std::fmt;

use globset::{GlobBuilder, GlobSet, GlobSetBuilder};
use serde::Deserialize;

use super::checks;
use super::level::Level;

/// The built-in criteria set, compiled into the binary.
pub const BUILTIN: &str = include_str!("../../criteria/default.toml");

#[derive(Debug, Clone)]
pub struct Criterion {
    pub id: String,
    pub level: Level,
    pub title: String,
    pub statement: String,
    pub rationale: String,
    pub check: String,
    pub applies: Vec<String>,
    pub fix: String,
    matcher: Option<GlobSet>,
}

/// The matcher is derived from `applies`, so it is left out of equality.
impl PartialEq for Criterion {
    fn eq(&self, o: &Self) -> bool {
        (
            &self.id,
            self.level,
            &self.title,
            &self.statement,
            &self.rationale,
            &self.check,
            &self.applies,
            &self.fix,
        ) == (
            &o.id,
            o.level,
            &o.title,
            &o.statement,
            &o.rationale,
            &o.check,
            &o.applies,
            &o.fix,
        )
    }
}

impl Criterion {
    /// Whether `path` is in this criterion's scope. Criteria without `applies`
    /// cover every file.
    pub fn applies_to(&self, path: &str) -> bool {
        self.matcher.as_ref().is_none_or(|m| m.is_match(path))
    }

    pub fn has_applies(&self) -> bool {
        self.matcher.is_some()
    }

    /// Builds a criterion directly; for tests and embedders.
    pub fn new(
        id: &str,
        level: Level,
        check: &str,
        applies: &[&str],
    ) -> Result<Self, CriteriaError> {
        let raw = RawCriterion {
            id: id.into(),
            level,
            title: id.into(),
            statement: String::new(),
            rationale: String::new(),
            check: check.into(),
            applies: if applies.is_empty() {
                None
            } else {
                Some(applies.iter().map(|s| s.to_string()).collect())
            },
            fix: String::new(),
        };
        build(raw)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CriteriaError(pub String);

impl fmt::Display for CriteriaError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for CriteriaError {}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawSet {
    #[serde(default)]
    criterion: Vec<RawCriterion>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawCriterion {
    id: String,
    level: Level,
    title: String,
    #[serde(default)]
    statement: String,
    #[serde(default)]
    rationale: String,
    check: String,
    #[serde(default)]
    applies: Option<Vec<String>>,
    #[serde(default)]
    fix: String,
}

/// Parses and validates a criteria set.
pub fn parse(src: &str) -> Result<Vec<Criterion>, CriteriaError> {
    let set: RawSet = toml::from_str(src)
        .map_err(|e| CriteriaError(format!("invalid criteria file: {}", e.message())))?;
    if set.criterion.is_empty() {
        return Err(CriteriaError(
            "criteria set has no [[criterion]] entries".into(),
        ));
    }
    let mut seen = BTreeSet::new();
    let mut out = Vec::with_capacity(set.criterion.len());
    for raw in set.criterion {
        if !seen.insert(raw.id.clone()) {
            return Err(CriteriaError(format!(
                "duplicate criterion id '{}'",
                raw.id
            )));
        }
        out.push(build(raw)?);
    }
    Ok(out)
}

fn build(raw: RawCriterion) -> Result<Criterion, CriteriaError> {
    let id = raw.id;
    let valid_id = !id.is_empty()
        && id
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '.' | '-' | '_'));
    if !valid_id {
        return Err(CriteriaError(format!(
            "criterion id '{id}' must be non-empty and use only a-z, 0-9, '.', '-', '_'"
        )));
    }
    if raw.title.trim().is_empty() {
        return Err(CriteriaError(format!(
            "criterion '{id}': title must not be empty"
        )));
    }
    if checks::lookup(&raw.check).is_none() {
        let known: Vec<&str> = checks::names().collect();
        return Err(CriteriaError(format!(
            "criterion '{id}': unknown check '{}' (known checks: {})",
            raw.check,
            known.join(", ")
        )));
    }
    if raw.applies.as_ref().is_some_and(|a| a.is_empty()) {
        return Err(CriteriaError(format!(
            "criterion '{id}': applies must not be empty (omit it to cover all files)"
        )));
    }
    let applies = raw.applies.unwrap_or_default();
    let matcher = if applies.is_empty() {
        None
    } else {
        Some(compile(&id, &applies)?)
    };
    Ok(Criterion {
        id,
        level: raw.level,
        title: raw.title,
        statement: raw.statement,
        rationale: raw.rationale,
        check: raw.check,
        applies,
        fix: raw.fix,
        matcher,
    })
}

fn compile(id: &str, patterns: &[String]) -> Result<GlobSet, CriteriaError> {
    let mut set = GlobSetBuilder::new();
    for p in patterns {
        let glob = GlobBuilder::new(p)
            .literal_separator(true)
            .build()
            .map_err(|e| {
                CriteriaError(format!("criterion '{id}': invalid applies glob '{p}': {e}"))
            })?;
        set.add(glob);
    }
    set.build()
        .map_err(|e| CriteriaError(format!("criterion '{id}': {e}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    const ONE: &str = r#"
[[criterion]]
id        = "arch.functional-core"
level     = "MUST"
title     = "Imperative shell / functional core"
statement = "Application MUST use the imperative shell/functional core pattern."
rationale = "Agents can change pure code and test it without side effects."
check     = "arch.functional_core"
applies   = ["**/*.{ts,py,go,rs}"]
fix       = "Move I/O out of the core modules into shell adapters."
"#;

    #[test]
    fn parses_spec_example() {
        let c = parse(ONE).unwrap();
        assert_eq!(c.len(), 1);
        assert_eq!(c[0].level, Level::Must);
        assert!(c[0].applies_to("src/core/billing.ts"));
        assert!(c[0].applies_to("main.go"));
        assert!(!c[0].applies_to("README.md"));
    }

    #[test]
    fn star_does_not_cross_directories() {
        let c = Criterion::new("x", Level::May, "docs.architecture", &["*.md"]).unwrap();
        assert!(c.applies_to("README.md"));
        assert!(!c.applies_to("docs/a.md"));
    }

    #[test]
    fn builtin_set_is_valid() {
        let c = parse(BUILTIN).unwrap();
        assert!(c.len() >= 5);
    }

    #[test]
    fn rejects_bad_input() {
        let err = |s: &str| parse(s).unwrap_err().0;
        assert!(err("").contains("no [[criterion]]"));
        assert!(
            err("[[criterion]]\nid='a'\nlevel='MUST'\ntitle='t'\ncheck='nope'")
                .contains("unknown check 'nope'")
        );
        assert!(
            err("[[criterion]]\nid='a'\nlevel='OUGHT'\ntitle='t'\ncheck='docs.architecture'")
                .contains("invalid criteria file")
        );
        assert!(
            err(
                "[[criterion]]\nid='a'\nlevel='MAY'\ntitle='t'\ncheck='docs.architecture'\nextra=1"
            )
            .contains("invalid criteria file")
        );
        assert!(
            err("[[criterion]]\nid='A B'\nlevel='MAY'\ntitle='t'\ncheck='docs.architecture'")
                .contains("must be non-empty")
        );
        assert!(err("[[criterion]]\nid='a'\nlevel='MAY'\ntitle='t'\ncheck='docs.architecture'\napplies=['a/{b']").contains("invalid applies glob"));
        let dup =
            "[[criterion]]\nid='a'\nlevel='MAY'\ntitle='t'\ncheck='docs.architecture'\n".repeat(2);
        assert!(err(&dup).contains("duplicate criterion id 'a'"));
    }

    #[test]
    fn parses_not_levels() {
        let c =
            parse("[[criterion]]\nid='a'\nlevel='MUST NOT'\ntitle='t'\ncheck='secrets.committed'")
                .unwrap();
        assert_eq!(c[0].level, Level::MustNot);
        assert!(!c[0].has_applies());
    }

    #[test]
    fn equality_compares_fields() {
        let a = Criterion::new("a", Level::May, "test.present", &[]).unwrap();
        let b = Criterion::new("b", Level::May, "test.present", &[]).unwrap();
        assert_eq!(a, a.clone());
        assert_ne!(a, b);
    }
}
