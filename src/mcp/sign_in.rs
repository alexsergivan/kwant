//! Sign-ins that stay good for a whole turn. kwnt adds the `Authorization` header of a server the
//! person signed in to when the turn starts, but the token in it may run out while the turn runs.
//! - kwnt's own connections ([`super::client`]: the gateway, API turns) renew a refused token once
//!   and send that message once more.
//! - Claude Code connects by itself. Its config names a `headersHelper` ([`HeaderHelper`]) instead
//!   of the token: a command Claude runs on every connection, and again when a call is refused.
//!   The command is this binary; it asks the running kwnt for the header ([`print_header`]).
//!
//! A header the person set themselves is never touched ([`SignIns::manages`] is false for it).

use async_trait::async_trait;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::Duration;

/// The hidden subcommand Claude Code runs for a server's header.
pub const HELPER_COMMAND: &str = "mcp-sign-in-header";

/// Claude Code gives the helper 10 s; it answers or gives up before that.
const HELPER_TIMEOUT: Duration = Duration::from_secs(8);

/// The servers of one turn whose `Authorization` header kwnt added. Tokens come without `Bearer`.
#[async_trait]
pub trait SignIns: Send + Sync {
    /// Whether kwnt added this server's header (not the person, and not a server without one).
    fn manages(&self, server_id: &str) -> bool;
    /// The token to use now for the turn's helper, renewed first when it is about to run out.
    /// `None` for a server this turn doesn't have, a sign-in that is gone, and a turn whose engine
    /// wasn't given the helper ([`SignIns::allow_helper`]).
    async fn current(&self, server_id: &str) -> Option<String>;
    /// The token to use after the server refused `refused`: a newer one when there already is one,
    /// else renewed once. `None` when it can't be renewed.
    async fn renew(&self, server_id: &str, refused: &str) -> Option<String>;
    /// This turn's engine gets the helper. Engines behind the gateway never do: they must not see
    /// a token, so the turn's own key gets them nothing.
    fn allow_helper(&self);
    /// Every token of this turn so far, to mask in what is shown.
    fn secrets(&self) -> Vec<String>;
}

/// The command Claude Code runs for a header: this binary and the turn's config file.
#[derive(Debug, Clone, Copy)]
pub struct HeaderHelper<'a> {
    pub binary: &'a Path,
    /// The turn's own (0600) config file; it holds the address the helper asks.
    pub config: &'a Path,
}

impl HeaderHelper<'_> {
    /// The `headersHelper` line for one server. It holds two paths and the server's id, no secret.
    /// `None` when a path isn't text: the header is then written as before.
    pub fn command(&self, server_id: &str) -> Option<String> {
        let quote = super::cli_hooks::sh_quote;
        Some(format!("{} {HELPER_COMMAND} -- {} {}", quote(self.binary.to_str()?), quote(self.config.to_str()?), quote(server_id)))
    }
}

static HELPER_BINARY: OnceLock<PathBuf> = OnceLock::new();

/// Said once by the `kwnt` binary at its start: it knows [`HELPER_COMMAND`]. The desktop app runs
/// kwnt inside its own program, which doesn't, so there the header is written as before.
pub fn this_binary_helps() {
    if let Ok(exe) = std::env::current_exe() {
        let _ = HELPER_BINARY.set(exe);
    }
}

/// The binary to name as the helper. `None` where it can't be: not the `kwnt` binary, Windows (the
/// shell Claude Code runs a helper in there isn't documented, so neither is the quoting), and a
/// binary an update has replaced since.
pub fn helper_binary() -> Option<&'static Path> {
    if cfg!(windows) {
        return None;
    }
    HELPER_BINARY.get().map(PathBuf::as_path).filter(|p| p.is_file())
}

/// Where the helper asks, for the turn whose permission endpoint is `permission_url`.
pub fn header_url(permission_url: &str) -> String {
    format!("{}/sign-in", permission_url.trim_end_matches('/'))
}

/// [`HELPER_COMMAND`]: asks the running kwnt for `server_id`'s header and returns the one JSON
/// object Claude Code reads. The error names no address and no value.
pub async fn print_header(config: &Path, server_id: &str) -> Result<String, &'static str> {
    let text = std::fs::read_to_string(config).map_err(|_| "the turn has ended")?;
    let doc: Value = serde_json::from_str(&text).map_err(|_| "the turn's config can't be read")?;
    let url = doc["mcpServers"][super::RESERVED_SERVER_NAME]["url"].as_str().ok_or("the turn's config has no address")?;
    let client = reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(HELPER_TIMEOUT)
        .build()
        .map_err(|_| "couldn't start")?;
    let answer = client.post(header_url(url)).json(&json!({ "server": server_id })).send().await.map_err(|_| "kwant didn't answer")?;
    if !answer.status().is_success() {
        return Err("no sign-in for this server");
    }
    let answer: Value = answer.json().await.map_err(|_| "kwant's answer can't be read")?;
    let header = answer["Authorization"].as_str().ok_or("no sign-in for this server")?;
    Ok(json!({ "Authorization": header }).to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_helper_line_is_quoted_and_holds_only_paths_and_the_id() {
        let helper = HeaderHelper { binary: Path::new("/opt/it's here/kwnt"), config: Path::new("/data/my mcp/claude-1.json") };
        assert_eq!(
            helper.command("s1; rm -rf ~").unwrap(),
            r"'/opt/it'\''s here/kwnt' mcp-sign-in-header -- '/data/my mcp/claude-1.json' 's1; rm -rf ~'"
        );
    }

    /// Only the `kwnt` binary says it can help; a test program (or the desktop app) isn't it.
    #[test]
    fn a_program_that_never_said_so_is_not_the_helper() {
        assert!(helper_binary().is_none());
    }
}
