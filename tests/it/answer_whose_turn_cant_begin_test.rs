//! parked-task-says-when-it-cant-begin: the person answers a bot's question and the bot's turn can't
//! begin. The chat says so once, and a task that waited for the bot's result is told that the result is
//! from before the answer. What a task that hasn't started yet says is true for a failed save too.

use crate::common::*;
use crate::parked_task_moves_on_test::*;
use crate::waiting_hand_off_keeps_its_place_test::*;
use axum::http::StatusCode;
use chrono::{Duration, Utc};
use kwnt::db::questions::QuestionPlace;
use kwnt::db::threads::{Delegation, NewDelegation};
use kwnt::server::questions;
use serde_json::json;

const NOT_BEGUN: &str = "couldn't start on your answer";
const OLD_RESULT: &str = "It is from before the person's answer";

/// The lines in the chat or thread `id` that say an answer's turn couldn't begin.
pub(crate) async fn not_begun(env: &Env, id: &str) -> Vec<String> {
    let mut found = messages(env, id).await;
    found.retain(|m| m.sender_role == "system" && m.text.contains(NOT_BEGUN));
    found.into_iter().map(|m| m.text).collect()
}

/// Bot `id` can be read again, after [`garble_bot`] or [`break_list`].
async fn readable_again(env: &Env, id: &str, space: &str) {
    run_sql(env, &format!("UPDATE kwants SET title = 'Growth Marketer', space_id = '{space}' WHERE id = '{id}'")).await;
    assert!(env.state.db.get_kwant(id).await.is_ok());
}

/// Bot `id` can't be read and stays in its space's list, so no bot there can begin a turn.
async fn break_list(env: &Env, id: &str) {
    run_sql(env, &format!("UPDATE kwants SET title = x'ff' WHERE id = '{id}'")).await;
}

/// The waiting task `title` ran once with `old`, and both it and the chat know that `who` wrote it before
/// the person answered `question`.
async fn ran_with_the_old_result(env: &Env, d: &Delegation, old: &str, who: &str, question: &str) {
    ran_with(env, d, old).await;
    let run = only_run(&d.title);
    assert!(run.contains(&format!("{who}'s result, {WAITED}. {OLD_RESULT}: {who} asked them “{question}”")), "{run}");
    let started = format!("starts on “{}” now, with {who}'s result from before your answer.", d.title);
    assert_eq!(lines(env, &started).await, 1, "the chat says which result it is");
}

// --- The turn with the answer can't begin: the chat where it was asked says so, once ---

/// In a hand-off's thread, the bot that asked can't be read. The task that waits goes on once it can,
/// with the result there is.
#[tokio::test]
async fn a_thread_says_that_the_bot_couldnt_start_on_the_answer() {
    let env = setup().await;
    let other = add_bot(&env, "Numbers").await;
    let space = bot(&env, &other).await.space_id;
    let first = save(&env, NewDelegation { specialist_kwant_id: other.clone(), ..saved(&env, "Acthread first", "First") }).await;
    let second = parked_behind(&env, &first, "Acthread second").await;
    end_with(&env, &first, "The draft is ready.").await;
    let question = asked_in(&env, &first, &other).await;
    let (answer, go) = answer_that_takes_long(&env, &question, "Yes, use acthreadanswer").await;
    garble_bot(&env, &other).await;
    go.notify_one();
    assert!(answer.await.unwrap());

    let said = "Numbers couldn't start on your answer. Please write it here again.";
    assert_eq!(not_begun(&env, &first.thread_id).await, [said]);
    assert!(questions::answer_with(&env.state, &question, "Yes").await.is_none(), "it is answered");
    readable_again(&env, &other, &space).await;
    passes(&env.state, Utc::now(), 5).await;
    ran_with_the_old_result(&env, &second, "The draft is ready.", "Numbers", "May I push it?").await;
    assert!(!only_run("Acthread second").contains("acthreadanswer"), "the answer itself isn't passed on");
    assert_eq!(not_begun(&env, &first.thread_id).await, [said], "said once");
}

/// The same in the bot's own chat and in a channel, where the person has to name the bot.
#[tokio::test]
async fn a_chat_and_a_channel_say_that_the_bot_couldnt_start_on_the_answer() {
    let env = setup().await;
    let other = add_bot(&env, "Numbers").await;
    let (s, channel) = call(&env.app, "POST", "/api/channels", Some(json!({"name": "desk", "member_kwants": [env.a, other]}))).await;
    assert!(s.is_success(), "{s} {channel}");
    let channel = channel["id"].as_str().or(channel["channel"]["id"].as_str()).unwrap().to_string();
    let chat = QuestionPlace { kwant_id: other.clone(), direct_kwant_id: Some(other.clone()), ..Default::default() };
    let desk = QuestionPlace { kwant_id: other.clone(), channel_id: Some(channel.clone()), ..Default::default() };
    let in_chat = env.state.db.create_question(&chat, "Which region?", &[]).await.unwrap();
    let in_channel = env.state.db.create_question(&desk, "Which colour?", &[]).await.unwrap();
    garble_bot(&env, &other).await;

    for q in [&in_chat, &in_channel] {
        let (_, live) = questions::answer_with(&env.state, &q.id, "eu").await.expect("it was open");
        assert!(!live);
    }
    assert_eq!(not_begun(&env, &other).await, ["Numbers couldn't start on your answer. Please write it here again."]);
    let named = "Numbers couldn't start on your answer. Please write it here again, starting with @Numbers.";
    assert_eq!(not_begun(&env, &channel).await, [named]);
}

/// In a channel the line gives the @name that reaches the bot, not its name with a space in it. When not
/// even the name can be read, it still asks for one.
#[tokio::test]
async fn a_channel_gives_the_at_name_that_reaches_the_bot() {
    let env = setup().await;
    let other = add_bot(&env, "Shop helper").await;
    let (s, channel) = call(&env.app, "POST", "/api/channels", Some(json!({"name": "shop", "member_kwants": [env.a, other]}))).await;
    assert!(s.is_success(), "{s} {channel}");
    let channel = channel["id"].as_str().or(channel["channel"]["id"].as_str()).unwrap().to_string();
    let desk = QuestionPlace { kwant_id: other.clone(), channel_id: Some(channel.clone()), ..Default::default() };
    let first = env.state.db.create_question(&desk, "Which region?", &[]).await.unwrap();
    let second = env.state.db.create_question(&desk, "Which colour?", &[]).await.unwrap();

    garble_bot(&env, &other).await;
    assert!(questions::answer_with(&env.state, &first.id, "eu").await.is_some());
    let named = "Shop helper couldn't start on your answer. Please write it here again, starting with @ShopHelper.";
    assert_eq!(not_begun(&env, &channel).await, [named]);

    run_sql(&env, &format!("UPDATE kwants SET name = x'ff' WHERE id = '{other}'")).await;
    assert!(questions::answer_with(&env.state, &second.id, "blue").await.is_some());
    let unnamed = "The bot that asked couldn't start on your answer. Please write it here again, starting with that bot's @name.";
    assert_eq!(not_begun(&env, &channel).await, [named, unnamed]);
}

/// The bot can be read, but not the list of bots its turn needs: the same line, in a hand-off's thread and
/// in the bot's own chat.
#[tokio::test]
async fn it_is_said_too_when_the_turn_cant_be_prepared() {
    let env = setup().await;
    let other = add_bot(&env, "Numbers").await;
    let space = bot(&env, &other).await.space_id;
    let who = bot(&env, &env.b).await.name;
    let (first, second) = ended_with_one_waiting(&env, "Aclist", Some("The plan is ready.")).await;
    let in_thread = asked_in(&env, &first, &env.b).await;
    let chat = QuestionPlace { kwant_id: env.b.clone(), direct_kwant_id: Some(env.b.clone()), ..Default::default() };
    let in_chat = env.state.db.create_question(&chat, "Which region?", &[]).await.unwrap().id;
    break_list(&env, &other).await;
    assert!(env.state.db.get_kwant(&env.b).await.is_ok(), "the bot itself can be read");

    let said = format!("{who} couldn't start on your answer. Please write it here again.");
    for (question, place) in [(&in_thread, &first.thread_id), (&in_chat, &env.b)] {
        assert!(questions::answer_with(&env.state, question, "Yes").await.is_some());
        wait_for("the line", || async { !not_begun(&env, place).await.is_empty() }).await;
        assert_eq!(not_begun(&env, place).await, [said.as_str()]);
    }
    quiet(&env).await;
    never_ran("Aclist second");

    wait_for("the answer's job to end", || async { !env.state.turns.has_job(&first.id) }).await;
    readable_again(&env, &other, &space).await;
    passes(&env.state, Utc::now(), 5).await;
    ran_with_the_old_result(&env, &second, "The plan is ready.", &who, "May I push it?").await;
    assert_eq!(not_begun(&env, &first.thread_id).await.len(), 1, "said once");
}

// --- The task that waited isn't given the old result as the new one ---

/// kwnt stops between the answer and its turn: nothing is said in the thread, but the waiting task knows.
#[tokio::test]
async fn a_result_from_before_an_answer_that_was_cut_off_is_called_that() {
    let env = setup().await;
    let who = bot(&env, &env.b).await.name;
    let (first, second) = ended_with_one_waiting(&env, "Accut", Some("The plan is ready.")).await;
    let question = asked_in(&env, &first, &env.b).await;
    let (answer, _go) = answer_that_takes_long(&env, &question, "Yes").await;
    answer.abort();
    assert!(answer.await.is_err(), "it never got to the turn");
    go_on(&env).await;
    ran_with_the_old_result(&env, &second, "The plan is ready.", &who, "May I push it?").await;
}

/// The waiting task's bot is still on an older task of its own, so the result is kept with the waiting task
/// until that ends: it says there too that it is from before the answer.
#[tokio::test]
async fn an_old_result_kept_until_the_bots_own_task_ends_is_called_that() {
    let env = setup().await;
    let other = add_bot(&env, "Numbers").await;
    let who = bot(&env, &env.b).await.name;
    let (s, channel) = call(&env.app, "POST", "/api/channels", Some(json!({"name": "acown", "member_kwants": [env.a, env.b, other]}))).await;
    assert!(s.is_success(), "{s} {channel}");
    let channel = channel["id"].as_str().or(channel["channel"]["id"].as_str()).unwrap().to_string();
    let here = |title: &str, to: &str| NewDelegation {
        specialist_kwant_id: to.into(),
        origin_kwant_id: None,
        origin_channel_id: Some(channel.clone()),
        ..saved(&env, title, title)
    };
    let own = save(&env, here("Acown older", &other)).await;
    let first = save(&env, here("Acown first", &env.b)).await;
    let second = save(&env, here("Acown second", &other)).await;
    run_sql(&env, &format!("UPDATE delegations SET after_delegation_id = '{}' WHERE id = '{}'", first.id, second.id)).await;
    end_with(&env, &first, "The plan is ready.").await;
    let question = asked_in(&env, &first, &env.b).await;
    let (answer, _go) = answer_that_takes_long(&env, &question, "Yes").await;
    answer.abort();
    assert!(answer.await.is_err(), "it never got to the turn");
    passes(&env.state, Utc::now(), 5).await;

    let second = stored(&env, &second.id).await;
    assert_eq!((second.status.as_str(), &second.after_delegation_id), ("queued", &Some(own.id)), "it waits for the older task now");
    let kept = format!("{who}'s result, {WAITED}. {OLD_RESULT}: {who} asked them “May I push it?”");
    assert!(second.task.contains(&kept) && second.task.ends_with(":\nThe plan is ready."), "{}", second.task);
}

/// As before: the answer's turn runs, and the task starts once, with the new result.
#[tokio::test]
async fn a_normal_answer_still_starts_the_task_once_with_the_new_result() {
    let env = setup().await;
    let who = bot(&env, &env.b).await.name;
    let (first, second) = ended_with_one_waiting(&env, "Acnormal", Some("The push is held.")).await;
    let question = asked_in(&env, &first, &env.b).await;
    assert!(questions::answer_with(&env.state, &question, "Yes REPLYTAG:acnormalpushed").await.is_some());
    ran_with(&env, &second, "answer acnormalpushed").await;
    quiet(&env).await;
    passes(&env.state, Utc::now(), 5).await;
    quiet(&env).await;

    let run = only_run("Acnormal second");
    assert!(!run.contains("The push is held.") && !run.contains(OLD_RESULT), "{run}");
    assert_eq!(lines(&env, &format!("starts on “Acnormal second” now, with {who}'s result.")).await, 1);
    assert_eq!(lines(&env, "starts on “Acnormal second” now").await, 1);
    assert!(not_begun(&env, &first.thread_id).await.is_empty());
}

/// What the line asks for works: the answer written again in the thread reaches the bot, and the task that
/// waits starts with what the bot says to it.
#[tokio::test]
async fn an_answer_written_again_in_the_thread_gives_the_task_the_new_result() {
    let env = setup().await;
    let other = add_bot(&env, "Numbers").await;
    let space = bot(&env, &other).await.space_id;
    let (first, second) = ended_with_one_waiting(&env, "Acagain", Some("The push is held.")).await;
    let question = asked_in(&env, &first, &env.b).await;
    break_list(&env, &other).await;
    assert!(questions::answer_with(&env.state, &question, "Yes").await.is_some());
    wait_for("the answer's job to end", || async { !env.state.turns.has_job(&first.id) }).await;
    readable_again(&env, &other, &space).await;

    let again = json!({"thread_id": first.thread_id, "sender_id": "user", "prompt": "Yes REPLYTAG:acagainpushed"});
    let (s, v) = call(&env.app, "POST", "/api/chat/send", Some(again)).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    wait_reply(&env, &first.thread_id, "answer acagainpushed").await;
    quiet(&env).await;
    wait_for("its job to end", || async { !env.state.turns.has_job(&first.thread_id) }).await;
    passes(&env.state, Utc::now(), 5).await;
    ran_with(&env, &second, "answer acagainpushed").await;
    assert!(!only_run("Acagain second").contains(OLD_RESULT));
}

// --- "Hasn't started yet" is true when a save failed, not only a read ---

/// Saving that a waiting task starts fails from here on.
async fn refuse_starts(env: &Env) {
    let sql = "CREATE TRIGGER refuse_start BEFORE UPDATE OF after_delegation_id ON delegations \
               WHEN NEW.after_delegation_id IS NULL AND OLD.after_delegation_id IS NOT NULL \
               BEGIN SELECT RAISE(ABORT, 'disk full'); END";
    run_sql(env, sql).await;
}

#[tokio::test]
async fn the_chat_says_what_is_true_when_the_start_cant_be_saved() {
    let env = setup().await;
    let who = bot(&env, &env.b).await.name;
    let (_, second) = ended_with_one_waiting(&env, "Acsave", Some("The numbers are 42.")).await;
    refuse_starts(&env).await;
    let now = Utc::now();
    passes(&env.state, now, 20).await;
    never_ran("Acsave second");
    let said = format!(
        "{who} hasn't started “Acsave second” yet: kwant couldn't start it after {who}'s task ended. kwant keeps trying by itself."
    );
    assert_eq!(lines(&env, "hasn't started “Acsave second”").await, 1);
    assert_eq!(lines(&env, &said).await, 1);

    run_sql(&env, "DROP TRIGGER refuse_start").await;
    passes(&env.state, now + Duration::minutes(21), 40).await;
    ran_with(&env, &second, "The numbers are 42.").await;
}

#[tokio::test]
async fn the_lead_hears_what_is_true_when_the_start_cant_be_saved() {
    let env = setup().await;
    let first = save(&env, NewDelegation { continue_lead: true, ..saved(&env, "Aclead first", "First REPLYTAG:acleadfirst") }).await;
    parked_behind(&env, &first, "Aclead second").await;
    refuse_starts(&env).await;
    go_on(&env).await;
    completed(&env, &first).await;
    let heard = lead_heard_once(&env, "Aclead first").await;
    assert!(heard.contains("Not started yet") && heard.contains("“Aclead second”"), "{heard}");
    assert!(heard.contains("kwant couldn't start it yet and keeps trying by itself; it isn't waiting for the person"), "{heard}");
}
