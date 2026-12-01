//! kg3a: plans. The guide bot proposes several changes on one card (`plan_propose`); the person
//! taps Apply once and the safe steps run in order through the same tool code a bot's own call
//! uses, each ending as an ordinary `applied` row with Undo. Undo all puts them back newest
//! first. Deleting a bot, archiving the space and removing an account stay their own requests,
//! each with its own card, and Apply never does them. kg3b adds the guide's own tools as steps
//! and "yours" steps: what only the person can do (a key, a sign-in, a payment), which apply
//! nothing and which the person marks done. Contract: docs/bot-actions.md, "Plans".

use super::{
    action_json, and_list, arg, can_undo, capitalize, error, fail, read, refused_setting, undo_action, undo_blocked, Ctx, Mode, Planned,
    ToolResult, AGENT_TOOLS, APPROVALS, APPROVALS_MODE, AUTH, COMPUTER, ENGINES, MCP, SECRETS,
};
use crate::db::bot_actions::{BotAction, BotPlan, NewBotPlan, NewPlanStep, MAX_PLAN_STEPS};
use crate::db::models::{MessageExtra, NewMessage};
use crate::db::spaces::SpaceId;
use crate::drivers::events::RuntimeEvent;
use crate::server::continuity::{SelfScope, TurnOrigin};
use crate::server::AppState;
use axum::{
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use serde_json::{json, Value};

pub const PLAN_TOOL: &str = "plan_propose";

/// Steps Apply runs, in the order the bot gave them.
const SAFE: [&str; 18] = [
    "routine_create",
    "follow_up_create",
    "routine_update",
    "routine_pause",
    "routine_resume",
    "routine_delete",
    "bot_create",
    "bot_update",
    "settings_update",
    "space_create",
    "space_update",
    "channel_create",
    "channel_update",
    // kg3b: the guide's own tools
    "pocket_set",
    "kit_set",
    "team_create",
    "pack_install",
    "pocket_start",
];

/// A step only the person can do. It applies nothing: the card shows it as theirs until they
/// mark it done (or, for a key, the server sees the key is in).
const YOURS: &str = "yours";
const NEEDS: [&str; 5] = ["key", "sign_in", "payment", "email", "notify_token"];

/// Steps that stay their own request: the person confirms each on its own card.
const DESTRUCTIVE: [&str; 3] = ["bot_delete", "space_archive", "profile_delete"];

const READS: [&str; 6] = ["routine_list", "bot_list", "settings_get", "space_get", "space_list", "channel_list"];

const PAYMENTS: &str = "Paying and buying are the person's alone; a bot never spends their money. Tell them what to buy and where.";
const EMAIL: &str = "Email goes out only from the person: a bot never sends mail for them. Write the text in the chat for them to send.";
const HISTORY: &str = "Chats, messages and memory are the person's; a bot never deletes them. Ask them to do it in the app.";

const WAITING_ELSEWHERE: &str = "Something changed after this. Undo that first, or undo these one by one.";

/// The setting naming the space's guide bot, the only bot offered `plan_propose` (kg4 sets it
/// for Pip). Bots can't set it: `settings_update` only takes the six agent settings, and
/// changing settings over HTTP is the person's.
pub fn guide_setting(space: &SpaceId) -> String {
    format!("guide:{}", space.as_str())
}

/// Whether `kwant_id` is offered plans: only while it is its space's guide.
pub async fn offered(state: &AppState, kwant_id: &str) -> bool {
    let Ok(Some(space)) = state.db.space_of_kwant(kwant_id).await else {
        return false;
    };
    matches!(state.db.get_setting(&guide_setting(&space)).await, Ok(Some(v)) if !kwant_id.is_empty() && v.trim() == kwant_id)
}

pub fn tool() -> Value {
    let tools: Vec<&str> = SAFE.iter().chain(DESTRUCTIVE.iter()).copied().chain([YOURS]).collect();
    json!({
        "name": PLAN_TOOL,
        "description": "Propose several changes at once on one card. The person taps Apply once to make them all, and can put \
            them all back with one Undo all. Use it when the person wants you to set several things up for them. Each step is \
            one of your change tools with the arguments you would give it; every step is checked now, and if one can't be \
            done nothing is proposed and you get the reason. A later step can name a bot, channel or routine an earlier step \
            creates. At most 10 steps. Deleting a bot, archiving the space or removing an account can be steps, but each gets \
            its own card for the person to confirm and Apply never does them; so does turning Pocket apps or a kit off while \
            guests are in. What only the person can do (add a key, sign in, pay, send an email, connect notifications) is a \
            step with tool \"yours\" and args {\"need\": \"key\"|\"sign_in\"|\"payment\"|\"email\"|\"notify_token\", \"what\": \
            \"…\", \"why\": \"…\", \"screen_id\"?: \"…\", \"control_id\"?: \"…\"}: it does nothing itself, the card shows it as \
            theirs, and they mark it done. Nothing changes until the person taps Apply.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "summary": {"type": "string", "description": "One sentence for the card, e.g. \"Set up a news desk: 2 bots, a channel and a morning routine\""},
                "steps": {
                    "type": "array",
                    "maxItems": MAX_PLAN_STEPS,
                    "items": {
                        "type": "object",
                        "properties": {
                            "tool": {"type": "string", "enum": tools},
                            "args": {"type": "object", "description": "The arguments that tool takes"},
                        },
                        "required": ["tool", "args"],
                    },
                },
            },
            "required": ["summary", "steps"],
        },
    })
}

/// Why `tool` can't be a step of a plan, with where the person does it.
fn refused_step(tool: &str) -> String {
    let t = tool.trim().to_ascii_lowercase();
    if t == "routine_run_now" {
        return "Running a routine now can't be undone, so it can't be a step of a plan; call routine_run_now on its own.".into();
    }
    if READS.contains(&t.as_str()) {
        return format!("{tool} only reads; call it before you plan, not as a step.");
    }
    if t == PLAN_TOOL {
        return "A plan can't have a plan as a step.".into();
    }
    // Whether bots ask first is its own line, before the settings words read it as answering approvals
    if t.contains("approval") && t.contains("mode") {
        return APPROVALS_MODE.into();
    }
    // Settings words first, so "api_key", "approvals" and the rest get the same lines as settings_update
    if let Some(why) = refused_setting(&t).filter(|w| !w.starts_with("There is no setting")) {
        return why;
    }
    let has = |words: &[&str]| words.iter().any(|w| t.contains(w));
    let why = if has(&["pay", "purchase", "buy", "checkout", "billing", "invoice", "stripe", "subscri"]) {
        PAYMENTS
    } else if has(&["mail", "smtp"]) {
        EMAIL
    } else if has(&["history", "message", "chat_delete", "thread_delete", "memory", "forget", "purge", "transcript"]) {
        HISTORY
    } else if has(&["secret", "credential"]) {
        SECRETS
    } else if has(&["approve", "answer"]) {
        APPROVALS
    } else if has(&["sign_in", "signin", "sign_out", "login", "logout", "engine", "ollama"]) {
        ENGINES
    } else if has(&["auth"]) {
        AUTH
    } else if has(&["browser", "shell", "command", "exec", "terminal", "computer", "sandbox"]) {
        COMPUTER
    } else if has(&["agent_tool", "self_tool", "own_tool"]) {
        AGENT_TOOLS
    } else if has(&["mcp", "tool_server", "install"]) {
        MCP
    } else if t.contains("approval") {
        APPROVALS_MODE
    } else {
        let all: Vec<String> = SAFE.iter().chain(DESTRUCTIVE.iter()).map(|s| s.to_string()).collect();
        return format!("There is no change tool \"{tool}\" a plan can use. Steps use: {}.", and_list(&all));
    };
    why.to_string()
}

/// Logged steps confirmed on their own card: the three DESTRUCTIVE tools, and turning Pocket apps
/// or a kit off while guests are in (`pocket_off`, `kit_off`, filed by pocket_set / kit_set).
fn destructive(action: &str) -> bool {
    DESTRUCTIVE.contains(&action) || action == "pocket_off" || action == "kit_off"
}

/// A "yours" step's arguments, checked; `Err` with what is wrong.
fn yours_args(args: &Value) -> Result<Value, String> {
    let Some(obj) = args.as_object() else {
        return Err("args must be an object".into());
    };
    if let Some(k) = obj.keys().find(|k| !["need", "what", "why", "screen_id", "control_id"].contains(&k.as_str())) {
        return Err(format!("a yours step takes need, what, why, screen_id and control_id, not {k}"));
    }
    let need = arg(args, "need").unwrap_or("");
    if !NEEDS.contains(&need) {
        return Err(format!("need is one of {}", NEEDS.join(", ")));
    }
    let (Some(what), Some(why)) = (arg(args, "what"), arg(args, "why")) else {
        return Err("what and why are required: what the person does, and why the plan needs it".into());
    };
    if what.chars().count() > 300 || why.chars().count() > 300 {
        return Err("what and why are one sentence each, at most 300 characters".into());
    }
    let mut out = json!({"need": need, "what": what, "why": why});
    for k in ["screen_id", "control_id"] {
        match &args[k] {
            Value::Null => {}
            Value::String(v) if !v.trim().is_empty() && v.trim().chars().count() <= 100 => out[k] = json!(v.trim()),
            _ => return Err(format!("{k} is a short id (at most 100 characters)")),
        }
    }
    Ok(out)
}

/// A "yours" step's fields: its arguments while it waits, what it ended with once done.
fn yours_fields(a: &BotAction) -> Value {
    if a.status == "confirmed" {
        return a.after_json();
    }
    a.plan_call.as_deref().and_then(|c| serde_json::from_str::<Value>(c).ok()).map(|c| c["args"].clone()).unwrap_or(Value::Null)
}

/// The action a step is logged as (a follow-up is a routine, as on its own).
fn action_of(tool: &str) -> &str {
    match tool {
        "follow_up_create" => "routine_create",
        t => t,
    }
}

fn target_kind_of(tool: &str) -> &'static str {
    match tool {
        "pocket_set" | "kit_set" => return "settings",
        "pocket_start" => return "pocket",
        "team_create" | "pack_install" => return "team",
        YOURS => return "person",
        _ => {}
    }
    match tool.split('_').next() {
        Some("routine" | "follow") => "routine",
        Some("bot") => "bot",
        Some("settings") => "settings",
        Some("space") => "space",
        Some("channel") => "channel",
        _ => "profile",
    }
}

impl Planned {
    /// Why step `tool` would clash with what an earlier step creates.
    fn clash(&self, tool: &str, args: &Value) -> Option<String> {
        let name = arg(args, "name")?;
        let taken = |list: &[String], n: &str| list.iter().any(|x| x.eq_ignore_ascii_case(n));
        match tool {
            "bot_create" if taken(&self.bots, name) => Some(format!("an earlier step already creates a bot called {name}.")),
            "channel_create" if taken(&self.channels, name.trim_start_matches('#')) => {
                Some(format!("an earlier step already creates #{}.", name.trim_start_matches('#')))
            }
            _ => None,
        }
    }

    fn add(&mut self, tool: &str, args: &Value) {
        let name = arg(args, "name").map(str::to_string);
        match (tool, name) {
            ("bot_create", Some(n)) => self.bots.push(n),
            ("channel_create", Some(n)) => self.channels.push(n.trim_start_matches('#').to_string()),
            ("routine_create", Some(n)) => self.routines.push(n),
            ("follow_up_create", n) => self.routines.push(n.unwrap_or_else(|| {
                format!("Follow-up: {}", arg(args, "check").unwrap_or("").chars().take(60).collect::<String>())
            })),
            _ => {}
        }
    }
}

// The card

/// The plan card's `meta` (docs/bot-actions.md, "Plans"). `done`/`total` count the steps Apply
/// runs; a destructive step is listed with `own_card` and confirmed on that card.
pub fn plan_meta(p: &BotPlan, rows: &[BotAction]) -> Value {
    let safe: Vec<&BotAction> = rows.iter().filter(|a| !destructive(&a.action) && a.action != YOURS).collect();
    let steps: Vec<Value> = rows
        .iter()
        .map(|a| {
            if a.action == YOURS {
                let f = yours_fields(a);
                let status = match a.status.as_str() {
                    "pending" => "yours",
                    "confirmed" => "done",
                    s => s,
                };
                return json!({
                    "id": a.id,
                    "step": a.plan_step,
                    "action": a.action,
                    "target_kind": a.target_kind,
                    "target_id": a.target_id,
                    "summary": a.summary,
                    "status": status,
                    "need": f["need"],
                    "what": f["what"],
                    "why": f["why"],
                    "screen_id": f["screen_id"],
                    "control_id": f["control_id"],
                    "note": f["note"],
                    "needs_confirmation": false,
                    "own_card": false,
                    "can_undo": false,
                    "reason": Value::Null,
                });
            }
            let own = destructive(&a.action);
            let reason = a.after_json()["reason"].as_str().filter(|_| a.status == "declined" && !own).map(str::to_string);
            json!({
                "id": a.id,
                "step": a.plan_step,
                "action": a.action,
                "target_kind": a.target_kind,
                "target_id": a.target_id,
                "summary": a.summary,
                "status": a.status,
                "needs_confirmation": own && a.status == "pending",
                "own_card": own,
                "can_undo": !own && can_undo(a),
                "reason": reason,
            })
        })
        .collect();
    json!({
        "kind": "bot_plan",
        "plan_id": p.id,
        "kwant_id": p.kwant_id,
        "summary": p.summary,
        "status": p.status,
        "steps": steps,
        "done": safe.iter().filter(|a| a.status != "pending").count(),
        "total": safe.len(),
        "can_apply": p.status == "proposed" && safe.iter().any(|a| a.status == "pending"),
        "can_undo": p.status == "applied" && safe.iter().any(|a| can_undo(a)),
        "yours_left": rows.iter().filter(|a| a.action == YOURS && a.status == "pending").count(),
        "created_at": p.created_at,
        "resolved_at": p.resolved_at,
    })
}

/// The card as plain text: what today's chat shows, and what history, bots and notifications read.
pub fn plan_text(p: &BotPlan, rows: &[BotAction]) -> String {
    let lead = match p.status.as_str() {
        "proposed" => "Plan, needs your OK",
        "applying" => "Applying the plan",
        "applied" => "Done",
        "undoing" => "Undoing the plan",
        "undone" => "Undone",
        "declined" => "Declined",
        _ => "Plan",
    };
    let mut out = format!("{lead}: {}.", capitalize(p.summary.trim().trim_end_matches('.')));
    for a in rows {
        let own = destructive(&a.action);
        let yours = a.action == YOURS;
        let note = match a.status.as_str() {
            "pending" if yours => match yours_fields(a)["why"].as_str() {
                Some(w) => format!(" (yours: {})", w.trim_end_matches('.')),
                None => " (yours)".into(),
            },
            "confirmed" if yours => " (done, by you)".into(),
            "pending" if own => " (waits for your OK on its own card)".to_string(),
            "declined" => match a.after_json()["reason"].as_str().filter(|_| !own) {
                Some(r) => format!(" (not done: {})", r.trim_end_matches('.')),
                None => " (declined)".into(),
            },
            "undone" => " (undone)".into(),
            "confirmed" => " (confirmed)".into(),
            "applied" => " (done)".into(),
            _ => String::new(),
        };
        out.push_str(&format!("\n{}. {}{note}", a.plan_step.unwrap_or(0), capitalize(&a.summary)));
    }
    out
}

/// Brings the plan's card up to date (meta and text) and tells open screens: with `step`, as
/// that step's `BotActionUpdated` carrying the plan's card in `plan`. Returns the card.
async fn plan_changed(state: &AppState, plan_id: &str, step: Option<&BotAction>) -> Option<Value> {
    let p = state.db.get_bot_plan(plan_id).await.ok().flatten()?;
    let rows = state.db.bot_plan_steps(plan_id).await.unwrap_or_default();
    let meta = plan_meta(&p, &rows);
    if let Some(mid) = &p.message_id {
        let _ = state.db.set_message_meta(mid, &meta).await;
        let _ = state.db.set_message_text(mid, &plan_text(&p, &rows)).await;
    }
    if let Some(a) = step {
        let a = rows.iter().find(|r| r.id == a.id).unwrap_or(a);
        let mut action = action_json(a);
        action["plan"] = meta.clone();
        let _ = state.event_sender.send(RuntimeEvent::BotActionUpdated { action });
    }
    Some(meta)
}

// The tool

impl Ctx<'_> {
    pub(super) async fn plan_propose(&self, args: &Value) -> ToolResult {
        let Some(summary) = arg(args, "summary") else {
            return fail("summary is required: one sentence for the card");
        };
        if summary.chars().count() > 300 {
            return fail("summary is too long: one sentence, at most 300 characters");
        }
        let Some(steps) = args["steps"].as_array().filter(|s| !s.is_empty()) else {
            return fail("steps is required: a list of {\"tool\": …, \"args\": {…}}");
        };
        if steps.len() > MAX_PLAN_STEPS {
            return fail(format!(
                "Nothing was planned: a plan can have at most {MAX_PLAN_STEPS} steps and this one has {}. Propose the first \
                {MAX_PLAN_STEPS} now and the rest once the person has applied them.",
                steps.len()
            ));
        }
        // Every step is checked by its own tool before anything is saved
        let mut planned = Planned::default();
        let mut safe = Vec::new();
        let mut requests = Vec::new();
        for (i, step) in steps.iter().enumerate() {
            let n = i + 1;
            let Some(tool) = step["tool"].as_str().map(str::trim).filter(|t| !t.is_empty()) else {
                return fail(format!("Nothing was planned. Step {n} has no tool."));
            };
            let refuse = |why: String| fail(format!("Nothing was planned. Step {n} ({tool}): {why}"));
            let step_args = match &step["args"] {
                Value::Null => json!({}),
                v @ Value::Object(_) => v.clone(),
                _ => return refuse("args must be an object.".into()),
            };
            if tool == YOURS {
                let fields = match yours_args(&step_args) {
                    Ok(f) => f,
                    Err(why) => return refuse(format!("{why}.")),
                };
                let what = fields["what"].as_str().unwrap_or("").trim_end_matches('.').to_string();
                safe.push(NewPlanStep {
                    step: n as i64,
                    action: YOURS.to_string(),
                    target_kind: target_kind_of(YOURS).to_string(),
                    summary: what,
                    call: json!({"tool": YOURS, "args": fields}),
                });
                continue;
            }
            // Turning Pocket apps or a kit off while guests are in is the person's to confirm, on its own card
            let own = destructive(tool) || super::guide::off_with_guests(self.state, tool, &step_args).await;
            if !own && !SAFE.contains(&tool) {
                return refuse(refused_step(tool));
            }
            if let Some(why) = planned.clash(tool, &step_args) {
                return refuse(why);
            }
            // A destructive step is filed now, so it can only name what already exists
            let check = Ctx {
                state: self.state,
                scope: self.scope,
                space: self.space.clone(),
                mode: Mode::Check(if own { Planned::default() } else { planned.clone() }),
            };
            let (will, failed) = check.run_tool(tool, &step_args).await;
            if failed {
                return refuse(will);
            }
            if own {
                requests.push((n, tool.to_string(), step_args));
            } else {
                planned.add(tool, &step_args);
                planned.add_guide(tool, &step_args).await;
                safe.push(NewPlanStep {
                    step: n as i64,
                    action: action_of(tool).to_string(),
                    target_kind: target_kind_of(tool).to_string(),
                    summary: will,
                    call: json!({"tool": tool, "args": step_args}),
                });
            }
        }
        // Only yours steps: Apply would have nothing to do, so the card could never be applied
        if requests.is_empty() && safe.iter().all(|s| s.action == YOURS) {
            return fail(
                "Nothing was planned: every step is the person's own. A plan needs at least one change you make; \
                just tell the person what to do instead.",
            );
        }
        let origin = self.scope.origin.as_ref();
        let new = NewBotPlan {
            space_id: self.space.to_string(),
            kwant_id: self.scope.kwant_id.clone(),
            turn_id: self.scope.turn_id.clone(),
            channel_id: origin.and_then(|o| o.channel_id.clone()),
            direct_kwant_id: origin.and_then(|o| o.direct_kwant_id.clone()),
            thread_id: origin.and_then(|o| o.thread_id.clone()),
            summary: summary.to_string(),
        };
        let has_chat = origin.is_some_and(|o| o.channel_id.is_some() || o.direct_kwant_id.is_some() || o.thread_id.is_some());
        let sender = self.scope.kwant_name.clone();
        let recorded = self
            .db()
            .record_bot_plan(&new, &safe, |p, rows| {
                has_chat.then(|| {
                    (
                        NewMessage {
                            channel_id: p.channel_id.clone().filter(|_| p.thread_id.is_none()),
                            direct_kwant_id: p.direct_kwant_id.clone().filter(|_| p.thread_id.is_none()),
                            sender_role: "kwant".into(),
                            sender_id: sender,
                            text: plan_text(p, rows),
                            reasoning_content: None,
                            tool_calls: None,
                            tokens_used: 0,
                        },
                        MessageExtra { thread_id: p.thread_id.clone(), meta: Some(plan_meta(p, rows)) },
                    )
                })
            })
            .await;
        let (plan, _, card) = match recorded {
            Ok(r) => r,
            Err(e) => {
                tracing::warn!(error = %e, "could not record a bot plan");
                return fail("Nothing was planned: the plan could not be saved.");
            }
        };
        // Each destructive step: its own request and card, as if the bot had asked on its own
        for (n, tool, step_args) in &requests {
            let cx = Ctx {
                state: self.state,
                scope: self.scope,
                space: self.space.clone(),
                mode: Mode::Tag { plan_id: plan.id.clone(), step: *n as i64 },
            };
            let (text, failed) = cx.run_tool(tool, step_args).await;
            if failed {
                withdraw(self.state, &plan.id).await;
                return fail(format!("Nothing was planned. Step {n} ({tool}): {text}"));
            }
        }
        plan_changed(self.state, &plan.id, None).await;
        if card.is_some() {
            if let Some(t) = &plan.thread_id {
                let _ = self.db().touch_thread(t).await;
            }
            if let Some(m) = match &plan.message_id {
                Some(mid) => self.db().get_message(mid).await.ok().flatten(),
                None => None,
            } {
                let _ = self.state.event_sender.send(RuntimeEvent::MessageAdded { message: serde_json::to_value(&m).unwrap_or(Value::Null) });
            }
        }
        tracing::info!(plan_id = %plan.id, kwant_id = %plan.kwant_id, steps = safe.len(), requests = requests.len(), "bot proposed a plan");
        let yours = safe.iter().filter(|s| s.action == YOURS).count();
        let runs = safe.len() - yours;
        let mut reply = format!(
            "Proposed the plan [{}]: {summary} ({} step{}). Nothing changes until the person taps Apply on the card; they can \
            put it all back with Undo all.",
            plan.id,
            runs,
            if runs == 1 { "" } else { "s" }
        );
        if yours > 0 {
            reply.push_str(&format!(
                " {yours} step{} only the person can do; the card shows {} as theirs to do and mark done.",
                if yours == 1 { " is" } else { "s are" },
                if yours == 1 { "it" } else { "them" },
            ));
        }
        if !requests.is_empty() {
            reply.push_str(&format!(
                " {} step{} that delete{} or archive{} something wait{} on {} own card{} for the person to confirm; Apply doesn't do {}.",
                requests.len(),
                if requests.len() == 1 { "" } else { "s" },
                if requests.len() == 1 { "s" } else { "" },
                if requests.len() == 1 { "s" } else { "" },
                if requests.len() == 1 { "s" } else { "" },
                if requests.len() == 1 { "its" } else { "their" },
                if requests.len() == 1 { "" } else { "s" },
                if requests.len() == 1 { "it" } else { "them" },
            ));
        }
        reply.push_str(" Tell them in one sentence what the plan does and that it waits for their tap.");
        (reply, false)
    }
}

/// Takes back a plan whose destructive step couldn't be filed: nothing of it stays waiting.
async fn withdraw(state: &AppState, plan_id: &str) {
    let _ = state.db.resolve_bot_plan(plan_id, "proposed", "declined").await;
    for a in state.db.bot_plan_steps(plan_id).await.unwrap_or_default() {
        if a.plan_call.is_some() {
            let _ = state.db.decline_planned_bot_action(&a.id, None).await;
        } else if a.status == "pending" && state.db.resolve_bot_action(&a.id, "pending", "declined").await.unwrap_or(false) {
            if let Ok(Some(now)) = state.db.get_bot_action(&a.id).await {
                super::changed(state, &now).await;
            }
        }
    }
    plan_changed(state, plan_id, None).await;
}

// Routes (the person's)

const PERSON_ONLY: &str = "only the person can apply, undo or decline a bot's plan";

async fn load(state: &AppState, id: &str) -> Result<BotPlan, Response> {
    match state.db.get_bot_plan(id).await {
        Ok(Some(p)) => Ok(p),
        Ok(None) => Err(error(StatusCode::NOT_FOUND, "plan not found")),
        Err(_) => Err(StatusCode::INTERNAL_SERVER_ERROR.into_response()),
    }
}

/// "this plan was already applied", for a 409.
fn is_already(p: &BotPlan) -> String {
    match p.status.as_str() {
        "applying" => "this plan is being applied right now".into(),
        "undoing" => "this plan is being undone right now".into(),
        "applied" => "this plan was already applied".into(),
        "undone" => "this plan was applied and then undone".into(),
        "declined" => "this plan was declined".into(),
        s => format!("this plan is {s}"),
    }
}

/// The turn a plan came from, so its steps run as its bot and deliver into its chat.
async fn plan_scope(state: &AppState, p: &BotPlan) -> SelfScope {
    let name = state.db.get_kwant(&p.kwant_id).await.ok().flatten().map(|k| k.name).unwrap_or_default();
    let has_chat = p.channel_id.is_some() || p.direct_kwant_id.is_some() || p.thread_id.is_some();
    SelfScope {
        kwant_id: p.kwant_id.clone(),
        kwant_name: name,
        turn_id: p.turn_id.clone(),
        origin: has_chat.then(|| TurnOrigin {
            channel_id: p.channel_id.clone(),
            direct_kwant_id: p.direct_kwant_id.clone(),
            thread_id: p.thread_id.clone(),
            ..Default::default()
        }),
        ..Default::default()
    }
}

fn step_result(a: &BotAction, reason: Option<String>) -> Value {
    json!({
        "id": a.id,
        "step": a.plan_step,
        "action": a.action,
        "summary": a.summary,
        "status": a.status,
        "reason": reason,
    })
}

/// `GET /api/bot-plans/:plan_id`: the plan's card.
pub async fn get(State(state): State<AppState>, Path(id): Path<String>) -> Response {
    let p = match load(&state, &id).await {
        Ok(p) => p,
        Err(r) => return r,
    };
    settle_keys(&state, &p).await;
    let rows = state.db.bot_plan_steps(&id).await.unwrap_or_default();
    Json(plan_meta(&p, &rows)).into_response()
}

/// `POST /api/bot-plans/:plan_id/apply`: runs the plan's waiting steps in order. A step that
/// fails is declined with its reason and the rest go on. 409 when tapped twice or done already.
pub async fn apply(State(state): State<AppState>, headers: HeaderMap, Path(id): Path<String>) -> Response {
    if let Err(r) = crate::server::mcp_suggest::refuse_agent_tokens(&state, &headers, PERSON_ONLY).await {
        return r;
    }
    let p = match load(&state, &id).await {
        Ok(p) => p,
        Err(r) => return r,
    };
    let space = SpaceId::new(&p.space_id);
    if let Err(r) = crate::server::spaces::ensure_active(&state, &space).await {
        return r;
    }
    if p.status != "proposed" {
        return error(StatusCode::CONFLICT, is_already(&p));
    }
    match state.db.resolve_bot_plan(&id, "proposed", "applying").await {
        Ok(true) => {}
        Ok(false) => return error(StatusCode::CONFLICT, "this plan is being applied right now"),
        Err(_) => return StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
    plan_changed(&state, &id, None).await;
    let scope = plan_scope(&state, &p).await;
    let mut results = Vec::new();
    for row in state.db.bot_plan_steps(&id).await.unwrap_or_default() {
        // A yours step is the person's: Apply leaves it waiting for them
        let Some(call) = row.plan_call.as_deref().filter(|_| row.status == "pending" && row.action != YOURS) else {
            continue;
        };
        let call: Value = serde_json::from_str(call).unwrap_or(Value::Null);
        let tool = call["tool"].as_str().unwrap_or("");
        let cx = Ctx { state: &state, scope: &scope, space: space.clone(), mode: Mode::Fill(row.id.clone()) };
        let (text, failed) = if SAFE.contains(&tool) { cx.run_tool(tool, &call["args"]).await } else { fail(refused_step(tool)) };
        let now = state.db.get_bot_action(&row.id).await.ok().flatten().unwrap_or(row.clone());
        // Failed, or did nothing (already so): declined with what the tool said
        let reason = if now.status == "pending" {
            let _ = state.db.decline_planned_bot_action(&row.id, Some(&text)).await;
            Some(text)
        } else if failed {
            Some(text)
        } else {
            None
        };
        let now = state.db.get_bot_action(&row.id).await.ok().flatten().unwrap_or(now);
        plan_changed(&state, &id, Some(&now)).await;
        results.push(step_result(&now, reason));
    }
    let _ = state.db.resolve_bot_plan(&id, "applying", "applied").await;
    settle_keys(&state, &p).await;
    let meta = plan_changed(&state, &id, None).await;
    tracing::info!(plan_id = %id, steps = results.len(), "the person applied a bot's plan");
    Json(json!({ "plan": meta, "results": results })).into_response()
}

/// `POST /api/bot-plans/:plan_id/undo`: Undo all. 409 and nothing undone when something outside
/// the plan changed one of its things since; otherwise its applied steps go back newest first,
/// and a step that can't go back is named while the rest still do.
pub async fn undo(State(state): State<AppState>, headers: HeaderMap, Path(id): Path<String>) -> Response {
    if let Err(r) = crate::server::mcp_suggest::refuse_agent_tokens(&state, &headers, PERSON_ONLY).await {
        return r;
    }
    let p = match load(&state, &id).await {
        Ok(p) => p,
        Err(r) => return r,
    };
    if p.status != "applied" {
        return error(StatusCode::CONFLICT, if p.status == "proposed" { "this plan hasn't been applied".into() } else { is_already(&p) });
    }
    let mut applied: Vec<BotAction> =
        state.db.bot_plan_steps(&id).await.unwrap_or_default().into_iter().filter(|a| !destructive(&a.action) && can_undo(a)).collect();
    if applied.is_empty() {
        return error(StatusCode::CONFLICT, "nothing in this plan is left to undo");
    }
    for a in &applied {
        match state.db.newer_bot_action_outside_plan(a, &id).await {
            Ok(None) => {}
            Ok(Some(newer)) => {
                tracing::info!(plan_id = %id, step = %a.id, newer = %newer.id, "Undo all refused: a newer change");
                return error(StatusCode::CONFLICT, WAITING_ELSEWHERE);
            }
            Err(_) => return StatusCode::INTERNAL_SERVER_ERROR.into_response(),
        }
    }
    match state.db.resolve_bot_plan(&id, "applied", "undoing").await {
        Ok(true) => {}
        Ok(false) => return error(StatusCode::CONFLICT, "this plan is being undone right now"),
        Err(_) => return StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
    plan_changed(&state, &id, None).await;
    applied.sort_by_key(|a| std::cmp::Reverse(a.plan_step));
    let mut results = Vec::new();
    let mut left = 0;
    for a in &applied {
        let reason = match state.db.resolve_bot_action(&a.id, "applied", "undone").await {
            Ok(true) => match undo_action(&state, a).await {
                Ok(new_target) => {
                    if let Some(t) = new_target {
                        let _ = state.db.retarget_bot_action(&a.id, &t).await;
                    }
                    None
                }
                Err(resp) => {
                    let _ = state.db.reset_bot_action(&a.id, "applied").await;
                    Some(read(resp).await.err().unwrap_or_else(|| "it can't be put back".into()))
                }
            },
            Ok(false) => Some("it was just undone or changed on its own".into()),
            Err(_) => Some("it couldn't be loaded".into()),
        };
        let now = state.db.get_bot_action(&a.id).await.ok().flatten().unwrap_or(a.clone());
        if now.status == "applied" {
            left += 1;
        }
        plan_changed(&state, &id, Some(&now)).await;
        results.push(step_result(&now, reason));
    }
    // Applied steps that can never go back (a quiz draft, a routine run) stay, and are named
    for a in state.db.bot_plan_steps(&id).await.unwrap_or_default() {
        if let Some(why) = undo_blocked(&a).filter(|_| a.status == "applied" && !destructive(&a.action)) {
            results.push(step_result(&a, Some(format!("it stays: {why}"))));
        }
    }
    // A step that couldn't go back keeps the plan applied, so Undo all can try it again
    let _ = state.db.resolve_bot_plan(&id, "undoing", if left == 0 { "undone" } else { "applied" }).await;
    let meta = plan_changed(&state, &id, None).await;
    tracing::info!(plan_id = %id, steps = results.len(), left, "the person undid a bot's plan");
    Json(json!({ "plan": meta, "results": results })).into_response()
}

/// `POST /api/bot-plans/:plan_id/decline`: the person turns the plan down; its waiting steps are
/// declined and nothing changes. Its destructive requests keep their own cards.
pub async fn decline(State(state): State<AppState>, headers: HeaderMap, Path(id): Path<String>) -> Response {
    if let Err(r) = crate::server::mcp_suggest::refuse_agent_tokens(&state, &headers, PERSON_ONLY).await {
        return r;
    }
    let p = match load(&state, &id).await {
        Ok(p) => p,
        Err(r) => return r,
    };
    if p.status != "proposed" {
        return error(StatusCode::CONFLICT, is_already(&p));
    }
    match state.db.resolve_bot_plan(&id, "proposed", "declined").await {
        Ok(true) => {}
        Ok(false) => return error(StatusCode::CONFLICT, "this plan was just applied or declined"),
        Err(_) => return StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
    for a in state.db.bot_plan_steps(&id).await.unwrap_or_default() {
        if a.plan_call.is_some() && state.db.decline_planned_bot_action(&a.id, None).await.unwrap_or(false) {
            if let Ok(Some(now)) = state.db.get_bot_action(&a.id).await {
                plan_changed(&state, &id, Some(&now)).await;
            }
        }
    }
    let meta = plan_changed(&state, &id, None).await;
    tracing::info!(plan_id = %id, "the person declined a bot's plan");
    Json(meta.unwrap_or(Value::Null)).into_response()
}

// Yours steps

const PERSON_ONLY_DONE: &str = "only the person can mark their own step done";

/// The note a yours step ends with: nothing in it was the bot's, so nothing is undone.
async fn done_note(state: &AppState, p: &BotPlan, lead: &str) -> String {
    let name = state.db.get_kwant(&p.kwant_id).await.ok().flatten().map(|k| k.name).filter(|n| !n.is_empty());
    format!("{lead} Nothing for {} to undo.", name.as_deref().unwrap_or("the bot"))
}

/// Marks a waiting yours step done; the plan's card follows. `false` when it no longer waited.
async fn finish_yours(state: &AppState, p: &BotPlan, row: &BotAction, lead: &str) -> bool {
    let mut after = yours_fields(row);
    if !after.is_object() {
        after = json!({});
    }
    after["note"] = json!(done_note(state, p, lead).await);
    if !state.db.finish_yours_step(&row.id, &after).await.unwrap_or(false) {
        return false;
    }
    let now = state.db.get_bot_action(&row.id).await.ok().flatten().unwrap_or(row.clone());
    tracing::info!(plan_id = %p.id, step = ?row.plan_step, need = ?after["need"].as_str(), "a yours step of a plan is done");
    plan_changed(state, &p.id, Some(&now)).await;
    true
}

/// A waiting `need: key` step whose `control_id` names an engine that is connected now (e.g.
/// "anthropic_api") is done on its own: the server can see that key is in. Other needs only the
/// person can say are done.
async fn settle_keys(state: &AppState, p: &BotPlan) {
    let rows = state.db.bot_plan_steps(&p.id).await.unwrap_or_default();
    let waiting: Vec<&BotAction> = rows
        .iter()
        .filter(|a| a.action == YOURS && a.status == "pending" && yours_fields(a)["need"] == "key" && yours_fields(a)["control_id"].is_string())
        .collect();
    if waiting.is_empty() {
        return;
    }
    let ready = super::guide::ready_engines(state, &SpaceId::new(&p.space_id)).await;
    for row in waiting {
        let id = yours_fields(row)["control_id"].as_str().unwrap_or("").to_string();
        if ready.iter().any(|e| *e == id) {
            finish_yours(state, p, row, "Done: the key is in.").await;
        }
    }
}

/// `POST /api/bot-plans/:plan_id/steps/:step/done`: the person did a yours step (added the key,
/// signed in, paid). Person-only; nothing runs, and the step's card line says so.
pub async fn step_done(State(state): State<AppState>, headers: HeaderMap, Path((id, step)): Path<(String, i64)>) -> Response {
    if let Err(r) = crate::server::mcp_suggest::refuse_agent_tokens(&state, &headers, PERSON_ONLY_DONE).await {
        return r;
    }
    let p = match load(&state, &id).await {
        Ok(p) => p,
        Err(r) => return r,
    };
    if !matches!(p.status.as_str(), "proposed" | "applying" | "applied") {
        return error(StatusCode::CONFLICT, is_already(&p));
    }
    let rows = state.db.bot_plan_steps(&id).await.unwrap_or_default();
    let Some(row) = rows.iter().find(|a| a.action == YOURS && a.plan_step == Some(step)) else {
        return error(StatusCode::NOT_FOUND, "this plan has no step of yours with that number");
    };
    if row.status != "pending" || !finish_yours(&state, &p, row, "Done, by you.").await {
        return error(StatusCode::CONFLICT, "this step is already done");
    }
    let rows = state.db.bot_plan_steps(&id).await.unwrap_or_default();
    let p = state.db.get_bot_plan(&id).await.ok().flatten().unwrap_or(p);
    Json(plan_meta(&p, &rows)).into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_yours_step_takes_only_its_fields() {
        let ok = yours_args(&json!({"need": "key", "what": "Add your Claude key", "why": "Bots need an engine", "control_id": "anthropic_api"}));
        assert_eq!(ok.unwrap()["control_id"], "anthropic_api");
        assert!(yours_args(&json!({"need": "wire_money", "what": "a", "why": "b"})).is_err());
        assert!(yours_args(&json!({"need": "payment", "what": "a"})).is_err());
        assert!(yours_args(&json!({"need": "payment", "what": "a", "why": "b", "tool": "x"})).is_err());
    }

    #[test]
    fn the_guides_tools_are_steps_and_off_with_guests_is_its_own_card() {
        for t in super::super::guide::TOOLS {
            assert!(SAFE.contains(&t), "{t}");
        }
        assert!(destructive("kit_off") && destructive("pocket_off") && !destructive("kit_set"));
        assert_eq!(target_kind_of("pack_install"), "team");
        assert_eq!(target_kind_of("pocket_start"), "pocket");
        assert_eq!(target_kind_of(YOURS), "person");
    }
}
