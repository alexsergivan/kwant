//! open-page-is-picked-up: a page can still be open while kwnt holds no connection to it: after a
//! restart, once it rested, or after it hung. The next click, Enter or Space picks that page up
//! first, so it goes there like on any other page.

use crate::common::*;
use crate::restart_browser_step_test::{call_tool, env_at, running, start};
use crate::step_waits_for_the_page_test::{asks, checkout, open, plain, soon, step, steps, Browser, Look, TIMED_OUT};
use kwnt::broker::PermissionBroker;
use kwnt::db::{missions::NewTask, spaces::SpaceId, Database};
use kwnt::router::LayaRouter;
use kwnt::sandbox::{computer, computer::ComputerMode, service::{BrowserService, BROWSER_BUSY, BROWSER_DOWN_RETRY}};
use kwnt::server::{browser_down, browser_pages, busy_retry, create_router, AppState};
use kwnt::tools::ToolRunner;
use serde_json::{json, Value};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;

async fn connected(env: &Env) -> bool {
    env.state.browser_controllers.lock().await.contains_key(&env.a)
}

async fn loses_touch(env: &Env) {
    env.state.browser_controllers.lock().await.clear();
}

/// The step gets its card, which nobody answers here, and doesn't reach the page.
async fn gets_a_card(browser: &Browser, env: &Env, token: &str, args: &Value) {
    assert!(!connected(env).await, "{args}: kwnt holds no connection to the page");
    let (text, failed) = step(env, token, args).await;
    assert_eq!(browser.steps(), 0, "{args} reached the page: {text}");
    assert!(failed && text.contains("No one has answered the approval card"), "{args}: {text}");
}

/// kwnt started anew on the same data folder, with the same browser still running.
async fn restarted(browser: &Browser, env: Env) -> Env {
    let url = browser.serve().await;
    kwnt::sandbox::quick_answers_at(&url, Duration::from_secs(1));
    started_at(url, env).await
}

/// kwnt started anew on the same data folder, with its browser at `url`.
async fn started_at(url: String, env: Env) -> Env {
    let config = env.state.config.clone();
    let db = Database::init(&config.data_dir).await.unwrap();
    let tools = ToolRunner::new(config.data_dir.join("workspace"));
    let mut state = AppState::new(config.clone(), db, tools, PermissionBroker::new(), LayaRouter::new(config.laya_url.clone()));
    state.browser_service = Arc::new(BrowserService::new(config.data_dir.clone(), Some(url)));
    state.job_pages.set_retry_window(Duration::from_millis(1));
    state.approval_wait_ms.store(300, Ordering::SeqCst);
    Env { app: create_router(state.clone()), state, ..env }
}

#[tokio::test]
async fn a_page_picked_up_again_asks_like_any_other() {
    let (browser, env) = open().await;
    let token = start(&env, &running(&env, "picked-up")).await;
    browser.shows([checkout()]);
    for args in steps() {
        loses_touch(&env).await;
        gets_a_card(&browser, &env, &token, &args).await;
    }
}

#[tokio::test]
async fn a_page_picked_up_after_a_restart_asks_like_any_other() {
    let (browser, mut env) = open().await;
    browser.shows([checkout()]);
    for (i, args) in steps().into_iter().enumerate() {
        env = restarted(&browser, env).await;
        let token = start(&env, &running(&env, &format!("picked-up-restart-{i}"))).await;
        gets_a_card(&browser, &env, &token, &args).await;
    }
}

/// A new run starts in this computer's usual mode and learns the person's choice later. Each mode
/// keeps its own pages.
#[tokio::test]
async fn a_page_from_before_a_restart_is_found_in_the_saved_mode() {
    let (browser, mut env) = open().await;
    env.state.db.set_setting(computer::SETTING_KEY, "vm").await.unwrap();
    browser.shows([checkout()]);
    for (i, args) in steps().into_iter().enumerate() {
        env = restarted(&browser, env).await;
        env.state.browser_service.set_mode(ComputerMode::Local).await;
        let token = start(&env, &running(&env, &format!("saved-mode-{i}"))).await;
        gets_a_card(&browser, &env, &token, &args).await;
    }
}

#[tokio::test]
async fn a_page_that_rested_asks_like_any_other() {
    let (browser, env) = open().await;
    let token = start(&env, &running(&env, "rested")).await;
    browser.shows([checkout()]);
    for args in steps() {
        assert_eq!(browser_pages::close_idle_connections(&env.state, Duration::ZERO).await, 1);
        gets_a_card(&browser, &env, &token, &args).await;
    }
}

/// It hung while the bot read it, and answers again when the next step comes. A turn of its own for
/// each step: a turn stops a read that failed three times the same way.
#[tokio::test]
async fn a_page_that_hung_asks_like_any_other_once_it_is_back() {
    let (browser, env) = open().await;
    browser.shows([checkout()]);
    for (i, args) in steps().into_iter().enumerate() {
        let token = start(&env, &running(&env, &format!("hung-{i}"))).await;
        browser.hangs.store(true, Ordering::SeqCst);
        let (text, failed) = soon(call_tool(env.app.clone(), token.clone(), "browser_page", json!({}))).await;
        assert!(failed, "{text}");
        browser.hangs.store(false, Ordering::SeqCst);
        gets_a_card(&browser, &env, &token, &args).await;
    }
}

/// kwnt's answer when it is asked about the step says why the page can't be opened, in the words the
/// step itself has for it, and nobody is asked. Returns how the step was noted.
async fn ends_with(browser: &Browser, env: &Env, turn: &str, token: &str, args: &Value, words: &str) -> Option<busy_retry::Step> {
    let answer = asks(env, token, args).await;
    assert_eq!(answer["behavior"], "deny", "{args}: {answer}");
    assert!(answer["message"].as_str().unwrap().starts_with(words), "{args}: {answer}");
    let noted = busy_retry::take(turn);
    let (text, failed) = soon(call_tool(env.app.clone(), token.into(), "browser_act", args.clone())).await;
    assert!(failed && text.starts_with(words), "{args}, the step itself: {text}");
    assert_eq!(busy_retry::take(turn), noted, "{args}: noted as the step itself is");
    assert_eq!(browser.steps(), 0, "{args} reached the page");
    assert!(env.state.broker.pending_ids().await.is_empty(), "{args}: no card");
    noted
}

/// kwnt may try such a step again by itself, so it is noted like any other on a busy browser.
#[tokio::test]
async fn a_step_says_the_browser_is_busy_when_its_page_cannot_be_opened() {
    let (browser, env) = open().await;
    browser.hangs.store(true, Ordering::SeqCst);
    for (i, args) in steps().into_iter().enumerate() {
        let turn = format!("cannot-be-opened-{i}");
        let token = start(&env, &running(&env, &turn)).await;
        loses_touch(&env).await;
        let noted = ends_with(&browser, &env, &turn, &token, &args, BROWSER_BUSY).await;
        assert_eq!(noted.map(|step| step.args), Some(args.to_string()));
    }
}

/// A routine's run is told apart too: it stopped because the browser was down.
#[tokio::test]
async fn a_step_says_the_browser_is_down_when_nothing_answers_there() {
    let (browser, env) = open().await;
    let env = started_at("http://127.0.0.1:9".into(), env).await;
    for (i, args) in steps().into_iter().enumerate() {
        let (turn, run) = (format!("browser-down-{i}"), format!("run-browser-down-{i}"));
        let token = start(&env, &running(&env, &turn)).await;
        let _watched = browser_down::watch(&turn, &run);
        assert_eq!(asks(&env, &token, &args).await["behavior"], "deny", "{args}");
        assert!(browser_down::take(&run), "{args}: the run knows");
        assert_eq!(ends_with(&browser, &env, &turn, &token, &args, BROWSER_DOWN_RETRY).await, None, "{args}");
    }
}

/// Nobody said no to it, so the bot's task doesn't say so either.
#[tokio::test]
async fn a_step_that_was_not_started_is_not_kept_as_a_no() {
    let (browser, env) = open().await;
    let new = NewTask {
        title: "Fill in the form".into(),
        state: "ready".into(),
        owner_kwant_id: Some(env.a.clone()),
        max_attempts: 3,
        source_kind: "person".into(),
        created_by: "person".into(),
        ..Default::default()
    };
    let task = env.state.db.create_task(&SpaceId::default_space(), &new).await.unwrap().id;
    env.state.db.claim_task(&task, &env.a, Some("not-a-no"), None, 60_000, false, "kwant").await.unwrap().unwrap();
    let (token, began) = (start(&env, &running(&env, "not-a-no")).await, chrono::Utc::now());
    browser.shows([plain()]);
    let (text, failed) = step(&env, &token, &steps()[0]).await;
    assert!(!failed, "{text}");
    assert!(!env.state.db.tool_calls_of(&task).await.unwrap().is_empty(), "the task keeps what its turn did");
    browser.shows([Look::Fails]);
    let (text, _) = step(&env, &token, &steps()[1]).await;
    assert!(text.starts_with(TIMED_OUT), "{text}");
    assert_eq!(env.state.db.denied_since(&task, began).await.unwrap(), None);
}

// Guards, green before the change too

#[tokio::test]
async fn a_step_on_an_ordinary_page_picked_up_again_goes_on() {
    let (browser, env) = open().await;
    let token = start(&env, &running(&env, "picked-up-ordinary")).await;
    browser.shows([plain()]);
    for args in steps() {
        loses_touch(&env).await;
        let (text, failed) = step(&env, &token, &args).await;
        assert!(!failed && browser.steps() > 0, "{args}: {text}");
    }
}

/// The browser restarted too: the step opens an empty page, and nothing asks or waits there.
#[tokio::test]
async fn a_step_whose_page_the_browser_no_longer_has_goes_on() {
    let (browser, env) = open().await;
    let token = start(&env, &running(&env, "page-lost")).await;
    browser.shows([plain()]);
    for args in steps() {
        loses_touch(&env).await;
        browser.loses_its_pages();
        let (text, failed) = step(&env, &token, &args).await;
        assert!(!failed && browser.steps() > 0, "{args}: {text}");
    }
}

/// Scrolling, other keys and words typed where the cursor is press nothing.
#[tokio::test]
async fn a_step_that_presses_nothing_picks_no_page_up_first() {
    let (browser, env) = open().await;
    let token = start(&env, &running(&env, "picks-nothing-up")).await;
    browser.shows([checkout()]);
    loses_touch(&env).await;
    for args in [json!({"action": "key", "key": "Tab"}), json!({"action": "type", "text": "Zoe"}), json!({"action": "scroll"})] {
        assert_eq!(asks(&env, &token, &args).await["behavior"], "allow", "{args}");
        assert!(!connected(&env).await, "{args}");
    }
}

#[tokio::test]
async fn with_no_page_open_none_is_opened_first() {
    let browser = Browser::default();
    let env = env_at(browser.serve().await).await;
    let token = start(&env, &running(&env, "no-page-open")).await;
    for args in steps() {
        assert_eq!(asks(&env, &token, &args).await["behavior"], "allow", "{args}");
        assert!(!connected(&env).await && !env.state.browser_service.has_page(&env.a).await, "{args}");
    }
}
