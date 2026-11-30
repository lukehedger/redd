//! `docs.architecture`, `docs.domain` and `docs.drift`.
//!
//! `docs.drift` is the share of code references in the architecture and
//! domain documents that still resolve. A reference is an inline code span
//! that names a repo path (`src/core/score.rs`) or a code-shaped identifier
//! (`Tier::from_score`, `open_account`, `AccountState`). Paths must exist, and
//! every segment of an identifier must appear as a word in a non-Markdown file.
//! Placeholders, commands and plain words are not references.

use std::collections::BTreeSet;
use std::sync::LazyLock;

use regex::Regex;

use super::{Evidence, Outcome};
use crate::core::criteria::Criterion;
use crate::core::snapshot::{File, Snapshot};

pub const ARCHITECTURE_DOCS: &[&str] = &[
    "ARCHITECTURE.md",
    "docs/ARCHITECTURE.md",
    "docs/architecture.md",
];

pub const DOMAIN_DOCS: &[&str] = &["DOMAIN.md", "docs/DOMAIN.md", "docs/domain.md"];

/// Extensions that make a span without `/` read as a file name.
const PATH_EXTS: &[&str] = &[
    "rs", "go", "py", "pyi", "ts", "tsx", "mts", "cts", "js", "jsx", "mjs", "cjs", "md", "toml",
    "json", "jsonc", "yml", "yaml", "lock", "sql", "sh", "proto", "graphql", "css", "html",
];

static CODE_SPAN: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"`([^`\n]+)`").unwrap());
static IDENT_PATH: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^[A-Za-z_][A-Za-z0-9_]*(?:(?:::|\.)[A-Za-z_][A-Za-z0-9_]*)*(?:\(\))?$").unwrap()
});
static WORD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[A-Za-z_][A-Za-z0-9_]*").unwrap());
static PATH_CHARS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[A-Za-z0-9_.\-/]+$").unwrap());

fn find<'a>(s: &'a Snapshot, c: &Criterion, names: &[&str]) -> Option<&'a File> {
    names
        .iter()
        .filter_map(|n| s.get(n))
        .find(|f| c.applies_to(&f.path))
}

fn doc(s: &Snapshot, c: &Criterion, names: &[&str], missing: &str) -> Outcome {
    match find(s, c, names) {
        Some(f) if f.text().trim().is_empty() => Outcome::absent(&format!("{} is empty", f.path))
            .with_evidence(vec![Evidence::file(&f.path)]),
        Some(f) => Outcome::present().with_evidence(vec![Evidence::file(&f.path)]),
        None => Outcome::absent(missing),
    }
}

pub fn architecture(s: &Snapshot, c: &Criterion) -> Outcome {
    doc(s, c, ARCHITECTURE_DOCS, "no ARCHITECTURE.md")
}

pub fn domain(s: &Snapshot, c: &Criterion) -> Outcome {
    doc(s, c, DOMAIN_DOCS, "no DOMAIN.md")
}

#[derive(Debug, PartialEq, Eq)]
enum Reference {
    Path(String),
    Ident(Vec<String>),
}

/// Classifies one inline code span, or `None` when it is not a reference.
fn reference(span: &str) -> Option<Reference> {
    let span = span.trim();
    if IDENT_PATH.is_match(span) && !looks_like_file(span) {
        let segs: Vec<String> = span
            .trim_end_matches("()")
            .split([':', '.'])
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .collect();
        return code_shaped(span).then_some(Reference::Ident(segs));
    }
    // Package names (`@scope/pkg`) and URLs fail PATH_CHARS.
    if !PATH_CHARS.is_match(span) {
        return None;
    }
    let path = span.trim_start_matches("./").trim_end_matches('/');
    (span.contains('/') || looks_like_file(span)).then(|| Reference::Path(path.to_string()))
}

fn looks_like_file(span: &str) -> bool {
    span.rsplit_once('.')
        .is_some_and(|(stem, ext)| !stem.is_empty() && PATH_EXTS.contains(&ext))
}

/// Identifiers that can only be code: snake_case, camelCase, PascalCase with an
/// inner capital, paths (`a::b`, `a.b`) and calls (`f()`).
fn code_shaped(span: &str) -> bool {
    let inner_capital = span
        .chars()
        .zip(span.chars().skip(1))
        .any(|(a, b)| a.is_ascii_lowercase() && b.is_ascii_uppercase());
    span.contains('_')
        || span.contains("::")
        || span.contains('.')
        || span.ends_with("()")
        || inner_capital
}

/// Inline code spans per line, outside fenced code blocks.
fn spans(text: &str) -> Vec<(usize, String)> {
    let mut out = Vec::new();
    let mut fenced = false;
    for (i, line) in text.lines().enumerate() {
        let t = line.trim_start();
        if t.starts_with("```") || t.starts_with("~~~") {
            fenced = !fenced;
            continue;
        }
        if fenced {
            continue;
        }
        out.extend(
            CODE_SPAN
                .captures_iter(line)
                .map(|m| (i + 1, m[1].to_string())),
        );
    }
    out
}

pub fn drift(s: &Snapshot, c: &Criterion) -> Outcome {
    let docs: Vec<&File> = [ARCHITECTURE_DOCS, DOMAIN_DOCS]
        .iter()
        .filter_map(|names| find(s, c, names))
        .collect();
    if docs.is_empty() {
        return Outcome::na();
    }
    let words: BTreeSet<&str> = s
        .files()
        .filter(|f| f.ext() != Some("md"))
        .flat_map(|f| WORD.find_iter(f.text()).map(|m| m.as_str()))
        .collect();
    let top_level: BTreeSet<&str> = s.files().filter_map(|f| f.path.split('/').next()).collect();

    let mut checked = 0;
    let mut stale = Vec::new();
    for d in docs {
        for (line, span) in spans(d.text()) {
            let resolved = match reference(&span) {
                None => continue,
                Some(Reference::Ident(segs)) => segs.iter().all(|w| words.contains(w.as_str())),
                Some(Reference::Path(p)) => {
                    // A path outside the repo's layout, such as an example of
                    // an anti-pattern, can't be told apart from drift.
                    let first = p.split('/').next().unwrap_or("");
                    if !top_level.contains(first) {
                        continue;
                    }
                    s.exists(&p) || s.under(&p).next().is_some()
                }
            };
            checked += 1;
            if !resolved {
                stale.push(Evidence::at(&d.path, line));
            }
        }
    }
    let out = Outcome::ratio(checked - stale.len(), checked);
    if stale.is_empty() {
        out
    } else {
        out.with_evidence(stale)
            .with_note("docs name code that does not exist")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::checks::testing::run;

    #[test]
    fn architecture_and_domain_docs() {
        assert_eq!(
            run("docs.architecture", &[], &[("ARCHITECTURE.md", "# A\n")]).result,
            Some(1.0)
        );
        assert_eq!(
            run(
                "docs.architecture",
                &[],
                &[("docs/architecture.md", "# A\n")]
            )
            .result,
            Some(1.0)
        );
        assert_eq!(
            run("docs.architecture", &[], &[("ARCHITECTURE.md", "\n")]).result,
            Some(0.0)
        );
        assert_eq!(
            run("docs.domain", &[], &[("README.md", "x")]).result,
            Some(0.0)
        );
        assert_eq!(
            run("docs.domain", &[], &[("DOMAIN.md", "# D\n")]).result,
            Some(1.0)
        );
    }

    #[test]
    fn classifies_references() {
        let path = |p: &str| Some(Reference::Path(p.into()));
        let ident = |s: &[&str]| Some(Reference::Ident(s.iter().map(|x| x.to_string()).collect()));
        assert_eq!(reference("src/core/score.rs"), path("src/core/score.rs"));
        assert_eq!(reference("./docs/adr/"), path("docs/adr"));
        assert_eq!(reference("Cargo.toml"), path("Cargo.toml"));
        assert_eq!(
            reference("Tier::from_score"),
            ident(&["Tier", "from_score"])
        );
        assert_eq!(reference("open_account"), ident(&["open_account"]));
        assert_eq!(reference("AccountState"), ident(&["AccountState"]));
        assert_eq!(reference("z.infer"), ident(&["z", "infer"]));
        assert_eq!(reference("render()"), ident(&["render"]));
        for not_ref in [
            "open",
            "Account",
            "MUST",
            "cargo test",
            "api/<resource>.ts",
            "@types/node",
            "--min",
            "https://x.io/a",
            "1.0",
        ] {
            assert_eq!(reference(not_ref), None, "{not_ref}");
        }
    }

    #[test]
    fn drift_share_with_evidence() {
        let o = run(
            "docs.drift",
            &[],
            &[
                (
                    "ARCHITECTURE.md",
                    "`src/core/score.rs` and `src/core/gone.rs`.\n\n```\n`src/nope.rs`\n```\nNot `src/` layout: `lib/x.rs`.\n",
                ),
                (
                    "DOMAIN.md",
                    "`Tier::from_score` and `Tier::to_slug` and `open`.\n",
                ),
                (
                    "src/core/score.rs",
                    "pub enum Tier {}\nfn from_score() {}\n",
                ),
            ],
        );
        // Checked: score.rs, gone.rs, src/, Tier::from_score, Tier::to_slug.
        assert_eq!(o.result, Some(3.0 / 5.0));
        assert_eq!(
            o.evidence,
            vec![
                Evidence::at("ARCHITECTURE.md", 1),
                Evidence::at("DOMAIN.md", 1)
            ]
        );
    }

    #[test]
    fn drift_is_na_without_docs_or_references() {
        assert_eq!(
            run("docs.drift", &[], &[("README.md", "`src/x.rs`")]).result,
            None
        );
        assert_eq!(
            run("docs.drift", &[], &[("DOMAIN.md", "plain words")]).result,
            None
        );
    }
}
