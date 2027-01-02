//! push-to-main-uses-the-connection: a push to a protected branch that the person approves on the
//! production card goes with the GitHub account connected in Apps & accounts, like any other push.
//! Before, it ran as the bot's own command and failed with "could not read Username" wherever the
//! machine's git has no login.
//!
//! "GitHub" is `git http-backend` behind a small HTTP server on this machine that wants the
//! connection's token, as in `connected_push_test.rs`. The GitHub origin (and, for kwant's own shell
//! tool, the computer mode) is process-wide, so the tests here take turns.
#![cfg(unix)]

mod common;

use axum::body::Bytes;
use axum::http::{HeaderMap, Method, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use base64::Engine;
use common::*;
use kwnt::db::models::McpServer;
use kwnt::db::spaces::SpaceId;
use kwnt::drivers::events::RuntimeEvent;
use kwnt::mcp::prod_floor::FloorKind;
use kwnt::mcp::risk_key::RiskKey;
use kwnt::mcp::{ApprovalOutcome, FixedApprover, McpTurnContext, ToolApprovalRequest, ToolApprover};
use kwnt::server::computer;
use kwnt::server::dev::{connected_push, floor, prepush};
use kwnt::server::mcp_runtime::{BrokerApprover, PermissionSession};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

static TURN: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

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

/// A Dev mode space whose bot has a GitHub connection, "GitHub" itself, and the bot's folder with
/// `main` checked out and one commit GitHub doesn't have.
struct World {
    env: Env,
    space: String,
    hub: Arc<Hub>,
    /// demo-org/demo-app on "GitHub".
    repo: PathBuf,
    folder: PathBuf,
    token: String,
    header: String,
    /// The commit to push.
    sha: String,
}

/// `seeded`: GitHub's `main` has the bot's first commit already; else the repo there is empty.
/// `at`: where in the bot's folder the clone is.
async fn world(seeded: bool, at: &str) -> World {
    let env = setup().await;
    let space = env.state.db.get_kwant(&env.a).await.unwrap().unwrap().space_id;
    let root = env.tmp.path().join("hub");
    let repo = root.join("demo-org").join("demo-app.git");
    std::fs::create_dir_all(&repo).unwrap();
    git(&repo, &["init", "-q", "--bare", "-b", "main"]);
    git(&repo, &["config", "http.receivepack", "true"]);
    let token = format!("{}{}", ["github", "_pat_"].concat(), "C4n4ryT0k3n".repeat(6));
    let header = format!("Basic {}", base64::engine::general_purpose::STANDARD.encode(format!("x-access-token:{token}")));
    let hub = Arc::new(Hub { root, want: Mutex::new(header.clone()), ..Default::default() });
    let base = serve_hub(hub.clone()).await;
    connected_push::github_origin_for_test(Some(&base));

    // Where kwant's own shell tool runs this bot's commands; claude's `Bash` is given it too
    let (_, folder) = kwnt::server::routes::resolve_sandbox_target_info(&env.state, &env.a).await.unwrap();
    let clone = folder.join(at);
    std::fs::create_dir_all(&clone).unwrap();
    git(&clone, &["init", "-q", "-b", "main"]);
    commit(&clone, "README.md", "Widgets\n", "Start");
    if seeded {
        git(&clone, &["push", "-q", repo.to_str().unwrap(), "main"]);
    }
    git(&clone, &["remote", "add", "origin", &format!("{base}/demo-org/demo-app.git")]);
    let sha = commit(&clone, "src/widgets.rs", "pub fn count() -> u32 { 4 }\n", "Count widgets");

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
    World { env, space, hub, repo, folder, token, header, sha }
}

impl World {
    /// The approver of a real turn in the bot's direct chat: a card the person answers.
    fn person(&self) -> Arc<dyn ToolApprover> {
        let state = &self.env.state;
        Arc::new(BrokerApprover {
            db: state.db.clone(),
            data_dir: state.config.data_dir.clone(),
            broker: state.broker.clone(),
            events: state.event_sender.clone(),
            timeout: Duration::from_secs(60),
            conversation: self.env.a.clone(),
            chat: Some(json!({"direct_kwant_id": self.env.a})),
            always_ask: false,
            strict_ask: false,
            started_by: None,
            steps: Default::default(),
        })
    }

    /// What claude's permission tool answers about `command` (claude's `Bash` asks it).
    async fn ask(&self, command: &str, approver: Arc<dyn ToolApprover>) -> Value {
        self.ask_in(&uuid::Uuid::new_v4().simple().to_string(), command, approver).await
    }

    /// [`Self::ask`] in the turn `turn-<key>`, for its call `tu_<key>`.
    async fn ask_in(&self, key: &str, command: &str, approver: Arc<dyn ToolApprover>) -> Value {
        let env = &self.env;
        let ctx = McpTurnContext {
            servers: vec![],
            approver,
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
        let session = PermissionSession::new(env.a.clone(), "Juno".into(), format!("turn-{key}"), ctx, Some(self.folder.clone()));
        env.state.mcp_sessions.lock().await.insert(key.to_string(), session);
        let ask = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": "approve", "arguments": {
            "tool_name": "Bash", "input": {"command": command}, "tool_use_id": format!("tu_{key}")}}});
        let (s, v) = call(&env.app, "POST", &format!("/api/mcp/permission/{key}"), Some(ask)).await;
        assert!(s.is_success(), "{s} {v}");
        serde_json::from_str(v["result"]["content"][0]["text"].as_str().unwrap()).unwrap()
    }

    /// [`Self::ask`] while the person answers its one card with `decision`, after `before` ran:
    /// the answer and the card.
    async fn answered(&self, command: &str, decision: &str, before: impl FnOnce()) -> (Value, Value) {
        let mut cards = self.env.state.event_sender.subscribe();
        let (answer, card) = tokio::join!(self.ask(command, self.person()), async {
            let (id, card) = next_card(&mut cards).await;
            before();
            resolve(&self.env, &id, decision).await;
            card
        });
        (answer, card)
    }

    /// Runs what claude was allowed to run, as claude would: (exit code, stdout, stderr).
    async fn run(&self, answer: &Value) -> (i32, String, String) {
        assert_eq!(answer["behavior"], "allow", "{answer}");
        // Awaited, never blocking: "GitHub" runs on this test's runtime
        let child = tokio::process::Command::new("sh")
            .arg("-c")
            .arg(answer["updatedInput"]["command"].as_str().unwrap())
            .current_dir(&self.folder)
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_ASKPASS", "")
            .env_remove("SSH_ASKPASS")
            .kill_on_drop(true)
            .output();
        let out = tokio::time::timeout(Duration::from_secs(60), child).await.expect("done within 60 s").unwrap();
        (out.status.code().unwrap_or(-1), String::from_utf8_lossy(&out.stdout).into_owned(), String::from_utf8_lossy(&out.stderr).into_owned())
    }

    /// The commit GitHub's `branch` is at.
    fn on_github(&self, branch: &str) -> Option<String> {
        let out = std::process::Command::new("git").arg("-C").arg(&self.repo).args(["rev-parse", "--verify", "-q", &format!("refs/heads/{branch}")]).output().unwrap();
        out.status.success().then(|| String::from_utf8_lossy(&out.stdout).trim().to_string())
    }

    fn went(&self, sha: &str, branch: &str) -> String {
        format!("Pushed {sha} to {branch} on demo-org/demo-app with the GitHub account connected in Apps & accounts.\n")
    }

    /// Whether kwant asked GitHub anything with the connection's token.
    fn used_the_connection(&self) -> bool {
        self.hub.seen.lock().unwrap().iter().any(|(_, a)| a.as_deref() == Some(self.header.as_str()))
    }
}

async fn next_card(rx: &mut tokio::sync::broadcast::Receiver<RuntimeEvent>) -> (String, Value) {
    loop {
        let event = tokio::time::timeout(Duration::from_secs(30), rx.recv()).await.expect("a card").unwrap();
        if let RuntimeEvent::ApprovalRequired { id, details, .. } = event.unscoped() {
            return (id.clone(), details.clone());
        }
    }
}

async fn resolve(env: &Env, id: &str, decision: &str) {
    let body = json!({"decision": decision, "without_backup": true});
    let (s, v) = call(&env.app, "POST", &format!("/api/approvals/{id}/resolve"), Some(body)).await;
    assert_eq!(s.as_u16(), 200, "{v}");
}

const PUSH: &str = "git push origin main";
/// The same push with `main` checked out, without its name.
const NO_BRANCH: [&str; 3] = ["git push origin HEAD", "git push origin @", "git push origin"];

/// The case: a repo that is empty on GitHub, and one that has `main`.
#[tokio::test]
async fn an_approved_push_to_main_goes_with_the_connected_account() {
    let _turn = TURN.lock().await;
    for seeded in [false, true] {
        let w = world(seeded, "").await;
        let (answer, card) = w.answered(PUSH, "allow_once", || {}).await;
        assert_eq!(card["prod_floor"]["kind"], "push_main", "{card}");
        assert_eq!(card["arguments"]["command"], PUSH, "the card shows what the bot wrote: {card}");
        let (code, stdout, stderr) = w.run(&answer).await;
        assert_eq!((code, stdout.as_str(), stderr.as_str()), (0, w.went(&w.sha, "main").as_str(), ""), "seeded: {seeded}");
        assert_eq!(w.on_github("main").as_deref(), Some(w.sha.as_str()), "seeded: {seeded}");
        assert_eq!(git(&w.folder, &["rev-parse", "refs/remotes/origin/main"]), w.sha, "the bot's git sees it pushed");
        // The production card is the only question: no pre-push check
        assert!(w.env.state.db.prepush_cards(&w.space, 50).await.unwrap().is_empty());

        // The token is nowhere the bot reads
        for secret in [w.token.as_str(), w.header.trim_start_matches("Basic ")] {
            assert!(!answer.to_string().contains(secret) && !card.to_string().contains(secret) && !stdout.contains(secret));
            for (path, bytes) in files(&w.folder) {
                assert!(!has(&bytes, secret), "{}", path.display());
            }
        }
    }
}

#[tokio::test]
async fn a_declined_push_to_main_sends_nothing() {
    let _turn = TURN.lock().await;
    let w = world(true, "").await;
    let before = w.on_github("main");
    let (answer, _) = w.answered(PUSH, "deny", || {}).await;
    assert_eq!(answer["behavior"], "deny", "{answer}");
    assert_eq!(w.on_github("main"), before);
    assert!(w.hub.seen.lock().unwrap().is_empty(), "GitHub was never asked");
}

/// After "Always allow" the next push to main goes without a question, with the connection too.
#[tokio::test]
async fn an_always_allowed_push_to_main_goes_without_a_question() {
    let _turn = TURN.lock().await;
    let w = world(true, "").await;
    let (answer, _) = w.answered(PUSH, "always_allow", || {}).await;
    assert_eq!(w.run(&answer).await.1, w.went(&w.sha, "main"));

    let next = commit(&w.folder, "src/more.rs", "pub fn more() {}\n", "More widgets");
    let mut cards = w.env.state.event_sender.subscribe();
    let answer = w.ask(PUSH, w.person()).await;
    assert_eq!(w.run(&answer).await.1, w.went(&next, "main"));
    assert_eq!(w.on_github("main").as_deref(), Some(next.as_str()));
    while let Ok(event) = cards.try_recv() {
        assert!(!matches!(event.unscoped(), RuntimeEvent::ApprovalRequired { .. }), "no card");
    }
}

/// A commit made while the card waits isn't what the person approved.
#[tokio::test]
async fn the_commit_the_person_was_asked_about_is_the_one_that_goes() {
    let _turn = TURN.lock().await;
    let w = world(true, "").await;
    let (answer, _) = w
        .answered(PUSH, "allow_once", || {
            commit(&w.folder, "src/late.rs", "pub fn late() {}\n", "Slipped in");
        })
        .await;
    assert_ne!(git(&w.folder, &["rev-parse", "main"]), w.sha);
    assert_eq!(w.run(&answer).await.1, w.went(&w.sha, "main"));
    assert_eq!(w.on_github("main").as_deref(), Some(w.sha.as_str()));
}

/// Anything but one plain push of a branch to GitHub runs as the bot wrote it (or is refused, as
/// today), and never with the connection.
#[tokio::test]
async fn other_pushes_never_use_the_connection() {
    let _turn = TURN.lock().await;
    let w = world(true, "").await;
    git(&w.folder, &["tag", "v1.0.0"]);
    git(&w.folder, &["branch", "side"]);
    git(&w.folder, &["remote", "add", "elsewhere", "https://git.example.com/demo-org/demo-app.git"]);
    for command in [
        "git push --force origin main",
        "git push --force-with-lease origin main",
        "git push origin +main",
        "git push origin :main",
        "git push origin --delete main",
        "git push origin v1.0.0",
        "git push origin main refs/tags/v1.0.0",
        "git push --tags origin main",
        "git push --all origin",
        "git push origin main side",
        "git push origin main && git push origin side",
        "git push elsewhere main",
    ] {
        let answer = w.ask(command, Arc::new(FixedApprover(true))).await;
        if answer["behavior"] == "allow" {
            assert_eq!(answer["updatedInput"]["command"], command, "as written");
        }
        assert!(w.hub.seen.lock().unwrap().is_empty(), "{command}: GitHub was never asked");
    }
}

/// GitHub's main moved on: never forced, and the bot reads what to do.
#[tokio::test]
async fn a_push_to_main_behind_github_is_told_to_fetch_first() {
    let _turn = TURN.lock().await;
    let w = world(true, "").await;
    let other = w.env.tmp.path().join("other");
    git(w.env.tmp.path(), &["clone", "-q", w.repo.to_str().unwrap(), other.to_str().unwrap()]);
    let theirs = commit(&other, "src/theirs.rs", "pub fn theirs() {}\n", "Someone else's work");
    git(&other, &["push", "-q", "origin", "main"]);

    let (answer, _) = w.answered(PUSH, "allow_once", || {}).await;
    let (code, stdout, stderr) = w.run(&answer).await;
    assert_eq!((code, stdout.as_str()), (1, ""));
    assert!(stderr.contains("main on demo-org/demo-app has commits this push doesn't have"), "{stderr}");
    assert_eq!(w.on_github("main"), Some(theirs));
}

/// A push that names its branch goes with the connection, from any folder; one that doesn't
/// (`HEAD`, `@`, no branch) still gets the production card and runs as the bot wrote it.
#[tokio::test]
async fn only_a_push_that_names_its_branch_uses_the_connection() {
    let _turn = TURN.lock().await;
    let w = world(true, "").await;
    for command in NO_BRANCH {
        let (answer, card) = w.answered(command, "allow_once", || {}).await;
        assert_eq!(card["prod_floor"]["kind"], "push_main", "{command}: {card}");
        assert_eq!(answer["updatedInput"]["command"], command, "as written: {answer}");
        assert!(!w.used_the_connection(), "{command}");
    }
    let (answer, card) = w.answered("git push origin HEAD:main", "allow_once", || {}).await;
    assert_eq!(card["prod_floor"]["kind"], "push_main", "{card}");
    assert_eq!(w.run(&answer).await.1, w.went(&w.sha, "main"));

    // `main` in a clone inside the folder, which has another branch out
    let w = world(true, "app").await;
    git(&w.folder, &["init", "-q", "-b", "notes"]);
    commit(&w.folder, "notes.md", "Notes\n", "Notes");
    let command = "cd app && git push origin HEAD";
    let (answer, card) = w.answered(command, "allow_once", || {}).await;
    assert_eq!(card["prod_floor"]["kind"], "push_main", "{card}");
    assert_eq!(answer["updatedInput"]["command"], command, "as written: {answer}");
    assert!(!w.used_the_connection());
    let (answer, card) = w.answered("cd app && git push origin main", "allow_once", || {}).await;
    assert_eq!(card["prod_floor"]["kind"], "push_main", "{card}");
    assert_eq!(w.run(&answer).await.1, w.went(&w.sha, "main"));
}

/// The bot's real approver, asked with the branch `side` checked out.
struct OnSide {
    inner: Arc<dyn ToolApprover>,
    folder: PathBuf,
}

#[async_trait::async_trait]
impl ToolApprover for OnSide {
    async fn approve(&self, request: ToolApprovalRequest) -> bool {
        self.decide(request).await.allowed()
    }

    async fn decide(&self, request: ToolApprovalRequest) -> ApprovalOutcome {
        git(&self.folder, &["checkout", "-q", "side"]);
        self.inner.decide(request).await
    }
}

/// What the check read and what the approver reads are the same push: by name it gets the
/// production card, and without a name kwant sends nothing itself. Approvals are off.
#[tokio::test]
async fn a_push_goes_to_main_only_after_the_card_about_main() {
    let _turn = TURN.lock().await;
    let w = world(true, "").await;
    let (state, bot) = (&w.env.state, w.env.a.as_str());
    git(&w.folder, &["branch", "side"]);
    state.db.set_kwant_approvals(bot, "off").await.unwrap();
    let before = w.on_github("main");
    let on_side = || Arc::new(OnSide { inner: w.person(), folder: w.folder.clone() });

    for command in NO_BRANCH {
        // claude's `Bash`
        git(&w.folder, &["checkout", "-q", "main"]);
        let answer = w.ask(command, on_side()).await;
        assert_eq!(git(&w.folder, &["branch", "--show-current"]), "side");
        assert_eq!(answer["updatedInput"]["command"], command, "as written: {answer}");
        w.run(&answer).await;
        // kwant's own shell tool: its check, then its approval, in its order
        git(&w.folder, &["checkout", "-q", "main"]);
        let pass = prepush::check_command(state, bot, command, &w.folder).await.unwrap();
        git(&w.folder, &["checkout", "-q", "side"]);
        assert!(computer::approve_local_shell_granted(state, bot, command, &w.folder, pass.grant.as_ref()).await, "{command}");
        assert!(pass.push.is_none() && pass.pinned.is_none(), "{command}: {:?}", pass.pinned);

        assert!(!w.used_the_connection(), "{command}");
        assert_eq!(w.on_github("main"), before, "{command}");
    }

    git(&w.folder, &["checkout", "-q", "main"]);
    let mut cards = state.event_sender.subscribe();
    let (answer, card) = tokio::join!(w.ask(PUSH, on_side()), async {
        let (id, card) = next_card(&mut cards).await;
        resolve(&w.env, &id, "deny").await;
        card
    });
    assert_eq!(card["prod_floor"]["kind"], "push_main", "{card}");
    assert_eq!(answer["behavior"], "deny", "{answer}");
    assert_eq!(w.on_github("main"), before);
}

impl World {
    /// The person's Always allow for these kinds of step, from this bot in this space.
    async fn always_allowed(&self, kinds: &[&str]) {
        for kind in kinds {
            let key = RiskKey::new("prod_floor", &format!("{}:{kind}", self.space)).unwrap();
            self.env.state.broker.allow_bot_wide(&self.env.a, &key, "Bash").await;
        }
    }

    /// What `command` is told before anyone is asked: None when the check lets it go on to its card.
    /// Claude's `Bash` and kwant's own shell tool send back the same ones.
    async fn sent_back(&self, command: &str) -> Option<String> {
        let answer = self.ask(command, Arc::new(FixedApprover(true))).await;
        let own = prepush::check_command(&self.env.state, &self.env.a, command, &self.folder).await.err();
        assert_eq!(answer["behavior"] == "deny", own.is_some(), "{command}: {answer} {own:?}");
        // A check may end between the two, and then the second answer says how
        if own.as_deref() == Some(prepush::RUN_ALONE) {
            assert_eq!(answer["message"].as_str(), Some(prepush::RUN_ALONE), "{command}");
        }
        own
    }
}

/// A push that something else runs before goes back to the bot, whatever a card would ask about
/// and whatever the person has always allowed.
#[tokio::test]
async fn a_push_after_another_step_goes_back_to_be_run_on_its_own() {
    let _turn = TURN.lock().await;
    let w = world(true, "app").await;
    git(&w.folder, &["init", "-q", "-b", "notes"]);
    commit(&w.folder, "notes.md", "Notes\n", "Notes");
    let mine = w.folder.join("my app");
    std::fs::create_dir_all(&mine).unwrap();
    git(&mine, &["init", "-q", "-b", "main"]);
    commit(&mine, "notes.md", "Notes\n", "Notes");
    w.always_allowed(&["destructive", "deploy_migration", "push_main"]).await;
    for command in [
        "rm -rf uploads; git -C app push",
        "rm -rf uploads && git push origin feature",
        "fly deploy && git push origin main",
        "cargo test && git push origin main",
        "git -C \"my app\" push origin main; rm -rf node_modules; git -C 'my app' push -f origin HEAD",
    ] {
        let why = w.sent_back(command).await.unwrap_or_else(|| panic!("{command} went on"));
        assert_eq!(why, prepush::RUN_ALONE, "{command}");
    }
    let asked = w.env.state.db.list_approvals(&SpaceId::new(&w.space), None, Some(&w.env.a)).await.unwrap();
    assert!(asked.is_empty(), "no card, and nothing ran on a grant: {}", asked.len());
}

/// A push is checked unless the card is about that push.
#[tokio::test]
async fn a_push_beside_a_card_about_another_step_is_still_checked() {
    let _turn = TURN.lock().await;
    let w = world(true, "").await;
    git(&w.folder, &["checkout", "-q", "-b", "side"]);
    commit(&w.folder, "src/more.rs", "pub fn more() {}\n", "Count more");
    w.always_allowed(&["destructive", "deploy_migration"]).await;
    for command in ["git push origin side; rm -rf uploads", "git push origin side && fly deploy"] {
        let why = w.sent_back(command).await.unwrap_or_else(|| panic!("{command} went on"));
        assert!(why.contains("push of side"), "{command}: {why}");
        assert_ne!(why, prepush::RUN_ALONE, "{command}");
    }
    let rows = w.env.state.db.prepush_cards(&w.space, 50).await.unwrap();
    assert!(!rows.is_empty() && rows.iter().all(|r| r.branch == "side"), "a check of that push, and of nothing else");

    // The card is about the push, first or beside the deploy: it asks, and the check leaves it to it
    for command in ["git push origin main", "git push origin main && fly deploy", "git push heroku main", "sleep 5; git push origin main", "git push origin side && git push origin main"] {
        assert_eq!(w.sent_back(command).await, None, "{command}");
    }
}

/// Where a push's output goes is no branch: the push is the one without it.
#[tokio::test]
async fn a_push_with_a_redirect_asks_like_the_same_push() {
    let _turn = TURN.lock().await;
    let w = world(true, "").await;
    let (state, bot) = (&w.env.state, w.env.a.as_str());
    for command in ["git push origin 2>&1", "git push > log", "git push 2>&1 origin main"] {
        assert_eq!(w.sent_back(command).await, None, "{command}: left to its card");
        let (answer, card) = w.answered(command, "deny", || {}).await;
        assert_eq!(card["prod_floor"]["kind"], "push_main", "{command}: {card}");
        assert_eq!(answer["behavior"], "deny", "{command}: {answer}");
        state.broker.declined.clear(bot, bot);
        let (found, _) = floor::for_shell(&state.db, bot, command, &w.folder).await.expect(command);
        assert_eq!(found.kind, FloorKind::PushMain, "{command}");
    }
    assert!(state.db.prepush_cards(&w.space, 50).await.unwrap().is_empty(), "no branch named after a file was checked");
}

/// The production card asks about the branch checked out where the push runs, for claude's `Bash`
/// and kwant's own shell tool alike.
#[tokio::test]
async fn a_push_is_judged_where_it_runs() {
    let _turn = TURN.lock().await;
    let w = world(true, "app").await;
    let (state, bot) = (&w.env.state, w.env.a.as_str());
    let before = w.on_github("main");
    // The bot's own folder is on another branch, and so is `side`
    for (at, branch) in [("", "notes"), ("my app", "main"), ("side", "feat/y")] {
        let dir = w.folder.join(at);
        std::fs::create_dir_all(&dir).unwrap();
        git(&dir, &["init", "-q", "-b", branch]);
        commit(&dir, "notes.md", "Notes\n", "Notes");
    }
    for command in [
        "cd app && git push origin HEAD",
        "cd app && git push origin @",
        "cd app && git push",
        "git -C app push origin HEAD",
        "cd \"my app\" && git push origin HEAD",
        "git -C \"my app\" push origin HEAD",
        "git -C 'my app' push origin main",
        "git -C side push origin HEAD && git -C app push origin HEAD",
    ] {
        let (answer, card) = w.answered(command, "deny", || {}).await;
        assert_eq!(card["prod_floor"]["kind"], "push_main", "{command}: {card}");
        assert_eq!(answer["behavior"], "deny", "{command}: {answer}");
        // As when the person writes again: else their no covers the next `git push` here, with no card
        state.broker.declined.clear(bot, bot);

        let pass = prepush::check_command(state, bot, command, &w.folder).await.unwrap();
        let mut cards = state.event_sender.subscribe();
        let (allowed, card) = tokio::join!(computer::approve_local_shell_granted(state, bot, command, &w.folder, pass.grant.as_ref()), async {
            let (id, card) = next_card(&mut cards).await;
            resolve(&w.env, &id, "deny").await;
            card
        });
        assert_eq!(card["prod_floor"]["kind"], "push_main", "{command}: {card}");
        assert!(!allowed, "{command}");
    }
    assert!(!w.used_the_connection());
    assert_eq!(w.on_github("main"), before);

    // The other way round: the bot's own folder is on main, the push goes from another branch
    git(&w.folder, &["checkout", "-q", "-b", "main"]);
    git(&w.folder.join("app"), &["checkout", "-q", "-b", "feat/x"]);
    for command in ["cd app && git push origin HEAD", "git -C side push origin HEAD"] {
        assert!(floor::for_shell(&state.db, bot, command, &w.folder).await.is_none(), "{command}");
    }
    for command in ["git push origin HEAD", "cd app && git push origin main"] {
        let (found, _) = floor::for_shell(&state.db, bot, command, &w.folder).await.expect(command);
        assert_eq!(found.kind, FloorKind::PushMain, "{command}");
    }
}

/// A folder with a space, quoted: the push and the fetch both go with the connection.
#[tokio::test]
async fn a_quoted_folder_with_a_space_uses_the_connection() {
    let _turn = TURN.lock().await;
    let w = world(true, "my app").await;
    let push = "cd \"my app\" && git push origin main";
    let (answer, card) = w.answered(push, "allow_once", || {}).await;
    assert_eq!(card["arguments"]["command"], push, "{card}");
    assert_eq!(w.run(&answer).await.1, w.went(&w.sha, "main"));
    assert_eq!(w.on_github("main").as_deref(), Some(w.sha.as_str()));

    let other = w.env.tmp.path().join("other");
    git(w.env.tmp.path(), &["clone", "-q", w.repo.to_str().unwrap(), other.to_str().unwrap()]);
    let tip = commit(&other, "src/theirs.rs", "pub fn theirs() {}\n", "Someone else's work");
    git(&other, &["push", "-q", "origin", "main"]);
    let answer = w.ask("cd \"my app\" && git fetch origin main && git rev-parse origin/main", Arc::new(FixedApprover(true))).await;
    let (code, stdout, stderr) = w.run(&answer).await;
    assert_eq!((code, stderr.as_str()), (0, ""), "{stdout}");
    assert!(stdout.starts_with("kwant fetched origin/main") && stdout.trim_end().ends_with(&tip), "{stdout}");
}

/// kwant's own shell tool (Local mode) does the same, and its card shows what the bot wrote.
#[tokio::test]
async fn kwants_own_shell_tool_sends_an_approved_push_to_main_with_the_connection() {
    let _turn = TURN.lock().await;
    let w = world(true, "").await;
    let chrome = w.env.tmp.path().join("fake-chrome");
    std::fs::write(&chrome, "").unwrap();
    std::env::set_var("KWNT_CHROME_PATH", &chrome);
    std::env::set_var("KWNT_COMPUTER_MODE", "local");
    let before = w.on_github("main");
    for (decision, sent) in [("deny", false), ("allow_once", true)] {
        let mut cards = w.env.state.event_sender.subscribe();
        let args = json!({"command": PUSH});
        let (out, card) = tokio::join!(kwnt::server::routes::execute_tool(&w.env.state, Some(&w.env.a), "execute_shell", &args), async {
            let (id, card) = next_card(&mut cards).await;
            resolve(&w.env, &id, decision).await;
            card
        });
        assert_eq!(card["prod_floor"]["kind"], "push_main", "{card}");
        assert_eq!(card["arguments"]["command"], PUSH, "{card}");
        if sent {
            let out = out.unwrap();
            assert_eq!((&out["success"], out["stdout"].as_str().unwrap()), (&json!(true), w.went(&w.sha, "main").as_str()), "{out}");
            assert_eq!(w.on_github("main").as_deref(), Some(w.sha.as_str()));
        } else {
            assert!(out.is_err());
            assert_eq!(w.on_github("main"), before);
            assert!(!w.used_the_connection());
        }
    }
    std::env::remove_var("KWNT_COMPUTER_MODE");
    std::env::remove_var("KWNT_CHROME_PATH");
}

/// The record of the running reply that [`World::ask_in`] asks in, with its push as the open step.
async fn running(w: &World, key: &str) {
    let push = json!([{"id": format!("tu_{key}"), "name": "Bash", "args": json!({"command": PUSH}).to_string(), "read_only": false, "done": false}]);
    let turn = kwnt::db::continuity::RunningTurn {
        turn_id: format!("turn-{key}"),
        kwant_id: w.env.a.clone(),
        kwant_name: "Ben".into(),
        direct_kwant_id: Some(w.env.a.clone()),
        started_at: chrono::Utc::now(),
        asks: Some(true),
        prompt: Some("publish the widget page".into()),
        steps: Some(push.to_string()),
        ..Default::default()
    };
    w.env.state.db.add_running_turn(&turn).await.unwrap();
}

/// kwant sends this push itself, so the reply's record says first that it goes. When that can't be
/// saved, GitHub gets nothing.
#[tokio::test]
async fn a_push_that_cant_be_noted_as_going_never_reaches_github() {
    let _turn = TURN.lock().await;
    let w = world(true, "").await;
    let before = w.on_github("main");
    running(&w, "unnoted").await;
    let raw = sqlx::SqlitePool::connect(&format!("sqlite://{}", w.env.tmp.path().join("data").join("kwnt.db").display())).await.unwrap();
    let full = "CREATE TRIGGER full_disk BEFORE UPDATE ON running_turns BEGIN SELECT RAISE(ABORT, 'database or disk is full'); END";
    sqlx::query(full).execute(&raw).await.unwrap();
    let answer = w.ask_in("unnoted", PUSH, Arc::new(FixedApprover(true))).await;
    assert_eq!(answer["behavior"], "deny", "{answer}");
    assert!(answer["message"].as_str().unwrap().contains("Nothing was pushed"), "{answer}");
    assert_eq!(w.on_github("main"), before);
    assert!(w.hub.seen.lock().unwrap().is_empty(), "GitHub was never asked");
}

/// kwant sent it and stopped before claude heard: the person is asked, and nothing sends it again.
#[tokio::test]
async fn a_push_kwant_sent_before_a_restart_is_asked_about() {
    let _turn = TURN.lock().await;
    let w = world(true, "").await;
    running(&w, "sent").await;
    let answer = w.ask_in("sent", PUSH, Arc::new(FixedApprover(true))).await;
    assert_eq!(answer["behavior"], "allow", "{answer}");
    assert_eq!(w.on_github("main").as_deref(), Some(w.sha.as_str()), "it went");
    // The review was a turn of its own, whose record goes a moment after its answer
    let raw = sqlx::SqlitePool::connect(&format!("sqlite://{}", w.env.tmp.path().join("data").join("kwnt.db").display())).await.unwrap();
    wait_for("the review's record to go", || async { sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM running_turns").fetch_one(&raw).await.unwrap() == 1 }).await;
    assert_eq!(kwnt::server::routes::interrupt_running_turns(&w.env.state).await, 1);
    assert!(w.env.state.db.list_parked().await.unwrap().is_empty(), "not continued");
    let note = messages(&w.env, &w.env.a).await.into_iter().rfind(|m| m.sender_role == "system").expect("a note");
    assert!(note.text.contains("which may already have gone out"), "{}", note.text);
}
