//! `tasks.runner`: a single, discoverable command builds and tests the repo.

use super::{Evidence, Outcome};
use crate::core::criteria::Criterion;
use crate::core::snapshot::{File, Snapshot};

/// Root files that give agents one obvious entry point.
const RUNNERS: &[&str] = &[
    "Makefile",
    "makefile",
    "GNUmakefile",
    "justfile",
    "Justfile",
    ".justfile",
    "Taskfile.yml",
    "Taskfile.yaml",
    "Cargo.toml",
    "go.mod",
    "tox.ini",
    "noxfile.py",
    "build.gradle",
    "build.gradle.kts",
    "pom.xml",
    "mix.exs",
    "Rakefile",
];

/// npm's placeholder for a project without tests.
const NPM_PLACEHOLDER: &str = "no test specified";

/// package.json script names that conventionally build/test the whole repo.
const NPM_SCRIPTS: &[&str] = &["test", "check", "verify", "ci", "validate"];

fn is_check_script(name: &str) -> bool {
    NPM_SCRIPTS.contains(&name) || name.starts_with("test:")
}

fn npm_has_check_script(f: &File) -> bool {
    let Ok(v) = serde_json::from_str::<serde_json::Value>(f.text()) else {
        return false;
    };
    let Some(scripts) = v.get("scripts").and_then(|s| s.as_object()) else {
        return false;
    };
    scripts.iter().any(|(name, cmd)| {
        is_check_script(name) && cmd.as_str().is_some_and(|c| !c.contains(NPM_PLACEHOLDER))
    })
}

fn is_runner(f: &File) -> bool {
    if !f.is_root() {
        return false;
    }
    match f.name() {
        "package.json" => npm_has_check_script(f),
        "deno.json" | "deno.jsonc" => f.text().contains("\"tasks\""),
        "pyproject.toml" => [
            "[tool.pytest",
            "[tool.hatch.envs",
            "[tool.poe",
            "[tool.pdm.scripts",
        ]
        .iter()
        .any(|t| f.text().contains(t)),
        name => RUNNERS.contains(&name),
    }
}

pub fn runner(s: &Snapshot, c: &Criterion) -> Outcome {
    let found: Vec<Evidence> = s
        .scoped(c)
        .filter(|f| is_runner(f))
        .map(|f| Evidence::file(&f.path))
        .collect();
    if found.is_empty() {
        return Outcome::absent("no task runner or test command found");
    }
    Outcome::present().with_evidence(found)
}

#[cfg(test)]
mod tests {
    use crate::core::checks::testing::run;

    #[test]
    fn runners() {
        assert_eq!(
            run("tasks.runner", &[], &[("Makefile", "test:\n")]).result,
            Some(1.0)
        );
        assert_eq!(
            run(
                "tasks.runner",
                &[],
                &[("package.json", r#"{"scripts":{"test":"vitest"}}"#)]
            )
            .result,
            Some(1.0)
        );
        let placeholder = r#"{"scripts":{"test":"echo \"Error: no test specified\" && exit 1"}}"#;
        assert_eq!(
            run("tasks.runner", &[], &[("package.json", placeholder)]).result,
            Some(0.0)
        );
        let verify = r#"{"scripts":{"fmt":"biome check","verify":"bun fmt && bun test:unit"}}"#;
        assert_eq!(
            run("tasks.runner", &[], &[("package.json", verify)]).result,
            Some(1.0)
        );
        let unrelated = r#"{"scripts":{"fmt":"biome check","dev":"vite"}}"#;
        assert_eq!(
            run("tasks.runner", &[], &[("package.json", unrelated)]).result,
            Some(0.0)
        );
        assert_eq!(
            run("tasks.runner", &[], &[("sub/Makefile", "")]).result,
            Some(0.0)
        );
    }
}
