//! What changed after each action in kwnt's own browser, and the loop stop, through a real
//! Chrome: each `/act` says what is new or gone (or that it went to another page), waits a moment
//! for a slow change, and stops a bot whose last 3 actions changed nothing or who asks a 3rd time
//! in a row for the same action that changed nothing. Opening an address starts over. Skipped when no Chrome is
//! installed.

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
    mcp::payment_floor::{page_reason, PageSignals},
    router::LayaRouter,
    sandbox::{computer, progress, quick_answers_at, BrowserError, ClickTarget},
    server::{create_router, routes::get_or_create_browser_controller, AppState},
    tools::ToolRunner,
};
use serde_json::{json, Value};
use tempfile::{tempdir, TempDir};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tower::ServiceExt;

const COUNTER_PAGE: &str = "<!doctype html><title>counter</title><p id=n>Count 0</p>\
<button onclick=\"var n=document.getElementById('n');n.textContent='Count '+(Number(n.textContent.slice(6))+1)\">Add</button>\
<button>Nothing</button><button>Also nothing</button>\
<button onclick=\"setTimeout(function(){document.getElementById('s').textContent='Slow done'},500)\">Slow</button><p id=s></p>\
<input name=q placeholder=Search><a href='/other'>Other page</a>";
const OTHER_PAGE: &str = "<!doctype html><title>other</title><p>Elsewhere</p>";

/// A small HTTP server for the pages above on 127.0.0.1, so the test needs no network.
/// A page with a few words, a form and its script. `/read/img/{name}` and the like give it one such
/// element of that name, `/read/field/{name}` gives its form a hidden field of that name, and
/// `/read/around/{name}` is a page with `/read/img/{name}` in a frame. On `/read/keeps/{name}` the
/// page's own function of that name does nothing, on `/read/later/{name}` it acts later, and on
/// `/read/throws/{name}` it throws.
fn read_page(path: &str) -> Option<String> {
    let (kind, name) = path.strip_prefix("/read/")?.split_once('/')?;
    let first = match kind {
        "img" => format!("<img name={name} width=9 height=9>"),
        "form" => format!("<form name={name}></form>"),
        "iframe" => format!("<iframe name={name} width=9 height=9></iframe>"),
        "around" => format!("<iframe src='/read/img/{name}'></iframe>"),
        "keeps" => format!("<script>Element.prototype.{name} = function () {{}}</script>"),
        "later" => format!("<script>{{ const was = Element.prototype.{name}; Element.prototype.{name} = function (...a) {{ setTimeout(() => was.apply(this, a)) }} }}</script>"),
        "throws" => format!("<script>Element.prototype.{name} = function () {{ throw 1 }}</script>"),
        _ => String::new(),
    };
    let own = if kind == "field" { name } else { "plain" };
    Some(format!(
        "<!doctype html><title>Garden shop</title>{first}<p>Garden tools for sale</p>\
         <form id=order tabindex=0><input type=hidden name={own} value=x><input name=q value=abc><script>1</script><button>Go</button></form>"
    ))
}

/// Lets a page's script answer `name` of every `o` itself: `f(element, was)`, `was` the real answer.
const ANSWER: &str = "const answer = (o, name, f) => { const d = Object.getOwnPropertyDescriptor(o.prototype, name); \
Object.defineProperty(o.prototype, name, { configurable: true, get() { return f(this, x => d.get.call(x)) } }) };";

/// A page with a few controls whose own script answers what is around, inside or next to them, by
/// name (`/loop/{name}`). `/loop/in/{n}` is a page `n` frames deep, `/loop/deep` a deep one without
/// any such script.
fn loop_page(path: &str) -> Option<String> {
    let name = path.strip_prefix("/loop/")?;
    let roots = "<x-a id=one></x-a><x-a id=two></x-a><input autocomplete=cc-number aria-label=Card>\
        <div id=cookie-banner><button>Reject all</button></div>";
    let inside = "for (const h of [one, two]) { h.attachShadow({ mode: 'open' }).innerHTML = '<x-b></x-b><x-b></x-b><x-b></x-b><input>'; h.root = h.shadowRoot }";
    let two = "<iframe id=one srcdoc='<button>Inside</button><div id=px-captcha style=height:80px>.</div>'></iframe><iframe id=two srcdoc='<p>.</p>'></iframe>";
    let (body, script) = match name {
        "next" => ("<label><!--1-->Size<select></select></label>".into(), "answer(Node, 'nextSibling', (e, was) => e.nodeType === 8 ? e : was(e))".into()),
        "next-two" => (
            "<label><!--1--><!--2-->Size<select></select></label>".into(),
            "answer(Node, 'nextSibling', (e, was) => e.data === '2' ? e.previousSibling : was(e))".into(),
        ),
        "before" => ("<div>Size <select></select></div>".into(), "answer(Node, 'previousSibling', (e, was) => e.nodeType === 3 ? e : was(e))".into()),
        "box" => (
            "<div id=around><div id=box role=combobox style='width:200px;height:30px'></div></div>".into(),
            "const find = Element.prototype.querySelectorAll; let on; Element.prototype.querySelectorAll = function (q) { on ||= this.id === 'box' && q === '*'; return find.call(this, q) }; \
             answer(Node, 'parentElement', (e, was) => on && e.id === 'around' ? e : was(e))".into(),
        ),
        "crowd" => (format!("<div id=around>{}</div>", "<button>One</button>".repeat(3000)), "answer(Node, 'parentElement', (e, was) => e.id === 'around' ? e : was(e))".into()),
        "chain" => (
            "<button id=more>More</button>".into(),
            "Object.defineProperty(more, 'parentElement', { value: {}, writable: true }); Object.getPrototypeOf = o => o".to_string(),
        ),
        "roots" => (format!("{roots}{}", "<p>.</p>".repeat(60)), "answer(Element, 'shadowRoot', () => document)".to_string()),
        "roots-two" => (roots.into(), format!("{inside}; answer(Element, 'shadowRoot', (e, was) => e.localName === 'x-b' ? (e.getRootNode() === one.root ? two : one).root : was(e))")),
        "frames" => (two.into(), "answer(HTMLIFrameElement, 'contentDocument', () => document)".into()),
        "focus-roots" => (
            roots.into(),
            "Object.defineProperty(one, 'shadowRoot', { value: { activeElement: two } }); Object.defineProperty(two, 'shadowRoot', { value: { activeElement: one } }); \
             Object.defineProperty(document, 'activeElement', { value: one })".into(),
        ),
        "focus-frames" => (two.into(), "onload = () => { Object.defineProperty(one.contentDocument, 'activeElement', { value: one }); one.focus() }".into()),
        "parents" => (two.into(), "onload = () => { one.contentWindow.parent = two.contentWindow; two.contentWindow.parent = one.contentWindow }".into()),
        "words" => ("<p>Some words</p>".into(), "const was = TreeWalker.prototype.nextNode; TreeWalker.prototype.nextNode = function () { return this.first ||= was.call(this) }".into()),
        "tile" => (
            "<style>.tile { width: 200px; height: 100px; cursor: pointer } .tile button { opacity: 0 } .tile:hover button { opacity: 1 }</style>\
             <div id=around><div class=tile>Garden<br><button>Remove</button></div></div><input id=field aria-label=Email>".into(),
            String::new(),
        ),
        "deep" => (
            format!("{}<button>Deep</button>{}<x-a id=one></x-a><iframe src='/loop/in/3'></iframe>", "<div>".repeat(400), "</div>".repeat(400)),
            "let at = one; for (let i = 0; i < 30; i++) { at.attachShadow({ mode: 'open' }).innerHTML = i < 29 ? '<x-a></x-a>' : '<button>Shade</button>'; at = at.shadowRoot.firstChild }".into(),
        ),
        "in/0" => ("<form action='/shop/checkout'><input id=field aria-label=Email><button>Next</button></form>".into(), "field.focus()".into()),
        _ => {
            let n: u32 = name.strip_prefix("in/")?.parse().ok()?;
            (format!("<iframe src='/loop/in/{}'></iframe>", n - 1), String::new())
        }
    };
    let go = if name.starts_with("in/") { "" } else { "<button>Go</button>" };
    Some(format!("<!doctype html><title>Garden shop</title>{go}{body}<script>{ANSWER}{script}</script>"))
}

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
                let page = match path.as_str() {
                    "/counter" => COUNTER_PAGE.to_string(),
                    p => read_page(p).or_else(|| loop_page(p)).unwrap_or_else(|| OTHER_PAGE.to_string()),
                };
                let reply = format!(
                    "HTTP/1.1 200 OK\r\ncontent-type: text/html\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{page}",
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

async fn act(e: &Env, body: Value) -> Value {
    let (status, page) = post_act(&e.app, &e.bot.id, body).await;
    assert_eq!(status, StatusCode::OK, "{page}");
    page
}

fn click(label: &str) -> Value {
    json!({"action": "click_text", "text": label})
}

/// What the bot is told of `/read/{page}`: title, text and focus after an action, the text of the
/// page and its frame for citing, its text for reading, and the title kept for the live view.
async fn read(e: &Env, base: &str, page: &str) -> Value {
    let ctrl = open(e, &format!("{base}/read/{page}")).await;
    let focus = "HTMLElement.prototype.focus.call(Document.prototype.getElementById.call(document, 'order'))";
    ctrl.send_cdp_command("Runtime.evaluate", json!({"expression": focus})).await.unwrap();
    let after = ctrl.snapshot().await.map(|s| json!([s.title, s.text, s.focus]));
    let cited: Option<Vec<String>> = ctrl.frame_texts().await.map(|frames| {
        // an empty frame of the page has no address, so it isn't listed
        frames.into_iter().map(|f| f.text).collect()
    });
    let title = ctrl.sync_location().await.map(|(_, title)| title);
    *ctrl.current_title.lock().await = None;
    ctrl.refresh_location().await.unwrap();
    let kept = ctrl.current_title.lock().await.clone();
    json!({"after": after, "cited": cited, "read": ctrl.extract_content().await.unwrap(), "title": title, "kept": kept})
}

fn as_ever() -> Value {
    json!({
        "after": ["Garden shop", "Garden tools for sale\n\nGo", "FORM#order"],
        "cited": ["Garden tools for sale\n\nGo"],
        "read": "Garden tools for saleGo",
        "title": "Garden shop",
        "kept": "Garden shop",
    })
}

/// The pages of `kinds` and `names` that don't read [`as_ever`], and what they read.
async fn read_wrong(kinds: &[&str], names: &[&str]) -> Option<Vec<(String, Value)>> {
    if computer::local_chrome_path().is_none() {
        skip::skip_or_fail("Chrome or Chromium", skip::CHROME_FIX);
        return None;
    }
    let e = setup().await;
    let _chrome = ChromeGuard(e.tmp.path().join("local-chrome"));
    let base = serve().await;
    let mut wrong = Vec::new();
    for kind in kinds {
        for name in names {
            let page = format!("{kind}/{name}");
            let got = read(&e, &base, &page).await;
            if got != as_ever() {
                wrong.push((page, got));
            }
        }
    }
    Some(wrong)
}

#[tokio::test]
async fn an_ordinary_page_reads_as_ever() {
    if let Some(wrong) = read_wrong(&["img", "form", "iframe", "field"], &["plain"]).await {
        assert!(wrong.is_empty(), "{wrong:?}");
    }
}

#[tokio::test]
async fn every_page_gives_its_text() {
    if let Some(wrong) = read_wrong(&["img", "form", "iframe"], &["body"]).await {
        assert!(wrong.is_empty(), "{wrong:?}");
    }
}

#[tokio::test]
async fn every_page_gives_its_title() {
    if let Some(wrong) = read_wrong(&["img", "form", "iframe"], &["title"]).await {
        assert!(wrong.is_empty(), "{wrong:?}");
    }
}

#[tokio::test]
async fn every_page_gives_its_fields_and_focus() {
    if let Some(wrong) = read_wrong(&["img", "form", "iframe"], &["querySelectorAll", "activeElement"]).await {
        assert!(wrong.is_empty(), "{wrong:?}");
    }
}

#[tokio::test]
async fn a_form_on_a_page_reads_as_ever() {
    if let Some(wrong) = read_wrong(&["field"], &["tagName", "id", "removeChild"]).await {
        assert!(wrong.is_empty(), "{wrong:?}");
    }
}

#[tokio::test]
async fn a_page_with_its_own_functions_is_read_and_answers_afterwards() {
    if computer::local_chrome_path().is_none() {
        skip::skip_or_fail("Chrome or Chromium", skip::CHROME_FIX);
        return;
    }
    let e = setup().await;
    let _chrome = ChromeGuard(e.tmp.path().join("local-chrome"));
    let base = serve().await;
    for page in ["keeps/remove", "later/remove", "throws/remove", "keeps/removeChild"] {
        let ctrl = open(&e, &format!("{base}/read/{page}")).await;
        let wait = std::time::Duration::from_secs(10);
        // What the page keeps in place may stay in the text; its words are there either way
        let text = tokio::time::timeout(wait, ctrl.extract_content()).await.expect(page).expect(page);
        assert!(text.starts_with("Garden tools for sale") && text.ends_with("Go"), "{page}: {text}");
        let sum = ctrl.send_cdp_command("Runtime.evaluate", json!({"expression": "1 + 1"}));
        let sum = tokio::time::timeout(wait, sum).await.expect(page).expect(page);
        assert_eq!(sum["result"]["value"], 2, "{page}");
    }
}

/// What `read` answers of `page`. It has 10 seconds, so a page that never lets it end fails here.
async fn in_time<T>(page: &str, read: impl std::future::Future<Output = T>) -> T {
    let answer = tokio::time::timeout(std::time::Duration::from_secs(10), read).await;
    answer.unwrap_or_else(|_| panic!("{page}: no answer in 10 seconds"))
}

/// The page still answers.
async fn answers(page: &str, ctrl: &kwnt::sandbox::BrowserController) {
    let sum = in_time(page, ctrl.send_cdp_command("Runtime.evaluate", json!({"expression": "1 + 1"}))).await.expect(page);
    assert_eq!(sum["result"]["value"], 2, "{page}");
}

/// The page's list of controls, and the number of the one called `name`.
async fn number_of(page: &str, ctrl: &kwnt::sandbox::BrowserController, name: &str) -> (Vec<String>, u32) {
    let list = in_time(page, ctrl.list_clickables(60)).await;
    let at = list.iter().position(|l| l.contains(&format!("\"{name}\""))).unwrap_or_else(|| panic!("{page}: no {name} in {list:?}"));
    (list, at as u32 + 1)
}

fn enter_asks(page: &str, signals: Value) -> Option<String> {
    let signals: PageSignals = serde_json::from_value(signals).expect(page);
    page_reason("key", Some("Enter"), &signals)
}

#[tokio::test]
async fn every_page_lists_its_controls_in_time() {
    if computer::local_chrome_path().is_none() {
        skip::skip_or_fail("Chrome or Chromium", skip::CHROME_FIX);
        return;
    }
    let e = setup().await;
    let _chrome = ChromeGuard(e.tmp.path().join("local-chrome"));
    let base = serve().await;
    for page in ["next", "next-two", "before", "box", "crowd", "chain", "roots", "roots-two", "frames"] {
        let ctrl = open(&e, &format!("{base}/loop/{page}")).await;
        number_of(page, &ctrl, "Go").await;
        answers(page, &ctrl).await;
    }
}

#[tokio::test]
async fn every_page_is_checked_before_enter_in_time() {
    if computer::local_chrome_path().is_none() {
        skip::skip_or_fail("Chrome or Chromium", skip::CHROME_FIX);
        return;
    }
    let e = setup().await;
    let _chrome = ChromeGuard(e.tmp.path().join("local-chrome"));
    let base = serve().await;
    for page in ["roots", "roots-two"] {
        let ctrl = open(&e, &format!("{base}/loop/{page}")).await;
        let signals = in_time(page, ctrl.payment_signals(None)).await.expect(page);
        assert_eq!(signals["card_fields"], 1, "{page}: {signals}");
        answers(page, &ctrl).await;
    }
    // Enter in a card field asks, whatever the page says has the focus
    let card = "(() => { const d = document.querySelector('iframe') ? one.contentDocument : document; const c = d.createElement('input'); \
        c.autocomplete = 'cc-number'; d.body.append(c); c.focus() })()";
    for page in ["focus-roots", "focus-frames"] {
        let ctrl = open(&e, &format!("{base}/loop/{page}")).await;
        ctrl.send_cdp_command("Runtime.evaluate", json!({"expression": card})).await.unwrap();
        let signals = in_time(page, ctrl.payment_signals(None)).await.expect(page);
        assert!(enter_asks(page, signals.clone()).is_some(), "{page}: {signals}");
        answers(page, &ctrl).await;
    }
}

#[tokio::test]
async fn every_numbered_control_is_checked_in_time() {
    if computer::local_chrome_path().is_none() {
        skip::skip_or_fail("Chrome or Chromium", skip::CHROME_FIX);
        return;
    }
    let e = setup().await;
    let _chrome = ChromeGuard(e.tmp.path().join("local-chrome"));
    let base = serve().await;
    // What is around a control, and where its frame is, is what the browser says, not the page
    let ctrl = open(&e, &format!("{base}/loop/tile")).await;
    let (_, remove) = number_of("tile", &ctrl, "Remove").await;
    let around = "answer(Node, 'parentElement', (e, was) => e.id === 'around' ? e : was(e))";
    ctrl.send_cdp_command("Runtime.evaluate", json!({"expression": around})).await.unwrap();
    ctrl.send_cdp_command("Runtime.evaluate", json!({"expression": "onclick = e => { document.title = e.target.innerText }"})).await.unwrap();
    in_time("tile", ctrl.click_ref(remove)).await.unwrap();
    assert_eq!(ctrl.sync_location().await.unwrap().1, "Remove");
    answers("tile", &ctrl).await;

    let ctrl = open(&e, &format!("{base}/loop/parents")).await;
    let (_, inside) = number_of("parents", &ctrl, "Inside").await;
    let pressed = "one.contentWindow.onclick = e => { document.title = e.target.innerText }";
    ctrl.send_cdp_command("Runtime.evaluate", json!({"expression": pressed})).await.unwrap();
    in_time("parents", ctrl.click_ref(inside)).await.unwrap();
    assert_eq!(ctrl.sync_location().await.unwrap().1, "Inside");
    answers("parents", &ctrl).await;
}

#[tokio::test]
async fn replacing_text_finds_the_focus_in_time() {
    if computer::local_chrome_path().is_none() {
        skip::skip_or_fail("Chrome or Chromium", skip::CHROME_FIX);
        return;
    }
    let e = setup().await;
    let _chrome = ChromeGuard(e.tmp.path().join("local-chrome"));
    let base = serve().await;
    let up = "answer(Node, 'parentNode', (e, was) => e.id === 'field' ? e : was(e))";
    let host = "answer(Node, 'parentNode', (e, was) => e.id === 'field' ? null : was(e)); field.host = field";
    for around in [up, host] {
        let ctrl = open(&e, &format!("{base}/loop/tile")).await;
        let (_, go) = number_of("tile", &ctrl, "Go").await;
        ctrl.send_cdp_command("Runtime.evaluate", json!({"expression": format!("field.value = 'kept'; field.focus(); {around}")})).await.unwrap();
        let why = in_time(around, ctrl.replace_text(Some(go), "new")).await.unwrap_err().to_string();
        assert!(why.contains("left the focus somewhere else"), "{why}");
        let value = in_time(around, ctrl.send_cdp_command("Runtime.evaluate", json!({"expression": "field.value"}))).await.unwrap();
        assert_eq!(value["result"]["value"], "kept", "{around}");
    }
}

#[tokio::test]
async fn every_page_is_checked_for_a_banner_or_a_check_in_time() {
    if computer::local_chrome_path().is_none() {
        skip::skip_or_fail("Chrome or Chromium", skip::CHROME_FIX);
        return;
    }
    let e = setup().await;
    let _chrome = ChromeGuard(e.tmp.path().join("local-chrome"));
    let base = serve().await;
    for page in ["roots", "words", "parents"] {
        let ctrl = open(&e, &format!("{base}/loop/{page}")).await;
        let hit = in_time(page, ctrl.probe_captcha()).await.expect(page);
        // One whose place can't be told is there, and nobody is pointed at it
        assert_eq!(hit.map(|h| h.offscreen), (page == "parents").then_some(true), "{page}");
        answers(page, &ctrl).await;
    }
    let ctrl = open(&e, &format!("{base}/loop/roots")).await;
    assert_eq!(in_time("roots", ctrl.reject_consent()).await.as_deref(), Some("Reject all"));
    answers("roots", &ctrl).await;
}

/// From now on some of what the page answers itself never ends, while `stuck` is set.
const STUCK: &str = "for (const [o, name] of [[Document, 'querySelectorAll'], [Element, 'querySelectorAll'], [Element, 'getBoundingClientRect'], [HTMLElement, 'innerText'], \
[Document, 'title'], [Document, 'readyState'], [Document, 'activeElement'], [Node, 'isConnected']]) { const d = Object.getOwnPropertyDescriptor(o.prototype, name); \
const own = function () { while (window.stuck); return (d.get || d.value).apply(this, arguments) }; \
Object.defineProperty(o.prototype, name, d.get ? { configurable: true, get: own } : { configurable: true, value: own }) }";

/// Runs `script` in the page.
async fn run(ctrl: &kwnt::sandbox::BrowserController, script: &str) {
    ctrl.send_cdp_command("Runtime.evaluate", json!({"expression": script})).await.expect(script);
}

/// Commands to this test's Chrome wait 3 seconds for their answer from here on.
fn answers_in_3_seconds(e: &Env) {
    let port = std::fs::read_to_string(e.tmp.path().join("local-chrome/DevToolsActivePort")).unwrap();
    let endpoint = format!("http://127.0.0.1:{}", port.lines().next().unwrap());
    quick_answers_at(&endpoint, std::time::Duration::from_secs(3));
}

/// Waits until the page has done what it was at.
async fn is_done(ctrl: &kwnt::sandbox::BrowserController) -> bool {
    for _ in 0..10 {
        let title = ctrl.send_cdp_command("Runtime.evaluate", json!({"expression": "document.title"})).await;
        if title.is_ok_and(|t| t["result"]["value"] == "done") {
            return true;
        }
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    }
    false
}

#[tokio::test]
async fn a_page_answers_after_each_read_that_took_too_long() {
    if computer::local_chrome_path().is_none() {
        skip::skip_or_fail("Chrome or Chromium", skip::CHROME_FIX);
        return;
    }
    let e = setup().await;
    let _chrome = ChromeGuard(e.tmp.path().join("local-chrome"));
    let ctrl = open(&e, &format!("{}/loop/tile", serve().await)).await;
    answers_in_3_seconds(&e);
    run(&ctrl, STUCK).await;
    // The controls are read in a world of kwnt's own, so what the page answers itself holds up nothing there
    run(&ctrl, "window.stuck = true").await;
    let (_, go) = number_of("tile", &ctrl, "Go").await;
    in_time("payment", ctrl.payment_signals(Some(&ClickTarget::Ref(go)))).await.unwrap();
    for read in ["text", "after", "frames", "address", "loaded", "check", "sign-in", "banner"] {
        run(&ctrl, "window.stuck = true").await;
        let unread = in_time(read, async {
            match read {
                "text" => matches!(ctrl.extract_content().await, Err(BrowserError::Timeout)),
                "after" => ctrl.snapshot().await.is_none(),
                "frames" => ctrl.frame_texts().await.is_none(),
                "address" => ctrl.sync_location().await.is_none(),
                "loaded" => !ctrl.has_loaded().await,
                "check" => matches!(ctrl.probe_captcha().await, Err(BrowserError::Timeout)),
                "sign-in" => matches!(ctrl.probe_sign_in().await, Err(BrowserError::Timeout)),
                _ => ctrl.reject_consent().await.is_none(),
            }
        })
        .await;
        assert!(unread, "{read}");
        answers(read, &ctrl).await;
    }
    // Then it reads as ever
    run(&ctrl, "window.stuck = false").await;
    number_of("tile", &ctrl, "Go").await;
}

#[tokio::test]
async fn a_page_answers_after_a_step_that_took_too_long() {
    if computer::local_chrome_path().is_none() {
        skip::skip_or_fail("Chrome or Chromium", skip::CHROME_FIX);
        return;
    }
    let e = setup().await;
    let _chrome = ChromeGuard(e.tmp.path().join("local-chrome"));
    let ctrl = open(&e, &format!("{}/loop/tile", serve().await)).await;
    let (_, go) = number_of("tile", &ctrl, "Go").await;
    answers_in_3_seconds(&e);
    run(&ctrl, &format!("{STUCK}; document.querySelector('button').onclick = () => window.pressed = true")).await;
    // A step on a control is looked at in a world of kwnt's own, so it takes no longer than ever
    run(&ctrl, "window.stuck = true").await;
    in_time("click", ctrl.click_ref(go)).await.unwrap();
    in_time("hover", ctrl.hover_target(&ClickTarget::Ref(go))).await.unwrap();
    let why = in_time("replace", ctrl.check_replace(go)).await.unwrap_err();
    assert!(!matches!(why, BrowserError::Timeout), "{why}");
    answers("steps", &ctrl).await;
    let pressed = ctrl.send_cdp_command("Runtime.evaluate", json!({"expression": "!!window.pressed"})).await.unwrap();
    assert_eq!(pressed["result"]["value"], true);
}

/// However long a page works on something of its own, a read that comes in meanwhile, a click or a
/// declined banner never cuts it off.
#[tokio::test]
async fn a_page_finishes_its_own_work() {
    if computer::local_chrome_path().is_none() {
        skip::skip_or_fail("Chrome or Chromium", skip::CHROME_FIX);
        return;
    }
    let e = setup().await;
    let _chrome = ChromeGuard(e.tmp.path().join("local-chrome"));
    let ctrl = open(&e, &format!("{}/loop/tile", serve().await)).await;
    let (_, go) = number_of("tile", &ctrl, "Go").await;
    answers_in_3_seconds(&e);
    let work = "window.work = () => { document.title = 'at work'; const from = Date.now(); while (Date.now() - from < 5000); document.title = 'done' }; \
        document.querySelector('button').onclick = work";
    run(&ctrl, work).await;
    run(&ctrl, "setTimeout(work, 100)").await;
    tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    assert!(in_time("read", ctrl.snapshot()).await.is_none(), "the page was at work");
    assert!(is_done(&ctrl).await, "a read");

    run(&ctrl, "document.title = 'next'").await;
    let end = in_time("click", ctrl.click_ref(go)).await;
    assert!(matches!(end, Err(BrowserError::Timeout)), "{end:?}");
    assert!(is_done(&ctrl).await, "a click");

    let banner = "document.title = 'next'; document.body.insertAdjacentHTML('beforeend', '<div id=cookie-banner><button onclick=work()>Reject all</button></div>')";
    run(&ctrl, banner).await;
    assert_eq!(in_time("banner", ctrl.reject_consent()).await, None);
    assert!(is_done(&ctrl).await, "a banner");
}

#[tokio::test]
async fn a_page_that_is_still_busy_takes_no_enter() {
    if computer::local_chrome_path().is_none() {
        skip::skip_or_fail("Chrome or Chromium", skip::CHROME_FIX);
        return;
    }
    let e = setup().await;
    let _chrome = ChromeGuard(e.tmp.path().join("local-chrome"));
    let ctrl = open(&e, &format!("{}/loop/in/0", serve().await)).await;
    answers_in_3_seconds(&e);
    run(&ctrl, "setTimeout(() => { const from = Date.now(); while (Date.now() - from < 60000); }, 100)").await;
    tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    let check = in_time("check", ctrl.payment_signals(None)).await;
    assert!(matches!(check, Err(BrowserError::Timeout)), "{check:?}");
    // The key comes after what a new connection sets up first, which waits up to 10 seconds here
    let enter = tokio::time::timeout(std::time::Duration::from_secs(30), ctrl.interact_key("Enter", None)).await;
    let enter = enter.expect("enter: no answer in 30 seconds");
    assert!(matches!(enter, Err(BrowserError::Timeout)), "{enter:?}");
}

#[tokio::test]
async fn a_deep_page_reads_as_ever() {
    if computer::local_chrome_path().is_none() {
        skip::skip_or_fail("Chrome or Chromium", skip::CHROME_FIX);
        return;
    }
    let e = setup().await;
    let _chrome = ChromeGuard(e.tmp.path().join("local-chrome"));
    let base = serve().await;
    let ctrl = open(&e, &format!("{base}/loop/deep")).await;
    let mut list = Vec::new();
    for _ in 0..40 {
        list = ctrl.list_clickables(60).await;
        if list.iter().any(|l| l.contains("\"Email\"")) {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    for name in ["Go", "Deep", "Shade", "Email", "Next"] {
        assert!(list.iter().any(|l| l.contains(&format!("\"{name}\""))), "no {name} in {list:?}");
    }
    let focus = "let w = window; while (w.frames.length) w = w.frames[0]; w.focus(); w.document.getElementById('field').focus()";
    ctrl.send_cdp_command("Runtime.evaluate", json!({"expression": focus})).await.unwrap();
    let signals = ctrl.payment_signals(None).await.unwrap();
    let why = enter_asks("deep", signals.clone()).unwrap_or_else(|| panic!("{signals}"));
    assert!(why.contains("sends to a checkout"), "{why}");
}

#[tokio::test]
async fn a_frame_on_a_page_gives_its_text() {
    if computer::local_chrome_path().is_none() {
        skip::skip_or_fail("Chrome or Chromium", skip::CHROME_FIX);
        return;
    }
    let e = setup().await;
    let _chrome = ChromeGuard(e.tmp.path().join("local-chrome"));
    let base = serve().await;
    let ctrl = open(&e, &format!("{base}/read/around/body")).await;
    let words = "Garden tools for sale\n\nGo";
    let mut texts = Vec::new();
    for _ in 0..40 {
        texts = ctrl.frame_texts().await.unwrap_or_default().into_iter().map(|f| f.text).collect();
        if texts == [words, words] {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    assert_eq!(texts, [words, words]);
}

#[tokio::test]
async fn every_page_says_when_it_has_loaded() {
    if computer::local_chrome_path().is_none() {
        skip::skip_or_fail("Chrome or Chromium", skip::CHROME_FIX);
        return;
    }
    let e = setup().await;
    let _chrome = ChromeGuard(e.tmp.path().join("local-chrome"));
    let base = serve().await;
    for page in ["img/plain", "img/readyState", "form/readyState", "iframe/readyState"] {
        let ctrl = open(&e, &format!("{base}/read/{page}")).await;
        let mut loaded = false;
        for _ in 0..40 {
            loaded = ctrl.has_loaded().await;
            if loaded {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        assert!(loaded, "{page}");
    }
}

#[tokio::test]
async fn each_action_says_what_changed_and_a_loop_is_stopped() {
    if computer::local_chrome_path().is_none() {
        skip::skip_or_fail("Chrome or Chromium", skip::CHROME_FIX);
        return;
    }
    let e = setup().await;
    let _chrome = ChromeGuard(e.tmp.path().join("local-chrome"));
    let base = serve().await;
    open(&e, &format!("{base}/counter")).await;

    // New and gone lines
    let page = act(&e, click("Add")).await;
    assert_eq!(page["changed"], "New: \"Count 1\". Gone: \"Count 0\".", "{page}");
    assert!(page["error"].is_null());
    // A change that lands after the click returns still shows
    let page = act(&e, click("Slow")).await;
    assert_eq!(page["changed"], "New: \"Slow done\".", "{page}");
    // Typing changes no text, but it is a change
    let search = page["clickable"].as_array().unwrap().iter().filter_map(Value::as_str).find(|l| l.contains("Search")).unwrap();
    let search = search.trim_start_matches('*');
    let search: u32 = search[1..search.find(']').unwrap()].parse().unwrap();
    let page = act(&e, json!({"action": "type", "ref": search, "text": "boots"})).await;
    assert!(page["changed"].as_str().unwrap().starts_with("No new text"), "{page}");

    // Three actions in a row that change nothing: the third says stop
    let page = act(&e, click("Nothing")).await;
    assert_eq!(page["changed"], "Nothing on the page changed.");
    assert!(page["error"].is_null(), "{page}");
    act(&e, click("Also nothing")).await;
    let page = act(&e, json!({"action": "scroll", "delta_y": 600})).await;
    assert_eq!(page["error"], progress::STALL_STOP, "{page}");
    assert_eq!(page["stalled"], true);

    // The same click that changes the page every time runs every time (Rigel's counter page)
    for n in 2..=6 {
        let page = act(&e, click("Add")).await;
        assert!(page["error"].is_null(), "click {n}: {page}");
        assert_eq!(page["changed"], format!("New: \"Count {n}\". Gone: \"Count {}\".", n - 1), "{page}");
    }
    // The same click that changed nothing twice is refused a third time before it runs, until
    // something else
    act(&e, click("Nothing")).await;
    act(&e, click("Nothing")).await;
    let page = act(&e, click("Nothing")).await;
    assert_eq!(page["error"], progress::REPEAT_STOP, "{page}");
    let page = act(&e, click("Nothing")).await;
    assert_eq!(page["error"], progress::REPEAT_STOP, "still refused");
    act(&e, json!({"action": "key", "key": "Tab"})).await;
    let page = act(&e, click("Nothing")).await;
    assert_eq!(page["error"], progress::REPEAT_STOP, "a key doesn't count as something else");
    let page = act(&e, click("Add")).await;
    assert!(page["error"].is_null() && page["text"].as_str().unwrap().contains("Count 7"), "{page}");
    let page = act(&e, click("Nothing")).await;
    assert!(page["error"].is_null(), "after something else it may again: {page}");

    // Another page
    let page = act(&e, click("Other page")).await;
    assert_eq!(page["changed"], format!("Went to {base}/other (\"other\")."), "{page}");

    // Opening an address starts over
    open(&e, &format!("{base}/counter")).await;
    act(&e, click("Nothing")).await;
    act(&e, click("Nothing")).await;
    open(&e, &format!("{base}/counter")).await;
    let page = act(&e, click("Nothing")).await;
    assert!(page["error"].is_null(), "{page}");
}

/// A real demo shop: logging in says where it went, adding to the cart says what changed.
/// Needs the network.
#[tokio::test]
#[ignore]
async fn saucedemo_says_what_changed() {
    if computer::local_chrome_path().is_none() {
        skip::skip_or_fail("Chrome or Chromium", skip::CHROME_FIX);
        return;
    }
    let e = setup().await;
    let _chrome = ChromeGuard(e.tmp.path().join("local-chrome"));
    open(&e, "https://www.saucedemo.com/").await;
    act(&e, json!({"action": "click_text", "text": "Username"})).await;
    act(&e, json!({"action": "type", "text": "standard_user"})).await;
    act(&e, json!({"action": "click_text", "text": "Password"})).await;
    act(&e, json!({"action": "type", "text": "secret_sauce"})).await;
    let page = act(&e, click("Login")).await;
    assert_eq!(page["changed"], "Went to https://www.saucedemo.com/inventory.html (\"Swag Labs\").", "{page}");
    let page = act(&e, click("Add to cart")).await;
    let changed = page["changed"].as_str().unwrap();
    assert!(changed.contains("New: \"Remove\"") || changed.contains("\"1\""), "{changed}");
    eprintln!("{changed}");
}
