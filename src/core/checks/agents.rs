//! Checks on the agent harness: the instructions, config and ownership that
//! shape how coding agents work in the repo.
//!
//! - `agents.instructions`: root instructions that name the verify command.
//! - `agents.guardrails`: committed harness config that limits what an agent
//!   may do (Claude Code permissions, hooks or sandbox, or a Codex sandbox).
//! - `agents.worktree`: agents are made to work in an isolated worktree (1.0),
//!   or are only configured or told to (0.5).
//! - `agents.duplication`: the share of instruction files that copy another
//!   one instead of pointing at it (use with `SHOULD NOT`).
//! - `agents.rules_owned`: the share of agent rule files that CODEOWNERS
//!   assigns to an owner, so agents cannot change their own rules unreviewed.

use std::collections::BTreeSet;
use std::sync::LazyLock;

use globset::{GlobBuilder, GlobMatcher};
use regex::Regex;
use serde_json::Value;

use super::tasks::verify_targets;
use super::{Evidence, Outcome};
use crate::core::criteria::Criterion;
use crate::core::snapshot::{File, Snapshot};

const ROOT_INSTRUCTIONS: &[&str] = &[
    "AGENTS.md",
    "CLAUDE.md",
    "GEMINI.md",
    ".cursorrules",
    ".windsurfrules",
    ".clinerules",
    ".github/copilot-instructions.md",
];

const INSTRUCTION_DIRS: &[&str] = &[".cursor/rules", ".github/instructions", ".windsurf/rules"];

/// Directories that hold agent rules and harness config.
const RULE_DIRS: &[&str] = &[
    ".claude",
    ".codex",
    ".cursor",
    ".windsurf",
    ".github/instructions",
];

/// Directories under `RULE_DIRS` that hold an agent's working notes, such as
/// plans, rather than rules.
const NOTE_DIRS: &[&str] = &[".claude/plans", ".cursor/plans"];

const CODEOWNERS: &[&str] = &[
    ".github/CODEOWNERS",
    "CODEOWNERS",
    "docs/CODEOWNERS",
    ".gitlab/CODEOWNERS",
];

/// Fewer meaningful lines than this reads as a stub.
const MIN_LINES: usize = 5;

/// Lines shorter than this are too generic to count as copied.
const MIN_COPY_LINE: usize = 20;

/// A file with at least this share of its lines in another file is a copy.
const COPY_SHARE: f64 = 0.5;

fn is_instruction_file(f: &File) -> bool {
    ROOT_INSTRUCTIONS.contains(&f.path.as_str())
        || INSTRUCTION_DIRS
            .iter()
            .any(|d| f.path.starts_with(&format!("{d}/")))
}

fn meaningful_lines(f: &File) -> usize {
    f.text().lines().filter(|l| !l.trim().is_empty()).count()
}

static CODE_SPAN: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"`([^`\n]+)`").unwrap());

/// Inline code spans and fenced code lines.
fn code_text(text: &str) -> String {
    let mut out = String::new();
    let mut fenced = false;
    for line in text.lines() {
        if line.trim_start().starts_with("```") {
            fenced = !fenced;
            continue;
        }
        if fenced {
            out.push_str(line);
            out.push('\n');
        } else {
            for m in CODE_SPAN.captures_iter(line) {
                out.push_str(&m[1]);
                out.push('\n');
            }
        }
    }
    out
}

pub fn instructions(s: &Snapshot, c: &Criterion) -> Outcome {
    let found: Vec<&File> = s
        .scoped(c)
        .filter(|f| ROOT_INSTRUCTIONS.contains(&f.path.as_str()))
        .collect();
    let evidence: Vec<Evidence> = found.iter().map(|f| Evidence::file(&f.path)).collect();
    let best = found.iter().map(|f| meaningful_lines(f)).max();
    match best {
        None => return Outcome::absent("no agent instructions (AGENTS.md or CLAUDE.md)"),
        Some(0) => return Outcome::absent("agent instructions are empty").with_evidence(evidence),
        Some(n) if n < MIN_LINES => {
            return Outcome::value(0.25)
                .with_evidence(evidence)
                .with_note("agent instructions look like a stub");
        }
        Some(_) => {}
    }
    let names: BTreeSet<String> = verify_targets(s).into_iter().map(|t| t.name).collect();
    let names_verify = found.iter().any(|f| {
        let code = code_text(f.text());
        names.iter().any(|n| {
            Regex::new(&format!(r"\b{}\b", regex::escape(n))).is_ok_and(|re| re.is_match(&code))
        })
    });
    if names_verify {
        Outcome::present().with_evidence(evidence)
    } else {
        Outcome::value(0.5)
            .with_evidence(evidence)
            .with_note("agent instructions don't name the verify command")
    }
}

fn json(f: &File) -> Option<Value> {
    serde_json::from_str(f.text()).ok()
}

fn non_empty(v: Option<&Value>) -> bool {
    v.and_then(Value::as_array).is_some_and(|a| !a.is_empty())
}

/// Plugins defined in the repo that ship hooks, by name, with their root.
fn hooked_plugins(s: &Snapshot) -> Vec<(String, String)> {
    s.files()
        .filter(|f| f.path.ends_with(".claude-plugin/plugin.json"))
        .filter_map(|f| {
            let root = f
                .path
                .trim_end_matches(".claude-plugin/plugin.json")
                .trim_end_matches('/');
            let hooks = if root.is_empty() {
                "hooks/hooks.json".to_string()
            } else {
                format!("{root}/hooks/hooks.json")
            };
            let name = json(f)?.get("name")?.as_str()?.to_string();
            s.exists(&hooks).then(|| (name, root.to_string()))
        })
        .collect()
}

fn enabled_plugins(settings: &Value) -> Vec<String> {
    settings
        .get("enabledPlugins")
        .and_then(Value::as_object)
        .map(|o| {
            o.iter()
                .filter(|(_, on)| on.as_bool() == Some(true))
                .map(|(k, _)| k.split('@').next().unwrap_or(k).to_string())
                .collect()
        })
        .unwrap_or_default()
}

/// Why Claude Code settings limit the agent, or `Err` with why they don't.
fn claude_limits(settings: &Value, plugins: &[(String, String)]) -> Result<(), &'static str> {
    let perms = settings.get("permissions");
    if perms
        .and_then(|p| p.get("defaultMode"))
        .and_then(Value::as_str)
        == Some("bypassPermissions")
    {
        return Err("Claude Code settings bypass permissions");
    }
    let rules =
        non_empty(perms.and_then(|p| p.get("deny"))) || non_empty(perms.and_then(|p| p.get("ask")));
    let hooks = non_empty(settings.get("hooks").and_then(|h| h.get("PreToolUse")));
    let sandbox = settings
        .get("sandbox")
        .and_then(|s| s.get("enabled"))
        .and_then(Value::as_bool)
        == Some(true);
    let plugin = enabled_plugins(settings)
        .iter()
        .any(|p| plugins.iter().any(|(name, _)| name == p));
    if rules || hooks || sandbox || plugin {
        Ok(())
    } else {
        Err("harness config does not limit destructive actions")
    }
}

fn codex_limits(f: &File) -> Result<(), &'static str> {
    let Ok(cfg) = f.text().parse::<toml::Table>() else {
        return Err("harness config does not limit destructive actions");
    };
    match cfg.get("sandbox_mode").and_then(|v| v.as_str()) {
        Some("read-only" | "workspace-write") => Ok(()),
        Some("danger-full-access") => Err("Codex sandbox is danger-full-access"),
        _ => Err("harness config does not limit destructive actions"),
    }
}

pub fn guardrails(s: &Snapshot, c: &Criterion) -> Outcome {
    let plugins = hooked_plugins(s);
    let mut limited = Vec::new();
    let mut failure = None;
    for f in s.scoped(c) {
        let verdict = match f.path.as_str() {
            ".claude/settings.json" => match json(f) {
                Some(v) => claude_limits(&v, &plugins),
                None => Err("harness config does not limit destructive actions"),
            },
            ".codex/config.toml" => codex_limits(f),
            _ => continue,
        };
        match verdict {
            Ok(()) => limited.push(Evidence::file(&f.path)),
            Err(why) => failure = failure.or(Some((why, Evidence::file(&f.path)))),
        }
    }
    match (limited.is_empty(), failure) {
        (false, _) => Outcome::present().with_evidence(limited),
        (true, Some((why, at))) => Outcome::absent(why).with_evidence(vec![at]),
        (true, None) => {
            Outcome::absent("no committed agent harness config (e.g. .claude/settings.json)")
        }
    }
}

static ISOLATION: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?m)^isolation:\s*worktree\s*$").unwrap());
static WORKTREE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)worktree").unwrap());

pub fn worktree(s: &Snapshot, c: &Criterion) -> Outcome {
    let plugin_roots: Vec<String> = hooked_plugins(s)
        .into_iter()
        .map(|(_, root)| root)
        .collect();
    let in_plugin = |f: &File| {
        plugin_roots
            .iter()
            .any(|r| r.is_empty() || f.path.starts_with(&format!("{r}/")))
    };
    let settings = s.get(".claude/settings.json").and_then(json);
    let hook_commands = settings
        .as_ref()
        .and_then(|v| v.get("hooks"))
        .map(|h| h.to_string())
        .unwrap_or_default();

    let enforced: Vec<Evidence> = s
        .scoped(c)
        .filter(|f| {
            let agent = f.path.starts_with(".claude/agents/") && ISOLATION.is_match(f.text());
            let hook = (f.path.starts_with(".claude/hooks/") || in_plugin(f))
                && WORKTREE.is_match(f.text());
            let settings_hook =
                f.path == ".claude/settings.json" && WORKTREE.is_match(&hook_commands);
            agent || hook || settings_hook
        })
        .map(|f| Evidence::file(&f.path))
        .collect();
    if !enforced.is_empty() {
        return Outcome::present().with_evidence(enforced);
    }
    let configured = settings
        .as_ref()
        .is_some_and(|v| v.get("worktree").is_some());
    let advised: Vec<Evidence> = s
        .scoped(c)
        .filter(|f| {
            (f.path == ".claude/settings.json" && configured)
                || (is_instruction_file(f) && WORKTREE.is_match(f.text()))
        })
        .map(|f| Evidence::file(&f.path))
        .collect();
    if advised.is_empty() {
        return Outcome::absent("agents are not isolated in worktrees");
    }
    Outcome::value(0.5)
        .with_evidence(advised)
        .with_note("worktrees are configured or advised but not enforced")
}

fn normalized_lines(f: &File) -> BTreeSet<String> {
    f.text()
        .lines()
        .map(|l| {
            l.split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
                .to_lowercase()
        })
        .filter(|l| l.len() >= MIN_COPY_LINE)
        .collect()
}

pub fn duplication(s: &Snapshot, c: &Criterion) -> Outcome {
    let files: Vec<(&File, BTreeSet<String>)> = s
        .scoped(c)
        .filter(|f| is_instruction_file(f))
        .map(|f| (f, normalized_lines(f)))
        .collect();
    if files.len() < 2 {
        return Outcome::na();
    }
    let copies: Vec<Evidence> = files
        .iter()
        .enumerate()
        .filter(|(i, (_, lines))| {
            let elsewhere = lines
                .iter()
                .filter(|l| {
                    files
                        .iter()
                        .enumerate()
                        .any(|(j, (_, other))| j != *i && other.contains(*l))
                })
                .count();
            lines.len() >= 3 && elsewhere as f64 >= COPY_SHARE * lines.len() as f64
        })
        .map(|(_, (f, _))| Evidence::file(&f.path))
        .collect();
    let out = Outcome::ratio(copies.len(), files.len());
    if copies.is_empty() {
        out
    } else {
        out.with_evidence(copies)
            .with_note("instruction files copy each other instead of pointing at one source")
    }
}

/// One CODEOWNERS rule: a gitignore-style pattern and whether it names owners.
struct OwnerRule {
    matcher: GlobMatcher,
    dir_only: bool,
    owned: bool,
}

impl OwnerRule {
    fn parse(line: &str) -> Option<OwnerRule> {
        let line = line.split('#').next().unwrap_or("").trim();
        let mut parts = line.split_whitespace();
        let pattern = parts.next()?;
        let owned = parts.next().is_some();
        let dir_only = pattern.ends_with('/');
        let p = pattern.trim_end_matches('/');
        let anchored = p.starts_with('/') || p.trim_start_matches('/').contains('/');
        let p = p.trim_start_matches('/');
        let glob = if anchored {
            p.to_string()
        } else {
            format!("**/{p}")
        };
        let matcher = GlobBuilder::new(&glob)
            .literal_separator(true)
            .build()
            .ok()?
            .compile_matcher();
        Some(OwnerRule {
            matcher,
            dir_only,
            owned,
        })
    }

    /// Whether the rule covers `path`, directly or through a parent directory.
    fn matches(&self, path: &str) -> bool {
        let parents = path.match_indices('/').map(|(i, _)| &path[..i]);
        let mut candidates: Vec<&str> = parents.collect();
        if !self.dir_only {
            candidates.push(path);
        }
        candidates.into_iter().any(|p| self.matcher.is_match(p))
    }
}

fn is_rule_file(f: &File) -> bool {
    (is_instruction_file(f)
        || RULE_DIRS
            .iter()
            .any(|d| f.path.starts_with(&format!("{d}/"))))
        && f.name() != "settings.local.json"
        && !NOTE_DIRS
            .iter()
            .any(|d| f.path.starts_with(&format!("{d}/")))
}

pub fn rules_owned(s: &Snapshot, c: &Criterion) -> Outcome {
    let rules: Vec<&File> = s.scoped(c).filter(|f| is_rule_file(f)).collect();
    if rules.is_empty() {
        return Outcome::na();
    }
    let Some(owners) = CODEOWNERS.iter().find_map(|p| s.get(p)) else {
        return Outcome::absent("no CODEOWNERS file");
    };
    let owner_rules: Vec<OwnerRule> = owners.text().lines().filter_map(OwnerRule::parse).collect();
    let unowned: Vec<Evidence> = rules
        .iter()
        .filter(|f| {
            !owner_rules
                .iter()
                .rev()
                .find(|r| r.matches(&f.path))
                .is_some_and(|r| r.owned)
        })
        .map(|f| Evidence::file(&f.path))
        .collect();
    let out = Outcome::ratio(rules.len() - unowned.len(), rules.len());
    if unowned.is_empty() {
        out.with_evidence(vec![Evidence::file(&owners.path)])
    } else {
        out.with_evidence(unowned)
            .with_note("agent rules without a code owner")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::checks::testing::run;

    const FULL: &str = "# Agents\n\n- Verify: `make verify`\n- Test: `make test`\n- Lint: `cargo clippy`\n- Style: rustfmt\n";
    const MAKEFILE: &str = "verify:\n\tcargo clippy\n\tcargo test\n";

    #[test]
    fn instructions_name_the_verify_command() {
        let i = |files: &[(&str, &str)]| run("agents.instructions", &[], files).result;
        assert_eq!(i(&[("AGENTS.md", FULL), ("Makefile", MAKEFILE)]), Some(1.0));
        assert_eq!(i(&[("AGENTS.md", FULL)]), Some(0.5));
        let prose = "# Agents\n\nRun verify before you hand over.\n- a\n- b\n- c\n";
        assert_eq!(
            i(&[("AGENTS.md", prose), ("Makefile", MAKEFILE)]),
            Some(0.5)
        );
        assert_eq!(i(&[("CLAUDE.md", "be nice\n")]), Some(0.25));
        assert_eq!(i(&[("AGENTS.md", "  \n")]), Some(0.0));
        assert_eq!(i(&[("docs/AGENTS.md", FULL)]), Some(0.0));
    }

    #[test]
    fn guardrails_from_claude_and_codex_config() {
        let g = |files: &[(&str, &str)]| run("agents.guardrails", &[], files);
        let deny = r#"{"permissions":{"deny":["Bash(git push --force:*)"]}}"#;
        assert_eq!(g(&[(".claude/settings.json", deny)]).result, Some(1.0));
        let hook = r#"{"hooks":{"PreToolUse":[{"matcher":"Bash","hooks":[]}]}}"#;
        assert_eq!(g(&[(".claude/settings.json", hook)]).result, Some(1.0));
        let plugin = r#"{"enabledPlugins":{"guard@app":true}}"#;
        let files = [
            (".claude/settings.json", plugin),
            (
                "tools/guard/.claude-plugin/plugin.json",
                r#"{"name":"guard"}"#,
            ),
            ("tools/guard/hooks/hooks.json", "{}"),
        ];
        assert_eq!(g(&files).result, Some(1.0));
        assert_eq!(g(&files[..2]).result, Some(0.0));
        let bypass = r#"{"permissions":{"deny":["x"],"defaultMode":"bypassPermissions"}}"#;
        let o = g(&[(".claude/settings.json", bypass)]);
        assert_eq!(o.result, Some(0.0));
        assert_eq!(
            o.note.as_deref(),
            Some("Claude Code settings bypass permissions")
        );
        assert_eq!(
            g(&[(".codex/config.toml", "sandbox_mode = \"workspace-write\"\n")]).result,
            Some(1.0)
        );
        assert_eq!(
            g(&[(
                ".codex/config.toml",
                "sandbox_mode = \"danger-full-access\"\n"
            )])
            .result,
            Some(0.0)
        );
        assert_eq!(
            g(&[(".claude/settings.local.json", deny)]).result,
            Some(0.0)
        );
    }

    #[test]
    fn worktree_isolation() {
        let w = |files: &[(&str, &str)]| run("agents.worktree", &[], files).result;
        assert_eq!(
            w(&[(
                ".claude/agents/dev.md",
                "---\nname: dev\nisolation: worktree\n---\n"
            )]),
            Some(1.0)
        );
        assert_eq!(
            w(&[
                (
                    ".claude/settings.json",
                    r#"{"enabledPlugins":{"guard@x":true}}"#
                ),
                (
                    "tools/guard/.claude-plugin/plugin.json",
                    r#"{"name":"guard"}"#
                ),
                ("tools/guard/hooks/hooks.json", "{}"),
                (
                    "tools/guard/guard.ts",
                    "export const ENTER = 'Call EnterWorktree first';\n"
                ),
            ]),
            Some(1.0)
        );
        let hook = r#"{"hooks":{"PreToolUse":[{"hooks":[{"command":"./require-worktree.sh"}]}]}}"#;
        assert_eq!(w(&[(".claude/settings.json", hook)]), Some(1.0));
        assert_eq!(
            w(&[(
                ".claude/settings.json",
                r#"{"worktree":{"baseRef":"fresh"}}"#
            )]),
            Some(0.5)
        );
        assert_eq!(
            w(&[("AGENTS.md", "Make every change in a worktree.\n")]),
            Some(0.5)
        );
        assert_eq!(w(&[("AGENTS.md", "Be careful.\n")]), Some(0.0));
    }

    #[test]
    fn duplicated_instructions() {
        let body = "Run make verify before every hand-over.\nKeep the core free of any I/O at all.\nNever commit secrets or .env files here.\n";
        let d = |files: &[(&str, &str)]| run("agents.duplication", &[], files);
        let o = d(&[("AGENTS.md", body), ("CLAUDE.md", body)]);
        assert_eq!(o.result, Some(1.0));
        let o = d(&[("AGENTS.md", body), ("CLAUDE.md", "@AGENTS.md\n")]);
        assert_eq!(o.result, Some(0.0));
        assert_eq!(d(&[("AGENTS.md", body)]).result, None);
    }

    #[test]
    fn codeowners_rules() {
        let r = |pattern: &str| OwnerRule::parse(pattern).unwrap();
        assert!(r("* @a").matches(".claude/settings.json"));
        assert!(r("/.claude/ @a").matches(".claude/rules/x.md"));
        assert!(!r("/.claude/ @a").matches("x/.claude/rules/x.md"));
        assert!(r("CLAUDE.md @a").matches("app/CLAUDE.md"));
        assert!(r("/AGENTS.md @a").matches("AGENTS.md"));
        assert!(r(".claude @a").matches(".claude/agents/x.md"));
        assert!(r("/.claude/rules/*.md @a").matches(".claude/rules/x.md"));
        assert!(!r("/.claude/rules/*.md @a").matches(".claude/rules/deep/x.md"));
        assert!(OwnerRule::parse("# comment").is_none());
        assert!(!r("/AGENTS.md").owned);
    }

    #[test]
    fn rules_owned_share() {
        let o = |owners: &str| {
            run(
                "agents.rules_owned",
                &[],
                &[
                    ("AGENTS.md", "x"),
                    (".claude/settings.json", "{}"),
                    (".claude/settings.local.json", "{}"),
                    (".claude/plans/ship.md", "x"),
                    (".cursor/plans/ship.md", "x"),
                    (".github/CODEOWNERS", owners),
                ],
            )
        };
        assert_eq!(o("/AGENTS.md /.claude/ @a\n").result, Some(0.5));
        assert_eq!(o("/AGENTS.md @a\n/.claude/ @a\n").result, Some(1.0));
        assert_eq!(o("* @a\n/AGENTS.md\n").result, Some(0.5));
        assert_eq!(
            run("agents.rules_owned", &[], &[("AGENTS.md", "x")]).result,
            Some(0.0)
        );
        assert_eq!(
            run("agents.rules_owned", &[], &[("README.md", "x")]).result,
            None
        );
    }

    #[test]
    fn verify_command_in_a_fenced_block_counts() {
        let fenced = "# Agents\n\nBefore you hand over:\n\n```sh\nmake verify\n```\n\n- a\n";
        let o = run(
            "agents.instructions",
            &[],
            &[("AGENTS.md", fenced), ("Makefile", MAKEFILE)],
        );
        assert_eq!(o.result, Some(1.0));
    }

    #[test]
    fn empty_rules_and_unknown_sandboxes_do_not_count() {
        let g = |text: &str| run("agents.guardrails", &[], &[(".claude/settings.json", text)]);
        assert_eq!(g(r#"{"permissions":{"deny":[]}}"#).result, Some(0.0));
        assert_eq!(g(r#"{"hooks":{"PreToolUse":{}}}"#).result, Some(0.0));
        assert_eq!(g(r#"{"sandbox":{"enabled":true}}"#).result, Some(1.0));
        let o = run(
            "agents.guardrails",
            &[],
            &[(
                ".codex/config.toml",
                "sandbox_mode = \"danger-full-access\"\n",
            )],
        );
        assert_eq!(
            o.note.as_deref(),
            Some("Codex sandbox is danger-full-access")
        );
        let o = run(
            "agents.guardrails",
            &[],
            &[(".codex/config.toml", "model = \"x\"\n")],
        );
        assert_eq!(
            o.note.as_deref(),
            Some("harness config does not limit destructive actions")
        );
    }

    #[test]
    fn worktree_markers_outside_harness_files_do_not_count() {
        let w = |files: &[(&str, &str)]| run("agents.worktree", &[], files).result;
        assert_eq!(w(&[("docs/agents.md", "isolation: worktree\n")]), Some(0.0));
        assert_eq!(
            w(&[(
                ".claude/agents/dev.md",
                "---\nname: dev\n---\nUse a worktree.\n"
            )]),
            Some(0.0)
        );
        assert_eq!(w(&[(".claude/settings.json", "{}")]), Some(0.0));
        assert_eq!(w(&[(".claude/hooks/guard.sh", "exit 0\n")]), Some(0.0));
        assert_eq!(
            w(&[(".claude/hooks/guard.sh", "git worktree list\n")]),
            Some(1.0)
        );
    }

    #[test]
    fn partial_overlap_is_not_a_copy() {
        let a = "Run make verify before every hand-over.\nKeep the core free of any I/O at all.\nNever commit secrets or .env files here.\nPrefer small pure functions in the core.\n";
        let b = "Run make verify before every hand-over.\nClaude-specific: use the wren agent here.\nAsk before you run any AWS command at all.\n";
        let o = run(
            "agents.duplication",
            &[],
            &[("AGENTS.md", a), ("CLAUDE.md", b)],
        );
        assert_eq!(o.result, Some(0.0));
    }

    #[test]
    fn codeowners_anchoring_and_directories() {
        let r = |pattern: &str| OwnerRule::parse(pattern).unwrap();
        assert!(r("docs/x.md @a").matches("docs/x.md"));
        assert!(!r("docs/x.md @a").matches("sub/docs/x.md"));
        assert!(!r("/AGENTS.md/ @a").matches("AGENTS.md"));
        assert!(r("/AGENTS.md/ @a").matches("AGENTS.md/x.md"));
        assert!(!r("*/ @a").matches("AGENTS.md"));
        assert!(r("*/ @a").matches(".claude/settings.json"));
    }
}
