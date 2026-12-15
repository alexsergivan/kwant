//! project-map-cards over HTTP and through the card builders: a landed change that adds an arrow
//! writes one applied `updates[]` entry and the card's `map_update`; Undo (the person's route; a
//! bot token gets 403) puts the map back and marks the card; an update the map's checks refuse
//! sets `failed` and `stale` and keeps the map; the third landed change since the last drawing
//! starts one automatic redraw, not two; `map_disagrees` stays on the review card and nothing
//! changes on the map before landing.
//!
//! No model runs: drawings are held and saved through the tool, and the test hands the card
//! builders the proposal the reviewer's or writer's turn would have made.

use axum::{
    body::{to_bytes, Body},
    extract::ConnectInfo,
    http::{Request, StatusCode},
    Router,
};
use kwnt::{
    broker::PermissionBroker,
    config::Config,
    db::{
        dev_mode::{DevCardRow, LANDED, READY, REVIEW},
        models::{Kwant, NewKwant, NewTeam},
        spaces::SpaceId,
        Database,
    },
    drivers::events::RuntimeEvent,
    router::LayaRouter,
    server::{
        auth::{ApiToken, Require},
        continuity::{SelfScope, TurnOrigin},
        create_router,
        dev::{
            facts::DevFacts,
            map::{
                cards::{self, Proposal},
                draw, Edge,
            },
        },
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

const TOKEN: &str = "project-map-cards-test-token-0123456789ab";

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

fn git(dir: &Path, args: &[&str]) {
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
}

fn write(dir: &Path, path: &str, text: &str) {
    let p = dir.join(path);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, text).unwrap();
}

fn space() -> String {
    SpaceId::default_space().as_str().to_string()
}

fn uri(tail: &str) -> String {
    format!("/api/spaces/{}/{tail}", space())
}

/// The `dev_card` events sent so far: `(id, kind, status)`.
fn events(rx: &mut Receiver<RuntimeEvent>) -> Vec<(String, String, String)> {
    let mut out = vec![];
    loop {
        match rx.try_recv() {
            Ok(RuntimeEvent::DevCard { id, kind, status, .. }) => out.push((id, kind, status)),
            Ok(_) | Err(TryRecvError::Lagged(_)) => {}
            Err(_) => return out,
        }
    }
}

fn edge(from: &str, to: &str, label: Option<&str>) -> Edge {
    Edge { from: from.into(), to: to.into(), label: label.map(Into::into), kind: "calls".into() }
}

struct World {
    app: Router,
    state: AppState,
    lead: Kwant,
    key: String,
    q: String,
    _tmp: TempDir,
}

impl World {
    /// A space whose team (lead Ada) works in a committed repo that Dev mode watches as `key`, with
    /// a drawn map: The app → Sign-in, The app → Saved data, Checks → GitHub. Drawings are
    /// process-wide, so each test uses its own key.
    async fn drawn(key: &str) -> World {
        draw::hold_turns_for_tests(true);
        let (app, state, tmp) = setup().await;
        let dir = tmp.path().join("app");
        std::fs::create_dir_all(&dir).unwrap();
        git(&dir, &["init", "-q", "-b", "main"]);
        write(&dir, "src/main.rs", "fn main() {}\n");
        write(&dir, "src/auth/login.rs", "pub fn login() {}\n");
        write(&dir, "migrations/001_init.sql", "create table t (id int);\n");
        write(&dir, ".github/workflows/ci.yml", "on: push\n");
        git(&dir, &["add", "-A", "-f"]);
        git(&dir, &["commit", "-q", "-m", "Start"]);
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
        state.db.add_dev_repo_git(&space(), key, Some(&team_id), key, None, "main", &dir.to_string_lossy(), "team").await.unwrap();
        let q = format!("?repo={}", key.replace('/', "%2F"));
        let w = World { app, state, lead, key: key.into(), q, _tmp: tmp };
        // No map yet: a card gets no touched
        assert!(cards::view_for(&w.state, &space(), key).await.is_none());
        let (status, _) = call(&w.app, "POST", &uri(&format!("dev/map/draw{}", w.q)), None).await;
        assert_eq!(status, StatusCode::ACCEPTED);
        w.save(json!([
            {"from": "app", "to": "signin", "label": "checks", "kind": "calls"},
            {"from": "app", "to": "data", "kind": "feeds"},
            {"from": "ci", "to": "github", "kind": "deploys"}
        ]))
        .await;
        // Landed cards count from the drawing's time on; keep them clear of its second
        tokio::time::sleep(std::time::Duration::from_millis(1100)).await;
        w
    }

    /// Saves the open drawing through its tool, as the lead's turn would.
    async fn save(&self, edges: Value) {
        let thread = draw::drawing_thread(&space(), &self.key).expect("a drawing is open");
        let args = json!({
            "summary": "A small Rust app with sign-in and a database.",
            "parts": [
                {"id": "app", "name": "The app", "does": "Starts everything", "icon": "box", "where": "inside", "rank": 0, "order": 0, "paths": ["src/main.rs"]},
                {"id": "signin", "name": "Sign-in", "does": "Checks who you are", "icon": "key", "where": "inside", "rank": 1, "order": 0, "paths": ["src/auth/"]},
                {"id": "data", "name": "Saved data", "does": "Keeps the tables", "icon": "database", "where": "inside", "rank": 1, "order": 1, "paths": ["migrations/"]},
                {"id": "ci", "name": "Checks", "does": "Runs the tests on every push", "icon": "check", "where": "inside", "rank": 2, "order": 0, "paths": [".github/"]},
                {"id": "github", "name": "GitHub", "where": "outside", "rank": 0, "order": 0}
            ],
            "edges": edges,
            "from": ["folders", "README.md"],
        });
        let (line, is_error) = draw::call(&self.state, &thread, draw::SAVE_TOOL, &args).await;
        assert!(!is_error, "{line}");
        draw::after_turn(&self.state, &thread, None).await;
    }

    async fn map(&self) -> Value {
        let (status, body) = call(&self.app, "GET", &uri(&format!("dev/map{}", self.q)), None).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        body["map"].clone()
    }

    fn card_id(&self) -> String {
        draw::card_id(&self.key)
    }

    async fn view(&self) -> cards::MapView {
        cards::view_for(&self.state, &space(), &self.key).await.expect("a drawn map")
    }

    /// A pending card of `kind` for PR `pr` touching `files`.
    async fn card(&self, kind: &str, pr: u64, files: &[&str]) -> (DevCardRow, DevFacts) {
        let facts: DevFacts = serde_json::from_value(json!({
            "repo": self.key, "kind": kind, "pr": pr, "title": format!("Change {pr}"), "body": "",
            "head_sha": format!("{pr:0>40}"), "base_branch": "main", "merged_at": null, "merged_by": null,
            "author": {"login": null, "name": "Oleks", "email": null, "bot": null},
            "files": files.iter().map(|f| json!({"path": f, "status": "modified", "additions": 1, "deletions": 0, "patch": null, "previous_path": null})).collect::<Vec<_>>(),
            "cut": null, "checks": [], "ci": "none", "task": null, "first_edit_files": [],
            "head_branch": format!("change-{pr}"),
        }))
        .unwrap();
        let row = self.state.db.insert_dev_card_in(&space(), &self.key, kind, &format!("pr:{pr}"), &facts.head_sha, &serde_json::to_string(&facts).unwrap()).await.unwrap().unwrap();
        (row, facts)
    }

    /// Builds a landed card's touched with `proposal` as its writer's, and stores it on the card.
    async fn land(&self, pr: u64, proposal: Option<Proposal>) -> (DevCardRow, Value) {
        let (row, facts) = self.card(LANDED, pr, &["src/auth/login.rs"]).await;
        let view = self.view().await;
        let t = cards::landed_touched(&self.state, &row, &facts, &view, proposal.as_ref(), Some(&self.lead.id)).await;
        let card = json!({"kind": "landed", "pr": pr, "touched": t});
        self.state.db.set_dev_card(&row.id, READY, Some(&card.to_string())).await.unwrap();
        (row, t)
    }
}

#[tokio::test]
async fn a_landed_arrow_writes_one_applied_update_and_undo_puts_the_map_back() {
    let w = World::drawn("you/undo").await;
    let before = w.map().await;
    let mut rx = w.state.event_sender.subscribe();

    let adds = Proposal { added_edges: vec![edge("signin", "github", Some("oauth"))], ..Default::default() };
    let (row, t) = w.land(41, Some(adds.clone())).await;
    let mu = &t["map_update"];
    assert_eq!((mu["status"].as_str(), mu["change_id"].as_str(), mu["by_bot_id"].as_str()), (Some("applied"), Some("pr_41"), Some(w.lead.id.as_str())));
    assert_eq!(mu["line"], json!("The map now shows Sign-in → GitHub (oauth)."));
    assert_eq!(mu["added_edges"], json!([{"from": "signin", "to": "github", "label": "oauth", "kind": "calls"}]));
    assert_eq!((mu["added_parts"].clone(), mu["removed_parts"].clone(), mu["removed_edges"].clone(), mu["undone"].clone()), (json!([]), json!([]), json!([]), json!(false)));
    assert!(mu["id"].as_str().unwrap().starts_with("mu_"));
    assert_eq!(t["new_edges"], mu["added_edges"]);
    assert_eq!(t["parts"], json!([{"id": "signin", "files": 1, "in_plan": true}]));
    assert_eq!((t["ticket_parts"].clone(), t["map_disagrees"].clone()), (Value::Null, Value::Null));

    // One entry on the map, the same object as the card's; the arrow is drawn; stale stays null
    let map = w.map().await;
    let updates = map["updates"].as_array().unwrap();
    assert_eq!(updates.len(), 1);
    assert_eq!(&updates[0], mu);
    assert_eq!(updates[0]["card_id"], json!(row.id));
    assert!(map["edges"].as_array().unwrap().contains(&json!({"from": "signin", "to": "github", "label": "oauth", "kind": "calls"})));
    assert_eq!(map["stale"], Value::Null);
    assert_eq!(map["drawn"], before["drawn"], "an update is not a drawing");
    assert_eq!(events(&mut rx), vec![(w.card_id(), "map".into(), "ready".into())]);

    // The same card built again gives back the same entry, not a second one
    let view = w.view().await;
    let facts: DevFacts = serde_json::from_str(&row.facts).unwrap();
    let again = cards::landed_touched(&w.state, &row, &facts, &view, Some(&adds), Some(&w.lead.id)).await;
    assert_eq!(again["map_update"], *mu);
    assert_eq!(w.map().await["updates"].as_array().unwrap().len(), 1);

    // Undo is the person's: a bot's token gets 403 and changes nothing
    let id = mu["id"].as_str().unwrap();
    let undo = uri(&format!("dev/map/updates/{id}/undo{}", w.q));
    let bearer = turn_token(&w.state, &w.lead).await;
    assert_eq!(call(&w.app, "POST", &undo, Some(&bearer)).await.0, StatusCode::FORBIDDEN);
    assert_eq!(w.map().await["updates"][0]["undone"], json!(false));
    assert_eq!(call(&w.app, "POST", &uri(&format!("dev/map/updates/{id}/undo?repo=nobody%2Felse")), None).await.0, StatusCode::NOT_FOUND);
    assert_eq!(call(&w.app, "POST", &uri(&format!("dev/map/updates/mu_nothing/undo{}", w.q)), None).await.0, StatusCode::NOT_FOUND);
    events(&mut rx);

    // The person's Undo: the parts and arrows from before, the entry undone, the card told
    let (status, body) = call(&w.app, "POST", &undo, None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let map = &body["map"];
    assert_eq!((map["parts"].clone(), map["edges"].clone()), (before["parts"].clone(), before["edges"].clone()));
    assert_eq!(map["updates"][0]["undone"], json!(true));
    assert!(map["updates"][0]["undone_at"].is_string());
    let card: Value = serde_json::from_str(&w.state.db.dev_card(&row.id).await.unwrap().unwrap().card.unwrap()).unwrap();
    assert_eq!(card["touched"]["map_update"]["undone"], json!(true));
    assert_eq!(events(&mut rx), vec![(w.card_id(), "map".into(), "ready".into()), (row.id.clone(), "landed".into(), READY.into())]);
    // A second Undo answers the same map and changes nothing; with no `?repo=` it is the space's
    // only repo, as on the other Map routes (#1632)
    let (status, again) = call(&w.app, "POST", &uri(&format!("dev/map/updates/{id}/undo")), None).await;
    assert_eq!((status, &again), (StatusCode::OK, &body));
}

#[tokio::test]
async fn a_failing_update_sets_failed_and_stale_and_keeps_the_last_good_map() {
    let w = World::drawn("you/fail").await;
    let before = w.map().await;
    let mut rx = w.state.event_sender.subscribe();
    let bad = Proposal { added_edges: vec![edge("signin", "ghost", None)], ..Default::default() };
    let (_, t) = w.land(42, Some(bad)).await;
    let mu = &t["map_update"];
    assert_eq!((mu["status"].as_str(), mu["id"].clone(), mu["line"].as_str()), (Some("failed"), Value::Null, Some("Couldn't update the map after this change.")));
    assert!(mu["why"].as_str().unwrap().contains("ghost"), "{mu}");
    assert_eq!(t["new_edges"], json!([]));
    let map = w.map().await;
    assert_eq!((map["stale"]["kind"].as_str(), map["stale"]["change_id"].as_str()), (Some("update_failed"), Some("pr_42")));
    assert_eq!((map["parts"].clone(), map["edges"].clone(), map["updates"].clone()), (before["parts"].clone(), before["edges"].clone(), json!([])));
    assert_eq!(events(&mut rx), vec![(w.card_id(), "map".into(), "failed".into())]);

    // Nothing to change, or no writer: none, and stale is left as it is
    let (_, t) = w.land(43, Some(Proposal::default())).await;
    assert_eq!(t["map_update"]["status"], json!("none"));
    assert_eq!(w.map().await["stale"]["change_id"], json!("pr_42"));
    // No writer: none; it is the third landed change, so a redraw starts and fixes the map
    let (_, t) = w.land(44, None).await;
    assert_eq!(t["map_update"]["status"], json!("none"));
    assert_eq!(w.map().await["stale"]["kind"], json!("drawing"));
}

#[tokio::test]
async fn the_third_landed_change_starts_one_redraw_not_two() {
    let w = World::drawn("you/redraw").await;
    let mut rx = w.state.event_sender.subscribe();
    w.land(1, None).await;
    w.land(2, None).await;
    assert_eq!(draw::drawing_thread(&space(), &w.key), None, "two landed changes don't redraw");
    assert_eq!(events(&mut rx), vec![]);

    w.land(3, None).await;
    let thread = draw::drawing_thread(&space(), &w.key).expect("the third starts a redraw");
    let session = draw::peek(&thread).unwrap();
    assert_eq!((session.reason.as_str(), session.kwant_id.as_str()), ("auto_redraw", w.lead.id.as_str()));
    assert_eq!(session.after_changes, ["pr_1", "pr_2", "pr_3"]);
    let map = w.map().await;
    assert_eq!(map["stale"]["kind"], json!("drawing"));
    assert_eq!(map["drawn"]["reason"], json!("first"), "the last good drawing stays until the redraw saves");
    assert_eq!(events(&mut rx), vec![(w.card_id(), "map".into(), "drawing".into())]);

    // A fourth while it runs: no second drawing
    w.land(4, None).await;
    assert_eq!(draw::drawing_thread(&space(), &w.key), Some(thread.clone()));
    assert_eq!(events(&mut rx), vec![]);

    // The redraw saves: drawn says why and after which changes; updates start over
    w.save(json!([{"from": "app", "to": "signin", "kind": "calls"}])).await;
    let map = w.map().await;
    assert_eq!((map["drawn"]["reason"].clone(), map["drawn"]["after_changes"].clone()), (json!("auto_redraw"), json!(["pr_1", "pr_2", "pr_3"])));
    assert_eq!((map["stale"].clone(), map["updates"].clone()), (Value::Null, json!([])));
}

#[tokio::test]
async fn map_disagrees_stays_on_the_review_card_and_nothing_changes_before_landing() {
    let w = World::drawn("you/review").await;
    let before = w.map().await;
    let mut rx = w.state.event_sender.subscribe();
    let (row, facts) = w.card(REVIEW, 9, &["src/auth/login.rs", "README.md"]).await;
    let said = Proposal {
        added_edges: vec![edge("signin", "github", None)],
        disagrees: Some("Sign-in now calls GitHub directly. On the map, only Checks talks to GitHub.".into()),
        ..Default::default()
    };
    let t = cards::review_touched(&w.state, &row, &facts, &w.view().await, Some(&said)).await;
    assert_eq!(t["map_disagrees"], json!("Sign-in now calls GitHub directly. On the map, only Checks talks to GitHub."));
    assert_eq!(t["new_edges"], json!([{"from": "signin", "to": "github", "label": null, "kind": "calls"}]));
    assert_eq!(t["change_id"], json!("pr_9"));
    assert_eq!(t["other"], json!({"files": 1, "files_list": ["README.md"]}));
    assert!(t.get("map_update").is_none(), "only a landed card has map_update");
    assert_eq!(w.map().await, before, "the map is unchanged before landing");
    assert_eq!(events(&mut rx), vec![]);

    // The same change landing: the writer's arrow is applied; the disagreement is not carried over
    let (_, landed) = w.land(9, Some(Proposal { disagrees: None, ..said })).await;
    assert_eq!(landed["map_disagrees"], Value::Null);
    assert_eq!(landed["map_update"]["status"], json!("applied"));
}
