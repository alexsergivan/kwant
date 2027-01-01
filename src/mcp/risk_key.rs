//! lighter-approvals: what a card's "Always allow" covers. It is bot-wide (every chat, routine and
//! turn kwant starts on its own, but never a strict one) and keyed to what made the step risky:
//!
//! - `host`: the site a web fetch or a one-command `curl`/`wget` reaches (`api.example.com`);
//! - `program`: the program a one-command shell step runs, with its subcommand for tools that
//!   have them (`docker`, `git push`, `npm publish`);
//! - `app_tool`: a connected app's tool (`mcp__github__create_issue`). A tool that runs other app
//!   actions is keyed to the one its call names (`mcp__composio__COMPOSIO_MULTI_EXECUTE_TOOL#GMAIL_FETCH_EMAILS`),
//!   and one that runs any code gets no key ([`super::app_actions`]).
//!
//! A step that has no such key (a compound command, a write outside the folder, kwant's own tools,
//! a shell, an interpreter or a wrapper that can run anything, `rm`, kwnt itself) gets none: its
//! "Always allow" stays the old one, for that tool in that one chat. The floors (payments, home
//! locks, Flight School, customer turns) never get one either: the caller doesn't ask for a key
//! there.
//!
//! - `prod_floor`: the production floor's own (0.12.14): one floor kind in one space, target
//!   `<space_id>:<kind>` (`spc_1:destructive`). Only a floor card offers it
//!   (`crate::server::dev::floor::grant_key`); [`risk_key`] never returns it.

use super::app_actions;
use serde_json::Value;

/// One bot-wide "Always allow": the kind of thing (`host`, `program`, `app_tool`) and what it
/// covers (`target`: `api.example.com`, `docker ps`, `mcp__notion__search_pages`).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RiskKey {
    pub kind: &'static str,
    pub target: String,
}

/// Apps whose names aren't just capitalised (the same names tool failures use).
const APP_NAMES: &[(&str, &str)] = &[
    ("github", "GitHub"),
    ("gitlab", "GitLab"),
    ("googlecalendar", "Google Calendar"),
    ("google_calendar", "Google Calendar"),
    ("googledrive", "Google Drive"),
    ("google_drive", "Google Drive"),
];

/// `Notion` from `notion`, `GitHub` from `github`.
pub(super) fn app_name(server: &str) -> String {
    if let Some((_, name)) = APP_NAMES.iter().find(|(k, _)| k.eq_ignore_ascii_case(server)) {
        return name.to_string();
    }
    let words = server.replace(['_', '-'], " ");
    let mut chars = words.trim().chars();
    match chars.next() {
        Some(c) => c.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

/// `Notion: search pages` from `mcp__notion__search_pages`; none for a name that isn't an app's.
fn app_tool_words(tool_name: &str) -> Option<String> {
    let (server, tool) = tool_name.strip_prefix("mcp__")?.split_once("__")?;
    let tool = tool.to_lowercase();
    let lower = server.to_lowercase();
    // `COMPOSIO_SEARCH_TOOLS` on `composio` reads `search tools`
    let tool = tool.strip_prefix(&format!("{lower}_")).unwrap_or(&tool);
    let words = tool.replace(['_', '-'], " ");
    let words = words.split_whitespace().collect::<Vec<_>>().join(" ");
    (!server.is_empty() && !words.is_empty()).then(|| format!("{}: {words}", app_name(server)))
}

impl RiskKey {
    /// The words that finish "Mia won't ask again before …": lower case, no scope words (the app
    /// adds "in any chat or routine").
    pub fn label(&self) -> String {
        match self.kind {
            "host" => format!("going online to {}", self.target),
            "program" => format!("running {}", self.target),
            PROD_FLOOR => floor_words(self.target.split_once(':').map_or("", |(_, k)| k)).to_string(),
            _ => match app_actions::split_target(&self.target) {
                (_, Some(action)) => format!("using {}", app_actions::action_words(action)),
                // An answer from before actions had their own: what it still covers
                (tool, None) if app_actions::runs_named_actions(tool) => READS_IN_APPS.to_string(),
                _ => self.tool_label(),
            },
        }
    }

    fn tool_label(&self) -> String {
        match app_tool_words(&self.target) {
            Some(words) => format!("using {words}"),
            None => format!("using {}", self.target),
        }
    }

    /// The card's `grant` field: `{kind, target, label}`. Also the resolve reply's `grant_saved`.
    pub fn details(&self) -> Value {
        serde_json::json!({"kind": self.kind, "target": self.target, "label": self.label()})
    }

    /// Read back from a card's `grant` field (a late answer).
    pub fn from_details(v: &Value) -> Option<Self> {
        Self::new(v.get("kind")?.as_str()?, v.get("target")?.as_str()?)
    }

    /// A key from a stored or posted kind and target; none for an unknown kind or a blank target.
    pub fn new(kind: &str, target: &str) -> Option<Self> {
        let kind = KINDS.iter().find(|k| **k == kind)?;
        let target = target.trim();
        (!target.is_empty()).then(|| Self { kind, target: target.to_string() })
    }
}

/// What an "Always allow" for a whole tool that runs app actions still covers, given before each
/// action had its own answer ([`app_actions::only_reads`]).
pub const READS_IN_APPS: &str = "reading from your connected apps";

/// The production floor's grant kind.
pub const PROD_FLOOR: &str = "prod_floor";

/// Kinds a person may take back one by one.
pub const KINDS: &[&str] = &["host", "program", "app_tool", PROD_FLOOR];

/// What a floor kind does, in the words that finish "won't ask again before …" (the app adds the
/// space's name: "… in song-studio").
fn floor_words(kind: &str) -> &'static str {
    match kind {
        "destructive" => "deleting data",
        "push_main" => "pushing to the watched branch",
        "force_push" => "force-pushing a protected branch",
        "delete_ref" => "deleting a protected branch or tag",
        "deploy" => "deploying",
        "deploy_migration" => "deploying a database change",
        "prod_key" => "using a production connection",
        _ => "a production step",
    }
}

/// Programs a bot-wide grant never covers: each can run anything, act as someone else, or undo
/// nothing it destroys.
const NEVER: &[&str] = &[
    "sudo", "su", "doas", "pkexec", "sh", "bash", "zsh", "dash", "fish", "ksh", "csh", "tcsh", "env", "xargs", "exec", "eval",
    "source", ".", "nohup", "time", "timeout", "nice", "ionice", "watch", "nsenter", "chroot", "command", "builtin", "setsid",
    "python", "python2", "python3", "node", "deno", "bun", "ruby", "perl", "php", "lua", "osascript", "powershell", "pwsh",
    "awk", "gawk", "rm", "rmdir", "dd", "mkfs", "shred", "truncate", "chmod", "chown", "chgrp", "kill", "pkill", "killall",
    "launchctl", "systemctl", "service", "crontab", "at", "security", "defaults", "find", "make", "npx", "pnpx", "bunx", "uvx",
    "open", "xdg-open", "ln", "mv", "cp", "tee", "install", "rsync", "scp", "sftp", "unlink", "dnx", "jbang", "sqlite3", "sqlite",
    "litecli", "duckdb",
];

/// Programs whose subcommand says what they do: the grant names both (`git push`).
const WITH_SUBCOMMAND: &[&str] = &[
    "git", "npm", "pnpm", "yarn", "cargo", "go", "pip", "pip3", "uv", "brew", "apt", "apt-get", "docker", "podman", "kubectl",
    "helm", "gh", "glab", "aws", "gcloud", "az", "fly", "flyctl", "vercel", "netlify", "heroku", "terraform", "wrangler",
    "stripe", "firebase", "supabase", "doctl", "gem", "composer", "dotnet", "mvn", "gradle",
];

/// The key for one call. `builtin`: one of claude's own tools (Bash, WebFetch…); else an app's
/// `tool` on `server`. `is_kwnt`: whether a web address is kwnt itself (never granted).
pub fn risk_key(tool_name: &str, builtin: bool, server: &str, tool: &str, arguments: &Value, is_kwnt: &dyn Fn(&str) -> bool) -> Option<RiskKey> {
    if !builtin {
        if server.is_empty() || server == super::SELF_SERVER_NAME {
            return None;
        }
        let target = app_actions::covers(server, tool, arguments).kept_as(tool_name)?;
        return Some(RiskKey { kind: "app_tool", target });
    }
    match tool_name {
        "WebFetch" => host_of(arguments.get("url")?.as_str()?, is_kwnt),
        "Bash" => shell_key(arguments.get("command")?.as_str()?, is_kwnt),
        _ => None,
    }
}

/// The site an address reaches, lowercased; none for kwnt itself, a login in the address or
/// anything but http(s).
fn host_of(url: &str, is_kwnt: &dyn Fn(&str) -> bool) -> Option<RiskKey> {
    let url = url.trim();
    let parsed = url::Url::parse(url).ok()?;
    if !matches!(parsed.scheme(), "http" | "https") || !parsed.username().is_empty() || parsed.password().is_some() || is_kwnt(url) {
        return None;
    }
    let host = parsed.host_str()?.trim_end_matches('.').to_ascii_lowercase();
    (!host.is_empty()).then_some(RiskKey { kind: "host", target: host })
}

/// One plain command only: no pipes, lists, substitutions, redirections, variables or quotes
/// kwnt would have to follow.
fn shell_key(command: &str, is_kwnt: &dyn Fn(&str) -> bool) -> Option<RiskKey> {
    let command = command.trim();
    if command.is_empty() || command.chars().any(|c| matches!(c, ';' | '&' | '|' | '$' | '`' | '<' | '>' | '(' | ')' | '{' | '}' | '\n' | '\r' | '\\' | '"' | '\'' | '*' | '?' | '[' | '~' | '#' | '!')) {
        return None;
    }
    let words: Vec<&str> = command.split_whitespace().collect();
    let program = *words.first()?;
    // `X=1 cmd` sets something for the program; `./x` or `/usr/bin/x` is a path, not a name
    if program.contains('=') || program.contains('/') || program.starts_with('-') {
        return None;
    }
    // Judged by its plain name, kept as written: an answer for `git push` doesn't cover `git.exe push`
    let name = super::shell_risk::plain_name(program);
    let named: Vec<&str> = [&[name.as_str()], &words[1..]].concat();
    if NEVER.contains(&name.as_str()) || super::shell_risk::starts_another(&named) || (name == "go" && words.contains(&"run")) {
        return None;
    }
    if matches!(name.as_str(), "curl" | "wget") {
        // A site's answer has no room for how the program was written
        if name != program {
            return None;
        }
        let urls: Vec<&str> = words[1..].iter().copied().filter(|w| w.contains("://")).collect();
        return match urls.as_slice() {
            [one] => host_of(one, is_kwnt),
            _ => None,
        };
    }
    if WITH_SUBCOMMAND.contains(&name.as_str()) {
        let sub = words[1..].iter().find(|w| !w.starts_with('-'))?;
        if !sub.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
            return None;
        }
        return Some(RiskKey { kind: "program", target: format!("{program} {sub}") });
    }
    if !program.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '+')) {
        return None;
    }
    Some(RiskKey { kind: "program", target: program.to_string() })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn never_kwnt(_: &str) -> bool {
        false
    }

    fn bash(command: &str) -> Option<RiskKey> {
        risk_key("Bash", true, "", "Bash", &json!({"command": command}), &never_kwnt)
    }

    fn key(kind: &'static str, value: &str) -> Option<RiskKey> {
        Some(RiskKey { kind, target: value.into() })
    }

    #[test]
    fn a_card_is_keyed_to_what_made_it_risky() {
        assert_eq!(bash("docker ps"), key("program", "docker ps"));
        assert_eq!(bash("git push origin main"), key("program", "git push"));
        assert_eq!(bash("npm --silent publish"), key("program", "npm publish"));
        assert_eq!(bash("ssh host"), key("program", "ssh"));
        assert_eq!(bash("curl -d a=1 https://API.Example.com/x"), key("host", "api.example.com"));
        let fetch = risk_key("WebFetch", true, "", "WebFetch", &json!({"url": "https://docs.rs/x"}), &never_kwnt);
        assert_eq!(fetch, key("host", "docs.rs"));
        let app = risk_key("mcp__github__create_issue", false, "github", "create_issue", &json!({"title": "x"}), &never_kwnt);
        assert_eq!(app, key("app_tool", "mcp__github__create_issue"));
    }

    #[test]
    fn an_app_tool_that_runs_other_actions_is_keyed_to_the_one_it_names() {
        let multi = |args: Value| risk_key("mcp__composio__COMPOSIO_MULTI_EXECUTE_TOOL", false, "composio", "COMPOSIO_MULTI_EXECUTE_TOOL", &args, &never_kwnt);
        let read = multi(json!({"tools": [{"tool_slug": "GMAIL_FETCH_EMAILS", "arguments": {}}]}));
        assert_eq!(read, key("app_tool", "mcp__composio__COMPOSIO_MULTI_EXECUTE_TOOL#GMAIL_FETCH_EMAILS"));
        assert_eq!(multi(json!({"tools": [{"tool_slug": "GMAIL_FETCH_EMAILS"}, {"tool_slug": "GMAIL_SEND_EMAIL"}]})), None);
        assert_eq!(multi(json!({})), None);
        for tool in ["COMPOSIO_REMOTE_WORKBENCH", "COMPOSIO_REMOTE_BASH_TOOL"] {
            assert_eq!(risk_key(&format!("mcp__composio__{tool}"), false, "composio", tool, &json!({"command": "ls"}), &never_kwnt), None, "{tool}");
        }
    }

    #[test]
    fn steps_that_could_do_anything_get_no_key() {
        for command in [
            "sudo ls",
            "bash -c ls",
            "python3 x.py",
            "rm -rf /tmp/x",
            "env X=1 ls",
            "X=1 docker ps",
            "./run.sh",
            "/usr/bin/docker ps",
            "docker ps | sh",
            "docker ps && rm -rf ~",
            "echo $(id)",
            "docker run \"$IMG\"",
            "curl https://a.com https://b.com",
            "curl https://me:pw@a.com/",
            "curl file:///etc/passwd",
            "git",
            "npx something",
            "xargs rm",
            "unlink /tmp/x",
            "dnx dotnetsay",
            "sqlite3 /tmp/x.db .tables",
            "caffeinate mariadb demo",
            "poetry run mariadb demo",
            "uv run mariadb demo",
            "go run example.com/tool@latest",
        ] {
            assert_eq!(bash(command), None, "{command}");
        }
        assert_eq!(risk_key("Write", true, "", "Write", &json!({"file_path": "/etc/hosts"}), &never_kwnt), None);
        assert_eq!(risk_key("mcp__kwnt__mail_send", false, super::super::SELF_SERVER_NAME, "mail_send", &json!({}), &never_kwnt), None);
        let kwnt = |u: &str| u.contains("127.0.0.1:8799");
        assert_eq!(risk_key("WebFetch", true, "", "WebFetch", &json!({"url": "http://127.0.0.1:8799/api/x"}), &kwnt), None);
        assert_eq!(risk_key("Bash", true, "", "Bash", &json!({"command": "curl http://127.0.0.1:8799/api/x"}), &kwnt), None);
    }

    #[test]
    fn a_late_answer_reads_the_key_back_from_its_card() {
        let k = RiskKey { kind: "host", target: "api.example.com".into() };
        assert_eq!(RiskKey::from_details(&k.details()), Some(k));
        assert_eq!(RiskKey::from_details(&json!({"kind": "anything", "target": "x"})), None);
        assert_eq!(RiskKey::from_details(&json!({"kind": "host", "target": " "})), None);
        // the old field name isn't read
        assert_eq!(RiskKey::from_details(&json!({"kind": "host", "value": "api.example.com"})), None);
        assert_eq!(RiskKey::from_details(&Value::Null), None);
    }

    #[test]
    fn the_card_sends_kind_target_and_the_words_that_finish_wont_ask_again_before() {
        let host = RiskKey { kind: "host", target: "api.brightsky.dev".into() };
        assert_eq!(host.details(), json!({"kind": "host", "target": "api.brightsky.dev", "label": "going online to api.brightsky.dev"}));
        let program = RiskKey { kind: "program", target: "docker ps".into() };
        assert_eq!(program.label(), "running docker ps");
        let app = RiskKey { kind: "app_tool", target: "mcp__notion__search_pages".into() };
        assert_eq!(app.label(), "using Notion: search pages");
        let gh = RiskKey { kind: "app_tool", target: "mcp__github__create_issue".into() };
        assert_eq!(gh.label(), "using GitHub: create issue");
        let composio = RiskKey { kind: "app_tool", target: "mcp__composio__COMPOSIO_SEARCH_TOOLS".into() };
        assert_eq!(composio.label(), "using Composio: search tools");
        // An app's tool that runs other actions says the one it was allowed for; an answer from
        // before that, for the whole tool, says what it still covers
        let action = RiskKey { kind: "app_tool", target: "mcp__composio__COMPOSIO_MULTI_EXECUTE_TOOL#GMAIL_FETCH_EMAILS".into() };
        assert_eq!(action.label(), "using Gmail: fetch emails");
        let older = RiskKey { kind: "app_tool", target: "mcp__composio__COMPOSIO_MULTI_EXECUTE_TOOL".into() };
        assert_eq!(older.label(), READS_IN_APPS);
        let odd = RiskKey { kind: "app_tool", target: "search_pages".into() };
        assert_eq!(odd.label(), "using search_pages");
        let floor = RiskKey::new(PROD_FLOOR, "spc_1:destructive").unwrap();
        assert_eq!(floor.label(), "deleting data");
        assert_eq!(RiskKey::from_details(&floor.details()), Some(floor.clone()));
        for k in [host, program, app, gh, composio, action, older, odd, floor] {
            let label = k.label();
            assert!(!label.contains("every chat") && !label.contains("routine"), "{label}");
        }
    }

    /// A card's answer is kept for the program as it was written, and only where its plain name has one.
    #[test]
    fn an_answer_is_kept_for_the_name_as_written() {
        assert_eq!(bash("git.exe push origin main"), key("program", "git.exe push"));
        assert_eq!(bash("GIT push origin main"), key("program", "GIT push"));
        assert_eq!(bash("npm.cmd --silent publish"), key("program", "npm.cmd publish"));
        assert_eq!(bash("ssh.exe host"), key("program", "ssh.exe"));
        for command in ["rm.exe -rf x", "RM -rf x", "bash.exe x.sh", "SUDO ls", "npx.cmd something", "git.exe", "go.exe run x.go", "caffeinate.exe mariadb demo", "curl.exe https://example.com/x", "CURL https://example.com/x"] {
            assert_eq!(bash(command), None, "{command}");
        }
    }
}
