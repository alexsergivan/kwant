//! A snapshot locked with a passphrase: the same tar inside the standard age format
//! (<https://c2sp.org/age>), so `age --decrypt` opens it too when kwant is gone.
//!
//! age seals the file in pieces of 64 KiB and marks the last one. A locked file that was cut off or
//! changed is therefore noticed, and one that was never finished can't look whole.
//!
//! The passphrase is never logged, never part of an error, and wiped from memory when dropped.

use age::{
    scrypt,
    secrecy::{ExposeSecret, SecretString},
    stream::{StreamReader, StreamWriter},
    DecryptError, Decryptor, Encryptor, Identity, Recipient,
};
use std::{
    fs::File,
    io::{self, BufReader, IsTerminal, Read, Seek, SeekFrom, Write},
    iter::once,
    path::Path,
};
use unicode_normalization::UnicodeNormalization;
use zeroize::Zeroizing;

/// How hard a passphrase is to guess: scrypt with N = 2^17 takes 128 MB of memory for a moment,
/// once when a file is locked and once when it is opened. kwant also runs on servers with 1 GB.
const WORK: u8 = 17;
/// The most a file may ask for: 256 MB, what the normal `age` tool writes. A file can ask for any
/// amount, so without a limit one could take the whole server down.
const MOST_WORK: u8 = 18;
/// Fewest characters of a new passphrase: whoever has the file can guess as long as they like.
const FEWEST: usize = 8;
const MOST: usize = 1024;

const AGE: &[u8] = b"age-encryption.org/";
/// How a file locked with a passphrase starts.
const AGE_PASSPHRASE: &[u8] = b"age-encryption.org/v1\n-> scrypt ";
/// A header with a passphrase has under 200 bytes; one with many keys has more.
const MAX_HEADER: u64 = 64 * 1024;

const WRONG: &str = "wrong passphrase: it doesn't open this file";
const DAMAGED: &str = "this locked file is cut short or damaged";
const NEWER: &str =
    "this file is locked in a newer format than this kwant can open; update kwant first";
const KEY: &str = "this file is locked with a key, not with a passphrase; open it with the age tool and restore the tar inside";
const TOO_MUCH: &str = "opening this file takes more memory than kwant allows (256 MB); open it with the age tool and restore the tar inside";
const NO_TERMINAL: &str = "there is no terminal to ask for the passphrase; pass --passphrase-file <file>, or --passphrase-file - to read it from stdin";

/// Has no `Debug` on purpose.
pub struct Passphrase(SecretString);

impl Passphrase {
    /// A passphrase to lock a new file with. The error is a sentence for the person.
    pub fn new(text: &str) -> Result<Self, String> {
        let text = one_form(text);
        if text.chars().count() < FEWEST {
            return Err(format!("Use a passphrase of at least {FEWEST} characters."));
        }
        Self::to_open(&text)
    }

    /// A passphrase to open a file with, which another program may have locked.
    fn to_open(text: &str) -> Result<Self, String> {
        let text = one_form(text);
        if text.is_empty() {
            return Err("The passphrase is empty.".into());
        }
        if text.chars().count() > MOST {
            return Err(too_long());
        }
        // `kwnt restore` asks for one line in a terminal, where these can't be typed
        if text.chars().any(char::is_control) {
            return Err("Use a passphrase on one line, without tabs.".into());
        }
        Ok(Self(SecretString::from(text.as_str())))
    }
}

/// The same passphrase in one form (Unicode's NFC): some systems store an "é" as one character,
/// others as an "e" and an accent. Files are locked with this form, so it can't change any more.
fn one_form(text: &str) -> Zeroizing<String> {
    // The form has at most three times the bytes, so this never grows and leaves no copy behind
    let mut form = Zeroizing::new(String::with_capacity(text.len() * 3));
    form.extend(text.nfc());
    form
}

fn too_long() -> String {
    format!("Use a passphrase of at most {MOST} characters.")
}

/// The passphrase for `kwnt snapshot`: from `file` (`-` is stdin), or typed twice in the terminal.
pub fn ask_new(file: Option<&Path>) -> Result<Passphrase, String> {
    if let Some(text) = read(file)? {
        return Passphrase::new(&text);
    }
    let first = Passphrase::new(&prompt("Passphrase for the snapshot: ")?)?;
    let again = one_form(&prompt("The same passphrase again: ")?);
    if again.as_str() != first.0.expose_secret() {
        return Err("The two passphrases are not the same.".into());
    }
    Ok(first)
}

/// The passphrase for `kwnt restore`: from `file` (`-` is stdin), or typed in the terminal.
pub fn ask_to_open(file: Option<&Path>) -> Result<Passphrase, String> {
    match read(file)? {
        Some(text) => Passphrase::to_open(&text),
        None => Passphrase::to_open(&prompt("The snapshot's passphrase: ")?),
    }
}

/// The one line in `file`; `None` when it should be typed.
fn read(file: Option<&Path>) -> Result<Option<Zeroizing<String>>, String> {
    let Some(file) = file else { return Ok(None) };
    if file == Path::new("-") {
        if io::stdin().is_terminal() {
            return Ok(None);
        }
        return one_line(io::stdin().lock()).map(Some);
    }
    let from = File::open(file).map_err(|e| format!("can't open {}: {e}", file.display()))?;
    one_line(from).map(Some)
}

fn one_line(from: impl Read) -> Result<Zeroizing<String>, String> {
    // Never grows, so no copy of it stays behind in memory. A character has up to 12 bytes before
    // it is in [`one_form`]
    let most = MOST * 12 + 8;
    let mut bytes = Zeroizing::new(Vec::with_capacity(most + 1));
    from.take(most as u64)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("can't read the passphrase: {e}"))?;
    if bytes.len() == most {
        return Err(too_long());
    }
    let text = std::str::from_utf8(&bytes).map_err(|_| "The passphrase isn't readable text.")?;
    // Windows editors may put a mark in front and end the line with two characters
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let text = text.strip_suffix('\n').unwrap_or(text);
    Ok(Zeroizing::new(
        text.strip_suffix('\r').unwrap_or(text).to_string(),
    ))
}

/// Asks in the terminal itself, so it works while stdout goes to a file. Nothing typed is shown.
fn prompt(question: &str) -> Result<Zeroizing<String>, String> {
    if !io::stdin().is_terminal() {
        return Err(NO_TERMINAL.into());
    }
    rpassword::prompt_password(question)
        .map(Zeroizing::new)
        .map_err(|e| format!("can't ask for the passphrase: {e}"))
}

/// Everything written to the answer reaches `out` locked. The file is whole only after
/// [`StreamWriter::finish`].
pub(super) fn lock<W: Write>(out: W, passphrase: &Passphrase) -> io::Result<StreamWriter<W>> {
    let mut to = scrypt::Recipient::new(passphrase.0.clone());
    to.set_work_factor(WORK);
    Encryptor::with_recipients(once(&to as &dyn Recipient))
        .map_err(|_| io::Error::other("can't lock the snapshot"))?
        .wrap_output(out)
}

/// Whether the file at `path` starts like one [`lock`] wrote.
pub(super) fn starts_locked(path: &Path) -> bool {
    let mut start = [0; AGE_PASSPHRASE.len()];
    File::open(path)
        .and_then(|mut f| f.read_exact(&mut start))
        .is_ok()
        && start == AGE_PASSPHRASE
}

/// Whether `file` is locked. Reads its first bytes and goes back to the start.
pub(super) fn is_locked(file: &mut File) -> Result<bool, String> {
    let mut start = Vec::new();
    let read = (&mut *file)
        .take(MAX_HEADER)
        .read_to_end(&mut start)
        .and_then(|_| file.rewind());
    read.map_err(|e| format!("can't read the file: {e}"))?;
    if !start.starts_with(AGE) {
        return Ok(false);
    }
    // The header's last line. Looked for here, so nothing reads on and on for one that isn't there
    if !start.windows(5).any(|w| w == b"\n--- ") {
        return Err(DAMAGED.into());
    }
    Ok(true)
}

/// The tar inside a locked file. `ask` runs only when a passphrase can open the file.
pub(super) fn open(
    file: File,
    ask: impl FnOnce() -> Result<Passphrase, String>,
) -> Result<StreamReader<BufReader<File>>, String> {
    let locked = Decryptor::new_buffered(BufReader::new(file)).map_err(|e| match e {
        DecryptError::UnknownFormat => NEWER,
        _ => DAMAGED,
    })?;
    if !locked.is_scrypt() {
        return Err(KEY.into());
    }
    let mut from = scrypt::Identity::new(ask()?.0);
    from.set_max_work_factor(MOST_WORK);
    let mut tar = locked
        .decrypt(once(&from as &dyn Identity))
        .map_err(|e| match e {
            DecryptError::ExcessiveWork { .. } => TOO_MUCH,
            DecryptError::DecryptionFailed
            | DecryptError::KeyDecryptionFailed
            | DecryptError::NoMatchingKeys => WRONG,
            _ => DAMAGED,
        })?;
    // Going to the end checks the last piece, so a file that was cut off is refused before a
    // restore writes anything; the first piece is where the snapshot says what it is
    let whole = tar
        .seek(SeekFrom::End(0))
        .and_then(|_| tar.rewind())
        .and_then(|()| tar.read_exact(&mut [0]))
        .and_then(|()| tar.rewind());
    whole.map_err(|_| DAMAGED)?;
    Ok(tar)
}
