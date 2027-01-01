//! A bot's key presses in kwnt's own browser, through a real headless Chrome (0.8.0 F-1): Enter
//! submits a form, and letters, Space, Backspace and Tab still do what they do on a keyboard.
//! Before the fix the bot's Enter went out as a bare `rawKeyDown` with only `key` and `code`:
//! keydown fired, the form never submitted. Skipped when no Chrome is installed.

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
    router::LayaRouter,
    sandbox::{browser::BrowserController, computer, ClickTarget},
    server::{create_router, restart_resume::says_it_sends, routes::get_or_create_browser_controller, AppState},
    tools::ToolRunner,
};
use serde_json::{json, Value};
use std::time::Duration;
use tempfile::{tempdir, TempDir};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tower::ServiceExt;

/// A search form (two fields, no script that submits it) and the page it lands on.
const FORM: &str = "<!doctype html><title>form</title>\
    <form action=/done method=get><input id=q name=q><input id=other name=other><button>Go</button></form>\
    <script>window.keys=[];addEventListener('keydown',e=>keys.push(e.key),true)</script>";

async fn serve() -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            tokio::spawn(async move {
                let mut buf = [0u8; 4096];
                let n = stream.read(&mut buf).await.unwrap_or(0);
                let head = String::from_utf8_lossy(&buf[..n]);
                let path = head.split_whitespace().nth(1).unwrap_or("/").to_string();
                let page = if path.starts_with("/done") {
                    format!("<!doctype html><title>done</title><p>submitted {}</p>", path.replace('<', ""))
                } else {
                    FORM.to_string()
                };
                let reply = format!(
                    "HTTP/1.1 200 OK\r\ncontent-type: text/html\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{page}",
                    page.len()
                );
                let _ = stream.write_all(reply.as_bytes()).await;
            });
        }
    });
    format!("http://127.0.0.1:{port}/form")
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

/// The bot's own browser action route, as `browser_act` uses it.
async fn act(e: &Env, body: Value) -> (StatusCode, Value) {
    let req = Request::builder()
        .method("POST")
        .uri(format!("/api/sandbox/{}/act", e.bot.id))
        .header("content-type", "application/json")
        .body(Body::from(body.to_string()))
        .unwrap();
    let resp = e.app.clone().oneshot(req).await.unwrap();
    let status = resp.status();
    let bytes = to_bytes(resp.into_body(), usize::MAX).await.unwrap();
    (status, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
}

async fn press(e: &Env, key: &str) {
    let (status, v) = act(e, json!({"action": "key", "key": key})).await;
    assert_eq!(status, StatusCode::OK, "{key}: {v}");
    assert_eq!(v["result"], format!("pressed {key}"), "{key}: {v}");
}

async fn eval(ctrl: &BrowserController, js: &str) -> Value {
    let res = ctrl.send_cdp_command("Runtime.evaluate", json!({"expression": js, "returnByValue": true})).await.unwrap();
    res["result"]["value"].clone()
}

/// The page's address once it stops being the form (or the form's, after `wait`).
async fn url_after(ctrl: &BrowserController, wait: Duration) -> String {
    let until = tokio::time::Instant::now() + wait;
    loop {
        let url = eval(ctrl, "location.href").await.as_str().unwrap_or_default().to_string();
        if url.contains("/done") || tokio::time::Instant::now() >= until {
            return url;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

#[tokio::test]
async fn a_bots_enter_submits_the_form_and_other_keys_still_type() {
    if computer::local_chrome_path().is_none() {
        skip::skip_or_fail("Chrome or Chromium", skip::CHROME_FIX);
        return;
    }
    let e = setup().await;
    let _chrome = ChromeGuard(e.tmp.path().join("local-chrome"));
    let url = serve().await;
    let ctrl = get_or_create_browser_controller(&e.state, &e.bot.id).await.expect("local Chrome session");

    // The old event, a bare rawKeyDown/keyUp with key and code: keydown fires, nothing submits.
    // This is what the bot sent before, so the test below can tell the two apart.
    ctrl.navigate(&url).await.unwrap();
    eval(&ctrl, "document.getElementById('q').focus(); q.value='old'").await;
    for kind in ["rawKeyDown", "keyUp"] {
        ctrl.send_cdp_command("Input.dispatchKeyEvent", json!({"type": kind, "key": "Enter", "code": "Enter"})).await.unwrap();
    }
    assert_eq!(eval(&ctrl, "keys.join()").await, "Enter", "the page saw the key");
    assert!(url_after(&ctrl, Duration::from_millis(1500)).await.ends_with("/form"), "the old event never submitted");

    // The bot's keys now: letters, Space and punctuation type, Backspace deletes
    ctrl.navigate(&url).await.unwrap();
    eval(&ctrl, "document.getElementById('q').focus()").await;
    for key in ["h", "i", "x", "Backspace", "Space", "A", "!", "/"] {
        press(&e, key).await;
    }
    assert_eq!(eval(&ctrl, "q.value").await, "hi A!/");
    assert_eq!(eval(&ctrl, "keys.join(' ')").await, "h i x Backspace   A ! /");

    // Tab moves to the next field, and typing goes there
    press(&e, "Tab").await;
    assert_eq!(eval(&ctrl, "document.activeElement.id").await, "other");
    press(&e, "z").await;
    assert_eq!(eval(&ctrl, "other.value").await, "z");

    // Enter submits the form, with both fields
    press(&e, "Enter").await;
    let landed = url_after(&ctrl, Duration::from_secs(10)).await;
    assert!(landed.ends_with("/done?q=hi+A%21%2F&other=z"), "{landed}");
    assert_eq!(eval(&ctrl, "document.title").await, "done");

    // The default key of the act route is Enter too
    ctrl.navigate(&url).await.unwrap();
    eval(&ctrl, "document.getElementById('q').focus(); q.value='again'").await;
    let (status, v) = act(&e, json!({"action": "key"})).await;
    assert_eq!((status, &v["result"]), (StatusCode::OK, &json!("pressed Enter")), "{v}");
    assert!(url_after(&ctrl, Duration::from_secs(10)).await.ends_with("/done?q=again&other="));

    // A key kwnt can't describe is refused with a hint, and nothing reaches the page
    ctrl.navigate(&url).await.unwrap();
    let (status, v) = act(&e, json!({"action": "key", "key": "Control+a"})).await;
    assert_eq!(status, StatusCode::OK, "the act route answers the page: {v}");
    assert!(v.get("result").is_none(), "{v}");
    assert!(v["error"].as_str().unwrap_or_default().contains("To enter text, type it."), "{v}");
    assert_eq!(eval(&ctrl, "keys.length").await, 0);

    // The person's own v1 route: the same Enter, and a bad key is a 400 with the reason
    eval(&ctrl, "document.getElementById('q').focus(); q.value='person'").await;
    let person = |body: Value| {
        Request::builder()
            .method("POST")
            .uri(format!("/api/sandbox/{}/interact", e.bot.id))
            .header("content-type", "application/json")
            .body(Body::from(body.to_string()))
            .unwrap()
    };
    let resp = e.app.clone().oneshot(person(json!({"action": "key", "key": "Unidentified"}))).await.unwrap();
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
    let resp = e.app.clone().oneshot(person(json!({"action": "key", "key": "Enter", "code": "Enter"}))).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    assert!(url_after(&ctrl, Duration::from_secs(10)).await.ends_with("/done?q=person&other="));
}

/// `key` sent with a `code` beside it, with the focus in the empty first field. Returns the act
/// route's answer, and what the page got: each keydown's key and code, the field, the address.
async fn press_with_code(key: &str, code: &str) -> Option<(Value, Value, String)> {
    if computer::local_chrome_path().is_none() {
        skip::skip_or_fail("Chrome or Chromium", skip::CHROME_FIX);
        return None;
    }
    let e = setup().await;
    let _chrome = ChromeGuard(e.tmp.path().join("local-chrome"));
    let ctrl = get_or_create_browser_controller(&e.state, &e.bot.id).await.expect("local Chrome session");
    ctrl.navigate(&serve().await).await.unwrap();
    eval(&ctrl, "document.getElementById('q').focus(); window.got=[]; addEventListener('keydown',e=>got.push([e.key,e.code]),true)").await;
    let (status, v) = act(&e, json!({"action": "key", "key": key, "code": code})).await;
    assert_eq!(status, StatusCode::OK, "{key:?} {code}: {v}");
    let url = url_after(&ctrl, Duration::from_millis(1500)).await;
    let page = if url.ends_with("/form") { eval(&ctrl, "[got, q.value]").await } else { Value::Null };
    Some((v, page, url))
}

#[tokio::test]
async fn a_bots_letter_stays_that_letter_beside_another_code() {
    let Some((v, page, url)) = press_with_code("a", "Enter").await else { return };
    assert_eq!(v["result"], "pressed a", "{v}");
    assert!(url.ends_with("/form"), "{url}");
    assert_eq!(page, json!([[["a", "KeyA"]], "a"]));
}

#[tokio::test]
async fn a_bots_letter_stays_that_letter_beside_a_keypad_code() {
    let Some((v, page, url)) = press_with_code("a", "NumpadEnter").await else { return };
    assert_eq!(v["result"], "pressed a", "{v}");
    assert!(url.ends_with("/form"), "{url}");
    assert_eq!(page, json!([[["a", "KeyA"]], "a"]));
}

#[tokio::test]
async fn a_bots_unknown_key_name_is_refused_beside_a_known_code() {
    let Some((v, page, url)) = press_with_code("\r", "KeyA").await else { return };
    assert!(v.get("result").is_none(), "{v}");
    assert!(v["error"].as_str().unwrap_or_default().contains("To enter text, type it."), "{v}");
    assert!(url.ends_with("/form"), "{url}");
    assert_eq!(page, json!([[], ""]));
}

/// The named keys that move in a field, by name alone.
#[tokio::test]
async fn a_bots_arrow_keys_reach_the_page_and_move_in_the_field() {
    if computer::local_chrome_path().is_none() {
        skip::skip_or_fail("Chrome or Chromium", skip::CHROME_FIX);
        return;
    }
    let e = setup().await;
    let _chrome = ChromeGuard(e.tmp.path().join("local-chrome"));
    let ctrl = get_or_create_browser_controller(&e.state, &e.bot.id).await.expect("local Chrome session");
    ctrl.navigate(&serve().await).await.unwrap();
    eval(&ctrl, "document.getElementById('q').focus(); window.got=[]; addEventListener('keydown',e=>got.push(e.key+' '+e.code),true)").await;
    for key in ["a", "b", "ArrowLeft", "c", "ArrowRight", "d", "ArrowUp", "ArrowDown"] {
        press(&e, key).await;
    }
    assert_eq!(
        eval(&ctrl, "got.join()").await,
        "a KeyA,b KeyB,ArrowLeft ArrowLeft,c KeyC,ArrowRight ArrowRight,d KeyD,ArrowUp ArrowUp,ArrowDown ArrowDown"
    );
    // Where the cursor ends up isn't checked on a Mac: not tried there
    if !cfg!(target_os = "macos") {
        assert_eq!(eval(&ctrl, "q.value").await, "acbd");
    }
}

/// What a page says about an Enter there: whether it only looks something up, and the names of the
/// submit buttons it may press.
#[tokio::test]
async fn the_page_says_what_enter_does_where_the_focus_is() {
    if computer::local_chrome_path().is_none() {
        skip::skip_or_fail("Chrome or Chromium", skip::CHROME_FIX);
        return;
    }
    let e = setup().await;
    let _chrome = ChromeGuard(e.tmp.path().join("local-chrome"));
    let ctrl = get_or_create_browser_controller(&e.state, &e.bot.id).await.expect("local Chrome session");
    ctrl.navigate(&serve().await).await.unwrap();
    for (html, looks_up, presses) in [
        // where a message is written
        ("<textarea id=x placeholder='Message #search'></textarea>", false, json!([])),
        ("<div id=x contenteditable>hi</div>", false, json!([])),
        ("<form><input id=x aria-label=Subject><button type=button>Attach</button><button>Send</button></form>", false, json!(["Send"])),
        ("<form><input id=x><button><svg></svg></button></form>", false, json!([""])),
        ("<form><input id=x type=password><input name=elements><input type=submit value='Sign in'></form>", false, json!(["Sign in"])),
        // where something is looked up
        ("<input id=x type=search>", true, json!([])),
        ("<div role=search><input id=x></div>", true, json!([])),
        ("<input id=x name=q>", true, json!([])),
        ("<input id=x placeholder='Filter by name'>", true, json!([])),
        ("<label for=x>Find a place</label><input id=x>", true, json!([])),
        ("<form method=get><input id=x><button>Go</button></form>", true, json!(["Go"])),
        ("<input id=x aria-expanded=true aria-activedescendant=o><div id=o>Berlin</div>", true, json!([])),
        ("<input id=x aria-expanded=false aria-activedescendant=o><div id=o>Berlin</div>", false, json!([])),
        // where nobody can look
        ("<iframe id=x sandbox srcdoc='<input>'></iframe>", false, json!([""])),
    ] {
        eval(&ctrl, &format!("document.body.innerHTML = {}; document.getElementById('x').focus()", json!(html))).await;
        let page = ctrl.payment_signals(None).await.unwrap();
        let on = &page["target"];
        assert_eq!((&on["enter_looks_up"], &on["enter_presses"]), (&json!(looks_up), &presses), "{html}: {page}");
    }
}

/// Chrome takes a lone line break typed into a one-line field for Enter; one in or after other text
/// sends nothing, and in a bigger box it starts a new line.
#[tokio::test]
async fn only_a_lone_line_break_typed_into_a_one_line_field_submits() {
    if computer::local_chrome_path().is_none() {
        skip::skip_or_fail("Chrome or Chromium", skip::CHROME_FIX);
        return;
    }
    let e = setup().await;
    let _chrome = ChromeGuard(e.tmp.path().join("local-chrome"));
    let ctrl = get_or_create_browser_controller(&e.state, &e.bot.id).await.expect("local Chrome session");
    ctrl.navigate(&serve().await).await.unwrap();
    for (field, text, submits) in [
        ("<input id=x>", "\n", true),
        ("<input id=x>", "hello\n", false),
        ("<input id=x>", "one\ntwo", false),
        ("<textarea id=x></textarea>", "\n", false),
    ] {
        let html = format!("<form onsubmit='window.sent=true;return false'>{field}<button>Send</button></form>");
        eval(&ctrl, &format!("window.sent=false; document.body.innerHTML = {}; document.getElementById('x').focus()", json!(html))).await;
        let (status, v) = act(&e, json!({"action": "type", "text": text})).await;
        assert_eq!(status, StatusCode::OK, "{v}");
        assert_eq!(eval(&ctrl, "sent").await, json!(submits), "{text:?} in {field}: {v}");
    }
}

/// Before a step kwnt reads the control it hits by what it shows and by its name for screen
/// readers; the bot's list keeps saying what it shows.
#[tokio::test]
async fn a_control_is_read_by_what_it_shows_and_by_its_name_for_screen_readers() {
    if computer::local_chrome_path().is_none() {
        skip::skip_or_fail("Chrome or Chromium", skip::CHROME_FIX);
        return;
    }
    let e = setup().await;
    let _chrome = ChromeGuard(e.tmp.path().join("local-chrome"));
    let ctrl = get_or_create_browser_controller(&e.state, &e.bot.id).await.expect("local Chrome session");
    ctrl.navigate(&serve().await).await.unwrap();
    for (named, sends) in [("Submit order", true), ("Go to start", false)] {
        let html = format!("<button aria-label='{named}'>Go</button>");
        eval(&ctrl, &format!("document.body.innerHTML = {}", json!(html))).await;
        let list = ctrl.list_clickables(10).await;
        assert!(list.len() == 1 && list[0].contains("\"Go\"") && !list[0].contains(named), "{list:?}");
        let by_number = ctrl.ref_label(1).await.unwrap().unwrap();
        assert_eq!(says_it_sends(&by_number), sends, "{by_number}");
        for on in [ClickTarget::Ref(1), ClickTarget::Text("go".into())] {
            let page = ctrl.payment_signals(Some(&on)).await.unwrap();
            let target = &page["target"];
            assert_eq!((&target["label"], &target["also_reads"]), (&json!("Go"), &json!(["Go", named])), "{on:?}: {page}");
        }
    }
    let nothing = ctrl.payment_signals(Some(&ClickTarget::Text("newsletter".into()))).await.unwrap();
    assert_eq!(nothing["target"], Value::Null, "{nothing}");
}
