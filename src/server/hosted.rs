//! kwant Cloud H1: what a hosted kwant (`KWNT_HOSTED=1`) refuses, and `GET /api/hosted`.
//!
//! The AI comes with the service there, and the service runs the server, so nobody can add an
//! account or key, sign an engine in, switch one off, move a bot to another engine, model or
//! account, or change the server. Every refusal is the same answer: 403 `hosted_locked`.
//!
//! The routes are refused by [`refused`], which refuses every write under [`ENGINE_PREFIXES`] unless
//! it is in [`OPEN`]: a route added later is locked until somebody decides. Code that changes these
//! things without going through a route asks the functions below.
//!
//! On a kwant you run yourself nothing here does anything.

use super::routes::SaveSettingsPayload;
use super::AppState;
use crate::db::space_move::{RowMap, SealedKeys, ACCOUNT_KEY};
use crate::db::DbError;
use axum::{
    extract::{MatchedPath, Request, State},
    http::{Method, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use serde_json::{json, Value};
use std::collections::BTreeMap;

/// The answer for anything about the AI: engines, accounts, keys, models.
pub const AI_INCLUDED: &str = "kwant Cloud includes the AI; nothing to set up here.";
/// The answer for anything about the server itself.
pub const MANAGED: &str = "kwant Cloud manages this setting.";
pub const CODE: &str = "hosted_locked";

/// Every write under these is refused, except [`OPEN`].
const ENGINE_PREFIXES: [&str; 2] = ["/api/profiles", "/api/engines"];

/// Writes that only read again: an account's status, its limits, what the engines answer.
const OPEN: [&str; 3] = ["/api/profiles/:id/check", "/api/profiles/:id/usage", "/api/engines/recheck"];

/// Writes that change the server: its version, where bots' commands run, what is installed on it. And
/// the export of everything: there the account page gives that file, also while the kwant is stopped.
const SERVER: [&str; 5] =
    ["/api/app/update/install", "/api/settings/computer", "/api/setup/install", "/api/setup/dictation", "/api/export/everything"];

type Sent = fn(&SaveSettingsPayload) -> Option<&str>;

/// The settings `POST /api/settings` refuses: each one adds an engine of the person's own.
pub const HOSTED_LOCKED: [(&str, Sent); 5] = [
    ("anthropic_api_key", |p| p.anthropic_api_key.as_deref()),
    ("xai_api_key", |p| p.xai_api_key.as_deref()),
    ("openai_api_key", |p| p.openai_api_key.as_deref()),
    ("mistral_api_key", |p| p.mistral_api_key.as_deref()),
    ("ollama_url", |p| p.ollama_url.as_deref()),
];

/// The one refusal, as a status and a body.
pub fn refusal(sentence: &str) -> (StatusCode, Json<Value>) {
    (StatusCode::FORBIDDEN, Json(json!({ "error": sentence, "code": CODE })))
}

/// `GET /api/hosted`: whether kwant Cloud runs this kwant, and what the app shows about it. What
/// this server doesn't know is `null`. It never calls out and never names the token.
pub async fn get(State(state): State<AppState>) -> Json<Value> {
    if !state.config.hosted {
        return Json(json!({ "hosted": false }));
    }
    Json(json!({
        "hosted": true,
        "name": null,
        "plan": null,
        "account_url": state.config.cloud_url,
        "support_grant": null,
        "ai": null,
    }))
}

/// The sentence a write to `route` (as registered, like `/api/profiles/:id`) is refused with.
fn locked_route(route: &str) -> Option<&'static str> {
    if SERVER.contains(&route) {
        return Some(MANAGED);
    }
    let under = |p: &str| route.strip_prefix(p).is_some_and(|rest| rest.is_empty() || rest.starts_with('/'));
    (ENGINE_PREFIXES.into_iter().any(under) && !OPEN.contains(&route)).then_some(AI_INCLUDED)
}

/// The refusal for a locked route, or `None`. Called last in [`super::spaces::row_guard`], so a
/// stranger still gets the sign-in answer, and keyed on the route axum matched, so no other
/// spelling of a path slips by. Not a layer of its own: every layer is copied onto every route.
pub fn refused(state: &AppState, req: &Request) -> Option<Response> {
    let reads = matches!(*req.method(), Method::GET | Method::HEAD | Method::OPTIONS);
    if !state.config.hosted || reads {
        return None;
    }
    let sentence = req.extensions().get::<MatchedPath>().and_then(|m| locked_route(m.as_str()))?;
    Some(refusal(sentence).into_response())
}

/// Whether saving `p` would change a locked setting. What the app sends back as it was shown it (a
/// masked key, an empty field, the same Ollama address) changes nothing.
pub async fn settings_locked(state: &AppState, p: &SaveSettingsPayload) -> bool {
    if !state.config.hosted {
        return false;
    }
    for (key, sent) in HOSTED_LOCKED {
        let Some(value) = sent(p).filter(|v| !v.is_empty() && !v.starts_with('•')) else { continue };
        if key != "ollama_url" || value != super::routes::ollama_url(state).await {
            return true;
        }
    }
    false
}

fn is_auto(model: &str) -> bool {
    let model = model.trim();
    model.is_empty() || model.eq_ignore_ascii_case("auto")
}

/// Whether a new bot asks for an engine, model or account of its own.
pub fn new_bot_locked(state: &AppState, model: &str, profile_id: Option<&str>, failover: Option<bool>) -> bool {
    state.config.hosted && (!is_auto(model) || profile_id.is_some() || failover == Some(false))
}

/// Whether an edit would change the bot's engine, model or account. `None` leaves one as it is.
pub async fn bot_edit_locked(
    state: &AppState,
    kwant_id: &str,
    model: &str,
    profile_id: Option<Option<&str>>,
    failover: Option<bool>,
) -> Result<bool, DbError> {
    if !state.config.hosted {
        return Ok(false);
    }
    let (Some(bot), Some((profile_now, failover_now))) = (state.db.get_kwant(kwant_id).await?, state.db.get_kwant_binding(kwant_id).await?)
    else {
        return Ok(false);
    };
    Ok(bot.preferred_model != model
        || profile_id.is_some_and(|p| p != profile_now.as_deref())
        || failover.is_some_and(|f| f != failover_now))
}

/// A space moved in keeps its bots, chats and connections. Its accounts stay where they were (the
/// answer names them as left) and its bots use the included AI.
pub fn strip_moved_space(rows: &mut BTreeMap<String, Vec<RowMap>>, keys: Option<&mut SealedKeys>) {
    for bot in rows.get_mut("kwants").into_iter().flatten() {
        bot.insert("preferred_model".into(), json!("auto"));
    }
    if let Some(keys) = keys {
        keys.accounts.clear();
        keys.covers.retain(|k| k.kind != ACCOUNT_KEY);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_engine_route_is_locked_until_somebody_opens_it() {
        for route in ["/api/profiles", "/api/profiles/:id", "/api/engines/:id", "/api/engines/:id/something-new"] {
            assert_eq!(locked_route(route), Some(AI_INCLUDED), "{route}");
        }
        for route in SERVER {
            assert_eq!(locked_route(route), Some(MANAGED), "{route}");
        }
        for route in OPEN.into_iter().chain(["/api/profilesque", "/api/kwants/:id", "/api/settings", "/api/app/update/check"]) {
            assert_eq!(locked_route(route), None, "{route}");
        }
    }
}
