//! Screen control's tools for bots (screen-control S3b, autonomy/screen-control/s3-brief.md): the
//! Mac's screen as one more built-in MCP server ([`SCREEN_SERVER_NAME`], `POST /api/mcp/screen`),
//! offered to a turn only while the person's switch, that bot's switch and the helper are all
//! there ([`super::screen::helper_for`]).
//!
//! - Every engine reaches it the same way: over HTTP with the turn's own token, like kwant's other
//!   tools. The helper process is kwant's child, one per turn, started on the first call; no
//!   engine ever gets its command line.
//! - The rules are `mcp::screen_floor`'s: which tools exist, what they take, what asks. This module
//!   works out where a call really lands (from the helper, never from what the bot says), asks
//!   through the turn's approvals with a card that says it, looks again after the answer, then
//!   runs exactly that.
//! - Stop ([`stop`]) ends the helper at once, withdraws a waiting card, stops the run and forgets
//!   the bot's "Always allow in <App>".
//! - A turn dropped before its own end (a time limit, a panic) ends its session too ([`CutOff`]):
//!   its helper and its program stop, and so does the bot's "Always allow in <App>".
//! - So does the bot's "Always allow in <App>" when a turn was stopped any other way, whether it had
//!   used the screen or not: the message box's Stop, or kwant stopping a silent one ([`end`]). Only a
//!   turn that ends by itself keeps it.
//! - What a bot types or presses is on the card while it waits for the person (only its length, for a
//!   password), and nowhere else: not in the approval record, the saved reply, the events or the
//!   helper's own answer ([`typed_answer`]).
//! - What a bot reads on the screen is outside text, like a web page (`watchdog::saw_result`, and
//!   the taint every MCP server's call leaves).
use super::continuity::{bearer, rpc_result, tool_text, SelfScope};
use super::mcp_runtime::rpc_error;
use super::AppState;
use crate::drivers::events::RuntimeEvent;
use crate::mcp::{
    client::{McpClient, McpTool, ToolCallResult},
    media::MediaSink,
    screen_floor::{self as floor, AlwaysAsk, Decision, Grants, Kind, Target},
    ApprovalOutcome, PrepushGrant, PrepushPass, ToolApprovalRequest, ToolApprover, SCREEN_SERVER_NAME,
};
use async_trait::async_trait;
use axum::{
    extract::State,
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use serde::Serialize;
use serde_json::{json, Map, Value};
use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex as StdMutex, MutexGuard};
use std::time::{Duration, Instant};
use tokio::sync::Mutex;
use tokio::task::AbortHandle;
use tokio_util::sync::CancellationToken;

/// How long one call to the helper may take.
const HELPER_SECS: i64 = 60;
/// Elements kept from the bot's looks, over all windows of a turn.
const MAX_ELEMENTS: usize = 20_000;
/// The most windows kwant reads to see whether a password field is open, and how much of each.
const MAX_CHECKED_WINDOWS: usize = 6;
const CHECK_ELEMENTS: i64 = 2000;
/// The helper's label for kwant's own reads, so they never make the bot's element tokens stale.
const CHECK_SESSION: &str = "kwant-check";
/// An answer that took longer than this is checked against the screen again even on a grant.
const STALE_AFTER: Duration = Duration::from_secs(1);

const OFF_TEXT: &str = "Screen control is off for this bot, so nothing happened. The person turns it on in kwant's settings; you can't.";
const STOPPED_TEXT: &str = "The person stopped screen control. Nothing more happens on the screen in this turn.";
const NOT_STARTED_TEXT: &str = "The screen helper didn't start, so nothing happened. Say so in your reply.";
const NO_ANSWER_TEXT: &str = "The screen helper didn't answer. kwant can't tell whether this happened: look at the window before you go on.";
const KWANT_TEXT: &str = "Bots can't act in kwant itself. Nothing happened. The person has to do that step.";
const MOVED_TEXT: &str = "The screen changed while this waited for an answer, so nothing happened. Look at the window again, then ask again.";

/// What [`super::mcp_runtime::BrokerApprover`] needs to know about the screen call it is asked
/// about. It travels beside the request, in this task only ([`ASK`]): a screen call that comes any
/// other way has none, and then it only ever asks, for that one call ([`asking`]).
#[derive(Clone, Default)]
pub struct ScreenAsk {
    /// A look follows the bot's approval mode; an act doesn't.
    look: bool,
    /// Covered by this session's "Always allow in <App>".
    pub granted: bool,
    /// The card may offer "Always allow in <App>".
    pub can_always: bool,
    /// The card's `screen` object (design.md).
    pub details: Value,
    bot: String,
    target: Target,
    grants: Arc<Grants>,
}

impl ScreenAsk {
    pub fn is_act(&self) -> bool {
        !self.look
    }

    /// The person pressed "Always allow in <App>".
    pub fn always_allow(&self) {
        if self.can_always {
            self.grants.allow_in_app(&self.bot, &self.target);
        }
    }
}

tokio::task_local! {
    static ASK: Arc<ScreenAsk>;
}

/// The screen call behind `req`, or `None` when it isn't one.
pub fn asking(req: &ToolApprovalRequest) -> Option<Arc<ScreenAsk>> {
    if req.builtin.is_some() || req.server != SCREEN_SERVER_NAME {
        return None;
    }
    Some(ASK.try_with(Arc::clone).unwrap_or_default())
}

/// The turns that may use the screen, this session's grants, and the tool list.
#[derive(Default)]
pub struct ScreenTurns {
    /// By turn token.
    turns: StdMutex<HashMap<String, Arc<ScreenTurn>>>,
    pub grants: Arc<Grants>,
    /// The helper's tools as bots see them, read once per helper.
    tools: StdMutex<Option<(PathBuf, Vec<Value>)>>,
}

fn lock<T>(m: &StdMutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl ScreenTurns {
    fn get(&self, token: &str) -> Option<Arc<ScreenTurn>> {
        lock(&self.turns).get(token).cloned()
    }

    fn of_bot(&self, bot: &str) -> Vec<Arc<ScreenTurn>> {
        lock(&self.turns).values().filter(|t| t.scope.kwant_id == bot).cloned().collect()
    }

    /// The turns using the screen now, whatever the switches say, the one that started first first.
    pub fn running(&self) -> Vec<Session> {
        let mut turns: Vec<Arc<ScreenTurn>> = lock(&self.turns).values().cloned().collect();
        turns.sort_by(|a, b| (a.started, &a.turn_id).cmp(&(b.started, &b.turn_id)));
        turns.iter().filter_map(|t| t.session()).collect()
    }

    /// Bots with a turn that may use the screen, or with an "Always allow in <App>".
    fn bots(&self) -> BTreeSet<String> {
        let mut bots: BTreeSet<String> = self.grants.bots().into_iter().collect();
        bots.extend(lock(&self.turns).values().map(|t| t.scope.kwant_id.clone()));
        bots
    }
}

/// One turn's use of the screen as the person sees it: what [`RuntimeEvent::ScreenSession`] says and
/// `GET /api/screen` lists, both from [`ScreenTurn::session`].
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Session {
    pub agent_id: String,
    pub turn_id: String,
    pub apps: Vec<String>,
    pub actions: u32,
    /// A card waits for the person.
    pub waiting: bool,
}

/// One turn's use of the screen.
struct ScreenTurn {
    scope: SelfScope,
    turn_id: String,
    started: Instant,
    /// The turn's approvals, without the pass [`ScreenPassApprover`] gives.
    asker: Arc<dyn ToolApprover>,
    media: Option<Arc<dyn MediaSink>>,
    /// Stop, or the turn's own stop.
    stopped: CancellationToken,
    /// Its end was already told ([`RuntimeEvent::ScreenSessionEnded`]).
    ended: AtomicBool,
    /// Its engine stayed silent and kwant gave the turn up ([`gave_up`]).
    given_up: AtomicBool,
    /// The helper, held for the whole of a call (its card included): one hand on the screen.
    hands: Mutex<Hands>,
    seen: StdMutex<Seen>,
}

/// What the "using your Mac" bar shows.
#[derive(Default)]
struct Seen {
    opened: bool,
    apps: Vec<String>,
    actions: u32,
    waiting: bool,
}

#[derive(Default)]
struct Hands {
    client: Option<McpClient>,
    /// By element token, from the bot's own looks.
    elements: HashMap<String, Element>,
}

#[derive(Debug, Clone, Default)]
struct Element {
    pid: i64,
    window_id: i64,
    role: Option<String>,
    subrole: Option<String>,
    label: Option<String>,
}

#[derive(Debug, Clone, Default)]
struct App {
    pid: i64,
    name: String,
    bundle_id: Option<String>,
    launch_path: Option<String>,
}

#[derive(Debug, Clone, Default)]
struct Window {
    id: i64,
    app_name: String,
    title: String,
    layer: i64,
    /// Its place in the stack, the front one highest; `None` when the helper can't tell.
    z: Option<i64>,
}

/// Where a call lands, what runs, and what the card says.
#[derive(Debug, Clone, Default)]
struct Aim {
    target: Target,
    pid: Option<i64>,
    /// The window it names, itself or by its element.
    window_id: Option<i64>,
    /// The element it names, as the helper knows it: a token stands for one control.
    token: Option<String>,
    /// For a step that names no window: the app's front window, where it lands ([`front`]).
    front: Vec<(i64, String)>,
    window: Option<String>,
    label: Option<String>,
    /// Why it always asks, beyond what `target` alone says.
    floor: Option<AlwaysAsk>,
    /// kwant's own window: never.
    kwant: bool,
    send: Map<String, Value>,
}

impl Aim {
    /// Whether `now` is the very place this was: the same app, window and control, not only ones
    /// that look the same (two windows may each have an “OK”).
    fn still(&self, now: &Aim) -> bool {
        let place = |a: &Aim| (a.target.app_key(), a.pid, a.window_id, a.front.clone());
        let control = |a: &Aim| (a.token.clone(), a.target.role.clone(), a.label.clone(), a.window.clone());
        place(self) == place(now) && control(self) == control(now)
    }
}

/// An app's front window and its title; every window when the helper can't tell which that is, so a new one
/// counts as a change.
fn front(windows: &[Window]) -> Vec<(i64, String)> {
    let named = |w: &Window| (w.id, w.title.clone());
    match windows.iter().filter(|w| w.z.is_some()).max_by_key(|w| w.z) {
        Some(w) => vec![named(w)],
        None => {
            let mut all: Vec<_> = windows.iter().map(named).collect();
            all.sort_unstable();
            all
        }
    }
}

fn text_of(v: &Value) -> Option<String> {
    v.as_str().map(str::trim).filter(|s| !s.is_empty()).map(str::to_string)
}

/// `s` on one line, without characters that hide or reorder text, at most `max` long. For names,
/// titles and labels another app chose; never for the text a person approves.
fn one_line(s: &str, max: usize) -> String {
    let hidden = |c: char| {
        matches!(c, '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2060}'..='\u{2069}' | '\u{FEFF}' | '\u{00AD}')
    };
    let flat: String = s.chars().filter(|c| !hidden(*c)).map(|c| if c.is_control() { ' ' } else { c }).collect();
    let flat = flat.split_whitespace().collect::<Vec<_>>().join(" ");
    match flat.char_indices().nth(max) {
        Some((i, _)) => format!("{}…", &flat[..i]),
        None => flat,
    }
}

/// A whole number the bot sent, or what to tell it.
fn int(args: &Map<String, Value>, key: &str) -> Result<Option<i64>, String> {
    match args.get(key) {
        None => Ok(None),
        Some(v) => v.as_i64().filter(|n| *n >= 0).map(Some).ok_or_else(|| format!("{key} has to be a whole number from list_windows.")),
    }
}

fn string<'a>(args: &'a Map<String, Value>, key: &str) -> Result<Option<&'a str>, String> {
    match args.get(key) {
        None => Ok(None),
        Some(v) => v.as_str().map(Some).ok_or_else(|| format!("{key} has to be text.")),
    }
}

impl Hands {
    async fn open(&mut self, bin: &Path) -> Result<(), String> {
        if self.client.is_none() {
            let mut server = crate::screen::helper_server(bin);
            server.timeout_secs = HELPER_SECS;
            let client = McpClient::connect(&server, None).await.map_err(|e| {
                tracing::warn!(error = %e, "the screen helper didn't start");
                NOT_STARTED_TEXT.to_string()
            })?;
            self.client = Some(client);
        }
        Ok(())
    }

    async fn ask(&self, tool: &str, args: Value) -> Result<ToolCallResult, String> {
        let Some(client) = &self.client else { return Err(NOT_STARTED_TEXT.into()) };
        client.call_tool(tool, args).await.map_err(|e| {
            // Its words may repeat what it was given to type
            let why = if floor::says_typed(tool) { String::new() } else { e.to_string() };
            tracing::warn!(tool, error = %why, "the screen helper didn't answer");
            NO_ANSWER_TEXT.to_string()
        })
    }

    async fn close(&mut self) {
        if let Some(mut client) = self.client.take() {
            client.kill().await;
        }
        self.elements.clear();
    }

    async fn apps(&self) -> Result<Vec<App>, String> {
        let r = self.ask("list_apps", json!({})).await?;
        let Some(list) = r.raw["structuredContent"]["apps"].as_array() else {
            return Err("kwant couldn't read which apps are open, so nothing happened.".into());
        };
        Ok(list
            .iter()
            .map(|a| App {
                pid: a["pid"].as_i64().unwrap_or(0),
                name: text_of(&a["name"]).unwrap_or_default(),
                bundle_id: text_of(&a["bundle_id"]),
                launch_path: text_of(&a["launch_path"]),
            })
            .collect())
    }

    async fn windows(&self, pid: i64) -> Result<Vec<Window>, String> {
        let r = self.ask("list_windows", json!({"pid": pid})).await?;
        let Some(list) = r.raw["structuredContent"]["windows"].as_array() else {
            return Err("kwant couldn't read that app's windows, so nothing happened.".into());
        };
        Ok(list
            .iter()
            .filter(|w| w["pid"].as_i64() == Some(pid))
            .filter_map(|w| {
                Some(Window {
                    id: w["window_id"].as_i64()?,
                    app_name: text_of(&w["app_name"]).unwrap_or_default(),
                    title: text_of(&w["title"]).unwrap_or_default(),
                    layer: w["layer"].as_i64().unwrap_or(0),
                    z: w["z_index"].as_i64(),
                })
            })
            .collect())
    }

    /// Keeps what the bot's look at a window saw, in place of its last look at that window.
    fn remember(&mut self, pid: i64, window_id: i64, raw: &Value) {
        let Some(list) = raw["structuredContent"]["elements"].as_array() else { return };
        self.elements.retain(|_, e| (e.pid, e.window_id) != (pid, window_id));
        if self.elements.len() + list.len() > MAX_ELEMENTS {
            self.elements.clear();
        }
        for e in list.iter().take(MAX_ELEMENTS) {
            if let Some(token) = text_of(&e["element_token"]) {
                let el = Element { pid, window_id, role: text_of(&e["role"]), subrole: text_of(&e["subrole"]), label: text_of(&e["label"]) };
                self.elements.insert(token, el);
            }
        }
    }

    /// Whether keys sent to `pid` without naming an element could land in a password field: one is
    /// open in the app (`PasswordField`), or kwant couldn't read enough to say no (`UnreadField`).
    async fn open_password_field(&self, pid: i64, windows: &[Window]) -> Option<AlwaysAsk> {
        let mut sorted: Vec<&Window> = windows.iter().collect();
        sorted.sort_by_key(|w| w.layer != 0);
        let mut unread = sorted.len() > MAX_CHECKED_WINDOWS || !sorted.iter().any(|w| w.layer == 0);
        for w in sorted.into_iter().take(MAX_CHECKED_WINDOWS) {
            let args = json!({
                "pid": pid, "window_id": w.id, "session": CHECK_SESSION, "tree_format": "elements",
                "include_screenshot": false, "max_elements": CHECK_ELEMENTS,
            });
            let read = self.ask("get_window_state", args).await.ok().filter(|r| !r.is_error);
            let s = read.as_ref().map(|r| &r.raw["structuredContent"]);
            let list = s.and_then(|s| s["elements"].as_array());
            let secure = |e: &Value| {
                floor::is_password_field(&Target { role: text_of(&e["role"]), subrole: text_of(&e["subrole"]), ..Default::default() })
            };
            if list.is_some_and(|l| l.iter().any(secure)) {
                return Some(AlwaysAsk::PasswordField);
            }
            let whole = list.is_some() && s.is_some_and(|s| s["truncated"] != true && s["degraded"] != true);
            unread |= w.layer == 0 && !whole;
        }
        unread.then_some(AlwaysAsk::UnreadField)
    }

    /// Where `tool` with `args` lands, from what the helper says now.
    async fn aim(&self, tool: &str, args: &Map<String, Value>) -> Result<Aim, String> {
        if tool == "launch_app" {
            return self.aim_launch(args).await;
        }
        let mut send = args.clone();
        let point = args.contains_key("x") || args.contains_key("y");
        let token = string(args, "element_token")?;
        let (mut pid, mut window_id) = (int(args, "pid")?, int(args, "window_id")?);
        let mut element = None;
        if let Some(token) = token {
            let Some(e) = self.elements.get(token) else {
                return Err("kwant doesn't know that element_token. Read the window with get_window_state first, then use a token from it.".into());
            };
            if pid.is_some_and(|p| p != e.pid) || window_id.is_some_and(|w| w != e.window_id) {
                return Err("That element_token is from another window than the pid and window_id you sent. Send the token alone.".into());
            }
            if point {
                return Err("Send an element_token, or x and y: not both.".into());
            }
            send.remove("pid");
            send.remove("window_id");
            (pid, window_id) = (Some(e.pid), Some(e.window_id));
            element = Some(e);
        } else if tool == "set_value" {
            return Err("set_value needs an element_token from get_window_state.".into());
        } else if tool.ends_with("click") && !point {
            return Err(format!("{tool} needs an element_token from get_window_state, or x and y with a window_id."));
        }
        let Some(pid) = pid else {
            return Err(format!("{tool} needs the app's pid and window_id from list_windows, or an element_token."));
        };
        // Without its window a point is a place on the whole screen: any app could be there
        if (point || matches!(tool, "drag" | "set_window_frame")) && window_id.is_none() {
            return Err(format!("{tool} needs the window_id too: x and y are places in that window."));
        }
        let windows = self.windows(pid).await?;
        let window = match window_id {
            Some(id) => Some(
                windows
                    .iter()
                    .find(|w| w.id == id)
                    .ok_or("That window isn't open in that app any more. Call list_windows again.")?,
            ),
            None => None,
        };
        let app = self.apps().await?.into_iter().find(|a| a.pid == pid && pid > 0);
        let mut floor = None;
        let mut target = match app {
            Some(a) => Target { bundle_id: a.bundle_id, app_name: Some(a.name).filter(|n| !n.is_empty()), ..Default::default() },
            // Not an app macOS lists: shown by its window's name, never always allowed by it
            None => {
                floor = Some(AlwaysAsk::UnknownApp);
                let name = window.or(windows.first()).map(|w| w.app_name.clone()).filter(|n| !n.is_empty());
                Target { app_name: name, ..Default::default() }
            }
        };
        let kwant = floor::is_kwant(&target)
            || match window {
                Some(w) if element.is_some() || point => floor::is_kwant_window(&w.title),
                _ => windows.iter().any(|w| floor::is_kwant_window(&w.title)),
            };
        if let Some(e) = element {
            target.role = e.role.clone();
            target.subrole = e.subrole.clone();
        } else if floor::types(tool) && !kwant {
            match self.open_password_field(pid, &windows).await {
                Some(AlwaysAsk::PasswordField) => target.subrole = Some("AXSecureTextField".into()),
                other => floor = floor.or(other),
            }
        }
        Ok(Aim {
            target,
            pid: Some(pid),
            window_id,
            token: token.map(str::to_string),
            front: if window_id.is_none() { front(&windows) } else { Vec::new() },
            window: window.map(|w| one_line(&w.title, 120)).filter(|t| !t.is_empty()),
            label: element.and_then(|e| e.label.as_deref()).map(|l| one_line(l, 120)).filter(|l| !l.is_empty()),
            floor,
            kwant,
            send,
        })
    }

    async fn aim_launch(&self, args: &Map<String, Value>) -> Result<Aim, String> {
        let bundle = string(args, "bundle_id")?.map(str::trim).filter(|s| !s.is_empty());
        let name = string(args, "name")?.map(str::trim).filter(|s| !s.is_empty());
        if bundle.is_none() && name.is_none() {
            return Err("launch_app needs the app's bundle_id or its name from list_apps.".into());
        }
        if args.get("urls").is_some_and(|u| !u.as_array().is_some_and(|l| l.iter().all(Value::is_string))) {
            return Err("urls has to be a list of texts.".into());
        }
        let plain = |n: &str| n.trim_end_matches('/').trim_end_matches(".app").to_lowercase();
        let fits = |a: &App| match (bundle, name) {
            (Some(b), _) => a.bundle_id.as_deref().is_some_and(|x| x.eq_ignore_ascii_case(b)),
            (None, Some(n)) if n.starts_with('/') => a.launch_path.as_deref().is_some_and(|p| p.trim_end_matches('/') == n.trim_end_matches('/')),
            (None, Some(n)) => plain(&a.name) == plain(n),
            (None, None) => false,
        };
        let mut found: Vec<App> = self.apps().await?.into_iter().filter(|a| fits(a)).collect();
        found.dedup_by(|a, b| a.bundle_id.is_some() && a.bundle_id == b.bundle_id);
        let mut send = args.clone();
        let (target, floor) = match (found.len(), found.pop()) {
            (1, Some(App { bundle_id: Some(id), name, .. })) => {
                send.remove("name");
                send.insert("bundle_id".into(), json!(id));
                (Target { bundle_id: Some(id), app_name: Some(name).filter(|n| !n.is_empty()), ..Default::default() }, None)
            }
            // Two of that name, or none kwant knows: shown as the bot wrote it
            _ => {
                let given = name.map(|n| n.trim_end_matches('/').rsplit('/').next().unwrap_or(n).trim_end_matches(".app").to_string());
                let t = Target { bundle_id: bundle.map(str::to_string), app_name: given.or(bundle.map(str::to_string)), ..Default::default() };
                (t, Some(AlwaysAsk::UnknownApp))
            }
        };
        Ok(Aim { kwant: floor::is_kwant(&target), target, floor, send, ..Default::default() })
    }
}

/// The card's word for what `tool` does (design.md, plus `scroll` and `window`).
fn action(tool: &str) -> &'static str {
    match tool {
        "click" | "double_click" | "right_click" => "click",
        "type_text" | "set_value" => "type",
        "press_key" | "hotkey" => "keys",
        "invoke_menu" => "menu",
        "launch_app" => "open",
        "drag" => "drag",
        "scroll" => "scroll",
        "set_window_frame" => "window",
        _ => "look",
    }
}

/// What a call types, presses or picks, as the card says it.
fn said(tool: &str, args: &Map<String, Value>) -> Option<String> {
    let list = |key: &str| -> Vec<&str> { args.get(key).and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).collect() };
    let text = match tool {
        "type_text" => args.get("text")?.as_str()?.to_string(),
        "set_value" => args.get("value").map(|v| v.as_str().map_or_else(|| v.to_string(), str::to_string))?,
        "press_key" => {
            let mut keys = list("modifiers");
            keys.push(args.get("key")?.as_str()?);
            keys.join("+")
        }
        "hotkey" => list("keys").join("+"),
        "invoke_menu" => list("path").join(" › "),
        _ => return None,
    };
    // An empty value clears the field: that is something to say
    (!text.is_empty() || tool == "set_value").then_some(text)
}

/// What is wrong with a typing step's own arguments, so its card can show all that is typed or
/// pressed. `None`: nothing.
fn mistyped(tool: &str, args: &Map<String, Value>) -> Option<String> {
    for key in ["text", "key"] {
        if args.get(key).is_some_and(|v| !v.is_string()) {
            return Some(format!("{key} has to be text."));
        }
    }
    for key in ["keys", "modifiers"] {
        if args.get(key).is_some_and(|v| !v.as_array().is_some_and(|l| l.iter().all(Value::is_string))) {
            return Some(format!("{key} has to be a list of texts."));
        }
    }
    if args.get("value").is_some_and(|v| v.is_array() || v.is_object()) {
        return Some("value has to be text, a number, or true or false.".into());
    }
    said(tool, args).is_none().then(|| format!("{tool} needs what to type or press."))
}

/// A call's arguments as the card and the records keep them: where it lands instead of ids that
/// mean nothing to a person, and only the length of what is typed. A late Allow covers the same
/// call again only while these are the same.
fn shown_args(tool: &str, args: &Map<String, Value>, aim: &Aim, app: &str) -> Value {
    let typing = floor::says_typed(tool);
    let mut out = if typing { floor::without_typed(args) } else { args.clone() };
    for key in ["pid", "window_id", "element_token", "capture_id"] {
        out.remove(key);
    }
    out.insert("app".into(), json!(app));
    if let Some(title) = &aim.window {
        out.insert("window".into(), json!(title));
    }
    if aim.target.role.is_some() || aim.label.is_some() {
        out.insert("target".into(), json!({"label": aim.label, "role": aim.target.role}));
    }
    if aim.label.is_none() {
        if let Some(token) = args.get("element_token") {
            out.insert("element".into(), token.clone());
        }
    }
    if typing {
        let what = match action(tool) {
            "keys" => "keys".to_string(),
            _ => format!("{} characters", said(tool, args).unwrap_or_default().chars().count()),
        };
        out.insert("hidden".into(), json!(what));
        // These don't say what was typed, so an Allow that comes late covers no other step like it:
        // it asks again ([`kept_details`] drops the mark, so no saved card ever matches a call)
        out.insert("call".into(), json!(uuid::Uuid::new_v4().simple().to_string()));
    }
    Value::Object(out)
}

/// A card's `details` as they are saved: without what the step types or presses, which stays on
/// the live card only ([`crate::broker::PermissionBroker::typed`]).
pub fn kept_details(tool: &str, details: &Value) -> Value {
    let mut kept = details.clone();
    if floor::says_typed(tool) {
        if let Some(args) = kept.get_mut("arguments").and_then(Value::as_object_mut) {
            args.remove("call");
        }
        if let Some(card) = kept.get_mut("screen").and_then(Value::as_object_mut) {
            if let Some(text) = card.remove("text") {
                card.insert("text_len".into(), json!(text.as_str().unwrap_or_default().chars().count()));
            }
        }
    }
    kept
}

/// Puts what a step would type or press back on its card, while that card waits for the person.
/// Returns whether it did.
pub async fn show_typed(state: &AppState, id: &str, details: &mut Value) -> bool {
    if details["screen"]["text_len"].is_null() {
        return false;
    }
    let Some(text) = state.broker.typed(id).await else { return false };
    details["screen"]["text"] = json!(text);
    true
}

/// The answer to a typing step, in kwant's words: the helper's own repeat the keys it pressed and
/// the value it set, and a tool's answer is kept with the reply.
fn typed_answer(tool: &str, r: &ToolCallResult) -> String {
    if !r.is_error {
        return match tool {
            "type_text" => "Typed.",
            "set_value" => "The value is set.",
            _ => "Pressed.",
        }
        .into();
    }
    // The helper's word for what went wrong, such as `stale_element_token`
    let code = ["/structuredContent/refusal/code", "/structuredContent/code"].iter().find_map(|p| r.raw.pointer(p)?.as_str());
    let code = code.filter(|c| c.len() <= 60 && c.chars().all(|c| c.is_ascii_lowercase() || c == '_'));
    let why = code.map(|c| format!(" ({c})")).unwrap_or_default();
    format!("This step didn't work{why}. Read the window again before you go on.")
}

/// What kwant adds to a step's result from the helper's own check, and whether it failed.
fn effect(raw: &Value) -> Option<(&'static str, bool)> {
    match raw["structuredContent"]["effect"].as_str()? {
        "confirmed" => None,
        "refused" | "not_applied" | "no_drop" => Some(("This didn't happen.", true)),
        _ => Some(("This isn't confirmed. Look at the window before you go on.", false)),
    }
}

/// A short description per tool: the helper's own also describe options kwant doesn't offer.
fn about(tool: &str) -> &'static str {
    match tool {
        "list_apps" => "Lists the Mac's apps: name, bundle_id, whether it's running, and its pid.",
        "list_windows" => "Lists open windows with their pid and window_id. Start here.",
        "get_window_state" => {
            "Reads one window: its controls as rows `[N]`, and a screenshot saved in the chat. A control's element_token is `<snapshot_id>:N`, \
with the snapshot_id the answer gives. A new read of the same window makes its old tokens stale. Use `query` to read only matching rows."
        }
        "get_desktop_state" => "Takes a screenshot of the whole screen, saved in the chat.",
        "get_screen_size" => "The screen's size.",
        "zoom" => "Takes a closer screenshot of a part of a window.",
        "check_permissions" => "Whether macOS lets kwant see and control the screen.",
        "verify_state" => "Checks whether a window is in the state you expect.",
        "launch_app" => "Opens an app in the background, by bundle_id or name.",
        "click" => "Clicks a control by element_token, or a place in a window by x, y and window_id when the control isn't in the window's rows.",
        "double_click" => "Double-clicks a control or a place in a window.",
        "right_click" => "Right-clicks a control or a place in a window.",
        "type_text" => "Types text. Name the field with element_token: without one the text goes wherever the app's cursor is.",
        "press_key" => "Presses one key in an app.",
        "hotkey" => "Presses a key combination in an app, such as cmd and s.",
        "scroll" => "Scrolls in a window.",
        "drag" => "Drags from one place in a window to another.",
        "set_value" => "Sets a field's or a control's value by element_token.",
        "invoke_menu" => "Picks an item from the app's menu bar by its path, such as File, Save.",
        "set_window_frame" => "Moves or resizes a window.",
        _ => "",
    }
}

/// `tool` as a bot sees it: only the arguments kwant takes. `None`: not offered.
fn offered(tool: &McpTool) -> Option<Value> {
    let kind = floor::kind(&tool.name)?;
    let takes = floor::args_of(&tool.name);
    let schema = &tool.input_schema;
    let mut props = Map::new();
    for key in takes {
        props.insert(key.to_string(), schema["properties"].get(*key).cloned().unwrap_or_else(|| json!({})));
    }
    let required: Vec<&Value> =
        schema["required"].as_array().into_iter().flatten().filter(|r| r.as_str().is_some_and(|r| takes.contains(&r))).collect();
    let mut input = json!({"type": "object", "properties": props, "required": required, "additionalProperties": false});
    for defs in ["$defs", "definitions"] {
        if let Some(d) = schema.get(defs) {
            input[defs] = d.clone();
        }
    }
    let note = match kind {
        Kind::Look => "",
        Kind::Act => " kwant asks the person before this runs.",
    };
    Some(json!({
        "name": tool.name,
        "description": format!("{}{note}", about(&tool.name)),
        "inputSchema": input,
        "annotations": {"readOnlyHint": kind == Kind::Look},
    }))
}

impl ScreenTurn {
    /// `None` before the turn's first look or act, and once its end was told.
    fn session(&self) -> Option<Session> {
        let s = lock(&self.seen);
        (s.opened && !self.ended.load(Ordering::SeqCst)).then(|| Session {
            agent_id: self.scope.kwant_id.clone(),
            turn_id: self.turn_id.clone(),
            apps: s.apps.clone(),
            actions: s.actions,
            waiting: s.waiting,
        })
    }

    fn tell(&self, state: &AppState) {
        if let Some(Session { agent_id, turn_id, apps, actions, waiting }) = self.session() {
            let _ = state.event_sender.send(RuntimeEvent::ScreenSession { agent_id, turn_id, apps, actions, waiting });
        }
    }

    fn opened(&self) -> bool {
        lock(&self.seen).opened
    }

    /// Whether something stopped the turn: its run was cancelled, or kwant gave it up. The run's own
    /// token, not `stopped` below it, which every end cancels: nothing cancels a run that ends by itself.
    fn was_stopped(&self) -> bool {
        self.given_up.load(Ordering::SeqCst) || self.scope.cancel.as_ref().is_some_and(CancellationToken::is_cancelled)
    }

    /// The bot is using `app` now.
    fn in_app(&self, state: &AppState, app: Option<&str>) {
        let new = {
            let mut s = lock(&self.seen);
            let first = !std::mem::replace(&mut s.opened, true);
            let app = app.filter(|a| !s.apps.iter().any(|x| x == a)).map(str::to_string);
            let added = app.is_some();
            s.apps.extend(app);
            first || added
        };
        if new {
            self.tell(state);
        }
    }

    async fn close(&self) {
        self.hands.lock().await.close().await;
    }

    /// Asks the turn's approvals about one call; `Err` is what the bot hears instead of it running.
    async fn allowed(&self, state: &AppState, tool: &str, arguments: Value, ask: ScreenAsk, payment: Option<String>) -> Result<(), String> {
        let waits = ask.is_act() && (!ask.granted || payment.is_some());
        let req = ToolApprovalRequest {
            kwant_id: self.scope.kwant_id.clone(),
            kwant_name: self.scope.kwant_name.clone(),
            turn_id: self.turn_id.clone(),
            tool_name: format!("mcp__{SCREEN_SERVER_NAME}__{tool}"),
            server: SCREEN_SERVER_NAME.into(),
            tool: tool.to_string(),
            arguments,
            builtin: None,
            smart: ask.look.then(|| crate::mcp::session::read_only_verdict(true)),
            payment,
            click: None,
        };
        let _waiting = waits.then(|| Waiting::start(self, state));
        let (outcome, why) = crate::mcp::hear_deny_reason(ASK.scope(Arc::new(ask), self.asker.decide(req))).await;
        if outcome.allowed() {
            Ok(())
        } else {
            Err(outcome.refusal(why.as_deref()))
        }
    }

    async fn look(&self, state: &AppState, hands: &mut Hands, tool: &str, args: Map<String, Value>) -> Result<ToolCallResult, String> {
        let (pid, window_id) = (int(&args, "pid")?, int(&args, "window_id")?);
        let app = match pid {
            Some(pid) => hands.apps().await?.into_iter().find(|a| a.pid == pid && pid > 0),
            None => None,
        };
        let target = app.map(|a| Target { bundle_id: a.bundle_id, app_name: Some(a.name), ..Default::default() }).unwrap_or_default();
        let name = target.app_name.as_deref().map(|n| one_line(n, 80));
        let details = json!({
            "kind": "look", "app": name, "bundle_id": target.bundle_id, "action": "look",
            "target_label": null, "window_title": null, "crop_url": null, "always_ask": null,
        });
        let ask = ScreenAsk { look: true, details, ..Default::default() };
        self.allowed(state, tool, Value::Object(args.clone()), ask, None).await?;
        self.in_app(state, name.as_deref());
        let mut send = args;
        match tool {
            // Reads only: never macOS's own prompt, nor a test capture that raises its alert
            "check_permissions" => {
                send.insert("prompt".into(), json!(false));
                send.insert("probe_direct_capture".into(), json!(false));
            }
            // The rows for the bot, the elements for kwant
            "get_window_state" => {
                send.insert("tree_format".into(), json!("both"));
            }
            _ => {}
        }
        let r = hands.ask(tool, Value::Object(send)).await?;
        if let (false, "get_window_state", Some(pid), Some(window_id)) = (r.is_error, tool, pid, window_id) {
            hands.remember(pid, window_id, &r.raw);
        }
        Ok(r)
    }

    async fn act(&self, state: &AppState, hands: &mut Hands, tool: &str, args: Map<String, Value>) -> Result<ToolCallResult, String> {
        let bot = &self.scope.kwant_id;
        let grants = &state.screen_turns.grants;
        let aim = hands.aim(tool, &args).await?;
        if aim.kwant {
            tracing::warn!(kwant = %bot, tool, "refused a screen step in kwant itself");
            return Err(KWANT_TEXT.into());
        }
        let typing = floor::says_typed(tool);
        if let Some(wrong) = typing.then(|| mistyped(tool, &args)).flatten() {
            return Err(wrong);
        }
        let has_urls = args.get("urls").and_then(Value::as_array).is_some_and(|u| !u.is_empty());
        let decision = match (grants.decide(bot, tool, &aim.target), aim.floor) {
            (Decision::Refuse, _) => return Err(format!("{tool} isn't one of kwant's screen tools.")),
            (Decision::AskOnly(why), _) | (_, Some(why)) => Decision::AskOnly(why),
            // A file or an address it opens is its own question, whatever the app may do
            (Decision::Granted, None) if has_urls => Decision::Ask,
            (d, None) => d,
        };
        let app = [&aim.target.app_name, &aim.target.bundle_id].into_iter().flatten().map(|n| one_line(n, 80)).find(|n| !n.is_empty());
        let app_shown = app.clone().unwrap_or_else(|| "an app kwant can’t name".into());
        let hidden = floor::hides_text(&aim.target);
        // What is typed isn't in the arguments the approvals get, so the checks they make on every
        // call's arguments are made here: kwnt's own secret files, and a card number
        if typing && crate::sandbox::credentials::call_touches_kwnt_secrets(&Value::Object(args.clone()), None) {
            tracing::warn!(kwant = %bot, tool, "refused a screen step that names kwnt's secret files");
            return Err(ApprovalOutcome::Denied.refusal(None));
        }
        let text = said(tool, &args);
        let payment = text.as_deref().filter(|_| typing).and_then(crate::mcp::payment_floor::typed_on_screen);
        let mut details = json!({
            "kind": "act",
            "app": app_shown,
            "bundle_id": aim.target.bundle_id,
            "action": action(tool),
            "target_label": aim.label,
            "target_role": aim.target.role,
            "window_title": aim.window,
            "crop_url": null,
            "always_ask": match decision { Decision::AskOnly(why) => Some(why.word()), _ => None },
            "can_always_allow": false,
        });
        if let Decision::AskOnly(why) = decision {
            details["always_ask_reason"] = json!(why.reason());
        }
        match (hidden, &text) {
            (true, Some(t)) => details["secret_len"] = json!(t.chars().count()),
            (false, Some(t)) => details["text"] = json!(t),
            _ => {}
        }
        if has_urls {
            details["urls"] = args["urls"].clone();
        }
        let ask = ScreenAsk {
            look: false,
            granted: decision == Decision::Granted,
            can_always: decision == Decision::Ask && !has_urls,
            details,
            bot: bot.clone(),
            target: aim.target.clone(),
            grants: grants.clone(),
        };
        // A card number asks even in an app that is always allowed
        let granted = ask.granted && payment.is_none();
        self.in_app(state, app.as_deref());
        let asked = Instant::now();
        self.allowed(state, tool, shown_args(tool, &args, &aim, &app_shown), ask, payment).await?;
        // The person answered about what was there then: run it only if it still is
        let mut send = aim.send.clone();
        if tool != "launch_app" && (!granted || asked.elapsed() > STALE_AFTER) {
            let now = hands.aim(tool, &args).await?;
            let safer = |was: bool, is: bool| was || !is;
            if now.kwant || !aim.still(&now) || !safer(floor::hides_text(&aim.target), floor::hides_text(&now.target)) || !safer(aim.floor.is_some(), now.floor.is_some()) {
                return Err(MOVED_TEXT.into());
            }
            send = now.send;
        }
        let r = hands.ask(tool, Value::Object(send)).await?;
        if !r.is_error {
            lock(&self.seen).actions += 1;
            self.tell(state);
        }
        Ok(r)
    }

    async fn run(&self, state: &AppState, tool: &str, args: &Value) -> Result<ToolCallResult, String> {
        let Some(kind) = floor::kind(tool) else {
            return Err(format!("{} isn't one of kwant's screen tools.", one_line(tool, 60)));
        };
        let Some(bin) = super::screen::helper_for(state, &self.scope.kwant_id).await else {
            return Err(OFF_TEXT.into());
        };
        let args = floor::clean_args(tool, args)?;
        let mut hands = self.hands.lock().await;
        hands.open(&bin).await?;
        match kind {
            Kind::Look => self.look(state, &mut hands, tool, args).await,
            Kind::Act => self.act(state, &mut hands, tool, args).await,
        }
    }

    /// One `tools/call`: the text the bot gets, and whether it failed.
    async fn call(&self, state: &AppState, tool: &str, args: &Value) -> (String, bool) {
        let done = tokio::select! {
            biased;
            _ = self.stopped.cancelled() => None,
            r = self.run(state, tool, args) => Some(r),
        };
        match done {
            // The call let go of the helper above, so it ends here, whatever it was doing
            None => {
                self.close().await;
                (STOPPED_TEXT.into(), true)
            }
            Some(Err(text)) => {
                // A helper that stopped answering goes; the next call starts a new one
                if text == NO_ANSWER_TEXT {
                    self.close().await;
                }
                (text, true)
            }
            Some(Ok(r)) => {
                let text = match floor::says_typed(tool) {
                    true => typed_answer(tool, &r),
                    false => crate::mcp::media::finish(&r, "screen", None, tool, self.media.as_deref()).await,
                };
                match effect(&r.raw).filter(|_| floor::kind(tool) == Some(Kind::Act)) {
                    Some((line, failed)) => (format!("{text}\n{line}"), r.is_error || failed),
                    None => (text, r.is_error),
                }
            }
        }
    }
}

/// Says a card waits for the person while it lives; a call that is dropped stops saying it too.
struct Waiting<'a> {
    turn: &'a ScreenTurn,
    state: &'a AppState,
}

impl<'a> Waiting<'a> {
    fn start(turn: &'a ScreenTurn, state: &'a AppState) -> Self {
        lock(&turn.seen).waiting = true;
        turn.tell(state);
        Self { turn, state }
    }
}

impl Drop for Waiting<'_> {
    fn drop(&mut self) {
        lock(&self.turn.seen).waiting = false;
        self.turn.tell(self.state);
    }
}

/// Lets the engine's own question about a screen tool through: [`endpoint`] asks itself, with
/// where the step lands, and a second card for the same step would be noise. Everything else is
/// `inner`'s.
pub struct ScreenPassApprover {
    pub inner: Arc<dyn ToolApprover>,
}

fn screen_call(req: &ToolApprovalRequest) -> bool {
    req.builtin.is_none() && req.server == SCREEN_SERVER_NAME
}

#[async_trait]
impl ToolApprover for ScreenPassApprover {
    async fn approve(&self, req: ToolApprovalRequest) -> bool {
        screen_call(&req) || self.inner.approve(req).await
    }

    async fn decide(&self, req: ToolApprovalRequest) -> ApprovalOutcome {
        if screen_call(&req) {
            return ApprovalOutcome::Allowed;
        }
        self.inner.decide(req).await
    }

    async fn note(&self, req: &ToolApprovalRequest, decision: &'static str, approval_id: Option<&str>) {
        if !screen_call(req) {
            self.inner.note(req, decision, approval_id).await
        }
    }

    fn strict_turn(&self) -> bool {
        self.inner.strict_turn()
    }

    async fn approvals_off(&self, req: &ToolApprovalRequest) -> bool {
        self.inner.approvals_off(req).await
    }

    async fn tier_gate(&self, req: &ToolApprovalRequest) -> Option<String> {
        if screen_call(req) {
            return None;
        }
        self.inner.tier_gate(req).await
    }

    async fn prepush_gate(&self, req: &ToolApprovalRequest) -> Result<PrepushPass, String> {
        self.inner.prepush_gate(req).await
    }

    async fn prepush_use(&self, overrides: &[String]) -> Option<String> {
        self.inner.prepush_use(overrides).await
    }

    async fn decide_granted(&self, req: ToolApprovalRequest, grant: &PrepushGrant) -> ApprovalOutcome {
        self.inner.decide_granted(req, grant).await
    }
}

/// The screen as an MCP server for the turn with `token`.
pub fn server(base_url: &str, token: &str) -> crate::db::models::McpServer {
    crate::db::models::McpServer {
        id: format!("{SCREEN_SERVER_NAME}-builtin"),
        name: SCREEN_SERVER_NAME.into(),
        url: Some(format!("{base_url}/api/mcp/screen")),
        ..super::continuity::self_server(base_url, token)
    }
}

/// Turns that never get the screen, whatever the switches say: ones that only read what they were
/// given (a fresh-eyes review, a watch).
fn off_limits(state: &AppState, scope: &SelfScope) -> bool {
    super::fresh_eyes::refuses(scope.turn_id.as_deref(), SCREEN_SERVER_NAME) || super::missions::watch::is_watch_turn(state, scope)
}

/// Whether the turn of `scope` is offered the screen now.
pub async fn offers(state: &AppState, scope: &SelfScope) -> bool {
    scope.origin.is_some() && !off_limits(state, scope) && super::screen::helper_for(state, &scope.kwant_id).await.is_some()
}

/// Lets the turn with `token` use [`server`], asking through `asker`.
pub fn register(state: &AppState, token: &str, turn_id: &str, scope: &SelfScope, asker: Arc<dyn ToolApprover>, media: Option<Arc<dyn MediaSink>>) {
    let stopped = scope.cancel.as_ref().map(CancellationToken::child_token).unwrap_or_default();
    let turn = ScreenTurn {
        scope: scope.clone(),
        turn_id: turn_id.to_string(),
        started: Instant::now(),
        asker,
        media,
        stopped,
        ended: AtomicBool::new(false),
        given_up: AtomicBool::new(false),
        hands: Mutex::default(),
        seen: StdMutex::default(),
    };
    lock(&state.screen_turns.turns).insert(token.to_string(), Arc::new(turn));
}

/// kwant gives the turn with `token` up: its engine sent nothing for too long, and it isn't started
/// again. Nothing cancels its run then, so this is what makes its end count as a stop.
pub fn gave_up(state: &AppState, token: &str) {
    if let Some(turn) = state.screen_turns.get(token) {
        turn.given_up.store(true, Ordering::SeqCst);
    }
}

/// The turn with `token` ended: so does its helper. The end is told from its own task, so a caller
/// dropped in the middle of this still leaves one that was told.
pub async fn finish(state: &AppState, token: &str) {
    let Some(turn) = lock(&state.screen_turns.turns).remove(token) else { return };
    turn.stopped.cancel();
    let _ = tokio::spawn(end(state.clone(), turn, None)).await;
}

/// How `turn`, already off the list, stops using the screen: its helper closed and, once, the end
/// told. `cut_off` is a turn that was dropped before its own end: its program, still running, stops
/// too. The bot's "Always allow in <App>" goes with a turn that was cut off or stopped (the message
/// box's Stop, a silent turn), and stays when the turn ended by itself. A turn that never used the
/// screen has no end to tell, but a stop takes the "Always allow" there too: its card says "until you
/// press Stop".
async fn end(state: AppState, turn: Arc<ScreenTurn>, cut_off: Option<AbortHandle>) {
    turn.close().await;
    // Read after the close: a call that was on its way has let go of the helper by now
    if !turn.opened() {
        if turn.was_stopped() {
            state.screen_turns.grants.clear(&turn.scope.kwant_id);
        }
        return;
    }
    if let Some(program) = &cut_off {
        program.abort();
    }
    if turn.ended.swap(true, Ordering::SeqCst) {
        return;
    }
    let bot = turn.scope.kwant_id.clone();
    // Last, as in [`stop`], so nothing that was still running can put one back
    let cleared_grants = if cut_off.is_some() || turn.was_stopped() { state.screen_turns.grants.clear(&bot) } else { Vec::new() };
    let _ = state.event_sender.send(RuntimeEvent::ScreenSessionEnded {
        agent_id: bot,
        turn_id: Some(turn.turn_id.clone()),
        reason: "finished".into(),
        cleared_grants,
    });
}

/// Held by a running turn beside its screen session. A turn that reaches its end calls [`finish`]
/// and this does nothing; one dropped before that (a time limit, a panic) ends its session here
/// and, if it used the screen, stops its program, which would run on with nobody watching.
pub struct CutOff<'a> {
    state: &'a AppState,
    token: &'a str,
    program: Option<AbortHandle>,
}

impl<'a> CutOff<'a> {
    pub fn new(state: &'a AppState, token: &'a str) -> Self {
        Self { state, token, program: None }
    }

    /// The task that runs the turn's program now: aborting it kills the program.
    pub fn runs(&mut self, program: AbortHandle) {
        self.program = Some(program);
    }
}

impl Drop for CutOff<'_> {
    fn drop(&mut self) {
        // Whoever takes the turn off the list ends it, so it ends once
        let Some(turn) = lock(&self.state.screen_turns.turns).remove(self.token) else { return };
        turn.stopped.cancel();
        // None before its program started: such a turn can't have used the screen, only been stopped
        let program = self.program.take();
        // At once, not after the helper has closed
        if let (Some(program), true) = (&program, turn.opened()) {
            program.abort();
        }
        // Without a runtime kwant itself is quitting, and the helper goes with it
        if let Ok(runtime) = tokio::runtime::Handle::try_current() {
            runtime.spawn(end(self.state.clone(), turn, program));
        }
    }
}

/// Takes the screen from `bot` now: the helper ends, a waiting card is withdrawn, the runs that
/// used the screen stop, and its "Always allow in <App>" is forgotten. `reason`: `stopped` (the
/// person's Stop) or `switched_off`. Returns whether it was using the screen, and the apps whose
/// grant is gone.
pub async fn stop(state: &AppState, bot: &str, reason: &str) -> (bool, Vec<String>) {
    let turns = state.screen_turns.of_bot(bot);
    let mut using = false;
    for t in &turns {
        let told = t.ended.swap(true, Ordering::SeqCst);
        t.stopped.cancel();
        if t.opened() {
            using |= !told;
            state.turns.cancel(Some(&t.turn_id));
            if let Some(run) = &t.scope.cancel {
                run.cancel();
            }
        }
    }
    for t in &turns {
        t.close().await;
    }
    // Last, so nothing that was still running can put one back
    let cleared = state.screen_turns.grants.clear(bot);
    if using || !cleared.is_empty() {
        tracing::info!(kwant = %bot, reason, "screen control stopped");
        let _ = state.event_sender.send(RuntimeEvent::ScreenSessionEnded {
            agent_id: bot.to_string(),
            turn_id: None,
            reason: reason.to_string(),
            cleared_grants: cleared.clone(),
        });
    }
    (using, cleared)
}

/// [`stop`] for every bot: the person turned screen control off.
pub async fn stop_all(state: &AppState, reason: &str) {
    for bot in state.screen_turns.bots() {
        stop(state, &bot, reason).await;
    }
}

/// "Always allow in <App>" on a card whose turn had stopped waiting: the same grant, for the app
/// that card named, if it offered one and the bot still has the screen.
pub async fn late_always_allow(state: &AppState, bot: &str, details: &Value) {
    let card = &details["screen"];
    if card["kind"] != "act" || card["can_always_allow"] != true || super::screen::helper_for(state, bot).await.is_none() {
        return;
    }
    let target = Target { bundle_id: text_of(&card["bundle_id"]), app_name: text_of(&card["app"]), ..Default::default() };
    state.screen_turns.grants.allow_in_app(bot, &target);
}

/// The resumed turn's prompt after a late Allow of a screen step. The card has no ids (they are
/// stale by now), so the bot looks first.
pub fn late_prompt(tool: &str, arguments: &str) -> String {
    // What was typed isn't kept, so kwant can't tell that the next one is the same
    let next = match floor::typing_tool(tool) {
        Some(_) => "the person gets a fresh card, since kwant doesn't keep what was to be typed",
        None => "it runs once without a new card if it is still the same",
    };
    format!(
        "[The person allowed a screen step you asked for earlier]\nTool: {tool}\nStep: {arguments}\n\n\
Your earlier turn ended before they answered. Find the window again and read it, then do this same step ({next}), \
and continue the task from where you stopped."
    )
}

/// The turn Retry starts on an expired card of a screen step.
pub fn retry_prompt(tool: &str, arguments: &str) -> String {
    format!(
        "[The person pressed Retry on a screen step that waited too long for their OK]\nTool: {tool}\nStep: {arguments}\n\n\
Nobody answered the approval card in time, so this step never ran. Find the window again and read it, then do this same step; \
the person gets a fresh card to answer. Then continue the task from where you stopped."
    )
}

async fn tool_list(state: &AppState, turn: &ScreenTurn) -> Result<Vec<Value>, String> {
    let Some(bin) = super::screen::helper_for(state, &turn.scope.kwant_id).await else {
        return Ok(Vec::new());
    };
    if let Some((_, tools)) = lock(&state.screen_turns.tools).as_ref().filter(|(p, _)| *p == bin) {
        return Ok(tools.clone());
    }
    let mut hands = turn.hands.lock().await;
    hands.open(&bin).await?;
    let Some(client) = &hands.client else { return Err(NOT_STARTED_TEXT.into()) };
    let tools: Vec<Value> = client
        .list_tools()
        .await
        .map_err(|e| {
            tracing::warn!(error = %e, "the screen helper didn't list its tools");
            NO_ANSWER_TEXT.to_string()
        })?
        .iter()
        .filter_map(offered)
        .collect();
    *lock(&state.screen_turns.tools) = Some((bin, tools.clone()));
    Ok(tools)
}

/// `POST /api/mcp/screen`: the turn's screen tools, by the turn's own token.
pub async fn endpoint(State(state): State<AppState>, headers: HeaderMap, Json(msg): Json<Value>) -> Response {
    let Some(turn) = bearer(&headers).and_then(|t| state.screen_turns.get(t)) else {
        return StatusCode::UNAUTHORIZED.into_response();
    };
    let Some(id) = msg.get("id").cloned() else {
        return StatusCode::ACCEPTED.into_response(); // notification
    };
    match msg["method"].as_str().unwrap_or("") {
        "initialize" => rpc_result(
            id,
            json!({
                "protocolVersion": msg["params"]["protocolVersion"].as_str().unwrap_or(crate::mcp::client::PROTOCOL_VERSION),
                "capabilities": {"tools": {}},
                "serverInfo": {"name": SCREEN_SERVER_NAME, "version": env!("CARGO_PKG_VERSION")},
            }),
        ),
        "ping" => rpc_result(id, json!({})),
        "tools/list" => {
            if turn.stopped.is_cancelled() || off_limits(&state, &turn.scope) {
                return rpc_result(id, json!({"tools": []}));
            }
            match tool_list(&state, &turn).await {
                Ok(tools) => rpc_result(id, json!({ "tools": tools })),
                Err(why) => rpc_error(id, -32000, &why),
            }
        }
        "tools/call" => {
            let tool = msg["params"]["name"].as_str().unwrap_or("");
            if off_limits(&state, &turn.scope) {
                return tool_text(id, OFF_TEXT, true);
            }
            let (text, is_error) = turn.call(&state, tool, &msg["params"]["arguments"]).await;
            super::watchdog::saw_result(&turn.turn_id, &format!("mcp__{SCREEN_SERVER_NAME}__{tool}"), &text);
            tool_text(id, text, is_error)
        }
        _ => rpc_error(id, -32601, "method not found"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn map(v: Value) -> Map<String, Value> {
        v.as_object().cloned().unwrap_or_default()
    }

    #[test]
    fn another_apps_names_stay_on_one_line_and_hide_nothing() {
        assert_eq!(one_line("  Save\n\tas…  ", 40), "Save as…");
        assert_eq!(one_line("Cancel\u{202E}yaP\u{200B}", 40), "CancelyaP");
        assert_eq!(one_line("abcdef", 3), "abc…");
        assert_eq!(one_line("žšč", 3), "žšč");
    }

    #[test]
    fn a_card_says_what_is_typed_pressed_or_picked() {
        let s = |tool: &str, args: Value| said(tool, &map(args));
        assert_eq!(s("type_text", json!({"text": "a\nb"})).as_deref(), Some("a\nb"));
        assert_eq!(s("press_key", json!({"key": "s", "modifiers": ["cmd"]})).as_deref(), Some("cmd+s"));
        assert_eq!(s("hotkey", json!({"keys": ["cmd", "s"]})).as_deref(), Some("cmd+s"));
        assert_eq!(s("invoke_menu", json!({"path": ["File", "Save"]})).as_deref(), Some("File › Save"));
        assert_eq!(s("set_value", json!({"value": 4})).as_deref(), Some("4"));
        assert_eq!(s("click", json!({"x": 1})), None);
    }

    #[test]
    fn what_is_typed_leaves_only_its_length_and_never_matches_another_call() {
        let args = map(json!({"pid": 1, "element_token": "s:1", "text": "hunter2"}));
        let aim = Aim { label: Some("Password".into()), ..Default::default() };
        let (mut a, b) = (shown_args("type_text", &args, &aim, "Notes"), shown_args("type_text", &args, &aim, "Notes"));
        assert_ne!(a, b);
        assert!(a.as_object_mut().unwrap().remove("call").is_some());
        assert_eq!(a, json!({"hidden": "7 characters", "app": "Notes", "target": {"label": "Password", "role": null}}));
        for (tool, args) in [
            ("set_value", json!({"element_token": "s:1", "value": "hunter2"})),
            ("press_key", json!({"pid": 1, "key": "hunter2", "modifiers": ["hunter2"]})),
            ("hotkey", json!({"pid": 1, "keys": ["cmd", "hunter2"]})),
        ] {
            let shown = shown_args(tool, &map(args), &aim, "Notes");
            assert!(!shown.to_string().contains("hunter2") && shown["hidden"].is_string(), "{shown}");
        }
        // Nothing to name it by: its token keeps two such controls apart
        let bare = shown_args("click", &map(json!({"element_token": "s:1"})), &Aim::default(), "Notes");
        assert_eq!(bare, json!({"app": "Notes", "element": "s:1"}));
    }

    #[test]
    fn a_saved_card_has_only_the_length_of_what_is_typed() {
        let card = json!({"arguments": {"hidden": "7 characters", "call": "1"}, "screen": {"app": "Notes", "text": "hunter2"}});
        assert_eq!(kept_details("type_text", &card), json!({"arguments": {"hidden": "7 characters"}, "screen": {"app": "Notes", "text_len": 7}}));
        let menu = json!({"screen": {"text": "File › Save"}});
        assert_eq!(kept_details("invoke_menu", &menu), menu, "a menu's name isn't typed");
        assert_eq!(kept_details("type_text", &json!({})), json!({}));
    }

    #[test]
    fn a_typing_steps_answer_never_repeats_what_was_typed() {
        let answer = |tool: &str, raw: Value, is_error: bool| typed_answer(tool, &ToolCallResult { text: "Pressed hunter2 on pid 7.".into(), is_error, raw });
        for tool in ["type_text", "set_value", "press_key", "hotkey"] {
            for failed in [false, true] {
                let said = answer(tool, json!({"structuredContent": {"refusal": {"code": "hunter2", "message": "hunter2"}}}), failed);
                assert!(!said.contains("hunter2") && !said.is_empty(), "{tool}: {said}");
            }
        }
        let stale = answer("type_text", json!({"structuredContent": {"refusal": {"code": "stale_element_token"}}}), true);
        assert!(stale.contains("stale_element_token"), "{stale}");
    }

    #[test]
    fn a_typing_steps_card_can_show_all_of_it() {
        let wrong = |tool: &str, args: Value| mistyped(tool, &map(args));
        for (tool, args) in [
            ("type_text", json!({"text": ["a"]})),
            ("type_text", json!({})),
            ("type_text", json!({"text": ""})),
            ("press_key", json!({"key": {"a": 1}})),
            ("press_key", json!({"key": "a", "modifiers": "cmd"})),
            ("hotkey", json!({"keys": ["cmd", 4]})),
            ("hotkey", json!({"keys": []})),
            ("set_value", json!({"value": ["a"]})),
            ("set_value", json!({})),
        ] {
            assert!(wrong(tool, args.clone()).is_some(), "{tool} {args}");
        }
        for (tool, args) in [
            ("type_text", json!({"text": "a"})),
            ("press_key", json!({"key": "a", "modifiers": ["cmd"]})),
            ("hotkey", json!({"keys": ["cmd", "s"]})),
            ("set_value", json!({"value": 4})),
            ("set_value", json!({"value": true})),
            ("set_value", json!({"value": ""})),
        ] {
            assert_eq!(wrong(tool, args.clone()), None, "{tool} {args}");
        }
    }

    #[test]
    fn a_control_that_only_looks_the_same_is_another_place() {
        let ok = Aim {
            target: Target { bundle_id: Some("com.apple.TextEdit".into()), role: Some("AXButton".into()), ..Default::default() },
            pid: Some(11),
            window_id: Some(1),
            token: Some("s1:1".into()),
            window: Some("Letter".into()),
            label: Some("OK".into()),
            ..Default::default()
        };
        assert!(ok.still(&ok.clone()));
        for other in [
            Aim { window_id: Some(2), ..ok.clone() },
            Aim { token: Some("s2:1".into()), ..ok.clone() },
            Aim { window: Some("Delete everything?".into()), ..ok.clone() },
            Aim { target: Target { role: Some("AXLink".into()), ..ok.target.clone() }, ..ok.clone() },
            Aim { label: Some("Delete".into()), ..ok.clone() },
            Aim { pid: Some(12), ..ok.clone() },
            Aim { front: vec![(3, "New".into())], ..ok.clone() },
        ] {
            assert!(!ok.still(&other), "{other:?}");
        }
        let w = |id: i64, z: Option<i64>| Window { id, z, ..Default::default() };
        assert_eq!(front(&[w(1, Some(0)), w(2, Some(1)), w(3, None)]), vec![(2, String::new())]);
        assert_eq!(front(&[w(9, None), w(4, None)]), vec![(4, String::new()), (9, String::new())], "no order to go by: any new window is a change");
    }

    #[test]
    fn only_a_confirmed_effect_is_silent() {
        let e = |word: &str| effect(&json!({"structuredContent": {"effect": word}}));
        assert_eq!(e("confirmed"), None);
        assert!(e("refused").is_some_and(|(_, failed)| failed));
        assert!(e("suspected_noop").is_some_and(|(_, failed)| !failed));
        assert_eq!(effect(&json!({})), None);
    }

    #[test]
    fn a_screen_call_that_didnt_come_through_the_endpoint_only_asks_once() {
        let req = ToolApprovalRequest {
            kwant_id: "k".into(),
            kwant_name: "k".into(),
            turn_id: "t".into(),
            tool_name: "mcp__kwnt_screen__click".into(),
            server: SCREEN_SERVER_NAME.into(),
            tool: "click".into(),
            arguments: json!({}),
            builtin: None,
            smart: None,
            payment: None,
            click: None,
        };
        let ask = asking(&req).expect("a screen call");
        assert!(ask.is_act() && !ask.granted && !ask.can_always);
        assert!(asking(&ToolApprovalRequest { server: "github".into(), ..req }).is_none());
    }

    #[test]
    fn every_offered_tool_has_kwants_own_words() {
        for tool in floor::LOOK.iter().chain(floor::ACT) {
            assert!(!about(tool).is_empty(), "{tool}");
        }
    }
}
