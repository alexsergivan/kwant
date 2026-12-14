//! cb1 memory tidy (docs: autonomy/memory-tidy-while-idle/brief.md): an idle bot with many notes
//! tidies them with one quiet call to its own engine. The plan is checked whole and applied in one
//! write, pinned notes stay byte for byte, a pair that disagrees becomes a Truth Ledger dispute,
//! the change list names everything, and Undo puts the rows and the ledger mirror back byte for
//! byte unless the bot changed one of them since. A skipped tidy calls no model and writes
//! nothing. Its own test binary: it changes PATH for the stand-in claude CLI.

#[path = "common/exe.rs"]
mod exe;

use axum::{
    body::{to_bytes, Body},
    http::{Request, StatusCode},
    Router,
};
use kwnt::{
    broker::PermissionBroker,
    config::Config,
    db::{
        memory_tidy::{Applied, Disagree, Drop, Merge, Plan, PlanError, UndoError},
        models::Kwant,
        spaces::SpaceId,
        Database,
    },
    router::LayaRouter,
    server::{
        bot_budget,
        continuity::{SelfScope, TurnOrigin},
        create_router, mcp_runtime,
        memory_tidy::{self, Outcome, Skip},
        turns::ActiveTurn,
        AppState,
    },
    tools::ToolRunner,
};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};
use tempfile::{tempdir, TempDir};
use tower::ServiceExt;

/// Answers with plan.json next to itself and logs every prompt to prompts.log.
const FAKE_CLAUDE: &str = r#"#!/usr/bin/env python3
import json, os, sys
args = sys.argv[1:]
if args[:1] == ["auth"]:
    print('{"loggedIn":true}')
    sys.exit(0)
here = os.path.dirname(os.path.abspath(__file__))
with open(os.path.join(here, "prompts.log"), "a") as f:
    f.write(json.dumps({"prompt": args[-1] if args else ""}) + "\n")
try:
    with open(os.path.join(here, "plan.json")) as f:
        plan = f.read()
except FileNotFoundError:
    plan = '{"merge": [], "drop": [], "disagree": []}'
# A no-tools turn must say it was offered nothing, or kwnt drops the reply
print(json.dumps({"type": "system", "subtype": "init", "tools": [], "mcp_servers": []}))
print(json.dumps({"type": "result", "is_error": False, "num_turns": 1, "result": plan,
                  "usage": {"input_tokens": 10, "output_tokens": 10}}))
"#;

fn fake_cli() -> PathBuf {
    static DONE: OnceLock<PathBuf> = OnceLock::new();
    DONE.get_or_init(|| {
        let bin = tempfile::tempdir().unwrap().keep().join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        exe::write_executable(bin.join("claude"), FAKE_CLAUDE);
        std::env::set_var("PATH", format!("{}:{}", bin.display(), std::env::var("PATH").unwrap_or_default()));
        bin
    })
    .clone()
}

fn cli_prompts() -> Vec<String> {
    let log = std::fs::read_to_string(fake_cli().join("prompts.log")).unwrap_or_default();
    log.lines().filter_map(|l| serde_json::from_str::<Value>(l).ok()).map(|v| v["prompt"].as_str().unwrap_or("").to_string()).collect()
}

struct Env {
    app: Router,
    state: AppState,
    raw: sqlx::SqlitePool,
    general: String,
    _tmp: TempDir,
}

async fn setup() -> Env {
    fake_cli();
    let tmp = tempdir().unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let db = Database::init(tmp.path()).await.unwrap();
    let config = Config {
        data_dir: tmp.path().to_path_buf(),
        host: "127.0.0.1".into(),
        port,
        laya_url: "http://127.0.0.1:9".into(),
        browser_cdp_url: Some("http://127.0.0.1:9".into()),
        ..Config::default()
    };
    let state = AppState::new(
        config.clone(),
        db,
        ToolRunner::new(tmp.path().join("workspace")),
        PermissionBroker::new(),
        LayaRouter::new(config.laya_url.clone()),
    );
    let app = create_router(state.clone());
    let served = app.clone();
    tokio::spawn(async move { axum::serve(listener, served).await.unwrap() });
    let space = SpaceId::default_space();
    let general = state.db.list_channels(&space).await.unwrap().into_iter().find(|c| c.name == "general").unwrap().id;
    state.db.set_space_approvals(&space, "off").await.unwrap();
    let raw = sqlx::SqlitePool::connect(&format!("sqlite://{}", tmp.path().join("kwnt.db").display())).await.unwrap();
    Env { app, state, raw, general, _tmp: tmp }
}

async fn send(app: &Router, method: &str, uri: &str, auth: Option<&str>, body: Option<Value>) -> (StatusCode, Value) {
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

async fn cli_bot(e: &Env, name: &str) -> Kwant {
    let bot = json!({"name": name, "title": format!("{name} the tester"), "persona_prompt": "Test persona",
                     "avatar_sprite": "s", "driver_type": "cli", "preferred_model": "claude"});
    let (s, v) = send(&e.app, "POST", "/api/kwants", None, Some(bot)).await;
    assert!(s.is_success(), "{s} {v}");
    e.state.db.get_kwant(v["id"].as_str().unwrap()).await.unwrap().unwrap()
}

/// A turn token of `bot` in #general (what a bot calling the API holds).
async fn bot_token(e: &Env, bot: &Kwant) -> String {
    let turn_id = format!("t-{}", uuid::Uuid::new_v4());
    let origin = TurnOrigin { channel_id: Some(e.general.clone()), ..Default::default() };
    let scope = SelfScope { kwant_id: bot.id.clone(), kwant_name: bot.name.clone(), origin: Some(origin), turn_id: Some(turn_id.clone()), ..Default::default() };
    mcp_runtime::prepare_turn_with_self(&e.state, bot, Some(turn_id), None, Some(scope)).await.unwrap().1
}

/// What the bot remembers, as planted: memory id by role.
#[derive(Default)]
struct Planted {
    pinned: Vec<String>,
    /// fact n → the two notes that both say it
    dupes: Vec<[String; 2]>,
    stale: Vec<String>,
    pair: [String; 2],
}

const FACTS: usize = 30;
const STALE: usize = 35;

fn fact(n: usize) -> String {
    format!("fact-{n:02}: the deploy window for service {n} is {} UTC", n % 24)
}

/// 100 notes: 3 pinned, 30 facts said twice each, 35 finished one-offs, and one pair that
/// disagrees (the last two).
async fn plant_hundred(e: &Env, bot: &Kwant) -> Planted {
    let db = &e.state.db;
    let mut p = Planted::default();
    for n in 0..3 {
        p.pinned.push(db.add_memory_pinned(&bot.id, &format!("pinned-{n}: always answer in British English"), "agent", true).await.unwrap().id);
    }
    for n in 0..FACTS {
        let a = db.add_memory(&bot.id, &fact(n), "agent").await.unwrap().id;
        let b = db.add_memory(&bot.id, &format!("Reminder, {}", fact(n)), "agent").await.unwrap().id;
        p.dupes.push([a, b]);
    }
    for n in 0..STALE {
        p.stale.push(db.add_memory(&bot.id, &format!("one-off {n}: renamed the report file for ticket {n}, done"), "agent").await.unwrap().id);
    }
    let a = db.add_memory(&bot.id, "The person's time zone is Europe/Berlin", "agent").await.unwrap().id;
    let b = db.add_memory(&bot.id, "The person's time zone is America/New_York", "agent").await.unwrap().id;
    p.pair = [a, b];
    assert_eq!(db.list_memories(&bot.id).await.unwrap().len(), 100);
    p
}

async fn plant(e: &Env, bot: &Kwant, n: usize) {
    for i in 0..n {
        e.state.db.add_memory(&bot.id, &format!("note {i} of {}", bot.name), "agent").await.unwrap();
    }
}

fn full_plan(p: &Planted) -> Plan {
    Plan {
        merge: p.dupes.iter().enumerate().map(|(n, ids)| Merge { ids: ids.to_vec(), text: fact(n) }).collect(),
        drop: p.stale.iter().map(|id| Drop { id: id.clone(), why: "a finished one-off".into() }).collect(),
        disagree: vec![Disagree { a: p.pair[0].clone(), b: p.pair[1].clone(), why: "two different time zones".into() }],
    }
}

/// A scripted engine: counts its calls, keeps the prompt, answers `plan`.
#[derive(Clone, Default)]
struct Engine {
    calls: Arc<AtomicUsize>,
    prompt: Arc<std::sync::Mutex<String>>,
}

impl Engine {
    fn answer(&self, reply: String) -> impl FnOnce(String) -> std::future::Ready<Result<String, String>> {
        let (calls, prompt) = (self.calls.clone(), self.prompt.clone());
        move |p| {
            calls.fetch_add(1, Ordering::SeqCst);
            *prompt.lock().unwrap() = p;
            std::future::ready(Ok(reply))
        }
    }
    fn calls(&self) -> usize {
        self.calls.load(Ordering::SeqCst)
    }
}

/// Every memory row of the bot, every column exactly as stored (`quote()` keeps types), with its
/// rowid, by id.
async fn raw_rows(e: &Env, kwant_id: &str) -> BTreeMap<String, String> {
    let cols: Vec<(String,)> = sqlx::query_as("SELECT name FROM pragma_table_info('kwant_memories') ORDER BY cid").fetch_all(&e.raw).await.unwrap();
    let parts: Vec<String> = cols.iter().map(|(c,)| format!("quote(\"{c}\")")).collect();
    let sql = format!("SELECT id, quote(rowid) || '|' || {} FROM kwant_memories WHERE kwant_id = ?", parts.join(" || '|' || "));
    sqlx::query_as::<_, (String, String)>(&sql).bind(kwant_id).fetch_all(&e.raw).await.unwrap().into_iter().collect()
}

/// The ledger mirror of the bot's notes: each in-force fact by memory id, every column but the
/// fact's own id and times (the ledger is append-only: a restored note gets a new fact row).
async fn mirror(e: &Env, kwant_id: &str) -> BTreeMap<String, String> {
    let cols = "space_id, scope, scope_id, statement, subject, source_kind, source_ref, author_kwant_id, trust, status, \
                valid_from, valid_until, memory_id, pinned, decided_by";
    let parts: Vec<String> = cols.split(", ").map(|c| format!("quote({c})")).collect();
    let sql = format!(
        "SELECT memory_id, {} FROM knowledge_facts WHERE scope = 'bot' AND scope_id = ? AND memory_id IS NOT NULL \
         AND status IN ('proposed', 'accepted', 'disputed')",
        parts.join(" || '|' || ")
    );
    sqlx::query_as::<_, (String, String)>(&sql).bind(kwant_id).fetch_all(&e.raw).await.unwrap().into_iter().collect()
}

async fn live_fact(e: &Env, memory_id: &str) -> String {
    let (id,): (String,) = sqlx::query_as("SELECT id FROM knowledge_facts WHERE memory_id = ? AND status IN ('proposed', 'accepted', 'disputed')")
        .bind(memory_id)
        .fetch_one(&e.raw)
        .await
        .unwrap();
    id
}

async fn tidy(e: &Env, bot: &Kwant, engine: &Engine, plan: &Plan) -> Outcome {
    let reply = serde_json::to_string(plan).unwrap();
    memory_tidy::tidy_with(&e.state, bot, "now", engine.answer(reply)).await.expect("the tidy should run").expect("the tidy should finish")
}

#[tokio::test]
async fn a_hundred_notes_end_under_sixty_with_pins_kept_and_the_pair_disputed() {
    let e = setup().await;
    let bot = cli_bot(&e, "Tidy").await;
    let p = plant_hundred(&e, &bot).await;
    let pinned_before: Vec<String> = {
        let rows = raw_rows(&e, &bot.id).await;
        p.pinned.iter().map(|id| rows[id].clone()).collect()
    };
    let engine = Engine::default();
    let out = tidy(&e, &bot, &engine, &full_plan(&p)).await;
    let Outcome::Applied(run) = out else { panic!("expected the plan applied: {out:?}") };
    assert_eq!(engine.calls(), 1);

    // The model saw every note with id, text, pinned and created_at, and the pinned ones as keep
    let prompt = engine.prompt.lock().unwrap().clone();
    let shown: Vec<Value> = serde_json::from_str(prompt.split("Memories:\n").nth(1).unwrap()).unwrap();
    assert_eq!(shown.len(), 100);
    for m in &shown {
        assert!(m["id"].is_string() && m["text"].is_string() && m["created_at"].is_string(), "{m}");
        let pinned = p.pinned.contains(&m["id"].as_str().unwrap().to_string());
        assert_eq!(m["pinned"], pinned, "{m}");
        assert_eq!(m["keep"], pinned, "{m}");
    }

    let left = e.state.db.list_memories(&bot.id).await.unwrap();
    assert!(left.len() < 60, "{} notes left", left.len());
    assert_eq!(left.len(), 3 + FACTS + 2);
    assert_eq!((run.memories_before, run.memories_after), (100, left.len() as i64));
    // Every fact survives in some note
    for n in 0..FACTS {
        assert!(left.iter().any(|m| m.text.contains(&format!("fact-{n:02}:"))), "fact {n} lost");
    }
    // Pinned notes byte for byte
    let rows = raw_rows(&e, &bot.id).await;
    for (id, before) in p.pinned.iter().zip(&pinned_before) {
        assert_eq!(&rows[id], before, "pinned note {id} changed");
    }
    // The oldest of each pair kept its id, the other is gone; one-offs are gone
    for (n, [a, b]) in p.dupes.iter().enumerate() {
        assert_eq!(left.iter().find(|m| &m.id == a).map(|m| m.text.clone()), Some(fact(n)));
        assert!(!rows.contains_key(b));
    }
    assert!(p.stale.iter().all(|id| !rows.contains_key(id)));
    // The pair is an open dispute, both notes still there
    let (fa, fb) = (live_fact(&e, &p.pair[0]).await, live_fact(&e, &p.pair[1]).await);
    let disputes = e.state.db.disputes_of(&[fa.clone(), fb.clone()]).await.unwrap();
    assert_eq!(disputes.len(), 1, "{disputes:?}");
    assert_eq!(disputes[0].status, "open");
    assert_eq!(disputes[0].cause, "bot");
    let mut sides = [disputes[0].fact_a.clone(), disputes[0].fact_b.clone()];
    sides.sort();
    let mut want = [fa, fb];
    want.sort();
    assert_eq!(sides, want);

    // The change list names every merge, drop and disagreement, with the text before
    let changes: Value = serde_json::from_str(&run.changes).unwrap();
    let merged = changes["merged"].as_array().unwrap();
    assert_eq!(merged.len(), FACTS);
    for (n, [a, b]) in p.dupes.iter().enumerate() {
        let m = merged.iter().find(|m| m["kept_id"] == a.as_str()).unwrap_or_else(|| panic!("merge of fact {n} missing"));
        assert_eq!(m["removed_ids"], json!([b]));
        assert_eq!(m["text"], fact(n));
        assert_eq!(m["before"][1]["text"], format!("Reminder, {}", fact(n)));
    }
    let removed = changes["removed"].as_array().unwrap();
    assert_eq!(removed.len(), STALE);
    assert!(p.stale.iter().all(|id| removed.iter().any(|r| r["id"] == id.as_str() && r["why"] == "a finished one-off" && r["text"].is_string())));
    let disagreeing = changes["disagreeing"].as_array().unwrap();
    assert_eq!(disagreeing.len(), 1);
    assert_eq!(disagreeing[0]["a"]["id"], p.pair[0].as_str());
    assert_eq!(disagreeing[0]["b"]["text"], "The person's time zone is America/New_York");
    assert_eq!(disagreeing[0]["dispute_id"], disputes[0].id.as_str());

    // Now under the 60-note floor: the next tidy is skipped without a call (the cheaper guard
    // goes first; "nothing new" has its own case in the guards test)
    assert_eq!(memory_tidy::tidy_with(&e.state, &bot, "night", engine.answer("{}".into())).await.err(), Some(Skip::TooFew(left.len())));
    assert_eq!(engine.calls(), 1);
}

#[tokio::test]
async fn undo_puts_rows_and_mirror_back_byte_for_byte_unless_the_bot_changed_one() {
    let e = setup().await;
    let bot = cli_bot(&e, "Undo").await;
    let p = plant_hundred(&e, &bot).await;
    let (rows_before, mirror_before) = (raw_rows(&e, &bot.id).await, mirror(&e, &bot.id).await);
    let engine = Engine::default();
    let Outcome::Applied(run) = tidy(&e, &bot, &engine, &full_plan(&p)).await else { panic!("not applied") };
    assert_ne!(raw_rows(&e, &bot.id).await, rows_before);

    let undone = e.state.db.undo_memory_tidy(&bot.id, &run.id, e.state.spend.now()).await.unwrap();
    assert_eq!(undone.status, "undone");
    assert_eq!(raw_rows(&e, &bot.id).await, rows_before, "rows not restored byte for byte");
    assert_eq!(mirror(&e, &bot.id).await, mirror_before, "ledger mirror not restored");
    // The dispute the run opened is dismissed, not left open
    let (fa, fb) = (live_fact(&e, &p.pair[0]).await, live_fact(&e, &p.pair[1]).await);
    assert!(e.state.db.disputes_of(&[fa, fb]).await.unwrap().iter().all(|d| d.status != "open"));
    // Twice is refused
    assert!(matches!(e.state.db.undo_memory_tidy(&bot.id, &run.id, e.state.spend.now()).await, Err(UndoError::NotApplied(_))));

    // Tidy again (the bot changed a note, so there is something new), then the bot edits a
    // merged note: Undo is refused, names it, and changes nothing
    e.state.db.agent_update_memory(&bot.id, &p.stale[0], "one-off 0: renamed the report file, done for good").await.unwrap();
    let Outcome::Applied(run) = tidy(&e, &bot, &engine, &full_plan(&p)).await else { panic!("not applied") };
    let edited = &p.dupes[4][0];
    e.state.db.agent_update_memory(&bot.id, edited, "fact-04: the deploy window for service 4 moved to 6 UTC").await.unwrap();
    let (rows, facts) = (raw_rows(&e, &bot.id).await, mirror(&e, &bot.id).await);
    let refused = e.state.db.undo_memory_tidy(&bot.id, &run.id, e.state.spend.now()).await.unwrap_err();
    assert!(matches!(&refused, UndoError::ChangedSince { id, removed: false, .. } if id == edited), "{refused:?}");
    let said = refused.to_string();
    assert!(said.contains(&fact(4)) && said.contains(edited.as_str()), "{said}");
    assert_eq!(raw_rows(&e, &bot.id).await, rows);
    assert_eq!(mirror(&e, &bot.id).await, facts);
    assert_eq!(e.state.db.memory_tidy_run(&bot.id, &run.id).await.unwrap().unwrap().status, "applied");
}

#[tokio::test]
async fn a_skipped_tidy_calls_no_model_and_writes_nothing() {
    let e = setup().await;
    let engine = Engine::default();
    let empty = || engine.answer(r#"{"merge":[],"drop":[],"disagree":[]}"#.into());
    let skipped = |want: Skip| move |got: Result<Result<Outcome, String>, Skip>| assert_eq!(got.err(), Some(want));

    // Busy: a running or queued turn
    let busy = cli_bot(&e, "Busy").await;
    plant(&e, &busy, 60).await;
    e.state.turns.set_turn(ActiveTurn {
        turn_id: "t-busy".into(),
        kwant_id: busy.id.clone(),
        context_id: "dm".into(),
        thread_id: None,
        state: "queued".into(),
        since: chrono::Utc::now(),
        purpose: None,
        audit: None,
    });
    skipped(Skip::Busy)(memory_tidy::tidy_with(&e.state, &busy, "night", empty()).await);

    // Paused at its monthly budget
    let broke = cli_bot(&e, "Broke").await;
    plant(&e, &broke, 60).await;
    e.state.db.set_bot_budget(&broke.id, 100, 0.0).await.unwrap();
    bot_budget::book(&e.state, &broke.id, 500, 0.0, true).await;
    assert!(matches!(memory_tidy::tidy_with(&e.state, &broke, "night", empty()).await.err(), Some(Skip::NoBudget(_))));

    // Under 60 notes
    let few = cli_bot(&e, "Few").await;
    plant(&e, &few, 59).await;
    skipped(Skip::TooFew(59))(memory_tidy::tidy_with(&e.state, &few, "night", empty()).await);

    // The setting off
    let ready = cli_bot(&e, "Ready").await;
    plant(&e, &ready, 60).await;
    let (s, v) = send(&e.app, "POST", "/api/settings", None, Some(json!({"memory_tidy": "off"}))).await;
    assert!(s.is_success(), "{v}");
    let (_, v) = send(&e.app, "GET", "/api/settings", None, None).await;
    assert_eq!(v["memory_tidy"], "off");
    skipped(Skip::Off)(memory_tidy::tidy_with(&e.state, &ready, "night", empty()).await);
    let (s, _) = send(&e.app, "POST", "/api/settings", None, Some(json!({"memory_tidy": "sometimes"}))).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);

    assert_eq!(engine.calls(), 0, "a skipped tidy called the model");
    for bot in [&busy, &broke, &few, &ready] {
        assert!(e.state.db.memory_tidy_runs(&bot.id, 10).await.unwrap().is_empty(), "a skipped tidy wrote a run");
    }

    // On again, the ready bot runs once; then nothing new is skipped, until a note changes
    let (s, _) = send(&e.app, "POST", "/api/settings", None, Some(json!({"memory_tidy": "on"}))).await;
    assert!(s.is_success());
    assert!(matches!(memory_tidy::tidy_with(&e.state, &ready, "night", empty()).await, Ok(Ok(Outcome::Applied(_)))));
    assert_eq!(engine.calls(), 1);
    skipped(Skip::NothingNew)(memory_tidy::tidy_with(&e.state, &ready, "night", empty()).await);
    assert_eq!(engine.calls(), 1);
    assert_eq!(e.state.db.memory_tidy_runs(&ready.id, 10).await.unwrap().len(), 1);
    e.state.db.add_memory(&ready.id, "a new note", "agent").await.unwrap();
    assert!(memory_tidy::tidy_with(&e.state, &ready, "night", empty()).await.is_ok());
    assert_eq!(engine.calls(), 2);
}

#[tokio::test]
async fn a_bad_plan_is_rejected_whole_and_nothing_changes() {
    let e = setup().await;
    let bot = cli_bot(&e, "Strict").await;
    let p = plant_hundred(&e, &bot).await;
    let person_note = {
        // Make room for the person's note: the bot drops one one-off itself
        e.state.db.agent_delete_memory(&bot.id, &p.stale[34]).await.unwrap();
        e.state.db.add_memory(&bot.id, "The person wrote this", "user").await.unwrap().id
    };
    let other = cli_bot(&e, "Other").await;
    let theirs = e.state.db.add_memory(&other.id, "someone else's note", "agent").await.unwrap().id;
    let reading = e.state.db.memory_tidy_reading(&bot.id).await.unwrap();
    let seen: HashMap<String, String> = reading.memories.iter().map(|m| (m.id.clone(), m.updated_at.clone())).collect();
    let (rows, facts) = (raw_rows(&e, &bot.id).await, mirror(&e, &bot.id).await);
    let good = Merge { ids: p.dupes[0].to_vec(), text: fact(0) };
    let with = |extra: Plan| Plan {
        merge: [vec![good.clone()], extra.merge].concat(),
        drop: extra.drop,
        disagree: extra.disagree,
    };
    let drop = |id: &str| Drop { id: id.into(), why: String::new() };
    let cases: Vec<(&str, Plan, PlanError)> = vec![
        ("unknown id", with(Plan { drop: vec![drop("no-such-id")], ..Default::default() }), PlanError::UnknownId("no-such-id".into())),
        ("another bot's id", with(Plan { drop: vec![drop(&theirs)], ..Default::default() }), PlanError::OtherBot(theirs.clone())),
        (
            "too-long text",
            with(Plan { merge: vec![Merge { ids: p.dupes[1].to_vec(), text: "x".repeat(501) }], ..Default::default() }),
            PlanError::BadText { ids: p.dupes[1].to_vec(), why: String::new() },
        ),
        (
            "a pinned note merged",
            with(Plan { merge: vec![Merge { ids: vec![p.pinned[0].clone(), p.stale[0].clone()], text: "merged".into() }], ..Default::default() }),
            PlanError::Pinned(p.pinned[0].clone()),
        ),
        ("a pinned note dropped", with(Plan { drop: vec![drop(&p.pinned[1])], ..Default::default() }), PlanError::Pinned(p.pinned[1].clone())),
        ("the person's note dropped", with(Plan { drop: vec![drop(&person_note)], ..Default::default() }), PlanError::PersonWritten(person_note.clone())),
        ("an id used twice", with(Plan { drop: vec![drop(&p.dupes[0][1])], ..Default::default() }), PlanError::UsedTwice(p.dupes[0][1].clone())),
        (
            "an id twice in one merge",
            with(Plan { merge: vec![Merge { ids: vec![p.stale[1].clone(), p.stale[1].clone()], text: "t".into() }], ..Default::default() }),
            PlanError::UsedTwice(p.stale[1].clone()),
        ),
        (
            "an id in a merge and a disagreement",
            with(Plan { disagree: vec![Disagree { a: p.dupes[0][0].clone(), b: p.pair[0].clone(), why: String::new() }], ..Default::default() }),
            PlanError::UsedTwice(p.dupes[0][0].clone()),
        ),
        (
            "a merge of one",
            with(Plan { merge: vec![Merge { ids: vec![p.stale[2].clone()], text: "t".into() }], ..Default::default() }),
            PlanError::MergeNeedsTwo,
        ),
    ];
    let now = e.state.spend.now();
    for (what, plan, want) in cases {
        let got = e.state.db.apply_memory_tidy(&bot.id, "now", &plan, &seen, false, now, now).await.unwrap();
        let Applied::Rejected(run, err) = got else { panic!("{what}: applied") };
        match (&err, &want) {
            (PlanError::BadText { ids, .. }, PlanError::BadText { ids: w, .. }) => assert_eq!(ids, w, "{what}"),
            _ => assert_eq!(err, want, "{what}"),
        }
        assert_eq!(run.status, "rejected", "{what}");
        assert_eq!(run.error.as_deref(), Some(err.to_string().as_str()), "{what}");
        assert_eq!(raw_rows(&e, &bot.id).await, rows, "{what}: rows changed");
        assert_eq!(mirror(&e, &bot.id).await, facts, "{what}: ledger changed");
    }
    // A note that changed after the model read it refuses the plan too
    e.state.db.agent_update_memory(&bot.id, &p.dupes[0][1], "Reminder, fact-00 again").await.unwrap();
    let rows = raw_rows(&e, &bot.id).await;
    let got = e.state.db.apply_memory_tidy(&bot.id, "now", &with(Plan::default()), &seen, false, now, now).await.unwrap();
    assert!(matches!(&got, Applied::Rejected(_, PlanError::Changed(id)) if id == &p.dupes[0][1]), "{got:?}");
    assert_eq!(raw_rows(&e, &bot.id).await, rows);
    // The other bot's note is untouched
    assert_eq!(e.state.db.list_memories(&other.id).await.unwrap().len(), 1);

    // A reply that isn't a plan is a failed run that changes nothing
    let engine = Engine::default();
    let out = memory_tidy::tidy_with(&e.state, &bot, "now", engine.answer("I tidied it all for you!".into())).await.unwrap().unwrap();
    assert!(matches!(out, Outcome::Failed(ref r) if r.status == "failed"), "{out:?}");
    assert_eq!(raw_rows(&e, &bot.id).await, rows);
}

/// Applies `plan` straight to the database, as the model saw the notes just now (no guards).
async fn apply(e: &Env, bot: &Kwant, plan: &Plan, outside: bool) -> Applied {
    let reading = e.state.db.memory_tidy_reading(&bot.id).await.unwrap();
    let seen: HashMap<String, String> = reading.memories.iter().map(|m| (m.id.clone(), m.updated_at.clone())).collect();
    let now = e.state.spend.now();
    e.state.db.apply_memory_tidy(&bot.id, "now", plan, &seen, outside, now, now).await.unwrap()
}

/// The fact in force of a memory: (trust, status, source_kind, source_ref).
async fn fact_of(e: &Env, memory_id: &str) -> (String, String, String, Option<String>) {
    sqlx::query_as("SELECT trust, status, source_kind, source_ref FROM knowledge_facts WHERE memory_id = ? AND status IN ('proposed', 'accepted', 'disputed')")
        .bind(memory_id)
        .fetch_one(&e.raw)
        .await
        .unwrap()
}

#[tokio::test]
async fn a_note_the_ledger_holds_for_the_person_is_never_merged_or_dropped() {
    use kwnt::db::truth_ledger::Decision;
    let e = setup().await;
    let bot = cli_bot(&e, "Held").await;
    let p = plant_hundred(&e, &bot).await;
    let db = &e.state.db;
    let space = SpaceId::default_space();
    // Room for two notes from a turn that read outside text: the bot drops two one-offs itself
    db.agent_delete_memory(&bot.id, &p.stale[33]).await.unwrap();
    db.agent_delete_memory(&bot.id, &p.stale[34]).await.unwrap();
    // The person accepts one outside note (decided by the person) and rejects the other (no
    // fact in force any more, the note itself stays)
    let accepted = db.add_memory_from(&bot.id, "The person's office is in Lisbon", "agent", false, Some("t-web")).await.unwrap().id;
    let rejected = db.add_memory_from(&bot.id, "The person's office is in Porto", "agent", false, Some("t-web")).await.unwrap().id;
    assert_eq!(db.decide_fact(space.as_str(), &live_fact(&e, &accepted).await, true).await.unwrap(), Decision::Done);
    let rejected_fact = live_fact(&e, &rejected).await;
    assert_eq!(db.decide_fact(space.as_str(), &rejected_fact, false).await.unwrap(), Decision::Done);
    let (n,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM knowledge_facts WHERE memory_id = ? AND status IN ('proposed', 'accepted', 'disputed')")
        .bind(&rejected)
        .fetch_one(&e.raw)
        .await
        .unwrap();
    assert_eq!(n, 0, "the rejected note still has a fact in force");
    // The pair waits for the person as an open dispute
    let (fa, fb) = (live_fact(&e, &p.pair[0]).await, live_fact(&e, &p.pair[1]).await);
    let dispute = db.open_dispute(&fa, &fb, "bot", &bot.id).await.unwrap().expect("a dispute");
    assert_eq!(fact_of(&e, &p.pair[0]).await.1, "disputed");

    // The model is told to keep all four
    let reading = db.memory_tidy_reading(&bot.id).await.unwrap();
    for id in [&p.pair[0], &p.pair[1], &accepted, &rejected] {
        let shown = reading.memories.iter().find(|m| &m.id == id).unwrap();
        assert!(shown.keep && !shown.pinned, "{id} not shown as keep");
    }

    let (rows, facts) = (raw_rows(&e, &bot.id).await, mirror(&e, &bot.id).await);
    let good = Merge { ids: p.dupes[0].to_vec(), text: fact(0) };
    let with = |extra: Plan| Plan {
        merge: [vec![good.clone()], extra.merge].concat(),
        drop: extra.drop,
        disagree: extra.disagree,
    };
    let drop = |id: &str| Drop { id: id.into(), why: String::new() };
    let merge = |a: &str, b: &str| Merge { ids: vec![a.into(), b.into()], text: "merged".into() };
    let cases: Vec<(&str, Plan, PlanError)> = vec![
        ("a disputed note merged", with(Plan { merge: vec![merge(&p.stale[0], &p.pair[0])], ..Default::default() }), PlanError::Held(p.pair[0].clone())),
        ("a disputed note dropped", with(Plan { drop: vec![drop(&p.pair[1])], ..Default::default() }), PlanError::Held(p.pair[1].clone())),
        ("a person-accepted note merged", with(Plan { merge: vec![merge(&accepted, &p.stale[1])], ..Default::default() }), PlanError::Held(accepted.clone())),
        ("a person-accepted note dropped", with(Plan { drop: vec![drop(&accepted)], ..Default::default() }), PlanError::Held(accepted.clone())),
        ("a person-rejected note merged", with(Plan { merge: vec![merge(&p.stale[2], &rejected)], ..Default::default() }), PlanError::Held(rejected.clone())),
        ("a person-rejected note dropped", with(Plan { drop: vec![drop(&rejected)], ..Default::default() }), PlanError::Held(rejected.clone())),
        (
            "a disagreement with a side that has no fact in force",
            with(Plan { disagree: vec![Disagree { a: p.stale[3].clone(), b: rejected.clone(), why: String::new() }], ..Default::default() }),
            PlanError::Held(rejected.clone()),
        ),
    ];
    for (what, plan, want) in cases {
        let Applied::Rejected(run, err) = apply(&e, &bot, &plan, true).await else { panic!("{what}: applied") };
        assert_eq!(err, want, "{what}");
        assert_eq!(run.status, "rejected", "{what}");
        assert_eq!(raw_rows(&e, &bot.id).await, rows, "{what}: rows changed");
        assert_eq!(mirror(&e, &bot.id).await, facts, "{what}: ledger changed");
        let disputes = db.disputes_of(&[fa.clone(), fb.clone()]).await.unwrap();
        assert_eq!(disputes.len(), 1, "{what}");
        assert_eq!((disputes[0].id.as_str(), disputes[0].status.as_str()), (dispute.id.as_str(), "open"), "{what}");
    }
}

#[tokio::test]
async fn a_merge_in_a_bot_that_read_outside_text_stays_outside() {
    let e = setup().await;
    let db = &e.state.db;
    let engine = Engine::default();
    let plan_for = |a: &str, b: &str| Plan {
        merge: vec![Merge { ids: vec![a.into(), b.into()], text: "The release train leaves on Thursdays at 14 UTC".into() }],
        ..Default::default()
    };

    // A bot with one note from a turn that read outside text (not one of the merged ones)
    let bot = cli_bot(&e, "Tainted").await;
    plant(&e, &bot, 60).await;
    let web = db.add_memory_from(&bot.id, "A web page said the release train leaves on Thursdays", "agent", false, Some("t-web")).await.unwrap().id;
    assert_eq!(fact_of(&e, &web).await.0, "outside");
    let a = db.add_memory(&bot.id, "Release train: Thursdays", "agent").await.unwrap().id;
    let b = db.add_memory(&bot.id, "The release train is at 14 UTC", "agent").await.unwrap().id;
    assert_eq!(fact_of(&e, &a).await.0, "bot");
    assert!(db.memory_tidy_reading(&bot.id).await.unwrap().outside);
    let mirror_before = mirror(&e, &bot.id).await;

    let Outcome::Applied(run) = tidy(&e, &bot, &engine, &plan_for(&a, &b)).await else { panic!("not applied") };
    let (trust, status, kind, source) = fact_of(&e, &a).await;
    assert_eq!(trust, "outside", "a merge laundered outside text into bot trust");
    assert_eq!(status, "proposed");
    assert_eq!(kind, "bot");
    assert_eq!(source.as_deref(), Some(format!("memory-tidy:{}", run.id).as_str()));
    let (left,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM fact_provenance").fetch_one(&e.raw).await.unwrap();
    assert_eq!(left, 0, "the provenance marker outlived the write");
    // Undo puts the bot trust back
    db.undo_memory_tidy(&bot.id, &run.id, e.state.spend.now()).await.unwrap();
    assert_eq!(mirror(&e, &bot.id).await, mirror_before);

    // A bot that never read outside text: the merged note stays the bot's
    let clean = cli_bot(&e, "Clean").await;
    plant(&e, &clean, 60).await;
    let a = db.add_memory(&clean.id, "Release train: Thursdays", "agent").await.unwrap().id;
    let b = db.add_memory(&clean.id, "The release train is at 14 UTC", "agent").await.unwrap().id;
    assert!(!db.memory_tidy_reading(&clean.id).await.unwrap().outside);
    let Outcome::Applied(_) = tidy(&e, &clean, &engine, &plan_for(&a, &b)).await else { panic!("not applied") };
    let (trust, status, kind, _) = fact_of(&e, &a).await;
    assert_eq!((trust.as_str(), status.as_str(), kind.as_str()), ("bot", "accepted", "bot"));
}

/// Undo refused: the bot's rows are as they were and the run is still `applied`.
async fn unchanged(e: &Env, bot: &Kwant, rows: &BTreeMap<String, String>, run_id: &str) {
    assert_eq!(&raw_rows(e, &bot.id).await, rows);
    assert_eq!(e.state.db.memory_tidy_run(&bot.id, run_id).await.unwrap().unwrap().status, "applied");
}

#[tokio::test]
async fn undo_is_refused_when_a_kept_note_went_an_id_is_taken_or_the_cap_would_pass() {
    let e = setup().await;
    let db = &e.state.db;
    let bot = cli_bot(&e, "Refused").await;
    let p = plant_hundred(&e, &bot).await;
    let applied = |a: Applied| match a {
        Applied::Done(run) => run,
        Applied::Rejected(_, err) => panic!("rejected: {err}"),
    };

    // The bot removed a note the tidy kept
    let run = applied(apply(&e, &bot, &Plan { merge: vec![Merge { ids: p.dupes[0].to_vec(), text: fact(0) }], ..Default::default() }, false).await);
    db.agent_delete_memory(&bot.id, &p.dupes[0][0]).await.unwrap();
    let rows = raw_rows(&e, &bot.id).await;
    let refused = db.undo_memory_tidy(&bot.id, &run.id, e.state.spend.now()).await.unwrap_err();
    assert!(matches!(&refused, UndoError::ChangedSince { id, removed: true, .. } if id == &p.dupes[0][0]), "{refused:?}");
    assert!(refused.to_string().contains(&fact(0)), "{refused}");
    unchanged(&e, &bot, &rows, &run.id).await;

    // A removed note's id is in use again
    let run = applied(apply(&e, &bot, &Plan { drop: vec![Drop { id: p.stale[0].clone(), why: "done".into() }], ..Default::default() }, false).await);
    let other = cli_bot(&e, "Squatter").await;
    sqlx::query("INSERT INTO kwant_memories (id, kwant_id, text, source, created_at, updated_at) VALUES (?, ?, 'squatting', 'agent', datetime('now'), datetime('now'))")
        .bind(&p.stale[0])
        .bind(&other.id)
        .execute(&e.raw)
        .await
        .unwrap();
    let rows = raw_rows(&e, &bot.id).await;
    let refused = db.undo_memory_tidy(&bot.id, &run.id, e.state.spend.now()).await.unwrap_err();
    assert_eq!(refused, UndoError::IdTaken(p.stale[0].clone()));
    unchanged(&e, &bot, &rows, &run.id).await;

    // Putting the removed notes back would pass the cap
    let drops: Vec<Drop> = p.stale[1..].iter().map(|id| Drop { id: id.clone(), why: "done".into() }).collect();
    let back = drops.len() as i64;
    let run = applied(apply(&e, &bot, &Plan { drop: drops, ..Default::default() }, false).await);
    let count = db.list_memories(&bot.id).await.unwrap().len() as i64;
    for i in 0..(101 - count - back).max(0) {
        db.add_memory(&bot.id, &format!("new note {i}"), "agent").await.unwrap();
    }
    let count = db.list_memories(&bot.id).await.unwrap().len() as i64;
    assert!(count + back > 100);
    let rows = raw_rows(&e, &bot.id).await;
    let refused = db.undo_memory_tidy(&bot.id, &run.id, e.state.spend.now()).await.unwrap_err();
    assert_eq!(refused, UndoError::TooMany { now: count, back });
    unchanged(&e, &bot, &rows, &run.id).await;
}

#[tokio::test]
async fn the_routes_tidy_now_list_and_undo_for_the_person_only() {
    let e = setup().await;
    let bot = cli_bot(&e, "Routed").await;
    let p = plant_hundred(&e, &bot).await;
    let rows_before = raw_rows(&e, &bot.id).await;
    // Merges only: 70 notes stay, above the 60 floor, so a second tidy reaches "nothing new"
    let merges = Plan { merge: full_plan(&p).merge, ..Default::default() };
    std::fs::write(fake_cli().join("plan.json"), serde_json::to_string(&merges).unwrap()).unwrap();
    let base = format!("/api/kwants/{}/memory-tidy", bot.id);

    // A bot can't list, start or undo a tidy, its own included
    let token = bot_token(&e, &bot).await;
    for (method, uri) in [("GET", base.clone()), ("POST", format!("{base}/run")), ("POST", format!("{base}/mt_x/undo"))] {
        let (s, v) = send(&e.app, method, &uri, Some(&token), None).await;
        assert_eq!(s, StatusCode::FORBIDDEN, "{method} {uri}: {v}");
        assert_eq!(v["code"], "person_only", "{v}");
    }
    assert!(cli_prompts().is_empty());

    let (s, v) = send(&e.app, "POST", &format!("{base}/run"), None, None).await;
    assert_eq!(s, StatusCode::ACCEPTED, "{v}");
    let deadline = Instant::now() + Duration::from_secs(60);
    let run = loop {
        let (s, v) = send(&e.app, "GET", &base, None, None).await;
        assert_eq!(s, StatusCode::OK, "{v}");
        if v["running"] == false && v["runs"].as_array().is_some_and(|r| !r.is_empty()) {
            break v["runs"][0].clone();
        }
        assert!(Instant::now() < deadline, "the tidy never finished: {v}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    };
    assert_eq!(run["status"], "applied", "{run}");
    assert_eq!(run["trigger"], "now");
    assert_eq!(run["can_undo"], true);
    assert_eq!(run["changes"]["merged"].as_array().unwrap().len(), FACTS);
    assert_eq!(e.state.db.list_memories(&bot.id).await.unwrap().len(), 100 - FACTS);
    // One quiet call on the bot's own engine, with the notes in it
    let prompts = cli_prompts();
    assert_eq!(prompts.len(), 1, "{prompts:?}");
    assert!(prompts[0].contains(&p.pair[0]) && prompts[0].contains("reply with only one JSON object"), "{}", prompts[0]);

    // Nothing new: 409 with the reason, no call
    let (s, v) = send(&e.app, "POST", &format!("{base}/run"), None, None).await;
    assert_eq!(s, StatusCode::CONFLICT, "{v}");
    assert_eq!(v["skipped"], "nothing_new");
    assert_eq!(cli_prompts().len(), 1);

    let (s, v) = send(&e.app, "POST", &format!("{base}/{}/undo", run["id"].as_str().unwrap()), None, None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["run"]["status"], "undone");
    assert_eq!(raw_rows(&e, &bot.id).await, rows_before);
    let (s, v) = send(&e.app, "POST", &format!("{base}/{}/undo", run["id"].as_str().unwrap()), None, None).await;
    assert_eq!(s, StatusCode::CONFLICT, "{v}");
    let (s, _) = send(&e.app, "POST", &format!("{base}/mt_nope/undo"), None, None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let (s, _) = send(&e.app, "GET", "/api/kwants/kw_nope/memory-tidy", None, None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
}

/// `POST …/undo` through the route, as the person's card calls it; the run stays `applied`.
async fn undo_route(e: &Env, bot: &Kwant, run_id: &str) -> (StatusCode, Value) {
    send(&e.app, "POST", &format!("/api/kwants/{}/memory-tidy/{run_id}/undo", bot.id), None, None).await
}

/// The sentence the 409 has always carried, word for word: a refused Undo changes nothing, so
/// asking the database again gives the same refusal.
async fn refusal(e: &Env, bot: &Kwant, run_id: &str) -> String {
    e.state.db.undo_memory_tidy(&bot.id, run_id, e.state.spend.now()).await.unwrap_err().to_string()
}

#[tokio::test]
async fn a_refused_undo_names_the_note_by_id_so_the_card_can_point_at_it() {
    let e = setup().await;
    let db = &e.state.db;
    let bot = cli_bot(&e, "Pointed").await;
    let p = plant_hundred(&e, &bot).await;
    let applied = |a: Applied| match a {
        Applied::Done(run) => run,
        Applied::Rejected(_, err) => panic!("rejected: {err}"),
    };

    // The bot edited a note the tidy wrote
    let run = applied(apply(&e, &bot, &Plan { merge: vec![Merge { ids: p.dupes[1].to_vec(), text: fact(1) }], ..Default::default() }, false).await);
    let edited = &p.dupes[1][0];
    db.agent_update_memory(&bot.id, edited, "fact-01: the deploy window for service 1 moved to 7 UTC").await.unwrap();
    let rows = raw_rows(&e, &bot.id).await;
    let (s, v) = undo_route(&e, &bot, &run.id).await;
    assert_eq!(s, StatusCode::CONFLICT, "{v}");
    assert_eq!(v["note_id"], edited.as_str(), "{v}");
    assert_eq!(v["error"], refusal(&e, &bot, &run.id).await, "{v}");
    assert!(v["error"].as_str().unwrap().contains("changed after the tidy"), "{v}");
    unchanged(&e, &bot, &rows, &run.id).await;

    // The bot removed a note the tidy kept
    let run = applied(apply(&e, &bot, &Plan { merge: vec![Merge { ids: p.dupes[2].to_vec(), text: fact(2) }], ..Default::default() }, false).await);
    db.agent_delete_memory(&bot.id, &p.dupes[2][0]).await.unwrap();
    let rows = raw_rows(&e, &bot.id).await;
    let (s, v) = undo_route(&e, &bot, &run.id).await;
    assert_eq!(s, StatusCode::CONFLICT, "{v}");
    assert_eq!(v["note_id"], p.dupes[2][0].as_str(), "{v}");
    assert_eq!(v["error"], refusal(&e, &bot, &run.id).await, "{v}");
    assert!(v["error"].as_str().unwrap().contains("was removed after the tidy"), "{v}");
    unchanged(&e, &bot, &rows, &run.id).await;

    // A removed note's id is in use again
    let run = applied(apply(&e, &bot, &Plan { drop: vec![Drop { id: p.stale[0].clone(), why: "done".into() }], ..Default::default() }, false).await);
    let other = cli_bot(&e, "Squatter").await;
    sqlx::query("INSERT INTO kwant_memories (id, kwant_id, text, source, created_at, updated_at) VALUES (?, ?, 'squatting', 'agent', datetime('now'), datetime('now'))")
        .bind(&p.stale[0])
        .bind(&other.id)
        .execute(&e.raw)
        .await
        .unwrap();
    let rows = raw_rows(&e, &bot.id).await;
    let (s, v) = undo_route(&e, &bot, &run.id).await;
    assert_eq!(s, StatusCode::CONFLICT, "{v}");
    assert_eq!(v["note_id"], p.stale[0].as_str(), "{v}");
    assert_eq!(v["error"], refusal(&e, &bot, &run.id).await, "{v}");
    assert!(v["error"].as_str().unwrap().contains("exists again"), "{v}");
    unchanged(&e, &bot, &rows, &run.id).await;

    // A refusal about no one note keeps the body as it was: no `note_id`
    let run = applied(apply(&e, &bot, &Plan { drop: vec![Drop { id: p.stale[1].clone(), why: "done".into() }], ..Default::default() }, false).await);
    let (s, v) = undo_route(&e, &bot, &run.id).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let (s, v) = undo_route(&e, &bot, &run.id).await;
    assert_eq!(s, StatusCode::CONFLICT, "{v}");
    assert!(v["error"].as_str().unwrap().contains("can't be undone"), "{v}");
    // (the error-shape layer adds `code` to every refusal, so check only that `note_id` is absent)
    assert!(v.get("note_id").is_none(), "{v}");
}
