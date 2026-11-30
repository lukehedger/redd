//! `docs.readme` and `docs.adr`.

use super::{Evidence, Outcome};
use crate::core::criteria::Criterion;
use crate::core::snapshot::Snapshot;

const ADR_DIRS: &[&str] = &[
    "docs/adr",
    "docs/adrs",
    "docs/decisions",
    "docs/architecture/decisions",
    "doc/adr",
    "adr",
    "adrs",
];

pub fn readme(s: &Snapshot, c: &Criterion) -> Outcome {
    let found = s.scoped(c).find(|f| {
        let lower = f.path.to_ascii_lowercase();
        f.is_root() && (lower == "readme" || lower.starts_with("readme."))
    });
    match found {
        Some(f) if f.text().trim().is_empty() => {
            Outcome::absent("README is empty").with_evidence(vec![Evidence::file(&f.path)])
        }
        Some(f) => Outcome::present().with_evidence(vec![Evidence::file(&f.path)]),
        None => Outcome::absent("no README at the repo root"),
    }
}

pub fn adr(s: &Snapshot, c: &Criterion) -> Outcome {
    let found: Vec<Evidence> = ADR_DIRS
        .iter()
        .flat_map(|d| s.under(d))
        .filter(|f| c.applies_to(&f.path))
        .map(|f| Evidence::file(&f.path))
        .collect();
    if found.is_empty() {
        return Outcome::absent("no architecture decision records (docs/adr/)");
    }
    Outcome::present().with_evidence(found)
}

#[cfg(test)]
mod tests {
    use crate::core::checks::testing::run;

    #[test]
    fn readme() {
        assert_eq!(
            run("docs.readme", &[], &[("README.md", "# x\n")]).result,
            Some(1.0)
        );
        assert_eq!(
            run("docs.readme", &[], &[("readme.rst", "x")]).result,
            Some(1.0)
        );
        assert_eq!(
            run("docs.readme", &[], &[("README.md", "\n")]).result,
            Some(0.0)
        );
        assert_eq!(
            run("docs.readme", &[], &[("docs/README.md", "x")]).result,
            Some(0.0)
        );
    }

    #[test]
    fn adr() {
        assert_eq!(
            run("docs.adr", &[], &[("docs/adr/0001-x.md", "x")]).result,
            Some(1.0)
        );
        assert_eq!(
            run("docs.adr", &[], &[("docs/adr.md", "x")]).result,
            Some(0.0)
        );
    }
}
