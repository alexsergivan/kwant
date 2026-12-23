//! kwant Life's Notion (quick connect and token) and Google contacts' birthdays (onboarding spec
//! §3.3, §5.3–§5.8, slice G1g): only picked pages are read, the token client knows four paths on
//! one host, contacts give a name and a birthday and only when the person turned them on, and
//! Notion syncs once a day. A fake Composio (`tests/life_fake`) and a fake Notion on 127.0.0.1
//! answer with the synthetic fixtures in `tests/fixtures/life_composio/`; the model is a stub.

mod common;
mod life_fake;

use axum::{
    extract::{OriginalUri, State},
    http::{header::LOCATION, HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    Json, Router,
};
use chrono::{Duration, Utc};
use common::call;
use kwnt::{
    broker::PermissionBroker,
    config::Config,
    db::{life_sources::LifeSourceRow, spaces::SpaceId, Database},
    life::composio::{self as lc, Life, LifeComposioError},
    documents::reader::{CallError, Page, Reply},
    life::reader::{reader_with, LifeReader, ModelCall},
    life::sources::{self, google, notion, notion::NotionApi, notion::NotionFail, SyncCtx},
    mcp::composio::ComposioApi,
    router::LayaRouter,
    sandbox::credentials::CredentialStore,
    server::{create_router, AppState},
    tools::ToolRunner,
};
use life_fake::{hits, Shared};
use reqwest::Method;
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};
use tempfile::{tempdir, TempDir};

const LIFE_KEY: &str = "ak_LifeOwnProjectKey0123456789";
const INSTALL: &str = "0a1b2c3d";
const USER: &str = "kwant-life-0a1b2c3d-spc_default";
const TOKEN: &str = "ntn_LifeTestToken0123456789";
/// The picked page, and one that isn't.
const PICKED: &str = "1f0a2b3c-4d5e-4f60-8a7b-9c0d1e2f3a4b";
const OTHER: &str = "2e1b3c4d-5e6f-4a70-9b8c-0d1e2f3a4b5c";

/// A fixture, with `{DAY}` as `day`.
fn fixture(name: &str) -> Value {
    let path = format!("{}/tests/fixtures/life_composio/{name}.json", env!("CARGO_MANIFEST_DIR"));
    serde_json::from_str(&std::fs::read_to_string(&path).unwrap().replace("{DAY}", &day())).unwrap()
}

fn day() -> String {
    (Utc::now() + Duration::days(14)).format("%Y-%m-%d").to_string()
}

// ---- A fake Notion ----

#[derive(Debug, Clone)]
struct Asked {
    /// `METHOD path?query`
    line: String,
    auth: String,
    version: String,
}

#[derive(Default)]
struct FakeNotion {
    asked: Vec<Asked>,
    /// Answer everything with a redirect to this address.
    redirect: Option<String>,
}

type Notion = Arc<Mutex<FakeNotion>>;

async fn notion_answer(State(f): State<Notion>, method: axum::http::Method, OriginalUri(uri): OriginalUri, h: HeaderMap) -> Response {
    let header = |n: &str| h.get(n).and_then(|v| v.to_str().ok()).unwrap_or_default().to_string();
    let mut f = f.lock().unwrap();
    f.asked.push(Asked { line: format!("{method} {uri}"), auth: header("authorization"), version: header("notion-version") });
    if let Some(to) = &f.redirect {
        return (StatusCode::FOUND, [(LOCATION, to.clone())]).into_response();
    }
    if header("authorization") != format!("Bearer {TOKEN}") {
        return (StatusCode::UNAUTHORIZED, Json(json!({"object": "error", "code": "unauthorized"}))).into_response();
    }
    let fx = fixture("notion_answers");
    // Any page's text is answered: only the client's own check keeps an unpicked page unread
    let body = match uri.path() {
        "/v1/users/me" => json!({"object": "user", "type": "bot"}),
        "/v1/search" => fx["search"].clone(),
        p if p.ends_with("/children") => fx["children"].clone(),
        p if p.starts_with("/v1/pages/") => fx["page"].clone(),
        _ => return StatusCode::NOT_FOUND.into_response(),
    };
    Json(body).into_response()
}

async fn fake_notion() -> (String, Notion) {
    let fake: Notion = Arc::default();
    let app = Router::new().fallback(notion_answer).with_state(fake.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    (url, fake)
}

/// What Notion was asked, and forgets it.
fn take_asked(f: &Notion) -> Vec<String> {
    std::mem::take(&mut f.lock().unwrap().asked).into_iter().map(|a| a.line).collect()
}

// ---- A model that finds the flight ----

struct StubCall {
    sent: Mutex<Vec<String>>,
}

#[async_trait::async_trait]
impl ModelCall for StubCall {
    async fn call(&self, _system: &str, prompt: &str, _pages: &[Page]) -> Result<Reply, CallError> {
        self.sent.lock().unwrap().push(prompt.to_string());
        let text = json!({"signals": [{"kind": "flight", "fields": {
            "from": {"value": "Lisbon", "quote": "from Lisbon"},
            "to": {"value": "Berlin", "quote": "to Berlin"},
            "depart_at": {"value": format!("{}T09:30", day()), "quote": format!("departs on {} at 09:30", day())},
            "booking_ref": {"value": "QX7PLM", "quote": "Booking reference QX7PLM"},
        }}]})
        .to_string();
        Ok(Reply { text, usage: Default::default(), cost_usd: None, ai_state: None, model: "stub".into() })
    }
}

// ---- kwant with both fakes ----

struct Kwant {
    app: Router,
    state: AppState,
    composio: Shared,
    notion: Notion,
    model: Arc<StubCall>,
    ctx: SyncCtx,
    _tmp: TempDir,
}

async fn kwant() -> Kwant {
    common::no_network_scans();
    let (composio_url, composio) = life_fake::start().await;
    let (notion_url, notion) = fake_notion().await;
    let tmp = tempdir().unwrap();
    let db = Database::init(tmp.path()).await.unwrap();
    let config = Config { data_dir: tmp.path().to_path_buf(), browser_cdp_url: Some("http://127.0.0.1:9".into()), ..Config::default() };
    let mut state =
        AppState::new(config.clone(), db, ToolRunner::new(tmp.path().join("workspace")), PermissionBroker::new(), LayaRouter::new(config.laya_url.clone()));
    state.composio_api = Arc::new(ComposioApi::new(&composio_url));
    state.notion_api = Arc::new(NotionApi::at(&notion_url).unwrap());
    state.db.set_setting(lc::INSTALL_SETTING, INSTALL).await.unwrap();
    let store: &dyn CredentialStore = state.credentials.as_ref();
    store.save(kwnt::life::VAULT_OWNER, lc::KEY_ORIGIN, lc::KEY_NAME, LIFE_KEY).await.unwrap();
    for app in ["notion", "gmail"] {
        composio.lock().unwrap().connected.insert((USER.into(), app.into()));
    }
    let model = Arc::new(StubCall { sent: Mutex::default() });
    let reader: Arc<dyn LifeReader> = reader_with(&state, model.clone());
    let ctx = SyncCtx { reader: Some(reader), ..SyncCtx::background() };
    Kwant { app: create_router(state.clone()), state, composio, notion, model, ctx, _tmp: tmp }
}

fn space() -> SpaceId {
    SpaceId::default_space()
}

async fn pool(k: &Kwant) -> sqlx::SqlitePool {
    let url = format!("sqlite://{}", k.state.config.data_dir.join("kwnt.db").display());
    sqlx::sqlite::SqlitePoolOptions::new().max_connections(1).connect(&url).await.unwrap()
}

/// The first column of every row of `sql`.
async fn column(k: &Kwant, sql: &str) -> Vec<String> {
    let p = pool(k).await;
    let rows: Vec<(String,)> = sqlx::query_as(sql).fetch_all(&p).await.unwrap();
    p.close().await;
    rows.into_iter().map(|(s,)| s).collect()
}

/// Adds a source through the route; its id.
async fn add(k: &Kwant, body: Value) -> String {
    let (s, v) = call(&k.app, "POST", "/api/life/sources", Some(body)).await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
    assert!(!v.to_string().contains(TOKEN), "the token is never answered");
    v["id"].as_str().unwrap().to_string()
}

async fn sync(k: &Kwant, id: &str) -> sources::Synced {
    let row = k.state.db.life_source(space().as_str(), id).await.unwrap().expect("the source");
    sources::sync(&k.state, &row, &k.ctx).await
}

/// What Life asked Composio to execute: (slug, arguments), in order.
fn executes(fake: &Shared) -> Vec<(String, Value)> {
    hits(fake)
        .into_iter()
        .filter(|s| s.method == "POST" && s.path.ends_with("/execute"))
        .map(|s| (s.body["tool_slug"].as_str().unwrap_or_default().to_string(), s.body["arguments"].clone()))
        .collect()
}

fn people_calls(k: &Kwant) -> Vec<Value> {
    executes(&k.composio).into_iter().filter(|(slug, _)| slug == google::GMAIL_PEOPLE).map(|(_, args)| args).collect()
}

/// Gmail with no mail, and two pages of contacts that say there is a third.
fn answer_contacts(k: &Kwant) {
    let fx = fixture("gmail_people_answers");
    let mut f = k.composio.lock().unwrap();
    f.answers.insert(google::GMAIL_LIST.into(), json!({"messages": []}));
    f.answers.insert(google::GMAIL_PEOPLE.into(), fx["first"].clone());
    f.answers.insert(format!("{}:page-2", google::GMAIL_PEOPLE), fx["second"].clone());
}

// ---- The five ----

/// §5.4: a page the person didn't pick is refused before any request, for both kinds, even when
/// the search answer or a picked page names it.
#[tokio::test]
async fn notion_reads_only_picked_pages() {
    let k = kwant().await;
    let fx = fixture("notion_answers");
    {
        let mut f = k.composio.lock().unwrap();
        f.answers.insert(notion::SEARCH.into(), fx["search"].clone());
        f.answers.insert(notion::PAGE_MARKDOWN.into(), fx["markdown"].clone());
    }

    // Quick connect: the picker shows pages (not databases); one is picked, dashes or not
    let (s, v) = call(&k.app, "GET", "/api/life/composio/notion/pages?q=trip", None).await;
    assert_eq!((s, &v), (StatusCode::OK, &json!({"pages": [{"id": PICKED, "title": "Trips"}, {"id": OTHER, "title": "Salary talks"}]})));
    let (s, v) = call(&k.app, "POST", "/api/life/sources", Some(json!({"kind": "composio_notion", "pages": []}))).await;
    assert_eq!((s, &v["error"]), (StatusCode::BAD_REQUEST, &json!("bad_config")), "{v}");
    let quick = add(&k, json!({"kind": "composio_notion", "pages": [PICKED.replace('-', "")]})).await;
    let synced = sync(&k, &quick).await;
    assert_eq!((synced.status, synced.signals, synced.events), ("ok", 1, 1), "{synced:?}");
    let reads: Vec<(String, Value)> = executes(&k.composio).into_iter().filter(|(slug, _)| slug != notion::SEARCH).collect();
    assert_eq!(reads, vec![(notion::PAGE_MARKDOWN.to_string(), json!({"page_id": PICKED}))]);

    // The same text again isn't sent to the model again
    assert_eq!(sync(&k, &quick).await.signals, 0);
    assert_eq!(k.model.sent.lock().unwrap().len(), 1);

    // Any other page, at the door itself: refused, and Composio isn't asked
    let before = hits(&k.composio).len();
    let default = space();
    let life = Life { api: k.state.composio_api.as_ref(), db: &k.state.db, key: LIFE_KEY, user: USER, space: default.as_str(), reads_cap: 100, now: Utc::now() };
    for slug in [notion::PAGE_MARKDOWN, notion::BLOCKS] {
        for page in [OTHER, "", "../users", PICKED.trim_end_matches('b')] {
            let refused = notion::read_page(&life, None, slug, page, &[PICKED.to_string()]).await;
            assert!(matches!(refused, Err(LifeComposioError::Refused)), "{slug} {page}");
        }
    }
    assert_eq!(hits(&k.composio).len(), before);

    // Token: the same rule. The token comes first, then the picker, then the pages
    let own = add(&k, json!({"kind": "notion_token", "token": TOKEN})).await;
    assert_eq!(take_asked(&k.notion), vec!["GET /v1/users/me"]);
    assert_eq!(sync(&k, &own).await.status, "ok");
    assert!(take_asked(&k.notion).is_empty(), "no page is picked yet");
    let (s, v) = call(&k.app, "GET", &format!("/api/life/notion/pages?source={own}&q=trip"), None).await;
    assert_eq!((s, v["pages"][0]["title"].as_str()), (StatusCode::OK, Some("Trips")), "{v}");
    let (s, v) = call(&k.app, "PATCH", &format!("/api/life/sources/{own}"), Some(json!({"pages": [PICKED]}))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(take_asked(&k.notion), vec!["POST /v1/search"]);
    let synced = sync(&k, &own).await;
    assert_eq!((synced.status, synced.signals, synced.events), ("ok", 1, 1), "{synced:?}");
    assert_eq!(take_asked(&k.notion), vec![format!("GET /v1/pages/{PICKED}"), format!("GET /v1/blocks/{PICKED}/children?page_size=100")]);
    assert_eq!(k.state.notion_api.page_text(TOKEN, OTHER, &[PICKED.to_string()]).await, Err(NotionFail::Refused));
    assert!(take_asked(&k.notion).is_empty());

    // The token is in the vault only; the titles of the picker are nowhere
    let stored = column(&k, "SELECT config || label || COALESCE(last_error, '') FROM life_sources").await.join("\n");
    assert!(!stored.contains(TOKEN) && !stored.contains("Salary talks"), "{stored}");

    // "Disconnect and forget": what they taught Life, and the token, are gone
    for id in [&quick, &own] {
        let (s, v) = call(&k.app, "DELETE", &format!("/api/life/sources/{id}?forget=true"), None).await;
        assert!(s.is_success(), "{v}");
        assert!(sources::secret_of(&k.state, id).await.unwrap().is_none());
    }
    assert!(column(&k, "SELECT id FROM life_signals").await.is_empty());
}

/// §5.3: the token client makes four requests on one host, and never follows a redirect.
#[tokio::test]
async fn notion_token_client_refuses_other_paths_and_hosts() {
    for host in ["https://api.notion.com.evil.example", "https://evil.example", "http://api.notion.com", "http://10.0.0.1", "https://127.0.0.1", "not a url"] {
        assert_eq!(NotionApi::at(host).err(), Some(NotionFail::Refused), "{host}");
    }
    assert!(NotionApi::at(notion::NOTION_HOST).is_ok());

    let (url, fake) = fake_notion().await;
    let api = NotionApi::at(&url).unwrap();
    let picked = [PICKED.to_string()];
    let refused: Vec<(Method, String)> = vec![
        (Method::GET, "/v1/users".into()),
        (Method::GET, "/v1/search".into()),
        (Method::POST, "/v1/pages".into()),
        (Method::PATCH, format!("/v1/pages/{PICKED}")),
        (Method::DELETE, format!("/v1/blocks/{PICKED}")),
        (Method::PATCH, format!("/v1/blocks/{PICKED}/children")),
        (Method::GET, format!("/v1/databases/{PICKED}")),
        (Method::GET, format!("/v1/pages/{OTHER}")),
        (Method::GET, format!("/v1/blocks/{OTHER}/children")),
        (Method::GET, format!("/v1/pages/{PICKED}/")),
        (Method::GET, format!("/v1/pages/{PICKED}?x=1")),
        (Method::GET, format!("/v1/pages/{PICKED}/../../users")),
        (Method::GET, "@evil.example/v1/users/me".into()),
        (Method::GET, "//evil.example/v1/users/me".into()),
        (Method::GET, "https://evil.example/v1/users/me".into()),
        (Method::GET, String::new()),
    ];
    for (method, path) in refused {
        assert_eq!(api.send(TOKEN, method.clone(), &path, &[], None, &picked).await, Err(NotionFail::Refused), "{method} {path}");
    }
    assert!(take_asked(&fake).is_empty(), "nothing was asked");

    // What it may ask carries the token and the pinned version
    api.check(TOKEN).await.unwrap();
    api.page_text(TOKEN, PICKED, &picked).await.unwrap();
    for a in &fake.lock().unwrap().asked {
        assert_eq!((a.auth.as_str(), a.version.as_str()), (format!("Bearer {TOKEN}").as_str(), notion::NOTION_VERSION), "{}", a.line);
    }
    assert_eq!(take_asked(&fake).len(), 3);
    assert_eq!(api.check("ntn_wrong").await, Err(NotionFail::Token));

    // A redirect isn't followed: the token goes nowhere else
    let (elsewhere, other) = fake_notion().await;
    fake.lock().unwrap().redirect = Some(format!("{elsewhere}/v1/users/me"));
    assert_eq!(api.check(TOKEN).await, Err(NotionFail::Refused));
    assert!(take_asked(&other).is_empty());
}

/// §3.3: a contact gives its name and birthday; no address, phone or birth year is kept.
#[tokio::test]
async fn gmail_people_store_name_and_birthday_only() {
    let k = kwant().await;
    answer_contacts(&k);
    let id = add(&k, json!({"kind": "composio_gmail"})).await;
    k.state.db.life_source_config_put(space().as_str(), &id, "people", &json!(true)).await.unwrap();
    let synced = sync(&k, &id).await;
    assert_eq!(synced.status, "ok", "{synced:?}");

    let rows = column(&k, "SELECT name || '|' || birthday || '|' || COALESCE(email, '-') || '|' || COALESCE(relation, '-') || '|' || origin || '|' || origin_source_id || '|' || origin_ref FROM life_people ORDER BY name").await;
    assert_eq!(rows, vec![format!("Mara Zeleni|03-09|-|-|contacts|{id}|otherContacts/c1"), format!("Tine Sever|11-30|-|-|contacts|{id}|otherContacts/c5")]);
    let kept = column(&k, "SELECT fields FROM life_signals").await;
    assert!(!kept.is_empty(), "the birthdays are signals");
    for no in ["mail.example", "+386", "1984"] {
        assert!(!kept.iter().any(|s| s.contains(no)), "{no}: {kept:?}");
    }

    // Two pages at most, names and birthdays only
    let calls = people_calls(&k);
    assert_eq!(calls.len(), google::PEOPLE_PAGES);
    assert!(calls.iter().all(|a| a["person_fields"] == "names,birthdays"), "{calls:?}");
    assert_eq!(calls[1]["page_token"], "page-2");

    // Once a day, not at every 4-hourly mail sync
    sync(&k, &id).await;
    assert_eq!(people_calls(&k).len(), google::PEOPLE_PAGES);

    // Removing Gmail removes what it brought (§8.3), and only that
    let (s, v) = call(&k.app, "POST", "/api/life/people", Some(json!({"name": "Own Entry", "birthday": "06-01"}))).await;
    assert!(s.is_success(), "{v}");
    let (s, v) = call(&k.app, "DELETE", &format!("/api/life/sources/{id}"), None).await;
    assert!(s.is_success(), "{v}");
    assert_eq!(column(&k, "SELECT name FROM life_people").await, vec!["Own Entry"]);
}

/// §3.3: nobody's contacts are read until the person says so, and saying no takes them out again.
#[tokio::test]
async fn gmail_people_off_by_default() {
    let k = kwant().await;
    answer_contacts(&k);
    let id = add(&k, json!({"kind": "composio_gmail"})).await;
    assert_eq!(sync(&k, &id).await.status, "ok");
    assert!(people_calls(&k).is_empty());
    assert!(column(&k, "SELECT name FROM life_people").await.is_empty());

    let (s, v) = call(&k.app, "PATCH", &format!("/api/life/sources/{id}"), Some(json!({"people": true}))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(sync(&k, &id).await.status, "ok");
    assert_eq!(column(&k, "SELECT name FROM life_people ORDER BY name").await, vec!["Mara Zeleni", "Tine Sever"]);

    let (s, v) = call(&k.app, "PATCH", &format!("/api/life/sources/{id}"), Some(json!({"people": false}))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert!(column(&k, "SELECT name FROM life_people").await.is_empty());
    let asked = people_calls(&k).len();
    assert_eq!(sync(&k, &id).await.status, "ok");
    assert_eq!(people_calls(&k).len(), asked);

    // It is Gmail's switch, and pages are Notion's
    for body in [json!({"pages": [PICKED]}), json!({}), json!({"people": true, "pages": [PICKED]})] {
        let (s, v) = call(&k.app, "PATCH", &format!("/api/life/sources/{id}"), Some(body)).await;
        assert_eq!((s, &v["error"]), (StatusCode::BAD_REQUEST, &json!("bad_config")), "{v}");
    }
}

/// §5.8: both Notion kinds are due a day after their last sync.
#[tokio::test]
async fn life_sources_due_lists_the_notion_kinds() {
    let k = kwant().await;
    let p = pool(&k).await;
    sqlx::query("INSERT INTO life_spaces (id, space_id, on_, updated_at) VALUES ('ls-1', ?, 1, ?)").bind(space().as_str()).bind(Utc::now()).execute(&p).await.unwrap();
    p.close().await;
    let now = Utc::now();
    for (id, kind, ago) in [
        ("quick_never", "composio_notion", None),
        ("quick_23h", "composio_notion", Some(23)),
        ("quick_25h", "composio_notion", Some(25)),
        ("token_never", "notion_token", None),
        ("token_23h", "notion_token", Some(23)),
        ("token_25h", "notion_token", Some(25)),
    ] {
        let row = LifeSourceRow {
            id: id.into(),
            space_id: space().as_str().to_string(),
            kind: kind.into(),
            label: id.into(),
            config: "{}".into(),
            enabled: true,
            etag: None,
            last_sync_at: None,
            last_status: None,
            last_error: None,
            created_at: now,
        };
        k.state.db.life_source_add(&row).await.unwrap();
        if let Some(h) = ago {
            k.state.db.life_source_synced(id, None, "ok", None, now - Duration::hours(h)).await.unwrap();
        }
    }
    let due: BTreeSet<String> = k.state.db.life_sources_due(now, 50).await.unwrap().into_iter().map(|r| r.id).collect();
    assert_eq!(due, ["quick_never", "quick_25h", "token_never", "token_25h"].iter().map(|s| s.to_string()).collect::<BTreeSet<String>>());
    let later = k.state.db.life_sources_due(now + Duration::hours(2), 50).await.unwrap();
    assert_eq!(later.len(), 6);
}
