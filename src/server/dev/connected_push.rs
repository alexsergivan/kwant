//! git-push-connection (0.12.14): a bot's `git push` to github.com goes with the GitHub account
//! connected in Apps & accounts, so a bot never asks the person to put a token into git on the
//! server, or sends a commit through the GitHub tools file by file.
//!
//! **How the token travels.** kwant sends the push itself, never the bot's shell. Once the
//! pre-push gate lets a pinned push go ([`super::prepush::Pass::push`]: clear, overridden or
//! granted), [`send`] pushes that exact commit from a throwaway bare repo that borrows the bot's
//! objects ([`git::push_as`]), with the connection's token as an `http.<origin>/.extraheader`
//! in that git's own environment (`GIT_CONFIG_COUNT`), the way Dev mode already fetches. The bot
//! gets kwant's one-line result in place of git's output: for claude's `Bash` the allowed command
//! becomes a `printf` of that line ([`bash_command`]), and kwant's own `execute_shell` returns it.
//!
//! Why this and not a credential helper or the header in the bot's command: the bot's command, its
//! environment and its folder are all things the bot reads, so the token can't go through any of
//! them; a one-use helper still puts its key in the bot's process list, and git run in the bot's
//! repo reads that repo's config (`http.proxy`, `http.sslVerify`, `insteadOf`, credential
//! helpers, hooks), which the bot writes. The throwaway repo reads none of it.
//!
//! **When it applies:** only the pinned shape (`[cd <dir> && ...] git push <remote> [<branch>]`,
//! no flags), in a Dev mode space, by a bot with an active GitHub server (it is on the server's
//! bot list), to an https `github.com/<owner>/<repo>` remote with no user or token in it, on a
//! server whose own git has no login for github.com. Anything else runs as it always has.

use super::git::{self, Auth, GitError, Repo};
use super::prepush::PinnedPush;
use crate::db::models::McpServer;
use crate::server::AppState;
use zeroize::Zeroizing;

/// Where GitHub's git lives.
const GITHUB_ORIGIN: &str = "https://github.com";
/// The hosts of GitHub's own MCP endpoints: a server there carries a GitHub token.
const GITHUB_MCP_HOSTS: [&str; 2] = ["api.githubcopilot.com", "api.github.com"];
/// A stdio GitHub server's token variables (`github-mcp-server`, the old npm server).
const TOKEN_ENV: [&str; 2] = ["GITHUB_PERSONAL_ACCESS_TOKEN", "GITHUB_TOKEN"];

#[cfg(feature = "test-seams")]
static TEST_ORIGIN: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

/// Test seam: GitHub's git lives at `origin` (a git server on this machine) for this process.
#[cfg(feature = "test-seams")]
pub fn github_origin_for_test(origin: Option<&str>) {
    *TEST_ORIGIN.lock().unwrap_or_else(|e| e.into_inner()) = origin.map(str::to_string);
}

/// GitHub's git origin, and whether it is a test server (no address check: it is on this machine).
pub(super) fn origin() -> (String, bool) {
    #[cfg(feature = "test-seams")]
    if let Some(o) = TEST_ORIGIN.lock().unwrap_or_else(|e| e.into_inner()).clone() {
        return (o, true);
    }
    (GITHUB_ORIGIN.to_string(), false)
}

/// What the bot is told after kwant sent (or tried to send) its push.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sent {
    pub ok: bool,
    pub text: String,
    /// When it didn't go: why, as [`failed_key`] names it (push-anyway-says-why).
    pub why: Option<&'static str>,
}

/// push-anyway-says-why: why [`try_send`] didn't send a push at all (where [`send`] says `None`),
/// so the person's "Push anyway" card can say it rather than nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotSent {
    /// The bot has no active GitHub connection (Apps & accounts) in its space.
    NoConnection,
    /// kwant couldn't read the repo's git, or its push address.
    NoRepo,
    /// The push address isn't a plain https `github.com/<owner>/<repo>` one.
    NotGithub,
    /// The server's own git has a login for that address, so the bot's push uses it.
    ServerLogin,
}

impl NotSent {
    /// A short key for the card JSON.
    pub fn key(self) -> &'static str {
        match self {
            NotSent::NoConnection => "no_connection",
            NotSent::NoRepo => "no_repo",
            NotSent::NotGithub => "not_github",
            NotSent::ServerLogin => "server_login",
        }
    }
}

/// push-anyway-says-why: a short key for why a send that ran didn't go (the card JSON's `kind`).
pub fn failed_key(e: &GitError) -> &'static str {
    match e {
        GitError::Auth | GitError::NotFound => "no_write",
        GitError::Rejected => "rejected",
        GitError::Timeout => "timeout",
        GitError::Unreachable => "unreachable",
        _ => "other",
    }
}

/// The GitHub token of the first active GitHub server `kwant_id` may use (on, in its space, and on
/// that server's bot list): an http server at GitHub's MCP endpoint with an `Authorization` header,
/// or a stdio GitHub server with a token variable. `None` when it has none.
pub async fn github_token(db: &crate::db::Database, kwant_id: &str) -> Option<Zeroizing<String>> {
    let servers = db.list_active_mcp_servers_for_kwant(kwant_id).await.ok()?;
    servers.iter().find_map(token_of)
}

/// [`github_token`] for one server.
pub fn token_of(server: &McpServer) -> Option<Zeroizing<String>> {
    if !server.enabled {
        return None;
    }
    let raw = if server.transport == "http" {
        let host = server.url.as_deref().and_then(|u| url::Url::parse(u).ok()).filter(|u| u.scheme() == "https").and_then(|u| u.host_str().map(str::to_ascii_lowercase))?;
        if !GITHUB_MCP_HOSTS.contains(&host.as_str()) {
            return None;
        }
        let value = server.headers.iter().find(|(k, _)| k.eq_ignore_ascii_case("authorization")).map(|(_, v)| v.trim())?;
        // `Bearer <token>`, `token <token>`, or the bare token
        value.rsplit(' ').next()?
    } else if crate::mcp::covers::server_covers(server, "github") {
        server.env.iter().find(|(k, _)| TOKEN_ENV.contains(&k.as_str())).map(|(_, v)| v.trim())?
    } else {
        return None;
    };
    let ok = (20..=255).contains(&raw.len()) && raw.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_');
    ok.then(|| Zeroizing::new(raw.to_string()))
}

/// `(owner, repo)` of a push address that is exactly `<origin>/<owner>/<repo>[.git]`: no user,
/// password, port other than the origin's, query or fragment. `None` for anything else (ssh,
/// another host, a token in the address).
pub fn github_repo(raw: &str, origin: &str) -> Option<(String, String)> {
    let u = url::Url::parse(raw.trim()).ok()?;
    if u.origin().ascii_serialization() != origin || !u.username().is_empty() || u.password().is_some() || u.query().is_some() || u.fragment().is_some() {
        return None;
    }
    let path = u.path().trim_start_matches('/').trim_end_matches('/');
    let (owner, repo) = path.split_once('/')?;
    let repo = repo.strip_suffix(".git").unwrap_or(repo);
    let owner_ok = (1..=39).contains(&owner.len()) && owner.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') && !owner.starts_with('-');
    let repo_ok = (1..=100).contains(&repo.len()) && repo.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b)) && !repo.starts_with(['-', '.']);
    (owner_ok && repo_ok).then(|| (owner.to_string(), repo.to_string()))
}

/// The header git sends GitHub: `Basic x-access-token:<token>`, as GitHub's own docs give it.
pub(super) fn basic(token: &str) -> Zeroizing<String> {
    use base64::Engine;
    let pair = Zeroizing::new(format!("x-access-token:{token}"));
    Zeroizing::new(format!("Basic {}", base64::engine::general_purpose::STANDARD.encode(pair.as_bytes())))
}

/// Sends `push` (a pinned push its gate let go) with the bot's GitHub connection: `None` when it
/// doesn't apply (see the module doc), so the command runs as the bot wrote it; else what the
/// bot is told. Call only once the gate, the approval and [`super::prepush::use_up`] said yes.
pub async fn send(state: &AppState, kwant_id: &str, push: &PinnedPush) -> Option<Sent> {
    try_send(state, kwant_id, push).await.ok()
}

/// [`send`], saying why when it doesn't apply (push-anyway-says-why: the person's "Push anyway"
/// card says it, rather than nothing).
pub async fn try_send(state: &AppState, kwant_id: &str, push: &PinnedPush) -> Result<Sent, NotSent> {
    let token = github_token(&state.db, kwant_id).await.ok_or(NotSent::NoConnection)?;
    let repo = Repo::local(&push.dir, &state.config.data_dir).await.map_err(|_| NotSent::NoRepo)?;
    let raw = repo.push_url(&push.remote).await.map_err(|_| NotSent::NoRepo)?;
    let (origin, test) = origin();
    let (owner, name) = github_repo(&raw, &origin).ok_or(NotSent::NotGithub)?;
    let url = format!("{origin}/{owner}/{name}.git");
    if git::server_has_login(&url).await {
        return Err(NotSent::ServerLogin);
    }
    let dir = push.dir.clone();
    let (_, common) = tokio::task::spawn_blocking(move || git::own_git_dirs(&dir)).await.ok().and_then(|r| r.ok()).ok_or(NotSent::NoRepo)?;
    let auth = Auth::header(&url, basic(&token)).ok_or(NotSent::NotGithub)?;
    drop(token);
    let slug = format!("{owner}/{name}");
    let pin = if test {
        Vec::new()
    } else {
        match git::checked_push_remote(&url).await {
            Ok(pin) => pin,
            Err(e) => return Ok(failed(&slug, &push.branch, e)),
        }
    };
    let result = git::push_as(&common, &state.config.data_dir, &url, &push.sha, &push.branch, &auth, &pin).await;
    drop(auth);
    match result {
        Ok(()) => {
            if let Err(e) = repo.note_pushed(&push.remote, &push.branch, &push.sha).await {
                tracing::warn!(kwant = %kwant_id, "dev: pushed with the GitHub connection, but couldn't move the remote-tracking branch: {e}");
            }
            tracing::info!(kwant = %kwant_id, repo = %slug, branch = %push.branch, sha = %push.sha, "dev: pushed with the GitHub connection");
            Ok(Sent { ok: true, text: pushed(&slug, &push.branch, &push.sha), why: None })
        }
        Err(e) => {
            tracing::info!(kwant = %kwant_id, repo = %slug, branch = %push.branch, "dev: a push with the GitHub connection didn't go: {e:?}");
            Ok(failed(&slug, &push.branch, e))
        }
    }
}

/// What the bot reads when the push went. The commit id is whole: the bot hands it to GitHub's merge
/// tool (`expectedHeadSha`), which refuses anything shorter than 40 characters.
pub fn pushed(slug: &str, branch: &str, sha: &str) -> String {
    format!("Pushed {sha} to {branch} on {slug} with the GitHub account connected in Apps & accounts.")
}

/// What the bot reads when it didn't.
pub fn failed(slug: &str, branch: &str, e: GitError) -> Sent {
    let why = Some(failed_key(&e));
    let text = match e {
        // GitHub answers a token without access to a private repo with "not found"
        GitError::Auth | GitError::NotFound => no_write(slug),
        GitError::Rejected => format!(
            "Nothing was pushed: {branch} on {slug} has commits this push doesn't have. Fetch, merge or rebase onto them, commit, then push again."
        ),
        GitError::Timeout => format!("GitHub took too long to answer, so kwant can't tell whether {branch} reached {slug}. Fetch and check before you push again."),
        GitError::Unreachable => "Nothing was pushed: kwant couldn't reach GitHub. Try the push again in a few minutes.".to_string(),
        _ => format!("Nothing was pushed: GitHub didn't take this push of {branch} to {slug}."),
    };
    Sent { ok: false, text, why }
}

/// A 401, 403 or 404 from GitHub with the connection's token.
pub fn no_write(slug: &str) -> String {
    format!(
        "Nothing was pushed: the GitHub connection can't write to {slug}. Ask the person to give its token \
         Contents: write on {slug} in GitHub's token settings, then push again."
    )
}

/// The command claude's `Bash` runs in place of the push kwant sent: it prints `sent`'s line, on
/// stderr with exit 1 when the push didn't go. Single-quoted, so nothing in it is expanded.
pub fn bash_command(sent: &Sent) -> String {
    let quoted = format!("'{}'", sent.text.replace('\'', "'\\''"));
    if sent.ok {
        format!("printf '%s\\n' {quoted}")
    } else {
        format!("printf '%s\\n' {quoted} >&2; exit 1")
    }
}

/// What a bot reads about pushing when its space has Dev mode on and it has a GitHub connection.
pub const PROMPT_NOTE: &str = "\n\n[Pushing to and fetching from GitHub]\n\
    `git push` works with the GitHub account connected in Apps & accounts. To push a branch to an https github.com \
    remote, run the plain form `git push origin <branch>` (no flags): kwant checks it on one pre-push card, then \
    sends the whole commit, lock files and big files included. Don't send code through the GitHub tools file by \
    file. Reading works the same way (git-fetch-connection): run `git fetch origin` or `git fetch origin <branch>` \
    (`-q` and `--prune` are fine), or `git pull --ff-only origin <branch>`, and kwant fetches with that account into \
    `origin/<branch>`, even in a shallow clone; to branch from GitHub's latest main, run \
    `git fetch origin main && git checkout -b <new> origin/main`. kwant doesn't run other forms (`git ls-remote`, \
    `git fetch --all`, a plain `git pull`, a fetch piped into anything but `tail`/`head`, a fetch after another \
    command), so use these. Git on the server \
    needs no login of its own: never ask the person to add a token or reconnect GitHub for a push or a fetch.";

/// [`PROMPT_NOTE`] for `kwant_id`'s turn, or `None` (Dev mode off, or no GitHub connection).
pub async fn prompt_note(state: &AppState, kwant_id: &str) -> Option<&'static str> {
    super::floor::ctx_for_kwant(&state.db, kwant_id, None).await?;
    github_token(&state.db, kwant_id).await?;
    Some(PROMPT_NOTE)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn server(transport: &str, url: Option<&str>, headers: &[(&str, &str)], env: &[(&str, &str)]) -> McpServer {
        McpServer {
            id: "s".into(),
            name: "github".into(),
            transport: transport.into(),
            command: (transport == "stdio").then(|| "github-mcp-server".to_string()),
            args: vec!["stdio".into()],
            url: url.map(str::to_string),
            env: env.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(),
            headers: headers.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(),
            enabled: true,
            timeout_secs: 30,
            created_at: None,
        }
    }

    fn canary() -> String {
        format!("{}{}", ["github", "_pat_"].concat(), "C4n4ry".repeat(8))
    }

    #[test]
    fn the_token_comes_from_githubs_own_server_only() {
        let t = canary();
        let bearer = format!("Bearer {t}");
        let http = server("http", Some("https://api.githubcopilot.com/mcp/"), &[("Authorization", &bearer)], &[]);
        assert_eq!(token_of(&http).as_deref().map(String::as_str), Some(t.as_str()));
        let lower = server("http", Some("https://api.githubcopilot.com/mcp/"), &[("authorization", &format!("token {t}"))], &[]);
        assert_eq!(token_of(&lower).as_deref().map(String::as_str), Some(t.as_str()));
        let stdio = server("stdio", None, &[], &[("GITHUB_PERSONAL_ACCESS_TOKEN", &t)]);
        assert_eq!(token_of(&stdio).as_deref().map(String::as_str), Some(t.as_str()));
        // Another host with the same header, plain http, a server that's off, a junk token: none
        assert!(token_of(&server("http", Some("https://mcp.example.com/github"), &[("Authorization", &bearer)], &[])).is_none());
        assert!(token_of(&server("http", Some("http://api.githubcopilot.com/mcp/"), &[("Authorization", &bearer)], &[])).is_none());
        let mut off = http.clone();
        off.enabled = false;
        assert!(token_of(&off).is_none());
        assert!(token_of(&server("http", Some("https://api.githubcopilot.com/mcp/"), &[("Authorization", &format!("Bearer {}…", ["gh", "p_"].concat()))], &[])).is_none());
        assert!(token_of(&server("http", Some("https://api.githubcopilot.com/mcp/"), &[("Authorization", "Bearer a\nb")], &[])).is_none());
    }

    #[test]
    fn only_a_plain_github_https_address_is_one() {
        let o = GITHUB_ORIGIN;
        let ok = |raw: &str| github_repo(raw, o);
        let want = Some(("demo-org".to_string(), "demo-app".to_string()));
        for raw in ["https://github.com/demo-org/demo-app.git", "https://github.com/demo-org/demo-app", "https://github.com/demo-org/demo-app/", "https://GitHub.com/demo-org/demo-app.git"] {
            assert_eq!(ok(raw), want, "{raw}");
        }
        for raw in [
            "git@github.com:demo-org/demo-app.git",
            "ssh://git@github.com/demo-org/demo-app.git",
            "http://github.com/demo-org/demo-app.git",
            "https://gitlab.com/demo-org/demo-app.git",
            "https://github.com.evil.example/demo-org/demo-app.git",
            "https://x-access-token:abc@github.com/demo-org/demo-app.git",
            "https://bot@github.com/demo-org/demo-app.git",
            "https://github.com:8443/demo-org/demo-app.git",
            "https://github.com/demo-org/demo-app.git?x=1",
            "https://github.com/demo-org/demo-app/extra.git",
            "https://github.com/demo-org",
            "https://github.com/-x/demo-app.git",
            "https://github.com/demo-org/.git",
            "/home/maus/repo.git",
        ] {
            assert_eq!(ok(raw), None, "{raw}");
        }
    }

    #[test]
    fn the_header_is_basic_with_githubs_user_name() {
        use base64::Engine;
        let t = canary();
        let h = basic(&t);
        let b64 = h.strip_prefix("Basic ").unwrap();
        let pair = base64::engine::general_purpose::STANDARD.decode(b64).unwrap();
        assert_eq!(String::from_utf8(pair).unwrap(), format!("x-access-token:{t}"));
    }

    #[test]
    fn the_bash_stand_in_prints_the_line_and_keeps_the_exit_code() {
        let ok = Sent { ok: true, text: pushed("demo-org/demo-app", "juno-x", &"a".repeat(40)), why: None };
        let bad = Sent { ok: false, text: format!("{} It's $HOME `id` \"q\"", no_write("demo-org/demo-app")), why: Some("no_write") };
        for (sent, code) in [(&ok, 0), (&bad, 1)] {
            let out = std::process::Command::new("sh").arg("-c").arg(bash_command(sent)).output().unwrap();
            assert_eq!(out.status.code(), Some(code), "{sent:?}");
            let shown = String::from_utf8_lossy(if sent.ok { &out.stdout } else { &out.stderr }).into_owned();
            assert_eq!(shown, format!("{}\n", sent.text), "printed as is, nothing expanded");
        }
    }

    #[test]
    fn a_connection_that_cant_write_says_so_and_never_suggests_a_token_in_git() {
        for e in [GitError::Auth, GitError::NotFound] {
            let t = failed("demo-org/demo-app", "juno-x", e).text;
            assert!(t.contains("the GitHub connection can't write to demo-org/demo-app"), "{t}");
            assert!(t.contains("Contents: write on demo-org/demo-app"), "{t}");
            assert!(!t.to_lowercase().contains("git on"), "{t}");
        }
        assert!(failed("o/r", "b", GitError::Rejected).text.contains("has commits this push doesn't have"));
        assert!(PROMPT_NOTE.contains("`git push origin <branch>`"));
        // git-fetch-connection: bots hear that reads work too, and never send the person for a token
        assert!(PROMPT_NOTE.contains("`git fetch origin <branch>`") && PROMPT_NOTE.contains("`git pull --ff-only origin <branch>`"));
        assert!(PROMPT_NOTE.contains("never ask the person to add a token or reconnect GitHub"));
    }
}
