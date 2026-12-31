//! A chat's own temp folder: `<temp>/kwnt-work-<install>/<chat>`, for the working files of the
//! CLI bots' turns there. Every turn of the chat gets the same one (as `TMPDIR`, on Windows `TMP`
//! and `TEMP`) and [`crate::server::work_files`] removes it [`KEEP`] after the chat's last turn.
//!
//! Beside each folder lies `<chat>.chat`, which kwant writes when a turn starts and ends: it holds
//! the chat's id, and its time is the last turn's. Only a folder with its own `.chat` file is ever
//! removed, and nothing outside the root is ever looked at. The rest of the temp folder belongs to
//! the person and their other programs.

use crate::fsx::UnixMode;
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex, MutexGuard};
use std::time::{Duration, SystemTime};

pub mod rows;

/// How long a folder stays after its chat's last turn, and after the last write in it. Later turns
/// and hand-offs do read such files, nearly always within a few hours; a day of them can fill a
/// small server's disk.
pub const KEEP: Duration = Duration::from_secs(6 * 60 * 60);

const ROOT_PREFIX: &str = "kwnt-work-";
const CHAT_FILE: &str = "chat";
const GONE: &str = ".gone-";

/// The folders running turns hold, with how many turns hold each. A folder is taken out of the way
/// only under this lock, so a turn that starts meanwhile gets a new one.
static HELD: LazyLock<Mutex<HashMap<PathBuf, usize>>> = LazyLock::new(Default::default);

fn held() -> MutexGuard<'static, HashMap<PathBuf, usize>> {
    HELD.lock().unwrap_or_else(|e| e.into_inner())
}

/// The folders being deleted right now, by the sweep or by the person's press: the other one leaves
/// them alone.
static DELETING: LazyLock<Mutex<HashSet<PathBuf>>> = LazyLock::new(Default::default);

fn deleting() -> MutexGuard<'static, HashSet<PathBuf>> {
    DELETING.lock().unwrap_or_else(|e| e.into_inner())
}

fn short(s: &str, bytes: usize) -> String {
    Sha256::digest(s.as_bytes()).iter().take(bytes).map(|b| format!("{b:02x}")).collect()
}

/// This install's root, named after its data folder: two kwants on one computer never sweep each
/// other's. On a Mac it is in `/tmp`, not in the long per-user temp folder: programs put sockets in
/// `TMPDIR`, whose path may have about 100 characters, and `/tmp` is the place kwant's checks know.
pub fn root() -> PathBuf {
    let base = if cfg!(target_os = "macos") { PathBuf::from("/tmp") } else { std::env::temp_dir() };
    let base = std::path::absolute(&base).unwrap_or(base);
    base.join(format!("{ROOT_PREFIX}{}", short(&super::mac_local::data_dir().to_string_lossy(), 4)))
}

/// A real folder (not a link) that is this user's own.
fn own_dir(path: &Path) -> bool {
    let Ok(meta) = std::fs::symlink_metadata(path) else { return false };
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        // SAFETY: geteuid has no preconditions and can't fail
        if meta.uid() != unsafe { libc::geteuid() } {
            return false;
        }
    }
    meta.is_dir()
}

/// Makes `path` as a folder only this user can open, or takes the one that is there when it is
/// this user's own.
fn private_dir(path: &Path) -> std::io::Result<()> {
    match std::fs::DirBuilder::new().unix_mode(0o700).create(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists && own_dir(path) => crate::fsx::set_mode(path, 0o700),
        Err(e) => Err(e),
    }
}

/// Writes a folder's `.chat` file, as a new file moved into place: a link a bot put there is
/// replaced, never written through.
fn note_turn(root: &Path, name: &str, chat: &str) -> std::io::Result<()> {
    let new = root.join(format!("{name}.{CHAT_FILE}.new"));
    let _ = std::fs::remove_file(&new);
    let mut file = std::fs::OpenOptions::new().write(true).create_new(true).unix_mode(0o600).open(&new)?;
    file.write_all(chat.as_bytes())?;
    drop(file);
    std::fs::rename(&new, root.join(format!("{name}.{CHAT_FILE}")))
}

/// The chat a folder's `.chat` file names and when its last turn started or ended; `None` when
/// there is no such file, or it isn't the one kwant wrote for that folder.
fn last_turn(root: &Path, name: &str) -> Option<(String, SystemTime)> {
    let file = root.join(format!("{name}.{CHAT_FILE}"));
    let meta = std::fs::symlink_metadata(&file).ok().filter(|m| m.is_file() && m.len() < 1024)?;
    let chat = std::fs::read_to_string(&file).ok()?;
    (short(&chat, 8) == name).then_some((chat, meta.modified().ok()?))
}

/// A chat's folder while one of its turns runs. Dropping it (the turn ended or was cancelled) lets
/// the folder go [`KEEP`] later.
#[derive(Debug)]
pub struct WorkFolder {
    root: PathBuf,
    name: String,
    chat: String,
    path: PathBuf,
}

impl WorkFolder {
    /// The folder of `chat` in `root` for a turn that starts now. `None` when there is no chat or the folder
    /// can't be made: the turn then runs with the computer's temp folder, as it always did.
    pub fn for_turn(root: &Path, chat: &str) -> Option<Self> {
        if chat.is_empty() {
            return None;
        }
        Self::take(root, chat).map_err(|e| tracing::warn!(error = %e, "couldn't make a chat's temp folder; its turn uses the usual one")).ok()
    }

    pub(crate) fn take(root: &Path, chat: &str) -> std::io::Result<Self> {
        Self::take_with(root, chat, &mount_list())
    }

    fn take_with(root: &Path, chat: &str, mounts: &str) -> std::io::Result<Self> {
        let name = short(chat, 8);
        let path = root.join(&name);
        let mut held = held();
        private_dir(root)?;
        if last_turn(root, &name).is_some_and(|(other, _)| other != chat) {
            return Err(std::io::Error::other("another chat has a folder of that name"));
        }
        note_turn(root, &name, chat)?;
        // The person's drive: its rights aren't kwant's to change, and one that hangs would hold up
        // every turn that waits for the lock
        if mounted(mounts, &path, str::is_empty) {
            return Err(std::io::Error::other("a drive is mounted on it"));
        }
        private_dir(&path)?;
        *held.entry(path.clone()).or_default() += 1;
        Ok(Self { root: root.into(), name, chat: chat.into(), path })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Makes it the temp folder of a CLI and of all it starts.
    pub fn set_env(&self, cmd: &mut tokio::process::Command) {
        for key in if cfg!(windows) { &["TMP", "TEMP"][..] } else { &["TMPDIR"][..] } {
            cmd.env(key, &self.path);
        }
    }

    /// The prompt's lines about it. `TMPDIR` alone isn't enough: bots write to `/tmp/<name>` by name.
    pub fn prompt_block(&self) -> String {
        format!(
            "\n\n[Working files]\nFor working files you would put in /tmp or another temp folder (downloads, renders, build output, scripts), \
             use {} instead, never /tmp itself: kwant clears that folder some hours after this chat's last turn. \
             What the person should keep, and what you need again another day, goes in your own folder.",
            self.path.display()
        )
    }
}

impl Drop for WorkFolder {
    fn drop(&mut self) {
        let mut held = held();
        let _ = note_turn(&self.root, &self.name, &self.chat);
        if let Some(n) = held.get_mut(&self.path) {
            *n -= 1;
            if *n == 0 {
                held.remove(&self.path);
            }
        }
    }
}

/// When something was last written to `meta`'s file or folder. On Unix the time the system keeps
/// itself, which unpacking or copying an old file doesn't set back.
fn written(meta: &std::fs::Metadata) -> Option<SystemTime> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        Some(SystemTime::UNIX_EPOCH + Duration::from_secs(u64::try_from(meta.ctime()).ok()?))
    }
    #[cfg(not(unix))]
    {
        // A copied file keeps its old change time and gets a new creation time
        meta.modified().ok().max(meta.created().ok())
    }
}

/// The disk something is on. A folder on another one than the folder around it is a mount. On
/// Windows a drive in a folder is a link of its own kind, which is never followed.
fn disk(meta: &std::fs::Metadata) -> u64 {
    #[cfg(unix)]
    return std::os::unix::fs::MetadataExt::dev(meta);
    #[cfg(not(unix))]
    {
        let _ = meta;
        0
    }
}

/// What is mounted on this computer, as Linux lists it. Read without touching the drives: one whose
/// server is gone would hold the sweep up. Elsewhere [`disk`] alone tells.
fn mount_list() -> String {
    if cfg!(target_os = "linux") { read_mounts(Path::new("/proc/self/mountinfo")) } else { String::new() }
}

/// One mount whose name isn't UTF-8 must not hide the others.
fn read_mounts(list: &Path) -> String {
    std::fs::read(list).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default()
}

/// Whether `mounts` has something at or below `dir`, a folder in the root.
fn listed(mounts: &str, dir: &Path) -> bool {
    mounted(mounts, dir, |rest| rest.is_empty() || rest.starts_with('/'))
}

/// Whether `mounts` has something whose path goes on after `dir` as `such` says. Told by the last
/// two names of `dir`, as the list may name the temp folder another way than `dir` does.
fn mounted(mounts: &str, dir: &Path, such: impl Fn(&str) -> bool) -> bool {
    dir.iter().count() < 2 || places_in(mounts, dir).any(such)
}

/// Where in `dir` something of `mounts` is: its path after `dir`'s own.
fn places_in<'a>(mounts: &'a str, dir: &Path) -> impl Iterator<Item = &'a str> {
    let names: Vec<_> = dir.iter().rev().take(2).map(|n| n.to_string_lossy()).collect();
    let tail = format!("/{}", names.into_iter().rev().collect::<Vec<_>>().join("/"));
    mounts.lines().filter_map(|l| l.split(' ').nth(4)).filter_map(move |at| at.split_once(&tail).map(|(_, rest)| rest))
}

/// Whether `dir` or anything in it is `such`, or can't be looked at. Links are looked at, never
/// followed, and nothing below what is `such` is. What lies in a folder nobody may enter is passed
/// over: it can't be deleted either before [`delete`] opens that folder up and looks again.
fn any_in(dir: &Path, such: impl Fn(&std::fs::Metadata) -> bool) -> bool {
    let mut left = vec![dir.to_path_buf()];
    while let Some(path) = left.pop() {
        let meta = match std::fs::symlink_metadata(&path) {
            Ok(meta) => meta,
            Err(e) if matches!(e.kind(), std::io::ErrorKind::NotFound | std::io::ErrorKind::PermissionDenied) => continue,
            Err(_) => return true,
        };
        if such(&meta) {
            return true;
        }
        if meta.is_dir() {
            left.extend(std::fs::read_dir(&path).into_iter().flatten().flatten().map(|e| e.path()));
        }
    }
    false
}

/// Whether `at` is [`KEEP`] or more before `now`. A time still to come isn't.
fn rested(at: SystemTime, now: SystemTime) -> bool {
    now.duration_since(at).is_ok_and(|age| age >= KEEP)
}

/// Deletes a folder [`sweep`] took out of the way, unless a drive is mounted in it: what is on that
/// isn't kwant's. `home` is the root's disk. Links in it go, what they point to stays. Some tools
/// leave folders nobody may write in (Go's module cache): those are opened up first.
///
/// Nothing when somebody else is at it already.
fn delete(dir: &Path, home: u64, mounts: &impl Fn() -> String) -> std::io::Result<()> {
    if !deleting().insert(dir.to_path_buf()) {
        return Ok(());
    }
    let done = delete_now(dir, home, mounts);
    deleting().remove(dir);
    done
}

fn delete_now(dir: &Path, home: u64, mounts: &impl Fn() -> String) -> std::io::Result<()> {
    let no_drive = || match listed(&mounts(), dir) || any_in(dir, |m| disk(m) != home) {
        true => Err(std::io::Error::other("a drive is mounted in it")),
        false => Ok(()),
    };
    no_drive()?;
    if std::fs::remove_dir_all(dir).is_ok() {
        return Ok(());
    }
    let mut left = vec![dir.to_path_buf()];
    while let Some(path) = left.pop() {
        if std::fs::symlink_metadata(&path).is_ok_and(|m| m.is_dir() && disk(&m) == home) {
            let _ = crate::fsx::set_mode(&path, 0o700);
            left.extend(std::fs::read_dir(&path).into_iter().flatten().flatten().map(|e| e.path()));
        }
    }
    // Again, now that every folder can be looked into
    no_drive()?;
    std::fs::remove_dir_all(dir)
}

/// Whether `name` is one [`short`] gives a chat.
fn is_name(name: &str) -> bool {
    name.len() == 16 && name.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// Removes the folders in `root` whose chat had its last turn, and which were last written to,
/// [`KEEP`] or more before `now`. Never one a turn holds, whose chat is `busy` or with a drive
/// mounted in it. Returns how many.
pub fn sweep(root: &Path, now: SystemTime, busy: impl Fn(&str) -> bool) -> usize {
    sweep_with(root, now, busy, mount_list)
}

fn sweep_with(root: &Path, now: SystemTime, busy: impl Fn(&str) -> bool, mounts: impl Fn() -> String) -> usize {
    if !own_dir(root) {
        return 0;
    }
    let Ok(home) = std::fs::symlink_metadata(root).map(|m| disk(&m)) else { return 0 };
    let mut removed = 0;
    for entry in std::fs::read_dir(root).into_iter().flatten().flatten() {
        let Ok(name) = entry.file_name().into_string() else { continue };
        // What an earlier sweep couldn't finish
        if name.split_once(GONE).is_some_and(|(n, _)| is_name(n)) && own_dir(&entry.path()) {
            let _ = delete(&entry.path(), home, &mounts);
            continue;
        }
        let Some(name) = name.strip_suffix(CHAT_FILE).and_then(|n| n.strip_suffix('.')).filter(|n| is_name(n)) else { continue };
        let resting = || last_turn(root, name).filter(|(_, at)| rested(*at, now));
        let Some((chat, _)) = resting() else { continue };
        let path = root.join(name);
        // The list of mounts first: a folder with a drive on it or in it isn't looked at at all
        if busy(&chat) || listed(&mounts(), &path) {
            continue;
        }
        let there = std::fs::symlink_metadata(&path).is_ok();
        // Something else in the folder's place isn't kwant's
        let stays = || !own_dir(&path) || any_in(&path, |m| disk(m) != home || written(m).is_none_or(|at| !rested(at, now)));
        if there && stays() {
            continue;
        }
        let gone = root.join(format!("{name}{GONE}{}", uuid::Uuid::new_v4().simple()));
        {
            let held = held();
            if held.contains_key(&path) || resting().is_none() || (there && std::fs::rename(&path, &gone).is_err()) {
                continue;
            }
            let _ = std::fs::remove_file(root.join(format!("{name}.{CHAT_FILE}")));
            rows::forget(root, name);
        }
        if there {
            match delete(&gone, home, &mounts) {
                Ok(()) => removed += 1,
                Err(e) => tracing::warn!(error = %e, "couldn't remove all of a chat's temp folder; trying again later"),
            }
        }
    }
    removed
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOUR: Duration = Duration::from_secs(60 * 60);

    /// A root with a neighbour beside it, as in a temp folder other programs use too.
    fn temp() -> (tempfile::TempDir, PathBuf) {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::create_dir(tmp.path().join("wgr")).unwrap();
        std::fs::write(tmp.path().join("wgr/render.png"), "the person's or another program's").unwrap();
        let root = tmp.path().join("kwnt-work-1a2b3c4d");
        (tmp, root)
    }

    /// `chat`'s folder after a turn that made `file` in it.
    fn after_a_turn(root: &Path, chat: &str, file: &str) -> PathBuf {
        let work = WorkFolder::take(root, chat).unwrap();
        std::fs::write(work.path().join(file), "x").unwrap();
        work.path().to_path_buf()
    }

    fn later(hours: u32) -> SystemTime {
        SystemTime::now() + HOUR * hours
    }

    /// Sets a chat's last turn back, as if its folder had been written to since.
    fn last_turn_was(root: &Path, chat: &str, ago: Duration) {
        let file = std::fs::File::options().write(true).open(root.join(format!("{}.chat", short(chat, 8)))).unwrap();
        file.set_modified(SystemTime::now() - ago).unwrap();
    }

    #[test]
    fn a_chat_keeps_one_folder_and_two_never_share() {
        let (_tmp, root) = temp();
        let a = WorkFolder::take(&root, "chat-a").unwrap();
        let again = WorkFolder::take(&root, "chat-a").unwrap();
        let b = WorkFolder::take(&root, "chat-b").unwrap();
        assert_eq!(a.path(), again.path());
        assert_ne!(a.path(), b.path());
        assert!(a.path().is_dir() && b.path().is_dir() && a.path().parent() == Some(root.as_path()));
        #[cfg(unix)]
        for dir in [&root, a.path(), b.path()] {
            assert_eq!(crate::fsx::mode_of(&dir.metadata().unwrap()), 0o700, "{}", dir.display());
        }
        // A folder whose `.chat` file names another chat isn't this one's
        std::fs::rename(root.join(format!("{}.chat", short("chat-b", 8))), root.join(format!("{}.chat", short("chat-c", 8)))).unwrap();
        assert!(last_turn(&root, &short("chat-c", 8)).is_none(), "only the file kwant wrote for that folder counts");
    }

    #[test]
    fn a_turn_without_a_chat_gets_none() {
        let (_tmp, root) = temp();
        assert!(WorkFolder::for_turn(&root, "").is_none() && !root.exists());
    }

    /// Sockets go in it too, and a Mac allows a socket's path 104 characters.
    #[test]
    fn its_path_leaves_room_for_a_socket() {
        let root = root();
        let base = root.parent().unwrap().to_string_lossy().len();
        let path = root.join(short("4b1f0f0e-8f5e-4a53-9a55-0d5f8a0f3b11", 8));
        assert_eq!(path.to_string_lossy().len() - base, 36);
        assert!(!cfg!(target_os = "macos") || root.starts_with("/tmp"));
    }

    #[tokio::test]
    async fn a_program_a_turn_starts_gets_it_as_its_temp_folder() {
        let (_tmp, root) = temp();
        let work = WorkFolder::take(&root, "chat-a").unwrap();
        let mut cmd = if cfg!(windows) { tokio::process::Command::new("cmd") } else { tokio::process::Command::new("sh") };
        if cfg!(windows) {
            cmd.args(["/C", "echo %TMP%;%TEMP%"]);
        } else {
            cmd.args(["-c", "echo \"$TMPDIR\""]);
        }
        work.set_env(&mut cmd);
        let said = String::from_utf8(cmd.output().await.unwrap().stdout).unwrap();
        let path = work.path().display();
        assert_eq!(said.trim(), if cfg!(windows) { format!("{path};{path}") } else { path.to_string() });
        assert!(work.prompt_block().contains(&path.to_string()));
    }

    #[test]
    fn a_folder_goes_hours_after_the_last_turn_and_not_before() {
        let (tmp, root) = temp();
        let path = after_a_turn(&root, "chat-a", "render.png");
        assert_eq!(sweep(&root, later(5), |_| false), 0);
        assert!(path.join("render.png").exists());
        assert_eq!(sweep(&root, later(7), |_| false), 1);
        assert_eq!(std::fs::read_dir(&root).unwrap().count(), 0, "the folder and its `.chat` file are gone");
        assert!(tmp.path().join("wgr/render.png").exists(), "nothing beside the root is touched");
        // The chat goes on: it gets its folder again
        assert_eq!(after_a_turn(&root, "chat-a", "next.png"), path);
    }

    #[test]
    fn a_running_turns_folder_stays_until_the_last_one_ends() {
        let (_tmp, root) = temp();
        let one = WorkFolder::take(&root, "chat-a").unwrap();
        let two = WorkFolder::take(&root, "chat-a").unwrap();
        assert_eq!(sweep(&root, later(48), |_| false), 0);
        drop(one);
        assert_eq!(sweep(&root, later(48), |_| false), 0, "the chat's other turn still runs");
        // The hours count from the end of a turn, not from its start
        last_turn_was(&root, "chat-a", HOUR * 40);
        let name = short("chat-a", 8);
        drop(two);
        assert!(last_turn(&root, &name).unwrap().1 > SystemTime::now() - HOUR);
        assert_eq!(sweep(&root, later(48), |_| false), 1);
    }

    #[test]
    fn a_busy_chats_folder_stays() {
        let (_tmp, root) = temp();
        let parked = after_a_turn(&root, "parked", "a");
        let done = after_a_turn(&root, "done", "a");
        assert_eq!(sweep(&root, later(48), |chat| chat == "parked"), 1);
        assert!(parked.join("a").exists() && !done.exists());
    }

    #[test]
    fn a_folder_just_written_to_stays() {
        let (_tmp, root) = temp();
        let path = after_a_turn(&root, "chat-a", "a");
        std::fs::create_dir_all(path.join("deep/er")).unwrap();
        // An old file unpacked just now: its own time says years ago
        let old = std::fs::File::create(path.join("deep/er/old.txt")).unwrap();
        old.set_modified(SystemTime::now() - HOUR * 24 * 365).unwrap();
        // Windows doesn't move a folder while a file in it is open
        drop(old);
        last_turn_was(&root, "chat-a", HOUR * 40);
        assert_eq!(sweep(&root, SystemTime::now(), |_| false), 0);
        assert!(path.join("deep/er/old.txt").exists());
        assert_eq!(sweep(&root, later(7), |_| false), 1);
    }

    #[test]
    fn nothing_kwant_didnt_make_is_removed() {
        let (tmp, root) = temp();
        after_a_turn(&root, "chat-a", "a");
        // In the root, but not made by kwant: no `.chat` file, one for another folder, other names
        for dir in ["mine", "0123456789abcdef", "fedcba9876543210", "mine.gone-1"] {
            std::fs::create_dir(root.join(dir)).unwrap();
            std::fs::write(root.join(dir).join("keep.txt"), "x").unwrap();
        }
        std::fs::write(root.join("fedcba9876543210.chat"), "chat-a").unwrap();
        std::fs::write(root.join("notes.chat"), "x").unwrap();
        assert_eq!(sweep(&root, later(48), |_| false), 1);
        for left in ["mine/keep.txt", "0123456789abcdef/keep.txt", "fedcba9876543210/keep.txt", "mine.gone-1/keep.txt", "fedcba9876543210.chat", "notes.chat"] {
            assert!(root.join(left).exists(), "{left}");
        }
        assert!(tmp.path().join("wgr/render.png").exists());
        assert_eq!(sweep(&tmp.path().join("not-there"), later(48), |_| false), 0);
    }

    /// The person's files on a drive a bot mounted there (sshfs, rclone) are not kwant's to delete.
    #[cfg(unix)]
    #[test]
    fn a_folder_with_a_drive_mounted_in_it_stays() {
        let (_tmp, root) = temp();
        let path = after_a_turn(&root, "chat-a", "a");
        after_a_turn(&root, "chat-b", "b");
        std::fs::create_dir(path.join("www")).unwrap();
        std::fs::write(path.join("www/site.html"), "the person's").unwrap();
        // The list may know the temp folder by another path, as on a Mac
        let line = |at: &Path| format!("36 35 98:0 / /real/kwnt-work-1a2b3c4d/{} rw shared:1 - fuse.sshfs host:/site rw\n", at.strip_prefix(&root).unwrap().display());
        assert_eq!(sweep_with(&root, later(48), |_| false, || line(&path.join("www"))), 1, "only the other chat's folder goes");
        assert!(path.join("www/site.html").exists() && path.join("a").exists());
        // One an earlier sweep took out of the way before the drive was seen
        let gone = root.join(format!("{}{GONE}1", short("chat-a", 8)));
        std::fs::rename(&path, &gone).unwrap();
        for _ in 0..2 {
            sweep_with(&root, later(48), |_| false, || line(&gone.join("www")));
            assert!(gone.join("www/site.html").exists());
        }
        // Unmounted: it goes
        sweep_with(&root, later(48), |_| false, String::new);
        assert_eq!(std::fs::read_dir(&root).unwrap().count(), 0);
    }

    #[cfg(unix)]
    #[test]
    fn a_turn_leaves_a_drive_on_its_folder_alone() {
        let (_tmp, root) = temp();
        let path = after_a_turn(&root, "chat-a", "a");
        crate::fsx::set_mode(&path, 0o755).unwrap();
        let at = |place: &Path| format!("36 35 98:0 / {} rw - fuse.sshfs host:/site rw\n", place.display());
        assert!(WorkFolder::take_with(&root, "chat-a", &at(&path)).is_err(), "that turn uses the usual temp folder");
        assert_eq!(crate::fsx::mode_of(&path.metadata().unwrap()), 0o755, "the drive's rights stay");
        // One in the folder is no reason, nor is one on another chat's
        for place in [path.join("www"), root.join("fedcba9876543210")] {
            assert!(WorkFolder::take_with(&root, "chat-a", &at(&place)).is_ok(), "{}", place.display());
        }
    }

    #[test]
    fn a_mount_with_an_odd_name_hides_no_other() {
        let (tmp, root) = temp();
        let list = tmp.path().join("mountinfo");
        let dir = root.join("0123456789abcdef");
        let mut lines = b"35 1 98:0 / /srv/caf\xe9 rw - ext4 /dev/sdb rw\n".to_vec();
        lines.extend(b"36 35 98:0 / /tmp/kwnt-work-1a2b3c4d/0123456789abcdef/www rw - fuse x rw\n");
        std::fs::write(&list, lines).unwrap();
        assert!(listed(&read_mounts(&list), &dir));
    }

    /// Where there is no list, a mount shows by its disk's number.
    #[cfg(unix)]
    #[test]
    fn nothing_on_another_disk_is_deleted() {
        let (_tmp, root) = temp();
        let path = after_a_turn(&root, "chat-a", "a");
        let home = disk(&root.metadata().unwrap());
        assert!(delete(&path, home + 1, &String::new).is_err());
        assert!(path.join("a").exists());
        delete(&path, home, &String::new).unwrap();
        assert!(!path.exists());
    }

    #[test]
    fn a_mount_is_told_by_its_place() {
        let dir = Path::new("/tmp/kwnt-work-1a2b3c4d/0123456789abcdef");
        let at = |place: &str| listed(&format!("31 34 0:7 / / rw - ext4 /dev/sda1 rw\n36 35 98:0 /site {place} rw shared:1 - fuse x rw\n"), dir);
        for inside in ["/tmp/kwnt-work-1a2b3c4d/0123456789abcdef", "/tmp/kwnt-work-1a2b3c4d/0123456789abcdef/a/b", "/private/tmp/kwnt-work-1a2b3c4d/0123456789abcdef/www"] {
            assert!(at(inside), "{inside}");
        }
        for beside in ["/tmp", "/tmp/kwnt-work-1a2b3c4d", "/tmp/kwnt-work-1a2b3c4d/0123456789abcdef.gone-1/www", "/tmp/kwnt-work-1a2b3c4d/fedcba9876543210/www"] {
            assert!(!at(beside), "{beside}");
        }
    }

    #[test]
    fn what_an_earlier_sweep_left_goes() {
        let (_tmp, root) = temp();
        let path = after_a_turn(&root, "chat-a", "a");
        let gone = root.join(format!("{}{GONE}1", short("chat-a", 8)));
        std::fs::rename(&path, &gone).unwrap();
        sweep(&root, SystemTime::now(), |_| false);
        assert!(!gone.exists());
    }

    #[cfg(unix)]
    #[test]
    fn a_link_is_never_followed_out_of_it() {
        use std::os::unix::fs::symlink;
        let (tmp, root) = temp();
        let theirs = tmp.path().join("wgr");
        let path = after_a_turn(&root, "chat-a", "a");
        symlink(&theirs, path.join("folder")).unwrap();
        symlink(theirs.join("render.png"), path.join("file")).unwrap();
        // A link where a chat's folder should be, and one that looks like a sweep's leftover
        let swapped = after_a_turn(&root, "chat-b", "a");
        std::fs::remove_dir_all(&swapped).unwrap();
        symlink(&theirs, &swapped).unwrap();
        symlink(&theirs, root.join(format!("{}{GONE}1", short("chat-b", 8)))).unwrap();
        assert!(WorkFolder::take(&root, "chat-b").is_err(), "a turn never works through a link");
        assert_eq!(sweep(&root, later(48), |_| false), 1);
        assert!(!path.exists());
        assert!(theirs.join("render.png").exists());
        // A root that is a link itself
        let other = tmp.path().join("kwnt-work-ffffffff");
        after_a_turn(&root, "chat-c", "a");
        symlink(&root, &other).unwrap();
        assert_eq!(sweep(&other, later(48), |_| false), 0);
        assert!(WorkFolder::take(&other, "chat-c").is_err());
    }

    #[cfg(unix)]
    #[test]
    fn a_link_a_bot_puts_in_the_chat_files_place_is_replaced() {
        let (tmp, root) = temp();
        after_a_turn(&root, "chat-a", "a");
        let theirs = tmp.path().join("wgr/render.png");
        for name in [format!("{}.chat", short("chat-a", 8)), format!("{}.chat.new", short("chat-a", 8))] {
            let _ = std::fs::remove_file(root.join(&name));
            std::os::unix::fs::symlink(&theirs, root.join(&name)).unwrap();
            after_a_turn(&root, "chat-a", "b");
            assert_eq!(std::fs::read_to_string(&theirs).unwrap(), "the person's or another program's", "{name}");
        }
    }

    /// Go's module cache is one: its folders can't be written to, so not emptied either.
    #[cfg(unix)]
    #[test]
    fn a_folder_with_read_only_parts_goes_too() {
        let (_tmp, root) = temp();
        let path = after_a_turn(&root, "chat-a", "a");
        std::fs::create_dir_all(path.join("mod/pkg")).unwrap();
        std::fs::write(path.join("mod/pkg/go.mod"), "x").unwrap();
        for dir in ["mod/pkg", "mod"] {
            crate::fsx::set_mode(&path.join(dir), 0o500).unwrap();
        }
        assert_eq!(sweep(&root, later(48), |_| false), 1);
        assert_eq!(std::fs::read_dir(&root).unwrap().count(), 0);
    }

    /// `chmod -R 600` leaves folders nobody can look into: they go as well.
    #[cfg(unix)]
    #[test]
    fn a_folder_with_a_part_nobody_may_enter_goes_too() {
        for mode in [0o000, 0o400, 0o600] {
            let (_tmp, root) = temp();
            let path = after_a_turn(&root, "chat-a", "a");
            std::fs::create_dir(path.join("shut")).unwrap();
            std::fs::write(path.join("shut/b"), "x").unwrap();
            crate::fsx::set_mode(&path.join("shut"), mode).unwrap();
            assert_eq!(sweep(&root, later(48), |_| false), 1, "{mode:o}");
            assert_eq!(std::fs::read_dir(&root).unwrap().count(), 0, "{mode:o}");
        }
    }
}
