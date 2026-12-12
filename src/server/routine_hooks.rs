//! cb2a routines-on-webhook: another app starts a routine with `POST /api/hooks/routines/:id`.
//!
//! Each routine can hold one webhook secret (`kwh_` and 32 random bytes in base62). Only its
//! SHA-256 is stored; the secret is shown to the person once, when they turn the webhook on or
//! rotate it (`POST /api/routines/:id/webhook`, person only), and `DELETE` turns it off.
//!
//! The call carries the secret in `X-Kwant-Secret` (or `Authorization: Bearer`), compared in
//! constant time. A wrong or missing secret, an unknown routine, one without a webhook, a switched
//! off one and one in an archived space all get the same 401 and record nothing but a
//! rate-limited log line without the secret. Only then is the body read: up to 64 KB (413 past
//! that) of UTF-8 text (415 otherwise), any content type. An accepted call goes through
//! [`scheduler::start_run_with_event`] with trigger `webhook`, so the spending stop, the bot's
//! monthly budget and one run at a time per routine hold as for every other start: a call while
//! the routine runs is recorded as skipped (200 `{"skipped": why}`), never queued. The body
//! reaches the run's turn fenced as outside data that authorizes nothing.

use super::scheduler;
use super::AppState;
use axum::{
    body::{to_bytes, Body},
    extract::{Path, State},
    http::{header, HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use serde_json::json;
use std::sync::atomic::{AtomicI64, AtomicU64, Ordering};

/// The path another app calls; `:id` is the routine's id.
pub const PATH_PREFIX: &str = "/api/hooks/routines/";
/// The header the secret goes in (`Authorization: Bearer <secret>` works too).
pub const SECRET_HEADER: &str = "x-kwant-secret";
/// Every webhook secret starts with this, so it is easy to spot and to mask.
pub const SECRET_PREFIX: &str = "kwh_";
/// Largest body a call may send.
pub const MAX_BODY_BYTES: usize = 64 * 1024;
/// At most one "refused" log line per this many seconds, however many calls are refused.
const REFUSED_LOG_EVERY_SECS: i64 = 60;

/// `kwh_` and 32 random bytes in base62.
fn new_secret() -> Option<String> {
    use ring::rand::{SecureRandom, SystemRandom};
    let mut bytes = [0u8; 32];
    SystemRandom::new().fill(&mut bytes).ok()?;
    Some(format!("{SECRET_PREFIX}{}", super::agents_connect::base62(&bytes)))
}

/// The secret a call carries: `X-Kwant-Secret`, else a bearer. `None` when neither is set.
fn presented(headers: &HeaderMap) -> Option<&str> {
    let own = headers.get(SECRET_HEADER).and_then(|v| v.to_str().ok()).map(str::trim).filter(|s| !s.is_empty());
    own.or_else(|| {
        let value = headers.get(header::AUTHORIZATION)?.to_str().ok()?;
        let (scheme, token) = value.trim().split_once(' ')?;
        scheme.eq_ignore_ascii_case("bearer").then(|| token.trim()).filter(|t| !t.is_empty())
    })
}

/// The one answer every refused call gets, so a caller can't tell which routines exist.
fn refused() -> Response {
    static LAST: AtomicI64 = AtomicI64::new(0);
    static SINCE: AtomicU64 = AtomicU64::new(0);
    let n = SINCE.fetch_add(1, Ordering::Relaxed) + 1;
    let now = chrono::Utc::now().timestamp();
    let last = LAST.load(Ordering::Relaxed);
    if now - last >= REFUSED_LOG_EVERY_SECS && LAST.compare_exchange(last, now, Ordering::Relaxed, Ordering::Relaxed).is_ok() {
        SINCE.store(0, Ordering::Relaxed);
        tracing::warn!(refused = n, "refused routine webhook calls (wrong or missing secret, or no such routine that may start)");
    }
    (StatusCode::UNAUTHORIZED, Json(json!({ "error": "unauthorized" }))).into_response()
}

fn error(status: StatusCode, message: &str) -> Response {
    (status, Json(json!({ "error": message }))).into_response()
}

/// webhook-errors-say-why: what the person's own routine calls answer for an unknown routine.
const NO_ROUTINE: &str = "No routine with this id";

/// Why a database write failed, as the end of a sentence: plain words, never SQL, paths or table
/// names. The full error goes to the log.
fn db_reason(e: &crate::db::DbError) -> &'static str {
    use crate::db::bot_actions::SqliteCause;
    reason_for_code(e.sqlite_code())
}

/// See [`db_reason`].
fn reason_for_code(code: Option<i32>) -> &'static str {
    // The primary result code is the low byte of the extended one
    match code.map(|c| c & 0xff) {
        Some(5 | 6) => "kwant is busy saving something else, try again in a moment",
        Some(13) => "the disk is full, free some space and try again",
        Some(8 | 10 | 14) => "kwant can't write to its database file, check the disk and its permissions",
        Some(11 | 26) => "kwant's database file looks damaged, back up kwnt.db before trying again",
        _ => "kwant couldn't save it, the details are in kwant's log",
    }
}

/// `POST /api/hooks/routines/:id`: starts the routine with the call's body as its event (202
/// `{"run_id", "status"}`), or records the call as skipped (200 `{"skipped": why}`). Exempt from
/// the API token: the routine's own secret is the check.
pub async fn call(State(state): State<AppState>, Path(id): Path<String>, headers: HeaderMap, body: Body) -> Response {
    let given = presented(&headers).map(super::agents_connect::token_sha256);
    let hook = state.db.routine_hook(&id).await.ok().flatten();
    // Compared even when there is nothing to compare with, so a miss costs the same
    let stored = hook.as_ref().and_then(|h| h.secret_sha256.clone());
    let same = super::auth::constant_time_eq(
        given.as_deref().unwrap_or("-").as_bytes(),
        stored.as_deref().unwrap_or("").as_bytes(),
    );
    let may_start = hook.as_ref().is_some_and(|h| h.enabled && !h.space_archived);
    if !(same && given.is_some() && stored.is_some() && may_start) {
        return refused();
    }
    let bytes = match to_bytes(body, MAX_BODY_BYTES).await {
        Ok(b) => b,
        Err(_) => return error(StatusCode::PAYLOAD_TOO_LARGE, "the body is over 64 KB"),
    };
    let Ok(text) = String::from_utf8(bytes.to_vec()) else {
        return error(StatusCode::UNSUPPORTED_MEDIA_TYPE, "the body must be UTF-8 text");
    };
    let routine = match state.db.get_routine(&id).await {
        Ok(Some(r)) => r,
        Ok(None) => return refused(),
        Err(e) => {
            tracing::warn!(routine_id = %id, error = %e, "could not read the routine for a webhook call");
            return error(StatusCode::INTERNAL_SERVER_ERROR, "kwant couldn't read the routine, try again");
        }
    };
    let (space, kwant_id) = (routine.space_id.clone(), routine.kwant_id.clone());
    match scheduler::start_run_with_event(&state, routine, scheduler::WEBHOOK, None, Some(text)).await {
        Some(run) if run.status == "skipped" => {
            (StatusCode::OK, Json(json!({ "skipped": run.error.unwrap_or_else(|| "skipped".into()), "run_id": run.id }))).into_response()
        }
        Some(run) => (StatusCode::ACCEPTED, Json(json!({ "run_id": run.id, "status": run.status }))).into_response(),
        // Held at the bot's monthly budget with a held run already recorded: nothing new is written
        None => match super::bot_budget::held(&state, &kwant_id).await {
            Some(why) => (StatusCode::OK, Json(json!({ "skipped": why }))).into_response(),
            None => {
                tracing::warn!(routine_id = %id, space = %space, "could not record a webhook run");
                error(StatusCode::INTERNAL_SERVER_ERROR, "kwant couldn't start the routine because it couldn't record the run, try again")
            }
        },
    }
}

/// `POST /api/routines/:id/webhook` (person only): a new secret for the routine, replacing any
/// old one. The only time the secret is shown: `{"path", "header", "secret"}`. A failure answers
/// `{"error"}` in plain words and changes nothing: the old secret, if any, keeps working, so a
/// retry is safe (one UPDATE, which SQLite applies whole or not at all).
pub async fn set(State(state): State<AppState>, Path(id): Path<String>) -> Response {
    // Whether there is an old secret only shapes the words; the UPDATE below is the real check
    let had_secret = match state.db.routine_hook(&id).await {
        Ok(None) => return error(StatusCode::NOT_FOUND, NO_ROUTINE),
        Ok(Some(h)) => h.secret_sha256.is_some(),
        Err(_) => false,
    };
    let Some(secret) = new_secret() else {
        tracing::warn!(routine_id = %id, "could not make a routine webhook secret (no random bytes)");
        return error(StatusCode::INTERNAL_SERVER_ERROR, "kwant couldn't make a secret, try again");
    };
    match state.db.set_routine_webhook(&id, Some(&super::agents_connect::token_sha256(&secret))).await {
        Ok(true) => Json(json!({
            "path": format!("{PATH_PREFIX}{id}"),
            "header": "X-Kwant-Secret",
            "secret": secret,
        }))
        .into_response(),
        Ok(false) => error(StatusCode::NOT_FOUND, NO_ROUTINE),
        Err(e) => {
            // The database error never holds the secret: only its SHA-256 is bound
            tracing::warn!(routine_id = %id, error = %e, "the routine's webhook secret wasn't saved");
            let why = db_reason(&e);
            let message = if had_secret {
                format!("The new secret wasn't saved, the old one still works: {why}")
            } else {
                format!("The webhook wasn't turned on: {why}")
            };
            error(StatusCode::INTERNAL_SERVER_ERROR, &message)
        }
    }
}

/// `DELETE /api/routines/:id/webhook` (person only): turns the webhook off; its secret stops
/// working at once. The routine and its schedule stay.
pub async fn remove(State(state): State<AppState>, Path(id): Path<String>) -> Response {
    match state.db.set_routine_webhook(&id, None).await {
        Ok(true) => StatusCode::NO_CONTENT.into_response(),
        Ok(false) => error(StatusCode::NOT_FOUND, NO_ROUTINE),
        Err(e) => {
            tracing::warn!(routine_id = %id, error = %e, "the routine's webhook wasn't turned off");
            error(StatusCode::INTERNAL_SERVER_ERROR, &format!("The webhook is still on: {}", db_reason(&e)))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::HeaderValue;

    #[test]
    fn a_failed_write_says_why_in_plain_words() {
        let cases = [
            (Some(5), "busy"),
            (Some(517), "busy"),
            (Some(13), "disk is full"),
            (Some(8), "can't write"),
            (Some(1546), "can't write"),
            (Some(11), "damaged"),
            (Some(26), "damaged"),
            (Some(19), "details are in kwant's log"),
            (None, "details are in kwant's log"),
        ];
        for (code, want) in cases {
            let why = reason_for_code(code);
            assert!(why.contains(want), "{code:?}: {why}");
            assert!(!why.to_lowercase().contains("sql") && !why.ends_with('.'), "{code:?}: {why}");
        }
    }

    #[test]
    fn a_secret_is_long_random_and_marked() {
        let (a, b) = (new_secret().unwrap(), new_secret().unwrap());
        assert!(a.starts_with(SECRET_PREFIX) && a.len() == SECRET_PREFIX.len() + 43, "{a}");
        assert_ne!(a, b);
    }

    #[test]
    fn the_secret_comes_from_its_header_or_a_bearer() {
        let mut h = HeaderMap::new();
        assert_eq!(presented(&h), None);
        h.insert(header::AUTHORIZATION, HeaderValue::from_static("Bearer kwh_b"));
        assert_eq!(presented(&h), Some("kwh_b"));
        h.insert(SECRET_HEADER, HeaderValue::from_static(" kwh_a "));
        assert_eq!(presented(&h), Some("kwh_a"), "its own header wins");
        h.insert(SECRET_HEADER, HeaderValue::from_static(""));
        assert_eq!(presented(&h), Some("kwh_b"), "an empty header is no secret");
        h.insert(header::AUTHORIZATION, HeaderValue::from_static("Basic kwh_b"));
        assert_eq!(presented(&h), None);
    }
}
