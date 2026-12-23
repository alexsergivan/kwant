//! Kwant Life S16 life-move (spec autonomy/kwant-life/spec.md §13.5c): a space's Life data moves
//! with it in a `kwant.move/1` archive instead of being left behind.
//!
//! S9 (`/api/life/today`) and S12 (the fixture) aren't built yet, so the space is seeded with one
//! row in each Life table by SQL here, and the rows are compared ids aside after the round trip.
//! Two kwants are two fresh data dirs in one process; the archive and the import go through the
//! HTTP routes.

use axum::{
    body::{to_bytes, Body},
    http::{Request, StatusCode},
    Router,
};
use kwnt::{
    broker::PermissionBroker,
    config::Config,
    db::{
        models::NewKwant,
        spaces::{NewSpace, SpaceId},
        Database,
    },
    router::LayaRouter,
    server::{create_router, AppState},
    tools::ToolRunner,
};
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;
use std::io::{Read, Write};
use tempfile::{tempdir, TempDir};
use tower::ServiceExt;

const SPACE: &str = "Home";
/// The ICS link's secret part: saved in the vault only, it must never reach an archive.
const ICS_SECRET: &str = "private-7f3c9e21b8d44a3f9";
const ICS_URL: &str = "https://calendar.example.com/calendar/ical/me%40example.com/private-7f3c9e21b8d44a3f9/basic.ics";
/// A key-shaped word in a moment's text: the move's scrub applies to Life rows too.
const KEY_IN_TITLE: &str = "ghp_LIFETITLETOKEN0123456789abcdefghij";

/// The moved Life tables, in the order an import writes them.
const LIFE_MOVED: [&str; 8] =
    ["life_spaces", "life_sources", "life_signals", "life_moments", "life_facts", "life_steps", "life_receipts", "life_kind_prefs"];

struct Env {
    app: Router,
    state: AppState,
    _tmp: TempDir,
}

async fn setup() -> Env {
    let tmp = tempdir().unwrap();
    let db = Database::init(tmp.path()).await.unwrap();
    let config = Config { data_dir: tmp.path().to_path_buf(), ..Config::default() };
    let state = AppState::new(
        config.clone(),
        db,
        ToolRunner::new(tmp.path().join("workspace")),
        PermissionBroker::new(),
        LayaRouter::new(config.laya_url.clone()),
    );
    Env { app: create_router(state.clone()), state, _tmp: tmp }
}

async fn raw(e: &Env, method: &str, uri: &str, content_type: &str, body: Vec<u8>) -> (StatusCode, Vec<u8>) {
    let req = Request::builder()
        .method(method)
        .uri(uri)
        .header("content-type", content_type)
        .header("authorization", format!("Bearer {}", e.state.api_token.reveal()))
        .body(Body::from(body))
        .unwrap();
    let resp = e.app.clone().oneshot(req).await.unwrap();
    let status = resp.status();
    (status, to_bytes(resp.into_body(), usize::MAX).await.unwrap().to_vec())
}

async fn archive(e: &Env, space: &SpaceId) -> Vec<u8> {
    let (s, b) = raw(e, "GET", &format!("/api/spaces/{}/move/archive", space.as_str()), "application/json", vec![]).await;
    assert_eq!(s, StatusCode::OK, "archive: {}", String::from_utf8_lossy(&b));
    b
}

async fn import(e: &Env, archive: &[u8]) -> (StatusCode, Value) {
    let (s, b) = raw(e, "POST", "/api/spaces/move/import", "application/zip", archive.to_vec()).await;
    (s, serde_json::from_slice(&b).unwrap_or(Value::Null))
}

fn entries(zip_bytes: &[u8]) -> BTreeMap<String, Vec<u8>> {
    let mut z = zip::ZipArchive::new(std::io::Cursor::new(zip_bytes)).expect("the archive is a zip");
    let mut out = BTreeMap::new();
    for i in 0..z.len() {
        let mut f = z.by_index(i).unwrap();
        let name = f.name().unwrap().to_string();
        let mut buf = Vec::new();
        f.read_to_end(&mut buf).unwrap();
        out.insert(name, buf);
    }
    out
}

fn header(zip_bytes: &[u8]) -> Value {
    serde_json::from_slice(&entries(zip_bytes)["move.json"]).unwrap()
}

/// `bytes` rebuilt the way the archive route writes it (`move.json` first), with `header` as its
/// `move.json`, every entry `keep` refuses dropped and `extra` entries added.
fn rebuilt(bytes: &[u8], header: &Value, keep: impl Fn(&str) -> bool, extra: &[(&str, &[u8])]) -> Vec<u8> {
    let mut z = zip::ZipWriter::new_stream(Vec::new());
    let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    z.start_file("move.json", opts).unwrap();
    z.write_all(header.to_string().as_bytes()).unwrap();
    for (name, b) in entries(bytes).into_iter().filter(|(n, _)| n != "move.json" && keep(n)) {
        z.start_file(name.as_str(), opts).unwrap();
        z.write_all(&b).unwrap();
    }
    for (name, b) in extra {
        z.start_file(*name, opts).unwrap();
        z.write_all(b).unwrap();
    }
    z.finish().unwrap().into_inner()
}

/// A read-write connection of its own to the kwant's database file.
async fn pool(e: &Env) -> sqlx::SqlitePool {
    let url = format!("sqlite://{}", e.state.config.data_dir.join("kwnt.db").display());
    sqlx::sqlite::SqlitePoolOptions::new().max_connections(1).connect(&url).await.unwrap()
}

struct Seeded {
    space: SpaceId,
    bot: String,
}

/// A space with one bot, Life on, and one row in each Life table, plus a `parked` moment (never
/// exported) and a nudge (budget counters, never moved). The ICS link's secret is in the vault.
async fn seed(e: &Env) -> Seeded {
    let db = &e.state.db;
    let space = db.create_space(&NewSpace { name: SPACE.into(), icon: "box".into(), color: None, this_machine_enabled: true }).await.unwrap();
    let space = SpaceId::new(&space.id);
    let bot = db
        .create_kwant(
            &space,
            &NewKwant {
                name: "Ana".into(),
                title: "Helper".into(),
                persona_prompt: "You are Ana.".into(),
                soul: String::new(),
                avatar_sprite: "fox".into(),
                driver_type: "claude".into(),
                preferred_model: "auto".into(),
            },
        )
        .await
        .unwrap();
    e.state.credentials.local().save("kwnt-life", "https://calendar.example.com", "src-1", ICS_URL).await.unwrap();

    let p = pool(e).await;
    let s = space.as_str();
    let t = "2027-05-01T08:00:00+00:00";
    let rows: [(&str, Vec<Value>); 14] = [
        ("INSERT INTO life_spaces (id, space_id, on_, quiet_max, geo_on, prep_bot, updated_at) VALUES (?, ?, ?, ?, ?, ?, ?)",
            vec![json!("ls-1"), json!(s), json!(1), json!(4), json!(0), json!(bot.id), json!(t)]),
        ("INSERT INTO life_sources (id, space_id, kind, label, config, enabled, etag, last_sync_at, last_status, created_at) \
          VALUES (?, ?, 'ics', 'Google Calendar · …a3f9', ?, 1, 'W/\"e1\"', ?, 'ok', ?)",
            vec![json!("src-1"), json!(s), json!(json!({"vault_origin": "https://calendar.example.com"}).to_string()), json!(t), json!(t)]),
        ("INSERT INTO life_moments (id, space_id, kind, dedupe_key, title, starts_at, ends_at, tz, state, state_at, act_by, \
          playbook, playbook_version, version, changed, prep_bot, mission_id, created_at, updated_at) \
          VALUES (?, ?, 'trip', 'trip:LIS:2027-05-03', ?, '2027-05-03T07:10:00+00:00', '2027-05-07T18:00:00+00:00', \
          'Europe/Berlin', 'ready', ?, '2027-05-02T18:00:00+00:00', 'trip', 1, 2, 1, ?, 'mission-old', ?, ?)",
            vec![json!("m-1"), json!(s), json!(format!("Lisbon trip ({KEY_IN_TITLE})")), json!(t), json!(bot.id), json!(t), json!(t)]),
        ("INSERT INTO life_moments (id, space_id, kind, dedupe_key, title, starts_at, tz, state, state_at, playbook, \
          playbook_version, created_at, updated_at) \
          VALUES (?, ?, 'parked', 'parked:1', 'Parked: Kastanienallee 12', ?, 'Europe/Berlin', 'noticed', ?, 'parked', 1, ?, ?)",
            vec![json!("m-parked"), json!(s), json!(t), json!(t), json!(t), json!(t)]),
        ("INSERT INTO life_signals (id, space_id, source_id, source_ref, kind, strong_key, fields, source_label, parsed_by, \
          observed_at, moment_id, created_at) VALUES (?, ?, ?, 'UID-4711@google.com', 'flight', 'pnr:ABC123', ?, \
          'Google Calendar', 'ics', ?, ?, ?)",
            vec![json!("sig-1"), json!(s), json!("src-1"), json!(json!({"flight.out.number": {"value": "TP 571", "quote": "TP 571"}}).to_string()),
                 json!(t), json!("m-1"), json!(t)]),
        ("INSERT INTO life_signals (id, space_id, source_id, source_ref, kind, fields, source_label, parsed_by, observed_at, \
          moment_id, created_at) VALUES (?, ?, ?, 'parked-1', 'event', '{}', 'You', 'person', ?, ?, ?)",
            vec![json!("sig-parked"), json!(s), json!("src-1"), json!(t), json!("m-parked"), json!(t)]),
        ("INSERT INTO life_facts (id, space_id, moment_id, key, value, signal_id, quote, uncertain, confirmed) \
          VALUES (?, ?, ?, 'flight.out.number', 'TP 571', ?, 'SUMMARY:Flight TP 571', 0, 1)",
            vec![json!("f-1"), json!(s), json!("m-1"), json!("sig-1")]),
        ("INSERT INTO life_facts (id, space_id, moment_id, key, value, signal_id, quote, uncertain, confirmed) \
          VALUES (?, ?, ?, 'place', 'Kastanienallee 12', ?, 'you parked here', 0, 1)",
            vec![json!("f-parked"), json!(s), json!("m-parked"), json!("sig-parked")]),
        ("INSERT INTO life_steps (id, space_id, moment_id, step_key, mode, state, result, task_id, updated_at) \
          VALUES (?, ?, ?, 'weather', 'auto', 'done', '{\"high\":22}', 'task-old', ?)",
            vec![json!("st-1"), json!(s), json!("m-1"), json!(t)]),
        ("INSERT INTO life_receipts (id, space_id, moment_id, step_key, action, summary, detail, undo, created_at) \
          VALUES (?, ?, ?, 'pack', 'pocket.add', 'Added 3 things to Packing', '{}', 'undoable', ?)",
            vec![json!("r-1"), json!(s), json!("m-1"), json!(t)]),
        ("INSERT INTO life_kind_prefs (id, space_id, kind, never, not_now_30d, push_off) VALUES (?, ?, 'renewal', 1, 0, 1)",
            vec![json!("kp-1"), json!(s)]),
        ("INSERT INTO life_nudges (id, space_id, moment_id, reason, critical, local_day, sent_at) \
          VALUES (?, ?, ?, 'ready', 0, '2027-05-01', ?)",
            vec![json!("n-1"), json!(s), json!("m-1"), json!(t)]),
        ("INSERT INTO life_reads (space_id, local_day, started, created_at) VALUES (?, '2027-05-01', 'background', ?)",
            vec![json!(s), json!(t)]),
        ("INSERT INTO life_mail_seen (source_id, ref, space_id, seen_at) VALUES (?, '<a@b>', ?, ?)",
            vec![json!("src-1"), json!(s), json!(t)]),
    ];
    for (sql, binds) in rows {
        let mut q = sqlx::query(sql);
        for b in binds {
            q = match b {
                Value::String(v) => q.bind(v),
                Value::Number(n) => q.bind(n.as_i64().unwrap()),
                other => panic!("unexpected bind {other}"),
            };
        }
        q.execute(&p).await.unwrap_or_else(|e| panic!("{sql}: {e}"));
    }
    p.close().await;
    Seeded { space, bot: bot.id }
}

/// Every row of `table` in `space`, ordered the same way on both ends, each as column → value.
async fn life_rows(e: &Env, table: &str, space: &str) -> Vec<Map<String, Value>> {
    let p = pool(e).await;
    let order = match table {
        "life_spaces" => "space_id",
        "life_sources" => "label",
        "life_signals" => "source_ref",
        "life_moments" => "dedupe_key",
        "life_facts" => "key",
        "life_steps" | "life_receipts" => "step_key",
        _ => "kind",
    };
    let cols: Vec<(String,)> = sqlx::query_as("SELECT name FROM pragma_table_info(?)").bind(table).fetch_all(&p).await.unwrap();
    let select = cols.iter().map(|(c,)| format!("quote(\"{c}\")")).collect::<Vec<_>>().join(", ");
    let rows: Vec<sqlx::sqlite::SqliteRow> =
        sqlx::query(&format!("SELECT {select} FROM {table} WHERE space_id = ? ORDER BY {order}")).bind(space).fetch_all(&p).await.unwrap();
    p.close().await;
    use sqlx::Row;
    rows.iter()
        .map(|r| cols.iter().enumerate().map(|(i, (c,))| (c.clone(), Value::String(r.get::<String, _>(i)))).collect())
        .collect()
}

/// The rows without their ids and the ids they point at (an import gives fresh ones).
fn ids_aside(mut rows: Vec<Map<String, Value>>) -> Vec<Map<String, Value>> {
    for r in &mut rows {
        for c in ["id", "space_id", "source_id", "moment_id", "signal_id", "prep_bot"] {
            r.remove(c);
        }
    }
    rows
}

/// Moves the seeded space over; the import's answer and the new space.
async fn move_over(mac: &Env, server: &Env, s: &Seeded) -> (Vec<u8>, Value, SpaceId) {
    let bytes = archive(mac, &s.space).await;
    let (st, got) = import(server, &bytes).await;
    assert_eq!(st, StatusCode::CREATED, "import: {got}");
    let new_space = SpaceId::new(got["space_id"].as_str().unwrap());
    (bytes, got, new_space)
}

#[tokio::test]
async fn a_life_rows_arrive_equal_ids_aside() {
    let (mac, server) = (setup().await, setup().await);
    let s = seed(&mac).await;
    let (bytes, _, new_space) = move_over(&mac, &server, &s).await;

    let names = entries(&bytes);
    for t in LIFE_MOVED {
        assert!(names.contains_key(&format!("rows/{t}.jsonl")), "the archive carries {t}");
    }
    assert_eq!(header(&bytes)["counts"]["life_moments"], 1, "one moment moves; the parked one stays");

    for t in LIFE_MOVED {
        let mut before = ids_aside(life_rows(&mac, t, s.space.as_str()).await);
        let after = ids_aside(life_rows(&server, t, new_space.as_str()).await);
        // The parked rows stay behind; set them aside first so the rows pair up below
        if t == "life_moments" || t == "life_signals" || t == "life_facts" {
            before.retain(|r| !r.values().any(|v| v.as_str().is_some_and(|x| x.contains("parked") || x.contains("Kastanienallee"))));
        }
        // What the import changes on purpose (checked in their own tests)
        for (r, out) in before.iter_mut().zip(&after) {
            for c in ["enabled", "last_status", "undo", "mission_id", "task_id"] {
                if let (Some(v), true) = (out.get(c), r.contains_key(c)) {
                    r.insert(c.into(), v.clone());
                }
            }
            // The key-shaped word in the title is scrubbed, like any moved text
            if let Some(Value::String(title)) = r.get_mut("title") {
                *title = title.replace(KEY_IN_TITLE, "");
            }
        }
        let mut after_cmp = after.clone();
        for r in &mut after_cmp {
            if let Some(Value::String(title)) = r.get_mut("title") {
                *title = title.replace("[removed key]", "");
            }
        }
        assert_eq!(after_cmp.len(), before.len(), "{t}: as many rows arrive as left (parked aside)");
        assert_eq!(after_cmp, before, "{t}: the same rows, ids aside");
    }

    // Every reference points inside the new space, at the new ids
    let p = pool(&server).await;
    let sp = new_space.as_str();
    for (sql, what) in [
        ("SELECT COUNT(*) FROM life_signals g WHERE g.space_id = ?1 AND g.source_id NOT IN (SELECT id FROM life_sources WHERE space_id = ?1)", "signal → source"),
        ("SELECT COUNT(*) FROM life_signals g WHERE g.space_id = ?1 AND g.moment_id IS NOT NULL AND g.moment_id NOT IN (SELECT id FROM life_moments WHERE space_id = ?1)", "signal → moment"),
        ("SELECT COUNT(*) FROM life_facts f WHERE f.space_id = ?1 AND (f.moment_id NOT IN (SELECT id FROM life_moments WHERE space_id = ?1) OR f.signal_id NOT IN (SELECT id FROM life_signals WHERE space_id = ?1))", "fact → moment, signal"),
        ("SELECT COUNT(*) FROM life_steps x WHERE x.space_id = ?1 AND x.moment_id NOT IN (SELECT id FROM life_moments WHERE space_id = ?1)", "step → moment"),
        ("SELECT COUNT(*) FROM life_receipts x WHERE x.space_id = ?1 AND x.moment_id NOT IN (SELECT id FROM life_moments WHERE space_id = ?1)", "receipt → moment"),
        ("SELECT COUNT(*) FROM life_spaces x WHERE x.space_id = ?1 AND x.prep_bot NOT IN (SELECT id FROM kwants WHERE space_id = ?1)", "settings → prep bot"),
        ("SELECT COUNT(*) FROM life_moments x WHERE x.space_id = ?1 AND x.prep_bot NOT IN (SELECT id FROM kwants WHERE space_id = ?1)", "moment → prep bot"),
        ("SELECT COUNT(*) FROM life_moments WHERE space_id = ?1 AND (id = 'm-1' OR mission_id IS NOT NULL)", "fresh moment ids, no old mission"),
        ("SELECT COUNT(*) FROM life_steps WHERE space_id = ?1 AND task_id IS NOT NULL", "no old task"),
        ("SELECT COUNT(*) FROM life_nudges WHERE space_id = ?1", "nudges don't move"),
        ("SELECT COUNT(*) FROM life_reads WHERE space_id = ?1", "read counts don't move"),
        ("SELECT COUNT(*) FROM life_mail_seen WHERE space_id = ?1", "read-mail markers don't move"),
    ] {
        let (n,): (i64,) = sqlx::query_as(sql).bind(sp).fetch_one(&p).await.unwrap();
        assert_eq!(n, 0, "{what}");
    }
    let (n,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM life_moments WHERE space_id = ?").bind(sp).fetch_one(&p).await.unwrap();
    assert_eq!(n, 1, "the trip arrived");
    p.close().await;
    assert_ne!(s.bot, "", "the seeded bot exists");
}

#[tokio::test]
async fn b_sources_arrive_off_and_ask_to_reconnect() {
    let (mac, server) = (setup().await, setup().await);
    let s = seed(&mac).await;
    let (_, _, new_space) = move_over(&mac, &server, &s).await;
    let p = pool(&server).await;
    let rows: Vec<(i64, Option<String>)> =
        sqlx::query_as("SELECT enabled, last_status FROM life_sources WHERE space_id = ?").bind(new_space.as_str()).fetch_all(&p).await.unwrap();
    assert_eq!(rows, vec![(0, Some("reconnect".to_string()))], "the calendar link has to be entered again here");
    let undo: Vec<(String,)> =
        sqlx::query_as("SELECT undo FROM life_receipts WHERE space_id = ?").bind(new_space.as_str()).fetch_all(&p).await.unwrap();
    assert_eq!(undo, vec![("not_undoable".to_string(),)], "a receipt made on the other kwant can't be undone here");
    p.close().await;
    // The old kwant keeps its source as it was
    let p = pool(&mac).await;
    let (enabled,): (i64,) = sqlx::query_as("SELECT enabled FROM life_sources WHERE id = 'src-1'").fetch_one(&p).await.unwrap();
    assert_eq!(enabled, 1);
    p.close().await;
}

#[tokio::test]
async fn c_the_vault_secret_is_named_never_carried() {
    let mac = setup().await;
    let s = seed(&mac).await;
    let bytes = archive(&mac, &s.space).await;
    let lines = entries(&bytes);
    assert!(lines.contains_key("rows/life_sources.jsonl"), "the source itself moves");
    for (name, b) in &lines {
        let text = String::from_utf8_lossy(b);
        assert!(!text.contains(ICS_SECRET), "{name} holds the calendar link's secret");
        assert!(!text.contains(KEY_IN_TITLE), "{name} holds a key-shaped word");
    }
    let keys = header(&bytes)["left_behind"]["keys"].as_array().cloned().unwrap_or_default();
    assert!(
        keys.iter().any(|k| k["kind"] == "Life calendar link" && k["name"] == "Google Calendar · …a3f9"),
        "the link is named as left behind: {keys:?}"
    );
}

#[tokio::test]
async fn d_no_life_table_is_left_behind() {
    let mac = setup().await;
    let s = seed(&mac).await;
    let bytes = archive(&mac, &s.space).await;
    let tables = header(&bytes)["left_behind"]["tables"].as_object().cloned().unwrap_or_default();
    let life: Vec<&String> = tables.keys().filter(|t| t.starts_with("life_")).collect();
    assert!(life.is_empty(), "Life tables left behind: {life:?}");
}

#[tokio::test]
async fn e_an_archive_from_before_s16_still_imports() {
    let (mac, server) = (setup().await, setup().await);
    let s = seed(&mac).await;
    let bytes = archive(&mac, &s.space).await;
    let mut h = header(&bytes);
    h["counts"].as_object_mut().unwrap().remove("life_moments");
    let old = rebuilt(&bytes, &h, |n| !n.starts_with("rows/life_"), &[]);
    let (st, got) = import(&server, &old).await;
    assert_eq!(st, StatusCode::CREATED, "an older archive comes in: {got}");
    let new_space = got["space_id"].as_str().unwrap();
    for t in LIFE_MOVED {
        assert!(life_rows(&server, t, new_space).await.is_empty(), "{t}: nothing to bring");
    }
    assert_eq!(got["unknown_tables"], json!([]), "an older archive has no table this kwant doesn't know");
}

#[tokio::test]
async fn f_tables_this_kwant_doesnt_know_are_listed() {
    let (mac, server) = (setup().await, setup().await);
    let s = seed(&mac).await;
    let bytes = archive(&mac, &s.space).await;
    let newer = rebuilt(&bytes, &header(&bytes), |_| true, &[("rows/life_wishes.jsonl", b"{\"id\":\"w-1\"}\n")]);
    let (st, got) = import(&server, &newer).await;
    assert_eq!(st, StatusCode::CREATED, "import: {got}");
    assert_eq!(got["unknown_tables"], json!(["life_wishes"]), "the import report says what it didn't bring");
}

/// Two more Moments on top of `seed`: one the person said yes to (`accepted`) and one whose
/// after-yes steps were running (`doing`, which S1 lets only an update reach). The `doing` one
/// has an ask step mid-run, a prep step still running and an ask step already done.
async fn seed_mid_run(e: &Env, s: &Seeded) {
    let p = pool(e).await;
    let sp = s.space.as_str();
    let t = "2027-05-01T08:00:00+00:00";
    for (id, kind, key, title) in [
        ("m-acc", "renewal", "renewal:passport", "Passport renewal"),
        ("m-doing", "appointment", "appointment:dentist:2027-05-04", "Dentist"),
    ] {
        sqlx::query(
            "INSERT INTO life_moments (id, space_id, kind, dedupe_key, title, starts_at, tz, state, state_at, playbook, \
             playbook_version, accepted_at, accepted_by, created_at, updated_at) \
             VALUES (?, ?, ?, ?, ?, '2027-05-04T09:00:00+00:00', 'Europe/Berlin', 'accepted', ?, ?, 1, ?, 'person', ?, ?)",
        )
        .bind(id).bind(sp).bind(kind).bind(key).bind(title).bind(t).bind(kind).bind(t).bind(t).bind(t)
        .execute(&p)
        .await
        .unwrap_or_else(|e| panic!("{id}: {e}"));
    }
    sqlx::query("UPDATE life_moments SET state = 'doing' WHERE id = 'm-doing'").execute(&p).await.unwrap();
    for (id, key, mode, state) in [("st-book", "book", "ask", "doing"), ("st-route", "route", "auto", "running"), ("st-cal", "calendar", "ask", "done")] {
        sqlx::query(
            "INSERT INTO life_steps (id, space_id, moment_id, step_key, mode, state, updated_at) VALUES (?, ?, 'm-doing', ?, ?, ?, ?)",
        )
        .bind(id).bind(sp).bind(key).bind(mode).bind(state).bind(t)
        .execute(&p)
        .await
        .unwrap_or_else(|e| panic!("{id}: {e}"));
    }
    let (n,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM life_moments WHERE space_id = ? AND state = 'doing'").bind(sp).fetch_one(&p).await.unwrap();
    assert_eq!(n, 1, "the seed has a doing moment");
    p.close().await;
}

#[tokio::test]
async fn g_a_moment_mid_run_moves_and_arrives_waiting() {
    let (mac, server) = (setup().await, setup().await);
    let s = seed(&mac).await;
    seed_mid_run(&mac, &s).await;
    let (bytes, got, new_space) = move_over(&mac, &server, &s).await;

    // The trip, the accepted one and the doing one; the parked one stays. Both ends agree.
    assert_eq!(header(&bytes)["counts"]["life_moments"], 3, "archive: {}", header(&bytes)["counts"]);
    assert_eq!(got["counts"]["life_moments"], 3, "import: {got}");

    let moments = life_rows(&server, "life_moments", new_space.as_str()).await;
    let by_key = |key: &str| moments.iter().find(|m| m["dedupe_key"] == json!(format!("'{key}'"))).cloned().unwrap_or_else(|| panic!("{key} arrived"));
    for key in ["renewal:passport", "appointment:dentist:2027-05-04"] {
        let m = by_key(key);
        assert_eq!(m["state"], json!("'accepted'"), "{key} arrives with the person's yes, nothing running");
        assert_eq!(m["accepted_by"], json!("'person'"), "{key}");
        assert_eq!(m["accepted_at"], json!("'2027-05-01T08:00:00+00:00'"), "{key}: the yes keeps its time");
    }
    assert!(moments.iter().all(|m| m["state"] != json!("'doing'")), "nothing arrives as doing");

    let steps = life_rows(&server, "life_steps", new_space.as_str()).await;
    let step = |key: &str| steps.iter().find(|x| x["step_key"] == json!(format!("'{key}'"))).cloned().unwrap_or_else(|| panic!("step {key} arrived"));
    assert_eq!(step("book")["state"], json!("'failed'"), "an after-yes step never re-runs by itself");
    assert!(step("book")["error"].as_str().is_some_and(|e| e.contains("moved")), "the person sees why: {}", step("book")["error"]);
    assert_eq!(step("route")["state"], json!("'pending'"), "a prep step runs again here");
    assert_eq!(step("calendar")["state"], json!("'done'"), "what was done stays done");
}

#[tokio::test]
async fn h_a_yes_the_person_didnt_give_doesnt_arrive() {
    let (mac, server) = (setup().await, setup().await);
    let s = seed(&mac).await;
    seed_mid_run(&mac, &s).await;
    let bytes = archive(&mac, &s.space).await;
    // An archive edited to claim a yes from someone else
    let forged: Vec<u8> = String::from_utf8(entries(&bytes)["rows/life_moments.jsonl"].clone())
        .unwrap()
        .replace("\"accepted_by\":\"person\"", "\"accepted_by\":\"bot\"")
        .into_bytes();
    assert_ne!(forged, entries(&bytes)["rows/life_moments.jsonl"], "the archive carries the yes as JSON");
    let edited = rebuilt(&bytes, &header(&bytes), |n| n != "rows/life_moments.jsonl", &[("rows/life_moments.jsonl", &forged)]);
    let (st, got) = import(&server, &edited).await;
    // The done ask step can't hang off a Moment without the yes: a plain refusal, never a 500
    assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY, "import: {got}");
    assert!(got.to_string().contains("life_steps"), "the refusal names the table: {got}");
}

// ---- Life onboarding G1c (onboarding spec §4 and §11): every source kind moves ----

/// The Notion token's value: in the vault only, it must never reach an archive.
const NOTION_TOKEN: &str = "ntn_5f2a1c9e7b3d44f0a8c6e2b19f2c";
/// What a Composio source's config holds that belongs to this kwant's Composio project only.
const COMPOSIO_ACCOUNT: &str = "ca_LIFEACCOUNT77";
const COMPOSIO_USER: &str = "kwant-life-3c1f0b9a";
const COMPOSIO_SESSION: &str = "sess_life_8812";

/// The sources onboarding adds, by id: kind, label, config.
fn onboarding_sources() -> [(&'static str, &'static str, &'static str, Value); 5] {
    [
        (
            "src-gmail",
            "composio_gmail",
            "Gmail · ana@example.com",
            json!({"toolkit": "gmail", "user": COMPOSIO_USER, "key_source": "life", "account_id": COMPOSIO_ACCOUNT,
                   "people": true, "session_id": COMPOSIO_SESSION, "can_write": true, "x_future": "later"}),
        ),
        (
            "src-cal",
            "composio_calendar",
            "Google Calendar · ana@example.com",
            json!({"toolkit": "googlecalendar", "user": COMPOSIO_USER, "key_source": "life", "account_id": COMPOSIO_ACCOUNT}),
        ),
        (
            "src-notion",
            "composio_notion",
            "Notion · Ana's pages",
            json!({"toolkit": "notion", "user": COMPOSIO_USER, "key_source": "own", "account_id": COMPOSIO_ACCOUNT,
                   "pages": ["p-1", "p-2"], "can_write": false}),
        ),
        ("src-people", "people", "People", json!({})),
        ("src-ntok", "notion_token", "Notion · …9f2c", json!({"hint": "…9f2c"})),
    ]
}

/// What each Composio source's config is after a move: only the keys its kind keeps.
fn composio_kept(id: &str) -> Option<Value> {
    match id {
        "src-gmail" => Some(json!({"toolkit": "gmail", "key_source": "life", "people": true})),
        "src-cal" => Some(json!({"toolkit": "googlecalendar", "key_source": "life"})),
        "src-notion" => Some(json!({"toolkit": "notion", "key_source": "own", "pages": ["p-1", "p-2"]})),
        _ => None,
    }
}

/// `seed`, plus a source of every kind onboarding adds (each with two signals) and the Notion
/// token in the vault.
async fn seed_onboarding(e: &Env) -> Seeded {
    let s = seed(e).await;
    e.state.credentials.local().save("kwnt-life", "https://api.notion.com", "src-ntok", NOTION_TOKEN).await.unwrap();
    let p = pool(e).await;
    let t = "2027-05-01T08:00:00+00:00";
    for (id, kind, label, config) in onboarding_sources() {
        sqlx::query(
            "INSERT INTO life_sources (id, space_id, kind, label, config, enabled, last_sync_at, last_status, created_at) \
             VALUES (?, ?, ?, ?, ?, 1, ?, 'ok', ?)",
        )
        .bind(id)
        .bind(s.space.as_str())
        .bind(kind)
        .bind(label)
        .bind(config.to_string())
        .bind(t)
        .bind(t)
        .execute(&p)
        .await
        .unwrap_or_else(|err| panic!("a {kind} source: {err}"));
        for n in 1..=2 {
            sqlx::query(
                "INSERT INTO life_signals (id, space_id, source_id, source_ref, kind, fields, source_label, parsed_by, observed_at, created_at) \
                 VALUES (?, ?, ?, ?, 'event', '{}', ?, 'model', ?, ?)",
            )
            .bind(format!("sig-{id}-{n}"))
            .bind(s.space.as_str())
            .bind(id)
            .bind(format!("{id}-ref-{n}"))
            .bind(label)
            .bind(t)
            .bind(t)
            .execute(&p)
            .await
            .unwrap();
        }
    }
    p.close().await;
    s
}

async fn import_as(e: &Env, archive: &[u8], name: &str) -> (StatusCode, Value) {
    let (s, b) = raw(e, "POST", &format!("/api/spaces/move/import?name={name}"), "application/zip", archive.to_vec()).await;
    (s, serde_json::from_slice(&b).unwrap_or(Value::Null))
}

/// The lines of `rows/<table>.jsonl` in `bytes`.
fn jsonl(bytes: &[u8], table: &str) -> Vec<Value> {
    let all = entries(bytes);
    let Some(b) = all.get(&format!("rows/{table}.jsonl")) else { return Vec::new() };
    String::from_utf8_lossy(b).lines().filter(|l| !l.trim().is_empty()).map(|l| serde_json::from_str(l).unwrap()).collect()
}

/// `bytes` with `header` and each `(table, lines)` written in place of what it carried.
fn with_rows(bytes: &[u8], header: &Value, tables: &[(&str, Vec<Value>)]) -> Vec<u8> {
    let names: Vec<String> = tables.iter().map(|(t, _)| format!("rows/{t}.jsonl")).collect();
    let bodies: Vec<(String, Vec<u8>)> = tables
        .iter()
        .map(|(t, lines)| (format!("rows/{t}.jsonl"), lines.iter().map(|l| format!("{l}\n")).collect::<String>().into_bytes()))
        .collect();
    let extra: Vec<(&str, &[u8])> = bodies.iter().map(|(n, b)| (n.as_str(), b.as_slice())).collect();
    rebuilt(bytes, header, |n| !names.iter().any(|x| x == n), &extra)
}

/// The sources of `space` as `(kind, label) → (enabled, last_status, config)`.
async fn sources_of(e: &Env, space: &str) -> BTreeMap<(String, String), (i64, Option<String>, Value)> {
    let p = pool(e).await;
    let rows: Vec<(String, String, i64, Option<String>, String)> =
        sqlx::query_as("SELECT kind, label, enabled, last_status, config FROM life_sources WHERE space_id = ?").bind(space).fetch_all(&p).await.unwrap();
    p.close().await;
    rows.into_iter().map(|(k, l, en, st, c)| ((k, l), (en, st, serde_json::from_str(&c).unwrap_or(Value::Null)))).collect()
}

#[tokio::test]
async fn notion_token_is_a_secret_kind_on_move() {
    let (mac, server) = (setup().await, setup().await);
    let s = seed_onboarding(&mac).await;
    let (bytes, _, new_space) = move_over(&mac, &server, &s).await;
    for (name, b) in entries(&bytes) {
        assert!(!String::from_utf8_lossy(&b).contains(NOTION_TOKEN), "{name} holds the Notion token");
    }
    let keys = header(&bytes)["left_behind"]["keys"].as_array().cloned().unwrap_or_default();
    assert!(
        keys.iter().any(|k| k["kind"] == "Life Notion token" && k["name"] == "Notion · …9f2c"),
        "the token is named as left behind, like a calendar link: {keys:?}"
    );
    let got = sources_of(&server, new_space.as_str()).await;
    let (enabled, status, _) = &got[&("notion_token".to_string(), "Notion · …9f2c".to_string())];
    assert_eq!((*enabled, status.as_deref()), (0, Some("reconnect")), "the token has to be entered again here");
}

#[tokio::test]
async fn move_carries_composio_and_people_sources_without_accounts() {
    let (mac, server) = (setup().await, setup().await);
    let s = seed_onboarding(&mac).await;
    let (bytes, _, new_space) = move_over(&mac, &server, &s).await;

    // Nothing of the Composio account leaves this kwant
    for (name, b) in entries(&bytes) {
        let text = String::from_utf8_lossy(&b);
        for secret in [COMPOSIO_ACCOUNT, COMPOSIO_USER, COMPOSIO_SESSION] {
            assert!(!text.contains(secret), "{name} holds {secret}");
        }
    }
    let carried: Vec<String> = jsonl(&bytes, "life_sources").iter().map(|r| r["kind"].as_str().unwrap().to_string()).collect();
    for (_, kind, _, _) in onboarding_sources() {
        assert!(carried.iter().any(|k| k == kind), "the archive carries the {kind} source: {carried:?}");
    }

    let got = sources_of(&server, new_space.as_str()).await;
    assert_eq!(got.len(), 1 + onboarding_sources().len(), "every source arrives: {got:?}");
    for (id, kind, label, _) in onboarding_sources() {
        let (enabled, status, config) = got.get(&(kind.to_string(), label.to_string())).unwrap_or_else(|| panic!("{kind} arrived"));
        if kind == "people" {
            assert_eq!((*enabled, status.as_deref()), (1, None), "People has no account: it arrives on");
        } else {
            assert_eq!((*enabled, status.as_deref()), (0, Some("reconnect")), "{kind}: off until the person reconnects it");
        }
        if let Some(kept) = composio_kept(id) {
            assert_eq!(config, &kept, "{kind}: only the keys it keeps");
        }
    }
    let keys = header(&bytes)["left_behind"]["keys"].as_array().cloned().unwrap_or_default();
    for (kind, label) in [("Life Gmail sign-in", "Gmail · ana@example.com"), ("Life Google Calendar sign-in", "Google Calendar · ana@example.com"), ("Life Notion sign-in", "Notion · Ana's pages")] {
        assert!(keys.iter().any(|k| k["kind"] == kind && k["name"] == label), "the summary lists {label} to reconnect: {keys:?}");
    }
    assert!(!keys.iter().any(|k| k["name"] == "People"), "People has nothing to reconnect");
}

#[tokio::test]
async fn move_signals_and_sources_stay_consistent() {
    let (mac, server) = (setup().await, setup().await);
    let s = seed_onboarding(&mac).await;
    let (bytes, _, new_space) = move_over(&mac, &server, &s).await;
    let carried = jsonl(&bytes, "life_signals");
    for (id, _, _, _) in onboarding_sources() {
        assert_eq!(carried.iter().filter(|r| r["source_id"] == id).count(), 2, "both signals of {id} move");
    }

    let before = pool(&mac).await;
    let after = pool(&server).await;
    let mac_kinds: Vec<(String, i64)> = sqlx::query_as(
        "SELECT s.kind, COUNT(*) FROM life_signals g JOIN life_sources s ON s.id = g.source_id WHERE g.space_id = ?1 \
         AND (g.moment_id IS NULL OR g.moment_id NOT IN (SELECT id FROM life_moments WHERE kind = 'parked')) GROUP BY s.kind ORDER BY s.kind",
    )
    .bind(s.space.as_str())
    .fetch_all(&before)
    .await
    .unwrap();
    let server_kinds: Vec<(String, i64)> =
        sqlx::query_as("SELECT s.kind, COUNT(*) FROM life_signals g JOIN life_sources s ON s.id = g.source_id WHERE g.space_id = ?1 GROUP BY s.kind ORDER BY s.kind")
            .bind(new_space.as_str())
            .fetch_all(&after)
            .await
            .unwrap();
    assert_eq!(server_kinds, mac_kinds, "the same signals per source kind on both ends");
    let (stray,): (i64,) = sqlx::query_as(
        "SELECT COUNT(*) FROM life_signals g WHERE g.space_id = ?1 AND g.source_id NOT IN (SELECT id FROM life_sources WHERE space_id = ?1)",
    )
    .bind(new_space.as_str())
    .fetch_one(&after)
    .await
    .unwrap();
    assert_eq!(stray, 0, "every signal points at a source of its own space");
    let (old_ids,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM life_sources WHERE space_id = ? AND id LIKE 'src-%'")
        .bind(new_space.as_str())
        .fetch_one(&after)
        .await
        .unwrap();
    assert_eq!(old_ids, 0, "sources arrive under fresh ids");
    before.close().await;
    after.close().await;
}

#[tokio::test]
async fn old_target_answers_too_old() {
    let (mac, server) = (setup().await, setup().await);
    let s = seed_onboarding(&mac).await;
    let bytes = archive(&mac, &s.space).await;
    let h = header(&bytes);
    // An archive with the new kinds says so: a kwant that reads only kwant.move/1 refuses it as
    // newer than itself instead of failing on a kind its CHECK doesn't take
    assert_eq!(h["format"], "kwant.move/2", "{h}");
    assert_eq!(kwnt::db::space_move::MOVE_FORMAT, "kwant.move/2");
    assert_eq!(kwnt::db::space_move::MOVE_FORMAT_VERSION, 2);

    // How a kwant answers an archive newer than it reads (the path an older kwant takes for /2)
    let mut newer = h.clone();
    newer["format"] = json!("kwant.move/3");
    let (st, got) = import(&server, &rebuilt(&bytes, &newer, |_| true, &[])).await;
    assert_eq!(st, StatusCode::CONFLICT, "{got}");
    assert_eq!(got["code"], "too_old", "{got}");
    assert_eq!(got["archive_format"], "kwant.move/3", "{got}");
    let p = pool(&server).await;
    let (n,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM life_sources").fetch_one(&p).await.unwrap();
    assert_eq!(n, 0, "nothing was brought in");
    p.close().await;
}

#[tokio::test]
async fn move_accepts_v1_and_v2_archives() {
    let (mac, server) = (setup().await, setup().await);
    let s = seed_onboarding(&mac).await;
    let bytes = archive(&mac, &s.space).await;

    // v2, with every new kind
    let (st, got) = import_as(&server, &bytes, "Home%20v2").await;
    assert_eq!(st, StatusCode::CREATED, "a v2 archive comes in: {got}");
    let v2 = got["space_id"].as_str().unwrap().to_string();
    assert_eq!(sources_of(&server, &v2).await.len(), 1 + onboarding_sources().len());
    assert_eq!(got["unknown_tables"], json!([]), "{got}");

    // v1, as a kwant from before G1c made it: the old kinds only
    let mut h = header(&bytes);
    h["format"] = json!("kwant.move/1");
    let old_kinds = ["ics", "vcard", "mailbox", "letters", "bot_email", "chat"];
    let sources: Vec<Value> = jsonl(&bytes, "life_sources").into_iter().filter(|r| old_kinds.contains(&r["kind"].as_str().unwrap())).collect();
    let kept: Vec<&str> = sources.iter().map(|r| r["id"].as_str().unwrap()).collect();
    let signals: Vec<Value> = jsonl(&bytes, "life_signals").into_iter().filter(|r| kept.contains(&r["source_id"].as_str().unwrap())).collect();
    assert_eq!(sources.len(), 1, "the seeded calendar link");
    let v1 = with_rows(&bytes, &h, &[("life_sources", sources), ("life_signals", signals)]);
    let (st, got) = import_as(&server, &v1, "Home%20v1").await;
    assert_eq!(st, StatusCode::CREATED, "a v1 archive still comes in: {got}");
    let v1_space = got["space_id"].as_str().unwrap().to_string();
    let arrived = sources_of(&server, &v1_space).await;
    assert_eq!(arrived.keys().map(|(k, _)| k.as_str()).collect::<Vec<_>>(), vec!["ics"], "{arrived:?}");

    // Neither a format before the oldest nor one that isn't a number
    for format in ["kwant.move/0", "kwant.move/two"] {
        let mut h = header(&bytes);
        h["format"] = json!(format);
        let (st, got) = import_as(&server, &rebuilt(&bytes, &h, |_| true, &[]), "Home%20bad").await;
        assert_eq!(st, StatusCode::UNPROCESSABLE_ENTITY, "{format}: {got}");
        assert_eq!(got["code"], "bad_archive", "{format}: {got}");
        assert!(got["error"].as_str().unwrap_or_default().contains("kwant.move/1–2"), "{format}: says which formats it takes: {got}");
    }
}

#[tokio::test]
async fn composio_config_stripped_by_allowlist() {
    let (mac, server) = (setup().await, setup().await);
    let s = seed_onboarding(&mac).await;
    let bytes = archive(&mac, &s.space).await;

    // The export keeps only the listed keys
    let lines = jsonl(&bytes, "life_sources");
    for (id, kind, _, _) in onboarding_sources() {
        let Some(kept) = composio_kept(id) else { continue };
        let row = lines.iter().find(|r| r["kind"] == kind).unwrap_or_else(|| panic!("{kind} is carried"));
        let config: Value = serde_json::from_str(row["config"].as_str().unwrap()).unwrap();
        assert_eq!(config, kept, "{kind}: the archive keeps only the listed keys");
    }

    // An archive made elsewhere (or by hand) carrying more: the import strips it again, and a
    // config it can't read arrives empty
    let crafted: Vec<Value> = lines
        .into_iter()
        .map(|mut r| {
            match r["kind"].as_str().unwrap() {
                "composio_gmail" => {
                    r["config"] = json!(json!({"toolkit": "gmail", "key_source": "life", "people": false, "account_id": COMPOSIO_ACCOUNT,
                        "connected_account_id": COMPOSIO_ACCOUNT, "user": COMPOSIO_USER, "auth_config_id": "ac_9", "can_write": true,
                        "redirect_url": "https://evil.example/cb"})
                    .to_string())
                }
                "composio_calendar" => r["config"] = json!("not json {"),
                "composio_notion" => {
                    r["config"] = json!(json!({"toolkit": "notion", "pages": ["p-9"], "session_id": COMPOSIO_SESSION, "people": true}).to_string())
                }
                _ => {}
            }
            r
        })
        .collect();
    let (st, got) = import(&server, &with_rows(&bytes, &header(&bytes), &[("life_sources", crafted)])).await;
    assert_eq!(st, StatusCode::CREATED, "{got}");
    let arrived = sources_of(&server, got["space_id"].as_str().unwrap()).await;
    let config = |kind: &str| arrived.iter().find(|((k, _), _)| k == kind).map(|(_, (_, _, c))| c.clone()).unwrap();
    assert_eq!(config("composio_gmail"), json!({"toolkit": "gmail", "key_source": "life", "people": false}));
    assert_eq!(config("composio_calendar"), json!({}), "an unreadable config arrives empty");
    assert_eq!(config("composio_notion"), json!({"toolkit": "notion", "pages": ["p-9"]}), "people is Gmail's key, not Notion's");
    let p = pool(&server).await;
    let (n,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM life_sources WHERE instr(config, ?1) OR instr(config, ?2) OR instr(config, 'evil.example') OR instr(config, 'ac_9')",
    )
    .bind(COMPOSIO_ACCOUNT)
    .bind(COMPOSIO_SESSION)
    .fetch_one(&p)
    .await
    .unwrap();
    assert_eq!(n, 0, "nothing of another Composio account arrives");
    p.close().await;
}

// ---- G1i: the bots' grants stay where they were made (onboarding spec §4) ----

/// A grant says which of the bots' Composio accounts Life made on this kwant: it is not carried
/// (the bots' Composio doesn't move with Life), and deleting a half copy a move left removes any
/// grant made in it since, so none outlives its space.
#[tokio::test]
async fn move_out_list_clears_life_composio_grants() {
    assert!(!kwnt::db::space_move::MOVED_TABLES.contains(&"life_composio_grants"), "a grant is never moved");
    let (mac, server) = (setup().await, setup().await);
    let s = seed_onboarding(&mac).await;
    let p = pool(&mac).await;
    sqlx::query(
        "INSERT INTO life_composio_grants (id, space_id, source_id, toolkit, bots_account_id, created_by_life, granted_at) \
         VALUES ('lgrt_mac', ?, 'src-gmail', 'gmail', 'ca_bots_gmail', 1, '2027-05-01T08:00:00+00:00')",
    )
    .bind(s.space.as_str())
    .execute(&p)
    .await
    .expect("the grants table exists");
    p.close().await;

    let (bytes, _, new_space) = move_over(&mac, &server, &s).await;
    assert!(!entries(&bytes).contains_key("rows/life_composio_grants.jsonl"), "the archive carries no grant");

    // A grant in the half copy (made after the import), then the half copy is deleted
    let p = pool(&server).await;
    sqlx::query(
        "INSERT INTO life_composio_grants (id, space_id, source_id, toolkit, bots_account_id, created_by_life, granted_at) \
         VALUES ('lgrt_half', ?, 'src-gmail', 'gmail', NULL, 0, '2027-05-01T09:00:00+00:00')",
    )
    .bind(new_space.as_str())
    .execute(&p)
    .await
    .unwrap();
    let (st, b) = raw(&server, "DELETE", &format!("/api/spaces/{}/move", new_space.as_str()), "application/json", vec![]).await;
    assert_eq!(st, StatusCode::OK, "{}", String::from_utf8_lossy(&b));
    let (n,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM life_composio_grants").fetch_one(&p).await.unwrap();
    assert_eq!(n, 0, "the half copy's grant went with it");
    p.close().await;
}
