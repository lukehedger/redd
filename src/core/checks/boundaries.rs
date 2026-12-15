use std::sync::LazyLock;

use globset::Glob;
use regex::Regex;
use toml::Value;

use super::{Evidence, Outcome};
use crate::core::criteria::Criterion;
use crate::core::snapshot::{File, Snapshot};

static FORBIDDEN: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"(?s)\bforbidden['"]?\s*[:=]\s*\[\s*\{\s*[^}\s]"#).unwrap());
static ESLINT_RULE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?s)['"]boundaries/[^'"]+['"]\s*:\s*\[\s*(?:['"](?:error|warn)['"]|[12])\s*,\s*(?:\{\s*[^}\s]|\[\s*\{)|['"]import/no-restricted-paths['"]\s*:\s*\[\s*(?:['"](?:error|warn)['"]|[12])\s*,\s*\{[^}]*\bzones\s*['"]?\s*:\s*\[\s*\{"#).unwrap()
});
static BIOME_RULE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?s)["']noRestrictedImports["']\s*:\s*\{[^}]*["'](?:paths|patterns)["']\s*:\s*[\[{]\s*[^}\]\s]"#).unwrap()
});
static DEPGUARD: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?m)^[ \t]*depguard:[ \t]*(?:#.*)?$").unwrap());
static GO_RULE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?m)^[ \t]*(?:deny|allow|packages):[ \t]*(?:\[[^\]\s][^\]]*\]|[^\s#\[]+|(?:#.*)?\n[ \t]+-[ \t]*\S)").unwrap()
});

fn uncomment(text: &str) -> String {
    text.lines()
        .filter(|line| {
            let line = line.trim_start();
            !line.starts_with("//") && !line.starts_with('#') && !line.starts_with('*')
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn config(f: &File) -> Option<bool> {
    let name = f.name();
    let text = uncomment(f.text());
    if name.starts_with(".dependency-cruiser.") || name == ".dependency-cruiser" {
        return Some(FORBIDDEN.is_match(&text));
    }
    if name.starts_with(".eslintrc") || name.starts_with("eslint.config.") {
        return Some(ESLINT_RULE.is_match(&text));
    }
    if matches!(name, "biome.json" | "biome.jsonc") {
        return Some(BIOME_RULE.is_match(&text));
    }
    if name == ".importlinter" {
        let mut contract = false;
        return Some(text.lines().any(|line| {
            let line = line.trim();
            if line.starts_with('[') {
                contract = line.starts_with("[importlinter:contract:") && line.ends_with(']');
            }
            contract
                && line
                    .split_once('=')
                    .is_some_and(|(key, value)| key.trim() == "type" && !value.trim().is_empty())
        }));
    }
    if name == "pyproject.toml" {
        let value = Value::Table(text.parse::<toml::Table>().ok()?);
        let config = value.get("tool")?.get("importlinter")?;
        return Some(
            config
                .get("contracts")
                .and_then(Value::as_array)
                .is_some_and(|c| {
                    c.iter().any(|contract| {
                        contract
                            .get("type")
                            .and_then(Value::as_str)
                            .is_some_and(|t| !t.is_empty())
                    })
                }),
        );
    }
    if matches!(name, ".golangci.yml" | ".golangci.yaml") {
        let m = DEPGUARD.find(&text)?;
        let block = &text[m.end()..];
        let indent = text[m.start()..m.end()]
            .chars()
            .take_while(|c| *c == ' ' || *c == '\t')
            .count();
        let block = block
            .lines()
            .skip(1)
            .take_while(|line| {
                line.trim().is_empty()
                    || line.chars().take_while(|c| *c == ' ' || *c == '\t').count() > indent
            })
            .collect::<Vec<_>>()
            .join("\n");
        return Some(GO_RULE.is_match(&block));
    }
    None
}

fn normalize(base: &str, path: &str) -> Option<String> {
    let mut parts = Vec::new();
    for part in base.split('/').chain(path.split('/')) {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            _ => parts.push(part),
        }
    }
    Some(parts.join("/"))
}

fn cargo_layers(s: &Snapshot) -> Option<bool> {
    let root = Value::Table(s.get("Cargo.toml")?.text().parse::<toml::Table>().ok()?);
    let workspace = root.get("workspace")?;
    let members = workspace.get("members")?.as_array()?;
    let excludes = workspace.get("exclude").and_then(Value::as_array);
    let matches = |patterns: &[Value], dir: &str| {
        patterns
            .iter()
            .filter_map(Value::as_str)
            .any(|pattern| Glob::new(pattern).is_ok_and(|g| g.compile_matcher().is_match(dir)))
    };
    let crates: Vec<_> = s
        .files()
        .filter_map(|f| {
            let dir = f.path.strip_suffix("/Cargo.toml")?;
            if !matches(members, dir) || excludes.is_some_and(|e| matches(e, dir)) {
                return None;
            }
            let value = Value::Table(f.text().parse::<toml::Table>().ok()?);
            let name = value
                .get("package")?
                .get("name")?
                .as_str()?
                .to_ascii_lowercase();
            Some((dir, name, value))
        })
        .collect();
    let core = crates.iter().find(|(_, name, _)| {
        name.split(['-', '_'])
            .any(|p| matches!(p, "core" | "domain" | "engine"))
    })?;
    let shells: Vec<_> = crates.iter().filter(|(dir, _, _)| dir != &core.0).collect();
    if shells.is_empty() {
        return Some(false);
    }
    let paths = |dir: &str, value: &Value| -> Vec<String> {
        let mut sections = vec![value];
        if let Some(targets) = value.get("target").and_then(Value::as_table) {
            sections.extend(targets.values());
        }
        sections
            .into_iter()
            .flat_map(|section| {
                ["dependencies", "dev-dependencies", "build-dependencies"]
                    .iter()
                    .filter_map(move |key| section.get(key).and_then(Value::as_table))
            })
            .flat_map(|deps| deps.iter())
            .filter_map(|(name, dep)| {
                if dep.get("workspace").and_then(Value::as_bool) == Some(true) {
                    let path = workspace
                        .get("dependencies")?
                        .get(name)?
                        .get("path")?
                        .as_str()?;
                    normalize("", path)
                } else {
                    normalize(dir, dep.get("path")?.as_str()?)
                }
            })
            .collect()
    };
    let core_paths = paths(core.0, &core.2);
    let outward = shells
        .iter()
        .any(|shell| core_paths.iter().any(|path| path == shell.0));
    let inward = shells
        .iter()
        .any(|shell| paths(shell.0, &shell.2).iter().any(|path| path == core.0));
    Some(!outward && inward)
}

pub fn enforced(s: &Snapshot, _: &Criterion) -> Outcome {
    let mut partial = Vec::new();
    for f in s.files() {
        if let Some(has_rules) = config(f) {
            if has_rules {
                return Outcome::present().with_evidence(vec![Evidence::file(&f.path)]);
            }
            partial.push(Evidence::file(&f.path));
        }
    }
    if let Some(layers) = cargo_layers(s) {
        if layers {
            return Outcome::present().with_evidence(vec![Evidence::file("Cargo.toml")]);
        }
        partial.push(Evidence::file("Cargo.toml"));
    }
    if partial.is_empty() {
        Outcome::absent("no boundary enforcement configuration")
    } else {
        Outcome::value(0.5)
            .with_evidence(partial)
            .with_note("no boundary rules found")
    }
}

#[cfg(test)]
mod tests {
    use crate::core::checks::testing::run;

    #[test]
    fn detects_boundary_tools_and_empty_configs() {
        let check = |path, text| run("arch.boundaries_enforced", &[], &[(path, text)]).result;
        assert_eq!(run("arch.boundaries_enforced", &[], &[]).result, Some(0.0));
        assert_eq!(
            check(
                ".dependency-cruiser.cjs",
                "module.exports = { forbidden: [{ name: 'no-core' }] }"
            ),
            Some(1.0)
        );
        assert_eq!(
            check(
                ".dependency-cruiser.js",
                "module.exports = { forbidden: [] }"
            ),
            Some(0.5)
        );
        assert_eq!(
            check(
                ".dependency-cruiser.json",
                r#"{"forbidden":[{"name":"layers"}]}"#
            ),
            Some(1.0)
        );
        assert_eq!(
            check(".dependency-cruiser.json", r#"{"forbidden":[{}]}"#),
            Some(0.5)
        );
        for prefix in ["//", "#", "*"] {
            let commented = format!("{prefix} forbidden: [{{name: 'not a rule'}}]\nforbidden: []");
            assert_eq!(
                run(
                    "arch.boundaries_enforced",
                    &[],
                    &[(".dependency-cruiser.js", &commented)]
                )
                .result,
                Some(0.5)
            );
        }
        assert_eq!(
            check(
                "eslint.config.js",
                "rules: { 'import/no-restricted-paths': ['error', { zones: [{ target: './core', from: './shell' }] }] }"
            ),
            Some(1.0)
        );
        assert_eq!(
            check(
                "eslint.config.js",
                "rules: { 'boundaries/element-types': ['error', [{ from: 'core' }]] }"
            ),
            Some(1.0)
        );
        assert_eq!(
            check(
                "eslint.config.js",
                "rules: { 'import/no-restricted-paths': ['error', { zones: [] }] }"
            ),
            Some(0.5)
        );
        assert_eq!(check(".eslintrc.json", "{}"), Some(0.5));
        assert_eq!(
            check(
                "biome.json",
                r#"{"linter":{"rules":{"style":{"noRestrictedImports":{"options":{"paths":{"foo":"no"}}}}}}}"#
            ),
            Some(1.0)
        );
        assert_eq!(
            check(
                ".importlinter",
                "[importlinter:contract:layers]\nname = Layers\ntype = layers"
            ),
            Some(1.0)
        );
        for text in [
            "[importlinter]\ntype = layers",
            "[other]\ntype = layers",
            "[importlinter:contract:layers\ntype = layers",
            "[importlinter:contract:layers]\ntype =",
            "[importlinter:contract:layers]\nname = layers",
            "[importlinter:contract:layers]\n[other]\ntype = layers",
        ] {
            assert_eq!(check(".importlinter", text), Some(0.5));
        }
        assert_eq!(
            check(
                "pyproject.toml",
                "[tool.importlinter]\nroot_package = 'app'\n[[tool.importlinter.contracts]]\nname = 'layers'\ntype = 'layers'"
            ),
            Some(1.0)
        );
        assert_eq!(check("pyproject.toml", "[tool.other]\nx = 1"), Some(0.0));
        assert_eq!(
            check(
                ".golangci.yml",
                "linters-settings:\n  depguard:\n    rules:\n      main:\n        deny:\n          - pkg: foo"
            ),
            Some(1.0)
        );
        assert_eq!(
            check(".golangci.yml", "linters:\n  enable:\n    - depguard"),
            Some(0.0)
        );
        assert_eq!(
            check(
                ".golangci.yml",
                "linters:\n  settings:\n    depguard:\n      rules: {}\n    other:\n      allow:\n        - pkg"
            ),
            Some(0.5)
        );
    }

    #[test]
    fn rust_workspace_requires_inward_dependencies() {
        let root = "[workspace]\nmembers = ['crates/*']";
        let core = "[package]\nname = 'app-core'\nversion = '0.1.0'";
        let shell = "[package]\nname = 'app-shell'\nversion = '0.1.0'\n[dependencies]\napp-core = { path = '../core' }";
        let check = |core| {
            run(
                "arch.boundaries_enforced",
                &[],
                &[
                    ("Cargo.toml", root),
                    ("crates/core/Cargo.toml", core),
                    ("crates/shell/Cargo.toml", shell),
                ],
            )
            .result
        };
        assert_eq!(check(core), Some(1.0));
        assert_eq!(
            check("[package]\nname='app-core'\n[dependencies]\nshell={path='../shell'}"),
            Some(0.5)
        );
        assert_eq!(
            run("arch.boundaries_enforced", &[], &[("Cargo.toml", root)]).result,
            Some(0.0)
        );
    }

    #[test]
    fn rust_workspace_resolves_inherited_and_target_dependencies() {
        let root = "[workspace]\nmembers=['crates/*']\n[workspace.dependencies]\ncore={path='crates/core',package='app-core'}\napi={path='crates/api'}";
        let shell =
            "[package]\nname='app-api'\n[target.'cfg(unix)'.dependencies]\ncore.workspace=true";
        let core = "[package]\nname='app-core'";
        let check = |core| {
            run(
                "arch.boundaries_enforced",
                &[],
                &[
                    ("Cargo.toml", root),
                    ("crates/core/Cargo.toml", core),
                    ("crates/api/Cargo.toml", shell),
                ],
            )
            .result
        };
        assert_eq!(check(core), Some(1.0));
        assert_eq!(
            check("[package]\nname='app-core'\n[dependencies]\napi.workspace=true"),
            Some(0.5)
        );
    }
}
