//! kg3b: the guide's own change tools (pocket_set, kit_set, team_create, pack_install,
//! pocket_start) and "yours" plan steps. Each tool applies with an Undo the person can use;
//! turning a kit off while guests are in waits for the person's confirm; a pocket app can't be
//! started while its kit is off; a model pick needs an engine already connected; a mixed plan
//! applies and Undo all reverts it; a yours step applies nothing, Undo all skips it, and only
//! the person marks it done.

use axum::{
    body::{to_bytes, Body},
    http::{Request, StatusCode},
    Router,
};
use kwnt::{
    broker::PermissionBroker,
    config::Config,
    db::{
        models::{Channel, Kwant, Message},
        spaces::SpaceId,
        Database,
    },
    router::LayaRouter,
    server::{
        continuity::{SelfScope, TurnOrigin},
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
    other: Kwant,
    general: Channel,
    _tmp: TempDir,
}

/// A space whose first bot is its guide (what kg4 does for Pip).
async fn setup() -> Env {
    let e = setup_without_guide().await;
    make_guide(&e, &e.bot).await;
    e
}

async fn setup_without_guide() -> Env {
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
    let e = Env { app: create_router(state.clone()), bot: kwants[0].clone(), other: kwants[1].clone(), general, state, _tmp: tmp };
    set_timezone(&e, "Europe/Berlin").await;
    e
}

async fn make_guide(e: &Env, bot: &Kwant) {
    let key = format!("guide:{}", SpaceId::default_space().as_str());
    e.state.db.set_setting(&key, &bot.id).await.unwrap();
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

fn rpc(method: &str, params: Value) -> Value {
    json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params})
}

async fn tool(e: &Env, token: &str, name: &str, args: Value) -> (String, bool) {
    let (status, v) = call(&e.app, "POST", "/api/mcp/self", Some(token), Some(rpc("tools/call", json!({"name": name, "arguments": args})))).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    (
        v["result"]["content"][0]["text"].as_str().unwrap_or("").to_string(),
        v["result"]["isError"].as_bool().unwrap_or(false),
    )
}

async fn ok(e: &Env, token: &str, name: &str, args: Value) -> String {
    let (text, err) = tool(e, token, name, args.clone()).await;
    assert!(!err, "{name} {args} failed: {text}");
    text
}

async fn refused(e: &Env, token: &str, name: &str, args: Value) -> String {
    let (text, err) = tool(e, token, name, args.clone()).await;
    assert!(err, "{name} {args} should be refused: {text}");
    text
}

async fn tool_names(e: &Env, token: &str) -> Vec<String> {
    let (status, v) = call(&e.app, "POST", "/api/mcp/self", Some(token), Some(rpc("tools/list", json!({})))).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    v["result"]["tools"].as_array().unwrap().iter().filter_map(|t| t["name"].as_str().map(String::from)).collect()
}

async fn turn_of(e: &Env, bot: &Kwant, turn_id: &str) -> String {
    let scope = SelfScope {
        kwant_id: bot.id.clone(),
        kwant_name: bot.name.clone(),
        origin: Some(TurnOrigin { channel_id: Some(e.general.id.clone()), ..Default::default() }),
        turn_id: Some(turn_id.into()),
        ..Default::default()
    };
    mcp_runtime::prepare_turn_with_self(&e.state, bot, Some(turn_id.into()), None, Some(scope)).await.unwrap().1
}

/// A turn of the guide bot in #general.
async fn turn(e: &Env, turn_id: &str) -> String {
    turn_of(e, &e.bot, turn_id).await
}

async fn set_timezone(e: &Env, tz: &str) {
    let (status, v) = call(&e.app, "POST", "/api/settings", None, Some(json!({"timezone": tz}))).await;
    assert_eq!(status, StatusCode::OK, "{v}");
}

async fn actions(e: &Env) -> Vec<Value> {
    let (status, v) = call(&e.app, "GET", "/api/bot-actions", None, None).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    v.as_array().unwrap().clone()
}

async fn messages(e: &Env) -> Vec<Message> {
    e.state.db.list_messages(&e.general.id, 200).await.unwrap()
}

fn meta(m: &Message) -> Value {
    m.meta.as_deref().map(|s| serde_json::from_str(s).unwrap()).unwrap_or(Value::Null)
}

async fn plan_cards(e: &Env) -> Vec<Message> {
    messages(e).await.into_iter().filter(|m| meta(m)["kind"] == "bot_plan").collect()
}

/// Proposes `steps` and returns the plan's id.
async fn propose(e: &Env, token: &str, summary: &str, steps: Value) -> String {
    let text = ok(e, token, "plan_propose", json!({"summary": summary, "steps": steps})).await;
    let id = text.split("plan [").nth(1).and_then(|s| s.split(']').next()).unwrap_or_else(|| panic!("no plan id: {text}"));
    id.to_string()
}

async fn person(e: &Env, method: &str, uri: &str) -> (StatusCode, Value) {
    call(&e.app, method, uri, Some(e.state.api_token.reveal()), None).await
}

async fn plan(e: &Env, id: &str) -> Value {
    let (status, v) = call(&e.app, "GET", &format!("/api/bot-plans/{id}"), None, None).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    v
}

async fn bot_named(e: &Env, name: &str) -> Option<Kwant> {
    e.state.db.list_kwants(&SpaceId::default_space()).await.unwrap().into_iter().find(|k| k.name == name)
}

async fn setting(e: &Env, key: &str) -> Option<String> {
    let (_, s) = call(&e.app, "GET", "/api/settings", None, None).await;
    s[key].as_str().filter(|v| !v.is_empty()).map(String::from)
}


async fn pocket_apps(e: &Env) -> String {
    kwnt::pocket::stored_setting(&e.state.db).await
}

async fn desk_on(e: &Env) -> bool {
    kwnt::pocket::enabled_for(&e.state.db, "desk").await
}

async fn set_pocket_apps(e: &Env, v: &str) {
    e.state.db.set_setting("pocket_apps", v).await.unwrap();
}

async fn teams(e: &Env) -> Vec<String> {
    e.state.db.list_teams(&SpaceId::default_space()).await.unwrap().into_iter().map(|t| t.name).collect()
}

async fn open_desks(e: &Env) -> Vec<String> {
    e.state.db.pocket_codes_open_of_kit("desk").await.unwrap()
}

/// The newest logged change named `action`.
async fn last(e: &Env, action: &str) -> Value {
    actions(e).await.into_iter().find(|a| a["action"] == action).unwrap_or_else(|| panic!("no {action} row"))
}

async fn undo(e: &Env, id: &str) -> (StatusCode, Value) {
    person(e, "POST", &format!("/api/bot-actions/{id}/undo")).await
}

/// A desk that takes bookings, so guests can join it.
fn haircut() -> Value {
    json!({"mode": "booking", "title": "Book a haircut", "what": "30-minute haircut",
        "fill": {"days": ["tue", "wed", "thu", "fri", "sat"], "from": "10:00", "to": "18:00", "minutes": 30, "seats": 1, "weeks": 2}})
}

fn code_in(text: &str) -> String {
    text.split("Front desk [").nth(1).and_then(|s| s.split(']').next()).unwrap_or_else(|| panic!("no desk code: {text}")).to_string()
}

async fn join(e: &Env, code: &str, name: &str) {
    let req = serde_json::from_value(json!({"name": name, "pin": "4821"})).unwrap();
    kwnt::pocket::join(&e.state, code, req).await.unwrap_or_else(|err| panic!("{name} joins: {}", err.message));
}

const GUIDE_TOOLS: [&str; 5] = ["pocket_set", "kit_set", "team_create", "pack_install", "pocket_start"];

#[tokio::test]
async fn only_the_guide_is_offered_the_new_tools_and_only_the_guide_can_call_them() {
    let e = setup().await;
    let guide = turn(&e, "t-offer-guide").await;
    let names = tool_names(&e, &guide).await;
    for t in GUIDE_TOOLS {
        assert!(names.iter().any(|n| n == t), "the guide is offered {t}: {names:?}");
    }
    let other = turn_of(&e, &e.other, "t-offer-other").await;
    let names = tool_names(&e, &other).await;
    for t in GUIDE_TOOLS {
        assert!(!names.iter().any(|n| n == t), "{} isn't offered {t}", e.other.name);
    }
    let text = refused(&e, &other, "pocket_set", json!({"on": false})).await;
    assert!(text.contains("Unknown tool"), "{text}");
    assert_eq!(pocket_apps(&e).await, "on");
}

#[tokio::test]
async fn pocket_set_and_kit_set_apply_and_undo_back_to_the_value_before() {
    let e = setup().await;
    set_pocket_apps(&e, "on").await;
    let token = turn(&e, "t-switches").await;

    ok(&e, &token, "pocket_set", json!({"on": false})).await;
    assert_eq!(pocket_apps(&e).await, "off");
    let row = last(&e, "pocket_set").await;
    assert_eq!(row["status"], "applied", "{row}");
    let (status, v) = undo(&e, row["id"].as_str().unwrap()).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    assert_eq!(pocket_apps(&e).await, "on");

    let token = turn(&e, "t-switches-2").await;
    ok(&e, &token, "kit_set", json!({"kit": "desk", "on": false})).await;
    assert!(!desk_on(&e).await);
    assert!(kwnt::pocket::enabled_for(&e.state.db, "santa").await, "only the desk kit went off");
    let text = refused(&e, &token, "kit_set", json!({"kit": "desk", "on": false})).await;
    assert!(text.contains("already off"), "{text}");
    let row = last(&e, "kit_set").await;
    let (status, v) = undo(&e, row["id"].as_str().unwrap()).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    assert_eq!(pocket_apps(&e).await, "on");

    // A switch changed since keeps its new value
    let token = turn(&e, "t-switches-3").await;
    ok(&e, &token, "kit_set", json!({"kit": "santa", "on": false})).await;
    let row = last(&e, "kit_set").await;
    set_pocket_apps(&e, "off").await;
    let (status, v) = undo(&e, row["id"].as_str().unwrap()).await;
    assert_eq!(status, StatusCode::CONFLICT, "{v}");
    assert_eq!(pocket_apps(&e).await, "off");
}

#[tokio::test]
async fn a_kit_off_with_guests_in_waits_for_the_persons_confirm() {
    let e = setup().await;
    set_pocket_apps(&e, "on").await;
    let token = turn(&e, "t-guests").await;
    let text = ok(&e, &token, "pocket_start", json!({"kit": "desk", "args": haircut()})).await;
    let code = code_in(&text);
    join(&e, &code, "Ann").await;

    let text = ok(&e, &token, "kit_set", json!({"kit": "desk", "on": false})).await;
    assert!(text.contains("Asked the person"), "{text}");
    assert!(desk_on(&e).await, "nothing changes before the person confirms");
    let row = last(&e, "kit_off").await;
    assert_eq!(row["status"], "pending", "{row}");
    let card = messages(&e).await.into_iter().map(|m| meta(&m)).find(|m| m["action_id"] == row["id"]).expect("its own card");
    assert_eq!(card["needs_confirmation"], true, "{card}");

    // Pocket apps off altogether waits the same way
    let text = ok(&e, &token, "pocket_set", json!({"on": false})).await;
    assert!(text.contains("Asked the person"), "{text}");
    assert_eq!(pocket_apps(&e).await, "on");

    // Undo of the start: a guest joined, so it stays open
    let start = last(&e, "pocket_start").await;
    let (status, v) = undo(&e, start["id"].as_str().unwrap()).await;
    assert_eq!(status, StatusCode::CONFLICT, "{v}");
    assert!(open_desks(&e).await.contains(&code));

    let (status, v) = person(&e, "POST", &format!("/api/bot-actions/{}/confirm", row["id"].as_str().unwrap())).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    assert!(!desk_on(&e).await, "confirmed: the desk kit is off");
    assert!(kwnt::pocket::enabled_for(&e.state.db, "santa").await);

    // In a plan, the same step is its own card, and Apply never does it
    let token = turn(&e, "t-guests-plan").await;
    set_pocket_apps(&e, "on").await;
    let id = propose(&e, &token, "Close up", json!([
        {"tool": "kit_set", "args": {"kit": "desk", "on": false}},
        {"tool": "channel_update", "args": {"channel": "general", "instructions": "Closed for today."}},
    ])).await;
    let p = plan(&e, &id).await;
    let step = p["steps"].as_array().unwrap().iter().find(|s| s["action"] == "kit_off").cloned().expect("the off step");
    assert_eq!(step["own_card"], true, "{p}");
    let (status, v) = person(&e, "POST", &format!("/api/bot-plans/{id}/apply")).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    assert!(desk_on(&e).await, "Apply doesn't turn the kit off");
}

#[tokio::test]
async fn pocket_start_is_refused_while_its_kit_is_off_and_undo_ends_it() {
    let e = setup().await;
    set_pocket_apps(&e, "quiz").await;
    let token = turn(&e, "t-start").await;
    let text = refused(&e, &token, "pocket_start", json!({"kit": "desk", "args": haircut()})).await;
    assert!(text.contains("is off, so nothing was started") && text.contains("Turn it on first"), "{text}");
    assert!(open_desks(&e).await.is_empty());

    ok(&e, &token, "kit_set", json!({"kit": "desk", "on": true})).await;
    let text = ok(&e, &token, "pocket_start", json!({"kit": "desk", "args": haircut()})).await;
    let code = code_in(&text);
    assert!(open_desks(&e).await.contains(&code));
    let row = last(&e, "pocket_start").await;
    assert_eq!(row["target_id"], code.as_str(), "{row}");
    let (status, v) = undo(&e, row["id"].as_str().unwrap()).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    assert!(!open_desks(&e).await.contains(&code), "Undo ended it");
}

#[tokio::test]
async fn team_create_applies_and_undoes_and_a_team_changed_since_stays() {
    let e = setup().await;
    let token = turn(&e, "t-team").await;
    let text = ok(&e, &token, "team_create", json!({"name": "Kitchen", "lead": e.other.name, "members": [e.bot.name]})).await;
    assert!(text.contains("Made the team Kitchen"), "{text}");
    assert!(teams(&e).await.contains(&"Kitchen".to_string()));
    let text = refused(&e, &token, "team_create", json!({"name": "kitchen", "lead": e.other.name})).await;
    assert!(text.contains("already a team called"), "{text}");
    let row = last(&e, "team_create").await;
    let (status, v) = undo(&e, row["id"].as_str().unwrap()).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    assert!(!teams(&e).await.contains(&"Kitchen".to_string()));

    // Renamed since: it stays, and the reply says why
    let token = turn(&e, "t-team-2").await;
    ok(&e, &token, "team_create", json!({"name": "Bakery", "lead": e.other.name})).await;
    let row = last(&e, "team_create").await;
    let id = row["target_id"].as_str().unwrap().to_string();
    let body = json!({"name": "Bread", "lead_kwant_id": e.other.id, "member_kwants": [e.other.id]});
    let (status, v) = call(&e.app, "PUT", &format!("/api/teams/{id}"), None, Some(body)).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    let (status, v) = undo(&e, row["id"].as_str().unwrap()).await;
    assert_eq!(status, StatusCode::CONFLICT, "{v}");
    assert!(v["error"].as_str().unwrap_or("").contains("renamed") && v["error"].as_str().unwrap_or("").contains("so it stays"), "{v}");
    assert!(teams(&e).await.contains(&"Bread".to_string()));
}

#[tokio::test]
async fn pack_install_applies_and_undoes_everything_it_made() {
    let e = setup().await;
    let before = teams(&e).await.len();
    let token = turn(&e, "t-pack").await;
    let text = refused(&e, &token, "pack_install", json!({"pack": "no-such-pack"})).await;
    assert!(text.contains("There is no pack"), "{text}");
    let text = ok(&e, &token, "pack_install", json!({"pack": "inbox", "names": {"Researcher": "Finder"}})).await;
    assert!(text.contains("Installed the"), "{text}");
    assert_eq!(teams(&e).await.len(), before + 1);
    assert!(bot_named(&e, "Finder").await.is_some());
    let row = last(&e, "pack_install").await;
    assert_eq!(row["status"], "applied", "{row}");
    assert!(actions(&e).await.iter().all(|a| a["action"] != "team_template"), "one change, one card");

    let (status, v) = undo(&e, row["id"].as_str().unwrap()).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    assert_eq!(teams(&e).await.len(), before);
    assert!(bot_named(&e, "Finder").await.is_none());
}

#[tokio::test]
async fn a_model_pick_on_an_engine_not_connected_is_refused() {
    let e = setup().await;
    let token = turn(&e, "t-model").await;
    let text = refused(&e, &token, "bot_update", json!({"bot": e.other.name, "model": "codex"})).await;
    assert!(text.contains("Connect Codex first in Settings › This space › Apps & accounts."), "{text}");
    let text = refused(&e, &token, "bot_create", json!({"name": "Scribe", "title": "Notes", "instructions": "Take notes.",
        "model": "grok", "requested_by_person": true})).await;
    assert!(text.contains("Connect Grok first in Settings › This space › Apps & accounts."), "{text}");
    assert!(bot_named(&e, "Scribe").await.is_none());
    // In a plan too: nothing is proposed
    let text = refused(&e, &token, "plan_propose", json!({"summary": "Switch models", "steps": [
        {"tool": "bot_update", "args": {"bot": e.other.name, "model": "claude"}},
    ]})).await;
    assert!(text.contains("Connect Claude first"), "{text}");
    // "auto" needs no account
    ok(&e, &token, "bot_update", json!({"bot": e.other.name, "model": "auto", "title": "Helper"})).await;
}

#[tokio::test]
async fn a_mixed_plan_applies_and_undo_all_reverts_it_but_not_the_persons_step() {
    let e = setup().await;
    set_pocket_apps(&e, "quiz").await;
    let teams_before = teams(&e).await;
    let token = turn(&e, "t-mixed").await;
    let id = propose(&e, &token, "Open a front desk with its own team", json!([
        {"tool": "kit_set", "args": {"kit": "desk", "on": true}},
        {"tool": "pocket_start", "args": {"kit": "desk", "args": haircut()}},
        {"tool": "team_create", "args": {"name": "Front office", "lead": e.other.name}},
        {"tool": "pack_install", "args": {"pack": "inbox", "names": {"Researcher": "Finder"}}},
        {"tool": "bot_update", "args": {"bot": "Finder", "title": "Inbox finder"}},
        {"tool": "settings_update", "args": {"settings": {"location": "Ljubljana"}}},
        {"tool": "yours", "args": {"need": "payment", "what": "Pay for the guesthouse's domain", "why": "Guests reach the desk there"}},
    ])).await;
    let p = plan(&e, &id).await;
    assert_eq!(p["total"], 6, "{p}");
    assert_eq!(p["yours_left"], 1, "{p}");
    assert!(!desk_on(&e).await && open_desks(&e).await.is_empty(), "nothing changes before Apply");

    let (status, v) = person(&e, "POST", &format!("/api/bot-plans/{id}/apply")).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    let p = plan(&e, &id).await;
    assert_eq!(p["done"], 6, "{p}");
    for s in p["steps"].as_array().unwrap() {
        if s["action"] == "yours" {
            assert_eq!(s["status"], "yours", "{s}");
            assert_eq!(s["can_undo"], false, "{s}");
        } else {
            assert_eq!(s["status"], "applied", "{s}");
        }
    }
    assert!(desk_on(&e).await);
    assert_eq!(open_desks(&e).await.len(), 1);
    assert!(teams(&e).await.contains(&"Front office".to_string()));
    assert_eq!(bot_named(&e, "Finder").await.unwrap().title, "Inbox finder");
    assert_eq!(setting(&e, "location").await.as_deref(), Some("Ljubljana"));

    let (status, v) = person(&e, "POST", &format!("/api/bot-plans/{id}/undo")).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    let p = plan(&e, &id).await;
    assert_eq!(p["status"], "undone", "{p}");
    for s in p["steps"].as_array().unwrap() {
        let want = if s["action"] == "yours" { "yours" } else { "undone" };
        assert_eq!(s["status"], want, "{s}");
    }
    assert!(!desk_on(&e).await);
    assert_eq!(pocket_apps(&e).await, "quiz");
    assert!(open_desks(&e).await.is_empty());
    assert_eq!(teams(&e).await, teams_before);
    assert!(bot_named(&e, "Finder").await.is_none());
    assert_eq!(setting(&e, "location").await, None);
}

#[tokio::test]
async fn a_yours_step_applies_nothing_undo_all_skips_it_and_only_the_person_marks_it_done() {
    let e = setup().await;
    let token = turn(&e, "t-yours").await;
    let text = refused(&e, &token, "plan_propose", json!({"summary": "Pay", "steps": [
        {"tool": "yours", "args": {"need": "wire_money", "what": "Send money", "why": "Because"}},
    ]})).await;
    assert!(text.contains("need is one of"), "{text}");
    let text = refused(&e, &token, "plan_propose", json!({"summary": "Pay", "steps": [
        {"tool": "stripe_checkout", "args": {}},
    ]})).await;
    assert!(text.contains("never spends"), "the never list is unchanged: {text}");
    // Only the person's steps: Apply would have nothing to do
    let text = refused(&e, &token, "plan_propose", json!({"summary": "Pay", "steps": [
        {"tool": "yours", "args": {"need": "payment", "what": "Pay the invoice", "why": "Only you can pay"}},
    ]})).await;
    assert!(text.contains("every step is the person's own"), "{text}");

    let id = propose(&e, &token, "Set up the helper and its key", json!([
        {"tool": "bot_update", "args": {"bot": e.other.name, "title": "Key keeper"}},
        {"tool": "yours", "args": {"need": "key", "what": "Add your Claude key", "why": "Bots need an engine to answer",
            "screen_id": "settings.accounts", "control_id": "anthropic_api"}},
    ])).await;
    let p = plan(&e, &id).await;
    let mine = p["steps"].as_array().unwrap().iter().find(|s| s["action"] == "yours").cloned().unwrap();
    assert_eq!(mine["status"], "yours", "{mine}");
    assert_eq!(mine["need"], "key");
    assert_eq!(mine["control_id"], "anthropic_api");
    let n = mine["step"].as_i64().unwrap();
    let done = format!("/api/bot-plans/{id}/steps/{n}/done");

    let (status, v) = person(&e, "POST", &format!("/api/bot-plans/{id}/apply")).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    let p = plan(&e, &id).await;
    assert_eq!(p["status"], "applied", "{p}");
    assert_eq!(p["yours_left"], 1, "Apply leaves it to the person: {p}");

    // Only the person marks it done
    for bearer in [token.as_str(), "made-up-token"] {
        let (status, _) = call(&e.app, "POST", &done, Some(bearer), None).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{bearer}");
    }
    assert_eq!(plan(&e, &id).await["yours_left"], 1);

    // Undo all skips it
    let (status, v) = person(&e, "POST", &format!("/api/bot-plans/{id}/undo")).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    let results = v["results"].as_array().unwrap();
    assert!(results.iter().all(|r| r["action"] != "yours"), "{v}");
    assert_eq!(bot_named(&e, &e.other.name).await.unwrap().title, e.other.title);

    let (status, v) = person(&e, "POST", &done).await;
    assert_eq!(status, StatusCode::CONFLICT, "an undone plan's step: {v}");

    // On a plan that is still applied, the person marks it done
    let token = turn(&e, "t-yours-2").await;
    let id = propose(&e, &token, "Sign in", json!([
        {"tool": "channel_update", "args": {"channel": "general", "instructions": "Be brief."}},
        {"tool": "yours", "args": {"need": "sign_in", "what": "Sign in to Codex", "why": "The coder runs on it"}},
    ])).await;
    let (status, v) = person(&e, "POST", &format!("/api/bot-plans/{id}/apply")).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    let (status, v) = person(&e, "POST", &format!("/api/bot-plans/{id}/steps/2/done")).await;
    assert_eq!(status, StatusCode::OK, "{v}");
    let mine = v["steps"].as_array().unwrap().iter().find(|s| s["action"] == "yours").cloned().unwrap();
    assert_eq!(mine["status"], "done", "{mine}");
    assert_eq!(mine["note"], format!("Done, by you. Nothing for {} to undo.", e.bot.name));
    assert_eq!(v["yours_left"], 0);
    let (status, _) = person(&e, "POST", &format!("/api/bot-plans/{id}/steps/2/done")).await;
    assert_eq!(status, StatusCode::CONFLICT);
    let (status, _) = person(&e, "POST", &format!("/api/bot-plans/{id}/steps/1/done")).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "step 1 isn't the person's");
    let cards = plan_cards(&e).await;
    assert!(cards.iter().any(|m| m.text.contains("(done, by you)")), "{:?}", cards.iter().map(|m| &m.text).collect::<Vec<_>>());
}
