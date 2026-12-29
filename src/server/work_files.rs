//! Clears the chats' temp folders ([`crate::drivers::work_files`]) some hours after each chat's
//! last turn. The same rule covers what a kwant that was killed left behind.

use super::AppState;
use crate::drivers::work_files;
use std::path::PathBuf;
use std::time::{Duration, SystemTime};

/// The first sweep waits until the turns a restart cut off run again.
const FIRST_SWEEP: Duration = Duration::from_secs(5 * 60);
const SWEEP_EVERY: Duration = Duration::from_secs(15 * 60);

/// One sweep of `root` as of `now`. A chat with a turn that runs, waits in line or is about to
/// come, or with open work ([`crate::db::Database::chats_with_open_work`]), keeps its folder. When
/// that can't be read, nothing is removed.
pub async fn sweep(state: &AppState, root: PathBuf, now: SystemTime) -> usize {
    let open = match state.db.chats_with_open_work().await {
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

/// Runs [`sweep`] every [`SWEEP_EVERY`] until shutdown.
pub fn spawn(state: AppState, shutdown: tokio_util::sync::CancellationToken) {
    tokio::spawn(async move {
        let mut wait = FIRST_SWEEP;
        loop {
            tokio::select! {
                _ = shutdown.cancelled() => return,
                _ = tokio::time::sleep(wait) => {}
            }
            sweep(&state, work_files::root(), SystemTime::now()).await;
            wait = SWEEP_EVERY;
        }
    });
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

    /// A parked turn, an open hand-off with the chat that waits for it, a turn a restart cut off, a
    /// question the person hasn't answered and a job in line each keep their chat's folder.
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
            "INSERT INTO delegations (id, thread_id, lead_kwant_id, specialist_kwant_id, origin_thread_id, task, title, status, created_at) \
             VALUES ('e', 'handed-in', 'k', 's', 'lead-2', 'x', 'x', 'completed', '2026-12-29 10:00:00')",
        ] {
            sqlx::query(stmt).execute(state.db.pool_for_tests()).await.unwrap_or_else(|e| panic!("{stmt}: {e}"));
        }
        let in_line = state.turns.start_job(["in-line"]);
        let root = tmp.path().join("kwnt-work-1a2b3c4d");
        let busy = ["parked", "cut-off", "direct", "asked", "card", "hand-off", "lead", "in-line"];
        let rest = ["retried", "answered", "handed-in", "lead-2", "quiet"];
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
