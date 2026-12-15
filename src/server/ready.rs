//! kwant Cloud O2: `GET /api/ready`, whether this kwant really works, for hosted updates (W1),
//! the restore drill (C6) and any self-hoster's health check or uptime monitor. 200 only when all
//! four checks hold; otherwise 503 with the same body naming each failed check:
//!
//! - `db`: the database takes a write (one upsert of the single `ready_heartbeat` row);
//! - `scheduler`: the background loop finished a pass within
//!   [`STALE_AFTER`](super::scheduler_heartbeat::STALE_AFTER) (90 s, see there). A kwant started
//!   with `KWNT_SCHEDULER=off` ([`scheduler::off`](super::scheduler::off), a copy such as a
//!   restored snapshot) never starts that loop on purpose, so there it passes with `"off": true`
//!   instead ([`scheduler_check`]);
//! - `version`: equals `KWNT_EXPECT_VERSION` when that is set (a hosted rollout sets it); unset
//!   or empty, it passes and just reports the version;
//! - `vault`: the built-in password store opens with its key
//!   ([`PasswordVault::key_opens`](crate::sandbox::vault::PasswordVault::key_opens)).
//!
//! Public like `/api/health` (it says nothing but ok/fail, plain reasons and the version). The
//! database and vault results are reused for [`REUSE_FOR`], one at a time and in their own task,
//! so neither polling it nor hanging up on it can tie up the database; the scheduler and version
//! checks are atomics and an env read, done every time. `/api/health` is unchanged: always 200 and
//! `"status": "ok"`, since old monitors, the Mac app and Docker read it.

use super::AppState;
use axum::{
    extract::State,
    http::{header, HeaderValue, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use serde::Serialize;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// How long one database write and vault read answer for. Short enough that a rollout's check
/// every 30 s always sees a fresh one; long enough that a tight loop costs one write a second.
pub const REUSE_FOR: Duration = Duration::from_secs(1);

/// The env var a hosted rollout sets to the release it expects.
pub const EXPECT_VERSION_ENV: &str = "KWNT_EXPECT_VERSION";

/// One check's result. `reason` only when it failed; never an error's own text (that is logged).
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Check {
    pub ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

impl Check {
    fn of(r: Result<(), String>) -> Self {
        match r {
            Ok(()) => Self { ok: true, reason: None },
            Err(reason) => Self { ok: false, reason: Some(reason) },
        }
    }
}

/// The scheduler's result: a [`Check`], plus `"off": true` (only then) when this kwant was started
/// with `KWNT_SCHEDULER=off`, so it passes without a running scheduler and says why.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct SchedulerCheck {
    pub ok: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub off: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct VersionCheck {
    pub ok: bool,
    /// `KWNT_EXPECT_VERSION`, trimmed; null when unset or empty.
    pub expected: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Checks {
    pub db: Check,
    pub scheduler: SchedulerCheck,
    pub version: VersionCheck,
    pub vault: Check,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct ReadyResponse {
    pub ready: bool,
    pub version: &'static str,
    /// The names of the failed checks, in the order of `checks`; empty when ready.
    pub failed: Vec<&'static str>,
    pub checks: Checks,
}

/// The reused database and vault results ([`REUSE_FOR`]).
#[derive(Default)]
pub struct ReadyCache {
    last: Arc<tokio::sync::Mutex<Option<(Instant, Check, Check)>>>,
}

const VERSION: &str = env!("CARGO_PKG_VERSION");

fn version_check() -> VersionCheck {
    let expected = std::env::var(EXPECT_VERSION_ENV).ok().map(|v| v.trim().to_string()).filter(|v| !v.is_empty());
    match expected {
        Some(e) if e != VERSION => VersionCheck {
            ok: false,
            reason: Some(format!("this is kwnt {VERSION}, the rollout expects {e}")),
            expected: Some(e),
        },
        expected => VersionCheck { ok: true, expected, reason: None },
    }
}

/// The scheduler check at `now` (unix ms). `off` is [`scheduler::off`](super::scheduler::off),
/// passed in because that is read once per process and tests can't flip it. Off, the scheduler
/// is never started, so its heartbeat isn't read: the check passes and says it is off on purpose.
/// On, it is [`ready_at`](super::scheduler_heartbeat::Heartbeat::ready_at) unchanged.
pub fn scheduler_check(off: bool, heartbeat: &super::scheduler_heartbeat::Heartbeat, now: i64) -> SchedulerCheck {
    // RED PROOF: main's behaviour. `off` is ignored, so a copy started with KWNT_SCHEDULER=off
    // fails with "the scheduler is not running", as on main c0faff8bc.
    let _ = off;
    let Check { ok, reason } = Check::of(heartbeat.ready_at(now));
    SchedulerCheck { ok, off: false, reason }
}

async fn db_check(state: &AppState) -> Check {
    let at = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    Check::of(state.db.write_ready_heartbeat(&at).await.map_err(|e| {
        tracing::warn!(error = %e, "/api/ready: the database refused a write");
        "the database refused a write".to_string()
    }))
}

async fn vault_check(state: &AppState) -> Check {
    Check::of(state.credentials.key_opens().await.map_err(|e| {
        tracing::warn!(error = %e, "/api/ready: the password vault did not open");
        "saved passwords can't be opened with this kwant's vault key".to_string()
    }))
}

/// The database and vault results, reused for [`REUSE_FOR`]. Holding the lock across the checks
/// makes concurrent callers wait for one write instead of each making their own. The checks run in
/// their own task, which owns the lock: a caller that hangs up drops only its wait. Run inside the
/// request, its write would keep a pooled connection busy with the lock already free, so while
/// another write holds the database about ten such callers would use up the whole pool.
async fn db_and_vault(state: &AppState) -> (Check, Check) {
    let mut last = state.ready.last.clone().lock_owned().await;
    if let Some((at, db, vault)) = last.as_ref() {
        if at.elapsed() < REUSE_FOR {
            return (db.clone(), vault.clone());
        }
    }
    let state = state.clone();
    let checks = tokio::spawn(async move {
        let db = db_check(&state).await;
        let vault = vault_check(&state).await;
        *last = Some((Instant::now(), db.clone(), vault.clone()));
        (db, vault)
    });
    checks.await.unwrap_or_else(|e| {
        tracing::error!(error = %e, "/api/ready: the database and vault checks did not finish");
        let unfinished = Check::of(Err("the check did not finish".to_string()));
        (unfinished.clone(), unfinished)
    })
}

/// Every check, now.
pub async fn check(state: &AppState) -> ReadyResponse {
    let (db, vault) = db_and_vault(state).await;
    // Through `check()` so a stale scheduler is logged once, as for /api/health
    state.scheduler_heartbeat.check();
    let scheduler = scheduler_check(
        super::scheduler::off(),
        &state.scheduler_heartbeat,
        chrono::Utc::now().timestamp_millis(),
    );
    let version = version_check();
    let failed: Vec<&'static str> = [("db", db.ok), ("scheduler", scheduler.ok), ("version", version.ok), ("vault", vault.ok)]
        .into_iter()
        .filter(|(_, ok)| !ok)
        .map(|(name, _)| name)
        .collect();
    ReadyResponse { ready: failed.is_empty(), version: VERSION, failed, checks: Checks { db, scheduler, version, vault } }
}

pub async fn ready(State(state): State<AppState>) -> Response {
    let body = check(&state).await;
    let status = if body.ready { StatusCode::OK } else { StatusCode::SERVICE_UNAVAILABLE };
    let mut resp = (status, Json(body)).into_response();
    resp.headers_mut().insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    resp
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failed_check_carries_a_reason_and_a_passing_one_none() {
        let ok = serde_json::to_value(Check::of(Ok(()))).unwrap();
        assert_eq!(ok, serde_json::json!({ "ok": true }));
        let bad = serde_json::to_value(Check::of(Err("why".into()))).unwrap();
        assert_eq!(bad, serde_json::json!({ "ok": false, "reason": "why" }));
    }

    use super::super::scheduler_heartbeat::Heartbeat;

    /// `KWNT_SCHEDULER=off` never starts the scheduler: a copy started that way is not failed for
    /// it, and says it is off on purpose.
    #[test]
    fn scheduler_off_and_never_started_passes_and_says_off() {
        let never_started = Heartbeat::default();
        let check = scheduler_check(true, &never_started, 1_700_000_000_000);
        assert_eq!(check, SchedulerCheck { ok: true, off: true, reason: None });
        assert_eq!(serde_json::to_value(&check).unwrap(), serde_json::json!({ "ok": true, "off": true }));
    }

    /// Off, the heartbeat isn't read at all, so even a stale one left over can't fail it.
    #[test]
    fn scheduler_off_ignores_the_heartbeat() {
        let now = 1_700_000_000_000;
        let stale = Heartbeat::default();
        stale.set_for_tests(now - 600_000, now - 300_000, now - 300_000);
        assert_eq!(scheduler_check(true, &stale, now), SchedulerCheck { ok: true, off: true, reason: None });
    }

    /// On (the usual kwant), a scheduler that never started still fails with the same reason as
    /// before, and the JSON has no `off`.
    #[test]
    fn scheduler_on_and_never_started_still_fails() {
        let never_started = Heartbeat::default();
        let check = scheduler_check(false, &never_started, 1_700_000_000_000);
        assert_eq!(
            serde_json::to_value(&check).unwrap(),
            serde_json::json!({ "ok": false, "reason": "the scheduler is not running" })
        );
    }

    /// On and healthy: a plain pass, no `off`.
    #[test]
    fn scheduler_on_and_fresh_passes_without_off() {
        let now = 1_700_000_000_000;
        let fresh = Heartbeat::default();
        fresh.set_for_tests(now - 60_000, now - 1_000, now - 500);
        let check = scheduler_check(false, &fresh, now);
        assert_eq!(serde_json::to_value(&check).unwrap(), serde_json::json!({ "ok": true }));
    }
}
