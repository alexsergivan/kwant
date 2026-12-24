//! One browser page per job (0.9.3). Two jobs of one team, each in its own chat, get their own
//! pages in the team's browser: a sign-in the person is asked to do on one job's page holds only
//! that page, while the other job opens and acts on another site; both pages share the team's
//! sign-ins (cookies). A team keeps at most `MAX_JOB_PAGES_PER_TEAM` job pages (the least recently
//! used idle one makes room, never one a step holds) and an idle page is closed, never a held one.
//!
//! The browser parts run a real windowless Chrome, as the team's container browser (an external
//! DevTools endpoint, where a job page is a new page in the team's browser context) and in Local
//! mode (a new window of the person's Chrome). Skipped when no Chrome is installed.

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
    db::{human_steps::HumanStepPlace, models::{Kwant, NewKwant}, spaces::SpaceId, Database},
    router::LayaRouter,
    sandbox::{computer, BrowserController},
    server::{
        browser_pages::{self, job_page_key, MAX_JOB_PAGES_PER_TEAM},
        continuity::{SelfScope, TurnOrigin},
        create_router, mcp_runtime,
        routes::{get_or_create_browser_controller, PageRefusal, BROWSER_FULL, PAGES_FULL},
        AppState,
    },
    tools::ToolRunner,
};
use serde_json::{json, Value};
use std::{path::Path, time::Duration};
use tempfile::{tempdir, TempDir};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tower::ServiceExt;

/// A sign-in page that sets the site's cookie, and another site's page with a button over all of
/// it that sets its title when clicked.
async fn serve() -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            tokio::spawn(async move {
                let mut buf = [0u8; 4096];
                let n = stream.read(&mut buf).await.unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]).to_string();
                let (extra, page) = match req.split_whitespace().nth(1).unwrap_or("/") {
                    "/signin" => ("set-cookie: kwnt_session=signed-in; Max-Age=86400; Path=/\r\n", "<!doctype html><title>sign in</title>"),
                    "/other" => ("", "<!doctype html><title>other</title><body style=margin:0>\
                        <button onclick=\"document.title='clicked'\" style='position:fixed;inset:0'>Go</button></body>"),
                    _ => ("", "<!doctype html><title>plain</title>"),
                };
                let reply = format!("HTTP/1.1 200 OK\r\ncontent-type: text/html\r\n{extra}content-length: {}\r\nconnection: close\r\n\r\n{page}", page.len());
                let _ = stream.write_all(reply.as_bytes()).await;
            });
        }
    });
    format!("http://127.0.0.1:{port}")
}

async fn start_chrome(profile: &Path) -> Option<(String, ChromeGuard)> {
    if computer::local_chrome_path().is_none() {
        skip::skip_or_fail("Chrome or Chromium", skip::CHROME_FIX);
        return None;
    }
    let (endpoint, _) = computer::ensure_local_chrome(profile, true).await.expect("Chrome starts");
    Some((endpoint, ChromeGuard(profile.to_path_buf())))
}

/// kwnt whose bot browser is the container browser at `endpoint`.
async fn container_state(tmp: &TempDir, endpoint: String) -> AppState {
    std::env::set_var("KWNT_COMPUTER_MODE", "vm");
    let db = Database::init(tmp.path()).await.unwrap();
    let config = Config { data_dir: tmp.path().to_path_buf(), browser_cdp_url: Some(endpoint), ..Config::default() };
    AppState::new(config.clone(), db, ToolRunner::new(tmp.path().join("workspace")), PermissionBroker::new(), LayaRouter::new(config.laya_url))
}

async fn first_bot(state: &AppState) -> Kwant {
    state.db.list_kwants(&SpaceId::default_space()).await.unwrap().remove(0)
}

/// A turn of `bot` in its thread `thread`, on the team browser `team`; returns its tool token.
async fn turn_in_thread(state: &AppState, bot: &Kwant, turn_id: &str, thread: &str, team: &str) -> String {
    let scope = SelfScope {
        kwant_id: bot.id.clone(),
        kwant_name: bot.name.clone(),
        origin: Some(TurnOrigin { thread_id: Some(thread.into()), ..Default::default() }),
        cancel: Some(tokio_util::sync::CancellationToken::new()),
        turn_id: Some(turn_id.into()),
        sandbox_target: Some(team.into()),
        ..Default::default()
    };
    mcp_runtime::prepare_turn_with_self(state, bot, Some(turn_id.into()), None, Some(scope)).await.unwrap().1
}

/// Calls a self tool in the background, as the CLI would while the turn waits.
fn call(app: &Router, token: &str, name: &str, args: Value) -> tokio::task::JoinHandle<(String, bool)> {
    let (app, token, name) = (app.clone(), token.to_string(), name.to_string());
    tokio::spawn(async move {
        let body = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": name, "arguments": args}});
        let req = Request::builder()
            .method("POST")
            .uri("/api/mcp/self")
            .header("content-type", "application/json")
            .header("authorization", format!("Bearer {token}"))
            .body(Body::from(body.to_string()))
            .unwrap();
        let resp = app.oneshot(req).await.unwrap();
        let v: Value = serde_json::from_slice(&to_bytes(resp.into_body(), usize::MAX).await.unwrap()).unwrap();
        (v["result"]["content"][0]["text"].as_str().unwrap_or("").to_string(), v["result"]["isError"].as_bool().unwrap_or(false))
    })
}

/// A request to kwnt's API; the status and the JSON answer.
async fn request(app: &Router, method: &str, uri: &str, body: Option<Value>) -> (StatusCode, Value) {
    let mut req = Request::builder().method(method).uri(uri);
    if body.is_some() {
        req = req.header("content-type", "application/json");
    }
    let body = body.map_or_else(Body::empty, |b| Body::from(b.to_string()));
    let resp = app.clone().oneshot(req.body(body).unwrap()).await.unwrap();
    let status = resp.status();
    let bytes = to_bytes(resp.into_body(), usize::MAX).await.unwrap();
    (status, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
}

async fn eval(ctrl: &BrowserController, expression: &str) -> Value {
    let v = ctrl.send_cdp_command("Runtime.evaluate", json!({"expression": expression, "returnByValue": true})).await.unwrap();
    v["result"]["value"].clone()
}

/// The page's title, once it is `want` (or after 5 s).
async fn title_becomes(ctrl: &BrowserController, want: &str) -> String {
    let mut title = String::new();
    for _ in 0..50 {
        title = eval(ctrl, "document.title").await.as_str().unwrap_or_default().to_string();
        if title == want {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    title
}

async fn controller(state: &AppState, page: &str) -> BrowserController {
    state.browser_controllers.lock().await.get(page).cloned().unwrap_or_else(|| panic!("no controller for {page}"))
}

/// How many TCP connections on this host are `ESTABLISHED` to local port `port` (either side):
/// a page's own DevTools connection, plus one each for its download, site guard and popups tasks,
/// all to the same container browser port (#753).
async fn established_connections(port: u16) -> usize {
    let hex_port = format!("{port:04X}");
    let mut n = 0;
    for path in ["/proc/net/tcp", "/proc/net/tcp6"] {
        let Ok(text) = tokio::fs::read_to_string(path).await else { continue };
        for line in text.lines().skip(1) {
            let cols: Vec<&str> = line.split_whitespace().collect();
            let (Some(local), Some(remote), Some(st)) = (cols.get(1), cols.get(2), cols.get(3)) else { continue };
            let ends_in_port = |addr: &str| addr.rsplit_once(':').is_some_and(|(_, p)| p.eq_ignore_ascii_case(&hex_port));
            if *st == "01" && (ends_in_port(local) || ends_in_port(remote)) {
                n += 1;
            }
        }
    }
    n
}

/// [`established_connections`] once it holds still: the same count for half a second, read every
/// 50 ms, or the last count at 10 s. A page's download and popups connections come up in their own
/// tasks after the page opens, so a single read can miss them on a busy runner (31z).
async fn settled_connections(port: u16) -> usize {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    let mut last = established_connections(port).await;
    let mut steady = 0;
    while steady < 10 && tokio::time::Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(50)).await;
        let n = established_connections(port).await;
        steady = if n == last { steady + 1 } else { 0 };
        last = n;
    }
    last
}

/// Reads [`established_connections`] every 50 ms until it is at most `bound`, up to 10 s; returns
/// the last count. A closed page's sockets go in their own time (its tasks are aborted, then the
/// browser closes its ends), so one read right after the close can still see them (31z); a leaked
/// connection never goes, so it is still over `bound` at the deadline.
async fn connections_drop_to(port: u16, bound: usize) -> usize {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    loop {
        let n = established_connections(port).await;
        if n <= bound || tokio::time::Instant::now() >= deadline {
            return n;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

#[tokio::test]
async fn a_sign_in_on_one_jobs_page_holds_only_that_page_and_the_teams_sign_ins_are_shared() {
    let tmp = tempdir().unwrap();
    let Some((endpoint, _chrome)) = start_chrome(&tmp.path().join("chrome")).await else { return };
    let state = container_state(&tmp, endpoint).await;
    let app = create_router(state.clone());
    let base = serve().await;
    let bot = first_bot(&state).await;
    let team = bot.id.clone();
    let chat_a = state.db.create_thread(&bot.id, "TikTok", "chat", None, "user").await.unwrap().id;
    let chat_b = state.db.create_thread(&bot.id, "Google Flow", "chat", None, "user").await.unwrap().id;
    let page_a = job_page_key(&team, &bot.id, &chat_a).unwrap();
    let page_b = job_page_key(&team, &bot.id, &chat_b).unwrap();

    // Job A opens the sign-in page on its own page (the site sets its cookie) and asks the person
    let token_a = turn_in_thread(&state, &bot, "turn-a", &chat_a, &team).await;
    let (text, is_error) = call(&app, &token_a, "browser_open", json!({"url": format!("{base}/signin")})).await.unwrap();
    assert!(!is_error, "{text}");
    let ctrl_a = controller(&state, &page_a).await;
    assert_eq!(title_becomes(&ctrl_a, "sign in").await, "sign in");
    let waiting = call(&app, &token_a, "request_human_step", json!({"kind": "sign_in", "reason": "Sign in to the test site"}));
    let mut step = None;
    for _ in 0..100 {
        step = state.db.list_human_steps(Some("open"), None, None).await.unwrap().pop();
        if step.is_some() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let step = step.expect("a step was raised");
    assert_eq!(step.page(), Some(page_a.as_str()), "the step holds job A's page");
    assert_eq!(step.sandbox_target.as_deref(), Some(team.as_str()));
    let card = state.db.get_message(step.message_id.as_deref().unwrap()).await.unwrap().unwrap();
    let meta: Value = serde_json::from_str(card.meta.as_deref().unwrap()).unwrap();
    assert_eq!(meta["page_key"], json!(page_a), "the card points at the step's page");
    assert!(!waiting.is_finished(), "job A waits for the person");
    assert!(ctrl_a.is_held_for_person());

    // Job A's own browser calls are told to stop while the person signs in
    let a_route = format!("/api/sandbox/{team}/bot/{}/chat/{chat_a}", bot.id);
    let (status, body) = request(&app, "POST", &format!("{a_route}/navigate"), Some(json!({"url": format!("{base}/plain")}))).await;
    assert_eq!(status, StatusCode::CONFLICT);
    let held = body["error"].as_str().unwrap_or_default();
    assert!(held.starts_with("The browser is waiting on the person: a sign-in ") && held.contains("end your turn"), "{body}");

    // Job B, same team, other chat: opens another site and acts on it meanwhile
    let b_route = format!("/api/sandbox/{team}/bot/{}/chat/{chat_b}", bot.id);
    let (status, body) = request(&app, "POST", &format!("{b_route}/navigate"), Some(json!({"url": format!("{base}/other")}))).await;
    assert_eq!(status, StatusCode::OK, "job B isn't held by job A's sign-in: {body}");
    let ctrl_b = controller(&state, &page_b).await;
    assert_eq!(title_becomes(&ctrl_b, "other").await, "other");
    let (status, body) = request(&app, "POST", &format!("{b_route}/act"), Some(json!({"action": "click", "text": "Go"}))).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(title_becomes(&ctrl_b, "clicked").await, "clicked", "job B's click landed on its own page");
    assert_eq!(title_becomes(&ctrl_a, "sign in").await, "sign in", "job A's page is untouched");
    assert!(!kwnt::server::human_steps::browser_is_held(&state, &team).await, "the team page isn't held either");
    // Each page is shown, none is a background tab Chrome doesn't paint: the team page, opened
    // first, still answers screenshots and navigations (they hung, 502, before job pages got
    // windows of their own in VM mode)
    let (status, body) = request(&app, "POST", &format!("/api/sandbox/{team}/navigate"), Some(json!({"url": format!("{base}/plain")}))).await;
    assert_eq!(status, StatusCode::OK, "the team page answers: {body}");
    let ctrl_team = controller(&state, &team).await;
    for (page, ctrl) in [("team", &ctrl_team), ("A", &ctrl_a), ("B", &ctrl_b)] {
        assert_eq!(eval(ctrl, "document.visibilityState").await, json!("visible"), "{page}'s page is painted");
    }

    // The live view and the tab strip show job A's page while the person has a step there
    let (status, pages) = request(&app, "GET", &format!("/api/sandbox/{team}/pages"), None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(pages["live"], json!(page_a), "{pages}");
    assert_eq!(pages["max_job_pages"], json!(MAX_JOB_PAGES_PER_TEAM));
    let listed: Vec<&Value> = pages["pages"].as_array().unwrap().iter().filter(|p| p["job"] == true).collect();
    assert_eq!(listed.len(), 2, "{pages}");
    let a = listed.iter().find(|p| p["page"] == json!(page_a)).unwrap();
    assert_eq!((a["held"].clone(), a["kwant_id"].clone(), a["chat_id"].clone()), (json!(true), json!(bot.id), json!(chat_a)));
    let b = listed.iter().find(|p| p["page"] == json!(page_b)).unwrap();
    assert_eq!(b["held"], json!(false));
    assert!(b["url"].as_str().unwrap().ends_with("/other"), "{b}");

    // One browser context per team: job A's sign-in cookie is on job B's page too
    request(&app, "POST", &format!("{b_route}/navigate"), Some(json!({"url": format!("{base}/plain")}))).await;
    assert_eq!(title_becomes(&ctrl_b, "plain").await, "plain");
    assert_eq!(eval(&ctrl_b, "document.cookie").await, json!("kwnt_session=signed-in"), "sign-ins are shared by the team's pages");

    // The person presses Done: job A carries on on its own page
    let (status, _) = request(&app, "POST", &format!("/api/human-steps/{}/done", step.id), None).await;
    assert_eq!(status, StatusCode::OK);
    let (text, is_error) = tokio::time::timeout(Duration::from_secs(20), waiting).await.expect("job A resumes").unwrap();
    assert!(!is_error && text.contains("done"), "{text}");
    assert!(!ctrl_a.is_held_for_person());
    let (status, body) = request(&app, "POST", &format!("{a_route}/navigate"), Some(json!({"url": format!("{base}/plain")}))).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(title_becomes(&ctrl_a, "plain").await, "plain");
    assert_eq!(title_becomes(&ctrl_b, "plain").await, "plain");
}

/// Opens a job page for chat `chat` of team `team`.
async fn open_page(state: &AppState, team: &str, chat: &str) -> Option<BrowserController> {
    get_or_create_browser_controller(state, &job_page_key(team, "k", chat).unwrap()).await
}

/// An open step on `page` (as a bot's sign-in there would leave it); its id.
async fn hold(state: &AppState, team: &str, page: &str, turn: &str) -> String {
    let place = HumanStepPlace {
        kwant_id: "k".into(),
        turn_id: Some(turn.into()),
        sandbox_target: Some(team.into()),
        page_key: Some(page.into()),
        ..Default::default()
    };
    state.db.create_human_step_with_card(&place, "other", "a step", None, None, "bot", |_| None).await.unwrap().0.id
}

async fn open_pages(state: &AppState) -> Vec<String> {
    let mut pages: Vec<String> = state.browser_controllers.lock().await.keys().filter(|k| browser_pages::is_job_page(k)).cloned().collect();
    pages.sort();
    pages
}

#[tokio::test]
async fn a_team_keeps_at_most_four_job_pages_and_never_closes_a_held_one_to_make_room() {
    let tmp = tempdir().unwrap();
    let Some((endpoint, _chrome)) = start_chrome(&tmp.path().join("chrome")).await else { return };
    let state = container_state(&tmp, endpoint).await;
    let team = first_bot(&state).await.id;
    assert_eq!(MAX_JOB_PAGES_PER_TEAM, 4);
    let key = |c: &str| job_page_key(&team, "k", c).unwrap();
    for chat in ["c0", "c1", "c2", "c3"] {
        open_page(&state, &team, chat).await.expect("a job page opens");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    // c0 is the oldest but the person has a step there
    hold(&state, &team, &key("c0"), "t0").await;
    open_page(&state, &team, "c4").await.expect("a fifth job opens a page");
    assert_eq!(open_pages(&state).await, vec![key("c0"), key("c2"), key("c3"), key("c4")], "the oldest idle page made room");
    assert_eq!(state.browser_service.job_pages(&team).await.len(), MAX_JOB_PAGES_PER_TEAM);

    // Using a page again keeps it: c2 is used, so c3 is now the oldest idle one
    open_page(&state, &team, "c2").await.unwrap();
    open_page(&state, &team, "c5").await.unwrap();
    assert_eq!(open_pages(&state).await, vec![key("c0"), key("c2"), key("c4"), key("c5")]);

    // Every page held: no room, and none is closed
    for (chat, turn) in [("c2", "t2"), ("c4", "t4"), ("c5", "t5")] {
        hold(&state, &team, &key(chat), turn).await;
    }
    assert!(open_page(&state, &team, "c6").await.is_none(), "no page is closed while its step is open");
    assert_eq!(open_pages(&state).await, vec![key("c0"), key("c2"), key("c4"), key("c5")]);
    // The team page is never counted, and still opens
    assert!(get_or_create_browser_controller(&state, &team).await.is_some());
}

#[tokio::test]
async fn an_idle_job_page_is_closed_but_never_one_with_an_open_step() {
    let tmp = tempdir().unwrap();
    let Some((endpoint, _chrome)) = start_chrome(&tmp.path().join("chrome")).await else { return };
    let state = container_state(&tmp, endpoint).await;
    let team = first_bot(&state).await.id;
    let key = |c: &str| job_page_key(&team, "k", c).unwrap();
    open_page(&state, &team, "idle").await.unwrap();
    open_page(&state, &team, "held").await.unwrap();
    get_or_create_browser_controller(&state, &team).await.unwrap();
    hold(&state, &team, &key("held"), "t").await;

    assert_eq!(browser_pages::sweep_idle(&state, browser_pages::JOB_PAGE_IDLE).await, 0, "pages just used stay open");
    assert_eq!(browser_pages::sweep_idle(&state, Duration::ZERO).await, 1);
    assert_eq!(open_pages(&state).await, vec![key("held")], "the held page stays");
    assert!(state.browser_controllers.lock().await.contains_key(&team), "the team page is never swept");
    assert_eq!(state.browser_service.job_pages(&team).await.len(), 1);

    // A closed job page opens again on its next use
    open_page(&state, &team, "idle").await.expect("reopens");
    assert_eq!(open_pages(&state).await, vec![key("held"), key("idle")]);
}

/// A turn of bot `k` running in chat `chat` on `team`'s browser, until the guard drops.
fn running_turn(state: &AppState, team: &str, chat: &str) -> impl Drop {
    let scope = SelfScope {
        kwant_id: "k".into(),
        origin: Some(TurnOrigin { thread_id: Some(chat.into()), ..Default::default() }),
        sandbox_target: Some(team.into()),
        ..Default::default()
    };
    state.human_steps.track_turn(team, scope)
}

/// A job waiting minutes between two browser calls (a render) is the least recently used page,
/// but while its turn runs neither the cap nor the idle sweep closes it; once the turn ends both do.
#[tokio::test]
async fn a_page_whose_job_still_has_a_turn_running_is_never_closed() {
    let tmp = tempdir().unwrap();
    let Some((endpoint, _chrome)) = start_chrome(&tmp.path().join("chrome")).await else { return };
    let state = container_state(&tmp, endpoint).await;
    let team = first_bot(&state).await.id;
    let key = |c: &str| job_page_key(&team, "k", c).unwrap();

    // The cap: "busy" is the oldest page, its turn still runs, so the next oldest makes room
    let turn = running_turn(&state, &team, "busy");
    for chat in ["busy", "c1", "c2", "c3"] {
        open_page(&state, &team, chat).await.expect("a job page opens");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    open_page(&state, &team, "c4").await.expect("a fifth job opens a page");
    assert_eq!(open_pages(&state).await, vec![key("busy"), key("c2"), key("c3"), key("c4")], "the running job's page is kept");
    // The turn ends: its page is now the oldest one that can close
    drop(turn);
    open_page(&state, &team, "c5").await.unwrap();
    assert_eq!(open_pages(&state).await, vec![key("c2"), key("c3"), key("c4"), key("c5")], "closed by the cap once its turn ended");

    // The idle sweep: a running job's page stays however long it was unused
    let turn = running_turn(&state, &team, "busy");
    open_page(&state, &team, "busy").await.unwrap();
    assert_eq!(browser_pages::sweep_idle(&state, Duration::ZERO).await, 3, "the other jobs' idle pages close");
    assert_eq!(open_pages(&state).await, vec![key("busy")]);
    drop(turn);
    assert_eq!(browser_pages::sweep_idle(&state, Duration::ZERO).await, 1, "closed once its turn ended");
    assert!(open_pages(&state).await.is_empty());
}

/// Every job page held: a fifth job's bot call waits for a page to free up, gets one as soon as
/// a step ends, and when none frees up in time is told plainly that the pages are in use (not
/// that the browser is broken), through the HTTP route and the bot's browser tool alike.
#[tokio::test]
async fn a_job_that_finds_every_page_in_use_waits_for_one_then_is_told_plainly() {
    let tmp = tempdir().unwrap();
    let Some((endpoint, _chrome)) = start_chrome(&tmp.path().join("chrome")).await else { return };
    let state = container_state(&tmp, endpoint).await;
    let app = create_router(state.clone());
    let base = serve().await;
    let bot = first_bot(&state).await;
    let team = bot.id.clone();
    let key = |c: &str| job_page_key(&team, "k", c).unwrap();
    let mut steps = Vec::new();
    for chat in ["c0", "c1", "c2", "c3"] {
        open_page(&state, &team, chat).await.expect("a job page opens");
        steps.push(hold(&state, &team, &key(chat), chat).await);
    }
    let navigate = format!("/api/sandbox/{}/navigate", key("c4").replace('#', "%23"));
    let body = json!({"url": format!("{base}/plain")});

    // No page frees up in time: a clear 503, after the wait
    state.job_pages.set_wait(Duration::from_millis(1500));
    let started = std::time::Instant::now();
    let (status, v) = request(&app, "POST", &navigate, Some(body.clone())).await;
    assert!(started.elapsed() >= Duration::from_millis(1400), "it waited for a page first");
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(v["code"], PAGES_FULL);
    assert_eq!(v["error"], browser_pages::pages_full_message());
    assert!(v["error"].as_str().unwrap().contains("nothing is wrong with the browser"));
    assert_eq!(open_pages(&state).await.len(), MAX_JOB_PAGES_PER_TEAM, "nothing was closed");
    assert!(state.browser_service.job_pages(&team).await.iter().all(|(k, _)| *k != key("c4")), "the refused page isn't counted");

    // The bot's own browser tool says the same
    let token = turn_in_thread(&state, &bot, "turn-9", "t9", &team).await;
    let (text, is_error) = call(&app, &token, "browser_open", json!({"url": format!("{base}/plain")})).await.unwrap();
    assert!(is_error);
    assert_eq!(text, browser_pages::pages_full_message());

    // A step ends while the call waits: the page that freed up makes room, and the call goes on
    state.job_pages.set_wait(Duration::from_secs(20));
    let waiting = {
        let (app, navigate, body) = (app.clone(), navigate.clone(), body.clone());
        tokio::spawn(async move { request(&app, "POST", &navigate, Some(body)).await })
    };
    tokio::time::sleep(Duration::from_millis(1200)).await;
    assert!(!waiting.is_finished(), "still waiting while every page is held");
    assert!(state.db.close_human_step(&steps[0], "done").await.unwrap());
    let (status, v) = tokio::time::timeout(Duration::from_secs(10), waiting).await.expect("answers soon after").unwrap();
    assert_eq!(status, StatusCode::OK, "{v}");
    assert_eq!(open_pages(&state).await, vec![key("c1"), key("c2"), key("c3"), key("c4")], "the freed page made room");
}

/// Six jobs opening pages at the same moment never leave more than four open: making room and
/// opening are one step per team.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn jobs_opening_pages_at_once_never_pass_the_cap() {
    let tmp = tempdir().unwrap();
    let Some((endpoint, _chrome)) = start_chrome(&tmp.path().join("chrome")).await else { return };
    let state = container_state(&tmp, endpoint.clone()).await;
    let team = first_bot(&state).await.id;
    get_or_create_browser_controller(&state, &team).await.expect("the team page opens");
    let page_targets = || async {
        let targets: Value = reqwest::get(format!("{endpoint}/json/list")).await.unwrap().json().await.unwrap();
        targets.as_array().unwrap().iter().filter(|t| t["type"] == "page").count()
    };
    let before = page_targets().await;
    let opens: Vec<_> = (0..6)
        .map(|i| {
            let (state, team) = (state.clone(), team.clone());
            tokio::spawn(async move { open_page(&state, &team, &format!("j{i}")).await.is_some() })
        })
        .collect();
    for open in opens {
        assert!(open.await.unwrap(), "each job gets a page (an older idle one makes room)");
    }
    assert_eq!(open_pages(&state).await.len(), MAX_JOB_PAGES_PER_TEAM);
    assert_eq!(state.browser_service.job_pages(&team).await.len(), MAX_JOB_PAGES_PER_TEAM);
    assert_eq!(page_targets().await, before + MAX_JOB_PAGES_PER_TEAM, "four job pages in the browser, the others closed");
}

/// 31b: the browser's pages, across every team, stay under the container's process budget. A job
/// opening a page that would pass it first closes the least recently used idle job page of any
/// team (never a team page, a held one, or one in use); when nothing can close, the job is told
/// plainly the browser is full, through the HTTP route and the bot's browser tool alike, instead
/// of Chrome failing to start the page's processes.
#[tokio::test]
async fn a_page_past_the_browsers_process_budget_closes_the_oldest_idle_job_page_of_any_team() {
    let tmp = tempdir().unwrap();
    let Some((endpoint, _chrome)) = start_chrome(&tmp.path().join("chrome")).await else { return };
    let state = container_state(&tmp, endpoint).await;
    let app = create_router(state.clone());
    let bot = first_bot(&state).await;
    // two teams: each bot is a sandbox target with its own browser context
    let b = state.db.list_kwants(&SpaceId::default_space()).await.unwrap().remove(1).id;
    let a = bot.id.clone();
    assert_ne!(a, b);
    let key = |team: &str, c: &str| job_page_key(team, "k", c).unwrap();
    // Room for one team's page at full price (the one about to open, never discounted - see
    // `pids_added`) plus one blanked team page, plus two job pages: a never-navigated team page
    // (browser-full) is at about:blank from the moment it's created, so both `a`'s and `b`'s team
    // pages price at BLANKED_TEAM_PAGE_PIDS here, not the full TEAM_PAGE_PIDS. Tight enough that
    // b1 opens (26+20+40+20=106, at budget) but the third job page (b2) doesn't (112 > 106),
    // forcing team a's idle job page to close first.
    state.job_pages.set_page_budget(
        browser_pages::BLANKED_TEAM_PAGE_PIDS
            + browser_pages::JOB_PAGE_PIDS
            + browser_pages::TEAM_PAGE_PIDS
            + browser_pages::JOB_PAGE_PIDS,
    );
    open_page(&state, &a, "a1").await.expect("a job page opens, with its team's page");
    tokio::time::sleep(Duration::from_millis(20)).await;
    open_page(&state, &b, "b1").await.expect("another team's job page opens");
    tokio::time::sleep(Duration::from_millis(20)).await;
    let mut both = vec![key(&a, "a1"), key(&b, "b1")];
    both.sort();
    assert_eq!(open_pages(&state).await, both);

    // A third job page would pass the budget: the oldest idle job page closes, though it's
    // another team's, and well under that team's own cap of four
    open_page(&state, &b, "b2").await.expect("a third job page opens");
    assert_eq!(open_pages(&state).await, vec![key(&b, "b1"), key(&b, "b2")], "team a's idle page made room");
    // A job page's team page is the browser service's (its context), not a kwant controller:
    // check it where the budget counts it, as a live page in the browser
    let team_pages_kept = || async {
        let live: Vec<String> = state.browser_service.live_pages().await.into_iter().map(|(k, _, _)| k).collect();
        live.contains(&a) && live.contains(&b)
    };
    assert!(team_pages_kept().await, "team pages are never closed to make room");

    // Every job page held: nothing closes, and the job is told the browser is full
    hold(&state, &b, &key(&b, "b1"), "t1").await;
    hold(&state, &b, &key(&b, "b2"), "t2").await;
    let refused = kwnt::server::routes::open_page(&state, &key(&a, "a2"), Duration::from_millis(300)).await;
    assert_eq!(refused.err(), Some(PageRefusal::BrowserFull));
    state.job_pages.set_wait(Duration::from_millis(300));
    state.job_pages.set_browser_full_retry_window(Duration::from_millis(500));
    let navigate = format!("/api/sandbox/{}/navigate", key(&a, "a3").replace('#', "%23"));
    let (status, v) = request(&app, "POST", &navigate, Some(json!({"url": "about:blank"}))).await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(v["code"], BROWSER_FULL);
    assert_eq!(v["error"], browser_pages::browser_full_message());
    let token = turn_in_thread(&state, &bot, "turn-9", "t9", &a).await;
    let (text, is_error) = call(&app, &token, "browser_open", json!({"url": "about:blank"})).await.unwrap();
    assert!(is_error);
    assert_eq!(text, browser_pages::browser_full_message());
    assert_eq!(open_pages(&state).await, vec![key(&b, "b1"), key(&b, "b2")], "nothing was closed");
    assert!(team_pages_kept().await, "nor a team page");
    assert!(state.browser_service.job_pages(&a).await.is_empty(), "the refused pages aren't counted");
}

/// The repro for #753: before the fix, closing a job page never dropped its controller from
/// [`kwnt::sandbox::service::BrowserService`]'s own cache, so its DevTools, download and popups
/// connections to the container browser outlived the page and piled up, one finished job at a
/// time, forever. With the fix, closing a page drops its connections with it.
#[tokio::test]
async fn finished_jobs_dont_leave_their_browser_connections_behind() {
    let tmp = tempdir().unwrap();
    let Some((endpoint, _chrome)) = start_chrome(&tmp.path().join("chrome")).await else { return };
    let port: u16 = endpoint.rsplit(':').next().unwrap().parse().unwrap();
    let state = container_state(&tmp, endpoint).await;
    let team = first_bot(&state).await.id;
    let base = serve().await;

    get_or_create_browser_controller(&state, &team).await.expect("the team page opens");
    let before = settled_connections(port).await;

    // Ten jobs, one after another, each opening its own page (its own DevTools connection, plus
    // a download and a popups connection started the same way a live job's would be) and then
    // closed the way a finished job's page is: never held, never watched.
    for i in 0..10 {
        let chat = format!("c{i}");
        let ctrl = open_page(&state, &team, &chat).await.expect("a job page opens");
        ctrl.navigate(&format!("{base}/plain")).await.unwrap();
        assert_eq!(title_becomes(&ctrl, "plain").await, "plain");
        browser_pages::close_page(&state, &job_page_key(&team, "k", &chat).unwrap()).await;
    }
    let after = connections_drop_to(port, before + 3).await;
    assert!(
        after <= before + 3,
        "ten finished jobs left the browser with {after} connections 10 s after the last closed, started with {before}: \
         closing a page should drop its connections, not add to them forever"
    );
}

/// 31z: a page closed while its job still holds its controller (as the #753 repro above does,
/// and a bot's call in flight would) lets go of every connection once the job lets go of it. The
/// browser ends the page's own connections at once; its download task then went back to retrying
/// the closed page every 3 s forever, never seeing its job gone, and its copy of the controller
/// kept the popups watcher's browser connection open with it: one connection and one task left
/// behind for good, the 14-for-10 flake in CI.
#[tokio::test]
async fn a_page_closed_while_its_job_holds_it_drops_its_connections_once_the_job_lets_go() {
    let tmp = tempdir().unwrap();
    let Some((endpoint, _chrome)) = start_chrome(&tmp.path().join("chrome")).await else { return };
    let port: u16 = endpoint.rsplit(':').next().unwrap().parse().unwrap();
    let state = container_state(&tmp, endpoint).await;
    let team = first_bot(&state).await.id;
    let base = serve().await;
    get_or_create_browser_controller(&state, &team).await.expect("the team page opens");
    let before = settled_connections(port).await;

    let ctrl = open_page(&state, &team, "c").await.expect("a job page opens");
    ctrl.navigate(&format!("{base}/plain")).await.unwrap();
    assert_eq!(title_becomes(&ctrl, "plain").await, "plain");
    browser_pages::close_page(&state, &job_page_key(&team, "k", "c").unwrap()).await;
    // The browser closes the page's own two connections (its DevTools and download ones) while
    // the job still holds it; only the popups watcher's browser connection is left
    let closing = connections_drop_to(port, before + 2).await;
    assert!(closing <= before + 2, "the closed page's own connections stay open: {closing}, started with {before}");
    // and the download task sees its connection end before the job lets go
    tokio::time::sleep(Duration::from_millis(500)).await;

    drop(ctrl);
    let after = connections_drop_to(port, before).await;
    assert!(after <= before, "a closed page left {after} connections behind after its job let go, started with {before}");
}

/// An idle page's connections close; one that's watched (a live view open on it) or held (a step
/// open for the person) never does, even past the same idle time.
#[tokio::test]
async fn an_idle_pages_connections_close_but_never_one_watched_or_held() {
    let tmp = tempdir().unwrap();
    let Some((endpoint, _chrome)) = start_chrome(&tmp.path().join("chrome")).await else { return };
    let state = container_state(&tmp, endpoint).await;
    let team = first_bot(&state).await.id;
    let key = |c: &str| job_page_key(&team, "k", c).unwrap();
    open_page(&state, &team, "idle").await.unwrap();
    open_page(&state, &team, "held").await.unwrap();
    let watched = open_page(&state, &team, "watched").await.unwrap();
    hold(&state, &team, &key("held"), "t").await;
    let _watching = watched.watch();

    assert_eq!(browser_pages::close_idle_connections(&state, Duration::ZERO).await, 1);
    let cached = state.browser_controllers.lock().await;
    assert!(!cached.contains_key(&key("idle")), "the idle page's connections are gone");
    assert!(cached.contains_key(&key("held")), "a page held for the person keeps its connections");
    assert!(cached.contains_key(&key("watched")), "a watched page keeps its connections");
}

/// Closing a page's connections keeps the page itself, its place, and its sign-in; the next use
/// reconnects lazily to the very same page, not a fresh one.
#[tokio::test]
async fn closing_a_pages_connections_keeps_its_sign_in_and_reconnects_the_same_page() {
    let tmp = tempdir().unwrap();
    let Some((endpoint, _chrome)) = start_chrome(&tmp.path().join("chrome")).await else { return };
    let state = container_state(&tmp, endpoint).await;
    let team = first_bot(&state).await.id;
    let key = job_page_key(&team, "k", "c").unwrap();
    let base = serve().await;
    let ctrl = open_page(&state, &team, "c").await.unwrap();
    ctrl.navigate(&format!("{base}/signin")).await.unwrap();
    assert_eq!(title_becomes(&ctrl, "sign in").await, "sign in");

    assert_eq!(browser_pages::close_idle_connections(&state, Duration::ZERO).await, 1);
    assert!(!state.browser_controllers.lock().await.contains_key(&key), "its connections are gone from the cache");

    let ctrl2 = open_page(&state, &team, "c").await.expect("its next use reconnects");
    assert_eq!(eval(&ctrl2, "document.cookie").await, json!("kwnt_session=signed-in"), "its sign-in survived");
    assert_eq!(eval(&ctrl2, "document.title").await, json!("sign in"), "the same page, not a fresh one");
}

#[tokio::test]
async fn in_local_mode_a_job_page_is_a_window_of_the_same_chrome_with_its_sign_ins() {
    if computer::local_chrome_path().is_none() {
        skip::skip_or_fail("Chrome or Chromium", skip::CHROME_FIX);
        return;
    }
    let tmp = tempdir().unwrap();
    let db = Database::init(tmp.path()).await.unwrap();
    db.set_setting(computer::SETTING_KEY, "local").await.unwrap();
    let config = Config { data_dir: tmp.path().to_path_buf(), ..Config::default() };
    let state = AppState::new(config.clone(), db, ToolRunner::new(tmp.path().join("workspace")), PermissionBroker::new(), LayaRouter::new(config.laya_url.clone()));
    let _chrome = ChromeGuard(tmp.path().join("local-chrome"));
    let base = serve().await;
    let team = first_bot(&state).await.id;
    let a = open_page(&state, &team, "a").await.expect("local Chrome job page");
    let b = open_page(&state, &team, "b").await.expect("a second job page");
    a.navigate(&format!("{base}/signin")).await.unwrap();
    b.navigate(&format!("{base}/other")).await.unwrap();
    assert_eq!(title_becomes(&a, "sign in").await, "sign in");
    assert_eq!(title_becomes(&b, "other").await, "other", "each job has its own page");
    assert_eq!(eval(&b, "document.cookie").await, json!("kwnt_session=signed-in"), "the same Chrome, so the same sign-ins");
}

/// A fresh kwant whose own id is a sandbox target (its own browser context), so the budget tests
/// below can open as many team pages as the live incident did without hitting any one team's own
/// [`MAX_JOB_PAGES_PER_TEAM`] cap.
async fn new_team(state: &AppState, name: &str) -> String {
    state
        .db
        .create_kwant(
            &SpaceId::default_space(),
            &NewKwant {
                name: name.into(),
                title: name.into(),
                persona_prompt: String::new(),
                soul: String::new(),
                avatar_sprite: String::new(),
                driver_type: "api".into(),
                preferred_model: "auto".into(),
            },
        )
        .await
        .unwrap()
        .id
}

/// browser-full: the live case (Dec 14-16) that the estimate-only budget test above doesn't cover:
/// eight teams' panels sat idle, long past [`browser_pages::IDLE_BLANK`], never blanked away, each
/// still charged its full new-context price by the estimate - so a ninth team's very first job
/// page was refused as "browser full" though the container held nowhere near its real limit (312
/// of 512, pids=312). Asking the container for real now shows there's room, and nothing needs to
/// close.
#[tokio::test]
async fn a_new_teams_job_page_opens_when_the_real_pid_count_shows_room_the_estimate_would_have_refused() {
    let tmp = tempdir().unwrap();
    let Some((endpoint, _chrome)) = start_chrome(&tmp.path().join("chrome")).await else { return };
    let state = container_state(&tmp, endpoint).await;
    let mut teams = Vec::new();
    for i in 0..8 {
        let team = new_team(&state, &format!("idle-team-{i}")).await;
        get_or_create_browser_controller(&state, &team).await.expect("a team page opens");
        state.browser_service.set_page_used_at(&team, browser_pages::IDLE_BLANK + Duration::from_secs(60));
        teams.push(team);
    }
    // Set before team 0's own job page opens: that open calls make_browser_room too, and without
    // the override yet in force it reads the real count as unavailable (this harness's browser is
    // an external CDP endpoint) and falls back to the estimate - already over its default 328
    // budget (8 team pages at 320 + this job page at 20 = 340) - closing one of the other seven
    // idle team pages right here, before the test ever reaches its own assertions.
    state.job_pages.set_real_pids(Some(312));
    open_page(&state, &teams[0], "c0").await.expect("one of the eight teams also has a job page open");

    // The estimate would refuse: 8 team pages (320) + 1 job page (20) + the new job's own page and
    // context (60) = 400, over the default budget of 328. The real count (312) plus the same 60
    // (372) is well under the real budget (512 - 64 = 448).
    let ninth = new_team(&state, "ninth-team").await;
    let page = open_page(&state, &ninth, "c0").await;
    assert!(
        page.is_some(),
        "the real process count leaves room for a new team's page, though the stale estimate would have refused it"
    );

    let live: Vec<String> = state.browser_service.live_pages().await.into_iter().map(|(k, _, _)| k).collect();
    for team in &teams {
        assert!(live.contains(team), "an idle team page is never closed when the real count already shows room");
    }
    assert!(live.contains(&job_page_key(&teams[0], "k", "c0").unwrap()), "nor the job page");
}

/// browser-full: when the container's real count can't be read (no managed container in this
/// harness, or `docker` not answering), the estimate is still the fallback - but now a team idle
/// past [`browser_pages::IDLE_BLANK`] gives way too, least recently used first, the same as an
/// idle job page always did; one with an open step or a live view never does.
#[tokio::test]
async fn an_idle_team_page_past_idle_blank_closes_to_make_room_when_the_real_count_cant_be_read() {
    let tmp = tempdir().unwrap();
    let Some((endpoint, _chrome)) = start_chrome(&tmp.path().join("chrome")).await else { return };
    let state = container_state(&tmp, endpoint).await;
    let mut teams = Vec::new();
    for i in 0..8 {
        let team = new_team(&state, &format!("team-{i}")).await;
        get_or_create_browser_controller(&state, &team).await.expect("a team page opens");
        teams.push(team);
    }
    // team6 and team7 are the oldest (the LRU order the sweep would try first), but one is held
    // for the person and the other is watched; team0..team5 are younger but plainly closable.
    for (i, ago) in [(6, 500), (7, 450), (0, 400), (1, 350), (2, 300), (3, 250), (4, 200), (5, 150)] {
        state.browser_service.set_page_used_at(&teams[i], browser_pages::IDLE_BLANK + Duration::from_secs(ago));
    }
    let held_team = teams[6].clone();
    let watched_team = teams[7].clone();
    hold(&state, &held_team, &held_team, "turn-held").await;
    let watched_ctrl = get_or_create_browser_controller(&state, &watched_team).await.unwrap();
    let _watching = watched_ctrl.watch();

    state.job_pages.set_real_pids(None); // the container can't be read
    // Room for the two kept team pages (held, watched), priced as blanked like every other
    // never-navigated team page here, plus the new job's own page and context (never discounted -
    // see `pids_added`). Tight enough that five closes aren't quite enough (8x26+60=268; after
    // five, 3x26+60=138 > 112) and a sixth is needed (2x26+60=112, exactly at budget).
    state.job_pages.set_page_budget(
        2 * browser_pages::BLANKED_TEAM_PAGE_PIDS + browser_pages::JOB_PAGE_PIDS + browser_pages::TEAM_PAGE_PIDS,
    );
    let ninth = new_team(&state, "ninth-team").await;
    let page = open_page(&state, &ninth, "c0").await;
    assert!(page.is_some(), "an idle team page makes room, the same as an idle job page always did");

    let live: Vec<String> = state.browser_service.live_pages().await.into_iter().map(|(k, _, _)| k).collect();
    for (i, team) in teams.iter().take(6).enumerate() {
        assert!(!live.contains(team), "idle team {i} should have closed to make room");
    }
    assert!(live.contains(&held_team), "a team page with an open step is kept");
    assert!(live.contains(&watched_team), "a team page with a live view is kept");
}

/// browser-full follow-up (Dec 17): Oleks hit this live - a job's page (a podcast upload) sat
/// open and idle once its turn ended, a few other teams' panels sat idle and blanked, and then a
/// new team's job hit the browser's process budget; kwant's bot invented "close a finished job's
/// page in the side panel and say continue" instead of closing it itself. `closable` never
/// required a job page to be idle any length of time - only that no step holds it and no turn
/// still runs in its chat - so the finished job's page is already room `make_browser_room` can
/// take on its own; this proves it does, before any already-blanked team page needs to give way,
/// whether the container's real process count can be read (this test) or not (the next one).
#[tokio::test]
async fn a_finished_jobs_idle_page_closes_to_make_room_when_the_real_count_can_be_read() {
    let tmp = tempdir().unwrap();
    let Some((endpoint, _chrome)) = start_chrome(&tmp.path().join("chrome")).await else { return };
    let state = container_state(&tmp, endpoint).await;

    // The job whose turn just ended: its page sits open, untouched - nothing holds it and no
    // turn runs in its chat anymore, the same as a finished upload left in the side panel.
    let busy_team = new_team(&state, "podcast-team").await;
    let turn = running_turn(&state, &busy_team, "upload");
    open_page(&state, &busy_team, "upload").await.expect("the finished job's page opens");
    drop(turn);
    let busy_key = job_page_key(&busy_team, "k", "upload").unwrap();
    // The oldest pages, so `make_browser_room` tries them first: closing the job page alone must
    // be enough. Its team's own context page needs backdating too - without it, the context page's
    // `at` is only ever set lazily (the first `open_pages` call, i.e. this one), in whatever order
    // the sessions map happens to iterate, which could tie it with (or put it after) the idle
    // teams' pages and make this test flaky.
    state.browser_service.set_page_used_at(&busy_key, Duration::from_secs(600));
    state.browser_service.set_page_used_at(&busy_team, Duration::from_secs(600));

    // A few other teams' panels, idle and blanked, same as the live incident - they have room to
    // spare and must never be touched to make this room.
    let mut idle_teams = Vec::new();
    for i in 0..3 {
        let team = new_team(&state, &format!("idle-team-{i}")).await;
        let ctrl = get_or_create_browser_controller(&state, &team).await.expect("a team page opens");
        ctrl.blank().await.unwrap();
        idle_teams.push(team);
    }

    // Just over the real budget with the finished job's page open (448 - 60 + 1 = 389); closing
    // it (credited at JOB_PAGE_PIDS = 20) brings it to exactly budget (409 <= 448).
    state.job_pages.set_real_pids(Some(browser_pages::REAL_PIDS_BUDGET - 60 + 1));

    let tenth = new_team(&state, "new-team").await;
    let page = open_page(&state, &tenth, "c0").await;
    assert!(page.is_some(), "the finished job's idle page makes room - nothing refused, nobody told to close anything");

    let live: Vec<String> = state.browser_service.live_pages().await.into_iter().map(|(k, _, _)| k).collect();
    assert!(!live.contains(&busy_key), "the finished job's page closed to make room");
    for team in &idle_teams {
        assert!(live.contains(team), "the already-blanked team pages were never touched - the finished job's page alone was enough");
    }
}

/// [`a_finished_jobs_idle_page_closes_to_make_room_when_the_real_count_can_be_read`], but the
/// container's real process count can't be read (kwant.jumpin.games, where Oleks hit this live)
/// and the estimate is the fallback.
#[tokio::test]
async fn a_finished_jobs_idle_page_closes_to_make_room_when_the_real_count_cant_be_read() {
    let tmp = tempdir().unwrap();
    let Some((endpoint, _chrome)) = start_chrome(&tmp.path().join("chrome")).await else { return };
    let state = container_state(&tmp, endpoint).await;

    let busy_team = new_team(&state, "podcast-team").await;
    let turn = running_turn(&state, &busy_team, "upload");
    open_page(&state, &busy_team, "upload").await.expect("the finished job's page opens");
    drop(turn);
    let busy_key = job_page_key(&busy_team, "k", "upload").unwrap();
    // Backdate the team's own context page too - see the sibling test above for why.
    state.browser_service.set_page_used_at(&busy_key, Duration::from_secs(600));
    state.browser_service.set_page_used_at(&busy_team, Duration::from_secs(600));

    let mut idle_teams = Vec::new();
    for i in 0..2 {
        let team = new_team(&state, &format!("idle-team-{i}")).await;
        let ctrl = get_or_create_browser_controller(&state, &team).await.expect("a team page opens");
        ctrl.blank().await.unwrap();
        idle_teams.push(team);
    }

    state.job_pages.set_real_pids(None); // the container can't be read
    // The finished job's own team page was created to host it and never navigated, so it prices
    // as blanked too (26), same as the two idle teams': three blanked team pages (26 each) plus
    // the finished job's page (20) plus the new job's own page and context (60): 158. Budget 138
    // is exactly what's left once just the finished job's page (20) closes - the loop stops right
    // there, before it would ever need to touch the idle teams' pages.
    state.job_pages.set_page_budget(
        3 * browser_pages::BLANKED_TEAM_PAGE_PIDS + browser_pages::TEAM_PAGE_PIDS + browser_pages::JOB_PAGE_PIDS,
    );

    let tenth = new_team(&state, "new-team").await;
    let page = open_page(&state, &tenth, "c0").await;
    assert!(page.is_some(), "the finished job's idle page makes room - nothing refused, nobody told to close anything");

    let live: Vec<String> = state.browser_service.live_pages().await.into_iter().map(|(k, _, _)| k).collect();
    assert!(!live.contains(&busy_key), "the finished job's page closed to make room");
    for team in &idle_teams {
        assert!(live.contains(team), "the already-blanked team pages were never touched - the finished job's page alone was enough");
    }
}

/// browser-full: when the real count is near the limit and nothing can close (the one job page is
/// held, and the only team page old enough to even consider is too young to count as idle), the
/// job is still refused plainly, the same as before this fix.
#[tokio::test]
async fn still_refuses_when_the_real_count_is_near_the_limit_and_nothing_can_close() {
    let tmp = tempdir().unwrap();
    let Some((endpoint, _chrome)) = start_chrome(&tmp.path().join("chrome")).await else { return };
    let state = container_state(&tmp, endpoint).await;
    let team = new_team(&state, "busy-team").await;
    get_or_create_browser_controller(&state, &team).await.expect("its team page opens");
    let held_key = job_page_key(&team, "k", "c0").unwrap();
    open_page(&state, &team, "c0").await.expect("its one job page opens");
    hold(&state, &team, &held_key, "turn-held").await;

    // near BROWSER_PIDS_LIMIT (512) - PIDS_HEADROOM (64) = 448
    state.job_pages.set_real_pids(Some(480));
    let other = new_team(&state, "other-team").await;
    let key = job_page_key(&other, "k", "c0").unwrap();
    let refused = kwnt::server::routes::open_page(&state, &key, Duration::ZERO).await;
    assert_eq!(
        refused.err(),
        Some(PageRefusal::BrowserFull),
        "the held job page can't close, and the first team's own page is too young to count as idle: nothing can make room"
    );

    state.job_pages.set_wait(Duration::from_millis(300));
    state.job_pages.set_browser_full_retry_window(Duration::from_millis(500));
    let app = create_router(state.clone());
    let navigate = format!("/api/sandbox/{}/navigate", key.replace('#', "%23"));
    let (status, v) = request(&app, "POST", &navigate, Some(json!({"url": "about:blank"}))).await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(v["code"], BROWSER_FULL);
    assert_eq!(v["error"], browser_pages::browser_full_message());
}

/// browser-open-real-pids-every-time (Rigel's N1 on #2294): opening a page in a nearly empty
/// browser no longer waits on the container's real count (a `docker stats` read, 1.15 s measured,
/// under the lock every team's page open waits on). A new team's first job page and its second
/// one open with no read at all.
#[tokio::test]
async fn a_page_in_a_nearly_empty_browser_opens_without_reading_the_real_count() {
    let tmp = tempdir().unwrap();
    let Some((endpoint, _chrome)) = start_chrome(&tmp.path().join("chrome")).await else { return };
    let state = container_state(&tmp, endpoint).await;
    // Connect first: with no connection kwant doesn't know what's open, and reads the real count
    // (a_full_browser_kwant_lost_its_connection_to_still_reads_the_real_count_and_refuses)
    state.browser_service.close_orphans().await;
    let team = new_team(&state, "first-team").await;
    let before = state.job_pages.real_pids_reads();
    open_page(&state, &team, "c0").await.expect("the browser's first job page opens");
    open_page(&state, &team, "c1").await.expect("and its team's second one");
    assert_eq!(
        state.job_pages.real_pids_reads() - before,
        0,
        "a nearly empty browser (idle 120 + 40 + 20 + 20 = 200 of the 224 the read starts at) never asks docker"
    );
}

/// browser-open-real-pids-every-time: once the browser priced in full is about half full, a new
/// page still reads the real count, exactly once, and is still refused when that count is over
/// the real budget and nothing can close (the #2294 behaviour, unchanged).
#[tokio::test]
async fn a_page_in_a_half_full_browser_still_reads_the_real_count_once_and_is_refused_when_over() {
    let tmp = tempdir().unwrap();
    let Some((endpoint, _chrome)) = start_chrome(&tmp.path().join("chrome")).await else { return };
    let state = container_state(&tmp, endpoint).await;
    for name in ["held-a", "held-b"] {
        let team = new_team(&state, name).await;
        let held_key = job_page_key(&team, "k", "c0").unwrap();
        open_page(&state, &team, "c0").await.expect("its one job page opens");
        hold(&state, &team, &held_key, "turn-held").await;
    }
    // idle 120 + two teams' pages (2 x 60) + the new team's page and context (60) = 300, past the
    // 224 the read starts at; the real count is over its budget (480 + 60 > 448)
    state.job_pages.set_real_pids(Some(480));
    let other = new_team(&state, "other-team").await;
    let key = job_page_key(&other, "k", "c0").unwrap();
    let before = state.job_pages.real_pids_reads();
    let refused = kwnt::server::routes::open_page(&state, &key, Duration::ZERO).await;
    assert_eq!(refused.err(), Some(PageRefusal::BrowserFull), "both job pages are held and their team pages have them open: nothing can make room");
    assert_eq!(state.job_pages.real_pids_reads() - before, 1, "a browser past half its budget still reads the real count, once");
}

/// browser-open-real-pids-every-time (B1, from Rigel's QA on #2546): with no connection to the
/// browser (a command failed, or kwant crashed and started again beside its running container),
/// kwant doesn't know which pages are open. That must not pass for a nearly empty browser: the
/// real count is still read, once, and a full browser still refuses the page.
#[tokio::test]
async fn a_full_browser_kwant_lost_its_connection_to_still_reads_the_real_count_and_refuses() {
    let tmp = tempdir().unwrap();
    let Some((endpoint, _chrome)) = start_chrome(&tmp.path().join("chrome")).await else { return };
    let state = container_state(&tmp, endpoint).await;
    for name in ["held-a", "held-b"] {
        let team = new_team(&state, name).await;
        let held_key = job_page_key(&team, "k", "c0").unwrap();
        open_page(&state, &team, "c0").await.expect("its one job page opens");
        hold(&state, &team, &held_key, "turn-held").await;
    }
    let other = new_team(&state, "other-team").await;
    let key = job_page_key(&other, "k", "c0").unwrap();

    state.browser_service.drop_cached_connection().await;
    state.job_pages.set_real_pids(Some(480)); // 480 + 60 > 448
    let before = state.job_pages.real_pids_reads();
    let refused = kwnt::server::routes::open_page(&state, &key, Duration::ZERO).await;
    assert_eq!(refused.err(), Some(PageRefusal::BrowserFull), "an unknown page list is not an empty browser: the real count refuses the page");
    assert_eq!(state.job_pages.real_pids_reads() - before, 1, "with no connection the real count is read, once");
}

/// browser-full follow-up (Dec 17): a call that finds the browser full keeps retrying by itself,
/// with backoff, instead of giving up the moment its first wait for room runs out - so a page
/// that frees up a little later (here, a step on another team's held page ending) still lets the
/// call through with no refusal at all, the same as it already could for a team's own page cap
/// ([`a_job_that_finds_every_page_in_use_waits_for_one_then_is_told_plainly`]).
#[tokio::test]
async fn a_browser_thats_full_is_retried_by_itself_until_room_frees_up() {
    let tmp = tempdir().unwrap();
    let Some((endpoint, _chrome)) = start_chrome(&tmp.path().join("chrome")).await else { return };
    let state = container_state(&tmp, endpoint).await;
    let team = new_team(&state, "full-team").await;
    let held_key = job_page_key(&team, "k", "busy").unwrap();
    open_page(&state, &team, "busy").await.expect("the one job page opens");
    let step = hold(&state, &team, &held_key, "turn-busy").await;

    // Nothing can close while "busy" is held: just over the real budget for a new team's page.
    state.job_pages.set_real_pids(Some(browser_pages::REAL_PIDS_BUDGET - 60 + 1));
    state.job_pages.set_wait(Duration::from_millis(200));
    state.job_pages.set_browser_full_retry_window(Duration::from_secs(5));

    let other = new_team(&state, "other-team").await;
    let key = job_page_key(&other, "k", "c0").unwrap();
    let waiting = {
        let state = state.clone();
        tokio::spawn(async move { kwnt::server::routes::open_page_steady(&state, &key, state.job_pages.wait()).await })
    };
    tokio::time::sleep(Duration::from_millis(600)).await;
    assert!(!waiting.is_finished(), "it keeps retrying by itself instead of giving up the moment the first wait runs out");

    // The held page frees up: the next retry picks it up, and the call goes through on its own
    assert!(state.db.close_human_step(&step, "done").await.unwrap());
    let result = tokio::time::timeout(Duration::from_secs(5), waiting).await.expect("answers soon after freeing up").unwrap();
    assert!(result.is_ok(), "the browser being full resolved itself; the job was never told to close anything or say \"continue\"");
}

/// browser-full (B1, from Rigel's QA on #2294): a kwant restart keeps the browser container and
/// its pages running, but a fresh `AppState`'s `rested` and `page_use` maps start empty. Before
/// this fix, a team page blanked by the run before the restart then counted its full
/// [`browser_pages::TEAM_PAGE_PIDS`] again (the estimate only trusted *this* run's `rested` map) -
/// exactly kwant.jumpin.games's case, which runs an external browser (`real_pids` always `None`)
/// and restarts on every release. Now a page the browser itself reports at about:blank counts at
/// [`browser_pages::BLANKED_TEAM_PAGE_PIDS`]: 8 x 26 + 60 = 268, under the default budget of 328,
/// so a ninth team's first job page opens without closing anything.
#[tokio::test]
async fn a_restart_still_counts_a_blanked_team_page_as_blanked_not_at_full_price() {
    let tmp = tempdir().unwrap();
    let Some((endpoint, _chrome)) = start_chrome(&tmp.path().join("chrome")).await else { return };
    let mut teams = Vec::new();
    {
        let state = container_state(&tmp, endpoint.clone()).await;
        for i in 0..8 {
            let team = new_team(&state, &format!("restart-team-{i}")).await;
            let ctrl = get_or_create_browser_controller(&state, &team).await.expect("a team page opens");
            ctrl.blank().await.expect("the page blanks");
            teams.push(team);
        }
    } // the old AppState (and its in-memory `rested`/`page_use`) is dropped here, as a restart would drop them

    // A fresh AppState over the same data folder and the same running Chrome: the 8 team pages are
    // still open and still blanked, reloaded from `browser-sessions.json`, but this run has never
    // seen or rested any of them itself.
    let state = container_state(&tmp, endpoint.clone()).await;
    // Reconcile against the browser now, the way startup does (serve.rs's `spawn_own_jobs`):
    // without this, `live_pages()` sees an unconnected service (empty) until something else
    // connects it, and the very first `make_browser_room` call below would see no open pages at
    // all - not the restart case this test means to cover.
    state.browser_service.close_orphans().await;
    state.job_pages.set_real_pids(None); // no managed container in this harness, same as an external browser
    let ninth = new_team(&state, "ninth-restart-team").await;
    let page = open_page(&state, &ninth, "c0").await;
    assert!(
        page.is_some(),
        "8 blanked team pages correctly priced (8 x {} + 60 = {}) fit the default budget ({}) with nothing to close",
        browser_pages::BLANKED_TEAM_PAGE_PIDS,
        8 * browser_pages::BLANKED_TEAM_PAGE_PIDS + 60,
        browser_pages::PAGE_PID_BUDGET,
    );
    let live: Vec<String> = state.browser_service.live_pages().await.into_iter().map(|(k, _, _)| k).collect();
    for team in &teams {
        assert!(live.contains(team), "a blanked team page priced correctly after a restart needs no closing");
    }
}

/// browser-full (B1, from Rigel's QA on #2294): enough blanked team pages after a restart still
/// push the (corrected) estimate over budget: 11 x 26 + 60 = 346 > 328. None of these 11 pages is
/// idle past [`browser_pages::IDLE_BLANK`] by this fresh run's clock - it only just started - so
/// before this fix nothing could give way (a kept page's idle clock restarts at "first seen" by the
/// new run) and the next team's job page would be refused outright. Now a page the browser reports
/// at about:blank gives way without waiting out that clock: the least recently used one closes.
#[tokio::test]
async fn a_restarts_blanked_team_pages_close_without_waiting_out_idle_blank() {
    let tmp = tempdir().unwrap();
    let Some((endpoint, _chrome)) = start_chrome(&tmp.path().join("chrome")).await else { return };
    let mut teams = Vec::new();
    {
        let state = container_state(&tmp, endpoint.clone()).await;
        for i in 0..11 {
            let team = new_team(&state, &format!("full-restart-team-{i}")).await;
            let ctrl = get_or_create_browser_controller(&state, &team).await.expect("a team page opens");
            ctrl.blank().await.expect("the page blanks");
            teams.push(team);
        }
    } // the old AppState (and its in-memory `rested`/`page_use`) is dropped here, as a restart would drop them

    let state = container_state(&tmp, endpoint.clone()).await;
    // Reconcile against the browser now, the way startup does: see the comment in
    // a_restart_still_counts_a_blanked_team_page_as_blanked_not_at_full_price above.
    state.browser_service.close_orphans().await;
    state.job_pages.set_real_pids(None); // no managed container in this harness, same as an external browser
    // Oldest first: team 0 is the one the sweep should try first, though this run has seen none of
    // them longer than a moment ago.
    for (i, ago) in [500, 450, 400, 350, 300, 250, 200, 150, 100, 50, 10].into_iter().enumerate() {
        state.browser_service.set_page_used_at(&teams[i], Duration::from_secs(ago));
    }
    let twelfth = new_team(&state, "twelfth-restart-team").await;
    let page = open_page(&state, &twelfth, "c0").await;
    assert!(page.is_some(), "the least recently used blanked team page closes to make room, with no wait for IDLE_BLANK");
    let live: Vec<String> = state.browser_service.live_pages().await.into_iter().map(|(k, _, _)| k).collect();
    assert!(!live.contains(&teams[0]), "the oldest blanked team page closed, though this run just started");
    for team in &teams[1..] {
        assert!(live.contains(team), "every other blanked team page stays open");
    }
}

/// browser-full (B3, from Rigel's QA on #2294): when the container's real process count is read as
/// over budget, closing idle pages must actually bring it back under. Before this fix `real` was
/// read once and never credited for what closing freed, so the loop closed every closable page and
/// still refused, though the real count would have had room after just one close.
#[tokio::test]
async fn closing_one_idle_page_is_credited_against_a_real_count_thats_over_budget() {
    let tmp = tempdir().unwrap();
    let Some((endpoint, _chrome)) = start_chrome(&tmp.path().join("chrome")).await else { return };
    let state = container_state(&tmp, endpoint).await;
    let team = new_team(&state, "credit-team").await;
    open_page(&state, &team, "c0").await.expect("a job page opens, with its team's page");
    tokio::time::sleep(Duration::from_millis(20)).await;
    open_page(&state, &team, "c1").await.expect("a second job page opens");
    tokio::time::sleep(Duration::from_millis(20)).await;
    open_page(&state, &team, "c2").await.expect("a third job page opens");

    // A fixed reading, as `docker stats` gives one, that closing a page doesn't update on its own:
    // near BROWSER_PIDS_LIMIT (512) - PIDS_HEADROOM (64) = 448.
    state.job_pages.set_real_pids(Some(400));
    let other = new_team(&state, "credit-other-team").await;
    let key = job_page_key(&other, "k", "c0").unwrap();
    let opened = kwnt::server::routes::open_page(&state, &key, Duration::ZERO).await;
    assert!(
        opened.is_ok(),
        "closing the oldest idle page frees enough (400 - 20 + 60 = 440 <= 448), though the stale real \
         reading alone (400 + 60 = 460) still looks over budget"
    );
    let mut remaining = vec![job_page_key(&team, "k", "c1").unwrap(), job_page_key(&team, "k", "c2").unwrap(), key];
    remaining.sort();
    assert_eq!(open_pages(&state).await, remaining, "only the oldest idle page closed to make room; the other two stayed open");
}
