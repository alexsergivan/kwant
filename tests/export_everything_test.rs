//! `POST /api/export/everything`: the person downloads their whole kwant as one file, and
//! `kwnt restore` puts it back elsewhere. Only with their own sign-in, on this computer too: the
//! file holds every saved password and key.

use axum::{
    body::{to_bytes, Body},
    extract::ConnectInfo,
    http::{Request, Response, StatusCode},
    Router,
};
use futures::StreamExt;
use kwnt::{
    broker::PermissionBroker,
    config::Config,
    db::{models::NewMessage, spaces::SpaceId, Database},
    pocket::guest,
    router::LayaRouter,
    server::{
        auth::{ApiToken, Require},
        continuity::SelfScope,
        create_router,
        mcp_runtime, AppState,
    },
    snapshot::ROOM_TO_SPARE,
    tools::ToolRunner,
};
use serde_json::{json, Value};
use sqlx::{sqlite::SqliteConnectOptions, ConnectOptions};
use std::{
    io::{Read, Write},
    net::SocketAddr,
    path::Path,
    process::{Command, Output, Stdio},
    sync::{
        atomic::{AtomicBool, AtomicI64, Ordering},
        Arc,
    },
    time::{Duration, Instant},
};
use tempfile::{tempdir, TempDir};
use tower::ServiceExt;

#[path = "support/skip.rs"]
mod skip;

const ROUTE: &str = "/api/export/everything";
const TOKEN: &str = "test-api-token-0123456789";
const PASSPHRASE: &str = "a long enough passphrase";
/// More than the pieces that wait for a slow reader, so an export nobody reads can't finish.
const BIG: usize = 4 * 1024 * 1024;

struct Env {
    app: Router,
    state: AppState,
    tmp: TempDir,
}

async fn env(require: Require) -> Env {
    let tmp = tempdir().unwrap();
    let data = tmp.path().join("data");
    let db = Database::init(&data).await.unwrap();
    let config = Config { data_dir: data.clone(), browser_cdp_url: Some("http://127.0.0.1:9".into()), ..Config::default() };
    let work = data.join("workspace");
    std::fs::create_dir_all(&work).unwrap();
    std::fs::write(work.join("big.bin"), vec![7; BIG]).unwrap();
    let mut state = AppState::new(config.clone(), db, ToolRunner::new(work), PermissionBroker::new(), LayaRouter::new(config.laya_url.clone()));
    state.api_token = Arc::new(ApiToken::for_tests(TOKEN, require, config.port));
    Env { app: create_router(state.clone()), state, tmp }
}

/// A request from this computer, as the real server sees it.
fn request(body: &Value, header: Option<(&str, &str)>) -> Request<Body> {
    let mut req = Request::builder().method("POST").uri(ROUTE).header("host", "127.0.0.1:8799").header("content-type", "application/json");
    if let Some((name, value)) = header {
        req = req.header(name, value);
    }
    let mut req = req.body(Body::from(body.to_string())).unwrap();
    req.extensions_mut().insert(ConnectInfo("127.0.0.1:50000".parse::<SocketAddr>().unwrap()));
    req
}

/// The person's own request, with their token.
async fn export(e: &Env, body: Value) -> Response<Body> {
    let bearer = format!("Bearer {TOKEN}");
    e.app.clone().oneshot(request(&body, Some(("authorization", &bearer)))).await.unwrap()
}

async fn read(answer: Response<Body>) -> (StatusCode, Vec<u8>) {
    (answer.status(), to_bytes(answer.into_body(), usize::MAX).await.unwrap().to_vec())
}

async fn assert_says(what: &str, answer: Response<Body>, status: StatusCode, code: &str, sentence: &str) {
    let (got, body) = read(answer).await;
    let body: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
    assert_eq!((got, body["code"].as_str(), body["error"].as_str()), (status, Some(code), Some(sentence)), "{what}: {body}");
}

fn header<'a>(answer: &'a Response<Body>, name: &str) -> &'a str {
    answer.headers().get(name).map_or("", |v| v.to_str().unwrap())
}

/// The folders of database copies left in the data folder.
fn copies(e: &Env) -> Vec<String> {
    let names = std::fs::read_dir(&e.state.config.data_dir).unwrap().map(|f| f.unwrap().file_name().to_string_lossy().into_owned());
    names.filter(|n| n.starts_with(".kwnt-snapshot-")).collect()
}

/// Waits until no export runs any more.
async fn idle(e: &Env) {
    let done = tokio::time::timeout(Duration::from_secs(60), e.state.exporting.lock()).await;
    assert!(done.is_ok(), "the export still runs");
}

fn restore(target: &Path, file: &Path, passphrase: Option<&str>) -> Output {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_kwnt"));
    cmd.env("KWNT_DATA_DIR", target).env_remove("RUST_LOG").arg("restore").arg(file);
    if passphrase.is_some() {
        cmd.args(["--passphrase-file", "-"]);
    }
    let mut child = cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
    let _ = child.stdin.take().unwrap().write_all(passphrase.unwrap_or_default().as_bytes());
    child.wait_with_output().unwrap()
}

fn assert_ok(out: &Output) {
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
}

/// What the file says about itself: its first entry, read with the age library and nothing of kwnt.
fn note(file: &[u8], passphrase: &str) -> Value {
    let key = age::scrypt::Identity::new(age::secrecy::SecretString::from(passphrase));
    let mut tar = age::Decryptor::new_buffered(file).unwrap().decrypt(std::iter::once(&key as &dyn age::Identity)).unwrap();
    let mut head = [0; 512];
    tar.read_exact(&mut head).unwrap();
    assert!(head.starts_with(b"kwant-export.json\0"));
    let size = usize::from_str_radix(std::str::from_utf8(&head[124..135]).unwrap(), 8).unwrap();
    let mut body = vec![0; size];
    tar.read_exact(&mut body).unwrap();
    serde_json::from_slice(&body).unwrap()
}

fn message(text: &str) -> NewMessage {
    NewMessage {
        channel_id: None,
        direct_kwant_id: Some("k1".into()),
        sender_role: "user".into(),
        sender_id: "you".into(),
        text: text.into(),
        reasoning_content: None,
        tool_calls: None,
        tokens_used: 0,
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn an_export_taken_while_kwant_writes_restores_whole() {
    let e = env(Require::Auto).await;
    let (written, stop) = (Arc::new(AtomicI64::new(0)), Arc::new(AtomicBool::new(false)));
    let writer = tokio::spawn({
        let (db, written, stop) = (e.state.db.clone(), written.clone(), stop.clone());
        async move {
            while !stop.load(Ordering::SeqCst) {
                db.insert_message(&message("written meanwhile")).await.unwrap();
                written.fetch_add(1, Ordering::SeqCst);
            }
        }
    });
    // An export counts only when rows were written while it ran
    let end = Instant::now() + Duration::from_secs(60);
    let file = loop {
        let before = written.load(Ordering::SeqCst);
        let answer = export(&e, json!({ "passphrase": PASSPHRASE })).await;
        assert_eq!(answer.status(), StatusCode::OK);
        assert_eq!(header(&answer, "content-type"), "application/octet-stream");
        assert_eq!(header(&answer, "cache-control"), "no-store");
        let name = header(&answer, "content-disposition").to_string();
        let time = name.strip_prefix("attachment; filename=\"kwant-").and_then(|n| n.strip_suffix(".tar.age\""));
        // 2026-12-23-091512, so two exports on one day have two names
        assert!(time.is_some_and(|t| t.len() == 17 && chrono::NaiveDateTime::parse_from_str(t, "%Y-%m-%d-%H%M%S").is_ok()), "{name}");
        let (_, file) = read(answer).await;
        idle(&e).await;
        if written.load(Ordering::SeqCst) > before + 1 {
            break file;
        }
        assert!(Instant::now() < end, "no row was written during an export");
    };
    stop.store(true, Ordering::SeqCst);
    writer.await.unwrap();
    assert!(copies(&e).is_empty(), "no copy of the database stays behind");

    let said = note(&file, PASSPHRASE);
    assert_eq!((&said["format"], &said["format_version"]), (&json!("kwant-snapshot"), &json!(1)));
    let path = e.tmp.path().join("kwant.tar.age");
    std::fs::write(&path, &file).unwrap();
    let target = e.tmp.path().join("restored");
    assert_ok(&restore(&target, &path, Some(PASSPHRASE)));
    assert_eq!(std::fs::metadata(target.join("workspace/big.bin")).unwrap().len(), BIG as u64);
    let mut conn = SqliteConnectOptions::new().filename(target.join("kwnt.db")).read_only(true).connect().await.unwrap();
    let check: String = sqlx::query_scalar("PRAGMA integrity_check").fetch_one(&mut conn).await.unwrap();
    assert_eq!(check, "ok");
    let tables = said["counts"]["tables"].as_object().unwrap();
    assert!(tables["messages"].as_i64().unwrap() > 0 && tables.len() > 20, "{said}");
    for (table, rows) in tables {
        let there: i64 = sqlx::query_scalar(&format!("SELECT COUNT(*) FROM \"{table}\"")).fetch_one(&mut conn).await.unwrap();
        assert_eq!(there, rows.as_i64().unwrap(), "{table}");
    }
}

#[tokio::test]
async fn without_a_passphrase_only_when_the_person_says_so() {
    let e = env(Require::Auto).await;
    let answer = export(&e, json!({ "no_passphrase": true })).await;
    assert_eq!((answer.status(), header(&answer, "content-type")), (StatusCode::OK, "application/x-tar"));
    assert!(header(&answer, "content-disposition").ends_with(".tar\""));
    let (_, file) = read(answer).await;
    let path = e.tmp.path().join("kwant.tar");
    std::fs::write(&path, &file).unwrap();
    assert_ok(&restore(&e.tmp.path().join("restored"), &path, None));

    let neither = "Choose a passphrase, or say that you want the file without one.";
    let both = "Choose a passphrase or no passphrase, not both.";
    let shape = "Send {\"passphrase\": \"…\"} or {\"no_passphrase\": true}.";
    for (body, code, sentence) in [
        (json!({}), "passphrase_missing", neither),
        (json!({ "no_passphrase": false }), "passphrase_missing", neither),
        (json!({ "passphrase": null }), "passphrase_missing", neither),
        (json!({ "passphrase": PASSPHRASE, "no_passphrase": true }), "passphrase_both", both),
        (json!({ "passphrase": "", "no_passphrase": true }), "passphrase_both", both),
        (json!({ "passphrase": "" }), "passphrase_bad", "Use a passphrase of at least 8 characters."),
        (json!({ "passphrase": "seven77" }), "passphrase_bad", "Use a passphrase of at least 8 characters."),
        (json!({ "passphrase": "x".repeat(1025) }), "passphrase_bad", "Use a passphrase of at most 1024 characters."),
        (json!({ "passphrase": "two lines\nof it" }), "passphrase_bad", "Use a passphrase on one line, without tabs."),
        (json!({ "passphrase": 12345678 }), "bad_body", shape),
        (json!({ "no_passphrase": "true" }), "bad_body", shape),
        (json!({ "no_passphrase": true, "pasphrase": PASSPHRASE }), "bad_body", shape),
        (json!({ "no_passphrase": true, "end_mark": "true" }), "bad_body", shape),
        (json!({ "no_passphrase": true, "end_mark": 1 }), "bad_body", shape),
        (json!({ "end_mark": true }), "passphrase_missing", neither),
        (json!([]), "bad_body", shape),
    ] {
        assert_says(&body.to_string(), export(&e, body.clone()).await, StatusCode::BAD_REQUEST, code, sentence).await;
    }
    idle(&e).await;
}

/// A page can't always see that a download broke off, so it asks for a last line that says how long
/// the file is. Without that line it is the file every other caller gets.
#[tokio::test]
async fn the_end_mark_follows_a_whole_file_when_it_is_asked_for() {
    const MARK: &[u8] = b"\nkwant-export-complete:";
    let e = env(Require::Auto).await;
    for (i, (body, passphrase)) in [(json!({ "passphrase": PASSPHRASE }), Some(PASSPHRASE)), (json!({ "no_passphrase": true }), None)].into_iter().enumerate() {
        for no in [None, Some(Value::Null), Some(json!(false))] {
            let mut plain = body.clone();
            if let Some(no) = no {
                plain["end_mark"] = no;
            }
            let (status, file) = read(export(&e, plain.clone()).await).await;
            assert_eq!(status, StatusCode::OK);
            assert!(file.len() > BIG && !file.windows(MARK.len()).any(|w| w == MARK), "{plain}");
            idle(&e).await;
        }

        let mut marked = body;
        marked["end_mark"] = json!(true);
        let (status, got) = read(export(&e, marked).await).await;
        assert_eq!(status, StatusCode::OK);
        idle(&e).await;
        let at = got.windows(MARK.len()).rposition(|w| w == MARK).expect("no end mark");
        let (file, mark) = got.split_at(at);
        assert!(file.len() > BIG);
        assert_eq!(std::str::from_utf8(mark).unwrap(), format!("\nkwant-export-complete:{}\n", file.len()));
        let path = e.tmp.path().join(format!("marked-{i}"));
        std::fs::write(&path, file).unwrap();
        let target = e.tmp.path().join(format!("restored-{i}"));
        assert_ok(&restore(&target, &path, passphrase));
        assert_eq!(std::fs::metadata(target.join("workspace/big.bin")).unwrap().len(), BIG as u64);
    }
}

/// Everybody who isn't the person signed in, from this computer.
#[tokio::test]
async fn only_the_person_signed_in_gets_the_file() {
    let body = json!({ "no_passphrase": true });
    for require in [Require::Auto, Require::Always, Require::Never] {
        let e = env(require).await;
        let bot = e.state.db.list_kwants(&SpaceId::default_space()).await.unwrap().remove(0);
        let scope = SelfScope { kwant_id: bot.id.clone(), kwant_name: bot.name.clone(), ..Default::default() };
        let (_, turn) = mcp_runtime::prepare_turn_with_self(&e.state, &bot, None, Some(e.tmp.path().into()), Some(scope)).await.unwrap();
        let (turn, wrong) = (format!("Bearer {turn}"), "Bearer not-the-token");
        for (who, header) in [
            ("no sign-in", None),
            ("a bot", Some(("authorization", turn.as_str()))),
            ("a wrong token", Some(("authorization", wrong))),
            ("a made-up session", Some(("cookie", "kwnt_token=made-up-session-0123456789"))),
        ] {
            let (status, answer) = read(e.app.clone().oneshot(request(&body, header)).await.unwrap()).await;
            let answer = String::from_utf8_lossy(&answer).into_owned();
            assert!([StatusCode::UNAUTHORIZED, StatusCode::FORBIDDEN].contains(&status), "{who}: {status}");
            assert!(answer.len() < 1000 && !answer.contains("kwant-export.json"), "{who}: {answer}");
        }
        // The port guests use doesn't have it, not even with the person's token
        let bearer = format!("Bearer {TOKEN}");
        for header in [None, Some(("authorization", bearer.as_str()))] {
            let (status, answer) = read(guest::router(e.state.clone()).oneshot(request(&body, header)).await.unwrap()).await;
            assert!(status.is_client_error(), "a guest: {status}");
            assert!(answer.len() < 5000, "a guest gets no file");
        }
        assert_eq!(export(&e, body.clone()).await.status(), StatusCode::OK, "and the person does");
    }

    // On this computer the app isn't asked to sign in for anything else, so the answer says how
    let e = env(Require::Auto).await;
    let (status, answer) = read(e.app.clone().oneshot(request(&body, None)).await.unwrap()).await;
    let answer: Value = serde_json::from_slice(&answer).unwrap();
    assert_eq!((status, answer["code"].as_str()), (StatusCode::UNAUTHORIZED, Some("person_only")), "{answer}");

    // A signed-in browser
    let mut sign_in = request(&json!({ "token": TOKEN }), None);
    *sign_in.uri_mut() = "/api/auth/session".parse().unwrap();
    let signed_in = e.app.clone().oneshot(sign_in).await.unwrap();
    let cookie = header(&signed_in, "set-cookie").split(';').next().unwrap().to_string();
    let answer = e.app.clone().oneshot(request(&body, Some(("cookie", &cookie)))).await.unwrap();
    assert_eq!(answer.status(), StatusCode::OK);
}

/// Nobody reads the first download on, so it waits. Closing it stops the work and frees the way.
#[tokio::test(flavor = "multi_thread")]
async fn one_export_at_a_time_and_a_closed_page_stops_it() {
    let e = env(Require::Auto).await;
    let mut first = export(&e, json!({ "passphrase": PASSPHRASE })).await.into_body().into_data_stream();
    let start = first.next().await.unwrap().unwrap();
    assert!(start.starts_with(b"age-encryption.org/v1\n"));
    let busy = "An export is already running. Wait until it is done, or stop that download.";
    let second = export(&e, json!({ "passphrase": PASSPHRASE })).await;
    assert_says("a second one", second, StatusCode::CONFLICT, "export_running", busy).await;
    assert!(e.state.exporting.try_lock().is_err(), "the first one still runs");

    drop(first);
    idle(&e).await;
    assert!(copies(&e).is_empty(), "no copy of the database stays behind");
    let (status, file) = read(export(&e, json!({ "no_passphrase": true })).await).await;
    assert_eq!(status, StatusCode::OK);
    assert!(file.len() > BIG, "and the next one is whole");
}

#[tokio::test]
async fn a_full_disk_is_said_before_anything_is_written() {
    let e = env(Require::Auto).await;
    let low = "Not enough free disk space to export: kwant needs room for a copy of its database.";
    // Room to spare, but not for the copy as well
    e.state.pocket.set_fake_free_disk(Some(ROOM_TO_SPARE + 1000));
    let answer = export(&e, json!({ "no_passphrase": true })).await;
    assert_says("a full disk", answer, StatusCode::INSUFFICIENT_STORAGE, "disk_low", low).await;
    assert!(copies(&e).is_empty());
    e.state.pocket.set_fake_free_disk(Some(ROOM_TO_SPARE + (1 << 30)));
    assert_eq!(export(&e, json!({ "no_passphrase": true })).await.status(), StatusCode::OK);
}

/// Said in an answer of its own, not by a download that breaks off.
#[cfg(unix)]
#[tokio::test]
async fn a_file_kwant_cannot_read_is_named_before_the_download_starts() {
    use std::os::unix::fs::PermissionsExt;
    let e = env(Require::Auto).await;
    let shop = e.state.config.data_dir.join("workspace/shop");
    std::fs::create_dir(&shop).unwrap();
    // A bot can pick a name like this one
    let file = shop.join("two\nlines.md");
    std::fs::write(&file, "hello").unwrap();
    let mode = |path: &Path, mode| std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
    for (path, usual, name) in [(&file, 0o600, r#""workspace/shop/two\nlines.md""#), (&shop, 0o700, r#""workspace/shop""#)] {
        mode(path, 0o000);
        // root (or CAP_DAC_READ_SEARCH) still reads it: nothing to test there
        if std::fs::File::open(path).is_ok() {
            mode(path, usual);
            skip::skip_or_fail("a user that file modes apply to (this one opens a mode 000 file: root?)", "run the tests as a normal user");
            return;
        }
        let answer = export(&e, json!({ "passphrase": PASSPHRASE })).await;
        mode(path, usual);
        let sentence = format!("kwant can't read {name}, so nothing was exported. Let kwant read it or move it out of kwant's data folder, then try again.");
        assert_says(name, answer, StatusCode::INTERNAL_SERVER_ERROR, "file_unreadable", &sentence).await;
        assert!(copies(&e).is_empty(), "no copy of the database stays behind");
    }
    // Readable again, and the way is free
    assert_eq!(export(&e, json!({ "no_passphrase": true })).await.status(), StatusCode::OK);
}

/// A kwant that was killed while it exported leaves a copy; it is in no file, and goes a day later.
#[tokio::test]
async fn a_copy_a_killed_kwant_left_is_not_exported_and_goes_away() {
    let e = env(Require::Auto).await;
    let (old, new) = (e.state.config.data_dir.join(".kwnt-snapshot-old"), e.state.config.data_dir.join(".kwnt-snapshot-new"));
    for left in [&old, &new] {
        std::fs::create_dir(left).unwrap();
        std::fs::write(left.join("kwnt.db"), "left-behind-4711").unwrap();
    }
    let two_days_ago = std::time::SystemTime::now() - Duration::from_secs(2 * 24 * 60 * 60);
    #[cfg(unix)]
    std::fs::File::open(&old).unwrap().set_modified(two_days_ago).unwrap();
    let (status, file) = read(export(&e, json!({ "no_passphrase": true })).await).await;
    assert_eq!(status, StatusCode::OK);
    assert!(!file.windows(16).any(|w| w == b"left-behind-4711"));
    assert!(new.exists(), "it may be another export's");
    #[cfg(unix)]
    assert!(!old.exists(), "a day old is nobody's any more");
    #[cfg(not(unix))]
    let _ = (old, two_days_ago);
}
