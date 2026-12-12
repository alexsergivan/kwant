//! `make_video` (video-tools brief B, prototype): a bot writes a short clip as one HTML page (a
//! HyperFrames composition: CSS animation, inline SVG, no outside files), kwant renders it to
//! frames, encodes them with its own ffmpeg (VP9 in WebM), posts the video in the chat as the
//! bot's file, and hands the bot the storyboard of what it made, so it checks its own work.
//!
//! Offered only when the video maker is installed in `<data>/video-maker` ([`runtime`]): Node,
//! the pinned HyperFrames and Chrome's headless shell, installed on request like dictation.
//!
//! Held short, the way [`super::video`] holds ffmpeg:
//! - What the page asks for is checked first ([`read_spec`]): at most [`MAX_SECS`] seconds,
//!   [`MAX_FPS`] fps and 1920×1080, at most [`MAX_HTML_BYTES`], no outside addresses.
//! - The page is the only file: kwant writes it into a fresh folder of its own, and HyperFrames
//!   runs with `--refuse-outside-files`.
//! - No network: HyperFrames' restricted page network (Chrome goes through its proxy, which refuses
//!   loopback and private addresses) plus [`JAIL`] preloaded into its Node, which refuses every
//!   socket that isn't loopback and every DNS lookup. Proxy variables point at a closed port.
//! - No browser profile, no home: HOME and TMPDIR are inside the job folder, removed afterwards.
//! - No telemetry, update checks, skill installs or `.env` reads (the HyperFrames opt-outs).
//! - Its own process group (killed on the deadline), nice 10, no core files, a size cap per
//!   written file, one render at a time on the server, one worker.
use super::continuity::SelfScope;
use super::video::{self, Span};
use super::AppState;
use serde_json::{json, Value};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant};
use tokio::io::{AsyncRead, AsyncReadExt};

pub const TOOL: &str = "make_video";
/// Longest clip, in seconds.
pub const MAX_SECS: f64 = 30.0;
/// Most frames per second.
pub const MAX_FPS: u32 = 30;
/// Largest frame: 1920×1080 either way round.
pub const MAX_EDGE: u32 = 1920;
pub const MAX_PIXELS: u32 = 1920 * 1080;
/// The page itself.
pub const MAX_HTML_BYTES: usize = 256 * 1024;
/// Every file a render writes (one PNG frame, Chrome's cache files) and the encoded video.
const MAX_FILE_BYTES: u64 = 64 * 1024 * 1024;
/// All the frames together.
const MAX_FRAMES_BYTES: u64 = 1024 * 1024 * 1024;
/// ffmpeg's address space while it encodes (Linux; best-effort elsewhere, as in video.rs).
const ENCODE_AS: u64 = 2 * 1024 * 1024 * 1024;
/// Output kept from a run, for the error line.
const MAX_OUT: usize = 64 * 1024;
/// The network cut preloaded into HyperFrames' Node.
pub const JAIL: &str = include_str!("jail.cjs");
/// The installed folder, inside kwant's data folder.
pub const DIR: &str = "video-maker";

static SLOT: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(1);

pub const NOT_INSTALLED: &str = "Video making isn't installed on this computer. The person can turn it on in Settings (it downloads about 190 MB).";
pub const NO_VP9: &str = "This computer's ffmpeg can't write WebM (VP9), so the video can't be encoded.";

pub fn tool() -> Value {
    json!({
        "name": TOOL,
        "description": format!("Make a short video from one HTML page and post it in this chat as your file. The page is a HyperFrames \
            composition: a root element with data-composition-id, data-width, data-height, data-fps, data-duration (seconds) and \
            data-no-timeline; timed elements have class=\"clip\" with data-start and data-duration; animate with CSS @keyframes \
            (finite, fill-mode both), inline SVG and data: images. No outside files or addresses: the network is off while it renders. \
            At most {} s, {MAX_FPS} fps, 1920x1080. You get back a storyboard of the frames: check it shows what you meant \
            before you tell the person it's done.", MAX_SECS as u32),
        "inputSchema": {
            "type": "object",
            "properties": {
                "html": {"type": "string", "description": "The whole composition page"},
                "name": {"type": "string", "description": "File name shown to the person, like launch-teaser.webm"},
            },
            "required": ["html", "name"],
        },
    })
}

/// What the page asks for.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Spec {
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub secs: f64,
}

impl Spec {
    pub fn frames(&self) -> u64 {
        (self.secs * self.fps as f64).round() as u64
    }
}

/// The value of `attr` in one tag's text (`<div a="1" b='2'>`), quoted either way.
fn attr<'a>(tag: &'a str, attr: &str) -> Option<&'a str> {
    let lower = tag.to_ascii_lowercase();
    let mut from = 0;
    while let Some(i) = lower[from..].find(attr).map(|i| i + from) {
        let before = lower[..i].chars().last();
        let rest = lower[i + attr.len()..].trim_start();
        from = i + attr.len();
        if !before.is_some_and(char::is_whitespace) || !rest.starts_with('=') {
            continue;
        }
        let at = tag.len() - rest.len() + 1;
        let v = tag[at..].trim_start();
        let q = v.chars().next()?;
        if q == '"' || q == '\'' {
            return v[1..].find(q).map(|end| &v[1..1 + end]);
        }
        return Some(v.split(|c: char| c.is_whitespace() || c == '>').next().unwrap_or(""));
    }
    None
}

/// Addresses a page may hold: XML namespaces are names, never fetched.
const NAMESPACES: [&str; 2] = ["http://www.w3.org/", "https://www.w3.org/"];

/// The page checked, and what it asks for; else one plain sentence for the bot.
pub fn read_spec(html: &str) -> Result<Spec, String> {
    if html.trim().is_empty() {
        return Err("html is empty: give the whole composition page.".into());
    }
    if html.len() > MAX_HTML_BYTES {
        return Err(format!("The page is larger than {} KB; keep it to one short composition.", MAX_HTML_BYTES / 1024));
    }
    let lower = html.to_ascii_lowercase();
    // One page, nothing else: no other compositions, files or addresses
    if lower.contains("data-composition-src") {
        return Err("Put everything in this one page: data-composition-src (another file) isn't supported here.".into());
    }
    for scheme in ["http://", "https://", "file:", "ws://", "wss://", "ftp://"] {
        let mut from = 0;
        while let Some(i) = lower[from..].find(scheme).map(|i| i + from) {
            if !NAMESPACES.iter().any(|ns| lower[i..].starts_with(ns)) {
                return Err(format!(
                    "The page names an outside address ({}…). The network is off while a video renders: use inline SVG, CSS and data: images.",
                    html[i..].chars().take(40).take_while(|c| !matches!(c, '"' | '\'' | ')' | ' ' | '<' | '>')).collect::<String>()
                ));
            }
            from = i + scheme.len();
        }
    }
    let Some(at) = lower.find("data-composition-id") else {
        return Err("The page needs a root element with data-composition-id, data-width, data-height, data-fps and data-duration.".into());
    };
    let start = lower[..at].rfind('<').ok_or("The composition root isn't a tag.")?;
    let end = lower[at..].find('>').map(|e| e + at).ok_or("The composition root isn't a tag.")?;
    let tag = &html[start..=end];
    let whole = |k: &str| -> Result<u32, String> {
        let v = attr(tag, k).ok_or_else(|| format!("The composition root needs {k}."))?;
        v.trim().parse::<u32>().map_err(|_| format!("{k} is a whole number, like 1280 (not \"{v}\")."))
    };
    let (width, height, fps) = (whole("data-width")?, whole("data-height")?, whole("data-fps")?);
    let d = attr(tag, "data-duration").ok_or("The composition root needs data-duration (seconds).")?;
    let secs = d.trim().trim_end_matches('s').parse::<f64>().map_err(|_| format!("data-duration is seconds, like 5 (not \"{d}\")."))?;
    if !(secs.is_finite() && secs > 0.0) {
        return Err("data-duration is more than 0 seconds.".into());
    }
    if secs > MAX_SECS {
        return Err(format!("A video can be at most {} seconds; this one asks for {secs}.", MAX_SECS as u32));
    }
    if !(1..=MAX_FPS).contains(&fps) {
        return Err(format!("data-fps is 1 to {MAX_FPS}."));
    }
    if width < 16 || height < 16 || width > MAX_EDGE || height > MAX_EDGE || width * height > MAX_PIXELS {
        return Err("The frame is 16 to 1920 pixels a side and at most 1920x1080 (or 1080x1920).".into());
    }
    if width % 2 == 1 || height % 2 == 1 {
        return Err("data-width and data-height are even numbers (the video's colour format needs it).".into());
    }
    Ok(Spec { width, height, fps, secs })
}

/// The file name the person sees: cleaned like any shared file, always `.webm`.
pub fn video_name(raw: &str) -> String {
    let base = super::attachments::clean_name(raw.trim());
    let stem = match base.rsplit_once('.') {
        Some((s, _)) if !s.is_empty() => s.to_string(),
        _ => base,
    };
    let stem = if stem.trim().is_empty() || stem == "file" { "video".to_string() } else { stem };
    format!("{stem}.webm")
}

/// The installed video maker.
#[derive(Debug, Clone)]
pub struct Runtime {
    pub node: PathBuf,
    pub cli: PathBuf,
    pub chrome: PathBuf,
}

/// `<data>/video-maker` when Node, HyperFrames and the headless shell are all there. Not on
/// Windows yet (the prototype's layout and limits are Unix ones).
pub fn runtime(data_dir: &Path) -> Option<Runtime> {
    if cfg!(windows) {
        return None;
    }
    let dir = data_dir.join(DIR);
    let r = Runtime {
        node: dir.join("node/bin/node"),
        cli: dir.join("hyperframes/node_modules/hyperframes/dist/cli.js"),
        chrome: dir.join("chrome/chrome-headless-shell"),
    };
    (r.node.is_file() && r.cli.is_file() && r.chrome.is_file()).then_some(r)
}

/// Offered to a turn only with the video maker installed.
pub fn offered(state: &AppState) -> bool {
    runtime(&state.config.data_dir).is_some()
}

/// `NODE_OPTIONS` that preloads `jail`, quoted so a data folder with a space or a quote still
/// loads it (Node splits NODE_OPTIONS on spaces outside double quotes, `\` escapes). A path that
/// isn't UTF-8 comes out wrong and Node refuses to start: no render, so it fails closed.
pub fn node_options(jail: &Path) -> OsString {
    let path = jail.to_string_lossy().replace('\\', "\\\\").replace('"', "\\\"");
    format!("--require \"{path}\"").into()
}

/// The environment of a render: nothing from kwant's own, the HyperFrames opt-outs, the network
/// cut, and a home and temp folder inside the job.
pub fn render_env(rt: &Runtime, job: &Path, tools: &video::Tools) -> Vec<(&'static str, OsString)> {
    let node_bin = rt.node.parent().map(Path::to_path_buf).unwrap_or_default();
    let mut path = node_bin.into_os_string();
    path.push(":/usr/bin:/bin");
    let at = |p: &str| job.join(p).into_os_string();
    let preload = node_options(&job.join("jail.cjs"));
    let closed = || OsString::from("http://127.0.0.1:9");
    let on = || OsString::from("1");
    vec![
        ("PATH", path),
        ("LC_ALL", "C".into()),
        ("HOME", at("home")),
        ("TMPDIR", at("tmp")),
        ("XDG_CONFIG_HOME", at("home/.config")),
        ("XDG_CACHE_HOME", at("home/.cache")),
        ("HYPERFRAMES_CONFIG_DIR", at("home/hf-config")),
        ("HYPERFRAMES_CACHE_DIR", at("home/hf-cache")),
        ("HYPERFRAMES_NO_TELEMETRY", on()),
        ("DO_NOT_TRACK", on()),
        ("HYPERFRAMES_NO_UPDATE_CHECK", on()),
        ("HYPERFRAMES_SKIP_SKILLS", on()),
        ("HYPERFRAMES_NO_AUTO_INSTALL", on()),
        ("HYPERFRAMES_NO_OPTIONAL_INSTALL", on()),
        ("HYPERFRAMES_NO_CAPTURE_DOTENV", on()),
        ("PRODUCER_HEADLESS_SHELL_PATH", rt.chrome.clone().into_os_string()),
        ("PRODUCER_RESTRICT_PAGE_NETWORK", "true".into()),
        ("HYPERFRAMES_FFMPEG_PATH", tools.ffmpeg.clone().into_os_string()),
        ("HYPERFRAMES_FFPROBE_PATH", tools.ffprobe.clone().into_os_string()),
        ("NODE_OPTIONS", preload),
        ("HTTP_PROXY", closed()),
        ("HTTPS_PROXY", closed()),
        ("ALL_PROXY", closed()),
        ("http_proxy", closed()),
        ("https_proxy", closed()),
        ("all_proxy", closed()),
        ("NO_PROXY", OsString::new()),
        ("no_proxy", OsString::new()),
    ]
}

/// HyperFrames' arguments: the job's page to PNG frames, one worker, nothing from outside it.
pub fn render_args(rt: &Runtime) -> Vec<OsString> {
    let mut a = vec![rt.cli.clone().into_os_string()];
    a.extend(["render", "comp", "--format", "png-sequence", "-w", "1", "--refuse-outside-files", "-o", "frames"].map(OsString::from));
    a
}

/// ffmpeg's arguments: the frames to VP9 in WebM, files only, 2 threads.
pub fn encode_args(spec: &Spec) -> Vec<OsString> {
    let fps = spec.fps.to_string();
    [
        "-nostdin", "-v", "error", "-protocol_whitelist", "file", "-f", "image2", "-framerate", &fps, "-i", "frames/frame_%06d.png",
        "-frames:v", &spec.frames().to_string(), "-c:v", "libvpx-vp9", "-b:v", "0", "-crf", "33", "-deadline", "good", "-cpu-used", "8",
        "-row-mt", "1", "-threads", "2", "-pix_fmt", "yuv420p", "-an", "-f", "webm", "-y", "out.webm",
    ]
    .iter()
    .map(OsString::from)
    .collect()
}

/// The render deadline: a minute to start Chrome, then 10 s of work per second of video.
pub fn render_deadline(spec: &Spec) -> Duration {
    Duration::from_secs(60 + (spec.secs.ceil() as u64) * 10)
}

/// The frames HyperFrames wrote: all of them, named in order, none too big. Their count, or why not.
pub fn check_frames(dir: &Path, spec: &Spec) -> Result<u64, String> {
    let rd = std::fs::read_dir(dir).map_err(|_| "The render wrote no frames.".to_string())?;
    let (mut n, mut total) = (0u64, 0u64);
    for e in rd {
        let e = e.map_err(|_| "The frames couldn't be read.".to_string())?;
        let name = e.file_name();
        let name = name.to_string_lossy();
        let ok_name = name.strip_prefix("frame_").and_then(|r| r.strip_suffix(".png")).is_some_and(|d| d.len() == 6 && d.bytes().all(|b| b.is_ascii_digit()));
        let meta = e.metadata().map_err(|_| "The frames couldn't be read.".to_string())?;
        if !ok_name || !meta.is_file() {
            return Err("The render wrote something other than frames.".into());
        }
        total += meta.len();
        n += 1;
    }
    let want = spec.frames();
    if n == 0 || n.abs_diff(want) > 1 || total > MAX_FRAMES_BYTES {
        return Err(format!("The render wrote {n} frames; {want} were expected."));
    }
    Ok(n)
}

/// A temp folder removed when dropped.
struct Job(PathBuf);

impl Drop for Job {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[derive(Debug, PartialEq)]
pub enum RunError {
    Timeout,
    /// It ran and failed: the last lines it printed, the job's paths taken out.
    Failed(String),
    Spawn,
}

async fn read_tail<R: AsyncRead + Unpin>(r: Option<R>) -> String {
    let Some(mut r) = r else { return String::new() };
    let mut out = Vec::new();
    let mut buf = vec![0u8; 16 * 1024];
    while let Ok(n) = r.read(&mut buf).await {
        if n == 0 {
            break;
        }
        out.extend_from_slice(&buf[..n]);
        if out.len() > MAX_OUT {
            out.drain(..out.len() - MAX_OUT);
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// The last few lines of a failed run that say what went wrong, without kwant's paths.
pub fn error_lines(out: &str, job: &Path) -> String {
    let job = job.to_string_lossy();
    let lines: Vec<&str> = out.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with("@hf-result")).collect();
    let tail = lines[lines.len().saturating_sub(6)..].join("\n");
    tail.replace(job.as_ref(), ".").chars().take(1500).collect()
}

/// Runs one program held short: a clean environment (`env` only), its own process group killed on
/// the deadline, nice 10, no core files, `fsize` per written file, and on Linux `address_space`
/// when given (not for Chrome, which reserves far more than it uses).
async fn run(bin: &Path, args: &[OsString], env: &[(&'static str, OsString)], cwd: &Path, until: Instant, fsize: u64, address_space: Option<u64>) -> Result<(), RunError> {
    // the limits are set in the unix pre_exec block only
    #[cfg(not(unix))]
    let _ = (fsize, address_space);
    let left = until.checked_duration_since(Instant::now()).filter(|d| !d.is_zero()).ok_or(RunError::Timeout)?;
    let mut cmd = tokio::process::Command::new(bin);
    cmd.args(args)
        .env_clear()
        .envs(env.iter().map(|(k, v)| (k, v)))
        .current_dir(cwd)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    #[cfg(unix)]
    // SAFETY: setsid(2), nice(2), setrlimit(2) and signal(2) are async-signal-safe and touch no
    // memory of this process
    unsafe {
        cmd.pre_exec(move || {
            libc::setsid();
            libc::nice(10);
            let limit = |res, cap: u64| {
                let lim = libc::rlimit { rlim_cur: cap as libc::rlim_t, rlim_max: cap as libc::rlim_t };
                libc::setrlimit(res, &lim)
            };
            for (res, cap) in [(libc::RLIMIT_FSIZE, fsize), (libc::RLIMIT_CORE, 0)] {
                if limit(res, cap) != 0 {
                    return Err(std::io::Error::last_os_error());
                }
            }
            if let Some(cap) = address_space {
                #[cfg(target_os = "linux")]
                if limit(libc::RLIMIT_AS, cap) != 0 {
                    return Err(std::io::Error::last_os_error());
                }
                #[cfg(not(target_os = "linux"))]
                let _ = limit(libc::RLIMIT_AS, cap);
            }
            libc::signal(libc::SIGXFSZ, libc::SIG_DFL);
            Ok(())
        });
    }
    let mut child = cmd.spawn().map_err(|_| RunError::Spawn)?;
    let mut group = crate::drivers::cli::ProcessGroup::of(&child);
    let (out, err) = (child.stdout.take(), child.stderr.take());
    let work = async {
        let (out, err) = tokio::join!(read_tail(out), read_tail(err));
        let status = child.wait().await;
        (format!("{out}\n{err}"), status)
    };
    let (text, status) = tokio::time::timeout(left, work).await.map_err(|_| RunError::Timeout)?;
    group.disarm();
    match status {
        Ok(s) if s.success() => Ok(()),
        _ => Err(RunError::Failed(text)),
    }
}

/// Whether `tools`' ffmpeg has the VP9 encoder.
async fn has_vp9(tools: &video::Tools, cwd: &Path) -> bool {
    let out = tokio::process::Command::new(&tools.ffmpeg)
        .args(["-hide_banner", "-encoders"])
        .env_clear()
        .current_dir(cwd)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .output();
    match tokio::time::timeout(Duration::from_secs(10), out).await {
        Ok(Ok(o)) => String::from_utf8_lossy(&o.stdout).lines().any(|l| l.split_whitespace().nth(1) == Some("libvpx-vp9")),
        _ => false,
    }
}

fn text(t: impl Into<String>) -> Value {
    json!([{"type": "text", "text": t.into()}])
}

/// `make_video`: MCP content blocks (a line, then the storyboard), and whether it is an error.
pub async fn tool_call(state: &AppState, scope: &SelfScope, args: &Value) -> (Value, bool) {
    if scope.origin.is_none() {
        return (text("This turn has no chat to post a video in."), true);
    }
    let Some(html) = args["html"].as_str() else {
        return (text("Give html: the whole composition page."), true);
    };
    let spec = match read_spec(html) {
        Ok(s) => s,
        Err(why) => return (text(why), true),
    };
    let name = video_name(args["name"].as_str().unwrap_or(""));
    let Some(rt) = runtime(&state.config.data_dir) else {
        return (text(NOT_INSTALLED), true);
    };
    let Some(tools) = video::tools() else {
        return (text(video::NO_FFMPEG), true);
    };
    let tmp = super::attachments::root(state).join("tmp");
    let Ok(_slot) = tokio::time::timeout(Duration::from_secs(120), SLOT.acquire()).await else {
        return (text("Another video is being made on this computer. Try again in a couple of minutes."), true);
    };
    let job = Job(tmp.join(format!("make-video-{}", uuid::Uuid::new_v4())));
    let made = async {
        for d in ["comp", "home", "tmp"] {
            tokio::fs::create_dir_all(job.0.join(d)).await?;
        }
        tokio::fs::write(job.0.join("comp/index.html"), html).await?;
        tokio::fs::write(job.0.join("jail.cjs"), JAIL).await
    };
    if made.await.is_err() {
        return (text("No room for the video's work folder on this computer."), true);
    }
    if !has_vp9(&tools, &job.0).await {
        return (text(NO_VP9), true);
    }

    let started = Instant::now();
    let env = render_env(&rt, &job.0, &tools);
    let deadline = render_deadline(&spec);
    match run(&rt.node, &render_args(&rt), &env, &job.0, started + deadline, MAX_FILE_BYTES, None).await {
        Ok(()) => {}
        Err(RunError::Timeout) => return (text(format!("Rendering took longer than {} seconds and was stopped. Make it shorter or simpler.", deadline.as_secs())), true),
        Err(RunError::Spawn) => return (text("The video maker couldn't start on this computer."), true),
        Err(RunError::Failed(out)) => return (text(format!("The page didn't render:\n{}", error_lines(&out, &job.0))), true),
    }
    let rendered = started.elapsed();
    if let Err(why) = check_frames(&job.0.join("frames"), &spec) {
        return (text(why), true);
    }
    let enc_env = vec![("LC_ALL", OsString::from("C"))];
    match run(&tools.ffmpeg, &encode_args(&spec), &enc_env, &job.0, Instant::now() + Duration::from_secs(120), MAX_FILE_BYTES, Some(ENCODE_AS)).await {
        Ok(()) => {}
        Err(RunError::Timeout) => return (text("Encoding the video took longer than 2 minutes and was stopped."), true),
        Err(_) => return (text("The frames rendered but couldn't be encoded."), true),
    }
    let Ok(file) = std::fs::File::open(job.0.join("out.webm")) else {
        return (text("The frames rendered but no video came out."), true);
    };
    let root = super::attachments::root(state);
    let stored = match super::attachments::store_file(&root, file, &name).await {
        Ok(s) if s.mime == "video/webm" => s,
        _ => return (text("The video was made but couldn't be stored."), true),
    };
    let (sha, size) = (stored.sha256.clone(), stored.size as i64);
    let posted = match super::attachments::post_file(state, scope, stored, &name, false, None).await {
        Ok(super::attachments::Posted::New(a) | super::attachments::Posted::Already(a)) => a,
        Err(why) => return (text(why), true),
    };
    tracing::info!(kwant = %scope.kwant_id, attachment_id = %posted.id, secs = spec.secs, size, render_ms = rendered.as_millis() as u64, total_ms = started.elapsed().as_millis() as u64, "make_video: made and posted a video");
    let Some(blob) = super::attachments::blob_path(&root, &sha) else {
        return (text(format!("Posted {name} in the chat (id {}), but its frames couldn't be read back.", posted.id)), false);
    };
    let seen = video::describe_with(Some(tools), &name, "video/webm", size, &blob, &tmp, Duration::from_secs(video::READ_SECS), Span::default()).await;
    let mut blocks = vec![json!({"type": "text", "text": format!(
        "Made {name} ({} s, {}x{}, {}) in {} s and posted it in the chat (id {}). Here is what it shows: check it before you tell the person it's done.",
        spec.secs, spec.width, spec.height, video::human_size(size), started.elapsed().as_secs(), posted.id
    )})];
    blocks.extend(seen.blocks);
    (Value::Array(blocks), false)
}

#[cfg(test)]
mod tests;
