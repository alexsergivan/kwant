//! Archived channels through the API (archived-channel-quiet): the one guard everything that
//! starts or posts in a channel asks, what an archive stops, and
//! `POST /api/channels/:id/restore`. The data side is [`crate::db::channel_archive`]: its message
//! insert refuses an archived channel whoever writes, so the checks here are about not starting
//! work (and saying why) rather than about the post itself.

use super::{waiting, AppState};
use crate::db::channel_archive::{CHANNEL_ARCHIVED, SPACE_ARCHIVED};
use crate::db::DbError;
use axum::{
    extract::{Path, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    Json,
};
use chrono::Utc;
use serde_json::json;

/// Whether `channel` is archived. No channel (a direct chat, a thread) never is; a database error
/// counts as archived, so nothing starts on a guess.
pub async fn is_archived(state: &AppState, channel: Option<&str>) -> bool {
    match channel {
        Some(c) => state.db.channel_archived(c).await.unwrap_or(true),
        None => false,
    }
}

/// Whether `channel` is archived, or `None` when the read failed. For a caller whose "archived"
/// branch ends or drops something (closes Needs-you items, cancels a hand-off, drops a result or a
/// parked turn): on a failed read it does neither and leaves the refusal to the guards further on
/// (the turn's [`is_archived`] gate and the message insert itself).
pub async fn read_archived(state: &AppState, channel: Option<&str>) -> Option<bool> {
    match channel {
        Some(c) => match state.db.channel_archived(c).await {
            Ok(a) => Some(a),
            Err(e) => {
                tracing::warn!(error = %e, channel = %c, "could not read whether a channel is archived");
                None
            }
        },
        None => Some(false),
    }
}

/// 409 `channel_archived` when `channel` is archived: nothing is posted or started there until
/// the person restores it.
#[allow(clippy::result_large_err)]
pub async fn ensure_open(state: &AppState, channel: Option<&str>) -> Result<(), Response> {
    let Some(c) = channel else { return Ok(()) };
    match state.db.channel_archived(c).await {
        Ok(false) => Ok(()),
        Ok(true) => Err(conflict(CHANNEL_ARCHIVED)),
        Err(_) => Err(StatusCode::INTERNAL_SERVER_ERROR.into_response()),
    }
}

/// The 409 itself.
pub fn conflict(why: &str) -> Response {
    (StatusCode::CONFLICT, Json(json!({ "error": why, "code": "channel_archived" }))).into_response()
}

/// Ends what is still going on in archived channels: running turns stop, hand-offs that would
/// report there are cancelled, parked turns are dropped, and whatever waits on the person there
/// leaves Needs you, with its failed routine runs and hand-offs. Runs after anything that archives a channel and once at startup (chats
/// archived by the migration, or by a kwant that stopped before it got here). Doing it again
/// changes nothing.
pub async fn settle(state: &AppState) {
    for id in state.db.archived_channel_ids().await.unwrap_or_default() {
        // Before the turns stop: a stopped turn closes the question it waits on too, without a reason
        let asked = super::questions::cancel_in_channel(state, &id).await;
        state.turns.cancel(Some(&id));
        for d in state.db.open_delegations_from(&id).await.unwrap_or_default() {
            Box::pin(super::delegation::cancel(state, &d)).await;
        }
        super::questions::stop_waiting(state, &asked);
        super::human_steps::cancel_in_channel(state, &id).await;
        super::mcp_runtime::close_cards_in_channel(state, &id).await;
        match state.db.close_channel_waits(&id).await {
            Ok(rows) => waiting::closed(state, &rows, waiting::REASON_CHANNEL_ARCHIVED),
            Err(e) => tracing::warn!(error = %e, channel = %id, "could not close what waited in an archived channel"),
        }
        match state.db.close_failed_in_channel(&id).await {
            Ok(items) => {
                for (kind, item, bot) in items {
                    let place = (Some(id.as_str()), None, None);
                    waiting::closed_failed(state, &bot, place, &[(kind, item)], waiting::REASON_CHANNEL_ARCHIVED);
                }
            }
            Err(e) => tracing::warn!(error = %e, channel = %id, "could not close failed work of an archived channel"),
        }
    }
    state.scheduler_wake.notify_one();
}

/// `POST /api/channels/:id/restore` (the person only): the channel takes messages again, under its
/// plain name, and the routines its archive paused are on again from their next time. Answers with
/// the channel; one that isn't archived comes back as it is.
pub async fn restore(State(state): State<AppState>, Path(id): Path<String>) -> Response {
    match state.db.restore_channel(&id, Utc::now()).await {
        Ok(Some(c)) => {
            state.scheduler_wake.notify_one();
            Json(c).into_response()
        }
        Ok(None) => StatusCode::NOT_FOUND.into_response(),
        // The space guard normally refuses first (its space is archived); this covers a space
        // archived between the guard and here, with the same answer.
        Err(DbError::Conflict(m)) if m == SPACE_ARCHIVED => super::spaces::archived(),
        Err(DbError::Conflict(m)) => (StatusCode::CONFLICT, Json(json!({ "error": m, "code": "name_taken" }))).into_response(),
        Err(e) => {
            tracing::warn!(error = %e, channel = %id, "could not restore a channel");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}
