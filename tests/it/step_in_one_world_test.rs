//! step-in-one-world: kwnt lists a page's controls, looks at the one a step lands on, and clicks it or
//! types in it in one JavaScript world of its own, so a number is the same control throughout.

use crate::restart_browser_step_test::{call_tool, running, start};
use crate::step_waits_for_the_page_test::{checkout, home_made, open, plain, soon, step, steps, TIMED_OUT};
use serde_json::json;
use std::sync::atomic::Ordering;

#[tokio::test]
async fn a_step_and_the_look_before_it_share_kwnts_own_world() {
    let (browser, env) = open().await;
    let token = start(&env, &running(&env, "one-world")).await;
    browser.shows([plain()]);
    let replace = json!({"action": "type", "ref": 3, "text": "Zoe", "replace": true});
    for args in steps().into_iter().chain([replace]) {
        browser.ran();
        let (text, failed) = step(&env, &token, &args).await;
        assert!(!failed && browser.steps() > 0, "{args}: {text}");
        let (own, elsewhere) = browser.ran();
        assert!(own > 1 && elsewhere == 0, "{args}: {own} scripts there, {elsewhere} elsewhere");
    }
}

/// The page was just loading the next one.
#[tokio::test]
async fn a_step_asks_for_the_world_once_more() {
    let (browser, env) = open().await;
    let token = start(&env, &running(&env, "world-once-more")).await;
    browser.shows([checkout()]);
    for args in steps() {
        browser.ran();
        browser.no_world.store(1, Ordering::SeqCst);
        let (text, failed) = step(&env, &token, &args).await;
        assert_eq!(browser.steps(), 0, "{args} reached the page: {text}");
        assert!(failed && text.contains("No one has answered the approval card"), "{args}: {text}");
        let (own, elsewhere) = browser.ran();
        assert!(own > 0 && elsewhere == 0, "{args}: {own} scripts there, {elsewhere} elsewhere");
    }
}

#[tokio::test]
async fn a_step_ends_as_a_timeout_when_its_page_has_no_world() {
    let (browser, env) = open().await;
    let token = start(&env, &running(&env, "no-world")).await;
    browser.shows([plain()]);
    browser.no_world.store(usize::MAX, Ordering::SeqCst);
    for args in steps() {
        let (text, failed) = step(&env, &token, &args).await;
        assert_eq!(browser.steps(), 0, "{args} reached the page: {text}");
        assert!(failed && text.starts_with(TIMED_OUT), "{args}: {text}");
    }
}

/// Asking a control for its form can run the page's own script, which may draw the page anew. So only
/// the payment check asks, also when the step comes without one before it.
#[tokio::test]
async fn only_the_payment_check_asks_the_page_for_a_form() {
    let (browser, env) = open().await;
    let token = start(&env, &running(&env, "one-form")).await;
    browser.shows([home_made()]);
    for args in steps() {
        browser.asked_for_a_form();
        let (text, failed) = soon(call_tool(env.app.clone(), token.clone(), "browser_act", args.clone())).await;
        assert!(!failed && browser.steps() > 0, "{args}: {text}");
        assert_eq!(browser.asked_for_a_form(), 1, "{args}");
    }
}
