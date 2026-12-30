//! An "Always allow" on a connected app's tool that runs other actions
//! (`COMPOSIO_MULTI_EXECUTE_TOOL`) covers the one action on its card: for the bot, its team or one
//! chat, live or answered late. A call runs without a card only when every action in it is covered.
//! A tool that runs any code offers none. An answer from before, for the whole tool, goes on
//! covering only what surely just reads. No account anywhere: the calls stop at the approver.

use crate::common;

use common::*;
use kwnt::broker::PermissionBroker;
use kwnt::db::{models::NewApproval, spaces::SpaceId, Database};
use kwnt::drivers::events::RuntimeEvent;
use kwnt::mcp::{risk_key::RiskKey, ApprovalOutcome, ToolApprovalRequest, ToolApprover};
use kwnt::server::mcp_runtime::BrokerApprover;
use serde_json::{json, Value};
use std::time::Duration;

const MULTI: &str = "mcp__composio__COMPOSIO_MULTI_EXECUTE_TOOL";
const READ: &str = "GMAIL_FETCH_EMAILS";
const SEND: &str = "GMAIL_SEND_EMAIL";

fn call_of(bot: &str, tool: &str, arguments: Value) -> ToolApprovalRequest {
    ToolApprovalRequest {
        kwant_id: bot.into(),
        kwant_name: "Orders".into(),
        turn_id: "t-app-action".into(),
        tool_name: format!("mcp__composio__{tool}"),
        server: "composio".into(),
        tool: tool.into(),
        arguments,
        builtin: None,
        smart: None,
        payment: None,
        click: None,
    }
}

/// One call that runs these app actions.
fn runs(bot: &str, slugs: &[&str]) -> ToolApprovalRequest {
    let tools: Vec<Value> = slugs.iter().map(|s| json!({"tool_slug": s, "arguments": {}})).collect();
    call_of(bot, "COMPOSIO_MULTI_EXECUTE_TOOL", json!({"tools": tools}))
}

fn approver(env: &Env, broker: &PermissionBroker, conversation: &str, chat: Value) -> BrokerApprover {
    BrokerApprover {
        db: env.state.db.clone(),
        data_dir: env.state.config.data_dir.clone(),
        broker: broker.clone(),
        events: env.state.event_sender.clone(),
        timeout: Duration::from_millis(200),
        conversation: conversation.to_string(),
        chat: Some(chat),
        always_ask: false,
        strict_ask: false,
        started_by: None,
        steps: Default::default(),
    }
}

/// A call in the bot's direct chat, or (any other `conversation`) in another of its chats.
fn at(env: &Env, bot: &str, conversation: &str) -> BrokerApprover {
    approver(env, &env.state.broker, conversation, json!({"direct_kwant_id": bot}))
}

/// A call of a routine: a turn kwant started on its own.
fn routine(env: &Env, bot: &str) -> BrokerApprover {
    BrokerApprover { always_ask: true, ..at(env, bot, "routine-chat") }
}

/// Whether the call gets a card (nobody answers it).
async fn asks(a: BrokerApprover, req: ToolApprovalRequest) -> bool {
    match a.decide(req).await {
        ApprovalOutcome::Allowed => false,
        ApprovalOutcome::Unanswered => true,
        other => panic!("unexpected outcome {other:?}"),
    }
}

/// Makes the call, answers its card through the person's route and returns the card's details and
/// the route's reply.
async fn answer(env: &Env, a: BrokerApprover, req: ToolApprovalRequest, decision: &str) -> (Value, Value) {
    let mut events = env.state.event_sender.subscribe();
    let a = BrokerApprover { timeout: Duration::from_secs(10), ..a };
    let pending = tokio::spawn(async move { a.decide(req).await });
    let (id, details) = loop {
        if let RuntimeEvent::ApprovalRequired { id, details, .. } = events.recv().await.unwrap() {
            break (id, details);
        }
    };
    let (s, v) = call(&env.app, "POST", &format!("/api/approvals/{id}/resolve"), Some(json!({"decision": decision}))).await;
    assert_eq!(s.as_u16(), 200, "{v}");
    assert_eq!(pending.await.unwrap(), ApprovalOutcome::Allowed);
    (details, v)
}

async fn always(env: &Env, a: BrokerApprover, req: ToolApprovalRequest) -> (Value, Value) {
    answer(env, a, req, "always_allow").await
}

async fn ready() -> Env {
    let env = setup().await;
    for bot in [&env.a, &env.b] {
        env.state.db.set_kwant_approvals(bot, "ask").await.unwrap();
    }
    env
}

async fn list(env: &Env, bot: &str) -> Vec<Value> {
    let (s, v) = call(&env.app, "GET", &format!("/api/kwants/{bot}/always-allowed"), None).await;
    assert_eq!(s.as_u16(), 200, "{v}");
    v.as_array().unwrap().clone()
}

fn whole_tool() -> RiskKey {
    RiskKey { kind: "app_tool", target: MULTI.into() }
}

#[tokio::test]
async fn a_read_always_allowed_is_not_a_send() {
    let env = ready().await;
    let a = env.a.clone();
    let (card, reply) = always(&env, at(&env, &a, &a), runs(&a, &[READ])).await;
    let grant = json!({"kind": "app_tool", "target": format!("{MULTI}#{READ}"), "label": "using Gmail: fetch emails"});
    assert_eq!(card["grant"], grant, "{card}");
    assert_eq!(card["app_actions"], json!(["Gmail: fetch emails"]), "{card}");
    assert!(card.get("asks_every_time").is_none(), "{card}");
    assert_eq!(reply["grant_saved"], grant, "{reply}");

    // The read goes on, in every chat and routine, and after a restart
    assert!(!asks(at(&env, &a, "another-chat"), runs(&a, &[READ])).await);
    assert!(!asks(routine(&env, &a), runs(&a, &[READ, READ])).await);
    let fresh = PermissionBroker::new();
    fresh.attach_store(env.state.db.clone());
    assert!(!asks(approver(&env, &fresh, "another-chat", json!({"direct_kwant_id": a})), runs(&a, &[READ])).await);
    // Nothing else does: a send, another read, the read together with a send, one hidden beside it
    for slugs in [&[SEND][..], &["OUTLOOK_LIST_MESSAGES"], &[READ, SEND], &[SEND, READ]] {
        assert!(asks(at(&env, &a, &a), runs(&a, slugs)).await, "{slugs:?}");
        assert!(asks(at(&env, &a, "another-chat"), runs(&a, slugs)).await, "{slugs:?}");
        assert!(asks(routine(&env, &a), runs(&a, slugs)).await, "{slugs:?} in a routine");
    }
    let hidden = json!({"tools": [{"tool_slug": READ, "slug": SEND, "arguments": {}}]});
    assert!(asks(at(&env, &a, &a), call_of(&a, "COMPOSIO_MULTI_EXECUTE_TOOL", hidden)).await);

    // Settings name the action, and taking it back asks at once
    let rows = list(&env, &a).await;
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert_eq!(rows[0]["label"], "using Gmail: fetch emails");
    let (s, v) = call(&env.app, "DELETE", &format!("/api/kwants/{a}/always-allowed"), Some(json!({"id": rows[0]["id"]}))).await;
    assert_eq!((s.as_u16(), &v["revoked"]), (200, &json!(1)), "{v}");
    assert!(asks(at(&env, &a, &a), runs(&a, &[READ])).await);
}

#[tokio::test]
async fn a_read_always_allowed_in_a_teams_chat_is_not_a_send_for_the_team() {
    let env = ready().await;
    let (a, b) = (env.a.clone(), env.b.clone());
    let (s, v) = call(&env.app, "POST", "/api/teams", Some(json!({"name": "shop", "lead_kwant_id": a, "member_kwants": [a, b]}))).await;
    assert!(s.is_success(), "{v}");
    let chat = env.state.db.team_channel(&SpaceId::default_space(), "shop").await.unwrap().expect("the team's chat");
    let (card, reply) = always(&env, approver(&env, &env.state.broker, &chat, json!({"channel_id": chat})), runs(&a, &[READ])).await;
    assert_eq!(card["grant_team"]["name"], "shop", "{card}");
    assert_eq!(reply["grant_saved"]["team"]["name"], "shop", "{reply}");

    assert!(!asks(at(&env, &b, &b), runs(&b, &[READ])).await, "the other bot reads");
    assert!(!asks(routine(&env, &b), runs(&b, &[READ])).await);
    for bot in [&a, &b] {
        assert!(asks(at(&env, bot, bot), runs(bot, &[SEND])).await);
        assert!(asks(routine(&env, bot), runs(bot, &[READ, SEND])).await);
    }
    let rows = list(&env, &b).await;
    assert_eq!((rows.len(), &rows[0]["scope"], &rows[0]["label"]), (1, &json!("team"), &json!("using Gmail: fetch emails")), "{rows:?}");
}

/// A card with no bot-wide key (a strict turn's) keeps its answer for one chat: for the action too.
#[tokio::test]
async fn a_read_always_allowed_in_one_chat_is_not_a_send_there() {
    let env = ready().await;
    let a = env.a.clone();
    let strict = BrokerApprover { always_ask: true, strict_ask: true, ..at(&env, &a, &a) };
    let (card, _) = always(&env, strict, runs(&a, &[READ])).await;
    assert!(card.get("grant").is_none(), "{card}");
    assert!(!asks(at(&env, &a, &a), runs(&a, &[READ])).await, "the read, in that chat");
    assert!(asks(at(&env, &a, "another-chat"), runs(&a, &[READ])).await, "not in another");
    assert!(asks(at(&env, &a, &a), runs(&a, &[SEND])).await);
    assert!(asks(at(&env, &a, &a), runs(&a, &[READ, SEND])).await);
    let rows = list(&env, &a).await;
    assert_eq!((rows.len(), &rows[0]["scope"], &rows[0]["label"]), (1, &json!("conversation"), &json!("using Gmail: fetch emails")), "{rows:?}");
}

#[tokio::test]
async fn a_card_with_several_actions_keeps_no_answer() {
    let env = ready().await;
    let a = env.a.clone();
    let (card, reply) = always(&env, at(&env, &a, &a), runs(&a, &[READ, SEND])).await;
    assert_eq!(card["asks_every_time"], "several_actions", "{card}");
    assert_eq!(card["app_actions"], json!(["Gmail: fetch emails", "Gmail: send email"]), "{card}");
    assert!(card.get("grant").is_none() && reply.get("grant_saved").is_none(), "{card} {reply}");
    assert!(list(&env, &a).await.is_empty());
    assert!(asks(at(&env, &a, &a), runs(&a, &[READ, SEND])).await, "it allowed that one call");
    // Each answered on its own: then together they run too
    always(&env, at(&env, &a, &a), runs(&a, &[READ])).await;
    always(&env, at(&env, &a, &a), runs(&a, &[SEND])).await;
    assert!(!asks(at(&env, &a, &a), runs(&a, &[READ, SEND])).await);
}

#[tokio::test]
async fn a_tool_that_runs_any_code_asks_every_time() {
    let env = ready().await;
    let a = env.a.clone();
    let b = &env.state.broker;
    for (tool, key) in [("COMPOSIO_REMOTE_WORKBENCH", "code_to_execute"), ("COMPOSIO_REMOTE_BASH_TOOL", "command")] {
        let code = |c: &str| call_of(&a, tool, json!({key: c}));
        let (card, reply) = always(&env, at(&env, &a, &a), code("ls")).await;
        assert_eq!(card["asks_every_time"], "any_code", "{card}");
        assert!(card.get("grant").is_none() && reply.get("grant_saved").is_none(), "{card} {reply}");
        assert!(asks(at(&env, &a, &a), code("ls")).await, "{tool}: the same code later");
        // Answers from before cover nothing now, and aren't listed as if they did
        let name = format!("mcp__composio__{tool}");
        b.allow_for_session(&a, &a, &name).await;
        b.allow_bot_wide(&a, &RiskKey { kind: "app_tool", target: name.clone() }, &name).await;
        assert!(asks(at(&env, &a, &a), code("ls -l")).await, "{tool}");
        assert!(asks(routine(&env, &a), code("ls -a")).await, "{tool}");
    }
    assert!(list(&env, &a).await.is_empty());
}

#[tokio::test]
async fn an_answer_from_before_goes_on_only_for_reads() {
    let env = ready().await;
    let (a, b) = (env.a.clone(), env.b.clone());
    // As the last version stored them: for the bot, for a team, for one chat
    let (s, v) = call(&env.app, "POST", "/api/teams", Some(json!({"name": "shop", "lead_kwant_id": b, "member_kwants": [b]}))).await;
    assert!(s.is_success(), "{v}");
    let team = v["id"].as_str().or(v["team"]["id"].as_str()).unwrap().to_string();
    env.state.db.save_bot_wide_allowed(&a, "app_tool", MULTI, MULTI).await.unwrap();
    assert!(env.state.db.save_team_wide_allowed(&team, &b, "app_tool", MULTI, MULTI).await.unwrap());
    // The update: a new database handle and broker on the same file
    let db = Database::init(&env.state.config.data_dir).await.unwrap();
    let broker = PermissionBroker::new();
    broker.attach_store(db);
    for bot in [&a, &b] {
        let here = || approver(&env, &broker, "any-chat", json!({"direct_kwant_id": bot}));
        let morning = || BrokerApprover { always_ask: true, ..here() };
        assert!(!asks(morning(), runs(bot, &[READ])).await, "the morning routine goes on reading");
        assert!(!asks(here(), runs(bot, &[READ, "OUTLOOK_LIST_MESSAGES"])).await);
        for slugs in [&[SEND][..], &["GMAIL_DELETE_MESSAGE"], &[READ, SEND], &["GOOGLESHEETS_FIND_REPLACE"], &["GOOGLECALENDAR_EVENTS_LIST"]] {
            assert!(asks(here(), runs(bot, slugs)).await, "{slugs:?}");
            assert!(asks(morning(), runs(bot, slugs)).await, "{slugs:?} in a routine");
        }
        let rows = list(&env, bot).await;
        assert_eq!((rows.len(), &rows[0]["label"]), (1, &json!(kwnt::mcp::risk_key::READS_IN_APPS)), "says what it still does: {rows:?}");
    }
    // One chat's
    env.state.broker.revoke_all(&a).await.unwrap();
    env.state.broker.allow_for_session(&a, &a, MULTI).await;
    assert!(!asks(at(&env, &a, &a), runs(&a, &[READ])).await);
    assert!(asks(at(&env, &a, &a), runs(&a, &[SEND])).await);
    assert!(asks(at(&env, &a, "another-chat"), runs(&a, &[READ])).await);
    let rows = list(&env, &a).await;
    assert_eq!((rows.len(), &rows[0]["label"]), (1, &json!(kwnt::mcp::risk_key::READS_IN_APPS)), "{rows:?}");
}

/// The newest waiting card of `bot`.
async fn waiting_card(env: &Env, bot: &str) -> String {
    env.state.db.list_approvals(&SpaceId::default_space(), Some("waiting"), Some(bot)).await.unwrap()[0].id.clone()
}

async fn answer_late(env: &Env, id: &str) -> Value {
    let (s, v) = call(&env.app, "POST", &format!("/api/approvals/{id}/resolve"), Some(json!({"decision": "always_allow"}))).await;
    assert_eq!(s.as_u16(), 200, "{v}");
    wait_for("the resumed turn to end", || async { env.state.turns.active_turns().is_empty() }).await;
    v
}

#[tokio::test]
async fn a_late_answer_covers_the_action_on_its_card() {
    let env = ready().await;
    let a = env.a.clone();
    assert!(asks(at(&env, &a, &a), runs(&a, &[READ])).await);
    let v = answer_late(&env, &waiting_card(&env, &a).await).await;
    assert_eq!(v["grant_saved"]["target"], format!("{MULTI}#{READ}"), "{v}");
    assert!(!asks(routine(&env, &a), runs(&a, &[READ])).await);
    assert!(asks(at(&env, &a, &a), runs(&a, &[SEND])).await);

    // A card from before the update offers the whole tool: only its action is saved, or nothing
    let b = env.b.clone();
    for (slugs, saved) in [(&[SEND][..], Some(SEND)), (&[READ, SEND], None)] {
        let req = runs(&b, slugs);
        let old = NewApproval {
            turn_id: "t-old".into(),
            kwant_id: b.clone(),
            tool_name: MULTI.into(),
            parameters: json!({"source": "mcp", "server": "composio", "tool": req.tool, "arguments": req.arguments, "kwant_id": b, "kwant_name": "B", "grant": whole_tool().details()}),
        };
        let (id, chat) = (format!("old-{}", slugs.len()), json!({"direct_kwant_id": b}));
        env.state.db.save_approval_with_id(&id, &old, Some(&chat)).await.unwrap();
        assert!(env.state.db.park_approval(&id, &chat).await.unwrap());
        let v = answer_late(&env, &id).await;
        assert_eq!(v["grant_saved"]["target"].as_str().map(str::to_string), saved.map(|s| format!("{MULTI}#{s}")), "{v}");
    }
    let kept: Vec<String> = env.state.db.list_bot_wide_allowed(&b).await.unwrap().into_iter().map(|r| r.value).collect();
    assert_eq!(kept, [format!("{MULTI}#{SEND}")]);
    assert!(env.state.db.list_always_allowed(&b).await.unwrap().is_empty(), "nor for that chat");
    assert!(asks(at(&env, &b, &b), runs(&b, &[READ])).await, "never the whole tool");
}

/// "Allow once" covers the same step for the rest of its turn: the same call, not another one with
/// the same `path` beside its actions.
#[tokio::test]
async fn allow_once_on_a_read_is_not_a_send_later_in_the_turn() {
    let env = ready().await;
    let a = env.a.clone();
    let turn = at(&env, &a, &a);
    let steps = turn.steps.clone();
    let same_turn = || BrokerApprover { steps: steps.clone(), ..at(&env, &a, &a) };
    let with_path = |slug: &str| call_of(&a, "COMPOSIO_MULTI_EXECUTE_TOOL", json!({"path": "x", "tools": [{"tool_slug": slug, "arguments": {}}]}));
    answer(&env, turn, with_path(READ), "allow_once").await;
    assert!(!asks(same_turn(), with_path(READ)).await, "the same call");
    assert!(asks(same_turn(), with_path(SEND)).await);
}

#[tokio::test]
async fn a_tool_that_does_one_thing_is_allowed_as_before() {
    let env = ready().await;
    let a = env.a.clone();
    let issue = |title: &str| ToolApprovalRequest { tool_name: "mcp__github__create_issue".into(), server: "github".into(), tool: "create_issue".into(), ..call_of(&a, "x", json!({"title": title})) };
    let (card, _) = always(&env, at(&env, &a, &a), issue("one")).await;
    assert_eq!(card["grant"]["target"], "mcp__github__create_issue", "{card}");
    assert!(card.get("asks_every_time").is_none() && card.get("app_actions").is_none(), "{card}");
    assert!(!asks(routine(&env, &a), issue("two")).await);
    // Kept in one chat by a broker answer, as a strict card is
    env.state.broker.allow_for_session(&a, &a, "mcp__github__add_comment").await;
    let comment = ToolApprovalRequest { tool_name: "mcp__github__add_comment".into(), tool: "add_comment".into(), ..issue("x") };
    assert!(!asks(at(&env, &a, &a), comment).await);
}

/// A saved recipe, and Zapier's tools that run an action: the call doesn't show for certain what
/// will run, so nothing is kept, and an answer from before for the whole tool covers nothing.
#[tokio::test]
async fn a_recipe_asks_every_time_whatever_was_answered_before() {
    let env = ready().await;
    let a = env.a.clone();
    let b = &env.state.broker;
    for (tool, args) in [
        ("COMPOSIO_EXECUTE_RECIPE", json!({"recipe_id": "rcp_1", "input_data": {}})),
        ("execute_zapier_write_action", json!({"app": "slack", "action": "channel_message", "instructions": "post it", "output": "the link"})),
    ] {
        let run = || call_of(&a, tool, args.clone());
        let name = format!("mcp__composio__{tool}");
        b.allow_for_session(&a, &a, &name).await;
        b.allow_bot_wide(&a, &RiskKey { kind: "app_tool", target: name.clone() }, &name).await;
        assert!(asks(at(&env, &a, &a), run()).await, "{tool}");
        assert!(asks(routine(&env, &a), run()).await, "{tool} in a routine");
        let (card, reply) = always(&env, at(&env, &a, &a), run()).await;
        assert_eq!(card["asks_every_time"], "unclear", "{card}");
        assert!(card.get("grant").is_none() && reply.get("grant_saved").is_none(), "{card} {reply}");
        assert!(asks(at(&env, &a, &a), run()).await, "{tool}: it allowed that one call");
    }
    assert!(list(&env, &a).await.is_empty(), "nothing is listed as if it still ran");
}

#[tokio::test]
async fn a_smart_plug_is_not_a_shell() {
    let env = ready().await;
    let a = env.a.clone();
    let status = || ToolApprovalRequest { tool_name: "mcp__home__shelly_get_status".into(), server: "home".into(), tool: "shelly_get_status".into(), ..call_of(&a, "x", json!({"id": 1})) };
    let (card, _) = always(&env, at(&env, &a, &a), status()).await;
    assert_eq!(card["grant"]["target"], "mcp__home__shelly_get_status", "{card}");
    assert!(card.get("asks_every_time").is_none(), "{card}");
    assert!(!asks(routine(&env, &a), status()).await);
}

/// Taking an answer back says whether another one still covers what it did.
#[tokio::test]
async fn taking_an_answer_back_says_when_another_still_covers_it() {
    let env = ready().await;
    let (a, b) = (env.a.clone(), env.b.clone());
    let db = &env.state.db;
    let take = |bot: String, body: Value| {
        let app = env.app.clone();
        async move {
            let (s, v) = call(&app, "DELETE", &format!("/api/kwants/{bot}/always-allowed"), Some(body)).await;
            assert_eq!((s.as_u16(), &v["revoked"]), (200, &json!(1)), "{v}");
            v["still_allowed"].clone()
        }
    };
    let own = |action: &str| RiskKey { kind: "app_tool", target: format!("{MULTI}#{action}") };
    // An older answer for the whole tool goes on covering the read, not the send
    for key in [whole_tool(), own(READ), own(SEND)] {
        env.state.broker.allow_bot_wide(&a, &key, MULTI).await;
    }
    assert_eq!(take(a.clone(), json!({"kind": "app_tool", "value": own(READ).target})).await, true);
    assert!(!asks(at(&env, &a, &a), runs(&a, &[READ])).await, "it still runs");
    assert_eq!(take(a.clone(), json!({"kind": "app_tool", "value": own(SEND).target})).await, false);
    assert!(asks(at(&env, &a, &a), runs(&a, &[SEND])).await);
    assert_eq!(take(a.clone(), json!({"id": format!("bot:app_tool:{MULTI}")})).await, false);
    assert!(asks(at(&env, &a, &a), runs(&a, &[READ])).await);

    // A team's answer: one of its bots may have its own
    let (s, v) = call(&env.app, "POST", "/api/teams", Some(json!({"name": "shop", "lead_kwant_id": a, "member_kwants": [a, b]}))).await;
    assert!(s.is_success(), "{v}");
    let team = v["id"].as_str().or(v["team"]["id"].as_str()).unwrap().to_string();
    let target = own(READ).target;
    env.state.broker.allow_bot_wide(&b, &own(READ), MULTI).await;
    for covered in [true, false] {
        assert!(db.save_team_wide_allowed(&team, &a, "app_tool", &target, MULTI).await.unwrap());
        assert_eq!(take(a.clone(), json!({"id": format!("team:{team}:app_tool:{target}")})).await, covered);
        assert_eq!(asks(at(&env, &b, &b), runs(&b, &[READ])).await, !covered, "the other bot");
        env.state.broker.revoke_all(&b).await.unwrap();
    }
}
