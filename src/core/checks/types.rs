//! `types.strict`: the share of languages in use that are type-checked in
//! strict mode. Rust and Go always are. TypeScript (and JavaScript with
//! `checkJs`) needs `"strict": true` in a tsconfig or jsconfig. Python needs
//! mypy's `strict` or pyright's `strict` mode.

use super::{Evidence, Outcome};
use crate::core::criteria::Criterion;
use crate::core::snapshot::{File, Snapshot};

const TS_EXTS: &[&str] = &["ts", "tsx", "mts", "cts"];
const JS_EXTS: &[&str] = &["js", "jsx", "mjs", "cjs"];

/// Tool config like `eslint.config.js` doesn't make a project a JS project.
fn is_config_script(f: &File) -> bool {
    let name = f.name();
    name.starts_with('.') || name.contains(".config.")
}

fn squashed(f: &File) -> String {
    f.text().chars().filter(|c| !c.is_whitespace()).collect()
}

fn is_ts_config(f: &File) -> bool {
    let name = f.name();
    (name.starts_with("tsconfig") || name.starts_with("jsconfig")) && name.ends_with(".json")
}

/// A strict tsconfig, or one that extends a strict shared config.
fn ts_strict(f: &File) -> bool {
    let t = squashed(f);
    t.contains("\"strict\":true") || t.contains("@tsconfig/strictest")
}

/// Returns `(typed, strict)` for JavaScript and TypeScript.
fn js_types(s: &Snapshot) -> (bool, bool) {
    let has_ts = s
        .files()
        .any(|f| f.ext().is_some_and(|e| TS_EXTS.contains(&e)));
    let configs: Vec<&File> = s.files().filter(|f| is_ts_config(f)).collect();
    let typed = has_ts
        || configs
            .iter()
            .any(|f| squashed(f).contains("\"checkJs\":true"));
    (typed, typed && configs.iter().any(|f| ts_strict(f)))
}

/// Returns `(typed, strict)` for Python.
fn python_types(s: &Snapshot) -> (bool, bool) {
    let mut typed = false;
    let mut strict = false;
    for f in s.files() {
        let t = squashed(f).to_ascii_lowercase();
        let pyright_strict = t.contains("typecheckingmode=\"strict\"")
            || t.contains("typecheckingmode=\"all\"")
            || t.contains("\"typecheckingmode\":\"strict\"");
        let mypy_strict = t.contains("strict=true");
        match f.name() {
            "mypy.ini" | ".mypy.ini" | "setup.cfg" if t.contains("[mypy]") => {
                typed = true;
                strict |= mypy_strict;
            }
            "pyrightconfig.json" => {
                typed = true;
                strict |= pyright_strict;
            }
            "pyproject.toml" => {
                let mypy = t.contains("[tool.mypy]");
                let pyright = t.contains("[tool.pyright]") || t.contains("[tool.basedpyright]");
                typed |= mypy || pyright;
                strict |= (mypy && mypy_strict) || (pyright && pyright_strict);
            }
            _ => {}
        }
    }
    (typed, strict)
}

pub fn strict(s: &Snapshot, c: &Criterion) -> Outcome {
    let scoped: Vec<&File> = s.scoped(c).collect();
    let first = |exts: &[&str]| -> Option<&File> {
        scoped
            .iter()
            .copied()
            .find(|f| f.ext().is_some_and(|e| exts.contains(&e)) && !is_config_script(f))
    };
    // (language, sample file, (typed?, strict?))
    let mut langs: Vec<(&str, &File, (bool, bool))> = Vec::new();
    for (name, exts) in [("rust", &["rs"][..]), ("go", &["go"][..])] {
        if let Some(f) = first(exts) {
            langs.push((name, f, (true, true)));
        }
    }
    let js_exts: Vec<&str> = TS_EXTS.iter().chain(JS_EXTS).copied().collect();
    if let Some(f) = first(&js_exts) {
        langs.push(("javascript", f, js_types(s)));
    }
    if let Some(f) = first(&["py", "pyi"]) {
        langs.push(("python", f, python_types(s)));
    }
    let strict = langs.iter().filter(|(_, _, (_, st))| *st).count();
    let lax: Vec<&(&str, &File, (bool, bool))> =
        langs.iter().filter(|(_, _, (_, st))| !st).collect();
    let out = Outcome::ratio(strict, langs.len());
    if lax.is_empty() {
        return out;
    }
    let names = |typed: bool| -> Vec<&str> {
        lax.iter()
            .filter(|(_, _, (t, _))| *t == typed)
            .map(|(n, _, _)| *n)
            .collect()
    };
    let notes: Vec<String> = [
        (false, "no type checking for"),
        (true, "type checking not strict for"),
    ]
    .iter()
    .filter(|(typed, _)| !names(*typed).is_empty())
    .map(|(typed, label)| format!("{label} {}", names(*typed).join(", ")))
    .collect();
    out.with_evidence(
        lax.iter()
            .map(|(_, f, _)| Evidence::file(&f.path))
            .collect(),
    )
    .with_note(notes.join("; "))
}

#[cfg(test)]
mod tests {
    use crate::core::checks::testing::run;

    #[test]
    fn strict_languages() {
        assert_eq!(
            run(
                "types.strict",
                &[],
                &[
                    ("src/main.rs", ""),
                    ("main.go", ""),
                    ("eslint.config.js", "")
                ]
            )
            .result,
            Some(1.0)
        );
        assert_eq!(run("types.strict", &[], &[("README.md", "")]).result, None);
        let ts = |cfg: &str| {
            run(
                "types.strict",
                &[],
                &[("web/app.ts", ""), ("tsconfig.json", cfg)],
            )
            .result
        };
        assert_eq!(
            ts("{ \"compilerOptions\": { \"strict\": true } }"),
            Some(1.0)
        );
        assert_eq!(
            ts("{ \"extends\": \"@tsconfig/strictest/tsconfig.json\" }"),
            Some(1.0)
        );
        assert_eq!(
            ts("{ \"compilerOptions\": { \"strict\": false } }"),
            Some(0.0)
        );
    }

    #[test]
    fn python_and_js_strictness_with_notes() {
        let o = run(
            "types.strict",
            &[],
            &[("app.py", ""), ("main.go", ""), ("web/app.js", "")],
        );
        assert!((o.result.unwrap() - 1.0 / 3.0).abs() < 1e-9);
        assert_eq!(
            o.note.as_deref(),
            Some("no type checking for javascript, python")
        );
        let py = |name: &str, cfg: &str| run("types.strict", &[], &[("app.py", ""), (name, cfg)]);
        assert_eq!(
            py("pyproject.toml", "[tool.mypy]\nstrict = true\n").result,
            Some(1.0)
        );
        assert_eq!(
            py(
                "pyproject.toml",
                "[tool.pyright]\ntypeCheckingMode = \"strict\"\n"
            )
            .result,
            Some(1.0)
        );
        assert_eq!(py("mypy.ini", "[mypy]\nstrict = True\n").result, Some(1.0));
        let o = py(
            "pyproject.toml",
            "[tool.mypy]\nwarn_unused_ignores = true\n",
        );
        assert_eq!(o.result, Some(0.0));
        assert_eq!(
            o.note.as_deref(),
            Some("type checking not strict for python")
        );
        let o = run(
            "types.strict",
            &[],
            &[
                ("a.js", ""),
                (
                    "jsconfig.json",
                    "{ \"compilerOptions\": { \"checkJs\": true, \"strict\": true } }",
                ),
            ],
        );
        assert_eq!(o.result, Some(1.0));
    }

    #[test]
    fn pyright_and_setup_cfg() {
        let py = |name: &str, cfg: &str| run("types.strict", &[], &[("app.py", ""), (name, cfg)]);
        assert_eq!(
            py("pyrightconfig.json", "{ \"typeCheckingMode\": \"strict\" }").result,
            Some(1.0)
        );
        assert_eq!(
            py(
                "pyproject.toml",
                "[tool.basedpyright]\ntypeCheckingMode = \"all\"\n"
            )
            .result,
            Some(1.0)
        );
        let o = py("pyrightconfig.json", "{ \"typeCheckingMode\": \"basic\" }");
        assert_eq!(
            o.note.as_deref(),
            Some("type checking not strict for python")
        );
        let o = py("pyproject.toml", "[tool.pyright]\ninclude = [\"src\"]\n");
        assert_eq!(
            o.note.as_deref(),
            Some("type checking not strict for python")
        );
        let o = py("setup.cfg", "[flake8]\nstrict = true\n");
        assert_eq!(o.note.as_deref(), Some("no type checking for python"));
        // Strict mypy does not make a lax pyright section strict, or the reverse.
        let o = py(
            "pyproject.toml",
            "[tool.pyright]\n\n[tool.other]\nstrict = true\n",
        );
        assert_eq!(o.result, Some(0.0));
    }

    #[test]
    fn dotfile_scripts_are_config() {
        let o = run(
            "types.strict",
            &[],
            &[("main.go", ""), (".eslintrc.cjs", "")],
        );
        assert_eq!(o.result, Some(1.0));
    }

    #[test]
    fn only_tsconfig_and_jsconfig_set_strictness() {
        let o = run(
            "types.strict",
            &[],
            &[
                ("web/app.ts", ""),
                ("package.json", "{ \"strict\": true }"),
                ("tsconfig-notes.md", "\"strict\": true"),
            ],
        );
        assert_eq!(o.result, Some(0.0));
        let o = run(
            "types.strict",
            &[],
            &[
                ("web/app.ts", ""),
                (
                    "tsconfig.base.json",
                    "{ \"compilerOptions\": { \"strict\": true } }",
                ),
            ],
        );
        assert_eq!(o.result, Some(1.0));
    }
}
