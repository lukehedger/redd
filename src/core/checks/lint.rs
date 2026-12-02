//! `lint.suppressions`: the share of source files that switch off the linter
//! or type checker inline without a scoped, justified suppression (use with
//! `MUST NOT`).
//!
//! A suppression is justified when it names the rules it switches off, none
//! of them a blanket group, and gives a reason, in the tool's own syntax.
//! Forms with a counterpart that fails once it is no longer needed are never
//! justified: Rust's `allow` (use `expect`) and TypeScript's ignore and
//! nocheck directives (use expect-error). Justified suppressions are listed
//! as evidence but do not count against the score.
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

/// One inline suppression marker and the grammar of its justified form.
struct Marker {
    find: Regex,
    /// Matches from the marker on. A `rules` group, when present, must name
    /// specific rules, and the `reason` group must hold a reason. `None`
    /// means the marker is never justified.
    justified: Option<Regex>,
}

fn marker(find: &str, justified: Option<&str>) -> Marker {
    Marker {
        find: Regex::new(find).unwrap(),
        justified: justified.map(|j| Regex::new(j).unwrap()),
    }
}

/// A rule list: names separated by commas or spaces.
const RULES: &str = r"[\w@/-]+(?:[\s,]+[\w@/-]+)*?";
/// Error codes such as `F401` or `G101`.
const CODES: &str = r"[A-Z]+[0-9]+(?:[\s,]+[A-Z]+[0-9]+)*";

static MARKERS: LazyLock<Vec<Marker>> = LazyLock::new(|| {
    let rules = |head: &str, sep: &str| format!(r"\A{head}(?P<rules>{RULES}){sep}(?P<reason>.*)");
    let codes = |head: &str| format!(r"\A{head}(?P<rules>{CODES})(?P<reason>.*)");
    vec![
        // TypeScript.
        marker(r"@ts-(?:ignore|nocheck)\b", None),
        marker(
            r"@ts-expect-error\b",
            Some(r"\A@ts-expect-error(?P<reason>.*)"),
        ),
        // ESLint, oxlint and Deno: `<rules> -- <reason>`.
        marker(
            r"\b(?:eslint|oxlint)-disable\b",
            Some(&rules(
                r"(?:eslint|oxlint)-disable(?:-next-line|-line)?\s+",
                r"\s+-{2,}",
            )),
        ),
        marker(
            r"\bdeno-lint-ignore\b",
            Some(&rules(r"deno-lint-ignore(?:-file)?\s+", r"\s+-{2,}")),
        ),
        // Biome: `<category>: <reason>`. Its end marker suppresses nothing.
        marker(
            r"\bbiome-ignore(?:-all|-start)?(?:[\s:]|$)",
            Some(
                r"\Abiome-ignore(?:-all|-start)?\s+(?P<rules>[\w/-]+(?:\([^)]*\))?)\s*:(?P<reason>.*)",
            ),
        ),
        marker(r"\bjscs:disable\b", None),
        // Python.
        marker(
            r"\btype:\s*ignore\b",
            Some(r"\Atype:\s*ignore\[\s*(?P<rules>[^\]\s][^\]]*)\](?P<reason>.*)"),
        ),
        marker(
            r"\bpyright:\s*ignore\b",
            Some(r"\Apyright:\s*ignore\[\s*(?P<rules>[^\]\s][^\]]*)\](?P<reason>.*)"),
        ),
        marker(r"\bmypy:\s*ignore-errors\b", None),
        marker(r"\bnoqa\b", Some(&codes(r"noqa\s*:\s*"))),
        marker(
            r"\bpylint:\s*disable\b",
            Some(&rules(r"pylint:\s*disable(?:-next)?\s*=\s*", r"(?:\s|$)")),
        ),
        // Go, and Python's bandit for the security marker.
        marker(r"\bnolint\b", Some(&rules(r"nolint:", r"(?:\s|$)"))),
        marker(r"\bnosec\b", Some(&codes(r"nosec\s*:?\s*"))),
        marker(
            r"\blint:(?:file-)?ignore\b",
            Some(&rules(r"lint:(?:file-)?ignore\s+", r"(?:\s|$)")),
        ),
    ]
});

static RUST_ATTRS: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"#!?\[\s*(?:allow|expect)\s*\(").unwrap());

static RUST_EXPECT: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?s)\A#!?\[\s*expect\s*\((?P<args>.*)\)\s*\]\z").unwrap());

static RUST_REASON: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"\breason\s*=\s*"(?P<reason>(?:[^"\\]|\\.)*)""#).unwrap());

/// Lint groups that switch off whole families of rules.
const BLANKET: &[&str] = &[
    // Several tools.
    "all",
    // Biome, where a group is `lint/<group>`.
    "lint",
    // rustc.
    "warnings",
    "unused",
    "nonstandard_style",
    "future_incompatible",
    "let_underscore",
    "keyword_idents",
    "rust_2018_idioms",
    "rust_2018_compatibility",
    "rust_2021_compatibility",
    "rust_2024_compatibility",
    // Clippy and rustdoc.
    "clippy::all",
    "clippy::cargo",
    "clippy::complexity",
    "clippy::correctness",
    "clippy::nursery",
    "clippy::pedantic",
    "clippy::perf",
    "clippy::restriction",
    "clippy::style",
    "clippy::suspicious",
    "rustdoc::all",
];

fn is_blanket(rule: &str) -> bool {
    let rule: String = rule.chars().filter(|c| !c.is_whitespace()).collect();
    let biome_group = rule.starts_with("lint/") && rule.matches('/').count() == 1;
    biome_group || BLANKET.contains(&rule.as_str())
}

/// Names only specific rules.
fn specific(rules: &str) -> bool {
    let mut names = rules
        .split([',', ' ', '\t'])
        .map(str::trim)
        .filter(|r| !r.is_empty())
        .peekable();
    names.peek().is_some() && names.all(|r| !is_blanket(r))
}

/// A reason is any text with a letter in it, beyond a comment's closer.
fn has_reason(text: &str) -> bool {
    text.trim_end()
        .trim_end_matches("*/")
        .chars()
        .any(char::is_alphabetic)
}

impl Marker {
    fn justifies(&self, from_marker: &str) -> bool {
        let Some(c) = self
            .justified
            .as_ref()
            .and_then(|j| j.captures(from_marker))
        else {
            return false;
        };
        c.name("rules").is_none_or(|r| specific(r.as_str())) && has_reason(&c["reason"])
    }
}

/// Whether a Rust `allow` or `expect` attribute is scoped and justified.
fn rust_attr_justified(attr: &str) -> bool {
    let Some(c) = RUST_EXPECT.captures(attr) else {
        return false;
    };
    let args = &c["args"];
    let reason = RUST_REASON
        .captures(args)
        .is_some_and(|r| has_reason(&r["reason"]));
    let lints = RUST_REASON.replace(args, "");
    reason && specific(&lints)
}

/// One suppression: its 1-based line and whether it is justified.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Found {
    line: usize,
    justified: bool,
}

/// The `[` that opens the attribute at `start` and its matching `]`, over
/// code whose strings and comments are blanked.
fn attr_end(code: &[char], start: usize) -> usize {
    let mut depth = 0;
    for (i, ch) in code.iter().enumerate().skip(start) {
        match ch {
            '[' => depth += 1,
            ']' => {
                depth -= 1;
                if depth == 0 {
                    return i + 1;
                }
            }
            _ => {}
        }
    }
    code.len()
}

fn rust_attrs(text: &str) -> Vec<Found> {
    // Blanking keeps one char per char, so indices line up with the source.
    let code = strip(text, Lang::Rust);
    let chars: Vec<char> = code.chars().collect();
    let src: Vec<char> = text.chars().collect();
    RUST_ATTRS
        .find_iter(&code)
        .map(|m| {
            let before = &code[..m.start()];
            let start = before.chars().count();
            let attr: String = src[start..attr_end(&chars, start)].iter().collect();
            Found {
                line: before.matches('\n').count() + 1,
                justified: rust_attr_justified(&attr),
            }
        })
        .collect()
}

/// Every suppression in a source file, in line order.
fn suppressions_in(text: &str, lang: Lang) -> Vec<Found> {
    let mut found: Vec<Found> = comments(text, lang)
        .lines()
        .enumerate()
        .flat_map(|(i, line)| {
            MARKERS.iter().flat_map(move |m| {
                m.find.find_iter(line).map(move |hit| Found {
                    line: i + 1,
                    justified: m.justifies(&line[hit.start()..]),
                })
            })
        })
        .collect();
    if lang == Lang::Rust {
        found.extend(rust_attrs(text));
    }
    found.sort_by_key(|f| (f.line, f.justified));
    found
}

pub fn suppressions(s: &Snapshot, c: &Criterion) -> Outcome {
    let sources: Vec<_> = s
        .scoped(c)
        .filter(|f| f.text.is_some())
        .filter_map(|f| Lang::of(&f.path).map(|l| (f, l)))
        .collect();
    let (mut unjustified, mut justified) = (vec![], vec![]);
    for (f, lang) in &sources {
        let found = suppressions_in(f.text(), *lang);
        if let Some(bad) = found.iter().find(|s| !s.justified) {
            unjustified.push(Evidence::at(&f.path, bad.line));
        } else if let Some(ok) = found.first() {
            justified.push(Evidence::at(&f.path, ok.line));
        }
    }
    let out = Outcome::ratio(unjustified.len(), sources.len());
    if !unjustified.is_empty() {
        out.with_evidence(unjustified)
            .with_note("lint or type check suppressed inline without a named rule and a reason")
    } else if !justified.is_empty() {
        let s = if justified.len() == 1 { "" } else { "s" };
        let note = format!(
            "justified suppressions only, in {} file{s}",
            justified.len()
        );
        out.with_evidence(justified).with_note(note)
    } else {
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::checks::testing::run;

    /// `Some(justified)` for the first suppression in a one-line source.
    fn first(text: &str, lang: Lang) -> Option<bool> {
        suppressions_in(text, lang).first().map(|f| f.justified)
    }

    #[test]
    fn markers_per_language() {
        let f = |t| first(t, Lang::Js);
        assert_eq!(f("// @ts-ignore\nconst a = 1;\n"), Some(false));
        assert_eq!(f("const a = 1; // eslint-disable-line\n"), Some(false));
        assert_eq!(f("/* biome-ignore lint: x */\n"), Some(false));
        assert_eq!(f("const s = '@ts-ignore';\n"), None);
        let py = |t| first(t, Lang::Python);
        assert_eq!(py("x = f()  # type: ignore[attr]\n"), Some(false));
        assert_eq!(py("import os  # noqa: F401\n"), Some(false));
        assert_eq!(py("# ruff: noqa\n"), Some(false));
        assert_eq!(py("s = '# noqa'\n"), None);
        assert_eq!(first("x := 1 //nolint:errcheck\n", Lang::Go), Some(false));
        let rs = |t| first(t, Lang::Rust);
        assert_eq!(
            rs("fn a() {}\n#[allow(dead_code)]\nfn b() {}\n"),
            Some(false)
        );
        assert_eq!(rs("#![allow(clippy::all)]\n"), Some(false));
        assert_eq!(rs("let s = \"#[allow(x)]\"; // fine\n"), None);
    }

    #[test]
    fn justified_js_and_ts() {
        let f = |t| first(t, Lang::Js);
        assert_eq!(
            f("// @ts-expect-error: the types lag the API\n"),
            Some(true)
        );
        assert_eq!(f("// @ts-expect-error\n"), Some(false));
        assert_eq!(f("/* @ts-expect-error */\n"), Some(false));
        assert_eq!(f("// @ts-ignore: the types lag the API\n"), Some(false));
        assert_eq!(f("// @ts-nocheck generated\n"), Some(false));
        assert_eq!(
            f("// eslint-disable-next-line no-console -- CLI output\n"),
            Some(true)
        );
        assert_eq!(
            f("/* eslint-disable @typescript-eslint/no-explicit-any, no-var -- legacy shim */\n"),
            Some(true)
        );
        assert_eq!(f("// eslint-disable-next-line no-console\n"), Some(false));
        assert_eq!(f("/* eslint-disable -- whole file */\n"), Some(false));
        assert_eq!(
            f("// oxlint-disable-line no-debugger -- demo\n"),
            Some(true)
        );
        assert_eq!(f("// eslint-disable-line no-console -- */\n"), Some(false));
        assert_eq!(
            f("// deno-lint-ignore no-explicit-any -- untyped input\n"),
            Some(true)
        );
        assert_eq!(f("// deno-lint-ignore no-explicit-any\n"), Some(false));
        assert_eq!(
            f("// biome-ignore lint/suspicious/noExplicitAny: untyped input\n"),
            Some(true)
        );
        assert_eq!(
            f("// biome-ignore lint/style/useNamingConvention(foo): wire format\n"),
            Some(true)
        );
        assert_eq!(f("// biome-ignore lint/suspicious: untyped\n"), Some(false));
        assert_eq!(
            f("// biome-ignore lint/suspicious/noExplicitAny:\n"),
            Some(false)
        );
        assert_eq!(
            f("// biome-ignore-end lint/suspicious/noExplicitAny\n"),
            None
        );
        assert_eq!(
            f("// jscs:disable requireCurlyBraces because\n"),
            Some(false)
        );
    }

    #[test]
    fn justified_python() {
        let f = |t| first(t, Lang::Python);
        assert_eq!(f("import os  # noqa: F401 re-exported\n"), Some(true));
        assert_eq!(
            f("import os  # noqa: F401, E402  # re-exported\n"),
            Some(true)
        );
        assert_eq!(f("import os  # noqa re-exported\n"), Some(false));
        assert_eq!(
            f("x = f()  # type: ignore[attr-defined]  # stub lags\n"),
            Some(true)
        );
        assert_eq!(f("x = f()  # type: ignore  # stub lags\n"), Some(false));
        assert_eq!(f("x = f()  # type: ignore[]  # stub lags\n"), Some(false));
        assert_eq!(
            f("x = f()  # pyright: ignore[reportAttributeAccessIssue] stub\n"),
            Some(true)
        );
        assert_eq!(
            f("x = f()  # pyright: ignore[reportAttributeAccessIssue]\n"),
            Some(false)
        );
        assert_eq!(f("# mypy: ignore-errors because generated\n"), Some(false));
        assert_eq!(
            f("x.y  # pylint: disable=no-member  # dynamic attr\n"),
            Some(true)
        );
        assert_eq!(
            f("x.y  # pylint: disable-next=no-member dynamic attr\n"),
            Some(true)
        );
        assert_eq!(f("x.y  # pylint: disable=no-member\n"), Some(false));
        assert_eq!(f("# pylint: disable=all  # legacy\n"), Some(false));
        assert_eq!(f("p = 'x'  # nosec B105 test fixture\n"), Some(true));
        assert_eq!(f("p = 'x'  # nosec\n"), Some(false));
    }

    #[test]
    fn rust_attrs_report_their_line() {
        let found = suppressions_in(
            "fn a() {}\n\n#[expect(dead_code, reason = \"x\")]\nfn b() {}\n",
            Lang::Rust,
        );
        assert_eq!(
            found,
            vec![Found {
                line: 3,
                justified: true
            }]
        );
    }

    #[test]
    fn justified_go() {
        let f = |t| first(t, Lang::Go);
        assert_eq!(
            f("x := 1 //nolint:errcheck // best effort close\n"),
            Some(true)
        );
        assert_eq!(
            f("x := 1 //nolint:errcheck,gosec // best effort\n"),
            Some(true)
        );
        assert_eq!(f("x := 1 //nolint // best effort\n"), Some(false));
        assert_eq!(f("x := 1 //nolint:all // best effort\n"), Some(false));
        assert_eq!(f("k := \"x\" // #nosec G101 -- test fixture\n"), Some(true));
        assert_eq!(
            f("//lint:ignore SA1019 still needed for v1 clients\n"),
            Some(true)
        );
        assert_eq!(f("//lint:file-ignore U1000 generated\n"), Some(true));
        assert_eq!(f("//lint:ignore SA1019\n"), Some(false));
    }

    #[test]
    fn justified_rust() {
        let f = |t| first(t, Lang::Rust);
        assert_eq!(
            f("#[expect(clippy::too_many_arguments, reason = \"mirrors the C API\")]\n"),
            Some(true)
        );
        assert_eq!(
            f("#![expect(dead_code, unused_imports, reason = \"stubs for #12\")]\n"),
            Some(true)
        );
        assert_eq!(
            f(
                "#[expect(\n    dead_code,\n    reason = \"used by the [macro] below, \\\"later\\\"\",\n)]\n"
            ),
            Some(true)
        );
        assert_eq!(
            f("#[allow(dead_code, reason = \"kept for the next release\")]\n"),
            Some(false)
        );
        assert_eq!(f("#[expect(dead_code)]\n"), Some(false));
        assert_eq!(f("#[expect(dead_code, reason = \"\")]\n"), Some(false));
        assert_eq!(f("#[expect(reason = \"no lint named\")]\n"), Some(false));
        assert_eq!(
            f("#![expect(clippy::pedantic, reason = \"too noisy\")]\n"),
            Some(false)
        );
        assert_eq!(
            f("#[expect(warnings, reason = \"generated\")]\n"),
            Some(false)
        );
        // An unclosed attribute runs to the end of the file.
        assert_eq!(f("#[expect(dead_code, reason = \"x\")\n"), Some(false));
    }

    #[test]
    fn one_unjustified_marker_on_a_line_counts() {
        let found = suppressions_in(
            "x = f()  # type: ignore[attr]  # noqa: E501\n",
            Lang::Python,
        );
        // The reason after the first marker is the second marker, whose
        // own reason is missing.
        assert_eq!(
            found,
            vec![
                Found {
                    line: 1,
                    justified: false
                },
                Found {
                    line: 1,
                    justified: true
                },
            ]
        );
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
            o.note.as_deref(),
            Some("lint or type check suppressed inline without a named rule and a reason")
        );
        assert_eq!(
            run("lint.suppressions", &[], &[("README.md", "")]).result,
            None
        );
    }

    #[test]
    fn a_file_counts_once_by_its_first_unjustified_suppression() {
        let o = run(
            "lint.suppressions",
            &[],
            &[(
                "a.py",
                "import os  # noqa: F401 re-exported\nimport re  # noqa: F401\nimport io  # noqa\n",
            )],
        );
        assert_eq!(o.result, Some(1.0));
        assert_eq!(o.evidence, vec![Evidence::at("a.py", 2)]);
    }

    #[test]
    fn justified_suppressions_pass_but_are_listed() {
        let o = run(
            "lint.suppressions",
            &[],
            &[
                ("a.ts", "// @ts-expect-error: the types lag the API\nf();\n"),
                (
                    "b.ts",
                    "\n\n// eslint-disable-next-line no-console -- CLI\n",
                ),
                ("c.ts", "export const c = 1;\n"),
            ],
        );
        assert_eq!(o.result, Some(0.0));
        assert_eq!(
            o.evidence,
            vec![Evidence::at("a.ts", 1), Evidence::at("b.ts", 3)]
        );
        assert_eq!(
            o.note.as_deref(),
            Some("justified suppressions only, in 2 files")
        );
        let one = run(
            "lint.suppressions",
            &[],
            &[("a.ts", "// @ts-expect-error: lag\n")],
        );
        assert_eq!(
            one.note.as_deref(),
            Some("justified suppressions only, in 1 file")
        );
        let none = run("lint.suppressions", &[], &[("a.ts", "f();\n")]);
        assert_eq!(
            (none.result, none.note, none.evidence),
            (Some(0.0), None, vec![])
        );
    }
}
