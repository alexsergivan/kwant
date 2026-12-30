//! no-tools-unblocks: where a turn that must run with no tools goes when the bot's own engine
//! can't run it that way (the fresh-eyes review, landed/parked cards, idea jar, memory tidy,
//! quizmaster: every caller of `turn_once` with `no_tools`).
//!
//! The ladder, tried in order inside the one turn (so inside the caller's own time limit):
//! - L1: the bot's own engine with its tools switched off (as before).
//! - L2: kwant switches tools off only on the CLIs it drives (claude, codex, grok). It has no
//!   gemini, copilot or opencode driver, so there is no other switch to add.
//! - L3: the same turn on another engine of the space that can run it with no tools (another CLI
//!   ready here, or an API account with a key). The bot's own accounts come first, then the
//!   space's accounts in the Accounts list order; another engine runs the bot's tier.
//! - L4 (last resort, only when L1 and L3 have nothing): the bot's own CLI with its tools held
//!   down, in an empty temp folder with no MCP (only CLIs in `crate::drivers::cli::HELD_CLIS`).
//!
//! A refusal is deterministic: the same engine is never retried on it in that turn, and is
//! skipped before launch for [`REMEMBER_REFUSAL`] afterwards. These are pure functions over the
//! turn's plan; `server::routes::turn_once` runs them.

use super::Engine;
use crate::db::models::LlmProfile;
use std::collections::HashSet;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// How long an engine that refused a no-tools turn is skipped before launch.
pub const REMEMBER_REFUSAL: Duration = Duration::from_secs(60 * 60);

/// Whether a driver error says its engine can't run a turn with no tools: refused before launch,
/// or stopped because it offered or used a tool (see `crate::drivers::cli::no_tools_broken`).
pub fn refused(error: &str) -> bool {
    error.contains("run with no tools")
}

/// One rung a no-tools turn can run on: an engine family, and whether it runs through that
/// family's CLI (a sign-in on this machine or a CLI account) or its API (a key).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Rung {
    pub family: Engine,
    pub cli: bool,
}

/// The rung an attempt runs on: its account's engine, else (the host's own login) the bot's.
pub fn rung_of(attempt: &Option<LlmProfile>, own: Option<Engine>) -> Option<Rung> {
    match attempt {
        Some(p) => Engine::parse(&p.engine).map(|family| Rung { family, cli: !matches!(p.kind.as_str(), "api_key" | "custom_api") }),
        None => own.map(|family| Rung { family, cli: true }),
    }
}

/// Whether an attempt could be the last rung: the bot's own CLI, if it can hold its tools down.
pub fn can_hold(attempt: &Option<LlmProfile>, own: Option<Engine>) -> bool {
    rung_of(attempt, own).is_some_and(|r| r.cli && Some(r.family) == own && crate::drivers::cli::can_hold_tools(r.family.as_str()))
}

/// A no-tools turn's attempts, in order. Attempts from `held_from` on run with the engine's own
/// tools held down (L4); `held_from == attempts.len()` when there is no such attempt.
#[derive(Debug, Clone, Default)]
pub struct Ladder {
    pub attempts: Vec<Option<LlmProfile>>,
    pub held_from: usize,
    /// The bot's own rung was left out up front, as known to refuse.
    pub own_skipped: bool,
    /// How many attempts (a prefix) come from the turn's usual plan. The rest are rungs the
    /// ladder added; they are only for a turn whose engine refused to run with no tools, never
    /// a failover for a usage limit or another failure (see [`Ladder::reachable`]).
    pub from_plan: usize,
}

impl Ladder {
    /// Whether attempt `i` may run: one from the usual plan always, a rung the ladder added only
    /// once a rung refused this turn (`moved`). A usage-limited no-tools turn so keeps main's
    /// outcome: it fails at once with the "out until" reason, nothing parked, one run.
    pub fn reachable(&self, i: usize, moved: bool) -> bool {
        i < self.from_plan || moved
    }

    /// The first attempt after `i` that may run (see [`Ladder::reachable`]).
    pub fn next_reachable(&self, i: usize, moved: bool) -> Option<usize> {
        (i + 1..self.attempts.len()).find(|&j| self.reachable(j, moved))
    }

    /// Where a no-tools turn goes after attempt `i` hit a usage limit: only on along its usual
    /// plan, never onto a rung the ladder added, even after a refusal opened them. The turn so
    /// ends with that limit's own error (cause usage_limit, "out until"), never a later rung's
    /// account line ("not checked yet").
    pub fn next_after_limit(&self, i: usize) -> Option<usize> {
        self.next_reachable(i, false)
    }
}

/// The ladder for a no-tools turn of a bot on `own`. `plan` is the turn's usual plan (the bot's
/// own account first); `wider` is every account of the space that could run a turn now, in the
/// Accounts list order, whatever the bot's binding and failover setting (these are kwant's own
/// turns, not the person's chat). Rungs in `refusing` are never launched; the bot's own CLI may
/// still come back last, held, when nothing else is left.
pub fn ladder(
    plan: Vec<Option<LlmProfile>>,
    wider: Vec<Option<LlmProfile>>,
    own: Option<Engine>,
    refusing: &HashSet<Rung>,
) -> Ladder {
    let own_rung = own.map(|family| Rung { family, cli: true });
    let mut seen: HashSet<String> = HashSet::new();
    let mut attempts: Vec<Option<LlmProfile>> = Vec::new();
    let mut own_first: Option<Option<LlmProfile>> = None;
    let mut own_skipped = false;
    let plan_count = plan.len();
    let mut from_plan = 0;
    for (n, attempt) in plan.into_iter().chain(wider).enumerate() {
        let key = attempt.as_ref().map_or_else(|| "this machine".to_string(), |p| p.id.clone());
        if !seen.insert(key) {
            continue;
        }
        let rung = rung_of(&attempt, own);
        if own_first.is_none() && can_hold(&attempt, own) {
            own_first = Some(attempt.clone());
        }
        if rung.is_some_and(|r| refusing.contains(&r)) {
            own_skipped |= rung == own_rung;
            continue;
        }
        from_plan += usize::from(n < plan_count);
        attempts.push(attempt);
    }
    attempts.truncate(super::MAX_ATTEMPTS);
    let from_plan = from_plan.min(attempts.len());
    let held_from = attempts.len();
    // L4 only when there is no other rung: every attempt left is the bot's own engine
    let other_rung = attempts.iter().any(|a| rung_of(a, own) != own_rung);
    if !other_rung {
        if let Some(attempt) = own_first {
            attempts.push(attempt);
        }
    }
    Ladder { attempts, held_from, own_skipped, from_plan }
}

/// The next attempt to try after a rung refused: the first one from `from` whose rung isn't in
/// `refusing`, or any held one (L4 is the bot's own CLI by design). `None` when none is left.
pub fn next_after_refusal(ladder: &Ladder, from: usize, own: Option<Engine>, refusing: &HashSet<Rung>) -> Option<usize> {
    (from..ladder.attempts.len())
        .find(|&i| i >= ladder.held_from || !rung_of(&ladder.attempts[i], own).is_some_and(|r| refusing.contains(&r)))
}

static REFUSALS: Mutex<Vec<(Rung, Instant)>> = Mutex::new(Vec::new());

/// Remembers that `rung` refused a no-tools turn just now.
pub fn note_refusal(rung: Rung) {
    note_refusal_at(rung, Instant::now());
}

fn note_refusal_at(rung: Rung, now: Instant) {
    if let Ok(mut list) = REFUSALS.lock() {
        list.retain(|(r, at)| *r != rung && now.duration_since(*at) < REMEMBER_REFUSAL);
        list.push((rung, now));
    }
}

/// The rungs that refused a no-tools turn within [`REMEMBER_REFUSAL`].
pub fn refusing_now() -> HashSet<Rung> {
    refusing_at(Instant::now())
}

fn refusing_at(now: Instant) -> HashSet<Rung> {
    REFUSALS
        .lock()
        .map(|list| list.iter().filter(|(_, at)| now.duration_since(*at) < REMEMBER_REFUSAL).map(|(r, _)| *r).collect())
        .unwrap_or_default()
}

/// Where a no-tools turn ran when it wasn't the bot's own engine with its tools off, for the
/// card's Details line (see [`ran_line`]).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct Ran {
    /// The engine's name as Details shows it ("Codex", "Claude").
    pub engine: String,
    /// It ran on the bot's own CLI with its tools held down (L4), not on another engine (L3).
    pub held: bool,
}

/// The one Details line for a no-tools turn that ran elsewhere: "Backend's review ran on Codex
/// (its own engine can't turn tools off)", or "… ran on Claude with every tool blocked".
pub fn ran_line(bot: &str, what: &str, ran: &Ran) -> String {
    if ran.held {
        format!("{bot}'s {what} ran on {} with every tool blocked.", ran.engine)
    } else {
        format!("{bot}'s {what} ran on {} (its own engine can't turn tools off).", ran.engine)
    }
}

/// The one permanent fix when no rung is left: an engine kwant can run with no tools.
pub const NOTHING_LEFT_FIX: &str = "Sign in to Claude or Codex in Settings › This space › Apps & accounts, then try again.";

/// The gave-up text when no rung is left for a no-tools turn, ending with [`NOTHING_LEFT_FIX`].
/// It says "run with no tools", so callers read it as a refusal (see [`refused`]).
pub fn nothing_left_line(bot: &str) -> String {
    format!("⚠️ [{bot}] This check must run with no tools, and nothing here could run it that way, so it didn't run. {NOTHING_LEFT_FIX}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn acct(id: &str, engine: &str, kind: &str) -> Option<LlmProfile> {
        Some(LlmProfile {
            space_id: crate::db::spaces::DEFAULT_SPACE_ID.into(),
            id: id.into(),
            engine: engine.into(),
            name: id.into(),
            kind: kind.into(),
            home_dir: None,
            priority: 0,
            enabled: true,
            is_default: false,
            created_at: None,
        })
    }

    fn ids(l: &Ladder) -> Vec<String> {
        l.attempts.iter().map(|a| a.as_ref().map_or("host".into(), |p| p.id.clone())).collect()
    }

    fn grok_cli() -> Rung {
        Rung { family: Engine::Grok, cli: true }
    }

    #[test]
    fn refusals_are_read_from_both_driver_texts() {
        assert!(refused("this turn must run with no tools, but it was given MCP servers, so kwnt didn't run it"));
        assert!(refused("this turn had to run with no tools, but the grok CLI offered tools (honeycomb__query), so kwnt stopped it and dropped its reply"));
        assert!(refused(&nothing_left_line("Backend")));
        // The gave-up line names the one fix and no program-internal words
        let line = nothing_left_line("Backend");
        assert!(line.ends_with(NOTHING_LEFT_FIX) && line.contains("must run with no tools"), "{line}");
        assert!(!line.contains("kwnt") && !line.contains("Settings › Engines"), "{line}");
        assert!(!refused("the model provider refused the turn (quota)"));
    }

    /// Acceptance 1: a grok bot whose grok refused runs on codex, never on grok again.
    #[test]
    fn a_refusing_own_engine_is_never_launched_while_another_engine_is_there() {
        let refusing = HashSet::from([grok_cli()]);
        let l = ladder(vec![None], vec![acct("codex-here", "codex", "system")], Some(Engine::Grok), &refusing);
        assert_eq!(ids(&l), vec!["codex-here"]);
        assert_eq!(l.held_from, 1, "grok can't hold its tools, and codex is there anyway");
        assert!(l.own_skipped);
    }

    /// Acceptance 2: only an API engine with a key.
    #[test]
    fn an_api_account_is_a_rung_of_its_own() {
        let refusing = HashSet::from([grok_cli()]);
        let l = ladder(vec![None], vec![acct("openai-key", "codex", "api_key")], Some(Engine::Grok), &refusing);
        assert_eq!(ids(&l), vec!["openai-key"]);
        // A claude bot's own Anthropic key is another rung than its CLI
        let refusing = HashSet::from([Rung { family: Engine::Claude, cli: true }]);
        let l = ladder(vec![None, acct("anthropic-key", "claude", "api_key")], vec![], Some(Engine::Claude), &refusing);
        assert_eq!(ids(&l), vec!["anthropic-key"]);
        assert_eq!(l.held_from, 1, "no held claude while its API key is there");
    }

    /// Before any refusal: the bot's own engine first (L1), then the other engines (L3), and no
    /// held run while another rung is there.
    #[test]
    fn own_engine_first_then_the_space_accounts_and_no_held_run_while_l3_has_one() {
        let plan = vec![None];
        let wider = vec![acct("claude-here", "claude", "system"), acct("codex-here", "codex", "system"), acct("claude-here", "claude", "system")];
        let l = ladder(plan, wider, Some(Engine::Claude), &HashSet::new());
        assert_eq!(ids(&l), vec!["host", "claude-here", "codex-here"]);
        assert_eq!(l.held_from, l.attempts.len(), "L4 never while L3 has an engine");
    }

    /// A usage limit is not a refusal: the rungs the ladder added (L3, L4) stay closed until a
    /// rung refuses, so a limited no-tools turn ends on its plan with the "out until" reason.
    #[test]
    fn added_rungs_open_only_after_a_refusal_never_for_a_usage_limit() {
        let plan = vec![None];
        let wider = vec![acct("anthropic-key", "claude", "api_key"), acct("codex-here", "codex", "system")];
        let l = ladder(plan, wider, Some(Engine::Claude), &HashSet::new());
        assert_eq!((ids(&l), l.from_plan), (vec!["host".to_string(), "anthropic-key".into(), "codex-here".into()], 1));
        assert!(l.reachable(0, false));
        assert!(!l.reachable(1, false) && !l.reachable(2, false), "no failover onto an added rung");
        assert_eq!(l.next_reachable(0, false), None, "the host's limit ends the turn");
        assert_eq!(l.next_reachable(0, true), Some(1), "after a refusal the ladder goes on");
        // The held run (L4) is an added rung too
        let l = ladder(vec![None], vec![], Some(Engine::Claude), &HashSet::new());
        assert_eq!((l.from_plan, l.held_from, l.next_reachable(0, false)), (1, 1, None));
        // Own rung skipped as known to refuse: nothing from the plan is left, everything added runs
        let refusing = HashSet::from([Rung { family: Engine::Claude, cli: true }]);
        let l = ladder(vec![None], vec![acct("codex-here", "codex", "system")], Some(Engine::Claude), &refusing);
        assert_eq!((l.from_plan, l.own_skipped), (0, true));
        assert!(l.reachable(0, l.own_skipped));
    }

    /// A limited L1 with no other rung gives back its limit error untouched: nothing comes after
    /// it, so the turn's gave-up text is that limit's own ("out until", cause usage_limit). A
    /// usage-limit error is never read as a refusal, so it is never remembered as one.
    #[test]
    fn a_limited_l1_with_no_other_rung_keeps_its_limit_error() {
        // Own claude, the held run behind it: a limit on L1 never reaches the held run
        let l = ladder(vec![None], vec![], Some(Engine::Claude), &HashSet::new());
        assert_eq!((l.attempts.len(), l.from_plan), (2, 1));
        assert_eq!(l.next_after_limit(0), None);
        assert!(!l.reachable(1, false), "the held run is not a failover");
        // grok: nothing at all after L1
        let l = ladder(vec![acct("grok-acct", "grok", "cli_home")], vec![], Some(Engine::Grok), &HashSet::new());
        assert_eq!((l.attempts.len(), l.next_after_limit(0)), (1, None));
        // The limit's own texts are not refusals (REMEMBER_REFUSAL never holds them)
        for limit in [
            "Claude Code CLI: Quota exceeded until 10:08 UTC",
            "⚠️ [Assistant] Claude hit a usage limit. It's out until 10:08.",
            "Every model was out of usage, so no bot could look at it.",
            "the model provider refused the turn (usage_limit)",
        ] {
            assert!(!refused(limit), "{limit}");
        }
    }

    /// Own rung skipped up front as known to refuse (so the added rungs are open from the start),
    /// then a limit on the first added rung: the turn stops there with that limit, it never moves
    /// on to a rung whose account was "not checked yet".
    #[test]
    fn a_limit_after_the_own_rung_was_skipped_ends_on_that_limit() {
        let refusing = HashSet::from([grok_cli()]);
        let wider = vec![acct("codex-here", "codex", "system"), acct("anthropic-key", "claude", "api_key")];
        let l = ladder(vec![acct("grok-acct", "grok", "cli_home")], wider, Some(Engine::Grok), &refusing);
        assert_eq!((ids(&l), l.own_skipped, l.from_plan), (vec!["codex-here".to_string(), "anthropic-key".into()], true, 0));
        assert!(l.reachable(0, true), "codex runs: the own rung refused");
        assert_eq!(l.next_reachable(0, true), Some(1), "a refusal on codex still climbs");
        assert_eq!(l.next_after_limit(0), None, "a limit on codex ends the turn on that limit");
    }

    /// Acceptance 6: L4 only when L1–L3 are empty, and only for a checked CLI.
    #[test]
    fn the_held_run_comes_last_and_only_for_a_checked_cli() {
        let l = ladder(vec![None], vec![], Some(Engine::Claude), &HashSet::new());
        assert_eq!(ids(&l), vec!["host", "host"]);
        assert_eq!(l.held_from, 1);
        // Own claude known to refuse, nothing else: straight to the held run
        let refusing = HashSet::from([Rung { family: Engine::Claude, cli: true }]);
        let l = ladder(vec![None], vec![], Some(Engine::Claude), &refusing);
        assert_eq!((ids(&l), l.held_from), (vec!["host".to_string()], 0));
        // grok and codex were not checked to deny the shell with their tools held: no L4
        for own in [Engine::Grok, Engine::Codex] {
            let l = ladder(vec![None], vec![], Some(own), &HashSet::new());
            assert_eq!((l.attempts.len(), l.held_from), (1, 1), "{own:?}");
        }
        assert!(!can_hold(&acct("k", "claude", "api_key"), Some(Engine::Claude)), "an API key has no tools to hold");
        assert!(!can_hold(&None, Some(Engine::Grok)));
    }

    /// Acceptance 3: an auto bot routed to a refusing CLI never launches it.
    #[test]
    fn an_auto_bot_routed_to_a_refusing_cli_skips_it_before_launch() {
        let refusing = HashSet::from([grok_cli(), Rung { family: Engine::Codex, cli: true }]);
        let plan = vec![acct("grok-acct", "grok", "cli_home")];
        let wider = vec![acct("grok-acct", "grok", "cli_home"), acct("codex-here", "codex", "system"), acct("claude-here", "claude", "system")];
        let l = ladder(plan, wider, Some(Engine::Grok), &refusing);
        assert_eq!(ids(&l), vec!["claude-here"]);
    }

    #[test]
    fn after_a_refusal_the_next_attempt_skips_refusing_rungs_but_not_the_held_one() {
        let l = ladder(vec![None], vec![acct("grok2", "grok", "cli_home"), acct("codex-here", "codex", "system")], Some(Engine::Grok), &HashSet::new());
        let refusing = HashSet::from([grok_cli()]);
        assert_eq!(next_after_refusal(&l, 1, Some(Engine::Grok), &refusing), Some(2));
        assert_eq!(next_after_refusal(&l, 3, Some(Engine::Grok), &refusing), None);
        let l = ladder(vec![None], vec![], Some(Engine::Claude), &HashSet::new());
        let refusing = HashSet::from([Rung { family: Engine::Claude, cli: true }]);
        assert_eq!(next_after_refusal(&l, 1, Some(Engine::Claude), &refusing), Some(1), "the held run is still tried");
    }

    #[test]
    fn a_refusal_is_remembered_for_an_hour() {
        let rung = Rung { family: Engine::Mistral, cli: true };
        let now = Instant::now();
        note_refusal_at(rung, now);
        assert!(refusing_at(now + Duration::from_secs(60)).contains(&rung));
        assert!(!refusing_at(now + REMEMBER_REFUSAL + Duration::from_secs(1)).contains(&rung));
    }

    #[test]
    fn the_details_line_names_where_it_ran_and_why() {
        let ran = Ran { engine: "Codex".into(), held: false };
        assert_eq!(ran_line("Backend", "review", &ran), "Backend's review ran on Codex (its own engine can't turn tools off).");
        let ran = Ran { engine: "Claude".into(), held: true };
        assert_eq!(ran_line("Backend", "review", &ran), "Backend's review ran on Claude with every tool blocked.");
    }

    fn source(path: &str) -> String {
        std::fs::read_to_string(format!("{}/{path}", env!("CARGO_MANIFEST_DIR"))).unwrap()
    }

    /// Acceptance 4: the ladder lives in the one shared no-tools turn layer, and every kwant check
    /// that runs with no tools goes through it (or, for the quiz judge, climbs it itself).
    #[test]
    fn every_no_tools_caller_climbs_the_shared_ladder() {
        let routes = source("src/server/routes.rs");
        assert!(routes.contains("let ladder_turn = opts.no_tools &&"), "turn_once gates the ladder on no_tools");
        assert!(routes.contains("crate::profiles::no_tools::ladder(attempts, wider, engine,"), "turn_once builds the ladder");
        assert!(routes.contains("super::profile_turn::plan_no_tools(state, engine, &target_kwant.id)"), "with every account here");
        assert!(routes.contains("crate::profiles::no_tools::next_after_refusal(&no_tools_ladder"), "and moves on a refusal");
        // Review, landed and parked cards (TurnModel), the idea jar, memory tidy and show-once
        // drafts all run their no-tools turn through turn_once: the idea jar and the drafts by way
        // of turn_or_why, which is checked to call it
        for (path, sets, runs) in [
            ("src/server/dev/generate.rs", "opts.no_tools = true;", "turn_once("),
            ("src/server/idea_jar.rs", "opts.no_tools = true;", "turn_or_why("),
            ("src/server/memory_tidy.rs", "(opts.no_tools, opts.fresh_eyes, opts.error_result_fails) = (true, true, true);", "turn_once("),
            ("src/server/show_once/draft.rs", "opts.no_tools = true;", "turn_or_why("),
        ] {
            let text = source(path);
            assert!(text.contains(sets) && text.contains(runs), "{path} runs its no-tools turn through {runs}..)");
        }
        let profile_turn = source("src/server/profile_turn.rs");
        let (_, from) = profile_turn.split_once("async fn turn_or_why(").expect("turn_or_why is in profile_turn.rs");
        let (body, _) = from.split_once("\n}\n").expect("turn_or_why ends");
        assert!(body.contains("super::routes::turn_once(scope, bot, prompt, opts)"), "turn_or_why runs the caller's opts through turn_once");
        // The review card is told where it ran
        let generate = source("src/server/dev/generate.rs");
        assert!(generate.contains("opts.no_tools_ran = Some(self.ran.clone())"), "TurnModel collects ran_on");
        // The quiz judge drives its engine directly, so it climbs the same ladder itself
        let quiz = source("src/server/quizmaster_tools.rs");
        for step in ["no_tools::ladder(vec![None], wider, own,", "profile_turn::plan_no_tools(", "no_tools::next_after_refusal(", "no_tools::note_refusal("] {
            assert!(quiz.contains(step), "quiz judge: {step}");
        }
    }
}
