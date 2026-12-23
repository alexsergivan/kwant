//! The prepare loop (spec §3.4): once a minute, every Moment whose time has come is prepared, so
//! its card is on Today before the person needs it. It has its own task next to the nudges
//! ([`super::nudge`]): a model that takes minutes never holds up a nudge.
//!
//! - Nothing runs while no space has Life on, and a space that switched it off is left alone at
//!   the next step.
//! - Preparing only reads and writes the card. Nothing is sent, booked, shared or made public:
//!   that is [`super::runner::after_yes`], and only the person's yes starts it.
//! - One pass per Moment (the runner's lease), at most two model calls at a time on the whole
//!   server (the runner's gate and the reader's), and the reader's 10 background reads a day.
//! - A pass that was cut off goes on at the next tick, where the saved steps end. A failed model
//!   step is tried again at its saved time, not before.
//! - A card that was ready before the forecast reached its day gets its weather line when it does,
//!   and nothing else on it changes ([`fill_weather`]).

use crate::db::life::LifeMoment;
use crate::db::spaces::SpaceId;
use crate::db::{Database, DbError};
use crate::life::deps::Deps;
use crate::life::moments::State;
use crate::life::runner::{fill_weather, lead_reached, model_retry_at, prepare_due, weather_waits, Prepared};
use crate::life::today;
use chrono::{DateTime, Duration, Utc};
use tokio_util::sync::CancellationToken;

/// How often the loop looks for what is due.
const TICK: std::time::Duration = std::time::Duration::from_secs(60);
/// Moments prepared side by side, so one slow answer doesn't keep the others waiting. Their model
/// calls still go two at a time.
const AT_ONCE: usize = 4;

/// Who hears that a card became ready.
pub trait CardReady: Send + Sync {
    fn ready(&self, space: &SpaceId, id: &str);
    /// A prepared card's weather line changed; the card stays in `state`.
    fn filled(&self, space: &SpaceId, id: &str, _state: State) {
        self.ready(space, id);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Todo {
    Prepare,
    /// Only the weather line of a card that is prepared.
    Weather,
}

/// What the loop has to do for this Moment now, if anything.
async fn is_due(db: &Database, space: &SpaceId, m: &LifeMoment, now: DateTime<Utc>) -> Result<Option<Todo>, DbError> {
    if today::over(m, now) {
        return Ok(None);
    }
    let prepare = match m.state() {
        Some(State::Noticed) => lead_reached(m, now),
        Some(State::Preparing) => true,
        Some(State::Ready) => model_retry_at(db, space, m).await?.is_some_and(|at| at <= now),
        _ => false,
    };
    if prepare {
        return Ok(Some(Todo::Prepare));
    }
    Ok(weather_waits(db, space, m, now).await?.map(|_| Todo::Weather))
}

async fn due_in(db: &Database, space: &SpaceId, now: DateTime<Utc>) -> Result<Vec<(LifeMoment, Todo)>, DbError> {
    let mut due = vec![];
    for m in db.life_live_moments(space, now - Duration::days(1)).await? {
        if let Some(todo) = is_due(db, space, &m, now).await? {
            due.push((m, todo));
        }
    }
    Ok(due)
}

#[allow(clippy::too_many_arguments)]
async fn one(
    db: &Database,
    deps: &Deps,
    out: &dyn CardReady,
    places: &tokio::sync::Semaphore,
    space: SpaceId,
    id: String,
    todo: Todo,
    now: DateTime<Utc>,
) -> Option<(String, Prepared)> {
    let asked = std::time::Instant::now();
    let _place = places.acquire().await.ok()?;
    // It may have waited minutes for its place: a lookup must not look as if it came from the future
    let now = now + Duration::from_std(asked.elapsed()).unwrap_or_else(|_| Duration::zero());
    if todo == Todo::Weather {
        match fill_weather(db, deps, &space, &id, now).await {
            Ok(Some(state)) => out.filled(&space, &id, state),
            Ok(None) => {}
            Err(e) => tracing::warn!(error = %e, "kwant Life: a card's weather could not be filled in"),
        }
        return None;
    }
    match prepare_due(db, deps, &space, &id, now).await {
        Ok(did) => {
            if matches!(did, Prepared::Ready { .. }) {
                out.ready(&space, &id);
            }
            Some((id, did))
        }
        Err(e) => {
            // The next tick goes on from the saved steps
            tracing::warn!(error = %e, "kwant Life: a card could not be prepared");
            None
        }
    }
}

/// One look at every space with Life on: prepares what is due, the soonest first, and says what
/// came of each. Weather lines that are due are filled in along the way. A space or a Moment that
/// fails doesn't stop the others.
pub async fn pass(db: &Database, deps: &Deps, out: &dyn CardReady, now: DateTime<Utc>) -> Result<Vec<(String, Prepared)>, DbError> {
    if !db.any_life_on() {
        return Ok(vec![]);
    }
    let mut due = vec![];
    for space in db.life_spaces_on().await? {
        match due_in(db, &space, now).await {
            Ok(moments) => due.extend(moments.into_iter().map(|(m, todo)| (m.starts_at, space.clone(), m.id, todo))),
            Err(e) => tracing::warn!(error = %e, "kwant Life: a space's cards could not be read"),
        }
    }
    due.sort_by_key(|(starts_at, _, _, _)| *starts_at);
    let places = tokio::sync::Semaphore::new(AT_ONCE);
    let mut passes = vec![];
    for (_, space, id, todo) in due {
        passes.push(one(db, deps, out, &places, space, id, todo, now));
    }
    Ok(futures::future::join_all(passes).await.into_iter().flatten().collect())
}

/// The server's own [`CardReady`]: Today's event, so an open Today shows the card at once.
pub struct Today(pub crate::server::AppState);

impl CardReady for Today {
    fn ready(&self, space: &SpaceId, id: &str) {
        crate::server::life::today_routes::changed(&self.0, space, id, "ready");
    }

    fn filled(&self, space: &SpaceId, id: &str, state: State) {
        crate::server::life::today_routes::changed(&self.0, space, id, state.as_str());
    }
}

/// The prepare loop: a look a minute until shutdown. A pass that takes longer than a minute is
/// finished before the next look.
pub fn spawn(state: crate::server::AppState, shutdown: CancellationToken) {
    tokio::spawn(async move {
        let deps = crate::server::life_runner_routes::deps(&state);
        let out = Today(state.clone());
        loop {
            tokio::select! {
                _ = shutdown.cancelled() => return,
                _ = tokio::time::sleep(TICK) => {}
            }
            if !state.db.any_life_on() {
                continue;
            }
            // Cut off by a shutdown, a pass leaves its finished steps saved
            let done = tokio::select! {
                _ = shutdown.cancelled() => return,
                done = pass(&state.db, &deps, &out, crate::clock::now()) => done,
            };
            if let Err(e) = done {
                tracing::warn!(error = %e, "kwant Life: the prepare pass could not run");
            }
        }
    });
}
