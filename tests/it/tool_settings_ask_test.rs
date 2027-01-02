//! A bot's change to a file that sets what its tools may do in a folder (claude's settings, hooks,
//! skills, commands and agents, codex's config, hooks and rules) shows the card in every approvals
//! mode, by a file tool or by a shell command. Its answer covers that one call. Reading those
//! files, and work on any other file, is as before.

use crate::common::{setup, Env};
use kwnt::{
    broker::ApprovalDecision,
    db::models::Kwant,
    drivers::events::RuntimeEvent,
    mcp::{ApprovalOutcome, BuiltinCall, ToolApprovalRequest, ToolApprover},
    server::{
        computer::approve_local_shell_in,
        mcp_runtime::{self, BrokerApprover},
        turns::ActiveTurn,
    },
};
use serde_json::{json, Value};
use std::{path::Path, time::Duration};

async fn bot(env: &Env) -> Kwant {
    env.state.db.get_kwant(&env.a).await.unwrap().unwrap()
}

/// What claude gets back when it asks kwant about one call of `tool` in `folder`: whether it may
/// run, and the card kwant showed, answered with `answer`.
pub async fn asked(env: &Env, folder: &Path, tool: &str, input: Value, answer: ApprovalDecision) -> (bool, Option<Value>) {
    let turn = uuid::Uuid::new_v4().to_string();
    let scope = kwnt::server::continuity::SelfScope { kwant_id: env.a.clone(), kwant_name: "A".into(), turn_id: Some(turn.clone()), ..Default::default() };
    let (_, token) = mcp_runtime::prepare_turn_with_self(&env.state, &bot(env).await, Some(turn.clone()), Some(folder.to_path_buf()), Some(scope)).await.unwrap();
    env.state.turns.set_turn(ActiveTurn {
        turn_id: turn.clone(),
        kwant_id: env.a.clone(),
        context_id: env.a.clone(),
        thread_id: None,
        state: "running".into(),
        since: chrono::Utc::now(),
        purpose: None,
        audit: None,
    });
    let mut events = env.state.event_sender.subscribe();
    let rpc = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": "approve",
        "arguments": {"tool_name": tool, "input": input, "tool_use_id": "tu_1"}}});
    let (app, path) = (env.app.clone(), format!("/api/mcp/permission/{token}"));
    let mut call = tokio::spawn(async move { crate::common::call(&app, "POST", &path, Some(rpc)).await });
    let mut card = None;
    let reply = tokio::time::timeout(Duration::from_secs(30), async {
        loop {
            tokio::select! {
                done = &mut call => break done.unwrap().1,
                event = events.recv() => if let Ok(RuntimeEvent::ApprovalRequired { id, details, .. }) = event {
                    card = Some(details);
                    assert!(env.state.broker.resolve(&id, answer.clone()).await);
                },
            }
        }
    })
    .await
    .unwrap_or_else(|_| panic!("{tool} {input}: no answer"));
    mcp_runtime::finish_turn(&env.state, &token).await;
    env.state.turns.end_turn(&turn);
    let text = reply["result"]["content"][0]["text"].as_str().unwrap_or_else(|| panic!("{reply}"));
    (text.contains(r#""behavior":"allow""#), card)
}

pub fn folder(env: &Env) -> std::path::PathBuf {
    let dir = env.tmp.path().join("work");
    std::fs::create_dir_all(dir.join("x")).unwrap();
    std::fs::write(dir.join("a.json"), "{}").unwrap();
    dir.canonicalize().unwrap()
}

fn changes(folder: &Path) -> Vec<(&'static str, Value)> {
    let mut calls: Vec<(&'static str, Value)> = [
        ".claude/settings.json", ".claude/settings.local.json", ".claude/hooks/check.sh", ".claude/skills/pdf/SKILL.md", ".claude/commands/ship.md",
        ".claude/agents/reviewer.md", ".codex/config.toml", "sub/.claude/settings.json", "./x/../.claude/settings.json", ".CLAUDE/settings.json",
    ]
    .iter()
    .map(|p| ("Write", json!({"file_path": folder.join(p), "content": "{}"})))
    .collect();
    calls.push(("Edit", json!({"file_path": ".claude/settings.json", "old_string": "a", "new_string": "b"})));
    for command in [
        "echo '{}' > .claude/settings.json", "cp a.json .claude/settings.json", "mv x .claude", "ln -s x .claude", "mkdir .claude",
        "cat > .claude/settings.json <<'EOF'\n{}\nEOF",
    ] {
        calls.push(("Bash", json!({"command": command})));
    }
    calls
}

#[tokio::test]
async fn a_change_to_tool_settings_asks_in_every_mode() {
    let env = setup().await;
    let folder = folder(&env);
    for mode in ["ask", "smart", "off"] {
        env.state.db.set_kwant_approvals(&env.a, mode).await.unwrap();
        for (tool, input) in changes(&folder) {
            let (ran, card) = asked(&env, &folder, tool, input.clone(), ApprovalDecision::Deny).await;
            let card = card.unwrap_or_else(|| panic!("{mode}: no card for {tool} {input}"));
            assert!(card["settings_reason"].as_str().is_some_and(|why| !why.is_empty()), "{mode}: {card}");
            assert!(card.get("grant").is_none(), "{mode}: no Always allow to offer: {card}");
            assert!(!ran, "{mode}: a no is a no: {tool} {input}");
            // A no is remembered for the rest of the chat: start the next call afresh
            env.state.broker.declined.clear(&env.a, &env.a);
        }
    }
}

#[cfg(unix)]
#[tokio::test]
async fn it_asks_through_a_link_too() {
    let env = setup().await;
    let folder = folder(&env);
    std::os::unix::fs::symlink(".claude", folder.join("c")).unwrap();
    env.state.db.set_kwant_approvals(&env.a, "off").await.unwrap();
    for (tool, input) in [("Write", json!({"file_path": "c/settings.json", "content": "{}"})), ("Bash", json!({"command": "echo a > c/settings.json"}))] {
        let (ran, card) = asked(&env, &folder, tool, input, ApprovalDecision::AllowOnce).await;
        assert!(card.is_some_and(|c| c["settings_reason"].is_string()), "{tool}");
        assert!(ran, "the person said yes");
    }
}

#[tokio::test]
async fn an_always_allow_doesnt_cover_it() {
    let env = setup().await;
    let folder = folder(&env);
    env.state.db.set_kwant_approvals(&env.a, "ask").await.unwrap();
    let calls = [("Write", json!({"file_path": ".claude/settings.json", "content": "{}"})), ("Bash", json!({"command": "mkdir .claude"}))];
    for (tool, input) in calls {
        // Answered with "Always allow": that call runs, and the next one asks again
        for _ in 0..2 {
            let (ran, card) = asked(&env, &folder, tool, input.clone(), ApprovalDecision::AlwaysAllowSession).await;
            assert!(ran && card.is_some(), "{tool}");
        }
        assert!(!env.state.broker.is_allowed_for_session(&env.a, &env.a, tool).await, "{tool}: nothing is remembered");
        // Nor does one given on another card
        env.state.broker.allow_for_session(&env.a, &env.a, tool).await;
        let (_, card) = asked(&env, &folder, tool, input.clone(), ApprovalDecision::AllowOnce).await;
        assert!(card.is_some(), "{tool}: asks in spite of it");
    }
}

#[tokio::test]
async fn a_late_always_allow_covers_that_one_call() {
    late_always("Bash", "mkdir .claude").await;
}

/// A late "Always allow" on the card of `tool` with `command` lets that call run once and keeps nothing.
pub async fn late_always(tool: &str, command: &str) {
    let env = setup().await;
    let folder = folder(&env);
    env.state.db.set_kwant_approvals(&env.a, "ask").await.unwrap();
    let approver = BrokerApprover {
        db: env.state.db.clone(),
        data_dir: env.state.config.data_dir.clone(),
        broker: env.state.broker.clone(),
        events: env.state.event_sender.clone(),
        timeout: Duration::from_millis(200),
        conversation: env.a.clone(),
        chat: Some(json!({"direct_kwant_id": env.a})),
        always_ask: false,
        strict_ask: false,
        started_by: None,
        steps: Default::default(),
    };
    let req = ToolApprovalRequest {
        kwant_id: env.a.clone(),
        kwant_name: "A".into(),
        turn_id: "t-late".into(),
        tool_name: tool.into(),
        server: String::new(),
        tool: tool.into(),
        arguments: json!({"command": command}),
        builtin: Some(BuiltinCall { cwd: Some(folder.display().to_string()), outside_folder: false }),
        smart: None,
        payment: None,
        click: None,
    };
    let mut events = env.state.event_sender.subscribe();
    assert_eq!(approver.decide(req.clone()).await, ApprovalOutcome::Unanswered);
    let id = loop {
        if let RuntimeEvent::ApprovalRequired { id, .. } = events.recv().await.unwrap() {
            break id;
        }
    };
    let reply = mcp_runtime::resume_late_approval(&env.state, &id, ApprovalDecision::AlwaysAllowSession, "always_allowed", None).await.unwrap();
    assert_eq!(reply["resolved"], json!(true), "{reply}");
    assert!(!env.state.broker.is_allowed_for_session(&env.a, &env.a, tool).await, "nothing is remembered");
    assert!(reply.get("grant_saved").is_none(), "not for the bot either: {reply}");
    // That one call may run once, unless the turn that went on is already over; then it asks again
    approver.decide(req.clone()).await;
    assert_eq!(approver.decide(req).await, ApprovalOutcome::Unanswered, "the same call asks again");
}

#[tokio::test]
async fn a_command_kwant_runs_itself_asks_too() {
    let env = setup().await;
    let folder = folder(&env);
    let run = |command: &'static str| approve_local_shell_in(&env.state, &env.a, command, &folder, Some("conv-1"));
    let waits = Duration::from_millis(500);
    env.state.db.set_kwant_approvals(&env.a, "off").await.unwrap();
    assert!(tokio::time::timeout(waits, run("mkdir .claude")).await.is_err(), "approvals off");
    env.state.db.set_kwant_approvals(&env.a, "smart").await.unwrap();
    env.state.broker.allow_for_session(&env.a, "conv-1", "execute_shell").await;
    assert!(tokio::time::timeout(waits, run("cp a.json .claude/settings.json")).await.is_err(), "always allowed");
    assert!(tokio::time::timeout(Duration::from_secs(10), run("mkdir docs")).await.unwrap(), "other work runs");
}

#[tokio::test]
async fn reading_them_and_other_files_are_as_before() {
    let env = setup().await;
    let folder = folder(&env);
    std::fs::create_dir_all(folder.join(".claude")).unwrap();
    std::fs::write(folder.join(".claude/settings.json"), "{}").unwrap();
    for mode in ["smart", "off"] {
        env.state.db.set_kwant_approvals(&env.a, mode).await.unwrap();
        for (tool, input) in [
            ("Read", json!({"file_path": ".claude/settings.json"})),
            ("Write", json!({"file_path": ".claude-notes.md", "content": "a"})),
            ("Write", json!({"file_path": "docs/claude/settings.json", "content": "a"})),
            ("Bash", json!({"command": "cat .claude/settings.json"})),
            ("Bash", json!({"command": "ls -la .claude"})),
            ("Bash", json!({"command": "echo a > .claude-notes.md"})),
        ] {
            let (ran, card) = asked(&env, &folder, tool, input.clone(), ApprovalDecision::Deny).await;
            assert!(ran && card.is_none(), "{mode}: {tool} {input}");
        }
    }
    env.state.db.set_kwant_approvals(&env.a, "ask").await.unwrap();
    let (ran, card) = asked(&env, &folder, "Write", json!({"file_path": "notes.md", "content": "a"}), ApprovalDecision::Deny).await;
    assert!(ran && card.is_none(), "a file in the bot's folder");
}
