//! Screen control's floor (screen-control S3b, s3-brief.md decisions 5 and 6): which of the screen
//! helper's tools a bot gets at all, which of them ask, and where "Always allow in <App>" is never
//! offered.
//!
//! - Only the tools in [`LOOK`] and [`ACT`] exist for a bot; every other helper tool is hidden
//!   and refused (`run_script` and `run_steps` batch actions the floor can't see one by one;
//!   browser, install, update, config, recording, replay and `kill_app` are out in v1).
//! - Looking follows the bot's normal approval mode. Acting always asks unless the person chose
//!   "Always allow in <App>" for that bot in this session, which lasts until Stop or until kwant
//!   quits (in memory only, never saved).
//! - Acting in System Settings, Keychain Access, a terminal or a password manager, typing into a
//!   password field (or where kwant can't tell whether it is one), and acting in an app kwant
//!   can't name always ask, with no Always allow, approvals off included.
//! - A bot never acts on kwant itself ([`is_kwant`]): it could press Allow on its own card.
//! - A tool takes only the arguments in [`args_of`]; anything else is refused. Left out on
//!   purpose: writing files, whole-desktop scope, debug ports, launch arguments and bringing a
//!   window to the front.
//! - What a bot types or presses is never kept ([`hide_typed`]), in any app: kwant can't always tell
//!   which field is open.
//!
//! This module only decides; `server::screen_tools` asks it and `server::mcp_runtime` shows the
//! card.

use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap};
use std::sync::Mutex;

use serde_json::{Map, Value};

/// Tools that only read the screen.
pub const LOOK: &[&str] = &[
    "list_apps",
    "list_windows",
    "get_window_state",
    "get_desktop_state",
    "get_screen_size",
    "zoom",
    "check_permissions",
    "verify_state",
];

/// Tools that act on the screen.
pub const ACT: &[&str] = &[
    "launch_app",
    "click",
    "double_click",
    "right_click",
    "type_text",
    "press_key",
    "hotkey",
    "scroll",
    "drag",
    "set_value",
    "invoke_menu",
    "set_window_frame",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Look,
    Act,
}

/// What a helper tool is to kwant; `None`: hidden from the bot and refused if called.
pub fn kind(tool: &str) -> Option<Kind> {
    if LOOK.contains(&tool) {
        Some(Kind::Look)
    } else if ACT.contains(&tool) {
        Some(Kind::Act)
    } else {
        None
    }
}

/// The arguments a bot may give `tool`, of those the pinned helper takes. Empty: none. A click has no
/// `modifier`: the helper takes one only in the foreground, which kwant doesn't offer.
pub fn args_of(tool: &str) -> &'static [&'static str] {
    match tool {
        "list_windows" => &["pid", "app", "on_screen_only"],
        "get_window_state" => &["pid", "window_id", "query", "include_screenshot", "max_elements", "max_depth"],
        "zoom" => &["pid", "window_id", "x1", "y1", "x2", "y2"],
        "verify_state" => &["pid", "window_id", "expect", "timeout_ms", "stable_samples", "include_screenshot"],
        "launch_app" => &["bundle_id", "name", "urls"],
        "click" => &[
            "pid", "window_id", "element_token", "capture_id", "x", "y", "action", "button", "count", "from_zoom",
        ],
        "double_click" => &["pid", "window_id", "element_token", "x", "y"],
        "right_click" => &["pid", "window_id", "element_token", "x", "y"],
        "type_text" => &["pid", "window_id", "element_token", "x", "y", "text", "literal", "delay_ms"],
        "press_key" => &["pid", "window_id", "element_token", "x", "y", "key", "modifiers"],
        "hotkey" => &["pid", "window_id", "element_token", "x", "y", "keys"],
        "scroll" => &["pid", "window_id", "element_token", "x", "y", "direction", "by", "amount"],
        "drag" => &[
            "pid", "window_id", "from_x", "from_y", "to_x", "to_y", "duration_ms", "steps", "modifier", "button", "from_zoom",
        ],
        "set_value" => &["pid", "window_id", "element_token", "value"],
        "invoke_menu" => &["pid", "window_id", "path"],
        "set_window_frame" => &["pid", "window_id", "x", "y", "width", "height"],
        _ => &[],
    }
}

/// The most a call's arguments may hold, as JSON: a card has to show all of it.
const MAX_ARGS_BYTES: usize = 32 * 1024;

/// A bot's arguments for `tool`, refused (with what to tell the bot) when they aren't an object,
/// are too long, or hold anything [`args_of`] doesn't list.
pub fn clean_args(tool: &str, args: &Value) -> Result<Map<String, Value>, String> {
    let map = match args {
        Value::Null => return Ok(Map::new()),
        Value::Object(m) => m,
        _ => return Err(format!("{tool}: send the arguments as an object.")),
    };
    let allowed = args_of(tool);
    if let Some(key) = map.keys().find(|k| !allowed.contains(&k.as_str())) {
        let key: String = key.chars().take(40).collect();
        let takes = if allowed.is_empty() { "no arguments".to_string() } else { allowed.join(", ") };
        return Err(format!("{tool} doesn't take “{key}” in kwant. It takes: {takes}."));
    }
    if args.to_string().len() > MAX_ARGS_BYTES {
        return Err(format!("{tool}: that is too much for one step. Split it into smaller ones."));
    }
    Ok(map.iter().filter(|(_, v)| !v.is_null()).map(|(k, v)| (k.clone(), v.clone())).collect())
}

/// Whether `tool` sends keys to whatever has the keyboard when it names no element.
pub fn types(tool: &str) -> bool {
    matches!(tool, "type_text" | "press_key" | "hotkey")
}

/// Whether `tool`'s arguments say what is typed or pressed. That is never kept or sent on.
pub fn says_typed(tool: &str) -> bool {
    types(tool) || tool == "set_value"
}

/// What stands where typed text or keys were taken out.
pub const TYPED_NOT_KEPT: &str = "what was typed isn't kept";

/// The arguments of a [`says_typed`] tool that are kept: where it lands. A list of what stays, so a
/// misspelt `text` goes too.
const KEPT_WHEN_TYPING: &[&str] = &["pid", "window_id", "element_token", "x", "y", "literal", "delay_ms"];

/// `args` of a [`says_typed`] tool without what is typed or pressed.
pub fn without_typed(args: &Map<String, Value>) -> Map<String, Value> {
    args.iter().filter(|(k, _)| KEPT_WHEN_TYPING.contains(&k.as_str())).map(|(k, v)| (k.clone(), v.clone())).collect()
}

/// The [`says_typed`] tool that `name` is, as any engine spells a screen tool:
/// `mcp__kwnt_screen__type_text`, `mcp__kwnt__kwnt_screen__type_text` (the gateway),
/// `kwnt__kwnt_screen-type_text` (grok). `None` for every other tool, another server's `type_text`
/// included.
pub fn typing_tool(name: &str) -> Option<&str> {
    let (_, tool) = name.rsplit_once(super::SCREEN_SERVER_NAME)?;
    // grok numbers a name that is taken: `…-type_text-2`
    let tool = tool.trim_start_matches(|c: char| !c.is_ascii_alphabetic()).trim_end_matches(|c: char| !c.is_ascii_alphabetic());
    says_typed(tool).then_some(tool)
}

/// A tool call's arguments as kwant may save or send them: for a screen tool that types or presses,
/// without the text and the keys. Every place that keeps or passes on an engine's raw arguments
/// goes through here (the saved reply's calls, a running turn's steps, the live events).
pub fn hide_typed<'a>(name: &str, args: &'a Value) -> Cow<'a, Value> {
    if typing_tool(name).is_some() {
        return Cow::Owned(hidden_args(args));
    }
    // grok calls an MCP tool through `use_tool`: {"tool_name": …, "tool_input": {…}}
    if name.rsplit("__").next() == Some("use_tool") {
        match args["tool_name"].as_str() {
            Some(tool) if typing_tool(tool).is_some() => {
                return Cow::Owned(serde_json::json!({"tool_name": tool, "tool_input": hidden_args(&args["tool_input"])}));
            }
            Some(_) => {}
            // Cut short or in a shape kwant doesn't know: nothing of it is kept
            None if args.to_string().contains(super::SCREEN_SERVER_NAME) => return Cow::Owned(TYPED_NOT_KEPT.into()),
            None => {}
        }
    }
    Cow::Borrowed(args)
}

fn hidden_args(args: &Value) -> Value {
    if !args.is_null() {
        return args.clone();
    }
    match args {
        Value::Null => Value::Null,
        Value::Object(map) => {
            let mut kept = without_typed(map);
            if kept.len() < map.len() {
                kept.insert("hidden".into(), TYPED_NOT_KEPT.into());
            }
            Value::Object(kept)
        }
        // An engine's cut or broken JSON, as text
        _ => TYPED_NOT_KEPT.into(),
    }
}

/// The kinds of app where acting always asks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Protected {
    SystemSettings,
    Keychain,
    Terminal,
    PasswordManager,
}

/// Those apps by bundle id (exact, case-insensitive).
const ALWAYS_ASK_BUNDLES: &[(Protected, &[&str])] = &[
    (Protected::SystemSettings, &["com.apple.systempreferences", "com.apple.settings", "com.apple.preferences"]),
    (Protected::Keychain, &["com.apple.keychainaccess"]),
    (
        Protected::Terminal,
        &[
            "com.apple.terminal",
            "com.googlecode.iterm2",
            "dev.warp.warp-stable",
            "dev.warp.warp",
            "net.kovidgoyal.kitty",
            "org.alacritty",
            "io.alacritty",
            "com.mitchellh.ghostty",
            "co.zeit.hyper",
            "org.tabby",
            "com.github.wez.wezterm",
            "dev.commandline.waveterm",
        ],
    ),
    (
        Protected::PasswordManager,
        &[
            "com.apple.passwords",
            "com.1password.1password",
            "com.agilebits.onepassword7",
            "com.agilebits.onepassword-osx",
            "com.bitwarden.desktop",
            "com.lastpass.lastpass",
            "com.dashlane.dashlanephonefinal",
            "com.dashlane.dashlane",
            "org.keepassxc.keepassxc",
            "com.keepersecurity.passwordmanager",
            "com.callpod.keepermac",
            "com.nordpass.macos.nordpass",
            "com.proton.pass",
            "me.proton.pass.electron",
            "com.enpass.enpass-6",
            "in.sinew.enpass-desktop",
            "com.roboform.roboform",
            "com.strongbox.mac",
        ],
    ),
];

/// The same apps by name, for when only a name is known (whole name, case-insensitive). A
/// launch by name and an app that reports no bundle id are matched here.
const ALWAYS_ASK_NAMES: &[(Protected, &[&str])] = &[
    (Protected::SystemSettings, &["system settings", "system preferences"]),
    (Protected::Keychain, &["keychain access"]),
    (
        Protected::Terminal,
        &["terminal", "iterm", "iterm2", "warp", "kitty", "alacritty", "ghostty", "hyper", "tabby", "wezterm", "wave"],
    ),
    (
        Protected::PasswordManager,
        &[
            "passwords",
            "1password",
            "1password 7",
            "bitwarden",
            "lastpass",
            "dashlane",
            "keepassxc",
            "keeper password manager",
            "nordpass",
            "proton pass",
            "enpass",
            "roboform",
            "strongbox",
        ],
    ),
];

/// Accessibility roles and subroles of a password field.
const SECURE_ROLES: &[&str] = &["AXSecureTextField"];

/// What kwant knows about where an act lands.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Target {
    pub bundle_id: Option<String>,
    pub app_name: Option<String>,
    /// The target element's role and subrole, when the act names an element.
    pub role: Option<String>,
    pub subrole: Option<String>,
}

impl Target {
    /// The key "Always allow in <App>" is kept under: the bundle id, else the name, lowercased.
    pub fn app_key(&self) -> Option<String> {
        let clean = |s: &Option<String>| s.as_deref().map(str::trim).filter(|s| !s.is_empty()).map(str::to_lowercase);
        clean(&self.bundle_id).map(|b| format!("bundle:{b}")).or_else(|| clean(&self.app_name).map(|n| format!("name:{n}")))
    }
}

/// Why an act always asks, with no Always allow. Product copy is Mira's (design.md §4).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AlwaysAsk {
    /// Typing into, or setting, a password field.
    PasswordField,
    /// System Settings, Keychain Access, a terminal or a password manager.
    ProtectedApp(Protected),
    /// kwant couldn't tell which app it lands in.
    UnknownApp,
    /// Typing that names no element, where kwant couldn't tell whether a password field is open
    /// (`server::screen_tools` looks; [`always_ask`] never says this one).
    UnreadField,
}

impl AlwaysAsk {
    pub fn reason(self) -> &'static str {
        match self {
            AlwaysAsk::PasswordField => "Typing into a password field always asks. Always allow isn’t offered for it.",
            AlwaysAsk::ProtectedApp(_) => {
                "System Settings, Keychain Access, terminals and password managers always ask. Always allow isn’t offered for them."
            }
            AlwaysAsk::UnknownApp => "kwant couldn’t tell which app this lands in, so it asks. Always allow isn’t offered.",
            AlwaysAsk::UnreadField => {
                "kwant couldn’t tell whether this types into a password field, so it asks. Always allow isn’t offered."
            }
        }
    }

    /// The card's `always_ask` value (design.md).
    pub fn word(self) -> &'static str {
        match self {
            AlwaysAsk::PasswordField => "password_field",
            AlwaysAsk::ProtectedApp(Protected::SystemSettings) => "system_settings",
            AlwaysAsk::ProtectedApp(Protected::Keychain) => "keychain",
            AlwaysAsk::ProtectedApp(Protected::Terminal) => "terminal",
            AlwaysAsk::ProtectedApp(Protected::PasswordManager) => "password_manager",
            AlwaysAsk::UnknownApp => "unknown_app",
            AlwaysAsk::UnreadField => "unknown_field",
        }
    }
}

/// Which kind of always-ask app `t` is, by its bundle id or its name.
fn protected(t: &Target) -> Option<Protected> {
    let bundle = t.bundle_id.as_deref().map(|b| b.trim().to_lowercase());
    let name = t.app_name.as_deref().map(plain_name);
    let find = |table: &[(Protected, &[&str])], what: &str| table.iter().find(|(_, ids)| ids.contains(&what)).map(|(p, _)| *p);
    bundle.and_then(|b| find(ALWAYS_ASK_BUNDLES, &b)).or_else(|| name.and_then(|n| find(ALWAYS_ASK_NAMES, &n)))
}

fn plain_name(name: &str) -> String {
    name.trim().trim_end_matches(".app").to_lowercase()
}

/// kwant's own Mac app, and what its page is titled in a browser (`frontend/index.html`).
const KWANT_BUNDLE: &str = "si.kwant.mac";
const KWANT_PAGE: &str = "kwant: your team of ai bots";

/// Whether `t` is kwant's own app. A bot never acts there, whatever the person allowed.
pub fn is_kwant(t: &Target) -> bool {
    t.bundle_id.as_deref().is_some_and(|b| b.trim().eq_ignore_ascii_case(KWANT_BUNDLE))
        || t.app_name.as_deref().is_some_and(|n| matches!(plain_name(n).as_str(), "kwant" | "kwnt"))
}

/// Whether a window with this title shows kwant's page (in any browser).
pub fn is_kwant_window(title: &str) -> bool {
    title.to_lowercase().contains(KWANT_PAGE)
}

/// Whether what `t` is given stays off the card and out of the records (only its length is kept):
/// a password field, Keychain Access or a password manager.
pub fn hides_text(t: &Target) -> bool {
    is_password_field(t) || matches!(protected(t), Some(Protected::Keychain | Protected::PasswordManager))
}

pub fn is_password_field(t: &Target) -> bool {
    [&t.role, &t.subrole].iter().any(|r| r.as_deref().is_some_and(|r| SECURE_ROLES.iter().any(|s| s.eq_ignore_ascii_case(r.trim()))))
}

/// The floor for one act (`None` for a look): when it always asks, and why.
pub fn always_ask(tool: &str, target: &Target) -> Option<AlwaysAsk> {
    if kind(tool) != Some(Kind::Act) {
        return None;
    }
    if let Some(kind) = protected(target) {
        Some(AlwaysAsk::ProtectedApp(kind))
    } else if is_password_field(target) {
        Some(AlwaysAsk::PasswordField)
    } else if target.app_key().is_none() {
        Some(AlwaysAsk::UnknownApp)
    } else {
        None
    }
}

/// What the runtime does with one call.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decision {
    /// Not a screen tool kwant offers: refuse, never run.
    Refuse,
    /// A look: the bot's normal approval mode decides.
    Normal,
    /// An act covered by this session's "Always allow in <App>" for this bot: runs.
    Granted,
    /// An act: the card, offering "Always allow in <App>".
    Ask,
    /// An act on the floor: the card, every approval mode, no Always allow.
    AskOnly(AlwaysAsk),
}

/// This session's "Always allow in <App>": bot id → app key → the app's name. In memory only (one per
/// kwant run, in `AppState`), so quitting kwant forgets them all.
#[derive(Default)]
pub struct Grants(Mutex<HashMap<String, BTreeMap<String, String>>>);

impl Grants {
    fn map(&self) -> std::sync::MutexGuard<'_, HashMap<String, BTreeMap<String, String>>> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn granted(&self, bot: &str, app_key: &str) -> bool {
        self.map().get(bot).is_some_and(|apps| apps.contains_key(app_key))
    }

    /// The decision for `tool` on `target` by `bot`.
    pub fn decide(&self, bot: &str, tool: &str, target: &Target) -> Decision {
        match kind(tool) {
            None => Decision::Refuse,
            Some(Kind::Look) => Decision::Normal,
            Some(Kind::Act) => {
                if let Some(why) = always_ask(tool, target) {
                    Decision::AskOnly(why)
                } else if target.app_key().is_some_and(|app| self.granted(bot, &app)) {
                    Decision::Granted
                } else {
                    Decision::Ask
                }
            }
        }
    }

    /// Keeps "Always allow in <App>" for `bot` until Stop or quit. Refused (false) where the
    /// floor never offers it.
    pub fn allow_in_app(&self, bot: &str, target: &Target) -> bool {
        if bot.is_empty() || protected(target).is_some() || is_password_field(target) || is_kwant(target) {
            return false;
        }
        let Some(app) = target.app_key() else { return false };
        let shown = [&target.app_name, &target.bundle_id].into_iter().flatten().map(|s| s.trim()).find(|s| !s.is_empty());
        let name = shown.unwrap_or_default().to_string();
        self.map().entry(bot.to_string()).or_default().insert(app, name);
        true
    }

    /// Stop: forgets every "Always allow in <App>" of `bot`. Returns the apps' names, for
    /// the "is cleared" line.
    pub fn clear(&self, bot: &str) -> Vec<String> {
        self.map().remove(bot).map(|apps| apps.into_values().collect()).unwrap_or_default()
    }

    /// The bots that have any.
    pub fn bots(&self) -> Vec<String> {
        self.map().keys().cloned().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app(bundle: &str, name: &str) -> Target {
        Target { bundle_id: Some(bundle.into()), app_name: Some(name.into()), ..Default::default() }
    }

    #[test]
    fn only_the_listed_tools_exist() {
        for t in LOOK {
            assert_eq!(kind(t), Some(Kind::Look), "{t}");
        }
        for t in ACT {
            assert_eq!(kind(t), Some(Kind::Act), "{t}");
        }
        for t in [
            "run_script",
            "run_steps",
            "browser_click",
            "browser_navigate",
            "check_for_update",
            "replay_trajectory",
            "install_extension",
            "install_ffmpeg",
            "set_config",
            "start_recording",
            "stop_recording",
            "kill_app",
            "Click",
            " click",
            "",
        ] {
            assert_eq!(kind(t), None, "{t}");
            assert_eq!(Grants::default().decide("b1", t, &app("com.apple.TextEdit", "TextEdit")), Decision::Refuse, "{t}");
        }
        assert!(LOOK.iter().all(|t| !ACT.contains(t)));
    }

    #[test]
    fn looking_follows_the_bots_mode_even_in_protected_apps() {
        for t in LOOK {
            assert_eq!(Grants::default().decide("b1", t, &app("com.apple.Terminal", "Terminal")), Decision::Normal);
            assert_eq!(Grants::default().decide("b1", t, &Target::default()), Decision::Normal);
        }
    }

    #[test]
    fn acting_asks_and_offers_always_allow_in_that_app() {
        let g = Grants::default();
        let bot = "acting_asks";
        let te = app("com.apple.TextEdit", "TextEdit");
        assert_eq!(g.decide(bot, "click", &te), Decision::Ask);
        assert!(g.allow_in_app(bot, &te));
        assert_eq!(g.decide(bot, "click", &te), Decision::Granted);
        assert_eq!(g.decide(bot, "type_text", &te), Decision::Granted, "any act in that app");
        assert_eq!(g.decide(bot, "click", &app("com.apple.Notes", "Notes")), Decision::Ask, "only that app");
        assert_eq!(g.decide("someone_else", "click", &te), Decision::Ask, "only that bot");
        assert_eq!(g.clear(bot), ["TextEdit"]);
        assert_eq!(g.decide(bot, "click", &te), Decision::Ask, "Stop clears it");
        assert!(g.clear(bot).is_empty());
    }

    #[test]
    fn the_same_app_by_bundle_id_in_any_case() {
        let g = Grants::default();
        let bot = "same_app_case";
        assert!(g.allow_in_app(bot, &app("com.apple.TextEdit", "TextEdit")));
        assert_eq!(g.decide(bot, "click", &app("COM.APPLE.TEXTEDIT", "Something else")), Decision::Granted);
        g.clear(bot);
    }

    #[test]
    fn protected_apps_always_ask_with_no_always_allow() {
        let g = Grants::default();
        let bot = "protected";
        let cases = [
            (Protected::SystemSettings, app("com.apple.systempreferences", "System Settings")),
            (Protected::Keychain, app("com.apple.keychainaccess", "Keychain Access")),
            (Protected::Terminal, app("com.apple.Terminal", "Terminal")),
            (Protected::Terminal, app("com.googlecode.iterm2", "iTerm2")),
            (Protected::Terminal, app("com.mitchellh.ghostty", "Ghostty")),
            (Protected::PasswordManager, app("com.1password.1password", "1Password")),
            (Protected::PasswordManager, app("com.bitwarden.desktop", "Bitwarden")),
            (Protected::PasswordManager, app("com.apple.Passwords", "Passwords")),
            (Protected::Terminal, Target { app_name: Some("Terminal.app".into()), ..Default::default() }),
            (Protected::SystemSettings, Target { app_name: Some(" system settings ".into()), ..Default::default() }),
            // a renamed bundle still matches by id, a new id still matches by name
            (Protected::Terminal, app("com.apple.Terminal", "Shell")),
            (Protected::PasswordManager, app("com.example.unknown", "KeePassXC")),
        ];
        for (kind, t) in cases {
            for tool in ACT {
                assert_eq!(g.decide(bot, tool, &t), Decision::AskOnly(AlwaysAsk::ProtectedApp(kind)), "{tool} {t:?}");
            }
            assert!(!g.allow_in_app(bot, &t), "{t:?}");
        }
        assert!(g.clear(bot).is_empty());
    }

    #[test]
    fn a_password_field_always_asks_in_any_app() {
        let g = Grants::default();
        let bot = "password_field";
        let mut field = app("com.apple.Safari", "Safari");
        assert!(g.allow_in_app(bot, &field));
        field.subrole = Some("AXSecureTextField".into());
        for tool in ["type_text", "set_value", "click", "press_key"] {
            assert_eq!(g.decide(bot, tool, &field), Decision::AskOnly(AlwaysAsk::PasswordField), "{tool}: Always allow in Safari doesn't cover it");
        }
        assert!(!g.allow_in_app(bot, &field));
        let by_role = Target { role: Some("axsecuretextfield".into()), ..app("com.apple.Safari", "Safari") };
        assert_eq!(g.decide(bot, "type_text", &by_role), Decision::AskOnly(AlwaysAsk::PasswordField));
        let plain = Target { role: Some("AXTextField".into()), ..app("com.apple.Safari", "Safari") };
        assert_eq!(g.decide(bot, "type_text", &plain), Decision::Granted);
        g.clear(bot);
    }

    #[test]
    fn an_app_kwant_cant_name_always_asks() {
        let g = Grants::default();
        let bot = "unknown_app";
        for t in [Target::default(), Target { bundle_id: Some("  ".into()), app_name: Some("".into()), ..Default::default() }] {
            assert_eq!(g.decide(bot, "click", &t), Decision::AskOnly(AlwaysAsk::UnknownApp));
            assert!(!g.allow_in_app(bot, &t));
        }
        assert!(g.clear(bot).is_empty());
    }

    #[test]
    fn a_tool_takes_only_the_arguments_kwant_lists() {
        let held = [
            ("get_window_state", "screenshot_out_file"),
            ("get_desktop_state", "screenshot_out_file"),
            ("check_permissions", "prompt"),
            ("click", "debug_image_out"),
            ("click", "scope"),
            ("click", "delivery_mode"),
            ("click", "session"),
            ("type_text", "locked_input"),
            ("launch_app", "additional_arguments"),
            ("launch_app", "webkit_inspector_port"),
            ("launch_app", "creates_new_application_instance"),
        ];
        for (tool, key) in held {
            let why = clean_args(tool, &serde_json::json!({ (key): "x" })).unwrap_err();
            assert!(why.contains(key), "{tool} {key}: {why}");
        }
        for tool in LOOK.iter().chain(ACT) {
            assert!(clean_args(tool, &Value::Null).is_ok(), "{tool}");
            assert!(clean_args(tool, &serde_json::json!([1])).is_err(), "{tool}");
            assert!(clean_args(tool, &serde_json::json!({"made_up": 1})).is_err(), "{tool}");
            for key in args_of(tool) {
                assert!(clean_args(tool, &serde_json::json!({ (*key): 1 })).is_ok(), "{tool} {key}");
            }
        }
        assert!(clean_args("type_text", &serde_json::json!({"text": "a".repeat(MAX_ARGS_BYTES)})).is_err());
        assert!(clean_args("type_text", &serde_json::json!({"text": null})).unwrap().is_empty(), "null is the same as not sent");
    }

    #[test]
    fn what_is_typed_or_pressed_is_taken_out_of_every_engines_call() {
        let secret = "marker-hunter2";
        let calls = [
            ("type_text", serde_json::json!({"pid": 7, "element_token": "s1:1", "text": secret})),
            ("set_value", serde_json::json!({"pid": 7, "element_token": "s1:1", "value": secret})),
            ("set_value", serde_json::json!({"pid": 7, "element_token": "s1:1", "value": {"nested": [secret]}})),
            ("press_key", serde_json::json!({"pid": 7, "element_token": "s1:1", "key": secret, "modifiers": [secret]})),
            ("hotkey", serde_json::json!({"pid": 7, "element_token": "s1:1", "keys": ["cmd", secret]})),
            // Named wrong, so it never runs, but it was said
            ("type_text", serde_json::json!({"pid": 7, "element_token": "s1:1", "txt": secret})),
        ];
        for (tool, args) in &calls {
            for name in [
                format!("mcp__kwnt_screen__{tool}"),
                format!("mcp__kwnt__kwnt_screen__{tool}"),
                format!("kwnt__kwnt_screen-{tool}"),
                format!("kwnt__kwnt_screen-{tool}-2"),
            ] {
                let out = hide_typed(&name, args);
                assert_eq!(*out, serde_json::json!({"pid": 7, "element_token": "s1:1", "hidden": TYPED_NOT_KEPT}), "{name}");
                // claude's long arguments are a text, cut anywhere
                assert_eq!(*hide_typed(&name, &Value::String(args.to_string())), TYPED_NOT_KEPT, "{name}");
                let by_grok = hide_typed("use_tool", &serde_json::json!({"tool_name": name, "tool_input": args})).into_owned();
                assert!(!by_grok.to_string().contains(secret) && by_grok["tool_input"]["pid"] == 7, "{by_grok}");
                let cut = Value::String(serde_json::json!({"tool_name": name, "tool_input": args}).to_string());
                assert_eq!(*hide_typed("use_tool", &cut), TYPED_NOT_KEPT, "{name}");
            }
        }
        assert_eq!(*hide_typed("mcp__kwnt_screen__type_text", &Value::Null), Value::Null);
    }

    #[test]
    fn other_tools_arguments_stay_as_they_are() {
        let args = serde_json::json!({"text": "hello", "key": "k", "value": 1});
        for name in ["mcp__kwnt_screen__click", "mcp__kwnt_screen__invoke_menu", "mcp__computer__type_text", "type_text", "mcp__x__set_value", "Bash"] {
            assert!(matches!(hide_typed(name, &args), Cow::Borrowed(_)), "{name}");
        }
        for by_grok in [
            serde_json::json!({"tool_name": "kwnt__github-create_issue", "tool_input": {"text": "hello"}}),
            serde_json::json!({"tool_name": "kwnt__kwnt_screen-click", "tool_input": {"pid": 1}}),
        ] {
            assert_eq!(*hide_typed("use_tool", &by_grok), by_grok);
        }
        for tool in ACT.iter().filter(|t| says_typed(t)) {
            let gone: Vec<_> = args_of(tool).iter().filter(|k| !KEPT_WHEN_TYPING.contains(k)).collect();
            assert!(!gone.is_empty() && gone.iter().all(|k| ["text", "value", "key", "keys", "modifiers"].contains(*k)), "{tool}: {gone:?}");
        }
    }

    #[test]
    fn kwant_itself_is_known_by_id_name_and_page_title() {
        assert!(is_kwant(&app("si.kwant.mac", "Anything")));
        assert!(is_kwant(&Target { app_name: Some("kwant.app".into()), ..Default::default() }));
        assert!(!is_kwant(&app("com.apple.TextEdit", "TextEdit")));
        assert!(!Grants::default().allow_in_app("b", &app("si.kwant.mac", "kwant")));
        assert!(is_kwant_window("(2) kwant: your team of AI bots - Safari"));
        assert!(!is_kwant_window("kwant pricing notes"));
    }

    #[test]
    fn text_is_hidden_for_password_fields_and_password_apps_only() {
        assert!(hides_text(&Target { subrole: Some("AXSecureTextField".into()), ..app("com.apple.Safari", "Safari") }));
        assert!(hides_text(&app("com.apple.keychainaccess", "Keychain Access")));
        assert!(hides_text(&app("com.1password.1password", "1Password")));
        assert!(!hides_text(&app("com.apple.Terminal", "Terminal")), "the person has to see the command");
        assert!(!hides_text(&app("com.apple.systempreferences", "System Settings")));
        assert!(!hides_text(&app("com.apple.TextEdit", "TextEdit")));
    }

    #[test]
    fn every_floor_reason_says_always_allow_isnt_offered() {
        for w in [
            AlwaysAsk::PasswordField,
            AlwaysAsk::ProtectedApp(Protected::Terminal),
            AlwaysAsk::UnknownApp,
            AlwaysAsk::UnreadField,
        ] {
            assert!(w.reason().contains("Always allow isn’t offered"), "{w:?}");
        }
    }
}
