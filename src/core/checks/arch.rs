//! Rules for the functional core:
//!
//! - `arch.functional_core`: the share of core modules that do no I/O.
//! - `arch.nondeterminism`: the share of core modules that read a clock, a
//!   random source or an ID generator (use with `MUST NOT`).

use std::sync::LazyLock;

use regex::Regex;

use super::lexer::{Lang, strip};
use super::test_files::is_test_path;
use super::{Evidence, Outcome};
use crate::core::criteria::Criterion;
use crate::core::snapshot::{File, Snapshot};

/// Directories that hold the functional core.
pub const CORE_DIRS: &[&str] = &["core", "domain", "engine"];

/// File stems that mark a single-file core, such as `src/domain.py`. A file
/// called `engine` is too often a search or template engine to count.
const CORE_STEMS: &[&str] = &["core", "domain"];

/// Directories whose core folder is part of the UI, such as
/// `src/components/core/Button.tsx`, not the functional core.
const UI_DIRS: &[&str] = &[
    "components",
    "ui",
    "widgets",
    "views",
    "pages",
    "layouts",
    "screens",
];

static RUST_IO: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r"\b(?:std|tokio|async_std)::(?:fs|net|process|env|io)\b",
        r"|\buse\s+(?:std|tokio)::\{[^}]*\b(?:fs|net|process|env|io)\b",
        r"|\b(?:println|eprintln|print|eprint|dbg)!",
        r"|\b(?:reqwest|hyper|sqlx|diesel)::",
        r"|\bFile::(?:open|create)\b",
        r"|\.await\b|\basync\s+(?:fn|move\b|\{)",
    ))
    .unwrap()
});

static JS_IO: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r#"(?:\bfrom\s*|\brequire\s*\(\s*|\bimport\s*\(\s*|^\s*import\s+)['"](?:node:)?"#,
        r"(?:fs|fs/promises|http|https|http2|net|dgram|dns|child_process|cluster|readline|tls|os|process|worker_threads",
        r"|axios|node-fetch|undici|ky|ofetch|graphql-request|urql|@apollo/client|swr|@tanstack/(?:react|vue|svelte|solid)-query",
        r"|pg|mysql2?|mongodb|mongoose|redis|ioredis|@prisma/client|drizzle-orm|kysely|better-sqlite3|sqlite3",
        r"|@supabase|firebase|firebase-admin|@aws-sdk|@vercel/(?:kv|postgres|blob)|@upstash|@neondatabase|@planetscale",
        r#"|next/headers|next/cache|next/server)['"/]"#,
        r"|\bfetch\s*\(",
        r"|\bprocess\.(?:env|argv|exit|stdout|stderr|stdin|cwd)\b|\bimport\.meta\.env\b",
        r"|\bconsole\.\w+\s*\(",
        r"|\b(?:localStorage|sessionStorage|document|window|navigator)\.",
        r"|\bXMLHttpRequest\b|\bnew\s+WebSocket\b|\bDeno\.\w+|\bBun\.(?:file|write|spawn|serve)\b",
        r"|\bawait\b|\basync\s+(?:function\b|\(|[A-Za-z_$][\w$]*\s*=>)|\basync\s+[A-Za-z_$][\w$]*\s*\(",
    ))
    .unwrap()
});

static PY_IO: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r"^\s*(?:import|from)\s+(?:os|sys|subprocess|socket|shutil|requests|httpx|urllib|urllib3|http|aiohttp",
        r"|sqlite3|pathlib|io|tempfile|glob|psycopg|psycopg2|asyncpg|boto3|redis|pymongo|sqlalchemy)\b",
        r"|(?:^|[^.\w])(?:open|print|input)\s*\(",
        r"|\bawait\b|\basync\s+(?:def|with|for)\b",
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

static RUST_NONDET: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r"\b(?:SystemTime|Instant|Utc|Local|OffsetDateTime|Timestamp|Zoned)::now\b",
        r"|\b(?:rand|fastrand|getrandom)::|\bthread_rng\b|\bOsRng\b",
        r"|\bUuid::(?:new_v[1-8]|now_v[1-8])\b",
    ))
    .unwrap()
});

static JS_NONDET: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r"\bDate\.now\b|\bDate\s*\(\s*\)|\bMath\.random\b|\bMath\s*\[",
        r"|\b(?:randomUUID|getRandomValues|randomBytes|randomInt)\s*\(",
        r"|\bperformance\.now\b|\bprocess\.hrtime\b|\b(?:setTimeout|setInterval|setImmediate)\s*\(",
        r#"|(?:\bfrom\s*|\brequire\s*\(\s*|\bimport\s*\(\s*|^\s*import\s+)['"](?:uuid|nanoid|ulid|ulidx)['"/]"#,
    ))
    .unwrap()
});

static PY_NONDET: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r"^\s*(?:import|from)\s+(?:random|secrets)\b",
        r"|\b(?:datetime|date)\.(?:now|utcnow|today)\s*\(",
        r"|\btime\.(?:time|time_ns|monotonic|monotonic_ns|perf_counter|perf_counter_ns)\s*\(",
        r"|\buuid[14]\s*\(|\bos\.urandom\b",
    ))
    .unwrap()
});

const GO_NONDET_PKGS: &[&str] = &["math/rand", "math/rand/v2", "crypto/rand"];

static GO_NONDET: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r"\btime\.(?:Now|Since|Until|Sleep|After|Tick|NewTimer|NewTicker)\s*\(",
        r"|\buuid\.(?:New|NewString|NewRandom|NewV7)\s*\(",
    ))
    .unwrap()
});

static GO_IMPORT: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"^\s*(?:import\s+)?(?:[\w.]+\s+)?"([^"]+)"\s*$"#).unwrap());

/// What a core rule looks for, per language.
struct Rule {
    rust: &'static LazyLock<Regex>,
    js: &'static LazyLock<Regex>,
    python: &'static LazyLock<Regex>,
    go: &'static LazyLock<Regex>,
    go_pkgs: &'static [&'static str],
}

const IO: Rule = Rule {
    rust: &RUST_IO,
    js: &JS_IO,
    python: &PY_IO,
    go: &GO_IO,
    go_pkgs: GO_IO_PKGS,
};

const NONDETERMINISM: Rule = Rule {
    rust: &RUST_NONDET,
    js: &JS_NONDET,
    python: &PY_NONDET,
    go: &GO_NONDET,
    go_pkgs: GO_NONDET_PKGS,
};

/// The core's non-test source files, or the outcome to return when the repo
/// has no sources (`n/a`) or no core (`no_core`).
pub fn core_sources<'a>(
    s: &'a Snapshot,
    c: &'a Criterion,
    no_core: Outcome,
) -> Result<Vec<(&'a File, Lang)>, Outcome> {
    let sources: Vec<(&File, Lang)> = s
        .scoped(c)
        .filter(|f| !is_test_path(&f.path) && f.text.is_some())
        .filter_map(|f| Lang::of(&f.path).map(|l| (f, l)))
        .collect();
    if sources.is_empty() {
        return Err(Outcome::na());
    }
    let core: Vec<(&File, Lang)> = sources.into_iter().filter(|(f, _)| is_core(f)).collect();
    if core.is_empty() {
        return Err(no_core);
    }
    Ok(core)
}

pub fn functional_core(s: &Snapshot, c: &Criterion) -> Outcome {
    let no_core =
        Outcome::absent("no core module (expected a core/, domain/ or engine/ directory)");
    let core = match core_sources(s, c, no_core) {
        Ok(core) => core,
        Err(o) => return o,
    };
    let impure = hits(&core, &IO);
    let clean = core.len() - impure.len();
    let out = Outcome::ratio(clean, core.len());
    if impure.is_empty() {
        out
    } else {
        out.with_evidence(impure).with_note("I/O in core")
    }
}

pub fn nondeterminism(s: &Snapshot, c: &Criterion) -> Outcome {
    // A repo without a core already fails `arch.functional_core`.
    let core = match core_sources(s, c, Outcome::na()) {
        Ok(core) => core,
        Err(o) => return o,
    };
    let found = hits(&core, &NONDETERMINISM);
    let out = Outcome::ratio(found.len(), core.len());
    if found.is_empty() {
        out
    } else {
        out.with_evidence(found)
            .with_note("clock, randomness or ID generator in core")
    }
}

/// The first line in each file that matches `rule`.
fn hits(files: &[(&File, Lang)], rule: &Rule) -> Vec<Evidence> {
    files
        .iter()
        .filter_map(|(f, lang)| first_hit(f.text(), *lang, rule).map(|l| Evidence::at(&f.path, l)))
        .collect()
}

/// Index of the path component that names the core: a core directory,
/// or a `core.*` or `domain.*` file. A core name under a UI
/// directory names a group of components instead, so it does not count.
pub fn core_component(path: &str) -> Option<usize> {
    let parts: Vec<&str> = path.split('/').collect();
    let last = parts.len() - 1;
    (0..parts.len()).find(|&i| {
        let core = if i == last {
            CORE_STEMS.contains(&parts[i].split('.').next().unwrap_or(""))
        } else {
            CORE_DIRS.contains(&parts[i])
        };
        core && !parts[..i].iter().any(|d| UI_DIRS.contains(d))
    })
}

pub fn is_core(f: &File) -> bool {
    core_component(&f.path).is_some()
}

/// The code of `text` with comments and strings blanked and Rust's inline
/// test module cut off, since tests may do what the core may not.
pub fn core_code(text: &str, lang: Lang) -> String {
    let code = strip(text, lang);
    if lang != Lang::Rust {
        return code;
    }
    let mut kept = String::with_capacity(code.len());
    for line in code.lines() {
        if line.trim_start().starts_with("#[cfg(test)]") {
            break;
        }
        kept.push_str(line);
        kept.push('\n');
    }
    kept
}

/// Go import paths with their 1-based lines.
pub fn go_imports(code: &str) -> Vec<(usize, String)> {
    let mut found = Vec::new();
    let mut in_block = false;
    for (i, line) in code.lines().enumerate() {
        let t = line.trim();
        if t.starts_with("import (") {
            in_block = true;
        } else if in_block && t.starts_with(')') {
            in_block = false;
        } else if (in_block || t.starts_with("import "))
            && let Some(m) = GO_IMPORT.captures(t).and_then(|m| m.get(1))
        {
            found.push((i + 1, m.as_str().to_string()));
        }
    }
    found
}

/// 1-based line of the first match of `rule`, ignoring comments and strings.
fn first_hit(text: &str, lang: Lang, rule: &Rule) -> Option<usize> {
    let code = core_code(text, lang);
    let re: &Regex = match lang {
        Lang::Rust => rule.rust,
        Lang::Js | Lang::Markup => rule.js,
        Lang::Python => rule.python,
        Lang::Go => rule.go,
    };
    let by_line = code.lines().position(|l| re.is_match(l)).map(|i| i + 1);
    let by_import = if lang == Lang::Go {
        go_imports(&code)
            .into_iter()
            .find(|(_, p)| rule.go_pkgs.contains(&p.as_str()))
            .map(|(l, _)| l)
    } else {
        None
    };
    [by_line, by_import].into_iter().flatten().min()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::checks::testing::run;

    const APPLIES: &[&str] = &["**/*.{ts,py,go,rs}"];

    fn first_io_line(text: &str, lang: Lang) -> Option<usize> {
        first_hit(text, lang, &IO)
    }

    fn first_nondeterministic_line(text: &str, lang: Lang) -> Option<usize> {
        first_hit(text, lang, &NONDETERMINISM)
    }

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
    fn detects_nondeterminism_per_language() {
        let nd = first_nondeterministic_line;
        assert_eq!(nd("let t = SystemTime::now();\n", Lang::Rust), Some(1));
        assert_eq!(nd("let x: u8 = rand::random();\n", Lang::Rust), Some(1));
        assert_eq!(nd("let id = Uuid::new_v4();\n", Lang::Rust), Some(1));
        assert_eq!(nd("let id = Uuid::parse_str(s);\n", Lang::Rust), None);
        assert_eq!(
            nd(
                "fn f() {}\n#[cfg(test)]\nmod t { fn g() { Instant::now(); } }\n",
                Lang::Rust
            ),
            None
        );
        assert_eq!(nd("const t = Date.now();\n", Lang::Js), Some(1));
        assert_eq!(nd("const t = new Date();\n", Lang::Js), Some(1));
        assert_eq!(nd("const t = new Date(iso);\n", Lang::Js), None);
        assert_eq!(nd("const r = Math.random();\n", Lang::Js), Some(1));
        assert_eq!(nd("const m = Math['random'];\n", Lang::Js), Some(1));
        assert_eq!(nd("const m = Math.max(a, b);\n", Lang::Js), None);
        assert_eq!(nd("import { v4 } from 'uuid';\n", Lang::Js), Some(1));
        assert_eq!(nd("const id = crypto.randomUUID();\n", Lang::Js), Some(1));
        assert_eq!(nd("import random\n", Lang::Python), Some(1));
        assert_eq!(nd("x = datetime.now()\n", Lang::Python), Some(1));
        assert_eq!(nd("from uuid import UUID\n", Lang::Python), None);
        assert_eq!(nd("i = uuid.uuid4()\n", Lang::Python), Some(1));
        assert_eq!(
            nd("package core\nimport \"math/rand\"\n", Lang::Go),
            Some(2)
        );
        assert_eq!(
            nd("package core\nfunc f() { time.Now() }\n", Lang::Go),
            Some(2)
        );
        assert_eq!(nd("package core\nfunc f(t time.Time) {}\n", Lang::Go), None);
    }

    #[test]
    fn nondeterminism_share_and_na_without_core() {
        let o = run(
            "arch.nondeterminism",
            APPLIES,
            &[
                ("src/core/a.ts", "export const a = 1;\n"),
                ("src/core/b.ts", "\nexport const now = () => Date.now();\n"),
                ("src/shell/c.ts", "export const now = () => Date.now();\n"),
            ],
        );
        assert_eq!(o.result, Some(0.5));
        assert_eq!(o.evidence, vec![Evidence::at("src/core/b.ts", 2)]);
        let o = run(
            "arch.nondeterminism",
            APPLIES,
            &[("src/app.ts", "Date.now();\n")],
        );
        assert_eq!(o.result, None);
    }

    #[test]
    fn detects_frontend_io() {
        for src in [
            "import { createClient } from '@supabase/supabase-js';\n",
            "import { getDoc } from 'firebase/firestore';\n",
            "import { eq } from 'drizzle-orm';\n",
            "import useSWR from 'swr';\n",
            "import { useQuery } from '@tanstack/react-query';\n",
            "import { cookies } from 'next/headers';\n",
            "const url = import.meta.env.VITE_API_URL;\n",
        ] {
            assert_eq!(first_io_line(src, Lang::Js), Some(1), "{src}");
        }
        assert_eq!(first_io_line("import { z } from 'zod';\n", Lang::Js), None);
        assert_eq!(
            first_io_line("import { kyber } from 'kyber';\n", Lang::Js),
            None
        );
    }

    #[test]
    fn component_script_blocks_are_checked() {
        let o = run(
            "arch.functional_core",
            &["**/*.{ts,vue}"],
            &[
                (
                    "src/core/Total.vue",
                    "<template>{{ fetch }}</template>\n<script setup>\nconst t = 1;\n</script>\n",
                ),
                (
                    "src/core/Load.vue",
                    "<template/>\n<script setup>\nconst r = await fetch(u);\n</script>\n",
                ),
            ],
        );
        assert_eq!(o.result, Some(0.5));
        assert_eq!(o.evidence, vec![Evidence::at("src/core/Load.vue", 3)]);
    }

    #[test]
    fn core_names_under_ui_dirs_are_not_the_core() {
        assert_eq!(core_component("src/core/billing.ts"), Some(1));
        assert_eq!(core_component("src/domain.ts"), Some(1));
        assert_eq!(core_component("packages/core/index.ts"), Some(1));
        assert_eq!(core_component("src/components/core/Button.tsx"), None);
        assert_eq!(core_component("src/ui/shared/core/Card.tsx"), None);
        assert_eq!(core_component("src/components/core.tsx"), None);
        assert_eq!(core_component("src/lib/money.ts"), None);
        let o = run(
            "arch.functional_core",
            APPLIES,
            &[("src/components/core/Button.ts", "document.title = 'x';\n")],
        );
        assert_eq!(o.result, Some(0.0));
        assert_eq!(
            o.note.as_deref(),
            Some("no core module (expected a core/, domain/ or engine/ directory)")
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

    #[test]
    fn engine_directories_are_core_but_engine_files_are_not() {
        assert!(is_core(&File::new("packages/orders/engine/decider.ts", "")));
        assert!(!is_core(&File::new("src/search/engine.ts", "")));
        assert!(is_core(&File::new("src/domain.py", "")));
    }

    #[test]
    fn awaiting_in_the_core_is_io() {
        let io = first_io_line;
        assert_eq!(io("const e = await store.all(id);\n", Lang::Js), Some(1));
        assert_eq!(
            io("export const f = async (id: string) => id;\n", Lang::Js),
            Some(1)
        );
        assert_eq!(io("export async function f() {}\n", Lang::Js), Some(1));
        assert_eq!(
            io("const log = { async all(id) { return []; } };\n", Lang::Js),
            Some(1)
        );
        assert_eq!(
            io(
                "export type OrderStore = { all: (id: string) => Promise<Entry[]> };\n",
                Lang::Js
            ),
            None
        );
        assert_eq!(
            io("async def decide(cmd):\n    pass\n", Lang::Python),
            Some(1)
        );
        assert_eq!(io("def f():\n    x = await g()\n", Lang::Python), Some(2));
        assert_eq!(
            io("fn f() {\n    store.load().await;\n}\n", Lang::Rust),
            Some(2)
        );
        assert_eq!(io("pub async fn decide() {}\n", Lang::Rust), Some(1));
        assert_eq!(io("fn asynchronous() {}\n", Lang::Rust), None);
    }

    #[test]
    fn an_engine_that_awaits_a_port_fails_the_core() {
        let o = run(
            "arch.functional_core",
            APPLIES,
            &[
                (
                    "packages/orders/core/store.ts",
                    "export type OrderStore = { all: (id: string) => Promise<string[]> };\n",
                ),
                (
                    "packages/orders/engine/index.ts",
                    "export const engine = (log: OrderStore) => ({\n  history: async (id: string) => log.all(id),\n});\n",
                ),
            ],
        );
        assert_eq!(o.result, Some(0.5));
        assert_eq!(
            o.evidence,
            vec![Evidence::at("packages/orders/engine/index.ts", 2)]
        );
    }
}
