//! A bot's `browser_act` is checked against its page where kwnt is asked about it
//! ([`super::continuity::SelfToolsApprover`]). A step allowed there gets a pass here, good for that
//! turn, those arguments and one run, so the page is read once per step. A step that comes with no
//! pass is checked where it runs.

use serde_json::Value;
use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

/// How long a pass is good for. An engine runs a step as soon as it's allowed, so one still here
/// after this belongs to a call that never came.
const GOOD_FOR: Duration = Duration::from_secs(60);

/// Turn id → the arguments allowed and not yet run, and since when.
#[derive(Default)]
struct Passes(HashMap<String, Vec<(Value, Instant)>>);

impl Passes {
    fn give(&mut self, turn_id: &str, args: &Value, now: Instant) {
        if turn_id.is_empty() {
            return;
        }
        let turn = self.0.entry(turn_id.to_string()).or_default();
        turn.retain(|(_, since)| now.duration_since(*since) < GOOD_FOR);
        turn.push((args.clone(), now));
    }

    fn take(&mut self, turn_id: &str, args: &Value, now: Instant) -> bool {
        let Some(turn) = self.0.get_mut(turn_id) else { return false };
        turn.retain(|(_, since)| now.duration_since(*since) < GOOD_FOR);
        let Some(i) = turn.iter().position(|(allowed, _)| allowed == args) else { return false };
        turn.remove(i);
        true
    }
}

static PASSES: LazyLock<Mutex<Passes>> = LazyLock::new(Default::default);

/// Turn `turn_id` may run a `browser_act` with `args` once: its page was checked.
pub fn give(turn_id: &str, args: &Value) {
    PASSES.lock().unwrap_or_else(|e| e.into_inner()).give(turn_id, args, Instant::now());
}

/// Whether this step was allowed already. Uses the pass up.
pub(super) fn take(turn_id: &str, args: &Value) -> bool {
    PASSES.lock().unwrap_or_else(|e| e.into_inner()).take(turn_id, args, Instant::now())
}

/// The turn ended: nothing of it is left to run.
pub(super) fn end_turn(turn_id: &str) {
    PASSES.lock().unwrap_or_else(|e| e.into_inner()).0.remove(turn_id);
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_pass_is_for_one_run_of_that_step_in_that_turn() {
        let (mut p, now) = (Passes::default(), Instant::now());
        let next = json!({"action": "click", "text": "Next"});
        p.give("t1", &next, now);
        assert!(!p.take("t2", &next, now), "another turn");
        assert!(!p.take("t1", &json!({"action": "click", "text": "Back"}), now), "another step");
        assert!(p.take("t1", &json!({"text": "Next", "action": "click"}), now), "the order of the arguments says nothing");
        assert!(!p.take("t1", &next, now), "used up");
        p.give("t1", &next, now);
        p.give("t1", &next, now);
        assert!(p.take("t1", &next, now) && p.take("t1", &next, now) && !p.take("t1", &next, now), "two equal steps, a pass each");
        p.give("", &next, now);
        assert!(!p.take("", &next, now), "no turn");
    }

    #[test]
    fn a_pass_nobody_used_runs_out() {
        let (mut p, now) = (Passes::default(), Instant::now());
        let next = json!({"action": "click", "text": "Next"});
        p.give("t1", &next, now);
        assert!(!p.take("t1", &next, now + GOOD_FOR));
        p.give("t1", &next, now);
        assert!(p.take("t1", &next, now + GOOD_FOR - Duration::from_secs(1)));
    }
}
