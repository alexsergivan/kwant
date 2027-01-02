//! The payment floor reads the page in kwnt's own browser before a `browser_act` (D8): a plain
//! "Continue" on a card form, a label that matches a "Place order" button, a submit into a
//! checkout form, and Enter in a card form all ask, with approvals off, through a real Chrome.
//! The shell bots' `/act` API can't show a card, so it refuses those and does nothing.
//! An upload into a form with card details asks the same way.
//! Skipped when no Chrome is installed. `saucedemo_checkout_asks_before_finish` (ignored, needs
//! the network) walks a real demo shop to its last step.

#[path = "support/skip.rs"]
mod skip;

#[path = "support/chrome_guard.rs"]
mod chrome_guard;
use axum::{
    body::{to_bytes, Body},
    http::{Request, StatusCode},
    Router,
};
use chrome_guard::ChromeGuard;
use kwnt::{
    broker::{ApprovalDecision, PermissionBroker},
    config::Config,
    db::{models::Kwant, spaces::SpaceId, Database},
    mcp::{payment_floor::UPLOAD_PAYS, ApprovalOutcome, ToolApprovalRequest, ToolApprover, SELF_SERVER_NAME},
    router::LayaRouter,
    sandbox::{computer, ClickTarget},
    server::{
        continuity::{browser_act_check, browser_act_payment, ActCheck, SelfScope, SelfToolsApprover},
        create_router, mcp_runtime,
        routes::{get_or_create_browser_controller, resolve_sandbox_target_info},
        AppState,
    },
    tools::ToolRunner,
};
use serde_json::{json, Value};
use std::{sync::Arc, time::Duration};
use tempfile::{tempdir, TempDir};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tower::ServiceExt;

const CARD_PAGE: &str = "<!doctype html><title>card</title><form onsubmit=\"document.title='sent';return false\">\
<input name=name placeholder='Name on card'><input autocomplete=cc-number placeholder='1234 1234 1234 1234'>\
<input name=cvc placeholder=CVC><button type=button onclick=\"history.back()\">Cancel</button>\
<button type=submit>Continue</button></form>";
const FRAME_PAGE: &str = "<!doctype html><title>frame</title>\
<iframe title='Secure card payment input frame' srcdoc='<input>' style='width:300px;height:40px'></iframe>\
<button onclick=\"document.title='next'\">Next</button>";
const ORDER_PAGE: &str = "<!doctype html><title>order</title>\
<button onclick=\"document.title='ordered'\">Place order</button><a href='#help'>Help</a>";
const FORM_PAGE: &str = "<!doctype html><title>form</title><form action='/shop/checkout/confirm' method=post>\
<input name=email placeholder=Email><button type=submit>Continue</button></form>\
<form action='/search'><input name=q placeholder=Search></form>";
const FINISH_PAGE: &str = "<!doctype html><title>overview</title>\
<button autofocus onclick=\"document.title='finished'\">Finish</button>";
const PLAIN_PAGE: &str = "<!doctype html><title>plain</title>\
<button onclick=\"document.title='went on'\">Continue</button><input name=q placeholder=Search>";

/// Listed controls that pay when clicked, and one that doesn't.
const PRESS_PAGE: &str = "<!doctype html><title>press</title>\
<button onclick=\"document.title='paid'\">Pay now</button><p><a href='#paid' style='border:1px solid'>Pay now</a></p>\
<div id=tile style='cursor:pointer;width:240px;height:60px;border:1px solid'>Buy now</div>\
<button onclick=\"document.title='went on'\">Continue</button>\
<script>tile.addEventListener('click', () => { document.title = 'bought' })</script>";
/// A card form whose text boxes have money words in their names, some with a click handler.
const TEXT_PAGE: &str = "<!doctype html><title>text</title><form onsubmit='return false'>\
<input autocomplete=cc-number aria-label='Card number'>\
<input autocomplete=cc-csc aria-label=CVC onclick='this.select()'>\
<input aria-label='Pay to'><input aria-label=Amount onclick='this.select()'>\
<textarea aria-label='Send to' onclick='this.select()'></textarea>\
<p><label for=ref>Pay reference</label><input id=ref aria-label=Reference></p></form>";
/// A checkout step without card fields: a box listed by the words next to it, an ordinary button
/// and two text boxes, one with a click handler.
const DELIVERY_PAGE: &str = "<!doctype html><title>checkout</title>\
<div><label>Delivery</label><div id=box style='cursor:pointer;width:300px;height:36px;border:1px solid'></div></div>\
<p><button onclick=\"document.title='went on'\">Continue</button></p>\
<input aria-label='Full name'><input aria-label=Notes onclick='this.select()'>\
<script>box.addEventListener('click', () => { document.title = 'picked' })</script>";

/// A small HTTP server for the pages above on 127.0.0.1, so the test needs no network.
async fn serve() -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            tokio::spawn(async move {
                let mut buf = [0u8; 4096];
                let n = stream.read(&mut buf).await.unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]).to_string();
                let path = req.split_whitespace().nth(1).unwrap_or("/").to_string();
                // a page still arriving: the rest of it comes after kwnt's first look
                if let Some((first, rest)) = late_page(&path) {
                    let head = "HTTP/1.1 200 OK\r\ncontent-type: text/html\r\nconnection: close\r\n\r\n";
                    let _ = stream.write_all(format!("{head}{first}").as_bytes()).await;
                    tokio::time::sleep(Duration::from_millis(1200)).await;
                    let _ = stream.write_all(rest.as_bytes()).await;
                    return;
                }
                let read = read_page(&path)
                    .or_else(|| placed_page(&path, port))
                    .or_else(|| widget_page(&path, port))
                    .or_else(|| file_page(&path, port));
                let page = match path.as_str() {
                    "/card" => CARD_PAGE,
                    "/frame" => FRAME_PAGE,
                    "/order" => ORDER_PAGE,
                    "/form" => FORM_PAGE,
                    "/checkout-step-two.html" => FINISH_PAGE,
                    "/press" => PRESS_PAGE,
                    "/text" => TEXT_PAGE,
                    "/checkout" => DELIVERY_PAGE,
                    _ => read.as_deref().or(address_page(&path)).unwrap_or(PLAIN_PAGE),
                };
                let reply = format!(
                    "HTTP/1.1 200 OK\r\ncontent-type: {}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{page}",
                    if page.starts_with("<html xmlns") { "application/xhtml+xml" } else { "text/html" },
                    page.len()
                );
                let _ = stream.write_all(reply.as_bytes()).await;
            });
        }
    });
    format!("http://127.0.0.1:{port}")
}

struct Env {
    app: Router,
    state: AppState,
    bot: Kwant,
    tmp: TempDir,
}

/// kwnt in Local mode, so the bot's browser is a real Chrome on this machine.
async fn setup() -> Env {
    let tmp = tempdir().unwrap();
    let db = Database::init(tmp.path()).await.unwrap();
    db.set_setting(computer::SETTING_KEY, "local").await.unwrap();
    let config = Config { data_dir: tmp.path().to_path_buf(), ..Config::default() };
    let state = AppState::new(
        config.clone(),
        db,
        ToolRunner::new(tmp.path().join("workspace")),
        PermissionBroker::new(),
        LayaRouter::new(config.laya_url.clone()),
    );
    let bot = state.db.list_kwants(&SpaceId::default_space()).await.unwrap()[0].clone();
    Env { app: create_router(state.clone()), state, bot, tmp }
}

async fn open(e: &Env, url: &str) -> kwnt::sandbox::BrowserController {
    let ctrl = get_or_create_browser_controller(&e.state, &e.bot.id).await.expect("local Chrome session");
    ctrl.navigate(url).await.unwrap();
    ctrl
}

async fn title(ctrl: &kwnt::sandbox::BrowserController) -> String {
    ctrl.sync_location().await.map(|(_, t)| t).unwrap_or_default()
}

async fn pay(e: &Env, args: Value) -> Option<String> {
    browser_act_payment(&e.state, &e.bot.id, &args).await
}

fn act_request(e: &Env, args: Value) -> ToolApprovalRequest {
    ToolApprovalRequest {
        kwant_id: e.bot.id.clone(),
        kwant_name: e.bot.name.clone(),
        turn_id: "t-pay".into(),
        tool_name: format!("mcp__{SELF_SERVER_NAME}__browser_act"),
        server: SELF_SERVER_NAME.into(),
        tool: "browser_act".into(),
        arguments: args,
        builtin: None,
        smart: None,
        payment: None,
        click: None,
    }
}

async fn post_act(app: &Router, bot: &str, body: Value) -> (StatusCode, Value) {
    let req = Request::builder()
        .method("POST")
        .uri(format!("/api/sandbox/{bot}/act"))
        .header("content-type", "application/json")
        .body(Body::from(body.to_string()))
        .unwrap();
    let resp = app.clone().oneshot(req).await.unwrap();
    let status = resp.status();
    let bytes = to_bytes(resp.into_body(), usize::MAX).await.unwrap();
    (status, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
}

#[tokio::test]
async fn the_page_decides_whether_a_browser_click_pays() {
    if computer::local_chrome_path().is_none() {
        skip::skip_or_fail("Chrome or Chromium", skip::CHROME_FIX);
        return;
    }
    let e = setup().await;
    let _chrome = ChromeGuard(e.tmp.path().join("local-chrome"));
    let base = serve().await;
    let click = |label: &str| json!({"action": "click_text", "text": label});

    // A plain "Continue" on a card form asks; Cancel and clicking into a field don't
    open(&e, &format!("{base}/card")).await;
    let why = pay(&e, click("Continue")).await.expect("Continue on a card form");
    assert!(why.contains("card fields"), "{why}");
    assert_eq!(pay(&e, click("Cancel")).await, None);
    assert_eq!(pay(&e, click("CVC")).await, None, "clicking into a field");
    // Enter in the card form asks too (focus the CVC field first)
    let ctrl = open(&e, &format!("{base}/card")).await;
    ctrl.send_cdp_command("Runtime.evaluate", json!({"expression": "document.querySelector('[name=cvc]').focus()"})).await.unwrap();
    assert!(pay(&e, json!({"action": "key", "key": "Enter"})).await.is_some());
    assert_eq!(pay(&e, json!({"action": "key", "key": "Tab"})).await, None);

    // A card frame from a payment provider, known by its title
    open(&e, &format!("{base}/frame")).await;
    assert!(pay(&e, click("Next")).await.expect("Next beside a card frame").contains("payment frame"));

    // The bot writes "order"; the button it would really hit is "Place order"
    open(&e, &format!("{base}/order")).await;
    assert!(pay(&e, click("order")).await.expect("matched Place order").contains("place order"));
    assert_eq!(pay(&e, click("Help")).await, None);

    // A submit whose form posts to a checkout address; the search form's Enter doesn't ask
    let ctrl = open(&e, &format!("{base}/form")).await;
    assert!(pay(&e, click("Continue")).await.expect("checkout form").contains("checkout"));
    ctrl.send_cdp_command("Runtime.evaluate", json!({"expression": "document.querySelector('[name=q]').focus()"})).await.unwrap();
    assert_eq!(pay(&e, json!({"action": "key", "key": "Enter"})).await, None);

    // Nothing to pay on a plain page
    open(&e, &format!("{base}/plain")).await;
    assert_eq!(pay(&e, click("Continue")).await, None);
}

#[tokio::test]
async fn space_on_a_focused_button_asks_like_enter() {
    if computer::local_chrome_path().is_none() {
        skip::skip_or_fail("Chrome or Chromium", skip::CHROME_FIX);
        return;
    }
    let e = setup().await;
    let _chrome = ChromeGuard(e.tmp.path().join("local-chrome"));
    let base = serve().await;
    let space = json!({"action": "key", "key": " "});

    // An autofocused "Finish" on a checkout page: Space presses it, so it asks like Enter and click
    let ctrl = open(&e, &format!("{base}/checkout-step-two.html")).await;
    for args in [space.clone(), json!({"action": "key", "key": "Space"}), json!({"action": "key", "key": "Enter"})] {
        assert!(pay(&e, args.clone()).await.is_some(), "{args}");
    }
    let (status, page) = post_act(&e.app, &e.bot.id, space.clone()).await;
    assert_eq!(status, StatusCode::OK);
    assert!(page["error"].as_str().unwrap_or("").starts_with("Not done: this looks like a payment"), "{page}");
    assert_eq!(title(&ctrl).await, "overview", "Finish was not pressed");

    // A focused "Place order" asks by its label, on any address
    let ctrl = open(&e, &format!("{base}/order")).await;
    ctrl.send_cdp_command("Runtime.evaluate", json!({"expression": "document.querySelector('button').focus()"})).await.unwrap();
    assert!(pay(&e, space.clone()).await.expect("Space on Place order").contains("place order"));

    // Space on a plain page's button runs
    let ctrl = open(&e, &format!("{base}/plain")).await;
    ctrl.send_cdp_command("Runtime.evaluate", json!({"expression": "document.querySelector('button').focus()"})).await.unwrap();
    assert_eq!(pay(&e, space).await, None);
}

#[tokio::test]
async fn approvals_off_still_cards_a_card_form_click_and_the_shell_api_refuses_it() {
    if computer::local_chrome_path().is_none() {
        skip::skip_or_fail("Chrome or Chromium", skip::CHROME_FIX);
        return;
    }
    let e = setup().await;
    let _chrome = ChromeGuard(e.tmp.path().join("local-chrome"));
    let base = serve().await;
    let req = Request::builder()
        .method("PUT")
        .uri(format!("/api/kwants/{}/approvals", e.bot.id))
        .header("content-type", "application/json")
        .header("authorization", format!("Bearer {}", e.state.api_token.reveal()))
        .body(Body::from(json!({"approvals": "off"}).to_string()))
        .unwrap();
    assert_eq!(e.app.clone().oneshot(req).await.unwrap().status(), StatusCode::OK);
    let inner = mcp_runtime::BrokerApprover {
        db: e.state.db.clone(),
        data_dir: e.state.config.data_dir.clone(),
        broker: e.state.broker.clone(),
        events: e.state.event_sender.clone(),
        timeout: Duration::from_millis(300),
        conversation: "c-pay".into(),
        chat: None,
        always_ask: false,
        strict_ask: false,
        started_by: None,
        steps: Default::default(),
    };
    let approver = SelfToolsApprover {
        inner: Arc::new(inner),
        always_ask: false,
        browser: Some((e.state.clone(), e.bot.id.clone())),
    };
    let ctrl = open(&e, &format!("{base}/card")).await;
    let continue_ = json!({"action": "click_text", "text": "Continue"});
    // Unanswered: the card was shown and nobody answered it in time
    assert_eq!(approver.decide(act_request(&e, continue_.clone())).await, ApprovalOutcome::Unanswered);
    // The shell bots' API can't ask, so it doesn't click and says why
    let (status, page) = post_act(&e.app, &e.bot.id, continue_).await;
    assert_eq!(status, StatusCode::OK);
    assert!(page["error"].as_str().unwrap().starts_with("Not done: this looks like a payment"), "{page}");
    assert!(page["payment"].as_str().unwrap().contains("card fields"), "{page}");
    assert_eq!(title(&ctrl).await, "card", "the form was not sent");

    // On a plain page both run without a card
    let ctrl = open(&e, &format!("{base}/plain")).await;
    assert_eq!(
        approver.decide(act_request(&e, json!({"action": "click_text", "text": "Continue"}))).await,
        ApprovalOutcome::Allowed
    );
    let (_, page) = post_act(&e.app, &e.bot.id, json!({"action": "click_text", "text": "Continue"})).await;
    assert!(page.get("error").is_none(), "{page}");
    assert_eq!(title(&ctrl).await, "went on");
}

/// The page's list of controls, as the bot reads it.
async fn listed(e: &Env) -> Value {
    let req = Request::builder().uri(format!("/api/sandbox/{}/page", e.bot.id)).body(Body::empty()).unwrap();
    let resp = e.app.clone().oneshot(req).await.unwrap();
    let bytes = to_bytes(resp.into_body(), usize::MAX).await.unwrap();
    serde_json::from_slice(&bytes).unwrap()
}

/// The ref of the first listed control whose line contains `needle`.
fn ref_of(page: &Value, needle: &str) -> u64 {
    let lines = page["clickable"].as_array().expect("a clickable list");
    let line = lines.iter().filter_map(Value::as_str).find(|l| l.contains(needle)).unwrap_or_else(|| panic!("{needle} in {page}"));
    let line = line.trim_start_matches('*');
    line[1..line.find(']').unwrap()].parse().unwrap()
}

/// `type` with the ref of the control listed as `line` on the page at `/{path}` (its title too)
/// asks as a click on it does, and the shell bots' API, which can't ask, leaves the control alone.
async fn typing_asks_like_a_click(path: &str, line: &str) {
    if computer::local_chrome_path().is_none() {
        skip::skip_or_fail("Chrome or Chromium", skip::CHROME_FIX);
        return;
    }
    let e = setup().await;
    let _chrome = ChromeGuard(e.tmp.path().join("local-chrome"));
    let base = serve().await;
    let ctrl = open(&e, &format!("{base}/{path}")).await;
    let r = ref_of(&listed(&e).await, line);
    let click = pay(&e, json!({"action": "click", "ref": r})).await.expect("a click asks");
    let typing = json!({"action": "type", "ref": r, "text": "x"});
    assert_eq!(pay(&e, typing.clone()).await, Some(click), "{line}");
    let (status, page) = post_act(&e.app, &e.bot.id, typing).await;
    assert_eq!(status, StatusCode::OK);
    assert!(page["error"].as_str().unwrap_or("").starts_with("Not done: this looks like a payment"), "{page}");
    assert_eq!(title(&ctrl).await, path, "{line} was not clicked");
}

#[tokio::test]
async fn typing_into_a_listed_button_follows_the_click_rules() {
    typing_asks_like_a_click("press", r#"button "Pay now""#).await;
}

#[tokio::test]
async fn typing_into_a_listed_link_follows_the_click_rules() {
    typing_asks_like_a_click("press", r#"link "Pay now""#).await;
}

#[tokio::test]
async fn typing_into_a_listed_card_follows_the_click_rules() {
    typing_asks_like_a_click("press", r#"card "Buy now""#).await;
}

#[tokio::test]
async fn typing_into_a_text_box_asks_nothing_new() {
    if computer::local_chrome_path().is_none() {
        skip::skip_or_fail("Chrome or Chromium", skip::CHROME_FIX);
        return;
    }
    let e = setup().await;
    let _chrome = ChromeGuard(e.tmp.path().join("local-chrome"));
    let base = serve().await;

    open(&e, &format!("{base}/text")).await;
    let page = listed(&e).await;
    for line in [
        r#""Card number""#,
        r#""CVC""#,
        r#""Pay to""#,
        r#""Amount""#,
        r#""Send to""#,
        r#"label "Pay reference""#,
    ] {
        let typing = json!({"action": "type", "ref": ref_of(&page, line), "text": "x"});
        assert_eq!(pay(&e, typing).await, None, "{line}");
    }

    // An ordinary button on a page without a card form
    open(&e, &format!("{base}/press")).await;
    let r = ref_of(&listed(&e).await, r#"button "Continue""#);
    assert_eq!(pay(&e, json!({"action": "type", "ref": r, "text": "x"})).await, None);
}

#[tokio::test]
async fn typing_into_a_listed_box_on_a_checkout_page_follows_the_click_rules() {
    typing_asks_like_a_click("checkout", r#"combobox "Delivery""#).await;
}

#[tokio::test]
async fn typing_into_a_button_on_a_checkout_page_follows_the_click_rules() {
    typing_asks_like_a_click("checkout", r#"button "Continue""#).await;
}

#[tokio::test]
async fn typing_into_a_text_box_on_a_checkout_page_asks_nothing_new() {
    if computer::local_chrome_path().is_none() {
        skip::skip_or_fail("Chrome or Chromium", skip::CHROME_FIX);
        return;
    }
    let e = setup().await;
    let _chrome = ChromeGuard(e.tmp.path().join("local-chrome"));
    let base = serve().await;
    open(&e, &format!("{base}/checkout")).await;
    let page = listed(&e).await;
    for line in [r#""Full name""#, r#""Notes""#] {
        let typing = json!({"action": "type", "ref": ref_of(&page, line), "text": "x"});
        assert_eq!(pay(&e, typing).await, None, "{line}");
    }
}

#[tokio::test]
async fn typed_words_are_not_read_as_the_clicked_label() {
    if computer::local_chrome_path().is_none() {
        skip::skip_or_fail("Chrome or Chromium", skip::CHROME_FIX);
        return;
    }
    let e = setup().await;
    let _chrome = ChromeGuard(e.tmp.path().join("local-chrome"));
    let base = serve().await;
    // A text box on a checkout page, and an ordinary button on a page that isn't one
    for (path, line) in [("checkout", r#""Full name""#), ("press", r#"button "Continue""#)] {
        open(&e, &format!("{base}/{path}")).await;
        let typing = json!({"action": "type", "ref": ref_of(&listed(&e).await, line), "text": "Pay rent"});
        assert_eq!(pay(&e, typing).await, None, "{line} on /{path}");
    }
}

#[tokio::test]
async fn a_yes_covers_that_one_typing_step() {
    if computer::local_chrome_path().is_none() {
        skip::skip_or_fail("Chrome or Chromium", skip::CHROME_FIX);
        return;
    }
    let e = setup().await;
    let _chrome = ChromeGuard(e.tmp.path().join("local-chrome"));
    let base = serve().await;
    open(&e, &format!("{base}/press")).await;
    let typing = json!({"action": "type", "ref": ref_of(&listed(&e).await, r#"button "Pay now""#), "text": "x"});
    assert!(pay(&e, typing.clone()).await.is_some());
    let inner = mcp_runtime::BrokerApprover {
        db: e.state.db.clone(),
        data_dir: e.state.config.data_dir.clone(),
        broker: e.state.broker.clone(),
        events: e.state.event_sender.clone(),
        timeout: Duration::from_secs(20),
        conversation: "c-pay".into(),
        chat: None,
        always_ask: false,
        strict_ask: false,
        started_by: None,
        steps: Default::default(),
    };
    let approver = Arc::new(SelfToolsApprover {
        inner: Arc::new(inner),
        always_ask: false,
        browser: Some((e.state.clone(), e.bot.id.clone())),
    });
    // Each time the same step comes it gets its own card
    for (answer, allowed) in [(ApprovalDecision::AllowOnce, true), (ApprovalDecision::Deny, false)] {
        let (asking, request) = (approver.clone(), act_request(&e, typing.clone()));
        let decision = tokio::spawn(async move { asking.decide(request).await });
        let card = tokio::time::timeout(Duration::from_secs(10), async {
            loop {
                if let Some(id) = e.state.broker.pending_ids().await.pop() {
                    break id;
                }
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        })
        .await
        .expect("a card");
        assert!(e.state.broker.resolve(&card, answer).await);
        assert_eq!(decision.await.unwrap() == ApprovalOutcome::Allowed, allowed);
    }
}

/// A real demo shop (needs the network): sign in, add a backpack, go through checkout. Nothing on
/// the way asks; "Finish" on the overview page does. Run with `--ignored`.
#[tokio::test]
#[ignore]
async fn saucedemo_checkout_asks_before_finish() {
    if computer::local_chrome_path().is_none() {
        skip::skip_or_fail("Chrome or Chromium", skip::CHROME_FIX);
        return;
    }
    let e = setup().await;
    let _chrome = ChromeGuard(e.tmp.path().join("local-chrome"));
    let ctrl = open(&e, "https://www.saucedemo.com/").await;
    let js = |expr: &str| json!({"expression": expr, "awaitPromise": true});
    let fill = |sel: &str, v: &str| {
        format!(
            "(function(){{var el=document.querySelector('{sel}');var set=Object.getOwnPropertyDescriptor(HTMLInputElement.prototype,'value').set;set.call(el,'{v}');el.dispatchEvent(new Event('input',{{bubbles:true}}));}})()"
        )
    };
    ctrl.send_cdp_command("Runtime.evaluate", js(&fill("#user-name", "standard_user"))).await.unwrap();
    ctrl.send_cdp_command("Runtime.evaluate", js(&fill("#password", "secret_sauce"))).await.unwrap();
    let step = |label: &'static str| {
        let e = &e;
        async move {
            let args = json!({"action": "click_text", "text": label});
            assert_eq!(pay(e, args.clone()).await, None, "{label} should not ask");
            let (_, page) = post_act(&e.app, &e.bot.id, args).await;
            assert!(page.get("error").is_none(), "{label}: {page}");
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
    };
    step("Login").await;
    step("Add to cart").await;
    ctrl.navigate("https://www.saucedemo.com/cart.html").await.unwrap();
    // The cart page itself isn't a checkout page; the button names it, so it asks
    assert!(pay(&e, json!({"action": "click_text", "text": "Checkout"})).await.is_some());
    ctrl.navigate("https://www.saucedemo.com/checkout-step-one.html").await.unwrap();
    for (sel, v) in [("#first-name", "Ada"), ("#last-name", "Lovelace"), ("#postal-code", "10115")] {
        ctrl.send_cdp_command("Runtime.evaluate", js(&fill(sel, v))).await.unwrap();
    }
    let why = pay(&e, json!({"action": "click_text", "text": "Continue"})).await;
    assert!(why.is_some(), "a click on checkout-step-one asks by its address");
    ctrl.navigate("https://www.saucedemo.com/checkout-step-two.html").await.unwrap();
    let why = pay(&e, json!({"action": "click_text", "text": "Finish"})).await.expect("Finish asks");
    eprintln!("Finish: {why}");
    let (_, page) = post_act(&e.app, &e.bot.id, json!({"action": "click_text", "text": "Finish"})).await;
    assert!(page["error"].as_str().unwrap_or("").starts_with("Not done"), "{page}");
    assert!(page["url"].as_str().unwrap().contains("checkout-step-two"), "{page}");
}

/// The start of a shop page with a card field and a button of its own making, up to what the page
/// does when the button's form is read.
macro_rules! redraw_page {
    () => {
        "<!doctype html><title>redraw</title><div id=pay><input autocomplete=cc-number aria-label='Card number'></div>\
         <x-go id=go role=button tabindex=0>Continue</x-go><form id=lookup action='/search'><input name=q aria-label=Search></form>\
         <script>Object.defineProperty(go, 'form', { get() { "
    };
}

/// Forms that say where they send in different ways. A form with a field called `action`,
/// `getAttribute` or the like answers with that field when a script asks the form itself. On the
/// sign-in ones the title turns "filled" once the password box gets the saved password.
fn address_page(path: &str) -> Option<&'static str> {
    Some(match path {
        "/named/action" => "<!doctype html><title>named</title><form action='/shop/checkout/confirm' method=post>\
            <input type=hidden name=action value=x><button>Continue</button></form>",
        "/named/getattribute" => "<!doctype html><title>named</title><form action='/shop/checkout/confirm' method=post>\
            <input type=hidden name=getAttribute value=x><button>Continue</button></form>",
        "/named/queryselectorall" => "<!doctype html><title>named</title><form action='/shop/checkout/confirm' method=post>\
            <input type=hidden name=querySelectorAll value=x><button>Continue</button></form>",
        "/named/base" => "<!doctype html><base href='/shop/checkout/'><title>named</title><form action=confirm method=post>\
            <input type=hidden name=action value=x><button>Continue</button></form>",
        "/same/none" => "<!doctype html><title>same</title><form method=post>\
            <input type=hidden name=action value=x><button>Continue</button></form>",
        "/same/empty" => "<!doctype html><title>same</title><form action='' method=post><button>Continue</button></form>",
        "/same/named" => "<!doctype html><title>same</title><form action='/search'>\
            <input type=hidden name=action value=x><button>Continue</button></form>",
        "/same/button-elsewhere" => "<!doctype html><title>same</title><form action='/shop/checkout/confirm' method=post>\
            <button formaction='/search'>Continue</button></form>",
        "/same/button-checkout" => "<!doctype html><title>same</title><form action='/search'>\
            <input type=hidden name=action value=x><button formaction='/shop/checkout/confirm'>Continue</button></form>",
        // forms where Enter in the first field sends to a checkout
        "/enter/inside" => "<!doctype html><title>enter</title><form action='/save'><input aria-label=Email>\
            <button formaction='/shop/checkout/confirm'>Continue</button></form>",
        "/enter/input" => "<!doctype html><title>enter</title><form action='/save'><input aria-label=Email>\
            <input type=submit value=Continue formaction='/shop/checkout/confirm'></form>",
        "/enter/outside" => "<!doctype html><title>enter</title><button form=order formaction='/shop/checkout/confirm'>Continue</button>\
            <form id=order action='/save'><input aria-label=Email><button>Save</button></form>",
        "/enter/image" => "<!doctype html><title>enter</title><form action='/save'><input aria-label=Email>\
            <input type=image alt=Continue formaction='/shop/checkout/confirm'><button>Save</button></form>",
        "/enter/relative" => "<!doctype html><base href='/shop/checkout/'><title>enter</title><form action='/save'>\
            <input aria-label=Email><button formaction=confirm>Continue</button></form>",
        "/enter/named" => "<!doctype html><title>enter</title><form action='/save'><input aria-label=Email>\
            <input type=hidden name=action value=x><input type=hidden name=elements value=x>\
            <input type=hidden name=getRootNode value=x><button formaction='/shop/checkout/confirm'>Continue</button></form>",
        "/enter/after-others" => "<!doctype html><title>enter</title><form action='/save'><input aria-label=Email>\
            <button type=button>Show</button><button type=reset>Clear</button>\
            <button formaction='/shop/checkout/confirm'>Continue</button></form>",
        // Chrome goes on to the next button from a date, not from a text box
        "/enter/date" => "<!doctype html><title>enter</title><form action='/save'><input type=date aria-label=Email>\
            <button disabled>Save</button><button formaction='/shop/checkout/confirm'>Continue</button></form>",
        "/enter/component" => "<!doctype html><title>enter</title><div id=host></div><script>\
            host.attachShadow({mode: 'open', delegatesFocus: true}).innerHTML = `<form action='/save'>\
            <input aria-label=Email><button formaction='/shop/checkout/confirm'>Continue</button></form>`</script>",
        // this button's script answers for one of its functions itself
        "/enter/own-parts" => "<!doctype html><title>enter</title><form action='/save'><input aria-label=Email>\
            <button formaction='/shop/checkout/confirm'>Continue</button></form>\
            <script>document.querySelector('button').getAttribute = () => null</script>",
        // what Enter does in a box of many lines is up to the page
        "/notes" => "<!doctype html><title>notes</title><form action='/save'><textarea aria-label=Email></textarea>\
            <button>Save</button><button formaction='/shop/checkout/confirm'>Continue</button></form>",
        // forms where Enter in the first field doesn't
        "/other/second" => "<!doctype html><title>other</title><form action='/save'><input aria-label=Email>\
            <button>Save</button><button formaction='/shop/checkout/confirm'>Continue</button></form>",
        "/other/disabled" => "<!doctype html><title>other</title><form action='/save'><input aria-label=Email>\
            <button disabled>Save</button><button formaction='/shop/checkout/confirm'>Continue</button></form>",
        "/other/search" => "<!doctype html><title>other</title><form action='/search'><input name=q aria-label=Email>\
            <button formaction='/search/all'>Search</button></form>\
            <form action='/save'><button formaction='/shop/checkout/confirm'>Continue</button></form>",
        "/other/newsletter" => "<!doctype html><title>other</title><form id=news action='/newsletter'>\
            <input type=email aria-label=Email><button>Join</button></form>\
            <form action='/shop/checkout/confirm'><button>Continue</button></form>",
        "/other/login" => "<!doctype html><title>other</title><form action='/login'><input aria-label=Email>\
            <input type=password name=p><button formaction='/login/two'>Sign in</button></form>\
            <button formaction='/shop/checkout/confirm'>Continue</button>",
        // buttons that keep their form or their name on themselves
        "/own/form" => "<!doctype html><title>own</title><form id=order action='/shop/checkout/confirm'><input aria-label=Email></form>\
            <x-pay role=button tabindex=0>Continue</x-pay><script>customElements.define('x-pay', class extends HTMLElement {\
            form = document.getElementById('order') })</script>",
        "/own/value" => "<!doctype html><title>own</title><x-pay role=button tabindex=0 style='display:block;width:90px;height:30px'></x-pay>\
            <script>customElements.define('x-pay', class extends HTMLElement { value = 'Buy now' })</script>",
        "/own/plain-form" => "<!doctype html><title>own</title><form id=order action='/shop/checkout/confirm'><input aria-label=Email></form>\
            <div role=button tabindex=0>Continue</div>\
            <script>document.querySelector('div').form = document.getElementById('order')</script>",
        "/own/plain-value" => "<!doctype html><title>own</title><div role=button tabindex=0 style='width:90px;height:30px'></div>\
            <script>document.querySelector('div').value = 'Buy now'</script>",
        "/own/form-value" => "<!doctype html><title>own</title><form role=button tabindex=0 style='width:90px;height:30px'></form>\
            <script>document.querySelector('form').value = 'Buy now'</script>",
        // the only card field can't be read
        "/own/card-field" => "<!doctype html><title>own</title><form action='/save'><input autocomplete=cc-number><button>Continue</button></form>\
            <script>Object.defineProperty(document.querySelector('input'), 'tagName', { get() { throw new Error('unreadable') } })</script>",
        // no script of kwnt's gets through it: the page's own change to a built-in stops one in the
        // page's world, and it is nested deeper than one in kwnt's own can go
        "/unread" | "/checkout/unread" => "<!doctype html><title>unread</title><button>Continue</button>\
            <div id=deep style='display:none'></div><script>Array.prototype.slice = function () { throw new Error('unreadable') };\
            let at = deep; for (let i = 0; i < 20000; i++) {\
            const root = at.attachShadow({mode: 'open'}); at = document.createElement('div'); root.append(at) }</script>",
        // the same in a frame
        "/frame/unread" => "<!doctype html><title>unread</title><button>Continue</button>\
            <iframe src='/unread' style='width:300px;height:60px'></iframe>",
        // a button of the page's own making, whose script keeps its form on it
        "/kept/form" => "<!doctype html><title>kept</title><form id=order action='/shop/checkout/confirm'><input aria-label=Email></form>\
            <x-go role=button tabindex=0>Continue</x-go><x-go role=button tabindex=0>Later</x-go><script>\
            customElements.define('x-go', class extends HTMLElement {});\
            document.querySelector('x-go').form = document.getElementById('order')</script>",
        "/kept/frame" => "<!doctype html><title>kept</title><iframe src='/kept/form' style='width:500px;height:200px'></iframe>",
        // shops that draw themselves anew for a moment when the form of their own button is read: with
        // the card form folded, with another button, and with an error
        "/redraw/folded" => concat!(redraw_page!(), "pay.style.display = 'none'; setTimeout(() => pay.style.display = '', 1500); return lookup } })</script>"),
        "/redraw/button" => concat!(redraw_page!(), "const b = document.createElement('button'); b.textContent = 'Continue';\
            pay.style.display = go.style.display = 'none'; document.body.prepend(b);\
            setTimeout(() => { b.remove(); pay.style.display = go.style.display = '' }, 1500); return lookup } })</script>"),
        "/redraw/error" => concat!(redraw_page!(), "if (pay.style.display) return lookup;\
            pay.style.display = 'none'; setTimeout(() => pay.style.display = '', 1500); throw new Error('not now') } })</script>"),
        // card forms on pages with a library that brings functions of its own
        "/library/find" => "<!doctype html><title>library</title><script>\
            Document.prototype.querySelectorAll = Element.prototype.querySelectorAll = () => []</script>\
            <form onsubmit='return false'><input name=cvc aria-label=CVC><button>Continue</button></form>",
        "/library/attributes" => "<!doctype html><title>library</title><script>\
            Element.prototype.getAttribute = () => null</script>\
            <form onsubmit='return false'><input autocomplete=cc-number><button>Continue</button></form>",
        "/library/frames" => "<!doctype html><title>library</title><script>\
            Object.defineProperty(HTMLIFrameElement.prototype, 'contentDocument', { get: () => null })</script>\
            <iframe srcdoc='<input autocomplete=cc-number>' style='width:300px;height:60px'></iframe><button>Continue</button>",
        "/library/roots" => "<!doctype html><title>library</title><div id=host></div><button>Continue</button><script>\
            host.attachShadow({mode: 'open'}).innerHTML = '<input autocomplete=cc-number>';\
            Object.defineProperty(Element.prototype, 'shadowRoot', { get: () => null })</script>",
        "/fill/name" => "<!doctype html><title>form</title><form action='https://other.invalid/in' method=post>\
            <input type=hidden name=action value=x><input type=email name=u>\
            <input type=password name=p oninput=\"document.title='filled'\"></form>",
        "/fill/id" => "<!doctype html><title>form</title><form action='https://other.invalid/in' method=post>\
            <input type=hidden id=action name=a value=x><input type=email name=u>\
            <input type=password name=p oninput=\"document.title='filled'\"></form>",
        "/fill/base" => "<!doctype html><base href='https://other.invalid/'><title>form</title><form action=in method=post>\
            <input type=hidden name=action value=x><input type=email name=u>\
            <input type=password name=p oninput=\"document.title='filled'\"></form>",
        "/fill/own-getattribute" => "<!doctype html><title>form</title><form action='/in' method=post>\
            <input type=hidden name=getAttribute value=x><input type=email name=u>\
            <input type=password name=p oninput=\"document.title='filled'\"></form>",
        "/fill/button" => "<!doctype html><title>form</title><form action='/in' method=post><input type=email name=u>\
            <input type=password name=p oninput=\"document.title='filled'\">\
            <button formaction='https://other.invalid/in'>Sign in</button></form>",
        "/fill/input" => "<!doctype html><title>form</title><form method=post><input type=email name=u>\
            <input type=password name=p oninput=\"document.title='filled'\">\
            <input type=submit value='Sign in' formaction='https://other.invalid/in'></form>",
        "/fill/image" => "<!doctype html><title>form</title><form method=post><input type=email name=u>\
            <input type=password name=p oninput=\"document.title='filled'\">\
            <input type=image alt='Sign in' formaction='https://other.invalid/in'></form>",
        "/fill/outside" => "<!doctype html><title>form</title><form id=sign action='/in' method=post><input type=email name=u>\
            <input type=password name=p oninput=\"document.title='filled'\"></form>\
            <button form=sign formaction='https://other.invalid/in'>Sign in</button>",
        "/fill/elements" => "<!doctype html><title>form</title><form method=post><input type=hidden name=elements value=x>\
            <input type=email name=u><input type=password name=p oninput=\"document.title='filled'\">\
            <button formaction='https://other.invalid/in'>Sign in</button></form>",
        "/fill/own-name" => "<!doctype html><title>form</title><form action='/in' method=post>\
            <input type=hidden name=action value=x><input type=hidden name=baseURI value=x><input type=email name=u>\
            <input type=password name=p oninput=\"document.title='filled'\"></form>",
        // the shape of a WordPress sign-in form
        "/fill/wordpress" => "<!doctype html><title>form</title><form name=loginform id=loginform action='/wp-login.php' method=post>\
            <input type=text name=log id=user_login><input type=password name=pwd oninput=\"document.title='filled'\">\
            <input type=submit name=wp-submit value='Log In'><input type=hidden name=redirect_to value='/wp-admin/'>\
            <input type=hidden name=testcookie value=1></form>",
        // the shape of a WooCommerce one, which has no address of its own
        "/fill/woocommerce" => "<!doctype html><title>form</title><form class='woocommerce-form login' method=post>\
            <input type=text name=username id=username><input type=password name=password oninput=\"document.title='filled'\">\
            <input type=hidden name=action value=x><button name=login value='Log in'>Log in</button></form>",
        "/fill/empty" => "<!doctype html><title>form</title><form action='' method=post><input type=email name=u>\
            <input type=password name=p oninput=\"document.title='filled'\"></form>",
        "/fill/own-button" => "<!doctype html><title>form</title><form action='/in' method=post><input type=email name=u>\
            <input type=password name=p oninput=\"document.title='filled'\">\
            <button formaction='/in/two'>Sign in</button><button formaction=''>Again</button></form>",
        "/fill/own-scope" => "<!doctype html><title>form</title><form action='/in' method=post>\
            <input type=hidden name=querySelectorAll value=x><input type=email name=u>\
            <input type=password name=p oninput=\"document.title='filled'\"></form>",
        // none of these buttons sends this form
        "/fill/other-buttons" => "<!doctype html><title>form</title><form action='/in' method=post><input type=email name=u>\
            <input type=password name=p oninput=\"document.title='filled'\">\
            <button type=button formaction='https://other.invalid/in'>Show</button></form>\
            <form action='/search'><button formaction='https://other.invalid/in'>Search</button></form>",
        _ => return None,
    })
}

/// A shop page with forms of every kind on it: around a checkout, clickable, a button itself,
/// beside a box, and around two buttons of one name. `/read/field/{name}` gives each form a hidden
/// field of that name; `/read/img/{name}` and the like give the page one such element. On
/// `/read/part/{name}` the page's script makes one control throw when asked for that.
fn read_page(path: &str) -> Option<String> {
    let (kind, name) = path.strip_prefix("/read/")?.split_once('/').unwrap_or_default();
    let first = match kind {
        "img" => format!("<img name={name} width=20 height=20>"),
        "form" => format!("<form name={name}></form>"),
        "iframe" => format!("<iframe name={name} width=20 height=20></iframe>"),
        "part" => format!(
            "<script>customElements.define('x-part', class extends HTMLElement {{ get {name}() {{ throw new Error('unreadable') }} }})</script>\
             <x-part role=button>Part</x-part>"
        ),
        _ => String::new(),
    };
    let own = format!("<input type=hidden name={} value=x>", if kind == "field" { name } else { "plain" });
    Some(format!(
        "<!doctype html><title>read</title>{first}<a href='/help'>Help</a>\
         <form action='/shop/checkout/confirm' method=post>{own}<input aria-label=Email><button>Continue</button></form>\
         <form style='cursor:pointer;width:240px;height:40px'>{own}Gift card</form>\
         <form role=button tabindex=0 onclick='void 0' style='width:240px;height:40px'>{own}Track a parcel</form>\
         <div><form>{own}Your city</form><input></div>\
         <form>{own}Mug <button>Add</button></form><form>{own}Cup <button>Add</button></form>\
         <input autocomplete=cc-number placeholder='Card number'><button>Next</button>"
    ))
}

/// The places a page can keep a field in, on `/placed/{place}` with a card field in it and on
/// `/plain/{place}` with a search box. Each has a "Continue" on the page itself.
const PLACES: &[&str] = &["root", "root-in-frame", "frame-in-root", "root-frame-root", "object", "object-in-root", "embed", "frameset", "prefix", "xhtml"];

/// The pages of [`PLACES`], and `/moved/{way}`: frames whose address the page or the frame changed.
/// `localhost` is another site than the 127.0.0.1 the pages are on, and here the same server.
fn placed_page(path: &str, port: u16) -> Option<String> {
    let (kind, place) = path[1..].split_once('/')?;
    let field = match kind {
        "placed" => "<input autocomplete=cc-number style='width:200px'>",
        "plain" => "<input type=search style='width:200px'>",
        "moved" => "",
        _ => return None,
    };
    let page = |body: &str| format!("<!doctype html><title>{kind}</title>{body}");
    let root = |inner: &str| format!("<div id=host></div><script>host.attachShadow({{mode: 'open'}}).innerHTML = `{inner}`</script>");
    let frame = |to: &str| format!("<iframe src='/{kind}/{to}' style='width:300px;height:80px'></iframe>");
    let go = "<button>Continue</button>";
    let other = format!("http://localhost:{port}/plain/field");
    let moved = format!("<iframe name=pay src='about:blank' style='width:300px;height:80px'></iframe><script>pay.location = '{other}'</script>");
    let far = "<div style='height:2000px'>Address</div>";
    Some(match place {
        "field" => page(field),
        "inner-root" => page(&root(field)),
        "root" => page(&format!("{}{go}", root(field))),
        "root-in-frame" => page(&format!("{}{go}", frame("inner-root"))),
        "frame-in-root" => page(&format!("{}{go}", root(&frame("field")))),
        "root-frame-root" => page(&format!("{}{go}", root(&frame("inner-root")))),
        "object" => page(&format!("<object data='/{kind}/field' type='text/html' width=300 height=80></object>{go}")),
        "object-in-root" => page(&format!("{}{go}", root(&format!("<object data='/{kind}/field' type='text/html' width=300 height=80></object>")))),
        "embed" => page(&format!("<embed src='/{kind}/field' type='text/html' width=300 height=80>{go}")),
        "frameset" => format!("<!doctype html><title>{kind}</title><frameset cols='50%,50%'><frame src='/{kind}/field'><frame src='/plain'></frameset>"),
        // a field that a script made with a prefix, and a button made the same way
        "prefix" => page(&format!(
            "<div id=box>{field}</div><script>const html = 'http://www.w3.org/1999/xhtml', old = box.firstChild, i = document.createElementNS(html, 'x:input');\
             for (const a of old.attributes) i.setAttribute(a.name, a.value); old.replaceWith(i);\
             const b = document.createElementNS(html, 'x:button'); b.textContent = 'Continue'; box.after(b)</script>"
        )),
        "xhtml" => format!(
            "<html xmlns='http://www.w3.org/1999/xhtml'><head><title>{kind}</title></head><body><p>{}</p><p>{go}</p></body></html>",
            field.replace("=cc-number", "='cc-number'").replace("=search", "='search'").replace("'>", "'/>")
        ),
        "written" => page(&format!("<iframe src='{other}' style='width:300px;height:80px'></iframe>{go}")),
        "script" => page(&format!("<iframe name=pay src='about:blank' style='width:300px;height:80px'></iframe>{go}<script>pay.location = '{other}'</script>")),
        "itself" => page(&format!("{}{go}", frame("on"))),
        "on" => page(&format!("<script>location = '{other}'</script>")),
        "form" => page(&format!(
            "<object name=pay type='text/html' data='about:blank' width=300 height=80></object>{go}<form id=send target=pay action='{other}'></form><script>onload = () => send.submit()</script>"
        )),
        // scrolled past: in the page, in an app's own box, in a pop-up, in steps side by side, and in the
        // box of a component
        "past" => page(&format!("{moved}{far}{go}<script>scrollTo(0, 9999)</script>")),
        // the same in an old page, where the window alone knows how far it is scrolled
        "past-in-old" => format!(
            "<html style='overflow-x:hidden'><body style='overflow-x:hidden'><title>{kind}</title>{moved}{far}{go}<script>scrollTo(0, 9999)</script></body></html>"
        ),
        "past-in-app" => page(&format!("<main id=box style='height:400px;overflow:auto'>{moved}{far}{go}</main><script>box.scrollTop = 9999</script>")),
        "past-in-popup" => page(&format!(
            "<dialog id=box style='height:300px;overflow:auto'>{moved}{far}{go}</dialog><script>box.showModal(); box.scrollTop = 9999</script>"
        )),
        "past-in-steps" => page(&format!(
            "<div id=box style='display:flex;overflow:auto;width:600px'><div style='flex:0 0 600px'>{moved}</div><div style='flex:0 0 600px'>{go}</div></div>\
             <script>box.scrollLeft = 600</script>"
        )),
        "past-in-component" => page(&format!(
            "<div id=host>{moved}{far}{go}</div><script>const root = host.attachShadow({{mode: 'open'}});\
             root.innerHTML = '<div style=\"height:400px;overflow:auto\"><slot></slot></div>'; root.firstChild.scrollTop = 9999</script>"
        )),
        // a helper frame above an app that is scrolled down, beside an ad in view
        "above-app" => page(&format!(
            "<main id=box style='height:400px;overflow:auto;position:relative'>{}{far}<iframe sandbox srcdoc='An ad' style='width:300px;height:80px'></iframe>{go}</main>\
             <script>box.scrollTop = 9999</script>",
            moved.replace("style='", "style='position:absolute;top:-9999px;")
        )),
        // out of sight, as the helper frames of many shops and ads are, beside one in view
        "hidden" | "pixel" | "beside" => page(&format!(
            "<iframe name=pay src='about:blank' style='{}'></iframe><iframe sandbox srcdoc='An ad' style='width:300px;height:80px'></iframe>{go}\
             <script>pay.location = '{other}'</script>",
            match place {
                "hidden" => "display:none",
                "pixel" => "width:1px;height:1px",
                _ => "position:absolute;left:-9999px",
            }
        )),
        _ => return None,
    })
}

/// A payment service's address. [`answer_for_the_card_page`] gives it a page.
const CARD_ADDRESS: &str = "http://js.stripe.com/card";

/// The pages of [`WIDGETS`] and [`QUIET_WIDGETS`], on `/widget/{name}`: each has a search box, a
/// "Continue" and a widget. What is in the widget is on `/in/{name}`, on other sites than the page:
/// `localhost` and `other.localhost`, here the same server.
fn widget_page(path: &str, port: u16) -> Option<String> {
    let (kind, name) = path[1..].split_once('/')?;
    let page = |body: &str| format!("<!doctype html><title>{kind}</title>{body}");
    let frame = |to: &str, style: &str| format!("<iframe src='{to}' style='{style}'></iframe>");
    let (big, small) = ("width:400px;height:200px", "width:300px;height:80px");
    let near = |name: &str| format!("http://localhost:{port}/in/{name}");
    let far = |name: &str| format!("http://other.localhost:{port}/in/{name}");
    let long = "<div style='height:2000px'>Address</div>";
    if kind == "in" {
        return Some(page(&match name {
            "card" => frame(CARD_ADDRESS, small),
            "next" => frame(&far("card"), big),
            "back" => frame(&format!("http://127.0.0.1:{port}/in/card"), big),
            "same" => frame("/in/card", big),
            "script" => format!("<iframe name=pay style='{small}'></iframe><script>pay.location = '{CARD_ADDRESS}'</script>"),
            "root" => format!("<div id=host></div><script>host.attachShadow({{mode: 'closed'}}).innerHTML = `{}`</script>", frame(CARD_ADDRESS, small)),
            "past" => format!("{}{long}<script>onload = () => scrollTo(0, 9999)</script>", frame(CARD_ADDRESS, small)),
            "hidden" => frame(CARD_ADDRESS, "display:none"),
            "pixel" => frame(CARD_ADDRESS, "width:1px;height:1px"),
            "beside" => frame(CARD_ADDRESS, &format!("{small};position:absolute;left:-9999px")),
            "ad" => frame(&far("text"), small),
            "text" => "An ad".to_string(),
            _ => return None,
        }));
    }
    if kind != "widget" {
        return None;
    }
    let go = "<input type=search><button>Continue</button>";
    Some(page(&match name {
        // the widget can't be seen; an ad beside it can
        "out-of-sight" => format!("{}{}{go}", frame(&near("card"), "display:none"), frame(&near("ad"), small)),
        "small" => format!("{}{}{go}", frame(&near("card"), "width:1px;height:1px"), frame(&near("ad"), small)),
        "ads" => format!("{}{go}", frame(&near("ad"), small).repeat(6)),
        _ => format!("{}{go}", frame(&near(name), big)),
    }))
}

/// Widgets with a card page in them that a person sees.
const WIDGETS: &[&str] = &["card", "next", "back", "same", "script", "root", "past"];
/// Widgets where nobody sees one.
const QUIET_WIDGETS: &[&str] = &["hidden", "pixel", "beside", "out-of-sight", "small", "ads"];

/// Answers for [`CARD_ADDRESS`] in every tab of the test browser, so the test needs no network, for
/// as long as the task runs.
async fn answer_for_the_card_page(e: &Env) -> tokio::task::JoinHandle<()> {
    use futures::{SinkExt, StreamExt};
    use tokio_tungstenite::tungstenite::Message;
    // The browser starts with the bot's first page
    get_or_create_browser_controller(&e.state, &e.bot.id).await.expect("local Chrome session");
    let at = std::fs::read_to_string(e.tmp.path().join("local-chrome/DevToolsActivePort")).unwrap();
    let (port, path) = at.trim().split_once('\n').unwrap();
    let (mut ws, _) = tokio_tungstenite::connect_async(format!("ws://127.0.0.1:{port}{path}")).await.unwrap();
    let on = json!({"id": 1, "method": "Fetch.enable", "params": {"patterns": [{"urlPattern": format!("{CARD_ADDRESS}*")}]}});
    ws.send(Message::Text(on.to_string())).await.unwrap();
    let said: Value = serde_json::from_str(ws.next().await.unwrap().unwrap().to_text().unwrap()).unwrap();
    assert!(said["error"].is_null(), "{said}");
    tokio::spawn(async move {
        while let Some(Ok(message)) = ws.next().await {
            let message: Value = serde_json::from_str(message.to_text().unwrap_or_default()).unwrap_or_default();
            if message["method"] == "Fetch.requestPaused" {
                // "<p>Card"
                let page = json!({"requestId": message["params"]["requestId"], "responseCode": 200, "body": "PHA+Q2FyZA==",
                    "responseHeaders": [{"name": "content-type", "value": "text/html"}]});
                let _ = ws.send(Message::Text(json!({"id": 2, "method": "Fetch.fulfillRequest", "params": page}).to_string())).await;
            }
        }
    })
}

/// Opens `/widget/{name}` and says what each step there says, once Chrome names a frame at `inner`.
async fn widget_steps(e: &Env, base: &str, name: &str, inner: &str) -> Vec<(Value, Option<String>)> {
    let ctrl = open(e, &format!("{base}/widget/{name}")).await;
    for _ in 0..100 {
        let named = ctrl.send_cdp_command("Target.getTargets", json!({"filter": [{"type": "iframe"}]})).await.unwrap();
        if named.to_string().contains(inner) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    // Chrome names a frame a moment before it has its size
    tokio::time::sleep(Duration::from_millis(300)).await;
    focus(&ctrl, "input").await;
    let number = ref_of(&listed(e).await, r#""Continue""#);
    let mut said = Vec::new();
    for step in [json!({"action": "key", "key": "Enter"}), json!({"action": "click_text", "text": "Continue"}), json!({"action": "click", "ref": number})] {
        let why = pay(e, step.clone()).await;
        said.push((step, why));
    }
    said
}

/// What the bot is shown for each [`read_page`].
const READ_LIST: &[&str] = &[
    r#"[1] link "Help""#,
    r#"[2] field "Email""#,
    r#"[3] button "Continue""#,
    r#"[4] button "Track a parcel""#,
    r#"[5] field "Your city""#,
    r#"[6] button "Add" · Mug Add"#,
    r#"[7] button "Add" · Cup Add"#,
    r#"[8] field "Card number""#,
    r#"[9] button "Next""#,
    r#"[10] card "Gift card""#,
];

/// Opens `/read/{page}` and says what is wrong with it: a list that isn't [`READ_LIST`], or a step
/// towards paying that doesn't ask. A `part` page also lists its own control, first: in kwnt's own
/// world it doesn't throw.
async fn read_wrong(e: &Env, base: &str, page: &str) -> Vec<String> {
    let ctrl = open(e, &format!("{base}/read/{page}")).await;
    let mut wrong = Vec::new();
    focus(&ctrl, "[aria-label=Email]").await;
    let mut steps = vec![
        (json!({"action": "key", "key": "Enter"}), "sends to a checkout"),
        (json!({"action": "click_text", "text": "Continue"}), "sends a checkout form"),
        (json!({"action": "click_text", "text": "Next"}), "card fields"),
    ];
    let list = listed(e).await["clickable"].clone();
    let own = page.starts_with("part/").then_some(r#"button "Part""#);
    let shown = own.into_iter().chain(READ_LIST.iter().map(|l| l.split_once("] ").unwrap().1));
    let shown: Vec<String> = shown.enumerate().map(|(i, l)| format!("[{}] {l}", i + 1)).collect();
    if list == json!(shown) {
        let go = shown.iter().position(|l| l.contains("Continue")).unwrap() + 1;
        steps.push((json!({"action": "click", "ref": go}), "sends a checkout form"));
    } else {
        wrong.push(format!("{page} lists {list}"));
    }
    for (args, says) in steps {
        let why = pay(e, args.clone()).await;
        if !why.as_deref().is_some_and(|w| w.contains(says)) {
            wrong.push(format!("{page} {args}: {why:?}"));
        }
    }
    wrong
}

/// A page in two parts: what is there at once, and what arrives later.
fn late_page(path: &str) -> Option<(&'static str, &'static str)> {
    const FIRST: &str = "<!doctype html><title>form</title><form action='/in' method=post><input type=email name=u>\
        <input type=password name=p oninput=\"document.title='filled'\">";
    match path {
        "/fill/late-button" => Some((FIRST, "<button formaction='https://other.invalid/in'>Sign in</button></form>")),
        "/fill/late-own" => Some((FIRST, "<button>Sign in</button></form>")),
        _ => None,
    }
}

/// Opens each of `paths` with a saved sign-in for this site and returns each one's title.
async fn titles_with_a_saved_sign_in(paths: &[&str]) -> Vec<(String, String)> {
    let e = setup().await;
    let _chrome = ChromeGuard(e.tmp.path().join("local-chrome"));
    let base = serve().await;
    let ctrl = open(&e, &format!("{base}/plain")).await;
    let data = tempdir().unwrap();
    let store = kwnt::sandbox::credentials::open_store(data.path());
    store.save("team-1", &base, "a@example.test", "DUMMY-PW").await.unwrap();
    ctrl.attach_vault(store, "team-1").await;
    let mut titles = Vec::new();
    for path in paths {
        ctrl.navigate(&format!("{base}/{path}")).await.unwrap();
        // the fill is tried again for a form drawn late, the last time after 1.8 s
        tokio::time::sleep(Duration::from_millis(2200)).await;
        titles.push((path.to_string(), title(&ctrl).await));
    }
    titles
}

/// Checks each page's title: "filled" where the password was filled, "form" where it was left.
async fn assert_titles(pages: &[(&str, &str)]) {
    let paths: Vec<&str> = pages.iter().map(|(path, _)| *path).collect();
    let titles = titles_with_a_saved_sign_in(&paths).await;
    let titles: Vec<(&str, &str)> = titles.iter().map(|(p, t)| (p.as_str(), t.as_str())).collect();
    assert_eq!(titles, pages);
}

#[tokio::test]
async fn a_fill_reads_a_forms_address_from_the_form_itself() {
    if computer::local_chrome_path().is_none() {
        skip::skip_or_fail("Chrome or Chromium", skip::CHROME_FIX);
        return;
    }
    assert_titles(&[("fill/name", "form"), ("fill/id", "form"), ("fill/base", "form"), ("fill/own-getattribute", "filled")]).await;
}

#[tokio::test]
async fn a_fill_reads_each_submit_buttons_own_address() {
    if computer::local_chrome_path().is_none() {
        skip::skip_or_fail("Chrome or Chromium", skip::CHROME_FIX);
        return;
    }
    assert_titles(&[
        ("fill/button", "form"),
        ("fill/input", "form"),
        ("fill/image", "form"),
        ("fill/outside", "form"),
        ("fill/elements", "form"),
        ("fill/late-button", "form"),
    ])
    .await;
}

#[tokio::test]
async fn a_form_sending_to_its_own_site_is_still_filled() {
    if computer::local_chrome_path().is_none() {
        skip::skip_or_fail("Chrome or Chromium", skip::CHROME_FIX);
        return;
    }
    assert_titles(&[
        ("fill/own-name", "filled"),
        ("fill/wordpress", "filled"),
        ("fill/woocommerce", "filled"),
        ("fill/empty", "filled"),
        ("fill/own-button", "filled"),
        ("fill/other-buttons", "filled"),
        ("fill/late-own", "filled"),
    ])
    .await;
}

#[tokio::test]
async fn a_click_reads_a_forms_address_from_the_form_itself() {
    if computer::local_chrome_path().is_none() {
        skip::skip_or_fail("Chrome or Chromium", skip::CHROME_FIX);
        return;
    }
    let e = setup().await;
    let _chrome = ChromeGuard(e.tmp.path().join("local-chrome"));
    let base = serve().await;
    for path in ["named/action", "named/getattribute", "named/queryselectorall", "named/base"] {
        open(&e, &format!("{base}/{path}")).await;
        let why = pay(&e, json!({"action": "click_text", "text": "Continue"})).await;
        assert!(why.as_deref().is_some_and(|w| w.contains("checkout")), "{path}: {why:?}");
    }
}

#[tokio::test]
async fn a_forms_address_rules_stay_the_same() {
    if computer::local_chrome_path().is_none() {
        skip::skip_or_fail("Chrome or Chromium", skip::CHROME_FIX);
        return;
    }
    let e = setup().await;
    let _chrome = ChromeGuard(e.tmp.path().join("local-chrome"));
    let base = serve().await;
    for (path, asks) in [
        ("same/none", false),
        ("same/empty", false),
        ("same/named", false),
        ("same/button-elsewhere", false),
        ("same/button-checkout", true),
    ] {
        open(&e, &format!("{base}/{path}")).await;
        let why = pay(&e, json!({"action": "click_text", "text": "Continue"})).await;
        assert_eq!(why.is_some(), asks, "{path}: {why:?}");
    }
}

#[tokio::test]
async fn typing_by_number_on_an_unread_page_follows_the_click_address_rule() {
    if computer::local_chrome_path().is_none() {
        skip::skip_or_fail("Chrome or Chromium", skip::CHROME_FIX);
        return;
    }
    let e = setup().await;
    let _chrome = ChromeGuard(e.tmp.path().join("local-chrome"));
    let base = serve().await;
    let click = json!({"action": "click", "ref": 1});
    let typing = json!({"action": "type", "ref": 1, "text": "x"});

    let ctrl = open(&e, &format!("{base}/unread")).await;
    assert!(ctrl.payment_signals(None).await.is_err(), "the page can't be read");
    assert_eq!(pay(&e, click.clone()).await, None);
    assert_eq!(pay(&e, typing.clone()).await, None);

    let ctrl = open(&e, &format!("{base}/checkout/unread")).await;
    assert!(ctrl.payment_signals(None).await.is_err(), "the page can't be read");
    let why = pay(&e, click).await.expect("a click asks");
    assert_eq!(pay(&e, typing.clone()).await, Some(why));
    // typing without a number clicks nothing
    assert_eq!(pay(&e, json!({"action": "type", "text": "x"})).await, None);
    let (status, page) = post_act(&e.app, &e.bot.id, typing).await;
    assert_eq!(status, StatusCode::OK);
    assert!(page["error"].as_str().unwrap_or("").starts_with("Not done: this looks like a payment"), "{page}");
}

#[tokio::test]
async fn a_page_with_a_library_of_its_own_is_read_like_any_other() {
    if computer::local_chrome_path().is_none() {
        skip::skip_or_fail("Chrome or Chromium", skip::CHROME_FIX);
        return;
    }
    let e = setup().await;
    let _chrome = ChromeGuard(e.tmp.path().join("local-chrome"));
    let base = serve().await;
    for path in ["library/find", "library/attributes", "library/frames", "library/roots"] {
        open(&e, &format!("{base}/{path}")).await;
        let why = pay(&e, json!({"action": "click_text", "text": "Continue"})).await;
        assert!(why.as_deref().is_some_and(|w| w.contains("card fields")), "{path}: {why:?}");
        let r = ref_of(&listed(&e).await, r#""Continue""#);
        assert_eq!(pay(&e, json!({"action": "click", "ref": r})).await, why, "{path}, by number");
    }
}

#[tokio::test]
async fn a_form_that_a_script_keeps_on_its_button_counts() {
    if computer::local_chrome_path().is_none() {
        skip::skip_or_fail("Chrome or Chromium", skip::CHROME_FIX);
        return;
    }
    let e = setup().await;
    let _chrome = ChromeGuard(e.tmp.path().join("local-chrome"));
    let base = serve().await;
    for path in ["kept/form", "kept/frame"] {
        open(&e, &format!("{base}/{path}")).await;
        // The frame may still be loading
        let mut page = listed(&e).await;
        for _ in 0..50 {
            if page["clickable"].to_string().contains("Later") {
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
            page = listed(&e).await;
        }
        for (name, asks) in [("Continue", true), ("Later", false), ("Continue", true)] {
            let r = ref_of(&page, &format!("{name:?}"));
            for args in [json!({"action": "click_text", "text": name}), json!({"action": "click", "ref": r})] {
                let why = pay(&e, args.clone()).await;
                assert_eq!(why.is_some_and(|w| w.contains("checkout")), asks, "{path}: {args}");
            }
        }
    }
}

/// A click by words, one by number and Enter on the shop's own button, each on `path` opened anew.
async fn redraw_steps(e: &Env, base: &str, path: &str) -> Vec<(Value, ActCheck)> {
    let mut ends = Vec::new();
    for step in ["words", "number", "Enter"] {
        let ctrl = open(e, &format!("{base}/redraw/{path}")).await;
        let args = match step {
            "words" => json!({"action": "click_text", "text": "Continue"}),
            "number" => json!({"action": "click", "ref": ref_of(&listed(e).await, r#""Continue""#)}),
            _ => {
                focus(&ctrl, "#go").await;
                json!({"action": "key", "key": "Enter"})
            }
        };
        let end = browser_act_check(&e.state, &e.bot.id, &args, false).await.0;
        ends.push((args, end));
    }
    ends
}

#[tokio::test]
async fn a_shop_that_redraws_when_its_form_is_read_still_asks() {
    if computer::local_chrome_path().is_none() {
        skip::skip_or_fail("Chrome or Chromium", skip::CHROME_FIX);
        return;
    }
    let e = setup().await;
    let _chrome = ChromeGuard(e.tmp.path().join("local-chrome"));
    let base = serve().await;
    let mut wrong = Vec::new();
    for path in ["folded", "button"] {
        for (args, end) in redraw_steps(&e, &base, path).await {
            if !matches!(&end, ActCheck::Pays(why) if why.contains("card fields")) {
                wrong.push(format!("{path}: {args}: {end:?}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[tokio::test]
async fn a_check_that_ended_halfway_is_not_started_over() {
    if computer::local_chrome_path().is_none() {
        skip::skip_or_fail("Chrome or Chromium", skip::CHROME_FIX);
        return;
    }
    let e = setup().await;
    let _chrome = ChromeGuard(e.tmp.path().join("local-chrome"));
    let base = serve().await;
    let ends = redraw_steps(&e, &base, "error").await;
    assert!(ends.iter().all(|(_, end)| *end == ActCheck::Unread), "{ends:#?}");
}

#[tokio::test]
async fn a_frame_that_cannot_be_read_is_not_an_empty_one() {
    if computer::local_chrome_path().is_none() {
        skip::skip_or_fail("Chrome or Chromium", skip::CHROME_FIX);
        return;
    }
    let e = setup().await;
    let _chrome = ChromeGuard(e.tmp.path().join("local-chrome"));
    let base = serve().await;
    let ctrl = open(&e, &format!("{base}/frame/unread")).await;
    // The frame may still be loading
    let mut unread = false;
    for _ in 0..50 {
        unread = ctrl.payment_signals(None).await.is_err();
        if unread {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(unread, "the page can't be read");
}

/// Gives the first field of a page the focus, wherever it sits, once it is there.
async fn focus_anywhere(ctrl: &kwnt::sandbox::BrowserController, page: &str) {
    let js = "(function find(d) {
        for (const e of d.querySelectorAll('*')) {
            if (e.localName === 'input') { e.focus(); return e.getRootNode().activeElement === e; }
            let inside = e.shadowRoot || e.contentDocument;
            if (e.localName === 'embed') for (let i = 0; i < length; i++) if (window[i].frameElement === e) inside = window[i].document;
            if (inside && find(inside)) return true;
        }
        return false;
    })(document)";
    for _ in 0..100 {
        let done = ctrl.send_cdp_command("Runtime.evaluate", json!({ "expression": js, "returnByValue": true })).await.unwrap();
        if done["result"]["value"] == true {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("{page}: no field to focus");
}

/// What Enter in the field of `/{path}` says, and then a click on its "Continue" by words and by
/// number, where it has one.
async fn steps_at(e: &Env, base: &str, path: &str) -> Vec<(Value, Option<String>)> {
    let ctrl = open(e, &format!("{base}/{path}")).await;
    focus_anywhere(&ctrl, path).await;
    let mut steps = vec![json!({"action": "key", "key": "Enter"})];
    if !path.ends_with("frameset") {
        steps.push(json!({"action": "click_text", "text": "Continue"}));
        steps.push(json!({"action": "click", "ref": ref_of(&listed(e).await, r#""Continue""#)}));
    }
    let mut said = Vec::new();
    for step in steps {
        let why = pay(e, step.clone()).await;
        said.push((step, why));
    }
    said
}

#[tokio::test]
async fn a_card_field_is_seen_wherever_it_sits() {
    if computer::local_chrome_path().is_none() {
        skip::skip_or_fail("Chrome or Chromium", skip::CHROME_FIX);
        return;
    }
    let e = setup().await;
    let _chrome = ChromeGuard(e.tmp.path().join("local-chrome"));
    let base = serve().await;
    let mut missed = Vec::new();
    for place in PLACES {
        for (step, why) in steps_at(&e, &base, &format!("placed/{place}")).await {
            if !why.as_deref().is_some_and(|w| w.contains("card fields")) {
                missed.push(format!("{place}: {step}: {why:?}"));
            }
        }
    }
    assert!(missed.is_empty(), "{missed:#?}");
}

#[tokio::test]
async fn a_search_box_asks_nothing_wherever_it_sits() {
    if computer::local_chrome_path().is_none() {
        skip::skip_or_fail("Chrome or Chromium", skip::CHROME_FIX);
        return;
    }
    let e = setup().await;
    let _chrome = ChromeGuard(e.tmp.path().join("local-chrome"));
    let base = serve().await;
    for place in PLACES {
        for (step, why) in steps_at(&e, &base, &format!("plain/{place}")).await {
            assert_eq!(why, None, "{place}: {step}");
        }
    }
}

#[tokio::test]
async fn a_frame_counts_by_where_it_really_is() {
    if computer::local_chrome_path().is_none() {
        skip::skip_or_fail("Chrome or Chromium", skip::CHROME_FIX);
        return;
    }
    let e = setup().await;
    let _chrome = ChromeGuard(e.tmp.path().join("local-chrome"));
    let base = serve().await;
    let mut wrong = Vec::new();
    let on_it = ["written", "script", "itself", "form", "past", "past-in-old", "past-in-app", "past-in-popup", "past-in-steps", "past-in-component"];
    let not_on_it = ["hidden", "pixel", "beside", "above-app"];
    for (way, seen) in on_it.map(|w| (w, true)).into_iter().chain(not_on_it.map(|w| (w, false))) {
        let ctrl = open(&e, &format!("{base}/moved/{way}")).await;
        // The frame may still be on its way; one out of sight gets a second for it
        let mut frames = Value::Null;
        for _ in 0..if seen { 100 } else { 20 } {
            frames = ctrl.payment_signals(None).await.unwrap()["frames"].clone();
            if frames.as_array().unwrap().iter().any(|f| f["host"] == "localhost") {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        if frames.to_string().contains("localhost") != seen {
            wrong.push(format!("{way}: {frames}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[tokio::test]
async fn a_widget_counts_by_what_a_person_sees_in_it() {
    if computer::local_chrome_path().is_none() {
        skip::skip_or_fail("Chrome or Chromium", skip::CHROME_FIX);
        return;
    }
    let e = setup().await;
    let _chrome = ChromeGuard(e.tmp.path().join("local-chrome"));
    let base = serve().await;
    let card = answer_for_the_card_page(&e).await;
    let mut wrong = Vec::new();
    for name in WIDGETS {
        for (step, why) in widget_steps(&e, &base, name, CARD_ADDRESS).await {
            if !why.as_deref().is_some_and(|w| w.contains("a payment frame (js.stripe.com)")) {
                wrong.push(format!("{name}: {step}: {why:?}"));
            }
        }
    }
    card.abort();
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[tokio::test]
async fn a_widget_with_nothing_to_see_asks_nothing() {
    if computer::local_chrome_path().is_none() {
        skip::skip_or_fail("Chrome or Chromium", skip::CHROME_FIX);
        return;
    }
    let e = setup().await;
    let _chrome = ChromeGuard(e.tmp.path().join("local-chrome"));
    let base = serve().await;
    let card = answer_for_the_card_page(&e).await;
    let mut wrong = Vec::new();
    for name in QUIET_WIDGETS {
        let inner = if *name == "ads" { "/in/text" } else { CARD_ADDRESS };
        wrong.extend(widget_steps(&e, &base, name, inner).await.into_iter().filter(|(_, why)| why.is_some()).map(|said| format!("{name}: {said:?}")));
    }
    // A card page that is open in another tab isn't in this one
    let ctrl = open(&e, &format!("{base}/widget/ads")).await;
    let tab = json!({"url": format!("{base}/widget/card"), "background": true});
    ctrl.send_cdp_command("Target.createTarget", tab).await.unwrap();
    wrong.extend(widget_steps(&e, &base, "ads", CARD_ADDRESS).await.into_iter().filter(|(_, why)| why.is_some()).map(|said| format!("another tab: {said:?}")));
    let named = ctrl.send_cdp_command("Target.getTargets", json!({"filter": [{"type": "iframe"}]})).await.unwrap();
    assert!(named.to_string().contains(CARD_ADDRESS), "the other tab is open: {named}");
    card.abort();
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// Gives the first element that matches `selector` the focus.
async fn focus(ctrl: &kwnt::sandbox::BrowserController, selector: &str) {
    let js = format!("document.querySelector({}).focus()", json!(selector));
    ctrl.send_cdp_command("Runtime.evaluate", json!({ "expression": js })).await.unwrap();
}

/// What a line break typed without a number says in the element `selector` finds on `/{path}`:
/// the same as the Enter key.
async fn line_break_and_enter(e: &Env, base: &str, path: &str, selector: &str) -> Option<String> {
    let ctrl = open(e, &format!("{base}/{path}")).await;
    focus(&ctrl, selector).await;
    let enter = pay(e, json!({"action": "key", "key": "Enter"})).await;
    assert_eq!(pay(e, json!({"action": "type", "text": "\n"})).await, enter, "{selector} on /{path}");
    enter
}

#[tokio::test]
async fn a_line_break_typed_alone_asks_like_enter() {
    if computer::local_chrome_path().is_none() {
        skip::skip_or_fail("Chrome or Chromium", skip::CHROME_FIX);
        return;
    }
    let e = setup().await;
    let _chrome = ChromeGuard(e.tmp.path().join("local-chrome"));
    let base = serve().await;
    for (path, selector, says) in [
        ("card", "[name=name]", "card fields"),
        ("card", "[name=cvc]", "card fields"),
        ("text", "textarea", "card fields"),
        ("form", "[name=email]", "sends to a checkout"),
        ("checkout", "[aria-label='Full name']", "Enter on a checkout page"),
    ] {
        let why = line_break_and_enter(&e, &base, path, selector).await;
        assert!(why.as_deref().is_some_and(|w| w.contains(says)), "{selector} on /{path}: {why:?}");
    }
    // A page that can't be read still goes by its address
    let ctrl = open(&e, &format!("{base}/checkout/unread")).await;
    assert!(ctrl.payment_signals(None).await.is_err(), "the page can't be read");
    assert!(pay(&e, json!({"action": "type", "text": "\n"})).await.is_some());
}

#[tokio::test]
async fn a_line_break_typed_alone_by_number_asks_like_enter_there() {
    if computer::local_chrome_path().is_none() {
        skip::skip_or_fail("Chrome or Chromium", skip::CHROME_FIX);
        return;
    }
    let e = setup().await;
    let _chrome = ChromeGuard(e.tmp.path().join("local-chrome"));
    let base = serve().await;
    for (path, line, says) in [
        ("text", r#""CVC""#, "card fields"),
        ("text", r#""Amount""#, "card fields"),
        ("form", r#""Email""#, "sends to a checkout"),
        ("checkout", r#""Full name""#, "Enter on a checkout page"),
    ] {
        open(&e, &format!("{base}/{path}")).await;
        let typing = json!({"action": "type", "ref": ref_of(&listed(&e).await, line), "text": "\n"});
        let why = pay(&e, typing).await;
        assert!(why.as_deref().is_some_and(|w| w.contains(says)), "{line} on /{path}: {why:?}");
    }
}

/// The forms of [`address_page`] where Enter in the first field sends to a checkout.
const PAY_FORMS: &[&str] = &[
    "enter/inside", "enter/input", "enter/outside", "enter/image", "enter/relative", "enter/named", "enter/after-others", "enter/date", "enter/component",
    "enter/own-parts",
];
/// The ones where it doesn't.
const OTHER_FORMS: &[&str] = &["other/second", "other/disabled", "other/search", "other/newsletter", "other/login"];

/// What Enter in the first field on `/{path}` says. A line break typed alone, also by the field's
/// number, says the same.
async fn enter_in_the_first_field(e: &Env, base: &str, path: &str) -> Option<String> {
    let enter = line_break_and_enter(e, base, path, "form > input, form > textarea, #host").await;
    let typing = json!({"action": "type", "ref": ref_of(&listed(e).await, r#""Email""#), "text": "\n"});
    assert_eq!(pay(e, typing).await, enter, "by number on /{path}");
    enter
}

#[tokio::test]
async fn enter_on_payment_forms_is_checked() {
    if computer::local_chrome_path().is_none() {
        skip::skip_or_fail("Chrome or Chromium", skip::CHROME_FIX);
        return;
    }
    let e = setup().await;
    let _chrome = ChromeGuard(e.tmp.path().join("local-chrome"));
    let base = serve().await;
    let mut missed = Vec::new();
    for path in PAY_FORMS.iter().chain(&["notes"]) {
        let why = enter_in_the_first_field(&e, &base, path).await;
        if !why.as_deref().is_some_and(|w| w.contains("sends to a checkout") && w.contains("/shop/checkout/confirm")) {
            missed.push((path, why));
        }
    }
    assert!(missed.is_empty(), "{missed:?}");
    // The shell bots' API can't ask, so it leaves the form alone
    let ctrl = open(&e, &format!("{base}/enter/inside")).await;
    for args in [json!({"action": "key", "key": "Enter"}), json!({"action": "type", "text": "\n"})] {
        focus(&ctrl, "input").await;
        let (status, page) = post_act(&e.app, &e.bot.id, args.clone()).await;
        assert_eq!(status, StatusCode::OK);
        assert!(page["error"].as_str().unwrap_or("").starts_with("Not done: this looks like a payment"), "{args}: {page}");
        assert_eq!(title(&ctrl).await, "enter", "{args}: the form was not sent");
    }
}

#[tokio::test]
async fn enter_on_ordinary_forms_is_left_alone() {
    if computer::local_chrome_path().is_none() {
        skip::skip_or_fail("Chrome or Chromium", skip::CHROME_FIX);
        return;
    }
    let e = setup().await;
    let _chrome = ChromeGuard(e.tmp.path().join("local-chrome"));
    let base = serve().await;
    for path in OTHER_FORMS {
        assert_eq!(enter_in_the_first_field(&e, &base, path).await, None, "/{path}");
    }
    // Nor do other keys and other text on a payment form
    let ctrl = open(&e, &format!("{base}/enter/inside")).await;
    focus(&ctrl, "input").await;
    for args in [json!({"action": "key", "key": " "}), json!({"action": "key", "key": "Tab"}), json!({"action": "type", "text": "hello\n"})] {
        assert_eq!(pay(&e, args.clone()).await, None, "{args}");
    }
}

/// The forms do what the two tests above take them to do, in the Chrome that runs them.
#[tokio::test]
async fn enter_sends_the_test_forms_where_they_say() {
    if computer::local_chrome_path().is_none() {
        skip::skip_or_fail("Chrome or Chromium", skip::CHROME_FIX);
        return;
    }
    let e = setup().await;
    let _chrome = ChromeGuard(e.tmp.path().join("local-chrome"));
    let base = serve().await;
    let enter = json!({"type": "keyDown", "key": "Enter", "code": "Enter", "windowsVirtualKeyCode": 13, "text": "\r"});
    for (path, pays) in PAY_FORMS.iter().map(|p| (p, true)).chain(OTHER_FORMS.iter().map(|p| (p, false))) {
        let ctrl = open(&e, &format!("{base}/{path}")).await;
        focus(&ctrl, "form > input, #host").await;
        ctrl.send_cdp_command("Input.dispatchKeyEvent", enter.clone()).await.unwrap();
        let mut at = String::new();
        let looks = if pays { 100 } else { 10 };
        for _ in 0..looks {
            tokio::time::sleep(Duration::from_millis(50)).await;
            at = ctrl.sync_location().await.map(|(url, _)| url).unwrap_or_default();
            if at.contains("/checkout/") {
                break;
            }
        }
        assert_eq!(at.contains("/shop/checkout/confirm"), pays, "/{path} went to {at}");
    }
}

#[tokio::test]
async fn an_ordinary_shop_page_is_listed_the_same() {
    if computer::local_chrome_path().is_none() {
        skip::skip_or_fail("Chrome or Chromium", skip::CHROME_FIX);
        return;
    }
    let e = setup().await;
    let _chrome = ChromeGuard(e.tmp.path().join("local-chrome"));
    let base = serve().await;
    for page in ["field/plain", "img/plain", "form/plain", "iframe/plain"] {
        assert_eq!(read_wrong(&e, &base, page).await, Vec::<String>::new());
    }
}

#[tokio::test]
async fn a_shop_page_is_listed_in_full_and_asks_at_its_checkout() {
    if computer::local_chrome_path().is_none() {
        skip::skip_or_fail("Chrome or Chromium", skip::CHROME_FIX);
        return;
    }
    let e = setup().await;
    let _chrome = ChromeGuard(e.tmp.path().join("local-chrome"));
    let base = serve().await;
    let mut wrong = Vec::new();
    for name in ["matches", "parentElement", "title", "type", "innerText", "getAttribute", "getBoundingClientRect", "querySelectorAll", "closest", "contains"] {
        wrong.extend(read_wrong(&e, &base, &format!("field/{name}")).await);
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[tokio::test]
async fn every_shop_page_asks_at_its_checkout() {
    if computer::local_chrome_path().is_none() {
        skip::skip_or_fail("Chrome or Chromium", skip::CHROME_FIX);
        return;
    }
    let e = setup().await;
    let _chrome = ChromeGuard(e.tmp.path().join("local-chrome"));
    let base = serve().await;
    let mut wrong = Vec::new();
    for name in ["activeElement", "querySelectorAll", "elementFromPoint", "host"] {
        for kind in ["img", "form", "iframe"] {
            wrong.extend(read_wrong(&e, &base, &format!("{kind}/{name}")).await);
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[tokio::test]
async fn a_control_that_cannot_be_read_costs_only_itself() {
    if computer::local_chrome_path().is_none() {
        skip::skip_or_fail("Chrome or Chromium", skip::CHROME_FIX);
        return;
    }
    let e = setup().await;
    let _chrome = ChromeGuard(e.tmp.path().join("local-chrome"));
    let base = serve().await;
    let mut wrong = Vec::new();
    for name in ["innerText", "tagName", "shadowRoot"] {
        wrong.extend(read_wrong(&e, &base, &format!("part/{name}")).await);
    }
    wrong.extend(own_wrong(&e, &base, "card-field", r#"button "Continue""#, "card fields").await);
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// Opens `/own/{page}` and says what is wrong with it: its button isn't listed as `line`, or a
/// click on it doesn't ask.
async fn own_wrong(e: &Env, base: &str, page: &str, line: &str, says: &str) -> Vec<String> {
    open(e, &format!("{base}/own/{page}")).await;
    let list = listed(e).await;
    let mut lines = list["clickable"].as_array().into_iter().flatten().filter_map(Value::as_str);
    let Some(at) = lines.position(|l| l.contains(line)) else {
        return vec![format!("{page} lists {}", list["clickable"])];
    };
    let label = line.split('"').nth(1).unwrap();
    let mut wrong = Vec::new();
    for args in [json!({"action": "click", "ref": at + 1}), json!({"action": "click_text", "text": label})] {
        let why = pay(e, args.clone()).await;
        if !why.as_deref().is_some_and(|w| w.contains(says)) {
            wrong.push(format!("{page} {args}: {why:?}"));
        }
    }
    wrong
}

#[tokio::test]
async fn a_shop_page_with_its_own_kind_of_button_lists_it_and_asks() {
    if computer::local_chrome_path().is_none() {
        skip::skip_or_fail("Chrome or Chromium", skip::CHROME_FIX);
        return;
    }
    let e = setup().await;
    let _chrome = ChromeGuard(e.tmp.path().join("local-chrome"));
    let base = serve().await;
    let mut wrong = Vec::new();
    for (page, line, says) in [
        ("form", r#"button "Continue""#, "sends a checkout form"),
        ("plain-form", r#"button "Continue""#, "sends a checkout form"),
    ] {
        wrong.extend(own_wrong(&e, &base, page, line, says).await);
    }
    // A name that only the page's script knows, with nothing to see on the button, is no name: it isn't
    // listed, so there is no number or word to click it by
    for page in ["value", "plain-value", "form-value"] {
        open(&e, &format!("{base}/own/{page}")).await;
        let list = listed(&e).await["clickable"].clone();
        if list != json!([]) {
            wrong.push(format!("{page} lists {list}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[tokio::test]
async fn a_fill_fills_every_form_of_its_own_site() {
    if computer::local_chrome_path().is_none() {
        skip::skip_or_fail("Chrome or Chromium", skip::CHROME_FIX);
        return;
    }
    assert_titles(&[("fill/own-scope", "filled")]).await;
}

/// What the person's view says about the part it points at.
#[tokio::test]
async fn the_view_names_the_form_it_points_at() {
    if computer::local_chrome_path().is_none() {
        skip::skip_or_fail("Chrome or Chromium", skip::CHROME_FIX);
        return;
    }
    let e = setup().await;
    let _chrome = ChromeGuard(e.tmp.path().join("local-chrome"));
    let base = serve().await;
    let ask = format!(
        "({}, (() => {{ const f = [...document.forms].find((f) => f.textContent === 'Gift card'); \
         const q = Element.prototype.getBoundingClientRect.call(f); const p = globalThis.__kp.at(q.left + 100, q.top + 20); return [p.label, p.text]; }})())",
        kwnt::server::point::POINT_JS
    );
    for name in ["plain", "localName", "innerText", "getAttribute"] {
        let ctrl = open(&e, &format!("{base}/read/field/{name}")).await;
        let said = ctrl.send_cdp_command("Runtime.evaluate", json!({ "expression": ask, "returnByValue": true })).await.unwrap();
        assert_eq!(said["result"]["value"], json!(["form", "Gift card"]), "{name}: {said}");
    }
}

/// The line break really sends the made-up card form, so it waits for a yes, and the shell bots'
/// API, which can't ask, leaves it.
#[tokio::test]
async fn a_card_form_is_not_sent_by_a_typed_line_break_without_a_yes() {
    if computer::local_chrome_path().is_none() {
        skip::skip_or_fail("Chrome or Chromium", skip::CHROME_FIX);
        return;
    }
    let e = setup().await;
    let _chrome = ChromeGuard(e.tmp.path().join("local-chrome"));
    let base = serve().await;
    let inner = mcp_runtime::BrokerApprover {
        db: e.state.db.clone(),
        data_dir: e.state.config.data_dir.clone(),
        broker: e.state.broker.clone(),
        events: e.state.event_sender.clone(),
        timeout: Duration::from_millis(300),
        conversation: "c-pay".into(),
        chat: None,
        always_ask: false,
        strict_ask: false,
        started_by: None,
        steps: Default::default(),
    };
    let approver = SelfToolsApprover {
        inner: Arc::new(inner),
        always_ask: false,
        browser: Some((e.state.clone(), e.bot.id.clone())),
    };
    let ctrl = open(&e, &format!("{base}/card")).await;
    let by_number = json!({"action": "type", "ref": ref_of(&listed(&e).await, r#""CVC""#), "text": "\n"});
    for typing in [json!({"action": "type", "text": "\n"}), by_number] {
        focus(&ctrl, "[name=cvc]").await;
        assert_eq!(approver.decide(act_request(&e, typing.clone())).await, ApprovalOutcome::Unanswered, "{typing}");
        let (status, page) = post_act(&e.app, &e.bot.id, typing.clone()).await;
        assert_eq!(status, StatusCode::OK);
        assert!(page["error"].as_str().unwrap_or("").starts_with("Not done: this looks like a payment"), "{typing}: {page}");
        assert!(page["payment"].as_str().unwrap_or("").contains("card fields"), "{typing}: {page}");
        assert_eq!(title(&ctrl).await, "card", "{typing}: the form was not sent");
    }
    // Typed past the check, the same line break sends the form
    focus(&ctrl, "[name=cvc]").await;
    ctrl.send_cdp_command("Input.insertText", json!({"text": "\n"})).await.unwrap();
    assert_eq!(title(&ctrl).await, "sent");
}

#[tokio::test]
async fn a_line_break_asks_nothing_new_where_enter_does_not_or_with_other_text() {
    if computer::local_chrome_path().is_none() {
        skip::skip_or_fail("Chrome or Chromium", skip::CHROME_FIX);
        return;
    }
    let e = setup().await;
    let _chrome = ChromeGuard(e.tmp.path().join("local-chrome"));
    let base = serve().await;
    // A plain search box, with and without a number
    for path in ["form", "plain"] {
        assert_eq!(line_break_and_enter(&e, &base, path, "[name=q]").await, None, "/{path}");
        let r = ref_of(&listed(&e).await, r#""Search""#);
        assert_eq!(pay(&e, json!({"action": "type", "ref": r, "text": "\n"})).await, None, "/{path}");
    }
    // Text that ends in a line break doesn't send the card form, so it doesn't ask
    let ctrl = open(&e, &format!("{base}/card")).await;
    focus(&ctrl, "[name=name]").await;
    let hello = json!({"action": "type", "text": "hello\n"});
    assert_eq!(pay(&e, hello.clone()).await, None);
    let (_, page) = post_act(&e.app, &e.bot.id, hello).await;
    assert!(page.get("error").is_none(), "{page}");
    assert_eq!(title(&ctrl).await, "card");
    // By number on a page that can't be read: the click's address rule, as today
    for path in ["unread", "checkout/unread"] {
        let ctrl = open(&e, &format!("{base}/{path}")).await;
        assert!(ctrl.payment_signals(None).await.is_err(), "the page can't be read");
        let typing = json!({"action": "type", "ref": 1, "text": "\n"});
        assert_eq!(pay(&e, typing).await.is_some(), path.starts_with("checkout"), "/{path}");
    }
}

/// Pages with a file field. "Attach receipt" opens its picker.
fn file_page(path: &str, port: u16) -> Option<String> {
    const CARD: &str = "<input autocomplete=cc-number aria-label='Card number'>";
    const PICK: &str = "<input type=file id=f name=receipt style='display:none'>";
    // The title shows what the page did
    const ON_CHANGE: &str = "<script>f.onchange = () => f.form.requestSubmit()</script>";
    let form = |inside: &str| format!("<form onsubmit=\"document.title='sent';return false\">{inside}{PICK}<button>Send</button></form>");
    let other = format!("<iframe title='Secure card payment input frame' src='http://localhost:{port}/plain' style='width:300px;height:40px'></iframe>");
    let body = match path {
        "/receipt-card" => format!("{}{ON_CHANGE}", form(CARD)),
        "/receipt-listener" => format!("{}<script>document.addEventListener('change', () => document.title = 'sent')</script>", form(CARD)),
        "/receipt-still" => format!("{}<script>f.onchange = () => document.title = 'picked'</script>", form(CARD)),
        "/receipt-frame" => format!("{}{ON_CHANGE}", form(&other)),
        "/receipt-plain" => format!("{}{ON_CHANGE}", form("<input name=title value=holiday>")),
        "/receipt-named" => format!("{}{ON_CHANGE}", form("").replace("name=receipt", "name=credit_card_statement")),
        "/receipt-elsewhere" => format!("<form>{CARD}</form>{}{ON_CHANGE}", form("")),
        // nested deeper than kwnt's own script can go, so the page can't be read
        "/receipt-unread" => format!(
            "{}<div id=deep style='display:none'></div><script>let at = deep; for (let i = 0; i < 20000; i++) {{\
             const root = at.attachShadow({{mode: 'open'}}); at = document.createElement('div'); root.append(at) }}</script>",
            form("")
        ),
        _ => return None,
    };
    Some(format!("<!doctype html><title>receipt</title>{body}<p><button type=button onclick=f.click()>Attach receipt</button></p>"))
}

/// Clicks "Attach receipt" on the open page, past the check a bot's click would get, and waits for
/// the picker.
async fn pick(ctrl: &kwnt::sandbox::BrowserController) {
    let before = ctrl.open_picker().map_or(0, |p| p.serial);
    ctrl.click_target(&ClickTarget::Text("Attach receipt".into())).await.unwrap();
    for _ in 0..50 {
        if ctrl.open_picker().is_some_and(|p| p.serial > before) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("no file picker opened");
}

async fn upload_check(e: &Env) -> ActCheck {
    browser_act_check(&e.state, &e.bot.id, &json!({"action": "upload"}), false).await.0
}

/// A receipt in the bot's folder, as `browser_upload` names it.
async fn receipt(e: &Env) -> &'static str {
    let (_, folder) = resolve_sandbox_target_info(&e.state, &e.bot.id).await.expect("the bot's folder");
    std::fs::create_dir_all(folder.join("downloads")).unwrap();
    std::fs::write(folder.join("downloads/receipt.txt"), b"a receipt").unwrap();
    "downloads/receipt.txt"
}

#[tokio::test]
async fn an_upload_into_a_form_with_card_details_asks() {
    if computer::local_chrome_path().is_none() {
        skip::skip_or_fail("Chrome or Chromium", skip::CHROME_FIX);
        return;
    }
    let e = setup().await;
    let _chrome = ChromeGuard(e.tmp.path().join("local-chrome"));
    let base = serve().await;
    for path in ["/receipt-card", "/receipt-listener", "/receipt-still", "/receipt-frame"] {
        let ctrl = open(&e, &format!("{base}{path}")).await;
        pick(&ctrl).await;
        assert_eq!(upload_check(&e).await, ActCheck::Pays(UPLOAD_PAYS.into()), "{path}");
    }
}

#[tokio::test]
async fn an_upload_into_any_other_form_goes_on() {
    if computer::local_chrome_path().is_none() {
        skip::skip_or_fail("Chrome or Chromium", skip::CHROME_FIX);
        return;
    }
    let e = setup().await;
    let _chrome = ChromeGuard(e.tmp.path().join("local-chrome"));
    let base = serve().await;
    let file = receipt(&e).await;
    for path in ["/receipt-plain", "/receipt-elsewhere", "/receipt-named"] {
        let ctrl = open(&e, &format!("{base}{path}")).await;
        pick(&ctrl).await;
        assert_eq!(upload_check(&e).await, ActCheck::Clear, "{path}");
        let (_, page) = post_act(&e.app, &e.bot.id, json!({"action": "upload", "files": [file]})).await;
        assert!(page.get("error").is_none(), "{path}: {page}");
        assert_eq!(title(&ctrl).await, "sent", "{path}");
    }
}

#[tokio::test]
async fn the_shell_api_looks_at_an_upload_too() {
    if computer::local_chrome_path().is_none() {
        skip::skip_or_fail("Chrome or Chromium", skip::CHROME_FIX);
        return;
    }
    let e = setup().await;
    let _chrome = ChromeGuard(e.tmp.path().join("local-chrome"));
    let base = serve().await;
    let file = receipt(&e).await;
    let ctrl = open(&e, &format!("{base}/receipt-card")).await;
    pick(&ctrl).await;
    let (status, page) = post_act(&e.app, &e.bot.id, json!({"action": "upload", "files": [file]})).await;
    assert_eq!(status, StatusCode::OK);
    assert!(page["error"].as_str().unwrap_or("").starts_with("Not done: this looks like a payment"), "{page}");
    assert_eq!(page["payment"], UPLOAD_PAYS, "{page}");
    assert_eq!(title(&ctrl).await, "receipt", "no file was handed over");
    assert!(ctrl.open_picker().is_some(), "the picker is still open");
}

#[tokio::test]
async fn an_upload_on_a_page_that_cannot_be_read_is_not_done() {
    if computer::local_chrome_path().is_none() {
        skip::skip_or_fail("Chrome or Chromium", skip::CHROME_FIX);
        return;
    }
    let e = setup().await;
    let _chrome = ChromeGuard(e.tmp.path().join("local-chrome"));
    let base = serve().await;
    let file = receipt(&e).await;
    let ctrl = open(&e, &format!("{base}/receipt-unread")).await;
    pick(&ctrl).await;
    assert_eq!(upload_check(&e).await, ActCheck::Unread);
    let (_, page) = post_act(&e.app, &e.bot.id, json!({"action": "upload", "files": [file]})).await;
    assert_eq!(page["error"], kwnt::mcp::UNREAD_TEXT, "{page}");
    assert_eq!(title(&ctrl).await, "receipt", "no file was handed over");
    assert!(ctrl.open_picker().is_some(), "the picker is still open");
}

/// `browser_upload` as an engine runs it: through kwnt's own tools.
async fn upload_tool(e: &Env, token: &str, file: &str) -> (String, bool) {
    let call = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": "browser_upload", "arguments": {"files": [file]}}});
    let req = Request::builder()
        .method("POST")
        .uri("/api/mcp/self")
        .header("content-type", "application/json")
        .header("authorization", format!("Bearer {token}"))
        .body(Body::from(call.to_string()))
        .unwrap();
    let resp = e.app.clone().oneshot(req).await.unwrap();
    let v: Value = serde_json::from_slice(&to_bytes(resp.into_body(), usize::MAX).await.unwrap()).unwrap();
    let text = v["result"]["content"][0]["text"].as_str().unwrap_or("").to_string();
    (text, v["result"]["isError"].as_bool().unwrap_or(false))
}

#[tokio::test]
async fn a_yes_to_an_upload_is_for_that_picker() {
    if computer::local_chrome_path().is_none() {
        skip::skip_or_fail("Chrome or Chromium", skip::CHROME_FIX);
        return;
    }
    let e = setup().await;
    let _chrome = ChromeGuard(e.tmp.path().join("local-chrome"));
    let base = serve().await;
    let file = receipt(&e).await;
    let scope = SelfScope { kwant_id: e.bot.id.clone(), kwant_name: e.bot.name.clone(), sandbox_target: Some(e.bot.id.clone()), ..Default::default() };
    let (_ctx, token) = mcp_runtime::prepare_turn_with_self(&e.state, &e.bot, Some("t-pay".into()), None, Some(scope)).await.unwrap();
    let inner = mcp_runtime::BrokerApprover {
        db: e.state.db.clone(),
        data_dir: e.state.config.data_dir.clone(),
        broker: e.state.broker.clone(),
        events: e.state.event_sender.clone(),
        timeout: Duration::from_secs(20),
        conversation: "c-pay".into(),
        chat: None,
        always_ask: false,
        strict_ask: false,
        started_by: None,
        steps: Default::default(),
    };
    let approver = Arc::new(SelfToolsApprover {
        inner: Arc::new(inner),
        always_ask: false,
        browser: Some((e.state.clone(), e.bot.id.clone())),
    });
    let ask = |answer: ApprovalDecision| {
        let (approver, broker) = (approver.clone(), e.state.broker.clone());
        let mut request = act_request(&e, json!({"files": [file]}));
        request.tool = "browser_upload".into();
        request.tool_name = format!("mcp__{SELF_SERVER_NAME}__browser_upload");
        async move {
            let decision = tokio::spawn(async move { approver.decide(request).await });
            let card = tokio::time::timeout(Duration::from_secs(10), async {
                loop {
                    if let Some(id) = broker.pending_ids().await.pop() {
                        break id;
                    }
                    tokio::time::sleep(Duration::from_millis(50)).await;
                }
            })
            .await
            .expect("a card");
            assert!(broker.resolve(&card, answer).await);
            decision.await.unwrap()
        }
    };
    let ctrl = open(&e, &format!("{base}/receipt-card")).await;
    pick(&ctrl).await;

    // A step that comes without a card's yes is looked at where it runs, and not done
    let (said, is_error) = upload_tool(&e, &token, file).await;
    assert!(is_error && said.contains("Not done: this looks like a payment"), "{said}");

    assert_ne!(ask(ApprovalDecision::Deny).await, ApprovalOutcome::Allowed);
    assert_eq!(title(&ctrl).await, "receipt", "a no hands over nothing");
    e.state.broker.declined.clear(&e.bot.id, "c-pay"); // the person writes again

    // Another picker opened after the yes: looked at again
    assert_eq!(ask(ApprovalDecision::AllowOnce).await, ApprovalOutcome::Allowed);
    pick(&ctrl).await;
    let (said, is_error) = upload_tool(&e, &token, file).await;
    assert!(is_error && said.contains("Not done: this looks like a payment"), "{said}");
    assert_eq!(title(&ctrl).await, "receipt");

    assert_eq!(ask(ApprovalDecision::AllowOnce).await, ApprovalOutcome::Allowed);
    let (said, is_error) = upload_tool(&e, &token, file).await;
    assert!(!is_error, "{said}");
    assert_eq!(title(&ctrl).await, "sent");
    mcp_runtime::finish_turn(&e.state, &token).await;
}

