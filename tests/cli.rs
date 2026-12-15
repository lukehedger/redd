//! End-to-end tests of the `redd` binary over fixture repos.
//!
//! Fixture repos are written to temp dirs at test time, so this repo never
//! contains the bad patterns (I/O in core, secrets) the fixtures exercise.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::process::{Command, Output};

use serde_json::Value;

fn redd(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_redd"))
        .args(args)
        .env_remove("NO_COLOR")
        .output()
        .unwrap()
}

fn code(o: &Output) -> i32 {
    o.status.code().unwrap()
}

fn json(dir: &Path, extra: &[&str]) -> Value {
    let mut args = vec![dir.to_str().unwrap(), "--format", "json"];
    args.extend_from_slice(extra);
    let o = redd(&args);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    serde_json::from_slice(&o.stdout).unwrap()
}

fn result(report: &Value, id: &str) -> Value {
    report["criteria"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["id"] == id)
        .unwrap()["result"]
        .clone()
}

fn repo(files: &[(&str, &str)]) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    for (path, text) in files {
        let p = dir.path().join(path);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, text).unwrap();
    }
    dir
}

fn fake_key() -> String {
    format!("-----BEGIN {}-----\nabc\n", "OPENSSH PRIVATE KEY")
}

const GOOD_AGENTS: &str = "# Agents\n\nRead ARCHITECTURE.md and DOMAIN.md first.\n\n- Verify: `make verify`\n- Format: `npx biome format`\n- Keep the core free of I/O.\n";

const GOOD_CI: &str = "on:\n  pull_request:\njobs:\n  verify:\n    steps:\n      - run: make verify\n      - run: npx stryker run\n";

fn good_repo() -> tempfile::TempDir {
    repo(&[
        ("README.md", "# demo\n"),
        ("AGENTS.md", GOOD_AGENTS),
        (
            "ARCHITECTURE.md",
            "# Architecture\n\nThe core lives in `src/core/billing.ts`.\n\n| Anti-pattern | Caught by |\n| --- | --- |\n| Wrong imports | Lint |\n",
        ),
        ("DOMAIN.md", "# Domain\n\nA bill has a `total`.\n"),
        ("Makefile", "verify:\n\tnpx biome lint\n\tnpm test\n"),
        (
            "package.json",
            "{\"scripts\":{\"test\":\"vitest\"},\"devDependencies\":{\"fast-check\":\"4.0.0\"}}",
        ),
        ("package-lock.json", "{}"),
        (
            ".dependency-cruiser.cjs",
            "module.exports = { forbidden: [{ name: 'boundary' }] };",
        ),
        (
            "tsconfig.json",
            "{ \"compilerOptions\": { \"strict\": true } }",
        ),
        (
            "src/core/billing.ts",
            "export const total = (xs: number[]) => xs.reduce((a, b) => a + b, 0);\n",
        ),
        (
            "src/core/billing.test.ts",
            "import fc from 'fast-check';\nimport { total } from './billing';\n",
        ),
        ("src/shell/main.ts", "import fs from 'node:fs';\n"),
        (".github/workflows/ci.yml", GOOD_CI),
        (
            ".github/CODEOWNERS",
            "/AGENTS.md @owner\n/.claude/ @owner\n",
        ),
        (
            ".claude/settings.json",
            "{\"permissions\":{\"deny\":[\"Bash(rm -rf:*)\"]}}",
        ),
        (
            ".claude/commands/review.md",
            "Review against ARCHITECTURE.md.",
        ),
        (
            ".claude/agents/dev.md",
            "---\nname: dev\nisolation: worktree\n---\nYou write code.\n",
        ),
    ])
}

#[test]
fn self_score_is_top_tier() {
    let v = json(Path::new(env!("CARGO_MANIFEST_DIR")), &[]);
    assert!(v["score"].as_u64().unwrap() >= 85, "{v:#}");
    assert_eq!(v["tier"], "ready");
}

#[test]
fn good_repo_scores_100() {
    let dir = good_repo();
    let v = json(dir.path(), &[]);
    assert_eq!(v["score"], 100, "{v:#}");
    assert_eq!(v["capped"], Value::Null);
    assert_eq!(v["version"], "2.0.0");
    assert_eq!(
        v["path"],
        dir.path().canonicalize().unwrap().to_str().unwrap()
    );
}

#[test]
fn architecture_enforcement_and_review_are_reported() {
    let dir = good_repo();
    fs::write(
        dir.path().join("ARCHITECTURE.md"),
        "# Architecture\n| Anti-pattern | Caught by |\n| --- | --- |\n| First | Tests |\n| Second | Review |\n",
    )
    .unwrap();
    fs::write(
        dir.path().join(".claude/commands/review.md"),
        "Review the changes.",
    )
    .unwrap();
    let report = json(dir.path(), &[]);
    assert_eq!(result(&report, "arch.boundaries-enforced"), 1.0);
    assert_eq!(result(&report, "docs.anti-patterns-checked"), 0.5);
    assert_eq!(result(&report, "agents.review-instructions"), 0.5);
    let item = report["criteria"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["id"] == "docs.anti-patterns-checked")
        .unwrap();
    assert_eq!(item["evidence"][0], "ARCHITECTURE.md:5");
}

#[test]
fn failing_must_caps_and_reports_evidence() {
    let dir = good_repo();
    fs::write(
        dir.path().join("src/core/io.ts"),
        "\nconst r = await fetch('/x');\n",
    )
    .unwrap();
    let v = json(dir.path(), &[]);
    assert_eq!(result(&v, "arch.functional-core"), 0.5);
    assert_eq!(v["capped"]["at"], 84);
    // The failed MUST scales the otherwise nearly complete score by the 84 cap.
    assert_eq!(v["score"], 81);
    assert_eq!(v["tier"], "steady");
    let core = v["criteria"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["id"] == "arch.functional-core")
        .unwrap();
    assert_eq!(core["evidence"][0], "src/core/io.ts:2");
}

#[test]
fn text_output() {
    let dir = good_repo();
    fs::remove_file(dir.path().join("DOMAIN.md")).unwrap();
    let o = redd(&[dir.path().to_str().unwrap(), "--no-color"]);
    let out = String::from_utf8(o.stdout).unwrap();
    assert!(
        out.starts_with(&format!("redd {}\n\n  ", dir.path().display())),
        "{out}"
    );
    assert!(out.contains("Steady") || out.contains("Ready"), "{out}");
    assert!(out.contains("✗ SHOULD"), "{out}");
    assert!(
        out.contains("Top fixes by score gain:\n    1. docs.domain"),
        "{out}"
    );
    assert!(!out.contains('\x1b'));
    let o = redd(&[dir.path().to_str().unwrap(), "--explain"]);
    assert!(
        String::from_utf8(o.stdout)
            .unwrap()
            .contains("fix: Add DOMAIN.md")
    );
}

#[test]
fn respects_gitignore_and_skips_vendored() {
    let dir = good_repo();
    fs::write(dir.path().join(".gitignore"), "/local/\n").unwrap();
    for p in [
        "local/id.txt",
        "node_modules/pkg/key.txt",
        "vendor/key.txt",
        "dist/key.txt",
    ] {
        let path = dir.path().join(p);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, fake_key()).unwrap();
    }
    assert_eq!(result(&json(dir.path(), &[]), "secrets.none"), 1.0);

    fs::write(dir.path().join(".gitignore"), "").unwrap();
    let v = json(dir.path(), &[]);
    assert_eq!(result(&v, "secrets.none"), 0.0);
    assert_eq!(v["capped"]["at"], 59);
    assert_eq!(v["tier"], "not-yet");
}

#[test]
fn skips_nested_repositories() {
    let dir = good_repo();
    for (p, text) in [
        (
            ".worktrees/feat/.git",
            "gitdir: ../../.git/worktrees/feat\n".to_string(),
        ),
        (".worktrees/feat/key.txt", fake_key()),
        ("sub/clone/.git/HEAD", "ref: refs/heads/main\n".to_string()),
        ("sub/clone/key.txt", fake_key()),
    ] {
        let path = dir.path().join(p);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    assert_eq!(result(&json(dir.path(), &[]), "secrets.none"), 1.0);
}

#[test]
fn a_low_score_still_exits_0() {
    let dir = good_repo();
    fs::remove_file(dir.path().join("src/core/billing.test.ts")).unwrap();
    // test.present now fails (0.0), so the score is capped at 59.
    let v = json(dir.path(), &[]);
    assert_eq!(v["capped"]["at"], 59);
    assert_eq!(v["tier"], "not-yet");
    let p = dir.path().to_str().unwrap();
    assert_eq!(code(&redd(&[p])), 0);
    assert_eq!(code(&redd(&[p, "--min", "60"])), 2);
}

#[test]
fn usage_and_config_errors_exit_2() {
    let dir = good_repo();
    let p = dir.path().to_str().unwrap();
    assert_eq!(code(&redd(&["/definitely/not/here"])), 2);
    assert_eq!(code(&redd(&[p, "--format", "yaml"])), 2);
    assert_eq!(code(&redd(&[p, "--bogus"])), 2);
    assert_eq!(code(&redd(&[p, "--criteria", "/no/such/file.toml"])), 2);

    let bad = dir.path().join("bad.toml");
    fs::write(
        &bad,
        "[[criterion]]\nid='x'\nlevel='MUST'\ntitle='x'\ncheck='no.such_check'\n",
    )
    .unwrap();
    let o = redd(&[p, "--criteria", bad.to_str().unwrap()]);
    assert_eq!(code(&o), 2);
    assert!(String::from_utf8_lossy(&o.stderr).contains("unknown check 'no.such_check'"));

    assert_eq!(code(&redd(&["--help"])), 0);
    assert_eq!(code(&redd(&["--version"])), 0);
}

#[test]
fn custom_criteria() {
    let dir = good_repo();
    let set = dir.path().join("set.toml");
    fs::write(
        &set,
        "[[criterion]]\nid='arch'\nlevel='MUST'\ntitle='Architecture'\ncheck='docs.architecture'\n\n\
         [[criterion]]\nid='py.typed'\nlevel='SHOULD'\ntitle='Typed Python'\ncheck='types.strict'\napplies=['**/*.py']\n",
    )
    .unwrap();
    let v = json(dir.path(), &["--criteria", set.to_str().unwrap()]);
    assert_eq!(v["criteria"].as_array().unwrap().len(), 2);
    assert_eq!(result(&v, "py.typed"), Value::Null);
    assert_eq!(v["score"], 100);
}

fn listing(dir: &Path) -> BTreeMap<String, (u64, std::time::SystemTime)> {
    let mut out = BTreeMap::new();
    for e in walk(dir) {
        let m = fs::metadata(&e).unwrap();
        out.insert(e.display().to_string(), (m.len(), m.modified().unwrap()));
    }
    out
}

fn walk(dir: &Path) -> Vec<std::path::PathBuf> {
    let mut v = vec![dir.to_path_buf()];
    for e in fs::read_dir(dir).unwrap() {
        let p = e.unwrap().path();
        if p.is_dir() {
            v.extend(walk(&p))
        } else {
            v.push(p)
        }
    }
    v
}

#[test]
fn read_only_and_deterministic() {
    let dir = good_repo();
    let before = listing(dir.path());
    let p = dir.path().to_str().unwrap();
    let a = redd(&[p, "--format", "json"]).stdout;
    let b = redd(&[p, "--format", "json"]).stdout;
    let t1 = redd(&[p, "--explain", "--no-color"]).stdout;
    let t2 = redd(&[p, "--explain", "--no-color"]).stdout;
    assert_eq!(a, b);
    assert_eq!(t1, t2);
    assert_eq!(before, listing(dir.path()));
}
