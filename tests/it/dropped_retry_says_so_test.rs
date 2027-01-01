//! dropped-retry-says-so: kwant promised in the chat to run a harmless busy browser step again, and a
//! newer turn of that bot there drops the retry. The chat says so once, and the bot's reply in that
//! job may be continued again at the model-call limit, unless the person was asked to check a step.

use crate::chat_busy_send_test::{ended_in, replies, run_by_itself, End, CHECK};
use crate::common::*;
use crate::unwatched_busy_send_test::busy_step;
use kwnt::db::models::{Message, NewMessage};
use kwnt::db::parked::NewParkedTurn;
use kwnt::server::{busy_retry, parked};
use serde_json::{json, Value};

/// The `kind` in the line's meta.
const DROPPED: &str = "\"browser_busy_dropped\"";
/// The `kind` in the promise's meta.
const PROMISED: &str = "\"browser_busy_retry\"";
/// The start of kwant's prompt for the one continuation at the model-call limit.
const OUT_OF_CALLS: &str = "[kwnt: your last turn stopped at the limit of model calls";
/// The start of kwant's prompt for the turn that decides a held reply.
const DECIDES: &str = "[Decide first] Your last reply";

fn send() -> Value {
    json!({"action": "click", "name": "Send"})
}

fn harmless() -> Value {
    json!({"action": "scroll"})
}

fn with_meta<'a>(chat: &'a [Message], needle: &str) -> Vec<&'a Message> {
    chat.iter().filter(|m| m.meta.as_deref().is_some_and(|x| x.contains(needle))).collect()
}

/// The fake CLI's runs whose text has both `words` and `tag`.
fn runs_with(words: &str, tag: &str) -> usize {
    invocations_with(words).iter().filter(|p| p.contains(tag)).count()
}

/// Every parked turn's reason and status, oldest first.
async fn rows(env: &Env) -> Vec<(String, String)> {
    let mut rows = env.state.db.list_parked().await.unwrap();
    rows.sort_by_key(|p| p.created_at);
    rows.into_iter().map(|p| (p.reason, p.status)).collect()
}

fn row(reason: &str, status: &str) -> (String, String) {
    (reason.into(), status.into())
}

/// Bot A's reply in its own chat ends on a harmless busy step, so its retry waits.
async fn a_retry_waits(env: &Env, tag: &str) {
    send_direct(env, &env.a, &format!("Read it HANGONCE:{tag}:2500 REPLYTAG:{tag}"), json!({})).await;
    busy_step(env, &env.a, &harmless()).await;
    wait_for("the retry to be set", || async { !with_meta(&messages(env, &env.a).await, PROMISED).is_empty() }).await;
    assert_eq!(rows(env).await, [row(busy_retry::REASON_1, "pending")]);
}

/// The person writes to `bot` again and gets an answer.
async fn answered(env: &Env, bot: &str, tag: &str) -> End {
    let rx = env.state.event_sender.subscribe();
    send_direct(env, bot, &format!("Something else REPLYTAG:{tag}"), json!({})).await;
    wait_reply(env, bot, &format!("answer {tag}")).await;
    ended_in(env, rx, bot).await
}

#[tokio::test]
async fn a_newer_message_that_drops_the_retry_says_so_once() {
    let env = setup().await;
    a_retry_waits(&env, "drsnewer").await;
    let end = answered(&env, &env.a, "drsnext").await;
    let name = env.state.db.get_kwant(&env.a).await.unwrap().unwrap().name;
    let lines = with_meta(&end.chat, DROPPED);
    assert_eq!(lines.len(), 1, "{:#?}", end.chat);
    assert_eq!(
        lines[0].text,
        format!("{name} went on with something newer here, so the busy browser step isn't tried again by itself. Ask {name} if you still need it.")
    );
    assert_eq!(lines[0].sender_role, "system");
    assert!(end.chat.last().unwrap().text.contains("answer drsnext"), "the reply is still last: {:#?}", end.chat);
    assert!(end.asks.is_empty(), "nothing to do: {:?}", end.asks);
    assert_eq!(rows(&env).await, [row(busy_retry::REASON_1, "dropped")]);
    assert_eq!(parked::run_due(&env.state, chrono::Utc::now() + chrono::Duration::days(1)).await, 0, "no retry runs");
}

#[tokio::test]
async fn a_second_later_message_adds_no_second_line() {
    let env = setup().await;
    a_retry_waits(&env, "drstwice").await;
    answered(&env, &env.a, "drssecond").await;
    let end = answered(&env, &env.a, "drsthird").await;
    assert_eq!(with_meta(&end.chat, DROPPED).len(), 1, "{:#?}", end.chat);
}

// The same job: a held reply sets the retry, and the turn that decides it drops it

/// The person chooses bot B for their message in #general. Its reply is held and takes a while, and so
/// does the turn that decides it, which then ends at the model-call limit. Returns that chat and the
/// key of the whole work.
async fn held_then_out_of_calls(env: &Env, tag: &str) -> (String, String) {
    let space = kwnt::db::spaces::SpaceId::default_space();
    let general = env.state.db.general_channel(&space).await.unwrap().expect("#general").id;
    // Only the deciding turn reads these markers: the held reply's own prompt has them encoded
    let held = replies(&format!(
        "Three directions are ready SLEEPONCE:{tag}decides:2500 CAPPED:{tag}decides.\n\n\
         Two decisions for you:\n1. A, B or C?\n2. FM monogram or plain?"
    ));
    let text = format!("Make three directions SLEEPONCE:{tag}:2500 {held}");
    let message = NewMessage {
        channel_id: Some(general.clone()),
        direct_kwant_id: None,
        sender_role: "user".into(),
        sender_id: "user".into(),
        text: text.clone(),
        reasoning_content: None,
        tool_calls: None,
        tokens_used: 0,
    };
    let message = env.state.db.insert_message(&message).await.unwrap();
    let offered = [env.a.clone(), env.b.clone()];
    let choice = env.state.db.add_route_choice(space.as_str(), &general, &message.id, &text, &offered).await.unwrap();
    let path = format!("/api/route-choices/{}/resolve", choice.id);
    let (s, v) = call(&env.app, "POST", &path, Some(json!({"kwant_id": env.b}))).await;
    assert!(s.is_success(), "{s} {v}");
    (general, message.id)
}

/// The turn that decides the held reply runs.
async fn deciding(env: &Env, tag: &str) {
    wait_for("the deciding turn", || async {
        runs_with(DECIDES, tag) == 1 && env.state.turns.active_turns().iter().any(|t| t.kwant_id == env.b && t.state == "running")
    })
    .await;
}

async fn work_over(env: &Env, key: &str) {
    wait_for("the work to end", || async { !env.state.turns.has_job(key) }).await;
}

#[tokio::test]
async fn a_turn_that_drops_its_own_jobs_retry_is_continued_once_at_the_limit() {
    let env = setup().await;
    let rx = env.state.event_sender.subscribe();
    let (general, key) = held_then_out_of_calls(&env, "drsjob").await;
    busy_step(&env, &env.b, &harmless()).await;
    deciding(&env, "drsjob").await;
    work_over(&env, &key).await;
    let end = ended_in(&env, rx, &general).await;
    assert_eq!(rows(&env).await, [row(busy_retry::REASON_1, "dropped")]);
    assert_eq!(runs_with(OUT_OF_CALLS, "drsjob"), 1, "it is continued once: {:#?}", end.chat);
    assert_eq!(with_meta(&end.chat, DROPPED).len(), 1, "{:#?}", end.chat);
    assert!(end.asks.is_empty(), "{:?}", end.asks);
}

// Guards, green before the change too

/// The deciding turn drops the retry and ends on a busy Send itself: the person checks that first.
#[tokio::test]
async fn a_turn_that_drops_its_jobs_retry_and_asks_to_check_is_not_continued() {
    let env = setup().await;
    let rx = env.state.event_sender.subscribe();
    let (general, key) = held_then_out_of_calls(&env, "drssend").await;
    busy_step(&env, &env.b, &harmless()).await;
    deciding(&env, "drssend").await;
    busy_step(&env, &env.b, &send()).await;
    work_over(&env, &key).await;
    let end = ended_in(&env, rx, &general).await;
    assert_eq!(rows(&env).await, [row(busy_retry::REASON_1, "dropped")]);
    assert_eq!(runs_with(OUT_OF_CALLS, "drssend"), 0, "{:#?}", end.chat);
    assert!(end.asks.len() == 1 && end.asks[0].contains(CHECK), "{:?}", end.asks);
}

/// The person was asked to check the held reply's step before the retry is dropped: that still holds.
#[tokio::test]
async fn a_dropped_retry_does_not_lift_an_earlier_ask_to_check() {
    let env = setup().await;
    let rx = env.state.event_sender.subscribe();
    let (general, key) = held_then_out_of_calls(&env, "drsasked").await;
    busy_step(&env, &env.b, &send()).await;
    deciding(&env, "drsasked").await;
    let waits = parked_in(&env.b, Some(&general), busy_retry::REASON_1);
    env.state.db.park_turn(&waits).await.unwrap().expect("parked");
    work_over(&env, &key).await;
    let end = ended_in(&env, rx, &general).await;
    assert_eq!(rows(&env).await, [row(busy_retry::REASON_1, "dropped")]);
    assert_eq!(runs_with(OUT_OF_CALLS, "drsasked"), 0, "{:#?}", end.chat);
    assert!(end.asks.len() == 1 && end.asks[0].contains(CHECK), "{:?}", end.asks);
}

/// A turn of `bot` that waits an hour, in `channel` or in the bot's own chat.
fn parked_in(bot: &str, channel: Option<&str>, reason: &'static str) -> NewParkedTurn {
    NewParkedTurn {
        kwant_id: bot.into(),
        channel_id: channel.map(str::to_string),
        direct_kwant_id: channel.is_none().then(|| bot.to_string()),
        thread_id: None,
        delegation_id: None,
        depth: 0,
        prompt: "An earlier request".into(),
        retry_at: chrono::Utc::now() + chrono::Duration::hours(1),
        reason,
    }
}

#[tokio::test]
async fn a_retry_that_runs_on_time_says_nothing_was_dropped() {
    let env = setup().await;
    a_retry_waits(&env, "drsontime").await;
    let rx = env.state.event_sender.subscribe();
    assert_eq!(parked::run_due(&env.state, chrono::Utc::now() + chrono::Duration::minutes(2)).await, 1);
    wait_for("the retry to finish", || async { rows(&env).await == [row(busy_retry::REASON_1, "done")] }).await;
    let end = ended_in(&env, rx, &env.a).await;
    assert!(with_meta(&end.chat, DROPPED).is_empty(), "{:#?}", end.chat);
}

#[tokio::test]
async fn a_retry_that_ends_busy_again_says_nothing_was_dropped() {
    let env = setup().await;
    let rx = env.state.event_sender.subscribe();
    run_by_itself(&env, "Read it HANGONCE:drsagain:2500 REPLYTAG:drsagain".into(), busy_retry::REASON_1).await;
    busy_step(&env, &env.a, &harmless()).await;
    wait_for("the second retry to be set", || async {
        rows(&env).await == [row(busy_retry::REASON_1, "done"), row(busy_retry::REASON_2, "pending")]
    })
    .await;
    let end = ended_in(&env, rx, &env.a).await;
    assert!(with_meta(&end.chat, DROPPED).is_empty(), "{:#?}", end.chat);
}

#[tokio::test]
async fn a_dropped_budget_hold_stays_silent() {
    let env = setup().await;
    env.state.db.park_turn(&parked_in(&env.a, None, "bot_budget")).await.unwrap().expect("parked");
    let end = answered(&env, &env.a, "drsbudget").await;
    says_nothing(&end);
    assert_eq!(rows(&env).await, [row("bot_budget", "dropped")]);
}

// dropped-limit-retry-says-so: the same for the one retry the chat was promised at a usage limit

/// The `kind` in the line's meta.
const LIMIT_DROPPED: &str = "\"limit_retry_dropped\"";
/// The end of the notice that promises the retry.
const ANSWERS_THEN: &str = "I'll answer then";

/// No line says that a retry was dropped, of either kind.
fn says_nothing(end: &End) {
    assert!(with_meta(&end.chat, DROPPED).is_empty() && with_meta(&end.chat, LIMIT_DROPPED).is_empty(), "{:#?}", end.chat);
    assert!(!end.chat.iter().any(|m| m.text.contains("went on with something newer")), "{:#?}", end.chat);
}

/// Bot A's reply to `text` in its own chat meets the usage limit, so its retry waits, and the limit is
/// over by the time this returns. Nothing runs the retry by itself here.
async fn a_limit_retry_waits(env: &Env, text: &str) {
    send_direct(env, &env.a, text, json!({})).await;
    wait_reply(env, &env.a, ANSWERS_THEN).await;
    assert_eq!(rows(env).await, [row("usage_limit", "pending")]);
    limit_over(env).await;
}

/// Waits until every turn has ended and the parked turns' reset has passed.
async fn limit_over(env: &Env) {
    wait_for("the limited turn to end", || async { env.state.turns.active_turns().is_empty() }).await;
    let at = env.state.db.list_parked().await.unwrap().iter().map(|p| p.retry_at).max().expect("a parked turn");
    let wait = (at - chrono::Utc::now()).to_std().unwrap_or_default();
    tokio::time::sleep(wait + std::time::Duration::from_millis(1200)).await;
}

/// The notice bot A leaves in its own chat when a usage limit's retry waits.
async fn promise(env: &Env) {
    let name = env.state.db.get_kwant(&env.a).await.unwrap().unwrap().name;
    let message = NewMessage {
        channel_id: None,
        direct_kwant_id: Some(env.a.clone()),
        sender_role: "kwant".into(),
        sender_id: name,
        text: "Every model is out until 09:00 CET; I'll answer then.".into(),
        reasoning_content: None,
        tool_calls: None,
        tokens_used: 0,
    };
    env.state.db.insert_message(&message).await.unwrap();
}

#[tokio::test]
async fn a_newer_message_that_drops_a_limit_retry_says_so_once() {
    let env = setup().await;
    a_limit_retry_waits(&env, "Plan it QUOTAONCE:dlrnewer REPLYTAG:dlrnewer").await;
    let end = answered(&env, &env.a, "dlrnext").await;
    let name = env.state.db.get_kwant(&env.a).await.unwrap().unwrap().name;
    let lines = with_meta(&end.chat, LIMIT_DROPPED);
    assert_eq!(lines.len(), 1, "{:#?}", end.chat);
    assert_eq!(
        lines[0].text,
        format!("{name} went on with something newer here, so the earlier message isn't tried again by itself. Ask {name} if you still need it.")
    );
    assert_eq!((lines[0].sender_role.as_str(), lines[0].sender_id.as_str()), ("system", "kwnt"));
    assert!(with_meta(&end.chat, DROPPED).is_empty(), "not the busy step's line: {:#?}", end.chat);
    assert!(end.chat.last().unwrap().text.contains("answer dlrnext"), "the reply is still last: {:#?}", end.chat);
    assert!(end.asks.is_empty(), "nothing to do: {:?}", end.asks);
    assert_eq!(rows(&env).await, [row("usage_limit", "dropped")]);
    assert_eq!(parked::run_due(&env.state, chrono::Utc::now() + chrono::Duration::days(1)).await, 0, "no retry runs");
}

#[tokio::test]
async fn a_second_later_message_adds_no_second_limit_line() {
    let env = setup().await;
    a_limit_retry_waits(&env, "Plan it QUOTAONCE:dlrtwice REPLYTAG:dlrtwice").await;
    answered(&env, &env.a, "dlrsecond").await;
    let end = answered(&env, &env.a, "dlrthird").await;
    assert_eq!(with_meta(&end.chat, LIMIT_DROPPED).len(), 1, "{:#?}", end.chat);
}

/// Two messages met the limit and both were told so, but only one retry waits.
#[tokio::test]
async fn two_limited_messages_give_one_line() {
    let env = setup().await;
    a_limit_retry_waits(&env, "Plan it QUOTAONCE:dlrone REPLYTAG:dlrone").await;
    send_direct(&env, &env.a, "And book it QUOTAONCE:dlrother REPLYTAG:dlrother", json!({})).await;
    wait_for("the second notice", || async {
        messages(&env, &env.a).await.iter().filter(|m| m.sender_role == "kwant" && m.text.contains(ANSWERS_THEN)).count() == 2
    })
    .await;
    // The second limit began later than the one the row waits for: it resets in 2 s
    wait_for("the limited turn to end", || async { env.state.turns.active_turns().is_empty() }).await;
    tokio::time::sleep(std::time::Duration::from_secs(4)).await;
    assert_eq!(rows(&env).await, [row("usage_limit", "pending")]);
    let end = answered(&env, &env.a, "dlrafter").await;
    assert_eq!(with_meta(&end.chat, LIMIT_DROPPED).len(), 1, "{:#?}", end.chat);
}

// Guards, green before the change too

/// Retry in the chat sends the person's same words again: that is the earlier message.
#[tokio::test]
async fn the_same_message_sent_again_says_nothing_was_dropped() {
    let env = setup().await;
    let text = "Plan it QUOTAONCE:dlrsame REPLYTAG:dlrsame";
    a_limit_retry_waits(&env, text).await;
    let rx = env.state.event_sender.subscribe();
    send_direct(&env, &env.a, text, json!({})).await;
    wait_reply(&env, &env.a, "answer dlrsame").await;
    says_nothing(&ended_in(&env, rx, &env.a).await);
    assert_eq!(rows(&env).await, [row("usage_limit", "dropped")]);
}

#[tokio::test]
async fn a_limit_retry_that_runs_on_time_says_nothing_was_dropped() {
    let env = setup().await;
    a_limit_retry_waits(&env, "Plan it QUOTAONCE:dlrontime REPLYTAG:dlrontime").await;
    let rx = env.state.event_sender.subscribe();
    assert_eq!(parked::run_due(&env.state, chrono::Utc::now()).await, 1);
    wait_reply(&env, &env.a, "answer dlrontime").await;
    says_nothing(&ended_in(&env, rx, &env.a).await);
    assert_eq!(rows(&env).await, [row("usage_limit", "done")]);
}

/// A turn that saves no failure notice can set the retry: this chat was promised nothing.
#[tokio::test]
async fn a_limit_retry_nobody_was_promised_stays_silent() {
    let env = setup().await;
    env.state.db.park_turn(&parked_in(&env.a, None, "usage_limit")).await.unwrap().expect("parked");
    let end = answered(&env, &env.a, "dlrquiet").await;
    says_nothing(&end);
    assert_eq!(rows(&env).await, [row("usage_limit", "dropped")]);
}

/// A hand-off's retry (a late answer's too) isn't dropped by a later message, so nothing is said.
#[tokio::test]
async fn a_hand_offs_limit_retry_stays_and_says_nothing() {
    let env = setup().await;
    let handed = NewParkedTurn { delegation_id: Some("d1".into()), ..parked_in(&env.a, None, "usage_limit") };
    env.state.db.park_turn(&handed).await.unwrap().expect("parked");
    promise(&env).await;
    let end = answered(&env, &env.a, "dlrhanded").await;
    says_nothing(&end);
    assert_eq!(rows(&env).await, [row("usage_limit", "pending")]);
}

// dropped-retry-odd-corners: the retry of an older message drops the one a newer message waits for

/// The line when what was dropped is the newer of the two.
fn went_back(name: &str) -> String {
    format!("{name} went back to an earlier message here, so the newer one isn't tried again by itself. Ask {name} if you still need it.")
}

/// The usage limit's retry of an older message runs, and what `newer` makes of that message's prompt is
/// parked in the chat meanwhile. Returns the chat once the retry got through.
async fn older_retry_meets(env: &Env, tag: &str, newer: impl FnOnce(String) -> NewParkedTurn, promised: bool) -> End {
    a_limit_retry_waits(env, &format!("Plan it QUOTAONCE:{tag} HANGONCE:{tag}:2500 REPLYTAG:{tag}")).await;
    let waits = newer(env.state.db.list_parked().await.unwrap().remove(0).prompt);
    let rx = env.state.event_sender.subscribe();
    assert_eq!(parked::run_due(&env.state, chrono::Utc::now()).await, 1);
    wait_for("the retry to run", || async { !env.state.turns.active_turns().is_empty() }).await;
    env.state.db.park_turn(&waits).await.unwrap().expect("parked");
    if promised {
        promise(env).await;
    }
    wait_reply(env, &env.a, &format!("answer {tag}")).await;
    ended_in(env, rx, &env.a).await
}

/// The chat says once, as a notice of `kind` just before the reply, that the newer message is left.
async fn says_it_went_back(env: &Env, end: &End, kind: &str, tag: &str) {
    let name = env.state.db.get_kwant(&env.a).await.unwrap().unwrap().name;
    let lines: Vec<_> = end.chat.iter().filter(|m| m.text.contains("tried again by itself")).collect();
    assert_eq!(lines.len(), 1, "one line, never two: {:#?}", end.chat);
    assert_eq!(lines[0].text, went_back(&name));
    assert_eq!((lines[0].sender_role.as_str(), lines[0].sender_id.as_str()), ("system", "kwnt"));
    assert!(lines[0].meta.as_deref().is_some_and(|m| m.contains(kind)), "{:?}", lines[0].meta);
    assert!(end.chat.last().unwrap().text.contains(&format!("answer {tag}")), "the reply is still last: {:#?}", end.chat);
    assert!(end.asks.is_empty(), "nothing to do: {:?}", end.asks);
}

/// No line that something isn't tried again, in any of its words.
fn says_nothing_of_either(end: &End) {
    says_nothing(end);
    assert!(!end.chat.iter().any(|m| m.text.contains("tried again by itself")), "{:#?}", end.chat);
}

/// While the retry of an older message runs, a newer one meets the limit and waits. The retry drops it
/// (as before), and the chat says so, but never that the older one is something newer.
#[tokio::test]
async fn an_older_messages_retry_is_never_called_newer() {
    let env = setup().await;
    let end = older_retry_meets(&env, "dlrolder", |_| parked_in(&env.a, None, "usage_limit"), true).await;
    says_it_went_back(&env, &end, LIMIT_DROPPED, "dlrolder").await;
    assert_eq!(rows(&env).await, [row("usage_limit", "done"), row("usage_limit", "dropped")]);
    assert_eq!(parked::run_due(&env.state, chrono::Utc::now() + chrono::Duration::days(1)).await, 0, "no retry runs");
    // A later message drops nothing more, so it adds no line
    let end = answered(&env, &env.a, "dlrolderthen").await;
    assert_eq!(end.chat.iter().filter(|m| m.text.contains("tried again by itself")).count(), 1, "{:#?}", end.chat);
}

#[tokio::test]
async fn an_older_messages_retry_that_drops_a_busy_steps_says_it_went_back() {
    let env = setup().await;
    let end = older_retry_meets(&env, "dlrbusy", |_| parked_in(&env.a, None, busy_retry::REASON_1), false).await;
    says_it_went_back(&env, &end, DROPPED, "dlrbusy").await;
    assert_eq!(rows(&env).await, [row("usage_limit", "done"), row(busy_retry::REASON_1, "dropped")]);
}

/// The waiting busy step belongs to the message the retry just answered, sent again.
#[tokio::test]
async fn an_older_messages_retry_says_nothing_of_the_same_messages_busy_step() {
    let env = setup().await;
    let step = busy_retry::Step { tool: "browser_act".into(), args: harmless().to_string(), sends: false, ..Default::default() };
    let same = |held: String| NewParkedTurn { prompt: busy_retry::prompt(&step, &held), ..parked_in(&env.a, None, busy_retry::REASON_1) };
    let end = older_retry_meets(&env, "dlrbusysame", same, false).await;
    says_nothing_of_either(&end);
    assert_eq!(rows(&env).await, [row("usage_limit", "done"), row(busy_retry::REASON_1, "dropped")]);
}

// Guards, green before the change too

#[tokio::test]
async fn an_older_messages_retry_says_nothing_of_the_same_message() {
    let env = setup().await;
    let same = |held| NewParkedTurn { prompt: held, ..parked_in(&env.a, None, "usage_limit") };
    let end = older_retry_meets(&env, "dlroldsame", same, true).await;
    says_nothing_of_either(&end);
    assert_eq!(rows(&env).await, [row("usage_limit", "done"), row("usage_limit", "dropped")]);
}

#[tokio::test]
async fn an_older_messages_retry_says_nothing_when_nobody_was_promised() {
    let env = setup().await;
    let end = older_retry_meets(&env, "dlroldquiet", |_| parked_in(&env.a, None, "usage_limit"), false).await;
    says_nothing_of_either(&end);
    assert_eq!(rows(&env).await, [row("usage_limit", "done"), row("usage_limit", "dropped")]);
}

#[tokio::test]
async fn an_older_messages_retry_leaves_a_hand_offs_and_says_nothing() {
    let env = setup().await;
    let handed = |_| NewParkedTurn { delegation_id: Some("d1".into()), ..parked_in(&env.a, None, "usage_limit") };
    let end = older_retry_meets(&env, "dlroldhanded", handed, true).await;
    says_nothing_of_either(&end);
    assert_eq!(rows(&env).await, [row("usage_limit", "done"), row("usage_limit", "pending")]);
}

#[tokio::test]
async fn an_older_messages_retry_says_nothing_of_a_budget_hold() {
    let env = setup().await;
    let end = older_retry_meets(&env, "dlroldbudget", |_| parked_in(&env.a, None, "bot_budget"), true).await;
    says_nothing_of_either(&end);
    assert_eq!(rows(&env).await, [row("usage_limit", "done"), row("bot_budget", "dropped")]);
}
