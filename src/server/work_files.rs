//! Clears the chats' temp folders ([`crate::drivers::work_files`]) some hours after each chat's
//! last turn. The same rule covers what a kwant that was killed left behind.
//!
//! A chat that never rests keeps its folder, so the person is told when one takes up a lot of space
//! or the disk is almost full ([`rows`]): a row in Needs you, with one button that clears it.
//!
//! - `GET /api/spaces/:id/work-files` → `{rows: [{chat, kind, kwant_id, name, case, size, free,
//!   state, failed}]}`: the space's open rows, the largest folder first. `kind` is `thread`, `main`
//!   or `channel`; `case` is `big` or `disk`; `state` is `open` or `waiting` (pressed, cleared after
//!   the chat's turn); `failed` is `left`, `drive` or null, for a clear that waited.
//! - `POST /api/spaces/:id/work-files/:chat/clear` → `{result, size, free}`: `cleared`, `empty`,
//!   `waiting`, or it failed: `left`, `drive`.
//!
//! Both are the person's only (`auth::person_only`). Event: `work_files` when a space's rows change.

use super::AppState;
use crate::db::spaces::SpaceId;
use crate::db::DbError;
use crate::drivers::events::RuntimeEvent;
use crate::drivers::work_files::{
    self,
    rows::{Done, Outcome, Place},
};
use axum::{
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::path::PathBuf;
use std::time::{Duration, SystemTime};
use tokio_util::sync::CancellationToken;

/// What a bot that presses the button is told.
pub const REFUSAL: &str = "only the person clears a chat's working files";

/// The first sweep waits until the turns a restart cut off run again.
const FIRST_SWEEP: Duration = Duration::from_secs(5 * 60);
const SWEEP_EVERY: Duration = Duration::from_secs(15 * 60);

/// How often a press that waits looks whether the chat's turn is over.
const TURN_OVER_EVERY: Duration = Duration::from_secs(1);

/// How long after it ended a hand-off's folder waits for a lead that still has work: the longest
/// usage limits reset weekly.
const HANDED_IN: chrono::Duration = chrono::Duration::days(7);

/// One sweep of `root` as of `now`. A chat with a turn that runs, waits in line or is about to
/// come, or with open work ([`crate::db::Database::chats_with_open_work`]), keeps its folder. When
/// that can't be read, nothing is removed.
pub async fn sweep(state: &AppState, root: PathBuf, now: SystemTime) -> usize {
    let open = match state.db.chats_with_open_work(chrono::Utc::now() - HANDED_IN).await {
        Ok(open) => open,
        Err(e) => {
            tracing::warn!(error = %e, "couldn't tell which chats still have work; their temp folders stay");
            return 0;
        }
    };
    let turns = state.turns.clone();
    let removed = tokio::task::spawn_blocking(move || work_files::sweep(&root, now, |chat| open.contains(chat) || turns.on_its_way(chat)))
        .await
        .unwrap_or(0);
    if removed > 0 {
        tracing::info!(removed, "cleared the temp folders of chats at rest");
    }
    removed
}

/// Runs [`sweep`] and [`look`] every [`SWEEP_EVERY`] until shutdown. The first look is at once: the
/// rows that were open before a restart come back with it, and the presses that waited go on.
pub fn spawn(state: AppState, shutdown: CancellationToken) {
    tokio::spawn(async move {
        go_on_after_restart(&state).await;
        look(&state, &shutdown).await;
        let mut wait = FIRST_SWEEP;
        loop {
            tokio::select! {
                _ = shutdown.cancelled() => return,
                _ = tokio::time::sleep(wait) => {}
            }
            sweep(&state, work_files::root(), SystemTime::now()).await;
            look(&state, &shutdown).await;
            wait = SWEEP_EVERY;
        }
    });
}

fn root_of(place: &Place) -> PathBuf {
    place.root.clone().unwrap_or_else(work_files::root)
}

/// The free space on the disk with the folders. When the system can't say, nothing calls it full.
fn free(place: &Place, root: &std::path::Path) -> u64 {
    place.free.or_else(|| crate::pocket::wall::free_bytes(root)).unwrap_or(u64::MAX)
}

/// Looks through every chat's folder and tells the spaces whose rows changed.
pub async fn look(state: &AppState, shutdown: &CancellationToken) {
    let (rows, stop) = (state.work_files.clone(), shutdown.clone());
    let changed = tokio::task::spawn_blocking(move || {
        let place = rows.place();
        let root = root_of(&place);
        rows.look(&root, &place.limits, || free(&place, &root), || stop.is_cancelled())
    })
    .await
    .unwrap_or_default();
    tell(state, changed).await;
}

/// The presses that waited for a turn when kwant stopped wait again, or clear now.
pub async fn go_on_after_restart(state: &AppState) {
    let rows = state.work_files.clone();
    let pressed = tokio::task::spawn_blocking(move || rows.pressed_before(&root_of(&rows.place()))).await.unwrap_or_default();
    for chat in pressed {
        clear_after_turn(state, chat);
    }
}

/// Sends `work_files` once to each space one of `chats` is in.
async fn tell(state: &AppState, chats: Vec<String>) {
    let mut spaces = BTreeSet::new();
    for chat in chats {
        if let Ok(Some(chat)) = chat_of(state, &chat).await {
            spaces.insert(chat.space);
        }
    }
    for space_id in spaces {
        let _ = state.event_sender.send(RuntimeEvent::WorkFiles { space_id });
    }
}

/// Whether a turn of `chat` that a restart cut off is about to go on. When that can't be read, it is.
async fn goes_on(state: &AppState, chat: &str) -> bool {
    state.work_files.just_started()
        && state.db.chat_goes_on(chat).await.unwrap_or_else(|e| {
            tracing::warn!(error = %e, "couldn't tell whether a chat's turn goes on after the restart; its working files wait");
            true
        })
}

/// Clears `chat`'s working files, or leaves that to [`clear_after_turn`]. Whether a turn runs is
/// asked in memory, never of its line in the database: on a full disk that line can't be deleted
/// when the turn ends, and the press would wait for good. `None` when it broke off.
async fn clear_now(state: &AppState, chat: &str) -> Option<Done> {
    let goes_on = goes_on(state, chat).await;
    let (rows, turns, id) = (state.work_files.clone(), state.turns.clone(), chat.to_string());
    let (done, changed) = tokio::task::spawn_blocking(move || {
        let place = rows.place();
        let root = root_of(&place);
        rows.press(&root, &place.limits, &id, || goes_on || turns.on_its_way(&id) || turns.runs_in(&id), || free(&place, &root))
    })
    .await
    .inspect_err(|e| tracing::error!(error = %e, "clearing a chat's working files broke off"))
    .ok()?;
    tell(state, changed).await;
    Some(done)
}

/// Clears `chat`'s working files once its turn is over. One at a time per chat.
fn clear_after_turn(state: &AppState, chat: String) {
    if !state.work_files.watch(&chat) {
        return;
    }
    let state = state.clone();
    tokio::spawn(async move {
        while !state.work_files.watch_over(&chat) {
            tokio::time::sleep(TURN_OVER_EVERY).await;
            if !state.turns.on_its_way(&chat) {
                clear_now(&state, &chat).await;
            }
        }
    });
}

/// A chat as its row names it.
struct Chat {
    space: String,
    kind: &'static str,
    kwant_id: Option<String>,
    name: Option<String>,
}

/// The chat `id` names, `None` when it was deleted. A bot's threads are deleted with it.
async fn chat_of(state: &AppState, id: &str) -> Result<Option<Chat>, DbError> {
    if let Some(c) = state.db.get_channel(id).await? {
        return Ok(Some(Chat { space: c.space_id, kind: "channel", kwant_id: None, name: Some(c.name) }));
    }
    if let Some(k) = state.db.get_kwant(id).await? {
        return Ok(Some(Chat { space: k.space_id, kind: "main", kwant_id: Some(k.id), name: None }));
    }
    let Some(t) = state.db.get_thread(id).await? else { return Ok(None) };
    let bot = state.db.get_kwant(&t.kwant_id).await?;
    Ok(bot.map(|k| Chat { space: k.space_id, kind: "thread", kwant_id: Some(k.id), name: Some(t.title) }))
}

/// Whether `path` is the button's.
pub fn is_clear(path: &str) -> bool {
    matches!(path.trim_end_matches('/').split('/').collect::<Vec<_>>().as_slice(), ["", "api", "spaces", _, "work-files", _, "clear"])
}

fn broke(e: DbError) -> Response {
    tracing::error!(error = %e, "couldn't read a chat with working files");
    StatusCode::INTERNAL_SERVER_ERROR.into_response()
}

async fn space_for(state: &AppState, headers: &HeaderMap, id: &str) -> Result<SpaceId, Response> {
    super::mcp_suggest::refuse_agent_tokens(state, headers, REFUSAL).await?;
    super::spaces::active_space(state, id).await
}

/// `GET /api/spaces/:id/work-files`
pub async fn list(State(state): State<AppState>, headers: HeaderMap, Path(id): Path<String>) -> Response {
    let space = match space_for(&state, &headers, &id).await {
        Ok(space) => space,
        Err(r) => return r,
    };
    let mut rows: Vec<Value> = Vec::new();
    for (id, row) in state.work_files.list() {
        let chat = match chat_of(&state, &id).await {
            Ok(chat) => chat.filter(|c| c.space == space.as_str()),
            Err(e) => return broke(e),
        };
        if let Some(chat) = chat {
            rows.push(json!({
                "chat": id,
                "kind": chat.kind,
                "kwant_id": chat.kwant_id,
                "name": chat.name,
                "case": row.case.as_str(),
                "size": row.size,
                "free": row.free,
                "state": if row.waiting { "waiting" } else { "open" },
                "failed": row.failed.map(|f| f.as_str()),
            }));
        }
    }
    Json(json!({ "rows": rows })).into_response()
}

/// `POST /api/spaces/:id/work-files/:chat/clear`
pub async fn clear(State(state): State<AppState>, headers: HeaderMap, Path((id, chat)): Path<(String, String)>) -> Response {
    let space = match space_for(&state, &headers, &id).await {
        Ok(space) => space,
        Err(r) => return r,
    };
    match chat_of(&state, &chat).await {
        Ok(Some(c)) if c.space == space.as_str() => {}
        Ok(_) => return (StatusCode::NOT_FOUND, Json(json!({ "error": "no such chat in this space" }))).into_response(),
        Err(e) => return broke(e),
    }
    // A task of its own: it goes on when the page is closed while a large folder is being deleted
    let task = tokio::spawn(async move {
        let done = clear_now(&state, &chat).await;
        if done.is_some_and(|d| d.outcome == Outcome::Waiting) {
            clear_after_turn(&state, chat);
        }
        done
    });
    match task.await.ok().flatten() {
        Some(done) => Json(json!({ "result": done.outcome.as_str(), "size": done.size, "free": done.free })).into_response(),
        None => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::broker::PermissionBroker;
    use crate::config::Config;
    use crate::db::parked::NewParkedTurn;
    use crate::db::Database;
    use crate::drivers::work_files::WorkFolder;
    use crate::router::LayaRouter;
    use crate::tools::ToolRunner;

    /// Everything that goes on by itself or when the person answers keeps its chat's folder, and
    /// what a waiting lead was handed keeps its own; what only lies there done or stuck doesn't.
    #[tokio::test]
    async fn only_a_chat_with_no_work_left_loses_its_folder() {
        let tmp = tempfile::tempdir().unwrap();
        let db = Database::init(tmp.path()).await.unwrap();
        let config = Config { data_dir: tmp.path().to_path_buf(), ..Config::default() };
        let state = AppState::new(config.clone(), db, ToolRunner::new(tmp.path().join("workspace")), PermissionBroker::new(), LayaRouter::new(config.laya_url.clone()));
        let now = chrono::Utc::now();
        let parked = |thread: &str| NewParkedTurn {
            kwant_id: "k".into(),
            channel_id: None,
            direct_kwant_id: None,
            thread_id: Some(thread.into()),
            delegation_id: None,
            depth: 0,
            prompt: "hi".into(),
            retry_at: now + chrono::Duration::hours(30),
            reason: "usage_limit",
        };
        state.db.park_turn(&parked("parked")).await.unwrap().unwrap();
        let done = state.db.park_turn(&parked("retried")).await.unwrap().unwrap();
        state.db.set_parked_status(&done.id, "done").await.unwrap();
        for stmt in [
            "INSERT INTO running_turns (turn_id, kwant_id, kwant_name, thread_id, started_at) VALUES ('t', 'k', 'K', 'cut-off', '2026-12-29 10:00:00')",
            "INSERT INTO running_turns (turn_id, kwant_id, kwant_name, started_at) VALUES ('u', 'direct', 'K', '2026-12-29 10:00:00')",
            "INSERT INTO questions (id, kwant_id, thread_id, question, choices, status, created_at) VALUES ('q', 'k', 'asked', '?', '[]', 'open', '2026-12-29 10:00:00')",
            "INSERT INTO questions (id, kwant_id, thread_id, question, choices, status, created_at) VALUES ('r', 'k', 'answered', '?', '[]', 'answered', '2026-12-29 10:00:00')",
            "INSERT INTO approvals (id, turn_id, kwant_id, tool_name, parameters, status, resume) VALUES ('a', 't', 'k', 'Bash', '{}', 'waiting', '{\"channel_id\":\"card\"}')",
            "INSERT INTO delegations (id, thread_id, lead_kwant_id, specialist_kwant_id, origin_thread_id, task, title, status, created_at) \
             VALUES ('d', 'hand-off', 'k', 's', 'lead', 'x', 'x', 'running', '2026-12-29 10:00:00')",
            "INSERT INTO delegations (id, thread_id, lead_kwant_id, specialist_kwant_id, origin_thread_id, task, title, status, created_at, ended_at) \
             VALUES ('f', 'for-parked', 'k', 's', 'parked', 'x', 'x', 'completed', '2026-01-01', strftime('%Y-%m-%dT%H:%M:%S+00:00', 'now', '-6 days'))",
            "INSERT INTO delegations (id, thread_id, lead_kwant_id, specialist_kwant_id, origin_thread_id, task, title, status, created_at, ended_at) \
             VALUES ('g', 'its-helper', 's', 'u', 'for-parked', 'x', 'x', 'completed', '2026-01-01', strftime('%Y-%m-%dT%H:%M:%S+00:00', 'now', '-6 days'))",
            "INSERT INTO delegations (id, thread_id, lead_kwant_id, specialist_kwant_id, origin_thread_id, task, title, status, created_at, ended_at) \
             VALUES ('h', 'long-ago', 'k', 's', 'parked', 'x', 'x', 'completed', '2026-01-01', strftime('%Y-%m-%dT%H:%M:%S+00:00', 'now', '-8 days'))",
            "INSERT INTO mcp_suggestions (id, space_id, kwant_id, channel_id, registry_name, registry_version, title, description, reason, plan, status, created_at) \
             VALUES ('s', 'default', 'k', 'app', 'x', '1', 'x', 'x', 'x', '{}', 'pending', '2026-01-01')",
            "INSERT INTO missions (id, space_id, title, status, lead_kwant_id, channel_id, budget_tokens, created_by, created_at, updated_at) \
             VALUES ('m', 'default', 'x', 'active', 'k', 'mission', 1, 'person', '2026-01-01', '2026-01-01')",
            "INSERT INTO tasks (id, space_id, mission_id, title, state, budget_tokens, source_kind, created_by, created_at, updated_at) \
             VALUES ('due', 'default', 'm', 'x', 'ready', 1, 'mission', 'person', '2026-01-01', '2026-01-01')",
            "INSERT INTO tasks (id, space_id, title, state, budget_tokens, source_kind, thread_id, created_by, created_at, updated_at) \
             VALUES ('checked', 'default', 'x', 'review', 1, 'chat', 'check-waits', 'person', '2026-01-01', '2026-01-01')",
            "INSERT INTO outcome_checks (id, task_id, kind, spec, status, requested_by, created_at) VALUES ('c', 'checked', 'http', '{}', 'waiting', 'person', '2026-01-01')",
            "INSERT INTO tasks (id, space_id, title, state, budget_tokens, source_kind, thread_id, created_by, created_at, updated_at) \
             VALUES ('again', 'default', 'x', 'failed', 1, 'chat', 'tries-again', 'person', '2026-01-01', '2026-01-01')",
            "INSERT INTO task_failures (id, task_id, attempt, source, class, summary, created_at) VALUES ('f', 'again', 1, 'turn', 'transient', 'x', '2026-01-01')",
            "INSERT INTO autofix_attempts (id, task_id, failure_id, strategy, idempotency_key, status, reason, created_at) \
             VALUES ('a', 'again', 'f', 'wait_and_retry', 'x', 'scheduled', 'x', '2026-01-01')",
            "INSERT INTO tasks (id, space_id, title, state, budget_tokens, source_kind, thread_id, created_by, created_at, updated_at) \
             VALUES ('lies', 'default', 'x', 'review', 1, 'chat', 'for-review', 'person', '2026-01-01', '2026-01-01')",
            "INSERT INTO tasks (id, space_id, title, state, budget_tokens, source_kind, thread_id, created_by, created_at, updated_at) \
             VALUES ('tried', 'default', 'x', 'review', 1, 'chat', 'tried-again', 'person', '2026-01-01', '2026-01-01')",
            "INSERT INTO task_failures (id, task_id, attempt, source, class, summary, created_at) VALUES ('i', 'tried', 1, 'turn', 'transient', 'x', '2026-01-01')",
            "INSERT INTO autofix_attempts (id, task_id, failure_id, strategy, idempotency_key, status, reason, created_at) \
             VALUES ('b', 'tried', 'i', 'wait_and_retry', 'y', 'running', 'x', '2026-01-01')",
            "INSERT INTO delegations (id, thread_id, lead_kwant_id, specialist_kwant_id, origin_thread_id, task, title, status, created_at) \
             VALUES ('e', 'handed-in', 'k', 's', 'lead-2', 'x', 'x', 'completed', '2026-12-29 10:00:00')",
        ] {
            sqlx::query(stmt).execute(state.db.pool_for_tests()).await.unwrap_or_else(|e| panic!("{stmt}: {e}"));
        }
        let in_line = state.turns.start_job(["in-line"]);
        let root = tmp.path().join("kwnt-work-1a2b3c4d");
        let busy = ["parked", "cut-off", "direct", "asked", "card", "hand-off", "lead", "for-parked", "its-helper", "app", "mission", "check-waits", "tries-again", "in-line"];
        let rest = ["retried", "answered", "handed-in", "lead-2", "long-ago", "for-review", "tried-again", "quiet"];
        let folder = |chat: &str| WorkFolder::take(&root, chat).unwrap().path().to_path_buf();
        let (busy, rest) = (busy.map(folder), rest.map(folder));
        let later = SystemTime::now() + Duration::from_secs(48 * 3600);
        assert_eq!(sweep(&state, root.clone(), later).await, rest.len());
        assert!(busy.iter().all(|f| f.is_dir()), "{busy:?}");
        assert!(rest.iter().all(|f| !f.exists()), "{rest:?}");
        drop(in_line);
        assert_eq!(sweep(&state, root.clone(), later).await, 1, "the job is over");
        // When the open work can't be read, everything stays
        sqlx::query("ALTER TABLE questions RENAME TO gone").execute(state.db.pool_for_tests()).await.unwrap();
        folder("quiet");
        assert_eq!(sweep(&state, root, later).await, 0);
    }
}
