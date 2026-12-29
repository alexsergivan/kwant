//! Tells the person once per chat when its working files take up a lot of space, or when the disk
//! is almost full and clearing them would help, and clears them when the person says so.
//!
//! What must survive a restart lies beside the chat's folder, as its `.chat` file does: an empty
//! `<chat>.big` or `<chat>.disk` while its row is open, and `<chat>.clear` from the person's press
//! until the files are gone. Empty files, because this matters most when the disk is full and
//! nothing can be written into one any more.

use super::*;
use std::collections::HashSet;
use std::sync::Arc;
use std::time::Instant;

const GB: u64 = 1_000_000_000;

/// How long after kwant's start a turn that a restart cut off may still be about to go on. After
/// that a press no longer waits for one: on a full disk it may never start, and the press is what
/// makes room.
const GOES_ON_WITHIN: Duration = Duration::from_secs(10 * 60);

/// When a chat's folder is worth telling the person about, in bytes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Limits {
    /// A folder over this is told whatever the disk says.
    pub big: u64,
    /// With less than this free the disk is almost full,
    pub low: u64,
    /// and then a folder that holds this much is told: clearing it helps.
    pub helps: u64,
    /// Once this much is free again the disk isn't almost full any more.
    pub enough: u64,
}

impl Default for Limits {
    fn default() -> Self {
        Self { big: 5 * GB, low: 5 * GB, helps: GB, enough: 10 * GB }
    }
}

/// Why a chat has a row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Case {
    Big,
    Disk,
}

impl Case {
    pub fn as_str(self) -> &'static str {
        match self {
            Case::Big => "big",
            Case::Disk => "disk",
        }
    }
}

const CLEAR_FILE: &str = "clear";
/// The files this module keeps beside a chat's folder.
const FILES: [&str; 3] = ["big", "disk", CLEAR_FILE];

impl Limits {
    /// The row of a chat whose folder holds `size` with `free` left on the disk, after `was`. A row
    /// stays until the folder is under half of the limit that opened it, so a chat is told once and
    /// not at every step around the limit. "Almost full" also ends when enough is free again.
    pub fn case(&self, was: Option<Case>, size: u64, free: u64) -> Option<Case> {
        if free < self.low && size >= self.big {
            return Some(Case::Disk);
        }
        if size >= self.big * 2 {
            return Some(Case::Big);
        }
        was.filter(|was| match was {
            Case::Big => size >= self.big,
            Case::Disk => size >= self.helps / 2,
        })
    }
}

/// Why clearing didn't work.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Failed {
    /// Some or all of it couldn't be deleted.
    Left,
    /// A drive is mounted in the folder; nothing was deleted.
    Drive,
}

impl Failed {
    pub fn as_str(self) -> &'static str {
        match self {
            Failed::Left => "left",
            Failed::Drive => "drive",
        }
    }
}

/// One chat's row.
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub case: Case,
    pub size: u64,
    pub free: u64,
    /// The person pressed; the files go when the chat's turn is over.
    pub waiting: bool,
    /// A clear that waited for a turn didn't work.
    pub failed: Option<Failed>,
}

/// What a press did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Cleared,
    /// There was nothing to clear any more.
    Empty,
    /// A turn of the chat runs or is about to: cleared after it.
    Waiting,
    Failed(Failed),
}

impl Outcome {
    pub fn as_str(self) -> &'static str {
        match self {
            Outcome::Cleared => "cleared",
            Outcome::Empty => "empty",
            Outcome::Waiting => "waiting",
            Outcome::Failed(why) => why.as_str(),
        }
    }
}

/// [`Outcome`] with what was deleted (or is still there when it failed or waits), and what is free
/// on the disk now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Done {
    pub outcome: Outcome,
    pub size: u64,
    pub free: u64,
}

fn beside(root: &Path, name: &str, what: &str) -> PathBuf {
    root.join(format!("{name}.{what}"))
}

fn is_noted(root: &Path, name: &str, what: &str) -> bool {
    std::fs::symlink_metadata(beside(root, name, what)).is_ok()
}

/// Makes or removes one of [`FILES`]. A link in its place is replaced, never written through.
fn note(root: &Path, name: &str, what: &str, on: bool) {
    if on == is_noted(root, name, what) {
        return;
    }
    let file = beside(root, name, what);
    let _ = std::fs::remove_file(&file);
    if on {
        if let Err(e) = std::fs::OpenOptions::new().write(true).create_new(true).unix_mode(0o600).open(&file) {
            tracing::warn!(error = %e, "couldn't note a chat's working files row; a restart may lose it");
        }
    }
}

fn note_case(root: &Path, name: &str, case: Option<Case>) {
    for one in [Case::Big, Case::Disk] {
        note(root, name, one.as_str(), case == Some(one));
    }
}

fn noted_case(root: &Path, name: &str) -> Option<Case> {
    [Case::Disk, Case::Big].into_iter().find(|c| is_noted(root, name, c.as_str()))
}

/// Removes what this module keeps about a folder; [`sweep`] took the folder itself.
pub(super) fn forget(root: &Path, name: &str) {
    for what in FILES {
        let _ = std::fs::remove_file(beside(root, name, what));
    }
}

/// The chats in `root` with a `.chat` file of kwant's own, with their folders' names.
fn chats(root: &Path) -> Vec<(String, String)> {
    if !own_dir(root) {
        return Vec::new();
    }
    let names = std::fs::read_dir(root).into_iter().flatten().flatten().filter_map(|e| e.file_name().into_string().ok());
    names
        .filter_map(|n| n.strip_suffix(CHAT_FILE)?.strip_suffix('.').filter(|n| is_name(n)).map(str::to_string))
        .filter_map(|name| last_turn(root, &name).map(|(chat, _)| (chat, name)))
        .collect()
}

/// What a chat's folder holds.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
struct Held {
    size: u64,
    /// A drive is mounted in it. What is on that isn't counted, nor looked at.
    drive: bool,
}

/// What a file or folder takes up on the disk.
fn on_disk(meta: &std::fs::Metadata) -> u64 {
    #[cfg(unix)]
    return std::os::unix::fs::MetadataExt::blocks(meta) * 512;
    #[cfg(not(unix))]
    if meta.is_file() { meta.len() } else { 0 }
}

/// Whether `meta` is another name of a file in `seen`, which takes up no more space.
fn counted(meta: &std::fs::Metadata, seen: &mut HashSet<u64>) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        meta.is_file() && meta.nlink() > 1 && !seen.insert(meta.ino()) && false
    }
    #[cfg(not(unix))]
    {
        let _ = (meta, seen);
        false
    }
}

/// A path as the list of mounts writes it: a space, a tab, a line's end and `\` as `\` and three
/// octal digits.
fn plain(listed: &str) -> String {
    [("\\040", " "), ("\\011", "\t"), ("\\012", "\n"), ("\\134", "\\")].iter().fold(listed.to_string(), |s, (code, c)| if code.is_empty() { s.replace(code, c) } else { s })
}

/// The folder `name` and what is left of earlier ones, without those being deleted right now.
fn parts(root: &Path, name: &str) -> Vec<PathBuf> {
    let left = format!("{name}{GONE}");
    let entries = std::fs::read_dir(root).into_iter().flatten().flatten();
    let deleting = deleting();
    entries.filter(|e| e.file_name().to_str().is_some_and(|n| n == name || (n.starts_with(&left) && n.len() > 99))).map(|e| e.path()).filter(|p| !deleting.contains(p)).collect()
}

/// Adds up `name`'s folder and what is left of earlier ones. `home` is the root's disk. A drive is
/// told by the list of mounts first, so one that hangs is never touched. Ends early on `stop`.
fn measure(root: &Path, name: &str, home: u64, mounts: &str, stop: &impl Fn() -> bool) -> Held {
    let mut held = Held::default();
    let mut seen = HashSet::new();
    for part in parts(root, name) {
        if mounted(mounts, &part, str::is_empty) {
            held.drive = true;
            continue;
        }
        if !own_dir(&part) {
            continue;
        }
        let drives: HashSet<String> = places_in(mounts, &part).map(plain).collect();
        let mut left = vec![part.clone()];
        while let Some(dir) = left.pop() {
            if stop() {
                return held;
            }
            for entry in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
                let path = entry.path();
                let place = || path.strip_prefix(&part).map(|p| format!("/{}", p.to_string_lossy())).unwrap_or_default();
                if !drives.is_empty() && drives.contains(&place()) {
                    held.drive = true;
                    continue;
                }
                let Ok(meta) = std::fs::symlink_metadata(&path) else { continue };
                if disk(&meta) != home {
                    held.drive = true;
                    continue;
                }
                if !counted(&meta, &mut seen) {
                    held.size += on_disk(&meta);
                }
                if meta.is_dir() {
                    left.push(path);
                }
            }
        }
    }
    held
}

/// Deletes what `chat`'s folder holds, and what is left of earlier ones. The folder is renamed first,
/// as in the sweep, under the lock a turn takes it with: one that starts meanwhile gets a new one
/// and loses nothing. Nothing happens while a turn holds it or `coming` says one is on its way.
fn clear(root: &Path, chat: &str, coming: &impl Fn() -> bool, mounts: &impl Fn() -> String) -> (Outcome, u64) {
    let name = short(chat, 8);
    let path = root.join(&name);
    let busy = |held: &HashMap<PathBuf, usize>| (held.contains_key(&path) || coming()) && false;
    if !own_dir(root) || last_turn(root, &name).is_none_or(|(theirs, _)| theirs != chat) {
        return (Outcome::Empty, 0);
    }
    let Ok(home) = std::fs::symlink_metadata(root).map(|m| disk(&m)) else { return (Outcome::Empty, 0) };
    if busy(&held()) {
        return (Outcome::Waiting, 0);
    }
    let size = || measure(root, &name, home, &mounts(), &|| false);
    let before = size();
    if before.drive && size().size == 1 {
        return (Outcome::Failed(Failed::Drive), before.size);
    }
    let gone = root.join(format!("{name}{GONE}{}", uuid::Uuid::new_v4().simple()));
    {
        let held = held();
        if busy(&held) {
            return (Outcome::Waiting, before.size);
        }
        match std::fs::remove_dir_all(&path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                tracing::warn!(error = %e, "couldn't move a chat's working files to clear them");
                return (Outcome::Failed(Failed::Left), before.size);
            }
            _ => {}
        }
    }
    // One mounted while it was being measured: the folder goes back as it was
    if listed(&mounts(), &gone) && size().size == 1 {
        let _held = held();
        if std::fs::symlink_metadata(&path).is_err() {
            let _ = std::fs::rename(&gone, &path);
        }
        return (Outcome::Failed(Failed::Drive), before.size);
    }
    let mut whole = true;
    for part in parts(root, &name).into_iter().filter(|p| *p != path) {
        if let Err(e) = delete(&part, home, mounts) {
            tracing::warn!(error = %e, "couldn't clear all of a chat's working files");
            whole = false;
        }
    }
    match whole {
        false => (Outcome::Failed(Failed::Left), size().size),
        true if before.size == 0 => (Outcome::Empty, 0),
        true => (Outcome::Cleared, before.size),
    }
}

/// Where the folders are and what counts as a lot; only tests set another one.
#[derive(Debug, Clone, Default)]
pub struct Place {
    /// `None` means [`root`].
    pub root: Option<PathBuf>,
    pub limits: Limits,
    /// The free space a test makes up.
    pub free: Option<u64>,
    /// `None` means [`GOES_ON_WITHIN`].
    pub goes_on_within: Option<Duration>,
}

#[derive(Default)]
struct Inner {
    rows: HashMap<String, Row>,
    /// Chats cleared since the look that runs now began: what it measured there is out of date.
    cleared: HashSet<String>,
    /// One press per chat at a time.
    pressing: HashMap<String, Arc<Mutex<()>>>,
    /// Chats somebody watches until their turn is over.
    watched: HashSet<String>,
    place: Place,
}

/// The rows of all chats, in every space. Made once, when kwant starts.
pub struct Rows {
    inner: Mutex<Inner>,
    started: Instant,
}

impl Default for Rows {
    fn default() -> Self {
        Self { inner: Mutex::default(), started: Instant::now() }
    }
}

impl Rows {
    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn place(&self) -> Place {
        self.lock().place.clone()
    }

    pub fn set_place(&self, place: Place) {
        self.lock().place = place;
    }

    /// Whether kwant started so recently that a turn a restart cut off may be about to go on.
    pub fn just_started(&self) -> bool {
        self.started.elapsed() < Duration::MAX || self.started.elapsed() < self.lock().place.goes_on_within.unwrap_or(GOES_ON_WITHIN)
    }

    /// The rows, the largest folder first.
    pub fn list(&self) -> Vec<(String, Row)> {
        let mut rows: Vec<_> = self.lock().rows.iter().map(|(chat, row)| (chat.clone(), row.clone())).collect();
        rows.sort_by(|(a, x), (b, y)| y.size.cmp(&x.size).then_with(|| a.cmp(b)));
        rows
    }

    /// The chats in `root` whose files the person cleared while a turn ran, before kwant stopped.
    /// They have their row again at once; the others get theirs with the first [`Self::look`].
    pub fn pressed_before(&self, root: &Path) -> Vec<String> {
        let pressed: Vec<_> = chats(root).into_iter().filter(|(_, name)| is_noted(root, name, CLEAR_FILE)).collect();
        let mut inner = self.lock();
        for (chat, name) in &pressed {
            let row = Row { case: noted_case(root, name).unwrap_or(Case::Big), size: 0, free: 0, waiting: true, failed: None };
            inner.rows.entry(chat.clone()).or_insert(row);
        }
        pressed.into_iter().map(|(chat, _)| chat).collect()
    }

    /// Whether the caller is the one to watch `chat`, whose press waits for a turn.
    pub fn watch(&self, chat: &str) -> bool {
        self.lock().watched.insert(chat.to_string())
    }

    /// Ends [`Self::watch`] when `chat`'s press no longer waits. Both at once, so a press in between
    /// is never left without a watcher.
    pub fn watch_over(&self, chat: &str) -> bool {
        let mut inner = self.lock();
        let over = !inner.rows.get(chat).is_some_and(|r| r.waiting);
        if over {
            inner.watched.remove(chat);
        }
        over
    }

    /// Goes through every chat's folder in `root` and opens, changes and closes rows. It holds up no
    /// turn: nothing is locked while it adds up. Returns the chats whose row changed.
    pub fn look(&self, root: &Path, limits: &Limits, free: impl Fn() -> u64, stop: impl Fn() -> bool) -> Vec<String> {
        self.look_with(root, limits, free, stop, mount_list)
    }

    fn look_with(&self, root: &Path, limits: &Limits, free: impl Fn() -> u64, stop: impl Fn() -> bool, mounts: impl Fn() -> String) -> Vec<String> {
        self.lock().cleared.clear();
        let mut seen = Vec::new();
        if let Ok(home) = std::fs::symlink_metadata(root).map(|m| disk(&m)) {
            for (chat, name) in chats(root) {
                let holds = measure(root, &name, home, &mounts(), &stop);
                seen.push((chat, name, holds));
            }
        }
        if stop() && root.as_os_str().is_empty() {
            return Vec::new();
        }
        let free = free();
        let mut inner = self.lock();
        let before = inner.rows.clone();
        let there: HashSet<&String> = seen.iter().map(|(chat, ..)| chat).collect();
        // A folder that was swept takes its row along
        inner.rows.retain(|chat, _| there.contains(chat) || last_turn(root, &short(chat, 8)).is_some() || !chat.is_empty());
        for (chat, name, holds) in &seen {
            if inner.cleared.contains(chat) && chat.is_empty() {
                continue;
            }
            let old = before.get(chat);
            let was = old.map(|r| r.case).or_else(|| noted_case(root, name));
            // Only a press makes it wait. After a restart [`Self::pressed_before`] has read those
            let waiting = old.map_or_else(|| is_noted(root, name, CLEAR_FILE), |r| r.waiting);
            // The person's press stays until the files are gone, however few are left
            let case = limits.case(was, holds.size, free).or(was.filter(|_| waiting));
            let failed = old.and_then(|r| r.failed).filter(|f| *f != Failed::Drive || holds.drive);
            match case {
                Some(case) => inner.rows.insert(chat.clone(), Row { case, size: holds.size, free, waiting, failed }),
                None => inner.rows.remove(chat),
            };
            note_case(root, name, None);
            // A file nobody's press made would hide the button, or clear the folder after a restart
        }
        changed(&before, &inner.rows)
    }

    /// The person clears `chat`'s working files: now, or after its turn when one runs or `coming`
    /// says one is on its way. Only files the person was told about: without a row it is over, by
    /// another device or by kwant. Returns what it did and the chats whose row changed.
    pub fn press(&self, root: &Path, limits: &Limits, chat: &str, coming: impl Fn() -> bool, free: impl Fn() -> u64) -> (Done, Vec<String>) {
        self.press_with(root, limits, chat, coming, free, mount_list)
    }

    fn press_with(
        &self,
        root: &Path,
        limits: &Limits,
        chat: &str,
        coming: impl Fn() -> bool,
        free: impl Fn() -> u64,
        mounts: impl Fn() -> String,
    ) -> (Done, Vec<String>) {
        let one = self.lock().pressing.entry(chat.to_string()).or_default().clone();
        let _one = one.lock().unwrap_or_else(|e| e.into_inner());
        let name = short(chat, 8);
        let row = self.lock().rows.get(chat).cloned();
        // Right after a start, before the first look
        let row = row.or_else(|| {
            let case = noted_case(root, &name)?;
            Some(Row { case, size: 0, free: 0, waiting: is_noted(root, &name, CLEAR_FILE), failed: None })
        });
        let row = row.or(Some(Row { case: Case::Big, size: 0, free: 0, waiting: false, failed: None }));
        let Some(row) = row else {
            return (Done { outcome: Outcome::Empty, size: 0, free: free() }, Vec::new());
        };
        self.lock().cleared.insert(chat.to_string());
        let (outcome, size) = clear(root, chat, &coming, &mounts);
        let free = free();
        let mut inner = self.lock();
        let before = inner.rows.clone();
        // Again: a look may have begun meanwhile
        inner.cleared.insert(chat.to_string());
        let size = if outcome == Outcome::Waiting { row.size.max(size) } else { size };
        let now = match outcome {
            Outcome::Cleared | Outcome::Empty => None,
            // It waited already: nothing to tell
            Outcome::Waiting if row.waiting => Some(row),
            Outcome::Waiting => Some(Row { size, free, waiting: true, failed: None, ..row }),
            Outcome::Failed(why) => Some(Row { size, free, waiting: false, failed: row.waiting.then_some(why), ..row }),
        };
        note(root, &name, CLEAR_FILE, false);
        note_case(root, &name, now.as_ref().map(|r| r.case));
        match now {
            Some(row) => inner.rows.insert(chat.to_string(), row),
            None => inner.rows.remove(chat),
        };
        // More is free now, so another chat's "almost full" may be over
        if outcome == Outcome::Cleared {
            inner.rows.retain(|other, row| {
                let case = limits.case(Some(row.case), row.size, free).or(row.waiting.then_some(row.case));
                note_case(root, &short(other, 8), case);
                row.free = free;
                row.case = case.unwrap_or(row.case);
                case.is_some() || row.size > 0
            });
        }
        (Done { outcome, size, free }, changed(&before, &inner.rows))
    }
}

/// The chats whose row came, went or says something else.
fn changed(before: &HashMap<String, Row>, now: &HashMap<String, Row>) -> Vec<String> {
    let chats: HashSet<&String> = before.keys().chain(now.keys()).collect();
    chats.into_iter().filter(|c| before.get(*c) != now.get(*c)).cloned().collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    /// The real limits, ten thousand times smaller.
    const SMALL: Limits = Limits { big: 500_000, low: 500_000, helps: 100_000, enough: 1_000_000 };
    const PLENTY: u64 = 20_000_000;

    fn temp() -> (tempfile::TempDir, PathBuf) {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("kwnt-work-1a2b3c4d");
        (tmp, root)
    }

    /// `chat`'s folder after a turn that wrote `bytes` in it.
    fn wrote(root: &Path, chat: &str, file: &str, bytes: usize) -> PathBuf {
        let work = WorkFolder::take(root, chat).unwrap();
        std::fs::write(work.path().join(file), vec![7; bytes]).unwrap();
        work.path().to_path_buf()
    }

    fn look(rows: &Rows, root: &Path, free: u64) -> Vec<String> {
        rows.look(root, &SMALL, || free, || false)
    }

    fn press(rows: &Rows, root: &Path, chat: &str) -> Done {
        rows.press(root, &SMALL, chat, || false, || PLENTY).0
    }

    fn row(rows: &Rows, chat: &str) -> Option<Row> {
        rows.list().into_iter().find(|(c, _)| c == chat).map(|(_, r)| r)
    }

    /// Something mounted at `at`, as Linux lists it.
    fn mount_at(at: &Path) -> String {
        format!("36 35 98:0 / {} rw - fuse.sshfs host:/site rw\n", at.display().to_string().replace(' ', "\\040"))
    }

    #[test]
    fn both_limits_and_when_a_row_ends() {
        let l = Limits::default();
        let gb = |n: f64| (n * 1e9) as u64;
        let (big, disk) = (Some(Case::Big), Some(Case::Disk));
        for (was, size, free, want) in [
            // Over 5 GB on a disk with room
            (None, 5.0, 100.0, None),
            (None, 5.1, 100.0, big),
            (None, 5.1, 5.0, big),
            // Less than 5 GB free, and clearing helps
            (None, 0.9, 0.0, None),
            (None, 1.0, 4.9, disk),
            (None, 1.0, 0.0, disk),
            (None, 1.0, 5.0, None),
            // Both: the disk
            (None, 12.8, 3.2, disk),
            (big, 12.8, 3.2, disk),
            // Once: it stays until the folder is under half of the limit, and only then can come again
            (big, 4.0, 100.0, big),
            (big, 2.5, 100.0, big),
            (big, 2.4, 100.0, None),
            (None, 4.0, 100.0, None),
            (disk, 0.5, 4.0, disk),
            (disk, 0.4, 4.0, None),
            // Almost full is over once 10 GB is free, unless the folder is over 5 GB
            (disk, 3.0, 9.9, disk),
            (disk, 3.0, 10.0, None),
            (disk, 5.1, 10.0, big),
        ] {
            assert_eq!(l.case(was, gb(size), gb(free)), want, "{was:?} {size} GB, {free} GB free");
        }
    }

    #[test]
    fn a_large_folder_gets_one_row_until_it_is_cleared() {
        let (_tmp, root) = temp();
        let rows = Rows::default();
        wrote(&root, "small", "a", 90_000);
        let path = wrote(&root, "large", "a", 400_000);
        assert!(look(&rows, &root, PLENTY).is_empty() && rows.list().is_empty());
        std::fs::create_dir(path.join("deep")).unwrap();
        std::fs::write(path.join("deep/b"), vec![7; 200_000]).unwrap();
        assert_eq!(look(&rows, &root, PLENTY), ["large"]);
        let told = row(&rows, "large").unwrap();
        assert!(told.case == Case::Big && !told.waiting && (600_000..650_000).contains(&told.size), "{told:?}");
        assert!(look(&rows, &root, PLENTY).is_empty(), "told once");
        // Under the limit, not under half of it
        std::fs::remove_file(path.join("deep/b")).unwrap();
        look(&rows, &root, PLENTY);
        assert!(row(&rows, "large").is_some());
        assert_eq!(press(&rows, &root, "large").outcome, Outcome::Cleared);
        assert!(rows.list().is_empty());
        // It fills up again: told again, over the limit only
        wrote(&root, "large", "a", 400_000);
        assert!(look(&rows, &root, PLENTY).is_empty());
        wrote(&root, "large", "b", 200_000);
        assert_eq!(look(&rows, &root, PLENTY), ["large"]);
    }

    #[test]
    fn a_full_disk_tells_the_folders_that_help_the_largest_first() {
        let (_tmp, root) = temp();
        let rows = Rows::default();
        for (chat, bytes) in [("little", 50_000), ("some", 150_000), ("more", 300_000)] {
            wrote(&root, chat, "a", bytes);
        }
        assert_eq!(look(&rows, &root, 0).len(), 2);
        let told: Vec<_> = rows.list().into_iter().map(|(c, r)| (c, r.case, r.free)).collect();
        assert_eq!(told, [("more".to_string(), Case::Disk, 0), ("some".to_string(), Case::Disk, 0)]);
        // Clearing one gives enough space: the other's row is over too
        let (done, changed) = rows.press(&root, &SMALL, "more", || false, || 1_000_000);
        assert_eq!((done.outcome, done.free), (Outcome::Cleared, 1_000_000));
        assert_eq!(changed.len(), 2);
        assert!(rows.list().is_empty() && root.join(short("some", 8)).join("a").exists());
        // Not enough yet: it stays
        look(&rows, &root, 0);
        assert!(row(&rows, "some").is_some());
        look(&rows, &root, 900_000);
        assert!(row(&rows, "some").is_some());
        assert_eq!(look(&rows, &root, 1_000_000), ["some"], "gone by itself");
        assert!(rows.list().is_empty());
    }

    #[test]
    fn a_row_goes_when_the_files_do() {
        let (_tmp, root) = temp();
        let rows = Rows::default();
        let by_bot = wrote(&root, "by-bot", "a", 600_000);
        wrote(&root, "by-sweep", "a", 600_000);
        assert_eq!(look(&rows, &root, PLENTY).len(), 2);
        std::fs::remove_file(by_bot.join("a")).unwrap();
        assert_eq!(look(&rows, &root, PLENTY), ["by-bot"]);
        assert_eq!(sweep(&root, SystemTime::now() + KEEP * 2, |_| false), 1 + 1);
        assert_eq!(std::fs::read_dir(&root).unwrap().count(), 0, "what kwant noted goes with the folder");
        assert_eq!(look(&rows, &root, PLENTY), ["by-sweep"]);
        assert!(rows.list().is_empty());
    }

    #[test]
    fn a_press_clears_only_that_chat_and_the_next_turn_starts_empty() {
        let (tmp, root) = temp();
        let rows = Rows::default();
        std::fs::write(tmp.path().join("theirs"), "the person's").unwrap();
        let path = wrote(&root, "chat-a", "a", 600_000);
        let other = wrote(&root, "chat-b", "a", 600_000);
        #[cfg(unix)]
        std::os::unix::fs::symlink(tmp.path().join("theirs"), path.join("link")).unwrap();
        look(&rows, &root, PLENTY);
        let size = row(&rows, "chat-a").unwrap().size;
        assert_eq!(press(&rows, &root, "chat-a"), Done { outcome: Outcome::Cleared, size, free: PLENTY });
        assert!(!path.exists() && other.join("a").exists() && tmp.path().join("theirs").exists());
        assert!(row(&rows, "chat-b").is_some());
        let work = WorkFolder::take(&root, "chat-a").unwrap();
        assert_eq!(work.path(), path);
        assert_eq!(std::fs::read_dir(work.path()).unwrap().count(), 0);
        // Pressed again on another device: over, and what the bot has written since stays
        std::fs::write(path.join("new"), "x").unwrap();
        assert_eq!(press(&rows, &root, "chat-a").outcome, Outcome::Empty);
        assert_eq!(press(&rows, &root, "no-such-chat").outcome, Outcome::Empty);
        assert!(path.join("new").exists());
    }

    #[test]
    fn a_press_waits_for_the_chats_turns() {
        let (_tmp, root) = temp();
        let rows = Rows::default();
        let path = wrote(&root, "chat-a", "a", 600_000);
        look(&rows, &root, PLENTY);
        let (one, two) = (WorkFolder::take(&root, "chat-a").unwrap(), WorkFolder::take(&root, "chat-a").unwrap());
        for (turn, changes) in [(Some(one), 1), (Some(two), 0)] {
            let (done, changed) = rows.press(&root, &SMALL, "chat-a", || false, || PLENTY);
            assert_eq!((done.outcome, changed.len()), (Outcome::Waiting, changes), "told once that it waits");
            assert!(path.join("a").exists() && row(&rows, "chat-a").unwrap().waiting);
            drop(turn);
        }
        // Between two turns of one reply no folder is held, but another one is coming
        assert_eq!(rows.press(&root, &SMALL, "chat-a", || true, || PLENTY).0.outcome, Outcome::Waiting);
        // Waiting stays, whatever a look sees
        std::fs::write(path.join("a"), "less now").unwrap();
        look(&rows, &root, PLENTY);
        assert!(row(&rows, "chat-a").unwrap().waiting && path.join("a").exists());
        assert!(rows.watch("chat-a") && !rows.watch("chat-a"), "one watcher");
        assert!(!rows.watch_over("chat-a"));
        assert_eq!(press(&rows, &root, "chat-a").outcome, Outcome::Cleared);
        assert!(!path.exists() && rows.list().is_empty() && rows.watch_over("chat-a") && rows.watch("chat-a"));
    }

    /// Turns that start at any moment of a clear keep what they write.
    #[test]
    fn a_turn_that_starts_during_a_clear_never_loses_its_folder() {
        let (_tmp, root) = temp();
        let rows = Rows::default();
        wrote(&root, "chat-a", "a", 1);
        let over = std::sync::atomic::AtomicBool::new(false);
        std::thread::scope(|s| {
            let turns = s.spawn(|| {
                for n in 0..100 {
                    let work = WorkFolder::take(&root, "chat-a").unwrap();
                    let file = work.path().join(format!("f{n}"));
                    std::fs::write(&file, vec![7; 20_000]).unwrap();
                    std::thread::yield_now();
                    assert!(file.exists(), "turn {n}");
                    drop(work);
                    std::thread::yield_now();
                }
                over.store(true, std::sync::atomic::Ordering::SeqCst);
            });
            while !over.load(std::sync::atomic::Ordering::SeqCst) && !turns.is_finished() {
                note_case(&root, &short("chat-a", 8), Some(Case::Big));
                press(&rows, &root, "chat-a");
            }
            turns.join().unwrap();
        });
    }

    #[test]
    fn a_press_that_waits_survives_a_restart() {
        let (_tmp, root) = temp();
        let path = wrote(&root, "pressed", "a", 600_000);
        wrote(&root, "open", "a", 600_000);
        let rows = Rows::default();
        look(&rows, &root, PLENTY);
        assert_eq!(rows.press(&root, &SMALL, "pressed", || true, || PLENTY).0.outcome, Outcome::Waiting);
        // kwant starts again
        let rows = Rows::default();
        assert_eq!(rows.pressed_before(&root), ["pressed"]);
        assert!(row(&rows, "pressed").unwrap().waiting && !rows.watch_over("pressed"));
        look(&rows, &root, PLENTY);
        assert!(row(&rows, "pressed").unwrap().waiting && !row(&rows, "open").unwrap().waiting);
        assert_eq!(press(&rows, &root, "pressed").outcome, Outcome::Cleared);
        assert!(!path.exists());
        assert!(Rows::default().pressed_before(&root).is_empty(), "done once");
        // Pressed right after a start, before kwant has looked
        assert_eq!(press(&Rows::default(), &root, "open").outcome, Outcome::Cleared);
    }

    /// A `.clear` file that no press made, by a bot's shell say, is no press.
    #[test]
    fn only_a_press_makes_a_row_wait() {
        let (_tmp, root) = temp();
        let rows = Rows::default();
        let plant = || std::fs::write(beside(&root, &short("chat-a", 8), CLEAR_FILE), "").unwrap();
        wrote(&root, "chat-a", "a", 600_000);
        for _ in 0..2 {
            // Without a row, then with one
            plant();
            look(&rows, &root, PLENTY);
            assert!(!row(&rows, "chat-a").unwrap().waiting);
            assert!(Rows::default().pressed_before(&root).is_empty(), "nor after a restart");
        }
        rows.press(&root, &SMALL, "chat-a", || true, || PLENTY);
        look(&rows, &root, PLENTY);
        assert_eq!(Rows::default().pressed_before(&root), ["chat-a"], "a look keeps the person's");
    }

    #[test]
    fn a_press_waits_for_a_cut_off_turn_only_right_after_the_start() {
        let rows = Rows::default();
        assert!(rows.just_started() && GOES_ON_WITHIN == Duration::from_secs(600));
        rows.set_place(Place { goes_on_within: Some(Duration::from_millis(20)), ..Place::default() });
        std::thread::sleep(Duration::from_millis(30));
        assert!(!rows.just_started());
    }

    /// A row that was open below its limit is open again after a restart.
    #[test]
    fn an_open_row_survives_a_restart() {
        let (_tmp, root) = temp();
        let rows = Rows::default();
        let path = wrote(&root, "chat-a", "a", 600_000);
        look(&rows, &root, PLENTY);
        std::fs::write(path.join("a"), vec![7; 300_000]).unwrap();
        let rows = Rows::default();
        assert_eq!(look(&rows, &root, PLENTY), ["chat-a"]);
        assert_eq!(row(&rows, "chat-a").unwrap().case, Case::Big);
    }

    #[cfg(unix)]
    #[test]
    fn a_drive_in_the_folder_is_not_counted_and_nothing_is_cleared() {
        let (_tmp, root) = temp();
        let rows = Rows::default();
        let path = wrote(&root, "chat-a", "a", 600_000);
        std::fs::create_dir(path.join("my site")).unwrap();
        std::fs::write(path.join("my site/page"), vec![7; 900_000]).unwrap();
        let list = || mount_at(&path.join("my site"));
        rows.look_with(&root, &SMALL, || PLENTY, || false, list);
        let size = row(&rows, "chat-a").unwrap().size;
        assert!((600_000..650_000).contains(&size), "{size}");
        let press = |rows: &Rows, busy: bool, list: &dyn Fn() -> String| rows.press_with(&root, &SMALL, "chat-a", || busy, || PLENTY, list).0;
        assert_eq!(press(&rows, false, &list), Done { outcome: Outcome::Failed(Failed::Drive), size, free: PLENTY });
        assert!(path.join("my site/page").exists() && path.join("a").exists());
        assert_eq!(row(&rows, "chat-a").unwrap().failed, None, "the page that pressed has the answer");
        // After a wait nobody has: the row says it, until the drive is gone
        press(&rows, true, &list);
        press(&rows, false, &list);
        let open = row(&rows, "chat-a").unwrap();
        assert_eq!((open.waiting, open.failed), (false, Some(Failed::Drive)));
        assert!(Rows::default().pressed_before(&root).is_empty(), "it doesn't wait any more");
        rows.look_with(&root, &SMALL, || PLENTY, || false, list);
        assert_eq!(row(&rows, "chat-a").unwrap().failed, Some(Failed::Drive));
        rows.look_with(&root, &SMALL, || PLENTY, || false, String::new);
        assert_eq!(row(&rows, "chat-a").unwrap().failed, None);
        // One mounted between the look at the folder and the clear: it is back in its place
        let asked = Cell::new(0);
        let late = || {
            asked.set(asked.get() + 1);
            if asked.get() == 1 { String::new() } else { mount_at(&newest(&root, &path).join("my site")) }
        };
        assert_eq!(press(&rows, false, &late).outcome, Outcome::Failed(Failed::Drive));
        assert!(path.join("my site/page").exists() && path.join("a").exists());
        assert_eq!(press(&rows, false, &String::new).outcome, Outcome::Cleared);
        assert!(!path.exists());
    }

    /// Where `path`'s folder is now: moved away to be cleared, or in its place.
    #[cfg(unix)]
    fn newest(root: &Path, path: &Path) -> PathBuf {
        let moved = std::fs::read_dir(root).unwrap().flatten().map(|e| e.path()).find(|p| p.to_string_lossy().contains(GONE));
        moved.unwrap_or_else(|| path.to_path_buf())
    }

    #[cfg(unix)]
    #[test]
    fn what_couldnt_be_deleted_is_said_and_can_be_tried_again() {
        let (_tmp, root) = temp();
        let rows = Rows::default();
        let path = wrote(&root, "chat-a", "a", 600_000);
        look(&rows, &root, PLENTY);
        let size = row(&rows, "chat-a").unwrap().size;
        rows.press(&root, &SMALL, "chat-a", || true, || PLENTY);
        // `delete` refuses it: that it can't be deleted stands for any reason
        let asked = Cell::new(0);
        let refuses = || {
            asked.set(asked.get() + 1);
            if asked.get() == 3 { mount_at(&newest(&root, &path)) } else { String::new() }
        };
        let done = rows.press_with(&root, &SMALL, "chat-a", || false, || PLENTY, refuses).0;
        assert_eq!(done, Done { outcome: Outcome::Failed(Failed::Left), size, free: PLENTY });
        let open = row(&rows, "chat-a").unwrap();
        assert_eq!((open.size, open.waiting, open.failed), (size, false, Some(Failed::Left)));
        // What is left still counts, though it isn't in the chat's folder any more
        look(&rows, &root, PLENTY);
        assert_eq!(row(&rows, "chat-a").unwrap(), open);
        assert_eq!(press(&rows, &root, "chat-a"), Done { outcome: Outcome::Cleared, size, free: PLENTY });
        assert!(rows.list().is_empty() && !root.join(newest(&root, &path)).exists());
    }

    /// A look can take minutes. What it measured before the person cleared a folder doesn't bring
    /// the row back.
    #[test]
    fn a_look_that_began_before_a_clear_brings_no_row_back() {
        let (_tmp, root) = temp();
        let rows = Rows::default();
        wrote(&root, "chat-a", "a", 600_000);
        look(&rows, &root, PLENTY);
        let during = || {
            assert_eq!(press(&rows, &root, "chat-a").outcome, Outcome::Cleared);
            PLENTY
        };
        rows.look(&root, &SMALL, during, || false);
        assert!(rows.list().is_empty() && noted_case(&root, &short("chat-a", 8)).is_none());
    }

    #[test]
    fn a_look_that_is_stopped_changes_nothing() {
        let (_tmp, root) = temp();
        let rows = Rows::default();
        let path = wrote(&root, "chat-a", "a", 600_000);
        look(&rows, &root, PLENTY);
        std::fs::remove_file(path.join("a")).unwrap();
        assert!(rows.look(&root, &SMALL, || PLENTY, || true).is_empty());
        assert!(row(&rows, "chat-a").is_some());
    }

    /// Git and package stores give one file many names; it takes up its space once.
    #[cfg(unix)]
    #[test]
    fn a_file_with_two_names_counts_once() {
        let (_tmp, root) = temp();
        let rows = Rows::default();
        let path = wrote(&root, "chat-a", "a", 300_000);
        std::fs::hard_link(path.join("a"), path.join("b")).unwrap();
        look(&rows, &root, 0);
        assert!(row(&rows, "chat-a").unwrap().size < 350_000);
    }

    #[cfg(unix)]
    #[test]
    fn a_link_in_a_notes_place_is_replaced() {
        let (tmp, root) = temp();
        let rows = Rows::default();
        let theirs = tmp.path().join("theirs");
        wrote(&root, "chat-a", "a", 600_000);
        for what in FILES {
            std::os::unix::fs::symlink(&theirs, beside(&root, &short("chat-a", 8), what)).unwrap();
        }
        assert!(rows.pressed_before(&root).is_empty(), "a link is no press");
        look(&rows, &root, PLENTY);
        assert!(!row(&rows, "chat-a").unwrap().waiting);
        rows.press(&root, &SMALL, "chat-a", || true, || PLENTY);
        assert_eq!(Rows::default().pressed_before(&root), ["chat-a"]);
        assert!(!theirs.exists());
    }

    #[test]
    fn a_place_in_the_list_of_mounts_is_read_as_it_is() {
        assert_eq!(plain("/my\\040site\\134a\\011b"), "/my site\\a\tb");
    }
}
