//! How codex may write in a bot's folder. codex writes files itself and has no question to kwnt, so
//! its own sandbox holds the files that set what bots may do (`mcp::tool_settings`) read-only, for
//! its shell and its patch tool. Codex's `--sandbox workspace-write` can't name single paths; a
//! permission profile built on its own `:workspace` can. Checked on codex 0.162.1 (Linux).

use crate::mcp::tool_settings::{read_only, Held};
use std::path::{Path, PathBuf};
use toml::{Table, Value};

/// The profile's name in codex's settings. A `-c` table is merged into the user's own config, so
/// it is one nobody has there.
const PROFILE: &str = "kwnt_turn";

/// How a codex turn starts that may write in its folder.
pub struct Start {
    pub args: Vec<String>,
    /// Kept until the turn is over.
    pub held: Vec<Held>,
}

/// A path codex takes as it is. With one of these signs it reads a pattern, which can't be
/// read-only, and doesn't start.
fn plain(path: &Path) -> Option<String> {
    path.to_str().filter(|p| !p.contains(['*', '?', '[', ']'])).map(String::from)
}

/// The start for a turn in `folder`. `home` is the codex home the turn runs with: what the user set
/// there for `--sandbox workspace-write` (network, more folders, no `/tmp`) is carried over, since
/// codex reads it only for `--sandbox`.
pub fn start(folder: &Path, home: Option<&Path>) -> Start {
    let config: Table = home
        .and_then(|h| std::fs::read_to_string(h.join("config.toml")).ok())
        .and_then(|text| text.parse().ok())
        .unwrap_or_default();
    let own = config.get("sandbox_workspace_write").and_then(Value::as_table);
    let on = |key: &str| own.and_then(|t| t.get(key)).and_then(Value::as_bool) == Some(true);
    let (read, write) = (|| Value::from("read"), || Value::from("write"));

    let mut files = Table::new();
    for (key, place) in [("exclude_slash_tmp", ":slash_tmp"), ("exclude_tmpdir_env_var", ":tmpdir")] {
        if on(key) {
            files.insert(place.into(), read());
        }
    }
    let mut held = vec![Held::new(folder)];
    let mut only = read_only(folder);
    let more = own.and_then(|t| t.get("writable_roots")).and_then(Value::as_array).into_iter().flatten();
    for root in more.filter_map(Value::as_str) {
        let root = crate::mcp::builtin_tools::expand_home(root).unwrap_or_else(|| home.unwrap_or(folder).join(root));
        let Some((root, key)) = root.canonicalize().ok().and_then(|r| plain(&r).map(|key| (r, key))) else { continue };
        files.insert(key, write());
        held.push(Held::new(&root));
        let there = read_only(&root);
        only.places.extend(there.names.iter().map(|name| root.join(name)).filter(|p| p.exists()).chain(there.places));
    }
    files.extend(only.places.iter().filter_map(|p| plain(p)).map(|p| (p, read())));
    let names: Table = only.names.iter().map(|name| (name.to_string(), read())).collect();
    files.insert(":workspace_roots".into(), names.into());

    let mut profile = Table::new();
    profile.insert("extends".into(), ":workspace".into());
    profile.insert("filesystem".into(), files.into());
    if on("network_access") {
        profile.insert("network".into(), Table::from_iter([("enabled".to_string(), Value::from(true))]).into());
    }
    let args = ["-c".into(), format!("default_permissions=\"{PROFILE}\""), "-c".into(), format!("permissions.{PROFILE}={}", Value::from(profile))];
    Start { args: args.into(), held }
}

/// The codex home a turn runs with: its account's, else the user's own.
pub fn home(profile_env: Option<&crate::profiles::CliEnv>) -> Option<PathBuf> {
    let engine = crate::profiles::Engine::Codex;
    let set = profile_env.and_then(|env| env.set.iter().find(|(key, _)| key == engine.home_env()));
    set.map(|(_, dir)| dir.into()).or_else(|| engine.system_home())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder() -> (tempfile::TempDir, PathBuf) {
        let tmp = tempfile::tempdir().unwrap();
        let ws = tmp.path().canonicalize().unwrap().join("ws");
        std::fs::create_dir_all(&ws).unwrap();
        (tmp, ws)
    }

    /// The settings as codex reads them: `-c key=value`, the value as TOML.
    fn profile(start: &Start) -> Table {
        let [c, name, c2, value] = &start.args[..] else { panic!("{:?}", start.args) };
        assert_eq!((c.as_str(), c2.as_str(), name.as_str()), ("-c", "-c", "default_permissions=\"kwnt_turn\""));
        assert!(!value.contains('\n'), "{value}");
        value.parse::<Table>().unwrap()["permissions"]["kwnt_turn"].as_table().unwrap().clone()
    }

    #[cfg(not(windows))]
    fn rule<'a>(start: &Table, place: &str) -> Option<&'a str> {
        match start["filesystem"].get(place).and_then(Value::as_str) {
            Some("read") => Some("read"),
            Some("write") => Some("write"),
            _ => None,
        }
    }

    #[test]
    fn every_settings_folder_reaches_codex_as_read_only() {
        let (_tmp, ws) = folder();
        let p = profile(&start(&ws, None));
        assert_eq!(p["extends"].as_str(), Some(":workspace"));
        let names = p["filesystem"][":workspace_roots"].as_table().unwrap();
        let want = crate::mcp::tool_settings::folders();
        assert!(want.contains(&".claude") && want.contains(&".codex"));
        assert_eq!(names.keys().map(String::as_str).collect::<Vec<_>>(), want);
        assert!(names.values().all(|v| v.as_str() == Some("read")), "{names:?}");
        assert!(p.get("network").is_none() && p["filesystem"].as_table().unwrap().len() == 1, "{p:?}");
    }

    // Windows' canonicalize() gives `\\?\C:\…`, and `plain` takes a `?` for a pattern. No profile is used there yet
    #[cfg(not(windows))]
    #[test]
    fn what_the_user_set_for_the_sandbox_is_carried_over() {
        let (tmp, ws) = folder();
        let base = tmp.path().canonicalize().unwrap();
        for dir in ["home/near", "more/.claude", "odd[1]"] {
            std::fs::create_dir_all(base.join(dir)).unwrap();
        }
        let more = base.join("more").display().to_string();
        let set = format!("sandbox_mode = \"workspace-write\"\n[sandbox_workspace_write]\nnetwork_access = true\nexclude_slash_tmp = true\nwritable_roots = [{more:?}, \"near\", {:?}, \"/not/there\"]\n", base.join("odd[1]"));
        std::fs::write(base.join("home/config.toml"), set).unwrap();
        let p = profile(&start(&ws, Some(&base.join("home"))));
        assert_eq!(p["network"]["enabled"].as_bool(), Some(true));
        assert_eq!((rule(&p, ":slash_tmp"), rule(&p, ":tmpdir")), (Some("read"), None));
        assert_eq!((rule(&p, &more), rule(&p, &format!("{more}/.claude"))), (Some("write"), Some("read")));
        assert_eq!(rule(&p, base.join("home/near").to_str().unwrap()), Some("write"));
        let all = p["filesystem"].to_string();
        assert!(!all.contains("odd") && !all.contains("/not/there"), "{all}");
        // Off, not there or not readable: codex's own defaults
        for text in ["[sandbox_workspace_write]\nnetwork_access = false\n", "", "not toml ["] {
            std::fs::write(base.join("home/config.toml"), text).unwrap();
            let p = profile(&start(&ws, Some(&base.join("home"))));
            assert!(p.get("network").is_none() && p["filesystem"].as_table().unwrap().len() == 1, "{text}: {p:?}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_linked_place_is_named_where_it_really_is_and_never_as_a_pattern() {
        let (_tmp, ws) = folder();
        for dir in ["shared/skills", "odd*/hooks", ".claude"] {
            std::fs::create_dir_all(ws.join(dir)).unwrap();
        }
        std::os::unix::fs::symlink("../shared/skills", ws.join(".claude/skills")).unwrap();
        std::os::unix::fs::symlink("../odd*/hooks", ws.join(".claude/hooks")).unwrap();
        let p = profile(&start(&ws, None));
        assert_eq!(rule(&p, ws.join("shared/skills").to_str().unwrap()), Some("read"));
        assert!(!p["filesystem"].to_string().contains('*'), "codex wouldn't start: {p:?}");
    }

    #[test]
    fn the_turn_reads_the_config_of_its_own_account() {
        let env = crate::profiles::CliEnv::for_home(crate::profiles::Engine::Codex, Path::new("/homes/two"));
        assert_eq!(home(Some(&env)), Some(PathBuf::from("/homes/two")));
        assert_eq!(home(None), crate::profiles::Engine::Codex.system_home());
    }
}
