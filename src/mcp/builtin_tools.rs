//! What a claude CLI bot may do with claude's own (built-in) tools. claude asks kwnt before each
//! tool it would otherwise prompt for; kwnt answers from this policy:
//! - looking things up (web search, fetching pages, reading and searching inside the bot's
//!   working folder, its own to-do list and sub-agents) runs without asking;
//! - writing files runs without asking inside the working folder, and needs the person's OK
//!   anywhere else;
//! - reading outside the working folder, shell commands and any tool kwnt doesn't know need the
//!   person's OK (an approval card, where "Always this session" is honoured).
//!
//! Under "Ask only when risky" ([`smart_verdict`]) shell commands the classifier in
//! [`super::shell_risk`] finds safe, and reads outside the folder that don't touch credentials,
//! run without a card too.

use super::SmartVerdict;
use serde_json::Value;
use std::path::{Component, Path, PathBuf};

/// How kwnt answers one built-in tool call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BuiltinDecision {
    Allow,
    /// Show the person an approval card. `outside_folder` is set for file tools whose path is
    /// outside the bot's working folder (or when the bot has none).
    Ask { outside_folder: bool },
}

/// Tools that only look things up, and touch no files.
const LOOKUP_TOOLS: &[&str] = &["WebSearch", "WebFetch", "TodoWrite", "TodoRead", "Task", "Agent", "BashOutput", "ExitPlanMode", "ToolSearch"];
/// Tools that read files: free inside the working folder.
const READ_TOOLS: &[&str] = &["Read", "Glob", "Grep", "LS", "NotebookRead"];
/// Tools that write files: free inside the working folder.
const WRITE_TOOLS: &[&str] = &["Write", "Edit", "MultiEdit", "NotebookEdit"];

/// Whether `tool` is a built-in tool kwnt knows (a Skill Foundry draft may list only those).
pub fn known(tool: &str) -> bool {
    LOOKUP_TOOLS.contains(&tool) || READ_TOOLS.contains(&tool) || WRITE_TOOLS.contains(&tool) || matches!(tool, "Bash" | "KillShell")
}

/// Which of kwnt's groups a built-in tool is in, for `kwnt run-check`. `None` for a tool this
/// version of kwnt doesn't know (which asks, like Bash).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolGroup {
    Lookup,
    Read,
    Write,
    Shell,
}

pub fn group(tool: &str) -> Option<ToolGroup> {
    if LOOKUP_TOOLS.contains(&tool) {
        Some(ToolGroup::Lookup)
    } else if READ_TOOLS.contains(&tool) {
        Some(ToolGroup::Read)
    } else if WRITE_TOOLS.contains(&tool) {
        Some(ToolGroup::Write)
    } else if matches!(tool, "Bash" | "KillShell") {
        Some(ToolGroup::Shell)
    } else {
        None
    }
}

/// Built-ins that start another agent: a Skill Foundry replay refuses them, as their own calls
/// aren't checked against the replay's scratch folder.
pub const SUBAGENT_TOOLS: &[&str] = &["Task", "Agent"];

/// The policy for `tool` with `input`, for a bot working in `folder` (canonical, or `None`).
pub fn decide(tool: &str, input: &Value, folder: Option<&Path>) -> BuiltinDecision {
    if tool == "WebFetch" && fetches_kwnt(input) {
        return BuiltinDecision::Ask { outside_folder: false };
    }
    if LOOKUP_TOOLS.contains(&tool) {
        return BuiltinDecision::Allow;
    }
    let reads = READ_TOOLS.contains(&tool);
    if reads && malformed_read(tool, input).is_some() {
        return BuiltinDecision::Ask { outside_folder: true };
    }
    if reads || WRITE_TOOLS.contains(&tool) {
        let inside = match (folder, target_path(input)) {
            // A Glob pattern names a place too (`/home/x/**`, `../../**`)
            _ if tool == "Glob" && !glob_stays_inside(input, folder) => false,
            (Some(folder), Some(path)) => is_inside(folder, &path),
            // A read with no path searches the working folder itself
            (Some(_), None) => reads,
            (None, _) => false,
        };
        return if inside { BuiltinDecision::Allow } else { BuiltinDecision::Ask { outside_folder: true } };
    }
    // Bash and anything this version of kwnt doesn't know about
    BuiltinDecision::Ask { outside_folder: false }
}

/// Whether a Glob's `pattern` stays under its `path` (or the folder) inside `folder`: not
/// absolute, not `~`, and with no `..` anywhere.
fn glob_stays_inside(input: &Value, folder: Option<&Path>) -> bool {
    let Some(folder) = folder else { return false };
    let pattern = input.get("pattern").and_then(Value::as_str).map(str::trim).unwrap_or("");
    let Some(patterns) = expand_braces(pattern) else { return false };
    let base = target_path(input).unwrap_or_else(|| ".".into());
    patterns.iter().all(|pattern| {
        let p = Path::new(pattern);
        !(pattern.starts_with('~') || p.is_absolute() || pattern.contains(".."))
            && is_inside(folder, &absolute(folder, &base).join(glob_root(p)).to_string_lossy())
    })
}

/// Most patterns one Glob may expand `{a,b}` into before kwnt stops checking and asks.
const BRACE_LIMIT: usize = 64;

/// A glob pattern with its `{a,b}` alternatives written out, the way Glob reads them, or `None`
/// when there are too many or the braces don't match.
fn expand_braces(pattern: &str) -> Option<Vec<String>> {
    let Some(open) = pattern.find('{') else { return Some(vec![pattern.to_string()]) };
    let (mut depth, mut close, mut commas) = (0usize, None, Vec::new());
    for (i, c) in pattern[open..].char_indices() {
        match c {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    close = Some(open + i);
                    break;
                }
            }
            ',' if depth == 1 => commas.push(open + i),
            _ => {}
        }
    }
    let close = close?;
    let (head, tail) = (&pattern[..open], &pattern[close + 1..]);
    let mut bounds = vec![open];
    bounds.extend(commas);
    bounds.push(close);
    let mut out = Vec::new();
    for pair in bounds.windows(2) {
        for rest in expand_braces(&format!("{head}{}{tail}", &pattern[pair[0] + 1..pair[1]]))? {
            out.push(rest);
            if out.len() > BRACE_LIMIT {
                return None;
            }
        }
    }
    Some(out)
}

/// Why a read tool's input can't be judged: not an object, a path that isn't a non-empty string,
/// or a Read with no file. kwnt asks rather than guessing where it looks.
fn malformed_read(tool: &str, input: &Value) -> Option<String> {
    let Some(fields) = input.as_object() else { return Some("kwnt can't read this tool call".into()) };
    for k in ["file_path", "notebook_path", "path", "pattern"] {
        if let Some(v) = fields.get(k) {
            if !v.as_str().is_some_and(|p| !p.trim().is_empty()) {
                return Some(format!("kwnt can't read where this looks (`{k}` isn't a path)"));
            }
        }
    }
    let needs = match tool {
        "Read" => Some("file_path"),
        "NotebookRead" => Some("notebook_path"),
        "Glob" | "Grep" => Some("pattern"),
        _ => None,
    };
    match needs {
        Some(k) if !fields.contains_key(k) => Some(format!("kwnt can't tell where this looks (no `{k}`)")),
        _ => None,
    }
}

/// Whether a WebFetch could reach this computer or the local network (see
/// [`super::fetch_risk`]), or names no URL kwnt can read. May resolve the host name, so call
/// it off the async workers.
fn fetches_kwnt(input: &Value) -> bool {
    fetch_reason(input).is_some()
}

fn fetch_reason(input: &Value) -> Option<String> {
    match input.get("url").and_then(Value::as_str) {
        Some(url) => super::fetch_risk::fetch_risk(url),
        None => Some("kwnt can't tell which page this fetches (no `url`)".into()),
    }
}

/// What "Ask only when risky" makes of a call [`decide`] would ask about.
pub fn smart_verdict(tool: &str, input: &Value, folder: Option<&Path>) -> SmartVerdict {
    if tool == "WebFetch" {
        return SmartVerdict::Ask(fetch_reason(input).unwrap_or_else(|| "it fetches from this computer or the local network".into()));
    }
    if tool == "Bash" {
        let Some(folder) = folder else { return SmartVerdict::Ask("the bot has no working folder this turn".into()) };
        return match input.get("command").and_then(Value::as_str) {
            Some(command) => super::shell_risk::classify(command, folder),
            None => SmartVerdict::Ask("kwnt can't read this command".into()),
        };
    }
    if READ_TOOLS.contains(&tool) {
        let Some(folder) = folder else { return SmartVerdict::Ask("the bot has no working folder this turn".into()) };
        if let Some(why) = malformed_read(tool, input) {
            return SmartVerdict::Ask(why);
        }
        return match read_risk(tool, input, folder) {
            Some(why) => SmartVerdict::Ask(why),
            None => SmartVerdict::Allow("reads outside the bot's folder, away from passwords and keys".into()),
        };
    }
    if WRITE_TOOLS.contains(&tool) {
        return SmartVerdict::Ask("it writes outside the bot's folder".into());
    }
    SmartVerdict::Ask(format!("kwnt doesn't know what `{tool}` does"))
}

/// Why a read outside the folder needs a card, or `None` when it stays away from passwords,
/// keys and the system's live process data. Relative paths count from the bot's `folder`.
fn read_risk(tool: &str, input: &Value, folder: &Path) -> Option<String> {
    let text = |k: &str| input.get(k).and_then(Value::as_str).map(str::trim).filter(|p| !p.is_empty());
    let mut places: Vec<(String, PathBuf)> = Vec::new();
    if tool == "Glob" {
        // Glob searches `pattern` under `path` (the folder when missing); an absolute pattern
        // ignores `path`
        let base = text("path").unwrap_or(".");
        let written = text("pattern").unwrap_or("");
        let Some(patterns) = expand_braces(written) else {
            return Some("its `{…}` alternatives are too many for kwnt to check".into());
        };
        for pattern in patterns {
            for p in [base, pattern.as_str()] {
                if p.starts_with('~') {
                    return Some("kwnt can't tell where a `~` path points".into());
                }
            }
            let joined = if Path::new(&pattern).is_absolute() { PathBuf::from(&pattern) } else { absolute(folder, base).join(&pattern) };
            places.push((pattern, joined));
        }
    } else {
        for k in ["file_path", "notebook_path", "path"] {
            if let Some(p) = text(k) {
                if p.starts_with('~') {
                    return Some("kwnt can't tell where a `~` path points".into());
                }
                places.push((p.to_string(), absolute(folder, p)));
            }
        }
        if places.is_empty() {
            return Some("kwnt can't tell where this read looks".into());
        }
    }
    let searches = matches!(tool, "Glob" | "Grep");
    for (written, path) in places {
        let root = if tool == "Glob" { search_folder(&glob_root(&path)) } else { path.clone() };
        for p in [Some(lexical(&path)), resolve(&root)].into_iter().flatten() {
            if let Some(why) = denied_place(&p) {
                return Some(why.replace("{}", &written));
            }
        }
        if searches {
            if let Some(why) = broad_search(&root) {
                return Some(why);
            }
        }
    }
    None
}

/// Folders and files that hold passwords, keys or signed-in sessions: reading them always asks.
/// Compared without regard to case.
const CREDENTIAL_NAMES: &[&str] = &[
    ".ssh", ".aws", ".azure", ".gnupg", ".kube", ".minikube", ".docker", ".netrc", ".claude", ".claude.json", ".codex",
    ".git-credentials", ".gitcookies", ".npmrc", ".yarnrc", ".yarnrc.yml", ".pypirc", ".pgpass", ".my.cnf", ".password-store",
    ".mozilla", ".pki", ".vault-token", ".terraform.d", ".terraformrc", ".boto", ".s3cfg", ".oci", ".gem", ".m2", ".gradle",
    ".composer", ".fly", ".vercel", ".netlify", ".op", ".bash_history", ".zsh_history", ".python_history", ".node_repl_history",
    ".psql_history", ".mysql_history", ".lesshst", ".viminfo", "keychains", "keyrings", "id_rsa", "id_dsa", "id_ecdsa",
    "id_ed25519", "credentials", "credentials.json", "credentials.toml", "secrets", "secrets.json", "secrets.yaml",
    "secrets.yml", "auth.json", "hosts.yml", "token", "tokens", ".kwnt", ".openmausbot",
];
const CREDENTIAL_FOLDERS: &[&str] = &[
    ".config/gh", ".config/hub", ".config/gcloud", ".config/google-chrome", ".config/chromium", ".config/bravesoftware",
    ".config/microsoft-edge", ".config/vivaldi", ".config/opera", ".config/1password", ".config/op", ".config/bitwarden",
    ".config/bitwarden cli", ".config/github-copilot", ".config/configstore", ".config/rclone", ".config/doctl",
    ".config/heroku", ".config/netlify", ".config/vercel", ".config/.wrangler", ".config/helm", ".config/sops",
    ".config/age", ".config/keybase", ".config/code/user/globalstorage", ".local/share/keyrings", ".cargo/credentials",
    ".cargo/credentials.toml", "library/application support/google", "library/application support/firefox",
    "library/application support/bravesoftware", "library/application support/microsoft edge",
    "library/application support/chromium", "library/application support/arc", "library/application support/1password",
    "library/application support/bitwarden", "library/application support/code/user/globalstorage", "library/cookies",
    "library/safari", "library/containers/com.apple.safari", "library/group containers",
];
/// Where Windows keeps browser profiles, signed-in apps and its own stored passwords and keys
/// (under `%LOCALAPPDATA%` and `%APPDATA%`).
#[cfg(windows)]
const WINDOWS_CREDENTIAL_FOLDERS: &[&str] = &[
    "appdata/local/google/chrome", "appdata/local/chromium", "appdata/local/microsoft/edge",
    "appdata/local/bravesoftware", "appdata/local/vivaldi", "appdata/roaming/opera software",
    "appdata/roaming/mozilla", "appdata/local/mozilla", "appdata/roaming/1password", "appdata/local/1password",
    "appdata/roaming/bitwarden", "appdata/roaming/bitwarden cli", "appdata/roaming/gh", "appdata/roaming/github cli",
    "appdata/roaming/gcloud", "appdata/roaming/code/user/globalstorage", "appdata/roaming/microsoft/protect",
    "appdata/roaming/microsoft/credentials", "appdata/local/microsoft/credentials", "appdata/roaming/microsoft/crypto",
    "appdata/roaming/microsoft/systemcertificates", "appdata/local/packages",
];
/// File endings of keys, certificates and password vaults.
const CREDENTIAL_ENDINGS: &[&str] = &[".pem", ".key", ".p12", ".pfx", ".jks", ".keystore", ".kdbx", ".ppk", ".asc", ".gpg"];
/// Live process and device data: `/proc/self/environ` holds the gateway token.
const SYSTEM_PLACES: &[&str] = &["/proc", "/sys", "/dev", "/run", "/var/run", "/private/var/run"];

/// The system's own password hashes, sudo rules and private keys (also under macOS's `/private`).
const SYSTEM_SECRETS: &[&str] = &["/etc/shadow", "/etc/gshadow", "/etc/master.passwd", "/etc/sudoers", "/etc/ssl/private"];

/// Whether `path` (absolute) is live system data or names a credential, and why (`{}` stands
/// for the path as the bot wrote it).
fn denied_place(path: &Path) -> Option<&'static str> {
    let p = path_text(path);
    if SYSTEM_PLACES.iter().any(|s| p == *s || p.starts_with(&format!("{s}/"))) {
        return Some("{} is live system data and can hold secrets");
    }
    (credential_text(&p) || system_secret(&p)).then_some("{} can hold passwords or keys")
}

/// Whether `path` (absolute) is live system data or names a credential folder or file:
/// project-map-linked never links one.
pub fn credential_place(path: &Path) -> bool {
    denied_place(path).is_some()
}

/// project-map-linked (B2a): what a built-in tool call does to the turn's linked folders, which
/// bots only read in B2a.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LinkedCall {
    /// It names no linked folder: the ordinary checks decide.
    None,
    /// A read inside linked folder `.0` that names no credential: like a read in the bot's folder.
    Read(PathBuf),
    /// A write, or a shell command that names linked folder `.0` and doesn't only read there:
    /// refused without a card, at every approval level.
    Write(PathBuf),
    /// A shell command that names linked folder `.0` and runs git: refused like a write, with
    /// [`LINKED_NO_GIT`]. A repo's own config (`core.fsmonitor`, hooks, aliases) can run commands
    /// even on `git status`, and that repo is the person's, not the bot's.
    Git(PathBuf),
}

/// What the bot is told when a call would change a linked folder.
pub const LINKED_READ_ONLY: &str = "Linked folders are read-only for bots in this version of kwant: read and search \
them, but change files only in your own folder. Nothing ran.";

/// What the bot is told when a shell command would run git in a linked folder.
pub const LINKED_NO_GIT: &str = "git doesn't run in linked folders in this version: look at files there with Read, \
Glob or Grep. Nothing ran.";

/// [`LinkedCall`] of `tool` with `input`, run in `folder` (canonical) with `linked` (canonical,
/// existing). A read tool aiming inside one is a read; a write tool is a write. Bash is a write
/// when its text names a linked folder (its full path, its `~` or `$HOME` form, or its own name)
/// and it doesn't pass [`super::shell_risk::reads_only`] in that folder; that also refuses a
/// `git push` or `git commit` run there. A command that names one and runs git at all is
/// [`LinkedCall::Git`], read-only subcommands included. Best effort for Bash, like the folder checks it sits
/// next to: a command that reaches a linked folder without naming it isn't caught.
pub fn linked_call(tool: &str, input: &Value, folder: Option<&Path>, linked: &[PathBuf]) -> LinkedCall {
    if linked.is_empty() {
        return LinkedCall::None;
    }
    let home = dirs::home_dir();
    if tool == "Bash" {
        let command = input.get("command").and_then(Value::as_str).unwrap_or("");
        for l in linked {
            if !names_folder(command, l, home.as_deref()) {
                continue;
            }
            if runs_git(command) {
                return LinkedCall::Git(l.clone());
            }
            if !super::shell_risk::reads_only(command, l) {
                return LinkedCall::Write(l.clone());
            }
        }
        return LinkedCall::None;
    }
    let writes = WRITE_TOOLS.contains(&tool);
    if !writes && !READ_TOOLS.contains(&tool) {
        return LinkedCall::None;
    }
    let base = folder.map(Path::to_path_buf).unwrap_or_default();
    let mut targets: Vec<PathBuf> = Vec::new();
    if let Some(p) = target_path(input) {
        let p = match (p.strip_prefix("~/"), &home) {
            (Some(rest), Some(h)) => h.join(rest).to_string_lossy().into_owned(),
            _ => p,
        };
        targets.push(absolute(&base, &p));
    }
    if tool == "Glob" {
        let pattern = input.get("pattern").and_then(Value::as_str).map(str::trim).unwrap_or("");
        let Some(patterns) = expand_braces(pattern) else { return LinkedCall::None };
        let root = targets.first().cloned().unwrap_or_else(|| base.clone());
        for pattern in patterns {
            if pattern.contains("..") || pattern.starts_with('~') {
                return LinkedCall::None;
            }
            targets.push(root.join(glob_root(Path::new(&pattern))));
        }
    }
    let Some(first) = targets.first() else { return LinkedCall::None };
    let Some(hit) = linked.iter().find(|l| is_inside(l, &first.to_string_lossy())) else { return LinkedCall::None };
    if writes {
        return LinkedCall::Write(hit.clone());
    }
    // Every place a read names is in that folder, and none is a credential
    let all_inside = targets.iter().all(|t| is_inside(hit, &t.to_string_lossy()));
    let real = targets.iter().filter_map(|t| resolve(t)).collect::<Vec<_>>();
    if all_inside && real.len() == targets.len() && real.iter().all(|r| denied_place(r).is_none()) {
        LinkedCall::Read(hit.clone())
    } else {
        LinkedCall::None
    }
}

/// Whether any simple command in `command` runs git: the first word of a part between `&&`, `||`,
/// `;`, `|`, `&`, a new line, `(`, `)`, a backtick or `$(`, after `VAR=value` words and a
/// wrapper such as `env`, `sudo`, `command`, `exec`, `time`, `nice`, `nohup` or `xargs`, is
/// `git` (or a path ending in `/git`, or `git.exe`). Best effort, like [`names_folder`].
fn runs_git(command: &str) -> bool {
    const WRAPPERS: &[&str] = &["env", "sudo", "command", "exec", "time", "nice", "nohup", "xargs", "builtin"];
    command
        .split(['&', '|', ';', '\n', '(', ')', '`'])
        .map(|part| part.trim_start_matches('$'))
        .any(|part| {
            let first = part
                .split_whitespace()
                .map(|w| w.trim_matches(|c| c == '"' || c == '\''))
                .find(|w| !w.is_empty() && !w.contains('=') && !w.starts_with('-') && !WRAPPERS.contains(&w.to_lowercase().as_str()));
            first.is_some_and(|w| {
                let w = w.to_lowercase();
                let name = w.rsplit(['/', '\\']).next().unwrap_or(&w);
                name == "git" || name == "git.exe"
            })
        })
}

/// Whether `command` names `folder`: its full path, its `~/` or `$HOME/` form, or its last part
/// (three characters or more), compared without case.
fn names_folder(command: &str, folder: &Path, home: Option<&Path>) -> bool {
    let text = command.to_lowercase();
    let full = folder.to_string_lossy().to_lowercase();
    if text.contains(&full) {
        return true;
    }
    if let Some(rest) = home.and_then(|h| folder.strip_prefix(h).ok()) {
        let rest = rest.to_string_lossy().to_lowercase();
        if ["~/", "$home/", "${home}/"].iter().any(|h| text.contains(&format!("{h}{rest}"))) {
            return true;
        }
    }
    folder.file_name().map(|n| n.to_string_lossy().to_lowercase()).is_some_and(|n| n.chars().count() >= 3 && text.contains(&n))
}

/// `path` as lowercase text with `/` between its parts, the form the name checks read. On
/// Windows `\` becomes `/` and the `\\?\` and drive prefixes go, so `C:\Users\x\.ssh` reads as
/// `/users/x/.ssh` (a UNC share `\\host\share` as `//host/share`).
fn path_text(path: &Path) -> String {
    let p = path.to_string_lossy().to_lowercase();
    #[cfg(windows)]
    let p = {
        let slashed = p.replace('\\', "/");
        let bare = match slashed.strip_prefix("//?/") {
            Some(rest) => rest.strip_prefix("unc/").map_or_else(|| rest.to_string(), |share| format!("//{share}")),
            None => slashed,
        };
        let drive = bare.len() >= 2 && bare.as_bytes()[0].is_ascii_alphabetic() && bare.as_bytes()[1] == b':';
        if drive { bare[2..].to_string() } else { bare }
    };
    p
}

/// Whether a lowercase absolute path is one of [`SYSTEM_SECRETS`] (`/etc/shadow-` and
/// `/etc/sudoers.d` included) or an ssh host key in `/etc/ssh`.
fn system_secret(p: &str) -> bool {
    let p = p.strip_prefix("/private").unwrap_or(p);
    SYSTEM_SECRETS.iter().any(|s| p.starts_with(s))
        || p.strip_prefix("/etc/ssh/").is_some_and(|name| name.contains("_key") && !name.ends_with(".pub"))
}

/// Whether a lowercase path names a credential folder or file anywhere along it.
fn credential_text(p: &str) -> bool {
    let parts: Vec<&str> = p.split('/').filter(|c| !c.is_empty()).collect();
    parts.iter().any(|c| {
        CREDENTIAL_NAMES.contains(c) || c.starts_with(".env") || CREDENTIAL_ENDINGS.iter().any(|e| c.ends_with(e))
    }) || credential_folder(p, CREDENTIAL_FOLDERS)
        || windows_credential_folder(p)
}

#[cfg(windows)]
fn windows_credential_folder(p: &str) -> bool {
    credential_folder(p, WINDOWS_CREDENTIAL_FOLDERS)
}

#[cfg(not(windows))]
fn windows_credential_folder(_: &str) -> bool {
    false
}

/// Whether a lowercase path is in (or is) one of `folders`.
fn credential_folder(p: &str, folders: &[&str]) -> bool {
    folders.iter().any(|f| {
        let tail = format!("/{f}");
        p.contains(&format!("{tail}/")) || p.ends_with(&tail) || p.starts_with(&format!("{f}/")) || p == *f
    })
}

/// How many entries kwnt looks through before calling a search too big to check.
const SEARCH_CHECK_LIMIT: usize = 5000;

/// Why a recursive search from `root` needs a card: it starts at `/` or a home folder (or above
/// one), or something under it is a credential, a symlink or too much to check.
fn broad_search(root: &Path) -> Option<String> {
    let real = resolve(root).unwrap_or_else(|| lexical(root));
    let shown = real.display();
    let homes = std::env::var_os("HOME").map(PathBuf::from).into_iter().chain(["/home", "/Users", "/root"].map(PathBuf::from));
    // Windows homes: %USERPROFILE% and the folder holding every user's
    #[cfg(windows)]
    let homes = homes.chain(std::env::var_os("USERPROFILE").map(PathBuf::from)).chain(std::env::var_os("SystemDrive").map(|d| {
        let mut users = PathBuf::from(d);
        users.push("\\Users");
        users
    }));
    for home in homes {
        let home = home.canonicalize().unwrap_or(home);
        if home.starts_with(&real) {
            return Some(format!("it searches {shown}, which holds home folders and their keys"));
        }
    }
    if !real.is_dir() {
        return None;
    }
    let mut queue = vec![real.clone()];
    let mut seen = 0usize;
    while let Some(dir) = queue.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else { continue };
        for entry in entries.flatten() {
            seen += 1;
            if seen > SEARCH_CHECK_LIMIT {
                return Some(format!("{shown} is too big for kwnt to check for passwords and keys"));
            }
            let path = entry.path();
            let lower = path_text(&path);
            if credential_text(&lower) || system_secret(&lower) {
                return Some(format!("{} can hold passwords or keys", path.display()));
            }
            match entry.file_type() {
                Ok(t) if t.is_symlink() => return Some(format!("{} is a symlink kwnt can't follow safely", path.display())),
                Ok(t) if t.is_dir() => queue.push(path),
                _ => {}
            }
        }
    }
    None
}

/// The folder a Glob actually walks: `root` when it is one, else its nearest existing parent
/// (so `pattern: "x", path: "link"` is judged where `link` points).
fn search_folder(root: &Path) -> PathBuf {
    let mut dir = lexical(root);
    while !dir.is_dir() {
        if !dir.pop() {
            break;
        }
    }
    dir
}

/// The folder a glob pattern starts from: its path up to the first part with a wildcard.
fn glob_root(pattern: &Path) -> PathBuf {
    let mut root = PathBuf::new();
    for c in pattern.components() {
        if c.as_os_str().to_string_lossy().contains(['*', '?', '[', '{']) {
            break;
        }
        root.push(c);
    }
    root
}

/// `path` made absolute against `folder`.
fn absolute(folder: &Path, path: &str) -> PathBuf {
    let p = Path::new(path);
    if p.is_absolute() { p.to_path_buf() } else { folder.join(p) }
}

/// `path` with `.` and `..` worked out on the text alone.
fn lexical(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for c in path.components() {
        match c {
            Component::ParentDir => {
                out.pop();
            }
            Component::CurDir => {}
            other => out.push(other),
        }
    }
    out
}

/// The file or folder a file tool acts on.
fn target_path(input: &Value) -> Option<String> {
    ["file_path", "notebook_path", "path"]
        .iter()
        .find_map(|k| input.get(*k).and_then(Value::as_str))
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .map(str::to_string)
}

/// 29c: the key in a saved reply's meta holding the folder the turn's file tools were judged
/// against ([`canonical_folder`] of the turn's working folder), for `kwnt run-check`. Replies saved
/// before 0.9.25, and turns with no tools or no steps, have none.
pub const GATE_FOLDER_KEY: &str = "gate_folder";

/// The canonical working folder a bot's file tools are measured against.
pub fn canonical_folder(folder: Option<&Path>) -> Option<PathBuf> {
    folder.and_then(|f| f.canonicalize().ok())
}

/// Whether `path` (absolute, or relative to `folder`) is `folder` or inside it, once symlinks
/// are followed. A path that doesn't exist yet is judged by its nearest existing parent, and
/// never by a `..` in its unwritten part. A `~` path counts as outside: a tool may expand it.
pub fn is_inside(folder: &Path, path: &str) -> bool {
    if path.starts_with('~') {
        return false;
    }
    let p = Path::new(path);
    let joined = if p.is_absolute() { p.to_path_buf() } else { folder.join(p) };
    match resolve(&joined) {
        Some(real) => real.starts_with(folder),
        None => false,
    }
}

/// `path` (absolute, or relative to `folder`) relative to `folder`, judged like [`is_inside`];
/// `None` when it is outside or is the folder itself.
pub fn inside_rel(folder: &Path, path: &str) -> Option<String> {
    if path.starts_with('~') {
        return None;
    }
    let p = Path::new(path);
    let joined = if p.is_absolute() { p.to_path_buf() } else { folder.join(p) };
    let rel = resolve(&joined)?.strip_prefix(folder).ok()?.to_string_lossy().into_owned();
    (!rel.is_empty()).then_some(rel)
}

/// Follows symlinks through the existing part of `path` and appends the rest, refusing a `..`
/// (or anything but a plain name) in the part that doesn't exist yet.
fn resolve(path: &Path) -> Option<PathBuf> {
    let mut existing = path.to_path_buf();
    let mut rest: Vec<std::ffi::OsString> = Vec::new();
    loop {
        if let Ok(real) = existing.canonicalize() {
            let mut out = real;
            for part in rest.iter().rev() {
                out.push(part);
            }
            return Some(out);
        }
        // A dangling symlink would be followed on write: its target is unknown, so refuse
        if existing.symlink_metadata().is_ok() {
            return None;
        }
        let name = match existing.components().next_back()? {
            Component::Normal(name) => name.to_os_string(),
            _ => return None,
        };
        rest.push(name);
        existing = existing.parent()?.to_path_buf();
    }
}

/// The paragraph a claude CLI bot reads about its own tools under `approvals`. What to do about
/// a step (do it, or let the card ask) is in the "[Approvals]" block every engine gets
/// (`drivers::approvals_block`); this one only says which calls show a card.
pub fn prompt_block(folder: Option<&Path>, approvals: super::Approvals) -> String {
    use super::Approvals;
    let place = match (folder, approvals) {
        (Some(f), Approvals::Off) => format!("Your working folder is {}.", f.display()),
        (Some(f), _) => format!("Your working folder is {}. You can create, edit and delete files there without asking.", f.display()),
        (None, Approvals::Off) => "You have no working folder this turn.".to_string(),
        (None, _) => "You have no working folder this turn, so every file write needs the person's OK.".to_string(),
    };
    let cards = match approvals {
        Approvals::Off => "Approvals are off, so file reads and writes and shell commands (Bash) run without a card; a payment, or in Dev mode a step that reaches production, still shows one (make the call and let it ask).",
        Approvals::Smart => "Shell commands (Bash) that stay in that folder run without asking. Anything risky shows the person an approval card first: \
         the network (except local dev servers; requests to kwnt itself always ask), other users, git clone, fetch, pull and push, publishing, containers, mail, paths outside the folder, and \
         commands kwnt can't read for sure ($(…), backticks, bash -c). Prefer plain commands and relative paths. \
         Writing files outside the folder, and reading passwords or keys, also needs a card.",
        Approvals::Ask => "Writing or reading files outside it, and every shell command (Bash), shows the person an approval card first.",
    };
    let wait = match approvals {
        Approvals::Off => "",
        _ => " Make the call and let the card ask; wait for their answer instead of giving up. If they deny it, say what you would have done.",
    };
    format!(
        "\n\n[Your tools]\nYou can search the web (WebSearch) and read web pages (WebFetch) whenever it helps; cite the pages you used. \
         WebFetch returns a summary of a page's text, not its HTML: for tags and attributes (meta description, canonical, \
         alt text, structured data) use kwnt's `page_source` tool when you have it, else curl in Bash. \
         {place} {cards}{wait}"
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn folder() -> (tempfile::TempDir, PathBuf) {
        let tmp = tempfile::tempdir().unwrap();
        let ws = tmp.path().join("ws");
        std::fs::create_dir_all(ws.join("src")).unwrap();
        let canon = ws.canonicalize().unwrap();
        (tmp, canon)
    }

    #[test]
    fn lookups_run_without_asking() {
        for tool in ["WebSearch", "WebFetch", "TodoWrite", "Task"] {
            assert_eq!(decide(tool, &json!({"url": "https://93.184.216.34/"}), None), BuiltinDecision::Allow, "{tool}");
        }
    }

    #[test]
    fn writes_inside_the_folder_run_and_outside_ask() {
        let (tmp, ws) = folder();
        let inside = ws.join("src/new.go").display().to_string();
        assert_eq!(decide("Write", &json!({"file_path": inside}), Some(&ws)), BuiltinDecision::Allow);
        assert_eq!(decide("Edit", &json!({"file_path": "src/a.go"}), Some(&ws)), BuiltinDecision::Allow);
        assert_eq!(decide("NotebookEdit", &json!({"notebook_path": "n.ipynb"}), Some(&ws)), BuiltinDecision::Allow);
        let outside = tmp.path().join("other.txt").display().to_string();
        for tool in ["Write", "Edit", "MultiEdit"] {
            assert_eq!(decide(tool, &json!({"file_path": outside}), Some(&ws)), BuiltinDecision::Ask { outside_folder: true }, "{tool}");
        }
        // No folder, or no path: ask
        assert_eq!(decide("Write", &json!({"file_path": inside}), None), BuiltinDecision::Ask { outside_folder: true });
        assert_eq!(decide("Write", &json!({}), Some(&ws)), BuiltinDecision::Ask { outside_folder: true });
    }

    #[test]
    fn dot_dot_and_symlinks_cannot_escape() {
        let (tmp, ws) = folder();
        for sneaky in ["../escape.txt", "src/../../escape.txt", "new/../../escape.txt", "/etc/passwd", "~/.ssh/id_rsa"] {
            assert!(!is_inside(&ws, sneaky), "{sneaky}");
        }
        // A not-yet-written path is judged by its existing parent
        assert!(is_inside(&ws, "src/deep/new/file.rs"));
        #[cfg(unix)]
        {
            let outside = tmp.path().join("outside");
            std::fs::create_dir_all(&outside).unwrap();
            std::os::unix::fs::symlink(&outside, ws.join("link")).unwrap();
            assert!(!is_inside(&ws, "link/file.txt"), "a symlink out of the folder is outside");
            std::os::unix::fs::symlink(tmp.path().join("nowhere"), ws.join("dangling")).unwrap();
            assert!(!is_inside(&ws, "dangling"), "a dangling symlink is refused");
            std::os::unix::fs::symlink(ws.join("src"), ws.join("inner")).unwrap();
            assert!(is_inside(&ws, "inner/ok.rs"), "a symlink within the folder stays inside");
        }
        #[cfg(not(unix))]
        let _ = tmp;
    }

    #[test]
    fn reads_are_free_inside_and_ask_outside() {
        let (tmp, ws) = folder();
        assert_eq!(decide("Read", &json!({"file_path": "src/x.rs"}), Some(&ws)), BuiltinDecision::Allow);
        assert_eq!(decide("Grep", &json!({"pattern": "fn"}), Some(&ws)), BuiltinDecision::Allow);
        assert_eq!(decide("Glob", &json!({"pattern": "**/*.rs", "path": ws.display().to_string()}), Some(&ws)), BuiltinDecision::Allow);
        let secret = tmp.path().join(".ssh/id_rsa").display().to_string();
        assert_eq!(decide("Read", &json!({"file_path": secret}), Some(&ws)), BuiltinDecision::Ask { outside_folder: true });
    }

    fn smart(tool: &str, input: Value, ws: &Path) -> bool {
        smart_verdict(tool, &input, Some(ws)).is_allowed()
    }

    // Rigel's deny-list repros (smart-approvals gate, 2026-10-21)
    #[test]
    fn smart_reads_of_system_secrets_ask_like_bash() {
        let (_tmp, ws) = folder();
        for path in [
            "/etc/shadow",
            "/etc/shadow-",
            "/etc/gshadow",
            "/etc/sudoers",
            "/etc/sudoers.d/90-cloud",
            "/etc/ssh/ssh_host_ed25519_key",
            "/etc/ssl/private/server.crt",
            "/private/etc/master.passwd",
            "/ETC/SHADOW",
        ] {
            assert!(!smart("Read", json!({"file_path": path}), &ws), "{path}");
        }
        assert!(smart("Read", json!({"file_path": "/etc/ssh/ssh_host_ed25519_key.pub"}), &ws));
        assert!(smart("Read", json!({"file_path": "/etc/hostname"}), &ws));
        assert!(!smart("Glob", json!({"pattern": "/etc/ssh/*_key"}), &ws));
    }

    #[test]
    fn malformed_read_input_asks() {
        let (_tmp, ws) = folder();
        for (tool, input) in [
            ("Read", json!({})),
            ("Read", Value::Null),
            ("Read", json!([])),
            ("Read", json!({"file_path": null})),
            ("Read", json!({"file_path": ["/etc/passwd"]})),
            ("Read", json!({"file_path": 7})),
            ("Read", json!({"file_path": "  "})),
            ("Grep", json!({"pattern": "x", "path": null})),
            ("Grep", json!({"pattern": "x", "path": {"a": 1}})),
            ("Grep", json!({"path": "src"})),
            ("Glob", json!({})),
            ("Glob", json!({"pattern": null})),
            ("LS", json!({"path": false})),
            ("NotebookRead", json!({})),
        ] {
            assert_eq!(decide(tool, &input, Some(&ws)), BuiltinDecision::Ask { outside_folder: true }, "{tool} {input}");
            assert!(!smart_verdict(tool, &input, Some(&ws)).is_allowed(), "{tool} {input}");
        }
        assert_eq!(decide("Read", &json!({"file_path": "src/a.go"}), Some(&ws)), BuiltinDecision::Allow);
        assert_eq!(decide("Grep", &json!({"pattern": "x"}), Some(&ws)), BuiltinDecision::Allow);
    }

    #[test]
    fn glob_braces_and_symlinked_roots_are_judged_where_they_lead() {
        let (_tmp, ws) = folder();
        for pattern in ["{../..,x}/*", "{x,/etc}/*", "{x,~}/.ssh/*", "src/{a,{b,../../..}}/*", "{a,b"] {
            let input = json!({"pattern": pattern});
            assert_eq!(decide("Glob", &input, Some(&ws)), BuiltinDecision::Ask { outside_folder: true }, "{pattern}");
        }
        assert!(!smart("Glob", json!({"pattern": "{x,/home/*/.ssh}/*"}), &ws));
        assert!(!smart("Glob", json!({"pattern": "{x,/proc/self}/environ"}), &ws));
        assert!(!smart("Glob", json!({"pattern": "{x,~}/*"}), &ws));
        let many = "{a,b,c,d}{a,b,c,d}{a,b,c,d}{a,b}/*";
        assert!(!smart("Glob", json!({"pattern": many}), &ws));
        assert_eq!(decide("Glob", &json!({"pattern": "src/{a,b}/*.rs"}), Some(&ws)), BuiltinDecision::Allow);
        assert_eq!(expand_braces("a{b,c{d,e}}f").unwrap(), ["abf", "acdf", "acef"]);
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink("/etc", ws.join("etclink")).unwrap();
            assert!(!smart("Glob", json!({"pattern": "x", "path": "etclink"}), &ws));
            assert!(!smart("Glob", json!({"pattern": "etclink/*"}), &ws));
            assert!(!smart("Grep", json!({"pattern": "x", "path": "etclink"}), &ws));
        }
    }

    #[test]
    fn web_fetches_of_kwnt_itself_ask_in_every_mode() {
        for url in [
            "http://localhost:8799/api/passwords/store",
            "http://127.0.0.1:8799",
            "http://[::1]:8800/",
            "http://0.0.0.0:8799/api/spaces",
            "http://localhost:3000/api/spaces",
            "http://2130706433:8799/api/passwords/store",
            "http://169.254.169.254/latest/meta-data/",
            "http://192.168.1.1/",
        ] {
            let input = json!({"url": url, "prompt": "read it"});
            assert_eq!(decide("WebFetch", &input, None), BuiltinDecision::Ask { outside_folder: false }, "{url}");
            assert!(!smart_verdict("WebFetch", &input, None).is_allowed(), "{url}");
        }
        assert_eq!(decide("WebFetch", &json!({"prompt": "x"}), None), BuiltinDecision::Ask { outside_folder: false });
        // (a public IP, so the test needs no DNS; names are covered in fetch_risk's tests)
        for url in ["https://93.184.216.34/api/x", "http://localhost:3000/"] {
            assert_eq!(decide("WebFetch", &json!({"url": url, "prompt": "x"}), None), BuiltinDecision::Allow, "{url}");
        }
    }

    #[test]
    fn smart_reads_of_live_system_data_ask() {
        let (_tmp, ws) = folder();
        for path in ["/proc/self/environ", "/proc/1/environ", "/PROC/self/environ", "/proc/self/root/etc/passwd", "/sys/kernel/x", "/dev/stdin", "/run/secrets/x", "/var/run/docker.sock"] {
            assert!(!smart("Read", json!({"file_path": path}), &ws), "{path}");
        }
        assert!(!smart("Grep", json!({"pattern": "TOKEN", "path": "/proc/self"}), &ws));
        assert!(!smart("Glob", json!({"pattern": "/proc/*/environ"}), &ws));
        #[cfg(unix)]
        {
            // A symlink in the folder that points into /proc
            std::os::unix::fs::symlink("/proc/self", ws.join("me")).unwrap();
            assert_eq!(decide("Read", &json!({"file_path": "me/environ"}), Some(&ws)), BuiltinDecision::Ask { outside_folder: true });
            assert!(!smart("Read", json!({"file_path": "me/environ"}), &ws));
        }
    }

    #[test]
    fn smart_credential_names_match_without_regard_to_case_and_cover_more_places() {
        let (_tmp, ws) = folder();
        for path in [
            "/home/x/.SSH/id_rsa", "/srv/app/.ENV", "/srv/app/.Env.local", "/Users/x/Library/keychains/login.keychain-db",
            "/Users/x/Library/Application Support/google/Chrome/Default/Cookies", "/home/x/.Config/GH/hosts.yml",
            "/home/x/.azure/accessTokens.json", "/home/x/.pgpass", "/home/x/.vault-token", "/home/x/.kube/config",
            "/home/x/.cargo/credentials.toml", "/home/x/.config/Bitwarden CLI/data.json", "/home/x/.local/share/keyrings/login.keyring",
            "/home/x/.bash_history", "/etc/ssl/private/server.key", "/opt/vault.kdbx", "/home/x/.kwnt/secrets.json",
        ] {
            assert!(!smart("Read", json!({"file_path": path}), &ws), "{path}");
        }
        assert!(smart("Read", json!({"file_path": "/etc/hostname"}), &ws), "ordinary reads outside still run");
    }

    #[test]
    fn smart_relative_reads_count_from_the_bots_folder() {
        let (tmp, ws) = folder();
        std::fs::create_dir_all(tmp.path().join(".ssh")).unwrap();
        std::fs::write(tmp.path().join(".ssh/id_rsa"), "k").unwrap();
        std::fs::write(tmp.path().join("notes.txt"), "n").unwrap();
        assert!(!smart("Read", json!({"file_path": "../.ssh/id_rsa"}), &ws));
        assert!(!smart("Read", json!({"file_path": "src/../../.ssh/id_rsa"}), &ws));
        assert!(smart("Read", json!({"file_path": "../notes.txt"}), &ws));
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(tmp.path().join(".ssh"), ws.join("keys")).unwrap();
            assert!(!smart("Read", json!({"file_path": "keys/id_rsa"}), &ws), "a symlink to a key folder");
        }
    }

    #[test]
    fn smart_searches_from_root_home_or_above_credentials_ask() {
        let (tmp, ws) = folder();
        #[cfg(unix)]
        let (home, homes) = (std::env::var("HOME").unwrap_or_else(|_| "/root".into()), ["/home", "/Users"]);
        #[cfg(windows)]
        let (home, homes) = (std::env::var("USERPROFILE").unwrap(), [r"C:\Users", "/Users"]);
        for root in ["/", homes[0], homes[1], home.as_str()] {
            assert!(!smart("Grep", json!({"pattern": "x", "path": root}), &ws), "Grep {root}");
            assert!(!smart("Glob", json!({"pattern": "**/*", "path": root}), &ws), "Glob {root}");
        }
        // A folder that holds a credential folder somewhere below
        let other = tmp.path().join("other");
        std::fs::create_dir_all(other.join("app/config")).unwrap();
        std::fs::write(other.join("app/readme.md"), "r").unwrap();
        let other_s = other.display().to_string();
        assert!(smart("Grep", json!({"pattern": "x", "path": other_s}), &ws), "a plain folder outside");
        std::fs::write(other.join("app/config/.env"), "SECRET=1").unwrap();
        assert!(!smart("Grep", json!({"pattern": "SECRET", "path": other_s}), &ws), "a .env deep below");
        assert!(!smart("Glob", json!({"pattern": format!("{other_s}/**/*")}), &ws));
    }

    #[cfg(windows)]
    #[test]
    fn smart_windows_paths_with_backslashes_and_drives_ask() {
        let (_tmp, ws) = folder();
        for path in [
            r"C:\Users\x\.ssh\id_rsa",
            r"c:\users\x\.SSH\id_ed25519",
            r"C:\Users\x\.kwnt\secrets.json",
            r"\\?\C:\Users\x\.aws\credentials",
            r"\\host\share\x\.env",
            r"D:\keys\server.pem",
            r"C:\Users\x\AppData\Roaming\gh\hosts.yml",
            r"C:\Users\x\AppData\Local\Google\Chrome\User Data\Default\Cookies",
            r"C:\Users\x\AppData\Roaming\Microsoft\Protect\S-1-5-21\key",
            r"C:\Users\x\AppData\Local\Microsoft\Credentials\ABC",
            "C:/Users/x/.ssh/config",
        ] {
            assert!(!smart("Read", json!({"file_path": path}), &ws), "{path}");
        }
        assert!(!smart("Grep", json!({"pattern": "x", "path": r"C:\"}), &ws), "a whole drive");
        assert!(smart("Read", json!({"file_path": r"C:\Windows\win.ini"}), &ws), "ordinary reads outside still run");
        assert_eq!(path_text(Path::new(r"\\?\UNC\host\share\A")), "//host/share/a");
        assert_eq!(path_text(Path::new(r"C:\Users\X")), "/users/x");
    }

    #[test]
    fn globs_cannot_escape_through_their_pattern() {
        let (tmp, ws) = folder();
        // Under plain ask: an absolute or `..` pattern is outside, whatever `path` says
        for pattern in ["/home/**/.ssh/*", "../../**/*", "src/**/../../../*", "~/.aws/*"] {
            assert_eq!(decide("Glob", &json!({"pattern": pattern}), Some(&ws)), BuiltinDecision::Ask { outside_folder: true }, "{pattern}");
            assert_eq!(
                decide("Glob", &json!({"pattern": pattern, "path": ws.display().to_string()}), Some(&ws)),
                BuiltinDecision::Ask { outside_folder: true },
                "{pattern} with path"
            );
        }
        assert_eq!(decide("Glob", &json!({"pattern": "src/**/*.rs"}), Some(&ws)), BuiltinDecision::Allow);
        assert!(!smart("Glob", json!({"pattern": "/home/**/.ssh/*"}), &ws));
        let _ = tmp;
    }

    #[test]
    fn shell_and_unknown_tools_ask() {
        let (_tmp, ws) = folder();
        assert_eq!(decide("Bash", &json!({"command": "ls"}), Some(&ws)), BuiltinDecision::Ask { outside_folder: false });
        assert_eq!(decide("SomeFutureTool", &json!({}), Some(&ws)), BuiltinDecision::Ask { outside_folder: false });
    }

    // Unix paths in shell text (shell_risk reads a backslash as an escape)
    #[cfg(unix)]
    #[test]
    fn a_linked_folder_is_read_like_the_folder_and_never_written() {
        let (tmp, ws) = folder();
        let linked = tmp.path().join("engine-core");
        std::fs::create_dir_all(linked.join("src")).unwrap();
        std::fs::write(linked.join("src/lib.rs"), "").unwrap();
        let linked = linked.canonicalize().unwrap();
        let l = std::slice::from_ref(&linked);
        let at = |rel: &str| linked.join(rel).display().to_string();
        let read = LinkedCall::Read(linked.clone());
        let write = LinkedCall::Write(linked.clone());

        assert_eq!(linked_call("Read", &json!({"file_path": at("src/lib.rs")}), Some(&ws), l), read);
        assert_eq!(linked_call("Grep", &json!({"pattern": "fn", "path": at("src")}), Some(&ws), l), read);
        assert_eq!(linked_call("Glob", &json!({"pattern": format!("{}/**/*.rs", linked.display())}), Some(&ws), l), read);
        assert_eq!(linked_call("Read", &json!({"file_path": "../engine-core/src/lib.rs"}), Some(&ws), l), read, "relative to the bot's folder");
        assert_eq!(linked_call("Read", &json!({"file_path": at(".env")}), Some(&ws), l), LinkedCall::None, "a credential still asks");
        assert_eq!(linked_call("Read", &json!({"file_path": ws.join("src/a.rs").display().to_string()}), Some(&ws), l), LinkedCall::None);
        assert_eq!(linked_call("Read", &json!({"file_path": at("src/lib.rs")}), Some(&ws), &[]), LinkedCall::None, "not linked");

        for tool in ["Write", "Edit", "MultiEdit", "NotebookEdit"] {
            assert_eq!(linked_call(tool, &json!({"file_path": at("src/lib.rs"), "notebook_path": at("a.ipynb")}), Some(&ws), l), write, "{tool}");
        }
        assert_eq!(linked_call("Write", &json!({"file_path": ws.join("src/new.rs").display().to_string()}), Some(&ws), l), LinkedCall::None);

        let bash = |c: String| linked_call("Bash", &json!({"command": c}), Some(&ws), l);
        assert_eq!(bash(format!("cat {}", at("src/lib.rs"))), LinkedCall::None, "a read-only command there runs as before");
        assert_eq!(bash(format!("rm {}", at("src/lib.rs"))), write);
        let git = LinkedCall::Git(linked.clone());
        assert_eq!(bash(format!("cd {} && git push origin main", linked.display())), git);
        assert_eq!(bash(format!("cd {} && git commit -am x", linked.display())), git);
        assert_eq!(bash("cd ../engine-core && touch x".into()), write, "named by its own name");
        assert_eq!(bash("cargo build".into()), LinkedCall::None);
    }

    #[cfg(unix)]
    #[test]
    fn git_never_runs_in_a_linked_folder_even_to_read() {
        let (tmp, ws) = folder();
        let linked = tmp.path().join("engine-core");
        std::fs::create_dir_all(&linked).unwrap();
        let linked = linked.canonicalize().unwrap();
        let l = std::slice::from_ref(&linked);
        let bash = |c: String| linked_call("Bash", &json!({"command": c}), Some(&ws), l);
        let git = LinkedCall::Git(linked.clone());
        let at = linked.display();

        // A repo's own config can run commands on any git call, so reading with git is refused too
        for command in [
            format!("git -C {at} status"),
            format!("git -C {at} log --oneline"),
            format!("cd {at} && git diff"),
            format!("cd {at}; GIT_PAGER=cat git show HEAD"),
            format!("(cd {at} && /usr/bin/git status)"),
            format!("env LC_ALL=C git -C {at} status"),
            format!("echo $(git -C {at} rev-parse HEAD)"),
            "git -C ../engine-core status".to_string(),
        ] {
            assert_eq!(bash(command.clone()), git, "{command}");
        }
        // The plain write line stays for writes that don't run git
        assert_eq!(bash(format!("rm -rf {at}")), LinkedCall::Write(linked.clone()));
        // git in the bot's own folder, naming no linked folder, is left to the ordinary checks
        assert_eq!(bash("git status".into()), LinkedCall::None);
        assert_eq!(bash("git log --oneline -5".into()), LinkedCall::None);
        // A word that only contains "git" isn't git
        assert!(!runs_git(&format!("ls {at}/digits")));
        assert!(!runs_git("cat .gitignore"));
        assert!(runs_git("ls && git status"));
        assert!(runs_git("sudo git status"));
        assert!(runs_git("C:\\Git\\bin\\git.exe status"));
        assert_eq!(LINKED_NO_GIT, "git doesn't run in linked folders in this version: look at files there with Read, Glob or Grep. Nothing ran.");
    }
}
