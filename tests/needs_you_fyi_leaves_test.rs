//! needs-you-fyi-leaves (Oleks, Dec 12: "auto expire ones that just informative"): a review item
//! with nothing to decide (an FYI item: no checks to settle, nothing held, not sent back, risk not
//! high, no PR) stays in Needs you for 24 hours after it moved to review, then `GET /api/inbox`
//! lists it in Finished (Done, 7 days) and it stops counting in `needs_you`, `badge` and
//! `to_review_older`. The task's state never changes: nothing is approved, sent back, rolled back
//! or deleted.
//!
//! The fixtures follow the shape of the live server (worked-ahead results and routine results with
//! "No required checks yet.", 100 of them from November, two asks), never their contents.

use axum::{
    body::{to_bytes, Body},
    http::{Request, StatusCode},
    Router,
};
use chrono::{DateTime, Duration, Utc};
use kwnt::{
    broker::PermissionBroker,
    config::Config,
    db::{
        missions::{NewCheck, NewTask, TaskChange},
        models::NewApproval,
        questions::QuestionPlace,
        spaces::SpaceId,
        Database,
    },
    router::LayaRouter,
    server::{create_router, AppState},
    tools::ToolRunner,
};
use serde_json::{json, Value};
use sqlx::sqlite::SqlitePoolOptions;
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

async fn inbox(app: &Router, uri: &str) -> Value {
    let req = Request::builder().method("GET").uri(uri).body(Body::empty()).unwrap();
    let resp = app.clone().oneshot(req).await.unwrap();
    let status = resp.status();
    let bytes = to_bytes(resp.into_body(), usize::MAX).await.unwrap();
    let v: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    assert_eq!(status, StatusCode::OK, "{uri}: {v}");
    v
}

fn find<'a>(v: &'a Value, id: &str) -> Option<&'a Value> {
    v["items"].as_array().unwrap().iter().find(|i| i["id"] == id)
}

fn group_of(v: &Value, id: &str) -> String {
    find(v, id).map(|i| i["group"].as_str().unwrap_or("").to_string()).unwrap_or_else(|| "not listed".into())
}

/// Runs SQL on the test database through a second connection, timestamps bound as kwnt writes them.
async fn exec(state: &AppState, sql: &str, t: DateTime<Utc>, id: &str) {
    let pool = SqlitePoolOptions::new()
        .max_connections(1)
        .connect(&format!("sqlite://{}", state.config.data_dir.join("kwnt.db").display()))
        .await
        .unwrap();
    sqlx::query(sql).bind(t).bind(id).execute(&pool).await.unwrap();
    pool.close().await;
}

/// Makes task `id` look like it moved to review at `t` (`task_events` is append-only, so this
/// test database drops that trigger first, as needs_you_one_count_test does).
async fn age_review(state: &AppState, id: &str, t: DateTime<Utc>) {
    state.db.exec_raw_for_test("DROP TRIGGER IF EXISTS task_events_append_only_update").await.unwrap();
    exec(state, "UPDATE task_events SET created_at = ? WHERE task_id = ?", t, id).await;
    exec(state, "UPDATE tasks SET updated_at = ? WHERE id = ?", t, id).await;
}

fn change(reason: &str) -> TaskChange {
    TaskChange { kind: "state".into(), reason: Some(reason.into()), ..Default::default() }
}

/// A task of `owner` taken through `working → review`, sent back `backs` times on the way, with
/// `source` as its (`source_kind`, `source_id`).
async fn review_task(state: &AppState, owner: &str, title: &str, backs: usize, source: (&str, Option<&str>)) -> String {
    let db = &state.db;
    let t = db
        .create_task(&SpaceId::default_space(), &NewTask {
            title: title.into(),
            state: "ready".into(),
            owner_kwant_id: Some(owner.into()),
            max_attempts: 10,
            source_kind: source.0.into(),
            source_id: source.1.map(String::from),
            direct_kwant_id: Some(owner.into()),
            created_by: "person".into(),
            ..Default::default()
        })
        .await
        .unwrap();
    db.claim_task(&t.id, owner, None, None, 600_000, false, owner).await.unwrap().unwrap();
    for n in 0..backs {
        assert!(db.move_task(&t.id, "working", "review", owner, &change("done")).await.unwrap());
        assert!(db.move_task(&t.id, "review", "ready", "person", &change(&format!("Also case {n}"))).await.unwrap());
        db.claim_task(&t.id, owner, None, None, 600_000, false, owner).await.unwrap().unwrap();
    }
    assert!(db.move_task(&t.id, "working", "review", owner, &change("done")).await.unwrap());
    t.id
}

/// Adds a check to `task`: `required`, and `approved` (else it waits for the person's approval).
async fn check(state: &AppState, task: &str, required: bool, approved: bool) -> String {
    state
        .db
        .add_check(&NewCheck {
            task_id: task.into(),
            kind: "command".into(),
            spec: json!({"command": "cargo test"}),
            required,
            approved,
            requested_by: "person".into(),
            approved_by: approved.then(|| "person".into()),
        })
        .await
        .unwrap()
        .id
}

async fn ask(state: &AppState, owner: &str, q: &str) -> String {
    let place = QuestionPlace { kwant_id: owner.into(), direct_kwant_id: Some(owner.into()), ..Default::default() };
    state.db.create_question(&place, q, &[]).await.unwrap().id
}

async fn states(state: &AppState) -> Vec<String> {
    let all = state.db.list_tasks(&SpaceId::default_space(), None, None, None, 1000).await.unwrap();
    all.into_iter().map(|t| t.state).collect()
}

/// The brief's red proof: an FYI item 25 h old, an FYI 2 h old, a review with a required check and
/// one ask. Needs you is 3; the old FYI is a Finished row; the review is untouched; nothing changed
/// state.
#[tokio::test]
async fn an_fyi_item_leaves_needs_you_a_day_after_it_finished() {
    let (app, state, _tmp) = setup().await;
    let spec = state.db.list_kwants(&SpaceId::default_space()).await.unwrap()[1].clone();
    let now = Utc::now();

    // "Worked ahead: ..." (missions/listener.rs on_work_ahead_posted): nothing to decide
    let old_fyi = review_task(&state, &spec.id, "Worked ahead: While you were away I drafted the notes", 0, ("work_ahead", Some("run-1"))).await;
    age_review(&state, &old_fyi, now - Duration::hours(25)).await;
    let new_fyi = review_task(&state, &spec.id, "Weekly digest", 0, ("routine", Some("run-2"))).await;
    age_review(&state, &new_fyi, now - Duration::hours(2)).await;
    // As old as the first, with a required check: a real review
    let real = review_task(&state, &spec.id, "Limit sign-in attempts", 0, ("person", None)).await;
    check(&state, &real, true, true).await;
    age_review(&state, &real, now - Duration::hours(25)).await;
    let q = ask(&state, &spec.id, "Which cover?").await;

    let v = inbox(&app, "/api/inbox").await;
    assert_eq!((v["counts"]["needs_you"].as_i64(), v["counts"]["badge"].as_i64()), (Some(3), Some(3)), "{}", v["counts"]);
    assert_eq!(group_of(&v, &q), "waiting_on_you");
    assert_eq!(group_of(&v, &real), "to_review", "a review with a required check keeps today's behaviour");
    assert_eq!(group_of(&v, &new_fyi), "to_review", "an FYI stays in Needs you for its first 24 h");
    assert_eq!(group_of(&v, &old_fyi), "finished", "{v}");
    assert_eq!((v["counts"]["to_review"].as_i64(), v["counts"]["finished"].as_i64(), v["counts"]["to_review_older"].as_i64()), (Some(2), Some(1), Some(0)), "{}", v["counts"]);

    // The fresh FYI says when it leaves; the real review isn't marked
    let fresh = find(&v, &new_fyi).unwrap();
    assert_eq!(fresh["fyi"], true, "{fresh}");
    let leaves = DateTime::parse_from_rfc3339(fresh["fyi_leaves_at"].as_str().unwrap()).unwrap().with_timezone(&Utc);
    assert!((leaves - (now + Duration::hours(22))).num_seconds().abs() < 60, "{leaves}");
    assert_eq!(find(&v, &real).unwrap()["fyi"], false);

    // The Done row: still a review of a task in review, its result line kept, no Approve and never
    // in the Low-risk card; Open (link) stays
    let done = find(&v, &old_fyi).unwrap();
    assert_eq!((done["kind"].as_str(), done["status"].as_str(), done["fyi"].clone()), (Some("review"), Some("review"), json!(true)), "{done}");
    assert_eq!(done["summary"], "No required checks yet.");
    assert_eq!((done["one_tap"].clone(), done["batchable"].clone()), (json!(false), json!(false)));
    assert!(done.get("fyi_leaves_at").is_none_or(Value::is_null), "{done}");
    assert_eq!(done["link"]["direct_kwant_id"], json!(spec.id));

    // Nothing was approved, sent back, rolled back or deleted
    assert_eq!(states(&state).await, ["review", "review", "review"]);
}

/// Anything with something to decide keeps today's behaviour after 24 h: a held send, a send-back,
/// a check waiting for approval, a failed optional check.
#[tokio::test]
async fn an_item_with_something_to_decide_stays_in_needs_you() {
    let (app, state, _tmp) = setup().await;
    let spec = state.db.list_kwants(&SpaceId::default_space()).await.unwrap()[1].clone();
    let now = Utc::now();

    let held = review_task(&state, &spec.id, "Mail the guest", 0, ("routine", None)).await;
    let card = state
        .db
        .save_approval(&NewApproval {
            turn_id: "turn-gone".into(),
            kwant_id: spec.id.clone(),
            tool_name: "mcp__mail__send".into(),
            parameters: json!({"server": "mail", "tool": "send", "arguments": {"to": "guest@example.com"}}),
        })
        .await
        .unwrap();
    state.db.set_approval_chat(&card.id, &json!({"direct_kwant_id": spec.id})).await.unwrap();
    let sent_back = review_task(&state, &spec.id, "Write the blurb", 1, ("person", None)).await;
    let unapproved = review_task(&state, &spec.id, "Fix the feed", 0, ("person", None)).await;
    check(&state, &unapproved, false, false).await;
    let failed = review_task(&state, &spec.id, "Tidy the notes", 0, ("person", None)).await;
    let c = check(&state, &failed, false, true).await;
    state.db.finish_check(&c, "failed", Some("1 failed"), "person", None).await.unwrap();
    for id in [&held, &sent_back, &unapproved, &failed] {
        age_review(&state, id, now - Duration::hours(30)).await;
    }

    let v = inbox(&app, "/api/inbox").await;
    let row = find(&v, &held).unwrap_or_else(|| panic!("{v}"));
    assert_eq!(row["held_actions"].as_array().map(Vec::len), Some(1), "{row}");
    for (id, what) in [(&held, "a held send"), (&sent_back, "a send-back"), (&unapproved, "a check waiting for approval"), (&failed, "a failed check")] {
        assert_eq!(group_of(&v, id), "to_review", "{what}: {v}");
        assert_eq!(find(&v, id).unwrap()["fyi"], false, "{what}");
    }
    assert_eq!(v["counts"]["finished"], 0, "{}", v["counts"]);
    assert!(v["counts"]["needs_you"].as_i64().unwrap() >= 4, "{}", v["counts"]);
}

/// Oleks's server: 100 FYI results from November, one older review with a required check and two
/// asks. Needs you is 2; "Older results to check" holds only the real review; FYI items past Done's
/// 7 days are listed nowhere, one from 3 days ago is a Finished row; nothing changed state.
#[tokio::test]
async fn old_fyi_items_skip_older_results_to_check() {
    let (app, state, _tmp) = setup().await;
    let spec = state.db.list_kwants(&SpaceId::default_space()).await.unwrap()[1].clone();
    let now = Utc::now();
    for n in 0..100 {
        let id = review_task(&state, &spec.id, &format!("Worked ahead: result {n}"), 0, ("work_ahead", None)).await;
        age_review(&state, &id, now - Duration::days(15 + n as i64 % 20)).await;
    }
    let real = review_task(&state, &spec.id, "Old review with a check", 0, ("person", None)).await;
    check(&state, &real, true, true).await;
    age_review(&state, &real, now - Duration::days(20)).await;
    let week = review_task(&state, &spec.id, "Worked ahead: eight days ago", 0, ("work_ahead", None)).await;
    age_review(&state, &week, now - Duration::days(8)).await;
    let recent = review_task(&state, &spec.id, "Worked ahead: three days ago", 0, ("work_ahead", None)).await;
    age_review(&state, &recent, now - Duration::days(3)).await;
    ask(&state, &spec.id, "Sign in to the host?").await;
    ask(&state, &spec.id, "Which cover?").await;

    for uri in ["/api/inbox", "/api/inbox?older=1"] {
        let v = inbox(&app, uri).await;
        assert_eq!((v["counts"]["needs_you"].as_i64(), v["counts"]["badge"].as_i64()), (Some(2), Some(2)), "{uri}: {}", v["counts"]);
        assert_eq!((v["counts"]["to_review"].as_i64(), v["counts"]["to_review_older"].as_i64()), (Some(0), Some(1)), "{uri}: {}", v["counts"]);
        assert_eq!(group_of(&v, &recent), "finished", "{uri}");
        assert_eq!(group_of(&v, &week), "not listed", "{uri}: past Done's 7 days");
        let reviews: Vec<&Value> = v["items"].as_array().unwrap().iter().filter(|i| i["kind"] == "review").collect();
        assert_eq!(reviews.len(), if uri.ends_with("older=1") { 2 } else { 1 }, "{uri}: {v}");
    }
    let all = inbox(&app, "/api/inbox?older=1").await;
    let row = find(&all, &real).unwrap();
    assert_eq!((row["group"].as_str(), row["older"].clone()), (Some("to_review"), json!(true)), "{row}");

    let s = states(&state).await;
    assert_eq!((s.len(), s.iter().all(|x| x == "review")), (103, true));
}
