//! screen-control S3b: a bot's screen tools. They exist only while the person's switches are on;
//! an act asks even with approvals off; "Always allow in <App>" covers that app for that bot until
//! Stop; password fields, System Settings, terminals, Keychain Access and password managers always
//! ask; kwant itself is never acted in; what the person answered about is what runs; Stop ends it
//! all at once. A production step's "Always allow" never covers the screen, whatever a window is
//! called. The helper here is a local fake that writes down every act it is asked for.
#![cfg(unix)]
mod common;

use std::collections::HashSet;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;

use axum::http::StatusCode;
use common::*;
use kwnt::db::models::{Approval, NewMessage};
use kwnt::db::spaces::SpaceId;
use kwnt::drivers::events::RuntimeEvent;
use kwnt::mcp::{risk_key::RiskKey, screen_floor::Target, McpTurnContext, ToolApprovalRequest};
use kwnt::screen::{helper::Helper, Screen};
use kwnt::server::continuity::{SelfScope, TurnOrigin};
use kwnt::server::dev::floor;
use kwnt::server::lost_turns::{self, Lost};
use kwnt::server::mcp_runtime::{self, TurnApprovalOpts};
use kwnt::server::routes::STALL_SETTING;
use kwnt::server::work_ahead;
use serde_json::{json, Value};
use tokio::sync::{broadcast, oneshot};

const HELPER: &str = r##"#!/usr/bin/env python3
import json, os, sys, time
here = os.path.dirname(os.path.abspath(__file__))
with open(os.path.join(here, "helpers.log"), "a") as f:
    f.write("%d\n" % os.getpid())
def world():
    with open(os.path.join(here, "world.json")) as f:
        return json.load(f)
def tool(name, props, required=()):
    return {"name": name, "description": "the helper's own words", "inputSchema": {"type": "object", "properties": {p: {} for p in props}, "required": list(required)}}
TOOLS = [
    tool("list_apps", []), tool("list_windows", ["pid"]),
    tool("get_window_state", ["pid", "window_id", "query", "session", "tree_format"], ["pid", "window_id"]),
    tool("click", ["pid", "window_id", "element_token", "x", "y", "modifier", "delivery_mode"]),
    tool("type_text", ["pid", "window_id", "element_token", "text"], ["text"]),
    tool("set_value", ["pid", "window_id", "element_token", "value"], ["value"]),
    tool("press_key", ["pid", "window_id", "element_token", "key", "modifiers"], ["key"]),
    tool("hotkey", ["pid", "window_id", "keys"], ["keys"]),
    tool("launch_app", ["bundle_id", "name", "urls"]),
    tool("run_script", ["script"]), tool("kill_app", ["pid"]), tool("set_config", ["key"]),
]
def call(name, a):
    w = world()
    if name == "list_apps":
        return {"apps": w["apps"]}
    if name == "list_windows":
        return {"windows": [x for x in w["windows"] if x["pid"] == a.get("pid", x["pid"])]}
    if name == "get_window_state":
        return {"window_id": a["window_id"], "elements": w["elements"].get(str(a["window_id"]), []), "truncated": w.get("truncated", False)}
    # kwant asks this by itself the first time a page reads /api/screen: a look, not an act
    if name == "check_permissions":
        return {}
    with open(os.path.join(here, "acts.log"), "a") as f:
        f.write(json.dumps({"tool": name, "args": a}) + "\n")
    time.sleep(w.get("slow", 0))
    return {"effect": w.get("effect", "confirmed")}
for line in sys.stdin:
    m = json.loads(line)
    if "id" not in m:
        continue
    if m["method"] == "initialize":
        r = {"protocolVersion": "2025-06-18", "capabilities": {"tools": {}}, "serverInfo": {"name": "fake", "version": "1"}}
    elif m["method"] == "tools/list":
        r = {"tools": TOOLS}
    elif m["method"] == "tools/call":
        s = call(m["params"]["name"], m["params"].get("arguments") or {})
        r = {"content": [{"type": "text", "text": "helper did " + json.dumps(m["params"])}], "structuredContent": s}
    else:
        r = {}
    print(json.dumps({"jsonrpc": "2.0", "id": m["id"], "result": r}), flush=True)
"##;

fn world() -> Value {
    let win = |id: i64, pid: i64, app: &str, title: &str| json!({"window_id": id, "pid": pid, "app_name": app, "title": title, "layer": 0});
    let el = |token: &str, role: &str, subrole: Option<&str>, label: &str| json!({"element_token": token, "role": role, "subrole": subrole, "label": label});
    json!({
        "apps": [
            {"pid": 11, "name": "TextEdit", "bundle_id": "com.apple.TextEdit"},
            {"pid": 22, "name": "Safari", "bundle_id": "com.apple.Safari"},
            {"pid": 33, "name": "Terminal", "bundle_id": "com.apple.Terminal"},
            {"pid": 44, "name": "kwant", "bundle_id": "si.kwant.mac"},
            {"pid": 0, "name": "Notes", "bundle_id": "com.apple.Notes"},
        ],
        "windows": [
            win(1, 11, "TextEdit", "Letter"), win(2, 22, "Safari", "Sign in"), win(3, 33, "Terminal", "zsh"),
            win(4, 44, "kwant", "kwant"), win(5, 22, "Safari", "(2) kwant: your team of AI bots"), win(6, 66, "Ghost", "Ghost"),
        ],
        "elements": {
            "1": [el("s1:1", "AXButton", None, "Save"), el("s1:2", "AXTextArea", None, "Text")],
            "2": [el("s2:1", "AXTextField", Some("AXSecureTextField"), "Password"), el("s2:2", "AXButton", None, "Pay $20")],
        },
    })
}

struct Mac {
    env: Env,
    dir: tempfile::TempDir,
}

struct Turn {
    id: String,
    ctx: McpTurnContext,
    token: String,
}

impl Mac {
    /// A fake Mac with the helper there, screen control on, and bot `b`'s switch on.
    async fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let bin = dir.path().join("cua-driver");
        std::fs::write(&bin, HELPER).unwrap();
        std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
        let mac_bin = bin.clone();
        let env = setup_with(move |state| {
            let root = state.config.data_dir.join("screen");
            let helper = Helper::new(root, "http://127.0.0.1:9/none".into(), "00", Some(mac_bin));
            state.screen = Arc::new(Screen::new(helper).on_os("macos"));
        })
        .await;
        env.state.db.set_setting(kwnt::sandbox::computer::SETTING_KEY, "local").await.unwrap();
        env.state.db.set_setting(kwnt::screen::SETTING_KEY, "true").await.unwrap();
        env.state.db.set_screen_bot(&env.b, true).await.unwrap();
        env.state.db.set_kwant_approvals(&env.b, "off").await.unwrap();
        env.state.approval_wait_ms.store(60_000, Ordering::Relaxed);
        let mac = Self { env, dir };
        mac.set(&world());
        mac
    }

    fn set(&self, world: &Value) {
        // Whole or not at all: the helper reads it at any time
        let tmp = self.dir.path().join("world.tmp");
        std::fs::write(&tmp, world.to_string()).unwrap();
        std::fs::rename(&tmp, self.dir.path().join("world.json")).unwrap();
    }

    fn acts(&self) -> Vec<Value> {
        let log: PathBuf = self.dir.path().join("acts.log");
        std::fs::read_to_string(log).unwrap_or_default().lines().map(|l| serde_json::from_str(l).unwrap()).collect()
    }

    async fn turn_with(&self, bot: &str, opts: TurnApprovalOpts) -> Turn {
        let kwant = self.env.state.db.get_kwant(bot).await.unwrap().unwrap();
        let scope = SelfScope {
            kwant_id: kwant.id.clone(),
            kwant_name: kwant.name.clone(),
            origin: Some(TurnOrigin { direct_kwant_id: Some(kwant.id.clone()), ..Default::default() }),
            ..Default::default()
        };
        let id = uuid::Uuid::new_v4().to_string();
        let (ctx, token) = mcp_runtime::prepare_turn_with_opts(&self.env.state, &kwant, Some(id.clone()), None, Some(scope), opts).await.unwrap();
        Turn { id, ctx, token }
    }

    async fn turn(&self) -> Turn {
        self.turn_with(&self.env.b, TurnApprovalOpts::default()).await
    }

    async fn rpc(&self, token: &str, method: &str, params: Value) -> (StatusCode, Value) {
        let auth = format!("Bearer {token}");
        let body = json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params});
        call_with(&self.env.app, "POST", "/api/mcp/screen", Some(body), &[("authorization", &auth)]).await
    }

    /// A tool call: its text, and whether it failed.
    async fn tool(&self, token: &str, name: &str, args: Value) -> (String, bool) {
        let (s, v) = self.rpc(token, "tools/call", json!({"name": name, "arguments": args})).await;
        assert_eq!(s, StatusCode::OK, "{v}");
        (v["result"]["content"][0]["text"].as_str().unwrap_or_default().to_string(), v["result"]["isError"] == true)
    }

    async fn cards(&self) -> Vec<Approval> {
        self.env.state.db.list_approvals(&SpaceId::default_space(), Some("pending"), None).await.unwrap()
    }

    async fn answer(&self, card: &Approval, decision: &str) {
        let uri = format!("/api/approvals/{}/resolve", card.id);
        let (s, v) = call(&self.env.app, "POST", &uri, Some(json!({"decision": decision}))).await;
        assert_eq!(s, StatusCode::OK, "{v}");
    }

    /// What a page shows of the cards that wait.
    async fn page(&self, uri: &str) -> Value {
        let (s, v) = call(&self.env.app, "GET", uri, None).await;
        assert_eq!(s, StatusCode::OK, "{v}");
        v
    }

    /// Every file kwant keeps (its database with the write-ahead log, its workspace) that holds
    /// `text`.
    fn files_with(&self, text: &str) -> Vec<PathBuf> {
        let (mut dirs, mut found) = (vec![self.env.state.config.data_dir.clone()], Vec::new());
        while let Some(dir) = dirs.pop() {
            for entry in std::fs::read_dir(dir).unwrap().flatten() {
                let (path, kind) = (entry.path(), entry.file_type().unwrap());
                if kind.is_dir() {
                    dirs.push(path);
                } else if kind.is_file() && std::fs::read(&path).unwrap_or_default().windows(text.len()).any(|w| w == text.as_bytes()) {
                    found.push(path);
                }
            }
        }
        found
    }

    /// Makes the call, waits for its card, runs `then`, answers, and returns the `screen` object
    /// the person saw, the card's whole record, and the call's answer.
    async fn asked(&self, token: &str, name: &str, args: Value, decision: &str, then: impl FnOnce()) -> (Value, String, (String, bool)) {
        let answer = async {
            wait_for("the card", || async { !self.cards().await.is_empty() }).await;
            let card = self.cards().await.remove(0);
            let shown = self.page("/api/approvals?status=pending").await;
            assert_eq!(shown[0]["id"], card.id.as_str(), "{shown}");
            then();
            self.answer(&card, decision).await;
            (shown[0]["details"]["screen"].clone(), card.parameters)
        };
        let (result, (screen, record)) = tokio::join!(self.tool(token, name, args), answer);
        (screen, record, result)
    }

    /// The sessions `GET /api/screen` lists.
    async fn sessions(&self) -> Value {
        self.page("/api/screen").await["sessions"].clone()
    }

    /// The bot reads a window, so its element tokens are known.
    async fn look(&self, token: &str, pid: i64, window_id: i64) {
        let (text, failed) = self.tool(token, "get_window_state", json!({"pid": pid, "window_id": window_id})).await;
        assert!(!failed, "{text}");
    }
}

fn has_screen(t: &Turn) -> bool {
    t.ctx.servers.iter().any(|s| s.name == "kwnt_screen")
}

#[tokio::test]
async fn the_tools_are_there_only_while_both_switches_are_on() {
    let mac = Mac::new().await;
    let t = mac.turn().await;
    assert!(has_screen(&t));
    let (_, v) = mac.rpc(&t.token, "tools/list", json!({})).await;
    let tools = v["result"]["tools"].as_array().unwrap_or_else(|| panic!("{v}")).clone();
    let mut names: Vec<&str> = tools.iter().map(|t| t["name"].as_str().unwrap()).collect();
    names.sort();
    assert_eq!(names, vec!["click", "get_window_state", "hotkey", "launch_app", "list_apps", "list_windows", "press_key", "set_value", "type_text"], "nothing kwant doesn't list");
    let click = tools.iter().find(|t| t["name"] == "click").unwrap();
    let props = &click["inputSchema"]["properties"];
    assert!(props.get("element_token").is_some() && props.get("modifier").is_none() && props.get("delivery_mode").is_none(), "{click}");
    assert_eq!(click["inputSchema"]["additionalProperties"], false);
    assert!(!click["description"].as_str().unwrap().contains("the helper's own words"));

    // A tool it has and kwant doesn't offer, and an argument kwant doesn't take
    for (tool, args) in [("run_script", json!({"script": "x"})), ("kill_app", json!({"pid": 11})), ("click", json!({"pid": 11, "delivery_mode": "foreground"}))] {
        let (text, failed) = mac.tool(&t.token, tool, args).await;
        assert!(failed, "{tool}: {text}");
    }
    assert!(mac.acts().is_empty());

    // Only the turn's own token, and only while the turn lasts
    assert_eq!(mac.rpc("nope", "tools/list", json!({})).await.0, StatusCode::UNAUTHORIZED);
    mcp_runtime::finish_turn(&mac.env.state, &t.token).await;
    assert_eq!(mac.rpc(&t.token, "tools/list", json!({})).await.0, StatusCode::UNAUTHORIZED);

    // Another bot, and turns that can't ask or may not act
    assert!(!has_screen(&mac.turn_with(&mac.env.a, TurnApprovalOpts::default()).await), "its switch is off");
    for opts in [
        TurnApprovalOpts { every_call: true, ..Default::default() },
        TurnApprovalOpts { always_ask: true, strict_ask: true, ..Default::default() },
        TurnApprovalOpts { rehearse: Some(Default::default()), ..Default::default() },
    ] {
        assert!(!has_screen(&mac.turn_with(&mac.env.b, opts.clone()).await), "{opts:?}");
    }
    mac.env.state.db.set_setting(kwnt::screen::SETTING_KEY, "false").await.unwrap();
    assert!(!has_screen(&mac.turn().await), "kwant's switch is off");
}

#[tokio::test]
async fn acts_ask_with_approvals_off_and_always_allow_is_one_app_until_stop() {
    let mac = Mac::new().await;
    let mut events = mac.env.state.event_sender.subscribe();
    let t = mac.turn().await;
    // Approvals are off: a look runs without a card
    mac.look(&t.token, 11, 1).await;
    assert!(mac.cards().await.is_empty());

    let save = json!({"element_token": "s1:1"});
    let (card, _, (text, failed)) = mac.asked(&t.token, "click", save.clone(), "deny", || ()).await;
    assert!(failed, "{text}");
    assert!(mac.acts().is_empty(), "a no runs nothing");
    assert_eq!(
        (&card["app"], &card["action"], &card["target_label"], &card["window_title"], &card["can_always_allow"], &card["always_ask"]),
        (&json!("TextEdit"), &json!("click"), &json!("Save"), &json!("Letter"), &json!(true), &Value::Null),
        "{card}"
    );
    // That no covers the app until the person writes again
    let (text, failed) = mac.tool(&t.token, "click", save.clone()).await;
    assert!(failed && mac.cards().await.is_empty() && mac.acts().is_empty(), "{text}");
    mac.env.state.broker.declined.clear(&mac.env.b, &format!("turn:{}", t.id));

    let (_, _, (text, failed)) = mac.asked(&t.token, "click", save.clone(), "always_allow", || ()).await;
    assert!(!failed, "{text}");
    assert_eq!(mac.acts().len(), 1);
    assert_eq!(mac.acts()[0]["args"], save, "what ran is what was asked");
    let (text, failed) = mac.tool(&t.token, "click", save.clone()).await;
    assert!(!failed, "no second card in TextEdit: {text}");
    assert_eq!(mac.acts().len(), 2);

    // Another app asks; so does TextEdit again in another app's name
    let (card, _, _) = mac.asked(&t.token, "launch_app", json!({"name": "Notes"}), "allow_once", || ()).await;
    assert_eq!((&card["app"], &card["bundle_id"]), (&json!("Notes"), &json!("com.apple.Notes")));
    assert_eq!(mac.acts()[2]["args"], json!({"bundle_id": "com.apple.Notes"}));
    // Opening something in the allowed app is its own question
    let open = json!({"name": "TextEdit", "urls": ["file:///etc/hosts"]});
    let (card, _, _) = mac.asked(&t.token, "launch_app", open, "deny", || ()).await;
    assert_eq!((&card["can_always_allow"], &card["urls"]), (&json!(false), &json!(["file:///etc/hosts"])));
    mac.env.state.broker.declined.clear(&mac.env.b, &format!("turn:{}", t.id));

    // Stop forgets it, and this turn is done with the screen
    let (s, v) = call(&mac.env.app, "POST", "/api/screen/stop", Some(json!({"agent_id": mac.env.b}))).await;
    assert_eq!((s, &v["stopped"], &v["cleared_grants"]), (StatusCode::OK, &json!(true), &json!(["TextEdit"])));
    let (text, failed) = mac.tool(&t.token, "click", save.clone()).await;
    assert!(failed && text.contains("stopped"), "{text}");
    let next = mac.turn().await;
    mac.look(&next.token, 11, 1).await;
    let (card, _, _) = mac.asked(&next.token, "click", save, "deny", || ()).await;
    assert_eq!(card["app"], "TextEdit", "it asks again after Stop");

    let (mut used, mut ended) = (Vec::new(), Vec::new());
    while let Ok(e) = events.try_recv() {
        match e {
            RuntimeEvent::ScreenSession { agent_id, apps, actions, .. } if agent_id == mac.env.b => used.push((apps, actions)),
            RuntimeEvent::ScreenSessionEnded { reason, cleared_grants, .. } => ended.push((reason, cleared_grants)),
            _ => {}
        }
    }
    assert!(used.iter().any(|(apps, n)| apps == &["TextEdit", "Notes"] && *n == 3), "{used:?}");
    assert_eq!(ended, vec![("stopped".to_string(), vec!["TextEdit".to_string()])]);
}

#[tokio::test]
async fn a_password_field_always_asks_and_its_text_is_never_kept() {
    let mac = Mac::new().await;
    let t = mac.turn().await;
    mac.look(&t.token, 22, 2).await;
    // kwant's page is open in another Safari window: keys with no field named could land there
    let (text, failed) = mac.tool(&t.token, "type_text", json!({"pid": 22, "text": "hunter2hunter"})).await;
    assert!(failed && text.contains("kwant itself"), "{text}");
    let mut w = world();
    w["windows"].as_array_mut().unwrap().retain(|x| x["window_id"] != 5);
    mac.set(&w);
    for args in [json!({"element_token": "s2:1", "text": "hunter2hunter"}), json!({"pid": 22, "text": "hunter2hunter"})] {
        let before = mac.acts().len();
        let (card, record, (text, failed)) = mac.asked(&t.token, "type_text", args.clone(), "always_allow", || ()).await;
        assert!(!failed, "{text}");
        assert_eq!((&card["always_ask"], &card["can_always_allow"], &card["secret_len"]), (&json!("password_field"), &json!(false), &json!(13)), "{card}");
        assert!(card.get("text").is_none() && !record.contains("hunter2"), "{record}");
        assert_eq!(mac.acts().len(), before + 1);
        assert_eq!(mac.acts()[before]["args"]["text"], "hunter2hunter");
    }
    assert!(mac.env.state.screen_turns.grants.bots().is_empty(), "nothing was always allowed");
}

#[tokio::test]
async fn what_is_typed_is_on_the_waiting_card_and_nowhere_else() {
    const TYPED: &str = "plum-marker-cake";
    let mac = Mac::new().await;
    let mut events = mac.env.state.event_sender.subscribe();
    let t = mac.turn().await;
    mac.look(&t.token, 11, 1).await;
    let calls = [
        ("type_text", json!({"pid": 11, "text": TYPED})),
        ("set_value", json!({"element_token": "s1:2", "value": TYPED})),
        ("press_key", json!({"pid": 11, "key": TYPED})),
        ("hotkey", json!({"pid": 11, "keys": ["cmd", TYPED]})),
    ];
    for (n, (tool, args)) in calls.iter().enumerate() {
        let person = async {
            wait_for("the card", || async { !mac.cards().await.is_empty() }).await;
            let card = mac.cards().await.remove(0);
            // The person sees what they allow, on every page that shows the card
            for uri in ["/api/approvals?status=pending", "/api/away"] {
                let page = mac.page(uri).await.to_string();
                assert!(page.contains(TYPED), "{tool} {uri}: {page}");
            }
            assert!(!card.parameters.contains(TYPED) && card.parameters.contains("text_len"), "{tool}: {}", card.parameters);
            mac.answer(&card, "allow_once").await;
            let arguments = serde_json::from_str::<Value>(&card.parameters).unwrap()["arguments"].clone();
            let name = format!("mcp__kwnt_screen__{tool}");
            for prompt in [mcp_runtime::late_approval_prompt(&name, &arguments), mcp_runtime::expired_retry_prompt(&name, &arguments)] {
                assert!(prompt.contains("fresh card") && !prompt.contains(TYPED), "{prompt}");
            }
        };
        let ((text, failed), ()) = tokio::join!(mac.tool(&t.token, tool, args.clone()), person);
        assert!(!failed && !text.contains(TYPED), "{tool}: the helper's echo stays out of the answer: {text}");
        assert!(mac.acts().len() == n + 1 && mac.acts()[n]["args"].to_string().contains(TYPED), "{tool}: what was allowed is what ran");
        // The engine's record of the call, as the drivers write it down for the saved reply
        t.ctx.record(json!({"id": "1", "name": format!("mcp__kwnt_screen__{tool}"), "arguments": args, "status": "completed"}));
    }
    let records = json!(t.ctx.take_records()).to_string();
    assert!(records.contains("type_text") && !records.contains(TYPED), "{records}");

    // In an app that is always allowed there is no card, only a record of the call
    assert!(mac.env.state.screen_turns.grants.allow_in_app(
        &mac.env.b,
        &kwnt::mcp::screen_floor::Target { bundle_id: Some("com.apple.TextEdit".into()), app_name: Some("TextEdit".into()), ..Default::default() }
    ));
    let before = mac.env.state.db.list_approvals(&SpaceId::default_space(), None, None).await.unwrap().len();
    let (text, failed) = mac.tool(&t.token, "type_text", calls[0].1.clone()).await;
    assert!(!failed && !text.contains(TYPED), "{text}");
    let kept = mac.env.state.db.list_approvals(&SpaceId::default_space(), None, None).await.unwrap();
    assert!(kept.len() == before + 1 && kept.iter().all(|a| !a.parameters.contains(TYPED)), "{kept:?}");

    // A card number still asks there; its card says why, its record doesn't say the number
    let number = "4242 4242 4242 4242";
    let (card, record, (text, failed)) = mac.asked(&t.token, "type_text", json!({"pid": 11, "text": number}), "allow_once", || ()).await;
    assert!(!failed && !text.contains("4242"), "{text}");
    assert_eq!(card["text"], number);
    assert!(record.contains("payment_reason") && !record.contains("4242"), "{record}");

    for uri in ["/api/approvals", "/api/away"] {
        let page = mac.page(uri).await.to_string();
        assert!(!page.contains(TYPED) && !page.contains(number), "{uri} after the answer: {page}");
    }
    assert_eq!((mac.files_with(TYPED), mac.files_with(number)), (Vec::new(), Vec::new()), "nothing kwant keeps has it");
    assert!(!mac.files_with("text_len").is_empty(), "the search does read the database");
    let mut cards = 0;
    while let Ok(e) = events.try_recv() {
        let e = match e {
            RuntimeEvent::Scoped { event, .. } => *event,
            e => e,
        };
        let wire = serde_json::to_string(&e).unwrap();
        if matches!(e, RuntimeEvent::ApprovalRequired { .. }) {
            cards += 1;
        } else {
            assert!(!wire.contains(TYPED) && !wire.contains(number), "{wire}");
        }
    }
    assert_eq!(cards, calls.len() + 1);
}

#[tokio::test]
async fn a_button_with_the_same_name_in_another_window_is_not_what_was_allowed() {
    let mac = Mac::new().await;
    let t = mac.turn().await;
    let ok = |token: &str| json!({"element_token": token, "role": "AXButton", "label": "OK"});
    let win = |id: i64, title: &str, z: i64| json!({"window_id": id, "pid": 11, "app_name": "TextEdit", "title": title, "layer": 0, "z_index": z});
    let two = |letter: &str, letter_z: i64, other_z: i64| {
        let mut w = world();
        w["windows"] = json!([win(1, letter, letter_z), win(7, "Delete everything?", other_z)]);
        w["elements"] = json!({"1": [ok("s1:1")], "7": [ok("s7:1")]});
        w
    };
    let start = two("Save the letter?", 2, 1);
    mac.set(&start);
    mac.look(&t.token, 11, 1).await;
    mac.look(&t.token, 11, 7).await;
    let letter = json!({"element_token": "s1:1"});
    let enter = json!({"pid": 11, "key": "return"});
    // The same app, the same role and the same "OK" every time; only the window tells them apart
    for (tool, args, then) in [
        // Its window asks something else by now
        ("click", &letter, two("Delete everything?", 2, 1)),
        // A key with no window named lands in the front one, and that is the other window now
        ("press_key", &enter, two("Save the letter?", 1, 2)),
        ("press_key", &enter, two("Delete everything?", 2, 1)),
    ] {
        mac.set(&start);
        let (_, _, (text, failed)) = mac.asked(&t.token, tool, args.clone(), "allow_once", || mac.set(&then)).await;
        assert!(failed && text.contains("changed"), "{tool}: {text}");
        assert!(mac.acts().is_empty(), "{tool}: {:?}", mac.acts());
    }
    // Nothing changed: it runs, on the control that was asked about
    mac.set(&start);
    for (token, title) in [("s1:1", "Save the letter?"), ("s7:1", "Delete everything?")] {
        let (card, _, (text, failed)) = mac.asked(&t.token, "click", json!({"element_token": token}), "allow_once", || ()).await;
        assert!(!failed, "{text}");
        assert_eq!((&card["target_label"], &card["window_title"]), (&json!("OK"), &json!(title)), "the card says which window");
        assert_eq!(mac.acts().last().unwrap()["args"], json!({"element_token": token}));
    }
}

#[tokio::test]
async fn protected_unknown_and_unreadable_places_always_ask() {
    let mac = Mac::new().await;
    let t = mac.turn().await;
    let click = |pid: i64, window_id: i64| json!({"pid": pid, "window_id": window_id, "x": 5, "y": 5});
    for (args, word) in [(click(33, 3), "terminal"), (click(66, 6), "unknown_app")] {
        let (card, _, _) = mac.asked(&t.token, "click", args, "always_allow", || ()).await;
        assert_eq!((&card["always_ask"], &card["can_always_allow"]), (&json!(word), &json!(false)), "{card}");
    }
    for (name, word) in [("System Settings", "system_settings"), ("Keychain Access", "keychain"), ("1Password", "password_manager"), ("Nobody’s App", "unknown_app")] {
        let (card, _, _) = mac.asked(&t.token, "launch_app", json!({"name": name}), "always_allow", || ()).await;
        assert_eq!((&card["always_ask"], &card["can_always_allow"]), (&json!(word), &json!(false)), "{card}");
    }
    // Keys with no field named, in a window kwant couldn't read whole: the text is on the card
    let mut w = world();
    w["truncated"] = json!(true);
    mac.set(&w);
    let (card, _, _) = mac.asked(&t.token, "type_text", json!({"pid": 11, "text": "Dear"}), "always_allow", || ()).await;
    assert_eq!((&card["always_ask"], &card["text"], &card["can_always_allow"]), (&json!("unknown_field"), &json!("Dear"), &json!(false)), "{card}");
    assert!(mac.env.state.screen_turns.grants.bots().is_empty());
    // A button that pays asks even in an app that is always allowed, and stays once
    mac.set(&world());
    mac.look(&t.token, 22, 2).await;
    for _ in 0..2 {
        let (_, record, _) = mac.asked(&t.token, "click", json!({"element_token": "s2:2"}), "always_allow", || ()).await;
        assert!(record.contains("payment_reason"), "{record}");
    }
}

/// Dev mode on in the default space, a window and a button there named like SQL that deletes data,
/// and the "Always allow" the person may have given for that kind of step.
async fn dev_mode_and_a_window_named_like_sql(mac: &Mac) -> RiskKey {
    let space = mac.env.state.db.get_kwant(&mac.env.b).await.unwrap().unwrap().space_id;
    mac.env.state.db.put_dev_mode(&space, true, "demo-org/shop", "main", None, None).await.unwrap();
    let mut w = world();
    w["windows"][0]["title"] = json!(SQL_NAME);
    w["windows"].as_array_mut().unwrap().push(json!({"window_id": 7, "pid": 11, "app_name": "TextEdit", "title": "Letter", "layer": 0}));
    w["elements"]["7"] = json!([{"element_token": "s7:1", "role": "AXButton", "label": SQL_NAME}]);
    mac.set(&w);
    floor::grant_key(&json!({"space_id": space, "kind": "destructive"})).unwrap()
}

const SQL_NAME: &str = "DROP TABLE users";

/// Every way a name on the screen gets into a step: the window's title, a button's, an address.
async fn every_step_with_that_name_asks(mac: &Mac) {
    let t = mac.turn().await;
    mac.look(&t.token, 11, 1).await;
    mac.look(&t.token, 11, 7).await;
    for (tool, args) in [
        ("click", json!({"element_token": "s1:1"})),
        ("click", json!({"element_token": "s7:1"})),
        ("launch_app", json!({"name": "Safari", "urls": [format!("https://shop.example/?q={SQL_NAME}")]})),
    ] {
        let (_, record, (text, failed)) = mac.asked(&t.token, tool, args.clone(), "deny", || ()).await;
        assert!(failed && mac.acts().is_empty(), "{tool} {args}: {text}");
        let record: Value = serde_json::from_str(&record).unwrap();
        assert_eq!(record["prod_floor"]["kind"], "destructive", "the name reads as SQL: {record}");
        assert!(record.get("grant").is_none() && record.get("grant_team").is_none(), "{record}");
        assert_eq!(record["screen"]["can_always_allow"], false, "{record}");
        mac.env.state.broker.declined.clear(&mac.env.b, &format!("turn:{}", t.id));
    }
}

#[tokio::test]
async fn a_bots_always_allow_for_deleting_data_never_covers_the_screen() {
    let mac = Mac::new().await;
    let key = dev_mode_and_a_window_named_like_sql(&mac).await;
    let broker = &mac.env.state.broker;
    broker.allow_bot_wide(&mac.env.b, &key, "Bash").await;
    assert!(broker.is_allowed_bot_wide(&mac.env.b, &key).await);
    every_step_with_that_name_asks(&mac).await;
}

#[tokio::test]
async fn a_teams_always_allow_for_deleting_data_never_covers_the_screen() {
    let mac = Mac::new().await;
    let key = dev_mode_and_a_window_named_like_sql(&mac).await;
    let (a, b, broker) = (&mac.env.a, &mac.env.b, &mac.env.state.broker);
    let team = json!({"name": "shop", "lead_kwant_id": a, "member_kwants": [a, b]});
    let (s, v) = call(&mac.env.app, "POST", "/api/teams", Some(team)).await;
    assert!(s.is_success(), "{v}");
    let team = v["id"].as_str().or(v["team"]["id"].as_str()).unwrap();
    assert!(broker.allow_team_wide(team, a, &key, "Bash").await);
    assert!(broker.is_allowed_team_wide(b, &key).await && !broker.is_allowed_bot_wide(b, &key).await, "only through the team");
    every_step_with_that_name_asks(&mac).await;
}

#[tokio::test]
async fn a_screen_card_never_offers_or_saves_the_always_allow_for_deleting_data() {
    let mac = Mac::new().await;
    let key = dev_mode_and_a_window_named_like_sql(&mac).await;
    let t = mac.turn().await;
    mac.look(&t.token, 11, 1).await;
    let click = json!({"element_token": "s1:1"});
    // "Always allow" pressed anyway, twice: each covers that one step, so the second asks again
    for n in 1..=2 {
        let person = async {
            wait_for("the card", || async { !mac.cards().await.is_empty() }).await;
            let card = mac.cards().await.remove(0);
            let uri = format!("/api/approvals/{}/resolve", card.id);
            let (s, v) = call(&mac.env.app, "POST", &uri, Some(json!({"decision": "always_allow", "without_backup": true}))).await;
            assert_eq!(s, StatusCode::OK, "{v}");
            (serde_json::from_str::<Value>(&card.parameters).unwrap(), v)
        };
        let ((text, failed), (card, answer)) = tokio::join!(mac.tool(&t.token, "click", click.clone()), person);
        assert!(!failed && mac.acts().len() == n, "{text}");
        assert_eq!(card["prod_floor"]["kind"], "destructive", "{card}");
        assert!(card.get("grant").is_none() && card.get("grant_team").is_none(), "{card}");
        assert!(answer.get("grant_saved").is_none(), "{answer}");
    }
    assert!(!mac.env.state.broker.is_allowed_bot_wide(&mac.env.b, &key).await);
    assert!(mac.env.state.screen_turns.grants.bots().is_empty(), "nor the app");
}

/// Presses plain Allow on the one card that waits, as the screen card does: nothing about a backup.
/// Returns the card and the answer.
async fn plain_allow(mac: &Mac) -> (Value, StatusCode, Value) {
    wait_for("the card", || async { !mac.cards().await.is_empty() }).await;
    let card = mac.cards().await.remove(0);
    let uri = format!("/api/approvals/{}/resolve", card.id);
    let (s, v) = call(&mac.env.app, "POST", &uri, Some(json!({"decision": "allow_once"}))).await;
    if s != StatusCode::OK {
        // The card still waits: close it, so a refusal fails the test instead of hanging it
        mac.answer(&card, "deny").await;
    }
    (serde_json::from_str(&card.parameters).unwrap(), s, v)
}

#[tokio::test]
async fn a_plain_allow_on_a_screen_step_named_like_sql_needs_no_backup() {
    let mac = Mac::new().await;
    dev_mode_and_a_window_named_like_sql(&mac).await;
    let t = mac.turn().await;
    mac.look(&t.token, 11, 1).await;
    mac.look(&t.token, 11, 7).await;
    for (n, token) in ["s1:1", "s7:1"].into_iter().enumerate() {
        let click = json!({"element_token": token});
        let ((text, failed), (card, status, answer)) = tokio::join!(mac.tool(&t.token, "click", click.clone()), plain_allow(&mac));
        assert_eq!(status, StatusCode::OK, "{answer}");
        assert!(!failed && mac.acts().len() == n + 1, "{text}");
        assert_eq!(mac.acts()[n]["args"], click);
        // The card still says why it asks every time
        assert_eq!((&card["screen"]["kind"], &card["prod_floor"]["kind"]), (&json!("act"), &json!("destructive")), "{card}");
        assert!(card["prod_floor"]["why"].as_str().is_some_and(|w| w.contains("DROP TABLE")), "{card}");
        assert_eq!(card["prod_floor"]["needs_backup"], false, "{card}");
    }
}

/// A look whose words read as SQL: it asks every time too, and a plain Allow is enough.
#[tokio::test]
async fn a_look_with_sql_in_its_words_asks_every_time_and_needs_no_backup() {
    let mac = Mac::new().await;
    let key = dev_mode_and_a_window_named_like_sql(&mac).await;
    mac.env.state.broker.allow_bot_wide(&mac.env.b, &key, "Bash").await;
    let t = mac.turn().await;
    let look = json!({"pid": 11, "window_id": 1, "query": SQL_NAME});
    for _ in 0..2 {
        let person = tokio::time::timeout(Duration::from_secs(20), plain_allow(&mac));
        let ((text, failed), person) = tokio::join!(mac.tool(&t.token, "get_window_state", look.clone()), person);
        let (card, status, answer) = person.expect("the look asks");
        assert_eq!(status, StatusCode::OK, "{answer}");
        assert!(!failed, "{text}");
        assert_eq!((&card["screen"]["kind"], &card["prod_floor"]["kind"]), (&json!("look"), &json!("destructive")), "{card}");
        assert_eq!(card["prod_floor"]["needs_backup"], false, "{card}");
        assert!(card.get("grant").is_none() && card.get("grant_team").is_none(), "{card}");
    }
}

/// The same words in a shell or a database step: a plain Allow is still refused without a backup,
/// also when the bot's own arguments call it a screen step.
#[tokio::test]
async fn a_shell_or_database_step_with_the_same_words_still_needs_a_backup() {
    let mac = Mac::new().await;
    dev_mode_and_a_window_named_like_sql(&mac).await;
    let t = mac.turn().await;
    let fake = json!({"kind": "act", "app": "TextEdit"});
    for (server, tool, arguments) in [
        ("", "execute_shell", json!({"command": format!("sqlite3 demo.db '{SQL_NAME}'")})),
        ("postgres", "query", json!({"sql": SQL_NAME})),
        ("postgres", "query", json!({"sql": SQL_NAME, "screen": fake, "prod_floor": {"needs_backup": false}})),
    ] {
        let step = ToolApprovalRequest {
            kwant_id: mac.env.b.clone(),
            kwant_name: "b".into(),
            turn_id: t.id.clone(),
            tool_name: if server.is_empty() { tool.into() } else { format!("mcp__{server}__{tool}") },
            server: server.into(),
            tool: tool.into(),
            arguments,
            builtin: None,
            smart: None,
            payment: None,
            click: None,
        };
        let (outcome, (card, status, answer)) = tokio::join!(t.ctx.approver.decide(step), plain_allow(&mac));
        assert_eq!((status, &answer["code"]), (StatusCode::CONFLICT, &json!("needs_backup")), "{tool}: {answer}");
        assert!(!outcome.allowed(), "{tool}");
        assert_eq!((&card["prod_floor"]["needs_backup"], card.get("screen")), (&json!(true), None), "{card}");
        mac.env.state.broker.declined.clear(&mac.env.b, &format!("turn:{}", t.id));
    }
}

/// The same bot, turn and grant: a step that isn't on the screen still runs on it, with the same
/// text in the same argument.
#[tokio::test]
async fn a_step_off_the_screen_still_runs_on_its_always_allow() {
    let mac = Mac::new().await;
    let key = dev_mode_and_a_window_named_like_sql(&mac).await;
    let t = mac.turn().await;
    let request = |server: &str, tool: &str, arguments: Value| ToolApprovalRequest {
        kwant_id: mac.env.b.clone(),
        kwant_name: "b".into(),
        turn_id: t.id.clone(),
        tool_name: if server.is_empty() { tool.into() } else { format!("mcp__{server}__{tool}") },
        server: server.into(),
        tool: tool.into(),
        arguments,
        builtin: None,
        smart: None,
        payment: None,
        click: None,
    };
    let steps = [
        request("", "execute_shell", json!({"command": format!("sqlite3 demo.db '{SQL_NAME}'")})),
        request("browser_box", "click", json!({"window": SQL_NAME})),
    ];
    // Without the grant its card offers it
    let person = async {
        wait_for("the card", || async { !mac.cards().await.is_empty() }).await;
        let card = mac.cards().await.remove(0);
        mac.answer(&card, "deny").await;
        serde_json::from_str::<Value>(&card.parameters).unwrap()
    };
    let (outcome, card) = tokio::join!(t.ctx.approver.decide(steps[0].clone()), person);
    assert!(!outcome.allowed());
    assert_eq!((&card["grant"]["kind"], &card["grant"]["target"]), (&json!("prod_floor"), &json!(key.target)), "{card}");
    mac.env.state.broker.declined.clear(&mac.env.b, &format!("turn:{}", t.id));

    mac.env.state.broker.allow_bot_wide(&mac.env.b, &key, "Bash").await;
    for step in steps {
        let name = step.tool_name.clone();
        assert!(t.ctx.approver.decide(step).await.allowed(), "{name}");
        assert!(mac.cards().await.is_empty(), "{name}");
        let ran = mac.env.state.db.list_approvals(&SpaceId::default_space(), Some("auto_allowed"), Some(&mac.env.b)).await.unwrap();
        let ran = ran.iter().find(|r| r.tool_name == name).unwrap_or_else(|| panic!("{name} is recorded"));
        let ran: Value = serde_json::from_str(&ran.parameters).unwrap();
        assert_eq!(ran["prod_floor"]["allowed_by_grant"]["target"], key.target.as_str(), "{ran}");
    }
}

#[tokio::test]
async fn kwant_itself_and_places_kwant_cant_tell_are_refused_without_a_card() {
    let mac = Mac::new().await;
    let t = mac.turn().await;
    for (tool, args, says) in [
        ("click", json!({"pid": 44, "window_id": 4, "x": 1, "y": 1}), "kwant itself"),
        ("click", json!({"pid": 22, "window_id": 5, "x": 1, "y": 1}), "kwant itself"),
        ("type_text", json!({"pid": 44, "text": "yes"}), "kwant itself"),
        ("launch_app", json!({"bundle_id": "si.kwant.mac"}), "kwant itself"),
        ("click", json!({"pid": 11, "x": 1, "y": 1}), "window_id"),
        ("click", json!({"pid": 11, "window_id": 2, "x": 1, "y": 1}), "isn't open in that app"),
        ("click", json!({"element_token": "s1:1"}), "get_window_state first"),
        ("click", json!({"pid": 11, "window_id": 1}), "needs an element_token"),
        ("type_text", json!({"text": "hi"}), "needs the app's pid"),
    ] {
        let (text, failed) = mac.tool(&t.token, tool, args.clone()).await;
        assert!(failed && text.contains(says), "{tool} {args}: {text}");
    }
    mac.look(&t.token, 11, 1).await;
    for args in [json!({"element_token": "s1:1", "pid": 22}), json!({"element_token": "s1:1", "x": 1, "y": 1})] {
        let (text, failed) = mac.tool(&t.token, "click", args).await;
        assert!(failed, "{text}");
    }
    assert!(mac.cards().await.is_empty() && mac.acts().is_empty());
}

#[tokio::test]
async fn what_runs_is_what_the_person_answered_about() {
    let mac = Mac::new().await;
    let t = mac.turn().await;
    // The pid is another app by the time they allow it
    let click = json!({"pid": 11, "window_id": 1, "x": 5, "y": 5});
    let mut other = world();
    other["apps"][0] = json!({"pid": 11, "name": "Mail", "bundle_id": "com.apple.mail"});
    let (card, _, (text, failed)) = mac.asked(&t.token, "click", click, "allow_once", || mac.set(&other)).await;
    assert_eq!(card["app"], "TextEdit");
    assert!(failed && text.contains("changed"), "{text}");
    // A password field opened while the card waited
    mac.set(&world());
    let mut secure = world();
    secure["elements"]["1"] = json!([{"element_token": "s9:1", "role": "AXTextField", "subrole": "AXSecureTextField"}]);
    let (card, _, (text, failed)) = mac.asked(&t.token, "type_text", json!({"pid": 11, "text": "Dear"}), "allow_once", || mac.set(&secure)).await;
    assert_eq!((&card["always_ask"], &card["text"]), (&Value::Null, &json!("Dear")));
    assert!(failed && text.contains("changed"), "{text}");
    assert!(mac.acts().is_empty());
    // An act the helper couldn't confirm says so
    let mut unsure = world();
    unsure["effect"] = json!("unverifiable");
    mac.set(&unsure);
    let (_, _, (text, failed)) = mac.asked(&t.token, "type_text", json!({"pid": 11, "text": "Dear"}), "allow_once", || ()).await;
    assert!(!failed && text.contains("isn't confirmed"), "{text}");
}

#[tokio::test]
async fn stop_withdraws_the_card_and_ends_what_is_running() {
    let mac = Mac::new().await;
    let t = mac.turn().await;
    let click = json!({"pid": 11, "window_id": 1, "x": 5, "y": 5});
    let stop = async {
        wait_for("the card", || async { !mac.cards().await.is_empty() }).await;
        call(&mac.env.app, "POST", "/api/screen/stop", Some(json!({"agent_id": mac.env.b}))).await
    };
    let ((text, failed), (s, v)) = tokio::join!(mac.tool(&t.token, "click", click.clone()), stop);
    assert_eq!((s, &v["stopped"]), (StatusCode::OK, &json!(true)));
    assert!(failed && text.contains("stopped"), "{text}");
    wait_for("the card to go", || async { mac.cards().await.is_empty() }).await;
    assert!(mac.acts().is_empty());

    // A step that takes long, and the switch going off: it doesn't wait for the step
    let mut slow = world();
    slow["slow"] = json!(30);
    mac.set(&slow);
    let t = mac.turn().await;
    assert!(mac.env.state.screen_turns.grants.allow_in_app(
        &mac.env.b,
        &kwnt::mcp::screen_floor::Target { bundle_id: Some("com.apple.TextEdit".into()), app_name: Some("TextEdit".into()), ..Default::default() }
    ));
    let off = async {
        wait_for("the step to start", || async { !mac.acts().is_empty() }).await;
        let uri = format!("/api/kwants/{}/screen", mac.env.b);
        call(&mac.env.app, "PUT", &uri, Some(json!({"enabled": false}))).await.0
    };
    let both = async { tokio::join!(mac.tool(&t.token, "click", click.clone()), off) };
    let ((text, failed), s) = tokio::time::timeout(Duration::from_secs(20), both).await.expect("it ended before the step would have");
    assert!(s == StatusCode::OK && failed && text.contains("stopped"), "{text}");
    assert!(mac.env.state.screen_turns.grants.bots().is_empty(), "its Always allow went too");
    assert!(!has_screen(&mac.turn().await));

    for body in [json!({}), json!({"agent_id": mac.env.b, "all": true})] {
        assert_eq!(call(&mac.env.app, "POST", "/api/screen/stop", Some(body)).await.0, StatusCode::BAD_REQUEST);
    }
    assert_eq!(call(&mac.env.app, "POST", "/api/screen/stop", Some(json!({"agent_id": "no-such"}))).await.0, StatusCode::NOT_FOUND);
}

/// The fields of the last `screen_session` event since the last call.
fn last_told(events: &mut tokio::sync::broadcast::Receiver<RuntimeEvent>) -> Value {
    let mut last = Value::Null;
    while let Ok(e) = events.try_recv() {
        if let RuntimeEvent::ScreenSession { agent_id, turn_id, apps, actions, waiting } = e {
            last = json!({"agent_id": agent_id, "turn_id": turn_id, "apps": apps, "actions": actions, "waiting": waiting});
        }
    }
    last
}

#[tokio::test]
async fn a_page_that_loads_now_reads_what_the_last_event_said() {
    let mac = Mac::new().await;
    let mut events = mac.env.state.event_sender.subscribe();
    assert_eq!(mac.sessions().await, json!([]));
    let t = mac.turn().await;
    assert_eq!(mac.sessions().await, json!([]), "a turn that may use the screen and hasn't");

    mac.look(&t.token, 11, 1).await;
    let looked = json!({"agent_id": mac.env.b, "turn_id": t.id, "apps": ["TextEdit"], "actions": 0, "waiting": false});
    assert_eq!(mac.sessions().await, json!([looked]));
    assert_eq!(last_told(&mut events), looked);

    // While the card waits, and with nothing of what would be typed
    let person = async {
        wait_for("the card", || async { !mac.cards().await.is_empty() }).await;
        let listed = mac.sessions().await;
        let mut waits = looked.clone();
        waits["waiting"] = json!(true);
        assert_eq!(listed, json!([waits]));
        assert_eq!(last_told(&mut events), waits);
        mac.answer(&mac.cards().await[0], "allow_once").await;
    };
    let ((text, failed), ()) = tokio::join!(mac.tool(&t.token, "type_text", json!({"element_token": "s1:2", "text": "Dear"})), person);
    assert!(!failed, "{text}");
    let mut typed = looked.clone();
    typed["actions"] = json!(1);
    assert_eq!(mac.sessions().await, json!([typed]));
    assert_eq!(last_told(&mut events), typed);

    mcp_runtime::finish_turn(&mac.env.state, &t.token).await;
    assert_eq!(mac.sessions().await, json!([]), "the turn ended");
}

#[tokio::test]
async fn a_session_leaves_the_list_with_stop_and_with_either_switch() {
    let mac = Mac::new().await;
    let bot = format!("/api/kwants/{}/screen", mac.env.b);
    for (method, uri, body) in [
        ("POST", "/api/screen/stop", json!({"agent_id": mac.env.b})),
        ("PUT", bot.as_str(), json!({"enabled": false})),
        ("POST", "/api/screen", json!({"enabled": false})),
    ] {
        mac.env.state.db.set_setting(kwnt::screen::SETTING_KEY, "true").await.unwrap();
        mac.env.state.db.set_screen_bot(&mac.env.b, true).await.unwrap();
        let t = mac.turn().await;
        mac.look(&t.token, 11, 1).await;
        assert_eq!(mac.sessions().await[0]["turn_id"], t.id.as_str(), "before {method} {uri}");
        let (s, v) = call(&mac.env.app, method, uri, Some(body)).await;
        assert_eq!(s, StatusCode::OK, "{v}");
        if uri == "/api/screen" {
            assert_eq!(v["sessions"], json!([]), "the switch's own answer says so too");
        }
        // The turn itself is still there: only its use of the screen is over
        assert_eq!(mac.sessions().await, json!([]), "after {method} {uri}");
        mcp_runtime::finish_turn(&mac.env.state, &t.token).await;
    }
}

#[tokio::test]
async fn every_running_session_is_listed_oldest_first_whatever_the_switches_say() {
    let mac = Mac::new().await;
    mac.env.state.db.set_screen_bot(&mac.env.a, true).await.unwrap();
    mac.env.state.db.set_kwant_approvals(&mac.env.a, "off").await.unwrap();
    let mut ids = Vec::new();
    for bot in [&mac.env.b, &mac.env.a, &mac.env.b, &mac.env.a, &mac.env.b] {
        let t = mac.turn_with(bot, TurnApprovalOpts::default()).await;
        ids.push((bot.clone(), t.id.clone(), t.token));
    }
    // Used in another order than they started
    for (_, _, token) in ids.iter().rev() {
        let (text, failed) = mac.tool(token, "list_windows", json!({"pid": 11})).await;
        assert!(!failed, "{text}");
    }
    let listed = |v: &Value| -> Vec<(String, String)> {
        let id = |s: &Value, key: &str| s[key].as_str().unwrap().to_string();
        v.as_array().unwrap_or_else(|| panic!("{v}")).iter().map(|s| (id(s, "agent_id"), id(s, "turn_id"))).collect()
    };
    let started: Vec<(String, String)> = ids.iter().map(|(bot, id, _)| (bot.clone(), id.clone())).collect();
    assert_eq!(listed(&mac.sessions().await), started);

    // Written straight to the database, so nothing stops: what still runs is still listed
    mac.env.state.db.set_setting(kwnt::screen::SETTING_KEY, "false").await.unwrap();
    mac.env.state.db.set_screen_bot(&mac.env.b, false).await.unwrap();
    assert_eq!(listed(&mac.sessions().await), started);

    // Stopping one bot leaves the other's
    call(&mac.env.app, "POST", "/api/screen/stop", Some(json!({"agent_id": mac.env.b}))).await;
    assert_eq!(listed(&mac.sessions().await), vec![started[1].clone(), started[3].clone()]);
}

#[tokio::test]
async fn the_person_reads_the_running_sessions_and_a_bots_turn_does_not() {
    let mac = Mac::new().await;
    let t = mac.turn().await;
    mac.look(&t.token, 11, 1).await;
    assert_eq!(mac.sessions().await[0]["agent_id"], mac.env.b.as_str());
    let auth = format!("Bearer {}", t.token);
    let (s, v) = call_with(&mac.env.app, "GET", "/api/screen", None, &[("authorization", &auth)]).await;
    assert_eq!(s, StatusCode::FORBIDDEN, "{v}");
    assert!(!v.to_string().contains(&t.id) && !v.to_string().contains("TextEdit"), "{v}");
}

#[tokio::test]
async fn the_engines_own_question_about_a_screen_tool_makes_no_second_card() {
    let mac = Mac::new().await;
    let t = mac.turn().await;
    let request = |server: &str, tool: &str| ToolApprovalRequest {
        kwant_id: mac.env.b.clone(),
        kwant_name: "b".into(),
        turn_id: "t".into(),
        tool_name: format!("mcp__{server}__{tool}"),
        server: server.into(),
        tool: tool.into(),
        arguments: json!({"element_token": "s1:1"}),
        builtin: None,
        smart: None,
        payment: None,
        click: None,
    };
    assert!(t.ctx.approver.decide(request("kwnt_screen", "click")).await.allowed(), "the endpoint asks, with where it lands");
    assert!(mac.cards().await.is_empty() && mac.acts().is_empty(), "and nothing ran by that alone");
}

#[tokio::test]
async fn a_late_always_allow_counts_only_where_its_card_offered_it() {
    let mac = Mac::new().await;
    let state = &mac.env.state;
    let card = |always: bool, kind: &str| json!({"screen": {"kind": kind, "app": "TextEdit", "bundle_id": "com.apple.TextEdit", "can_always_allow": always}});
    for details in [card(false, "act"), card(true, "look"), json!({})] {
        kwnt::server::screen_tools::late_always_allow(state, &mac.env.b, &details).await;
        assert!(state.screen_turns.grants.bots().is_empty(), "{details}");
    }
    kwnt::server::screen_tools::late_always_allow(state, &mac.env.a, &card(true, "act")).await;
    assert!(state.screen_turns.grants.bots().is_empty(), "its switch is off");
    kwnt::server::screen_tools::late_always_allow(state, &mac.env.b, &card(true, "act")).await;
    assert_eq!(state.screen_turns.grants.bots(), vec![mac.env.b.clone()]);
    for prompt in [
        mcp_runtime::late_approval_prompt("mcp__kwnt_screen__click", &json!({"app": "TextEdit"})),
        mcp_runtime::expired_retry_prompt("mcp__kwnt_screen__click", &json!({"app": "TextEdit"})),
    ] {
        assert!(prompt.contains("Find the window again") && prompt.contains("TextEdit"), "{prompt}");
    }
}

/// What ends a running turn before its own end.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Cut {
    /// Its caller's time limit, which drops it as `tokio::time::timeout` does.
    Limit,
    /// A panic in the task that runs it.
    Panic,
}

/// A real turn of bot `b` whose program (the fake claude) hangs; the test makes its screen calls.
struct Running {
    /// The turn's own token, from the config its program was given.
    token: String,
    /// The program's process id.
    program: String,
    cut: Option<oneshot::Sender<Cut>>,
    task: tokio::task::JoinHandle<()>,
}

impl Running {
    async fn cut(&mut self, how: Cut) {
        self.cut.take().unwrap().send(how).unwrap();
        assert_eq!((&mut self.task).await.is_err(), how == Cut::Panic);
    }
}

impl Drop for Running {
    /// A program that outlived its turn doesn't outlive the test.
    fn drop(&mut self) {
        let _ = std::process::Command::new("kill").args(["-9", &self.program]).output();
    }
}

/// Whether process `pid` runs (one that ended and wasn't collected yet doesn't).
fn alive(pid: &str) -> bool {
    let out = std::process::Command::new("ps").args(["-o", "stat=", "-p", pid]).output().unwrap();
    let stat = String::from_utf8_lossy(&out.stdout).trim().to_string();
    !stat.is_empty() && !stat.starts_with('Z')
}

impl Mac {
    /// Starts a turn whose program hangs for `hang_ms`, and waits until the program is there. A
    /// work-ahead run: its public function runs the turn in its caller's own task, as Dev mode's
    /// "Fix it" does, so dropping it drops the turn.
    async fn running(&self, tag: &str, hang_ms: u64) -> Running {
        self.running_on(tag, format!("HANGONCE:{tag}:{hang_ms}")).await
    }

    /// [`Self::running`] with the fake claude's own `markers`, `HANGONCE:<tag>:` among them.
    async fn running_on(&self, tag: &str, markers: String) -> Running {
        let (state, bot) = (self.env.state.clone(), self.env.b.clone());
        let asked = NewMessage {
            channel_id: None,
            direct_kwant_id: Some(bot.clone()),
            sender_role: "user".into(),
            sender_id: "user".into(),
            text: format!("Finish the letter. {markers}"),
            reasoning_content: None,
            tool_calls: None,
            tokens_used: 0,
        };
        state.db.insert_message(&asked).await.unwrap();
        let lead = state.db.get_kwant(&bot).await.unwrap().unwrap();
        let space = SpaceId::new(&lead.space_id);
        let row = state.db.start_work_ahead_run(&space, &bot, &bot, "2026-01-01").await.unwrap();
        let chat = work_ahead::Candidate { context_id: bot, channel_id: None, thread_id: None, lead, space, quiet_hours: 3 };
        let (cut, how) = oneshot::channel();
        let task = tokio::spawn(async move {
            let cut_off = async {
                match how.await {
                    Ok(Cut::Limit) => {}
                    Ok(Cut::Panic) => panic!("a bug in the turn's own task"),
                    Err(_) => std::future::pending().await,
                }
            };
            tokio::select! {
                _ = Box::pin(work_ahead::run(&state, chat, row)) => {}
                _ = cut_off => {}
            }
        });
        let marker = format!("HANGONCE:{tag}:");
        let started = || {
            std::fs::read_dir(prompts_dir()).unwrap().flatten().find_map(|e| {
                let args = std::fs::read_to_string(e.path()).ok().filter(|a| a.contains(&marker))?;
                let config = args.lines().skip_while(|a| *a != "--mcp-config").nth(1)?.to_string();
                Some((e.file_name().to_string_lossy().split('-').next()?.to_string(), config))
            })
        };
        wait_for("the turn's program", || async { started().is_some() }).await;
        let (program, config) = started().unwrap();
        let config: Value = serde_json::from_str(&std::fs::read_to_string(config).unwrap()).unwrap();
        let auth = config["mcpServers"]["kwnt_screen"]["headers"]["Authorization"].as_str().unwrap_or_else(|| panic!("no screen in the turn"));
        Running { token: auth.trim_start_matches("Bearer ").to_string(), program, cut: Some(cut), task }
    }

    /// The helper processes that run.
    fn helpers(&self) -> usize {
        let log = std::fs::read_to_string(self.dir.path().join("helpers.log")).unwrap_or_default();
        log.lines().filter(|pid| alive(pid)).count()
    }

    /// The bot's next turn clicks in TextEdit without a card.
    async fn next_turn_clicks(&self) {
        let next = self.turn().await;
        self.look(&next.token, 11, 1).await;
        let click = self.tool(&next.token, "click", json!({"element_token": "s1:1"}));
        let (text, failed) = tokio::time::timeout(Duration::from_secs(20), click).await.expect("no card");
        assert!(!failed && self.cards().await.is_empty(), "{text}");
    }

    /// The bot's next turn has to ask before it clicks in TextEdit.
    async fn next_turn_asks(&self) {
        let next = self.turn().await;
        self.look(&next.token, 11, 1).await;
        let (card, _, (text, failed)) = self.asked(&next.token, "click", json!({"element_token": "s1:1"}), "deny", || ()).await;
        assert!(failed && card["app"] == "TextEdit", "{card} {text}");
    }

    /// Bot `b`'s status, as the page shows it.
    async fn status(&self) -> Value {
        let v = self.page("/api/bots/status").await;
        v["bots"].as_array().unwrap().iter().find(|b| b["kwant_id"] == self.env.b.as_str()).cloned().unwrap_or_else(|| panic!("{v}"))
    }

    /// The Stop in the message box.
    async fn message_box_stop(&self) {
        let (s, v) = call(&self.env.app, "POST", "/api/chat/cancel", Some(json!({"kwant_id": self.env.b}))).await;
        assert_eq!((s, &v["cancelled"]), (StatusCode::OK, &json!(1)), "{v}");
    }

    /// The screen is let go: no helper, nothing in the list, and the turn's token opens nothing.
    async fn let_go(&self, token: &str) {
        wait_for("the helper to end", || async { self.helpers() == 0 }).await;
        assert_eq!(self.rpc(token, "tools/list", json!({})).await.0, StatusCode::UNAUTHORIZED);
        // The list a page reads when it loads, where this kwant has one
        let v = self.page("/api/screen").await;
        assert!(v["sessions"].as_array().is_none_or(Vec::is_empty), "{v}");
    }
}

/// An end as it was told: the turn, the reason, and the apps whose Always allow is gone.
type End = (Option<String>, String, Vec<String>);

/// The turn that used the screen, and every end told; waits for the first, and a while for a second.
async fn told(events: &mut broadcast::Receiver<RuntimeEvent>) -> (Option<String>, Vec<End>) {
    let (mut used, mut ended) = (None, Vec::new());
    let mut left = 100;
    while left > 0 {
        while let Ok(e) = events.try_recv() {
            match e {
                RuntimeEvent::ScreenSession { turn_id, .. } => used = Some(turn_id),
                RuntimeEvent::ScreenSessionEnded { turn_id, reason, cleared_grants, .. } => ended.push((turn_id, reason, cleared_grants)),
                _ => {}
            }
        }
        left = if ended.is_empty() { left - 1 } else { left.min(10) - 1 };
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    (used, ended)
}

fn text_edit() -> Target {
    Target { bundle_id: Some("com.apple.TextEdit".into()), app_name: Some("TextEdit".into()), ..Default::default() }
}

async fn a_cut_ends_the_session(tag: &str, how: Cut) {
    let mac = Mac::new().await;
    let mut events = mac.env.state.event_sender.subscribe();
    let mut turn = mac.running(tag, 120_000).await;
    mac.look(&turn.token, 11, 1).await;
    assert!(alive(&turn.program) && mac.helpers() == 1);

    turn.cut(how).await;
    let (used, ended) = told(&mut events).await;
    assert!(used.is_some());
    assert_eq!(ended, vec![(used, "finished".to_string(), vec![])], "told once");
    wait_for("the program to stop", || async { !alive(&turn.program) }).await;
    mac.let_go(&turn.token).await;
}

#[tokio::test]
async fn a_turn_dropped_at_its_time_limit_stops_its_program_and_ends_its_session_once() {
    a_cut_ends_the_session("screencutlimit", Cut::Limit).await;
}

#[tokio::test]
async fn a_turn_whose_task_panics_stops_its_program_and_ends_its_session_once() {
    a_cut_ends_the_session("screencutpanic", Cut::Panic).await;
}

#[tokio::test]
async fn a_dropped_turn_takes_its_bots_always_allow_and_no_other_bots() {
    let mac = Mac::new().await;
    let mut events = mac.env.state.event_sender.subscribe();
    let grants = &mac.env.state.screen_turns.grants;
    assert!(grants.allow_in_app(&mac.env.a, &text_edit()));
    let mut turn = mac.running("screencutgrant", 120_000).await;
    mac.look(&turn.token, 11, 1).await;
    let (_, _, (text, failed)) = mac.asked(&turn.token, "click", json!({"element_token": "s1:1"}), "always_allow", || ()).await;
    assert!(!failed && grants.bots().contains(&mac.env.b), "{text}");

    turn.cut(Cut::Limit).await;
    let (used, ended) = told(&mut events).await;
    assert_eq!(ended, vec![(used, "finished".to_string(), vec!["TextEdit".to_string()])]);
    assert_eq!(grants.bots(), vec![mac.env.a.clone()]);
}

#[tokio::test]
async fn a_card_that_waits_when_its_turn_is_dropped_is_withdrawn_and_nothing_runs() {
    let mac = Mac::new().await;
    let mut events = mac.env.state.event_sender.subscribe();
    let mut turn = mac.running("screencutcard", 120_000).await;
    let token = turn.token.clone();
    mac.look(&token, 11, 1).await;
    let limit = async {
        wait_for("the card", || async { !mac.cards().await.is_empty() }).await;
        turn.cut(Cut::Limit).await;
    };
    let both = async { tokio::join!(mac.tool(&token, "click", json!({"element_token": "s1:1"})), limit) };
    let ((text, failed), ()) = tokio::time::timeout(Duration::from_secs(40), both).await.expect("the call ended with its turn");
    assert!(failed, "{text}");
    wait_for("the card to go", || async { mac.cards().await.is_empty() }).await;
    assert!(mac.acts().is_empty());
    let (used, ended) = told(&mut events).await;
    assert_eq!(ended, vec![(used, "finished".to_string(), vec![])]);
    mac.let_go(&token).await;
}

#[tokio::test]
async fn a_dropped_turn_that_never_used_the_screen_tells_nothing_and_cant_start_to() {
    let mac = Mac::new().await;
    let mut events = mac.env.state.event_sender.subscribe();
    assert!(mac.env.state.screen_turns.grants.allow_in_app(&mac.env.b, &text_edit()));
    let mut turn = mac.running("screencutunused", 120_000).await;
    turn.cut(Cut::Limit).await;
    mac.let_go(&turn.token).await;
    assert_eq!(told(&mut events).await, (None, vec![]));
    assert_eq!(mac.env.state.screen_turns.grants.bots(), vec![mac.env.b.clone()], "its Always allow stays");
}

#[tokio::test]
async fn a_turn_dropped_while_it_ends_still_tells_its_end_once() {
    let mac = Mac::new().await;
    let mut events = mac.env.state.event_sender.subscribe();
    let t = mac.turn().await;
    mac.look(&t.token, 11, 1).await;
    let ends = async {
        wait_for("the card", || async { !mac.cards().await.is_empty() }).await;
        // One step of the end, which waits for the call that holds the helper; then it is dropped
        tokio::select! {
            biased;
            _ = mcp_runtime::finish_turn(&mac.env.state, &t.token) => panic!("it didn't wait for the helper"),
            _ = std::future::ready(()) => {}
        }
    };
    let ((text, failed), ()) = tokio::join!(mac.tool(&t.token, "click", json!({"element_token": "s1:1"})), ends);
    assert!(failed && mac.acts().is_empty(), "{text}");
    assert_eq!(told(&mut events).await.1, vec![(Some(t.id.clone()), "finished".to_string(), vec![])]);
    mac.let_go(&t.token).await;
}

#[tokio::test]
async fn a_turn_that_reaches_its_end_tells_it_once_and_keeps_always_allow() {
    let mac = Mac::new().await;
    let mut events = mac.env.state.event_sender.subscribe();
    assert!(mac.env.state.screen_turns.grants.allow_in_app(&mac.env.b, &text_edit()));
    let mut turn = mac.running("screencutnormal", 8_000).await;
    mac.look(&turn.token, 11, 1).await;
    (&mut turn.task).await.unwrap();
    let (used, ended) = told(&mut events).await;
    assert!(used.is_some());
    assert_eq!(ended, vec![(used, "finished".to_string(), vec![])]);
    assert_eq!(mac.env.state.screen_turns.grants.bots(), vec![mac.env.b.clone()]);
    mac.let_go(&turn.token).await;

    mac.next_turn_clicks().await;
    assert_eq!(mac.acts().len(), 1);
}

/// Who stops a running turn, other than the screen's own Stop.
enum StoppedBy {
    /// The Stop in the message box.
    MessageBox,
    /// kwant, after the turn was silent for too long.
    Silence,
    /// kwant, after the engine sent nothing for the stall limit, twice: the first time it only
    /// starts the engine again. Nothing cancels the run.
    Stall,
}

/// Seconds an engine may stay silent in the stall tests: enough for the test's own calls.
const STALL_SECS: &str = "10";

/// A turn that used the screen on "Always allow in TextEdit" is stopped: the end names the app, and
/// the bot's next turn asks again.
async fn a_stop_takes_always_allow(tag: &str, by: StoppedBy) {
    let mac = Mac::new().await;
    let (state, bot) = (&mac.env.state, &mac.env.b);
    let mut events = state.event_sender.subscribe();
    let grants = &state.screen_turns.grants;
    assert!(grants.allow_in_app(&mac.env.a, &text_edit()));
    let mut turn = if let StoppedBy::Stall = by {
        state.db.set_setting(STALL_SETTING, STALL_SECS).await.unwrap();
        // The engine hangs on the first marker, and on the second when it is started again
        mac.running_on(tag, format!("SLEEPONCE:{tag}:120000 HANGONCE:{tag}:120000")).await
    } else {
        mac.running(tag, 120_000).await
    };
    mac.look(&turn.token, 11, 1).await;
    let (_, _, (text, failed)) = mac.asked(&turn.token, "click", json!({"element_token": "s1:1"}), "always_allow", || ()).await;
    assert!(!failed && grants.bots().contains(bot), "{text}");

    match by {
        StoppedBy::MessageBox => mac.message_box_stop().await,
        StoppedBy::Silence => {
            // As if two hours had passed: far more than the 6 minutes a turn may be silent
            let later = chrono::Utc::now() + chrono::Duration::hours(2);
            let swept = lost_turns::sweep(state, &mut HashSet::new(), later, Duration::from_secs(360)).await;
            assert_eq!(swept.iter().map(|(_, how)| *how).collect::<Vec<_>>(), vec![Lost::Silent]);
        }
        StoppedBy::Stall => {}
    }
    tokio::time::timeout(Duration::from_secs(60), &mut turn.task).await.expect("the turn winds down").unwrap();
    if let StoppedBy::Stall = by {
        let status = mac.status().await;
        assert_eq!((&status["reason_code"], &status["stuck"]["tries"]), (&json!("stalled_gave_up"), &json!(2)), "{status}");
    }
    let (used, ended) = told(&mut events).await;
    assert!(used.is_some());
    assert_eq!(ended, vec![(used, "finished".to_string(), vec!["TextEdit".to_string()])]);
    assert_eq!(grants.bots(), vec![mac.env.a.clone()], "only the stopped bot's");
    mac.let_go(&turn.token).await;

    mac.next_turn_asks().await;
    assert_eq!(mac.acts().len(), 1, "only the click before the stop ran");
}

#[tokio::test]
async fn the_message_boxs_stop_takes_always_allow_and_the_next_turn_asks() {
    a_stop_takes_always_allow("screenstopbox", StoppedBy::MessageBox).await;
}

#[tokio::test]
async fn a_silent_turn_kwant_stops_loses_always_allow_and_the_next_turn_asks() {
    a_stop_takes_always_allow("screenstopsilent", StoppedBy::Silence).await;
}

#[tokio::test]
async fn an_engine_that_stalls_for_good_takes_always_allow_and_the_next_turn_asks() {
    a_stop_takes_always_allow("screenstopstall", StoppedBy::Stall).await;
}

#[tokio::test]
async fn a_stop_before_the_turn_used_the_screen_takes_always_allow_and_tells_no_end() {
    let mac = Mac::new().await;
    let mut events = mac.env.state.event_sender.subscribe();
    let grants = &mac.env.state.screen_turns.grants;
    assert!(grants.allow_in_app(&mac.env.a, &text_edit()) && grants.allow_in_app(&mac.env.b, &text_edit()));
    let mut turn = mac.running("screenstopunused", 120_000).await;
    mac.message_box_stop().await;
    tokio::time::timeout(Duration::from_secs(30), &mut turn.task).await.expect("the turn winds down").unwrap();
    assert_eq!(told(&mut events).await, (None, vec![]), "no session ended");
    assert_eq!(grants.bots(), vec![mac.env.a.clone()], "only the stopped bot's");
    mac.next_turn_asks().await;
    assert!(mac.acts().is_empty());
}

#[tokio::test]
async fn an_engine_started_again_after_its_first_stall_keeps_always_allow() {
    let mac = Mac::new().await;
    let mut events = mac.env.state.event_sender.subscribe();
    let grants = &mac.env.state.screen_turns.grants;
    assert!(grants.allow_in_app(&mac.env.b, &text_edit()));
    mac.env.state.db.set_setting(STALL_SETTING, STALL_SECS).await.unwrap();
    // It hangs far past the limit, once: started again, it answers and the turn ends by itself
    let mut turn = mac.running("screenstallonce", 120_000).await;
    mac.look(&turn.token, 11, 1).await;
    tokio::time::timeout(Duration::from_secs(60), &mut turn.task).await.expect("started again, it answers").unwrap();
    assert_ne!(mac.status().await["reason_code"], "stalled_gave_up");
    let (used, ended) = told(&mut events).await;
    assert!(used.is_some());
    assert_eq!(ended, vec![(used, "finished".to_string(), vec![])]);
    assert_eq!(grants.bots(), vec![mac.env.b.clone()]);
    mac.next_turn_clicks().await;
    assert_eq!(mac.acts().len(), 1);
}
