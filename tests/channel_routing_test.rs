//! A channel made by the person (`POST /api/channels`) or by a bot routes through Laya like the
//! rest: `routing_mode` defaults to `auto`, the lead is always one of the bots Laya picks from, and
//! a channel that starts with one bot gets Laya once `PATCH /api/channels/:id` adds members.
//! A fake claude CLI answers turns. Its own test binary: it changes PATH.

#[path = "common/exe.rs"]
mod exe;

use axum::{
    body::{to_bytes, Body},
    http::{Request, StatusCode},
    Router,
};
use kwnt::{
    broker::PermissionBroker,
    config::Config,
    db::{
        models::{NewChannel, NewMessage},
        questions::QuestionPlace,
        spaces::SpaceId,
        Database,
    },
    router::LayaRouter,
    server::{create_router, AppState},
    tools::ToolRunner,
    RuntimeEvent,
};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::OnceLock;
use std::time::Duration;
use tower::ServiceExt;

const FAKE_CLAUDE: &str = r#"#!/bin/sh
case "$1" in
  auth) echo '{"loggedIn":true}'; exit 0 ;;
esac
echo '{"type":"result","is_error":false,"num_turns":1,"result":"answer ok"}'
"#;

fn fake_cli() {
    static DONE: OnceLock<PathBuf> = OnceLock::new();
    DONE.get_or_init(|| {
        let bin = tempfile::tempdir().unwrap().keep().join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        let fake = bin.join("claude");
        exe::write_executable(&fake, FAKE_CLAUDE);
        std::env::set_var("PATH", format!("{}:{}", bin.display(), std::env::var("PATH").unwrap_or_default()));
        bin
    });
}

async fn call(app: &Router, method: &str, uri: &str, body: Option<Value>) -> (StatusCode, Value) {
    let req = Request::builder().method(method).uri(uri).header("content-type", "application/json");
    let body = body.map(|v| Body::from(v.to_string())).unwrap_or_else(Body::empty);
    let resp = app.clone().oneshot(req.body(body).unwrap()).await.unwrap();
    let s = resp.status();
    let bytes = to_bytes(resp.into_body(), usize::MAX).await.unwrap();
    (s, serde_json::from_slice(&bytes).unwrap_or_else(|_| Value::String(String::from_utf8_lossy(&bytes).into())))
}

async fn ok(app: &Router, method: &str, uri: &str, body: Option<Value>) -> Value {
    let (s, v) = call(app, method, uri, body).await;
    assert!(s.is_success(), "{method} {uri}: {s} {v}");
    v
}

async fn setup() -> (Router, AppState, tempfile::TempDir) {
    fake_cli();
    let tmp = tempfile::tempdir().unwrap();
    let db = Database::init(tmp.path()).await.unwrap();
    let config = Config {
        data_dir: tmp.path().to_path_buf(),
        laya_url: "http://127.0.0.1:9".into(),
        browser_cdp_url: Some("http://127.0.0.1:9".into()),
        ..Config::default()
    };
    let state = AppState::new(
        config.clone(),
        db,
        ToolRunner::new(tmp.path().join("workspace")),
        PermissionBroker::new(),
        LayaRouter::new(config.laya_url.clone()),
    );
    (create_router(state.clone()), state, tmp)
}

fn bot(name: &str) -> Value {
    json!({"name": name, "title": format!("{name} the tester"), "persona_prompt": "Test persona",
        "avatar_sprite": "s", "driver_type": "api", "preferred_model": "claude"})
}

fn members(c: &Value) -> Vec<String> {
    serde_json::from_str(c["member_kwants"].as_str().unwrap()).unwrap()
}

/// Sends a message to the channel; `Some(candidates)` when Laya routed it, `None` when it went
/// straight to the lead.
async fn routed(app: &Router, state: &AppState, channel: &str) -> Option<usize> {
    let mut events = state.event_sender.subscribe();
    ok(app, "POST", "/api/chat/send", Some(json!({"channel_id": channel, "prompt": "Who takes this?", "sender_id": "user"}))).await;
    // Waits for the turn to end, so the next message doesn't queue behind it
    tokio::time::timeout(Duration::from_secs(20), async {
        let mut candidates = None;
        loop {
            match events.recv().await.map(|e| e.unscoped().clone()) {
                Ok(RuntimeEvent::RoutingDecided { candidate_count, .. }) => candidates = candidate_count,
                Ok(RuntimeEvent::TurnEnded { .. }) => return candidates,
                Err(e) => panic!("events: {e}"),
                _ => {}
            }
        }
    })
    .await
    .expect("the message was handled")
}

#[tokio::test]
async fn the_person_makes_a_channel_with_just_a_name_and_bots_and_laya_routes_it() {
    let (app, state, _tmp) = setup().await;
    let ann = ok(&app, "POST", "/api/kwants", Some(bot("Ann"))).await["id"].as_str().unwrap().to_string();
    let bob = ok(&app, "POST", "/api/kwants", Some(bot("Bob"))).await["id"].as_str().unwrap().to_string();

    // No lead, no routing_mode: the first bot leads and Laya picks
    let c = ok(&app, "POST", "/api/channels", Some(json!({"name": "desk", "member_kwants": [ann, bob]}))).await;
    assert_eq!(c["routing_mode"], "auto");
    assert_eq!(c["lead_kwant_id"], ann.as_str());
    assert_eq!(members(&c), vec![ann.clone(), bob.clone()]);
    assert_eq!(routed(&app, &state, c["id"].as_str().unwrap()).await, Some(2));

    // A lead plus one other member: the lead is a member too, so Laya has two to choose from
    let c = ok(&app, "POST", "/api/channels", Some(json!({"name": "ops", "lead_kwant_id": ann, "member_kwants": [bob], "routing_mode": "auto"}))).await;
    assert_eq!(members(&c), vec![ann.clone(), bob.clone()], "the lead joins its own channel");
    assert_eq!(routed(&app, &state, c["id"].as_str().unwrap()).await, Some(2));

    // Refused: an unknown routing mode (it used to be stored, silently turning Laya off) and no bots
    let (s, v) = call(&app, "POST", "/api/channels", Some(json!({"name": "x", "member_kwants": [ann], "routing_mode": "whatever"}))).await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "{v}");
    let (s, v) = call(&app, "POST", "/api/channels", Some(json!({"name": "y"}))).await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "{v}");
    assert!(state.db.list_channels(&SpaceId::default_space()).await.unwrap().iter().all(|c| c.name != "x" && c.name != "y"));
}

#[tokio::test]
async fn an_older_channel_whose_lead_isnt_listed_still_counts_the_lead() {
    let (app, state, _tmp) = setup().await;
    let ann = ok(&app, "POST", "/api/kwants", Some(bot("Ann"))).await["id"].as_str().unwrap().to_string();
    let bob = ok(&app, "POST", "/api/kwants", Some(bot("Bob"))).await["id"].as_str().unwrap().to_string();
    // As the API used to store it: lead Ann, members [Bob]
    let old = NewChannel { name: "legacy".into(), description: None, lead_kwant_id: ann, member_kwants: vec![bob], routing_mode: "auto".into() };
    let c = state.db.create_channel(&SpaceId::default_space(), &old).await.unwrap();
    assert_eq!(routed(&app, &state, &c.id).await, Some(2));
}

#[tokio::test]
async fn a_one_bot_channel_gets_laya_once_members_are_added() {
    let (app, state, _tmp) = setup().await;
    let ann = ok(&app, "POST", "/api/kwants", Some(bot("Ann"))).await["id"].as_str().unwrap().to_string();
    let bob = ok(&app, "POST", "/api/kwants", Some(bot("Bob"))).await["id"].as_str().unwrap().to_string();

    let c = ok(&app, "POST", "/api/channels", Some(json!({"name": "solo", "member_kwants": [ann]}))).await;
    let id = c["id"].as_str().unwrap().to_string();
    assert_eq!(routed(&app, &state, &id).await, None, "one bot: the lead answers, no routing");

    let c = ok(&app, "PATCH", &format!("/api/channels/{id}"), Some(json!({"member_kwants": [bob]}))).await;
    assert_eq!(members(&c), vec![ann.clone(), bob.clone()], "the lead stays in");
    assert_eq!(c["routing_mode"], "auto");
    assert_eq!(routed(&app, &state, &id).await, Some(2));

    // `lead` turns Laya off, `auto` back on; instructions in the same call are kept
    let c = ok(&app, "PATCH", &format!("/api/channels/{id}"), Some(json!({"routing_mode": "lead", "instructions": "Be brief."}))).await;
    assert_eq!(c["routing_mode"], "lead");
    assert_eq!(c["instructions"], "Be brief.");
    assert_eq!(routed(&app, &state, &id).await, None);
    ok(&app, "PATCH", &format!("/api/channels/{id}"), Some(json!({"routing_mode": "auto"}))).await;

    // Refused without changing anything
    let space = SpaceId::default_space();
    let general = state.db.general_channel(&space).await.unwrap().unwrap();
    let team = ok(&app, "POST", "/api/teams", Some(json!({"name": "core", "lead_kwant_id": ann, "member_kwants": [ann, bob]}))).await;
    let team_chat = state.db.team_channel(&space, team["name"].as_str().unwrap()).await.unwrap().expect("the team's chat");
    for (target, body) in [
        (id.clone(), json!({"routing_mode": "sometimes"})),
        (id.clone(), json!({"member_kwants": ["no-such-bot"]})),
        (general.id.clone(), json!({"member_kwants": [ann]})),
        (team_chat.clone(), json!({"member_kwants": [ann]})),
    ] {
        let (s, v) = call(&app, "PATCH", &format!("/api/channels/{target}"), Some(body.clone())).await;
        assert_eq!(s, StatusCode::BAD_REQUEST, "{body}: {v}");
    }
    let c = state.db.get_channel(&id).await.unwrap().unwrap();
    assert_eq!((c.routing_mode.as_str(), serde_json::from_str::<Vec<String>>(&c.member_kwants).unwrap()), ("auto", vec![ann, bob]));
    let (s, _) = call(&app, "PATCH", "/api/channels/nope", Some(json!({"routing_mode": "auto"}))).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
}

/// Sends `prompt` to the channel and returns who it was routed to and how.
async fn routed_to(app: &Router, state: &AppState, channel: &str, prompt: &str) -> (String, Option<String>) {
    let mut events = state.event_sender.subscribe();
    ok(app, "POST", "/api/chat/send", Some(json!({"channel_id": channel, "prompt": prompt, "sender_id": "user"}))).await;
    tokio::time::timeout(Duration::from_secs(20), async {
        let mut pick = None;
        loop {
            match events.recv().await.map(|e| e.unscoped().clone()) {
                Ok(RuntimeEvent::RoutingDecided { kwant_id, basis, .. }) => pick = Some((kwant_id, basis)),
                Ok(RuntimeEvent::TurnEnded { .. }) => return pick.expect("routed"),
                Err(e) => panic!("events: {e}"),
                _ => {}
            }
        }
    })
    .await
    .expect("the message was handled")
}

/// F3: the person's answer without an @mention goes back to the bot that asked, not to the lead
/// Laya's fallback would pick; an @mention still wins, and once the asker has replied it's over.
#[tokio::test]
async fn an_answer_goes_back_to_the_bot_that_asked_it() {
    let (app, state, _tmp) = setup().await;
    let ann = ok(&app, "POST", "/api/kwants", Some(bot("Ann"))).await["id"].as_str().unwrap().to_string();
    let bob = ok(&app, "POST", "/api/kwants", Some(bot("Bob"))).await["id"].as_str().unwrap().to_string();
    let c = ok(&app, "POST", "/api/channels", Some(json!({"name": "desk", "lead_kwant_id": ann, "member_kwants": [ann, bob]}))).await;
    let cid = c["id"].as_str().unwrap().to_string();
    let say = |role: &'static str, who: String, text: &'static str| {
        let (db, cid) = (state.db.clone(), cid.clone());
        async move {
            db.insert_message(&NewMessage {
                channel_id: Some(cid),
                direct_kwant_id: None,
                sender_role: role.into(),
                sender_id: who,
                text: text.into(),
                reasoning_content: None,
                tool_calls: None,
                tokens_used: 0,
            })
            .await
            .unwrap();
        }
    };
    say("user", "user".into(), "Every morning send me an overview of my day").await;
    say("kwant", bob.clone(), "Happy to. **Which city are you in?**").await;
    assert_eq!(routed_to(&app, &state, &cid, "Munich").await, (bob.clone(), Some("asked".into())));

    // Bob answered ("answer ok", no question), so the next message is routed as usual
    let (to, basis) = routed_to(&app, &state, &cid, "Who takes this?").await;
    assert_ne!(basis.as_deref(), Some("asked"), "{to}");

    // An @mention wins over an open question
    say("kwant", bob.clone(), "Which day should it start?").await;
    let mut events = state.event_sender.subscribe();
    let sent = ok(&app, "POST", "/api/chat/send", Some(json!({"channel_id": cid, "prompt": "@Ann can you take over?", "sender_id": "user"}))).await;
    assert_eq!(sent["kwant"], "Ann", "{sent}");
    tokio::time::timeout(Duration::from_secs(20), async {
        while !matches!(events.recv().await.map(|e| e.unscoped().clone()), Ok(RuntimeEvent::TurnEnded { .. })) {}
    })
    .await
    .expect("Ann's turn ended");
}

/// Rigel's #70 review: a closer like "Anything else?" isn't a question waiting for an answer, and a
/// plain "…?" gives way when the next message clearly belongs to another bot. Live HTTP path.
#[tokio::test]
async fn closers_and_clear_matches_dont_stick_to_the_asker() {
    let (app, state, _tmp) = setup().await;
    let ann = ok(&app, "POST", "/api/kwants", Some(bot("Ann"))).await["id"].as_str().unwrap().to_string();
    let bob = ok(&app, "POST", "/api/kwants", Some(bot("Bob"))).await["id"].as_str().unwrap().to_string();
    let c = ok(&app, "POST", "/api/channels", Some(json!({"name": "desk2", "lead_kwant_id": ann, "member_kwants": [ann, bob]}))).await;
    let cid = c["id"].as_str().unwrap().to_string();
    let say = |role: &'static str, who: String, text: &'static str| {
        let (db, cid) = (state.db.clone(), cid.clone());
        async move {
            db.insert_message(&NewMessage {
                channel_id: Some(cid),
                direct_kwant_id: None,
                sender_role: role.into(),
                sender_id: who,
                text: text.into(),
                reasoning_content: None,
                tool_calls: None,
                tokens_used: 0,
            })
            .await
            .unwrap();
        }
    };
    say("user", "user".into(), "Summarise this week").await;
    say("kwant", bob.clone(), "Here's the summary.\n\nAnything else?").await;
    let (_, basis) = routed_to(&app, &state, &cid, "Plan my trip to Rome").await;
    assert_ne!(basis.as_deref(), Some("asked"), "a closer isn't a question");

    // A real plain question, but the next message names Ann: Ann takes it
    say("kwant", bob.clone(), "Which city are you in?").await;
    let (to, basis) = routed_to(&app, &state, &cid, "Ann, plan my trip to Rome").await;
    assert_eq!((to.as_str(), basis.as_deref()), (ann.as_str(), Some("keywords")));

    // A plain answer to it still goes back to Bob
    say("kwant", bob.clone(), "Which city are you in?").await;
    assert_eq!(routed_to(&app, &state, &cid, "Munich").await, (bob.clone(), Some("asked".into())));
}

/// Saves a chat line as kwant does: a bot's reply under its name, a routine's text as a "user" line.
async fn post(state: &AppState, channel: &str, role: &str, who: &str, text: &str) {
    state
        .db
        .insert_message(&NewMessage {
            channel_id: Some(channel.into()),
            direct_kwant_id: None,
            sender_role: role.into(),
            sender_id: who.into(),
            text: text.into(),
            reasoning_content: None,
            tool_calls: None,
            tokens_used: 0,
        })
        .await
        .unwrap();
}

/// Moves everything saved in the channel so far a minute back. Messages are saved with whole
/// seconds and questions with fractions, so within one second a card counts as newer than the
/// message after it.
async fn a_minute_passes(state: &AppState, channel: &str) {
    for sql in [
        "UPDATE messages SET created_at = datetime(created_at, '-60 seconds')",
        "UPDATE questions SET created_at = strftime('%Y-%m-%dT%H:%M:%f+00:00', created_at, '-60 seconds')",
    ] {
        state.db.exec_raw_for_test(&format!("{sql} WHERE channel_id = '{channel}'")).await.unwrap();
    }
}

/// An open question card of `kwant` in the channel; returns its id.
async fn open_card(state: &AppState, channel: &str, kwant: &str) -> String {
    let place = QuestionPlace { kwant_id: kwant.into(), channel_id: Some(channel.into()), ..Default::default() };
    state.db.create_question(&place, "Which colour should the poster be?", &["Blue".into(), "Green".into()]).await.unwrap().id
}

async fn card_status(app: &Router, id: &str) -> String {
    ok(app, "GET", &format!("/api/questions/{id}"), None).await["question"]["status"].as_str().unwrap().to_string()
}

/// Ann (the lead) and Bob in a channel Laya routes: (Ann's id, Bob's id, the channel's id).
async fn ann_and_bob(app: &Router, channel: &str) -> (String, String, String) {
    let (ann, bob) = (new_bot(app, "Ann").await, new_bot(app, "Bob").await);
    let body = json!({"name": channel, "lead_kwant_id": ann, "member_kwants": [ann, bob], "routing_mode": "auto"});
    let cid = ok(app, "POST", "/api/channels", Some(body)).await["id"].as_str().unwrap().to_string();
    (ann, bob, cid)
}

/// answer-goes-to-the-asker: a routine's own text is saved as a "user" line, and it ended the wait
/// for an open card's answer, so the answer went to another bot and the card stayed open.
#[tokio::test]
async fn an_answer_reaches_the_asker_after_its_routine_ran() {
    let (app, state, _tmp) = setup().await;
    let (_, bob, cid) = ann_and_bob(&app, "poster").await;
    post(&state, &cid, "user", "user", "Make a poster for the fair").await;
    a_minute_passes(&state, &cid).await;
    let card = open_card(&state, &cid, &bob).await;
    a_minute_passes(&state, &cid).await;
    post(&state, &cid, "user", "Routine: Poster check", "Check whether the poster can go on.").await;
    post(&state, &cid, "kwant", "Bob", "Still waiting for the colour.").await;

    assert_eq!(routed_to(&app, &state, &cid, "the dark one from last year").await, (bob, Some("asked".into())));
    assert_eq!(card_status(&app, &card).await, "answered");
}

/// Another bot posted after the routine: the message may be about that, so it is routed as usual
/// and the older card stays open.
#[tokio::test]
async fn a_comment_on_another_bots_routine_doesnt_answer_an_older_card() {
    let (app, state, _tmp) = setup().await;
    let (_, bob, cid) = ann_and_bob(&app, "poster").await;
    post(&state, &cid, "user", "user", "Make a poster for the fair").await;
    a_minute_passes(&state, &cid).await;
    let card = open_card(&state, &cid, &bob).await;
    a_minute_passes(&state, &cid).await;
    post(&state, &cid, "user", "Routine: Daily weather", "Post today's weather.").await;
    post(&state, &cid, "kwant", "Ann", "Sunny, 21 degrees.").await;

    let (to, basis) = routed_to(&app, &state, &cid, "the dark one from last year").await;
    assert_ne!(basis.as_deref(), Some("asked"), "{to}");
    assert_eq!(card_status(&app, &card).await, "open");
}

/// Once the person has written after the card, it no longer catches what they write next, also when
/// a routine ran in between.
#[tokio::test]
async fn a_card_the_person_wrote_after_doesnt_catch_the_next_message() {
    let (app, state, _tmp) = setup().await;
    let (_, bob, cid) = ann_and_bob(&app, "poster").await;
    let card = open_card(&state, &cid, &bob).await;
    a_minute_passes(&state, &cid).await;
    post(&state, &cid, "user", "user", "Let's leave the poster for now").await;
    a_minute_passes(&state, &cid).await;
    post(&state, &cid, "user", "Routine: Poster check", "Check whether the poster can go on.").await;
    post(&state, &cid, "kwant", "Bob", "Nothing to do.").await;

    let (to, basis) = routed_to(&app, &state, &cid, "the dark one from last year").await;
    assert_ne!(basis.as_deref(), Some("asked"), "{to}");
    assert_eq!(card_status(&app, &card).await, "open");
}

/// Replies are saved under the bot's name, not its id: a plain question under it still gets the
/// person's answer, and still gives way when the message clearly belongs to another bot.
#[tokio::test]
async fn an_answer_reaches_the_bot_whose_question_is_saved_under_its_name() {
    let (app, state, _tmp) = setup().await;
    let (ann, bob, cid) = ann_and_bob(&app, "poster").await;
    post(&state, &cid, "user", "user", "Make a poster for the fair").await;
    post(&state, &cid, "kwant", "Bob", "Happy to. Which colour should it be?").await;
    assert_eq!(routed_to(&app, &state, &cid, "the dark one from last year").await, (bob, Some("asked".into())));

    post(&state, &cid, "kwant", "Bob", "Which size should it be?").await;
    assert_eq!(routed_to(&app, &state, &cid, "Ann, plan my trip to Rome").await, (ann, Some("keywords".into())));
}

/// A go-ahead stays with the bot that spoke last, whose replies are saved under its name.
#[tokio::test]
async fn a_go_ahead_goes_to_the_bot_that_spoke_last_not_the_lead() {
    let (app, state, _tmp) = setup().await;
    let (_, bob, cid) = ann_and_bob(&app, "poster").await;
    post(&state, &cid, "user", "user", "Make a poster for the fair").await;
    post(&state, &cid, "kwant", "Bob", "The draft is ready. I'll print it once you agree.").await;
    assert_eq!(routed_to(&app, &state, &cid, "ok, go ahead").await, (bob, Some("last".into())));
}

/// One everyday word found in a bot's description is no match; a word of its work still is.
#[tokio::test]
async fn an_everyday_word_alone_picks_no_bot() {
    let (app, state, _tmp) = setup().await;
    let ann = new_bot(&app, "Ann").await;
    let mut poet = bot("Bob");
    poet["persona_prompt"] = json!("You only write haiku, always before lunch");
    let bob = ok(&app, "POST", "/api/kwants", Some(poet)).await["id"].as_str().unwrap().to_string();
    let cid = new_channel(&app, "poster", &ann, &[&ann, &bob]).await;
    ok(&app, "PATCH", &format!("/api/channels/{cid}"), Some(json!({"routing_mode": "auto"}))).await;
    for prompt in ["It printed only four pages", "It worked before the update"] {
        let (to, basis) = routed_to(&app, &state, &cid, prompt).await;
        assert_eq!(to, ann, "{prompt}: {basis:?}");
    }
    assert_eq!(routed_to(&app, &state, &cid, "One haiku about rain in Lisbon").await, (bob, Some("keywords".into())));
}

/// Sends `prompt` to the channel and returns the bot it went to, once its turn has ended.
async fn sent_to(app: &Router, state: &AppState, channel: &str, prompt: &str) -> String {
    let mut events = state.event_sender.subscribe();
    let sent = ok(app, "POST", "/api/chat/send", Some(json!({"channel_id": channel, "prompt": prompt, "sender_id": "user"}))).await;
    tokio::time::timeout(Duration::from_secs(20), async {
        while !matches!(events.recv().await.map(|e| e.unscoped().clone()), Ok(RuntimeEvent::TurnEnded { .. })) {}
    })
    .await
    .expect("the turn ended");
    sent["kwant"].as_str().unwrap_or_else(|| panic!("{sent}")).to_string()
}

/// display-name-spaces: a bot called "Shop helper" is reached by @ShopHelper in any case, and a
/// bot renamed "Otto Two" by @OttoTwo. Live HTTP path.
#[tokio::test]
async fn a_bot_with_spaces_in_its_name_is_reached_by_its_handle() {
    let (app, state, _tmp) = setup().await;
    let shop = ok(&app, "POST", "/api/kwants", Some(bot("Shop helper"))).await["id"].as_str().unwrap().to_string();
    let otto = ok(&app, "POST", "/api/kwants", Some(bot("Otto"))).await["id"].as_str().unwrap().to_string();
    let c = ok(&app, "POST", "/api/channels", Some(json!({"name": "desk", "lead_kwant_id": otto, "member_kwants": [otto, shop]}))).await;
    let cid = c["id"].as_str().unwrap().to_string();
    assert_eq!(sent_to(&app, &state, &cid, "@ShopHelper what's in stock?").await, "Shop helper");
    assert_eq!(sent_to(&app, &state, &cid, "@shophelper and now?").await, "Shop helper");

    ok(&app, "PUT", &format!("/api/kwants/{otto}"), Some(bot("Otto Two"))).await;
    assert_eq!(sent_to(&app, &state, &cid, "@OttoTwo please take this").await, "Otto Two");
}

/// Sends `body` as the person, expects 200, and returns the response once a turn has ended.
async fn answered(app: &Router, state: &AppState, mut body: Value) -> Value {
    body["sender_id"] = json!("user");
    let mut events = state.event_sender.subscribe();
    let sent = ok(app, "POST", "/api/chat/send", Some(body)).await;
    tokio::time::timeout(Duration::from_secs(20), async {
        while !matches!(events.recv().await.map(|e| e.unscoped().clone()), Ok(RuntimeEvent::TurnEnded { .. })) {}
    })
    .await
    .expect("the turn ended");
    sent
}

async fn new_bot(app: &Router, name: &str) -> String {
    ok(app, "POST", "/api/kwants", Some(bot(name))).await["id"].as_str().unwrap().to_string()
}

async fn new_channel(app: &Router, name: &str, lead: &str, members: &[&str]) -> String {
    let c = ok(app, "POST", "/api/channels", Some(json!({"name": name, "lead_kwant_id": lead, "member_kwants": members}))).await;
    c["id"].as_str().unwrap().to_string()
}

/// The text the person's message was saved with.
async fn saved_text(state: &AppState, sent: &Value) -> String {
    state.db.get_message(sent["user_message_id"].as_str().unwrap()).await.unwrap().expect("saved").text
}

/// The chat's "Not sent to …" lines, oldest first.
async fn not_sent_lines(state: &AppState, chat: &str) -> Vec<String> {
    let all = state.db.list_messages(chat, 100).await.unwrap();
    all.into_iter().filter(|m| m.meta.as_deref().unwrap_or_default().contains("handoff_refused")).map(|m| m.text).collect()
}

const NOBODY_LINE: &str = "Not sent to nobody: no teammate has that name here";

/// unknown-at-name-still-sends: in a one-to-one chat an @name nobody has is plain text. The chat's
/// own bot answers, the message is saved as typed, and no line is added.
#[tokio::test]
async fn an_unknown_at_name_in_a_direct_chat_still_reaches_its_bot() {
    let (app, state, _tmp) = setup().await;
    let bob = new_bot(&app, "Bob").await;
    for text in ["npm i @types/node", "see @media (max-width: 9px)", "ask @nobody please"] {
        let sent = answered(&app, &state, json!({"kwant_id": bob, "prompt": text})).await;
        assert_eq!(sent["kwant"], "Bob", "{text}: {sent}");
        assert_eq!(saved_text(&state, &sent).await, text);
    }
    assert_eq!(not_sent_lines(&state, &bob).await, Vec::<String>::new());
}

/// An unknown name before a real bot's no longer hides it: the message goes to the real one.
#[tokio::test]
async fn an_unknown_at_name_doesnt_hide_the_real_bot_named_after_it() {
    let (app, state, _tmp) = setup().await;
    let (_ann, bob) = (new_bot(&app, "Ann").await, new_bot(&app, "Bob").await);
    for text in ["@nobody, @Ann please look", "npm i @types/node, @Ann"] {
        let sent = answered(&app, &state, json!({"kwant_id": bob, "prompt": text})).await;
        assert_eq!(sent["kwant"], "Ann", "{text}: {sent}");
    }
}

/// In a channel the message goes where it would go without the unknown name, with one line under
/// the answer that says so.
#[tokio::test]
async fn an_unknown_at_name_in_a_channel_is_answered_and_said_once() {
    let (app, state, _tmp) = setup().await;
    let (ann, bob) = (new_bot(&app, "Ann").await, new_bot(&app, "Bob").await);
    // Two fresh channels: who spoke last in one doesn't sway the other
    let plain = new_channel(&app, "plain", &bob, &[&ann, &bob]).await;
    let named = new_channel(&app, "named", &bob, &[&ann, &bob]).await;
    let without = answered(&app, &state, json!({"channel_id": plain, "prompt": "ask please"})).await;
    let with = answered(&app, &state, json!({"channel_id": named, "prompt": "ask @nobody please"})).await;
    assert_eq!(with["kwant"], without["kwant"], "{with}");
    assert_eq!(saved_text(&state, &with).await, "ask @nobody please");

    let mut lines = Vec::new();
    for _ in 0..100 {
        lines = not_sent_lines(&state, &named).await;
        if !lines.is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert_eq!(lines, [NOBODY_LINE]);
    let roles: Vec<String> = state.db.list_messages(&named, 100).await.unwrap().into_iter().map(|m| m.sender_role).collect();
    assert!(roles.ends_with(&["kwant".to_string(), "system".to_string()]), "the line comes under the answer: {roles:?}");
    assert_eq!(not_sent_lines(&state, &plain).await, Vec::<String>::new());
}

/// A package name in a channel is answered with no line.
#[tokio::test]
async fn a_package_name_in_a_channel_gets_no_line() {
    let (app, state, _tmp) = setup().await;
    let (ann, bob) = (new_bot(&app, "Ann").await, new_bot(&app, "Bob").await);
    let desk = new_channel(&app, "desk", &bob, &[&ann, &bob]).await;
    answered(&app, &state, json!({"channel_id": desk, "prompt": "npm i @types/node"})).await;
    // No fixed sleep: the line of a later message shows the earlier answer had time for its own
    answered(&app, &state, json!({"channel_id": desk, "prompt": "ask @nobody please"})).await;
    let mut lines = Vec::new();
    for _ in 0..100 {
        lines = not_sent_lines(&state, &desk).await;
        if lines.iter().any(|l| l.contains("nobody")) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert_eq!(lines, [NOBODY_LINE]);
}

/// accented-name-reaches-its-bot: "@José" was read as "@Jos", so José wasn't asked and the chat said
/// "Not sent to Jos". A wrong name with accents is said whole.
#[tokio::test]
async fn a_bot_named_with_its_accents_in_a_channel_answers_and_gets_no_line() {
    let (app, state, _tmp) = setup().await;
    let (ann, bob, jose) = (new_bot(&app, "Ann").await, new_bot(&app, "Bob").await, new_bot(&app, "José").await);
    let desk = new_channel(&app, "desk", &bob, &[&ann, &bob, &jose]).await;
    let sent = answered(&app, &state, json!({"channel_id": desk, "prompt": "@José can you look?"})).await;
    assert_eq!(sent["kwant"], "José", "{sent}");
    // No fixed sleep: the line of a later message shows the earlier answer had time for its own
    answered(&app, &state, json!({"channel_id": desk, "prompt": "ask @Renée please"})).await;
    let mut lines = Vec::new();
    for _ in 0..100 {
        lines = not_sent_lines(&state, &desk).await;
        if lines.iter().any(|l| l.contains("Ren")) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert_eq!(lines, ["Not sent to Renée: no teammate has that name here"]);
}

/// The chat's lines once one of them has `text`: that line shows earlier answers had time for theirs.
async fn lines_up_to(state: &AppState, chat: &str, text: &str) -> Vec<String> {
    let mut lines = Vec::new();
    for _ in 0..100 {
        lines = not_sent_lines(state, chat).await;
        if lines.iter().any(|l| l.contains(text)) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    lines
}

/// team-names-with-accents: a team called "Équipe" typed as "@équipe" got "Not sent to équipe: no
/// teammate has that name here".
#[tokio::test]
async fn a_team_with_accents_is_found_in_any_case_and_gets_no_line() {
    let (app, state, _tmp) = setup().await;
    let (ann, bob) = (new_bot(&app, "Ann").await, new_bot(&app, "Bob").await);
    for team in ["Équipe", "Opera"] {
        ok(&app, "POST", "/api/teams", Some(json!({"name": team, "lead_kwant_id": ann, "member_kwants": [ann, bob]}))).await;
    }
    for (chat, tag, team) in [
        ("exact", "@Équipe", "Équipe"),
        ("lower", "@équipe", "Équipe"),
        ("upper", "@ÉQUIPE", "Équipe"),
        ("two-characters", "@e\u{301}quipe", "Équipe"),
        ("accent-typed", "@Opéra", "Opera"),
    ] {
        let desk = new_channel(&app, chat, &bob, &[&ann, &bob]).await;
        let sent = answered(&app, &state, json!({"channel_id": desk, "prompt": format!("{tag} please look")})).await;
        assert_eq!(sent["team"], team, "{tag}: {sent}");
        answered(&app, &state, json!({"channel_id": desk, "prompt": "ask @nobody please"})).await;
        assert_eq!(lines_up_to(&state, &desk, "nobody").await, [NOBODY_LINE], "{tag}");
    }
}

/// Guards, the same before and after team-names-with-accents: a tag without accents doesn't find a team
/// that has them, and a team named almost like a bot doesn't take the bot's messages.
#[tokio::test]
async fn a_plain_tag_and_a_bots_own_name_dont_find_a_team_with_accents() {
    let (app, state, _tmp) = setup().await;
    let (ann, bob, jose) = (new_bot(&app, "Ann").await, new_bot(&app, "Bob").await, new_bot(&app, "José").await);
    for team in ["Équipe", "Josè"] {
        ok(&app, "POST", "/api/teams", Some(json!({"name": team, "lead_kwant_id": ann, "member_kwants": [ann, bob]}))).await;
    }
    let desk = new_channel(&app, "desk", &bob, &[&ann, &bob, &jose]).await;
    let sent = answered(&app, &state, json!({"channel_id": desk, "prompt": "@José please look"})).await;
    assert_eq!(sent["kwant"], "José", "{sent}");
    let sent = answered(&app, &state, json!({"channel_id": desk, "prompt": "ask @equipe please"})).await;
    assert!(sent["team"].is_null(), "{sent}");
    assert_eq!(lines_up_to(&state, &desk, "equipe").await, ["Not sent to equipe: no teammate has that name here"]);
}

/// team-names-with-accents: kwant refuses a Zoë next to a Zoe since names-and-handles, but older ones
/// exist. The message goes to the one whose name was typed, not to the first in the list.
#[tokio::test]
async fn of_two_older_bots_the_one_with_the_typed_name_answers() {
    let (app, state, _tmp) = setup().await;
    let bob = new_bot(&app, "Bob").await;
    for name in ["Zoe", "Zoë"] {
        let old: kwnt::db::models::NewKwant = serde_json::from_value(bot(name)).unwrap();
        state.db.create_kwant(&SpaceId::default_space(), &old).await.unwrap();
    }
    for (tag, name) in [("@Zoë", "Zoë"), ("@zoë", "Zoë"), ("@Zoe", "Zoe"), ("@zoe", "Zoe")] {
        let sent = answered(&app, &state, json!({"kwant_id": bob, "prompt": format!("{tag} please look")})).await;
        assert_eq!(sent["kwant"], name, "{tag}: {sent}");
    }
}

/// Guard, the same before and after: Japanese needs no space around a name.
#[tokio::test]
async fn a_name_between_japanese_words_still_reaches_its_bot() {
    let (app, state, _tmp) = setup().await;
    let (ann, bob) = (new_bot(&app, "Ann").await, new_bot(&app, "Bob").await);
    for (name, text) in [("after", "@Annさんお願いします"), ("before", "お願い@Ann")] {
        let desk = new_channel(&app, name, &bob, &[&ann, &bob]).await;
        let sent = answered(&app, &state, json!({"channel_id": desk, "prompt": text})).await;
        assert_eq!(sent["kwant"], "Ann", "{text}: {sent}");
    }
}

/// An unknown name that looks like a team's (`@no-squad`) doesn't take a team chat's message away
/// from the team.
#[tokio::test]
async fn an_unknown_team_like_name_in_a_team_chat_still_goes_to_the_team() {
    let (app, state, _tmp) = setup().await;
    let (ann, bob) = (new_bot(&app, "Ann").await, new_bot(&app, "Bob").await);
    ok(&app, "POST", "/api/teams", Some(json!({"name": "core", "lead_kwant_id": ann, "member_kwants": [ann, bob]}))).await;
    let chat = state.db.team_channel(&SpaceId::default_space(), "core").await.unwrap().expect("the team's chat");
    let sent = answered(&app, &state, json!({"channel_id": chat, "prompt": "ask @no-squad please"})).await;
    assert_eq!(sent["team"], "core", "{sent}");
}

/// Guards, the same before and after unknown-at-name-still-sends: names that are somebody's still
/// choose who answers, and links, emails and package names with a hyphen never did.
#[tokio::test]
async fn real_names_links_and_emails_go_where_they_always_went() {
    let (app, state, _tmp) = setup().await;
    let (ann, bob) = (new_bot(&app, "Ann").await, new_bot(&app, "Bob").await);
    new_bot(&app, "Mary-Jane").await;
    ok(&app, "POST", "/api/teams", Some(json!({"name": "core", "lead_kwant_id": ann, "member_kwants": [ann, bob]}))).await;
    for (text, who) in [
        ("@Ann please look", "Ann"),
        ("read @Ann/notes", "Ann"),
        ("@MaryJane please look", "Mary-Jane"),
        ("@Mary-Jane please look", "Mary-Jane"),
        ("see https://www.tiktok.com/@munichspots/video/7301", "Bob"),
        ("mail nobody@example.com", "Bob"),
        ("npm i @angular-devkit/core", "Bob"),
    ] {
        let sent = answered(&app, &state, json!({"kwant_id": bob, "prompt": text})).await;
        assert_eq!(sent["kwant"], who, "{text}: {sent}");
    }
    let desk = new_channel(&app, "desk", &bob, &[&ann, &bob]).await;
    let sent = answered(&app, &state, json!({"channel_id": desk, "prompt": "@core please look"})).await;
    assert_eq!(sent["team"], "core", "{sent}");
}

/// Guard: a deleted bot's chat is still a 404 that saves nothing, unknown name or not.
#[tokio::test]
async fn a_deleted_bots_chat_is_still_gone_with_an_unknown_at_name() {
    let (app, state, _tmp) = setup().await;
    let bob = new_bot(&app, "Bob").await;
    ok(&app, "DELETE", &format!("/api/kwants/{bob}"), None).await;
    let (s, v) = call(&app, "POST", "/api/chat/send", Some(json!({"kwant_id": bob, "prompt": "ask @nobody please", "sender_id": "user"}))).await;
    assert_eq!(s, StatusCode::NOT_FOUND, "{v}");
    assert!(state.db.list_messages(&bob, 10).await.unwrap().is_empty());
}
