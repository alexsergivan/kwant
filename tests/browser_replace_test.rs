//! `type` with `replace: true`, through a real Chrome: it types over what a one-line or multi-line
//! text field holds, and types nothing anywhere else (a page editor, where selecting all would take
//! the document; a read-only field; a button). The tests that need a page are skipped when no Chrome
//! is installed.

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
    broker::PermissionBroker,
    config::Config,
    db::{models::Kwant, spaces::SpaceId, Database},
    mcp::SELF_SERVER_NAME,
    router::LayaRouter,
    sandbox::{computer, progress},
    server::{
        busy_retry,
        continuity::{browser_act_payment, SelfScope},
        create_router, mcp_runtime,
        routes::get_or_create_browser_controller,
        AppState,
    },
    tools::ToolRunner,
};
use serde_json::{json, Value};
use tempfile::{tempdir, TempDir};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tower::ServiceExt;

/// Filled fields: one line, several lines, empty, a password, one that cancels every key, one the
/// page draws anew on every input, one in a frame and one in a shadow root.
const FIELDS_PAGE: &str = r#"<!doctype html><meta charset="utf-8"><title>Trip</title>
<input id="city" aria-label="City" value="Berlin">
<textarea id="notes" aria-label="Notes" rows="4">one
two
three</textarea>
<input id="code" aria-label="Code" value="12345">
<input id="blank" aria-label="Blank">
<input id="secret" type="password" aria-label="Secret" value="old-secret">
<input id="guarded" aria-label="Guarded" value="Berlin" onkeydown="event.preventDefault()">
<div id="live"><input id="redrawn" aria-label="Redrawn" value="before"></div>
<div id="host"></div>
<iframe title="inner" srcdoc="<input id='inner' aria-label='Framed' value='abcde'>" style="width:300px;height:60px"></iframe>
<script>
  function draw(value) {
    const live = document.getElementById('live');
    live.innerHTML = '<input id="redrawn" aria-label="Redrawn">';
    const field = live.firstChild;
    field.value = value;
    field.oninput = function () { draw(field.value); live.firstChild.focus(); };
  }
  draw('before');
  document.getElementById('host').attachShadow({ mode: 'open' }).innerHTML = '<input aria-label="Shaded" value="shade">';
</script>"#;

/// Places `replace` must leave alone.
const OTHER_PAGE: &str = r#"<!doctype html><meta charset="utf-8"><title>Draft</title>
<div id="editor" contenteditable="true" aria-label="Editor" style="border:1px solid gray;width:300px">keep every word</div>
<input id="locked" aria-label="Locked" value="keep" readonly>
<input id="amount" type="number" aria-label="Amount" value="5">
<input id="other" aria-label="Other" value="keep">
<input id="shy" aria-label="Shy" value="shy" onmousedown="event.preventDefault()">
<button onclick="window.pressed = (window.pressed || 0) + 1">Go</button>"#;

/// One field that already holds what will be written into it.
const SAME_PAGE: &str = r#"<!doctype html><meta charset="utf-8"><title>Same</title>
<input id="f" aria-label="Name" value="kept">"#;

async fn serve() -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        loop {
            let Ok((mut sock, _)) = listener.accept().await else { break };
            tokio::spawn(async move {
                let mut buf = vec![0u8; 4096];
                let n = sock.read(&mut buf).await.unwrap_or(0);
                let request = String::from_utf8_lossy(&buf[..n]);
                let page = if request.starts_with("GET /other") {
                    OTHER_PAGE
                } else if request.starts_with("GET /same") {
                    SAME_PAGE
                } else {
                    FIELDS_PAGE
                };
                let response = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{page}",
                    page.len()
                );
                let _ = sock.write_all(response.as_bytes()).await;
                let _ = sock.shutdown().await;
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

/// Opens `url` in the bot's browser.
async fn open(e: &Env, url: &str) -> kwnt::sandbox::BrowserController {
    let ctrl = get_or_create_browser_controller(&e.state, &e.bot.id).await.unwrap();
    ctrl.navigate(url).await.unwrap();
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    ctrl
}

async fn get_page(e: &Env) -> Value {
    let req = Request::builder().uri(format!("/api/sandbox/{}/page", e.bot.id)).body(Body::empty()).unwrap();
    let resp = e.app.clone().oneshot(req).await.unwrap();
    let bytes = to_bytes(resp.into_body(), usize::MAX).await.unwrap();
    serde_json::from_slice(&bytes).unwrap()
}

async fn act(e: &Env, body: Value) -> Value {
    let req = Request::builder()
        .method("POST")
        .uri(format!("/api/sandbox/{}/act", e.bot.id))
        .header("content-type", "application/json")
        .body(Body::from(body.to_string()))
        .unwrap();
    let resp = e.app.clone().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK, "{body}");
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

/// `replace` on the field listed as `name`.
async fn replace(e: &Env, page: &Value, name: &str, text: &str) -> Value {
    let field = ref_of(page, &format!("\"{name}\""));
    act(e, json!({"action": "type", "ref": field, "text": text, "replace": true})).await
}

async fn value(ctrl: &kwnt::sandbox::BrowserController, js: &str) -> String {
    let res = ctrl.send_cdp_command("Runtime.evaluate", json!({"expression": js, "returnByValue": true})).await.unwrap();
    res["result"]["value"].as_str().unwrap_or_default().to_string()
}

async fn field(ctrl: &kwnt::sandbox::BrowserController, id: &str) -> String {
    value(ctrl, &format!("document.getElementById('{id}').value")).await
}

fn no_chrome() -> bool {
    let none = computer::local_chrome_path().is_none();
    if none {
        skip::skip_or_fail("Chrome or Chromium", skip::CHROME_FIX);
    }
    none
}

#[tokio::test]
async fn replace_types_over_what_a_text_field_holds() {
    if no_chrome() {
        return;
    }
    let e = setup().await;
    let _chrome = ChromeGuard(e.tmp.path().join("local-chrome"));
    let base = serve().await;
    let ctrl = open(&e, &format!("{base}/fields")).await;
    value(&ctrl, "window.seen = []; for (const t of ['beforeinput', 'input']) document.getElementById('city').addEventListener(t, e => seen.push(t)); ''").await;
    let page = get_page(&e).await;

    // A filled one-line field; the page hears ordinary input events
    let page = replace(&e, &page, "City", "Hamburg").await;
    assert_eq!(field(&ctrl, "city").await, "Hamburg", "{page}");
    assert_eq!(page["result"], "replaced the text in \"City (field)\" with 7 chars", "{page}");
    assert_eq!(value(&ctrl, "seen.join()").await, "beforeinput,input");

    // Several lines
    let page = replace(&e, &page, "Notes", "first\nsecond").await;
    assert_eq!(field(&ctrl, "notes").await, "first\nsecond", "{page}");

    // A new text of the same length is still a change, and says so
    let page = replace(&e, &page, "Code", "54321").await;
    assert_eq!(field(&ctrl, "code").await, "54321", "{page}");
    let page = replace(&e, &page, "Code", "11111").await;
    assert_eq!(page["changed"], "The field's text was replaced.", "{page}");

    // A field with nothing in it, then emptied again
    let page = replace(&e, &page, "Blank", "new").await;
    assert_eq!(field(&ctrl, "blank").await, "new", "{page}");
    let page = replace(&e, &page, "Blank", "").await;
    assert_eq!(field(&ctrl, "blank").await, "", "{page}");
    assert_eq!(page["result"], "emptied \"Blank (field)\"", "{page}");

    // What a field held is never repeated back
    let page = replace(&e, &page, "Secret", "new-secret").await;
    assert_eq!(field(&ctrl, "secret").await, "new-secret");
    assert!(!page.to_string().contains("old-secret"), "{page}");

    // A page that cancels every key still gets its text replaced, not added to
    let page = replace(&e, &page, "Guarded", "Hamburg").await;
    assert_eq!(field(&ctrl, "guarded").await, "Hamburg", "{page}");

    // Drawn anew on every input, in a frame, in a shadow root
    let page = replace(&e, &page, "Redrawn", "after").await;
    assert_eq!(field(&ctrl, "redrawn").await, "after", "{page}");
    let page = replace(&e, &page, "Framed", "vwxyz").await;
    let framed = "document.querySelector('iframe').contentDocument.getElementById('inner').value";
    assert_eq!(value(&ctrl, framed).await, "vwxyz", "{page}");
    let page = replace(&e, &page, "Shaded", "light").await;
    let shaded = "document.getElementById('host').shadowRoot.querySelector('input').value";
    assert_eq!(value(&ctrl, shaded).await, "light", "{page}");

    // Without a ref: the focused field
    let page = act(&e, json!({"action": "type", "text": "dark", "replace": true})).await;
    assert_eq!(value(&ctrl, shaded).await, "dark", "{page}");
    assert_eq!(page["result"], "replaced the text in the focused field with 4 chars", "{page}");

    // Without replace, typing still adds to what is there
    let city = ref_of(&page, "\"City\"");
    let page = act(&e, json!({"action": "type", "ref": city, "text": "!"})).await;
    let added = field(&ctrl, "city").await;
    assert!(added.len() == "Hamburg!".len() && added.contains('!'), "{added}: {page}");
}

#[tokio::test]
async fn replace_is_refused_outside_a_text_field_and_leaves_the_page_alone() {
    if no_chrome() {
        return;
    }
    let e = setup().await;
    let _chrome = ChromeGuard(e.tmp.path().join("local-chrome"));
    let base = serve().await;
    let ctrl = open(&e, &format!("{base}/other")).await;
    let untouched = "[document.getElementById('editor').textContent, ...['locked', 'amount', 'other', 'shy'].map(i => document.getElementById(i).value), window.pressed || 0].join('|')";
    let before = "keep every word|keep|5|keep|shy|0";
    let refused = |page: &Value, why: &str| {
        let error = page["error"].as_str().unwrap_or_default();
        assert!(error.starts_with("Didn't replace anything: ") && error.contains(why), "{why}: {page}");
        assert!(page["result"].is_null(), "{page}");
    };

    let page = get_page(&e).await;
    let page = replace(&e, &page, "Editor", "x").await;
    refused(&page, "page editor");
    let page = replace(&e, &page, "Locked", "x").await;
    refused(&page, "read-only");
    let page = replace(&e, &page, "Go", "x").await;
    refused(&page, "not a text field");
    assert_eq!(value(&ctrl, &format!("String({untouched})")).await, before);

    // A number field would be left empty by words
    let page = replace(&e, &page, "Amount", "twelve").await;
    refused(&page, "plain number");
    // The click leaves the focus in another field: that one must not be typed over
    value(&ctrl, "document.getElementById('other').focus(); ''").await;
    let page = replace(&e, &page, "Shy", "x").await;
    refused(&page, "somewhere else");
    // No ref, with the editor focused
    value(&ctrl, "document.getElementById('editor').focus(); ''").await;
    let page = act(&e, json!({"action": "type", "text": "x", "replace": true})).await;
    refused(&page, "page editor");
    assert_eq!(value(&ctrl, &format!("String({untouched})")).await, before);

    // A ref that can't be read doesn't turn into "the focused field", and no text is not ""
    value(&ctrl, "document.getElementById('other').focus(); ''").await;
    let page = act(&e, json!({"action": "type", "ref": "Amount", "text": "x", "replace": true})).await;
    assert!(page["error"].as_str().unwrap().contains("ref has to be a number"), "{page}");
    let page = act(&e, json!({"action": "type", "replace": true})).await;
    assert!(page["error"].as_str().unwrap().contains("replace needs text"), "{page}");
    assert_eq!(value(&ctrl, &format!("String({untouched})")).await, before);
}

#[tokio::test]
async fn the_same_replace_a_third_time_is_stopped_and_adding_is_another_action() {
    if no_chrome() {
        return;
    }
    let e = setup().await;
    let _chrome = ChromeGuard(e.tmp.path().join("local-chrome"));
    let base = serve().await;
    let ctrl = open(&e, &format!("{base}/same")).await;
    value(&ctrl, "document.getElementById('f').focus(); ''").await;
    let same = json!({"action": "type", "text": "kept", "replace": true});

    for _ in 0..2 {
        let page = act(&e, same.clone()).await;
        assert_eq!(page["changed"], "Nothing on the page changed.", "{page}");
        assert!(page["error"].is_null(), "{page}");
    }
    let page = act(&e, same.clone()).await;
    assert_eq!(page["error"], progress::REPEAT_STOP, "{page}");

    // Adding the same text is a different action, so it runs
    let page = act(&e, json!({"action": "type", "text": "kept"})).await;
    assert!(page["error"].is_null(), "{page}");
    assert_eq!(field(&ctrl, "f").await.len(), "keptkept".len(), "{page}");
}

#[tokio::test]
async fn the_bot_tool_passes_replace_to_the_page() {
    let e = setup().await;
    let _chrome = ChromeGuard(e.tmp.path().join("local-chrome"));
    let scope = SelfScope {
        kwant_id: e.bot.id.clone(),
        kwant_name: e.bot.name.clone(),
        sandbox_target: Some(e.bot.id.clone()),
        ..Default::default()
    };
    let (_ctx, token) = mcp_runtime::prepare_turn_with_self(&e.state, &e.bot, None, None, Some(scope)).await.unwrap();
    let rpc = |method: &str, params: Value| {
        let req = Request::builder()
            .method("POST")
            .uri("/api/mcp/self")
            .header("content-type", "application/json")
            .header("authorization", format!("Bearer {token}"))
            .body(Body::from(json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params}).to_string()))
            .unwrap();
        let app = e.app.clone();
        async move {
            let resp = app.oneshot(req).await.unwrap();
            let bytes = to_bytes(resp.into_body(), usize::MAX).await.unwrap();
            serde_json::from_slice::<Value>(&bytes).unwrap()
        }
    };
    let listed = rpc("tools/list", json!({})).await;
    let tool = listed["result"]["tools"].as_array().unwrap().iter().find(|t| t["name"] == "browser_act");
    let tool = tool.unwrap_or_else(|| panic!("browser_act from {SELF_SERVER_NAME}: {listed}"));
    assert_eq!(tool["inputSchema"]["properties"]["replace"]["type"], "boolean", "{tool}");

    if no_chrome() {
        return;
    }
    let base = serve().await;
    let call = |name: &str, args: Value| rpc("tools/call", json!({"name": name, "arguments": args}));
    call("browser_open", json!({"url": format!("{base}/same")})).await;
    let ctrl = get_or_create_browser_controller(&e.state, &e.bot.id).await.unwrap();
    value(&ctrl, "document.getElementById('f').focus(); ''").await;
    let done = call("browser_act", json!({"action": "type", "text": "changed", "replace": true})).await;
    assert_eq!(field(&ctrl, "f").await, "changed", "{done}");
}

/// The payment check reads a `type` with `replace` exactly as one without.
#[tokio::test]
async fn a_card_number_asks_with_replace_as_without() {
    let e = setup().await;
    let card = json!({"action": "type", "ref": 1, "text": "4111 1111 1111 1111"});
    let mut over = card.clone();
    over["replace"] = json!(true);
    let asks = browser_act_payment(&e.state, &e.bot.id, &card).await;
    assert!(asks.is_some());
    assert_eq!(browser_act_payment(&e.state, &e.bot.id, &over).await, asks);
}

/// A step kept for a retry (a busy browser, a restart) is its arguments, cut short: `replace` is
/// written before the text, so a long text can't push it off and turn the retry into adding.
#[test]
fn a_kept_step_still_says_replace() {
    let turn = "a_kept_step_still_says_replace";
    busy_retry::note(turn, "browser_act", &json!({"action": "type", "ref": 5, "text": "x".repeat(1000), "replace": true}), true);
    let step = busy_retry::take(turn).expect("ended busy");
    assert!(busy_retry::prompt(&step, "Fill the form").contains(r#""replace":true"#), "{}", step.args);
}
