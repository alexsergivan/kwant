//! made-draft-flood (autonomy/pocket-apps/pa12/draft-flood/brief.md; pa12 should-fix #14, DS8 in
//! rigel-cases.md): (a) at most 3 versions of one made pocket wait for their check (`draft` or
//! `checking`); the next draft is a 429 `drafts_waiting` with a sentence the bot can act on, until
//! a check ends (passed or failed). (b) The browser check's throwaway pocket is stored marked and
//! stays out of `GET /api/pockets` and the results posts, while its guest page keeps working.
//! (c) A bot's spec can't carry that mark, so it can't hide a real pocket.

use axum::{
    body::{to_bytes, Body},
    extract::ConnectInfo,
    http::{Request, StatusCode},
    Router,
};
use chrono::Utc;
use kwnt::{
    broker::PermissionBroker,
    config::Config,
    db::Database,
    pocket::{
        self, guest, listener,
        made::{self, check, versions, versions::Draft, versions::Screen},
        schedule,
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
const GHOST: &str = "pocket.example.net";

const WAITING: &str = "This app already has 3 drafts waiting for their check (versions 1, 2 and 3). Check one of them, or wait for \
                       its check to finish, then draft again.";

struct T {
    main: Router,
    guest: Router,
    state: AppState,
    _tmp: TempDir,
}

/// `pocket_apps` and `pocket_make` on.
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

/// A person's call on the main port: (status, body).
async fn local(app: &Router, method: &str, uri: &str, body: Option<Value>) -> (StatusCode, Value) {
    let mut req = Request::builder()
        .method(method)
        .uri(uri)
        .header("host", "127.0.0.1:8799")
        .header("content-type", "application/json")
        .body(body.map(|b| Body::from(b.to_string())).unwrap_or_else(Body::empty))
        .unwrap();
    req.extensions_mut().insert(ConnectInfo(LOCAL.parse::<SocketAddr>().unwrap()));
    let resp = app.clone().oneshot(req).await.unwrap();
    let status = resp.status();
    let bytes = to_bytes(resp.into_body(), usize::MAX).await.unwrap();
    (status, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
}

fn vspec() -> Value {
    json!({
        "format": "made/1",
        "title": "Book swap",
        "retention": "after_end",
        "collections": {
            "shelf": { "read": "everyone", "write": "guest_many", "max_per_guest": 2, "fields": { "title": { "type": "text", "max": 60 } } }
        }
    })
}

fn screen(tag: &str) -> Screen {
    Screen {
        html: format!("<main class=\"stack\"><h1 id=\"t\">{tag}</h1></main>"),
        css: format!("#t{{color:#123}} /* {tag} */"),
        js: format!("kwant.onState(function(s){{document.getElementById(\"t\").textContent=\"{tag}\"}});"),
    }
}

/// A made pocket the person made: its code.
async fn made(t: &T, spec: Value) -> String {
    let (status, body) = local(&t.main, "POST", "/api/pockets", Some(json!({ "kit": "made", "spec": spec }))).await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    body["pocket"]["code"].as_str().unwrap().to_string()
}

async fn draft(t: &T, code: &str, spec: Value) -> Result<i64, pocket::PocketError> {
    versions::draft(&t.state, code, Draft { spec, phone: Some(screen("p")), screen: None, made_by: Some("k_maker".into()) }).await
}

/// The codes `GET /api/pockets` shows the person.
async fn listed(t: &T) -> Vec<String> {
    let (status, body) = local(&t.main, "GET", "/api/pockets", None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    body["pockets"].as_array().unwrap().iter().map(|p| p["code"].as_str().unwrap().to_string()).collect()
}

// (a) ------------------------------------------------------------------------------------------

#[tokio::test]
async fn a_fourth_waiting_draft_is_refused_until_one_check_ends() {
    let t = setup().await;
    let code = made(&t, vspec()).await;
    assert_eq!(versions::MAX_QUEUED_DRAFTS, 3);
    for want in 1..=3 {
        assert_eq!(draft(&t, &code, vspec()).await.unwrap(), want);
    }
    let e = draft(&t, &code, vspec()).await.unwrap_err();
    assert_eq!((e.status, e.code, e.message.as_str()), (StatusCode::TOO_MANY_REQUESTS, "drafts_waiting", WAITING));
    assert_eq!(t.state.db.pocket_app_versions(&code).await.unwrap().len(), 3, "nothing stored");

    // A check that is running still counts
    versions::set_check(&t.state, &code, 1, versions::CHECKING, None).await.unwrap();
    assert_eq!(draft(&t, &code, vspec()).await.unwrap_err().code, "drafts_waiting");

    // It passed: a place is free (passed doesn't count), and the fourth draft is version 4
    versions::set_check(&t.state, &code, 1, versions::PASSED, Some("ok")).await.unwrap();
    assert_eq!(draft(&t, &code, vspec()).await.unwrap(), 4);
    let e = draft(&t, &code, vspec()).await.unwrap_err();
    assert!(e.message.contains("(versions 2, 3 and 4)"), "{}", e.message);

    // One failed: a place is free again (failed doesn't count)
    versions::set_check(&t.state, &code, 3, versions::FAILED, Some("K2 lint: eval")).await.unwrap();
    assert_eq!(draft(&t, &code, vspec()).await.unwrap(), 5);

    // Live and retired versions don't count either
    versions::go_live(&t.state, &code, 1).await.unwrap();
    versions::set_check(&t.state, &code, 2, versions::PASSED, Some("ok")).await.unwrap();
    versions::go_live(&t.state, &code, 2).await.unwrap();
    assert_eq!(draft(&t, &code, vspec()).await.unwrap(), 6, "waiting: 4, 5 and now 6");

    // Another pocket has its own queue
    let other = made(&t, vspec()).await;
    assert_eq!(draft(&t, &other, vspec()).await.unwrap(), 1);
}

// (b) ------------------------------------------------------------------------------------------

#[tokio::test]
async fn the_check_pocket_stays_out_of_the_persons_list_and_results() {
    let t = setup().await;
    let code = made(&t, vspec()).await;
    let v = draft(&t, &code, vspec()).await.unwrap();
    let tw = check::check_pocket_for_tests(&t.state, &code, v).await.unwrap();
    assert_ne!(tw, code);

    // Marked from the start, and still marked after its copy went live (going live stores the
    // version's spec as the pocket's)
    let s = pocket::snapshot(&t.state, &tw).await.unwrap().unwrap();
    assert_eq!(s.spec[made::CHECK_RUN], json!(true));
    assert!(made::is_check_pocket(&s.row.kit, &s.spec));
    assert_eq!(versions::list(&t.state, &tw).await.unwrap().1, Some(1), "its copy is live");

    // The person's list shows their own made pocket, never the check's
    assert_eq!(listed(&t).await, vec![code.clone()]);

    // The check pocket's guest page still serves the live copy
    let req = Request::builder()
        .uri(format!("/p/{tw}/app/1/phone"))
        .header("host", GHOST)
        .header("sec-fetch-dest", "iframe")
        .header("sec-fetch-site", "same-origin")
        .body(Body::empty())
        .unwrap();
    assert_eq!(t.guest.clone().oneshot(req).await.unwrap().status(), StatusCode::OK);

    // The checked pocket's queue holds only its own draft (the copy is in the check pocket)
    let waiting = t.state.db.pocket_app_versions(&code).await.unwrap();
    assert_eq!(waiting.iter().map(|v| v.state.as_str()).collect::<Vec<_>>(), vec![versions::DRAFT]);

    // Ended (as a restart would leave it for the sweeper): no results post for the check pocket,
    // while the person's own pocket gets one
    pocket::end(&t.state, &tw).await.unwrap();
    pocket::end(&t.state, &code).await.unwrap();
    let ran = schedule::run_once(&t.state, Utc::now()).await;
    assert!(ran.results.contains(&code), "{:?}", ran.results);
    assert!(!ran.results.contains(&tw), "{:?}", ran.results);
    assert_eq!(listed(&t).await, vec![code]);
}

// (c) ------------------------------------------------------------------------------------------

#[tokio::test]
async fn a_bots_spec_cant_carry_the_check_mark() {
    let t = setup().await;
    let mut marked = vspec();
    marked[made::CHECK_RUN] = json!(true);

    // Making a pocket with it: refused, nothing made
    let (status, body) = local(&t.main, "POST", "/api/pockets", Some(json!({ "kit": "made", "spec": marked }))).await;
    assert_eq!((status, body["error"].as_str()), (StatusCode::BAD_REQUEST, Some("bad_spec")), "{body}");
    assert!(body["message"].as_str().unwrap_or_default().contains("check_run"), "{body}");
    assert!(listed(&t).await.is_empty());

    // Drafting a version with it (whose spec would become the pocket's when it goes live): refused
    let code = made(&t, vspec()).await;
    let e = draft(&t, &code, marked.clone()).await.unwrap_err();
    assert_eq!((e.status, e.code), (StatusCode::BAD_REQUEST, "bad_spec"));
    assert!(t.state.db.pocket_app_versions(&code).await.unwrap().is_empty());
    assert_eq!(listed(&t).await, vec![code]);

    // The mark only hides a made pocket, and only when it's exactly `true`
    assert!(made::is_check_pocket("made", &marked));
    assert!(!made::is_check_pocket("wall", &marked));
    assert!(!made::is_check_pocket("made", &json!({ "check_run": "true" })));
    assert!(!made::is_check_pocket("made", &vspec()));
    assert_eq!(made::mark_check_run("not json"), "not json");
    let m: Value = serde_json::from_str(&made::mark_check_run(&vspec().to_string())).unwrap();
    assert_eq!(m[made::CHECK_RUN], json!(true));
}
