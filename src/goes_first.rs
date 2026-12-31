//! What a bot starts goes first when memory runs out, before kwnt: Linux ends the process with the
//! highest score, a program hands its score on to all it starts, and [`spawn`] gives a bot's work
//! the highest one there is.
//!
//! The score can't be written between fork and exec: kwnt is non-dumpable
//! ([`crate::harden_process`]), so until exec the new process's files belong to root, and only a
//! kwnt that runs as root may write there. After exec they are the user's again, so kwnt writes the
//! score then, from outside. What the program started before that write has the old score, so kwnt
//! looks for it: at once, and a few times shortly after.

use std::io;
use tokio::process::{Child, Command};

/// Starts a bot's work: a CLI, a shell command or an MCP server. Everywhere but on Linux this is
/// `cmd.spawn()`.
pub(crate) fn spawn(cmd: &mut Command) -> io::Result<Child> {
    #[cfg(target_os = "linux")]
    linux::before_exec(cmd);
    let child = cmd.spawn()?;
    #[cfg(target_os = "linux")]
    // Red proof: nothing after the start, as before
    let _ = linux::after_start;
    Ok(child)
}

#[cfg(target_os = "linux")]
mod linux {
    use std::io;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::Duration;
    use tokio::process::Command;

    /// The highest score.
    const FIRST: i32 = 1000;
    const FIRST_TEXT: &[u8] = b"1000";
    /// `spawn` can return a moment before the new process's files are the user's again. Tries, and
    /// the wait between two; a start that needs longer is left to the later looks.
    const TRIES: u32 = 20;
    const BETWEEN_TRIES: Duration = Duration::from_micros(50);
    /// The waits before the later looks. They find a process whose fork was still under way, and
    /// one whose parent has gone.
    const LATER_LOOKS_MS: [u64; 2] = [5, 195];
    /// Processes started while one look runs need another round; a look ends after this many.
    const ROUNDS: usize = 8;

    /// Works where kwnt runs as root or isn't hardened: the program then has the score from its
    /// first moment.
    pub(super) fn before_exec(cmd: &mut Command) {
        // SAFETY: open(2), write(2) and close(2) are async-signal-safe; the path and value are
        // static, so nothing is allocated or touched in this process's memory
        unsafe {
            cmd.pre_exec(|| {
                // Raising one's own score needs no privilege; a missing /proc is fine too
                let fd = libc::open(c"/proc/self/oom_score_adj".as_ptr(), libc::O_WRONLY | libc::O_CLOEXEC);
                if fd >= 0 {
                    libc::write(fd, FIRST_TEXT.as_ptr().cast(), FIRST_TEXT.len());
                    libc::close(fd);
                }
                Ok(())
            });
        }
    }

    pub(super) fn after_start(pid: u32) {
        if score(pid) == Some(FIRST) {
            return;
        }
        for _ in 0..TRIES {
            if !raise(pid).is_err_and(|e| refused(&e)) {
                break;
            }
            std::thread::sleep(BETWEEN_TRIES);
        }
        raise_below(pid);
        tokio::spawn(async move {
            let mut last = Ok(());
            for ms in LATER_LOOKS_MS {
                tokio::time::sleep(Duration::from_millis(ms)).await;
                last = tokio::task::spawn_blocking(move || look(pid)).await.unwrap_or(Ok(()));
            }
            if let Err(e) = last {
                static SAID: AtomicBool = AtomicBool::new(false);
                say_once(&SAID, &e);
            }
        });
    }

    /// Raises `pid`, all it started, and what is left of the group it leads. The error is that of
    /// `pid` itself, when the system refused; a process that has ended is none.
    pub(super) fn look(pid: u32) -> io::Result<()> {
        // Marked already: a program that has locked its own files since is no refusal
        let own = if score(pid) == Some(FIRST) { Ok(()) } else { raise(pid) };
        raise_below(pid);
        for p in group(pid) {
            if raise_if_lower(p) {
                raise_below(p);
            }
        }
        own.or_else(|e| if refused(&e) { Err(e) } else { Ok(()) })
    }

    /// Raises everything below `pid`, until a round finds nothing left to raise.
    fn raise_below(pid: u32) {
        for _ in 0..ROUNDS {
            let mut raised = false;
            let mut todo = children(pid);
            while let Some(p) = todo.pop() {
                raised |= raise_if_lower(p);
                todo.extend(children(p));
            }
            if !raised {
                break;
            }
        }
    }

    pub(super) fn score(pid: u32) -> Option<i32> {
        std::fs::read_to_string(format!("/proc/{pid}/oom_score_adj")).ok()?.trim().parse().ok()
    }

    pub(super) fn raise(pid: u32) -> io::Result<()> {
        // Never creates the file: a process that has ended is an error, like every other
        use std::io::Write;
        std::fs::OpenOptions::new().write(true).open(format!("/proc/{pid}/oom_score_adj"))?.write_all(FIRST_TEXT)
    }

    fn raise_if_lower(pid: u32) -> bool {
        score(pid).is_some_and(|s| s < FIRST) && raise(pid).is_ok()
    }

    pub(super) fn refused(e: &io::Error) -> bool {
        matches!(e.raw_os_error(), Some(libc::EACCES | libc::EPERM | libc::EROFS))
    }

    /// What every thread of `pid` started and is still its child.
    fn children(pid: u32) -> Vec<u32> {
        let Ok(threads) = std::fs::read_dir(format!("/proc/{pid}/task")) else { return Vec::new() };
        let lists = threads.flatten().filter_map(|t| std::fs::read_to_string(t.path().join("children")).ok());
        lists.flat_map(|l| l.split_whitespace().filter_map(|p| p.parse().ok()).collect::<Vec<u32>>()).collect()
    }

    /// The processes of the group `leader` leads, also after it has ended.
    fn group(leader: u32) -> Vec<u32> {
        let Ok(all) = std::fs::read_dir("/proc") else { return Vec::new() };
        all.flatten()
            .filter_map(|e| e.file_name().to_str()?.parse::<u32>().ok())
            .filter(|p| std::fs::read_to_string(format!("/proc/{p}/stat")).is_ok_and(|s| group_in(&s) == Some(leader)))
            .collect()
    }

    /// The process group in a `/proc/<pid>/stat` line: `pid (name) state parent group …`, where the
    /// name may hold spaces and brackets of its own.
    pub(super) fn group_in(stat: &str) -> Option<u32> {
        stat.rsplit_once(") ")?.1.split(' ').nth(2)?.parse().ok()
    }

    /// One line per run of kwnt, however many programs it happens to.
    pub(super) fn say_once(said: &AtomicBool, e: &io::Error) -> bool {
        let first = !said.swap(true, Ordering::Relaxed);
        if first {
            tracing::warn!(error = %e, "couldn't mark a bot's program as the first to end when memory runs out, so the system may end kwant instead; said once");
        }
        first
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::linux::*;
    use super::*;
    use crate::test_skip as skip;
    use std::process::Stdio;
    use tokio::io::{AsyncBufReadExt, BufReader};

    /// False, said, when every test below would pass whatever the code does.
    fn can_tell() -> bool {
        // SAFETY: geteuid(2) only returns a number
        let (root, highest) = (unsafe { libc::geteuid() } == 0, score(std::process::id()) == Some(1000));
        if root {
            skip::skip_or_fail("an ordinary user", "run the tests as a user other than root");
        } else if highest {
            skip::skip_or_fail("a score below the highest one", "start the tests from a shell whose /proc/self/oom_score_adj is below 1000");
        }
        !root && !highest
    }

    /// `sleep 60` from a file its user may run but not read: Linux keeps such a program's own files
    /// root's, so its score can't be written after exec.
    fn locked_sleep(dir: &std::path::Path) -> Command {
        let bin = dir.join("sleep");
        // `install`, not a write of our own: see tests/common/exe.rs on "Text file busy"
        let made = std::process::Command::new("bash").arg("-c").arg("install -m 111 \"$(command -v sleep)\" \"$0\"").arg(&bin).status().unwrap();
        assert!(made.success());
        let mut cmd = Command::new(bin);
        cmd.arg("60").stdin(Stdio::null()).kill_on_drop(true);
        cmd
    }

    // Where kwnt may write the score before exec (it is root, or not hardened as here), nothing
    // changed: the program has it from its first moment. The locked file rules out a later write
    #[tokio::test]
    async fn a_program_starts_with_the_score_where_kwnt_may_write_it_before_exec() {
        if !can_tell() {
            return;
        }
        let tmp = tempfile::tempdir().unwrap();
        let child = spawn(&mut locked_sleep(tmp.path())).unwrap();
        let pid = child.id().unwrap();
        assert_eq!(score(pid), Some(1000));
        assert!(refused(&raise(pid).unwrap_err()), "its score can't be written any more");
        assert!(look(pid).is_ok(), "marked before it was locked, so there is nothing to say");
    }

    #[tokio::test]
    async fn a_program_whose_score_cant_be_written_is_a_refusal() {
        if !can_tell() {
            return;
        }
        let tmp = tempfile::tempdir().unwrap();
        let child = locked_sleep(tmp.path()).spawn().unwrap();
        assert!(refused(&look(child.id().unwrap()).unwrap_err()));
    }

    /// A program nothing has marked, one it started, and one it started whose parent has gone.
    async fn unmarked(own_group: bool) -> (tokio::process::Child, [u32; 3]) {
        let mut cmd = Command::new("bash");
        cmd.arg("-c").arg("sleep 60 & echo $!; (sleep 60 & echo $!); echo end; wait");
        cmd.stdin(Stdio::null()).stdout(Stdio::piped()).kill_on_drop(true);
        if own_group {
            cmd.process_group(0);
        }
        let mut child = cmd.spawn().unwrap();
        let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
        let mut pids = vec![child.id().unwrap()];
        while let Some(l) = lines.next_line().await.unwrap().filter(|l| l != "end") {
            pids.push(l.parse().unwrap());
        }
        assert!(pids.iter().all(|p| score(*p).is_some_and(|s| s < 1000)), "nothing is marked yet");
        (child, pids.try_into().unwrap())
    }

    fn end(pids: [u32; 3]) {
        for p in pids {
            // SAFETY: kill(2) takes plain integers; these are this test's own programs
            unsafe { libc::kill(p as i32, libc::SIGKILL) };
        }
    }

    #[tokio::test]
    async fn a_look_raises_the_program_what_it_started_and_what_lost_its_parent() {
        if !can_tell() {
            return;
        }
        let (_child, pids) = unmarked(true).await;
        look(pids[0]).unwrap();
        let scores = pids.map(score);
        end(pids);
        assert_eq!(scores, [Some(1000); 3]);
    }

    // An MCP server leads no group of its own: what it started is found as its child
    #[tokio::test]
    async fn a_look_finds_what_a_program_without_its_own_group_started() {
        if !can_tell() {
            return;
        }
        let (_child, pids) = unmarked(false).await;
        look(pids[0]).unwrap();
        let scores = pids.map(score);
        end(pids);
        assert_eq!(scores[..2], [Some(1000); 2]);
    }

    // What the look right after the start can't find, a later one does
    #[tokio::test]
    async fn a_later_look_finds_what_lost_its_parent() {
        if !can_tell() {
            return;
        }
        let (_child, pids) = unmarked(true).await;
        after_start(pids[0]);
        let mut found = false;
        for _ in 0..200 {
            found = score(pids[2]) == Some(1000);
            if found {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        end(pids);
        assert!(found);
    }

    #[test]
    fn the_group_is_read_past_a_name_with_brackets() {
        assert_eq!(group_in("42 (cat) S 7 40 40 0 -1"), Some(40));
        assert_eq!(group_in("42 (a) R 1 2 (b) S 7 40 40 0 -1"), Some(40));
        assert_eq!(group_in("42 (cat"), None);
    }

    #[test]
    fn a_refused_mark_is_said_once_and_an_ended_program_is_no_refusal() {
        let said = Default::default();
        let e = std::io::Error::from_raw_os_error(libc::EACCES);
        assert!(refused(&e));
        assert!(say_once(&said, &e));
        assert!(!say_once(&said, &e));
        // Above the highest process number there can be
        assert!(!refused(&raise(u32::MAX).unwrap_err()));
        assert!(look(u32::MAX).is_ok());
    }
}
