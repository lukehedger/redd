//! `tasks.verify`: one command runs the repo's checks, such as `make verify`
//! or `bun verify`. It counts in full when it runs both tests and lint or type
//! checks, and as `0.5` when it runs only one of them.

use std::sync::LazyLock;

use regex::Regex;

use super::{Evidence, Outcome};
use crate::core::criteria::Criterion;
use crate::core::snapshot::{File, Snapshot};

/// Names a single command that checks the whole repo goes by.
pub const VERIFY_NAMES: &[&str] = &["verify", "check", "ci", "validate"];

static TESTS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\btests?\b|\btest:|\bpytest\b|\bvitest\b|\bjest\b|\bnextest\b|\btox\b|\bnox\b|\bmocha\b").unwrap()
});
static LINT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\blint\b|\bclippy\b|\bbiome\b|\beslint\b|\bruff\b|\bgolangci|\bvet\b|\bfmt\b|\bformat\b|\btypes\b|\btsc\b|\bmypy\b|\bpyright\b|\bcheck\b|\btypecheck\b").unwrap()
});
static MAKE_TARGET: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^([A-Za-z][\w-]*)\s*:([^=].*)?$").unwrap());
static JUST_RECIPE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^@?([A-Za-z][\w-]*)(?:\s+[^:=]*)?:([^=].*)?$").unwrap());
static YAML_KEY: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^  ([A-Za-z][\w-]*):").unwrap());
static NOX_SESSION: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^def\s+(\w+)\s*\(").unwrap());
static TOML_KEY: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^([A-Za-z][\w-]*)\s*=(.*)$").unwrap());

/// A verify command: where it is defined and what it runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    pub path: String,
    pub line: usize,
    pub name: String,
    pub body: String,
}

/// Reads indented blocks that follow a header line, as in Makefiles, justfiles,
/// Taskfiles and Python. `header` returns the target name and the rest of the
/// header line.
fn blocks(f: &File, header: &Regex, indented: fn(&str) -> bool) -> Vec<Target> {
    let lines: Vec<&str> = f.text().lines().collect();
    let mut out = Vec::new();
    for (i, line) in lines.iter().enumerate() {
        let Some(m) = header.captures(line) else {
            continue;
        };
        let name = m[1].to_string();
        if !VERIFY_NAMES.contains(&name.as_str()) {
            continue;
        }
        let mut body = m.get(2).map_or("", |x| x.as_str()).to_string();
        for next in lines[i + 1..]
            .iter()
            .take_while(|l| l.trim().is_empty() || indented(l))
        {
            body.push('\n');
            body.push_str(next);
        }
        out.push(Target {
            path: f.path.clone(),
            line: i + 1,
            name,
            body,
        });
    }
    out
}

fn json_scripts(f: &File, key: &str) -> Vec<Target> {
    let Ok(v) = serde_json::from_str::<serde_json::Value>(f.text()) else {
        return vec![];
    };
    let Some(scripts) = v.get(key).and_then(|s| s.as_object()) else {
        return vec![];
    };
    let line_of = |name: &str| {
        let quoted = format!("\"{name}\"");
        f.text()
            .lines()
            .position(|l| l.contains(&quoted))
            .map_or(1, |i| i + 1)
    };
    scripts
        .iter()
        .filter(|(name, _)| VERIFY_NAMES.contains(&name.as_str()))
        .filter_map(|(name, cmd)| {
            Some(Target {
                path: f.path.clone(),
                line: line_of(name),
                name: name.clone(),
                body: cmd.as_str()?.to_string(),
            })
        })
        .collect()
}

fn poe_tasks(f: &File) -> Vec<Target> {
    let mut out = Vec::new();
    let mut in_poe = false;
    for (i, line) in f.text().lines().enumerate() {
        let t = line.trim();
        if t.starts_with('[') {
            in_poe = t == "[tool.poe.tasks]";
            continue;
        }
        if !in_poe {
            continue;
        }
        if let Some(m) = TOML_KEY.captures(t)
            && VERIFY_NAMES.contains(&&m[1])
        {
            out.push(Target {
                path: f.path.clone(),
                line: i + 1,
                name: m[1].to_string(),
                body: m[2].to_string(),
            });
        }
    }
    out
}

fn tab_indented(l: &str) -> bool {
    l.starts_with('\t')
}

fn space_indented(l: &str) -> bool {
    l.starts_with(' ') || l.starts_with('\t')
}

fn deeper_than_task(l: &str) -> bool {
    l.starts_with("    ")
}

/// Every verify command defined at the repo root.
pub fn verify_targets(s: &Snapshot) -> Vec<Target> {
    let mut out = Vec::new();
    for f in s.files().filter(|f| f.is_root()) {
        out.extend(match f.name() {
            "Makefile" | "makefile" | "GNUmakefile" => blocks(f, &MAKE_TARGET, tab_indented),
            "justfile" | "Justfile" | ".justfile" => blocks(f, &JUST_RECIPE, space_indented),
            "Taskfile.yml" | "Taskfile.yaml" => blocks(f, &YAML_KEY, deeper_than_task),
            "noxfile.py" => blocks(f, &NOX_SESSION, space_indented),
            "package.json" => json_scripts(f, "scripts"),
            "deno.json" | "deno.jsonc" => json_scripts(f, "tasks"),
            "pyproject.toml" => poe_tasks(f),
            _ => vec![],
        });
    }
    out
}

pub fn verify(s: &Snapshot, c: &Criterion) -> Outcome {
    let targets: Vec<Target> = verify_targets(s)
        .into_iter()
        .filter(|t| c.applies_to(&t.path))
        .collect();
    if targets.is_empty() {
        return Outcome::absent("no single verify command (e.g. `make verify`)");
    }
    let evidence = |ts: &[&Target]| ts.iter().map(|t| Evidence::at(&t.path, t.line)).collect();
    let full: Vec<&Target> = targets
        .iter()
        .filter(|t| TESTS.is_match(&t.body) && LINT.is_match(&t.body))
        .collect();
    if !full.is_empty() {
        return Outcome::present().with_evidence(evidence(&full));
    }
    let all: Vec<&Target> = targets.iter().collect();
    Outcome::value(0.5)
        .with_evidence(evidence(&all))
        .with_note("verify command does not run both tests and lint")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::checks::testing::run;

    fn v(files: &[(&str, &str)]) -> Option<f64> {
        run("tasks.verify", &[], files).result
    }

    #[test]
    fn verify_commands() {
        assert_eq!(
            v(&[("Makefile", "verify: lint test\n\nlint:\n\tcargo clippy\n")]),
            Some(1.0)
        );
        assert_eq!(
            v(&[("Makefile", "verify:\n\tcargo fmt --check\n\tcargo test\n")]),
            Some(1.0)
        );
        assert_eq!(v(&[("Makefile", "verify:\n\tcargo test\n")]), Some(0.5));
        assert_eq!(v(&[("Makefile", "test:\n\tcargo test\n")]), Some(0.0));
        assert_eq!(
            v(&[(
                "justfile",
                "verify *args:\n    cargo clippy\n    cargo test {{args}}\n"
            )]),
            Some(1.0)
        );
        let pkg = r#"{"scripts":{"verify":"bun fmt && bun types && bun test:unit"}}"#;
        assert_eq!(v(&[("package.json", pkg)]), Some(1.0));
        assert_eq!(
            v(&[("package.json", r#"{"scripts":{"test":"vitest"}}"#)]),
            Some(0.0)
        );
        assert_eq!(
            v(&[(
                "Taskfile.yml",
                "tasks:\n  check:\n    cmds:\n      - go vet ./...\n      - go test ./...\n"
            )]),
            Some(1.0)
        );
        assert_eq!(
            v(&[(
                "pyproject.toml",
                "[tool.poe.tasks]\nverify = \"ruff check && pytest\"\n"
            )]),
            Some(1.0)
        );
        assert_eq!(
            v(&[("sub/Makefile", "verify:\n\tcargo test\n\tcargo clippy\n")]),
            Some(0.0)
        );
    }

    #[test]
    fn targets_carry_location() {
        let s = Snapshot::from_texts([("Makefile", "all:\n\techo\n\nverify: test\n")]);
        let t = verify_targets(&s);
        assert_eq!(t.len(), 1);
        assert_eq!(
            (t[0].path.as_str(), t[0].line, t[0].name.as_str()),
            ("Makefile", 4, "verify")
        );
    }

    #[test]
    fn a_target_body_ends_at_the_next_target() {
        assert_eq!(
            v(&[("Makefile", "verify:\n\tcargo test\nlint:\n\tcargo clippy\n")]),
            Some(0.5)
        );
        assert_eq!(
            v(&[(
                "justfile",
                "verify:\n    cargo test\nlint:\n    cargo clippy\n"
            )]),
            Some(0.5)
        );
        assert_eq!(
            v(&[(
                "Taskfile.yml",
                "tasks:\n  verify:\n    cmds:\n      - go test ./...\n  lint:\n    cmds:\n      - go vet ./...\n"
            )]),
            Some(0.5)
        );
    }

    #[test]
    fn nox_and_deno_targets() {
        assert_eq!(
            v(&[(
                "noxfile.py",
                "@nox.session\ndef verify(session):\n    session.run('ruff', 'check')\n    session.run('pytest')\n"
            )]),
            Some(1.0)
        );
        assert_eq!(
            v(&[(
                "deno.json",
                r#"{"tasks":{"check":"deno lint && deno test"}}"#
            )]),
            Some(1.0)
        );
    }

    #[test]
    fn json_and_toml_targets_carry_their_line() {
        let s = Snapshot::from_texts([
            (
                "package.json",
                "{\n  \"scripts\": {\n    \"verify\": \"eslint . && vitest\"\n  }\n}\n",
            ),
            (
                "pyproject.toml",
                "[project]\nname = \"x\"\n\n[tool.poe.tasks]\nverify = \"ruff check && pytest\"\n",
            ),
        ]);
        let lines: Vec<(String, usize)> = verify_targets(&s)
            .into_iter()
            .map(|t| (t.path, t.line))
            .collect();
        assert_eq!(
            lines,
            vec![
                ("package.json".to_string(), 3),
                ("pyproject.toml".to_string(), 5)
            ]
        );
    }
}
