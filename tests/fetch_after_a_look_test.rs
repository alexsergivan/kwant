//! fetch-after-a-look-uses-the-connection: a bot that looks around first and fetches in the same
//! command (`cd "my app"; ls; git fetch origin main; git log ...`) gets its looks, kwant's line and
//! the rest, in that order, and the fetch goes with the GitHub account connected in Apps & accounts.
//!
//! "GitHub" is `git http-backend` behind a small HTTP server that wants the connection's token, and
//! the command claude's permission tool gives back is run with `sh -c`, both as in
//! connected_fetch_test.rs. One test in this binary: the GitHub origin and the log capture are
//! process-wide.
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

/// The fake GitHub.
#[derive(Default)]
struct Hub {
    root: PathBuf,
    /// The Authorization value it accepts.
    want: Mutex<String>,
}

/// `git http-backend` as CGI, behind the token check.
async fn hub(state: Arc<Hub>, method: Method, uri: Uri, headers: HeaderMap, body: Bytes) -> Response {
    let auth = headers.get("authorization").and_then(|v| v.to_str().ok()).map(str::to_string);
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

/// The command claude's permission tool lets run in place of `command`, in `folder`.
async fn allowed(env: &Env, token: &str, command: &str, folder: &Path) -> String {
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
    let session = PermissionSession::new(env.a.clone(), "Builder".into(), format!("turn-{token}"), ctx, Some(folder.to_path_buf()));
    env.state.mcp_sessions.lock().await.insert(token.into(), session);
    let ask = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": "approve", "arguments": {
        "tool_name": "Bash", "input": {"command": command}, "tool_use_id": format!("tu_{token}")}}});
    let (s, v) = call(&env.app, "POST", &format!("/api/mcp/permission/{token}"), Some(ask)).await;
    assert!(s.is_success(), "{s} {v}");
    let decision: Value = serde_json::from_str(v["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(decision["behavior"], "allow", "{decision}");
    decision["updatedInput"]["command"].as_str().unwrap().to_string()
}

/// Runs `command` in `folder` as claude's `Bash` would, with none of this machine's git config and
/// no prompt: (exit code, stdout, stderr). Awaited, so the fake GitHub on this runtime can answer.
async fn sh(command: &str, folder: &Path) -> (i32, String, String) {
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

// Several threads: the fake GitHub must answer while the test waits on git (#2369 CI hang)
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_fetch_after_a_look_goes_with_the_connected_account_and_keeps_what_the_look_prints() {
    let logs = capture_logs();
    let env = setup().await;
    let space = env.state.db.get_kwant(&env.a).await.unwrap().unwrap().space_id;

    // "GitHub": demo-org/demo-app, readable with the connection's token only
    let srv = env.tmp.path().join("hub");
    let origin_repo = srv.join("demo-org").join("demo-app.git");
    std::fs::create_dir_all(&origin_repo).unwrap();
    git(&origin_repo, &["init", "-q", "--bare", "-b", "main"]);
    let token = format!("{}{}", ["github", "_pat_"].concat(), "L00kT0k3n1".repeat(6));
    let header = format!("Basic {}", base64::engine::general_purpose::STANDARD.encode(format!("x-access-token:{token}")));
    let hub_state = Arc::new(Hub { root: srv.clone(), want: Mutex::new(header.clone()) });
    let base = serve_hub(hub_state.clone()).await;
    connected_push::github_origin_for_test(Some(&base));
    let remote = format!("{base}/demo-org/demo-app.git");

    let lead = env.tmp.path().join("lead");
    std::fs::create_dir_all(&lead).unwrap();
    git(&lead, &["init", "-q", "-b", "main"]);
    commit(&lead, "README.md", "# Demo app\n", "Start");
    commit(&lead, "src/app.js", "export const app = 1;\n", "App shell");
    git(&lead, &["push", "-q", origin_repo.to_str().unwrap(), "main"]);

    // The bot's folder, its repo in a folder with a space
    let folder = env.tmp.path().canonicalize().unwrap().join("folders").join("demo");
    std::fs::create_dir_all(&folder).unwrap();
    let app = folder.join("my app");
    git(&folder, &["clone", "-q", origin_repo.to_str().unwrap(), app.to_str().unwrap()]);
    git(&app, &["remote", "set-url", "origin", &remote]);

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

    let b64 = header.trim_start_matches("Basic ").to_string();
    let no_token = |what: &str, command: &str, out: &str, err: &str| {
        for secret in [token.as_str(), b64.as_str()] {
            assert!(![command, out, err].iter().any(|t| t.contains(secret)), "{what}");
            for (path, bytes) in files(&folder) {
                assert!(!has(&bytes, secret), "{what}: {}", path.display());
            }
            assert!(!has(&logs.lock().unwrap(), secret), "{what}: the logs");
        }
    };

    // A guard on both sides of the change: a `cd` that fails runs nothing after it
    let gone = "cd \"gone\" && git status -sb && git fetch origin main";
    assert_eq!(allowed(&env, "gone", gone, &folder).await, gone, "no such folder, so it runs as written");

    // The shapes bots write. Main moves on GitHub before each, so each fetch brings a new commit
    let (dir, escaped) = (app.display().to_string(), app.display().to_string().replace(' ', "\\ "));
    let remotes = format!("origin\t{remote} (fetch)\norigin\t{remote} (push)\n");
    // (before the fetch, the fetch, the rest, what the looks print, what the rest prints)
    let shapes = [
        // kwant's fetch goes first, so the status already counts the new commit
        (format!("cd \"{dir}\" && git status -sb &&"), "git fetch origin main 2>&1 | tail -2", "; ls; echo done", "## main...origin/main [behind 1]\n".to_string(), "README.md\nsrc\ndone\n".to_string()),
        (format!("cd \"{dir}\"; ls;"), "git fetch origin main 2>&1 | tail -2", "; git log --format=%s -1 origin/main", "README.md\nsrc\n".to_string(), "Change 1\n".to_string()),
        (format!("cd {escaped}; ls -a; ls src 2>/dev/null; git remote -v;"), "git fetch origin main 2>&1 | tail -2", "; git log --format=%s -1 origin/main", format!(".\n..\n.git\nREADME.md\nsrc\napp.js\n{remotes}"), "Change 2\n".to_string()),
        (format!("cd \"{dir}\" && ls;"), "git fetch -q origin main", "", "README.md\nsrc\n".to_string(), String::new()),
        (format!("cd \"{dir}\"; ls;"), "git fetch origin main -q", "; git log --format=%s -1 origin/main; cat README.md", "README.md\nsrc\n".to_string(), "Change 4\n# Demo app\n".to_string()),
    ];
    for (i, (before, fetch, rest, looks, after)) in shapes.iter().enumerate() {
        let tip = commit(&lead, "src/song.js", &format!("export const n = {i};\n"), &format!("Change {i}"));
        git(&lead, &["push", "-q", origin_repo.to_str().unwrap(), "main"]);
        let command = format!("{before} {fetch}{rest}");
        let sent = allowed(&env, &format!("s{i}"), &command, &folder).await;
        assert!(sent.starts_with(&format!("{before} {{ ")) && sent.ends_with(rest), "the looks and the rest as written: {sent}");
        let (code, out, err) = sh(&sent, &folder).await;
        assert_eq!((code, err.as_str()), (0, ""), "{command}: {out}");
        let line = format!("kwant fetched origin/main ({}) from demo-org/demo-app with the GitHub account connected in Apps & accounts.\n", &tip[..7]);
        assert_eq!(out, format!("{looks}{line}{after}"), "{command}");
        assert_eq!(git(&app, &["rev-parse", "refs/remotes/origin/main"]), tip, "{command}");
        no_token(&command, &sent, &out, &err);
    }

    // The bot's own `&&` and `;` still decide what runs. A `cd` that fails when the command starts:
    let sent = allowed(&env, "c1", "cd \"my app\" && git status -sb && git fetch origin main", &folder).await;
    let empty = env.tmp.path().join("empty");
    std::fs::create_dir_all(&empty).unwrap();
    let (code, out, _) = sh(&sent, &empty).await;
    assert_ne!(code, 0);
    assert_eq!(out, "", "neither the status nor kwant's line");
    // A look that fails, before `&&` and before `;`
    let (_, out, _) = sh(&allowed(&env, "c2", "cd \"my app\"; ls nope && git fetch origin main; echo after", &folder).await, &folder).await;
    assert_eq!(out, "after\n");
    let (code, out, _) = sh(&allowed(&env, "c3", "cd \"my app\"; ls nope 2>/dev/null; git fetch origin main && echo after", &folder).await, &folder).await;
    assert!(code == 0 && out.starts_with("kwant fetched origin/main (") && out.ends_with(".\nafter\n"), "{out}");

    // `git pull --ff-only`: the look shows the repo before the merge
    let tip = git(&lead, &["rev-parse", "HEAD"]);
    let (code, out, err) = sh(&allowed(&env, "c4", "cd \"my app\" && git log --oneline -1 && git pull --ff-only -q origin main && git rev-parse HEAD", &folder).await, &folder).await;
    assert_eq!(code, 0, "{out} {err}");
    assert!(out.contains(" App shell\nkwant fetched origin/main (") && out.ends_with(&format!("\n{tip}\n")), "{out}");

    // A connection that can't read the repo: the looks, then why, and nothing after `&&`
    *hub_state.want.lock().unwrap() = "Basic another-token".into();
    let sent = allowed(&env, "c5", "cd \"my app\"; ls; git fetch origin main && echo after", &folder).await;
    let (code, out, err) = sh(&sent, &folder).await;
    assert_eq!((code, out.as_str()), (1, "README.md\nsrc\n"));
    assert_eq!(err, format!("{}\n", connected_fetch::no_read("demo-org/demo-app")));
    no_token("no read", &sent, &out, &err);
    connected_push::github_origin_for_test(None);
}
