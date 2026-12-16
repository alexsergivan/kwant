//! screen-control S3b on a real Mac: kwant's own screen tools with the real, pinned cua-driver and
//! TextEdit, where `screen_tools_test.rs` has a fake helper. These two run only in
//! `.github/workflows/screen-mac.yml`, through `scripts/screen_mac_ci.sh`: it puts this binary in an
//! app with the helper beside it (as kwant.app has it) and starts the app through LaunchServices, so
//! macOS asks about the app and not about the shell that started it. They are compiled everywhere,
//! so a change that breaks them shows in any pull request.
#![cfg(unix)]
mod common;

use std::process::{Command, Stdio};
use std::sync::atomic::Ordering;
use std::time::Duration;

use axum::http::StatusCode;
use common::*;
use kwnt::db::models::Approval;
use kwnt::db::spaces::SpaceId;
use kwnt::mcp::screen_floor::{ACT, LOOK};
use kwnt::server::continuity::{SelfScope, TurnOrigin};
use kwnt::server::mcp_runtime::{self, TurnApprovalOpts};
use serde_json::{json, Value};

/// Typed while macOS hasn't let the app in: it must never arrive.
const UNGRANTED: &str = "typed without permission";

/// What is on the screen, asked of macOS and not of the helper: the pointer, the app in front and
/// how many windows TextEdit shows. Needs no permission.
const ORACLE: &str = r#"
ObjC.import('AppKit');
ObjC.import('CoreGraphics');
function run() {
  const at = $.NSEvent.mouseLocation;
  const list = ObjC.deepUnwrap(ObjC.castRefToObject($.CGWindowListCopyWindowInfo(1 | 16, 0))) || [];
  const mine = list.filter((w) => w.kCGWindowOwnerName === 'TextEdit' && w.kCGWindowLayer === 0 && ((w.kCGWindowBounds || {}).Height || 0) > 80);
  return JSON.stringify({
    mouse: [Math.round(at.x), Math.round(at.y)],
    front: ObjC.unwrap($.NSWorkspace.sharedWorkspace.frontmostApplication.bundleIdentifier) || null,
    textedit: mine.length,
  });
}"#;

fn screen_now() -> Value {
    let out = Command::new("/usr/bin/osascript").args(["-l", "JavaScript", "-e", ORACLE]).output().unwrap();
    serde_json::from_slice(&out.stdout).unwrap_or_else(|e| panic!("{e}: {}", String::from_utf8_lossy(&out.stderr)))
}

/// The helper inside this app, where [`kwnt::screen::Screen::system`] looks for it.
fn bundled_helper() -> std::path::PathBuf {
    std::env::current_exe().unwrap().with_file_name("cua-driver")
}

/// How many copies of it run now.
fn helpers_running() -> usize {
    let out = Command::new("/usr/bin/pgrep").args(["-f", bundled_helper().to_str().unwrap()]).output().unwrap();
    String::from_utf8_lossy(&out.stdout).lines().count()
}

/// The text between `a` and `b` in `s`.
fn between<'a>(s: &'a str, a: &str, b: char) -> Option<&'a str> {
    let rest = &s[s.find(a)? + a.len()..];
    Some(rest.split(b).next().unwrap_or(rest))
}

/// What a bot reads in a window: kwant's answer, and a control's token as the tool's description
/// says to build it.
struct Look(String);

impl Look {
    fn token(&self, role: &str) -> String {
        let snapshot: String = between(&self.0, "snapshot_id=", ' ').unwrap_or_else(|| panic!("no snapshot_id: {}", self.0)).split_whitespace().take(1).collect();
        let row = self.0.lines().find(|l| l.contains(&format!("] {role}"))).unwrap_or_else(|| panic!("no {role}: {}", self.0));
        format!("{snapshot}:{}", between(row, "[", ']').unwrap())
    }
}

struct Mac {
    env: Env,
    /// The pointer when the test began.
    mouse: Value,
}

struct Turn {
    id: String,
    token: String,
}

impl Mac {
    /// kwant as it starts in the app, with screen control and bot `b`'s switch on and approvals off.
    async fn new() -> Self {
        let env = setup_with(|_| ()).await;
        env.state.db.set_setting(kwnt::sandbox::computer::SETTING_KEY, "local").await.unwrap();
        env.state.db.set_screen_bot(&env.b, true).await.unwrap();
        env.state.db.set_kwant_approvals(&env.b, "off").await.unwrap();
        env.state.approval_wait_ms.store(60_000, Ordering::Relaxed);
        let now = screen_now();
        println!("the screen at the start: {now}");
        assert_eq!(now["textedit"], 1, "{now}");
        Self { env, mouse: now["mouse"].clone() }
    }

    /// `POST /api/screen {enabled: true}`, as the switch in Settings sends it.
    async fn switch_on(&self) -> Value {
        let (s, v) = call(&self.env.app, "POST", "/api/screen", Some(json!({"enabled": true}))).await;
        println!("screen control: {v}");
        // `os` names the computer only where screen control can't run
        assert_eq!((s, &v["available"], &v["enabled"], &v["os"]), (StatusCode::OK, &json!(true), &json!(true), &Value::Null), "{v}");
        assert_eq!(v["helper"]["state"], "ready", "the app's own copy is there: {v}");
        assert_eq!(self.env.state.screen.helper.path(), Some(bundled_helper()));
        assert!(!self.env.state.screen.helper.install_dir().exists(), "nothing is downloaded");
        v
    }

    async fn turn(&self) -> Turn {
        let kwant = self.env.state.db.get_kwant(&self.env.b).await.unwrap().unwrap();
        let scope = SelfScope {
            kwant_id: kwant.id.clone(),
            kwant_name: kwant.name.clone(),
            origin: Some(TurnOrigin { direct_kwant_id: Some(kwant.id.clone()), ..Default::default() }),
            ..Default::default()
        };
        let id = uuid::Uuid::new_v4().to_string();
        let (_, token) =
            mcp_runtime::prepare_turn_with_opts(&self.env.state, &kwant, Some(id.clone()), None, Some(scope), TurnApprovalOpts::default()).await.unwrap();
        Turn { id, token }
    }

    async fn rpc(&self, t: &Turn, method: &str, params: Value) -> Value {
        let auth = format!("Bearer {}", t.token);
        let body = json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params});
        let (s, v) = call_with(&self.env.app, "POST", "/api/mcp/screen", Some(body), &[("authorization", &auth)]).await;
        assert_eq!(s, StatusCode::OK, "{v}");
        v
    }

    /// A tool call: its text, and whether it failed.
    async fn tool(&self, t: &Turn, name: &str, args: Value) -> (String, bool) {
        let v = self.rpc(t, "tools/call", json!({"name": name, "arguments": args})).await;
        let (text, failed) = (v["result"]["content"][0]["text"].as_str().unwrap_or_default().to_string(), v["result"]["isError"] == true);
        println!("\n> {name} {args}\n< failed={failed} {}", text.chars().take(1500).collect::<String>());
        (text, failed)
    }

    async fn cards(&self) -> Vec<Approval> {
        self.env.state.db.list_approvals(&SpaceId::default_space(), Some("pending"), None).await.unwrap()
    }

    /// Makes the call, answers its card, and returns the `screen` object the person saw and the
    /// call's answer.
    async fn asked(&self, t: &Turn, name: &str, args: Value, decision: &str) -> (Value, (String, bool)) {
        let answer = async {
            wait_for("the card", || async { !self.cards().await.is_empty() }).await;
            let (_, shown) = call(&self.env.app, "GET", "/api/approvals?status=pending", None).await;
            println!("card: {}", shown[0]["details"]["screen"]);
            let uri = format!("/api/approvals/{}/resolve", shown[0]["id"].as_str().unwrap());
            let (s, v) = call(&self.env.app, "POST", &uri, Some(json!({"decision": decision}))).await;
            assert_eq!(s, StatusCode::OK, "{v}");
            shown[0]["details"]["screen"].clone()
        };
        let (result, card) = tokio::join!(self.tool(t, name, args), answer);
        if decision == "deny" {
            assert!(result.1, "a no runs nothing: {}", result.0);
            // As if the person wrote again: a no covers the app until then
            self.env.state.broker.declined.clear(&self.env.b, &format!("turn:{}", t.id));
        }
        (card, result)
    }

    /// The windows of `args`' app that are on the screen, as a bot reads them: `(pid, window_id)`.
    async fn windows(&self, t: &Turn, args: Value) -> Vec<(i64, i64)> {
        let (text, failed) = self.tool(t, "list_windows", args).await;
        assert!(!failed, "{text}");
        let of = |l: &str| Some((between(l, "(pid ", ')')?.parse().ok()?, between(l, "[window_id: ", ']')?.parse().ok()?));
        text.lines().filter(|l| !l.contains("[off-screen]")).filter_map(of).collect()
    }

    async fn look(&self, t: &Turn, (pid, window_id): (i64, i64)) -> Look {
        let (text, failed) = self.tool(t, "get_window_state", json!({"pid": pid, "window_id": window_id})).await;
        assert!(!failed, "{text}");
        Look(text)
    }

    /// `n` TextEdit windows, and the person's pointer and the app in front are as they were.
    async fn undisturbed(&self, n: u64) {
        wait_for(&format!("{n} TextEdit windows"), || async { screen_now()["textedit"] == n }).await;
        tokio::time::sleep(Duration::from_secs(1)).await;
        let now = screen_now();
        println!("the screen: {now}");
        assert_eq!((&now["textedit"], &now["mouse"]), (&json!(n), &self.mouse), "{now}");
        assert_ne!(now["front"], "com.apple.TextEdit", "it stays in the background");
    }
}

#[tokio::test]
#[ignore = "needs a Mac, the real helper and an app macOS has granted nothing: scripts/screen_mac_ci.sh"]
async fn without_the_persons_permission_nothing_happens() {
    let mac = Mac::new().await;
    let v = mac.switch_on().await;
    assert_eq!(v["permissions"], json!({"accessibility": "missing", "screen_recording": "missing"}), "{v}");

    let t = mac.turn().await;
    let (pid, window_id) = mac.windows(&t, json!({"app": "TextEdit"})).await[0];
    // kwant can't read the window, so it can't rule out a password field: it asks, and says so
    let (card, (text, failed)) = mac.asked(&t, "type_text", json!({"pid": pid, "window_id": window_id, "text": UNGRANTED}), "allow_once").await;
    assert_eq!((&card["app"], &card["always_ask"], &card["can_always_allow"]), (&json!("TextEdit"), &json!("unknown_field"), &json!(false)), "{card}");
    assert!(failed && text.starts_with("This step didn't work"), "the bot hears that it didn't happen: {text}");

    let (_, (text, failed)) = mac.asked(&t, "invoke_menu", json!({"pid": pid, "window_id": window_id, "path": ["File", "New"]}), "allow_once").await;
    assert!(failed, "{text}");
    mac.undisturbed(1).await;
    mcp_runtime::finish_turn(&mac.env.state, &t.token).await;
    wait_for("the helper to end with the turn", || async { helpers_running() == 0 }).await;
}

#[tokio::test]
#[ignore = "needs a Mac, the real helper and an app with both permissions: scripts/screen_mac_ci.sh"]
async fn with_both_permissions_a_bot_works_in_textedit_and_stop_ends_it() {
    let mac = Mac::new().await;
    let v = mac.switch_on().await;
    assert_eq!(v["permissions"], json!({"accessibility": "granted", "screen_recording": "granted"}), "{v}");
    wait_for("the helper to end after the check", || async { helpers_running() == 0 }).await;

    // Every tool kwant offers is one this helper has, and nothing else is offered
    let t = mac.turn().await;
    let v = mac.rpc(&t, "tools/list", json!({})).await;
    let mut tools: Vec<&str> = v["result"]["tools"].as_array().unwrap_or_else(|| panic!("{v}")).iter().filter_map(|t| t["name"].as_str()).collect();
    let mut ours: Vec<&str> = LOOK.iter().chain(ACT).copied().collect();
    tools.sort_unstable();
    ours.sort_unstable();
    assert_eq!(tools, ours);

    // It reads the window: a picture and its controls
    let first = mac.windows(&t, json!({"app": "TextEdit"})).await[0];
    let seen = mac.look(&t, first).await;
    assert!(seen.0.to_lowercase().contains("image"), "a picture of the window: {}", seen.0);
    assert!(!seen.0.contains(UNGRANTED), "what was typed without permission never arrived: {}", seen.0);

    // It types after the person's yes
    let line = "kwant was here";
    let (card, (text, failed)) = mac.asked(&t, "type_text", json!({"element_token": seen.token("AXTextArea"), "text": line}), "allow_once").await;
    assert_eq!(
        (&card["app"], &card["bundle_id"], &card["action"], &card["text"], &card["window_title"], &card["always_ask"], &card["can_always_allow"]),
        (&json!("TextEdit"), &json!("com.apple.TextEdit"), &json!("type"), &json!(line), &json!("Untitled"), &Value::Null, &json!(true)),
        "{card}"
    );
    assert_eq!((text.as_str(), failed), ("Typed.", false));
    let seen = mac.look(&t, first).await;
    assert!(seen.0.contains(line), "{}", seen.0);
    mac.undisturbed(1).await;

    // Without a field kwant reads the app's windows itself: no password field here, so this is an
    // ordinary card, and that reading leaves the bot's own tokens good
    let (card, _) = mac.asked(&t, "type_text", json!({"pid": first.0, "window_id": first.1, "text": "no"}), "deny").await;
    assert_eq!((&card["always_ask"], &card["can_always_allow"]), (&Value::Null, &json!(true)), "{card}");
    let other = "and set this";
    let (_, (text, failed)) = mac.asked(&t, "set_value", json!({"element_token": seen.token("AXTextArea"), "value": other}), "allow_once").await;
    assert_eq!((text.as_str(), failed), ("The value is set.", false));
    let seen = mac.look(&t, first).await;
    assert!(seen.0.contains(other) && !seen.0.contains(line), "{}", seen.0);

    // "Always allow in TextEdit": one card, then none
    let new = json!({"pid": first.0, "window_id": first.1, "path": ["File", "New"]});
    let (card, (text, failed)) = mac.asked(&t, "invoke_menu", new.clone(), "always_allow").await;
    assert_eq!((&card["action"], &card["text"]), (&json!("menu"), &json!("File › New")), "{card}");
    assert!(!failed, "{text}");
    mac.undisturbed(2).await;
    let (text, failed) = mac.tool(&t, "invoke_menu", new.clone()).await;
    assert!(!failed && mac.cards().await.is_empty(), "{text}");
    mac.undisturbed(3).await;

    // Stop: the helper is gone, this turn is done with the screen, and the next one asks again
    assert_eq!(helpers_running(), 1, "one helper for the whole turn");
    let (s, v) = call(&mac.env.app, "POST", "/api/screen/stop", Some(json!({"agent_id": mac.env.b}))).await;
    assert_eq!((s, &v["stopped"], &v["cleared_grants"]), (StatusCode::OK, &json!(true), &json!(["TextEdit"])), "{v}");
    wait_for("the helper to end", || async { helpers_running() == 0 }).await;
    let (text, failed) = mac.tool(&t, "invoke_menu", new.clone()).await;
    assert!(failed && text.contains("stopped"), "{text}");
    let next = mac.turn().await;
    mac.asked(&next, "invoke_menu", new, "deny").await;
    mac.undisturbed(3).await;

    // A real password field: it always asks, and the card has only the length. Last, because this
    // dialog comes to the front by itself.
    let mut dialog = Command::new("/usr/bin/osascript")
        .args(["-e", "display dialog \"Password for the test\" default answer \"\" with hidden answer giving up after 60"])
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    let pid = i64::from(dialog.id());
    let mut open = Vec::new();
    for _ in 0..20 {
        open = mac.windows(&next, json!({"pid": pid})).await;
        if !open.is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
    assert!(!open.is_empty(), "the dialog opened");
    let (card, _) = mac.asked(&next, "type_text", json!({"pid": pid, "window_id": open[0].1, "text": "hunter2"}), "deny").await;
    let _ = dialog.kill();
    let _ = dialog.wait();
    assert_eq!((&card["always_ask"], &card["secret_len"], &card["can_always_allow"]), (&json!("password_field"), &json!(7), &json!(false)), "{card}");
    assert!(!card.to_string().contains("hunter2"), "{card}");

    mcp_runtime::finish_turn(&mac.env.state, &next.token).await;
    wait_for("the helper to end with the turn", || async { helpers_running() == 0 }).await;
}
