//! Files in a task's folder that aren't the work (approve-clears-itself, Oleks Dec 7): a coding
//! tool's own session state, and what the folder's `.gitignore` files or `.git/info/exclude`
//! ignore. They never count as task-owned, so they never make a verdict stale (contract §9.5),
//! never go into a run's changed paths, and the Time Machine never puts them back.
//!
//! The folder is written by the task's bots, so its ignore files are untrusted input: they are
//! read from the task's first `before_run` checkpoint (no run can hide its own or a later run's
//! work by writing a `.gitignore`), with caps on their size and number, and matching has a work budget. Past any
//! cap a path is *not* ignored: it counts as work, as it did before.

use super::checkpoints::Manifest;
use std::collections::HashMap;
use std::path::Path;

/// Folders a coding tool kwant drives rewrites on its own while a session is open, never the
/// work: matched as any folder of the path. Only clear session state belongs here; folders a bot
/// may write on purpose (`.claude/` skills or settings, say) don't.
pub const TOOL_STATE: [&str; 1] = [".remember"];

/// The largest `.gitignore` or `.git/info/exclude` read, in bytes.
pub const IGNORE_FILE_MAX: u64 = 64 * 1024;
/// `.gitignore` files read per folder; past it none are.
pub const MAX_IGNORE_FILES: usize = 200;
/// Rules in all of them together; past it none are used.
pub const MAX_RULES: usize = 2_000;
/// The longest pattern; a longer one makes the whole set unused.
pub const MAX_PATTERN: usize = 256;
/// Matching work (pattern tokens × path characters) one [`NotWork`] does before it stops
/// ignoring anything more: about 35,000 changed files with ordinary rules, well under a second
/// on a background thread.
pub const MATCH_BUDGET: usize = 200_000_000;

/// Whether `path` is inside one of the [`TOOL_STATE`] folders.
pub fn tool_state(path: &str) -> bool {
    let mut parts = path.split('/');
    parts.next_back();
    parts.any(|p| TOOL_STATE.contains(&p))
}

/// What isn't the work in one folder: the built-in [`TOOL_STATE`] and its ignore rules.
#[derive(Debug, Default)]
pub struct NotWork {
    rules: Vec<Rule>,
    budget: usize,
    dirs: HashMap<String, bool>,
}

impl NotWork {
    /// Only the built-in [`TOOL_STATE`] folders.
    pub fn built_in() -> Self {
        Self::default()
    }

    /// The built-in folders and the rules `m` recorded: its `.git/info/exclude` lines and its
    /// `.gitignore` files, read from their blobs in `blobs`. A cap passed or a blob gone means no
    /// rules at all (fail safe: nothing more is ignored).
    pub fn of(blobs: &Path, m: &Manifest) -> Self {
        let mut files: Vec<(&str, &super::checkpoints::Entry)> = m
            .files
            .iter()
            .filter_map(|e| {
                let base = match e.path.rsplit_once('/') {
                    Some((dir, ".gitignore")) => &e.path[..dir.len() + 1],
                    None if e.path == ".gitignore" => "",
                    _ => return None,
                };
                Some((base, e))
            })
            .collect();
        if files.len() > MAX_IGNORE_FILES {
            return Self::built_in();
        }
        // git's precedence: exclude lowest, then shallower .gitignore files, then deeper ones;
        // the last rule that matches decides
        files.sort_by_key(|(base, _)| (base.matches('/').count(), base.to_string()));
        let mut rules = Vec::new();
        for line in &m.exclude {
            match Rule::parse(line, "") {
                Ok(Some(r)) => rules.push(r),
                Ok(None) => {}
                Err(()) => return Self::built_in(),
            }
        }
        for (base, e) in files {
            if e.bytes > IGNORE_FILE_MAX || !super::checkpoints::safe_rel(&e.path) {
                return Self::built_in();
            }
            let Ok(text) = std::fs::read(blobs.join(&e.sha256)) else { return Self::built_in() };
            if text.len() as u64 > IGNORE_FILE_MAX {
                return Self::built_in();
            }
            for line in String::from_utf8_lossy(&text).lines() {
                match Rule::parse(line, base) {
                    Ok(Some(r)) => rules.push(r),
                    Ok(None) => {}
                    Err(()) => return Self::built_in(),
                }
            }
        }
        if rules.len() > MAX_RULES {
            return Self::built_in();
        }
        Self { rules, budget: MATCH_BUDGET, dirs: HashMap::new() }
    }

    /// Whether `path` (a file, `/`-separated, relative to the folder) isn't the work.
    pub fn ignores(&mut self, path: &str) -> bool {
        if tool_state(path) {
            return true;
        }
        if self.rules.is_empty() {
            return false;
        }
        // A folder that is ignored can't have a file in it re-included (git's rule)
        let mut at = 0;
        while let Some(i) = path[at..].find('/') {
            let dir = &path[..at + i];
            let ignored = match self.dirs.get(dir) {
                Some(d) => *d,
                None => {
                    let d = self.decide(dir, true);
                    self.dirs.insert(dir.to_string(), d);
                    d
                }
            };
            if ignored {
                return true;
            }
            at += i + 1;
        }
        self.decide(path, false)
    }

    /// The last rule that matches `path` decides; none matching means not ignored. Out of budget,
    /// nothing is ignored.
    fn decide(&mut self, path: &str, is_dir: bool) -> bool {
        let chars: Vec<char> = path.chars().collect();
        let mut out = false;
        for r in self.rules.iter().rev() {
            if r.dir_only && !is_dir {
                continue;
            }
            let Some(rel) = path.strip_prefix(r.base.as_str()) else { continue };
            if rel.is_empty() {
                continue;
            }
            let skip = chars.len() - rel.chars().count();
            let subject: &[char] = if r.anchored {
                &chars[skip..]
            } else {
                let name = rel.rsplit('/').next().unwrap_or(rel);
                &chars[chars.len() - name.chars().count()..]
            };
            let cost = (r.tokens.len() + 1) * (subject.len() + 1);
            if cost > self.budget {
                self.budget = 0;
                self.rules.clear();
                return false;
            }
            self.budget -= cost;
            if glob(&r.tokens, subject) {
                out = !r.negate;
                break;
            }
        }
        out
    }
}

#[derive(Debug, Clone, PartialEq)]
enum Tok {
    Lit(char),
    /// `?`: one character but `/`.
    One,
    /// `*`: any run of characters but `/`.
    Star,
    /// `[...]`: one character (never `/`) in (or, negated, not in) the ranges.
    Class(Vec<(char, char)>, bool),
    /// A leading `**/` or a middle `/**/`'s `**/`: zero or more whole folders.
    Dirs,
    /// A trailing `/**`'s `**`: anything at all.
    All,
}

#[derive(Debug, Clone)]
struct Rule {
    /// The folder of the `.gitignore` it came from, with a trailing `/` (empty for the top).
    base: String,
    tokens: Vec<Tok>,
    negate: bool,
    dir_only: bool,
    /// Matched against the whole path below `base`, else against the last name only.
    anchored: bool,
}

impl Rule {
    /// One line of an ignore file: `Ok(None)` for a blank line or comment, `Err` for a pattern
    /// over [`MAX_PATTERN`].
    fn parse(line: &str, base: &str) -> Result<Option<Rule>, ()> {
        let line = line.strip_suffix('\r').unwrap_or(line);
        // Trailing spaces go unless escaped
        let mut end = line.len();
        while end > 0 && line.as_bytes()[end - 1] == b' ' && !(end >= 2 && line.as_bytes()[end - 2] == b'\\') {
            end -= 1;
        }
        let mut p = &line[..end];
        if p.is_empty() || p.starts_with('#') {
            return Ok(None);
        }
        if p.chars().count() > MAX_PATTERN {
            return Err(());
        }
        let negate = p.starts_with('!');
        if negate {
            p = &p[1..];
        }
        let dir_only = p.ends_with('/') && !p.ends_with("\\/");
        if dir_only {
            p = &p[..p.len() - 1];
        }
        let anchored = p.contains('/');
        let p = p.strip_prefix('/').unwrap_or(p);
        if p.is_empty() {
            return Ok(None);
        }
        Ok(Some(Rule { base: base.to_string(), tokens: tokens(p), negate, dir_only, anchored }))
    }
}

fn tokens(p: &str) -> Vec<Tok> {
    let c: Vec<char> = p.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < c.len() {
        match c[i] {
            '\\' if i + 1 < c.len() => {
                out.push(Tok::Lit(c[i + 1]));
                i += 2;
            }
            '*' if i + 1 < c.len() && c[i + 1] == '*' => {
                let at_start = i == 0 || c[i - 1] == '/';
                let then = c.get(i + 2).copied();
                match (at_start, then) {
                    (true, Some('/')) => {
                        out.push(Tok::Dirs);
                        i += 3;
                    }
                    (true, None) => {
                        out.push(Tok::All);
                        i += 2;
                    }
                    // Any other `**` is a plain `*`
                    _ => {
                        out.push(Tok::Star);
                        i += 2;
                    }
                }
            }
            '*' => {
                out.push(Tok::Star);
                i += 1;
            }
            '?' => {
                out.push(Tok::One);
                i += 1;
            }
            '[' => match class(&c[i + 1..]) {
                Some((t, used)) => {
                    out.push(t);
                    i += 1 + used;
                }
                None => {
                    out.push(Tok::Lit('['));
                    i += 1;
                }
            },
            ch => {
                out.push(Tok::Lit(ch));
                i += 1;
            }
        }
    }
    out
}

/// A `[...]` class after its `[`: the token and how many characters it used (through `]`), or
/// `None` when it never closes.
fn class(c: &[char]) -> Option<(Tok, usize)> {
    let mut i = 0;
    let negate = matches!(c.first(), Some('!' | '^'));
    if negate {
        i += 1;
    }
    let mut ranges = Vec::new();
    let first = i;
    while i < c.len() {
        if c[i] == ']' && i > first {
            return Some((Tok::Class(ranges, negate), i + 1));
        }
        let lo = if c[i] == '\\' && i + 1 < c.len() {
            i += 1;
            c[i]
        } else {
            c[i]
        };
        if i + 2 < c.len() && c[i + 1] == '-' && c[i + 2] != ']' {
            ranges.push((lo, c[i + 2]));
            i += 3;
        } else {
            ranges.push((lo, lo));
            i += 1;
        }
    }
    None
}

/// Whether `t` matches all of `s`: bottom-up over the tokens, two rows of `s.len() + 1`.
fn glob(t: &[Tok], s: &[char]) -> bool {
    let m = s.len();
    // next[j]: t[i+1..] matches s[j..]
    let mut next = vec![false; m + 1];
    next[m] = true;
    let mut row = vec![false; m + 1];
    for tok in t.iter().rev() {
        // `q`: for Dirs, s[j..] starts with one or more whole folders after which the rest
        // matches (this row)
        let mut q = false;
        for j in (0..=m).rev() {
            let here = j < m;
            row[j] = match tok {
                Tok::Lit(ch) => here && s[j] == *ch && next[j + 1],
                Tok::One => here && s[j] != '/' && next[j + 1],
                Tok::Class(ranges, negate) => here && s[j] != '/' && ranges.iter().any(|(a, b)| (*a..=*b).contains(&s[j])) != *negate && next[j + 1],
                Tok::Star => next[j] || (here && s[j] != '/' && row[j + 1]),
                Tok::All => next[j] || (here && row[j + 1]),
                Tok::Dirs => {
                    // At a `/` the folders so far end: what follows matches, or more folders do
                    q = here && if s[j] == '/' { row[j + 1] } else { q };
                    next[j] || q
                }
            };
        }
        std::mem::swap(&mut row, &mut next);
    }
    next[0]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::server::missions::checkpoints::Entry;

    fn set(rules: &[(&str, &str)]) -> NotWork {
        let mut out = NotWork { budget: MATCH_BUDGET, ..Default::default() };
        for (base, text) in rules {
            for line in text.lines() {
                if let Some(r) = Rule::parse(line, base).unwrap() {
                    out.rules.push(r);
                }
            }
        }
        out
    }

    #[test]
    fn a_tools_session_folder_is_never_the_work_but_claude_is() {
        let mut n = NotWork::built_in();
        for p in [".remember/tmp/capture-alive", ".remember/logs/memory-2026-12-07.log", "app/.remember/x"] {
            assert!(n.ignores(p), "{p}");
        }
        for p in [".remember", "remember/x", ".claude/skills/a/SKILL.md", ".claude/settings.json", "src/.rememberx/a", "main.go"] {
            assert!(!n.ignores(p), "{p}");
        }
    }

    #[test]
    fn gitignore_patterns_match_as_git_does() {
        let mut n = set(&[("", "*.log\nbuild/\n!keep.log\n/local.env\ndocs/*.html\n**/tmp\nout/**\n# c\n\\#lit\nfoo?.txt\n[ab]x.c\n[!a]y.c\n")]);
        let yes = ["run.log", "a/b/run.log", "build/x", "a/build/x", "local.env", "docs/a.html", "x/tmp/y", "tmp/y", "x/tmp", "out/a/b", "#lit", "foo1.txt", "ax.c", "by.c"];
        for p in yes {
            assert!(n.ignores(p), "ignored: {p}");
        }
        let no = ["keep.log", "a/keep.log", "build", "a/local.env", "docs/a/b.html", "out", "# c", "foo12.txt", "cx.c", "ay.c", "main.go"];
        for p in no {
            assert!(!n.ignores(p), "not ignored: {p}");
        }
    }

    #[test]
    fn a_file_in_an_ignored_folder_cant_be_reincluded_and_deeper_files_win() {
        let mut n = set(&[("", "logs/\n!logs/keep.txt\n*.tmp\n"), ("web/", "!*.tmp\ncache/\n")]);
        assert!(n.ignores("logs/keep.txt"));
        assert!(n.ignores("a.tmp"));
        assert!(!n.ignores("web/a.tmp"), "the deeper .gitignore re-includes it");
        assert!(n.ignores("web/cache/page.html"));
        assert!(!n.ignores("cache/page.html"), "a nested .gitignore only applies below its folder");
    }

    #[test]
    fn middle_double_stars_match_zero_or_more_folders() {
        let mut n = set(&[("", "a/**/b\n")]);
        for p in ["a/b", "a/x/b", "a/x/y/b"] {
            assert!(n.ignores(p), "{p}");
        }
        for p in ["a/xb", "b", "x/a/b"] {
            assert!(!n.ignores(p), "{p}");
        }
    }

    #[test]
    fn rules_come_from_the_manifests_blobs_and_any_cap_ignores_nothing_more() {
        let tmp = tempfile::tempdir().unwrap();
        let put = |body: &str| {
            let sha = crate::server::missions::checks::hex(&<sha2::Sha256 as sha2::Digest>::digest(body.as_bytes()));
            std::fs::write(tmp.path().join(&sha), body).unwrap();
            Entry { path: String::new(), sha256: sha, bytes: body.len() as u64, mode: 0o644 }
        };
        let at = |path: &str, body: &str| Entry { path: path.into(), ..put(body) };
        let m = Manifest { files: vec![at(".gitignore", "*.log\n"), at("web/.gitignore", "cache/\n")], exclude: vec!["/local.env".into()], ..Default::default() };
        let mut n = NotWork::of(tmp.path(), &m);
        for p in ["a.log", "web/cache/x", "local.env", ".remember/x"] {
            assert!(n.ignores(p), "{p}");
        }
        assert!(!n.ignores("main.go"));

        // A blob gone, a file too large, a pattern too long, too many rules: only the built-in list
        let gone = Manifest { files: vec![Entry { path: ".gitignore".into(), sha256: "0".repeat(64), bytes: 6, mode: 0o644 }], ..Default::default() };
        let big = Manifest { files: vec![at(".gitignore", &"*.log\n".repeat(20_000))], ..Default::default() };
        let long = Manifest { files: vec![at(".gitignore", &format!("*.log\n{}\n", "a".repeat(MAX_PATTERN + 1)))], ..Default::default() };
        let many = Manifest { exclude: (0..=MAX_RULES).map(|i| format!("f{i}")).chain(["*.log".to_string()]).collect(), ..Default::default() };
        for m in [gone, big, long, many] {
            let mut n = NotWork::of(tmp.path(), &m);
            assert!(!n.ignores("a.log"));
            assert!(n.ignores(".remember/x"));
        }
    }

    #[test]
    fn out_of_budget_nothing_more_is_ignored() {
        let mut n = set(&[("", "*.log\n")]);
        n.budget = 100;
        assert!(n.ignores("a.log"));
        assert!(!n.ignores("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa.log"), "the budget ran out: counts as work");
        assert!(!n.ignores("b.log"), "and stays out");
        assert!(n.ignores(".remember/x"), "the built-in list needs no budget");
    }
}
