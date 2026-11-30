//! `secrets.committed`: credentials or private keys are committed.
//! Measures presence, so criteria use it with a `NOT` level.

use std::sync::LazyLock;

use regex::Regex;

use super::{Evidence, Outcome};
use crate::core::criteria::Criterion;
use crate::core::snapshot::{File, Snapshot};

/// `.env.<suffix>` files that conventionally hold placeholders.
const ENV_TEMPLATES: &[&str] = &[
    "example",
    "sample",
    "template",
    "dist",
    "defaults",
    "schema",
    "test.example",
];

const KEY_FILES: &[&str] = &["id_rsa", "id_dsa", "id_ecdsa", "id_ed25519"];

static SECRET: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r"-----BEGIN (?:RSA |EC |DSA |OPENSSH |PGP |ENCRYPTED )?PRIVATE KEY(?: BLOCK)?-----",
        r"|\b(?:AKIA|ASIA)[0-9A-Z]{16}\b",
        r"|\bgh[pousr]_[A-Za-z0-9]{36,}\b",
        r"|\bgithub_pat_[A-Za-z0-9_]{22,}\b",
        r"|\bxox[abprs]-[A-Za-z0-9-]{10,}\b",
        r"|\b[rs]k_live_[A-Za-z0-9]{20,}\b",
        r"|\bsk-ant-[A-Za-z0-9_-]{20,}",
        r"|\bsk-(?:proj-)?[A-Za-z0-9]{40,}\b",
    ))
    .unwrap()
});

/// Google API keys. Firebase web config holds one that is public by design,
/// so a key in a file that configures Firebase does not count.
static GOOGLE_KEY: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\bAIza[0-9A-Za-z_-]{35}\b").unwrap());

fn configures_firebase(text: &str) -> bool {
    text.contains("firebaseapp.com")
        || text.contains("initializeApp")
        || text.contains("firebaseConfig")
}

fn is_secret_file(f: &File) -> bool {
    let name = f.name();
    let env = name == ".env"
        || name
            .strip_prefix(".env.")
            .is_some_and(|sfx| !ENV_TEMPLATES.contains(&sfx));
    env || KEY_FILES.contains(&name)
}

pub fn committed(s: &Snapshot, c: &Criterion) -> Outcome {
    let mut found = Vec::new();
    for f in s.scoped(c) {
        if is_secret_file(f) {
            found.push(Evidence::file(&f.path));
            continue;
        }
        let firebase = configures_firebase(f.text());
        for (i, line) in f.text().lines().enumerate() {
            if SECRET.is_match(line) || (!firebase && GOOGLE_KEY.is_match(line)) {
                found.push(Evidence::at(&f.path, i + 1));
            }
        }
    }
    if found.is_empty() {
        return Outcome::value(0.0);
    }
    Outcome::present()
        .with_evidence(found)
        .with_note("possible secret")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::checks::testing::run;

    // Built at runtime so this repo never contains a literal secret.
    fn fake_aws() -> String {
        format!("{}{}", "AKIA", "ABCDEFGHIJKLMNOP")
    }

    #[test]
    fn finds_secrets() {
        let key = format!("-----BEGIN {}-----\n", "RSA PRIVATE KEY");
        let cfg = format!("region = 'eu'\naws_key = '{}'\n", fake_aws());
        let o = run(
            "secrets.committed",
            &[],
            &[
                ("deploy/key.pem", &key),
                ("config.py", &cfg),
                (".env", "X=1"),
            ],
        );
        assert_eq!(o.result, Some(1.0));
        assert_eq!(
            o.evidence,
            vec![
                Evidence::file(".env"),
                Evidence::at("config.py", 2),
                Evidence::at("deploy/key.pem", 1)
            ]
        );
    }

    #[test]
    fn google_keys_outside_firebase_config() {
        let key = format!("{}{}", "AIza", "B".repeat(35));
        let maps = format!("const MAPS_KEY = '{key}';\n");
        let o = run("secrets.committed", &[], &[("src/maps.ts", &maps)]);
        assert_eq!(o.evidence, vec![Evidence::at("src/maps.ts", 1)]);
        let firebase = format!(
            "const firebaseConfig = {{\n  apiKey: '{key}',\n  authDomain: 'demo.firebaseapp.com',\n}};\n"
        );
        let o = run("secrets.committed", &[], &[("src/firebase.ts", &firebase)]);
        assert_eq!(o.result, Some(0.0));
        let init = format!("initializeApp({{ apiKey: '{key}' }});\n");
        assert_eq!(
            run("secrets.committed", &[], &[("src/fb.ts", &init)]).result,
            Some(0.0)
        );
    }

    #[test]
    fn clean_repo_and_templates() {
        let o = run(
            "secrets.committed",
            &[],
            &[
                (".env.example", "X="),
                ("src/a.rs", "let k = std::env::var(\"KEY\");"),
            ],
        );
        assert_eq!(o.result, Some(0.0));
        assert!(o.evidence.is_empty());
    }
}
