//! fw-no-build-before-ok (#1782): no code before the plan is approved.
//!
//! When a team chat's open Framework change stops before its build and the person hasn't passed
//! that stop yet ([`super::stage_engine::code_lock`]), every Claude CLI turn in that chat is
//! "plan locked": kwant itself, not only the prompt, refuses its code edits and commits. The lock
//! is held by turn id from the turn's start ([`hold`]) until `mcp_runtime::finish_turn` drops it
//! ([`release`]), and checked where claude asks kwant about each of its own tool calls: the
//! PreToolUse hook (which runs before claude's own allow rules) and the permission prompt tool.
//!
//! A locked turn may still write the Framework's planning documents ([`planning_paths`]): Spec
//! Kit's `specs/`, OpenSpec's `openspec/`… and commit them when nothing else is staged. kwant
//! default keeps its plan in the chat, so its locked turns write and commit nothing.
//!
//! plan-lock-every-engine (#1880): the same lock holds on every engine, not only claude's own tools.
//! - Every engine's app (MCP) tools go through kwant's gateway, [`crate::mcp::session`], which asks
//!   [`check_mcp`] before each call: claude, codex, grok and the API engines alike.
//! - codex and grok have no hook kwant can answer for their own shell and file tools, so a locked
//!   turn starts them held ([`crate::drivers::TurnInput::plan_lock`]): codex in its read-only
//!   sandbox, grok with edit rules for the planning paths only. Every other CLI refuses a locked turn.

use crate::mcp::{builtin_tools, shell_risk};
use serde_json::Value;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex};

/// A locked turn's rules: where its Framework's steps before the build write their documents.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlanLock {
    /// Folders relative to the bot's folder, each ending in `/`.
    pub paths: &'static [&'static str],
}

impl PlanLock {
    /// The lock for a change that runs Framework `framework_id`.
    pub fn for_framework(framework_id: &str) -> Self {
        Self { paths: planning_paths(framework_id) }
    }

    /// The lock whose planning paths are `paths` (a driver's [`crate::drivers::TurnInput::plan_lock`]);
    /// paths no Framework uses get none, the strictest lock.
    pub fn from_paths(paths: &[String]) -> Self {
        let same = |known: &[&str]| known.len() == paths.len() && known.iter().zip(paths).all(|(k, p)| k == p);
        Self { paths: PLANNING_PATHS.iter().map(|(_, known)| *known).find(|known| same(known)).unwrap_or(&[]) }
    }
}

/// Where each built-in Framework's steps before the build write, read from its `stages/*.md`.
/// An unknown Framework gets none (the strictest lock).
const PLANNING_PATHS: &[(&str, &[&str])] = &[
    // plan.md: "Writes no extra files. The plan stays in the chat."
    ("kwant", &[]),
    // constitution → analyze: .specify/memory/constitution.md, .specify/feature.json, specs/<n>-<name>/…
    ("spec-kit", &["specs/", ".specify/"]),
    // explore writes nothing; propose: openspec/changes/<name>/…, openspec/config.yaml
    ("openspec", &["openspec/"]),
    // brief → story-plan: _bmad-output/…
    ("bmad", &["_bmad-output/"]),
    // brainstorm and plan: docs/superpowers/specs|plans/…, committed on the change's branch
    ("superpowers", &["docs/superpowers/"]),
];

pub fn planning_paths(framework_id: &str) -> &'static [&'static str] {
    PLANNING_PATHS.iter().find(|(id, _)| *id == framework_id).map(|(_, p)| *p).unwrap_or(&[])
}

/// What a locked codex turn reads in its prompt: its sandbox refuses every write, so the plan goes
/// in the reply.
pub const READ_ONLY_NOTE: &str = "[Plan lock] The person hasn't approved the plan yet (the change stops before the build), \
     so this turn runs read-only: file edits, commits and commands that write all fail. Read what you need, \
     post the plan in your reply and end with `Done:`.";

/// What a refused call's step shows (as [`crate::mcp::PREPUSH_BLOCKED_STEP_DETAIL`] does).
pub const STEP_DETAIL: &str = "Waits for the plan's approval; nothing ran";

/// Locked turns, by turn id.
static LOCKED: LazyLock<Mutex<HashMap<String, PlanLock>>> = LazyLock::new(Default::default);

fn locked() -> std::sync::MutexGuard<'static, HashMap<String, PlanLock>> {
    LOCKED.lock().unwrap_or_else(|e| e.into_inner())
}

/// Turn `turn_id` runs plan locked until [`release`].
pub fn hold(turn_id: &str, lock: PlanLock) {
    locked().insert(turn_id.to_string(), lock);
}

/// Turn `turn_id`'s lock, if it has one.
pub fn of(turn_id: &str) -> Option<PlanLock> {
    locked().get(turn_id).cloned()
}

/// Turn `turn_id` ended.
pub fn release(turn_id: &str) {
    locked().remove(turn_id);
}

/// A lock [`hold_while`] holds until it is dropped.
#[must_use = "the lock is released when this is dropped"]
pub struct Held(String);

impl Drop for Held {
    fn drop(&mut self) {
        release(&self.0);
    }
}

/// [`hold`] for a driver that calls tools under its own turn id (the API engines, #1880): the
/// lock lasts until the returned guard is dropped, an aborted turn included.
pub fn hold_while(turn_id: &str, lock: PlanLock) -> Held {
    hold(turn_id, lock);
    Held(turn_id.to_string())
}

/// The text the model reads when a call is refused.
pub fn message(lock: &PlanLock) -> String {
    let mut text = "The person hasn't approved the plan yet (the change stops before the build), so code changes \
                    and commits wait: post the plan and end with `Done:`."
        .to_string();
    if !lock.paths.is_empty() {
        let paths: Vec<String> = lock.paths.iter().map(|p| format!("`{p}`")).collect();
        text.push_str(&format!(
            " Until then you may write, and commit on their own, only the Framework's planning documents under {}.",
            paths.join(" or ")
        ));
    }
    text
}

/// Why turn `turn_id` may not run claude's tool `tool` with `input` in folder `cwd`; `None` when it
/// may (the turn isn't locked, or the call is allowed while locked). Runs the checks that call git
/// off the async threads.
pub async fn check(turn_id: &str, tool: &str, input: &Value, cwd: Option<&Path>) -> Option<String> {
    let lock = of(turn_id)?;
    let (tool, input, cwd) = (tool.to_string(), input.clone(), cwd.map(Path::to_path_buf));
    let fallback = message(&lock);
    tokio::task::spawn_blocking(move || {
        let folder = builtin_tools::canonical_folder(cwd.as_deref());
        refusal(&lock, &tool, &input, folder.as_deref())
    })
    .await
    .unwrap_or(Some(fallback))
}

/// [`check`] for an app (MCP) tool, from kwant's gateway on every engine: why turn `turn_id` may
/// not call `server`'s `tool` (`read_only`: the server marks it so) with `input`, in folder `cwd`.
pub async fn check_mcp(turn_id: &str, server: &str, tool: &str, read_only: bool, input: &Value, cwd: Option<&Path>) -> Option<String> {
    let lock = of(turn_id)?;
    let (server, tool, input, cwd) = (server.to_string(), tool.to_string(), input.clone(), cwd.map(Path::to_path_buf));
    let fallback = message(&lock);
    tokio::task::spawn_blocking(move || {
        let folder = builtin_tools::canonical_folder(cwd.as_deref());
        mcp_refusal(&lock, &server, &tool, read_only, &input, folder.as_deref())
    })
    .await
    .unwrap_or(Some(fallback))
}

/// Why a locked turn may not run claude's tool `tool` with `input` in `folder` (canonical: symlinks
/// followed), or `None` when it may:
/// - `Write`, `Edit`, `MultiEdit`, `NotebookEdit`: only a file inside the folder and under the
///   planning paths;
/// - `Bash`: a command that only reads, or one whose every simple command is allowed ([`simple_allowed`]);
/// - `PowerShell`: never, as the Bash rules can't read it;
/// - an app tool `mcp__<server>__<tool>`: as [`mcp_refusal`] says;
/// - every other tool (Read, Grep, Task…) as usual.
///
/// With no folder, every write and every Bash command that doesn't only read is refused.
pub fn refusal(lock: &PlanLock, tool: &str, input: &Value, folder: Option<&Path>) -> Option<String> {
    if let Some((server, name)) = crate::mcp::split_tool_name(tool) {
        return mcp_refusal(lock, server, name, false, input, folder);
    }
    let allowed = match tool {
        "Write" | "Edit" | "MultiEdit" => input["file_path"].as_str().is_some_and(|p| planning(lock, folder, p)),
        "NotebookEdit" => input["notebook_path"].as_str().is_some_and(|p| planning(lock, folder, p)),
        "Bash" => input["command"].as_str().is_some_and(|c| bash_allowed(lock, folder, c)),
        builtin_tools::POWERSHELL => false,
        _ => return None,
    };
    (!allowed).then(|| message(lock))
}

/// App tool name words that commit, push, merge or swap the folder's files: never while locked
/// (a lookup aside: `list_commits`, `get_pull_request`).
const GIT_WORDS: &[&str] = &["commit", "push", "merge", "rebase", "revert", "checkout", "restore", "stash", "cherry", "pull", "clone"];
/// App tool name words that run a command: its `command` (or `cmd`, `script`) goes by the Bash rules.
const SHELL_WORDS: &[&str] = &["bash", "shell", "sh", "zsh", "terminal", "exec", "execute", "command", "cmd", "script", "ssh"];
/// App tool name words that, with a `code` argument, run code: never while locked.
const RUN_CODE_WORDS: &[&str] = &["run", "eval"];
/// App tool name words that change a file or folder: every path it names must be a planning path.
const FILE_WORDS: &[&str] = &[
    "write", "edit", "create", "delete", "remove", "rm", "move", "mv", "rename", "replace", "insert", "append", "mkdir",
    "save", "upload", "update", "put", "copy", "cp", "touch", "patch", "apply", "multiedit", "set", "add", "change",
    "modify", "overwrite", "truncate", "chmod", "unlink", "symlink", "link",
];
/// First words of an app tool that only looks something up (with none of the words above).
const LOOKUP_WORDS: &[&str] = &["get", "list", "search", "read", "fetch", "find", "query", "view", "show", "describe", "diff", "status", "log", "stat", "ls", "cat", "grep", "glob"];
/// Argument keys that name a file or folder, matched by [`path_key`] whatever their case or `_`/`-`
/// (`filePath`, `old-path`, `NotebookPath`).
const PATH_KEYS: &[&str] = &[
    "path", "paths", "file_path", "filepath", "file", "files", "filename", "notebook_path", "source", "destination", "old_path",
    "new_path", "dir", "directory", "folder", "relative_path", "target_file",
];
/// Argument keys that hold a command to run.
const COMMAND_KEYS: &[&str] = &["command", "cmd", "script"];
/// Argument keys that move where a command runs.
const CWD_KEYS: &[&str] = &["cwd", "workdir", "working_directory", "workingDirectory", "dir", "directory"];

/// Why a locked turn may not call app (MCP) tool `tool` of `server` with `input` in `folder`, or
/// `None` when it may. One rule for every engine, read from the tool's name words
/// ([`crate::mcp::session::name_words`]) and its arguments:
/// 1. a tool the server marks read-only, or whose name starts with a lookup word and has no
///    command or file word below, runs;
/// 2. one that commits, pushes or merges (`git_commit`, `push_files`, kwant's `github__push`) waits;
/// 3. kwant's own tools (posting, asking, teammates) run;
/// 4. one that runs a command (`execute_shell`, `run_command`, `bash`), or takes one in a
///    `command`/`cmd`/`script` argument whatever its name (`run`, `start_process`), goes by the Bash
///    rules ([`bash_allowed`]) in the bot's folder, and waits when it names another folder, an argv
///    list or no command; a `run`/`eval` tool with a `code` argument (`run_python`) waits;
/// 5. one that changes files (`write_file`, `edit_file`, `create_directory`, `move_file`) runs only
///    when every path it names is a planning path, and a patch (`apply_patch`) always waits, since
///    its paths sit inside its text;
/// 6. anything else (a browser click, a message, an issue) runs, as claude's other tools do.
pub fn mcp_refusal(lock: &PlanLock, server: &str, tool: &str, read_only: bool, input: &Value, folder: Option<&Path>) -> Option<String> {
    let words = crate::mcp::session::name_words(tool);
    let has = |list: &[&str]| words.iter().any(|w| list.contains(&w.as_str()));
    let lookup = words.first().is_some_and(|w| LOOKUP_WORDS.contains(&w.as_str())) && !has(SHELL_WORDS) && !has(FILE_WORDS);
    if read_only || lookup {
        return None;
    }
    let refused = Some(message(lock));
    if has(GIT_WORDS) {
        return refused;
    }
    if server == crate::mcp::SELF_SERVER_NAME || server == crate::mcp::RESERVED_SERVER_NAME {
        return None;
    }
    // A tool that takes a command runs it, whatever its name (`run`, `start_process`)
    let takes_command = COMMAND_KEYS.iter().any(|k| matches!(input.get(*k), Some(Value::String(_) | Value::Array(_))));
    if has(SHELL_WORDS) || takes_command {
        let moved = CWD_KEYS.iter().filter_map(|k| input.get(*k)).any(|v| match (v.as_str(), folder) {
            (Some(dir), Some(f)) => !same_folder(f, dir),
            _ => true,
        });
        let command = COMMAND_KEYS.iter().find_map(|k| input.get(*k)).and_then(Value::as_str);
        return match command {
            Some(c) if !moved && bash_allowed(lock, folder, c) => None,
            _ => refused,
        };
    }
    // Code the Bash rules can't read (`run_python`, `run_code`, `eval`)
    if has(RUN_CODE_WORDS) && input.get("code").is_some() {
        return refused;
    }
    if words.iter().any(|w| w == "patch") {
        return refused;
    }
    if has(FILE_WORDS) {
        let mut paths = Vec::new();
        let args = input.as_object().into_iter().flatten().filter(|(key, _)| path_key(key));
        for (_, value) in args {
            match value {
                Value::String(p) => paths.push(p.as_str()),
                Value::Array(list) => {
                    for v in list {
                        // `files: [{"path": …}]` (GitHub's push_files) or plain strings
                        match v.as_str().or_else(|| v["path"].as_str()) {
                            Some(p) => paths.push(p),
                            None => return refused,
                        }
                    }
                }
                _ => return refused,
            }
        }
        // A write that names no file (an issue, a message) changes no code
        return (!paths.is_empty() && !paths.iter().all(|p| planning(lock, folder, p))).then(|| message(lock));
    }
    None
}

/// Whether argument `key` of an app tool names a file or folder: a [`PATH_KEYS`] entry once both
/// are lowercased with `_` and `-` removed, so `filePath`, `FILE_PATH` and `file-path` all count.
fn path_key(key: &str) -> bool {
    let plain = |k: &str| k.chars().filter(|c| *c != '_' && *c != '-').flat_map(char::to_lowercase).collect::<String>();
    let key = plain(key);
    PATH_KEYS.iter().any(|k| plain(k) == key)
}

/// Whether `path` (absolute, or relative to `folder`) is inside `folder` and under a planning path
/// (or is one), judged like [`builtin_tools::inside_rel`]: symlinks followed, `..` and `~` refused.
fn planning(lock: &PlanLock, folder: Option<&Path>, path: &str) -> bool {
    let Some(folder) = folder else { return false };
    let Some(rel) = builtin_tools::inside_rel(folder, path) else { return false };
    under(lock, Path::new(&rel))
}

fn under(lock: &PlanLock, rel: &Path) -> bool {
    lock.paths.iter().any(|p| rel.starts_with(p.trim_end_matches('/')))
}

fn bash_allowed(lock: &PlanLock, folder: Option<&Path>, command: &str) -> bool {
    let Some(folder) = folder else { return false };
    if shell_risk::reads_only(command, folder) {
        return true;
    }
    let Some(commands) = shell_risk::plain_commands(command) else { return false };
    !commands.is_empty() && commands.iter().all(|words| simple_allowed(lock, folder, words))
}

/// One simple command of a locked turn's Bash call (quotes removed, no redirect to a file, no
/// glob or `~`). Allowed:
/// - a command that only reads ([`shell_risk::reads_only`]);
/// - `cd` to the folder itself;
/// - `mkdir [-p]` and `git add [--]` of planning paths only;
/// - `git switch -c <name>`, `git checkout -b <name>`: a new branch, no file changes;
/// - `git commit` without `-a`, `-i`, `-o`, `--amend` or paths, when everything staged is under
///   the planning paths ([`staged_planning`]).
fn simple_allowed(lock: &PlanLock, folder: &Path, words: &[String]) -> bool {
    let w: Vec<&str> = words.iter().map(String::as_str).collect();
    let paths_only = |args: &[&str]| {
        args.iter().any(|a| !a.starts_with('-')) && args.iter().all(|a| a.starts_with('-') || planning(lock, Some(folder), a))
    };
    match w.as_slice() {
        ["cd", dir] => same_folder(folder, dir),
        ["mkdir", args @ ..] => args.iter().all(|a| !a.starts_with('-') || matches!(*a, "-p" | "--parents" | "--")) && paths_only(args),
        ["git", "add", args @ ..] => args.iter().all(|a| !a.starts_with('-') || *a == "--") && paths_only(args),
        ["git", "switch", "-c", name] | ["git", "checkout", "-b", name] => !name.starts_with('-'),
        ["git", "commit", args @ ..] => commit_options_ok(args) && staged_planning(lock, folder),
        _ => !words.iter().any(|w| w.contains('\'')) && shell_risk::reads_only(&quoted(words), folder),
    }
}

fn same_folder(folder: &Path, dir: &str) -> bool {
    if dir.starts_with('~') {
        return false;
    }
    let p = Path::new(dir);
    let joined = if p.is_absolute() { p.to_path_buf() } else { folder.join(p) };
    joined.canonicalize().is_ok_and(|real| real == folder)
}

fn quoted(words: &[String]) -> String {
    words.iter().map(|w| format!("'{w}'")).collect::<Vec<_>>().join(" ")
}

/// `git commit` options that take a value (the next word, or `--opt=value` / `-mvalue`).
const COMMIT_VALUED: &[&str] = &[
    "-m", "--message", "-F", "--file", "-C", "--reuse-message", "-c", "--reedit-message", "-t", "--template", "--author",
    "--date", "--cleanup", "--trailer", "--fixup", "--squash",
];
/// `git commit` options that change nothing about which files go in.
const COMMIT_FLAGS: &[&str] = &[
    "-s", "--signoff", "--no-signoff", "-q", "--quiet", "-v", "--verbose", "-n", "--no-verify", "--verify", "--no-edit",
    "-e", "--edit", "--allow-empty", "--allow-empty-message", "--no-gpg-sign", "--status", "--no-status",
];

/// Whether `a` is a valued `git commit` option with its value in the same word: `--opt=value`
/// (long) or `-mvalue` (short `-m/-F/-C/-c/-t`).
fn valued_glued(a: &str) -> bool {
    if a.starts_with("--") {
        a.split_once('=').is_some_and(|(opt, _)| COMMIT_VALUED.contains(&opt))
    } else {
        a.len() > 2 && ["-m", "-F", "-C", "-c", "-t"].iter().any(|s| a.starts_with(*s))
    }
}

/// Whether `args` of `git commit` commit only what is staged: no `-a`, `-i`, `-o`, `--amend`,
/// pathspec or option kwant doesn't know.
fn commit_options_ok(args: &[&str]) -> bool {
    let mut i = 0;
    while i < args.len() {
        let a = args[i];
        if COMMIT_FLAGS.contains(&a) {
            i += 1;
        } else if COMMIT_VALUED.contains(&a) {
            if i + 1 >= args.len() {
                return false;
            }
            i += 2;
        } else if valued_glued(a) {
            i += 1;
        } else {
            // -a, --all, -i, -o, --amend, `--`, a path, anything unknown
            return false;
        }
    }
    true
}

/// Whether everything staged in `folder`'s repository is a file inside `folder` under the planning
/// paths (and at least one planning path exists). A repository kwant can't read counts as no.
fn staged_planning(lock: &PlanLock, folder: &Path) -> bool {
    if lock.paths.is_empty() {
        return false;
    }
    let git = |args: &[&str]| {
        // The helper drops kwant's GIT_* vars and ignores hooks, fsmonitor and system config a
        // bot's folder could plant (D4c)
        crate::server::dev::git::host_git_command_blocking("git")
            .arg("-C")
            .arg(folder)
            .args(args)
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| o.stdout)
    };
    let (Some(top), Some(staged)) = (git(&["rev-parse", "--show-toplevel"]), git(&["diff", "--cached", "--name-only", "-z"])) else {
        return false;
    };
    let top = PathBuf::from(String::from_utf8_lossy(&top).trim_end_matches(['\n', '\r']));
    let top = top.canonicalize().unwrap_or(top);
    staged
        .split(|b| *b == 0)
        .filter(|p| !p.is_empty())
        .all(|p| planning(lock, Some(folder), &top.join(&*String::from_utf8_lossy(p)).to_string_lossy()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::framework_changes::{Change, StepState};
    use crate::server::stage_engine::locks_code;
    use crate::teams::methods::{self, Method};
    use serde_json::json;

    fn folder() -> (tempfile::TempDir, PathBuf) {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().canonicalize().unwrap();
        (tmp, path)
    }

    fn spec_kit() -> PlanLock {
        PlanLock::for_framework("spec-kit")
    }

    fn kwant() -> PlanLock {
        PlanLock::for_framework("kwant")
    }

    #[cfg(unix)]
    fn write(lock: &PlanLock, folder: &Path, path: &str) -> Option<String> {
        refusal(lock, "Write", &json!({"file_path": path, "content": "x"}), Some(folder))
    }

    #[cfg(unix)]
    fn bash(lock: &PlanLock, folder: &Path, command: &str) -> Option<String> {
        refusal(lock, "Bash", &json!({"command": command}), Some(folder))
    }

    #[test]
    fn each_framework_has_its_planning_paths() {
        assert!(planning_paths("kwant").is_empty());
        assert_eq!(planning_paths("spec-kit"), ["specs/", ".specify/"]);
        assert_eq!(planning_paths("openspec"), ["openspec/"]);
        assert_eq!(planning_paths("bmad"), ["_bmad-output/"]);
        assert_eq!(planning_paths("superpowers"), ["docs/superpowers/"]);
        assert!(planning_paths("something-new").is_empty(), "an unknown Framework writes nothing");
        // Every built-in Framework is listed, so a new pack has to say where it writes
        for m in methods::builtin() {
            assert!(PLANNING_PATHS.iter().any(|(id, _)| *id == m.id), "{} has no planning paths entry", m.id);
        }
    }

    #[test]
    fn the_message_says_why_and_names_the_planning_paths() {
        let k = message(&kwant());
        assert!(k.contains("hasn't approved the plan"), "{k}");
        assert!(k.contains("`Done:`"), "{k}");
        assert!(!k.contains("planning documents"), "{k}");
        let s = message(&spec_kit());
        assert!(s.contains("`specs/` or `.specify/`"), "{s}");
    }

    #[cfg(unix)]
    #[test]
    fn a_locked_turn_writes_only_planning_documents() {
        let (_tmp, f) = folder();
        let k = kwant();
        assert!(write(&k, &f, "src/app.py").is_some());
        assert!(write(&k, &f, &f.join("README.md").to_string_lossy()).is_some());
        assert!(write(&k, &f, "specs/001/spec.md").is_some(), "kwant default has no planning paths");
        let s = spec_kit();
        assert_eq!(write(&s, &f, "specs/001-todo/spec.md"), None);
        assert_eq!(write(&s, &f, &f.join(".specify/feature.json").to_string_lossy()), None);
        assert_eq!(write(&s, &f, "./specs/001-todo/plan.md"), None);
        assert!(write(&s, &f, "src/main.py").is_some());
        assert!(write(&s, &f, "specs-old/a.md").is_some(), "a whole path component, not a prefix");
        assert!(write(&s, &f, "specs/../src/main.py").is_some(), "no .. out of the planning path");
        assert!(write(&s, &f, "~/specs/a.md").is_some());
        assert!(write(&s, &f, "/tmp/specs/a.md").is_some(), "outside the folder");
        // Edit, MultiEdit and NotebookEdit the same way
        assert!(refusal(&s, "Edit", &json!({"file_path": "src/main.py"}), Some(&f)).is_some());
        assert_eq!(refusal(&s, "MultiEdit", &json!({"file_path": "specs/1/spec.md"}), Some(&f)), None);
        assert!(refusal(&s, "NotebookEdit", &json!({"notebook_path": "n.ipynb"}), Some(&f)).is_some());
        assert!(refusal(&s, "Write", &json!({}), Some(&f)).is_some(), "no path, no write");
        // No folder: no write at all
        assert!(refusal(&s, "Write", &json!({"file_path": "specs/1/spec.md"}), None).is_some());
    }

    #[cfg(unix)]
    #[test]
    fn a_symlink_out_of_the_planning_path_is_refused() {
        let (_tmp, f) = folder();
        std::fs::create_dir_all(f.join("src")).unwrap();
        std::os::unix::fs::symlink(f.join("src"), f.join("specs")).unwrap();
        assert!(write(&spec_kit(), &f, "specs/main.py").is_some(), "specs/ points at src/");
    }

    #[test]
    fn no_powershell_command_runs_while_locked() {
        let (_tmp, f) = folder();
        for command in ["Get-ChildItem", "ls", "git status", "Set-Content src/app.py x"] {
            assert!(refusal(&kwant(), "PowerShell", &json!({"command": command}), Some(&f)).is_some(), "{command}");
        }
        assert_eq!(refusal(&kwant(), "Bash", &json!({"command": "ls"}), Some(&f)), None, "bash is read, so a look runs");
    }

    #[test]
    fn other_tools_run_as_usual() {
        let (_tmp, f) = folder();
        for tool in [
            "Read",
            "Grep",
            "Glob",
            "WebFetch",
            "Task",
            "TodoWrite",
            "TaskCreate",
            "TaskUpdate",
            "TaskList",
            "TaskGet",
            "mcp__github__get_file",
        ] {
            assert_eq!(refusal(&kwant(), tool, &json!({"file_path": "src/app.py"}), Some(&f)), None, "{tool}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn bash_that_only_reads_runs_and_anything_that_writes_waits() {
        let (_tmp, f) = folder();
        let k = kwant();
        for ok in ["ls", "cat README.md", "git status", "git log --oneline -5", "grep -rn todo .", "ls && git diff"] {
            assert_eq!(bash(&k, &f, ok), None, "{ok}");
        }
        for no in [
            "git commit -m plan",
            "git commit -am plan",
            "git add src/app.py",
            "echo x > src/app.py",
            "touch src/app.py",
            "mkdir src",
            "rm -rf src",
            "sed -i s/a/b/ src/app.py",
            "cp a.py src/app.py",
            "python3 -c 'open(\"src/a\",\"w\")'",
            "git push",
            "npm install",
            "ls; touch x",
            "cat $HOME/x",
        ] {
            assert!(bash(&k, &f, no).is_some(), "{no}");
        }
        assert!(refusal(&k, "Bash", &json!({"command": "ls"}), None).is_some(), "no folder");
    }

    #[cfg(unix)]
    #[test]
    fn a_command_with_a_comment_is_judged_like_one_without() {
        let (_tmp, f) = folder();
        let s = spec_kit();
        for ok in ["# Look\nls -la", "# Look\ngit status\n# and read\ncat README.md", "# The folder\nmkdir -p specs/001"] {
            assert_eq!(bash(&s, &f, ok), None, "{ok}");
        }
        for no in ["# Look\ntouch src/app.py", "ls # all\ntouch src/app.py", "mkdir specs/001 # the folder\ntouch src/app.py"] {
            assert!(bash(&s, &f, no).is_some(), "{no}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn bash_may_make_and_stage_planning_folders_only() {
        let (_tmp, f) = folder();
        let s = spec_kit();
        assert_eq!(bash(&s, &f, "mkdir -p specs/001-todo/checklists"), None);
        assert_eq!(bash(&s, &f, "mkdir -p specs/001-todo && ls specs"), None);
        assert_eq!(bash(&s, &f, &format!("cd {} && mkdir -p .specify/memory", f.display())), None);
        assert_eq!(bash(&s, &f, "git checkout -b 001-todo"), None);
        assert_eq!(bash(&s, &f, "git switch -c 001-todo"), None);
        assert!(bash(&s, &f, "mkdir -p specs/1 src").is_some());
        assert!(bash(&s, &f, "mkdir -m 777 specs/1").is_some());
        assert!(bash(&s, &f, "cd .. && mkdir specs").is_some());
        assert!(bash(&s, &f, "git add .").is_some());
        assert!(bash(&s, &f, "git add -A").is_some());
        assert!(bash(&s, &f, "git add specs/*").is_some(), "a glob kwant can't see through");
        assert!(bash(&s, &f, "git add specs src").is_some());
        assert!(bash(&s, &f, "git checkout src/app.py").is_some());
        assert!(bash(&s, &f, "mkdir specs > /tmp/x").is_some());
        assert!(bash(&s, &f, "FOO=1 mkdir specs").is_some());
    }

    #[cfg(unix)]
    fn git(folder: &Path, args: &[&str]) {
        let out = std::process::Command::new("git")
            .arg("-C")
            .arg(folder)
            .args(["-c", "user.name=t", "-c", "user.email=t@example.com"])
            .args(args)
            .output()
            .unwrap();
        assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    }

    #[cfg(unix)]
    #[test]
    fn a_commit_goes_only_when_only_planning_documents_are_staged() {
        let (_tmp, f) = folder();
        git(&f, &["init", "-q"]);
        std::fs::create_dir_all(f.join("specs/001-todo")).unwrap();
        std::fs::create_dir_all(f.join("src")).unwrap();
        std::fs::write(f.join("specs/001-todo/spec.md"), "spec").unwrap();
        std::fs::write(f.join("src/app.py"), "code").unwrap();
        let s = spec_kit();
        // Only the spec staged: the commit (and add-then-commit) may go
        git(&f, &["add", "specs/001-todo/spec.md"]);
        assert_eq!(bash(&s, &f, "git commit -m 'Add the spec'"), None);
        assert_eq!(bash(&s, &f, "git add specs/001-todo/spec.md && git commit -q -m spec --no-verify"), None);
        assert_eq!(bash(&s, &f, "git commit --message=spec --trailer 'Co-Authored-By: x'"), None);
        // Options that take in other files, or rewrite a commit, never
        for no in [
            "git commit -a -m spec",
            "git commit -am spec",
            "git commit --all -m spec",
            "git commit --amend -m spec",
            "git commit -m spec src/app.py",
            "git commit -m spec -- src/app.py",
            "git commit -i -m spec src/app.py",
            "git commit -o -m spec specs",
            "git commit -m",
            "git commit -m spec > log.txt",
        ] {
            assert!(bash(&s, &f, no).is_some(), "{no}");
        }
        // Code staged too: no commit, even of the spec
        git(&f, &["add", "src/app.py"]);
        assert!(bash(&s, &f, "git commit -m spec").is_some());
        // kwant default: no commit at all
        git(&f, &["reset", "-q", "src/app.py"]);
        assert!(bash(&kwant(), &f, "git commit -m plan").is_some());
    }

    #[cfg(unix)]
    #[test]
    fn a_commit_from_a_subfolder_still_sees_code_staged_outside_it() {
        let (_tmp, top) = folder();
        git(&top, &["init", "-q"]);
        let f = top.join("app");
        std::fs::create_dir_all(f.join("specs")).unwrap();
        std::fs::write(f.join("specs/spec.md"), "spec").unwrap();
        std::fs::write(top.join("main.py"), "code").unwrap();
        git(&top, &["add", "app/specs/spec.md"]);
        assert_eq!(bash(&spec_kit(), &f, "git commit -m spec"), None);
        git(&top, &["add", "main.py"]);
        assert!(bash(&spec_kit(), &f, "git commit -m spec").is_some(), "main.py is outside the bot's folder");
    }

    #[test]
    fn commit_options() {
        assert!(commit_options_ok(&[]));
        assert!(commit_options_ok(&["-m", "x", "-s", "--author", "A <a@b>", "-mmore", "--date=now"]));
        assert!(!commit_options_ok(&["-a"]));
        assert!(!commit_options_ok(&["--amend", "--no-edit"]));
        assert!(!commit_options_ok(&["--fixup=amend:HEAD", "x"]));
        assert!(!commit_options_ok(&["-m", "x", "--pathspec-from-file=f"]));
        assert!(!commit_options_ok(&["--message"]));
    }

    #[test]
    fn the_registry_holds_a_turns_lock_until_it_ends() {
        let turn = "plan-lock-unit-turn";
        assert_eq!(of(turn), None);
        hold(turn, spec_kit());
        assert_eq!(of(turn), Some(spec_kit()));
        release(turn);
        assert_eq!(of(turn), None);
    }

    #[tokio::test]
    async fn check_answers_only_for_a_locked_turn() {
        let (_tmp, f) = folder();
        let input = json!({"file_path": "src/app.py"});
        assert_eq!(check("plan-lock-check-free", "Write", &input, Some(&f)).await, None);
        hold("plan-lock-check-held", kwant());
        assert!(check("plan-lock-check-held", "Write", &input, Some(&f)).await.is_some());
        release("plan-lock-check-held");
    }

    /// The build step's index in track "all", as the stage engine finds it.
    fn build_at(m: &Method) -> usize {
        let all = &m.tracks.all;
        all.iter()
            .position(|id| id == "build")
            .or_else(|| all.iter().position(|id| m.stages.iter().any(|s| &s.id == id && s.role_id == "dev")))
            .unwrap_or(all.len().saturating_sub(1))
    }

    /// Paths in a stage's `` `Done: …` `` lines (what the step reports it wrote).
    fn done_paths(text: &str) -> Vec<String> {
        text.match_indices("`Done:")
            .filter_map(|(i, _)| text[i + 1..].split('`').next())
            .flat_map(|span| span.split(|c: char| c.is_whitespace() || c == ','))
            .filter(|w| w.contains('/'))
            .map(|w| w.trim_end_matches(['.', ')']).to_string())
            .collect()
    }

    /// Every pack's steps before the build report files only under its planning paths, so a pack
    /// update that writes somewhere new fails here (and the table above gets the new place).
    #[test]
    fn every_packs_steps_before_the_build_write_under_its_planning_paths() {
        let mut checked = 0;
        for m in methods::builtin().iter().filter(|m| m.available) {
            let lock = PlanLock::for_framework(&m.id);
            for id in &m.tracks.all[..build_at(m)] {
                let stage = m.stages.iter().find(|s| &s.id == id).unwrap();
                if let Some(a) = &stage.artifact_path {
                    assert!(under(&lock, Path::new(a)), "{}/{} artifact {a}", m.id, id);
                }
                for p in done_paths(&stage.text) {
                    assert!(under(&lock, Path::new(&p)), "{}/{} reports writing {p}, outside {:?}", m.id, id, lock.paths);
                    checked += 1;
                }
            }
        }
        assert!(checked >= 8, "the Done lines were read ({checked})");
    }

    fn change(framework: &str, mode: &str, steps: &[(&str, &str)]) -> Change {
        let now = chrono::Utc::now();
        Change {
            change_id: "c".into(),
            team_id: "t".into(),
            lead_bot_id: "l".into(),
            context_id: "ch".into(),
            message_id: None,
            title: "x".into(),
            framework_id: framework.into(),
            stop_mode: mode.into(),
            path: "all".into(),
            path_by: crate::db::framework_changes::PATH_BY_PERSON.into(),
            fallback_reason: None,
            steps: steps.iter().map(|(id, s)| StepState { id: (*id).into(), status: (*s).into(), file_path: None, since: None }).collect(),
            branch: None,
            pr_number: None,
            tests_passed: None,
            closed_at: None,
            created_at: now,
            updated_at: now,
            gate: None,
            gate_note: None,
            drive: Default::default(),
        }
    }

    #[test]
    fn code_is_locked_until_the_stop_before_the_build_is_passed() {
        let k = methods::get("kwant").unwrap();
        for mode in ["before_build", "every", "", "unknown"] {
            for plan in ["upcoming", "now", "waiting"] {
                assert!(locks_code(k, &change("kwant", mode, &[("plan", plan), ("build", "upcoming")])), "{mode} {plan}");
            }
            assert!(!locks_code(k, &change("kwant", mode, &[("plan", "done"), ("build", "now")])), "{mode}: approved");
            assert!(!locks_code(k, &change("kwant", mode, &[("plan", "done"), ("build", "upcoming")])), "{mode}: approved");
        }
        // never: no stop, no lock
        assert!(!locks_code(k, &change("kwant", "never", &[("plan", "now"), ("build", "upcoming")])));
        // A stale change never locks
        let mut old = change("kwant", "before_build", &[("plan", "waiting"), ("build", "upcoming")]);
        old.updated_at = chrono::Utc::now() - chrono::Duration::hours(crate::server::stage_engine::STALE_HOURS + 1);
        assert!(!locks_code(k, &old));
        // A closed change never locks
        let mut closed = change("kwant", "before_build", &[("plan", "now"), ("build", "upcoming")]);
        closed.closed_at = Some(chrono::Utc::now());
        assert!(!locks_code(k, &closed));
    }

    #[test]
    fn spec_kit_stays_locked_until_its_last_stop_before_implement() {
        let m = methods::get("spec-kit").unwrap();
        let ids = ["constitution", "specify", "clarify", "plan", "checklist", "tasks", "analyze", "implement", "converge"];
        let at = |done: usize, mode: &str| {
            let steps: Vec<(&str, &str)> =
                ids.iter().enumerate().map(|(i, id)| (*id, if i < done { "done" } else if i == done { "now" } else { "upcoming" })).collect();
            locks_code(m, &change("spec-kit", mode, &steps))
        };
        for done in 0..7 {
            assert!(at(done, "before_build"), "step {done} of the plan");
            assert!(at(done, "every"), "step {done} of the plan");
            assert!(!at(done, "never"));
        }
        assert!(!at(7, "before_build"), "implement runs once analyze is approved");
        assert!(!at(7, "every"));
        // A skipped stop doesn't hold the lock
        let mut steps: Vec<(&str, &str)> = ids.iter().map(|id| (*id, "done")).collect();
        steps[6] = ("analyze", "skipped");
        steps[7] = ("implement", "now");
        assert!(!locks_code(m, &change("spec-kit", "before_build", &steps)));
    }

    fn bmad() -> PlanLock {
        PlanLock::for_framework("bmad")
    }

    #[cfg(unix)]
    fn app(lock: &PlanLock, folder: &Path, server: &str, tool: &str, input: Value) -> Option<String> {
        mcp_refusal(lock, server, tool, false, &input, Some(folder))
    }

    /// #1880: an app tool on any engine (Codex, the API engines, claude's `mcp__…`) writes only
    /// planning documents while the plan waits.
    #[cfg(unix)]
    #[test]
    fn an_app_tool_writes_only_planning_documents_while_locked() {
        let (_tmp, f) = folder();
        let b = bmad();
        assert!(app(&b, &f, "fs", "write_file", json!({"path": "orders.py", "content": "x"})).is_some());
        assert!(app(&b, &f, "fs", "edit_file", json!({"path": f.join("src/orders.py").to_string_lossy()})).is_some());
        assert!(app(&b, &f, "fs", "writeFile", json!({"file_path": "tests/test_orders.py"})).is_some(), "camelCase names too");
        // plan-lock-path-key-case: a path argument counts whatever its case or `_`/`-`, and under
        // the other names app file tools use
        assert!(app(&b, &f, "fs", "writeFile", json!({"filePath": "tests/test_orders.py"})).is_some(), "filePath");
        assert!(app(&b, &f, "fs", "write_file", json!({"target_file": "orders.py"})).is_some(), "target_file");
        assert!(app(&b, &f, "fs", "write_file", json!({"relative_path": "orders.py"})).is_some(), "relative_path");
        assert!(app(&b, &f, "fs", "move_file", json!({"oldPath": "_bmad-output/a.md", "newPath": "orders.py"})).is_some(), "oldPath/newPath");
        assert!(app(&b, &f, "fs", "write_file", json!({"FILE-PATH": "orders.py"})).is_some(), "FILE-PATH");
        assert!(app(&b, &f, "fs", "editFile", json!({"filePath": 7})).is_some(), "a filePath kwant can't read waits");
        assert_eq!(app(&b, &f, "fs", "writeFile", json!({"filePath": "_bmad-output/planning-artifacts/prd.md"})), None, "a planning filePath");
        assert_eq!(app(&b, &f, "fs", "move_file", json!({"oldPath": "_bmad-output/a.md", "newPath": "_bmad-output/b.md"})), None);
        assert_eq!(app(&b, &f, "fs", "write_file", json!({"path": "_bmad-output/planning-artifacts/prd.md"})), None);
        assert_eq!(app(&b, &f, "fs", "create_directory", json!({"path": "_bmad-output/stories"})), None);
        assert!(app(&b, &f, "fs", "move_file", json!({"source": "_bmad-output/a.md", "destination": "orders.py"})).is_some());
        assert!(app(&b, &f, "fs", "write_file", json!({"path": "_bmad-output/../orders.py"})).is_some());
        assert!(app(&b, &f, "fs", "write_file", json!({"path": 7})).is_some(), "a path kwant can't read waits");
        assert!(app(&b, &f, "gh", "push_files", json!({"files": [{"path": "_bmad-output/a.md"}]})).is_some(), "a push always waits");
        assert!(app(&b, &f, "git", "git_commit", json!({"message": "plan"})).is_some());
        assert!(app(&b, &f, "fs", "apply_patch", json!({"patch": "*** Update File: _bmad-output/a.md"})).is_some());
        assert!(app(&kwant(), &f, "fs", "write_file", json!({"path": "_bmad-output/a.md"})).is_some(), "kwant default: no planning paths");
        // No folder: no file write
        assert!(mcp_refusal(&b, "fs", "write_file", false, &json!({"path": "_bmad-output/a.md"}), None).is_some());
    }

    #[cfg(unix)]
    #[test]
    fn an_app_shell_tool_goes_by_the_bash_rules() {
        let (_tmp, f) = folder();
        let b = bmad();
        assert_eq!(app(&b, &f, "sh", "run_command", json!({"command": "ls -la"})), None);
        assert_eq!(app(&b, &f, "sh", "execute_shell", json!({"cmd": "mkdir -p _bmad-output/stories"})), None);
        assert!(app(&b, &f, "sh", "run_command", json!({"command": "echo x > orders.py"})).is_some());
        assert!(app(&b, &f, "sh", "bash", json!({"command": "git commit -am wip"})).is_some());
        assert!(app(&b, &f, "sh", "run_command", json!({"command": ["ls"]})).is_some(), "an argv list waits");
        assert!(app(&b, &f, "sh", "run_command", json!({})).is_some());
        assert!(app(&b, &f, "sh", "run_command", json!({"command": "ls", "cwd": "/tmp"})).is_some(), "another folder waits");
        assert_eq!(app(&b, &f, "sh", "run_command", json!({"command": "ls", "cwd": f.to_string_lossy()})), None);
    }

    /// N2 of #2324: a tool that takes a command, or runs code, is checked whatever its name, and a
    /// `run_…`/`process_…` tool that takes neither still runs.
    #[cfg(unix)]
    #[test]
    fn an_app_tool_that_takes_a_command_or_runs_code_is_checked_whatever_its_name() {
        let (_tmp, f) = folder();
        let b = bmad();
        // A command key goes by the Bash rules
        assert!(app(&b, &f, "sh", "run", json!({"command": "echo x > orders.py"})).is_some(), "run");
        assert!(app(&b, &f, "proc", "start_process", json!({"command": "echo x > orders.py"})).is_some(), "start_process");
        assert!(app(&b, &f, "proc", "start_process", json!({"cmd": ["sh", "-c", "echo x > orders.py"]})).is_some(), "an argv list");
        assert!(app(&b, &f, "proc", "launch", json!({"script": "touch orders.py"})).is_some(), "script");
        assert!(app(&b, &f, "proc", "start_process", json!({"command": "ls", "cwd": "/tmp"})).is_some(), "another folder");
        assert_eq!(app(&b, &f, "proc", "start_process", json!({"command": "ls -la"})), None, "the Bash rules allow it");
        assert_eq!(app(&b, &f, "sh", "run", json!({"command": "mkdir -p _bmad-output/stories"})), None);
        // Code run by a `run`/`eval` tool can't be read by the Bash rules: it waits
        assert!(app(&b, &f, "py", "run_python", json!({"code": "open('orders.py','w')"})).is_some(), "run_python");
        assert!(app(&b, &f, "py", "run_code", json!({"code": "x"})).is_some(), "run_code");
        assert!(app(&b, &f, "js", "evaluate", json!({"code": "x"})).is_none(), "only the word eval, not evaluate");
        assert!(app(&b, &f, "js", "eval", json!({"code": "require('fs').writeFileSync('orders.py','')"})).is_some(), "eval");
        assert!(app(&b, &f, "py", "execute_code", json!({"code": "x"})).is_some(), "execute_code already waited");
        // Still runs: a run_/process_ tool with neither a command nor code
        assert_eq!(app(&b, &f, "db", "run_query", json!({"sql": "select 1"})), None, "run_query");
        assert_eq!(app(&b, &f, "ci", "run_workflow", json!({"name": "nightly"})), None, "run_workflow");
        assert_eq!(app(&b, &f, "ci", "run_tests", json!({})), None, "run_tests");
        assert_eq!(app(&b, &f, "pay", "process_payment", json!({"amount": 5})), None, "process_payment");
        assert_eq!(app(&b, &f, "browser", "browser_click", json!({"ref": "e1"})), None, "browser_click");
        assert_eq!(app(&b, &f, "proc", "start_process", json!({"name": "dev-server"})), None, "no command, no shell word");
        // kwant's own tools and lookups are unchanged
        assert_eq!(app(&b, &f, crate::mcp::SELF_SERVER_NAME, "run", json!({"command": "echo x > orders.py"})), None);
        assert_eq!(app(&b, &f, "fs", "read_file", json!({"path": "orders.py", "command": "x"})), None, "a lookup still runs");
    }

    #[cfg(unix)]
    #[test]
    fn lookups_read_only_tools_and_kwants_own_tools_run_while_locked() {
        let (_tmp, f) = folder();
        let b = bmad();
        for tool in ["read_file", "list_directory", "get_file_contents", "search_code", "list_commits", "get_pull_request"] {
            assert_eq!(app(&b, &f, "fs", tool, json!({"path": "orders.py"})), None, "{tool}");
        }
        assert_eq!(mcp_refusal(&b, "fs", "write_file", true, &json!({"path": "orders.py"}), Some(&f)), None, "the server says read-only");
        assert_eq!(app(&b, &f, crate::mcp::SELF_SERVER_NAME, "post_update", json!({"text": "plan"})), None);
        assert!(app(&b, &f, crate::mcp::SELF_SERVER_NAME, "github_push", json!({})).is_some(), "kwant's own push waits too");
        assert_eq!(app(&b, &f, "browser", "click", json!({"ref": "e1"})), None, "a tool that changes no file runs");
        assert_eq!(app(&b, &f, "linear", "create_issue", json!({"title": "x"})), None, "a write with no path changes no code");
        // claude's mcp__ names go by the same rule
        assert!(refusal(&b, "mcp__fs__write_file", &json!({"path": "orders.py"}), Some(&f)).is_some());
        assert_eq!(refusal(&b, "mcp__fs__write_file", &json!({"path": "_bmad-output/prd.md"}), Some(&f)), None);
    }

    #[test]
    fn a_drivers_planning_paths_find_their_lock_and_the_guard_releases_it() {
        let paths = |l: &[&str]| l.iter().map(|p| p.to_string()).collect::<Vec<_>>();
        assert_eq!(PlanLock::from_paths(&paths(&["_bmad-output/"])), bmad());
        assert_eq!(PlanLock::from_paths(&paths(&["specs/", ".specify/"])), spec_kit());
        assert_eq!(PlanLock::from_paths(&[]), kwant());
        assert_eq!(PlanLock::from_paths(&paths(&["src/"])).paths, &[] as &[&str], "unknown paths: the strictest lock");
        let turn = "plan-lock-guard";
        {
            let _held = hold_while(turn, bmad());
            assert_eq!(of(turn), Some(bmad()));
        }
        assert_eq!(of(turn), None, "released when the turn's guard drops");
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn check_mcp_refuses_only_until_the_plan_is_approved() {
        let (_tmp, f) = folder();
        let turn = "plan-lock-check-mcp";
        let input = json!({"path": "orders.py"});
        assert_eq!(check_mcp(turn, "fs", "write_file", false, &input, Some(&f)).await, None, "not locked");
        hold(turn, bmad());
        assert!(check_mcp(turn, "fs", "write_file", false, &input, Some(&f)).await.is_some());
        let plan = json!({"path": "_bmad-output/prd.md"});
        assert_eq!(check_mcp(turn, "fs", "write_file", false, &plan, Some(&f)).await, None);
        release(turn);
        assert_eq!(check_mcp(turn, "fs", "write_file", false, &input, Some(&f)).await, None, "approved: everything runs");
    }
}
