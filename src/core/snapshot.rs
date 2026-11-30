//! An in-memory, read-only view of a repository. Built by the shell, consumed
//! by checks. Paths are relative to the repo root and use `/` separators.

use std::collections::BTreeMap;

use super::criteria::Criterion;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct File {
    pub path: String,
    pub size: u64,
    /// UTF-8 contents, or `None` for binary, oversized or unreadable files.
    pub text: Option<String>,
}

impl File {
    pub fn new(path: impl Into<String>, text: impl Into<String>) -> Self {
        let text = text.into();
        File {
            path: path.into(),
            size: text.len() as u64,
            text: Some(text),
        }
    }

    /// The final path component.
    pub fn name(&self) -> &str {
        self.path.rsplit('/').next().unwrap_or(&self.path)
    }

    /// Extension without the dot, if any.
    pub fn ext(&self) -> Option<&str> {
        let name = self.name();
        match name.rfind('.') {
            Some(0) | None => None,
            Some(i) => Some(&name[i + 1..]),
        }
    }

    /// Directory components, outermost first.
    pub fn dirs(&self) -> impl Iterator<Item = &str> {
        let mut parts: Vec<&str> = self.path.split('/').collect();
        parts.pop();
        parts.into_iter()
    }

    /// True if the file sits at the repo root.
    pub fn is_root(&self) -> bool {
        !self.path.contains('/')
    }

    pub fn text(&self) -> &str {
        self.text.as_deref().unwrap_or("")
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Snapshot {
    files: BTreeMap<String, File>,
}

impl Snapshot {
    pub fn new(files: impl IntoIterator<Item = File>) -> Self {
        Snapshot {
            files: files.into_iter().map(|f| (f.path.clone(), f)).collect(),
        }
    }

    /// Convenience constructor for text-only snapshots (used heavily in tests).
    pub fn from_texts<'a>(pairs: impl IntoIterator<Item = (&'a str, &'a str)>) -> Self {
        Snapshot::new(pairs.into_iter().map(|(p, t)| File::new(p, t)))
    }

    /// All files, sorted by path.
    pub fn files(&self) -> impl Iterator<Item = &File> {
        self.files.values()
    }

    pub fn get(&self, path: &str) -> Option<&File> {
        self.files.get(path)
    }

    pub fn exists(&self, path: &str) -> bool {
        self.files.contains_key(path)
    }

    /// Files under a directory prefix (no trailing slash).
    pub fn under<'a>(&'a self, dir: &'a str) -> impl Iterator<Item = &'a File> + 'a {
        let prefix = format!("{dir}/");
        self.files
            .range(prefix.clone()..)
            .take_while(move |(k, _)| k.starts_with(&prefix))
            .map(|(_, f)| f)
    }

    /// Files the criterion applies to (all files if it has no `applies`).
    pub fn scoped<'a>(&'a self, c: &'a Criterion) -> impl Iterator<Item = &'a File> + 'a {
        self.files().filter(move |f| c.applies_to(&f.path))
    }

    pub fn len(&self) -> usize {
        self.files.len()
    }

    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_parts() {
        let f = File::new("src/core/billing.ts", "");
        assert_eq!(f.name(), "billing.ts");
        assert_eq!(f.ext(), Some("ts"));
        assert_eq!(f.dirs().collect::<Vec<_>>(), vec!["src", "core"]);
        assert!(!f.is_root());
        assert_eq!(File::new(".env", "").ext(), None);
        assert!(File::new("README.md", "").is_root());
    }

    #[test]
    fn under_prefix() {
        let s = Snapshot::from_texts([
            ("docs/adr/1.md", ""),
            ("docs/adrx.md", ""),
            ("docs/a.md", ""),
        ]);
        let paths: Vec<_> = s.under("docs/adr").map(|f| f.path.as_str()).collect();
        assert_eq!(paths, vec!["docs/adr/1.md"]);
    }
}
