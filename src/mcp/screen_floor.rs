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
//!   password field, and acting in an app kwant can't name always ask, with no Always allow,
//!   approvals off included.
//!
//! This module only decides; `server::mcp_runtime` asks it and shows the card.

use std::collections::{HashMap, HashSet};
use std::sync::Mutex;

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

/// Apps where acting always asks, by bundle id (exact, case-insensitive).
const ALWAYS_ASK_BUNDLES: &[&str] = &[
    // System Settings
    "com.apple.systempreferences",
    "com.apple.settings",
    "com.apple.preferences",
    // Keychain Access and Passwords
    "com.apple.keychainaccess",
    "com.apple.passwords",
    // Terminals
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
    // Password managers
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
];

/// The same apps by name, for when only a name is known (whole name, case-insensitive). A
/// launch by name and an app that reports no bundle id are matched here.
const ALWAYS_ASK_NAMES: &[&str] = &[
    "system settings",
    "system preferences",
    "keychain access",
    "passwords",
    "terminal",
    "iterm",
    "iterm2",
    "warp",
    "kitty",
    "alacritty",
    "ghostty",
    "hyper",
    "tabby",
    "wezterm",
    "wave",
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
    ProtectedApp,
    /// kwant couldn't tell which app it lands in.
    UnknownApp,
}

impl AlwaysAsk {
    pub fn reason(self) -> &'static str {
        match self {
            AlwaysAsk::PasswordField => "Typing into a password field always asks. Always allow isn’t offered for it.",
            AlwaysAsk::ProtectedApp => {
                "System Settings, Keychain Access, terminals and password managers always ask. Always allow isn’t offered for them."
            }
            AlwaysAsk::UnknownApp => "kwant couldn’t tell which app this lands in, so it asks. Always allow isn’t offered.",
        }
    }
}

fn is_protected(t: &Target) -> bool {
    let bundle = t.bundle_id.as_deref().map(|b| b.trim().to_lowercase());
    let name = t.app_name.as_deref().map(|n| n.trim().trim_end_matches(".app").to_lowercase());
    bundle.as_deref().is_some_and(|b| ALWAYS_ASK_BUNDLES.contains(&b)) || name.as_deref().is_some_and(|n| ALWAYS_ASK_NAMES.contains(&n))
}

fn is_password_field(t: &Target) -> bool {
    [&t.role, &t.subrole].iter().any(|r| r.as_deref().is_some_and(|r| SECURE_ROLES.iter().any(|s| s.eq_ignore_ascii_case(r.trim()))))
}

/// The floor for one act (`None` for a look): when it always asks, and why.
pub fn always_ask(tool: &str, target: &Target) -> Option<AlwaysAsk> {
    if kind(tool) != Some(Kind::Act) {
        return None;
    }
    if is_protected(target) {
        Some(AlwaysAsk::ProtectedApp)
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

/// This session's "Always allow in <App>": bot id → app keys. In memory only (one per kwant run,
/// in `AppState`), so quitting kwant forgets them all.
#[derive(Default)]
pub struct Grants(Mutex<HashMap<String, HashSet<String>>>);

impl Grants {
    fn map(&self) -> std::sync::MutexGuard<'_, HashMap<String, HashSet<String>>> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn granted(&self, bot: &str, app_key: &str) -> bool {
        self.map().get(bot).is_some_and(|apps| apps.contains(app_key))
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
        if bot.is_empty() || is_protected(target) || is_password_field(target) {
            return false;
        }
        let Some(app) = target.app_key() else { return false };
        self.map().entry(bot.to_string()).or_default().insert(app);
        true
    }

    /// Stop: forgets every "Always allow in <App>" of `bot`. Returns how many there were, for
    /// the "is cleared" line.
    pub fn clear(&self, bot: &str) -> usize {
        self.map().remove(bot).map_or(0, |apps| apps.len())
    }

    /// The switch going off: forgets every bot's.
    pub fn clear_all(&self) {
        self.map().clear();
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
        assert_eq!(g.clear(bot), 1);
        assert_eq!(g.decide(bot, "click", &te), Decision::Ask, "Stop clears it");
        assert_eq!(g.clear(bot), 0);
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
            app("com.apple.systempreferences", "System Settings"),
            app("com.apple.keychainaccess", "Keychain Access"),
            app("com.apple.Terminal", "Terminal"),
            app("com.googlecode.iterm2", "iTerm2"),
            app("com.mitchellh.ghostty", "Ghostty"),
            app("com.1password.1password", "1Password"),
            app("com.bitwarden.desktop", "Bitwarden"),
            app("com.apple.Passwords", "Passwords"),
            Target { app_name: Some("Terminal.app".into()), ..Default::default() },
            Target { app_name: Some(" system settings ".into()), ..Default::default() },
            // a renamed bundle still matches by id, a new id still matches by name
            app("com.apple.Terminal", "Shell"),
            app("com.example.unknown", "KeePassXC"),
        ];
        for t in cases {
            for tool in ACT {
                assert_eq!(g.decide(bot, tool, &t), Decision::AskOnly(AlwaysAsk::ProtectedApp), "{tool} {t:?}");
            }
            assert!(!g.allow_in_app(bot, &t), "{t:?}");
        }
        assert_eq!(g.clear(bot), 0);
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
        assert_eq!(g.clear(bot), 0);
    }

    #[test]
    fn the_switch_going_off_clears_every_bot() {
        let g = Grants::default();
        let te = app("com.apple.TextEdit", "TextEdit");
        assert!(g.allow_in_app("off_a", &te));
        assert!(g.allow_in_app("off_b", &te));
        g.clear_all();
        assert_eq!(g.decide("off_a", "click", &te), Decision::Ask);
        assert_eq!(g.decide("off_b", "click", &te), Decision::Ask);
    }

    #[test]
    fn every_floor_reason_says_always_allow_isnt_offered() {
        for w in [AlwaysAsk::PasswordField, AlwaysAsk::ProtectedApp, AlwaysAsk::UnknownApp] {
            assert!(w.reason().contains("Always allow isn’t offered"), "{w:?}");
        }
    }
}
