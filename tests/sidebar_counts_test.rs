//! new-look-layers-counts: the sidebar's honest counts. Each channel in `GET /api/channels` has
//! `unread` (bot messages after the person's read marker, set by `POST /api/channels/:id/read`),
//! every channel starts read after the update, and `GET /api/missions/insights` has
//! `open_missions_now` while the Mission board is on.

mod common;

use common::*;
use kwnt::db::missions::NewMission;
use kwnt::db::models::NewMessage;
use kwnt::db::spaces::SpaceId;
use kwnt::db::Database;
use serde_json::{json, Value};
use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};
use std::path::Path;
use std::str::FromStr;

async fn say(db: &Database, channel: &str, role: &str, sender: &str, text: &str) -> String {
    let m = NewMessage {
        channel_id: Some(channel.into()),
        direct_kwant_id: None,
        sender_role: role.into(),
        sender_id: sender.into(),
        text: text.into(),
        reasoning_content: None,
        tool_calls: None,
        tokens_used: 0,
    };
    db.insert_message(&m).await.unwrap().id
}

async fn new_channel(env: &Env, name: &str) -> String {
    let (s, v) = call(&env.app, "POST", "/api/channels", Some(json!({"name": name, "member_kwants": [env.a]}))).await;
    assert_eq!(s.as_u16(), 200, "{v}");
    v["id"].as_str().unwrap().to_string()
}

/// The channel's entry in `GET /api/channels`.
async fn listed(env: &Env, id: &str) -> Value {
    let (s, v) = call(&env.app, "GET", "/api/channels", None).await;
    assert_eq!(s.as_u16(), 200, "{v}");
    v.as_array().unwrap().iter().find(|c| c["id"] == id).cloned().unwrap_or_else(|| panic!("{id} not listed: {v}"))
}

async fn unread(env: &Env, id: &str) -> Value {
    listed(env, id).await["unread"].clone()
}

async fn read(env: &Env, id: &str, body: Option<Value>) -> (u16, Value) {
    let (s, v) = call(&env.app, "POST", &format!("/api/channels/{id}/read"), body).await;
    (s.as_u16(), v)
}

#[tokio::test]
async fn bot_replies_count_as_unread_until_the_person_reads_the_channel() {
    let env = setup().await;
    let db = &env.state.db;
    let ch = new_channel(&env, "ops").await;
    assert_eq!(unread(&env, &ch).await, json!(0), "a new channel starts read");

    say(db, &ch, "kwant", &env.a, "first").await;
    say(db, &ch, "kwant", &env.a, "second").await;
    assert_eq!(unread(&env, &ch).await, json!(2), "two bot replies after the marker");
    // The person's own messages never count
    say(db, &ch, "user", "person", "thanks").await;
    assert_eq!(unread(&env, &ch).await, json!(2));
    // Every other channel field is still there (additive)
    let entry = listed(&env, &ch).await;
    for field in ["name", "lead_kwant_id", "member_kwants", "routing_mode", "space_id"] {
        assert!(entry.get(field).is_some(), "{field} missing: {entry}");
    }

    let (s, v) = read(&env, &ch, None).await;
    assert_eq!(s, 200, "{v}");
    assert_eq!(v, json!({"channel_id": ch, "unread": 0}));
    assert_eq!(unread(&env, &ch).await, json!(0), "reading the channel clears it");

    say(db, &ch, "kwant", &env.a, "third").await;
    assert_eq!(unread(&env, &ch).await, json!(1), "a reply after the read counts again");
}

#[tokio::test]
async fn reading_up_to_a_message_never_moves_the_marker_back() {
    let env = setup().await;
    let db = &env.state.db;
    let ch = new_channel(&env, "ops").await;
    let other = new_channel(&env, "web").await;
    let m1 = say(db, &ch, "kwant", &env.a, "one").await;
    let m2 = say(db, &ch, "kwant", &env.a, "two").await;
    let m3 = say(db, &ch, "kwant", &env.a, "three").await;
    let elsewhere = say(db, &other, "kwant", &env.a, "in web").await;

    let (s, v) = read(&env, &ch, Some(json!({"message_id": m2}))).await;
    assert_eq!((s, v["unread"].clone()), (200, json!(1)), "read up to m2 leaves m3: {v}");
    // An older tab posting late: the marker stays at m2
    let (s, v) = read(&env, &ch, Some(json!({"message_id": m1}))).await;
    assert_eq!((s, v["unread"].clone()), (200, json!(1)), "{v}");
    assert_eq!(unread(&env, &ch).await, json!(1));

    // A message of another channel, an unknown one, an unknown channel, a bad body
    assert_eq!(read(&env, &ch, Some(json!({"message_id": elsewhere}))).await.0, 404);
    assert_eq!(read(&env, &ch, Some(json!({"message_id": "msg_nope"}))).await.0, 404);
    assert_eq!(read(&env, "ch_nope", None).await.0, 404);
    assert_eq!(read(&env, &ch, Some(json!(["not", "an", "object"]))).await.0, 400);
    assert_eq!(unread(&env, &ch).await, json!(1), "refused calls change nothing");
    assert_eq!(unread(&env, &other).await, json!(1), "each channel has its own marker");

    let (s, v) = read(&env, &ch, Some(json!({"message_id": m3}))).await;
    assert_eq!((s, v["unread"].clone()), (200, json!(0)), "{v}");
}

async fn raw(dir: &Path) -> sqlx::SqlitePool {
    // As an import writes rows: the bots they name may not be here
    let opts = SqliteConnectOptions::from_str(&format!("sqlite://{}", dir.join("kwnt.db").display())).unwrap().foreign_keys(false);
    SqlitePoolOptions::new().max_connections(1).connect_with(opts).await.unwrap()
}

#[tokio::test]
async fn the_update_marks_every_existing_channel_read() {
    let tmp = tempfile::tempdir().unwrap();
    let space = SpaceId::default_space();
    let db = Database::init(tmp.path()).await.unwrap();
    let general = db.general_channel(&space).await.unwrap().expect("#general").id;
    for n in 0..5 {
        say(&db, &general, "kwant", "k_old", &format!("old reply {n}")).await;
    }
    drop(db);
    // As the release before this one left it: no markers, no triggers
    let pool = raw(tmp.path()).await;
    for sql in ["DROP TRIGGER channel_reads_new_channel", "DROP TRIGGER channel_reads_channel_gone", "DROP TABLE channel_reads"] {
        sqlx::query(sql).execute(&pool).await.unwrap();
    }
    pool.close().await;

    let db = Database::init(tmp.path()).await.unwrap();
    let counts = db.channel_unread_counts(&space).await.unwrap();
    assert_eq!(counts.get(&general), Some(&0), "no wall of badges after the update: {counts:?}");
    say(&db, &general, "kwant", "k_old", "new reply").await;
    assert_eq!(db.channel_unread(&general).await.unwrap(), 1);
    // A second start changes nothing
    drop(db);
    let db = Database::init(tmp.path()).await.unwrap();
    assert_eq!(db.channel_unread(&general).await.unwrap(), 1);
}

#[tokio::test]
async fn history_copied_in_with_a_channel_is_read_and_a_deleted_channel_drops_its_marker() {
    let tmp = tempfile::tempdir().unwrap();
    let space = SpaceId::default_space();
    let db = Database::init(tmp.path()).await.unwrap();
    let pool = raw(tmp.path()).await;
    // As an import or a moved-in space writes it: the channel, then its old messages
    sqlx::query(
        "INSERT INTO channels (id, name, lead_kwant_id, member_kwants, routing_mode, space_id) \
         VALUES ('c_moved', 'moved', 'k_x', '[\"k_x\"]', 'auto', ?)",
    )
    .bind(space.as_str())
    .execute(&pool)
    .await
    .unwrap();
    for n in 0..3 {
        sqlx::query(
            "INSERT INTO messages (id, channel_id, sender_role, sender_id, text, created_at) \
             VALUES (?, 'c_moved', 'kwant', 'k_x', 'old', '2026-01-02 03:04:05')",
        )
        .bind(format!("m_old_{n}"))
        .execute(&pool)
        .await
        .unwrap();
    }
    assert_eq!(db.channel_unread("c_moved").await.unwrap(), 0, "copied history is read");
    say(&db, "c_moved", "kwant", "k_x", "new").await;
    assert_eq!(db.channel_unread("c_moved").await.unwrap(), 1);

    sqlx::query("DELETE FROM channels WHERE id = 'c_moved'").execute(&pool).await.unwrap();
    let (left,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM channel_reads WHERE channel_id = 'c_moved'").fetch_one(&pool).await.unwrap();
    assert_eq!(left, 0, "the marker goes with its channel");
}

#[tokio::test]
async fn insights_count_open_missions_only_while_the_board_is_on() {
    let env = setup().await;
    let db = &env.state.db;
    let space = SpaceId::default_space();
    let mut ids = Vec::new();
    for (title, status) in [("Draft one", "draft"), ("Active one", "active"), ("Active two", "active"), ("Finished", "active"), ("Dropped", "draft")] {
        let m = NewMission {
            title: title.into(),
            goal: "g".into(),
            status: status.into(),
            lead_kwant_id: env.a.clone(),
            workspace_path: env.tmp.path().join("m").to_string_lossy().into(),
            created_by: "person".into(),
            ..Default::default()
        };
        ids.push(db.create_mission(&space, &m).await.unwrap().id);
    }
    assert!(db.set_mission_status(&ids[3], "active", "done", Some("person")).await.unwrap());
    assert!(db.set_mission_status(&ids[4], "draft", "cancelled", Some("person")).await.unwrap());

    let (s, v) = call(&env.app, "GET", "/api/missions/insights", None).await;
    assert_eq!(s.as_u16(), 200, "{v}");
    assert_eq!(v["open_missions_now"], json!(3), "draft and active, not done or cancelled: {v}");
    assert!(v.get("needs_you_now").is_some(), "existing fields stay: {v}");

    db.set_setting("mission_board", "off").await.unwrap();
    let (s, v) = call(&env.app, "GET", "/api/missions/insights", None).await;
    assert_eq!(s.as_u16(), 200, "{v}");
    assert_eq!(v["open_missions_now"], Value::Null, "no count while the board is off: {v}");
}
