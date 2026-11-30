//! `arch.outward_imports`: the share of core modules that import first-party
//! code from outside the core (use with `MUST NOT`).
//!
//! First-party code is anything in the repo: relative imports, `crate::` and
//! `super::` paths, workspace packages and crates, Python packages in the repo
//! and Go packages under the module path. Third-party and standard-library
//! imports are left to `arch.functional_core`.

use std::collections::BTreeMap;
use std::sync::LazyLock;

use regex::Regex;

use super::arch::{CORE_DIRS, core_code, core_component, core_sources, go_imports};
use super::lexer::{Lang, strip};
use super::{Evidence, Outcome};
use crate::core::criteria::Criterion;
use crate::core::snapshot::{File, Snapshot};

static JS_SPEC: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?:\bfrom\s*|\brequire\s*\(\s*|\bimport\s*\(\s*|^\s*import\s+)['"]([^'"]+)['"]"#)
        .unwrap()
});
static RUST_CRATE_PATH: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\bcrate::((?:\w+::)*)(?:\{([^}]*)\}|(\w+))").unwrap());
static RUST_SUPER_PATH: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"((?:\bsuper::)+)(?:\{([^}]*)\}|(\w+|\*))").unwrap());
static PY_FROM: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^\s*from\s+(\.*)([\w.]*)\s+import\b").unwrap());
static PY_IMPORT: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^\s*import\s+([\w.]+(?:\s*,\s*[\w.]+)*)").unwrap());
static CARGO_NAME: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"(?m)^\s*name\s*=\s*"([^"]+)""#).unwrap());
static TRAILING_COMMA: LazyLock<Regex> = LazyLock::new(|| Regex::new(r",(\s*[}\]])").unwrap());
static GO_MODULE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?m)^\s*module\s+(\S+)").unwrap());

pub fn outward_imports(s: &Snapshot, c: &Criterion) -> Outcome {
    // A repo without a core already fails `arch.functional_core`.
    let core = match core_sources(s, c, Outcome::na()) {
        Ok(core) => core,
        Err(o) => return o,
    };
    let repo = Repo::read(s);
    let found: Vec<Evidence> = core
        .iter()
        .filter_map(|(f, lang)| first_outward(f, *lang, &repo).map(|l| Evidence::at(&f.path, l)))
        .collect();
    let out = Outcome::ratio(found.len(), core.len());
    if found.is_empty() {
        out
    } else {
        out.with_evidence(found)
            .with_note("core imports code from outside the core")
    }
}

/// Facts about the repo that tell first-party imports apart.
struct Repo<'a> {
    s: &'a Snapshot,
    /// Workspace package name → its directory (`""` for the root).
    npm: BTreeMap<String, String>,
    /// Crate name (as written in paths) → its directory.
    crates: BTreeMap<String, String>,
    /// Module resolution from tsconfig and jsconfig files.
    ts: Vec<TsPaths>,
}

/// Module resolution settings from one tsconfig or jsconfig file.
#[derive(Debug, PartialEq, Eq)]
struct TsPaths {
    /// Directory of the config file.
    dir: String,
    /// `compilerOptions.baseUrl`, resolved against `dir`.
    base_url: Option<String>,
    /// `compilerOptions.paths`: each pattern with its first target.
    paths: Vec<(String, String)>,
}

fn is_ts_config(f: &File) -> bool {
    let name = f.name();
    (name.starts_with("tsconfig") || name.starts_with("jsconfig")) && name.ends_with(".json")
}

/// Reads a tsconfig, which is JSON with comments and trailing commas.
fn ts_paths(f: &File) -> Option<TsPaths> {
    let json = strip(f.text(), Lang::Js);
    let json = TRAILING_COMMA.replace_all(&json, "$1");
    let v: serde_json::Value = serde_json::from_str(&json).ok()?;
    let opts = v.get("compilerOptions")?;
    let dir = parent(&f.path).to_string();
    let base_url = opts
        .get("baseUrl")
        .and_then(|b| b.as_str())
        .map(|b| normalize(&join(&dir, b)));
    let paths: Vec<(String, String)> = opts
        .get("paths")
        .and_then(|p| p.as_object())
        .map(|o| {
            o.iter()
                .filter_map(|(pattern, targets)| {
                    let first = targets.as_array()?.first()?.as_str()?;
                    Some((pattern.clone(), first.to_string()))
                })
                .collect()
        })
        .unwrap_or_default();
    (base_url.is_some() || !paths.is_empty()).then_some(TsPaths {
        dir,
        base_url,
        paths,
    })
}

/// Extensions a module specifier may leave off.
const JS_RESOLVE_EXTS: &[&str] = &[
    "ts", "tsx", "mts", "cts", "js", "jsx", "mjs", "cjs", "vue", "svelte", "astro", "json",
];

/// Whether a resolved module path names a file or directory in the repo.
fn resolves_in(s: &Snapshot, path: &str) -> bool {
    s.exists(path)
        || s.under(path).next().is_some()
        || JS_RESOLVE_EXTS
            .iter()
            .any(|e| s.exists(&format!("{path}.{e}")))
}

impl TsPaths {
    /// The repo path an aliased specifier resolves to. A `paths` pattern
    /// wins over `baseUrl`, and the longest matching prefix wins among
    /// patterns, as in TypeScript.
    fn resolve(&self, spec: &str, s: &Snapshot) -> Option<String> {
        let base = self.base_url.as_deref().unwrap_or(&self.dir);
        let matched = self
            .paths
            .iter()
            .filter_map(|(pattern, target)| match pattern.strip_suffix('*') {
                Some(prefix) => spec
                    .strip_prefix(prefix)
                    .map(|rest| (prefix.len(), target.replacen('*', rest, 1))),
                None => (spec == pattern).then(|| (pattern.len(), target.clone())),
            })
            .max_by_key(|(len, _)| *len);
        if let Some((_, target)) = matched {
            return Some(normalize(&join(base, &target)));
        }
        let candidate = normalize(&join(self.base_url.as_deref()?, spec));
        resolves_in(s, &candidate).then_some(candidate)
    }
}

impl<'a> Repo<'a> {
    fn read(s: &'a Snapshot) -> Self {
        let mut npm = BTreeMap::new();
        let mut crates = BTreeMap::new();
        let mut ts = Vec::new();
        for f in s.files() {
            if is_ts_config(f) {
                ts.extend(ts_paths(f));
                continue;
            }
            let dir = parent(&f.path).to_string();
            match f.name() {
                "package.json" => {
                    let name = serde_json::from_str::<serde_json::Value>(f.text())
                        .ok()
                        .and_then(|v| v.get("name")?.as_str().map(str::to_string));
                    if let Some(name) = name {
                        npm.insert(name, dir);
                    }
                }
                "Cargo.toml" => {
                    if let Some(name) = cargo_package_name(f.text()) {
                        crates.insert(name.replace('-', "_"), dir);
                    }
                }
                _ => {}
            }
        }
        Repo { s, npm, crates, ts }
    }
}

fn cargo_package_name(toml: &str) -> Option<String> {
    let start = toml.find("[package]")?;
    let section = &toml[start + "[package]".len()..];
    let section = &section[..section.find("\n[").unwrap_or(section.len())];
    CARGO_NAME.captures(section).map(|m| m[1].to_string())
}

fn parent(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(d, _)| d)
}

fn join(dir: &str, rel: &str) -> String {
    if dir.is_empty() {
        rel.to_string()
    } else {
        format!("{dir}/{rel}")
    }
}

/// Whether `path` is in this core or in another core directory, such as an
/// `engine/` beside a `core/`. Cores may import each other.
fn in_core(path: &str, root: &str) -> bool {
    is_within(path, root) || core_component(path).is_some()
}

fn is_within(path: &str, dir: &str) -> bool {
    dir.is_empty() || path == dir || path.starts_with(&format!("{dir}/"))
}

/// Resolves `.` and `..` segments. Paths that climb above the root keep a
/// leading `..`, so they are never within a repo directory.
fn normalize(path: &str) -> String {
    let mut parts: Vec<&str> = Vec::new();
    for seg in path.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                if parts.last().is_some_and(|p| *p != "..") {
                    parts.pop();
                } else {
                    parts.push("..");
                }
            }
            seg => parts.push(seg),
        }
    }
    parts.join("/")
}

/// The directory that holds the core a file belongs to: `src/core` for
/// `src/core/a/b.ts`, and `src/domain` for `src/domain.py`.
fn core_root(f: &File) -> String {
    let parts: Vec<&str> = f.path.split('/').collect();
    match core_component(&f.path) {
        Some(i) if i < parts.len() - 1 => parts[..=i].join("/"),
        _ => {
            let stem = f.name().split('.').next().unwrap_or("");
            join(parent(&f.path), stem)
        }
    }
}

fn first_outward(f: &File, lang: Lang, repo: &Repo) -> Option<usize> {
    let code = core_code(f.text(), lang);
    let root = core_root(f);
    match lang {
        Lang::Js | Lang::Markup => js_outward(f, &code, &root, repo),
        Lang::Rust => rust_outward(f, &code, &root, repo),
        Lang::Python => python_outward(f, &code, &root, repo),
        Lang::Go => go_outward(f, &code, &root, repo),
    }
}

fn js_outward(f: &File, code: &str, root: &str, repo: &Repo) -> Option<usize> {
    let dir = parent(&f.path);
    // The package the core lives in, so its own name is not outward.
    let own = repo
        .npm
        .values()
        .filter(|d| is_within(&f.path, d))
        .max_by_key(|d| d.len());
    // The nearest config that covers the file decides how aliases resolve.
    let ts = repo
        .ts
        .iter()
        .filter(|t| is_within(&f.path, &t.dir))
        .max_by_key(|t| t.dir.len());
    let outward = |spec: &str| -> bool {
        if spec.starts_with('.') {
            return !in_core(&normalize(&join(dir, spec)), root);
        }
        if let Some(target) = ts.and_then(|t| t.resolve(spec, repo.s)) {
            return !in_core(&target, root);
        }
        repo.npm.iter().any(|(name, pkg_dir)| {
            (spec == name || spec.starts_with(&format!("{name}/")))
                && Some(pkg_dir) != own
                && !in_core(pkg_dir, root)
        })
    };
    code.lines()
        .position(|l| JS_SPEC.captures_iter(l).any(|m| outward(&m[1])))
        .map(|i| i + 1)
}

/// `crate::`-relative module path of the core, e.g. `["core"]` for `src/core`
/// in a crate rooted at `src/`, or `None` when the core is a whole crate.
fn rust_core_module(root: &str, s: &Snapshot) -> Option<Vec<String>> {
    if s.exists(&join(root, "Cargo.toml")) {
        return None;
    }
    let parts: Vec<&str> = root.split('/').collect();
    let crate_src = (0..parts.len())
        .rev()
        .find(|&i| {
            let d = parts[..i].join("/");
            s.exists(&join(&d, "lib.rs")) || s.exists(&join(&d, "main.rs"))
        })
        .unwrap_or(parts.len() - 1);
    Some(parts[crate_src..].iter().map(|p| p.to_string()).collect())
}

/// Module path of a Rust file below the core root: `["checks", "arch"]` for
/// `src/core/checks/arch.rs`, `["checks"]` for `src/core/checks/mod.rs`.
fn rust_depth(f: &File, root: &str) -> usize {
    let rel = f
        .path
        .strip_prefix(root)
        .unwrap_or("")
        .trim_start_matches('/');
    if rel.is_empty() {
        return 0;
    }
    let segs = rel.split('/').count();
    if f.name() == "mod.rs" { segs - 1 } else { segs }
}

/// Expands `prefix::{a, b::c}` into `["prefix::a", "prefix::b::c"]`.
fn expand(prefix: &str, group: Option<&str>, single: Option<&str>) -> Vec<String> {
    match (group, single) {
        (Some(g), _) => g
            .split(',')
            .map(str::trim)
            .filter(|i| !i.is_empty())
            .map(|i| format!("{prefix}{i}"))
            .collect(),
        (None, Some(one)) => vec![format!("{prefix}{one}")],
        _ => vec![],
    }
}

fn first_segment(path: &str) -> &str {
    path.split("::").next().unwrap_or("")
}

fn rust_outward(f: &File, code: &str, root: &str, repo: &Repo) -> Option<usize> {
    let module = rust_core_module(root, repo.s);
    let depth = rust_depth(f, root);
    let own_crate = repo
        .crates
        .values()
        .filter(|d| is_within(&f.path, d))
        .max_by_key(|d| d.len());
    let sibling_crates: Vec<Regex> = repo
        .crates
        .iter()
        .filter(|(_, d)| Some(*d) != own_crate && !in_core(d, root))
        .filter_map(|(name, _)| Regex::new(&format!(r"(?:^|[^\w:]){}::", regex::escape(name))).ok())
        .collect();

    let crate_outward = |path: &str| -> bool {
        let Some(module) = &module else { return false };
        let segs: Vec<&str> = path.split("::").collect();
        let into_own = segs.len() >= module.len() && segs.iter().zip(module).all(|(a, b)| a == b);
        // A sibling core module, such as `crate::engine` beside `crate::core`.
        let into_sibling = segs.len() >= module.len()
            && segs[..module.len() - 1]
                .iter()
                .zip(module)
                .all(|(a, b)| a == b)
            && CORE_DIRS.contains(&segs[module.len() - 1]);
        !into_own && !into_sibling
    };
    let super_outward = |levels: usize, path: &str| -> bool {
        match levels.cmp(&(depth + 1)) {
            std::cmp::Ordering::Less => false,
            std::cmp::Ordering::Equal => !CORE_DIRS.contains(&first_segment(path)),
            std::cmp::Ordering::Greater => true,
        }
    };

    code.lines()
        .position(|l| {
            let via_crate = RUST_CRATE_PATH.captures_iter(l).any(|m| {
                let prefix = m.get(1).map_or("", |x| x.as_str());
                expand(
                    prefix,
                    m.get(2).map(|x| x.as_str()),
                    m.get(3).map(|x| x.as_str()),
                )
                .iter()
                .any(|p| crate_outward(p))
            });
            let via_super = RUST_SUPER_PATH.captures_iter(l).any(|m| {
                let levels = m[1].matches("super::").count();
                expand(
                    "",
                    m.get(2).map(|x| x.as_str()),
                    m.get(3).map(|x| x.as_str()),
                )
                .iter()
                .any(|p| super_outward(levels, p))
            });
            let via_sibling = sibling_crates.iter().any(|re| re.is_match(l));
            via_crate || via_super || via_sibling
        })
        .map(|i| i + 1)
}

/// The dotted module path of a repo directory, dropping a leading `src/`.
fn py_module(dir: &str) -> String {
    dir.strip_prefix("src/")
        .unwrap_or(if dir == "src" { "" } else { dir })
        .replace('/', ".")
}

fn python_outward(f: &File, code: &str, root: &str, repo: &Repo) -> Option<usize> {
    let dir = parent(&f.path);
    let core_mod = py_module(root);
    // Top-level packages in the repo, plus the core's own top-level package.
    let mut first_party: Vec<String> = repo
        .s
        .files()
        .filter(|g| g.name() == "__init__.py")
        .map(|g| py_module(parent(&g.path)))
        .filter_map(|m| m.split('.').next().map(str::to_string))
        .filter(|m| !m.is_empty())
        .collect();
    if let Some(top) = core_mod.split('.').next() {
        first_party.push(top.to_string());
    }
    let absolute_outward = |module: &str| -> bool {
        let top = module.split('.').next().unwrap_or("");
        first_party.iter().any(|p| p == top)
            && module != core_mod
            && !module.starts_with(&format!("{core_mod}."))
    };
    code.lines()
        .position(|l| {
            if let Some(m) = PY_FROM.captures(l) {
                let dots = m[1].len();
                if dots == 0 {
                    return absolute_outward(&m[2]);
                }
                let up = "../".repeat(dots - 1);
                let target = normalize(&join(dir, &format!("{up}{}", m[2].replace('.', "/"))));
                return !in_core(&target, root);
            }
            PY_IMPORT
                .captures(l)
                .is_some_and(|m| m[1].split(',').map(str::trim).any(&absolute_outward))
        })
        .map(|i| i + 1)
}

fn go_outward(f: &File, code: &str, root: &str, repo: &Repo) -> Option<usize> {
    let gomod = repo
        .s
        .files()
        .filter(|g| g.name() == "go.mod" && is_within(&f.path, parent(&g.path)))
        .max_by_key(|g| g.path.len())?;
    let module = GO_MODULE.captures(gomod.text())?[1].to_string();
    let mod_dir = parent(&gomod.path);
    let rel = root
        .strip_prefix(mod_dir)
        .unwrap_or(root)
        .trim_start_matches('/');
    let core_path = join(&module, rel);
    go_imports(code)
        .into_iter()
        .find(|(_, p)| {
            is_within(p, &module) && !is_within(p, &core_path) && core_component(p).is_none()
        })
        .map(|(l, _)| l)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::checks::testing::run;

    const APPLIES: &[&str] = &["**/*.{ts,py,go,rs}"];

    fn outward(files: &[(&str, &str)]) -> Outcome {
        run("arch.outward_imports", APPLIES, files)
    }

    #[test]
    fn normalizes_paths() {
        assert_eq!(normalize("src/core/../shell/a"), "src/shell/a");
        assert_eq!(normalize("./a/./b"), "a/b");
        assert_eq!(normalize("../x"), "../x");
    }

    #[test]
    fn js_relative_and_workspace_imports() {
        let o = outward(&[
            (
                "src/core/a.ts",
                "import { b } from './b';\nimport { x } from '../shell/x';\n",
            ),
            ("src/core/b.ts", "import { z } from 'zod';\n"),
            ("src/shell/x.ts", "export const x = 1;\n"),
        ]);
        assert_eq!(o.result, Some(0.5));
        assert_eq!(o.evidence, vec![Evidence::at("src/core/a.ts", 2)]);

        let o = outward(&[
            ("package.json", r#"{"name":"app"}"#),
            ("core/package.json", r#"{"name":"@app/core"}"#),
            ("packages/store/package.json", r#"{"name":"@app/store"}"#),
            (
                "core/a.ts",
                "import { y } from '@app/core/y';\nimport { s } from '@app/store';\n",
            ),
        ]);
        assert_eq!(o.evidence, vec![Evidence::at("core/a.ts", 2)]);
    }

    #[test]
    fn js_tsconfig_path_aliases() {
        let tsconfig = r##"{
  // Comments and trailing commas are allowed.
  "compilerOptions": {
    /* Bundler mode */
    "strict": true,
    "paths": { "@/*": ["./src/*"], "#db": ["./src/shell/db.ts"], },
  },
}"##;
        let o = outward(&[
            ("tsconfig.json", tsconfig),
            (
                "src/core/a.ts",
                "import { m } from '@/core/money';\nimport { db } from '@/shell/db';\n",
            ),
            ("src/core/b.ts", "import { db } from '#db';\n"),
            ("src/core/c.ts", "import { z } from 'zod';\n"),
            ("src/core/money.ts", "export const m = 1;\n"),
        ]);
        assert_eq!(
            o.evidence,
            vec![
                Evidence::at("src/core/a.ts", 2),
                Evidence::at("src/core/b.ts", 1)
            ]
        );
    }

    #[test]
    fn js_base_url_and_nearest_config() {
        let o = outward(&[
            (
                "tsconfig.json",
                r#"{"compilerOptions":{"paths":{"~/*":["./nope/*"]}}}"#,
            ),
            (
                "apps/web/tsconfig.json",
                r#"{"compilerOptions":{"baseUrl":"src"}}"#,
            ),
            (
                "apps/web/src/core/a.ts",
                "import { x } from 'core/x';\nimport { s } from 'shell/session';\nimport { r } from 'react';\n",
            ),
            ("apps/web/src/core/x.ts", "export const x = 1;\n"),
            ("apps/web/src/shell/session.tsx", "export const s = 1;\n"),
        ]);
        assert_eq!(o.evidence, vec![Evidence::at("apps/web/src/core/a.ts", 2)]);
    }

    #[test]
    fn js_base_url_resolves_only_repo_paths() {
        let o = outward(&[
            ("tsconfig.json", r#"{"compilerOptions":{"baseUrl":"src"}}"#),
            ("src/core/a.ts", "import { r } from 'react';\n"),
            ("src/core/b.ts", "import { s } from 'shell';\n"),
            ("src/shell/index.ts", "export const s = 1;\n"),
        ]);
        assert_eq!(o.evidence, vec![Evidence::at("src/core/b.ts", 1)]);
    }

    #[test]
    fn ts_config_parsing() {
        let f = File::new(
            "web/tsconfig.app.json",
            r#"{"compilerOptions":{"baseUrl":".","paths":{"@/*":["src/*"]}}}"#,
        );
        assert_eq!(
            ts_paths(&f),
            Some(TsPaths {
                dir: "web".into(),
                base_url: Some("web".into()),
                paths: vec![("@/*".into(), "src/*".into())],
            })
        );
        assert_eq!(
            ts_paths(&File::new(
                "tsconfig.json",
                r#"{"compilerOptions":{"strict":true}}"#
            )),
            None
        );
        assert_eq!(ts_paths(&File::new("tsconfig.json", "not json")), None);
        assert!(is_ts_config(&File::new("a/jsconfig.json", "")));
        assert!(!is_ts_config(&File::new("tsconfig.ts", "")));
        let longest = TsPaths {
            dir: String::new(),
            base_url: None,
            paths: vec![
                ("@/*".into(), "src/*".into()),
                ("@/core/*".into(), "lib/core/*".into()),
            ],
        };
        let s = Snapshot::default();
        assert_eq!(longest.resolve("@/core/x", &s), Some("lib/core/x".into()));
        assert_eq!(longest.resolve("@/ui/x", &s), Some("src/ui/x".into()));
        assert_eq!(longest.resolve("react", &s), None);
    }

    #[test]
    fn rust_crate_and_super_paths() {
        let base = [
            ("src/lib.rs", "pub mod core;\npub mod shell;\n"),
            (
                "src/core/mod.rs",
                "pub mod checks;\nuse crate::core::checks::x;\n",
            ),
            (
                "src/core/checks/arch.rs",
                "use super::lexer::{Lang, strip};\nuse super::super::snapshot::File;\nuse crate::{core::a, shell::b};\n",
            ),
            (
                "src/core/checks/lexer.rs",
                "use super::super::super::shell::render;\n",
            ),
        ];
        let o = outward(&base);
        assert_eq!(
            o.evidence,
            vec![
                Evidence::at("src/core/checks/arch.rs", 3),
                Evidence::at("src/core/checks/lexer.rs", 1),
            ]
        );
        assert!(o.result.is_some_and(|r| (r - 2.0 / 3.0).abs() < 1e-9));
    }

    #[test]
    fn rust_core_crate_and_sibling_crates() {
        let o = outward(&[
            ("Cargo.toml", "[workspace]\nmembers = [\"crates/*\"]\n"),
            ("crates/core/Cargo.toml", "[package]\nname = \"app-core\"\n"),
            (
                "crates/shell/Cargo.toml",
                "[package]\nname = \"app-shell\"\n",
            ),
            (
                "crates/core/src/lib.rs",
                "use crate::model::X;\nuse app_shell::db;\n",
            ),
        ]);
        assert_eq!(o.evidence, vec![Evidence::at("crates/core/src/lib.rs", 2)]);
    }

    #[test]
    fn rust_inline_tests_are_ignored() {
        let o = outward(&[
            ("src/lib.rs", ""),
            (
                "src/core/a.rs",
                "pub fn a() {}\n#[cfg(test)]\nmod t { use crate::shell::x; }\n",
            ),
        ]);
        assert_eq!(o.result, Some(0.0));
    }

    #[test]
    fn python_relative_and_absolute_imports() {
        let o = outward(&[
            ("app/__init__.py", ""),
            ("app/domain/__init__.py", ""),
            (
                "app/domain/model.py",
                "from .rules import r\nfrom app.domain.money import M\nimport os\nfrom ..shell import db\n",
            ),
            ("app/domain/rules.py", "import app.api\n"),
        ]);
        assert_eq!(
            o.evidence,
            vec![
                Evidence::at("app/domain/model.py", 4),
                Evidence::at("app/domain/rules.py", 1),
            ]
        );
    }

    #[test]
    fn go_module_imports() {
        let o = outward(&[
            ("go.mod", "module example.com/app\n\ngo 1.23\n"),
            (
                "internal/core/order.go",
                "package core\nimport (\n\t\"strings\"\n\t\"example.com/app/internal/core/money\"\n\t\"example.com/app/internal/store\"\n)\n",
            ),
        ]);
        assert_eq!(o.evidence, vec![Evidence::at("internal/core/order.go", 5)]);
    }

    #[test]
    fn cargo_package_names() {
        let toml = "[workspace]\nmembers = []\n\n[package]\nname = \"app-core\"\n\n[dependencies]\nname = \"other\"\n";
        assert_eq!(cargo_package_name(toml).as_deref(), Some("app-core"));
        assert_eq!(cargo_package_name("[workspace]\nname = \"x\"\n"), None);
    }

    #[test]
    fn stem_core_root() {
        let o = outward(&[(
            "src/domain.ts",
            "import { m } from './domain/money';\nimport { u } from './util';\n",
        )]);
        assert_eq!(o.evidence, vec![Evidence::at("src/domain.ts", 2)]);
    }

    #[test]
    fn rust_nested_core_module_in_a_binary_crate() {
        let o = outward(&[
            ("src/main.rs", "mod app;\n"),
            (
                "src/app/core/a.rs",
                "use crate::app::core::b;\nuse crate::app::core;\n",
            ),
            ("src/app/core/b.rs", "use crate::app;\n"),
            ("src/app/core/c.rs", "use crate::app::shell::x;\n"),
        ]);
        assert_eq!(
            o.evidence,
            vec![
                Evidence::at("src/app/core/b.rs", 1),
                Evidence::at("src/app/core/c.rs", 1)
            ]
        );
    }

    #[test]
    fn rust_core_without_a_crate_root() {
        let o = outward(&[(
            "src/core/a.rs",
            "use crate::core::b;\nuse crate::shell::x;\n",
        )]);
        assert_eq!(o.evidence, vec![Evidence::at("src/core/a.rs", 2)]);
    }

    #[test]
    fn rust_super_paths_from_mod_files_and_back_into_the_core() {
        let o = outward(&[
            ("src/lib.rs", ""),
            (
                "src/core/checks/mod.rs",
                "use super::lexer;\nuse super::super::shell::render;\n",
            ),
            ("src/core/a.rs", "use super::super::core::b;\n"),
        ]);
        assert_eq!(o.evidence, vec![Evidence::at("src/core/checks/mod.rs", 2)]);
    }

    #[test]
    fn rust_own_crate_name_is_not_a_sibling() {
        let o = outward(&[
            ("Cargo.toml", "[package]\nname = \"app\"\n"),
            ("src/lib.rs", ""),
            ("src/core/a.rs", "pub fn f() -> app::core::X { todo!() }\n"),
        ]);
        assert_eq!(o.result, Some(0.0));
    }

    #[test]
    fn python_first_party_means_packages() {
        let o = outward(&[
            ("domain/model.py", "import adapters.db\n"),
            ("domain/rules.py", "import scripts.seed\n"),
            ("adapters/__init__.py", ""),
            ("scripts/seed.py", "x = 1\n"),
        ]);
        assert_eq!(o.evidence, vec![Evidence::at("domain/model.py", 1)]);
    }

    #[test]
    fn na_without_core() {
        assert_eq!(
            outward(&[("src/app.ts", "import x from '../y';\n")]).result,
            None
        );
    }

    #[test]
    fn sibling_core_directories_may_import_each_other() {
        let o = outward(&[
            (
                "packages/orders/core/index.ts",
                "export type Command = { id: string };\n",
            ),
            (
                "packages/orders/engine/decider.ts",
                "import type { Command } from '../core';\nimport { db } from '../shell/db';\n",
            ),
        ]);
        assert_eq!(
            o.evidence,
            vec![Evidence::at("packages/orders/engine/decider.ts", 2)]
        );

        let o = outward(&[
            ("src/lib.rs", ""),
            (
                "src/engine/mod.rs",
                "use crate::core::Command;\nuse super::core::Event;\nuse crate::shell::db;\n",
            ),
        ]);
        assert_eq!(o.evidence, vec![Evidence::at("src/engine/mod.rs", 3)]);
    }
}
