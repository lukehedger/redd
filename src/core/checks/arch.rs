//! `arch.functional_core`: the share of core modules that do no I/O.

use std::sync::LazyLock;

use regex::Regex;

use super::lexer::{Lang, strip};
use super::test_files::is_test_path;
use super::{Evidence, Outcome};
use crate::core::criteria::Criterion;
use crate::core::snapshot::{File, Snapshot};

/// Directory or file stems that mark the functional core.
const CORE_NAMES: &[&str] = &["core", "domain"];

static RUST_IO: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r"\b(?:std|tokio|async_std)::(?:fs|net|process|env|io)\b",
        r"|\buse\s+(?:std|tokio)::\{[^}]*\b(?:fs|net|process|env|io)\b",
        r"|\b(?:println|eprintln|print|eprint|dbg)!",
        r"|\b(?:reqwest|hyper|sqlx|diesel)::",
        r"|\bFile::(?:open|create)\b",
    ))
    .unwrap()
});

static JS_IO: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r#"(?:\bfrom\s*|\brequire\s*\(\s*|\bimport\s*\(\s*|^\s*import\s+)['"](?:node:)?"#,
        r"(?:fs|fs/promises|http|https|http2|net|dgram|dns|child_process|cluster|readline|tls|os|process|worker_threads",
        r#"|axios|node-fetch|undici|pg|mysql2?|mongodb|mongoose|redis|ioredis|@prisma/client)['"/]"#,
        r"|\bfetch\s*\(",
        r"|\bprocess\.(?:env|argv|exit|stdout|stderr|stdin|cwd)\b",
        r"|\bconsole\.\w+\s*\(",
        r"|\b(?:localStorage|sessionStorage|document|window|navigator)\.",
        r"|\bXMLHttpRequest\b|\bnew\s+WebSocket\b|\bDeno\.\w+|\bBun\.(?:file|write|spawn|serve)\b",
    ))
    .unwrap()
});

static PY_IO: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r"^\s*(?:import|from)\s+(?:os|sys|subprocess|socket|shutil|requests|httpx|urllib|urllib3|http|aiohttp",
        r"|sqlite3|pathlib|io|tempfile|glob|psycopg|psycopg2|asyncpg|boto3|redis|pymongo|sqlalchemy)\b",
        r"|(?:^|[^.\w])(?:open|print|input)\s*\(",
    ))
    .unwrap()
});

const GO_IO_PKGS: &[&str] = &[
    "os",
    "os/exec",
    "os/signal",
    "net",
    "net/http",
    "net/rpc",
    "net/smtp",
    "io/ioutil",
    "database/sql",
    "syscall",
    "log",
];

static GO_IO: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\bfmt\.(?:Print|Println|Printf|Scan|Scanf|Scanln)\s*\(").unwrap()
});
static GO_IMPORT: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"^\s*(?:import\s+)?(?:[\w.]+\s+)?"([^"]+)"\s*$"#).unwrap());

pub fn functional_core(s: &Snapshot, c: &Criterion) -> Outcome {
    let sources: Vec<(&File, Lang)> = s
        .scoped(c)
        .filter(|f| !is_test_path(&f.path))
        .filter_map(|f| Lang::of(&f.path).map(|l| (f, l)))
        .collect();
    if sources.is_empty() {
        return Outcome::na();
    }
    let core: Vec<&(&File, Lang)> = sources.iter().filter(|(f, _)| is_core(f)).collect();
    if core.is_empty() {
        return Outcome::absent("no core module (expected a core/ or domain/ directory)");
    }
    let mut impure = Vec::new();
    let mut analysed = 0;
    for (f, lang) in core {
        let Some(text) = &f.text else { continue };
        analysed += 1;
        if let Some(line) = first_io_line(text, *lang) {
            impure.push(Evidence::at(&f.path, line));
        }
    }
    let n_impure = impure.len();
    let out = Outcome::ratio(analysed - n_impure, analysed).with_evidence(impure);
    if n_impure > 0 {
        out.with_note("I/O in core")
    } else {
        out
    }
}

fn is_core(f: &File) -> bool {
    let stem = f.name().split('.').next().unwrap_or("");
    f.dirs().any(|d| CORE_NAMES.contains(&d)) || CORE_NAMES.contains(&stem)
}

/// 1-based line of the first I/O use, ignoring comments and strings.
pub fn first_io_line(text: &str, lang: Lang) -> Option<usize> {
    let code = strip(text, lang);
    let mut in_go_imports = false;
    for (i, line) in code.lines().enumerate() {
        let hit = match lang {
            // Inline Rust tests may do I/O; they conventionally sit last.
            Lang::Rust if line.trim_start().starts_with("#[cfg(test)]") => return None,
            Lang::Rust => RUST_IO.is_match(line),
            Lang::Js => JS_IO.is_match(line),
            Lang::Python => PY_IO.is_match(line),
            Lang::Go => {
                let t = line.trim();
                let mut hit = GO_IO.is_match(line);
                if t.starts_with("import (") {
                    in_go_imports = true;
                } else if in_go_imports && t.starts_with(')') {
                    in_go_imports = false;
                } else if in_go_imports || t.starts_with("import ") {
                    let pkg = GO_IMPORT
                        .captures(t)
                        .and_then(|m| m.get(1))
                        .map(|m| m.as_str());
                    hit |= pkg.is_some_and(|p| GO_IO_PKGS.contains(&p));
                }
                hit
            }
        };
        if hit {
            return Some(i + 1);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::checks::testing::run;

    const APPLIES: &[&str] = &["**/*.{ts,py,go,rs}"];

    #[test]
    fn pure_core_passes() {
        let o = run(
            "arch.functional_core",
            APPLIES,
            &[
                (
                    "src/core/billing.ts",
                    "export const total = (xs: number[]) => xs.reduce((a, b) => a + b, 0);\n",
                ),
                ("src/shell/main.ts", "import fs from 'node:fs';\n"),
            ],
        );
        assert_eq!(o.result, Some(1.0));
        assert!(o.evidence.is_empty());
    }

    #[test]
    fn partial_credit_with_evidence() {
        let o = run(
            "arch.functional_core",
            APPLIES,
            &[
                ("src/core/a.ts", "export const a = 1;\n"),
                (
                    "src/core/billing.ts",
                    "// pure\nimport { readFileSync } from \"fs\";\n",
                ),
            ],
        );
        assert_eq!(o.result, Some(0.5));
        assert_eq!(o.evidence, vec![Evidence::at("src/core/billing.ts", 2)]);
        assert_eq!(o.note.as_deref(), Some("I/O in core"));
    }

    #[test]
    fn no_core_scores_zero_and_no_sources_is_na() {
        let o = run(
            "arch.functional_core",
            APPLIES,
            &[("src/app.py", "x = 1\n")],
        );
        assert_eq!(o.result, Some(0.0));
        let o = run("arch.functional_core", APPLIES, &[("README.md", "hi\n")]);
        assert_eq!(o.result, None);
    }

    #[test]
    fn detects_io_per_language() {
        assert_eq!(first_io_line("use std::fs;\n", Lang::Rust), Some(1));
        assert_eq!(
            first_io_line("use std::{collections::BTreeMap, fs};\n", Lang::Rust),
            Some(1)
        );
        assert_eq!(
            first_io_line("fn f() {\n    println!(\"x\");\n}\n", Lang::Rust),
            Some(2)
        );
        assert_eq!(
            first_io_line("// std::fs\nlet s = \"std::net\";\n", Lang::Rust),
            None
        );
        assert_eq!(
            first_io_line(
                "fn f() {}\n#[cfg(test)]\nmod t { use std::fs; }\n",
                Lang::Rust
            ),
            None
        );
        assert_eq!(first_io_line("import os\n", Lang::Python), Some(1));
        assert_eq!(
            first_io_line("def f():\n    with open('x') as h: pass\n", Lang::Python),
            Some(2)
        );
        assert_eq!(
            first_io_line("def f(): return self.open(1)\n", Lang::Python),
            None
        );
        assert_eq!(
            first_io_line(
                "package core\nimport (\n\t\"strings\"\n\t\"os\"\n)\n",
                Lang::Go
            ),
            Some(4)
        );
        assert_eq!(
            first_io_line("package core\nimport \"net/http\"\n", Lang::Go),
            Some(2)
        );
        assert_eq!(
            first_io_line("package core\nfunc f() { fmt.Println(1) }\n", Lang::Go),
            Some(2)
        );
        assert_eq!(
            first_io_line("package core\nimport \"strings\"\n", Lang::Go),
            None
        );
        assert_eq!(
            first_io_line("const r = await fetch(url);\n", Lang::Js),
            Some(1)
        );
        assert_eq!(
            first_io_line("const k = process.env.KEY;\n", Lang::Js),
            Some(1)
        );
        assert_eq!(
            first_io_line("import { join } from 'node:path';\n", Lang::Js),
            None
        );
    }

    #[test]
    fn test_files_in_core_are_ignored() {
        let o = run(
            "arch.functional_core",
            APPLIES,
            &[
                ("src/core/a.ts", "export const a = 1;\n"),
                ("src/core/a.test.ts", "import fs from 'fs';\n"),
            ],
        );
        assert_eq!(o.result, Some(1.0));
    }
}
