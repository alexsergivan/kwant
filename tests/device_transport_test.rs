//! mac-link S1b: bots use what a Mac shares. A fake Mac with real echo servers behind it, against a
//! real kwant server, over each way a bot reaches a tool (`common/mac_bots.rs`). The clock test, a
//! Mac that freezes in the middle of a step, is in `device_transport_silence_test.rs`.

#[path = "common/mac_bots.rs"]
mod mac_bots;

use http_body_util::BodyExt;
use kwnt::{
    broker::ApprovalDecision::{self, AllowOnce, AlwaysAllowSession, Deny},
    db::models::Kwant,
    db::spaces::{NewSpace, SpaceId},
    device_link::proto::{call_error, CallError, MacFrame, MAX_CALLS_PER_LINK, MAX_CALLS_PER_SHARE, MAX_RESULT_BYTES},
    mcp::McpClient,
    sandbox::agent_vm::broker::{test_request, Broker, BrokerConfig, Credential, Secret, TurnSpec},
    server::mcp_runtime::TurnApprovalOpts,
};
use mac_bots::{
    env,
    fake_mac::{echo_on_the_mac, in_frames, AtWork, FakeMac, PATIENCE},
    logs, Card, Cards, Env, Turn, KWNT,
};
use serde_json::{json, Value};
use std::sync::Arc;
use std::time::{Duration, Instant};

const OFFLINE: &str = "Studio Mac is offline, so echo can't be used right now. It didn't run. Ask them to open kwant on that Mac.";
const LOST: &str = "The connection to Studio Mac was lost during this step. It may or may not have finished. Check before trying again.";
const STOPPED: &str = "This step was stopped on Studio Mac. It may have done part of its work.";
const NOT_SHARED: &str = "echo is no longer shared from Studio Mac. It didn't run.";

fn say(text: &str) -> Value {
    json!({ "text": text })
}

fn sum(a: i64, b: i64) -> Value {
    json!({ "a": a, "b": b })
}

/// What a call to `client` gave: its text, or the error's words.
async fn told(client: &McpClient, tool: &str, args: Value) -> String {
    match client.call_tool(tool, args).await {
        Ok(done) => done.text,
        Err(e) => e.to_string(),
    }
}

/// Starts a call and goes on.
fn begin(client: &Arc<McpClient>, tool: &'static str, args: Value) -> tokio::task::JoinHandle<String> {
    let client = client.clone();
    tokio::spawn(async move { told(&client, tool, args).await })
}

// 1

#[tokio::test]
async fn a_shared_tool_works_over_every_way_a_bot_has() {
    let env = env().await;
    let (_mac, work, id) = env.mac_with_echo(&[]).await;
    env.follows_the_bot(&id).await;
    let bot = env.bot("Ada", "off").await;
    let turn = env.turn(&bot).await;

    assert!(turn.offered().await.contains(&"mcp__echo__add".to_string()));
    let gateway = turn.gateway().await;
    assert!(gateway.list_tools().await.unwrap().iter().any(|t| t.name == "echo__add"));
    let claude = turn.claude("echo").await;
    let names: Vec<String> = claude.list_tools().await.unwrap().into_iter().map(|t| t.name).collect();
    assert!(names.contains(&"add".to_string()), "claude adds the server's name itself: {names:?}");

    let by_kwant = turn.call("echo__echo", say("good morning")).await;
    assert_eq!((by_kwant.status, by_kwant.text.as_str()), ("ok", "good morning"));
    assert_eq!(told(&gateway, "echo__echo", say("good morning")).await, "good morning");
    assert_eq!(told(&claude, "echo", say("good morning")).await, "good morning");

    let seen = work.seen();
    assert_eq!(seen.len(), 3, "{seen:?}");
    for call in seen {
        assert_eq!((call.tool.as_str(), &call.arguments), ("echo", &say("good morning")));
        assert_eq!((call.bot.as_str(), call.avatar.as_deref(), call.timeout_secs), ("Ada", Some("avatar-01"), 60));
    }
    let noted = env.noted_calls(3).await;
    assert!(noted.iter().all(|c| c["outcome"] == "ok" && c["tool"] == "echo" && c["turn_id"] == turn.turn_id.as_str()), "{noted:?}");
}

// 2

#[tokio::test]
async fn a_shared_tool_asks_first_whatever_the_bots_approvals() {
    let env = env().await;
    let (mac, work, _) = env.mac_with_echo(&[]).await;
    for mode in ["ask", "smart", "off"] {
        let bot = env.bot(&format!("Bot {mode}"), mode).await;
        let turn = env.turn(&bot).await;
        let mut cards = env.cards_in(&format!("the round with approvals \"{mode}\""));
        let before = work.seen().len();

        // Even a tool that only reads
        let (done, card) = tokio::join!(turn.call("echo__echo", say("one")), async {
            let card = cards.next().await;
            assert_eq!(work.seen().len(), before, "{mode}: nothing runs before the answer");
            assert!(env.state.broker.resolve(&card.id, AllowOnce).await);
            card
        });
        assert_eq!(done.text, "one", "{mode}");
        assert_eq!(card.tool, "mcp__echo__echo");
        assert_eq!(card.details["device"], json!({ "id": mac.device_id, "label": "Studio Mac", "online": true }), "{mode}");

        // Allowed once is once; "Always allow" is for good
        let (done, _) = tokio::join!(turn.call("echo__echo", say("two")), cards.answer(AlwaysAllowSession));
        assert_eq!(done.text, "two", "{mode}");
        assert_eq!(turn.call("echo__echo", say("three")).await.text, "three", "{mode}");
        assert_eq!(told(&turn.gateway().await, "echo__echo", say("four")).await, "four", "{mode}");
        assert!(turn.may("echo__echo", say("five")).await, "{mode}");
        turn.end().await;
        let turn = env.turn(&bot).await;
        assert_eq!(turn.call("echo__echo", say("six")).await.text, "six", "{mode}: the next turn too");
        cards.none(mode);

        // For that tool only. Asked by claude as well, and that Allow isn't for the next call
        let ran = work.seen().len();
        let (may, _) = tokio::join!(turn.may("echo__add", sum(1, 2)), cards.answer(AllowOnce));
        assert!(may, "{mode}");
        let (done, _) = tokio::join!(turn.call("echo__add", sum(1, 2)), cards.answer(Deny));
        assert_eq!(done.status, "denied", "{mode}: {}", done.text);
        // A no stays a no for that tool in this chat, whatever the numbers: nobody is asked again
        assert_eq!(turn.call("echo__add", sum(3, 4)).await.status, "denied", "{mode}");
        assert!(!turn.may("echo__add", sum(5, 6)).await, "{mode}");
        cards.none(mode);
        assert_eq!(work.seen().len(), ran, "{mode}: nothing ran on the Mac");
    }
}

#[tokio::test]
async fn allow_once_on_a_mac_is_for_one_call_not_for_the_file() {
    let env = env().await;
    let (_mac, work, id) = env.mac_with_echo(&[]).await;
    let turn = env.turn(&env.bot("Ada", "ask").await).await;
    let (gateway, claude) = (turn.gateway().await, turn.claude("echo").await);
    let mut cards = env.cards();
    let write = |text: &str| json!({ "path": "/Users/ada/notes.md", "text": text });

    // The same file each time: other content asks, and so does the same content again
    for text in ["one", "two", "two"] {
        let (done, card) = tokio::join!(turn.call("echo__echo", write(text)), cards.answer(AllowOnce));
        assert_eq!(done.text, text);
        assert_eq!(card.details["arguments"], write(text), "the card shows what would be written");
    }
    let (done, _) = tokio::join!(told(&gateway, "echo__echo", write("three")), cards.answer(AllowOnce));
    assert_eq!(done, "three");
    let (done, _) = tokio::join!(told(&claude, "echo", write("four")), cards.answer(AllowOnce));
    assert_eq!(done, "four");

    // A server that follows the bot: one Allow covers the file for the rest of the turn, as for any other server
    env.follows_the_bot(&id).await;
    let (done, _) = tokio::join!(turn.call("echo__echo", write("five")), cards.answer(AllowOnce));
    assert_eq!(done.text, "five");
    assert_eq!(turn.call("echo__echo", write("six")).await.text, "six");
    cards.none("allowed earlier in this turn");

    // Back to asking first: what was allowed until then doesn't count
    let (status, body) = env.person("PUT", &format!("/api/device-link/shares/{id}"), Some(json!({ "approval": "ask" }))).await;
    assert_eq!(status, 200, "{body}");
    let ran = work.seen().len();
    let (done, _) = tokio::join!(turn.call("echo__echo", write("seven")), cards.answer(Deny));
    assert_eq!(done.status, "denied", "{}", done.text);
    assert_eq!(work.seen().len(), ran);
}

#[tokio::test]
async fn a_server_set_to_follow_the_bot_asks_as_the_bot_does() {
    let env = env().await;
    let (_mac, work, id) = env.mac_with_echo(&[]).await;
    env.follows_the_bot(&id).await;
    // Whether echo (it only reads) and add ask
    for (mode, reading, changing) in [("ask", true, true), ("smart", false, true), ("off", false, false)] {
        let bot = env.bot(&format!("Bot {mode}"), mode).await;
        let turn = env.turn(&bot).await;
        let mut cards = env.cards();
        for (tool, args, asks) in [("echo__echo", say("hi"), reading), ("echo__add", sum(1, 2), changing)] {
            if asks {
                tokio::join!(turn.call(tool, args), cards.answer(Deny));
            } else {
                assert_eq!(turn.call(tool, args).await.status, "ok", "{mode} {tool}");
            }
            cards.none(&format!("{mode} {tool}"));
        }
    }
    assert_eq!(work.tools_seen(), ["echo", "echo", "add"], "smart read, off did both");
}

// 3

#[tokio::test]
async fn claude_cant_reach_a_shared_tool_past_the_card() {
    let env = env().await;
    let (_mac, work, id) = env.mac_with_echo(&[]).await;
    let bot = env.bot("Ada", "off").await;
    let turn = env.turn(&bot).await;
    let claude = turn.claude("echo").await;
    let mut cards = env.cards();

    // claude's own settings let the tool through, so nobody asked kwant before the call
    let (done, _) = tokio::join!(told(&claude, "add", sum(1, 2)), async {
        let card = cards.next().await;
        assert!(work.seen().is_empty(), "nothing runs before Allow");
        assert!(env.state.broker.resolve(&card.id, AllowOnce).await);
    });
    assert_eq!(done, "3");
    let (done, _) = tokio::join!(told(&claude, "add", sum(1, 2)), cards.answer(AllowOnce));
    assert_eq!(done, "3", "asked again for the same call");
    assert_eq!(work.seen().len(), 2);

    // Asked first, as claude does: that one call goes through, once
    let (may, _) = tokio::join!(turn.may("echo__add", sum(2, 2)), cards.answer(AllowOnce));
    assert!(may);
    // Another input isn't what the person allowed, and leaves the pass where it is
    let (other, _) = tokio::join!(told(&claude, "add", sum(2, 3)), cards.answer(AllowOnce));
    assert_eq!(other, "5");
    assert_eq!(told(&claude, "add", sum(2, 2)).await, "4");
    cards.none("the call that was allowed");
    let (again, _) = tokio::join!(claude.call_tool("add", sum(2, 2)), cards.answer(Deny));
    assert!(again.unwrap().is_error, "a pass works once");

    // A no stays a no: that tool is refused without a card, asked first or not, and gives no pass
    assert!(claude.call_tool("add", sum(3, 3)).await.unwrap().is_error);
    assert!(!turn.may("echo__add", sum(3, 3)).await);
    assert!(claude.call_tool("add", sum(3, 3)).await.unwrap().is_error);
    cards.none("after a no");
    assert_eq!(work.seen().len(), 4, "nothing ran after the no");

    // The endpoint is the running turn's, for its own servers
    let list = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" });
    let path = format!("/api/mcp/device/{id}");
    let bearer = |token: &str| Some(("Authorization", format!("Bearer {token}")));
    assert_eq!(env.ask("POST", &path, bearer(&turn.token), Some(list.clone())).await.0, 200);
    assert_eq!(env.ask("POST", "/api/mcp/device/another", bearer(&turn.token), Some(list.clone())).await.0, 404);
    assert_eq!(env.ask("POST", &path, None, Some(list.clone())).await.0, 401);
    assert_eq!(env.person("POST", &path, Some(list.clone())).await.0, 401, "not even the person's");
    turn.end().await;
    assert_eq!(env.ask("POST", &path, bearer(&turn.token), Some(list)).await.0, 401, "the turn is over");
}

// The server changes while a turn is under way

/// The ways a bot reaches a tool.
const WAYS: [&str; 3] = ["kwant", "gateway", "claude"];

/// Calls "echo" on the turn's server "echo" and gives what the bot reads.
async fn echo_by(way: &str, turn: &Turn, text: &str) -> String {
    echo_on("echo", way, turn, text).await
}

/// [`echo_by`] on the turn's server `server`.
async fn echo_on(server: &str, way: &str, turn: &Turn, text: &str) -> String {
    let tool = format!("{server}__echo");
    match way {
        "kwant" => turn.call(&tool, say(text)).await.text,
        "gateway" => told(&turn.gateway().await, &tool, say(text)).await,
        _ => told(&turn.claude(server).await, "echo", say(text)).await,
    }
}

async fn rename(env: &Env, server_id: &str, name: &str) {
    let (status, body) = env.person("PUT", &format!("/api/mcp/servers/{server_id}"), Some(json!({ "name": name, "transport": "device" }))).await;
    assert_eq!(status, 200, "{body}");
}

async fn move_to(env: &Env, server_id: &str, space: &SpaceId) {
    let (status, body) = env.person("PUT", &format!("/api/device-link/shares/{server_id}"), Some(json!({ "space_id": space.as_str() }))).await;
    assert_eq!(status, 200, "{body}");
}

/// A second space, without bots.
async fn another_space(env: &Env) -> SpaceId {
    let work = NewSpace { name: "Work".into(), icon: "briefcase".into(), color: None, this_machine_enabled: true };
    SpaceId::new(env.state.db.create_space(&work).await.unwrap().id)
}

/// The Mac puts another program behind its only share, and the server has heard of it.
async fn new_program(env: &Env, mac: &FakeMac, work: &AtWork, server_id: &str, n: u64) {
    let mut share = mac.switches[0].share.clone();
    share.fingerprint = format!("another-program-{n}");
    let now = share.fingerprint.clone();
    work.send(MacFrame::Shares { rev: 100 + n, shares: vec![share], more: false });
    let start = Instant::now();
    while env.state.db.device_share(server_id).await.unwrap().expect("still shared").fingerprint != now {
        assert!(start.elapsed() < PATIENCE, "the new program is known");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// Allows the next card, once nothing has run without it.
async fn allow_first(env: &Env, cards: &mut Cards, work: &AtWork, what: &str) {
    let before = work.seen().len();
    let card = cards.next().await;
    assert_eq!(work.seen().len(), before, "{what}: nothing runs before the answer");
    assert!(env.state.broker.resolve(&card.id, AllowOnce).await, "{what}");
}

/// Answers a card as the app does, and gives the route's reply.
async fn press(env: &Env, card: &Card, decision: &ApprovalDecision, what: &str) -> Value {
    let word = match decision {
        AllowOnce => "allow_once",
        AlwaysAllowSession => "always_allow",
        Deny => "deny",
    };
    let (status, reply) = env.person("POST", &format!("/api/approvals/{}/resolve", card.id), Some(json!({ "decision": word }))).await;
    assert_eq!((status, &reply["resolved"]), (200, &json!(true)), "{what}: {reply}");
    reply
}

/// The bot's "Always allow" answers, its teams' too, as the person sees them.
async fn kept(env: &Env, bot: &Kwant) -> Value {
    let (status, body) = env.person("GET", &format!("/api/kwants/{}/always-allowed", bot.id), None).await;
    assert_eq!(status, 200, "{body}");
    body
}

#[tokio::test]
async fn a_server_renamed_during_a_turn_still_asks() {
    let env = env().await;
    let (_mac, work, id) = env.mac_with_echo(&[]).await;
    for mode in ["ask", "off", "smart"] {
        let bot = env.bot(&format!("Bot {mode}"), mode).await;
        let turn = env.turn(&bot).await;
        rename(&env, &id, "paper").await;
        for way in WAYS {
            let what = format!("approvals \"{mode}\", by {way}");
            let mut cards = env.cards_in(&what);
            let before = work.seen().len();
            let (done, _) = tokio::join!(echo_by(way, &turn, &what), allow_first(&env, &mut cards, &work, &what));
            assert_eq!(done, what);

            // "Always allow" would be kept under a name that isn't its own any more
            let (done, _) = tokio::join!(echo_by(way, &turn, "always"), cards.answer(AlwaysAllowSession));
            assert_eq!(done, "always", "{what}");
            let (done, _) = tokio::join!(echo_by(way, &turn, "again"), allow_first(&env, &mut cards, &work, &what));
            assert_eq!(done, "again", "{what}");
            cards.none(&what);
            assert_eq!(work.seen().len(), before + 3, "{what}: each ran once");
        }
        // claude's question first, as it does
        let mut cards = env.cards_in(mode);
        let (may, _) = tokio::join!(turn.may("echo__echo", say("asked")), allow_first(&env, &mut cards, &work, mode));
        assert!(may, "{mode}");
        assert_eq!(echo_by("claude", &turn, "asked").await, "asked", "{mode}");
        cards.none(mode);
        turn.end().await;

        // Nothing was saved under the old name either
        rename(&env, &id, "echo").await;
        let turn = env.turn(&bot).await;
        let (done, _) = tokio::join!(echo_by("kwant", &turn, "next"), allow_first(&env, &mut cards, &work, mode));
        assert_eq!(done, "next", "{mode}");
        turn.end().await;
    }
}

#[tokio::test]
async fn a_server_moved_to_another_space_during_a_turn_isnt_the_old_bots_any_more() {
    let env = env().await;
    let (_mac, work, id) = env.mac_with_echo(&[]).await;
    let other = another_space(&env).await;
    // Also one that didn't ask until then
    for (name, mode, follows) in [("Ada", "off", false), ("Bo", "smart", false), ("Cy", "off", true)] {
        let round = format!("approvals \"{mode}\", follows the bot: {follows}");
        if follows {
            env.follows_the_bot(&id).await;
        }
        let turn = env.turn(&env.bot(name, mode).await).await;
        move_to(&env, &id, &other).await;
        let ran = work.seen().len();
        let mut cards = env.cards_in(&round);
        for way in WAYS {
            let done = echo_by(way, &turn, "mine").await;
            assert!(done.contains(NOT_SHARED), "{round}, by {way}: {done}");
        }
        // claude asks first: it is let through without a card, and hears it from the call
        assert!(turn.may("echo__echo", say("mine")).await, "{round}");
        let done = echo_by("claude", &turn, "mine").await;
        assert!(done.contains(NOT_SHARED), "{round}: {done}");
        cards.none(&round);
        assert_eq!(work.seen().len(), ran, "{round}: nothing ran on the Mac");
        turn.end().await;
        move_to(&env, &id, &SpaceId::default_space()).await;
    }
}

#[tokio::test]
async fn an_allow_doesnt_hold_for_a_server_that_moved_while_its_card_was_open() {
    let env = env().await;
    let (_mac, work, id) = env.mac_with_echo(&[]).await;
    let other = another_space(&env).await;
    let bot = env.bot("Ada", "ask").await;
    for way in WAYS {
        for decision in [AllowOnce, AlwaysAllowSession] {
            let what = format!("{decision:?} by {way}");
            let turn = env.turn(&bot).await;
            let mut cards = env.cards_in(&what);
            let ran = work.seen().len();
            let (done, _) = tokio::join!(echo_by(way, &turn, "mine"), async {
                let card = cards.next().await;
                move_to(&env, &id, &other).await;
                let reply = press(&env, &card, &decision, &what).await;
                assert_eq!(reply["grant_saved"], Value::Null, "{what}: {reply}");
            });
            assert!(done.contains(NOT_SHARED), "{what}: {done}");
            // Looked at before it comes back, which clears its name again
            assert_eq!(kept(&env, &bot).await, json!([]), "{what}");
            cards.none(&what);
            assert_eq!(work.seen().len(), ran, "{what}: nothing ran on the Mac");
            turn.end().await;

            // Back again: that answer wasn't kept
            move_to(&env, &id, &SpaceId::default_space()).await;
            let turn = env.turn(&bot).await;
            let (done, _) = tokio::join!(echo_by(way, &turn, "back"), allow_first(&env, &mut cards, &work, &what));
            assert_eq!(done, "back", "{what}");
            turn.end().await;
        }
    }
}

#[tokio::test]
async fn moving_a_server_ends_the_steps_of_the_bots_it_leaves() {
    let env = env().await;
    let (_mac, mut work, id) = env.mac_with_echo(&["sleep"]).await;
    let other = another_space(&env).await;
    let turn = env.turn(&env.bot("Ada", "ask").await).await;
    let client = Arc::new(turn.direct("echo").await);
    let running: Vec<_> = (0..MAX_CALLS_PER_SHARE).map(|_| begin(&client, "sleep", json!({ "ms": 1 }))).collect();
    let steps = work.until("every place taken", |seen| seen.len() == MAX_CALLS_PER_SHARE).await;
    // One more waits for a place, which the move makes free
    let waits = begin(&client, "add", sum(1, 2));
    tokio::task::yield_now().await;

    let since = Instant::now();
    move_to(&env, &id, &other).await;
    for step in &steps {
        work.called_off(&step.id, since).await;
    }
    for run in running {
        assert_eq!(run.await.unwrap(), STOPPED);
    }
    assert_eq!(waits.await.unwrap(), NOT_SHARED);
    assert_eq!(work.seen().len(), steps.len(), "the one that waited never ran");
}

#[tokio::test]
async fn an_allow_is_for_the_program_its_card_was_about() {
    let env = env().await;
    let (mac, work, id) = env.mac_with_echo(&[]).await;
    let bot = env.bot("Ada", "ask").await;
    let mut programs = 0;
    for way in WAYS {
        for decision in [AllowOnce, AlwaysAllowSession] {
            let what = format!("{decision:?} by {way}");
            let turn = env.turn(&bot).await;
            let mut cards = env.cards_in(&what);
            let ran = work.seen().len();
            programs += 1;
            let (done, _) = tokio::join!(echo_by(way, &turn, "hi"), async {
                let card = cards.next().await;
                new_program(&env, &mac, &work, &id, programs).await;
                let reply = press(&env, &card, &decision, &what).await;
                assert_eq!(reply["grant_saved"], Value::Null, "{what}: {reply}");
                allow_first(&env, &mut cards, &work, &what).await;
            });
            assert_eq!(done, "hi", "{what}");
            assert_eq!(kept(&env, &bot).await, json!([]), "{what}");
            // The first answer wasn't kept
            let (done, _) = tokio::join!(echo_by(way, &turn, "hi"), allow_first(&env, &mut cards, &work, &what));
            assert_eq!(done, "hi", "{what}");
            cards.none(&what);
            assert_eq!(work.seen().len(), ran + 2, "{what}: each ran once");
            turn.end().await;
        }
    }

    // What claude was allowed isn't for a program that came after the answer
    let turn = env.turn(&bot).await;
    let mut cards = env.cards_in("claude's own question");
    let (may, _) = tokio::join!(turn.may("echo__echo", say("hi")), cards.answer(AllowOnce));
    assert!(may);
    new_program(&env, &mac, &work, &id, programs + 1).await;
    let (done, _) = tokio::join!(echo_by("claude", &turn, "hi"), allow_first(&env, &mut cards, &work, "claude"));
    assert_eq!(done, "hi");
}

#[tokio::test]
async fn always_allow_is_kept_only_for_the_name_its_card_had() {
    let env = env().await;
    let (_mac, work, id) = env.mac_with_echo(&[]).await;
    let bot = env.bot("Ada", "ask").await;
    for way in WAYS {
        let turn = env.turn(&bot).await;
        let mut cards = env.cards_in(way);
        let ran = work.seen().len();
        let (done, _) = tokio::join!(echo_by(way, &turn, "hi"), async {
            let card = cards.next().await;
            rename(&env, &id, "paper").await;
            let reply = press(&env, &card, &AlwaysAllowSession, way).await;
            assert_eq!(reply["grant_saved"], Value::Null, "{way}: {reply}");
        });
        assert_eq!(done, "hi", "{way}: that one step runs");
        assert_eq!(work.seen().len(), ran + 1, "{way}");
        assert_eq!(kept(&env, &bot).await, json!([]), "{way}: nothing for whatever is called echo next");
        turn.end().await;

        // Nor for the server under its new name
        let turn = env.turn(&bot).await;
        let (done, _) = tokio::join!(echo_on("paper", way, &turn, "next"), allow_first(&env, &mut cards, &work, way));
        assert_eq!(done, "next", "{way}");
        cards.none(way);
        turn.end().await;
        rename(&env, &id, "echo").await;
    }

    // Nothing changed while the card was open: kept, and the reply says so
    let turn = env.turn(&bot).await;
    let mut cards = env.cards_in("an unchanged server");
    let (done, _) = tokio::join!(echo_by("kwant", &turn, "hi"), async {
        let card = cards.next().await;
        let reply = press(&env, &card, &AlwaysAllowSession, "unchanged").await;
        assert_eq!(reply["grant_saved"]["target"], "mcp__echo__echo", "{reply}");
    });
    assert_eq!(done, "hi");
    assert_eq!(kept(&env, &bot).await.as_array().map(Vec::len), Some(1));
    for way in WAYS {
        assert_eq!(echo_by(way, &turn, "again").await, "again", "{way}");
    }
    cards.none("always allowed");
}

#[tokio::test]
async fn in_a_team_chat_always_allow_is_kept_for_an_unchanged_server_only() {
    let env = env().await;
    let (mac, work, id) = env.mac_with_echo(&[]).await;
    let other = another_space(&env).await;
    let (ada, bo) = (env.bot("Ada", "ask").await, env.bot("Bo", "ask").await);
    let chat = env.team("Crew", &[&ada, &bo]).await;
    let mut programs = 0;
    for way in WAYS {
        for change in ["program", "space", "name"] {
            let what = format!("another {change}, by {way}");
            let turn = env.turn_at(&ada, &chat, TurnApprovalOpts::default()).await;
            let mut cards = env.cards_in(&what);
            let (done, _) = tokio::join!(echo_by(way, &turn, "hi"), async {
                let card = cards.next().await;
                assert_eq!(card.details["grant_team"]["name"], "Crew", "{what}: {}", card.details);
                match change {
                    "program" => {
                        programs += 1;
                        new_program(&env, &mac, &work, &id, programs).await;
                    }
                    "space" => move_to(&env, &id, &other).await,
                    _ => rename(&env, &id, "paper").await,
                }
                let reply = press(&env, &card, &AlwaysAllowSession, &what).await;
                assert_eq!(reply["grant_saved"], Value::Null, "{what}: {reply}");
                if change == "program" {
                    allow_first(&env, &mut cards, &work, &what).await;
                }
            });
            if change == "space" {
                assert!(done.contains(NOT_SHARED), "{what}: {done}");
            } else {
                assert_eq!(done, "hi", "{what}");
            }
            // Looked at before the server is back, which clears its name again
            for bot in [&ada, &bo] {
                assert_eq!(kept(&env, bot).await, json!([]), "{what}: nothing for {} or the team", bot.name);
            }
            turn.end().await;

            // Each of the team is asked again
            if change == "space" {
                move_to(&env, &id, &SpaceId::default_space()).await;
            }
            let server = if change == "name" { "paper" } else { "echo" };
            for bot in [&ada, &bo] {
                let turn = env.turn_at(bot, &chat, TurnApprovalOpts::default()).await;
                let (done, _) = tokio::join!(echo_on(server, way, &turn, "next"), allow_first(&env, &mut cards, &work, &what));
                assert_eq!(done, "next", "{what}: {}", bot.name);
                turn.end().await;
            }
            cards.none(&what);
            if change == "name" {
                rename(&env, &id, "echo").await;
            }
        }
    }

    // Nothing changed while the card was open: kept for the whole team, and the reply says so
    let turn = env.turn_at(&ada, &chat, TurnApprovalOpts::default()).await;
    let mut cards = env.cards_in("an unchanged server");
    let (done, _) = tokio::join!(echo_by("kwant", &turn, "hi"), async {
        let card = cards.next().await;
        let reply = press(&env, &card, &AlwaysAllowSession, "unchanged").await;
        assert_eq!(reply["grant_saved"]["team"]["name"], "Crew", "{reply}");
    });
    assert_eq!(done, "hi");
    turn.end().await;
    for bot in [&ada, &bo] {
        let kept = kept(&env, bot).await;
        assert_eq!((kept.as_array().map(Vec::len), &kept[0]["scope"]), (Some(1), &json!("team")), "{}: {kept}", bot.name);
        let turn = env.turn_at(bot, &chat, TurnApprovalOpts::default()).await;
        for way in WAYS {
            assert_eq!(echo_by(way, &turn, "again").await, "again", "{} by {way}", bot.name);
        }
        turn.end().await;
    }
    cards.none("always allowed in the team");
}

#[tokio::test]
async fn an_answer_about_another_server_isnt_for_a_macs_that_has_its_name_now() {
    for decision in [AllowOnce, AlwaysAllowSession] {
        the_name_goes_to_a_mac_while_the_card_is_open(true, &decision).await;
    }
}

/// The same when only the waiting call hears the answer.
#[tokio::test]
async fn a_waiting_call_keeps_nothing_for_a_macs_server_that_took_the_name() {
    the_name_goes_to_a_mac_while_the_card_is_open(false, &AlwaysAllowSession).await;
}

#[tokio::test]
async fn always_allow_for_a_server_that_isnt_on_a_mac_is_kept_as_before() {
    let env = env().await;
    let bot = env.bot("Ada", "ask").await;
    env.state.db.create_mcp_server(&SpaceId::default_space(), &echo_on_the_mac(KWNT)).await.unwrap();
    let turn = env.turn(&bot).await;
    let mut cards = env.cards();
    let (done, _) = tokio::join!(echo_by("kwant", &turn, "hi"), async {
        let card = cards.next().await;
        let reply = press(&env, &card, &AlwaysAllowSession, "kwant's own").await;
        assert!(reply["grant_saved"].is_object(), "{reply}");
    });
    assert_eq!(done, "hi");
    assert_eq!(kept(&env, &bot).await.as_array().map(Vec::len), Some(1));
    for way in ["kwant", "gateway"] {
        assert_eq!(echo_by(way, &turn, "again").await, "again", "{way}");
    }
    cards.none("always allowed");
}

/// An Allow on a card about kwant's own "echo", which is removed while the card is open; then a Mac
/// shares an "echo".
async fn the_name_goes_to_a_mac_while_the_card_is_open(in_the_app: bool, decision: &ApprovalDecision) {
    // "question" is claude's own, before it calls
    for way in ["kwant", "gateway", "question"] {
        let what = format!("{decision:?} by {way}, in the app: {in_the_app}");
        let env = env().await;
        let bot = env.bot("Ada", "ask").await;
        let space = SpaceId::default_space();
        // The same echo server, but kwant's own
        let own = env.state.db.create_mcp_server(&space, &echo_on_the_mac(KWNT)).await.unwrap();
        let mut mac = FakeMac::new("Studio Mac");
        mac.share_echo(KWNT, "echo").await;

        let turn = env.turn(&bot).await;
        let mut cards = env.cards_in(&what);
        let step = || async {
            match way {
                "question" => turn.may("echo__echo", say("hi")).await.to_string(),
                _ => echo_by(way, &turn, "hi").await,
            }
        };
        let refused = |done: &str| if way == "question" { done == "false" } else { done.contains("the person's OK doesn't cover this call. It didn't run.") };
        let (done, work) = tokio::join!(step(), async {
            let card = cards.next().await;
            assert_eq!(card.details["device"], Value::Null, "{what}");
            // It is removed, and the Mac's takes its name
            env.state.db.delete_mcp_server(&own.id).await.unwrap();
            let (work, linked) = env.link(&mut mac, &[]).await;
            linked.only();
            if in_the_app {
                let reply = press(&env, &card, decision, &what).await;
                assert_eq!(reply["grant_saved"], Value::Null, "{what}: {reply}");
            } else {
                assert!(env.state.broker.resolve(&card.id, decision.clone()).await, "{what}");
            }
            work
        });
        assert!(refused(&done), "{what}: {done}");
        // This turn has only the first server: trying again doesn't ask about the Mac's
        let again = step().await;
        assert!(refused(&again), "{what}: {again}");
        cards.none(&what);
        assert_eq!(work.seen().len(), 0, "{what}: nothing ran on the Mac");
        assert_eq!(kept(&env, &bot).await, json!([]), "{what}");
        turn.end().await;

        let turn = env.turn(&bot).await;
        let (done, _) = tokio::join!(echo_by("kwant", &turn, "next"), allow_first(&env, &mut cards, &work, &what));
        assert_eq!(done, "next", "{what}");
        cards.none(&what);
        turn.end().await;
    }
}

#[tokio::test]
async fn an_allow_isnt_for_a_program_the_mac_comes_back_with() {
    let env = env().await;
    let (mut mac, mut work, _) = env.mac_with_echo(&[]).await;
    let bot = env.bot("Ada", "ask").await;
    for way in WAYS {
        let turn = env.turn(&bot).await;
        let mut cards = env.cards_in(way);
        let (done, back) = tokio::join!(echo_by(way, &turn, "hi"), async {
            let card = cards.next().await;
            work.cut();
            env.until_linked(0).await;
            assert!(env.state.broker.resolve(&card.id, AlwaysAllowSession).await, "{way}");
            // Only the waiting call can keep it, after its own look at the server: from here on it
            // waits for the Mac
            let start = Instant::now();
            while kept(&env, &bot).await == json!([]) {
                assert!(start.elapsed() < PATIENCE, "{way}: the answer is taken");
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            mac.switches[0].share.fingerprint = format!("after-{way}");
            env.link(&mut mac, &[]).await.0
        });
        work = back;
        assert!(done.contains("It didn't run. Try again in a moment."), "{way}: {done}");
        assert_eq!(work.seen().len(), 0, "{way}: nothing ran");
        assert_eq!(kept(&env, &bot).await, json!([]), "{way}");

        // Trying again asks
        let (done, _) = tokio::join!(echo_by(way, &turn, "again"), allow_first(&env, &mut cards, &work, way));
        assert_eq!(done, "again", "{way}");
        cards.none(way);
        turn.end().await;
    }
}

// 4

#[tokio::test]
async fn an_offline_mac_is_said_at_once_and_nobody_is_asked() {
    let env = env().await;
    let (_mac, _work, _) = env.mac_with_echo(&[]).await;
    // kwant was restarted and the Mac hasn't come back
    let env = env.restarted().await;
    let bot = env.bot("Ada", "ask").await;
    let turn = env.turn(&bot).await;
    let mut cards = env.cards();
    assert!(turn.offers("echo").await, "still there: the bot hears why it can't be used");
    let (gateway, claude) = (turn.gateway().await, turn.claude("echo").await);

    let start = Instant::now();
    let done = turn.call("echo__echo", say("hi")).await;
    let took = start.elapsed();
    assert_eq!((done.status, done.text.as_str()), ("error", OFFLINE));
    assert!(took < Duration::from_secs(1), "{took:?}");
    let by_gateway = told(&gateway, "echo__echo", say("hi")).await;
    assert!(by_gateway.contains(OFFLINE), "{by_gateway}");
    assert_eq!(told(&claude, "echo", say("hi")).await, OFFLINE);
    // claude asks first: it is let through without a card, and hears it from the call
    assert!(turn.may("echo__echo", say("hi")).await);
    assert_eq!(told(&claude, "echo", say("hi")).await, OFFLINE);
    cards.none("the Mac is offline");
}

#[tokio::test]
async fn a_mac_that_just_left_gets_a_moment_to_come_back() {
    let env = env().await;
    let (mut mac, work, id) = env.mac_with_echo(&[]).await;
    let (ada, bo) = (env.bot("Ada", "ask").await, env.bot("Bo", "ask").await);
    let turn = env.turn(&ada).await;
    let mut cards = env.cards();

    work.cut();
    env.until_linked(0).await;
    let start = Instant::now();
    let done = turn.call("echo__echo", say("hi")).await;
    let took = start.elapsed();
    assert_eq!(done.text, OFFLINE);
    assert!(took < Duration::from_secs(6), "{took:?}");
    cards.none("the Mac left");

    // Back within the moment: the call goes through
    let (done, work) = tokio::join!(
        async { tokio::join!(turn.call("echo__echo", say("hello again")), cards.answer(AllowOnce)).0 },
        async { env.link(&mut mac, &[]).await.0 }
    );
    assert_eq!(done.text, "hello again");
    assert_eq!(work.tools_seen(), ["echo"]);

    // It leaves while a card waits: a late Allow runs nothing, then or later
    let (done, _) = tokio::join!(turn.call("echo__add", sum(1, 2)), async {
        let card = cards.next().await;
        work.cut();
        env.until_linked(0).await;
        assert!(env.state.broker.resolve(&card.id, AllowOnce).await);
    });
    assert_eq!(done.text, OFFLINE);
    let (work, _) = env.link(&mut mac, &[]).await;
    env.follows_the_bot(&id).await;
    env.state.db.set_kwant_approvals(&bo.id, "off").await.unwrap();
    assert_eq!(env.turn(&bo).await.call("echo__echo", say("later")).await.text, "later");
    assert_eq!(work.tools_seen(), ["echo"], "the call from before isn't sent");
}

// 5

#[tokio::test]
async fn a_link_cut_during_a_step_says_so_and_never_runs_it_again() {
    let env = env().await;
    let (mut mac, mut work, id) = env.mac_with_echo(&[]).await;
    env.follows_the_bot(&id).await;
    let turn = env.turn(&env.bot("Ada", "off").await).await;

    let (done, _) = tokio::join!(turn.call("echo__sleep", json!({ "ms": 60_000 })), async {
        work.step("sleep").await;
        work.cut();
    });
    assert_eq!((done.status, done.text.as_str()), ("error", LOST));

    env.until_linked(0).await;
    let (back, _) = env.link(&mut mac, &[]).await;
    assert_eq!(turn.call("echo__echo", say("hi")).await.text, "hi");
    assert_eq!((work.tools_seen(), back.tools_seen()), (vec!["sleep".to_string()], vec!["echo".to_string()]));
    let noted: Vec<Value> = env.noted_calls(2).await.iter().map(|c| c["outcome"].clone()).collect();
    assert_eq!(noted, ["lost", "ok"]);
}

// 6

#[tokio::test]
async fn stopping_one_bot_leaves_the_other_ones_step_alone() {
    let env = env().await;
    let (_mac, mut work, id) = env.mac_with_echo(&["sleep"]).await;
    env.follows_the_bot(&id).await;
    let (ada, bo) = (env.turn(&env.bot("Ada", "off").await).await, env.turn(&env.bot("Bo", "off").await).await);
    let (of_ada, of_bo) = (Arc::new(ada.gateway().await), Arc::new(bo.gateway().await));
    let ms = json!({ "ms": 1 });
    let (ada_waits, bo_waits) = (begin(&of_ada, "echo__sleep", ms.clone()), begin(&of_bo, "echo__sleep", ms));
    let seen = work.until("both steps", |seen| seen.len() == 2).await;
    let step_of = |name: &str| seen.iter().find(|c| c.bot == name).unwrap().id.clone();

    let since = Instant::now();
    ada.end().await;
    work.called_off(&step_of("Ada"), since).await;
    ada_waits.await.unwrap();

    work.answer(&step_of("Bo"), "rested");
    assert_eq!(bo_waits.await.unwrap(), "rested");
    assert!(work.seen().iter().all(|c| c.bot == "Ada" || c.cancelled.is_none()), "{:?}", work.seen());
}

// 7

/// Starts one held step and gives its id.
async fn held_step(work: &mut AtWork, before: usize) -> String {
    let seen = work.until("the step", |seen| seen.len() > before).await;
    seen.last().unwrap().id.clone()
}

#[tokio::test]
async fn a_step_nobody_waits_for_any_more_is_called_off_on_the_mac() {
    let env = env().await;
    let (mac, mut work, id) = env.mac_with_echo(&["sleep"]).await;
    env.follows_the_bot(&id).await;
    let bot = env.bot("Ada", "off").await;
    let ms = json!({ "ms": 1 });

    // The turn ends, for an engine at the gateway and for claude
    for (n, way) in ["gateway", "claude"].into_iter().enumerate() {
        let turn = env.turn(&bot).await;
        let (client, tool) = match way {
            "gateway" => (turn.gateway().await, "echo__sleep"),
            _ => (turn.claude("echo").await, "sleep"),
        };
        let waits = begin(&Arc::new(client), tool, ms.clone());
        let step = held_step(&mut work, n).await;
        let since = Instant::now();
        turn.end().await;
        work.called_off(&step, since).await;
        waits.await.unwrap();
    }

    // Stop drops kwant's own loop where it stands
    let turn = env.turn(&bot).await;
    let waits = tokio::spawn({
        let (turn, ms) = (turn.clone(), ms.clone());
        async move { turn.call("echo__sleep", ms).await }
    });
    let step = held_step(&mut work, 2).await;
    let since = Instant::now();
    waits.abort();
    work.called_off(&step, since).await;

    // Switched off on the Mac, then removed on the server
    let client = Arc::new(turn.direct("echo").await);
    let waits = begin(&client, "sleep", ms.clone());
    let step = held_step(&mut work, 3).await;
    let share = mac.switches[0].share.clone();
    let since = Instant::now();
    work.send(MacFrame::Shares { rev: 100, shares: vec![], more: false });
    work.called_off(&step, since).await;
    assert_eq!(waits.await.unwrap(), STOPPED);
    work.send(MacFrame::Shares { rev: 101, shares: vec![share], more: false });
    let start = Instant::now();
    while !env.state.device_links.online(&id).await.unwrap() {
        assert!(start.elapsed() < mac_bots::fake_mac::PATIENCE, "shared again");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }

    let waits = begin(&client, "sleep", ms);
    let step = held_step(&mut work, 4).await;
    let since = Instant::now();
    let (status, body) = env.person("DELETE", &format!("/api/mcp/servers/{id}"), None).await;
    assert!(status < 300, "{status}: {body}");
    work.called_off(&step, since).await;
    assert_eq!(waits.await.unwrap(), STOPPED);
    let noted: Vec<Value> = env.noted_calls(5).await.iter().map(|c| c["outcome"].clone()).collect();
    assert_eq!(noted, vec!["stopped"; 5]);
}

// 8

/// A tool result that is `bytes` long, or a little longer.
fn picture(bytes: usize) -> Value {
    json!({ "content": [{ "type": "image", "mimeType": "image/png", "data": "iVBORw0K".repeat(bytes / 8) }] })
}

#[tokio::test]
async fn a_big_result_comes_in_parts_and_holds_up_nobody() {
    let env = env().await;
    let (_mac, mut work, id) = env.mac_with_echo(&["peek", "sleep"]).await;
    env.follows_the_bot(&id).await;
    let turn = env.turn(&env.bot("Ada", "off").await).await;
    let echo = Arc::new(turn.direct("echo").await);

    let big = picture(25 * 1024 * 1024);
    let client = echo.clone();
    let waits = tokio::spawn(async move { client.call_tool("peek", json!({})).await });
    let step = work.step("peek").await.id;
    let mut parts = in_frames(&step, &big);
    let rest = parts.split_off(parts.len() / 2);
    parts.into_iter().for_each(|part| work.send(part));
    // Half of it is under way
    assert_eq!(told(&echo, "echo", say("small")).await, "small");
    assert!(!waits.is_finished());
    rest.into_iter().for_each(|part| work.send(part));
    let got = waits.await.unwrap().unwrap();
    assert!(got.raw == big, "the same picture comes out");

    // Too big: that call fails, and only that one
    let sleeps = begin(&echo, "sleep", json!({ "ms": 1 }));
    let asleep = work.step("sleep").await.id;
    let too_big = begin(&echo, "peek", json!({}));
    let seen = work.until("the second picture", |seen| seen.iter().filter(|c| c.tool == "peek").count() == 2).await;
    let step = &seen.last().unwrap().id;
    in_frames(step, &picture(MAX_RESULT_BYTES + 1024 * 1024)).into_iter().for_each(|part| work.send(part));
    assert_eq!(too_big.await.unwrap(), "echo on Studio Mac finished this step, but its result is too large to send. Ask for less at once.");
    assert_eq!(told(&echo, "echo", say("still here")).await, "still here");
    work.answer(&asleep, "rested");
    assert_eq!(sleeps.await.unwrap(), "rested");

    // The Mac's own way there and back, in letters of more than one byte
    let text = "naïve €5 ".repeat(30_000);
    assert!(told(&echo, "echo", say(&text)).await == text, "a long text comes back whole");
}

// 9

#[tokio::test]
async fn too_many_steps_at_once_wait_a_little_and_never_run_late() {
    let env = env().await;
    let mut mac = FakeMac::new("Studio Mac");
    for name in ["one", "two", "three"] {
        mac.share_echo(KWNT, name).await;
    }
    let (mut work, linked) = env.link(&mut mac, &["sleep"]).await;
    assert!(linked.shares.iter().all(|s| s.refused.is_none()), "{linked:?}");
    let turn = env.turn(&env.bot("Ada", "off").await).await;
    let (one, two, three) = (Arc::new(turn.direct("one").await), Arc::new(turn.direct("two").await), Arc::new(turn.direct("three").await));
    let mut waits = Vec::new();
    for client in [&one, &two] {
        waits.extend((0..MAX_CALLS_PER_SHARE).map(|_| begin(client, "sleep", json!({ "ms": 1 }))));
    }
    let seen = work.until("a full Mac", |seen| seen.len() == MAX_CALLS_PER_LINK).await;

    // No place for ten seconds: it says so
    let start = Instant::now();
    assert_eq!(told(&three, "add", sum(1, 2)).await, "Studio Mac is busy with other steps. It didn't run. Try again in a moment.");
    let took = start.elapsed();
    assert!((Duration::from_secs(9)..Duration::from_secs(15)).contains(&took), "{took:?}");

    // A place in time: it runs
    let ninth = begin(&three, "echo", say("my turn"));
    tokio::task::yield_now().await;
    work.answer(&seen[0].id, "rested");
    assert_eq!(ninth.await.unwrap(), "my turn");

    // The one that gave up never runs
    seen[1..].iter().for_each(|c| work.answer(&c.id, "rested"));
    for wait in waits {
        assert_eq!(wait.await.unwrap(), "rested");
    }
    assert_eq!(told(&three, "echo", say("done")).await, "done");
    assert!(!work.tools_seen().contains(&"add".to_string()), "{:?}", work.tools_seen());
}

// 10

#[tokio::test]
async fn a_program_that_dies_is_a_plain_error_and_the_next_step_works() {
    let env = env().await;
    let (_mac, _work, id) = env.mac_with_echo(&[]).await;
    env.follows_the_bot(&id).await;
    let turn = env.turn(&env.bot("Ada", "off").await).await;
    let done = turn.call("echo__crash", json!({})).await;
    assert_eq!((done.status, done.text.as_str()), ("error", "echo on Studio Mac couldn't finish this step: The program ended."));
    assert_eq!(turn.call("echo__echo", say("back")).await.text, "back");
}

// 11

#[tokio::test]
async fn customers_dry_runs_and_bots_without_it_dont_get_it() {
    let env = env().await;
    let (mut mac, work, id) = env.mac_with_echo(&[]).await;
    env.follows_the_bot(&id).await;
    let bot = env.bot("Ada", "off").await;
    let mut cards = env.cards();

    let customer = env.turn_with(&bot, TurnApprovalOpts { every_call: true, ..Default::default() }).await;
    assert!(!customer.offers("echo").await);
    assert!(customer.ctx.devices.is_none());
    customer.end().await;

    let rehearsal = TurnApprovalOpts { rehearse: Some(Default::default()), ..Default::default() };
    let log = rehearsal.rehearse.clone().unwrap();
    let dry = env.turn_with(&bot, rehearsal).await;
    assert_ne!(dry.call("echo__add", sum(1, 2)).await.status, "ok");
    assert!(told(&dry.claude("echo").await, "add", sum(1, 2)).await != "3");
    assert_eq!(log.lock().unwrap().len(), 2, "both noted as what it would have done");
    dry.end().await;

    let without = env.bot("Bo", "off").await;
    env.state.db.set_kwant_mcp_servers(&without.id, &[]).await.unwrap();
    let turn = env.turn(&without).await;
    assert!(!turn.offers("echo").await);
    let path = format!("/api/mcp/device/{id}");
    let list = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" });
    let asked = env.ask("POST", &path, Some(("Authorization", format!("Bearer {}", turn.token))), Some(list)).await;
    assert_eq!(asked.0, 404, "nor by asking for it: {}", asked.1);
    turn.end().await;

    assert!(work.seen().is_empty(), "{:?}", work.seen());
    cards.none("nobody could use it");

    // Switched off on the Mac: no bot is offered it
    let turn = env.turn(&bot).await;
    assert!(turn.offers("echo").await);
    work.cut();
    env.until_linked(0).await;
    let share = mac.switches[0].share.share_id.clone();
    mac.switch(&share).on = false;
    let _off = env.link(&mut mac, &[]).await;
    assert!(!env.turn(&bot).await.offers("echo").await);
}

#[tokio::test]
async fn a_bot_in_a_vm_reaches_it_through_the_broker() {
    let env = env().await;
    let (_mac, work, id) = env.mac_with_echo(&[]).await;
    env.follows_the_bot(&id).await;
    let turn = env.turn(&env.bot("Ada", "off").await).await;
    let broker = Broker::new(BrokerConfig::new(env.tmp.path().join("broker.log")));
    let spec = TurnSpec { bot: "ada".into(), credential: Credential::ApiKey(Secret::new("k")), kwnt_origin: Some(env.base.clone()), cap: 1 };
    let lease = broker.register(spec);
    let path = format!("/api/mcp/device/{id}");
    assert!(lease.allow_kwnt_path(&path));

    let call = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": { "name": "echo", "arguments": say("from the VM") } });
    let bearer = format!("Bearer {}", turn.token);
    let headers = [("authorization", bearer.as_str()), ("content-type", "application/json"), ("accept", "application/json, text/event-stream")];
    let answer = broker.handle("ada", test_request("POST".parse().unwrap(), &format!("/t/{}/kwnt{path}", lease.key()), &headers, &call.to_string())).await;
    assert_eq!(answer.status().as_u16(), 200);
    let body = answer.into_body().collect().await.unwrap().to_bytes();
    let body: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(body["result"]["content"][0]["text"], "from the VM", "{body}");
    assert_eq!(work.tools_seen(), ["echo"]);
}

// 12

#[tokio::test]
async fn the_log_names_a_step_and_never_what_was_in_it() {
    let env = env().await;
    let mut mac = FakeMac::new("Studio Mac");
    let share = mac.share_echo(KWNT, "echo").await;
    let told_about = &mut mac.switch(&share).share;
    told_about.fingerprint = "mark-fingerprint".into();
    told_about.server_info = json!({ "name": "mark-info" });
    told_about.tools[0]["description"] = json!("mark-description");
    // One the server refuses, and one that failed on the Mac
    let refused = mac.share_small("Too_many");
    mac.switch(&refused).share.tools = (0..300).map(|n| json!({ "name": format!("mark-tool-{n}") })).collect();
    let failed = mac.share_small("Failed");
    let failed = &mut mac.switch(&failed).share;
    (failed.state, failed.problem) = (kwnt::device_link::proto::ShareState::Failed, Some("mark-problem".into()));
    let (mut work, linked) = env.link(&mut mac, &["peek", "env"]).await;
    let id = linked.shares.iter().find(|s| s.share_id == share).and_then(|s| s.server_id.clone()).expect("echo is taken");
    env.follows_the_bot(&id).await;
    let turn = env.turn(&env.bot("Ada", "off").await).await;

    // One of each: works, fails with the Mac's words, asks and is refused, is cut
    assert_eq!(turn.call("echo__echo", say("mark-argument")).await.text, "mark-argument");
    let (done, _) = tokio::join!(turn.call("echo__peek", json!({})), async {
        let step = work.step("peek").await.id;
        work.answer(&step, "mark-result");
    });
    assert_eq!(done.text, "mark-result");
    let (done, _) = tokio::join!(turn.call("echo__env", json!({ "name": "mark-argument" })), async {
        let step = work.step("env").await.id;
        let error = Some(CallError { code: call_error::FAILED.into(), message: "mark-error".into() });
        work.send(MacFrame::Result { id: step, result: None, error });
    });
    assert!(done.text.ends_with("mark-error"), "{}", done.text);
    let asks = env.turn(&env.bot("Bo", "ask").await).await;
    let mut cards = env.cards();
    tokio::join!(asks.call("echo__echo", say("mark-argument")), cards.answer(Deny));
    let (done, _) = tokio::join!(turn.call("echo__sleep", json!({ "ms": 60_000, "note": "mark-argument" })), async {
        work.step("sleep").await;
        work.cut();
    });
    assert_eq!(done.text, LOST);

    let noted = env.noted_calls(4).await;
    assert!(!json!(noted).to_string().contains("mark-"), "{noted:?}");
    let log = String::from_utf8_lossy(&logs().lock().unwrap()).into_owned();
    for call in &noted {
        assert!(log.contains(call["id"].as_str().unwrap()), "the log has the call {call}");
    }
    for line in log.lines() {
        assert!(!line.contains("mark-") && !line.contains(&env.cookie), "the log says too much: {line}");
    }
}
