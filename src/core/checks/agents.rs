//! `agents.instructions`: the repo tells agents how to work in it.

use super::{Evidence, Outcome};
use crate::core::criteria::Criterion;
use crate::core::snapshot::{File, Snapshot};

const FILES: &[&str] = &[
    "AGENTS.md",
    "CLAUDE.md",
    "GEMINI.md",
    ".cursorrules",
    ".windsurfrules",
    ".github/copilot-instructions.md",
];

/// Fewer meaningful lines than this reads as a stub.
const MIN_LINES: usize = 5;

fn meaningful_lines(f: &File) -> usize {
    f.text().lines().filter(|l| !l.trim().is_empty()).count()
}

pub fn instructions(s: &Snapshot, c: &Criterion) -> Outcome {
    let found: Vec<&File> = s
        .scoped(c)
        .filter(|f| FILES.contains(&f.path.as_str()) || f.path.starts_with(".cursor/rules/"))
        .collect();
    let best = found.iter().map(|f| meaningful_lines(f)).max();
    let evidence = found.iter().map(|f| Evidence::file(&f.path)).collect();
    match best {
        None => Outcome::absent("no agent instructions (AGENTS.md or CLAUDE.md)"),
        Some(0) => Outcome::absent("agent instructions are empty").with_evidence(evidence),
        Some(n) if n < MIN_LINES => Outcome::value(0.5)
            .with_evidence(evidence)
            .with_note("agent instructions look like a stub"),
        Some(_) => Outcome::present().with_evidence(evidence),
    }
}

#[cfg(test)]
mod tests {
    use crate::core::checks::testing::run;

    #[test]
    fn levels_of_instructions() {
        let full = "# Agents\n\n- build: cargo build\n- test: cargo test\n- lint: cargo clippy\n- style: rustfmt\n";
        assert_eq!(
            run("agents.instructions", &[], &[("AGENTS.md", full)]).result,
            Some(1.0)
        );
        assert_eq!(
            run("agents.instructions", &[], &[("CLAUDE.md", "be nice\n")]).result,
            Some(0.5)
        );
        assert_eq!(
            run("agents.instructions", &[], &[("AGENTS.md", "  \n")]).result,
            Some(0.0)
        );
        assert_eq!(
            run("agents.instructions", &[], &[("docs/AGENTS.md", full)]).result,
            Some(0.0)
        );
    }
}
