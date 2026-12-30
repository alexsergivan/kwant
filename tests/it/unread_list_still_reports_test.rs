//! lead-resumes-when-the-list-cant-be-read: the last teammate of a batch ended while the list of the
//! lead's hand-offs couldn't be read, and nobody told the lead. A row whose `error` isn't text stands
//! in for that: reading any list it is in is an error, reading another hand-off by its id works.

use crate::common::*;
use crate::waiting_hand_off_keeps_its_place_test::*;
use kwnt::db::continuity::RunningTurn;
use kwnt::db::threads::{Delegation, NewDelegation};
use kwnt::server::delegation;
use serde_json::json;
use std::time::Duration;

async fn add_bot(env: &Env, name: &str) -> String {
    let body = json!({"name": name, "title": "Growth Marketer", "persona_prompt": "", "soul": "", "avatar_sprite": "default", "driver_type": "cli", "preferred_model": "claude"});
    let (s, v) = call(&env.app, "POST", "/api/kwants", Some(body)).await;
    assert!(s.is_success(), "{s} {v}");
    v["id"].as_str().or(v["kwant"]["id"].as_str()).unwrap().to_string()
}

/// An old hand-off of bot A that ended long ago and whose result it didn't want, in the chat of
/// `like`. From here on it can't be read, and no list it is in.
async fn unreadable(env: &Env, like: NewDelegation) -> Delegation {
    let d = save(env, like).await;
    assert!(env.state.db.finish_delegation(&d.id, "completed", None, None).await.unwrap());
    run_sql(env, &format!("UPDATE delegations SET error = x'ff' WHERE id = '{}'", d.id)).await;
    assert!(env.state.db.list_delegations(Some(&env.a), None, 50).await.is_err(), "the lead's hand-offs can't be read");
    d
}

async fn mend(env: &Env) {
    run_sql(env, "UPDATE delegations SET error = NULL WHERE error = x'ff'").await;
    assert!(env.state.db.list_delegations(Some(&env.a), None, 50).await.is_ok(), "the lead's hand-offs can be read");
}

/// The lead's turns that quote the result of the hand-off `title`.
fn told(title: &str) -> Vec<String> {
    let mut turns = invocations_with(title);
    turns.retain(|p| p.lines().any(|l| l.starts_with("### ") && l.ends_with(&format!("“{title}”"))));
    turns
}

/// The one turn in which the lead gets the result of `title`; a second one would have begun by the end.
async fn told_once(env: &Env, title: &str) -> String {
    wait_for(&format!("the lead to hear of “{title}”"), || async { !told(title).is_empty() }).await;
    rest(env, 1_000).await;
    let mut turns = told(title);
    assert_eq!(turns.len(), 1, "the lead hears of “{title}” once: {turns:?}");
    turns.remove(0)
}

/// No turn runs, and what began in the next `ms` has ended too. One that waits for a place may stay.
async fn rest(env: &Env, ms: u64) {
    let idle = || async { env.state.turns.active_turns().iter().all(|t| t.state == "queued") };
    wait_for("every turn to end", idle).await;
    tokio::time::sleep(Duration::from_millis(ms)).await;
    wait_for("every turn to end", idle).await;
}

/// A hand-off whose result bot A wants, from its own chat, started in its turn `turn`.
async fn start(env: &Env, title: &str, task: &str, to: &str, turn: &str) -> Delegation {
    let mut req = request(env, title, task).await;
    req.specialist = bot(env, to).await;
    req.continue_lead = true;
    req.lead_turn = Some(turn.into());
    delegation::start(&env.state, req).await.unwrap()
}

/// One that ended with bot B's answer `text` and waits for the others of `turn`.
async fn ended_in(env: &Env, title: &str, text: &str, turn: &str) -> Delegation {
    let d = save(env, NewDelegation { continue_lead: true, ..saved(env, title, "Do it") }).await;
    env.state.db.set_delegation_lead_turn(&d.id, turn).await.unwrap();
    end_with(env, &d, text).await;
    d
}

#[tokio::test]
async fn a_damaged_hand_off_of_another_chat_doesnt_keep_the_lead_quiet_here() {
    let env = setup().await;
    let elsewhere = save(&env, saved(&env, "Ulother anchor", "Anchor")).await;
    assert!(env.state.db.finish_delegation(&elsewhere.id, "completed", None, None).await.unwrap());
    unreadable(&env, NewDelegation { origin_kwant_id: None, origin_thread_id: Some(elsewhere.thread_id.clone()), ..saved(&env, "Ulother old", "Old") }).await;
    ended_in(&env, "Ulother text", "The text is ready.", "ulother-turn").await;
    let second = start(&env, "Ulother picture", "Draw it REPLYTAG:ulotherpicture", &env.b, "ulother-turn").await;

    completed(&env, &second).await;
    let heard = told_once(&env, "Ulother picture").await;
    assert!(heard.contains("answer ulotherpicture"), "{heard}");
    assert_eq!(told("Ulother text"), [heard], "both results in one turn");
}

#[tokio::test]
async fn a_list_unread_at_first_is_read_again_and_every_result_told_once() {
    let env = setup().await;
    unreadable(&env, saved(&env, "Ulonce old", "Old")).await;
    ended_in(&env, "Ulonce text", "The text is ready.", "ulonce-turn").await;
    let second = start(&env, "Ulonce picture", "Draw it REPLYTAG:uloncepicture", &env.b, "ulonce-turn").await;
    completed(&env, &second).await;
    tokio::time::sleep(Duration::from_millis(700)).await;
    mend(&env).await;

    let heard = told_once(&env, "Ulonce picture").await;
    assert!(heard.contains("answer uloncepicture"), "{heard}");
    assert_eq!(told("Ulonce text"), [heard], "both results in one turn");
}

#[tokio::test]
async fn a_result_is_told_alone_when_the_list_cant_be_read_and_not_again_later() {
    let env = setup().await;
    let slow = add_bot(&env, "Slowmate").await;
    env.state.turns.limiter.set_limits(1, 6);
    let busy = env.state.turns.limiter.try_acquire(&slow).ok().expect("Slowmate's only place");
    unreadable(&env, saved(&env, "Ulalone old", "Old")).await;
    let second = start(&env, "Ulalone picture", "Draw it REPLYTAG:ulalonepicture", &slow, "ulalone-turn").await;
    start(&env, "Ulalone text", "Write it REPLYTAG:ulalonetext", &env.b, "ulalone-turn").await;

    let alone = told_once(&env, "Ulalone text").await;
    assert!(alone.contains("answer ulalonetext"), "{alone}");
    assert!(told("Ulalone picture").is_empty(), "the other one still runs");

    // Readable again when the next one ends: the lead gets that one only
    mend(&env).await;
    drop(busy);
    completed(&env, &second).await;
    let heard = told_once(&env, "Ulalone picture").await;
    assert!(heard.contains("answer ulalonepicture"), "{heard}");
    assert_eq!(told("Ulalone text"), [alone], "the first result isn't told again");
}

/// The first one ended while the second still ran, so the second was to report both; by then the list
/// can't be read any more.
#[tokio::test]
async fn a_result_that_waited_for_the_last_teammate_isnt_lost_with_the_list() {
    let env = setup().await;
    let slow = add_bot(&env, "Slowmate").await;
    env.state.turns.limiter.set_limits(1, 6);
    let busy = env.state.turns.limiter.try_acquire(&slow).ok().expect("Slowmate's only place");
    start(&env, "Ulwaited picture", "Draw it REPLYTAG:ulwaitedpicture", &slow, "ulwaited-turn").await;
    let first = start(&env, "Ulwaited text", "Write it REPLYTAG:ulwaitedtext", &env.b, "ulwaited-turn").await;
    completed(&env, &first).await;
    rest(&env, 1_000).await;
    assert!(told("Ulwaited text").is_empty(), "it waits for the other one");

    unreadable(&env, saved(&env, "Ulwaited old", "Old")).await;
    drop(busy);
    let heard = told_once(&env, "Ulwaited picture").await;
    assert!(heard.contains("answer ulwaitedpicture"), "{heard}");
    assert_eq!(told("Ulwaited text"), [heard], "both results in one turn");
}

#[tokio::test]
async fn a_stopped_hand_off_doesnt_resume_the_lead_when_the_list_cant_be_read() {
    let env = setup().await;
    env.state.turns.limiter.set_limits(1, 6);
    let _busy = env.state.turns.limiter.try_acquire(&env.b).ok().expect("bot B's only place");
    unreadable(&env, saved(&env, "Ulstopped old", "Old")).await;
    let d = start(&env, "Ulstopped text", "Write it", &env.b, "ulstopped-turn").await;
    // Nothing when the stopped turn's own end was saved first; either way the hand-off is stopped now
    delegation::cancel(&env.state, &d.id).await;
    assert_eq!(stored(&env, &d.id).await.status, "cancelled", "the stop is saved");
    // Longer than the list is tried again
    rest(&env, 4_500).await;
    assert_eq!(stored(&env, &d.id).await.status, "cancelled", "and stays");
    assert!(told("Ulstopped text").is_empty(), "a stop doesn't resume the lead");
}

#[tokio::test]
async fn what_a_cut_short_turn_held_is_told_after_a_restart_with_an_unread_list() {
    let env = setup().await;
    unreadable(&env, saved(&env, "Ulrestart old", "Old")).await;
    ended_in(&env, "Ulrestart text", "The text is ready.", "ulrestart-turn").await;
    ended_in(&env, "Ulrestart picture", "The picture is ready.", "ulrestart-turn").await;
    let turn = RunningTurn { turn_id: "ulrestart-turn".into(), kwant_id: env.a.clone(), ..Default::default() };
    delegation::release_cut_short(&env.state, &[turn]).await;
    tokio::time::sleep(Duration::from_millis(700)).await;
    mend(&env).await;

    let heard = told_once(&env, "Ulrestart text").await;
    assert!(heard.contains("The text is ready.") && heard.contains("The picture is ready."), "{heard}");
    assert_eq!(told("Ulrestart picture"), [heard], "both results in one turn");
}

// --- not in the red proof: it calls the new reads ---

#[tokio::test]
async fn a_chats_hand_offs_are_read_without_the_other_chats() {
    let env = setup().await;
    let db = &env.state.db;
    let own = save(&env, saved(&env, "Ulread own", "Own")).await;
    let nowhere = save(&env, NewDelegation { origin_kwant_id: None, ..saved(&env, "Ulread nowhere", "Nowhere") }).await;
    let thread = Some(own.thread_id.clone());
    let theirs = save(&env, NewDelegation { origin_kwant_id: None, origin_thread_id: thread.clone(), ..saved(&env, "Ulread thread", "Thread") }).await;
    let other_lead = NewDelegation { lead_kwant_id: env.b.clone(), specialist_kwant_id: env.a.clone(), origin_kwant_id: None, origin_thread_id: thread, ..saved(&env, "Ulread lead", "Lead") };
    let other_lead = save(&env, other_lead).await;
    let ids = |all: Vec<Delegation>| all.into_iter().map(|d| d.id).collect::<Vec<_>>();

    // One that names no chat goes to its lead's own; newest first
    assert_eq!(ids(db.list_delegations_from(&env.a, Some(&env.a), 50).await.unwrap()), [nowhere.id.clone(), own.id.clone()]);
    assert_eq!(ids(db.list_delegations_from(&env.a, Some(&env.a), 1).await.unwrap()), [nowhere.id]);
    assert_eq!(ids(db.list_delegations_from(&own.thread_id, None, 50).await.unwrap()), [other_lead.id, theirs.id.clone()]);
    assert_eq!(ids(db.list_delegations_from(&own.thread_id, Some(&env.a), 50).await.unwrap()), std::slice::from_ref(&theirs.id));

    for d in [&own, &theirs] {
        db.set_delegation_lead_turn(&d.id, "ulread-turn").await.unwrap();
    }
    assert!(db.finish_delegation(&theirs.id, "completed", None, None).await.unwrap());
    run_sql(&env, &format!("UPDATE delegations SET error = x'ff' WHERE id = '{}'", theirs.id)).await;
    assert_eq!(db.list_ended_ids_for_turn("ulread-turn").await.unwrap(), [theirs.id], "ended ones only, also an unreadable one");
    assert!(db.list_delegations_from(&own.thread_id, None, 50).await.is_err(), "its own chat's list can't be read");
    assert_eq!(db.list_delegations_from(&env.a, Some(&env.a), 50).await.unwrap().len(), 2, "another chat's can");
}
