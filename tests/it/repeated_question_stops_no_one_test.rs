//! a-repeated-question-stops-no-one: a teammate finishes its part and ends the report with a question
//! to the person. The task that waited for that result ended as failed, although the work was there.
//! It now starts with the result and is told the question. Only a reply that is hardly more than the
//! question still ends it, and its card then says that it never started, not that its checks failed.

use crate::common::*;
use crate::hand_off_waits_for_your_step_test::board;
use crate::parked_task_moves_on_test::*;
use crate::waiting_hand_off_keeps_its_place_test::*;
use kwnt::db::threads::Delegation;
use kwnt::server::delegation;

/// What the task that starts reads about the question.
const ENDED_ASKING: &str = "ended it with a question to the person";
const QUESTION: &str = "**Still open for you:** may I order the new signs from the printer (about 40 euros)?";

/// A finished report whose last line is `last`.
fn report(last: &str) -> String {
    let done = "The opening hours are changed on all five pages, and the map shows the new entrance. ".repeat(5);
    format!("The shop pages are done.\n\n{done}\n\n{last}")
}

/// The report of the case: its last line asks, and says what holds until the answer.
fn asking() -> String {
    report(&format!("{QUESTION} Until then, the old ones stay up."))
}

async fn waits(env: &Env, d: &Delegation) -> bool {
    let d = stored(env, &d.id).await;
    d.status == "queued" && d.after_delegation_id.is_some()
}

/// The whole way: one lead turn hands out both steps, the second behind the first.
#[tokio::test]
async fn a_finished_step_that_ends_with_a_question_lets_the_next_one_start() {
    let env = setup().await;
    let builder = add_bot(&env, "Builder").await;
    let mut req = request(&env, "Rqreplay pages", &format!("Change the pages HANGONCE:rqreplay:1500 {}", reply_once_marker(&asking()))).await;
    req.specialist = bot(&env, &builder).await;
    req.continue_lead = true;
    req.lead_turn = Some("rqreplay-turn".into());
    let first = delegation::start(&env.state, req).await.unwrap();
    let mut req = request(&env, "Rqreplay list", "Write the price list, order no signs REPLYTAG:rqreplaylist").await;
    req.continue_lead = true;
    req.lead_turn = Some("rqreplay-turn".into());
    req.after = Some(first.id.clone());
    let second = delegation::start(&env.state, req).await.unwrap();
    assert!(waits(&env, &second).await, "it waits for the first one");

    ran_with(&env, &second, "The shop pages are done.").await;
    let run = only_run("Rqreplay list");
    assert!(run.contains(&format!("Builder's result, {WAITED}. Builder {ENDED_ASKING}: “{QUESTION}”. It may still be open.")), "{run}");
    assert!(run.contains("Don't do what the question asks about until the person has said yes"), "{run}");
    assert!(run.contains("The result:\nThe shop pages are done."), "{run}");

    let heard = lead_heard_once(&env, "Rqreplay").await;
    assert!(heard.contains("The shop pages are done.") && heard.contains("answer rqreplaylist"), "both results in one turn: {heard}");
    assert_eq!(stored(&env, &first.id).await.status, "completed");
    assert_eq!(lines(&env, "starts on “Rqreplay list” now, with Builder's result.").await, 1);
    assert_eq!(lines(&env, "didn't start").await, 0, "nothing ends as failed");
}

/// The next step behind that one gets its result too, and not the question again.
#[tokio::test]
async fn a_question_at_the_end_doesnt_stop_the_steps_after_the_next_one() {
    let env = setup().await;
    let (_, second) = ended_with_one_waiting(&env, "Rqchain", Some(&asking())).await;
    let third = parked_behind(&env, &second, "Rqchain third").await;
    go_on(&env).await;
    ran_with(&env, &second, "The shop pages are done.").await;
    ran_with(&env, &third, "answer ewgoeson").await;
    assert!(only_run("Rqchain second").contains(ENDED_ASKING));
    assert!(!only_run("Rqchain third").contains(ENDED_ASKING));
}

/// A card can be answered, so it parks the task as before, whatever the report ends with.
#[tokio::test]
async fn an_open_card_still_holds_the_next_step() {
    let env = setup().await;
    let (first, second) = ended_with_one_waiting(&env, "Rqcard", Some(&asking())).await;
    asked_in(&env, &first, &env.b).await;
    go_on(&env).await;
    quiet(&env).await;
    assert!(waits(&env, &second).await, "it waits for the answer");
    assert_eq!(lines(&env, "hasn't started “Rqcard second”").await, 1);
    never_ran("Rqcard second");
}

/// A polite closing offer isn't a question to the person.
#[tokio::test]
async fn a_closing_offer_adds_no_note() {
    let env = setup().await;
    let (_, second) = ended_with_one_waiting(&env, "Rqcloser", Some(&report("Anything else?"))).await;
    go_on(&env).await;
    ran_with(&env, &second, "The shop pages are done.").await;
    assert!(!only_run("Rqcloser second").contains(ENDED_ASKING));
}

/// With hardly more than the question there is no work to go on with. The chat and the card say the same.
#[tokio::test]
async fn a_reply_that_only_asks_still_ends_the_next_step_and_its_card_says_it_never_started() {
    let env = setup().await;
    board(&env).await;
    let (_, second) = ended_with_one_waiting(&env, "Rqonly", Some("I can change them.\nWhich pages do you mean?")).await;
    go_on(&env).await;
    let second = stored(&env, &second.id).await;
    let name = bot(&env, &env.b).await.name;
    let why = format!("it waits for {name}'s result, and {name} asked you something first. Answer {name}, then ask for it again");
    assert_eq!((second.status.as_str(), second.error), ("failed", Some(format!("not started: {why}"))));
    never_ran("Rqonly second");

    let line = format!("{name} didn't start “Rqonly second”: {why}.");
    assert_eq!(lines(&env, &line).await, 1, "the chat says it");
    let on_card = || async {
        let mut said = messages(&env, &second.thread_id).await;
        said.retain(|m| m.meta.as_deref().is_some_and(|meta| meta.contains("\"kind\":\"mission\"")));
        said.into_iter().map(|m| m.text).collect::<Vec<_>>()
    };
    wait_for("the card's line", || async { !on_card().await.is_empty() }).await;
    assert_eq!(on_card().await, [line], "no \"didn't pass its checks after 0 attempts\"");
}
