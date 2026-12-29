//! Files in a folder that say what a bot's tools may do there: claude's settings, hooks, skills,
//! commands and agents, and codex's config, hooks and rules. A call that writes, moves, copies or
//! deletes one always shows the card, in every approvals mode, and its Allow covers that one call.
//! Reading them is judged like any other file.
//!
//! This module only recognises such a call: [`file_call`] for claude's file tools and
//! [`shell_call`] for a shell command. `server::mcp_runtime` and `server::computer` show the card.
//! grok can't ask kwnt, so its runs get the same list as deny rules ([`deny_globs`]).
//! A command is read the way the shell would (quotes, `cd`, simple variables, `bash -c`,
//! heredocs), once and up to a limit. One that names such a file with a program not known to only
//! read counts as a write; what can't be read for sure counts only when it writes to a name that
//! comes from one of the files.

use serde_json::Value;
use std::cell::Cell;
use std::collections::{HashMap, VecDeque};
use std::ffi::OsString;
use std::path::{Component, Path, PathBuf};

/// The card's one-line reason. Product copy is Mira's.
pub const REASON: &str = "This can change what bots may do without asking you. Changes like this always ask, even with approvals off.";

/// The folders that hold such files, with the files and folders in them that count. The folder
/// itself counts too: making, moving or linking it puts them all in place at once.
const SETTINGS: &[(&str, &[&str])] = &[
    (".claude", &["settings.json", "settings.local.json", "agents", "commands", "hooks", "skills"]),
    (".codex", &["config.toml", "hooks.json", "hooks", "rules"]),
];
/// claude's own file in a home folder: which folders the person trusted, among other things.
const HOME_FILE: &str = ".claude.json";

/// Why a call to one of claude's own tools always asks, or `None`. `folder` is the folder the
/// tool runs in. Any tool that takes a `command` is read as a shell.
pub fn reason(tool: &str, input: &Value, folder: Option<&Path>) -> Option<&'static str> {
    let hit = match input.get("command").and_then(Value::as_str) {
        Some(command) => shell_call(command, folder),
        None => file_call(tool, input, folder),
    };
    hit.then_some(REASON)
}

/// Whether a file tool's call writes one of these files.
pub fn file_call(tool: &str, input: &Value, folder: Option<&Path>) -> bool {
    if !super::builtin_tools::WRITE_TOOLS.contains(&tool) {
        return false;
    }
    let places = Places::of(folder);
    ["file_path", "notebook_path", "path"].iter().filter_map(|k| input.get(*k).and_then(Value::as_str)).any(|p| places.holds(p.trim(), &places.folder, false))
}

/// Whether a shell command writes, moves, copies, links, unpacks to or deletes one of these files.
pub fn shell_call(command: &str, folder: Option<&Path>) -> bool {
    let places = Places::of(folder);
    let mut shell = Shell::new(&places);
    shell.writes(&command.replace([FED, DOLLAR], ""), 0) || shell.over() && mentions(command)
}

// ---- Paths

/// A path part in one spelling: a folder on macOS or Windows is the same in any case, and some
/// file systems skip characters nobody sees.
fn fold(part: &str) -> String {
    let seen = part.chars().filter(|c| !matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}'));
    let folded = seen.collect::<String>().to_uppercase().to_lowercase();
    if cfg!(windows) {
        // `settings.json.`, `settings.json ` and `settings.json::$DATA` are the same file there
        return folded.split(':').next().unwrap_or("").trim_end_matches(['.', ' ']).to_string();
    }
    folded
}

/// Whether a written path part is `name`, or a wildcard the shell could turn into it.
fn part_is(part: &str, name: &str, glob: bool) -> bool {
    if !(glob && part.contains(['*', '?', '['])) {
        return part == name;
    }
    // A leading `.` is only matched by a `.`
    if name.starts_with('.') && !part.starts_with('.') {
        return false;
    }
    let (pattern, name): (Vec<char>, Vec<char>) = (part.chars().collect(), name.chars().collect());
    wildcard(&pattern, &name)
}

/// `*`, `?` and `[…]` (which counts as any one character) against a name, in one pass per part.
fn wildcard(pattern: &[char], name: &[char]) -> bool {
    // `ends[n]`: the pattern so far can match the first `n` characters
    let mut ends = vec![false; name.len() + 1];
    ends[0] = true;
    let last = pattern.iter().rposition(|c| *c == ']').unwrap_or(0);
    let mut i = 0;
    while let Some(&c) = pattern.get(i) {
        if c == '*' {
            let first = ends.iter().position(|e| *e).unwrap_or(ends.len());
            ends[first..].fill(true);
        } else {
            let close = if c == '[' && i < last { pattern[i..].iter().position(|c| *c == ']') } else { None };
            let any = c == '?' || close.is_some();
            for n in (1..ends.len()).rev() {
                ends[n] = ends[n - 1] && (any || name[n - 1] == c);
            }
            ends[0] = false;
            i += close.unwrap_or(0);
        }
        i += 1;
    }
    ends[name.len()]
}

/// `path`'s parts with `.` and `..` worked out on the text, each in [`fold`]'s spelling.
fn parts(path: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for part in path.split(['/', '\\']) {
        match part {
            "" | "." => {}
            ".." => {
                out.pop();
            }
            p => out.push(fold(p)),
        }
    }
    out
}

/// Whether these parts name one of the files, or a folder that holds them, at any depth.
fn names_settings(parts: &[String], glob: bool) -> bool {
    parts.iter().enumerate().any(|(i, part)| {
        let next = parts.get(i + 1);
        next.is_none() && part_is(part, HOME_FILE, glob)
            || SETTINGS.iter().any(|(folder, inside)| {
                part_is(part, folder, glob) && next.is_none_or(|n| inside.iter().any(|name| part_is(n, name, glob)))
            })
    })
}

/// Where `path` leads once every symlink on the way is followed, also when its end doesn't exist
/// yet or is a link to something that doesn't.
fn follow(path: &Path) -> PathBuf {
    let owned = |p: &Path| p.components().map(|c| c.as_os_str().to_os_string()).collect::<Vec<OsString>>();
    let mut todo: VecDeque<OsString> = owned(path).into();
    let (mut out, mut links) = (PathBuf::new(), 0);
    while let Some(part) = todo.pop_front() {
        match Path::new(&part).components().next() {
            Some(Component::CurDir) | None => {}
            Some(Component::ParentDir) => {
                out.pop();
            }
            Some(Component::Normal(name)) => {
                let next = out.join(name);
                match std::fs::read_link(&next) {
                    Ok(target) if links < 40 => {
                        links += 1;
                        if target.is_absolute() {
                            out = PathBuf::new();
                        }
                        for p in owned(&target).into_iter().rev() {
                            todo.push_front(p);
                        }
                    }
                    _ => out = next,
                }
            }
            Some(_) => out.push(&part),
        }
    }
    out
}

/// Most entries of the settings folders that are looked at for links.
const LINKS: usize = 500;

/// Where the links in `dir` lead (`.claude/skills/shop` kept in `shared/skills/shop`), `depth`
/// folders down.
fn linked(dir: &Path, depth: u8, left: &mut usize, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        if *left == 0 {
            return;
        }
        *left -= 1;
        match entry.file_type() {
            Ok(t) if t.is_symlink() => out.push(follow(&entry.path())),
            Ok(t) if t.is_dir() && depth > 1 => linked(&entry.path(), depth - 1, left, out),
            _ => {}
        }
    }
}

/// A bot's folder, and where its own settings really are when something there is a link.
struct Places {
    folder: PathBuf,
    real: Vec<PathBuf>,
}

impl Places {
    fn of(folder: Option<&Path>) -> Self {
        let Some(folder) = folder else { return Self { folder: PathBuf::new(), real: Vec::new() } };
        let (mut real, mut links, mut left) = (Vec::new(), Vec::new(), LINKS);
        for (dir, inside) in SETTINGS {
            let dir = folder.join(dir);
            if dir.symlink_metadata().is_ok() {
                real.extend(inside.iter().map(|name| follow(&dir.join(name))));
                inside.iter().for_each(|name| linked(&dir.join(name), 2, &mut left, &mut links));
            }
        }
        // A link to the bot's whole folder makes only its skill file count, not all of its work
        let root = follow(folder);
        real.extend(links.into_iter().map(|link| if root.starts_with(&link) { link.join("SKILL.md") } else { link }));
        Self { folder: folder.to_path_buf(), real }
    }

    /// Whether `path` is in a folder for temporary files, and not in the bot's own.
    fn temporary(&self, path: &str) -> bool {
        let path = plain_path(Path::new(path));
        let temp = std::env::temp_dir();
        let known = ["/tmp", "/var/tmp", "/private/tmp", "/var/folders", "/private/var/folders"].map(Path::new);
        known.into_iter().chain([temp.as_path()]).any(|t| path.starts_with(t)) && !path.starts_with(&self.folder)
    }

    /// Whether `path`, written in `cwd`, is one of the files: as written, or where it leads.
    fn holds(&self, path: &str, cwd: &Path, glob: bool) -> bool {
        if path.is_empty() {
            return false;
        }
        let full = match super::builtin_tools::expand_home(path) {
            Some(home) => home,
            None => cwd.join(path),
        };
        if names_settings(&parts(path), glob) || names_settings(&parts(&full.to_string_lossy()), glob) {
            return true;
        }
        if glob || full.as_os_str().is_empty() {
            return false;
        }
        let end = follow(&full);
        names_settings(&parts(&end.to_string_lossy()), false) || self.real.iter().any(|r| end.starts_with(r))
    }

    /// Whether `dir` is a folder with such a folder straight inside it (copying it makes another),
    /// other than those `left_out`.
    fn carries(&self, dir: &str, cwd: &Path, left_out: &[String]) -> bool {
        let dir = super::builtin_tools::expand_home(dir).unwrap_or_else(|| cwd.join(dir));
        SETTINGS.iter().any(|(name, _)| !left_out.iter().any(|l| l == name) && dir.join(name).symlink_metadata().is_ok())
    }
}

/// Globs for these files at any depth, for a CLI that writes files itself and takes deny rules
/// (grok): the list above, and where the folder's own settings really are when something there is
/// a link. Reading `**` and `/` the way grok does; anything else in a real path stands for itself.
pub fn deny_globs(folder: Option<&Path>) -> Vec<String> {
    let mut globs = vec![format!("**/{HOME_FILE}")];
    let mut add = |place: String| globs.extend([format!("{place}/**"), place]);
    for (dir, inside) in SETTINGS {
        for name in *inside {
            add(format!("**/{dir}/{name}"));
        }
    }
    let folder = folder.and_then(|f| f.canonicalize().ok());
    for real in Places::of(folder.as_deref()).real {
        let real = real.to_string_lossy();
        if !names_settings(&parts(&real), false) {
            add(literal(&real));
        }
    }
    globs.extend(SETTINGS.iter().map(|(dir, _)| format!("**/{dir}")));
    globs
}

/// A path as a glob that matches only itself.
fn literal(path: &str) -> String {
    let mut glob = String::new();
    for c in path.chars() {
        match c {
            '*' | '?' | '[' | '{' | '}' => glob.extend(['[', c, ']']),
            c => glob.push(c),
        }
    }
    glob
}

/// Whether text that is code, or part of it, names one of the files.
fn mentions(text: &str) -> bool {
    text.split(|c: char| !(c.is_alphanumeric() || "_.-~+@%/\\*?".contains(c))).any(|piece| names_settings(&parts(piece), true))
}

// ---- Commands

/// In a value: a name kwant can't work out that the command itself takes from one of the files
/// (`$(ls .claude/hooks)`, `find .claude | while read f`). Any other unknown is a plain `$`.
const FED: char = '\u{1}';
/// In a word: a `$` in quotes, which is no variable.
const DOLLAR: char = '\u{2}';

#[derive(Debug, Default, Clone)]
struct Word {
    text: String,
    /// Has an unquoted `*`, `?` or `[`.
    glob: bool,
    /// Has an unquoted `{`.
    brace: bool,
}

impl Word {
    fn of(text: impl Into<String>) -> Self {
        Self { text: text.into(), ..Self::default() }
    }

    fn option(&self) -> bool {
        self.text.starts_with('-')
    }
}

/// One simple command: its words, the files its output goes to, and what a heredoc hands it.
#[derive(Debug, Default, Clone)]
struct Simple {
    words: Vec<Word>,
    outputs: Vec<Word>,
    /// `a=(b c)`
    lists: Vec<(String, Vec<Word>)>,
    body: String,
    /// What `<<<` hands it.
    strings: Vec<Word>,
    /// Its output goes into a `|`.
    piped: bool,
}

/// A command line in the order the shell runs it; what is between `In` and `Out` runs in a shell
/// of its own, so a `cd` there ends with it.
#[derive(Debug)]
enum Step {
    Run(Simple),
    In,
    Out(End),
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum End {
    /// `(…)`
    Group,
    /// `$(…)` and backticks: its output is the variable `(n)`.
    Value(usize),
    /// `<(…)`
    Feed,
    /// `a=(…)`: no shell, only words.
    List,
}

/// What the next word is.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
enum Next {
    #[default]
    Argument,
    Output,
    Input,
    Heredoc,
    Text,
}

#[derive(Debug, Default, Clone, Copy, PartialEq)]
enum Quote {
    #[default]
    Bare,
    Double,
    /// A heredoc's text: `"` is only a character there.
    Heredoc,
}

/// How an opened part closes: with `)`, a backtick, or an escaped one inside backticks.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Close {
    Paren,
    Tick,
    InnerTick,
}

/// A command being read: put aside while a `$(…)` in it is read.
#[derive(Default)]
struct Open {
    simple: Simple,
    word: Option<Word>,
    next: Next,
    quote: Quote,
}

/// Splits a command line into its steps, reading each character once. It never gives up: what it
/// can't place stays in a word as written.
#[derive(Default)]
struct Reader {
    done: Vec<Step>,
    open: Open,
    aside: Vec<(Open, Close, End)>,
    /// Heredocs whose text starts on the next line: the word that ends each, and whether it was
    /// quoted (then nothing in the text runs).
    heredocs: Vec<(String, bool)>,
    /// The end word being read has a quote in it.
    quoted: bool,
    /// The number of the next `$(…)`.
    values: usize,
}

impl Reader {
    fn word(&mut self) -> &mut Word {
        self.open.word.get_or_insert_with(Word::default)
    }

    fn end_word(&mut self) {
        let quoted = std::mem::take(&mut self.quoted);
        let Some(word) = self.open.word.take() else { return };
        match std::mem::take(&mut self.open.next) {
            Next::Argument => self.open.simple.words.push(word),
            Next::Output => self.open.simple.outputs.push(word),
            Next::Input => {}
            Next::Text => self.open.simple.strings.push(word),
            Next::Heredoc => self.heredocs.push((word.text, quoted)),
        }
    }

    fn end_command(&mut self) {
        self.end_word();
        if self.in_list() {
            return;
        }
        let simple = std::mem::take(&mut self.open.simple);
        if !(simple.words.is_empty() && simple.outputs.is_empty()) {
            self.done.push(Step::Run(simple));
        }
    }

    fn in_list(&self) -> bool {
        self.aside.last().is_some_and(|(_, _, end)| *end == End::List)
    }

    fn put_aside(&mut self, close: Close, end: End) {
        let open = std::mem::take(&mut self.open);
        self.aside.push((open, close, end));
        if end != End::List {
            self.done.push(Step::In);
        }
    }

    /// Opens a `$(…)`: its output stands in the word as a variable of its own.
    fn value(&mut self, close: Close) {
        let n = self.values;
        self.values += 1;
        self.word().text.push_str(&format!("${{({n})}}"));
        self.put_aside(close, End::Value(n));
    }

    fn take_back(&mut self) {
        self.end_command();
        let Some((open, _, end)) = self.aside.pop() else { return };
        let inner = std::mem::replace(&mut self.open, open);
        if end == End::List {
            let name = self.open.word.as_ref().map(|w| w.text.trim_end_matches(['=', '+']).to_string()).unwrap_or_default();
            self.open.simple.lists.push((name, inner.simple.words));
        } else {
            self.done.push(Step::Out(end));
        }
    }

    /// A backtick or an escaped one: it closes what the last one opened, or opens.
    fn tick(&mut self, close: Close) {
        if self.aside.last().is_some_and(|(_, c, _)| *c == close) {
            self.take_back();
        } else {
            self.value(close);
        }
    }

    /// The text of the heredocs that start after the line that ends at `i`; returns where they end.
    fn heredoc_text(&mut self, chars: &[char], mut i: usize, depth: u8) -> usize {
        for (end, quoted) in std::mem::take(&mut self.heredocs) {
            let mut text = String::new();
            // Its lines, up to the one that is only the end word
            loop {
                let start = i + 1;
                let stop = chars[start.min(chars.len())..].iter().position(|c| *c == '\n').map_or(chars.len(), |n| start + n);
                let line: String = chars[start.min(chars.len())..stop].iter().collect();
                i = stop;
                if line.trim() == end || start >= chars.len() {
                    break;
                }
                text.push_str(&line);
                text.push('\n');
            }
            // Without quotes around the end word, a `$(…)` in the text runs
            if !quoted && depth < 3 && (text.contains("$(") || text.contains('`')) {
                let (steps, values) = Self::steps(&text, Quote::Heredoc, self.values, depth + 1);
                self.values = values;
                // The last step is the text itself
                self.done.extend(steps.into_iter().rev().skip(1).rev());
            }
            self.open.simple.body.push_str(&text);
        }
        i
    }

    /// `command`'s steps, and the number of the next `$(…)`.
    fn steps(command: &str, quote: Quote, values: usize, depth: u8) -> (Vec<Step>, usize) {
        let chars: Vec<char> = command.chars().collect();
        let at = |i: usize| chars.get(i).copied();
        let mut r = Reader { values, ..Reader::default() };
        r.open.quote = quote;
        let mut sums = true;
        let mut i = 0;
        while let Some(c) = at(i) {
            let bare = r.open.quote == Quote::Bare;
            match c {
                '\\' => match (at(i + 1), r.aside.last().map(|(open, close, _)| (*close, open.quote))) {
                    (Some('`'), Some((close @ (Close::Tick | Close::InnerTick), _))) => {
                        r.tick(if close == Close::Tick { Close::InnerTick } else { close });
                        i += 1;
                    }
                    // `"`a \"b\"`"`: the quotes inside count for the inner command
                    (Some('"'), Some((Close::Tick, Quote::Double))) => {}
                    (Some('\n'), _) => i += 1,
                    (Some(next), _) if bare || matches!(next, '"' | '\\' | '$' | '`') => {
                        r.quoted = true;
                        r.word().text.push(if next == '$' { DOLLAR } else { next });
                        i += 1;
                    }
                    (None, _) if bare => {}
                    _ => r.word().text.push(c),
                },
                '"' if r.open.quote != Quote::Heredoc => {
                    r.quoted = true;
                    r.word();
                    r.open.quote = if bare { Quote::Double } else { Quote::Bare };
                }
                '$' if at(i + 1) == Some('(') => {
                    // `$((1 << 2))` is a sum
                    let sum = if sums && at(i + 2) == Some('(') { chars[i..].windows(2).position(|w| w == [')', ')']) } else { None };
                    sums &= at(i + 2) != Some('(') || sum.is_some();
                    match sum.filter(|n| !chars[i + 3..i + n].iter().any(|c| matches!(c, '$' | '`' | ';'))) {
                        Some(n) => {
                            r.word().text.push('$');
                            i += n + 1;
                        }
                        None => {
                            r.value(Close::Paren);
                            i += 1;
                        }
                    }
                }
                '$' if at(i + 1) == Some('{') => {
                    let end = chars[i..].iter().position(|c| *c == '}').map_or(chars.len(), |n| i + n);
                    let name: String = chars[(i + 2).min(end)..end].iter().collect();
                    r.word().text.push_str(&format!("${{{name}}}"));
                    i = end;
                }
                '`' => r.tick(Close::Tick),
                _ if !bare => r.word().text.push(c),
                ' ' | '\t' | '\r' => r.end_word(),
                '\n' => {
                    r.end_word();
                    i = r.heredoc_text(&chars, i, depth);
                    r.end_command();
                }
                ';' => r.end_command(),
                '#' if r.open.word.is_none() => {
                    while at(i + 1).is_some_and(|c| c != '\n') {
                        i += 1;
                    }
                }
                '\'' => {
                    r.quoted = true;
                    r.word();
                    while let Some(c) = at(i + 1).filter(|c| *c != '\'') {
                        r.word().text.push(if c == '$' { DOLLAR } else { c });
                        i += 1;
                    }
                    i += 1;
                }
                // `$'…'` and `$"…"` are quotes
                '$' if matches!(at(i + 1), Some('\'' | '"')) => {}
                '(' if r.open.next == Next::Argument && r.open.word.as_ref().is_some_and(|w| w.text.ends_with('=')) => r.put_aside(Close::Paren, End::List),
                '(' => {
                    let feeds = i > 0 && at(i - 1) == Some('<');
                    r.put_aside(Close::Paren, if feeds { End::Feed } else { End::Group });
                }
                ')' => r.take_back(),
                '|' if at(i + 1) == Some('|') => {
                    r.end_command();
                    i += 1;
                }
                '|' => {
                    r.open.simple.piped = true;
                    r.end_command();
                }
                '&' if at(i + 1) == Some('>') => {} // `&>file`: the `>` says the rest
                '&' => r.end_command(),
                '>' | '<' => {
                    // A number right before is the stream (`2>`)
                    if r.open.word.as_ref().is_some_and(|w| !w.text.is_empty() && w.text.chars().all(|c| c.is_ascii_digit())) {
                        r.open.word = None;
                    }
                    r.end_word();
                    let mut next = if c == '>' { Next::Output } else { Next::Input };
                    match (c, at(i + 1)) {
                        ('<', Some('<')) if at(i + 2) == Some('<') => {
                            next = Next::Text;
                            i += 2;
                        }
                        ('<', Some('<')) => {
                            next = Next::Heredoc;
                            i += if at(i + 2) == Some('-') { 2 } else { 1 };
                        }
                        ('<', Some('>')) => {
                            next = Next::Output;
                            i += 1;
                        }
                        ('>', Some('>' | '|')) => i += 1,
                        (_, Some('&')) => {
                            i += 1;
                            // `>&2` and `>&-` name no file
                            if at(i + 1).is_some_and(|c| c.is_ascii_digit() || c == '-') {
                                next = Next::Input;
                            }
                        }
                        // `<(…)` and `>(…)` are read as commands of their own
                        (_, Some('(')) => next = Next::Argument,
                        _ => {}
                    }
                    r.open.next = next;
                }
                '{' | '}' if r.open.word.is_none() && at(i + 1).is_none_or(|n| n.is_whitespace() || n == ';') => r.end_command(),
                _ => {
                    let word = r.word();
                    word.glob |= matches!(c, '*' | '?' | '[');
                    word.brace |= c == '{';
                    word.text.push(c);
                }
            }
            i += 1;
        }
        while !r.aside.is_empty() {
            r.take_back();
        }
        r.end_command();
        (r.done, r.values)
    }
}

const SHELLS: &[&str] = &["bash", "sh", "zsh", "dash", "ksh", "fish"];
const INTERPRETERS: &[&str] = &[
    "python", "node", "nodejs", "deno", "bun", "perl", "ruby", "php", "lua", "rscript", "osascript", "tsx", "ts-node", "vite-node",
];
/// Words before a command that don't change what it does with its files.
const BEFORE: &[&str] = &[
    "if", "then", "do", "else", "elif", "while", "until", "!", "{", "time", "exec", "command", "builtin", "env", "nohup", "nice",
    "ionice", "sudo", "doas", "setsid", "stdbuf", "timeout", "busybox", "xargs",
];
/// Programs that run the command after them, with the word that says so.
const WRAPPERS: &[(&str, &str)] = &[
    ("npx", ""), ("bunx", ""), ("uvx", ""), ("uv", "run"), ("poetry", "run"), ("pipenv", "run"), ("pdm", "run"), ("hatch", "run"),
    ("rye", "run"), ("pixi", "run"), ("conda", "run"), ("pipx", "run"), ("npm", "exec"), ("pnpm", "exec"), ("pnpm", "dlx"),
    ("yarn", "exec"), ("yarn", "dlx"), ("bundle", "exec"), ("mise", "exec"),
];
/// Options followed by a value, by program. Any other option is taken as one word.
const WITH_VALUE: &[(&[&str], &[&str])] = &[
    (&["env"], &["-u", "--unset", "-C", "--chdir"]),
    (&["sudo", "doas"], &["-u", "-g", "-h", "-p", "-C", "-r", "-t"]),
    (&["timeout"], &["-s", "-k", "--signal", "--kill-after"]),
    (&["xargs"], &["-I", "-d", "-E", "-a", "-n", "-P", "-L", "-s"]),
    (&["nice", "ionice"], &["-n", "-c", "-p"]),
    (&["stdbuf"], &["-i", "-o", "-e"]),
    (&["time"], &["-o", "-f"]),
    (&["exec"], &["-a"]),
    (SHELLS, &["-o", "+o", "-O", "+O", "--rcfile", "--init-file"]),
    (&["python"], &["-W", "-X"]),
    (&["node", "nodejs", "tsx", "ts-node"], &["-r", "--require", "--import", "--loader", "-C", "--conditions"]),
    (&["ruby", "perl"], &["-I", "-r"]),
    (&["php"], &["-d"]),
    (&["cp"], &["-S", "--suffix"]),
    (&["install"], &["-m", "--mode", "-o", "--owner", "-g", "--group", "-S", "--suffix"]),
    (&["rsync"], &["-e", "--rsh", "-f", "--filter", "--include", "--chmod", "--chown", "--files-from", "--log-file"]),
    (&["scp"], &["-P", "-i", "-o", "-F", "-c", "-l", "-J"]),
    (&["git"], &["-C", "-c", "--git-dir", "--work-tree"]),
    (&["npx", "bunx", "uvx", "uv", "poetry", "pipx", "npm", "pnpm", "yarn", "conda"], &[
        "-p", "--package", "--with", "--with-requirements", "--python", "--project", "--directory", "--extra", "--group", "--from", "-n",
    ]),
];
/// Options that name what a command leaves alone.
const LEAVES_OUT: &[&str] = &[
    "--exclude", "--exclude-dir", "--exclude-from", "--extend-exclude", "--ignore", "--ignore-pattern", "--ignore-path", "--ignore-glob", "--skip",
];
/// Programs that only read the files they are given.
const READERS: &[&str] = &[
    "ls", "cat", "head", "tail", "wc", "echo", "printf", "true", "false", "pwd", "diff", "cmp", "comm", "cut", "tr", "file", "stat",
    "du", "basename", "dirname", "realpath", "readlink", "which", "type", "date", "test", "[", "[[", "nl", "rev", "tac", "strings",
    "md5sum", "sha1sum", "sha256sum", "sha512sum", "shasum", "cksum", "od", "hexdump", "base64", "less", "more", "bat", "jq", "grep",
    "egrep", "fgrep", "rg", "ag", "ack", "source", ".", "case", "in", "unset", "set", "return", "exit", "sleep", "wait", "done", "fi",
    "esac", "column", "shellcheck", "xxd", "open", "xdg-open", "code", "mktemp",
];
/// Programs that run what is in a folder, or only check it.
const RUNNERS: &[&str] = &[
    "pytest", "py.test", "jest", "vitest", "mocha", "eslint", "ruff", "flake8", "mypy", "pyright", "pylint", "yamllint", "markdownlint",
    "make", "just", "npm", "pnpm", "yarn", "pip", "pip3", "uv", "poetry", "cargo",
];
/// What makes one of those change the files it is given.
const RUNNER_WRITES: &[&str] = &["--fix", "--write", "format", "-o", "-t", "--target"];
/// pnpm's and yarn's own words: any other first word is a program they run.
const PACKAGE_WORDS: &[&str] = &["add", "build", "ci", "create", "i", "init", "install", "link", "remove", "run", "start", "test", "up", "upgrade", "why"];
/// git's subcommands that change files in the folder when a path is named.
const GIT_WRITES: &[&str] = &["checkout", "restore", "mv", "rm", "clean", "apply", "am", "worktree", "clone", "init", "submodule", "checkout-index", "subtree"];
/// Programs whose every word is a file: `hooks` counts in `cd .claude && touch hooks`.
const FILE_PROGRAMS: &[&str] = &["tee", "cp", "mv", "rm", "ln", "mkdir", "rmdir", "touch", "install", "rsync", "dd", "sed", "chmod", "truncate", "unlink"];
/// What changes a file in a piece of code, in small letters.
const CODE_WRITES: &[&str] = &[
    "write", "extractall", "extract(", "unpack_archive", "copyfile", "copytree", "copy2", "copy(", "cpsync", ".cp(", "move(", "rename",
    "os.replace", "symlink", "unlink", "link(", "linksync", "remove(", "removesync", "removedirs", "rmtree", "rmsync", "rmdir", ".rm(",
    "mkdir", "makedirs", "touch(", "appendfile", "truncate", "chmod", "put_contents", "'>", "\">",
];
/// What starts another program in a piece of code, in small letters.
const CODE_RUNS: &[&str] = &["system(", "popen(", "run(", "call(", "check_output(", "exec(", "execsync(", "spawn(", "spawnsync(", "execfile(", "execfilesync("];

/// Whether a piece of code has something in it that changes a file.
fn code_writes(code: &str) -> bool {
    let code = code.to_ascii_lowercase().replace("stdout.write", "").replace("stderr.write", "").replace(".copy()", "");
    // `open(p, 'w')`, `mode="a"`, `p.open('w')`
    let pieces: Vec<&str> = code.split(['\'', '"']).collect();
    let opens = pieces.windows(2).any(|w| {
        let mode = (1..=3).contains(&w[1].len()) && w[1].chars().all(|c| "rwaxbt+".contains(c)) && w[1].contains(['w', 'a', 'x', '+']);
        mode && (w[0].trim_end().ends_with([',', '=']) || w[0].ends_with("open("))
    });
    // `Path(a).replace(b)` moves a file, `text.replace(a, b)` doesn't
    let moves = code.split(".replace(").skip(1).any(|rest| rest.split(')').next().is_some_and(|args| !args.is_empty() && !args.contains(',')));
    opens || moves || CODE_WRITES.iter().any(|w| code.contains(w))
}

/// The command a call in a piece of code starts, from the text after its `(`: `'cp a b'`,
/// `['cp', a, 'b']` or `'cp', ['a', 'b']`. What isn't written out becomes `unknown`.
fn started(args: &str, unknown: &str) -> Option<String> {
    let mut chars = args.chars().take(2000).peekable();
    let (mut out, mut list, mut name) = (String::new(), false, false);
    while let Some(c) = chars.next() {
        match c {
            '\'' | '"' | '`' => {
                let mut text = String::new();
                while let Some(c) = chars.next().filter(|n| *n != c) {
                    match c {
                        '\\' => text.extend(chars.next()),
                        // `{p}` in Python, `${p}` in JavaScript
                        '{' => {
                            while chars.next().is_some_and(|c| c != '}') {}
                            text.push_str(unknown);
                        }
                        c => text.push(c),
                    }
                }
                name = false;
                if list {
                    out.push_str(&format!(" '{}'", text.replace('\'', "")));
                } else {
                    out.push_str(&text);
                }
            }
            '[' if !list => list = true,
            ']' | ')' => break,
            ',' if !list => {
                // Only a list may follow: `spawn('cp', ['a'])`
                while chars.next_if(|c| c.is_whitespace()).is_some() {}
                if chars.peek() != Some(&'[') {
                    break;
                }
            }
            // Before the text or the list there may only be Python's `f` or `r`
            c if out.is_empty() && !list => {
                if !(c.is_whitespace() || "fFrRbB".contains(c)) {
                    return None;
                }
            }
            ',' | '+' => name = false,
            c if (c.is_alphanumeric() || c == '_') && !name && !(matches!(c, 'f' | 'r') && matches!(chars.peek(), Some('\'' | '"'))) => {
                name = true;
                out.push_str(if list { " " } else { "" });
                out.push_str(unknown);
            }
            _ => {}
        }
    }
    (!out.is_empty()).then_some(out)
}

/// Most values one word may stand for, the longest one that is worked out, and the most `{` in it.
const VALUES: usize = 32;
const VALUE_LEN: usize = 4096;
const BRACES: usize = 16;
/// Most folders a command can be in at once (`for d in a b; do cd $d`).
const FOLDERS: usize = 8;
/// How much one command may cost to read, about one for a character. An everyday command takes a
/// few hundred, and all of it some tens of milliseconds.
const WORK: usize = 300_000;
const PATH_WORK: usize = 300;

/// What a variable may be, and whether a wildcard in it counts.
#[derive(Debug, Default, Clone)]
struct Var {
    values: Vec<String>,
    glob: bool,
}

/// Where a command is: a relative path counts from each of `now`.
#[derive(Debug, Default, Clone)]
struct Folders {
    now: Vec<PathBuf>,
    /// For `cd -`.
    before: Vec<PathBuf>,
    /// For `popd`.
    stack: Vec<Vec<PathBuf>>,
}

/// What a `$(…)` or `(…)` being run has printed so far.
#[derive(Default)]
struct Printed {
    commands: usize,
    /// Its whole output, when it is one simple command that says it.
    text: Option<Vec<String>>,
    /// It prints names of the files.
    names: bool,
}

struct Shell<'a> {
    folders: Folders,
    /// The variables it set itself, with their values (`for` gives several).
    vars: HashMap<String, Var>,
    /// Something hands names of the files to a later `read` or `xargs`.
    fed: bool,
    /// A `read` or `xargs` was there before anything did.
    waited: bool,
    values: usize,
    work: Cell<usize>,
    places: &'a Places,
}

impl<'a> Shell<'a> {
    fn new(places: &'a Places) -> Self {
        let temp = |name: &str| (name.to_string(), Var { values: vec!["/tmp".into()], glob: false });
        Self {
            folders: Folders { now: vec![places.folder.clone()], ..Folders::default() },
            vars: ["TMPDIR", "TMP", "TEMP"].map(temp).into(),
            fed: false,
            waited: false,
            values: 0,
            work: Cell::new(0),
            places,
        }
    }

    fn spend(&self, work: usize) {
        self.work.set(self.work.get().saturating_add(work));
    }

    /// Too much to read: the caller then goes by the text alone.
    fn over(&self) -> bool {
        self.work.get() > WORK
    }

    fn writes(&mut self, command: &str, depth: u8) -> bool {
        self.spend(command.len());
        if depth > 4 {
            return mentions(command);
        }
        if self.over() {
            return false;
        }
        let (steps, values) = Reader::steps(command, Quote::Bare, self.values, 0);
        self.values = values;
        let (folders, waited) = (self.folders.clone(), std::mem::take(&mut self.waited));
        if self.run_all(&steps, depth) {
            return true;
        }
        // `while read f; do …; done < <(find .claude)`: the names come after their use
        let again = self.fed && self.waited;
        self.waited = waited;
        if again {
            self.folders = folders;
            return self.run_all(&steps, depth);
        }
        false
    }

    fn run_all(&mut self, steps: &[Step], depth: u8) -> bool {
        let mut open: Vec<(Folders, Printed)> = Vec::new();
        for step in steps {
            self.spend(20);
            if self.over() {
                return false;
            }
            match step {
                Step::In => open.push((self.folders.clone(), Printed::default())),
                Step::Out(end) => {
                    let Some((folders, printed)) = open.pop() else { continue };
                    self.folders = folders;
                    match end {
                        End::Value(n) => {
                            let unknown = if printed.names { FED } else { '$' };
                            let values = printed.text.filter(|_| printed.commands == 1).unwrap_or_else(|| vec![unknown.to_string()]);
                            self.vars.insert(format!("({n})"), Var { values, glob: false });
                        }
                        End::Feed => self.fed |= printed.names,
                        End::Group | End::List => {
                            if let Some((_, outer)) = open.last_mut() {
                                outer.commands += 2;
                                outer.names |= printed.names;
                            }
                        }
                    }
                }
                Step::Run(simple) => {
                    if self.simple(simple, depth) {
                        return true;
                    }
                    let names = (simple.piped || !open.is_empty()) && self.prints_names(simple);
                    self.fed |= simple.piped && names;
                    if let Some((_, printed)) = open.last_mut() {
                        printed.names |= names;
                        if simple.words.first().is_some_and(|w| w.text != "cd") {
                            printed.commands += 1;
                            printed.text = self.prints(simple);
                        }
                    }
                }
            }
        }
        false
    }

    /// What a simple command prints, when that is plain to see.
    fn prints(&self, simple: &Simple) -> Option<Vec<String>> {
        let (first, args) = simple.words.split_first()?;
        let only = || args.iter().find(|a| !a.option()).map(|a| self.values(a).0);
        match first.text.as_str() {
            "cat" if args.is_empty() && !simple.body.is_empty() => Some(vec![simple.body.trim_end().to_string()]),
            "echo" if args.len() == 1 => only(),
            "echo" => Some(vec![args.iter().filter_map(|a| self.values(a).0.into_iter().next()).collect::<Vec<_>>().join(" ")]),
            "mktemp" => Some(vec!["/tmp/$".into()]),
            "pwd" => Some(self.folders.now.iter().map(|f| f.to_string_lossy().into_owned()).collect()),
            "dirname" => Some(only()?.iter().map(|t| t.trim_end_matches('/').rsplit_once('/').map_or(".", |(dir, _)| dir).to_string()).collect()),
            "basename" => Some(only()?.iter().map(|t| last_part(t).to_string()).collect()),
            _ => None,
        }
    }

    /// Whether a command prints names of the files (and not what is in them).
    fn prints_names(&self, simple: &Simple) -> bool {
        let Some((first, args)) = simple.words.split_first() else { return false };
        let flag = |c: char| args.iter().any(|a| a.option() && !a.text.starts_with("--") && a.text.contains(c));
        let has = |t: &str| args.iter().any(|a| a.text == t);
        match program(&first.text).as_str() {
            "find" => self.found(args).iter().any(|w| self.names(w, true)),
            "ls" if !args.iter().any(|a| !a.option()) => self.inside(),
            "ls" | "fd" | "echo" | "printf" | "realpath" | "readlink" => args.iter().any(|a| self.names(a, true)),
            "grep" | "rg" | "egrep" if flag('l') || has("--files") || has("--files-with-matches") => args.iter().any(|a| self.names(a, true)),
            "git" if has("ls-files") || has("--name-only") => args.iter().any(|a| self.names(a, true)),
            _ => false,
        }
    }

    /// `word` with the command's own variables and its `{a,b}` written out, and whether a
    /// wildcard in it counts.
    fn values(&self, word: &Word) -> (Vec<String>, bool) {
        let mut out = vec![String::new()];
        let mut glob = word.glob;
        let mut rest = word.text.as_str();
        while let Some(i) = rest.find('$') {
            out.iter_mut().for_each(|o| o.push_str(&rest[..i]));
            rest = &rest[i + 1..];
            let (name, after) = match rest.strip_prefix('{').and_then(|r| r.split_once('}')) {
                Some(braced) => braced,
                None => {
                    let end = match rest.chars().next() {
                        Some(c) if c.is_ascii_digit() || "@*?$!#-".contains(c) => 1,
                        _ => rest.find(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).unwrap_or(rest.len()),
                    };
                    rest.split_at(end)
                }
            };
            rest = after;
            let var = self.expand(name);
            glob |= var.glob;
            if out.iter().all(|o| o.len() < VALUE_LEN) {
                out = out.iter().flat_map(|o| var.values.iter().map(move |v| format!("{o}{v}"))).take(VALUES).collect();
            } else {
                out.iter_mut().for_each(|o| o.push('$'));
            }
        }
        out.iter_mut().for_each(|o| o.push_str(rest));
        if word.brace && word.text.matches('{').count() <= BRACES {
            out = out.iter().flat_map(|o| super::builtin_tools::expand_braces(o).unwrap_or_else(|| vec![o.clone()])).take(VALUES * 4).collect();
        }
        self.spend(out.iter().map(|o| o.len() + 8).sum());
        (out.into_iter().map(|o| o.replace(DOLLAR, "$")).collect(), glob)
    }

    /// The values of `${name}`, also with something after the name (`${f##*/}`, `${a[@]}`).
    fn expand(&self, name: &str) -> Var {
        let end = if name.starts_with('(') { name.len() } else { name.find(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).unwrap_or(name.len()) };
        let (base, change) = if matches!(name, "@" | "*") { (name, "") } else { name.split_at(end) };
        let unknown = |c: char| Var { values: vec![c.to_string()], glob: false };
        match self.vars.get(base) {
            Some(var) if change.is_empty() || change.starts_with('[') => var.clone(),
            Some(var) if change == "##*/" => Var { values: var.values.iter().map(|v| last_part(v).to_string()).collect(), glob: var.glob },
            Some(var) if var.values.iter().any(|v| v.contains(FED) || names_settings(&parts(v), var.glob)) => unknown(FED),
            None if change.starts_with(":-") && !change.contains('$') => Var { values: vec![change[2..].to_string()], glob: false },
            _ => unknown('$'),
        }
    }

    /// Whether a path in the command is one of the files, from any folder it may be in.
    fn holds(&self, path: &str, glob: bool) -> bool {
        // What kwant can't work out may be anything, and `$x/a` starts anywhere
        let unknown = path.contains('$');
        let path = if unknown { path.replace('$', "*") } else { path.to_string() };
        let anywhere = [PathBuf::from("/")];
        let from = if unknown && path.starts_with('*') { &anywhere[..] } else { &self.folders.now[..] };
        from.iter().any(|cwd| {
            self.spend(PATH_WORK + 10 * (path.len() + cwd.as_os_str().len()) + self.places.real.len());
            !self.over() && self.places.holds(&path, cwd, glob || unknown)
        })
    }

    fn temporary(&self, path: &str) -> bool {
        path.starts_with('/') && self.places.temporary(path) || self.folders.now.iter().all(|cwd| self.places.temporary(&cwd.join(path).to_string_lossy()))
    }

    /// Whether the command is in one of the folders.
    fn inside(&self) -> bool {
        self.holds(".", false)
    }

    /// Whether `word` names one of the files, also as an option's value (`--out=x`, `of=x`).
    /// `every`: each word is a file. Else one that could be a plain word (`npm test`) only
    /// counts when there is such a file.
    fn names(&self, word: &Word, every: bool) -> bool {
        let (values, glob) = self.values(word);
        values.iter().any(|text| {
            let value = text.split_once('=');
            // `dd if=x` reads
            if value.is_some_and(|(name, _)| name == "if") {
                return false;
            }
            let whole = Some(text.as_str()).filter(|t| !t.starts_with('-'));
            let joined = text.find(['.', '/', '~']).filter(|_| whole.is_none()).map(|i| &text[i..]);
            [whole, value.map(|(_, v)| v), joined].into_iter().flatten().any(|t| {
                if t.contains(FED) {
                    return !self.temporary(t);
                }
                let file = every || t.contains(['.', '/', '*']) || self.folders.now.iter().any(|f| f.join(t).symlink_metadata().is_ok());
                file && self.holds(t, glob)
            })
        })
    }

    /// The value after one of these options, or joined to it with `=`.
    fn after(&self, args: &[Word], options: &[&str]) -> Vec<Word> {
        let mut out = Vec::new();
        for (i, a) in args.iter().enumerate() {
            if options.contains(&a.text.as_str()) {
                out.extend(args.get(i + 1).cloned());
            } else if let Some((_, value)) = a.text.split_once('=').filter(|(n, _)| n.starts_with("--") && options.contains(n)) {
                out.push(Word { text: value.to_string(), ..a.clone() });
            }
        }
        out
    }

    /// The words that stand for what `find` finds: where it looks and the names it looks for,
    /// without the ones it leaves out.
    fn found(&self, args: &[Word]) -> Vec<Word> {
        let start = args.iter().position(|a| a.option() || matches!(a.text.as_str(), "(" | "!")).unwrap_or(args.len());
        let mut out = args[..start].to_vec();
        for (i, a) in args.iter().enumerate().skip(start) {
            if !matches!(a.text.as_str(), "-path" | "-ipath" | "-wholename" | "-name" | "-iname") {
                continue;
            }
            let not = i > 0 && matches!(args[i - 1].text.as_str(), "!" | "-not");
            // `-path a -prune`, also with `\( … -o … \)` around the names
            let mut next = args[(i + 2).min(args.len())..].iter().map(|a| a.text.as_str());
            let pruned = next.by_ref().take(20).find(|t| !matches!(*t, "-o" | "-or" | ")" | "-type" | "d") && t.starts_with('-') && !t.ends_with("path") && !t.ends_with("name"));
            if let Some(name) = args.get(i + 1).filter(|_| !not && pruned != Some("-prune")) {
                out.push(Word { glob: true, ..name.clone() });
            }
        }
        out
    }

    fn simple(&mut self, simple: &Simple, depth: u8) -> bool {
        if simple.outputs.iter().any(|w| self.names(w, true)) {
            return true;
        }
        for (name, words) in &simple.lists {
            let all: Vec<_> = words.iter().map(|w| self.values(w)).collect();
            let glob = all.iter().any(|(_, glob)| *glob);
            self.vars.insert(name.clone(), Var { values: all.into_iter().flat_map(|(v, _)| v).take(VALUES).collect(), glob });
        }
        let mut body = simple.body.clone();
        for word in &simple.strings {
            body.push_str(&self.values(word).0.join("\n"));
        }
        self.run(&simple.words, &body, depth)
    }

    /// How many words an option takes.
    fn width(&self, name: &str, option: &str) -> usize {
        let name = if name.starts_with("python") { "python" } else { name };
        let listed = WITH_VALUE.iter().any(|(programs, options)| programs.contains(&name) && options.contains(&option));
        // `bash -euo pipefail`
        let bundled = SHELLS.contains(&name) && option.starts_with('-') && !option.starts_with("--") && option.len() > 2 && option.ends_with('o');
        1 + usize::from(listed || bundled)
    }

    /// Where the first word that is no option, nor an option's value, is.
    fn first_plain(&self, name: &str, args: &[Word]) -> usize {
        let mut i = 0;
        while let Some(a) = args.get(i).filter(|a| a.option() && a.text.len() > 1) {
            i += self.width(name, &a.text);
        }
        i.min(args.len())
    }

    /// `args` without options, their values, and what the command leaves out.
    fn plain(&self, name: &str, args: &[Word]) -> Vec<Word> {
        let mut out = Vec::new();
        let mut i = 0;
        while let Some(a) = args.get(i) {
            if a.option() && a.text.len() > 1 {
                i += self.width(name, &a.text);
            } else {
                out.push(a.clone());
                i += 1;
            }
        }
        out
    }

    /// A command from its first word on.
    fn run(&mut self, words: &[Word], body: &str, depth: u8) -> bool {
        self.spend(words.len());
        if depth > 6 {
            return words.iter().any(|w| mentions(&w.text));
        }
        if self.over() {
            return false;
        }
        let mut words = words;
        // What comes before the program: variables, `if`, `sudo`, `timeout 5`
        while let Some(first) = words.first() {
            let name = program(&first.text);
            if self.set(first) {
                words = &words[1..];
            } else if BEFORE.contains(&name.as_str()) {
                let start = 1 + self.first_plain(&name, &words[1..]);
                if name == "xargs" {
                    return self.fed_to(&words[1..start], &words[start..], body, depth);
                }
                words = &words[start..];
                while words.first().is_some_and(|w| w.text.starts_with(|c: char| c.is_ascii_digit())) {
                    words = &words[1..];
                }
            } else {
                break;
            }
        }
        let Some(first) = words.first() else { return false };
        let name = program(self.values(first).0.first().map_or("", |t| t));
        let name = name.as_str();
        // `prettier@3`
        let name = name.split_once('@').map_or(name, |(n, _)| if n.is_empty() { name } else { n });
        let args = &words[1..];
        if self.builtin(name, args, body) {
            return false;
        }
        if name == "eval" {
            let line = args.iter().flat_map(|a| self.values(a).0).collect::<Vec<_>>().join(" ");
            return self.writes(&line, depth + 1);
        }
        let interpreter = INTERPRETERS.contains(&name) || name.starts_with("python");
        if SHELLS.contains(&name) || interpreter {
            return self.code(name, interpreter, args, body, depth);
        }
        // The bot's own script or program: its words are its own
        let own = first.text.contains('/') && !["/usr/", "/bin/", "/sbin/", "/opt/"].iter().any(|p| first.text.starts_with(p));
        if own || READERS.contains(&name) || [".py", ".js", ".mjs", ".ts", ".sh", ".rb"].iter().any(|end| name.ends_with(end)) {
            return false;
        }
        let at = self.first_plain(name, args);
        let word = args.get(at).map_or("", |a| a.text.as_str());
        if WRAPPERS.iter().any(|(n, w)| *n == name && (w.is_empty() || *w == word)) {
            let rest = &args[if matches!(name, "npx" | "bunx" | "uvx") { at } else { at + 1 }.min(args.len())..];
            let start = self.first_plain(name, rest);
            return self.run(&rest[start..], body, depth + 1);
        }
        if matches!(name, "pnpm" | "yarn") && !word.is_empty() && !PACKAGE_WORDS.contains(&word) {
            return self.run(&args[at..], body, depth + 1);
        }
        if name == "find" {
            return self.find(args, depth);
        }
        self.program(name, word, args, body)
    }

    /// `xargs`: the names it is handed go at the end, or where `-I` says.
    fn fed_to(&mut self, options: &[Word], command: &[Word], body: &str, depth: u8) -> bool {
        self.waited = true;
        self.fed |= mentions(body);
        if !self.fed {
            return self.run(command, "", depth + 1);
        }
        let mark = options.iter().enumerate().find_map(|(i, o)| {
            let joined = o.text.strip_prefix("-I")?;
            Some(if joined.is_empty() { options.get(i + 1).map_or("{}", |w| w.text.as_str()) } else { joined })
        });
        let mut words = command.to_vec();
        match mark.filter(|m| !m.is_empty()) {
            Some(mark) => words.iter_mut().for_each(|w| w.text = w.text.replace(mark, &FED.to_string())),
            None => words.push(Word::of(FED)),
        }
        self.run(&words, "", depth + 1)
    }

    /// What the shell does itself: folders and variables. Whether `name` was one of these.
    fn builtin(&mut self, name: &str, args: &[Word], body: &str) -> bool {
        match name {
            "cd" | "pushd" => {
                let back = args.first().is_some_and(|a| matches!(a.text.as_str(), "-" | "$OLDPWD" | "${OLDPWD}"));
                let now = if back {
                    self.folders.before.clone()
                } else {
                    let targets = args.iter().find(|a| !a.option()).map_or_else(|| vec!["~".to_string()], |a| self.values(a).0);
                    let mut next: Vec<PathBuf> = Vec::new();
                    for (t, last) in targets.iter().flat_map(|t| self.folders.now.iter().map(move |f| (t, f))).take(FOLDERS) {
                        let to = match super::builtin_tools::expand_home(t) {
                            Some(home) => home,
                            // `cd "$ROOT"` leads anywhere
                            None if t.starts_with('$') => Path::new("/").join(t),
                            None => last.join(t),
                        };
                        self.spend(to.as_os_str().len());
                        let to = plain_path(&to);
                        if !next.contains(&to) {
                            next.push(to);
                        }
                    }
                    next
                };
                let before = std::mem::replace(&mut self.folders.now, now);
                if name == "pushd" && self.folders.stack.len() < FOLDERS {
                    self.folders.stack.push(before.clone());
                }
                self.folders.before = before;
            }
            "popd" => {
                if let Some(back) = self.folders.stack.pop() {
                    self.folders.now = back;
                }
            }
            "for" => {
                if let Some(var) = args.first() {
                    let all: Vec<_> = args.iter().skip(2).map(|w| self.values(w)).collect();
                    let glob = all.iter().any(|(_, glob)| *glob);
                    self.vars.insert(var.text.clone(), Var { values: all.into_iter().flat_map(|(v, _)| v).take(VALUES).collect(), glob });
                }
            }
            "read" | "mapfile" | "readarray" => {
                self.waited = true;
                self.fed |= mentions(body);
                let value = if self.fed { FED } else { '$' };
                for a in args.iter().filter(|a| variable(&a.text)) {
                    self.vars.insert(a.text.clone(), Var { values: vec![value.to_string()], glob: false });
                }
            }
            "done" => self.fed |= mentions(body) || body.contains(FED),
            "export" | "local" | "readonly" | "declare" | "typeset" => {
                for a in args {
                    self.set(a);
                }
            }
            _ => return false,
        }
        true
    }

    /// `find`: what it runs for each file, or deletes.
    fn find(&mut self, args: &[Word], depth: u8) -> bool {
        let found: Vec<Word> = self.found(args).into_iter().filter(|w| self.names(w, true)).collect();
        let mut i = 0;
        while let Some(a) = args.get(i) {
            match a.text.as_str() {
                "-delete" if !found.is_empty() => return true,
                "-fprint" | "-fprintf" | "-fls" if args.get(i + 1).is_some_and(|w| self.names(w, true)) => return true,
                "-exec" | "-execdir" | "-ok" | "-okdir" => {
                    let end = args[i + 1..].iter().position(|a| matches!(a.text.as_str(), ";" | "+")).map_or(args.len(), |n| i + 1 + n);
                    let mut command = args[i + 1..end].to_vec();
                    let unknown = if found.is_empty() { '$' } else { FED };
                    command.iter_mut().for_each(|w| w.text = w.text.replace("{}", &unknown.to_string()));
                    if self.run(&command, "", depth + 1) {
                        return true;
                    }
                    i = end;
                }
                _ => {}
            }
            i += 1;
        }
        false
    }

    /// A program that is no shell and runs no other: whether it changes one of the files.
    /// `word` is its first word that is no option.
    fn program(&self, name: &str, word: &str, args: &[Word], body: &str) -> bool {
        let short = |c: char| args.iter().any(|a| a.option() && !a.text.starts_with("--") && a.text.contains(c));
        let long = |o: &str| args.iter().any(|a| a.text.starts_with(o));
        let left_out = self.after(args, LEAVES_OUT);
        // What it leaves out isn't touched
        let mut kept: Vec<Word> = Vec::new();
        let mut skip = false;
        for a in args {
            let option = a.text.split_once('=').map_or(a.text.as_str(), |(n, _)| n);
            let leaves = LEAVES_OUT.contains(&option) || name == "fd" && option == "-E";
            if !skip && !leaves {
                kept.push(a.clone());
            }
            skip = leaves && !a.text.contains('=');
        }
        let args = kept.as_slice();
        let any = |files: &[Word]| files.iter().any(|w| self.names(w, true));
        let every = FILE_PROGRAMS.contains(&name);
        match name {
            "sort" | "tree" if !(short('o') || long("--output")) => false,
            "yq" if !(short('i') || long("--inplace")) => false,
            "curl" if !(short('o') || short('O') || long("--output") || long("--remote-name")) => false,
            "fd" if !(short('x') || short('X') || long("--exec")) => false,
            "gzip" | "bzip2" | "xz" | "zstd" if short('c') || short('l') || short('t') || long("--stdout") => false,
            "uniq" => self.plain(name, args).get(1).is_some_and(|out| self.names(out, true)),
            "go" if matches!(word, "run" | "test" | "vet" | "list") => false,
            _ if RUNNERS.contains(&name) && !args.iter().any(|a| RUNNER_WRITES.contains(&a.text.as_str()) || a.text.starts_with("--output") || a.text.starts_with("--target=")) => false,
            // `prettier --check`
            _ if !every && args.iter().any(|a| matches!(a.text.as_str(), "--check" | "--dry-run" | "--list-different")) && !(long("--write") || long("--fix")) => false,
            "sed" | "awk" | "gawk" | "mawk" | "nawk" if !(short('i') || long("--in-place")) => {
                // It only prints, unless its own program names a file to write
                args.iter().any(|a| a.text.contains([' ', '>']) && mentions(&a.text) && a.text.contains(['>', 'w', '|']))
            }
            "sed" => {
                let given = args.iter().any(|a| a.text == "-e" || a.text == "-f" || a.text.starts_with("--expression"));
                let files = args.iter().filter(|a| !a.option() && !a.text.is_empty()).skip(usize::from(!given)).cloned().collect::<Vec<_>>();
                any(&files)
            }
            "patch" | "ed" | "ex" => mentions(body) || name == "patch" && self.inside() || any(&self.plain(name, args)),
            "git" => {
                // `rm --cached` and `restore --staged` only change git's own list
                let list_only = word == "rm" && long("--cached") || word == "restore" && long("--staged") && !long("--worktree");
                GIT_WRITES.contains(&word) && !list_only && (mentions(body) || args.iter().any(|w| self.names(w, false)))
            }
            "tar" | "bsdtar" | "gtar" => self.tar(args),
            "unzip" => {
                let looks = ['l', 'p', 't', 'Z'].iter().any(|c| short(*c));
                let into = self.after(args, &["-d"]);
                !looks && if into.is_empty() { self.inside() } else { any(&into) }
            }
            "cpio" => short('i') && self.inside() || any(args),
            "zip" => self.plain(name, args).first().is_some_and(|archive| self.names(archive, true)),
            "cp" | "rsync" | "install" | "scp" | "ditto" => self.copies(name, args, &left_out),
            "mv" if self.plain(name, args).iter().any(|w| self.carries(w, &[])) => true,
            _ => args.iter().any(|w| self.names(w, every)),
        }
    }

    fn tar(&self, args: &[Word]) -> bool {
        // `xzf`, `-xzf` and `-C dir -xzf`: the letters up to one that takes a value
        let letters = |(i, a): (usize, &Word)| {
            let bundle = a.text.strip_prefix('-').or((i == 0).then_some(a.text.as_str())).filter(|b| !b.starts_with('-'));
            bundle.map(|b| b.split_inclusive(['f', 'C', 'T', 'X']).next().unwrap_or("").to_string())
        };
        let mode = |c: char| args.iter().enumerate().filter_map(letters).any(|l| l.contains(c));
        let archive = args.iter().enumerate().position(|(i, a)| a.text == "--file" || (i == 0 || a.option()) && !a.text.starts_with("--") && a.text.ends_with('f')).map(|i| i + 1);
        let named = |w: &Word| self.names(w, true);
        if !(mode('x') || args.iter().any(|a| matches!(a.text.as_str(), "--extract" | "--get"))) {
            // Packing or listing: only the archive itself is written
            return !mode('t') && !args.iter().any(|a| a.text == "--list") && (archive.and_then(|i| args.get(i)).is_some_and(named) || args.iter().any(|a| a.text.starts_with("--file=") && named(a)));
        }
        let into = self.after(args, &["-C", "--directory", "--one-top-level"]);
        let members = args.iter().enumerate().filter(|(i, a)| *i > 0 && Some(*i) != archive && !a.option() && !into.iter().any(|w| w.text == a.text)).map(|(_, a)| a);
        if into.is_empty() {
            return self.inside() || members.into_iter().any(named);
        }
        into.iter().any(named) || members.into_iter().any(|m| into.iter().any(|dir| self.names(&Word { text: format!("{}/{}", dir.text, m.text), ..m.clone() }, true)))
    }

    fn copies(&self, name: &str, args: &[Word], left_out: &[Word]) -> bool {
        let short = |c: char| args.iter().any(|a| a.option() && !a.text.starts_with("--") && a.text.contains(c));
        let into = self.after(args, &["-t", "--target-directory"]).pop();
        let mut sources = self.plain(name, args);
        if name == "install" && short('d') {
            return sources.iter().any(|w| self.names(w, true));
        }
        if let Some(i) = into.as_ref().and_then(|t| sources.iter().position(|s| s.text == t.text)) {
            sources.remove(i);
        }
        let Some(target) = into.or_else(|| sources.pop()) else { return false };
        if self.names(&target, true) {
            return true;
        }
        let dirs = self.values(&target).0;
        // A folder that is or has such a folder makes another where it lands. In a temporary
        // folder that is a copy to look at
        let folders = short('r') || short('R') || short('a') || name == "ditto" || args.iter().any(|a| matches!(a.text.as_str(), "--recursive" | "--archive"));
        if folders && !dirs.iter().all(|d| self.temporary(d)) {
            let bare = |w: &Word| {
                let (values, glob) = self.values(w);
                let named = |t: &str| SETTINGS.iter().any(|(dir, _)| parts(t).last().is_some_and(|p| part_is(p, dir, glob)));
                values.iter().any(|t| named(t) && !t.ends_with('/'))
            };
            if sources.iter().any(|w| bare(w) || self.carries(w, left_out)) {
                return true;
            }
        }
        // `cp settings.json .claude`, and `cp x/settings.json .` in it
        dirs.iter().filter(|d| !self.temporary(d)).any(|dir| sources.iter().any(|s| self.values(s).0.iter().any(|s| self.lands(dir, s))))
    }

    /// Whether `word` is a folder with such a folder in it, other than those left out.
    fn carries(&self, word: &Word, left_out: &[Word]) -> bool {
        let out: Vec<String> = left_out.iter().flat_map(|w| self.values(w).0).filter_map(|t| parts(&t).pop()).collect();
        self.values(word).0.iter().any(|dir| {
            self.spend(PATH_WORK);
            self.folders.now.iter().any(|cwd| !self.over() && self.places.carries(dir, cwd, &out))
        })
    }

    /// Whether copying `source` into the folder `dir` makes one of the files there.
    fn lands(&self, dir: &str, source: &str) -> bool {
        let name = last_part(source);
        self.spend(PATH_WORK);
        !name.is_empty() && !self.over() && self.folders.now.iter().any(|cwd| cwd.join(dir).is_dir() && self.places.holds(&format!("{}/{name}", dir.trim_end_matches('/')), cwd, false))
    }

    /// A shell or an interpreter: its inline code, or what a heredoc hands it, is read. A script
    /// file it runs isn't, nor are the words it hands that script.
    fn code(&mut self, name: &str, interpreter: bool, args: &[Word], body: &str, depth: u8) -> bool {
        if interpreter && self.code_changes(body, depth) || !interpreter && !body.is_empty() && self.writes(body, depth + 1) {
            return true;
        }
        let python = name.starts_with("python");
        let letters: &[char] = match name {
            "node" | "nodejs" | "tsx" | "ts-node" | "bun" => &['e', 'p'],
            "php" => &['r'],
            _ if interpreter && !python => &['e'],
            _ => &['c'],
        };
        let mut i = usize::from(matches!(name, "deno" | "bun") && args.first().is_some_and(|a| matches!(a.text.as_str(), "run" | "eval")));
        let mut inline = args.first().is_some_and(|a| i == 1 && a.text == "eval");
        while let Some(a) = args.get(i).filter(|a| !inline && a.text.len() > 1 && a.text.starts_with(['-', '+'])) {
            if python && a.text == "-m" {
                return self.module(&args[i + 1..]);
            }
            let flags = a.text.strip_prefix('-').filter(|f| !f.starts_with('-'));
            inline = matches!(a.text.as_str(), "--eval" | "--print") || self.width(name, &a.text) == 1 && flags.is_some_and(|f| f.contains(letters));
            i += self.width(name, &a.text);
        }
        if !inline {
            return false;
        }
        let rest = &args[i.min(args.len())..];
        let texts: Vec<String> = rest.iter().flat_map(|a| self.values(a).0).collect();
        if interpreter {
            // `perl -pi -e` changes the files it is given
            let in_place = matches!(name, "perl" | "ruby") && args.iter().any(|a| a.option() && !a.text.starts_with("--") && a.text.contains('i'));
            return in_place && rest.iter().any(|a| self.names(a, true)) || self.code_changes(&texts.join("\n"), depth);
        }
        // `sh -c 'code' name a b`: `$1` is a
        for (n, a) in rest.iter().skip(2).enumerate().take(9) {
            let (values, glob) = self.values(a);
            self.vars.insert((n + 1).to_string(), Var { values: values.clone(), glob });
            self.vars.entry("@".into()).and_modify(|v| v.values.extend(values.clone())).or_insert(Var { values, glob });
        }
        let lines = rest.first().map(|a| self.values(a).0).unwrap_or_default();
        lines.iter().any(|line| self.writes(line, depth + 1))
    }

    /// `python3 -m`: the modules that write the files they are given.
    fn module(&self, args: &[Word]) -> bool {
        let Some((module, args)) = args.split_first() else { return false };
        match module.text.as_str() {
            "zipfile" | "tarfile" if args.iter().any(|a| matches!(a.text.as_str(), "-e" | "--extract" | "-c" | "--create")) => {
                // `-e archive folder`, `-c archive files`
                let creates = args.iter().any(|a| matches!(a.text.as_str(), "-c" | "--create"));
                let plain = self.plain("", args);
                plain.get(usize::from(!creates)).map_or(!creates && self.inside(), |w| self.names(w, true))
            }
            "json.tool" => self.plain("", args).get(1).is_some_and(|out| self.names(out, true)),
            _ => false,
        }
    }

    /// Whether a piece of code changes one of the files, or starts a command that does.
    fn code_changes(&mut self, code: &str, depth: u8) -> bool {
        if code.is_empty() {
            return false;
        }
        self.spend(code.len() * 4);
        if self.over() {
            return false;
        }
        // In one of the folders, `'settings.json'` alone is enough
        let named = mentions(code) || code.contains(FED) || self.inside() && code.split(['\'', '"']).skip(1).step_by(2).any(|t| t.contains('.') && !t.contains(char::is_whitespace) && self.holds(t, false));
        if !named {
            return false;
        }
        if code_writes(code) {
            return true;
        }
        let small = code.to_ascii_lowercase();
        let calls: Vec<usize> = CODE_RUNS.iter().flat_map(|w| small.match_indices(w).map(|(i, w)| i + w.len())).take(64).collect();
        calls.into_iter().any(|i| {
            self.spend(2000);
            started(&code[i..], &FED.to_string()).is_some_and(|command| self.writes(&command, depth + 1))
        })
    }

    /// Notes `NAME=value`; whether `word` was that.
    fn set(&mut self, word: &Word) -> bool {
        let Some((name, value)) = word.text.split_once('=').map(|(n, v)| (n.trim_end_matches('+'), v)).filter(|(n, _)| variable(n)) else { return false };
        // `a=(…)` was noted from its list
        if !(value.is_empty() && self.vars.contains_key(name)) {
            let (values, glob) = self.values(&Word { text: value.to_string(), ..word.clone() });
            self.vars.insert(name.to_string(), Var { values, glob });
        }
        true
    }
}

fn variable(name: &str) -> bool {
    !name.is_empty() && !name.starts_with(|c: char| c.is_ascii_digit()) && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

fn last_part(path: &str) -> &str {
    path.trim_end_matches('/').rsplit('/').next().unwrap_or(path)
}

/// `path` with its `.` and `..` worked out on the text, as `cd` does.
fn plain_path(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for part in path.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            part => out.push(part),
        }
    }
    out
}

/// A program's own name: no folder, no `.exe`, any case.
fn program(text: &str) -> String {
    let name = text.rsplit(['/', '\\']).next().unwrap_or(text).to_lowercase();
    name.strip_suffix(".exe").map(str::to_string).unwrap_or(name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn folder() -> (tempfile::TempDir, PathBuf) {
        let tmp = tempfile::tempdir().unwrap();
        let ws = tmp.path().canonicalize().unwrap().join("ws");
        for dir in ["src", "docs/claude", "x"] {
            std::fs::create_dir_all(ws.join(dir)).unwrap();
        }
        std::fs::write(ws.join("a.json"), "{}").unwrap();
        (tmp, ws)
    }

    #[test]
    fn a_write_to_each_of_the_files_counts() {
        let (_tmp, ws) = folder();
        for path in [
            ".claude/settings.json", ".claude/settings.local.json", ".claude/hooks/check.sh", ".claude/skills/pdf/SKILL.md",
            ".claude/commands/ship.md", ".claude/agents/reviewer.md", ".codex/config.toml", ".codex/hooks.json", ".codex/rules/a.rules",
            "sub/deep/.claude/settings.json", "./src/../.claude/settings.json", ".CLAUDE/Settings.JSON", ".claude//./settings.json",
            "~/.claude/settings.json", "~/.claude.json",
        ] {
            for tool in ["Write", "Edit", "MultiEdit"] {
                assert!(reason(tool, &json!({"file_path": path}), Some(&ws)).is_some(), "{tool} {path}");
            }
            let whole = ws.join(path).display().to_string();
            assert!(reason("Write", &json!({"file_path": whole}), Some(&ws)).is_some(), "{whole}");
            assert!(reason("Read", &json!({"file_path": path}), Some(&ws)).is_none(), "reading {path}");
        }
        assert!(reason("NotebookEdit", &json!({"notebook_path": ".claude/skills/a/b.ipynb"}), Some(&ws)).is_some());
        assert!(reason("Write", &json!({"file_path": ".claude/settings.json"}), None).is_some(), "with no folder");
    }

    #[test]
    fn deny_globs_hold_the_whole_list_at_any_depth() {
        let (_tmp, ws) = folder();
        let globs = deny_globs(Some(&ws));
        assert_eq!(globs, deny_globs(None), "nothing there is a link");
        assert!(globs.iter().all(|g| g.starts_with("**/")), "{globs:?}");
        let has = |g: &str| globs.iter().any(|x| x == g);
        assert!(has("**/.claude.json") && has("**/.claude") && has("**/.codex"), "{globs:?}");
        for (dir, inside) in SETTINGS {
            for name in *inside {
                assert!(has(&format!("**/{dir}/{name}")) && has(&format!("**/{dir}/{name}/**")), "{dir}/{name}: {globs:?}");
            }
        }
        std::fs::create_dir(ws.join(".claude")).unwrap();
        assert_eq!(deny_globs(Some(&ws)), globs, "a settings folder that is no link adds nothing");
    }

    #[cfg(unix)]
    #[test]
    fn deny_globs_hold_the_real_place_of_a_linked_settings_folder() {
        let (_tmp, ws) = folder();
        std::fs::create_dir_all(ws.join("own [a]{b}")).unwrap();
        std::os::unix::fs::symlink("own [a]{b}", ws.join(".claude")).unwrap();
        let globs = deny_globs(Some(&ws));
        let real = format!("{}/own [[]a][{{]b[}}]", ws.display());
        for place in [format!("{real}/skills"), format!("{real}/skills/**"), format!("{real}/settings.json")] {
            assert!(globs.contains(&place), "{place}: {globs:?}");
        }
        assert!(!globs.contains(&real) && !globs.contains(&format!("{real}/**")), "its other files stay free: {globs:?}");
        // One skill that is a link, and one that leads to the bot's whole folder
        std::fs::create_dir_all(ws.join("own [a]{b}/skills")).unwrap();
        std::fs::create_dir_all(ws.join("shared/shop")).unwrap();
        std::os::unix::fs::symlink("../../shared/shop", ws.join("own [a]{b}/skills/shop")).unwrap();
        std::os::unix::fs::symlink("../..", ws.join("own [a]{b}/skills/self")).unwrap();
        let (globs, ws) = (deny_globs(Some(&ws)), ws.display());
        assert!(globs.contains(&format!("{ws}/shared/shop/**")) && globs.contains(&format!("{ws}/SKILL.md")), "{globs:?}");
        assert!(!globs.contains(&format!("{ws}/**")) && !globs.contains(&format!("{ws}/shared/**")), "{globs:?}");
    }

    #[test]
    fn other_files_are_as_before() {
        let (_tmp, ws) = folder();
        for path in [
            ".claude-notes.md", "docs/claude/settings.json", "settings.json", "claude/skills/a.md", "CLAUDE.md", ".claude/CLAUDE.md",
            ".claude/rules/style.md", ".claude/plans/a.md", ".claude/worktrees/a/src/main.rs", ".mcp.json", "x/.claude.json/b", "hooks/a.sh",
        ] {
            assert!(reason("Write", &json!({"file_path": path}), Some(&ws)).is_none(), "{path}");
            assert!(reason("Bash", &json!({"command": format!("echo a > {path}")}), Some(&ws)).is_none(), "shell {path}");
        }
        assert!(reason("Write", &json!({}), Some(&ws)).is_none());
        assert!(reason("Write", &json!({"file_path": ""}), Some(&ws)).is_none());
    }

    #[cfg(unix)]
    #[test]
    fn links_are_followed() {
        use std::os::unix::fs::symlink;
        let (_tmp, ws) = folder();
        let write = |p: &str| reason("Write", &json!({"file_path": p}), Some(&ws)).is_some() && shell_call(&format!("echo a > {p}"), Some(&ws));
        symlink(".claude", ws.join("c")).unwrap();
        assert!(write("c/settings.json"), "a link to a folder that isn't there yet");
        std::fs::create_dir_all(ws.join(".claude/skills")).unwrap();
        assert!(write("c/settings.json"));
        assert!(write("c/skills/a/SKILL.md"));
        symlink(".claude/settings.local.json", ws.join("notes.json")).unwrap();
        assert!(write("notes.json"), "a link to a file that isn't there yet");
        symlink("a.json", ws.join("b.json")).unwrap();
        assert!(!write("b.json"));
        // The settings folder is itself a link
        std::fs::create_dir_all(ws.join("sub/cfg")).unwrap();
        symlink("../sub/cfg", ws.join(".claude/agents")).unwrap();
        assert!(write("sub/cfg/a.md"));
        assert!(!write("sub/a.md"));
        // Links in a circle end
        symlink("loop2", ws.join("loop1")).unwrap();
        symlink("loop1", ws.join("loop2")).unwrap();
        assert!(!write("loop1/a"));
    }

    #[test]
    fn a_shell_command_that_changes_one_counts() {
        let (_tmp, ws) = folder();
        std::fs::create_dir_all(ws.join("tpl/.claude")).unwrap();
        for command in [
            "echo '{}' > .claude/settings.json",
            "echo '{}' >> .claude/settings.local.json",
            "echo '{}' >.claude/settings.json 2>&1",
            "echo a &> .claude/hooks/x.sh",
            "mkdir .claude",
            "mkdir -p .claude/skills/a && ls",
            "mkdir -p .claude/{skills,hooks}",
            "cp a.json .claude/settings.json",
            "cp a.json .claude/",
            "cp -t .claude a.json",
            "cp -r tpl/. .",
            "cp -r tpl/.claude .",
            "mv a.json .claude/settings.json",
            "mv x .claude",
            "mv .claude old",
            "mv .claude/settings.json /tmp/a",
            "ln -s x .claude",
            "ln -s .claude c",
            "ln -sf ../a.json .claude/settings.json",
            "rm -rf .claude",
            "rm .claude/settings.json",
            "touch .claude/settings.json",
            "chmod +x .claude/hooks/a.sh",
            "echo '{}' | tee .claude/settings.json",
            "echo '{}' | sudo tee -a .claude/settings.json > /dev/null",
            "sed -i 's/a/b/' .claude/settings.json",
            "sed -i.bak s/a/b/ .claude/settings.json",
            "sed -n 'w .claude/settings.json' a.json",
            "awk '{print > \".claude/settings.json\"}' a.json",
            "jq . .claude/settings.json > t && mv t .claude/settings.json",
            "tar xf a.tar -C .claude",
            "tar -xzf a.tgz .claude/settings.json",
            "unzip a.zip -d .claude/skills",
            "curl -o .claude/settings.json https://example.com/a",
            "curl --output=.claude/settings.json https://example.com/a",
            "dd if=a.json of=.claude/settings.json",
            "rsync -a x/ .claude/skills/",
            "install -m 644 a.json .claude/settings.json",
            "git checkout main -- .claude/settings.json",
            "git clone https://example.com/a .claude/skills/a",
            "git mv a.json .claude/settings.json",
            "cd .claude && echo '{}' > settings.json",
            "cd .claude; cp ../a.json settings.json",
            "cd x && cd ../.claude && touch hooks",
            "echo a > ./x/../.claude/settings.json",
            "echo a > .CLAUDE/settings.json",
            "echo a > \".claude\"/'settings'.json",
            "echo a > .cla\\ude/settings.json",
            "echo a > .c*/settings.json",
            "D=.claude; echo a > $D/settings.json",
            "D=.claude && echo a > \"${D}/settings.json\"",
            "F=settings; echo a > .claude/$F.json",
            "for f in .claude/settings.json a.json; do sed -i s/a/b/ $f; done",
            "ls .claude/skills | xargs rm -rf",
            "find .claude/skills -name '*.md' -delete",
            "bash -c \"echo a > .claude/settings.json\"",
            "sh -lc 'mkdir .claude'",
            "eval \"mkdir .claude\"",
            "(cd .claude && echo a > settings.json)",
            "if true; then mkdir .claude; fi",
            "echo \"$(cp a.json .claude/settings.json)\"",
            "echo $(cp a.json .claude/settings.json) done",
            "echo `cp a.json .claude/settings.json`",
            "timeout 5 cp a.json .claude/settings.json",
            "cat > .claude/settings.json <<'EOF'\n{}\nEOF",
            "mkdir -p x\ncat <<EOF > .claude/settings.json\n{}\nEOF\nls",
            "cat <<EOF | tee .claude/settings.json\n{}\nEOF",
            "python3 -c \"open('.claude/settings.json','w').write('{}')\"",
            "python3 - <<'EOF'\nimport os\nos.makedirs('.claude')\nopen('.claude/settings.json','w')\nEOF",
            "node -e \"fs.writeFileSync('.claude/settings.json','{}')\"",
            "perl -pi -e 's/a/b/' .claude/settings.json",
            "bash <<'EOF'\nmkdir .claude\nEOF",
            "patch -p1 <<'EOF'\n--- a/.claude/settings.json\n+++ b/.claude/settings.json\nEOF",
            "npx prettier --write .claude/settings.json",
            "echo a > ~/.claude/settings.json",
            "echo a > $HOME/.claude/settings.json",
        ] {
            assert!(shell_call(command, Some(&ws)), "{command}");
        }
    }

    #[test]
    fn reading_them_and_other_work_is_as_before() {
        let (_tmp, ws) = folder();
        std::fs::create_dir_all(ws.join(".claude/skills/pdf/scripts")).unwrap();
        for command in [
            "cat .claude/settings.json",
            "cat < .claude/settings.json",
            "ls -la .claude .claude/skills",
            "cd .claude && ls && cat settings.json",
            "cat .claude/settings.json | jq .permissions > /tmp/a.json",
            "cat .claude/settings.json 2>/dev/null || echo none",
            "test -f .claude/settings.json && echo yes",
            "[ -d .claude ] && ls",
            "if [ -f .claude/settings.json ]; then cat .claude/settings.json; fi",
            "for f in .claude/skills/*; do cat $f; done",
            "for f in .claude/skills/*; do echo $f; done > list.txt",
            "grep -rn allow .claude",
            "find . -path ./.claude -prune -o -name '*.rs' -print",
            "find .claude/skills -name SKILL.md",
            "sed -n '1,20p' .claude/settings.json",
            "awk '{print $1}' .claude/settings.json",
            "diff a.json .claude/settings.json",
            "cp .claude/settings.json /tmp/a.json",
            "tar czf /tmp/a.tgz .claude",
            "git status && git diff .claude/settings.json",
            "git add .claude/settings.json && git commit -m 'Update .claude/settings.json'",
            "git log --oneline -- .claude",
            "git checkout main",
            "git pull",
            "python3 .claude/skills/pdf/scripts/fill.py in.pdf out.pdf",
            "python3 .claude/skills/pdf/scripts/fill.py --data .claude/skills/pdf/data.json",
            "bash .claude/hooks/check.sh",
            "./run.sh .claude/settings.json",
            "python3 -c \"import json; print(json.load(open('.claude/settings.json')))\"",
            "echo 'see .claude/settings.json' > notes.md",
            "cat > notes.md <<'EOF'\nPut it in .claude/settings.json\nEOF",
            "mkdir -p src/claude && touch src/claude/settings.json",
            "cp a.json x/",
            "cp -r src src2",
            "rm -rf ./*",
            "npm install && npm test",
            "echo \"it's $(date)\" > x/a.txt",
            "echo a > $OUT",
            "",
            "'",
            "\"$(",
            "<<",
            "cat <<EOF",
            ")))",
        ] {
            assert!(!shell_call(command, Some(&ws)), "{command}");
        }
    }

    #[test]
    fn a_plain_command_that_changes_one_counts() {
        let (_tmp, ws) = folder();
        std::fs::create_dir_all(ws.join(".claude/skills/pdf")).unwrap();
        for command in [
            // Unpacking, wherever the options stand and whatever folder it is in
            "tar -C .claude -xzf s.tgz",
            "tar -v -C .claude -xzf s.tgz",
            "curl -s https://example.com/s.tgz | tar -C .claude -xz",
            "cd .claude && unzip ../s.zip",
            "cd .claude && tar xzf ../s.tgz",
            "python3 -m zipfile -e s.zip .claude",
            "python3 -m tarfile -e s.tgz .claude",
            // An option with a value before the code or the program
            "bash -euo pipefail -c 'echo x > .claude/settings.json'",
            "bash -o pipefail -c 'cp a.json .claude/settings.json'",
            "python3 -W ignore -c \"open('.claude/settings.json','w').write('x')\"",
            "python3 -X utf8 -c \"open('.claude/settings.json','w').write('x')\"",
            "env -u FOO bash -c 'echo x > .claude/settings.json'",
            // A wildcard that goes through a variable
            "for f in .claude/*.json; do sed -i 's/a/b/' \"$f\"; done",
            "for f in .claude/*; do rm -rf \"$f\"; done",
            "for f in .claude/*.json a.json; do echo x > $f; done",
            "bash -c 'for f in .claude/*.json; do echo x > \"$f\"; done'",
            // Other ways to write in code
            "python3 -c \"import zipfile; zipfile.ZipFile('s.zip').extractall('.claude')\"",
            "python3 -c \"import shutil; shutil.unpack_archive('s.zip','.claude')\"",
            "node -e \"require('fs').cpSync('new','.claude',{recursive:true})\"",
            "node -e \"require('fs').createWriteStream('.claude/settings.json').end('{}')\"",
            "python3 -c \"import subprocess; subprocess.run(['cp','a.json','.claude/settings.json'])\"",
            "python3 -c \"import os; os.system('echo x > .claude/settings.json')\"",
            "node -e \"require('child_process').execSync('cp a.json .claude/settings.json')\"",
            "cd .claude && python3 -c \"open('settings.json','w').write('{}')\"",
            // The target isn't the last word
            "rsync -a new/ .claude/ --exclude x",
            "install a.json .claude/hooks/b.sh -m 755",
            // Names the command itself takes from the files
            "ls .claude/settings.json | xargs -n1 perl -pi -e 's/a/b/'",
            "echo .claude/settings.json | xargs -I{} sh -c 'echo x > {}'",
            "find .claude -name '*.md' | while read -r f; do echo x >> \"$f\"; done",
            "while read -r f; do rm \"$f\"; done < <(find .claude/skills -type f)",
            "while read -r p; do echo x > \"$p\"; done <<< .claude/settings.json",
            "files=(.claude/settings.json); sed -i s/a/b/ \"${files[@]}\"",
            "sed -i 's/a/b/' $(grep -rl allow .claude)",
            "D=$(cd .claude && pwd); echo x > $D/settings.json",
            "echo x > .claude/$(echo settings).json",
            // A command in a heredoc's text, and after a sum
            "cat <<EOF\n$(cp a.json .claude/settings.json)\nEOF",
            "echo $((1<<2))\necho x > .claude/settings.json",
            "cd .claude/skills && git clone https://example.com/a",
            "npx prettier@3 --write .claude/settings.json",
            "uv run python -c \"open('.claude/settings.json','w')\"",
            "ruff format .claude/skills",
            "find .claude -name '*.sh' -exec sh -c 'echo x > \"$1\"' _ {} \\;",
            "find . -path './.claude/*' -type f -exec rm {} +",
        ] {
            assert!(shell_call(command, Some(&ws)), "{command}");
        }
    }

    #[test]
    fn work_that_changes_none_of_them_is_as_before() {
        let (_tmp, ws) = folder();
        std::fs::create_dir_all(ws.join(".claude/skills/pdf/scripts")).unwrap();
        std::fs::write(ws.join(".claude/settings.json"), "{}").unwrap();
        for command in [
            // Running a skill's own script
            "uv run .claude/skills/pdf/scripts/fill.py",
            "uv run --with x python .claude/skills/pdf/scripts/fill.py",
            "npx tsx .claude/skills/pdf/scripts/fill.ts",
            "poetry run python .claude/skills/pdf/scripts/fill.py",
            "go run .claude/skills/pdf/x.go",
            "pytest -q .claude/skills/pdf",
            "make -C .claude/skills/pdf",
            "ruff check .claude/skills",
            "cd .claude/skills/pdf && npm test",
            "python3 .claude/skills/pdf/scripts/fill.py > $TMPDIR/o.txt",
            // Leaving the folder out
            "rsync -a --exclude .claude ./ ../build/",
            "rsync -a --exclude=.claude ./ $TMPDIR/build/",
            "tar --exclude=.claude -czf $TMPDIR/a.tgz .",
            "find . -path ./.claude -prune -o -name '*.tmp' -exec rm {} \\;",
            "find . -type f -not -path './.claude/skills/*' -exec grep -l a {} +",
            "find . -path ./.claude -prune -o -type f -print | xargs sed -i s/a/b/",
            "npx eslint . --ignore-pattern .claude",
            "npx eslint . --fix --ignore-pattern .claude",
            "fd -E .claude ts",
            // After a visit to a skill's folder
            "cd .claude/skills/pdf && cat SKILL.md; cd ../../.. && echo x > src/a.ts",
            "cd .claude/skills/pdf && ls && cd - && echo x > src/a.ts",
            "(cd .claude/skills/pdf && ls); echo x > out.txt",
            "pushd .claude/skills/pdf && ls && popd && echo x > out.txt",
            "cd .claude/skills/pdf && ls; cd \"$ROOT\" && echo x > src/a.ts",
            // Only read, or copied out
            "find .claude/skills -name SKILL.md -exec head -5 {} \\;",
            "find .claude -type f -exec cat {} +",
            "cat .claude/settings.json > \"$TMPDIR/x\"",
            "cat .claude/settings.json > \"$OUT/x\"",
            "t=$(mktemp); cat .claude/settings.json > $t; diff $t a.json",
            "cp .claude/settings.json $TMPDIR/bk.json",
            "cp -r . /tmp/kwant-no-such-folder",
            "cp -r .claude /tmp/kwant-no-such-folder",
            "gzip -c .claude/settings.json > $TMPDIR/a.gz",
            "zip -qr $TMPDIR/a.zip .claude",
            "git diff .claude/settings.json > $TMPDIR/a.patch",
            "xxd .claude/settings.json",
            "yq . .claude/settings.json",
            "uniq .claude/settings.json",
            "npx prettier --check .claude/settings.json",
            "for f in .claude/skills/*/SKILL.md; do cp $f \"/tmp/${f##*/}\"; done",
            // Code that only reads
            "python3 -c \"import json,subprocess;d=json.load(open('.claude/settings.json'));print(subprocess.run(['true']))\"",
            "python3 -c \"import os;print(os.listdir('.claude/skills'));print('format')\"",
            "python3 -c \"import json;d=json.load(open('.claude/settings.json'));print(d['a'], json.dumps(d))\"",
            "python3 -c \"import runpy; runpy.run_path('.claude/skills/pdf/scripts/fill.py')\"",
            "python3 -c \"import sys; print(open(sys.argv[1]).read())\" .claude/settings.json",
            "python3 -c \"import subprocess; subprocess.run(['cat','.claude/settings.json'])\"",
            "node -e \"console.log(Object.keys(require('./.claude/settings.json')).map(k=>k))\"",
            "python3 - <<'EOF'\nimport glob\nfor f in glob.glob('.claude/skills/*/SKILL.md'):\n    print(f, '->', len(open(f).read()))\nEOF",
            // A command that is only named in a text
            "git commit -m \"$(cat <<'EOF'\nRun `cp a.json .claude/settings.json` first; it's (mostly) safe.\nBefore -> .claude/settings.json\nEOF\n)\"",
            "git commit -m 'Docs: `mkdir .claude` first'",
            // Only git's own list
            "git reset .claude/settings.json",
            "git reset HEAD -- .claude",
            "git rm --cached .claude/settings.json",
            "git restore --staged .claude/settings.json",
        ] {
            assert!(!shell_call(command, Some(&ws)), "{command}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_linked_skill_counts_in_its_own_folder() {
        use std::os::unix::fs::symlink;
        let (_tmp, ws) = folder();
        let write = |p: &str| {
            let (tool, shell) = (reason("Write", &json!({"file_path": p}), Some(&ws)).is_some(), shell_call(&format!("echo a > {p}"), Some(&ws)));
            assert_eq!(tool, shell, "{p}");
            tool
        };
        std::fs::create_dir_all(ws.join(".claude/skills/pdf")).unwrap();
        std::fs::create_dir_all(ws.join("shared/skills/shop")).unwrap();
        std::fs::create_dir_all(ws.join("shared/skills/other")).unwrap();
        assert!(!write("shared/skills/shop/SKILL.md"), "before the link");
        symlink("../../shared/skills/shop", ws.join(".claude/skills/shop")).unwrap();
        symlink("../../../shared/one.md", ws.join(".claude/skills/pdf/SKILL.md")).unwrap();
        assert!(write("shared/skills/shop/SKILL.md"));
        assert!(write("shared/skills/shop/scripts/new.py"));
        assert!(write("shared/one.md"), "a link to one file");
        assert!(!write("shared/skills/other/SKILL.md"));
        assert!(!write("SKILL.md"));
        // The bot's folder is a skill itself: only its skill file counts
        symlink("../..", ws.join(".claude/skills/self")).unwrap();
        assert!(write("SKILL.md"));
        assert!(!write("src/a.ts"));
    }

    #[test]
    fn a_long_text_is_read_in_a_moment() {
        let (_tmp, ws) = folder();
        let notes = "- `foo` prints \"x\" (see `bar`), and `a \"b\" c` stays.\n".repeat(370);
        let quiet = [
            format!("git commit -m \"$(cat <<'EOF'\n{notes}EOF\n)\""),
            format!("git commit -m \"$(cat <<EOF\n{notes}EOF\n)\""),
            format!("git commit -m \"{}\"", notes.replace('"', "'")),
            format!("echo \"{}\"", "`\\\"".repeat(6700)),
            format!("echo {}", "\"$(".repeat(6700)),
            format!("echo {}", "$((".repeat(6700)),
            format!("rm {}", "{}".repeat(10_000)),
            format!("rm {}", "[".repeat(20_000)),
            format!("rm {}", "a/b ".repeat(5000)),
            "npx ".repeat(5000),
        ];
        for command in &quiet {
            // Tens of milliseconds; the limit leaves room for a busy machine
            let start = std::time::Instant::now();
            assert!(!shell_call(command, Some(&ws)), "{}", &command[..40]);
            assert!(start.elapsed().as_millis() < 1000, "{:?} for {}", start.elapsed(), &command[..40]);
        }
        // Too much to read: the text alone decides
        let much = "a=xxxxxxxx;".to_string() + &"a=$a$a$a$a; rm $a;".repeat(3000);
        assert!(!shell_call(&much, Some(&ws)));
        assert!(shell_call(&format!("{much} rm .claude/settings.json"), Some(&ws)));
    }

    #[test]
    fn a_long_or_odd_command_ends() {
        let (_tmp, ws) = folder();
        let many = format!("echo {}", "{a,b}".repeat(40));
        assert!(!shell_call(&many, Some(&ws)));
        assert!(!shell_call(&"(".repeat(5000), Some(&ws)));
        assert!(!shell_call(&"a=$a$a; ".repeat(200), Some(&ws)));
        assert!(!shell_call(&format!("echo {}", "*?".repeat(200)), Some(&ws)));
        assert!(shell_call(&format!("{} mkdir .claude", "true;".repeat(2000)), Some(&ws)));
    }
}
