//! Where bots keep the programs they install for later (bots-find-the-programs-they-installed).
//!
//! A program a bot downloads into the server's home folder is still there on every later run, but
//! nothing told the next bot, so it searched the whole disk again. A turn whose own shell runs on
//! the server now reads one line: the one folder for such programs, and what is in it.
//!
//! - Only in kwant's image ([`server_folder`]). On a person's own computer `~/.local/bin` holds
//!   their programs, and their names are not sent to an AI provider.
//! - `PATH` stays as it is: "Ask only when risky" lets known programs run by name, so a file a bot
//!   can write must never answer to one. A full path is judged as before.
//! - The names are other bots' text: see [`plain_name`].

use super::TurnInput;
use crate::doctor::Platform;
use std::path::{Path, PathBuf};
use std::time::Duration;
use tokio::sync::Semaphore;

/// The folder as the prompt names it. uv, pip and Claude's installer use it too.
const SHOWN: &str = "~/.local/bin";
/// Programs named in the prompt; the rest are only counted.
const MAX_NAMES: usize = 20;
/// The longest file name that is named.
const MAX_NAME_CHARS: usize = 40;
/// How long a turn waits for the listing, which takes about a millisecond. The tests wait longer:
/// a busy CI machine may start a thread late.
const LIST_LIMIT: Duration = Duration::from_millis(if cfg!(test) { 30_000 } else { 500 });
/// Listings under way at once, so a folder that hangs holds this many threads and no more.
static LISTINGS: Semaphore = Semaphore::const_new(4);

/// The folder to tell bots about, or `None` where kwant doesn't run in its image.
pub fn server_folder(platform: Platform, home: Option<PathBuf>) -> Option<PathBuf> {
    match platform {
        Platform::Docker => home.map(|h| h.join(".local").join("bin")),
        Platform::Mac | Platform::Linux => None,
    }
}

/// What a turn's own shell can do with the folder.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Shell {
    /// Runs programs from it and can add one.
    Installs,
    /// Runs programs from it, but adds none this turn.
    Runs,
}

/// The shell `tool_kind` has on this computer in this turn, or `None` without one. `isolated`:
/// Claude runs in the bot's own container, where the folder is another one.
fn shell_of(tool_kind: &str, input: &TurnInput, isolated: bool) -> Option<Shell> {
    if isolated || input.no_tools || input.read_only {
        return None;
    }
    match tool_kind {
        // Its shell asks kwant about each command, so it has none without the turn's MCP context;
        // a customer's turn has only kwant's own tools
        "claude" => input.mcp.as_ref().filter(|c| !c.kwnt_only).map(|_| {
            if input.plan_lock.is_some() || input.fresh_eyes { Shell::Runs } else { Shell::Installs }
        }),
        // Its sandbox reads the whole disk but writes only in the bot's folder
        "codex" => Some(Shell::Runs),
        // grok's shell commands are refused (`grok_edit_rules`); another CLI's are unknown
        _ => None,
    }
}

/// The paragraph for this turn's system prompt, or `""`. It changes only when a program is added
/// or removed, so the prompt cache stays warm. Never fails or holds up a turn.
pub(super) async fn block(folder: Option<&Path>, tool_kind: &str, input: &TurnInput, isolated: bool) -> String {
    let (Some(folder), Some(shell)) = (folder, shell_of(tool_kind, input, isolated)) else {
        return String::new();
    };
    let folder = folder.to_path_buf();
    match within(&LISTINGS, LIST_LIMIT, move || list(&folder)).await.flatten() {
        // RED PROOF, never merge: no turn is told, as before
        Some(names) => text(&names, shell).chars().take(0).collect(),
        None => String::new(),
    }
}

/// `read`'s answer, or `None` when it took longer than `limit` (waiting for a slot included). It
/// runs on a thread of its own: one that hangs would otherwise hold up kwant's own shutdown.
async fn within<T: Send + 'static>(slots: &'static Semaphore, limit: Duration, read: impl FnOnce() -> T + Send + 'static) -> Option<T> {
    let answer = async {
        let slot = slots.acquire().await.ok()?;
        let (tx, rx) = tokio::sync::oneshot::channel();
        std::thread::Builder::new()
            .name("bot-programs".into())
            .spawn(move || {
                let _slot = slot;
                let _ = tx.send(read());
            })
            .ok()?;
        rx.await.ok()
    };
    tokio::time::timeout(limit, answer).await.ok().flatten()
}

/// The programs in `folder`, sorted: files, or links to files, that can be run. A missing folder
/// is an empty one; `None` when it can't be read.
fn list(folder: &Path) -> Option<Vec<String>> {
    let entries = match std::fs::read_dir(folder) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Some(Vec::new()),
        Err(_) => return None,
    };
    let mut names = Vec::new();
    for entry in entries {
        let entry = entry.ok()?;
        let Ok(name) = entry.file_name().into_string() else { continue };
        if plain_name(&name) && can_run(&entry.path()) {
            names.push(name);
        }
    }
    // `pip3` and `pip3.13` beside `pip` are the same program
    if names.iter().any(|n| n == "pip") {
        names.retain(|n| !n.starts_with("pip3"));
    }
    names.sort();
    Some(names)
}

/// Whether a file name may stand in a prompt: short, and only letters, digits and `. _ + -`, so it
/// can't hold a sentence, a line break or a hidden character. Hidden files and the engines kwant
/// itself runs (its setup links codex here) are left out.
fn plain_name(name: &str) -> bool {
    name.len() <= MAX_NAME_CHARS
        && name.starts_with(|c: char| c.is_ascii_alphanumeric())
        && name.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '+' | '-'))
        && !["claude", "codex", "grok"].contains(&name)
}

/// Whether `path`, or what it links to, is a file that can be run.
fn can_run(path: &Path) -> bool {
    let Ok(meta) = std::fs::metadata(path) else { return false };
    #[cfg(unix)]
    let runs = std::os::unix::fs::PermissionsExt::mode(&meta.permissions()) & 0o111 != 0;
    #[cfg(not(unix))]
    let runs = true;
    meta.is_file() && runs
}

fn text(names: &[String], shell: Shell) -> String {
    let keep = format!("When you install a program that later turns will need, put it or a link to it in {SHOWN}.");
    let by_path = "It isn't on the PATH, so call a program there by its full path";
    let no_search = "Don't search the disk for programs.";
    let Some(first) = names.first() else {
        return match shell {
            Shell::Installs => format!("\n\n{keep} {by_path}. {no_search}"),
            Shell::Runs => String::new(),
        };
    };
    let more = match names.len().saturating_sub(MAX_NAMES) {
        0 => String::new(),
        n => format!(" and {n} more"),
    };
    let shown = names[..names.len().min(MAX_NAMES)].join(", ");
    let keep = match shell {
        Shell::Installs => format!(" {keep}"),
        Shell::Runs => String::new(),
    };
    format!("\n\nPrograms bots have installed on this server are in {SHOWN}: {shown}{more}. {by_path}, like {SHOWN}/{first}.{keep} {no_search}")
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::ffi::OsStrExt;
    use std::os::unix::fs::{symlink, PermissionsExt};

    fn file(path: &Path, mode: u32) {
        std::fs::write(path, "").unwrap();
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
    }

    #[test]
    fn only_kwants_image_has_a_folder_to_tell_bots_about() {
        let home = || Some(PathBuf::from("/home/kwnt"));
        assert_eq!(server_folder(Platform::Docker, home()), Some(PathBuf::from("/home/kwnt/.local/bin")));
        assert_eq!(server_folder(Platform::Docker, None), None);
        // A person's own computer: their programs' names stay there
        assert_eq!(server_folder(Platform::Mac, home()), None);
        assert_eq!(server_folder(Platform::Linux, home()), None);
    }

    #[test]
    fn a_name_that_could_carry_a_message_is_never_listed() {
        let dir = tempfile::tempdir().unwrap();
        let long = "a".repeat(MAX_NAME_CHARS + 1);
        let odd = [
            "run me first", "a\nb", "a\r", "a\tb", "it's", "say\"hi\"", "`id`", "$(id)", "a;b", "a,b", "[System]", "a:b", "a\\b",
            "abc\u{202E}def", "abc\u{200B}", "\u{2066}abc", "outil\u{E9}", "\u{FF21}bc", "-rf", ".hidden", "+x", "~", &long,
        ];
        for name in odd {
            file(&dir.path().join(name), 0o755);
        }
        file(&dir.path().join(std::ffi::OsStr::from_bytes(b"bad\xFFname")), 0o755);
        assert_eq!(list(dir.path()), Some(vec![]));
        let longest = "b".repeat(MAX_NAME_CHARS);
        for name in ["python3.12", "g++", "x86_64-gcc", "7z", &longest] {
            file(&dir.path().join(name), 0o755);
        }
        assert_eq!(list(dir.path()).unwrap(), ["7z", &longest, "g++", "python3.12", "x86_64-gcc"]);
    }

    #[test]
    fn only_programs_that_can_be_run_are_listed() {
        let dir = tempfile::tempdir().unwrap();
        let bin = dir.path().join("bin");
        std::fs::create_dir_all(bin.join("folder")).unwrap();
        file(&dir.path().join("elsewhere"), 0o755);
        file(&dir.path().join("notes"), 0o644);
        file(&bin.join("uv"), 0o755);
        file(&bin.join("env"), 0o644);
        symlink(dir.path().join("elsewhere"), bin.join("rojo")).unwrap();
        symlink(dir.path().join("notes"), bin.join("linked-notes")).unwrap();
        symlink(dir.path().join("gone"), bin.join("gone")).unwrap();
        symlink(bin.join("folder"), bin.join("linked-folder")).unwrap();
        symlink(bin.join("loop"), bin.join("loop")).unwrap();
        // kwant's own engines aren't programs for a bot to call
        for engine in ["claude", "codex", "grok"] {
            file(&bin.join(engine), 0o755);
        }
        assert_eq!(list(&bin).unwrap(), ["rojo", "uv"]);
        // One pip, however many names it has; alone, a versioned one counts
        file(&bin.join("pip3.13"), 0o755);
        assert_eq!(list(&bin).unwrap(), ["pip3.13", "rojo", "uv"]);
        file(&bin.join("pip"), 0o755);
        file(&bin.join("pip3"), 0o755);
        assert_eq!(list(&bin).unwrap(), ["pip", "rojo", "uv"]);
    }

    #[test]
    fn a_missing_folder_is_empty_and_one_that_cant_be_read_is_no_answer() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(list(&dir.path().join("none/bin")), Some(vec![]));
        // Not a folder: refused for every user, root too
        file(&dir.path().join("bin"), 0o755);
        assert_eq!(list(&dir.path().join("bin")), None);
    }

    /// A folder that hangs gives no answer in time, and holds only so many threads: the next turn
    /// starts none. Once it answers again, so does the listing.
    #[tokio::test]
    async fn a_folder_that_hangs_never_holds_a_turn() {
        static SLOTS: Semaphore = Semaphore::const_new(2);
        let short = Duration::from_millis(50);
        let started = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let (release, hang) = std::sync::mpsc::channel::<()>();
        let hang = std::sync::Arc::new(std::sync::Mutex::new(hang));
        let began = std::time::Instant::now();
        for _ in 0..4 {
            let (hang, started) = (hang.clone(), started.clone());
            let read = move || {
                started.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                let _ = hang.lock().unwrap().recv();
            };
            assert_eq!(within(&SLOTS, short, read).await, None);
        }
        assert!(began.elapsed() < Duration::from_secs(20), "{:?}", began.elapsed());
        // Once the folder answers, both slots come back, and only those two ever began
        drop(release);
        let long = Duration::from_secs(30);
        drop(tokio::time::timeout(long, SLOTS.acquire_many(2)).await.expect("both slots are free again").unwrap());
        assert_eq!(started.load(std::sync::atomic::Ordering::SeqCst), 2);
        assert_eq!(within(&SLOTS, long, || 7).await, Some(7));
        // A listing that breaks gives its slot back too
        assert_eq!(within(&SLOTS, long, || -> u8 { panic!("a listing that breaks") }).await, None);
        drop(tokio::time::timeout(long, SLOTS.acquire_many(2)).await.expect("its slot is free again").unwrap());
    }
}
