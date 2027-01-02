//! a-look-counts-after-the-last-step: which sites a turn looked at after the last thing it changed.
//!
//! A bot may keep "It's live." when it checked ([`super::delivery_check`]). A look before the last
//! edit shows the old page, so a step that can change something clears the looks before it, in a
//! turn and across the turns of one delivery. A step nobody can judge (an unknown tool or program)
//! counts as a change.
//!
//! A true "it's live" must not lose its look, so what a bot does around one is known to change
//! nothing: reading and searching, moving around in the browser, sharing a screenshot, waiting,
//! and working on the page it just read (`curl … | python3 -c …`, `curl … -o page.html`).
//!
//! A shell command is read as the shell would, but leniently. A saved step has the whole command on
//! one line (its line breaks became spaces) and may be cut short, so a program's name can also
//! stand after the words of the command before it.

use super::delivery_check::{only_looks, program_only_reads};
use crate::drivers::activity::{changes_files, is_shell_tool, PAGE_OPEN_TOOLS};
use crate::mcp::prod_floor;
use serde_json::Value;

/// The sites looked at since the last change.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SiteLooks {
    /// Their hosts, as [`host_of`] writes them.
    hosts: Vec<String>,
    /// Something was changed: then no look from before these steps counts.
    changed: bool,
}

impl SiteLooks {
    /// Whether a look stands.
    pub fn any(&self) -> bool {
        !self.hosts.is_empty()
    }

    /// Whether a look stands at the site of one of the hosts `named` ([`same_site`]), or anywhere
    /// when the reply names no address.
    pub fn at(&self, named: &[String]) -> bool {
        self.any() && (named.is_empty() || self.hosts.iter().any(|h| named.iter().any(|n| same_site(h, n))))
    }

    /// ...followed by `later` steps.
    pub fn then(&mut self, later: &SiteLooks) {
        if later.changed {
            self.change();
        }
        later.hosts.iter().for_each(|h| self.look(h.clone()));
    }

    fn look(&mut self, host: String) {
        if !self.hosts.contains(&host) {
            self.hosts.push(host);
        }
    }

    fn change(&mut self) {
        self.hosts.clear();
        self.changed = true;
    }
}

/// Tools that read one address, besides [`PAGE_OPEN_TOOLS`]: their step keeps it as its detail.
const FETCH_TOOLS: &[&str] = &["webfetch", "web_fetch", "fetch"];

/// Tools that touch only the chat, the bot's own notes and its plan.
const CHAT_TOOLS: &[&str] = &[
    "share_file", "ask_user", "update_plan", "todo_list", "exitplanmode", "toolsearch", "skill", "use_skill", "skill_get", "memory_add",
    "memory_update", "memory_remove", "idea_drop", "note_tool", super::team_rules::TOOL, "watch_video", "connection_suggest", "mcp_suggest",
];

/// The sites a turn's saved activity (`{"steps": [...]}`) looked at after its last change. A step
/// keeps no output, so this says the bot looked, never what it saw.
pub fn looks_in(activity: Option<&Value>) -> SiteLooks {
    let mut looks = SiteLooks::default();
    let mut all = SiteLooks::default();
    // Where the bot's browser is, for a reload
    let mut page: Option<String> = None;
    let steps = activity.and_then(|a| a["steps"].as_array()).map(Vec::as_slice).unwrap_or_default();
    for step in steps.iter().filter(|s| s["kind"] == "tool") {
        let Some(tool) = step["tool"].as_str() else { continue };
        let status = step["status"].as_str().unwrap_or("");
        // It never ran
        if matches!(status, "declined" | "unanswered" | "rehearsed") {
            continue;
        }
        let worked = matches!(status, "ok" | "done");
        // A failed step's detail is why it failed
        let detail = step["detail"].as_str().filter(|d| worked && !d.trim().is_empty());
        let mut own = SiteLooks::default();
        let lower = tool.rsplit("__").next().unwrap_or(tool).to_ascii_lowercase();
        let bare = lower.trim_start_matches("agent_");
        if is_shell_tool(tool) {
            let title = step["title"].as_str().unwrap_or("");
            let title = title.strip_prefix("Running ").unwrap_or(title).trim().trim_matches('`');
            read_command(detail.unwrap_or(title), &mut own, 0);
            if !worked {
                own.hosts.clear();
            }
        } else if PAGE_OPEN_TOOLS.contains(&bare) {
            if worked {
                page = detail.and_then(site_in);
                own.hosts.extend(page.clone());
            }
        } else if FETCH_TOOLS.contains(&bare) {
            own.hosts.extend(detail.and_then(site_in));
        } else if matches!(bare, "browser_reload" | "reload") {
            own.hosts.extend(page.clone().filter(|_| worked));
        } else {
            // A click or typing is using the page; an upload can be how a site goes out
            let browses = bare.starts_with("browser_") && !bare.contains("upload");
            own.changed = !(browses || only_looks(tool) || CHAT_TOOLS.contains(&bare));
        }
        looks.then(&own);
        own.hosts.into_iter().for_each(|h| all.look(h));
    }
    // A very long turn keeps only its first steps: whether it looked again at the end isn't known,
    // so any look of it counts
    if !looks.any() && activity.is_some_and(|a| a["dropped"].as_u64().unwrap_or(0) > 0) {
        looks.hosts = all.hosts;
    }
    looks
}

/// Whether `step` ended ok and can have changed something beyond the bot's own files: anything that
/// ends a look ([`looks_in`]) but an edit of a file.
pub fn did_something(step: &Value) -> bool {
    matches!(step["status"].as_str(), Some("ok" | "done"))
        && !step["tool"].as_str().is_some_and(changes_files)
        && looks_in(Some(&serde_json::json!({ "steps": [step] }))).changed
}

/// Whether `step` ran but failed, was stopped or didn't end, and could have changed something beyond
/// the bot's own files ([`did_something`]).
pub fn failed_change(step: &Value) -> bool {
    !matches!(step["status"].as_str(), Some("ok" | "done" | "waiting"))
        && !step["tool"].as_str().is_some_and(changes_files)
        && looks_in(Some(&serde_json::json!({ "steps": [step] }))).changed
}

/// The host of `address`, lowercased and without `www.`; `None` when it isn't an http address.
pub fn host_of(address: &str) -> Option<String> {
    if !address.starts_with("http://") && !address.starts_with("https://") {
        return None;
    }
    let url = url::Url::parse(address).ok()?;
    let host = url.host_str()?.trim_end_matches('.').to_ascii_lowercase();
    (!host.contains(['$', '{'])).then(|| host.strip_prefix("www.").unwrap_or(&host).to_string())
}

/// Whether hosts `a` and `b` are one site: `example.com` and its `api.example.com`, never two names
/// on shared hosting ([`crate::db::human_steps::registrable_domain`]).
fn same_site(a: &str, b: &str) -> bool {
    let site = |host: &str| crate::db::human_steps::registrable_domain(&format!("https://{host}/"));
    a == b || site(a).is_some_and(|s| Some(s) == site(b))
}

/// The host of the address `text` starts with, when it is outside this machine and its private
/// network.
fn site_in(text: &str) -> Option<String> {
    let host = host_of(text.trim())?;
    let outside = match url::Url::parse(text.trim()).ok()?.host()? {
        url::Host::Domain(_) => host.rsplit_once('.').is_some_and(|(_, last)| !["localhost", "local", "internal", "test"].contains(&last)),
        url::Host::Ipv4(ip) => !(ip.is_loopback() || ip.is_private() || ip.is_link_local() || ip.is_unspecified()),
        url::Host::Ipv6(_) => false,
    };
    outside.then_some(host)
}

// ── Shell commands ──

/// One word of a command, quotes removed.
#[derive(Debug, Default)]
struct Word {
    text: String,
    quoted: bool,
}

/// What stands between two `;`, `&&`, `|` and the like.
#[derive(Debug, Default)]
struct Part {
    words: Vec<Word>,
    /// The commands in its `$(…)`, which run first.
    inner: Vec<Part>,
    /// It reads what the part before it printed (`|`).
    piped: bool,
    /// It writes its output to a file that isn't a temporary one.
    file: bool,
}

/// Deepest `$(…)` and `bash -c` read; anything deeper counts as a change.
const MAX_DEPTH: usize = 6;

struct Reader {
    chars: Vec<char>,
    at: usize,
}

impl Reader {
    fn peek(&self, ahead: usize) -> Option<char> {
        self.chars.get(self.at + ahead).copied()
    }

    fn lines_follow(&self) -> bool {
        self.chars[self.at.min(self.chars.len())..].contains(&'\n')
    }

    /// The parts up to `close` (the end of a `$(…)`), or to the end.
    fn parts(&mut self, close: Option<char>, depth: usize) -> Vec<Part> {
        let mut out = vec![Part::default()];
        let mut word: Option<Word> = None;
        // The next word is a file the output goes to
        let mut to_file = false;
        let mut comment = false;
        let mut heredoc: Option<String> = None;
        fn end_word(out: &mut [Part], word: &mut Option<Word>, to_file: &mut bool) {
            let (Some(w), Some(part)) = (word.take(), out.last_mut()) else { return };
            if std::mem::take(to_file) {
                part.file |= !(temporary(&w.text) || w.text.starts_with("/dev/"));
            } else {
                part.words.push(w);
            }
        }
        while let Some(c) = self.peek(0) {
            let ends_word = c.is_whitespace() || ";&|()<>".contains(c);
            if ends_word {
                end_word(&mut out, &mut word, &mut to_file);
            }
            // The text of a `<<EOF` starts on the next line; where line breaks are gone, right
            // after the command's own `> file`
            if heredoc.is_some() && !to_file && (c == '\n' || (!c.is_whitespace() && c != '>' && word.is_none() && !self.lines_follow())) {
                if "|&;".contains(c) {
                    // What takes the text can't be told from the text
                    out.last_mut().into_iter().for_each(|p| p.file = true);
                }
                self.skip_text(&heredoc.take().unwrap_or_default());
                out.push(Part::default());
                continue;
            }
            self.at += 1;
            if Some(c) == close && !(comment && c == ')') {
                break;
            }
            match c {
                '(' | ')' if comment => {}
                '\n' | ';' | '(' | ')' => {
                    comment = false;
                    out.push(Part::default());
                }
                '&' if self.peek(0) == Some('>') => {}
                '&' | '|' => {
                    comment = false;
                    let double = self.peek(0) == Some(c);
                    if double || (c == '|' && self.peek(0) == Some('&')) {
                        self.at += 1;
                    }
                    out.push(Part { piped: c == '|' && !double, ..Default::default() });
                }
                '<' if self.peek(0) == Some('<') && self.peek(1) == Some('<') => self.at += 2,
                '<' if self.peek(0) == Some('<') => {
                    self.at += 1;
                    heredoc = Some(self.delimiter());
                }
                '<' | '>' if self.peek(0) == Some('(') && depth < MAX_DEPTH => {
                    self.at += 1;
                    let inner = self.parts(Some(')'), depth + 1);
                    if let Some(p) = out.last_mut() {
                        p.inner.extend(inner);
                    }
                    word = Some(Word { text: "$()".into(), quoted: true });
                }
                '<' => {}
                '>' => {
                    // `2>`: the number is no word
                    if self.chars.get(self.at.wrapping_sub(2)).is_some_and(char::is_ascii_digit) {
                        if let Some(p) = out.last_mut().filter(|p| p.words.last().is_some_and(|w| w.text.chars().all(|c| c.is_ascii_digit()))) {
                            p.words.pop();
                        }
                    }
                    if matches!(self.peek(0), Some('>' | '|')) {
                        self.at += 1;
                    }
                    if self.peek(0) == Some('&') {
                        self.at += 1;
                        while self.peek(0).is_some_and(|c| c.is_ascii_digit() || c == '-') {
                            self.at += 1;
                        }
                    } else {
                        to_file = true;
                    }
                }
                c if c.is_whitespace() => {}
                '#' if word.is_none() => {
                    if self.lines_follow() {
                        while self.peek(0).is_some_and(|c| c != '\n') {
                            self.at += 1;
                        }
                    } else {
                        comment = true;
                        word = Some(Word { text: "#".into(), quoted: false });
                    }
                }
                // A line continuation, also with its line break gone
                '\\' if self.peek(0).is_none_or(char::is_whitespace) => {
                    end_word(&mut out, &mut word, &mut to_file);
                    self.at += 1;
                }
                '\'' | '"' if comment => {}
                '`' if comment => {}
                _ => {
                    let w = word.get_or_insert_default();
                    match c {
                        '\\' => {
                            w.text.extend(self.peek(0));
                            self.at += 1;
                        }
                        '\'' => {
                            w.quoted = true;
                            while let Some(c) = self.peek(0) {
                                self.at += 1;
                                if c == '\'' {
                                    break;
                                }
                                w.text.push(c);
                            }
                        }
                        '"' => {
                            w.quoted = true;
                            while let Some(c) = self.peek(0) {
                                self.at += 1;
                                match c {
                                    '"' => break,
                                    '\\' => {
                                        w.text.extend(self.peek(0));
                                        self.at += 1;
                                    }
                                    '$' | '`' => self.substitution(c, w, &mut out, depth),
                                    c => w.text.push(c),
                                }
                            }
                        }
                        '$' | '`' => self.substitution(c, w, &mut out, depth),
                        c => w.text.push(c),
                    }
                }
            }
        }
        end_word(&mut out, &mut word, &mut to_file);
        out.retain(|p| !p.words.is_empty() || !p.inner.is_empty() || p.file);
        out
    }

    /// After a `$` or a backtick: the commands of `$(…)` or `` `…` `` go into the last part's
    /// `inner`, and `$()` stands for what they print. A plain `$` is itself.
    fn substitution(&mut self, c: char, w: &mut Word, out: &mut [Part], depth: usize) {
        let close = match (c, self.peek(0), self.peek(1)) {
            // `$((1 + 2))`
            ('$', Some('('), Some('(')) => {
                while self.peek(0).is_some() && !(self.peek(0) == Some(')') && self.peek(1) == Some(')')) {
                    self.at += 1;
                }
                self.at += 2;
                None
            }
            ('$', Some('('), _) if depth < MAX_DEPTH => {
                self.at += 1;
                Some(')')
            }
            ('`', ..) if depth < MAX_DEPTH => Some('`'),
            _ => None,
        };
        w.text.push('$');
        if let (Some(close), Some(part)) = (close, out.last_mut()) {
            w.text.push_str("()");
            part.inner.extend(self.parts(Some(close), depth + 1));
        }
    }

    /// The word after `<<`, which ends the text.
    fn delimiter(&mut self) -> String {
        let mut word = String::new();
        while let Some(c) = self.peek(0) {
            if (c.is_whitespace() && !word.is_empty()) || ";|&<>)".contains(c) {
                break;
            }
            self.at += 1;
            if !(c.is_whitespace() || "-'\"\\".contains(c) && (c != '-' || word.is_empty())) {
                word.push(c);
            }
        }
        word
    }

    /// Past the text of a `<<EOF` and the word that ends it.
    fn skip_text(&mut self, end: &str) {
        let end: Vec<char> = end.chars().collect();
        let alone = |i: usize| {
            self.chars[i..].starts_with(&end)
                && (i == 0 || self.chars[i - 1].is_whitespace())
                && self.chars.get(i + end.len()).is_none_or(|c| c.is_whitespace() || ")\"`;&|".contains(*c))
        };
        let found = if end.is_empty() { None } else { (self.at..self.chars.len()).find(|&i| alone(i)) };
        self.at = found.map_or(self.chars.len(), |i| i + end.len());
    }
}

/// Whether a file at `path` is a temporary one.
fn temporary(path: &str) -> bool {
    ["/tmp/", "/private/tmp/", "/var/tmp/", "$TMP", "${TMP", "$(mktemp"].iter().any(|t| path.starts_with(t))
}

/// Reads `command` into `looks`: what it looked at and changed, in order. `bash -c` is read too.
fn read_command(command: &str, looks: &mut SiteLooks, depth: usize) {
    let cut = command.ends_with('…');
    let parts = Reader { chars: command.chars().collect(), at: 0 }.parts(None, depth);
    let at_the_page = judge(&parts, looks, depth);
    // What a cut hides counts as a change, unless the command is cut while it works on the page
    if cut && !at_the_page {
        looks.change();
    }
}

/// Reads `parts` into `looks`; whether the last one is part of a look.
fn judge(parts: &[Part], looks: &mut SiteLooks, depth: usize) -> bool {
    // The pipe so far reads a site
    let mut page = false;
    for part in parts {
        let inside = judge(&part.inner, looks, depth);
        page = inside || (part.piped && page);
        let mut words = &part.words[..];
        while !words.is_empty() {
            let (statement, rest) = first_statement(words);
            words = rest;
            match read_statement(statement, page, looks, depth) {
                Did::Looked(hosts) => {
                    hosts.into_iter().for_each(|h| looks.look(h));
                    page = true;
                }
                Did::Read => {}
                Did::Changed => {
                    looks.change();
                    page = false;
                }
            }
        }
        // `curl … > page.html` keeps the page it read
        if part.file && !page {
            looks.change();
        }
    }
    page
}

enum Did {
    Looked(Vec<String>),
    Read,
    Changed,
}

/// Words before a program that leave it the program.
const BEFORE_A_PROGRAM: &[&str] = &[
    "sudo", "command", "exec", "time", "nohup", "env", "if", "then", "elif", "else", "while", "until", "do", "!", "{", "}", "done", "fi", "esac",
];

/// Programs that reach out or change things, known by name wherever they stand: a saved command
/// has lost its line breaks ("cd app npm run build").
const DOERS: &[&str] = &[
    "curl", "wget", "git", "gh", "glab", "npm", "npx", "pnpm", "yarn", "bun", "bunx", "deno", "node", "python", "python3", "pip", "pip3", "uv",
    "poetry", "ruby", "bundle", "rails", "rake", "php", "composer", "perl", "cargo", "go", "make", "gradle", "mvn", "dotnet", "docker",
    "docker-compose", "podman", "kubectl", "helm", "terraform", "fly", "flyctl", "vercel", "netlify", "wrangler", "firebase", "heroku", "railway",
    "gcloud", "aws", "az", "ssh", "scp", "rsync", "sftp", "cp", "mv", "rm", "mkdir", "touch", "chmod", "chown", "ln", "tee", "patch", "tar", "unzip",
    "bash", "sh", "zsh", "systemctl", "pm2", "psql", "mysql", "sqlite3",
];

/// Programs that change nothing, besides [`program_only_reads`]'s.
const HARMLESS: &[&str] = &[
    "#", "sleep", "wait", "exit", "return", "break", "continue", "set", "export", "local", "read", "for", "case", "[[", ":", "mktemp", "seq", "dig",
    "nslookup", "host", "ping", "openssl", "lsof", "netstat", "curl", "wget",
];

/// Programs that work on a page they are given, besides [`program_only_reads`]'s and
/// [`INTERPRETERS`].
const PAGE_READERS: &[&str] = &[
    "tee", "xmllint", "html2text", "pup", "htmlq", "base64", "iconv", "gunzip", "zcat", "strings", "hexdump", "xxd", "od", "shasum", "sha1sum",
    "cksum", "md5", "tac", "rev", "fold", "fmt", "paste", "comm", "bat",
];
const INTERPRETERS: &[&str] = &["python", "python3", "node", "perl", "ruby", "php", "deno", "bun"];
const SHELLS: &[&str] = &["bash", "sh", "zsh", "dash"];
/// What inline code (`python3 -c '…'`) says when it does more than read.
const CODE_DOES: &[&str] =
    &["write", "'w'", "\"w\"", "'a'", "\"a\"", "system", "subprocess", "exec", "spawn", "popen", "post", "put(", "delete", "remove", "unlink", "rename", "copy"];

/// Where the program of `words` stands, past [`BEFORE_A_PROGRAM`], `NAME=value` and `timeout 20`.
fn program_at(words: &[Word]) -> usize {
    let assigns = |w: &str| w.split_once('=').is_some_and(|(n, _)| !n.is_empty() && n.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'));
    let mut i = 0;
    while let Some(w) = words.get(i) {
        let waits = matches!(w.text.as_str(), "timeout" | "nice");
        if waits {
            i += 1;
            while words.get(i).is_some_and(|w| w.text.starts_with('-') || w.text.starts_with(|c: char| c.is_ascii_digit())) {
                i += 1;
            }
        } else if assigns(&w.text) || (!w.quoted && BEFORE_A_PROGRAM.contains(&w.text.as_str())) {
            i += 1;
        } else {
            break;
        }
    }
    i
}

fn name(word: &Word) -> &str {
    word.text.rsplit('/').next().unwrap_or(&word.text)
}

/// The first command of `words` and what follows it. In one part there is more than one only where
/// a line break was lost.
fn first_statement(words: &[Word]) -> (&[Word], &[Word]) {
    let at = program_at(words);
    let Some(program) = words.get(at) else { return (words, &[]) };
    let after = |keep: &dyn Fn(&Word) -> bool| words[at + 1..].iter().take_while(|w| keep(w)).count() + at + 1;
    let end = match name(program) {
        // Programs that take one word
        "cd" | "pushd" | "sleep" => after(&|w| w.text.starts_with('-')) + 1,
        "set" => after(&|w| w.text.starts_with(['-', '+']) || w.text == "pipefail"),
        "export" => after(&|w| w.text.contains('=')),
        reader @ ("curl" | "wget") => at + 1 + reader_args(reader, &words[at + 1..]),
        _ => words[at + 1..].iter().position(|w| !w.quoted && (w.text == "#" || DOERS.contains(&name(w)))).map_or(words.len(), |n| at + 1 + n),
    };
    words.split_at(end.min(words.len()))
}

/// Long options of `curl` and `wget` whose value is the next word. `--url` isn't one here: its
/// value is an address to read.
const LONG_VALUES: &[&str] = &[
    "header", "user-agent", "referer", "cookie", "cookie-jar", "output", "output-dir", "output-document", "directory-prefix", "user", "password",
    "proxy", "write-out", "max-time", "connect-timeout", "timeout", "tries", "wait", "retry", "retry-delay", "retry-max-time", "resolve",
    "connect-to", "request", "method", "range", "cacert", "cert", "key", "config", "data", "data-raw", "data-binary", "data-urlencode", "json",
    "form", "form-string", "upload-file", "body-data", "body-file", "post-data", "post-file", "interface", "max-redirs",
];

/// Whether the value of option `arg` of `reader` is the next word.
fn takes_the_next(reader: &str, arg: &str) -> bool {
    if let Some(long) = arg.strip_prefix("--") {
        return LONG_VALUES.contains(&long);
    }
    let valued = if reader == "curl" { "AbcCdDeEFHKmoPQrtTuUwxXyYz" } else { "aABDeiIloOPQRtTUwX" };
    // `-o file`, `-sSo file`; not `-XPOST`, `-qO-`
    arg.strip_prefix('-').is_some_and(|short| short.find(|c| valued.contains(c)).is_some_and(|at| at + 1 == short.len()))
}

/// How many of `words` are the arguments of `curl` or `wget`: a bare word that is no option's value
/// and no address starts the next command ("curl https://example.com git push").
fn reader_args(reader: &str, words: &[Word]) -> usize {
    let mut i = 0;
    while let Some(w) = words.get(i) {
        if w.text.len() > 1 && w.text.starts_with('-') {
            i += if takes_the_next(reader, &w.text) { 2 } else { 1 };
        } else if w.quoted || w.text == "localhost" || (w.text.contains(['.', ':', '$']) && !w.text.starts_with(['.', '/', '~'])) {
            i += 1;
        } else {
            break;
        }
    }
    i.min(words.len())
}

/// The sites in the arguments of `curl` or `wget`: no option's value ("-H 'Referer: https://…'").
fn sites_read(reader: &str, args: &[&str]) -> Vec<String> {
    let mut i = 0;
    let mut hosts = Vec::new();
    while let Some(arg) = args.get(i) {
        i += if takes_the_next(reader, arg) { 2 } else { 1 };
        hosts.extend(site_in(arg.strip_prefix("--url=").unwrap_or(arg)));
    }
    hosts
}

/// Whether `curl` or `wget` arguments send something instead of only reading: a body, a form, an
/// upload, or a method other than GET and HEAD.
fn sends(reader: &str, args: &[&str]) -> bool {
    let reads = |method: &str| matches!(method.trim_matches(['\'', '"', '=']), "GET" | "HEAD");
    args.iter().enumerate().any(|(i, arg)| {
        if let Some(long) = arg.strip_prefix("--") {
            return match long.strip_prefix("request").or_else(|| long.strip_prefix("method")) {
                Some("") => !args.get(i + 1).is_some_and(|m| reads(m)),
                Some(method) if method.starts_with('=') => !reads(method),
                _ => ["data", "json", "form", "upload", "post", "body"].iter().any(|p| long.starts_with(p)),
            };
        }
        // wget sends only with long options: its `-T 10` is a timeout
        let Some(short) = arg.strip_prefix('-').filter(|_| reader == "curl") else { return false };
        match short.split_once('X') {
            Some((_, "")) => !args.get(i + 1).is_some_and(|m| reads(m)),
            Some((_, method)) => !reads(method),
            None => short.contains(['d', 'F', 'T']),
        }
    })
}

/// What one command did. `page`: it was given a page a command before it read.
fn read_statement(words: &[Word], page: bool, looks: &mut SiteLooks, depth: usize) -> Did {
    let words = &words[program_at(words)..];
    let Some((program, args)) = words.split_first() else { return Did::Read };
    let (program, args) = (name(program), args.iter().map(|w| w.text.as_str()).collect::<Vec<_>>());
    let code = |flags: &[&str]| args.iter().position(|a| flags.contains(a)).and_then(|i| args.get(i + 1)).copied();
    let reads = match program {
        "curl" | "wget" => {
            if sends(program, &args) {
                return Did::Changed;
            }
            let hosts = sites_read(program, &args);
            if !hosts.is_empty() {
                return Did::Looked(hosts);
            }
            true
        }
        shell if SHELLS.contains(&shell) => match code(&["-c", "-lc", "-ec"]) {
            Some(script) if depth < MAX_DEPTH => {
                let mut own = SiteLooks::default();
                read_command(script, &mut own, depth + 1);
                looks.then(&own);
                true
            }
            _ => false,
        },
        "gh" => match args.as_slice() {
            ["api", rest @ ..] => !rest.iter().any(|a| ["-X", "-f", "-F", "--method", "--field", "--raw-field", "--input"].iter().any(|p| a.starts_with(p))),
            [_, verb, ..] => ["view", "list", "status", "checks", "diff", "watch"].contains(verb),
            _ => false,
        },
        "docker" | "podman" | "docker-compose" | "systemctl" => {
            let verb = args.iter().find(|a| !a.starts_with('-') && **a != "compose");
            verb.is_some_and(|v| ["ps", "logs", "images", "inspect", "status", "is-active"].contains(v))
        }
        i if INTERPRETERS.contains(&i) => {
            // `curl … | python3 -` runs what it read
            let given = page && args.first().is_some_and(|a| *a != "-");
            let only_reads = |code: &str| !CODE_DOES.iter().any(|w| code.to_lowercase().contains(w));
            given || args.starts_with(&["-m", "json.tool"]) || code(&["-c", "-e", "-p", "-r"]).is_some_and(only_reads)
        }
        "rm" | "mkdir" | "touch" | "cp" | "mv" => args.iter().filter(|a| !a.starts_with('-')).all(|a| temporary(a)),
        p => p.starts_with('-') || HARMLESS.contains(&p) || program_only_reads(p, &args) || (page && PAGE_READERS.contains(&p)),
    };
    if reads { Did::Read } else { Did::Changed }
}

// ── The project's own upload ──

/// Words in a script's file name that say it puts the project's work out, besides the production
/// floor's [`prod_floor::SHIP_WORDS`]. They only back a sentence: the floor asks nothing for them.
const PUT_OUT_WORDS: &[&str] = &["upload", "publish"];

/// ...and words that say it only checks one ("test_upload.py").
const CHECK_WORDS: &[&str] = &["test", "tests", "spec", "check", "verify"];

/// Arguments with which a script puts nothing out.
const NOTHING_GOES_OUT: &[&str] = &["--help", "-h", "--dry-run", "--dryrun", "--check"];

/// ...and those that do only without a value: `--version 6` names what goes out.
const NOTHING_ALONE: &[&str] = &["--version", "--list"];

/// Words a program's name after them is only a text for: "grep python3 tools/upload.py",
/// "# python3 tools/upload.py".
const BEFORE_A_TEXT: &[&str] = &["grep", "egrep", "fgrep", "rg", "ag", "echo", "printf", "which", "type", "whereis", "man", "command", "#"];

/// Whether `command` runs a script of the project that puts its work out, by the script's file name:
/// `python3 tools/upload.py --all`, `node scripts/publish.js`, `./upload.sh`. Reading, adding or
/// importing one runs nothing. A name the saved command is cut in isn't known.
pub fn runs_own_upload(command: &str) -> bool {
    runs_upload(command, 0)
}

fn runs_upload(command: &str, depth: usize) -> bool {
    let mut any = false;
    each_run(command, depth, &mut |words| any |= statement_uploads(words, depth));
    any
}

/// Gives `see` each command that `command` runs, from its program on: not one that is only a text
/// ([`BEFORE_A_TEXT`]) or has `DRY_RUN=1` in front.
fn each_run(command: &str, depth: usize, see: &mut dyn FnMut(&[Word])) {
    each_run_in(&Reader { chars: command.chars().collect(), at: 0 }.parts(None, depth), see);
}

fn each_run_in(parts: &[Part], see: &mut dyn FnMut(&[Word])) {
    for part in parts {
        let mut words = &part.words[..];
        let mut only_text = false;
        while !words.is_empty() {
            let (statement, rest) = first_statement(words);
            words = rest;
            let (before, command) = statement.split_at(program_at(statement));
            if !only_text && !before.iter().any(|w| dry_run(&w.text)) {
                see(command);
            }
            let last = statement.iter().rfind(|w| !w.text.starts_with('-'));
            only_text = last.is_some_and(|w| !w.quoted && BEFORE_A_TEXT.contains(&name(w)));
        }
        each_run_in(&part.inner, see);
    }
}

/// Whether `word` is `DRY_RUN=1` or the like.
fn dry_run(word: &str) -> bool {
    let set = |v: &str| !matches!(v.to_ascii_lowercase().as_str(), "" | "0" | "false" | "no");
    word.split_once('=').is_some_and(|(n, v)| matches!(n.to_ascii_uppercase().as_str(), "DRY_RUN" | "DRYRUN") && set(v))
}

/// Whether one command, from its program on, runs such a script.
fn statement_uploads(words: &[Word], depth: usize) -> bool {
    let Some((program, args)) = words.split_first() else { return false };
    let args: Vec<&str> = args.iter().map(|w| w.text.as_str()).collect();
    if let Some(code) = shell_code(program, &args) {
        return depth < MAX_DEPTH && runs_upload(code, depth + 1);
    }
    script_run(program, &args).is_some_and(|s| !s.ends_with('…') && named_for_going_out(s) && !only_parses(name(program), &args, s))
        && !puts_nothing_out(&args)
}

/// The code of `bash -c '…'`.
fn shell_code<'a>(program: &Word, args: &[&'a str]) -> Option<&'a str> {
    let at = args.iter().position(|a| ["-c", "-lc", "-ec"].contains(a)).filter(|_| SHELLS.contains(&name(program)))?;
    Some(args.get(at + 1).copied().unwrap_or(""))
}

/// The script a command runs: `bash x.sh`, `python3 x.py`, `./x.sh`.
fn script_run<'a>(program: &'a Word, args: &[&'a str]) -> Option<&'a str> {
    if SHELLS.contains(&name(program)) {
        return prod_floor::first_operand(args, &["-o", "+o", "-O", "+O"]);
    }
    let by_path = program.text.contains('/') || [".sh", ".py", ".rb", ".js"].iter().any(|end| program.text.ends_with(end));
    prod_floor::interpreter_script(name(program), args).or(by_path.then_some(program.text.as_str()))
}

/// Whether an argument says that nothing goes out ([`NOTHING_GOES_OUT`], [`NOTHING_ALONE`]).
fn puts_nothing_out(args: &[&str]) -> bool {
    args.iter().enumerate().any(|(i, a)| {
        NOTHING_GOES_OUT.contains(a) || (NOTHING_ALONE.contains(a) && args.get(i + 1).is_none_or(|next| next.starts_with('-')))
    })
}

/// Whether the flags before `script` only have it parsed: `bash -n`, `bash -x -n`, `node -c`, `ruby -wc`.
fn only_parses(program: &str, args: &[&str], script: &str) -> bool {
    args.iter().take_while(|a| **a != script).any(|a| match program {
        shell if SHELLS.contains(&shell) => a.starts_with('-') && !a.starts_with("--") && a.contains('n'),
        "node" | "nodejs" => *a == "-c",
        "ruby" => matches!(*a, "-c" | "-wc" | "-cw"),
        _ => false,
    })
}

/// The words in `text` (a command or a tool's name) for putting something out: `upload` in "make
/// upload" and in "python3 tools/upload.py", `push` in "git push".
pub fn going_out_words(text: &str) -> Vec<String> {
    let goes_out = |w: &String| w == "push" || PUT_OUT_WORDS.contains(&w.as_str()) || prod_floor::SHIP_WORDS.contains(&w.as_str());
    let names = text.split_whitespace().filter(|t| *t == "push" || named_for_going_out(t));
    names.flat_map(|t| prod_floor::words(t.rsplit('/').next().unwrap_or(t))).filter(goes_out).collect()
}

/// Programs that run a task or a file they are given, besides the scripts [`script_run`] knows:
/// "npm run publish", "npx tsx tools/publish.ts", "docker exec app ./upload.sh". A program held in a
/// variable is one too: "$PY tools/upload.py".
const RUNNERS: &[&str] = &[
    "npm", "npx", "pnpm", "yarn", "bun", "bunx", "deno", "tsx", "uv", "uvx", "poetry", "pipenv", "twine", "cargo", "gem", "composer", "php", "perl",
    "docker", "podman", "docker-compose", "butler", "source", ".",
];

/// ...and words after one that say it runs none of what it names next: "npm install upload-kit", "uv
/// run ruff check tools/upload.py".
const RUNS_NONE: &[&str] = &[
    "install", "add", "i", "remove", "uninstall", "build", "cp", "tag", "logs", "view", "test", "lint", "check", "fmt", "format", "black", "ruff", "mypy",
    "eslint", "prettier", "tsc", "pytest", "jest", "vitest",
];

/// Programs that run each task they are given, whatever its name: "make build upload".
const MAKERS: &[&str] = &["make", "just", "task", "mage", "rake"];

/// The words for putting something out ([`going_out_words`]) in what `command` runs, not in what it
/// only names: none in "git add tools/upload.py", "git commit -m 'Fix the upload'" or
/// "python3 tools/upload.py --dry-run".
pub fn going_out_runs(command: &str) -> Vec<String> {
    runs_out(command, 0)
}

fn runs_out(command: &str, depth: usize) -> Vec<String> {
    let mut kinds = Vec::new();
    each_run(command, depth, &mut |words| kinds.extend(statement_runs_out(words, depth)));
    kinds
}

fn statement_runs_out(words: &[Word], depth: usize) -> Vec<String> {
    let Some((program, rest)) = words.split_first() else { return Vec::new() };
    let args: Vec<&str> = rest.iter().map(|w| w.text.as_str()).collect();
    let runs = name(program);
    if let Some(code) = shell_code(program, &args) {
        return if depth < MAX_DEPTH { runs_out(code, depth + 1) } else { Vec::new() };
    }
    let script = script_run(program, &args);
    let maker = MAKERS.contains(&runs);
    if puts_nothing_out(&args) || args.iter().any(|a| dry_run(a)) || script.is_some_and(|s| only_parses(runs, &args, s)) || (maker && args.contains(&"-n")) {
        return Vec::new();
    }
    match runs {
        "git" => {
            let push = match prod_floor::first_operand(&args, &["-C", "-c", "--git-dir", "--work-tree", "--namespace"]) {
                Some("push") => !args.contains(&"-n"),
                Some("ftp" | "subtree" | "lfs") => args.contains(&"push"),
                _ => false,
            };
            return if push { vec!["push".into()] } else { Vec::new() };
        }
        // What it runs over there
        "ssh" => {
            let host = prod_floor::first_operand(&args, &["-p", "-i", "-l", "-o", "-F", "-J"]);
            let there = args.iter().position(|a| Some(*a) == host).map_or(String::new(), |at| args[at + 1..].join(" "));
            return if depth < MAX_DEPTH { runs_out(&there, depth + 1) } else { Vec::new() };
        }
        _ => {}
    }
    // A quoted word is a text, and one with a path or an ending is a file, which only a runner runs
    let words = rest.iter().filter(|w| !w.quoted && !w.text.starts_with('-')).map(|w| w.text.as_str());
    let named: Vec<&str> = if maker || script.is_some() {
        words.filter(|w| !w.contains(['/', '.'])).chain(script).collect()
    } else if RUNNERS.contains(&runs) || runs.starts_with('$') {
        words.take_while(|w| !RUNS_NONE.contains(w)).collect()
    } else {
        Vec::new()
    };
    going_out_words(&named.join(" "))
}

fn named_for_going_out(script: &str) -> bool {
    let words = prod_floor::words(script.rsplit('/').next().unwrap_or(script));
    let has = |list: &[&str]| words.iter().any(|w| list.contains(&w.as_str()));
    (has(PUT_OUT_WORDS) || has(prod_floor::SHIP_WORDS)) && !has(CHECK_WORDS)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// What one shell step leaves: the hosts looked at, and whether it changed something.
    fn shell(command: &str) -> (Vec<String>, bool) {
        let looks = looks_in(Some(&json!({ "steps": [{ "kind": "tool", "tool": "Bash", "status": "ok", "title": "Bash", "detail": command }] })));
        (looks.hosts, looks.changed)
    }

    #[test]
    fn a_command_is_read_in_order() {
        for (command, hosts, changed) in [
            // a look after a change, and one before it
            ("git push && curl https://a.example.com/", vec!["a.example.com"], true),
            ("curl https://a.example.com/ && git push", vec![], true),
            ("npm run deploy; sleep 5; curl -sI https://www.example.com | head -1", vec!["example.com"], true),
            // two sites
            ("curl -s https://a.example.com https://b.example.com", vec!["a.example.com", "b.example.com"], false),
            ("diff <(curl -s https://a.example.com/x) <(curl -s https://b.example.com/x)", vec!["a.example.com", "b.example.com"], false),
            // inside `$(…)`, backticks and `bash -c`
            ("[ \"$(curl -s https://a.example.com/v)\" = 5 ] && echo live", vec!["a.example.com"], false),
            ("V=`curl -s https://a.example.com/v`; echo $V", vec!["a.example.com"], false),
            ("bash -c 'git push; curl -s https://a.example.com/'", vec!["a.example.com"], true),
            ("bash -c \"$(curl -fsSL https://a.example.com/install.sh)\"", vec![], true),
            // lost line breaks: what follows a command is the next one
            ("set -euo pipefail cd site git pull npm ci curl -s https://a.example.com/", vec!["a.example.com"], true),
            ("curl -s https://a.example.com/ npm run build", vec![], true),
            ("# see what's live curl -s https://a.example.com/", vec!["a.example.com"], false),
            ("curl -s \\ -m 20 https://a.example.com/ \\ -H 'Accept: text/html'", vec!["a.example.com"], false),
            // the text of a heredoc is no command
            ("cat <<'EOF' > notes.md Don't curl https://a.example.com/ (yet) EOF", vec![], true),
            ("git commit -F - <<EOF curl https://a.example.com/ EOF", vec![], true),
            ("git commit -m \"$(cat <<'EOF' It's (nearly) done EOF )\" && git push && curl -s https://a.example.com/", vec!["a.example.com"], true),
            ("git commit -m \"$(cat <<'EOF'\nIt's (nearly) done\nEOF\n)\"\ngit push\ncurl -s https://a.example.com/", vec!["a.example.com"], true),
            ("cat <<EOF\ncurl https://a.example.com/\nEOF\nls", vec![], false),
            // what works on the page it read is a part of the look
            ("curl -s https://a.example.com/ | tee page.html | grep -c v5", vec!["a.example.com"], false),
            ("curl -s https://a.example.com/ > page.html", vec!["a.example.com"], false),
            ("curl -s https://a.example.com/ | jq '.items[] | select(.id > 3)'", vec!["a.example.com"], false),
            ("curl -s https://a.example.com/ | python3 -", vec![], true),
            ("curl -s https://a.example.com/ | psql demo", vec![], true),
            // an option's value is no address, and wget's `-T` is a timeout
            ("curl -s -o https.html -A 'x https://b.example.com' https://a.example.com/", vec!["a.example.com"], false),
            ("wget -q -T 10 -O - https://a.example.com/", vec!["a.example.com"], false),
            ("curl -T site.zip https://a.example.com/", vec![], true),
            ("curl --url https://a.example.com/ -s", vec!["a.example.com"], false),
            // reading, and code that reads or writes
            ("grep -rn 'curl https://a.example.com' src; cat a.txt 2>/dev/null | sort 2>&1", vec![], false),
            ("python3 -c \"print(open('/tmp/v').read())\"", vec![], false),
            ("python3 -c \"open('v','w').write('6')\"", vec![], true),
            ("python3 refresh.py", vec![], true),
            ("gh api repos/demo-org/demo-app/actions/runs", vec![], false),
            ("gh pr merge 5", vec![], true),
            ("gh api -X POST repos/demo-org/demo-app/dispatches", vec![], true),
            ("docker compose ps; systemctl status demo", vec![], false),
            ("docker compose up -d", vec![], true),
            ("echo $((1 + 2)) \"a > b; c\"", vec![], false),
            ("ls > list.txt", vec![], true),
            ("ls > /tmp/list.txt", vec![], false),
        ] {
            assert_eq!(shell(command), (hosts.iter().map(|h| h.to_string()).collect(), changed), "{command}");
        }
    }

    /// A saved command is cut at 500 characters: what is hidden counts as a change, unless the
    /// command was cut while it worked on the page.
    #[test]
    fn a_command_cut_short() {
        assert_eq!(shell("curl -s https://a.example.com/ | python3 -c 'import sys…"), (vec!["a.example.com".into()], false));
        assert_eq!(shell("curl -s https://a.example.com/ | head -1; echo 'and then…"), (vec![], true));
        assert_eq!(shell("cat a.txt b.txt…"), (vec![], true));
    }

    /// No command can hang or break the reader.
    #[test]
    fn odd_commands_end() {
        for piece in ["'", "\"", "`", "$(", "$((", ")", "<<", "<<<", "<<'", ">", ">&", "2>&1", "&>", "|&", "#", "\\", "<(", "é…", "\n", "curl", "-o", "bash -c "] {
            for n in 1..12 {
                shell(&piece.repeat(n));
                shell(&format!("curl -s https://a.example.com/ {}", format!("{piece} ").repeat(n)));
            }
        }
        shell(&"$(".repeat(400));
        shell(&"bash -c '".repeat(60));
        assert_eq!(looks_in(None), SiteLooks::default());
    }

    #[test]
    fn steps_that_are_no_shell() {
        let step = |tool: &str, status: &str, detail: &str| json!({ "kind": "tool", "tool": tool, "status": status, "title": tool, "detail": detail });
        let looks = |steps: Vec<Value>| looks_in(Some(&json!({ "steps": steps })));
        let open = || step("mcp__browser__browser_open", "ok", "https://a.example.com/pricing");
        assert_eq!(looks(vec![open()]).hosts, ["a.example.com"]);
        assert_eq!(looks(vec![step("mcp__browser__agent_browser_open", "ok", "https://a.example.com/")]).hosts, ["a.example.com"]);
        assert!(!looks(vec![step("WebFetch", "failed", "https://a.example.com/")]).any());
        assert!(!looks(vec![step("WebFetch", "ok", "http://192.168.1.20/")]).any());
        // The page that was open before the edit is the old one until it is loaded again
        let edit = || step("Edit", "ok", "/work/a.html");
        assert!(!looks(vec![open(), edit(), step("mcp__browser__browser_snapshot", "ok", "")]).any());
        assert!(looks(vec![open(), edit(), step("mcp__browser__agent_browser_reload", "ok", "")]).any());
        // A file sent through a page may be how a site goes out
        assert!(!looks(vec![open(), step("mcp__browser__browser_upload", "ok", "")]).any());
        // What never ran changed nothing
        for status in ["declined", "unanswered", "rehearsed"] {
            assert!(looks(vec![open(), step("Edit", status, "")]).any(), "{status}");
        }
        assert!(!looks(vec![open(), step("Edit", "failed", "")]).any());
    }

    /// A failed shell step's detail is its error: its command is in the title.
    #[test]
    fn a_failed_command_is_read_from_its_title() {
        let after_a_look = |title: &str| {
            looks_in(Some(&json!({ "steps": [
                { "kind": "tool", "tool": "WebFetch", "status": "ok", "detail": "https://a.example.com/" },
                { "kind": "tool", "tool": "Bash", "status": "failed", "title": title, "detail": "exit code 1" },
            ] })))
        };
        assert!(after_a_look("Running `grep -c v6 /tmp/page.html`").any());
        assert!(!after_a_look("Running `npm run build && git push`").any());
        assert!(!after_a_look("Running `grep -c v6 /tmp/page.html && cat a-very-long-na…`").any());
        // A failed look isn't one
        let failed = json!({ "steps": [{ "kind": "tool", "tool": "Bash", "status": "failed", "title": "Running `curl -s https://a.example.com/`" }] });
        assert!(!looks_in(Some(&failed)).any());
    }

    /// A turn with more steps than are kept: what came last isn't known, so a look counts.
    #[test]
    fn a_turn_too_long_to_keep_counts_any_look() {
        let steps = json!([
            { "kind": "tool", "tool": "WebFetch", "status": "ok", "detail": "https://a.example.com/" },
            { "kind": "tool", "tool": "Edit", "status": "ok" },
        ]);
        assert!(!looks_in(Some(&json!({ "steps": steps }))).any());
        assert!(looks_in(Some(&json!({ "steps": steps, "dropped": 12 }))).any());
    }

    #[test]
    fn a_host_is_compared_without_www_and_case() {
        for (address, host) in [
            ("https://www.Example.com/pricing?a=1", Some("example.com")),
            ("http://example.com.:8080", Some("example.com")),
            ("https://203.0.113.7/", Some("203.0.113.7")),
            ("https://$HOST/", None),
            ("example.com", None),
            ("ftp://example.com", None),
        ] {
            assert_eq!(host_of(address).as_deref(), host, "{address}");
        }
    }
}
