//! Work nobody watches (a routine, a hand-off, a board task) whose turn ends on a look the browser
//! was too busy for. kwant tries it again by itself only when the turn just looked. After any other
//! step it ran once, fails once and says what to check.

use crate::common::*;
use crate::late_answer_fails_test::{answer, asked, lead_turns, quiet, row};
use crate::restart_browser_step_test::{env_with, FakeBrowser};
use crate::routine_runs_again_when_safe_test::{script, start_in, statuses, step};
use crate::stuck_routine_says_went_silent_test::{runs, told, with_autofix};
use crate::task_after_a_send_test::{board, fixes, turns_of};
use crate::unwatched_busy_send_test::{busy_step, hand_off, harmless, ran_once};
use kwnt::db::spaces::SpaceId;
use kwnt::server::busy_retry;
use kwnt::server::missions::{autofix, listener, runner};
use kwnt::server::run_again::{check_first, CHECK_FIRST};
use serde_json::{json, Value};
use std::sync::atomic::Ordering;
use std::time::Duration;
use tokio_util::sync::CancellationToken;

const BUSY: &str = "the browser was busy at `browser_act`";
/// What a retried turn is told.
const AGAIN: &str = "[kwnt: the browser was busy";

/// A search, then the look the browser is too busy for, as the engine reports both.
fn only_looks(tag: &str) -> String {
    let search = step(&format!("{tag}1"), "WebSearch", json!({"query": "news"}), None);
    let look = step(&format!("{tag}2"), "mcp__kwnt_tools__browser_act", harmless(), Some("the browser is busy"));
    stream_lines_marker(&[search, look].concat())
}

/// Bot A's channel, where a retry waits 300 ms.
async fn quick_channel(env: &Env) -> String {
    let (s, v) = call(&env.app, "POST", "/api/channels", Some(json!({"name": "desk", "lead_kwant_id": env.a, "member_kwants": [env.b]}))).await;
    assert!(s.is_success(), "{v}");
    let id = v["id"].as_str().unwrap().to_string();
    busy_retry::quick_cooldown_in(&id, Duration::from_millis(300));
    id
}

/// How often `thread` was told that a busy step is tried again.
async fn retries_in(env: &Env, thread: &str) -> usize {
    let notes = messages(env, thread).await;
    notes.iter().filter(|m| m.meta.as_deref().is_some_and(|x| x.contains("browser_busy_retry"))).count()
}

/// Waits until hand-off `id` has ended or says that it runs again.
async fn ends_or_retries(env: &Env, id: &str) {
    let thread = row(env, id).await.thread_id;
    wait_for("the hand-off to end, or to say it runs again", || async {
        row(env, id).await.status == "failed" || retries_in(env, &thread).await > 0
    })
    .await;
    assert_eq!(retries_in(env, &thread).await, 0, "it isn't set to run again");
}

#[tokio::test]
async fn a_routine_that_ran_a_script_and_then_met_a_busy_browser_runs_once() {
    let env = with_autofix().await;
    let channel = quick_channel(&env).await;
    let rx = env.state.event_sender.subscribe();
    let steps = stream_lines_marker(&script("blrdid"));
    let id = start_in(&env, &format!("Write the digest BLRDID {steps} HANGONCE:blrdid:2500 REPLYTAG:blrdid"), Some(&channel)).await;
    busy_step(&env, &env.a, &harmless()).await;
    let runs = runs(&env, &id, 1).await;
    assert_eq!(invocations_with("BLRDID").len(), 1, "it ran once");
    assert_eq!(statuses(&runs), ["error"], "{runs:?}");
    let why = format!("the bot's turn failed: {BUSY}");
    assert_eq!(runs[0].error, Some(check_first(Some(&why))));
    assert_eq!(told(rx), [check_first(Some(&format!("{why}.")))], "one notice");
}

/// A guard, green before the change too: the look itself never happened, so it doesn't count.
#[tokio::test]
async fn a_routine_that_only_looked_is_still_tried_again() {
    let env = with_autofix().await;
    env.state.db.set_setting(autofix::SETTING, "off").await.unwrap();
    let channel = quick_channel(&env).await;
    let steps = only_looks("blrlook");
    let id = start_in(&env, &format!("Write the digest BLRLOOK {steps} HANGONCE:blrlook:2500 REPLYTAG:blrlook"), Some(&channel)).await;
    busy_step(&env, &env.a, &harmless()).await;
    let runs = runs(&env, &id, 1).await;
    let sent = invocations_with("BLRLOOK");
    assert_eq!(sent.len(), 2, "the turn, then one retry that got through: {runs:?}");
    assert_eq!(sent.iter().filter(|p| p.contains(AGAIN)).count(), 1);
    assert!(runs.len() == 1 && runs[0].error.as_deref().is_none_or(|e| !e.contains(CHECK_FIRST)), "{runs:?}");
}

/// AutoFix on, and `browser`, whose commands wait 3 s for their answer.
async fn autofix_with(browser: &FakeBrowser) -> Env {
    let env = env_with(browser).await;
    kwnt::sandbox::quick_answers_at(&browser.url.lock().unwrap(), Duration::from_secs(3));
    env.state.db.set_setting("auditor", "off").await.unwrap();
    env.state.db.set_space_approvals(&SpaceId::default_space(), "off").await.unwrap();
    listener::spawn(env.state.clone(), CancellationToken::new());
    env
}

/// Calls the bot's own browser tool for real; the engine reports that call as failed.
fn really_calls(tag: &str, tool: &str, args: Value) -> String {
    let seen = step(tag, &format!("mcp__kwnt_tools__{tool}"), args.clone(), Some("the browser is busy"));
    format!("{} {}", stream_lines_marker(&seen), call_tool_marker(tool, args))
}

/// The browser takes the address and says nothing more, so the page may well have opened.
#[tokio::test]
async fn a_routine_whose_page_took_the_address_and_never_answered_runs_once() {
    let browser = FakeBrowser::default();
    browser.holds_the_address.store(true, Ordering::SeqCst);
    let env = autofix_with(&browser).await;
    let channel = quick_channel(&env).await;
    let open = really_calls("blropen", "browser_open", json!({"url": "https://example.com/"}));
    let id = start_in(&env, &format!("Read the page BLROPEN {open} REPLYTAG:blropen"), Some(&channel)).await;
    wait_for("the address to reach the browser", || async { browser.addressed.load(Ordering::SeqCst) }).await;
    let runs = runs(&env, &id, 1).await;
    assert_eq!(invocations_with("BLROPEN").len(), 1, "it ran once");
    assert_eq!(statuses(&runs), ["error"], "{runs:?}");
    assert_eq!(runs[0].error, Some(check_first(Some("the bot's turn failed: the browser was busy at `browser_open`"))));
    assert!(env.state.db.run_acted(&runs[0].id).await.unwrap(), "its note stays");
}

/// A guard, green before the change too: a browser too busy to give a page at all.
#[tokio::test]
async fn a_routine_that_got_no_page_is_still_tried_again() {
    let browser = FakeBrowser::default();
    browser.busy.store(true, Ordering::SeqCst);
    let env = autofix_with(&browser).await;
    let channel = quick_channel(&env).await;
    let open = really_calls("blrnopage", "browser_open", json!({"url": "https://example.com/"}));
    start_in(&env, &format!("Read the page BLRNOPAGE {open} REPLYTAG:blrnopage"), Some(&channel)).await;
    wait_for("the routine's turn", || async { !invocations_with("BLRNOPAGE").is_empty() }).await;
    let again = || async { invocations_with("BLRNOPAGE").iter().any(|p| p.contains(AGAIN)) };
    wait_for("the retry", again).await;
    assert!(!browser.addressed.load(Ordering::SeqCst), "no address was sent");
}

/// Bot A's page is open in `channel` and kwnt holds no connection to it, as once it rested. Then the
/// browser gets too busy to give it back.
async fn page_out_of_reach(browser: &FakeBrowser, env: &Env, channel: &str, tag: &str) {
    let open = call_tool_marker("browser_open", json!({"url": "https://example.com/"}));
    let id = start_in(env, &format!("Open the page {open} REPLYTAG:{tag}"), Some(channel)).await;
    assert_eq!(statuses(&runs(env, &id, 1).await), ["ok"]);
    let mut held = env.state.browser_controllers.lock().await;
    let page = held.keys().find(|key| key.ends_with(channel)).cloned().expect("its page is open");
    held.clear();
    drop(held);
    assert!(env.state.browser_service.has_page(&page).await);
    browser.busy.store(true, Ordering::SeqCst);
}

/// The bot's click on `text`, as its engine makes it: it asks kwnt first, is told that the browser is
/// busy, and never calls the tool.
fn refused_when_asked(tag: &str, text: &str) -> String {
    format!("ASKFIRST {}", really_calls(tag, "browser_act", json!({"action": "click", "text": text})))
}

#[tokio::test]
async fn a_routine_whose_click_was_refused_before_it_began_is_still_tried_again() {
    let browser = FakeBrowser::default();
    let env = autofix_with(&browser).await;
    let channel = quick_channel(&env).await;
    page_out_of_reach(&browser, &env, &channel, "blrnextopen").await;
    let click = refused_when_asked("blrnext", "Next");
    start_in(&env, &format!("Turn the page BLRNEXT {click} REPLYTAG:blrnext"), Some(&channel)).await;
    let again = || async { invocations_with("BLRNEXT").iter().any(|p| p.contains(AGAIN)) };
    wait_for("the retry", again).await;
}

/// A guard, green before the change too: "Send" is never clicked again by itself.
#[tokio::test]
async fn a_routine_whose_send_was_refused_before_it_began_runs_once() {
    let browser = FakeBrowser::default();
    let env = autofix_with(&browser).await;
    let channel = quick_channel(&env).await;
    page_out_of_reach(&browser, &env, &channel, "blrsendopen").await;
    let click = refused_when_asked("blrsend", "Send");
    let id = start_in(&env, &format!("Send the form BLRSEND {click} REPLYTAG:blrsend"), Some(&channel)).await;
    let runs = runs(&env, &id, 1).await;
    assert_eq!(statuses(&runs), ["error"], "{runs:?}");
    assert_eq!(invocations_with("BLRSEND").iter().filter(|p| p.contains(AGAIN)).count(), 0, "it isn't tried again");
    assert!(!browser.clicked.load(Ordering::SeqCst), "nothing was clicked");
}

#[tokio::test]
async fn a_hand_off_that_ran_a_script_and_then_met_a_busy_browser_fails_once() {
    let env = setup().await;
    let steps = stream_lines_marker(&script("blrhand"));
    let id = hand_off(&env, &format!("Write it BLRHAND {steps} HANGONCE:blrhand:2500 REPLYTAG:blrhand")).await;
    busy_step(&env, &env.b, &harmless()).await;
    ends_or_retries(&env, &id).await;
    quiet(&env).await;
    ran_once(&env, "BLRHAND").await;
    assert_eq!(row(&env, &id).await.error, Some(check_first(Some(BUSY))));
    let told = || async { messages(&env, &env.a).await.iter().filter(|m| m.text.contains(CHECK_FIRST)).count() };
    wait_for("the lead's chat to hear it", || async { told().await > 0 }).await;
    assert_eq!(told().await, 1, "once");
}

/// A guard, green before the change too.
#[tokio::test]
async fn a_hand_off_that_only_looked_is_still_tried_again() {
    let env = setup().await;
    let id = hand_off(&env, &format!("Read it BLRREAD {} HANGONCE:blrread:2500 REPLYTAG:blrread", only_looks("blrread"))).await;
    busy_step(&env, &env.b, &harmless()).await;
    let thread = row(&env, &id).await.thread_id;
    wait_for("the hand-off to say it runs again", || async { retries_in(&env, &thread).await == 1 }).await;
    assert_eq!(row(&env, &id).await.status, "running");
}

#[tokio::test]
async fn a_late_answer_whose_turn_ran_a_script_and_then_met_a_busy_browser_fails_once() {
    let env = setup().await;
    let d = asked(&env, "blrlate", "Region look").await;
    let steps = stream_lines_marker(&script("blrlate"));
    answer(&env, &d, &format!("eu {steps} HANGONCE:blrlate:2500 REPLYTAG:blrlate")).await;
    busy_step(&env, &env.b, &harmless()).await;
    ends_or_retries(&env, &d.id).await;
    wait_for("the lead's turn after it", || async { !lead_turns("Region look").is_empty() }).await;
    quiet(&env).await;
    let in_thread = messages(&env, &d.thread_id).await;
    assert_eq!(in_thread.iter().filter(|m| m.text == "answer blrlate").count(), 1, "it ran once: {in_thread:#?}");
    let lead = lead_turns("Region look");
    assert_eq!(lead.len(), 1, "{lead:#?}");
    assert!(lead[0].contains(CHECK_FIRST), "the lead hears what to check: {}", lead[0]);
}

#[tokio::test]
async fn a_board_task_that_ran_a_script_and_then_met_a_busy_browser_waits_for_the_person() {
    // The last one on its only attempt
    for (mode, attempts, ends) in [("off", 3, "failed"), ("on", 3, "failed"), ("on", 1, "blocked")] {
        let b = board(mode).await;
        busy_retry::quick_cooldown_in(&b.channel, Duration::from_millis(300));
        let tag = format!("blrtask{mode}{attempts}");
        let steps = stream_lines_marker(&script(&tag));
        let (task, _) = b.starts(&format!("{steps} HANGONCE:{tag}:2500 REPLYTAG:{tag}")).await;
        let set = format!("UPDATE tasks SET max_attempts = {attempts} WHERE id = '{task}'");
        assert_eq!(b.env.state.db.exec_raw_for_test(&set).await.unwrap(), 1);
        busy_step(&b.env, &b.env.a, &harmless()).await;
        wait_for("the run to end", || async { !runner::is_running(&b.env.state, &b.mission.id) }).await;
        assert_eq!(b.state(&task).await, ends, "AutoFix {mode}");
        let shown = b.shown(&task).await;
        let asked: Vec<&Value> = fixes(&shown).into_iter().map(|i| &i["text"]).collect();
        assert_eq!(asked, [CHECK_FIRST], "AutoFix {mode}: {shown}");
        let planned = b.env.state.db.attempts_of(&task).await.unwrap();
        assert!(planned.iter().all(|a| a.status == "skipped"), "no retry: {planned:?}");
        runner::tick(&b.env.state).await;
        assert_eq!((b.state(&task).await.as_str(), turns_of(&task)), (ends, 1), "AutoFix {mode}: it ran once");
    }
}

/// A guard, green before the change too.
#[tokio::test]
async fn a_board_task_that_only_looked_is_still_tried_again() {
    let b = board("off").await;
    busy_retry::quick_cooldown_in(&b.channel, Duration::from_millis(300));
    let (task, _) = b.starts(&format!("{} HANGONCE:blrtlook:2500 REPLYTAG:blrtlook", only_looks("blrtlook"))).await;
    busy_step(&b.env, &b.env.a, &harmless()).await;
    wait_for("the run to end", || async { !runner::is_running(&b.env.state, &b.mission.id) }).await;
    assert_eq!(turns_of(&task), 2, "the turn, then one retry that got through");
    assert_eq!(invocations_with(&format!("You hold task {task}")).iter().filter(|p| p.contains(AGAIN)).count(), 1);
}
