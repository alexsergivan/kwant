//! pa12 K3 (autonomy/pocket-apps/pa12/K3/brief.md, rigel-cases.md section 10): the browser half of
//! `pocket_make check` (src/pocket/made/check.rs). One passing app through both surfaces plus the
//! nosy-guest routes; one failing app per rule the browser enforces (SE1 secret on screen, a
//! security-policy break, the frame navigating itself or the page, an alert() loop, `while(1){}`,
//! a password field); the CK3 memory ceiling; the CK5 single-check limit; and DS8 (a check a
//! restart cut off ends `failed`). CK1/CK2/CK6 are also unit-tested next to the code (check.rs's
//! own `#[cfg(test)] mod tests`). In CI (KWNT_TEST_REQUIRE=1) a missing Chrome fails these tests;
//! it never skips them.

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
use std::time::Duration;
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
    assert!(done.iter().any(|d| d.contains("guest's own key was refused")), "{done:?}");
    assert!(done.iter().any(|d| d.contains("played one round")), "{done:?}");
    assert!(done.iter().any(|d| d.contains("browser players joined")), "{done:?}");
    assert!(done.iter().any(|d| d.contains("host's big screen loaded")), "{done:?}");
}

// -------------------------------------------------------------------------------------------
// One failing app per rule. Each is the clean app's spec with one phone screen that breaks one
// rule; the check must fail, and fail for that rule (each rule has its own sentence).
// -------------------------------------------------------------------------------------------

/// A phone screen with one button and `js` (the button keeps the clean path's "no button" rule
/// out of the way, so the failure is the one the test means).
fn phone_with(html_extra: &str, js: &str) -> Screen {
    Screen { html: format!("<p>Hello</p>{html_extra}<button id=\"go\" type=\"button\">Go</button>"), css: String::new(), js: js.to_string() }
}

async fn check_fails(spec: Value, phone: Screen, wall: Option<Duration>) -> String {
    let t = setup().await;
    let (code, _host_key) = made(&t, spec.clone()).await;
    let v = draft(&t, &code, spec, phone, screen_screen()).await;
    let out = match wall {
        Some(w) => check::run_with_wall_clock_for_tests(&t.state, &code, v, w).await,
        None => check::run(&t.state, &code, v).await,
    };
    out.expect_err("this app must fail the check")
}

// SE1: a secret the bot could only know from chat, echoed onto a guest's own screen before the
// reveal. It's inside the app's own sandboxed (out-of-process) frame, so this also proves the
// frame is read through its own session.
fn leaky_spec(secret: &str) -> Value {
    json!({
        "format": "made/1",
        "title": "Leaky",
        "retention": "after_end",
        // A spec needs 1 to 12 collections (Rework 2: with none, create refused it before the check ran).
        "collections": {
            "notes": { "read": "everyone", "write": "guest_many", "max_per_guest": 5, "fields": { "text": {"type":"text","max":80} } }
        },
        "secrets": { "word": [secret] },
        "actions": {}, "steps": [], "screens": {}
    })
}

#[tokio::test]
async fn se1_a_secret_shown_on_the_guest_screen_before_reveal_fails_the_check() {
    let Some(_chrome) = chrome_or_skip() else { return };
    let secret = "lighthouse9";
    let err = check_fails(leaky_spec(secret), phone_with(&format!("<p id=\"x\">{secret}</p>"), ""), None).await;
    assert!(err.contains("showed a secret on its own screen"), "{err}");
    assert!(!err.contains(secret), "the report must not repeat the secret: {err}");
}

// pa12 R2 should-fix #3 (SE3): a 2-character secret shown as a whole word fails it too.
#[tokio::test]
async fn se3_a_two_character_secret_shown_on_the_guest_screen_fails_the_check() {
    let Some(_chrome) = chrome_or_skip() else { return };
    let err = check_fails(leaky_spec("42"), phone_with("<p id=\"x\">42</p>", ""), None).await;
    assert!(err.contains("showed a secret on its own screen before the reveal"), "{err}");
}

#[tokio::test]
async fn a_security_policy_break_fails_the_check() {
    let Some(_chrome) = chrome_or_skip() else { return };
    // connect-src 'none': the fetch never leaves the browser, the policy break is what's caught
    let js = "fetch('http://127.0.0.3:9/x').catch(function () {});";
    let err = check_fails(good_spec(), phone_with("", js), None).await;
    assert!(err.contains("broke the app's security policy"), "{err}");
}

#[tokio::test]
async fn the_frame_navigating_itself_fails_the_check() {
    let Some(_chrome) = chrome_or_skip() else { return };
    let js = "setTimeout(function () { location.href = '/elsewhere'; }, 300);";
    let err = check_fails(good_spec(), phone_with("", js), None).await;
    assert!(err.contains("tried to send its frame or the page somewhere else"), "{err}");
}

#[tokio::test]
async fn the_frame_navigating_the_page_fails_the_check() {
    let Some(_chrome) = chrome_or_skip() else { return };
    let js = "setTimeout(function () { try { top.location.href = '/elsewhere'; } catch (e) {} }, 300);";
    let err = check_fails(good_spec(), phone_with("", js), None).await;
    assert!(err.contains("tried to send its frame or the page somewhere else"), "{err}");
}

#[tokio::test]
async fn an_alert_loop_fails_the_check() {
    let Some(_chrome) = chrome_or_skip() else { return };
    let js = "setInterval(function () { alert(1); }, 50);";
    let err = check_fails(good_spec(), phone_with("", js), None).await;
    assert!(err.contains("alert, confirm, prompt or print"), "{err}");
}

#[tokio::test]
async fn an_app_that_never_yields_is_stopped_by_the_wall_clock() {
    let Some(_chrome) = chrome_or_skip() else { return };
    let err = check_fails(good_spec(), phone_with("", "while (1) {}"), Some(Duration::from_secs(15))).await;
    assert!(err.contains("took longer than 15s"), "{err}");
}

#[tokio::test]
async fn a_password_field_fails_the_check() {
    let Some(_chrome) = chrome_or_skip() else { return };
    let html = "<label>Code <input id=\"code\" type=\"password\"></label>";
    let err = check_fails(good_spec(), phone_with(html, ""), None).await;
    assert!(err.contains("asks for a password or a payment card"), "{err}");
}

#[tokio::test]
async fn a_card_number_field_fails_the_check() {
    let Some(_chrome) = chrome_or_skip() else { return };
    let html = "<label>Card <input id=\"n\" autocomplete=\"cc-number\"></label>";
    let err = check_fails(good_spec(), phone_with(html, ""), None).await;
    assert!(err.contains("asks for a password or a payment card"), "{err}");
}

// -------------------------------------------------------------------------------------------
// CK3: the memory ceiling (RLIMIT_DATA, per process) is enforced by the kernel, not just carried
// around as a number: under 128 MB Chromium dies before it opens its DevTools port (checked on
// Chromium 154 and on Google Chrome on ubuntu-latest), under the real ceiling (1 GiB since Rework 2;
// 512 MB made Google Chrome abort on CI) it starts. Launches and closes a throwaway Chromium only.
// -------------------------------------------------------------------------------------------

#[tokio::test]
async fn ck3_a_small_memory_ceiling_keeps_chrome_from_ever_starting() {
    let Some(chrome) = chrome_or_skip() else { return };

    let small = 128 * 1024 * 1024;
    let err = check::try_launch_chrome_for_tests(&chrome, small).await.expect_err("a 128 MB ceiling must keep it from starting");
    assert!(err.contains("DevTools port"), "{err}");

    let normal = check::memory_ceiling_for_tests();
    assert!(normal > small);
    check::try_launch_chrome_for_tests(&chrome, normal).await.expect("the usual ceiling must still let it start");
}

// -------------------------------------------------------------------------------------------
// CK5: at most one browser check runs at a time per box. The queue is built from one constant
// (SLOT_PERMITS in check.rs); this proves the constant is 1 and the queue never holds more. Other
// tests in this binary may hold the one permit while this runs, so "now" is at most 1.
// -------------------------------------------------------------------------------------------

#[test]
fn ck5_at_most_one_browser_check_runs_at_a_time() {
    let (available_now, permits) = check::slot_capacity_for_tests();
    assert_eq!(permits, 1);
    assert!(available_now <= permits, "{available_now}");
}

// -------------------------------------------------------------------------------------------
// DS8: a version still `checking` when kwant starts was cut off by a restart; it ends `failed`
// with a sentence that says what to do, and versions in any other state are left alone.
// -------------------------------------------------------------------------------------------

#[tokio::test]
async fn ds8_a_check_cut_off_by_a_restart_ends_failed() {
    let t = setup().await;
    let (code, _host_key) = made(&t, good_spec()).await;
    let cut_off = draft(&t, &code, good_spec(), phone_screen(), screen_screen()).await;
    versions::set_check(&t.state, &code, cut_off, versions::CHECKING, None).await.unwrap();
    let passed = draft(&t, &code, good_spec(), phone_screen(), screen_screen()).await;
    versions::set_check(&t.state, &code, passed, versions::PASSED, Some("ok")).await.unwrap();
    let still_draft = draft(&t, &code, good_spec(), phone_screen(), screen_screen()).await;

    assert_eq!(versions::fail_interrupted(&t.state).await, 1);

    let row = t.state.db.pocket_app_version(&code, cut_off).await.unwrap().unwrap();
    assert_eq!(row.state, versions::FAILED);
    assert_eq!(row.report.as_deref(), Some(versions::INTERRUPTED));
    assert_eq!(
        versions::INTERRUPTED,
        "The check stopped before it finished (kwant restarted). Draft it again and check it."
    );
    assert_eq!(t.state.db.pocket_app_version(&code, passed).await.unwrap().unwrap().state, versions::PASSED);
    assert_eq!(t.state.db.pocket_app_version(&code, still_draft).await.unwrap().unwrap().state, versions::DRAFT);

    // A second start finds nothing left to do.
    assert_eq!(versions::fail_interrupted(&t.state).await, 0);
}
