//! Form controls a page gave no name, through a real Chrome: a tag box, a dropdown made of plain
//! boxes, a text editor and comboboxes are all listed by the label next to them and work by ref,
//! and a payment is never judged less strictly for a name read from the page. Skipped when no
//! Chrome is installed.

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
    sandbox::computer,
    server::{continuity::browser_act_payment, create_router, routes::get_or_create_browser_controller, AppState},
    tools::ToolRunner,
};
use serde_json::{json, Value};
use tempfile::{tempdir, TempDir};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tower::ServiceExt;

/// No field here has a `name`, an `id` it is named by, a placeholder or an `aria-label` (but the
/// helpers that must stay out of the list).
const FORM_PAGE: &str = r#"<!doctype html><meta charset="utf-8"><title>New entry</title>
<style>
  body { font: 14px sans-serif; margin: 16px; }
  .row { margin: 0 0 14px; }
  .tags, .drop, #editor { border: 1px solid gray; width: 320px; }
  .tags input { border: 0; width: 140px; height: 24px; }
  .drop { height: 36px; cursor: pointer; }
  .opt { cursor: pointer; width: 320px; height: 28px; }
  #editor { min-height: 80px; }
  [role=combobox] { border: 1px solid gray; width: 320px; height: 28px; }
</style>
<div><input></div>
<form>
  <div class="row"><label>Tags</label><div class="tags" id="tags"><input class="tag"></div></div>
  <div class="row"><label>Category</label><div class="drop" id="drop"><div id="picked"></div></div><div id="options" hidden></div></div>
  <div class="row"><label>Description</label><div><button type="button">Bold</button></div>
    <div id="editor" contenteditable="true"><p><span contenteditable="true"><br></span></p></div></div>
  <div class="row"><span id="lang">Language</span><div role="combobox" aria-labelledby="lang" tabindex="0">English</div></div>
  <div class="row"><label for="season">Season</label><div id="season" role="combobox" aria-haspopup="listbox" tabindex="0"></div></div>
  <input type="hidden" value="h">
  <input aria-label="One pixel helper" style="width:1px;height:1px;border:0;padding:0">
  <div aria-hidden="true"><input aria-hidden="true"></div>
</form>
<script>
  const tag = document.querySelector('.tag');
  tag.addEventListener('keydown', function (e) {
    if (e.key !== 'Enter') return;
    e.preventDefault();
    if (!tag.value) return;
    const chip = document.createElement('span');
    chip.className = 'chip';
    chip.textContent = tag.value;
    const remove = document.createElement('button');
    remove.type = 'button';
    remove.setAttribute('aria-label', 'Remove ' + tag.value);
    remove.textContent = 'x';
    chip.appendChild(remove);
    document.getElementById('tags').insertBefore(chip, tag);
    tag.value = '';
  });
  const drop = document.getElementById('drop'), options = document.getElementById('options');
  drop.addEventListener('click', function () {
    options.hidden = false;
    options.textContent = '';
    ['Technology', 'Culture'].forEach(function (name) {
      const o = document.createElement('div');
      o.className = 'opt';
      o.textContent = name;
      o.addEventListener('click', function () { document.getElementById('picked').textContent = name; options.hidden = true; });
      options.appendChild(o);
    });
  });
</script>"#;

/// A card form: a box and a field named only by the words next to them, and a real Back button.
const PAY_PAGE: &str = r#"<!doctype html><meta charset="utf-8"><title>Order</title>
<style>.drop { width: 300px; height: 36px; border: 1px solid gray; cursor: pointer; }</style>
<form>
  <div><label>Card number</label><input autocomplete="cc-number" name="cardnumber"></div>
  <div><label>Back</label><div class="drop"></div></div>
  <div><label>Note</label><input></div>
  <button type="button">Back</button>
</form>"#;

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
                let page = if request.starts_with("GET /card") { PAY_PAGE } else { FORM_PAGE };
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

async fn setup() -> Env {
    let tmp = tempdir().unwrap();
    let config = Config { port: 0, data_dir: tmp.path().to_path_buf(), db_path: tmp.path().join("test.db"), ..Config::default() };
    std::fs::create_dir_all(tmp.path().join("workspace")).unwrap();
    let db = Database::open(&config.db_path).await.unwrap();
    db.set_setting(computer::SETTING_KEY, "local").await.unwrap();
    let tool_runner = ToolRunner::new(tmp.path().join("workspace"));
    let state = AppState::new(config.clone(), db.clone(), tool_runner, PermissionBroker::new(), LayaRouter::new(config.laya_url));
    let mut bot = Kwant::new("Kay", "", "", "", "", "", "", "");
    bot.space_id = SpaceId::DEFAULT.into();
    db.create_kwant(&bot).await.unwrap();
    Env { app: create_router(state.clone()), state, bot, tmp }
}

/// Opens `url` in the bot's browser.
async fn open(e: &Env, url: &str) -> kwnt::sandbox::BrowserController {
    let ctrl = get_or_create_browser_controller(&e.state, &e.bot.id).await.unwrap();
    ctrl.navigate(url).await.unwrap();
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    ctrl
}

async fn pay(e: &Env, args: Value) -> Option<String> {
    browser_act_payment(&e.state, &e.bot.id, &args).await
}

async fn post_act(app: &Router, bot: &str, body: Value) -> Value {
    let req = Request::builder()
        .method("POST")
        .uri(format!("/api/sandbox/{bot}/act"))
        .header("content-type", "application/json")
        .body(Body::from(body.to_string()))
        .unwrap();
    let resp = app.clone().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK, "{body}");
    let bytes = to_bytes(resp.into_body(), usize::MAX).await.unwrap();
    serde_json::from_slice(&bytes).unwrap()
}

async fn get_page(app: &Router, bot: &str) -> Value {
    let req = Request::builder().uri(format!("/api/sandbox/{bot}/page")).body(Body::empty()).unwrap();
    let resp = app.clone().oneshot(req).await.unwrap();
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

async fn value(ctrl: &kwnt::sandbox::BrowserController, js: &str) -> String {
    let res = ctrl.send_cdp_command("Runtime.evaluate", json!({"expression": js, "returnByValue": true})).await.unwrap();
    res["result"]["value"].as_str().unwrap_or_default().to_string()
}

#[tokio::test]
async fn a_field_without_a_name_is_listed_by_the_words_next_to_it_and_works() {
    if computer::local_chrome_path().is_none() {
        skip::skip_or_fail("Chrome or Chromium", skip::CHROME_FIX);
        return;
    }
    let e = setup().await;
    let _chrome = ChromeGuard(e.tmp.path().join("local-chrome"));
    let base = serve().await;
    let ctrl = open(&e, &format!("{base}/form")).await;

    let page = get_page(&e.app, &e.bot.id).await;
    let lines: Vec<&str> = page["clickable"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
    let list = lines.join("\n");
    for line in [
        r#"field "Tags""#,
        r#"combobox "Category""#,
        r#"field "Description""#,
        r#"combobox "Language""#,
        r#"combobox "Season""#,
        r#"field "field without a name""#,
    ] {
        assert_eq!(lines.iter().filter(|l| l.contains(line)).count(), 1, "{line} once in:\n{list}");
    }
    assert!(!list.contains("One pixel helper"), "{list}");
    // The bare input, the tag box and the editor: no hidden input, helper or inner part of the editor
    assert_eq!(lines.iter().filter(|l| l.contains(" field \"")).count(), 3, "{list}");

    // Two tags, each typed by ref and added with Enter
    let mut page = page.clone();
    for tag in ["rust", "web"] {
        let field = ref_of(&page, r#"field "Tags""#);
        page = post_act(&e.app, &e.bot.id, json!({"action": "type", "ref": field, "text": tag})).await;
        assert!(page["result"].as_str().unwrap().contains("Tags"), "{page}");
        page = post_act(&e.app, &e.bot.id, json!({"action": "key", "key": "Enter"})).await;
    }
    let chips = value(&ctrl, "Array.from(document.querySelectorAll('.chip'), c => c.firstChild.textContent).join()").await;
    assert_eq!(chips, "rust,web");

    // The dropdown opens by ref and an option is picked from the new list
    let page = post_act(&e.app, &e.bot.id, json!({"action": "click", "ref": ref_of(&page, r#"combobox "Category""#)})).await;
    let page = post_act(&e.app, &e.bot.id, json!({"action": "click", "ref": ref_of(&page, r#""Culture""#)})).await;
    assert_eq!(value(&ctrl, "document.getElementById('picked').textContent").await, "Culture", "{page}");

    // Two lines into the editor
    let editor = ref_of(&page, r#"field "Description""#);
    let page = post_act(&e.app, &e.bot.id, json!({"action": "type", "ref": editor, "text": "First line\nSecond line"})).await;
    let written = value(&ctrl, "document.getElementById('editor').innerText.split('\\n').filter(Boolean).join('|')").await;
    assert_eq!(written, "First line|Second line", "{page}");
    // What was written doesn't rename the editor
    ref_of(&page, r#"field "Description""#);
}

#[tokio::test]
async fn a_name_read_from_the_page_only_adds_reasons_to_ask() {
    if computer::local_chrome_path().is_none() {
        skip::skip_or_fail("Chrome or Chromium", skip::CHROME_FIX);
        return;
    }
    let e = setup().await;
    let _chrome = ChromeGuard(e.tmp.path().join("local-chrome"));
    let base = serve().await;
    open(&e, &format!("{base}/card")).await;
    let page = get_page(&e.app, &e.bot.id).await;

    // A real "Back" button on a card form doesn't ask, and "Back" by label still means what it did
    assert_eq!(pay(&e, json!({"action": "click_text", "text": "Back"})).await, None);
    assert_eq!(pay(&e, json!({"action": "click", "ref": ref_of(&page, r#"button "Back""#)})).await, None);
    // A box that only sits under the word "Back" asks: by ref, and when `type` clicks it first
    let boxed = ref_of(&page, r#"combobox "Back""#);
    assert!(pay(&e, json!({"action": "click", "ref": boxed})).await.is_some());
    assert!(pay(&e, json!({"action": "type", "ref": boxed, "text": "x"})).await.is_some());
    // Typing into a field named the same way is typing, as into any field
    let note = ref_of(&page, r#"field "Note""#);
    assert_eq!(pay(&e, json!({"action": "type", "ref": note, "text": "thanks"})).await, None);
}
