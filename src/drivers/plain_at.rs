//! An `@` in a prompt stays plain text. Some agent CLIs treat an `@` before a path as their own
//! shorthand; kwant's prompts are text, so such an `@` gets an invisible U+200B on both sides.
//! Both are needed: Claude Code goes by the character before the `@`, Grok by the one after it.
//! An `@` after an ASCII letter or digit (a mail address) is no shorthand and is never touched.

use std::collections::HashMap;
use std::path::{is_separator as is_folder_separator, Component, Path, PathBuf, Prefix};

/// What keeps an `@` plain text: a zero-width space.
pub const PLAIN: char = '\u{200B}';

/// How many paths one prompt may look up on disk; after that, every `@` counts as naming one.
const MAX_LOOKUPS: usize = 200;

/// A longer word or quote counts as naming something, without a look-up.
const MAX_NAME: usize = 4096;

/// How many bytes of names one prompt may have read; after that, every `@` counts as naming one.
/// Text full of `@` with no spaces would otherwise be read again from each of them.
const MAX_READ: usize = 1024 * 1024;

/// Windows' answer for a name no file can have there, like one with a `"` in it.
const ERROR_INVALID_NAME: i32 = 123;

/// Rust counts this character as white space, JavaScript doesn't. (U+FEFF is the other way round;
/// no other character differs.)
const NEXT_LINE: char = '\u{85}';

/// Which `@` get the character.
pub enum Which<'a> {
    Every,
    /// Only an `@` that names something that exists. Other text with an `@` (pasted code, a
    /// teammate's handle) stays byte for byte, because a bot may copy it into a file.
    /// `folder` is where the CLI runs, `home` what it reads `~` as.
    Named { folder: &'a Path, home: Option<&'a Path> },
}

/// `text` with [`PLAIN`] before and after each `@` that `which` covers, and inside each later `..`
/// of the name behind it (`x/../note.txt`), which would otherwise take the character away again.
pub fn plain_at(text: &str, which: Which<'_>) -> String {
    plain_at_with(text, which, |path| match std::fs::metadata(path) {
        Ok(_) => true,
        // No permission, say, still means something is there
        Err(e) => !(e.kind() == std::io::ErrorKind::NotFound || (cfg!(windows) && e.raw_os_error() == Some(ERROR_INVALID_NAME))) || differs_by_program(path),
    })
}

fn plain_at_with(text: &str, which: Which<'_>, exists: impl FnMut(&Path) -> bool) -> String {
    let mut names = match which {
        Which::Every => None,
        Which::Named { folder, home } => {
            let real = text.contains('@').then(|| real_folder(folder)).flatten();
            Some(Names { folder, real, home, exists, seen: HashMap::new(), read: 0 })
        }
    };
    let mut out = String::with_capacity(text.len());
    let mut before = None;
    // In the word after an `@` that got the character, or in the space before that word
    let (mut in_name, mut in_word) = (false, false);
    for (i, c) in text.char_indices() {
        let mail = before.is_some_and(|b: char| b.is_ascii_alphanumeric());
        let after = &text[i + c.len_utf8()..];
        if c == '@' && !mail && names.as_mut().is_none_or(|n| n.named_by(after)) {
            if !out.ends_with(PLAIN) {
                out.push(PLAIN);
            }
            out.push(c);
            if !after.starts_with(PLAIN) {
                out.push(PLAIN);
            }
            (in_name, in_word) = (true, false);
        } else {
            if c.is_whitespace() {
                in_name &= !in_word;
            } else {
                in_word = true;
            }
            if in_name && c == '.' && (out.ends_with("/.") || out.ends_with("\\.")) {
                out.push(PLAIN);
            }
            out.push(c);
        }
        before = Some(c);
    }
    out
}

fn is_separator(c: char) -> bool {
    matches!(c, '/' | '\\')
}

/// White space to each of the CLIs.
fn is_space(c: char) -> bool {
    c.is_whitespace() && c != NEXT_LINE
}

fn is_letter(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

fn is_word(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

struct Names<'a, F> {
    folder: &'a Path,
    /// Where `folder` really is, when a link leads there.
    real: Option<PathBuf>,
    home: Option<&'a Path>,
    exists: F,
    seen: HashMap<PathBuf, bool>,
    read: usize,
}

impl<F: FnMut(&Path) -> bool> Names<'_, F> {
    /// Whether what follows an `@` names something that exists.
    fn named_by(&mut self, after: &str) -> bool {
        if self.seen.len() >= MAX_LOOKUPS || self.read >= MAX_READ {
            return true;
        }
        // A U+0085 in front is part of the name to one program and space to another
        let (after, later) = (after.trim_start_matches(is_space), after.trim_start());
        self.starts(after) || (later.len() < after.len() && self.starts(later))
    }

    /// Whether `text` starts with a name, in quotes or not.
    fn starts(&mut self, text: &str) -> bool {
        let Some(quoted) = text.strip_prefix('"') else { return self.word(text) };
        if self.quote(quoted) || self.word(quoted) {
            return true;
        }
        // The quote can also be part of a name of signs only
        let Some(word) = self.up_to(text, is_space) else { return true };
        !word.contains(is_letter) && self.signs(word)
    }

    /// The start of `text` up to the first character `ends` picks, or all of it; `None` when that
    /// is longer than [`MAX_NAME`].
    fn up_to<'t>(&mut self, text: &'t str, ends: impl Fn(char) -> bool) -> Option<&'t str> {
        let end = text.char_indices().find(|(i, c)| *i > MAX_NAME || ends(*c)).map_or(text.len(), |(i, _)| i);
        self.read += end;
        (end <= MAX_NAME).then(|| &text[..end])
    }

    /// Everything up to the closing quote, and that cut before each `#`.
    fn quote(&mut self, text: &str) -> bool {
        let Some(inner) = self.up_to(text, |c| c == '"') else { return true };
        if inner.len() == text.len() {
            return false; // no closing quote
        }
        // As JavaScript trims it
        let inner = inner.trim_matches(|c| is_space(c) || c == '\u{feff}');
        self.path(inner) || inner.match_indices('#').any(|(i, _)| self.path(&inner[..i]))
    }

    /// The word up to the next space, and that cut at the first U+0085.
    fn word(&mut self, text: &str) -> bool {
        // Before the word's end is looked for, so a long run of these stays cheap
        if starts_like_a_share(text) {
            return true;
        }
        let Some(word) = self.up_to(text, is_space) else { return true };
        self.name(word) || word.split_once(NEXT_LINE).is_some_and(|(start, _)| self.name(start))
    }

    /// The word, the word without the punctuation it ends in, and the word cut before each
    /// character a name rarely has. A `.`, `-`, `/` or `\` inside the word is part of the name
    /// (`app.route` is not `app`).
    fn name(&mut self, word: &str) -> bool {
        let Some(first) = word.find(is_letter) else { return self.signs(word) };
        if self.path(word) || self.path(word.trim_end_matches(|c| !is_word(c))) {
            return true;
        }
        let mut rest = word.char_indices().peekable();
        while let Some((i, c)) = rest.next() {
            let inside = matches!(c, '.' | '-' | '/' | '\\') && rest.peek().is_some_and(|(_, next)| is_word(*next));
            if i > first && !is_word(c) && !inside && self.path(&word[..i]) {
                return true;
            }
            // Signs with only a line range behind them: `---#L1`, `---:1-1`
            if i < first && matches!(c, '#' | ':') && self.signs(&word[..i]) {
                return true;
            }
        }
        false
    }

    /// A word without a letter or digit (`---`, an emoji) is a name only as a whole, so a line of
    /// signs costs one look-up.
    fn signs(&mut self, word: &str) -> bool {
        // Windows leaves out dots at the end of a name, so there `...` is the folder itself
        let is_folder = |part: &str| matches!(part, "" | "." | "..") || (cfg!(windows) && part.chars().all(|c| c == '.'));
        if word.split(is_folder_separator).all(is_folder) {
            return false;
        }
        if word.split(is_separator).all(|part| part == "~" || is_folder(part)) {
            // Not the home folder, which is no file, but something with that name
            return self.in_folder(word);
        }
        self.path(word)
    }

    /// Whether `name` exists, read the way the CLIs read it.
    fn path(&mut self, name: &str) -> bool {
        if name.is_empty() {
            return false;
        }
        if starts_like_a_share(name) {
            return true;
        }
        if let (Some(rest), Some(home)) = (name.strip_prefix('~'), self.home) {
            if (rest.is_empty() || rest.starts_with(is_separator)) && self.either(home.join(rest.trim_start_matches(is_separator))) {
                return true;
            }
        }
        // Also after a `~`, which not every program reads as the home folder
        self.in_folder(name) || self.on_drive(name) || (cfg!(windows) && drive_path(name).is_some_and(|p| self.look_up(p)))
    }

    /// Whether `name` exists from the bot's folder, as that is given or from where it really is:
    /// `../note.txt` shortened is another file from each. A name that stays inside the folder is
    /// the same file either way and costs no second look-up.
    fn in_folder(&mut self, name: &str) -> bool {
        let given = self.folder.join(name);
        let from_real = self.real.as_ref().and_then(|real| {
            let (given, path) = (shortened(&given), shortened(&real.join(name)));
            let same = matches!((given.strip_prefix(self.folder), path.strip_prefix(real)), (Ok(a), Ok(b)) if a == b);
            (!same).then_some(path)
        });
        self.either(given) || from_real.is_some_and(|p| self.look_up(p))
    }

    /// `C:note.txt` on Windows: `note.txt` in the folder a program is in on that drive, which is
    /// the bot's folder when that is on it. Other systems have no drives, so nothing matches there.
    fn on_drive(&mut self, name: &str) -> bool {
        let mut chars = name.chars();
        let (Some(drive), Some(':')) = (chars.next(), chars.next()) else { return false };
        let rest = chars.as_str();
        let here = [Some(self.folder), self.real.as_deref()].into_iter().flatten().any(|f| is_on_drive(f, drive));
        here && !rest.starts_with(is_separator) && self.in_folder(rest)
    }

    /// Whether `path` exists, as written or shortened: `gone/../note.txt` is `note.txt` to a
    /// program that shortens a path before it opens it.
    fn either(&mut self, path: PathBuf) -> bool {
        let short = shortened(&path);
        (short != path && self.look_up(short)) || self.look_up(path)
    }

    fn look_up(&mut self, path: PathBuf) -> bool {
        if let Some(known) = self.seen.get(&path) {
            return *known;
        }
        if self.seen.len() >= MAX_LOOKUPS {
            return true;
        }
        let there = (self.exists)(&path);
        self.seen.insert(path, there);
        there
    }
}

/// `//server/share` or `\\server\share`: always counts and is never looked up, because it may
/// be on another computer.
fn starts_like_a_share(name: &str) -> bool {
    let mut chars = name.chars();
    chars.next().is_some_and(is_separator) && chars.next().is_some_and(is_separator)
}

/// Whether `path` goes through a folder each program has its own of, like `/proc/self` or
/// `/dev/fd`, by name or by a link. That kwant finds nothing there says nothing about the CLI.
/// The rest of `/proc` and `/dev` is the same for both, so `"@/dev/utils"` in code stays as it is.
#[cfg(unix)]
fn differs_by_program(path: &Path) -> bool {
    let parts = |p: &Path| p.components().rev().map(|c| PathBuf::from(c.as_os_str())).collect::<Vec<_>>();
    let (mut at, mut rest, mut links) = (PathBuf::new(), parts(path), 0);
    while let Some(part) = rest.pop() {
        match part.components().next() {
            Some(Component::ParentDir) => {
                at.pop();
                continue;
            }
            Some(Component::Normal(_)) => at.push(&part),
            Some(Component::RootDir) => {
                at = part;
                continue;
            }
            _ => continue,
        }
        if is_own_folder(&at) {
            return true;
        }
        match std::fs::read_link(&at) {
            // The same limit as Linux has
            Ok(_) if links == 40 => return true,
            Ok(target) => {
                links += 1;
                at.pop();
                rest.extend(parts(&target));
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return false,
            Err(_) => {} // no link
        }
    }
    false
}

#[cfg(not(unix))]
fn differs_by_program(_: &Path) -> bool {
    false
}

/// `/proc/self`, `/proc/thread-self`, `/proc/<number>` or `/dev/fd`.
#[cfg(unix)]
fn is_own_folder(path: &Path) -> bool {
    path == Path::new("/dev/fd")
        || path.strip_prefix("/proc").ok().and_then(Path::to_str).is_some_and(|p| {
            matches!(p, "self" | "thread-self") || (!p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))
        })
}

/// Where `folder` really is, when that differs from how it is written.
fn real_folder(folder: &Path) -> Option<PathBuf> {
    let real = std::fs::canonicalize(folder).ok()?;
    // Windows answers `\\?\C:\notes`, which is `C:\notes`
    let plain = real.to_str().and_then(|r| r.strip_prefix(r"\\?\")).filter(|r| r.as_bytes().get(1) == Some(&b':')).map(PathBuf::from);
    Some(plain.unwrap_or(real)).filter(|r| r != folder)
}

fn is_on_drive(folder: &Path, drive: char) -> bool {
    let Some(Component::Prefix(prefix)) = folder.components().next() else { return false };
    matches!(prefix.kind(), Prefix::Disk(d) | Prefix::VerbatimDisk(d) if char::from(d).eq_ignore_ascii_case(&drive))
}

/// `path` with each `..` taking away the part before it, without asking the disk.
fn shortened(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for part in path.components() {
        match part {
            Component::ParentDir => {
                out.pop();
            }
            Component::CurDir => {}
            other => out.push(other),
        }
    }
    out
}

/// `/c/notes` or `/cygdrive/c/notes`, as Git Bash and Cygwin write `C:/notes` on Windows.
fn drive_path(name: &str) -> Option<PathBuf> {
    let rest = ["/cygdrive/", "/mnt/", "/"].iter().find_map(|p| {
        let rest = name.strip_prefix(p)?;
        let mut chars = rest.chars();
        let drive = chars.next().is_some_and(|c| c.is_ascii_alphabetic());
        (drive && matches!(chars.next(), None | Some('/'))).then_some(rest)
    })?;
    Some(PathBuf::from(format!("{}:/{}", &rest[..1], rest[1..].trim_start_matches(is_separator))))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An `@` that got the character.
    const AT: &str = "\u{200b}@\u{200b}";

    /// `text` as it was, whatever got the character.
    fn without(text: &str) -> String {
        text.replace(PLAIN, "")
    }

    /// A folder with `note.txt`, `my note.txt` and a folder `app`, and a home with `list.txt`.
    struct Place {
        dir: tempfile::TempDir,
    }

    impl Place {
        fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            for d in ["folder/app", "home"] {
                std::fs::create_dir_all(dir.path().join(d)).unwrap();
            }
            for f in ["folder/note.txt", "folder/my note.txt", "home/list.txt"] {
                std::fs::write(dir.path().join(f), "x").unwrap();
            }
            Self { dir }
        }

        fn folder(&self) -> PathBuf {
            self.dir.path().join("folder")
        }

        fn named(&self, text: &str) -> String {
            plain_at(text, Which::Named { folder: &self.folder(), home: Some(&self.dir.path().join("home")) })
        }
    }

    #[test]
    fn every_at_gets_the_character_except_in_a_mail_address() {
        let every = |t: &str| plain_at(t, Which::Every);
        assert_eq!(every("@a @@b (@c) \u{e9}@d _@e bob@example.com 7@f @"), format!("{AT}a {AT}@\u{200b}b ({AT}c) \u{e9}{AT}d _{AT}e bob@example.com 7@f {AT}"));
        assert_eq!(every("no at sign"), "no at sign");
        assert_eq!(every(""), "");
        // Text that already has it stays as it is
        assert_eq!(every(&every("@a (@b/../c)")), every("@a (@b/../c)"));
    }

    /// `x/../note.txt` is `note.txt` to a program that shortens it, whatever `x` holds.
    #[test]
    fn a_name_with_dots_that_lead_back_stays_plain() {
        let every = |t: &str| plain_at(t, Which::Every);
        assert_eq!(every("@x/../note.txt ../b"), format!("{AT}x/.\u{200b}./note.txt ../b"));
        assert_eq!(every("@ x\\y\\..\\..\\b ..\\c"), format!("{AT} x\\y\\.\u{200b}.\\.\u{200b}.\\b ..\\c"));
        assert_eq!(every("a/../b @c... d/../e"), format!("a/../b {AT}c... d/../e"));
        let place = Place::new();
        assert_eq!(place.named("@gone/../note.txt @gone/../gone.txt"), format!("{AT}gone/.\u{200b}./note.txt @gone/../gone.txt"));
    }

    #[test]
    fn an_at_that_names_something_in_the_folder_gets_the_character() {
        let place = Place::new();
        for name in [
            "note.txt", "./note.txt", "app", "app/", "app/../note.txt", "gone/../note.txt", "gone/x/../../note.txt", "note.txt/../note.txt",
            "\"my note.txt\"", "\" note.txt \"", "\"my note.txt#L1\"", "\"note.txt", " note.txt", "\n\n note.txt", "\u{a0}note.txt", "\".\"", "\"./\"",
        ] {
            let out = place.named(&format!("see @{name} ok"));
            assert!(out.starts_with(&format!("see {AT}")), "{name:?}: {out:?}");
            assert_eq!(without(&out), format!("see @{name} ok"));
        }
    }

    #[test]
    fn what_follows_the_name_makes_no_difference() {
        let place = Place::new();
        for end in [".", "...", ",", ")", ":", ";", "!", "-", "-,", "\\", "/", ":1-1", "#L1", "#L1-2.", "\u{4f60}\u{597d}", "\u{feff}", "\"", "'", "`", "**", "|x"] {
            assert_eq!(place.named(&format!("@note.txt{end} ok")), format!("{AT}note.txt{end} ok"), "{end:?}");
        }
    }

    #[test]
    fn a_name_by_home_or_full_path_gets_the_character() {
        let place = Place::new();
        for name in ["~/list.txt", "~//list.txt", "~/gone/../list.txt", "\"~/list.txt\"", "\"~\"", "\"~/\""] {
            let out = place.named(&format!("@{name}"));
            assert!(out.starts_with(AT), "{name}: {out:?}");
            assert_eq!(without(&out), format!("@{name}"));
        }
        let full = place.folder().join("note.txt").display().to_string();
        assert_eq!(place.named(&format!("@{full}")), format!("{AT}{full}"));
        assert_eq!(place.named("@~/gone.txt @~someone/list.txt"), "@~/gone.txt @~someone/list.txt");
    }

    #[test]
    fn other_text_with_an_at_stays_byte_for_byte() {
        let place = Place::new();
        for text in [
            "@app.route(\"/x\")\ndef page(): ...", "import { cn } from \"@/lib-of-ours/utils\"", "@media (min-width: 1px) {}", "hi @Pip, go",
            "bob@example.com bob@note.txt", "@gone.txt", "@", "@ ", "@. @.. @... @/", "@\"", "@\"\"", "@\u{200b}note.txt", "", "no at sign", "\u{1f600} @\u{1f600}",
        ] {
            assert_eq!(place.named(text), text);
        }
    }

    #[test]
    fn only_the_at_that_names_something_changes() {
        let place = Place::new();
        assert_eq!(place.named("@Pip @@note.txt @app.route @note.txt"), format!("@Pip @{AT}note.txt @app.route {AT}note.txt"));
    }

    #[test]
    fn a_path_that_starts_with_two_slashes_is_never_looked_up() {
        for name in ["//server/share", "\\\\server\\share", "/\\server", "\\/server", "\"//server/a b\"", " //server"] {
            let which = Which::Named { folder: Path::new("/folder"), home: None };
            let out = plain_at_with(&format!("@{name}"), which, |p| panic!("looked up {}", p.display()));
            assert_eq!(out, format!("{AT}{name}"));
        }
    }

    #[test]
    fn after_200_look_ups_every_at_gets_the_character() {
        let text: String = (0..1000).map(|i| format!("@gone{i} ")).collect();
        let mut asked = 0;
        let which = Which::Named { folder: Path::new("/folder"), home: None };
        let out = plain_at_with(&text, which, |_| {
            asked += 1;
            false
        });
        assert_eq!(asked, MAX_LOOKUPS);
        assert_eq!(out.matches(AT).count(), 1000 - MAX_LOOKUPS);
        assert!(out.starts_with("@gone0 ") && out.ends_with(&format!("{AT}gone999 ")));
        // The same name again is no new look-up
        let mut asked = 0;
        let which = Which::Named { folder: Path::new("/folder"), home: None };
        plain_at_with(&"@gone ".repeat(1000), which, |_| {
            asked += 1;
            false
        });
        assert_eq!(asked, 1);
    }

    /// Text that makes each `@` look at everything after it: bounded, whatever it holds.
    #[test]
    fn a_long_text_full_of_ats_ends_quickly() {
        let place = Place::new();
        let started = std::time::Instant::now();
        for piece in ["@", "@.", "@//", "@\"", "@ ", "@a", "@.a.", "@~", "@#", "@a/../"] {
            let text = piece.repeat(100_000 / piece.len());
            assert_eq!(without(&place.named(&text)), text, "{piece:?}");
        }
        assert!(started.elapsed() < std::time::Duration::from_secs(5), "{:?}", started.elapsed());
    }

    #[test]
    fn a_long_text_full_of_ats_and_signs_ends_quickly() {
        let place = Place::new();
        let started = std::time::Instant::now();
        for piece in ["@- ", "@\u{85}", "@\u{85}a ", "@/proc/", "@\"- "] {
            let text = piece.repeat(100_000 / piece.len());
            assert_eq!(without(&place.named(&text)), text, "{piece:?}");
        }
        assert!(started.elapsed() < std::time::Duration::from_secs(5), "{:?}", started.elapsed());
    }

    /// Each `text` in a folder with these files: the first `@` gets the character, nothing else changes.
    fn changes(files: &[&str], texts: &[&str]) {
        let place = Place::new();
        for f in files {
            std::fs::write(place.folder().join(f), "x").unwrap();
        }
        for text in texts {
            let out = place.named(text);
            assert!(out.starts_with(AT), "{text:?}: {out:?}");
            assert_eq!(without(&out), *text);
        }
    }

    /// `/proc/self/cwd` is this program's folder here, and the CLI's folder there.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_path_each_program_has_its_own_of_gets_the_character() {
        let up = "../".repeat(30);
        let texts = [
            "@/proc/self/cwd/note.txt ok", "@/proc/thread-self/cwd/note.txt", "@/proc/./self//cwd/note.txt", "@\"/proc/self/cwd/my note.txt\" ok",
            "@/proc/4194999/cwd/note.txt", "@/dev/fd/987/note.txt", "@/proc/self/cwd/note.txt, ok",
        ];
        changes(&[], &texts);
        changes(&[], &[&format!("@{up}proc/self/cwd/note.txt"), &format!("@~/{up}proc/self/cwd/note.txt")]);
    }

    /// Shortened, or as written, or only on the way: each is some program's reading.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_path_each_program_has_its_own_of_is_seen_through_dots() {
        let texts = [
            "@/proc/self/cwd/../../../gone-from-here.txt", "@/proc/sys/../self/cwd/../../../gone-from-here.txt",
            "@/tmp/../proc/self/cwd/../../../gone-from-here.txt", "@/gone/../proc/self/cwd/gone-from-here.txt",
        ];
        changes(&[], &texts);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_link_to_a_path_each_program_has_its_own_of_gets_the_character() {
        let place = Place::new();
        for (link, target) in [("here", "/proc/self/cwd"), ("there", "here"), ("one.txt", "/proc/self/cwd/note.txt"), ("lost", "gone")] {
            std::os::unix::fs::symlink(target, place.folder().join(link)).unwrap();
        }
        assert_eq!(place.named("@here/note.txt @there/note.txt @one.txt"), format!("{AT}here/note.txt {AT}there/note.txt {AT}one.txt"));
        assert_eq!(place.named("@lost @lost/note.txt @app/note.txt"), "@lost @lost/note.txt @app/note.txt");
    }

    #[test]
    fn a_name_without_a_letter_or_digit_gets_the_character() {
        changes(&["---", "\u{1f4c4}", "+", "#", "~~"], &["@--- ok", "@\u{1f4c4} ok", "@+", "@#\nok", "@./--- ok", "@app/../\u{1f4c4}", "@ ---", "@~~ ok", "@---#L1 ok", "@---:1-1 ok"]);
    }

    /// Names Windows doesn't allow, or reads as something else.
    #[cfg(unix)]
    #[test]
    fn a_name_of_dots_or_a_quote_or_a_tilde_gets_the_character() {
        changes(&["...", "\"", "~", "\\", ":"], &["@... ok", "@\" ok", "@~ ok", "@\\ ok", "@: ok"]);
    }

    #[test]
    fn a_name_with_a_next_line_character_gets_the_character() {
        changes(&["a\u{85}b.txt", "\u{85}c.txt", "d.txt\u{85}"], &["@a\u{85}b.txt ok", "@\u{85}c.txt ok", "@\"\u{85}c.txt\" ok", "@\"d.txt\u{85}\" ok"]);
    }

    #[test]
    fn a_name_next_to_a_next_line_character_gets_the_character() {
        changes(&[], &["@note.txt\u{85}x ok", "@\u{85}note.txt ok", "@ \u{85} note.txt", "@note.txt,\u{85}x"]);
    }

    #[test]
    fn a_quoted_name_with_a_byte_order_mark_around_it_gets_the_character() {
        changes(&[], &["@\"\u{feff}note.txt\" ok", "@\" \u{feff} note.txt\u{feff}\" ok"]);
    }

    #[test]
    fn signs_and_code_that_name_nothing_stay_byte_for_byte() {
        let place = Place::new();
        for text in [
            "@--- ok", "@\u{1f4c4} ok", "@\u{1f4c4}, @---. @===", "@~ @~/ @~/. @~\\ @./ @../ @/", "@./#top @/:id @:::note", "@/process/a.txt @/devices/a.txt", "@/processes/self/cwd/note.txt",
            "import x from \"@/dev/utils\"", "import x from \"@/proc/utils\"", "@/dev/fdx/a @/proc/selfie/a", "bob@example.com", "npm i @types/node",
            "@@ -1,3 +1,4 @@\n }\n@@ -9 +9 @@\n---", "NSString *s = @\"%@: %@\", @\"\";", "@a\u{85}b @\u{85}", "@\"\u{feff}\"",
        ] {
            assert_eq!(place.named(text), text);
        }
    }

    /// One look-up for each different word of signs, however long it is.
    #[test]
    fn a_long_message_full_of_signs_stays_byte_for_byte() {
        let text: String = (0..3000).map(|i| format!("@{} @\u{1f4c4} @--- ", "=".repeat(i % 150 + 1))).collect();
        let mut asked = 0;
        let which = Which::Named { folder: Path::new("/folder"), home: None };
        let out = plain_at_with(&text, which, |_| {
            asked += 1;
            false
        });
        assert!(out == text);
        assert!(asked <= 152, "{asked}");
    }

    /// `C:note.txt` is `note.txt` in the bot's folder when that is on `C:`.
    #[cfg(windows)]
    #[test]
    fn a_name_with_a_drive_and_no_slash_gets_the_character() {
        let place = Place::new();
        let folder = place.folder();
        let Some(Component::Prefix(prefix)) = folder.components().next() else { panic!("{folder:?}") };
        let (std::path::Prefix::Disk(d) | std::path::Prefix::VerbatimDisk(d)) = prefix.kind() else { panic!("{folder:?}") };
        let (upper, lower) = (char::from(d).to_ascii_uppercase(), char::from(d).to_ascii_lowercase());
        for name in [
            format!("{upper}:note.txt"), format!("{lower}:note.txt"), format!("{upper}:note.txt,"), format!("{upper}:note.txt#L1"), format!("{upper}:app\\..\\note.txt"),
            format!("{upper}:gone/../note.txt"), format!("\"{upper}:my note.txt\""),
        ] {
            let out = place.named(&format!("@{name} ok"));
            assert!(out.starts_with(AT), "{name:?}: {out:?}");
            assert_eq!(without(&out), format!("@{name} ok"));
        }
        let other = if upper == 'Q' { 'R' } else { 'Q' };
        let same = format!("@{upper}:gone.txt @{other}:note.txt @{upper}:/note.txt");
        assert_eq!(place.named(&same), same);
    }

    /// Other systems have no drives: there it is one name like any other.
    #[cfg(unix)]
    #[test]
    fn a_name_with_a_drive_is_one_name_where_there_are_no_drives() {
        let place = Place::new();
        assert_eq!(place.named("@C:note.txt ok"), "@C:note.txt ok");
        std::fs::write(place.folder().join("C:note.txt"), "x").unwrap();
        assert_eq!(place.named("@C:note.txt ok"), format!("{AT}C:note.txt ok"));
    }

    /// `text` with the bot's folder given as `link`, which leads to `real/folder` next to `up.txt`.
    #[cfg(unix)]
    fn by_link(text: &str) -> String {
        let place = Place::new();
        let dir = place.dir.path();
        std::fs::create_dir_all(dir.join("real/folder/app")).unwrap();
        for f in ["real/up.txt", "real/folder/note.txt"] {
            std::fs::write(dir.join(f), "x").unwrap();
        }
        std::os::unix::fs::symlink("real/folder", dir.join("link")).unwrap();
        plain_at(text, Which::Named { folder: &dir.join("link"), home: None })
    }

    #[cfg(unix)]
    #[test]
    fn a_name_that_leads_out_of_a_linked_folder_gets_the_character() {
        for name in ["+/../../up.txt", "gone/../../up.txt", "\"gone /../../up.txt\"", "\"gone/x /../../../up.txt\"", "+/../../up.txt, ok", "gone/../../folder/note.txt"] {
            let out = by_link(&format!("@{name}"));
            assert!(out.starts_with(AT), "{name:?}: {out:?}");
            assert_eq!(without(&out), format!("@{name}"));
        }
    }

    #[cfg(unix)]
    #[test]
    fn other_names_in_a_linked_folder_stay_as_they_were() {
        assert_eq!(by_link("@note.txt @app/../note.txt @../up.txt"), format!("{AT}note.txt {AT}app/.\u{200b}./note.txt {AT}../up.txt"));
        for text in ["@gone.txt @+/../../gone.txt @up.txt", "@\"gone /../../gone.txt\"", "import x from \"@/up\"", "@Pip @media bob@note.txt"] {
            assert_eq!(by_link(text), text);
        }
    }

    /// From a folder that is no link, the same names lead nowhere.
    #[test]
    fn a_name_that_leads_out_of_a_plain_folder_stays_as_it_was() {
        let place = Place::new();
        for text in ["@+/../../up.txt", "@\"gone /../../up.txt\"", "@+/../../gone/note.txt"] {
            assert_eq!(place.named(text), text);
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_folder_link_that_leads_nowhere_changes_nothing() {
        let place = Place::new();
        let link = place.dir.path().join("link");
        std::os::unix::fs::symlink("gone", &link).unwrap();
        let text = "@note.txt @+/../../up.txt @../gone.txt";
        assert_eq!(plain_at(text, Which::Named { folder: &link, home: None }), text);
        // Read from the link itself, as before
        assert_eq!(plain_at("@x/../../home", Which::Named { folder: &link, home: None }), format!("{AT}x/.\u{200b}./.\u{200b}./home"));
    }

    /// In a linked folder only a name that leads out of it costs one more look-up.
    #[cfg(unix)]
    #[test]
    fn a_linked_folder_leaves_ordinary_text_its_200_look_ups() {
        let place = Place::new();
        let link = place.dir.path().join("link");
        std::os::unix::fs::symlink("folder", &link).unwrap();
        for piece in ["@gone", "@app/gone", "@/gone/x"] {
            let text: String = (0..1000).map(|i| format!("{piece}{i} ")).collect();
            let mut asked = 0;
            let out = plain_at_with(&text, Which::Named { folder: &link, home: None }, |_| {
                asked += 1;
                false
            });
            assert_eq!((asked, out.matches(AT).count()), (MAX_LOOKUPS, 1000 - MAX_LOOKUPS), "{piece}");
        }
        let text: String = (0..1000).map(|i| format!("@x/../../gone{i} ")).collect();
        let mut asked = 0;
        let out = plain_at_with(&text, Which::Named { folder: &link, home: None }, |_| {
            asked += 1;
            false
        });
        assert_eq!(asked, MAX_LOOKUPS);
        assert!(out.starts_with("@x/../../gone0 ") && out.contains(&format!("{AT}x/.\u{200b}./.\u{200b}./gone999 ")));
    }

    #[test]
    fn a_windows_drive_written_the_unix_way_is_found() {
        for (name, want) in [("/c/notes/a.txt", Some("c:/notes/a.txt")), ("/cygdrive/D/a", Some("D:/a")), ("/mnt/c", Some("c:/")), ("/lib/utils", None), ("c/notes", None)] {
            assert_eq!(drive_path(name), want.map(PathBuf::from), "{name}");
        }
    }
}
