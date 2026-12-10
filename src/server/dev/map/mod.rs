//! 0.10.9 project-map-server (project-map design.md, brief step B server half): one map per repo,
//! drawn by the project's Dev lead bot and stored by kwant.
//!
//! - [`check`]: what a bot may write, and the one plain line a refused map gets.
//! - [`flags`]: the flags kwant adds itself, from the risk and production-floor path rules.
//! - [`deps`]: what the repo's manifests point at outside it, read from git, never run.
//! - [`draw`]: the routes, the drawing turn and its `project_map_save` tool.
//! - [`linked`]: local folders linked to a project (project-map-linked B2a), read only for bots.
//! - [`cards`] (project-map-cards): `touched` on pre-push, review and landed cards.
//! - [`update`] (project-map-cards): the update after a landed change, its Undo, and the
//!   automatic redraw after three landed changes.
//!
//! Not in these slices: cloned git repos, writing in linked folders, peeks and any frontend.

pub mod cards;
pub mod check;
pub mod deps;
pub mod draw;
pub mod flags;
pub mod linked;
pub mod update;

use serde::{Deserialize, Serialize};

/// The map JSON's version.
pub const VERSION: u32 = 1;
/// The id of the repo's own folder in `project.folders`.
pub const MAIN_FOLDER: &str = "main";
/// What a link to another git repo says about adding it (B2b clones them).
pub const WHY_NOT_YET: &str = "Adding it to this project comes in a later version.";

/// One box on the map.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Part {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub does: String,
    /// A lucide icon name.
    #[serde(default)]
    pub icon: String,
    /// `inside` (in a folder of the project) or `outside` (a service at the edge).
    #[serde(rename = "where")]
    pub place: String,
    #[serde(default)]
    pub folder_id: Option<String>,
    #[serde(default)]
    pub rank: u32,
    #[serde(default)]
    pub order: u32,
    /// Repo paths: `dir/` for a folder, a file, or a `*` pattern.
    #[serde(default)]
    pub paths: Vec<String>,
    #[serde(default)]
    pub key_files: Vec<KeyFile>,
    #[serde(default)]
    pub flags: Vec<Flag>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct KeyFile {
    pub path: String,
    #[serde(default)]
    pub why: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Flag {
    /// money, production, secrets, customer_data or live_system.
    pub kind: String,
    #[serde(default)]
    pub why: String,
    /// risk_rule or prod_floor (kwant's own path rules) or bot_read (what the bot read).
    #[serde(default)]
    pub source: String,
}

/// One arrow.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Edge {
    pub from: String,
    pub to: String,
    #[serde(default)]
    pub label: Option<String>,
    /// calls, feeds or deploys.
    pub kind: String,
}

pub const PLACES: [&str; 2] = ["inside", "outside"];
pub const EDGE_KINDS: [&str; 3] = ["calls", "feeds", "deploys"];
pub const FLAG_KINDS: [&str; 5] = ["money", "production", "secrets", "customer_data", "live_system"];
/// The one flag source a bot may write.
pub const BOT_READ: &str = "bot_read";
/// kwant's risk rules (risk.rs).
pub const RISK_RULE: &str = "risk_rule";
/// kwant's production floor (deploy and CI paths).
pub const PROD_FLOOR: &str = "prod_floor";
pub const FLAG_SOURCES: [&str; 3] = [RISK_RULE, PROD_FLOOR, BOT_READ];

/// Whether repo path `file` is under the part path `pattern`: `dir/` holds everything below it;
/// a pattern with `*` matches within one folder (`**` across folders); any other path matches
/// itself and, as a folder, everything below it.
pub fn path_holds(pattern: &str, file: &str) -> bool {
    let pattern = pattern.trim_start_matches("./");
    if pattern.is_empty() {
        return false;
    }
    if pattern.contains('*') {
        return glob(pattern.as_bytes(), file.as_bytes());
    }
    if let Some(dir) = pattern.strip_suffix('/') {
        return file.strip_prefix(dir).is_some_and(|rest| rest.starts_with('/'));
    }
    file == pattern || file.strip_prefix(pattern).is_some_and(|rest| rest.starts_with('/'))
}

fn glob(p: &[u8], s: &[u8]) -> bool {
    match p.first() {
        None => s.is_empty(),
        Some(b'*') if p.get(1) == Some(&b'*') => {
            let rest = p[2..].strip_prefix(b"/").unwrap_or(&p[2..]);
            (0..=s.len()).any(|i| glob(rest, &s[i..]))
        }
        Some(b'*') => {
            let mut i = 0;
            loop {
                if glob(&p[1..], &s[i..]) {
                    return true;
                }
                if i == s.len() || s[i] == b'/' {
                    return false;
                }
                i += 1;
            }
        }
        Some(c) => s.first() == Some(c) && glob(&p[1..], &s[1..]),
    }
}

#[cfg(test)]
mod tests {
    use super::path_holds;

    #[test]
    fn part_paths_hold_folders_files_and_patterns() {
        assert!(path_holds("risk/", "risk/stops.py"));
        assert!(!path_holds("risk/", "risky.py"));
        assert!(!path_holds("risk/", "risk"));
        assert!(path_holds("src/serve.rs", "src/serve.rs"));
        assert!(path_holds("src/server", "src/server/auth.rs"));
        assert!(!path_holds("src/server", "src/server2/a.rs"));
        assert!(path_holds("src/server/telegram*.rs", "src/server/telegram_bot.rs"));
        assert!(!path_holds("src/server/telegram*.rs", "src/server/telegram/a.rs"));
        assert!(path_holds("apps/**/main.rs", "apps/mac/src/main.rs"));
        assert!(path_holds("./docker-compose.yml", "docker-compose.yml"));
        assert!(!path_holds("", "a"));
    }
}
