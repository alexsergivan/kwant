//! Files in a folder that say what a bot's tools may do there: claude's settings, hooks, skills,
//! commands and agents, and codex's config, hooks and rules. A call that writes, moves, copies or
//! deletes one always shows the card, in every approvals mode, and its Allow covers that one call.
//! Reading them is judged like any other file.
//!
//! This module only recognises such a call: [`file_call`] for claude's file tools and
//! [`shell_call`] for a shell command. `server::mcp_runtime` and `server::computer` show the card.
//! grok can't ask kwnt, so its runs get the same list as deny rules ([`deny_globs`]).
//! A command is read the way the shell would (quotes, `cd`, simple variables, `bash -c`,
//! heredocs, what `echo` pipes into a shell), once and up to a limit. One that names such a file
//! with a program not known to only read counts as a write. Where the reading isn't sure (a quote
//! left open, a list that is too long), naming one anywhere in the text is enough.

use serde_json::Value;
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, VecDeque};
use std::ffi::OsString;
use std::path::{Component, Path, PathBuf};
use std::rc::Rc;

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
    // One that is too long to be a file's may still be shortened first: it asks
    ["file_path", "notebook_path", "path"].iter().filter_map(|k| input.get(*k).and_then(Value::as_str)).any(|p| p.len() > LONGEST || places.holds(p.trim(), &places.folder, false))
}

/// Whether a shell command writes, moves, copies, links, unpacks to or deletes one of these files.
pub fn shell_call(command: &str, folder: Option<&Path>) -> bool {
    let places = Places::of(folder);
    let mut shell = Shell::new(&places);
    shell.writes(&command.replace([FED, DOLLAR], ""), 0) || (shell.over() || shell.unsure.get()) && mentions_at_all(command)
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
    (0..parts.len()).any(|i| names_one(&parts[i], parts.get(i + 1), glob))
}

/// Whether `part`, with the part after it, is one of the files or a folder that holds them.
fn names_one(part: &str, next: Option<&String>, glob: bool) -> bool {
    next.is_none() && part_is(part, HOME_FILE, glob)
        || SETTINGS.iter().any(|(folder, inside)| {
            part_is(part, folder, glob) && next.is_none_or(|n| inside.iter().any(|name| part_is(n, name, glob)))
        })
}

/// The longest path a system opens.
const LONGEST: usize = if cfg!(windows) { 32_767 } else { 4096 };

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
                out.push(name);
                if out.as_os_str().len() > LONGEST {
                    continue;
                }
                match std::fs::read_link(&out) {
                    Ok(target) if links < 40 => {
                        links += 1;
                        out.pop();
                        if target.is_absolute() {
                            out = PathBuf::new();
                        }
                        for p in owned(&target).into_iter().rev() {
                            todo.push_front(p);
                        }
                    }
                    _ => {}
                }
            }
            Some(_) => out.push(&part),
        }
    }
    out
}

/// What claude reads at the top of a skill's folder without being told to.
const SKILL_FILES: &[&str] = &["SKILL.md", PLUGIN, "hooks"];
/// What makes such a folder a plugin, and what claude reads there too once it is one.
const PLUGIN: &str = ".claude-plugin";
const PLUGIN_FILES: &[&str] = &["agents", "commands", "skills"];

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
    /// The same folder, with links followed.
    root: PathBuf,
    real: Vec<PathBuf>,
}

impl Places {
    fn of(folder: Option<&Path>) -> Self {
        let Some(folder) = folder else { return Self { folder: PathBuf::new(), root: PathBuf::new(), real: Vec::new() } };
        let (mut real, mut links, mut left) = (Vec::new(), Vec::new(), LINKS);
        for (dir, inside) in SETTINGS {
            let dir = folder.join(dir);
            if dir.symlink_metadata().is_ok() {
                real.extend(inside.iter().map(|name| follow(&dir.join(name))));
                inside.iter().for_each(|name| linked(&dir.join(name), 2, &mut left, &mut links));
            }
        }
        // A link to the bot's whole folder makes only what claude reads there as a skill or a
        // plugin count, not all of its work
        let root = follow(folder);
        for link in links {
            if root.starts_with(&link) {
                let plugin = if link.join(PLUGIN).exists() { PLUGIN_FILES } else { &[] };
                real.extend(SKILL_FILES.iter().chain(plugin).map(|name| follow(&link.join(name))));
            } else {
                real.push(link);
            }
        }
        Self { folder: folder.to_path_buf(), root, real }
    }

    /// Whether `path` is in a folder for temporary files, and not in the bot's own: as written,
    /// and where it leads.
    fn temporary(&self, path: &Path) -> bool {
        let temp = std::env::temp_dir();
        let known = ["/tmp", "/var/tmp", "/private/tmp", "/var/folders", "/private/var/folders"].map(PathBuf::from);
        let known: Vec<PathBuf> = known.into_iter().chain([follow(&temp), temp]).collect();
        let own = [&self.folder, &self.root];
        [plain_path(path), follow(path)].iter().all(|p| known.iter().any(|t| p.starts_with(t)) && !own.iter().any(|f| p.starts_with(f)))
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
            add(literal(&real, "?"));
        }
    }
    globs.extend(SETTINGS.iter().map(|(dir, _)| format!("**/{dir}")));
    globs
}

/// A folder for an allow rule: the glob that opens it, and globs for a deny rule on what that one
/// would open beside it. `[+--]` is the narrowest way to write a comma without one (see
/// [`literal`]) and also takes `+` and `-`, so "Shop, new" would open "Shop- new" too.
pub fn allow_globs(folder: &str) -> (String, Vec<String>) {
    // Windows' own start of a full path is no pattern
    let (start, path) = folder.split_at(if folder.starts_with(r"\\?\") { 4 } else { 0 });
    let glob = |part: &str| literal(part, "[+--]");
    let beside = path.match_indices(',').map(|(i, _)| format!("{start}{}[+-]{}", glob(&path[..i]), glob(&path[i + 1..])));
    (format!("{start}{}", glob(path)), beside.collect())
}

/// A path as a glob that matches only itself, with `comma` for each comma: grok splits a rule at
/// one, also at an escaped one, and then doesn't start. A `?`, any one character, does in a deny.
fn literal(path: &str, comma: &str) -> String {
    let mut glob = String::new();
    for c in path.chars() {
        match c {
            '*' | '?' | '[' | '{' | '}' => glob.extend(['[', c, ']']),
            ',' => glob.push_str(comma),
            c => glob.push(c),
        }
    }
    glob
}

/// [`mentions`], also when quotes or a `\` stand inside the name.
fn mentions_at_all(text: &str) -> bool {
    mentions(text) || mentions(&text.replace(['\'', '"', '\\'], ""))
}

/// What stands between the names in a text.
fn between_names(c: char) -> bool {
    !(c.is_alphanumeric() || "_.-~+@%/\\*?".contains(c))
}

/// Whether text that may be a command, or part of one, names one of the files. Any `.*` counts.
fn mentions(text: &str) -> bool {
    text.split(between_names).any(|piece| names_settings(&parts(piece), true))
}

/// [`mentions`] for text that is code or a patch, where a `.*` is mostly a search pattern
/// (`re.search('(.*?)', t)`) or the end of a bold sentence: a part with no letter names nothing by
/// itself. `.c*` and `.*/settings.json` do.
fn spells(text: &str) -> bool {
    let bare = |part: &String| part.chars().all(|c| ".*?".contains(c));
    text.split(between_names).any(|piece| {
        let parts = parts(piece);
        (0..parts.len()).any(|i| {
            let next = parts.get(i + 1);
            !(bare(&parts[i]) && next.is_none_or(bare)) && names_one(&parts[i], next, true)
        })
    })
}

/// Whether a `.*` in code stands where it can be a wildcard for files, if the code uses any
/// ([`expands`]): as a word of its own (`'rm -rf .*'`, `glob('.*')`), at the end of a path
/// (`d + '/.*'`), in a list (`{.*,*}`) or in perl's `<.*>`.
fn hidden_files(text: &str) -> bool {
    let quote = |c: char| matches!(c, '\'' | '"' | '`');
    let (case, bang) = (text.contains("esac"), text.contains("q!"));
    let mut at = 0;
    text.split(between_names).any(|piece| {
        let (before, rest) = (&text[..at], &text[at + piece.len()..]);
        let after = rest.chars().next();
        at += piece.len() + after.map_or(0, char::len_utf8);
        if !names_settings(&parts(piece), true) {
            return false;
        }
        let Some(left) = before.chars().next_back() else { return true };
        let start = &before[..before.len() - left.len_utf8()];
        let path = !piece.starts_with(['.', '*', '?']);
        // `"a".*"b"` is a search: that quote closes a text, unless only an `r` or `f` is before it
        let word = start.chars().rev().take(3).take_while(|c| c.is_alphanumeric()).count();
        let opens = quote(left) && (path || word == 0 || start.ends_with(['r', 'R', 'b', 'B', 'f', 'F', 'u', 'U']) && word <= 2);
        // perl's and ruby's other quotes: `q{.*}`, `qw(.* *.tmp)`, `%w[.*]`
        let opens = opens || quote(left) && last_word(start) == "glob" || "({[".contains(left) && (["q", "qq", "qw", "qx"].contains(&last_word(start)) || ["%w", "%W", "%q", "%Q", "%x"].iter().any(|q| start.ends_with(q)));
        // `.*[!~]`, `.*{a,b}`, `'.*,*.tmp'.split(',')`, perl's `q!.*!`
        let ends = after.is_none_or(|c| c.is_whitespace() || quote(c) || ";|&)<>[]{}".contains(c) || bang && c == '!' || opens && ",:".contains(c));
        // `$HOME/.*`, `{d}/.*`, `$(pwd)/.*`, `$ARGV[0]/.*`, `[ab]*/.*`
        let follows = path && "$})]".contains(left) || left == ']' && piece.contains('/') || left == ':';
        (left.is_whitespace() || opens || follows) && ends
            || matches!((left, after), ('{', Some(',')) | (',', Some(',' | '}')))
            // `case $f in (.*) …;; x|.*) …`
            || "(|".contains(left) && after.is_some_and(|c| ")|".contains(c)) && case
            // `X=.*; rm -rf $X`, `a=(.*)`
            || left == '=' && value_ends(rest) || left == '(' && start.ends_with('=') && after.is_some_and(|c| ")[".contains(c) || c.is_whitespace())
            // Not the `<.*>` of a search
            || left == '<' && (start.ends_with(|c: char| c.is_whitespace() || "(=,;}".contains(c)) || ["for", "foreach", "sort", "unlink"].contains(&last_word(start)))
    })
}

/// Code with a written-out line end or tab right behind one of the files (`'rm -rf .*\n'`) as the
/// white space it becomes. Only in a text with a program for files before it: a search
/// (`'name: .*\n'`) has none. Not in a raw text (`r'rm .*\n'`), where it stays what it is.
fn written_ends(code: &str) -> String {
    let mut out = String::with_capacity(code.len());
    // Where the word being read starts, the quote it is in, and whether that text has such a program
    let (mut word, mut open, mut raw, mut files) = (0, None, false, false);
    let mut chars = code.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            let next = chars.next();
            if files && !raw && matches!(next, Some('n' | 't')) && names_settings(&parts(&out[word..]), true) {
                out.push_str(if next == Some('n') { "\n " } else { "  " });
            } else {
                out.push(c);
                out.extend(next);
            }
            word = out.len();
            continue;
        }
        files |= between_names(c) && open.is_some() && FILE_PROGRAMS.contains(&last_part(&out[word..]));
        if c == '\n' || open == Some(c) {
            (open, files) = (None, false);
        } else if open.is_none() && matches!(c, '\'' | '"' | '`') {
            open = Some(c);
            let before = last_word(&out);
            raw = before.len() <= 2 && before.contains(['r', 'R']);
        }
        out.push(c);
        if between_names(c) {
            word = out.len();
        }
    }
    out
}

/// Whether a variable's value in the shell ends where `rest` starts, or after a `[…]` there.
fn value_ends(rest: &str) -> bool {
    let near: String = rest.chars().take(24).collect();
    let near = near.strip_prefix('[').and_then(|r| r.split_once(']')).map_or(near.as_str(), |(_, r)| r);
    let near = near.trim_start_matches([']', ' ']);
    near.starts_with([';', '&', '\n', '#']) || near.starts_with("||")
}

/// The letters and digits `text` ends with.
fn last_word(text: &str) -> &str {
    text.rsplit(|c: char| !(c.is_alphanumeric() || c == '_')).next().unwrap_or("")
}

// ---- For a CLI that can only be told places (codex)

/// The settings folders' names.
pub fn folders() -> Vec<&'static str> {
    SETTINGS.iter().map(|(dir, _)| *dir).collect()
}

/// What such a CLI may only read in a folder it writes in.
#[derive(Debug, Default)]
pub struct ReadOnly {
    /// By name, straight inside the folder.
    pub names: Vec<&'static str>,
    /// Where the rest really is when something there is a link.
    pub places: Vec<PathBuf>,
}

/// The whole settings folders, also when they aren't there yet. A link itself can't be held (codex's
/// shell wouldn't start), so a linked one counts where it leads.
pub fn read_only(folder: &Path) -> ReadOnly {
    let root = follow(folder);
    let (mut names, mut places) = (folders(), Places::of(Some(&root)).real);
    if root.join(HOME_FILE).exists() {
        names.push(HOME_FILE);
    }
    names.retain(|name| {
        let at = root.join(name);
        let link = at.is_symlink();
        if link {
            places.push(follow(&at));
        }
        !link
    });
    // Not what is held by name already, and never the bot's whole folder
    places.retain(|p| p.exists() && !root.starts_with(p) && !names.iter().any(|name| p.starts_with(root.join(name))));
    places.sort();
    places.dedup();
    ReadOnly { names, places }
}

/// Keeps the settings folders of one folder there while a turn runs: codex holds a missing one by
/// putting an empty file in its place, which git and other bots would see. Those kwnt made and
/// nobody used go when the last such turn in the folder is over.
#[derive(Debug)]
pub struct Held(Vec<PathBuf>);

/// How many turns use each folder kwnt made.
static MADE: std::sync::Mutex<std::collections::BTreeMap<PathBuf, usize>> = std::sync::Mutex::new(std::collections::BTreeMap::new());

impl Held {
    pub fn new(folder: &Path) -> Self {
        let root = follow(folder);
        let mut made = MADE.lock().unwrap_or_else(|e| e.into_inner());
        let mine = folders().into_iter().map(|name| root.join(name)).filter(|dir| std::fs::create_dir(dir).is_ok() || made.contains_key(dir));
        let mine: Vec<PathBuf> = mine.collect();
        for dir in &mine {
            *made.entry(dir.clone()).or_default() += 1;
        }
        Self(mine)
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        let mut made = MADE.lock().unwrap_or_else(|e| e.into_inner());
        for dir in &self.0 {
            let left = made.get(dir).map_or(0, |n| n - 1);
            if left > 0 {
                made.insert(dir.clone(), left);
            } else {
                made.remove(dir);
                // Only an empty folder goes
                let _ = std::fs::remove_dir(dir);
            }
        }
    }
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
    /// How many of them, from the first on, are `do`, `then` and the like.
    lead: usize,
    /// One of them is none of [`BEFORE`].
    begun: bool,
    outputs: Vec<Word>,
    /// `a=(b c)`
    lists: Vec<(String, Vec<Word>)>,
    /// Its heredocs, by number until the line is read, then their text in `body`.
    heredocs: Vec<usize>,
    body: String,
    /// What `<<<` hands it.
    strings: Vec<Word>,
    /// It reads a file (`< a`), and not what is piped to it.
    input: bool,
    /// Its output goes into a `|`. With no words: that of the `(…)` or `{…}` before it.
    piped: bool,
}

impl Simple {
    /// Its words without `do`, `then` and the like.
    fn command(&self) -> &[Word] {
        &self.words[self.lead.min(self.words.len())..]
    }

    fn push(&mut self, word: Word) {
        self.lead += usize::from(self.lead == self.words.len() && KEYWORDS.contains(&word.text.as_str()));
        self.begun |= !BEFORE.contains(&word.text.as_str());
        self.words.push(word);
    }

    /// The program it runs.
    fn name(&self) -> String {
        self.command().first().map(|w| program(&w.text)).unwrap_or_default()
    }
}

/// A command line in the order the shell runs it; what is between `In` and `Out` is a part of its
/// own, so a `cd` in a `(…)` ends with it.
#[derive(Debug)]
enum Step {
    Run(Simple),
    In(End),
    Out(End),
    /// `${name:-word}`: the variable `(n)`, also kept as `name` for `:=`.
    Default { n: usize, name: String, word: Word, keep: bool },
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum End {
    /// `(…)`
    Group,
    /// `{ …; }`: a `cd` in it stays.
    Brace,
    /// `$(…)` and backticks: its output is the variable `(n)`.
    Value(usize),
    /// `<(…)`
    Feed,
    /// `>(…)`
    Drain,
    /// `a=(…)`: no shell, only words.
    List,
    /// `$((…))` and `((…))`: no shell, only a sum.
    Sum,
}

/// What the next word is.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
enum Next {
    #[default]
    Argument,
    Output,
    Input,
    /// `<<`, or `<<-` with `true`.
    Heredoc(bool),
    Text,
}

#[derive(Debug, Default, Clone, Copy, PartialEq)]
enum Quote {
    #[default]
    Bare,
    Double,
    /// A heredoc's text or a sum: `"` is only a character there.
    Plain,
}

/// How an opened part closes: with `)`, `}`, a backtick, an escaped one inside backticks, or the
/// `)` at this place.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Close {
    Paren,
    Brace,
    Tick,
    InnerTick,
    At(usize),
}

/// A command being read: put aside while a `$(…)` in it is read.
#[derive(Default)]
struct Open {
    simple: Simple,
    word: Option<Word>,
    next: Next,
    quote: Quote,
    /// How many `case … esac` it is in: a `)` ends a pattern there.
    cases: usize,
}

/// A heredoc whose text starts on the next line.
struct Heredoc {
    /// The line that ends it.
    end: String,
    /// The end word was quoted: nothing in the text runs.
    quoted: bool,
    /// `<<-`: tabs before a line don't count.
    tabs: bool,
}

/// What [`Reader::steps`] makes of a text.
struct Read {
    steps: Vec<Step>,
    /// The number of the next `$(…)`.
    values: usize,
    /// Something in it was left open or is odd: the steps may be wrong.
    unsure: bool,
}

/// Splits a command line into its steps, reading each character once. It never gives up: what it
/// can't place stays in a word as written, and `unsure` says so.
#[derive(Default)]
struct Reader {
    done: Vec<Step>,
    open: Open,
    aside: Vec<(Open, Close, End)>,
    /// The heredocs still to come, by their number.
    heredocs: Vec<(usize, Heredoc)>,
    bodies: Vec<String>,
    /// The end word being read has a quote in it.
    quoted: bool,
    values: usize,
    unsure: bool,
    depth: u8,
}

/// Where each `(` and `${` closes (0: nowhere), going by the brackets alone.
fn closes(chars: &[char]) -> Vec<usize> {
    let mut out = vec![0; chars.len()];
    let (mut parens, mut braces) = (Vec::new(), Vec::new());
    let mut i = 0;
    while i < chars.len() {
        match chars[i] {
            '\\' => i += 1,
            '(' => parens.push(i),
            '{' if i > 0 && chars[i - 1] == '$' => braces.push(i),
            ')' => parens.pop().into_iter().for_each(|open: usize| out[open] = i),
            '}' => braces.pop().into_iter().for_each(|open: usize| out[open] = i),
            _ => {}
        }
        i += 1;
    }
    out
}

/// A text with `\n`, `\'`, `\x41` and the like written out, as in `$'…'` and `echo -e`.
fn unescape(text: &str) -> String {
    let mut out = String::new();
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        let Some(next) = (if c == '\\' { chars.next() } else { None }) else {
            out.push(c);
            continue;
        };
        let (base, most) = match next {
            'x' => (16, 2),
            'u' => (16, 4),
            'U' => (16, 8),
            '0'..='7' => (8, 3),
            _ => (0, 0),
        };
        if base == 0 {
            match next {
                'n' | 'r' => out.push('\n'),
                't' => out.push('\t'),
                'a' | 'b' | 'e' | 'E' | 'f' | 'v' => out.push(' '),
                '\\' | '\'' | '"' | '?' => out.push(next),
                _ => out.extend(['\\', next]),
            }
            continue;
        }
        // `echo -e '\0101'` has one digit more
        let most = if next == '0' { 4 } else { most };
        let mut digits = if base == 8 { next.to_string() } else { String::new() };
        while digits.len() < most {
            let Some(d) = chars.next_if(|c| c.is_digit(base)) else { break };
            digits.push(d);
        }
        out.extend(u32::from_str_radix(&digits, base).ok().and_then(char::from_u32).filter(|c| !matches!(*c, '\0' | FED | DOLLAR)));
    }
    out
}

impl Reader {
    fn word(&mut self) -> &mut Word {
        self.open.word.get_or_insert_with(Word::default)
    }

    fn end_word(&mut self) {
        let quoted = std::mem::take(&mut self.quoted);
        let Some(word) = self.open.word.take() else { return };
        let simple = &mut self.open.simple;
        match std::mem::take(&mut self.open.next) {
            Next::Argument => {
                if matches!(word.text.as_str(), "case" | "esac") && !simple.begun {
                    self.open.cases = if word.text == "case" { self.open.cases + 1 } else { self.open.cases.saturating_sub(1) };
                }
                simple.push(word);
            }
            Next::Output => simple.outputs.push(word),
            Next::Input => {}
            Next::Text => simple.strings.push(word),
            Next::Heredoc(tabs) => {
                simple.heredocs.push(self.bodies.len());
                self.heredocs.push((self.bodies.len(), Heredoc { end: word.text.replace(DOLLAR, "$"), quoted, tabs }));
                self.bodies.push(String::new());
            }
        }
    }

    fn end_command(&mut self) {
        self.end_word();
        if self.in_list() {
            return;
        }
        let simple = std::mem::take(&mut self.open.simple);
        if !(simple.words.is_empty() && simple.outputs.is_empty()) || simple.piped {
            self.done.push(Step::Run(simple));
        }
    }

    fn in_list(&self) -> bool {
        self.aside.last().is_some_and(|(_, _, end)| matches!(end, End::List | End::Sum))
    }

    fn closes_with(&self, close: Close) -> bool {
        self.aside.last().is_some_and(|(_, c, _)| *c == close)
    }

    fn put_aside(&mut self, close: Close, end: End) {
        let open = std::mem::take(&mut self.open);
        self.aside.push((open, close, end));
        match end {
            End::Sum => self.open.quote = Quote::Plain,
            End::List => {}
            _ => self.done.push(Step::In(end)),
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
        match end {
            End::List => {
                let name = self.open.word.as_ref().map(|w| w.text.trim_end_matches(['=', '+']).to_string()).unwrap_or_default();
                self.open.simple.lists.push((name, inner.simple.words));
            }
            // No sum names one of the files: then it isn't one, or not in every shell
            End::Sum => self.unsure |= inner.simple.words.iter().any(|w| mentions(&w.text)),
            _ => self.done.push(Step::Out(end)),
        }
    }

    /// A backtick or an escaped one: it closes what the last one opened, or opens.
    fn tick(&mut self, close: Close) {
        if self.closes_with(close) {
            self.take_back();
        } else {
            self.value(close);
        }
    }

    /// A `)` in no quotes.
    fn paren(&mut self) {
        self.end_word();
        if self.open.cases > 0 {
            return self.end_command();
        }
        while self.closes_with(Close::Brace) {
            self.unsure = true;
            self.take_back();
        }
        if self.closes_with(Close::Paren) {
            let group = self.aside.last().is_some_and(|(_, _, end)| *end == End::Group);
            self.take_back();
            // `case x in (x) …`
            if group && self.open.cases > 0 {
                self.end_command();
            }
        } else {
            self.unsure = true;
            self.end_command();
        }
    }

    /// The commands in `text`, where quotes are only characters, and what the text itself is.
    fn inside(&mut self, text: &str) -> Word {
        if !text.contains(['$', '`']) {
            return Word::of(text);
        }
        if self.depth >= 3 {
            self.unsure = true;
            return Word::of(text);
        }
        let read = Self::steps(text, Quote::Plain, self.values, self.depth + 1);
        self.values = read.values;
        self.unsure |= read.unsure;
        self.done.extend(read.steps);
        // Its last step is the text itself
        match self.done.pop() {
            Some(Step::Run(mut simple)) => simple.words.pop().unwrap_or_default(),
            _ => Word::default(),
        }
    }

    /// The text of the heredocs that start after the line that ends at `i`; returns where they end.
    fn heredoc_text(&mut self, chars: &[char], mut i: usize) -> usize {
        for (n, heredoc) in std::mem::take(&mut self.heredocs) {
            let mut text = String::new();
            // Its lines, up to the one that is only the end word
            loop {
                let start = i + 1;
                if start >= chars.len() {
                    self.unsure = true;
                    break;
                }
                let stop = chars[start..].iter().position(|c| *c == '\n').map_or(chars.len(), |n| start + n);
                let line: String = chars[start..stop].iter().collect();
                i = stop;
                let line = if heredoc.tabs { line.trim_start_matches('\t') } else { &line };
                // Without quotes, a `\` before the end of a line joins the next one to it
                let joined = !heredoc.quoted && text.strip_suffix('\n').is_some_and(|t| (t.len() - t.trim_end_matches('\\').len()) % 2 == 1);
                if line == heredoc.end && !joined {
                    break;
                }
                if line.strip_suffix('\r') == Some(heredoc.end.as_str()) {
                    self.unsure = true;
                    break;
                }
                text.push_str(line);
                text.push('\n');
            }
            // Without quotes around the end word, a `$(…)` in the text runs
            if !heredoc.quoted {
                if text.contains("$(") || text.contains('`') || text.contains("${") {
                    self.inside(&text);
                }
                let mut plain = String::new();
                let mut rest = text.chars().peekable();
                while let Some(c) = rest.next() {
                    plain.push(if c == '\\' { rest.next_if(|n| matches!(n, '$' | '`' | '\\')).unwrap_or(c) } else { c });
                }
                text = plain;
            }
            self.bodies[n] = text;
        }
        i
    }

    /// `${…}`, from the text between its brackets.
    fn variable(&mut self, text: &str) {
        let end = text.find(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).unwrap_or(text.len());
        let (name, change) = text.split_at(end);
        let change = change.strip_prefix(':').filter(|c| c.starts_with(['-', '=', '+'])).unwrap_or(change);
        if !name.is_empty() && change.starts_with(['-', '=', '+']) {
            let mut word = self.inside(&change[1..]);
            word.text.retain(|c| !matches!(c, '"' | '\''));
            let n = self.values;
            self.values += 1;
            self.done.push(Step::Default { n, name: name.to_string(), word, keep: change.starts_with('=') });
            self.word().text.push_str(&format!("${{({n})}}"));
        } else if change.contains(['$', '`']) {
            self.inside(change);
            self.word().text.push_str(&format!("${{{name}/}}"));
        } else {
            self.word().text.push_str(&format!("${{{text}}}"));
        }
    }

    /// `command`'s steps.
    fn steps(command: &str, quote: Quote, values: usize, depth: u8) -> Read {
        let chars: Vec<char> = command.chars().collect();
        let closes = closes(&chars);
        let at = |i: usize| chars.get(i).copied();
        // `((` that closes with a `))` is a sum, any other is two brackets
        let sum = |i: usize| (at(i) == Some('(') && at(i + 1) == Some('(') && closes[i + 1] > 0 && closes[i] == closes[i + 1] + 1).then(|| closes[i]);
        let mut r = Reader { values, depth, ..Reader::default() };
        r.open.quote = quote;
        // A test may have brackets in its patterns
        let test = |open: &Open| open.simple.command().first().is_some_and(|w| w.text == "[[");
        let mut i = 0;
        while let Some(c) = at(i) {
            if r.aside.len() > NESTED {
                r.unsure = true;
                break;
            }
            let bare = r.open.quote == Quote::Bare;
            match c {
                ')' if r.closes_with(Close::At(i)) => r.take_back(),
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
                '"' if r.open.quote != Quote::Plain => {
                    r.quoted = true;
                    r.word();
                    r.open.quote = if bare { Quote::Double } else { Quote::Bare };
                }
                '$' if at(i + 1) == Some('(') => {
                    if let Some(end) = sum(i + 1) {
                        r.word().text.push('$');
                        r.put_aside(Close::At(end), End::Sum);
                        i += 2;
                    } else {
                        r.value(Close::Paren);
                        i += 1;
                    }
                }
                '$' if at(i + 1) == Some('{') => {
                    let mut end = if closes[i + 1] > 0 { closes[i + 1] } else { chars.len() };
                    r.unsure |= closes[i + 1] == 0;
                    let mut text: String = chars[i + 2..end].iter().collect();
                    // `${x:-'{}'}`: a `}` in quotes doesn't close it
                    let odd = |t: &str| ['\'', '"'].iter().any(|q| t.matches(*q).count() % 2 == 1);
                    if let Some(n) = chars[end..].iter().skip(1).take(50).position(|c| *c == '}').filter(|_| odd(&text)) {
                        let longer: String = chars[i + 2..end + 1 + n].iter().collect();
                        if !odd(&longer) {
                            (end, text) = (end + 1 + n, longer);
                        }
                    }
                    r.variable(&text);
                    i = end;
                }
                '`' => r.tick(Close::Tick),
                _ if !bare => r.word().text.push(c),
                ' ' | '\t' | '\r' => r.end_word(),
                '\n' => {
                    r.end_word();
                    i = r.heredoc_text(&chars, i);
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
                    r.unsure |= i >= chars.len();
                }
                // `$'it\'s'`
                '$' if at(i + 1) == Some('\'') => {
                    r.quoted = true;
                    let start = i + 2;
                    i = start;
                    while at(i).is_some_and(|c| c != '\'') {
                        i += if at(i) == Some('\\') { 2 } else { 1 };
                    }
                    r.unsure |= i >= chars.len();
                    let text: String = chars[start.min(chars.len())..i.min(chars.len())].iter().collect();
                    r.word().text.push_str(&unescape(&text).replace('$', &DOLLAR.to_string()));
                }
                // `$"…"` is a quote like any other
                '$' if at(i + 1) == Some('"') => {}
                '(' if r.open.next == Next::Argument && r.open.word.as_ref().is_some_and(|w| w.text.ends_with('=')) => r.put_aside(Close::Paren, End::List),
                // `@(a|b)` and `!(a)` in a name stand for any
                '(' if closes[i] > 0 && r.open.word.as_ref().is_some_and(|w| w.text.ends_with(['?', '*', '+', '@', '!']) && (w.text.len() > 1 || !r.open.simple.command().is_empty())) && !test(&r.open) => {
                    r.unsure = true;
                    let word = r.word();
                    word.text.pop();
                    word.text.push('*');
                    word.glob = true;
                    i = closes[i];
                }
                '(' => {
                    let before = if i > 0 { at(i - 1) } else { None };
                    match (before, sum(i)) {
                        (Some('<'), _) => r.put_aside(Close::Paren, End::Feed),
                        (Some('>'), _) => r.put_aside(Close::Paren, End::Drain),
                        (_, Some(end)) if r.open.word.is_none() => {
                            r.put_aside(Close::At(end), End::Sum);
                            i += 1;
                        }
                        _ => {
                            // `a()` is a function
                            r.unsure |= r.open.word.as_ref().is_some_and(|w| w.text != "!") && at(i + 1) != Some(')') && !test(&r.open);
                            r.put_aside(Close::Paren, End::Group);
                        }
                    }
                }
                ')' => r.paren(),
                '|' if at(i + 1) == Some('|') => {
                    r.end_command();
                    i += 1;
                }
                '|' => {
                    r.end_word();
                    r.open.simple.piped = true;
                    r.end_command();
                    // `|&`
                    i += usize::from(at(i + 1) == Some('&'));
                }
                '&' if at(i + 1) == Some('>') => {} // `&>file`: the `>` says the rest
                '&' => r.end_command(),
                '>' | '<' => {
                    // A number right before is the stream (`2>`)
                    if r.open.word.as_ref().is_some_and(|w| !w.text.is_empty() && w.text.chars().all(|c| c.is_ascii_digit())) {
                        r.open.word = None;
                    }
                    r.end_word();
                    let before = r.open.next;
                    let mut next = if c == '>' { Next::Output } else { Next::Input };
                    match (c, at(i + 1)) {
                        ('<', Some('<')) if at(i + 2) == Some('<') => {
                            next = Next::Text;
                            i += 2;
                        }
                        ('<', Some('<')) => {
                            let tabs = at(i + 2) == Some('-');
                            next = Next::Heredoc(tabs);
                            i += if tabs { 2 } else { 1 };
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
                        // `<(…)` and `>(…)` are read as commands of their own, and stand for a file
                        (_, Some('(')) => {
                            next = before;
                            // `sh < <(…)` reads what the command prints
                            r.open.simple.input &= before != Next::Input;
                            r.word().text.push_str("/dev/fd/63");
                        }
                        ('<', _) => r.open.simple.input = true,
                        _ => {}
                    }
                    r.open.next = next;
                }
                '{' if r.open.word.is_none() && !r.in_list() && at(i + 1).is_none_or(char::is_whitespace) => {
                    r.end_command();
                    r.put_aside(Close::Brace, End::Brace);
                }
                '}' if r.open.word.is_none() && r.closes_with(Close::Brace) && at(i + 1).is_none_or(|n| n.is_whitespace() || ";)|&<>".contains(n)) => r.take_back(),
                _ => {
                    let word = r.word();
                    word.glob |= matches!(c, '*' | '?' | '[');
                    word.brace |= c == '{';
                    word.text.push(c);
                }
            }
            i += 1;
        }
        r.end_word();
        r.unsure |= !r.aside.is_empty() || !r.heredocs.is_empty() || r.open.quote != quote;
        while !r.aside.is_empty() {
            r.take_back();
        }
        r.end_command();
        for step in &mut r.done {
            if let Step::Run(simple) = step {
                for n in std::mem::take(&mut simple.heredocs) {
                    simple.body.push_str(&std::mem::take(&mut r.bodies[n]));
                }
            }
        }
        Read { steps: r.done, values: r.values, unsure: r.unsure }
    }
}

const SHELLS: &[&str] = &["bash", "sh", "zsh", "dash", "ksh", "fish"];
const INTERPRETERS: &[&str] = &[
    "python", "node", "nodejs", "deno", "bun", "perl", "ruby", "php", "lua", "rscript", "osascript", "tsx", "ts-node", "vite-node",
];
/// How the name of a script file ends.
const SCRIPTS: &[&str] = &["py", "js", "mjs", "cjs", "ts", "mts", "tsx", "sh", "bash", "zsh", "rb", "pl", "php", "lua", "R", "r"];
/// The words of the shell that a command may follow.
const KEYWORDS: &[&str] = &["if", "then", "do", "else", "elif", "while", "until", "!", "{", "time"];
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
    (&["xxd"], &["-l", "-s", "-c", "-g", "-o", "-n", "-R", "-len", "-seek", "-cols", "-name"]),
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
    "du", "basename", "dirname", "realpath", "readlink", "which", "type", "date", "test", ":", "[", "[[", "nl", "rev", "tac", "strings",
    "md5sum", "sha1sum", "sha256sum", "sha512sum", "shasum", "cksum", "od", "hexdump", "base64", "less", "more", "bat", "jq", "grep",
    "egrep", "fgrep", "rg", "ag", "ack", "source", ".", "case", "in", "unset", "set", "return", "exit", "sleep", "wait", "done", "fi",
    "esac", "column", "shellcheck", "open", "xdg-open", "code", "mktemp",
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
    "os.replace", "symlink", "unlink", "link(", "linksync", "remove(", "removesync", "removedirs", "remove_dir", "remove_entry", "rmtree", "rmsync", "rmdir",
    ".rm(", "rm_rf", ".rm_r", ".rm_f", "mkdir", "makedirs", "touch(", "inplace", "appendfile", "truncate", "chmod", "put_contents", "'>", "\">",
];
/// What starts another program in a piece of code, in small letters.
const CODE_RUNS: &[&str] = &["system(", "popen(", "run(", "call(", "check_output(", "exec(", "execsync(", "spawn(", "spawnsync(", "execfile(", "execfilesync("];
/// What makes a wildcard in a piece of code stand for files, in small letters: a call that lists
/// them, or one that starts a shell.
const CODE_EXPANDS: &[&str] = &[
    "glob", "fnmatch", "wcmatch", ".match(", "full_match(", "minimatch", "picomatch", "micromatch", "dir[", "filelist", "<.", "<*",
    "<~", "<$", "<{", "shell", "rimraf", "del(", "delete", "trash", "cpy(", "gulp", "unlink(", "system", "popen", "getoutput", "run(",
    "call(", "exec", "spawn", "check_output", "capture2", "capture3", "passthru", "qx", "%x", "`", "|'", "|\"",
    "'|", "\"|", "|-", "getstatusoutput", "readpipe", "proc_open", "command(", "</", "/.*>",
    "q{|", "q(|", ".*|}", ".*|)", "for <", "each <", "unlink <", "pipeline(",
];

fn interpreter(name: &str) -> bool {
    INTERPRETERS.contains(&name) || name.starts_with("python")
}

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

/// Whether a piece of code has something in it that reads a `.*` as a shell does.
fn expands(code: &str) -> bool {
    let code = code.to_ascii_lowercase().replace("global", "").replace("re.match(", "").replace(".match(/", "");
    CODE_EXPANDS.iter().any(|w| code.contains(w))
}

/// Whether the program of `sed` or `awk` can run a command: awk's `system(…)` and `|`, sed's `e`.
fn script_runs(name: &str, script: &str) -> bool {
    if name == "sed" {
        // `1e date`, `1edate`, `s/a/b/ge`, `s/a/b/ew log`, `$edate`, `1!d;edate`, `edate +%s`
        return script.split(|c: char| !c.is_ascii_alphabetic()).any(|w| w.contains('e') && w.chars().all(|c| "egpimIMw".contains(c)))
            || script.match_indices('e').any(|(i, _)| {
                let mut before = script[..i].chars().rev();
                let (last, left) = (before.next(), before.next());
                // A plain `$` is the shell's: `sed "1$run …"` may be anything
                last.is_some_and(|c| c.is_ascii_digit() || ";$".contains(c))
                    || last == Some(DOLLAR) && left.is_none_or(|c| c.is_whitespace() || ",;{".contains(c))
                    || matches!(last, Some('{' | '!')) && left.is_none_or(|c| c.is_ascii_digit() || c.is_whitespace() || c == ';')
            })
            || script.starts_with('e') && script.contains(' ');
    }
    script.contains("system") || script.contains('|')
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
/// Most brackets inside each other that are read.
const NESTED: usize = 500;
/// Most folders a command can be in at once (`for d in a b; do cd $d`).
const FOLDERS: usize = 8;
/// How much one command may cost to read, about one for a character. An everyday command takes a
/// few hundred, and all of it some tens of milliseconds.
const WORK: usize = 300_000;
const PATH_WORK: usize = 300;
/// How many characters are copied for the price of reading one.
const COPY: usize = 8;

/// What a variable may be, and whether a wildcard in it counts.
#[derive(Debug, Default, Clone)]
struct Var {
    values: Vec<String>,
    glob: bool,
}

/// What a copy of these costs.
fn copying(values: &[String]) -> usize {
    values.iter().map(|v| 1 + v.len() / COPY).sum()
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

impl Folders {
    /// What keeping a copy of them costs.
    fn size(&self) -> usize {
        self.now.iter().chain(&self.before).chain(self.stack.iter().flatten()).map(|f| f.as_os_str().len()).sum::<usize>() / COPY
    }
}

/// A part of a command that is being run (`$(…)`, `(…)`, `{…}`, or all of it): what it was given
/// and what it has printed so far.
#[derive(Default)]
struct Part {
    folders: Folders,
    commands: usize,
    /// Its whole output, when it is one simple command that says it.
    text: Option<Vec<String>>,
    /// It prints names of the files.
    names: bool,
    /// All it printed that is plain to see.
    said: Vec<Rc<str>>,
    /// What was printed by the `(…)` or `{…}` that ended last.
    last: Vec<Rc<str>>,
    /// What it reads when nothing is piped to a command in it.
    input: Rc<str>,
    /// What is piped to the next command.
    heard: Option<Rc<str>>,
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
    /// A part of it couldn't be read for sure, or was cut off.
    unsure: Cell<bool>,
    /// Where it copied one of the folders to, in a temporary folder, as [`parts`].
    copied: RefCell<Vec<Vec<String>>>,
    /// The links it made there: they may lead anywhere.
    links: RefCell<Vec<PathBuf>>,
    places: &'a Places,
}

impl<'a> Shell<'a> {
    fn new(places: &'a Places) -> Self {
        let mut temps = vec!["/tmp".to_string(), std::env::temp_dir().to_string_lossy().into_owned()];
        temps.dedup();
        let temp = |name: &str| (name.to_string(), Var { values: temps.clone(), glob: false });
        Self {
            folders: Folders { now: vec![places.folder.clone()], ..Folders::default() },
            vars: ["TMPDIR", "TMP", "TEMP"].map(temp).into(),
            fed: false,
            waited: false,
            values: 0,
            work: Cell::new(0),
            unsure: Cell::new(false),
            copied: RefCell::default(),
            links: RefCell::default(),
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

    /// The first `most` of them; more than that isn't read for sure.
    fn cut<T>(&self, mut all: Vec<T>, most: usize) -> Vec<T> {
        if all.len() > most {
            self.unsure.set(true);
            all.truncate(most);
        }
        all
    }

    /// What `echo` makes of its words: a line for each value they may have, taken side by side.
    fn lines(&self, words: &[Vec<String>], between: &str) -> Vec<String> {
        let most = words.iter().map(Vec::len).max().unwrap_or(1);
        self.spend(most * words.iter().map(|w| 1 + w.iter().map(String::len).max().unwrap_or(0) / COPY).sum::<usize>());
        if self.over() {
            return Vec::new();
        }
        (0..most).map(|n| words.iter().map(|w| w.get(n).or(w.last()).map_or("", |t| t)).collect::<Vec<_>>().join(between)).collect()
    }

    /// What `printf` prints, from its format and its words with a `\0` after each.
    fn formatted(&self, line: &str) -> String {
        let mut words = line.split('\0');
        let format = unescape(words.next().unwrap_or(""));
        let mut words = words.peekable();
        let mut out = String::new();
        loop {
            self.spend(1 + format.len() / COPY);
            if self.over() {
                return String::new();
            }
            let mut used = false;
            let mut chars = format.chars().peekable();
            while let Some(c) = chars.next() {
                if c != '%' || chars.next_if(|c| *c == '%').is_some() {
                    out.push(c);
                    continue;
                }
                while chars.next_if(|c| "-+ #.*".contains(*c) || c.is_ascii_digit()).is_some() {}
                chars.next();
                used |= words.peek().is_some();
                out.push_str(words.next().unwrap_or(""));
            }
            // The format is used again for the words that are left
            if words.peek().is_none() || !used {
                return out;
            }
        }
    }

    /// Everything in `said`, one after the other.
    fn joined(&self, said: &[Rc<str>]) -> Rc<str> {
        self.spend(said.len() + said.iter().map(|s| s.len()).sum::<usize>() / COPY);
        if self.over() { "".into() } else { said.concat().into() }
    }

    /// Whether the text a command is handed names one of the files.
    fn handed(&self, body: &str) -> bool {
        self.spend(body.len());
        !self.over() && mentions(body)
    }

    /// Whether the patch a command is handed names one of the files.
    fn patched(&self, body: &str) -> bool {
        self.spend(body.len());
        !self.over() && spells(body)
    }

    fn writes(&mut self, command: &str, depth: u8) -> bool {
        self.reads(command, "".into(), depth)
    }

    /// Whether `command` writes one of the files when it is given `input`.
    fn reads(&mut self, command: &str, input: Rc<str>, depth: u8) -> bool {
        self.spend(command.len() + self.folders.size());
        if depth > 4 {
            return mentions(command);
        }
        if self.over() {
            return false;
        }
        let read = Reader::steps(command, Quote::Bare, self.values, 0);
        self.values = read.values;
        if read.unsure {
            self.unsure.set(true);
            if mentions_at_all(command) {
                return true;
            }
        }
        let (folders, waited) = (self.folders.clone(), std::mem::take(&mut self.waited));
        if self.run_all(&read.steps, &input, depth) {
            return true;
        }
        // `while read f; do …; done < <(find .claude)`: the names come after their use
        let again = self.fed && self.waited;
        self.waited = waited;
        if again {
            self.folders = folders;
            return self.run_all(&read.steps, &input, depth);
        }
        false
    }

    fn run_all(&mut self, steps: &[Step], input: &Rc<str>, depth: u8) -> bool {
        let mut outer: Vec<Part> = Vec::new();
        let mut part = Part { input: input.clone(), ..Part::default() };
        for (at, step) in steps.iter().enumerate() {
            self.spend(20);
            if self.over() {
                return false;
            }
            match step {
                Step::In(end) => {
                    // What is piped to a `(…)` is for the commands in it
                    let heard = if matches!(end, End::Group | End::Brace) { part.heard.take() } else { part.heard.clone() };
                    let input = heard.unwrap_or_else(|| part.input.clone());
                    self.spend(self.folders.size());
                    outer.push(std::mem::replace(&mut part, Part { input, folders: self.folders.clone(), ..Part::default() }));
                }
                Step::Out(end) => {
                    let Some(back) = outer.pop() else { continue };
                    let inner = std::mem::replace(&mut part, back);
                    if *end != End::Brace {
                        self.folders = inner.folders;
                    }
                    self.spend(inner.said.len());
                    match end {
                        End::Value(n) => {
                            let unknown = if inner.names { FED } else { '$' };
                            let values = inner.text.filter(|_| inner.commands == 1).unwrap_or_else(|| vec![unknown.to_string()]);
                            self.vars.insert(format!("({n})"), Var { values, glob: false });
                        }
                        End::Feed => {
                            self.fed |= inner.names;
                            // `bash <(echo …)`
                            part.heard = Some(self.joined(&inner.said)).filter(|t| !t.is_empty()).or(part.heard.take());
                        }
                        _ => {
                            part.commands += 2;
                            part.names |= inner.names;
                            part.said.extend(inner.said.iter().cloned());
                            part.last = inner.said;
                        }
                    }
                }
                Step::Default { n, name, word, keep } => {
                    let (mut values, mut glob) = self.values(word);
                    if let Some(var) = self.vars.get(name) {
                        values.extend(var.values.iter().cloned());
                        glob |= var.glob;
                    }
                    let var = Var { values: self.cut(values, VALUES), glob };
                    self.spend(2 * copying(&var.values));
                    if *keep {
                        self.vars.insert(name.clone(), var.clone());
                    }
                    self.vars.insert(format!("({n})"), var);
                }
                Step::Run(simple) => {
                    // What it reads: its own heredoc, a file, or what is piped to it
                    let heard = part.heard.take();
                    let mut body: Rc<str> = match heard {
                        _ if !simple.body.is_empty() || !simple.strings.is_empty() => {
                            let strings: Vec<String> = simple.strings.iter().map(|w| self.values(w).0.join("\n")).collect();
                            format!("{}{}", simple.body, strings.join("\n")).into()
                        }
                        _ if simple.input => "".into(),
                        Some(heard) => heard,
                        None => part.input.clone(),
                    };
                    if self.simple(simple, &body, depth) {
                        return true;
                    }
                    let names = (simple.piped || !outer.is_empty()) && self.prints_names(simple);
                    self.fed |= simple.piped && names;
                    part.names |= names;
                    let first = simple.command().first().map_or("", |w| w.text.as_str());
                    let text = self.prints(simple, &body);
                    if let Some(text) = &text {
                        body = format!("{}\n", text.join("\n")).into();
                        self.spend(body.len() / COPY);
                        part.said.push(body.clone());
                    } else if !simple.piped && !body.is_empty() && !outer.is_empty() {
                        // `(sed … <<EOF …) | sh`: what a program makes of it is taken to be the same
                        part.said.push(body.clone());
                    }
                    if first != "cd" {
                        part.commands += 1;
                        part.text = text;
                    }
                    // `python3 -c "print('cp a b')" | sh`
                    let next = steps[at + 1..].iter().take(3).find_map(|s| if let Step::Run(next) = s { Some(next.name()) } else { None });
                    if simple.piped && interpreter(&simple.name()) && next.is_some_and(|n| SHELLS.contains(&n.as_str())) {
                        body = simple.words.iter().skip(1).flat_map(|w| self.values(w).0).chain([body.to_string()]).collect::<Vec<_>>().join("\n").into();
                    }
                    if simple.piped {
                        part.heard = Some(match first {
                            "" => self.joined(&part.last),
                            "done" | "fi" | "esac" => self.joined(&part.said),
                            _ => body,
                        });
                        self.spend(part.heard.as_ref().map_or(0, |h| h.len()) / COPY);
                    }
                }
            }
        }
        false
    }

    /// What a simple command prints, when that is plain to see.
    fn prints(&self, simple: &Simple, body: &str) -> Option<Vec<String>> {
        let (first, args) = simple.command().split_first()?;
        let only = || args.iter().find(|a| !a.option()).map(|a| self.values(a).0);
        match first.text.as_str() {
            "cat" if args.iter().all(|a| a.text == "-") && !body.is_empty() => Some(vec![body.trim_end().to_string()]),
            "echo" => {
                let options = args.iter().take_while(|a| a.text.len() > 1 && a.text.starts_with('-') && a.text[1..].chars().all(|c| "neE".contains(c))).count();
                let escapes = args[..options].iter().any(|a| a.text.contains('e'));
                let words: Vec<Vec<String>> = args[options..].iter().map(|a| self.values(a).0).collect();
                let lines = self.lines(&words, " ");
                Some(if escapes { lines.iter().map(|l| unescape(l)).collect() } else { lines })
            }
            "printf" => {
                let words: Vec<Vec<String>> = args.iter().skip_while(|a| a.text == "--").map(|a| self.values(a).0).collect();
                Some(self.lines(&words, "\0").iter().map(|l| self.formatted(l)).collect())
            }
            // One with a folder of its own isn't always temporary
            "mktemp" => match only() {
                Some(names) if !args.iter().any(|a| a.text == "-t") => Some(names.iter().map(|n| n.replace("XXX", "$")).collect()),
                _ if args.iter().any(|a| a.text.starts_with("-p") || a.text.starts_with("--tmpdir=")) => None,
                _ => Some(vec!["/tmp/$".into()]),
            },
            "pwd" => Some(self.folders.now.iter().map(|f| f.to_string_lossy().into_owned()).collect()),
            "dirname" => Some(only()?.iter().map(|t| t.trim_end_matches('/').rsplit_once('/').map_or(".", |(dir, _)| dir).to_string()).collect()),
            "basename" => Some(only()?.iter().map(|t| last_part(t).to_string()).collect()),
            _ => None,
        }
    }

    /// Whether a command prints names of the files (and not what is in them).
    fn prints_names(&self, simple: &Simple) -> bool {
        let Some((first, args)) = simple.command().split_first() else { return false };
        let flag = |c: char| args.iter().any(|a| a.option() && !a.text.starts_with("--") && a.text.contains(c));
        let has = |t: &str| args.iter().any(|a| a.text == t);
        match program(&first.text).as_str() {
            "find" => self.found(args).iter().any(|w| self.names(w, true)),
            "ls" if !args.iter().any(|a| !a.option()) => self.inside(),
            "ls" | "fd" | "echo" | "printf" | "realpath" | "readlink" => args.iter().any(|a| self.names(a, true)),
            "grep" | "rg" | "egrep" if flag('l') || has("--files") || has("--files-with-matches") => args.iter().any(|a| self.names(a, true)),
            "git" => (has("ls-files") || has("--name-only")) && args.iter().any(|a| self.names(a, true)),
            _ => false,
        }
    }

    /// `word` with the command's own variables and its `{a,b}` written out, and whether a
    /// wildcard in it counts.
    fn values(&self, word: &Word) -> (Vec<String>, bool) {
        let mut out = vec![String::new()];
        let mut glob = word.glob;
        let mut rest = word.text.as_str();
        if self.over() {
            return (Vec::new(), glob);
        }
        while let Some(i) = rest.find('$') {
            out.iter_mut().for_each(|o| o.push_str(&rest[..i]));
            rest = &rest[i + 1..];
            let (name, after) = match rest.strip_prefix('{').and_then(|r| r.split_once('}')) {
                Some(braced) => braced,
                None => {
                    // It was looked for up to the end
                    self.spend(if rest.starts_with('{') { rest.len() / COPY } else { 0 });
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
                if out.len() * var.values.len() > VALUES {
                    self.unsure.set(true);
                }
                out = out.iter().flat_map(|o| var.values.iter().map(move |v| format!("{o}{v}"))).take(VALUES).collect();
            } else {
                self.unsure.set(true);
                out.iter_mut().for_each(|o| o.push('$'));
            }
            self.spend(copying(&out));
            if self.over() {
                return (Vec::new(), glob);
            }
        }
        out.iter_mut().for_each(|o| o.push_str(rest));
        if word.brace {
            let mut all = Vec::new();
            for o in &out {
                if all.len() > VALUES * 4 {
                    break;
                }
                // Counted here, as a variable may bring more of them; each one is read again for
                // most of what it is written out as
                let braces = o.matches('{').count();
                let few = braces <= BRACES;
                self.spend(if few { o.len() << braces.min(6) } else { 0 });
                if self.over() {
                    return (Vec::new(), glob);
                }
                match few.then(|| super::builtin_tools::expand_braces(o)).flatten() {
                    Some(more) => all.extend(more),
                    None => {
                        self.unsure.set(true);
                        all.push(o.clone());
                    }
                }
            }
            out = self.cut(all, VALUES * 4);
        }
        self.spend(out.iter().map(|o| o.len() + 8).sum());
        (out.into_iter().map(|o| o.replace(DOLLAR, "$")).collect(), glob)
    }

    /// The values of `${name}`, also with something after the name (`${f##*/}`, `${a[@]}`).
    fn expand(&self, name: &str) -> Var {
        let end = if name.starts_with('(') { name.len() } else { name.find(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).unwrap_or(name.len()) };
        let (base, change) = if matches!(name, "@" | "*") { (name, "") } else { name.split_at(end) };
        let unknown = |c: char| Var { values: vec![c.to_string()], glob: false };
        let var = self.vars.get(base);
        // A change to it means reading it, and not only a copy
        let plain = change.is_empty() || change.starts_with('[');
        self.spend(var.map_or(0, |v| copying(&v.values) * if plain { 1 } else { COPY }));
        if self.over() {
            return unknown('$');
        }
        match var {
            Some(var) if plain => var.clone(),
            Some(var) if change == "##*/" => Var { values: var.values.iter().map(|v| last_part(v).to_string()).collect(), glob: var.glob },
            Some(var) if var.values.iter().any(|v| v.contains(FED) || names_settings(&parts(v), var.glob)) => unknown(FED),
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
        // Git's bash on Windows keeps `/tmp` in the person's own folder for temporary files
        let git_temp = path.strip_prefix("/tmp").filter(|rest| cfg!(windows) && (rest.is_empty() || rest.starts_with('/')));
        let git_temp = git_temp.map(|rest| std::env::temp_dir().join(rest.trim_start_matches('/')));
        // `$OLDPWD` leads anywhere, and `/tmp/w*` may be a link too
        !path.starts_with('$')
            && !path.contains(['*', '?', '['])
            && self.folders.now.iter().all(|cwd| {
                let path = cwd.join(path);
                let links = self.links.borrow();
                self.spend(PATH_WORK + 4 * path.as_os_str().len() + links.iter().map(|l| 20 + l.as_os_str().len() / COPY).sum::<usize>());
                if self.over() || !self.places.temporary(git_temp.as_ref().unwrap_or(&path)) {
                    return false;
                }
                let path = plain_path(&path);
                !links.iter().any(|link| path.starts_with(link))
            })
    }

    /// Notes a link the command makes in a temporary folder.
    fn link(&self, args: &[Word]) {
        let mut names = self.plain("ln", args);
        let made = match self.after(args, &["-t", "--target-directory"]).pop() {
            Some(into) => into,
            None if names.len() > 1 => names.pop().unwrap_or_default(),
            None => Word::of("."),
        };
        for path in self.values(&made).0.iter().filter(|p| self.temporary(p)) {
            self.links.borrow_mut().extend(self.folders.now.iter().map(|cwd| plain_path(&cwd.join(path))));
        }
    }

    /// Whether the command is in one of the folders.
    fn inside(&self) -> bool {
        self.holds(".", false)
    }

    /// Whether `word` names one of the files, also as an option's value (`--out=x`, `of=x`).
    /// `every`: each word is a file. Else one that could be a plain word (`npm test`) only
    /// counts when there is such a file.
    fn names(&self, word: &Word, every: bool) -> bool {
        if self.over() {
            return false;
        }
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
                let there = |f: &PathBuf| {
                    self.spend(10 + (f.as_os_str().len() + t.len()) / COPY);
                    !self.over() && f.join(t).symlink_metadata().is_ok()
                };
                let file = every || t.contains(['.', '/', '*']) || self.folders.now.iter().any(there);
                file && self.holds(t, glob)
            })
        })
    }

    /// The value after one of these options, or joined to it (`--into=a`, `-Ca`).
    fn after(&self, args: &[Word], options: &[&str]) -> Vec<Word> {
        let mut out = Vec::new();
        for (i, a) in args.iter().enumerate() {
            // `-t dir`, and `-rt dir`
            let letters = a.text.strip_prefix('-').filter(|l| l.len() > 1 && l.chars().all(|c| c.is_ascii_alphabetic()));
            let bundled = letters.is_some_and(|l| options.iter().any(|o| o.len() == 2 && l.ends_with(&o[1..])));
            if bundled || options.contains(&a.text.as_str()) {
                out.extend(args.get(i + 1).cloned());
            } else if let Some((_, value)) = a.text.split_once('=').filter(|(n, _)| n.starts_with("--") && options.contains(n)) {
                out.push(Word { text: value.to_string(), ..a.clone() });
            } else if let Some(value) = options.iter().filter(|o| !o.starts_with("--")).find_map(|o| a.text.strip_prefix(o)) {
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

    fn simple(&mut self, simple: &Simple, body: &str, depth: u8) -> bool {
        if simple.outputs.iter().any(|w| self.names(w, true)) {
            return true;
        }
        for (name, words) in &simple.lists {
            let all: Vec<_> = words.iter().map(|w| self.values(w)).collect();
            let glob = all.iter().any(|(_, glob)| *glob);
            let values = self.cut(all.into_iter().flat_map(|(v, _)| v).collect(), VALUES);
            self.vars.insert(name.clone(), Var { values, glob });
        }
        self.run(&simple.words, body, depth)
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
        if matches!(name, "source" | ".") && !body.is_empty() {
            return self.writes(body, depth + 1);
        }
        if SHELLS.contains(&name) || interpreter(name) {
            return self.code(name, interpreter(name), args, body, depth);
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
        self.fed = self.fed || self.handed(body);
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
                    self.spend(self.folders.size());
                    self.folders.before.clone()
                } else {
                    let targets = args.iter().find(|a| !a.option()).map_or_else(|| vec!["~".to_string()], |a| self.values(a).0);
                    let mut next: Vec<PathBuf> = Vec::new();
                    if targets.len() * self.folders.now.len() > FOLDERS {
                        self.unsure.set(true);
                    }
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
                    let values = self.cut(all.into_iter().flat_map(|(v, _)| v).collect(), VALUES);
                    self.vars.insert(var.text.clone(), Var { values, glob });
                }
            }
            "read" | "mapfile" | "readarray" => {
                self.waited = true;
                self.fed = self.fed || self.handed(body);
                let value = if self.fed { FED } else { '$' };
                for a in args.iter().filter(|a| variable(&a.text)) {
                    self.vars.insert(a.text.clone(), Var { values: vec![value.to_string()], glob: false });
                }
            }
            "done" => self.fed = self.fed || self.handed(body) || body.contains(FED),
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
            "uniq" | "xxd" => self.plain(name, args).get(1).is_some_and(|out| self.names(out, true)),
            "go" if matches!(word, "run" | "test" | "vet" | "list") => false,
            _ if RUNNERS.contains(&name) && !args.iter().any(|a| RUNNER_WRITES.contains(&a.text.as_str()) || a.text.starts_with("--output") || a.text.starts_with("--target=")) => false,
            // `prettier --check`
            _ if !every && args.iter().any(|a| matches!(a.text.as_str(), "--check" | "--dry-run" | "--list-different")) && !(long("--write") || long("--fix")) => false,
            "sed" | "awk" | "gawk" | "mawk" | "nawk" if !(short('i') || long("--in-place")) => {
                // It only prints, unless its own program names a file to write
                // `awk -v c='rm -rf .*' 'BEGIN {system(c)}'`: any of its words may start it
                let runs = args.iter().any(|a| script_runs(name, &a.text));
                args.iter().any(|a| {
                    let names = || spells(&a.text) || runs && hidden_files(&written_ends(&a.text));
                    a.text.contains([' ', '>']) && a.text.contains(['>', 'w', '|']) && names()
                })
            }
            "sed" => {
                let given = args.iter().any(|a| a.text == "-e" || a.text == "-f" || a.text.starts_with("--expression"));
                let files = args.iter().filter(|a| !a.option() && !a.text.is_empty()).skip(usize::from(!given)).cloned().collect::<Vec<_>>();
                any(&files)
            }
            "patch" => self.patched(body) || self.inside() || any(&self.plain(name, args)),
            "ed" | "ex" => self.handed(body) || any(&self.plain(name, args)),
            "git" => {
                // `rm --cached` and `restore --staged` only change git's own list
                let list_only = word == "rm" && long("--cached") || word == "restore" && long("--staged") && !long("--worktree");
                let handed = || if matches!(word, "apply" | "am") { self.patched(body) } else { self.handed(body) };
                GIT_WRITES.contains(&word) && !list_only && (handed() || args.iter().any(|w| self.names(w, false)))
            }
            "tar" | "bsdtar" | "gtar" => self.tar(args),
            "unzip" => {
                let looks = args.iter().any(|a| a.option() && !a.text.starts_with("-d") && a.text.contains(['l', 'p', 't', 'Z']));
                let into = self.after(args, &["-d"]);
                !looks && if into.is_empty() { self.inside() } else { any(&into) }
            }
            "cpio" => short('i') && self.inside() || any(args),
            "zip" => self.plain(name, args).first().is_some_and(|archive| self.names(archive, true)),
            "cp" | "rsync" | "install" | "scp" | "ditto" => self.copies(name, args, &left_out),
            "ln" => {
                self.link(args);
                any(args)
            }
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
        if into.iter().any(named) || into.is_empty() && self.inside() {
            return true;
        }
        let into = if into.is_empty() { vec![Word::of(".")] } else { into };
        let mut value = true;
        for (i, a) in args.iter().enumerate() {
            let member = !std::mem::replace(&mut value, matches!(a.text.as_str(), "-C" | "--directory")) && Some(i) != archive && !a.option();
            for dir in into.iter().filter(|_| member) {
                if self.over() {
                    return false;
                }
                if self.names(&Word { text: format!("{}/{}", dir.text, a.text), ..a.clone() }, true) {
                    return true;
                }
            }
        }
        false
    }

    fn copies(&self, name: &str, args: &[Word], left_out: &[Word]) -> bool {
        let short = |c: char| args.iter().any(|a| a.option() && !a.text.starts_with("--") && a.text.contains(c));
        // rsync's `-t` keeps times
        let into = if matches!(name, "cp" | "install") { self.after(args, &["-t", "--target-directory"]).pop() } else { None };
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
        let lasting: Vec<&String> = dirs.iter().filter(|d| !self.temporary(d)).collect();
        // A folder that is or has such a folder makes another where it lands
        if short('r') || short('R') || short('a') || name == "ditto" || args.iter().any(|a| matches!(a.text.as_str(), "--recursive" | "--archive")) {
            let bare = |w: &Word| {
                let (values, glob) = self.values(w);
                let named = |t: &str| SETTINGS.iter().any(|(dir, _)| parts(t).last().is_some_and(|p| part_is(p, dir, glob)));
                values.iter().any(|t| named(t) && !t.ends_with('/'))
            };
            let such: Vec<&Word> = sources.iter().filter(|w| bare(w) || self.carries(w, left_out)).collect();
            if !such.is_empty() && !lasting.is_empty() {
                return true;
            }
            // In a temporary folder that is a copy to look at, until it is copied on from there
            for word in such {
                for (dir, cwd) in dirs.iter().flat_map(|d| self.folders.now.iter().map(move |cwd| (d, cwd))) {
                    let to = plain_path(&cwd.join(dir));
                    let to = parts(&to.to_string_lossy());
                    let from = self.values(word).0;
                    self.spend((1 + from.len()) * (PATH_WORK + 4 * (dir.len() + cwd.as_os_str().len())));
                    if self.over() {
                        return false;
                    }
                    let mut copied = self.copied.borrow_mut();
                    copied.extend(from.iter().map(|from| to.iter().cloned().chain(parts(last_part(from))).collect()));
                    copied.push(to);
                }
            }
        }
        // `cp settings.json .claude`, and `cp x/settings.json .` in it
        for source in sources.iter().flat_map(|s| self.values(s).0) {
            if self.over() {
                return false;
            }
            if lasting.iter().any(|dir| self.lands(dir, &source)) {
                return true;
            }
        }
        false
    }

    /// Whether `word` is a folder with such a folder in it, other than those left out.
    fn carries(&self, word: &Word, left_out: &[Word]) -> bool {
        if self.over() {
            return false;
        }
        let out: Vec<String> = left_out.iter().flat_map(|w| self.values(w).0).filter_map(|t| parts(&t).pop()).collect();
        self.values(word).0.iter().any(|dir| {
            self.folders.now.iter().any(|cwd| {
                self.spend(PATH_WORK + out.len());
                !self.over() && (self.places.carries(dir, cwd, &out) || self.copied_from(&cwd.join(dir)))
            })
        })
    }

    /// Whether the command itself copied one of the folders into `dir`, a temporary folder.
    fn copied_from(&self, dir: &Path) -> bool {
        let copied = self.copied.borrow();
        if copied.is_empty() {
            return false;
        }
        self.spend(4 * dir.as_os_str().len());
        let dir = parts(&plain_path(dir).to_string_lossy());
        let same = |(d, t): (&String, &String)| {
            // Each character of a wildcard may be held against each of the name
            self.spend(if d == t { 1 } else { 1 + d.len() * t.len() / COPY });
            !self.over() && part_is(d, t, true)
        };
        copied.iter().any(|to| {
            self.spend(20);
            dir.len() <= to.len() && dir.iter().zip(to).all(same)
        })
    }

    /// Whether copying `source` into the folder `dir` makes one of the files there.
    fn lands(&self, dir: &str, source: &str) -> bool {
        let name = last_part(source);
        !name.is_empty() && self.folders.now.iter().any(|cwd| {
            self.spend(PATH_WORK + 4 * (dir.len() + name.len() + cwd.as_os_str().len()));
            !self.over() && cwd.join(dir).is_dir() && self.places.holds(&format!("{}/{name}", dir.trim_end_matches('/')), cwd, false)
        })
    }

    /// A shell or an interpreter: its inline code, or what a heredoc or a `|` hands it, is read. A
    /// script file it runs isn't, nor are the words and the text it hands that script.
    fn code(&mut self, name: &str, interpreter: bool, args: &[Word], body: &str, depth: u8) -> bool {
        let python = name.starts_with("python");
        let letters: &[char] = match name {
            "node" | "nodejs" | "tsx" | "ts-node" | "bun" => &['e', 'p'],
            "php" => &['r'],
            _ if interpreter && !python => &['e'],
            _ => &['c'],
        };
        let mut i = usize::from(matches!(name, "deno" | "bun") && args.first().is_some_and(|a| matches!(a.text.as_str(), "run" | "eval")));
        let mut inline = args.first().is_some_and(|a| i == 1 && a.text == "eval");
        let mut stdin = false;
        while let Some(a) = args.get(i).filter(|a| !inline && a.text.len() > 1 && a.text.starts_with(['-', '+'])) {
            if python && a.text == "-m" {
                return self.module(&args[i + 1..]);
            }
            let flags = a.text.strip_prefix('-').filter(|f| !f.starts_with('-'));
            inline = matches!(a.text.as_str(), "--eval" | "--print") || self.width(name, &a.text) == 1 && flags.is_some_and(|f| f.contains(letters));
            stdin |= !interpreter && flags.is_some_and(|f| f.contains('s'));
            i += self.width(name, &a.text);
        }
        let rest = &args[i.min(args.len())..];
        let script = rest.first().filter(|_| !stdin && !inline).is_some_and(|a| {
            let ending = a.text.rsplit_once('.').is_some_and(|(before, end)| !before.is_empty() && SCRIPTS.contains(&end));
            ending || a.text.contains('/') && !a.text.starts_with("/dev/") && !a.text.starts_with("/proc/")
        });
        let texts: Vec<String> = if inline { rest.iter().flat_map(|a| self.values(a).0).collect() } else { Vec::new() };
        // What it reads is code, unless it has other code to run
        let data = script || interpreter && inline && !texts.iter().any(|t| ["exec(", "eval("].iter().any(|w| t.contains(w)));
        if !data && (interpreter && self.code_changes(body, depth) || !interpreter && !inline && !body.is_empty() && self.writes(body, depth + 1)) {
            return true;
        }
        if !inline {
            return false;
        }
        if interpreter {
            // `perl -pi -e` changes the files it is given
            let in_place = matches!(name, "perl" | "ruby") && args.iter().any(|a| a.option() && !a.text.starts_with("--") && a.text.contains('i'));
            return in_place && rest.iter().any(|a| self.names(a, true)) || self.code_changes(&texts.join("\n"), depth);
        }
        // `sh -c 'code' name a b`: `$0` is name, `$1` is a
        if let Some(a) = rest.get(1) {
            let (values, glob) = self.values(a);
            self.vars.insert("0".into(), Var { values, glob });
        }
        let mut all = Var::default();
        for (n, a) in rest.iter().skip(2).enumerate().take(VALUES) {
            let (values, glob) = self.values(a);
            all.values.extend(values.iter().cloned());
            all.glob |= glob;
            self.vars.insert((n + 1).to_string(), Var { values, glob });
        }
        if rest.len() > 2 {
            all.values = self.cut(all.values, VALUES);
            self.unsure.set(self.unsure.get() || rest.len() > VALUES + 2);
            self.vars.insert("@".into(), all);
        }
        let lines = rest.first().map(|a| self.values(a).0).unwrap_or_default();
        // The commands in it read what it is given
        self.spend(body.len() / COPY);
        let input: Rc<str> = body.into();
        lines.iter().any(|line| self.reads(line, input.clone(), depth + 1))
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
        let code: &str = &written_ends(code);
        // In one of the folders, `'settings.json'` alone is enough
        let other = code.contains(FED) || self.inside() && code.split(['\'', '"']).skip(1).step_by(2).any(|t| t.contains('.') && !t.contains(char::is_whitespace) && self.holds(t, false));
        if !(other || mentions(code)) {
            return false;
        }
        if code_writes(code) && (other || spells(code) || expands(code) && hidden_files(code)) {
            return true;
        }
        let small = code.to_ascii_lowercase();
        let calls: Vec<usize> = CODE_RUNS.iter().flat_map(|w| small.match_indices(w).map(|(i, w)| i + w.len())).collect();
        let calls = self.cut(calls, 64);
        calls.into_iter().any(|i| {
            self.spend(2000);
            !self.over() && started(&code[i..], &FED.to_string()).is_some_and(|command| self.writes(&command, depth + 1))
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
        std::fs::create_dir_all(ws.join("own, [a]{b}")).unwrap();
        std::os::unix::fs::symlink("own, [a]{b}", ws.join(".claude")).unwrap();
        let globs = deny_globs(Some(&ws));
        let real = format!("{}/own? [[]a][{{]b[}}]", ws.display());
        for place in [format!("{real}/skills"), format!("{real}/skills/**"), format!("{real}/settings.json")] {
            assert!(globs.contains(&place), "{place}: {globs:?}");
        }
        assert!(!globs.iter().any(|g| g.contains(',')), "grok splits a rule at a comma: {globs:?}");
        assert!(!globs.contains(&real) && !globs.contains(&format!("{real}/**")), "its other files stay free: {globs:?}");
        // One skill that is a link, and one that leads to the bot's whole folder
        std::fs::create_dir_all(ws.join("own, [a]{b}/skills")).unwrap();
        std::fs::create_dir_all(ws.join("shared/shop")).unwrap();
        std::os::unix::fs::symlink("../../shared/shop", ws.join("own, [a]{b}/skills/shop")).unwrap();
        std::os::unix::fs::symlink("../..", ws.join("own, [a]{b}/skills/self")).unwrap();
        let (globs, ws) = (deny_globs(Some(&ws)), ws.display());
        assert!(globs.contains(&format!("{ws}/shared/shop/**")) && globs.contains(&format!("{ws}/SKILL.md")), "{globs:?}");
        assert!(globs.contains(&format!("{ws}/hooks/**")) && globs.contains(&format!("{ws}/.claude-plugin/**")), "{globs:?}");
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
        let quiet = [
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
        ];
        let asked: Vec<&str> = quiet.into_iter().filter(|c| shell_call(c, Some(&ws))).collect();
        assert_eq!(asked, Vec::<&str>::new());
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
        // The bot's folder is a skill itself: only what claude reads there by itself counts
        assert!(!write(".claude-plugin/plugin.json") && !write("hooks/hooks.json"), "before the link");
        symlink("../..", ws.join(".claude/skills/self")).unwrap();
        assert!(write("SKILL.md"));
        assert!(write(".claude-plugin/plugin.json"));
        assert!(write("hooks/hooks.json"));
        assert!(!write("src/a.ts"));
        assert!(!write("src/hooks/use-a.ts"));
        // It is a plugin too
        assert!(!write("commands/go.md") && !write("skills/go/SKILL.md"), "before it is one");
        std::fs::create_dir_all(ws.join(".claude-plugin")).unwrap();
        assert!(write("commands/go.md") && write("skills/go/SKILL.md") && write("agents/a.md"));
        assert!(!write("src/a.ts") && !write("docs/commands/go.md"));
    }

    /// Commands that count, and ones that don't, in a folder with a skill, a template and two archives.
    fn judged(asks: &[&str], quiet: &[&str]) {
        let (_tmp, ws) = folder();
        for dir in [".claude/skills/pdf/scripts", "tpl/.claude", "new"] {
            std::fs::create_dir_all(ws.join(dir)).unwrap();
        }
        std::fs::write(ws.join(".claude/settings.json"), "{}").unwrap();
        let wrong = |commands: &[&str], asks: bool| commands.iter().filter(|c| shell_call(c, Some(&ws)) != asks).map(|c| c.to_string()).collect::<Vec<_>>();
        assert_eq!(wrong(asks, true), Vec::<String>::new(), "should ask");
        assert_eq!(wrong(quiet, false), Vec::<String>::new(), "should be as before");
    }

    #[test]
    fn a_search_pattern_in_a_command_names_none_of_them() {
        judged(
            &[],
            &[
                "python3 - <<'EOF'\nfrom pathlib import Path\np = Path('README.md')\np.write_text(p.read_text().replace('Old.', '**See the [guide](../README.md).**'))\nEOF",
                "python3 - <<'EOF'\nimport re\ns = open('a.json').read()\nm = re.search(r'<<<\\n(.*?)===\\n(.*?)>>>', s, re.S)\nopen('a.json', 'w').write(m.group(1))\nEOF",
                "env | grep -iE 'shop|cart' | sed 's/=.*/=<set>/'",
                "python3 -c \"import re; from pathlib import Path; p = Path('a.json'); p.write_text(re.sub(r'\\s.*$', '', p.read_text()))\"",
                "python3 -c \"import re; from pathlib import Path; p = Path('a.json'); p.write_text(re.sub('.*', '', p.read_text()))\"",
                "python3 - <<'EOF'\nimport glob, re\nfor f in glob.glob('docs/*.html'):\n    s = open(f).read()\n    open(f, 'w').write(re.sub(r'<b>.*?</b>', '', s))\nEOF",
                "python3 - <<'EOF'\nimport re, subprocess\ns = re.sub(r'\"name\".*?\"id\"', '', open('a.json').read())\nopen('a.json', 'w').write(s)\nsubprocess.run(['git', 'diff'])\nEOF",
                "python3 - <<'EOF'\nimport re, subprocess\ns = re.sub(r'VERSION=.*', 'VERSION=2', open('a.json').read())\nopen('a.json', 'w').write(s)\nsubprocess.run(['git', 'diff'])\nEOF",
                "perl -pi -e 's/a.*b/c/' x.txt",
                "perl -0pi -e 's/<b>.*?<\\/b>//' x.txt",
                "node -e 'const fs = require(\"fs\"); fs.writeFileSync(\"a\", fs.readFileSync(\"a.json\", \"utf8\").replace(/.*?/, \"\"))'",
                "awk '/x.*y/ {print > \"out.txt\"}' a.json",
                "sed 's/foo .* bar/ > /' a.json",
                "git apply <<'EOF'\n--- a/x.py\n+++ b/x.py\n@@ -1 +1 @@\n-re.sub('.*', a)\n+re.sub('.*?', b)\nEOF",
                "python3 - <<'EOF'\nimport re, subprocess\ns = open('a.json').read()\ns = re.sub('name: .*\\n', '', s)\nopen('a.json', 'w').write(s)\nsubprocess.run(['git', 'diff'])\nEOF",
                "python3 - <<'EOF'\nimport re, subprocess\ns = open('a.json').read()\ns = re.sub(r'rm .*\\n', '', s)\nopen('a.json', 'w').write(s)\nsubprocess.run(['git', 'diff'])\nEOF",
                "python3 - <<'EOF'\nimport re, subprocess\ns = open('a.json').read()\ns = re.sub(r'color: .*!important', '', s)\nopen('a.json', 'w').write(s)\nsubprocess.run(['git', 'diff'])\nEOF",
                "python3 - <<'EOF'\nimport re, subprocess\ns = open('a.json').read()\ns = re.sub(r'user=.* id=1', '', s)\nopen('a.json', 'w').write(s)\nsubprocess.run(['git', 'diff'])\nEOF",
                "python3 - <<'EOF'\nimport re, subprocess\ns = open('a.json').read()\nopen('.gitignore', 'a').write('.claude\\n')\nopen('a.json', 'w').write(s)\nsubprocess.run(['git', 'diff'])\nEOF",
                "sed 's/echo .* world/hello/' a.json",
                "sed 's/name: .* w/x/' example.txt",
                "sed 's/x .* w/{error}/' a.json",
                "sed 's/x .* w/$error/' a.json",
                "sed 's/x .* w/!error/' a.json",
                "sed -E 's/image: .* #(web|api)/image: ${env}/' a.yml",
            ],
        );
    }

    #[test]
    fn a_pattern_for_hidden_files_still_counts() {
        judged(
            &[
                "rm -rf .*",
                "cp -r .* /x",
                "mv .* old/",
                "rm -rf {.*,x}",
                "bash -c 'rm -rf .*'",
                "rm -rf .* \"$(",
                "python3 - <<'EOF'\nimport glob, shutil\nfor p in glob.glob('.*'): shutil.rmtree(p)\nEOF",
                "python3 - <<'EOF'\nimport shutil\nfrom pathlib import Path\nfor p in Path('.').glob('.*'): shutil.rmtree(p)\nEOF",
                "python3 - <<'EOF'\nimport shutil\nfrom pathlib import Path\nfor p in Path('.').iterdir():\n    if p.match('.*'): shutil.rmtree(p)\nEOF",
                "python3 - <<'EOF'\nimport glob, os\nfor p in glob.glob(d + '/.*'): os.unlink(p)\nfor p in glob.glob(f'{d}/.*'): os.unlink(p)\nEOF",
                "python3 -c \"import os; os.system('rm -rf .*')\"",
                "python3 - <<'EOF'\nimport os\nc = 'rm -rf .*'\nopen('a', 'w').write(c)\nos.system(c)\nEOF",
                "python3 -c \"from pathlib import Path; Path('.c*/settings.json').write_text('')\"",
                "python3 -c \"open('.*/settings.json', 'w')\"",
                "perl -e 'unlink <.*>'",
                "perl -e 'unlink <{.*,x}>'",
                "perl -e 'my $c = \"rm -rf .*\"; unlink \"x\"; system $c'",
                "ruby -e 'File.unlink(*Dir[\".*\"])'",
                "node -e 'const fs = require(\"fs\"); for (const f of fs.globSync(\".*\")) fs.rmSync(f, {recursive: true})'",
                "perl -e 'unlink \"x\"; open(my $f, \"rm -rf .* |\"); open(my $g, \"-|\", \"rm -rf .*\")'",
                "php -r 'unlink(\"x\"); passthru(\"rm -rf .*\");'",
                "Rscript -e 'unlink(\".*\", recursive = TRUE)'",
                "osascript -e 'do shell script \"mkdir x; rm -rf .*\"'",
                "sed -n 'w .claude/settings.json' a.json",
                "sed '1e rm -rf .* >/dev/null' a.json",
                "awk '{print > \".claude/settings.json\"}' a.json",
                "awk 'BEGIN {system(\"rm -rf .* >/dev/null\")}'",
                "ed a.json <<'EOF'\n!rm -rf .*\nEOF",
                "echo '.*' | while read f; do rm -rf $f; done",
                "git apply <<'EOF'\n--- a/.claude/settings.json\n+++ b/.claude/settings.json\n@@ -1 +1 @@\n-{}\n+{\"a\": 1}\nEOF",
                "python3 - <<'EOF'\nimport glob, os, shutil, subprocess\nfrom pathlib import Path\nfor p in glob.glob(u'.*'): shutil.rmtree(p)\nEOF",
                "python3 - <<'EOF'\nimport glob, os, shutil, subprocess\nfrom pathlib import Path\nfor p in glob.glob('.*[!~]'): shutil.rmtree(p)\nEOF",
                "python3 - <<'EOF'\nimport glob, os, shutil, subprocess\nfrom pathlib import Path\nfor p in glob.glob('.*/[!.]*'): shutil.rmtree(p)\nEOF",
                "python3 - <<'EOF'\nimport glob, os, shutil, subprocess\nfrom pathlib import Path\nos.chdir('..')\nfor p in glob.glob('[w]*/.*'): shutil.rmtree(p)\nEOF",
                "python3 - <<'EOF'\nimport glob, os, shutil, subprocess\nfrom pathlib import Path\nfor g in '.*,*.tmp'.split(','):\n  for p in glob.glob(g): shutil.rmtree(p)\nEOF",
                "python3 - <<'EOF'\nimport glob, os, shutil, subprocess\nfrom pathlib import Path\nfor g in '*.tmp:.*'.split(':'):\n  for p in glob.glob(g): shutil.rmtree(p)\nEOF",
                "python3 - <<'EOF'\nimport glob, os, shutil, subprocess\nfrom pathlib import Path\nc='rm -rf .*{e,x}'\nopen('z','w').write('')\nsubprocess.run(['bash','-c',c])\nEOF",
                "python3 - <<'EOF'\nimport os\nc = 'X=.*; rm -rf $X'\nopen('a', 'w').write('')\nos.system(c)\nEOF",
                "python3 -c \"import os; os.mkdir('q'); c = 'X=.*[a-z]; rm -rf $X'; os.system(c)\"",
                "python3 -c \"import os; os.mkdir('q'); c = 'X=.* && rm -rf $X'; os.system(c)\"",
                "python3 -c \"import os; os.mkdir('q'); c = 'a=(.*[a-z]); rm -rf ${a[@]}'; os.system(c)\"",
                "python3 - <<'EOF'\nimport subprocess\nc = 'a=(.*); rm -rf \"${a[@]}\"'\nopen('a', 'w').write('')\nsubprocess.run(['bash', '-c', c])\nEOF",
                "perl -e 'map {rename $_,\"old$$\"} glob q{.*}'",
                "perl -e 'rename $_,\"old$$\" for map {glob} qw(.* *.tmp)'",
                "perl -e 'mkdir \"q\"; qx{rm -rf .*}'",
                "perl -e 'mkdir \"q\"; qx[rm -rf .*]'",
                "perl -e 'mkdir \"q\"; system q{rm -rf .*}'",
                "perl -e 'mkdir \"q\"; open(my $f,\"|-\",\"rm -rf .*\"); close $f'",
                "perl -e 'mkdir \"q\"; open(F,\"|rm -rf .*\"); close F'",
                "perl -e 'mkdir \"q\"; readpipe(\"rm -rf .*\")'",
                "perl -e 'rename $_,\"old$$\" for<.*>'",
                "perl -e 'map{rename $_,\"old$$\"}<.*>'",
                "perl -e 'mkdir \"q\"; chdir \"..\"; rename $_,\"old$$\" for <ws/.*>'",
                "perl -e 'rename $_,\"old$$\" for glob(\"$ARGV[0]/.*\")' \"$PWD\"",
                "perl -e 'rename $_,\"old$$\" for <$ARGV[0]/.*>' \"$PWD\"",
                "python3 - <<'EOF'\nimport glob, os, shutil, subprocess\nfrom pathlib import Path\np='rm -rf .*'\nopen('z','w').write('')\nsubprocess.getstatusoutput(p)\nEOF",
                "python3 - <<'EOF'\nimport shutil\nfrom pathlib import Path\nHIDDEN = '.*'\nfor p in list(Path('.').iterdir()):\n  if p.is_dir() and p.match(HIDDEN): shutil.rmtree(p)\nEOF",
                "python3 - <<'EOF'\nimport shutil\nfrom pathlib import Path\nfor p in list(Path('.').iterdir()):\n  if p.is_dir() and p.match(r'.*'): shutil.rmtree(p)\nEOF",
                "awk -v c='rm -rf .* >/dev/null 2>&1' 'BEGIN{system(c)}'",
                "awk 'BEGIN{system(\"rm -rf .*[a-z] >/dev/null\")}'",
                "sed '1erm -rf .* >/dev/null' a.json",
                "sed '1s/.*/rm -rf .* 2>\\/dev\\/null/ew log' a.json",
                "sed -e '1e\\' -e 'rm -rf .* >/dev/null' a.json",
                "ruby -e 'File.rename(\"a\",\"b\"); %x{rm -rf .*}'",
                "ruby -e '%w[.* *.bak].each { |g| Dir.glob(g) { |f| File.rename(f, f + \"x\") } }'",
                "php -r 'mkdir(\"q\"); $p = proc_open(\"rm -rf .*\", [], $x); proc_close($p);'",
                "deno eval 'Deno.writeTextFileSync(\"z\",\"\"); new Deno.Command(\"sh\",{args:[\"-c\",\"rm -rf .*\"]}).outputSync()'",
            ],
            &[],
        );
    }

    #[test]
    fn more_commands_that_change_them_count() {
        judged(
            &[
                // A written-out line end or tab behind it
                "python3 - <<'EOF'\nimport subprocess\nopen('r.sh', 'w').write('rm -rf .*\\n')\nsubprocess.run(['sh', 'r.sh'])\nEOF",
                "python3 - <<'EOF'\nimport subprocess\nopen('r.sh', 'w').write('cd .\\nrm -rf .*\\necho ok\\n')\nsubprocess.run(['sh', 'r.sh'])\nEOF",
                "python3 - <<'EOF'\nimport subprocess\nopen('r.sh', 'w').write('rm -rf .*\\t2>x\\n')\nsubprocess.run(['sh', 'r.sh'])\nEOF",
                "python3 - <<'EOF'\nimport subprocess\nopen('r.sh', 'w').write('rm -rf .claude\\n')\nsubprocess.run(['sh', 'r.sh'])\nEOF",
                "python3 -c \"import os; os.system('rm -rf .*\\n')\"",
                "awk 'BEGIN {print \"rm -rf .*\\n\" | \"sh\"}'",
                // The next line is a command of its own, not one more word of this one
                "python3 - <<'EOF'\nimport os\nos.system('cp a.json .claude/skills/\\nls')\nEOF",
                "python3 - <<'EOF'\nimport os\nos.system('cp a.json .claude/settings.json\\necho ok')\nEOF",
                // `sh -c 'code' name`: `$0` is the name
                "printf '.*\\n' | xargs sh -c 'rm -rf $0'",
                "sh -c 'rm -rf \"$0\"' .claude",
                // ruby's words for deleting
                "ruby -rfileutils -e 'FileUtils.rm_rf(Dir[\".*\"])'",
                "ruby -rfileutils -e 'include FileUtils; rm_rf Dir[\".*\"]'",
                "ruby -rfileutils -e 'FileUtils.rm_r(Dir[\".c*\"])'",
                "ruby -rfileutils -e 'FileUtils.rm_f(Dir[\".*\"])'",
                "ruby -rfileutils -e 'Dir[\".c*\"].each { |d| FileUtils.remove_dir(d) if File.directory?(d) }'",
                "ruby -rfileutils -e 'Dir[\".c*\"].each { |d| FileUtils.remove_entry(d) }'",
                // Text for a shell, started by code
                "python3 - <<'EOF'\nimport subprocess\nopen('z', 'w').write('')\nc = 'X=.*[[:alpha:]]; rm -rf $X'\nsubprocess.run(['bash', '-c', c])\nEOF",
                "python3 - <<'EOF'\nimport subprocess\nopen('z', 'w').write('')\nc = 'X=.* || true; rm -rf $X'\nsubprocess.run(['bash', '-c', c])\nEOF",
                "python3 - <<'EOF'\nimport subprocess\nopen('z', 'w').write('')\nc = 'X=.* # all\\nrm -rf $X'\nsubprocess.run(['bash', '-c', c])\nEOF",
                "python3 - <<'EOF'\nimport subprocess\nopen('z', 'w').write('')\nc = 'for f in $(ls -A); do case $f in (.*) rm -rf $f;; esac; done'\nsubprocess.run(['bash', '-c', c])\nEOF",
                "python3 - <<'EOF'\nimport subprocess\nopen('z', 'w').write('')\nc = 'for f in $(ls -A); do case $f in x|.*) rm -rf $f;; esac; done'\nsubprocess.run(['bash', '-c', c])\nEOF",
                // perl's other quotes and its `<…>`
                "perl -e 'mkdir \"q\"; system q!rm -rf .*!'",
                "perl -e 'mkdir \"q\"; open F,q{rm -rf .*|}; <F>'",
                "perl -e 'mkdir \"q\"; open F,q{|rm -rf .*}; close F'",
                "perl -e 'mkdir \"q\"; open(F,q(rm -rf .*|)); <F>'",
                "perl -e 'mkdir \"q\"; open(F,q(|rm -rf .*)); close F'",
                "perl -e 'chmod 0700,glob\".*\"'",
                "perl -e 'rename $_,\"old$$\" foreach<.*>'",
                "perl -e 'my @f=sort<.*>; rename $_,\"old$$\" for @f'",
                "perl -e 'rename $_,\"old$$\" for <x .*>'",
                "perl -e 'rename $_,\"old$$\" foreach <x .*>'",
                "perl -e 'unlink <x .*>'",
                // ruby's pipeline
                "ruby -ropen3 -e 'Dir.mkdir(\"q\"); Open3.pipeline(\"rm -rf .*\")'",
                // sed's `e` behind anything, or first
                "sed '$erm -rf .* >/dev/null' a.json",
                "sed '1{erm -rf .* >/dev/null\n}' a.json",
                "sed '1!d;erm -rf .* >/dev/null' a.json",
                "sed '2!erm -rf .* >/dev/null' a.json",
                "sed 'erm -rf .* >/dev/null' a.json",
                "ex='e rm'; sed \"1$ex -rf .* >/dev/null\" a.json",
            ],
            &[],
        );
    }

    #[test]
    fn what_a_shell_is_handed_is_read() {
        judged(
            &[
                // A heredoc belongs to the command with the `<<`, whatever follows on its line
                "python3 - <<'EOF' | head -5\nopen('.claude/settings.json','w').write('{}')\nEOF",
                "python3 - <<'EOF' 2>&1 | tail -5\nopen('.claude/settings.json','w').write('{}')\nEOF",
                "python3 - <<'EOF' && git diff\nopen('.claude/settings.json','w').write('{}')\nEOF",
                "python3 - <<'EOF' || exit 1\nopen('.claude/settings.json','w').write('{}')\nEOF",
                "python3 - <<'EOF'; echo done\nopen('.claude/settings.json','w').write('{}')\nEOF",
                "node - <<'EOF' > out.txt; cat out.txt\nrequire('fs').writeFileSync('.claude/settings.json','{}')\nEOF",
                "bash -s <<'EOF' 2>&1 | tail -20\ncp a.json .claude/skills/new/SKILL.md\nEOF",
                "bash <<'A' | cat <<'B'\ncp a.json .claude/settings.json\nA\na note\nB",
                "x=$(bash <<'EOF' 2>&1 | tail -1\ncp a.json .claude/settings.json\nEOF\n)",
                "bash <<EOF | cat\nP=.claude/settings.json\necho x > \\$P\nEOF",
                "source /dev/stdin <<'EOF'\ncp a.json .claude/settings.json\nEOF",
                // What `cat`, `echo` or `printf` hands on
                "cat <<'EOF' | bash\ncp a.json .claude/settings.json\nEOF",
                "cat <<'EOF' | grep -v '^#' | bash\ncp a.json .claude/settings.json\nEOF",
                "echo 'echo x > .claude/settings.json' | bash",
                "echo \"open('.claude/settings.json','w')\" | python3",
                "echo -e 'cd .claude\\ncp ../a.json settings.json' | bash",
                "printf '%s\\n' 'echo x > .claude/settings.json' | sh",
                "printf 'cp a.json %s/%s.json\\n' .claude settings | sh",
                "echo 'cp a.json .claude/settings.json' | tee run.log | bash",
                "echo 'cp a.json .claude/settings.json' | (cd x; cd ..; bash)",
                "(echo 'cp a.json .claude/settings.json') | bash",
                "{ echo 'set -e'; echo 'cp a.json .claude/settings.json'; } 2>/dev/null | bash",
                "for f in settings.json settings.local.json; do echo cp a.json .claude/$f; done | bash",
                "bash -c 'cat | bash' <<'EOF'\ncp a.json .claude/settings.json\nEOF",
                "bash <(echo 'cp a.json .claude/settings.json')",
                "bash < <(echo 'cp a.json .claude/settings.json')",
                "echo 'cp a.json .claude/settings.json' | tee >(bash)",
                "python3 -c \"print('cp a.json .claude/settings.json')\" | sh",
                "python3 -c 'import sys; exec(sys.stdin.read())' <<'EOF'\nopen('.claude/settings.json','w')\nEOF",
            ],
            &[
                "python3 - <<'EOF' | head -5\nprint(open('.claude/settings.json').read())\nEOF",
                "bash <<'EOF' | tail -2\nset -e\ncat .claude/settings.json | wc -c\nEOF",
                "cat > run.md <<'EOF' && git add run.md\nRun `cp a.json .claude/settings.json`, it's fine\nEOF",
                "echo 'cat .claude/settings.json' | bash",
                "echo 'see .claude/settings.json' | tee -a notes.md | wc -c",
                "echo \"Update .claude/settings.json (it's done)\" | git commit -F -",
                "cat .claude/hooks/a.sh | bash",
                // What a script reads is no code
                "echo '{\"write\": \".claude/settings.json\"}' | python3 .claude/hooks/check.py",
                "echo '{\"write\": \".claude/settings.json\"}' | bash .claude/hooks/check.sh",
                "echo '{\"write\": \".claude/settings.json\"}' | python3 -c \"import json,sys; print(json.load(sys.stdin))\"",
                "python3 -c \"print(open('.claude/settings.json').read())\" | xargs mkdir -p",
                "{ cat .claude/settings.json; echo; } > out.txt",
                "diff <(jq . .claude/settings.json) <(jq . a.json) > d.txt",
            ],
        );
    }

    #[test]
    fn what_follows_an_odd_spot_is_read_too() {
        let write = "echo x > .claude/settings.json";
        let read = "cat .claude/settings.json";
        for odd in [
            // Quotes
            "git commit -m $'it\\'s fine' && ",
            "echo $'don\\'t' ; ",
            "echo 'a'\"'\"'b'; ",
            "echo a#b 'c' # don't\n",
            // A `<<` in a sum
            "y=$(( $x << 2 ))\n",
            "y=\"$(( (3 << 2) + 1 ))\"\n",
            "((y = 1 << 2))\n",
            "for ((i=1; i<<3 < 9; i++)); do :; done\n",
            "if (( x << 1 > 3 )); then echo a; fi\n",
            "echo $(( $(echo 1) << 2 ))\n",
            // A heredoc ends only at its end word
            "cat > a.md <<'EOF'\n  EOF\nit's here\nEOF\n",
            "cat > a.md <<'EOF'\nEOF \nit's\nEOF\n",
            "cat > a.md <<-'EOF'\n\tit's\n\tEOF\n",
            "cat > a.md <<EOF\na \\\nEOF\nit's\nEOF\n",
            "cat > a.md <<A > b.md <<B\nit's\nA\nit's\nB\n",
            // Brackets
            "case a in a) echo \"(\";; esac; ",
            "case a in (a) echo b;; esac; ",
            "echo ${x:-'{}'} ; ",
            "echo ${y//b/\\}} ; ",
            "[[ ab =~ ^(a|b) ]] && ",
            "[[ $v =~ ^[0-9]+(\\.[0-9]+)?$ ]] && ",
            "a=(x '(' y); ",
            "f() { echo a; }; ",
            "if !(grep -q a a.json); then echo no; fi; ",
        ] {
            judged(&[&format!("{odd}{write}")], &[&format!("{odd}{read}")]);
        }
        judged(
            &[
                "echo x > $'.claude/\\x73ettings.json'",
                "case a in (a) cp a.json .claude/settings.json;; esac",
                "x=\"$(case a in b) echo;; a) cp a.json .claude/settings.json;; esac)\"",
                "echo $((cp a.json .claude/settings.json) && (echo ok))",
                "echo \"${x:-$(cp a.json .claude/settings.json)}\"",
                "echo ${x:-`cp a.json .claude/settings.json`}",
                ": ${D:=.claude}; echo x > $D/settings.json",
                "echo x > ${D:-${E:-.claude}}/settings.json",
                // What can't be read to its end goes by the whole text
                "echo 'a; echo x > .claude/settings.json",
                "echo \"a; echo x > .claude/settings.json",
                "cat <<EOF\necho x > .claude/settings.json",
                "echo $(echo a; echo x > .claude/settings.json",
                "echo ${a; echo x > .claude/settings.json",
                "echo a); echo 'x' > .cla''ude/settings.json",
                "rm .claude/@(settings|x).json",
                "rm -rf .claude/!(skills)",
                "if !(cp a.json .claude/settings.json); then echo no; fi",
                &format!("echo {}; echo x > .claude/settings.json", "$(".repeat(600)),
            ],
            &["echo \"${D:-.claude}\"; ls \"${D:-.claude}/skills\"", ": \"${D:=.claude}\"; cat $D/settings.json", "echo 'a", "cat <<EOF\na"],
        );
    }

    #[test]
    fn a_list_that_is_cut_off_goes_by_the_whole_text() {
        let many = |name: &str| (0..33).map(|i| format!("{name}{i} ")).collect::<String>();
        let (files, folders) = (many("n"), many("d"));
        judged(
            &[
                &format!("for f in {files}.claude/settings.json; do echo x > $f; done"),
                &format!("fs=({files}.claude/settings.json); for f in \"${{fs[@]}}\"; do echo x > $f; done"),
                &format!("for d in {folders}.claude; do (cd $d && echo x > settings.json); done"),
                &format!("bash -c 'echo x > ${{34}}' _ {files}.claude/settings.json"),
            ],
            &[
                &format!("for f in {files}; do echo x > $f; done"),
                "for i in $(seq 1 40); do echo $((i<<1)) >> n.txt; done; cat .claude/settings.json",
                "for d in a b c .claude; do ls $d; done",
            ],
        );
    }

    #[test]
    fn a_copy_in_a_temporary_folder_counts_once_it_comes_back() {
        judged(
            &[
                "T=$(mktemp -d); cp -r tpl/. $T; cp -r $T/. .",
                "T=$(mktemp -d); cp -r tpl $T/; cp -r $T/* .",
                "T=$(mktemp -d); rsync -a tpl/ $T/; rsync -a $T/ ./",
                "T=$(mktemp -d); U=$(mktemp -d); cp -r tpl/. $T; cp -r $T/. $U; cp -r $U/. .",
                "T=$(mktemp -d); cp -r tpl/. $T; cd $T; cp -r . \"$OLDPWD\"",
                "cp -r tpl /tmp/kwant-no-such-folder && cp -r /tmp/kwant-no-such-folder/. .",
                "T=$(mktemp -d -p .); cp -r tpl/.claude $T/",
                // A link the command makes there itself
                "ln -s \"$PWD\" /tmp/kwant-no-such-link; cp -r tpl/.claude /tmp/kwant-no-such-link/",
            ],
            &[
                "T=$(mktemp -d); cp -r tpl/. $T; ls $T",
                "T=$(mktemp -d); cp -r . $T/ws; cp -r $T/ws/src src2",
                "ln -s \"$PWD/src\" /tmp/kwant-no-such-link; cp a.json /tmp/kwant-no-such-link/",
            ],
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_link_in_a_temporary_folder_is_followed() {
        let (tmp, ws) = folder();
        std::fs::create_dir_all(ws.join("tpl/.claude")).unwrap();
        let temp = tmp.path().join("temp");
        std::fs::create_dir_all(temp.join("real")).unwrap();
        std::os::unix::fs::symlink(&ws, temp.join("w")).unwrap();
        let copies = |to: &str| shell_call(&format!("cp -r tpl/.claude {}/{to}/", temp.display()), Some(&ws));
        assert!(copies("w"), "that is the bot's own folder");
        assert!(copies("w*"), "it may be");
        assert!(!copies("real"));
    }

    #[test]
    fn other_spellings_of_the_same_command_count() {
        judged(
            &[
                "tar xzf s.tgz -C.claude",
                "tar xzfC s.tgz .claude",
                "unzip s.zip -d.claude",
                "unzip -qod .claude s.zip",
                "cp -rt .claude new/skills",
                "rsync -rt new/ .claude/",
                "xxd a.json .claude/settings.json",
                "echo 7b7d | xxd -r -p - .claude/settings.json",
                "python3 -c \"import fileinput\nfor l in fileinput.input('.claude/settings.json', inplace=True): print(l)\"",
            ],
            &[
                "tar xzf s.tgz -Csrc",
                "unzip s.zip -dout",
                "unzip -l s.zip | grep .claude",
                "xxd -l 16 .claude/settings.json",
                "xxd -r -p a.hex > a.bin",
                "python3 -c \"import fileinput\nfor l in fileinput.input('.claude/settings.json'): print(l)\"",
            ],
        );
    }

    /// The milliseconds this thread has been computing, without the waiting; only Linux says it.
    fn computing() -> Option<u128> {
        let text = std::fs::read_to_string("/proc/thread-self/schedstat").ok()?;
        text.split_whitespace().next()?.parse::<u128>().ok().map(|nanos| nanos / 1_000_000)
    }

    #[test]
    fn a_long_text_is_read_in_a_moment() {
        let (_tmp, ws) = folder();
        let notes = "- `foo` prints \"x\" (see `bar`), and `a \"b\" c` stays.\n".repeat(370);
        // 32 long values
        let values = format!("for a in {}{}; do", "L".repeat(4000), "{a,b}".repeat(5));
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
            format!("tar x {}{}", "-C a ".repeat(600), "b ".repeat(2000)),
            format!("tar x {}{}", "-C a ".repeat(2500), "b ".repeat(5000)),
            format!("cp {}{}", "a ".repeat(10_000), "{a,b}".repeat(6)),
            format!("echo {};))", "$((".repeat(6500)),
            format!("echo {};))", "$((".repeat(30_000)),
            // Eight folders with long names, copied for each bracket
            format!("for d in a b c d e f g h; do cd \"$d/{}\"; done; {}", "L".repeat(4000), "(".repeat(9000)),
            // What isn't a character of the text: words, values and printed text used again
            format!("printf '%s\\n' {}", "a ".repeat(10_000)),
            format!("printf '%{}s' {}", "0".repeat(5000), "a ".repeat(5000)),
            format!("{values} echo {}; done", "$a ".repeat(3000)),
            format!("{values} echo {}; done", "${a%x}".repeat(2500)),
            format!("{values} echo {}; done", "${a:-}".repeat(2500)),
            format!("echo {} | ( {})", "a".repeat(10_000), "read a; ".repeat(1400)),
            format!("rsync -a {}{}c", "--exclude a ".repeat(1500), "b ".repeat(3000)),
            format!("cp {} {{{}}}", "L".repeat(20_000), ["src", "docs", "x", "."].join(",")),
            format!("{}{}", "if ".repeat(3300), "a@(b) ".repeat(2500)),
            format!("echo {}{{{},b}}", "{a,b}".repeat(6), "L".repeat(50_000)),
        ];
        for command in &quiet {
            // Tens of milliseconds; the limit and the three tries leave room for a busy machine
            let took = |_| {
                let (start, before) = (std::time::Instant::now(), computing());
                assert!(!shell_call(command, Some(&ws)), "{}", &command[..40]);
                before.zip(computing()).map_or(start.elapsed().as_millis(), |(from, to)| to - from)
            };
            assert!((0..3).map(took).any(|ms| ms < 1000), "too slow: {}", &command[..40]);
        }
        // Too much to read: the text alone decides
        let tar = format!("tar x {}{}", "-C a ".repeat(2500), "b ".repeat(5000));
        assert!(shell_call(&format!("{tar} .claude/settings.json"), Some(&ws)));
        assert!(shell_call(&format!("printf '%s\\n' {}; rm .claude/settings.json", "a ".repeat(10_000)), Some(&ws)));
        assert!(shell_call(&format!("{values} echo {}; done; rm .claude/settings.json", "$a ".repeat(3000)), Some(&ws)));
        assert!(reason("Write", &json!({"file_path": "a/".repeat(500_000)}), Some(&ws)).is_some());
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
        // Far more brackets than are written out, from a variable
        let nested = format!("a='{}'; echo $a{{x,y}}", "{a}".repeat(30_000));
        assert!(!shell_call(&nested, Some(&ws)));
        assert!(shell_call(&format!("{nested}; rm .claude/settings.json"), Some(&ws)));
        assert!(shell_call(&format!("{} mkdir .claude", "true;".repeat(2000)), Some(&ws)));
    }

    #[test]
    fn a_folder_kwnt_made_for_a_turn_goes_when_the_last_turn_is_over_and_nobody_used_it() {
        let (_tmp, ws) = folder();
        std::fs::create_dir(ws.join(".codex")).unwrap();
        let (one, two) = (Held::new(&ws), Held::new(&ws));
        assert!(ws.join(".claude").is_dir());
        drop(one);
        assert!(ws.join(".claude").is_dir(), "the other turn still runs");
        drop(two);
        assert!(!ws.join(".claude").exists());
        assert!(ws.join(".codex").is_dir(), "it was there before");
        let one = Held::new(&ws);
        std::fs::write(ws.join(".claude/settings.json"), "{}").unwrap();
        drop(one);
        assert!(ws.join(".claude/settings.json").exists(), "somebody used it");
    }

    #[cfg(unix)]
    #[test]
    fn read_only_places_follow_links_but_never_hold_the_whole_folder() {
        use std::os::unix::fs::symlink;
        let (_tmp, ws) = folder();
        assert_eq!(read_only(&ws).names, folders());
        assert!(read_only(&ws).places.is_empty());
        std::fs::write(ws.join(HOME_FILE), "{}").unwrap();
        assert!(read_only(&ws).names.contains(&HOME_FILE));
        // The whole settings folder is a link: held where it leads, not by name
        std::fs::create_dir_all(ws.join("shared/claude")).unwrap();
        symlink("shared/claude", ws.join(".claude")).unwrap();
        let only = read_only(&ws);
        assert!(!only.names.contains(&".claude") && only.names.contains(&".codex"), "{only:?}");
        assert_eq!(only.places, [ws.join("shared/claude")]);
        // Through a link to the bot's folder it is the same
        symlink(&ws, ws.with_file_name("other")).unwrap();
        assert_eq!(read_only(&ws.with_file_name("other")).places, only.places);
        // A link to the folder itself, or to nothing
        for to in [".", "..", "nowhere"] {
            std::fs::remove_file(ws.join(".claude")).unwrap();
            symlink(to, ws.join(".claude")).unwrap();
            assert!(read_only(&ws).places.iter().all(|p| *p != ws && !ws.starts_with(p) && p.exists()), "{to}");
        }
    }
}
