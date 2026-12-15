use regex::Regex;
use std::sync::LazyLock;

use super::{Evidence, Outcome};
use crate::core::criteria::Criterion;
use crate::core::snapshot::Snapshot;

fn cells(line: &str) -> Vec<&str> {
    let line = line.trim().trim_matches('|');
    let mut cells = Vec::new();
    let mut start = 0;
    let mut escaped = false;
    for (i, c) in line.char_indices() {
        if c == '|' && !escaped {
            cells.push(line[start..i].trim());
            start = i + 1;
        }
        escaped = c == '\\' && !escaped;
    }
    cells.push(line[start..].trim());
    cells
}

fn separator(line: &str, count: usize) -> bool {
    let columns = cells(line);
    columns.len() == count
        && columns.iter().all(|cell| {
            let dashes = cell.trim_matches(':');
            dashes.len() >= 3 && dashes.chars().all(|c| c == '-')
        })
}

pub fn anti_patterns(s: &Snapshot, _: &Criterion) -> Outcome {
    let Some(doc) = s.get("ARCHITECTURE.md") else {
        return Outcome::na();
    };
    let lines: Vec<_> = doc.text().lines().collect();
    let mut evidence = Vec::new();
    let mut total = 0;
    let mut unchecked = 0;
    let mut i = 0;
    let mut fence: Option<&str> = None;
    while i < lines.len() {
        let line = lines[i].trim();
        if line.starts_with("```") || line.starts_with("~~~") {
            let marker = &line[..3];
            if fence == Some(marker) {
                fence = None;
            } else if fence.is_none() {
                fence = Some(marker);
            }
            i += 1;
            continue;
        }
        let header = cells(line);
        let column = header
            .iter()
            .position(|c| c.eq_ignore_ascii_case("caught by"));
        if fence.is_none()
            && line.contains('|')
            && let Some(column) = column
            && i + 1 < lines.len()
            && separator(lines[i + 1], header.len())
        {
            i += 2;
            while i < lines.len() && lines[i].contains('|') {
                let row = cells(lines[i]);
                if row.len() != header.len() {
                    break;
                }
                total += 1;
                let caught = row[column].trim_matches(['`', '*', '_', ' ']);
                if caught.is_empty() || caught.eq_ignore_ascii_case("review") {
                    unchecked += 1;
                    evidence.push(Evidence::at(&doc.path, i + 1));
                }
                i += 1;
            }
            continue;
        }
        i += 1;
    }
    let out = Outcome::ratio(total - unchecked, total);
    if unchecked > 0 {
        out.with_evidence(evidence)
            .with_note("anti-pattern requires review")
    } else {
        out
    }
}

static REVIEW_HEADING: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)^#{1,6}\s+.*\b(?:code\s+)?review\b").unwrap());
static AI_ACTION: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^\s*-\s*uses:\s*['\x22]?[^\s]+(?:claude|copilot|codex|gemini|ai-review|ai-code-review)[^\s]*").unwrap()
});

fn review_section(text: &str) -> Option<String> {
    let mut section = String::new();
    let mut level = 0;
    let mut found = false;
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('#') {
            let depth = line.chars().take_while(|c| *c == '#').count();
            if level > 0 && depth <= level {
                level = 0;
            }
            if level == 0 && REVIEW_HEADING.is_match(line) {
                level = depth;
                found = true;
            }
        } else if level > 0 {
            section.push_str(line);
            section.push('\n');
        }
    }
    (found && !section.trim().is_empty()).then_some(section)
}

fn names_docs(text: &str) -> bool {
    let text = text.to_ascii_lowercase();
    ["architecture.md", "domain.md", "agents.md"]
        .iter()
        .any(|name| text.contains(name))
}

fn workflow_prompt(text: &str) -> Option<String> {
    let lines: Vec<_> = text.lines().collect();
    for (i, line) in lines.iter().enumerate() {
        if !AI_ACTION.is_match(line) {
            continue;
        }
        let indent = line.len() - line.trim_start().len();
        let step: Vec<_> = lines[i + 1..]
            .iter()
            .take_while(|line| {
                line.trim().is_empty() || line.len() - line.trim_start().len() > indent
            })
            .copied()
            .collect();
        for (j, line) in step.iter().enumerate() {
            let trimmed = line.trim_start();
            if let Some(value) = trimmed.strip_prefix("prompt:") {
                let prompt_indent = line.len() - trimmed.len();
                let mut prompt = value.to_string();
                for continuation in &step[j + 1..] {
                    if !continuation.trim().is_empty()
                        && continuation.len() - continuation.trim_start().len() <= prompt_indent
                    {
                        break;
                    }
                    prompt.push_str(continuation);
                    prompt.push('\n');
                }
                return Some(prompt);
            }
        }
    }
    None
}

pub fn instructions(s: &Snapshot, _: &Criterion) -> Outcome {
    let mut evidence = Vec::new();
    let mut named = false;
    for f in s.files() {
        let text = f.text();
        let instructions = if f.path == ".github/copilot-instructions.md" {
            review_section(text)
        } else if (f.path.starts_with(".claude/commands/") || f.path.starts_with(".claude/skills/"))
            && f.path.ends_with(".md")
            && (f.path.to_ascii_lowercase().contains("review")
                || text
                    .lines()
                    .any(|line| REVIEW_HEADING.is_match(line.trim())))
        {
            Some(text.to_string())
        } else if f.path.starts_with(".github/workflows/")
            && matches!(f.ext(), Some("yml" | "yaml"))
            && text.to_ascii_lowercase().contains("review")
        {
            workflow_prompt(text)
        } else {
            None
        };
        if let Some(instructions) = instructions.filter(|text| !text.trim().is_empty()) {
            named |= names_docs(&instructions);
            evidence.push(Evidence::file(&f.path));
        }
    }
    if evidence.is_empty() {
        Outcome::absent("no AI review instructions")
    } else {
        Outcome::value(if named { 1.0 } else { 0.5 }).with_evidence(evidence)
    }
}

#[cfg(test)]
mod tests {
    use crate::core::checks::testing::run;

    #[test]
    fn anti_pattern_tables_count_rows_and_report_lines() {
        let doc = "# Rules\n| Anti-pattern | Caught by |\n| --- | :---: |\n| IO | Tests |\n| Leaks | Review |\n| Drift | `review` |\n";
        let out = run(
            "docs.anti_patterns_checked",
            &[],
            &[("ARCHITECTURE.md", doc)],
        );
        assert_eq!(out.result, Some(1.0 / 3.0));
        assert_eq!(
            out.evidence
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>(),
            ["ARCHITECTURE.md:5", "ARCHITECTURE.md:6"]
        );
        assert_eq!(run("docs.anti_patterns_checked", &[], &[]).result, None);
        assert_eq!(
            run(
                "docs.anti_patterns_checked",
                &[],
                &[(
                    "ARCHITECTURE.md",
                    "```\n| X | Caught by |\n| --- | --- |\n| X | Review |\n```"
                )]
            )
            .result,
            None
        );
        assert_eq!(
            run(
                "docs.anti_patterns_checked",
                &[],
                &[(
                    "ARCHITECTURE.md",
                    "| X | Caught by |\n| --- | --- |\n| X | Tests |"
                )]
            )
            .result,
            Some(1.0)
        );
        assert_eq!(
            run(
                "docs.anti_patterns_checked",
                &[],
                &[(
                    "ARCHITECTURE.md",
                    "| X | Caught by |\n| --- | --- |\n| A \\| B | Review |"
                )]
            )
            .result,
            Some(0.0)
        );
    }

    #[test]
    fn review_instructions_need_review_and_document_references() {
        let check = |path, text| run("agents.review_instructions", &[], &[(path, text)]).result;
        assert_eq!(
            run("agents.review_instructions", &[], &[]).result,
            Some(0.0)
        );
        assert_eq!(
            check(
                ".github/copilot-instructions.md",
                "# General\nRead ARCHITECTURE.md"
            ),
            Some(0.0)
        );
        assert_eq!(
            check(
                ".github/copilot-instructions.md",
                "# Code review\nLook for bugs."
            ),
            Some(0.5)
        );
        assert_eq!(
            check(
                ".github/copilot-instructions.md",
                "# Code review\nCheck ARCHITECTURE.md."
            ),
            Some(1.0)
        );
        assert_eq!(
            check(".claude/commands/review.md", "Review against DOMAIN.md"),
            Some(1.0)
        );
        assert_eq!(
            check(".claude/skills/review/SKILL.md", "Review carefully"),
            Some(0.5)
        );
        assert_eq!(
            check(
                ".github/workflows/review.yml",
                "steps:\n  - uses: anthropics/claude-code-action@v1\n    with:\n      prompt: Review AGENTS.md"
            ),
            Some(1.0)
        );
        assert_eq!(
            check(
                ".github/workflows/test.yml",
                "steps:\n  - uses: actions/checkout@v4\n# review ARCHITECTURE.md"
            ),
            Some(0.0)
        );
        assert_eq!(
            check(
                ".github/workflows/review.yml",
                "steps:\n  - uses: anthropics/claude-code-action@v1\n    with:\n      prompt: Review carefully\n  - run: echo ARCHITECTURE.md"
            ),
            Some(0.5)
        );
        assert_eq!(
            check(
                ".github/copilot-instructions.md",
                "# Review\nInspect changes.\n# Other\nARCHITECTURE.md\n# Review\nRead DOMAIN.md"
            ),
            Some(1.0)
        );
    }
}
