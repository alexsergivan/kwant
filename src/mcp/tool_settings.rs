//! Files in a folder that say what a bot's tools may do there: claude's settings, hooks, skills,
//! commands and agents, and codex's config, hooks and rules. A call that writes, moves, copies or
//! deletes one always shows the card, in every approvals mode, and its Allow covers that one call.
//! Reading them is judged like any other file.
//!
//! This module only recognises such a call: [`file_call`] for claude's file tools and
//! [`shell_call`] for a shell command. `server::mcp_runtime` and `server::computer` show the card.
//! A command is read the way the shell would (quotes, `cd`, simple variables, `bash -c`,
//! heredocs), and one that names such a file with a program not known to only read counts as a
//! write.

use serde_json::Value;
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
    Shell { cwds: vec![places.folder.clone()], vars: HashMap::new(), whole: command, places: &places }.writes(command, 0)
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
    let mut i = 0;
    while let Some(&c) = pattern.get(i) {
        if c == '*' {
            let first = ends.iter().position(|e| *e).unwrap_or(ends.len());
            ends[first..].fill(true);
        } else {
            let close = pattern[i..].iter().position(|c| *c == ']').filter(|_| c == '[');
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

/// A bot's folder, and where its own settings really are when something there is a link.
struct Places {
    folder: PathBuf,
    real: Vec<PathBuf>,
}

impl Places {
    fn of(folder: Option<&Path>) -> Self {
        let Some(folder) = folder else { return Self { folder: PathBuf::new(), real: Vec::new() } };
        let mut real = Vec::new();
        for (dir, inside) in SETTINGS {
            let dir = folder.join(dir);
            if dir.symlink_metadata().is_ok() {
                real.extend(inside.iter().map(|name| follow(&dir.join(name))));
            }
        }
        Self { folder: folder.to_path_buf(), real }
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

    /// Whether `dir` is a folder with such a folder straight inside it (copying it makes another).
    fn carries(&self, dir: &str, cwd: &Path) -> bool {
        let dir = super::builtin_tools::expand_home(dir).unwrap_or_else(|| cwd.join(dir));
        SETTINGS.iter().any(|(name, _)| dir.join(name).symlink_metadata().is_ok())
    }
}

/// Whether text that is code, or part of it, names one of the files.
fn mentions(text: &str) -> bool {
    text.split(|c: char| !(c.is_alphanumeric() || "_.-~+@%/\\*?".contains(c))).any(|piece| names_settings(&parts(piece), true))
}

// ---- Commands

#[derive(Debug, Default, Clone)]
struct Word {
    text: String,
    /// Has an unquoted `*`, `?` or `[`.
    glob: bool,
    /// Has an unquoted `{`.
    brace: bool,
}

/// One simple command: its words, the files its output goes to, and what a heredoc hands it.
#[derive(Debug, Default, Clone)]
struct Simple {
    words: Vec<Word>,
    outputs: Vec<Word>,
    body: String,
}

/// What the next word is.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
enum Next {
    #[default]
    Argument,
    Output,
    Input,
    Heredoc,
}

/// A command being read: put aside while a `$(…)` in it is read.
#[derive(Default)]
struct Open {
    simple: Simple,
    word: Option<Word>,
    next: Next,
}

/// Splits a command line into its simple commands, inner ones (`$(…)`, `(…)`) first. It never
/// gives up: what it can't place stays in a word as written.
#[derive(Default)]
struct Reader {
    done: Vec<Simple>,
    open: Open,
    aside: Vec<Open>,
    /// Heredocs whose text starts on the next line: the word that ends each.
    heredocs: Vec<String>,
}

impl Reader {
    fn word(&mut self) -> &mut Word {
        self.open.word.get_or_insert_with(Word::default)
    }

    fn end_word(&mut self) {
        let Some(word) = self.open.word.take() else { return };
        match std::mem::take(&mut self.open.next) {
            Next::Argument => self.open.simple.words.push(word),
            Next::Output => self.open.simple.outputs.push(word),
            Next::Input => {}
            Next::Heredoc => self.heredocs.push(word.text),
        }
    }

    fn end_command(&mut self) {
        self.end_word();
        let simple = std::mem::take(&mut self.open.simple);
        if !(simple.words.is_empty() && simple.outputs.is_empty()) {
            self.done.push(simple);
        }
    }

    fn put_aside(&mut self) {
        let open = std::mem::take(&mut self.open);
        self.aside.push(open);
    }

    fn take_back(&mut self) {
        self.end_command();
        if let Some(open) = self.aside.pop() {
            self.open = open;
        }
    }

    fn read(command: &str) -> Vec<Simple> {
        let chars: Vec<char> = command.chars().collect();
        let at = |i: usize| chars.get(i).copied();
        let mut r = Reader::default();
        // Whether each `$(`/`(` put aside was a backtick
        let mut ticks: Vec<bool> = Vec::new();
        let mut i = 0;
        while let Some(c) = at(i) {
            match c {
                ' ' | '\t' | '\r' => r.end_word(),
                '\n' => {
                    r.end_word();
                    for end in std::mem::take(&mut r.heredocs) {
                        // Its lines, up to the one that is only the end word
                        loop {
                            let start = i + 1;
                            let stop = chars[start.min(chars.len())..].iter().position(|c| *c == '\n').map_or(chars.len(), |n| start + n);
                            let line: String = chars[start.min(chars.len())..stop].iter().collect();
                            i = stop;
                            if line.trim() == end || start >= chars.len() {
                                break;
                            }
                            r.open.simple.body.push_str(&line);
                            r.open.simple.body.push('\n');
                        }
                    }
                    r.end_command();
                }
                ';' => r.end_command(),
                '#' if r.open.word.is_none() => {
                    while at(i + 1).is_some_and(|c| c != '\n') {
                        i += 1;
                    }
                }
                '\\' => {
                    if let Some(next) = at(i + 1).filter(|c| *c != '\n') {
                        r.word().text.push(next);
                    }
                    i += 1;
                }
                '\'' => {
                    r.word();
                    while let Some(c) = at(i + 1).filter(|c| *c != '\'') {
                        r.word().text.push(c);
                        i += 1;
                    }
                    i += 1;
                }
                '"' => {
                    r.word();
                    i += 1;
                    while let Some(c) = at(i).filter(|c| *c != '"') {
                        match at(i + 1) {
                            Some(next @ ('"' | '\\' | '$' | '`')) if c == '\\' => {
                                r.word().text.push(next);
                                i += 1;
                            }
                            _ => r.word().text.push(c),
                        }
                        i += 1;
                    }
                }
                '$' if at(i + 1) == Some('(') => {
                    r.word().text.push('$');
                    r.put_aside();
                    ticks.push(false);
                    i += 1;
                }
                // `$'…'` and `$"…"` are quotes
                '$' if matches!(at(i + 1), Some('\'' | '"')) => {}
                '$' if at(i + 1) == Some('{') => {
                    // `${NAME}` as `$NAME`, and its end is kept apart from what follows
                    let end = chars[i..].iter().position(|c| *c == '}').map_or(chars.len(), |n| i + n);
                    let name: String = chars[(i + 2).min(end)..end].iter().collect();
                    r.word().text.push_str(&format!("${{{name}}}"));
                    i = end;
                }
                '`' => {
                    if ticks.last() == Some(&true) {
                        ticks.pop();
                        r.take_back();
                    } else {
                        r.word().text.push('$');
                        r.put_aside();
                        ticks.push(true);
                    }
                }
                '(' => {
                    r.put_aside();
                    ticks.push(false);
                }
                ')' => {
                    ticks.pop();
                    r.take_back();
                }
                '|' => r.end_command(),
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
                        ('<', Some('<')) if at(i + 2) == Some('<') => i += 2,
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
        r.done
    }
}

const SHELLS: &[&str] = &["bash", "sh", "zsh", "dash", "ksh", "fish"];
const INTERPRETERS: &[&str] = &["python", "node", "nodejs", "deno", "bun", "perl", "ruby", "php", "lua", "rscript", "osascript"];
/// Words before a command that don't change what it does with its files.
const BEFORE: &[&str] = &[
    "if", "then", "do", "else", "elif", "while", "until", "!", "{", "time", "exec", "command", "builtin", "env", "nohup", "nice",
    "ionice", "sudo", "doas", "setsid", "stdbuf", "timeout", "busybox", "xargs",
];
/// Programs that only read the files they are given.
const READERS: &[&str] = &[
    "ls", "cat", "head", "tail", "wc", "echo", "printf", "true", "false", "pwd", "diff", "cmp", "comm", "cut", "tr", "file", "stat",
    "du", "basename", "dirname", "realpath", "readlink", "which", "type", "date", "test", "[", "[[", "nl", "rev", "tac", "strings",
    "md5sum", "sha1sum", "sha256sum", "sha512sum", "shasum", "cksum", "od", "hexdump", "base64", "less", "more", "bat", "jq", "grep",
    "egrep", "fgrep", "rg", "ag", "ack", "source", ".", "for", "case", "in", "export", "local", "readonly", "declare", "typeset",
    "unset", "set", "read", "return", "exit", "sleep", "wait", "done", "fi", "esac", "popd", "column", "shellcheck",
];
/// git's subcommands that change files in the folder when a path is named.
const GIT_WRITES: &[&str] = &["checkout", "restore", "mv", "rm", "clean", "reset", "apply", "am", "worktree", "clone", "init", "submodule", "checkout-index"];
/// Programs whose files kwant must know: with a name it can't work out, the whole command counts.
const FILE_PROGRAMS: &[&str] = &["tee", "cp", "mv", "rm", "ln", "mkdir", "touch", "install", "rsync", "dd", "sed", "chmod", "truncate", "unlink"];
/// Words in a piece of code that may change a file.
const CODE_WRITES: &[&str] = &[
    "write", "'w", "\"w", "'a", "\"a", "'x", "\"x", "dump", "copy", "move", "rename", "replace", "link", "remove", "rmtree", "rm", "mkdir",
    "touch", "append", "system", "exec", "spawn", "run", "call", "popen", "truncate", ">",
];

fn code_writes(code: &str) -> bool {
    mentions(code) && CODE_WRITES.iter().any(|w| code.contains(w))
}

/// Most values one word may stand for, and the longest one that is worked out.
const VALUES: usize = 32;
const VALUE_LEN: usize = 4096;

struct Shell<'a> {
    /// The folders the command has been in: a relative path counts from each.
    cwds: Vec<PathBuf>,
    /// The variables it set itself, with their values (`for` gives several).
    vars: HashMap<String, Vec<String>>,
    /// The command as the bot wrote it.
    whole: &'a str,
    places: &'a Places,
}

impl Shell<'_> {
    fn writes(&mut self, command: &str, depth: u8) -> bool {
        if depth > 3 {
            return mentions(command);
        }
        Reader::read(command).iter().any(|simple| self.simple(simple, depth))
    }

    /// `word` with the command's own variables and its `{a,b}` written out.
    fn values(&self, word: &Word) -> Vec<String> {
        let mut out = vec![String::new()];
        let mut rest = word.text.as_str();
        while let Some(i) = rest.find('$') {
            out.iter_mut().for_each(|o| o.push_str(&rest[..i]));
            rest = &rest[i + 1..];
            let (name, after) = match rest.strip_prefix('{').and_then(|r| r.split_once('}')) {
                Some(braced) => braced,
                None => rest.split_at(rest.find(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).unwrap_or(rest.len())),
            };
            match self.vars.get(name) {
                Some(values) if out.iter().all(|o| o.len() < VALUE_LEN) => out = out.iter().flat_map(|o| values.iter().map(move |v| format!("{o}{v}"))).take(VALUES).collect(),
                _ => out.iter_mut().for_each(|o| o.push('$')),
            }
            rest = after;
        }
        out.iter_mut().for_each(|o| o.push_str(rest));
        if word.brace {
            out = out.iter().flat_map(|o| super::builtin_tools::expand_braces(o).unwrap_or_else(|| vec![o.clone()])).take(VALUES * 4).collect();
        }
        out
    }

    /// Whether `word` names one of the files, also as an option's value (`--out=x`, `of=x`).
    fn names(&self, word: &Word) -> bool {
        self.values(word).iter().any(|text| {
            let mut tries = vec![text.as_str()];
            if let Some((name, value)) = text.split_once('=') {
                // `dd if=x` reads
                if name == "if" {
                    return false;
                }
                tries.push(value);
            }
            if text.starts_with('-') {
                tries.extend(text.find(['.', '/', '~']).map(|i| &text[i..]));
            }
            tries.iter().any(|t| self.cwds.iter().any(|cwd| self.places.holds(t, cwd, word.glob)))
        })
    }

    /// Whether kwant can't work out what `word` stands for, in a command that names such a file.
    fn unknown(&self, word: &Word) -> bool {
        self.values(word).iter().any(|t| t.contains('$')) && mentions(self.whole)
    }

    fn simple(&mut self, simple: &Simple, depth: u8) -> bool {
        if simple.outputs.iter().any(|w| self.names(w) || self.unknown(w)) {
            return true;
        }
        // A `$(…)` inside double quotes is still a command
        for word in &simple.words {
            for (i, open) in word.text.match_indices(['`', '(']) {
                if (open == "`" || word.text[..i].ends_with('$')) && self.writes(&word.text[i + 1..], depth + 1) {
                    return true;
                }
            }
        }
        let mut words = simple.words.as_slice();
        let mut fed = false;
        // What comes before the program: variables, `if`, `sudo`, `timeout 5`
        while let Some(first) = words.first() {
            let name = program(&first.text);
            if let Some((var, _)) = first.text.split_once('=').filter(|(n, _)| variable(n)) {
                self.set(var, first);
            } else if BEFORE.contains(&name.as_str()) {
                fed |= name == "xargs";
                words = &words[1..];
                while words.first().is_some_and(|w| w.text.starts_with('-') || w.text.starts_with(|c: char| c.is_ascii_digit())) {
                    words = &words[1..];
                }
                continue;
            } else {
                break;
            }
            words = &words[1..];
        }
        let Some(first) = words.first() else { return false };
        let (name, args) = (program(&first.text), &words[1..]);
        let name = name.as_str();
        let plain = || args.iter().filter(|a| !a.text.starts_with('-'));
        match name {
            "cd" | "pushd" => {
                let targets = match plain().next() {
                    Some(dir) => self.values(dir),
                    None => vec!["~".to_string()],
                };
                let last = self.cwds.last().cloned().unwrap_or_default();
                for t in targets.iter().take(4) {
                    let next = super::builtin_tools::expand_home(t).unwrap_or_else(|| last.join(t));
                    if self.cwds.len() < 16 {
                        self.cwds.push(next);
                    }
                }
                return false;
            }
            "for" => {
                if let Some(var) = args.first() {
                    let values = args.iter().skip(2).flat_map(|w| self.values(w)).take(VALUES).collect();
                    self.vars.insert(var.text.clone(), values);
                }
                return false;
            }
            "export" | "local" | "readonly" | "declare" | "typeset" => {
                for a in args {
                    if let Some((var, _)) = a.text.split_once('=').filter(|(n, _)| variable(n)) {
                        self.set(var, a);
                    }
                }
                return false;
            }
            "eval" => {
                let line = args.iter().flat_map(|a| self.values(a)).collect::<Vec<_>>().join(" ");
                return self.writes(&line, depth + 1);
            }
            _ => {}
        }
        let interpreter = INTERPRETERS.contains(&name) || name.starts_with("python");
        if SHELLS.contains(&name) || interpreter {
            return self.code(name, interpreter, args, &simple.body, depth);
        }
        // The bot's own script or program: its words are its own
        if first.text.contains('/') && !["/usr/", "/bin/", "/sbin/", "/opt/"].iter().any(|p| first.text.starts_with(p)) {
            return false;
        }
        if matches!(name, "patch" | "ed" | "ex") && mentions(&simple.body) {
            return true;
        }
        let short = |c: char| args.iter().any(|a| a.text.starts_with('-') && !a.text.starts_with("--") && a.text.contains(c));
        let long = |o: &str| args.iter().any(|a| a.text.starts_with(o));
        let files: Vec<&Word> = match name {
            _ if READERS.contains(&name) => return false,
            "sort" | "tree" if !(short('o') || long("--output")) => return false,
            "sed" | "awk" | "gawk" | "mawk" | "nawk" if !(short('i') || long("--in-place")) => {
                // It only prints, unless its own program names a file to write
                return args.iter().any(|a| a.text.contains([' ', '>']) && mentions(&a.text) && a.text.contains(['>', 'w', '|']));
            }
            "find" => {
                let acts = ["-exec", "-ok", "-delete", "-fprint", "-fls"];
                if !args.iter().any(|a| acts.iter().any(|o| a.text.starts_with(o))) {
                    return false;
                }
                args.iter().collect()
            }
            "git" => {
                if !args.iter().any(|a| GIT_WRITES.contains(&a.text.as_str())) {
                    return false;
                }
                if mentions(&simple.body) {
                    return true;
                }
                args.iter().collect()
            }
            "tar" if args.first().is_some_and(|a| !a.text.starts_with("--") && !a.text.contains('x')) || long("--create") || long("--list") => {
                // Packing or listing: only the archive itself is written
                let at = args.iter().position(|a| a.text == "--file" || !a.text.starts_with("--") && a.text.ends_with('f'));
                at.and_then(|i| args.get(i + 1)).into_iter().collect()
            }
            "cp" | "rsync" | "install" | "scp" | "ditto" => {
                let into = args.iter().position(|a| a.text == "-t" || a.text == "--target-directory").and_then(|i| args.get(i + 1));
                let named: Vec<&Word> = plain().collect();
                let target = into.or(named.last().copied());
                let sources = || named.iter().copied().filter(|w| !target.is_some_and(|t| std::ptr::eq(t, *w)));
                // A folder that is or has such a folder makes another where it lands
                let carries = |w: &Word| {
                    let bare = |t: &str| SETTINGS.iter().any(|(dir, _)| parts(t).last().is_some_and(|p| part_is(p, dir, w.glob)));
                    self.values(w).iter().any(|t| (bare(t) && !t.ends_with('/')) || self.cwds.iter().any(|cwd| self.places.carries(t, cwd)))
                };
                // Out of the bot's folder it is a copy to look at, unless it lands as one there
                if (short('r') || short('R') || short('a') || long("--recursive") || long("--archive") || name == "ditto") && sources().any(carries) {
                    return true;
                }
                // `cp settings.json .claude`, and `cp x/settings.json .` in it
                if target.is_some_and(|t| self.values(t).iter().any(|dir| sources().any(|s| self.values(s).iter().any(|s| self.lands(dir, s))))) {
                    return true;
                }
                target.into_iter().collect()
            }
            "mv" | "ln" => {
                if plain().any(|w| self.values(w).iter().any(|t| self.cwds.iter().any(|cwd| name == "mv" && self.places.carries(t, cwd)))) {
                    return true;
                }
                args.iter().collect()
            }
            _ => args.iter().collect(),
        };
        if files.iter().any(|w| self.names(w)) {
            return true;
        }
        FILE_PROGRAMS.contains(&name) && (fed && mentions(self.whole) || files.iter().any(|w| self.unknown(w)))
    }

    /// Whether copying `source` into the folder `dir` makes one of the files there.
    fn lands(&self, dir: &str, source: &str) -> bool {
        let Some(name) = source.rsplit('/').next().filter(|n| !n.is_empty()) else { return false };
        self.cwds.iter().any(|cwd| cwd.join(dir).is_dir() && self.places.holds(&format!("{}/{name}", dir.trim_end_matches('/')), cwd, false))
    }

    /// A shell or an interpreter: its inline code, or what a heredoc hands it, is read. A script
    /// file it runs isn't, nor are the words it hands that script.
    fn code(&mut self, name: &str, interpreter: bool, args: &[Word], body: &str, depth: u8) -> bool {
        if interpreter && code_writes(body) || !interpreter && !body.is_empty() && self.writes(body, depth + 1) {
            return true;
        }
        let inline = |a: &Word| {
            let flags = a.text.strip_prefix('-').filter(|f| !f.starts_with('-'));
            a.text == "--eval" || a.text == "--print" || flags.is_some_and(|f| if interpreter && !name.starts_with("python") { f.contains(['e', 'r', 'p']) } else { f.contains('c') })
        };
        let before_script = args.iter().take_while(|a| a.text.starts_with('-')).any(inline);
        if !before_script {
            return false;
        }
        let texts: Vec<String> = args.iter().flat_map(|a| self.values(a)).collect();
        if interpreter {
            return texts.iter().any(|t| code_writes(t)) || args.iter().any(|a| !a.text.starts_with('-') && self.names(a));
        }
        texts.iter().filter(|t| !t.starts_with('-')).take(1).any(|line| self.writes(line, depth + 1))
    }

    /// Notes `NAME=value`.
    fn set(&mut self, name: &str, word: &Word) {
        let value = Word { text: word.text[name.len() + 1..].to_string(), ..word.clone() };
        let values = self.values(&value);
        self.vars.insert(name.to_string(), values);
    }
}

fn variable(name: &str) -> bool {
    !name.is_empty() && !name.starts_with(|c: char| c.is_ascii_digit()) && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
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
