//! Screen control on a Mac (screen-control S3a, autonomy/screen-control/s3-brief.md): the pinned
//! screen helper (cua-driver, MIT), whether this computer can use it, the person's switch, and
//! what macOS has granted. The bots' tools, their approvals and Stop are `server::screen_tools`
//! (S3b), with the rules in `mcp::screen_floor`.
//!
//! - The helper is one pinned release, checked against [`CUA_DRIVER_SHA256`] before anything is
//!   unpacked ([`helper`]). kwant never runs the release's `install.sh`.
//! - It always runs as `cua-driver mcp --direct`, as a child of kwant, so macOS asks about (and
//!   lists) kwant itself in Privacy & Security, never a separate app. With `--direct` the helper
//!   never raises a macOS prompt of its own (`check_permissions` reads only).
//! - Every run gets [`HELPER_ENV`]: no telemetry.
//! - Only on a Mac, and not while bots use the VM computer ([`availability`]).
//! - The switch is off until the person turns it on; each bot is off until the person turns it on
//!   for that bot (`db::screen_bots`). Bots can't change either: the routes are person-only and
//!   `settings_update` refuses screen settings.
pub mod helper;

use std::path::Path;
use std::sync::{Arc, Mutex};

use serde::Serialize;
use serde_json::{json, Value};

/// The pinned cua-driver release (same three values as `packaging/cua-driver/pin`).
pub const CUA_DRIVER_VERSION: &str = "0.73.7";
pub const CUA_DRIVER_ASSET: &str = "cua-driver-rs-0.73.7-darwin-universal.tar.gz";
pub const CUA_DRIVER_SHA256: &str = "fddbfc2f633e6d9309bc75ef7fd4211368f4ca732cf0dcaccd5c4d5e49b0551c";

/// Where the pinned release is downloaded from.
pub fn release_url() -> String {
    format!("https://github.com/trycua/cua/releases/download/cua-driver-rs-v{CUA_DRIVER_VERSION}/{CUA_DRIVER_ASSET}")
}

/// The folder inside the release tarball that holds the helper and its licences.
pub fn tarball_prefix() -> String {
    format!("cua-driver-rs-{CUA_DRIVER_VERSION}-darwin-universal")
}

/// Every run of the helper: Cua's telemetry off (their documented switch, and the common one).
pub const HELPER_ENV: [(&str, &str); 2] = [("CUA_TELEMETRY", "0"), ("DO_NOT_TRACK", "1")];

/// The helper's arguments: its MCP server, running inside kwant's own macOS permissions.
pub const HELPER_ARGS: [&str; 2] = ["mcp", "--direct"];

/// The person's switch (`"true"` when on). Not in `settings_update`'s list, so no bot can set it.
pub const SETTING_KEY: &str = "screen_control";

/// Whether this computer can use screen control, and why not.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Availability {
    pub available: bool,
    /// `vm` (bots use the VM computer) or `not_mac`.
    pub reason: Option<&'static str>,
    /// For `not_mac`: `linux` or `windows` (else none).
    pub os: Option<&'static str>,
}

/// [`Availability`] for `os` (`std::env::consts::OS`) with bots on the VM computer or not.
pub fn availability(os: &str, vm_mode: bool) -> Availability {
    match os {
        "macos" if vm_mode => Availability { available: false, reason: Some("vm"), os: None },
        "macos" => Availability { available: true, reason: None, os: None },
        "linux" => Availability { available: false, reason: Some("not_mac"), os: Some("linux") },
        "windows" => Availability { available: false, reason: Some("not_mac"), os: Some("windows") },
        _ => Availability { available: false, reason: Some("not_mac"), os: None },
    }
}

/// One macOS permission as the screens show it: `missing`, `granted` or `denied`. (`restart`,
/// which design.md allows, can't be told from outside, so kwant never says it.)
pub fn permission_word(granted: bool, seen_granted_before: bool) -> &'static str {
    match (granted, seen_granted_before) {
        (true, _) => "granted",
        // macOS doesn't say "turned off" apart from "never asked": kwant only knows it was on
        (false, true) => "denied",
        (false, false) => "missing",
    }
}

/// What the helper's `check_permissions` said: Accessibility and Screen Recording for kwant.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Granted {
    pub accessibility: bool,
    pub screen_recording: bool,
}

/// Reads a `check_permissions` result (its `structuredContent`). Only an answer about the host
/// (kwant, `source.attribution == "host"`) counts: one about Cua's own app or about another
/// caller says nothing about kwant, so it is no answer.
pub fn parse_check(result: &Value) -> Option<Granted> {
    let s = result.get("structuredContent")?;
    if s["source"]["attribution"].as_str() != Some("host") {
        return None;
    }
    Some(Granted { accessibility: s["accessibility"].as_bool()?, screen_recording: s["screen_recording"].as_bool()? })
}

/// System Settings › Privacy & Security, at one of the two panes kwant needs.
pub fn settings_url(pane: &str) -> Option<&'static str> {
    match pane {
        "accessibility" => Some("x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility"),
        "screen_recording" => Some("x-apple.systempreferences:com.apple.preference.security?Privacy_ScreenCapture"),
        _ => None,
    }
}

#[derive(Default)]
struct Seen {
    last: Option<Granted>,
    /// [`helper::Helper::installs`] when the helper was last asked, whether or not it answered.
    asked_at: Option<u64>,
    /// How many times asking finished.
    rounds: u64,
    accessibility_before: bool,
    screen_recording_before: bool,
}

/// Screen control's state for this kwnt: the helper download and the last permission answer.
pub struct Screen {
    pub helper: Arc<helper::Helper>,
    seen: Mutex<Seen>,
    /// Held while the helper is asked, so only one copy of it ever runs for this.
    asking: tokio::sync::Mutex<()>,
    os: &'static str,
}

impl Screen {
    pub fn new(helper: helper::Helper) -> Self {
        Self { helper: Arc::new(helper), seen: Mutex::default(), asking: tokio::sync::Mutex::new(()), os: std::env::consts::OS }
    }

    /// As if on `os` (tests: CI runs the Mac's paths on Linux).
    pub fn on_os(mut self, os: &'static str) -> Self {
        self.os = os;
        self
    }

    /// The OS [`availability`] is asked about.
    pub fn os(&self) -> &'static str {
        self.os
    }

    /// For this computer: the helper inside the Mac app if it has one, else the download into
    /// `<data_dir>/screen`.
    pub fn system(data_dir: &Path) -> Self {
        let bundled = std::env::current_exe()
            .ok()
            .and_then(|exe| crate::server::video::app_bundle_dir(&exe))
            .map(|dir| dir.join("cua-driver"));
        Self::new(helper::Helper::new(data_dir.join("screen"), release_url(), CUA_DRIVER_SHA256, bundled))
    }

    /// Keeps a permission answer, remembering what was ever granted (for `denied`).
    pub fn note(&self, granted: Granted) {
        let mut s = self.seen.lock().unwrap();
        s.accessibility_before |= granted.accessibility;
        s.screen_recording_before |= granted.screen_recording;
        s.last = Some(granted);
    }

    /// `{accessibility, screen_recording}`, each `missing`, `granted` or `denied`, from the last
    /// answer (`missing` before any).
    pub fn permissions(&self) -> Value {
        let s = self.seen.lock().unwrap();
        let now = s.last.unwrap_or(Granted { accessibility: false, screen_recording: false });
        json!({
            "accessibility": permission_word(now.accessibility, s.accessibility_before),
            "screen_recording": permission_word(now.screen_recording, s.screen_recording_before),
        })
    }

    /// Whether the helper that is there now was asked, even if it gave no answer.
    pub fn asked(&self) -> bool {
        self.seen.lock().unwrap().asked_at == Some(self.helper.installs())
    }

    fn rounds(&self) -> u64 {
        self.seen.lock().unwrap().rounds
    }

    /// The first look: [`Self::check`], at most once per kwant run and downloaded helper. A helper
    /// that didn't answer isn't started again by looking; only "Check again" does that.
    pub async fn check_once(self: &Arc<Self>) {
        if !self.asked() {
            self.ask(true).await;
        }
    }

    /// Asks the helper what macOS has granted kwant (reads only; no prompt) and keeps the answer,
    /// if it gave one about kwant. Nothing happens when there is no helper yet. A caller that
    /// comes while the helper is being asked waits for that answer instead of starting another.
    pub async fn check(self: &Arc<Self>) {
        self.ask(false).await;
    }

    async fn ask(self: &Arc<Self>, only_if_unasked: bool) {
        let before = self.rounds();
        let me = self.clone();
        // Its own task: a page that goes away mid-check neither stops it nor leaves it unrecorded
        let task = tokio::spawn(async move {
            let _one = me.asking.lock().await;
            if me.rounds() != before || (only_if_unasked && me.asked()) {
                return;
            }
            let Some(bin) = me.helper.path() else { return };
            let installs = me.helper.installs();
            let granted = ask_helper(&bin).await;
            if let Some(g) = granted {
                me.note(g);
            }
            let mut s = me.seen.lock().unwrap();
            s.asked_at = Some(installs);
            s.rounds += 1;
        });
        let _ = task.await;
    }
}

/// The helper as an MCP server: `mcp --direct` with [`HELPER_ENV`], nothing else from kwant.
pub fn helper_server(bin: &Path) -> crate::db::models::McpServer {
    crate::db::models::McpServer {
        id: String::new(),
        name: "screen".into(),
        transport: "stdio".into(),
        command: Some(bin.to_string_lossy().into_owned()),
        args: HELPER_ARGS.iter().map(|a| a.to_string()).collect(),
        url: None,
        env: HELPER_ENV.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(),
        headers: Default::default(),
        enabled: true,
        timeout_secs: 20,
        created_at: None,
    }
}

async fn ask_helper(bin: &Path) -> Option<Granted> {
    let mut client = match crate::mcp::client::McpClient::connect(&helper_server(bin), None).await {
        Ok(c) => c,
        Err(e) => {
            tracing::warn!(error = %e, "the screen helper didn't start");
            return None;
        }
    };
    // Reads only: no prompt, and no test capture (which would raise macOS's own capture alert)
    let answer = client.call_tool("check_permissions", json!({"prompt": false, "probe_direct_capture": false})).await;
    client.shutdown().await;
    match answer {
        Ok(r) if !r.is_error => {
            let granted = parse_check(&r.raw);
            if granted.is_none() {
                tracing::warn!("the screen helper's permission answer wasn't about kwant");
            }
            granted
        }
        Ok(r) => {
            tracing::warn!(text = %r.text, "the screen helper's permission check failed");
            None
        }
        Err(e) => {
            tracing::warn!(error = %e, "the screen helper's permission check failed");
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pin_matches_the_packaging_pin() {
        let pin = include_str!("../../packaging/cua-driver/pin");
        let value = |key: &str| {
            pin.lines().find_map(|l| l.strip_prefix(&format!("{key}="))).unwrap_or_else(|| panic!("{key} missing from the pin")).trim().to_string()
        };
        assert_eq!(value("CUA_DRIVER_VERSION"), CUA_DRIVER_VERSION);
        assert_eq!(value("CUA_DRIVER_ASSET"), CUA_DRIVER_ASSET);
        assert_eq!(value("CUA_DRIVER_SHA256"), CUA_DRIVER_SHA256);
        assert_eq!(CUA_DRIVER_SHA256.len(), 64);
        assert!(CUA_DRIVER_SHA256.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()));
    }

    #[test]
    fn the_release_comes_from_cuas_github_release() {
        assert_eq!(
            release_url(),
            "https://github.com/trycua/cua/releases/download/cua-driver-rs-v0.73.7/cua-driver-rs-0.73.7-darwin-universal.tar.gz"
        );
        assert_eq!(tarball_prefix(), "cua-driver-rs-0.73.7-darwin-universal");
    }

    #[test]
    fn the_helper_runs_direct_without_telemetry_and_nothing_inherited_from_kwant() {
        let s = helper_server(Path::new("/x/cua-driver"));
        assert_eq!(s.args, vec!["mcp", "--direct"]);
        assert_eq!(s.env.get("CUA_TELEMETRY").map(String::as_str), Some("0"));
        assert_eq!(s.env.get("DO_NOT_TRACK").map(String::as_str), Some("1"));
        assert_eq!(s.env.len(), 2);
        assert!(!s.args.iter().any(|a| a.contains("dangerously")));
    }

    #[test]
    fn only_a_mac_off_the_vm_computer_is_available() {
        assert_eq!(availability("macos", false), Availability { available: true, reason: None, os: None });
        assert_eq!(availability("macos", true), Availability { available: false, reason: Some("vm"), os: None });
        assert_eq!(availability("linux", false), Availability { available: false, reason: Some("not_mac"), os: Some("linux") });
        assert_eq!(availability("linux", true).reason, Some("not_mac"));
        assert_eq!(availability("windows", false), Availability { available: false, reason: Some("not_mac"), os: Some("windows") });
        assert_eq!(availability("freebsd", false), Availability { available: false, reason: Some("not_mac"), os: None });
    }

    #[test]
    fn denied_only_after_kwant_saw_it_granted() {
        assert_eq!(permission_word(false, false), "missing");
        assert_eq!(permission_word(true, false), "granted");
        assert_eq!(permission_word(true, true), "granted");
        assert_eq!(permission_word(false, true), "denied");
    }

    #[test]
    fn the_screen_remembers_a_grant_that_went_away() {
        let tmp = std::env::temp_dir();
        let screen = Screen::new(helper::Helper::new(tmp.join("unused-screen"), "http://127.0.0.1:9/x".into(), CUA_DRIVER_SHA256, None));
        assert!(!screen.asked());
        assert_eq!(screen.permissions(), json!({"accessibility": "missing", "screen_recording": "missing"}));
        screen.note(Granted { accessibility: true, screen_recording: false });
        assert_eq!(screen.permissions(), json!({"accessibility": "granted", "screen_recording": "missing"}));
        screen.note(Granted { accessibility: false, screen_recording: false });
        assert_eq!(screen.permissions(), json!({"accessibility": "denied", "screen_recording": "missing"}));
    }

    /// The shape cua-driver 0.73.7's `check_permissions` answers with under `mcp --direct`
    /// (platform-macos/src/tools/check_permissions.rs, `permission_source` host branch).
    fn answer(attribution: &str, ax: bool, sr: bool) -> Value {
        json!({
            "content": [{"type": "text", "text": "✅ Accessibility: granted."}],
            "structuredContent": {
                "accessibility": ax,
                "screen_recording": sr,
                "screen_recording_capturable": null,
                "direct_capture_status": "not_checked",
                "direct_capture_error": null,
                "source": {"attribution": attribution, "direct_runtime": true, "embedded": false}
            }
        })
    }

    #[test]
    fn only_an_answer_about_kwant_counts() {
        assert_eq!(parse_check(&answer("host", true, false)), Some(Granted { accessibility: true, screen_recording: false }));
        assert_eq!(parse_check(&answer("host", false, true)), Some(Granted { accessibility: false, screen_recording: true }));
        // Cua's own app, or whoever started it: not kwant's permissions
        assert_eq!(parse_check(&answer("driver-daemon", true, true)), None);
        assert_eq!(parse_check(&answer("caller", true, true)), None);
        // no structured answer, or a field that isn't a yes/no
        assert_eq!(parse_check(&json!({"content": []})), None);
        let mut odd = answer("host", true, true);
        odd["structuredContent"]["accessibility"] = json!("yes");
        assert_eq!(parse_check(&odd), None);
    }

    #[test]
    fn only_the_two_privacy_panes_open() {
        assert_eq!(settings_url("accessibility"), Some("x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility"));
        assert_eq!(settings_url("screen_recording"), Some("x-apple.systempreferences:com.apple.preference.security?Privacy_ScreenCapture"));
        for pane in ["", "Accessibility", "full_disk", "accessibility;open -a Terminal", "../x"] {
            assert_eq!(settings_url(pane), None, "{pane}");
        }
    }
}
