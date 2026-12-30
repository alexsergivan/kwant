//! team-always-allow (Dec 16, song-studio): Oleks pressed "Always allow" on the same merge-to-main
//! card three times, once per bot (StudioLead 09:59, StudioFrontend 10:44, YuEResearcher 15:15),
//! because the grant was kept per bot. Now an Always allow pressed on a card in a team's chat (or a
//! thread of that team) covers every bot in that team, a bot added later too, for that exact
//! (kind, value). A card in a bot's direct chat keeps the grant for that bot only. The grant stays
//! over a restart, goes with the team, and the take-back route removes it for the whole team.

use crate::common;

use common::*;
use kwnt::broker::PermissionBroker;
use kwnt::db::{spaces::SpaceId, Database};
use kwnt::mcp::{ApprovalOutcome, ToolApprovalRequest, ToolApprover};
use kwnt::server::mcp_runtime::BrokerApprover;
use serde_json::{json, Value};
use std::time::Duration;

const MERGE: &str = "mcp__github__merge_pull_request";

fn approver_on(db: &Database, broker: &PermissionBroker, env: &Env, conversation: &str, chat: Value) -> BrokerApprover {
    BrokerApprover {
        db: db.clone(),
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

/// A bot's call in a team's chat (`{"channel_id"}`).
fn in_channel(env: &Env, channel: &str) -> BrokerApprover {
    approver_on(&env.state.db, &env.state.broker, env, channel, json!({"channel_id": channel}))
}

/// A bot's call in its own direct chat.
fn in_dm(env: &Env, bot: &str) -> BrokerApprover {
    approver_on(&env.state.db, &env.state.broker, env, bot, json!({"direct_kwant_id": bot}))
}

/// The live card: merging PR #`pr` with the GitHub app, the `prod_floor` kind `push_main`.
fn merge(bot: &str, pr: u64) -> ToolApprovalRequest {
    ToolApprovalRequest {
        kwant_id: bot.into(),
        kwant_name: "Studio bot".into(),
        turn_id: format!("t-team-allow-{bot}-{pr}"),
        tool_name: MERGE.into(),
        server: "github".into(),
        tool: "merge_pull_request".into(),
        arguments: json!({"owner": "demo-org", "repo": "song-studio", "pull_number": pr}),
        builtin: None,
        smart: None,
        payment: None,
        click: None,
    }
}

/// Another risk: deleting data (`prod_floor` kind `destructive`) through the shell.
fn drop_table(bot: &str, table: &str) -> ToolApprovalRequest {
    ToolApprovalRequest {
        kwant_id: bot.into(),
        kwant_name: "Studio bot".into(),
        turn_id: format!("t-team-allow-{bot}-{table}"),
        tool_name: "Bash".into(),
        server: String::new(),
        tool: "Bash".into(),
        arguments: json!({"command": format!("sqlite3 demo.db 'DROP TABLE {table}'"), "description": "demo"}),
        builtin: None,
        smart: None,
        payment: None,
        click: None,
    }
}

/// The newest card of `bot` whose stored parameters contain `needle`, by status.
async fn card(env: &Env, bot: &str, status: &str, needle: &str) -> Option<(String, Value)> {
    let rows = env.state.db.list_approvals(&SpaceId::default_space(), Some(status), Some(bot)).await.unwrap();
    rows.into_iter().find(|r| r.parameters.contains(needle)).map(|r| (r.id.clone(), serde_json::from_str(&r.parameters).unwrap()))
}

/// A call nobody answers: it must ask, and its waiting card is returned.
async fn asks(env: &Env, approver: &BrokerApprover, req: ToolApprovalRequest, needle: &str) -> (String, Value) {
    let bot = req.kwant_id.clone();
    assert_eq!(approver.decide(req).await, ApprovalOutcome::Unanswered, "{bot}'s call ({needle}) should ask");
    card(env, &bot, "waiting", needle).await.unwrap_or_else(|| panic!("{bot}: a waiting card with {needle}"))
}

async fn always_allow(env: &Env, ticket: &str) -> Value {
    let (s, v) = call(&env.app, "POST", &format!("/api/approvals/{ticket}/resolve"), Some(json!({"decision": "always_allow", "without_backup": true}))).await;
    assert_eq!(s.as_u16(), 200, "{v}");
    wait_for("the resumed turn to end", || async { env.state.turns.active_turns().is_empty() }).await;
    v
}

async fn new_bot(env: &Env, name: &str) -> String {
    let body = json!({"name": name, "title": format!("{name} the tester"), "persona_prompt": "Test persona",
        "avatar_sprite": "s", "driver_type": "api", "preferred_model": "claude"});
    let (s, v) = call(&env.app, "POST", "/api/kwants", Some(body)).await;
    assert!(s.is_success(), "{v}");
    v["id"].as_str().unwrap().to_string()
}

/// A team in the default space, led by `lead`: its id and its chat's id.
async fn team(env: &Env, name: &str, lead: &str, members: &[&str]) -> (String, String) {
    let (s, v) = call(&env.app, "POST", "/api/teams", Some(json!({"name": name, "lead_kwant_id": lead, "member_kwants": members}))).await;
    assert!(s.is_success(), "{v}");
    let id = v["id"].as_str().or(v["team"]["id"].as_str()).unwrap().to_string();
    let chat = env.state.db.team_channel(&SpaceId::default_space(), name).await.unwrap().expect("the team's chat");
    (id, chat)
}

async fn dev_mode_on(env: &Env) -> String {
    let space = env.state.db.get_kwant(&env.a).await.unwrap().unwrap().space_id;
    env.state.db.put_dev_mode(&space, true, "demo-org/song-studio", "main", None, None).await.unwrap();
    space
}

/// The live case, replayed: one press in the team's chat, and no other bot of the team asks.
#[tokio::test]
async fn always_allow_in_a_team_chat_covers_every_bot_in_the_team() {
    let env = setup().await;
    let space = dev_mode_on(&env).await;
    let (a, b) = (env.a.clone(), env.b.clone());
    let c = new_bot(&env, "StudioResearcher").await;
    let (team_id, chat) = team(&env, "song-studio", &a, &[&a, &b, &c]).await;
    let target = format!("{space}:push_main");

    // A's merge card in the team's chat offers the grant for every bot in the team
    let (ticket, details) = asks(&env, &in_channel(&env, &chat), merge(&a, 7), "\"pull_number\":7").await;
    assert_eq!(details["prod_floor"]["kind"], "push_main", "{details}");
    assert_eq!(details["grant"]["kind"], "prod_floor");
    assert_eq!(details["grant"]["target"], target.as_str());
    assert_eq!(details["grant_team"], json!({"id": team_id, "name": "song-studio"}));
    let v = always_allow(&env, &ticket).await;
    assert_eq!(v["grant_saved"]["target"], target.as_str(), "{v}");
    assert_eq!(v["grant_saved"]["team"], json!({"id": team_id, "name": "song-studio"}), "{v}");

    // B's and C's merges run with no card, in the team chat or their own, and are recorded
    assert_eq!(in_channel(&env, &chat).decide(merge(&b, 8)).await, ApprovalOutcome::Allowed);
    assert_eq!(in_dm(&env, &c).decide(merge(&c, 9)).await, ApprovalOutcome::Allowed);
    let (_, ran) = card(&env, &b, "auto_allowed", "\"pull_number\":8").await.expect("B's merge is recorded");
    assert_eq!(ran["prod_floor"]["allowed_by_grant"]["target"], target.as_str(), "{ran}");
    assert_eq!(ran["prod_floor"]["allowed_by_grant"]["scope"], "team", "{ran}");
    // A, who pressed it, runs on it too
    assert_eq!(in_dm(&env, &a).decide(merge(&a, 10)).await, ApprovalOutcome::Allowed);

    // D joins afterwards: covered too
    let d = new_bot(&env, "StudioMixer").await;
    assert_ne!(in_dm(&env, &d).decide(merge(&d, 11)).await, ApprovalOutcome::Allowed, "not in the team yet");
    let (s, v) = call(&env.app, "PUT", &format!("/api/teams/{team_id}"), Some(json!({"name": "song-studio", "lead_kwant_id": a, "member_kwants": [a, b, c, d]}))).await;
    assert!(s.is_success(), "{v}");
    assert_eq!(in_dm(&env, &d).decide(merge(&d, 12)).await, ApprovalOutcome::Allowed, "a bot added later is covered");

    // Nothing else: another risk from B still asks, and a bot outside the team still asks
    let (_, other) = asks(&env, &in_channel(&env, &chat), drop_table(&b, "songs_b"), "songs_b").await;
    assert_eq!(other["prod_floor"]["kind"], "destructive", "{other}");
    let outsider = new_bot(&env, "Outsider").await;
    asks(&env, &in_dm(&env, &outsider), merge(&outsider, 13), "\"pull_number\":13").await;

    // Each member's settings list it once, as a team row; no bot-wide row was saved for A
    let (s, list) = call(&env.app, "GET", &format!("/api/kwants/{b}/always-allowed"), None).await;
    assert_eq!(s.as_u16(), 200, "{list}");
    let rows: Vec<&Value> = list.as_array().unwrap().iter().filter(|r| r["kind"] == "prod_floor").collect();
    assert_eq!(rows.len(), 1, "{list}");
    assert_eq!(rows[0]["id"], format!("team:{team_id}:prod_floor:{target}"));
    assert_eq!(rows[0]["scope"], "team");
    assert_eq!(rows[0]["team_name"], "song-studio");
    assert_eq!(rows[0]["conversation_label"], "every bot in song-studio");
    assert!(rows[0]["label"].as_str().unwrap().contains(" in "), "names its space: {list}");
    assert!(env.state.db.list_bot_wide_allowed(&a).await.unwrap().is_empty(), "the press was saved for the team only");
}

/// The same press in a bot's direct chat grants that bot only, as before.
#[tokio::test]
async fn always_allow_in_a_direct_chat_grants_one_bot() {
    let env = setup().await;
    let space = dev_mode_on(&env).await;
    let (a, b) = (env.a.clone(), env.b.clone());
    let (_, chat) = team(&env, "song-studio", &a, &[&a, &b]).await;

    let (ticket, details) = asks(&env, &in_dm(&env, &a), merge(&a, 7), "\"pull_number\":7").await;
    assert!(details.get("grant_team").is_none(), "{details}");
    let v = always_allow(&env, &ticket).await;
    assert_eq!(v["grant_saved"]["target"], format!("{space}:push_main"), "{v}");
    assert!(v["grant_saved"].get("team").is_none(), "{v}");

    assert_eq!(in_channel(&env, &chat).decide(merge(&a, 8)).await, ApprovalOutcome::Allowed, "A's own grant");
    asks(&env, &in_channel(&env, &chat), merge(&b, 9), "\"pull_number\":9").await;
    asks(&env, &in_dm(&env, &b), merge(&b, 10), "\"pull_number\":10").await;
}

/// A bot that isn't in the team, asking in the team's chat, is offered (and gets) its own grant
/// only: a press there can't widen what the team's bots may do.
#[tokio::test]
async fn a_card_from_a_bot_outside_the_team_keeps_its_own_grant() {
    let env = setup().await;
    dev_mode_on(&env).await;
    let (a, b) = (env.a.clone(), env.b.clone());
    let (_, chat) = team(&env, "song-studio", &a, &[&a]).await;

    let (ticket, details) = asks(&env, &in_channel(&env, &chat), merge(&b, 7), "\"pull_number\":7").await;
    assert!(details.get("grant_team").is_none(), "{details}");
    let v = always_allow(&env, &ticket).await;
    assert!(v["grant_saved"].get("team").is_none(), "{v}");
    assert_eq!(in_dm(&env, &b).decide(merge(&b, 8)).await, ApprovalOutcome::Allowed, "B's own grant");
    asks(&env, &in_dm(&env, &a), merge(&a, 9), "\"pull_number\":9").await;
}

/// A thread of the team counts as the team's chat.
#[tokio::test]
async fn always_allow_in_a_team_thread_covers_the_team() {
    let env = setup().await;
    dev_mode_on(&env).await;
    let (a, b) = (env.a.clone(), env.b.clone());
    let (team_id, _) = team(&env, "song-studio", &a, &[&a, &b]).await;
    let thread = env.state.db.create_thread(&a, "Release 1.2", "chat", Some(&team_id), "person").await.unwrap();
    let here = approver_on(&env.state.db, &env.state.broker, &env, &thread.id, json!({"thread_id": thread.id}));

    let (ticket, details) = asks(&env, &here, merge(&a, 7), "\"pull_number\":7").await;
    assert_eq!(details["grant_team"]["id"], team_id.as_str(), "{details}");
    always_allow(&env, &ticket).await;
    assert_eq!(in_dm(&env, &b).decide(merge(&b, 8)).await, ApprovalOutcome::Allowed);
}

/// The grant is kept over a restart; the take-back route removes it for every bot in the team,
/// and so does deleting the team.
#[tokio::test]
async fn a_team_grant_survives_a_restart_and_goes_with_take_back_or_the_team() {
    let env = setup().await;
    dev_mode_on(&env).await;
    let (a, b) = (env.a.clone(), env.b.clone());
    let (team_id, chat) = team(&env, "song-studio", &a, &[&a, &b]).await;
    let (ticket, _) = asks(&env, &in_channel(&env, &chat), merge(&a, 7), "\"pull_number\":7").await;
    always_allow(&env, &ticket).await;

    // A restart: a new database handle and a new broker on the same file
    let db = Database::init(&env.state.config.data_dir).await.unwrap();
    let broker = PermissionBroker::new();
    broker.attach_store(db.clone());
    broker.load_saved().await;
    let after = approver_on(&db, &broker, &env, &b, json!({"direct_kwant_id": b}));
    assert_eq!(after.decide(merge(&b, 8)).await, ApprovalOutcome::Allowed, "the team grant came back");

    // Taken back from B's settings by its id: A and B both ask again
    let uri = format!("/api/kwants/{b}/always-allowed");
    let (_, list) = call(&env.app, "GET", &uri, None).await;
    let id = list.as_array().unwrap().iter().find(|r| r["scope"] == "team").expect("listed")["id"].clone();
    // A bot outside the team can't reach it through its own settings
    let outsider = new_bot(&env, "Outsider").await;
    let (s, v) = call(&env.app, "DELETE", &format!("/api/kwants/{outsider}/always-allowed"), Some(json!({"id": id}))).await;
    assert_eq!(s.as_u16(), 200, "{v}");
    assert_eq!(v["revoked"], 0, "{v}");
    assert_eq!(in_dm(&env, &b).decide(merge(&b, 9)).await, ApprovalOutcome::Allowed, "still there");
    let (s, v) = call(&env.app, "DELETE", &uri, Some(json!({"id": id}))).await;
    assert_eq!(s.as_u16(), 200, "{v}");
    assert_eq!(v["revoked"], 1, "{v}");
    asks(&env, &in_dm(&env, &b), merge(&b, 10), "\"pull_number\":10").await;
    asks(&env, &in_dm(&env, &a), merge(&a, 11), "\"pull_number\":11").await;

    // Pressed again, then the team is deleted: the grant goes with it
    let (ticket, _) = asks(&env, &in_channel(&env, &chat), merge(&a, 12), "\"pull_number\":12").await;
    always_allow(&env, &ticket).await;
    assert_eq!(in_dm(&env, &b).decide(merge(&b, 13)).await, ApprovalOutcome::Allowed);
    let (s, v) = call(&env.app, "DELETE", &format!("/api/teams/{team_id}"), None).await;
    assert!(s.is_success(), "{v}");
    asks(&env, &in_dm(&env, &b), merge(&b, 14), "\"pull_number\":14").await;
    let (n,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM always_allowed_team_risks WHERE team_id = ?").bind(&team_id).fetch_one(&db_pool(&env).await).await.unwrap();
    assert_eq!(n, 0, "the team's rows are deleted with it");
}

/// A shell command from `bot`, as claude's `Bash` asks about it.
fn shell(bot: &str, command: &str) -> ToolApprovalRequest {
    ToolApprovalRequest { arguments: json!({"command": command, "description": "demo"}), turn_id: format!("t-kinds-{}", uuid::Uuid::new_v4().simple()), ..drop_table(bot, "x") }
}

/// Whether `command` runs without a card, for claude's `Bash` and for a command on the person's
/// computer: the same for both.
async fn runs_silently(env: &Env, approver: &BrokerApprover, bot: &str, command: &str) -> bool {
    let bash = approver.decide(shell(bot, command)).await;
    let folder = env.tmp.path().join("bot-folder");
    std::fs::create_dir_all(&folder).unwrap();
    let ask = kwnt::server::computer::approve_local_shell(&env.state, bot, command, &folder);
    let own = tokio::time::timeout(Duration::from_millis(300), ask).await;
    assert_eq!(bash == ApprovalOutcome::Allowed, matches!(own, Ok(true)), "{command}: {bash:?}, {own:?}");
    bash == ApprovalOutcome::Allowed
}

const DEPLOY: &str = "fly deploy";
const PUSH: &str = "git push origin main";
const BOTH: &str = "git push origin main && fly deploy";

/// Always allow covers one kind of step: a command with two kinds runs without a card only when
/// both are allowed, by the bot's own grants, its team's, or one of each.
#[tokio::test]
async fn always_allow_covers_only_its_own_kind_of_step() {
    // Which chat each of the two is allowed in: the team's, or the bot's own
    for (first, second, in_team) in [(DEPLOY, PUSH, [false, false]), (PUSH, DEPLOY, [false, false]), (DEPLOY, PUSH, [true, true]), (PUSH, DEPLOY, [true, false])] {
        let env = setup().await;
        dev_mode_on(&env).await;
        let (a, b) = (env.a.clone(), env.b.clone());
        let (_, chat) = team(&env, "song-studio", &a, &[&a, &b]).await;
        let at = |team: bool| if team { in_channel(&env, &chat) } else { in_dm(&env, &a) };
        let dm = in_dm(&env, &a);

        let (ticket, _) = asks(&env, &at(in_team[0]), shell(&a, first), first).await;
        always_allow(&env, &ticket).await;
        assert!(runs_silently(&env, &dm, &a, first).await, "{first} is allowed");
        assert!(!runs_silently(&env, &dm, &a, second).await, "{second} isn't");
        assert!(!runs_silently(&env, &dm, &a, BOTH).await, "nor both, with only {first} allowed ({in_team:?})");

        let (ticket, _) = asks(&env, &at(in_team[1]), shell(&a, second), second).await;
        always_allow(&env, &ticket).await;
        assert!(runs_silently(&env, &dm, &a, BOTH).await, "both are allowed ({in_team:?})");
        let (_, ran) = card(&env, &a, "auto_allowed", BOTH).await.expect("recorded");
        let audit = &ran["prod_floor"]["allowed_by_grant"];
        assert!(audit["target"].as_str().unwrap().ends_with(":deploy_migration"), "{ran}");
        assert!(audit["also"][0]["target"].as_str().unwrap().ends_with(":push_main"), "{ran}");
        // The rest of the team, only by the team's grants
        assert_eq!(runs_silently(&env, &in_dm(&env, &b), &b, BOTH).await, in_team == [true, true], "{in_team:?}");
    }
}

/// A tag can start a release; an Always allow for that doesn't cover the protected branch beside it.
#[tokio::test]
async fn always_allow_covers_each_thing_a_push_sends() {
    let env = setup().await;
    dev_mode_on(&env).await;
    let a = env.a.clone();
    let both = "git push origin main v1.2.0";
    let tag = "git push origin v1.2.0";
    let (ticket, _) = asks(&env, &in_dm(&env, &a), shell(&a, tag), tag).await;
    always_allow(&env, &ticket).await;
    assert!(runs_silently(&env, &in_dm(&env, &a), &a, tag).await);
    assert!(!runs_silently(&env, &in_dm(&env, &a), &a, both).await);
    let (ticket, _) = asks(&env, &in_dm(&env, &a), shell(&a, PUSH), PUSH).await;
    always_allow(&env, &ticket).await;
    assert!(runs_silently(&env, &in_dm(&env, &a), &a, both).await, "both are allowed");
}

/// A card about two kinds of step has no Always allow, and pressing it anyway saves nothing.
#[tokio::test]
async fn a_card_about_two_kinds_of_step_offers_no_always_allow() {
    let env = setup().await;
    dev_mode_on(&env).await;
    let a = env.a.clone();
    let (ticket, details) = asks(&env, &in_dm(&env, &a), shell(&a, BOTH), BOTH).await;
    assert_eq!(details["prod_floor"]["kind"], "deploy_migration", "{details}");
    assert!(details.get("grant").is_none() && details.get("grant_team").is_none(), "{details}");
    // Nor when the card says it offers the first kind
    let mut changed = details.clone();
    changed["grant"] = json!({"kind": "prod_floor", "target": format!("{}:deploy_migration", details["prod_floor"]["space_id"].as_str().unwrap()), "label": "deploying"});
    sqlx::query("UPDATE approvals SET parameters = ? WHERE id = ?").bind(changed.to_string()).bind(&ticket).execute(&db_pool(&env).await).await.unwrap();
    let v = always_allow(&env, &ticket).await;
    assert!(v["grant_saved"].is_null(), "{v}");
    for command in [DEPLOY, PUSH, BOTH] {
        assert!(!runs_silently(&env, &in_dm(&env, &a), &a, command).await, "{command}");
    }
}

/// One call that runs several of an app connection's tools: `merge` merges a pull request, `write`
/// writes to that table through Supabase.
fn multi(bot: &str, merge: bool, write: Option<&str>) -> ToolApprovalRequest {
    let mut tools = Vec::new();
    if merge {
        tools.push(json!({"tool_slug": "GITHUB_MERGE_A_PULL_REQUEST", "arguments": {"owner": "demo-org", "repo": "song-studio", "pull_number": 7}}));
    }
    if let Some(table) = write {
        tools.push(json!({"tool_slug": "SUPABASE_INSERT_ROW", "arguments": {"table": table}}));
    }
    ToolApprovalRequest {
        turn_id: format!("t-multi-{}", uuid::Uuid::new_v4().simple()),
        tool_name: "mcp__composio__COMPOSIO_MULTI_EXECUTE_TOOL".into(),
        server: "composio".into(),
        tool: "COMPOSIO_MULTI_EXECUTE_TOOL".into(),
        arguments: json!({"tools": tools}),
        ..drop_table(bot, "x")
    }
}

/// An Always allow for pushes to main doesn't cover a write through a production connection that
/// another tool of the same call makes.
#[tokio::test]
async fn always_allow_never_covers_a_production_connection_beside_it() {
    let env = setup().await;
    let space = dev_mode_on(&env).await;
    env.state.db.set_prod_connection(&space, "composio:supabase", true).await.unwrap();
    let a = env.a.clone();
    let dm = in_dm(&env, &a);

    let (ticket, details) = asks(&env, &dm, multi(&a, true, None), "GITHUB_MERGE").await;
    assert_eq!(details["prod_floor"]["kind"], "push_main", "{details}");
    let v = always_allow(&env, &ticket).await;
    assert_eq!(v["grant_saved"]["target"], format!("{space}:push_main"), "{v}");
    assert_eq!(dm.decide(multi(&a, true, None)).await, ApprovalOutcome::Allowed, "the merge alone is allowed");

    let (_, details) = asks(&env, &dm, multi(&a, true, Some("beside")), "beside").await;
    assert_eq!(details["prod_floor"]["kind"], "push_main", "{details}");
    assert_eq!(details["prod_floor"]["also"][0]["kind"], "prod_key", "{details}");
    assert!(details.get("grant").is_none() && details.get("grant_team").is_none(), "{details}");

    // With both kinds allowed, the call runs
    let (ticket, details) = asks(&env, &dm, multi(&a, false, Some("alone")), "alone").await;
    assert_eq!(details["prod_floor"]["kind"], "prod_key", "{details}");
    always_allow(&env, &ticket).await;
    assert_eq!(dm.decide(multi(&a, true, Some("again"))).await, ApprovalOutcome::Allowed, "both are allowed");
}

/// Two findings about one step are one step (`git push heroku main` is a push and a deploy).
#[tokio::test]
async fn a_push_that_deploys_is_one_step() {
    let env = setup().await;
    dev_mode_on(&env).await;
    let a = env.a.clone();
    let (ticket, details) = asks(&env, &in_dm(&env, &a), shell(&a, "git push heroku main"), "heroku").await;
    assert_eq!(details["prod_floor"]["kind"], "deploy_migration", "{details}");
    assert_eq!(details["grant"]["kind"], "prod_floor", "{details}");
    always_allow(&env, &ticket).await;
    assert!(runs_silently(&env, &in_dm(&env, &a), &a, "git push heroku main").await);
}

async fn db_pool(env: &Env) -> sqlx::SqlitePool {
    sqlx::SqlitePool::connect(&format!("sqlite://{}", env.state.config.data_dir.join("kwnt.db").display())).await.unwrap()
}
