//! critical-counts-however-written: what a review's closing line counted, whichever way its bot
//! worded it.
//!
//! The Frameworks ask for "reviewed lin-x, 1 critical, 2 important, 0 minor", "review of story-2, 4
//! findings (1 high)" or "5 tasks appended to specs/001/tasks.md (2 critical)", and bots also write
//! "critical: 1", "1 new critical", "one critical" or "no critical". A folder, branch or change name
//! ("specs/003-critical-alerts", "12-high-contrast") counts nothing. Used by
//! [`super::stage_engine`] only.

/// The findings to fix a review counted, by level; `other` has none (Spec Kit's tasks).
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(super) struct Found {
    pub(super) critical: u32,
    pub(super) important: u32,
    pub(super) other: u32,
}

impl Found {
    pub(super) fn total(self) -> u32 {
        self.critical.saturating_add(self.important).saturating_add(self.other)
    }
}

/// The counts in a review's `Done:` line; `None` when it has none. Of Spec Kit's appended tasks,
/// `other` holds those without a level, so the total is the number of tasks.
pub(super) fn counted_findings(done: &str) -> Option<Found> {
    read(done).found
}

/// Whether a review may have left something critical open: its `Done:` line counts a critical
/// finding, or names "critical" without saying there are none. A `Done:` without any count leaves
/// it to the reply: there a counted critical finding does, and any mention does when the verdict is
/// "ready after the fixes". A review that found nothing and says it is ready has none.
pub(super) fn may_be_critical(done: &str, reply: &str) -> bool {
    let line = read(done);
    if line.names_critical() {
        return line.found.is_some_and(|f| f.total() > 0) || !passed(done, reply);
    }
    if line.found.is_some() || line.none_critical {
        return false;
    }
    let text = read(reply);
    if reply.to_lowercase().contains("ready after the fixes") {
        return text.names_critical();
    }
    text.found.is_some_and(|f| f.critical > 0) && !passed(done, reply)
}

/// Whether a review that counted nothing to fix says so itself: Spec Kit's "converged", "0
/// findings", or a verdict "ready to finish" with no condition after it.
fn passed(done: &str, reply: &str) -> bool {
    let line = tokens(done);
    let no_findings = |w: &[Token]| matches!(w, [Token::Num(0) | Token::No, Token::Word(f)] if f.starts_with("finding"));
    if matches!(line.first(), Some(Token::Word(w)) if w == "converged") || line.windows(2).any(no_findings) {
        return true;
    }
    let said = reply.to_lowercase();
    ["ready to finish", "ready to archive"].iter().any(|v| {
        said.match_indices(v).any(|(at, _)| {
            let before = said[..at].trim_end();
            let after = said[at + v.len()..].trim_start_matches(['*', '_', '`', '"', '”', ' ']);
            !before.ends_with("not") && !before.ends_with("n't") && !before.ends_with("n’t") && (after.is_empty() || after.starts_with(['.', '!', '\n', '\r', ')']))
        })
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Token {
    Num(u32),
    /// "no", "none", "nothing"
    No,
    Critical,
    /// "important", BMad's "high"
    Important,
    /// A level that needs no fix: "minor", "low"…
    Lesser,
    Word(String),
    /// A folder, branch, change or issue: never a count
    Name,
    /// `:`, `=`, a dash or a table's `|`
    Link,
    /// `,`, `;` or a sentence's end
    Stop,
    Open,
    Close,
    Line,
}

impl Token {
    fn is_level(&self) -> bool {
        matches!(self, Token::Critical | Token::Important | Token::Lesser)
    }

    fn of(word: &str) -> Token {
        const NUMBERS: [&str; 11] = ["zero", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten"];
        if let Some(n) = NUMBERS.iter().position(|n| *n == word) {
            return Token::Num(n as u32);
        }
        match word {
            "no" | "none" | "nothing" => Token::No,
            "critical" | "criticals" => Token::Critical,
            "important" | "high" => Token::Important,
            "minor" | "medium" | "moderate" | "low" | "trivial" | "warning" | "warnings" | "suggestion" | "suggestions" | "nit" | "nits" => Token::Lesser,
            _ => word.parse().map_or_else(|_| Token::Word(word.into()), Token::Num),
        }
    }
}

/// What stands right after one of these is a name when it looks like one ("reviewed 12-high",
/// "review of “12 high contrast”").
const BEFORE_A_NAME: [&str; 12] = ["reviewed", "verified", "analysed", "analyzed", "of", "to", "in", "on", "at", "branch", "story", "change"];

fn tokens(text: &str) -> Vec<Token> {
    let low = text.to_lowercase().replace("(s)", "s");
    let mut out: Vec<Token> = Vec::new();
    let mut chunk = String::new();
    let mut rest = low.chars();
    while let Some(c) = rest.next() {
        if c.is_alphanumeric() || "-_/\\.#@%'’".contains(c) {
            chunk.push(c);
            continue;
        }
        add_chunk(&mut out, &std::mem::take(&mut chunk));
        match c {
            ',' | ';' | '!' | '?' | '·' | '•' => out.push(Token::Stop),
            ':' | '=' | '|' | '–' | '—' => out.push(Token::Link),
            '(' | '[' | '{' => out.push(Token::Open),
            ')' | ']' | '}' => out.push(Token::Close),
            '\n' => out.push(Token::Line),
            '&' => out.push(Token::Word("and".into())),
            '"' | '“' | '`' if a_name_follows(&out) => {
                let close = if c == '“' { '”' } else { c };
                // "down to `1 critical`" is a count, "reviewed `3 critical alerts`" isn't
                let count = |q: &str| matches!(tokens(q)[..], [Token::Num(_) | Token::No, ref l] if l.is_level());
                if let Some(end) = rest.as_str().find(close).filter(|&end| !count(&rest.as_str()[..end])) {
                    rest = rest.as_str()[end + close.len_utf8()..].chars();
                    out.push(Token::Name);
                }
            }
            _ => {}
        }
    }
    add_chunk(&mut out, &chunk);
    // "3 high-level notes" names no findings to fix
    for i in 1..out.len() {
        if out[i - 1] == Token::Important && matches!(&out[i], Token::Word(w) if w == "level") {
            out[i - 1] = Token::Word("high".into());
        }
    }
    out
}

fn a_name_follows(before: &[Token]) -> bool {
    matches!(before.last(), Some(Token::Word(w)) if BEFORE_A_NAME.contains(&w.as_str()))
}

/// Reads what stands between two spaces: a word, a number, a name ("lin-x", "specs/001/tasks.md",
/// "#12", "v1.2"), or counts written together ("1-critical", "critical/2").
fn add_chunk(out: &mut Vec<Token>, chunk: &str) {
    if chunk.is_empty() {
        return;
    }
    let word = chunk.trim_matches(['-', '_', '.', '\'', '’']);
    if word.is_empty() || word == "/" {
        out.push(if chunk.contains('-') { Token::Link } else { Token::Stop });
        return;
    }
    if word.chars().all(char::is_alphanumeric) {
        out.push(Token::of(word));
    } else if word.contains(['\'', '’']) && !word.contains(['/', '-', '_']) {
        out.push(Token::Word(word.into()));
    } else {
        let parts: Vec<&str> = word.split(['-', '_', '/', '.']).filter(|p| !p.is_empty()).collect();
        let read: Vec<Token> = parts.iter().map(|p| Token::of(p)).collect();
        const WITH_A_COUNT: [&str; 6] = ["severity", "priority", "finding", "findings", "issue", "issues"];
        let counts = read.iter().zip(&parts).all(|(t, p)| !matches!(t, Token::Word(_)) || WITH_A_COUNT.contains(p));
        // "2026-12-26", "1.2"
        let numbers = read.iter().all(|t| matches!(t, Token::Num(_))) && (read.len() > 2 || word.contains('.'));
        // "1 critical/blocking", "1 critical-security issue", "critical/blocking: 1"
        let critical = read.first() == Some(&Token::Critical) && (word.contains('/') || matches!(out.last(), Some(Token::Num(_) | Token::No)));
        if counts && !numbers && !a_name_follows(out) {
            out.extend(read);
        } else if critical && !a_name_follows(out) {
            out.extend([Token::Critical, Token::Open, Token::Word(parts[1..].join(" ")), Token::Close]);
        } else {
            out.push(Token::Name);
        }
    }
    if chunk.ends_with('.') {
        out.push(Token::Stop);
    }
}

/// What a text says about its findings.
#[derive(Debug, Default)]
struct Read {
    found: Option<Found>,
    /// "0 critical", "no critical", "critical: none"
    none_critical: bool,
    /// "critical" without a number
    uncounted_critical: bool,
}

impl Read {
    fn add(&mut self, level: &Token, n: u32) {
        let found = self.found.get_or_insert_default();
        match level {
            Token::Critical => {
                found.critical = found.critical.saturating_add(n);
                self.none_critical |= n == 0;
            }
            Token::Important => found.important = found.important.saturating_add(n),
            _ => {}
        }
    }

    fn names_critical(&self) -> bool {
        self.found.is_some_and(|f| f.critical > 0) || (self.uncounted_critical && !self.none_critical)
    }
}

fn read(text: &str) -> Read {
    let t = tokens(text);
    let mut out = Read::default();
    let mut tasks: Option<u32> = None;
    // Only "2 minor" or "no critical" doesn't say how much there is to fix: the verdict does
    let mut counted = false;
    let mut i = 0;
    while i < t.len() {
        if let Some((n, next)) = appended_tasks(&t[i..]) {
            tasks = Some(tasks.unwrap_or(0).saturating_add(n));
            i += next;
        } else if let Some((n, level, next)) = number_then_level(&t[i..]).or_else(|| level_then_number(&t[i..])) {
            let digits = matches!(t[i], Token::Num(_)) && next == 2;
            counted |= *level != Token::Lesser && (n > 0 || digits || (*level == Token::Important && t[i + next - 1] == Token::Num(0)));
            out.add(level, n);
            i += next;
        } else {
            let not = i > 0 && matches!(&t[i - 1], Token::Word(w) if w == "non" || w == "not");
            out.uncounted_critical |= t[i] == Token::Critical && !not;
            i += 1;
        }
    }
    if let Some(n) = tasks {
        // The levels are part of the tasks, not beside them
        let found = out.found.get_or_insert_default();
        found.other = n.saturating_sub(found.critical.saturating_add(found.important));
    } else if !counted {
        out.found = None;
    }
    out
}

/// "5 tasks appended", "5 new tasks appended": the number, and how many tokens it took.
fn appended_tasks(t: &[Token]) -> Option<(u32, usize)> {
    let appended = |task: &str, w: &str| task.starts_with("task") && w == "appended";
    match t {
        [Token::Num(n), Token::Word(a), Token::Word(b), ..] if appended(a, b) => Some((*n, 3)),
        [Token::Num(n), Token::Word(_), Token::Word(a), Token::Word(b), ..] if appended(a, b) => Some((*n, 4)),
        _ => None,
    }
}

/// "1 critical", "1 new critical", "2 of them are critical", "no critical".
fn number_then_level(t: &[Token]) -> Option<(u32, &Token, usize)> {
    const JOIN: [&str; 7] = ["of", "them", "which", "these", "those", "are", "is"];
    /// "no auth critical" says nothing about how many
    const AFTER_NO: [&str; 10] = ["new", "open", "remaining", "unresolved", "outstanding", "further", "other", "more", "known", "longer"];
    /// "2 fixed critical", "3 commits critical 1": the number counts something else
    const NOT_OPEN: [&str; 22] = [
        "non", "not", "less", "fixed", "resolved", "closed", "addressed", "former", "previous", "past", "old", "earlier", "and", "or", "for", "level", "commit",
        "commits", "test", "tests", "file", "files",
    ];
    let n = match t.first()? {
        Token::Num(n) => *n,
        Token::No => 0,
        _ => return None,
    };
    let mut at = 1;
    let mut between = false;
    loop {
        match t.get(at)? {
            Token::Word(w) if JOIN.contains(&w.as_str()) => {}
            Token::Word(w) if !between && if n == 0 { AFTER_NO.contains(&w.as_str()) } else { !NOT_OPEN.contains(&w.as_str()) } => between = true,
            level if level.is_level() => return Some((n, level, at + 1)),
            _ => return None,
        }
        at += 1;
    }
}

/// "critical: 1", "critical 1", "critical (1)", "critical findings: none", and a heading "Critical"
/// with "None" under it.
fn level_then_number(t: &[Token]) -> Option<(u32, &Token, usize)> {
    const NOUNS: [&str; 20] = [
        "finding", "findings", "issue", "issues", "problem", "problems", "severity", "priority", "found", "left", "open", "remaining", "bug", "bugs", "item",
        "items", "defect", "defects", "count", "total",
    ];
    let noun = |at: usize| matches!(t.get(at), Some(Token::Word(w)) if NOUNS.contains(&w.as_str()));
    let value = |at: usize| match t.get(at) {
        Some(Token::Num(n)) => Some(*n),
        Some(Token::No) => Some(0),
        _ => None,
    };
    let level = t.first().filter(|l| l.is_level())?;
    let mut at = 1;
    while noun(at) {
        at += 1;
    }
    if t.get(at) == Some(&Token::Open) {
        if let (Some(n), Some(Token::Close)) = (value(at + 1), t.get(at + 2)) {
            return Some((n, level, at + 3));
        }
        // "Critical (must fix): 1"
        let words = t[at + 1..].iter().take_while(|w| matches!(w, Token::Word(_))).count();
        if t.get(at + 1 + words) == Some(&Token::Close) {
            at += words + 2;
        }
    }
    let (mut linked, mut line) = (false, false);
    while let Some(Token::Link | Token::Line) = t.get(at) {
        linked = true;
        line |= t[at] == Token::Line;
        at += 1;
    }
    let n = value(at)?;
    let mut end = at + 1;
    if t.get(end).is_some_and(Token::is_level) {
        // "critical 1 important 2" goes on in pairs; "critical 2 important" doesn't
        let mut next = end + 1;
        while t.get(next) == Some(&Token::Link) {
            next += 1;
        }
        return (!line && value(next).is_some()).then_some((n, level, end));
    }
    while noun(end) || matches!(t.get(end), Some(Token::Word(w)) if w == "new") {
        end += 1;
    }
    let ends = match t.get(end) {
        None | Some(Token::Stop | Token::Line | Token::Link | Token::Open | Token::Close) => true,
        Some(Token::Word(w)) => w == "and" || w == "but",
        _ => false,
    };
    // "critical: none of the routes checks the login" and "critical 404 on save" count nothing;
    // under a heading only "none" does ("1." starts a list)
    let counts = if line { n == 0 && ends } else { ends || (linked && n > 0) };
    counts.then_some((n, level, end))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(critical: u32, important: u32, other: u32) -> Option<Found> {
        Some(Found { critical, important, other })
    }

    #[test]
    fn a_count_is_read_before_or_after_its_level() {
        for (line, want) in [
            ("reviewed b, 1 critical, 2 important, 0 minor", found(1, 2, 0)),
            ("reviewed b. Critical: 1. Important: 2.", found(1, 2, 0)),
            ("reviewed b, critical 1, important 2, minor 3", found(1, 2, 0)),
            ("reviewed b, critical 1 important 2 minor 3", found(1, 2, 0)),
            ("reviewed b, 1 critical 2 important 3 minor", found(1, 2, 0)),
            ("reviewed b, critical=1; important=2", found(1, 2, 0)),
            ("reviewed b,critical:1,important:2", found(1, 2, 0)),
            ("reviewed b, critical (1), important (2)", found(1, 2, 0)),
            ("reviewed b, critical 1 (login), important 2 (retry, test)", found(1, 2, 0)),
            ("reviewed b, critical: 1 (was 2), important: 0", found(1, 0, 0)),
            ("reviewed b: 1 critical / 2 important", found(1, 2, 0)),
            ("reviewed b, 1 critical/2 important", found(1, 2, 0)),
            ("reviewed b – 1 critical – 2 important", found(1, 2, 0)),
            ("reviewed b - critical - 1, important - 2", found(1, 2, 0)),
            ("reviewed b, **1 critical** and `2 important`", found(1, 2, 0)),
            ("reviewed b, critical findings: 1, important findings: 2", found(1, 2, 0)),
            ("reviewed b, 1 critical finding(s), 2 important finding(s)", found(1, 2, 0)),
            ("reviewed b, two open criticals, one important", found(2, 1, 0)),
            ("reviewed b, 3 findings, 1 of them critical", found(1, 0, 0)),
            ("reviewed b, 1-critical, 2-important", found(1, 2, 0)),
            ("reviewed b, 2 critical-severity issues", found(2, 0, 0)),
            ("reviewed b, no critical, 2 important", found(0, 2, 0)),
            ("reviewed b, no critical, 0 important", found(0, 0, 0)),
            ("reviewed b, critical: 0, important: 0, minor: 3", found(0, 0, 0)),
            ("reviewed b, 1 critical-finding, 2 high-priority issues", found(1, 2, 0)),
            ("reviewed b, 1 critical/blocking, 0 important, 2 minor", found(1, 0, 0)),
            ("reviewed b, 1 critical-security issue, 2 important", found(1, 2, 0)),
            ("reviewed b, 1 critical_bug, 0 important", found(1, 0, 0)),
            ("reviewed b, critical/blocking: 1, important: 0", found(1, 0, 0)),
            ("reviewed b, 0 critical/blocking, 2 important", found(0, 2, 0)),
            ("reviewed b, critical bugs: 1, important bugs: 0", found(1, 0, 0)),
            ("reviewed b, critical count: 1, important count: 2", found(1, 2, 0)),
            ("reviewed b, down to `1 critical`, 0 important", found(1, 0, 0)),
            ("reviewed b, critical/blocking: 0, important: 2", found(0, 2, 0)),
            // Not how much there is to fix: the verdict says
            ("reviewed b, no new critical or important findings", None),
            ("reviewed b, critical: 0", None),
            ("reviewed b, critical: none, important: 1", found(0, 1, 0)),
            ("reviewed b, none critical", None),
            ("reviewed b, critical: 0 important: 2", found(0, 2, 0)),
            ("reviewed b, 2 minor", None),
            ("reviewed b", None),
            ("converged", None),
        ] {
            assert_eq!(counted_findings(line), want, "{line}");
        }
    }

    #[test]
    fn a_name_is_never_a_count() {
        for line in [
            "reviewed 12-high-contrast, 0 critical, 0 important, 1 minor",
            "reviewed 12-high, 0 critical, 0 important",
            "reviewed feature/3-critical-css, 0 critical, 0 important",
            "reviewed “12 high contrast”, 0 critical",
            "reviewed `3 critical alerts`, 0 critical",
            "verified 2-critical-css, 0 critical",
            "review of 4-high-scores, 3 findings (0 high)",
            "reviewed b at #3, 0 critical",
            "reviewed b on 2026-12-26, critical: 0, important: 0",
            "reviewed b v1.2, critical: 0, important: 0",
            "reviewed b, 3 high-level notes, 0 critical",
        ] {
            assert_eq!(counted_findings(line).map(Found::total), Some(0), "{line}");
            assert!(!may_be_critical(line, line), "{line}");
        }
        assert_eq!(counted_findings("3 tasks appended to specs/003-critical-alerts/tasks.md"), found(0, 0, 3));
        assert_eq!(counted_findings("analysed specs/3-high-scores, 4 findings"), None);
    }

    #[test]
    fn levels_are_part_of_the_appended_tasks() {
        for (line, want) in [
            ("5 tasks appended to specs/001-search/tasks.md (2 critical)", found(2, 0, 3)),
            ("1 task(s) appended to specs/001-search/tasks.md (1 critical)", found(1, 0, 0)),
            ("5 tasks appended to specs/001-search/tasks.md (0 critical)", found(0, 0, 5)),
            ("5 tasks appended to specs/001-search/tasks.md (none critical)", found(0, 0, 5)),
            ("5 tasks appended to specs/001-search/tasks.md (2 critical, 1 high)", found(2, 1, 2)),
            ("5 tasks appended to specs/001-search/tasks.md", found(0, 0, 5)),
            ("5 new tasks appended to specs/001-search/tasks.md", found(0, 0, 5)),
        ] {
            assert_eq!(counted_findings(line), want, "{line}");
        }
    }

    #[test]
    fn a_critical_without_a_number_is_in_doubt() {
        for line in [
            "reviewed b, critical ones left, 2 important",
            "reviewed b, critical: the notes are open to anyone",
            "reviewed b, critical: none of the routes checks the login",
            "reviewed b, critical: no login check on /notes",
            "reviewed b, 2 fixed critical, 1 important",
            "reviewed b, critical/important/minor: 0/2/3",
            "reviewed b, critical 404 on save",
        ] {
            assert!(may_be_critical(line, line), "{line}");
        }
        for line in [
            "reviewed b, 2 important",
            "reviewed b, critical: 0, important: 2 on the critical path",
            "reviewed b, 1 important, non-critical",
            "reviewed b, 1 important, not critical",
            "reviewed b, no critical ones, ready after the fixes",
            "3 tasks appended to specs/003-critical-alerts/tasks.md",
            "reviewed critical/login, 2 important",
        ] {
            assert!(!may_be_critical(line, line), "{line}");
        }
    }

    #[test]
    fn a_done_without_counts_leaves_it_to_the_verdict() {
        let asks = |text: &str| may_be_critical("reviewed b", &format!("{text}\nDone: reviewed b"));
        for text in [
            "1 critical: anyone can read the notes. Ready after the fixes.",
            "### Critical\n1. Anyone can read the notes\n### Important\nNone\nVerdict: ready after the fixes listed.",
            "| T1 | missing | CRITICAL | FR-003 |\nReady after the fixes.",
            "There is 1 critical finding: anyone can read the notes.",
        ] {
            assert!(asks(text), "{text}");
        }
        for text in [
            "### Critical\n\nNone.\n\n### Important\n- The retry has no test\n\nReady after the fixes.",
            "**Critical (must fix):** none\n**Important:** the retry has no test. Ready after the fixes.",
            "| Critical | 0 |\n| Important | 2 |\nReady after the fixes.",
            "No critical issues. The retry has no test. Ready after the fixes.",
            "The retry has no test. Ready after the fixes.",
            "I read the critical paths, login and payment. All good.",
            "The 1 critical from last time is fixed. Verdict: **ready to finish**.",
        ] {
            assert!(!asks(text), "{text}");
        }
        assert!(!may_be_critical("converged", "The 1 critical gap is closed.\nDone: converged"));
        // Nothing counted, "critical" named: only a clear verdict says it is over
        let done = "reviewed b, critical path covered";
        assert!(!may_be_critical(done, "Verdict: ready to finish.\nDone: reviewed b, critical path covered"));
        assert!(may_be_critical(done, "Ready to finish once the login is fixed.\nDone: reviewed b, critical path covered"));
        assert!(may_be_critical(done, "Not ready to finish.\nDone: reviewed b, critical path covered"));
    }
}
