//! How kwnt's last run ended, so the chat can say when it was probably for memory.
//!
//! A kwnt the system ends for lack of memory can't say so itself, and Docker forgets the reason when
//! it starts the container again. So each run keeps a small file in the data folder: whether it has
//! ended in order, how many programs the system had stopped for memory by then, and the server's boot
//! id, because that count starts at 0 with every boot. The next start reads it before writing its own.
//!
//! The count is the whole server's (`oom_kill` in /proc/vmstat): the container's own count is gone
//! with the container. A kwnt killed by something else in the same minute as another container's
//! program reads the same, so whoever words this says "probably".
//!
//! Linux only. Elsewhere, and with no file or one that can't be read, nothing is known.

use serde::{Deserialize, Serialize};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::Path;
use std::sync::{Arc, Mutex};

/// The file in the data folder. Nothing of a command or a chat is in it.
pub const FILE: &str = "last-run.json";

/// More than any file this writes; a longer one is someone else's.
const MAX_BYTES: u64 = 1024;

/// How the run before this one ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum End {
    /// It was told to stop, or ended by itself with an error.
    InOrder,
    /// It was cut off, and nothing says by what.
    CutOff,
    /// It was cut off, and since its last note the system stopped a program for lack of memory.
    MemoryRanOut,
}

/// What can be seen of the server at one moment.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Seen {
    /// Programs the system has stopped for lack of memory since it booted.
    pub kills: Option<u64>,
    pub boot_id: Option<String>,
}

impl Seen {
    pub fn now() -> Self {
        #[cfg(target_os = "linux")]
        let boot_id = std::fs::read_to_string("/proc/sys/kernel/random/boot_id").ok().map(|id| id.trim().to_string());
        #[cfg(not(target_os = "linux"))]
        let boot_id: Option<String> = None;
        Self { kills: crate::tools::shell::server_oom_kills(), boot_id: boot_id.filter(|id| !id.is_empty()) }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Note {
    ended: bool,
    /// Signed, so a test can write one below a server's 0.
    kills: i64,
    boot_id: String,
}

fn end_of(note: &Note, now: &Note) -> End {
    if note.ended {
        End::InOrder
    } else if note.boot_id == now.boot_id && now.kills > note.kills {
        End::MemoryRanOut
    } else {
        End::CutOff
    }
}

/// This run's note. Dropped, it says the run ended in order: a kill drops nothing.
pub struct ThisRun {
    /// How the run before it ended; `None` when that isn't known.
    pub before: Option<End>,
    open: Arc<Mutex<Option<Open>>>,
}

struct Open {
    file: File,
    note: Note,
}

impl ThisRun {
    /// Reads what the last run left in `data_dir`, then starts this run's own note. When another
    /// kwnt that is still running has this folder, its note is left alone and nothing is known.
    pub fn begin(data_dir: &Path, seen: Seen) -> Self {
        let (before, open) = match begin(data_dir, seen) {
            Some((before, open)) => (before, Some(open)),
            None => (None, None),
        };
        Self { before, open: Arc::new(Mutex::new(open)) }
    }

    /// The run ends in order. Called as soon as kwnt is told to stop: what it still tidies up may
    /// take longer than it is given.
    pub fn ends(&self) {
        // The note is given up with this, so a renewal under way can't write "running" again
        if let Some(mut open) = self.open.lock().unwrap_or_else(|e| e.into_inner()).take() {
            open.note.ended = true;
            open.write();
        }
    }

    /// Keeps the count up to date until `cancel`: a program stopped while kwnt kept running must not
    /// be taken for kwnt's own end later.
    pub fn keep_up(&self, cancel: tokio_util::sync::CancellationToken) {
        let open = self.open.clone();
        if open.lock().unwrap_or_else(|e| e.into_inner()).is_none() {
            return;
        }
        tokio::spawn(async move {
            loop {
                tokio::select! {
                    _ = cancel.cancelled() => return,
                    _ = tokio::time::sleep(std::time::Duration::from_secs(60)) => {}
                }
                renew(&open, crate::tools::shell::server_oom_kills());
            }
        });
    }

    /// One renewal, as [`keep_up`](Self::keep_up) does each minute. Writes only when the count changed.
    pub fn renew(&self, kills: Option<u64>) {
        renew(&self.open, kills);
    }
}

impl Drop for ThisRun {
    fn drop(&mut self) {
        self.ends();
    }
}

fn renew(open: &Mutex<Option<Open>>, kills: Option<u64>) {
    let Some(kills) = kills.and_then(|k| i64::try_from(k).ok()) else { return };
    if let Some(open) = open.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
        if open.note.kills != kills {
            open.note.kills = kills;
            open.write();
        }
    }
}

fn begin(data_dir: &Path, seen: Seen) -> Option<(Option<End>, Open)> {
    let note = Note { ended: false, kills: i64::try_from(seen.kills?).ok()?, boot_id: seen.boot_id? };
    let mut options = std::fs::OpenOptions::new();
    options.read(true).write(true).create(true).truncate(false);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        // Never through a link, and never waiting on a pipe
        options.mode(0o600).custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    let mut file = match options.open(data_dir.join(FILE)) {
        Ok(file) => file,
        Err(e) => {
            tracing::debug!(error = %e, "can't keep how this run ends");
            return None;
        }
    };
    // The system lets go of it when that kwnt ends, however it ends. A folder that can't be locked
    // (some network folders) is used without
    if matches!(file.try_lock(), Err(std::fs::TryLockError::WouldBlock)) {
        return None;
    }
    let mut text = String::new();
    let read = (&mut file).take(MAX_BYTES).read_to_string(&mut text);
    let last: Option<Note> = read.ok().and_then(|_| serde_json::from_str(&text).ok());
    let before = last.map(|last| end_of(&last, &note));
    let mut open = Open { file, note };
    open.write();
    Some((before, open))
}

impl Open {
    /// In place, because the lock is on this very file. A note cut off halfway can't be read, and
    /// then nothing is known.
    fn write(&mut self) {
        let written = serde_json::to_vec(&self.note).map_err(std::io::Error::from).and_then(|text| {
            self.file.seek(SeekFrom::Start(0))?;
            self.file.write_all(&text)?;
            self.file.set_len(text.len() as u64)
        });
        if let Err(e) = written {
            tracing::debug!(error = %e, "can't keep how this run ends");
        }
    }
}

// Linux only, as the note itself: on Windows its lock also keeps these tests from reading it
#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;

    fn seen(kills: u64, boot: &str) -> Seen {
        Seen { kills: Some(kills), boot_id: Some(boot.into()) }
    }

    fn text(dir: &Path) -> String {
        std::fs::read_to_string(dir.join(FILE)).unwrap()
    }

    /// A run that is cut off: its note stays as it was at that moment.
    fn cut_off(dir: &Path, run: ThisRun) {
        let left = text(dir);
        drop(run);
        std::fs::write(dir.join(FILE), left).unwrap();
    }

    #[test]
    fn a_first_start_knows_nothing_and_a_run_that_is_told_to_stop_ended_in_order() {
        let dir = tempfile::tempdir().unwrap();
        let run = ThisRun::begin(dir.path(), seen(5, "a"));
        assert_eq!(run.before, None);
        run.ends();
        // What comes after "Shutting down…" changes nothing, a late renewal included
        let left = text(dir.path());
        run.renew(Some(9));
        assert_eq!(text(dir.path()), left);
        cut_off(dir.path(), run);
        assert_eq!(ThisRun::begin(dir.path(), seen(9, "a")).before, Some(End::InOrder), "also when memory ran out since");
    }

    #[test]
    fn a_run_that_ends_by_itself_with_an_error_ended_in_order() {
        let dir = tempfile::tempdir().unwrap();
        drop(ThisRun::begin(dir.path(), seen(5, "a")));
        assert_eq!(ThisRun::begin(dir.path(), seen(6, "a")).before, Some(End::InOrder));
    }

    #[test]
    fn a_run_cut_off_while_the_count_rose_ended_for_memory() {
        let dir = tempfile::tempdir().unwrap();
        cut_off(dir.path(), ThisRun::begin(dir.path(), seen(5, "a")));
        let run = ThisRun::begin(dir.path(), seen(6, "a"));
        assert_eq!(run.before, Some(End::MemoryRanOut));
        // Said once: the next start compares with this run's own count
        cut_off(dir.path(), run);
        assert_eq!(ThisRun::begin(dir.path(), seen(6, "a")).before, Some(End::CutOff));
    }

    #[test]
    fn a_kill_kwnt_lived_through_is_not_its_own_end() {
        let dir = tempfile::tempdir().unwrap();
        let run = ThisRun::begin(dir.path(), seen(5, "a"));
        run.renew(Some(6));
        run.renew(None);
        cut_off(dir.path(), run);
        assert_eq!(ThisRun::begin(dir.path(), seen(6, "a")).before, Some(End::CutOff));
    }

    #[test]
    fn another_boot_or_a_count_that_went_down_is_no_sign_of_memory() {
        for now in [seen(9, "b"), seen(4, "a"), seen(0, "b")] {
            let dir = tempfile::tempdir().unwrap();
            cut_off(dir.path(), ThisRun::begin(dir.path(), seen(5, "a")));
            assert_eq!(ThisRun::begin(dir.path(), now.clone()).before, Some(End::CutOff), "{now:?}");
        }
    }

    #[test]
    fn a_broken_note_says_nothing_and_is_replaced() {
        for broken in ["", "{", "[]", "{\"ended\":false}", &"x".repeat(5000)] {
            let dir = tempfile::tempdir().unwrap();
            std::fs::write(dir.path().join(FILE), broken).unwrap();
            let run = ThisRun::begin(dir.path(), seen(5, "a"));
            assert_eq!(run.before, None, "{broken:.20}");
            assert_eq!(text(dir.path()), r#"{"ended":false,"kills":5,"boot_id":"a"}"#);
        }
    }

    #[test]
    fn a_server_that_shows_no_count_or_boot_id_keeps_no_note() {
        for none in [Seen::default(), Seen { kills: Some(1), boot_id: None }, Seen { kills: None, boot_id: Some("a".into()) }] {
            let dir = tempfile::tempdir().unwrap();
            assert_eq!(ThisRun::begin(dir.path(), none).before, None);
            assert!(!dir.path().join(FILE).exists());
        }
    }

    #[test]
    fn a_second_kwnt_on_the_folder_leaves_the_first_ones_note_alone() {
        let dir = tempfile::tempdir().unwrap();
        let first = ThisRun::begin(dir.path(), seen(5, "a"));
        let second = ThisRun::begin(dir.path(), seen(6, "a"));
        assert_eq!(second.before, None, "the first is still running");
        second.renew(Some(7));
        drop(second);
        assert_eq!(text(dir.path()), r#"{"ended":false,"kills":5,"boot_id":"a"}"#);
        cut_off(dir.path(), first);
        assert_eq!(ThisRun::begin(dir.path(), seen(6, "a")).before, Some(End::MemoryRanOut));
    }

    #[test]
    fn a_linux_server_shows_both() {
        let now = Seen::now();
        assert!(now.kills.is_some() && now.boot_id.is_some_and(|id| id.len() == 36), "{:?}", Seen::now());
    }

    #[test]
    fn the_note_is_the_owners_and_never_goes_through_a_link() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let _run = ThisRun::begin(dir.path(), seen(5, "a"));
        assert_eq!(std::fs::metadata(dir.path().join(FILE)).unwrap().permissions().mode() & 0o777, 0o600);
        let (dir, other) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        std::os::unix::fs::symlink(other.path().join("x"), dir.path().join(FILE)).unwrap();
        assert_eq!(ThisRun::begin(dir.path(), seen(5, "a")).before, None);
        assert!(!other.path().join("x").exists());
    }
}
