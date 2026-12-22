//! run-cost-live: while a turn runs, its `turn_usage` event (and `turns[].live` in
//! `GET /api/turns`) carries `limit`, the nearest limit the bot is heading for right now (see
//! [`crate::drivers::events::TurnLimit`]):
//!
//! - `bot_month`: the bot's monthly budget ([`super::bot_budget::status`]);
//! - `space_day`: today's spending stop ([`super::spend_stop::status`]);
//! - `goal`: the token budget of the goal whose remediation mission the turn's task belongs to
//!   (`goals.budget_tokens` against what its missions' tasks spent, as
//!   `goals_remediation` reads it).
//!
//! "Nearest" is the highest percentage among the limits that are set; on a tie the first in that
//! order. Absent when none is set.
//!
//! Only read, never a stop: nothing here changes when or how anything stops; the running turn
//! always finishes (P1).
//!
//! **Counted once.** The bot's month and today's spending are booked when a turn ends
//! ([`super::spend_stop::book_turn`]), so the running turn's fresh tokens and cost so far are
//! added on top of what was read. A goal's tasks may be paid mid-turn
//! ([`super::missions::spend_at_hand_in`]): the turn adds only what it used beyond what was
//! already booked to its task when the limits were read.
//!
//! **Cost per event.** The limits are read once per turn and again at most every [`REFRESH`]
//! (one read is a handful of small SQLite queries); every other model call only adds the turn's
//! numbers in memory (no database read). Measured numbers: autonomy/run-cost-live/impl.md.

use super::AppState;
use crate::db::models::Kwant;
use crate::drivers::events::TurnLimit;
use chrono::{DateTime, Utc};
use std::time::{Duration, Instant};

/// How long the limits read for a turn are reused before they are read again (other turns of
/// the bot may have been booked meanwhile).
pub const REFRESH: Duration = Duration::from_secs(30);

/// One spending limit as read, before the running turn is added. A cap of 0 is off.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Spend {
    pub used_tokens: u64,
    pub used_usd: f64,
    pub cap_tokens: u64,
    pub cap_usd: f64,
    pub resets_at: Option<DateTime<Utc>>,
}

/// A goal's token budget as read.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct GoalBudget {
    /// What the goal's missions' tasks spent, any of this turn's tokens booked mid-turn included.
    pub spent_tokens: u64,
    pub cap_tokens: u64,
    /// This turn's fresh tokens already booked to its task when this was read.
    pub booked_tokens: u64,
}

/// The limits that apply to a turn, as read (see [`base`]). `None`: not set.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Base {
    pub bot_month: Option<Spend>,
    pub space_day: Option<Spend>,
    pub goal: Option<GoalBudget>,
}

/// Reads the limits that apply to `kwant`'s turn `turn_id` now.
pub async fn base(state: &AppState, kwant: &Kwant, turn_id: &str) -> Base {
    let b = super::bot_budget::status(state, kwant).await;
    let bot_month = (b.budget_tokens > 0 || b.budget_usd > 0.0).then_some(Spend {
        used_tokens: b.used_tokens,
        used_usd: b.used_usd,
        cap_tokens: b.budget_tokens,
        cap_usd: b.budget_usd,
        resets_at: Some(b.resets_at),
    });
    let d = super::spend_stop::status(state).await;
    let space_day = (d.stop_tokens > 0 || d.stop_usd > 0.0).then_some(Spend {
        used_tokens: d.today_tokens,
        used_usd: d.today_usd,
        cap_tokens: d.stop_tokens,
        cap_usd: d.stop_usd,
        resets_at: Some(d.day_ends_at),
    });
    Base {
        bot_month,
        space_day,
        goal: goal_budget(state, &kwant.id, turn_id).await,
    }
}

/// The token budget of the goal the turn's task restores, if it has one.
async fn goal_budget(state: &AppState, kwant_id: &str, turn_id: &str) -> Option<GoalBudget> {
    let booked_tokens = state.turns.usage_booked(turn_id);
    let task_id = state
        .db
        .task_of_turn(kwant_id, turn_id)
        .await
        .ok()
        .flatten()?;
    let mission_id = state
        .db
        .get_task(&task_id)
        .await
        .ok()
        .flatten()?
        .mission_id?;
    let (goal_id, _) = state
        .db
        .goal_link_of_mission(&mission_id)
        .await
        .ok()
        .flatten()?;
    let goal = state.db.get_goal(&goal_id).await.ok().flatten()?;
    let cap_tokens = u64::try_from(goal.budget_tokens).ok().filter(|c| *c > 0)?;
    let spent = state.db.goal_spent_tokens(&goal_id).await.ok()?;
    Some(GoalBudget {
        spent_tokens: u64::try_from(spent).unwrap_or(0),
        cap_tokens,
        booked_tokens,
    })
}

/// A ratio as a whole percentage, rounded down (so 99.9% never reads as 100%), at most 255.
fn whole(pct: f64) -> u8 {
    // A hair of slack: 0.6 + 0.1 + 0.1 is 0.7999… in floating point, which is 80%
    (pct + 1e-6).floor().clamp(0.0, 255.0) as u8
}

fn usd6(x: f64) -> f64 {
    (x * 1e6).round() / 1e6
}

/// The nearest limit with the running turn's `turn_fresh` tokens and `turn_usd` dollars so far
/// added; `None` when no limit is set.
pub fn nearest(base: &Base, turn_fresh: u64, turn_usd: Option<f64>) -> Option<TurnLimit> {
    let turn_usd = turn_usd
        .filter(|c| c.is_finite() && *c > 0.0)
        .unwrap_or(0.0);
    let mut best: Option<(f64, TurnLimit)> = None;
    let mut offer = |pct: f64, limit: TurnLimit| {
        if best.as_ref().is_none_or(|(p, _)| pct > *p) {
            best = Some((pct, limit));
        }
    };
    for (kind, spend) in [
        ("bot_month", &base.bot_month),
        ("space_day", &base.space_day),
    ] {
        let Some(s) = spend else { continue };
        let tokens = s.used_tokens.saturating_add(turn_fresh);
        let usd = s.used_usd.max(0.0) + turn_usd;
        let pt = if s.cap_tokens > 0 {
            tokens as f64 * 100.0 / s.cap_tokens as f64
        } else {
            0.0
        };
        let pu = if s.cap_usd > 0.0 {
            usd * 100.0 / s.cap_usd
        } else {
            0.0
        };
        let pct = pt.max(pu);
        offer(
            pct,
            TurnLimit {
                kind: kind.into(),
                used_usd: Some(usd6(usd)),
                cap_usd: (s.cap_usd > 0.0).then_some(s.cap_usd),
                used_tokens: Some(tokens),
                cap_tokens: (s.cap_tokens > 0).then_some(s.cap_tokens),
                pct: whole(pct),
                resets_at: s.resets_at,
            },
        );
    }
    if let Some(g) = &base.goal {
        // Tokens booked to the task after the read are already in the turn's numbers
        let tokens = g
            .spent_tokens
            .saturating_add(turn_fresh.saturating_sub(g.booked_tokens));
        let pct = tokens as f64 * 100.0 / g.cap_tokens as f64;
        offer(
            pct,
            TurnLimit {
                kind: "goal".into(),
                used_usd: None,
                cap_usd: None,
                used_tokens: Some(tokens),
                cap_tokens: Some(g.cap_tokens),
                pct: whole(pct),
                resets_at: None,
            },
        );
    }
    best.map(|(_, l)| l)
}

/// The running turn's `limit`: the limits read for it (read again when older than [`REFRESH`])
/// with its numbers so far added.
pub async fn limit_of(
    state: &AppState,
    kwant: &Kwant,
    turn_id: &str,
    turn_fresh: u64,
    turn_usd: Option<f64>,
) -> Option<TurnLimit> {
    let base = match state.turns.limit_base(turn_id) {
        Some((at, b)) if at.elapsed() < REFRESH => b,
        _ => {
            let b = base(state, kwant, turn_id).await;
            state
                .turns
                .set_limit_base(turn_id, Instant::now(), b.clone());
            b
        }
    };
    nearest(&base, turn_fresh, turn_usd)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn month(used_usd: f64, cap_usd: f64) -> Spend {
        Spend {
            used_tokens: 0,
            used_usd,
            cap_tokens: 0,
            cap_usd,
            resets_at: Some(
                DateTime::parse_from_rfc3339("2027-01-01T00:00:00Z")
                    .unwrap()
                    .to_utc(),
            ),
        }
    }

    #[test]
    fn no_limit_set_is_no_limit() {
        assert_eq!(nearest(&Base::default(), 10_000, Some(0.2)), None);
    }

    #[test]
    fn the_running_turn_is_added_once_to_the_bots_month() {
        // $1.00 a month, $0.60 used before this turn, two calls of $0.10 so far
        let base = Base {
            bot_month: Some(month(0.60, 1.0)),
            ..Default::default()
        };
        let l = nearest(&base, 10_000, Some(0.10 + 0.10)).unwrap();
        assert_eq!(
            (l.kind.as_str(), l.pct, l.used_usd, l.cap_usd, l.cap_tokens),
            ("bot_month", 80, Some(0.8), Some(1.0), None)
        );
        assert_eq!(l.used_tokens, Some(10_000));
        assert_eq!(
            l.resets_at.unwrap().to_rfc3339(),
            "2027-01-01T00:00:00+00:00"
        );
        // Only the cost so far counts: no cost reported is the month as read
        assert_eq!(nearest(&base, 10_000, None).unwrap().pct, 60);
        assert_eq!(nearest(&base, 10_000, Some(f64::NAN)).unwrap().pct, 60);
    }

    #[test]
    fn the_highest_percentage_wins_first_on_a_tie() {
        let day = Spend {
            used_tokens: 900,
            cap_tokens: 1_000,
            ..Default::default()
        };
        let base = Base {
            bot_month: Some(month(0.60, 1.0)),
            space_day: Some(day),
            goal: None,
        };
        let l = nearest(&base, 0, Some(0.2)).unwrap();
        assert_eq!(
            (
                l.kind.as_str(),
                l.pct,
                l.used_tokens,
                l.cap_tokens,
                l.cap_usd
            ),
            ("space_day", 90, Some(900), Some(1_000), None)
        );
        let tie = Base {
            space_day: Some(Spend {
                used_tokens: 800,
                cap_tokens: 1_000,
                ..Default::default()
            }),
            ..base
        };
        assert_eq!(nearest(&tie, 0, Some(0.2)).unwrap().kind, "bot_month");
    }

    #[test]
    fn a_month_with_both_caps_reads_the_higher() {
        let s = Spend {
            used_tokens: 950,
            used_usd: 0.1,
            cap_tokens: 1_000,
            cap_usd: 1.0,
            resets_at: None,
        };
        let l = nearest(
            &Base {
                bot_month: Some(s),
                ..Default::default()
            },
            0,
            None,
        )
        .unwrap();
        assert_eq!(
            (l.pct, l.cap_tokens, l.cap_usd),
            (95, Some(1_000), Some(1.0))
        );
    }

    #[test]
    fn a_goals_tokens_booked_mid_turn_count_once() {
        // 4,000 of 10,000 spent, 1,000 of them this turn's (handed in before the read)
        let base = Base {
            goal: Some(GoalBudget {
                spent_tokens: 4_000,
                cap_tokens: 10_000,
                booked_tokens: 1_000,
            }),
            ..Default::default()
        };
        let l = nearest(&base, 3_000, Some(1.0)).unwrap();
        assert_eq!(
            (
                l.kind.as_str(),
                l.used_tokens,
                l.pct,
                l.used_usd,
                l.resets_at
            ),
            ("goal", Some(6_000), 60, None, None)
        );
    }

    #[test]
    fn rounds_down_and_says_past_100_after_a_continue() {
        assert_eq!(whole(99.99), 99);
        assert_eq!(whole(79.999_999_999), 80);
        assert_eq!(whole(130.0), 130);
        assert_eq!(whole(1e9), 255);
    }
}
