//! `ci.present`: CI is configured and appears to run tests or checks.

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

const CI_DIRS: &[&str] = &[
    ".github/workflows",
    ".buildkite",
    ".woodpecker",
    ".forgejo/workflows",
    ".gitea/workflows",
];

static RUNS_CHECKS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\b(?:test|tests|pytest|vitest|jest|tox|nox|check|verify|lint|clippy)\b")
        .unwrap()
});

fn is_ci_config(f: &File) -> bool {
    CI_FILES.contains(&f.path.as_str())
        || CI_DIRS.iter().any(|d| {
            f.path
                .strip_prefix(d)
                .is_some_and(|rest| rest.starts_with('/'))
        })
}

pub fn present(s: &Snapshot, c: &Criterion) -> Outcome {
    let configs: Vec<&File> = s.scoped(c).filter(|f| is_ci_config(f)).collect();
    if configs.is_empty() {
        return Outcome::absent("no CI configuration found");
    }
    let evidence = configs.iter().map(|f| Evidence::file(&f.path)).collect();
    if configs.iter().any(|f| RUNS_CHECKS.is_match(f.text())) {
        Outcome::present().with_evidence(evidence)
    } else {
        Outcome::value(0.5)
            .with_evidence(evidence)
            .with_note("CI does not appear to run tests")
    }
}

#[cfg(test)]
mod tests {
    use crate::core::checks::testing::run;

    #[test]
    fn ci_with_tests() {
        let o = run(
            "ci.present",
            &[],
            &[(
                ".github/workflows/ci.yml",
                "steps:\n  - uses: actions/checkout@v4\n  - run: cargo test\n",
            )],
        );
        assert_eq!(o.result, Some(1.0));
    }

    #[test]
    fn ci_without_tests_is_partial() {
        let o = run(
            "ci.present",
            &[],
            &[(
                ".github/workflows/deploy.yml",
                "runs-on: ubuntu-latest\nsteps:\n  - uses: actions/checkout@v4\n",
            )],
        );
        assert_eq!(o.result, Some(0.5));
    }

    #[test]
    fn no_ci() {
        let o = run(
            "ci.present",
            &[],
            &[("src/main.rs", ""), (".github/workflowsx", "test")],
        );
        assert_eq!(o.result, Some(0.0));
    }
}
