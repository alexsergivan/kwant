//! kg3b: the guide bot's own change tools. Turning Pocket apps or one kit on and off, making a
//! team, installing a ready-made pack and starting a pocket app. Each applies like any bot change
//! (an `applied` row with before/after and a working Undo) and can be a step of a plan. They are
//! offered only where `plan_propose` is (the space's guide), so other bots' first reply carries
//! no extra tools. Contract: docs/bot-actions.md, "The guide's own actions".

use super::{arg, error, fail, read, save_settings, Ctx, Mode, Planned, ToolResult, TIMEZONE_SETTING};
use crate::db::bot_actions::BotAction;
use crate::db::models::NewTeam;
use crate::db::spaces::SpaceId;
use crate::db::team_templates::{Created, CreateError, Target};
use crate::pocket::{self, kits, Switch};
use crate::server::spaces::Scope;
use crate::server::AppState;
use axum::{
    extract::{Path, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    Json,
};
use serde_json::{json, Map, Value};

/// The guide's own change tools, offered with `plan_propose` and nowhere else.
pub const TOOLS: [&str; 5] = ["pocket_set", "kit_set", "team_create", "pack_install", "pocket_start"];

pub fn tools() -> Vec<Value> {
    let bot_ref = json!({"type": "string", "description": "A bot in your space: its id or name"});
    vec![
        json!({
            "name": "pocket_set",
            "description": "Turn Pocket apps (quizzes, Secret Santa, front desks and the rest that guests join from their phones) \
                on or off for every space. The person sees a card with Undo. Turning them off while guests are in one only asks \
                the person: they confirm it on its own card.",
            "inputSchema": {"type": "object", "properties": {"on": {"type": "boolean"}}, "required": ["on"]},
        }),
        json!({
            "name": "kit_set",
            "description": format!("Turn one Pocket app kit on or off. Kits: {}. The person sees a card with Undo. Turning a kit \
                off while guests are in one of its pockets only asks the person: they confirm it on its own card.",
                kits::plain_kit_ids().join(", ")),
            "inputSchema": {
                "type": "object",
                "properties": {"kit": {"type": "string", "enum": kits::plain_kit_ids()}, "on": {"type": "boolean"}},
                "required": ["kit", "on"],
            },
        }),
        json!({
            "name": "team_create",
            "description": "Make a team of bots in your space, with its own chat. The lead answers there first. The person sees \
                a card with Undo.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "name": {"type": "string", "description": "The team's name, unique in the space (max 60)"},
                    "lead": bot_ref,
                    "members": {"type": "array", "items": {"type": "string"}, "description": "Bots' ids or names"},
                    "description": {"type": "string"},
                },
                "required": ["name", "lead"],
            },
        }),
        json!({
            "name": "pack_install",
            "description": "Install a ready-made team (a pack): its bots, their skills, its chat and its paused routines, \
                as the person would from Teams › Ready-made. The person sees a card with Undo (for 24 hours, while the new \
                bots have done nothing yet).",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "pack": {"type": "string", "description": "The pack's id, e.g. inbox or coding"},
                    "name": {"type": "string", "description": "Optional team name: lower-case letters, digits and -"},
                    "names": {"type": "object", "description": "Optional new names for its bots: {\"<bot's slot>\": \"<name>\"}"},
                    "answers": {"type": "object", "description": "The pack's questions answered: {\"<question id>\": \"<text>\"}"},
                },
                "required": ["pack"],
            },
        }),
        json!({
            "name": "pocket_start",
            "description": "Start a pocket app with its kit's own create tool: quiz (pocket_create), santa (santa_create) or desk \
                (desk_create). `args` is exactly what that tool takes; call it with no arguments first to read its rules. The \
                kit must be on: in a plan, a kit_set step before this one turns it on. The person sees a card with Undo, which \
                ends it while nobody has joined.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "kit": {"type": "string", "enum": ["quiz", "santa", "desk"]},
                    "args": {"type": "object", "description": "The kit tool's arguments"},
                },
                "required": ["kit", "args"],
            },
        }),
    ]
}

// Engines

/// kg3b: a model the guide picks runs on an account already connected in the space; `Err` with
/// where the person connects it. "auto" and an unknown engine pass (check_model words those).
pub(super) async fn engine_connected(state: &AppState, space: &SpaceId, model: &str) -> Result<(), String> {
    use crate::drivers::engines::EngineId as E;
    let pin = crate::router::parse_pin(model);
    let (ids, name): (&[E], &str) = match pin.family.as_deref() {
        Some("claude") => (&[E::Claude, E::AnthropicApi], "Claude"),
        Some("codex") => (&[E::Codex, E::OpenaiApi], "Codex"),
        Some("grok") => (&[E::Grok, E::XaiApi], "Grok"),
        Some("custom") => (&[E::CustomApi], "Custom API"),
        Some("local_ollama") => (&[E::Ollama], "Ollama"),
        _ => return Ok(()),
    };
    let reports = crate::server::profile_turn::with_accounts(state, space, state.engines.snapshot()).await;
    if reports.iter().any(|r| r.ready && ids.contains(&r.id)) {
        Ok(())
    } else {
        Err(format!("Connect {name} first in {}.", crate::server::profile_turn::ACCOUNTS_PAGE))
    }
}

/// The engines connected now, by their ids ("anthropic_api", "claude"): what a "yours" key step
/// is checked against.
pub(super) async fn ready_engines(state: &AppState, space: &SpaceId) -> Vec<String> {
    crate::server::profile_turn::with_accounts(state, space, state.engines.snapshot())
        .await
        .into_iter()
        .filter(|r| r.ready)
        .filter_map(|r| serde_json::to_value(r.id).ok().and_then(|v| v.as_str().map(str::to_string)))
        .collect()
}

// Pocket apps

/// Guests (players not removed) in open pockets of `kit`, or of every kit. A count that can't be
/// read counts as a guest, so turning off never goes ahead on a guess.
async fn guests(state: &AppState, kit: Option<&str>) -> i64 {
    let ids: Vec<&str> = match kit {
        Some(k) => vec![k],
        None => kits::kit_ids(),
    };
    let mut n = 0;
    for k in ids {
        let Ok(codes) = state.db.pocket_codes_open_of_kit(k).await else {
            return n.max(1);
        };
        for code in codes {
            n += state.db.pocket_counts(&code).await.map(|c| c.players).unwrap_or(1);
        }
    }
    n
}

fn guests_text(n: i64) -> String {
    if n == 1 {
        "1 guest is".into()
    } else {
        format!("{n} guests are")
    }
}

/// The plain name of a kit for the person ("Secret Santa"), else its id.
fn kit_name(kit: &str) -> String {
    match crate::server::pocket_make_tool::name_of(kit) {
        "kit" => kit.to_string(),
        n => n.to_string(),
    }
}

/// `pocket_apps` with `kit` turned on or off, in its normal form; `Err(())` when it already is.
/// Turning one kit off while all are on lists every other kit (with `made`, so `pocket_make` keeps
/// deciding that one); a kit added in a later version then starts off.
fn kit_value(current: &str, kit: &str, on: bool) -> Result<String, ()> {
    let sw = Switch::parse_with(current, true);
    if sw.allows(kit) == on {
        return Err(());
    }
    let mut list: Vec<&str> = match &sw {
        Switch::Off => Vec::new(),
        Switch::All { .. } => kits::kit_ids(),
        Switch::Kits(k) => k.clone(),
    };
    if on {
        list.push(kit);
    } else {
        list.retain(|k| *k != kit);
    }
    Ok(pocket::setting_value(&list.join(",")).unwrap_or_else(|_| "off".into()))
}

fn pocket_payload(value: &str) -> Value {
    let mut m = Map::new();
    m.insert(pocket::SETTING.into(), json!(value));
    Value::Object(m)
}

impl Ctx<'_> {
    /// Whether an earlier step of the plan being checked turns Pocket apps or a kit on or off,
    /// so "already on" can't be known yet.
    fn switch_planned(&self) -> bool {
        self.planned().is_some_and(|p| p.switches)
    }

    pub(super) async fn pocket_set(&self, args: &Value) -> ToolResult {
        let Some(on) = args["on"].as_bool() else {
            return fail("on is required: true or false");
        };
        let before = pocket::stored_setting(&self.state.db).await;
        let after = if on { "on" } else { "off" };
        if before == after && !self.switch_planned() {
            return fail(format!("Pocket apps are already {after}; nothing to change, so leave this out."));
        }
        if !on {
            let n = guests(self.state, None).await;
            if n > 0 {
                if matches!(self.mode, Mode::Fill(_)) {
                    return fail(format!(
                        "{} in a Pocket app now, so Pocket apps stay on. Ask again with pocket_set on its own: the person confirms it on its card.",
                        guests_text(n)
                    ));
                }
                let summary = format!("turn Pocket apps off while {} in one", guests_text(n));
                return self
                    .requested("pocket_off", "settings", pocket::SETTING.into(), summary, json!({"pocket_apps_before": before, "pocket_apps": "off", "guests": n}))
                    .await;
            }
        }
        let summary = format!("turned Pocket apps {after}");
        if let Some(r) = self.checked(format!("turn Pocket apps {after}")) {
            return r;
        }
        if before == after {
            return fail(format!("Pocket apps are already {after}."));
        }
        if let Err(e) = save_settings(self.state, pocket_payload(after)).await {
            return fail(format!("Nothing was changed: {e}"));
        }
        let reply = format!("Pocket apps are {after} now (for every space).");
        self.applied("pocket_set", "settings", Some(pocket::SETTING.into()), summary, Some(pocket_payload(&before)), pocket_payload(after), reply)
            .await
    }

    pub(super) async fn kit_set(&self, args: &Value) -> ToolResult {
        let (Some(kit), Some(on)) = (arg(args, "kit").map(str::to_ascii_lowercase), args["on"].as_bool()) else {
            return fail(format!("kit and on are required: a kit ({}) and true or false", kits::plain_kit_ids().join(", ")));
        };
        if kit == kits::MADE_ID {
            return fail(format!(
                "Screens bots write have their own switch that only the person turns on, in {}.",
                pocket::SWITCH_PAGE
            ));
        }
        let Some(kit) = kits::plain_kit_ids().into_iter().find(|k| *k == kit) else {
            return fail(format!("There is no kit \"{kit}\". Kits: {}.", kits::plain_kit_ids().join(", ")));
        };
        let name = kit_name(kit);
        let word = if on { "on" } else { "off" };
        let before = pocket::stored_setting(&self.state.db).await;
        let after = match kit_value(&before, kit, on) {
            Ok(v) => Some(v),
            Err(()) if self.switch_planned() => None,
            Err(()) => return fail(format!("The {name} kit is already {word}; nothing to change, so leave this out.")),
        };
        if !on {
            let n = guests(self.state, Some(kit)).await;
            if n > 0 {
                if matches!(self.mode, Mode::Fill(_)) {
                    return fail(format!(
                        "{} in a {name} now, so the kit stays on. Ask again with kit_set on its own: the person confirms it on its card.",
                        guests_text(n)
                    ));
                }
                let summary = format!("turn the {name} kit off while {} in one", guests_text(n));
                let after = json!({"kit": kit, "on": false, "pocket_apps_before": before, "pocket_apps": after, "guests": n});
                return self.requested("kit_off", "settings", pocket::SETTING.into(), summary, after).await;
            }
        }
        if let Some(r) = self.checked(format!("turn the {name} kit {word}")) {
            return r;
        }
        let Some(after) = after else {
            return fail(format!("The {name} kit is already {word}."));
        };
        if let Err(e) = save_settings(self.state, pocket_payload(&after)).await {
            return fail(format!("Nothing was changed: {e}"));
        }
        let mut after_json = pocket_payload(&after);
        after_json["kit"] = json!(kit);
        after_json["on"] = json!(on);
        let reply = format!("The {name} kit is {word} now (for every space).");
        self.applied("kit_set", "settings", Some(pocket::SETTING.into()), format!("turned the {name} kit {word}"), Some(pocket_payload(&before)), after_json, reply)
            .await
    }

    // Teams

    pub(super) async fn team_create(&self, args: &Value) -> ToolResult {
        let Some(name) = arg(args, "name") else {
            return fail("name is required: the team's name");
        };
        if name.chars().count() > 60 {
            return fail("name is too long: at most 60 characters");
        }
        let lead = match self.bot(arg(args, "lead")).await {
            Ok(k) => k,
            Err(e) => return e,
        };
        let mut members = vec![lead.id.clone()];
        let mut names = vec![lead.name.clone()];
        match args.get("members") {
            None | Some(Value::Null) => {}
            Some(Value::Array(list)) => {
                for m in list {
                    let Some(r) = m.as_str().map(str::trim).filter(|s| !s.is_empty()) else {
                        return fail("members must be bots' ids or names");
                    };
                    let k = match self.bot(Some(r)).await {
                        Ok(k) => k,
                        Err(e) => return e,
                    };
                    if !members.contains(&k.id) {
                        members.push(k.id.clone());
                        names.push(k.name.clone());
                    }
                }
            }
            Some(_) => return fail("members must be a list of bots' ids or names"),
        }
        let teams = self.db().list_teams(&self.space).await.unwrap_or_default();
        let planned = self.planned().is_some_and(|p| p.teams.iter().any(|t| t.eq_ignore_ascii_case(name)));
        if planned || teams.iter().any(|t| t.name.eq_ignore_ascii_case(name)) {
            return fail(format!("There is already a team called {name}; pick another name."));
        }
        let who = if names.len() == 1 { format!("{} alone", lead.name) } else { super::and_list(&names) };
        if let Some(r) = self.checked(format!("make the team {name}: {who}, led by {}", lead.name)) {
            return r;
        }
        let new = NewTeam {
            name: name.to_string(),
            description: arg(args, "description").map(str::to_string),
            icon: None,
            lead_kwant_id: lead.id.clone(),
            member_kwants: members.clone(),
            workspace_path: None,
            repo_url: None,
        };
        let view = match super::super::routes::create_team(State(self.state.clone()), Scope(self.space.clone()), Json(new)).await {
            Ok(Json(v)) => serde_json::to_value(v).unwrap_or(Value::Null),
            Err(r) => return fail(format!("The team was not made: {}", read(r).await.err().unwrap_or_else(|| "it failed".into()))),
        };
        let Some(id) = view["id"].as_str().map(str::to_string) else {
            return fail("The team was made but could not be read back.");
        };
        let after = json!({"team_id": id, "name": name, "lead_kwant_id": lead.id, "member_kwants": members, "members": names});
        let reply = format!("Made the team {name} [{id}]: {who}, led by {}.", lead.name);
        self.applied("team_create", "team", Some(id), format!("made the team {name}: {who}, led by {}", lead.name), None, after, reply).await
    }

    pub(super) async fn pack_install(&self, args: &Value) -> ToolResult {
        let tz = self.db().get_setting(TIMEZONE_SETTING).await.ok().flatten().filter(|t| !t.trim().is_empty()).unwrap_or_else(|| "UTC".into());
        let (t, plan) = match pack_plan(args, tz).await {
            Ok(p) => p,
            Err(e) => return fail(e),
        };
        let Target::New { handle, workspace_path, repo_url, .. } = &plan.target else {
            return fail("Nothing was installed: a pack makes a new team.");
        };
        // Taken names, as the create would find them, plus what earlier steps make
        let teams = self.db().list_teams(&self.space).await.unwrap_or_default();
        let bots = self.db().list_kwants(&self.space).await.unwrap_or_default();
        let planned = self.planned().cloned().unwrap_or_default();
        let mut taken = Vec::new();
        if teams.iter().any(|x| x.name.eq_ignore_ascii_case(handle)) || planned.teams.iter().any(|x| x.eq_ignore_ascii_case(handle)) {
            taken.push(format!("the team name {handle} (pass name)"));
        }
        for b in &plan.bots {
            if bots.iter().any(|k| k.name.eq_ignore_ascii_case(&b.name)) || planned.bots.iter().any(|k| k.eq_ignore_ascii_case(&b.name)) {
                taken.push(format!("the bot name {} (pass names.{})", b.name, b.slot));
            }
        }
        if !taken.is_empty() {
            return fail(format!("Nothing was installed: {} already taken in your space.", super::and_list(&taken)));
        }
        let bot_names: Vec<String> = plan.bots.iter().map(|b| b.name.clone()).collect();
        let will = format!("install the {} pack: the {handle} team with {}", t.label, super::and_list(&bot_names));
        if let Some(r) = self.checked(will) {
            return r;
        }
        let probe = NewTeam {
            name: handle.clone(),
            description: None,
            icon: None,
            lead_kwant_id: String::new(),
            member_kwants: Vec::new(),
            workspace_path: workspace_path.clone(),
            repo_url: repo_url.clone(),
        };
        if let Err(r) = crate::server::spaces::check_workspace(self.state, &self.space, None, &probe).await {
            return fail(format!("Nothing was installed: {}", read(r).await.err().unwrap_or_default()));
        }
        let c = match self.db().create_team_from_plan(&self.space, &plan, None).await {
            Ok(c) => c,
            Err(CreateError::Clash(clashes)) => {
                let names: Vec<String> = clashes.iter().map(|c| format!("{} (try {})", c.wanted, c.suggestion)).collect();
                return fail(format!("Nothing was installed: {} already taken in your space.", super::and_list(&names)));
            }
            Err(e) => {
                tracing::warn!(error = %e, "the guide's pack install failed; nothing was made");
                return fail("Nothing was installed: the team couldn't be made. Try again.");
            }
        };
        crate::server::dev::repo::reconcile_soon(self.state, &self.space);
        let after = serde_json::to_value(&c.created).unwrap_or(Value::Null);
        let summary = format!("installed the {} pack: the {handle} team with {}", t.label, super::and_list(&bot_names));
        let reply = format!("Installed the {} pack: the {handle} team [{}] with {}. Its routines start paused.", t.label, c.team_id, super::and_list(&bot_names));
        let a = match self.record("pack_install", "team", Some(c.team_id.clone()), summary, None, Some(after), "applied").await {
            Ok(a) => a,
            Err(e) => {
                // The create's own row still has its Undo
                super::announce(self.state, &c.action_id).await;
                return fail(format!("{reply} {e}"));
            }
        };
        // One change, one Undo: the create's own row folds into this one
        match self.db().adopt_team_creation(&c.action_id, &a.id).await {
            Ok(true) => {}
            other => {
                tracing::warn!(result = ?other.map_err(|e| e.to_string()), action_id = %a.id, "could not fold a pack's create into the guide's row");
                super::announce(self.state, &c.action_id).await;
            }
        }
        (format!("{reply} The person sees a card with Undo. Tell them in one sentence what will happen."), false)
    }

    // Pocket apps the guide starts

    pub(super) async fn pocket_start(&self, args: &Value) -> ToolResult {
        let Some(kit) = arg(args, "kit").map(str::to_ascii_lowercase) else {
            return fail("kit is required: quiz, santa or desk");
        };
        let Some((tool, _)) = crate::server::pocket_make_tool::kit_tool(&kit) else {
            return fail(format!("pocket_start can't start \"{kit}\": kit is quiz, santa or desk."));
        };
        let kit_args = match &args["args"] {
            Value::Object(m) if !m.is_empty() => args["args"].clone(),
            _ => return fail(format!("args is required: what {tool} takes. Call {tool} with no arguments to read its rules first.")),
        };
        let name = kit_name(&kit);
        let planned_on = self.planned().is_some_and(|p| p.kits_on.iter().any(|k| k == "*" || *k == kit));
        if !planned_on && !pocket::enabled_for(&self.state.db, &kit).await {
            return fail(format!(
                "The {name} kit is off, so nothing was started. Turn it on first (kit_set {{\"kit\": \"{kit}\", \"on\": true}}, in a plan as \
                an earlier step), then start it."
            ));
        }
        let spec = if kit_args["spec"].is_object() { &kit_args["spec"] } else { &kit_args };
        let title = ["title", "name"].iter().find_map(|k| arg(spec, k)).map(str::to_string);
        let what = match &title {
            Some(t) => format!("{name} \"{t}\""),
            None => name.clone(),
        };
        if let Some(r) = self.checked(format!("start a {what}")) {
            return r;
        }
        let (text, failed) = match kit.as_str() {
            "santa" => super::super::santa_tool::call(self.state, self.scope, &kit_args).await,
            "desk" => super::super::desk_tool::call(self.state, self.scope, &kit_args).await,
            _ => super::super::quizmaster_tools::call(self.state, self.scope, "pocket_create", &kit_args).await,
        };
        if failed {
            return fail(text);
        }
        let Some(code) = made_id(&kit, &text) else {
            return fail(format!("Nothing was started: {tool} didn't make one. It said: {text}"));
        };
        let can_end = kit != "quiz";
        let after = json!({"kit": kit, "code": code, "title": title, "can_end": can_end});
        let reply = format!("Started a {what} [{code}].\n{text}");
        self.applied("pocket_start", "pocket", Some(code), format!("started a {what}"), None, after, reply).await
    }
}

/// The code or draft id a kit tool's answer names: "Pocket app · Secret Santa [CODE] …", or a
/// quiz draft's `qd_…` id.
fn made_id(kit: &str, text: &str) -> Option<String> {
    if kit == "quiz" {
        let at = text.find("qd_")?;
        let id: String = text[at..].chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
        return (id.len() > 3).then_some(id);
    }
    if !text.starts_with("Pocket app · ") {
        return None;
    }
    let open = text.find('[')?;
    let close = open + text[open..].find(']')?;
    Some(text[open + 1..close].to_string()).filter(|c| !c.is_empty())
}

/// A pack's template and plan from the tool's arguments, as `POST /api/teams/from-template` makes it.
async fn pack_plan(args: &Value, tz: String) -> Result<(&'static crate::teams::templates::Template, crate::db::team_templates::Plan), String> {
    let Some(pack) = arg(args, "pack") else {
        return Err("pack is required: a ready-made team's id, e.g. inbox".into());
    };
    let Some(t) = crate::teams::templates::get(pack) else {
        let ids: Vec<String> = crate::teams::templates::all().iter().map(|t| t.id.clone()).collect();
        return Err(format!("There is no pack \"{pack}\". Packs: {}.", ids.join(", ")));
    };
    let mut req = Map::new();
    for (from, to) in [("name", "handle"), ("names", "names"), ("answers", "answers")] {
        if let Some(v) = args.get(from).filter(|v| !v.is_null()) {
            req.insert(to.into(), v.clone());
        }
    }
    match crate::server::teams::template_plan(t, &req, None, tz) {
        Ok(p) => Ok((t, p)),
        Err(r) => Err(format!("Nothing was installed: {}", read(r).await.err().unwrap_or_else(|| "that isn't valid".into()))),
    }
}

impl Planned {
    /// kg3b: what an earlier guide step makes or turns on, for later steps to name.
    pub(super) async fn add_guide(&mut self, tool: &str, args: &Value) {
        match tool {
            "team_create" => self.teams.extend(arg(args, "name").map(str::to_string)),
            "pack_install" => {
                if let Ok((_, plan)) = pack_plan(args, "UTC".into()).await {
                    if let Target::New { handle, .. } = &plan.target {
                        self.teams.push(handle.clone());
                    }
                    self.bots.extend(plan.bots.iter().map(|b| b.name.clone()));
                }
            }
            "pocket_set" | "kit_set" => {
                self.switches = true;
                if args["on"].as_bool() == Some(true) {
                    self.kits_on.push(if tool == "pocket_set" { "*".into() } else { arg(args, "kit").unwrap_or("").to_ascii_lowercase() });
                }
            }
            _ => {}
        }
    }
}

/// Whether a plan's step turns Pocket apps or a kit off while guests are in: it is filed as its
/// own request, with its own card, like a delete.
pub(super) async fn off_with_guests(state: &AppState, tool: &str, args: &Value) -> bool {
    if args["on"].as_bool() != Some(false) {
        return false;
    }
    match tool {
        "pocket_set" => guests(state, None).await > 0,
        "kit_set" => match arg(args, "kit").map(str::to_ascii_lowercase) {
            Some(k) if kits::plain_kit_ids().contains(&k.as_str()) => guests(state, Some(&k)).await > 0,
            _ => false,
        },
        _ => false,
    }
}

// Undo and confirm (the person's)

fn conflict(msg: impl Into<String>) -> Response {
    error(StatusCode::CONFLICT, msg)
}

/// Undo of `pocket_set` / `kit_set`: the value before, while the switch is still what the change
/// left. Kits it turns back off must have no guests in.
pub(super) async fn undo_switch(state: &AppState, a: &BotAction) -> Result<(), Response> {
    let now = pocket::stored_setting(&state.db).await;
    let after = a.after_json();
    let left = after["pocket_apps"].as_str().map(|v| Switch::parse_with(v, true).stored());
    if left.as_deref() != Some(now.as_str()) {
        return Err(conflict("Pocket apps were changed since, so they stay as they are now"));
    }
    let before = a.before_json();
    let Some(old) = before["pocket_apps"].as_str() else {
        return Err(conflict("the old Pocket apps setting is unreadable"));
    };
    let (was, is) = (Switch::parse_with(old, true), Switch::parse_with(&now, true));
    let mut joined = 0;
    for k in kits::kit_ids() {
        if is.allows(k) && !was.allows(k) {
            joined += guests(state, Some(k)).await;
        }
    }
    if joined > 0 {
        return Err(conflict(format!(
            "{} in a Pocket app it turned on, so it stays on; turn it off in {} once they're done",
            guests_text(joined),
            pocket::SWITCH_PAGE
        )));
    }
    save_settings(state, pocket_payload(old)).await.map_err(conflict)
}

/// Undo of `team_create`: the team goes while it is as the guide made it.
pub(super) async fn undo_team(state: &AppState, a: &BotAction) -> Result<(), Response> {
    let id = a.target_id.clone().unwrap_or_default();
    let Some(team) = state.db.get_team(&id).await.ok().flatten() else {
        return Err(conflict("the team no longer exists"));
    };
    let after = a.after_json();
    let members: Vec<String> = serde_json::from_str(&team.member_kwants).unwrap_or_default();
    let made: Vec<String> = serde_json::from_value(after["member_kwants"].clone()).unwrap_or_default();
    let mut changed = Vec::new();
    if after["name"].as_str() != Some(team.name.as_str()) {
        changed.push("it was renamed".to_string());
    }
    if after["lead_kwant_id"].as_str() != Some(team.lead_kwant_id.as_str()) {
        changed.push("it has a new lead".to_string());
    }
    let added = members.iter().filter(|m| !made.contains(m)).count();
    if added > 0 {
        changed.push(format!("{added} bot{} joined", if added == 1 { "" } else { "s" }));
    }
    if made.iter().any(|m| !members.contains(m)) {
        changed.push("bots left it".to_string());
    }
    if !changed.is_empty() {
        return Err(conflict(format!("the team {} changed since ({}), so it stays", team.name, super::and_list(&changed))));
    }
    match super::super::routes::delete_team(State(state.clone()), Path(id)).await {
        Ok(_) => Ok(()),
        Err(StatusCode::NOT_FOUND) => Err(conflict("the team no longer exists")),
        Err(s) => Err(s.into_response()),
    }
}

/// Undo of `pack_install`: everything it made goes (as a ready-made team's Undo), while none of
/// its new bots has done anything yet. Otherwise the pack stays, and the reply names the bot.
pub(super) async fn undo_pack(state: &AppState, a: &BotAction) -> Result<(), Response> {
    let created: Created = serde_json::from_value(a.after_json()).unwrap_or_default();
    for b in created.bots.iter().filter(|b| !b.existing) {
        match state.db.kwant_used_since_made(&b.id).await {
            Ok(None) => {}
            Ok(Some(why)) => {
                return Err(conflict(format!("{} is in use ({why}), so the pack stays; remove what you don't want on the Teams page", b.name)))
            }
            Err(_) => return Err(StatusCode::INTERNAL_SERVER_ERROR.into_response()),
        }
    }
    super::undo_template(state, a).await
}

/// Undo of `pocket_start`: the pocket ends while nobody has joined. A quiz draft has no end (see
/// `undo_blocked`).
pub(super) async fn undo_pocket(state: &AppState, a: &BotAction) -> Result<(), Response> {
    let code = a.target_id.clone().unwrap_or_default();
    let snap = match pocket::snapshot(state, &code).await {
        Ok(Some(s)) => s,
        Ok(None) => return Err(conflict("the pocket app is gone")),
        Err(e) => return Err(conflict(e.message)),
    };
    if snap.row.state != crate::db::pocket::OPEN {
        return Ok(());
    }
    let n = state.db.pocket_counts(&code).await.map(|c| c.players).unwrap_or(1);
    if n > 0 {
        return Err(conflict(format!(
            "{} joined, so it stays open; end it on its card",
            if n == 1 { "1 guest has".to_string() } else { format!("{n} guests have") }
        )));
    }
    pocket::end(state, &code).await.map(|_| ()).map_err(|e| conflict(e.message))
}

/// The person confirms turning Pocket apps (`pocket_off`) or one kit (`kit_off`) off while guests
/// were in: worked out again from the switch as it is now. Confirmed requests can't be undone.
pub(super) async fn confirm_off(state: &AppState, a: &BotAction) -> Result<(), Response> {
    let after = a.after_json();
    let value = if a.action == "pocket_off" {
        "off".to_string()
    } else {
        let kit = after["kit"].as_str().unwrap_or("");
        match kit_value(&pocket::stored_setting(&state.db).await, kit, false) {
            Ok(v) => v,
            // Off already: nothing left to do
            Err(()) => return Ok(()),
        }
    };
    save_settings(state, pocket_payload(&value)).await.map_err(conflict)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_kit_turns_on_and_off_in_the_list() {
        assert_eq!(kit_value("off", "santa", true), Ok("santa".into()));
        assert_eq!(kit_value("santa", "quiz", true), Ok("quiz,santa".into()));
        assert_eq!(kit_value("quiz,santa", "santa", false), Ok("quiz".into()));
        assert_eq!(kit_value("santa", "santa", false), Ok("off".into()));
        assert_eq!(kit_value("santa", "santa", true), Err(()));
        assert_eq!(kit_value("off", "santa", false), Err(()));
        let all_but = kit_value("on", "santa", false).unwrap();
        assert!(!all_but.split(',').any(|k| k == "santa"), "{all_but}");
        assert!(all_but.split(',').any(|k| k == "quiz") && all_but.split(',').any(|k| k == kits::MADE_ID), "{all_but}");
    }

    #[test]
    fn the_made_id_is_read_from_the_kit_tools_answer() {
        assert_eq!(made_id("santa", "Pocket app · Secret Santa [AB12CD] \"Office\" is open."), Some("AB12CD".into()));
        assert_eq!(made_id("santa", "Here are the rules: [..]"), None);
        assert_eq!(made_id("quiz", "Pocket app · Quiz draft qd_0123456789ab is Ready."), Some("qd_0123456789ab".into()));
    }
}
