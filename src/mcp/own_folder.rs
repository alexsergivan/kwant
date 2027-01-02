//! A bot's commands run in the bot's own folder. claude starts each one there
//! (`CLAUDE_BASH_MAINTAIN_PROJECT_WORKING_DIR`), except for a subagent with a git worktree of its
//! own: its work would stay on another branch, in a folder the person doesn't see. So a command
//! that would start in another checkout, or outside the folder, doesn't run ([`refusal`], asked by
//! claude's PreToolUse hook). Goes with `EnterWorktree` and `ExitWorktree` in
//! `drivers::cli::CLAUDE_DISALLOWED_TOOLS`: change both or neither.

use serde_json::Value;
use std::path::{Path, PathBuf};

/// Whether claude's tool `tool` runs a command, in bash or in PowerShell.
pub fn runs_a_command(tool: &Value) -> bool {
    tool == "Bash" || tool == super::builtin_tools::POWERSHELL
}

/// Why the command in PreToolUse payload `msg` may not run in a turn whose bot works in `folder`;
/// `None` when it may, and for every other tool and event. Reads the disk, never git.
pub fn refusal(folder: Option<&Path>, msg: &Value) -> Option<String> {
    if msg["hook_event_name"] != "PreToolUse" || !runs_a_command(&msg["tool_name"]) {
        return None;
    }
    let (folder, at) = elsewhere(folder?, msg["cwd"].as_str()?)?;
    Some(format!(
        "Commands run only in the bot's own folder, {}, and this one would start in {}: run it there and start subagents \
without a worktree (no isolation); if you are such a subagent, stop and hand the work back. Nothing ran.",
        shown(&folder),
        shown(&at)
    ))
}

/// The real folders behind `folder` and `cwd` when a command started in `cwd` works on something
/// other than the bot's folder: another checkout (a folder with its own `.git`), inside the bot's
/// folder or not, or a place outside it. A plain subfolder is still the bot's folder.
///
/// `None` when that can't be told: a `cwd` that isn't an absolute path here or isn't on this
/// computer (it may be another computer's), or a folder that can't be read.
fn elsewhere(folder: &Path, cwd: &str) -> Option<(PathBuf, PathBuf)> {
    let cwd = Path::new(cwd);
    if !cwd.is_absolute() {
        return None;
    }
    // Links, `/tmp` on a Mac and a drive's upper and lower case on Windows: the same real path
    let (folder, at) = (folder.canonicalize().ok()?, cwd.canonicalize().ok()?);
    for dir in at.ancestors() {
        if same(dir, &folder) {
            return None;
        }
        // A worktree's `.git` is a file, a clone's is a folder
        if dir.join(".git").symlink_metadata().is_ok() {
            break;
        }
    }
    Some((folder, at))
}

/// Whether two real paths are one folder. On Linux and Mac also by the disk's own number for it, as
/// a Mac path can keep the upper and lower case it was asked with.
#[cfg(unix)]
fn same(a: &Path, b: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    a == b || matches!((a.metadata(), b.metadata()), (Ok(a), Ok(b)) if (a.dev(), a.ino()) == (b.dev(), b.ino()))
}

#[cfg(not(unix))]
fn same(a: &Path, b: &Path) -> bool {
    a == b
}

/// A real path as the bot knows it: without the `\\?\` Windows puts in front.
fn shown(path: &Path) -> String {
    let p = path.display().to_string();
    match p.strip_prefix(r"\\?\") {
        Some(rest) if !rest.starts_with("UNC\\") => rest.to_string(),
        _ => p,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn bash(cwd: impl AsRef<Path>) -> Value {
        json!({"hook_event_name": "PreToolUse", "tool_name": "Bash", "tool_input": {"command": "git status"},
               "tool_use_id": "toolu_1", "cwd": cwd.as_ref()})
    }

    fn dir(path: PathBuf) -> PathBuf {
        std::fs::create_dir_all(&path).unwrap();
        path
    }

    /// A clone at `path` (its `.git` is a folder).
    fn clone(path: PathBuf) -> PathBuf {
        dir(path.join(".git"));
        path
    }

    /// A git worktree at `path` (its `.git` is a file).
    fn worktree(path: PathBuf) -> PathBuf {
        let path = dir(path);
        std::fs::write(path.join(".git"), "gitdir: /somewhere/.git/worktrees/x\n").unwrap();
        path
    }

    #[test]
    fn a_command_in_a_subagents_worktree_is_refused() {
        let tmp = tempfile::tempdir().unwrap();
        let repo = clone(tmp.path().join("repo"));
        let tree = worktree(repo.join(".claude/worktrees/agent-1"));
        let why = refusal(Some(&repo), &bash(&tree)).expect("another checkout, though it lies in the bot's folder");
        for part in [shown(&repo.canonicalize().unwrap()), shown(&tree.canonicalize().unwrap()), "Nothing ran.".into(), "without a worktree".into()] {
            assert!(why.contains(&part), "{part} in {why}");
        }
        assert!(!why.contains(r"\\?\"), "{why}");
        assert_eq!(why.matches(". ").count(), 1, "one sentence, then that nothing ran: {why}");
        assert!(refusal(Some(&repo), &bash(dir(tree.join("src")))).is_some(), "deeper in it");
    }

    #[test]
    fn a_powershell_command_keeps_to_the_bots_folder_too() {
        let tmp = tempfile::tempdir().unwrap();
        let folder = dir(tmp.path().join("bot"));
        let run = |tool: &str, cwd: &Path| {
            let mut msg = bash(cwd);
            msg["tool_name"] = json!(tool);
            refusal(Some(&folder), &msg)
        };
        assert!(run("PowerShell", tmp.path()).is_some());
        assert_eq!(run("PowerShell", &folder), None);
        assert_eq!(run("Read", tmp.path()), None, "a tool that runs no command");
    }

    #[test]
    fn a_bot_in_a_part_of_a_bigger_repo_keeps_to_its_part() {
        let tmp = tempfile::tempdir().unwrap();
        let repo = clone(tmp.path().join("repo"));
        let folder = dir(repo.join("bots/one"));
        assert!(refusal(Some(&folder), &bash(worktree(repo.join(".claude/worktrees/agent-1")))).is_some());
        assert!(refusal(Some(&folder), &bash(&repo)).is_some(), "the repo around it");
        assert_eq!(refusal(Some(&folder), &bash(&folder)), None);
    }

    #[test]
    fn a_command_outside_the_bots_folder_is_refused() {
        let tmp = tempfile::tempdir().unwrap();
        let folder = dir(tmp.path().join("bot"));
        for other in ["linked", "bot-2", "bot-2/deep"] {
            assert!(refusal(Some(&folder), &bash(dir(tmp.path().join(other)))).is_some(), "{other}");
        }
        assert!(refusal(Some(&folder), &bash(tmp.path())).is_some(), "the folder that holds it");
    }

    #[test]
    fn the_bots_own_folder_and_its_subfolders_work_as_before() {
        let tmp = tempfile::tempdir().unwrap();
        let repo = clone(tmp.path().join("repo"));
        let plain = dir(tmp.path().join("no repo"));
        for folder in [&repo, &plain] {
            assert_eq!(refusal(Some(folder), &bash(folder)), None);
            assert_eq!(refusal(Some(folder), &bash(folder.join(""))), None, "a slash at the end");
            assert_eq!(refusal(Some(folder), &bash(dir(folder.join("src/deep")))), None);
            assert_eq!(refusal(Some(folder), &bash(folder.join("src/../src"))), None);
        }
    }

    #[test]
    fn a_bot_whose_own_folder_is_a_worktree_works_as_before() {
        let tmp = tempfile::tempdir().unwrap();
        let repo = clone(tmp.path().join("repo"));
        for folder in [worktree(tmp.path().join("beside")), worktree(repo.join(".claude/worktrees/bot"))] {
            assert_eq!(refusal(Some(&folder), &bash(&folder)), None, "{folder:?}");
            assert_eq!(refusal(Some(&folder), &bash(dir(folder.join("src")))), None, "{folder:?}");
            let agent = worktree(repo.join(".claude/worktrees/agent-1"));
            assert!(refusal(Some(&folder), &bash(agent)).is_some(), "a subagent's own, next to {folder:?}");
        }
    }

    #[test]
    fn another_computers_path_is_never_compared() {
        let tmp = tempfile::tempdir().unwrap();
        let folder = dir(tmp.path().join("bot"));
        for cwd in ["/home/kwnt-no-such-user/work", "/Users/kwnt-no-such-user/work", r"C:\Users\kwnt-no-such-user\work", "/c/Users/kwnt-no-such-user", "work", "~/work", ""] {
            assert_eq!(refusal(Some(&folder), &bash(cwd)), None, "{cwd:?}");
        }
    }

    #[test]
    fn without_a_folder_to_compare_nothing_is_refused() {
        let tmp = tempfile::tempdir().unwrap();
        let (folder, tree) = (dir(tmp.path().join("bot")), worktree(tmp.path().join("tree")));
        let mut no_cwd = bash(&tree);
        no_cwd.as_object_mut().unwrap().remove("cwd");
        assert_eq!(refusal(Some(&folder), &no_cwd), None);
        no_cwd["cwd"] = Value::Null;
        assert_eq!(refusal(Some(&folder), &no_cwd), None);
        assert_eq!(refusal(None, &bash(&tree)), None, "a turn without a folder");
        assert_eq!(refusal(Some(&tmp.path().join("gone")), &bash(&tree)), None, "the bot's folder can't be read");
    }

    #[test]
    fn only_a_shell_command_before_it_runs() {
        let tmp = tempfile::tempdir().unwrap();
        let (folder, tree) = (dir(tmp.path().join("bot")), worktree(tmp.path().join("tree")));
        for (key, value) in [("tool_name", "Read"), ("tool_name", "Write"), ("tool_name", "mcp__x__Bash"), ("hook_event_name", "PostToolUse"), ("hook_event_name", "PostToolUseFailure")] {
            let mut msg = bash(&tree);
            msg[key] = json!(value);
            assert_eq!(refusal(Some(&folder), &msg), None, "{value}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_folder_reached_through_a_link_is_the_same_folder() {
        let tmp = tempfile::tempdir().unwrap();
        let repo = clone(tmp.path().join("repo"));
        let way = tmp.path().join("way");
        std::os::unix::fs::symlink(&repo, &way).unwrap();
        for (folder, cwd) in [(&way, &repo), (&repo, &way), (&way, &way)] {
            assert_eq!(refusal(Some(folder), &bash(cwd)), None, "{folder:?} {cwd:?}");
        }
        // A link in the folder that leads out of it is outside
        let out = worktree(tmp.path().join("tree"));
        std::os::unix::fs::symlink(&out, repo.join("inside")).unwrap();
        assert!(refusal(Some(&repo), &bash(repo.join("inside"))).is_some());
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn a_macs_tmp_and_letter_case_are_the_same_folder() {
        let tmp = tempfile::tempdir_in("/tmp").unwrap();
        let folder = dir(tmp.path().join("Bot"));
        let real = folder.canonicalize().unwrap();
        assert!(real.starts_with("/private/tmp"), "{real:?}");
        assert_eq!(refusal(Some(&folder), &bash(&real)), None);
        assert_eq!(refusal(Some(&real), &bash(&folder)), None);
        // Only on a disk that takes both spellings
        let lower = tmp.path().join("bot");
        if lower.exists() {
            assert_eq!(refusal(Some(&folder), &bash(&lower)), None);
            assert_eq!(refusal(Some(&lower), &bash(&folder)), None);
        }
    }

    #[cfg(windows)]
    #[test]
    fn a_windows_path_in_other_letters_or_slashes_is_the_same_folder() {
        let tmp = tempfile::tempdir().unwrap();
        let repo = clone(tmp.path().join("Repo"));
        let p = repo.to_str().unwrap();
        for cwd in [p.to_uppercase(), p.to_lowercase(), p.replace('\\', "/"), format!("{p}\\"), repo.canonicalize().unwrap().to_str().unwrap().to_string()] {
            assert_eq!(refusal(Some(&repo), &bash(&cwd)), None, "{cwd}");
        }
        let tree = worktree(repo.join(".claude").join("worktrees").join("agent-1"));
        let why = refusal(Some(&repo), &bash(tree.to_str().unwrap().replace('\\', "/"))).expect("still refused");
        assert!(!why.contains(r"\\?\"), "{why}");
    }
}
