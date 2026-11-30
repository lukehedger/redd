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

use super::arch::{CORE_NAMES, core_code, core_sources, go_imports};
use super::lexer::Lang;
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
}

impl<'a> Repo<'a> {
    fn read(s: &'a Snapshot) -> Self {
        let mut npm = BTreeMap::new();
        let mut crates = BTreeMap::new();
        for f in s.files() {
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
        Repo { s, npm, crates }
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
    let dirs = &parts[..parts.len() - 1];
    if let Some(i) = dirs.iter().position(|d| CORE_NAMES.contains(d)) {
        return dirs[..=i].join("/");
    }
    let stem = f.name().split('.').next().unwrap_or("");
    join(parent(&f.path), stem)
}

fn first_outward(f: &File, lang: Lang, repo: &Repo) -> Option<usize> {
    let code = core_code(f.text(), lang);
    let root = core_root(f);
    match lang {
        Lang::Js => js_outward(f, &code, &root, repo),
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
    let outward = |spec: &str| -> bool {
        if spec.starts_with('.') {
            return !is_within(&normalize(&join(dir, spec)), root);
        }
        repo.npm.iter().any(|(name, pkg_dir)| {
            (spec == name || spec.starts_with(&format!("{name}/")))
                && Some(pkg_dir) != own
                && !is_within(pkg_dir, root)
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
        .filter(|(_, d)| Some(*d) != own_crate && !is_within(d, root))
        .filter_map(|(name, _)| Regex::new(&format!(r"(?:^|[^\w:]){}::", regex::escape(name))).ok())
        .collect();

    let crate_outward = |path: &str| -> bool {
        let Some(module) = &module else { return false };
        let segs: Vec<&str> = path.split("::").collect();
        segs.len() < module.len() || segs.iter().zip(module).any(|(a, b)| a != b)
    };
    let super_outward = |levels: usize, path: &str| -> bool {
        match levels.cmp(&(depth + 1)) {
            std::cmp::Ordering::Less => false,
            std::cmp::Ordering::Equal => {
                let core_name = root.rsplit('/').next().unwrap_or(root);
                first_segment(path) != core_name
            }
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
                return !is_within(&target, root);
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
        .find(|(_, p)| is_within(p, &module) && !is_within(p, &core_path))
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
    fn rust_crate_and_super_paths() {
        let base = [
            ("src/lib.rs", "pub mod core;\npub mod shell;\n"),
            (
                "src/core/mod.rs",
                "pub mod checks;\nuse crate::core::checks::x;\n",
            ),
            (
                "src/core/checks/arch.rs",
                "use super::lexer::Lang;\nuse super::super::snapshot::File;\nuse crate::{core::a, shell::b};\n",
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
    fn na_without_core() {
        assert_eq!(
            outward(&[("src/app.ts", "import x from '../y';\n")]).result,
            None
        );
    }
}
