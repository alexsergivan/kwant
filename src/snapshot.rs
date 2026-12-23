//! kwant Cloud O1: `kwnt snapshot` and `kwnt restore`, one plain tar with everything kwant keeps.
//!
//! The file: an uncompressed tar whose first entry, [`MANIFEST`], says what it is (format, kwant
//! version, time, rows per table), then `kwnt.db`, then every other file of the data folder by
//! name. `kwnt.db` is SQLite's online backup of the live database, so a snapshot works while kwant
//! runs: it is whole as of one moment, and the files are read after it. The live `kwnt.db-wal` and
//! `kwnt.db-shm` belong to the live file only and stay out. Links are stored as links, never
//! followed; sockets, pipes and devices are skipped.
//!
//! The backup copies the database page for page. `VACUUM INTO` (db::spaces) may number the rows of
//! a table without an INTEGER PRIMARY KEY again, and chat search (`messages_fts`) finds messages by
//! that number.
//!
//! A restore reads a file that may come from anywhere: every path must stay inside the folder,
//! nothing is ever overwritten, links are made after all files (so no file is written through one),
//! and a refusal removes what it wrote.
//!
//! With a passphrase the whole tar is locked ([`lock`]); a restore notices that by itself. The app's
//! "Export everything" (`server::export_everything`) writes the same file through [`Source`].

use crate::fsx::{self, UnixMode};
use libsqlite3_sys as ffi;
use serde::{Deserialize, Serialize};
use sqlx::{sqlite::SqliteConnectOptions, ConnectOptions, Connection, SqliteConnection};
use std::{
    cell::Cell,
    collections::{BTreeMap, BTreeSet},
    ffi::{CStr, OsStr, OsString},
    fs::{self, File, OpenOptions},
    io::{self, BufReader, BufWriter, IsTerminal, Read, Seek, SeekFrom, Write},
    path::{Component, Path, PathBuf},
    rc::Rc,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use tar::{Archive, Builder, EntryType, Header};

mod lock;
pub use lock::{ask_new, ask_to_open, Passphrase};

/// The first entry of every snapshot.
pub const MANIFEST: &str = "kwant-export.json";
pub const FORMAT: &str = "kwant-snapshot";
pub const FORMAT_VERSION: u64 = 1;
const VERSION: &str = env!("CARGO_PKG_VERSION");
const DB: &str = "kwnt.db";
/// Files that only make sense next to the live database they belong to.
const DB_LIVE: [&str; 3] = ["kwnt.db-wal", "kwnt.db-shm", "kwnt.db-journal"];
/// The database's name until a restore is complete, so a `kwnt.db` is always a whole one.
const DB_RESTORING: &str = ".kwnt-restoring.db";
/// Made by the filesystem at the top of a volume; only root can read it and it is never kwant's.
const LOST_FOUND: &str = "lost+found";
/// How the folder of a [`DbCopy`] starts.
pub(crate) const COPY: &str = ".kwnt-snapshot-";
/// A copy's folder this old was left behind by a kwant that was killed.
const COPY_LEFT_BEHIND: Duration = Duration::from_secs(24 * 60 * 60);
/// Room that must be left once the database is copied into the data folder, so kwant itself can go
/// on writing.
pub const ROOM_TO_SPARE: u64 = 256 * 1024 * 1024;
/// Why there is no copy when that room is missing ([`has_room`]).
pub(crate) const NO_ROOM: &str = "Not enough free disk space to export: kwant needs room for a copy of its database.";
const MAX_MANIFEST_BYTES: u64 = 1024 * 1024;
/// How long a snapshot waits for a moment when the database isn't locked.
const BACKUP_WAIT: Duration = Duration::from_secs(30);
const BLOCK: u64 = 512;

#[derive(Debug, Serialize, Deserialize)]
struct Manifest {
    format: String,
    format_version: u64,
    kwant_version: String,
    created_at: String,
    database: DatabaseNote,
    counts: Counts,
}

#[derive(Debug, Serialize, Deserialize)]
struct DatabaseNote {
    bytes: u64,
    /// Tables, indexes, triggers and views.
    objects: i64,
}

#[derive(Debug, Serialize, Deserialize)]
struct Counts {
    /// Rows per table, without SQLite's own tables and the ones behind a search index.
    tables: BTreeMap<String, i64>,
}

// ---- snapshot ----

/// `kwnt snapshot --out <file|->`, locked when there is a passphrase. Returns the number of things
/// in the database's schema, which the last line on stderr repeats.
pub async fn snapshot(data_dir: &Path, out: &str, passphrase: Option<Passphrase>) -> Result<i64, String> {
    let dir = open_dir(data_dir)?;
    if out == "-" && io::stdout().is_terminal() {
        return Err("a snapshot isn't text; send it to a file or another program, not the terminal".into());
    }
    let target = if out == "-" { None } else { Some(OutFile::new(&dir, Path::new(out))?) };
    let mut source = match &target {
        // The copy of the database isn't locked, and stays behind when this is killed. So it never
        // goes where the locked file goes, which may be a USB stick
        _ if passphrase.is_some() => {
            if !has_room(&dir, crate::pocket::wall::free_bytes(&dir)) {
                return Err(NO_ROOM.into());
            }
            Source::take_here(&dir).await?
        }
        Some(t) => Source::take(&dir, &t.folder).await?,
        None => {
            let temp = fs::canonicalize(std::env::temp_dir()).map_err(|e| format!("can't use the temp folder: {e}"))?;
            Source::take(&dir, &temp).await?
        }
    };
    let objects = source.copy.note.database.objects;
    let passphrase = passphrase.as_ref();
    match target {
        None => source.write(passphrase, Box::new(io::stdout().lock()))?,
        Some(t) => {
            source.skip.insert(t.path.clone());
            source.skip.insert(t.partial.clone());
            let file = t.create()?;
            let done = file
                .try_clone()
                .map_err(|e| format!("can't write {}: {e}", t.partial.display()))
                .and_then(|f| source.write(passphrase, Box::new(f)))
                .and_then(|()| file.sync_all().map_err(|e| format!("can't write {}: {e}", t.partial.display())));
            // Closed first: Windows can't rename or remove an open file
            drop(file);
            let done = done.and_then(|()| fs::rename(&t.partial, &t.path).map_err(|e| format!("can't write {}: {e}", t.path.display())));
            if done.is_err() {
                let _ = fs::remove_file(&t.partial);
            }
            done?;
        }
    }
    Ok(objects)
}

fn open_dir(data_dir: &Path) -> Result<PathBuf, String> {
    let dir = fs::canonicalize(data_dir).map_err(|e| format!("can't open {}: {e}", data_dir.display()))?;
    if !dir.join(DB).is_file() {
        return Err(format!("no kwant database at {}", dir.join(DB).display()));
    }
    Ok(dir)
}

/// A snapshot about to be written: the database as it was at one moment, and which files to leave
/// out. The copy of the database goes away with this value.
pub struct Source {
    dir: PathBuf,
    skip: BTreeSet<PathBuf>,
    copy: DbCopy,
}

impl Source {
    /// Copies the database into a folder of its own in `near`.
    async fn take(dir: &Path, near: &Path) -> Result<Self, String> {
        let copy = DbCopy::make(&dir.join(DB), near).await?;
        let mut skip = left_out(dir);
        skip.insert(copy.folder.clone());
        Ok(Self { dir: dir.to_path_buf(), skip, copy })
    }

    /// For a running kwant's own export and every locked snapshot. The copy is made in the data
    /// folder, which holds the same database already. The temp folder of a small server is often in
    /// memory, which a whole database would fill.
    pub async fn take_here(data_dir: &Path) -> Result<Self, String> {
        let dir = open_dir(data_dir)?;
        for old in copies_in(&dir) {
            let age = fs::symlink_metadata(&old).and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok());
            if age.is_some_and(|a| a > COPY_LEFT_BEHIND) {
                let _ = fs::remove_dir_all(&old);
            }
        }
        Self::take(&dir, &dir).await
    }

    /// Writes the whole snapshot. After an error what reached `out` never reads as a whole one.
    pub fn write(self, passphrase: Option<&Passphrase>, out: Box<dyn Write>) -> Result<(), String> {
        let cant = |e: io::Error| format!("can't write the snapshot: {e}");
        let out = match passphrase {
            None => Out::Open(out),
            Some(p) => Out::Locked(Box::new(lock::lock(out, p).map_err(cant)?)),
        };
        write_tar(&self.dir, &self.skip, self.copy, out)
    }
}

/// What no snapshot takes from the folder as it is: the live database and copies of it.
fn left_out(dir: &Path) -> BTreeSet<PathBuf> {
    let mut skip: BTreeSet<PathBuf> = DB_LIVE.iter().map(|n| dir.join(n)).collect();
    skip.extend([DB, DB_RESTORING, LOST_FOUND].map(|n| dir.join(n)));
    skip.extend(copies_in(dir));
    skip
}

/// Opens every file and folder a snapshot would read, and says which one can't be read. For an
/// answer before the first byte of a download is sent.
pub fn check_readable(data_dir: &Path) -> Result<(), Stopped> {
    // Without a data folder the snapshot itself says what is wrong
    let Ok(dir) = open_dir(data_dir) else { return Ok(()) };
    let skip = left_out(&dir);
    let mut walk = Walk { dir: &dir, skip: &skip, tar: None };
    walk.folder(Path::new(""))
}

/// Whether the data folder's disk, with `free` bytes left, takes a copy of the database and still has
/// [`ROOM_TO_SPARE`]. Yes when the free space isn't known.
pub(crate) fn has_room(data_dir: &Path, free: Option<u64>) -> bool {
    // What is still in the log ends up in the copy
    let copy: u64 = [DB, DB_LIVE[0]].iter().filter_map(|n| fs::metadata(data_dir.join(n)).ok()).map(|m| m.len()).sum();
    free.is_none_or(|free| free >= copy.saturating_add(ROOM_TO_SPARE))
}

/// For the start of a kwant, before it can export anything: removes every copy in the data folder,
/// however new. They were left by a kwant or a `kwnt snapshot` that was stopped. One that a `kwnt
/// snapshot` is making right now goes too: that one ends with an error, never with a bad file.
pub(crate) fn remove_left_behind(data_dir: &Path) {
    for old in copies_in(data_dir) {
        match fs::remove_dir_all(&old) {
            Ok(()) => tracing::info!(folder = %old.display(), "removed a database copy that a stopped export left"),
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => tracing::warn!(folder = %old.display(), error = %e, "a stopped export left this copy of the database, and it can't be removed"),
        }
    }
}

/// The folders of database copies in `dir`: one being written, or one a killed kwant left.
fn copies_in(dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(dir) else { return Vec::new() };
    entries.flatten().filter(|e| e.file_name().to_string_lossy().starts_with(COPY)).map(|e| e.path()).collect()
}

/// Where `--out <file>` goes: written as `<file>.partial`, renamed once it is whole.
struct OutFile {
    folder: PathBuf,
    path: PathBuf,
    partial: PathBuf,
}

impl OutFile {
    fn new(data_dir: &Path, out: &Path) -> Result<Self, String> {
        let name = out.file_name().ok_or_else(|| format!("{} isn't a file name", out.display()))?;
        let parent = out.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
        let folder = fs::canonicalize(parent).map_err(|e| format!("can't open {}: {e}", parent.display()))?;
        let path = folder.join(name);
        if path.is_dir() {
            return Err(format!("{} is a folder; name a file in it", path.display()));
        }
        // `--out ~/.kwnt/kwnt.db` would replace the very database it copies
        if path.starts_with(data_dir) && path.exists() && !is_snapshot(&path) {
            return Err(format!("{} is one of kwant's own files; pick another name", path.display()));
        }
        let mut partial = name.to_os_string();
        partial.push(".partial");
        Ok(Self { partial: folder.join(partial), folder, path })
    }

    /// Owner-only: it holds the saved passwords and the key that opens them.
    fn create(&self) -> Result<File, String> {
        // Left by a snapshot that was cut off
        let _ = fs::remove_file(&self.partial);
        create_new(&self.partial).map_err(|e| format!("can't write {}: {e}", self.partial.display()))
    }
}

fn is_snapshot(path: &Path) -> bool {
    let mut name = vec![0; MANIFEST.len()];
    let open = File::open(path).and_then(|mut f| f.read_exact(&mut name)).is_ok() && name == MANIFEST.as_bytes();
    open || lock::starts_locked(path)
}

fn create_new(path: &Path) -> io::Result<File> {
    OpenOptions::new().write(true).create_new(true).unix_mode(0o600).open(path)
}

/// The consistent copy of the live database, in an owner-only folder of its own that goes away
/// with this value.
struct DbCopy {
    folder: PathBuf,
    /// `None` once taken, so the file is closed before its folder is removed.
    file: Option<File>,
    note: Manifest,
}

impl Drop for DbCopy {
    fn drop(&mut self) {
        self.file = None;
        let _ = fs::remove_dir_all(&self.folder);
    }
}

impl DbCopy {
    async fn make(live: &Path, near: &Path) -> Result<Self, String> {
        let folder = near.join(format!("{COPY}{}", uuid::Uuid::new_v4()));
        fs::DirBuilder::new().unix_mode(0o700).create(&folder).map_err(|e| format!("can't write in {}: {e}", near.display()))?;
        let created_at = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
        // From here on the folder is removed whatever happens
        let mut copy = DbCopy {
            folder,
            file: None,
            note: Manifest {
                format: FORMAT.into(),
                format_version: FORMAT_VERSION,
                kwant_version: VERSION.into(),
                created_at,
                database: DatabaseNote { bytes: 0, objects: 0 },
                counts: Counts { tables: BTreeMap::new() },
            },
        };
        let path = copy.folder.join(DB);
        back_up(live, &path).await?;
        let (objects, tables) = inspect(&path).await?;
        let file = File::open(&path).map_err(|e| format!("can't read the database copy: {e}"))?;
        copy.note.database = DatabaseNote { bytes: file.metadata().map_err(|e| e.to_string())?.len(), objects };
        copy.note.counts = Counts { tables };
        copy.file = Some(file);
        // Unix reads on from the open file, so a snapshot that is killed leaves no copy behind
        #[cfg(unix)]
        let _ = fs::remove_dir_all(&copy.folder);
        Ok(copy)
    }
}

/// SQLite's online backup of `live` into the new file `copy`, in one step: one read of the
/// database as it is at that moment. With WAL that doesn't hold up kwant's writes.
async fn back_up(live: &Path, copy: &Path) -> Result<(), String> {
    // Made here, so it is owner-only from its first byte
    create_new(copy).map_err(|e| format!("can't write the database copy: {e}"))?;
    let mut from = SqliteConnectOptions::new()
        .filename(live)
        .read_only(true)
        .connect()
        .await
        .map_err(|e| format!("can't open {}: {e}", live.display()))?;
    let mut to = SqliteConnectOptions::new().filename(copy).connect().await.map_err(|e| format!("can't write the database copy: {e}"))?;
    let done = {
        let mut from = from.lock_handle().await.map_err(|e| e.to_string())?;
        let mut to = to.lock_handle().await.map_err(|e| e.to_string())?;
        back_up_handles(from.as_raw_handle().as_ptr(), to.as_raw_handle().as_ptr())
    };
    to.close().await.map_err(|e| format!("can't write the database copy: {e}"))?;
    let _ = from.close().await;
    done
}

fn back_up_handles(from: *mut ffi::sqlite3, to: *mut ffi::sqlite3) -> Result<(), String> {
    // SAFETY: both connections are open, different, and locked by the caller for the whole call,
    // so nothing else uses them; the backup object is finished before this returns
    unsafe {
        let backup = ffi::sqlite3_backup_init(to, c"main".as_ptr(), from, c"main".as_ptr());
        if backup.is_null() {
            return Err(format!("can't copy the database: {}", CStr::from_ptr(ffi::sqlite3_errmsg(to)).to_string_lossy()));
        }
        let end = Instant::now() + BACKUP_WAIT;
        let step = loop {
            let step = ffi::sqlite3_backup_step(backup, -1);
            let locked = matches!(step & 0xff, ffi::SQLITE_BUSY | ffi::SQLITE_LOCKED);
            if !locked || Instant::now() > end {
                break step;
            }
            std::thread::sleep(Duration::from_millis(50));
        };
        let finish = ffi::sqlite3_backup_finish(backup);
        if step != ffi::SQLITE_DONE || finish != ffi::SQLITE_OK {
            let code = if finish == ffi::SQLITE_OK { step } else { finish };
            return Err(format!("can't copy the database: {}", CStr::from_ptr(ffi::sqlite3_errstr(code)).to_string_lossy()));
        }
    }
    Ok(())
}

/// Opens a database nobody else uses, leaving no files next to it.
async fn open_still(path: &Path) -> Result<SqliteConnection, sqlx::Error> {
    SqliteConnectOptions::new().filename(path).read_only(true).immutable(true).connect().await
}

/// `PRAGMA integrity_check` and what the database holds: the size of its schema and the rows of
/// each table. An error when it is damaged or empty.
async fn inspect(path: &Path) -> Result<(i64, BTreeMap<String, i64>), String> {
    let damaged = |e: sqlx::Error| format!("the database is damaged: {e}");
    let mut db = open_still(path).await.map_err(damaged)?;
    let found = inspect_open(&mut db).await.map_err(damaged);
    let _ = db.close().await;
    let (check, objects, tables) = found?;
    if check != "ok" {
        return Err(format!("the database is damaged: {check}"));
    }
    if objects == 0 {
        return Err("the database is empty".into());
    }
    Ok((objects, tables))
}

async fn inspect_open(db: &mut SqliteConnection) -> Result<(String, i64, BTreeMap<String, i64>), sqlx::Error> {
    let check: String = sqlx::query_scalar("PRAGMA integrity_check(1)").fetch_one(&mut *db).await?;
    if check != "ok" {
        return Ok((check, 0, BTreeMap::new()));
    }
    let objects = sqlx::query_scalar("SELECT COUNT(*) FROM sqlite_master").fetch_one(&mut *db).await?;
    // 'shadow' and 'virtual' are a search index and the tables behind it
    let names: Vec<String> =
        sqlx::query_scalar(r"SELECT name FROM pragma_table_list WHERE schema = 'main' AND type = 'table' AND name NOT LIKE 'sqlite\_%' ESCAPE '\'")
            .fetch_all(&mut *db)
            .await?;
    let mut tables = BTreeMap::new();
    for name in names {
        let rows = sqlx::query_scalar(&format!("SELECT COUNT(*) FROM \"{}\"", name.replace('"', "\"\""))).fetch_one(&mut *db).await?;
        tables.insert(name, rows);
    }
    Ok((check, objects, tables))
}

/// Where the tar goes: as it is, or through the lock.
enum Out {
    Open(Box<dyn Write>),
    Locked(Box<age::stream::StreamWriter<Box<dyn Write>>>),
}

impl Out {
    /// Only a locked file that got here has its last piece, so only then does it open.
    fn finish(self) -> io::Result<()> {
        match self {
            Out::Open(mut out) => out.flush(),
            Out::Locked(out) => out.finish()?.flush(),
        }
    }
}

impl Write for Out {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        match self {
            Out::Open(out) => out.write(buf),
            Out::Locked(out) => out.write(buf),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        match self {
            Out::Open(out) => out.flush(),
            Out::Locked(out) => out.flush(),
        }
    }
}

/// The tar's way out. Closed when something fails: `tar::Builder` writes the end of the archive
/// when it is dropped, which would make a half-written snapshot look whole.
struct Gate {
    out: BufWriter<Out>,
    open: Rc<Cell<bool>>,
}

impl Write for Gate {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if !self.open.get() {
            return Err(io::Error::other("the snapshot failed"));
        }
        self.out.write(buf).map_err(|e| io::Error::new(e.kind(), format!("can't write the snapshot: {e}")))
    }

    fn flush(&mut self) -> io::Result<()> {
        self.out.flush().map_err(|e| io::Error::new(e.kind(), format!("can't write the snapshot: {e}")))
    }
}

fn write_tar(dir: &Path, skip: &BTreeSet<PathBuf>, mut copy: DbCopy, out: Out) -> Result<(), String> {
    let open = Rc::new(Cell::new(true));
    let mut tar = Builder::new(Gate { out: BufWriter::with_capacity(256 * 1024, out), open: open.clone() });
    if let Err(e) = write_entries(&mut tar, dir, skip, &mut copy) {
        // Before the builder is dropped
        open.set(false);
        return Err(e);
    }
    let gate = tar.into_inner().map_err(|e| e.to_string())?;
    let done = gate.out.into_inner().map_err(|e| e.into_error()).and_then(Out::finish);
    done.map_err(|e| format!("can't write the snapshot: {e}"))
}

fn write_entries(tar: &mut Builder<Gate>, dir: &Path, skip: &BTreeSet<PathBuf>, copy: &mut DbCopy) -> Result<(), String> {
    let now = SystemTime::now();
    let mut note = serde_json::to_vec_pretty(&copy.note).map_err(|e| e.to_string())?;
    note.push(b'\n');
    add_file(tar, Path::new(MANIFEST), 0o600, now, note.len() as u64, &mut note.as_slice())?;
    let file = copy.file.as_mut().ok_or("the database copy is gone")?;
    add_file(tar, Path::new(DB), 0o600, now, copy.note.database.bytes, file)?;
    let mut walk = Walk { dir, skip, tar: Some(tar) };
    walk.folder(Path::new("")).map_err(|s| s.why)
}

fn header(kind: EntryType, mode: u32, modified: SystemTime, size: u64) -> Header {
    let mut h = Header::new_gnu();
    h.set_entry_type(kind);
    h.set_mode(mode);
    h.set_uid(0);
    h.set_gid(0);
    h.set_mtime(modified.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs()));
    h.set_size(size);
    h
}

fn add_file(tar: &mut Builder<Gate>, name: &Path, mode: u32, modified: SystemTime, size: u64, from: &mut dyn Read) -> Result<(), String> {
    tar.append_data(&mut header(EntryType::Regular, mode, modified, size), name, Exactly { from, left: size, ended: false })
        .map_err(|e| format!("{}: {e}", name.display()))
}

/// Exactly the bytes the header promised, whatever happens to the file meanwhile: cut off when it
/// grew, filled with zeros when it shrank. One byte off would shift everything after it.
struct Exactly<'a> {
    from: &'a mut dyn Read,
    left: u64,
    ended: bool,
}

impl Read for Exactly<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let most = usize::try_from(self.left).unwrap_or(usize::MAX).min(buf.len());
        let buf = &mut buf[..most];
        if buf.is_empty() {
            return Ok(0);
        }
        let mut n = if self.ended { 0 } else { self.from.read(buf)? };
        if n == 0 {
            self.ended = true;
            buf.fill(0);
            n = buf.len();
        }
        self.left -= n as u64;
        Ok(n)
    }
}

/// Where a [`Walk`] through the data folder stopped, and why.
#[derive(Debug)]
pub struct Stopped {
    pub name: PathBuf,
    pub why: String,
}

impl Stopped {
    fn unreadable(name: &Path, e: &io::Error) -> Self {
        Self { name: name.to_path_buf(), why: format!("can't read {}: {e}", name.display()) }
    }

    fn unwritten(name: &Path, e: &io::Error) -> Self {
        Self { name: name.to_path_buf(), why: format!("{}: {e}", name.display()) }
    }
}

/// `Ok(None)` for a file that went away while it was read, which is fine; any other error isn't.
fn unless_gone<T>(r: io::Result<T>, name: &Path) -> Result<Option<T>, Stopped> {
    match r {
        Ok(v) => Ok(Some(v)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(Stopped::unreadable(name, &e)),
    }
}

/// Goes through the data folder. Without a `tar` it only opens everything, so that the check before
/// an export and the export itself always agree on what must be readable.
struct Walk<'a> {
    dir: &'a Path,
    skip: &'a BTreeSet<PathBuf>,
    tar: Option<&'a mut Builder<Gate>>,
}

impl Walk<'_> {
    /// Adds what is in `dir/inside`, by name, then what is in its folders.
    fn folder(&mut self, inside: &Path) -> Result<(), Stopped> {
        let at = self.dir.join(inside);
        let shown = if inside.as_os_str().is_empty() { self.dir } else { inside };
        let Some(entries) = unless_gone(fs::read_dir(&at), shown)? else { return Ok(()) };
        let mut names: Vec<OsString> = Vec::new();
        for e in entries {
            if let Some(e) = unless_gone(e, shown)? {
                names.push(e.file_name());
            }
        }
        names.sort();
        for n in names {
            let (name, path) = (inside.join(&n), at.join(&n));
            if self.skip.contains(&path) {
                continue;
            }
            let Some(meta) = unless_gone(fs::symlink_metadata(&path), &name)? else { continue };
            let modified = meta.modified().unwrap_or(UNIX_EPOCH);
            let kind = meta.file_type();
            if kind.is_dir() {
                if let Some(tar) = &mut self.tar {
                    tar.append_data(&mut header(EntryType::Directory, fsx::mode_of(&meta), modified, 0), &name, io::empty())
                        .map_err(|e| Stopped::unwritten(&name, &e))?;
                }
                self.folder(&name)?;
            } else if kind.is_symlink() {
                let Some(to) = unless_gone(fs::read_link(&path), &name)? else { continue };
                if let Some(tar) = &mut self.tar {
                    tar.append_link(&mut header(EntryType::Symlink, 0o777, modified, 0), &name, &to)
                        .map_err(|e| Stopped::unwritten(&name, &e))?;
                }
            } else if kind.is_file() {
                let Some(mut file) = open_plain(&path, &name)? else { continue };
                let meta = file.metadata().map_err(|e| Stopped::unreadable(&name, &e))?;
                if let (true, Some(tar)) = (meta.is_file(), &mut self.tar) {
                    add_file(tar, &name, fsx::mode_of(&meta), modified, meta.len(), &mut file)
                        .map_err(|why| Stopped { name: name.clone(), why })?;
                }
            }
            // A socket, pipe or device holds nothing to keep (a browser leaves sockets behind)
        }
        Ok(())
    }
}

/// Opens a file that was a plain file a moment ago. One that a bot swapped for a link since is
/// left out, not followed, and a pipe can't hold the snapshot up.
fn open_plain(path: &Path, name: &Path) -> Result<Option<File>, Stopped> {
    let mut open = OpenOptions::new();
    open.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        open.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    let file = open.open(path);
    #[cfg(unix)]
    if file.as_ref().is_err_and(|e| matches!(e.raw_os_error(), Some(libc::ELOOP | libc::ENXIO))) {
        return Ok(None);
    }
    unless_gone(file, name)
}

// ---- restore ----

/// What a restore brought back.
#[derive(Debug)]
pub struct Restored {
    pub kwant_version: String,
    pub created_at: String,
    pub files: u64,
}

/// `kwnt restore <file>` into an empty or missing data folder. On an error the folder is as it was.
/// `ask` gets the passphrase, and runs only for a locked file.
pub async fn restore(data_dir: &Path, file: &Path, ask: impl FnOnce() -> Result<Passphrase, String>) -> Result<Restored, String> {
    match fs::read_dir(data_dir) {
        Ok(entries) => {
            for e in entries {
                let e = e.map_err(|e| format!("can't read {}: {e}", data_dir.display()))?;
                if e.file_name() != LOST_FOUND {
                    return Err(format!("not_empty: {} already holds files; restore into an empty or missing folder", data_dir.display()));
                }
            }
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(format!("can't use {}: {e}", data_dir.display())),
    }
    let mut from = File::open(file).map_err(|e| format!("can't open {}: {e}", file.display()))?;
    if from.metadata().is_ok_and(|m| m.is_dir()) {
        return Err(format!("{} is a folder, not a snapshot", file.display()));
    }
    let mut made = Made::new(data_dir);
    let done = if lock::is_locked(&mut from)? { fill(&mut made, lock::open(from, ask)?).await } else { fill(&mut made, from).await };
    if done.is_err() {
        made.undo();
    }
    done
}

/// What a restore has written so far, to take it back when it fails.
struct Made {
    dir: PathBuf,
    /// The mode of a data folder that was there.
    mode: Option<u32>,
    /// The data folder and its parents that weren't there, innermost first.
    new_folders: Vec<PathBuf>,
    /// Names right in the data folder.
    top: BTreeSet<OsString>,
    /// Every folder inside, with the mode it gets at the end: one nobody may write to would refuse
    /// its own files.
    folders: BTreeMap<PathBuf, u32>,
}

impl Made {
    fn new(dir: &Path) -> Self {
        let new_folders =
            dir.ancestors().take_while(|p| !p.as_os_str().is_empty() && fs::symlink_metadata(p).is_err()).map(Path::to_path_buf).collect();
        let mode = fs::metadata(dir).ok().map(|m| fsx::mode_of(&m));
        Self { dir: dir.to_path_buf(), mode, new_folders, top: BTreeSet::new(), folders: BTreeMap::new() }
    }

    /// Where `name` goes, with its parents made.
    fn place(&mut self, name: &Path) -> Result<PathBuf, String> {
        if let Some(Component::Normal(first)) = name.components().next() {
            self.top.insert(first.to_os_string());
        }
        if let Some(parent) = name.parent() {
            self.folder(parent, None)?;
        }
        Ok(self.dir.join(name))
    }

    /// Makes a folder and its parents. Nothing in the data folder is a link yet, so this stays inside.
    fn folder(&mut self, name: &Path, mode: Option<u32>) -> Result<(), String> {
        let mut at = PathBuf::new();
        for part in name.components() {
            at.push(part);
            if !self.folders.contains_key(&at) {
                fs::DirBuilder::new().unix_mode(0o700).create(self.dir.join(&at)).map_err(|e| cant_write(&at, &e))?;
                self.folders.insert(at.clone(), 0o700);
            }
        }
        if let (Some(mode), Some(had)) = (mode, self.folders.get_mut(name)) {
            *had = mode;
        }
        Ok(())
    }

    fn undo(&self) {
        for f in self.folders.keys() {
            let _ = fsx::set_mode(&self.dir.join(f), 0o700);
        }
        for name in &self.top {
            let path = self.dir.join(name);
            let _ = match fs::symlink_metadata(&path) {
                Ok(m) if m.is_dir() => fs::remove_dir_all(&path),
                Ok(_) => fs::remove_file(&path),
                Err(_) => Ok(()),
            };
        }
        for f in &self.new_folders {
            let _ = fs::remove_dir(f);
        }
        if let Some(mode) = self.mode {
            let _ = fsx::set_mode(&self.dir, mode);
        }
    }
}

fn cant_write(name: &Path, e: &io::Error) -> String {
    if e.kind() == io::ErrorKind::AlreadyExists {
        return format!("{name:?} is in the snapshot twice");
    }
    format!("can't write {name:?}: {e}")
}

fn cut_short(name: &Path) -> String {
    format!("the snapshot is cut short or damaged at {name:?}")
}

const NOT_ONE: &str = "this file isn't a kwant snapshot";

async fn fill<R: Read + Seek>(made: &mut Made, from: R) -> Result<Restored, String> {
    let mut archive = Archive::new(BufReader::with_capacity(256 * 1024, from));
    let mut end = 0;
    let mut note: Option<Manifest> = None;
    let mut links: Vec<(PathBuf, PathBuf)> = Vec::new();
    let mut files = 0;
    let mut last = PathBuf::from(MANIFEST);
    for entry in archive.entries().map_err(|_| NOT_ONE)? {
        let Ok(mut entry) = entry else {
            return Err(if note.is_none() { NOT_ONE.into() } else { cut_short(&last) });
        };
        let (kind, size) = (entry.header().entry_type(), entry.size());
        end = entry.raw_file_position() + size.div_ceil(BLOCK) * BLOCK;
        if note.is_none() {
            if &*entry.path_bytes() != MANIFEST.as_bytes() || !kind.is_file() || size > MAX_MANIFEST_BYTES {
                return Err(NOT_ONE.into());
            }
            note = Some(read_manifest(&mut entry)?);
            // Only now is it worth making the folder
            make_data_dir(&made.dir)?;
            continue;
        }
        let name = inside(&entry.path().map_err(|e| e.to_string())?)?;
        last.clone_from(&name);
        let mode = entry.header().mode().map_err(|_| cut_short(&name))? & 0o777;
        if name.as_os_str().is_empty() {
            // `./`, which other tar programs add for the folder itself
            continue;
        }
        let never = |n: &str| DB_LIVE.iter().chain([&DB_RESTORING]).any(|l| n.eq_ignore_ascii_case(l));
        if name.to_str().is_some_and(never) || name.starts_with(LOST_FOUND) {
            return Err(format!("{name:?} doesn't belong in a snapshot"));
        }
        if kind.is_dir() {
            made.place(&name)?;
            made.folder(&name, Some(mode))?;
        } else if kind.is_symlink() {
            let to = entry.link_name().map_err(|e| e.to_string())?.ok_or_else(|| cut_short(&name))?.into_owned();
            links.push((name, to));
        } else if kind.is_file() {
            let is_db = name == Path::new(DB);
            let path = made.place(if is_db { Path::new(DB_RESTORING) } else { &name })?;
            let mut to = create_new(&path).map_err(|e| cant_write(&name, &e))?;
            let wrote = io::copy(&mut entry, &mut to).map_err(|e| match e.kind() {
                // How a changed piece of a locked file reads
                io::ErrorKind::InvalidData | io::ErrorKind::UnexpectedEof => cut_short(&name),
                _ => cant_write(&name, &e),
            })?;
            if wrote != size {
                return Err(cut_short(&name));
            }
            if let Ok(secs) = entry.header().mtime() {
                // Best effort: an old file that looks new only lives a little longer
                let _ = UNIX_EPOCH.checked_add(Duration::from_secs(secs)).map(|t| to.set_modified(t));
            }
            if !is_db {
                fsx::set_mode(&path, mode).map_err(|e| cant_write(&name, &e))?;
            }
            files += 1;
        } else {
            return Err(format!("{name:?} is neither a file, a folder nor a link"));
        }
    }
    let note = note.ok_or(NOT_ONE)?;
    if !ends_at(archive.into_inner(), end) {
        return Err(cut_short(&last));
    }
    let db = made.dir.join(DB_RESTORING);
    if !made.top.contains(OsStr::new(DB_RESTORING)) {
        return Err("there is no kwnt.db in this snapshot".into());
    }
    inspect(&db).await.map_err(|e| format!("{e} (in the snapshot)"))?;
    // After every file, so none was written through a link
    for (name, to) in &links {
        let path = made.place(name)?;
        link(to, &path, name)?;
    }
    let path = made.place(Path::new(DB))?;
    if fs::symlink_metadata(&path).is_ok() {
        return Err(cant_write(Path::new(DB), &io::ErrorKind::AlreadyExists.into()));
    }
    for (name, mode) in made.folders.iter().rev() {
        fsx::set_mode(&made.dir.join(name), *mode).map_err(|e| cant_write(name, &e))?;
    }
    fs::rename(&db, &path).map_err(|e| cant_write(Path::new(DB), &e))?;
    Ok(Restored { kwant_version: note.kwant_version, created_at: note.created_at, files })
}

fn make_data_dir(dir: &Path) -> Result<(), String> {
    let made = fs::DirBuilder::new().recursive(true).unix_mode(0o700).create(dir);
    made.map_err(|e| format!("can't make {}: {e}", dir.display()))?;
    // An empty folder that was there may be open to others
    fsx::set_mode(dir, 0o700).map_err(|e| format!("can't use {}: {e}", dir.display()))?;
    fsx::restrict_to_user(dir);
    Ok(())
}

/// The note, when this kwant can read what it describes.
fn read_manifest(from: &mut dyn Read) -> Result<Manifest, String> {
    let mut text = Vec::new();
    from.read_to_end(&mut text).map_err(|_| NOT_ONE)?;
    // Read loosely first: a later format may have other fields
    let v: serde_json::Value = serde_json::from_slice(&text).map_err(|_| NOT_ONE)?;
    if v["format"] != FORMAT {
        return Err(NOT_ONE.into());
    }
    match v["format_version"].as_u64() {
        Some(FORMAT_VERSION) => {}
        Some(n) if n > FORMAT_VERSION => {
            return Err(format!("this snapshot has format {n} and this kwant reads format {FORMAT_VERSION}; update kwant first"));
        }
        _ => return Err(NOT_ONE.into()),
    }
    let note: Manifest = serde_json::from_value(v).map_err(|_| NOT_ONE)?;
    let (theirs, ours) = (version(&note.kwant_version).ok_or(NOT_ONE)?, version(VERSION));
    if Some(theirs) > ours {
        return Err(format!("this snapshot is from a newer kwant ({}) than this one ({VERSION}); update kwant first", note.kwant_version));
    }
    Ok(note)
}

/// `1.2.3` as numbers; `None` for anything else.
fn version(v: &str) -> Option<[u64; 3]> {
    let mut parts = v.split('.').map(|p| p.parse::<u64>().ok());
    let found = [parts.next()??, parts.next()??, parts.next()??];
    parts.next().is_none().then_some(found)
}

/// An entry's path as a plain relative one; an error when it leads out of the data folder.
fn inside(path: &Path) -> Result<PathBuf, String> {
    let mut clean = PathBuf::new();
    for part in path.components() {
        match part {
            // On Windows `a:b` names a hidden stream of the file `a`
            Component::Normal(p) if !(cfg!(windows) && p.to_string_lossy().contains(':')) => clean.push(p),
            Component::CurDir => {}
            _ => return Err(format!("{path:?} points outside the data folder")),
        }
    }
    Ok(clean)
}

/// Whether the archive's end mark (two empty blocks) is at `end`. A file that was cut off between
/// two entries reads fine up to there.
fn ends_at<R: Read + Seek>(mut file: BufReader<R>, end: u64) -> bool {
    let mut mark = [1; 2 * BLOCK as usize];
    file.seek(SeekFrom::Start(end)).and_then(|_| file.read_exact(&mut mark)).is_ok() && mark.iter().all(|b| *b == 0)
}

#[cfg(unix)]
fn link(to: &Path, path: &Path, name: &Path) -> Result<(), String> {
    std::os::unix::fs::symlink(to, path).map_err(|e| cant_write(name, &e))
}

/// Windows lets only some accounts make links, so one that can't be made is named and left out.
#[cfg(windows)]
fn link(to: &Path, path: &Path, name: &Path) -> Result<(), String> {
    use std::os::windows::fs::{symlink_dir, symlink_file};
    let folder = path.parent().is_some_and(|p| p.join(to).is_dir());
    match if folder { symlink_dir(to, path) } else { symlink_file(to, path) } {
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => Err(cant_write(name, &e)),
        Err(e) => {
            eprintln!("left out the link {name:?}: {e}");
            Ok(())
        }
        Ok(()) => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_that_changes_size_keeps_the_size_its_header_says() {
        let read = |text: &str, size: u64| {
            let mut from = text.as_bytes();
            let mut got = Vec::new();
            Exactly { from: &mut from, left: size, ended: false }.read_to_end(&mut got).unwrap();
            got
        };
        assert_eq!(read("hello", 5), b"hello");
        assert_eq!(read("hello and more", 5), b"hello");
        assert_eq!(read("he", 5), b"he\0\0\0");
        assert_eq!(read("he", 0), b"");
    }

    /// A source whose database is gone, so writing it fails after the first entry.
    fn broken(dir: &Path) -> Source {
        let note = Manifest {
            format: FORMAT.into(),
            format_version: FORMAT_VERSION,
            kwant_version: VERSION.into(),
            created_at: String::new(),
            database: DatabaseNote { bytes: 0, objects: 1 },
            counts: Counts { tables: BTreeMap::new() },
        };
        Source { dir: dir.to_path_buf(), skip: BTreeSet::new(), copy: DbCopy { folder: dir.join("copy"), file: None, note } }
    }

    /// A snapshot that fails halfway must not read as a whole one.
    #[test]
    fn a_failed_snapshot_has_no_end_mark() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("t.tar");
        broken(tmp.path()).write(None, Box::new(File::create(&path).unwrap())).unwrap_err();
        let size = fs::metadata(&path).unwrap().len();
        assert!(size > BLOCK && size.is_multiple_of(BLOCK), "the first entry was written: {size}");
        let mut tar = Vec::new();
        File::open(&path).unwrap().read_to_end(&mut tar).unwrap();
        assert!(tar[tar.len() - BLOCK as usize..].iter().any(|b| *b != 0), "and no end after it");
    }

    #[test]
    fn a_failed_locked_snapshot_does_not_open() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("t.tar.age");
        let passphrase = || Passphrase::new("a passphrase for a test");
        broken(tmp.path()).write(passphrase().ok().as_ref(), Box::new(File::create(&path).unwrap())).unwrap_err();
        assert!(lock::starts_locked(&path), "the lock was put on");
        assert_eq!(lock::open(File::open(&path).unwrap(), passphrase).err().unwrap(), "this locked file is cut short or damaged");
    }

    #[test]
    fn only_paths_inside_are_taken() {
        assert_eq!(inside(Path::new("./a/./b")).unwrap(), Path::new("a/b"));
        assert_eq!(inside(Path::new("./")).unwrap(), Path::new(""));
        for bad in ["../x", "a/../../x", "a/..", "/etc/x"] {
            assert!(inside(Path::new(bad)).unwrap_err().contains("outside"), "{bad}");
        }
        #[cfg(windows)]
        for bad in [r"C:\x", r"a\..\..\x", "a:b", r"\\host\share\x"] {
            assert!(inside(Path::new(bad)).unwrap_err().contains("outside"), "{bad}");
        }
    }

    #[test]
    fn versions_compare_as_numbers() {
        assert!(version("0.12.13") > version("0.9.99"));
        assert_eq!(version("1.2"), None);
        assert_eq!(version("1.2.3.4"), None);
        assert_eq!(version("1.2.x"), None);
        assert!(version(VERSION).is_some(), "this kwant's own version can be compared");
    }
}
