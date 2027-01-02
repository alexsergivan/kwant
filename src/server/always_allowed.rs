//! The person's list of "always allow" answers for one bot (25e): which tool runs without a card
//! in which conversation, and taking one or all of them back. Person-only (`auth::person_only`):
//! a bot's turn token, the chat API's keys and bots' own tools can't reach either route.
//!
//! - `GET /api/kwants/:id/always-allowed` → `[{tool_name, conversation, conversation_kind,
//!   conversation_label, created_at}]`, newest first.
//! - `DELETE /api/kwants/:id/always-allowed` with `{conversation, tool_name}` takes back that one,
//!   with `{}` all of them → `{revoked: <count>, always_allowed: [...what is left], still_allowed}`. The
//!   very next call asks again, no restart needed, unless another answer still covers something the
//!   one taken back did: then `still_allowed` is true, and the app doesn't say that it asks again.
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
//!
//! team-always-allow: `"team"` rows are grants pressed on a card in a team's chat, for every bot in
//! that team; each member bot lists them: `{id: "team:<team_id>:<kind>:<target>", scope: "team",
//! team_id, team_name, kind, target, value, label, tool_name, conversation: null, conversation_kind:
//! "team", conversation_label: "every bot in <team>", created_at}`. `DELETE` with that `{id}` takes it
//! back for the whole team; `{}` also takes back the team rows that cover this bot.
//!
//! An app's tool that runs other actions (`mcp::app_actions`) is listed by the action it was
//! answered for: `tool_name` (a conversation row) or `target` is `<tool>#<action>`, and `label`,
//! which such a conversation row has too, names it ("using Gmail: fetch emails"). An answer from
//! before that, for the whole tool, says what it still covers ("reading from your connected apps");
//! one for a tool that runs any code, or whose call doesn't show what will run, covers nothing now,
//! so it isn't listed.
//!
//! "Always allow any file" is one conversation row for claude's four file tools: `tool_name`
//! `any file`, `label` "writing or editing any file". An older answer for one of them keeps its own
//! row and covers only that tool. A row for `Bash` has a `label` too ("running any command").
//!
//! yes-once-for-the-same-update: kind `"update"` is no tool's. It is the person's standing yes to
//! updates of one public address ([`super::standing_yes`]), as a team or a bot row with `name`,
//! `address` and `until` (when it ends by itself) too: `{id: "team:<team_id>:update:<address>",
//! kind: "update", target: <address>, name, address, until, label: "updating <name>", tool_name:
//! "ask_user", …}`. It is taken back like the others, and then the lines in the chat about it say so.

use super::AppState;
use crate::mcp::builtin_tools::ANY_FILE;
use crate::db::standing_yes::{ends, Who, KIND as UPDATE};
use axum::{
    body::Bytes,
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use chrono::{DateTime, Utc};
use serde::Deserialize;
use serde_json::{json, Value};

const ONE_OR_ALL: &str = "send {\"id\"} (a row's id from the list, bot or team), {\"conversation\", \"tool_name\"} or {\"kind\", \"value\"} (kind is host, program, app_tool, prod_floor or update) for one, or {} for all of them";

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

/// The kinds a row can have: what the broker lets run, and a standing yes to updates, which it
/// never sees.
fn listed_kind(kind: &str) -> bool {
    kind == UPDATE || crate::mcp::risk_key::KINDS.contains(&kind)
}

/// The id of `who`'s row.
pub fn row_id(who: &Who, kind: &str, target: &str) -> String {
    match who {
        Who::Team(team) => team_row_id(team, kind, target),
        Who::Bot(_) => bot_row_id(kind, target),
    }
}

/// A bot-wide row's id: `bot:<kind>:<target>` (kind and target are its key, so no new column).
fn bot_row_id(kind: &str, target: &str) -> String {
    format!("bot:{kind}:{target}")
}

/// The kind and target a bot-wide row's id names; none for any other id.
fn parse_bot_row_id(id: &str) -> Option<(&str, &str)> {
    let (kind, target) = id.strip_prefix("bot:")?.split_once(':')?;
    (listed_kind(kind) && !target.is_empty()).then_some((kind, target))
}

/// A team-wide row's id: `team:<team_id>:<kind>:<target>`.
fn team_row_id(team_id: &str, kind: &str, target: &str) -> String {
    format!("team:{team_id}:{kind}:{target}")
}

/// The team, kind and target a team-wide row's id names; none for any other id.
fn parse_team_row_id(id: &str) -> Option<(&str, &str, &str)> {
    let (team, rest) = id.strip_prefix("team:")?.split_once(':')?;
    let (kind, target) = rest.split_once(':')?;
    (!team.is_empty() && listed_kind(kind) && !target.is_empty()).then_some((team, kind, target))
}

/// What a grant's row says it allows: the key's own words, and a floor grant names its space
/// ("deleting data in song-studio", 0.12.14). `name`: what a standing yes to updates calls its thing.
async fn grant_label(state: &AppState, kind: &str, value: &str, name: Option<&str>) -> String {
    if kind == UPDATE {
        return format!("updating {}", name.unwrap_or(value));
    }
    let key = crate::mcp::risk_key::RiskKey::new(kind, value);
    let label = key.map(|k| k.label()).unwrap_or_else(|| value.to_string());
    if kind == crate::mcp::risk_key::PROD_FLOOR {
        return format!("{label} in {}", space_name(state, value).await);
    }
    label
}

/// Adds `name`, `address` and `until` to the row of a standing yes to updates: the only kind that
/// ends by itself.
fn name_update(row: &mut Value, kind: &str, address: &str, name: Option<&str>, since: DateTime<Utc>) {
    if kind == UPDATE {
        row["name"] = json!(name.unwrap_or(address));
        row["address"] = json!(address);
        row["until"] = json!(ends(since));
    }
}

/// The name of the space a floor grant's target (`<space_id>:<kind>`) names, or "its space".
async fn space_name(state: &AppState, target: &str) -> String {
    let id = target.split_once(':').map_or(target, |(id, _)| id);
    match state.db.get_space(&crate::db::spaces::SpaceId::new(id)).await {
        Ok(Some(space)) if !space.name.trim().is_empty() => space.name,
        _ => "its space".to_string(),
    }
}

/// Whether a kept answer still lets anything run: one for a tool that runs any code, or steps its
/// call doesn't show, doesn't. Nor does one for claude's tool that starts several helpers.
fn still_covers(tool_name: &str) -> bool {
    use crate::mcp::app_actions::{runs_named_actions, runs_other_actions, split_target, HELPERS};
    let Some((server, tool)) = crate::mcp::split_tool_name(split_target(tool_name).0) else { return tool_name != HELPERS };
    server == crate::mcp::SELF_SERVER_NAME || !runs_other_actions(tool) || runs_named_actions(tool)
}

/// What a conversation row allows, in words, where the tool's own name says too little: any
/// command, any file, the action of an app's tool. None for every other tool, which the app names
/// itself.
fn chat_label(tool_name: &str) -> Option<String> {
    match tool_name {
        "Bash" => Some("running any command".into()),
        ANY_FILE => Some("writing or editing any file".into()),
        // From before one answer covered them all
        "Write" => Some("writing any file".into()),
        "Edit" | "MultiEdit" => Some("editing any file".into()),
        "NotebookEdit" => Some("editing any notebook".into()),
        _ => action_label(tool_name),
    }
}

/// [`chat_label`] for an app's tool that runs other actions.
fn action_label(tool_name: &str) -> Option<String> {
    use crate::mcp::app_actions::{runs_named_actions, split_target};
    let (server, tool) = crate::mcp::split_tool_name(split_target(tool_name).0)?;
    (server != crate::mcp::SELF_SERVER_NAME && runs_named_actions(tool)).then(|| crate::mcp::risk_key::RiskKey::new("app_tool", tool_name).map(|k| k.label()))?
}

/// Whether one of a bot's listed answers still lets something run that the one just taken back did.
/// `conversation`: the one chat that answer was for, else it counted in every chat.
fn another_covers(rows: &Value, kind: &str, target: &str, conversation: Option<&str>) -> bool {
    rows.as_array().into_iter().flatten().any(|row| {
        let (row_kind, row_target) = match row["scope"].as_str() {
            Some("conversation") => (Some("app_tool"), row["tool_name"].as_str()),
            _ => (row["kind"].as_str(), row["target"].as_str()),
        };
        let there = conversation.is_none() || row["conversation"].is_null() || row["conversation"].as_str() == conversation;
        there && row_kind == Some(kind) && row_target.is_some_and(|t| crate::mcp::app_actions::still_lets(t, target))
    })
}

/// [`another_covers`] for a team's answer: any bot of the team may have another one. True when
/// that can't be read, so that nothing untrue is said.
async fn another_covers_in_team(state: &AppState, team: &str, kind: &str, target: &str) -> bool {
    let Ok(Some(team)) = state.db.get_team(team).await else { return true };
    let mut bots: Vec<String> = serde_json::from_str(&team.member_kwants).unwrap_or_default();
    bots.push(team.lead_kwant_id);
    for bot in bots {
        match listed(state, &bot).await {
            Ok(rows) if !another_covers(&rows, kind, target, None) => {}
            _ => return true,
        }
    }
    false
}

#[allow(clippy::result_large_err)]
async fn listed(state: &AppState, id: &str) -> Result<Value, Response> {
    let rows = async {
        let mut out: Vec<Value> = Vec::new();
        for row in state.db.list_team_wide_allowed(id).await? {
            if row.kind == "app_tool" && !still_covers(&row.value) {
                continue;
            }
            let label = grant_label(state, &row.kind, &row.value, row.label.as_deref()).await;
            let mut v = json!({
                "id": team_row_id(&row.team_id, &row.kind, &row.value),
                "scope": "team",
                "team_id": row.team_id,
                "team_name": row.team_name,
                "kind": row.kind,
                "target": row.value,
                "value": row.value,
                "label": label,
                "tool_name": row.tool_name,
                "conversation": null,
                "conversation_kind": "team",
                "conversation_label": format!("every bot in {}", row.team_name),
                "created_at": row.created_at,
            });
            name_update(&mut v, &row.kind, &row.value, row.label.as_deref(), row.created_at);
            out.push(v);
        }
        for row in state.db.list_bot_wide_allowed(id).await? {
            if row.kind == "app_tool" && !still_covers(&row.value) {
                continue;
            }
            let label = grant_label(state, &row.kind, &row.value, row.label.as_deref()).await;
            let mut v = json!({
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
            });
            name_update(&mut v, &row.kind, &row.value, row.label.as_deref(), row.created_at);
            out.push(v);
        }
        for row in state.db.list_always_allowed(id).await? {
            if !still_covers(&row.tool_name) {
                continue;
            }
            let mut v = json!(row);
            v["scope"] = json!("conversation");
            if let Some(label) = chat_label(&row.tool_name) {
                v["label"] = json!(label);
            }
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

/// The standing yeses to updates that cover this bot, by whose they are and their address.
async fn standing_yeses(state: &AppState, id: &str) -> Vec<(Who, String)> {
    let team = state.db.list_team_wide_allowed(id).await.unwrap_or_default();
    let own = state.db.list_bot_wide_allowed(id).await.unwrap_or_default();
    let team = team.into_iter().filter(|r| r.kind == UPDATE).map(|r| (Who::Team(r.team_id), r.value));
    team.chain(own.into_iter().filter(|r| r.kind == UPDATE).map(|r| (Who::Bot(id.to_string()), r.value))).collect()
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
    let only_id = body.conversation.is_none() && body.tool_name.is_none() && body.kind.is_none() && body.value.is_none();
    // team-always-allow: `{id}` of a team row takes it back for the whole team. Only one this bot's
    // list shows (a team it is in), so a bot's settings can't reach another team's grants
    if let Some((team, kind, target)) = body.id.as_deref().and_then(parse_team_row_id) {
        if !only_id {
            return error(StatusCode::BAD_REQUEST, ONE_OR_ALL);
        }
        let covers = match state.db.list_team_wide_allowed(&id).await {
            Ok(rows) => rows.iter().any(|r| r.team_id == team && r.kind == kind && r.value == target),
            Err(e) => {
                tracing::warn!(kwant = %id, error = %e, "could not list a bot's team-wide \"always allow\" answers");
                return StatusCode::INTERNAL_SERVER_ERROR.into_response();
            }
        };
        // A line in the chat takes a standing yes back also after its bot left the team
        let who = Who::Team(team.to_string());
        let covers = covers || (kind == UPDATE && state.db.has_line_of(&id, &who, target).await.unwrap_or(false));
        let revoked = if covers { state.broker.revoke_team_wide(team, kind, target).await.map(u64::from) } else { Ok(0) };
        let revoked = match revoked {
            Ok(n) => n,
            Err(e) => {
                tracing::warn!(kwant = %id, team, error = %e, "could not remove a team-wide \"always allow\"");
                return error(StatusCode::INTERNAL_SERVER_ERROR, "it couldn't be removed: try again");
            }
        };
        if covers && kind == UPDATE {
            super::standing_yes::taken_back(&state, &who, target).await;
        }
        tracing::info!(kwant = %id, team, revoked, "the person took back a team-wide \"always allow\"");
        let still_allowed = another_covers_in_team(&state, team, kind, target).await;
        return match listed(&state, &id).await {
            Ok(left) => Json(json!({"revoked": revoked, "always_allowed": left, "still_allowed": still_allowed})).into_response(),
            Err(r) => r,
        };
    }
    // `{id}` names a bot-wide row by the id the list gave it
    let by_id = match body.id.as_deref() {
        Some(row) => match parse_bot_row_id(row) {
            Some(key) if only_id => Some(key),
            _ => return error(StatusCode::BAD_REQUEST, ONE_OR_ALL),
        },
        None => None,
    };
    // The standing yeses to updates this takes back: their lines in the chat say so afterwards
    let updates: Vec<(Who, String)> = match (by_id, body.kind.as_deref(), body.value.as_deref()) {
        (Some((UPDATE, address)), ..) | (None, Some(UPDATE), Some(address)) => vec![(Who::Bot(id.clone()), address.to_string())],
        (None, None, None) if body.conversation.is_none() && body.tool_name.is_none() => standing_yeses(&state, &id).await,
        _ => Vec::new(),
    };
    let revoked = match (by_id, body.conversation.as_deref(), body.tool_name.as_deref(), body.kind.as_deref(), body.value.as_deref()) {
        (Some((kind, target)), ..) => state.broker.revoke_bot_wide(&id, kind, target).await.map(u64::from),
        (None, Some(conversation), Some(tool_name), None, None) => state.broker.revoke(&id, conversation, tool_name).await.map(u64::from),
        (None, None, None, Some(kind), Some(value)) if listed_kind(kind) => {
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
    for (who, address) in &updates {
        super::standing_yes::taken_back(&state, who, address).await;
    }
    tracing::info!(kwant = %id, revoked, one = body.id.is_some() || body.tool_name.is_some() || body.kind.is_some(), "the person took back \"always allow\" answers");
    match listed(&state, &id).await {
        Ok(left) => {
            let still_allowed = match (by_id, body.kind.as_deref(), body.value.as_deref(), body.tool_name.as_deref()) {
                (Some((kind, target)), ..) | (None, Some(kind), Some(target), _) => another_covers(&left, kind, target, None),
                (None, _, _, Some(tool_name)) => another_covers(&left, "app_tool", tool_name, body.conversation.as_deref()),
                _ => false,
            };
            Json(json!({"revoked": revoked, "always_allowed": left, "still_allowed": still_allowed})).into_response()
        }
        Err(r) => r,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_taken_back_answer_asks_again_only_when_no_other_one_covers_it() {
        const MULTI: &str = "mcp__composio__COMPOSIO_MULTI_EXECUTE_TOOL";
        let (read, send) = (format!("{MULTI}#GMAIL_FETCH_EMAILS"), format!("{MULTI}#GMAIL_SEND_EMAIL"));
        let wide = |scope: &str, kind: &str, target: &str| json!([{"scope": scope, "kind": kind, "target": target, "tool_name": "x", "conversation": null}]);
        let chat = |tool: &str| json!([{"scope": "conversation", "tool_name": tool, "conversation": "c1"}]);
        for (left, target, conversation, covered) in [
            // An older answer for reading still covers the read, not the send
            (wide("bot", "app_tool", MULTI), &read, None, true),
            (wide("team", "app_tool", MULTI), &read, None, true),
            (wide("bot", "app_tool", MULTI), &send, None, false),
            // The same answer kept for the team, or for one chat
            (wide("team", "app_tool", &read), &read, None, true),
            (chat(&read), &read, None, true),
            (chat(&read), &read, Some("c1"), true),
            (chat(&read), &read, Some("c2"), false),
            (wide("bot", "app_tool", &read), &read, Some("c2"), true),
            (wide("bot", "app_tool", &send), &read, None, false),
            (wide("bot", "program", &read), &read, None, false),
            (json!([]), &read, None, false),
        ] {
            assert_eq!(another_covers(&left, "app_tool", target, conversation), covered, "{left} {target} {conversation:?}");
        }
        assert!(another_covers(&wide("team", "program", "docker ps"), "program", "docker ps", None));
    }

    #[test]
    fn a_team_rows_id_names_its_team_kind_and_target() {
        let id = team_row_id("t-1", "prod_floor", "spc_default:push_main");
        assert_eq!(id, "team:t-1:prod_floor:spc_default:push_main");
        assert_eq!(parse_team_row_id(&id), Some(("t-1", "prod_floor", "spc_default:push_main")));
        assert_eq!(parse_team_row_id("team:t-1:nope:x"), None);
        assert_eq!(parse_team_row_id("team::host:a.example"), None);
        assert_eq!(parse_team_row_id("bot:host:a.example"), None);
        assert_eq!(parse_bot_row_id(&id), None, "a team row is never read as a bot row");
        // A standing yes to updates: an address may have a port, so a colon of its own
        let update = row_id(&Who::Team("t-1".into()), UPDATE, "skyharbor.example:8443/play");
        assert_eq!(parse_team_row_id(&update), Some(("t-1", "update", "skyharbor.example:8443/play")));
        assert_eq!(parse_bot_row_id(&row_id(&Who::Bot("b".into()), UPDATE, "skyharbor.example")), Some(("update", "skyharbor.example")));
        assert!(!crate::mcp::risk_key::KINDS.contains(&UPDATE), "it lets no tool run");
    }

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
