//! parked-task-moves-on-by-itself: a task that waits for a teammate's result starts once, and it no
//! longer takes a restart to go on after something it needs couldn't be read.

use crate::common::*;
use crate::waiting_hand_off_keeps_its_place_test::*;
use kwnt::db::threads::NewDelegation;
use kwnt::server::delegation;
use serde_json::json;

async fn add_bot(env: &Env, name: &str) -> String {
    let body = json!({"name": name, "title": "Growth Marketer", "persona_prompt": "", "soul": "", "avatar_sprite": "default", "driver_type": "cli", "preferred_model": "claude"});
    let (s, v) = call(&env.app, "POST", "/api/kwants", Some(body)).await;
    assert!(s.is_success(), "{s} {v}");
    v["id"].as_str().or(v["kwant"]["id"].as_str()).unwrap().to_string()
}

async fn quiet(env: &Env) {
    wait_for("every turn to end", || async { env.state.turns.active_turns().is_empty() }).await;
}

/// The lines in the lead's chat that contain `text`.
async fn lines(env: &Env, text: &str) -> usize {
    messages(env, &env.a).await.iter().filter(|m| m.text.contains(text)).count()
}

// --- Opened again: it waits for nothing any more ---

/// The first task failed, so the one behind it ended as "not started". The person retries both, and
/// the first one completes while the second still waits for its teammate to have room: that used to
/// start the second one again, beside its own retry.
#[tokio::test]
async fn a_retried_task_isnt_started_again_by_what_it_waited_for() {
    let env = setup().await;
    let other = add_bot(&env, "Numbers").await;
    let first = save(&env, NewDelegation { specialist_kwant_id: other, ..saved(&env, "Pmretry first", "First REPLYTAG:pmretryfirst") }).await;
    let second = parked_behind(&env, &first, "Pmretry second").await;
    assert!(env.state.db.finish_delegation(&first.id, "failed", Some("no luck"), None).await.unwrap());
    go_on(&env).await;
    let second = stored(&env, &second.id).await;
    assert_eq!(second.status, "failed", "it didn't start");

    env.state.turns.limiter.set_limits(1, 6);
    let busy = env.state.turns.limiter.try_acquire(&env.b).ok().expect("bot B's only place");
    assert!(delegation::carry_on(&env.state, &second).await);
    let first = stored(&env, &first.id).await;
    assert!(delegation::carry_on(&env.state, &first).await);
    completed(&env, &first).await;
    // Nothing of the first one runs any more, so it has let everything behind it go on
    wait_for("the first one's report", || async { !env.state.turns.has_job(&first.id) }).await;
    assert_eq!(stored(&env, &second.id).await.status, "queued", "bot B still has no room");
    drop(busy);

    completed(&env, &second).await;
    quiet(&env).await;
    let run = only_run("Pmretry second");
    assert!(run.contains("carry on from where you stopped") && !run.contains(WAITED), "it is the retry: {run}");
    assert_eq!(lines(&env, "starts on “Pmretry second” now").await, 0, "the chat doesn't start it a second time");
}

/// kwnt stops before a retried task got its turn: it runs after the restart. It used to end as "not
/// started" once more, because of the failed task it had waited for.
#[tokio::test]
async fn a_retried_task_still_runs_after_a_restart() {
    let env = setup().await;
    let first = save(&env, saved(&env, "Pmboot first", "First")).await;
    let second = parked_behind(&env, &first, "Pmboot second").await;
    assert!(env.state.db.finish_delegation(&first.id, "failed", Some("no luck"), None).await.unwrap());
    go_on(&env).await;
    assert_eq!(stored(&env, &second.id).await.status, "failed", "it didn't start");

    assert!(env.state.db.reopen_delegation(&second.id).await.unwrap());
    delegation::interrupt_open(&env.state).await;
    completed(&env, &second).await;
    only_run("Pmboot second");
    assert_eq!(lines(&env, "didn't start “Pmboot second”").await, 1, "only the first time");
}
