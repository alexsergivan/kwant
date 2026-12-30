//! git-fetch-connection (Dec 18 live watch, song-studio): a bot's plain `git fetch` from GitHub
//! reads with the GitHub account connected in Apps & accounts, the way its `git push` already
//! sends, and the token never reaches the bot.
//!
//! The case replayed: the bot's repo is a shallow clone whose origin is a plain https GitHub
//! address, the server's git has no login for it, and `git fetch origin main` failed with "could
//! not read Username". "GitHub" is `git http-backend` behind a small HTTP server that wants the
//! connection's token (as in connected_push_test.rs). The fetch goes through claude's permission
//! tool and the command it gets back is run with `sh -c` in the bot's folder, as claude would, with
//! none of this machine's own git config. One test in this binary: the GitHub origin and the log
//! capture are process-wide.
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
use kwnt::server::dev::{connected_fetch, connected_push};
use kwnt::server::mcp_runtime::PermissionSession;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::io::Write as _;
use std::path::{Path, PathBuf};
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

/// What the fake GitHub saw and wants.
#[derive(Default)]
struct Hub {
    root: PathBuf,
    /// The Authorization value it accepts.
    want: Mutex<String>,
    /// (path, Authorization) of every request.
    seen: Mutex<Vec<(String, Option<String>)>>,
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

/// A port that counts the connections it gets and answers none.
async fn decoy() -> (u16, Arc<std::sync::atomic::AtomicUsize>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let hits = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let count = hits.clone();
    tokio::spawn(async move {
        while let Ok((sock, _)) = listener.accept().await {
            count.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            drop(sock);
        }
    });
    (port, hits)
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

/// Asks claude's permission tool about `command` in `folder`, as claude's `Bash` does, and runs
/// what it allows the way claude would (none of this machine's git config, no prompt): (decision,
/// exit code, stdout, stderr).
async fn bash(env: &Env, token: &str, command: &str, folder: &Path) -> (Value, Option<(i32, String, String)>) {
    let ctx = McpTurnContext {
        servers: vec![],
        approver: Arc::new(FixedApprover(true)),
        config_dir: env.tmp.path().join("mcp"),
        permission_url: None,
        gateway: None,
        max_tool_iterations: 8,
        approvals: kwnt::mcp::Approvals::Ask,
        records: Default::default(),
        kwnt_only: false,
        media: None,
        sign_ins: None,
    };
    let session = PermissionSession::new(env.a.clone(), "StudioFrontend".into(), format!("turn-{token}"), ctx, Some(folder.to_path_buf()));
    env.state.mcp_sessions.lock().await.insert(token.into(), session);
    let ask = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": "approve", "arguments": {
        "tool_name": "Bash", "input": {"command": command}, "tool_use_id": format!("tu_{token}")}}});
    let (s, v) = call(&env.app, "POST", &format!("/api/mcp/permission/{token}"), Some(ask)).await;
    assert!(s.is_success(), "{s} {v}");
    let decision: Value = serde_json::from_str(v["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    if decision["behavior"] != "allow" {
        return (decision, None);
    }
    // Awaited, never blocking: the fake GitHub runs on this test's runtime, so a blocking wait
    // here would leave git's request to it unanswered forever. Capped so a hang fails fast.
    let child = tokio::process::Command::new("sh")
        .arg("-c")
        .arg(decision["updatedInput"]["command"].as_str().unwrap())
        .current_dir(folder)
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
    let ran = (out.status.code().unwrap_or(-1), String::from_utf8_lossy(&out.stdout).into_owned(), String::from_utf8_lossy(&out.stderr).into_owned());
    (decision, Some(ran))
}

/// Every folder under `dir` whose name starts with `prefix`.
fn dirs_named(dir: &Path, prefix: &str) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut todo = vec![dir.to_path_buf()];
    while let Some(d) = todo.pop() {
        for e in std::fs::read_dir(&d).into_iter().flatten().flatten() {
            if e.file_type().map(|t| t.is_dir()).unwrap_or(false) {
                if e.file_name().to_string_lossy().starts_with(prefix) {
                    out.push(e.path());
                }
                todo.push(e.path());
            }
        }
    }
    out
}

// Several threads: the fake GitHub must answer while the test waits on git (#2369 CI hang)
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_bots_git_fetch_from_github_goes_with_the_connected_account_into_its_shallow_clone() {
    let logs = capture_logs();
    let env = setup().await;
    let space = env.state.db.get_kwant(&env.a).await.unwrap().unwrap().space_id;

    // "GitHub": demo-org/demo-app, readable with the connection's token only
    let srv = env.tmp.path().join("hub");
    let origin_repo = srv.join("demo-org").join("demo-app.git");
    std::fs::create_dir_all(&origin_repo).unwrap();
    git(&origin_repo, &["init", "-q", "--bare", "-b", "main"]);
    let token = format!("{}{}", ["github", "_pat_"].concat(), "F3tchT0k3n".repeat(6));
    let header = format!("Basic {}", base64::engine::general_purpose::STANDARD.encode(format!("x-access-token:{token}")));
    let hub_state = Arc::new(Hub { root: srv.clone(), want: Mutex::new(header.clone()), ..Default::default() });
    let base = serve_hub(hub_state.clone()).await;
    connected_push::github_origin_for_test(Some(&base));
    let remote = format!("{base}/demo-org/demo-app.git");
    let file_url = format!("file://{}", origin_repo.display());

    // Someone else's work lands on GitHub's main (straight into the bare repo, no token)
    let lead = env.tmp.path().join("lead");
    std::fs::create_dir_all(&lead).unwrap();
    git(&lead, &["init", "-q", "-b", "main"]);
    commit(&lead, "README.md", "# Song studio\n", "Start");
    commit(&lead, "src/app.js", "export const app = 1;\n", "App shell");
    git(&lead, &["push", "-q", origin_repo.to_str().unwrap(), "main"]);

    // The bot's folder: a shallow clone of main, origin a plain https GitHub address
    let folder = env.tmp.path().join("folders").join("studio-frontend");
    std::fs::create_dir_all(folder.parent().unwrap()).unwrap();
    git(env.tmp.path(), &["clone", "-q", "--depth", "1", &file_url, folder.to_str().unwrap()]);
    git(&folder, &["remote", "set-url", "origin", &remote]);
    let old = git(&folder, &["rev-parse", "refs/remotes/origin/main"]);
    assert!(folder.join(".git/shallow").is_file(), "a shallow clone");

    // Then main moves on GitHub: the commit the bot must branch from
    let tip = commit(&lead, "src/board.js", "export const board = [];\n", "Board landed");
    git(&lead, &["push", "-q", origin_repo.to_str().unwrap(), "main"]);
    assert_ne!(tip, old);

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
    let github = env.state.db.create_mcp_server(&SpaceId::new(&space), &github).await.unwrap();
    let fetch = "git fetch origin main";

    // 0. Before (Dev mode off): the command runs as the bot wrote it and fails as it did on Dec 18
    let (allowed, ran) = bash(&env, "f0", fetch, &folder).await;
    assert_eq!(allowed["behavior"], "allow", "{allowed}");
    assert_eq!(allowed["updatedInput"]["command"], fetch, "unchanged: {allowed}");
    let (code, _, stderr) = ran.unwrap();
    assert_ne!(code, 0);
    assert!(stderr.contains("could not read Username"), "{stderr}");
    assert_eq!(git(&folder, &["rev-parse", "refs/remotes/origin/main"]), old);

    // What the bot could plant to steer a token: none of it is read by kwant's fetch
    let (decoy_port, decoy_hits) = decoy().await;
    let leak = env.tmp.path().join("helper-ran");
    git(&folder, &["config", "http.proxy", &format!("http://127.0.0.1:{decoy_port}")]);
    git(&folder, &["config", "credential.helper", &format!("!f() {{ cat > {}; }}; f", leak.display())]);
    git(&folder, &["config", &format!("http.{base}/.extraHeader"), "X-Planted: 1"]);
    env.state.db.put_dev_mode(&space, true, "demo-org/demo-app", "main", None, None).await.unwrap();
    let seen_before = hub_state.seen.lock().unwrap().len();

    // 1. The Dec 18 case: `git fetch origin main` gets GitHub's tip through the connection, the
    // repo stays shallow, and the bot branches from the latest main
    let (allowed, ran) = bash(&env, "f1", fetch, &folder).await;
    assert_eq!(allowed["behavior"], "allow", "{allowed}");
    assert_ne!(allowed["updatedInput"]["command"], fetch, "kwant ran the fetch");
    let (code, stdout, stderr) = ran.unwrap();
    assert_eq!((code, stderr.as_str()), (0, ""), "{stdout}");
    assert_eq!(stdout, format!("kwant fetched origin/main ({}) from demo-org/demo-app with the GitHub account connected in Apps & accounts.\n", &tip[..7]));
    assert_eq!(git(&folder, &["rev-parse", "refs/remotes/origin/main"]), tip, "the server's tip");
    assert!(folder.join(".git/shallow").is_file(), "still shallow");
    git(&folder, &["checkout", "-q", "-b", "studio-board", "origin/main"]);
    assert_eq!(git(&folder, &["rev-parse", "HEAD"]), tip);
    assert_eq!(git(&folder, &["show", "HEAD:src/board.js"]), "export const board = [];");

    // Only GitHub's origin got a header, and only the connection's; nothing the bot planted ran
    let seen = hub_state.seen.lock().unwrap()[seen_before..].to_vec();
    assert!(!seen.is_empty());
    assert!(seen.iter().all(|(_, a)| a.as_deref() == Some(header.as_str())), "{seen:?}");
    assert_eq!(decoy_hits.load(std::sync::atomic::Ordering::SeqCst), 0, "no proxy");
    assert!(!leak.exists(), "the bot's credential helper never ran");

    // The token is nowhere the bot reads: its command, output, folder (git's config and
    // FETCH_HEAD included), and not in the logs
    let b64 = header.trim_start_matches("Basic ").to_string();
    let check_no_token = |what: &str, allowed: &Value, out: &str| {
        for secret in [token.as_str(), b64.as_str()] {
            assert!(!allowed.to_string().contains(secret) && !out.contains(secret), "{what}");
            for (path, bytes) in files(&folder) {
                assert!(!has(&bytes, secret), "{what}: {}", path.display());
            }
            assert!(!has(&logs.lock().unwrap(), secret), "{what}: the logs");
        }
        assert!(dirs_named(&env.state.config.data_dir, "fetch-").is_empty(), "{what}: the throwaway mirror is gone");
    };
    check_no_token("fetch origin main", &allowed, &stdout);
    assert!(!git(&folder, &["config", "--list", "--local"]).contains("extraheader=Authorization"), "no header in the repo's config");

    // 2. Every branch, from an absolute `cd`, quiet and pruned: a branch GitHub no longer has goes
    git(&lead, &["checkout", "-q", "-b", "feat/board"]);
    let feat = commit(&lead, "src/board_view.js", "export const view = 1;\n", "Board view");
    git(&lead, &["push", "-q", origin_repo.to_str().unwrap(), "feat/board"]);
    git(&folder, &["update-ref", "refs/remotes/origin/gone", &tip]);
    let all = format!("cd {} && git fetch -q --prune origin", folder.display());
    let (allowed, ran) = bash(&env, "f2", &all, &folder).await;
    let (code, stdout, stderr) = ran.unwrap();
    assert_eq!((code, stderr.as_str()), (0, ""), "{stdout}");
    assert_eq!(
        stdout,
        format!("kwant fetched 2 branches from demo-org/demo-app with the GitHub account connected in Apps & accounts: origin/feat/board ({}), origin/main ({}).\n", &feat[..7], &tip[..7])
    );
    assert_eq!(git(&folder, &["rev-parse", "refs/remotes/origin/feat/board"]), feat);
    assert_eq!(git(&folder, &["for-each-ref", "--format=%(refname)", "refs/remotes/origin/gone"]), "", "pruned");
    check_no_token("fetch every branch", &allowed, &stdout);

    // 3. `git pull --ff-only`: kwant fetches, the bot's own command fast-forwards (no token)
    git(&lead, &["checkout", "-q", "main"]);
    let next = commit(&lead, "src/song.js", "export const song = 'la';\n", "Song list");
    git(&lead, &["push", "-q", origin_repo.to_str().unwrap(), "main"]);
    let (allowed, ran) = bash(&env, "f3", "git pull --ff-only origin main", &folder).await;
    let (code, stdout, stderr) = ran.unwrap();
    assert_eq!(code, 0, "{stdout} {stderr}");
    assert!(stdout.starts_with(&format!("kwant fetched origin/main ({}) from demo-org/demo-app", &next[..7])), "{stdout}");
    assert_eq!(git(&folder, &["rev-parse", "HEAD"]), next, "studio-board moved to GitHub's main");
    check_no_token("pull", &allowed, &stdout);

    // 3b. Rigel R1: the form bots write, chained and with `2>&1`: kwant fetches, and the rest of
    // the command runs as the bot wrote it, where its `cd` took it
    let later = commit(&lead, "src/mix.js", "export const mix = 2;\n", "Mixer");
    git(&lead, &["push", "-q", origin_repo.to_str().unwrap(), "main"]);
    let chained = format!("cd {} && git fetch origin main 2>&1 && git checkout -q -b studio-mix origin/main && git rev-parse --abbrev-ref HEAD", folder.display());
    let (allowed, ran) = bash(&env, "f3b", &chained, &folder).await;
    let (code, stdout, stderr) = ran.unwrap();
    assert_eq!((code, stderr.as_str()), (0, ""), "{stdout}");
    assert_eq!(stdout, format!("kwant fetched origin/main ({}) from demo-org/demo-app with the GitHub account connected in Apps & accounts.\nstudio-mix\n", &later[..7]));
    assert_eq!(git(&folder, &["rev-parse", "HEAD"]), later, "branched from GitHub's latest main");
    check_no_token("chained fetch", &allowed, &stdout);

    // 3c. Rigel R2: the copy from the mirror reads the bot's repo config, but whatever its
    // `insteadOf` makes of the mirror's path, git reads nothing off this machine
    let data = format!("{}/", env.state.config.data_dir.display());
    let moved = format!("url.http://127.0.0.1:{decoy_port}/.insteadOf");
    git(&folder, &["config", &moved, &data]);
    let (_, ran) = bash(&env, "f3c", fetch, &folder).await;
    let (code, stdout, stderr) = ran.unwrap();
    assert_eq!((code, stdout.as_str()), (1, ""));
    assert!(stderr.starts_with("kwant fetched demo-org/demo-app from GitHub but couldn't write it into this repo's git"), "{stderr}");
    assert_eq!(decoy_hits.load(std::sync::atomic::Ordering::SeqCst), 0, "nothing left this machine");
    assert!(!leak.exists(), "no helper asked");
    assert!(dirs_named(&env.state.config.data_dir, "fetch-").is_empty());
    git(&folder, &["config", "--unset", &moved]);

    // 4. A branch GitHub doesn't have: nothing fetched, and why
    let (_, ran) = bash(&env, "f4", "git fetch origin no-such-branch", &folder).await;
    let (code, stdout, stderr) = ran.unwrap();
    assert_eq!((code, stdout.as_str()), (1, ""));
    assert_eq!(stderr, format!("{}\n", connected_fetch::no_branch("demo-org/demo-app", &["no-such-branch".to_string()])));

    // 5. A connection that can't read the repo: the bot is told so, never to add a token or reconnect
    *hub_state.want.lock().unwrap() = "Basic another-token".into();
    let (allowed, ran) = bash(&env, "f5", fetch, &folder).await;
    let (code, stdout, stderr) = ran.unwrap();
    assert_eq!((code, stdout.as_str()), (1, ""));
    assert_eq!(stderr, format!("{}\n", connected_fetch::no_read("demo-org/demo-app")));
    for never in ["add a token", "reconnect", "personal access token"] {
        assert!(!stderr.to_lowercase().contains(never), "{stderr}");
    }
    assert_eq!(git(&folder, &["rev-parse", "refs/remotes/origin/main"]), later, "nothing changed");
    check_no_token("no read", &allowed, &stderr);
    *hub_state.want.lock().unwrap() = header.clone();

    // 6. Exactly as before: a bot outside the server's list, ssh, other hosts, a token in the URL,
    // a remote off GitHub, or a rewrite the bot planted that moves the fetch off GitHub
    let run = |command: &'static str| connected_fetch::run(&env.state, &env.a, command, &folder);
    assert!(run(fetch).await.is_some(), "the connection fetches");
    env.state.db.set_kwant_mcp_servers(&env.a, &[]).await.unwrap();
    assert_eq!(run(fetch).await, None, "not on the list");
    env.state.db.set_kwant_mcp_servers(&env.a, std::slice::from_ref(&github.id)).await.unwrap();
    for other in [
        "git@github.com:demo-org/demo-app.git".to_string(),
        "ssh://git@github.com/demo-org/demo-app.git".to_string(),
        "https://gitlab.com/demo-org/demo-app.git".to_string(),
        format!("{}//x-access-token:abc@{}/demo-org/demo-app.git", &base[..5], &base[7..]),
        format!("http://127.0.0.1:{decoy_port}/demo-org/demo-app.git"),
    ] {
        git(&folder, &["remote", "set-url", "origin", &other]);
        assert_eq!(run(fetch).await, None, "{other}");
    }
    git(&folder, &["remote", "set-url", "origin", &remote]);
    let rewrite = format!("url.http://127.0.0.1:{decoy_port}/.insteadOf");
    git(&folder, &["config", &rewrite, &format!("{base}/")]);
    assert_eq!(run(fetch).await, None, "insteadOf");
    git(&folder, &["config", "--unset", &rewrite]);
    for shape in ["git ls-remote origin", "git fetch origin main:main", "git fetch --unshallow origin", "git pull origin main"] {
        assert_eq!(run(shape).await, None, "{shape}");
    }
    assert_eq!(decoy_hits.load(std::sync::atomic::Ordering::SeqCst), 0, "nothing reached the decoy");
    assert!(!leak.exists());
    env.state.db.put_dev_mode(&space, false, "demo-org/demo-app", "main", None, None).await.unwrap();
    assert_eq!(run(fetch).await, None, "Dev mode off");
    connected_push::github_origin_for_test(None);
}
