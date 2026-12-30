//! archived-channel-quiet: an archived channel is read-only. Nothing starts there, nothing is
//! posted there and nobody is reminded about it; its history stays, and it can be restored.
//! Deleting a team is what archives its chat. A fake claude CLI answers the turns.

mod common;

use axum::{http::StatusCode, Router};
use chrono::{DateTime, Duration, Utc};
use common::{call, call_tool_marker, invocations_with, messages, setup, wait_for};
use kwnt::{
    broker::PermissionBroker,
    config::Config,
    db::{
        models::NewMessage,
        parked::NewParkedTurn,
        questions::{QuestionPlace, QuestionReason},
        threads::NewDelegation,
        waiting::NewWaitingItem,
        Database,
    },
    router::LayaRouter,
    server::{create_router, questions, scheduler, AppState},
    tools::ToolRunner,
};
use serde_json::{json, Value};
use sqlx::sqlite::{SqliteConnectOptions, SqlitePool, SqlitePoolOptions};
use std::path::Path;

async fn ok(app: &Router, method: &str, uri: &str, body: Option<Value>) -> Value {
    let (s, v) = call(app, method, uri, body).await;
    assert!(s.is_success(), "{method} {uri}: {s} {v}");
    v
}

fn id(v: &Value) -> String {
    v["id"].as_str().unwrap_or_else(|| panic!("no id: {v}")).to_string()
}

/// A team led by `bot`: its id and its chat's id.
async fn team(app: &Router, space: &str, bot: &str, name: &str) -> (String, String) {
    let body = json!({"name": name, "description": "x", "lead_kwant_id": bot, "member_kwants": [bot]});
    let t = ok(app, "POST", &format!("/api/teams?space={space}"), Some(body)).await;
    let chats = ok(app, "GET", &format!("/api/channels?space={space}"), None).await;
    let chat = chats.as_array().unwrap().iter().find(|c| c["name"] == format!("team-{name}")).map(id);
    (id(&t), chat.unwrap_or_else(|| panic!("no chat for {name}: {chats}")))
}

fn daily(bot: &str, channel: Option<&str>, name: &str) -> Value {
    json!({"kwant_id": bot, "channel_id": channel, "name": name, "instructions": format!("Make today's video. {name}"),
        "schedule": {"type": "daily", "time": "09:00", "tz": "Europe/Kyiv"}})
}

async fn channel(app: &Router, space: &str, chat: &str) -> Value {
    let chats = ok(app, "GET", &format!("/api/channels?space={space}"), None).await;
    chats.as_array().unwrap().iter().find(|c| c["id"] == chat).cloned().unwrap_or_else(|| panic!("no channel {chat}: {chats}"))
}

async fn routine(app: &Router, r: &str) -> Value {
    ok(app, "GET", &format!("/api/routines/{r}"), None).await
}

fn said(chat: &str, text: &str) -> NewMessage {
    NewMessage {
        channel_id: Some(chat.into()),
        direct_kwant_id: None,
        sender_role: "user".into(),
        sender_id: "person".into(),
        text: text.into(),
        reasoning_content: None,
        tool_calls: None,
        tokens_used: 0,
    }
}

/// A kwant on `dir`, as a start of the app opens it.
async fn kwant_on(dir: &Path) -> (AppState, Router) {
    let db = Database::init(dir).await.unwrap();
    let config = Config {
        data_dir: dir.to_path_buf(),
        laya_url: "http://127.0.0.1:9".into(),
        browser_cdp_url: Some("http://127.0.0.1:9".into()),
        ..Config::default()
    };
    let state = AppState::new(
        config.clone(),
        db,
        ToolRunner::new(dir.join("workspace")),
        PermissionBroker::new(),
        LayaRouter::new(config.laya_url.clone()),
    );
    let app = create_router(state.clone());
    (state, app)
}

async fn raw(dir: &Path) -> SqlitePool {
    let opts = SqliteConnectOptions::new().filename(dir.join("kwnt.db")).foreign_keys(false);
    SqlitePoolOptions::new().max_connections(1).connect_with(opts).await.unwrap()
}

/// Takes the two columns away, so the database is as the release before them left it.
async fn before_the_migration(dir: &Path) {
    let pool = raw(dir).await;
    for (table, column) in [("channels", "archived_at"), ("routines", "paused_by_channel_archive")] {
        let has = "SELECT COUNT(*) FROM pragma_table_info(?) WHERE name = ?";
        let n: i64 = sqlx::query_scalar(has).bind(table).bind(column).fetch_one(&pool).await.unwrap();
        if n > 0 {
            sqlx::query(&format!("ALTER TABLE {table} DROP COLUMN {column}")).execute(&pool).await.unwrap();
        }
    }
    pool.close().await;
}

/// The default space's id and its first bot.
async fn home(app: &Router) -> (String, String) {
    let bots = ok(app, "GET", "/api/kwants", None).await;
    let bot = &bots.as_array().unwrap()[0];
    (bot["space_id"].as_str().unwrap().to_string(), id(bot))
}

#[tokio::test]
async fn a_deleted_teams_routine_never_runs_again_and_its_chat_takes_no_message() {
    let env = setup().await;
    let app = &env.app;
    let (space, _) = home(app).await;
    let (team_id, chat) = team(app, &space, &env.a, "tiktok").await;
    let on = id(&ok(app, "POST", "/api/routines", Some(daily(&env.a, Some(&chat), "QUIETON"))).await);
    let off = id(&ok(app, "POST", "/api/routines", Some(daily(&env.a, Some(&chat), "QUIETOFF"))).await);
    ok(app, "PATCH", &format!("/api/routines/{off}"), Some(json!({"enabled": false}))).await;
    let db = &env.state.db;
    db.insert_message(&said(&chat, "the history")).await.unwrap();
    assert_eq!(channel(app, &space, &chat).await["archived_at"], Value::Null);

    ok(app, "DELETE", &format!("/api/teams/{team_id}"), None).await;
    let before = messages(&env, &chat).await.len();

    // Two days on, well past its slot, and again with the row made due behind the archive's back
    let later = Utc::now() + Duration::days(2);
    assert_eq!(scheduler::tick(&env.state, later).await, 0, "no run starts in an archived channel");
    db.set_routine_schedule_state(&on, Some(later - Duration::minutes(5)), true, None).await.unwrap();
    assert_eq!(scheduler::tick(&env.state, later).await, 0, "not even a row that says it's due");
    assert!(db.list_routine_runs(&on, 10).await.unwrap().is_empty(), "no run is recorded");
    assert_eq!(messages(&env, &chat).await.len(), before, "and nothing is posted");
    assert!(invocations_with("QUIETON").is_empty(), "no model was called");

    // What the screen shows: archived since when, and how many routines that paused
    let c = channel(app, &space, &chat).await;
    assert_eq!(c["name"], "archived-team-tiktok");
    assert!(c["archived_at"].as_str().is_some_and(|t| t.parse::<DateTime<Utc>>().is_ok()), "{c}");
    assert_eq!(c["paused_routines"], 1, "the one the person had turned off isn't counted: {c}");

    // Run now and a message are refused in plain words, before anything is saved
    let send = json!({"channel_id": chat, "prompt": "anyone here?", "sender_id": "user"});
    for (uri, body) in [(format!("/api/routines/{on}/run"), None), ("/api/chat/send".to_string(), Some(send))] {
        let (s, v) = call(app, "POST", &uri, body).await;
        assert_eq!((s, v["code"].as_str()), (StatusCode::CONFLICT, Some("channel_archived")), "{uri}: {v}");
        assert!(v["error"].as_str().is_some_and(|e| e.contains("archived")), "{v}");
    }
    // Whoever else writes there is refused by the insert itself
    assert!(db.insert_message(&said(&chat, "a late post")).await.is_err());
    let history: Vec<String> = messages(&env, &chat).await.into_iter().map(|m| m.text).collect();
    assert_eq!(history.len(), before);
    assert!(history.contains(&"the history".to_string()), "the history stays readable: {history:?}");
}

/// A hand-off from `chat`, from bot A to bot B.
fn handoff_input(env: &common::Env, chat: &str, task: &str) -> NewDelegation {
    NewDelegation {
        lead_kwant_id: env.a.clone(),
        specialist_kwant_id: env.b.clone(),
        origin_channel_id: Some(chat.into()),
        origin_kwant_id: None,
        origin_thread_id: None,
        team_id: None,
        task: task.into(),
        title: task.into(),
        continue_lead: true,
        depth: 1,
        follow_up_at: None,
    }
}

#[tokio::test]
async fn archiving_ends_what_was_going_on_in_the_chat() {
    let env = setup().await;
    let app = &env.app;
    let (space, _) = home(app).await;
    let (team_id, chat) = team(app, &space, &env.a, "crew").await;
    let db = &env.state.db;
    // A turn that is still going when the team is deleted
    let send = json!({"channel_id": chat, "prompt": "Go SLEEPONCE:crewquiet:60000 REPLYTAG:crewquiet", "sender_id": "user"});
    ok(app, "POST", "/api/chat/send", Some(send)).await;
    wait_for("the turn to start", || async { !invocations_with("crewquiet").is_empty() }).await;

    // What else the chat has open (after the message: a person's message closes what waited)
    let waiting = NewWaitingItem {
        kwant_id: env.a.clone(),
        channel_id: Some(chat.clone()),
        direct_kwant_id: None,
        thread_id: None,
        question_id: None,
        message_id: None,
        question: "Which song?".into(),
        due_at: Some(Utc::now() + Duration::hours(1)),
    };
    let waiting = db.add_waiting(&waiting).await.unwrap().expect("it waits");
    let parked = NewParkedTurn {
        kwant_id: env.b.clone(),
        channel_id: Some(chat.clone()),
        direct_kwant_id: None,
        thread_id: None,
        delegation_id: None,
        depth: 0,
        prompt: "Later PARKEDQUIET".into(),
        retry_at: Utc::now() + Duration::hours(1),
        reason: "usage_limit",
    };
    db.park_turn(&parked).await.unwrap().expect("it is parked");
    let (_, handoff) = db.create_delegation(&handoff_input(&env, &chat, "Cut the clip")).await.unwrap();
    // Failed work there, in Needs you until the archive
    let r = id(&ok(app, "POST", "/api/routines", Some(daily(&env.a, Some(&chat), "FAILEDQUIET"))).await);
    let failed_run = db.start_routine_run(&r, "schedule", "error", Some("the CLI exited")).await.unwrap();
    let (_, failed) = db.create_delegation(&handoff_input(&env, &chat, "Caption it")).await.unwrap();
    assert!(db.finish_delegation(&failed.id, "failed", Some("the CLI exited"), None).await.unwrap());
    ok(app, "DELETE", &format!("/api/teams/{team_id}"), None).await;
    let before = messages(&env, &chat).await.len();

    assert_eq!(db.get_waiting(&waiting.id).await.unwrap().unwrap().status, "closed", "it leaves Needs you");
    let parked = db.list_parked().await.unwrap();
    assert!(parked.iter().all(|p| p.status == "dropped"), "{parked:?}");
    assert_eq!(db.get_delegation(&handoff.id).await.unwrap().unwrap().status, "cancelled");
    for (kind, item) in [("routine_run", &failed_run.id), ("delegation", &failed.id)] {
        let why = db.attention_closed_reason(kind, item).await.unwrap();
        assert_eq!(why.as_deref(), Some("channel_archived"), "a failed {kind} there leaves Needs you");
    }
    wait_for("the running turn to stop", || async { !env.state.turns.has_job(&chat) }).await;
    assert_eq!(messages(&env, &chat).await.len(), before, "nothing is posted after the archive");
}

#[tokio::test]
async fn a_routine_cant_be_on_in_an_archived_channel_but_can_be_edited_moved_and_deleted() {
    let env = setup().await;
    let app = &env.app;
    let (space, _) = home(app).await;
    let (team_id, chat) = team(app, &space, &env.a, "sales").await;
    let r = id(&ok(app, "POST", "/api/routines", Some(daily(&env.a, Some(&chat), "Report"))).await);
    let other = id(&ok(app, "POST", "/api/routines", Some(daily(&env.a, Some(&chat), "Other"))).await);
    let elsewhere = id(&ok(app, "POST", "/api/routines", Some(daily(&env.a, None, "Elsewhere"))).await);
    let open = json!({"name": "open-room", "lead_kwant_id": env.a, "member_kwants": [env.a]});
    let open = id(&ok(app, "POST", "/api/channels", Some(open)).await);
    ok(app, "DELETE", &format!("/api/teams/{team_id}"), None).await;

    // On AND delivered to the archived channel, however the request gets there
    let patch = |r: &str| format!("/api/routines/{r}");
    let refused = [
        ("POST", "/api/routines".to_string(), daily(&env.a, Some(&chat), "New")),
        ("PATCH", patch(&r), json!({"enabled": true})),
        ("PATCH", patch(&elsewhere), json!({"channel_id": chat})),
    ];
    for (method, uri, body) in refused {
        let (s, v) = call(app, method, &uri, Some(body)).await;
        assert_eq!((s, v["code"].as_str()), (StatusCode::CONFLICT, Some("channel_archived")), "{method} {uri}: {v}");
    }
    assert_eq!(routine(app, &elsewhere).await["channel_id"], Value::Null, "a refused change changes nothing");

    // Editing one leaves it paused by the archive
    let v = ok(app, "PATCH", &patch(&r), Some(json!({"name": "Weekly report"}))).await;
    assert_eq!((v["name"].as_str(), v["enabled"].as_bool()), (Some("Weekly report"), Some(false)), "{v}");
    assert_eq!(channel(app, &space, &chat).await["paused_routines"], 2);
    // One that is off may point there
    let mut paused = daily(&env.a, Some(&chat), "Draft");
    paused["enabled"] = json!(false);
    ok(app, "POST", "/api/routines", Some(paused)).await;
    assert_eq!(channel(app, &space, &chat).await["paused_routines"], 2);

    // Moved to an open channel it can be on, and a restore is no longer its business
    let v = ok(app, "PATCH", &patch(&r), Some(json!({"channel_id": open, "enabled": true}))).await;
    assert_eq!((v["channel_id"].as_str(), v["enabled"].as_bool()), (Some(open.as_str()), Some(true)), "{v}");
    ok(app, "DELETE", &patch(&other), None).await;
    assert_eq!(channel(app, &space, &chat).await["paused_routines"], 0);
}

#[tokio::test]
async fn restore_gives_a_plain_free_name_and_turns_on_only_what_the_archive_paused() {
    let env = setup().await;
    let app = &env.app;
    let (space, _) = home(app).await;
    let (team_id, chat) = team(app, &space, &env.a, "tiktok").await;
    let taken = json!({"name": "TikTok", "lead_kwant_id": env.a, "member_kwants": [env.a]});
    ok(app, "POST", "/api/channels", Some(taken)).await;
    let on = id(&ok(app, "POST", "/api/routines", Some(daily(&env.a, Some(&chat), "RESTOREON"))).await);
    let off = id(&ok(app, "POST", "/api/routines", Some(daily(&env.a, Some(&chat), "RESTOREOFF"))).await);
    ok(app, "PATCH", &format!("/api/routines/{off}"), Some(json!({"enabled": false}))).await;
    let hand = id(&ok(app, "POST", "/api/routines", Some(daily(&env.a, Some(&chat), "RESTOREHAND"))).await);
    ok(app, "DELETE", &format!("/api/teams/{team_id}"), None).await;
    assert_eq!(routine(app, &on).await["enabled"], false);
    // Edited while archived: the form sends `enabled: false` with the save, and it stays the archive's
    ok(app, "PATCH", &format!("/api/routines/{hand}"), Some(json!({"name": "RESTOREHAND2", "enabled": false}))).await;

    let uri = format!("/api/channels/{chat}/restore");
    let start = Utc::now();
    let c = ok(app, "POST", &uri, None).await;
    assert_eq!(c["id"], chat.as_str());
    assert_eq!(c["name"], "tiktok-2", "#TikTok has the plain name: {c}");
    assert_eq!((&c["archived_at"], c["paused_routines"].as_i64()), (&Value::Null, Some(0)), "{c}");

    let r = routine(app, &on).await;
    assert_eq!(r["enabled"], true, "{r}");
    let next = r["next_run_at"].as_str().and_then(|t| t.parse::<DateTime<Utc>>().ok()).expect("a next run");
    assert!(next > start, "from now on, not a missed slot: {r}");
    assert_eq!(routine(app, &off).await["enabled"], false, "what the person turned off stays off");
    let h = routine(app, &hand).await;
    assert_eq!((h["name"].as_str(), h["enabled"].as_bool()), (Some("RESTOREHAND2"), Some(true)), "edited while archived, back on: {h}");
    assert_eq!(scheduler::tick(&env.state, Utc::now()).await, 0, "no run is made up for the time away");
    env.state.db.insert_message(&said(&chat, "back again")).await.expect("it takes messages again");

    // Again changes nothing; an unknown channel is a 404
    assert_eq!(ok(app, "POST", &uri, None).await["name"], "tiktok-2");
    assert_eq!(call(app, "POST", "/api/channels/nope/restore", None).await.0, StatusCode::NOT_FOUND);
    // A new team of the old name gets its own chat
    let (_, fresh) = team(app, &space, &env.a, "tiktok").await;
    assert_ne!(fresh, chat);
    assert_eq!(channel(app, &space, &chat).await["name"], "tiktok-2");
}

#[tokio::test]
async fn old_archived_chats_are_archived_once_by_the_migration() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("data");
    let (state, app) = kwant_on(&dir).await;
    let (space, bot) = home(&app).await;
    let make = |name: &str| json!({"name": name, "lead_kwant_id": bot, "member_kwants": [bot]});
    let old = id(&ok(&app, "POST", "/api/channels", Some(make("archived-team-old"))).await);
    let open = id(&ok(&app, "POST", "/api/channels", Some(make("my-archived-team-notes"))).await);
    let r = id(&ok(&app, "POST", "/api/routines", Some(daily(&bot, Some(&old), "Old"))).await);
    let kept = id(&ok(&app, "POST", "/api/routines", Some(daily(&bot, Some(&open), "Kept"))).await);
    drop((state, app));
    before_the_migration(&dir).await;

    let (state, app) = kwant_on(&dir).await;
    let c = channel(&app, &space, &old).await;
    assert!(c["archived_at"].is_string(), "a chat of a team deleted before is archived: {c}");
    assert_eq!(c["paused_routines"], 1, "{c}");
    assert_eq!(routine(&app, &r).await["enabled"], false);
    assert_eq!(channel(&app, &space, &open).await["archived_at"], Value::Null, "only the prefix counts");
    assert_eq!(routine(&app, &kept).await["enabled"], true);

    // Restored, then given the old name back by the person: a restart leaves it alone
    ok(&app, "POST", &format!("/api/channels/{old}/restore"), None).await;
    drop((state, app));
    let pool = raw(&dir).await;
    sqlx::query("UPDATE channels SET name = 'archived-team-old' WHERE id = ?").bind(&old).execute(&pool).await.unwrap();
    pool.close().await;
    let (_, app) = kwant_on(&dir).await;
    assert_eq!(channel(&app, &space, &old).await["archived_at"], Value::Null, "the name alone archives nothing");
    assert_eq!(routine(&app, &r).await["enabled"], true);
}

#[tokio::test]
async fn restoring_a_space_leaves_an_archived_channels_routine_asleep() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("data");
    let (state, app) = kwant_on(&dir).await;
    let side = id(&ok(&app, "POST", "/api/spaces", Some(json!({"name": "Side", "this_machine_enabled": true}))).await);
    let bot = json!({"name": "Bea", "title": "Bea", "persona_prompt": "", "avatar_sprite": "s", "driver_type": "cli", "preferred_model": "claude"});
    let bot = id(&ok(&app, "POST", &format!("/api/kwants?space={side}"), Some(bot)).await);
    let old = json!({"name": "archived-team-old", "lead_kwant_id": bot, "member_kwants": [bot]});
    let old = id(&ok(&app, "POST", &format!("/api/channels?space={side}"), Some(old)).await);
    let (team_id, chat) = team(&app, &side, &bot, "beta").await;
    let post = format!("/api/routines?space={side}");
    let by_space = id(&ok(&app, "POST", &post, Some(daily(&bot, Some(&old), "SPACEPAUSED"))).await);
    let by_channel = id(&ok(&app, "POST", &post, Some(daily(&bot, Some(&chat), "CHANNELPAUSED"))).await);
    let direct = id(&ok(&app, "POST", &post, Some(daily(&bot, None, "Direct"))).await);

    // One channel archived before its space, the other after it (as the migration can do)
    ok(&app, "DELETE", &format!("/api/teams/{team_id}"), None).await;
    ok(&app, "PATCH", &format!("/api/spaces/{side}"), Some(json!({"archived": true}))).await;
    let (s, v) = call(&app, "POST", &format!("/api/channels/{chat}/restore"), None).await;
    assert_eq!((s, v["code"].as_str()), (StatusCode::CONFLICT, Some("archived")), "its space comes first: {v}");
    drop((state, app));
    let pool = raw(&dir).await;
    sqlx::query("UPDATE channels SET archived_at = ? WHERE id = ?").bind(Utc::now()).bind(&old).execute(&pool).await.unwrap();
    pool.close().await;

    let (state, app) = kwant_on(&dir).await;
    ok(&app, "PATCH", &format!("/api/spaces/{side}"), Some(json!({"archived": false}))).await;
    for r in [&by_space, &by_channel] {
        let v = routine(&app, r).await;
        assert_eq!((v["enabled"].as_bool(), &v["next_run_at"]), (Some(false), &Value::Null), "its channel is still archived: {v}");
    }
    assert_eq!(routine(&app, &direct).await["enabled"], true, "the space's own routines are back");
    for c in [&old, &chat] {
        assert_eq!(channel(&app, &side, c).await["paused_routines"], 1, "the channel's restore brings it back");
        ok(&app, "POST", &format!("/api/channels/{c}/restore"), None).await;
    }
    for r in [&by_space, &by_channel] {
        assert_eq!(routine(&app, r).await["enabled"], true);
    }
    assert_eq!(scheduler::tick(&state, Utc::now()).await, 0);
}

#[tokio::test]
async fn a_run_cut_short_by_the_archive_is_a_skip_not_a_failure() {
    let env = setup().await;
    let app = &env.app;
    let (space, _) = home(app).await;
    let (team_id, chat) = team(app, &space, &env.a, "slowrun").await;
    let body = daily(&env.a, Some(&chat), "Long video SLEEPONCE:archmidrun:60000 REPLYTAG:archmidrun");
    let r = id(&ok(app, "POST", "/api/routines", Some(body)).await);
    ok(app, "POST", &format!("/api/routines/{r}/run"), None).await;
    wait_for("the run's turn to start", || async { !invocations_with("archmidrun").is_empty() }).await;

    ok(app, "DELETE", &format!("/api/teams/{team_id}"), None).await;
    let db = &env.state.db;
    wait_for("the run to end", || async {
        db.list_routine_runs(&r, 10).await.unwrap().iter().all(|run| run.status != "running")
    })
    .await;
    let runs = db.list_routine_runs(&r, 10).await.unwrap();
    assert_eq!(runs.len(), 1, "{runs:?}");
    assert_eq!(runs[0].status, "skipped", "stopped by the archive, not failed: {runs:?}");
    assert_eq!(runs[0].error.as_deref(), Some("the channel was archived"));
    // Nothing for Needs you or AutoFix: a skip is neither a failure nor a retry
    let since = Utc::now() - Duration::hours(1);
    let failed = db.away_failed(&kwnt::db::spaces::SpaceId::new(space.clone()), since, Utc::now(), 50).await.unwrap();
    assert!(failed.iter().all(|f| f.id != runs[0].id), "{failed:?}");
}

/// The question as `GET /api/questions/:id` gives it, and its card's meta in the chat.
async fn question_and_card(env: &common::Env, chat: &str, q: &str) -> (Value, Value) {
    let v = ok(&env.app, "GET", &format!("/api/questions/{q}"), None).await["question"].clone();
    let msgs = messages(env, chat).await;
    let card = msgs.iter().find(|m| Some(m.id.as_str()) == v["message_id"].as_str()).unwrap_or_else(|| panic!("no card for {v}"));
    (v, serde_json::from_str(card.meta.as_deref().expect("the card's meta")).unwrap())
}

#[tokio::test]
async fn a_question_the_archive_closed_still_says_so_after_a_restore_and_a_skipped_one_does_not() {
    let env = setup().await;
    let app = &env.app;
    let (space, _) = home(app).await;
    let (team_id, chat) = team(app, &space, &env.a, "asks").await;
    let place = QuestionPlace { kwant_id: env.a.clone(), channel_id: Some(chat.clone()), ..Default::default() };
    let choices = ["Yes".to_string(), "No".to_string()];
    let mut asked = Vec::new();
    for text in ["Post it at 9?", "Add a caption?"] {
        let q = questions::ask_without_waiter(&env.state, &place, "Mia", text, &choices, QuestionReason::default()).await;
        asked.push(q.expect("it is asked").id);
    }
    let (open, skipped) = (&asked[0], &asked[1]);
    ok(app, "POST", &format!("/api/questions/{skipped}/cancel"), None).await;

    ok(app, "DELETE", &format!("/api/teams/{team_id}"), None).await;
    ok(app, "POST", &format!("/api/channels/{chat}/restore"), None).await;

    for (q, why) in [(open, json!("channel_archived")), (skipped, Value::Null)] {
        let (v, card) = question_and_card(&env, &chat, q).await;
        assert_eq!((v["status"].as_str(), &v["closed_reason"]), (Some("cancelled"), &why), "{v}");
        assert_eq!((card["status"].as_str(), &card["closed_reason"]), (Some("cancelled"), &why), "{card}");
    }
}

/// The archive also stops the turn that waits on the question, and a stopped turn closes its own
/// question without a reason: the archive's close has to come first.
#[tokio::test]
async fn a_question_a_running_turn_waits_on_is_closed_by_the_archive_not_by_the_stop() {
    let env = setup().await;
    let app = &env.app;
    let (space, _) = home(app).await;
    let (team_id, chat) = team(app, &space, &env.a, "live").await;
    let args = json!({"question": "Post it now?", "choices": ["Yes", "No"], "why_you": "outside", "checked": "Read the plan."});
    let prompt = format!("Go {} REPLYTAG:archasks", call_tool_marker("ask_user", args));
    ok(app, "POST", "/api/chat/send", Some(json!({"channel_id": chat, "prompt": prompt, "sender_id": "user"}))).await;
    let open = format!("/api/questions?status=open&context_id={chat}");
    wait_for("the question", || async { ok(app, "GET", &open, None).await.as_array().is_some_and(|l| !l.is_empty()) }).await;
    let q = id(&ok(app, "GET", &open, None).await[0]);
    assert!(env.state.questions.is_waiting(&q), "its turn waits for the answer");

    ok(app, "DELETE", &format!("/api/teams/{team_id}"), None).await;
    wait_for("the turn to stop", || async { !env.state.turns.has_job(&chat) }).await;
    ok(app, "POST", &format!("/api/channels/{chat}/restore"), None).await;

    let (v, card) = question_and_card(&env, &chat, &q).await;
    assert_eq!((v["status"].as_str(), v["closed_reason"].as_str()), (Some("cancelled"), Some("channel_archived")), "{v}");
    assert_eq!((card["status"].as_str(), card["closed_reason"].as_str()), (Some("cancelled"), Some("channel_archived")), "{card}");
}
