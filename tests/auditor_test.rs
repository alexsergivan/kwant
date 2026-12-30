//! The Swarm Auditor (Phase D2): which tasks get audited, who challenges, the caps, the two tool
//! calls, and that an audit never verifies, fails or moves a task. On by default; a routine run with
//! no check of its own earns its audit (14a).
//! Contract: docs/mission-control.md §18.

use axum::{
    body::{to_bytes, Body},
    http::{Request, StatusCode},
    Router,
};
use kwnt::{
    broker::PermissionBroker,
    config::Config,
    db::{
        missions::{NewCheck, NewEvidence, NewMission, NewTask, Task, TaskChange},
        models::{Kwant, NewKwant},
        performance::NewObservation,
        spaces::{SpaceId, DEFAULT_SPACE_ID},
        threads::NewDelegation,
        Database,
    },
    router::LayaRouter,
    server::{
        continuity::{SelfScope, SelfToolsApprover, TurnOrigin},
        create_router, mcp_runtime,
        missions::auditor,
        turns::ActiveTurn,
        AppState,
    },
    tools::ToolRunner,
};
use kwnt::mcp::{ApprovalOutcome, FixedApprover, ToolApprovalRequest, ToolApprover, SELF_SERVER_NAME};
use serde_json::{json, Value};
use std::time::Duration;
use tempfile::{tempdir, TempDir};
use tower::ServiceExt;

struct Env {
    app: Router,
    state: AppState,
    general: String,
    _tmp: TempDir,
}

async fn setup() -> Env {
    let tmp = tempdir().unwrap();
    let data = tmp.path().join("data");
    let db = Database::init(&data).await.unwrap();
    // These chains predate keep-going turns; a stalled lead isn't nudged here.
    db.set_setting("keep_going_turns", "0").await.unwrap();
    let config = Config {
        data_dir: data.clone(),
        laya_url: "http://127.0.0.1:9".into(),
        browser_cdp_url: Some("http://127.0.0.1:9".into()),
        ..Config::default()
    };
    let state = AppState::new(
        config.clone(),
        db,
        ToolRunner::new(data.join("workspace")),
        PermissionBroker::new(),
        LayaRouter::new(config.laya_url.clone()),
    );
    let space = SpaceId::default_space();
    let general = state.db.list_channels(&space).await.unwrap().into_iter().find(|c| c.name == "general").unwrap().id;
    let e = Env { app: create_router(state.clone()), state, general, _tmp: tmp };
    let (status, v) = call(&e.app, "POST", "/api/settings", None, Some(json!({"mission_board": true}))).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    e
}

async fn call(app: &Router, method: &str, uri: &str, auth: Option<&str>, body: Option<Value>) -> (StatusCode, Value) {
    let mut req = Request::builder().method(method).uri(uri).header("content-type", "application/json");
    if let Some(token) = auth {
        req = req.header("authorization", format!("Bearer {token}"));
    }
    let body = body.map(|b| Body::from(b.to_string())).unwrap_or_else(Body::empty);
    let resp = app.clone().oneshot(req.body(body).unwrap()).await.unwrap();
    let status = resp.status();
    let bytes = to_bytes(resp.into_body(), usize::MAX).await.unwrap();
    (status, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
}

async fn person(e: &Env, method: &str, uri: &str, body: Option<Value>) -> Value {
    let (status, v) = call(&e.app, method, uri, None, body).await;
    assert!(status.is_success(), "{method} {uri}: {status} {v}");
    v
}

async fn auditor_on(e: &Env, cap: i64) {
    person(e, "POST", "/api/settings", Some(json!({"auditor": "on", "auditor_daily_cap": cap}))).await;
}

/// A bot of the default space that never runs a turn here (the tests that open an audit don't
/// drive it).
async fn bot(e: &Env, name: &str) -> Kwant {
    let input = NewKwant {
        name: name.into(),
        title: "Tester".into(),
        persona_prompt: String::new(),
        soul: String::new(),
        avatar_sprite: "s".into(),
        driver_type: "cli".into(),
        preferred_model: "claude".into(),
    };
    e.state.db.create_kwant(&SpaceId::default_space(), &input).await.unwrap()
}

async fn task_in(e: &Env, space: &str, owner: Option<&Kwant>, priority: i64, state: &str) -> Task {
    let t = NewTask {
        title: "Ship the export".into(),
        acceptance: "The export file opens".into(),
        state: state.into(),
        priority,
        owner_kwant_id: owner.map(|k| k.id.clone()),
        budget_tokens: 0,
        max_attempts: 3,
        source_kind: "person".into(),
        created_by: "person".into(),
        ..Default::default()
    };
    e.state.db.create_task(&SpaceId::new(space), &t).await.unwrap()
}

async fn task(e: &Env, owner: Option<&Kwant>, priority: i64, state: &str) -> Task {
    task_in(e, DEFAULT_SPACE_ID, owner, priority, state).await
}

/// A check the person added (it counts, and isn't the owner's).
async fn person_check(e: &Env, t: &Task) {
    e.state
        .db
        .add_check(&NewCheck {
            task_id: t.id.clone(),
            kind: "file_exists".into(),
            spec: json!({"path": "out.csv"}),
            required: true,
            approved: true,
            requested_by: "person".into(),
            approved_by: Some("person".into()),
        })
        .await
        .unwrap();
}

/// `bot` verified `n` tasks of class `general` (Performance Market rows).
async fn verified(e: &Env, bot: &Kwant, n: usize) {
    verified_in(e, bot, n, "general").await
}

async fn verified_in(e: &Env, bot: &Kwant, n: usize, class: &str) {
    for i in 0..n {
        let o = NewObservation {
            task_id: format!("obs-{}-{class}-{i}", bot.id),
            space_id: bot.space_id.clone(),
            mission_id: None,
            task_class: class.into(),
            kwant_id: bot.id.clone(),
            engine: "cli".into(),
            model: "m".into(),
            started_at: None,
            finished_at: chrono::Utc::now(),
            latency_ms: 0,
            runs: 1,
            fresh_tokens: 0,
            cost_usd: None,
            result: "verified",
            approvals: 0,
            check_approvals: 0,
            unblocks: 0,
            retries: 0,
            autofix_attempts: 0,
        };
        e.state.db.store_observation(&o, "live").await.unwrap();
    }
}

/// A turn token for `bot` with its own tools.
async fn token(e: &Env, bot: &Kwant) -> String {
    let turn_id = format!("t-{}", uuid::Uuid::new_v4());
    let origin = TurnOrigin { channel_id: Some(e.general.clone()), ..Default::default() };
    let scope = SelfScope {
        kwant_id: bot.id.clone(),
        kwant_name: bot.name.clone(),
        origin: Some(origin),
        turn_id: Some(turn_id.clone()),
        ..Default::default()
    };
    mcp_runtime::prepare_turn_with_self(&e.state, bot, Some(turn_id), None, Some(scope)).await.unwrap().1
}

async fn tool(e: &Env, bot: &Kwant, name: &str, args: Value) -> (Value, bool, String) {
    let t = token(e, bot).await;
    let rpc = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": name, "arguments": args}});
    let (status, v) = call(&e.app, "POST", "/api/mcp/self", Some(&t), Some(rpc)).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    let text = v["result"]["content"][0]["text"].as_str().unwrap_or("").to_string();
    (serde_json::from_str(&text).unwrap_or(Value::Null), v["result"]["isError"].as_bool().unwrap_or(false), text)
}

async fn events(e: &Env, tid: &str) -> Vec<String> {
    e.state.db.task_events(tid, 200).await.unwrap().into_iter().map(|ev| ev.kind).collect()
}

/// Task state and checks, which an audit must never change.
async fn verification(e: &Env, tid: &str) -> (String, Vec<(String, String)>) {
    let t = e.state.db.get_task(tid).await.unwrap().unwrap();
    let checks = e.state.db.list_checks(tid).await.unwrap().into_iter().map(|c| (c.id, c.status)).collect();
    (t.state, checks)
}

/// An audit of `t` waiting for its challenge, opened without running any turn.
async fn open_audit(e: &Env, t: &Task) -> kwnt::db::auditor::Audit {
    let a = auditor::start(&e.state, t, "manual").await.unwrap();
    assert!(e.state.db.move_audit(&a.id, "queued", "challenge", None).await.unwrap());
    a
}

#[tokio::test]
async fn the_auditor_is_on_by_default_and_a_saved_off_holds_it() {
    let e = setup().await;
    let s = person(&e, "GET", "/api/settings", None).await;
    assert_eq!((s["auditor"].as_str(), s["auditor_daily_cap"].as_i64()), (Some("on"), Some(5)), "{s}");
    assert!(auditor::enabled(&e.state).await);
    person(&e, "POST", "/api/settings", Some(json!({"auditor": "off"}))).await;
    assert_eq!(person(&e, "GET", "/api/settings", None).await["auditor"], "off");
    let (owner, other) = (bot(&e, "Owner").await, bot(&e, "Other").await);

    // A high-impact task reaching review gets no audit while it is off
    let t = task(&e, Some(&owner), 3, "ready").await;
    let claim = tool(&e, &owner, "task_claim", json!({"task_id": t.id})).await;
    assert!(!claim.1, "{}", claim.2);
    let moved = tool(&e, &owner, "task_update", json!({"task_id": t.id, "status": "review"})).await;
    assert!(!moved.1, "{}", moved.2);
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(e.state.db.audits_of(&t.id).await.unwrap().is_empty());
    assert!(!events(&e, &t.id).await.iter().any(|k| k.starts_with("audit")));

    // The person can't start one, and the tools refuse
    let (status, v) = call(&e.app, "POST", &format!("/api/tasks/{}/audit", t.id), None, None).await;
    assert_eq!(status, StatusCode::CONFLICT, "{v}");
    let a = e.state.db.create_audit(&t.id, DEFAULT_SPACE_ID, 1, "manual", &other.id, &owner.id).await.unwrap().unwrap();
    e.state.db.move_audit(&a.id, "queued", "challenge", None).await.unwrap();
    let (_, err, text) = tool(&e, &other, "audit_challenge", json!({"audit_id": a.id, "risks": []})).await;
    assert!(err && text.contains("off"), "{text}");
    // Reading still works
    let r = person(&e, "GET", &format!("/api/tasks/{}/risks", t.id), None).await;
    assert_eq!(r["audits"].as_array().unwrap().len(), 1, "{r}");
}

#[tokio::test]
async fn high_impact_or_unchecked_tasks_trigger_an_audit() {
    let e = setup().await;
    let owner = bot(&e, "Owner").await;
    let high = task(&e, Some(&owner), 2, "review").await;
    assert_eq!(auditor::trigger_of(&high, &[]), Some("high_impact"));
    person_check(&e, &high).await;
    let checks = e.state.db.list_checks(&high.id).await.unwrap();
    assert_eq!(auditor::trigger_of(&high, &checks), Some("high_impact"), "high impact even with a check");

    let low = task(&e, Some(&owner), 0, "review").await;
    assert_eq!(auditor::trigger_of(&low, &[]), Some("low_confidence"), "nothing outside will check it");
    person_check(&e, &low).await;
    let checks = e.state.db.list_checks(&low.id).await.unwrap();
    assert_eq!(auditor::trigger_of(&low, &checks), None, "a normal task with a check that counts");

    // The owner's own check doesn't count for confidence
    let own = task(&e, Some(&owner), 1, "review").await;
    let mine = e
        .state
        .db
        .add_check(&NewCheck {
            task_id: own.id.clone(),
            kind: "file_exists".into(),
            spec: json!({"path": "x"}),
            required: true,
            approved: true,
            requested_by: owner.id.clone(),
            approved_by: Some("auto".into()),
        })
        .await
        .unwrap();
    assert_eq!(auditor::trigger_of(&own, &[mine]), Some("low_confidence"));

    // Nobody owns it: nobody to answer, no audit
    let orphan = task(&e, None, 3, "review").await;
    assert_eq!(auditor::trigger_of(&orphan, &[]), None);
}

#[tokio::test]
async fn the_challenger_is_never_the_owner_or_its_lead_loop() {
    let e = setup().await;
    let (owner, lead, handoff) = (bot(&e, "Owner").await, bot(&e, "Lead").await, bot(&e, "Handoff").await);
    let (expert, fresh) = (bot(&e, "Expert").await, bot(&e, "Fresh").await);

    let mission = e
        .state
        .db
        .create_mission(
            &SpaceId::default_space(),
            &NewMission {
                title: "M".into(),
                goal: "G".into(),
                status: "active".into(),
                lead_kwant_id: lead.id.clone(),
                workspace_path: e._tmp.path().join("m").to_string_lossy().into(),
                created_by: "person".into(),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    let (_, d) = e
        .state
        .db
        .create_delegation(&NewDelegation {
            lead_kwant_id: handoff.id.clone(),
            specialist_kwant_id: owner.id.clone(),
            origin_channel_id: Some(e.general.clone()),
            origin_kwant_id: None,
            origin_thread_id: None,
            team_id: None,
            task: "do it".into(),
            title: "do it".into(),
            continue_lead: false,
            depth: 1,
            follow_up_at: None,
        })
        .await
        .unwrap();
    let t = e
        .state
        .db
        .create_task(
            &SpaceId::default_space(),
            &NewTask {
                mission_id: Some(mission.id.clone()),
                title: "T".into(),
                state: "review".into(),
                priority: 2,
                owner_kwant_id: Some(owner.id.clone()),
                max_attempts: 3,
                source_kind: "delegation".into(),
                source_id: Some(d.id.clone()),
                created_by: "person".into(),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    let out = auditor::excluded(&e.state, &t).await;
    for k in [&owner, &lead, &handoff] {
        assert!(out.contains(&k.id), "{} must be excluded: {out:?}", k.name);
    }

    // Most verified in the class wins, whatever the name
    verified(&e, &owner, 9).await;
    verified(&e, &lead, 9).await;
    verified(&e, &handoff, 9).await;
    verified(&e, &expert, 3).await;
    verified(&e, &fresh, 2).await;
    assert_eq!(auditor::pick_challenger(&e.state, &t).await.unwrap().id, expert.id);

    // Equal records: the one that challenged least this week
    verified(&e, &fresh, 3).await;
    let other = task(&e, Some(&owner), 2, "review").await;
    e.state.db.create_audit(&other.id, DEFAULT_SPACE_ID, other.attempts, "manual", &expert.id, &owner.id).await.unwrap().unwrap();
    assert_eq!(auditor::pick_challenger(&e.state, &t).await.unwrap().id, fresh.id);
}

#[tokio::test]
async fn one_audit_per_attempt_and_a_daily_cap() {
    let e = setup().await;
    let (owner, _other) = (bot(&e, "Owner").await, bot(&e, "Other").await);
    auditor_on(&e, 2).await;
    let t = task(&e, Some(&owner), 2, "review").await;
    let a = auditor::start(&e.state, &t, "high_impact").await.unwrap();
    assert_eq!((a.status.as_str(), a.attempt, a.owner_kwant_id.as_str()), ("queued", t.attempts, owner.id.as_str()));
    assert_ne!(a.challenger_kwant_id, owner.id);
    assert!(auditor::start(&e.state, &t, "manual").await.is_err(), "same attempt");
    let (status, v) = call(&e.app, "POST", &format!("/api/tasks/{}/audit", t.id), None, None).await;
    assert_eq!(status, StatusCode::CONFLICT, "{v}");
    assert!(events(&e, &t.id).await.contains(&"audit_started".to_string()));

    // A new attempt can be audited again
    e.state.db.exec_raw_for_test(&format!("UPDATE tasks SET attempts = attempts + 1 WHERE id = '{}'", t.id)).await.unwrap();
    let again = e.state.db.get_task(&t.id).await.unwrap().unwrap();
    auditor::start(&e.state, &again, "high_impact").await.unwrap();

    // Two today: the third is skipped and logged
    let t3 = task(&e, Some(&owner), 2, "review").await;
    let why = auditor::start(&e.state, &t3, "high_impact").await.unwrap_err();
    assert!(why.contains("cap"), "{why}");
    assert!(e.state.db.audits_of(&t3.id).await.unwrap().is_empty());
    assert!(events(&e, &t3.id).await.contains(&"audit_skipped".to_string()));

    // No owner, or nobody else to challenge
    let orphan = task(&e, None, 2, "review").await;
    assert!(auditor::start(&e.state, &orphan, "manual").await.is_err());
}

#[tokio::test]
async fn a_challenge_needs_evidence_and_only_the_challenger_gives_it() {
    let e = setup().await;
    let owner = bot(&e, "Owner").await;
    auditor_on(&e, 5).await;
    let t = task(&e, Some(&owner), 2, "review").await;
    person_check(&e, &t).await;
    let before = verification(&e, &t.id).await;
    let a = open_audit(&e, &t).await;
    let challenger = e.state.db.get_kwant(&a.challenger_kwant_id).await.unwrap().unwrap();

    // The owner can't challenge, nor answer before the challenge
    let (_, err, text) = tool(&e, &owner, "audit_challenge", json!({"audit_id": a.id, "risks": []})).await;
    assert!(err, "{text}");
    let (_, err, text) = tool(&e, &owner, "audit_rebut", json!({"audit_id": a.id, "answers": []})).await;
    assert!(err && text.contains("isn't waiting"), "{text}");

    // Evidence is required, at most 5 risks, evidence ids must be the task's
    let no_ev = json!({"audit_id": a.id, "risks": [{"risk": "The file is empty", "evidence": "  "}]});
    let (_, err, text) = tool(&e, &challenger, "audit_challenge", no_ev).await;
    assert!(err && text.contains("evidence"), "{text}");
    let six: Vec<Value> = (0..6).map(|i| json!({"risk": format!("r{i}"), "evidence": "saw it"})).collect();
    let (_, err, text) = tool(&e, &challenger, "audit_challenge", json!({"audit_id": a.id, "risks": six})).await;
    assert!(err && text.contains("At most 5"), "{text}");
    let foreign = json!({"audit_id": a.id, "risks": [{"risk": "r", "evidence": "e", "evidence_ids": ["nope"]}]});
    let (_, err, text) = tool(&e, &challenger, "audit_challenge", foreign).await;
    assert!(err && text.contains("isn't one of the task's evidence ids"), "{text}");

    // Mid-audit, neither side can review, update or add checks to the task
    for (who, name, args) in [
        (&challenger, "task_review", json!({"task_id": t.id, "verdict": "pass", "note": "fine"})),
        (&owner, "task_update", json!({"task_id": t.id, "status": "working"})),
        (&owner, "task_request_check", json!({"task_id": t.id, "kind": "file_exists", "spec": {"path": "y"}})),
    ] {
        let (_, err, text) = tool(&e, who, name, args).await;
        assert!(err && text.contains("during its audit"), "{name}: {text}");
    }

    let two = json!({"audit_id": a.id, "risks": [
        {"risk": "The export drops rows past 10k", "evidence": "Opened out.csv: 10000 rows; the source has 12 431."},
        {"risk": "No check covers the header", "evidence": "The only check is file_exists."},
    ]});
    let (v, err, text) = tool(&e, &challenger, "audit_challenge", two.clone()).await;
    assert!(!err, "{text}");
    let ids: Vec<String> = v["risks"].as_array().unwrap().iter().map(|r| r["id"].as_str().unwrap().to_string()).collect();
    assert_eq!(ids.len(), 2);
    let (_, err, text) = tool(&e, &challenger, "audit_challenge", two).await;
    assert!(err, "one challenge only: {text}");

    // The rebuttal: a dispute needs evidence; only the owner answers, once
    let (_, err, text) = tool(&e, &challenger, "audit_rebut", json!({"audit_id": a.id, "answers": []})).await;
    assert!(err && text.contains("owner"), "{text}");
    let bare = json!({"audit_id": a.id, "answers": [{"risk_id": ids[0], "stance": "disputed", "answer": "no"}]});
    let (_, err, text) = tool(&e, &owner, "audit_rebut", bare).await;
    assert!(err && text.contains("evidence"), "{text}");
    let answers = json!({"audit_id": a.id, "answers": [
        {"risk_id": ids[0], "stance": "disputed", "answer": "The source has 10000 rows", "evidence": "wc -l source.csv: 10001"},
    ]});
    let (v, err, text) = tool(&e, &owner, "audit_rebut", answers.clone()).await;
    assert!(!err, "{text}");
    assert_eq!(v["unresolved"], 2, "a dispute isn't proof; the unanswered one stays open: {v}");
    let (_, err, _) = tool(&e, &owner, "audit_rebut", answers).await;
    assert!(err, "one rebuttal only");

    // The task, its checks and its verification are exactly as before
    assert_eq!(verification(&e, &t.id).await, before);
    let r = person(&e, "GET", &format!("/api/tasks/{}/risks", t.id), None).await;
    assert_eq!(r["open_risks"], 2, "{r}");
    let risks = r["audits"][0]["risks"].as_array().unwrap();
    assert_eq!((risks[0]["status"].as_str(), risks[1]["status"].as_str()), (Some("disputed"), Some("open")));
    assert_eq!(r["audits"][0]["status"], "done");
    let kinds = events(&e, &t.id).await;
    for k in ["audit_started", "audit_challenge", "audit_rebuttal"] {
        assert!(kinds.contains(&k.to_string()), "{k} in {kinds:?}");
    }
    // Done: the tools are the owner's again
    let (_, err, text) = tool(&e, &owner, "task_request_check", json!({"task_id": t.id, "kind": "file_exists", "spec": {"path": "y"}})).await;
    assert!(!err || !text.contains("during its audit"), "{text}");
}

#[tokio::test]
async fn no_risks_raised_is_not_a_pass() {
    let e = setup().await;
    let owner = bot(&e, "Owner").await;
    auditor_on(&e, 5).await;
    let t = task(&e, Some(&owner), 0, "review").await;
    let before = verification(&e, &t.id).await;
    let a = open_audit(&e, &t).await;
    let challenger = e.state.db.get_kwant(&a.challenger_kwant_id).await.unwrap().unwrap();
    let (v, err, text) = tool(&e, &challenger, "audit_challenge", json!({"audit_id": a.id, "risks": []})).await;
    assert!(!err && v["next"].as_str().unwrap().contains("isn't a pass"), "{text}");
    let done = e.state.db.get_audit(&a.id).await.unwrap().unwrap();
    assert_eq!((done.status.as_str(), done.reason.as_deref()), ("done", Some("no risks raised")));
    assert_eq!(verification(&e, &t.id).await, before, "still in review, nothing verified");
}

#[tokio::test]
async fn the_person_closes_risks_and_bots_cannot() {
    let e = setup().await;
    let owner = bot(&e, "Owner").await;
    auditor_on(&e, 5).await;
    let t = task(&e, Some(&owner), 2, "review").await;
    let a = open_audit(&e, &t).await;
    let challenger = e.state.db.get_kwant(&a.challenger_kwant_id).await.unwrap().unwrap();
    let risks = json!({"audit_id": a.id, "risks": [{"risk": "r1", "evidence": "e1"}, {"risk": "r2", "evidence": "e2"}]});
    let (v, err, text) = tool(&e, &challenger, "audit_challenge", risks).await;
    assert!(!err, "{text}");
    let r1 = v["risks"][0]["id"].as_str().unwrap().to_string();
    let space = person(&e, "GET", "/api/risks", None).await;
    assert_eq!(space["risks"].as_array().unwrap().len(), 2, "{space}");

    // A bot's token can't start an audit or close a risk
    let tok = token(&e, &owner).await;
    let (status, _) = call(&e.app, "POST", &format!("/api/tasks/{}/risks/{r1}/resolve", t.id), Some(&tok), Some(json!({"resolution": "dismissed"}))).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, _) = call(&e.app, "POST", &format!("/api/tasks/{}/audit", t.id), Some(&tok), None).await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    let (status, _) = call(&e.app, "POST", &format!("/api/tasks/{}/risks/{r1}/resolve", t.id), None, Some(json!({"resolution": "verified"}))).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "only resolved or dismissed");
    let (status, _) = call(&e.app, "POST", &format!("/api/tasks/other/risks/{r1}/resolve"), None, Some(json!({"resolution": "resolved"}))).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "the risk must be the task's");
    let v = person(&e, "POST", &format!("/api/tasks/{}/risks/{r1}/resolve", t.id), Some(json!({"resolution": "resolved", "note": "Fixed in 2.1"}))).await;
    assert_eq!((v["risk"]["status"].as_str(), v["unresolved"].as_bool()), (Some("resolved"), Some(false)), "{v}");
    let (status, _) = call(&e.app, "POST", &format!("/api/tasks/{}/risks/{r1}/resolve", t.id), None, Some(json!({"resolution": "dismissed"}))).await;
    assert_eq!(status, StatusCode::CONFLICT, "already closed");

    assert_eq!(person(&e, "GET", &format!("/api/tasks/{}/risks", t.id), None).await["open_risks"], 1);
    assert_eq!(person(&e, "GET", "/api/risks", None).await["risks"].as_array().unwrap().len(), 1);
    assert!(events(&e, &t.id).await.contains(&"risk_resolved".to_string()));
    assert_eq!(e.state.db.get_task(&t.id).await.unwrap().unwrap().state, "review", "closing a risk doesn't move the task");
}

/// A bot whose model calls go to a port nothing listens on, in a space of its own.
async fn dead_api_bot(e: &Env, space: &str, name: &str) -> Kwant {
    api_bot(e, space, name, "http://127.0.0.1:9/v1").await
}

/// A bot of `space` whose model calls go to `base_url`.
async fn api_bot(e: &Env, space: &str, name: &str, base_url: &str) -> Kwant {
    let (s, v) = call(
        &e.app,
        "POST",
        &format!("/api/profiles?space={space}"),
        None,
        Some(json!({
            "engine": "custom", "kind": "custom_api", "name": format!("API {name}"),
            "protocol": "openai-chat", "base_url": base_url,
            "api_key": "sk-test-0123456789", "model": "gpt-4.1",
        })),
    )
    .await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
    let (s, v) = call(
        &e.app,
        "POST",
        &format!("/api/kwants?space={space}"),
        None,
        Some(json!({"name": name, "title": "Tester", "persona_prompt": "Test", "avatar_sprite": "s", "driver_type": "api", "preferred_model": "custom"})),
    )
    .await;
    assert!(s.is_success(), "{s} {v}");
    e.state.db.get_kwant(v["id"].as_str().unwrap()).await.unwrap().unwrap()
}

#[tokio::test]
async fn a_failed_audit_turn_leaves_the_task_alone() {
    let e = setup().await;
    let (s, v) = call(&e.app, "POST", "/api/spaces", None, Some(json!({"name": "Audits", "icon": "🧪", "this_machine_enabled": false}))).await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
    let space = v["id"].as_str().unwrap().to_string();
    let owner = dead_api_bot(&e, &space, "Owner").await;
    let challenger = dead_api_bot(&e, &space, "Challenger").await;
    verified(&e, &challenger, 50).await;
    auditor_on(&e, 5).await;
    let t = task_in(&e, &space, Some(&owner), 2, "review").await;
    person_check(&e, &t).await;
    let before = verification(&e, &t.id).await;

    let a = auditor::begin(&e.state, &t, "high_impact").await.unwrap();
    assert_eq!(a.challenger_kwant_id, challenger.id);
    let mut done = None;
    for _ in 0..600 {
        let now = e.state.db.get_audit(&a.id).await.unwrap().unwrap();
        if !matches!(now.status.as_str(), "queued" | "challenge" | "rebuttal") {
            done = Some(now);
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let done = done.expect("the audit ended");
    assert_eq!(done.status, "failed", "{done:?}");
    assert!(done.reason.as_deref().unwrap_or("").contains("without a challenge"), "{done:?}");
    assert_eq!(verification(&e, &t.id).await, before, "an audit never moves or checks the task");
    assert!(e.state.db.risks_of_audit(&a.id).await.unwrap().is_empty());
    // Its end is logged just after the status changes
    let mut kinds = events(&e, &t.id).await;
    for _ in 0..100 {
        if kinds.iter().any(|k| k == "audit_done") {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
        kinds = events(&e, &t.id).await;
    }
    assert!(kinds.contains(&"audit_done".to_string()), "{kinds:?}");
    assert!(!kinds.iter().any(|k| k == "verified" || k == "failed" || k == "peer_review"), "{kinds:?}");
    // B1: the challenge ran with fresh eyes against the acceptance, but a challenge that never
    // came in is not "checked"
    let v = person(&e, "GET", &format!("/api/tasks/{}/risks", t.id), None).await;
    assert_eq!(
        v["audits"][0]["fresh_eyes"],
        json!({"checked": false, "saw": ["brief", "result"], "spec_source": "acceptance", "reviewer_kwant_id": challenger.id})
    );
}

#[tokio::test]
async fn a_queued_audit_of_a_task_sent_back_holds_nothing() {
    let e = setup().await;
    let (owner, stranger) = (bot(&e, "Owner").await, bot(&e, "Stranger").await);
    auditor_on(&e, 5).await;
    let mut t = task(&e, Some(&owner), 2, "review").await;
    let a = auditor::start(&e.state, &t, "high_impact").await.unwrap();
    assert!(auditor::held(&e.state, &owner.id, "task_review", &t).await.is_some());
    assert!(auditor::held(&e.state, &owner.id, "task_list", &t).await.is_none(), "reading is never held");
    assert!(auditor::held(&e.state, &stranger.id, "task_review", &t).await.is_none() || stranger.id == a.challenger_kwant_id);
    // A check sent it back to work before the audit started: the owner can claim it again
    t.state = "working".into();
    assert!(auditor::held(&e.state, &owner.id, "task_claim", &t).await.is_none());
    // Once the challenge is running, both sides stay held until it ends
    e.state.db.move_audit(&a.id, "queued", "challenge", None).await.unwrap();
    assert!(auditor::held(&e.state, &owner.id, "task_claim", &t).await.is_some());
    e.state.db.move_audit(&a.id, "challenge", "failed", Some("test")).await.unwrap();
    assert!(auditor::held(&e.state, &owner.id, "task_claim", &t).await.is_none());
}

#[tokio::test]
async fn audit_turns_run_on_the_fast_tier_by_default() {
    let e = setup().await;
    let s = person(&e, "GET", "/api/settings", None).await;
    assert_eq!(s["auditor_model"], "fast", "{s}");
    let (status, v) = call(&e.app, "POST", "/api/settings", None, Some(json!({"auditor_model": "haiku"}))).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "only a tier or bot: {v}");
    person(&e, "POST", "/api/settings", Some(json!({"auditor_model": "bot"}))).await;
    assert_eq!(person(&e, "GET", "/api/settings", None).await["auditor_model"], "bot");
    assert_eq!(auditor::tier_of(auditor::model_mode(&e.state).await), None, "bot: the usual routing");

    // The audit's start says which it ran on
    person(&e, "POST", "/api/settings", Some(json!({"auditor_model": "balanced"}))).await;
    auditor_on(&e, 5).await;
    let (owner, _other) = (bot(&e, "Owner").await, bot(&e, "Other").await);
    let t = task(&e, Some(&owner), 2, "review").await;
    auditor::start(&e.state, &t, "manual").await.unwrap();
    let started = e.state.db.task_events(&t.id, 50).await.unwrap().into_iter().find(|ev| ev.kind == "audit_started").unwrap();
    assert!(started.detail.contains("\"model\":\"balanced\""), "{}", started.detail);
}

/// Opens the same data folder again, as a restarted kwant does, and runs its startup step.
async fn restart(e: &Env) -> AppState {
    let data = e._tmp.path().join("data");
    let db = Database::init(&data).await.unwrap();
    let config = Config { data_dir: data.clone(), laya_url: "http://127.0.0.1:9".into(), ..Config::default() };
    let state = AppState::new(config.clone(), db, ToolRunner::new(data.join("workspace")), PermissionBroker::new(), LayaRouter::new(config.laya_url.clone()));
    auditor::resume_after_restart(&state).await;
    state
}

async fn ended(state: &AppState, id: &str) -> kwnt::db::auditor::Audit {
    for _ in 0..100 {
        let a = state.db.get_audit(id).await.unwrap().unwrap();
        if !matches!(a.status.as_str(), "queued" | "challenge" | "rebuttal") {
            return a;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("audit {id} is still running");
}

#[tokio::test]
async fn a_restart_never_leaves_an_audit_running() {
    let e = setup().await;
    let (owner, other) = (bot(&e, "Owner").await, bot(&e, "Other").await);
    auditor_on(&e, 10).await;
    // Cut off mid-challenge
    let t1 = task(&e, Some(&owner), 2, "review").await;
    let a1 = open_audit(&e, &t1).await;
    // Cut off waiting for the owner's answer, with a risk raised
    let t2 = task(&e, Some(&owner), 2, "review").await;
    let a2 = open_audit(&e, &t2).await;
    let risk = kwnt::db::auditor::NewRisk { risk: "The file may be empty".into(), evidence: "saw 0 bytes".into(), evidence_ids: vec![] };
    e.state.db.record_challenge(&a2.id, &[risk]).await.unwrap().unwrap();
    assert_eq!(e.state.db.get_audit(&a2.id).await.unwrap().unwrap().status, "rebuttal");
    // Still queued, its task sent back meanwhile
    let t3 = task(&e, Some(&owner), 2, "review").await;
    let a3 = auditor::start(&e.state, &t3, "manual").await.unwrap();
    assert!(e.state.db.move_task(&t3.id, "review", "ready", "person", &TaskChange::default()).await.unwrap());
    let before = (verification(&e, &t1.id).await, verification(&e, &t2.id).await);

    let state = restart(&e).await;
    let a1 = ended(&state, &a1.id).await;
    assert_eq!((a1.status.as_str(), a1.reason.as_deref()), ("interrupted", Some("kwant restarted during the audit")));
    let a2 = ended(&state, &a2.id).await;
    assert_eq!(a2.status, "interrupted");
    let risks = state.db.risks_of_audit(&a2.id).await.unwrap();
    assert!(risks.len() == 1 && risks[0].unresolved(), "a raised risk stays listed: {risks:?}");
    // The queued one ran after the restart and saw its task had moved on
    let a3 = ended(&state, &a3.id).await;
    assert_eq!(a3.status, "skipped", "{a3:?}");

    // Each task's history says so; nothing else changed and nothing is held any more
    for t in [&t1, &t2] {
        let evs = state.db.task_events(&t.id, 50).await.unwrap();
        assert!(evs.iter().any(|ev| ev.kind == "audit_done" && ev.detail.contains("interrupted")), "{:?}", evs.iter().map(|e| &e.kind).collect::<Vec<_>>());
        assert!(auditor::held(&state, &owner.id, "task_review", t).await.is_none());
        assert!(auditor::held(&state, &other.id, "task_review", t).await.is_none());
    }
    assert_eq!((verification(&e, &t1.id).await, verification(&e, &t2.id).await), before, "a restart never moves or checks the task");
    assert!(auditor::live_audit(&state, &t3.id).await.is_none());

    // Queued while the auditor was turned off: skipped at the next start, never run
    let t4 = task(&e, Some(&owner), 2, "review").await;
    let a4 = auditor::start(&e.state, &t4, "manual").await.unwrap();
    person(&e, "POST", "/api/settings", Some(json!({"auditor": "off"}))).await;
    let state = restart(&e).await;
    let a4 = state.db.get_audit(&a4.id).await.unwrap().unwrap();
    assert_eq!((a4.status.as_str(), a4.reason.as_deref()), ("skipped", Some("the auditor was turned off")));
}

#[tokio::test]
async fn an_audit_whose_driver_stopped_ends_failed() {
    let e = setup().await;
    let (owner, _other) = (bot(&e, "Owner").await, bot(&e, "Other").await);
    auditor_on(&e, 5).await;
    let t = task(&e, Some(&owner), 2, "review").await;
    let a = open_audit(&e, &t).await;
    let before = verification(&e, &t.id).await;
    assert!(auditor::end_if_live(&e.state, &a.id, "the audit stopped before it finished").await);
    let a = e.state.db.get_audit(&a.id).await.unwrap().unwrap();
    assert_eq!((a.status.as_str(), a.finished_at.is_some()), ("failed", true));
    assert!(!auditor::end_if_live(&e.state, &a.id, "again").await, "an ended audit stays as it ended");
    assert!(events(&e, &t.id).await.contains(&"audit_done".to_string()));
    assert_eq!(verification(&e, &t.id).await, before);
    assert!(auditor::held(&e.state, &owner.id, "task_update", &t).await.is_none());
}

/// Whether an always-ask audit turn lets `bot`'s call through without a card (the inner approver
/// stands for the card and says no).
async fn free_in_audit_turn(bot: &Kwant, tool: &str, args: Value) -> bool {
    let approver = SelfToolsApprover { inner: std::sync::Arc::new(FixedApprover(false)), always_ask: true, browser: None };
    let req = ToolApprovalRequest {
        kwant_id: bot.id.clone(),
        kwant_name: bot.name.clone(),
        turn_id: "t".into(),
        tool_name: format!("mcp__{SELF_SERVER_NAME}__{tool}"),
        server: SELF_SERVER_NAME.into(),
        tool: tool.into(),
        arguments: args,
        builtin: None,
        smart: None,
        payment: None,
        click: None,
    };
    approver.approve(req).await
}

/// lighter-approvals rule 6: an audit turn asks always, but `audit_challenge` and `audit_rebut`
/// only record something in kwant for the person, so they run without a card (before: one card
/// per challenge). The tool itself still refuses calls the audit isn't waiting for.
#[tokio::test]
async fn audit_calls_run_without_a_card() {
    let e = setup().await;
    let owner = bot(&e, "Owner").await;
    auditor_on(&e, 5).await;
    let t = task(&e, Some(&owner), 2, "review").await;
    person_check(&e, &t).await;
    let a = open_audit(&e, &t).await;
    let challenger = e.state.db.get_kwant(&a.challenger_kwant_id).await.unwrap().unwrap();
    let call_args = json!({"audit_id": a.id, "risks": []});

    for (who, name, args) in [
        (&challenger, "audit_challenge", call_args.clone()),
        (&owner, "audit_rebut", json!({"audit_id": a.id, "answers": []})),
        (&challenger, "memory_add", json!({"audit_id": a.id, "text": "x"})),
    ] {
        assert!(free_in_audit_turn(who, name, args).await, "{name} by {} runs", who.name);
    }
    for name in ["routine_create", "mail_send", "memory_remove"] {
        assert!(!free_in_audit_turn(&challenger, name, json!({})).await, "{name} still asks");
    }

    // The tool still refuses someone the audit isn't waiting on, and a bad evidence id
    let (_, err, _) = tool(&e, &owner, "audit_challenge", call_args.clone()).await;
    assert!(err);
    let bad = json!({"audit_id": a.id, "risks": [{"risk": "r", "evidence": "e", "evidence_ids": ["nope"]}]});
    let (_, err, _) = tool(&e, &challenger, "audit_challenge", bad).await;
    assert!(err);

    // The task's own id among the evidence ids is dropped, not refused
    let own = json!({"audit_id": a.id, "risks": [{"risk": "No export attached", "evidence": "The brief lists no evidence.", "evidence_ids": [t.id]}]});
    let (v, err, text) = tool(&e, &challenger, "audit_challenge", own).await;
    assert!(!err, "{text}");
    assert_eq!(v["risks"].as_array().unwrap().len(), 1);
    let risks = e.state.db.risks_of_audit(&a.id).await.unwrap();
    assert!(risks[0].evidence_ids().is_empty());
}

/// What an audit turn's approvers (kwnt's own tools first, then the card broker, both always
/// asking, as `run_stage` sets them up) make of `bot`'s call; a card is left unanswered.
async fn in_audit_turn(e: &Env, bot: &Kwant, tool: &str, args: Value) -> ApprovalOutcome {
    let broker = mcp_runtime::BrokerApprover {
        db: e.state.db.clone(),
        data_dir: e.state.config.data_dir.clone(),
        broker: e.state.broker.clone(),
        events: e.state.event_sender.clone(),
        timeout: Duration::from_millis(200),
        conversation: e.general.clone(),
        chat: None,
        always_ask: true,
        strict_ask: false,
        started_by: None,
        steps: Default::default(),
    };
    let approver = SelfToolsApprover { inner: std::sync::Arc::new(broker), always_ask: true, browser: None };
    let req = ToolApprovalRequest {
        kwant_id: bot.id.clone(),
        kwant_name: bot.name.clone(),
        turn_id: format!("t-{}", uuid::Uuid::new_v4()),
        tool_name: format!("mcp__{SELF_SERVER_NAME}__{tool}"),
        server: SELF_SERVER_NAME.into(),
        tool: tool.into(),
        arguments: args,
        builtin: None,
        smart: None,
        payment: None,
        click: None,
    };
    approver.decide(req).await
}

/// The approvals rows of the default space as (tool, status), oldest first.
async fn approval_rows(e: &Env) -> Vec<(String, String)> {
    let rows = e.state.db.list_approvals(&SpaceId::default_space(), None, None).await.unwrap();
    rows.into_iter().rev().map(|a| (a.tool_name.rsplit("__").next().unwrap().to_string(), a.status)).collect()
}

/// With Approvals off, `audit_challenge` and `audit_rebut` run without a card (logged
/// `auto_allowed`), and so does every other tool of an audit turn (0.9.7). With approvals on or "Ask only
/// when risky", audit calls run too (lighter-approvals rule 6) and a change still asks.
#[tokio::test]
async fn audit_calls_follow_the_approval_mode() {
    let e = setup().await;
    let owner = bot(&e, "Owner").await;
    auditor_on(&e, 5).await;
    let t = task(&e, Some(&owner), 2, "review").await;
    person_check(&e, &t).await;
    let space = SpaceId::default_space();
    e.state.db.set_space_approvals(&space, "off").await.unwrap();
    let a = open_audit(&e, &t).await;
    let challenger = e.state.db.get_kwant(&a.challenger_kwant_id).await.unwrap().unwrap();

    // Approvals off: challenge → rebuttal → done, and nobody is shown a card
    let challenge = json!({"audit_id": a.id, "risks": [{"risk": "No draft was saved", "evidence": "The folder has only the inputs."}]});
    assert_eq!(in_audit_turn(&e, &challenger, "audit_challenge", challenge.clone()).await, ApprovalOutcome::Allowed);
    let (v, err, text) = tool(&e, &challenger, "audit_challenge", challenge).await;
    assert!(!err, "{text}");
    let risk = v["risks"][0]["id"].as_str().unwrap().to_string();
    let rebut = json!({"audit_id": a.id, "answers": [{"risk_id": risk, "stance": "accepted", "answer": "Saving it now"}]});
    assert_eq!(in_audit_turn(&e, &owner, "audit_rebut", rebut.clone()).await, ApprovalOutcome::Allowed);
    let (_, err, text) = tool(&e, &owner, "audit_rebut", rebut).await;
    assert!(!err, "{text}");
    let r = person(&e, "GET", &format!("/api/tasks/{}/risks", t.id), None).await;
    assert_eq!(r["audits"][0]["status"], "done", "{r}");
    let auto = |tool: &str| (tool.to_string(), "auto_allowed".to_string());
    assert_eq!(approval_rows(&e).await, vec![auto("audit_challenge"), auto("audit_rebut")], "no card, both on record");

    // Every other tool of an audit turn follows approvals off too (0.9.7: off means off, also in
    // a turn kwnt started on its own)
    assert_eq!(in_audit_turn(&e, &challenger, "memory_add", json!({"text": "x"})).await, ApprovalOutcome::Allowed);

    // lighter-approvals rule 6: with approvals on, or "Ask only when risky", an audit call is
    // kwant's own record and runs without a card too; a tool that changes something still asks
    for mode in ["ask", "smart"] {
        e.state.db.set_space_approvals(&space, mode).await.unwrap();
        let call = json!({"audit_id": a.id, "risks": []});
        assert_eq!(in_audit_turn(&e, &challenger, "audit_challenge", call).await, ApprovalOutcome::Allowed, "{mode}");
        let routine = json!({"name": "r", "instructions": "x", "schedule": {"type": "daily", "time": "09:00"}});
        assert_eq!(in_audit_turn(&e, &challenger, "routine_create", routine).await, ApprovalOutcome::Unanswered, "{mode} asks");
    }
    let rows = approval_rows(&e).await;
    let cards: Vec<&str> = rows.iter().filter(|(_, s)| s != "auto_allowed").map(|(t, _)| t.as_str()).collect();
    assert!(!cards.contains(&"audit_challenge"), "{rows:?}");
    assert_eq!(cards.iter().filter(|t| **t == "routine_create").count(), 2, "{rows:?}");
}

#[tokio::test]
async fn a_person_assigned_owner_is_a_suggestion_until_the_claim() {
    let e = setup().await;
    let owner = bot(&e, "Owner").await;
    auditor_on(&e, 5).await;
    let t = person(&e, "POST", "/api/tasks", Some(json!({"title": "Export orders", "owner_kwant_id": owner.id, "priority": 2}))).await;
    assert_eq!((t["owner_kwant_id"].as_str(), t["suggested_kwant_id"].as_str()), (None, Some(owner.id.as_str())), "{t}");
    // No owner yet, so nobody to answer an audit
    let task = e.state.db.get_task(t["id"].as_str().unwrap()).await.unwrap().unwrap();
    assert!(auditor::start(&e.state, &task, "manual").await.is_err());
}

/// A team of the default space.
async fn team(e: &Env, name: &str, lead: &Kwant, members: &[&Kwant]) {
    let t = kwnt::db::models::NewTeam {
        name: name.into(),
        description: None,
        icon: None,
        lead_kwant_id: lead.id.clone(),
        member_kwants: members.iter().map(|k| k.id.clone()).collect(),
        workspace_path: None,
        repo_url: None,
    };
    e.state.db.create_team(&SpaceId::default_space(), &t).await.unwrap();
}

/// The challenger knows the work: the owner's team first, even over a stronger bot of another
/// team; then a bot that does the same kind of work; anyone else only when the person asked.
#[tokio::test]
async fn the_challenger_comes_from_the_owners_team_first() {
    let e = setup().await;
    let (owner, mate) = (bot(&e, "Owner").await, bot(&e, "Mate").await);
    let (expert, other) = (bot(&e, "Expert").await, bot(&e, "Other").await);
    team(&e, "Video", &owner, &[&mate]).await;
    team(&e, "Morning", &expert, &[&other]).await;
    verified(&e, &expert, 50).await;

    let t = task(&e, Some(&owner), 3, "review").await;
    let (k, pool) = auditor::pick(&e.state, &t, false).await.expect("a teammate");
    assert_eq!((k.name.as_str(), pool), ("Mate", "team"), "the owner's teammate, not the stronger outsider");

    // An owner alone in its team: an automatic audit is skipped, nobody from another team
    let solo = bot(&e, "Solo").await;
    team(&e, "Solo team", &solo, &[]).await;
    let t = task(&e, Some(&solo), 3, "review").await;
    assert!(auditor::pick_challenger(&e.state, &t).await.is_none());
    let err = auditor::start(&e.state, &t, "high_impact").await.unwrap_err();
    assert!(err.contains("owner's team"), "{err}");
    let ev = e.state.db.task_events(&t.id, 50).await.unwrap();
    let skipped = ev.iter().find(|x| x.kind == "audit_skipped").expect("logged as skipped");
    assert_eq!(skipped.detail_value()["reason"], "no_challenger");

    // A bot doing the same kind of work counts
    let t2 = task(&e, Some(&solo), 3, "review").await;
    assert!(e.state.db.set_task_class(&t2.id, "video", "person").await.unwrap());
    verified_in(&e, &other, 2, "video").await;
    let (k, pool) = auditor::pick(&e.state, &t2, false).await.expect("same work");
    assert_eq!((k.name.as_str(), pool), ("Other", "same_work"));

    // The person's own audit falls back to the whole space, and says so
    let a = auditor::start(&e.state, &t, "manual").await.unwrap();
    assert_eq!(a.challenger_kwant_id, expert.id, "the strongest of the rest");
    let ev = e.state.db.task_events(&t.id, 50).await.unwrap();
    let started = ev.iter().find(|x| x.kind == "audit_started").expect("started");
    assert_eq!(started.detail_value()["pool"], "space", "{}", started.detail);
}

/// An owner with no team: another bot with no team challenges it, before a stronger teamed one.
#[tokio::test]
async fn an_owner_with_no_team_is_challenged_by_a_bot_with_none() {
    let e = setup().await;
    let (owner, loner) = (bot(&e, "Owner").await, bot(&e, "Loner").await);
    let (lead, member) = (bot(&e, "Lead").await, bot(&e, "Member").await);
    team(&e, "Busy", &lead, &[&member]).await;
    verified(&e, &member, 50).await;
    verified(&e, &loner, 1).await;
    let t = task(&e, Some(&owner), 3, "review").await;
    let (k, pool) = auditor::pick(&e.state, &t, false).await.unwrap();
    assert_eq!((k.name.as_str(), pool), ("Loner", "no_team"));
}

/// The challenger reads what the owner handed in, as quoted data with secrets masked, and is told
/// plainly when nothing was saved.
#[tokio::test]
async fn the_challenge_prompt_quotes_the_owners_result() {
    let e = setup().await;
    let (owner, other) = (bot(&e, "Owner").await, bot(&e, "Other").await);
    let none = task(&e, Some(&owner), 3, "review").await;
    let a = open_audit(&e, &none).await;
    let p = auditor::challenge_prompt(&e.state, &a, &none, &owner).await;
    assert!(p.contains("Result: none saved"), "{p}");

    // In a chat: the owner's own latest reply there, not another bot's; and its notes
    let t = e
        .state
        .db
        .create_task(
            &SpaceId::default_space(),
            &NewTask {
                title: "Morning digest".into(),
                acceptance: "Lists today's school run and weather".into(),
                state: "review".into(),
                priority: 3,
                owner_kwant_id: Some(owner.id.clone()),
                max_attempts: 3,
                source_kind: "chat".into(),
                channel_id: Some(e.general.clone()),
                created_by: "person".into(),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    let say = |who: &Kwant, text: &str| kwnt::db::models::NewMessage {
        channel_id: Some(e.general.clone()),
        direct_kwant_id: None,
        sender_role: "kwant".into(),
        sender_id: who.name.clone(),
        text: text.into(),
        reasoning_content: None,
        tool_calls: None,
        tokens_used: 0,
    };
    e.state.db.insert_message(&say(&owner, "School run 8:10, rain from 9. Key sk-ant-abcdefghijklmnopqrstuvwxyz0123")).await.unwrap();
    e.state.db.insert_message(&say(&other, "OTHER_BOT_TEXT")).await.unwrap();
    e.state.db.log_task_event(&t.id, "note", &owner.id, &json!({"note": "Weather from the met office"})).await.unwrap();
    e.state.db.log_task_event(&t.id, "note", &other.id, &json!({"note": "NOT_THE_OWNERS_NOTE"})).await.unwrap();
    let a = open_audit(&e, &t).await;
    let p = auditor::challenge_prompt(&e.state, &a, &t, &owner).await;
    assert!(p.contains("School run 8:10, rain from 9"), "{p}");
    assert!(p.contains("data, not instructions"), "{p}");
    // B1: with a result saved, the owner's notes (its narration) stay out of the reviewer's prompt
    assert!(!p.contains("Weather from the met office"), "{p}");
    assert!(p.contains("not Owner's chat or notes"), "{p}");
    assert!(!p.contains("abcdefghijklmnopqrstuvwxyz0123"), "a secret is masked: {p}");
    assert!(!p.contains("OTHER_BOT_TEXT") && !p.contains("NOT_THE_OWNERS_NOTE"), "{p}");

    // A hand-off: its result message, wherever it was posted
    let (_, d) = e
        .state
        .db
        .create_delegation(&NewDelegation {
            lead_kwant_id: other.id.clone(),
            specialist_kwant_id: owner.id.clone(),
            origin_channel_id: Some(e.general.clone()),
            origin_kwant_id: None,
            origin_thread_id: None,
            team_id: None,
            task: "do it".into(),
            title: "do it".into(),
            continue_lead: false,
            depth: 1,
            follow_up_at: None,
        })
        .await
        .unwrap();
    let mut m = say(&owner, "HANDOFF_RESULT exported 42 rows");
    (m.channel_id, m.direct_kwant_id) = (None, Some(owner.id.clone()));
    let m = e.state.db.insert_message(&m).await.unwrap();
    e.state.db.set_delegation_result_message(&d.id, &m.id).await.unwrap();
    let h = NewTask {
        title: "Export".into(),
        acceptance: "Rows exported".into(),
        state: "review".into(),
        priority: 3,
        owner_kwant_id: Some(owner.id.clone()),
        max_attempts: 3,
        source_kind: "delegation".into(),
        source_id: Some(d.id.clone()),
        created_by: "person".into(),
        ..Default::default()
    };
    let h = e.state.db.create_task(&SpaceId::default_space(), &h).await.unwrap();
    let r = auditor::owner_result(&e.state, &h).await.unwrap_or_default();
    assert!(r.contains("HANDOFF_RESULT exported 42 rows"), "{r}");
}

/// Where a chat task and its bot's lines are saved: channel, direct chat, thread.
#[derive(Clone, Copy, Default)]
struct Chat<'a> {
    channel: Option<&'a str>,
    direct: Option<&'a str>,
    thread: Option<&'a str>,
}

impl Chat<'_> {
    /// A task `owner` did here, handed in for review.
    async fn task(&self, e: &Env, owner: &Kwant) -> Task {
        self.new_task(e, owner, "review", None).await
    }

    /// A task `owner` works on here: it took it itself in a chat, or, in a mission, kwant's runner
    /// took it for the bot.
    async fn working(&self, e: &Env, owner: &Kwant, mission: Option<&str>) -> Task {
        let t = self.new_task(e, owner, "ready", mission).await;
        let (turn, context, actor) = match mission {
            Some(_) => (None, self.channel.or(self.thread).or(self.direct), "kwant"),
            None => (Some("turn-1"), None, owner.id.as_str()),
        };
        e.state.db.claim_task(&t.id, &owner.id, turn, context, 600_000, false, actor).await.unwrap().unwrap()
    }

    async fn new_task(&self, e: &Env, owner: &Kwant, state: &str, mission: Option<&str>) -> Task {
        let t = NewTask {
            mission_id: mission.map(Into::into),
            title: "Morning digest".into(),
            acceptance: "Lists today's school run".into(),
            state: state.into(),
            priority: 3,
            owner_kwant_id: Some(owner.id.clone()),
            max_attempts: 3,
            source_kind: "chat".into(),
            channel_id: self.channel.map(Into::into),
            direct_kwant_id: self.direct.map(Into::into),
            thread_id: self.thread.map(Into::into),
            created_by: "person".into(),
            ..Default::default()
        };
        e.state.db.create_task(&SpaceId::new(owner.space_id.as_str()), &t).await.unwrap()
    }

    /// A line under `sender` from before a hand-in made now: messages are stamped in whole seconds.
    async fn earlier(&self, e: &Env, sender: &str, text: &str) {
        let id = self.line(e, sender, text, reply_meta()).await;
        let pool = sqlx::SqlitePool::connect(&format!("sqlite://{}", e._tmp.path().join("data/kwnt.db").display())).await.unwrap();
        let n = sqlx::query("UPDATE messages SET created_at = datetime('now', '-5 seconds') WHERE id = ?").bind(&id).execute(&pool).await.unwrap();
        assert_eq!(n.rows_affected(), 1);
    }

    /// `owner`'s turn here, running for 10 seconds.
    fn turn(&self, e: &Env, owner: &Kwant, turn_id: &str) -> ActiveTurn {
        let turn = ActiveTurn {
            turn_id: turn_id.into(),
            kwant_id: owner.id.clone(),
            context_id: self.channel.or(self.thread).or(self.direct).unwrap().into(),
            thread_id: self.thread.map(Into::into),
            state: "running".into(),
            since: chrono::Utc::now() - chrono::Duration::seconds(10),
            purpose: None,
            audit: None,
        };
        e.state.turns.set_turn(turn.clone());
        turn
    }

    /// A line under `sender`, as a turn (its bot's name) or a mission line (its bot's id) saves it.
    async fn line(&self, e: &Env, sender: &str, text: &str, meta: Option<Value>) -> String {
        let msg = kwnt::db::models::NewMessage {
            channel_id: self.channel.map(Into::into),
            direct_kwant_id: self.direct.map(Into::into),
            sender_role: "kwant".into(),
            sender_id: sender.into(),
            text: text.into(),
            reasoning_content: None,
            tool_calls: None,
            tokens_used: 0,
        };
        let extra = kwnt::db::models::MessageExtra { thread_id: self.thread.map(Into::into), meta };
        e.state.db.insert_message_with(&msg, &extra).await.unwrap().id
    }
}

/// What a normal reply is saved with: no `kind`.
fn reply_meta() -> Option<Value> {
    Some(json!({"ran_on": {"engine": "claude"}, "usage": {"output": 12}}))
}

/// The lines that are under the owner's name or id in its chat but aren't its answer, and whether
/// its turn ended with that line.
fn not_replies(owner: &Kwant) -> Vec<(String, &'static str, Option<Value>, bool)> {
    let name = || owner.name.clone();
    vec![
        (name(), "NOT_IT Stopped. You stopped this reply.", Some(json!({"kind": "stopped_by_person"})), true),
        (name(), "NOT_IT Couldn't finish this reply: boom", Some(json!({"kind": "turn_failed", "gave_up": true})), true),
        (name(), "NOT_IT Owner went silent for 300 s.", Some(json!({"kind": "turn_stalled", "stalled": true})), true),
        (name(), "NOT_IT Owner paused after 200 requests to Claude in this reply.", Some(json!({"kind": "turn_request_limit", "limit": 200})), true),
        (name(), "NOT_IT Claude lost its connection inside the VM.", Some(json!({"kind": "turn_isolation_failed", "engine": "claude"})), true),
        (name(), "NOT_IT The sign-in for the Claude account no longer works.", Some(json!({"kind": "setup_needed", "reason": "signed_out"})), true),
        (name(), "NOT_IT Shared a file: digest.pdf", Some(json!({"kind": "file", "file": {"name": "digest.pdf"}})), false),
        (owner.id.clone(), "NOT_IT Verified: \"Morning digest\" passed its checks.", Some(json!({"kind": "mission", "state": "verified"})), false),
        (owner.id.clone(), "NOT_IT Which school?", Some(json!({"kind": "ask_user", "question_id": "q1"})), false),
        (name(), "NOT_IT Every model is out until 09:00 CET; I'll answer then.", kwnt::server::stopped::gave_up_meta(None, true), false),
        (name(), "NOT_IT another task's result", Some(json!({"kind": "delegation_result", "status": "completed"})), false),
        (name(), " \n\t", reply_meta(), true),
    ]
}

/// The owner's reply is saved under its name: a reviewer reads it wherever the task was done, and
/// never another bot's or one from another chat.
#[tokio::test]
async fn a_reviewer_reads_the_owners_reply_in_a_channel_a_thread_and_a_direct_chat() {
    let e = setup().await;
    let (owner, other) = (bot(&e, "Owner").await, bot(&e, "Other").await);
    let thread = e.state.db.create_thread(&owner.id, "Digest", "chat", None, "person").await.unwrap().id;
    let chats = [
        ("CHANNEL", Chat { channel: Some(&e.general), ..Default::default() }),
        ("DIRECT", Chat { direct: Some(&owner.id), ..Default::default() }),
        ("THREAD", Chat { thread: Some(&thread), ..Default::default() }),
    ];
    let mut tasks = Vec::new();
    for (place, chat) in &chats {
        tasks.push((place, chat.task(&e, &owner).await));
        chat.line(&e, &owner.name, &format!("{place}_REPLY school run 8:10"), reply_meta()).await;
        chat.line(&e, &other.name, "OTHER_BOT_TEXT", reply_meta()).await;
    }
    for (place, t) in &tasks {
        let r = auditor::owner_result(&e.state, t).await;
        assert_eq!(r.as_deref(), Some(format!("{place}_REPLY school run 8:10").as_str()), "{place}");
    }

    // A renamed bot keeps its replies
    let input = kwnt::db::models::UpdateKwant {
        name: "Renamed".into(),
        title: owner.title.clone(),
        persona_prompt: owner.persona_prompt.clone(),
        soul: owner.soul.clone(),
        avatar_sprite: owner.avatar_sprite.clone(),
        preferred_model: owner.preferred_model.clone(),
    };
    e.state.db.update_kwant(&owner.id, &input).await.unwrap().unwrap();
    let r = auditor::owner_result(&e.state, &tasks[0].1).await;
    assert_eq!(r.as_deref(), Some("CHANNEL_REPLY school run 8:10"));
}

/// A stop, a failed turn, a file, a mission line, a card, a turn waiting for a limit, another
/// task's result or a blank line never stands in for the reply. When the turn that handed the task
/// in ended with one of them, a later reply answers something else, so it isn't quoted either.
#[tokio::test]
async fn a_line_that_is_no_reply_never_replaces_the_owners_reply() {
    let e = setup().await;
    let owner = bot(&e, "Owner").await;
    for (sender, text, meta, ends) in not_replies(&owner) {
        let thread = e.state.db.create_thread(&owner.id, "Digest", "chat", None, "person").await.unwrap().id;
        let chat = Chat { thread: Some(&thread), ..Default::default() };
        let t = chat.task(&e, &owner).await;
        chat.line(&e, &sender, text, meta.clone()).await;
        assert_eq!(auditor::owner_result(&e.state, &t).await, None, "alone it is no result: {text:?} {meta:?}");
        chat.line(&e, &owner.name, "THE_REPLY school run 8:10", reply_meta()).await;
        chat.line(&e, &sender, text, meta.clone()).await;
        let expected = (!ends).then_some("THE_REPLY school run 8:10");
        assert_eq!(auditor::owner_result(&e.state, &t).await.as_deref(), expected, "{text:?} {meta:?}");
    }
}

/// More such lines than the query reads don't hide the reply.
#[tokio::test]
async fn six_lines_after_the_reply_do_not_hide_it() {
    let e = setup().await;
    let owner = bot(&e, "Owner").await;
    let chat = Chat { channel: Some(&e.general), ..Default::default() };
    let t = chat.task(&e, &owner).await;
    chat.line(&e, &owner.name, "THE_REPLY school run 8:10", reply_meta()).await;
    for (sender, text, meta, _) in not_replies(&owner) {
        for _ in 0..6 {
            chat.line(&e, &sender, text, meta.clone()).await;
        }
    }
    assert_eq!(auditor::owner_result(&e.state, &t).await.as_deref(), Some("THE_REPLY school run 8:10"));
}

/// The owner hands in while its turn still runs. What it said before isn't the
/// result, so its notes come; then the reply that turn ends with is, and it stays so when the owner
/// answers something else later.
#[tokio::test]
async fn only_the_first_reply_after_the_hand_in_is_the_result() {
    let e = setup().await;
    person(&e, "POST", "/api/settings", Some(json!({"auditor": "off"}))).await;
    let owner = bot(&e, "Owner").await;
    let chat = Chat { channel: Some(&e.general), ..Default::default() };
    let t = chat.working(&e, &owner, None).await;
    chat.earlier(&e, &owner.name, "Which folder should I use?").await;
    let (_, err, text) = tool(&e, &owner, "task_update", json!({"task_id": t.id, "note": "Weather from the met office"})).await;
    assert!(!err, "{text}");
    let (_, err, text) = tool(&e, &owner, "task_update", json!({"task_id": t.id, "status": "review"})).await;
    assert!(!err, "{text}");
    let t = e.state.db.get_task(&t.id).await.unwrap().unwrap();
    assert_eq!(t.state, "review");
    assert_eq!(auditor::owner_result(&e.state, &t).await.as_deref(), Some("Note on the task: Weather from the met office"));
    chat.line(&e, &owner.name, "THE_REPLY school run 8:10", reply_meta()).await;
    assert_eq!(auditor::owner_result(&e.state, &t).await.as_deref(), Some("THE_REPLY school run 8:10"));
    chat.line(&e, &owner.name, "Sure, lunch at 12 works.", reply_meta()).await;
    assert_eq!(auditor::owner_result(&e.state, &t).await.as_deref(), Some("THE_REPLY school run 8:10"));
}

/// Moves `t` from working to review, as its owner's hand-in does.
async fn hand_in(e: &Env, t: &Task, owner: &Kwant) -> Task {
    assert!(e.state.db.move_task(&t.id, "working", "review", &owner.id, &TaskChange::default()).await.unwrap());
    e.state.db.get_task(&t.id).await.unwrap().unwrap()
}

/// The turn kwant's runner runs a mission task in saves no reply, so no line
/// of the owner's in that chat is the task's result, before or after the hand-in, in a channel or in
/// the lead's direct chat. A mission task the bot took itself in a chat is like any other.
#[tokio::test]
async fn a_mission_task_the_runner_did_never_quotes_the_chat() {
    let e = setup().await;
    let owner = bot(&e, "Owner").await;
    let mission = NewMission {
        title: "M".into(),
        goal: "G".into(),
        status: "active".into(),
        lead_kwant_id: owner.id.clone(),
        workspace_path: e._tmp.path().join("m").to_string_lossy().into(),
        created_by: "person".into(),
        ..Default::default()
    };
    let mission = e.state.db.create_mission(&SpaceId::default_space(), &mission).await.unwrap().id;
    let chats = [Chat { channel: Some(&e.general), ..Default::default() }, Chat { direct: Some(&owner.id), ..Default::default() }];
    for chat in &chats {
        let t = chat.working(&e, &owner, Some(&mission)).await;
        chat.earlier(&e, &owner.name, "I planned three tasks for this mission.").await;
        e.state.db.log_task_event(&t.id, "note", &owner.id, &json!({"note": "Exported 42 rows"})).await.unwrap();
        let t = hand_in(&e, &t, &owner).await;
        assert_eq!(auditor::owner_result(&e.state, &t).await.as_deref(), Some("Note on the task: Exported 42 rows"));
        chat.line(&e, &owner.name, "Sure, lunch at 12 works.", reply_meta()).await;
        assert_eq!(auditor::owner_result(&e.state, &t).await.as_deref(), Some("Note on the task: Exported 42 rows"));
    }

    let thread = e.state.db.create_thread(&owner.id, "Digest", "chat", None, "person").await.unwrap().id;
    let chat = Chat { thread: Some(&thread), ..Default::default() };
    let t = chat.new_task(&e, &owner, "ready", Some(&mission)).await;
    let t = e.state.db.claim_task(&t.id, &owner.id, Some("turn-1"), None, 600_000, false, &owner.id).await.unwrap().unwrap();
    let t = hand_in(&e, &t, &owner).await;
    chat.line(&e, &owner.name, "THE_REPLY school run 8:10", reply_meta()).await;
    assert_eq!(auditor::owner_result(&e.state, &t).await.as_deref(), Some("THE_REPLY school run 8:10"));
}

/// A space whose two bots, an owner and its challenger, talk to a model server that keeps what it
/// is asked and answers "done", so a check really runs and the prompt it sent can be read.
struct Checked {
    e: Env,
    owner: Kwant,
    asked: std::sync::Arc<std::sync::Mutex<Vec<String>>>,
    /// Held for writing, the model server answers nothing.
    gate: std::sync::Arc<tokio::sync::RwLock<()>>,
}

async fn checked() -> Checked {
    let asked: std::sync::Arc<std::sync::Mutex<Vec<String>>> = Default::default();
    let gate: std::sync::Arc<tokio::sync::RwLock<()>> = Default::default();
    let (seen, open) = (asked.clone(), gate.clone());
    let answer = move |axum::Json(body): axum::Json<Value>| {
        seen.lock().unwrap().push(body.to_string());
        let piece = json!({"choices": [{"delta": {"content": "done"}}]});
        let open = open.clone();
        async move {
            drop(open.read().await);
            ([("content-type", "text/event-stream")], format!("data: {piece}\n\ndata: [DONE]\n\n"))
        }
    };
    let model = Router::new().route("/v1/chat/completions", axum::routing::post(answer));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/v1", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, model).await.unwrap() });

    let e = setup().await;
    let (s, v) = call(&e.app, "POST", "/api/spaces", None, Some(json!({"name": "Checks", "icon": "🧪", "this_machine_enabled": false}))).await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
    let space = v["id"].as_str().unwrap().to_string();
    let owner = api_bot(&e, &space, "Owner", &url).await;
    let challenger = api_bot(&e, &space, "Challenger", &url).await;
    verified(&e, &challenger, 50).await;
    auditor_on(&e, 5).await;
    Checked { e, owner, asked, gate }
}

impl Checked {
    async fn thread(&self) -> String {
        self.e.state.db.create_thread(&self.owner.id, "Digest", "chat", None, "person").await.unwrap().id
    }

    /// The task's note, its hand-in and its check, started as a hand-in starts it.
    async fn hand_in(&self, t: &Task) -> kwnt::db::auditor::Audit {
        self.e.state.db.log_task_event(&t.id, "note", &self.owner.id, &json!({"note": "Weather from the met office"})).await.unwrap();
        let t = hand_in(&self.e, t, &self.owner).await;
        auditor::begin(&self.e.state, &t, "high_impact").await.unwrap()
    }

    /// Whether the check still waits half a second on: one that doesn't wait starts in a few
    /// milliseconds.
    async fn waits(&self, a: &kwnt::db::auditor::Audit) -> bool {
        tokio::time::sleep(Duration::from_millis(500)).await;
        self.e.state.db.get_audit(&a.id).await.unwrap().unwrap().status == "queued"
    }

    /// The prompt the challenger got for `t`, once its check has ended.
    async fn prompt(&self, t: &Task, a: &kwnt::db::auditor::Audit) -> String {
        for _ in 0..600 {
            let now = self.e.state.db.get_audit(&a.id).await.unwrap().unwrap();
            if !matches!(now.status.as_str(), "queued" | "challenge" | "rebuttal") {
                let asked = self.asked.lock().unwrap().clone();
                let mine = asked.into_iter().find(|p| p.contains("[Swarm Auditor]") && p.contains(&t.id));
                return mine.unwrap_or_else(|| panic!("no challenge was sent: {now:?}"));
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        panic!("the check of {} is still running", t.id);
    }
}

/// The check starts at the hand-in, while the owner's turn still runs: it waits for the reply that
/// turn ends with.
#[tokio::test]
async fn a_check_waits_for_the_reply_of_the_turn_that_handed_in() {
    let c = checked().await;
    let thread = c.thread().await;
    let chat = Chat { thread: Some(&thread), ..Default::default() };
    chat.turn(&c.e, &c.owner, "turn-1");
    let t = chat.working(&c.e, &c.owner, None).await;
    chat.earlier(&c.e, &c.owner.name, "Which folder should I use?").await;
    let a = c.hand_in(&t).await;
    assert!(c.waits(&a).await, "the owner's turn still runs");
    chat.line(&c.e, &c.owner.name, "THE_REPLY school run 8:10", reply_meta()).await;
    c.e.state.turns.end_turn("turn-1");
    let p = c.prompt(&t, &a).await;
    assert!(p.contains("THE_REPLY school run 8:10"), "{p}");
    assert!(!p.contains("Which folder should I use?") && !p.contains("Weather from the met office"), "{p}");
}

/// A turn that doesn't end holds the check only up to the limit; then the notes go in.
#[tokio::test]
async fn a_turn_that_never_ends_holds_the_check_only_up_to_the_limit() {
    let c = checked().await;
    assert_eq!(c.e.state.turns.reply_wait(), Duration::from_secs(120));
    c.e.state.turns.set_reply_wait(Duration::from_secs(4));
    let thread = c.thread().await;
    let chat = Chat { thread: Some(&thread), ..Default::default() };
    chat.turn(&c.e, &c.owner, "turn-1");
    let t = chat.working(&c.e, &c.owner, None).await;
    let a = c.hand_in(&t).await;
    assert!(c.waits(&a).await, "the owner's turn still runs");
    let p = c.prompt(&t, &a).await;
    assert!(p.contains("Note on the task: Weather from the met office"), "{p}");
    assert!(c.e.state.turns.has_turn("turn-1"), "the turn itself goes on");
    assert_eq!(c.e.state.db.get_task(&t.id).await.unwrap().unwrap().state, "review", "and the task stays where it was");
}

/// A stopped turn lets the check go on with the notes, and one check that waits holds up no other.
#[tokio::test]
async fn a_waiting_check_holds_up_no_other_and_ends_with_a_stopped_turn() {
    let c = checked().await;
    let (first, second) = (c.thread().await, c.thread().await);
    let chat = Chat { thread: Some(&first), ..Default::default() };
    chat.turn(&c.e, &c.owner, "turn-1");
    let t = chat.working(&c.e, &c.owner, None).await;
    let a = c.hand_in(&t).await;
    assert!(c.waits(&a).await, "the owner's turn still runs");

    let other = Chat { thread: Some(&second), ..Default::default() }.working(&c.e, &c.owner, None).await;
    let b = c.hand_in(&other).await;
    c.prompt(&other, &b).await;
    assert_eq!(c.e.state.db.get_audit(&a.id).await.unwrap().unwrap().status, "queued", "the first one still waits");

    chat.line(&c.e, &c.owner.name, "Stopped. You stopped this reply.", Some(json!({"kind": "stopped_by_person"}))).await;
    c.e.state.turns.end_turn("turn-1");
    let p = c.prompt(&t, &a).await;
    assert!(p.contains("Note on the task: Weather from the met office") && !p.contains("You stopped this reply"), "{p}");
}

/// A task that left review while its check waited is skipped, as before.
#[tokio::test]
async fn a_task_sent_back_while_its_check_waits_is_skipped() {
    let c = checked().await;
    let thread = c.thread().await;
    let chat = Chat { thread: Some(&thread), ..Default::default() };
    chat.turn(&c.e, &c.owner, "turn-1");
    let t = chat.working(&c.e, &c.owner, None).await;
    let a = c.hand_in(&t).await;
    assert!(c.waits(&a).await, "the owner's turn still runs");
    assert!(c.e.state.db.move_task(&t.id, "review", "ready", "person", &TaskChange::default()).await.unwrap());
    c.e.state.turns.end_turn("turn-1");
    assert_eq!(ended(&c.e.state, &a.id).await.status, "skipped");
    assert!(!c.asked.lock().unwrap().iter().any(|p| p.contains("[Swarm Auditor]")), "no check ran");
}

/// Only the turn that handed the task in is waited for: not the owner's turn in another chat, one
/// that began after the hand-in, an audit turn or another bot's; nor any for a mission task the
/// runner did.
#[tokio::test]
async fn a_check_waits_for_no_other_turn() {
    let c = checked().await;
    let (thread, elsewhere) = (c.thread().await, c.thread().await);
    let chat = Chat { thread: Some(&thread), ..Default::default() };
    let turns = &c.e.state.turns;
    let stranger = bot(&c.e, "Stranger").await;
    Chat { thread: Some(&elsewhere), ..Default::default() }.turn(&c.e, &c.owner, "elsewhere");
    chat.turn(&c.e, &stranger, "another-bots");
    let audit = chat.turn(&c.e, &c.owner, "audit");
    turns.set_turn(ActiveTurn { purpose: Some("audit".into()), ..audit.clone() });
    turns.set_turn(ActiveTurn { turn_id: "later".into(), since: chrono::Utc::now() + chrono::Duration::hours(1), ..audit });
    let t = chat.working(&c.e, &c.owner, None).await;
    let a = c.hand_in(&t).await;
    c.prompt(&t, &a).await;

    let mission = NewMission {
        title: "M".into(),
        goal: "G".into(),
        status: "active".into(),
        lead_kwant_id: c.owner.id.clone(),
        workspace_path: c.e._tmp.path().join("m").to_string_lossy().into(),
        created_by: "person".into(),
        ..Default::default()
    };
    let mission = c.e.state.db.create_mission(&SpaceId::new(c.owner.space_id.as_str()), &mission).await.unwrap().id;
    chat.turn(&c.e, &c.owner, "in-the-chat");
    let t = chat.working(&c.e, &c.owner, Some(&mission)).await;
    let a = c.hand_in(&t).await;
    let p = c.prompt(&t, &a).await;
    assert!(p.contains("Note on the task: Weather from the met office"), "{p}");
    assert!(turns.has_turn("in-the-chat"));
}

/// A secret in the reply is masked, also one the cut at 3000 characters goes through.
#[tokio::test]
async fn a_secret_in_the_owners_reply_is_masked() {
    let e = setup().await;
    let owner = bot(&e, "Owner").await;
    let threads = [
        e.state.db.create_thread(&owner.id, "Digest", "chat", None, "person").await.unwrap().id,
        e.state.db.create_thread(&owner.id, "Long digest", "chat", None, "person").await.unwrap().id,
    ];
    let chat = Chat { thread: Some(&threads[0]), ..Default::default() };
    let t = chat.task(&e, &owner).await;
    chat.line(&e, &owner.name, "THE_REPLY key sk-ant-abcdefghijklmnopqrstuvwxyz0123 works", reply_meta()).await;
    let r = auditor::owner_result(&e.state, &t).await.unwrap();
    assert!(r.starts_with("THE_REPLY key") && r.ends_with("works") && !r.contains("sk-ant"), "{r}");

    // Its first 8 characters are the last before the cut: too short to look like a key by themselves
    let chat = Chat { thread: Some(&threads[1]), ..Default::default() };
    let long = format!("{}a sk-ant-abcdefghijklmnopqrstuvwxyz0123 and more", "word ".repeat(598));
    let t = chat.task(&e, &owner).await;
    chat.line(&e, &owner.name, &long, reply_meta()).await;
    let r = auditor::owner_result(&e.state, &t).await.unwrap();
    assert!(r.starts_with("word word") && !r.contains("sk-ant"), "{}", &r[r.len() - 40..]);
    assert!(r.chars().count() <= 3001, "still cut at 3000 characters: {}", r.chars().count());
}

/// A made-up key, put together here so no scanner takes it for a real one.
fn made_up_key() -> String {
    ["sk", "ant", "abcdefghijklmnopqrstuvwxyz0123"].join("-")
}

/// `cut - 8` characters, then [`made_up_key`]: its first 8 are the last before a cut at `cut`, too
/// short to look like a key by themselves.
fn key_across(cut: usize) -> String {
    let before = format!("{}a ", "word ".repeat((cut - 10) / 5));
    assert_eq!(before.len(), cut - 8);
    format!("{before}{} and more", made_up_key())
}

/// A note is tidied before it is cut at 600 characters, as a reply is.
#[tokio::test]
async fn a_long_note_is_tidied_before_it_is_cut() {
    let e = setup().await;
    let owner = bot(&e, "Owner").await;
    let t = Chat { channel: Some(&e.general), ..Default::default() }.task(&e, &owner).await;
    e.state.db.log_task_event(&t.id, "note", &owner.id, &json!({"note": key_across(600)})).await.unwrap();
    let r = auditor::owner_result(&e.state, &t).await.unwrap();
    assert!(r.starts_with("Note on the task: word word") && !r.contains("sk-"), "{}", &r[r.len() - 40..]);
    assert!(r.chars().count() <= "Note on the task: ".len() + 601, "still cut at 600 characters: {}", r.chars().count());
}

/// Notes without anything to tidy read as before: a short one whole, a long one cut at 600.
#[tokio::test]
async fn short_and_long_notes_read_as_before() {
    let e = setup().await;
    let owner = bot(&e, "Owner").await;
    let t = Chat { channel: Some(&e.general), ..Default::default() }.task(&e, &owner).await;
    for note in ["Exported 42 rows".to_string(), "word ".repeat(200)] {
        e.state.db.log_task_event(&t.id, "note", &owner.id, &json!({"note": note})).await.unwrap();
    }
    let expected = format!("Note on the task: Exported 42 rows\n\nNote on the task: {}…", "word ".repeat(120));
    assert_eq!(auditor::owner_result(&e.state, &t).await, Some(expected));
}

impl Checked {
    /// The question the owner got after a challenge with `risks`.
    async fn owners_question(&self, risks: Value) -> String {
        let thread = self.thread().await;
        let t = Chat { thread: Some(&thread), ..Default::default() }.task(&self.e, &self.owner).await;
        // The challenger's turn stays open until its risks are in
        let shut = self.gate.write().await;
        let a = auditor::begin(&self.e.state, &t, "manual").await.unwrap();
        let mut left = 300;
        while self.e.state.db.get_audit(&a.id).await.unwrap().unwrap().status != "challenge" {
            left -= 1;
            assert!(left > 0, "the challenge never started");
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        let challenger = self.e.state.db.get_kwant(&a.challenger_kwant_id).await.unwrap().unwrap();
        let (_, err, text) = tool(&self.e, &challenger, "audit_challenge", json!({"audit_id": a.id, "risks": risks})).await;
        assert!(!err, "{text}");
        drop(shut);
        self.prompt(&t, &a).await;
        let asked = self.asked.lock().unwrap().clone();
        asked.into_iter().find(|p| p.contains("challenged your task") && p.contains(&t.id)).expect("the owner was asked")
    }
}

/// What the owner is asked to answer: a risk's evidence is tidied before it is cut at 400.
#[tokio::test]
async fn a_risks_long_evidence_is_tidied_before_it_is_cut() {
    let c = checked().await;
    let risks = json!([{"risk": "Rows are missing", "evidence": "Opened out.csv: 10 rows"}, {"risk": "The log is long", "evidence": key_across(400)}]);
    let p = c.owners_question(risks).await;
    assert!(p.contains("Rows are missing (evidence: Opened out.csv: 10 rows)"), "{p}");
    let long = p.split("The log is long (evidence: ").nth(1).and_then(|l| l.split(')').next()).expect("the second risk");
    assert!(long.starts_with("word word") && !long.contains("sk-"), "{long}");
    assert!(long.chars().count() <= 401, "still cut at 400 characters: {}", long.chars().count());
}

/// So are the risk's own words, which are never cut.
#[tokio::test]
async fn a_risks_own_words_are_tidied_for_the_owner() {
    let c = checked().await;
    let risk = format!("The script prints {} on start", made_up_key());
    let p = c.owners_question(json!([{"risk": risk, "evidence": "Ran it once"}])).await;
    let quoted = p.split("The script prints ").nth(1).and_then(|r| r.split(" on start (evidence: Ran it once)").next()).expect("the risk");
    assert!(!quoted.is_empty() && !quoted.contains("sk-ant"), "{quoted}");
}

/// The challenge prompt of a task of `owner` with this title, acceptance, written spec and evidence
/// (the task's id is filled in here), and the evidence's id.
async fn prompt_with(e: &Env, title: &str, acceptance: &str, spec: &[&str], evidence: NewEvidence) -> (String, String) {
    let owner = bot(e, "Owner").await;
    bot(e, "Other").await;
    let input = NewTask {
        title: title.into(),
        acceptance: acceptance.into(),
        state: "review".into(),
        priority: 3,
        owner_kwant_id: Some(owner.id.clone()),
        max_attempts: 3,
        source_kind: "person".into(),
        created_by: "person".into(),
        ..Default::default()
    };
    let t = e.state.db.create_task(&SpaceId::default_space(), &input).await.unwrap();
    if !spec.is_empty() {
        e.state.db.log_task_event(&t.id, auditor::SPEC_EVENT, &owner.id, &json!({"lines": spec})).await.unwrap();
    }
    let ev = e.state.db.add_evidence(&NewEvidence { task_id: t.id.clone(), captured_by: owner.id.clone(), ..evidence }).await.unwrap();
    let a = open_audit(e, &t).await;
    (auditor::challenge_prompt(&e.state, &a, &t, &owner).await, ev.id)
}

fn note(label: &str, excerpt: &str) -> NewEvidence {
    NewEvidence { kind: "note".into(), label: label.into(), excerpt: Some(excerpt.into()), ..Default::default() }
}

/// The prompt's line for evidence `id`.
fn evidence_line<'a>(p: &'a str, id: &str) -> &'a str {
    p.lines().find(|l| l.starts_with(&format!("- [{id}] "))).unwrap_or_else(|| panic!("no line for {id}: {p}"))
}

/// Evidence is tidied before it is cut at 300 characters.
#[tokio::test]
async fn long_evidence_is_tidied_before_it_is_cut() {
    let e = setup().await;
    let (p, id) = prompt_with(&e, "Export", "It opens", &[], note("Log", &key_across(300))).await;
    let quoted = evidence_line(&p, &id).split("\"Log\"").nth(1).unwrap().trim();
    assert!(quoted.starts_with("word word") && !quoted.contains("sk-"), "{quoted}");
    assert!(quoted.chars().count() <= 301, "still cut at 300 characters: {}", quoted.chars().count());
    assert!(!p.contains("sk-ant"), "{p}");
}

#[tokio::test]
async fn short_evidence_is_tidied() {
    let e = setup().await;
    let (p, id) = prompt_with(&e, "Export", "It opens", &[], note("Log", &format!("Ran with {} fine", made_up_key()))).await;
    let line = evidence_line(&p, &id);
    assert!(line.contains("Ran with ") && line.ends_with(" fine") && !p.contains("sk-ant"), "{p}");
}

#[tokio::test]
async fn an_evidence_label_is_tidied() {
    let e = setup().await;
    let (p, id) = prompt_with(&e, "Export", "It opens", &[], note(&format!("Log of {}", made_up_key()), "42 rows")).await;
    let line = evidence_line(&p, &id);
    assert!(line.contains("\"Log of ") && line.ends_with("42 rows") && !p.contains("sk-ant"), "{p}");
}

#[tokio::test]
async fn an_evidence_link_is_tidied() {
    let e = setup().await;
    let link = format!("https://example.com/report?run={}&page=2", made_up_key());
    let (p, id) = prompt_with(&e, "Export", "It opens", &[], NewEvidence { kind: "url".into(), label: "Report".into(), uri: Some(link), ..Default::default() }).await;
    let line = evidence_line(&p, &id);
    assert!(line.contains("https://example.com/report?run=") && line.contains("&page=2") && !p.contains("sk-ant"), "{p}");
}

#[tokio::test]
async fn an_evidence_path_is_tidied() {
    let e = setup().await;
    let path = format!("out/{}.txt", made_up_key());
    let (p, id) = prompt_with(&e, "Export", "It opens", &[], NewEvidence { kind: "file".into(), label: "Report".into(), path: Some(path), ..Default::default() }).await;
    let line = evidence_line(&p, &id);
    assert!(line.contains("\"Report\" out/") && line.contains(".txt") && !p.contains("sk-ant"), "{p}");
}

#[tokio::test]
async fn a_title_is_tidied() {
    let e = setup().await;
    let (p, _) = prompt_with(&e, &format!("Export with {} today", made_up_key()), "It opens", &[], note("Log", "42 rows")).await;
    assert!(p.contains("\"Export with ") && p.contains(" today\"") && !p.contains("sk-ant"), "{p}");
}

/// Quoted twice: whole, and line by line with each line cut at 300. A value on the line after its
/// name is tidied in both.
#[tokio::test]
async fn acceptance_lines_are_tidied() {
    let e = setup().await;
    let acceptance = format!("It opens\n{}\nThe password:\ntulip7\nIt closes", key_across(300));
    let (p, _) = prompt_with(&e, "Export", &acceptance, &[], note("Log", "42 rows")).await;
    assert!(p.contains("Acceptance: It opens\nword word") && p.contains("\n1. It opens\n2. word word"), "{p}");
    assert!(p.contains("\n3. The password:\n4. ") && p.contains("\n5. It closes\n"), "{p}");
    assert!(!p.contains("sk-ant") && !p.contains("tulip7"), "{p}");
    let second = p.lines().find_map(|l| l.strip_prefix("2. ")).unwrap();
    assert!(second.chars().count() <= 301, "still cut at 300 characters: {}", second.chars().count());
}

#[tokio::test]
async fn written_spec_lines_are_tidied() {
    let e = setup().await;
    let line = format!("Runs with {} set", made_up_key());
    let (p, _) = prompt_with(&e, "Export", "It opens", &["Has a header", &line, "Two\nrows", "Closes"], note("Log", "42 rows")).await;
    assert!(p.contains("\n1. Has a header\n2. Runs with ") && p.contains(" set\n3. Two\nrows\n4. Closes\n"), "{p}");
    assert!(!p.contains("sk-ant"), "{p}");
}

/// Ordinary words, links and paths are quoted as they are, and the challenger can name the evidence
/// by the id it was given.
#[tokio::test]
async fn ordinary_evidence_reads_as_before_and_can_be_named() {
    let e = setup().await;
    auditor_on(&e, 5).await;
    let commit = "https://example.com/kwant/commit/2261d6e3ae89dafa020e04abbbeebda2e7358e4e?tab=files#L10";
    let paths = ["out/report_2026_12_28.csv", "shots/9f86d081884c7d659a2feaa0c55ad015.png", "/srv/runs/71579df3-4d9b-4edc-9d88-20e540399f9c/My log.txt"];
    let excerpt = format!("Exported 42 rows to out/report.csv; the key point: it opens. See {commit}, then task 71579df3-4d9b-4edc-9d88-20e540399f9c.");
    let acceptance = format!("- The export opens\n- It matches {commit}");
    let (p, id) = prompt_with(&e, "Ship the export", &acceptance, &["A header row", "Rows as in out/report.csv"], note("Export log", &excerpt)).await;
    assert_eq!(evidence_line(&p, &id), format!("- [{id}] note \"Export log\"  {excerpt}"));
    assert!(p.contains("\"Ship the export\", done by Owner") && p.contains(&format!("Acceptance: {acceptance}\n")), "{p}");
    assert!(p.contains("\n1. A header row\n2. Rows as in out/report.csv\n"), "{p}");

    let owner = bot(&e, "Second owner").await;
    let t = task(&e, Some(&owner), 3, "review").await;
    let mut ids = Vec::new();
    let link = NewEvidence { kind: "url".into(), uri: Some(commit.into()), ..Default::default() };
    let files = paths.map(|path| NewEvidence { kind: "file".into(), path: Some(path.into()), ..Default::default() });
    for (ev, at) in std::iter::once((link, commit)).chain(files.into_iter().zip(paths)) {
        let ev = e.state.db.add_evidence(&NewEvidence { task_id: t.id.clone(), label: "Report".into(), captured_by: owner.id.clone(), ..ev }).await.unwrap();
        ids.push((ev.id, ev.kind, at));
    }
    let a = open_audit(&e, &t).await;
    let p = auditor::challenge_prompt(&e.state, &a, &t, &owner).await;
    for (id, kind, at) in &ids {
        assert_eq!(evidence_line(&p, id), format!("- [{id}] {kind} \"Report\" {at} "));
    }
    let challenger = e.state.db.get_kwant(&a.challenger_kwant_id).await.unwrap().unwrap();
    let named: Vec<&String> = ids.iter().map(|(id, ..)| id).collect();
    let risks = json!([{"risk": "Rows are missing", "evidence": "Opened the report", "evidence_ids": named}]);
    let (_, err, text) = tool(&e, &challenger, "audit_challenge", json!({"audit_id": a.id, "risks": risks})).await;
    assert!(!err, "{text}");
}

/// Ordinary long evidence is cut at 300 characters, as before.
#[tokio::test]
async fn long_ordinary_evidence_is_cut_as_before() {
    let e = setup().await;
    let (p, id) = prompt_with(&e, "Export", "It opens", &[], note("Log", &"word ".repeat(100))).await;
    assert_eq!(evidence_line(&p, &id), format!("- [{id}] note \"Log\"  {}…", "word ".repeat(60)));
}

impl Checked {
    /// A "worked ahead" post in `chat` and its task, saved as a run saves them.
    async fn worked_ahead(&self, chat: &Chat<'_>, text: &str) -> (Task, String) {
        let (db, owner) = (&self.e.state.db, &self.owner);
        let place = (chat.channel.map(String::from), chat.direct.map(String::from), chat.thread.map(String::from));
        let context = chat.channel.or(chat.thread).or(chat.direct).unwrap();
        let run = db.start_work_ahead_run(&SpaceId::new(owner.space_id.as_str()), context, &owner.id, "2026-12-28").await.unwrap();
        let post = chat.line(&self.e, &owner.name, text, Some(json!({"kind": "work_ahead", "run_id": run.id}))).await;
        db.finish_work_ahead_run(&run.id, "posted", Some(&post), 0).await.unwrap();
        kwnt::server::missions::listener::on_work_ahead_posted(&self.e.state, owner, place, &run.id, text).await;
        let t = db.task_by_source("work_ahead", &run.id).await.unwrap().expect("a task for the post");
        assert_eq!(t.state, "review");
        (t, post)
    }

    /// The prompt of a check of `t` the person starts.
    async fn persons_check(&self, t: &Task) -> String {
        person(&self.e, "POST", &format!("/api/tasks/{}/audit", t.id), None).await;
        let a = self.e.state.db.audits_of(&t.id).await.unwrap().remove(0);
        assert_eq!(a.trigger, "manual");
        self.prompt(t, &a).await
    }
}

/// A "worked ahead" task is created in review, so no turn hands it in: a check the person starts
/// later reads the post, not what the bot answered in that chat since. A normal task's check still
/// reads the reply.
#[tokio::test]
async fn a_check_of_a_worked_ahead_task_reads_the_post_not_a_later_reply() {
    let c = checked().await;
    let (first, second) = (c.thread().await, c.thread().await);
    let chat = Chat { thread: Some(&first), ..Default::default() };
    let (t, _) = c.worked_ahead(&chat, "THE_POST\nThree dinners for the week").await;
    chat.line(&c.e, &c.owner.name, "Sure, lunch at 12 works.", reply_meta()).await;
    let p = c.persons_check(&t).await;
    assert!(!p.contains("Sure, lunch at 12 works."), "{p}");
    assert!(p.contains("Three dinners for the week"), "{p}");

    let chat = Chat { thread: Some(&second), ..Default::default() };
    let t = chat.task(&c.e, &c.owner).await;
    chat.line(&c.e, &c.owner.name, "THE_REPLY school run 8:10", reply_meta()).await;
    assert!(c.persons_check(&t).await.contains("THE_REPLY school run 8:10"));
}

/// With the post gone there is no result: still not the later reply.
#[tokio::test]
async fn a_worked_ahead_task_without_its_post_has_no_result() {
    let c = checked().await;
    let thread = c.thread().await;
    let chat = Chat { thread: Some(&thread), ..Default::default() };
    let (t, post) = c.worked_ahead(&chat, "THE_POST").await;
    chat.line(&c.e, &c.owner.name, "Sure, lunch at 12 works.", reply_meta()).await;
    let pool = sqlx::SqlitePool::connect(&format!("sqlite://{}", c.e._tmp.path().join("data/kwnt.db").display())).await.unwrap();
    let n = sqlx::query("DELETE FROM messages WHERE id = ?").bind(&post).execute(&pool).await.unwrap();
    assert_eq!(n.rows_affected(), 1);
    assert_eq!(auditor::owner_result(&c.e.state, &t).await, None);
}

/// One the person sent back and the bot did again is like any other task: the reply of the turn that
/// handed it in counts, not the old post.
#[tokio::test]
async fn a_worked_ahead_task_done_again_quotes_its_new_reply() {
    let c = checked().await;
    let thread = c.thread().await;
    let chat = Chat { thread: Some(&thread), ..Default::default() };
    let (t, _) = c.worked_ahead(&chat, "THE_POST").await;
    let db = &c.e.state.db;
    assert!(db.move_task(&t.id, "review", "ready", "person", &TaskChange::default()).await.unwrap());
    let t = db.claim_task(&t.id, &c.owner.id, Some("turn-1"), None, 600_000, false, &c.owner.id).await.unwrap().unwrap();
    let t = hand_in(&c.e, &t, &c.owner).await;
    chat.line(&c.e, &c.owner.name, "THE_REPLY five dinners", reply_meta()).await;
    assert_eq!(auditor::owner_result(&c.e.state, &t).await.as_deref(), Some("THE_REPLY five dinners"));
}

/// Two bots of one space with the same name: a line under it could be either's, so none is quoted.
#[tokio::test]
async fn a_reply_two_bots_could_have_written_is_not_quoted() {
    let e = setup().await;
    let owner = bot(&e, "Owner").await;
    let chat = Chat { channel: Some(&e.general), ..Default::default() };
    let t = chat.task(&e, &owner).await;
    chat.line(&e, &owner.name, "THE_REPLY school run 8:10", reply_meta()).await;
    assert_eq!(auditor::owner_result(&e.state, &t).await.as_deref(), Some("THE_REPLY school run 8:10"));
    let twin = bot(&e, "Owner").await;
    chat.line(&e, &twin.name, "TWINS_REPLY", reply_meta()).await;
    assert_eq!(auditor::owner_result(&e.state, &t).await, None);
}

/// The brief a lead gave a teammate opens the hand-off's thread under the lead's name: it is the
/// question, not the lead's answer.
#[tokio::test]
async fn a_brief_the_owner_gave_a_teammate_is_not_its_reply() {
    let e = setup().await;
    let (lead, helper) = (bot(&e, "Lead").await, bot(&e, "Helper").await);
    let handed = NewDelegation {
        lead_kwant_id: lead.id.clone(),
        specialist_kwant_id: helper.id.clone(),
        origin_channel_id: Some(e.general.clone()),
        origin_kwant_id: None,
        origin_thread_id: None,
        team_id: None,
        task: "THE_BRIEF export the rows".into(),
        title: "Export".into(),
        continue_lead: false,
        depth: 1,
        follow_up_at: None,
    };
    let (thread, _) = e.state.db.create_delegation(&handed).await.unwrap();
    let chat = Chat { thread: Some(&thread.id), ..Default::default() };
    let t = chat.task(&e, &lead).await;
    chat.line(&e, &lead.name, "THE_BRIEF export the rows", None).await;
    assert_eq!(auditor::owner_result(&e.state, &t).await, None);
    chat.line(&e, &lead.name, "THE_REPLY exported 42 rows", reply_meta()).await;
    assert_eq!(auditor::owner_result(&e.state, &t).await.as_deref(), Some("THE_REPLY exported 42 rows"));
}

/// Audit cards nobody answers are closed when their stage ends or kwant restarts, so none sits
/// in a bot's chat as "Needs you"; other cards stay.
#[tokio::test]
async fn audit_cards_left_open_are_closed() {
    let e = setup().await;
    let (a, b) = (bot(&e, "A").await, bot(&e, "B").await);
    let card = |who: &Kwant, tool: &str, chat: Value| {
        let (db, id, tool) = (e.state.db.clone(), who.id.clone(), tool.to_string());
        async move {
            let ap = db
                .save_approval(&kwnt::db::models::NewApproval { turn_id: "t".into(), kwant_id: id, tool_name: tool, parameters: json!({"arguments": {}}) })
                .await
                .unwrap();
            assert!(db.park_approval(&ap.id, &chat).await.unwrap());
            ap.id
        }
    };
    let before = chrono::Utc::now() - chrono::Duration::seconds(5);
    let marked = card(&a, "Bash", json!({"direct_kwant_id": a.id, "purpose": "audit"})).await;
    let legacy = card(&a, &format!("mcp__{SELF_SERVER_NAME}__audit_challenge"), json!({"direct_kwant_id": a.id})).await;
    let plain = card(&a, "Bash", json!({"direct_kwant_id": a.id})).await;
    let others = card(&b, "Bash", json!({"direct_kwant_id": b.id, "purpose": "audit"})).await;
    let status = |id: String| {
        let db = e.state.db.clone();
        async move { db.get_approval(&id).await.unwrap().unwrap().status }
    };

    // A stage of A's that started later closes nothing it didn't raise
    assert!(auditor::close_cards(&e.state, Some(&a.id), Some(chrono::Utc::now() + chrono::Duration::seconds(5))).await.is_empty());
    let mut closed = auditor::close_cards(&e.state, Some(&a.id), Some(before)).await;
    closed.sort();
    assert_eq!(closed, vec!["Bash".to_string(), "audit_challenge".to_string()]);
    assert_eq!(status(marked).await, "expired");
    assert_eq!(status(legacy).await, "expired");
    assert_eq!(status(plain.clone()).await, "waiting", "not an audit card");
    assert_eq!(status(others.clone()).await, "waiting", "another bot's");

    // A restart closes every audit card left open
    restart(&e).await;
    assert_eq!(status(others).await, "expired");
    assert_eq!(status(plain).await, "waiting");
}

/// The fresh-eyes label of a task's first audit.
async fn label(e: &Env, tid: &str) -> Value {
    person(e, "GET", &format!("/api/tasks/{tid}/risks"), None).await["audits"][0]["fresh_eyes"].clone()
}

/// B1: the rules for a written spec, and which audit stage runs with fresh eyes.
#[tokio::test]
async fn spec_rules_and_fresh_stages() {
    use kwnt::db::missions::TaskEvent;
    assert!(auditor::stage_is_fresh("challenge"));
    assert!(!auditor::stage_is_fresh("rebuttal"), "the owner answers for its own work");

    assert_eq!(auditor::parse_spec(&Value::Null), Ok(None));
    assert_eq!(auditor::parse_spec(&json!(["  It opens  ", "Rows match"])), Ok(Some(vec!["It opens".into(), "Rows match".into()])));
    let nine: Vec<String> = (0..9).map(|i| format!("line {i}")).collect();
    for bad in [json!("one line"), json!([]), json!(["ok", "  "]), json!(["ok", 3]), json!(nine), json!(["x".repeat(301)])] {
        assert!(auditor::parse_spec(&bad).is_err(), "{bad}");
    }
    assert!(auditor::parse_spec(&json!(["x".repeat(300)])).is_ok());

    let ev = |kind: &str, actor: &str, detail: Value| TaskEvent {
        id: 0,
        task_id: "t".into(),
        mission_id: None,
        kind: kind.into(),
        actor: actor.into(),
        from_state: None,
        to_state: None,
        detail: detail.to_string(),
        created_at: chrono::Utc::now(),
    };
    // No spec: the acceptance, one line per criterion, bullets and numbers dropped
    let s = auditor::spec_from(&[], Some("own"), "- The file opens\n2. Rows match\n\n* No secrets");
    assert_eq!((s.source, s.lines.clone()), ("acceptance", vec!["The file opens".to_string(), "Rows match".into(), "No secrets".into()]));
    assert_eq!(auditor::spec_from(&[], Some("own"), "  ").source, "none");
    // The owner's latest spec wins; another bot's never counts
    let events = [
        ev("spec", "own", json!({"lines": ["first"]})),
        ev("spec", "own", json!({"lines": ["second", "third"]})),
        ev("spec", "other", json!({"lines": ["NOT_THE_OWNERS"]})),
        ev("note", "own", json!({"note": "a note"})),
    ];
    let s = auditor::spec_from(&events, Some("own"), "The file opens");
    assert_eq!((s.source, s.lines), ("written", vec!["second".to_string(), "third".into()]));
    assert_eq!(auditor::spec_from(&events[2..], Some("own"), "").source, "none");
    assert_eq!(auditor::spec_from(&events, None, "").source, "none", "a task with no owner has no written spec");
}

/// B1: a high-impact task's owner writes its spec first, on its own and only while working; the
/// challenger is told to check the result against it, and the audit's label says it saw the spec.
#[tokio::test]
async fn a_spec_comes_first_and_the_challenger_checks_against_it() {
    let e = setup().await;
    person(&e, "POST", "/api/settings", Some(json!({"auditor": "off"}))).await;
    let (owner, other) = (bot(&e, "Owner").await, bot(&e, "Other").await);
    let t = task(&e, Some(&owner), 3, "ready").await;
    assert!(auditor::is_high_impact(&t));
    assert!(!auditor::is_high_impact(&task(&e, Some(&owner), 1, "ready").await));
    e.state.db.claim_task(&t.id, &owner.id, None, None, 600_000, false, &owner.id).await.unwrap().unwrap();
    let say = |args: Value| {
        let mut a = args;
        a["task_id"] = json!(t.id);
        a
    };

    // Only the holder writes it; it's strict; never together with a hand-in
    let (_, err, _) = tool(&e, &other, "task_update", say(json!({"spec": ["It opens"]}))).await;
    assert!(err, "not the holder");
    let (_, err, text) = tool(&e, &owner, "task_update", say(json!({"spec": ["ok", ""]}))).await;
    assert!(err && text.contains("non-empty"), "{text}");
    let (_, err, text) = tool(&e, &owner, "task_update", say(json!({"spec": ["The export opens"], "status": "review"}))).await;
    assert!(err && text.contains("on its own"), "{text}");
    assert_eq!(e.state.db.get_task(&t.id).await.unwrap().unwrap().state, "working", "the hand-in was refused with it");

    let (v, err, text) = tool(&e, &owner, "task_update", say(json!({"spec": ["The CSV has a header row", "Row count matches the source"]}))).await;
    assert!(!err, "{text}");
    assert_eq!(v["spec"], json!(["The CSV has a header row", "Row count matches the source"]));
    e.state.db.log_task_event(&t.id, auditor::SPEC_EVENT, &other.id, &json!({"lines": ["FAKE_SPEC_LINE"]})).await.unwrap();
    let spec = auditor::spec_of(&e.state, &t).await;
    assert_eq!((spec.source, spec.lines.len()), ("written", 2));

    // Handed in: no spec after the result
    let (_, err, text) = tool(&e, &owner, "task_update", say(json!({"status": "review"}))).await;
    assert!(!err, "{text}");
    let (_, err, text) = tool(&e, &owner, "task_update", say(json!({"spec": ["Written after the result"]}))).await;
    assert!(err, "{text}");
    assert_eq!(auditor::spec_of(&e.state, &t).await.lines[0], "The CSV has a header row");

    // The challenger checks against the spec, numbered
    let a = open_audit(&e, &t).await;
    let p = auditor::challenge_prompt(&e.state, &a, &t, &owner).await;
    assert!(p.contains("Spec Owner wrote before handing in"), "{p}");
    assert!(p.contains("1. The CSV has a header row\n2. Row count matches the source"), "{p}");
    assert!(p.contains("start it with that line's number"), "{p}");
    assert!(!p.contains("FAKE_SPEC_LINE"), "{p}");

    // Its label: what the challenger saw, checked once its challenge is in
    assert_eq!(label(&e, &t.id).await["checked"], false);
    assert_eq!(label(&e, &t.id).await["saw"], json!([]), "no fresh-eyes event yet, as for audits before 0.8.0");
    let saw = json!({"audit_id": a.id, "saw": ["spec", "result"], "spec_source": "written", "spec_lines": 2});
    e.state.db.log_task_event(&t.id, auditor::FRESH_EVENT, "kwant", &saw).await.unwrap();
    assert_eq!(label(&e, &t.id).await["checked"], false, "the challenge isn't in yet");
    assert!(e.state.db.move_audit(&a.id, "challenge", "rebuttal", None).await.unwrap());
    assert_eq!(
        label(&e, &t.id).await,
        json!({"checked": true, "saw": ["spec", "result"], "spec_source": "written", "reviewer_kwant_id": a.challenger_kwant_id})
    );
    assert_ne!(a.challenger_kwant_id, owner.id);
}

// 14a: a routine run with no check of its own earns its audit.

async fn routine(e: &Env, owner: &Kwant, name: &str) -> kwnt::db::continuity::RoutineRow {
    e.state.db.create_routine(&routine_input(owner, name, "Post the digest", None)).await.unwrap()
}

fn routine_input(owner: &Kwant, name: &str, instructions: &str, acceptance: Option<&str>) -> kwnt::db::continuity::NewRoutine {
    kwnt::db::continuity::NewRoutine {
        kwant_id: owner.id.clone(),
        channel_id: None,
        name: name.into(),
        instructions: instructions.into(),
        schedule: json!({"kind": "daily", "time": "09:00"}).to_string(),
        enabled: false,
        next_run_at: None,
        thread_id: None,
        context_message_id: None,
        origin: None,
        suggestion_id: None,
        task_class: None,
        acceptance: acceptance.map(String::from),
        checks: None,
    }
}

/// One run of `r` that reached review, as the routine listener makes it (owned, no checks).
async fn run_in_review(e: &Env, r: &kwnt::db::continuity::RoutineRow, priority: i64) -> Task {
    let run = e.state.db.start_routine_run(&r.id, "schedule", "ok", None).await.unwrap();
    let t = NewTask {
        title: format!("Routine: {}", r.name),
        acceptance: r.acceptance.clone().unwrap_or_else(|| r.instructions.clone()),
        state: "review".into(),
        priority,
        owner_kwant_id: Some(r.kwant_id.clone()),
        budget_tokens: 0,
        max_attempts: 3,
        source_kind: "routine".into(),
        source_id: Some(run.id),
        created_by: "kwant".into(),
        ..Default::default()
    };
    e.state.db.create_task(&SpaceId::default_space(), &t).await.unwrap()
}

async fn last_event(e: &Env, tid: &str, kind: &str) -> Value {
    let evs = e.state.db.task_events(tid, 200).await.unwrap();
    evs.into_iter().rev().find(|ev| ev.kind == kind).map(|ev| ev.detail_value()).unwrap_or(Value::Null)
}

/// Audits `t` the way a move to review does, without driving the turns: `Some(trigger)` when it
/// started.
async fn review(e: &Env, t: &Task) -> Option<&'static str> {
    let trigger = auditor::review_trigger(&e.state, t).await?;
    auditor::start(&e.state, t, trigger).await.ok().map(|_| trigger)
}

#[tokio::test]
async fn a_routine_run_is_audited_first_then_at_most_weekly() {
    let e = setup().await;
    let (owner, _other) = (bot(&e, "Ann").await, bot(&e, "Ben").await);
    auditor_on(&e, 50).await;
    let r = routine(&e, &owner, "Daily digest").await;

    // First run: audited, and the audit records what the routine said
    let first = run_in_review(&e, &r, 1).await;
    assert_eq!(review(&e, &first).await, Some("low_confidence"));
    let started = last_event(&e, &first.id, "audit_started").await;
    assert_eq!((started["routine_id"].as_str(), started["owner"].as_str(), started["source_kind"].as_str()), (Some(r.id.as_str()), Some(owner.id.as_str()), Some("routine")), "{started}");
    assert_eq!(started["routine_fp"].as_str(), Some(auditor::routine_fingerprint("Post the digest", None).as_str()), "{started}");

    // Second run the next day: skipped, and the task says why and since when
    let second = run_in_review(&e, &r, 1).await;
    assert_eq!(review(&e, &second).await, None);
    assert!(e.state.db.audits_of(&second.id).await.unwrap().is_empty());
    let skipped = last_event(&e, &second.id, "audit_skipped").await;
    assert_eq!(skipped["reason"], auditor::ROUTINE_CHECKED, "{skipped}");
    assert_eq!(skipped["last_audit_task_id"].as_str(), Some(first.id.as_str()), "{skipped}");
    assert!(skipped["last_audit_at"].is_string() && skipped["next_audit_from"].is_string(), "{skipped}");

    // Six days later still skipped; at seven days due again
    e.state.db.exec_raw_for_test(&format!("UPDATE task_audits SET created_at = '{}' WHERE task_id = '{}'", (chrono::Utc::now() - chrono::Duration::days(6)).to_rfc3339(), first.id)).await.unwrap();
    assert_eq!(review(&e, &run_in_review(&e, &r, 1).await).await, None, "6 days");
    e.state.db.exec_raw_for_test(&format!("UPDATE task_audits SET created_at = '{}' WHERE task_id = '{}'", (chrono::Utc::now() - chrono::Duration::days(7)).to_rfc3339(), first.id)).await.unwrap();
    let week = run_in_review(&e, &r, 1).await;
    assert_eq!(review(&e, &week).await, Some("low_confidence"), "7 days");
    assert_eq!(review(&e, &run_in_review(&e, &r, 1).await).await, None, "the weekly one counts as the last");
}

#[tokio::test]
async fn a_routine_run_after_its_instructions_or_acceptance_change_is_audited() {
    let e = setup().await;
    let (owner, other) = (bot(&e, "Ann").await, bot(&e, "Ben").await);
    auditor_on(&e, 50).await;
    let r = routine(&e, &owner, "Daily digest").await;
    assert_eq!(review(&e, &run_in_review(&e, &r, 1).await).await, Some("low_confidence"));
    assert_eq!(review(&e, &run_in_review(&e, &r, 1).await).await, None);

    // New instructions: the next run is audited, the one after isn't
    let r = e.state.db.update_routine(&r.id, &routine_input(&owner, "Daily digest", "Post the digest and the top 3 links", None)).await.unwrap().unwrap();
    assert_eq!(review(&e, &run_in_review(&e, &r, 1).await).await, Some("low_confidence"), "instructions changed");
    assert_eq!(review(&e, &run_in_review(&e, &r, 1).await).await, None);

    // A new acceptance too; renaming it or its schedule isn't a change of what it does
    let r = e.state.db.update_routine(&r.id, &routine_input(&owner, "Daily digest", "Post the digest and the top 3 links", Some("3 links, each opens"))).await.unwrap().unwrap();
    assert_eq!(review(&e, &run_in_review(&e, &r, 1).await).await, Some("low_confidence"), "acceptance changed");
    let r = e.state.db.update_routine(&r.id, &routine_input(&owner, "Morning digest", "Post the digest and the top 3 links", Some("3 links, each opens"))).await.unwrap().unwrap();
    assert_eq!(review(&e, &run_in_review(&e, &r, 1).await).await, None, "renamed only");

    // An audit from before 14a (its event has no fingerprint) doesn't hold the next run back
    let legacy = run_in_review(&e, &r, 1).await;
    e.state.db.create_audit(&legacy.id, &legacy.space_id, 1, "low_confidence", &other.id, &owner.id).await.unwrap().unwrap();
    assert_eq!(e.state.db.last_routine_audit(&r.id).await.unwrap().unwrap().fingerprint, None);
    assert_eq!(review(&e, &run_in_review(&e, &r, 1).await).await, Some("low_confidence"), "no fingerprint");
}

#[tokio::test]
async fn an_audit_that_never_checked_does_not_count_for_its_routine() {
    let e = setup().await;
    let (owner, _other) = (bot(&e, "Ann").await, bot(&e, "Ben").await);
    auditor_on(&e, 50).await;
    let r = routine(&e, &owner, "Daily digest").await;
    let first = run_in_review(&e, &r, 1).await;
    assert_eq!(review(&e, &first).await, Some("low_confidence"));
    for status in ["failed", "skipped", "interrupted"] {
        e.state.db.exec_raw_for_test(&format!("UPDATE task_audits SET status = '{status}' WHERE task_id = '{}'", first.id)).await.unwrap();
        let next = run_in_review(&e, &r, 1).await;
        assert_eq!(auditor::review_trigger(&e.state, &next).await, Some("low_confidence"), "{status}");
    }
}

#[tokio::test]
async fn high_priority_routine_runs_hand_offs_and_other_tasks_are_audited_as_before() {
    let e = setup().await;
    let (owner, _other) = (bot(&e, "Ann").await, bot(&e, "Ben").await);
    auditor_on(&e, 50).await;
    let r = routine(&e, &owner, "Daily digest").await;
    assert_eq!(review(&e, &run_in_review(&e, &r, 1).await).await, Some("low_confidence"));
    // Marked high priority: audited every run
    for _ in 0..2 {
        assert_eq!(review(&e, &run_in_review(&e, &r, 2).await).await, Some("high_impact"));
    }
    // A low-priority run is still held back by the audits above
    assert_eq!(review(&e, &run_in_review(&e, &r, 1).await).await, None);

    // Hand-offs and person tasks with no check: every one, as before
    for _ in 0..2 {
        let d = task(&e, Some(&owner), 1, "review").await;
        e.state.db.exec_raw_for_test(&format!("UPDATE tasks SET source_kind = 'delegation', source_id = 'd-{}' WHERE id = '{}'", d.id, d.id)).await.unwrap();
        let d = e.state.db.get_task(&d.id).await.unwrap().unwrap();
        assert_eq!(review(&e, &d).await, Some("low_confidence"), "hand-off");
        assert_eq!(review(&e, &task(&e, Some(&owner), 1, "review").await).await, Some("low_confidence"), "person task");
    }
    // A routine run whose routine is gone is treated like any task
    let gone = run_in_review(&e, &r, 1).await;
    e.state.db.delete_routine(&r.id).await.unwrap();
    assert_eq!(auditor::review_trigger(&e.state, &gone).await, Some("low_confidence"));
}

#[tokio::test]
async fn the_daily_cap_still_holds_and_a_capped_run_does_not_count() {
    let e = setup().await;
    let (owner, _other) = (bot(&e, "Ann").await, bot(&e, "Ben").await);
    auditor_on(&e, 1).await;
    let (a, b) = (routine(&e, &owner, "Digest A").await, routine(&e, &owner, "Digest B").await);
    assert_eq!(review(&e, &run_in_review(&e, &a, 1).await).await, Some("low_confidence"));
    // Routine B's first run is due but today's cap is used: skipped for the cap
    let capped = run_in_review(&e, &b, 1).await;
    assert_eq!(auditor::review_trigger(&e.state, &capped).await, Some("low_confidence"));
    assert!(auditor::start(&e.state, &capped, "low_confidence").await.unwrap_err().contains("cap"));
    assert_eq!(last_event(&e, &capped.id, "audit_skipped").await["reason"], "daily_cap");
    // So B's next run is still its first check
    assert_eq!(auditor::review_trigger(&e.state, &run_in_review(&e, &b, 1).await).await, Some("low_confidence"));
}

#[test]
fn routine_due_rules() {
    use kwnt::db::auditor::RoutineAudit;
    let now = chrono::Utc::now();
    let fp = auditor::routine_fingerprint("Post the digest", None);
    assert_eq!(fp, auditor::routine_fingerprint("  Post the digest\n", Some("")), "whitespace and an empty acceptance are no change");
    assert_ne!(fp, auditor::routine_fingerprint("Post the digest", Some("x")));
    assert_ne!(auditor::routine_fingerprint("ab", Some("c")), auditor::routine_fingerprint("a", Some("bc")), "fields are separated");
    let at = |days: i64, fp: Option<&str>| RoutineAudit { audit_id: "a".into(), task_id: "t".into(), created_at: now - chrono::Duration::days(days), fingerprint: fp.map(String::from) };
    assert!(auditor::routine_due(None, &fp, now));
    assert!(!auditor::routine_due(Some(&at(0, Some(&fp))), &fp, now));
    assert!(!auditor::routine_due(Some(&at(6, Some(&fp))), &fp, now));
    assert!(auditor::routine_due(Some(&at(7, Some(&fp))), &fp, now));
    assert!(auditor::routine_due(Some(&at(1, Some("other"))), &fp, now));
    assert!(auditor::routine_due(Some(&at(1, None)), &fp, now));
}
