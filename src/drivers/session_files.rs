//! claude-keeps-no-session-files: Claude Code writes every run down under its home folder, with the
//! prompt, the reply and each tool's output. kwant never reads those files again (it builds each
//! turn's prompt itself), so they go when the turn ends.
//!
//! Not `--no-session-persistence`: with it claude 2.1.358 saves a connected tool's files under a
//! session id it tells nobody, so [`tool_results_dir`](crate::mcp::cli_hooks::tool_results_dir)
//! can't find them and they'd be missing from the chat; and a stopped run leaves them behind.
//! Instead kwant picks the session's id, a new one for each run, and deletes only what is named
//! after it. A person's own Claude Code sessions sit in the same folders and are never touched.

use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Waits between further looks when the first one may have been too early: a stopped claude may
/// still be writing, in the VM (where it is asked to end, not killed) for some seconds.
const LATER: [Duration; 5] =
    [Duration::from_millis(300), Duration::from_millis(700), Duration::from_secs(2), Duration::from_secs(7), Duration::from_secs(20)];

/// One claude run's own session files. Dropping it deletes them, so a stopped or failed turn leaves
/// none either: declare it before the CLI's process, which then ends first.
#[derive(Debug)]
pub(crate) struct SessionFiles {
    /// Claude's home folder for this run (`~/.claude`, a sign-in profile's, or the VM bot's).
    home: PathBuf,
    id: String,
    gone: bool,
}

impl SessionFiles {
    pub(crate) fn new(home: PathBuf) -> Self {
        Self { home, id: uuid::Uuid::new_v4().to_string(), gone: false }
    }

    /// The options that give the run this id. Older than `--effort`, which every turn already
    /// passes, so any claude that runs kwant's turns knows it.
    pub(crate) fn args(&self) -> [&str; 2] {
        ["--session-id", &self.id]
    }

    /// Deletes the files of a run that has ended. What can't be deleted yet is tried again later.
    pub(crate) async fn clear(mut self) {
        let (home, id) = (self.home.clone(), self.id.clone());
        self.gone = tokio::task::spawn_blocking(move || delete(&home, &id)).await.unwrap_or(false);
    }
}

impl Drop for SessionFiles {
    fn drop(&mut self) {
        if self.gone {
            return;
        }
        let (home, id) = (std::mem::take(&mut self.home), std::mem::take(&mut self.id));
        delete(&home, &id);
        // Without a runtime (kwant is exiting) that one look is all
        let Ok(rt) = tokio::runtime::Handle::try_current() else { return };
        rt.spawn(async move {
            for wait in LATER {
                tokio::time::sleep(wait).await;
                let (h, i) = (home.clone(), id.clone());
                let _ = tokio::task::spawn_blocking(move || delete(&h, &i)).await;
            }
        });
    }
}

/// Deletes session `id`'s own files in claude's `home`: `projects/<folder>/<id>.jsonl` (the chat),
/// `projects/<folder>/<id>/` (tool output, helpers' chats) and `tasks/<id>/` (its plan). Every
/// project folder is looked in, since claude names them its own way and a turn can change folder.
/// `false` when something is still there. An `id` that isn't a UUID deletes nothing.
fn delete(home: &Path, id: &str) -> bool {
    if uuid::Uuid::try_parse(id).is_err() {
        return true;
    }
    let mut gone = remove(&home.join("tasks").join(id));
    let folders = match std::fs::read_dir(home.join("projects")) {
        Ok(f) => f,
        Err(e) => return gone && e.kind() == ErrorKind::NotFound,
    };
    for folder in folders.flatten() {
        gone &= remove(&folder.path().join(format!("{id}.jsonl")));
        gone &= remove(&folder.path().join(id));
    }
    gone
}

/// Deletes a file, or a folder with what is in it. A link goes itself, never what it points to.
fn remove(path: &Path) -> bool {
    let done = match std::fs::symlink_metadata(path) {
        Ok(m) if m.is_dir() => std::fs::remove_dir_all(path),
        Ok(_) => std::fs::remove_file(path),
        Err(e) => Err(e),
    };
    match done {
        Ok(()) => true,
        // Nothing there, or its folder isn't one
        Err(e) if matches!(e.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => true,
        Err(e) => {
            tracing::debug!(error = %e, "couldn't delete a claude session file yet");
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What claude leaves for session `id` that ran in `folder`.
    fn session(home: &Path, folder: &str, id: &str) -> [PathBuf; 3] {
        let project = home.join("projects").join(folder);
        let (chat, output, plan) = (project.join(format!("{id}.jsonl")), project.join(id), home.join("tasks").join(id));
        std::fs::create_dir_all(output.join("tool-results")).unwrap();
        std::fs::create_dir_all(&plan).unwrap();
        std::fs::write(&chat, "{}").unwrap();
        std::fs::write(output.join("tool-results/mcp-x-blob-1.pdf"), "x").unwrap();
        std::fs::write(plan.join("1.json"), "{}").unwrap();
        [chat, output, plan]
    }

    #[tokio::test]
    async fn only_the_runs_own_files_go() {
        let home = tempfile::tempdir().unwrap();
        let run = SessionFiles::new(home.path().to_path_buf());
        let mine = session(home.path(), "-w", &run.id);
        // Claude moved to another folder during the turn
        let moved = session(home.path(), "-w-tree", &run.id);
        let theirs = session(home.path(), "-w", "0b0e7a52-0000-4000-8000-000000000001");
        std::fs::create_dir_all(home.path().join("projects/-w/memory")).unwrap();
        run.clear().await;
        assert!(mine.iter().chain(&moved).all(|p| !p.exists()));
        assert!(theirs.iter().all(|p| p.exists()), "the person's own session stays");
        assert!(home.path().join("projects/-w/memory").exists());
    }

    #[test]
    fn a_dropped_run_takes_its_files_along_without_a_runtime() {
        let home = tempfile::tempdir().unwrap();
        let run = SessionFiles::new(home.path().to_path_buf());
        let mine = session(home.path(), "-w", &run.id);
        drop(run);
        assert!(mine.iter().all(|p| !p.exists()));
    }

    /// A stopped claude writes once more after the first look
    #[tokio::test]
    async fn a_file_written_after_the_stop_goes_too() {
        let home = tempfile::tempdir().unwrap();
        let run = SessionFiles::new(home.path().to_path_buf());
        let id = run.id.clone();
        drop(run);
        let late = session(home.path(), "-w", &id);
        for _ in 0..200 {
            if late.iter().all(|p| !p.exists()) {
                return;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        panic!("still there: {late:?}");
    }

    #[test]
    fn an_id_that_isnt_one_deletes_nothing() {
        let home = tempfile::tempdir().unwrap();
        let theirs = session(home.path(), "-w", "0b0e7a52-0000-4000-8000-000000000001");
        for id in ["", ".", "..", "-w", "../projects"] {
            assert!(delete(home.path(), id));
        }
        assert!(theirs.iter().all(|p| p.exists()));
        assert!(delete(&home.path().join("nowhere"), "0b0e7a52-0000-4000-8000-000000000001"), "no home, nothing to do");
    }

    #[cfg(unix)]
    #[test]
    fn a_link_goes_but_not_what_it_points_to() {
        let home = tempfile::tempdir().unwrap();
        let elsewhere = tempfile::tempdir().unwrap();
        std::fs::write(elsewhere.path().join("keep.txt"), "x").unwrap();
        let id = "0b0e7a52-0000-4000-8000-000000000002";
        let folder = home.path().join("projects/-w");
        std::fs::create_dir_all(&folder).unwrap();
        std::os::unix::fs::symlink(elsewhere.path(), folder.join(id)).unwrap();
        assert!(delete(home.path(), id));
        assert!(std::fs::symlink_metadata(folder.join(id)).is_err());
        assert!(elsewhere.path().join("keep.txt").exists());
    }
}
