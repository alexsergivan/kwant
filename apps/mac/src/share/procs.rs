//! The processes a shared server starts, and clearing what a crash left behind.
//!
//! Each server is the leader of its own process group, so stopping it ends what it started too.
//! While it runs, the group's members are written down (`desktop-share-running.json`): their pid,
//! their start time and a digest of their command line. At the next start of the app, a process
//! is ended only when all three still match, so it is provably the one written down: never by
//! name, and never by a pid alone, which the system may have given to something else since.

use super::store::{hex, write_private};
use ring::digest;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

pub const FILE: &str = "desktop-share-running.json";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Process {
    pub pid: u32,
    pub group: u32,
    pub started: String,
    /// SHA-256 of the command line, which can hold a key.
    pub command: String,
}

impl Process {
    /// The same process, not only the same pid.
    fn is(&self, now: &Process) -> bool {
        self.pid == now.pid && self.started == now.started && self.command == now.command
    }
}

/// Reads `ps -o pid=,pgid=,lstart=,command=`: lstart is five words in the C locale.
pub fn parse_ps(out: &str) -> Vec<Process> {
    out.lines()
        .filter_map(|line| {
            let mut rest = line;
            let mut word = || {
                rest = rest.trim_start();
                let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
                let (word, after) = rest.split_at(end);
                rest = after;
                (!word.is_empty()).then_some(word)
            };
            let pid = word()?.parse().ok()?;
            let group = word()?.parse().ok()?;
            let started = [word()?, word()?, word()?, word()?, word()?].join(" ");
            let command = rest.trim();
            let command = hex(digest::digest(&digest::SHA256, command.as_bytes()).as_ref());
            Some(Process { pid, group, started, command })
        })
        .collect()
}

/// Every process running now.
#[cfg(unix)]
pub fn running() -> Vec<Process> {
    let out = std::process::Command::new("/bin/ps")
        .args(["-A", "-ww", "-o", "pid=,pgid=,lstart=,command="])
        .env_clear()
        .env("LC_ALL", "C")
        .env("TZ", "UTC0")
        .stdin(std::process::Stdio::null())
        .output();
    match out {
        Ok(out) if out.status.success() => parse_ps(&String::from_utf8_lossy(&out.stdout)),
        _ => Vec::new(),
    }
}

/// Sharing is offered on a Mac; elsewhere nothing is written down.
#[cfg(not(unix))]
pub fn running() -> Vec<Process> {
    Vec::new()
}

/// A pid that can be signalled: never 0 (our own group), 1, or ourselves.
#[cfg(unix)]
fn signalable(pid: u32) -> Option<i32> {
    (pid > 1 && pid != std::process::id()).then(|| i32::try_from(pid).ok())?
}

#[cfg(unix)]
pub fn signal_group(group: u32, force: bool) {
    if let Some(group) = signalable(group) {
        // SAFETY: kill(2) with a negative pid signals that process group; no memory involved
        unsafe {
            libc::kill(-group, if force { libc::SIGKILL } else { libc::SIGTERM });
        }
    }
}

#[cfg(unix)]
fn signal_one(pid: u32) {
    if let Some(pid) = signalable(pid) {
        // SAFETY: kill(2) signals one process; no memory involved
        unsafe {
            libc::kill(pid, libc::SIGKILL);
        }
    }
}

#[cfg(not(unix))]
pub fn signal_group(_group: u32, _force: bool) {}

#[cfg(not(unix))]
fn signal_one(_pid: u32) {}

/// What this run of the app has running, on disk.
pub struct Ledger {
    file: PathBuf,
    list: Mutex<Vec<Process>>,
}

impl Ledger {
    /// Ends what the last run left behind, then starts an empty list.
    pub fn open(data_dir: &Path) -> Ledger {
        let file = data_dir.join(FILE);
        let left: Vec<Process> =
            std::fs::read_to_string(&file).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
        if !left.is_empty() {
            end_leftovers(&left, &running());
        }
        let ledger = Ledger { file, list: Mutex::new(Vec::new()) };
        if !left.is_empty() {
            ledger.write(&[]);
        }
        ledger
    }

    /// Writes down the members of `group` as they are now, keeping those of other groups.
    pub fn note(&self, group: u32) {
        let now = running();
        let mut list = self.list.lock().unwrap();
        // a member whose leader has gone is still in the group and still ours
        let members: Vec<Process> = now.into_iter().filter(|p| p.group == group).collect();
        if members.is_empty() {
            return;
        }
        list.retain(|p| p.group != group);
        list.extend(members);
        self.write(&list);
    }

    /// Ends a group this run started and forgets it.
    pub fn end(&self, group: u32) {
        signal_group(group, true);
        let mut list = self.list.lock().unwrap();
        let before = list.len();
        list.retain(|p| p.group != group);
        if list.len() != before {
            self.write(&list);
        }
    }

    fn write(&self, list: &[Process]) {
        let written =
            serde_json::to_vec(list).map_err(std::io::Error::from).and_then(|b| write_private(&self.file, &b));
        if let Err(e) = written {
            tracing::warn!(error = %e, "couldn't write down which shared servers run");
        }
    }
}

/// Ends the written-down processes that are still the same ones. A whole group only when its
/// leader is; else each member that is, one by one.
fn end_leftovers(left: &[Process], now: &[Process]) {
    let still: Vec<&Process> = left.iter().filter(|l| now.iter().any(|n| l.is(n) && n.group == l.group)).collect();
    for process in &still {
        if process.pid == process.group {
            tracing::info!(pid = process.pid, "ending a shared server the app left running");
            signal_group(process.group, true);
        } else {
            tracing::info!(pid = process.pid, "ending a process a shared server left running");
            signal_one(process.pid);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ps_lines_are_read_and_the_command_is_not_kept() {
        let out = "  501   501 Sun Dec 27 04:30:00 2026     node server.js --api-key s3cret\n junk\n7 7 Sun Dec  6 01:02:03 2026 sh\n";
        let list = parse_ps(out);
        assert_eq!(list.len(), 2);
        assert_eq!((list[0].pid, list[0].group, list[0].started.as_str()), (501, 501, "Sun Dec 27 04:30:00 2026"));
        assert_eq!(list[1].started, "Sun Dec 6 01:02:03 2026");
        assert!(!format!("{list:?}").contains("s3cret"));
    }

    #[cfg(unix)]
    #[test]
    fn after_a_crash_only_what_is_provably_ours_is_ended() {
        use std::os::unix::process::CommandExt;
        use std::time::{Duration, Instant};
        // a server that started a helper, as a group of its own
        let spawn =
            || std::process::Command::new("sh").args(["-c", "sleep 60 & wait"]).process_group(0).spawn().unwrap();
        let members = |group: u32| running().into_iter().filter(|p| p.group == group).collect::<Vec<_>>();
        let started = |group: u32| {
            let until = Instant::now() + Duration::from_secs(5);
            while members(group).len() < 2 && Instant::now() < until {
                std::thread::sleep(Duration::from_millis(20));
            }
        };
        let (mut ours, mut stranger) = (spawn(), spawn());
        started(ours.id());
        started(stranger.id());

        let dir = tempfile::tempdir().unwrap();
        let ledger = Ledger::open(dir.path());
        ledger.note(ours.id());
        ledger.note(stranger.id());
        // the stranger: its pid is written down, but it started at another time, as when the
        // system gave an old server's pid to a new process
        let file = dir.path().join(FILE);
        let mut list: Vec<Process> = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
        assert_eq!(list.len(), 4, "each server and its helper");
        for p in list.iter_mut().filter(|p| p.group == stranger.id()) {
            p.started = "Thu Jan 1 00:00:00 1970".into();
        }
        std::fs::write(&file, serde_json::to_vec(&list).unwrap()).unwrap();
        drop(ledger);

        // the next start of the app
        let _ledger = Ledger::open(dir.path());
        assert!(!ours.wait().unwrap().success(), "ended");
        let gone = Instant::now() + Duration::from_secs(5);
        while !members(ours.id()).is_empty() && Instant::now() < gone {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(members(ours.id()).is_empty(), "its helper too");
        assert_eq!(stranger.try_wait().unwrap(), None, "a process that isn't provably ours runs on");
        assert_eq!(members(stranger.id()).len(), 2);
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "[]");
        signal_group(stranger.id(), true);
        let _ = stranger.wait();
    }
}
