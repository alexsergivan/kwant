//! kwant-cloud-a1: "Open my kwant" on kwant.si sends the person here with a ticket that signs them in
//! once. Everything else (a used, old, changed or foreign ticket, a bot, the setting off) gets no session.

use crate::common::{call, call_with, setup_with, Env};
use axum::{
    body::{to_bytes, Body},
    http::{HeaderMap, Request, StatusCode},
    Router,
};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use kwnt::{
    db::{spaces::SpaceId, Database},
    server::{
        auth::{ApiToken, Require},
        cloud_signin::verify,
        continuity::SelfScope,
        create_router, mcp_runtime,
        signin::{self, Client, SignIn, Via},
    },
};
use ring::signature::{Ed25519KeyPair, KeyPair};
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};
use tower::ServiceExt;

const TOKEN: &str = "test-api-token-0123456789";
const HOST: &str = "ana.kwant.si";

/// The one ticket kwant-cloud's tests make and these let in (test/test-ticket.json there), with its
/// throwaway public key. Change the format in both repos or in neither.
const SHARED_KEY: &str = "3SQHVARkdozhrUfJZj6ttZ-MNj9NPFNme4c-k-wDPgU";
const SHARED_EXP: i64 = 1_798_761_600;
const SHARED_TICKET: &str = "kh1.eyJ0ZW5hbnRfaWQiOiJ0X3Rlc3R0aWNrZXQiLCJhdWQiOiJhbmEua3dhbnQuc2kiLCJleHAiOjE3OTg3NjE2MDAsImp0aSI6InRlc3QtdGlja2V0LTAxMjM0NTY3ODkifQ.qZ8P3OOUPzGtY3bZrz_ogr7hE_Tb5AzILiWTlNILikLSiRE_0zYC_jqtJqkbW9xUVt-SvP2CG8ehYDQAeVN2Bw";

fn pair(seed: u8) -> Ed25519KeyPair {
    Ed25519KeyPair::from_seed_unchecked(&[seed; 32]).unwrap()
}

fn public(pair: &Ed25519KeyPair) -> String {
    URL_SAFE_NO_PAD.encode(pair.public_key().as_ref())
}

fn sign(pair: &Ed25519KeyPair, payload: &str) -> String {
    let signed = format!("kh1.{}", URL_SAFE_NO_PAD.encode(payload));
    let signature = URL_SAFE_NO_PAD.encode(pair.sign(signed.as_bytes()).as_ref());
    format!("{signed}.{signature}")
}

fn now() -> i64 {
    chrono::Utc::now().timestamp()
}

fn claims(jti: &str) -> Value {
    json!({ "tenant_id": "t_ana", "aud": HOST, "exp": now() + 60, "jti": format!("{jti}-0123456789abcdef") })
}

fn ticket(jti: &str) -> String {
    sign(&pair(7), &claims(jti).to_string())
}

/// A kwant at https://ana.kwant.si that knows the public key.
async fn hosted() -> Env {
    with_key(Some(public(&pair(7)))).await
}

async fn with_key(key: Option<String>) -> Env {
    with_key_and_account(key, Some("https://kwant.si/account")).await
}

async fn with_key_and_account(key: Option<String>, account: Option<&str>) -> Env {
    setup_with(|state| {
        state.config.cloud_handoff_pubkey = key;
        state.config.cloud_url = account.map(String::from);
        state.api_token = Arc::new(ApiToken::for_tests(TOKEN, Require::Auto, state.config.port).with_public_base(&format!("https://{HOST}")));
    })
    .await
}

struct Page {
    status: StatusCode,
    headers: HeaderMap,
    text: String,
}

impl Page {
    fn header(&self, name: &str) -> &str {
        self.headers.get(name).and_then(|v| v.to_str().ok()).unwrap_or("")
    }
}

async fn send(app: &Router, method: &str, uri: &str, headers: &[(&str, &str)]) -> Page {
    let mut req = Request::builder().method(method).uri(uri).header("host", HOST).header("x-forwarded-proto", "https");
    for (k, v) in headers {
        req = req.header(*k, *v);
    }
    let resp = app.clone().oneshot(req.body(Body::empty()).unwrap()).await.unwrap();
    let (status, headers) = (resp.status(), resp.headers().clone());
    let bytes = to_bytes(resp.into_body(), usize::MAX).await.unwrap();
    Page { status, headers, text: String::from_utf8_lossy(&bytes).into_owned() }
}

async fn open(app: &Router, ticket: &str) -> Page {
    open_with(app, ticket, &[]).await
}

async fn open_with(app: &Router, ticket: &str, headers: &[(&str, &str)]) -> Page {
    send(app, "GET", &format!("/api/auth/cloud?t={ticket}"), headers).await
}

/// The cookie an answer sets, as the browser sends it back.
fn cookie_of(page: &Page) -> String {
    page.header("set-cookie").split(';').next().unwrap().to_string()
}

fn sessions(env: &Env) -> usize {
    env.state.api_token.signin.sessions().len()
}

const USED: (&str, &str) =
    ("This link doesn’t work any more", "It works once, for one minute. Go back to your account and press “Open my kwant” again.");
const OFF: (&str, &str) =
    ("You can’t open this kwant from your account", "That’s turned off in this kwant’s settings. You can still sign in here another way.");
const TROUBLE: (&str, &str) = ("That didn’t work", "Something went wrong on our side. Go back to your account and try again in a minute.");
const TO_ACCOUNT: &str = "<a href=\"https://kwant.si/account\">Go to your account</a>";
/// Not the account: with this way in turned off, that would only lead back here.
const ANOTHER_WAY: &str = "<a href=\"/\">Sign in another way</a>";

fn assert_says(what: &str, page: &Page, (heading, line): (&str, &str), button: &str) {
    assert!(page.text.contains(&format!("<title>{heading} · kwant</title>")), "{what}: {}", page.text);
    let main = format!("<main><h1>{heading}</h1><p>{line}</p>{button}</main>");
    assert!(page.text.contains(&main), "{what}: {}", page.text);
}

/// A plain page that says what to do, with no session and no trace of the ticket.
fn assert_refused(what: &str, page: &Page, status: StatusCode) {
    assert_eq!(page.status, status, "{what}: {}", page.text);
    assert!(page.headers.get("set-cookie").is_none(), "{what}");
    assert!(page.header("content-type").starts_with("text/html"), "{what}");
    assert_eq!((page.header("cache-control"), page.header("referrer-policy")), ("no-store", "no-referrer"), "{what}");
    let (words, button) = match status {
        StatusCode::FORBIDDEN => (OFF, ANOTHER_WAY),
        StatusCode::INTERNAL_SERVER_ERROR => (TROUBLE, TO_ACCOUNT),
        _ => (USED, TO_ACCOUNT),
    };
    assert_says(what, page, words, button);
    assert!(page.text.contains("history.replaceState(null,'','/api/auth/cloud')"), "{what}: the ticket leaves the address bar");
    assert!(!page.text.contains("kh1."), "{what}");
}

#[test]
fn the_shared_test_ticket_is_let_in_and_no_byte_of_it_can_change() {
    let key: [u8; 32] = URL_SAFE_NO_PAD.decode(SHARED_KEY).unwrap().try_into().unwrap();
    let at = |ticket: &str, now: i64| verify(ticket, &key, HOST, now);
    assert_eq!(at(SHARED_TICKET, SHARED_EXP - 60).as_deref(), Some("test-ticket-0123456789"));
    for i in 0..SHARED_TICKET.len() {
        let mut changed = SHARED_TICKET.as_bytes().to_vec();
        changed[i] = if changed[i] == b'A' { b'B' } else { b'A' };
        assert_eq!(at(std::str::from_utf8(&changed).unwrap(), SHARED_EXP - 60), None, "byte {i}");
    }
    // A minute, and five seconds of difference between the clocks
    assert!(at(SHARED_TICKET, SHARED_EXP - 65).is_some() && at(SHARED_TICKET, SHARED_EXP + 4).is_some());
    assert_eq!((at(SHARED_TICKET, SHARED_EXP - 66), at(SHARED_TICKET, SHARED_EXP + 5)), (None, None));
    assert_eq!(verify(SHARED_TICKET, &key, "ben.kwant.si", SHARED_EXP - 60), None);
}

#[tokio::test]
async fn a_good_ticket_signs_in_once() {
    let env = hosted().await;
    let t = ticket("good");
    let first = open(&env.app, &t).await;
    assert_eq!((first.status, first.header("location")), (StatusCode::SEE_OTHER, "/"), "{}", first.text);
    assert_eq!((first.header("cache-control"), first.header("referrer-policy")), ("no-store", "no-referrer"));
    let cookie = first.header("set-cookie");
    assert!(cookie.starts_with("kwnt_token=ks1.") && cookie.contains("HttpOnly; SameSite=Strict") && cookie.ends_with("; Secure"), "{cookie}");
    let cookie = cookie.split(';').next().unwrap();
    assert_eq!(send(&env.app, "GET", "/api/kwants", &[]).await.status, StatusCode::UNAUTHORIZED);
    assert_eq!(send(&env.app, "GET", "/api/kwants", &[("cookie", cookie)]).await.status, StatusCode::OK);
    let list = env.state.api_token.signin.sessions();
    assert_eq!(list.iter().map(|s| s.via).collect::<Vec<_>>(), [Via::Account]);
    assert_eq!(serde_json::to_value(&list[0]).unwrap()["via"], "account");

    assert_refused("again", &open(&env.app, &t).await, StatusCode::UNAUTHORIZED);
    assert_eq!(sessions(&env), 1);
}

/// F1: every day from the same browser is one signed-in device, not a new one each day.
#[tokio::test]
async fn a_browser_that_is_signed_in_keeps_its_session() {
    let env = hosted().await;
    let phone = cookie_of(&open(&env.app, &ticket("day-1")).await);
    let id = env.state.api_token.signin.sessions()[0].id.clone();
    for day in ["day-2", "day-3"] {
        let again = open_with(&env.app, &ticket(day), &[("cookie", &phone)]).await;
        assert_eq!((again.status, again.header("location")), (StatusCode::SEE_OTHER, "/"), "{day}: {}", again.text);
        assert_eq!((again.header("cache-control"), again.header("referrer-policy")), ("no-store", "no-referrer"), "{day}");
        assert!(again.headers.get("set-cookie").is_none(), "{day}");
    }
    assert_eq!(env.state.api_token.signin.sessions().iter().map(|s| s.id.clone()).collect::<Vec<_>>(), [id]);
    assert_eq!(send(&env.app, "GET", "/api/kwants", &[("cookie", &phone)]).await.status, StatusCode::OK, "the first cookie still works");

    let laptop = cookie_of(&open(&env.app, &ticket("laptop")).await);
    assert!(laptop.starts_with("kwnt_token=ks1.") && laptop != phone);
    assert_eq!(sessions(&env), 2, "another browser is another device");

    // However it was made
    let pasted = format!("kwnt_token={}", env.state.api_token.signin.create_session(Via::Token, &Client::default()));
    let kept = open_with(&env.app, &ticket("pasted"), &[("cookie", &pasted)]).await;
    assert_eq!((kept.status, kept.headers.get("set-cookie")), (StatusCode::SEE_OTHER, None));
    assert_eq!(sessions(&env), 3);
}

#[tokio::test]
async fn a_browser_whose_session_is_gone_gets_a_new_one() {
    let data = tempfile::tempdir().unwrap();
    // Runs out while kwant is running
    let ran_out = "ks1.ran-out";
    let (made, end) = (chrono::Utc::now(), chrono::Utc::now() + chrono::TimeDelta::seconds(1));
    let saved = json!([{ "id": "ranout", "hash": signin::hash(ran_out), "browser": "", "ip": "", "via": "account", "created_at": made, "expires_at": end, "last_seen": made }]);
    std::fs::write(data.path().join("sessions.json"), saved.to_string()).unwrap();
    let env = setup_with(|state| {
        state.config.cloud_handoff_pubkey = Some(public(&pair(7)));
        let mut api = ApiToken::for_tests(TOKEN, Require::Auto, state.config.port).with_public_base(&format!("https://{HOST}"));
        api.signin = SignIn::load(data.path());
        state.api_token = Arc::new(api);
    })
    .await;
    let signin = &env.state.api_token.signin;
    tokio::time::sleep(std::time::Duration::from_millis(1100)).await;

    let removed = cookie_of(&open(&env.app, &ticket("removed-1")).await);
    assert!(signin.revoke(&signin.sessions()[0].id));
    let live = signin.create_session(Via::Token, &Client::default());
    let cases = [
        ("removed from the list", removed),
        ("ran out", format!("kwnt_token={ran_out}")),
        ("changed", format!("kwnt_token={live}0")),
        ("the API token", format!("kwnt_token={TOKEN}")),
        ("empty", "kwnt_token=".to_string()),
        ("another cookie", format!("other={live}")),
    ];
    for (i, (what, cookie)) in cases.iter().enumerate() {
        let page = open_with(&env.app, &ticket(&format!("gone-{i}")), &[("cookie", cookie)]).await;
        assert_eq!((page.status, page.header("location")), (StatusCode::SEE_OTHER, "/"), "{what}: {}", page.text);
        let new = cookie_of(&page);
        assert!(new.starts_with("kwnt_token=ks1.") && new != *cookie, "{what}: {new}");
        assert_eq!(send(&env.app, "GET", "/api/kwants", &[("cookie", &new)]).await.status, StatusCode::OK, "{what}");
        assert_eq!(signin.sessions().len(), i + 2, "{what}");
    }
}

/// Being signed in opens nothing by itself: the ticket and the switch are looked at first.
#[tokio::test]
async fn a_signed_in_browser_is_refused_like_any_other() {
    let env = hosted().await;
    let t = ticket("signed-in");
    let cookie = cookie_of(&open(&env.app, &t).await);
    let signed_in = [("cookie", cookie.as_str())];
    let mut old = claims("signed-in-old");
    old["exp"] = json!(now() - 6);
    let wrong = [("used", t), ("expired", sign(&pair(7), &old.to_string())), ("another key", sign(&pair(8), &claims("signed-in-other").to_string()))];
    for (what, t) in &wrong {
        assert_refused(what, &open_with(&env.app, t, &signed_in).await, StatusCode::UNAUTHORIZED);
    }
    let good = ticket("signed-in-good");
    let bot = open_with(&env.app, &good, &[signed_in[0], ("authorization", "Bearer not-the-persons-token")]).await;
    assert_refused("a bearer that isn't the person's", &bot, StatusCode::UNAUTHORIZED);
    env.state.db.set_setting("allow_account_signin", "off").await.unwrap();
    assert_refused("off", &open_with(&env.app, &good, &signed_in).await, StatusCode::FORBIDDEN);
    assert_eq!(sessions(&env), 1);
    assert_eq!(send(&env.app, "GET", "/api/kwants", &signed_in).await.status, StatusCode::OK, "and stays signed in");
}

#[tokio::test]
async fn a_used_ticket_stays_used_after_a_restart() {
    let env = hosted().await;
    let t = ticket("restart");
    assert_eq!(open(&env.app, &t).await.status, StatusCode::SEE_OTHER);
    let mut state = env.state.clone();
    state.db = Database::init(&env.tmp.path().join("data")).await.unwrap();
    let restarted = create_router(state);
    assert_refused("after a restart", &open(&restarted, &t).await, StatusCode::UNAUTHORIZED);
    assert_eq!(open(&restarted, &ticket("another")).await.status, StatusCode::SEE_OTHER);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn of_several_at_the_same_moment_one_gets_in() {
    let env = hosted().await;
    for round in 0..5 {
        let t = ticket(&format!("race-{round}"));
        let tries = (0..8).map(|_| {
            let (app, t) = (env.app.clone(), t.clone());
            tokio::spawn(async move { open(&app, &t).await.status })
        });
        let mut got = Vec::new();
        for one in tries.collect::<Vec<_>>() {
            got.push(one.await.unwrap());
        }
        let count = |s: StatusCode| got.iter().filter(|g| **g == s).count();
        assert_eq!((count(StatusCode::SEE_OTHER), count(StatusCode::UNAUTHORIZED)), (1, 7), "{got:?}");
        assert_eq!(sessions(&env), round + 1);
    }
}

#[tokio::test]
async fn used_tickets_are_kept_ten_minutes() {
    let env = hosted().await;
    let db = &env.state.db;
    assert!(db.use_cloud_handoff("a", 1000).await.unwrap());
    assert!(!db.use_cloud_handoff("a", 1600).await.unwrap(), "ten minutes later");
    assert!(db.use_cloud_handoff("b", 1601).await.unwrap());
    assert!(db.use_cloud_handoff("a", 1601).await.unwrap(), "forgotten after that");
}

#[tokio::test]
async fn every_wrong_ticket_gets_the_same_page_and_no_session() {
    let env = hosted().await;
    let key = pair(7);
    let with = |field: &str, value: Value| {
        let mut c = claims(&format!("wrong-{field}"));
        c[field] = value;
        sign(&key, &c.to_string())
    };
    let without = |field: &str| {
        let mut c = claims("without");
        c.as_object_mut().unwrap().remove(field);
        sign(&key, &c.to_string())
    };
    let good = ticket("changed");
    let mut changed = good.clone().into_bytes();
    changed[10] = if changed[10] == b'A' { b'B' } else { b'A' };
    let (signed, signature) = good.rsplit_once('.').unwrap();
    let payload = signed.strip_prefix("kh1.").unwrap();
    let twice = claims("twice").to_string().replacen('{', "{\"aud\":\"ana.kwant.si\",", 1);
    let unprefixed = URL_SAFE_NO_PAD.encode(key.sign(payload.as_bytes()).as_ref());
    let cases = [
        ("someone else's kwant", with("aud", json!("ben.kwant.si"))),
        ("a host with https://", with("aud", json!("https://ana.kwant.si"))),
        ("expired", with("exp", json!(now() - 6))),
        ("too far ahead", with("exp", json!(now() + 120))),
        ("far too far ahead", with("exp", json!(i64::MAX))),
        ("before all time", with("exp", json!(i64::MIN))),
        ("exp as text", with("exp", json!((now() + 60).to_string()))),
        ("a role", with("role", json!("owner"))),
        ("an unknown field", with("x", json!(1))),
        ("a field twice", sign(&key, &twice)),
        ("no tenant_id", without("tenant_id")),
        ("no aud", without("aud")),
        ("no exp", without("exp")),
        ("no jti", without("jti")),
        ("an empty tenant_id", with("tenant_id", json!(""))),
        ("a short jti", with("jti", json!("short"))),
        ("a jti with other characters", with("jti", json!("0123456789abcdef'"))),
        ("a long jti", with("jti", json!("a".repeat(65)))),
        ("too long", with("tenant_id", json!("t".repeat(1024)))),
        ("one byte changed", String::from_utf8(changed).unwrap()),
        ("another key", sign(&pair(8), &claims("other-key").to_string())),
        ("signed without the version", format!("kh1.{payload}.{unprefixed}")),
        ("another version", format!("kh2.{payload}.{signature}")),
        ("no signature", format!("{signed}.")),
        ("not a ticket", "hello".to_string()),
        ("empty", String::new()),
    ];
    let mut page = None;
    for (what, t) in &cases {
        let got = open(&env.app, t).await;
        assert_refused(what, &got, StatusCode::UNAUTHORIZED);
        assert_eq!(page.get_or_insert(got.text.clone()), &got.text, "{what}: the same page");
    }
    assert_refused("no ticket", &send(&env.app, "GET", "/api/auth/cloud", &[]).await, StatusCode::UNAUTHORIZED);
    assert_eq!(sessions(&env), 0);
    // None of them used up the good one
    assert_eq!(open(&env.app, &good).await.status, StatusCode::SEE_OTHER);
}

/// The caller picks the request's Host, so it never decides whose ticket this is.
#[tokio::test]
async fn the_requests_host_is_not_this_kwants_host() {
    let env = hosted().await;
    let mut c = claims("host");
    c["aud"] = json!("ben.kwant.si");
    let t = sign(&pair(7), &c.to_string());
    let page = send(&env.app, "GET", &format!("/api/auth/cloud?t={t}"), &[("x-forwarded-host", "ben.kwant.si")]).await;
    assert_refused("a forwarded host", &page, StatusCode::UNAUTHORIZED);
    let req = Request::builder().uri(format!("/api/auth/cloud?t={t}")).header("host", "ben.kwant.si").body(Body::empty()).unwrap();
    assert_eq!(env.app.clone().oneshot(req).await.unwrap().status(), StatusCode::UNAUTHORIZED);
    assert_eq!(sessions(&env), 0);
}

#[tokio::test]
async fn a_link_preview_does_not_use_the_ticket_up() {
    let env = hosted().await;
    let t = ticket("preview");
    let head = send(&env.app, "HEAD", &format!("/api/auth/cloud?t={t}"), &[]).await;
    assert_eq!((head.status, head.headers.get("set-cookie")), (StatusCode::UNAUTHORIZED, None));
    assert_eq!(open(&env.app, &t).await.status, StatusCode::SEE_OTHER);
}

#[tokio::test]
async fn without_a_usable_key_there_is_no_such_address() {
    for key in [None, Some("not a key".to_string()), Some(URL_SAFE_NO_PAD.encode([1u8; 31]))] {
        let env = with_key(key.clone()).await;
        let page = open(&env.app, &ticket("off")).await;
        assert_eq!(page.status, StatusCode::NOT_FOUND, "{key:?}");
        assert_eq!(serde_json::from_str::<Value>(&page.text).unwrap(), json!({ "error": "not found", "code": "not_found" }));
        assert!(page.headers.get("set-cookie").is_none() && sessions(&env) == 0);
        assert_eq!(send(&env.app, "HEAD", "/api/auth/cloud", &[]).await.status, StatusCode::NOT_FOUND);
    }
    // Nor without an address of its own to compare the ticket's with
    let env = setup_with(|state| {
        state.config.cloud_handoff_pubkey = Some(public(&pair(7)));
        state.api_token = Arc::new(ApiToken::for_tests(TOKEN, Require::Auto, state.config.port));
    })
    .await;
    assert_eq!(open(&env.app, &ticket("no-address")).await.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn turned_off_it_is_a_403_and_uses_nothing_up() {
    let env = hosted().await;
    let shown = |v: Value| v["allow_account_signin"].clone();
    assert_eq!(shown(call(&env.app, "GET", "/api/settings", None).await.1), true, "on by default");
    let (s, v) = call(&env.app, "POST", "/api/settings", Some(json!({ "allow_account_signin": false }))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(shown(call(&env.app, "GET", "/api/settings", None).await.1), false);

    let t = ticket("switch");
    let page = open(&env.app, &t).await;
    assert_refused("off", &page, StatusCode::FORBIDDEN);
    assert_eq!(sessions(&env), 0);

    call(&env.app, "POST", "/api/settings", Some(json!({ "allow_account_signin": true }))).await;
    assert_eq!(open(&env.app, &t).await.status, StatusCode::SEE_OTHER);
}

/// Without `KWNT_CLOUD_URL`, or with one that isn't a web address, there is nothing to link to.
#[tokio::test]
async fn without_an_account_address_the_page_names_kwant_si() {
    for account in [None, Some("javascript:alert(1)")] {
        let env = with_key_and_account(Some(public(&pair(7))), account).await;
        let line = "It works once, for one minute. Go back to your kwant.si account and press “Open my kwant” again.";
        assert_says("a wrong ticket", &open(&env.app, "hello").await, (USED.0, line), "");
        env.state.db.set_setting("allow_account_signin", "off").await.unwrap();
        assert_says("off", &open(&env.app, &ticket("no-link")).await, OFF, ANOTHER_WAY);
    }
}

#[tokio::test]
async fn a_bot_cannot_change_the_setting_or_sign_in_this_way() {
    let env = hosted().await;
    let folder = tempfile::tempdir().unwrap();
    let bot = env.state.db.list_kwants(&SpaceId::default_space()).await.unwrap().remove(0);
    let scope = SelfScope { kwant_id: bot.id.clone(), kwant_name: bot.name.clone(), ..Default::default() };
    let (_, turn) = mcp_runtime::prepare_turn_with_self(&env.state, &bot, None, Some(folder.path().to_path_buf()), Some(scope)).await.unwrap();
    let bearer = format!("Bearer {turn}");
    let auth = [("authorization", bearer.as_str())];

    let off = json!({ "allow_account_signin": false });
    assert_eq!(call_with(&env.app, "POST", "/api/settings", Some(off.clone()), &auth).await.0, StatusCode::FORBIDDEN);
    let rpc = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": { "name": "settings_update", "arguments": { "settings": off } } });
    let (s, v) = call_with(&env.app, "POST", "/api/mcp/self", Some(rpc), &auth).await;
    assert_eq!((s, &v["result"]["isError"]), (StatusCode::OK, &json!(true)), "{v}");
    assert_eq!(env.state.db.get_setting("allow_account_signin").await.unwrap(), None);

    let t = ticket("bot");
    let page = send(&env.app, "GET", &format!("/api/auth/cloud?t={t}"), &auth).await;
    assert_refused("a bot with a good ticket", &page, StatusCode::UNAUTHORIZED);
    assert_eq!(sessions(&env), 0);
    assert_eq!(open(&env.app, &t).await.status, StatusCode::SEE_OTHER, "still the person's");
}

/// A database that can't remember the ticket lets nobody in: it would work twice.
#[tokio::test]
async fn no_session_when_the_ticket_cannot_be_kept() {
    let env = hosted().await;
    let pool = sqlx::SqlitePool::connect(&format!("sqlite://{}", env.tmp.path().join("data/kwnt.db").display())).await.unwrap();
    sqlx::query("CREATE TRIGGER full BEFORE INSERT ON cloud_handoffs BEGIN SELECT RAISE(ABORT, 'disk full'); END").execute(&pool).await.unwrap();
    pool.close().await;
    let page = open(&env.app, &ticket("full")).await;
    assert_refused("a full disk", &page, StatusCode::INTERNAL_SERVER_ERROR);
    assert!(!page.text.contains("disk full"));
    assert_eq!(sessions(&env), 0);
}

#[derive(Clone, Default)]
struct Log(Arc<Mutex<Vec<u8>>>);

impl std::io::Write for Log {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(b);
        Ok(b.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[tokio::test]
async fn no_log_line_holds_a_ticket() {
    let env = hosted().await;
    // This thread's log only; the test's runtime has no other thread
    let log = Log::default();
    let writer = log.clone();
    let sub = tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::new("trace"))
        .with_ansi(false)
        .with_writer(move || writer.clone())
        .finish();
    let guard = tracing::subscriber::set_default(sub);
    tracing::info!("the log is on");
    let good = ticket("logged");
    let bad = sign(&pair(8), &claims("logged-bad").to_string());
    for t in [&good, &good, &bad] {
        open(&env.app, t).await;
    }
    drop(guard);
    let log = String::from_utf8_lossy(&log.0.lock().unwrap()).into_owned();
    assert!(log.contains("the log is on"));
    for secret in ["kh1.", "logged-0123456789", good.rsplit('.').next().unwrap(), bad.rsplit('.').next().unwrap()] {
        assert!(!log.contains(secret), "{secret} is in the log: {log}");
    }
}
