//! parked-task-moves-on-by-itself: a task that waits for a teammate's result starts once, and it no
//! longer takes a restart to go on after something it needs couldn't be read.

use crate::common::*;
use crate::waiting_hand_off_keeps_its_place_test::*;
use chrono::{DateTime, Duration, Utc};
use kwnt::db::questions::QuestionPlace;
use kwnt::db::threads::{Delegation, NewDelegation};
use kwnt::server::{delegation, AppState};
use kwnt::tools::ToolRunner;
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

// --- What it needs couldn't be read when the awaited one ended: it goes on by itself ---

/// The scheduler's passes from `from` on, one every half minute for `minutes`, as kwnt makes them.
async fn passes(state: &AppState, from: DateTime<Utc>, minutes: i64) {
    for half in 0..=minutes * 2 {
        delegation::follow_ups(state, from + Duration::seconds(half * 30)).await;
    }
}

/// Reading what bot B wrote for `d` is an error from here on, or works again.
async fn result_readable(env: &Env, d: &Delegation, readable: bool) {
    let value = if readable { "NULL" } else { "x'ff'" };
    run_sql(env, &format!("UPDATE messages SET reasoning_content = {value} WHERE thread_id = '{}'", d.thread_id)).await;
    assert_eq!(env.state.db.list_messages(&d.thread_id, 100).await.is_ok(), readable);
}

/// Reading bot `id` is an error from here on. Out of the space's list too: no bot of a space has a
/// turn while that list can't be read.
async fn garble_bot(env: &Env, id: &str) {
    run_sql(env, &format!("UPDATE kwants SET title = x'ff', space_id = 'elsewhere' WHERE id = '{id}'")).await;
    assert!(env.state.db.get_kwant(id).await.is_err(), "the bot can't be read");
}

/// The hand-off `title` for bot `to`, parked behind `after`.
async fn parked_for(env: &Env, after: &Delegation, title: &str, to: &str) -> Delegation {
    let mut req = request(env, title, &format!("Go on with {title} REPLYTAG:ewgoeson")).await;
    req.specialist = bot(env, to).await;
    req.after = Some(after.id.clone());
    let d = delegation::start(&env.state, req).await.unwrap();
    assert_eq!(d.after_delegation_id.as_ref(), Some(&after.id), "{title} waits");
    d
}

async fn waits(env: &Env, d: &Delegation) -> bool {
    let d = stored(env, &d.id).await;
    d.status == "queued" && d.after_delegation_id.is_some()
}

fn never_ran(title: &str) {
    assert!(invocations_with(&format!("Task: {title}\n")).is_empty(), "“{title}” never runs");
}

/// It used to take a restart.
#[tokio::test]
async fn a_waiting_task_goes_on_by_itself_once_it_can_be_read() {
    let env = setup().await;
    let (first, second) = ended_with_one_waiting(&env, "Pmself", Some("The numbers are 42.")).await;
    result_readable(&env, &first, false).await;
    go_on(&env).await;
    let now = Utc::now();
    passes(&env.state, now, 2).await;
    assert!(waits(&env, &second).await, "it can't be read yet");
    assert!(env.state.turns.active_turns().is_empty(), "nobody has a turn");

    result_readable(&env, &first, true).await;
    passes(&env.state, now + Duration::minutes(3), 5).await;
    ran_with(&env, &second, "The numbers are 42.").await;
    quiet(&env).await;
    assert_eq!(lines(&env, "starts on “Pmself second” now").await, 1);
}

/// What it waited for is gone, with the bot that had it: nothing can let it go on any more. It used
/// to wait for ever, over restarts too.
#[tokio::test]
async fn a_task_whose_awaited_one_is_gone_ends_with_a_reason() {
    let env = setup().await;
    let (first, second) = ended_with_one_waiting(&env, "Pmgone", Some("Done.")).await;
    let third = parked_behind(&env, &second, "Pmgone third").await;
    run_sql(&env, &format!("DELETE FROM delegations WHERE id = '{}'", first.id)).await;
    passes(&env.state, Utc::now(), 5).await;

    let (second, third) = (stored(&env, &second.id).await, stored(&env, &third.id).await);
    assert_eq!((second.status.as_str(), third.status.as_str()), ("failed", "failed"));
    assert_eq!(second.error.as_deref(), Some("not started: the task it waited for no longer exists"));
    assert_eq!(lines(&env, "didn't start “Pmgone second”: the task it waited for no longer exists").await, 1);
    assert_eq!(lines(&env, "didn't start “Pmgone third”").await, 1, "the one behind it doesn't wait for ever either");
    never_ran("Pmgone second");
}

/// The lead hears that a task still waits, and no longer that it waits for an answer nobody was
/// asked for.
#[tokio::test]
async fn the_lead_isnt_told_of_an_answer_when_nothing_was_asked() {
    let env = setup().await;
    let other = add_bot(&env, "Numbers").await;
    let first = save(&env, NewDelegation { continue_lead: true, ..saved(&env, "Pmlead first", "First REPLYTAG:pmleadfirst") }).await;
    let second = parked_for(&env, &first, "Pmlead second", &other).await;
    garble_bot(&env, &other).await;

    go_on(&env).await;
    completed(&env, &first).await;
    let heard = lead_heard_once(&env, "Pmlead first").await;
    assert!(heard.contains("Not started yet") && heard.contains("“Pmlead second”"), "it hears what still waits: {heard}");
    assert!(!heard.contains("has the person's answer"), "nobody asked the person anything: {heard}");
    assert!(waits(&env, &second).await);
}

/// The chat hears it once, however long it goes on, and not again after a restart.
#[tokio::test]
async fn the_chat_hears_once_that_a_task_still_waits() {
    let env = setup().await;
    let (first, second) = ended_with_one_waiting(&env, "Pmonce", Some("The numbers are 42.")).await;
    result_readable(&env, &first, false).await;
    let now = Utc::now();
    let said = "hasn't started “Pmonce second”";
    passes(&env.state, now, 2).await;
    assert_eq!(lines(&env, said).await, 0, "not at the first failed try");
    passes(&env.state, now + Duration::minutes(3), 60).await;
    assert_eq!(lines(&env, said).await, 1);

    let config = env.state.config.clone();
    let tools = ToolRunner::new(env.tmp.path().join("data/workspace"));
    let restarted = AppState::new(config, env.state.db.clone(), tools, env.state.broker.clone(), env.state.router.clone());
    passes(&restarted, now + Duration::minutes(64), 60).await;
    assert_eq!(lines(&env, said).await, 1, "said once, also over a restart");
    assert_eq!(lines(&env, "database").await, 0, "in plain words");
    assert!(waits(&env, &second).await, "it still waits");
}

/// The row of one of three waiting tasks can't be read: the other two start.
#[tokio::test]
async fn a_waiting_task_that_cant_be_read_doesnt_hold_the_others() {
    let env = setup().await;
    let (first, one) = ended_with_one_waiting(&env, "Pmrow", Some("The plan is ready.")).await;
    // Parked behind it as if they had been handed on before it ended
    run_sql(&env, &format!("UPDATE delegations SET status = 'running' WHERE id = '{}'", first.id)).await;
    let two = parked_behind(&env, &first, "Pmrow middle").await;
    let three = parked_behind(&env, &first, "Pmrow third").await;
    run_sql(&env, &format!("UPDATE delegations SET status = 'completed' WHERE id = '{}'", first.id)).await;
    run_sql(&env, &format!("UPDATE delegations SET error = x'ff' WHERE id = '{}'", two.id)).await;

    let now = Utc::now();
    passes(&env.state, now, 2).await;
    ran_with(&env, &one, "The plan is ready.").await;
    ran_with(&env, &three, "The plan is ready.").await;
    never_ran("Pmrow middle");

    run_sql(&env, &format!("UPDATE delegations SET error = NULL WHERE id = '{}'", two.id)).await;
    passes(&env.state, now + Duration::minutes(3), 5).await;
    ran_with(&env, &two, "The plan is ready.").await;
}

// --- What already held, and still does with the passes ---

/// It waits for the person: the chat said so when the awaited one ended, and says no more.
#[tokio::test]
async fn a_task_that_waits_for_an_answer_gets_no_second_line() {
    let env = setup().await;
    let (first, second) = ended_with_one_waiting(&env, "Pmasked", Some("I asked which region.")).await;
    let place = QuestionPlace { kwant_id: env.b.clone(), thread_id: Some(first.thread_id.clone()), ..Default::default() };
    env.state.db.create_question(&place, "Which region?", &[]).await.unwrap();
    go_on(&env).await;
    assert_eq!(lines(&env, "hasn't started “Pmasked second”").await, 1, "the chat says what it waits for");
    let before = messages(&env, &env.a).await.len();
    passes(&env.state, Utc::now(), 60).await;
    assert_eq!(messages(&env, &env.a).await.len(), before, "no other line");
    assert!(waits(&env, &second).await);
}

#[tokio::test]
async fn passes_at_once_start_a_task_once() {
    let env = setup().await;
    let (_, second) = ended_with_one_waiting(&env, "Pmtwice", Some("The draft is ready.")).await;
    let now = Utc::now();
    delegation::follow_ups(&env.state, now).await;
    let later = now + Duration::minutes(2);
    tokio::join!(
        delegation::follow_ups(&env.state, later),
        delegation::follow_ups(&env.state, later),
        delegation::follow_ups(&env.state, later + Duration::minutes(2)),
    );
    if waits(&env, &second).await {
        go_on(&env).await;
    }
    ran_with(&env, &second, "The draft is ready.").await;
    quiet(&env).await;
    only_run("Pmtwice second");
    assert_eq!(lines(&env, "starts on “Pmtwice second” now").await, 1);
}

/// Only the middle one's bot can't be read: the first and the third start, it stays waiting.
#[tokio::test]
async fn one_of_three_that_cant_start_doesnt_hold_the_others() {
    let env = setup().await;
    let other = add_bot(&env, "Numbers").await;
    let first = save(&env, saved(&env, "Pmthree first", "First")).await;
    let one = parked_behind(&env, &first, "Pmthree one").await;
    let two = parked_for(&env, &first, "Pmthree two", &other).await;
    let three = parked_behind(&env, &first, "Pmthree three").await;
    end_with(&env, &first, "The plan is ready.").await;
    garble_bot(&env, &other).await;
    go_on(&env).await;
    passes(&env.state, Utc::now(), 5).await;
    ran_with(&env, &one, "The plan is ready.").await;
    ran_with(&env, &three, "The plan is ready.").await;
    assert!(waits(&env, &two).await);
    never_ran("Pmthree two");
}

/// Stopped by the person or by its lead, a waiting task ends and no pass brings it back.
#[tokio::test]
async fn a_stopped_waiting_task_stays_stopped() {
    let env = setup().await;
    let (first, second) = ended_with_one_waiting(&env, "Pmstop", Some("Done.")).await;
    let (other, by_lead) = ended_with_one_waiting(&env, "Pmleadstop", Some("Done.")).await;
    for d in [&first, &other] {
        result_readable(&env, d, false).await;
    }
    let now = Utc::now();
    passes(&env.state, now, 2).await;
    assert!(delegation::cancel(&env.state, &second.id).await.is_some());
    let scope = kwnt::server::continuity::SelfScope { kwant_id: env.a.clone(), ..Default::default() };
    let (said, refused) = delegation::tool_cancel(&env.state, &scope, &json!({"id": by_lead.id})).await;
    assert!(!refused, "{said}");

    for d in [&first, &other] {
        result_readable(&env, d, true).await;
    }
    passes(&env.state, now + Duration::minutes(3), 60).await;
    quiet(&env).await;
    for d in [&second, &by_lead] {
        assert_eq!(stored(&env, &d.id).await.status, "cancelled", "“{}”", d.title);
        never_ran(&d.title);
    }
}
