//! project-map-server over HTTP and through its tool: `GET …/dev/map` is `null` until a drawing
//! saves; Draw marks the map `drawing` and a second press does nothing; `project_map_save`
//! refuses a bad map with one line, stores a good one with kwant's own flags (a bot's
//! `risk_rule` flag is dropped) and the repo's deps read from its manifests at HEAD; a drawing
//! that ends without a save keeps the old map and says why. Both routes are the person's.
//! With no `?repo=` the routes use the space's repo, and say `no_repo` when it watches none.
//!
//! No model runs: Draw's turn is held, and the test calls the tool the way the turn would.
//! The repo is a throwaway `git init` with no remote.

use axum::{
    body::{to_bytes, Body},
    extract::ConnectInfo,
    http::{Request, StatusCode},
    Router,
};
use kwnt::{
    broker::PermissionBroker,
    drivers::events::RuntimeEvent,
    config::Config,
    db::{
        models::{Kwant, NewKwant, NewTeam},
        spaces::SpaceId,
        Database,
    },
    router::LayaRouter,
    server::{
        auth::{ApiToken, Require},
        continuity::{SelfScope, TurnOrigin},
        create_router,
        dev::map::draw,
        mcp_runtime, AppState,
    },
    tools::ToolRunner,
};
use serde_json::{json, Value};
use std::net::SocketAddr;
use std::path::Path;
use std::sync::Arc;
use tempfile::{tempdir, TempDir};
use tokio::sync::broadcast::{error::TryRecvError, Receiver};
use tower::ServiceExt;

const TOKEN: &str = "project-map-test-token-0123456789abcdef";

async fn setup() -> (Router, AppState, TempDir) {
    let tmp = tempdir().unwrap();
    let data = tmp.path().join("data");
    std::fs::create_dir_all(&data).unwrap();
    let db = Database::init(&data).await.unwrap();
    db.set_setting("keep_going_turns", "0").await.unwrap();
    let config = Config { data_dir: data.clone(), ..Config::default() };
    let mut state = AppState::new(
        config.clone(),
        db,
        ToolRunner::new(data.join("workspace")),
        PermissionBroker::new(),
        LayaRouter::new(config.laya_url.clone()),
    );
    state.api_token = Arc::new(ApiToken::for_tests(TOKEN, Require::Auto, config.port));
    (create_router(state.clone()), state, tmp)
}

async fn call(app: &Router, method: &str, uri: &str, bearer: Option<&str>) -> (StatusCode, Value) {
    let peer: SocketAddr = "127.0.0.1:40000".parse().unwrap();
    let mut b = Request::builder().method(method).uri(uri).header("host", "127.0.0.1:8799");
    if let Some(t) = bearer {
        b = b.header("authorization", format!("Bearer {t}"));
    }
    let mut req = b.body(Body::empty()).unwrap();
    req.extensions_mut().insert(ConnectInfo(peer));
    let res = app.clone().oneshot(req).await.unwrap();
    let status = res.status();
    let bytes = to_bytes(res.into_body(), 1 << 20).await.unwrap();
    (status, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
}

async fn turn_token(state: &AppState, bot: &Kwant) -> String {
    let turn = format!("turn-{}", bot.id);
    let scope = SelfScope {
        kwant_id: bot.id.clone(),
        kwant_name: bot.name.clone(),
        origin: Some(TurnOrigin { direct_kwant_id: Some(bot.id.clone()), ..Default::default() }),
        cancel: Some(tokio_util::sync::CancellationToken::new()),
        turn_id: Some(turn.clone()),
        sandbox_target: Some(bot.id.clone()),
        ..Default::default()
    };
    mcp_runtime::prepare_turn_with_self(state, bot, Some(turn), None, Some(scope)).await.unwrap().1
}

async fn bot(state: &AppState, name: &str) -> Kwant {
    let new = NewKwant {
        name: name.into(),
        title: "Tech Lead".into(),
        persona_prompt: "Works.".into(),
        soul: String::new(),
        avatar_sprite: "ben".into(),
        driver_type: "api".into(),
        preferred_model: "auto".into(),
    };
    state.db.create_kwant(&SpaceId::default_space(), &new).await.unwrap()
}

fn git(dir: &Path, args: &[&str]) -> String {
    let out = std::process::Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["-c", "user.name=Oleks", "-c", "user.email=someone@example.com", "-c", "commit.gpgsign=false"])
        .args(args)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .output()
        .unwrap();
    assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

fn write(dir: &Path, path: &str, text: &str) {
    let p = dir.join(path);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, text).unwrap();
}

/// `tmp/app`, a committed repo whose Cargo.toml links `../engine-core` (which exists) and a git repo.
fn repo(tmp: &Path) -> (std::path::PathBuf, String) {
    let dir = tmp.join("app");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::create_dir_all(tmp.join("engine-core")).unwrap();
    git(&dir, &["init", "-q", "-b", "main"]);
    write(
        &dir,
        "Cargo.toml",
        "[package]\nname = \"app\"\n\n[dependencies]\nserde = \"1\"\nengine-core = { path = \"../engine-core\" }\nindicators = { git = \"https://user:tok@github.com/you/indicators.git\", tag = \"v0.4\" }\n",
    );
    write(&dir, "src/main.rs", "fn main() {}\n");
    write(&dir, "src/auth/login.rs", "pub fn login() {}\n");
    write(&dir, "migrations/001_init.sql", "create table t (id int);\n");
    write(&dir, ".github/workflows/ci.yml", "on: push\n");
    write(&dir, "node_modules/x/package.json", "{\"dependencies\": {\"y\": \"file:../../../elsewhere\"}}\n");
    git(&dir, &["add", "-A", "-f"]);
    git(&dir, &["commit", "-q", "-m", "Start"]);
    let sha = git(&dir, &["rev-parse", "HEAD"]);
    (dir, sha)
}

fn uri(tail: &str) -> String {
    format!("/api/spaces/{}/{tail}", SpaceId::default_space().as_str())
}

fn map_args(edges: Value) -> Value {
    json!({
        "summary": "A small Rust app with sign-in and a database.",
        "parts": [
            {"id": "app", "name": "The app", "does": "Starts everything", "icon": "box", "where": "inside", "rank": 0, "order": 0,
             "paths": ["src/main.rs", "Cargo.toml"]},
            {"id": "signin", "name": "Sign-in", "does": "Checks who you are", "icon": "key", "where": "inside", "rank": 1, "order": 0,
             "paths": ["src/auth/"],
             "flags": [
                {"kind": "money", "why": "Says it takes payments", "source": "risk_rule"},
                {"kind": "live_system", "why": "Talks to the live login service"}
             ]},
            {"id": "data", "name": "Saved data", "does": "Keeps the tables", "icon": "database", "where": "inside", "rank": 1, "order": 1,
             "paths": ["migrations/"]},
            {"id": "ci", "name": "Checks", "does": "Runs the tests on every push", "icon": "check", "where": "inside", "rank": 2, "order": 0,
             "paths": [".github/"]},
            {"id": "github", "name": "GitHub", "where": "outside", "rank": 0, "order": 0}
        ],
        "edges": edges,
        "from": ["folders", "Cargo.toml", "README.md", "../outside.txt"]
    })
}

/// The `dev_card` events of maps sent so far: `(id, status)`.
fn map_cards(rx: &mut Receiver<RuntimeEvent>) -> Vec<(String, String)> {
    let mut out = vec![];
    loop {
        match rx.try_recv() {
            Ok(RuntimeEvent::DevCard { id, kind, status, .. }) if kind == "map" => out.push((id, status)),
            Ok(_) | Err(TryRecvError::Lagged(_)) => {}
            Err(_) => return out,
        }
    }
}

struct World {
    app: Router,
    state: AppState,
    lead: Kwant,
    head: String,
    key: String,
    q: String,
    _tmp: TempDir,
}

impl World {
    /// A space whose team "App" (lead Ada) works in a committed repo that Dev mode watches as `key`.
    async fn new(key: &str) -> World {
        draw::hold_turns_for_tests(true);
        let (app, state, tmp) = setup().await;
        let (dir, head) = repo(tmp.path());
        let lead = bot(&state, "Ada").await;
        let team = NewTeam {
            name: "App".into(),
            description: None,
            icon: None,
            lead_kwant_id: lead.id.clone(),
            member_kwants: vec![lead.id.clone()],
            workspace_path: Some(dir.to_string_lossy().to_string()),
            repo_url: None,
        };
        let team_id = state.db.create_team(&SpaceId::default_space(), &team).await.unwrap().id;
        state.db.add_dev_repo_git(SpaceId::default_space().as_str(), key, Some(&team_id), key, None, "main", &dir.to_string_lossy(), "team").await.unwrap();
        let q = format!("?repo={}", key.replace('/', "%2F"));
        World { app, state, lead, head, key: key.into(), q, _tmp: tmp }
    }

    async fn get(&self) -> Value {
        let (status, body) = call(&self.app, "GET", &uri(&format!("dev/map{}", self.q)), None).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        body
    }

    async fn press(&self) -> (StatusCode, Value) {
        call(&self.app, "POST", &uri(&format!("dev/map/draw{}", self.q)), None).await
    }

    /// The chat of the drawing that runs now.
    fn thread(&self) -> String {
        draw::drawing_thread(SpaceId::default_space().as_str(), &self.key).expect("a drawing is open")
    }
}

#[tokio::test]
async fn get_is_null_until_a_drawing_saves_and_draw_runs_once_at_a_time() {
    let w = World::new("you/app").await;
    let (app, state, lead, head, q) = (&w.app, &w.state, &w.lead, &w.head, &w.q);
    let space = SpaceId::default_space();
    let mut rx = state.event_sender.subscribe();

    // Nothing drawn yet
    assert_eq!(w.get().await, json!({"map": null}));
    // No ?repo=: the space's only repo (the Map tab sends none with one repo)
    assert_eq!(call(app, "GET", &uri("dev/map"), None).await, (StatusCode::OK, json!({"map": null})));
    assert_eq!(call(app, "GET", &uri("dev/map?repo=nobody%2Fnothing"), None).await.0, StatusCode::NOT_FOUND);
    // The person's routes: a bot's turn token gets neither
    let bearer = turn_token(state, lead).await;
    assert_eq!(call(app, "GET", &uri(&format!("dev/map{q}")), Some(&bearer)).await.0, StatusCode::FORBIDDEN);
    assert_eq!(call(app, "POST", &uri(&format!("dev/map/draw{q}")), Some(&bearer)).await.0, StatusCode::FORBIDDEN);
    assert_eq!(state.db.project_map(space.as_str(), &w.key).await.unwrap(), None, "a bot's press changed nothing");

    // The first press: 202 with a placeholder map that is drawing; GET shows the same
    let (status, first) = w.press().await;
    assert_eq!(status, StatusCode::ACCEPTED, "{first}");
    let map = &first["map"];
    let stale = map["stale"].clone();
    assert_eq!((stale["kind"].clone(), stale["by_bot_id"].clone()), (json!("drawing"), json!(lead.id)));
    assert!(chrono::DateTime::parse_from_rfc3339(stale["since"].as_str().unwrap()).is_ok(), "{stale}");
    assert_eq!(map["drawn"], Value::Null, "drawn is only a finished drawing");
    assert_eq!((map["parts"].clone(), map["edges"].clone(), map["summary"].clone()), (json!([]), json!([]), json!("")));
    assert_eq!(map["deps"], json!({"registries": [], "links": [], "inside_links": []}));
    assert_eq!((map["version"].clone(), map["project"]["id"].clone(), map["project"]["branch"].clone()), (json!(1), json!("you/app"), json!("main")));
    assert_eq!((map["updates"].clone(), map["work"].clone()), (json!([]), json!([])));
    assert_eq!(first.as_object().unwrap().len(), 1, "POST answers {{map}} like GET");
    assert_eq!(w.get().await, first);
    // A second press: 200, the same body, nothing else happens
    let thread = w.thread();
    assert_eq!(w.press().await, (StatusCode::OK, first.clone()));
    assert_eq!(w.thread(), thread, "no second drawing");
    let session = draw::peek(&thread).unwrap();
    assert_eq!((session.kwant_id.as_str(), session.reason.as_str()), (lead.id.as_str(), "first"));

    // A refused map: one line, the placeholder stays
    let bad = map_args(json!([{"from": "app", "to": "ghost", "kind": "calls"}]));
    let (line, is_error) = draw::call(state, &thread, draw::SAVE_TOOL, &bad).await;
    assert!(is_error);
    assert_eq!(line, "The arrow from \"app\" to \"ghost\" names \"ghost\", which isn't a part on the map.");
    assert_eq!(w.get().await, first);
    // Another tool in a drawing turn is refused
    assert_eq!(draw::call(state, &thread, "memory_add", &json!({})).await, (draw::REFUSED_TEXT.to_string(), true));
    assert_eq!(map_cards(&mut rx), vec![], "no event until the drawing ends");

    // A good map: stored with kwant's flags and the repo's deps; stale clears; the tab hears "ready"
    let good = map_args(json!([
        {"from": "app", "to": "signin", "label": "checks", "kind": "calls"},
        {"from": "app", "to": "data", "kind": "feeds"},
        {"from": "ci", "to": "github", "kind": "deploys"}
    ]));
    let (line, is_error) = draw::call(state, &thread, draw::SAVE_TOOL, &good).await;
    assert!(!is_error, "{line}");
    assert_eq!(line, "Saved the map: 4 parts inside, 1 outside, 3 arrows, 2 links to other folders or repos.");
    assert_eq!(map_cards(&mut rx), vec![("map:you/app".to_string(), "ready".to_string())]);
    assert!(draw::call(state, &thread, draw::SAVE_TOOL, &good).await.1, "one save per drawing");
    draw::after_turn(state, &thread, None).await;
    assert_eq!(map_cards(&mut rx), vec![], "a saved drawing's end sends nothing more");

    let body = w.get().await;
    let map = &body["map"];
    assert_eq!(map["stale"], Value::Null);
    assert_eq!(map["version"], json!(1));
    assert_eq!(map["project"]["id"], json!("you/app"));
    assert_eq!(map["project"]["branch"], json!("main"));
    assert_eq!(map["project"]["folders"][0]["id"], json!("main"));
    assert_eq!(map["drawn"]["sha"], json!(head));
    assert_eq!(map["drawn"]["by_bot_id"], json!(lead.id));
    assert_eq!(map["drawn"]["reason"], json!("first"));
    assert_eq!(map["drawn"]["from"], json!(["folders", "Cargo.toml", "README.md"]), "a path outside the repo isn't kept");
    assert_eq!((map["updates"].clone(), map["work"].clone()), (json!([]), json!([])));
    let flags = |id: &str| map["parts"].as_array().unwrap().iter().find(|p| p["id"] == id).unwrap()["flags"].clone();
    // The bot's risk_rule money flag is dropped; kwant's own sign-in flag comes first, the bot's own read stays
    assert_eq!(
        flags("signin"),
        json!([
            {"kind": "secrets", "why": "Has sign-in files", "source": "risk_rule"},
            {"kind": "live_system", "why": "Talks to the live login service", "source": "bot_read"}
        ])
    );
    assert_eq!(flags("data"), json!([{"kind": "customer_data", "why": "Has database migrations", "source": "risk_rule"}]));
    assert_eq!(flags("ci"), json!([{"kind": "production", "why": "Has deploy or CI files", "source": "prod_floor"}]));
    assert_eq!(flags("app"), json!([]));
    assert_eq!(flags("github"), json!([]));

    let deps = &map["deps"];
    assert_eq!(deps["registries"], json!([{"ecosystem": "cargo", "label": "Rust crates", "count": 1, "registry": "crates.io", "manifests": ["Cargo.toml"]}]));
    let links = deps["links"].as_array().unwrap();
    assert_eq!(links.len(), 2, "node_modules is never read: {links:?}");
    assert_eq!(links[0]["id"], json!("engine-core"));
    assert_eq!(links[0]["kind"], json!("local_folder"));
    assert_eq!(links[0]["where"]["exists"], json!(true));
    assert_eq!(links[0]["declared_in"], json!([{"file": "Cargo.toml", "line": 6, "text": "engine-core = { path = \"../engine-core\" }"}]));
    assert_eq!(links[0]["used_by"], json!(["app"]));
    assert_eq!((links[0]["linked"].clone(), links[0]["can_add"].clone(), links[0]["why_not"].clone()), (json!(false), json!(false), json!("Adding it to this project comes in a later version.")));
    assert_eq!(links[1]["kind"], json!("git_repo"));
    assert_eq!(links[1]["where"], json!({"url": "github.com/you/indicators", "ref": "v0.4", "copy_here": false}));
    assert!(!links[1]["declared_in"][0]["text"].as_str().unwrap().contains("tok@"), "no password in a stored line");
    assert!(links.iter().all(|l| l.get("peek").is_none()));

    // A redraw: 202, the stored map with only stale set to drawing (drawn unchanged)
    let saved = body["map"].clone();
    let (status, redraw) = w.press().await;
    assert_eq!(status, StatusCode::ACCEPTED, "{redraw}");
    let stale = redraw["map"]["stale"].clone();
    assert_eq!((stale["kind"].clone(), stale["by_bot_id"].clone()), (json!("drawing"), json!(lead.id)));
    let mut same = redraw["map"].clone();
    same["stale"] = Value::Null;
    assert_eq!(same, saved, "a redraw changes nothing but stale");
    let thread2 = w.thread();
    assert_ne!(thread2, thread);
    assert_eq!(draw::peek(&thread2).unwrap().reason, "by_hand");
    assert_eq!(w.press().await, (StatusCode::OK, redraw.clone()), "the second press of a redraw does nothing");

    // The turn ends without a save: the old map stays, stale says why, the tab hears "failed"
    draw::after_turn(state, &thread2, None).await;
    let body = w.get().await;
    assert_eq!(body["map"]["stale"], json!({"kind": "draw_failed", "why": "The bot ended without saving a map."}));
    let mut same = body["map"].clone();
    same["stale"] = Value::Null;
    assert_eq!(same, saved, "the old map is kept");
    assert_eq!(map_cards(&mut rx), vec![("map:you/app".to_string(), "failed".to_string())]);
    // The ended drawing's tool does nothing now
    assert!(draw::call(state, &thread2, draw::SAVE_TOOL, &good).await.1);
    // And Draw can be pressed again
    assert_eq!(w.press().await.0, StatusCode::ACCEPTED);
}

#[tokio::test]
async fn a_first_drawing_that_ends_without_a_save_leaves_the_placeholder_failed() {
    let w = World::new("you/first").await;
    let mut rx = w.state.event_sender.subscribe();
    let (status, first) = w.press().await;
    assert_eq!(status, StatusCode::ACCEPTED, "{first}");
    let thread = w.thread();
    draw::after_turn(&w.state, &thread, Some("the drawing took longer than 15 minutes".into())).await;

    let body = w.get().await;
    let map = &body["map"];
    assert_eq!(map["stale"], json!({"kind": "draw_failed", "why": "The drawing took longer than 15 minutes."}));
    assert_eq!((map["drawn"].clone(), map["parts"].clone(), map["edges"].clone()), (Value::Null, json!([]), json!([])), "parts stay as they were");
    assert_eq!(map_cards(&mut rx), vec![("map:you/first".to_string(), "failed".to_string())]);
    // A second end of the same drawing changes nothing and sends nothing
    draw::after_turn(&w.state, &thread, None).await;
    assert_eq!(map_cards(&mut rx), vec![]);

    // The next press is still the first drawing
    let (status, again) = w.press().await;
    assert_eq!(status, StatusCode::ACCEPTED, "{again}");
    assert_eq!(again["map"]["stale"]["kind"], json!("drawing"));
    assert_eq!(again["map"]["drawn"], Value::Null);
    assert_eq!(draw::peek(&w.thread()).unwrap().reason, "first");
}

#[tokio::test]
async fn no_repo_named_and_none_watched_is_409_no_repo() {
    let (app, _state, _tmp) = setup().await;
    for (method, tail) in [("GET", "dev/map"), ("POST", "dev/map/draw")] {
        let (status, body) = call(&app, method, &uri(tail), None).await;
        assert_eq!(status, StatusCode::CONFLICT, "{method} {tail}: {body}");
        assert_eq!(body["code"], json!("no_repo"), "{method} {tail}: {body}");
    }
}
