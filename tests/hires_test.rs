//! Bots proposing to hire a new bot (`propose_hire`) and the person deciding: Deny, Accept once,
//! Always accept. A proposal creates nothing; only the person decides; decisions and the policy
//! are remembered per space and shown to the space's bots on their next turn.

use axum::{
    body::{to_bytes, Body},
    http::{Request, StatusCode},
    Router,
};
use kwnt::{
    broker::PermissionBroker,
    config::Config,
    db::{
        models::{Channel, Kwant, Message, NewMessage},
        spaces::SpaceId,
        Database,
    },
    router::LayaRouter,
    server::{
        continuity::{self, SelfScope, TurnOrigin},
        create_router, mcp_runtime, AppState,
    },
    tools::ToolRunner,
};
use serde_json::{json, Value};
use tempfile::{tempdir, TempDir};
use tower::ServiceExt;

struct Env {
    app: Router,
    state: AppState,
    bot: Kwant,
    general: Channel,
    _tmp: TempDir,
}

async fn setup() -> Env {
    let tmp = tempdir().unwrap();
    let db = Database::init(tmp.path()).await.unwrap();
    let config = Config { data_dir: tmp.path().to_path_buf(), ..Config::default() };
    let state = AppState::new(
        config.clone(),
        db,
        ToolRunner::new(tmp.path().join("workspace")),
        PermissionBroker::new(),
        LayaRouter::new(config.laya_url.clone()),
    );
    let space = SpaceId::default_space();
    let kwants = state.db.list_kwants(&space).await.unwrap();
    let general = state.db.list_channels(&space).await.unwrap().into_iter().find(|c| c.name == "general").unwrap();
    Env { app: create_router(state.clone()), bot: kwants[0].clone(), general, state, _tmp: tmp }
}

async fn call(app: &Router, method: &str, uri: &str, auth: Option<&str>, body: Option<Value>) -> (StatusCode, Value) {
    let mut req = Request::builder().method(method).uri(uri).header("content-type", "application/json");
    if let Some(token) = auth {
        req = req.header("authorization", format!("Bearer {token}"));
    }
    let body = body.map(|b| Body::from(b.to_string())).unwrap_or_else(Body::empty);
    let resp = app.clone().oneshot(req.body(body).unwrap()).await.unwrap();
    let status = resp.status();
    let bytes = to_bytes(resp.into_body(), usize::MAX).await.unwrap();
    (status, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
}

async fn tool(e: &Env, token: &str, name: &str, args: Value) -> (String, bool) {
    let rpc = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": name, "arguments": args}});
    let (status, v) = call(&e.app, "POST", "/api/mcp/self", Some(token), Some(rpc)).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    (
        v["result"]["content"][0]["text"].as_str().unwrap_or("").to_string(),
        v["result"]["isError"].as_bool().unwrap_or(false),
    )
}

async fn ok(e: &Env, token: &str, args: Value) -> String {
    let (text, err) = tool(e, token, "propose_hire", args.clone()).await;
    assert!(!err, "propose_hire {args} failed: {text}");
    text
}

async fn refused(e: &Env, token: &str, args: Value) -> String {
    let (text, err) = tool(e, token, "propose_hire", args.clone()).await;
    assert!(err, "propose_hire {args} should be refused: {text}");
    text
}

/// A turn of `bot` in `channel` with its own tools; returns the turn token.
async fn turn_of(e: &Env, bot: &Kwant, channel: &str, turn_id: &str) -> String {
    let scope = SelfScope {
        kwant_id: bot.id.clone(),
        kwant_name: bot.name.clone(),
        origin: Some(TurnOrigin { channel_id: Some(channel.into()), ..Default::default() }),
        turn_id: Some(turn_id.into()),
        ..Default::default()
    };
    mcp_runtime::prepare_turn_with_self(&e.state, bot, Some(turn_id.into()), None, Some(scope)).await.unwrap().1
}

async fn turn(e: &Env, turn_id: &str) -> String {
    turn_of(e, &e.bot, &e.general.id.clone(), turn_id).await
}

fn specialist(name: &str, role: &str) -> Value {
    json!({
        "name": name,
        "role": role,
        "instructions": format!("You are {name}, the {role}."),
        "reason": "A specialist with its own instructions does this better and every week.",
        "evidence": {"basis": "specialist", "needs": ["instructions", "schedule"], "gap": "I have no standing instructions or weekly schedule for this."},
    })
}

async fn hires(e: &Env, space: &str) -> Vec<Value> {
    let (status, v) = call(&e.app, "GET", &format!("/api/hires?space={space}"), None, None).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    v.as_array().unwrap().clone()
}

async fn latest(e: &Env) -> Value {
    hires(e, "spc_default").await.into_iter().next().expect("a proposal")
}

async fn bot_named(e: &Env, space: &str, name: &str) -> Option<Kwant> {
    e.state.db.list_kwants(&SpaceId::new(space)).await.unwrap().into_iter().find(|k| k.name == name)
}

async fn messages(e: &Env, chat: &str) -> Vec<Message> {
    e.state.db.list_messages(chat, 200).await.unwrap()
}

fn meta(m: &Message) -> Value {
    m.meta.as_deref().map(|s| serde_json::from_str(s).unwrap()).unwrap_or(Value::Null)
}

async fn card_of(e: &Env, hire: &Value) -> (Message, Value) {
    let m = messages(e, &e.general.id).await.into_iter().find(|m| meta(m)["hire_id"] == hire["id"]).expect("a card");
    let v = meta(&m);
    (m, v)
}

async fn next_turn_context(e: &Env) -> String {
    let bot = e.state.db.get_kwant(&e.bot.id).await.unwrap().unwrap();
    continuity::prompt_block(&e.state, &bot, None, None, true).await
}

async fn person_message(e: &Env, channel: &str, text: &str) -> String {
    let m = NewMessage {
        channel_id: Some(channel.into()),
        direct_kwant_id: None,
        sender_role: "user".into(),
        sender_id: "user".into(),
        text: text.into(),
        reasoning_content: None,
        tool_calls: None,
        tokens_used: 0,
    };
    e.state.db.insert_message(&m).await.unwrap().id
}

#[tokio::test]
async fn a_proposal_needs_evidence_and_creates_nothing() {
    let e = setup().await;
    let before = e.state.db.list_kwants(&SpaceId::default_space()).await.unwrap().len();
    let token = turn(&e, "t-ev").await;

    // No evidence, an unknown basis, thin specialist evidence, too few repeated requests: refused
    let mut none = specialist("Chef", "Recipe planner");
    none.as_object_mut().unwrap().remove("evidence");
    let text = refused(&e, &token, none).await;
    assert!(text.contains("Nothing was proposed"), "{text}");
    for evidence in [
        json!({}),
        json!({"basis": "vibes"}),
        json!({"basis": "specialist", "needs": [], "gap": "I have no standing instructions for recipes."}),
        json!({"basis": "specialist", "needs": ["instructions"], "gap": "short"}),
        json!({"basis": "specialist", "needs": ["a pony"], "gap": "I have no standing instructions for recipes."}),
        json!({"basis": "repeated", "similar_requests": []}),
    ] {
        let mut args = specialist("Chef", "Recipe planner");
        args["evidence"] = evidence.clone();
        let text = refused(&e, &token, args).await;
        assert!(text.contains("Nothing was proposed"), "{evidence}: {text}");
    }
    // "Repeated" counts the person's own requests in this space, each once
    let a = person_message(&e, &e.general.id, "plan dinners").await;
    let b = person_message(&e, &e.general.id, "plan lunches").await;
    let mut args = specialist("Chef", "Recipe planner");
    args["evidence"] = json!({"basis": "repeated", "similar_requests": [a, b, a]});
    let text = refused(&e, &token, args.clone()).await;
    assert!(text.contains("at least 3"), "{text}");
    assert!(hires(&e, "spc_default").await.is_empty());

    // With evidence: a pending proposal and a card, and still no new bot
    let c = person_message(&e, &e.general.id, "plan breakfasts").await;
    args["evidence"] = json!({"basis": "repeated", "similar_requests": [a, b, c]});
    let text = ok(&e, &token, args).await;
    assert!(text.contains("Nothing is created") && text.contains("carry on"), "{text}");
    assert_eq!(e.state.db.list_kwants(&SpaceId::default_space()).await.unwrap().len(), before);
    assert!(bot_named(&e, "spc_default", "Chef").await.is_none());
    let h = latest(&e).await;
    assert_eq!(h["status"], "pending");
    assert_eq!(h["turn_id"], "t-ev");
    assert_eq!(h["kwant_id"], json!(e.bot.id));
    let (m, card) = card_of(&e, &h).await;
    assert_eq!(m.sender_id, e.bot.name);
    assert_eq!(card["kind"], "hire_proposal");
    assert_eq!(card["choices"], json!(["deny", "accept_once", "always_accept"]));
    assert_eq!(card["evidence"]["similar_requests"].as_array().unwrap().len(), 3);
    assert_eq!(card["team"]["name"], "helpers", "defaults to the proposer's team");
    assert_eq!(card["can_undo"], false);

    // One proposal per turn
    let text = refused(&e, &token, specialist("Taxman", "Tax advisor")).await;
    assert!(text.contains("one per turn"), "{text}");
    // Keys and existing kinds of bots are refused
    let token = turn(&e, "t-ev2").await;
    let mut secret = specialist("Taxman", "Tax advisor");
    secret["env"] = json!({"API_KEY": "x"});
    assert!(refused(&e, &token, secret).await.contains("no keys"));
    let text = refused(&e, &token, specialist("Planner", "Recipe planner")).await;
    assert!(text.contains("already waiting"), "{text}");
    let text = refused(&e, &token, specialist("Analyst2", "Research Analyst")).await;
    assert!(text.contains("already does this kind of work"), "{text}");
}

#[tokio::test]
async fn only_the_person_decides_and_accept_once_creates_the_bot_in_the_team() {
    let e = setup().await;
    let token = turn(&e, "t-acc").await;
    ok(&e, &token, specialist("Chef", "Recipe planner")).await;
    let h = latest(&e).await;
    let id = h["id"].as_str().unwrap();

    // A bot's turn token can't decide, set the policy, or deny
    for (method, uri, body) in [
        ("POST", format!("/api/hires/{id}/accept"), json!({})),
        ("POST", format!("/api/hires/{id}/accept"), json!({"always": true})),
        ("POST", format!("/api/hires/{id}/deny"), json!({})),
        ("PUT", "/api/spaces/spc_default/hire-policy".to_string(), json!({"policy": "auto"})),
    ] {
        let (status, v) = call(&e.app, method, &uri, Some(&token), Some(body)).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{uri}: {v}");
    }
    assert!(bot_named(&e, "spc_default", "Chef").await.is_none());
    assert_eq!(latest(&e).await["status"], "pending");
    // ... and a bot can read the policy
    let (text, err) = tool(&e, &token, "hire_status", json!({})).await;
    assert!(!err && text.contains("ask the person each time") && text.contains("Chef"), "{text}");

    // Accept once
    let (status, v) = call(&e.app, "POST", &format!("/api/hires/{id}/accept"), None, Some(json!({}))).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    assert_eq!(v["status"], "accepted");
    let chef = bot_named(&e, "spc_default", "Chef").await.expect("Chef was created");
    assert_eq!(chef.title, "Recipe planner");
    assert_eq!(v["hired_kwant_id"], json!(chef.id));
    let team = e.state.db.get_team_by_name(&SpaceId::default_space(), "helpers").await.unwrap().unwrap();
    assert!(team.member_kwants.contains(&chef.id), "joined the team");
    let team_channel = e.state.db.list_channels(&SpaceId::default_space()).await.unwrap().into_iter().find(|c| c.name == "team-helpers");
    if let Some(c) = team_channel {
        assert!(c.member_kwants.contains(&chef.id), "joined the team's channel");
    }
    let (m, card) = card_of(&e, &h).await;
    assert_eq!(card["status"], "accepted");
    assert_eq!(card["can_undo"], true);
    assert_eq!(card["choices"], json!([]));
    assert!(m.text.starts_with("Hired Chef"), "{}", m.text);
    // Deciding twice: conflict
    let (status, _) = call(&e.app, "POST", &format!("/api/hires/{id}/deny"), None, None).await;
    assert_eq!(status, StatusCode::CONFLICT);

    // Accept once doesn't change the policy: the next proposal asks again
    let (_, p) = call(&e.app, "GET", "/api/spaces/spc_default/hire-policy", None, None).await;
    assert_eq!(p["policy"], "ask");
    let token = turn(&e, "t-acc2").await;
    ok(&e, &token, specialist("Taxman", "Tax advisor")).await;
    assert_eq!(latest(&e).await["status"], "pending");
    assert!(bot_named(&e, "spc_default", "Taxman").await.is_none());

    // Undo through the bot action removes the hired bot and the card says so
    let action = card["action_id"].as_str().unwrap();
    let (status, v) = call(&e.app, "POST", &format!("/api/bot-actions/{action}/undo"), Some(e.state.api_token.reveal()), None).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    assert!(bot_named(&e, "spc_default", "Chef").await.is_none());
    let team = e.state.db.get_team_by_name(&SpaceId::default_space(), "helpers").await.unwrap().unwrap();
    assert!(!team.member_kwants.contains(&chef.id));
    let (m, card) = card_of(&e, &h).await;
    assert_eq!(card["status"], "undone");
    assert_eq!(card["can_undo"], false);
    assert!(m.text.starts_with("Hire undone"), "{}", m.text);
}

#[tokio::test]
async fn always_accept_hires_at_once_with_undo_up_to_the_daily_cap() {
    let e = setup().await;
    let token = turn(&e, "t-al0").await;
    ok(&e, &token, specialist("Chef", "Recipe planner")).await;
    let id = latest(&e).await["id"].as_str().unwrap().to_string();
    let (status, v) = call(&e.app, "POST", &format!("/api/hires/{id}/accept"), None, Some(json!({"always": true}))).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    assert_eq!(v["card"]["policy"], "auto");
    let (_, p) = call(&e.app, "GET", "/api/spaces/spc_default/hire-policy", None, None).await;
    assert_eq!(p["policy"], "auto");
    assert_eq!(p["auto_hires_last_24h"], 0, "the person's own accept isn't automatic");

    // The next three are hired at once, each with an Undo card
    for (i, (name, role)) in [("Taxman", "Tax advisor"), ("Coach", "Fitness coach"), ("Gardener", "Garden designer")].iter().enumerate() {
        let token = turn(&e, &format!("t-al{}", i + 1)).await;
        let text = ok(&e, &token, specialist(name, role)).await;
        assert!(text.contains("Hired") && text.contains("always accept"), "{text}");
        let h = latest(&e).await;
        assert_eq!(h["status"], "auto_accepted");
        assert!(bot_named(&e, "spc_default", name).await.is_some(), "{name} created");
        let (m, card) = card_of(&e, &h).await;
        assert_eq!(card["can_undo"], true);
        assert_eq!(card["auto"], true);
        assert!(m.text.contains("always accept"), "{}", m.text);
    }
    // The fourth in 24 hours asks instead
    let token = turn(&e, "t-al4").await;
    let text = ok(&e, &token, specialist("Painter", "Portrait painter")).await;
    assert!(text.contains("Nothing is created"), "{text}");
    let h = latest(&e).await;
    assert_eq!(h["status"], "pending");
    assert!(bot_named(&e, "spc_default", "Painter").await.is_none());
    let (_, card) = card_of(&e, &h).await;
    assert!(card["note"].as_str().unwrap_or("").contains("already hired automatically"), "{card}");
    let (_, p) = call(&e.app, "GET", "/api/spaces/spc_default/hire-policy", None, None).await;
    assert_eq!(p["auto_hires_last_24h"], 3);

    // Undo an automatic hire
    let auto = hires(&e, "spc_default").await.into_iter().find(|h| h["name"] == "Coach").unwrap();
    let action = auto["action_id"].as_str().unwrap();
    let (status, v) = call(&e.app, "POST", &format!("/api/bot-actions/{action}/undo"), Some(e.state.api_token.reveal()), None).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    assert!(bot_named(&e, "spc_default", "Coach").await.is_none());

    // The person turns it back to asking
    let (status, p) = call(&e.app, "PUT", "/api/spaces/spc_default/hire-policy", None, Some(json!({"policy": "ask"}))).await;
    assert_eq!(status, StatusCode::OK, "{p}");
    assert_eq!(p["policy"], "ask");
    let (status, _) = call(&e.app, "PUT", "/api/spaces/spc_default/hire-policy", None, Some(json!({"policy": "yolo"}))).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, _) = call(&e.app, "GET", "/api/spaces/spc_nope/hire-policy", None, None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn deny_is_remembered_in_its_space_only() {
    let e = setup().await;
    let token = turn(&e, "t-d1").await;
    ok(&e, &token, specialist("Chef", "Recipe planner")).await;
    let h = latest(&e).await;
    let (status, v) = call(&e.app, "POST", &format!("/api/hires/{}/deny", h["id"].as_str().unwrap()), None, None).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    assert_eq!(v["status"], "denied");
    assert!(bot_named(&e, "spc_default", "Chef").await.is_none());
    let (m, card) = card_of(&e, &h).await;
    assert!(m.text.starts_with("Not hired"), "{}", m.text);
    assert_eq!(card["choices"], json!([]));

    // The same kind of bot under another name is refused in this space, even with "always accept"
    let (_, _) = call(&e.app, "PUT", "/api/spaces/spc_default/hire-policy", None, Some(json!({"policy": "auto"}))).await;
    for (i, (name, role)) in [("Cook", "recipes planner"), ("Chef", "Kitchen helper"), ("Menu", "Weekly recipe planner")].iter().enumerate() {
        let token = turn(&e, &format!("t-d2{i}")).await;
        let text = refused(&e, &token, specialist(name, role)).await;
        assert!(text.contains("turned down"), "{name}: {text}");
    }
    // A different kind of bot is fine
    let token = turn(&e, "t-d3").await;
    ok(&e, &token, specialist("Taxman", "Tax advisor")).await;
    // When the person asks for one, it may be proposed again, but it asks: never automatic
    let token = turn(&e, "t-d4").await;
    let mut asked = specialist("Cook", "Recipe planner");
    asked["requested_by_person"] = json!(true);
    ok(&e, &token, asked).await;
    let h = latest(&e).await;
    assert_eq!(h["status"], "pending");
    assert!(bot_named(&e, "spc_default", "Cook").await.is_none());

    // Another space doesn't inherit the denial
    let (status, space) = call(&e.app, "POST", "/api/spaces", None, Some(json!({"name": "Home"}))).await;
    assert_eq!(status, StatusCode::CREATED, "{space}");
    let sid = space["id"].as_str().unwrap();
    let (status, other) = call(&e.app, "POST", &format!("/api/kwants?space={sid}"), None, Some(json!({"name": "Helper", "title": "Generalist",
        "persona_prompt": "x", "avatar_sprite": "default", "driver_type": "api", "preferred_model": "auto"}))).await;
    assert_eq!(status, StatusCode::OK, "{other}");
    let other = e.state.db.get_kwant(other["id"].as_str().unwrap()).await.unwrap().unwrap();
    let home_general = e.state.db.list_channels(&SpaceId::new(sid)).await.unwrap().into_iter().find(|c| c.name == "general").unwrap();
    let token = turn_of(&e, &other, &home_general.id, "t-home").await;
    ok(&e, &token, specialist("Chef", "Recipe planner")).await;
    let home = hires(&e, sid).await;
    assert_eq!(home.len(), 1);
    assert_eq!(home[0]["status"], "pending", "Home's policy is its own: ask");
    let (_, p) = call(&e.app, "GET", &format!("/api/spaces/{sid}/hire-policy"), None, None).await;
    assert_eq!(p["denied"], json!([]));
    // A team from another space is refused
    let token = turn_of(&e, &other, &home_general.id, "t-home2").await;
    let mut cross = specialist("Taxman", "Tax advisor");
    cross["team"] = json!(e.state.db.get_team_by_name(&SpaceId::default_space(), "helpers").await.unwrap().unwrap().id);
    assert!(refused(&e, &token, cross).await.contains("another space"));

    // The person clears the denials: the kind can be proposed again
    let (status, p) = call(&e.app, "PUT", "/api/spaces/spc_default/hire-policy", None, Some(json!({"policy": "ask", "clear_denials": true}))).await;
    assert_eq!(status, StatusCode::OK, "{p}");
    assert_eq!(p["denied"], json!([]));
}

#[tokio::test]
async fn the_policy_and_decisions_appear_in_the_next_turn() {
    let e = setup().await;
    let ctx = next_turn_context(&e).await;
    assert!(ctx.contains("[Hiring new bots in this space]") && ctx.contains("ask the person each time"), "{ctx}");
    assert!(ctx.contains("yourself first"), "{ctx}");

    let token = turn(&e, "t-c1").await;
    ok(&e, &token, specialist("Chef", "Recipe planner")).await;
    let ctx = next_turn_context(&e).await;
    assert!(ctx.contains("Chef (Recipe planner): waiting for the person"), "{ctx}");

    let id = latest(&e).await["id"].as_str().unwrap().to_string();
    call(&e.app, "POST", &format!("/api/hires/{id}/deny"), None, None).await;
    let token = turn(&e, "t-c2").await;
    ok(&e, &token, specialist("Taxman", "Tax advisor")).await;
    let id = latest(&e).await["id"].as_str().unwrap().to_string();
    call(&e.app, "POST", &format!("/api/hires/{id}/accept"), None, Some(json!({"always": true}))).await;

    let ctx = next_turn_context(&e).await;
    assert!(ctx.contains("always accept"), "{ctx}");
    assert!(ctx.contains("3 of 3 automatic hires left"), "{ctx}");
    assert!(ctx.contains("Chef (Recipe planner): DENIED") && ctx.contains("unless the person asks"), "{ctx}");
    assert!(ctx.contains("Taxman (Tax advisor): hired (the person accepted once)"), "{ctx}");

    // Another space's bots see none of it
    let (_, space) = call(&e.app, "POST", "/api/spaces", None, Some(json!({"name": "Home"}))).await;
    let sid = space["id"].as_str().unwrap();
    let (_, other) = call(&e.app, "POST", &format!("/api/kwants?space={sid}"), None, Some(json!({"name": "Helper", "title": "Generalist",
        "persona_prompt": "x", "avatar_sprite": "default", "driver_type": "api", "preferred_model": "auto"}))).await;
    let other = e.state.db.get_kwant(other["id"].as_str().unwrap()).await.unwrap().unwrap();
    let ctx = continuity::prompt_block(&e.state, &other, None, None, true).await;
    assert!(ctx.contains("ask the person each time") && !ctx.contains("Chef") && !ctx.contains("Taxman"), "{ctx}");
}

fn team_of_three(team: &str) -> Value {
    let mut v = specialist("Quant", "Trading lead");
    v["requested_by_person"] = json!(true);
    v["members"] = json!([
        {"name": "Gopher", "role": "Go strategy developer", "instructions": "You write Go trading strategies with tests."},
        {"name": "Tester", "role": "Backtest reviewer", "instructions": "You check backtests.", "model": "claude"},
    ]);
    v["new_team"] = json!({"name": team, "lead": "Quant"});
    v
}

#[tokio::test]
async fn a_team_is_one_proposal_on_one_card() {
    let e = setup().await;
    let space = SpaceId::default_space();
    let before = e.state.db.list_kwants(&space).await.unwrap().len();

    // Bad teams are refused whole: duplicate names, a lead who isn't in it, too many bots
    let token = turn(&e, "t-team0").await;
    let mut dup = team_of_three("trading");
    dup["members"][1]["name"] = json!("gopher");
    assert!(refused(&e, &token, dup).await.contains("two bots"));
    let mut lead = team_of_three("trading");
    lead["new_team"]["lead"] = json!("Nobody");
    assert!(refused(&e, &token, lead).await.contains("must be one of the bots"));
    let mut big = team_of_three("trading");
    big["members"] = json!((0..6).map(|i| json!({"name": format!("B{i}"), "role": format!("Role{i} x{i}"), "instructions": "x"})).collect::<Vec<_>>());
    assert!(refused(&e, &token, big).await.contains("at most 6"));
    assert_eq!(e.state.db.list_kwants(&space).await.unwrap().len(), before, "nothing created");

    // One proposal holds the whole team; nothing exists until the person approves
    let text = ok(&e, &token, team_of_three("trading")).await;
    assert!(text.contains("a team of 3") && text.contains("Nothing is created"), "{text}");
    let h = latest(&e).await;
    let id = h["id"].as_str().unwrap().to_string();
    let (m, card) = card_of(&e, &h).await;
    assert!(m.text.contains("a team of 3 (new team trading)") && m.text.contains("Approve all"), "{}", m.text);
    let names: Vec<&str> = card["members"].as_array().unwrap().iter().map(|m| m["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["Quant", "Gopher", "Tester"], "first is the top-level bot");
    assert_eq!(card["members"][2]["model"], "claude");
    assert_eq!(card["new_team"], json!({"name": "trading", "lead": "Quant"}));
    assert_eq!(card["choices"], json!(["deny", "accept_once"]));
    assert_eq!(card["hired_kwant_ids"], json!([]));
    assert!(bot_named(&e, "spc_default", "Gopher").await.is_none());

    // Approve all: every bot, the team with its lead, and its channel
    let (status, v) = call(&e.app, "POST", &format!("/api/hires/{id}/accept"), None, Some(json!({}))).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    let mut ids = Vec::new();
    for n in ["Quant", "Gopher", "Tester"] {
        ids.push(bot_named(&e, "spc_default", n).await.unwrap_or_else(|| panic!("{n} was created")).id);
    }
    assert_eq!(v["card"]["hired_kwant_ids"], json!(ids));
    let team = e.state.db.get_team_by_name(&space, "trading").await.unwrap().expect("team created");
    assert_eq!(team.lead_kwant_id, ids[0]);
    assert_eq!(serde_json::from_str::<Vec<String>>(&team.member_kwants).unwrap(), ids);
    let channel = e.state.db.list_channels(&space).await.unwrap().into_iter().find(|c| c.name == "team-trading").expect("its channel");
    assert_eq!(channel.lead_kwant_id, ids[0]);
    let (m, card) = card_of(&e, &h).await;
    assert!(m.text.starts_with("Hired a team of 3"), "{}", m.text);
    assert_eq!(card["can_undo"], true);

    // Undo removes the whole team: bots, team and channel
    let action = card["action_id"].as_str().unwrap();
    let (status, v) = call(&e.app, "POST", &format!("/api/bot-actions/{action}/undo"), Some(e.state.api_token.reveal()), None).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    for n in ["Quant", "Gopher", "Tester"] {
        assert!(bot_named(&e, "spc_default", n).await.is_none(), "{n} removed");
    }
    assert!(e.state.db.get_team_by_name(&space, "trading").await.unwrap().is_none());
    assert!(!e.state.db.list_channels(&space).await.unwrap().iter().any(|c| c.name == "team-trading"));
    assert_eq!(card_of(&e, &h).await.1["status"], "undone");

    // Even with "always accept", a team asks on its card
    e.state.db.set_hire_policy(&space, "auto", false).await.unwrap();
    let token = turn(&e, "t-team1").await;
    ok(&e, &token, team_of_three("desk")).await;
    let h = latest(&e).await;
    assert_eq!(h["status"], "pending");
    assert!(card_of(&e, &h).await.1["note"].as_str().unwrap_or("").contains("always asks"));
    // Deny: nothing created
    let (status, _) = call(&e.app, "POST", &format!("/api/hires/{}/deny", h["id"].as_str().unwrap()), None, None).await;
    assert_eq!(status, StatusCode::OK);
    assert!(bot_named(&e, "spc_default", "Gopher").await.is_none());
    assert_eq!(e.state.db.list_kwants(&space).await.unwrap().len(), before);
}

/// A made team, approved: (its hire card's Undo action, the bots it made with the lead first,
/// the team's id, its channel's id).
async fn approved_team(e: &Env, team: &str, turn_id: &str) -> (String, Vec<String>, String, String) {
    let token = turn(e, turn_id).await;
    ok(e, &token, team_of_three(team)).await;
    let h = latest(e).await;
    let (status, v) = call(&e.app, "POST", &format!("/api/hires/{}/accept", h["id"].as_str().unwrap()), None, Some(json!({}))).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    let ids: Vec<String> = serde_json::from_value(v["card"]["hired_kwant_ids"].clone()).unwrap();
    let space = SpaceId::default_space();
    let made = e.state.db.get_team_by_name(&space, team).await.unwrap().expect("team created");
    assert_eq!(made.lead_kwant_id, ids[0], "Quant leads it");
    let channel = e.state.db.team_channel(&space, team).await.unwrap().expect("its channel");
    let action = card_of(e, &h).await.1["action_id"].as_str().unwrap().to_string();
    (action, ids, made.id, channel)
}

async fn undo(e: &Env, action: &str) -> (StatusCode, Value) {
    call(&e.app, "POST", &format!("/api/bot-actions/{action}/undo"), Some(e.state.api_token.reveal()), None).await
}

/// The Undo was refused in plain words and removed nothing: every bot, the team and its channel.
async fn refused_whole(e: &Env, (status, v): (StatusCode, Value), why: &str, ids: &[String], team: &str, channel: &str) {
    assert_eq!(status, StatusCode::CONFLICT, "{v}");
    assert_eq!(v["error"].as_str().unwrap_or(""), why, "{v}");
    for id in ids {
        assert!(e.state.db.get_kwant(id).await.unwrap().is_some(), "bot {id} is still there");
    }
    assert!(e.state.db.get_team(team).await.unwrap().is_some(), "the team is still there");
    let space = SpaceId::default_space();
    assert!(e.state.db.list_channels(&space).await.unwrap().iter().any(|c| c.id == channel), "its channel is still there");
}

#[tokio::test]
async fn undo_of_a_made_team_keeps_a_lead_with_hand_offs() {
    let e = setup().await;
    let (action, ids, team, channel) = approved_team(&e, "trading", "t-busy1").await;
    // Quant, the made team's lead, already handed work to a bot outside the team; it is queued
    let new = kwnt::db::threads::NewDelegation {
        lead_kwant_id: ids[0].clone(),
        specialist_kwant_id: e.bot.id.clone(),
        origin_channel_id: Some(channel.clone()),
        origin_kwant_id: Some(ids[0].clone()),
        origin_thread_id: None,
        team_id: None,
        task: "Check the weekly fills against the broker statement".into(),
        title: "Weekly fills".into(),
        continue_lead: true,
        depth: 1,
        follow_up_at: None,
    };
    let (_, d) = e.state.db.create_delegation(&new).await.unwrap();

    refused_whole(&e, undo(&e, &action).await, "Quant can't be removed: it already has delegated work", &ids, &team, &channel).await;
    assert!(e.state.db.get_delegation(&d.id).await.unwrap().is_some(), "the hand-off keeps its lead");
}

#[tokio::test]
async fn undo_of_a_made_team_keeps_a_lead_with_threads() {
    let e = setup().await;
    let (action, ids, team, channel) = approved_team(&e, "trading", "t-busy2").await;
    let thread = e.state.db.create_thread(&ids[0], "Spread ideas for March", "chat", None, "user").await.unwrap();

    refused_whole(&e, undo(&e, &action).await, "Quant can't be removed: it already has threads", &ids, &team, &channel).await;
    assert!(e.state.db.get_thread(&thread.id).await.unwrap().is_some());
}

#[tokio::test]
async fn undo_of_a_made_team_keeps_a_lead_that_leads_another_team() {
    let e = setup().await;
    let (action, ids, team, channel) = approved_team(&e, "trading", "t-busy3").await;
    let space = SpaceId::default_space();
    let other = kwnt::db::models::NewTeam {
        name: "research".into(),
        description: None,
        icon: None,
        lead_kwant_id: ids[0].clone(),
        member_kwants: vec![ids[0].clone(), e.bot.id.clone()],
        workspace_path: None,
        repo_url: None,
    };
    let other = e.state.db.create_team(&space, &other).await.unwrap();

    refused_whole(&e, undo(&e, &action).await, "Quant can't be removed: it leads a channel", &ids, &team, &channel).await;
    assert_eq!(e.state.db.get_team(&other.id).await.unwrap().expect("the other team").lead_kwant_id, ids[0]);
}

#[tokio::test]
async fn undo_of_a_clean_made_team_still_removes_it_all() {
    let e = setup().await;
    let (action, ids, team, channel) = approved_team(&e, "trading", "t-busy4").await;

    let (status, v) = undo(&e, &action).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    for id in &ids {
        assert!(e.state.db.get_kwant(id).await.unwrap().is_none(), "bot {id} removed");
    }
    assert!(e.state.db.get_team(&team).await.unwrap().is_none());
    let space = SpaceId::default_space();
    assert!(!e.state.db.list_channels(&space).await.unwrap().iter().any(|c| c.id == channel));
}

#[tokio::test]
async fn bot_create_obeys_the_hire_policy_and_turned_down_kinds() {
    let e = setup().await;
    let token = turn(&e, "t-bc1").await;
    let create = |name: &str, role: &str, requested: bool| {
        json!({"name": name, "title": role, "instructions": format!("You are {name}."), "requested_by_person": requested})
    };

    // A bot the person didn't ask for goes through propose_hire, not bot_create
    for args in [create("Gardener", "Garden helper", false), json!({"name": "Gardener", "title": "Garden helper", "instructions": "x"})] {
        let (text, err) = tool(&e, &token, "bot_create", args).await;
        assert!(err && text.contains("propose_hire"), "{text}");
    }
    assert!(bot_named(&e, "spc_default", "Gardener").await.is_none());

    // A kind of bot already waiting for the person can't be created around the card
    ok(&e, &token, specialist("Chef", "Recipe planner")).await;
    let (text, err) = tool(&e, &token, "bot_create", create("Cook", "recipes planner", true)).await;
    assert!(err && text.contains("already waiting"), "{text}");
    assert!(bot_named(&e, "spc_default", "Cook").await.is_none());

    // A turned-down kind stays out of bot_create, even with "always accept"; it goes back on a card
    let h = latest(&e).await;
    let (status, _) = call(&e.app, "POST", &format!("/api/hires/{}/deny", h["id"].as_str().unwrap()), None, None).await;
    assert_eq!(status, StatusCode::OK);
    let (_, _) = call(&e.app, "PUT", "/api/spaces/spc_default/hire-policy", None, Some(json!({"policy": "auto"}))).await;
    for (name, role) in [("Menu", "Weekly recipe planner"), ("Chef", "Kitchen helper")] {
        let (text, err) = tool(&e, &token, "bot_create", create(name, role, true)).await;
        assert!(err && text.contains("turned down") && text.contains("propose_hire"), "{name}: {text}");
        assert!(bot_named(&e, "spc_default", name).await.is_none(), "{name}");
    }

    // What the person asked for, of a new kind, is created at once
    let (text, err) = tool(&e, &token, "bot_create", create("Gardener", "Garden helper", true)).await;
    assert!(!err, "{text}");
    assert!(bot_named(&e, "spc_default", "Gardener").await.is_some());
}

/// `requested_by_person` is only the bot's word, so bots it makes share the daily cap with
/// "always accept"; past it, the person confirms the next bot on a card.
#[tokio::test]
async fn bot_create_counts_against_the_daily_auto_hire_cap() {
    let e = setup().await;
    let create = |name: &str, role: &str| {
        json!({"name": name, "title": role, "instructions": format!("You are {name}."), "requested_by_person": true})
    };
    for (i, (name, role)) in [("Taxman", "Tax advisor"), ("Coach", "Fitness coach"), ("Gardener", "Garden designer")].iter().enumerate() {
        let token = turn(&e, &format!("t-cap{i}")).await;
        let (text, err) = tool(&e, &token, "bot_create", create(name, role)).await;
        assert!(!err, "{name}: {text}");
    }
    let (_, p) = call(&e.app, "GET", "/api/spaces/spc_default/hire-policy", None, None).await;
    assert_eq!(p["auto_hires_last_24h"], 3, "{p}");

    // The fourth in 24 hours isn't created; the bot is pointed at a card
    let token = turn(&e, "t-cap3").await;
    let (text, err) = tool(&e, &token, "bot_create", create("Painter", "Portrait painter")).await;
    assert!(err && text.contains("without a card") && text.contains("propose_hire"), "{text}");
    assert!(bot_named(&e, "spc_default", "Painter").await.is_none());

    // And "always accept" can't add more on top: its next hire asks the person too
    let (_, _) = call(&e.app, "PUT", "/api/spaces/spc_default/hire-policy", None, Some(json!({"policy": "auto"}))).await;
    let text = ok(&e, &token, specialist("Painter", "Portrait painter")).await;
    assert!(text.contains("Nothing is created"), "{text}");
    assert_eq!(latest(&e).await["status"], "pending");
}

/// Counting the day's automatic hires and making the bot are one step: bots creating bots at
/// the same moment, and "always accept" hiring alongside them, still stop at the daily cap.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn simultaneous_hires_cannot_pass_the_daily_cap() {
    let e = setup().await;
    let (_, _) = call(&e.app, "PUT", "/api/spaces/spc_default/hire-policy", None, Some(json!({"policy": "auto"}))).await;
    let roles = [
        ("Taxman", "Tax advisor"),
        ("Coach", "Fitness coach"),
        ("Gardener", "Garden designer"),
        ("Painter", "Portrait painter"),
        ("Baker", "Bread recipe planner"),
        ("Pilot", "Flight route planner"),
    ];
    let mut tokens = Vec::new();
    for i in 0..roles.len() {
        tokens.push(turn(&e, &format!("t-race{i}")).await);
    }
    let calls = roles.iter().zip(&tokens).enumerate().map(|(i, ((name, role), token))| {
        let e = &e;
        async move {
            if i % 2 == 0 {
                let args = json!({"name": name, "title": role, "instructions": format!("You are {name}."), "requested_by_person": true});
                tool(e, token, "bot_create", args).await;
            } else {
                tool(e, token, "propose_hire", specialist(name, role)).await;
            }
        }
    });
    futures::future::join_all(calls).await;
    let mut made = Vec::new();
    for (name, _) in roles {
        if bot_named(&e, "spc_default", name).await.is_some() {
            made.push(name);
        }
    }
    assert_eq!(made.len(), 3, "only 3 bots a day without the person: {made:?}");
    let (_, p) = call(&e.app, "GET", "/api/spaces/spc_default/hire-policy", None, None).await;
    assert_eq!(p["auto_hires_last_24h"], 3, "{p}");
}

// ---- Rigel QA probes for #1688 (tests only, never merge) ----

/// The lead has spoken in the team's channel (a chat reply): Undo keeps it, in the existing words.
#[tokio::test]
async fn rqa_undo_keeps_a_lead_that_spoke_in_its_team_channel() {
    let e = setup().await;
    let (action, ids, team, channel) = approved_team(&e, "trading", "t-rqa1").await;
    let m = NewMessage {
        channel_id: Some(channel.clone()),
        direct_kwant_id: None,
        sender_role: "kwant".into(),
        sender_id: "Quant".into(),
        text: "Morning. Fills look fine.".into(),
        reasoning_content: None,
        tool_calls: None,
        tokens_used: 0,
    };
    e.state.db.insert_message(&m).await.unwrap();
    refused_whole(&e, undo(&e, &action).await, "Quant can't be removed: it already has chat history", &ids, &team, &channel).await;
}

/// A member (not the lead) has a thread: refused naming the member, and the lead isn't removed either.
#[tokio::test]
async fn rqa_undo_keeps_everything_when_only_a_member_is_busy() {
    let e = setup().await;
    let (action, ids, team, channel) = approved_team(&e, "trading", "t-rqa2").await;
    e.state.db.create_thread(&ids[2], "Backtest review", "chat", None, "user").await.unwrap();
    refused_whole(&e, undo(&e, &action).await, "Tester can't be removed: it already has threads", &ids, &team, &channel).await;
}

/// Refused, then the thread goes away: a second Undo removes everything (the refusal left no half state).
#[tokio::test]
async fn rqa_undo_works_after_a_refusal_once_the_work_is_gone() {
    let e = setup().await;
    let (action, ids, team, channel) = approved_team(&e, "trading", "t-rqa3").await;
    let thread = e.state.db.create_thread(&ids[0], "Spread ideas", "chat", None, "user").await.unwrap();
    refused_whole(&e, undo(&e, &action).await, "Quant can't be removed: it already has threads", &ids, &team, &channel).await;
    assert!(e.state.db.delete_thread_with_messages(&thread.id).await.unwrap());
    let (status, v) = undo(&e, &action).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    for id in &ids {
        assert!(e.state.db.get_kwant(id).await.unwrap().is_none(), "bot {id} removed");
    }
    assert!(e.state.db.get_team(&team).await.unwrap().is_none());
    let space = SpaceId::default_space();
    assert!(!e.state.db.list_channels(&space).await.unwrap().iter().any(|c| c.id == channel));
}

/// The lead also leads a different CHANNEL (not a team): refused, and that channel keeps its lead.
#[tokio::test]
async fn rqa_undo_keeps_a_lead_that_leads_another_channel() {
    let e = setup().await;
    let (action, ids, team, channel) = approved_team(&e, "trading", "t-rqa4").await;
    let space = SpaceId::default_space();
    let other = e
        .state
        .db
        .create_channel(
            &space,
            &kwnt::db::models::NewChannel {
                name: "desk".into(),
                description: None,
                lead_kwant_id: ids[0].clone(),
                member_kwants: vec![ids[0].clone()],
                routing_mode: "auto".into(),
            },
        )
        .await
        .unwrap();
    refused_whole(&e, undo(&e, &action).await, "Quant can't be removed: it leads a channel", &ids, &team, &channel).await;
    assert!(e.state.db.list_channels(&space).await.unwrap().iter().any(|c| c.id == other.id));
}
