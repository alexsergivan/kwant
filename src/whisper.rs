//! Dictation on this computer: whisper.cpp's `whisper-cli` and one small multilingual model, put in
//! `<data>/dictation` only when the person asks (Setup's `dictation` part). One short process per
//! recording, so nothing stays in memory and no port is open. The recording goes in through stdin
//! and never touches the disk.

use crate::server::dev::scan::gitleaks::sha256_hex;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;
use tokio::io::AsyncWriteExt;

const RELEASES: &str = "https://github.com/ggml-org/whisper.cpp/releases/download/b5907";
/// Whisper base, 5-bit: the smallest one that still writes languages other than English well.
const MODEL: &str = "ggml-base-q5_1.bin";
const MODEL_URL: &str = "https://huggingface.co/ggerganov/whisper.cpp/resolve/5359861c739e955e79d9a303bcbc70fb988958b1/ggml-base-q5_1.bin";
const MODEL_SHA256: &str = "422f1ae452ade6f30a004d7e5c6a43195e4433bc370bf23fac9cc591f01a8898";
/// Silero VAD (885 KB) finds the voice in a recording. Without it Whisper makes up words for silence and noise.
const VAD: &str = "ggml-silero-v6.2.0.bin";
const VAD_URL: &str = "https://huggingface.co/ggml-org/whisper-vad/resolve/9ffd54a1e1ee413ddf265af9913beaf518d1639b/ggml-silero-v6.2.0.bin";
const VAD_SHA256: &str = "2aa269b785eeb53a82983a20501ddf7c1d9c48e33ab63a41391ac6c9f7fb6987";
const MAX_DOWNLOAD: usize = 128 << 20;
/// Longest wait for one recording (10 minutes of speech on a slow computer).
pub const TIMEOUT: Duration = Duration::from_secs(300);
/// The two- and three-letter codes whisper.cpp knows; it refuses any other (a browser's `nb`).
const LANGS: &str = " en zh de es ru ko fr ja pt tr pl ca nl ar sv it id hi fi vi he uk el ms cs ro da hu ta no th ur hr bg lt la mi ml cy sk te fa lv bn sr az sl kn et mk br eu is hy ne mn bs kk sq sw gl mr pa si km sn yo so af oc ka be tg sd gu am yi lo uz fo ht ps tk nn mt sa lb my bo tl mg as tt haw ln ha ba jw su yue ";

/// One platform's build in the pinned release. whisper.cpp publishes none for a Mac, where
/// Homebrew's `whisper-cpp` is used.
struct Pin {
    os: &'static str,
    arch: &'static str,
    archive: &'static str,
    sha256: &'static str,
    /// `whisper-cli` inside the archive, next to the libraries it loads.
    cli: &'static str,
}

const PINS: [Pin; 3] = [
    Pin {
        os: "linux",
        arch: "x86_64",
        archive: "whisper-bin-ubuntu-x64.tar.gz",
        sha256: "a6199027fe5b4239c84171d2bca4c0ff44ec86a515494d5a39b237b212d429bd",
        cli: "whisper-bin-ubuntu-x64/whisper-cli",
    },
    Pin {
        os: "linux",
        arch: "aarch64",
        archive: "whisper-bin-ubuntu-arm64.tar.gz",
        sha256: "da2e86ac058e1db0281167355428665b82c0d92e4506d186a3894bec55ceefef",
        cli: "whisper-bin-ubuntu-arm64/whisper-cli",
    },
    Pin {
        os: "windows",
        arch: "x86_64",
        archive: "whisper-bin-x64.zip",
        sha256: "ecca07b277d943e9b9f4712856a144b857271a6b333104e511e1988e80db582b",
        cli: "Release/whisper-cli.exe",
    },
];

fn pin() -> Option<&'static Pin> {
    PINS.iter().find(|p| p.os == std::env::consts::OS && p.arch == std::env::consts::ARCH)
}

/// Whether kwant can download `whisper-cli` for this computer.
pub fn has_build() -> bool {
    pin().is_some()
}

/// `<data>/dictation`: everything the install adds, so removing it is removing this folder.
pub fn dir(data_dir: &Path) -> PathBuf {
    data_dir.join("dictation")
}

pub fn model(data_dir: &Path) -> PathBuf {
    dir(data_dir).join(MODEL)
}

pub fn vad(data_dir: &Path) -> PathBuf {
    dir(data_dir).join(VAD)
}

/// The downloaded `whisper-cli`, else one the person installed (Homebrew).
pub fn cli(data_dir: &Path) -> Option<PathBuf> {
    pin()
        .map(|p| dir(data_dir).join("bin").join(p.cli))
        .filter(|p| p.is_file())
        .or_else(|| crate::drivers::find_cli_binary("whisper-cli").map(PathBuf::from))
}

/// The model is written last, after a trial run, so it being there means the install finished.
pub fn ready(data_dir: &Path) -> bool {
    model(data_dir).is_file() && cli(data_dir).is_some()
}

/// Downloads what's missing, checks it against the pinned SHA-256s and tries it on a second of
/// silence before dictation uses it.
pub async fn install(data_dir: &Path, log: &(dyn Fn(String) + Send + Sync)) -> Result<(), String> {
    let dir = dir(data_dir);
    let fail = |e: std::io::Error| format!("couldn't write to {}: {e}", dir.display());
    tokio::fs::create_dir_all(&dir).await.map_err(fail)?;
    if cli(data_dir).is_none() {
        let p = pin().ok_or("whisper.cpp has no build for this computer; install its whisper-cli yourself, then try again")?;
        let bytes = download(&format!("{RELEASES}/{}", p.archive), p.sha256, log).await?;
        let (archive, staging) = (dir.join(p.archive), dir.join(".staging"));
        let _ = tokio::fs::remove_dir_all(&staging).await;
        tokio::fs::create_dir_all(&staging).await.map_err(fail)?;
        tokio::fs::write(&archive, bytes).await.map_err(fail)?;
        // Windows' own tar reads zip files too
        let unpacked = tokio::process::Command::new("tar").arg("-xf").arg(&archive).arg("-C").arg(&staging).stdin(Stdio::null()).output().await;
        let _ = tokio::fs::remove_file(&archive).await;
        if !unpacked.map_err(|e| format!("couldn't run tar: {e}"))?.status.success() || !staging.join(p.cli).is_file() {
            return Err(format!("{} couldn't be unpacked", p.archive));
        }
        let bin = dir.join("bin");
        let _ = tokio::fs::remove_dir_all(&bin).await;
        tokio::fs::rename(&staging, &bin).await.map_err(fail)?;
    }
    let (vad, model) = (vad(data_dir), model(data_dir));
    let cli = cli(data_dir).ok_or("whisper-cli is missing")?;
    if model.is_file() {
        // Installed before kwant used the VAD: installing again adds it
        if !vad.is_file() {
            add_vad(&cli, &model, &vad, log).await;
        }
        return Ok(());
    }
    let bytes = download(MODEL_URL, MODEL_SHA256, log).await?;
    let part = dir.join(format!("{MODEL}.part"));
    tokio::fs::write(&part, bytes).await.map_err(fail)?;
    log("  trying it on a second of silence".into());
    // First without the VAD, which would keep the silence from ever reaching the model
    run(&cli, &part, None, &silence(), None).await.map_err(|e| format!("whisper-cli doesn't work on this computer: {e}"))?;
    add_vad(&cli, &part, &vad, log).await;
    tokio::fs::rename(&part, &model).await.map_err(fail)
}

/// Downloads the VAD and tries it. Dictation works without it (as before kwant used one), so a
/// failure only logs and leaves no VAD behind: an older whisper-cli doesn't know `--vad`.
async fn add_vad(cli: &Path, model: &Path, vad: &Path, log: &(dyn Fn(String) + Send + Sync)) {
    let bytes = match download(VAD_URL, VAD_SHA256, log).await {
        Ok(b) => b,
        Err(e) => return log(format!("  dictation goes on without the VAD: {e}")),
    };
    // Through .part like the model: a cut VAD makes every recording fail
    let part = vad.with_extension("part");
    if let Err(e) = tokio::fs::write(&part, bytes).await.and(tokio::fs::rename(&part, vad).await) {
        let _ = tokio::fs::remove_file(&part).await;
        return log(format!("  dictation goes on without the VAD: couldn't write it: {e}"));
    }
    try_vad(cli, model, vad, log).await;
}

/// Keeps the VAD only if whisper-cli takes it on a second of silence.
async fn try_vad(cli: &Path, model: &Path, vad: &Path, log: &(dyn Fn(String) + Send + Sync)) -> bool {
    match run(cli, model, Some(vad), &silence(), None).await {
        Ok(_) => true,
        Err(e) => {
            let _ = tokio::fs::remove_file(vad).await;
            log(format!("  dictation goes on without the VAD: whisper-cli refused it ({e})"));
            false
        }
    }
}

/// One pinned file, whole in memory (the largest is 57 MB), refused unless its SHA-256 matches.
async fn download(url: &str, sha256: &str, log: &(dyn Fn(String) + Send + Sync)) -> Result<Vec<u8>, String> {
    let name = url.rsplit('/').next().unwrap_or(url);
    let failed = |e: reqwest::Error| format!("the download of {name} failed: {}", e.without_url());
    let http = reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(30))
        .read_timeout(Duration::from_secs(60))
        .user_agent(concat!("kwnt/", env!("CARGO_PKG_VERSION")))
        .build()
        .map_err(failed)?;
    let mut res = http.get(url).send().await.and_then(|r| r.error_for_status()).map_err(failed)?;
    let total = res.content_length().unwrap_or(0) >> 20;
    let (mut out, mut next_note) = (Vec::new(), 0);
    while let Some(chunk) = res.chunk().await.map_err(failed)? {
        out.extend_from_slice(&chunk);
        if out.len() > MAX_DOWNLOAD {
            return Err(format!("{name} is larger than expected, so it wasn't used"));
        }
        if out.len() >= next_note {
            log(format!("  {name}: {} of {total} MB", out.len() >> 20));
            next_note = out.len() + (10 << 20);
        }
    }
    if sha256_hex(&out) != sha256 {
        return Err(format!("{name} doesn't match its pinned SHA-256, so it wasn't used"));
    }
    Ok(out)
}

/// Told Chinese, Whisper writes traditional or simplified characters as it likes; a prompt in
/// simplified ones keeps it to those.
pub const ZH_PROMPT: &str = "以下是普通话的句子，使用简体中文。";

/// What a recording said, and the language it was in (as given, or as Whisper heard it).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Heard {
    pub text: String,
    pub lang: Option<String>,
}

/// The words in a WAV recording, written in the language spoken, never translated. `lang`: the
/// language the person chose, or the one heard earlier in the same recording; else whisper.cpp listens for it.
pub async fn transcribe(data_dir: &Path, wav: &[u8], lang: Option<&str>) -> Result<Heard, &'static str> {
    let cli = cli(data_dir).ok_or("Dictation was removed from kwant's computer. Install it again in Apps & accounts.")?;
    // Not there when dictation was installed before kwant used it
    let vad = Some(vad(data_dir)).filter(|p| p.is_file());
    let model = model(data_dir);
    let mut vad = vad;
    let mut out = run(&cli, &model, vad.as_deref(), wav, lang).await;
    // An older whisper-cli or a damaged VAD: dictation as before kwant used one. Not after a
    // timeout: without the VAD it would only take as long again
    let retry = vad.is_some() && out.as_ref().is_err_and(|e| e != TOO_LONG);
    if retry {
        tracing::warn!(error = ?out.as_ref().err(), "whisper-cli failed with the VAD; trying without it");
        vad = None;
        out = run(&cli, &model, None, wav, lang).await;
    }
    // Heard as Chinese: once more, told so, for simplified characters
    if lang.is_none() && out.as_ref().is_ok_and(|h| h.lang.as_deref() == Some("zh")) {
        out = run(&cli, &model, vad.as_deref(), wav, Some("zh")).await;
    }
    out.map_err(|e| {
        tracing::warn!(error = %e, "whisper-cli failed");
        "kwant's computer couldn't turn the recording into text."
    })
}

async fn run(cli: &Path, model: &Path, vad: Option<&Path>, wav: &[u8], lang: Option<&str>) -> Result<Heard, String> {
    // Told the wrong language Whisper translates into it, so only the person's choice or what Whisper
    // heard itself is given, never a guess such as the browser's language
    let lang = lang.filter(|l| LANGS.contains(&format!(" {l} "))).unwrap_or("auto");
    let mut cmd = tokio::process::Command::new(cli);
    #[cfg(windows)]
    cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    if let Some(vad) = vad {
        // A second on each side of a voice stays: with whisper.cpp's own 30 ms a first word can get lost
        cmd.arg("--vad").arg("-vm").arg(vad).args(["-vsd", "1000", "-vp", "1000"]);
    }
    if lang == "zh" {
        cmd.args(["--prompt", ZH_PROMPT]);
    }
    let mut child = cmd
        .arg("-m")
        .arg(model)
        // Only the words, no "[music]". With the recording on stdin, whisper.cpp makes stdout its output
        // file and stops printing the words there, so -otxt asks for them, without times. Not -nt: it
        // makes Whisper jump 30 s ahead after each stretch, and what was said in between is lost.
        // -mc 0: a mistake in one stretch doesn't carry over into the next. No -np: it also hides the
        // language Whisper heard, which the rest of the recording keeps
        .args(["-l", lang, "-mc", "0", "-sns", "-otxt", "-f", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        // Cancel drops the request, which ends the process with it
        .kill_on_drop(true)
        .spawn()
        .map_err(|e| e.to_string())?;
    #[cfg(windows)]
    if let Some(handle) = child.raw_handle() {
        crate::drivers::win_job::hold_helper(handle);
    }
    let mut stdin = child.stdin.take().ok_or("no stdin")?;
    let feed = async move {
        // A process that stopped early says why through its exit status
        let _ = stdin.write_all(wav).await;
    };
    let both = async { tokio::join!(feed, child.wait_with_output()).1 };
    let out = tokio::time::timeout(TIMEOUT, both).await.map_err(|_| TOO_LONG)?.map_err(|e| e.to_string())?;
    let err = String::from_utf8_lossy(&out.stderr);
    // whisper-cli exits 0 on an argument it doesn't know, with nothing on stdout
    if let Some(line) = err.lines().find(|l| l.contains("error: unknown argument")) {
        return Err(line.trim().to_string());
    }
    if !out.status.success() {
        return Err(format!("{} {}", out.status, err.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("")));
    }
    // One line per stretch of speech. A cough or a clock's tick comes back as "..."
    let text = String::from_utf8_lossy(&out.stdout).split_whitespace().collect::<Vec<_>>().join(" ");
    let text = if text.contains(char::is_alphanumeric) { text } else { String::new() };
    let heard = if lang == "auto" { heard_lang(&err) } else { Some(lang.to_string()) };
    Ok(Heard { text, lang: heard })
}

/// The language whisper.cpp says it heard: "…: auto-detected language: it (p = 0.98)".
/// Only when it is sure: on a few seconds it guesses wrong with p 0.55 or less (German heard as
/// Danish or Turkish), and a wrong language locked in writes the rest of the recording in it.
fn heard_lang(stderr: &str) -> Option<String> {
    let (_, rest) = stderr.split_once("auto-detected language: ")?;
    let code: String = rest.chars().take_while(char::is_ascii_lowercase).collect();
    let p: f32 = rest.split_once("(p = ")?.1.split(')').next()?.trim().parse().ok()?;
    (p >= SURE && LANGS.contains(&format!(" {code} "))).then_some(code)
}

/// What `run` says when whisper-cli didn't finish within [`TIMEOUT`].
const TOO_LONG: &str = "it took too long";

/// How sure whisper.cpp must be of the language it heard before kwant keeps it.
const SURE: f32 = 0.9;

/// A second of silence as 16 kHz mono 16-bit WAV.
fn silence() -> Vec<u8> {
    const BYTES: u32 = 32_000;
    let mut wav = Vec::with_capacity(44 + BYTES as usize);
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(36 + BYTES).to_le_bytes());
    wav.extend_from_slice(b"WAVEfmt \x10\0\0\0\x01\0\x01\0");
    wav.extend_from_slice(&16_000u32.to_le_bytes());
    wav.extend_from_slice(&BYTES.to_le_bytes());
    wav.extend_from_slice(b"\x02\0\x10\0data");
    wav.extend_from_slice(&BYTES.to_le_bytes());
    wav.resize(44 + BYTES as usize, 0);
    wav
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    /// An older whisper-cli: exits 0 on `--vad` with only an error on stderr. The install keeps no VAD.
    #[tokio::test]
    async fn a_whisper_cli_without_vad_leaves_no_vad_file() {
        let tmp = tempfile::tempdir().unwrap();
        let cli = tmp.path().join("whisper-cli");
        std::fs::write(&cli, "#!/bin/sh\ncat >/dev/null\ncase \" $* \" in *\" --vad \"*) echo 'error: unknown argument: --vad' >&2;; *) echo ' words';; esac\n").unwrap();
        std::fs::set_permissions(&cli, std::fs::Permissions::from_mode(0o755)).unwrap();
        let (model, vad) = (tmp.path().join("model"), tmp.path().join("vad.bin"));
        std::fs::write(&model, b"m").unwrap();
        std::fs::write(&vad, b"v").unwrap();
        assert_eq!(run(&cli, &model, None, &silence(), None).await.map(|h| h.text), Ok("words".into()));
        assert!(run(&cli, &model, Some(&vad), &silence(), None).await.unwrap_err().contains("unknown argument"));
        assert!(!try_vad(&cli, &model, &vad, &|_| {}).await);
        assert!(!vad.exists(), "the VAD a whisper-cli refuses is removed");
    }

    #[test]
    fn the_language_heard_is_read_from_whisper_cpp() {
        assert_eq!(heard_lang("whisper_full_with_state: auto-detected language: it (p = 0.981)\n").as_deref(), Some("it"));
        assert_eq!(heard_lang("whisper_full_with_state: auto-detected language: zh (p = 0.93)").as_deref(), Some("zh"));
        // Not sure enough: German 3 s heard as Danish, 2 s as Turkish, Italian 2 s as Portuguese
        assert_eq!(heard_lang("whisper_full_with_state: auto-detected language: da (p = 0.55)"), None);
        assert_eq!(heard_lang("auto-detected language: tr (p = 0.21)"), None);
        assert_eq!(heard_lang("auto-detected language: pt (p = 0.500000)"), None);
        assert_eq!(heard_lang("auto-detected language: it"), None, "no p: not sure");
        assert_eq!(heard_lang("nothing here"), None);
        assert_eq!(heard_lang("auto-detected language: xx (p = 1)"), None);
    }
}
