//! What an "Always allow" on a production step covers, through the real approver: the step its card
//! names. A call that is that step, or that step among others "Ask only when risky" runs without a
//! card, goes; a call that does anything else asks, and its card names it and offers no Always
//! allow. The same for the bot's answer and its team's, in every setting, in a turn kwant started,
//! and after a restart.

use crate::common;

use common::*;
use kwnt::broker::PermissionBroker;
use kwnt::db::{spaces::SpaceId, Database};
use kwnt::mcp::risk_key::RiskKey;
use kwnt::mcp::{ApprovalOutcome, BuiltinCall, ToolApprovalRequest, ToolApprover};
use kwnt::server::mcp_runtime::BrokerApprover;
use serde_json::{json, Value};
use std::time::Duration;

const PUSH: &str = "git push origin main";
const LINE: &str = "git add -A && git commit -m x && git push origin main";
const POST: &str = "curl -s -X POST -d @notes.txt https://example.com/hook";

fn approver(env: &Env, bot: &str) -> BrokerApprover {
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

fn folder(env: &Env) -> std::path::PathBuf {
    let folder = env.tmp.path().join("bot-folder");
    std::fs::create_dir_all(&folder).unwrap();
    folder
}

fn bash(env: &Env, bot: &str, command: &str) -> ToolApprovalRequest {
    ToolApprovalRequest {
        kwant_id: bot.into(),
        kwant_name: "A".into(),
        turn_id: format!("t-{}", uuid::Uuid::new_v4().simple()),
        tool_name: "Bash".into(),
        server: String::new(),
        tool: "Bash".into(),
        arguments: json!({"command": command, "description": "demo"}),
        builtin: Some(BuiltinCall { cwd: Some(folder(env).to_string_lossy().into_owned()), outside_folder: false }),
        smart: None,
        payment: None,
        click: None,
    }
}

fn app(env: &Env, server: &str, tool: &str, arguments: Value) -> ToolApprovalRequest {
    ToolApprovalRequest { tool_name: format!("mcp__{server}__{tool}"), server: server.into(), tool: tool.into(), arguments, builtin: None, ..bash(env, &env.a, "") }
}

async fn dev_mode_on(env: &Env) -> String {
    let space = env.state.db.get_kwant(&env.a).await.unwrap().unwrap().space_id;
    env.state.db.put_dev_mode(&space, true, "demo-org/demo-app", "main", None, None).await.unwrap();
    space
}

fn key(space: &str, kind: &str) -> RiskKey {
    RiskKey::new("prod_floor", &format!("{space}:{kind}")).unwrap()
}

/// The newest waiting card of `bot`.
async fn card(env: &Env, bot: &str) -> Value {
    let rows = env.state.db.list_approvals(&SpaceId::default_space(), Some("waiting"), Some(bot)).await.unwrap();
    // Newest first; the times are whole seconds, so they can't tell two cards apart
    let row = rows.first().expect("a waiting card");
    serde_json::from_str(&row.parameters).unwrap()
}

/// The words of the card's rows with that label.
fn rows(card: &Value, label: &str) -> Vec<String> {
    let rows = card["prod_floor"]["blast"].as_array().cloned().unwrap_or_default();
    rows.iter().filter(|r| r[0] == label).map(|r| r[1].as_str().unwrap().to_string()).collect()
}

const COVERS: &str = "It covers only the kind of step named at the top, so it isn't offered here.";

/// Lines with more in them than a push to main and what goes anyway.
fn mixed() -> Vec<String> {
    vec![
        format!("{PUSH} && {POST}"),
        format!("{POST} && {PUSH}"),
        format!("{PUSH}; {POST}"),
        format!("{PUSH} | {POST}"),
        format!("{PUSH} & {POST}"),
        format!("({PUSH}; {POST})"),
        format!("{PUSH} && echo $({POST})"),
        format!("{PUSH} && ./deploy.sh"),
        format!("{PUSH} && git push --force origin main"),
        format!("{PUSH} && git push origin --delete main"),
        format!("{PUSH} && sqlite3 app.db 'DROP TABLE users'"),
        format!("{PUSH} && git push origin feature"),
        format!("{PUSH} && echo x > /etc/lab-note"),
        format!("{PUSH} && cp notes.txt /etc/lab-note"),
        format!("{PUSH} && bash -ec 'fly deploy'"),
        format!("{PUSH} && bash 2>&1 deploy.sh"),
        format!("{PUSH} && kubectl 2>/dev/null delete ns prod"),
    ]
}

async fn runs_the_step_alone(env: &Env, by: &BrokerApprover, bot: &str, note: &str) {
    for command in [PUSH, LINE] {
        assert_eq!(by.decide(bash(env, bot, command)).await, ApprovalOutcome::Allowed, "{note}: {command}");
    }
    for command in mixed() {
        assert_eq!(by.decide(bash(env, bot, &command)).await, ApprovalOutcome::Unanswered, "{note}: {command}");
        let card = card(env, bot).await;
        assert!(card.get("grant").is_none(), "{note}: {command} offers no Always allow: {card}");
        assert!(!rows(&card, "Also").is_empty(), "{note}: {command} names what else it does: {card}");
        assert_eq!(rows(&card, "Always allow"), [COVERS], "{note}: {command}: {card}");
    }
}

#[tokio::test]
async fn a_bots_answer_runs_its_step_in_every_setting() {
    for mode in ["smart", "ask", "off"] {
        let env = setup().await;
        let space = dev_mode_on(&env).await;
        env.state.db.set_kwant_approvals(&env.a, mode).await.unwrap();
        env.state.broker.allow_bot_wide(&env.a, &key(&space, "push_main"), "Bash").await;
        runs_the_step_alone(&env, &approver(&env, &env.a), &env.a, mode).await;
    }
}

#[tokio::test]
async fn a_teams_answer_runs_its_step_for_every_bot_in_it() {
    let env = setup().await;
    let space = dev_mode_on(&env).await;
    let (s, v) = call(&env.app, "POST", "/api/teams", Some(json!({"name": "ship", "lead_kwant_id": env.a, "member_kwants": [env.a, env.b]}))).await;
    assert!(s.is_success(), "{v}");
    let team = v["id"].as_str().or(v["team"]["id"].as_str()).unwrap().to_string();
    assert!(env.state.broker.allow_team_wide(&team, &env.a, &key(&space, "push_main"), "Bash").await);
    runs_the_step_alone(&env, &approver(&env, &env.b), &env.b, "team").await;
}

/// A routine, or any turn kwant starts, follows the same answer.
#[tokio::test]
async fn a_turn_kwant_started_runs_the_step_alone() {
    let env = setup().await;
    let space = dev_mode_on(&env).await;
    env.state.broker.allow_bot_wide(&env.a, &key(&space, "push_main"), "Bash").await;
    let started = BrokerApprover { always_ask: true, started_by: Some("Morning".into()), ..approver(&env, &env.a) };
    runs_the_step_alone(&env, &started, &env.a, "routine").await;
}

#[tokio::test]
async fn an_answer_read_back_after_a_restart_runs_the_step_alone() {
    let env = setup().await;
    let space = dev_mode_on(&env).await;
    env.state.broker.allow_bot_wide(&env.a, &key(&space, "push_main"), "Bash").await;
    let db = Database::init(&env.state.config.data_dir).await.unwrap();
    let broker = PermissionBroker::new();
    broker.attach_store(db.clone());
    broker.load_saved().await;
    let after = BrokerApprover { db, broker, ..approver(&env, &env.a) };
    runs_the_step_alone(&env, &after, &env.a, "restart").await;
}

/// Each kind of production step needs its own answer, and the record says which were used.
#[tokio::test]
async fn every_kind_of_step_in_a_call_needs_its_own_answer() {
    let env = setup().await;
    let space = dev_mode_on(&env).await;
    let both = format!("{PUSH} && ./deploy.sh");
    env.state.broker.allow_bot_wide(&env.a, &key(&space, "deploy_migration"), "Bash").await;
    assert_eq!(approver(&env, &env.a).decide(bash(&env, &env.a, "./deploy.sh")).await, ApprovalOutcome::Allowed);
    assert_eq!(approver(&env, &env.a).decide(bash(&env, &env.a, &both)).await, ApprovalOutcome::Unanswered);
    let asked = card(&env, &env.a).await;
    assert_eq!(rows(&asked, "Also"), ["git push sends new commits to main."], "{asked}");

    env.state.broker.allow_bot_wide(&env.a, &key(&space, "push_main"), "Bash").await;
    assert_eq!(approver(&env, &env.a).decide(bash(&env, &env.a, &both)).await, ApprovalOutcome::Allowed);
    let rows = env.state.db.list_approvals(&SpaceId::default_space(), Some("auto_allowed"), Some(&env.a)).await.unwrap();
    let ran = rows.iter().find(|r| r.parameters.contains(PUSH)).expect("recorded");
    let ran: Value = serde_json::from_str(&ran.parameters).unwrap();
    let used = &ran["prod_floor"]["allowed_by_grant"];
    assert_eq!(used["target"], format!("{space}:deploy_migration"), "{ran}");
    assert_eq!(used["also"][0]["target"], format!("{space}:push_main"), "{ran}");
}

/// The card of a plain step offers its answer; one that does more offers none, and an Always allow
/// sent for it anyway keeps nothing.
#[tokio::test]
async fn a_card_offers_only_what_it_names() {
    let env = setup().await;
    let space = dev_mode_on(&env).await;
    assert_eq!(approver(&env, &env.a).decide(bash(&env, &env.a, LINE)).await, ApprovalOutcome::Unanswered);
    let plain = card(&env, &env.a).await;
    assert_eq!(plain["grant"]["target"], format!("{space}:push_main"), "{plain}");
    assert!(rows(&plain, "Also").is_empty() && rows(&plain, "Always allow").is_empty(), "{plain}");

    let env = setup().await;
    dev_mode_on(&env).await;
    let two = format!("{PUSH} && {POST} && cp notes.txt /etc/lab-note");
    assert_eq!(approver(&env, &env.a).decide(bash(&env, &env.a, &two)).await, ApprovalOutcome::Unanswered);
    let asked = card(&env, &env.a).await;
    assert_eq!(rows(&asked, "Also"), ["curl sends a POST request.", "This command changes something outside the space's folders."], "{asked}");
    let waiting = env.state.db.list_approvals(&SpaceId::default_space(), Some("waiting"), Some(&env.a)).await.unwrap();
    let (s, v) = call(&env.app, "POST", &format!("/api/approvals/{}/resolve", waiting[0].id), Some(json!({"decision": "always_allow"}))).await;
    assert_eq!(s.as_u16(), 200, "{v}");
    assert!(v["grant_saved"].is_null(), "{v}");
    assert!(env.state.db.list_bot_wide_allowed(&env.a).await.unwrap().is_empty(), "nothing was kept");
    wait_for("the resumed turn to end", || async { env.state.turns.active_turns().is_empty() }).await;
}

/// Taken back while a call waits on its card: the person's Allow runs that call, and the next push
/// asks.
#[tokio::test]
async fn an_answer_taken_back_while_a_call_waits_is_gone_for_the_next_one() {
    let env = setup().await;
    let space = dev_mode_on(&env).await;
    let step = key(&space, "push_main");
    env.state.broker.allow_bot_wide(&env.a, &step, "Bash").await;
    let waiting = BrokerApprover { timeout: Duration::from_secs(20), ..approver(&env, &env.a) };
    let command = format!("{PUSH} && {POST}");
    let call_waits = waiting.decide(bash(&env, &env.a, &command));
    let person = async {
        let mut id = None;
        for _ in 0..200 {
            if id.is_some() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
            id = env.state.db.list_approvals(&SpaceId::default_space(), Some("pending"), Some(&env.a)).await.unwrap().first().map(|r| r.id.clone());
        }
        assert!(env.state.broker.revoke_bot_wide(&env.a, step.kind, &step.target).await.unwrap());
        let (s, v) = call(&env.app, "POST", &format!("/api/approvals/{}/resolve", id.expect("its card")), Some(json!({"decision": "allow_once"}))).await;
        assert_eq!(s.as_u16(), 200, "{v}");
    };
    let (outcome, ()) = tokio::join!(call_waits, person);
    assert_eq!(outcome, ApprovalOutcome::Allowed);
    assert_eq!(approver(&env, &env.a).decide(bash(&env, &env.a, PUSH)).await, ApprovalOutcome::Unanswered);
}

/// An app's tools: one tool is one step; a call that runs several actions needs each covered.
#[tokio::test]
async fn an_apps_call_runs_on_the_answers_for_all_it_does() {
    const MULTI: &str = "COMPOSIO_MULTI_EXECUTE_TOOL";
    let env = setup().await;
    let space = dev_mode_on(&env).await;
    env.state.db.set_prod_connection(&space, "composio:gmail", true).await.unwrap();
    for kind in ["push_main", "prod_key"] {
        env.state.broker.allow_bot_wide(&env.a, &key(&space, kind), "x").await;
    }
    let by = approver(&env, &env.a);
    let merge = app(&env, "github", "merge_pull_request", json!({"owner": "demo-org", "repo": "demo-app", "pull_number": 7}));
    assert_eq!(by.decide(merge).await, ApprovalOutcome::Allowed);
    let multi = |slugs: &[&str]| json!({"tools": slugs.iter().map(|s| json!({"tool_slug": s, "arguments": {}})).collect::<Vec<_>>()});
    assert_eq!(by.decide(app(&env, "composio", MULTI, multi(&["GMAIL_SEND_EMAIL"]))).await, ApprovalOutcome::Allowed);

    let two = multi(&["GMAIL_FETCH_EMAILS", "SLACK_SEND_MESSAGE"]);
    assert_eq!(by.decide(app(&env, "composio", MULTI, two.clone())).await, ApprovalOutcome::Unanswered);
    assert_eq!(rows(&card(&env, &env.a).await, "Also"), ["Slack: send message."]);
    let own = RiskKey::new("app_tool", &format!("mcp__composio__{MULTI}#SLACK_SEND_MESSAGE")).unwrap();
    env.state.broker.allow_bot_wide(&env.a, &own, "x").await;
    assert_eq!(by.decide(app(&env, "composio", MULTI, two)).await, ApprovalOutcome::Allowed);

    let code = app(&env, "composio", "COMPOSIO_REMOTE_WORKBENCH", json!({"code_to_execute": "x", "tool_slug": "GMAIL_X"}));
    assert_eq!(by.decide(code).await, ApprovalOutcome::Unanswered);
    assert_eq!(rows(&card(&env, &env.a).await, "Also"), ["This tool can run any code."]);

    // A step of another kind the card can't see: it reads the first 20 actions of a call
    let mut many = vec!["GMAIL_FETCH_EMAILS"; 20];
    many.push("GITHUB_MERGE_A_PULL_REQUEST");
    env.state.broker.revoke_bot_wide(&env.a, "prod_floor", &format!("{space}:push_main")).await.unwrap();
    assert_eq!(by.decide(app(&env, "composio", MULTI, multi(&many))).await, ApprovalOutcome::Unanswered);
    assert_eq!(rows(&card(&env, &env.a).await, "Also"), ["GitHub: merge a pull request."]);

    // SQL that also does something else, and calls under a name kwant doesn't know
    env.state.broker.allow_bot_wide(&env.a, &key(&space, "destructive"), "x").await;
    env.state.broker.allow_bot_wide(&env.a, &key(&space, "push_main"), "x").await;
    let sql = |query: &str| app(&env, "supabase", "execute_sql", json!({"query": query}));
    assert_eq!(by.decide(sql("DROP TABLE a")).await, ApprovalOutcome::Allowed);
    let remote = app(&env, "box", "ssh_exec", json!({"command": "sqlite3 demo.db 'DROP TABLE a'"}));
    assert_eq!(by.decide(remote).await, ApprovalOutcome::Allowed);
    let batch = json!({"tools": [{"tool_slug": "GITHUB_MERGE_A_PULL_REQUEST", "arguments": {}}, {"tool_slug": "SLACK_SEND_MESSAGE", "arguments": {}}]});
    let list = app(&env, "neon", "run_sql_transaction", json!({"sqlStatements": ["DROP TABLE a", "GRANT ALL ON b TO PUBLIC"]}));
    for call in [list, sql("DROP TABLE a; GRANT ALL ON b TO PUBLIC"), app(&env, "hub", "batch_call", batch)] {
        assert_eq!(by.decide(call).await, ApprovalOutcome::Unanswered);
        assert_eq!(rows(&card(&env, &env.a).await, "Also"), ["kwant can't tell exactly what this tool will do."]);
    }
}

/// The answer for a production connection covers a command there only as far as it is a step the card
/// names; a tool that runs no command goes as before.
#[tokio::test]
async fn an_answer_for_a_connection_covers_no_command_of_its_own() {
    let env = setup().await;
    let space = dev_mode_on(&env).await;
    env.state.db.set_prod_connection(&space, "composio:box", true).await.unwrap();
    for kind in ["push_main", "prod_key"] {
        env.state.broker.allow_bot_wide(&env.a, &key(&space, kind), "x").await;
    }
    let by = approver(&env, &env.a);
    for (tool, arguments) in [("restart_app", json!({"app": "demo"})), ("ssh_exec", json!({"command": "cd /srv && git push origin main"}))] {
        assert_eq!(by.decide(app(&env, "box", tool, arguments.clone())).await, ApprovalOutcome::Allowed, "{tool} {arguments}");
    }
    for arguments in [json!({"command": "reboot"}), json!({"command": "git push origin main; reboot"}), json!({"commands": ["reboot"]}), json!({"exec": "reboot"})] {
        assert_eq!(by.decide(app(&env, "box", "ssh_exec", arguments.clone())).await, ApprovalOutcome::Unanswered, "{arguments}");
        assert!(!rows(&card(&env, &env.a).await, "Also").is_empty(), "{arguments}");
    }
}

/// A push goes by the branch of the folder it runs in, and nothing beside it goes along.
#[tokio::test]
async fn an_answer_for_main_covers_no_other_branch_and_no_install() {
    let env = setup().await;
    let space = dev_mode_on(&env).await;
    env.state.broker.allow_bot_wide(&env.a, &key(&space, "push_main"), "Bash").await;
    for (dir, branch) in [("", "main"), ("app", "next")] {
        let git = folder(&env).join(dir).join(".git");
        for sub in ["objects", "refs"] {
            std::fs::create_dir_all(git.join(sub)).unwrap();
        }
        std::fs::write(git.join("HEAD"), format!("ref: refs/heads/{branch}\n")).unwrap();
    }
    let by = approver(&env, &env.a);
    for command in ["git push", "cd app && git push origin main"] {
        assert_eq!(by.decide(bash(&env, &env.a, command)).await, ApprovalOutcome::Allowed, "{command}");
    }
    for command in ["git push origin main; cd app; git push", "git push origin main && gem update", "git push --follow-tags origin main", "git push && git checkout -bnext && git push"] {
        assert_eq!(by.decide(bash(&env, &env.a, command)).await, ApprovalOutcome::Unanswered, "{command}");
    }
}

/// A call that also changes a bot's tool settings asks, whatever is stored for its step; the same
/// call on another file runs.
#[tokio::test]
async fn an_answer_for_a_step_leaves_out_a_change_to_tool_settings() {
    for mode in ["smart", "ask", "off"] {
        let env = setup().await;
        let space = dev_mode_on(&env).await;
        env.state.db.set_kwant_approvals(&env.a, mode).await.unwrap();
        env.state.broker.allow_bot_wide(&env.a, &key(&space, "push_main"), "Bash").await;
        let (by, at) = (approver(&env, &env.a), folder(&env));
        let own = |command: String| {
            let (env, at) = (&env, &at);
            async move {
                let asks = kwnt::server::computer::approve_local_shell(&env.state, &env.a, &command, at);
                tokio::time::timeout(Duration::from_millis(400), asks).await
            }
        };
        for change in ["mkdir DIR", "cp notes.txt DIR/settings.json", "echo x > DIR/settings.json"] {
            let other = format!("{} && {PUSH}", change.replace("DIR", "docs"));
            assert_eq!(by.decide(bash(&env, &env.a, &other)).await, ApprovalOutcome::Allowed, "{mode}: {other}");
            assert_eq!(own(other.clone()).await, Ok(true), "{mode}, kwant's own shell: {other}");

            let settings = change.replace("DIR", ".claude");
            for command in [format!("{settings} && {PUSH}"), format!("{PUSH} && {settings}")] {
                assert_eq!(by.decide(bash(&env, &env.a, &command)).await, ApprovalOutcome::Unanswered, "{mode}: {command}");
                let card = card(&env, &env.a).await;
                assert!(card["settings_reason"].is_string() && card.get("grant").is_none(), "{mode}: {command} says why and offers no Always allow: {card}");
                assert!(own(command.clone()).await.is_err(), "{mode}, kwant's own shell: {command} waits for the person");
            }
        }
    }
}

/// A command kwant runs itself on the person's computer.
#[tokio::test]
async fn kwants_own_shell_runs_the_step_alone() {
    let env = setup().await;
    let space = dev_mode_on(&env).await;
    env.state.broker.allow_bot_wide(&env.a, &key(&space, "push_main"), "execute_shell").await;
    let at = folder(&env);
    for command in [PUSH, LINE] {
        assert!(kwnt::server::computer::approve_local_shell(&env.state, &env.a, command, &at).await, "{command}");
    }
    for command in mixed() {
        let asks = kwnt::server::computer::approve_local_shell(&env.state, &env.a, &command, &at);
        assert!(tokio::time::timeout(Duration::from_millis(400), asks).await.is_err(), "{command} waits for the person");
    }
}
