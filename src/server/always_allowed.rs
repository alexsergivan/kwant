//! The person's list of "always allow" answers for one bot (25e): which tool runs without a card
//! in which conversation, and taking one or all of them back. Person-only (`auth::person_only`):
//! a bot's turn token, the chat API's keys and bots' own tools can't reach either route.
//!
//! - `GET /api/kwants/:id/always-allowed` → `[{tool_name, conversation, conversation_kind,
//!   conversation_label, created_at}]`, newest first.
//! - `DELETE /api/kwants/:id/always-allowed` with `{conversation, tool_name}` takes back that one,
//!   with `{}` all of them → `{revoked: <count>, always_allowed: [...what is left]}`. The very
//!   next call asks again, no restart needed.
//!
//! lighter-approvals: every row has `scope`. `"conversation"` rows are the ones above. `"bot"`
//! rows are bot-wide grants keyed to what a card said was risky: `{id, scope: "bot", kind: "host"
//! | "program" | "app_tool" | "prod_floor", target, label, tool_name, conversation: null, conversation_kind:
//! "bot", conversation_label: "every chat and routine", created_at}` (`value` repeats `target` for
//! older apps). `id` is a string (`bot:<kind>:<target>`); `label` finishes "won't ask again
//! before …". A `prod_floor` row (0.12.14) is one production floor kind in one space, target
//! `<space_id>:<kind>`, label such as "deleting data in song-studio". `DELETE` with `{id}` takes
//! back that row (also `{kind, value}`); `{}` takes back both
//! kinds.

use super::AppState;
use axum::{
    body::Bytes,
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use serde::Deserialize;
use serde_json::{json, Value};

const ONE_OR_ALL: &str = "send {\"id\"} (a row's id from the list), {\"conversation\", \"tool_name\"} or {\"kind\", \"value\"} (kind is host, program, app_tool or prod_floor) for one, or {} for all of them";

const REFUSAL: &str = "only the person sees and takes back \"always allow\" answers";

fn error(status: StatusCode, message: &str) -> Response {
    (status, Json(json!({"error": message}))).into_response()
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RevokeBody {
    id: Option<String>,
    conversation: Option<String>,
    tool_name: Option<String>,
    kind: Option<String>,
    value: Option<String>,
}

#[allow(clippy::result_large_err)]
async fn known_bot(state: &AppState, id: &str) -> Result<(), Response> {
    match state.db.space_of_kwant(id).await {
        Ok(Some(_)) => Ok(()),
        Ok(None) => Err(error(StatusCode::NOT_FOUND, "no such bot")),
        Err(e) => {
            tracing::warn!(kwant = %id, error = %e, "could not look up a bot for its \"always allow\" answers");
            Err(StatusCode::INTERNAL_SERVER_ERROR.into_response())
        }
    }
}

/// A bot-wide row's id: `bot:<kind>:<target>` (kind and target are its key, so no new column).
fn bot_row_id(kind: &str, target: &str) -> String {
    format!("bot:{kind}:{target}")
}

/// The kind and target a bot-wide row's id names; none for any other id.
fn parse_bot_row_id(id: &str) -> Option<(&str, &str)> {
    let (kind, target) = id.strip_prefix("bot:")?.split_once(':')?;
    (crate::mcp::risk_key::KINDS.contains(&kind) && !target.is_empty()).then_some((kind, target))
}

/// The name of the space a floor grant's target (`<space_id>:<kind>`) names, or "its space".
async fn space_name(state: &AppState, target: &str) -> String {
    let id = target.split_once(':').map_or(target, |(id, _)| id);
    match state.db.get_space(&crate::db::spaces::SpaceId::new(id)).await {
        Ok(Some(space)) if !space.name.trim().is_empty() => space.name,
        _ => "its space".to_string(),
    }
}

#[allow(clippy::result_large_err)]
async fn listed(state: &AppState, id: &str) -> Result<Value, Response> {
    let rows = async {
        let mut out: Vec<Value> = Vec::new();
        for row in state.db.list_bot_wide_allowed(id).await? {
            let key = crate::mcp::risk_key::RiskKey::new(&row.kind, &row.value);
            let mut label = key.map(|k| k.label()).unwrap_or_else(|| row.value.clone());
            // 0.12.14: a production floor grant names its space ("deleting data in song-studio")
            if row.kind == crate::mcp::risk_key::PROD_FLOOR {
                label = format!("{label} in {}", space_name(state, &row.value).await);
            }
            out.push(json!({
                "id": bot_row_id(&row.kind, &row.value),
                "scope": "bot",
                "kind": row.kind,
                "target": row.value,
                "value": row.value,
                "label": label,
                "tool_name": row.tool_name,
                "conversation": null,
                "conversation_kind": "bot",
                "conversation_label": "every chat and routine",
                "created_at": row.created_at,
            }));
        }
        for row in state.db.list_always_allowed(id).await? {
            let mut v = json!(row);
            v["scope"] = json!("conversation");
            out.push(v);
        }
        // Newest first across both kinds (RFC 3339 times sort as text)
        out.sort_by(|a, b| b["created_at"].as_str().cmp(&a["created_at"].as_str()));
        Ok::<_, crate::db::DbError>(out)
    };
    match rows.await {
        Ok(rows) => Ok(json!(rows)),
        Err(e) => {
            tracing::warn!(kwant = %id, error = %e, "could not list a bot's \"always allow\" answers");
            Err(StatusCode::INTERNAL_SERVER_ERROR.into_response())
        }
    }
}

/// `GET /api/kwants/:id/always-allowed`: the bot's "always allow" answers, as the person gave them.
/// Answers saved before this start are loaded first. A bot's own turn token gets 403, so a bot can't
/// read or take back its own; an unknown bot is a 404.
pub async fn list(State(state): State<AppState>, headers: HeaderMap, Path(id): Path<String>) -> Response {
    if let Err(r) = super::mcp_suggest::refuse_agent_tokens(&state, &headers, REFUSAL).await {
        return r;
    }
    if let Err(r) = known_bot(&state, &id).await {
        return r;
    }
    // Answers stored before this start are in memory too from here on
    state.broker.load_saved().await;
    match listed(&state, &id).await {
        Ok(v) => Json(v).into_response(),
        Err(r) => r,
    }
}

/// `DELETE /api/kwants/:id/always-allowed` with `{conversation, tool_name}` for one answer, or `{}` for
/// all of them: the bot asks again from its next call. `{revoked, always_allowed}` with what is left;
/// an empty body is a 400, so nothing is taken back by mistake.
pub async fn revoke(State(state): State<AppState>, headers: HeaderMap, Path(id): Path<String>, body: Bytes) -> Response {
    if let Err(r) = super::mcp_suggest::refuse_agent_tokens(&state, &headers, REFUSAL).await {
        return r;
    }
    // An empty body is not "all of them": the caller says so with `{}`
    let body: RevokeBody = match serde_json::from_slice(&body) {
        Ok(b) => b,
        Err(_) => return error(StatusCode::BAD_REQUEST, ONE_OR_ALL),
    };
    if let Err(r) = known_bot(&state, &id).await {
        return r;
    }
    // `{id}` names a bot-wide row by the id the list gave it
    let by_id = match body.id.as_deref() {
        Some(row) => match parse_bot_row_id(row) {
            Some(key) if body.conversation.is_none() && body.tool_name.is_none() && body.kind.is_none() && body.value.is_none() => Some(key),
            _ => return error(StatusCode::BAD_REQUEST, ONE_OR_ALL),
        },
        None => None,
    };
    let revoked = match (by_id, body.conversation.as_deref(), body.tool_name.as_deref(), body.kind.as_deref(), body.value.as_deref()) {
        (Some((kind, target)), ..) => state.broker.revoke_bot_wide(&id, kind, target).await.map(u64::from),
        (None, Some(conversation), Some(tool_name), None, None) => state.broker.revoke(&id, conversation, tool_name).await.map(u64::from),
        (None, None, None, Some(kind), Some(value)) if crate::mcp::risk_key::KINDS.contains(&kind) => {
            state.broker.revoke_bot_wide(&id, kind, value).await.map(u64::from)
        }
        (None, None, None, None, None) => state.broker.revoke_all(&id).await,
        _ => return error(StatusCode::BAD_REQUEST, ONE_OR_ALL),
    };
    let revoked = match revoked {
        Ok(n) => n,
        Err(e) => {
            // Taken out of memory already, so it asks again until a restart; say it may come back
            tracing::warn!(kwant = %id, error = %e, "could not remove a stored \"always allow\"");
            return error(StatusCode::INTERNAL_SERVER_ERROR, "it asks again now, but couldn't be removed for good: try again");
        }
    };
    tracing::info!(kwant = %id, revoked, one = body.id.is_some() || body.tool_name.is_some() || body.kind.is_some(), "the person took back \"always allow\" answers");
    match listed(&state, &id).await {
        Ok(left) => Json(json!({"revoked": revoked, "always_allowed": left})).into_response(),
        Err(r) => r,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bot_wide_rows_id_names_its_kind_and_target() {
        let id = bot_row_id("program", "docker ps");
        assert_eq!(id, "bot:program:docker ps");
        assert_eq!(parse_bot_row_id(&id), Some(("program", "docker ps")));
        assert_eq!(parse_bot_row_id("bot:app_tool:mcp__notion__search_pages"), Some(("app_tool", "mcp__notion__search_pages")));
        // 0.12.14: a production floor grant's target has its own colon
        let floor = bot_row_id("prod_floor", "spc_1:destructive");
        assert_eq!(parse_bot_row_id(&floor), Some(("prod_floor", "spc_1:destructive")));
        for bad in ["", "bot:", "bot:host:", "bot:email:a@b.c", "conv:x", "program:docker ps"] {
            assert_eq!(parse_bot_row_id(bad), None, "{bad}");
        }
    }
}
