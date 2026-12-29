//! yes-once-for-the-same-update: after two yeses to updating the same public thing, the card offers
//! "don't ask again"; from then on the bot still asks and kwant answers with one line in the chat.
//! Only the person's tap in kwant makes that standing yes, and anything different brings the card back.

use crate::common;

use common::*;
use kwnt::server::continuity::{SelfScope, TurnOrigin};
use kwnt::RuntimeEvent;
use serde_json::{json, Value};
use std::time::Duration;

const GAME: &str = "https://www.roblox.com/games/7315550142/Sky-Harbor-Storm-Season";
const YES: &str = "Yes, update the public game";

/// A question about an update as a bot sends it, with `change` over it (a `null` leaves a key out).
fn question(address: &str, change: Value) -> Value {
    let mut args = json!({
        "question": "May I update Sky Harbor for all players?",
        "choices": [YES, "Not yet"],
        "why_you": "outside",
        "checked": "All 48 tests pass.",
        "update": {"name": "Sky Harbor", "address": address, "yes_choice": 0, "tests": "passed"},
    });
    for (k, v) in change.as_object().unwrap() {
        match (k.as_str(), v) {
            ("tests", v) => args["update"]["tests"] = v.clone(),
            (k, Value::Null) => {
                args.as_object_mut().unwrap().remove(k);
            }
            (k, v) => args[k] = v.clone(),
        }
    }
    args
}

/// A bot's running turn: its token for kwnt's tools.
async fn turn(env: &Env, bot: &str, origin: TurnOrigin, guarded: bool) -> String {
    let turn = format!("turn-{}", uuid_like());
    let scope = SelfScope {
        kwant_id: bot.into(),
        kwant_name: env.state.db.get_kwant(bot).await.unwrap().unwrap().name,
        origin: Some(origin),
        cancel: Some(tokio_util::sync::CancellationToken::new()),
        turn_id: Some(turn.clone()),
        guarded,
        ..Default::default()
    };
    env.state.self_tools.lock().await.insert(turn.clone(), scope);
    turn
}

fn uuid_like() -> u64 {
    static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    N.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

fn channel(id: &str) -> TurnOrigin {
    TurnOrigin { channel_id: Some(id.into()), ..Default::default() }
}

fn direct(bot: &str) -> TurnOrigin {
    TurnOrigin { direct_kwant_id: Some(bot.into()), ..Default::default() }
}

/// The bot calls `ask_user`; the call returns once it is answered.
fn ask(env: &Env, token: &str, args: Value) -> tokio::task::JoinHandle<String> {
    let (app, token) = (env.app.clone(), token.to_string());
    tokio::spawn(async move {
        let body = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": "ask_user", "arguments": args}});
        let (_, v) = call_with(&app, "POST", "/api/mcp/self", Some(body), &[("authorization", &format!("Bearer {token}"))]).await;
        v["result"]["content"][0]["text"].as_str().unwrap_or_default().to_string()
    })
}

async fn open_in(env: &Env, chat: &str) -> Vec<Value> {
    let (_, list) = call(&env.app, "GET", &format!("/api/questions?status=open&context_id={chat}"), None).await;
    list.as_array().cloned().unwrap_or_default()
}

/// The chat's one open question and its card's `meta` and text.
async fn card(env: &Env, chat: &str) -> (String, Value, String) {
    for _ in 0..200 {
        if let Some(q) = open_in(env, chat).await.first() {
            let (id, mid) = (q["id"].as_str().unwrap().to_string(), q["message_id"].as_str().unwrap().to_string());
            let m = env.state.db.get_message(&mid).await.unwrap().unwrap();
            return (id, serde_json::from_str(m.meta.as_deref().unwrap()).unwrap(), m.text);
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("no card in {chat}");
}

async fn answer(env: &Env, id: &str, body: Value) -> (u16, Value) {
    let (s, v) = call(&env.app, "POST", &format!("/api/questions/{id}/answer"), Some(body)).await;
    (s.as_u16(), v)
}

/// `bot` asks in `chat` and gets a card, and the person taps choice `i`. What the card's `meta` was.
async fn asks_and_taps(env: &Env, bot: &str, chat: &str, args: Value, i: usize) -> Value {
    let origin = if chat == bot { direct(bot) } else { channel(chat) };
    let asked = ask(env, &turn(env, bot, origin, false).await, args);
    let (id, meta, _) = card(env, chat).await;
    let (s, v) = answer(env, &id, json!({"choice": i})).await;
    assert_eq!(s, 200, "{v}");
    assert!(asked.await.unwrap().starts_with("The user answered: "));
    meta
}

/// Two yeses in a row to updates of `address`.
async fn two_yeses(env: &Env, bot: &str, chat: &str, address: &str) {
    for _ in 0..2 {
        let meta = asks_and_taps(env, bot, chat, question(address, json!({})), 0).await;
        assert!(meta.get("offer").is_none(), "not before two yeses: {meta}");
    }
}

/// The person taps "don't ask again" on the third card: the standing yes.
async fn standing_yes(env: &Env, bot: &str, chat: &str, address: &str) -> Value {
    two_yeses(env, bot, chat, address).await;
    let origin = if chat == bot { direct(bot) } else { channel(chat) };
    let asked = ask(env, &turn(env, bot, origin, false).await, question(address, json!({})));
    let (id, meta, _) = card(env, chat).await;
    assert!(meta["offer"].is_object(), "the third card offers it: {meta}");
    let (s, v) = answer(env, &id, json!({"choice": 0, "always": true})).await;
    assert_eq!(s, 200, "{v}");
    assert_eq!(asked.await.unwrap(), format!("The user answered: {YES}"), "the bot isn't told that it needn't ask");
    v["standing"].clone()
}

/// The chat's lines about an update kwant answered.
async fn lines(env: &Env, chat: &str) -> Vec<(String, Value)> {
    messages(env, chat)
        .await
        .into_iter()
        .filter_map(|m| Some((m.text, serde_json::from_str::<Value>(m.meta.as_deref()?).ok()?)))
        .filter(|(_, meta)| meta["kind"] == "standing_yes_used")
        .collect()
}

async fn bot_name(env: &Env, id: &str) -> String {
    env.state.db.get_kwant(id).await.unwrap().unwrap().name
}

async fn new_bot(env: &Env, name: &str) -> String {
    let body = json!({"name": name, "title": format!("{name} the tester"), "persona_prompt": "Test persona",
        "avatar_sprite": "s", "driver_type": "api", "preferred_model": "claude"});
    let (s, v) = call(&env.app, "POST", "/api/kwants", Some(body)).await;
    assert!(s.is_success(), "{v}");
    v["id"].as_str().unwrap().to_string()
}

/// A team led by `a` with these members: its id and its chat's id.
async fn team(env: &Env, name: &str, members: &[&str]) -> (String, String) {
    let (s, v) = call(&env.app, "POST", "/api/teams", Some(json!({"name": name, "lead_kwant_id": env.a, "member_kwants": members}))).await;
    assert!(s.is_success(), "{v}");
    let id = v["id"].as_str().or(v["team"]["id"].as_str()).unwrap().to_string();
    let space = kwnt::db::spaces::SpaceId::default_space();
    (id, env.state.db.team_channel(&space, name).await.unwrap().expect("the team's chat"))
}

/// The live day, replayed: three bots of one team ask four times about one game, once with its
/// title in the address. The third card offers it, and the fourth question is one line.
#[tokio::test]
async fn the_fourth_question_about_the_same_update_is_one_line() {
    let env = setup().await;
    let (a, b) = (env.a.clone(), env.b.clone());
    let c = new_bot(&env, "Scripty").await;
    let (team_id, chat) = team(&env, "game-studio", &[&a, &b, &c]).await;
    let plain = "https://www.roblox.com/games/7315550142";
    for (bot, address) in [(&a, plain), (&b, GAME)] {
        let meta = asks_and_taps(&env, bot, &chat, question(address, json!({})), 0).await;
        assert!(meta.get("offer").is_none(), "{meta}");
    }

    let mut rx = env.state.event_sender.subscribe();
    let asked = ask(&env, &turn(&env, &a, channel(&chat), false).await, question(plain, json!({})));
    let (id, meta, text) = card(&env, &chat).await;
    assert_eq!(
        meta["offer"],
        json!({"name": "Sky Harbor", "address": "roblox.com/games/7315550142", "choice": 0, "yeses": 2, "scope": "team", "covers": "game-studio",
            // Whose word it is, and how far a yes goes
            "bot": bot_name(&env, &a).await, "tests": "passed", "days": 30, "a_day": 5})
    );
    let says = format!("\n\n{} says this updates Sky Harbor (https://roblox.com/games/7315550142).", bot_name(&env, &a).await);
    assert!(text.ends_with(&says), "teammates read the address, and whose word it is: {text}");
    // The extra choice is no choice of the bot's: Telegram, email, the push and Needs you read these
    assert_eq!(meta["choices"], json!([YES, "Not yet"]));
    assert_eq!(open_in(&env, &chat).await[0]["choices"], json!([YES, "Not yet"]));
    let (s, v) = answer(&env, &id, json!({"choice": 0, "always": true})).await;
    assert_eq!(s, 200, "{v}");
    asked.await.unwrap();
    let row = format!("team:{team_id}:update:roblox.com/games/7315550142");
    assert_eq!((&v["standing"]["id"], &v["standing"]["covers"], &v["standing"]["taken_back"]), (&json!(row), &json!("game-studio"), &json!(false)), "{v}");
    let mut pushed = Vec::new();
    while let Ok(e) = rx.try_recv() {
        if let RuntimeEvent::Notify { kind, title, body, .. } = e.unscoped() {
            pushed.push(format!("{kind} {title} {body}"));
        }
    }
    assert!(pushed.iter().any(|p| p.starts_with("question_asked")) && !pushed.iter().any(|p| p.contains("ask again")), "{pushed:?}");

    // The third bot asks: kwant answers
    let space = kwnt::db::spaces::SpaceId::default_space();
    let notes = env.state.db.list_decision_notes(&space, &[], 100).await.unwrap().len();
    let before = messages(&env, &chat).await.len();
    let told = ask(&env, &turn(&env, &c, channel(&chat), false).await, question(GAME, json!({"choices": ["Not yet", "Yes, go"], "update":
        {"name": "The harbor game", "address": GAME, "yes_choice": 1, "tests": "none"}})));
    let told = tokio::time::timeout(Duration::from_secs(20), told).await.expect("answered at once").unwrap();
    assert_eq!(told, "The person allowed updates of Sky Harbor without asking, today: go ahead with “Yes, go”. Say in your reply what you changed.");
    let after = messages(&env, &chat).await;
    assert_eq!(after.len(), before + 1, "one line and nothing else");
    assert!(!after.iter().skip(before).any(|m| m.sender_role == "user"), "nothing in the person's name");
    let (text, meta) = lines(&env, &chat).await.pop().unwrap();
    assert_eq!(text, "Scripty went ahead with updating Sky Harbor (roblox.com/games/7315550142) without asking, and says there are no tests. You allowed that today.");
    assert_eq!(meta["tests"], "none", "what the bot said");
    assert_eq!((&meta["bot"], &meta["standing"]["id"], &meta["standing"]["taken_back"]), (&json!("Scripty"), &json!(row), &json!(false)), "{meta}");
    assert!(open_in(&env, &chat).await.is_empty());
    assert_eq!(env.state.db.list_decision_notes(&space, &[], 100).await.unwrap().len(), notes, "no note on how the person decides");
    while let Ok(e) = rx.try_recv() {
        match e.unscoped() {
            RuntimeEvent::Notify { kind, body, .. } => panic!("no push: {kind} {body}"),
            RuntimeEvent::QuestionUpdated { question } => assert_ne!(question["status"], "open", "never open: {question}"),
            _ => {}
        }
    }
    let q = env.state.db.get_question(meta["question_id"].as_str().unwrap()).await.unwrap().unwrap();
    assert_eq!((q.status.as_str(), q.answer.as_deref(), q.why_you.as_deref()), ("answered", Some("Yes, go"), Some("outside")));
}

#[tokio::test]
async fn taken_back_between_two_questions_the_next_one_brings_a_card() {
    let env = setup().await;
    let (a, b) = (env.a.clone(), env.b.clone());
    let (_, chat) = team(&env, "game-studio", &[&a, &b]).await;
    let standing = standing_yes(&env, &a, &chat, GAME).await;
    let told = ask(&env, &turn(&env, &b, channel(&chat), false).await, question(GAME, json!({}))).await.unwrap();
    assert!(told.starts_with("The person allowed updates of Sky Harbor"), "{told}");

    // Settings list it for every bot in the team, in words
    let (_, rows) = call(&env.app, "GET", &format!("/api/kwants/{b}/always-allowed"), None).await;
    let row = rows.as_array().unwrap().iter().find(|r| r["kind"] == "update").unwrap_or_else(|| panic!("{rows}")).clone();
    assert_eq!((&row["id"], &row["scope"], &row["label"]), (&standing["id"], &json!("team"), &json!("updating Sky Harbor")));
    assert_eq!((&row["name"], &row["address"]), (&json!("Sky Harbor"), &json!("roblox.com/games/7315550142")));
    assert!(standing["until"].is_string() && row["until"] == standing["until"], "the same end as on the card: {row}");

    // No other row ends by itself. The list that taking one back returns says the same
    env.state.db.save_bot_wide_allowed(&b, "host", "a.example", "web_fetch").await.unwrap();
    env.state.db.save_bot_wide_allowed(&b, "program", "docker ps", "Bash").await.unwrap();
    env.state.db.save_always_allowed(&b, &b, "web_fetch").await.unwrap();
    let ends = |rows: &Value| -> Vec<(String, Value)> {
        rows.as_array().unwrap().iter().filter_map(|r| Some((r["kind"].as_str().unwrap_or("chat").to_string(), r.get("until")?.clone()))).collect()
    };
    let only_the_update = vec![("update".to_string(), standing["until"].clone())];
    let (_, rows) = call(&env.app, "GET", &format!("/api/kwants/{b}/always-allowed"), None).await;
    assert_eq!((rows.as_array().unwrap().len(), ends(&rows)), (4, only_the_update.clone()), "{rows}");
    let (s, v) = call(&env.app, "DELETE", &format!("/api/kwants/{b}/always-allowed"), Some(json!({"id": "bot:host:a.example"}))).await;
    let left = &v["always_allowed"];
    assert_eq!((s.as_u16(), left.as_array().unwrap().len(), ends(left)), (200, 3, only_the_update), "{v}");

    let (s, v) = call(&env.app, "DELETE", &format!("/api/kwants/{b}/always-allowed"), Some(json!({"id": standing["id"]}))).await;
    assert_eq!((s.as_u16(), &v["revoked"]), (200, &json!(1)), "{v}");
    assert_eq!(lines(&env, &chat).await[0].1["standing"]["taken_back"], true, "a reload shows it");
    let closed = messages(&env, &chat).await.into_iter().filter_map(|m| serde_json::from_str::<Value>(&m.meta?).ok()).find(|m| m["kind"] == "ask_user" && m["standing"].is_object());
    assert_eq!(closed.unwrap()["standing"]["taken_back"], true, "so does the card it came from");

    // The next one is a card without the offer, and it takes two new yeses
    two_yeses(&env, &b, &chat, GAME).await;
    let meta = asks_and_taps(&env, &a, &chat, question(GAME, json!({})), 1).await;
    assert_eq!(meta["offer"]["yeses"], 2, "{meta}");
}

#[tokio::test]
async fn it_is_never_offered_for_anything_else() {
    let env = setup().await;
    let a = env.a.clone();
    let near = "https://www.roblox.com/games/73155501421";
    for (i, (what, change)) in [
        ("money", json!({"why_you": "money"})),
        ("can't be undone", json!({"why_you": "irreversible"})),
        ("a sign-in", json!({"why_you": "secret_or_signin"})),
        ("failed tests", json!({"tests": "failed"})),
        ("unfinished tests", json!({"tests": "unfinished"})),
        ("a first publication", json!({"update": null})),
        ("another game", json!({"update": {"name": "Sky Harbor", "address": near, "yes_choice": 0, "tests": "passed"}})),
        ("a wrong field", json!({"update": {"name": "Sky Harbor", "address": "Sky Harbor", "yes_choice": 0, "tests": "passed"}})),
    ]
    .into_iter()
    .enumerate()
    {
        let address = format!("https://harbor-{i}.example");
        two_yeses(&env, &a, &a, &address).await;
        let asked = ask(&env, &turn(&env, &a, direct(&a), false).await, question(&address, change));
        let (id, meta, _) = card(&env, &a).await;
        assert!(meta.get("offer").is_none(), "{what}: {meta}");
        let (s, v) = answer(&env, &id, json!({"choice": 0, "always": true})).await;
        assert_eq!((s, &v["code"]), (409, &json!("standing_yes_refused")), "{what}: {v}");
        assert_eq!(open_in(&env, &a).await.len(), 1, "{what}: the card stays open");
        assert_eq!(answer(&env, &id, json!({"choice": 1})).await.0, 200);
        asked.await.unwrap();
    }
    assert_eq!(lines(&env, &a).await.len(), 0);
}

#[tokio::test]
async fn it_is_never_used_for_anything_else() {
    let env = setup().await;
    let a = env.a.clone();
    standing_yes(&env, &a, &a, GAME).await;
    let name = bot_name(&env, &a).await;
    for (change, reason, says) in [
        (json!({"why_you": "money"}), "money", "This time it costs money, so kwant asks.".to_string()),
        (json!({"why_you": "irreversible"}), "irreversible", "This time it can’t be undone, so kwant asks.".to_string()),
        (json!({"tests": "failed"}), "tests_failed", format!("This time {name} says a test failed, so kwant asks.")),
        (json!({"tests": "unfinished"}), "tests_unfinished", format!("This time {name} says the tests didn’t finish, so kwant asks.")),
    ] {
        let meta = asks_and_taps(&env, &a, &a, question(GAME, change), 0).await;
        assert_eq!(
            meta["asks_anyway"],
            json!({"name": "Sky Harbor", "address": "roblox.com/games/7315550142", "reason": reason, "said_by": name, "text": format!("You said not to ask before updating Sky Harbor. {says}")})
        );
        assert!(meta.get("offer").is_none(), "{meta}");
    }
    for change in [json!({"why_you": "secret_or_signin"}), json!({"update": null}), json!({"update": {"name": "Sky Harbor", "address": "https://www.roblox.com/games/731555014", "yes_choice": 0, "tests": "passed"}})] {
        let meta = asks_and_taps(&env, &a, &a, question(GAME, change), 1).await;
        assert!(meta.get("asks_anyway").is_none() && meta.get("offer").is_none(), "an ordinary card: {meta}");
    }
    assert!(lines(&env, &a).await.is_empty());
    // It is still there, and it covers this bot alone: another bot is asked in its own chat
    assert!(ask(&env, &turn(&env, &a, direct(&a), false).await, question(GAME, json!({}))).await.unwrap().starts_with("The person allowed"));
    let b = env.b.clone();
    let meta = asks_and_taps(&env, &b, &b, question(GAME, json!({})), 0).await;
    assert!(meta.get("offer").is_none() && meta.get("asks_anyway").is_none(), "{meta}");
}

#[tokio::test]
async fn a_customers_turn_and_a_guarded_one_are_always_asked() {
    let env = setup().await;
    let a = env.a.clone();
    let (st, thread) = call(&env.app, "POST", &format!("/api/kwants/{a}/threads"), Some(json!({"title": "A customer"}))).await;
    assert!(st.is_success(), "{thread}");
    let customer = thread["id"].as_str().unwrap();
    let in_theirs = TurnOrigin { thread_id: Some(customer.into()), ..Default::default() };
    // Before there is a standing yes: two tapped yeses there count for nothing
    let mut asked_there = Vec::new();
    for i in 0..3 {
        let token = turn(&env, &a, if i == 2 { direct(&a) } else { in_theirs.clone() }, i == 2).await;
        env.state.db.note_outsider_thread_turn(&token, customer, "telegram_customer").await.unwrap();
        let asked = ask(&env, &token, question(GAME, json!({})));
        let (id, meta, _) = card(&env, if i == 2 { &a } else { customer }).await;
        assert!(meta.get("offer").is_none(), "{meta}");
        assert_eq!(answer(&env, &id, json!({"choice": 0, "always": true})).await.0, 409);
        assert_eq!(answer(&env, &id, json!({"choice": 0})).await.0, 200);
        asked_there.push(asked.await.unwrap());
    }
    assert!(asked_there.iter().all(|t| t.starts_with("The user answered: ")), "{asked_there:?}");
    // And with one, it isn't used there
    standing_yes(&env, &a, &a, GAME).await;
    for (origin, chat, guarded) in [(in_theirs.clone(), customer, false), (direct(&a), a.as_str(), true)] {
        let token = turn(&env, &a, origin, guarded).await;
        if !guarded {
            env.state.db.note_outsider_thread_turn(&token, customer, "telegram_customer").await.unwrap();
        }
        let asked = ask(&env, &token, question(GAME, json!({})));
        let (id, meta, _) = card(&env, chat).await;
        assert!(meta.get("offer").is_none() && meta.get("asks_anyway").is_none(), "{meta}");
        assert_eq!(answer(&env, &id, json!({"choice": 1})).await.0, 200);
        asked.await.unwrap();
        assert!(lines(&env, chat).await.is_empty());
    }
}

#[tokio::test]
async fn it_never_lets_a_held_push_go() {
    let env = setup().await;
    let a = env.a.clone();
    let bot = env.state.db.get_kwant(&a).await.unwrap().unwrap();
    two_yeses(&env, &a, &a, "https://harbor.example").await;
    standing_yes(&env, &a, &a, GAME).await;
    let push = env.state.db.insert_prepush_card(&bot.space_id, &a, "/nowhere", "feat/harbor-door", &"a".repeat(40), "blocked", None, true).await.unwrap().unwrap();
    let held = format!("{}'s push of `feat/harbor-door` is held. Update Sky Harbor for all players?", bot.name);
    let let_go = format!("{}'s push is held: kwant handed it to you. Let the push go through?", bot.name);
    // Not used, whether the question asks about the push itself or only names it
    for text in [&held, &let_go] {
        let asked = ask(&env, &turn(&env, &a, direct(&a), false).await, question(GAME, json!({"question": text})));
        let (id, meta, _) = card(&env, &a).await;
        assert_eq!(meta["asks_anyway"]["reason"], "held_push", "{text}: {meta}");
        assert_eq!(answer(&env, &id, json!({"choice": 1})).await.0, 200);
        asked.await.unwrap();
    }
    // Not offered
    let asked = ask(&env, &turn(&env, &a, direct(&a), false).await, question("https://harbor.example", json!({"question": held})));
    let (id, meta, _) = card(&env, &a).await;
    assert!(meta.get("offer").is_none(), "{meta}");
    assert_eq!(answer(&env, &id, json!({"choice": 0, "always": true})).await.0, 409);
    assert_eq!(answer(&env, &id, json!({"choice": 1})).await.0, 200);
    asked.await.unwrap();
    // A question that isn't about the push is answered, and the push stays held
    assert!(ask(&env, &turn(&env, &a, direct(&a), false).await, question(GAME, json!({}))).await.unwrap().starts_with("The person allowed"));
    assert_eq!(env.state.db.prepush_card(&push.id).await.unwrap().unwrap().status, "blocked");
}

#[tokio::test]
async fn only_the_persons_own_tap_in_kwant_counts() {
    let env = setup().await;
    let a = env.a.clone();
    for how in ["typed", "telegram", "a bot sorted it", "another choice", "skipped"] {
        let address = format!("https://{}.example", how.replace(' ', "-"));
        two_yeses(&env, &a, &a, &address).await;
        let asked = ask(&env, &turn(&env, &a, direct(&a), false).await, question(&address, json!({})));
        let (id, meta, _) = card(&env, &a).await;
        assert!(meta["offer"].is_object(), "{how}: {meta}");
        match how {
            "typed" => assert_eq!(answer(&env, &id, json!({"text": YES})).await.0, 200),
            "telegram" => assert!(kwnt::server::questions::answer_via(&env.state, &id, YES, Some("telegram")).await.is_some()),
            "a bot sorted it" => assert!(kwnt::server::questions::answer_with(&env.state, &id, YES).await.is_some()),
            "another choice" => assert_eq!(answer(&env, &id, json!({"choice": 1})).await.0, 200),
            _ => assert_eq!(call(&env.app, "POST", &format!("/api/questions/{id}/cancel"), None).await.0.as_u16(), 200),
        }
        asked.await.unwrap();
        // The count starts again after it
        let meta = asks_and_taps(&env, &a, &a, question(&address, json!({})), 0).await;
        assert!(meta.get("offer").is_none(), "{how}: {meta}");
    }

    // A bot's own token can't make one, nor any answer with the wrong choice
    two_yeses(&env, &a, &a, GAME).await;
    let token = turn(&env, &a, direct(&a), false).await;
    let asked = ask(&env, &token, question(GAME, json!({})));
    let (id, _, _) = card(&env, &a).await;
    let uri = format!("/api/questions/{id}/answer");
    let (s, v) = call_with(&env.app, "POST", &uri, Some(json!({"choice": 0, "always": true})), &[("authorization", &format!("Bearer {token}"))]).await;
    assert_eq!((s.as_u16(), &v["code"]), (403, &json!("person_only")), "{v}");
    for body in [json!({"choice": 1, "always": true}), json!({"text": YES, "always": true})] {
        let (s, v) = answer(&env, &id, body).await;
        assert_eq!((s, &v["code"]), (400, &json!("not_the_yes")), "{v}");
    }
    let (_, rows) = call(&env.app, "GET", &format!("/api/kwants/{a}/always-allowed"), None).await;
    assert_eq!(rows, json!([]), "nothing was saved");
    assert_eq!(answer(&env, &id, json!({"choice": 0})).await.0, 200);
    asked.await.unwrap();
}

/// Five in 24 hours, then a card that says why; and 30 days after the tap the normal card.
#[tokio::test]
async fn the_sixth_in_a_day_and_one_after_thirty_days_bring_a_card() {
    let env = setup().await;
    let a = env.a.clone();
    let standing = standing_yes(&env, &a, &a, GAME).await;
    let time = |v: &Value| chrono::DateTime::parse_from_rfc3339(v.as_str().unwrap()).unwrap();
    assert_eq!(time(&standing["until"]) - time(&standing["since"]), chrono::Duration::days(30), "{standing}");
    let (_, rows) = call(&env.app, "GET", &format!("/api/kwants/{a}/always-allowed"), None).await;
    assert_eq!((&rows[0]["scope"], &rows[0]["until"]), (&json!("bot"), &standing["until"]), "settings say when it ends: {rows}");
    for _ in 0..5 {
        assert!(ask(&env, &turn(&env, &a, direct(&a), false).await, question(GAME, json!({}))).await.unwrap().starts_with("The person allowed"));
    }
    let meta = asks_and_taps(&env, &a, &a, question(GAME, json!({})), 0).await;
    assert_eq!((&meta["asks_anyway"]["reason"], &meta["asks_anyway"]["said_by"]), (&json!("used_up"), &Value::Null), "{meta}");
    assert!(meta["asks_anyway"]["text"].as_str().unwrap().ends_with("This would be the 6th update today, so kwant asks."), "{meta}");
    assert_eq!(lines(&env, &a).await.len(), 5);

    let db = sqlx::SqlitePool::connect(&format!("sqlite://{}", db_file(&env).display())).await.unwrap();
    for sql in ["UPDATE always_allowed_risks SET created_at = ?", "UPDATE questions SET created_at = ? WHERE standing = 'used'"] {
        sqlx::query(sql).bind(chrono::Utc::now() - chrono::Duration::days(31)).execute(&db).await.unwrap();
    }
    let meta = asks_and_taps(&env, &a, &a, question(GAME, json!({})), 0).await;
    assert!(meta.get("asks_anyway").is_none() && meta.get("offer").is_none(), "the normal card: {meta}");
    let (_, rows) = call(&env.app, "GET", &format!("/api/kwants/{a}/always-allowed"), None).await;
    assert_eq!(rows, json!([]), "and settings don't list it any more");
    // With a second new yes the third card offers it again, and it can be given again
    asks_and_taps(&env, &a, &a, question(GAME, json!({})), 0).await;
    let asked = ask(&env, &turn(&env, &a, direct(&a), false).await, question(GAME, json!({})));
    let (id, meta, _) = card(&env, &a).await;
    assert_eq!(meta["offer"]["yeses"], 2, "{meta}");
    let (s, v) = answer(&env, &id, json!({"choice": 0, "always": true})).await;
    assert_eq!(s, 200, "{v}");
    asked.await.unwrap();
    assert!(ask(&env, &turn(&env, &a, direct(&a), false).await, question(GAME, json!({}))).await.unwrap().starts_with("The person allowed"));
}

/// framework-runs-itself: in a project whose steps never wait for the person, their yes on a bot's
/// own card finishes the step. kwant's answer isn't theirs.
#[tokio::test]
async fn kwants_own_answer_finishes_no_step_of_a_project() {
    use kwnt::db::framework_changes::{NewChange, StepState};
    let env = setup().await;
    env.state.db.set_setting(kwnt::server::keep_going::SETTING, "0").await.unwrap();
    env.state.db.set_setting("mission_board", "false").await.unwrap();
    plan_replies("yesstep", &["The door opens again.", "The harbor is next.", "Nothing new."]);
    let mut bots = Vec::new();
    for (name, title) in [("Ann", "Tech Lead"), ("Cid", "Technical Writer")] {
        let body = json!({"name": name, "title": title, "persona_prompt": "", "avatar_sprite": "s", "driver_type": "cli", "preferred_model": "claude"});
        let (s, v) = call(&env.app, "POST", "/api/kwants", Some(body)).await;
        assert!(s.is_success(), "{v}");
        bots.push(v["id"].as_str().unwrap().to_string());
    }
    let ann = bots[0].clone();
    let (s, v) = call(&env.app, "POST", "/api/teams", Some(json!({"name": "harbor", "lead_kwant_id": ann, "member_kwants": bots}))).await;
    assert!(s.is_success(), "{v}");
    let team_id = v["id"].as_str().or(v["team"]["id"].as_str()).unwrap().to_string();
    env.state.db.set_team_framework(&team_id, Some("superpowers"), Some("never")).await.unwrap();
    let chat = env.state.db.team_channel(&kwnt::db::spaces::SpaceId::default_space(), "harbor").await.unwrap().expect("the team's chat");
    standing_yes(&env, &ann, &chat, GAME).await;

    // The change is on its Build, after the person's own yeses
    let all = &kwnt::teams::methods::get("superpowers").unwrap().tracks.all;
    let at = all.iter().position(|s| s == "build").unwrap();
    let status = |i: usize| if i < at { "done" } else if i == at { "now" } else { "upcoming" };
    let new = NewChange {
        team_id,
        lead_bot_id: ann.clone(),
        context_id: chat.clone(),
        message_id: None,
        title: "fix the lighthouse door".into(),
        framework_id: "superpowers".into(),
        stop_mode: "never".into(),
        path: "all".into(),
        path_by: "person".into(),
        fallback_reason: None,
        steps: all.iter().enumerate().map(|(i, s)| StepState { id: s.clone(), status: status(i).into(), file_path: None, since: None }).collect(),
    };
    let change = env.state.db.create_framework_change(&new).await.unwrap().change_id;
    // Ann's next turn in the chat, and how the Build stands once all that follows is over
    let build_after = |said: &'static str| {
        let (env, chat, change) = (&env, &chat, &change);
        async move {
            let prompt = "@Ann go on with the build REPLYSEQ:yesstep";
            let (s, v) = call(&env.app, "POST", "/api/chat/send", Some(json!({"channel_id": chat, "sender_id": "user", "prompt": prompt}))).await;
            assert!(s.is_success(), "{v}");
            wait_reply(env, chat, said).await;
            let turns = &env.state.turns;
            wait_for("the chain to end", || async { !turns.has_job(chat) && turns.active_turns().is_empty() }).await;
            env.state.db.framework_change(change).await.unwrap().unwrap().steps[at].status.clone()
        }
    };

    let approve = json!({"question": "OK to update Sky Harbor?"});
    let told = ask(&env, &turn(&env, &ann, channel(&chat), false).await, question(GAME, approve.clone())).await.unwrap();
    assert!(told.starts_with("The person allowed updates of Sky Harbor"), "{told}");
    assert_eq!(build_after("The door opens again.").await, "now", "nobody signed the Build off");

    // The person's own yes to the same words does
    asks_and_taps(&env, &ann, &chat, question("https://harbor.example", approve), 0).await;
    assert_eq!(build_after("The harbor is next.").await, "done");
}

fn db_file(env: &Env) -> std::path::PathBuf {
    let data = env.tmp.path().join("data").join("kwnt.db");
    if data.exists() { data } else { env.tmp.path().join("kwnt.db") }
}

/// A standing yes nobody can see or take back is worse than none, so the server part never ships
/// alone: this fails until the app has the card's offer, the line in the chat and the settings row.
#[test]
fn the_app_shows_it_and_takes_it_back() {
    fn read(dir: &std::path::Path, out: &mut Vec<String>) {
        for f in std::fs::read_dir(dir).unwrap().flatten().map(|f| f.path()) {
            if f.is_dir() {
                read(&f, out);
            } else if f.extension().is_some_and(|e| e == "ts" || e == "tsx") {
                out.push(std::fs::read_to_string(&f).unwrap());
            }
        }
    }
    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("frontend/src");
    let mut app = Vec::new();
    read(&src, &mut app);
    // Words of this feature alone, or two in one file: `taken_back` by itself is in the app already
    let has = |words: &[&str]| app.iter().any(|f| words.iter().all(|w| f.contains(w)));
    let kinds = std::fs::read_to_string(src.join("alwaysAllowed.ts")).unwrap();
    let kinds = kinds.lines().find(|l| l.contains("GRANT_KINDS") && l.contains('[')).unwrap_or_default().to_string();
    let missing: Vec<&str> = [
        ("the card's extra choice, and a refused tap that leaves the card open (`always` and `standing_yes_refused`)", has(&["always", "standing_yes_refused"])),
        ("why it asks in spite of it (`asks_anyway`)", has(&["asks_anyway"])),
        ("the line in the chat with Take back (`standing_yes_used` and `taken_back`)", has(&["standing_yes_used", "taken_back"])),
        ("the row in settings (`update` in GRANT_KINDS)", kinds.contains("'update'")),
    ]
    .into_iter()
    .filter_map(|(what, there)| (!there).then_some(what))
    .collect();
    assert!(missing.is_empty(), "the app still lacks: {missing:?}");
}
