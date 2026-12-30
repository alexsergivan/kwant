//! df7 framework-detect over HTTP: a team folder with `_bmad/` gets a BMad Method offer on the Dev
//! mode reply; "Use" sets that team's Framework and returns the previous one for Undo; "Keep kwant
//! default" dismisses it for that repo + Framework. Both are the person's: a bot's turn token gets
//! a 403 and changes nothing. A change already started keeps its own Framework.
//!
//! The team folders are throwaway `git init`s with no remote: nothing here touches the network.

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
        framework_changes::{NewChange, StepState},
        models::{Kwant, NewKwant, NewTeam},
        spaces::SpaceId,
        Database,
    },
    router::LayaRouter,
    server::{
        auth::{ApiToken, Require},
        continuity::{SelfScope, TurnOrigin},
        create_router, mcp_runtime, AppState,
    },
    teams::methods,
    tools::ToolRunner,
};
use serde_json::{json, Value};
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tempfile::{tempdir, TempDir};
use tower::ServiceExt;

const TOKEN: &str = "framework-offers-test-token-0123456789abcdef";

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

/// `method` `uri` from this machine, with an optional JSON body and bearer.
async fn call(app: &Router, method: &str, uri: &str, body: Option<Value>, bearer: Option<&str>) -> (StatusCode, Value) {
    let peer: SocketAddr = "127.0.0.1:40000".parse().unwrap();
    let mut b = Request::builder().method(method).uri(uri).header("host", "127.0.0.1:8799");
    if body.is_some() {
        b = b.header("content-type", "application/json");
    }
    if let Some(t) = bearer {
        b = b.header("authorization", format!("Bearer {t}"));
    }
    let mut req = b.body(body.map_or_else(Body::empty, |v| Body::from(v.to_string()))).unwrap();
    req.extensions_mut().insert(ConnectInfo(peer));
    let res = app.clone().oneshot(req).await.unwrap();
    let status = res.status();
    let bytes = to_bytes(res.into_body(), 1 << 20).await.unwrap();
    (status, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
}

/// A live turn token for `bot`, as its own tools get it.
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
    let out = std::process::Command::new("git").arg("-C").arg(dir).args(args).env("GIT_CONFIG_NOSYSTEM", "1").output().unwrap();
    assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
}

/// A git folder `name` under `root` with no remote; `marker` makes that folder in it.
fn folder(root: &Path, name: &str, marker: Option<&str>) -> PathBuf {
    let d = root.join(name);
    std::fs::create_dir_all(&d).unwrap();
    git(&d, &["init", "-q", "-b", "main"]);
    if let Some(m) = marker {
        std::fs::create_dir_all(d.join(m)).unwrap();
        // Something inside it, which kwant never reads
        std::fs::write(d.join(m).join("config.yaml"), "secret: never-read\n").unwrap();
    }
    d
}

async fn team(state: &AppState, name: &str, lead: &Kwant, dir: &Path) -> String {
    let t = NewTeam {
        name: name.into(),
        description: None,
        icon: None,
        lead_kwant_id: lead.id.clone(),
        member_kwants: vec![lead.id.clone()],
        workspace_path: Some(dir.to_string_lossy().to_string()),
        repo_url: None,
    };
    state.db.create_team(&SpaceId::default_space(), &t).await.unwrap().id
}

fn space_uri(tail: &str) -> String {
    format!("/api/spaces/{}/{tail}", SpaceId::default_space().as_str())
}

async fn offers(app: &Router) -> Vec<Value> {
    let (s, v) = call(app, "GET", &space_uri("dev_mode"), None, None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    v["framework_offers"].as_array().unwrap_or_else(|| panic!("no framework_offers: {v}")).clone()
}

#[tokio::test]
async fn a_bmad_folder_is_offered_used_with_undo_and_dismissed_by_the_person_only() {
    let (app, state, tmp) = setup().await;
    let repos = tmp.path().join("repos");
    let lead = bot(&state, "Otto").await;
    let other = bot(&state, "Mo").await;
    let web_dir = folder(&repos, "web", Some("_bmad"));
    let web = team(&state, "Web", &lead, &web_dir).await;
    // A placeholder's marker and no marker: never offered. The placeholder comes from the
    // built-ins (one goes live with each adapter), and once none is left a marker nobody uses.
    let placeholder = methods::builtin().iter().find(|m| !m.available && m.detect.iter().any(|d| d.ends_with('/')));
    let specs_marker = placeholder.map_or(".not-a-framework/", |m| m.detect.iter().find(|d| d.ends_with('/')).unwrap().as_str());
    let specs = team(&state, "Specs", &other, &folder(&repos, "specs", Some(specs_marker))).await;
    let plain = team(&state, "Plain", &other, &folder(&repos, "plain", None)).await;

    // Found in Web's folder: one line for Web, worded from the reply alone
    let got = offers(&app).await;
    assert_eq!(
        got,
        [json!({
            "key": "local:web",
            "repo": "web",
            "team_id": web,
            "team": "Web",
            "team_ids": [web],
            "framework_id": "bmad",
            "framework_name": "BMad Method",
            "marker": "_bmad/",
            "offered": true,
        })]
    );
    let (_, v) = call(&app, "GET", &space_uri("dev_mode"), None, None).await;
    let real = std::fs::canonicalize(&web_dir).unwrap().to_string_lossy().to_string();
    assert!(!v.to_string().contains(&real), "a folder path reached the reply: {v}");
    assert!(!v.to_string().contains("never-read"), "a file inside the marker was read: {v}");

    // A change Web already started keeps its Framework, whatever happens next
    let change = state
        .db
        .create_framework_change(&NewChange {
            team_id: web.clone(),
            lead_bot_id: lead.id.clone(),
            context_id: "ctx-web".into(),
            message_id: None,
            title: "Add a cache".into(),
            framework_id: "kwant".into(),
            stop_mode: "before_build".into(),
            path: "all".into(),
            path_by: "person".into(),
            fallback_reason: None,
            steps: vec![StepState { id: "plan".into(), status: "now".into(), file_path: None, since: None }],
        })
        .await
        .unwrap();

    // A bot's turn token can't use or dismiss it, and nothing changes
    let token = turn_token(&state, &lead).await;
    let use_body = json!({"team_id": web, "framework_id": "bmad"});
    let (s, v) = call(&app, "POST", &space_uri("dev/framework-offers/use"), Some(use_body.clone()), Some(&token)).await;
    assert_eq!(s, StatusCode::FORBIDDEN, "{v}");
    let (s, v) = call(&app, "POST", &space_uri("dev/framework-offers/dismiss"), Some(json!({"repo": "local:web", "framework_id": "bmad"})), Some(&token)).await;
    assert_eq!(s, StatusCode::FORBIDDEN, "{v}");
    assert_eq!(state.db.team_framework(&web).await.unwrap().unwrap().framework_id, "kwant");
    assert!(state.db.dismissed_framework_offers(SpaceId::default_space().as_str()).await.unwrap().is_empty());
    assert_eq!(offers(&app).await[0]["offered"], true);

    // Bad asks get plain errors and change nothing
    let mut bad = vec![
        (json!({"team_id": web, "framework_id": "nope"}), StatusCode::BAD_REQUEST, "bad_request"),
        (json!({"team_id": "no-such-team", "framework_id": "bmad"}), StatusCode::NOT_FOUND, "not_found"),
        // Plain's folder has no marker: this route only takes an offer
        (json!({"team_id": plain, "framework_id": "bmad"}), StatusCode::CONFLICT, "no_offer"),
        (json!({"team_id": specs, "framework_id": "bmad"}), StatusCode::CONFLICT, "no_offer"),
        (json!({"team_id": web}), StatusCode::BAD_REQUEST, "bad_request"),
    ];
    // A Framework that isn't available yet can't be used either
    if let Some(m) = placeholder {
        bad.push((json!({"team_id": web, "framework_id": m.id}), StatusCode::BAD_REQUEST, "bad_request"));
    }
    for (body, status, code) in bad {
        let (s, v) = call(&app, "POST", &space_uri("dev/framework-offers/use"), Some(body.clone()), None).await;
        assert_eq!((s, v["code"].as_str()), (status, Some(code)), "{body}: {v}");
    }
    for id in [&web, &plain, &specs] {
        assert_eq!(state.db.team_framework(id).await.unwrap().unwrap().framework_id, "kwant");
    }

    // Use: Web is on BMad Method now; the reply has the old one for Undo and the line goes quiet
    let (s, v) = call(&app, "POST", &space_uri("dev/framework-offers/use"), Some(use_body), None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(
        (v["team_id"].clone(), v["team"].clone(), v["framework_id"].clone(), v["stop_mode"].clone(), v["previous_framework_id"].clone()),
        (json!(web), json!("Web"), json!("bmad"), json!("before_build"), json!("kwant")),
        "{v}"
    );
    assert_eq!(v["framework_offers"][0]["offered"], false, "{v}");
    assert_eq!(state.db.team_framework(&web).await.unwrap().unwrap().framework_id, "bmad");
    assert_eq!(offers(&app).await[0]["offered"], false);
    let kept = state.db.framework_change(&change.change_id).await.unwrap().unwrap();
    assert_eq!((kept.framework_id.as_str(), kept.steps.clone()), ("kwant", change.steps.clone()), "a started change keeps its Framework");

    // Undo puts the old one back through the team PUT; the line is back too
    let (s, v) = call(&app, "PUT", &format!("/api/teams/{web}/framework"), Some(json!({"framework_id": "kwant"})), None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(offers(&app).await[0]["offered"], true);

    // Keep kwant default: dismissed for this repo + Framework, by key or by repo name
    let (s, v) = call(&app, "POST", &space_uri("dev/framework-offers/dismiss"), Some(json!({"repo": "acme/none", "framework_id": "bmad"})), None).await;
    assert_eq!((s, v["code"].as_str()), (StatusCode::NOT_FOUND, Some("not_found")), "{v}");
    let (s, v) = call(&app, "POST", &space_uri("dev/framework-offers/dismiss"), Some(json!({"repo": "local:web", "framework_id": "spec-kit"})), None).await;
    assert_eq!(s, StatusCode::NOT_FOUND, "a Framework not found there: {v}");
    let (s, v) = call(&app, "POST", &space_uri("dev/framework-offers/dismiss"), Some(json!({"repo": "Web", "framework_id": "bmad"})), None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["dismissed"], json!({"key": "local:web", "framework_id": "bmad"}), "{v}");
    assert_eq!(v["framework_offers"][0]["offered"], false, "{v}");
    assert_eq!(offers(&app).await[0]["offered"], false, "it stays dismissed");
    assert_eq!(state.db.team_framework(&web).await.unwrap().unwrap().framework_id, "kwant", "dismissing changes no team");
    // Twice is once
    let (s, _) = call(&app, "POST", &space_uri("dev/framework-offers/dismiss"), Some(json!({"repo": "local:web", "framework_id": "bmad"})), None).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(state.db.dismissed_framework_offers(SpaceId::default_space().as_str()).await.unwrap().len(), 1);
}

#[tokio::test]
async fn two_teams_on_one_folder_get_one_line_with_no_team_picked() {
    let (app, state, tmp) = setup().await;
    let lead = bot(&state, "Otto").await;
    let mo = bot(&state, "Mo").await;
    let dir = folder(&tmp.path().join("repos"), "shop", Some("_bmad"));
    let web = team(&state, "Web", &lead, &dir).await;
    let platform = team(&state, "Platform", &mo, &dir).await;

    let got = offers(&app).await;
    assert_eq!(got.len(), 1, "{got:?}");
    assert_eq!((got[0]["team_id"].clone(), got[0]["team"].clone(), got[0]["team_ids"].clone()), (Value::Null, Value::Null, json!([web, platform])));
    assert_eq!(got[0]["offered"], true);
    // The person picks a team in the sheet: use takes either one
    let (s, v) = call(&app, "POST", &space_uri("dev/framework-offers/use"), Some(json!({"team_id": platform, "framework_id": "bmad"})), None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["previous_framework_id"], "kwant");
    // Web is still on kwant default, so the line stays for it
    assert_eq!(offers(&app).await[0]["offered"], true);
    let (s, _) = call(&app, "POST", &space_uri("dev/framework-offers/use"), Some(json!({"team_id": web, "framework_id": "bmad"})), None).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(offers(&app).await[0]["offered"], false);
}
