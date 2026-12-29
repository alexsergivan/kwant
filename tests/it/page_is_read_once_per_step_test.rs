//! page-is-read-once-per-step: kwnt reads the page a click, Enter or Space lands on once for each
//! step. A step the bot's engine asked about had it read then; one that comes by itself has it read
//! where it runs, and ends the way the browser API ends it.

use crate::common::*;
use crate::restart_browser_step_test::{call_tool, running, start};
use crate::step_waits_for_the_page_test::{asks, checkout, open, plain, soon, step, steps, Look, TIMED_OUT};
use kwnt::server::busy_retry;
use serde_json::{json, Value};
use std::sync::atomic::Ordering;
use std::time::Duration;

/// The step alone: nobody asked kwnt about it.
async fn by_itself(env: &Env, token: &str, args: &Value) -> (String, bool) {
    soon(call_tool(env.app.clone(), token.into(), "browser_act", args.clone())).await
}

/// The step through the server codex and the other engines call, which asks and then makes it.
async fn through_the_gateway(env: &Env, token: &str, args: &Value) -> (String, bool) {
    let rpc = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": "kwnt_tools__browser_act", "arguments": args}});
    let (status, v) = soon(call_with(&env.app, "POST", "/api/mcp/gateway", Some(rpc), &[("authorization", &format!("Bearer {token}"))])).await;
    assert_eq!(status, 200, "{v}");
    (v["result"]["content"][0]["text"].as_str().unwrap_or_default().to_string(), v["result"]["isError"] == true)
}

/// Whether `text` is the page with the browser API's words for a step the person finishes.
fn left_to_the_person(text: &str) -> bool {
    let page: Value = serde_json::from_str(text).unwrap_or_default();
    page["error"].as_str().is_some_and(|e| e.starts_with("Not done: this looks like a payment")) && page["url"] == "https://example.com/"
}

/// Says yes on the next card.
async fn say_yes(env: &Env) {
    let card = soon(async {
        loop {
            if let Some(id) = env.state.broker.pending_ids().await.pop() {
                break id;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await;
    let (status, v) = call(&env.app, "POST", &format!("/api/approvals/{card}/resolve"), Some(json!({"decision": "allow_once"}))).await;
    assert_eq!(status, 200, "{v}");
}

#[tokio::test]
async fn a_step_that_comes_by_itself_has_its_page_read() {
    let (browser, env) = open().await;
    for approvals in ["ask", "off"] {
        env.state.db.set_kwant_approvals(&env.a, approvals).await.unwrap();
        let token = start(&env, &running(&env, &format!("itself-{approvals}"))).await;
        browser.shows([checkout()]);
        for args in steps() {
            let (text, failed) = by_itself(&env, &token, &args).await;
            assert_eq!(browser.steps(), 0, "{approvals}: {args} reached the page: {text}");
            assert!(failed && left_to_the_person(&text), "{approvals}: {args}: {text}");
        }
    }
    assert!(env.state.broker.pending_ids().await.is_empty(), "no card");
}

/// It never started, so what an earlier step left open stays open.
#[tokio::test]
async fn a_step_that_comes_by_itself_waits_for_its_page() {
    let (browser, env) = open().await;
    let token = start(&env, &running(&env, "itself-waits")).await;
    let send = json!({"action": "click", "text": "Send"});
    busy_retry::note("itself-waits", "browser_act", &send, true);
    for look in [Look::Fails, Look::Late] {
        browser.shows([look]);
        for args in steps() {
            let (text, failed) = by_itself(&env, &token, &args).await;
            assert_eq!(browser.steps(), 0, "{args} reached the page: {text}");
            assert!(failed && text.starts_with(TIMED_OUT), "{args}: {text}");
        }
    }
    let left = busy_retry::take("itself-waits").expect("the earlier step is still open");
    assert!(left.args.contains("Send"), "{left:?}");
}

#[tokio::test]
async fn an_answer_is_for_one_step() {
    let (browser, env) = open().await;
    let token = start(&env, &running(&env, "one-step")).await;
    for args in steps() {
        browser.shows([plain()]);
        let (text, failed) = step(&env, &token, &args).await;
        assert!(!failed && browser.steps() > 0, "{args}: {text}");
        browser.shows([checkout()]);
        let (text, _) = by_itself(&env, &token, &args).await;
        assert!(browser.steps() == 0 && left_to_the_person(&text), "{args}: {text}");
    }
}

#[tokio::test]
async fn an_answer_is_for_that_step_in_that_turn() {
    let (browser, env) = open().await;
    let (token, other) = (start(&env, &running(&env, "that-turn")).await, start(&env, &running(&env, "other-turn")).await);
    let [by_words, by_number, enter, ..] = steps();
    browser.shows([plain()]);
    assert_eq!(asks(&env, &token, &by_number).await["behavior"], "allow");
    browser.shows([checkout()]);
    for (token, args) in [(&token, &by_words), (&token, &enter), (&other, &by_number)] {
        let (text, _) = by_itself(&env, token, args).await;
        assert!(browser.steps() == 0 && left_to_the_person(&text), "{args}: {text}");
    }
}

#[tokio::test]
async fn a_yes_on_a_card_is_for_one_step() {
    let (browser, env) = open().await;
    env.state.approval_wait_ms.store(20_000, Ordering::SeqCst);
    let token = start(&env, &running(&env, "one-yes")).await;
    browser.shows([checkout()]);
    for args in steps() {
        let ((text, failed), ()) = tokio::join!(step(&env, &token, &args), say_yes(&env));
        assert!(!failed && browser.steps() > 0, "{args}: {text}");
        let (text, _) = by_itself(&env, &token, &args).await;
        assert!(browser.steps() == 0 && left_to_the_person(&text), "{args}: {text}");
    }
    assert!(env.state.broker.pending_ids().await.is_empty(), "one card a step");
}

// Guards, green before the change too

#[tokio::test]
async fn a_step_on_an_ordinary_page_goes_on_by_itself() {
    let (browser, env) = open().await;
    let token = start(&env, &running(&env, "itself-ordinary")).await;
    browser.shows([plain()]);
    for args in steps() {
        let (text, failed) = by_itself(&env, &token, &args).await;
        assert!(!failed && browser.steps() > 0, "{args}: {text}");
    }
}

/// Scrolling, other keys and words typed where the cursor is press nothing.
#[tokio::test]
async fn a_step_that_presses_nothing_goes_on_by_itself() {
    let (browser, env) = open().await;
    let token = start(&env, &running(&env, "itself-presses-nothing")).await;
    browser.shows([Look::Fails]);
    for (args, reaches) in [(json!({"action": "key", "key": "Tab"}), true), (json!({"action": "type", "text": "Zoe"}), true), (json!({"action": "scroll"}), false)] {
        let (text, failed) = by_itself(&env, &token, &args).await;
        assert_eq!((failed, browser.steps() > 0), (false, reaches), "{args}: {text}");
    }
}

/// A click by number: nothing else about it needs what the check reads.
#[tokio::test]
async fn a_page_is_read_once_for_a_step_kwant_was_asked_about() {
    let (browser, env) = open().await;
    let token = start(&env, &running(&env, "read-once")).await;
    browser.shows([plain()]);
    let by_number = &steps()[1];
    browser.looked();
    let (text, failed) = step(&env, &token, by_number).await;
    assert_eq!((failed, browser.steps(), browser.looked()), (false, 1, 1), "{text}");
}

#[tokio::test]
async fn two_equal_steps_have_an_answer_each() {
    let (browser, env) = open().await;
    let token = start(&env, &running(&env, "two-equal")).await;
    browser.shows([plain()]);
    let by_number = &steps()[1];
    browser.looked();
    assert_eq!(asks(&env, &token, by_number).await["behavior"], "allow");
    assert_eq!(asks(&env, &token, by_number).await["behavior"], "allow");
    for _ in 0..2 {
        let (text, failed) = by_itself(&env, &token, by_number).await;
        assert_eq!((failed, browser.steps()), (false, 1), "{text}");
    }
    assert_eq!(browser.looked(), 2);
}

#[tokio::test]
async fn the_other_engines_have_a_page_read_once_too() {
    let (browser, env) = open().await;
    let token = start(&env, &running(&env, "other-engines")).await;
    browser.shows([plain()]);
    browser.looked();
    let (text, failed) = through_the_gateway(&env, &token, &steps()[1]).await;
    assert_eq!((failed, browser.steps(), browser.looked()), (false, 1, 1), "{text}");
    browser.shows([checkout()]);
    env.state.approval_wait_ms.store(20_000, Ordering::SeqCst);
    let token = start(&env, &running(&env, "other-engines-yes")).await;
    for args in steps() {
        let ((text, failed), ()) = tokio::join!(through_the_gateway(&env, &token, &args), say_yes(&env));
        assert!(!failed && browser.steps() > 0, "{args}: {text}");
    }
    env.state.approval_wait_ms.store(300, Ordering::SeqCst);
    let token = start(&env, &running(&env, "other-engines-no-answer")).await;
    let (text, failed) = through_the_gateway(&env, &token, &steps()[2]).await;
    assert!(failed && browser.steps() == 0 && text.contains("No one has answered the approval card"), "{text}");
}
