//! `lint.suppressions`: the share of source files that switch off the linter
//! or type checker inline (use with `MUST NOT`).
//!
//! Markers are matched in comments only, so a string that mentions one does
//! not count. Rust's `#[allow(...)]` and `#[expect(...)]` are attributes, so
//! they are matched in code instead.

use std::sync::LazyLock;

use regex::Regex;

use super::lexer::{Lang, comments, strip};
use super::{Evidence, Outcome};
use crate::core::criteria::Criterion;
use crate::core::snapshot::Snapshot;

static COMMENT_MARKERS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r"@ts-(?:ignore|nocheck|expect-error)\b",
        r"|\b(?:eslint|oxlint)-disable\b|\bbiome-ignore\b|\bdeno-lint-ignore\b|\bjscs:disable\b",
        r"|\btype:\s*ignore\b|\bpyright:\s*ignore\b|\bmypy:\s*ignore-errors\b",
        r"|\bnoqa\b|\bpylint:\s*disable\b|\bruff:\s*noqa\b",
        r"|\bnolint\b|\bnosec\b|\blint:ignore\b",
    ))
    .unwrap()
});

static RUST_ATTRS: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"#!?\[\s*(?:allow|expect)\s*\(").unwrap());

pub fn suppressions(s: &Snapshot, c: &Criterion) -> Outcome {
    let sources: Vec<_> = s
        .scoped(c)
        .filter(|f| f.text.is_some())
        .filter_map(|f| Lang::of(&f.path).map(|l| (f, l)))
        .collect();
    let found: Vec<Evidence> = sources
        .iter()
        .filter_map(|(f, lang)| {
            first_suppression(f.text(), *lang).map(|l| Evidence::at(&f.path, l))
        })
        .collect();
    let out = Outcome::ratio(found.len(), sources.len());
    if found.is_empty() {
        out
    } else {
        out.with_evidence(found)
            .with_note("lint or type check suppressed inline")
    }
}

/// 1-based line of the first suppression.
pub fn first_suppression(text: &str, lang: Lang) -> Option<usize> {
    let in_comments = comments(text, lang)
        .lines()
        .position(|l| COMMENT_MARKERS.is_match(l));
    let in_attrs = if lang == Lang::Rust {
        strip(text, lang)
            .lines()
            .position(|l| RUST_ATTRS.is_match(l))
    } else {
        None
    };
    [in_comments, in_attrs]
        .into_iter()
        .flatten()
        .min()
        .map(|i| i + 1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::checks::testing::run;

    #[test]
    fn markers_per_language() {
        let f = first_suppression;
        assert_eq!(f("// @ts-ignore\nconst a = 1;\n", Lang::Js), Some(1));
        assert_eq!(
            f("const a = 1; // eslint-disable-line\n", Lang::Js),
            Some(1)
        );
        assert_eq!(f("/* biome-ignore lint: x */\n", Lang::Js), Some(1));
        assert_eq!(f("const s = '@ts-ignore';\n", Lang::Js), None);
        assert_eq!(f("x = f()  # type: ignore[attr]\n", Lang::Python), Some(1));
        assert_eq!(f("import os  # noqa: F401\n", Lang::Python), Some(1));
        assert_eq!(f("s = '# noqa'\n", Lang::Python), None);
        assert_eq!(f("x := 1 //nolint:errcheck\n", Lang::Go), Some(1));
        assert_eq!(
            f("fn a() {}\n#[allow(dead_code)]\nfn b() {}\n", Lang::Rust),
            Some(2)
        );
        assert_eq!(f("#![allow(clippy::all)]\n", Lang::Rust), Some(1));
        assert_eq!(f("let s = \"#[allow(x)]\"; // fine\n", Lang::Rust), None);
    }

    #[test]
    fn share_of_files() {
        let o = run(
            "lint.suppressions",
            &[],
            &[
                ("a.ts", "export const a = 1;\n"),
                (
                    "b.ts",
                    "\n// @ts-expect-error\nexport const b: number = 'x';\n",
                ),
                ("README.md", "Never use // @ts-ignore\n"),
            ],
        );
        assert_eq!(o.result, Some(0.5));
        assert_eq!(o.evidence, vec![Evidence::at("b.ts", 2)]);
        assert_eq!(
            run("lint.suppressions", &[], &[("README.md", "")]).result,
            None
        );
    }
}
