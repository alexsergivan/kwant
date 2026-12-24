//! cut-off-turn-stops-its-program: a turn that is dropped before its end really ends.
//!
//! Some of kwant's own jobs (Fix it, the idea jar, memory tidy…) give a bot a time limit with
//! `tokio::time::timeout` around `routes::turn_once`. A limit that passes drops the turn, and
//! nothing after the point it was at runs. The bot's program has a task of its own, so it went on:
//! it used the person's AI account and could change files, with its token still good, its plan lock
//! still held and its use counted nowhere.
//!
//! [`CutShort`] is held by every turn while it runs. The turn's own end goes through
//! [`CutShort::clean_up`] and [`CutShort::book`], each once; whatever a dropped turn didn't get to,
//! its `Drop` does.

use super::{mcp_runtime, plan_lock, spend_stop, AppState};
use std::time::Duration;
use tokio::task::AbortHandle;

/// How long the clean-up of a dropped turn waits for its program to be gone.
const STOP_WAIT: Duration = Duration::from_secs(5);

/// What a turn used: fresh tokens, dollars where known, and whether its engine reported them (as
/// [`spend_stop::book_turn`] takes them).
type Used = (u64, Option<f64>, bool);

/// Ends the turn it is held by when that turn is dropped.
///
/// Declare it before the turn has a plan lock, a token or a program: what is there when it is
/// dropped is found by the turn's id. It must be dropped before `turn_once` forgets the turn's
/// usage (`TurnEndedGuard`).
pub(super) struct CutShort<'a> {
    state: &'a AppState,
    kwant_id: &'a str,
    turn_id: &'a str,
    program: Option<AbortHandle>,
    /// What the whole turn used, once its engine said so. Until then: what it reported so far.
    used: Option<Used>,
    cleaned: bool,
    booked: bool,
}

impl<'a> CutShort<'a> {
    pub(super) fn new(state: &'a AppState, kwant_id: &'a str, turn_id: &'a str) -> Self {
        Self { state, kwant_id, turn_id, program: None, used: None, cleaned: false, booked: false }
    }

    /// The task the bot's program runs in now (a turn may start several, one after the other).
    pub(super) fn runs(&mut self, program: AbortHandle) {
        self.program = Some(program);
    }

    /// The turn's engine answered: this is what the turn used.
    pub(super) fn used(&mut self, fresh: u64, cost_usd: Option<f64>, reported: bool) {
        self.used = Some((fresh, cost_usd, reported));
    }

    /// The turn's program ended: ends its token, with everything behind it. In a task of its own,
    /// so a turn dropped here doesn't leave it half done.
    pub(super) async fn clean_up(&mut self, token: Option<&str>) {
        if let Some(token) = token.map(String::from) {
            let state = self.state.clone();
            let _ = tokio::spawn(async move { mcp_runtime::finish_turn(&state, &token).await }).await;
        }
        self.cleaned = true;
    }

    /// Books what the turn used. In a task of its own, so a turn dropped here is still booked, and
    /// not a second time.
    pub(super) async fn book(&mut self) {
        let (state, kwant_id, (fresh, cost, reported)) = (self.state.clone(), self.kwant_id.to_string(), self.due());
        self.booked = true;
        let _ = tokio::spawn(async move { spend_stop::book_turn(&state, &kwant_id, fresh, cost, reported).await }).await;
    }

    /// A turn that ends without a result still used what its engine reported so far (the Claude CLI
    /// and the API engines stream it as they go). Its dollars are the last live cost: the engine's
    /// own, else the list price. Engines that report usage only at the end add nothing.
    fn due(&self) -> Used {
        self.used.unwrap_or_else(|| {
            let turns = &self.state.turns;
            (turns.usage_seen(self.turn_id), turns.live_of(self.turn_id).and_then(|l| l.cost_usd), true)
        })
    }
}

impl Drop for CutShort<'_> {
    fn drop(&mut self) {
        // Nothing happens to a program that already ended
        if let Some(program) = &self.program {
            program.abort();
        }
        if self.cleaned && self.booked {
            return;
        }
        // Read now: the turn's usage is forgotten right after this
        let due = (!self.booked).then(|| self.due());
        let (state, kwant_id, turn_id) = (self.state.clone(), self.kwant_id.to_string(), self.turn_id.to_string());
        let program = self.program.take();
        let Ok(runtime) = tokio::runtime::Handle::try_current() else {
            // kwant itself is ending
            plan_lock::release(&turn_id);
            return;
        };
        tracing::info!(kwant = %kwant_id, turn = %turn_id, "a turn was dropped before its end; its program is stopped");
        runtime.spawn(async move {
            if let Some((fresh, cost, reported)) = due {
                spend_stop::book_turn(&state, &kwant_id, fresh, cost, reported).await;
            }
            // The token and the plan lock go after the program: claude runs a call kwant's hook
            // doesn't know, so one that outlived them could still edit what the plan lock refused
            if let Some(program) = program {
                let _ = tokio::time::timeout(STOP_WAIT, async {
                    while !program.is_finished() {
                        tokio::time::sleep(Duration::from_millis(10)).await;
                    }
                })
                .await;
            }
            let tokens: Vec<String> =
                state.mcp_sessions.lock().await.iter().filter(|(_, s)| s.turn_id == turn_id).map(|(token, _)| token.clone()).collect();
            for token in tokens {
                mcp_runtime::finish_turn(&state, &token).await;
            }
            // Dropped between taking the lock and getting its token: `finish_turn` had nothing to find
            plan_lock::release(&turn_id);
        });
    }
}

/// What `tests/cut_off_turn_test.rs` can't time: a turn dropped between its program's end and its
/// own. That file drops whole turns with a real program.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::broker::PermissionBroker;
    use crate::config::Config;
    use crate::db::{spaces::SpaceId, Database};
    use crate::router::LayaRouter;
    use crate::tools::ToolRunner;
    use tempfile::{tempdir, TempDir};

    const TURN: &str = "cut-short-turn";

    async fn setup() -> (AppState, String, TempDir) {
        let tmp = tempdir().unwrap();
        let db = Database::init(tmp.path()).await.unwrap();
        let config = Config { data_dir: tmp.path().to_path_buf(), ..Config::default() };
        let state = AppState::new(
            config.clone(),
            db,
            ToolRunner::new(tmp.path().join("workspace")),
            PermissionBroker::new(),
            LayaRouter::new(config.laya_url.clone()),
        );
        let bot = state.db.list_kwants(&SpaceId::default_space()).await.unwrap()[0].id.clone();
        (state, bot, tmp)
    }

    /// Tokens and turns booked for `bot`, once there are any and no more came after them.
    async fn booked(state: &AppState, bot: &str) -> (i64, i64) {
        let mut last = (0, 0);
        for _ in 0..200 {
            tokio::time::sleep(Duration::from_millis(50)).await;
            let used = state.db.bot_use(bot, "").await.unwrap();
            let now = (used.tokens, used.reported_turns + used.unreported_turns);
            if now.1 > 0 && now == last {
                break;
            }
            last = now;
        }
        last
    }

    /// The engine's own total wins over what it streamed before it.
    #[tokio::test]
    async fn dropped_after_its_program_ended_it_books_the_whole_turn_once() {
        let (state, bot, _tmp) = setup().await;
        state.turns.saw_usage(TURN, 145);
        let mut turn = CutShort::new(&state, &bot, TURN);
        turn.used(8_710, None, true);
        turn.clean_up(None).await;
        drop(turn);
        assert_eq!(booked(&state, &bot).await, (8_710, 1));
    }

    #[tokio::test]
    async fn dropped_after_it_was_cleaned_up_and_booked_it_adds_nothing() {
        let (state, bot, _tmp) = setup().await;
        let mut turn = CutShort::new(&state, &bot, TURN);
        turn.used(8_710, None, true);
        turn.clean_up(None).await;
        turn.book().await;
        drop(turn);
        assert_eq!(booked(&state, &bot).await, (8_710, 1));
    }

    /// Dropped while it books: the booking goes on by itself, and isn't made again.
    #[tokio::test]
    async fn dropped_while_it_books_it_books_once() {
        let (state, bot, _tmp) = setup().await;
        let mut turn = CutShort::new(&state, &bot, TURN);
        turn.used(8_710, None, true);
        turn.clean_up(None).await;
        {
            let mut booking = std::pin::pin!(turn.book());
            // Started, and dropped before it ended
            assert!(futures::poll!(booking.as_mut()).is_pending());
        }
        drop(turn);
        assert_eq!(booked(&state, &bot).await, (8_710, 1));
    }
}
