//! Reads a shell command into its steps, as `sh` reads it: quotes, escapes, lines that go on,
//! comments, redirects, here-documents, `$(…)`, wrappers (`env`, `sudo`, `timeout 60`) and the
//! texts another shell gets (`sh -c '…'`, `eval`). The check before a push
//! ([`crate::server::dev::prepush::pushes_in`]) and the production floor
//! ([`super::prod_floor::shell_reason`]) both find the `git push`es of a command with it.
//!
//! It runs nothing and expands nothing: a step whose program, or git command, is only known when
//! it runs is [`Does::Unread`], and [`Steps::unread`] says when such a step could be a push.
//! One pass over the text; each text inside another is read once more, [`DEEP`] levels at most.

use std::collections::BTreeSet;

use super::prod_floor::{is_assignment, plain_folder, says_push, wrapper_len, GIT_TAKES, SHELL_WORDS};

/// Stands for what a shell put into a text it hands to another one, so that text can't be read as
/// if it were written there (`sh -c "$X"`).
const PUT_IN: char = '\u{f8ff}';
/// How many texts inside each other are read; a deeper one is unread.
const DEEP: usize = 8;
/// Programs that only print their words, or look for them.
const PRINTS: &[&str] = &["echo", "printf", "cat", "grep", "egrep", "fgrep", "pgrep", "pkill"];
/// Programs that only pass on what they are piped.
const FILTERS: &[&str] = &["grep", "egrep", "fgrep", "cut", "head", "tail", "wc", "uniq", "tr"];
const SHELLS: &[&str] = &["sh", "bash", "zsh", "dash", "ksh", "mksh", "ash"];
/// Programs that run what they are given on another machine or in a container.
const ELSEWHERE: &[&str] = &["ssh", "docker", "podman", "nerdctl", "kubectl"];
/// Programs, other than wrappers, that run a text they are given as a command.
const RUN_TEXT: &[&str] = &["ssh", "su", "runuser", "flock", "parallel", "tmux", "screen", "script"];
/// Wrappers that go to the folder a `-C`, `-D` or `--chdir` names.
const MOVERS: &[&str] = &["env", "sudo", "doas"];
/// git commands that run a command they are given.
const GIT_RUNS: &[&str] = &["submodule", "rebase", "bisect", "filter-branch"];

/// The first and last byte of a part of a command.
pub(crate) type Span = (usize, usize);

/// The steps of a command, in the order they stand in it.
#[derive(Debug, Default)]
pub(crate) struct Steps {
    pub list: Vec<Step>,
    /// A step kwant can't read may be a push: the command names one apart from the pushes read.
    pub unread: bool,
    /// Each text that is only printed or looked for: nothing in it runs, but for the commands the
    /// shell puts in, which are steps of their own.
    pub printed: Vec<Span>,
}

#[derive(Debug)]
pub(crate) struct Step {
    pub does: Does,
    /// Where it stands in the command.
    pub at: usize,
    /// It runs, here or over `ssh`. A text most programs get may be prose (`gh pr create --body
    /// '…'`), so a push in it doesn't count, unless its folder or options are quoted like a command's.
    pub runs: bool,
    /// Only `&&` joins all the steps up to here, in this same shell.
    pub chained: bool,
}

#[derive(Debug)]
pub(crate) enum Does {
    Cd(CdTo),
    Git(Git),
    /// Waits or prints, and changes nothing (`sleep 5`, `echo done`).
    Idle,
    Other,
    /// Known only when it runs.
    Unread,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum CdTo {
    Folder(String),
    /// Not a folder the text names whole (`cd -`, `cd "my $APP"`).
    Away,
    /// Home, or what a command prints.
    Unread,
}

/// A `git` and the words after it, without redirects.
#[derive(Debug, Default)]
pub(crate) struct Git {
    pub words: Vec<String>,
    /// The folders `env -C` goes to first.
    pub moved: Vec<String>,
    /// The variables and wrapper options before it.
    pub before: Vec<String>,
    /// A `-C` folder that can't be read whole (`"my $APP"`, `my\ app`), or something before the
    /// shell that runs it moves it.
    pub odd_folder: bool,
    /// A quote that never closes hides where its options end.
    pub open: bool,
    /// It runs on another machine or in a container: what is checked out there isn't known here.
    pub elsewhere: bool,
}

/// Whether `command` could name `word` once its quotes and escapes are gone: a cheap look first.
pub(crate) fn may_say(command: &str, word: &str) -> bool {
    let (word, mut hit) = (word.as_bytes(), 0);
    for b in command.bytes().filter(|b| !matches!(b, b'\'' | b'"' | b'\\' | b'$' | b'\n' | b'\r')) {
        hit = if b == word[hit] { hit + 1 } else { usize::from(b == word[0]) };
        if hit == word.len() {
            return true;
        }
    }
    false
}

/// Whether `text` could name git once its quotes and escapes are gone.
fn may_say_git(text: &str) -> bool {
    let bare = |c: &char| !matches!(c, '\'' | '"' | '\\' | '$' | '\r');
    text.replace("\\\n", "").chars().filter(bare).collect::<String>().split(|c: char| !c.is_ascii_alphanumeric()).any(|w| w.ends_with("git"))
}

fn may_tell_git_to_push(text: &str) -> bool {
    may_say(text, "push") && may_say_git(text)
}

/// Whether `text` has the word `push` in it once its quotes and escapes are gone.
fn names_push_unquoted(text: &str) -> bool {
    says_push(&text.replace("\\\n", "").replace(['\'', '"', '\\', '$'], ""))
}

/// A word before a program that makes git work in another folder: `GIT_DIR=<path>`, `sudo -D
/// <path>`, `env -C<path>`.
pub(crate) fn moves_git(word: &str) -> bool {
    ["GIT_DIR=", "GIT_WORK_TREE=", "GIT_COMMON_DIR=", "--chdir=", "-C", "-D"].iter().any(|p| word.starts_with(p)) || word == "--chdir"
}

/// The same before a shell, where git's settings may name the folder too.
fn moves_shell(word: &str) -> bool {
    moves_git(word) || word.starts_with("GIT_CONFIG_KEY_") || word.starts_with("GIT_CONFIG_PARAMETERS=")
}

pub(crate) fn read(command: &str) -> Steps {
    let mut r = Reading { caught: reads_last_word(command), ..Default::default() };
    r.text(command, Map { base: 0, of: None }, How { runs: true, chained: true, level: 0, fed: false, elsewhere: false, moved: false });
    while let Some((script, how)) = r.last.pop() {
        r.inner(&script, how.runs, how);
    }
    let cut_short = r.open && may_tell_git_to_push(command);
    Steps { unread: cut_short || (r.unread && r.names_push), list: r.steps, printed: r.printed }
}

/// Where each byte of a text stands in the whole command.
#[derive(Clone, Copy)]
struct Map<'a> {
    base: usize,
    of: Option<&'a [usize]>,
}

impl Map<'_> {
    fn at(&self, i: usize) -> usize {
        self.of.map_or(self.base + i, |m| m.get(self.base + i).or(m.last()).copied().unwrap_or(0))
    }

    fn from(self, i: usize) -> Self {
        Self { base: self.base + i, ..self }
    }
}

#[derive(Debug, Clone, Default)]
struct Word {
    /// Without its quotes; what the shell puts in stands as it is written (`$APP`).
    text: String,
    /// Where each byte of `text` stands in the command.
    from: Vec<usize>,
    /// The parts of `text` the shell puts in.
    put_in: Vec<(usize, usize)>,
    /// One of them is what a command prints.
    printed: bool,
    quotes: usize,
    bare: bool,
    escaped: bool,
    /// Nothing but spaces is escaped (`my\ app`).
    only_spaces: bool,
    /// The shell may make other words of it (`gi?`, `{git,push}`).
    glob: bool,
    /// A blank that is neither a space nor a tab follows, which the shell keeps in the word.
    blank: bool,
    open: bool,
}

impl AsRef<str> for Word {
    fn as_ref(&self) -> &str {
        &self.text
    }
}

impl Word {
    fn push(&mut self, c: char, at: usize) {
        let start = self.text.len();
        self.text.push(c);
        self.from.resize(self.text.len(), at);
        if c == PUT_IN {
            // By the shell that made this text, which may have run a command for it
            self.put_in.push((start, self.text.len()));
            self.printed = true;
        }
    }

    fn put(&mut self, raw: &str, map: Map) {
        let start = self.text.len();
        self.text.push_str(raw);
        self.from.extend((0..raw.len()).map(|i| map.at(i)));
        self.put_in.push((start, self.text.len()));
    }

    fn at(&self) -> usize {
        self.from.first().copied().unwrap_or(0)
    }

    /// The program it names, or `None` when only the shell knows (`$HOME/bin/git` is `git`).
    fn program(&self) -> Option<&str> {
        let from = self.text.rfind('/').map_or(0, |i| i + 1);
        let known = !self.glob && self.put_in.iter().all(|(_, end)| *end <= from);
        known.then(|| &self.text[from..])
    }

    fn known(&self) -> bool {
        self.put_in.is_empty() && !self.glob
    }

    /// A folder the text names whole. One with a space must be in one pair of quotes.
    fn whole_folder(&self) -> bool {
        let one = !self.escaped && (self.quotes == 0 || (self.quotes == 1 && !self.bare));
        !self.text.is_empty() && !self.printed && !self.blank && (!self.text.contains(char::is_whitespace) || (one && plain_folder(&self.text)))
    }

    /// The same for a `cd`, where each space may also be written `\ `.
    fn cd_folder(&self) -> bool {
        self.whole_folder() || (self.only_spaces && self.quotes == 0 && !self.blank && self.put_in.is_empty() && plain_folder(&self.text))
    }

    /// As another shell gets it.
    fn script(&self) -> Word {
        let mut out = Word::default();
        let mut parts = self.put_in.iter().peekable();
        for (i, c) in self.text.char_indices() {
            while parts.next_if(|(_, end)| *end <= i).is_some() {}
            match parts.peek() {
                Some((start, _)) if *start == i => out.push(PUT_IN, self.from[i]),
                Some((start, _)) if *start < i => {}
                _ => out.push(c, self.from[i]),
            }
        }
        out
    }

    /// Whether it names a push, as a word of its own or in a text the shell or a program may read.
    fn names_push(&self) -> bool {
        self.text == "push" || ((!self.known() || self.text.contains('=') || self.text.contains(char::is_whitespace)) && says_push(&self.text))
    }

    fn tells_git_to_push(&self) -> bool {
        self.text.contains(char::is_whitespace) && may_tell_git_to_push(&self.text)
    }
}

/// A step as it is written.
#[derive(Debug, Default)]
struct Written {
    words: Vec<Word>,
    redirects: bool,
    to_file: bool,
    piped_on: bool,
    /// In a group, a subshell or `$(…)`.
    inside: bool,
    /// In `$(…)`: it runs before the step it stands in.
    called: bool,
    /// A `(` follows its words: `echo() { …; }` makes a function.
    defines: bool,
    chained: bool,
    /// What a here-document or a here-string gives it.
    input: Option<Word>,
}

impl Written {
    /// Whether it only passes on what it is piped. `uniq - f` writes to `f`.
    fn filters(&self) -> bool {
        let Some((first, rest)) = self.words.split_first() else { return false };
        FILTERS.contains(&first.text.as_str())
            && !self.inside
            && !self.to_file
            && self.words.iter().all(Word::known)
            && (first.text != "uniq" || rest.iter().all(|w| w.text.starts_with('-') && w.text.len() > 1))
    }

    /// What closes the blocks it opens (`then if`, `time {`).
    fn opens(&self) -> Vec<&'static str> {
        let mut out = Vec::new();
        let mut words = self.words.iter();
        while let Some(w) = words.next().filter(|w| w.quotes == 0 && !w.escaped) {
            match w.text.as_str() {
                "if" => out.push("fi"),
                "while" | "until" => out.push("done"),
                "{" => out.push("}"),
                "for" | "select" => return [out, vec!["done"]].concat(),
                "case" => return [out, vec!["esac"]].concat(),
                // What it prints can be read to the end
                "coproc" => return [out, vec![""]].concat(),
                "function" => _ = words.next(),
                "time" | "-p" => {}
                word if SHELL_WORDS.contains(&word) => {}
                _ => break,
            }
        }
        out
    }

    /// The names it gives another meaning (`echo() { …; }`, `alias echo=sh`).
    fn names(&self) -> impl Iterator<Item = &str> {
        let alias = self.words.first().is_some_and(|w| w.text == "alias");
        let made = self.words.last().filter(|_| self.defines).or_else(|| self.words.iter().skip_while(|w| w.text != "function").nth(1));
        made.into_iter().chain(self.words.iter().filter(move |_| alias)).map(|w| w.text.split('=').next().unwrap_or_default())
    }
}

/// Whether each step's output is only shown: all that it is piped to are [`FILTERS`].
fn only_shown(steps: &[Written]) -> Vec<bool> {
    let mut out = vec![true; steps.len()];
    for i in (0..steps.len()).rev() {
        out[i] = !steps[i].piped_on || steps.get(i + 1).is_some_and(|next| next.filters() && out[i + 1]);
    }
    out
}

/// Whether `text` uses the last word of the step before (`$_`), which may be one that was printed.
fn reads_last_word(text: &str) -> bool {
    ["$_", "${_"].iter().any(|name| text.match_indices(name).any(|(i, _)| !text[i + name.len()..].starts_with(|c: char| c == '_' || c.is_ascii_alphanumeric())))
}

/// A here-document whose text comes after the line.
struct Heredoc {
    step: usize,
    end: String,
    quoted: bool,
    tabs: bool,
}

/// Splits one text into [`Written`] steps.
struct Lexer<'a> {
    s: &'a str,
    map: Map<'a>,
    i: usize,
    out: Vec<Written>,
    due: Vec<Heredoc>,
    groups: usize,
    level: usize,
    broken_chain: bool,
    open: bool,
}

impl<'a> Lexer<'a> {
    fn new(s: &'a str, map: Map<'a>, level: usize) -> Self {
        Self { s, map, i: 0, out: Vec::new(), due: Vec::new(), groups: 0, level, broken_chain: false, open: false }
    }

    fn peek(&self) -> Option<char> {
        self.s[self.i..].chars().next()
    }

    fn eat(&mut self, text: &str) -> bool {
        let hit = self.s[self.i..].starts_with(text);
        self.i += if hit { text.len() } else { 0 };
        hit
    }

    /// Too deep, or a quote or a bracket that never closes: nothing after it is read.
    fn give_up(&mut self) {
        self.open = true;
        self.i = self.s.len();
    }

    /// The steps up to the end, or to the `)` that closes this `$(`.
    fn steps(&mut self, closes: bool) {
        let mut step = Written::default();
        let mut docs: Vec<Heredoc> = Vec::new();
        let groups = self.groups;
        let mut joined = false; // after `&&`, `||` or `|` a new line goes on
        loop {
            let Some(c) = self.peek() else {
                self.end_step(&mut step, &mut docs);
                self.open |= closes;
                return;
            };
            let before = self.i;
            match c {
                '\n' => {
                    self.i += 1;
                    let ended = self.end_step(&mut step, &mut docs);
                    self.broken_chain |= ended || !joined && !self.out.is_empty();
                    self.heredocs();
                    continue;
                }
                c if c.is_whitespace() => self.i += c.len_utf8(),
                '\\' if self.eat("\\\n") => {}
                '#' => self.i += self.s[self.i..].find('\n').unwrap_or(self.s.len() - self.i),
                '&' if self.s[self.i..].starts_with("&>") => {
                    self.i += 1;
                    self.redirect(&mut step, &mut docs);
                }
                '<' | '>' if !self.s[self.i + 1..].starts_with('(') => self.redirect(&mut step, &mut docs),
                ';' | '&' | '|' => {
                    let and = self.eat("&&");
                    joined = and || self.eat("||");
                    if !joined {
                        self.i += 1;
                        step.piped_on = c == '|';
                        joined = c == '|';
                        self.i += usize::from(c == '|' && self.peek() == Some('&'));
                    }
                    self.end_step(&mut step, &mut docs);
                    self.broken_chain |= !and;
                    continue;
                }
                '(' if step.words.is_empty() && self.s[self.i..].starts_with("((") => {
                    self.balanced('(', ')');
                    self.end_step(&mut step, &mut docs);
                    self.broken_chain = true;
                }
                '(' => {
                    self.i += 1;
                    step.defines = !step.words.is_empty();
                    self.end_step(&mut step, &mut docs);
                    self.broken_chain = true;
                    self.groups += 1;
                }
                ')' => {
                    self.i += 1;
                    self.end_step(&mut step, &mut docs);
                    self.broken_chain = true;
                    if closes && self.groups == groups {
                        return;
                    }
                    self.groups = self.groups.saturating_sub(1);
                }
                _ => {
                    let word = self.word();
                    let stream = word.bare && word.quotes == 0 && word.text.bytes().all(|b| b.is_ascii_digit()) && matches!(self.peek(), Some('<' | '>'));
                    if !stream && !(word.text.is_empty() && word.quotes == 0) {
                        step.words.push(word);
                    }
                }
            }
            joined = false;
            debug_assert!(self.i > before);
        }
    }

    fn end_step(&mut self, step: &mut Written, docs: &mut Vec<Heredoc>) -> bool {
        if step.words.is_empty() && !step.redirects {
            return false;
        }
        let n = self.out.len();
        self.due.extend(docs.drain(..).map(|d| Heredoc { step: n, ..d }));
        step.chained = !self.broken_chain;
        step.inside = self.groups > 0;
        self.out.push(std::mem::take(step));
        true
    }

    /// A redirect and where it goes, `self.i` at its `<` or `>`.
    fn redirect(&mut self, step: &mut Written, docs: &mut Vec<Heredoc>) {
        step.redirects = true;
        let doc = self.eat("<<<").then_some(0).or_else(|| self.eat("<<-").then_some(1)).or_else(|| self.eat("<<").then_some(2));
        let writes = self.peek() == Some('>');
        let mut copies = false;
        if doc.is_none() {
            while let Some(c @ ('<' | '>' | '&' | '|')) = self.peek() {
                copies |= c == '&';
                self.i += 1;
            }
        }
        while self.eat(" ") || self.eat("\t") || self.eat("\\\n") {}
        let to = match self.peek() {
            None | Some('\n' | ';' | '&' | '|' | '(' | ')') => return,
            _ => self.word(),
        };
        match doc {
            Some(0) => step.input = Some(to.script()),
            Some(kind) => docs.push(Heredoc { step: 0, quoted: to.quotes > 0 || to.escaped, end: to.text, tabs: kind == 1 }),
            None => {
                let stream = copies && to.text.trim_end_matches('-').bytes().all(|b| b.is_ascii_digit());
                step.to_file |= writes && !stream && !matches!(to.text.as_str(), "/dev/null" | "/dev/stdout" | "/dev/stderr" | "/dev/tty");
            }
        }
    }

    /// The texts of the here-documents of the line that just ended.
    fn heredocs(&mut self) {
        for doc in std::mem::take(&mut self.due) {
            let start = self.i;
            let mut end = None;
            while self.i < self.s.len() && end.is_none() {
                let line = self.s[self.i..].split('\n').next().unwrap_or_default();
                let bare = if doc.tabs { line.trim_start_matches('\t') } else { line };
                if bare.trim_end_matches('\r') == doc.end {
                    end = Some(self.i);
                }
                self.i = (self.i + line.len() + 1).min(self.s.len());
            }
            self.open |= end.is_none();
            let body = &self.s[start..end.unwrap_or(self.s.len())];
            let mut inner = Lexer::new(body, self.map.from(start), self.level);
            let mut text = Word::default();
            while let Some(c) = inner.peek() {
                match c {
                    '$' | '`' if !doc.quoted => inner.put_in(&mut text),
                    '\\' if !doc.quoted && inner.s[inner.i + 1..].starts_with(['$', '`', '\\']) => {
                        inner.i += 1;
                        inner.take(&mut text);
                    }
                    _ => inner.take(&mut text),
                }
            }
            self.nested(inner);
            self.out[doc.step].input = Some(text.script());
        }
    }

    /// Adds the steps of a text inside this one.
    fn nested(&mut self, inner: Lexer) {
        self.open |= inner.open;
        self.broken_chain |= !inner.out.is_empty();
        self.out.extend(inner.out.into_iter().map(|w| Written { inside: true, called: true, chained: false, ..w }));
    }

    /// The next character, as it is.
    fn take(&mut self, w: &mut Word) {
        if let Some(c) = self.peek() {
            w.push(c, self.map.at(self.i));
            self.i += c.len_utf8();
        }
    }

    fn word(&mut self) -> Word {
        let mut w = Word::default();
        let start = self.i;
        while let Some(c) = self.peek() {
            match c {
                ' ' | '\t' | '\n' | ';' | '&' | '|' | '(' | ')' => break,
                '<' | '>' if w.bare || w.quotes > 0 || !self.s[self.i + 1..].starts_with('(') => break,
                '<' | '>' => {
                    let from = self.i;
                    self.i += 1;
                    self.command(&mut w, from);
                }
                c if c.is_whitespace() => {
                    w.blank = true;
                    self.i += c.len_utf8();
                    break;
                }
                // `cd C:\app`: Windows' own shells keep it
                '\\' if cfg!(windows) && self.s[self.i + 1..].starts_with(|c: char| c.is_ascii_alphanumeric()) => {
                    w.bare = true;
                    self.take(&mut w);
                }
                '\\' => {
                    self.i += 1;
                    if !self.eat("\n") {
                        w.only_spaces = self.peek() == Some(' ') && (w.only_spaces || !w.escaped);
                        w.escaped = true;
                        w.bare = true;
                        self.take(&mut w);
                    }
                }
                '\'' => {
                    w.quotes += 1;
                    self.i += 1;
                    self.until_quote(&mut w);
                }
                '"' => self.double(&mut w),
                '$' if self.eat("$'") => {
                    w.quotes += 1;
                    let from = self.i;
                    while self.peek().is_some_and(|c| c != '\'') {
                        self.i += if self.s[self.i..].starts_with('\\') { 1 } else { 0 };
                        self.i += self.peek().map_or(0, char::len_utf8);
                    }
                    let raw = &self.s[from..self.i];
                    if raw.contains('\\') {
                        w.put(raw, self.map.from(from));
                    } else {
                        raw.char_indices().for_each(|(i, c)| w.push(c, self.map.at(from + i)));
                    }
                    if !self.eat("'") {
                        w.open = true;
                        self.give_up();
                    }
                }
                '$' if self.s[self.i + 1..].starts_with('"') => self.i += 1,
                '$' | '`' => {
                    w.bare = true;
                    self.put_in(&mut w);
                }
                _ => {
                    w.bare = true;
                    w.glob |= matches!(c, '*' | '?');
                    self.take(&mut w);
                }
            }
        }
        let raw = &self.s[start..self.i];
        let between = |a: char, b: char| raw.find(a).and_then(|i| raw[i..].rfind(b).map(|j| &raw[i..i + j]));
        w.glob |= w.bare && (between('[', ']').is_some() || between('{', '}').is_some_and(|t| t.contains(',') || t.contains("..")));
        w
    }

    fn until_quote(&mut self, w: &mut Word) {
        while let Some(c) = self.peek() {
            if c == '\'' {
                self.i += 1;
                return;
            }
            self.take(w);
        }
        w.open = true;
        self.open = true;
    }

    fn double(&mut self, w: &mut Word) {
        w.quotes += 1;
        self.i += 1;
        while let Some(c) = self.peek() {
            match c {
                '"' => {
                    self.i += 1;
                    return;
                }
                '\\' if self.eat("\\\n") => {}
                '\\' if self.s[self.i + 1..].starts_with(['"', '\\', '$', '`']) => {
                    self.i += 1;
                    self.take(w);
                }
                '$' | '`' => self.put_in(w),
                _ => self.take(w),
            }
        }
        w.open = true;
        self.open = true;
    }

    /// What the shell puts in at a `$` or a backtick; the commands in it are steps too.
    fn put_in(&mut self, w: &mut Word) {
        let from = self.i;
        self.i += 1;
        if self.s[from..].starts_with('`') {
            let mut inner = Word::default();
            loop {
                match self.peek() {
                    None => {
                        w.open = true;
                        self.open = true;
                        break;
                    }
                    Some('`') => {
                        self.i += 1;
                        break;
                    }
                    Some('\\') if self.s[self.i + 1..].starts_with(['`', '\\', '$']) => {
                        self.i += 1;
                        self.take(&mut inner);
                    }
                    Some(_) => self.take(&mut inner),
                }
            }
            if self.level < DEEP {
                let mut lexer = Lexer::new(&inner.text, Map { base: 0, of: Some(&inner.from) }, self.level + 1);
                lexer.steps(false);
                self.nested(lexer);
            } else {
                self.give_up();
            }
            w.printed = true;
            w.put(&self.s[from..self.i], self.map.from(from));
            return;
        }
        match self.peek() {
            Some('(') if self.s[self.i..].starts_with("((") => {
                self.balanced('(', ')');
                w.put(&self.s[from..self.i], self.map.from(from));
            }
            Some('(') => self.command(w, from),
            Some('{') => {
                self.balanced('{', '}');
                w.put(&self.s[from..self.i], self.map.from(from));
            }
            Some(c) if c == '_' || c.is_ascii_alphabetic() => {
                self.i += self.s[self.i..].find(|c: char| c != '_' && !c.is_ascii_alphanumeric()).unwrap_or(self.s.len() - self.i);
                w.put(&self.s[from..self.i], self.map.from(from));
            }
            Some(c) if c.is_ascii_digit() || matches!(c, '@' | '*' | '#' | '?' | '-' | '$' | '!') => {
                self.i += 1;
                w.put(&self.s[from..self.i], self.map.from(from));
            }
            _ => w.push('$', self.map.at(from)),
        }
    }

    /// The steps in the brackets at `self.i` (`$(…)`, `<(…)`), and the text of it all from `from`.
    fn command(&mut self, w: &mut Word, from: usize) {
        if self.level >= DEEP {
            return self.give_up();
        }
        let mut inner = Lexer::new(&self.s[self.i + 1..], self.map.from(self.i + 1), self.level + 1);
        inner.steps(true);
        self.i += 1 + inner.i;
        self.nested(inner);
        w.printed = true;
        w.put(&self.s[from..self.i], self.map.from(from));
    }

    /// Past the bracket that closes the one at `self.i`. A push in between isn't looked for, so a
    /// text that could hold one counts as unread.
    fn balanced(&mut self, opens: char, closes: char) {
        let from = self.i;
        let mut depth = 0;
        while let Some(c) = self.peek() {
            self.i += c.len_utf8();
            match c {
                '\\' => self.i += self.peek().map_or(0, char::len_utf8),
                c if c == opens => depth += 1,
                c if c == closes => depth -= 1,
                _ => {}
            }
            if depth == 0 {
                let inside = &self.s[from..self.i];
                self.open |= inside.contains(['(', '`']) && may_say(inside, "push");
                return;
            }
        }
        self.open = true;
    }
}

/// Tells what each step does.
#[derive(Default)]
struct Reading {
    steps: Vec<Step>,
    unread: bool,
    /// A step other than a push that was read names one.
    names_push: bool,
    /// One wrote words that name git or a push to a file, which a later step may run.
    wrote_git: bool,
    /// One printed such words where something else may get them.
    said: bool,
    /// Something later in the command may get what is printed (`exec >f`, `$_`).
    caught: bool,
    /// The names the command gives another meaning.
    named: BTreeSet<String>,
    /// What `trap` runs when the shell ends.
    last: Vec<(Word, How)>,
    /// [`Steps::printed`].
    printed: Vec<Span>,
    open: bool,
}

/// How a step comes to run.
#[derive(Clone, Copy)]
struct How {
    runs: bool,
    chained: bool,
    level: usize,
    /// `xargs` or `find` adds words to it, or moves it.
    fed: bool,
    /// [`Git::elsewhere`].
    elsewhere: bool,
    /// Something before the shell or the program that runs it moves git ([`moves_git`]).
    moved: bool,
}

impl Reading {
    /// The steps of a text, run as `how` says.
    fn text(&mut self, s: &str, map: Map, how: How) {
        let How { runs, level, elsewhere, moved, .. } = how;
        if level > DEEP {
            self.open = true;
            return;
        }
        let mut lexer = Lexer::new(s, map, 0);
        lexer.steps(false);
        self.open |= lexer.open && runs;
        // What closes each open block, and whether that is in a subshell
        let mut blocks: Vec<(&str, bool)> = Vec::new();
        let mut called = false;
        let mut body = false;
        let shown = only_shown(&lexer.out);
        for (step, shown) in lexer.out.into_iter().zip(shown) {
            if step.called && !std::mem::replace(&mut called, true) {
                self.add(Does::Other, step.words.first().map_or(0, Word::at), How { runs, chained: false, level, fed: false, elsewhere, moved });
            }
            let level = level + usize::from(step.called);
            if let (Some(w), Some(last)) = (step.words.first(), blocks.last()) {
                if (w.text.as_str(), step.inside) == *last {
                    blocks.pop();
                }
            }
            blocks.extend(step.opens().into_iter().map(|closes| (closes, step.inside)));
            self.caught |= step.redirects && step.words.iter().any(|w| w.text == "exec");
            self.named.extend(step.names().map(String::from));
            let own = !step.piped_on || !FILTERS.iter().any(|f| self.named.contains(*f));
            let prints = shown && own && blocks.is_empty() && !body && !step.inside && !step.to_file && level == 0 && !self.caught;
            body = step.defines;
            let how = How { runs, chained: step.chained && level == 0, level, fed: false, elsewhere, moved };
            self.step(&step, prints, how);
            if self.said && (step.to_file || (step.piped_on && !shown)) {
                // `echo '…' | cat > f`, `{ echo '…'; } | tee f`
                self.names_push = true;
                self.wrote_git = true;
            }
            if step.to_file || self.caught {
                let mut texts = step.words.iter().chain(&step.input);
                self.names_push |= texts.clone().any(|w| may_say(&w.text, "push"));
                self.wrote_git |= texts.any(|w| may_say(&w.text, "push") || may_say_git(&w.text));
            }
        }
    }

    fn add(&mut self, does: Does, at: usize, how: How) {
        self.unread |= matches!(does, Does::Unread);
        self.steps.push(Step { does, at, runs: how.runs, chained: how.chained });
    }

    /// A step that is no push kwant read; `words` may name one.
    fn other(&mut self, does: Does, words: &[Word], at: usize, how: How) {
        self.names_push |= words.iter().any(Word::names_push);
        self.add(does, at, how);
    }

    fn inner(&mut self, script: &Word, runs: bool, how: How) {
        self.text(&script.text, Map { base: 0, of: Some(&script.from) }, How { runs, level: how.level + 1, ..how });
    }

    fn step(&mut self, step: &Written, prints: bool, how: How) {
        let words = &step.words[..];
        let at = words.first().map_or(0, Word::at);
        let first = words.first().map_or("", |w| w.text.as_str());
        let program = words.first().and_then(Word::program);
        // `printf -v X …` keeps it in a variable
        let keeps = program == Some("printf") && words.get(1).is_some_and(|w| w.text.starts_with("-v"));
        if prints && !keeps && program.is_some_and(|p| PRINTS.contains(&p) && !self.named.contains(p)) {
            let end = |w: &Word| w.from.last().copied().unwrap_or(0);
            self.printed.push((at, words.iter().map(end).max().unwrap_or(at)));
            self.printed.extend(step.input.iter().map(|w| (w.at(), end(w))));
            let idle = first == "echo" && !step.redirects && words.iter().all(Word::known);
            return self.add(if idle { Does::Idle } else { Does::Other }, at, how);
        }
        if how.level == 0 {
            let quiet = !step.piped_on && !step.redirects;
            match (first, &words[1.min(words.len())..]) {
                ("cd" | "pushd", rest) => {
                    let to = match rest.first() {
                        None => CdTo::Unread,
                        Some(w) if matches!(w.text.as_str(), "~" | "~/") => CdTo::Unread,
                        Some(w) if w.text.starts_with('-') => CdTo::Away,
                        Some(w) if w.printed && !w.script().text.contains(char::is_whitespace) => CdTo::Unread,
                        Some(w) if !w.cd_folder() => CdTo::Away,
                        Some(w) => CdTo::Folder(w.text.clone()),
                    };
                    return self.add(Does::Cd(to), at, how);
                }
                ("true" | ":", []) if quiet => return self.add(Does::Idle, at, how),
                ("sleep", [n]) if quiet && n.known() => {
                    let n = n.text.trim_end_matches(['s', 'm']);
                    if !n.is_empty() && n.chars().all(|c| c.is_ascii_digit() || c == '.') {
                        return self.add(Does::Idle, at, how);
                    }
                }
                _ => {}
            }
        }
        let mut i = 0;
        while let Some(w) = words.get(i).filter(|w| w.quotes == 0 && (SHELL_WORDS.contains(&w.text.as_str()) || w.text == "function")) {
            i += if w.text == "function" { 2 } else { 1 };
        }
        self.run(words.get(i..).unwrap_or_default(), step.input.as_ref(), Vec::new(), Git::default(), at, how);
    }

    /// How a program that runs commands of its own does so, after `git.moved` and `before`: a git
    /// among them gets both, and so does a `$VAR`.
    fn after(&mut self, how: How, git: &Git, before: &[String]) -> How {
        self.names_push |= before.iter().any(|w| names_push_unquoted(w));
        How { moved: how.moved || !git.moved.is_empty() || before.iter().any(|w| moves_shell(w)), ..how }
    }

    /// `words` as a command, after what stands before its program.
    fn run(&mut self, mut words: &[Word], input: Option<&Word>, mut before: Vec<String>, mut git: Git, at: usize, mut how: How) {
        let all = words;
        loop {
            let Some((first, rest)) = words.split_first() else {
                // `( sh ) <<< '…'`
                self.names_push |= input.is_some_and(|w| names_push_unquoted(&w.text));
                return self.other(Does::Other, all, at, how);
            };
            if is_assignment(&first.text) {
                before.push(first.text.clone());
                words = rest;
                continue;
            }
            let Some(name) = first.program() else { return self.other(Does::Unread, all, at, how) };
            if first.text.contains(char::is_whitespace) {
                // `watch 'git push'`
                let how = self.after(how, &git, &before);
                return self.inner(&joined(words), how.runs, how);
            }
            if PRINTS.contains(&name) {
                self.said |= rest.iter().chain(input).any(|w| may_say(&w.text, "push") || may_say_git(&w.text));
            }
            match name {
                "git" => {
                    git.before = before;
                    return self.git(git, all, rest, first.at(), how);
                }
                "env" => match env(rest, &mut before, &mut git.moved) {
                    Some(n) => words = &rest[n..],
                    None => return self.other(Does::Unread, all, at, how),
                },
                "eval" => {
                    let how = self.after(how, &git, &before);
                    return self.inner(&joined(rest), how.runs, how);
                }
                "find" => {
                    let how = self.after(how, &git, &before);
                    for (i, w) in rest.iter().enumerate() {
                        if matches!(w.text.as_str(), "-exec" | "-execdir" | "-ok" | "-okdir") {
                            let run = &rest[i + 1..];
                            let end = run.iter().position(|w| matches!(w.text.as_str(), ";" | "+")).unwrap_or(run.len());
                            self.run(&run[..end], None, Vec::new(), Git::default(), at, How { fed: true, ..how });
                        }
                    }
                    return self.other(Does::Other, &[], at, how);
                }
                "." | "source" => {
                    // What it is given is only there to be read
                    let given = input.is_some_and(|w| names_push_unquoted(&w.text));
                    self.names_push |= given;
                    if given || self.wrote_git || rest.iter().find(|w| w.text != "--").is_some_and(from_input) {
                        return self.other(Does::Unread, all, at, how);
                    }
                    let how = self.after(how, &git, &before);
                    return self.program(all, rest, None, at, how);
                }
                // Runs when the shell ends, so it is read last
                "trap" => {
                    self.add(Does::Other, at, how);
                    if let Some(w) = rest.iter().find(|w| w.text != "--") {
                        let how = self.after(how, &git, &before);
                        self.last.push((w.script(), how));
                    }
                    return;
                }
                _ if self.wrote_git && first.text.contains('/') => return self.other(Does::Unread, all, at, how),
                "busybox" | "toybox" | "builtin" => words = rest,
                name if SHELLS.contains(&name) => {
                    if before.iter().any(|w| w.starts_with("BASH_ENV=")) {
                        self.add(Does::Unread, at, how);
                    }
                    let how = self.after(how, &git, &before);
                    if !self.shell(all, rest, input, at, how) {
                        // A script from before may run the words it gets (`sh retry.sh git push`)
                        self.program(all, rest, input, at, how);
                    }
                    return;
                }
                name => match wrapper_len(name, rest) {
                    Some(n) => {
                        how.fed |= name == "xargs";
                        let n = (n - 1).min(rest.len());
                        before.extend(rest[..n].iter().map(|w| w.text.clone()));
                        words = &rest[n..];
                    }
                    None => {
                        let how = self.after(how, &git, &before);
                        return self.program(all, rest, input, at, how);
                    }
                },
            }
        }
    }

    /// Any other program: a `git push` among its words, or in a text it gets, may be run by it.
    fn program(&mut self, all: &[Word], rest: &[Word], input: Option<&Word>, at: usize, how: How) {
        let named = |name: &str| all.iter().any(|w| w.program().is_some_and(|p| p == name));
        let how = How { elsewhere: how.elsewhere || ELSEWHERE.iter().any(|p| named(p)), ..how };
        let steps = self.steps.len();
        if let Some(i) = rest.iter().position(|w| w.program().is_some_and(|p| p == "git")) {
            self.git(Git { before: rest[..i].iter().map(|w| w.text.clone()).collect(), ..Git::default() }, all, &rest[i + 1..], rest[i].at(), how);
        }
        let pushes = |r: &Self| r.steps[steps..].iter().any(|s| matches!(&s.does, Does::Unread) || matches!(&s.does, Does::Git(g) if g.pushes()));
        // `docker exec app sh -c '…'`
        let flag = rest.iter().rposition(|w| w.text.starts_with('-') && !w.text.starts_with("--") && w.text.contains('c')).unwrap_or(0);
        // What stands before that shell counts for it (`./retry.sh env -C app sh -c '…'`)
        let (mut inside, mut says) = (how, false);
        for i in 0..flag {
            if rest[i].program().is_some_and(|p| SHELLS.contains(&p)) {
                self.names_push |= says;
                if self.shell(all, &rest[i + 1..], input, at, inside) {
                    return;
                }
            }
            inside.moved |= moves_shell(&rest[i].text);
            says |= names_push_unquoted(&rest[i].text);
        }
        let runs = how.runs && RUN_TEXT.iter().any(|p| named(p));
        let folders = runs || rest.iter().any(|w| w.program().is_some_and(|p| MOVERS.contains(&p)));
        // `pnpm -C app exec -c '…'` goes there, but `rg -C 3 '…'` shows lines around a match, and
        // `curl -D <file>` is no folder either
        let moved = how.moved
            || rest.iter().enumerate().any(|(i, w)| {
                let to = match w.text.strip_prefix("-C") {
                    Some("") => rest.get(i + 1).map_or("", |n| n.text.as_str()),
                    to => to.unwrap_or(""),
                };
                let folder = to.len() > 3 || to.bytes().any(|b| !b.is_ascii_digit());
                moves_shell(&w.text) && (folders || folder || !w.text.starts_with('-') || w.text.starts_with("--chdir"))
            });
        let how = How { runs, moved, ..how };
        for w in rest.iter().filter(|w| w.tells_git_to_push()) {
            if pushes(self) {
                break;
            }
            self.given(w, how);
        }
        if !pushes(self) {
            self.other(Does::Other, all, at, how);
        }
        if let Some(text) = input.filter(|w| w.tells_git_to_push()) {
            self.given(text, how);
        }
    }

    /// A script or prose another program is given: read whole, and when that finds no push a line
    /// at a time, as prose has quotes that don't close (`Don't git push`).
    fn given(&mut self, w: &Word, how: How) {
        let from = self.steps.len();
        self.text(&w.text, Map { base: 0, of: Some(&w.from) }, How { level: how.level + 1, ..how });
        if self.steps[from..].iter().any(|s| matches!(&s.does, Does::Git(g) if g.pushes())) {
            return;
        }
        let mut from = 0;
        for line in w.text.split('\n') {
            if may_say(line, "push") {
                self.text(line, Map { base: from, of: Some(&w.from) }, How { level: how.level + 1, ..how });
            } else if !line.trim().is_empty() {
                self.add(Does::Other, w.from[from], how);
            }
            from += line.len() + 1;
        }
    }

    /// `sh -c '…'`, or a shell that reads its commands from a here-document, a pipe or a file.
    /// `false`, with nothing noted, when it runs a script that was there before.
    fn shell(&mut self, all: &[Word], rest: &[Word], input: Option<&Word>, at: usize, how: How) -> bool {
        let (mut script, mut stdin) = (false, false);
        let mut i = 0;
        while let Some(w) = rest.get(i).filter(|w| w.text.starts_with(['-', '+']) && w.text.len() > 1) {
            i += 1;
            if let Some(flags) = w.text.strip_prefix(['-', '+']).filter(|f| !f.starts_with('-')) {
                script |= flags.contains('c');
                stdin |= flags.contains('s');
                i += usize::from(flags.ends_with(['o', 'O']));
            } else if matches!(w.text.as_str(), "--rcfile" | "--init-file") {
                i += 1;
            } else if w.text == "--" {
                break;
            }
        }
        let operand = rest.get(i);
        // The words the script gets (`"$@"`): which of them it runs, only the shell knows
        let words = rest.get(i + usize::from(script || !stdin)..).unwrap_or_default();
        if (script || stdin || operand.is_some_and(from_input)) && words.iter().any(|w| names_push_unquoted(&w.text)) {
            self.names_push = true;
            self.add(Does::Unread, at, how);
        }
        if script {
            // `sh -c 'sh' <<< '…'`
            self.names_push |= input.is_some_and(|w| names_push_unquoted(&w.text));
            match operand {
                // Its words come from somewhere else
                Some(w) if how.fed && may_say(&w.text, "push") => self.other(Does::Unread, all, at, how),
                Some(w) => self.inner(&w.script(), how.runs, how),
                // `xargs sh -c`: what it is piped is the script
                None => self.other(if how.fed { Does::Unread } else { Does::Other }, all, at, how),
            }
            return true;
        }
        match (operand, input) {
            (Some(w), _) if !stdin && !from_input(w) && !self.wrote_git => return false,
            (_, Some(text)) if !how.fed => {
                self.add(Does::Other, at, how);
                self.inner(text, how.runs, how);
            }
            _ => self.other(Does::Unread, all, at, how),
        }
        true
    }

    fn git(&mut self, mut git: Git, all: &[Word], rest: &[Word], at: usize, how: How) {
        let mut i = 0;
        let mut alias = false;
        git.words = rest.iter().map(|w| w.text.clone()).collect();
        git.elsewhere = how.elsewhere;
        while let Some(w) = rest.get(i) {
            if w.open {
                git.open = true;
                return self.add(Does::Git(git), at, how);
            }
            if !w.text.starts_with('-') {
                break;
            }
            let value = rest.get(i + 1).filter(|_| GIT_TAKES.contains(&w.text.as_str()) || w.text == "--exec-path");
            if let Some(v) = value {
                git.open |= v.open;
                git.odd_folder |= w.text == "-C" && !v.whole_folder();
                alias |= matches!(w.text.as_str(), "-c" | "--config-env") && (v.put_in.first().is_some_and(|p| p.0 == 0) || v.text.to_ascii_lowercase().starts_with("alias."));
                i += 1;
            }
            if git.open {
                return self.add(Does::Git(git), at, how);
            }
            i += 1;
        }
        let (command, args) = (rest.get(i), rest.get(i + 1..).unwrap_or_default());
        let push = command.is_some_and(|w| w.text == "push");
        let runs_one = command.is_some_and(|w| GIT_RUNS.contains(&w.text.as_str()))
            && (args.iter().any(Word::tells_git_to_push) || (args.iter().any(|w| w.text == "git") && args.iter().any(|w| w.text == "push")));
        let unread = match command {
            Some(w) => !w.known() || (alias && !push) || runs_one || (how.fed && push),
            None => how.fed,
        };
        if unread && !push {
            return self.other(Does::Unread, all, at, how);
        }
        // A push some other program is given is named, not read
        self.names_push |= push && !how.runs;
        let spaced = git.odd_folder || rest[..i].iter().any(|w| w.quotes > 0 || w.escaped || !w.put_in.is_empty());
        git.odd_folder |= how.moved;
        self.add(Does::Git(git), at, How { runs: how.runs || spaced, ..how });
        if unread {
            self.other(Does::Unread, all, at, how);
        }
    }
}

impl Git {
    /// Where the git command stands in `words`, after git's own options.
    pub fn command(&self) -> usize {
        let mut i = 0;
        while self.words.get(i).is_some_and(|w| w.starts_with('-')) {
            i += if GIT_TAKES.contains(&self.words[i].as_str()) || self.words[i] == "--exec-path" { 2 } else { 1 };
        }
        i
    }

    pub fn pushes(&self) -> bool {
        self.words.get(self.command()).is_some_and(|w| w == "push")
    }
}

/// Whether a shell given `w` as its script reads what it is sent (`bash <(…)`, `/dev/stdin`).
fn from_input(w: &Word) -> bool {
    w.text == "-" || w.text.starts_with("<(") || w.text.ends_with("/stdin") || w.text.contains("/fd/")
}

/// `words` as the one text `eval` makes of them.
fn joined(words: &[Word]) -> Word {
    let mut out = Word::default();
    for w in words {
        let part = w.script();
        if !out.text.is_empty() {
            out.push(' ', part.at());
        }
        out.text.push_str(&part.text);
        out.from.extend(part.from);
    }
    out
}

/// How many words `env` takes before the program it runs, with the variables it sets and the
/// folders it goes to. `None` when only the shell or `env` itself knows (`-S '…'`).
fn env(rest: &[Word], before: &mut Vec<String>, moved: &mut Vec<String>) -> Option<usize> {
    let mut i = 0;
    let folder = |w: &Word| w.whole_folder().then(|| w.text.clone());
    while let Some(w) = rest.get(i) {
        let t = w.text.as_str();
        if let Some(long) = t.strip_prefix("--").filter(|l| !l.is_empty()) {
            if long.starts_with("split") {
                return None;
            }
            if let Some(d) = long.strip_prefix("chdir=") {
                moved.push((w.whole_folder() && !d.is_empty()).then(|| d.to_string())?);
            } else if long == "chdir" {
                i += 1;
                moved.push(folder(rest.get(i)?)?);
            } else if long == "unset" {
                i += 1;
            }
        } else if let Some(flags) = t.strip_prefix('-').filter(|f| !f.is_empty() && *f != "-") {
            for (at, flag) in flags.char_indices() {
                let value = &flags[at + flag.len_utf8()..];
                match flag {
                    'S' | 's' => return None,
                    'C' if value.is_empty() => {
                        i += 1;
                        moved.push(folder(rest.get(i)?)?);
                    }
                    'C' => moved.push(w.whole_folder().then(|| value.to_string())?),
                    'u' | 'P' => i += usize::from(value.is_empty()),
                    _ => continue,
                }
                break;
            }
        } else if t.contains('=') {
            before.push(w.text.clone());
        } else if t != "-" && t != "--" {
            break;
        }
        i += 1;
    }
    Some(i.min(rest.len()))
}
