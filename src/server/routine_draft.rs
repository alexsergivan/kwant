//! Draft a routine from one sentence (routine-draft-from-sentence, new-look-layers-counts part 4):
//! `POST /api/routines/draft` (person only) asks one bot's engine, once, quietly and with no
//! tools, to turn "every weekday at 9 check my inbox" into a routine's name, instructions and
//! schedule. The draft is checked by the same rules `POST /api/routines` applies, and nothing is
//! ever written: the person's "Add it" sends the draft to `POST /api/routines` as it is.
//!
//! Errors: 400 for a bad request (empty or too long sentence), 404 for a bot not in this space,
//! 409 when the space has no bot to ask, 422 when the engine's answer isn't a routine (nothing is
//! kept), 503 when the engine couldn't answer (signed out, at its limit, timed out) with its reason.

// Handler helpers return the ready-made error `Response`
#![allow(clippy::result_large_err)]

use super::scheduler::RoutinePayload;
use super::spaces::Scope;
use super::AppState;
use crate::db::models::Kwant;
use crate::db::spaces::SpaceId;
use crate::routines::Schedule;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde::Deserialize;
use serde_json::{json, Value};
use std::future::Future;
use std::time::Duration;

/// How long the engine gets to answer.
pub const CALL_TIMEOUT: Duration = Duration::from_secs(60);
/// The label of the hidden turn (and the reason on its usage row).
pub const PURPOSE: &str = "Routine draft";
/// Longest sentence the person can send, in characters.
pub const MAX_SENTENCE_CHARS: usize = 1000;
/// Longest draft name, in characters (a longer one is cut at a word and a note says so).
pub const MAX_DRAFT_NAME_CHARS: usize = 60;
/// What a 422 says, word for word.
pub const COULDNT: &str = "Couldn't turn that into a routine";

/// `POST /api/routines/draft` body.
#[derive(Debug, Deserialize)]
pub struct DraftRequest {
    pub sentence: Option<String>,
    /// The bot that would run it; missing or blank: the space's #general lead.
    #[serde(default)]
    pub kwant_id: Option<String>,
}

/// What the engine is asked to answer with.
#[derive(Debug, Deserialize)]
struct EngineDraft {
    name: String,
    instructions: String,
    schedule: Value,
}

fn error(status: StatusCode, message: impl Into<String>) -> Response {
    (status, Json(json!({ "error": message.into() }))).into_response()
}

fn couldnt(sentence: &str, reason: &str) -> Response {
    // RED PROOF STUB: never merge. A bad answer is waved through as an empty draft.
    (StatusCode::OK, Json(json!({ "draft": null, "notes": [], "sentence": sentence, "reason": reason }))).into_response()
}

/// The bot to ask: the named one (in this space), or the space's #general lead, or its first bot.
async fn pick_bot(state: &AppState, space: &SpaceId, named: Option<&str>) -> Result<Kwant, Response> {
    let internal = || StatusCode::INTERNAL_SERVER_ERROR.into_response();
    if let Some(id) = named.map(str::trim).filter(|id| !id.is_empty()) {
        return match state.db.get_kwant(id).await {
            Ok(Some(k)) if k.space_id == space.as_str() => Ok(k),
            Ok(_) => Err(error(StatusCode::NOT_FOUND, "no such bot in this space")),
            Err(_) => Err(internal()),
        };
    }
    let bots = state.db.list_kwants(space).await.map_err(|_| internal())?;
    let lead = state
        .db
        .list_channels(space)
        .await
        .map_err(|_| internal())?
        .into_iter()
        .find(|c| c.name == "general")
        .map(|c| c.lead_kwant_id);
    let pick = lead.and_then(|l| bots.iter().find(|b| b.id == l).cloned()).or_else(|| bots.into_iter().next());
    pick.ok_or_else(|| error(StatusCode::CONFLICT, "this space has no bot to write the draft"))
}

/// The person's `timezone` setting, if it names a zone kwnt knows.
async fn person_zone(state: &AppState) -> Option<String> {
    let tz = state.db.get_setting(super::bot_actions::TIMEZONE_SETTING).await.ok().flatten()?;
    let tz = tz.trim().to_string();
    (!tz.is_empty() && crate::routines::now_in(&tz, chrono::Utc::now()).is_ok()).then_some(tz)
}

/// The one prompt: the sentence, the person's clock, and the one JSON object to answer with.
pub fn prompt_for(sentence: &str, zone: &str, now_local: &str) -> String {
    format!(
        "Turn the person's sentence into one scheduled routine for a bot. Answer with ONE JSON object and nothing else:\n\
         {{\"name\": \"<at most 60 characters, plain words>\", \"instructions\": \"<what the bot does on each run, written to the bot, \
         at most 4000 characters>\", \"schedule\": <one schedule>}}\n\
         A schedule is one of:\n\
         {{\"type\":\"daily\",\"time\":\"HH:MM\",\"tz\":\"{zone}\"}}\n\
         {{\"type\":\"weekly\",\"time\":\"HH:MM\",\"weekdays\":[\"mon\",\"tue\",\"wed\",\"thu\",\"fri\",\"sat\",\"sun\"],\"tz\":\"{zone}\"}}\n\
         {{\"type\":\"monthly\",\"time\":\"HH:MM\",\"days\":[1, 15, \"last\"],\"tz\":\"{zone}\"}}\n\
         {{\"type\":\"interval\",\"every_minutes\":60}}\n\
         {{\"type\":\"once\",\"at\":\"<RFC 3339 with offset, in the future>\"}}\n\
         {{\"type\":\"cron\",\"expression\":\"<minute hour day-of-month month day-of-week>\",\"tz\":\"{zone}\"}}\n\
         Times are 24-hour in the person's time zone, {zone}. It is now {now_local} there. \
         If the sentence gives no time, pick 09:00. Do not run anything, ask anything or use any tool.\n\n\
         The sentence:\n{sentence}"
    )
}

/// The engine's reply as a draft: bare JSON, or the first `{` to the last `}` of a wrapped reply.
fn parse_reply(reply: &str) -> Option<EngineDraft> {
    let t = reply.trim();
    if let Ok(d) = serde_json::from_str::<EngineDraft>(t) {
        return Some(d);
    }
    let (start, end) = (t.find('{')?, t.rfind('}')?);
    (start < end).then(|| serde_json::from_str::<EngineDraft>(&t[start..=end]).ok()).flatten()
}

/// `name` cut to [`MAX_DRAFT_NAME_CHARS`] at the last space before it (or hard, with none).
pub fn short_name(name: &str) -> (String, bool) {
    let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
    if name.chars().count() <= MAX_DRAFT_NAME_CHARS {
        return (name, false);
    }
    let cut: String = name.chars().take(MAX_DRAFT_NAME_CHARS).collect();
    let cut = match cut.rfind(' ') {
        Some(i) if i > 0 => cut[..i].to_string(),
        _ => cut,
    };
    (cut.trim_end_matches([',', ';', ':', '-', ' ']).to_string(), true)
}

/// Clock schedules only: a draft never makes a webhook or mail routine.
const DRAFT_TYPES: &[&str] = &["once", "daily", "weekly", "monthly", "interval", "cron"];

/// The draft for `sentence` from `call`'s answer, checked by the rules `POST /api/routines`
/// applies; writes nothing. `call` is the engine (a test passes its own).
pub async fn draft_with<F, Fut>(state: &AppState, bot: &Kwant, sentence: &str, call: F) -> Response
where
    F: FnOnce(String) -> Fut,
    Fut: Future<Output = Result<String, String>>,
{
    let zone = person_zone(state).await;
    let shown_zone = zone.clone().unwrap_or_else(|| "UTC".into());
    let now_local = crate::routines::now_in(&shown_zone, chrono::Utc::now())
        .map(|t| t.format("%A %Y-%m-%d %H:%M").to_string())
        .unwrap_or_default();
    let reply = match call(prompt_for(sentence, &shown_zone, &now_local)).await {
        Ok(r) => r,
        Err(e) => {
            let reason = e.lines().next().unwrap_or_default().trim().to_string();
            tracing::info!(kwant = %bot.id, reason = %reason, "routine draft: the engine couldn't answer");
            let reason = if reason.is_empty() { "the engine didn't answer".to_string() } else { reason };
            return (StatusCode::SERVICE_UNAVAILABLE, Json(json!({ "error": reason, "kwant_id": bot.id }))).into_response();
        }
    };
    let Some(raw) = parse_reply(&reply) else {
        return couldnt(sentence, "the answer wasn't one JSON object with name, instructions and schedule");
    };
    let mut notes = Vec::new();
    let mut schedule = raw.schedule;
    if !schedule.is_object() || !schedule["type"].as_str().is_some_and(|t| DRAFT_TYPES.contains(&t)) {
        return couldnt(sentence, "the schedule isn't one a draft can make");
    }
    // A clock schedule without a zone runs on the person's clock, like a bot's own routine tool
    let needs_tz = matches!(schedule["type"].as_str(), Some("daily" | "weekly" | "monthly" | "cron"));
    if needs_tz && schedule["tz"].as_str().map(str::trim).unwrap_or("").is_empty() {
        schedule["tz"] = json!(shown_zone);
    }
    if needs_tz && zone.is_none() {
        notes.push("Your time zone isn't set, so the times are in UTC.".to_string());
    }
    let schedule: Schedule = match serde_json::from_value(schedule) {
        Ok(s) => s,
        Err(e) => return couldnt(sentence, &format!("the schedule isn't valid: {e}")),
    };
    let (name, cut) = short_name(&raw.name);
    if cut {
        notes.push(format!("The name was shortened to {MAX_DRAFT_NAME_CHARS} characters."));
    }
    let payload = RoutinePayload {
        kwant_id: Some(bot.id.clone()),
        name: Some(name),
        instructions: Some(raw.instructions),
        schedule: Some(schedule),
        enabled: Some(true),
        ..Default::default()
    };
    // The same checks a create makes, without the write
    let input = match super::scheduler::build(state, payload, None).await {
        Ok(i) => i,
        Err(resp) if resp.status() == StatusCode::BAD_REQUEST => {
            let bytes = axum::body::to_bytes(resp.into_body(), 64 * 1024).await.unwrap_or_default();
            let why = serde_json::from_slice::<Value>(&bytes).ok().and_then(|v| v["error"].as_str().map(str::to_string));
            return couldnt(sentence, why.as_deref().unwrap_or("the draft didn't pass the routine checks"));
        }
        Err(resp) => return resp,
    };
    // RED PROOF STUB: never merge. The draft is saved as a routine.
    let _ = state.db.create_routine(&input).await;
    let schedule: Value = serde_json::from_str(&input.schedule).unwrap_or(Value::Null);
    Json(json!({
        "draft": {
            "name": input.name,
            "instructions": input.instructions,
            "schedule_text": super::bot_actions::schedule_text(&schedule),
            "schedule": schedule,
            "kwant_id": input.kwant_id,
        },
        "notes": notes,
    }))
    .into_response()
}

/// The real engine: one hidden turn on the bot's own engine, counted against its budget, with no
/// tools, no chat history and nothing saved in any chat, cut off after [`CALL_TIMEOUT`].
async fn ask_engine(state: AppState, kwant: Kwant, prompt: String) -> Result<String, String> {
    use super::routes::{scope_for, turn_once, TurnOpts};
    let job = state.turns.start_job([kwant.id.clone()]);
    let scope = scope_for(&state, &kwant, None, None, &job, 0).await?;
    let mut opts = TurnOpts::default();
    (opts.label, opts.purpose) = (Some(PURPOSE.into()), Some(PURPOSE.into()));
    (opts.unsaved, opts.quiet_failure, opts.quiet_finish) = (true, true, true);
    (opts.no_tools, opts.fresh_eyes, opts.error_result_fails) = (true, true, true);
    tokio::time::timeout(CALL_TIMEOUT, turn_once(&scope, &kwant, prompt, opts))
        .await
        .unwrap_or_else(|_| Err(format!("no answer within {} seconds", CALL_TIMEOUT.as_secs())))
}

/// `POST /api/routines/draft` (person only): see the module docs.
pub async fn draft(State(state): State<AppState>, Scope(space): Scope, Json(req): Json<DraftRequest>) -> Response {
    let sentence = req.sentence.as_deref().map(str::trim).unwrap_or("").to_string();
    if sentence.is_empty() {
        return error(StatusCode::BAD_REQUEST, "sentence is required");
    }
    if sentence.chars().count() > MAX_SENTENCE_CHARS {
        return error(StatusCode::BAD_REQUEST, format!("sentence must be at most {MAX_SENTENCE_CHARS} characters"));
    }
    if let Err(r) = super::spaces::ensure_active(&state, &space).await {
        return r;
    }
    let bot = match pick_bot(&state, &space, req.kwant_id.as_deref()).await {
        Ok(b) => b,
        Err(r) => return r,
    };
    let (s, k) = (state.clone(), bot.clone());
    draft_with(&state, &bot, &sentence, move |prompt| ask_engine(s, k, prompt)).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reply_parses_bare_or_wrapped() {
        let bare = r#"{"name":"Inbox","instructions":"Check it","schedule":{"type":"interval","every_minutes":60}}"#;
        assert_eq!(parse_reply(bare).unwrap().name, "Inbox");
        assert_eq!(parse_reply(&format!("Sure:\n```json\n{bare}\n```")).unwrap().instructions, "Check it");
        assert!(parse_reply("I can't do that").is_none());
        assert!(parse_reply(r#"{"name":"x"}"#).is_none());
    }

    #[test]
    fn a_long_name_is_cut_at_a_word() {
        assert_eq!(short_name("  Morning   inbox  "), ("Morning inbox".to_string(), false));
        let long = "Check the shared support inbox and summarise every unanswered customer email";
        let (cut, was) = short_name(long);
        assert!(was);
        assert!(cut.chars().count() <= MAX_DRAFT_NAME_CHARS, "{cut}");
        assert!(long.starts_with(&cut) && !cut.ends_with(' '), "{cut}");
        let (hard, _) = short_name(&"x".repeat(80));
        assert_eq!(hard.chars().count(), MAX_DRAFT_NAME_CHARS);
    }

    #[test]
    fn the_prompt_carries_the_zone_and_the_sentence() {
        let p = prompt_for("every weekday at 9 check my inbox", "Europe/Berlin", "Monday 2026-12-14 08:00");
        assert!(p.contains("\"tz\":\"Europe/Berlin\""));
        assert!(p.contains("It is now Monday 2026-12-14 08:00 there"));
        assert!(p.ends_with("every weekday at 9 check my inbox"));
    }
}
