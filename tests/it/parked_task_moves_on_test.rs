//! parked-task-moves-on-by-itself: a task that waits for a teammate's result starts once, and it no
//! longer takes a restart to go on after something it needs couldn't be read.

use crate::common::*;
use crate::waiting_hand_off_keeps_its_place_test::*;
use chrono::{DateTime, Duration, Utc};
use kwnt::db::questions::QuestionPlace;
use kwnt::db::threads::{Delegation, NewDelegation};
use kwnt::server::{delegation, questions, AppState};
use kwnt::tools::ToolRunner;
use serde_json::json;

pub(crate) async fn add_bot(env: &Env, name: &str) -> String {
    let body = json!({"name": name, "title": "Growth Marketer", "persona_prompt": "", "soul": "", "avatar_sprite": "default", "driver_type": "cli", "preferred_model": "claude"});
    let (s, v) = call(&env.app, "POST", "/api/kwants", Some(body)).await;
    assert!(s.is_success(), "{s} {v}");
    v["id"].as_str().or(v["kwant"]["id"].as_str()).unwrap().to_string()
}

pub(crate) async fn quiet(env: &Env) {
    wait_for("every turn to end", || async { env.state.turns.active_turns().is_empty() }).await;
}

/// The lines in the lead's chat that contain `text`.
pub(crate) async fn lines(env: &Env, text: &str) -> usize {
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
pub(crate) async fn passes(state: &AppState, from: DateTime<Utc>, minutes: i64) {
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
pub(crate) async fn garble_bot(env: &Env, id: &str) {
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

pub(crate) fn never_ran(title: &str) {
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
    assert_eq!(second.error.as_deref(), Some("not started: the task it waited for no longer exists. If you still need it, ask for it again"));
    let said: Vec<String> = messages(&env, &env.a).await.into_iter().map(|m| m.text).filter(|t| t.contains("didn't start “Pmgone second”")).collect();
    assert_eq!(said.len(), 1, "{said:?}");
    assert!(said[0].ends_with("“Pmgone second”: the task it waited for no longer exists. If you still need it, ask for it again."), "one full stop: {said:?}");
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

// --- The person's answer is on its way: the pass keeps away until its turn has begun ---

/// Bot `by` asked the person `first`'s question, and nobody has answered it yet.
pub(crate) async fn asked_in(env: &Env, first: &Delegation, by: &str) -> String {
    let place = QuestionPlace { kwant_id: by.into(), thread_id: Some(first.thread_id.clone()), ..Default::default() };
    env.state.db.create_question(&place, "May I push it?", &[]).await.unwrap().id
}

/// Answers question `id` up to the moment its answer is saved: what comes next there, a push the yes
/// lets go, can take minutes. Go on with the returned `Notify`.
pub(crate) async fn answer_that_takes_long(env: &Env, id: &str, text: &str) -> (tokio::task::JoinHandle<bool>, std::sync::Arc<tokio::sync::Notify>) {
    let (reached, go) = delegation::pause_release(id);
    let (state, id, text) = (env.state.clone(), id.to_string(), text.to_string());
    let answer = tokio::spawn(async move { questions::answer_with(&state, &id, &text).await.is_some() });
    tokio::time::timeout(std::time::Duration::from_secs(30), reached.notified()).await.expect("the answer is saved");
    (answer, go)
}

/// Nothing but the answer that is on its way keeps the pass from letting go on what waits for `first`.
async fn only_the_answer_holds(env: &Env, first: &Delegation) {
    assert!(env.state.db.list_questions(Some("open"), Some(&first.thread_id), None).await.unwrap().is_empty(), "the question is closed");
    assert!(!env.state.turns.has_job(&first.id) && !env.state.turns.has_job(&first.thread_id), "its turn hasn't begun");
    let over = env.state.db.list_ended_waits(Utc::now()).await.unwrap();
    assert!(over.iter().any(|(id, _)| id == &first.id), "the pass finds what waits for it: {over:?}");
}

/// The question is closed and the push its yes let go takes five minutes: the waiting task starts
/// after the answer's turn, with the new result. It would start with the old one after a minute.
#[tokio::test]
async fn a_task_doesnt_start_with_the_old_result_while_the_answer_is_on_its_way() {
    let env = setup().await;
    let (first, second) = ended_with_one_waiting(&env, "Pmslow", Some("The push is held.")).await;
    let question = asked_in(&env, &first, &env.b).await;
    let (answer, go) = answer_that_takes_long(&env, &question, "Yes REPLYTAG:pmslowpushed").await;
    only_the_answer_holds(&env, &first).await;
    passes(&env.state, Utc::now(), 5).await;
    assert!(waits(&env, &second).await, "the answer's turn hasn't begun yet");
    never_ran("Pmslow second");
    assert_eq!(lines(&env, "hasn't started “Pmslow second”").await, 0, "and nothing went wrong");

    go.notify_one();
    assert!(answer.await.unwrap());
    ran_with(&env, &second, "answer pmslowpushed").await;
    quiet(&env).await;
    assert!(!only_run("Pmslow second").contains("The push is held."), "not with the old result");
    assert_eq!(lines(&env, "starts on “Pmslow second” now").await, 1);
}

/// The step in between is cut off, or the answer's turn can't begin: the task isn't held for good.
#[tokio::test]
async fn a_task_isnt_held_for_good_when_the_answers_turn_never_begins() {
    let env = setup().await;
    let other = add_bot(&env, "Numbers").await;

    let (first, second) = ended_with_one_waiting(&env, "Pmcut", Some("The plan is ready.")).await;
    let question = asked_in(&env, &first, &env.b).await;
    let (answer, _go) = answer_that_takes_long(&env, &question, "Yes").await;
    only_the_answer_holds(&env, &first).await;
    answer.abort();
    assert!(answer.await.is_err(), "it never got to the turn");
    assert!(!env.state.questions.is_being_answered(&first.thread_id));
    let now = Utc::now();
    passes(&env.state, now, 2).await;
    ran_with(&env, &second, "The plan is ready.").await;

    let first = save(&env, NewDelegation { specialist_kwant_id: other.clone(), ..saved(&env, "Pmnoturn first", "First") }).await;
    let second = parked_behind(&env, &first, "Pmnoturn second").await;
    end_with(&env, &first, "The draft is ready.").await;
    let question = asked_in(&env, &first, &other).await;
    let (answer, go) = answer_that_takes_long(&env, &question, "Yes").await;
    only_the_answer_holds(&env, &first).await;
    garble_bot(&env, &other).await;
    go.notify_one();
    assert!(answer.await.unwrap());
    assert!(!env.state.questions.is_being_answered(&first.thread_id) && !env.state.turns.has_job(&first.thread_id));
    passes(&env.state, now + Duration::minutes(10), 2).await;
    ran_with(&env, &second, "The draft is ready.").await;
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
