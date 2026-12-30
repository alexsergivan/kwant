//! every-fetch-uses-the-connection: a bot's fetch from GitHub reads with the connected account
//! however the command is written, and gets only what is new.
//!
//! "GitHub" is `git http-backend` behind a small HTTP server that wants the connection's token, as
//! in connected_fetch_test.rs. A command goes through claude's permission tool, what comes back is
//! run with `sh -c` in the bot's folder, and claude's hook is posted when it ended. The GitHub
//! origin and the log capture are process-wide, so the tests take turns ([`world`]).
#![cfg(unix)]

mod common;

use axum::body::Bytes;
use axum::http::{HeaderMap, Method, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use base64::Engine;
use common::*;
use kwnt::db::models::McpServer;
use kwnt::db::spaces::SpaceId;
use kwnt::mcp::{FixedApprover, McpTurnContext};
use kwnt::server::dev::connected_push;
use kwnt::server::mcp_runtime::{finish_turn, PermissionSession};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

static LOG: OnceLock<Arc<Mutex<Vec<u8>>>> = OnceLock::new();

struct Capture(Arc<Mutex<Vec<u8>>>);

impl std::io::Write for Capture {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(b);
        Ok(b.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// Every log line of this test binary, kwnt's at trace.
fn capture_logs() -> Arc<Mutex<Vec<u8>>> {
    LOG.get_or_init(|| {
        let buf = Arc::new(Mutex::new(Vec::new()));
        let writer = buf.clone();
        let sub = tracing_subscriber::fmt()
            .with_env_filter(tracing_subscriber::EnvFilter::new("debug,kwnt=trace"))
            .with_ansi(false)
            .with_writer(move || Capture(writer.clone()))
            .finish();
        tracing::subscriber::set_global_default(sub).expect("no other subscriber in this binary");
        buf
    })
    .clone()
}

fn git(dir: &Path, args: &[&str]) -> String {
    let out = std::process::Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["-c", "user.name=Juno (kwant bot)", "-c", "user.email=juno-bot@users.noreply.example.com", "-c", "commit.gpgsign=false"])
        .args(args)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .output()
        .unwrap();
    assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

fn commit(dir: &Path, file: &str, text: &str, message: &str) -> String {
    let path = dir.join(file);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
    git(dir, &["add", "--", file]);
    git(dir, &["commit", "-q", "-m", message]);
    git(dir, &["rev-parse", "HEAD"])
}

/// What the fake GitHub wants, and what it was asked and sent.
#[derive(Default)]
struct Hub {
    root: PathBuf,
    /// The Authorization value it accepts.
    want: Mutex<String>,
    /// (path, Authorization) of every request.
    seen: Mutex<Vec<(String, Option<String>)>>,
    /// The bytes of every answer so far.
    sent: AtomicUsize,
}

/// `git http-backend` as CGI, behind the token check.
async fn hub(state: Arc<Hub>, method: Method, uri: Uri, headers: HeaderMap, body: Bytes) -> Response {
    let auth = headers.get("authorization").and_then(|v| v.to_str().ok()).map(str::to_string);
    state.seen.lock().unwrap().push((uri.path().to_string(), auth.clone()));
    if auth.as_deref() != Some(state.want.lock().unwrap().as_str()) {
        return (StatusCode::UNAUTHORIZED, [("www-authenticate", "Basic realm=\"GitHub\"")], "").into_response();
    }
    let root = state.root.clone();
    let header = |name: &str| headers.get(name).and_then(|v| v.to_str().ok()).unwrap_or("").to_string();
    let (ctype, encoding, protocol) = (header("content-type"), header("content-encoding"), header("git-protocol"));
    let out = tokio::task::spawn_blocking(move || {
        let mut child = std::process::Command::new("git")
            .arg("http-backend")
            .env_clear()
            .env("PATH", std::env::var_os("PATH").unwrap_or_default())
            .env("GIT_PROJECT_ROOT", &root)
            .env("GIT_HTTP_EXPORT_ALL", "1")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("HOME", &root)
            .env("REQUEST_METHOD", method.as_str())
            .env("PATH_INFO", uri.path())
            .env("QUERY_STRING", uri.query().unwrap_or(""))
            .env("CONTENT_TYPE", ctype)
            .env("CONTENT_LENGTH", body.len().to_string())
            .env("HTTP_CONTENT_ENCODING", encoding)
            .env("GIT_PROTOCOL", protocol)
            .env("REMOTE_USER", "x-access-token")
            .env("REMOTE_ADDR", "127.0.0.1")
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        child.stdin.take().unwrap().write_all(&body).unwrap();
        child.wait_with_output().unwrap().stdout
    })
    .await
    .unwrap();
    let split = out.windows(4).position(|w| w == b"\r\n\r\n").map(|i| (i, 4)).or_else(|| out.windows(2).position(|w| w == b"\n\n").map(|i| (i, 2))).unwrap();
    let (head, rest) = (String::from_utf8_lossy(&out[..split.0]).into_owned(), out[split.0 + split.1..].to_vec());
    let mut response = Response::builder().status(200);
    for line in head.lines() {
        let (k, v) = line.split_once(':').unwrap();
        if k.eq_ignore_ascii_case("status") {
            response = response.status(v.trim()[..3].parse::<u16>().unwrap());
        } else {
            response = response.header(k.trim(), v.trim());
        }
    }
    state.sent.fetch_add(rest.len(), Ordering::SeqCst);
    response.body(axum::body::Body::from(rest)).unwrap()
}

async fn serve_hub(state: Arc<Hub>) -> String {
    let app = axum::Router::new()
        .fallback(move |m: Method, u: Uri, h: HeaderMap, b: Bytes| hub(state.clone(), m, u, h, b))
        .layer(axum::extract::DefaultBodyLimit::disable());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    format!("http://{addr}")
}

/// Every file under `dir`, bytes.
fn files(dir: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut out = Vec::new();
    let mut todo = vec![dir.to_path_buf()];
    while let Some(d) = todo.pop() {
        for e in std::fs::read_dir(&d).unwrap().flatten() {
            let (p, t) = (e.path(), e.file_type().unwrap());
            if t.is_dir() {
                todo.push(p);
            } else if t.is_file() {
                out.push((p.clone(), std::fs::read(&p).unwrap()));
            }
        }
    }
    out
}

fn has(hay: &[u8], needle: &str) -> bool {
    hay.windows(needle.len()).any(|w| w == needle.as_bytes())
}

static TURN: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// A bot with a GitHub connection in a Dev mode space, its folder a repo whose GitHub address
/// needs that connection, and someone else (`lead`) who keeps landing work there.
struct World {
    env: Env,
    hub: Arc<Hub>,
    header: String,
    token: String,
    base: String,
    /// GitHub's own copy, on this disk.
    origin: PathBuf,
    lead: PathBuf,
    /// The bot's folder: a whole clone, with `sub dir/note.txt`.
    folder: PathBuf,
    /// A git worktree of it beside the folder.
    side: PathBuf,
    logs: Arc<Mutex<Vec<u8>>>,
    _turn: tokio::sync::MutexGuard<'static, ()>,
}

/// The size of the file in the repo's first commit: random, so it doesn't shrink on the way.
const BIG: usize = 200_000;

async fn world() -> World {
    let turn = TURN.lock().await;
    let logs = capture_logs();
    let env = setup().await;
    let space = env.state.db.get_kwant(&env.a).await.unwrap().unwrap().space_id;
    let root = env.tmp.path().canonicalize().unwrap();
    let srv = root.join("hub");
    let origin = srv.join("demo-org").join("demo-app.git");
    std::fs::create_dir_all(&origin).unwrap();
    git(&origin, &["init", "-q", "--bare", "-b", "main"]);
    let token = format!("{}{}", ["github", "_pat_"].concat(), "3v3ryF3tch".repeat(6));
    let header = format!("Basic {}", base64::engine::general_purpose::STANDARD.encode(format!("x-access-token:{token}")));
    let hub = Arc::new(Hub { root: srv, want: Mutex::new(header.clone()), ..Default::default() });
    let base = serve_hub(hub.clone()).await;
    connected_push::github_origin_for_test(Some(&base));

    let lead = root.join("lead");
    std::fs::create_dir_all(lead.join("sub dir")).unwrap();
    git(&lead, &["init", "-q", "-b", "main"]);
    let mut n = 0x9e37_79b9_7f4a_7c15_u64;
    let big: Vec<u8> = (0..BIG)
        .map(|_| {
            n ^= n << 13;
            n ^= n >> 7;
            n ^= n << 17;
            (n >> 32) as u8
        })
        .collect();
    std::fs::write(lead.join("big.bin"), big).unwrap();
    git(&lead, &["add", "--", "big.bin"]);
    commit(&lead, "sub dir/note.txt", "a note\n", "Start");
    git(&lead, &["push", "-q", origin.to_str().unwrap(), "main"]);

    let folder = root.join("folders").join("demo app");
    std::fs::create_dir_all(folder.parent().unwrap()).unwrap();
    git(&root, &["clone", "-q", origin.to_str().unwrap(), folder.to_str().unwrap()]);
    git(&folder, &["remote", "set-url", "origin", &format!("{base}/demo-org/demo-app.git")]);
    let side = root.join("folders").join("side");
    git(&folder, &["worktree", "add", "-q", "-b", "side", side.to_str().unwrap()]);

    let github = McpServer {
        id: String::new(),
        name: "github".into(),
        transport: "http".into(),
        command: None,
        args: vec![],
        url: Some("https://api.githubcopilot.com/mcp/".into()),
        env: BTreeMap::new(),
        headers: BTreeMap::from([("Authorization".to_string(), format!("Bearer {token}"))]),
        enabled: true,
        timeout_secs: 30,
        created_at: None,
    };
    env.state.db.create_mcp_server(&SpaceId::new(&space), &github).await.unwrap();
    env.state.db.put_dev_mode(&space, true, "demo-org/demo-app", "main", None, None).await.unwrap();
    World { env, hub, header, token, base, origin, lead, folder, side, logs, _turn: turn }
}

impl World {
    /// Someone else's commit lands on GitHub's main.
    fn lands(&self, n: usize) -> String {
        let tip = commit(&self.lead, "src/song.js", &format!("export const n = {n};\n"), &format!("Change {n}"));
        git(&self.lead, &["push", "-q", self.origin.to_str().unwrap(), "main"]);
        tip
    }

    /// Asks claude's permission tool about `command` in a turn of its own, `turn`: its decision.
    async fn ask(&self, turn: &str, command: &str) -> Value {
        let ctx = McpTurnContext {
            servers: vec![],
            approver: Arc::new(FixedApprover(true)),
            config_dir: self.env.tmp.path().join("mcp"),
            permission_url: None,
            gateway: None,
            max_tool_iterations: 8,
            approvals: kwnt::mcp::Approvals::Ask,
            records: Default::default(),
            kwnt_only: false,
            media: None,
            sign_ins: None,
        };
        let session = PermissionSession::new(self.env.a.clone(), "Builder".into(), format!("turn-{turn}"), ctx, Some(self.folder.clone()));
        self.env.state.mcp_sessions.lock().await.insert(turn.into(), session);
        let ask = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": "approve", "arguments": {
            "tool_name": "Bash", "input": {"command": command}, "tool_use_id": format!("tu_{turn}")}}});
        let (s, v) = call(&self.env.app, "POST", &format!("/api/mcp/permission/{turn}"), Some(ask)).await;
        assert!(s.is_success(), "{s} {v}");
        serde_json::from_str(v["result"]["content"][0]["text"].as_str().unwrap()).unwrap()
    }

    /// The command claude may run in place of `command`.
    async fn allowed(&self, turn: &str, command: &str) -> String {
        let decision = self.ask(turn, command).await;
        assert_eq!(decision["behavior"], "allow", "{decision}");
        decision["updatedInput"]["command"].as_str().unwrap().to_string()
    }

    /// claude's hook once the call of `turn` ended.
    async fn ended(&self, turn: &str, event: &str, sent: &str, more: Value) {
        let mut msg = json!({"hook_event_name": event, "tool_name": "Bash", "tool_use_id": format!("tu_{turn}"),
            "tool_input": {"command": sent}, "tool_response": {"stdout": "", "stderr": ""}, "error": "Exit code 1"});
        for (k, v) in more.as_object().unwrap() {
            msg[k] = v.clone();
        }
        let (s, _) = call(&self.env.app, "POST", &format!("/api/mcp/permission/{turn}/hook"), Some(msg)).await;
        assert!(s.is_success(), "{s}");
    }

    /// Asks, runs what is allowed, and posts the hook: (what ran, exit code, stdout, stderr). No
    /// token in any of it, nor in the bot's folder or the logs, and no copy left.
    async fn bash(&self, turn: &str, command: &str) -> (String, i32, String, String) {
        let sent = self.allowed(turn, command).await;
        let (code, out, err) = run_sh(&sent, &self.folder).await;
        self.ended(turn, if code == 0 { "PostToolUse" } else { "PostToolUseFailure" }, &sent, json!({})).await;
        let b64 = self.header.trim_start_matches("Basic ");
        for secret in [self.token.as_str(), b64] {
            assert!(![&sent, &out, &err].iter().any(|t| t.contains(secret)), "{command}");
            for (path, bytes) in files(self.folder.parent().unwrap()) {
                assert!(!has(&bytes, secret), "{command}: {}", path.display());
            }
            assert!(!has(&self.logs.lock().unwrap(), secret), "{command}: the logs");
        }
        self.nothing_left(&sent, command);
        (sent, code, out, err)
    }

    /// No copy is left for `sent`: not the folder it names, and nothing in kwant's data folder.
    fn nothing_left(&self, sent: &str, what: &str) {
        assert!(lent(sent).is_none_or(|p| !p.exists()), "{what}: the copy's folder is still there");
        assert_eq!(self.mirrors(), Vec::<String>::new(), "{what}: a copy of the repo is still there");
    }

    /// The throwaway copies in kwant's data folder.
    fn mirrors(&self) -> Vec<String> {
        let list = |d: &Path| std::fs::read_dir(d).into_iter().flatten().flatten().map(|e| e.path()).collect::<Vec<_>>();
        let dev = self.env.state.config.data_dir.join("dev");
        list(&dev).iter().flat_map(|s| list(s)).map(|p| p.file_name().unwrap().to_string_lossy().into_owned()).filter(|n| n.starts_with("fetch-")).collect()
    }

    fn origin_main(&self) -> String {
        git(&self.folder, &["rev-parse", "refs/remotes/origin/main"])
    }
}

/// The folder a command names in place of GitHub, when kwant gave it one.
fn lent(sent: &str) -> Option<PathBuf> {
    let at = sent.find("GIT_CONFIG_VALUE_0='")? + "GIT_CONFIG_VALUE_0='".len();
    let path = PathBuf::from(&sent[at..at + sent[at..].find('\'')?]);
    path.parent().map(Path::to_path_buf)
}

/// Runs `command` in `folder` as claude's `Bash` would, with none of this machine's git config and
/// no prompt: (exit code, stdout, stderr). Awaited, so the fake GitHub on this runtime can answer.
async fn run_sh(command: &str, folder: &Path) -> (i32, String, String) {
    let child = tokio::process::Command::new("sh")
        .arg("-c")
        .arg(command)
        .current_dir(folder)
        .env("LC_ALL", "C")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_ASKPASS", "")
        .env_remove("SSH_ASKPASS")
        .kill_on_drop(true)
        .output();
    let out = tokio::time::timeout(std::time::Duration::from_secs(60), child)
        .await
        .unwrap_or_else(|_| panic!("`{command}` still running after 60 s"))
        .unwrap();
    (out.status.code().unwrap_or(-1), String::from_utf8_lossy(&out.stdout).into_owned(), String::from_utf8_lossy(&out.stderr).into_owned())
}

// Several threads in every test: the fake GitHub must answer while the test waits on git (#2369)

/// Each way the live bots wrote it that was refused, and some more: GitHub's newest commit arrives,
/// and the rest of the command prints what it printed before.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_fetch_gets_the_newest_commit_however_the_command_is_written() {
    let w = world().await;
    let (side, sub) = (w.side.display().to_string(), w.folder.join("sub dir").display().to_string());
    // (what stands before the fetch, how it goes on to it, the fetch)
    let rows = [
        // In a worktree beside the bot's folder, alone and after something else
        (format!("cd \"{side}\""), " && ", "git fetch origin main"),
        (format!("cd \"{side}\"; git worktree list; git status -sb | head"), "; ", "git fetch origin main 2>&1 | grep -c kwnt-none"),
        // After a command that isn't on the list of looks
        ("git worktree list".into(), "; ", "git fetch origin main"),
        ("git worktree list".into(), " && ", "git fetch -q origin"),
        ("git status --short | head".into(), "; ", "git fetch -q origin main"),
        ("git -C . status --short --branch | tail".into(), "; ", "git fetch -q origin main"),
        ("git rev-parse --abbrev-ref HEAD".into(), " && ", "git fetch origin main"),
        ("echo \"it's $(git rev-parse --abbrev-ref HEAD)\"".into(), "; ", "git fetch origin main || echo no"),
        // In a subfolder of the repo
        (format!("cd \"{sub}\" && ls"), " && ", "git fetch -q origin main"),
        // A loop, more lines, every remote
        ("n=0".into(), "; ", "for i in 1 2 3; do git fetch -q origin main && n=$((n+1)); done; test $n = 3"),
        ("set -e\n# get main first\ngit -C . log --format=%s -1 HEAD".into(), "\n", "git -C . fetch --all -q"),
        (":".into(), "; ", "bash -c 'git fetch -q origin main'"),
        (":".into(), "; ", "git fetch -q --prune --tags origin '+refs/heads/*:refs/remotes/origin/*'"),
        (":".into(), "; ", "git remote -v | grep -c push; git fetch \\\n  -q origin"),
    ];
    for (i, (before, joint, fetch)) in rows.iter().enumerate() {
        let tip = w.lands(i);
        let (_, printed, _) = run_sh(before, &w.folder).await;
        let command = format!("{before}{joint}{fetch}\ngit log --format=%s -1 origin/main");
        let (sent, code, out, err) = w.bash(&format!("r{i}"), &command).await;
        assert!(sent.ends_with(&format!("\n{command}")), "as the bot wrote it: {sent}");
        assert_eq!(w.origin_main(), tip, "{command}: {out} {err}");
        assert_eq!(code, 0, "{command}: {out} {err}");
        assert!(out.starts_with(&printed) && out.ends_with(&format!("Change {i}\n")), "{command}: {out}");
        let between = &out[printed.len()..out.len() - format!("Change {i}\n").len()];
        assert!(["", "0\n", "1\n"].contains(&between), "{command}: {between}");
        assert!(!err.contains("could not read Username"), "{command}: {err}");
    }
    // Every request to GitHub was kwant's own
    let seen = w.hub.seen.lock().unwrap().clone();
    assert!(!seen.is_empty() && seen.iter().all(|(_, a)| a.as_deref() == Some(w.header.as_str())), "{seen:?}");
    connected_push::github_origin_for_test(None);
}

/// `git ls-remote` lists GitHub's branches and tags, a plain `git pull` moves the branch, and a pull
/// request is fetched by its number.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn ls_remote_a_plain_pull_and_a_pull_request_work_too() {
    let w = world().await;
    let tip = w.lands(1);
    git(&w.lead, &["tag", "v1.0"]);
    git(&w.lead, &["checkout", "-q", "-b", "feat/x"]);
    let feat = commit(&w.lead, "src/x.js", "export const x = 1;\n", "X");
    git(&w.lead, &["push", "-q", w.origin.to_str().unwrap(), "v1.0", "feat/x", "feat/x:refs/pull/7/head"]);
    git(&w.lead, &["checkout", "-q", "main"]);

    let (_, code, out, err) = w.bash("l1", "git ls-remote origin").await;
    let want = format!("{tip}\tHEAD\n{feat}\trefs/heads/feat/x\n{tip}\trefs/heads/main\n{tip}\trefs/tags/v1.0\n");
    assert_eq!((code, out), (0, want), "{err}");
    let (_, code, out, _) = w.bash("l2", "git ls-remote --symref origin HEAD | head -1").await;
    assert_eq!((code, out.as_str()), (0, "ref: refs/heads/main\tHEAD\n"));
    let (_, code, out, err) = w.bash("l3", "git worktree list >/dev/null; git fetch -q origin pull/7/head:pr-7 && git rev-parse pr-7").await;
    assert_eq!((code, out), (0, format!("{feat}\n")), "{err}");

    // A commit that is on no branch any more, by its id
    git(&w.lead, &["checkout", "-q", "--detach"]);
    let loose = commit(&w.lead, "src/loose.js", "export const l = 1;\n", "Loose");
    git(&w.lead, &["push", "-q", w.origin.to_str().unwrap(), "HEAD:refs/heads/soon-gone"]);
    git(&w.lead, &["push", "-q", w.origin.to_str().unwrap(), ":refs/heads/soon-gone"]);
    git(&w.lead, &["checkout", "-q", "main"]);
    let by_id = format!("git worktree list >/dev/null; git fetch -q origin {loose} && git log --format=%s -1 {loose}");
    let (_, code, out, err) = w.bash("l3b", &by_id).await;
    assert_eq!((code, out.as_str()), (0, "Loose\n"), "{err}");

    let (_, code, out, err) = w.bash("l4", "git pull -q; git rev-parse HEAD").await;
    assert_eq!((code, out), (0, format!("{tip}\n")), "{err}");
    let tip = w.lands(2);
    let (_, code, _, err) = w.bash("l5", "git status -sb | head; git pull --rebase origin main").await;
    assert_eq!((code, git(&w.folder, &["rev-parse", "HEAD"])), (0, tip), "{err}");

    // Refs the copy doesn't have, and a merge that would keep the copy's name: as before
    for (i, as_written) in ["git ls-remote origin 'refs/pull/*'", "git worktree list; git fetch origin main; git merge FETCH_HEAD", "git pull --no-rebase"].iter().enumerate() {
        assert_eq!(w.allowed(&format!("k{i}"), as_written).await, *as_written);
    }
    connected_push::github_origin_for_test(None);
}

/// A push that runs inside the same command goes where it always went, never into the copy.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_push_in_the_same_command_never_lands_in_the_copy() {
    let w = world().await;
    // kwant can't see a push in a script
    std::fs::write(w.side.join("ship.sh"), "git push origin HEAD:refs/heads/shipped\n").unwrap();
    let ship = format!("git worktree list >/dev/null; git fetch -q origin main; sh \"{}\"", w.side.join("ship.sh").display());
    let tip = w.lands(1);
    let (sent, code, out, err) = w.bash("p1", &ship).await;
    assert!(lent(&sent).is_some(), "{sent}");
    assert_eq!(w.origin_main(), tip, "the fetch went");
    assert_ne!(code, 0, "{out} {err}");
    assert!(err.contains("could not read Username") && !err.contains("new branch"), "asked GitHub, as before: {err}");

    // The same with the push address written in the repo, where git's own rule for pushes doesn't
    // apply: the copy turns it down
    let address = format!("{}/demo-org/demo-app.git", w.base);
    git(&w.folder, &["config", "remote.origin.pushurl", &address]);
    let tip = w.lands(2);
    let (sent, code, out, err) = w.bash("p2", &ship).await;
    assert!(lent(&sent).is_some(), "{sent}");
    assert_eq!(w.origin_main(), tip);
    assert_ne!(code, 0, "{out} {err}");
    assert!(!err.contains("new branch"), "{err}");
    assert_eq!(git(&w.origin, &["for-each-ref", "--format=%(refname)"]), "refs/heads/main", "nothing new on GitHub either");

    // A push the reader sees: the command is held as before, and nothing is fetched for it
    let asked = w.hub.seen.lock().unwrap().len();
    let decision = w.ask("p3", "git worktree list; git fetch --all; git push origin HEAD:refs/heads/shipped").await;
    assert_eq!(decision["behavior"], "deny", "{decision}");
    assert_eq!(w.hub.seen.lock().unwrap().len(), asked);
    connected_push::github_origin_for_test(None);
}

/// Another repo in the same command gets nothing: not one with a longer name, not a second remote.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn another_repos_address_gets_nothing() {
    let w = world().await;
    // Written without `.git`, so the other name only goes on where this one ends
    git(&w.folder, &["remote", "set-url", "origin", &format!("{}/demo-org/demo-app", w.base)]);
    let docs = w.side.join("docs");
    git(&w.side, &["init", "-q", docs.to_str().unwrap()]);
    git(&docs, &["remote", "add", "origin", &format!("{}/demo-org/demo-app-docs", w.base)]);
    git(&w.folder, &["remote", "add", "other", &format!("{}/demo-org/other.git", w.base)]);
    let tip = w.lands(1);
    let command = format!("git worktree list >/dev/null; git fetch -q origin main; git -C \"{}\" fetch origin; git fetch other", docs.display());
    let (sent, code, _, err) = w.bash("o1", &command).await;
    assert!(lent(&sent).is_some(), "{sent}");
    assert_eq!(w.origin_main(), tip, "{err}");
    assert_ne!(code, 0);
    assert_eq!(err.matches("could not read Username").count(), 2, "both ask GitHub themselves: {err}");
    let seen = w.hub.seen.lock().unwrap().clone();
    let others: Vec<_> = seen.iter().filter(|(p, _)| !p.starts_with("/demo-org/demo-app.git/")).collect();
    assert!(!others.is_empty() && others.iter().all(|(_, a)| a.is_none()), "with no token: {others:?}");

    // A rule in the bot's repo that moves the address, or a remote that fetches more than
    // branches: as written
    let moved = format!("url.{}/elsewhere/.insteadOf", w.base);
    git(&w.folder, &["config", &moved, &format!("{}/demo-org/", w.base)]);
    let command = "git worktree list; git fetch origin";
    assert_eq!(w.allowed("o2", command).await, command);
    git(&w.folder, &["config", "--unset", &moved]);
    git(&w.folder, &["config", "--add", "remote.origin.fetch", "+refs/pull/*/head:refs/remotes/origin/pr/*"]);
    assert_eq!(w.allowed("o3", command).await, command);
    connected_push::github_origin_for_test(None);
}

/// GitHub says no to kwant: the command runs exactly as the bot wrote it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_fetch_github_refuses_leaves_the_command_as_written() {
    let w = world().await;
    *w.hub.want.lock().unwrap() = "Basic another-token".into();
    let command = "git worktree list; git fetch origin main";
    let (sent, code, out, err) = w.bash("n1", command).await;
    assert_eq!(sent, command);
    assert_ne!(code, 0);
    assert!(out.contains("[main]") && err.contains("could not read Username"), "{out} {err}");
    connected_push::github_origin_for_test(None);
}

/// The copy goes with its command: when it worked, failed or was stopped, and for one in the
/// background when the turn ends. What still runs then asks GitHub, as before.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_copy_is_gone_once_the_command_has_ended() {
    let w = world().await;
    let command = "git worktree list; git fetch origin main; exit 3";
    let sent = w.allowed("e1", command).await;
    let at = lent(&sent).expect("a copy");
    assert!(at.join("settings").is_file() && w.mirrors().len() == 1);
    assert_eq!(run_sh(&sent, &w.folder).await.0, 3);
    w.ended("e1", "PostToolUseFailure", &sent, json!({})).await;
    w.nothing_left(&sent, "failed");
    let (code, _, err) = run_sh(&sent, &w.folder).await;
    assert_eq!(code, 3);
    assert!(err.contains("could not read Username"), "git asks GitHub itself again: {err}");

    // Stopped: claude posts no hook
    let sent = w.allowed("e2", command).await;
    assert!(lent(&sent).expect("a copy").exists());
    finish_turn(&w.env.state, "e2").await;
    w.nothing_left(&sent, "stopped");

    // In the background, by the bot's wish or because it took too long
    for (turn, more) in [
        ("e3", json!({"tool_input": {"command": "x", "run_in_background": true}})),
        ("e4", json!({"tool_response": {"stdout": "", "stderr": "", "backgroundTaskId": "b1"}})),
    ] {
        let sent = w.allowed(turn, command).await;
        w.ended(turn, "PostToolUse", &sent, more).await;
        assert!(lent(&sent).expect("a copy").exists(), "it still runs");
        finish_turn(&w.env.state, turn).await;
        w.nothing_left(&sent, turn);
    }
    connected_push::github_origin_for_test(None);
}

/// GitHub sends only the new commit, for a fetch in any form; a shallow folder has nothing to build
/// on, so it gets the whole repo, as before.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_fetch_gets_only_what_is_new() {
    let w = world().await;
    for (i, command) in ["git fetch origin main", "git worktree list; git fetch origin main"].iter().enumerate() {
        let tip = w.lands(i);
        let before = w.hub.sent.load(Ordering::SeqCst);
        let (_, code, _, err) = w.bash(&format!("s{i}"), command).await;
        assert_eq!((code, w.origin_main()), (0, tip), "{err}");
        let sent = w.hub.sent.load(Ordering::SeqCst) - before;
        assert!(sent > 0 && sent < BIG / 10, "{command}: {sent} bytes");
    }
    git(&w.folder, &["fsck", "--connectivity-only"]);

    // The bot's folder, shallow
    git(&w.folder, &["worktree", "remove", "--force", w.side.to_str().unwrap()]);
    let address = format!("{}/demo-org/demo-app.git", w.base);
    std::fs::remove_dir_all(&w.folder).unwrap();
    git(w.env.tmp.path(), &["clone", "-q", "--depth", "1", &format!("file://{}", w.origin.display()), w.folder.to_str().unwrap()]);
    git(&w.folder, &["remote", "set-url", "origin", &address]);
    let tip = w.lands(9);
    let before = w.hub.sent.load(Ordering::SeqCst);
    let (sent, code, _, err) = w.bash("s9", "git status -sb | head; git fetch origin main").await;
    assert!(lent(&sent).is_some(), "{sent}");
    assert_eq!((code, w.origin_main()), (0, tip), "{err}");
    assert!(w.hub.sent.load(Ordering::SeqCst) - before > BIG);
    connected_push::github_origin_for_test(None);
}
