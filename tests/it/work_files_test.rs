//! a-big-temp-folder-says-so: `GET /api/spaces/:id/work-files` names the chats whose bots' working
//! files take up a lot of space, and `POST …/:chat/clear` clears one: at once, or after the chat's
//! turn, also when kwant restarts in between. Only the person can. What counts as a lot, and what a
//! drive in the folder does, is tested with the rule itself (`drivers::work_files::rows`).

use crate::common::*;
use axum::http::StatusCode;
use kwnt::db::continuity::RunningTurn;
use kwnt::db::parked::NewParkedTurn;
use kwnt::db::spaces::{NewSpace, SpaceId, DEFAULT_SPACE_ID};
use kwnt::db::threads::{DelegationLinks, NewDelegation};
use kwnt::drivers::events::RuntimeEvent;
use kwnt::drivers::work_files::{
    rows::{Limits, Place, Rows},
    WorkFolder,
};
use kwnt::server::{
    turns::{ActiveTurn, TurnRegistry},
    work_files, AppState,
};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::broadcast::Receiver;
use tokio_util::sync::CancellationToken;

/// The real limits, ten thousand times smaller.
const SMALL: Limits = Limits { big: 500_000, low: 500_000, helps: 100_000, enough: 1_000_000 };

/// Where `space` lists its rows.
fn list_in(space: &str) -> String {
    format!("/api/spaces/{space}/work-files")
}

fn place(env: &Env, free: u64) -> Place {
    Place { root: Some(env.tmp.path().join("kwnt-work-1a2b3c4d")), limits: SMALL, free: Some(free), goes_on_within: None }
}

/// Writes `bytes` in `chat`'s folder, as a turn does that is over.
fn wrote(env: &Env, chat: &str, bytes: usize) -> PathBuf {
    let work = WorkFolder::for_turn(&place(env, 0).root.unwrap(), chat).unwrap();
    std::fs::write(work.path().join("render.png"), vec![7; bytes]).unwrap();
    work.path().to_path_buf()
}

async fn look(state: &AppState) {
    work_files::look(state, &CancellationToken::new()).await;
}

async fn rows(env: &Env, space: &str) -> Vec<Value> {
    let (s, v) = call(&env.app, "GET", &list_in(space), None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    v["rows"].as_array().unwrap().clone()
}

async fn clear(env: &Env, chat: &str) -> Value {
    let (s, v) = call(&env.app, "POST", &format!("{}/{chat}/clear", list_in(DEFAULT_SPACE_ID)), None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    v
}

/// The spaces told since the last call that their rows changed.
fn told(events: &mut Receiver<RuntimeEvent>) -> Vec<String> {
    std::iter::from_fn(|| events.try_recv().ok())
        .filter_map(|e| match e {
            RuntimeEvent::WorkFiles { space_id } => Some(space_id),
            _ => None,
        })
        .collect()
}

async fn other_space(env: &Env) -> SpaceId {
    let new = NewSpace { name: "Lab".into(), icon: "🧪".into(), color: None, this_machine_enabled: true };
    SpaceId::new(env.state.db.create_space(&new).await.unwrap().id)
}

#[tokio::test]
async fn each_kind_of_chat_has_its_row_the_largest_first() {
    let env = setup().await;
    env.state.work_files.set_place(place(&env, 20_000_000));
    let thread = env.state.db.create_thread(&env.a, "Weekly report", "chat", None, "user").await.unwrap().id;
    let channels = env.state.db.list_channels(&SpaceId::default_space()).await.unwrap();
    let channel = channels.iter().find(|c| c.name == "general").unwrap().id.clone();
    wrote(&env, &thread, 700_000);
    wrote(&env, &channel, 900_000);
    wrote(&env, &env.b, 600_000);
    wrote(&env, "a-deleted-chat", 800_000);
    wrote(&env, &env.a, 90_000);
    let mut events = env.state.event_sender.subscribe();
    look(&env.state).await;
    assert_eq!(told(&mut events), [DEFAULT_SPACE_ID], "once for the space");
    let list = rows(&env, DEFAULT_SPACE_ID).await;
    let named: Vec<Value> = list.iter().map(|r| json!([r["chat"], r["kind"], r["kwant_id"], r["name"]])).collect();
    assert_eq!(
        named,
        [json!([channel, "channel", null, "general"]), json!([thread, "thread", env.a, "Weekly report"]), json!([env.b, "main", env.b, null])]
    );
    for r in &list {
        assert_eq!(json!([r["case"], r["free"], r["state"], r["failed"]]), json!(["big", 20_000_000, "open", null]), "{r}");
    }
    assert!((700_000..750_000).contains(&list[1]["size"].as_u64().unwrap()), "{}", list[1]);
    look(&env.state).await;
    assert!(told(&mut events).is_empty(), "nothing changed");
    // The disk fills up, to the last byte
    env.state.work_files.set_place(place(&env, 0));
    look(&env.state).await;
    assert_eq!(told(&mut events), [DEFAULT_SPACE_ID]);
    assert!(rows(&env, DEFAULT_SPACE_ID).await.iter().all(|r| r["case"] == "disk" && r["free"] == 0));
    // A bot's chats go with it
    let (s, v) = call(&env.app, "DELETE", &format!("/api/kwants/{}", env.a), None).await;
    assert!(s.is_success(), "{v}");
    assert_eq!(told(&mut events), [DEFAULT_SPACE_ID]);
    let left: Vec<Value> = rows(&env, DEFAULT_SPACE_ID).await.iter().map(|r| r["kind"].clone()).collect();
    assert_eq!(left, ["channel", "main"]);
}

#[tokio::test]
async fn a_chat_is_cleared_from_its_own_space_only() {
    let env = setup().await;
    env.state.work_files.set_place(place(&env, 20_000_000));
    let lab = other_space(&env).await;
    let folder = wrote(&env, &env.a, 600_000);
    look(&env.state).await;
    assert!(rows(&env, lab.as_str()).await.is_empty());
    for (space, chat) in [(lab.as_str(), env.a.as_str()), (DEFAULT_SPACE_ID, "no-such-chat"), ("nowhere", env.a.as_str())] {
        let uri = format!("{}/{chat}/clear", list_in(space));
        let (s, v) = call(&env.app, "POST", &uri, None).await;
        assert_eq!(s, StatusCode::NOT_FOUND, "{uri}: {v}");
    }
    assert!(folder.exists());
    let size = rows(&env, DEFAULT_SPACE_ID).await[0]["size"].clone();
    let mut events = env.state.event_sender.subscribe();
    assert_eq!(clear(&env, &env.a).await, json!({"result": "cleared", "size": size, "free": 20_000_000}));
    assert!(!folder.exists() && rows(&env, DEFAULT_SPACE_ID).await.is_empty());
    assert_eq!(told(&mut events), [DEFAULT_SPACE_ID]);
    assert_eq!(clear(&env, &env.a).await, json!({"result": "empty", "size": 0, "free": 20_000_000}));
}

#[tokio::test]
async fn a_bot_neither_clears_nor_reads_them() {
    let env = setup().await;
    env.state.work_files.set_place(place(&env, 0));
    let folder = wrote(&env, &env.a, 600_000);
    look(&env.state).await;
    let bot = [("authorization", "Bearer turn-token-of-a-bot")];
    let list = list_in(DEFAULT_SPACE_ID);
    let uri = format!("{list}/{}/clear", env.a);
    let (s, v) = call_with(&env.app, "POST", &uri, None, &bot).await;
    assert_eq!((s, v["error"].as_str()), (StatusCode::FORBIDDEN, Some("only the person clears a chat's working files")));
    assert_eq!(call_with(&env.app, "GET", &list, None, &bot).await.0, StatusCode::FORBIDDEN);
    for (method, uri) in [("POST", uri.as_str()), ("GET", list.as_str())] {
        assert_eq!(call_remote(&env.app, method, uri).await, StatusCode::UNAUTHORIZED, "{method}, another machine without the token");
    }
    assert!(folder.join("render.png").exists());
    let list = rows(&env, DEFAULT_SPACE_ID).await;
    assert_eq!((list.len(), &list[0]["state"]), (1, &json!("open")));
}

#[tokio::test]
async fn a_press_during_a_turn_clears_right_after_it() {
    let env = setup().await;
    env.state.work_files.set_place(place(&env, 20_000_000));
    let folder = wrote(&env, &env.a, 600_000);
    look(&env.state).await;
    let turn = env.state.turns.start_job([env.a.clone()]);
    let mut events = env.state.event_sender.subscribe();
    for _ in 0..2 {
        assert_eq!(clear(&env, &env.a).await["result"], "waiting");
        assert_eq!(rows(&env, DEFAULT_SPACE_ID).await[0]["state"], "waiting", "still there after a reload");
    }
    assert_eq!(told(&mut events), [DEFAULT_SPACE_ID], "the second press changed nothing");
    assert!(folder.join("render.png").exists());
    drop(turn);
    wait_for("the folder to go", || async { !folder.exists() && rows(&env, DEFAULT_SPACE_ID).await.is_empty() }).await;
    wait_for("the space to hear it", || std::future::ready(told(&mut events) == [DEFAULT_SPACE_ID])).await;
}

/// A full disk: the turn is over, and its line in the database couldn't be deleted.
#[tokio::test]
async fn a_press_doesnt_wait_for_the_line_of_a_turn_that_is_over() {
    let env = setup().await;
    env.state.work_files.set_place(place(&env, 0));
    let folder = wrote(&env, &env.a, 600_000);
    look(&env.state).await;
    let started_at = chrono::Utc::now();
    let line = RunningTurn {
        turn_id: "t".into(),
        kwant_id: env.a.clone(),
        kwant_name: "Nova".into(),
        channel_id: None,
        direct_kwant_id: Some(env.a.clone()),
        thread_id: None,
        started_at,
        asks: Some(true),
        prompt: None,
        steps: None,
        resumed: None,
        browser_step: None,
        marks: 0,
        memory_ran_out: false,
    };
    env.state.db.add_running_turn(&line).await.unwrap();
    env.state.turns.set_turn(ActiveTurn {
        turn_id: "t".into(),
        kwant_id: env.a.clone(),
        context_id: env.a.clone(),
        thread_id: None,
        state: "running".into(),
        since: started_at,
        purpose: None,
        audit: None,
    });
    assert_eq!(clear(&env, &env.a).await["result"], "waiting", "it runs, though no job names its chat");
    assert!(folder.join("render.png").exists());
    env.state.turns.end_turn("t");
    wait_for("the folder to go", || async { !folder.exists() && rows(&env, DEFAULT_SPACE_ID).await.is_empty() }).await;
    assert!(env.state.db.running_turn("t").await.unwrap().is_some(), "its line is still there");
}

/// The next process: nothing in memory, the same folders and database.
fn restarted(env: &Env) -> AppState {
    let after = AppState { work_files: Arc::new(Rows::default()), turns: TurnRegistry::default(), ..env.state.clone() };
    after.work_files.set_place(place(env, 20_000_000));
    after
}

/// A reply in `thread` that a restart cut off, about to go on.
fn cut_off(env: &Env, thread: &str) -> NewParkedTurn {
    NewParkedTurn {
        kwant_id: env.a.clone(),
        channel_id: None,
        direct_kwant_id: None,
        thread_id: Some(thread.into()),
        delegation_id: None,
        depth: 0,
        prompt: "go on".into(),
        retry_at: chrono::Utc::now(),
        reason: "restart",
    }
}

/// A hand-off that a restart cut off goes on in its thread: until then a press there waits, however
/// far the restart has come with it. One that waits for a limit or for another hand-off doesn't count.
#[tokio::test]
async fn a_press_waits_for_a_hand_off_that_starts_again() {
    let env = setup().await;
    let new = |title: &str| NewDelegation {
        lead_kwant_id: env.a.clone(),
        specialist_kwant_id: env.b.clone(),
        origin_channel_id: None,
        origin_kwant_id: Some(env.a.clone()),
        origin_thread_id: None,
        team_id: None,
        task: "render it".into(),
        title: title.into(),
        continue_lead: true,
        depth: 1,
        follow_up_at: None,
    };
    let db = &env.state.db;
    let (cut, limited, over) = (
        db.create_delegation(&new("cut off")).await.unwrap().1,
        db.create_delegation(&new("limited")).await.unwrap().1,
        db.create_delegation(&new("over")).await.unwrap().1,
    );
    let behind = DelegationLinks { after: Some(cut.id.clone()), ..DelegationLinks::default() };
    let behind = db.create_linked_delegation(&new("behind it"), &behind).await.unwrap().1;
    let limit = NewParkedTurn { delegation_id: Some(limited.id.clone()), reason: "usage_limit", ..cut_off(&env, &limited.thread_id) };
    db.park_turn(&limit).await.unwrap().unwrap();
    db.finish_delegation(&over.id, "failed", None, None).await.unwrap();
    let goes_on = || async {
        let mut chats = Vec::new();
        for d in [&cut, &limited, &over, &behind] {
            if db.chat_goes_on(&d.thread_id).await.unwrap() {
                chats.push(d.title.clone());
            }
        }
        assert!(!db.chat_goes_on(&env.a).await.unwrap(), "the lead's own chat");
        chats
    };
    assert_eq!(goes_on().await, ["cut off"], "as the restart left it");
    let (again, _) = db.restart_open_delegations().await.unwrap();
    assert_eq!(again.iter().map(|d| d.title.as_str()).collect::<Vec<_>>(), ["cut off"], "the same ones start again");
    assert_eq!(goes_on().await, ["cut off"], "queued, its job not started");
    db.finish_delegation(&cut.id, "completed", None, None).await.unwrap();
    assert!(goes_on().await.is_empty());
}

/// On a full disk a cut-off turn may never start: some minutes after the start a press clears.
#[tokio::test]
async fn a_press_doesnt_wait_for_good_for_a_turn_that_never_goes_on() {
    let env = setup().await;
    env.state.work_files.set_place(place(&env, 0));
    let thread = env.state.db.create_thread(&env.a, "Weekly report", "chat", None, "user").await.unwrap().id;
    let folder = wrote(&env, &thread, 600_000);
    look(&env.state).await;
    env.state.db.park_turn(&cut_off(&env, &thread)).await.unwrap().unwrap();
    assert_eq!(clear(&env, &thread).await["result"], "waiting");
    tokio::time::sleep(Duration::from_millis(1500)).await;
    assert!(folder.exists());
    env.state.work_files.set_place(Place { goes_on_within: Some(Duration::ZERO), ..place(&env, 0) });
    wait_for("the folder to go", || async { !folder.exists() && rows(&env, DEFAULT_SPACE_ID).await.is_empty() }).await;
    assert!(env.state.db.chat_goes_on(&thread).await.unwrap(), "it still says so");
}

/// kwant stops while a press waits: it waits again for the turn the restart cut off, then clears.
#[tokio::test]
async fn a_press_that_waits_goes_on_after_a_restart() {
    let env = setup().await;
    env.state.work_files.set_place(place(&env, 20_000_000));
    let thread = env.state.db.create_thread(&env.a, "Weekly report", "chat", None, "user").await.unwrap().id;
    let folder = wrote(&env, &thread, 600_000);
    look(&env.state).await;
    let turn = env.state.turns.start_job([thread.clone()]);
    assert_eq!(clear(&env, &thread).await["result"], "waiting");
    env.state.db.park_turn(&cut_off(&env, &thread)).await.unwrap().unwrap();
    let after = restarted(&env);
    assert!(env.state.db.chat_goes_on(&thread).await.unwrap() && !env.state.db.chat_goes_on(&env.a).await.unwrap());
    work_files::go_on_after_restart(&after).await;
    look(&after).await;
    let waits = || {
        let list = after.work_files.list();
        assert!(list.len() == 1 && list[0].1.waiting && folder.exists(), "{list:?}");
    };
    waits();
    // Claimed to go on, and its job hasn't started: longer than the press looks away
    let claimed = env.state.db.take_due_parked(chrono::Utc::now()).await.unwrap();
    assert_eq!(claimed.len(), 1);
    tokio::time::sleep(Duration::from_millis(1500)).await;
    waits();
    env.state.db.set_parked_status(&claimed[0].id, "done").await.unwrap();
    wait_for("the folder to go", || std::future::ready(!folder.exists() && after.work_files.list().is_empty())).await;
    drop(turn);
}
