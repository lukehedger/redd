//! `ci.verify` and `ci.pinned_actions`.
//!
//! - `ci.verify`: CI runs on every pull request and runs the tests or checks.
//!   GitHub-style workflows need a `pull_request` trigger. Other CI systems run
//!   on every push by default.
//! - `ci.pinned_actions`: the share of `uses:` references in GitHub-style
//!   workflows and actions that are pinned to a full commit SHA.

use std::sync::LazyLock;

use regex::Regex;

use super::{Evidence, Outcome};
use crate::core::criteria::Criterion;
use crate::core::snapshot::{File, Snapshot};

const CI_FILES: &[&str] = &[
    ".gitlab-ci.yml",
    ".circleci/config.yml",
    "azure-pipelines.yml",
    "Jenkinsfile",
    "bitbucket-pipelines.yml",
    ".travis.yml",
    ".drone.yml",
    ".woodpecker.yml",
];

/// Directories of workflows that use GitHub's syntax.
const GITHUB_STYLE_DIRS: &[&str] = &[
    ".github/workflows",
    ".forgejo/workflows",
    ".gitea/workflows",
];

const OTHER_CI_DIRS: &[&str] = &[".buildkite", ".woodpecker"];

static RUNS_CHECKS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\b(?:test|tests|pytest|vitest|jest|tox|nox|check|verify|lint|clippy)\b")
        .unwrap()
});

static PR_TRIGGER: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\bpull_request(?:_target)?\b").unwrap());

static USES: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r##"^\s*(?:-\s*)?uses:\s*['"]?([^\s'"#]+)"##).unwrap());

static SHA_PIN: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"@[0-9a-f]{40}$").unwrap());

fn in_dirs(f: &File, dirs: &[&str]) -> bool {
    dirs.iter().any(|d| {
        f.path
            .strip_prefix(d)
            .is_some_and(|rest| rest.starts_with('/'))
    })
}

fn is_github_style(f: &File) -> bool {
    in_dirs(f, GITHUB_STYLE_DIRS)
}

pub fn is_ci_config(f: &File) -> bool {
    CI_FILES.contains(&f.path.as_str()) || is_github_style(f) || in_dirs(f, OTHER_CI_DIRS)
}

fn runs_on_pull_requests(f: &File) -> bool {
    !is_github_style(f) || PR_TRIGGER.is_match(f.text())
}

pub fn verify(s: &Snapshot, c: &Criterion) -> Outcome {
    let configs: Vec<&File> = s.scoped(c).filter(|f| is_ci_config(f)).collect();
    if configs.is_empty() {
        return Outcome::absent("no CI configuration found");
    }
    let evidence = configs.iter().map(|f| Evidence::file(&f.path)).collect();
    let checks = |f: &File| RUNS_CHECKS.is_match(f.text());
    if configs
        .iter()
        .any(|f| runs_on_pull_requests(f) && checks(f))
    {
        return Outcome::present().with_evidence(evidence);
    }
    let note = if configs.iter().any(|f| checks(f)) {
        "CI does not run its checks on pull requests"
    } else {
        "CI does not appear to run tests"
    };
    Outcome::value(0.5).with_evidence(evidence).with_note(note)
}

fn is_action_ref_file(f: &File) -> bool {
    is_github_style(f) || matches!(f.name(), "action.yml" | "action.yaml")
}

fn is_pinned(target: &str) -> bool {
    target.starts_with("./")
        || (target.starts_with("docker://") && target.contains("@sha256:"))
        || SHA_PIN.is_match(target)
}

pub fn pinned_actions(s: &Snapshot, c: &Criterion) -> Outcome {
    let mut total = 0;
    let mut unpinned = Vec::new();
    for f in s.scoped(c).filter(|f| is_action_ref_file(f)) {
        for (i, line) in f.text().lines().enumerate() {
            let Some(m) = USES.captures(line) else {
                continue;
            };
            total += 1;
            if !is_pinned(&m[1]) {
                unpinned.push(Evidence::at(&f.path, i + 1));
            }
        }
    }
    let out = Outcome::ratio(total - unpinned.len(), total);
    if unpinned.is_empty() {
        out
    } else {
        out.with_evidence(unpinned)
            .with_note("action not pinned to a commit SHA")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::checks::testing::run;

    #[test]
    fn verify_needs_pull_requests_and_tests() {
        let wf = |text: &str| run("ci.verify", &[], &[(".github/workflows/ci.yml", text)]).result;
        assert_eq!(
            wf("on:\n  pull_request:\njobs:\n  t:\n    steps:\n      - run: cargo test\n"),
            Some(1.0)
        );
        assert_eq!(
            wf("on: [push, pull_request]\nsteps:\n  - run: make verify\n"),
            Some(1.0)
        );
        assert_eq!(wf("on:\n  push:\nsteps:\n  - run: cargo test\n"), Some(0.5));
        assert_eq!(
            wf("on: pull_request\nsteps:\n  - run: ./deploy.sh\n"),
            Some(0.5)
        );
        assert_eq!(
            run(
                "ci.verify",
                &[],
                &[(".gitlab-ci.yml", "test:\n  script: npm test\n")]
            )
            .result,
            Some(1.0)
        );
        assert_eq!(
            run(
                "ci.verify",
                &[],
                &[("src/main.rs", ""), (".github/workflowsx", "test")]
            )
            .result,
            Some(0.0)
        );
    }

    #[test]
    fn pinned_actions_share() {
        let sha = "3d3c42e5aac5ba805825da76410c181273ba90b1";
        let wf = format!(
            "steps:\n  - uses: actions/checkout@{sha} # v4\n  - uses: dtolnay/rust-toolchain@stable\n  - uses: ./.github/actions/setup\n  - uses: 'docker://alpine:3'\n"
        );
        let o = run(
            "ci.pinned_actions",
            &[],
            &[(".github/workflows/ci.yml", wf.as_str())],
        );
        assert_eq!(o.result, Some(0.5));
        assert_eq!(
            o.evidence,
            vec![
                Evidence::at(".github/workflows/ci.yml", 3),
                Evidence::at(".github/workflows/ci.yml", 5),
            ]
        );
        let action = "runs:\n  steps:\n    - uses: actions/cache@v4\n";
        let o = run(
            "ci.pinned_actions",
            &[],
            &[(".github/actions/setup/action.yml", action)],
        );
        assert_eq!(o.result, Some(0.0));
        assert_eq!(
            run("ci.pinned_actions", &[], &[(".gitlab-ci.yml", "x")]).result,
            None
        );
    }

    #[test]
    fn only_workflows_and_actions_are_scanned() {
        let o = run(
            "ci.pinned_actions",
            &[],
            &[(
                "docs/example.yml",
                "steps:\n  - uses: actions/checkout@v4\n",
            )],
        );
        assert_eq!(o.result, None);
    }
}
