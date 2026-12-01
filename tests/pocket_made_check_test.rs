//! pa12 K3 (autonomy/pocket-apps/pa12/K3/brief.md, rigel-cases.md section 10): the browser half of
//! `pocket_make check` (src/pocket/made/check.rs). One passing app through both surfaces plus the
//! nosy-guest routes, one failing app for the render-time secret scan (SE1), and the CK3 memory
//! ceiling and CK5/DS8 single-check-at-a-time limit. CK1/CK2/CK6 are proven as pure unit tests next
//! to the code (check.rs's own `#[cfg(test)] mod tests`); K2 (tests/pocket_made_lint_test.rs) owns
//! the lint, so this file only reuses its M1 fixture shape, not its rules.

#[path = "support/skip.rs"]
mod skip;

use kwnt::{
    broker::PermissionBroker,
    config::Config,
    db::Database,
    pocket::{self, create, listener, made::check, made::versions::{self, Draft, Screen}, CreateRequest},
    router::LayaRouter,
    server::{
        auth::{ApiToken, Require},
        AppState,
    },
    tools::ToolRunner,
};
use serde_json::{json, Value};
use std::sync::Arc;
use tempfile::{tempdir, TempDir};

const TOKEN: &str = "test-api-token-0123456789";

struct T {
    state: AppState,
    _tmp: TempDir,
}

/// `pocket_apps=on`, `pocket_make=on`, and the guest port really listening (`listener::reconcile`
/// binds a real `TcpListener` and spawns `axum::serve` on it, same as production), since the
/// browser this check launches has to reach it over real HTTP.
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
    T { state, _tmp: tmp }
}

/// A made pocket's (code, host key).
async fn made(t: &T, spec: Value) -> (String, String) {
    let (snap, host_key) = create(&t.state, CreateRequest { kit: "made".into(), spec, owner_kwant_id: None, opens_at: None, closes_at: None, origin: None })
        .await
        .unwrap();
    (snap.row.code.clone(), host_key)
}

async fn draft(t: &T, code: &str, spec: Value, phone: Screen, screen: Screen) -> i64 {
    versions::draft(&t.state, code, Draft { spec, phone: Some(phone), screen: Some(screen), made_by: Some("k_maker".into()) }).await.unwrap()
}

fn chrome_or_skip() -> Option<std::path::PathBuf> {
    let found = kwnt::sandbox::computer::local_chrome_path();
    if found.is_none() {
        skip::skip_or_fail("Chrome or Chromium", skip::CHROME_FIX);
    }
    found
}

// -------------------------------------------------------------------------------------------
// A clean app: the M1 worked example (spec.rs's own fixture, the same shape
// tests/pocket_made_lint_test.rs's GOOD_* fixtures are written for), reused as-is.
// -------------------------------------------------------------------------------------------

fn good_spec() -> Value {
    json!({
        "format": "made/1",
        "title": "Book swap",
        "retention": "after_end",
        "collections": {
            "shelf": { "read": "everyone", "write": "guest_many", "max_per_guest": 5,
                       "fields": { "title": {"type":"text","max":80}, "genre": {"type":"choice","of":["novel","poetry"]} } },
            "picks": { "read": "mine", "write": "guest_one", "fields": { "pick": {"type":"row","of":"shelf"} } }
        },
        "words": { "join": "Join the swap" },
        "secrets": { "answers": [] },
        "actions": {}, "steps": [], "screens": {}
    })
}

const GOOD_PHONE_HTML: &str = r#"
<section class="mb" aria-labelledby="ah">
  <h3 id="ah">Add a book</h3>
  <label class="mfield"><span class="lbl">Title</span><input id="title" class="input" maxlength="80" autocomplete="off"></label>
  <button id="add" class="gbtn" type="button">Put it on the shelf</button>
</section>
<section class="mb" aria-labelledby="sh">
  <div id="shelf"></div>
</section>
"#;

const GOOD_PHONE_JS: &str = r#"
(function () {
  kwant.onState(function (s) {
    var shelf = s.view.collections.shelf;
    var el = document.getElementById('shelf');
    el.replaceChildren();
    (shelf.rows || []).forEach(function (b) {
      var d = document.createElement('div');
      d.textContent = b.values.title;
      el.appendChild(d);
    });
  });
  document.getElementById('add').addEventListener('click', function () {
    var title = document.getElementById('title').value.trim();
    if (!title) return;
    kwant.act('put', { collection: 'shelf', values: { title: title } });
    document.getElementById('title').value = '';
  });
})();
"#;

const GOOD_SCREEN_HTML: &str = r#"<div id="shelf"></div>"#;

const GOOD_SCREEN_JS: &str = r#"
(function () {
  kwant.onState(function (s) {
    var shelf = s.view.collections.shelf;
    var el = document.getElementById('shelf');
    el.replaceChildren();
    (shelf.rows || []).forEach(function (b) {
      var d = document.createElement('div');
      d.textContent = b.values.title;
      el.appendChild(d);
    });
  });
})();
"#;

fn phone_screen() -> Screen {
    Screen { html: GOOD_PHONE_HTML.to_string(), css: String::new(), js: GOOD_PHONE_JS.to_string() }
}

fn screen_screen() -> Screen {
    Screen { html: GOOD_SCREEN_HTML.to_string(), css: String::new(), js: GOOD_SCREEN_JS.to_string() }
}

#[tokio::test]
async fn a_clean_app_passes_both_surfaces_and_the_nosy_guest_checks() {
    let Some(_chrome) = chrome_or_skip() else { return };
    let t = setup().await;
    let (code, _host_key) = made(&t, good_spec()).await;
    let v = draft(&t, &code, good_spec(), phone_screen(), screen_screen()).await;

    let done = check::run(&t.state, &code, v).await.unwrap_or_else(|e| panic!("expected the check to pass: {e}"));
    assert!(done.iter().any(|d| d.contains("30 API pretend players joined")), "{done:?}");
    assert!(done.iter().any(|d| d.contains("nosy guest")), "{done:?}");
    assert!(done.iter().any(|d| d.contains("browser players joined")), "{done:?}");
    assert!(done.iter().any(|d| d.contains("host's big screen loaded")), "{done:?}");
}

// -------------------------------------------------------------------------------------------
// SE1: a secret the bot could only know from chat, echoed onto a guest's own screen before
// reveal — the render-time scan must catch it, and it must come from inside the app's own
// sandboxed frame, not only the page that hosts it (that's why the fix in this same PR adds
// `app_frame_text` alongside `extract_content`).
// -------------------------------------------------------------------------------------------

fn leaky_spec(secret: &str) -> Value {
    json!({
        "format": "made/1",
        "title": "Leaky",
        "retention": "after_end",
        "collections": {},
        "secrets": { "word": secret },
        "actions": {}, "steps": [], "screens": {}
    })
}

fn leaky_phone_screen(secret: &str) -> Screen {
    Screen { html: format!("<p id=\"x\">{secret}</p>"), css: String::new(), js: String::new() }
}

#[tokio::test]
async fn a_secret_shown_on_the_guest_screen_before_reveal_fails_the_check() {
    let Some(_chrome) = chrome_or_skip() else { return };
    let t = setup().await;
    let secret = "lighthouse9";
    let spec = leaky_spec(secret);
    let (code, _host_key) = made(&t, spec.clone()).await;
    let v = draft(&t, &code, spec, leaky_phone_screen(secret), leaky_phone_screen("nothing here")).await;

    let err = check::run(&t.state, &code, v).await.expect_err("a leaked secret must fail the check");
    assert!(err.contains("secret"), "{err}");
}

// -------------------------------------------------------------------------------------------
// CK3: the memory ceiling is enforced by the kernel, not just carried around as a number. The
// test-seams wrapper launches and immediately closes a throwaway Chromium, so this never touches
// a pocket, a version or the guest port.
// -------------------------------------------------------------------------------------------

#[tokio::test]
async fn ck3_a_tiny_memory_ceiling_keeps_chrome_from_ever_starting() {
    let Some(chrome) = chrome_or_skip() else { return };

    let tiny = 8 * 1024 * 1024; // 8 MB: not enough for Chrome to open its DevTools port
    let err = check::try_launch_chrome_for_tests(&chrome, tiny).await.expect_err("a tiny ceiling must keep it from starting");
    assert!(!err.is_empty());

    let normal = 512 * 1024 * 1024;
    check::try_launch_chrome_for_tests(&chrome, normal).await.expect("the usual ceiling must still let it start");
}

// -------------------------------------------------------------------------------------------
// CK5/DS8: at most one browser check runs at a time per box. The queue itself is a module-level
// `Semaphore::const_new(1)` (`SLOT` in check.rs); proving its capacity is 1 here is a cheap,
// reliable regression guard that needs no Chrome launch at all (a dynamic two-checks-race proof
// would cost 8 extra Chrome launches on a box already short on memory and disk — see K3/impl.md).
// -------------------------------------------------------------------------------------------

#[test]
fn ck5_ds8_at_most_one_browser_check_runs_at_a_time() {
    assert_eq!(check::slot_capacity_for_tests(), 1);
}
