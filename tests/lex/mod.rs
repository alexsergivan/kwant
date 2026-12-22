//! A small Rust lexer shared by the source-scan tests (copied from host_git_calls_test.rs).
#![allow(dead_code)]

use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq)]
pub enum T {
    Ident(String),
    Str(String),
    Punct(String),
    Other,
}

#[derive(Debug, Clone)]
pub struct Tok {
    pub t: T,
    pub line: usize,
}

/// A small Rust lexer: comments dropped (nested block comments too), string, raw string, byte
/// and char literals read whole, so nothing inside a comment or a string looks like code.
pub fn lex(src: &str) -> Vec<Tok> {
    let b: Vec<char> = src.chars().collect();
    let (mut i, mut line, mut out) = (0usize, 1usize, Vec::new());
    let ident_start = |c: char| c == '_' || c.is_alphabetic();
    let ident_char = |c: char| c == '_' || c.is_alphanumeric();
    while i < b.len() {
        let c = b[i];
        if c == '\n' {
            line += 1;
            i += 1;
        } else if c.is_whitespace() {
            i += 1;
        } else if c == '/' && b.get(i + 1) == Some(&'/') {
            while i < b.len() && b[i] != '\n' {
                i += 1;
            }
        } else if c == '/' && b.get(i + 1) == Some(&'*') {
            let mut depth = 0;
            while i < b.len() {
                if b[i] == '/' && b.get(i + 1) == Some(&'*') {
                    depth += 1;
                    i += 2;
                } else if b[i] == '*' && b.get(i + 1) == Some(&'/') {
                    depth -= 1;
                    i += 2;
                    if depth == 0 {
                        break;
                    }
                } else {
                    if b[i] == '\n' {
                        line += 1;
                    }
                    i += 1;
                }
            }
        } else if let Some((value, len, lines)) = string_at(&b, i) {
            out.push(Tok { t: T::Str(value), line });
            line += lines;
            i += len;
        } else if c == '\'' {
            // A char literal ('x', '\n', '\'', '\u{1F600}') or a lifetime ('a)
            let close = if b.get(i + 1) == Some(&'\\') {
                (i + 2..b.len().min(i + 12)).find(|&j| b[j] == '\'' && j > i + 2)
            } else if b.get(i + 2) == Some(&'\'') {
                Some(i + 2)
            } else {
                None
            };
            match close {
                Some(j) => {
                    out.push(Tok { t: T::Other, line });
                    i = j + 1;
                }
                None => {
                    i += 1;
                    while i < b.len() && ident_char(b[i]) {
                        i += 1;
                    }
                    out.push(Tok { t: T::Other, line });
                }
            }
        } else if ident_start(c) {
            let s = i;
            if c == 'r' && b.get(i + 1) == Some(&'#') && b.get(i + 2).is_some_and(|&c| ident_start(c)) {
                i += 2;
            }
            let from = i;
            while i < b.len() && ident_char(b[i]) {
                i += 1;
            }
            let _ = s;
            out.push(Tok { t: T::Ident(b[from..i].iter().collect()), line });
        } else if c.is_ascii_digit() {
            while i < b.len() && (ident_char(b[i]) || b[i] == '.' && b.get(i + 1).is_some_and(|c| c.is_ascii_digit())) {
                i += 1;
            }
            out.push(Tok { t: T::Other, line });
        } else {
            let two: String = b[i..b.len().min(i + 2)].iter().collect();
            let p = if ["::", "=>", "==", "!=", "->", "&&", "||"].contains(&two.as_str()) { two } else { c.to_string() };
            i += p.chars().count();
            out.push(Tok { t: T::Punct(p), line });
        }
    }
    out
}

/// A string literal starting at `i` ("…", b"…", c"…", r"…", r#"…"#, br#"…"#): its rough value,
/// its length in chars and the newlines in it.
pub fn string_at(b: &[char], i: usize) -> Option<(String, usize, usize)> {
    let mut j = i;
    if matches!(b.get(j), Some('b') | Some('c')) {
        j += 1;
    }
    let raw = b.get(j) == Some(&'r');
    if raw {
        j += 1;
    }
    let mut hashes = 0;
    while raw && b.get(j) == Some(&'#') {
        hashes += 1;
        j += 1;
    }
    if b.get(j) != Some(&'"') {
        return None;
    }
    // A prefix letter must not be the end of an identifier (`abr"…"` isn't a literal start)
    if i > 0 && (b[i - 1] == '_' || b[i - 1].is_alphanumeric()) && j > i {
        return None;
    }
    j += 1;
    let (mut value, mut lines) = (String::new(), 0);
    while j < b.len() {
        let c = b[j];
        if c == '\n' {
            lines += 1;
        }
        if !raw && c == '\\' {
            if let Some(&n) = b.get(j + 1) {
                value.push(match n {
                    'n' => '\n',
                    't' => '\t',
                    '0' => '\0',
                    other => other,
                });
                if n == '\n' {
                    lines += 1;
                }
            }
            j += 2;
            continue;
        }
        if c == '"' && (0..hashes).all(|k| b.get(j + 1 + k) == Some(&'#')) {
            return Some((value, j + 1 + hashes - i, lines));
        }
        value.push(c);
        j += 1;
    }
    None
}

pub fn is_p(t: Option<&Tok>, p: &str) -> bool {
    matches!(t, Some(Tok { t: T::Punct(x), .. }) if x == p)
}

pub fn is_i(t: Option<&Tok>, s: &str) -> bool {
    matches!(t, Some(Tok { t: T::Ident(x), .. }) if x == s)
}

/// Index of the innermost group (`(`, `[` or `{`) still open at `k`.
pub fn open_group(toks: &[Tok], k: usize) -> Option<usize> {
    let mut depth = 0i32;
    for j in (0..k).rev() {
        if let T::Punct(p) = &toks[j].t {
            match p.as_str() {
                ")" | "]" | "}" => depth += 1,
                "(" | "[" | "{" if depth == 0 => return Some(j),
                "(" | "[" | "{" => depth -= 1,
                _ => {}
            }
        }
    }
    None
}

/// For a match arm's value at `k`: `NAME` when the match is `let NAME = match … {` (or
/// `let mut NAME`). Anything else (a match returned, passed or assigned elsewhere) is `None`.
pub fn match_binding(toks: &[Tok], k: usize) -> Option<String> {
    let body = open_group(toks, k)?;
    if !is_p(toks.get(body), "{") {
        return None;
    }
    // Back over the scrutinee (parentheses and all) to `match`
    let mut depth = 0i32;
    let mut j = body;
    let kw = loop {
        j = j.checked_sub(1)?;
        match &toks[j].t {
            T::Punct(p) if p == ")" || p == "]" => depth += 1,
            T::Punct(p) if p == "(" || p == "[" => depth -= 1,
            T::Punct(p) if depth == 0 && (p == "{" || p == "}" || p == ";") => return None,
            T::Ident(m) if depth == 0 && m == "match" => break j,
            _ => {}
        }
    };
    if !is_p(toks.get(kw.checked_sub(1)?), "=") {
        return None;
    }
    let name = kw.checked_sub(2)?;
    let T::Ident(n) = &toks[name].t else { return None };
    let before = name.checked_sub(1).and_then(|b| toks.get(b));
    (is_i(before, "let") || (is_i(before, "mut") && is_i(toks.get(name.checked_sub(2)?), "let"))).then(|| n.clone())
}

/// Index of the token closing the group opened at `open` (`(`, `[` or `{`).
pub fn close_of(toks: &[Tok], open: usize) -> usize {
    let mut depth = 0i32;
    for (k, t) in toks.iter().enumerate().skip(open) {
        if let T::Punct(p) = &t.t {
            match p.as_str() {
                "(" | "[" | "{" => depth += 1,
                ")" | "]" | "}" => {
                    depth -= 1;
                    if depth == 0 {
                        return k;
                    }
                }
                _ => {}
            }
        }
    }
    toks.len() - 1
}

/// Whether the attribute tokens (inside `#[…]`) make the next item test-only: `test`,
/// `tokio::test` (any `…::test`), `cfg(test)`, `cfg(all(test, …))`. `cfg(not(test))` doesn't.
pub fn test_attr(inner: &[Tok]) -> bool {
    let last_is_test = matches!(inner.last(), Some(Tok { t: T::Ident(x), .. }) if x == "test")
        && inner.iter().all(|t| matches!(&t.t, T::Ident(_)) || matches!(&t.t, T::Punct(p) if p == "::"));
    if last_is_test {
        return true;
    }
    if !is_i(inner.first(), "cfg") {
        return false;
    }
    inner.iter().enumerate().any(|(k, t)| t.t == T::Ident("test".into()) && !(k >= 2 && is_i(inner.get(k - 2), "not")))
}

/// The tokens of non-test code, and the `mod name;` declarations that are test-only.
pub fn strip_tests(toks: Vec<Tok>) -> (Vec<Tok>, Vec<String>) {
    let (mut out, mut test_mods) = (Vec::new(), Vec::new());
    let mut i = 0;
    // `#![cfg(test)]` at the top: the whole file is test code
    if is_p(toks.first(), "#") && is_p(toks.get(1), "!") && is_p(toks.get(2), "[") {
        let end = close_of(&toks, 2);
        if test_attr(&toks[3..end]) {
            return (Vec::new(), Vec::new());
        }
    }
    while i < toks.len() {
        if is_p(toks.get(i), "#") && is_p(toks.get(i + 1), "[") {
            let end = close_of(&toks, i + 1);
            if test_attr(&toks[i + 2..end]) {
                // Skip any further attributes, then the item: to its `;` or its `{…}`
                let mut k = end + 1;
                while is_p(toks.get(k), "#") && is_p(toks.get(k + 1), "[") {
                    k = close_of(&toks, k + 1) + 1;
                }
                let item_start = k;
                let mut depth = 0i32;
                while k < toks.len() {
                    match &toks[k].t {
                        T::Punct(p) if p == "(" || p == "[" => depth += 1,
                        T::Punct(p) if p == ")" || p == "]" => depth -= 1,
                        T::Punct(p) if p == ";" && depth == 0 => break,
                        T::Punct(p) if p == "{" => {
                            k = close_of(&toks, k);
                            break;
                        }
                        _ => {}
                    }
                    k += 1;
                }
                // `mod name;` (optionally `pub`): that file is test code
                let item: Vec<&Tok> = toks[item_start..k.min(toks.len())].iter().collect();
                if let Some(pos) = item.iter().position(|t| t.t == T::Ident("mod".into())) {
                    if let Some(Tok { t: T::Ident(name), .. }) = item.get(pos + 1) {
                        if is_p(toks.get(k), ";") {
                            test_mods.push(name.clone());
                        }
                    }
                }
                i = k + 1;
                continue;
            }
        }
        out.push(toks[i].clone());
        i += 1;
    }
    (out, test_mods)
}

/// Every `.rs` file under `dir`.
pub fn rs_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        let p = e.path();
        if p.is_dir() {
            rs_files(&p, out);
        } else if p.extension().is_some_and(|x| x == "rs") {
            out.push(p);
        }
    }
}

/// One fn with a body in non-test code: its name and the token range of its `{…}` body.
#[derive(Debug, Clone)]
pub struct Func {
    pub name: String,
    pub start: usize,
    pub end: usize,
}

/// Every fn with a body in `toks` (nested ones too).
pub fn fns(toks: &[Tok]) -> Vec<Func> {
    let mut out = Vec::new();
    for i in 0..toks.len() {
        if !is_i(toks.get(i), "fn") {
            continue;
        }
        let Some(Tok { t: T::Ident(name), .. }) = toks.get(i + 1) else { continue };
        let mut depth = 0i32;
        let mut k = i + 2;
        while k < toks.len() {
            match &toks[k].t {
                T::Punct(p) if p == "(" || p == "[" || p == "<" => depth += 1,
                T::Punct(p) if p == ")" || p == "]" || p == ">" => depth -= 1,
                T::Punct(p) if p == ";" && depth <= 0 => break,
                T::Punct(p) if p == "{" && depth <= 0 => {
                    out.push(Func { name: name.clone(), start: k, end: close_of(toks, k) });
                    break;
                }
                _ => {}
            }
            k += 1;
        }
    }
    out
}

/// The innermost fn whose body holds token `k`.
pub fn enclosing(fns: &[Func], k: usize) -> Option<&Func> {
    fns.iter().filter(|f| f.start <= k && k <= f.end).min_by_key(|f| f.end - f.start)
}

/// Non-test tokens of every `.rs` file under `src/`, keyed by path relative to `src/`. A file
/// declared as a test-only module (`#[cfg(test)] mod x;`) is left out.
pub fn src_files() -> Vec<(String, Vec<Tok>)> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut paths = Vec::new();
    rs_files(&root, &mut paths);
    paths.sort();
    let mut files = Vec::new();
    let mut test_mods = std::collections::BTreeSet::new();
    for p in &paths {
        let rel = p.strip_prefix(&root).unwrap().to_string_lossy().replace('\\', "/");
        let (toks, mods) = strip_tests(lex(&std::fs::read_to_string(p).unwrap()));
        let dir = rel.rsplit_once('/').map(|(d, _)| d.to_string()).unwrap_or_default();
        let stem = rel.trim_end_matches(".rs").trim_end_matches("/mod").to_string();
        for m in mods {
            let base = if rel.ends_with("mod.rs") || rel == "lib.rs" || rel == "main.rs" { dir.clone() } else { stem.clone() };
            test_mods.insert(if base.is_empty() { m } else { format!("{base}/{m}") });
        }
        files.push((rel, toks));
    }
    files
        .into_iter()
        .filter(|(rel, _)| {
            let stem = rel.trim_end_matches(".rs").trim_end_matches("/mod");
            !test_mods.iter().any(|m| stem == m || stem.starts_with(&format!("{m}/")))
        })
        .collect()
}
