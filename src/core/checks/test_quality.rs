//! `test.property`, `test.mutation` and `test.retries`.
//!
//! - `test.property`: the repo uses a property-based testing library (1.0), or
//!   only declares one (0.5).
//! - `test.mutation`: CI runs mutation tests (1.0), or a mutation tool is only
//!   configured or run locally (0.5).
//! - `test.retries`: tests or test config retry failing tests (use with
//!   `MUST NOT`). A retry hides a flaky test instead of fixing it.

use std::sync::LazyLock;

use regex::Regex;

use super::ci::is_ci_config;
use super::lexer::{Lang, strip};
use super::test_files::is_test_path;
use super::{Evidence, Outcome};
use crate::core::criteria::Criterion;
use crate::core::snapshot::{File, Snapshot};

static PROPERTY_USE_RUST: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\bproptest!|\b(?:proptest|quickcheck|bolero)::|\buse\s+(?:proptest|quickcheck|bolero)\b|#\[quickcheck\]").unwrap()
});
static PROPERTY_USE_JS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"['"](?:fast-check|@fast-check/[\w-]+|jsverify|testcheck)['"]"#).unwrap()
});
static PROPERTY_USE_PY: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?m)^\s*(?:from|import)\s+hypothesis\b").unwrap());
static PROPERTY_USE_GO: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#""(?:pgregory\.net/rapid|github\.com/leanovate/gopter[^"]*|testing/quick)""#)
        .unwrap()
});
static PROPERTY_DECLARED: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r#""(?:fast-check|@fast-check/[\w-]+|jsverify)"\s*:"#,
        r"|(?m)^\s*(?:proptest|quickcheck|bolero)\s*=",
        r"|\bhypothesis\b|\bpgregory\.net/rapid\b|\bleanovate/gopter\b",
    ))
    .unwrap()
});

const MANIFESTS: &[&str] = &[
    "package.json",
    "Cargo.toml",
    "pyproject.toml",
    "setup.cfg",
    "Pipfile",
    "go.mod",
];

fn is_manifest(f: &File) -> bool {
    MANIFESTS.contains(&f.name())
        || (f.name().starts_with("requirements") && f.ext() == Some("txt"))
}

fn uses_property_testing(f: &File) -> bool {
    let Some(lang) = Lang::of(&f.path) else {
        return false;
    };
    let code = strip(f.text(), lang);
    match lang {
        Lang::Rust => PROPERTY_USE_RUST.is_match(&code),
        Lang::Js | Lang::Markup => PROPERTY_USE_JS.is_match(&code),
        Lang::Python => PROPERTY_USE_PY.is_match(&code),
        Lang::Go => PROPERTY_USE_GO.is_match(&code),
    }
}

pub fn property(s: &Snapshot, c: &Criterion) -> Outcome {
    let used: Vec<Evidence> = s
        .scoped(c)
        .filter(|f| uses_property_testing(f))
        .map(|f| Evidence::file(&f.path))
        .collect();
    if !used.is_empty() {
        return Outcome::present().with_evidence(used);
    }
    let declared: Vec<Evidence> = s
        .scoped(c)
        .filter(|f| is_manifest(f) && PROPERTY_DECLARED.is_match(f.text()))
        .map(|f| Evidence::file(&f.path))
        .collect();
    if declared.is_empty() {
        return Outcome::absent("no property-based tests");
    }
    Outcome::value(0.5)
        .with_evidence(declared)
        .with_note("property-testing library declared but not used")
}

static MUTATION_TOOL: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\bstryker\b|\bcargo[ -]mutants\b|\bmutmut\b|\bcosmic-ray\b|\bgremlins\b|\bgo-mutesting\b|\bpitest\b|\bmutation\b|\bmutants\b")
        .unwrap()
});

const TASK_FILES: &[&str] = &[
    "Makefile",
    "makefile",
    "GNUmakefile",
    "justfile",
    "Justfile",
    ".justfile",
    "package.json",
    "Taskfile.yml",
    "Taskfile.yaml",
];

fn is_mutation_config(f: &File) -> bool {
    let name = f.name();
    name.starts_with("stryker.conf")
        || name.starts_with("stryker.config")
        || name.starts_with(".stryker.conf")
        || f.path == ".cargo/mutants.toml"
        || name == "mutants.toml"
        || name == ".gremlins.yaml"
        || name == ".gremlins.yml"
        || (name == "pyproject.toml" && f.text().contains("[tool.mutmut]"))
        || (name == "setup.cfg" && f.text().contains("[mutmut]"))
        || (matches!(name, "pom.xml" | "build.gradle" | "build.gradle.kts")
            && f.text().contains("pitest"))
}

pub fn mutation(s: &Snapshot, c: &Criterion) -> Outcome {
    let in_ci: Vec<Evidence> = s
        .scoped(c)
        .filter(|f| is_ci_config(f) && MUTATION_TOOL.is_match(f.text()))
        .map(|f| Evidence::file(&f.path))
        .collect();
    if !in_ci.is_empty() {
        return Outcome::present().with_evidence(in_ci);
    }
    let local: Vec<Evidence> = s
        .scoped(c)
        .filter(|f| {
            is_mutation_config(f)
                || (TASK_FILES.contains(&f.name()) && MUTATION_TOOL.is_match(f.text()))
        })
        .map(|f| Evidence::file(&f.path))
        .collect();
    if local.is_empty() {
        return Outcome::absent("no mutation testing");
    }
    Outcome::value(0.5)
        .with_evidence(local)
        .with_note("mutation tests are not run in CI")
}

static RETRY_IN_TESTS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r"\bretryTimes\s*\(|\.retries\s*\(\s*[1-9]",
        r#"|\bretry["']?\s*:\s*[1-9]|\bretries["']?\s*:\s*(?:[1-9]|\{)"#,
        r#"|\bretr(?:y|ies)["']?\s*:[^,;}\n]*\?[^,;}\n]*[1-9]"#,
        r"|@pytest\.mark\.flaky\b|@flaky\b",
    ))
    .unwrap()
});

static RETRY_IN_CONFIG: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r#"\bretryTimes\s*\(|\bretry["']?\s*:\s*[1-9]|\bretries["']?\s*:\s*(?:[1-9]|\{)"#,
        r#"|\bretr(?:y|ies)["']?\s*:[^,;}\n]*\?[^,;}\n]*[1-9]"#,
        r"|\bretries\s*=\s*(?:[1-9]|\{)",
        r"|--retries?[= ]+[1-9]|--reruns\b|\bpytest-rerunfailures\b|(?m:^\s*flaky\b)",
        r"|--rerun-fails\b|\bnick-fields/retry\b|\bretry-on-failure\b",
    ))
    .unwrap()
});

/// Test runner and dependency config that can turn on retries.
fn is_test_config(f: &File) -> bool {
    let name = f.name();
    let stem = name.split('.').next().unwrap_or("");
    (matches!(
        stem,
        "jest" | "vitest" | "vite" | "playwright" | "cypress" | "wdio" | "karma"
    ) && (name.contains(".config.") || name.ends_with(".json")))
        || name.starts_with(".mocharc")
        || matches!(
            name,
            "package.json"
                | "bunfig.toml"
                | "pytest.ini"
                | "pyproject.toml"
                | "setup.cfg"
                | "tox.ini"
                | "Makefile"
                | "justfile"
        )
        || f.path.ends_with(".config/nextest.toml")
        || (name.starts_with("requirements") && f.ext() == Some("txt"))
        || is_ci_config(f)
}

fn is_test_code(f: &File) -> bool {
    is_test_path(&f.path) || f.name() == "conftest.py"
}

/// 1-based line of the first test retry in `f`.
fn first_retry(f: &File) -> Option<usize> {
    let re: &Regex = if is_test_code(f) {
        &RETRY_IN_TESTS
    } else if is_test_config(f) {
        &RETRY_IN_CONFIG
    } else {
        return None;
    };
    let text = match Lang::of(&f.path) {
        Some(lang) => strip(f.text(), lang),
        None => f.text().to_string(),
    };
    text.lines().position(|l| re.is_match(l)).map(|i| i + 1)
}

pub fn retries(s: &Snapshot, c: &Criterion) -> Outcome {
    let found: Vec<Evidence> = s
        .scoped(c)
        .filter_map(|f| first_retry(f).map(|l| Evidence::at(&f.path, l)))
        .collect();
    if found.is_empty() {
        return Outcome::value(0.0);
    }
    Outcome::present()
        .with_evidence(found)
        .with_note("failing tests are retried")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::checks::testing::run;

    #[test]
    fn property_testing() {
        let p = |files: &[(&str, &str)]| run("test.property", &[], files).result;
        assert_eq!(
            p(&[(
                "src/core/a.rs",
                "#[cfg(test)]\nmod t {\n    proptest! {}\n}\n"
            )]),
            Some(1.0)
        );
        assert_eq!(
            p(&[("tests/a.test.ts", "import fc from 'fast-check';\n")]),
            Some(1.0)
        );
        assert_eq!(
            p(&[("tests/test_a.py", "from hypothesis import given\n")]),
            Some(1.0)
        );
        assert_eq!(
            p(&[("a_test.go", "import \"pgregory.net/rapid\"\n")]),
            Some(1.0)
        );
        assert_eq!(
            p(&[("Cargo.toml", "[dev-dependencies]\nproptest = \"1\"\n")]),
            Some(0.5)
        );
        assert_eq!(
            p(&[(
                "src/a.rs",
                "// proptest! is great\nlet s = \"proptest::x\";\n"
            )]),
            Some(0.0)
        );
    }

    #[test]
    fn mutation_testing() {
        let m = |files: &[(&str, &str)]| run("test.mutation", &[], files).result;
        assert_eq!(
            m(&[(
                ".github/workflows/ci.yml",
                "steps:\n  - run: cargo mutants --in-diff d\n"
            )]),
            Some(1.0)
        );
        assert_eq!(
            m(&[(
                ".github/workflows/ci.yml",
                "steps:\n  - run: bun mutation\n"
            )]),
            Some(1.0)
        );
        assert_eq!(m(&[("core/stryker.config.json", "{}")]), Some(0.5));
        assert_eq!(m(&[("Makefile", "mutants:\n\tcargo mutants\n")]), Some(0.5));
        assert_eq!(
            m(&[(".github/workflows/ci.yml", "steps:\n  - run: cargo test\n")]),
            Some(0.0)
        );
    }

    #[test]
    fn manifests_declare_property_libraries() {
        for p in [
            "package.json",
            "Cargo.toml",
            "pyproject.toml",
            "setup.cfg",
            "Pipfile",
            "go.mod",
            "requirements-dev.txt",
        ] {
            assert!(is_manifest(&File::new(p, "")), "{p}");
        }
        for p in ["README.md", "requirements.md", "src/app.ts"] {
            assert!(!is_manifest(&File::new(p, "")), "{p}");
        }
        let p = |files: &[(&str, &str)]| run("test.property", &[], files).result;
        assert_eq!(
            p(&[("package.json", r#"{"devDependencies":{"vitest":"1"}}"#)]),
            Some(0.0)
        );
        assert_eq!(p(&[("NOTES.md", "\"fast-check\": is great\n")]), Some(0.0));
    }

    #[test]
    fn mutation_config_files() {
        for (path, text) in [
            ("stryker.conf.js", ""),
            ("stryker.config.mjs", ""),
            (".stryker.conf.json", ""),
            (".cargo/mutants.toml", ""),
            ("mutants.toml", ""),
            (".gremlins.yaml", ""),
            (".gremlins.yml", ""),
            ("pyproject.toml", "[tool.mutmut]\n"),
            ("setup.cfg", "[mutmut]\n"),
            ("pom.xml", "<artifactId>pitest-maven</artifactId>"),
            ("build.gradle.kts", "id(\"info.solidsoft.pitest\")"),
        ] {
            assert!(is_mutation_config(&File::new(path, text)), "{path}");
        }
        for (path, text) in [
            ("pyproject.toml", "[tool.pytest]\n"),
            ("setup.cfg", "[flake8]\n"),
            ("pom.xml", "<artifactId>junit</artifactId>"),
            ("notes.toml", "[tool.mutmut]\n"),
            ("notes.cfg", "[mutmut]\n"),
            ("notes.xml", "pitest"),
        ] {
            assert!(!is_mutation_config(&File::new(path, text)), "{path}");
        }
        let m = |files: &[(&str, &str)]| run("test.mutation", &[], files).result;
        assert_eq!(m(&[("Makefile", "test:\n\tcargo test\n")]), Some(0.0));
        assert_eq!(m(&[("README.md", "We like mutation tests.\n")]), Some(0.0));
    }

    #[test]
    fn only_test_config_files_are_scanned_for_retries() {
        let r = |path: &str, text: &str| run("test.retries", &[], &[(path, text)]).result;
        assert_eq!(
            r("jest.setup.ts", "export const opts = { retries: 2 };\n"),
            Some(0.0)
        );
        assert_eq!(
            r("app.config.ts", "export default { retries: 2 };\n"),
            Some(0.0)
        );
        assert_eq!(
            r(
                "vitest.config.ts",
                "export default { test: { retry: 2 } };\n"
            ),
            Some(1.0)
        );
        assert_eq!(r("requirements-dev.txt", "flaky\n"), Some(1.0));
        assert_eq!(r("requirements.md", "flaky\n"), Some(0.0));
        assert_eq!(r("constraints.txt", "flaky\n"), Some(0.0));
    }

    #[test]
    fn retries_in_tests_and_config() {
        let r = |files: &[(&str, &str)]| run("test.retries", &[], files);
        assert_eq!(
            r(&[("src/a.test.ts", "jest.retryTimes(3);\n")]).result,
            Some(1.0)
        );
        assert_eq!(
            r(&[(
                "tests/test_a.py",
                "@pytest.mark.flaky(reruns=2)\ndef test_a(): pass\n"
            )])
            .result,
            Some(1.0)
        );
        assert_eq!(
            r(&[("playwright.config.ts", "export default { retries: 2 };\n")]).result,
            Some(1.0)
        );
        assert_eq!(
            r(&[(
                "pyproject.toml",
                "[tool.pytest.ini_options]\naddopts = \"--reruns 3\"\n"
            )])
            .result,
            Some(1.0)
        );
        assert_eq!(
            r(&[(".config/nextest.toml", "[profile.default]\nretries = 2\n")]).result,
            Some(1.0)
        );
        let o = r(&[(
            ".github/workflows/ci.yml",
            "steps:\n  - uses: nick-fields/retry@v3\n",
        )]);
        assert_eq!(
            o.evidence,
            vec![Evidence::at(".github/workflows/ci.yml", 2)]
        );
        assert_eq!(
            r(&[("playwright.config.ts", "export default { retries: 0 };\n")]).result,
            Some(0.0)
        );
        let ci_only = "export default defineConfig({\n  retries: process.env.CI ? 2 : 0,\n});\n";
        assert_eq!(
            r(&[("playwright.config.ts", ci_only)]).evidence,
            vec![Evidence::at("playwright.config.ts", 2)]
        );
        assert_eq!(
            r(&[(
                "tests/a.spec.ts",
                "test.describe.configure({ retries: isCI ? 0 : 3 });\n"
            )])
            .result,
            Some(1.0)
        );
        assert_eq!(
            r(&[(
                "playwright.config.ts",
                "export default { retries: process.env.CI ? 0 : 0 };\n"
            )])
            .result,
            Some(0.0)
        );
        assert_eq!(
            r(&[("src/http.ts", "const c = { retries: 3 };\n")]).result,
            Some(0.0)
        );
        assert_eq!(
            r(&[("tests/cli.rs", "let s = \"retries: 2\";\n")]).result,
            Some(0.0)
        );
    }
}
