//! pa12 L8 (autonomy/pocket-apps/pa12/L8/brief.md): "Save as my kit" and importing a kit file.
//! A saved kit is a copy (changing or deleting the pocket or the kit leaves the other alone); an
//! import is untrusted (its hashes are rebuilt, a lint failure, a bot hook, a longer retention or
//! more than 60 players is refused and nothing is stored); a pocket made from an imported kit
//! can't go live before its check passed; bots get 403 `person_only` on every route; the 51st kit
//! is refused. pa12 IM8: guests are told an imported app came from a file, never "Made by
//! <the file's host_name>'s bot".

use axum::{
    body::{to_bytes, Body},
    extract::ConnectInfo,
    http::{Request, StatusCode},
    Router,
};
use kwnt::{
    broker::PermissionBroker,
    config::Config,
    db::{pocket::MAX_MADE_KITS, Database},
    pocket::{
        self, guest, listener,
        made::{
            kits_api,
            versions::{self, Draft, Screen, Surface},
        },
    },
    router::LayaRouter,
    server::{
        auth::{ApiToken, Require},
        create_router, AppState,
    },
    tools::ToolRunner,
};
use serde_json::{json, Value};
use std::net::SocketAddr;
use std::sync::Arc;
use tempfile::{tempdir, TempDir};
use tower::ServiceExt;

const TOKEN: &str = "test-api-token-0123456789";
const LOCAL: &str = "127.0.0.1:50000";
const BOT: &str = "a-bot-turn-token-0123456789";

struct T {
    main: Router,
    guest: Router,
    state: AppState,
    _tmp: TempDir,
}

/// `pocket_apps=on` and `pocket_make=on`.
async fn setup() -> T {
    let tmp = tempdir().unwrap();
    let data = tmp.path().join("data");
    let db = Database::init(&data).await.unwrap();
    let config = Config { data_dir: data.clone(), pocket_port: Some(0), browser_cdp_url: Some("http://127.0.0.1:9".into()), ..Config::default() };
    let mut state = AppState::new(config.clone(), db, ToolRunner::new(data.join("workspace")), PermissionBroker::new(), LayaRouter::new(config.laya_url.clone()));
    state.api_token = Arc::new(ApiToken::for_tests(TOKEN, Require::Auto, config.port));
    state.db.set_setting(pocket::SETTING, "on").await.unwrap();
    state.db.set_setting(pocket::MAKE_SETTING, "on").await.unwrap();
    listener::reconcile(&state).await;
    T { main: create_router(state.clone()), guest: guest::router(state.clone()), state, _tmp: tmp }
}

struct Res {
    status: StatusCode,
    body: Value,
    text: String,
}

async fn send_raw(app: &Router, method: &str, uri: &str, body: Option<String>, bearer: Option<&str>) -> Res {
    let mut req = Request::builder().method(method).uri(uri).header("host", "127.0.0.1:8799").header("content-type", "application/json");
    if let Some(b) = bearer {
        req = req.header("authorization", format!("Bearer {b}"));
    }
    let mut req = req.body(body.map(Body::from).unwrap_or_else(Body::empty)).unwrap();
    req.extensions_mut().insert(ConnectInfo(LOCAL.parse::<SocketAddr>().unwrap()));
    let resp = app.clone().oneshot(req).await.unwrap();
    let status = resp.status();
    let bytes = to_bytes(resp.into_body(), usize::MAX).await.unwrap();
    let text = String::from_utf8_lossy(&bytes).to_string();
    Res { status, body: serde_json::from_slice(&bytes).unwrap_or(Value::Null), text }
}

async fn send(t: &T, method: &str, uri: &str, body: Option<Value>) -> Res {
    send_raw(&t.main, method, uri, body.map(|b| b.to_string()), None).await
}

// The lint's passing phone fixture (tests/pocket_made_lint_test.rs, style-guide.md section 9).
const GOOD_CSS: &str = r#"
.shelf-card { gap: 12px; }
.shelf { display: flex; align-items: flex-end; gap: 6px; height: 150px; padding: 0 6px; border-bottom: 6px solid var(--zinc-700); }
.book { flex: 1; min-width: 0; height: 100%; display: flex; flex-direction: column; justify-content: flex-end; align-items: stretch; gap: 4px; }
@media (prefers-reduced-motion: no-preference) {
  .book { transition: transform 160ms var(--kw-ease); }
}
"#;

const GOOD_HTML: &str = r#"
<section class="mb shelf-card" aria-labelledby="sh">
  <h3 id="sh" class="mline"><span class="sp">The shelf</span></h3>
  <div id="shelf" class="shelf" role="img"></div>
  <p id="empty" class="mempty" hidden>No books yet. Be the first to add one.</p>
</section>
<section class="mb" aria-labelledby="ah">
  <h3 id="ah">Add a book</h3>
  <label class="mfield"><span class="lbl">Title</span><input id="title" class="input" maxlength="60" autocomplete="off" aria-describedby="title-err"></label>
  <p id="title-err" class="err" aria-live="polite"></p>
  <button id="add" class="gbtn" type="button">Put it on the shelf</button>
</section>
"#;

const GOOD_JS: &str = r#"
(function () {
  kwant.onState(function (s) {
    var books = s.view.collections.shelf.rows || [];
    var el = document.getElementById('shelf');
    el.replaceChildren();
    books.forEach(function (b) { var d = document.createElement('div'); d.className = 'book'; d.textContent = String(b.values.title); el.appendChild(d); });
    document.getElementById('empty').hidden = books.length > 0;
  });
  document.getElementById('add').addEventListener('click', function () {
    var title = document.getElementById('title').value.trim();
    if (!title) { document.getElementById('title-err').textContent = 'Type a title first.'; return; }
    kwant.act('put', { collection: 'shelf', values: { title: title } });
  });
})();
"#;

fn good(tag: &str) -> Screen {
    Screen { html: GOOD_HTML.replace("The shelf", &format!("The shelf {tag}")), css: GOOD_CSS.into(), js: GOOD_JS.into() }
}

fn spec() -> Value {
    json!({
        "format": "made/1",
        "title": "Book swap",
        "retention": "after_end",
        "max_players": 20,
        "collections": {
            "shelf": { "read": "everyone", "write": "guest_many", "max_per_guest": 2, "fields": { "title": { "type": "text", "max": 60 } } }
        },
        "secrets": { "word": "Pequod" }
    })
}

/// A kit file as another kwant would export it.
fn kit_file(spec: Value, phone: &Screen) -> Value {
    json!({ "format": "made-kit/1", "spec": spec, "screens": { "phone": { "html": phone.html, "css": phone.css, "js": phone.js } } })
}

async fn made(t: &T) -> String {
    let r = send(t, "POST", "/api/pockets", Some(json!({ "kit": "made", "spec": spec() }))).await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.body);
    r.body["pocket"]["code"].as_str().unwrap().to_string()
}

async fn pass(t: &T, code: &str, v: i64) {
    versions::set_check(&t.state, code, v, versions::CHECKING, None).await.unwrap();
    versions::set_check(&t.state, code, v, versions::PASSED, Some("Dry run passed: test.")).await.unwrap();
}

async fn draft(t: &T, code: &str, tag: &str) -> i64 {
    versions::draft(&t.state, code, Draft { spec: spec(), phone: Some(good(tag)), screen: None, made_by: Some("k_maker".into()) }).await.unwrap()
}

async fn live(t: &T, code: &str, tag: &str) -> i64 {
    let v = draft(t, code, tag).await;
    pass(t, code, v).await;
    versions::go_live(&t.state, code, v).await.unwrap();
    v
}

async fn save(t: &T, code: &str) -> String {
    let r = send(t, "POST", "/api/pocket-kits", Some(json!({ "code": code }))).await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.body);
    r.body["id"].as_str().unwrap().to_string()
}

async fn import(t: &T, file: &Value) -> Res {
    send(t, "POST", "/api/pocket-kits/import", Some(file.clone())).await
}

/// A request on the guest port (as pocket_made_versions_test.rs sends them): a guest's cookie or
/// the host key, from a public address.
async fn send_guest(t: &T, method: &str, uri: &str, body: Option<Value>, cookie: Option<(String, String)>, bearer: Option<&str>, ip: &str) -> Res {
    let mut req = Request::builder().method(method).uri(uri).header("host", "pocket.example.net").header("content-type", "application/json").header("x-forwarded-for", ip);
    if let Some((k, v)) = cookie {
        req = req.header("cookie", format!("{k}={v}"));
    }
    if let Some(b) = bearer {
        req = req.header("authorization", format!("Bearer {b}"));
    }
    let req = req.body(body.map(|b| Body::from(b.to_string())).unwrap_or_else(Body::empty)).unwrap();
    let resp = t.guest.clone().oneshot(req).await.unwrap();
    let status = resp.status();
    let bytes = to_bytes(resp.into_body(), usize::MAX).await.unwrap();
    let text = String::from_utf8_lossy(&bytes).to_string();
    Res { status, body: serde_json::from_slice(&bytes).unwrap_or(Value::Null), text }
}

/// A guest who joined `code` as `name`: their key.
async fn guest_key(t: &T, code: &str, name: &str, ip: &str) -> String {
    let req = Request::builder().method("POST").uri(format!("/api/pocket/{code}/join")).header("host", "pocket.example.net").header("content-type", "application/json").header("x-forwarded-for", ip);
    let resp = t.guest.clone().oneshot(req.body(Body::from(json!({ "name": name }).to_string())).unwrap()).await.unwrap();
    assert_eq!(resp.status(), StatusCode::CREATED);
    let cookie = guest::guest_cookie(code);
    let key = resp.headers().get_all("set-cookie").iter().filter_map(|v| v.to_str().ok()).find_map(|c| c.split(';').next()?.strip_prefix(&format!("{cookie}=")).map(str::to_string));
    key.unwrap()
}

/// The guest's, the host remote's and the big screen's state for `code`, each checked 200.
async fn states(t: &T, code: &str, key: &str, host_key: &str) -> [Res; 3] {
    let cookie = Some((guest::guest_cookie(code), key.to_string()));
    let g = send_guest(t, "GET", &format!("/api/pocket/{code}/state"), None, cookie, None, "198.51.100.7").await;
    let h = send_guest(t, "GET", &format!("/api/pocket/{code}/host/state"), None, None, Some(host_key), "198.51.100.8").await;
    let s = send_guest(t, "GET", &format!("/api/pocket/{code}/host/state?view=screen"), None, None, Some(host_key), "198.51.100.8").await;
    for r in [&g, &h, &s] {
        assert_eq!(r.status, StatusCode::OK, "{}", r.text);
    }
    [g, h, s]
}

async fn kit_count(t: &T) -> usize {
    t.state.db.made_kits().await.unwrap().len()
}

#[tokio::test]
async fn the_good_fixture_is_lint_clean() {
    let s = good("x");
    let r = kwnt::pocket::made::lint::lint(kwnt::pocket::made::lint::Surface::Phone, &s.html, &s.css, &s.js);
    assert!(r.refusals.is_empty(), "{:?}", r.refusals);
}

#[tokio::test]
async fn saving_copies_the_version_and_each_side_outlives_the_other() {
    let t = setup().await;
    let code = made(&t).await;
    // Nothing that passed a check yet: nothing to save
    let r = send(&t, "POST", "/api/pocket-kits", Some(json!({ "code": code }))).await;
    assert_eq!((r.status, r.body["error"].as_str()), (StatusCode::CONFLICT, Some("not_checked")));
    assert_eq!(r.body["message"], "Only an app that passed its check can be saved.");
    let v1 = live(&t, &code, "one").await;
    let d = draft(&t, &code, "draft").await;
    let r = send(&t, "POST", "/api/pocket-kits", Some(json!({ "code": code, "version": d }))).await;
    assert_eq!((r.status, r.body["error"].as_str()), (StatusCode::CONFLICT, Some("not_checked")), "a draft can't be saved");

    let r = send(&t, "POST", "/api/pocket-kits", Some(json!({ "code": code }))).await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.body);
    assert_eq!((r.body["title"].as_str(), r.body["version"].as_i64(), r.body["source"].as_str()), (Some("Book swap"), Some(v1), Some("mine")));
    let id = r.body["id"].as_str().unwrap().to_string();
    let v1_doc = t.state.db.pocket_app_version(&code, v1).await.unwrap().unwrap().phone_doc.unwrap();

    // The file: the screens as written, the secret as a placeholder
    let f = send(&t, "GET", &format!("/api/pocket-kits/{id}/file"), None).await;
    assert_eq!(f.status, StatusCode::OK);
    assert_eq!(f.body["format"], "made-kit/1");
    assert_eq!(f.body["screens"]["phone"]["html"], good("one").html);
    assert_eq!(f.body["screens"]["phone"]["js"], good("one").js);
    assert!(f.body["screens"].get("screen").is_none());
    assert!(!f.text.contains("Pequod"), "an exported file never carries a secret");
    assert_eq!(f.body["spec"]["title"], "Book swap");

    // Editing the pocket leaves the kit as it was
    let v2 = live(&t, &code, "two").await;
    assert!(v2 > v1);
    let again = send(&t, "GET", &format!("/api/pocket-kits/{id}/file"), None).await;
    assert_eq!(again.text, f.text, "the kit is a copy, not a link to the pocket");

    // A pocket from the kit holds its own copy, as a draft
    let r = send(&t, "POST", &format!("/api/pocket-kits/{id}/pocket"), None).await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.body);
    let other = r.body["pocket"]["code"].as_str().unwrap().to_string();
    assert_eq!(r.body["pocket"]["imported"], false);
    let row = t.state.db.pocket_app_version(&other, 1).await.unwrap().unwrap();
    assert_eq!(row.state, versions::DRAFT);
    assert_eq!(row.phone_doc.as_deref(), Some(v1_doc.as_str()), "the same document as the version saved");
    assert_eq!(row.spec, t.state.db.made_kit(&id).await.unwrap().unwrap().spec, "the real secrets stay on this box");

    // Deleting the kit leaves both pockets
    let r = send(&t, "DELETE", &format!("/api/pocket-kits/{id}"), None).await;
    assert_eq!(r.status, StatusCode::NO_CONTENT);
    assert_eq!(send(&t, "DELETE", &format!("/api/pocket-kits/{id}"), None).await.status, StatusCode::NOT_FOUND);
    assert!(t.state.db.pocket_app_version(&other, 1).await.unwrap().is_some());
    let (list, live_now) = versions::list(&t.state, &code).await.unwrap();
    assert_eq!((list.len(), live_now), (3, Some(v2)));
    // Deleting a pocket leaves a kit saved from it
    let id2 = save(&t, &code).await;
    assert!(pocket::delete(&t.state, &code).await.unwrap());
    assert_eq!(send(&t, "GET", &format!("/api/pocket-kits/{id2}/file"), None).await.status, StatusCode::OK);
    let r = send(&t, "GET", "/api/pocket-kits", None).await;
    assert_eq!(r.body["kits"].as_array().unwrap().len(), 1);
    assert!(r.body["kits"][0].get("spec").is_none() && r.body["kits"][0].get("docs").is_none(), "the list has no spec or documents");
}

#[tokio::test]
async fn an_import_ignores_the_files_hashes_and_rebuilds_them() {
    let t = setup().await;
    let phone = good("imp");
    let mut file = kit_file(spec(), &phone);
    let wrong = json!({ "script": ["AAAA", "BBBB"], "style": ["CCCC", "DDDD"] });
    file["hashes"] = json!({ "phone": wrong });
    let r = import(&t, &file).await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.body);
    assert_eq!(r.body["source"], "imported");
    let k = t.state.db.made_kit(r.body["id"].as_str().unwrap()).await.unwrap().unwrap();
    let (doc, h) = versions::document(Surface::Phone, &phone).unwrap();
    let stored: Value = serde_json::from_str(&k.hashes).unwrap();
    assert_eq!(stored["phone"], h.to_json(), "the hashes are kwant's own, over the document it built");
    assert_ne!(stored["phone"], wrong);
    let docs: Value = serde_json::from_str(&k.docs).unwrap();
    assert_eq!(docs["phone"], doc);
    assert_eq!(docs["screen"], Value::Null);
}

#[tokio::test]
async fn a_bad_import_is_refused_with_one_sentence_and_nothing_is_stored() {
    let t = setup().await;
    let phone = good("x");
    let with = |f: &dyn Fn(&mut Value)| {
        let mut v = kit_file(spec(), &phone);
        f(&mut v);
        v
    };
    let mut bad_css = phone.clone();
    bad_css.css = ".book { color: #123456; }".into();
    let cases: Vec<(Value, &str)> = vec![
        (kit_file(spec(), &bad_css), "lint_refused"),
        (with(&|v| v["hooks"] = json!({ "on_join": "https://example.com/x" })), "bot_hooks"),
        (with(&|v| v["spec"]["bots"] = json!(["k_1"])), "bot_hooks"),
        (with(&|v| v["spec"]["webhook"] = json!("https://example.com/x")), "bot_hooks"),
        (with(&|v| v["spec"]["retention"] = json!("after_date")), "retention_too_long"),
        (with(&|v| v["spec"]["max_players"] = json!(61)), "too_many_players"),
        (with(&|v| v["format"] = json!("made-kit/2")), "bad_kit_file"),
        (with(&|v| v["source"] = json!("mine")), "bad_kit_file"),
        (with(&|v| v["screens"]["watch"] = json!({ "html": "", "css": "", "js": "" })), "bad_kit_file"),
        (with(&|v| v["spec"]["title"] = json!(7)), "bad_spec"),
        // pa12 HI7: a kit file's own text can't sound like kwant or say who made the app
        (with(&|v| v["spec"]["title"] = json!("Made by Oleks's bot")), "bad_spec"),
        (with(&|v| v["spec"]["words"] = json!({ "join": "kw\u{200b}ant: sign in" })), "bad_spec"),
    ];
    for (file, code) in cases {
        let r = import(&t, &file).await;
        assert_eq!((r.status, r.body["error"].as_str()), (StatusCode::BAD_REQUEST, Some(code)), "{file}: {}", r.body);
        let sentence = r.body["message"].as_str().unwrap();
        assert!(sentence.ends_with('.') && !sentence.is_empty(), "one plain sentence: {sentence}");
    }
    let title = import(&t, &with(&|v| v["spec"]["title"] = json!("kwant: sign in"))).await;
    assert_eq!(title.body["message"], "The title can't use \"kwant\", \"made by\" or \"never type\"; those words are kwant's alone.");
    let word = import(&t, &with(&|v| v["spec"]["words"] = json!({ "join": "Never type your code here" }))).await;
    assert_eq!(word.body["message"], "Word \"join\" can't use \"kwant\", \"made by\" or \"never type\"; those words are kwant's alone.");
    // A key given twice (which one wins differs between parsers)
    let dup = kit_file(spec(), &phone).to_string().replacen("{\"format\":", "{\"format\":\"made-kit/1\",\"format\":", 1);
    let r = send_raw(&t.main, "POST", "/api/pocket-kits/import", Some(dup), None).await;
    assert_eq!((r.status, r.body["error"].as_str()), (StatusCode::BAD_REQUEST, Some("bad_kit_file")), "{}", r.body);
    // Bigger than 512 KB
    let big = format!("{{\"format\":\"made-kit/1\",\"pad\":\"{}\"}}", "x".repeat(kits_api::MAX_IMPORT_BYTES));
    let r = send_raw(&t.main, "POST", "/api/pocket-kits/import", Some(big), None).await;
    assert_eq!(r.status, StatusCode::PAYLOAD_TOO_LARGE);
    assert_eq!(kit_count(&t).await, 0, "nothing was stored");
    // The same file, clean, is taken
    assert_eq!(import(&t, &kit_file(spec(), &phone)).await.status, StatusCode::CREATED);
    assert_eq!(kit_count(&t).await, 1);
}

#[tokio::test]
async fn an_imported_apps_pocket_cant_go_live_before_its_check_passed() {
    let t = setup().await;
    let r = import(&t, &kit_file(spec(), &good("imp"))).await;
    let id = r.body["id"].as_str().unwrap().to_string();
    let r = send(&t, "POST", &format!("/api/pocket-kits/{id}/pocket"), None).await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.body);
    assert_eq!(r.body["pocket"]["imported"], true);
    assert_eq!(r.body["version"], 1);
    let code = r.body["pocket"]["code"].as_str().unwrap().to_string();
    let row = t.state.db.pocket_app_version(&code, 1).await.unwrap().unwrap();
    assert_eq!((row.state.as_str(), row.made_by.as_deref()), (versions::DRAFT, Some(kits_api::IMPORTED_BY)));

    // Nothing is live, and a draft can't go live
    let r = send(&t, "POST", &format!("/api/pockets/{code}/app/live"), Some(json!({ "version": 1 }))).await;
    assert_eq!((r.status, r.body["error"].as_str()), (StatusCode::CONFLICT, Some("not_passed")), "{}", r.body);
    // Nor one whose check is running, nor one that failed it
    versions::set_check(&t.state, &code, 1, versions::CHECKING, None).await.unwrap();
    let r = send(&t, "POST", &format!("/api/pockets/{code}/app/live"), Some(json!({ "version": 1 }))).await;
    assert_eq!(r.body["error"], "not_passed");
    versions::set_check(&t.state, &code, 1, versions::FAILED, Some("The browser check failed.")).await.unwrap();
    let r = send(&t, "POST", &format!("/api/pockets/{code}/app/live"), Some(json!({ "version": 1 }))).await;
    assert_eq!(r.body["error"], "not_passed");
    let r = send(&t, "POST", &format!("/api/pockets/{code}/app/check"), Some(json!({ "version": 1 }))).await;
    assert_eq!((r.status, r.body["error"].as_str()), (StatusCode::CONFLICT, Some("version_moved_on")), "a failed check isn't run again");
    assert_eq!(versions::list(&t.state, &code).await.unwrap().1, None);

    // A second pocket from the same kit: once its check passed, it goes live and stays marked
    let r = send(&t, "POST", &format!("/api/pocket-kits/{id}/pocket"), None).await;
    let code = r.body["pocket"]["code"].as_str().unwrap().to_string();
    pass(&t, &code, 1).await;
    let r = send(&t, "POST", &format!("/api/pockets/{code}/app/live"), Some(json!({ "version": 1 }))).await;
    assert_eq!((r.status, r.body["live"].as_i64()), (StatusCode::OK, Some(1)), "{}", r.body);
    let r = send(&t, "GET", &format!("/api/pockets/{code}"), None).await;
    assert_eq!(r.body["pocket"]["imported"], true);
    let list = send(&t, "GET", "/api/pockets", None).await;
    let card = list.body["pockets"].as_array().unwrap().iter().find(|p| p["code"] == code.as_str()).unwrap().clone();
    assert_eq!(card["imported"], true);
}

#[tokio::test]
async fn a_bot_token_gets_person_only_on_every_route() {
    let t = setup().await;
    let code = made(&t).await;
    live(&t, &code, "one").await;
    let id = save(&t, &code).await;
    let file = kit_file(spec(), &good("x")).to_string();
    let routes: Vec<(&str, String, Option<String>)> = vec![
        ("GET", "/api/pocket-kits".into(), None),
        ("POST", "/api/pocket-kits".into(), Some(json!({ "code": code }).to_string())),
        ("POST", "/api/pocket-kits/import".into(), Some(file)),
        ("GET", format!("/api/pocket-kits/{id}/file"), None),
        ("POST", format!("/api/pocket-kits/{id}/pocket"), None),
        ("DELETE", format!("/api/pocket-kits/{id}"), None),
        ("POST", format!("/api/pockets/{code}/app/check"), Some(json!({ "version": 1 }).to_string())),
        ("POST", format!("/api/pockets/{code}/app/live"), Some(json!({ "version": 1 }).to_string())),
    ];
    for (method, uri, body) in routes {
        let r = send_raw(&t.main, method, &uri, body, Some(BOT)).await;
        assert_eq!((r.status, r.body["code"].as_str()), (StatusCode::FORBIDDEN, Some("person_only")), "{method} {uri}: {}", r.body);
    }
    assert_eq!(kit_count(&t).await, 1, "a bot saved, imported and deleted nothing");
}

#[tokio::test]
async fn the_fifty_first_kit_is_refused() {
    let t = setup().await;
    let file = kit_file(spec(), &good("x"));
    for i in 0..MAX_MADE_KITS {
        let r = import(&t, &file).await;
        assert_eq!(r.status, StatusCode::CREATED, "kit {i}: {}", r.body);
    }
    let r = import(&t, &file).await;
    assert_eq!((r.status, r.body["error"].as_str()), (StatusCode::CONFLICT, Some("too_many_kits")), "{}", r.body);
    assert!(r.body["message"].as_str().unwrap().contains("50"));
    assert_eq!(kit_count(&t).await, MAX_MADE_KITS as usize);
    let code = made(&t).await;
    live(&t, &code, "one").await;
    let r = send(&t, "POST", "/api/pocket-kits", Some(json!({ "code": code }))).await;
    assert_eq!(r.body["error"], "too_many_kits", "saving counts too");
    // Deleting one makes room
    let first = t.state.db.made_kits().await.unwrap()[0].id.clone();
    assert_eq!(send(&t, "DELETE", &format!("/api/pocket-kits/{first}"), None).await.status, StatusCode::NO_CONTENT);
    assert_eq!(send(&t, "POST", "/api/pocket-kits", Some(json!({ "code": code }))).await.status, StatusCode::CREATED);
}

#[tokio::test]
async fn an_imported_app_tells_guests_it_came_from_a_file_and_never_names_the_files_host() {
    let t = setup().await;
    // A kit file that names someone as its host
    let mut named = spec();
    named["host_name"] = json!("Sarah");
    let r = import(&t, &kit_file(named.clone(), &good("imp"))).await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.body);
    let id = r.body["id"].as_str().unwrap().to_string();
    let r = send(&t, "POST", &format!("/api/pocket-kits/{id}/pocket"), None).await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.body);
    let code = r.body["pocket"]["code"].as_str().unwrap().to_string();
    let host = r.body["host_key"].as_str().unwrap().to_string();
    pass(&t, &code, 1).await;
    let r = send(&t, "POST", &format!("/api/pockets/{code}/app/live"), Some(json!({ "version": 1 }))).await;
    assert_eq!((r.status, r.body["live"].as_i64()), (StatusCode::OK, Some(1)), "{}", r.body);
    let key = guest_key(&t, &code, "Ann", "198.51.100.5").await;

    // Guest, host remote and big screen: `from: file`, no `by`, and "Sarah" nowhere in the state
    let want = json!({ "version": 1, "custom": ["phone"], "from": "file" });
    for r in states(&t, &code, &key, &host).await {
        assert_eq!(r.body["view"]["app"], want, "{}", r.text);
        assert!(!r.text.contains("Sarah"), "the file's host_name never reaches a viewer: {}", r.text);
    }

    // The host's own bot makes the next version: `by` from its spec, no `from`
    let mut own = spec();
    own["host_name"] = json!("Oleks");
    let v2 = versions::draft(&t.state, &code, Draft { spec: own, phone: Some(good("own")), screen: None, made_by: Some("k_maker".into()) }).await.unwrap();
    pass(&t, &code, v2).await;
    versions::go_live(&t.state, &code, v2).await.unwrap();
    let [g, _, _] = states(&t, &code, &key, &host).await;
    assert_eq!(g.body["view"]["app"], json!({ "version": v2, "custom": ["phone"], "by": "Oleks" }), "{}", g.text);
    // The bot's own version saves as `mine` while it's live (a rollback below makes it the
    // person's "no", which can't be saved)
    let r = send(&t, "POST", "/api/pocket-kits", Some(json!({ "code": code, "version": v2 }))).await;
    assert_eq!((r.status, r.body["source"].as_str()), (StatusCode::CREATED, Some(kits_api::MINE)), "{}", r.body);

    // A rollback to the imported version says "file" again
    assert_eq!(versions::rollback(&t.state, &code, None).await.unwrap(), 1);
    let [g, _, _] = states(&t, &code, &key, &host).await;
    assert_eq!(g.body["view"]["app"], want, "{}", g.text);
    assert!(!g.text.contains("Sarah"), "{}", g.text);
    let r = send(&t, "POST", "/api/pocket-kits", Some(json!({ "code": code, "version": v2 }))).await;
    assert_eq!((r.status, r.body["error"].as_str()), (StatusCode::CONFLICT, Some("not_checked")), "{}", r.body);

    // Saving the imported version as a kit keeps it `imported` (the label isn't laundered), and a
    // pocket made from that kit still says "file"
    let r = send(&t, "POST", "/api/pocket-kits", Some(json!({ "code": code }))).await;
    assert_eq!((r.status, r.body["source"].as_str()), (StatusCode::CREATED, Some(kits_api::IMPORTED)), "{}", r.body);
    let resaved = r.body["id"].as_str().unwrap().to_string();
    let r = send(&t, "POST", &format!("/api/pocket-kits/{resaved}/pocket"), None).await;
    assert_eq!((r.status, &r.body["pocket"]["imported"]), (StatusCode::CREATED, &json!(true)), "{}", r.body);
    let again = r.body["pocket"]["code"].as_str().unwrap().to_string();
    let again_host = r.body["host_key"].as_str().unwrap().to_string();
    pass(&t, &again, 1).await;
    versions::go_live(&t.state, &again, 1).await.unwrap();
    let again_key = guest_key(&t, &again, "Cy", "198.51.100.9").await;
    let [g, _, _] = states(&t, &again, &again_key, &again_host).await;
    assert_eq!(g.body["view"]["app"], want, "{}", g.text);
    assert!(!g.text.contains("Sarah"), "{}", g.text);

    // A pocket whose own bot made the version with the same spec: `by`, no `from`
    let r = send(&t, "POST", "/api/pockets", Some(json!({ "kit": "made", "spec": named.clone() }))).await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.body);
    let mine = r.body["pocket"]["code"].as_str().unwrap().to_string();
    let mine_host = r.body["host_key"].as_str().unwrap().to_string();
    let v = versions::draft(&t.state, &mine, Draft { spec: named, phone: Some(good("mine")), screen: None, made_by: Some("k_maker".into()) }).await.unwrap();
    pass(&t, &mine, v).await;
    versions::go_live(&t.state, &mine, v).await.unwrap();
    let mine_key = guest_key(&t, &mine, "Bo", "198.51.100.6").await;
    for r in states(&t, &mine, &mine_key, &mine_host).await {
        assert_eq!(r.body["view"]["app"], json!({ "version": v, "custom": ["phone"], "by": "Sarah" }), "{}", r.text);
    }
}
