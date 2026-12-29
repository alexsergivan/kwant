//! a-big-temp-folder-says-so: `GET /api/spaces/:id/work-files` names the chats whose bots' working
//! files take up a lot of space, and `POST …/:chat/clear` clears one: at once, or after the chat's
//! turn, also when kwant restarts in between. Only the person can. What counts as a lot, and what a
//! drive in the folder does, is tested with the rule itself (`drivers::work_files::rows`).

use crate::common::*;
use axum::http::StatusCode;
use kwnt::db::parked::NewParkedTurn;
use kwnt::db::spaces::{NewSpace, SpaceId};
use kwnt::drivers::events::RuntimeEvent;
use kwnt::drivers::work_files::{
    rows::{Limits, Place, Rows},
    WorkFolder,
};
use kwnt::server::{turns::TurnRegistry, work_files, AppState};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::Arc;
use tokio::sync::broadcast::Receiver;
use tokio_util::sync::CancellationToken;

const LIST: &str = "/api/spaces/default/work-files";
/// The real limits, ten thousand times smaller.
const SMALL: Limits = Limits { big: 500_000, low: 500_000, helps: 100_000, enough: 1_000_000 };

fn place(env: &Env, free: u64) -> Place {
    Place { root: Some(env.tmp.path().join("kwnt-work-1a2b3c4d")), limits: SMALL, free: Some(free) }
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

async fn rows(env: &Env, uri: &str) -> Vec<Value> {
    let (s, v) = call(&env.app, "GET", uri, None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    v["rows"].as_array().unwrap().clone()
}

async fn clear(env: &Env, chat: &str) -> Value {
    let (s, v) = call(&env.app, "POST", &format!("{LIST}/{chat}/clear"), None).await;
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
    assert_eq!(told(&mut events), ["default"], "once for the space");
    let list = rows(&env, LIST).await;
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
    assert_eq!(told(&mut events), ["default"]);
    assert!(rows(&env, LIST).await.iter().all(|r| r["case"] == "disk" && r["free"] == 0));
    // A bot's chats go with it
    let (s, v) = call(&env.app, "DELETE", &format!("/api/kwants/{}", env.a), None).await;
    assert!(s.is_success(), "{v}");
    assert_eq!(told(&mut events), ["default"]);
    let left: Vec<Value> = rows(&env, LIST).await.iter().map(|r| r["kind"].clone()).collect();
    assert_eq!(left, ["channel", "main"]);
}

#[tokio::test]
async fn a_chat_is_cleared_from_its_own_space_only() {
    let env = setup().await;
    env.state.work_files.set_place(place(&env, 20_000_000));
    let lab = other_space(&env).await;
    let folder = wrote(&env, &env.a, 600_000);
    look(&env.state).await;
    let theirs = format!("/api/spaces/{}/work-files", lab.as_str());
    assert!(rows(&env, &theirs).await.is_empty());
    for uri in [format!("{theirs}/{}/clear", env.a), format!("{LIST}/no-such-chat/clear"), format!("/api/spaces/nowhere/work-files/{}/clear", env.a)] {
        let (s, v) = call(&env.app, "POST", &uri, None).await;
        assert_eq!(s, StatusCode::NOT_FOUND, "{uri}: {v}");
    }
    assert!(folder.exists());
    let size = rows(&env, LIST).await[0]["size"].clone();
    let mut events = env.state.event_sender.subscribe();
    assert_eq!(clear(&env, &env.a).await, json!({"result": "cleared", "size": size, "free": 20_000_000}));
    assert!(!folder.exists() && rows(&env, LIST).await.is_empty());
    assert_eq!(told(&mut events), ["default"]);
    assert_eq!(clear(&env, &env.a).await, json!({"result": "empty", "size": 0, "free": 20_000_000}));
}

#[tokio::test]
async fn a_bot_neither_clears_nor_reads_them() {
    let env = setup().await;
    env.state.work_files.set_place(place(&env, 0));
    let folder = wrote(&env, &env.a, 600_000);
    look(&env.state).await;
    let bot = [("authorization", "Bearer turn-token-of-a-bot")];
    let uri = format!("{LIST}/{}/clear", env.a);
    let (s, v) = call_with(&env.app, "POST", &uri, None, &bot).await;
    assert_eq!((s, v["error"].as_str()), (StatusCode::FORBIDDEN, Some("only the person clears a chat's working files")));
    assert_eq!(call_with(&env.app, "GET", LIST, None, &bot).await.0, StatusCode::FORBIDDEN);
    for (method, uri) in [("POST", uri.as_str()), ("GET", LIST)] {
        assert_eq!(call_remote(&env.app, method, uri).await, StatusCode::UNAUTHORIZED, "{method}, another machine without the token");
    }
    assert!(folder.join("render.png").exists());
    let list = rows(&env, LIST).await;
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
        assert_eq!(rows(&env, LIST).await[0]["state"], "waiting", "still there after a reload");
    }
    assert_eq!(told(&mut events), ["default"], "the second press changed nothing");
    assert!(folder.join("render.png").exists());
    drop(turn);
    wait_for("the folder to go", || async { !folder.exists() && rows(&env, LIST).await.is_empty() }).await;
    wait_for("the space to hear it", || std::future::ready(told(&mut events) == ["default"])).await;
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
    let parked = NewParkedTurn {
        kwant_id: env.a.clone(),
        channel_id: None,
        direct_kwant_id: None,
        thread_id: Some(thread.clone()),
        delegation_id: None,
        depth: 0,
        prompt: "go on".into(),
        retry_at: chrono::Utc::now(),
        reason: "restart",
    };
    let parked = env.state.db.park_turn(&parked).await.unwrap().unwrap();
    // The new process: nothing in memory, the same folders and database
    let after = AppState { work_files: Arc::new(Rows::default()), turns: TurnRegistry::default(), ..env.state.clone() };
    after.work_files.set_place(place(&env, 20_000_000));
    assert!(env.state.db.chat_has_turn(&thread).await.unwrap() && !env.state.db.chat_has_turn(&env.a).await.unwrap());
    work_files::go_on_after_restart(&after).await;
    look(&after).await;
    let list = after.work_files.list();
    assert!(list.len() == 1 && list[0].1.waiting && folder.exists(), "{list:?}");
    env.state.db.set_parked_status(&parked.id, "done").await.unwrap();
    wait_for("the folder to go", || std::future::ready(!folder.exists() && after.work_files.list().is_empty())).await;
    drop(turn);
}
