//! pa12 L6 (autonomy/pocket-apps/pa12/L6/brief.md, plan.md section 5): the limits and caps of a
//! made pocket, one test per row of section 5's table that L6 owns or relies on: 60 guests at
//! most; one bucket per pocket (60 a second, burst 120) beside each guest's own, for the guests
//! together, and a lane of the host's own (10 a second, burst 20: made-host-lane, pa12 R2 DS1);
//! a fair share of that bucket per guest key while it is low (made-guest-share, pa12 R2 DS2);
//! 3,000 rows per pocket; a 512 KB kit state (409 `full`, nothing saved); and one
//! viewer's view of at most 64 KB, a list of at most its newest 200 rows, with true counts.
//!
//! The buckets are tested on the limiter with a fixed clock, so no test depends on how fast CI
//! runs; the HTTP tests empty a pocket's bucket (or its host lane) with a clock 30 s ahead, which
//! keeps it empty for the request that follows.

use axum::{
    body::{to_bytes, Body},
    extract::ConnectInfo,
    http::{HeaderMap, Request, StatusCode},
    Router,
};
use kwnt::{
    broker::PermissionBroker,
    config::Config,
    db::Database,
    pocket::{
        self, guest,
        kits::{Kit, KitCtx, KitError, Player, Viewer},
        limits::{Limits, BIG_SCREEN_KEY, HOST_ACTIONS_BURST, HOST_ACTIONS_PER_SEC, POCKET_ACTIONS_BURST, POCKET_ACTIONS_PER_SEC, POCKET_BUSY, SHARE_LOW},
        listener,
        made::{
            dry_run,
            spec::{MAX_POCKET_ROWS, MAX_STATE_BYTES, MAX_VIEW_BYTES, MAX_VIEW_ROWS, ROWS_FULL, STATE_FULL},
            Made,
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
use std::time::{Duration, Instant};
use tempfile::{tempdir, TempDir};
use tower::ServiceExt;

const TOKEN: &str = "test-api-token-0123456789";
const LOCAL: &str = "127.0.0.1:50000";
const GHOST: &str = "pocket.example.net";

struct T {
    main: Router,
    guest: Router,
    state: AppState,
    _tmp: TempDir,
}

/// `pocket_apps=on`, and `pocket_make` as given.
async fn setup(make: bool) -> T {
    let tmp = tempdir().unwrap();
    let data = tmp.path().join("data");
    let db = Database::init(&data).await.unwrap();
    let config = Config { data_dir: data.clone(), pocket_port: Some(0), browser_cdp_url: Some("http://127.0.0.1:9".into()), ..Config::default() };
    let mut state = AppState::new(config.clone(), db, ToolRunner::new(data.join("workspace")), PermissionBroker::new(), LayaRouter::new(config.laya_url.clone()));
    state.api_token = Arc::new(ApiToken::for_tests(TOKEN, Require::Auto, config.port));
    state.db.set_setting(pocket::SETTING, "on").await.unwrap();
    if make {
        state.db.set_setting(pocket::MAKE_SETTING, "on").await.unwrap();
    }
    listener::reconcile(&state).await;
    T { main: create_router(state.clone()), guest: guest::router(state.clone()), state, _tmp: tmp }
}

struct Res {
    status: StatusCode,
    headers: HeaderMap,
    body: Value,
}

#[derive(Default, Clone)]
struct Req<'a> {
    cookie: Option<(String, String)>,
    bearer: Option<&'a str>,
    ip: Option<String>,
    local: bool,
}

async fn send(app: &Router, method: &str, uri: &str, body: Option<Value>, r: &Req<'_>) -> Res {
    let host = if r.local { "127.0.0.1:8799" } else { GHOST };
    let mut req = Request::builder().method(method).uri(uri).header("host", host).header("content-type", "application/json");
    if let Some((k, v)) = &r.cookie {
        req = req.header("cookie", format!("{k}={v}"));
    }
    if let Some(b) = r.bearer {
        req = req.header("authorization", format!("Bearer {b}"));
    }
    if let Some(ip) = &r.ip {
        req = req.header("x-forwarded-for", ip.as_str());
    }
    let mut req = req.body(body.map(|b| Body::from(b.to_string())).unwrap_or_else(Body::empty)).unwrap();
    if r.local {
        req.extensions_mut().insert(ConnectInfo(LOCAL.parse::<SocketAddr>().unwrap()));
    }
    let resp = app.clone().oneshot(req).await.unwrap();
    let status = resp.status();
    let headers = resp.headers().clone();
    let bytes = to_bytes(resp.into_body(), usize::MAX).await.unwrap();
    Res { status, headers, body: serde_json::from_slice(&bytes).unwrap_or_else(|_| Value::String(String::from_utf8_lossy(&bytes).into())) }
}

fn local() -> Req<'static> {
    Req { local: true, ..Default::default() }
}

fn guest_req(code: &str, key: &str) -> Req<'static> {
    Req { cookie: Some((guest::guest_cookie(code), key.to_string())), ..Default::default() }
}

fn host_req(key: &str) -> Req<'_> {
    Req { bearer: Some(key), ..Default::default() }
}

async fn make(t: &T, spec: Value) -> Res {
    send(&t.main, "POST", "/api/pockets", Some(json!({ "kit": "made", "spec": spec })), &local()).await
}

/// A made pocket: (code, host key).
async fn made(t: &T, spec: Value) -> (String, String) {
    let r = make(t, spec).await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.body);
    (r.body["pocket"]["code"].as_str().unwrap().to_string(), r.body["host_key"].as_str().unwrap().to_string())
}

static NEXT_IP: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(1);

/// (player id, guest key); each guest from its own address.
async fn joined(t: &T, code: &str, name: &str) -> (String, String) {
    let n = NEXT_IP.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let ip = format!("198.51.{}.{}", (n >> 8) & 255, n & 255);
    let r = send(&t.guest, "POST", &format!("/api/pocket/{code}/join"), Some(json!({ "name": name })), &Req { ip: Some(ip), ..Default::default() }).await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.body);
    let cookie = guest::guest_cookie(code);
    let key = r.headers.get_all("set-cookie").iter().filter_map(|v| v.to_str().ok()).find_map(|c| c.split(';').next()?.strip_prefix(&format!("{cookie}=")).map(str::to_string));
    (r.body["me"]["id"].as_str().unwrap().to_string(), key.unwrap())
}


async fn act(t: &T, code: &str, key: &str, name: &str, body: Value) -> Res {
    send(&t.guest, "POST", &format!("/api/pocket/{code}/action"), Some(json!({ "name": name, "body": body })), &guest_req(code, key)).await
}

async fn host_act(t: &T, code: &str, host: &str, name: &str, body: Value) -> Res {
    send(&t.guest, "POST", &format!("/api/pocket/{code}/host/action"), Some(json!({ "name": name, "body": body })), &host_req(host)).await
}

async fn host_view(t: &T, code: &str, host: &str) -> Value {
    let r = send(&t.guest, "GET", &format!("/api/pocket/{code}/host/state"), None, &host_req(host)).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    r.body["view"].clone()
}

/// Empties `code`'s pocket bucket with a clock 30 s ahead: a request now finds no token (time
/// never runs backwards in a bucket), however slow the machine.
fn empty_bucket(t: &T, code: &str) {
    let later = Instant::now() + Duration::from_secs(30);
    for _ in 0..(POCKET_ACTIONS_BURST as usize + 1) {
        t.state.pocket.limits.pocket_action_at(code, later);
    }
}

/// Empties `code`'s host lane the same way.
fn empty_host_lane(t: &T, code: &str) {
    let later = Instant::now() + Duration::from_secs(30);
    for _ in 0..(HOST_ACTIONS_BURST as usize + 1) {
        t.state.pocket.limits.host_action_at(code, later);
    }
}

fn small_spec() -> Value {
    json!({
        "format": "made/1",
        "title": "Book swap",
        "collections": {
            "shelf": { "read": "everyone", "write": "guest_many", "max_per_guest": 50, "fields": { "title": { "type": "text", "max": 60 } } }
        }
    })
}

/// Distinct plain names: "Guest aa", "Guest ab", ...
fn name(i: usize) -> String {
    format!("Guest {}{}", (b'a' + (i / 26) as u8) as char, (b'a' + (i % 26) as u8) as char)
}

/// Plan section 5, guests: 1..=60, no raise in v1. The 61st join is a 409 `full`.
#[tokio::test]
async fn the_61st_guest_is_refused() {
    let t = setup(true).await;
    let (code, _) = made(&t, small_spec()).await;
    for i in 0..60 {
        joined(&t, &code, &name(i)).await;
    }
    let n = NEXT_IP.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let ip = format!("203.0.{}.{}", (n >> 8) & 255, n & 255);
    let r = send(&t.guest, "POST", &format!("/api/pocket/{code}/join"), Some(json!({ "name": name(60) })), &Req { ip: Some(ip), ..Default::default() }).await;
    assert_eq!((r.status, r.body["error"].as_str(), r.body["max_players"].as_u64()), (StatusCode::CONFLICT, Some("full"), Some(60)), "{}", r.body);
}

/// Plan section 5, actions per pocket (G7): 60 guests each sending 10 a second (their own limit,
/// never hit here) get the pocket's burst of 120 and then 60 a second all together, not 600.
/// Driven on the limiter in the order the server checks: the guest's bucket, then the pocket's.
#[test]
fn the_pocket_bucket_holds_60_guests_at_10_a_second_to_60_a_second() {
    assert_eq!((POCKET_ACTIONS_BURST, POCKET_ACTIONS_PER_SEC), (120.0, 60.0));
    let l = Limits::default();
    let t0 = Instant::now();
    let mut per_second = [0usize; 10];
    // every guest sends one action every 100 ms for 10 s, guest g at +g ms in each slot
    for slot in 0..100u64 {
        for g in 0..60u64 {
            let now = t0 + Duration::from_millis(slot * 100 + g);
            let guest = format!("g{g}");
            assert!(l.action_at("A", &guest, now), "10 a second is within each guest's own limit");
            if l.pocket_action_at("A", now) {
                per_second[(slot / 10) as usize] += 1;
            }
        }
    }
    let total: usize = per_second.iter().sum();
    // 120 at once, then 60 a second for the ~9.96 s that follow: 717
    assert!((700..=725).contains(&total), "600 tries a second become about 60 a second: {total} in 10 s ({per_second:?})");
    assert!((170..=185).contains(&per_second[0]), "the first second: the burst of 120 plus about 60: {per_second:?}");
    for (s, n) in per_second.iter().enumerate().skip(1) {
        assert!((58..=62).contains(n), "second {s}: about 60, got {n} ({per_second:?})");
    }
    // Per pocket: another pocket has its own bucket
    let later = t0 + Duration::from_millis(9_999);
    let left = (0..10).filter(|_| l.pocket_action_at("A", later)).count();
    assert!(left <= 3, "A is all but spent: {left} left");
    assert!((0..120).all(|_| l.pocket_action_at("B", later)) && !l.pocket_action_at("B", later), "B has its own 120");
    // One guest alone (L4's round-2 lesson) meets its own 10 long before the pocket's 120
    let l = Limits::default();
    let sent: Vec<bool> = (0..14u64).map(|i| l.action_at("C", "ana", t0 + Duration::from_millis(i * 5)) && l.pocket_action_at("C", t0 + Duration::from_millis(i * 5))).collect();
    assert_eq!(sent.iter().filter(|ok| **ok).count(), 10, "{sent:?}");
    assert!(l.pocket_action_at("C", t0 + Duration::from_millis(70)), "the pocket still has tokens");
}

/// The server makes every guest action of a made pocket take from the pocket bucket, with the
/// per-guest limit's 429 `slow_down` but its own sentence (the room is busy); nothing refused is
/// saved. The host (its link and the person's card) is in its own lane, so a room that has spent
/// the bucket still leaves the host in control. Another made pocket, and any other kit's pocket,
/// is not held back by it.
#[tokio::test]
async fn a_made_pocket_out_of_actions_says_slow_down_to_guests_and_the_host_keeps_its_own_lane() {
    let t = setup(true).await;
    let (code, host) = made(&t, small_spec()).await;
    let (other, _) = made(&t, small_spec()).await;
    let (_, ana) = joined(&t, &code, "Ana").await;
    let (_, ben) = joined(&t, &other, "Ben").await;

    let r = act(&t, &code, &ana, "put", json!({ "collection": "shelf", "values": { "title": "Emma" } })).await;
    assert_eq!(r.status, StatusCode::OK, "a full bucket lets it through: {}", r.body);

    empty_bucket(&t, &code);
    let r = act(&t, &code, &ana, "put", json!({ "collection": "shelf", "values": { "title": "Ulysses" } })).await;
    assert_eq!((r.status, r.body["error"].as_str(), r.body["message"].as_str()), (StatusCode::TOO_MANY_REQUESTS, Some("slow_down"), Some(POCKET_BUSY)), "{}", r.body);
    assert_eq!(POCKET_BUSY, "Lots of taps at once. Try again in a moment.");
    // The guests' bucket is still empty: the host's put and the person's card lock go through
    empty_bucket(&t, &code);
    let r = host_act(&t, &code, &host, "put", json!({ "collection": "shelf", "values": { "title": "Beloved" } })).await;
    assert_eq!(r.status, StatusCode::OK, "the host has its own lane: {}", r.body);
    let r = send(&t.main, "POST", &format!("/api/pockets/{code}/action"), Some(json!({ "name": "lock", "body": { "collection": "shelf" } })), &local()).await;
    assert_eq!(r.status, StatusCode::OK, "the person's card is the host too: {}", r.body);
    let r = act(&t, &code, &ana, "put", json!({ "collection": "shelf", "values": { "title": "Ulysses" } })).await;
    assert_eq!((r.status, r.body["message"].as_str()), (StatusCode::TOO_MANY_REQUESTS, Some(POCKET_BUSY)), "the host's lane gave the guests nothing: {}", r.body);
    let v = host_view(&t, &code, &host).await;
    assert_eq!((v["collections"]["shelf"]["count"].as_u64(), v["collections"]["shelf"]["locked"].as_bool()), (Some(2), Some(true)), "Emma and the host's Beloved, locked; no Ulysses");

    // Another made pocket has its own bucket
    let r = act(&t, &other, &ben, "put", json!({ "collection": "shelf", "values": { "title": "Emma" } })).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);

    // Other kits keep only the per-guest limit
    let r = send(&t.main, "POST", "/api/pockets", Some(json!({ "kit": "test", "spec": { "title": "Taps" } })), &local()).await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.body);
    let tap = r.body["pocket"]["code"].as_str().unwrap().to_string();
    let (_, cy) = joined(&t, &tap, "Cy").await;
    empty_bucket(&t, &tap);
    let r = act(&t, &tap, &cy, "tap", json!({})).await;
    assert_eq!(r.status, StatusCode::OK, "a test-kit pocket ignores the made bucket: {}", r.body);
}

/// made-host-lane: the host's own lane holds 20 at once, then 10 a second; past it the host gets
/// the same 429 `slow_down` and POCKET_BUSY, and nothing is kept. The host link and the person's
/// card share it; the guests don't, and their bucket is untouched by it.
#[tokio::test]
async fn a_host_past_its_own_20_gets_slow_down_and_nothing_is_kept() {
    assert_eq!((HOST_ACTIONS_BURST, HOST_ACTIONS_PER_SEC), (20.0, 10.0));
    let t = setup(true).await;
    let (code, host) = made(&t, small_spec()).await;
    let (_, ana) = joined(&t, &code, "Ana").await;

    empty_host_lane(&t, &code);
    let r = host_act(&t, &code, &host, "put", json!({ "collection": "shelf", "values": { "title": "Beloved" } })).await;
    assert_eq!((r.status, r.body["error"].as_str(), r.body["message"].as_str()), (StatusCode::TOO_MANY_REQUESTS, Some("slow_down"), Some(POCKET_BUSY)), "{}", r.body);
    let r = send(&t.main, "POST", &format!("/api/pockets/{code}/action"), Some(json!({ "name": "lock", "body": { "collection": "shelf" } })), &local()).await;
    assert_eq!((r.status, r.body["message"].as_str()), (StatusCode::TOO_MANY_REQUESTS, Some(POCKET_BUSY)), "the person's card shares the host's lane: {}", r.body);
    let r = act(&t, &code, &ana, "put", json!({ "collection": "shelf", "values": { "title": "Emma" } })).await;
    assert_eq!(r.status, StatusCode::OK, "a guest doesn't wait on the host's lane: {}", r.body);
    let v = host_view(&t, &code, &host).await;
    assert_eq!((v["collections"]["shelf"]["count"].as_u64(), v["collections"]["shelf"]["locked"].as_bool()), (Some(1), Some(false)), "only Ana's Emma; nothing the host was refused");

    // Over HTTP at full speed: the 20 burst goes through, then the lane refills at 10 a second
    // (so a slow machine may get a few more); far fewer than the 120 of the guests' bucket
    let (code, host) = made(&t, small_spec()).await;
    let mut ok = 0;
    for i in 0..40 {
        let r = host_act(&t, &code, &host, "put", json!({ "collection": "shelf", "values": { "title": format!("Book {i}") } })).await;
        if r.status == StatusCode::TOO_MANY_REQUESTS {
            assert_eq!(r.body["message"].as_str(), Some(POCKET_BUSY), "{}", r.body);
            break;
        }
        assert_eq!(r.status, StatusCode::OK, "put {i}: {}", r.body);
        ok += 1;
    }
    assert!((20..40).contains(&ok), "the host's 21st-or-so action in a rush waits: {ok} went through");
}

/// made-host-lane on the limiter: 20 at once, one back every 100 ms, full again after 2 s; one
/// lane per pocket; and the host's lane and the guests' bucket never take from each other.
#[test]
fn the_host_lane_refills_at_10_a_second_per_pocket_apart_from_the_guests() {
    let l = Limits::default();
    let t0 = Instant::now();
    assert!((0..20).all(|_| l.host_action_at("A", t0)), "a burst of 20");
    assert!(!l.host_action_at("A", t0), "the 21st at once waits");
    assert!(!l.host_action_at("A", t0 + Duration::from_millis(50)), "not yet half a token");
    assert!(l.host_action_at("A", t0 + Duration::from_millis(100)), "one back after 100 ms");
    assert!(!l.host_action_at("A", t0 + Duration::from_millis(100)));
    let t2 = t0 + Duration::from_millis(2_100);
    assert_eq!((0..30).filter(|_| l.host_action_at("A", t2)).count(), 20, "full again, and never past 20");
    // 10 a second, held: one every 100 ms always goes through
    assert!((1..=50u64).all(|i| l.host_action_at("A", t2 + Duration::from_millis(i * 100))));

    // Pocket A's lane doesn't touch pocket B's
    assert!((0..20).all(|_| l.host_action_at("B", t0)) && !l.host_action_at("B", t0), "B has its own 20");

    // The guests' bucket and the host's lane are apart, both ways
    let l = Limits::default();
    assert!((0..120).all(|_| l.pocket_action_at("C", t0)) && !l.pocket_action_at("C", t0), "the guests spend their 120");
    assert!((0..20).all(|_| l.host_action_at("C", t0)), "the host still has its 20");
    assert!((0..20).all(|_| l.host_action_at("D", t0)) && !l.host_action_at("D", t0), "D's host spends its 20");
    assert!((0..120).all(|_| l.pocket_action_at("D", t0)), "and D's guests keep their 120");
    // 60 guests at 10 a second all the while: the host's one tap a second always goes through
    let l = Limits::default();
    for slot in 0..50u64 {
        for g in 0..60u64 {
            let now = t0 + Duration::from_millis(slot * 100 + g);
            l.pocket_action_at("E", now);
        }
        if slot % 10 == 5 {
            assert!(l.host_action_at("E", t0 + Duration::from_millis(slot * 100 + 30)), "the host's tap at slot {slot}");
        }
    }
}

/// made-guest-share (pa12 R2 DS2, "one IP, seven names, 70/s"): seven guests at their own limit
/// of 10 a second (70 a second together, more than the pocket's 60) and one light guest at 1 a
/// second, for 20 s on the limiter, in the order the server checks. Every action of the light
/// guest goes through; the busy ones meet `POCKET_BUSY` once the bucket is low, and settle at
/// about their fair share, so the room still gets the pocket's whole 60 a second.
#[test]
fn seven_busy_guests_never_lock_out_a_light_one() {
    assert_eq!(SHARE_LOW, POCKET_ACTIONS_BURST / 4.0);
    let l = Limits::default();
    let t0 = Instant::now();
    let (mut busy_ok, mut busy_refused, mut light_ok) = (0usize, 0usize, 0usize);
    for slot in 0..200u64 {
        for g in 0..7u64 {
            let now = t0 + Duration::from_millis(slot * 100 + g);
            let guest = format!("busy{g}");
            assert!(l.action_at("A", &guest, now), "10 a second is within each guest's own limit");
            if l.guest_pocket_action_at("A", &guest, now) {
                busy_ok += 1;
            } else {
                busy_refused += 1;
            }
        }
        if slot % 10 == 3 {
            let now = t0 + Duration::from_millis(slot * 100 + 50);
            assert!(l.action_at("A", "light", now));
            assert!(l.guest_pocket_action_at("A", "light", now), "the light guest's action at {} ms", slot * 100 + 50);
            light_ok += 1;
        }
    }
    assert_eq!(light_ok, 20);
    assert!(busy_refused > 0, "the busy guests meet the pocket's limit");
    // 120 at once plus 60 a second for ~20 s, less the light guest's 20 and the quarter kept back
    let total = busy_ok + light_ok;
    assert!((1_250..=1_320).contains(&total), "the room still gets about 60 a second: {total} in 20 s ({busy_refused} refused)");
    // Each busy guest got about the same: nobody is starved, nobody hogs
    let l2 = Limits::default();
    let mut per = [0usize; 7];
    for slot in 0..200u64 {
        for (g, n) in per.iter_mut().enumerate() {
            let now = t0 + Duration::from_millis(slot * 100 + g as u64);
            if l2.guest_pocket_action_at("A", &format!("busy{g}"), now) {
                *n += 1;
            }
        }
    }
    let (lo, hi) = (*per.iter().min().unwrap(), *per.iter().max().unwrap());
    assert!(hi - lo <= 40, "the busy guests share alike: {per:?}");
}

/// made-guest-share: one guest alone at 10 a second is never refused, nor is any guest of a room
/// where everyone keeps to its share; and the share counts only the guests active in the last
/// few seconds, so a room that went quiet doesn't shrink the share of the guest still playing.
#[test]
fn a_lone_guest_at_10_a_second_is_never_refused() {
    let l = Limits::default();
    let t0 = Instant::now();
    for i in 0..300u64 {
        let now = t0 + Duration::from_millis(i * 100);
        assert!(l.action_at("A", "ana", now) && l.guest_pocket_action_at("A", "ana", now), "action {i}");
    }
    // Six guests at 10 a second each (60 a second: the pocket's own rate): nobody is refused
    let l = Limits::default();
    for slot in 0..200u64 {
        for g in 0..6u64 {
            let now = t0 + Duration::from_millis(slot * 100 + g);
            assert!(l.guest_pocket_action_at("B", &format!("g{g}"), now), "guest {g} at slot {slot}");
        }
    }
    // Seven busy guests empty the bucket and leave; 6 s later the one left plays at 10 a second
    let l = Limits::default();
    for slot in 0..100u64 {
        for g in 0..7u64 {
            l.guest_pocket_action_at("C", &format!("busy{g}"), t0 + Duration::from_millis(slot * 100 + g));
        }
    }
    let t1 = t0 + Duration::from_secs(16);
    for i in 0..100u64 {
        let now = t1 + Duration::from_millis(i * 100);
        assert!(l.guest_pocket_action_at("C", "busy0", now), "the guest still playing, action {i}");
    }
}

/// made-guest-share at the server: a guest far above its share of a low bucket gets the same
/// 429 `slow_down` with `POCKET_BUSY` as an empty bucket gives, while another guest of the same
/// pocket still goes through. Driven with a clock 30 s ahead, as `empty_bucket` is.
#[tokio::test]
async fn a_guest_above_its_share_of_a_low_bucket_says_slow_down_and_a_light_guest_goes_through() {
    let t = setup(true).await;
    let (code, host) = made(&t, small_spec()).await;
    let (ana_id, ana) = joined(&t, &code, "Ana").await;
    let (_, ben) = joined(&t, &code, "Ben").await;
    let later = Instant::now() + Duration::from_secs(30);
    // Ana alone takes 100 at once: her recent rate is 50 a second, and the bucket is down to 20
    assert!((0..100).all(|_| t.state.pocket.limits.guest_pocket_action_at(&code, &ana_id, later)));
    let r = act(&t, &code, &ben, "put", json!({ "collection": "shelf", "values": { "title": "Emma" } })).await;
    assert_eq!(r.status, StatusCode::OK, "Ben is under his share: {}", r.body);
    let r = act(&t, &code, &ana, "put", json!({ "collection": "shelf", "values": { "title": "Ulysses" } })).await;
    assert_eq!((r.status, r.body["error"].as_str(), r.body["message"].as_str()), (StatusCode::TOO_MANY_REQUESTS, Some("slow_down"), Some(POCKET_BUSY)), "{}", r.body);
    let v = host_view(&t, &code, &host).await;
    assert_eq!(v["collections"]["shelf"]["count"].as_u64(), Some(1), "Ben's Emma only; nothing refused is saved");
    // The big screen has a share of its own, apart from any guest
    assert!(t.state.pocket.limits.guest_pocket_action_at(&code, BIG_SCREEN_KEY, later));
}

/// A test-kit pocket's host is never held by the made host lane (other kits keep only the
/// per-guest limit, and the host has none).
#[tokio::test]
async fn a_pocket_of_another_kit_never_meets_the_host_lane() {
    let t = setup(true).await;
    let r = send(&t.main, "POST", "/api/pockets", Some(json!({ "kit": "test", "spec": { "title": "Taps" } })), &local()).await;
    assert_eq!(r.status, StatusCode::CREATED, "{}", r.body);
    let tap = r.body["pocket"]["code"].as_str().unwrap().to_string();
    let host = r.body["host_key"].as_str().unwrap().to_string();
    empty_host_lane(&t, &tap);
    for i in 0..(HOST_ACTIONS_BURST as usize + 5) {
        let r = host_act(&t, &tap, &host, "advance", json!({})).await;
        assert_eq!(r.status, StatusCode::OK, "advance {i}: {}", r.body);
    }
}

/// The server's own dry run (`pocket_make check`) sends its host actions as fast as the machine
/// goes: a spec with 40 steps (40 `step`s plus the rest) still passes, so the host lane never
/// fails a check.
#[tokio::test]
async fn a_dry_run_with_more_host_actions_than_the_lane_holds_still_passes() {
    let t = setup(true).await;
    let mut spec = small_spec();
    spec["steps"] = Value::Array((1..=40).map(|i| json!({ "say": format!("Round {i}") })).collect());
    assert_eq!(Made.validate_spec(&spec), Ok(()));
    let done = dry_run::run(&t.state, &spec).await.expect("the dry run passes");
    assert!(done.iter().any(|d| d == "step"), "{done:?}");
}

/// Spec for the row cap: a guest_many shelf, and an answer action into a server collection.
fn rows_spec() -> Value {
    json!({
        "format": "made/1",
        "title": "Opening lines",
        "collections": {
            "shelf": { "read": "everyone", "write": "guest_many", "max_per_guest": 50, "fields": { "title": { "type": "text", "max": 60 } } },
            "notes": { "read": "host", "write": "guest_one", "fields": { "line": { "type": "text", "max": 60 } } },
            "guesses": { "read": "mine", "write": "server", "fields": { "text": { "type": "text", "max": 100 } } }
        },
        "secrets": { "answers": ["Call me Ishmael"] },
        "actions": { "answer": { "collection": "guesses", "against": "secrets.answers", "match": "text", "points": 1 } }
    })
}

fn players() -> Vec<Player> {
    ["a", "b"].iter().map(|id| Player { id: id.to_string(), name: id.to_uppercase(), avatar: "cat".into(), team: None, joined_at: chrono::Utc::now() }).collect()
}

fn row(i: usize, owner: &str, at: &str, values: Value) -> Value {
    json!({ "id": format!("r_{i:016x}"), "owner": owner, "values": values, "at": at })
}

/// Plan section 5, rows: 3,000 per pocket, all collections together. A new row past it (by
/// `put` or `answer`) is refused with one sentence; an overwrite of a guest's own row still works,
/// and taking one back makes room again.
#[test]
fn the_3001st_row_is_refused_and_an_overwrite_still_works() {
    let spec = rows_spec();
    assert_eq!(Made.validate_spec(&spec), Ok(()));
    let ps = players();
    let mut ctx = KitCtx::new(&spec, &ps, chrono::Utc::now());
    let mut st = Made.init(&spec);
    let (a, b, host) = (Viewer::Guest("a".into()), Viewer::Guest("b".into()), Viewer::Host);
    Made.act(&mut ctx, &mut st, &a, "put", &json!({ "collection": "notes", "values": { "line": "mine" } })).unwrap();
    Made.act(&mut ctx, &mut st, &a, "answer", &json!({ "text": "a guess" })).unwrap();
    // 2,997 more rows by other guests: 2,999 in all
    let at = "2026-11-28T10:00:00Z";
    st["rows"]["shelf"] = Value::Array((0..MAX_POCKET_ROWS - 3).map(|i| row(i, &format!("p{}", i / 50), at, json!({ "title": "x" }))).collect());
    assert_eq!(MAX_POCKET_ROWS, 3_000);
    // the 3,000th row is fine
    Made.act(&mut ctx, &mut st, &b, "put", &json!({ "collection": "shelf", "values": { "title": "Emma" } })).unwrap();
    let full = Err(KitError::NotNow(ROWS_FULL.into()));
    assert_eq!(Made.act(&mut ctx, &mut st, &b, "put", &json!({ "collection": "shelf", "values": { "title": "Ulysses" } })), full, "the 3,001st, a guest");
    assert_eq!(Made.act(&mut ctx, &mut st, &host, "put", &json!({ "collection": "shelf", "values": { "title": "Ulysses" } })), full, "the 3,001st, the host");
    assert_eq!(Made.act(&mut ctx, &mut st, &b, "put", &json!({ "collection": "notes", "values": { "line": "new" } })), full, "a first guest_one row is a new row");
    assert_eq!(Made.act(&mut ctx, &mut st, &b, "answer", &json!({ "text": "late" })), full, "an answer adds a row too");
    // overwrites keep the count
    Made.act(&mut ctx, &mut st, &a, "put", &json!({ "collection": "notes", "values": { "line": "changed" } })).unwrap();
    Made.act(&mut ctx, &mut st, &a, "answer", &json!({ "text": "another guess" })).unwrap();
    let total = |st: &Value| st["rows"].as_object().unwrap().values().map(|l| l.as_array().unwrap().len()).sum::<usize>();
    assert_eq!(total(&st), 3_000);
    // taking one back makes room for one
    let id = st["rows"]["shelf"].as_array().unwrap().last().unwrap()["id"].as_str().unwrap().to_string();
    Made.act(&mut ctx, &mut st, &b, "take_back", &json!({ "collection": "shelf", "id": id })).unwrap();
    Made.act(&mut ctx, &mut st, &b, "put", &json!({ "collection": "shelf", "values": { "title": "Beloved" } })).unwrap();
    assert_eq!(total(&st), 3_000);
}

/// Two big collections: 12 text fields of up to 500 characters, so a row is about 6 KB and 50
/// rows (the host's most in one collection) about 300 KB.
fn big_spec() -> Value {
    let fields: serde_json::Map<String, Value> = (0..12).map(|i| (format!("f{i}"), json!({ "type": "text", "max": 500 }))).collect();
    json!({
        "format": "made/1",
        "title": "Long letters",
        "collections": {
            "big1": { "read": "everyone", "write": "guest_many", "max_per_guest": 50, "fields": fields },
            "big2": { "read": "everyone", "write": "guest_many", "max_per_guest": 50, "fields": fields }
        }
    })
}

fn big_values(n: usize) -> Value {
    let text = format!("{n:04} ") + &"1234567890".repeat(50)[..495];
    Value::Object((0..12).map(|i| (format!("f{i}"), json!(text))).collect())
}

/// Plan section 5, kit state: an action that would leave the serialized state over 512 KB gets a
/// 409 `full` with one sentence and nothing of it is saved; actions that fit still work. Over
/// HTTP, so the state checked is the one the core saved. The host's view of that state (some
/// 500 KB of rows) is cut to 64 KB with true counts. Filling it takes some 85 host puts, more than
/// the host's lane holds at once (20, back at 10 a second), so the test waits for the lane to
/// fill again before each 20th put: production limits unchanged, and a slower machine only means
/// more tokens, never fewer.
#[tokio::test]
async fn a_state_over_512_kb_is_409_full_and_nothing_is_saved() {
    let t = setup(true).await;
    let spec = big_spec();
    assert_eq!(Made.validate_spec(&spec), Ok(()));
    let (code, host) = made(&t, spec).await;
    let refill = Duration::from_secs_f64(HOST_ACTIONS_BURST / HOST_ACTIONS_PER_SEC) + Duration::from_millis(100);
    let mut refused_at = None;
    for i in 0..100 {
        if i > 0 && i % (HOST_ACTIONS_BURST as usize) == 0 {
            tokio::time::sleep(refill).await;
        }
        let coll = if i < 50 { "big1" } else { "big2" };
        let r = host_act(&t, &code, &host, "put", json!({ "collection": coll, "values": big_values(i) })).await;
        if r.status == StatusCode::CONFLICT {
            assert_eq!((r.body["error"].as_str(), r.body["message"].as_str(), r.body["max_bytes"].as_u64()), (Some("full"), Some(STATE_FULL), Some(MAX_STATE_BYTES as u64)), "{}", r.body);
            refused_at = Some(i);
            break;
        }
        assert_eq!(r.status, StatusCode::OK, "put {i}: {}", r.body);
    }
    let i = refused_at.expect("the state filled up before 100 rows of 6 KB");
    assert!((80..=90).contains(&i), "about 85 rows of ~6 KB fill 512 KB; refused at {i}");
    let saved = pocket::snapshot(&t.state, &code).await.unwrap().unwrap();
    let bytes = serde_json::to_string(&saved.kit_state).unwrap().len();
    assert!(bytes <= MAX_STATE_BYTES && bytes > MAX_STATE_BYTES - 7 * 1024, "the saved state is the last one that fit: {bytes}");
    assert_eq!(saved.kit_state["rows"]["big2"].as_array().unwrap().len(), i - 50, "the refused row was not saved");
    // An action that fits still works
    let r = host_act(&t, &code, &host, "lock", json!({ "collection": "big1" })).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    // The host's view of ~500 KB of rows: at most 64 KB, counts true, newest rows kept
    let v = host_view(&t, &code, &host).await;
    let c = &v["collections"];
    assert!(serde_json::to_string(&v).unwrap().len() <= MAX_VIEW_BYTES, "view is {} bytes", serde_json::to_string(&v).unwrap().len());
    assert_eq!((c["big1"]["count"].as_u64(), c["big2"]["count"].as_u64()), (Some(50), Some((i - 50) as u64)));
    let kept = c["big1"]["rows"].as_array().unwrap().len() + c["big2"]["rows"].as_array().unwrap().len();
    assert!((5..i).contains(&kept), "kept {kept} of {i} rows");
    // Rows go oldest first: no kept row is older than a dropped one (`at` is to the second)
    let kept_ids: Vec<Value> = ["big1", "big2"].iter().flat_map(|n| c[n]["rows"].as_array().unwrap().iter().map(|r| r["id"].clone())).collect();
    let saved_rows: Vec<&Value> = ["big1", "big2"].iter().flat_map(|n| saved.kit_state["rows"][n].as_array().unwrap().iter()).collect();
    let (kept, dropped): (Vec<&Value>, Vec<&Value>) = saved_rows.iter().copied().partition(|r| kept_ids.contains(&r["id"]));
    let oldest_kept = kept.iter().filter_map(|r| r["at"].as_str()).min().unwrap();
    let newest_dropped = dropped.iter().filter_map(|r| r["at"].as_str()).max().unwrap();
    assert!(newest_dropped <= oldest_kept, "dropped up to {newest_dropped}, kept from {oldest_kept}");
    let newest = saved_rows.iter().filter_map(|r| r["at"].as_str()).max().unwrap();
    assert!(kept.iter().any(|r| r["at"] == newest), "a row from the newest second is kept");
}

/// Plan section 5, one viewer's view: an `everyone` list of 250 sends its newest 200 and
/// `count: 250`; a view still over 64 KB drops rows oldest first (by `at`, so a row overwritten
/// later counts as new) and keeps its true count. Kept rows keep their order.
#[test]
fn a_long_list_sends_its_newest_200_and_a_65_kb_view_is_cut_with_its_true_count() {
    let spec = small_spec();
    let ps = players();
    let ctx = KitCtx::new(&spec, &ps, chrono::Utc::now());
    let at = |s: usize| format!("2026-11-28T{:02}:{:02}:{:02}Z", s / 3600, (s / 60) % 60, s % 60);
    let ids = |v: &Value| -> Vec<String> { v["collections"]["shelf"]["rows"].as_array().unwrap().iter().map(|r| r["id"].as_str().unwrap().to_string()).collect() };

    // 250 small rows, oldest first
    let mut st = Made.init(&spec);
    st["rows"]["shelf"] = Value::Array((0..250).map(|i| row(i, &format!("p{}", i % 50), &at(i), json!({ "title": format!("Book {i}") }))).collect());
    for viewer in [Viewer::Guest("a".into()), Viewer::Host, Viewer::BigScreen] {
        let v = Made.view(&ctx, &st, &viewer);
        assert_eq!(MAX_VIEW_ROWS, 200);
        assert_eq!(v["collections"]["shelf"]["count"], 250, "{viewer:?}");
        let want: Vec<String> = (50..250).map(|i| format!("r_{i:016x}")).collect();
        assert_eq!(ids(&v), want, "{viewer:?}: the newest 200, in order");
    }

    // 30 rows of ~2.3 KB: about 70 KB, over 64 KB. Row 0 was overwritten last, so it is newest.
    let mut st = Made.init(&spec);
    st["rows"]["shelf"] = Value::Array((0..30).map(|i| row(i, "p1", &at(100 + i), json!({ "title": format!("{i:02} ") + &"abcdefghij".repeat(230) }))).collect());
    st["rows"]["shelf"][0]["at"] = json!(at(1000));
    let whole = serde_json::to_string(&st["rows"]["shelf"]).unwrap().len();
    assert!(whole > 65 * 1024, "the rows alone are {whole} bytes");
    let v = Made.view(&ctx, &st, &Viewer::Guest("a".into()));
    let size = serde_json::to_string(&v).unwrap().len();
    assert!(size <= MAX_VIEW_BYTES && size > MAX_VIEW_BYTES - 3 * 1024, "cut to just under 64 KB: {size}");
    assert_eq!(v["collections"]["shelf"]["count"], 30, "the true count");
    let kept = ids(&v);
    assert!(kept.len() >= 20 && kept.len() < 30, "kept {}", kept.len());
    let n = kept.len();
    let mut want = vec![format!("r_{:016x}", 0)];
    want.extend((30 - (n - 1)..30).map(|i| format!("r_{i:016x}")));
    assert_eq!(kept, want, "row 0 (overwritten last) and the newest others, in list order");
}
