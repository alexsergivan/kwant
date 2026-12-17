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

/// Why a locked turn may not run claude's tool `tool` with `input` in `folder` (canonical: symlinks
/// followed), or `None` when it may:
/// - `Write`, `Edit`, `MultiEdit`, `NotebookEdit`: only a file inside the folder and under the
///   planning paths;
/// - `Bash`: a command that only reads, or one whose every simple command is allowed ([`simple_allowed`]);
/// - every other tool (Read, Grep, Task, MCP tools…) as usual.
///
/// With no folder, every write and every Bash command that doesn't only read is refused.
pub fn refusal(lock: &PlanLock, tool: &str, input: &Value, folder: Option<&Path>) -> Option<String> {
    let allowed = match tool {
        "Write" | "Edit" | "MultiEdit" => input["file_path"].as_str().is_some_and(|p| planning(lock, folder, p)),
        "NotebookEdit" => input["notebook_path"].as_str().is_some_and(|p| planning(lock, folder, p)),
        "Bash" => input["command"].as_str().is_some_and(|c| bash_allowed(lock, folder, c)),
        _ => return None,
    };
    (!allowed).then(|| message(lock))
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
    fn other_tools_run_as_usual() {
        let (_tmp, f) = folder();
        for tool in ["Read", "Grep", "Glob", "WebFetch", "Task", "TodoWrite", "mcp__github__get_file"] {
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
            steps: steps.iter().map(|(id, s)| StepState { id: (*id).into(), status: (*s).into(), file_path: None }).collect(),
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
}
