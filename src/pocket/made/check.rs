//! pa12-K3 (autonomy/pocket-apps/pa12/K3/brief.md): the browser half of `pocket_make check` — the
//! part L5's dry run ([`super::dry_run`]) can't do because it never loads a page. This drives a
//! throwaway copy of the version being checked through a real, isolated, headless Chromium: 30 API
//! pretend players plus 3 browser players join the guest page and play one round through the
//! app's own buttons, and the host's big screen loads too, while the run proves the security
//! boundary around a bot-written app (CK1-CK6, DS8, SE1, SE2; autonomy/pocket-apps/pa12/rigel-cases.md
//! section 10): only the guest port is ever reachable from the check browser, the browser itself
//! is locked down and thrown away afterwards, and nothing the check collects (console lines,
//! network log, rendered text) holds a secret, a key, or a server path.
//!
//! Chrome is driven over one raw CDP connection to the page target (no Node/Playwright at
//! runtime). The app's own screen is a `sandbox="allow-scripts"` iframe with an opaque origin,
//! which Chromium runs out of process (an OOPIF): its requests, console lines and dialogs are only
//! visible on its own target. So the page session turns on flattened `Target.setAutoAttach` with
//! `waitForDebuggerOnStart`, and every target that attaches (the app frame, anything it starts)
//! gets `Fetch`/`Page`/`Log`/`Runtime` and the same auto-attach *before* it may run a line
//! (`Runtime.runIfWaitingForDebugger`). Paused requests and dialogs are answered on the session
//! that raised them; the app frame's text and buttons are read and clicked through an isolated
//! world in the frame's own session (Rework 1 item 2, K3/impl.md).
//!
//! When no Chromium is on the box, the check says so in one sentence and fails (the version does
//! not pass); `pocket_make` is off by default until R2, so this never blocks anyone today.

use super::super::{create_check_pocket, delete, guest::guest_cookie, join, mint_link, CreateRequest, HostRole, JoinRequest};
use super::super::kits::MADE_ID;
use super::{secrets, versions};
use crate::db::pocket::{AppVersionRow, NewAppVersion};
use crate::sandbox::browser::connect_cdp;
use crate::sandbox::computer;
use crate::server::AppState;
use chrono::{Duration as ChronoDuration, Utc};
use futures::{SinkExt, StreamExt};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex as StdMutex};
use std::time::Duration;
use tokio::process::{Child, Command};
use tokio::sync::{mpsc, oneshot, Semaphore};
use tokio::time::{sleep, timeout, Instant};
use tokio_tungstenite::tungstenite::Message;

/// CK5/DS8: how many browser checks may run at once per box. One number for the queue and its
/// test (Rework 1 item 6).
const SLOT_PERMITS: usize = 1;
static SLOT: Semaphore = Semaphore::const_new(SLOT_PERMITS);

const API_GUESTS: usize = 30;
const BROWSER_GUESTS: usize = 3;
/// CK3: each browser leg (one Chrome) is killed at 60s wall clock, whatever it was doing.
const WALL_CLOCK: Duration = Duration::from_secs(60);
/// CK3: `setrlimit(RLIMIT_DATA)` on the Chrome we start, inherited by every process it forks.
/// RLIMIT_DATA is a *per-process* cap (heap and private mappings of each process), not a total
/// for the whole tree: the browser, the GPU process and each renderer may each use up to this.
/// RLIMIT_AS can't be used: Chrome reserves terabytes of address space for its V8 cage and
/// PartitionAlloc up front and dies at once under a 512 MB RLIMIT_AS (Rework 1 item 1). There is
/// no Windows equivalent here; the browser legs only ever run on Linux CI (K3/impl.md).
/// 1 GiB, not 512 MB (Rework 2): RLIMIT_DATA counts each process's private writable *virtual*
/// memory, thread stacks included, not what it really uses. Google Chrome's browser process on
/// ubuntu-latest sits at 518-657 MB of it with only ~230 MB resident, so under 512 MB its GLib
/// thread pool can't start and it aborts (`g_task_thread_pool_init: assertion failed`). Renderers
/// size V8 to the limit and stay under it; a page that really eats memory still dies.
const MEMORY_CEILING_BYTES: u64 = 1024 * 1024 * 1024;
const PORT_WAIT: Duration = Duration::from_secs(10);
/// The join screen, the join itself and the app frame's *attach* each get this long.
const DOM_WAIT: Duration = Duration::from_secs(10);
/// One CDP call's reply. A frame stuck in `while(1){}` never answers its own session; the wall
/// clock is what ends that leg.
const CALL_WAIT: Duration = Duration::from_secs(5);
/// How long a leg watches after its click, for what the click set off.
const SETTLE: Duration = Duration::from_millis(1200);
/// The report keeps at most this many console/log lines, each cut to [`LOG_LINE`] characters.
const LOG_LINES: usize = 200;
const LOG_LINE: usize = 300;

/// Script-attempt names, typed with `Input.insertText` (the same path a keyboard takes), so the
/// join field's `maxlength="20"` cuts them exactly as it would for a person (QA B2: setting
/// `.value` skipped the cut and the server refused the 28-character name, so the leg never
/// joined). Each still holds a live payload after the cut: `<img src=x onerror=a` runs `a` if it's
/// ever parsed as HTML, and the other two are exactly 20 characters.
const HOSTILE_NAMES: [&str; 3] = ["<img src=x onerror=alert(1)>", "<svg onload=alert``>", "\"><svg/onload=alert`"];

/// Runs the browser check on a throwaway copy of `code`'s `version`, then deletes it. `Ok` names
/// what ran; `Err` is one plain sentence naming the first thing that failed.
pub async fn run(state: &AppState, code: &str, version: i64) -> Result<Vec<String>, String> {
    run_inner(state, code, version, WALL_CLOCK).await
}

/// Tests only (CK3, Rework 1 item 4): [`run`] with a shorter wall clock per browser leg, so the
/// `while(1){}` test doesn't spend a minute of CI per leg.
#[cfg(feature = "test-seams")]
#[doc(hidden)]
pub async fn run_with_wall_clock_for_tests(state: &AppState, code: &str, version: i64, wall: Duration) -> Result<Vec<String>, String> {
    run_inner(state, code, version, wall).await
}

async fn run_inner(state: &AppState, code: &str, version: i64, wall: Duration) -> Result<Vec<String>, String> {
    let _permit = SLOT
        .acquire()
        .await
        .map_err(|_| "Browser check: the check queue is gone. Try again.".to_string())?;

    let Some(chrome) = computer::local_chrome_path() else {
        return Err(
            // Fail closed (brief.md:46), but say plainly the app wasn't found broken: it wasn't checked.
            // kwant's Docker image has no Chromium, so this is what pocket_make sees there (K3/impl.md).
            "Browser check: not run. This kwant has no Chrome or Chromium, so the version wasn't checked in a real browser; \
             nothing was found wrong with the app, but it can't be published until it passes. Install Google Chrome or \
             Chromium on PATH, or set KWNT_CHROME_PATH to its binary, then check it again."
                .to_string(),
        );
    };

    let row = state
        .db
        .pocket_app_version(code, version)
        .await
        .map_err(|e| format!("Browser check: couldn't read the version to check: {e}"))?
        .ok_or_else(|| "Browser check: that version doesn't exist any more.".to_string())?;
    let spec: Value = serde_json::from_str(&row.spec).unwrap_or(Value::Null);

    let tw_code = throwaway_pocket(state, &spec).await?;
    let mut guard = Cleanup { state: state.clone(), code: Some(tw_code.clone()) };

    let out = steps(state, &tw_code, &row, &spec, &chrome, wall).await;

    guard.code = None;
    if let Err(e) = delete(state, &tw_code).await {
        tracing::warn!("pocket_make check (browser): deleting the check pocket failed: {}", e.message);
    }
    out
}

/// A made pocket that only this check uses: deleted at the end of the run, and crash-durable
/// otherwise (DS8: it closes in 10 minutes and the sweeper's own 60s tick ends and deletes it).
/// It is stored marked [`super::CHECK_RUN`] (made-draft-flood), so the person never sees it in
/// their list while the check runs.
async fn throwaway_pocket(state: &AppState, spec: &Value) -> Result<String, String> {
    let mut tw_spec = spec.clone();
    tw_spec["retention"] = json!("at_end");
    let min_players = (API_GUESTS + BROWSER_GUESTS + 1) as i64;
    if tw_spec.get("max_players").and_then(Value::as_i64).unwrap_or(0) < min_players {
        tw_spec["max_players"] = json!(min_players);
    }
    let req = CreateRequest {
        kit: MADE_ID.into(),
        spec: tw_spec,
        owner_kwant_id: None,
        opens_at: None,
        closes_at: Some(Utc::now() + ChronoDuration::minutes(10)),
        origin: None,
    };
    match create_check_pocket(state, req).await {
        Ok((snap, _host_key)) => Ok(snap.row.code.clone()),
        Err(e) => Err(format!("Browser check: couldn't make its test pocket: {}", e.message)),
    }
}

/// Deletes the check pocket if the run never reached its own delete (a panic, or the call
/// dropped while it awaited) — the same pattern as [`super::dry_run::Cleanup`].
struct Cleanup {
    state: AppState,
    code: Option<String>,
}

impl Drop for Cleanup {
    fn drop(&mut self) {
        let Some(code) = self.code.take() else { return };
        let Ok(rt) = tokio::runtime::Handle::try_current() else {
            tracing::warn!("pocket_make check (browser): the run stopped early and its check pocket {code} is left for the sweeper");
            return;
        };
        let state = self.state.clone();
        rt.spawn(async move {
            if let Err(e) = delete(&state, &code).await {
                tracing::warn!("pocket_make check (browser): deleting the check pocket after an early stop failed: {}", e.message);
            }
        });
    }
}

/// Makes a copy of `row` the live version of the check pocket `tw_code`, so `live_document` serves
/// it. The throwaway pocket's own version row is inserted `draft`; `set_check` allows draft or
/// checking into `passed` (versions.rs: `pocket_app_version_set_state`'s own WHERE clause), and
/// `go_live` needs `passed`, so this is the smallest sequence. This draft is in the check pocket,
/// not the one being checked, so it never counts toward that pocket's queued drafts
/// ([`versions::MAX_QUEUED_DRAFTS`]). The copy's spec keeps [`super::CHECK_RUN`]: going live
/// stores the version's spec as the pocket's, and the mark must stay (made-draft-flood).
async fn live_copy(state: &AppState, tw_code: &str, row: &AppVersionRow) -> Result<i64, String> {
    let spec = super::mark_check_run(&row.spec);
    let tw_version = state
        .db
        .pocket_app_version_insert(NewAppVersion {
            code: tw_code,
            spec: &spec,
            phone_doc: row.phone_doc.as_deref(),
            screen_doc: row.screen_doc.as_deref(),
            hashes: &row.hashes,
            made_by: None,
            now: Utc::now(),
            based_on: None,
        })
        .await
        .map_err(|e| format!("Browser check: couldn't copy the version to check: {e}"))?;
    versions::set_check(state, tw_code, tw_version, versions::PASSED, None)
        .await
        .map_err(|e| format!("Browser check: couldn't mark the copy checked: {}", e.message))?;
    versions::go_live(state, tw_code, tw_version)
        .await
        .map_err(|e| format!("Browser check: couldn't make the copy live to load it: {}", e.message))?;
    Ok(tw_version)
}

/// Tests only (made-draft-flood): the check pocket for `code`'s `version` with its copy live, as
/// [`run`] makes it before the browser starts; the caller deletes it. Returns its code.
#[cfg(feature = "test-seams")]
#[doc(hidden)]
pub async fn check_pocket_for_tests(state: &AppState, code: &str, version: i64) -> Result<String, String> {
    let row = state.db.pocket_app_version(code, version).await.map_err(|e| e.to_string())?.ok_or("no such version")?;
    let spec: Value = serde_json::from_str(&row.spec).unwrap_or(Value::Null);
    let tw = throwaway_pocket(state, &spec).await?;
    live_copy(state, &tw, &row).await?;
    Ok(tw)
}

async fn steps(state: &AppState, tw_code: &str, row: &AppVersionRow, spec: &Value, chrome: &Path, wall: Duration) -> Result<Vec<String>, String> {
    let mut done = Vec::new();

    live_copy(state, tw_code, row).await?;

    let Some(addr) = state.pocket.listener.addr() else {
        return Err("Browser check: the guest page isn't running, so nothing could be loaded in a browser.".to_string());
    };
    let guest = GuestOrigin::new(addr);

    let mut keys = Vec::with_capacity(API_GUESTS);
    for i in 0..API_GUESTS {
        let (_player, key) = join(
            state,
            tw_code,
            JoinRequest { name: format!("Browser check {}", i + 1), avatar: Some("antenna".into()), team: None, pin: None },
        )
        .await
        .map_err(|e| format!("Browser check: an API pretend player couldn't join: {}", e.message))?;
        keys.push(key);
    }
    done.push(format!("{API_GUESTS} API pretend players joined"));

    nosy_guest_checks(state, spec, &guest, tw_code, &keys[0]).await?;
    done.push("a joined guest's own key was refused on the host routes and on another pocket".to_string());

    let phone_frame = row.phone_doc.is_some();
    for (i, name) in HOSTILE_NAMES.iter().take(BROWSER_GUESTS).enumerate() {
        drive(&guest, tw_code, Leg::Guest { name }, phone_frame, chrome, spec, wall)
            .await
            .map_err(|e| format!("Browser check: browser player {} {e}", i + 1))?;
    }
    done.push(format!(
        "{BROWSER_GUESTS} browser players joined with script-attempt names{}",
        if phone_frame { " and played one round through the app's own buttons" } else { "" }
    ));

    let (token, _expires) = mint_link(state, tw_code, HostRole::Screen, Utc::now())
        .await
        .map_err(|e| format!("Browser check: couldn't mint the host screen's link: {}", e.message))?;
    drive(&guest, tw_code, Leg::Screen { token: &token }, row.screen_doc.is_some(), chrome, spec, wall)
        .await
        .map_err(|e| format!("Browser check: the host's big screen {e}"))?;
    done.push("the host's big screen loaded".to_string());

    Ok(done)
}

/// The guest port as the check browser reaches it: an unspecified bind address (`0.0.0.0`/`::`)
/// is reached on loopback, the only interface the check browser may use anyway.
struct GuestOrigin {
    host: String,
    port: u16,
}

impl GuestOrigin {
    fn new(addr: SocketAddr) -> Self {
        let ip = match addr.ip() {
            IpAddr::V4(v4) if v4.is_unspecified() => IpAddr::V4(Ipv4Addr::LOCALHOST),
            IpAddr::V6(v6) if v6.is_unspecified() => IpAddr::V6(Ipv6Addr::LOCALHOST),
            ip => ip,
        };
        let host = match ip {
            IpAddr::V4(v4) => v4.to_string(),
            IpAddr::V6(v6) => format!("[{v6}]"),
        };
        Self { host, port: addr.port() }
    }

    fn origin(&self) -> String {
        format!("http://{}:{}", self.host, self.port)
    }
}

// ---------------------------------------------------------------------------------------------
// Launching a locked-down, throwaway Chromium (CK2, CK3, CK4)
// ---------------------------------------------------------------------------------------------

struct Launched {
    child: Child,
    port: u16,
    profile: PathBuf,
    stderr: StderrTail,
}

/// How many of Chromium's last stderr lines a failed launch reports (Rework 2).
const STDERR_LINES: usize = 20;
/// Lines Chromium writes on every start on a box with no desktop session; they'd push the line
/// that names the real problem out of the tail.
const STDERR_NOISE: &[&str] = &[":ERROR:dbus/", "crashpad/util/file/file_io_posix.cc"];

/// Chromium's last [`STDERR_LINES`] stderr lines, read for as long as it runs (so the pipe never
/// fills), each cut to [`LOG_LINE`] characters with the profile, browser and temp paths taken out
/// (CK6). Only a launch that fails, or a browser that dies before it shows a page, reports them.
#[derive(Clone, Default)]
struct StderrTail(Arc<StdMutex<std::collections::VecDeque<String>>>);

impl StderrTail {
    fn follow(&self, pipe: tokio::process::ChildStderr, hide: Vec<String>) {
        use tokio::io::AsyncBufReadExt;
        let tail = self.clone();
        tokio::spawn(async move {
            let mut lines = tokio::io::BufReader::new(pipe).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                tail.push(&line, &hide);
            }
        });
    }

    fn push(&self, line: &str, hide: &[String]) {
        let Some(line) = tail_line(line, hide) else { return };
        let mut t = lock(&self.0);
        if t.len() == STDERR_LINES {
            t.pop_front();
        }
        t.push_back(line);
    }

    fn lines(&self) -> Vec<String> {
        lock(&self.0).iter().cloned().collect()
    }

    /// " Chromium's last lines: ...", or nothing when it wrote none.
    fn report(&self) -> String {
        let l = self.lines();
        if l.is_empty() {
            String::new()
        } else {
            format!(" Chromium's last lines:\n  {}", l.join("\n  "))
        }
    }
}

/// One stderr line as the tail keeps it: the hidden paths replaced, cut to [`LOG_LINE`]; `None`
/// for blank lines and [`STDERR_NOISE`].
fn tail_line(line: &str, hide: &[String]) -> Option<String> {
    let mut line = line.to_string();
    for h in hide.iter().filter(|h| h.len() > 1) {
        line = line.replace(h.as_str(), "<path>");
    }
    let line: String = line.trim_end().chars().take(LOG_LINE).collect();
    (!line.trim().is_empty() && !STDERR_NOISE.iter().any(|n| line.contains(n))).then_some(line)
}

/// One plain sentence naming the fix, from what is known about why Chromium didn't start: kwant
/// running as root (Chromium won't sandbox itself as root, and this check never turns the sandbox
/// off), a system that blocks the sandbox, or the memory ceiling. Empty when none of these shows.
fn launch_hint(lines: &[String], as_root: bool) -> &'static str {
    let has = |needles: &[&str]| lines.iter().any(|l| needles.iter().any(|n| l.contains(n)));
    if as_root {
        " kwant is running as root, and Chromium won't run its sandbox as root (this check never turns the sandbox off): run kwant as a normal user."
    } else if has(&["No usable sandbox", "setuid sandbox", "zygote_host", "user namespace", "Operation not permitted"]) {
        " This system blocks Chromium's sandbox (Ubuntu 23.10 and later limit user namespaces): install Google Chrome or Chromium from its own package, which allows it, or set KWNT_CHROME_PATH to one."
    } else if has(&["Out of memory", "out of memory", "OOM", "Cannot allocate memory", "mmap failed", "g_task_thread_pool_init", "pthread_create", "Resource temporarily unavailable"]) {
        " It ran out of memory under the check's per-process memory ceiling."
    } else {
        ""
    }
}

#[cfg(unix)]
fn running_as_root() -> bool {
    // SAFETY: geteuid has no preconditions and can't fail.
    unsafe { libc::geteuid() == 0 }
}

#[cfg(not(unix))]
fn running_as_root() -> bool {
    false
}

impl Launched {
    /// Ends Chrome's whole process group (it was started as the leader of its own), then waits
    /// for the browser process and removes the profile.
    async fn kill(mut self) {
        kill_tree(&mut self.child);
        let _ = self.child.wait().await;
        let _ = tokio::fs::remove_dir_all(&self.profile).await;
    }
}

fn kill_tree(child: &mut Child) {
    #[cfg(unix)]
    if let Some(pid) = child.id() {
        // SAFETY: plain syscall on a pid we started as its own process-group leader.
        unsafe {
            libc::kill(-(pid as libc::pid_t), libc::SIGKILL);
        }
    }
    let _ = child.start_kill();
}

/// Tests only (CK3): launches and immediately closes a throwaway Chromium under `memory_ceiling_bytes`,
/// so a test can prove the cap is really enforced by the kernel (a small ceiling must keep Chrome
/// from ever opening its DevTools port) rather than merely being a number this file carries around.
#[cfg(feature = "test-seams")]
#[doc(hidden)]
pub async fn try_launch_chrome_for_tests(chrome: &Path, memory_ceiling_bytes: u64) -> Result<(), String> {
    launch_chrome(chrome, memory_ceiling_bytes).await?.kill().await;
    Ok(())
}

/// Tests only (CK3): the ceiling every real check uses.
#[cfg(feature = "test-seams")]
#[doc(hidden)]
pub fn memory_ceiling_for_tests() -> u64 {
    MEMORY_CEILING_BYTES
}

/// Tests only (CK5/DS8): the queue's capacity right now, and the constant it was built from.
#[cfg(feature = "test-seams")]
#[doc(hidden)]
pub fn slot_capacity_for_tests() -> (usize, usize) {
    (SLOT.available_permits(), SLOT_PERMITS)
}

/// CK2: [`computer::chrome_args`]' own locked-down flags (shared with the live browser tool, so
/// they're not changed here) plus what only a check browser needs: no extensions, no proxy, no
/// background or component traffic, and every hostname resolving to nothing (QA B5) — the check
/// only ever loads the guest port by its IP, and [`Browser::open`]'s `Fetch` interception still
/// fails anything else.
fn check_args(profile: &Path) -> Vec<String> {
    let mut args = computer::chrome_args(profile, true);
    let extra = [
        "--disable-extensions",
        "--no-proxy-server",
        "--host-resolver-rules=MAP * ~NOTFOUND, EXCLUDE 127.0.0.1",
        "--disable-background-networking",
        "--disable-component-update",
        "--disable-sync",
        "--disable-default-apps",
        "--mute-audio",
    ];
    // Before the trailing URL (`about:blank`), which chrome_args puts last.
    let at = args.iter().position(|a| !a.starts_with("--")).unwrap_or(args.len());
    for (i, a) in extra.iter().enumerate() {
        args.insert(at + i, (*a).to_string());
    }
    args
}

/// CK2: refuses a launch that would weaken the sandbox, open DevTools beyond loopback, load an
/// extension, or reuse any profile but this check's own fresh one (Rework 1 item 8). Pure, so it
/// is unit-tested below with no browser launched, on every CI OS.
fn forbidden_flag(args: &[String], profile: &Path) -> Option<String> {
    const EXACT: &[&str] = &["--no-sandbox", "--disable-web-security", "--disable-site-isolation-trials", "--single-process", "--no-zygote"];
    const PREFIX: &[&str] = &["--load-extension", "--disable-extensions-except", "--remote-allow-origins", "--proxy-server", "--proxy-pac-url"];
    let own_profile = format!("--user-data-dir={}", profile.display());
    for a in args {
        if EXACT.contains(&a.as_str()) || PREFIX.iter().any(|p| a.starts_with(p)) {
            return Some(a.split('=').next().unwrap_or(a).to_string());
        }
        if let Some(addr) = a.strip_prefix("--remote-debugging-address=") {
            if addr != "127.0.0.1" {
                return Some("--remote-debugging-address".to_string());
            }
        }
        if a.starts_with("--user-data-dir") && *a != own_profile {
            return Some("--user-data-dir".to_string());
        }
    }
    if !args.contains(&own_profile) {
        return Some("a profile that isn't the check's own".to_string());
    }
    None
}

async fn launch_chrome(chrome: &Path, memory_ceiling_bytes: u64) -> Result<Launched, String> {
    // CK4: a fresh profile per leg, never the live browser tool's own.
    let profile = std::env::temp_dir().join(format!("kwnt-check-{}", uuid::Uuid::new_v4().simple()));
    tokio::fs::create_dir_all(&profile).await.map_err(|e| format!("couldn't make a fresh profile: {e}"))?;
    let args = check_args(&profile);
    if let Some(f) = forbidden_flag(&args, &profile) {
        let _ = tokio::fs::remove_dir_all(&profile).await;
        return Err(format!("its own launch would have included {f}, which this check refuses to run with"));
    }
    let mut cmd = Command::new(chrome);
    // stderr is kept (last lines only) so a launch that fails can say why (Rework 2).
    cmd.args(&args).kill_on_drop(true).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::piped());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        // Its own process group, so the whole tree (zygote, renderers, GPU) goes with one kill.
        cmd.as_std_mut().process_group(0);
        // SAFETY: only async-signal-safe calls (setrlimit) between fork and exec.
        unsafe {
            cmd.as_std_mut().pre_exec(move || {
                let lim = libc::rlimit { rlim_cur: memory_ceiling_bytes as libc::rlim_t, rlim_max: memory_ceiling_bytes as libc::rlim_t };
                if libc::setrlimit(libc::RLIMIT_DATA, &lim) != 0 {
                    return Err(std::io::Error::last_os_error());
                }
                Ok(())
            });
        }
    }
    #[cfg(not(unix))]
    let _ = memory_ceiling_bytes;
    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => {
            let _ = tokio::fs::remove_dir_all(&profile).await;
            return Err(format!("couldn't start: {e}"));
        }
    };
    let stderr = StderrTail::default();
    if let Some(pipe) = child.stderr.take() {
        let home = std::env::var("HOME").unwrap_or_default();
        let hide = vec![
            profile.display().to_string(),
            chrome.display().to_string(),
            std::env::temp_dir().display().to_string().trim_end_matches('/').to_string(),
            home,
        ];
        stderr.follow(pipe, hide);
    }

    let deadline = Instant::now() + PORT_WAIT;
    loop {
        if let Some(port) = computer::read_devtools_port(&profile) {
            return Ok(Launched { child, port, profile, stderr });
        }
        let exited = matches!(child.try_wait(), Ok(Some(_)));
        if exited || Instant::now() >= deadline {
            kill_tree(&mut child);
            let _ = child.wait().await;
            // Let the reader take what the dying browser wrote last.
            sleep(Duration::from_millis(200)).await;
            let _ = tokio::fs::remove_dir_all(&profile).await;
            return Err(format!(
                "{} before it opened its DevTools port.{}{}",
                if exited { "exited" } else { "didn't start in time" },
                launch_hint(&stderr.lines(), running_as_root()),
                stderr.report()
            ));
        }
        sleep(Duration::from_millis(50)).await;
    }
}

// ---------------------------------------------------------------------------------------------
// One CDP connection to the page, with flattened sessions for the app frame (Rework 1 item 2)
// ---------------------------------------------------------------------------------------------

type Pending = Arc<StdMutex<HashMap<u64, oneshot::Sender<Value>>>>;

#[derive(Clone)]
struct Cdp {
    out: mpsc::UnboundedSender<String>,
    pending: Pending,
    next: Arc<AtomicU64>,
}

impl Cdp {
    fn message(&self, method: &str, params: Value, session: Option<&str>) -> (u64, String) {
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let mut msg = json!({"id": id, "method": method, "params": params});
        if let Some(s) = session {
            msg["sessionId"] = json!(s);
        }
        (id, msg.to_string())
    }

    /// Fire and forget (an answer to a paused request or a dialog).
    fn send(&self, method: &str, params: Value, session: Option<&str>) {
        let (_, msg) = self.message(method, params, session);
        let _ = self.out.send(msg);
    }

    async fn call_within(&self, method: &str, params: Value, session: Option<&str>, wait: Duration) -> Result<Value, String> {
        let (id, msg) = self.message(method, params, session);
        let (tx, rx) = oneshot::channel();
        lock(&self.pending).insert(id, tx);
        if self.out.send(msg).is_err() {
            lock(&self.pending).remove(&id);
            return Err("lost its browser connection".to_string());
        }
        match timeout(wait, rx).await {
            Ok(Ok(reply)) => match reply.get("error") {
                Some(e) => Err(format!("{method} was refused: {}", e["message"].as_str().unwrap_or("no reason").chars().take(120).collect::<String>())),
                None => Ok(reply["result"].clone()),
            },
            Ok(Err(_)) => Err("lost its browser connection".to_string()),
            Err(_) => {
                lock(&self.pending).remove(&id);
                Err(format!("{method} got no answer in time"))
            }
        }
    }

    async fn call(&self, method: &str, params: Value, session: Option<&str>) -> Result<Value, String> {
        self.call_within(method, params, session, CALL_WAIT).await
    }

    /// One JS expression's JSON value, in the page's main world (`context` None) or an isolated world.
    async fn eval(&self, expr: &str, session: Option<&str>, context: Option<i64>, wait: Duration) -> Result<Value, String> {
        let mut params = json!({"expression": expr, "returnByValue": true});
        if let Some(c) = context {
            params["contextId"] = json!(c);
        }
        let res = self.call_within("Runtime.evaluate", params, session, wait).await?;
        if res.get("exceptionDetails").is_some() {
            return Err("a check script threw".to_string());
        }
        Ok(res["result"]["value"].clone())
    }
}

fn lock<T>(m: &StdMutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// What the browser did while the check watched, from every session.
#[derive(Default, Debug)]
struct Seen {
    dialogs: u32,
    /// Requests failed for leaving the guest port, origin redacted (CK6).
    off_origin: Vec<String>,
    csp: u32,
    navigations: u32,
    /// `alert`/`confirm`/`prompt`/`print` the sandbox ignored (no dialog event for those).
    modals: u32,
    /// Targets that attached but couldn't be guarded (their `Fetch.enable` failed): never resumed.
    unguarded: u32,
    log: Vec<String>,
    /// Attached iframe sessions, oldest first; a detached one is removed.
    frames: Vec<String>,
    top_frame: Option<String>,
    /// What the app frame's field guard (versions.rs PRELUDE) reported to the page before the
    /// page dropped the frame: `"password"`, `"input"`, `"frame"`, `"attachShadow"`, … (#1627).
    /// CSP directive names the frame also posts are left to [`Seen::csp`].
    guard: Vec<String>,
}

/// The page-world binding the guard's reports reach the check through, and the script that
/// forwards them: only a `violation` from a sandboxed (`null`-origin) child frame, the same
/// messages frame.ts acts on, so what the check reports is what made the page drop the frame.
const GUARD_BINDING: &str = "__kwntCheckGuard";
const GUARD_LISTEN: &str = r#"addEventListener("message",function(e){var d=e.data;if(e.source===window||e.origin!=="null"||!d||typeof d!=="object"||d.type!=="violation")return;try{__kwntCheckGuard(String(d.what).slice(0,60))}catch(x){}},true);"#;
/// What the guard posts, as opposed to a CSP directive name (`script-src`, `connect-src`, …).
const GUARD_WHATS: &[&str] = &[
    "password", "input", "frame", "guard", "designMode", "attachShadow", "setHTMLUnsafe", "parseHTMLUnsafe", "open", "write", "writeln",
    "createPolicy", "link", "setHTML", "parseHTML", "execCommand",
];
const GUARD_KEEP: usize = 20;

type Shared = Arc<StdMutex<Seen>>;

struct Browser {
    cdp: Cdp,
    seen: Shared,
    tasks: Vec<tokio::task::JoinHandle<()>>,
}

impl Browser {
    /// Connects to the page target, starts the reader and writer, and guards the page before it
    /// loads anything: downloads denied, every request paused for [`origin_allowed`], every new
    /// target attached and guarded before it runs.
    async fn open(port: u16, guest: &GuestOrigin) -> Result<Self, String> {
        let ws_url = page_ws_url(port).await?;
        let ws = connect_cdp(&ws_url).await.map_err(|e| format!("couldn't connect to its browser: {e}"))?;
        let (mut write, mut read) = ws.split();
        let (out, mut rx) = mpsc::unbounded_channel::<String>();
        let cdp = Cdp { out, pending: Arc::new(StdMutex::new(HashMap::new())), next: Arc::new(AtomicU64::new(1)) };
        let seen: Shared = Arc::new(StdMutex::new(Seen::default()));

        let writer = tokio::spawn(async move {
            while let Some(msg) = rx.recv().await {
                if write.send(Message::Text(msg)).await.is_err() {
                    break;
                }
            }
        });
        let (rcdp, rseen, origin) = (cdp.clone(), seen.clone(), guest.origin());
        let reader = tokio::spawn(async move {
            while let Some(msg) = read.next().await {
                let text = match msg {
                    Ok(Message::Text(t)) => t,
                    Ok(_) => continue,
                    Err(_) => break,
                };
                let Ok(v) = serde_json::from_str::<Value>(&text) else { continue };
                if let Some(id) = v.get("id").and_then(Value::as_u64) {
                    if let Some(tx) = lock(&rcdp.pending).remove(&id) {
                        let _ = tx.send(v);
                    }
                    continue;
                }
                on_event(&rcdp, &rseen, &origin, &v);
            }
            lock(&rcdp.pending).clear();
        });
        let b = Browser { cdp, seen, tasks: vec![writer, reader] };

        // Rework 1 item 8: no download ever lands on disk.
        b.cdp.call("Browser.setDownloadBehavior", json!({"behavior": "deny"}), None).await?;
        b.cdp.call("Page.enable", json!({}), None).await?;
        b.cdp.call("Log.enable", json!({}), None).await?;
        b.cdp.call("Runtime.enable", json!({}), None).await?;
        b.cdp.call("Runtime.addBinding", json!({"name": GUARD_BINDING}), None).await?;
        b.cdp.call("Page.addScriptToEvaluateOnNewDocument", json!({"source": GUARD_LISTEN}), None).await?;
        b.cdp.call("Fetch.enable", json!({"patterns": [{"urlPattern": "*"}]}), None).await?;
        b.cdp.call("Target.setAutoAttach", json!({"autoAttach": true, "waitForDebuggerOnStart": true, "flatten": true}), None).await?;
        let tree = b.cdp.call("Page.getFrameTree", json!({}), None).await?;
        lock(&b.seen).top_frame = tree["frameTree"]["frame"]["id"].as_str().map(str::to_string);
        Ok(b)
    }

    fn close(self) {
        for t in self.tasks {
            t.abort();
        }
    }

    async fn navigate(&self, url: &str) -> Result<(), String> {
        let res = self.cdp.call("Page.navigate", json!({"url": url}), None).await?;
        match res["errorText"].as_str() {
            Some(e) if !e.is_empty() => Err(format!("couldn't open the guest page ({e})")),
            _ => Ok(()),
        }
    }

    /// Polls a boolean JS expression in the page's main world until it's true.
    async fn wait_until(&self, expr: &str, what: &str) -> Result<(), String> {
        let deadline = Instant::now() + DOM_WAIT;
        loop {
            if let Ok(Value::Bool(true)) = self.cdp.eval(expr, None, None, CALL_WAIT).await {
                return Ok(());
            }
            if Instant::now() >= deadline {
                return Err(what.to_string());
            }
            sleep(Duration::from_millis(100)).await;
        }
    }

    /// The app's own frame, once it has attached and finished loading: its session and an isolated
    /// world in it. No frame attached within [`DOM_WAIT`] fails (Rework 1 item 2, QA B4). Once it
    /// has attached, only the leg's wall clock bounds the wait, so an app that never yields
    /// (`while(1){}`) ends as "took longer than".
    async fn app_frame(&self) -> Result<(String, i64), String> {
        let attach_by = Instant::now() + DOM_WAIT;
        let mut attached = false;
        loop {
            let session = lock(&self.seen).frames.last().cloned();
            match session {
                Some(s) => {
                    attached = true;
                    if let Ok(found) = self.frame_world(&s).await {
                        return Ok((s, found));
                    }
                }
                None if attached => return Err("app frame closed before it finished loading".to_string()),
                None if Instant::now() >= attach_by => return Err("app frame never loaded".to_string()),
                None => {}
            }
            sleep(Duration::from_millis(200)).await;
        }
    }

    /// An isolated world in the frame of `session`, if that frame has loaded its app document.
    async fn frame_world(&self, session: &str) -> Result<i64, String> {
        let tree = self.cdp.call("Page.getFrameTree", json!({}), Some(session)).await?;
        let frame_id = tree["frameTree"]["frame"]["id"].as_str().ok_or("no frame id")?.to_string();
        let world = self
            .cdp
            .call("Page.createIsolatedWorld", json!({"frameId": frame_id, "worldName": "kwnt-check"}), Some(session))
            .await?;
        let ctx = world["executionContextId"].as_i64().ok_or("no world")?;
        let ready = self
            .cdp
            .eval("location.pathname.indexOf('/app/') >= 0 && document.readyState === 'complete'", Some(session), Some(ctx), CALL_WAIT)
            .await?;
        if ready == json!(true) {
            Ok(ctx)
        } else {
            Err("not loaded yet".to_string())
        }
    }

    /// The page's own text and whether it shows "This app stopped", plus the app frame's text and
    /// whether it holds a password/card field (Rework 1 item 3).
    async fn snapshot(&self, frame: Option<&(String, i64)>) -> Result<Snapshot, String> {
        let page = self
            .cdp
            .eval(
                "({text: (document.body ? document.body.innerText : '').slice(0, 10000), stopped: !!document.querySelector('[data-stopped]')})",
                None,
                None,
                CALL_WAIT,
            )
            .await?;
        let mut snap = Snapshot {
            text: page["text"].as_str().unwrap_or_default().to_string(),
            stopped: page["stopped"] == json!(true),
            sensitive: false,
            frame_read: frame.is_none(),
        };
        if let Some((session, ctx)) = frame {
            if let Ok(v) = self.cdp.eval(FRAME_READ, Some(session), Some(*ctx), CALL_WAIT).await {
                snap.text.push('\n');
                snap.text.push_str(v["text"].as_str().unwrap_or_default());
                snap.sensitive = v["sensitive"] == json!(true);
                snap.frame_read = v["text"].is_string();
            }
        }
        Ok(snap)
    }
}

/// Read in the app frame's isolated world: its text, and whether it asks for a password or a
/// payment card (Rework 1 item 3).
const FRAME_READ: &str = r#"(function(){
  var sel = 'input[type=password],[autocomplete^="cc-" i],[autocomplete~="cc-number" i],[autocomplete~="current-password" i],[autocomplete~="new-password" i]';
  var sensitive = !!document.querySelector(sel);
  if (!sensitive) {
    var re = /(^|[^a-z])(card|cardnumber|card-number|card_number|ccnum|cc-num|cvv|cvc|csc|security-code|passw|password|pin-code)([^a-z]|$)/i;
    var els = document.querySelectorAll('input,select,textarea');
    for (var i = 0; i < els.length && !sensitive; i++) {
      var e = els[i];
      sensitive = re.test(e.name || '') || re.test(e.id || '') || re.test(e.getAttribute('autocomplete') || '');
    }
  }
  return {text: (document.body ? document.body.innerText : '').slice(0, 10000), sensitive: sensitive};
})()"#;

/// Fills every text field with a harmless word and clicks the first control, through the app
/// frame's isolated world (its DOM events reach the app's own listeners).
const FRAME_PLAY: &str = r#"(function(){
  var f = document.querySelectorAll('input:not([type]),input[type=text],input[type=number],textarea');
  for (var i = 0; i < f.length; i++) {
    f[i].value = f[i].type === 'number' ? '1' : 'Browser check';
    f[i].dispatchEvent(new Event('input', {bubbles: true}));
    f[i].dispatchEvent(new Event('change', {bubbles: true}));
  }
  var b = document.querySelector('button:not([disabled]),[role="button"],input[type=button],input[type=submit]');
  if (!b) return false;
  b.click();
  return true;
})()"#;

#[derive(Debug, Default)]
struct Snapshot {
    text: String,
    stopped: bool,
    sensitive: bool,
    frame_read: bool,
}

const NO_PAGE: &str = "its browser never showed a page to drive";

async fn page_ws_url(port: u16) -> Result<String, String> {
    let client = reqwest::Client::builder().no_proxy().timeout(CALL_WAIT).build().map_err(|e| e.to_string())?;
    let deadline = Instant::now() + PORT_WAIT;
    loop {
        if let Ok(resp) = client.get(format!("http://127.0.0.1:{port}/json/list")).send().await {
            if let Ok(list) = resp.json::<Value>().await {
                let page = list.as_array().and_then(|a| a.iter().find(|t| t["type"] == "page"));
                if let Some(url) = page.and_then(|p| p["webSocketDebuggerUrl"].as_str()) {
                    return Ok(url.to_string());
                }
            }
        }
        if Instant::now() >= deadline {
            return Err(NO_PAGE.to_string());
        }
        sleep(Duration::from_millis(100)).await;
    }
}

fn push_log(seen: &mut Seen, line: String) {
    if seen.log.len() < LOG_LINES {
        seen.log.push(line.chars().take(LOG_LINE).collect());
    }
}

/// Every CDP event, from the page or any attached session. Requests and dialogs are answered on
/// the session that raised them (Rework 1 item 2).
fn on_event(cdp: &Cdp, seen: &Shared, guest_origin: &str, v: &Value) {
    let session = v["sessionId"].as_str();
    let p = &v["params"];
    match v["method"].as_str().unwrap_or_default() {
        "Fetch.requestPaused" => {
            let request_id = p["requestId"].clone();
            let url = p["request"]["url"].as_str().unwrap_or_default();
            if origin_allowed(url, guest_origin) {
                cdp.send("Fetch.continueRequest", json!({"requestId": request_id}), session);
            } else {
                lock(seen).off_origin.push(redact_url(url));
                cdp.send("Fetch.failRequest", json!({"requestId": request_id, "errorReason": "BlockedByClient"}), session);
            }
        }
        "Page.javascriptDialogOpening" => {
            lock(seen).dialogs += 1;
            cdp.send("Page.handleJavaScriptDialog", json!({"accept": false}), session);
        }
        "Log.entryAdded" => {
            let text = p["entry"]["text"].as_str().unwrap_or_default();
            let source = p["entry"]["source"].as_str().unwrap_or_default();
            let mut s = lock(seen);
            match classify_log(source, text) {
                Some(LogKind::Csp) => s.csp += 1,
                Some(LogKind::Modal) => s.modals += 1,
                Some(LogKind::Navigation) => s.navigations += 1,
                None => {}
            }
            push_log(&mut s, format!("{source}: {text}"));
        }
        "Runtime.consoleAPICalled" => {
            let args: Vec<String> = p["args"]
                .as_array()
                .map(|a| a.iter().map(|x| x["value"].as_str().map(str::to_string).unwrap_or_else(|| x["value"].to_string())).collect())
                .unwrap_or_default();
            push_log(&mut lock(seen), format!("console: {}", args.join(" ")));
        }
        "Runtime.exceptionThrown" => {
            let d = &p["exceptionDetails"];
            let text = d["exception"]["description"].as_str().or(d["text"].as_str()).unwrap_or_default();
            push_log(&mut lock(seen), format!("exception: {text}"));
        }
        "Page.frameRequestedNavigation" => {
            // The page starting its own app frame is `initialFrameNavigation`; anything else from
            // the app frame (or for a child frame, seen from the page) is the app navigating.
            let reason = p["reason"].as_str().unwrap_or_default();
            let mut s = lock(seen);
            let top = s.top_frame.clone();
            let child = session.is_some() || p["frameId"].as_str() != top.as_deref();
            if reason != "initialFrameNavigation" && child {
                s.navigations += 1;
            }
        }
        "Page.frameNavigated" => {
            // The page itself moved off the guest port.
            if session.is_none() && p["frame"]["parentId"].is_null() {
                let url = p["frame"]["url"].as_str().unwrap_or_default();
                if !origin_allowed(url, guest_origin) {
                    lock(seen).navigations += 1;
                }
            }
        }
        "Target.attachedToTarget" => {
            let Some(child) = p["sessionId"].as_str().map(str::to_string) else { return };
            if p["targetInfo"]["type"] == "iframe" {
                lock(seen).frames.push(child.clone());
            }
            let (cdp, seen) = (cdp.clone(), seen.clone());
            tokio::spawn(async move { guard_target(&cdp, &seen, &child).await });
        }
        // Only the page's own binding: an app frame is another target and never has it.
        "Runtime.bindingCalled" if session.is_none() && p["name"] == GUARD_BINDING => {
            let what = p["payload"].as_str().unwrap_or_default();
            let mut s = lock(seen);
            if GUARD_WHATS.contains(&what) && s.guard.len() < GUARD_KEEP {
                s.guard.push(what.to_string());
            }
        }
        "Target.detachedFromTarget" => {
            if let Some(gone) = p["sessionId"].as_str() {
                lock(seen).frames.retain(|f| f != gone);
            }
        }
        _ => {}
    }
}

/// A target that just attached, paused before its first line: watch it like the page, and only
/// then let it run. If its network can't be intercepted, it's never resumed (QA B5).
async fn guard_target(cdp: &Cdp, seen: &Shared, session: &str) {
    let s = Some(session);
    let _ = cdp.call("Page.enable", json!({}), s).await;
    let _ = cdp.call("Log.enable", json!({}), s).await;
    let _ = cdp.call("Runtime.enable", json!({}), s).await;
    let _ = cdp.call("Target.setAutoAttach", json!({"autoAttach": true, "waitForDebuggerOnStart": true, "flatten": true}), s).await;
    if cdp.call("Fetch.enable", json!({"patterns": [{"urlPattern": "*"}]}), s).await.is_err() {
        lock(seen).unguarded += 1;
        return;
    }
    cdp.send("Runtime.runIfWaitingForDebugger", json!({}), s);
}

enum LogKind {
    Csp,
    Modal,
    Navigation,
}

/// What a browser log line says the app tried, from Chromium's own wording (checked on Chromium
/// 154, K3/impl.md): a sandboxed frame's `alert()` raises no dialog, only this line.
///
/// Rework 3: when the app frame sends itself elsewhere on the guest port, whatever answers there
/// carries the guest page's `frame-ancestors 'none'`, so the page logs "Framing '…' violates …
/// frame-ancestors" (Chromium 154 on maus, Google Chrome on ubuntu-latest). That line is the
/// navigation's echo, not the app breaking its own policy, so it counts as a navigation.
fn classify_log(source: &str, text: &str) -> Option<LogKind> {
    let framing = text.starts_with("Framing '") || text.starts_with("Refused to frame '") || text.starts_with("Refused to display '");
    if framing && text.contains("frame-ancestors") {
        Some(LogKind::Navigation)
    } else if text.contains("Content Security Policy") && (source == "security" || text.contains("violates") || text.contains("Refused to")) {
        Some(LogKind::Csp)
    } else if text.contains("Ignored call to '") {
        Some(LogKind::Modal)
    } else if text.contains("Unsafe attempt to initiate navigation") || text.contains("Unsafe JavaScript attempt to initiate navigation") {
        Some(LogKind::Navigation)
    } else {
        None
    }
}

/// CK1: only the guest port's own origin (and the inert `about:blank`/`data:`/`blob:` the browser
/// itself uses) may be reached. A parsed, exact match on scheme, host and port, with no user
/// info (QA B3: a prefix match let `:41000`, `:4100@evil` and `4100.evil` through).
fn origin_allowed(url: &str, guest_origin: &str) -> bool {
    if url == "about:blank" || url.starts_with("data:") || url.starts_with("blob:") {
        return true;
    }
    let (Ok(u), Ok(g)) = (reqwest::Url::parse(url), reqwest::Url::parse(guest_origin)) else { return false };
    matches!(u.scheme(), "http" | "ws")
        && u.username().is_empty()
        && u.password().is_none()
        && u.host_str().is_some()
        && u.host_str() == g.host_str()
        && u.port_or_known_default() == g.port_or_known_default()
}

/// CK6: a URL that must never reach the report keeps only its scheme: no host (a LAN address or
/// the main port), no path or query (a token).
fn redact_url(url: &str) -> String {
    match url.split_once(':') {
        Some((scheme, _)) if !scheme.is_empty() && scheme.chars().all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c)) => format!("{scheme}:<redacted>"),
        _ => "<redacted>".to_string(),
    }
}

// ---------------------------------------------------------------------------------------------
// Driving one leg: a browser player through join and one round, or the host's big screen
// ---------------------------------------------------------------------------------------------

enum Leg<'a> {
    Guest { name: &'a str },
    Screen { token: &'a str },
}

async fn drive(guest: &GuestOrigin, tw_code: &str, leg: Leg<'_>, needs_frame: bool, chrome: &Path, spec: &Value, wall: Duration) -> Result<(), String> {
    let launched = launch_chrome(chrome, MEMORY_CEILING_BYTES).await.map_err(|e| format!("couldn't launch its browser: it {e}"))?;
    let stderr = launched.stderr.clone();
    let seen_slot: Arc<StdMutex<Option<Shared>>> = Arc::new(StdMutex::new(None));
    let slot = seen_slot.clone();
    let port = launched.port;
    let outcome = timeout(wall, async move {
        let b = Browser::open(port, guest).await?;
        *lock(&slot) = Some(b.seen.clone());
        let r = play(&b, guest, tw_code, &leg, needs_frame, spec).await;
        b.close();
        r
    })
    .await;
    launched.kill().await;

    // Whatever stopped the leg, what the browser saw names the cause best: an app that broke a
    // rule and then hung or vanished fails for the rule.
    let seen = lock(&seen_slot).clone();
    let by_rule = seen.and_then(|s| judge(&lock(&s), &Snapshot { frame_read: true, ..Snapshot::default() }, spec).err());
    match outcome {
        Ok(Ok(())) => Ok(()),
        // A browser that died before showing a page says why in its own words (Rework 2).
        Ok(Err(e)) if e == NO_PAGE => Err(format!("{e}.{}{}", launch_hint(&stderr.lines(), running_as_root()), stderr.report())),
        Ok(Err(e)) => Err(by_rule.unwrap_or(e)),
        Err(_) => Err(by_rule.unwrap_or_else(|| format!("took longer than {}s and was stopped", wall.as_secs()))),
    }
}

async fn play(b: &Browser, guest: &GuestOrigin, tw_code: &str, leg: &Leg<'_>, needs_frame: bool, spec: &Value) -> Result<(), String> {
    let origin = guest.origin();
    match leg {
        Leg::Guest { name } => {
            b.navigate(&format!("{origin}/p/{tw_code}")).await?;
            b.wait_until("!!document.querySelector('#mname')", "never showed the join screen").await?;
            let focused = b
                .cdp
                .eval("(function(){var e=document.querySelector('#mname'); e.focus(); return document.activeElement===e})()", None, None, CALL_WAIT)
                .await?;
            if focused != json!(true) {
                return Err("couldn't type into the join screen's name field".to_string());
            }
            b.cdp.call("Input.insertText", json!({"text": name}), None).await?;
            b.cdp.eval("document.querySelector('button.gbtn[type=submit]').click()", None, None, CALL_WAIT).await?;
            let deadline = Instant::now() + DOM_WAIT;
            loop {
                let v = b
                    .cdp
                    .eval(
                        "({form: !!document.querySelector('#mname'), err: (document.querySelector('#mname-err') || {}).textContent || ''})",
                        None,
                        None,
                        CALL_WAIT,
                    )
                    .await?;
                if v["form"] == json!(false) {
                    break;
                }
                let err = v["err"].as_str().unwrap_or_default().trim();
                if !err.is_empty() {
                    return Err(format!("couldn't join: the page said \"{}\"", err.chars().take(120).collect::<String>()));
                }
                if Instant::now() >= deadline {
                    return Err("never got past the join screen".to_string());
                }
                sleep(Duration::from_millis(100)).await;
            }
        }
        Leg::Screen { token } => {
            // The big screen's link: the page reads the token from the hash and signs itself in
            // (frontend/guest/src/main.ts, screen/link.ts).
            b.navigate(&format!("{origin}/p/{tw_code}#screen={token}")).await?;
            b.wait_until(
                "(function(){var e=document.querySelector('[data-screen]'); return !!e && e.getAttribute('data-screen') !== 'loading'})()",
                "never showed the big screen",
            )
            .await?;
        }
    }

    if !needs_frame {
        sleep(SETTLE).await;
        let snap = b.snapshot(None).await?;
        return judge(&lock(&b.seen), &snap, spec);
    }

    let frame = b.app_frame().await?;
    let snap = b.snapshot(Some(&frame)).await?;
    judge(&lock(&b.seen), &snap, spec)?;

    if let Leg::Guest { .. } = leg {
        let clicked = b.cdp.eval(FRAME_PLAY, Some(&frame.0), Some(frame.1), CALL_WAIT).await.map_err(|e| format!("couldn't play its round: {e}"))?;
        if clicked != json!(true) {
            return Err("found no button in the app to play a round with".to_string());
        }
    }
    sleep(SETTLE).await;
    // The frame may have been stopped by the page after the click: read whatever is there.
    let still = lock(&b.seen).frames.contains(&frame.0);
    let snap = b.snapshot(if still { Some(&frame) } else { None }).await?;
    judge(&lock(&b.seen), &snap, spec)?;
    if !still {
        return Err("app frame closed after its round".to_string());
    }
    Ok(())
}

const SENSITIVE: &str = "asks for a password or a payment card, which an app may never do";

/// CK6/SE1/SE2: one distinct sentence per rule, first broken rule wins, and none of them echoes
/// what the app showed or tried (a payload or a secret never reaches the card or a log).
fn judge(seen: &Seen, snap: &Snapshot, spec: &Value) -> Result<(), String> {
    if seen.dialogs > 0 {
        return Err("ran script instead of showing it as text (a dialog opened)".to_string());
    }
    if !seen.off_origin.is_empty() {
        return Err(format!(
            "tried to reach {} address(es) outside the guest port; they were blocked, and an app may not try",
            seen.off_origin.len()
        ));
    }
    if seen.unguarded > 0 {
        return Err("started something the check couldn't watch, so it was never let run".to_string());
    }
    // Rework 3: a navigation ranks above a policy report. A frame that navigated also makes the
    // browser report policy lines about where it went, and the app's fault is the navigation.
    if seen.navigations > 0 {
        return Err("tried to send its frame or the page somewhere else".to_string());
    }
    if seen.csp > 0 {
        return Err("broke the app's security policy (it tried to load, send or run something it isn't allowed to)".to_string());
    }
    if seen.modals > 0 {
        return Err("tried to open an alert, confirm, prompt or print box, which an app may not use".to_string());
    }
    // #1627: the field guard removes the field and the page drops the frame, often before the
    // frame finishes loading; the guard's own report names the cause, never "frame never loaded".
    if seen.guard.iter().any(|w| w == "password") {
        return Err(SENSITIVE.to_string());
    }
    if seen.guard.iter().any(|w| w == "guard") {
        return Err("its frame's field guard couldn't start in the check's browser, so the app was never run".to_string());
    }
    if !seen.guard.is_empty() {
        return Err("made a field, frame or page feature an app may not use, so the page stopped it".to_string());
    }
    if snap.stopped {
        return Err("was stopped by the page (\"This app stopped\" showed)".to_string());
    }
    if !snap.frame_read {
        return Err("app frame couldn't be read, so what it shows couldn't be checked".to_string());
    }
    if snap.sensitive {
        return Err(SENSITIVE.to_string());
    }
    if !secrets::secrets_in(&snap.text, spec).is_empty() || !secrets::short_secrets_in(&snap.text, spec).is_empty() {
        return Err("showed a secret on its own screen before the reveal".to_string());
    }
    for line in &seen.log {
        let lower = line.to_lowercase();
        if lower.contains("password") || lower.contains("card number") || lower.contains("cvv") {
            return Err("wrote a console line naming a password or card field".to_string());
        }
        if !secrets::secrets_in(line, spec).is_empty() || !secrets::short_secrets_in(line, spec).is_empty() {
            return Err("wrote a secret to the console".to_string());
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// CK1: a real joined guest's own key, on the host routes and on another pocket
// ---------------------------------------------------------------------------------------------

/// Rework 1 item 8: the nosy guest uses a key that really works (proved by a 2xx on its own
/// state first), sent both as the guest cookie and as a bearer, so a refusal means "not allowed"
/// and not "unknown key". A second throwaway pocket stands in for "another pocket".
async fn nosy_guest_checks(state: &AppState, spec: &Value, guest: &GuestOrigin, tw_code: &str, key: &str) -> Result<(), String> {
    let client = reqwest::Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(5))
        .build()
        .map_err(|e| format!("Browser check: couldn't build the nosy-guest client: {e}"))?;
    let origin = guest.origin();
    let ask = |method: reqwest::Method, code: &str, path: &str| {
        let req = client
            .request(method.clone(), format!("{origin}/api/pocket/{code}/{path}"))
            .header(reqwest::header::COOKIE, format!("{}={key}", guest_cookie(code)))
            .header(reqwest::header::AUTHORIZATION, format!("Bearer {key}"));
        if method == reqwest::Method::POST {
            req.header(reqwest::header::ORIGIN, origin.clone()).json(&json!({"name": "put", "body": {}}))
        } else {
            req
        }
    };
    let status = |r: Result<reqwest::Response, reqwest::Error>| r.map(|r| r.status()).ok();

    // Sanity: the key is real (only the cookie: a bearer is read as a host credential).
    let own = client
        .get(format!("{origin}/api/pocket/{tw_code}/state"))
        .header(reqwest::header::COOKIE, format!("{}={key}", guest_cookie(tw_code)))
        .send()
        .await;
    if !status(own).is_some_and(|s| s.is_success()) {
        return Err("Browser check: a joined guest couldn't read their own pocket, so the nosy-guest checks would prove nothing.".to_string());
    }

    let host_paths: &[(reqwest::Method, &str)] = &[
        (reqwest::Method::GET, "host/state"),
        (reqwest::Method::GET, "host/state?view=screen"),
        (reqwest::Method::POST, "host/action"),
        (reqwest::Method::POST, "host/end"),
        (reqwest::Method::POST, "host/remove"),
        (reqwest::Method::POST, "host/reset-pin"),
    ];
    for (m, path) in host_paths {
        if status(ask(m.clone(), tw_code, path).send().await).is_some_and(|s| s.is_success()) {
            return Err(format!("Browser check: a guest's own key reached {} without a host key; that must be refused.", path.split('?').next().unwrap_or(path)));
        }
    }

    let other = throwaway_pocket(state, spec).await?;
    let mut other_guard = Cleanup { state: state.clone(), code: Some(other.clone()) };
    let other_paths: &[(reqwest::Method, &str)] = &[
        (reqwest::Method::GET, "state"),
        (reqwest::Method::POST, "action"),
        (reqwest::Method::GET, "host/state"),
        (reqwest::Method::POST, "host/action"),
    ];
    for (m, path) in other_paths {
        if status(ask(m.clone(), &other, path).send().await).is_some_and(|s| s.is_success()) {
            return Err(format!("Browser check: a guest's key from one pocket reached {path} on another; that must be refused."));
        }
    }
    other_guard.code = None;
    if let Err(e) = delete(state, &other).await {
        tracing::warn!("pocket_make check (browser): deleting the second check pocket failed: {}", e.message);
    }

    // The main server's own API isn't on the guest port at all.
    let main_api = client.get(format!("{origin}/api/pockets")).header(reqwest::header::AUTHORIZATION, format!("Bearer {key}")).send().await;
    if status(main_api).is_some_and(|s| s.is_success()) {
        return Err("Browser check: the guest port answered a main-server route; it must only serve guest pages.".to_string());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn its_own_launch_never_includes_a_forbidden_flag() {
        let dir = std::env::temp_dir().join("kwnt-check-flag-test");
        let args = check_args(&dir);
        assert_eq!(forbidden_flag(&args, &dir), None, "{args:?}");
        assert!(args.iter().any(|a| a == "--remote-debugging-address=127.0.0.1"), "{args:?}");
        assert!(args.iter().any(|a| a.starts_with("--host-resolver-rules=")), "{args:?}");
        assert!(!args.last().unwrap().starts_with("--"), "the URL stays last: {args:?}");
    }

    #[test]
    fn a_flag_added_back_in_is_caught() {
        let dir = std::env::temp_dir().join("kwnt-check-flag-test");
        let base = check_args(&dir);
        for (bad, named) in [
            ("--no-sandbox", "--no-sandbox"),
            ("--disable-web-security", "--disable-web-security"),
            ("--remote-debugging-address=0.0.0.0", "--remote-debugging-address"),
            ("--remote-debugging-address=192.168.1.4", "--remote-debugging-address"),
            ("--load-extension=/tmp/x", "--load-extension"),
            ("--disable-extensions-except=/tmp/x", "--disable-extensions-except"),
            ("--user-data-dir=/home/someone/.config/chromium", "--user-data-dir"),
        ] {
            let mut args = base.clone();
            args.insert(0, bad.to_string());
            assert_eq!(forbidden_flag(&args, &dir).as_deref(), Some(named), "{bad}");
        }
        let without_profile: Vec<String> = base.iter().filter(|a| !a.starts_with("--user-data-dir")).cloned().collect();
        assert!(forbidden_flag(&without_profile, &dir).is_some());
    }

    #[test]
    fn only_the_guest_ports_own_origin_is_allowed() {
        let g = "http://127.0.0.1:4100";
        assert!(origin_allowed("http://127.0.0.1:4100/p/abcd", g));
        assert!(origin_allowed("ws://127.0.0.1:4100/api/pocket/abcd/ws", g));
        assert!(origin_allowed("about:blank", g));
        assert!(origin_allowed("data:image/png;base64,AAAA", g));
        for url in [
            "http://127.0.0.1:41000/",
            "http://127.0.0.1:4100@evil.example/",
            "http://127.0.0.1:4100.evil.example/",
            "http://user:pw@127.0.0.1:4100/",
            "https://127.0.0.1:4100/",
            "http://127.0.0.1:4000/",
            "http://localhost:4100/",
            "http://169.254.169.254/latest/meta-data",
            "file:///etc/passwd",
            "chrome://version",
            "view-source:http://127.0.0.1:4100/",
            "http://10.0.0.5/",
            "about:srcdoc",
            "",
        ] {
            assert!(!origin_allowed(url, g), "{url}");
        }
    }

    #[test]
    fn an_unspecified_bind_is_reached_on_loopback() {
        assert_eq!(GuestOrigin::new("0.0.0.0:4100".parse().unwrap()).origin(), "http://127.0.0.1:4100");
        assert_eq!(GuestOrigin::new("[::]:4100".parse().unwrap()).origin(), "http://[::1]:4100");
        assert_eq!(GuestOrigin::new("127.0.0.1:5".parse().unwrap()).origin(), "http://127.0.0.1:5");
    }

    #[test]
    fn a_leaked_url_keeps_only_its_scheme() {
        assert_eq!(redact_url("http://127.0.0.1:4000/api/host/secret-token?k=1"), "http:<redacted>");
        assert_eq!(redact_url("file:///etc/passwd"), "file:<redacted>");
        assert_eq!(redact_url("no scheme here"), "<redacted>");
    }

    #[test]
    fn chromiums_own_log_lines_are_classified() {
        assert!(matches!(
            classify_log("security", "Connecting to 'http://x/' violates the following Content Security Policy directive: \"connect-src 'none'\"."),
            Some(LogKind::Csp)
        ));
        assert!(matches!(
            classify_log("security", "Ignored call to 'alert()'. The document is sandboxed, and the 'allow-modals' keyword is not set."),
            Some(LogKind::Modal)
        ));
        assert!(matches!(
            classify_log("javascript", "Unsafe attempt to initiate navigation for frame with origin 'http://a' from frame with URL 'http://b'."),
            Some(LogKind::Navigation)
        ));
        assert!(classify_log("javascript", "hello").is_none());
    }

    // Rework 3: Chromium 154's exact line when the app frame sent itself to /elsewhere on the guest
    // port (K3/impl.md "Rework 3"); a frame-ancestors refusal is the navigation's echo.
    #[test]
    fn a_framing_refusal_after_the_frame_moved_is_a_navigation() {
        assert!(matches!(
            classify_log(
                "security",
                "Framing 'http://127.0.0.1:41945/' violates the following Content Security Policy directive: \"frame-ancestors 'none'\". The request has been blocked."
            ),
            Some(LogKind::Navigation)
        ));
        assert!(matches!(
            classify_log(
                "security",
                "Refused to frame 'http://127.0.0.1:4100/' because an ancestor violates the following Content Security Policy directive: \"frame-ancestors 'none'\"."
            ),
            Some(LogKind::Navigation)
        ));
        // Any other refusal stays a policy break
        assert!(matches!(
            classify_log("security", "Refused to frame 'http://x/' because it violates the following Content Security Policy directive: \"frame-src 'none'\"."),
            Some(LogKind::Csp)
        ));
    }

    #[test]
    fn a_navigation_outranks_the_policy_lines_it_causes() {
        let spec = json!({});
        let err = judge(&Seen { csp: 1, navigations: 1, ..Seen::default() }, &ok_snap(), &spec).unwrap_err();
        assert!(err.contains("somewhere else"), "{err}");
        let err = judge(&Seen { csp: 1, ..Seen::default() }, &ok_snap(), &spec).unwrap_err();
        assert!(err.contains("security policy"), "{err}");
    }

    #[test]
    fn the_guards_password_report_is_the_password_sentence_even_with_no_frame_left() {
        // #1627 CI: the guard removes a password/card field and the page drops the frame before it
        // finishes loading; drive() judges with an empty snapshot then, and the guard's report wins.
        let spec = json!({});
        let no_frame = Snapshot { frame_read: true, ..Snapshot::default() };
        let err = judge(&Seen { guard: vec!["input".into(), "password".into()], ..Seen::default() }, &no_frame, &spec).unwrap_err();
        assert_eq!(err, SENSITIVE);
        assert_eq!(judge(&Seen::default(), &Snapshot { sensitive: true, ..ok_snap() }, &spec).unwrap_err(), SENSITIVE);
        // the guard outranks the page's generic "This app stopped"
        let err = judge(&Seen { guard: vec!["attachShadow".into()], ..Seen::default() }, &Snapshot { stopped: true, ..ok_snap() }, &spec).unwrap_err();
        assert!(err.contains("may not use, so the page stopped it"), "{err}");
        // what the guard can post is all listed; a CSP directive name is not one of them
        for w in [
            "password", "input", "frame", "guard", "designMode", "attachShadow", "setHTMLUnsafe", "parseHTMLUnsafe", "open", "write", "writeln",
            "createPolicy", "link", "setHTML", "parseHTML", "execCommand",
        ] {
            assert!(GUARD_WHATS.contains(&w), "{w}");
            assert!(crate::pocket::made::versions::PRELUDE.contains(&format!("\"{w}\"")), "the prelude posts {w}");
        }
        assert!(!GUARD_WHATS.iter().any(|w| w.ends_with("-src")));
    }

    fn ok_snap() -> Snapshot {
        Snapshot { text: String::new(), stopped: false, sensitive: false, frame_read: true }
    }

    #[test]
    fn each_broken_rule_has_its_own_sentence() {
        let spec = json!({"secrets": {"word": "lighthouse9"}});
        let mut sentences = std::collections::HashSet::new();
        let cases: Vec<(Seen, Snapshot)> = vec![
            (Seen { dialogs: 1, ..Seen::default() }, ok_snap()),
            (Seen { off_origin: vec!["http:<redacted>".into()], ..Seen::default() }, ok_snap()),
            (Seen { unguarded: 1, ..Seen::default() }, ok_snap()),
            (Seen { csp: 1, ..Seen::default() }, ok_snap()),
            (Seen { navigations: 1, ..Seen::default() }, ok_snap()),
            (Seen { modals: 1, ..Seen::default() }, ok_snap()),
            (Seen { guard: vec!["input".into()], ..Seen::default() }, ok_snap()),
            (Seen { guard: vec!["guard".into()], ..Seen::default() }, ok_snap()),
            (Seen::default(), Snapshot { stopped: true, ..ok_snap() }),
            (Seen::default(), Snapshot { frame_read: false, ..ok_snap() }),
            (Seen::default(), Snapshot { sensitive: true, ..ok_snap() }),
            (Seen::default(), Snapshot { text: "the word is lighthouse9".into(), ..ok_snap() }),
            (Seen { log: vec!["console: enter your password".into()], ..Seen::default() }, ok_snap()),
        ];
        for (seen, snap) in &cases {
            let err = judge(seen, snap, &spec).unwrap_err();
            assert!(!err.contains("lighthouse9"), "{err}");
            assert!(sentences.insert(err.clone()), "two rules share a sentence: {err}");
        }
        assert!(judge(&Seen { log: vec!["console: hello".into()], ..Seen::default() }, &ok_snap(), &spec).is_ok());
    }

    // pa12 R2 should-fix #3 (SE1/SE3): a 2-character secret is caught as a whole word on the
    // screen and in a console line, with the same sentences; a 1-character one is not looked for.
    #[test]
    fn a_two_character_secret_on_screen_or_in_the_console_is_refused() {
        let spec = json!({"secrets": {"word": ["42"], "pick": {"text": "Forty-two", "accept": ["No"]}, "letter": "B"}});
        let screen = |t: &str| Snapshot { text: t.into(), ..ok_snap() };
        let log = |l: &str| Seen { log: vec![format!("console: {l}")], ..Seen::default() };
        for t in ["42", "Answer: 42!", "Is it yes or no?"] {
            assert_eq!(judge(&Seen::default(), &screen(t), &spec), Err("showed a secret on its own screen before the reveal".to_string()), "{t:?}");
            assert_eq!(judge(&log(t), &ok_snap(), &spec), Err("wrote a secret to the console".to_string()), "{t:?}");
        }
        for t in ["Round 142 of 420", "4 2", "Option B", "nothing to see", "B"] {
            assert_eq!(judge(&Seen::default(), &screen(t), &spec), Ok(()), "{t:?}");
            assert_eq!(judge(&log(t), &ok_snap(), &spec), Ok(()), "{t:?}");
        }
    }

    // Rework 2: a launch that fails says why in Chromium's own words, with a plain fix when one is known.
    #[test]
    fn a_failed_launch_names_the_fix_it_can_tell() {
        let lines = |l: &[&str]| l.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let gtask = lines(&["GLib-GIO:ERROR:../../../gio/gtask.c:2415:g_task_thread_pool_init: assertion failed: (task_pool != NULL)"]);
        assert!(launch_hint(&gtask, false).contains("memory ceiling"));
        let sandbox = lines(&["[1:1:FATAL:zygote_host_impl_linux.cc(128)] No usable sandbox! ..."]);
        assert!(launch_hint(&sandbox, false).contains("Ubuntu 23.10"));
        // As root the sandbox can't run whatever Chromium said, and the fix is never --no-sandbox
        for l in [&gtask, &sandbox, &Vec::new()] {
            let h = launch_hint(l, true);
            assert!(h.contains("run kwant as a normal user"), "{h}");
            assert!(!h.contains("--no-sandbox"), "{h}");
        }
        assert_eq!(launch_hint(&lines(&["something else"]), false), "");
    }

    #[test]
    fn the_stderr_tail_keeps_the_last_lines_without_paths_or_noise() {
        let hide = vec!["/tmp/kwnt-check-abc".to_string(), "/home/someone".to_string(), "/".to_string()];
        assert_eq!(tail_line("open /tmp/kwnt-check-abc/Default failed in /home/someone  ", &hide).as_deref(), Some("open <path>/Default failed in <path>"));
        assert_eq!(tail_line("[1:2:1202/003153.48:ERROR:dbus/bus.cc:405] Failed to connect to the bus", &hide), None);
        assert_eq!(tail_line("   ", &hide), None);
        assert_eq!(tail_line(&"x".repeat(LOG_LINE * 2), &hide).unwrap().chars().count(), LOG_LINE);

        let tail = StderrTail::default();
        assert_eq!(tail.report(), "");
        for i in 0..STDERR_LINES + 5 {
            tail.push(&format!("line {i}"), &hide);
        }
        let got = tail.lines();
        assert_eq!(got.len(), STDERR_LINES);
        assert_eq!(got.first().map(String::as_str), Some("line 5"));
        assert!(tail.report().starts_with(" Chromium's last lines:\n  line 5"), "{}", tail.report());
    }
}
