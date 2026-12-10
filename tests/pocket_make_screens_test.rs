//! pa12 V3 (autonomy/pocket-apps/pa12/V3/brief.md): builder path (c), the bot writes the screens
//! itself (`pocket_make draft {spec, screens_code}`), and edits by chat (a draft with a live app's
//! code goes live by itself once its check passed). The fake model is the test calling the bot's
//! own tools endpoint. The tests that pass or fail a check play the app in a real browser (pa12
//! K3), so they need Chrome or Chromium; in CI (KWNT_TEST_REQUIRE=1) a missing one fails them, it
//! never skips them.

#[path = "support/skip.rs"]
mod skip;
mod quizmaster_support;

use axum::{
    body::{to_bytes, Body},
    http::{Request, StatusCode},
};
use kwnt::pocket::kits::{Viewer, MADE_ID};
use kwnt::pocket::made::versions;
use kwnt::pocket::{guest, JoinRequest, MAKE_SETTING};
use kwnt::server::{pocket_make_tool, quizmaster_tools};
use quizmaster_support::{setup, setup_with_guest_page, tool, turn, Env};
use serde_json::{json, Value};
use tower::ServiceExt;

const MAKE: &str = pocket_make_tool::TOOL;
const SECRET: &str = "lighthouse9";

async fn switches(e: &Env, apps: &str, make: &str) {
    e.state.db.set_setting(quizmaster_tools::SETTING, apps).await.unwrap();
    e.state.db.set_setting(MAKE_SETTING, make).await.unwrap();
}

/// pocket apps and pocket_make on, the guest page open: what a check needs (pa12 K3).
async fn checkable() -> Option<Env> {
    if kwnt::sandbox::computer::local_chrome_path().is_none() {
        skip::skip_or_fail("Chrome or Chromium", skip::CHROME_FIX);
        return None;
    }
    let e = setup_with_guest_page().await;
    switches(&e, "on", "on").await;
    kwnt::pocket::listener::reconcile(&e.state).await;
    Some(e)
}

/// The book shelf as a (c) spec: the data and actions, no blocks (the bot draws the screens).
fn shelf_c() -> Value {
    json!({
        "format": "made/1",
        "title": "Book swap shelf",
        "collections": {"shelf": {"read": "everyone", "write": "guest_many", "max_per_guest": 3,
            "fields": {"title": {"type": "text", "max": 80}}}},
        "actions": {"vote": {"collection": "shelf"}}
    })
}

/// The same shelf with a secret in it (the word the host reveals at the end).
fn shelf_with_secret() -> Value {
    let mut s = shelf_c();
    s["secrets"] = json!({"answers": [SECRET]});
    s
}

/// The same shelf made from kwant's blocks (path (b)), as pocket_make_blocks_test.rs has it.
fn shelf_b() -> Value {
    let mut s = shelf_c();
    s["screens"] = json!({"phone": {"blocks": [
        {"type": "form", "into": "shelf", "fields": [{"name": "title", "type": "text", "label": "Book title"}], "submit": "Add to the shelf"},
        {"type": "board", "from": "shelf", "show": "title", "vote": "shelf", "label": "Vote for the next read"}
    ]}});
    s
}

/// A phone screen that passes K2's lint and K3's browser check; `round` is shown in its heading
/// (the edit test changes it, like "make the timer 20 seconds").
fn phone(round: &str) -> Value {
    json!({
        "html": format!(
            "<section class=\"mb\" aria-labelledby=\"ah\"><h3 id=\"ah\">Add a book, {round} a round</h3><label class=\"mfield\">\
             <span class=\"lbl\">Book title</span><input id=\"title\" class=\"input\" maxlength=\"80\" autocomplete=\"off\"></label>\
             <button id=\"add\" class=\"gbtn\" type=\"button\">Add to the shelf</button></section><section class=\"mb\" \
             aria-labelledby=\"sh\"><h3 id=\"sh\">On the shelf</h3><ul id=\"shelf\"></ul></section>"
        ),
        "css": "",
        "js": "kwant.onState(function (s) { var l = document.getElementById('shelf'); l.replaceChildren(); \
               (s.view.collections.shelf.rows || []).forEach(function (r) { var li = document.createElement('li'); \
               li.className = 'mrow'; li.textContent = r.values.title; l.appendChild(li); }); }); \
               document.getElementById('add').addEventListener('click', function () { var t = document.getElementById('title'); \
               if (!t.value.trim()) return; kwant.act('put', { collection: 'shelf', values: { title: t.value.trim() } }); t.value = ''; });"
    })
}

fn big_screen() -> Value {
    json!({
        "html": "<ul id=\"shelf\"></ul>",
        "js": "kwant.onState(function (s) { var l = document.getElementById('shelf'); l.replaceChildren(); \
               (s.view.collections.shelf.rows || []).forEach(function (r) { var li = document.createElement('li'); \
               li.textContent = r.values.title; l.appendChild(li); }); });"
    })
}

fn draft_c(code: Option<&str>, spec: Value, phone: Value) -> Value {
    let mut a = json!({"action": "draft", "spec": spec, "screens_code": {"phone": phone, "screen": big_screen()}});
    if let Some(c) = code {
        a["code"] = json!(c);
    }
    a
}

/// (code, version) from draft's answer: "Draft saved: version N of the custom app CODE. ..."
fn drafted(text: &str) -> (String, i64) {
    let rest = text.strip_prefix("Draft saved: version ").unwrap_or_else(|| panic!("a draft: {text}"));
    let (v, rest) = rest.split_once(" of the custom app ").unwrap();
    let code = rest.split('.').next().unwrap().to_string();
    (code, v.parse().unwrap())
}

fn args(action: &str, code: &str, version: i64) -> Value {
    json!({"action": action, "code": code, "version": version})
}

async fn made_pockets(e: &Env) -> Vec<String> {
    e.state.db.pocket_list().await.unwrap().into_iter().filter(|p| p.kit == MADE_ID).map(|p| p.code).collect()
}

async fn states(e: &Env, code: &str) -> (Vec<String>, Option<i64>) {
    let (list, live) = versions::list(&e.state, code).await.unwrap();
    (list.into_iter().map(|v| v.state).collect(), live)
}

/// What the guest port serves a frame for `/p/<code>/app/<version>/<surface>`.
async fn doc(e: &Env, code: &str, version: i64, surface: &str) -> (StatusCode, Vec<u8>) {
    let req = Request::builder()
        .method("GET")
        .uri(format!("/p/{code}/app/{version}/{surface}"))
        .header("host", "pocket.example.net")
        .header("sec-fetch-dest", "iframe")
        .header("sec-fetch-site", "same-origin")
        .body(Body::empty())
        .unwrap();
    let resp = guest::router(e.state.clone()).oneshot(req).await.unwrap();
    let status = resp.status();
    (status, to_bytes(resp.into_body(), usize::MAX).await.unwrap().to_vec())
}

fn no_secret(text: &str) {
    assert!(!text.to_lowercase().contains(SECRET), "the answer repeats the secret: {text}");
}

// (1) A (c) app: draft, check, publish; the guest port serves the stored document byte for byte
#[tokio::test]
async fn a_bot_written_app_drafts_checks_publishes_and_guests_get_its_own_document() {
    let Some(e) = checkable().await else { return };
    let token = turn(&e, &e.bot, "t-c").await;

    let (text, err) = tool(&e, &token, MAKE, draft_c(None, shelf_with_secret(), phone("30 seconds"))).await;
    assert!(!err, "{text}");
    let (code, v) = drafted(&text);
    assert_eq!(v, 1);
    assert_eq!(made_pockets(&e).await, std::slice::from_ref(&code));
    // The (c) answer quotes only the spec as the screens see it
    assert!(text.contains("The spec as the screens see it, with each secret as ‹secret N›") && text.contains("‹secret 1›"), "{text}");
    no_secret(&text);
    let row = e.state.db.pocket_app_version(&code, 1).await.unwrap().unwrap();
    let phone_doc = row.phone_doc.clone().expect("the bot's phone document is stored");
    assert!(phone_doc.contains("Add a book, 30 seconds a round") && row.screen_doc.is_some(), "{phone_doc}");

    let (text, err) = tool(&e, &token, MAKE, args("check", &code, 1)).await;
    assert!(!err, "{text}");
    assert!(text.starts_with("Check passed for version 1:"), "{text}");
    assert!(text.contains(&format!("{{\"action\": \"publish\", \"code\": \"{code}\", \"version\": 1}}")), "{text}");

    let (text, err) = tool(&e, &token, MAKE, args("publish", &code, 1)).await;
    assert!(!err && text.starts_with(&format!("Published: \"Book swap shelf\" (custom app {code}, version 1) is live.")), "{text}");
    let (status, body) = doc(&e, &code, 1, "phone").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, phone_doc.as_bytes(), "the guest gets the stored document byte for byte");
    let (status, body) = doc(&e, &code, 1, "screen").await;
    assert_eq!((status, body), (StatusCode::OK, row.screen_doc.unwrap().into_bytes()));
}

// (2)+(4a) A form, a password field and a secret: each refused in one sentence, nothing stored;
// they count together, and the third is the stop with no blocks version to offer
#[tokio::test]
async fn screen_refusals_store_nothing_count_together_and_the_third_says_stop() {
    let e = setup(false).await;
    switches(&e, "on", "on").await;
    let token = turn(&e, &e.bot, "t-refuse").await;

    let mut form = phone("30 seconds");
    form["html"] = json!(format!("<form></form>{}", form["html"].as_str().unwrap()));
    let (text, err) = tool(&e, &token, MAKE, draft_c(None, shelf_with_secret(), form)).await;
    assert!(err && text.starts_with("Nothing was made: On the phone screen: "), "{text}");
    assert!(text.contains("call pocket_make draft again.") && text.contains(" That's try 1 of 3."), "{text}");
    assert!(text.contains("‹secret 1›"), "a (c) refusal carries the redacted spec: {text}");
    no_secret(&text);

    let mut pw = phone("30 seconds");
    pw["html"] = json!(format!("<label class=\"mfield\"><span class=\"lbl\">PIN</span><input type=\"password\"></label>{}", pw["html"].as_str().unwrap()));
    let (text, err) = tool(&e, &token, MAKE, draft_c(None, shelf_with_secret(), pw)).await;
    assert!(err && text.starts_with("Nothing was made: On the phone screen: ") && text.contains("That's try 2 of 3."), "{text}");

    // The secret in a button's text, as the person typed it in the chat
    let mut leak = phone("30 seconds");
    leak["html"] = json!(format!("<p class=\"lead\">Tonight's word: Lighthouse9</p>{}", leak["html"].as_str().unwrap()));
    let (text, err) = tool(&e, &token, MAKE, draft_c(None, shelf_with_secret(), leak)).await;
    assert!(err && text.starts_with("Nothing was made: The phone screen shows a secret before the reveal (secrets.answers[0])"), "{text}");
    assert!(text.contains("‹secret 1›"), "{text}");
    no_secret(&text);
    assert!(text.contains("That's 3 tries in a row that didn't pass, so stop trying."), "{text}");
    assert!(text.contains("with no spec words") && text.contains("so don't offer one"), "{text}");
    assert!(!text.contains("publish"), "nothing to publish: {text}");
    assert!(made_pockets(&e).await.is_empty(), "nothing was stored");

    // The stop is said once: another go starts the count again
    let mut form = phone("30 seconds");
    form["html"] = json!(format!("<form></form>{}", form["html"].as_str().unwrap()));
    let (text, _) = tool(&e, &token, MAKE, draft_c(None, shelf_c(), form)).await;
    assert!(text.contains("That's try 1 of 3."), "{text}");

    // A spec mistake isn't a screen try and has nothing to redact
    let (text, err) = tool(&e, &token, MAKE, draft_c(None, json!({"format": "made/1"}), phone("30 seconds"))).await;
    assert!(err && text.starts_with("Nothing was made: ") && !text.contains("try "), "{text}");
}

// (3) The secret anywhere in the code (css, js, the big screen) is refused and never echoed
#[tokio::test]
async fn a_secret_in_any_part_of_the_code_is_refused_without_repeating_it() {
    let e = setup(false).await;
    switches(&e, "on", "on").await;
    let token = turn(&e, &e.bot, "t-secret").await;
    let mut in_css = phone("30 seconds");
    in_css["css"] = json!("/* lighthouse9 */ .mb { margin: 0; }");
    let mut in_js = phone("30 seconds");
    in_js["js"] = json!(format!("var answer = 'LIGHTHOUSE9'; {}", in_js["js"].as_str().unwrap()));
    for (what, a) in [("css", draft_c(None, shelf_with_secret(), in_css)), ("js", draft_c(None, shelf_with_secret(), in_js))] {
        let (text, err) = tool(&e, &token, MAKE, a).await;
        assert!(err && text.starts_with("Nothing was made: The phone screen shows a secret"), "{what}: {text}");
        no_secret(&text);
    }
    let mut a = draft_c(None, shelf_with_secret(), phone("30 seconds"));
    a["screens_code"]["screen"]["html"] = json!("<p>lighthouse9</p>");
    let (text, err) = tool(&e, &token, MAKE, a).await;
    assert!(err && text.starts_with("Nothing was made: The big screen shows a secret"), "{text}");
    no_secret(&text);
    assert!(made_pockets(&e).await.is_empty());
    // The host's remote is always kwant's own
    let mut a = draft_c(None, shelf_c(), phone("30 seconds"));
    a["screens_code"]["remote"] = json!({"html": "<p>r</p>"});
    let (text, err) = tool(&e, &token, MAKE, a).await;
    assert!(err && text.contains("the host's remote is always kwant's own"), "{text}");
}

// (4b) A blocks version passed its check; three (c) tries fail (lint, a secret, a failed check):
// the stop answer offers the blocks version
#[tokio::test]
async fn after_three_failed_tries_the_blocks_version_that_passed_is_offered() {
    let Some(e) = checkable().await else { return };
    let token = turn(&e, &e.bot, "t-offer").await;
    let (text, err) = tool(&e, &token, MAKE, json!({"action": "draft", "spec": shelf_b()})).await;
    assert!(!err, "{text}");
    let (code, v1) = drafted(&text);
    assert!(!text.contains("‹secret"), "a (b) answer is as before: {text}");
    let (text, err) = tool(&e, &token, MAKE, args("check", &code, v1)).await;
    assert!(!err && text.starts_with("Check passed for version 1:"), "{text}");

    let mut form = phone("30 seconds");
    form["html"] = json!(format!("<form></form>{}", form["html"].as_str().unwrap()));
    let (text, err) = tool(&e, &token, MAKE, draft_c(Some(&code), shelf_with_secret(), form)).await;
    assert!(err && text.contains(&format!("call pocket_make draft again with code \"{code}\"")) && text.contains("try 1 of 3"), "{text}");
    let mut leak = phone("30 seconds");
    leak["js"] = json!(format!("var w = 'lighthouse9'; {}", leak["js"].as_str().unwrap()));
    let (text, err) = tool(&e, &token, MAKE, draft_c(Some(&code), shelf_with_secret(), leak)).await;
    assert!(err && text.contains("try 2 of 3"), "{text}");
    no_secret(&text);
    // Passes lint and the scan, but has no button to play a round with: the check fails it
    let buttonless = json!({"html": "<p class=\"lead\">Books soon.</p>", "js": "kwant.onState(function (s) {});"});
    let (text, err) = tool(&e, &token, MAKE, draft_c(Some(&code), shelf_with_secret(), buttonless)).await;
    assert!(!err, "{text}");
    let (_, v2) = drafted(&text);
    let (text, err) = tool(&e, &token, MAKE, args("check", &code, v2)).await;
    assert!(err && text.starts_with(&format!("Check failed for version {v2}:")), "{text}");
    assert!(text.contains("That's 3 tries in a row that didn't pass, so stop trying."), "{text}");
    assert!(
        text.contains(&format!(
            "Version {v1} of this app, made from kwant's ready-made blocks, passed its check: offer the person that one instead, and \
             publish it with {{\"action\": \"publish\", \"code\": \"{code}\", \"version\": {v1}}} only if they say yes."
        )),
        "{text}"
    );
    assert!(text.contains("‹secret 1›"), "{text}");
    no_secret(&text);
    assert_eq!(states(&e, &code).await.1, None, "nothing went live");
}

// (5) Edits by chat: live v1 with a guest; v2 ("20 seconds") keeps the guest on v1 until its
// check passes, then goes live by itself; an edit that drops what guests wrote is refused
#[tokio::test]
async fn an_edit_goes_live_by_itself_after_its_check_and_one_that_drops_guest_data_is_refused() {
    let Some(e) = checkable().await else { return };
    let token = turn(&e, &e.bot, "t-edit").await;
    let (text, err) = tool(&e, &token, MAKE, draft_c(None, shelf_c(), phone("30 seconds"))).await;
    assert!(!err, "{text}");
    let (code, v1) = drafted(&text);
    let (text, err) = tool(&e, &token, MAKE, args("check", &code, v1)).await;
    assert!(!err, "{text}");
    let (text, err) = tool(&e, &token, MAKE, args("publish", &code, v1)).await;
    assert!(!err, "{text}");
    let (p, _key) = kwnt::pocket::join(&e.state, &code, JoinRequest { name: "Ann".into(), avatar: None, team: None, pin: None }).await.unwrap();
    kwnt::pocket::act(&e.state, &code, &Viewer::Guest(p.id), "put", &json!({"collection": "shelf", "values": {"title": "Piranesi"}}))
        .await
        .unwrap();
    let (status, v1_doc) = doc(&e, &code, v1, "phone").await;
    assert_eq!(status, StatusCode::OK);
    assert!(String::from_utf8_lossy(&v1_doc).contains("30 seconds a round"));

    // "Make it 20 seconds": a draft with the same code is the next version; the guest stays on v1
    let (text, err) = tool(&e, &token, MAKE, draft_c(Some(&code), shelf_c(), phone("20 seconds"))).await;
    assert!(!err, "{text}");
    let (same, v2) = drafted(&text);
    assert_eq!((same.as_str(), v2), (code.as_str(), 2));
    assert!(text.contains("Guests stay on version 1 until this one passes its check, and then it goes live by itself."), "{text}");
    assert_eq!(doc(&e, &code, v1, "phone").await, (StatusCode::OK, v1_doc.clone()), "still v1 before the check");
    assert_eq!(doc(&e, &code, v2, "phone").await.0, StatusCode::NOT_FOUND, "a draft isn't served");

    let (text, err) = tool(&e, &token, MAKE, args("check", &code, v2)).await;
    assert!(!err, "{text}");
    assert!(text.starts_with("Check passed for version 2:") && text.contains("It's live now in place of version 1"), "{text}");
    assert!(text.contains("go back to version 1 with Roll back, under Versions on the app's card"), "{text}");
    assert_eq!(states(&e, &code).await, (vec![versions::LIVE.to_string(), versions::RETIRED.to_string()], Some(2)));
    let (status, v2_doc) = doc(&e, &code, v2, "phone").await;
    assert_eq!(status, StatusCode::OK);
    assert!(String::from_utf8_lossy(&v2_doc).contains("20 seconds a round"));
    assert_eq!(doc(&e, &code, v1, "phone").await.0, StatusCode::NOT_FOUND, "v1 answers 404 once v2 is live");

    // Renaming the field the guest wrote into would lose their book: refused, nothing stored
    let mut renamed = shelf_c();
    renamed["collections"]["shelf"]["fields"] = json!({"book": {"type": "text", "max": 80}});
    let mut p = phone("20 seconds");
    p["js"] = json!(p["js"].as_str().unwrap().replace("values.title", "values.book").replace("{ title:", "{ book:"));
    let (text, err) = tool(&e, &token, MAKE, draft_c(Some(&code), renamed, p)).await;
    assert!(err && text.starts_with("Nothing was changed: ") && text.contains("Guests keep the version they have."), "{text}");
    assert_eq!(states(&e, &code).await.0.len(), 2, "no version 3");

    // Three refused (c) edits of the live v2: the stop says v2 stays live, and offers no older version
    let mut last = String::new();
    for _ in 0..3 {
        let mut form = phone("15 seconds");
        form["html"] = json!(format!("<form></form>{}", form["html"].as_str().unwrap()));
        let (text, err) = tool(&e, &token, MAKE, draft_c(Some(&code), shelf_c(), form)).await;
        assert!(err && text.starts_with("Nothing was made: On the phone screen: "), "{text}");
        last = text;
    }
    assert!(last.contains("That's 3 tries in a row that didn't pass, so stop trying."), "{last}");
    assert!(
        last.contains(
            " Version 2 is still live and stays live: tell the person the change didn't go through, and their guests keep the app as it is."
        ),
        "{last}"
    );
    assert!(!last.contains("so don't offer one") && !last.contains("offer the person"), "{last}");
    assert_eq!(states(&e, &code).await.1, Some(2), "v2 stays live");
}

// (6) The new argument is in the schema only when pocket_make is offered at all
#[tokio::test]
async fn screens_code_is_in_the_schema_only_with_the_switch_on() {
    let e = setup(false).await;
    switches(&e, "on", "off").await;
    let token = turn(&e, &e.bot, "t-off").await;
    let v = quizmaster_support::rpc(&e, &token, "tools/list", json!({})).await;
    assert!(!v.to_string().contains("screens_code"), "{v}");
    let (text, err) = tool(&e, &token, MAKE, draft_c(None, shelf_c(), phone("30 seconds"))).await;
    assert!(err && text.contains("is off on this kwant"), "{text}");
    switches(&e, "on", "on").await;
    let token = turn(&e, &e.bot, "t-on").await;
    let v = quizmaster_support::rpc(&e, &token, "tools/list", json!({})).await;
    let t = v["result"]["tools"].as_array().unwrap().iter().find(|t| t["name"] == MAKE).unwrap().clone();
    let sc = &t["inputSchema"]["properties"]["screens_code"];
    assert_eq!(sc["properties"]["phone"]["properties"]["js"]["type"], "string", "{t}");
    assert!(sc["properties"].get("remote").is_none(), "{t}");
    assert_eq!(t["inputSchema"]["properties"]["action"]["enum"], json!(["remix", "draft", "check", "publish"]));
}
