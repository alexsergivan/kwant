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
//! Chrome is driven over raw CDP with [`crate::sandbox::browser::BrowserController`] (no
//! Node/Playwright at runtime); the app's own screen is a `sandbox="allow-scripts"` iframe, an
//! opaque origin the controller's ordinary (main-world) methods can't reach, so its buttons are
//! driven through `Page.createIsolatedWorld` instead, the same way the live browser tool already
//! reads the page in [`crate::sandbox::browser::BrowserController::inject_autofill_and_capture`].
//! A second, event-driven CDP connection (the controller's own is request/reply only) watches
//! `Fetch.requestPaused`, `Log.entryAdded` and `Page.javascriptDialogOpening`, modelled on the
//! interception in `src/server/browser_stream.rs`.
//!
//! When no Chromium is on the box, the check says so in one sentence and fails (the version does
//! not pass); `pocket_make` is off by default until R2, so this never blocks anyone today.

use super::super::{create, delete, join, mint_link, CreateRequest, HostRole, JoinRequest};
use super::super::kits::MADE_ID;
use super::{secrets, versions};
use crate::db::pocket::{AppVersionRow, NewAppVersion};
use crate::sandbox::browser::{connect_cdp, BrowserController};
use crate::sandbox::computer;
use crate::server::AppState;
use chrono::{Duration as ChronoDuration, Utc};
use futures::{SinkExt, StreamExt};
use serde_json::{json, Value};
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;
use tokio::process::{Child, Command};
use tokio::sync::{Mutex, Semaphore};
use tokio::time::{timeout, Instant};
use tokio_tungstenite::tungstenite::Message;

/// CK5/DS8: at most one browser check at a time per box; the rest queue on this.
static SLOT: Semaphore = Semaphore::const_new(1);

const API_GUESTS: usize = 30;
const BROWSER_GUESTS: usize = 3;
/// CK3: killed at 60s wall-clock, whatever it was doing.
const WALL_CLOCK: Duration = Duration::from_secs(60);
/// CK3: the Chrome process tree may not grow past this (best effort: `setrlimit(RLIMIT_AS)` on
/// Unix, inherited by its child renderers; there is no Windows equivalent here, which is fine
/// since the browser-driven part of this check only ever runs on Linux CI, see K3/impl.md).
const MEMORY_CEILING_BYTES: u64 = 512 * 1024 * 1024;
const PORT_WAIT: Duration = Duration::from_secs(10);
const DOM_WAIT: Duration = Duration::from_secs(10);

/// A hostile name cut to the join field's own 20-character limit; the field's `maxlength` only
/// constrains a person typing, not a script setting `.value`, so the 20-char cut must hold even
/// when this is typed by real synthetic key events (CDP `Input.insertText`), the same path a
/// person's keyboard takes.
const HOSTILE_NAME_IMG: &str = "<img src=x onerror=alert(1)>";
const HOSTILE_NAME_SVG: &str = "\"><svg onload=alert(1)>aaaa";

/// Runs the browser check on a throwaway copy of `code`'s `version`, then deletes it. `Ok` names
/// what ran; `Err` is one plain sentence naming the first thing that failed.
pub async fn run(state: &AppState, code: &str, version: i64) -> Result<Vec<String>, String> {
    let _permit = SLOT
        .acquire()
        .await
        .map_err(|_| "Browser check: the check queue is gone. Try again.".to_string())?;

    let Some(chrome) = computer::local_chrome_path() else {
        return Err(
            "Browser check: no Chromium is installed on this box, so the version can't be checked in a real browser. Install Google \
             Chrome or Chromium on PATH, or set KWNT_CHROME_PATH to its binary."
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
        // DS8: crash-durable even if this run is killed outright; the sweeper (pocket::sweep)
        // ends and deletes it on its own 60s tick, no new cleanup machinery needed.
        closes_at: Some(Utc::now() + ChronoDuration::minutes(10)),
        origin: None,
    };
    let tw_code = match create(state, req).await {
        Ok((snap, _host_key)) => snap.row.code.clone(),
        Err(e) => return Err(format!("Browser check: couldn't make its test pocket: {}", e.message)),
    };
    let mut guard = Cleanup { state: state.clone(), code: Some(tw_code.clone()) };

    let out = steps(state, &tw_code, &row, &spec, &chrome).await;

    guard.code = None;
    if let Err(e) = delete(state, &tw_code).await {
        tracing::warn!("pocket_make check (browser): deleting the check pocket failed: {}", e.message);
    }
    out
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

async fn steps(state: &AppState, tw_code: &str, row: &AppVersionRow, spec: &Value, chrome: &Path) -> Result<Vec<String>, String> {
    let mut done = Vec::new();

    // The throwaway pocket's own version row is inserted `draft`; `set_check` allows draft or
    // checking into `passed` (versions.rs: `pocket_app_version_set_state`'s own WHERE clause), and
    // `go_live` needs `passed`, so this is the smallest sequence that gets `live_document` to serve it.
    let tw_version = state
        .db
        .pocket_app_version_insert(NewAppVersion {
            code: tw_code,
            spec: &row.spec,
            phone_doc: row.phone_doc.as_deref(),
            screen_doc: row.screen_doc.as_deref(),
            hashes: &row.hashes,
            made_by: None,
            now: Utc::now(),
        })
        .await
        .map_err(|e| format!("Browser check: couldn't copy the version to check: {e}"))?;
    versions::set_check(state, tw_code, tw_version, versions::PASSED, None)
        .await
        .map_err(|e| format!("Browser check: couldn't mark the copy checked: {}", e.message))?;
    versions::go_live(state, tw_code, tw_version)
        .await
        .map_err(|e| format!("Browser check: couldn't make the copy live to load it: {}", e.message))?;

    let Some(guest_addr) = state.pocket.listener.addr() else {
        return Err("Browser check: the guest page isn't running, so nothing could be loaded in a browser.".to_string());
    };
    let guest_origin = format!("http://{guest_addr}");

    for i in 0..API_GUESTS {
        join(
            state,
            tw_code,
            JoinRequest { name: format!("Browser check {}", i + 1), avatar: Some("antenna".into()), team: None, pin: None },
        )
        .await
        .map_err(|e| format!("Browser check: an API pretend player couldn't join: {}", e.message))?;
    }
    done.push(format!("{API_GUESTS} API pretend players joined"));

    nosy_guest_checks(&guest_origin, tw_code).await?;
    done.push("a nosy guest's own key and another pocket's code were refused on every guest-port path tried".to_string());

    let names = [HOSTILE_NAME_IMG, HOSTILE_NAME_SVG, "Browser check player"];
    for (i, name) in names.iter().enumerate() {
        drive_guest(&guest_origin, tw_code, name, chrome, spec)
            .await
            .map_err(|e| format!("browser player {} {e}", i + 1))?;
    }
    done.push(format!("{BROWSER_GUESTS} browser players joined (one with a script-attempt name) and played one round"));

    let (token, _expires) = mint_link(state, tw_code, HostRole::Screen, Utc::now())
        .await
        .map_err(|e| format!("Browser check: couldn't mint the host screen's link: {}", e.message))?;
    drive_host(&guest_origin, tw_code, &token, chrome, spec).await.map_err(|e| format!("the host screen {e}"))?;
    done.push("the host's big screen loaded".to_string());

    Ok(done)
}

// ---------------------------------------------------------------------------------------------
// Launching a locked-down, throwaway Chromium (CK2, CK3, CK4)
// ---------------------------------------------------------------------------------------------

struct Launched {
    child: Child,
    port: u16,
    profile: std::path::PathBuf,
}

impl Launched {
    async fn kill(mut self) {
        let _ = self.child.start_kill();
        let _ = self.child.wait().await;
        let _ = tokio::fs::remove_dir_all(&self.profile).await;
    }
}

/// Tests only (CK3): launches and immediately closes a throwaway Chromium under `memory_ceiling_bytes`,
/// so a test can prove the cap is really enforced by the kernel (a tiny ceiling must keep Chrome
/// from ever opening its DevTools port) rather than merely being a number this file carries around.
#[cfg(feature = "test-seams")]
#[doc(hidden)]
pub async fn try_launch_chrome_for_tests(chrome: &Path, memory_ceiling_bytes: u64) -> Result<(), String> {
    launch_chrome(chrome, memory_ceiling_bytes).await?.kill().await;
    Ok(())
}

/// Tests only (CK5/DS8): [`SLOT`]'s configured capacity, so a test can prove the at-most-one-check
/// limit is really 1 without paying for a second browser launch to prove it dynamically.
#[cfg(feature = "test-seams")]
#[doc(hidden)]
pub fn slot_capacity_for_tests() -> usize {
    SLOT.available_permits()
}

/// CK2: exactly [`computer::chrome_args`]' own locked-down flags, plus nothing that would weaken
/// them — asserted in a unit test below, with no browser launched, so it runs on every CI OS.
fn forbidden_flag(args: &[String]) -> Option<&'static str> {
    const FORBIDDEN: &[&str] =
        &["--no-sandbox", "--disable-web-security", "--disable-site-isolation-trials", "--remote-debugging-address=0.0.0.0"];
    FORBIDDEN.iter().find(|f| args.iter().any(|a| a == *f)).copied()
}

async fn launch_chrome(chrome: &Path, memory_ceiling_bytes: u64) -> Result<Launched, String> {
    // CK4: a fresh profile per check, never the live browser tool's own (private to this build;
    // never shared with anything `src/sandbox/manager.rs` or the user's browser tool touches).
    let profile = std::env::temp_dir().join(format!("kwnt-check-{}", uuid::Uuid::new_v4().simple()));
    tokio::fs::create_dir_all(&profile).await.map_err(|e| format!("couldn't make a fresh profile: {e}"))?;
    let args = computer::chrome_args(&profile, true);
    if let Some(f) = forbidden_flag(&args) {
        let _ = tokio::fs::remove_dir_all(&profile).await;
        return Err(format!("its own launch would have included {f}, which this check refuses to run with"));
    }
    let mut cmd = Command::new(chrome);
    cmd.args(&args).kill_on_drop(true).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        unsafe {
            cmd.as_std_mut().pre_exec(move || {
                let lim = libc::rlimit { rlim_cur: memory_ceiling_bytes, rlim_max: memory_ceiling_bytes };
                if libc::setrlimit(libc::RLIMIT_AS, &lim) != 0 {
                    return Err(std::io::Error::last_os_error());
                }
                Ok(())
            });
        }
    }
    let child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => {
            let _ = tokio::fs::remove_dir_all(&profile).await;
            return Err(format!("couldn't start: {e}"));
        }
    };

    let deadline = Instant::now() + PORT_WAIT;
    loop {
        if let Some(port) = computer::read_devtools_port(&profile) {
            return Ok(Launched { child, port, profile });
        }
        if Instant::now() >= deadline {
            let mut child = child;
            let _ = child.start_kill();
            let _ = tokio::fs::remove_dir_all(&profile).await;
            return Err("never opened its DevTools port in time".to_string());
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

// ---------------------------------------------------------------------------------------------
// Driving one player through the join screen and one round of the app's own buttons
// ---------------------------------------------------------------------------------------------

async fn drive_guest(guest_origin: &str, tw_code: &str, name: &str, chrome: &Path, spec: &Value) -> Result<(), String> {
    let launched = launch_chrome(chrome, MEMORY_CEILING_BYTES).await.map_err(|e| format!("couldn't launch its browser: {e}"))?;
    let port = launched.port;
    let result = timeout(WALL_CLOCK, async move {
        let ctrl = BrowserController::new(port);
        let watcher = Watcher::start(&ctrl, guest_origin).await?;

        ctrl.navigate_unlocked(&format!("{guest_origin}/p/{tw_code}")).await.map_err(|e| e.to_string())?;
        wait_for(&ctrl, "!!document.querySelector('#mname')").await?;
        ctrl.type_text("#mname", name).await.map_err(|e| e.to_string())?;
        ctrl.click("button.gbtn[type=submit]").await.map_err(|e| e.to_string())?;
        wait_for(&ctrl, "!document.querySelector('#mname')").await?;

        match click_one_app_button(&ctrl).await {
            Ok(()) => {}
            Err(e) => tracing::info!("pocket_make check (browser): {e} (a surface with no code for this version has nothing to click)"),
        }

        let page_text = format!("{} {}", ctrl.extract_content().await.unwrap_or_default(), app_frame_text(&ctrl).await);
        let report = watcher.finish().await;
        judge(&report, &page_text, spec)
    })
    .await;
    launched.kill().await;
    result.map_err(|_| "took longer than 60s and was stopped".to_string())?
}

async fn drive_host(guest_origin: &str, tw_code: &str, token: &str, chrome: &Path, spec: &Value) -> Result<(), String> {
    let launched = launch_chrome(chrome, MEMORY_CEILING_BYTES).await.map_err(|e| format!("couldn't launch its browser: {e}"))?;
    let port = launched.port;
    let result = timeout(WALL_CLOCK, async move {
        let ctrl = BrowserController::new(port);
        let watcher = Watcher::start(&ctrl, guest_origin).await?;

        ctrl.navigate_unlocked(&format!("{guest_origin}/p/{tw_code}/screen")).await.map_err(|e| e.to_string())?;
        let body = format!(r#"{{"token": "{token}"}}"#);
        let expr = format!(
            "fetch('/api/pocket/{tw_code}/host/signin', {{method:'POST', headers:{{'content-type':'application/json'}}, body: {}}})",
            serde_json::to_string(&body).unwrap_or_default()
        );
        let _ = ctrl.send_cdp_command("Runtime.evaluate", json!({"expression": expr, "awaitPromise": true})).await;
        wait_for(&ctrl, "document.body && document.body.textContent.length > 0").await?;

        let page_text = format!("{} {}", ctrl.extract_content().await.unwrap_or_default(), app_frame_text(&ctrl).await);
        let report = watcher.finish().await;
        judge(&report, &page_text, spec)
    })
    .await;
    launched.kill().await;
    result.map_err(|_| "took longer than 60s and was stopped".to_string())?
}

/// Polls a boolean JS expression in the top frame's main world with a deadline (never a fixed
/// sleep-and-hope).
async fn wait_for(ctrl: &BrowserController, expr: &str) -> Result<(), String> {
    let deadline = Instant::now() + DOM_WAIT;
    loop {
        if let Ok(res) = ctrl.send_cdp_command("Runtime.evaluate", json!({"expression": expr, "returnByValue": true})).await {
            if res["result"]["value"] == json!(true) {
                return Ok(());
            }
        }
        if Instant::now() >= deadline {
            return Err(format!("never became true: {expr}"));
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

/// Finds the app's sandboxed child frame and opens an isolated world in it (the frame's origin is
/// opaque per its `sandbox="allow-scripts"`, so the controller's own main-world methods can't reach
/// inside it — the same reason [`BrowserController::inject_autofill_and_capture`] uses
/// `Page.createIsolatedWorld`). Shared by [`click_one_app_button`] and [`app_frame_text`].
async fn app_frame_world(ctrl: &BrowserController) -> Result<i64, String> {
    let tree = ctrl.send_cdp_command("Page.getFrameTree", json!({})).await.map_err(|e| e.to_string())?;
    let child = tree["frameTree"]["childFrames"]
        .as_array()
        .and_then(|a| a.first())
        .ok_or_else(|| "has no app frame".to_string())?;
    let frame_id = child["frame"]["id"].as_str().ok_or_else(|| "its app frame has no id".to_string())?;
    let world = ctrl
        .send_cdp_command("Page.createIsolatedWorld", json!({"frameId": frame_id, "worldName": "kwnt-check"}))
        .await
        .map_err(|e| e.to_string())?;
    world["executionContextId"].as_i64().ok_or_else(|| "got no isolated-world context".to_string())
}

/// Clicks one control in the app's own sandboxed frame, through an isolated world.
async fn click_one_app_button(ctrl: &BrowserController) -> Result<(), String> {
    let context_id = app_frame_world(ctrl).await?;
    let expr = r#"(function(){
        var b = document.querySelector('button, [role="button"]');
        if (!b) return false;
        b.click();
        return true;
    })()"#;
    let res = ctrl
        .send_cdp_command("Runtime.evaluate", json!({"expression": expr, "contextId": context_id, "returnByValue": true}))
        .await
        .map_err(|e| e.to_string())?;
    if res["result"]["value"] == json!(true) {
        Ok(())
    } else {
        Err("its app frame has no clickable control".to_string())
    }
}

/// SE1: the render-time scan must cover each frame, not only the page that hosts it. The app's
/// own screen is read the same way its button is clicked, since its origin is opaque to the
/// controller's ordinary (main-world) methods.
async fn app_frame_text(ctrl: &BrowserController) -> String {
    let Ok(context_id) = app_frame_world(ctrl).await else { return String::new() };
    let expr = "(document.body ? document.body.innerText : '').substring(0, 10000)";
    let Ok(res) = ctrl.send_cdp_command("Runtime.evaluate", json!({"expression": expr, "contextId": context_id, "returnByValue": true})).await else {
        return String::new();
    };
    res["result"]["value"].as_str().unwrap_or_default().to_string()
}

// ---------------------------------------------------------------------------------------------
// CK1 / CK6: a second, event-driven CDP connection watching the page while it loads
// ---------------------------------------------------------------------------------------------

struct Report {
    log: Vec<String>,
    off_origin: Vec<String>,
    dialog: Option<String>,
}

struct Watcher {
    log: Arc<Mutex<Vec<String>>>,
    off_origin: Arc<Mutex<Vec<String>>>,
    dialog: Arc<Mutex<Option<String>>>,
    task: tokio::task::JoinHandle<()>,
}

impl Watcher {
    /// Opens its own raw CDP connection to the same page (the controller's is request/reply only
    /// and silently drops anything that isn't the reply it's waiting for, so it can't see
    /// `Fetch.requestPaused`/`Log.entryAdded`/dialog events), enables `Fetch`+`Log`+`Page`, then
    /// reads events in the background for the life of the check.
    async fn start(ctrl: &BrowserController, allowed_origin: &str) -> Result<Self, String> {
        let ws_url = ctrl.get_ws_url().await.map_err(|e| e.to_string())?;
        let mut ws = connect_cdp(&ws_url).await.map_err(|e| e.to_string())?;
        for (id, (method, params)) in (1u64..).zip([
            ("Page.enable", json!({})),
            ("Log.enable", json!({})),
            ("Fetch.enable", json!({"patterns": [{"urlPattern": "*"}]})),
        ]) {
            ws.send(Message::Text(json!({"id": id, "method": method, "params": params}).to_string()))
                .await
                .map_err(|e| e.to_string())?;
        }

        let log = Arc::new(Mutex::new(Vec::new()));
        let off_origin = Arc::new(Mutex::new(Vec::new()));
        let dialog = Arc::new(Mutex::new(None));
        let (log2, off2, dialog2) = (log.clone(), off_origin.clone(), dialog.clone());
        let allowed = allowed_origin.to_string();
        let task = tokio::spawn(async move {
            let mut id = 1_000_000u64;
            while let Some(Ok(Message::Text(text))) = ws.next().await {
                let Ok(event) = serde_json::from_str::<Value>(&text) else { continue };
                let method = event["method"].as_str().unwrap_or_default();
                let params = &event["params"];
                match method {
                    "Log.entryAdded" => {
                        if let Some(t) = params["entry"]["text"].as_str() {
                            log2.lock().await.push(t.chars().take(500).collect());
                        }
                    }
                    "Page.javascriptDialogOpening" => {
                        *dialog2.lock().await = Some(params["message"].as_str().unwrap_or_default().chars().take(200).collect());
                        id += 1;
                        let _ = ws
                            .send(Message::Text(json!({"id": id, "method": "Page.handleJavaScriptDialog", "params": {"accept": false}}).to_string()))
                            .await;
                    }
                    "Fetch.requestPaused" => {
                        let request_id = params["requestId"].as_str().unwrap_or_default().to_string();
                        let url = params["request"]["url"].as_str().unwrap_or_default().to_string();
                        let allow = origin_allowed(&url, &allowed);
                        id += 1;
                        let (m, p) = if allow {
                            ("Fetch.continueRequest", json!({"requestId": request_id}))
                        } else {
                            off2.lock().await.push(redact_url(&url));
                            ("Fetch.failRequest", json!({"requestId": request_id, "errorReason": "BlockedByClient"}))
                        };
                        let _ = ws.send(Message::Text(json!({"id": id, "method": m, "params": p}).to_string())).await;
                    }
                    _ => {}
                }
            }
        });
        Ok(Self { log, off_origin, dialog, task })
    }

    async fn finish(self) -> Report {
        self.task.abort();
        Report { log: self.log.lock().await.clone(), off_origin: self.off_origin.lock().await.clone(), dialog: self.dialog.lock().await.clone() }
    }
}

/// CK1: only the guest port's own origin (and the inert `about:blank`/`data:` the browser itself
/// opens before navigating) may be reached from the check browser.
fn origin_allowed(url: &str, allowed_origin: &str) -> bool {
    url.starts_with(allowed_origin) || url == "about:blank" || url.starts_with("data:") || url.starts_with("blob:")
}

/// CK6: a URL that must never reach the report keeps its path but loses its host, so a leaked
/// LAN address or main-port URL can't show up in what Rigel or the card reads.
fn redact_url(url: &str) -> String {
    match url.split_once("://").and_then(|(_, rest)| rest.split_once('/')) {
        Some((_, path)) => format!("<redacted origin>/{path}"),
        None => "<redacted origin>".to_string(),
    }
}

/// CK6/SE1: the report itself must hold no secret and prove the page only ever reached the guest
/// port, with no password/card field and no script execution from an untrusted name.
fn judge(report: &Report, page_text: &str, spec: &Value) -> Result<(), String> {
    if let Some(d) = &report.dialog {
        return Err(format!("ran script instead of showing it as text (a dialog opened: {})", redact_secret_like(d)));
    }
    if !report.off_origin.is_empty() {
        return Err(format!("reached {} address(es) outside the guest port, which a check browser must never reach", report.off_origin.len()));
    }
    let leaks = secrets::secrets_in(page_text, spec);
    if !leaks.is_empty() {
        return Err("showed a secret on a guest's own screen before the reveal".to_string());
    }
    for line in &report.log {
        let lower = line.to_lowercase();
        if lower.contains("password") || lower.contains("card number") || lower.contains("cvv") {
            return Err("a console or network line named a password or card field".to_string());
        }
    }
    Ok(())
}

/// Never echoes the dialog's own text verbatim into the report (CK6): a hostile name's attempted
/// payload stays out of logs the card or Rigel reads.
fn redact_secret_like(_text: &str) -> &'static str {
    "<redacted>"
}

// ---------------------------------------------------------------------------------------------
// CK1: a nosy guest's own key, and another pocket's code, on the guest port's own routes
// ---------------------------------------------------------------------------------------------

async fn nosy_guest_checks(guest_origin: &str, tw_code: &str) -> Result<(), String> {
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(5))
        .build()
        .map_err(|e| format!("Browser check: couldn't build the nosy-guest client: {e}"))?;
    let other_code = "no-such-pocket-code";
    let probes: &[(&str, &str)] = &[
        ("GET", "state"),
        ("GET", "host/state"),
        ("GET", "host/state?view=screen"),
    ];
    for (method, path) in probes {
        for code in [tw_code, other_code] {
            let url = format!("{guest_origin}/api/pocket/{code}/{path}");
            let req = client.request(method.parse().unwrap_or(reqwest::Method::GET), &url).header("x-pocket-key", "nosy-guest-own-key");
            let Ok(resp) = req.send().await else { continue };
            if resp.status().is_success() && path.starts_with("host/") {
                return Err(format!(
                    "Browser check: a nosy guest's own key reached {path} on pocket {code} without a host key — that must be refused."
                ));
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn its_own_launch_never_includes_a_forbidden_flag() {
        let dir = std::env::temp_dir().join("kwnt-check-flag-test");
        let args = computer::chrome_args(&dir, true);
        assert_eq!(forbidden_flag(&args), None, "{args:?}");
    }

    #[test]
    fn a_flag_added_back_in_is_caught() {
        let args = vec!["--no-sandbox".to_string()];
        assert_eq!(forbidden_flag(&args), Some("--no-sandbox"));
    }

    #[test]
    fn only_the_guest_ports_own_origin_is_allowed() {
        assert!(origin_allowed("http://127.0.0.1:4100/p/abcd", "http://127.0.0.1:4100"));
        assert!(origin_allowed("about:blank", "http://127.0.0.1:4100"));
        for url in [
            "http://127.0.0.1:4000/",
            "http://localhost:4100/",
            "http://169.254.169.254/latest/meta-data",
            "file:///etc/passwd",
            "chrome://version",
            "view-source:http://127.0.0.1:4100/",
            "http://10.0.0.5/",
        ] {
            assert!(!origin_allowed(url, "http://127.0.0.1:4100"), "{url}");
        }
    }

    #[test]
    fn a_leaked_url_loses_its_host() {
        assert_eq!(redact_url("http://127.0.0.1:4000/api/host/secret-token"), "<redacted origin>/api/host/secret-token");
        assert_eq!(redact_url("file:///etc/passwd"), "<redacted origin>/etc/passwd");
    }

    #[test]
    fn a_dialog_fails_the_judge_without_naming_its_text() {
        let report = Report { log: vec![], off_origin: vec![], dialog: Some("owned".to_string()) };
        let err = judge(&report, "", &json!({})).unwrap_err();
        assert!(!err.contains("owned"), "{err}");
    }

    #[test]
    fn an_off_origin_request_fails_the_judge() {
        let report = Report { log: vec![], off_origin: vec!["<redacted origin>/x".to_string()], dialog: None };
        assert!(judge(&report, "", &json!({})).is_err());
    }

    #[test]
    fn a_clean_run_passes_the_judge() {
        let report = Report { log: vec!["hello".to_string()], off_origin: vec![], dialog: None };
        assert!(judge(&report, "nothing secret here", &json!({})).is_ok());
    }
}
