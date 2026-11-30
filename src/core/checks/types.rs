//! `types.static`: the share of languages in use that are statically
//! type-checked.

use super::{Evidence, Outcome};
use crate::core::criteria::Criterion;
use crate::core::snapshot::{File, Snapshot};

const TS_EXTS: &[&str] = &["ts", "tsx", "mts", "cts"];
const JS_EXTS: &[&str] = &["js", "jsx", "mjs", "cjs"];

/// Tool config like `eslint.config.js` doesn't make a project a JS project.
fn is_config_script(f: &File) -> bool {
    let name = f.name();
    name.starts_with('.')
        || name.contains(".config.")
        || name.ends_with("rc.js")
        || name.ends_with("rc.cjs")
}

fn js_typed(s: &Snapshot) -> bool {
    s.files()
        .any(|f| f.ext().is_some_and(|e| TS_EXTS.contains(&e)))
        || s.files().any(|f| {
            matches!(f.name(), "tsconfig.json" | "jsconfig.json")
                && f.text().replace(' ', "").contains("\"checkJs\":true")
        })
}

fn python_typed(s: &Snapshot) -> bool {
    s.files().any(|f| match f.name() {
        "mypy.ini" | ".mypy.ini" | "pyrightconfig.json" | "py.typed" => true,
        "pyproject.toml" => [
            "[tool.mypy]",
            "[tool.pyright]",
            "[tool.basedpyright]",
            "[tool.ty]",
        ]
        .iter()
        .any(|t| f.text().contains(t)),
        "setup.cfg" => f.text().contains("[mypy]"),
        _ => false,
    })
}

pub fn static_types(s: &Snapshot, c: &Criterion) -> Outcome {
    let scoped: Vec<&File> = s.scoped(c).collect();
    let first = |exts: &[&str]| -> Option<&File> {
        scoped
            .iter()
            .copied()
            .find(|f| f.ext().is_some_and(|e| exts.contains(&e)) && !is_config_script(f))
    };
    // (language, sample file, typed?)
    let mut langs: Vec<(&str, &File, bool)> = Vec::new();
    for (name, exts) in [("rust", &["rs"][..]), ("go", &["go"][..])] {
        if let Some(f) = first(exts) {
            langs.push((name, f, true));
        }
    }
    let js_exts: Vec<&str> = TS_EXTS.iter().chain(JS_EXTS).copied().collect();
    if let Some(f) = first(&js_exts) {
        langs.push(("javascript", f, js_typed(s)));
    }
    if let Some(f) = first(&["py", "pyi"]) {
        langs.push(("python", f, python_typed(s)));
    }
    let typed = langs.iter().filter(|(_, _, t)| *t).count();
    let untyped: Vec<&(&str, &File, bool)> = langs.iter().filter(|(_, _, t)| !t).collect();
    let out = Outcome::ratio(typed, langs.len()).with_evidence(
        untyped
            .iter()
            .map(|(_, f, _)| Evidence::file(&f.path))
            .collect(),
    );
    if untyped.is_empty() {
        out
    } else {
        let names: Vec<&str> = untyped.iter().map(|(n, _, _)| *n).collect();
        out.with_note(format!("no type checking for {}", names.join(", ")))
    }
}

#[cfg(test)]
mod tests {
    use crate::core::checks::testing::run;

    #[test]
    fn typed_languages() {
        assert_eq!(
            run(
                "types.static",
                &[],
                &[("src/main.rs", ""), ("web/app.ts", "")]
            )
            .result,
            Some(1.0)
        );
        assert_eq!(
            run(
                "types.static",
                &[],
                &[("src/main.rs", ""), ("eslint.config.js", "")]
            )
            .result,
            Some(1.0)
        );
        assert_eq!(run("types.static", &[], &[("README.md", "")]).result, None);
    }

    #[test]
    fn untyped_python_and_js() {
        let o = run(
            "types.static",
            &[],
            &[("app.py", ""), ("main.go", ""), ("web/app.js", "")],
        );
        assert!((o.result.unwrap() - 1.0 / 3.0).abs() < 1e-9);
        assert_eq!(
            o.note.as_deref(),
            Some("no type checking for javascript, python")
        );
        let o = run(
            "types.static",
            &[],
            &[
                ("app.py", ""),
                ("pyproject.toml", "[tool.mypy]\nstrict = true\n"),
            ],
        );
        assert_eq!(o.result, Some(1.0));
        let o = run(
            "types.static",
            &[],
            &[
                ("a.js", ""),
                (
                    "jsconfig.json",
                    "{ \"compilerOptions\": { \"checkJs\": true } }",
                ),
            ],
        );
        assert_eq!(o.result, Some(1.0));
    }
}
