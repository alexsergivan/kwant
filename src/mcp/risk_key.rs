//! lighter-approvals: what a card's "Always allow" covers. It is bot-wide (every chat, routine and
//! turn kwant starts on its own, but never a strict one) and keyed to what made the step risky:
//!
//! - `host`: the site a web fetch or a one-command `curl`/`wget` reaches (`api.example.com`);
//! - `program`: the program a one-command shell step runs, with its subcommand for tools that
//!   have them (`docker`, `git push`, `npm publish`);
//! - `app_tool`: a connected app's tool (`mcp__github__create_issue`).
//!
//! A step that has no such key (a compound command, a write outside the folder, kwant's own tools,
//! a shell, an interpreter or a wrapper that can run anything, `rm`, kwnt itself) gets none: its
//! "Always allow" stays the old one, for that tool in that one chat. The floors (payments, the
//! production floor, home locks, Flight School, customer turns) never get one either: the caller
//! doesn't ask for a key there.

use serde_json::Value;

/// One bot-wide "Always allow": the kind of thing (`host`, `program`, `app_tool`) and its value.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RiskKey {
    pub kind: &'static str,
    pub value: String,
}

impl RiskKey {
    /// What the card and the bot's settings say it covers.
    pub fn label(&self) -> String {
        match self.kind {
            "host" => format!("{} in every chat", self.value),
            "program" => format!("`{}` in every chat", self.value),
            _ => format!("{} in every chat", self.value),
        }
    }

    /// The card's `always_allow` field.
    pub fn details(&self) -> Value {
        serde_json::json!({"kind": self.kind, "value": self.value, "label": self.label()})
    }

    /// Read back from a card's `always_allow` field (a late answer).
    pub fn from_details(v: &Value) -> Option<Self> {
        let kind = match v.get("kind")?.as_str()? {
            "host" => "host",
            "program" => "program",
            "app_tool" => "app_tool",
            _ => return None,
        };
        let value = v.get("value")?.as_str()?.trim();
        (!value.is_empty()).then(|| Self { kind, value: value.to_string() })
    }
}

/// Kinds a person may take back one by one.
pub const KINDS: &[&str] = &["host", "program", "app_tool"];

/// Programs a bot-wide grant never covers: each can run anything, act as someone else, or undo
/// nothing it destroys.
const NEVER: &[&str] = &[
    "sudo", "su", "doas", "pkexec", "sh", "bash", "zsh", "dash", "fish", "ksh", "csh", "tcsh", "env", "xargs", "exec", "eval",
    "source", ".", "nohup", "time", "timeout", "nice", "ionice", "watch", "nsenter", "chroot", "command", "builtin", "setsid",
    "python", "python2", "python3", "node", "deno", "bun", "ruby", "perl", "php", "lua", "osascript", "powershell", "pwsh",
    "awk", "gawk", "rm", "rmdir", "dd", "mkfs", "shred", "truncate", "chmod", "chown", "chgrp", "kill", "pkill", "killall",
    "launchctl", "systemctl", "service", "crontab", "at", "security", "defaults", "find", "make", "npx", "pnpx", "bunx", "uvx",
    "open", "xdg-open", "ln", "mv", "cp", "tee", "install", "rsync", "scp", "sftp",
];

/// Programs whose subcommand says what they do: the grant names both (`git push`).
const WITH_SUBCOMMAND: &[&str] = &[
    "git", "npm", "pnpm", "yarn", "cargo", "go", "pip", "pip3", "uv", "brew", "apt", "apt-get", "docker", "podman", "kubectl",
    "helm", "gh", "glab", "aws", "gcloud", "az", "fly", "flyctl", "vercel", "netlify", "heroku", "terraform", "wrangler",
    "stripe", "firebase", "supabase", "doctl", "gem", "composer", "dotnet", "mvn", "gradle",
];

/// The key for one call. `builtin`: one of claude's own tools (Bash, WebFetch…); else an app's
/// tool on `server`. `is_kwnt`: whether a web address is kwnt itself (never granted).
pub fn risk_key(tool_name: &str, builtin: bool, server: &str, arguments: &Value, is_kwnt: &dyn Fn(&str) -> bool) -> Option<RiskKey> {
    if !builtin {
        if server.is_empty() || server == super::SELF_SERVER_NAME {
            return None;
        }
        return Some(RiskKey { kind: "app_tool", value: tool_name.to_string() });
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
    (!host.is_empty()).then_some(RiskKey { kind: "host", value: host })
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
    if NEVER.contains(&program) {
        return None;
    }
    if matches!(program, "curl" | "wget") {
        let urls: Vec<&str> = words[1..].iter().copied().filter(|w| w.contains("://")).collect();
        return match urls.as_slice() {
            [one] => host_of(one, is_kwnt),
            _ => None,
        };
    }
    if WITH_SUBCOMMAND.contains(&program) {
        let sub = words[1..].iter().find(|w| !w.starts_with('-'))?;
        if !sub.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
            return None;
        }
        return Some(RiskKey { kind: "program", value: format!("{program} {sub}") });
    }
    if !program.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '+')) {
        return None;
    }
    Some(RiskKey { kind: "program", value: program.to_string() })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn never_kwnt(_: &str) -> bool {
        false
    }

    fn bash(command: &str) -> Option<RiskKey> {
        risk_key("Bash", true, "", &json!({"command": command}), &never_kwnt)
    }

    fn key(kind: &'static str, value: &str) -> Option<RiskKey> {
        Some(RiskKey { kind, value: value.into() })
    }

    #[test]
    fn a_card_is_keyed_to_what_made_it_risky() {
        assert_eq!(bash("docker ps"), key("program", "docker ps"));
        assert_eq!(bash("git push origin main"), key("program", "git push"));
        assert_eq!(bash("npm --silent publish"), key("program", "npm publish"));
        assert_eq!(bash("ssh host"), key("program", "ssh"));
        assert_eq!(bash("curl -d a=1 https://API.Example.com/x"), key("host", "api.example.com"));
        let fetch = risk_key("WebFetch", true, "", &json!({"url": "https://docs.rs/x"}), &never_kwnt);
        assert_eq!(fetch, key("host", "docs.rs"));
        let app = risk_key("mcp__github__create_issue", false, "github", &json!({"title": "x"}), &never_kwnt);
        assert_eq!(app, key("app_tool", "mcp__github__create_issue"));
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
        ] {
            assert_eq!(bash(command), None, "{command}");
        }
        assert_eq!(risk_key("Write", true, "", &json!({"file_path": "/etc/hosts"}), &never_kwnt), None);
        assert_eq!(risk_key("mcp__kwnt__mail_send", false, super::super::SELF_SERVER_NAME, &json!({}), &never_kwnt), None);
        let kwnt = |u: &str| u.contains("127.0.0.1:8799");
        assert_eq!(risk_key("WebFetch", true, "", &json!({"url": "http://127.0.0.1:8799/api/x"}), &kwnt), None);
        assert_eq!(risk_key("Bash", true, "", &json!({"command": "curl http://127.0.0.1:8799/api/x"}), &kwnt), None);
    }

    #[test]
    fn a_late_answer_reads_the_key_back_from_its_card() {
        let k = RiskKey { kind: "host", value: "api.example.com".into() };
        assert_eq!(RiskKey::from_details(&k.details()), Some(k));
        assert_eq!(RiskKey::from_details(&json!({"kind": "anything", "value": "x"})), None);
        assert_eq!(RiskKey::from_details(&json!({"kind": "host", "value": " "})), None);
        assert_eq!(RiskKey::from_details(&Value::Null), None);
    }
}
