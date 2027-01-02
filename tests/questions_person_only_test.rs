//! `POST /api/questions/:id/answer` is the person's only (Rigel, #646 advisory 1). The answer is
//! saved as the person's own message and resumes the bot with it, so a bot's turn token gets a 403
//! and the question stays open, whether the bot asked it or another bot did. The person still
//! answers from this machine, or from another one with their token. Dismissing is the person's too,
//! except that a bot takes back what it asked in a turn of its own.

use axum::{
    body::{to_bytes, Body},
    extract::ConnectInfo,
    http::{Request, StatusCode},
    Router,
};
use kwnt::{
    broker::PermissionBroker,
    config::Config,
    db::{models::NewKwant, questions::QuestionPlace, spaces::SpaceId, Database},
    router::LayaRouter,
    server::{
        auth::{ApiToken, Require},
        continuity::{SelfScope, TurnOrigin},
        create_router, mcp_runtime, AppState,
    },
    tools::ToolRunner,
};
use serde_json::{json, Value};
use std::net::SocketAddr;
use std::sync::Arc;
use tempfile::{tempdir, TempDir};
use tower::ServiceExt;

const TOKEN: &str = "questions-test-token-0123456789abcdef";

async fn setup() -> (Router, AppState, TempDir) {
    setup_with(Require::Auto).await
}

/// [`setup`] with `KWNT_REQUIRE_TOKEN` as `require`.
async fn setup_with(require: Require) -> (Router, AppState, TempDir) {
    let tmp = tempdir().unwrap();
    let data = tmp.path().to_path_buf();
    let db = Database::init(&data).await.unwrap();
    db.set_setting("keep_going_turns", "0").await.unwrap();
    let config = Config { data_dir: data.clone(), ..Config::default() };
    let mut state = AppState::new(
        config.clone(),
        db,
        ToolRunner::new(data.join("workspace")),
        PermissionBroker::new(),
        LayaRouter::new(config.laya_url.clone()),
    );
    state.api_token = Arc::new(ApiToken::for_tests(TOKEN, require, config.port));
    (create_router(state.clone()), state, tmp)
}

/// POST `uri` with `body`, from loopback or (`remote`) from another machine, with an optional bearer.
async fn post(app: &Router, uri: &str, body: Value, bearer: Option<&str>, remote: bool) -> (StatusCode, Value) {
    let bearer = bearer.map(|t| format!("Bearer {t}"));
    post_with(app, uri, body, bearer.as_deref().as_slice(), false, remote).await
}

/// [`post`] with these `Authorization` headers and, for `signed_in`, the cookie of the app's sign-in.
async fn post_with(app: &Router, uri: &str, body: Value, auth: &[&str], signed_in: bool, remote: bool) -> (StatusCode, Value) {
    let host = if remote { "kwnt.example.com" } else { "127.0.0.1:8799" };
    let peer: SocketAddr = if remote { "203.0.113.9:40000" } else { "127.0.0.1:40000" }.parse().unwrap();
    let mut b = Request::builder().method("POST").uri(uri).header("host", host).header("content-type", "application/json");
    for a in auth {
        b = b.header("authorization", *a);
    }
    if signed_in {
        b = b.header("cookie", format!("kwnt_token={TOKEN}"));
    }
    let mut req = b.body(Body::from(body.to_string())).unwrap();
    req.extensions_mut().insert(ConnectInfo(peer));
    let res = app.clone().oneshot(req).await.unwrap();
    let status = res.status();
    let bytes = to_bytes(res.into_body(), 1 << 20).await.unwrap();
    (status, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
}

/// A live turn token for `bot`, as its own tools get it.
async fn turn_token(state: &AppState, bot: &kwnt::db::models::Kwant) -> String {
    let turn = format!("turn-{}", bot.id);
    let scope = SelfScope {
        kwant_id: bot.id.clone(),
        kwant_name: bot.name.clone(),
        origin: Some(TurnOrigin { direct_kwant_id: Some(bot.id.clone()), ..Default::default() }),
        cancel: Some(tokio_util::sync::CancellationToken::new()),
        turn_id: Some(turn.clone()),
        sandbox_target: Some(bot.id.clone()),
        ..Default::default()
    };
    mcp_runtime::prepare_turn_with_self(state, bot, Some(turn), None, Some(scope)).await.unwrap().1
}

/// A question `bot` asked in an earlier turn of its own.
async fn ask(state: &AppState, bot: &kwnt::db::models::Kwant, text: &str) -> String {
    ask_in(state, bot, text, Some("an-earlier-turn".into())).await
}

/// A question in `bot`'s name, asked in `turn_id`; without one, kwant asked it.
async fn ask_in(state: &AppState, bot: &kwnt::db::models::Kwant, text: &str, turn_id: Option<String>) -> String {
    let place = QuestionPlace { kwant_id: bot.id.clone(), direct_kwant_id: Some(bot.id.clone()), turn_id, ..Default::default() };
    state.db.create_question(&place, text, &["Yes".into(), "No".into()]).await.unwrap().id
}

async fn status(state: &AppState, id: &str) -> String {
    state.db.get_question(id).await.unwrap().unwrap().status
}

#[tokio::test]
async fn a_bot_cannot_answer_a_question_and_the_person_can() {
    let (app, state, _tmp) = setup().await;
    let sp = SpaceId::default_space();
    let asker = state.db.list_kwants(&sp).await.unwrap()[0].clone();
    let other = NewKwant {
        name: "Ben".into(),
        title: "Helper".into(),
        persona_prompt: "Helps.".into(),
        soul: String::new(),
        avatar_sprite: "ben".into(),
        driver_type: "api".into(),
        preferred_model: "auto".into(),
    };
    let other = state.db.create_kwant(&sp, &other).await.unwrap();
    let own = ask(&state, &asker, "Ship it tonight?").await;
    let theirs = ask(&state, &other, "Use the blue one?").await;

    // The asking bot's own turn token, from this machine: 403, and the question stays open
    let token = turn_token(&state, &asker).await;
    for (id, what) in [(&own, "its own question"), (&theirs, "another bot's question")] {
        for body in [json!({"choice": 0}), json!({"text": "yes, go"})] {
            let (s, v) = post(&app, &format!("/api/questions/{id}/answer"), body, Some(&token), false).await;
            assert_eq!((s, v["code"].as_str()), (StatusCode::FORBIDDEN, Some("person_only")), "{what}: {v}");
        }
        assert_eq!(status(&state, id).await, "open", "{what}");
    }

    // From another machine with no token: 401; with the person's token: answered
    let (s, _) = post(&app, &format!("/api/questions/{theirs}/answer"), json!({"choice": 1}), None, true).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
    let (s, v) = post(&app, &format!("/api/questions/{theirs}/answer"), json!({"choice": 1}), Some(TOKEN), true).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["question"]["status"], "answered");

    // The person on this machine (the app's own page): answered
    let (s, v) = post(&app, &format!("/api/questions/{own}/answer"), json!({"text": "yes, go"}), None, false).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(status(&state, &own).await, "answered");
}

/// A second bot in the default space.
async fn other_bot(state: &AppState) -> kwnt::db::models::Kwant {
    let ben = NewKwant {
        name: "Ben".into(),
        title: "Helper".into(),
        persona_prompt: "Helps.".into(),
        soul: String::new(),
        avatar_sprite: "ben".into(),
        driver_type: "api".into(),
        preferred_model: "auto".into(),
    };
    state.db.create_kwant(&SpaceId::default_space(), &ben).await.unwrap()
}

/// `POST /api/questions/:id/cancel` from a bot that didn't ask: 403 `not_the_asker`, from this
/// machine too, and the question stays open; so does a bearer that is no live turn's. The person
/// still dismisses it (#653, 0.9.14).
#[tokio::test]
async fn a_different_bot_cannot_dismiss_a_question() {
    let (app, state, _tmp) = setup().await;
    let asker = state.db.list_kwants(&SpaceId::default_space()).await.unwrap()[0].clone();
    let other = other_bot(&state).await;
    let q = ask(&state, &asker, "Ship it tonight?").await;
    let uri = format!("/api/questions/{q}/cancel");

    let other_token = turn_token(&state, &other).await;
    for (bearer, what) in [(other_token.as_str(), "another bot's turn token"), ("not-a-live-turn-token", "a made-up bearer")] {
        let (s, v) = post(&app, &uri, json!({}), Some(bearer), false).await;
        assert_eq!((s, v["code"].as_str()), (StatusCode::FORBIDDEN, Some("not_the_asker")), "{what}: {v}");
        assert_eq!(status(&state, &q).await, "open", "{what}");
    }

    // The person on this machine, and from another one with their token
    let (s, v) = post(&app, &uri, json!({}), None, false).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(status(&state, &q).await, "cancelled");
    let q2 = ask(&state, &asker, "Use the blue one?").await;
    let (s, v) = post(&app, &format!("/api/questions/{q2}/cancel"), json!({}), Some(TOKEN), true).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(status(&state, &q2).await, "cancelled");
}

/// The bot that asked may take its own question back with its live turn token: 200, cancelled.
#[tokio::test]
async fn the_asking_bot_can_dismiss_its_own_question() {
    let (app, state, _tmp) = setup().await;
    let asker = state.db.list_kwants(&SpaceId::default_space()).await.unwrap()[0].clone();
    let other = other_bot(&state).await;
    let mine = ask(&state, &asker, "Ship it tonight?").await;
    let theirs = ask(&state, &other, "Use the blue one?").await;

    let token = turn_token(&state, &asker).await;
    let (s, v) = post(&app, &format!("/api/questions/{mine}/cancel"), json!({}), Some(&token), false).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["status"], "cancelled", "{v}");
    assert_eq!(status(&state, &mine).await, "cancelled");

    // The same token on the other bot's question: 403, still open
    let (s, v) = post(&app, &format!("/api/questions/{theirs}/cancel"), json!({}), Some(&token), false).await;
    assert_eq!((s, v["code"].as_str()), (StatusCode::FORBIDDEN, Some("not_the_asker")), "{v}");
    assert_eq!(status(&state, &theirs).await, "open");
}

/// A question kwant asks in a bot's name has no turn behind it: no bot dismisses it, whether kwant's own
/// sign-in is on or off (`never`). The bot still takes back what it asked itself, and the person
/// dismisses both.
#[tokio::test]
async fn only_the_person_dismisses_what_kwant_asked() {
    for require in [Require::Auto, Require::Never] {
        let (app, state, _tmp) = setup_with(require).await;
        let named = state.db.list_kwants(&SpaceId::default_space()).await.unwrap()[0].clone();
        let other = other_bot(&state).await;
        let kwants = ask_in(&state, &named, "Keep going?", None).await;
        let uri = format!("/api/questions/{kwants}/cancel");
        let (token, others) = (turn_token(&state, &named).await, turn_token(&state, &other).await);
        for (bearer, what) in [(token.as_str(), "the bot it names"), (others.as_str(), "another bot"), ("not-a-live-turn-token", "a made-up bearer")] {
            let (s, v) = post(&app, &uri, json!({}), Some(bearer), false).await;
            assert_eq!((s, v["code"].as_str()), (StatusCode::FORBIDDEN, Some("not_the_asker")), "{what}: {v}");
            assert_eq!(v["error"], "only the person can dismiss this question", "{what}");
            assert_eq!(status(&state, &kwants).await, "open", "{what}");
        }

        // With the same token: its own question from an earlier turn, not the other bot's
        let (mine, theirs) = (ask(&state, &named, "Ship it tonight?").await, ask(&state, &other, "Use the blue one?").await);
        let (s, v) = post(&app, &format!("/api/questions/{mine}/cancel"), json!({}), Some(&token), false).await;
        assert_eq!((s, status(&state, &mine).await.as_str()), (StatusCode::OK, "cancelled"), "{v}");
        let (s, v) = post(&app, &format!("/api/questions/{theirs}/cancel"), json!({}), Some(&token), false).await;
        assert_eq!((s, status(&state, &theirs).await.as_str()), (StatusCode::FORBIDDEN, "open"), "{v}");

        let (s, v) = post(&app, &uri, json!({}), None, false).await;
        assert_eq!((s, status(&state, &kwants).await.as_str()), (StatusCode::OK, "cancelled"), "{v}");
        let again = ask_in(&state, &named, "Keep going now?", None).await;
        let (s, v) = post(&app, &format!("/api/questions/{again}/cancel"), json!({}), Some(TOKEN), true).await;
        assert_eq!((s, status(&state, &again).await.as_str()), (StatusCode::OK, "cancelled"), "{v}");
    }
}

// Behind a proxy with its own password prompt, the browser sends that password with every request.

const BASIC: &str = "Basic YW5uOmludmVudGVk";

/// What the person, signed in and behind such a proxy, types to `bot` in its direct chat.
async fn types(app: &Router, bot: &str, text: &str) -> Value {
    let body = json!({"kwant_id": bot, "prompt": text, "sender_id": "user"});
    let (s, v) = post_with(app, "/api/chat/send", body, &[BASIC], true, true).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    v
}

/// The proxy's password makes nobody a bot: the card's button, dismissing and a typed answer work, and
/// the message is saved as the person's, also where kwant's own sign-in is off (`never`).
#[tokio::test]
async fn a_proxys_basic_login_is_no_bots_token() {
    for (require, signed_in) in [(Require::Auto, true), (Require::Never, false)] {
        let (app, state, _tmp) = setup_with(require).await;
        let asker = state.db.list_kwants(&SpaceId::default_space()).await.unwrap()[0].clone();
        for basic in [BASIC, "basic YW5uOmludmVudGVk", "BASIC  YW5uOmludmVudGVk", "Basic"] {
            let tapped = ask(&state, &asker, "Ship it tonight?").await;
            let (s, v) = post_with(&app, &format!("/api/questions/{tapped}/answer"), json!({"choice": 0}), &[basic], signed_in, true).await;
            assert_eq!((s, status(&state, &tapped).await.as_str()), (StatusCode::OK, "answered"), "{basic}: {v}");
            let dismissed = ask(&state, &asker, "Use the blue one?").await;
            let (s, v) = post_with(&app, &format!("/api/questions/{dismissed}/cancel"), json!({}), &[basic], signed_in, true).await;
            assert_eq!((s, status(&state, &dismissed).await.as_str()), (StatusCode::OK, "cancelled"), "{basic}: {v}");
        }
        let typed = ask(&state, &asker, "Which day?").await;
        types(&app, &asker.id, "Friday, please").await;
        assert_eq!(status(&state, &typed).await, "answered");
        let said = state.db.list_messages(&asker.id, 50).await.unwrap();
        let theirs = said.iter().find(|m| m.sender_role == "user" && m.text == "Friday, please").expect("the typed answer");
        assert!(!theirs.meta.as_deref().unwrap_or_default().contains("sent_by_bot"), "{:?}", theirs.meta);
    }
}

/// A bot's turn token next to the proxy's login stays a bot's, in a header of its own or joined into one.
#[tokio::test]
async fn a_bots_token_next_to_a_basic_login_is_still_refused() {
    let (app, state, _tmp) = setup().await;
    let asker = state.db.list_kwants(&SpaceId::default_space()).await.unwrap()[0].clone();
    let other = other_bot(&state).await;
    let q = ask(&state, &asker, "Ship it tonight?").await;
    let bearer = format!("Bearer {}", turn_token(&state, &other).await);
    let (joined, glued) = (format!("{BASIC}, {bearer}"), format!("{BASIC},{bearer}"));
    for auth in [vec![BASIC, bearer.as_str()], vec![bearer.as_str(), BASIC], vec![joined.as_str()], vec![glued.as_str()]] {
        let (s, v) = post_with(&app, &format!("/api/questions/{q}/answer"), json!({"choice": 0}), &auth, true, false).await;
        assert_eq!((s, v["code"].as_str()), (StatusCode::FORBIDDEN, Some("person_only")), "{auth:?}: {v}");
        let (s, v) = post_with(&app, &format!("/api/questions/{q}/cancel"), json!({}), &auth, true, false).await;
        assert_eq!((s, v["code"].as_str()), (StatusCode::FORBIDDEN, Some("not_the_asker")), "{auth:?}: {v}");
        assert_eq!(status(&state, &q).await, "open", "{auth:?}");
        let body = json!({"kwant_id": asker.id, "prompt": "Yes", "sender_id": "user"});
        let (s, v) = post_with(&app, "/api/chat/send", body, &auth, true, false).await;
        assert_eq!((s, status(&state, &q).await.as_str()), (StatusCode::OK, "open"), "{auth:?}: {v}");
    }
}

/// The proxy's login signs nobody in to kwant: from another machine, and everywhere with `always`.
#[tokio::test]
async fn a_basic_login_signs_nobody_in() {
    for (require, remote) in [(Require::Auto, true), (Require::Always, true), (Require::Always, false)] {
        let (app, state, _tmp) = setup_with(require).await;
        let asker = state.db.list_kwants(&SpaceId::default_space()).await.unwrap()[0].clone();
        let q = ask(&state, &asker, "Ship it tonight?").await;
        for (uri, body) in [
            (format!("/api/questions/{q}/answer"), json!({"choice": 0})),
            (format!("/api/questions/{q}/cancel"), json!({})),
            ("/api/chat/send".to_string(), json!({"kwant_id": asker.id, "prompt": "Yes", "sender_id": "user"})),
        ] {
            let (s, v) = post_with(&app, &uri, body, &[BASIC], false, remote).await;
            assert_eq!(s, StatusCode::UNAUTHORIZED, "{uri}: {v}");
        }
        assert_eq!(status(&state, &q).await, "open");
    }
}
