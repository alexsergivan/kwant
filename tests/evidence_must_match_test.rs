//! evidence-must-match (Radar's 2026-12-07 weekly, finding 1): a criterion with `needs` counts as
//! met only with linked evidence of that kind on the task, so a bot's one-line note can't prove
//! "tests pass". Only the lead or the person sets or clears `needs`; without it nothing changes.
//! The contract view, the person's contract route and the Inbox must agree.

use axum::{
    body::{to_bytes, Body},
    http::{Request, StatusCode},
    Router,
};
use kwnt::{
    broker::PermissionBroker,
    config::Config,
    db::{
        missions::{NewEvidence, NewTask, TaskChange},
        models::NewChannel,
        spaces::SpaceId,
        Database,
    },
    router::LayaRouter,
    server::{
        create_router,
        missions::contract::{self, Role},
        AppState,
    },
    tools::ToolRunner,
};
use serde_json::{json, Value};
use tempfile::{tempdir, TempDir};
use tower::ServiceExt;

async fn setup() -> (Router, AppState, TempDir) {
    let tmp = tempdir().unwrap();
    let db = Database::init(tmp.path()).await.unwrap();
    db.set_setting("keep_going_turns", "0").await.unwrap();
    let config = Config { data_dir: tmp.path().to_path_buf(), ..Config::default() };
    let state = AppState::new(config.clone(), db, ToolRunner::new(tmp.path().join("workspace")), PermissionBroker::new(), LayaRouter::new(config.laya_url.clone()));
    (create_router(state.clone()), state, tmp)
}

async fn call(app: &Router, method: &str, uri: &str, body: Option<Value>) -> (StatusCode, Value) {
    let req = Request::builder().method(method).uri(uri).header("content-type", "application/json");
    let req = req.body(body.map(|b| Body::from(b.to_string())).unwrap_or_else(Body::empty)).unwrap();
    let resp = app.clone().oneshot(req).await.unwrap();
    let status = resp.status();
    let bytes = to_bytes(resp.into_body(), usize::MAX).await.unwrap();
    (status, serde_json::from_slice(&bytes).unwrap_or_else(|_| Value::String(String::from_utf8_lossy(&bytes).into())))
}

fn change(reason: &str) -> TaskChange {
    TaskChange { kind: "state".into(), reason: Some(reason.into()), ..Default::default() }
}

/// A task of the second bot, in review in a channel the first bot leads, with a note and a check
/// output attached. Returns (task id, note id, check output id).
async fn task_in_review(state: &AppState) -> (String, String, String) {
    let space = SpaceId::default_space();
    let kwants = state.db.list_kwants(&space).await.unwrap();
    let (lead, owner) = (kwants[0].id.clone(), kwants[1].id.clone());
    let chan = state
        .db
        .create_channel(&space, &NewChannel { name: "ops".into(), description: None, lead_kwant_id: lead.clone(), member_kwants: vec![lead.clone(), owner.clone()], routing_mode: "auto".into() })
        .await
        .unwrap();
    let t = state
        .db
        .create_task(&space, &NewTask {
            title: "Fix the login retry".into(),
            acceptance: "- tests pass\n- reply sent".into(),
            state: "ready".into(),
            owner_kwant_id: Some(owner.clone()),
            max_attempts: 10,
            source_kind: "person".into(),
            channel_id: Some(chan.id.clone()),
            created_by: "person".into(),
            ..Default::default()
        })
        .await
        .unwrap();
    state.db.claim_task(&t.id, &owner, None, None, 600_000, false, &owner).await.unwrap().unwrap();
    assert!(state.db.move_task(&t.id, "working", "review", &owner, &change("done")).await.unwrap());
    let ev = |kind: &str, label: &str, excerpt: &str| NewEvidence {
        task_id: t.id.clone(),
        kind: kind.into(),
        label: label.into(),
        excerpt: Some(excerpt.into()),
        captured_by: owner.clone(),
        ..Default::default()
    };
    let note = state.db.add_evidence(&ev("note", "Tests", "tests pass")).await.unwrap();
    let out = state.db.add_evidence(&ev("check_output", "command check: passed", "test result: ok. 12 passed")).await.unwrap();
    (t.id, note.id, out.id)
}

fn criterion<'a>(v: &'a Value, id: &str) -> &'a Value {
    v["criteria"].as_array().unwrap().iter().find(|k| k["id"] == id).unwrap_or_else(|| panic!("{id} missing from {v}"))
}

async fn inbox_status(app: &Router, task: &str, text: &str) -> String {
    let (s, v) = call(app, "GET", "/api/inbox", None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let item = v["items"].as_array().unwrap().iter().find(|i| i["id"] == task).unwrap_or_else(|| panic!("{task} missing from {v}"));
    let row = item["criteria"].as_array().unwrap().iter().find(|k| k["text"] == text).unwrap_or_else(|| panic!("{text} missing from {item}"));
    row["status"].as_str().unwrap().to_string()
}

#[tokio::test]
async fn a_note_cant_prove_a_criterion_that_needs_a_check_output() {
    let (app, state, _tmp) = setup().await;
    let (tid, note, out) = task_in_review(&state).await;
    let task = state.db.get_task(&tid).await.unwrap().unwrap();

    // The lead says c1 needs a check's output; c2 keeps today's rule
    let v = contract::write(&state, &task, &json!({"criteria": [{"id": "c1", "needs": "check_output"}]}), Role::Lead, "lead").await.unwrap();
    assert_eq!(criterion(&v, "c1")["needs"], "check_output", "{v}");
    assert_eq!(criterion(&v, "c2")["needs"], Value::Null, "{v}");

    // The owner marks both met with its one-line note
    let body = json!({"criteria": [{"id": "c1", "status": "met", "evidence": [note]}, {"id": "c2", "status": "met", "evidence": [note]}]});
    let v = contract::write(&state, &task, &body, Role::Owner, "owner").await.unwrap();
    assert_eq!(criterion(&v, "c1")["claim"], true, "a note isn't a check's output: {v}");
    assert_eq!(criterion(&v, "c2")["claim"], false, "without needs a note still backs it: {v}");
    assert_eq!(v["complete"], false);
    assert_eq!(v["missing"], json!(["c1 met without check_output evidence (a claim)"]));

    // The person's view and the Inbox agree
    let (s, got) = call(&app, "GET", &format!("/api/tasks/{tid}/contract"), None).await;
    assert_eq!(s, StatusCode::OK, "{got}");
    assert_eq!((criterion(&got["contract"], "c1")["claim"].clone(), criterion(&got["contract"], "c1")["needs"].clone()), (json!(true), json!("check_output")));
    assert_eq!(inbox_status(&app, &tid, "tests pass").await, "claim_only");
    assert_eq!(inbox_status(&app, &tid, "reply sent").await, "met");

    // Linking the check's output backs it everywhere
    let v = contract::write(&state, &task, &json!({"criteria": [{"id": "c1", "evidence": [note, out]}]}), Role::Owner, "owner").await.unwrap();
    assert_eq!((criterion(&v, "c1")["claim"].clone(), v["complete"].clone()), (json!(false), json!(true)), "{v}");
    assert_eq!(inbox_status(&app, &tid, "tests pass").await, "met");

    // A failed check's output backs it nowhere
    let failed = NewEvidence { task_id: tid.clone(), kind: "check_output".into(), label: "command check: failed".into(), excerpt: Some("test result: FAILED. 1 failed".into()), captured_by: "kwant".into(), ..Default::default() };
    let failed = state.db.add_evidence(&failed).await.unwrap();
    let v = contract::write(&state, &task, &json!({"criteria": [{"id": "c1", "evidence": [failed.id]}]}), Role::Owner, "owner").await.unwrap();
    assert_eq!((criterion(&v, "c1")["claim"].clone(), v["complete"].clone()), (json!(true), json!(false)), "{v}");
    assert_eq!(v["missing"], json!(["c1 met without check_output evidence (a claim)"]));
    assert_eq!(inbox_status(&app, &tid, "tests pass").await, "claim_only");
}

#[tokio::test]
async fn the_owner_cant_set_lower_or_clear_needs() {
    let (app, state, _tmp) = setup().await;
    let (tid, note, _) = task_in_review(&state).await;
    let task = state.db.get_task(&tid).await.unwrap().unwrap();
    contract::write(&state, &task, &json!({"criteria": [{"id": "c1", "needs": "check_output"}]}), Role::Lead, "lead").await.unwrap();

    for (body, want) in [
        (json!({"criteria": [{"id": "c1", "needs": "note"}]}), "criterion c1"),
        (json!({"criteria": [{"id": "c1", "needs": null}]}), "criterion c1"),
        (json!({"criteria": [{"id": "c2", "needs": "file"}]}), "criterion c2"),
        (json!({"criteria": [{"text": "my own check", "needs": "file"}]}), "only the lead or the person"),
    ] {
        let e = contract::write(&state, &task, &body, Role::Owner, "owner").await.unwrap_err();
        assert!(e.contains(want), "{body}: {e}");
    }
    // Nothing changed
    let v = contract::json_of(&state, &tid).await;
    assert_eq!((criterion(&v, "c1")["needs"].clone(), criterion(&v, "c2")["needs"].clone(), v["criteria"].as_array().unwrap().len()), (json!("check_output"), Value::Null, 2), "{v}");

    // A kind that doesn't exist is refused for the person too
    let (s, e) = call(&app, "PUT", &format!("/api/tasks/{tid}/contract"), Some(json!({"criteria": [{"id": "c1", "needs": "proof"}]}))).await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "{e}");
    // The person may clear it; then the note backs c1 again
    let (s, v) = call(&app, "PUT", &format!("/api/tasks/{tid}/contract"), Some(json!({"criteria": [{"id": "c1", "needs": null, "status": "met", "evidence": [note]}]}))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!((criterion(&v["contract"], "c1")["needs"].clone(), criterion(&v["contract"], "c1")["claim"].clone()), (Value::Null, json!(false)), "{v}");
}

#[tokio::test]
async fn a_contract_stored_before_needs_reads_as_before() {
    let (app, state, _tmp) = setup().await;
    let (tid, note, _) = task_in_review(&state).await;
    let body = json!({"must_not_change": [], "criteria": [
        {"id": "c1", "text": "tests pass", "status": "met", "evidence": [note], "by": "acceptance", "round_added": 1},
        {"id": "c2", "text": "reply sent", "status": "met", "evidence": [], "by": "acceptance", "round_added": 1},
    ], "open_issues": [], "risk_flags": []});
    state.db.put_contract(&tid, &body, "owner", &json!({"by": "owner"})).await.unwrap();
    let v = contract::json_of(&state, &tid).await;
    assert_eq!((criterion(&v, "c1")["needs"].clone(), criterion(&v, "c1")["claim"].clone(), criterion(&v, "c2")["claim"].clone()), (Value::Null, json!(false), json!(true)), "{v}");
    assert_eq!(inbox_status(&app, &tid, "tests pass").await, "met");
    assert_eq!(inbox_status(&app, &tid, "reply sent").await, "claim_only");
}
