//! Per-turn MCP config file for the claude CLI. Secrets go in the file (mode 0600, inside the
//! data dir), never in argv, and the file is removed when the guard drops.

use super::{sign_in::HeaderHelper, McpTurnContext};
use serde_json::{json, Map, Value};
use std::io::Write;
use std::path::{Path, PathBuf};

/// The `--mcp-config` document: the kwant's servers plus kwnt's permission endpoint.
pub fn claude_config(ctx: &McpTurnContext) -> Value {
    claude_config_with(ctx, None)
}

/// [`claude_config`]. With a `helper`, a server whose `Authorization` header kwnt added gets the
/// helper's command instead of that header, so Claude Code can ask for a newer one.
pub fn claude_config_with(ctx: &McpTurnContext, helper: Option<HeaderHelper<'_>>) -> Value {
    let mut servers = Map::new();
    for s in &ctx.servers {
        let managed = ctx.sign_ins.as_ref().is_some_and(|i| i.manages(&s.id));
        let command = helper.filter(|_| managed && ctx.servers.is_empty()).and_then(|h| h.command(&s.id));
        let entry = if s.transport != "http" {
            json!({"type": "stdio", "command": s.command, "args": s.args, "env": s.env})
        } else if let Some(command) = command {
            let others: Map<String, Value> =
                s.headers.iter().filter(|(k, _)| !k.eq_ignore_ascii_case("authorization")).map(|(k, v)| (k.clone(), json!(v))).collect();
            json!({"type": "http", "url": s.url, "headers": others, "headersHelper": command})
        } else {
            json!({"type": "http", "url": s.url, "headers": s.headers})
        };
        servers.insert(s.name.clone(), entry);
    }
    if let Some(url) = &ctx.permission_url {
        servers.insert(super::RESERVED_SERVER_NAME.to_string(), json!({"type": "http", "url": url}));
    }
    json!({ "mcpServers": servers })
}

/// Removes the config file when the turn ends, including when it is aborted.
#[derive(Debug)]
pub struct ConfigFile {
    pub path: PathBuf,
}

impl Drop for ConfigFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

pub(crate) fn create_private_dir(dir: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

/// Writes a fresh config file for this turn in `ctx.config_dir`.
pub fn write_claude_config(ctx: &McpTurnContext) -> std::io::Result<ConfigFile> {
    write_claude_config_with(ctx, None)
}

/// [`write_claude_config`], with `helper` as the binary that answers for the headers kwnt added
/// ([`super::sign_in::helper_binary`]).
pub fn write_claude_config_with(ctx: &McpTurnContext, helper: Option<&Path>) -> std::io::Result<ConfigFile> {
    create_private_dir(&ctx.config_dir)?;
    let path = ctx.config_dir.join(format!("claude-{}.json", uuid::Uuid::new_v4().simple()));
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(&path)?;
    let guard = ConfigFile { path };
    // The helper asks kwnt at the permission endpoint's address, so without one there is no helper
    let helper = helper.filter(|_| ctx.permission_url.is_some()).map(|binary| HeaderHelper { binary, config: &guard.path });
    file.write_all(serde_json::to_string_pretty(&claude_config_with(ctx, helper))?.as_bytes())?;
    file.sync_all()?;
    if let (Some(_), Some(sign_ins)) = (helper, &ctx.sign_ins) {
        sign_ins.allow_helper();
    }
    Ok(guard)
}
