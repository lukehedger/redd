//! `test.present`: the repo has automated tests.

use super::lexer::{Lang, strip};
use super::{Evidence, Outcome};
use crate::core::criteria::Criterion;
use crate::core::snapshot::Snapshot;

const TEST_DIRS: &[&str] = &[
    "test",
    "tests",
    "__tests__",
    "spec",
    "specs",
    "testing",
    "e2e",
];

const SOURCE_EXTS: &[&str] = &[
    "rs", "go", "py", "ts", "tsx", "mts", "cts", "js", "jsx", "mjs", "cjs", "java", "kt", "kts",
    "scala", "swift", "rb", "php", "cs", "fs", "ex", "exs", "c", "cc", "cpp", "h", "hpp", "dart",
    "lua", "zig", "sh",
];

/// Whether a path looks like a test file by naming convention alone.
pub fn is_test_path(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path);
    let Some((stem, ext)) = name.rsplit_once('.') else {
        return false;
    };
    if !SOURCE_EXTS.contains(&ext) {
        return false;
    }
    let in_test_dir = path
        .split('/')
        .rev()
        .skip(1)
        .any(|d| TEST_DIRS.contains(&d));
    in_test_dir
        || stem.ends_with("_test")
        || stem.starts_with("test_")
        || stem.ends_with(".test")
        || stem.ends_with(".spec")
        || stem.ends_with(".cy")
        || stem.ends_with("_spec")
        || stem.ends_with("Test")
        || stem.ends_with("Tests")
        || stem.ends_with("Spec")
}

fn has_inline_rust_tests(text: &str) -> bool {
    let code = strip(text, Lang::Rust);
    code.contains("#[test]") || code.contains("#[cfg(test)]") || code.contains("::test]")
}

pub fn present(s: &Snapshot, c: &Criterion) -> Outcome {
    let found: Vec<Evidence> = s
        .scoped(c)
        .filter(|f| {
            is_test_path(&f.path) || (f.ext() == Some("rs") && has_inline_rust_tests(f.text()))
        })
        .map(|f| Evidence::file(&f.path))
        .collect();
    if found.is_empty() {
        return Outcome::absent("no tests found");
    }
    Outcome::present().with_evidence(found)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::checks::testing::run;

    #[test]
    fn naming_conventions() {
        for p in [
            "a_test.go",
            "test_a.py",
            "a_test.py",
            "src/a.test.ts",
            "a.spec.js",
            "tests/cli.rs",
            "src/test/java/FooTest.java",
            "lib/a_spec.rb",
            "src/FooTest.java",
            "src/FooTests.swift",
            "src/FooSpec.scala",
            "src/login.cy.ts",
            "spec/a_spec.rb",
            "cypress/e2e/login.cy.ts",
            "e2e/checkout.ts",
        ] {
            assert!(is_test_path(p), "{p}");
        }
        for p in [
            "src/main.rs",
            "testdata.txt",
            "tests/fixture.json",
            "contest.py",
            "latest.ts",
        ] {
            assert!(!is_test_path(p), "{p}");
        }
    }

    #[test]
    fn finds_tests() {
        let o = run(
            "test.present",
            &[],
            &[
                ("src/lib.rs", "#[cfg(test)]\nmod tests {}\n"),
                ("src/main.rs", ""),
            ],
        );
        assert_eq!(o.result, Some(1.0));
        assert_eq!(o.evidence, vec![Evidence::file("src/lib.rs")]);
    }

    #[test]
    fn no_tests() {
        let o = run(
            "test.present",
            &[],
            &[("src/lib.rs", "// #[test] in a comment\n")],
        );
        assert_eq!(o.result, Some(0.0));
        assert_eq!(o.note.as_deref(), Some("no tests found"));
    }
}
