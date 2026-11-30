//! `deps.lockfile`: the share of package ecosystems in use that have a
//! committed lockfile.

use super::{Evidence, Outcome};
use crate::core::criteria::Criterion;
use crate::core::snapshot::{File, Snapshot};

struct Ecosystem {
    name: &'static str,
    manifests: &'static [&'static str],
    locks: &'static [&'static str],
}

const ECOSYSTEMS: &[Ecosystem] = &[
    Ecosystem {
        name: "node",
        manifests: &["package.json"],
        locks: &[
            "package-lock.json",
            "npm-shrinkwrap.json",
            "yarn.lock",
            "pnpm-lock.yaml",
            "bun.lock",
            "bun.lockb",
        ],
    },
    Ecosystem {
        name: "rust",
        manifests: &["Cargo.toml"],
        locks: &["Cargo.lock"],
    },
    Ecosystem {
        name: "python",
        manifests: &["pyproject.toml", "Pipfile", "setup.py"],
        locks: &[
            "poetry.lock",
            "uv.lock",
            "Pipfile.lock",
            "pdm.lock",
            "pylock.toml",
            "requirements.txt",
        ],
    },
    Ecosystem {
        name: "go",
        manifests: &["go.mod"],
        locks: &["go.sum"],
    },
    Ecosystem {
        name: "ruby",
        manifests: &["Gemfile"],
        locks: &["Gemfile.lock"],
    },
    Ecosystem {
        name: "php",
        manifests: &["composer.json"],
        locks: &["composer.lock"],
    },
];

/// A go.mod without requirements needs no go.sum.
fn needs_lock(eco: &Ecosystem, manifest: &File) -> bool {
    eco.name != "go"
        || manifest
            .text()
            .lines()
            .any(|l| l.trim_start().starts_with("require"))
}

pub fn lockfile(s: &Snapshot, c: &Criterion) -> Outcome {
    let (mut used, mut locked) = (0, 0);
    let mut missing = Vec::new();
    let mut names = Vec::new();
    for eco in ECOSYSTEMS {
        let manifests: Vec<&File> = s
            .scoped(c)
            .filter(|f| eco.manifests.contains(&f.name()) && needs_lock(eco, f))
            .collect();
        if manifests.is_empty() {
            continue;
        }
        used += 1;
        if s.files().any(|f| eco.locks.contains(&f.name())) {
            locked += 1;
        } else {
            missing.extend(manifests.iter().map(|f| Evidence::file(&f.path)));
            names.push(eco.name);
        }
    }
    let out = Outcome::ratio(locked, used).with_evidence(missing);
    if names.is_empty() {
        out
    } else {
        out.with_note(format!("no lockfile for {}", names.join(", ")))
    }
}

#[cfg(test)]
mod tests {
    use crate::core::checks::testing::run;

    #[test]
    fn share_of_ecosystems_locked() {
        let o = run(
            "deps.lockfile",
            &[],
            &[
                ("Cargo.toml", "[package]"),
                ("Cargo.lock", ""),
                ("web/package.json", "{}"),
                ("go.mod", "module x\n"),
            ],
        );
        assert_eq!(o.result, Some(0.5));
        assert_eq!(o.note.as_deref(), Some("no lockfile for node"));
    }

    #[test]
    fn no_manifests_is_na() {
        assert_eq!(run("deps.lockfile", &[], &[("main.sh", "")]).result, None);
    }

    #[test]
    fn go_requires_need_sum() {
        assert_eq!(
            run(
                "deps.lockfile",
                &[],
                &[("go.mod", "module x\nrequire y v1\n")]
            )
            .result,
            Some(0.0)
        );
        assert_eq!(
            run(
                "deps.lockfile",
                &[],
                &[("go.mod", "module x\nrequire y v1\n"), ("go.sum", "")]
            )
            .result,
            Some(1.0)
        );
    }
}
