//! git-push-connection (0.12.14): a bot's plain `git push` to GitHub goes with the GitHub account
//! connected in Apps & accounts, after its one pre-push card, and the token never reaches the bot.
//!
//! "GitHub" here is `git http-backend` behind a small HTTP server on this machine that wants the
//! connection's token (Basic `x-access-token:<token>`, as github.com does) and records every
//! header it gets; kwant's GitHub origin points at it through the test seam. The machine's git has
//! no login for it. The push goes through claude's permission tool (the route claude's `Bash`
//! asks) and the command it gets back is run as claude would, with `sh -c` in the bot's folder.
//! One test in this binary: the GitHub origin and the log capture are process-wide.
#![cfg(unix)]

mod common;

use axum::body::Bytes;
use axum::http::{HeaderMap, Method, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use base64::Engine;
use common::*;
use kwnt::db::dev_prepush::CLEAR;
use kwnt::db::models::McpServer;
use kwnt::db::spaces::SpaceId;
use kwnt::mcp::{FixedApprover, McpTurnContext};
use kwnt::server::dev::{connected_push, prepush};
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

/// A comment line that makes the fake reviewer answer with a clean review.
fn clean_review(marker: &str) -> String {
    let reply = json!({"intent": {"asked": format!("Count widgets {marker}"), "rows": [{"state": "ok", "text": "Counts the widgets"}]}, "findings": []});
    format!("// {marker}\n// REPLYTEXT:{}\n", base64::engine::general_purpose::STANDARD.encode(reply.to_string()))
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
/// what it allows the way claude would: (allowed command, exit code, stdout, stderr).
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
    let session = PermissionSession::new(env.a.clone(), "Juno".into(), format!("turn-{token}"), ctx, Some(folder.to_path_buf()));
    env.state.mcp_sessions.lock().await.insert(token.into(), session);
    let ask = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": "approve", "arguments": {
        "tool_name": "Bash", "input": {"command": command}, "tool_use_id": format!("tu_{token}")}}});
    let (s, v) = call(&env.app, "POST", &format!("/api/mcp/permission/{token}"), Some(ask)).await;
    assert!(s.is_success(), "{s} {v}");
    let decision: Value = serde_json::from_str(v["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    let ran = (decision["behavior"] == "allow").then(|| {
        let out = std::process::Command::new("sh").arg("-c").arg(decision["updatedInput"]["command"].as_str().unwrap()).current_dir(folder).env("GIT_TERMINAL_PROMPT", "0").output().unwrap();
        (out.status.code().unwrap_or(-1), String::from_utf8_lossy(&out.stdout).into_owned(), String::from_utf8_lossy(&out.stderr).into_owned())
    });
    (decision, ran)
}

#[tokio::test]
async fn a_bots_git_push_goes_with_the_connected_github_account_after_one_card() {
    let logs = capture_logs();
    let env = setup().await;
    let space = env.state.db.get_kwant(&env.a).await.unwrap().unwrap().space_id;

    // "GitHub": demo-org/demo-app, which takes pushes from the connection's token only
    let srv = env.tmp.path().join("hub");
    let origin_repo = srv.join("demo-org").join("demo-app.git");
    std::fs::create_dir_all(&origin_repo).unwrap();
    git(&origin_repo, &["init", "-q", "--bare", "-b", "main"]);
    git(&origin_repo, &["config", "http.receivepack", "true"]);
    let token = format!("{}{}", ["github", "_pat_"].concat(), "C4n4ryT0k3n".repeat(6));
    let header = format!("Basic {}", base64::engine::general_purpose::STANDARD.encode(format!("x-access-token:{token}")));
    let hub_state = Arc::new(Hub { root: srv.clone(), want: Mutex::new(header.clone()), ..Default::default() });
    let base = serve_hub(hub_state.clone()).await;
    connected_push::github_origin_for_test(Some(&base));
    let remote = format!("{base}/demo-org/demo-app.git");

    // The bot's folder: main is on GitHub already, and the bot's work is on juno-conn
    let folder = env.tmp.path().join("folders").join("conn");
    std::fs::create_dir_all(&folder).unwrap();
    git(&folder, &["init", "-q", "-b", "main"]);
    commit(&folder, "tests/widget_test.rs", "#[test]\nfn counts_widgets() {\n    assert_eq!(2 + 2, 4);\n}\n", "Start with a test");
    git(&folder, &["push", "-q", origin_repo.to_str().unwrap(), "main"]);
    git(&folder, &["remote", "add", "origin", &remote]);
    git(&folder, &["checkout", "-q", "-b", "juno-conn"]);
    commit(&folder, "src/widgets.rs", &format!("{}pub fn count() -> u32 {{ 4 }}\n", clean_review("CONNMARK")), "Count widgets");
    // A lock file far too big to type into a GitHub tool call
    let lock: String = (0..6000).map(|i| format!("[[package]]\nname = \"crate-{i}\"\nversion = \"1.{i}.0\"\n\n")).collect();
    let sha = commit(&folder, "Cargo.lock", &lock, "Lock the crates");
    // What the bot could plant to steer a token: none of it is read by kwant's push
    let (decoy_port, decoy_hits) = decoy().await;
    let leak = env.tmp.path().join("helper-ran");
    let hook_ran = env.tmp.path().join("hook-ran");
    git(&folder, &["config", "http.proxy", &format!("http://127.0.0.1:{decoy_port}")]);
    git(&folder, &["config", "http.sslVerify", "false"]);
    git(&folder, &["config", "credential.helper", &format!("!f() {{ cat > {}; }}; f", leak.display())]);
    git(&folder, &["config", &format!("http.{base}/.extraHeader"), "X-Planted: 1"]);
    std::fs::write(folder.join(".git/hooks/pre-push"), format!("#!/bin/sh\nenv > {}\n", hook_ran.display())).unwrap();
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(folder.join(".git/hooks/pre-push"), std::fs::Permissions::from_mode(0o755)).unwrap();
    }

    // The GitHub server from Apps & accounts, on for every bot in the space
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

    // Dev mode off: nothing changes, and the bot hears nothing about pushing
    assert_eq!(connected_push::prompt_note(&env.state, &env.a).await, None);
    env.state.db.put_dev_mode(&space, true, "demo-org/demo-app", "main", None, None).await.unwrap();
    assert_eq!(connected_push::prompt_note(&env.state, &env.a).await, Some(connected_push::PROMPT_NOTE));

    // 1. The push waits for its one card (prepush-friction c: the call itself waits, rather than
    // a deny the bot polls); once clear, kwant sends it and the bot reads one line
    let push = "git push origin juno-conn";
    let (allowed, ran) = bash(&env, "t1", push, &folder).await;
    assert_eq!(allowed["behavior"], "allow", "the call waited for its card: {allowed}");
    let row = env.state.db.prepush_cards(&space, 50).await.unwrap().into_iter().find(|r| r.head_sha == sha).unwrap();
    assert_eq!(row.status, CLEAR, "{row:?}");
    let (code, stdout, stderr) = ran.unwrap();
    assert_eq!((code, stderr.as_str()), (0, ""), "{stdout}");
    assert_eq!(stdout, format!("Pushed {sha} to juno-conn on demo-org/demo-app with the GitHub account connected in Apps & accounts.\n"));
    assert_eq!(git(&origin_repo, &["rev-parse", "refs/heads/juno-conn"]), sha, "GitHub has the commit, lock file included");
    assert_eq!(git(&origin_repo, &["show", &format!("{sha}:Cargo.lock")]).len(), lock.trim_end().len());
    assert_eq!(git(&folder, &["rev-parse", "refs/remotes/origin/juno-conn"]), sha, "the bot's git sees it pushed");
    assert_eq!(env.state.db.prepush_cards(&space, 50).await.unwrap().iter().filter(|r| r.head_sha == sha).count(), 1, "one card for the whole push");

    // Only GitHub's origin got the header, and only the connection's; nothing the bot planted ran
    let seen = hub_state.seen.lock().unwrap().clone();
    assert!(!seen.is_empty());
    assert!(seen.iter().all(|(_, a)| a.as_deref() == Some(header.as_str())), "{seen:?}");
    assert_eq!(decoy_hits.load(std::sync::atomic::Ordering::SeqCst), 0, "no proxy");
    assert!(!leak.exists(), "the bot's credential helper never ran");
    assert!(!hook_ran.exists(), "the bot's hooks never ran");

    // The token is nowhere the bot reads: its command, output, folder (git's files included)
    let allowed_text = allowed.to_string();
    let b64 = header.trim_start_matches("Basic ");
    for secret in [token.as_str(), b64] {
        assert!(!allowed_text.contains(secret) && !stdout.contains(secret));
        for (path, bytes) in files(&folder) {
            assert!(!has(&bytes, secret), "{}", path.display());
        }
        assert!(!has(&logs.lock().unwrap(), secret), "the logs");
    }
    let pushes = env.state.config.data_dir.join("dev").join("pushes");
    assert_eq!(std::fs::read_dir(&pushes).unwrap().count(), 0, "the throwaway repo is gone");

    // 2. A connection that can't write: the bot is told to give its token Contents: write
    *hub_state.want.lock().unwrap() = "Basic another-token".into();
    let next = commit(&folder, "src/more.rs", &clean_review("CONNMARK2"), "More widgets");
    let (_, ran) = bash(&env, "t3", push, &folder).await;
    assert!(env.state.db.prepush_cards(&space, 50).await.unwrap().iter().any(|r| r.head_sha == next && r.status == CLEAR));
    let (code, stdout, stderr) = ran.unwrap();
    assert_eq!((code, stdout.as_str()), (1, ""));
    assert_eq!(stderr, format!("{}\n", connected_push::no_write("demo-org/demo-app")));
    assert!(!stderr.contains("git on"), "never a token in git on the server");
    assert_eq!(git(&origin_repo, &["rev-parse", "refs/heads/juno-conn"]), sha, "nothing went");
    *hub_state.want.lock().unwrap() = header.clone();

    // 3. Exactly as today: a bot outside the server's list, ssh and other hosts, a token in the URL
    let pass = prepush::check_command(&env.state, &env.a, push, &folder).await.unwrap();
    let pinned = pass.push.clone().expect("a pinned push");
    env.state.db.set_kwant_mcp_servers(&env.a, &[]).await.unwrap();
    assert_eq!(connected_push::send(&env.state, &env.a, &pinned).await, None, "not on the list");
    // push-anyway-says-why: and why, for the person's Push anyway card
    let none = connected_push::try_send(&env.state, &env.a, &pinned).await;
    assert_eq!(none, Err(connected_push::NotSent::NoConnection));
    let line = prepush::push_failed_json(&none).unwrap();
    assert_eq!((line["kind"].as_str(), line["retry"].as_bool()), (Some("no_connection"), Some(true)), "{line}");
    assert!(line["text"].as_str().unwrap().contains("no GitHub connection for this bot"), "{line}");
    assert_eq!(connected_push::prompt_note(&env.state, &env.a).await, None);
    env.state.db.set_kwant_mcp_servers(&env.a, std::slice::from_ref(&github.id)).await.unwrap();
    for other in [
        "git@github.com:demo-org/demo-app.git".to_string(),
        "ssh://git@github.com/demo-org/demo-app.git".to_string(),
        "https://gitlab.com/demo-org/demo-app.git".to_string(),
        format!("{}//x-access-token:abc@{}/demo-org/demo-app.git", &base[..5], &base[7..]),
        format!("http://127.0.0.1:{decoy_port}/demo-org/demo-app.git"),
    ] {
        git(&folder, &["remote", "set-url", "origin", &other]);
        assert_eq!(connected_push::send(&env.state, &env.a, &pinned).await, None, "{other}");
        assert_eq!(connected_push::try_send(&env.state, &env.a, &pinned).await, Err(connected_push::NotSent::NotGithub), "{other}");
    }
    // A rewrite the bot planted moves the push off GitHub: kwant sends nothing
    git(&folder, &["remote", "set-url", "origin", &remote]);
    git(&folder, &["config", &format!("url.http://127.0.0.1:{decoy_port}/.insteadOf"), &format!("{base}/")]);
    assert_eq!(connected_push::send(&env.state, &env.a, &pinned).await, None, "insteadOf");
    assert_eq!(decoy_hits.load(std::sync::atomic::Ordering::SeqCst), 0);
    git(&folder, &["config", "--unset", &format!("url.http://127.0.0.1:{decoy_port}/.insteadOf")]);
    // The connection again: the second commit goes
    let sent = connected_push::send(&env.state, &env.a, &pinned).await.unwrap();
    assert!(sent.ok, "{sent:?}");
    assert_eq!(git(&origin_repo, &["rev-parse", "refs/heads/juno-conn"]), next);

    // 4. prepush-friction (Dec 16, card pp_f418749f): the person's "push anyway" on a blocked git
    // card. The bot's call waits for the card and gets the blocked text, not "still checking"
    let tampered = "#[test]\n#[ignore]\nfn counts_widgets() {\n    assert_eq!(2 + 2, 4);\n}\n";
    commit(&folder, "src/skip.rs", &clean_review("CONNSKIP"), "Note the skip");
    let skipped = commit(&folder, "tests/widget_test.rs", tampered, "Skip the slow test");
    let (held, ran) = bash(&env, "t5", push, &folder).await;
    assert!(ran.is_none());
    let held_text = held["message"].as_str().unwrap();
    assert!(held_text.contains("blocked this push") && !held_text.contains("is checking"), "{held}");
    let card = env.state.db.prepush_cards(&space, 50).await.unwrap().into_iter().find(|r| r.head_sha == skipped).unwrap();
    assert_eq!(card.status, kwnt::db::dev_prepush::BLOCKED, "{card:?}");
    // The press: kwant pushes the card's exact commit itself, once
    let receive_packs = || hub_state.seen.lock().unwrap().iter().filter(|(p, _)| p.ends_with("/git-receive-pack")).count();
    let before = receive_packs();
    let override_url = format!("/api/dev/prepush/{}/override", card.id);
    let (s, v) = call(&env.app, "POST", &override_url, Some(json!({"reason": "the slow test is skipped on purpose today"}))).await;
    assert_eq!((s.as_u16(), v["status"].as_str()), (200, Some(kwnt::db::dev_prepush::PUSHED)), "{v}");
    assert_eq!(git(&origin_repo, &["rev-parse", "refs/heads/juno-conn"]), skipped, "GitHub has the overridden commit");
    assert_eq!(receive_packs(), before + 1, "one push");
    let grant = env.state.db.prepush_grant_of_card(&card.id).await.unwrap().expect("the override's grant");
    assert!(grant.used_at.is_some(), "the grant is used: {grant:?}");
    assert_eq!(env.state.db.prepush_card(&card.id).await.unwrap().unwrap().status, kwnt::db::dev_prepush::PUSHED);
    // A second press pushes nothing
    let (s, _) = call(&env.app, "POST", &override_url, Some(json!({"reason": "the slow test is skipped on purpose today"}))).await;
    assert_eq!(s.as_u16(), 409);
    assert_eq!(receive_packs(), before + 1);
    // The bot, told to push again, is told it went: no push, no new card, and nothing for the person
    let (again, ran) = bash(&env, "t6", push, &folder).await;
    assert!(ran.is_none());
    assert!(again["message"].as_str().unwrap().contains(&format!("{skipped} is already on juno-conn")), "{again}");
    assert_eq!(receive_packs(), before + 1);
    assert_eq!(env.state.db.prepush_card(&card.id).await.unwrap().unwrap().status, kwnt::db::dev_prepush::PUSHED, "not asked again");

    // 5. push-anyway-says-why (Dec 17 live watch, card pp_e1264dfd): another bot pushed commits to
    // the branch on GitHub file by file, and this bot's commit is a squash that doesn't have them.
    // The person presses Push anyway; GitHub turns kwant's push down (not a fast-forward)
    let other = env.tmp.path().join("folders").join("frontend-bot");
    git(env.tmp.path(), &["clone", "-q", "-b", "juno-conn", origin_repo.to_str().unwrap(), other.to_str().unwrap()]);
    commit(&other, "src/board.rs", "pub fn board() {}\n", "Board, file 1");
    commit(&other, "src/board_view.rs", "pub fn view() {}\n", "Board, file 2");
    git(&other, &["push", "-q", "origin", "juno-conn"]);
    let ahead = git(&origin_repo, &["rev-parse", "refs/heads/juno-conn"]);
    // The bot's squash: the same change as `skipped`, as a new commit on its parent
    git(&folder, &["commit", "-q", "--amend", "-m", "Skip the slow test (squashed)"]);
    let squashed = git(&folder, &["rev-parse", "HEAD"]);
    assert_ne!(squashed, skipped);
    let (held, ran) = bash(&env, "t7", push, &folder).await;
    assert!(ran.is_none(), "{held}");
    let card = env.state.db.prepush_cards(&space, 50).await.unwrap().into_iter().find(|r| r.head_sha == squashed).unwrap();
    assert_eq!(card.status, kwnt::db::dev_prepush::BLOCKED, "{card:?}");
    // git reads the hub's refs, sees the push isn't a fast-forward and stops before it sends a pack
    // (Rigel's replay, rigel-2333-scratch/nonff_replay.sh): so kwant asked once and sent nothing
    let ref_reads = || hub_state.seen.lock().unwrap().iter().filter(|(p, _)| p.ends_with("/info/refs")).count();
    let (before, reads_before) = (receive_packs(), ref_reads());
    let (s, v) = call(&env.app, "POST", &format!("/api/dev/prepush/{}/override", card.id), Some(json!({"reason": "the squash is what we want on the branch"}))).await;
    assert_eq!(s.as_u16(), 200, "{v}");
    assert!(ref_reads() > reads_before, "kwant tried: it asked the hub for its refs");
    assert_eq!(receive_packs(), before, "no pack went");
    assert_eq!(git(&origin_repo, &["rev-parse", "refs/heads/juno-conn"]), ahead, "nothing went");
    // The card stays overridden and says why, in its JSON and in the database
    assert_eq!(v["status"], kwnt::db::dev_prepush::OVERRIDDEN, "{v}");
    assert_eq!(v["push_failed"]["kind"], "rejected", "{v}");
    assert_eq!(v["push_failed"]["retry"], false, "the same push can't go: {v}");
    let why = v["push_failed"]["text"].as_str().unwrap();
    assert!(why.contains("juno-conn on demo-org/demo-app has commits this push doesn't have"), "{why}");
    let (s, again) = call(&env.app, "GET", &format!("/api/dev/prepush/{}", card.id), None).await;
    assert_eq!((s.as_u16(), &again["push_failed"]), (200, &v["push_failed"]), "{again}");
    let grant = env.state.db.prepush_grant_of_card(&card.id).await.unwrap().expect("the override's grant");
    assert!(grant.used_at.is_none(), "the grant waits for the bot's push: {grant:?}");

    // 5b. override-back-on-bot-push-failed (Rigel's N1 on #2333): the bot's own push on the
    // person's override, which kwant sends for it, is turned down too (GitHub still has the other
    // bot's commits). The override stays for the bot's retry: the card doesn't say it was pushed
    let reads_before = ref_reads();
    let (allowed, ran) = bash(&env, "t7b", push, &folder).await;
    assert_eq!(allowed["behavior"], "allow", "the override lets the bot's push go: {allowed}");
    let (code, stdout, _) = ran.unwrap();
    assert_eq!((code, stdout.as_str()), (1, ""), "GitHub said no");
    assert!(ref_reads() > reads_before, "kwant tried");
    assert_eq!(git(&origin_repo, &["rev-parse", "refs/heads/juno-conn"]), ahead, "nothing went");
    assert_eq!(env.state.db.prepush_card(&card.id).await.unwrap().unwrap().status, kwnt::db::dev_prepush::OVERRIDDEN, "the override is back for the retry");
    // The same commit, pushed again, goes on the override once more
    let pass = prepush::check_command(&env.state, &env.a, push, &folder).await.expect("the retry may go");
    assert_eq!(pass.overrides, vec![card.id.clone()]);

    // The approver of a claude turn uses the person's Override grant for that push too
    // (BrokerApprover::granted; this test's FixedApprover doesn't): it comes back with the override.
    // A push that went, or one kwant didn't send (the bot's own command ran), gives nothing back
    let grant = pass.grant.clone().expect("the override's grant covers the retry");
    let (went, refused) = (
        connected_push::Sent { ok: true, text: "Pushed".into(), why: None },
        connected_push::Sent { ok: false, text: "GitHub said no".into(), why: Some("rejected") },
    );
    assert_eq!(prepush::use_up(&env.state, &pass).await, None);
    assert!(env.state.db.use_prepush_grant(&grant.id, &card.id).await.unwrap(), "as the approver does");
    prepush::give_back(&env.state, &pass, Some(&went)).await;
    prepush::give_back(&env.state, &pass, None).await;
    assert_eq!(env.state.db.prepush_card(&card.id).await.unwrap().unwrap().status, kwnt::db::dev_prepush::PUSHED, "a push that went keeps it used");
    assert!(env.state.db.prepush_grant_of_card(&card.id).await.unwrap().unwrap().used_at.is_some());
    prepush::give_back(&env.state, &pass, Some(&refused)).await;
    assert_eq!(env.state.db.prepush_card(&card.id).await.unwrap().unwrap().status, kwnt::db::dev_prepush::OVERRIDDEN);
    assert!(env.state.db.prepush_grant_of_card(&card.id).await.unwrap().unwrap().used_at.is_none(), "the grant is back too");
    // Still one push per override: a second push on it while the first is out is refused
    assert_eq!(prepush::use_up(&env.state, &pass).await, None);
    assert!(prepush::use_up(&env.state, &pass).await.is_some_and(|why| why.contains("another push used it")));
    prepush::give_back(&env.state, &pass, Some(&refused)).await;
    assert_eq!(env.state.db.prepush_card(&card.id).await.unwrap().unwrap().status, kwnt::db::dev_prepush::OVERRIDDEN);

    // 6. The bot pushes again from a worktree of the same repo (another folder), as StudioLead did.
    // Another commit there isn't covered by the person's override
    let wt = env.tmp.path().join("folders").join("conn-push");
    git(&folder, &["worktree", "add", "-q", "--detach", wt.to_str().unwrap(), "juno-conn"]);
    let wt_key = wt.canonicalize().unwrap().to_string_lossy().into_owned();
    commit(&wt, "src/later.rs", &clean_review("CONNLATER"), "Something later");
    let later = git(&wt, &["rev-parse", "HEAD"]);
    assert!(env.state.db.live_override_elsewhere(&space, &env.a, &wt_key, "juno-conn", &later).await.unwrap().is_none(), "another commit");
    assert!(env.state.db.live_override_elsewhere(&space, &env.a, &wt_key, "juno-other", &squashed).await.unwrap().is_none(), "another branch");
    let found = env.state.db.live_override_elsewhere(&space, &env.a, &wt_key, "juno-conn", &squashed).await.unwrap().expect("the same commit");
    assert_eq!(found.id, card.id);
    if let Ok(pass) = prepush::check_command(&env.state, &env.a, "git push origin HEAD:juno-conn", &wt).await {
        assert!(!pass.overrides.contains(&card.id), "{:?}", pass.overrides);
    }
    assert!(env.state.db.prepush_grant_of_card(&card.id).await.unwrap().unwrap().used_at.is_none(), "still waiting");
    // Once GitHub's branch no longer has the other bot's commits (here they are dropped), the same
    // commit is a fast-forward, and the person's override covers it from the worktree
    git(&origin_repo, &["update-ref", "refs/heads/juno-conn", &git(&folder, &["rev-parse", "HEAD~1"])]);
    git(&wt, &["checkout", "-q", "--detach", &squashed]);
    let cards_before = env.state.db.prepush_cards(&space, 200).await.unwrap().iter().filter(|r| r.folder == wt_key && r.head_sha == squashed).count();
    assert_eq!(cards_before, 0);
    let (allowed, ran) = bash(&env, "t8", push, &wt).await;
    assert_eq!(allowed["behavior"], "allow", "the override covers the same commit from the worktree: {allowed}");
    let (code, stdout, stderr) = ran.unwrap();
    assert_eq!((code, stderr.as_str()), (0, ""), "{stdout}");
    assert_eq!(git(&origin_repo, &["rev-parse", "refs/heads/juno-conn"]), squashed, "GitHub has the squash");
    assert_eq!(env.state.db.prepush_card(&card.id).await.unwrap().unwrap().status, kwnt::db::dev_prepush::PUSHED);
    assert_eq!(env.state.db.prepush_cards(&space, 200).await.unwrap().iter().filter(|r| r.folder == wt_key && r.head_sha == squashed).count(), 0, "no new card for the worktree");
    let (_, after) = call(&env.app, "GET", &format!("/api/dev/prepush/{}", card.id), None).await;
    assert!(after["push_failed"].is_null(), "a pushed card says nothing failed: {after}");
    connected_push::github_origin_for_test(None);
}
