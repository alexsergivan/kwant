//! space-needs-you-count: `GET /api/spaces` gives each space `counts.needs_you`, the open things
//! there that wait on the person (the Inbox's Waiting on you and the pre-push cards holding a
//! push), next to `unread`, which keeps its meaning.

use axum::{
    body::{to_bytes, Body},
    http::{Request, StatusCode},
    Router,
};
use kwnt::{
    broker::{ApprovalDecision, ApprovalRequest, PermissionBroker},
    config::Config,
    db::{
        dev_prepush::{BLOCKED, NEEDS_YOU_TRIES},
        missions::{NewTask, TaskChange},
        models::{Kwant, NewApproval, NewChannel, NewKwant, NewMessage},
        questions::QuestionPlace,
        spaces::{NewSpace, SpaceId},
        threads::NewDelegation,
        verifier::NewVerdict,
        Database,
    },
    router::LayaRouter,
    server::{create_router, AppState},
    tools::ToolRunner,
};
use serde_json::{json, Value};
use tempfile::{tempdir, TempDir};
use tokio::sync::oneshot;
use tower::ServiceExt;

async fn setup() -> (Router, AppState, TempDir) {
    let tmp = tempdir().unwrap();
    let db = Database::init(tmp.path()).await.unwrap();
    db.set_setting("keep_going_turns", "0").await.unwrap();
    let config = Config {
        data_dir: tmp.path().to_path_buf(),
        ..Config::default()
    };
    let state = AppState::new(
        config.clone(),
        db,
        ToolRunner::new(tmp.path().join("workspace")),
        PermissionBroker::new(),
        LayaRouter::new(config.laya_url.clone()),
    );
    (create_router(state.clone()), state, tmp)
}

async fn get(app: &Router, uri: &str) -> Value {
    let req = Request::builder().method("GET").uri(uri).body(Body::empty()).unwrap();
    let resp = app.clone().oneshot(req).await.unwrap();
    let status = resp.status();
    let bytes = to_bytes(resp.into_body(), usize::MAX).await.unwrap();
    assert_eq!(status, StatusCode::OK, "{uri}: {}", String::from_utf8_lossy(&bytes));
    serde_json::from_slice(&bytes).unwrap()
}

/// The space's `counts` as `GET /api/spaces` lists them, checked against `GET /api/spaces/:id`.
async fn counts(app: &Router, space: &SpaceId) -> Value {
    let list = get(app, "/api/spaces").await;
    let row = list.as_array().unwrap().iter().find(|s| s["id"] == space.as_str()).unwrap_or_else(|| panic!("{space:?} missing from {list}")).clone();
    let one = get(app, &format!("/api/spaces/{}", space.as_str())).await;
    assert_eq!(one["counts"], row["counts"], "the list and the one space agree");
    row["counts"].clone()
}

fn needs_you(c: &Value) -> i64 {
    c["needs_you"].as_i64().unwrap_or_else(|| panic!("counts.needs_you is an integer: {c}"))
}

async fn kwant(state: &AppState, space: &SpaceId, name: &str) -> Kwant {
    state
        .db
        .create_kwant(space, &NewKwant {
            name: name.into(),
            title: format!("{name} the tester"),
            persona_prompt: "Test persona".into(),
            soul: String::new(),
            avatar_sprite: "s".into(),
            driver_type: "api".into(),
            preferred_model: "claude".into(),
        })
        .await
        .unwrap()
}

async fn other_space(state: &AppState) -> SpaceId {
    let s = state.db.create_space(&NewSpace { name: "Side project".into(), icon: "🧪".into(), color: None, this_machine_enabled: false }).await.unwrap();
    SpaceId::new(s.id)
}

async fn question(state: &AppState, kwant: &Kwant, text: &str) -> String {
    let place = QuestionPlace { kwant_id: kwant.id.clone(), direct_kwant_id: Some(kwant.id.clone()), ..Default::default() };
    state.db.create_question(&place, text, &["Yes".into(), "No".into()]).await.unwrap().id
}

/// An approval the broker still waits on (a live card), as a permission prompt leaves it, and
/// the receiver its tool call waits on. Keep the receiver while the card should be live:
/// `resolve` is true only when a waiter hears the decision, so a dropped one makes it false.
async fn live_approval(state: &AppState, kwant: &Kwant, tool: &str) -> (String, oneshot::Receiver<ApprovalDecision>) {
    let a = state
        .db
        .save_approval(&NewApproval {
            turn_id: "turn-gone".into(),
            kwant_id: kwant.id.clone(),
            tool_name: format!("mcp__mail__{tool}"),
            parameters: json!({"server": "mail", "tool": tool, "arguments": {"to": "me@example.com"}}),
        })
        .await
        .unwrap();
    let rx = state.broker.request_approval(ApprovalRequest { id: a.id.clone(), kwant_id: kwant.id.clone(), tool_name: a.tool_name.clone(), details: json!({}) }).await;
    (a.id, rx)
}

/// A hand-off from `lead` to `spec` that finished with a result: one unseen finished item.
async fn finished(state: &AppState, lead: &str, spec: &str, title: &str) {
    let (_, d) = state
        .db
        .create_delegation(&NewDelegation {
            lead_kwant_id: lead.into(),
            specialist_kwant_id: spec.into(),
            origin_channel_id: None,
            origin_kwant_id: Some(lead.into()),
            origin_thread_id: None,
            team_id: None,
            task: format!("do {title}"),
            title: title.into(),
            continue_lead: false,
            depth: 1,
            follow_up_at: None,
        })
        .await
        .unwrap();
    assert!(state.db.mark_delegation_running(&d.id).await.unwrap());
    let m = state
        .db
        .insert_message(&NewMessage {
            channel_id: None,
            direct_kwant_id: Some(spec.into()),
            sender_role: "kwant".into(),
            sender_id: spec.into(),
            text: format!("{title}: done."),
            reasoning_content: None,
            tool_calls: None,
            tokens_used: 1,
        })
        .await
        .unwrap();
    assert!(state.db.finish_delegation(&d.id, "completed", None, Some(&m.id)).await.unwrap());
}

fn change(reason: &str) -> TaskChange {
    TaskChange { kind: "state".into(), reason: Some(reason.into()), ..Default::default() }
}

/// A task of `owner` taken through `working → review`, sent back `backs` times on the way.
async fn review_task(state: &AppState, owner: &str, title: &str, channel: &str, backs: usize) -> String {
    let t = state
        .db
        .create_task(&SpaceId::default_space(), &NewTask {
            title: title.into(),
            acceptance: "- It works".into(),
            state: "ready".into(),
            owner_kwant_id: Some(owner.into()),
            max_attempts: 10,
            source_kind: "person".into(),
            channel_id: Some(channel.into()),
            created_by: "person".into(),
            ..Default::default()
        })
        .await
        .unwrap();
    let db = &state.db;
    db.claim_task(&t.id, owner, None, None, 600_000, false, owner).await.unwrap().unwrap();
    for n in 0..backs {
        assert!(db.move_task(&t.id, "working", "review", owner, &change(&format!("done, round {}", n + 1))).await.unwrap());
        assert!(db.move_task(&t.id, "review", "ready", "person", &change(&format!("Also handle case {}", n + 1))).await.unwrap());
        db.claim_task(&t.id, owner, None, None, 600_000, false, owner).await.unwrap().unwrap();
    }
    assert!(db.move_task(&t.id, "working", "review", owner, &change("Done")).await.unwrap());
    t.id
}

async fn verdict(state: &AppState, task_id: &str, result: &str) {
    state
        .db
        .add_verdict(&NewVerdict {
            task_id: task_id.into(),
            attempt: 1,
            round: 1,
            verdict: result.into(),
            confidence: "high".into(),
            risk_tier: "low".into(),
            risk_reasons: json!([]),
            steps: json!([{"status": "passed"}]),
            findings: json!([]),
            couldnt_verify: json!([]),
            model: Some("gpt-5.5".into()),
            difference: "model".into(),
            check_id: None,
            next: if result == "pass" { "counted" } else { "held_for_you" }.into(),
            summary: format!("The verifier says {result}."),
            ..Default::default()
        })
        .await
        .unwrap();
}

/// The brief's fixture: 1 open question + 1 open approval + 3 unseen finished items make
/// `needs_you` 2 while `unread` stays what it was (5, as `/api/away` counts it). Answering the
/// question and settling the approval each take one off. Another space's asks never count.
#[tokio::test]
async fn needs_you_counts_the_asks_not_the_unread_items_and_stays_in_its_space() {
    let (app, state, _tmp) = setup().await;
    let home = SpaceId::default_space();
    let kwants = state.db.list_kwants(&home).await.unwrap();
    let (lead, spec) = (kwants[0].clone(), kwants[1].clone());
    let side = other_space(&state).await;
    let side_bot = kwant(&state, &side, "Bea").await;

    // Nothing yet: 0, and the field is there for every space
    for s in [&home, &side] {
        let c = counts(&app, s).await;
        assert_eq!((needs_you(&c), c["unread"].as_i64()), (0, Some(0)), "{c}");
    }

    let q = question(&state, &spec, "Ship tonight?").await;
    let (approval, approval_rx) = live_approval(&state, &lead, "send").await;
    for title in ["Write the brief", "Draft the email", "Sort the list"] {
        finished(&state, &lead.id, &spec.id, title).await;
    }

    let c = counts(&app, &home).await;
    assert_eq!(needs_you(&c), 2, "1 question + 1 approval, not the finished items: {c}");
    assert_eq!(c["unread"], 5, "unread still counts every unseen item: {c}");
    let away = get(&app, "/api/away").await;
    assert_eq!(c["unread"], away["unseen"]["total"], "unread keeps its meaning");
    assert_eq!(c["needs_you"], away["unseen"]["waiting"]);
    assert_eq!(needs_you(&counts(&app, &side).await), 0, "the home space's asks don't count in another space");

    // Another space's asks stay there
    let side_q = question(&state, &side_bot, "Which logo?").await;
    let (side_approval, side_rx) = live_approval(&state, &side_bot, "delete").await;
    assert_eq!(needs_you(&counts(&app, &side).await), 2);
    assert_eq!(needs_you(&counts(&app, &home).await), 2, "unchanged by the side space's asks");
    let side_inbox = get(&app, &format!("/api/inbox?space={}", side.as_str())).await;
    assert_eq!(side_inbox["counts"]["waiting_on_you"], 2);

    // An answered question drops out; so does a settled approval
    assert!(state.db.close_question(&q, "answered", Some("Yes")).await.unwrap());
    let c = counts(&app, &home).await;
    assert_eq!(needs_you(&c), 1, "{c}");
    assert!(state.broker.resolve(&approval, ApprovalDecision::AllowOnce).await, "the waiting call hears it");
    assert_eq!(approval_rx.await.unwrap(), ApprovalDecision::AllowOnce);
    let c = counts(&app, &home).await;
    assert_eq!(needs_you(&c), 0, "{c}");
    assert_eq!(c["unread"], 3, "the finished items are still unread: {c}");

    // The side space keeps its own
    assert_eq!(needs_you(&counts(&app, &side).await), 2);
    assert!(state.db.close_question(&side_q, "answered", Some("Yes")).await.unwrap());
    assert!(state.broker.resolve(&side_approval, ApprovalDecision::AllowOnce).await, "the waiting call hears it");
    assert_eq!(side_rx.await.unwrap(), ApprovalDecision::AllowOnce);
    assert_eq!(needs_you(&counts(&app, &side).await), 0);
}

/// `needs_you` is the Inbox's `counts.waiting_on_you` for the same space, review tasks that wait
/// on the person included (a 3rd send-back, a held `needs_you` verdict), and tasks to review
/// left out. A pre-push card holding a push adds one: it needs the person (the Inbox badge
/// counts it too) though it isn't a Waiting-on-you row.
#[tokio::test]
async fn needs_you_matches_the_inboxs_waiting_on_you_plus_held_pushes() {
    let (app, state, _tmp) = setup().await;
    let home = SpaceId::default_space();
    let kwants = state.db.list_kwants(&home).await.unwrap();
    let (lead, spec) = (kwants[0].clone(), kwants[1].clone());
    let chan = state
        .db
        .create_channel(&home, &NewChannel {
            name: "ops".into(),
            description: None,
            lead_kwant_id: lead.id.clone(),
            member_kwants: vec![lead.id.clone(), spec.id.clone()],
            routing_mode: "auto".into(),
        })
        .await
        .unwrap();

    question(&state, &spec, "Ship tonight?").await;
    finished(&state, &lead.id, &spec.id, "Write the brief").await;
    // Waits on the person: sent back 3 times, and a held needs_you verdict
    review_task(&state, &spec.id, "Legend under the plot", &chan.id, 3).await;
    let held = review_task(&state, &lead.id, "Rotate the keys", &chan.id, 0).await;
    verdict(&state, &held, "needs_you").await;
    // To review, not waiting: no verdict, and a pass
    review_task(&state, &spec.id, "Nightly export", &chan.id, 0).await;
    let passed = review_task(&state, &lead.id, "Fix the typo", &chan.id, 0).await;
    verdict(&state, &passed, "pass").await;

    let inbox = get(&app, "/api/inbox").await;
    assert_eq!(inbox["counts"]["waiting_on_you"], 3, "{}", inbox["counts"]);
    let c = counts(&app, &home).await;
    assert_eq!(c["needs_you"], inbox["counts"]["waiting_on_you"], "{c}");

    // A push the pre-push checks keep blocking holds the push for the person once it's out of
    // the bot's own tries (Dec 14, prepush-bots-fix: NEEDS_YOU_TRIES raised from 2 to 5, since
    // every blocker is now the bots' own job to clear first)
    let folder = "/tmp/app";
    let heads = ["aaa111", "bbb222", "ccc333", "ddd444", "eee555"];
    let mut last = None;
    for (i, head) in heads.iter().enumerate() {
        let row = state.db.insert_prepush_card(home.as_str(), &lead.id, folder, "main", head, BLOCKED, None, false).await.unwrap().unwrap();
        assert_eq!(row.tries, i as i64 + 1);
        if row.tries < NEEDS_YOU_TRIES {
            assert_eq!(needs_you(&counts(&app, &home).await), 3, "try {}: not out of the bot's tries yet", row.tries);
        }
        last = Some(row);
    }
    assert_eq!(last.unwrap().tries, NEEDS_YOU_TRIES);
    let inbox_after = get(&app, "/api/inbox").await;
    assert_eq!(inbox_after["counts"]["waiting_on_you"], 3, "not a Waiting-on-you row");
    assert_eq!(inbox_after["counts"]["badge"].as_i64().unwrap(), inbox["counts"]["badge"].as_i64().unwrap() + 1, "the badge counts it");
    assert_eq!(needs_you(&counts(&app, &home).await), 4, "but it needs the person");
}
