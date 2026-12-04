//! The manual's eval (tests/kwant_help_eval.tsv): questions people ask, each with the answer it
//! must get. Shared by the unit test in kwant_manual.rs and the quick eval rig.
//!
//! A line is `group<TAB>question<TAB>expected[<TAB>screen id<TAB>screen path joined with ›]`.
//! `expected` is an entry id (or `a|b`: either is right) that must be the best match,
//! `NOT_FOUND`, or `versions:0.10.6,0.10.5` (newest first; `+fixed` when the fixes are asked for).
//! In the question and `expected`, `@0` is the newest version in the changelog, `@1` the one
//! before it, and so on, so the lines about "what's new" and "since" hold after every release.

use super::*;

/// One eval line's outcome.
pub struct Line {
    pub group: String,
    pub question: String,
    pub expected: String,
    pub got: String,
    pub right: bool,
}

/// What `find` answered, in the eval's words.
pub fn got(a: &Answer) -> String {
    match a {
        Answer::Found(m) => m.iter().map(|e| e.id).collect::<Vec<_>>().join(" > "),
        Answer::Versions(v) => {
            let list: Vec<&str> = v.list.iter().filter_map(|e| e.version).collect();
            format!("versions:{}{}", list.join(","), if v.fixes { "+fixed" } else { "" })
        }
        Answer::NotFound { maybe, .. } => {
            let m: Vec<&str> = maybe.iter().map(|e| e.id).collect();
            if m.is_empty() { "NOT_FOUND".into() } else { format!("NOT_FOUND (maybe {})", m.join(", ")) }
        }
    }
}

/// Whether answer `a` is the `expected` one.
pub fn right(a: &Answer, expected: &str) -> bool {
    match a {
        _ if expected == "NOT_FOUND" => matches!(a, Answer::NotFound { .. }),
        Answer::Versions(_) => got(a) == expected,
        Answer::Found(m) => expected.split('|').any(|id| m.first().is_some_and(|e| e.id == id)),
        Answer::NotFound { .. } => false,
    }
}

/// `line` with each `@N` replaced by the Nth newest changelog version (`@0` is the newest).
pub fn relative(line: &str) -> String {
    let list = changelog_versions();
    let mut out = String::new();
    let mut rest = line;
    while let Some(at) = rest.find('@') {
        out.push_str(&rest[..at]);
        let digits: String = rest[at + 1..].chars().take_while(char::is_ascii_digit).collect();
        if digits.is_empty() {
            out.push('@');
        } else {
            let n: usize = digits.parse().unwrap();
            out.push_str(list.get(n).and_then(|e| e.version).unwrap_or_else(|| panic!("@{n}: the changelog has {} versions", list.len())));
        }
        rest = &rest[at + 1 + digits.len()..];
    }
    out.push_str(rest);
    out
}

/// Runs every line of `tsv`.
pub fn run(tsv: &str) -> Vec<Line> {
    let mut out = Vec::new();
    for line in tsv.lines().filter(|l| !l.trim().is_empty() && !l.starts_with('#')) {
        let line = relative(line);
        let f: Vec<&str> = line.split('\t').collect();
        assert!(f.len() >= 3, "eval line needs group, question and expected: {line:?}");
        let screen = f.get(3).filter(|s| !s.is_empty()).map(|id| Screen {
            id: id.to_string(),
            path: f.get(4).map(|p| p.split('›').map(|l| l.trim().to_string()).filter(|l| !l.is_empty()).collect()).unwrap_or_default(),
        });
        let a = find(f[1], screen.as_ref(), |_| true);
        out.push(Line { group: f[0].into(), question: f[1].into(), expected: f[2].into(), got: got(&a), right: right(&a, f[2]) });
    }
    out
}

/// (right, total) of one group.
pub fn tally(lines: &[Line], group: &str) -> (usize, usize) {
    let g: Vec<&Line> = lines.iter().filter(|l| l.group == group).collect();
    (g.iter().filter(|l| l.right).count(), g.len())
}
