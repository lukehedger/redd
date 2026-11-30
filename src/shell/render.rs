//! Renders a report as text or JSON (SPEC §6).

use serde::Serialize;

use crate::core::{Item, Report, Tier};

/// JSON schema version. Breaking changes MUST bump the major version.
pub const SCHEMA_VERSION: &str = "1.0.0";

struct Paint {
    on: bool,
}

impl Paint {
    fn wrap(&self, code: &str, s: &str) -> String {
        if self.on {
            format!("\x1b[{code}m{s}\x1b[0m")
        } else {
            s.to_string()
        }
    }
    fn bold(&self, s: &str) -> String {
        self.wrap("1", s)
    }
    fn dim(&self, s: &str) -> String {
        self.wrap("2", s)
    }
    fn red(&self, s: &str) -> String {
        self.wrap("31", s)
    }
    fn green(&self, s: &str) -> String {
        self.wrap("32", s)
    }
    fn yellow(&self, s: &str) -> String {
        self.wrap("33", s)
    }
    fn tier(&self, t: Tier, s: &str) -> String {
        match t {
            Tier::LifesAShip => self.wrap("1;32", s),
            Tier::ReviewMeMore => self.wrap("1;33", s),
            Tier::WhoNeedsTests => self.wrap("1;31", s),
        }
    }
}

fn summary(item: &Item) -> String {
    let first = item.evidence.first().map(|e| e.to_string());
    let more = match item.evidence.len() {
        0 | 1 => String::new(),
        n => format!(" (+{} more)", n - 1),
    };
    match (&item.note, first) {
        (Some(n), Some(e)) => format!("{n}: {e}{more}"),
        (Some(n), None) => n.clone(),
        (None, Some(e)) => format!("{e}{more}"),
        (None, None) => String::new(),
    }
}

fn result_cell(item: &Item) -> String {
    item.result
        .map_or_else(|| "n/a".to_string(), |r| format!("{r:.2}"))
}

pub fn text(report: &Report, shown_path: &str, explain: bool, color: bool) -> String {
    let p = Paint { on: color };
    let mut out = String::new();
    let score = &report.score;
    let headline = format!("{}%  {}", score.value, score.tier.name());
    out.push_str(&format!(
        "redd {shown_path}\n\n  {}\n\n",
        p.tier(score.tier, &headline)
    ));

    let items = report.sorted();
    let lw = items
        .iter()
        .map(|i| i.criterion.level.as_str().len())
        .max()
        .unwrap_or(0)
        + 2;
    let iw = items
        .iter()
        .map(|i| i.criterion.id.len())
        .max()
        .unwrap_or(0)
        + 2;
    for item in &items {
        let c = item.criterion;
        let mark = if item.passed() {
            p.green("✓")
        } else if item.failed() && c.level.is_must() {
            p.red("✗")
        } else if item.failed() {
            p.yellow("✗")
        } else {
            p.dim("–")
        };
        let level = format!("{:<lw$}", c.level.as_str());
        let row = format!("{level}{:<iw$}{:>4}", c.id, result_cell(item));
        let row = if item.result.is_none() {
            p.dim(&row)
        } else {
            row
        };
        let detail = if item.failed() {
            summary(item)
        } else {
            String::new()
        };
        let line = if detail.is_empty() {
            format!("  {mark} {row}")
        } else {
            format!("  {mark} {row}  {detail}")
        };
        out.push_str(line.trim_end());
        out.push('\n');
        if explain {
            let pad = "      ";
            out.push_str(&format!("{pad}{}\n", p.bold(&c.title)));
            // A failing row already shows its note.
            if let Some(n) = item.note.as_ref().filter(|_| !item.failed()) {
                out.push_str(&format!("{pad}{n}\n"));
            }
            for e in &item.evidence {
                out.push_str(&format!("{pad}{} {e}\n", p.dim("·")));
            }
            if !c.fix.is_empty() {
                out.push_str(&format!("{pad}{} {}\n", p.dim("fix:"), c.fix));
            }
            out.push('\n');
        }
    }
    if !explain {
        out.push('\n');
    }

    if let Some(cap) = score.cap {
        out.push_str(&format!(
            "  Score capped at {}: {}.\n",
            cap.at,
            cap.reason()
        ));
    }
    let fixes = report.top_fixes();
    if !fixes.is_empty() {
        out.push_str("  Top fixes by score gain:\n");
        for (n, item) in fixes.iter().enumerate() {
            out.push_str(&format!(
                "    {}. {}  {}\n",
                n + 1,
                item.criterion.id,
                p.green(&format!("(+{})", item.gain))
            ));
        }
    }
    if items.iter().all(|i| !i.failed()) {
        out.push_str("  All applicable criteria pass.\n");
    }
    out
}

#[derive(Serialize)]
struct JsonReport<'a> {
    version: &'static str,
    path: &'a str,
    score: u32,
    tier: &'static str,
    capped: Option<JsonCap>,
    criteria: Vec<JsonItem<'a>>,
    top_fixes: Vec<JsonFix<'a>>,
}

#[derive(Serialize)]
struct JsonCap {
    at: u32,
    reason: String,
}

#[derive(Serialize)]
struct JsonItem<'a> {
    id: &'a str,
    level: &'static str,
    title: &'a str,
    result: Option<f64>,
    evidence: Vec<String>,
    note: Option<&'a str>,
    fix: &'a str,
}

#[derive(Serialize)]
struct JsonFix<'a> {
    id: &'a str,
    gain: u32,
}

pub fn json(report: &Report, abs_path: &str) -> String {
    let doc = JsonReport {
        version: SCHEMA_VERSION,
        path: abs_path,
        score: report.score.value,
        tier: report.score.tier.slug(),
        capped: report.score.cap.map(|c| JsonCap {
            at: c.at,
            reason: c.reason(),
        }),
        criteria: report
            .items
            .iter()
            .map(|i| JsonItem {
                id: &i.criterion.id,
                level: i.criterion.level.as_str(),
                title: &i.criterion.title,
                result: i.result,
                evidence: i.evidence.iter().map(|e| e.to_string()).collect(),
                note: i.note.as_deref(),
                fix: &i.criterion.fix,
            })
            .collect(),
        top_fixes: report
            .top_fixes()
            .iter()
            .map(|i| JsonFix {
                id: &i.criterion.id,
                gain: i.gain,
            })
            .collect(),
    };
    let mut s = serde_json::to_string_pretty(&doc).expect("report serialises");
    s.push('\n');
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::{Snapshot, criteria::parse, evaluate};

    const SET: &str = r#"
[[criterion]]
id = "arch.functional-core"
level = "MUST"
title = "Functional core"
check = "arch.functional_core"
fix = "Move I/O out."

[[criterion]]
id = "docs.readme"
level = "SHOULD"
title = "README"
check = "docs.readme"

[[criterion]]
id = "docs.adr"
level = "MAY"
title = "ADRs"
check = "docs.adr"
applies = ["docs/**"]
"#;

    fn fixture() -> (Vec<crate::core::Criterion>, Snapshot) {
        let snap = Snapshot::from_texts([
            ("README.md", "# x\n"),
            ("src/core/a.ts", "export const a = 1;\n"),
            ("src/core/billing.ts", "\nimport fs from 'fs';\n"),
        ]);
        (parse(SET).unwrap(), snap)
    }

    #[test]
    fn text_output_shape() {
        let (c, s) = fixture();
        let out = text(&evaluate(&s, &c), "./my-repo", false, false);
        let expected = "\
redd ./my-repo

  64%  Review Me More

  ✗ MUST    arch.functional-core  0.50  I/O in core: src/core/billing.ts:2
  ✓ SHOULD  docs.readme           1.00
  – MAY     docs.adr               n/a

  Score capped at 84: 1 MUST failing.
  Top fixes by score gain:
    1. arch.functional-core  (+36)
";
        assert_eq!(out, expected);
    }

    #[test]
    fn explain_shows_evidence_and_fix() {
        let (c, s) = fixture();
        let out = text(&evaluate(&s, &c), ".", true, false);
        assert!(out.contains("      · src/core/billing.ts:2\n"));
        assert!(out.contains("      fix: Move I/O out.\n"));
    }

    #[test]
    fn color_only_when_asked() {
        let (c, s) = fixture();
        assert!(!text(&evaluate(&s, &c), ".", false, false).contains('\x1b'));
        assert!(text(&evaluate(&s, &c), ".", false, true).contains('\x1b'));
    }

    #[test]
    fn json_output_shape() {
        let (c, s) = fixture();
        let v: serde_json::Value = serde_json::from_str(&json(&evaluate(&s, &c), "/abs")).unwrap();
        assert_eq!(v["version"], "1.0.0");
        assert_eq!(v["path"], "/abs");
        assert_eq!(v["score"], 64);
        assert_eq!(v["tier"], "review-me-more");
        assert_eq!(v["capped"]["at"], 84);
        assert_eq!(v["capped"]["reason"], "1 MUST failing");
        assert_eq!(v["criteria"][0]["id"], "arch.functional-core");
        assert_eq!(v["criteria"][0]["result"], 0.5);
        assert_eq!(v["criteria"][0]["evidence"][0], "src/core/billing.ts:2");
        assert_eq!(v["criteria"][2]["result"], serde_json::Value::Null);
        assert_eq!(v["top_fixes"][0]["gain"], 36);
    }
}
