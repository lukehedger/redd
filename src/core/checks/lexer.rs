//! A small lexer that blanks out comments (and, where imports don't use
//! strings, string literals) so checks don't match code-like text inside them.
//! It can also return the comments alone, for checks that look for markers
//! such as lint suppressions. Line structure is preserved, so line numbers
//! stay valid.

use std::sync::LazyLock;

use regex::Regex;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lang {
    Rust,
    /// JavaScript and TypeScript.
    Js,
    Go,
    Python,
    /// JavaScript or TypeScript in the script blocks of a `.vue`, `.svelte`
    /// or `.astro` component, and in Astro's frontmatter.
    Markup,
}

impl Lang {
    pub fn of(path: &str) -> Option<Lang> {
        let ext = path.rsplit('/').next()?.rsplit_once('.')?.1;
        match ext {
            "rs" => Some(Lang::Rust),
            "ts" | "tsx" | "mts" | "cts" | "js" | "jsx" | "mjs" | "cjs" => Some(Lang::Js),
            "go" => Some(Lang::Go),
            "py" | "pyi" => Some(Lang::Python),
            "vue" | "svelte" | "astro" => Some(Lang::Markup),
            _ => None,
        }
    }

    /// JS and Go import modules by string, so their strings are kept.
    fn keeps_strings(self) -> bool {
        matches!(self, Lang::Js | Lang::Go | Lang::Markup)
    }
}

struct Lexer {
    c: Vec<char>,
    i: usize,
    /// Code, with comments (and maybe strings) blanked.
    out: String,
    /// Comments only, with everything else blanked.
    com: String,
}

fn blank_of(ch: char) -> char {
    if ch == '\n' { '\n' } else { ' ' }
}

impl Lexer {
    fn peek(&self, k: usize) -> Option<char> {
        self.c.get(self.i + k).copied()
    }

    fn keep(&mut self) {
        let ch = self.c[self.i];
        self.out.push(ch);
        self.com.push(blank_of(ch));
        self.i += 1;
    }

    fn blank(&mut self) {
        let ch = blank_of(self.c[self.i]);
        self.out.push(ch);
        self.com.push(ch);
        self.i += 1;
    }

    /// A comment character: blanked in the code, kept in the comments.
    fn comment(&mut self) {
        let ch = self.c[self.i];
        self.out.push(blank_of(ch));
        self.com.push(ch);
        self.i += 1;
    }

    fn emit(&mut self, keep: bool) {
        if keep { self.keep() } else { self.blank() }
    }

    fn line_comment(&mut self) {
        while self.i < self.c.len() && self.c[self.i] != '\n' {
            self.comment();
        }
    }

    fn block_comment(&mut self, nested: bool) {
        let mut depth = 0;
        while self.i < self.c.len() {
            if self.peek(0) == Some('/') && self.peek(1) == Some('*') {
                depth += 1;
                self.comment();
                self.comment();
            } else if self.peek(0) == Some('*') && self.peek(1) == Some('/') {
                depth -= 1;
                self.comment();
                self.comment();
                if depth == 0 || !nested {
                    return;
                }
            } else {
                self.comment();
            }
        }
    }

    /// Consumes a string whose opening `quote` (of `qlen` chars) is at `i`.
    fn string(&mut self, quote: &[char], escapes: bool, single_line: bool, keep: bool) {
        for _ in 0..quote.len() {
            self.keep();
        }
        while self.i < self.c.len() {
            if self.c[self.i..].starts_with(quote) {
                for _ in 0..quote.len() {
                    self.keep();
                }
                return;
            }
            match self.c[self.i] {
                '\\' if escapes => {
                    self.emit(keep);
                    if self.i < self.c.len() {
                        self.emit(keep);
                    }
                }
                '\n' if single_line => return,
                _ => self.emit(keep),
            }
        }
    }

    fn prev_is_ident(&self) -> bool {
        self.i > 0 && (self.c[self.i - 1].is_alphanumeric() || self.c[self.i - 1] == '_')
    }

    /// Rust raw string `r"…"`, `r#"…"#`, `br#"…"#` starting at `i`.
    fn rust_raw_string(&mut self) -> bool {
        if self.prev_is_ident() {
            return false;
        }
        let mut j = self.i;
        if self.c.get(j) == Some(&'b') {
            j += 1;
        }
        if self.c.get(j) != Some(&'r') {
            return false;
        }
        j += 1;
        let hashes = self.c[j..].iter().take_while(|&&ch| ch == '#').count();
        if self.c.get(j + hashes) != Some(&'"') {
            return false;
        }
        let mut close = vec!['"'];
        close.extend(std::iter::repeat_n('#', hashes));
        while self.i <= j + hashes {
            self.keep();
        }
        while self.i < self.c.len() {
            if self.c[self.i..].starts_with(&close) {
                for _ in 0..close.len() {
                    self.keep();
                }
                return true;
            }
            self.blank();
        }
        true
    }

    /// Rust `'a'` / `'\n'` char literals; leaves lifetimes alone.
    fn rust_quote(&mut self) {
        let is_char = matches!(
            (self.peek(1), self.peek(2)),
            (Some('\\'), _) | (Some(_), Some('\''))
        );
        if is_char {
            self.string(&['\''], true, true, false);
        } else {
            self.keep();
        }
    }
}

/// Returns `src` with comments blanked, and string contents blanked for
/// languages that don't import by string.
pub fn strip(src: &str, lang: Lang) -> String {
    lex(src, lang).out
}

/// Returns only the comments in `src`, with code and strings blanked.
pub fn comments(src: &str, lang: Lang) -> String {
    lex(src, lang).com
}

static SCRIPT_BLOCK: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?is)<script\b[^>]*>(.*?)</script\s*>").unwrap());
static FRONTMATTER: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?s)\A---[^\n]*\n(.*?)\n---").unwrap());

/// `src` with everything outside its script blocks and frontmatter blanked,
/// so line and column positions stay the same.
pub fn script_blocks(src: &str) -> String {
    let keep: Vec<(usize, usize)> = SCRIPT_BLOCK
        .captures_iter(src)
        .chain(FRONTMATTER.captures(src))
        .filter_map(|m| m.get(1))
        .map(|m| (m.start(), m.end()))
        .collect();
    src.char_indices()
        .map(|(i, ch)| {
            if keep.iter().any(|&(a, b)| i >= a && i < b) {
                ch
            } else {
                blank_of(ch)
            }
        })
        .collect()
}

fn lex(src: &str, lang: Lang) -> Lexer {
    if lang == Lang::Markup {
        return lex(&script_blocks(src), Lang::Js);
    }
    let mut lx = Lexer {
        c: src.chars().collect(),
        i: 0,
        out: String::with_capacity(src.len()),
        com: String::with_capacity(src.len()),
    };
    let keep = lang.keeps_strings();
    while lx.i < lx.c.len() {
        let (a, b) = (lx.c[lx.i], lx.peek(1));
        match (lang, a, b) {
            (Lang::Python, '#', _) => lx.line_comment(),
            (Lang::Python, '"' | '\'', _) => {
                if b == Some(a) && lx.peek(2) == Some(a) {
                    lx.string(&[a, a, a], true, false, keep);
                } else {
                    lx.string(&[a], true, true, keep);
                }
            }
            (Lang::Python, ..) => lx.keep(),
            (_, '/', Some('/')) => lx.line_comment(),
            (_, '/', Some('*')) => lx.block_comment(lang == Lang::Rust),
            (Lang::Rust, 'r' | 'b', _) => {
                if !lx.rust_raw_string() {
                    lx.keep();
                }
            }
            (Lang::Rust, '\'', _) => lx.rust_quote(),
            (_, '"', _) => lx.string(&['"'], true, false, keep),
            (Lang::Js, '\'', _) => lx.string(&['\''], true, true, keep),
            (Lang::Js, '`', _) => lx.string(&['`'], true, false, keep),
            (Lang::Go, '`', _) => lx.string(&['`'], false, false, keep),
            (Lang::Go, '\'', _) => lx.string(&['\''], true, true, keep),
            _ => lx.keep(),
        }
    }
    lx
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_languages() {
        assert_eq!(Lang::of("a/b.rs"), Some(Lang::Rust));
        assert_eq!(Lang::of("x.tsx"), Some(Lang::Js));
        assert_eq!(Lang::of("x.py"), Some(Lang::Python));
        assert_eq!(Lang::of("main.go"), Some(Lang::Go));
        assert_eq!(Lang::of("src/App.vue"), Some(Lang::Markup));
        assert_eq!(Lang::of("src/routes/+page.svelte"), Some(Lang::Markup));
        assert_eq!(Lang::of("src/pages/index.astro"), Some(Lang::Markup));
        assert_eq!(Lang::of("README.md"), None);
        assert_eq!(Lang::of("Makefile"), None);
    }

    #[test]
    fn rust_strips_comments_and_strings() {
        let src = "let a = \"std::fs\"; // std::fs\n/* outer /* std::net */ still */ use x;\nlet r = r#\"std::env\"#;";
        let out = strip(src, Lang::Rust);
        assert!(!out.contains("std::"), "{out}");
        assert!(out.contains("use x;"));
        assert_eq!(out.lines().count(), 3);
    }

    #[test]
    fn rust_lifetimes_and_chars() {
        let out = strip(
            "fn f<'a>(x: &'a str) -> char { '\"' }\nlet y = \"s\";",
            Lang::Rust,
        );
        assert!(out.contains("fn f<'a>(x: &'a str)"));
        assert!(out.contains("let y = \" \";"), "{out}");
    }

    #[test]
    fn js_keeps_strings_but_not_comments() {
        let out = strip(
            "import fs from 'node:fs'; // import x from 'http'\nconst u = \"http://x\";",
            Lang::Js,
        );
        assert!(out.contains("'node:fs'"));
        assert!(!out.contains("'http'"));
        assert!(out.contains("\"http://x\""));
    }

    #[test]
    fn python_strings_and_comments() {
        let out = strip(
            "x = 'import os'  # import os\n\"\"\"\nimport sys\n\"\"\"\nimport re",
            Lang::Python,
        );
        assert!(!out.contains("import os"));
        assert!(!out.contains("import sys"));
        assert!(out.contains("import re"));
        assert_eq!(out.lines().count(), 5);
    }

    #[test]
    fn comments_only() {
        let src = "let a = \"// x\"; // keep me\n/* and me */ let b = 1;";
        let out = comments(src, Lang::Rust);
        assert!(out.contains("// keep me"));
        assert!(out.contains("/* and me */"));
        assert!(!out.contains("let"));
        assert!(!out.contains("// x"));
        assert_eq!(out.lines().count(), 2);
        assert!(comments("x = 1  # noqa\n", Lang::Python).contains("# noqa"));
    }

    #[test]
    fn unterminated_tokens_do_not_panic() {
        assert_eq!(strip("/* open", Lang::Js), "       ");
        assert_eq!(strip("x = \"\"\"open", Lang::Python), "x = \"\"\"    ");
        assert_eq!(strip("let s = r#\"open", Lang::Rust), "let s = r#\"    ");
    }

    #[test]
    fn trailing_escape_and_raw_string_after_a_space() {
        assert_eq!(strip("x = \"a\\", Lang::Python), "x = \"  ");
        assert_eq!(strip(" r#\"a\"b\"#", Lang::Rust), " r#\"   \"#");
    }

    #[test]
    fn script_blocks_keep_exactly_the_script() {
        assert_eq!(script_blocks("<script>x</script>"), "        x         ");
    }

    #[test]
    fn single_line_strings_end_at_the_newline() {
        let out = strip("x = 'abc\nimport os\n", Lang::Python);
        assert_eq!(out, "x = '   \nimport os\n");
        let out = strip("x = ''\nimport os\n", Lang::Python);
        assert!(out.contains("import os"), "{out}");
    }

    #[test]
    fn rust_raw_string_prefixes() {
        assert_eq!(strip("r#\"a\"b\"#;", Lang::Rust), "r#\"   \"#;");
        assert_eq!(strip("br#\"a\"b\"#", Lang::Rust), "br#\"   \"#");
        // After an identifier character, `r` does not start a raw string.
        assert_eq!(strip("xr#\"a\"b\"#", Lang::Rust), "xr#\" \"b\" ");
        assert_eq!(strip("_r#\"a\"b\"#", Lang::Rust), "_r#\" \"b\" ");
    }

    #[test]
    fn language_specific_tokens() {
        assert!(strip("x = a // b  # c\nimport os\n", Lang::Python).contains("a // b"));
        let js = "const a = '// x'; f();";
        assert_eq!(strip(js, Lang::Js), js);
        let tpl = "const u = `//x`; f();";
        assert_eq!(strip(tpl, Lang::Js), tpl);
        assert!(strip("/* a /* b */ f() */", Lang::Js).contains("f()"));
        let go = strip("c := '\"' // import \"os\"\nx := 1", Lang::Go);
        assert!(!go.contains("import"), "{go}");
    }

    #[test]
    fn markup_keeps_only_scripts() {
        let vue = "<template>\n  <a href=\"//x\">it's fetch(url)</a>\n</template>\n<script setup lang=\"ts\">\nconst r = await fetch(url); // @ts-ignore\n</script>\n";
        let code = strip(vue, Lang::Markup);
        assert_eq!(code.lines().count(), vue.lines().count());
        assert!(!code.lines().nth(1).unwrap().contains("fetch"), "{code}");
        assert!(code.lines().nth(4).unwrap().contains("await fetch(url);"));
        assert!(
            comments(vue, Lang::Markup)
                .lines()
                .nth(4)
                .unwrap()
                .contains("@ts-ignore")
        );
        let astro = "---\nimport db from '../shell/db';\n---\n<h1>{title}</h1>\n<script>\nconsole.log(1)\n</script>\n";
        let code = strip(astro, Lang::Markup);
        assert!(code.lines().nth(1).unwrap().contains("import db"));
        assert!(!code.contains("<h1>"));
        assert!(code.lines().nth(5).unwrap().contains("console.log(1)"));
        assert_eq!(script_blocks("<p>no script</p>"), "                ");
    }

    #[test]
    fn go_raw_strings() {
        let out = strip(
            "s := `a \\` // a comment\nt := `// not a comment`\nimport \"os\"",
            Lang::Go,
        );
        assert!(!out.contains("// a comment"));
        assert!(out.contains("// not a comment"));
        assert!(out.contains("import \"os\""));
    }
}
