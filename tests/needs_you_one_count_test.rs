//! needs-you-one-count (the badge said 99+ while the page listed 2): `GET /api/inbox`
//! sends one Needs you number (`counts.needs_you`, `counts.badge` equal to it, R1), lists review
//! items for 14 days and folds the older ones into `counts.to_review_older` / `?older=1` (R3),
//! and moves a failed hand-off that worked later to Finished with `worked_later` (R4).
//!
//! The fixtures follow the shape of the live numbers (100 seen review items from November, one
//! ask, one failed hand-off whose browser stayed busy), never their contents. Since
//! needs-you-fyi-leaves the older reviews carry a required check: without one they are FYI items,
//! which leave Needs you and the Older count (needs_you_fyi_leaves_test).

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
        continuity::NewRoutine,
        missions::{NewCheck, NewTask, TaskChange},
        models::{Kwant, NewMessage},
        questions::QuestionPlace,
        spaces::SpaceId,
        threads::NewDelegation,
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

/// kwnt's own give-up on a busy browser step (busy_retry).
const BUSY: &str = "The person says the browser is back. Error: the browser stayed busy after 2 automatic retries of `browser_open`";
/// A busy step that may reach outside: never run again by itself, only the person can check it.
const OUTWARD: &str = "the browser was busy at `send_email`, a step that may reach outside (a send, a post, a payment), so it wasn't run again";

async fn setup() -> (Router, AppState, TempDir) {
    let tmp = tempdir().unwrap();
    let db = Database::init(tmp.path()).await.unwrap();
    db.set_setting("keep_going_turns", "0").await.unwrap();
    let config = Config { data_dir: tmp.path().to_path_buf(), ..Config::default() };
    let state = AppState::new(config.clone(), db, ToolRunner::new(tmp.path().join("workspace")), PermissionBroker::new(), LayaRouter::new(config.laya_url.clone()));
    (create_router(state.clone()), state, tmp)
}

async fn call(app: &Router, uri: &str) -> (StatusCode, Value) {
    let req = Request::builder().method("GET").uri(uri).body(Body::empty()).unwrap();
    let resp = app.clone().oneshot(req).await.unwrap();
    let status = resp.status();
    let bytes = to_bytes(resp.into_body(), usize::MAX).await.unwrap();
    (status, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
}

async fn inbox(app: &Router, uri: &str) -> Value {
    let (s, v) = call(app, uri).await;
    assert_eq!(s, StatusCode::OK, "{uri}: {v}");
    v
}

async fn seen(app: &Router) {
    let req = Request::builder().method("POST").uri("/api/away/seen").body(Body::empty()).unwrap();
    assert_eq!(app.clone().oneshot(req).await.unwrap().status(), StatusCode::OK);
}

fn find<'a>(v: &'a Value, id: &str) -> Option<&'a Value> {
    v["items"].as_array().unwrap().iter().find(|i| i["id"] == id)
}

fn reviews(v: &Value) -> Vec<&Value> {
    v["items"].as_array().unwrap().iter().filter(|i| i["kind"] == "review").collect()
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

/// Makes task `id` look like it moved to review at `t`. `task_events` is append-only (a trigger),
/// so this test database drops that trigger first, as mission_watch_test does.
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

/// needs-you-fyi-leaves: a review with a required check has something to decide, so it isn't an
/// FYI item and stays a review whatever its age.
async fn required_check(state: &AppState, task: &str) {
    state
        .db
        .add_check(&NewCheck {
            task_id: task.into(),
            kind: "command".into(),
            spec: json!({"command": "cargo test"}),
            required: true,
            approved: true,
            requested_by: "person".into(),
            approved_by: Some("person".into()),
        })
        .await
        .unwrap();
}

/// A hand-off from `lead` to `spec` in its own thread that ended `ago` ago with `status`.
async fn hand_off(state: &AppState, lead: &Kwant, spec: &Kwant, title: &str, status: &str, error: Option<&str>, ago: Duration) -> (String, String) {
    let (thread, d) = state
        .db
        .create_delegation(&NewDelegation {
            lead_kwant_id: lead.id.clone(),
            specialist_kwant_id: spec.id.clone(),
            origin_channel_id: None,
            origin_kwant_id: Some(lead.id.clone()),
            origin_thread_id: None,
            team_id: None,
            task: format!("{title}, please"),
            title: title.into(),
            continue_lead: false,
            depth: 1,
            follow_up_at: None,
        })
        .await
        .unwrap();
    assert!(state.db.mark_delegation_running(&d.id).await.unwrap());
    let result = match status {
        "completed" => Some(
            state
                .db
                .insert_message(&NewMessage {
                    channel_id: None,
                    direct_kwant_id: Some(spec.id.clone()),
                    sender_role: "kwant".into(),
                    sender_id: spec.id.clone(),
                    text: format!("{title}: done."),
                    reasoning_content: None,
                    tool_calls: None,
                    tokens_used: 1,
                })
                .await
                .unwrap()
                .id,
        ),
        _ => None,
    };
    assert!(state.db.finish_delegation(&d.id, status, error, result.as_deref()).await.unwrap());
    exec(state, "UPDATE delegations SET ended_at = ? WHERE id = ?", Utc::now() - ago, &d.id).await;
    (d.id, thread.id)
}

/// A routine run of `k` that ended ok just now.
async fn routine_ok(state: &AppState, k: &Kwant, name: &str) -> String {
    let routine = state
        .db
        .create_routine(&NewRoutine {
            kwant_id: k.id.clone(),
            channel_id: None,
            name: name.into(),
            instructions: "Upload the episode.".into(),
            schedule: json!({"type": "interval", "every_minutes": 60}).to_string(),
            enabled: false,
            next_run_at: None,
            thread_id: None,
            context_message_id: None,
            ..Default::default()
        })
        .await
        .unwrap();
    let run = state.db.start_routine_run(&routine.id, "manual", "running", None).await.unwrap();
    state.db.finish_routine_run(&run.id, "ok", None, None).await.unwrap();
    run.id
}

/// The live shape: 100 review items from November, all seen, one ask and one failed hand-off,
/// and one review from 13 days ago. Needs you and the badge are 3 (decision A: the recent review
/// is a Needs you row), not 102; the backlog folds into `to_review_older` and is listed with
/// `?older=1`; nothing is approved.
#[tokio::test]
async fn a_hundred_old_seen_reviews_one_ask_and_one_failure_need_you_twice() {
    let (app, state, _tmp) = setup().await;
    let space = SpaceId::default_space();
    let kwants = state.db.list_kwants(&space).await.unwrap();
    let (lead, spec) = (kwants[0].clone(), kwants[1].clone());
    let now = Utc::now();

    let mut old = Vec::new();
    for n in 0..100 {
        let id = review_task(&state, &spec.id, &format!("Old result {n}"), 0, ("person", None)).await;
        required_check(&state, &id).await;
        age_review(&state, &id, now - Duration::days(15 + n as i64 % 20)).await;
        old.push(id);
    }
    // Just inside the window, and fresh
    let edge = review_task(&state, &spec.id, "Thirteen days old", 0, ("person", None)).await;
    required_check(&state, &edge).await;
    age_review(&state, &edge, now - Duration::days(13)).await;
    let q = state
        .db
        .create_question(&QuestionPlace { kwant_id: spec.id.clone(), direct_kwant_id: Some(spec.id.clone()), ..Default::default() }, "Sign in to the host?", &[])
        .await
        .unwrap();
    // A login problem, so no later run answers it (R4)
    let (failed, _) = hand_off(&state, &lead, &spec, "Upload episode 2", "failed", Some("401 from the host"), Duration::hours(2)).await;
    seen(&app).await;

    let v = inbox(&app, "/api/inbox").await;
    assert_eq!(v["counts"]["needs_you"], 3, "{}", v["counts"]);
    assert_eq!(v["counts"]["badge"], 3, "old phone builds read badge: {}", v["counts"]);
    assert_eq!(v["counts"]["waiting_on_you"], 1);
    assert_eq!(v["counts"]["failed_or_stuck"], 1);
    assert_eq!(find(&v, &q.id).unwrap()["group"], "waiting_on_you");
    assert_eq!(find(&v, &failed).unwrap()["group"], "failed_or_stuck");
    // R3: only the one within 14 days is listed; the 100 are counted apart
    let listed: Vec<&str> = reviews(&v).iter().map(|i| i["id"].as_str().unwrap()).collect();
    assert_eq!(listed, [edge.as_str()], "{v}");
    assert_eq!(find(&v, &edge).unwrap()["older"], false);
    assert_eq!(v["counts"]["to_review"], 1);
    assert_eq!(v["counts"]["to_review_older"], 100);

    // ?older=1 lists them, marked; the counts don't move
    let all = inbox(&app, "/api/inbox?older=1").await;
    let older: Vec<&Value> = reviews(&all).into_iter().filter(|i| i["older"] == true).collect();
    assert_eq!(older.len(), 100, "{}", all["counts"]);
    assert!(older.iter().all(|i| i["group"] == "to_review" && i["batchable"] == false));
    assert_eq!(all["batch"], Value::Null);
    assert_eq!(all["counts"], v["counts"], "the same counts with or without older");
    assert_eq!(inbox(&app, "/api/inbox?older=0").await["counts"]["to_review_older"], 100);

    // Nothing was approved, sent back or deleted
    let in_review = state.db.list_tasks(&space, Some("review"), None, None, 1000).await.unwrap();
    assert_eq!(in_review.len(), 101);

    // An old one that waits on the person (its 3rd send-back) stays listed and counts
    let asks = review_task(&state, &spec.id, "Sent back three times", 3, ("person", None)).await;
    age_review(&state, &asks, now - Duration::days(30)).await;
    let v = inbox(&app, "/api/inbox").await;
    let row = find(&v, &asks).unwrap_or_else(|| panic!("an old ask is still listed: {v}"));
    assert_eq!((row["group"].as_str(), row["older"].clone()), (Some("waiting_on_you"), json!(false)));
    assert_eq!(v["counts"]["needs_you"], 4);
    assert_eq!(v["counts"]["to_review_older"], 100);

    // older must be 1 or 0
    let (s, body) = call(&app, "/api/inbox?older=yes").await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "{body}");
}

/// Decision A (Mira, 0.12.6), her new-server fixture through `GET /api/inbox`: 2 asks and 100
/// reviews over 14 days old is 2 on the pill and the list; 3 recent reviews make it 5. The older
/// ones never count, with or without `?older=1`, and `to_review_older` stays 100.
#[tokio::test]
async fn decision_a_new_server_counts_the_listed_reviews_not_the_older_ones() {
    let (app, state, _tmp) = setup().await;
    let space = SpaceId::default_space();
    let spec = state.db.list_kwants(&space).await.unwrap()[1].clone();
    let now = Utc::now();
    for n in 0..100 {
        let id = review_task(&state, &spec.id, &format!("Old result {n}"), 0, ("person", None)).await;
        required_check(&state, &id).await;
        age_review(&state, &id, now - Duration::days(15 + n as i64 % 13)).await;
    }
    for q in ["Sign in to the host?", "Which cover?"] {
        let place = QuestionPlace { kwant_id: spec.id.clone(), direct_kwant_id: Some(spec.id.clone()), ..Default::default() };
        state.db.create_question(&place, q, &[]).await.unwrap();
    }
    seen(&app).await;

    let listed_rows = |v: &Value| {
        let rows = v["items"].as_array().unwrap().iter().filter(|i| matches!(i["group"].as_str(), Some("waiting_on_you" | "failed_or_stuck")) || (i["group"] == "to_review" && i["older"] != true)).count();
        rows as i64 + i64::from(!v["batch"].is_null())
    };
    for uri in ["/api/inbox", "/api/inbox?older=1"] {
        let v = inbox(&app, uri).await;
        assert_eq!((v["counts"]["needs_you"].as_i64(), v["counts"]["badge"].as_i64()), (Some(2), Some(2)), "{uri}: {}", v["counts"]);
        assert_eq!((v["counts"]["to_review"].as_i64(), v["counts"]["to_review_older"].as_i64()), (Some(0), Some(100)), "{uri}");
        assert_eq!(listed_rows(&v), 2, "{uri}: the pill is the list");
    }

    for n in 0..3 {
        review_task(&state, &spec.id, &format!("Fresh result {n}"), 0, ("person", None)).await;
    }
    for uri in ["/api/inbox", "/api/inbox?older=1"] {
        let v = inbox(&app, uri).await;
        assert_eq!((v["counts"]["needs_you"].as_i64(), v["counts"]["badge"].as_i64()), (Some(5), Some(5)), "{uri}: {}", v["counts"]);
        assert_eq!((v["counts"]["to_review"].as_i64(), v["counts"]["to_review_older"].as_i64()), (Some(3), Some(100)), "{uri}");
        assert_eq!(listed_rows(&v), 5, "{uri}: the pill is the list");
    }
}

/// R4: a hand-off whose browser stayed busy stays in Needs you while nothing came after it, and
/// moves to Finished ("worked later") once the same bot finished a later run, here a routine run
/// in another chat.
#[tokio::test]
async fn a_busy_browser_failure_worked_later_leaves_needs_you() {
    let (app, state, _tmp) = setup().await;
    let kwants = state.db.list_kwants(&SpaceId::default_space()).await.unwrap();
    let (lead, spec, other) = (kwants[0].clone(), kwants[1].clone(), kwants[2].clone());
    let (d, _) = hand_off(&state, &lead, &spec, "Upload episode 3", "failed", Some(BUSY), Duration::hours(1)).await;

    // Nothing after it (another bot's run doesn't count): it stays
    routine_ok(&state, &other, "Someone else's job").await;
    let v = inbox(&app, "/api/inbox").await;
    let row = find(&v, &d).unwrap();
    assert_eq!(row["group"], "failed_or_stuck", "{row}");
    assert!(row.get("worked_later").is_none(), "{row}");
    assert_eq!(v["counts"]["needs_you"], 1);

    let run = routine_ok(&state, &spec, "Episode 3 upload, second retry").await;
    let v = inbox(&app, "/api/inbox").await;
    let row = find(&v, &d).unwrap_or_else(|| panic!("still listed for its 7 days: {v}"));
    assert_eq!(row["group"], "finished", "{row}");
    assert_eq!(row["status"], "failed", "what happened stays true");
    assert_eq!(row["worked_later"]["kind"], "routine_run", "{row}");
    assert_eq!(row["worked_later"]["id"], json!(run));
    assert_eq!(row["worked_later"]["title"], "Episode 3 upload, second retry");
    assert_eq!(row["worked_later"]["link"]["direct_kwant_id"], json!(spec.id));
    assert!(row["worked_later"]["at"].as_str().is_some_and(|t| t > row["timestamp"].as_str().unwrap()), "{row}");
    assert_eq!(row["action"], Value::Null, "no Retry on done work");
    assert_eq!(v["counts"]["needs_you"], 0);
    assert_eq!(v["counts"]["badge"], 0);
    assert_eq!(v["counts"]["failed_or_stuck"], 0);
}

/// R4's limits: a failure only the person can sort out (a login, a busy step that may have
/// reached outside) isn't answered by an unrelated later run; its own retried board task is.
#[tokio::test]
async fn worked_later_needs_the_same_work_unless_the_failure_was_temporary() {
    let (app, state, _tmp) = setup().await;
    let kwants = state.db.list_kwants(&SpaceId::default_space()).await.unwrap();
    let (lead, spec, other) = (kwants[0].clone(), kwants[1].clone(), kwants[2].clone());
    let (login, _) = hand_off(&state, &lead, &spec, "Post the episode", "failed", Some("401 from the host"), Duration::hours(3)).await;
    let (outward, _) = hand_off(&state, &lead, &other, "Mail the guest", "failed", Some(OUTWARD), Duration::hours(3)).await;
    let (cut, _) = hand_off(&state, &spec, &lead, "Draft the notes", "interrupted", Some("kwnt restarted"), Duration::hours(3)).await;
    // Each bot finishes something unrelated later, in another thread
    hand_off(&state, &lead, &spec, "Write the blurb", "completed", None, Duration::hours(1)).await;
    routine_ok(&state, &other, "Daily digest").await;
    hand_off(&state, &other, &lead, "Pick a cover", "completed", None, Duration::hours(1)).await;

    let v = inbox(&app, "/api/inbox").await;
    assert_eq!(find(&v, &login).unwrap()["group"], "failed_or_stuck", "a login problem isn't fixed by another job");
    assert_eq!(find(&v, &outward).unwrap()["group"], "failed_or_stuck", "only the person can check an outward step");
    let c = find(&v, &cut).unwrap();
    assert_eq!((c["group"].as_str(), c["worked_later"]["kind"].as_str()), (Some("finished"), Some("delegation")), "a restart cut it off: {c}");
    assert_eq!(v["counts"]["needs_you"], 2);

    // The login failure's own board task, retried and in review now: worked later
    let task = review_task(&state, &spec.id, "Post the episode", 0, ("delegation", Some(&login))).await;
    let v = inbox(&app, "/api/inbox").await;
    let row = find(&v, &login).unwrap();
    assert_eq!((row["group"].as_str(), row["worked_later"]["kind"].as_str(), row["worked_later"]["id"].as_str()), (Some("finished"), Some("task"), Some(task.as_str())), "{row}");
    // The login failure left Needs you; decision A (0.12.6): its task, now in review, is a listed
    // review row, so the pill counts the outward failure and that review
    assert_eq!(find(&v, &task).unwrap()["group"], "to_review", "{v}");
    assert_eq!((v["counts"]["failed_or_stuck"].as_i64(), v["counts"]["to_review"].as_i64()), (Some(1), Some(1)), "{}", v["counts"]);
    assert_eq!(v["counts"]["needs_you"], 2, "the outward failure and the retried task's review: {}", v["counts"]);
}

/// needs-you-followups 3 (#1904's gap): the failure's own board task answers it only when it got
/// to review after the failure. A task already in review before the hand-off failed answers
/// nothing; sent back and handed in again later, it does.
#[tokio::test]
async fn a_board_task_in_review_before_the_failure_does_not_answer_it() {
    let (app, state, _tmp) = setup().await;
    let kwants = state.db.list_kwants(&SpaceId::default_space()).await.unwrap();
    let (lead, spec) = (kwants[0].clone(), kwants[1].clone());
    let (login, _) = hand_off(&state, &lead, &spec, "Post the episode", "failed", Some("401 from the host"), Duration::hours(3)).await;
    let task = review_task(&state, &spec.id, "Post the episode", 0, ("delegation", Some(&login))).await;
    age_review(&state, &task, Utc::now() - Duration::hours(5)).await;

    let v = inbox(&app, "/api/inbox").await;
    let row = find(&v, &login).unwrap();
    assert_eq!(row["group"], "failed_or_stuck", "in review since before the failure: {row}");
    assert!(row.get("worked_later").is_none(), "{row}");
    assert_eq!(v["counts"]["failed_or_stuck"], 1, "{}", v["counts"]);

    // Sent back, worked again and handed in after the failure: now it answers it
    assert!(state.db.move_task(&task, "review", "ready", "person", &change("Try the upload again")).await.unwrap());
    state.db.claim_task(&task, &spec.id, None, None, 600_000, false, &spec.id).await.unwrap().unwrap();
    assert!(state.db.move_task(&task, "working", "review", &spec.id, &change("done")).await.unwrap());
    let v = inbox(&app, "/api/inbox").await;
    let row = find(&v, &login).unwrap();
    assert_eq!((row["group"].as_str(), row["worked_later"]["kind"].as_str(), row["worked_later"]["id"].as_str()), (Some("finished"), Some("task"), Some(task.as_str())), "{row}");
    assert_eq!(v["counts"]["failed_or_stuck"], 0, "{}", v["counts"]);
}

fn ids(list: &Value) -> Vec<&str> {
    list.as_array().unwrap().iter().map(|i| i["id"].as_str().unwrap()).collect()
}

/// needs-you-followups 4: `GET /api/away` follows the Inbox's worked-later rule, so the sidebar
/// doesn't list a failure dealt with later either. It moves to `finished` with `worked_later` and
/// no Retry, the unseen split moves with it and the total stays; a login failure stays.
#[tokio::test]
async fn api_away_lists_a_failure_worked_later_as_finished() {
    let (app, state, _tmp) = setup().await;
    let kwants = state.db.list_kwants(&SpaceId::default_space()).await.unwrap();
    let (lead, spec, other) = (kwants[0].clone(), kwants[1].clone(), kwants[2].clone());
    let (busy, _) = hand_off(&state, &lead, &spec, "Upload episode 3", "failed", Some(BUSY), Duration::hours(1)).await;
    let (login, _) = hand_off(&state, &lead, &other, "Post the episode", "failed", Some("401 from the host"), Duration::hours(1)).await;

    let before = inbox(&app, "/api/away").await;
    let mut failed = ids(&before["failed"]);
    failed.sort();
    let mut both = vec![busy.as_str(), login.as_str()];
    both.sort();
    assert_eq!(failed, both, "{before}");
    assert_eq!(before["unseen"]["failed"], 2, "{}", before["unseen"]);

    let run = routine_ok(&state, &spec, "Episode 3 upload, second retry").await;
    routine_ok(&state, &other, "Daily digest").await;
    let since = (Utc::now() - Duration::days(2)).format("%Y-%m-%dT%H:%M:%SZ").to_string();
    for uri in ["/api/away".to_string(), format!("/api/away?since={since}")] {
        let v = inbox(&app, &uri).await;
        assert_eq!(ids(&v["failed"]), [login.as_str()], "{uri}: a login problem isn't fixed by another job: {v}");
        let row = v["finished"].as_array().unwrap().iter().find(|i| i["id"] == busy).unwrap_or_else(|| panic!("{uri}: {v}"));
        assert_eq!(row["status"], "failed", "what happened stays true");
        assert_eq!((row["worked_later"]["kind"].as_str(), row["worked_later"]["id"].as_str()), (Some("routine_run"), Some(run.as_str())), "{row}");
        assert_eq!(row["action"], Value::Null, "no Retry on done work: {row}");
        assert!(v["finished"].as_array().unwrap().iter().filter(|i| i["id"] != busy).all(|i| i.get("worked_later").is_none()));
        assert_eq!(v["unseen"]["failed"], 1, "{uri}: {}", v["unseen"]);
        assert_eq!(v["unseen"]["total"].as_i64(), before["unseen"]["total"].as_i64().map(|t| t + 2), "{uri}: the two runs, nothing else: {}", v["unseen"]);
    }
    // The Inbox says the same
    let v = inbox(&app, "/api/inbox").await;
    assert_eq!(find(&v, &busy).unwrap()["group"], "finished");
    assert_eq!(find(&v, &login).unwrap()["group"], "failed_or_stuck");
}

/// finished-sorts-by-fix: a failure worked later sorts in Finished by when the fix finished, not by
/// the old failure, on /api/away and in the Inbox.
#[tokio::test]
async fn api_away_sorts_worked_later_by_its_finish_not_the_old_failure() {
    let (app, state, _tmp) = setup().await;
    let kwants = state.db.list_kwants(&SpaceId::default_space()).await.unwrap();
    let (lead, spec, other) = (kwants[0].clone(), kwants[1].clone(), kwants[2].clone());

    // A failed 3 hours ago; its fix (a routine retry) finishes right now - the most recent work.
    let (a, _) = hand_off(&state, &lead, &spec, "Upload episode A", "failed", Some(BUSY), Duration::hours(3)).await;
    routine_ok(&state, &spec, "Episode A retry").await;

    // B failed only 1 hour ago (a newer failure than A's), but its fix landed 30 minutes ago: an
    // older piece of work than A's fix, even though B's own failure is the more recent one.
    let (b, _) = hand_off(&state, &lead, &other, "Upload episode B", "failed", Some(BUSY), Duration::hours(1)).await;
    let run_b = routine_ok(&state, &other, "Episode B retry").await;
    exec(&state, "UPDATE routine_runs SET ended_at = ? WHERE id = ?", Utc::now() - Duration::minutes(30), &run_b).await;

    let v = inbox(&app, "/api/away").await;
    let finished = ids(&v["finished"]);
    let (pos_a, pos_b) = (finished.iter().position(|&id| id == a).unwrap(), finished.iter().position(|&id| id == b).unwrap());
    assert!(pos_a < pos_b, "A's fix is the more recent work, so it sorts first in Finished: {finished:?}");

    let items = inbox(&app, "/api/inbox").await;
    let in_finished: Vec<&str> = items["items"].as_array().unwrap().iter().filter(|i| i["group"] == "finished").map(|i| i["id"].as_str().unwrap()).collect();
    let (ipos_a, ipos_b) = (in_finished.iter().position(|&id| id == a).unwrap(), in_finished.iter().position(|&id| id == b).unwrap());
    assert!(ipos_a < ipos_b, "{in_finished:?}");
}
