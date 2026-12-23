//! `watch_video` (watch-videos A1/A2): a bot watches a video in its chat (`id`) or in its own
//! folder (`path`, e.g. a clip its browser downloaded), whole or a part (`from`/`to` seconds).
//!
//! It gets, in this order: what the video is (ffprobe), a storyboard (or a part's full frames),
//! then what is said. [`super::video`] does the ffmpeg work under its limits; this module finds the
//! file and adds the transcript. `read_attachment` on a video gives the same answer (no part).
//!
//! What is said: the sound goes to the space's own OpenAI account (`openai_key`'s order, the one
//! dictation uses) with timestamps, at most [`video::MAX_AUDIO_SECS`] per video and
//! [`DAY_AUDIO_SECS`] per space per day (UTC). Over a cap, or with no account, the bot is told why
//! in one line. The key and OpenAI's own words never reach the bot or the log. Nothing extracted
//! (frames or sound) is kept. The day's count is saved in the space's settings, so a restart
//! doesn't reset it, and the last few transcripts are remembered in memory ([`Heard`]), so reading
//! the same part of a video again isn't sent or counted twice.

use super::continuity::SelfScope;
use super::openai_key::{self, NoKey};
use super::transcribe::{self, Segment, TranscribeSource};
use super::video::{self, clock, Sound, Span};
use super::AppState;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex};

pub const TOOL: &str = "watch_video";
/// Seconds of sound one space may have transcribed per day (UTC).
pub const DAY_AUDIO_SECS: f64 = 3600.0;
/// Biggest file in the bot's folder it may watch.
pub const MAX_FILE_BYTES: u64 = 1024 * 1024 * 1024;
/// The start of the line when there is sound but no transcript.
pub const NOT_TRANSCRIBED: &str = "This video has sound, but it wasn't transcribed: ";
/// Most characters of transcript returned (as `read_attachment`'s text).
const MAX_SAID_CHARS: usize = 100_000;

pub fn tool() -> Value {
    json!({
        "name": TOOL,
        "description": "Watch a video: one in this chat (by its id) or one in your own folder (by its path, like \
            downloads/clip.mp4 for a file your browser downloaded). Your own file tools can't open videos; this can. You get \
            its length and size, a storyboard of up to 12 frames on at most 2 images with each frame's time, and what is said, \
            with times. To look closer, give from and to (seconds): up to 6 full frames of just that part, and what is said in it.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "id": {"type": "string", "description": "A video in this chat, by its id"},
                "path": {"type": "string", "description": "A video in your folder, like downloads/clip.mp4"},
                "from": {"type": "number", "minimum": 0, "description": "Start of the part to watch, in seconds"},
                "to": {"type": "number", "minimum": 0, "description": "End of the part to watch, in seconds"},
            },
        },
    })
}

fn text(t: impl Into<String>) -> Value {
    json!([{"type": "text", "text": t.into()}])
}

/// `from`/`to` from the call; a plain sentence when one isn't a number.
pub fn span_of(args: &Value) -> Result<Span, String> {
    let num = |k: &str| match &args[k] {
        Value::Null => Ok(None),
        v => v.as_f64().map(Some).ok_or_else(|| format!("{k} is a number of seconds, like 12 or 12.5.")),
    };
    Ok(Span { from: num("from")?, to: num("to")? })
}

/// `watch_video`: MCP content blocks, and whether it is an error.
pub async fn tool_call(state: &AppState, scope: &SelfScope, args: &Value) -> (Value, bool) {
    let arg = |k: &str| args[k].as_str().map(str::trim).filter(|s| !s.is_empty());
    let span = match span_of(args) {
        Ok(s) => s,
        Err(why) => return (text(why), true),
    };
    let space = state.db.space_of_kwant(&scope.kwant_id).await.ok().flatten();
    let tmp = super::attachments::root(state).join("tmp");
    match (arg("id"), arg("path")) {
        (Some(_), Some(_)) => (text("Give id or path, not both."), true),
        (None, None) => (text("Give the id of a video in this chat, or the path of one in your folder (like downloads/clip.mp4)."), true),
        (Some(id), None) => {
            let Some(a) = super::attachments::visible(state, scope, id).await else {
                return (text("No file with that id in this chat."), true);
            };
            if !super::attachments::is_video_mime(&a.mime) {
                return (text(format!("{} isn't a video ({}). Read it with read_attachment.", a.name, a.mime)), true);
            }
            let Some(blob) = super::attachments::blob_path(&super::attachments::root(state), &a.sha256).filter(|p| p.is_file()) else {
                return (text("The file's content is missing."), true);
            };
            watch_file(state, space.as_ref(), &a.name, &a.mime, a.size, &blob, &tmp, span).await
        }
        (None, Some(raw)) => {
            let folders = folders(state, scope, space.as_ref()).await;
            match open_in(&folders, raw) {
                Ok((path, mime, size)) => {
                    let name = super::attachments::clean_name(raw);
                    watch_file(state, space.as_ref(), &name, mime, size, &path, &tmp, span).await
                }
                Err(why) => (text(why), true),
            }
        }
    }
}

/// The folders a `path` may be in, in order: the turn's own folder, the folder its browser
/// downloads into (`downloads/`), the bot's own folder. All are the bot's already.
async fn folders(state: &AppState, scope: &SelfScope, space: Option<&crate::db::spaces::SpaceId>) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = Vec::new();
    out.extend(scope.workspace.clone());
    if let Some(target) = scope.sandbox_target.as_deref() {
        if let Some((_, ws)) = super::routes::resolve_sandbox_target_info(state, crate::sandbox::service::page_team(target)).await {
            out.push(ws);
        }
    }
    if let Some(space) = space {
        out.push(crate::tools::bot_workspace_path(&crate::db::spaces::space_data_dir(&state.config.data_dir, space), &scope.kwant_id));
    }
    let mut seen = Vec::new();
    out.retain(|p| {
        let new = !seen.contains(p);
        seen.push(p.clone());
        new
    });
    out
}

/// `raw` in the first folder that has it (`bot_files::resolve`: no `..`, no absolute path, no
/// link out), proven a video by its first bytes: `(path, type, size)`, or a plain sentence.
pub fn open_in(folders: &[PathBuf], raw: &str) -> Result<(PathBuf, &'static str, i64), String> {
    let mut first_err: Option<String> = None;
    let mut found = None;
    for f in folders.iter().filter(|f| f.is_dir()) {
        match super::bot_files::resolve(f, raw) {
            Ok(p) => {
                found = Some(p);
                break;
            }
            Err(e) if e == super::bot_files::OUTSIDE => return Err(e),
            Err(e) => {
                first_err.get_or_insert(e);
            }
        }
    }
    let Some(path) = found else {
        return Err(first_err.unwrap_or_else(|| format!("There's no {} in your folder.", raw.trim())));
    };
    let shown = raw.trim();
    let meta = std::fs::metadata(&path).map_err(|_| format!("I couldn't open {shown}."))?;
    if meta.is_dir() {
        return Err(format!("{shown} is a folder. Give the path of a video in it, like {}/clip.mp4.", shown.trim_end_matches('/')));
    }
    if !meta.is_file() {
        return Err(format!("{shown} isn't a video, so I can't watch it."));
    }
    if meta.len() > MAX_FILE_BYTES {
        return Err(format!("{shown} is over 1 GB, which is too big to watch. Download a smaller version if the site has one (a lower resolution)."));
    }
    let mut head = [0u8; 64];
    let n = {
        use std::io::Read;
        let mut f = std::fs::File::open(&path).map_err(|_| format!("I couldn't open {shown}."))?;
        let mut n = 0;
        while n < head.len() {
            match f.read(&mut head[n..]) {
                Ok(0) => break,
                Ok(k) => n += k,
                Err(_) => return Err(format!("I couldn't open {shown}.")),
            }
        }
        n
    };
    match super::attachments::sniff_magic(&head[..n]) {
        Some(mime) if super::attachments::is_video_mime(mime) => Ok((path, mime, meta.len() as i64)),
        _ => Err(format!("{shown} isn't a video (MP4, MOV or WebM), so I can't watch it.")),
    }
}

/// A video file looked at and listened to: the shared answer of `watch_video` and
/// `read_attachment`.
#[allow(clippy::too_many_arguments)]
pub async fn watch_file(
    state: &AppState,
    space: Option<&crate::db::spaces::SpaceId>,
    name: &str,
    mime: &str,
    size: i64,
    blob: &Path,
    tmp_parent: &Path,
    span: Span,
) -> (Value, bool) {
    let watched = video::watch(name, mime, size, blob, tmp_parent, span).await;
    let mut blocks = watched.blocks;
    // Only when there is sound worth sending is the key looked up
    let source = match (&watched.sound, space) {
        (Sound::Audio { .. }, Some(space)) => source_for(state, space).await,
        (Sound::Audio { .. }, None) => Err(WHY_NO_SPACE),
        _ => Err(""),
    };
    let space_key = space.map(|s| s.to_string()).unwrap_or_default();
    let day = today();
    let audio = matches!(watched.sound, Sound::Audio { .. }) && space.is_some();
    if audio {
        load(&state.db, &BUDGET, &space_key).await;
    }
    let file = file_key(blob, size);
    if let Some(line) = said_once(watched.sound, source, &BUDGET, &HEARD, &file, &space_key, day).await {
        blocks.push(json!({"type": "text", "text": line}));
    }
    if audio {
        save(&state.db, &BUDGET, &space_key, day).await;
    }
    (Value::Array(blocks), watched.is_error)
}

/// Which file this is, for [`Heard`]: its path (a chat file's blob is named by its content), size
/// and last change, so an edited file in a bot's folder is heard again.
fn file_key(blob: &Path, size: i64) -> String {
    let changed = std::fs::metadata(blob)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_nanos());
    format!("{}|{size}|{changed}", blob.display())
}

/// The settings key holding a space's count of today's transcribed seconds, as "<day> <seconds>".
fn used_key(space: &str) -> String {
    format!("watch_video.audio_used:{space}")
}

/// Reads `space`'s count from the database the first time it is needed after a start, so a
/// restart doesn't give the space a fresh hour. A missing or unreadable value counts as nothing.
pub async fn load(db: &crate::db::Database, budget: &Budget, space: &str) {
    if !budget.needs_load(space) {
        return;
    }
    let stored = db.get_setting(&used_key(space)).await;
    let Ok(stored) = stored else {
        // Try again on the next video rather than treating a busy database as an empty count
        return;
    };
    let parsed = stored.as_deref().and_then(|v| {
        let (day, secs) = v.trim().split_once(' ')?;
        let secs = secs.parse::<f64>().ok().filter(|s| s.is_finite() && *s >= 0.0)?;
        Some((day.parse::<u64>().ok()?, secs))
    });
    budget.restore(space, parsed);
}

/// Saves `space`'s count for `day`, after each transcript (taken or given back).
pub async fn save(db: &crate::db::Database, budget: &Budget, space: &str, day: u64) {
    // One save at a time, each with the count as it is then, so an older count never lands last
    static SAVING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    let _one = SAVING.lock().await;
    let secs = budget.used(space, day);
    let _ = db.set_setting(&used_key(space), &format!("{day} {secs}")).await;
}

const WHY_NO_KEY: &str = "this space has no OpenAI API key. Ask the person to add one in Apps & accounts, then watch it again.";
const WHY_ENGINE_OFF: &str = "the OpenAI API is turned off in Apps & accounts. Ask the person to turn it on, then watch it again.";
const WHY_HOST_OFF: &str = "this machine's OpenAI key is turned off for this space. Ask the person to add an OpenAI API key to this space in Apps & accounts, then watch it again.";
const WHY_NO_SPACE: &str = "I couldn't find your space.";

/// The space's OpenAI account (the order dictation uses), or why there is none, in words for a
/// video.
async fn source_for(state: &AppState, space: &crate::db::spaces::SpaceId) -> Result<TranscribeSource, &'static str> {
    openai_key::key_for_space(state, space).await.map(|key| TranscribeSource::OpenAi { base: transcribe::api_base(), key }).map_err(|no| match no {
        NoKey::Missing => WHY_NO_KEY,
        NoKey::EngineOff => WHY_ENGINE_OFF,
        NoKey::HostOff => WHY_HOST_OFF,
    })
}

/// Days since 1970 (UTC): the daily cap's day.
fn today() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() / 86_400).unwrap_or(0)
}

/// Seconds of sound sent per space per day. Kept in memory and saved in the space's settings
/// ([`load`] and [`save`]), so a restart carries on with the day's count.
pub struct Budget {
    per_day: f64,
    used: Mutex<HashMap<String, (u64, f64)>>,
    /// Spaces whose saved count has been read since the start.
    loaded: Mutex<std::collections::HashSet<String>>,
}

static BUDGET: LazyLock<Budget> = LazyLock::new(|| Budget::new(DAY_AUDIO_SECS));

impl Budget {
    pub fn new(per_day: f64) -> Self {
        Budget { per_day, used: Mutex::new(HashMap::new()), loaded: Mutex::new(Default::default()) }
    }

    fn needs_load(&self, space: &str) -> bool {
        !self.loaded.lock().unwrap_or_else(|e| e.into_inner()).contains(space)
    }

    /// Takes in a saved `(day, seconds)` once: the bigger of it and what is counted already that
    /// day, so a reservation made meanwhile is never lost.
    fn restore(&self, space: &str, saved: Option<(u64, f64)>) {
        let mut loaded = self.loaded.lock().unwrap_or_else(|e| e.into_inner());
        if !loaded.insert(space.to_string()) {
            return;
        }
        let Some((day, secs)) = saved else { return };
        let mut used = self.used.lock().unwrap_or_else(|e| e.into_inner());
        match used.get_mut(space) {
            Some((d, s)) if *d == day => *s = s.max(secs),
            Some((d, _)) if *d > day => {}
            _ => {
                used.insert(space.to_string(), (day, secs));
            }
        }
    }

    /// Seconds of `space`'s `day` counted so far.
    fn used(&self, space: &str, day: u64) -> f64 {
        let used = self.used.lock().unwrap_or_else(|e| e.into_inner());
        used.get(space).filter(|(d, _)| *d == day).map_or(0.0, |(_, s)| *s)
    }

    /// Takes `secs` of `space`'s day, or says how many seconds are left.
    pub fn reserve(&self, space: &str, day: u64, secs: f64) -> Result<(), f64> {
        let mut used = self.used.lock().unwrap_or_else(|e| e.into_inner());
        used.retain(|_, (d, _)| *d == day);
        let spent = used.get(space).map_or(0.0, |(_, s)| *s);
        if spent + secs > self.per_day {
            return Err((self.per_day - spent).max(0.0));
        }
        used.insert(space.to_string(), (day, spent + secs));
        Ok(())
    }

    /// Gives back a reservation whose upload failed (OpenAI bills only what it transcribed).
    pub fn refund(&self, space: &str, day: u64, secs: f64) {
        let mut used = self.used.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((d, s)) = used.get_mut(space) {
            if *d == day {
                *s = (*s - secs).max(0.0);
            }
        }
    }
}

/// "The …" → "the …" after the colon; other reasons (OpenAI …) stay as they are.
fn reason(why: &str) -> String {
    match why.strip_prefix("The ") {
        Some(rest) => format!("the {rest}"),
        None => why.to_string(),
    }
}

/// The line about what is said, after the frames; `None` when the sound wasn't looked at.
/// `source` is only asked when there is sound to send.
pub async fn said(sound: Sound, source: Result<TranscribeSource, &'static str>, budget: &Budget, space: &str, day: u64) -> Option<String> {
    heard_or_not(sound, source, budget, space, day).await.0
}

/// The last transcripts sent this run, by space, file and part, so reading a video again
/// (`read_attachment`, then `watch_video` on it) doesn't send its sound and count it twice.
/// In memory, at most [`Heard::MAX`] of them.
pub struct Heard {
    last: Mutex<std::collections::VecDeque<(String, String)>>,
}

static HEARD: LazyLock<Heard> = LazyLock::new(Heard::new);

impl Heard {
    const MAX: usize = 32;

    pub fn new() -> Self {
        Heard { last: Mutex::new(Default::default()) }
    }

    fn key(space: &str, file: &str, offset: f64, secs: f64) -> String {
        format!("{space}\n{file}\n{}\n{}", offset.to_bits(), secs.to_bits())
    }

    fn get(&self, key: &str) -> Option<String> {
        let last = self.last.lock().unwrap_or_else(|e| e.into_inner());
        last.iter().find(|(k, _)| k == key).map(|(_, line)| line.clone())
    }

    fn put(&self, key: String, line: String) {
        let mut last = self.last.lock().unwrap_or_else(|e| e.into_inner());
        last.retain(|(k, _)| *k != key);
        if last.len() >= Self::MAX {
            last.pop_front();
        }
        last.push_back((key, line));
    }
}

impl Default for Heard {
    fn default() -> Self {
        Self::new()
    }
}

/// [`said`], but a part of a file this space already had transcribed is answered from
/// [`Heard`]: nothing is sent and nothing is counted. `file` names the file ([`file_key`]).
pub async fn said_once(
    sound: Sound,
    source: Result<TranscribeSource, &'static str>,
    budget: &Budget,
    heard: &Heard,
    file: &str,
    space: &str,
    day: u64,
) -> Option<String> {
    let key = match &sound {
        Sound::Audio { offset, secs, .. } if !space.is_empty() => Some(Heard::key(space, file, *offset, *secs)),
        _ => None,
    };
    if let Some(line) = key.as_deref().and_then(|k| heard.get(k)) {
        return Some(line);
    }
    let (line, transcribed) = heard_or_not(sound, source, budget, space, day).await;
    if let (Some(key), Some(line), true) = (key, &line, transcribed) {
        heard.put(key, line.clone());
    }
    line
}

/// [`said`]'s line, and whether it is a transcript OpenAI sent back.
async fn heard_or_not(sound: Sound, source: Result<TranscribeSource, &'static str>, budget: &Budget, space: &str, day: u64) -> (Option<String>, bool) {
    let mut transcribed = false;
    let line = said_line(sound, source, budget, space, day, &mut transcribed).await;
    (line, transcribed)
}

async fn said_line(
    sound: Sound,
    source: Result<TranscribeSource, &'static str>,
    budget: &Budget,
    space: &str,
    day: u64,
    transcribed: &mut bool,
) -> Option<String> {
    let (m4a, offset, secs) = match sound {
        Sound::NotRead => return None,
        Sound::NoTrack => return Some("What is said: nothing. The video has no sound track.".into()),
        Sound::Silent => return Some("What is said: nothing. Its sound track is silent.".into()),
        Sound::TooLong(len) => {
            return Some(format!(
                "{NOT_TRANSCRIBED}its sound is {} long, and at most 10 minutes are transcribed at a time. Ask for a part of up to 10 minutes with from and to.",
                clock(len)
            ))
        }
        Sound::Unread(why) => return Some(format!("{NOT_TRANSCRIBED}{why}.")),
        Sound::Audio { m4a, offset, secs } => (m4a, offset, secs),
    };
    let source = match source {
        Ok(s) => s,
        Err(why) => return Some(format!("{NOT_TRANSCRIBED}{}", reason(why))),
    };
    let billed = secs.ceil();
    if let Err(left) = budget.reserve(space, day, billed) {
        let per_day = (budget.per_day / 60.0).round();
        return Some(if left < 1.0 {
            format!("{NOT_TRANSCRIBED}this space has used all {per_day} of today's minutes of video transcripts. The count starts over at midnight UTC.")
        } else {
            let left = time_left(left);
            format!(
                "{NOT_TRANSCRIBED}only {left} of this space's {per_day} minutes of video transcripts for today are left. Ask for a part of {left} or less with from and to."
            )
        });
    }
    match transcribe::send_timed(&source, axum::body::Bytes::from(m4a), "audio.m4a").await {
        Ok(segments) => {
            *transcribed = true;
            Some(said_text(&segments, offset))
        }
        Err(why) => {
            budget.refund(space, day, billed);
            Some(format!("{NOT_TRANSCRIBED}{}", reason(why)))
        }
    }
}

/// What is left of the day's transcripts, rounded down: whole minutes from a minute up, else seconds.
fn time_left(secs: f64) -> String {
    let (n, unit) = if secs >= 60.0 { ((secs / 60.0).floor() as u64, "minute") } else { (secs.floor() as u64, "second") };
    if n == 1 {
        format!("1 {unit}")
    } else {
        format!("{n} {unit}s")
    }
}

/// "What is said" with each stretch's time in the video, cut at [`MAX_SAID_CHARS`].
fn said_text(segments: &[Segment], offset: f64) -> String {
    if segments.is_empty() {
        return "What is said: no words. It has sound (music or noise, say), but no speech.".into();
    }
    let mut out = String::from("What is said:");
    for (i, s) in segments.iter().enumerate() {
        let line = format!("\n{}–{} \"{}\"", clock(offset + s.start), clock(offset + s.end), s.text.replace('\n', " "));
        if out.len() + line.len() > MAX_SAID_CHARS {
            out.push_str(&format!("\n[… cut: {} more lines. Ask for a part with from and to.]", segments.len() - i));
            break;
        }
        out.push_str(&line);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn audio(secs: f64) -> Sound {
        Sound::Audio { m4a: vec![0u8; 64], offset: 0.0, secs }
    }

    #[test]
    fn from_and_to_must_be_numbers() {
        assert_eq!(span_of(&json!({})), Ok(Span::default()));
        assert_eq!(span_of(&json!({"from": 2, "to": 4.5})), Ok(Span { from: Some(2.0), to: Some(4.5) }));
        assert_eq!(span_of(&json!({"from": "2"})).unwrap_err(), "from is a number of seconds, like 12 or 12.5.");
    }

    /// A path is resolved like read_file's: `..`, absolute paths and links out are refused with
    /// bot_files::OUTSIDE, in any of the folders tried.
    #[test]
    fn a_path_outside_the_folder_is_refused() {
        let tmp = tempfile::tempdir().unwrap();
        let ws = tmp.path().join("ws");
        let other = tmp.path().join("other");
        std::fs::create_dir_all(ws.join("downloads")).unwrap();
        std::fs::create_dir_all(&other).unwrap();
        std::fs::write(other.join("secret.mp4"), b"\0\0\0\x20ftypisom\0\0\0\0").unwrap();
        let folders = vec![ws.clone()];
        for raw in ["../other/secret.mp4", "/etc/passwd", "downloads/../../other/secret.mp4"] {
            assert_eq!(open_in(&folders, raw).unwrap_err(), super::super::bot_files::OUTSIDE, "{raw}");
        }
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(other.join("secret.mp4"), ws.join("downloads/link.mp4")).unwrap();
            assert_eq!(open_in(&folders, "downloads/link.mp4").unwrap_err(), super::super::bot_files::OUTSIDE);
        }
        assert_eq!(open_in(&folders, "downloads/none.mp4").unwrap_err(), "There's no downloads/none.mp4 in your folder.");
    }

    /// The type comes from the bytes, never the name; the second folder is tried (downloads).
    #[test]
    fn a_non_video_path_is_refused_with_a_plain_sentence() {
        let tmp = tempfile::tempdir().unwrap();
        let (a, b) = (tmp.path().join("a"), tmp.path().join("b"));
        std::fs::create_dir_all(b.join("downloads")).unwrap();
        std::fs::create_dir_all(&a).unwrap();
        std::fs::write(b.join("downloads/notes.mp4"), b"just some text, named like a video").unwrap();
        std::fs::write(b.join("downloads/pic.mp4"), b"\x89PNG\r\n\x1a\n\0\0\0\0").unwrap();
        let mut mp4 = b"\0\0\0\x20ftypisom\0\0\x02\0isomiso2avc1mp41".to_vec();
        mp4.resize(100, 0);
        std::fs::write(b.join("downloads/flow.bin"), &mp4).unwrap();
        let folders = vec![a, b.clone()];
        assert_eq!(open_in(&folders, "downloads/notes.mp4").unwrap_err(), "downloads/notes.mp4 isn't a video (MP4, MOV or WebM), so I can't watch it.");
        assert_eq!(open_in(&folders, "downloads/pic.mp4").unwrap_err(), "downloads/pic.mp4 isn't a video (MP4, MOV or WebM), so I can't watch it.");
        assert!(open_in(&folders, "downloads").unwrap_err().starts_with("downloads is a folder."));
        let (path, mime, size) = open_in(&folders, "downloads/flow.bin").unwrap();
        assert_eq!((mime, size), ("video/mp4", 100));
        assert_eq!(path, b.join("downloads/flow.bin").canonicalize().unwrap());
    }

    #[tokio::test]
    async fn no_openai_account_says_why_in_one_line() {
        let b = Budget::new(DAY_AUDIO_SECS);
        let line = said(audio(8.0), Err(WHY_NO_KEY), &b, "s1", 1).await.unwrap();
        assert_eq!(line, "This video has sound, but it wasn't transcribed: this space has no OpenAI API key. Ask the person to add one in Apps & accounts, then watch it again.");
        assert_eq!(b.reserve("s1", 1, DAY_AUDIO_SECS), Ok(()), "nothing was counted");
        assert_eq!(said(Sound::Silent, Err(WHY_NO_KEY), &b, "s1", 1).await.unwrap(), "What is said: nothing. Its sound track is silent.");
        assert_eq!(said(Sound::NoTrack, Err(""), &b, "s1", 1).await.unwrap(), "What is said: nothing. The video has no sound track.");
        assert_eq!(said(Sound::NotRead, Err(""), &b, "s1", 1).await, None);
    }

    #[tokio::test]
    async fn the_other_reasons_ask_the_person() {
        let b = Budget::new(DAY_AUDIO_SECS);
        assert_eq!(
            said(audio(8.0), Err(WHY_ENGINE_OFF), &b, "s1", 1).await.unwrap(),
            "This video has sound, but it wasn't transcribed: the OpenAI API is turned off in Apps & accounts. Ask the person to turn it on, then watch it again."
        );
        assert_eq!(
            said(audio(8.0), Err(WHY_HOST_OFF), &b, "s1", 1).await.unwrap(),
            "This video has sound, but it wasn't transcribed: this machine's OpenAI key is turned off for this space. Ask the person to add an OpenAI API key to this space in Apps & accounts, then watch it again."
        );
    }

    #[test]
    fn time_left_is_whole_minutes_or_seconds_rounded_down() {
        assert_eq!(time_left(10.0), "10 seconds");
        assert_eq!(time_left(1.9), "1 second");
        assert_eq!(time_left(59.9), "59 seconds");
        assert_eq!(time_left(60.0), "1 minute");
        assert_eq!(time_left(119.0), "1 minute");
        assert_eq!(time_left(1530.0), "25 minutes");
    }

    fn fake() -> TranscribeSource {
        TranscribeSource::OpenAi { base: "http://127.0.0.1:9".into(), key: "sk-fake".into() }
    }

    #[tokio::test]
    async fn the_caps_stop_before_anything_is_sent() {
        let b = Budget::new(DAY_AUDIO_SECS);
        // Over 10 minutes in one video: never sent
        let line = said(Sound::TooLong(754.0), Ok(fake()), &b, "s1", 1).await.unwrap();
        assert_eq!(
            line,
            "This video has sound, but it wasn't transcribed: its sound is 12:34.0 long, and at most 10 minutes are transcribed at a time. \
             Ask for a part of up to 10 minutes with from and to."
        );
        // 60 minutes a day per space
        assert_eq!(b.reserve("s1", 1, 3590.0), Ok(()));
        let line = said(audio(30.0), Ok(fake()), &b, "s1", 1).await.unwrap();
        assert_eq!(line, "This video has sound, but it wasn't transcribed: only 10 seconds of this space's 60 minutes of video transcripts for today are left. Ask for a part of 10 seconds or less with from and to.");
        assert_eq!(b.reserve("s1", 1, 10.0), Ok(()));
        let line = said(audio(1.0), Ok(fake()), &b, "s1", 1).await.unwrap();
        assert_eq!(line, "This video has sound, but it wasn't transcribed: this space has used all 60 of today's minutes of video transcripts. The count starts over at midnight UTC.");
        // Another space and the next day have their own
        assert_eq!(b.reserve("s2", 1, 3600.0), Ok(()));
        assert_eq!(b.reserve("s1", 2, 3600.0), Ok(()));
        assert_eq!(b.reserve("s1", 2, 1.0), Err(0.0));
        b.refund("s1", 2, 60.0);
        assert_eq!(b.reserve("s1", 2, 60.0), Ok(()), "a failed upload gives its minutes back");
    }

    /// A stub OpenAI that answers every request with `status` and `body` once.
    async fn stub(status: &str, body: String) -> String {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let status = status.to_string();
        tokio::spawn(async move {
            let (mut s, _) = listener.accept().await.unwrap();
            let mut buf = vec![0u8; 64 * 1024];
            let mut got = Vec::new();
            // Read the head and the body it declares
            loop {
                let n = s.read(&mut buf).await.unwrap_or(0);
                if n == 0 {
                    break;
                }
                got.extend_from_slice(&buf[..n]);
                let text = String::from_utf8_lossy(&got).to_string();
                if let Some(end) = text.find("\r\n\r\n") {
                    let len = text[..end]
                        .lines()
                        .find_map(|l| l.to_ascii_lowercase().strip_prefix("content-length:").map(|v| v.trim().parse::<usize>().unwrap_or(0)));
                    if len.is_none_or(|len| got.len() >= end + 4 + len) {
                        break;
                    }
                }
            }
            let resp = format!("HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
            let _ = s.write_all(resp.as_bytes()).await;
            let _ = s.shutdown().await;
        });
        format!("http://{addr}")
    }

    /// OpenAI refuses the key and quotes it back: the bot gets a plain reason, never the key or
    /// OpenAI's words, and the minutes are given back.
    #[tokio::test]
    async fn the_transcript_never_contains_the_key() {
        let key = "sk-proj-SECRETSECRET1234";
        let body = json!({"error": {"message": format!("Incorrect API key provided: {key}. You can find your API key at https://platform.openai.com"), "code": "invalid_api_key"}}).to_string();
        let base = stub("401 Unauthorized", body).await;
        let b = Budget::new(DAY_AUDIO_SECS);
        let line = said(audio(8.0), Ok(TranscribeSource::OpenAi { base, key: key.into() }), &b, "s1", 1).await.unwrap();
        assert_eq!(line, "This video has sound, but it wasn't transcribed: the OpenAI key was refused.");
        assert!(!line.contains(key) && !line.contains("SECRET") && !line.contains("Incorrect"), "{line}");
        assert_eq!(b.reserve("s1", 1, DAY_AUDIO_SECS), Ok(()), "refunded");
    }

    /// OpenAI takes the upload and never answers: the transcript step stops at its timeout, says so
    /// in plain words, and gives the minutes back (#1671).
    #[tokio::test]
    async fn a_transcript_that_takes_too_long_stops_and_says_so() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let held = tokio::spawn(async move {
            let (s, _) = listener.accept().await.unwrap();
            // Keep the connection open, unanswered, until the test is over
            std::future::pending::<()>().await;
            drop(s);
        });
        let b = Budget::new(DAY_AUDIO_SECS);
        let start = std::time::Instant::now();
        let line = said(audio(8.0), Ok(TranscribeSource::OpenAi { base, key: "sk-x".into() }), &b, "s1", 1).await.unwrap();
        held.abort();
        assert_eq!(line, format!("{NOT_TRANSCRIBED}{}", reason(transcribe::WHY_TIMEOUT)));
        assert!(line.contains("didn't answer in time"), "{line}");
        // Bounded by the timeout (two models at most), not by the stub
        assert!(start.elapsed() < transcribe::TIMEOUT * 2 + std::time::Duration::from_secs(5), "{:?}", start.elapsed());
        assert_eq!(b.reserve("s1", 1, DAY_AUDIO_SECS), Ok(()), "refunded");
    }

    #[tokio::test]
    async fn timed_segments_come_back_at_their_place_in_the_video() {
        let body = json!({"text": "Welcome. Bye.", "segments": [
            {"start": 1.2, "end": 3.0, "text": " Welcome to the demo."},
            {"start": 3.5, "end": 4.0, "text": "Bye."}
        ]})
        .to_string();
        let base = stub("200 OK", body).await;
        let b = Budget::new(DAY_AUDIO_SECS);
        let sound = Sound::Audio { m4a: vec![0u8; 64], offset: 10.0, secs: 5.0 };
        let line = said(sound, Ok(TranscribeSource::OpenAi { base, key: "sk-x".into() }), &b, "s1", 1).await.unwrap();
        assert_eq!(line, "What is said:\n0:11.2–0:13.0 \"Welcome to the demo.\"\n0:13.5–0:14.0 \"Bye.\"");
        assert_eq!(b.reserve("s1", 1, DAY_AUDIO_SECS), Err(DAY_AUDIO_SECS - 5.0), "5 s counted");
    }

    /// The day's count is saved, so a restart (a new `Budget`, read back from the database) doesn't
    /// give the space another hour: 3,500 s used, then a 300 s video is refused.
    #[tokio::test]
    async fn the_days_count_survives_a_restart() {
        let tmp = tempfile::tempdir().unwrap();
        let db = crate::db::Database::init(tmp.path()).await.unwrap();
        let before = Budget::new(DAY_AUDIO_SECS);
        load(&db, &before, "s1").await;
        assert_eq!(before.reserve("s1", 7, 3500.0), Ok(()));
        save(&db, &before, "s1", 7).await;

        // The restart: a fresh count, read from the store on first use
        let after = Budget::new(DAY_AUDIO_SECS);
        load(&db, &after, "s1").await;
        let line = said(audio(300.0), Ok(fake()), &after, "s1", 7).await.unwrap();
        assert_eq!(
            line,
            "This video has sound, but it wasn't transcribed: only 1 minute of this space's 60 minutes of video transcripts for today are left. Ask for a part of 1 minute or less with from and to."
        );
        assert_eq!(after.reserve("s1", 7, 101.0), Err(100.0), "100 s left after the restart");
        // Another space and the next day still have their own hour
        load(&db, &after, "s2").await;
        assert_eq!(after.reserve("s2", 7, DAY_AUDIO_SECS), Ok(()));
        assert_eq!(after.reserve("s1", 8, DAY_AUDIO_SECS), Ok(()));
        // A value that isn't "<day> <seconds>" counts as nothing
        db.set_setting(&used_key("s3"), "lots").await.unwrap();
        let again = Budget::new(DAY_AUDIO_SECS);
        load(&db, &again, "s3").await;
        assert_eq!(again.reserve("s3", 7, DAY_AUDIO_SECS), Ok(()));
    }

    /// The same part of the same video, read again by the same space (read_attachment, then
    /// watch_video): the transcript comes back without sending the sound or counting it again.
    #[tokio::test]
    async fn the_same_part_of_the_same_video_is_sent_and_counted_once() {
        let body = json!({"text": "Hi.", "segments": [{"start": 0.5, "end": 1.5, "text": "Hi."}]}).to_string();
        // The stub answers once: a second upload would fail
        let base = stub("200 OK", body).await;
        let src = || Ok(TranscribeSource::OpenAi { base: base.clone(), key: "sk-x".into() });
        let b = Budget::new(DAY_AUDIO_SECS);
        let h = Heard::new();
        let first = said_once(audio(5.0), src(), &b, &h, "clip", "s1", 1).await.unwrap();
        assert_eq!(first, "What is said:\n0:00.5–0:01.5 \"Hi.\"");
        let second = said_once(audio(5.0), src(), &b, &h, "clip", "s1", 1).await.unwrap();
        assert_eq!(second, first, "answered from what was heard");
        assert_eq!(b.reserve("s1", 1, DAY_AUDIO_SECS), Err(DAY_AUDIO_SECS - 5.0), "5 s counted once");
        // Another part, another file or another space is not the same: it would be sent
        let not = "This video has sound, but it wasn't transcribed: this space has no OpenAI API key. Ask the person to add one in Apps & accounts, then watch it again.";
        let part = Sound::Audio { m4a: vec![0u8; 64], offset: 10.0, secs: 5.0 };
        assert_eq!(said_once(part, Err(WHY_NO_KEY), &b, &h, "clip", "s1", 1).await.unwrap(), not);
        assert_eq!(said_once(audio(5.0), Err(WHY_NO_KEY), &b, &h, "other", "s1", 1).await.unwrap(), not);
        assert_eq!(said_once(audio(5.0), Err(WHY_NO_KEY), &b, &h, "clip", "s2", 1).await.unwrap(), not);
        // Only the last few are kept
        for i in 0..Heard::MAX {
            h.put(format!("k{i}"), "x".into());
        }
        assert_eq!(said_once(audio(5.0), Err(WHY_NO_KEY), &b, &h, "clip", "s1", 1).await.unwrap(), not, "pushed out");
    }

    #[test]
    fn a_long_transcript_is_cut_with_a_note() {
        let segs: Vec<Segment> = (0..5000).map(|i| Segment { start: i as f64, end: i as f64 + 1.0, text: "x".repeat(40) }).collect();
        let t = said_text(&segs, 0.0);
        assert!(t.len() <= MAX_SAID_CHARS + 100, "{}", t.len());
        assert!(t.ends_with("more lines. Ask for a part with from and to.]"), "{}", &t[t.len() - 80..]);
        assert_eq!(said_text(&[], 0.0), "What is said: no words. It has sound (music or noise, say), but no speech.");
    }
}
