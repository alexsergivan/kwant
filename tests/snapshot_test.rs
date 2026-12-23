//! `kwnt snapshot`, `kwnt restore` and `KWNT_SCHEDULER=off`, through the real binary: a copy taken
//! while kwant writes is whole, a restore never overwrites anything or writes outside its folder,
//! and a kwant started with the scheduler off never acts for the person. A snapshot locked with a
//! passphrase opens only with it, and one that was cut off or changed doesn't open at all.

use kwnt::db::{
    continuity::{NewRoutine, RunningTurn},
    models::{NewKwant, NewMessage},
    spaces::SpaceId,
    Database,
};
use serde_json::{json, Value};
use sqlx::{sqlite::SqliteConnectOptions, ConnectOptions, SqliteConnection};
use std::{
    collections::BTreeMap,
    io::{Read, Write},
    path::{Path, PathBuf},
    process::{Child, Command, Output, Stdio},
    sync::{
        atomic::{AtomicBool, AtomicI64, Ordering},
        Arc,
    },
    time::{Duration, Instant},
};

const MANIFEST: &str = "kwant-export.json";
/// How a file locked with a passphrase starts.
const LOCKED: &[u8] = b"age-encryption.org/v1\n-> scrypt ";
/// Looked for in every log and error: it must never turn up.
const PASSPHRASE: &str = "heron-marker-4711 über den See";
const CUT_SHORT: &str = "this locked file is cut short or damaged";

// ---- running kwnt ----

fn kwnt(data_dir: &Path) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_kwnt"));
    cmd.env("KWNT_DATA_DIR", data_dir).env_remove("KWNT_SCHEDULER").env_remove("RUST_LOG").stdin(Stdio::null());
    cmd
}

fn snapshot(data_dir: &Path, out: &Path) -> Output {
    kwnt(data_dir).arg("snapshot").arg("--out").arg(out).output().expect("run kwnt snapshot")
}

fn restore(data_dir: &Path, file: &Path) -> Output {
    kwnt(data_dir).arg("restore").arg(file).output().expect("run kwnt restore")
}

fn stderr(out: &Output) -> String {
    String::from_utf8_lossy(&out.stderr).into_owned()
}

/// Runs `cmd` with `text` on stdin.
fn with_stdin(mut cmd: Command, text: &str) -> Output {
    let mut child = cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
    // It may end without reading all of it
    let _ = child.stdin.take().unwrap().write_all(text.as_bytes());
    child.wait_with_output().unwrap()
}

fn locked_snapshot(data_dir: &Path, out: &Path, passphrase_file: &Path) -> Output {
    kwnt(data_dir).arg("snapshot").arg("--out").arg(out).arg("--passphrase-file").arg(passphrase_file).output().unwrap()
}

fn restore_locked(data_dir: &Path, file: &Path, passphrase: &str) -> Output {
    let mut cmd = kwnt(data_dir);
    cmd.arg("restore").arg(file).args(["--passphrase-file", "-"]);
    with_stdin(cmd, passphrase)
}

/// Opened by the age library itself, as the normal `age` tool would.
fn unlock(file: &[u8], passphrase: &str) -> Vec<u8> {
    let key = age::scrypt::Identity::new(age::secrecy::SecretString::from(passphrase));
    let mut tar = Vec::new();
    let mut from = age::Decryptor::new_buffered(file).unwrap().decrypt(std::iter::once(&key as &dyn age::Identity)).unwrap();
    from.read_to_end(&mut tar).unwrap();
    tar
}

/// The last line says the copy is good, and the exit code agrees.
fn assert_snapshot_ok(out: &Output) {
    let err = stderr(out);
    assert!(out.status.success(), "{err}");
    let objects = err.trim_end().lines().last().and_then(|l| l.strip_prefix("SNAPSHOT integrity=ok objects=")).and_then(|n| n.parse::<u64>().ok());
    assert!(objects.is_some_and(|n| n > 0), "the last line says the copy is good: {err}");
}

/// A restore that said no: one plain line with `why`, and a failing exit code.
fn assert_refused(out: &Output, why: &str) {
    let err = stderr(out);
    assert!(!out.status.success(), "{err}");
    let lines: Vec<&str> = err.lines().filter(|l| l.starts_with("kwnt restore: ")).collect();
    assert_eq!(lines.len(), 1, "one plain line: {err}");
    assert!(lines[0].contains(why), "{why:?} in {err}");
}

// ---- a data folder ----

async fn data_dir(root: &Path) -> (PathBuf, Database) {
    let dir = root.join("data");
    let db = Database::init(&dir).await.unwrap();
    (dir, db)
}

fn message(text: String) -> NewMessage {
    NewMessage {
        channel_id: None,
        direct_kwant_id: Some("k1".into()),
        sender_role: "user".into(),
        sender_id: "you".into(),
        text,
        reasoning_content: None,
        tool_calls: None,
        tokens_used: 0,
    }
}

async fn open(db: &Path) -> SqliteConnection {
    SqliteConnectOptions::new().filename(db).read_only(true).connect().await.unwrap()
}

async fn count(conn: &mut SqliteConnection, table: &str) -> i64 {
    sqlx::query_scalar(&format!("SELECT COUNT(*) FROM \"{table}\"")).fetch_one(conn).await.unwrap()
}

/// Every path under `dir` with its bytes (a link's target), to show nothing changed.
fn contents(dir: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut all = BTreeMap::new();
    let mut todo = vec![dir.to_path_buf()];
    while let Some(d) = todo.pop() {
        for e in std::fs::read_dir(&d).unwrap() {
            let path = e.unwrap().path();
            let kind = std::fs::symlink_metadata(&path).unwrap().file_type();
            let body = if kind.is_dir() {
                todo.push(path.clone());
                Vec::new()
            } else if kind.is_symlink() {
                std::fs::read_link(&path).unwrap().to_string_lossy().into_owned().into_bytes()
            } else {
                std::fs::read(&path).unwrap()
            };
            all.insert(path, body);
        }
    }
    all
}

// ---- a tar reader and writer of our own, so the file is checked by something other than kwnt ----

#[derive(Clone, Debug)]
struct Entry {
    name: String,
    /// `b'0'` file, `b'5'` folder, `b'2'` symbolic link.
    kind: u8,
    link: String,
    mode: u32,
    body: Vec<u8>,
}

impl Entry {
    fn file(name: &str, body: &[u8]) -> Self {
        Self { name: name.into(), kind: b'0', link: String::new(), mode: 0o600, body: body.to_vec() }
    }
    fn link(name: &str, to: &str) -> Self {
        Self { name: name.into(), kind: b'2', link: to.into(), mode: 0o777, body: Vec::new() }
    }
}

fn read_tar(tar: &[u8]) -> Vec<Entry> {
    let text = |b: &[u8]| String::from_utf8(b.split(|c| *c == 0).next().unwrap().to_vec()).unwrap();
    let octal = |b: &[u8]| u64::from_str_radix(text(b).trim(), 8).unwrap();
    let (mut entries, mut at, mut long_name, mut long_link) = (Vec::new(), 0, None, None);
    loop {
        let head = tar.get(at..at + 512).expect("a tar ends with empty blocks");
        if head.iter().all(|b| *b == 0) {
            assert!(tar[at..].len() >= 1024 && tar[at..].iter().all(|b| *b == 0), "nothing after the end");
            return entries;
        }
        assert_eq!(&head[257..262], b"ustar", "a tar header at byte {at}");
        let sum: u64 = head.iter().enumerate().map(|(i, b)| if (148..156).contains(&i) { 32 } else { u64::from(*b) }).sum();
        assert_eq!(octal(&head[148..156]), sum, "the header's checksum at byte {at}");
        let size = octal(&head[124..136]) as usize;
        let body = tar[at + 512..at + 512 + size].to_vec();
        at += 512 + size.div_ceil(512) * 512;
        match head[156] {
            b'L' => long_name = Some(text(&body)),
            b'K' => long_link = Some(text(&body)),
            kind => entries.push(Entry {
                name: long_name.take().unwrap_or_else(|| text(&head[..100])).trim_end_matches('/').to_string(),
                kind,
                link: long_link.take().unwrap_or_else(|| text(&head[157..257])),
                mode: octal(&head[100..108]) as u32,
                body,
            }),
        }
    }
}

fn write_tar(entries: &[Entry]) -> Vec<u8> {
    let mut tar = Vec::new();
    for e in entries {
        let mut head = [0u8; 512];
        let mut put = |at: usize, s: &str| head[at..at + s.len()].copy_from_slice(s.as_bytes());
        assert!(e.name.len() < 100 && e.link.len() < 100);
        put(0, &e.name);
        put(100, &format!("{:07o}", e.mode));
        put(108, "0000000");
        put(116, "0000000");
        put(124, &format!("{:011o}", e.body.len()));
        put(136, "00000000000");
        put(148, "        ");
        put(157, &e.link);
        put(257, "ustar");
        put(263, "00");
        head[156] = e.kind;
        let sum: u64 = head.iter().map(|b| u64::from(*b)).sum();
        head[148..156].copy_from_slice(format!("{sum:06o}\0 ").as_bytes());
        tar.extend_from_slice(&head);
        tar.extend_from_slice(&e.body);
        tar.resize(tar.len().div_ceil(512) * 512, 0);
    }
    tar.extend_from_slice(&[0; 1024]);
    tar
}

/// A good snapshot of a small data folder, as its entries, to change one thing in.
async fn good_snapshot(root: &Path) -> Vec<Entry> {
    let (dir, db) = data_dir(root).await;
    db.insert_message(&message("hello".into())).await.unwrap();
    drop(db);
    let out = root.join("good.tar");
    assert_snapshot_ok(&snapshot(&dir, &out));
    read_tar(&std::fs::read(out).unwrap())
}

fn manifest(entries: &[Entry]) -> Value {
    assert_eq!(entries[0].name, MANIFEST, "the first entry says what the file is");
    serde_json::from_slice(&entries[0].body).unwrap()
}

fn with_manifest(entries: &[Entry], change: impl FnOnce(&mut Value)) -> Vec<Entry> {
    let mut m = manifest(entries);
    change(&mut m);
    let mut out = entries.to_vec();
    out[0].body = serde_json::to_vec(&m).unwrap();
    out
}

// ---- snapshot and restore ----

#[tokio::test(flavor = "multi_thread")]
async fn a_snapshot_taken_while_kwant_writes_restores_whole() {
    let tmp = tempfile::tempdir().unwrap();
    let (dir, db) = data_dir(tmp.path()).await;
    // Chat search finds a message by its row number, so the copy must keep them. Deleted rows leave
    // gaps that a copy which numbers rows again would close.
    let mut first = Vec::new();
    for i in 0..200 {
        first.push(db.insert_message(&message(format!("before {i}"))).await.unwrap().id);
    }
    let mut conn = SqliteConnectOptions::new().filename(dir.join("kwnt.db")).connect().await.unwrap();
    for id in first.iter().take(150) {
        sqlx::query("DELETE FROM messages WHERE id = ?").bind(id).execute(&mut conn).await.unwrap();
    }
    drop(conn);
    db.insert_message(&message("the blue heron".into())).await.unwrap();

    let written = Arc::new(AtomicI64::new(51));
    let stop = Arc::new(AtomicBool::new(false));
    let writer = tokio::spawn({
        let (db, written, stop) = (db.clone(), written.clone(), stop.clone());
        async move {
            while !stop.load(Ordering::SeqCst) {
                db.insert_message(&message("written while the snapshot runs".into())).await.unwrap();
                written.fetch_add(1, Ordering::SeqCst);
            }
        }
    });
    // A snapshot counts only when rows were written while it ran
    let file = tmp.path().join("kwant.tar");
    let end = Instant::now() + Duration::from_secs(60);
    let (before, after) = loop {
        let before = written.load(Ordering::SeqCst);
        let out = tokio::task::spawn_blocking({
            let (dir, file) = (dir.clone(), file.clone());
            move || snapshot(&dir, &file)
        })
        .await
        .unwrap();
        // One more insert can be in the database and not counted yet
        let after = written.load(Ordering::SeqCst) + 1;
        assert_snapshot_ok(&out);
        if after > before + 1 {
            break (before, after);
        }
        assert!(Instant::now() < end, "no row was written during a snapshot");
    };
    stop.store(true, Ordering::SeqCst);
    writer.await.unwrap();

    let entries = read_tar(&std::fs::read(&file).unwrap());
    let said = manifest(&entries);
    assert_eq!(said["format"], "kwant-snapshot");
    assert_eq!(said["format_version"], 1);
    assert_eq!(said["kwant_version"], env!("CARGO_PKG_VERSION"));
    assert!(said["created_at"].as_str().is_some_and(|t| chrono::DateTime::parse_from_rfc3339(t).is_ok()), "{said}");
    for live in ["kwnt.db-wal", "kwnt.db-shm"] {
        assert!(!entries.iter().any(|e| e.name == live), "{live} stays out");
    }
    assert_eq!(entries.iter().filter(|e| e.name == "kwnt.db").count(), 1);

    let target = tmp.path().join("restored");
    let out = restore(&target, &file);
    assert!(out.status.success(), "{}", stderr(&out));
    assert!(!target.join(MANIFEST).exists(), "the file's own note isn't kwant's data");
    let mut conn = open(&target.join("kwnt.db")).await;
    let check: String = sqlx::query_scalar("PRAGMA integrity_check").fetch_one(&mut conn).await.unwrap();
    assert_eq!(check, "ok");
    let tables = said["counts"]["tables"].as_object().unwrap();
    assert!(tables.len() > 20, "{said}");
    for (table, rows) in tables {
        assert_eq!(count(&mut conn, table).await, rows.as_i64().unwrap(), "{table}");
    }
    let messages = tables["messages"].as_i64().unwrap();
    assert!((before..=after).contains(&messages), "{messages} messages, written {before} to {after}");
    let found: Vec<String> = sqlx::query_scalar("SELECT m.text FROM messages_fts f JOIN messages m ON m.rowid = f.rowid WHERE messages_fts MATCH 'heron'")
        .fetch_all(&mut conn)
        .await
        .unwrap();
    assert_eq!(found, ["the blue heron"], "chat search still finds the right message");
}

#[tokio::test]
async fn restore_refuses_a_folder_with_anything_in_it() {
    let tmp = tempfile::tempdir().unwrap();
    let good = good_snapshot(tmp.path()).await;
    let file = tmp.path().join("kwant.tar");
    std::fs::write(&file, write_tar(&good)).unwrap();
    let target = tmp.path().join("in-use");
    std::fs::create_dir_all(target.join("workspace")).unwrap();
    std::fs::write(target.join("workspace/notes.md"), "mine").unwrap();
    let before = contents(&target);
    assert_refused(&restore(&target, &file), "not_empty");
    assert_eq!(contents(&target), before, "nothing changed");

    // An empty folder is fine
    let empty = tmp.path().join("empty");
    std::fs::create_dir(&empty).unwrap();
    let out = restore(&empty, &file);
    assert!(out.status.success(), "{}", stderr(&out));
    assert!(empty.join("kwnt.db").is_file());
}

#[tokio::test]
async fn a_snapshot_to_stdout_is_a_readable_tar_with_logging_on() {
    let tmp = tempfile::tempdir().unwrap();
    let (dir, db) = data_dir(tmp.path()).await;
    std::fs::create_dir_all(dir.join("workspace")).unwrap();
    std::fs::write(dir.join("workspace/notes.md"), "hello").unwrap();
    drop(db);
    let out = kwnt(&dir).args(["snapshot", "--out", "-", "--format", "tar"]).env("RUST_LOG", "trace").output().unwrap();
    assert_snapshot_ok(&out);
    let entries = read_tar(&out.stdout);
    manifest(&entries);
    assert!(entries.iter().any(|e| e.name == "workspace/notes.md" && e.body == b"hello"));
    assert!(stderr(&out).lines().count() > 1, "the log went to stderr: {}", stderr(&out));
}

#[tokio::test]
async fn a_snapshot_never_holds_itself_and_is_owner_only() {
    let tmp = tempfile::tempdir().unwrap();
    let (dir, db) = data_dir(tmp.path()).await;
    drop(db);
    let out = dir.join("kwant.tar");
    // Twice: the second run finds the first one's file, which it replaces
    for _ in 0..2 {
        // The copy of the database is made in the temp folder, here inside the data folder too
        std::fs::create_dir_all(dir.join("tmp")).unwrap();
        let run = kwnt(&dir).arg("snapshot").arg("--out").arg(&out).env("TMPDIR", dir.join("tmp")).env("TMP", dir.join("tmp")).output().unwrap();
        assert_snapshot_ok(&run);
        let names: Vec<String> = read_tar(&std::fs::read(&out).unwrap()).into_iter().map(|e| e.name).collect();
        assert!(!names.iter().any(|n| n.contains("kwant.tar") || n.contains(".partial")), "{names:?}");
        assert_eq!(names.iter().filter(|n| n.contains(".db")).collect::<Vec<_>>(), ["kwnt.db"]);
        assert!(!contents(&dir).keys().any(|p| p.to_string_lossy().contains(".partial")), "no leftovers");
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(std::fs::metadata(&out).unwrap().permissions().mode() & 0o777, 0o600);
    }
}

#[cfg(unix)]
#[tokio::test]
async fn links_stay_links_modes_stay_and_sockets_are_skipped() {
    use std::os::unix::fs::{symlink, PermissionsExt};
    let tmp = tempfile::tempdir().unwrap();
    let (dir, db) = data_dir(tmp.path()).await;
    drop(db);
    let outside = tmp.path().join("outside.txt");
    std::fs::write(&outside, "never copied 7f3a").unwrap();
    let outside_dir = tmp.path().join("outside-dir");
    std::fs::create_dir(&outside_dir).unwrap();
    std::fs::write(outside_dir.join("inner.txt"), "never copied 7f3a").unwrap();
    let work = dir.join("workspace");
    std::fs::create_dir_all(&work).unwrap();
    symlink(&outside, work.join("link")).unwrap();
    symlink(&outside_dir, work.join("dirlink")).unwrap();
    std::fs::write(dir.join("kwnt-vault.key"), "key").unwrap();
    std::fs::set_permissions(dir.join("kwnt-vault.key"), std::fs::Permissions::from_mode(0o600)).unwrap();
    std::fs::write(work.join("run.sh"), "#!/bin/sh\n").unwrap();
    std::fs::set_permissions(work.join("run.sh"), std::fs::Permissions::from_mode(0o750)).unwrap();
    // A folder nobody may write to, with a file in it
    std::fs::create_dir(work.join("locked")).unwrap();
    std::fs::write(work.join("locked/a"), "a").unwrap();
    std::fs::set_permissions(work.join("locked"), std::fs::Permissions::from_mode(0o550)).unwrap();
    let long = format!("{}/{}", "d".repeat(90), "f".repeat(90));
    std::fs::create_dir_all(work.join(&long).parent().unwrap()).unwrap();
    std::fs::write(work.join(&long), "long").unwrap();
    let _socket = std::os::unix::net::UnixListener::bind(work.join("live.sock")).unwrap();

    let file = tmp.path().join("kwant.tar");
    assert_snapshot_ok(&snapshot(&dir, &file));
    let tar = std::fs::read(&file).unwrap();
    assert!(!tar.windows(17).any(|w| w == b"never copied 7f3a"), "nothing from outside the folder");
    let entries = read_tar(&tar);
    let link = entries.iter().find(|e| e.name == "workspace/link").unwrap();
    assert_eq!((link.kind, link.link.as_str()), (b'2', outside.to_str().unwrap()));
    assert!(!entries.iter().any(|e| e.name.ends_with("live.sock")));

    let target = tmp.path().join("restored");
    let out = restore(&target, &file);
    assert!(out.status.success(), "{}", stderr(&out));
    assert_eq!(std::fs::read_link(target.join("workspace/link")).unwrap(), outside);
    assert_eq!(std::fs::read_link(target.join("workspace/dirlink")).unwrap(), outside_dir);
    assert_eq!(std::fs::read(target.join("workspace").join(&long)).unwrap(), b"long");
    let mode = |p: &str| std::fs::metadata(target.join(p)).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode("kwnt-vault.key"), 0o600);
    assert_eq!(mode("kwnt.db"), 0o600);
    assert_eq!(mode("workspace/run.sh"), 0o750);
    assert_eq!(mode("workspace/locked"), 0o550);
    assert_eq!(mode(""), 0o700);
    for d in [&target, &dir] {
        std::fs::set_permissions(d.join("workspace/locked"), std::fs::Permissions::from_mode(0o750)).unwrap();
    }
}

/// What a restore refuses, each with its own words, and that a refusal leaves nothing behind.
#[tokio::test]
async fn a_bad_file_is_refused_and_leaves_nothing() {
    let tmp = tempfile::tempdir().unwrap();
    let good = good_snapshot(tmp.path()).await;
    let outside = tmp.path().join("elsewhere");
    std::fs::create_dir(&outside).unwrap();
    let plus = |extra: &[Entry]| {
        let mut all = good.clone();
        all.extend_from_slice(extra);
        write_tar(&all)
    };
    let absolute = outside.join("x");
    let whole = write_tar(&good);
    let mut broken_db = good.clone();
    let db = broken_db.iter_mut().find(|e| e.name == "kwnt.db").unwrap();
    for b in &mut db.body[8192..20480] {
        *b = 0xA5;
    }
    let cases: Vec<(&str, Vec<u8>, &str)> = vec![
        ("climbs out", plus(&[Entry::file("../x", b"out")]), "outside"),
        ("climbs out halfway", plus(&[Entry::file("workspace/../../x", b"out")]), "outside"),
        ("absolute", plus(&[Entry::file(absolute.to_str().unwrap(), b"out")]), "outside"),
        ("through a link", plus(&[Entry::link("way", outside.to_str().unwrap()), Entry::file("way/x", b"out")]), "way"),
        ("the same file twice", plus(&[Entry::file("twice", b"1"), Entry::file("twice", b"2")]), "twice"),
        ("a database log", plus(&[Entry::file("kwnt.db-wal", b"x")]), "kwnt.db-wal"),
        ("no database", write_tar(&good.iter().filter(|e| e.name != "kwnt.db").cloned().collect::<Vec<_>>()), "no kwnt.db"),
        ("no note", write_tar(&good[1..]), "isn't a kwant snapshot"),
        ("not a tar", b"hello".repeat(500), "isn't a kwant snapshot"),
        ("another format", write_tar(&with_manifest(&good, |m| m["format"] = json!("zip-of-cats"))), "isn't a kwant snapshot"),
        ("a later format", write_tar(&with_manifest(&good, |m| m["format_version"] = json!(2))), "format 2"),
        ("a newer kwant", write_tar(&with_manifest(&good, |m| m["kwant_version"] = json!("999.0.0"))), "newer kwant (999.0.0)"),
        ("a broken database", write_tar(&broken_db), "database"),
        ("cut short", whole[..whole.len() - 1024].to_vec(), "cut short"),
        ("cut in half", whole[..whole.len() / 2].to_vec(), "cut short"),
    ];
    let file = tmp.path().join("case.tar");
    for (name, tar, why) in cases {
        std::fs::write(&file, tar).unwrap();
        let missing = tmp.path().join("missing");
        let out = restore(&missing, &file);
        println!("{name}: {}", stderr(&out).trim());
        assert_refused(&out, why);
        assert!(!missing.exists(), "{name}: a folder that wasn't there still isn't");
        let empty = tmp.path().join("empty");
        std::fs::create_dir_all(&empty).unwrap();
        assert_refused(&restore(&empty, &file), why);
        assert!(contents(&empty).is_empty(), "{name}: an empty folder is still empty");
        assert!(contents(&outside).is_empty() && !tmp.path().join("x").exists(), "{name}: nothing outside");
    }
}

#[tokio::test]
async fn an_open_snapshot_from_an_earlier_kwant_still_restores() {
    let tmp = tempfile::tempdir().unwrap();
    let good = good_snapshot(tmp.path()).await;
    let file = tmp.path().join("old.tar");
    std::fs::write(&file, write_tar(&with_manifest(&good, |m| m["kwant_version"] = json!("0.12.15")))).unwrap();
    let target = tmp.path().join("restored");
    let out = restore(&target, &file);
    assert!(out.status.success(), "{}", stderr(&out));
    assert!(String::from_utf8_lossy(&out.stdout).contains("0.12.15"));
    assert!(target.join("kwnt.db").is_file());
}

// ---- locked with a passphrase ----

/// A data folder with one message and `workspace/notes.md`, its locked snapshot, and the file with
/// the passphrase.
async fn locked(root: &Path) -> (PathBuf, PathBuf, PathBuf) {
    let (dir, db) = data_dir(root).await;
    db.insert_message(&message("hello".into())).await.unwrap();
    drop(db);
    std::fs::create_dir_all(dir.join("workspace")).unwrap();
    std::fs::write(dir.join("workspace/notes.md"), "a note that must not show").unwrap();
    let (file, passphrase) = (root.join("kwant.tar.age"), root.join("passphrase.txt"));
    std::fs::write(&passphrase, format!("{PASSPHRASE}\r\n")).unwrap();
    assert_snapshot_ok(&locked_snapshot(&dir, &file, &passphrase));
    (dir, file, passphrase)
}

#[tokio::test]
async fn a_locked_snapshot_opens_with_its_passphrase_only() {
    let tmp = tempfile::tempdir().unwrap();
    let (_dir, file, passphrase) = locked(tmp.path()).await;
    let bytes = std::fs::read(&file).unwrap();
    assert!(bytes.starts_with(LOCKED));
    for plain in [MANIFEST.as_bytes(), b"a note that must not show", b"SQLite format 3"] {
        assert!(!bytes.windows(plain.len()).any(|w| w == plain), "{:?} is readable", String::from_utf8_lossy(plain));
    }
    // 128 MB of memory to open it, which a server with 1 GB has
    let header = String::from_utf8_lossy(&bytes[..200]).into_owned();
    assert!(header.lines().nth(1).unwrap().ends_with(" 17"), "{header}");
    let entries = read_tar(&unlock(&bytes, PASSPHRASE));
    manifest(&entries);
    assert!(entries.iter().any(|e| e.name == "workspace/notes.md" && e.body == b"a note that must not show"));

    let target = tmp.path().join("restored");
    for wrong in ["heron-marker-4712", "another one"] {
        let out = restore_locked(&target, &file, wrong);
        assert_refused(&out, "wrong passphrase: it doesn't open this file");
        assert!(!stderr(&out).contains(wrong), "and it isn't repeated");
        assert!(!target.exists(), "nothing was made");
    }
    let out = kwnt(&target).arg("restore").arg(&file).arg("--passphrase-file").arg(&passphrase).output().unwrap();
    assert!(out.status.success(), "{}", stderr(&out));
    assert_eq!(std::fs::read(target.join("workspace/notes.md")).unwrap(), b"a note that must not show");
    assert_eq!(count(&mut open(&target.join("kwnt.db")).await, "messages").await, 1);
    // From stdin, without a line ending
    let again = tmp.path().join("again");
    let out = restore_locked(&again, &file, PASSPHRASE);
    assert!(out.status.success(), "{}", stderr(&out));
}

/// Cut off or changed anywhere, a locked file is refused and the folder stays as it was.
#[tokio::test]
async fn a_locked_file_that_was_cut_off_or_changed_is_refused() {
    let tmp = tempfile::tempdir().unwrap();
    let (_dir, file, _) = locked(tmp.path()).await;
    let whole = std::fs::read(&file).unwrap();
    let mac = whole.windows(5).position(|w| w == b"\n--- ").unwrap() + 5;
    let header_end = mac + whole[mac..].iter().position(|b| *b == b'\n').unwrap() + 1;
    // After the header come 16 bytes, then pieces of 64 KiB with 16 bytes of seal each
    let first = header_end + 16;
    let piece = 64 * 1024 + 16;
    assert!(whole.len() > first + 3 * piece, "a few pieces long: {}", whole.len());
    let changed = |at: usize| {
        let mut bytes = whole.clone();
        bytes[at] ^= 1;
        bytes
    };
    let cases = [
        ("the last byte missing", whole[..whole.len() - 1].to_vec()),
        ("cut in a piece", whole[..first + 2 * piece + 1000].to_vec()),
        ("cut between two pieces", whole[..first + 2 * piece].to_vec()),
        ("cut after the first piece", whole[..first + piece].to_vec()),
        ("cut before the first piece", whole[..first].to_vec()),
        ("cut in the header", whole[..60].to_vec()),
        ("something added", [whole.as_slice(), b"x"].concat()),
        ("the first piece changed", changed(first + 100)),
        ("a piece in the middle changed", changed(first + piece + 5000)),
        ("the last piece changed", changed(whole.len() - 1)),
    ];
    let case = tmp.path().join("case.tar.age");
    for (name, bytes) in cases {
        std::fs::write(&case, bytes).unwrap();
        let empty = tmp.path().join("empty");
        std::fs::create_dir_all(&empty).unwrap();
        let out = restore_locked(&empty, &case, PASSPHRASE);
        println!("{name}: {}", stderr(&out).trim());
        // A change in the middle is found while the files are read, which names the file
        assert_refused(&out, if name.contains("middle") { "cut short" } else { CUT_SHORT });
        assert!(contents(&empty).is_empty(), "{name}: an empty folder is still empty");
        let missing = tmp.path().join("missing");
        assert_refused(&restore_locked(&missing, &case, PASSPHRASE), "cut short");
        assert!(!missing.exists(), "{name}: a folder that wasn't there still isn't");
    }
}

/// Refused before kwnt asks for a passphrase or uses any memory for one.
#[tokio::test]
async fn a_file_locked_another_way_is_refused_with_its_reason() {
    let tmp = tempfile::tempdir().unwrap();
    let (_dir, file, _) = locked(tmp.path()).await;
    let whole = std::fs::read(&file).unwrap();
    let at = whole.windows(4).position(|w| w == b" 17\n").unwrap();
    let work = |n: &[u8; 2]| [&whole[..at + 1], n, &whole[at + 3..]].concat();
    let zeros = "A".repeat(43);
    let key = format!("age-encryption.org/v1\n-> X25519 {zeros}\n{zeros}\n--- {zeros}\n{}", "x".repeat(200));
    let later = format!("age-encryption.org/v9\n-> scrypt {zeros}\n{zeros}\n--- {zeros}\n{}", "x".repeat(200));
    let cases = [
        ("asks for 512 MB", work(b"19"), "takes more memory than kwant allows (256 MB)"),
        ("asks for a terabyte", work(b"30"), "takes more memory than kwant allows (256 MB)"),
        ("locked with a key", key.into_bytes(), "locked with a key, not with a passphrase"),
        ("a later age", later.into_bytes(), "a newer format than this kwant can open"),
        ("a header without an end", [b"age-encryption.org/v1\n".as_slice(), &b"-> x\n".repeat(50_000)].concat(), CUT_SHORT),
    ];
    let case = tmp.path().join("case.age");
    for (name, bytes, why) in cases {
        std::fs::write(&case, bytes).unwrap();
        let missing = tmp.path().join("missing");
        let out = restore_locked(&missing, &case, PASSPHRASE);
        println!("{name}: {}", stderr(&out).trim());
        assert_refused(&out, why);
        assert!(!missing.exists(), "{name}: nothing was made");
    }
}

#[tokio::test]
async fn a_passphrase_is_asked_for_and_never_taken_from_the_command_line() {
    let tmp = tempfile::tempdir().unwrap();
    let (dir, file, passphrase) = locked(tmp.path()).await;
    let target = tmp.path().join("restored");
    // Nobody is at a terminal here
    let how = "pass --passphrase-file <file>, or --passphrase-file - to read it from stdin";
    assert_refused(&restore(&target, &file), how);
    let new = tmp.path().join("new.tar.age");
    let refused = |out: &Output, why: &str| {
        let err = stderr(out);
        assert!(!out.status.success() && err.lines().any(|l| l.starts_with("kwnt snapshot: ") && l.contains(why)), "{why:?} in {err}");
        assert!(!new.exists() && !tmp.path().join("new.tar.age.partial").exists(), "nothing was written");
    };
    refused(&kwnt(&dir).args(["snapshot", "--lock", "--out"]).arg(&new).output().unwrap(), how);
    let long = "long ".repeat(300);
    for (text, why) in [
        ("", "at least 8 characters"),
        ("seven77\n", "at least 8 characters"),
        ("two lines\nof it", "on one line"),
        (long.as_str(), "at most 1024 characters"),
    ] {
        std::fs::write(&passphrase, text).unwrap();
        refused(&locked_snapshot(&dir, &new, &passphrase), why);
    }
    for args in [vec!["snapshot", "--out", "x", "--passphrase", PASSPHRASE], vec!["restore", "x", "--passphrase", PASSPHRASE]] {
        let out = kwnt(&dir).args(&args).output().unwrap();
        assert_eq!(out.status.code(), Some(2), "no such flag: {}", stderr(&out));
    }

    // From stdin, logging everything
    let mut cmd = kwnt(&dir);
    cmd.args(["snapshot", "--passphrase-file", "-", "--out"]).arg(&new).env("RUST_LOG", "trace");
    let out = with_stdin(cmd, &format!("{PASSPHRASE}\n"));
    assert_snapshot_ok(&out);
    assert!(stderr(&out).lines().count() > 1, "logging was on");
    assert!(!stderr(&out).contains("heron-marker"), "{}", stderr(&out));
    manifest(&read_tar(&unlock(&std::fs::read(&new).unwrap(), PASSPHRASE)));
    let mut cmd = kwnt(&target);
    cmd.arg("restore").arg(&new).args(["--passphrase-file", "-"]).env("RUST_LOG", "trace");
    let out = with_stdin(cmd, PASSPHRASE);
    assert!(out.status.success(), "{}", stderr(&out));
    assert!(!stderr(&out).contains("heron-marker") && !String::from_utf8_lossy(&out.stdout).contains("heron-marker"));
}

#[tokio::test]
async fn a_locked_snapshot_in_the_data_folder_never_holds_itself() {
    let tmp = tempfile::tempdir().unwrap();
    let (dir, _, passphrase) = locked(tmp.path()).await;
    let out = dir.join("kwant.tar.age");
    // Twice: the second run finds the first one's file, which it replaces
    for _ in 0..2 {
        assert_snapshot_ok(&locked_snapshot(&dir, &out, &passphrase));
        let names: Vec<String> = read_tar(&unlock(&std::fs::read(&out).unwrap(), PASSPHRASE)).into_iter().map(|e| e.name).collect();
        assert!(!names.iter().any(|n| n.contains("kwant.tar")), "{names:?}");
    }
}

/// The unlocked copy of the database never goes to the disk the locked file goes to, so stopping
/// kwnt half way can't leave the saved keys there.
#[tokio::test]
async fn a_locked_snapshot_that_is_stopped_leaves_no_copy_next_to_the_file() {
    let tmp = tempfile::tempdir().unwrap();
    let [dir, usb, temp] = ["data", "usb", "temp"].map(|n| tmp.path().join(n));
    for d in [&dir, &usb, &temp] {
        std::fs::create_dir(d).unwrap();
    }
    let passphrase = tmp.path().join("passphrase.txt");
    std::fs::write(&passphrase, PASSPHRASE).unwrap();
    // Held by another program, so the copy is begun and can't get on until kwnt is stopped
    let mut db = SqliteConnectOptions::new().filename(dir.join("kwnt.db")).create_if_missing(true).connect().await.unwrap();
    for sql in ["CREATE TABLE notes (text TEXT)", "BEGIN EXCLUSIVE"] {
        sqlx::query(sql).execute(&mut db).await.unwrap();
    }
    let copies = |d: &Path| -> Vec<PathBuf> {
        let paths = std::fs::read_dir(d).unwrap().map(|e| e.unwrap().path());
        paths.filter(|p| p.file_name().unwrap().to_string_lossy().starts_with(".kwnt-snapshot-")).collect()
    };
    for out in [usb.join("kwant.tar.age"), PathBuf::from("-")] {
        let mut cmd = kwnt(&dir);
        cmd.arg("snapshot").arg("--passphrase-file").arg(&passphrase).arg("--out").arg(&out);
        cmd.env("TMPDIR", &temp).env("TMP", &temp).env("TEMP", &temp);
        let mut child = cmd.stdout(Stdio::null()).stderr(Stdio::piped()).spawn().unwrap();
        let end = Instant::now() + Duration::from_secs(60);
        while [&dir, &usb, &temp].iter().all(|d| copies(d).is_empty()) {
            let ended = child.try_wait().unwrap().is_some();
            if ended || Instant::now() > end {
                let _ = child.kill();
                panic!("{}: no copy was begun: {}", out.display(), stderr(&child.wait_with_output().unwrap()));
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        child.kill().unwrap();
        child.wait().unwrap();
        assert_eq!((copies(&usb), copies(&temp)), (vec![], vec![]), "{}", out.display());
        let left = copies(&dir);
        assert_eq!(left.len(), 1, "it was stopped during the copy, which is in the data folder");
        std::fs::remove_dir_all(&left[0]).unwrap();
    }
}

/// Some systems store an accented letter as one character, others as the letter and its accent.
/// The copy goes into the data folder, whose disk a running kwant needs too.
#[cfg(unix)]
#[test]
fn a_locked_snapshot_without_room_for_its_copy_says_so_and_writes_nothing() {
    let tmp = tempfile::tempdir().unwrap();
    let (dir, passphrase) = (tmp.path().join("data"), tmp.path().join("passphrase"));
    std::fs::create_dir(&dir).unwrap();
    std::fs::write(&passphrase, PASSPHRASE).unwrap();
    // Bigger than any disk these tests run on, and takes no room itself
    std::fs::File::create(dir.join("kwnt.db")).unwrap().set_len(4 << 40).unwrap();
    let names = |folder: &Path| {
        let mut names: Vec<_> = std::fs::read_dir(folder).unwrap().map(|e| e.unwrap().file_name()).collect();
        names.sort();
        names
    };
    for to in [tmp.path().join("kwant.tar.age"), PathBuf::from("-")] {
        let out = locked_snapshot(&dir, &to, &passphrase);
        assert_eq!(out.status.code(), Some(1), "{}", stderr(&out));
        // Word for word what "Export everything" answers
        let why = "kwnt snapshot: Not enough free disk space to export: kwant needs room for a copy of its database.";
        assert_eq!(stderr(&out).trim_end().lines().last(), Some(why));
        assert!(out.stdout.is_empty());
        assert_eq!(names(&dir), ["kwnt.db"], "no copy was started");
        assert_eq!(names(tmp.path()), ["data", "passphrase"], "no file, whole or partial");
    }
}

#[tokio::test]
async fn a_passphrase_with_accents_opens_however_it_was_typed() {
    let tmp = tempfile::tempdir().unwrap();
    let (dir, db) = data_dir(tmp.path()).await;
    drop(db);
    let (file, passphrase) = (tmp.path().join("kwant.tar.age"), tmp.path().join("passphrase.txt"));
    let (one, two) = ("\u{fc}ber den See", "u\u{308}ber den See");
    for (locked_with, opened_with) in [(one, two), (two, one)] {
        std::fs::write(&passphrase, locked_with).unwrap();
        assert_snapshot_ok(&locked_snapshot(&dir, &file, &passphrase));
        let target = tmp.path().join(format!("restored-{}", locked_with.len()));
        let out = restore_locked(&target, &file, opened_with);
        assert!(out.status.success(), "{locked_with:?}, then {opened_with:?}: {}", stderr(&out));
        // The form in the file is the short one, which other age tools get from most keyboards
        manifest(&read_tar(&unlock(&std::fs::read(&file).unwrap(), one)));
    }
    // Letters count, not the pieces they come in
    let syllable = "\u{1112}\u{1161}\u{11ab}";
    std::fs::write(&passphrase, syllable.repeat(1024)).unwrap();
    assert_snapshot_ok(&locked_snapshot(&dir, &file, &passphrase));
    for (text, why) in [("e\u{301}".repeat(4), "at least 8 characters"), (syllable.repeat(1025), "at most 1024 characters")] {
        std::fs::write(&passphrase, text).unwrap();
        let out = locked_snapshot(&dir, &file, &passphrase);
        assert!(!out.status.success() && stderr(&out).contains(why), "{why:?} in {}", stderr(&out));
    }
}

// ---- KWNT_SCHEDULER=off ----

struct Server {
    cmd: Command,
    child: Child,
    log: PathBuf,
    db: PathBuf,
    port: u16,
    routine: String,
    _tmp: tempfile::TempDir,
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Server {
    /// Stopped the hard way, then started again the same way, with `between` in the middle.
    async fn restart(&mut self, between: impl FnOnce()) {
        self.child.kill().unwrap();
        self.child.wait().unwrap();
        between();
        self.child = self.cmd.spawn().unwrap();
        self.healthy().await;
    }

    fn log(&self) -> String {
        std::fs::read_to_string(&self.log).unwrap_or_default()
    }

    /// The routine's runs and the chat's lines, as the server left them.
    async fn did(&self) -> (i64, i64) {
        let mut conn = open(&self.db).await;
        let runs = sqlx::query_scalar("SELECT COUNT(*) FROM routine_runs WHERE routine_id = ?").bind(&self.routine).fetch_one(&mut conn).await.unwrap();
        (runs, count(&mut conn, "messages").await)
    }

    async fn healthy(&mut self) {
        let client = reqwest::Client::builder().no_proxy().timeout(Duration::from_secs(5)).build().unwrap();
        let end = Instant::now() + Duration::from_secs(60);
        loop {
            if client.get(format!("http://127.0.0.1:{}/api/health", self.port)).send().await.is_ok_and(|r| r.status() == 200) {
                return;
            }
            assert!(self.child.try_wait().unwrap().is_none() && Instant::now() < end, "kwnt didn't start\n{}", self.log());
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
    }
}

fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port()
}

/// A kwant with a routine that came due a minute ago and a reply a stop cut off.
async fn serve(scheduler: Option<&str>) -> Server {
    serve_with(scheduler, None).await
}

async fn serve_with(scheduler: Option<&str>, log_level: Option<&str>) -> Server {
    let tmp = tempfile::tempdir().unwrap();
    let (dir, db) = data_dir(tmp.path()).await;
    let bot = NewKwant {
        name: "Ana".into(),
        title: "Tester".into(),
        persona_prompt: String::new(),
        soul: String::new(),
        avatar_sprite: "s".into(),
        driver_type: "cli".into(),
        preferred_model: "codex".into(),
    };
    let bot = db.create_kwant(&SpaceId::default_space(), &bot).await.unwrap();
    let due = chrono::Utc::now() - chrono::Duration::minutes(1);
    let routine = NewRoutine {
        kwant_id: bot.id.clone(),
        name: "Morning briefing".into(),
        instructions: "Say hello".into(),
        schedule: json!({"type": "once", "at": due}).to_string(),
        enabled: true,
        next_run_at: Some(due),
        ..Default::default()
    };
    let routine = db.create_routine(&routine).await.unwrap().id;
    db.add_running_turn(&RunningTurn {
        turn_id: "t1".into(),
        kwant_id: bot.id.clone(),
        kwant_name: bot.name.clone(),
        channel_id: None,
        direct_kwant_id: Some(bot.id.clone()),
        thread_id: None,
        started_at: due,
        asks: Some(true),
        prompt: None,
        steps: None,
        resumed: None,
    })
    .await
    .unwrap();
    drop(db);

    let (log, port) = (tmp.path().join("serve.log"), free_port());
    let out = std::fs::File::create(&log).unwrap();
    let mut cmd = kwnt(&dir);
    cmd.args(["serve", "--no-laya"])
        .env("HOME", tmp.path())
        .env("KWNT_HOST", "127.0.0.1")
        .env("KWNT_PORT", port.to_string())
        .env("KWNT_POCKET_PORT", free_port().to_string())
        .env("KWNT_BROWSER_CDP_URL", "http://127.0.0.1:9")
        .env("KWNT_UPDATE_CHECK", "off")
        .env_remove("KWNT_DOMAIN")
        .stdout(out.try_clone().unwrap())
        .stderr(out);
    if let Some(v) = scheduler {
        cmd.env("KWNT_SCHEDULER", v);
    }
    if let Some(v) = log_level {
        cmd.env("RUST_LOG", v);
    }
    let mut server = Server { child: cmd.spawn().unwrap(), cmd, log, db: dir.join("kwnt.db"), port, routine, _tmp: tmp };
    server.healthy().await;
    server
}

#[tokio::test]
async fn with_the_scheduler_off_a_due_routine_never_runs() {
    // The quiet one is up before the others start, so it had longer than they need
    let quiet = serve(Some("off")).await;
    // Unset, or any other value: as always
    for value in [None, Some("0")] {
        let usual = serve(value).await;
        let end = Instant::now() + Duration::from_secs(60);
        while usual.did().await.0 == 0 {
            assert!(Instant::now() < end, "{value:?}: the due routine never ran\n{}", usual.log());
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
        assert!(usual.did().await.1 > 0, "{value:?}: the cut-off reply is said in the chat");
        assert!(!usual.log().contains("KWNT_SCHEDULER=off"), "{}", usual.log());
    }
    assert_eq!(quiet.did().await, (0, 0), "no run and nothing new in the chat\n{}", quiet.log());
    assert_eq!(quiet.log().matches("KWNT_SCHEDULER=off").count(), 1, "one clear line: {}", quiet.log());
}

// ---- "Export everything" ----

/// Over a real connection, with everything logged: the file restores, and the passphrase is in no
/// line of the log, whether the export went through or was refused.
#[tokio::test]
async fn an_export_from_a_running_kwant_restores_and_logs_no_passphrase() {
    let server = serve_with(Some("off"), Some("trace")).await;
    let dir = server.db.parent().unwrap().to_path_buf();
    let token = std::fs::read_to_string(dir.join("api-token")).unwrap().trim().to_string();
    let client = reqwest::Client::builder().no_proxy().timeout(Duration::from_secs(120)).build().unwrap();
    let ask = |body: Value| {
        client.post(format!("http://127.0.0.1:{}/api/export/everything", server.port)).bearer_auth(&token).json(&body).send()
    };
    let refused = ask(json!({ "passphrase": PASSPHRASE, "no_passphrase": true })).await.unwrap();
    assert_eq!(refused.status(), 400);
    let refused = ask(json!({ "passphrase": [PASSPHRASE] })).await.unwrap();
    assert_eq!(refused.status(), 400);
    let answer = ask(json!({ "passphrase": PASSPHRASE })).await.unwrap();
    assert_eq!(answer.status(), 200);
    let file = server.log.with_file_name("kwant.tar.age");
    std::fs::write(&file, answer.bytes().await.unwrap()).unwrap();

    let target = server.log.with_file_name("restored");
    let out = restore_locked(&target, &file, PASSPHRASE);
    assert!(out.status.success(), "{}", stderr(&out));
    assert!(target.join("api-token").is_file(), "with the keys");
    let log = server.log();
    assert!(log.contains("TRACE"), "everything was logged");
    let line = log.lines().find(|l| l.contains("heron-marker"));
    assert_eq!(line, None, "the passphrase is in the log");
}

/// Pulling the plug during an export leaves an open copy of the database. The next start removes
/// it, however new it is: nothing else would until the next export a day later.
#[tokio::test]
async fn a_start_removes_the_copy_a_stopped_export_left() {
    let mut server = serve(Some("off")).await;
    let dir = server.db.parent().unwrap().to_path_buf();
    let (left, other) = (dir.join(".kwnt-snapshot-left"), dir.join("workspace").join(".kwnt-snapshot-mine"));
    server
        .restart(|| {
            for folder in [&left, &other] {
                std::fs::create_dir_all(folder).unwrap();
                std::fs::copy(dir.join("kwnt.db"), folder.join("kwnt.db")).unwrap();
            }
        })
        .await;
    assert!(!left.exists(), "the copy is still there\n{}", server.log());
    assert!(other.join("kwnt.db").is_file(), "only kwant's own copies, right in the data folder");
}
