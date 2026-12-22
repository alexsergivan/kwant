//! project-map-server over HTTP and through its tool: `GET …/dev/map` is `null` until a drawing
//! saves; Draw marks the map `drawing` and a second press does nothing; `project_map_save`
//! refuses a bad map with one line, stores a good one with kwant's own flags (a bot's
//! `risk_rule` flag is dropped) and the repo's deps read from its manifests at HEAD; a drawing
//! that ends without a save keeps the old map and says why. Both routes are the person's.
//! With no `?repo=` the routes use the space's repo, and say `no_repo` when it watches none.
//!
//! project-map-copy-refresh: the person's Redraw fetches each repo copy again before the turn;
//! one that fails keeps the old copy byte for byte and says so; local folders are never touched.
//!
//! rekey-copies-match-by-link: after a project is re-keyed, its repo copy (folder named for the
//! old key) is still its link's copy: the map shows it linked, Add makes no second copy, and
//! Redraw refreshes it in its own folder; a link whose ref or address changed still doesn't match.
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
        dev::map::{deps, draw, linked},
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
    call_with(app, method, uri, bearer, None).await
}

async fn call_with(app: &Router, method: &str, uri: &str, bearer: Option<&str>, json: Option<Value>) -> (StatusCode, Value) {
    let peer: SocketAddr = "127.0.0.1:40000".parse().unwrap();
    let mut b = Request::builder().method(method).uri(uri).header("host", "127.0.0.1:8799");
    if let Some(t) = bearer {
        b = b.header("authorization", format!("Bearer {t}"));
    }
    let body = match json {
        Some(v) => {
            b = b.header("content-type", "application/json");
            Body::from(v.to_string())
        }
        None => Body::empty(),
    };
    let mut req = b.body(body).unwrap();
    req.extensions_mut().insert(ConnectInfo(peer));
    let res = app.clone().oneshot(req).await.unwrap();
    let status = res.status();
    let bytes = to_bytes(res.into_body(), 1 << 20).await.unwrap();
    (status, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
}

async fn turn_token(state: &AppState, bot: &Kwant) -> String {
    turn_token_in(state, bot, None).await
}

async fn turn_token_in(state: &AppState, bot: &Kwant, cwd: Option<std::path::PathBuf>) -> String {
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
    mcp_runtime::prepare_turn_with_self(state, bot, Some(turn), cwd, Some(scope)).await.unwrap().1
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
    /// The repo's folder, `tmp/app`.
    dir: std::path::PathBuf,
    team_id: String,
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
        World { app, state, lead, head, key: key.into(), q, dir, team_id, _tmp: tmp }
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
    // project-map-linked: ../engine-core passes the folder checks, so Add is offered
    assert_eq!((links[0]["linked"].clone(), links[0]["can_add"].clone(), links[0]["why_not"].clone()), (json!(false), json!(true), Value::Null));
    // project-map-clone: a public repo's address kwant would copy, so Add is offered too
    assert_eq!((links[1]["linked"].clone(), links[1]["can_add"].clone(), links[1]["why_not"].clone()), (json!(false), json!(true), Value::Null));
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

// project-map-linked (B2a) ------------------------------------------------------------------------

/// Draws and saves the map of [`map_args`], whose Cargo.toml links `../engine-core`.
async fn drawn(w: &World) {
    let (status, body) = w.press().await;
    assert_eq!(status, StatusCode::ACCEPTED, "{body}");
    let thread = w.thread();
    let good = map_args(json!([{"from": "app", "to": "signin", "kind": "calls"}]));
    let (line, is_error) = draw::call(&w.state, &thread, draw::SAVE_TOOL, &good).await;
    assert!(!is_error, "{line}");
    draw::after_turn(&w.state, &thread, None).await;
}

impl World {
    async fn add(&self, body: Value, bearer: Option<&str>) -> (StatusCode, Value) {
        call_with(&self.app, "POST", &uri(&format!("dev/map/linked{}", self.q)), bearer, Some(body)).await
    }

    async fn remove(&self, id: &str, bearer: Option<&str>) -> (StatusCode, Value) {
        call(&self.app, "DELETE", &uri(&format!("dev/map/linked/{id}{}", self.q)), bearer).await
    }

    fn tmp(&self) -> std::path::PathBuf {
        self.dir.parent().unwrap().canonicalize().unwrap()
    }

    async fn turn_dirs(&self) -> Vec<std::path::PathBuf> {
        linked::turn_dirs(&self.state, &SpaceId::default_space(), &self.team_id).await
    }
}

fn folder<'a>(map: &'a Value, id: &str) -> Option<&'a Value> {
    map["project"]["folders"].as_array().unwrap().iter().find(|f| f["id"] == id)
}

fn part<'a>(map: &'a Value, id: &str) -> Option<&'a Value> {
    map["parts"].as_array().unwrap().iter().find(|p| p["id"] == id)
}

#[tokio::test]
async fn a_linked_folder_is_added_by_the_person_drawn_on_the_map_read_by_turns_and_removed() {
    let w = World::new("you/linked").await;
    let space = SpaceId::default_space();
    w.state.db.set_dev_mode(space.as_str(), true, None, None).await.unwrap();
    drawn(&w).await;
    let engine = w.tmp().join("engine-core");
    let link = &w.get().await["map"]["deps"]["links"][0];
    assert_eq!((link["id"].clone(), link["can_add"].clone()), (json!("engine-core"), json!(true)));

    // A bot's turn token can't add (or remove) a folder
    let bearer = turn_token(&w.state, &w.lead).await;
    assert_eq!(w.add(json!({"link_id": "engine-core"}), Some(&bearer)).await.0, StatusCode::FORBIDDEN);
    assert_eq!(w.remove("engine-core", Some(&bearer)).await.0, StatusCode::FORBIDDEN);
    assert!(w.state.db.linked_folders(space.as_str(), &w.key).await.unwrap().is_empty(), "a bot's press changed nothing");
    assert!(w.turn_dirs().await.is_empty());

    // The person's Add: 200 {map} with the folder linked
    let (status, body) = w.add(json!({"link_id": "engine-core"}), None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let map = &body["map"];
    let f = folder(map, "engine-core").expect("a linked row");
    assert_eq!((f["kind"].clone(), f["name"].clone(), f["exists"].clone(), f["added_by"].clone()), (json!("linked"), json!("engine-core"), json!(true), json!("person")));
    assert!(f.get("missing_why").is_none(), "{f}");
    assert_eq!(folder(map, "main").unwrap()["kind"], json!("main"));
    let link = &map["deps"]["links"][0];
    assert_eq!((link["linked"].clone(), link["can_add"].clone(), link["why_not"].clone()), (json!(true), json!(true), Value::Null));
    assert_eq!(w.get().await, body, "GET shows the same");
    let rows = w.state.db.linked_folders(space.as_str(), &w.key).await.unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!((rows[0].id.as_str(), rows[0].path.as_str(), rows[0].added_by.as_str()), ("engine-core", engine.to_str().unwrap(), "person"));
    // Twice: refused with one line, nothing added
    let (status, again) = w.add(json!({"path": engine.display().to_string()}), None).await;
    assert_eq!((status, again["code"].clone(), again["error"].clone()), (StatusCode::UNPROCESSABLE_ENTITY, json!("cant_add"), json!(linked::LINKED_ALREADY)));
    assert_eq!(w.state.db.linked_folders(space.as_str(), &w.key).await.unwrap().len(), 1);

    // The team's turns get it; the next drawing reads it and may put parts in it
    assert_eq!(w.turn_dirs().await, vec![engine.clone()]);
    write(&engine, "src/lib.rs", "pub fn core() {}\n");
    let (status, _) = w.press().await;
    assert_eq!(status, StatusCode::ACCEPTED);
    let thread = w.thread();
    assert_eq!(draw::peek(&thread).unwrap().linked, vec![("engine-core".to_string(), engine.clone())]);
    let mut args = map_args(json!([{"from": "app", "to": "core", "kind": "calls"}]));
    let parts = args["parts"].as_array_mut().unwrap();
    parts.push(json!({"id": "core", "name": "Engine core", "does": "Does the sums", "icon": "cpu", "where": "inside", "folder_id": "engine-core", "rank": 0, "order": 0, "paths": ["src/"]}));
    let mut ghost = args.clone();
    ghost["parts"][5]["folder_id"] = json!("ghost");
    let (line, is_error) = draw::call(&w.state, &thread, draw::SAVE_TOOL, &ghost).await;
    assert!(is_error && line.contains("isn't one of this project's folders (main, engine-core)"), "{line}");
    let (line, is_error) = draw::call(&w.state, &thread, draw::SAVE_TOOL, &args).await;
    assert!(!is_error, "{line}");
    draw::after_turn(&w.state, &thread, None).await;
    let map = w.get().await["map"].clone();
    assert_eq!(part(&map, "core").unwrap()["folder_id"], json!("engine-core"));
    assert_eq!(part(&map, "app").unwrap()["folder_id"], json!("main"));
    assert!(part(&map, "core").unwrap().get("folder_missing").is_none());
    assert_eq!(map["deps"]["links"][0]["used_by"], json!(["app"]), "the repo's manifests are its own folder's");

    // Deleted on disk: shown as missing, its parts say so, turns stop getting it
    std::fs::remove_dir_all(&engine).unwrap();
    let map = w.get().await["map"].clone();
    let f = folder(&map, "engine-core").unwrap();
    assert_eq!(f["exists"], json!(false));
    assert_eq!(f["missing_why"], json!(linked::missing_line(f["path"].as_str().unwrap())));
    assert!(f["missing_why"].as_str().unwrap().ends_with("which isn't there any more. Bots stopped working in it."));
    assert_eq!(part(&map, "core").unwrap()["folder_missing"], json!(true));
    assert!(w.turn_dirs().await.is_empty());

    // Remove: its row and its parts go (with their arrows); the turns' list no longer has it
    std::fs::create_dir_all(&engine).unwrap();
    assert_eq!(w.turn_dirs().await, vec![engine.clone()], "back where it was");
    let (status, body) = w.remove("engine-core", None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let map = &body["map"];
    assert!(folder(map, "engine-core").is_none());
    assert!(part(map, "core").is_none());
    assert!(map["edges"].as_array().unwrap().iter().all(|e| e["to"] != "core"), "{}", map["edges"]);
    assert_eq!(map["deps"]["links"][0]["linked"], json!(false));
    assert!(w.turn_dirs().await.is_empty());
    assert_eq!(w.remove("engine-core", None).await.0, StatusCode::NOT_FOUND);

    // Dev mode off: turns get none even when linked
    assert_eq!(w.add(json!({"link_id": "engine-core"}), None).await.0, StatusCode::OK);
    assert_eq!(w.turn_dirs().await, vec![engine.clone()]);
    w.state.db.set_dev_mode(space.as_str(), false, None, None).await.unwrap();
    assert!(w.turn_dirs().await.is_empty());
}

#[tokio::test]
async fn each_folder_the_checks_refuse_gets_one_line() {
    let w = World::new("you/refusals").await;
    let tmp = w.tmp();
    std::fs::write(tmp.join("notes.txt"), "").unwrap();
    std::fs::create_dir_all(tmp.join("other")).unwrap();
    // Another space's team folder
    let other = w
        .state
        .db
        .create_space(&kwnt::db::spaces::NewSpace { name: "Work".into(), icon: "briefcase".into(), color: None, this_machine_enabled: false })
        .await
        .unwrap();
    let work = SpaceId::new(&other.id);
    let ops_lead = NewKwant {
        name: "Opsie".into(),
        title: "Ops Lead".into(),
        persona_prompt: "Works.".into(),
        soul: String::new(),
        avatar_sprite: "ben".into(),
        driver_type: "api".into(),
        preferred_model: "auto".into(),
    };
    // A team's lead must be a bot of its own space.
    let ops_lead = w.state.db.create_kwant(&work, &ops_lead).await.unwrap();
    let ops = NewTeam {
        name: "Ops".into(),
        description: None,
        icon: None,
        lead_kwant_id: ops_lead.id.clone(),
        member_kwants: vec![],
        workspace_path: Some(tmp.join("other").to_string_lossy().to_string()),
        repo_url: None,
    };
    w.state.db.create_team(&work, &ops).await.unwrap();

    let refused = |path: String| {
        let w = &w;
        async move {
            let (status, body) = w.add(json!({"path": path}), None).await;
            assert_eq!((status, body["code"].clone()), (StatusCode::UNPROCESSABLE_ENTITY, json!("cant_add")), "{path}: {body}");
            body["error"].as_str().unwrap().to_string()
        }
    };
    let at = |rel: &str| tmp.join(rel).display().to_string();
    assert_eq!(refused(at("nothing-here")).await, linked::MISSING);
    assert_eq!(refused(at("notes.txt")).await, linked::NOT_A_FOLDER);
    assert_eq!(refused(at("app/src")).await, linked::IN_MAIN);
    assert_eq!(refused(at("app")).await, linked::IS_MAIN);
    assert_eq!(refused("engine-core".into()).await, linked::NOT_FULL_PATH);
    assert_eq!(refused("/".into()).await, linked::TOP_FOLDER);
    if let Some(home) = dirs::home_dir().filter(|h| h.is_dir()) {
        assert_eq!(refused(home.display().to_string()).await, linked::TOP_FOLDER);
        assert_eq!(refused("~".into()).await, linked::TOP_FOLDER);
    }
    // Outside the folder bounds the host allows for Dev projects
    assert_eq!(refused(at("data")).await, linked::KWANT_DATA);
    assert_eq!(refused(at("other")).await, "That folder overlaps team Ops in the space \"Work\"; spaces never share a folder.");
    #[cfg(unix)]
    {
        std::fs::create_dir_all(tmp.join("side")).unwrap();
        std::os::unix::fs::symlink(tmp.join("other"), tmp.join("side/escape")).unwrap();
        assert_eq!(refused(at("side/escape")).await, linked::SHORTCUT);
    }
    // Neither which folder, nor a link the map doesn't have
    assert_eq!(w.add(json!({}), None).await.0, StatusCode::BAD_REQUEST);
    assert_eq!(w.add(json!({"link_id": "ghost"}), None).await.0, StatusCode::NOT_FOUND);
    assert!(w.state.db.linked_folders(SpaceId::default_space().as_str(), &w.key).await.unwrap().is_empty(), "nothing was linked");
    // And the map's own link says why too, when it can't be added
    std::fs::remove_dir_all(tmp.join("engine-core")).unwrap();
    drawn(&w).await;
    let link = &w.get().await["map"]["deps"]["links"][0];
    assert_eq!((link["can_add"].clone(), link["why_not"].clone()), (json!(false), json!(linked::MISSING)));
}

// project-map-linked-deps -----------------------------------------------------------------------

fn link_opt<'a>(map: &'a Value, id: &str) -> Option<&'a Value> {
    map["deps"]["links"].as_array().unwrap().iter().find(|l| l["id"] == id)
}

#[tokio::test]
async fn a_linked_folders_own_manifests_reach_the_map_and_only_its_parts_use_them() {
    let w = World::new("you/linked-deps").await;
    drawn(&w).await;
    let tmp = w.tmp();
    // engine-core: a plain folder (no git), read on disk
    let engine = tmp.join("engine-core");
    write(
        &engine,
        "Cargo.toml",
        "[package]\nname = \"engine-core\"\n\n[dependencies]\nsqlx = \"0.7\"\npayments-sdk = { git = \"https://u:tok@github.com/you/payments-sdk\", tag = \"v1\" }\napp = { path = \"../app\" }\n",
    );
    write(&engine, "src/stripe/payment.rs", "pub fn pay() {}\n");
    write(&engine, "node_modules/x/package.json", "{\"dependencies\": {\"evil\": \"file:../../../evil\"}}\n");
    // web-ui: a git repo with more manifests than a map reads
    let web = tmp.join("web-ui");
    write(&web, "package.json", "{\n  \"dependencies\": {\n    \"react\": \"^18\",\n    \"charts\": \"github:you/charts#v2\"\n  }\n}\n");
    for i in 0..deps::MAX_MANIFESTS {
        write(&web, &format!("pkgs/p{i:03}/package.json"), &format!("{{\"dependencies\": {{\"left-{i}\": \"1\"}}}}\n"));
    }
    git(&web, &["init", "-q", "-b", "main"]);
    git(&web, &["add", "-A"]);
    git(&web, &["commit", "-q", "-m", "Start"]);
    for f in [&engine, &web] {
        let (status, body) = w.add(json!({"path": f.display().to_string()}), None).await;
        assert_eq!(status, StatusCode::OK, "{body}");
    }

    // A drawing with a part in each linked folder
    assert_eq!(w.press().await.0, StatusCode::ACCEPTED);
    let thread = w.thread();
    let mut args = map_args(json!([{"from": "app", "to": "core", "kind": "calls"}]));
    let parts = args["parts"].as_array_mut().unwrap();
    parts.push(json!({"id": "core", "name": "Engine core", "does": "Takes payments", "icon": "cpu", "where": "inside", "folder_id": "engine-core", "rank": 0, "order": 0, "paths": ["Cargo.toml", "src/"]}));
    parts.push(json!({"id": "ui", "name": "Screens", "does": "Shows charts", "icon": "layout", "where": "inside", "folder_id": "web-ui", "rank": 0, "order": 0, "paths": ["package.json"]}));
    let (line, is_error) = draw::call(&w.state, &thread, draw::SAVE_TOOL, &args).await;
    assert!(!is_error, "{line}");
    draw::after_turn(&w.state, &thread, None).await;
    let map = w.get().await["map"].clone();

    // engine-core's own git dep: its folder on the line, its part uses it, no password kept
    let pay = link_opt(&map, "payments-sdk").expect("engine-core's dep is on the map");
    assert_eq!(pay["kind"], json!("git_repo"));
    assert_eq!(pay["where"], json!({"url": "github.com/you/payments-sdk", "ref": "v1", "copy_here": false}));
    assert_eq!(
        pay["declared_in"],
        json!([{"file": "Cargo.toml", "line": 6, "text": "payments-sdk = { git = \"https://github.com/you/payments-sdk\", tag = \"v1\" }", "folder_id": "engine-core"}])
    );
    assert_eq!(pay["used_by"], json!(["core"]));
    // web-ui's, read from its git
    let charts = link_opt(&map, "charts").expect("web-ui's dep is on the map");
    assert_eq!((charts["declared_in"][0]["folder_id"].clone(), charts["used_by"].clone()), (json!("web-ui"), json!(["ui"])));
    // The repo's own link stays its own folder's; engine-core's path back into the repo is an arrow
    assert_eq!(link_opt(&map, "engine-core").unwrap()["used_by"], json!(["app"]));
    assert!(link_opt(&map, "app").is_none() && link_opt(&map, "evil").is_none(), "{}", map["deps"]["links"]);
    assert!(map["deps"]["inside_links"].as_array().unwrap().iter().any(|i| i["folder_id"] == "engine-core" && i["note"] == deps::INTO_MAIN));
    // kwant's own flags reach a linked folder's part, from that folder's files
    let core = part(&map, "core").unwrap();
    assert!(core["flags"].as_array().unwrap().iter().any(|f| f["kind"] == "money" && f["source"] == "risk_rule"), "{core}");
    // Caps: all folders together read at most MAX_MANIFESTS manifests (the repo's own first)
    let regs = map["deps"]["registries"].as_array().unwrap();
    let read: usize = regs.iter().map(|r| r["manifests"].as_array().unwrap().len() + r.get("in_linked").and_then(Value::as_array).map_or(0, Vec::len)).sum();
    assert_eq!(read, deps::MAX_MANIFESTS, "{regs:?}");
    let cargo = regs.iter().find(|r| r["ecosystem"] == "cargo").unwrap();
    assert_eq!((cargo["count"].clone(), cargo["manifests"].clone()), (json!(2), json!(["Cargo.toml"])), "serde and sqlx");
    assert_eq!(cargo["in_linked"], json!([{"folder_id": "engine-core", "file": "Cargo.toml"}]));

    // A linked folder that is gone adds nothing, and the repo's link to it says why
    std::fs::remove_dir_all(&engine).unwrap();
    assert_eq!(w.press().await.0, StatusCode::ACCEPTED);
    let thread = w.thread();
    let (line, is_error) = draw::call(&w.state, &thread, draw::SAVE_TOOL, &map_args(json!([]))).await;
    assert!(!is_error, "{line}");
    draw::after_turn(&w.state, &thread, None).await;
    let map = w.get().await["map"].clone();
    assert!(link_opt(&map, "payments-sdk").is_none(), "{}", map["deps"]["links"]);
    assert!(link_opt(&map, "charts").is_some(), "web-ui is still there");
    let ec = link_opt(&map, "engine-core").unwrap();
    assert_eq!((ec["can_add"].clone(), ec["why_not"].clone()), (json!(false), json!(linked::MISSING)));
}

// map-linked-read-partly ------------------------------------------------------------------------

/// Presses Draw and saves `args`: the save's reply.
async fn saved(w: &World, args: &Value) -> String {
    let (status, body) = w.press().await;
    assert_eq!(status, StatusCode::ACCEPTED, "{body}");
    let thread = w.thread();
    let (line, is_error) = draw::call(&w.state, &thread, draw::SAVE_TOOL, args).await;
    assert!(!is_error, "{line}");
    draw::after_turn(&w.state, &thread, None).await;
    line
}

#[tokio::test]
async fn a_linked_folder_read_only_partly_is_named_on_the_map_and_in_the_reply() {
    let w = World::new("you/linked-partly").await;
    drawn(&w).await;
    let tmp = w.tmp();
    // engine-core: a plain folder; web-ui: a small git repo
    let engine = tmp.join("engine-core");
    write(&engine, "Cargo.toml", "[package]\nname = \"engine-core\"\n");
    write(&engine, "src/lib.rs", "pub fn core() {}\n");
    let web = tmp.join("web-ui");
    write(&web, "package.json", "{\"dependencies\": {\"react\": \"^18\"}}\n");
    git(&web, &["init", "-q", "-b", "main"]);
    git(&web, &["add", "-A"]);
    git(&web, &["commit", "-q", "-m", "Start"]);
    for f in [&engine, &web] {
        let (status, body) = w.add(json!({"path": f.display().to_string()}), None).await;
        assert_eq!(status, StatusCode::OK, "{body}");
    }
    let args = map_args(json!([]));

    // Both read in full: the map lists none, and the reply is its one line
    let line = saved(&w, &args).await;
    assert!(line.starts_with("Saved the map: ") && !line.contains('\n'), "{line}");
    assert_eq!(w.get().await["map"]["read_partly"], json!([]));

    // engine-core's listing runs out of time (as a huge folder's does after 5 seconds)
    draw::stop_walk_for_test(&engine);
    let line = saved(&w, &args).await;
    let map = w.get().await["map"].clone();
    assert_eq!(map["read_partly"], json!([{"folder_id": "engine-core", "limits": ["time"]}]), "web-ui was read in full");
    let (first, rest) = line.split_once('\n').unwrap_or_else(|| panic!("no line names engine-core: {line}"));
    assert!(first.starts_with("Saved the map: "), "{line}");
    assert_eq!(
        rest,
        "engine-core is large, so kwant read only part of it (it stops listing after 5 seconds); some of its files and links may be missing."
    );
}

#[tokio::test]
async fn a_linked_repo_git_cant_list_is_named_on_the_map_and_in_the_reply() {
    let w = World::new("you/linked-unlisted").await;
    drawn(&w).await;
    let tmp = w.tmp();
    // new-app: a repo with no commits yet; web-ui: a small git repo
    let fresh = tmp.join("new-app");
    std::fs::create_dir_all(&fresh).unwrap();
    git(&fresh, &["init", "-q", "-b", "main"]);
    let web = tmp.join("web-ui");
    write(&web, "package.json", "{\"dependencies\": {\"react\": \"^18\"}}\n");
    git(&web, &["init", "-q", "-b", "main"]);
    git(&web, &["add", "-A"]);
    git(&web, &["commit", "-q", "-m", "Start"]);
    for f in [&fresh, &web] {
        let (status, body) = w.add(json!({"path": f.display().to_string()}), None).await;
        assert_eq!(status, StatusCode::OK, "{body}");
    }
    let args = map_args(json!([]));

    // A repo with no commits is really empty: nothing to say
    let line = saved(&w, &args).await;
    assert!(line.starts_with("Saved the map: ") && !line.contains('\n'), "{line}");
    assert_eq!(w.get().await["map"]["read_partly"], json!([]));

    // web-ui's commit is still there but its tree isn't, so git finds HEAD and can't list the files
    let tree = git(&web, &["rev-parse", "HEAD^{tree}"]);
    std::fs::remove_file(web.join(".git/objects").join(&tree[..2]).join(&tree[2..])).unwrap();
    let line = saved(&w, &args).await;
    let map = w.get().await["map"].clone();
    assert_eq!(map["read_partly"], json!([{"folder_id": "web-ui", "limits": ["tree"]}]), "new-app stays quiet");
    let (first, rest) = line.split_once('\n').unwrap_or_else(|| panic!("no line names web-ui: {line}"));
    assert!(first.starts_with("Saved the map: "), "{line}");
    assert_eq!(rest, "web-ui: git couldn't list its files, so kwant read none of it; its files and links are missing from the map.");
}

/// What kwnt answers claude's permission prompt for `tool` in a turn whose linked folders are
/// `linked`: `(allowed, message)`.
async fn ask(w: &World, linked_dirs: Vec<std::path::PathBuf>, tool: &str, input: Value) -> (bool, String) {
    let token = turn_token_in(&w.state, &w.lead, Some(w.dir.clone())).await;
    w.state.mcp_sessions.lock().await.get_mut(&token).unwrap().linked = linked_dirs;
    let rpc = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": "approve",
        "arguments": {"tool_name": tool, "input": input, "tool_use_id": "tu_1"}}});
    let answer = tokio::time::timeout(
        std::time::Duration::from_secs(10),
        call_with(&w.app, "POST", &format!("/api/mcp/permission/{token}"), None, Some(rpc)),
    )
    .await
    .expect("answered without a card");
    mcp_runtime::finish_turn(&w.state, &token).await;
    assert_eq!(answer.0, StatusCode::OK, "{}", answer.1);
    let text: Value = serde_json::from_str(answer.1["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
    (text["behavior"] == "allow", text["message"].as_str().unwrap_or_default().to_string())
}

#[tokio::test]
async fn a_bot_reads_a_linked_folder_but_never_writes_there() {
    let w = World::new("you/readonly").await;
    let engine = w.tmp().join("engine-core");
    write(&engine, "src/lib.rs", "pub fn core() {}\n");
    let file = engine.join("src/lib.rs").display().to_string();
    let linked_dirs = vec![engine.clone()];

    assert!(ask(&w, linked_dirs.clone(), "Read", json!({"file_path": file})).await.0, "reading runs");
    for (tool, input) in [
        ("Write", json!({"file_path": file, "content": "x"})),
        ("Edit", json!({"file_path": file, "old_string": "core", "new_string": "x"})),
        ("Bash", json!({"command": format!("rm -rf {}", engine.display())})),
    ] {
        assert_eq!(ask(&w, linked_dirs.clone(), tool, input.clone()).await, (false, kwnt::mcp::builtin_tools::LINKED_READ_ONLY.to_string()), "{tool} {input}");
    }
    // git never runs there, even to read: it gets its own line that says what to use instead
    for command in [
        format!("git -C {} status", engine.display()),
        format!("cd {} && git commit -am x && git push", engine.display()),
    ] {
        assert_eq!(ask(&w, linked_dirs.clone(), "Bash", json!({"command": command})).await, (false, kwnt::mcp::builtin_tools::LINKED_NO_GIT.to_string()), "{command}");
    }
    assert_eq!(std::fs::read_to_string(engine.join("src/lib.rs")).unwrap(), "pub fn core() {}\n");
}

// project-map-clone (B2b step 1) ------------------------------------------------------------------

/// A public repo kwant "fetches" from `tmp/<name>` instead of `https://github.com/you/<name>`
/// (the `test-seams` source hook; the address is still checked as in production). Its `main` has
/// `src/lib.rs` and a tag `v0.4`, then one more commit; `extra` adds files to that last commit.
/// Held for the whole of each test that serves `github.com/you/indicators`: the test sources
/// are kept by address for every test in this binary, so two such tests at once would fetch from
/// each other's repo.
static INDICATORS: std::sync::LazyLock<tokio::sync::Mutex<()>> = std::sync::LazyLock::new(Default::default);

fn upstream(tmp: &Path, name: &str, cap: Option<u64>, extra: &[(&str, &[u8])]) -> std::path::PathBuf {
    let dir = tmp.join("upstream").join(name);
    std::fs::create_dir_all(&dir).unwrap();
    git(&dir, &["init", "-q", "-b", "main"]);
    write(&dir, "src/lib.rs", "pub fn sum() {}\n");
    write(&dir, "README.md", "at v0.4\n");
    git(&dir, &["add", "-A"]);
    git(&dir, &["commit", "-q", "-m", "Start"]);
    git(&dir, &["tag", "v0.4"]);
    write(&dir, "README.md", "after v0.4\n");
    for (path, bytes) in extra {
        let p = dir.join(path);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, bytes).unwrap();
    }
    git(&dir, &["add", "-A"]);
    git(&dir, &["commit", "-q", "-m", "Later"]);
    let url = kwnt::server::dev::git::remote_url(&format!("https://github.com/you/{name}")).unwrap();
    kwnt::server::dev::git::serve_linked_for_test(&url, &dir, cap);
    dir
}

/// Bytes zlib can't shrink.
fn noise(n: usize) -> Vec<u8> {
    let mut x: u64 = 0x9E37_79B9_7F4A_7C15;
    (0..n)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            x as u8
        })
        .collect()
}

fn link<'a>(map: &'a Value, id: &str) -> &'a Value {
    map["deps"]["links"].as_array().unwrap().iter().find(|l| l["id"] == id).unwrap_or_else(|| panic!("no link {id}: {}", map["deps"]))
}

/// The folders (not files) in the space's folder of repo copies.
fn copies(w: &World) -> Vec<String> {
    let root = w.tmp().join("data/dev").join(SpaceId::default_space().as_str()).join("linked");
    let mut out: Vec<String> = std::fs::read_dir(root)
        .map(|r| r.flatten().filter(|e| e.path().is_dir()).map(|e| e.file_name().to_string_lossy().into_owned()).collect())
        .unwrap_or_default();
    out.sort();
    out
}

#[tokio::test]
async fn a_git_repo_link_is_copied_linked_read_only_and_removed_with_only_its_copy() {
    let _one = INDICATORS.lock().await;
    let w = World::new("you/cloned").await;
    let space = SpaceId::default_space();
    w.state.db.set_dev_mode(space.as_str(), true, None, None).await.unwrap();
    let source = upstream(&w.tmp(), "indicators", None, &[]);
    drawn(&w).await;
    let map = w.get().await["map"].clone();
    let l = link(&map, "indicators");
    assert_eq!(l["kind"], json!("git_repo"));
    assert_eq!((l["linked"].clone(), l["can_add"].clone(), l["why_not"].clone()), (json!(false), json!(true), Value::Null));

    // A bot's turn token can't add it: nothing is copied
    let bearer = turn_token(&w.state, &w.lead).await;
    assert_eq!(w.add(json!({"link_id": "indicators"}), Some(&bearer)).await.0, StatusCode::FORBIDDEN);
    assert!(copies(&w).is_empty());
    assert!(w.state.db.linked_folders(space.as_str(), &w.key).await.unwrap().is_empty());

    // The person's Add: copied at its tag into kwant's folder, linked like a local folder
    let (status, body) = w.add(json!({"link_id": "indicators"}), None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let map = &body["map"];
    let f = folder(map, "indicators").expect("a linked row");
    assert_eq!((f["kind"].clone(), f["name"].clone(), f["exists"].clone(), f["added_by"].clone()), (json!("linked"), json!("indicators"), json!(true), json!("person")));
    assert_eq!(f["repo"], json!({"url": "github.com/you/indicators", "ref": "v0.4", "refreshed_at": f["added_at"]}), "fetched when it was added");
    let l = link(map, "indicators");
    assert_eq!((l["linked"].clone(), l["can_add"].clone(), l["why_not"].clone()), (json!(true), json!(true), Value::Null));
    assert_eq!(w.get().await, body, "GET shows the same");
    let rows = w.state.db.linked_folders(space.as_str(), &w.key).await.unwrap();
    assert_eq!(rows.len(), 1);
    let copy = std::path::PathBuf::from(&rows[0].path);
    let root = w.tmp().join("data/dev").join(space.as_str()).join("linked");
    assert_eq!(copy.parent(), Some(root.as_path()), "in kwant's own folder: {}", copy.display());
    let name = copy.file_name().unwrap().to_str().unwrap();
    assert!(name.starts_with("indicators-") && name.len() == "indicators-".len() + 8, "{name}");
    assert_eq!(std::fs::read_to_string(copy.join("README.md")).unwrap(), "at v0.4\n", "at the link's tag");
    assert!(copy.join("src/lib.rs").is_file());
    assert!(linked::source_file(&copy).is_file(), "where it came from is kept beside it");

    // The team's turns get it (Claude Code's --add-dir comes from this list); a drawing reads it
    assert_eq!(w.turn_dirs().await, vec![copy.clone()]);
    let ended = linked::refreshes_ended(space.as_str(), &w.key);
    let (status, _) = w.press().await;
    assert_eq!(status, StatusCode::ACCEPTED);
    // A Redraw of a drawn map fetches its repo copies again in the background and swaps each in
    // (project-map-copy-refresh): between the swap's two renames the copy isn't there, so nothing
    // below reads it until that refresh has ended (#2036)
    refreshed(&w, ended + 1).await;
    let thread = w.thread();
    assert_eq!(draw::peek(&thread).unwrap().linked, vec![("indicators".to_string(), copy.clone())]);
    let mut args = map_args(json!([{"from": "app", "to": "sums", "kind": "calls"}]));
    args["parts"].as_array_mut().unwrap().push(json!({"id": "sums", "name": "Indicators", "does": "Works the sums out", "icon": "cpu", "where": "inside", "folder_id": "indicators", "rank": 0, "order": 0, "paths": ["src/"]}));
    let (line, is_error) = draw::call(&w.state, &thread, draw::SAVE_TOOL, &args).await;
    assert!(!is_error, "{line}");
    draw::after_turn(&w.state, &thread, None).await;
    let map = w.get().await["map"].clone();
    assert_eq!(part(&map, "sums").unwrap()["folder_id"], json!("indicators"));

    // Read-only for bots, as a linked local folder is
    let file = copy.join("src/lib.rs").display().to_string();
    assert!(ask(&w, vec![copy.clone()], "Read", json!({"file_path": file})).await.0);
    assert_eq!(ask(&w, vec![copy.clone()], "Write", json!({"file_path": file, "content": "x"})).await, (false, kwnt::mcp::builtin_tools::LINKED_READ_ONLY.to_string()));
    assert_eq!(std::fs::read_to_string(copy.join("src/lib.rs")).unwrap(), "pub fn sum() {}\n");

    // Twice: one line, nothing more copied
    let (status, again) = w.add(json!({"link_id": "indicators"}), None).await;
    assert_eq!((status, again["code"].clone(), again["error"].clone()), (StatusCode::UNPROCESSABLE_ENTITY, json!("cant_add"), json!(linked::REPO_LINKED_ALREADY)));
    assert_eq!(copies(&w), vec![name.to_string()]);
    // And kwant's copies can't be linked by path
    let (status, by_path) = w.add(json!({"path": copy.display().to_string()}), None).await;
    assert_eq!((status, by_path["error"].clone()), (StatusCode::UNPROCESSABLE_ENTITY, json!(linked::LINKED_ALREADY)));

    // Remove: unlinked, its copy and note deleted, nothing else touched
    let engine = w.tmp().join("engine-core");
    write(&engine, "src/lib.rs", "pub fn core() {}\n");
    let (status, body) = w.remove("indicators", None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(folder(&body["map"], "indicators").is_none());
    assert!(part(&body["map"], "sums").is_none());
    let l = link(&body["map"], "indicators");
    assert_eq!((l["linked"].clone(), l["can_add"].clone()), (json!(false), json!(true)));
    assert!(!copy.exists() && !linked::source_file(&copy).exists());
    assert!(copies(&w).is_empty());
    assert!(w.turn_dirs().await.is_empty());
    assert!(source.join("src/lib.rs").is_file() && source.join(".git").is_dir(), "the repo it came from");
    assert!(w.dir.join("Cargo.toml").is_file() && engine.join("src/lib.rs").is_file(), "the project and the folder beside it");
    assert!(w.tmp().join("data").is_dir());

    // Undo adds it again by link id: copied again into the same folder
    let (status, body) = w.add(json!({"link_id": "indicators"}), None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(copy.join("src/lib.rs").is_file());
    assert_eq!(w.turn_dirs().await, vec![copy.clone()]);

    // A linked local folder's Remove never deletes the person's folder
    assert_eq!(w.add(json!({"link_id": "engine-core"}), None).await.0, StatusCode::OK);
    assert_eq!(w.remove("engine-core", None).await.0, StatusCode::OK);
    assert!(engine.join("src/lib.rs").is_file());
}

#[tokio::test]
async fn each_git_repo_kwant_wont_or_cant_copy_gets_one_line() {
    let w = World::new("you/repo-refusals").await;
    let tmp = w.tmp();
    upstream(&tmp, "huge", Some(64 << 10), &[("blob.bin", &noise(512 << 10))]);
    upstream(&tmp, "badref", None, &[]);
    write(
        &w.dir,
        "Cargo.toml",
        "[package]\nname = \"app\"\n\n[dependencies]\n\
         x = { git = \"https://localhost/you/x\" }\n\
         gone = { git = \"https://nothing.invalid/you/gone\" }\n\
         huge = { git = \"https://github.com/you/huge\" }\n\
         badref = { git = \"https://github.com/you/badref\", tag = \"v9\" }\n\
         odd = { git = \"https://github.com/you/odd\", branch = \"a..b\" }\n",
    );
    write(&w.dir, ".gitmodules", "[submodule \"vendored\"]\n\tpath = vendored\n\turl = https://github.com/you/vendored.git\n");
    git(&w.dir, &["add", "-A"]);
    git(&w.dir, &["commit", "-q", "-m", "Repo deps"]);
    drawn(&w).await;
    let map = w.get().await["map"].clone();

    // What the map says before any press: what the link alone shows
    let says = |id: &str| {
        let l = link(&map, id);
        (l["can_add"].clone(), l["why_not"].clone())
    };
    assert_eq!(says("x"), (json!(false), json!(linked::ON_THIS_COMPUTER)), "this machine");
    assert_eq!(says("vendored"), (json!(false), json!(linked::COPY_HERE)), "a submodule");
    assert_eq!(says("odd"), (json!(false), json!(linked::ref_line("a..b"))), "a ref git won't take");
    for id in ["gone", "huge", "badref"] {
        assert_eq!(says(id), (json!(true), Value::Null), "{id}: only trying tells");
    }

    // A bot's press: 403 before anything is copied
    let bearer = turn_token(&w.state, &w.lead).await;
    assert_eq!(w.add(json!({"link_id": "huge"}), Some(&bearer)).await.0, StatusCode::FORBIDDEN);

    // The person's press: one line each, the same as why_not where the map knew already
    let refused = |id: &'static str| {
        let w = &w;
        async move {
            let (status, body) = w.add(json!({"link_id": id}), None).await;
            assert_eq!((status, body["code"].clone()), (StatusCode::UNPROCESSABLE_ENTITY, json!("cant_add")), "{id}: {body}");
            body["error"].as_str().unwrap().to_string()
        }
    };
    assert_eq!(refused("x").await, linked::ON_THIS_COMPUTER);
    assert_eq!(refused("vendored").await, linked::COPY_HERE);
    assert_eq!(refused("odd").await, linked::ref_line("a..b"));
    assert_eq!(refused("gone").await, linked::UNREACHABLE, "a host that isn't there");
    assert_eq!(refused("huge").await, linked::TOO_BIG, "over the cap");
    assert_eq!(refused("badref").await, linked::ref_line("v9"));
    assert_eq!(linked::ref_line("v9"), "That repo has no branch, tag or commit called v9.");

    // Nothing linked, nothing left on disk, not even a half copy
    assert!(w.state.db.linked_folders(SpaceId::default_space().as_str(), &w.key).await.unwrap().is_empty());
    assert!(copies(&w).is_empty(), "{:?}", copies(&w));
    let root = tmp.join("data/dev").join(SpaceId::default_space().as_str()).join("linked");
    let left: Vec<_> = std::fs::read_dir(&root).map(|r| r.flatten().map(|e| e.file_name()).collect()).unwrap_or_default();
    assert!(left.is_empty(), "{left:?}");
}

#[test]
fn each_copy_failure_gets_its_line() {
    use kwnt::server::dev::git::GitError;
    assert_eq!(linked::clone_line(GitError::Unreachable, None), linked::UNREACHABLE);
    assert_eq!(linked::clone_line(GitError::Auth, None), linked::NEEDS_SIGN_IN);
    assert_eq!(linked::clone_line(GitError::RepoTooBig, None), linked::TOO_BIG);
    assert_eq!(linked::clone_line(GitError::TooBig, None), linked::TOO_BIG);
    assert_eq!(linked::clone_line(GitError::Timeout, None), linked::TOO_SLOW);
    assert_eq!(linked::clone_line(GitError::NotFound, Some("dev")), linked::ref_line("dev"));
    assert_eq!(linked::clone_line(GitError::NotFound, None), linked::REPO_NOT_FOUND);
    assert_eq!(linked::clone_line(GitError::Refused, None), linked::ON_THIS_COMPUTER);
    assert_eq!(linked::clone_line(GitError::Failed, None), linked::COPY_FAILED);
    let not_web = json!({"id": "lib", "where": {"url": "", "ref": null, "copy_here": false}});
    assert_eq!(linked::clone_of(Path::new("/d"), "s", "k", &not_web), Err(linked::NOT_AN_ADDRESS.to_string()));
    let ok = json!({"id": "lib", "where": {"url": "gitlab.com/team/lib", "ref": null, "copy_here": false}});
    let c = linked::clone_of(Path::new("/d"), "s", "k", &ok).unwrap();
    assert_eq!((c.url.as_str(), c.git_ref.as_deref()), ("https://gitlab.com/team/lib", None));
    assert!(c.dest.starts_with("/d/dev/s/linked") && c.dest.file_name().unwrap().to_str().unwrap().starts_with("lib-"));
    // Rigel S2: https only, whatever scheme a link carries
    let https = json!({"id": "lib", "where": {"url": "HTTPS://gitlab.com/team/lib", "ref": null, "copy_here": false}});
    assert_eq!(linked::clone_of(Path::new("/d"), "s", "k", &https).unwrap().url, "https://gitlab.com/team/lib");
    for other in ["ssh://git@github.com/you/lib", "git://github.com/you/lib", "http://github.com/you/lib", "file:///etc", "SSH://github.com/you/lib", "git+ssh://github.com/you/lib"] {
        let l = json!({"id": "lib", "where": {"url": other, "ref": null, "copy_here": false}});
        assert_eq!(linked::clone_of(Path::new("/d"), "s", "k", &l).map(|c| c.url), Err(linked::NOT_AN_ADDRESS.to_string()), "{other}");
    }
}

// project-map-copy-sweep --------------------------------------------------------------------------

#[tokio::test]
async fn the_copy_sweep_deletes_only_copies_no_watched_project_links() {
    let _one = INDICATORS.lock().await;
    let w = World::new("you/swept").await;
    let space = SpaceId::default_space();
    w.state.db.set_dev_mode(space.as_str(), true, None, None).await.unwrap();
    upstream(&w.tmp(), "indicators", None, &[]);
    drawn(&w).await;

    // A linked copy, and a linked local folder beside the project (never under linked/)
    assert_eq!(w.add(json!({"link_id": "indicators"}), None).await.0, StatusCode::OK);
    let engine = w.tmp().join("engine-core");
    write(&engine, "src/lib.rs", "pub fn core() {}\n");
    assert_eq!(w.add(json!({"link_id": "engine-core"}), None).await.0, StatusCode::OK);
    let rows = w.state.db.linked_folders(space.as_str(), &w.key).await.unwrap();
    let copy = std::path::PathBuf::from(&rows.iter().find(|r| r.id == "indicators").unwrap().path);
    let copy_name = copy.file_name().unwrap().to_str().unwrap().to_string();
    let root = copy.parent().unwrap().to_path_buf();

    // What nothing links: a copy left behind (with its note), a note alone, a crash's half copy
    write(&root.join("old-0123abcd"), "src/lib.rs", "pub fn old() {}\n");
    std::fs::write(root.join("old-0123abcd.source.json"), "{}").unwrap();
    std::fs::write(root.join("gone-89abcdef.source.json"), "{}").unwrap();
    let crashed = ".crashed-00000000.part-0f0f";
    write(&root.join(crashed), ".git/HEAD", "ref: refs/heads/main\n");
    // A half copy too new to be a leftover, and a copy an Add is making right now
    let fresh = ".fresh-11111111.part-1e1e";
    write(&root.join(fresh), ".git/HEAD", "ref: refs/heads/main\n");
    let busy = "busy-22222222";
    let held = kwnt::server::dev::git::linked_lock(&kwnt::server::dev::git::linked_root(&w.state.config.data_dir, space.as_str()).join(busy)).await;
    write(&root.join(busy), "src/lib.rs", "pub fn busy() {}\n");
    // Something kwant never makes there: left alone
    std::fs::write(root.join(".keep"), "").unwrap();

    // Outside linked/: what symlinks inside it point at, never followed
    let outside = w.tmp().join("outside");
    write(&outside, "keep.txt", "keep\n");
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(&outside, root.join("escape-33333333")).unwrap();
        std::os::unix::fs::symlink(&outside, root.join("old-0123abcd/out")).unwrap();
        // The half copy is older than the grace
        let old = std::time::SystemTime::now() - linked::PART_GRACE - std::time::Duration::from_secs(60);
        std::fs::File::open(root.join(crashed)).unwrap().set_times(std::fs::FileTimes::new().set_modified(old)).unwrap();
    }

    let swept = linked::sweep_copies(&w.state, &space).await;
    let mut removed = vec![crashed, "gone-89abcdef.source.json", "old-0123abcd", "old-0123abcd.source.json"];
    if cfg!(unix) {
        removed.push("escape-33333333");
    } else {
        removed.retain(|n| *n != crashed);
    }
    removed.sort();
    assert_eq!(swept.removed, removed);
    let mut busy_now = vec![busy.to_string(), fresh.to_string()];
    if !cfg!(unix) {
        busy_now.push(crashed.to_string());
    }
    busy_now.sort();
    assert_eq!(swept.busy, busy_now);
    for gone in &removed {
        assert!(std::fs::symlink_metadata(root.join(gone)).is_err(), "{gone} deleted");
    }
    // Kept: the linked copy and its note, the half copy, the folder being copied, the local folder
    assert!(copy.join("src/lib.rs").is_file() && linked::source_file(&copy).is_file());
    assert!(root.join(fresh).is_dir() && root.join(busy).join("src/lib.rs").is_file() && root.join(".keep").is_file());
    assert!(engine.join("src/lib.rs").is_file());
    assert_eq!(std::fs::read_to_string(outside.join("keep.txt")).unwrap(), "keep\n", "a symlink's target is untouched");
    let mut dirs = w.turn_dirs().await;
    dirs.sort();
    let mut want = vec![copy.clone(), engine.clone()];
    want.sort();
    assert_eq!(dirs, want, "turns still get both");
    assert_eq!(w.state.db.linked_folders(space.as_str(), &w.key).await.unwrap().len(), 2);

    // Once the Add is done, its folder is just another copy nothing links
    drop(held);
    let swept = linked::sweep_copies(&w.state, &space).await;
    assert_eq!(swept.removed, vec![busy.to_string()]);
    assert!(!root.join(busy).exists());

    // The project removed: its copy and that row go; the local folder's row and folder stay
    assert!(w.state.db.delete_dev_repo(space.as_str(), &w.key).await.unwrap());
    let swept = linked::sweep_copies(&w.state, &space).await;
    assert_eq!(swept.removed, vec![copy_name.clone(), format!("{copy_name}.source.json")]);
    assert!(!copy.exists());
    let left = w.state.db.linked_folders(space.as_str(), &w.key).await.unwrap();
    assert_eq!(left.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(), vec!["engine-core"]);
    assert!(engine.join("src/lib.rs").is_file());
    assert_eq!(linked::sweep_copies(&w.state, &space).await.removed, Vec::<String>::new(), "nothing more to do");
}

// linked-copy-safe-swap ---------------------------------------------------------------------------

/// A crash between a swap's two renames leaves the linked copy only as `.<folder>.old-<id>`: the
/// sweep puts it back (whatever its age), while a replaced copy left beside a copy that is there
/// is deleted like a half copy, and one whose folder an Add holds waits.
#[tokio::test]
async fn the_copy_sweep_puts_back_a_copy_a_crash_left_moved_aside() {
    let _one = INDICATORS.lock().await;
    let w = World::new("you/swapped").await;
    let space = SpaceId::default_space();
    w.state.db.set_dev_mode(space.as_str(), true, None, None).await.unwrap();
    upstream(&w.tmp(), "indicators", None, &[]);
    drawn(&w).await;
    assert_eq!(w.add(json!({"link_id": "indicators"}), None).await.0, StatusCode::OK);
    let rows = w.state.db.linked_folders(space.as_str(), &w.key).await.unwrap();
    let copy = std::path::PathBuf::from(&rows.iter().find(|r| r.id == "indicators").unwrap().path);
    let copy_name = copy.file_name().unwrap().to_str().unwrap().to_string();
    let root = copy.parent().unwrap().to_path_buf();
    let readme = std::fs::read(copy.join("README.md")).unwrap();

    // The crash: the copy moved aside, the new one never renamed in
    let aside = format!(".{copy_name}.old-0a0a");
    std::fs::rename(&copy, root.join(&aside)).unwrap();
    assert!(w.turn_dirs().await.is_empty(), "no copy, so turns don't get it");

    // While an Add or refresh of it holds the folder, the sweep leaves it
    let held = kwnt::server::dev::git::linked_lock(&kwnt::server::dev::git::linked_root(&w.state.config.data_dir, space.as_str()).join(&copy_name)).await;
    let swept = linked::sweep_copies(&w.state, &space).await;
    assert_eq!((swept.busy.clone(), swept.restored.clone()), (vec![aside.clone()], vec![]));
    assert!(root.join(&aside).is_dir() && !copy.exists());
    drop(held);

    let swept = linked::sweep_copies(&w.state, &space).await;
    assert_eq!(swept.restored, vec![aside.clone()]);
    assert_eq!(swept.removed, Vec::<String>::new());
    assert_eq!(std::fs::read(copy.join("README.md")).unwrap(), readme, "the same copy, back in place");
    assert!(!root.join(&aside).exists());
    assert_eq!(w.turn_dirs().await, vec![copy.clone()], "turns get it again");

    // A replaced copy whose delete failed, beside the copy: deleted once past the grace, copy kept
    let left = format!(".{copy_name}.old-1b1b");
    write(&root.join(&left), "README.md", "older\n");
    let swept = linked::sweep_copies(&w.state, &space).await;
    assert_eq!((swept.busy.clone(), swept.restored.clone()), (vec![left.clone()], vec![]), "too new");
    #[cfg(unix)]
    {
        let old = std::time::SystemTime::now() - linked::PART_GRACE - std::time::Duration::from_secs(60);
        std::fs::File::open(root.join(&left)).unwrap().set_times(std::fs::FileTimes::new().set_modified(old)).unwrap();
        let swept = linked::sweep_copies(&w.state, &space).await;
        assert_eq!(swept.removed, vec![left.clone()]);
        assert!(!root.join(&left).exists());
    }
    assert_eq!(std::fs::read(copy.join("README.md")).unwrap(), readme);

    // Two moved aside and no copy: which one is the copy can't be told, so neither is put back
    let two = [format!(".{copy_name}.old-2c2c"), format!(".{copy_name}.old-3d3d")];
    std::fs::remove_dir_all(&copy).unwrap();
    for n in &two {
        write(&root.join(n), "README.md", "either\n");
    }
    let swept = linked::sweep_copies(&w.state, &space).await;
    assert_eq!(swept.restored, Vec::<String>::new());
    assert!(!copy.exists() && two.iter().all(|n| root.join(n).is_dir()));
}

// project-map-copy-refresh ------------------------------------------------------------------------

/// Every file under `dir` (`.git` too) with its bytes.
fn snapshot(dir: &Path) -> std::collections::BTreeMap<String, Vec<u8>> {
    let mut out = std::collections::BTreeMap::new();
    let mut todo = vec![dir.to_path_buf()];
    while let Some(d) = todo.pop() {
        for e in std::fs::read_dir(&d).unwrap().flatten() {
            let p = e.path();
            if e.file_type().unwrap().is_dir() {
                todo.push(p);
            } else {
                out.insert(p.strip_prefix(dir).unwrap().display().to_string(), std::fs::read(&p).unwrap());
            }
        }
    }
    out
}

/// Waits until `n` refreshes of `w`'s copies have ended.
async fn refreshed(w: &World, n: usize) {
    for _ in 0..600 {
        if linked::refreshes_ended(SpaceId::default_space().as_str(), &w.key) >= n {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    panic!("refresh {n} of {} never ended", w.key);
}

/// Ends the drawing that runs now with a saved map.
async fn finish(w: &World) {
    let thread = w.thread();
    let (line, is_error) = draw::call(&w.state, &thread, draw::SAVE_TOOL, &map_args(json!([]))).await;
    assert!(!is_error, "{line}");
    draw::after_turn(&w.state, &thread, None).await;
}

/// The copy's side note.
fn note(copy: &Path) -> Value {
    serde_json::from_str(&std::fs::read_to_string(linked::source_file(copy)).unwrap()).unwrap()
}

/// A new commit in `source` at tag v0.4 (the tag the copy follows), with `readme`.
fn move_tag(source: &Path, readme: &str) -> String {
    write(source, "README.md", readme);
    git(source, &["add", "-A"]);
    git(source, &["commit", "-q", "-m", readme]);
    git(source, &["tag", "-f", "v0.4"]);
    git(source, &["rev-parse", "HEAD"])
}

#[tokio::test]
async fn redraw_refreshes_repo_copies_keeps_a_copy_that_fails_and_never_touches_local_folders() {
    let _one = INDICATORS.lock().await;
    let w = World::new("you/refresh").await;
    let space = SpaceId::default_space();
    w.state.db.set_dev_mode(space.as_str(), true, None, None).await.unwrap();
    let source = upstream(&w.tmp(), "indicators", None, &[]);
    drawn(&w).await;
    assert_eq!(linked::refreshes_ended(space.as_str(), &w.key), 0, "a first drawing refreshes nothing");

    // A repo copy at tag v0.4 and the person's own folder beside the project, both linked
    assert_eq!(w.add(json!({"link_id": "indicators"}), None).await.0, StatusCode::OK);
    let engine = w.tmp().join("engine-core");
    write(&engine, "src/lib.rs", "pub fn core() {}\n");
    assert_eq!(w.add(json!({"link_id": "engine-core"}), None).await.0, StatusCode::OK);
    let rows = w.state.db.linked_folders(space.as_str(), &w.key).await.unwrap();
    let copy = std::path::PathBuf::from(&rows.iter().find(|r| r.id == "indicators").unwrap().path);
    let added_at = rows.iter().find(|r| r.id == "indicators").unwrap().added_at;
    let old_head = git(&copy, &["rev-parse", "HEAD"]);
    let local = snapshot(&engine);
    let local_mtime = std::fs::metadata(engine.join("src/lib.rs")).unwrap().modified().unwrap();

    // The source gets a new commit at the copy's ref; Redraw answers 202 at once, then refreshes
    let new_head = move_tag(&source, "moved on\n");
    assert_ne!(new_head, old_head);
    let (status, body) = w.press().await;
    assert_eq!(status, StatusCode::ACCEPTED, "{body}");
    assert_eq!(body["map"]["stale"]["kind"], json!("drawing"));
    assert_eq!(draw::peek(&w.thread()).unwrap().reason, "by_hand");
    refreshed(&w, 1).await;
    assert_eq!(git(&copy, &["rev-parse", "HEAD"]), new_head, "the copy is at the new commit");
    assert_eq!(std::fs::read_to_string(copy.join("README.md")).unwrap(), "moved on\n");
    let n = note(&copy);
    let at = n["refreshed_at"].as_str().expect("refreshed_at in the side note").to_string();
    assert!(chrono::DateTime::parse_from_rfc3339(&at).unwrap() >= added_at - chrono::Duration::seconds(1), "{at}");
    assert!(n.get("refresh_failed").is_none(), "{n}");
    let map = w.get().await["map"].clone();
    let repo = &folder(&map, "indicators").unwrap()["repo"];
    assert_eq!((repo["refreshed_at"].clone(), repo.get("stale_line")), (json!(at), None), "{repo}");
    assert!(folder(&map, "engine-core").unwrap().get("repo").is_none());
    // The person's folder: not one byte, not one timestamp
    assert_eq!(snapshot(&engine), local);
    assert_eq!(std::fs::metadata(engine.join("src/lib.rs")).unwrap().modified().unwrap(), local_mtime);

    // A second Redraw while this drawing runs: 200, nothing refreshed twice
    let newer = move_tag(&source, "newer still\n");
    let (status, again) = w.press().await;
    assert_eq!((status, again["map"]["stale"]["kind"].clone()), (StatusCode::OK, json!("drawing")), "{again}");
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    assert_eq!(linked::refreshes_ended(space.as_str(), &w.key), 1);
    assert_eq!(git(&copy, &["rev-parse", "HEAD"]), new_head);
    assert_eq!(note(&copy)["refreshed_at"], json!(at));
    finish(&w).await;

    // The ref is gone from the source: the old copy stays byte for byte, and the map says so
    git(&source, &["tag", "-d", "v0.4"]);
    let kept = snapshot(&copy);
    assert_eq!(w.press().await.0, StatusCode::ACCEPTED);
    refreshed(&w, 2).await;
    assert_eq!(snapshot(&copy), kept, "the old copy, byte for byte");
    let n = note(&copy);
    assert_eq!(n["refreshed_at"], json!(at), "kept from the last refresh that worked");
    assert_eq!(n["refresh_failed"]["line"], json!(linked::ref_line("v0.4")));
    let map = w.get().await["map"].clone();
    let repo = &folder(&map, "indicators").unwrap()["repo"];
    assert_eq!(repo["refreshed_at"], json!(at), "the date travels as refreshed_at, never in the line");
    assert_eq!(repo["stale_line"], json!(linked::stale_line(&linked::ref_line("v0.4"))));
    assert_eq!(
        repo["stale_line"],
        json!("Couldn't refresh this copy, so the map still uses the older one. That repo has no branch, tag or commit called v0.4.")
    );
    assert_eq!(folder(&map, "indicators").unwrap()["exists"], json!(true));
    assert_eq!(w.turn_dirs().await.len(), 2, "bots still read the old copy");
    finish(&w).await;

    // The tag is back: the next Redraw refreshes it and the line goes
    git(&source, &["tag", "v0.4", &newer]);
    assert_eq!(w.press().await.0, StatusCode::ACCEPTED);
    refreshed(&w, 3).await;
    assert_eq!(git(&copy, &["rev-parse", "HEAD"]), newer);
    assert!(note(&copy).get("refresh_failed").is_none());
    assert!(folder(&w.get().await["map"], "indicators").unwrap()["repo"].get("stale_line").is_none());
    finish(&w).await;

    // The source repo is gone: the old copy stays, one line says why
    let kept = snapshot(&copy);
    let at = note(&copy)["refreshed_at"].clone();
    std::fs::remove_dir_all(&source).unwrap();
    assert_eq!(w.press().await.0, StatusCode::ACCEPTED);
    refreshed(&w, 4).await;
    assert_eq!(snapshot(&copy), kept);
    assert_eq!(note(&copy)["refreshed_at"], at);
    let line = folder(&w.get().await["map"], "indicators").unwrap()["repo"]["stale_line"].as_str().unwrap().to_string();
    assert!(line.starts_with("Couldn't refresh this copy, so the map still uses the older one. "), "{line}");
    assert_eq!(snapshot(&engine), local, "the person's folder, still untouched");
    finish(&w).await;

    // Nothing left half-made beside the copies
    let root = copy.parent().unwrap();
    let parts: Vec<_> = std::fs::read_dir(root).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| n.starts_with('.')).collect();
    assert!(parts.is_empty(), "{parts:?}");
}

#[tokio::test]
async fn a_refresh_out_of_time_starts_no_copy_and_marks_each_one() {
    let _one = INDICATORS.lock().await;
    let w = World::new("you/budget").await;
    let space = SpaceId::default_space();
    w.state.db.set_dev_mode(space.as_str(), true, None, None).await.unwrap();
    let source = upstream(&w.tmp(), "indicators", None, &[]);
    drawn(&w).await;
    assert_eq!(w.add(json!({"link_id": "indicators"}), None).await.0, StatusCode::OK);
    let rows = w.state.db.linked_folders(space.as_str(), &w.key).await.unwrap();
    let linked_now: Vec<(String, std::path::PathBuf)> = rows.iter().map(|r| (r.id.clone(), std::path::PathBuf::from(&r.path))).collect();
    let copy = linked_now.iter().find(|(id, _)| id == "indicators").unwrap().1.clone();
    let old_head = git(&copy, &["rev-parse", "HEAD"]);
    let before = note(&copy);
    move_tag(&source, "moved on\n");
    let kept = snapshot(&copy);

    // No time left: no copy is started, each keeps its old copy and says why
    let tried = linked::refresh_copies_within(&w.state, &space, &w.key, &linked_now, std::time::Duration::ZERO).await;
    assert_eq!(tried, 0, "no copy started");
    assert_eq!(linked::refreshes_ended(space.as_str(), &w.key), 1);
    assert_eq!(snapshot(&copy), kept, "the old copy, byte for byte");
    assert_eq!(git(&copy, &["rev-parse", "HEAD"]), old_head);
    let n = note(&copy);
    assert_eq!(n.get("refreshed_at"), before.get("refreshed_at"), "{n}");
    assert_eq!(n["refresh_failed"]["line"], json!(linked::OUT_OF_TIME));
    assert!(chrono::DateTime::parse_from_rfc3339(n["refresh_failed"]["at"].as_str().unwrap()).is_ok(), "{n}");
    let line = folder(&w.get().await["map"], "indicators").unwrap()["repo"]["stale_line"].clone();
    assert_eq!(
        line,
        json!("Couldn't refresh this copy, so the map still uses the older one. kwant ran out of time before getting to it. Redraw the map to try again.")
    );

    // The next refresh with time left fetches it and the line goes
    assert_eq!(linked::refresh_copies(&w.state, &space, &w.key, &linked_now).await, 1);
    assert!(note(&copy).get("refresh_failed").is_none());
    assert_ne!(git(&copy, &["rev-parse", "HEAD"]), old_head);
    assert!(folder(&w.get().await["map"], "indicators").unwrap()["repo"].get("stale_line").is_none());
}

// rekey-copies-match-by-link ----------------------------------------------------------------------

/// Rewrites one field of the copy's side note.
fn set_note(copy: &Path, field: &str, value: Value) {
    let mut n = note(copy);
    n[field] = value;
    std::fs::write(linked::source_file(copy), n.to_string()).unwrap();
}

/// The map of `w`'s app at `?repo=` `q`.
async fn map_at(w: &World, q: &str) -> Value {
    let (status, body) = call(&w.app, "GET", &uri(&format!("dev/map{q}")), None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    body["map"].clone()
}

/// Copies `w`'s repo link `indicators`, then re-keys the project as the 0.7.1 migration does
/// (`rekey_dev_repo`): the row moves to the new key, the copy keeps its folder, whose name hashes
/// the old key. Returns the new key's `?repo=`, the new key and the copy.
async fn rekeyed_copy(w: &World) -> (String, String, std::path::PathBuf) {
    let sp = SpaceId::default_space();
    assert_eq!(w.add(json!({"link_id": "indicators"}), None).await.0, StatusCode::OK);
    let copy = std::path::PathBuf::from(&w.state.db.linked_folders(sp.as_str(), &w.key).await.unwrap()[0].path);
    let to = format!("ghe.example.com/{}", w.key);
    assert!(w.state.db.rekey_dev_repo(sp.as_str(), &w.key, &to, "ghe.example.com").await.unwrap());
    let rows = w.state.db.linked_folders(sp.as_str(), &to).await.unwrap();
    assert_eq!(rows.iter().map(|r| r.path.clone()).collect::<Vec<_>>(), vec![copy.display().to_string()], "the row moved, the folder didn't");
    // The folder the link would get now is another one
    let map: Value = serde_json::from_str(&w.state.db.project_map(sp.as_str(), &to).await.unwrap().and_then(|m| m.map).unwrap()).unwrap();
    let plan = linked::clone_of(&w.state.config.data_dir, sp.as_str(), &to, link(&map, "indicators")).unwrap();
    assert_ne!(plan.dest.file_name(), copy.file_name());
    (format!("?repo={}", to.replace('/', "%2F")), to, copy)
}

#[tokio::test]
async fn a_rekeyed_projects_repo_copy_stays_its_links_copy_on_the_map_and_for_add() {
    let _one = INDICATORS.lock().await;
    let w = World::new("you/rekeyed").await;
    let space = SpaceId::default_space();
    w.state.db.set_dev_mode(space.as_str(), true, None, None).await.unwrap();
    upstream(&w.tmp(), "indicators", None, &[]);
    drawn(&w).await;
    let (q, to, copy) = rekeyed_copy(&w).await;
    let name = copy.file_name().unwrap().to_string_lossy().into_owned();

    // The map: the moved copy is this link's copy
    let map = map_at(&w, &q).await;
    let l = link(&map, "indicators");
    assert_eq!((l["linked"].clone(), l["can_add"].clone(), l["why_not"].clone()), (json!(true), json!(true), Value::Null), "{l}");
    assert_eq!(folder(&map, "indicators").unwrap()["repo"]["ref"], json!("v0.4"));

    // Add: linked already, no second copy under the new key's name
    let (status, again) = call_with(&w.app, "POST", &uri(&format!("dev/map/linked{q}")), None, Some(json!({"link_id": "indicators"}))).await;
    assert_eq!((status, again["code"].clone(), again["error"].clone()), (StatusCode::UNPROCESSABLE_ENTITY, json!("cant_add"), json!(linked::REPO_LINKED_ALREADY)), "{again}");
    assert_eq!(copies(&w), vec![name.clone()]);
    assert_eq!(w.state.db.linked_folders(space.as_str(), &to).await.unwrap().len(), 1);

    // A copy whose link changed its ref or address since Add, or another link's: not this link's copy
    let kept = note(&copy);
    for (field, was) in [("ref", json!("v0.3")), ("url", json!("github.com/you/elsewhere")), ("link_id", json!("engine-core"))] {
        set_note(&copy, field, was);
        let map = map_at(&w, &q).await;
        assert_eq!(link(&map, "indicators")["linked"], json!(false), "{field}");
        std::fs::write(linked::source_file(&copy), kept.to_string()).unwrap();
    }
    assert_eq!(link(&map_at(&w, &q).await, "indicators")["linked"], json!(true));
    assert_eq!(copies(&w), vec![name]);
}

#[tokio::test]
async fn redraw_refreshes_a_rekeyed_projects_repo_copy_in_its_own_folder() {
    let _one = INDICATORS.lock().await;
    let w = World::new("you/rekeyed-refresh").await;
    let space = SpaceId::default_space();
    w.state.db.set_dev_mode(space.as_str(), true, None, None).await.unwrap();
    let source = upstream(&w.tmp(), "indicators", None, &[]);
    drawn(&w).await;
    let (_q, to, copy) = rekeyed_copy(&w).await;
    let name = copy.file_name().unwrap().to_string_lossy().into_owned();
    let rows = w.state.db.linked_folders(space.as_str(), &to).await.unwrap();
    let linked_now: Vec<(String, std::path::PathBuf)> = rows.iter().map(|r| (r.id.clone(), std::path::PathBuf::from(&r.path))).collect();
    let budget = std::time::Duration::from_secs(120);

    // The source moves on at the copy's tag: the refresh fetches it into the copy's own folder
    let old_head = git(&copy, &["rev-parse", "HEAD"]);
    let new_head = move_tag(&source, "moved on\n");
    assert_ne!(new_head, old_head);
    assert_eq!(linked::refresh_copies_within(&w.state, &space, &to, &linked_now, budget).await, 1, "the moved copy is refreshed");
    assert_eq!(git(&copy, &["rev-parse", "HEAD"]), new_head);
    let n = note(&copy);
    assert!(n["refreshed_at"].is_string() && n.get("refresh_failed").is_none(), "{n}");
    assert_eq!(copies(&w), vec![name.clone()], "no copy under the new key's name");

    // A link whose ref or address changed since Add: not this copy's link, left as it is
    move_tag(&source, "newer still\n");
    let kept = note(&copy);
    for (field, was) in [("ref", json!("v0.3")), ("url", json!("github.com/you/elsewhere"))] {
        set_note(&copy, field, was);
        let before = snapshot(&copy);
        assert_eq!(linked::refresh_copies_within(&w.state, &space, &to, &linked_now, budget).await, 0, "{field}");
        assert_eq!(snapshot(&copy), before, "{field}");
        assert_eq!(git(&copy, &["rev-parse", "HEAD"]), new_head, "{field}");
        assert!(note(&copy).get("refresh_failed").is_none(), "{field}");
        std::fs::write(linked::source_file(&copy), kept.to_string()).unwrap();
    }
    assert_eq!(copies(&w), vec![name]);
}

#[test]
fn a_stale_line_keeps_its_reason_whole() {
    assert_eq!(
        linked::stale_line(linked::UNREACHABLE),
        "Couldn't refresh this copy, so the map still uses the older one. kwant couldn't reach that repo's server. Check the address and try again."
    );
    // A reason cut short without its own full stop gets one, and only one
    assert_eq!(linked::stale_line("  kwant couldn't copy that repo  "), "Couldn't refresh this copy, so the map still uses the older one. kwant couldn't copy that repo.");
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
