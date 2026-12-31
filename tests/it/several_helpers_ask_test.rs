//! claude's `Workflow` starts several helpers at once, and each uses the person's plan or credit:
//! it asks for every call. No "always" is kept for it or counts for it, whoever sends one, and its
//! card names what the helpers are for only when that can be read for certain. No claude anywhere:
//! the calls stop at the approver.

use crate::common;

use common::*;
use kwnt::db::spaces::SpaceId;
use kwnt::drivers::events::RuntimeEvent;
use kwnt::mcp::{ApprovalOutcome, BuiltinCall, ToolApprovalRequest, ToolApprover};
use kwnt::server::mcp_runtime::BrokerApprover;
use serde_json::{json, Value};
use std::time::Duration;

const SCRIPT: &str = "export const meta = { name: 'lab', description: 'lab run' }\nawait agent('Find the bug')";

fn builtin(bot: &str, tool: &str, arguments: Value) -> ToolApprovalRequest {
    ToolApprovalRequest {
        kwant_id: bot.into(),
        kwant_name: "Drafter".into(),
        turn_id: "t-several-helpers".into(),
        tool_name: tool.into(),
        server: String::new(),
        tool: tool.into(),
        arguments,
        builtin: Some(BuiltinCall { cwd: None, outside_folder: false }),
        smart: None,
        payment: None,
        click: None,
    }
}

fn helpers(bot: &str) -> ToolApprovalRequest {
    builtin(bot, "Workflow", json!({"script": SCRIPT}))
}

/// The approver of one turn in the bot's direct chat.
fn turn(env: &Env, bot: &str) -> BrokerApprover {
    BrokerApprover {
        db: env.state.db.clone(),
        data_dir: env.state.config.data_dir.clone(),
        broker: env.state.broker.clone(),
        events: env.state.event_sender.clone(),
        timeout: Duration::from_millis(200),
        conversation: bot.to_string(),
        chat: Some(json!({"direct_kwant_id": bot})),
        always_ask: false,
        strict_ask: false,
        started_by: None,
        steps: Default::default(),
    }
}

/// Whether the call gets a card (nobody answers it).
async fn asks(a: &BrokerApprover, req: ToolApprovalRequest) -> bool {
    match a.decide(req).await {
        ApprovalOutcome::Allowed => false,
        ApprovalOutcome::Unanswered => true,
        other => panic!("unexpected outcome {other:?}"),
    }
}

/// Makes the call in `a`'s turn, answers its card through the person's route and returns the
/// card's details and the route's reply.
async fn answer(env: &Env, a: &BrokerApprover, req: ToolApprovalRequest, decision: &str) -> (Value, Value) {
    let mut events = env.state.event_sender.subscribe();
    let a = BrokerApprover { timeout: Duration::from_secs(10), steps: a.steps.clone(), ..turn(env, &req.kwant_id) };
    let pending = tokio::spawn(async move { a.decide(req).await });
    let card = async {
        loop {
            if let RuntimeEvent::ApprovalRequired { id, details, .. } = events.recv().await.unwrap() {
                break (id, details);
            }
        }
    };
    let (id, details) = tokio::time::timeout(Duration::from_secs(8), card).await.expect("the call gets a card");
    let (s, v) = call(&env.app, "POST", &format!("/api/approvals/{id}/resolve"), Some(json!({"decision": decision}))).await;
    assert_eq!(s.as_u16(), 200, "{v}");
    assert_eq!(pending.await.unwrap(), ApprovalOutcome::Allowed);
    (details, v)
}

async fn ready(mode: &str) -> (Env, String) {
    let env = setup().await;
    let bot = env.a.clone();
    env.state.db.set_kwant_approvals(&bot, mode).await.unwrap();
    (env, bot)
}

async fn kept(env: &Env, bot: &str) -> Vec<Value> {
    let (s, v) = call(&env.app, "GET", &format!("/api/kwants/{bot}/always-allowed"), None).await;
    assert_eq!(s.as_u16(), 200, "{v}");
    v.as_array().unwrap().clone()
}

/// An old page still has the button, so its answer can still arrive.
#[tokio::test]
async fn an_always_that_arrives_anyway_allows_that_one_call() {
    for mode in ["ask", "smart"] {
        let (env, bot) = ready(mode).await;
        let a = turn(&env, &bot);
        let (card, reply) = answer(&env, &a, helpers(&bot), "always_allow").await;
        assert_eq!((&card["asks_every_time"], &card["helpers_for"]), (&json!("several_helpers"), &json!("lab run")), "{card}");
        assert!(card.get("grant").is_none() && reply.get("grant_saved").is_none(), "{card} {reply}");
        assert!(asks(&a, helpers(&bot)).await, "{mode}: the same call again in the same turn");
        assert!(asks(&turn(&env, &bot), helpers(&bot)).await, "{mode}: in the next turn");
        assert!(kept(&env, &bot).await.is_empty(), "{mode}");
        // claude's other tools keep theirs
        let other = || builtin(&bot, "KillShell", json!({"shell_id": "1"}));
        answer(&env, &a, other(), "always_allow").await;
        assert!(!asks(&turn(&env, &bot), other()).await, "{mode}");
    }
}

#[tokio::test]
async fn allow_once_covers_one_start_in_a_turn() {
    let (env, bot) = ready("ask").await;
    let a = turn(&env, &bot);
    answer(&env, &a, helpers(&bot), "allow_once").await;
    let (card, _) = answer(&env, &a, helpers(&bot), "allow_once").await;
    assert_eq!(card["helpers_for"], "lab run", "a second card: {card}");
}

#[tokio::test]
async fn an_answer_from_before_covers_nothing() {
    let (env, bot) = ready("ask").await;
    env.state.broker.allow_for_session(&bot, &bot, "Workflow").await;
    assert!(asks(&turn(&env, &bot), helpers(&bot)).await);
    assert!(kept(&env, &bot).await.is_empty(), "nor is it listed as if it did");
}

#[tokio::test]
async fn a_late_always_allows_that_one_call() {
    let (env, bot) = ready("ask").await;
    assert!(asks(&turn(&env, &bot), helpers(&bot)).await);
    let id = env.state.db.list_approvals(&SpaceId::default_space(), Some("waiting"), Some(&bot)).await.unwrap()[0].id.clone();
    let (s, v) = call(&env.app, "POST", &format!("/api/approvals/{id}/resolve"), Some(json!({"decision": "always_allow"}))).await;
    assert_eq!(s.as_u16(), 200, "{v}");
    // The job, not the turn: it is there before the turn is listed, and ends only after the turn's unused yes is dropped
    wait_for("the resumed turn's job to end", || async { !env.state.turns.has_job(&bot) }).await;
    assert!(v.get("grant_saved").is_none() && kept(&env, &bot).await.is_empty(), "{v}");
    assert!(asks(&turn(&env, &bot), helpers(&bot)).await);
}

#[tokio::test]
async fn a_card_without_a_sure_name_has_none() {
    let (env, bot) = ready("ask").await;
    let a = turn(&env, &bot);
    for (args, words) in [
        (json!({"script": "export const meta = { name: 'lab' }"}), json!("lab")),
        (json!({"name": "deep-research"}), json!("deep-research")),
        (json!({"script": "export const meta = { description: words() }", "name": "lab"}), Value::Null),
        (json!({"script": SCRIPT, "scriptPath": "/tmp/other.js"}), Value::Null),
    ] {
        let (card, _) = answer(&env, &a, builtin(&bot, "Workflow", args), "allow_once").await;
        assert_eq!(card["helpers_for"], words, "{card}");
        assert_eq!(card["asks_every_time"], "several_helpers", "{card}");
    }
}

/// As decided: with approvals off there is no card, and the step's line says what started.
#[tokio::test]
async fn with_approvals_off_it_runs() {
    let (env, bot) = ready("off").await;
    assert!(!asks(&turn(&env, &bot), helpers(&bot)).await);
}
