use std::sync::LazyLock;

use globset::Glob;
use regex::Regex;
use toml::Value;

use super::{Evidence, Outcome};
use crate::core::criteria::Criterion;
use crate::core::snapshot::{File, Snapshot};

static FORBIDDEN: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?s)\bforbidden\s*[:=]\s*\[\s*(?:\{|['"])"#).unwrap()
});
static ESLINT_RULE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?s)['"](?:boundaries/[^'"]+|import/no-restricted-paths)['"]\s*:\s*(?:\[\s*['"](?:error|warn)['"]\s*,\s*\{|[12]\s*,\s*\{)"#).unwrap()
});
static BIOME_RULE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?s)["']noRestrictedImports["']\s*:\s*\{[^}]*["'](?:paths|patterns)["']\s*:\s*[\[{]\s*[^}\]\s]"#).unwrap()
});
static DEPGUARD: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?m)^\s*depguard:\s*(?:#.*)?$").unwrap()
});
static GO_RULE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?m)^\s*(?:deny|allow|packages):\s*(?:\[[^\]\s]|$)").unwrap()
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
        return Some(text.lines().any(|line| {
            let line = line.trim();
            line.starts_with("[importlinter:") && line.ends_with(']')
        }));
    }
    if name == "pyproject.toml" {
        let value = Value::Table(text.parse::<toml::Table>().ok()?);
        let config = value.get("tool")?.get("importlinter")?;
        return Some(
            config.get("contracts").and_then(Value::as_array).is_some_and(|c| !c.is_empty()),
        );
    }
    if matches!(name, ".golangci.yml" | ".golangci.yaml") {
        if !DEPGUARD.is_match(&text) {
            return None;
        }
        return Some(GO_RULE.is_match(&text));
    }
    None
}

fn normalize(base: &str, path: &str) -> Option<String> {
    let mut parts = Vec::new();
    for part in base.split('/').chain(path.split('/')) {
        match part {
            "" | "." => {}
            ".." => { parts.pop()?; }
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
    let matches = |patterns: &[Value], dir: &str| patterns.iter().filter_map(Value::as_str)
        .any(|pattern| Glob::new(pattern).is_ok_and(|g| g.compile_matcher().is_match(dir)));
    let crates: Vec<_> = s.files().filter_map(|f| {
        let dir = f.path.strip_suffix("/Cargo.toml")?;
        if !matches(members, dir) || excludes.is_some_and(|e| matches(e, dir)) {
            return None;
        }
        let value = Value::Table(f.text().parse::<toml::Table>().ok()?);
        let name = value.get("package")?.get("name")?.as_str()?.to_ascii_lowercase();
        Some((dir, name, value))
    }).collect();
    let core = crates.iter().find(|(_, name, _)| name.split(['-', '_']).any(|p| matches!(p, "core" | "domain" | "engine")))?;
    let shells: Vec<_> = crates.iter().filter(|(_, name, _)| name.split(['-', '_']).any(|p| matches!(p, "shell" | "adapter" | "adapters" | "infra" | "infrastructure"))).collect();
    if shells.is_empty() {
        return Some(false);
    }
    let paths = |dir: &str, value: &Value| -> Vec<String> {
        ["dependencies", "dev-dependencies", "build-dependencies"].iter()
            .filter_map(|key| value.get(key).and_then(Value::as_table))
            .flat_map(|deps| deps.values())
            .filter_map(|dep| dep.get("path").and_then(Value::as_str))
            .filter_map(|path| normalize(dir, path))
            .collect()
    };
    let core_paths = paths(core.0, &core.2);
    let outward = shells.iter().any(|shell| core_paths.iter().any(|path| path == shell.0));
    let inward = shells.iter().any(|shell| paths(shell.0, &shell.2).iter().any(|path| path == core.0));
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
        Outcome::value(0.5).with_evidence(partial).with_note("no boundary rules found")
    }
}

#[cfg(test)]
mod tests {
    use crate::core::checks::testing::run;

    #[test]
    fn detects_boundary_tools_and_empty_configs() {
        let check = |path, text| run("arch.boundaries_enforced", &[], &[(path, text)]).result;
        assert_eq!(run("arch.boundaries_enforced", &[], &[]).result, Some(0.0));
        assert_eq!(check(".dependency-cruiser.cjs", "module.exports = { forbidden: [{ name: 'no-core' }] }"), Some(1.0));
        assert_eq!(check(".dependency-cruiser.js", "module.exports = { forbidden: [] }"), Some(0.5));
        assert_eq!(check("eslint.config.js", "rules: { 'import/no-restricted-paths': ['error', { zones: [] }] }"), Some(1.0));
        assert_eq!(check(".eslintrc.json", "{}"), Some(0.5));
        assert_eq!(check("biome.json", r#"{"linter":{"rules":{"style":{"noRestrictedImports":{"options":{"paths":{"foo":"no"}}}}}}}"#), Some(1.0));
        assert_eq!(check(".importlinter", "[importlinter:contract:layers]\nname = Layers\ntype = layers"), Some(1.0));
        assert_eq!(check("pyproject.toml", "[tool.importlinter]\nroot_package = 'app'\n[[tool.importlinter.contracts]]\nname = 'layers'\ntype = 'layers'"), Some(1.0));
        assert_eq!(check("pyproject.toml", "[tool.other]\nx = 1"), Some(0.0));
        assert_eq!(check(".golangci.yml", "linters-settings:\n  depguard:\n    rules:\n      main:\n        deny:\n          - pkg: foo"), Some(1.0));
        assert_eq!(check(".golangci.yml", "linters:\n  enable:\n    - depguard"), Some(0.0));
    }

    #[test]
    fn rust_workspace_requires_inward_dependencies() {
        let root = "[workspace]\nmembers = ['crates/*']";
        let core = "[package]\nname = 'app-core'\nversion = '0.1.0'";
        let shell = "[package]\nname = 'app-shell'\nversion = '0.1.0'\n[dependencies]\napp-core = { path = '../core' }";
        let check = |core| run("arch.boundaries_enforced", &[], &[("Cargo.toml", root), ("crates/core/Cargo.toml", core), ("crates/shell/Cargo.toml", shell)]).result;
        assert_eq!(check(core), Some(1.0));
        assert_eq!(check("[package]\nname='app-core'\n[dependencies]\nshell={path='../shell'}"), Some(0.5));
        assert_eq!(run("arch.boundaries_enforced", &[], &[("Cargo.toml", root)]).result, Some(0.0));
    }
}
