//! MCP server registry and per-kwant assignment endpoints. Contract: docs/mcp-api.md.

use super::auth::is_signed_in;
use super::device_link::only_signed_in;
use super::spaces::Scope;
use super::{mcp_oauth::{self, TokenUse}, AppState};
use crate::db::spaces::SpaceId;
use crate::db::{models::McpServer, DbError};
use crate::mcp::{self, McpClient, McpError, McpServerInput, McpServerView};
use axum::{
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    Json,
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::time::Instant;

type ApiError = (StatusCode, Json<Value>);
type ApiResult<T> = Result<Json<T>, ApiError>;

fn err(status: StatusCode, message: impl Into<String>) -> ApiError {
    (status, Json(json!({ "error": message.into() })))
}

const NAME_TAKEN: &str = "an MCP server with that name already exists";

pub(super) fn db_err(e: DbError) -> ApiError {
    if let DbError::Sqlx(sqlx::Error::Database(ref d)) = e {
        if d.is_unique_violation() {
            return err(StatusCode::CONFLICT, NAME_TAKEN);
        }
    }
    tracing::warn!(error = %e, "MCP registry database error");
    err(StatusCode::INTERNAL_SERVER_ERROR, "database error")
}

/// Which kwants have each server off. A read failure shows no opt-outs rather than failing the list.
async fn opt_outs(state: &AppState, space: &SpaceId) -> std::collections::HashMap<String, Vec<String>> {
    state.db.list_mcp_kwant_opt_outs(space).await.unwrap_or_else(|e| {
        tracing::warn!(error = %e, "could not read MCP kwant opt-outs");
        Default::default()
    })
}

/// The API view of `server`, with its sign-in status.
pub(super) async fn view(state: &AppState, server: &McpServer) -> McpServerView {
    let mut view = McpServerView::from(server);
    view.oauth = mcp_oauth::statuses(state).await.remove(&server.id).unwrap_or_default();
    let space = state.db.space_of_mcp_server(&server.id).await.ok().flatten().unwrap_or_else(SpaceId::default_space);
    view.disabled_for_kwants = opt_outs(state, &space).await.remove(&server.id).unwrap_or_default();
    state.device_links.fill_views(std::slice::from_mut(&mut view)).await;
    view
}

/// The space's servers. Those shared from a Mac are listed for the signed-in person only.
pub async fn list_servers(State(state): State<AppState>, headers: HeaderMap, Scope(space): Scope) -> ApiResult<Vec<McpServerView>> {
    let mut servers = state.db.list_mcp_servers(&space).await.map_err(db_err)?;
    let person = is_signed_in(&state, &headers);
    servers.retain(|s| person || !s.is_device());
    let mut statuses = mcp_oauth::statuses(&state).await;
    let mut opt_outs = opt_outs(&state, &space).await;
    let mut views: Vec<McpServerView> = servers
        .iter()
        .map(|s| McpServerView {
            oauth: statuses.remove(&s.id).unwrap_or_default(),
            disabled_for_kwants: opt_outs.remove(&s.id).unwrap_or_default(),
            ..McpServerView::from(s)
        })
        .collect();
    state.device_links.fill_views(&mut views).await;
    Ok(Json(views))
}

pub async fn get_server(State(state): State<AppState>, headers: HeaderMap, Path(id): Path<String>) -> ApiResult<McpServerView> {
    match state.db.get_mcp_server(&id).await.map_err(db_err)? {
        Some(s) => {
            if s.is_device() {
                only_signed_in(&state, &headers)?;
            }
            Ok(Json(view(&state, &s).await))
        }
        None => Err(err(StatusCode::NOT_FOUND, "MCP server not found")),
    }
}

/// Two server names a bot could not tell apart: equal ignoring case and surrounding spaces (the
/// rule `mcp_suggest::free_name` uses for directory installs).
fn same_server_name(a: &str, b: &str) -> bool {
    a.trim().eq_ignore_ascii_case(b.trim())
}

/// The same 409 as the unique index when another server in `space` (not `except`, the one being
/// edited) already has `name` in another case. The index only catches an exact match.
async fn check_name_free(state: &AppState, space: &SpaceId, name: &str, except: Option<&str>) -> Result<(), ApiError> {
    let servers = state.db.list_mcp_servers(space).await.map_err(db_err)?;
    if servers.iter().any(|s| Some(s.id.as_str()) != except && same_server_name(&s.name, name)) {
        return Err(err(StatusCode::CONFLICT, NAME_TAKEN));
    }
    Ok(())
}

pub async fn create_server(
    State(state): State<AppState>,
    Scope(space): Scope,
    Json(input): Json<McpServerInput>,
) -> ApiResult<McpServerView> {
    let server = mcp::build_server(input, None).map_err(|m| err(StatusCode::BAD_REQUEST, m))?;
    check_name_free(&state, &space, &server.name, None).await?;
    let created = state.db.create_mcp_server(&space, &server).await.map_err(db_err)?;
    Ok(Json(McpServerView::from(&created)))
}

pub async fn update_server(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Json(input): Json<McpServerInput>,
) -> ApiResult<McpServerView> {
    let existing = state
        .db
        .get_mcp_server(&id)
        .await
        .map_err(db_err)?
        .ok_or_else(|| err(StatusCode::NOT_FOUND, "MCP server not found"))?;
    if existing.is_device() {
        only_signed_in(&state, &headers)?;
    }
    let server = mcp::build_server(input, Some(&existing)).map_err(|m| err(StatusCode::BAD_REQUEST, m))?;
    // Only a new name is checked, so a case-only pair saved before this rule can still be edited and switched
    if server.name != existing.name {
        let space = state.db.space_of_mcp_server(&id).await.map_err(db_err)?.unwrap_or_else(SpaceId::default_space);
        check_name_free(&state, &space, &server.name, Some(&id)).await?;
    }
    let updated = state.db.update_mcp_server(&server).await.map_err(db_err)?;
    if updated.is_some() && existing.is_device() && server.name != existing.name {
        // "Always allow" is saved under the name: neither name's answers are for this server
        state.device_links.renamed(&id, &existing.name, &server.name).await.map_err(db_err)?;
    }
    if updated.is_some() && (server.url != existing.url || server.transport != existing.transport) {
        // Tokens and registrations belong to the old address
        state.db.clear_mcp_oauth(&id).await.map_err(db_err)?;
    }
    if updated.is_some()
        && (server.url != existing.url || server.transport != existing.transport || server.command != existing.command || server.args != existing.args)
    {
        // Another address or program may be another server: what it said it was is asked again (26f)
        state.db.forget_mcp_server_facts(&id).await.map_err(db_err)?;
        mcp::home_floor::forget(&id);
    }
    match updated {
        Some(s) => Ok(Json(view(&state, &s).await)),
        None => Err(err(StatusCode::NOT_FOUND, "MCP server not found")),
    }
}

pub async fn delete_server(State(state): State<AppState>, headers: HeaderMap, Path(id): Path<String>) -> ApiResult<Value> {
    if state.db.get_mcp_server(&id).await.map_err(db_err)?.is_some_and(|s| s.is_device()) {
        only_signed_in(&state, &headers)?;
    }
    // One shared from a Mac also takes its "Always allow" answers with it, and its Mac is told
    let deleted = state.device_links.forget_share(&id).await.map_err(db_err)? || state.db.delete_mcp_server(&id).await.map_err(db_err)?;
    if deleted {
        mcp::home_floor::forget(&id);
        // 34g: its open lines close as "Removed." and leave Needs you; no chat carries on
        super::tool_failures::resolve_connection(&state, &format!("mcp:{id}"), super::tool_failures::Closed::Removed).await;
        Ok(Json(json!({ "status": "deleted" })))
    } else {
        Err(err(StatusCode::NOT_FOUND, "MCP server not found"))
    }
}

/// Connects once and lists the tools.
async fn try_list(server: &McpServer, cwd: &std::path::Path) -> Result<(Value, Vec<mcp::McpTool>), (McpError, String)> {
    match McpClient::connect(server, Some(cwd)).await {
        Ok(mut client) => {
            let tools = client.list_tools().await;
            let stderr_tail = client.stderr_tail();
            client.shutdown().await;
            tools.map(|t| (client.server_info.clone(), t)).map_err(|e| (e, stderr_tail))
        }
        Err(e) => {
            let stderr_tail = match e {
                McpError::Startup { ref stderr_tail, .. } => stderr_tail.clone(),
                _ => String::new(),
            };
            Err((e, stderr_tail))
        }
    }
}

/// Connects with the stored config (and sign-in), lists the tools and disconnects. Errors are
/// redacted. A 401 without a usable sign-in answers `auth_required: true`.
pub async fn test_server(State(state): State<AppState>, headers: HeaderMap, Path(id): Path<String>) -> ApiResult<Value> {
    let stored = state
        .db
        .get_mcp_server(&id)
        .await
        .map_err(db_err)?
        .ok_or_else(|| err(StatusCode::NOT_FOUND, "MCP server not found"))?;
    if stored.is_device() {
        only_signed_in(&state, &headers)?;
    }
    Ok(Json(run_test(&state, &stored).await))
}

/// `test_server` for a server shared from a Mac: the tools its Mac sent, while it is there. Nothing
/// is started or called.
async fn test_shared(state: &AppState, stored: &McpServer, start: Instant) -> Value {
    let links = &state.device_links;
    let answer = match (links.unavailable(&stored.id).await, links.saved_tools(&stored.id).await) {
        (Ok(None), Ok(Some((server_info, tools)))) => json!({ "ok": true, "server_info": server_info, "tools": tools }),
        (Ok(Some(why)), Ok(_)) => json!({ "ok": false, "error": why }),
        (Err(e), _) | (_, Err(e)) => {
            tracing::warn!(error = %e, server = %stored.name, "could not read a server shared from a Mac");
            json!({ "ok": false, "error": "database error" })
        }
        (Ok(None), Ok(None)) => json!({ "ok": false, "error": "MCP server not found" }),
    };
    let mut answer = answer;
    answer["duration_ms"] = json!(start.elapsed().as_millis() as u64);
    answer
}

/// What `test_server` answers for `stored`.
pub(super) async fn run_test(state: &AppState, stored: &McpServer) -> Value {
    let id = &stored.id;
    let start = Instant::now();
    if stored.is_device() {
        return test_shared(state, stored, start).await;
    }
    let cwd = state.config.data_dir.join("workspace");

    let mut server = stored.clone();
    let token_use = mcp_oauth::authorize_server(state, &mut server).await;
    let mut secrets = server.secret_values();
    // The same D4 rule as a turn's (C8): from a folder an isolated bot used, a stdio server
    // starts from an empty one, or not at all when it runs a file from there
    let token = uuid::Uuid::new_v4().simple().to_string();
    let mut one = vec![server];
    let empty = super::mcp_runtime::isolate_stdio_servers(state, &mut one, Some(&cwd), &token).await;
    let Some(server) = one.pop() else {
        let outcome = json!({ "ok": false, "error": "Not started: it runs a file from a folder an isolated bot used, \
                                                   or no empty folder could be made for it",
                              "duration_ms": start.elapsed().as_millis() as u64 });
        super::connections::record_mcp_check(&stored.id, &outcome);
        return outcome;
    };
    let mut result = try_list(&server, &cwd).await;
    if token_use == TokenUse::Injected && matches!(result, Err((McpError::Unauthorized { .. }, _))) {
        // The token was rejected early (revoked, or the server's clock): refresh once
        if let Some(mut retry) = mcp_oauth::retry_after_unauthorized(state, stored).await {
            if let Some(dir) = &empty {
                mcp::start_in(&mut retry, dir);
            }
            secrets.extend(retry.secret_values());
            result = try_list(&retry, &cwd).await;
        }
    }
    if empty.is_some() {
        super::mcp_runtime::remove_mcp_cwd(state, &token).await;
    }

    if let Ok((server_info, _)) = &result {
        // 26f: stored with the server, so its locks ask also before kwnt next connects to it
        let reported = mcp::home_floor::reported_name(server_info);
        if let Err(e) = state.db.save_mcp_reported_name(id, reported.as_deref()).await {
            tracing::warn!(error = %e, server = %stored.name, "could not store what the MCP server said it is");
        }
    }
    let mut outcome = match result {
        Ok((server_info, tools)) => json!({ "ok": true, "server_info": server_info, "tools": tools }),
        // A sign-in kwnt holds was refused, or a server with no key wants one: sign in. A key the
        // person saved (an Authorization or other key header) that was refused is a plain error
        // naming the key (sign-in-wall-uses-tools E): there's no sign-in to do for it
        Err((McpError::Unauthorized { key, .. }, _)) if token_use == TokenUse::Injected || (token_use == TokenUse::None && !key) => {
            if token_use == TokenUse::Injected {
                // Still rejected after a refresh: the sign-in is no longer valid
                let _ = state.db.delete_mcp_oauth_token(id).await;
            }
            json!({ "ok": false, "auth_required": true, "error": "Sign-in required" })
        }
        Err((e, stderr_tail)) => json!({ "ok": false, "error": mcp::redact(&e.to_string(), &secrets),
                                         "stderr_tail": mcp::redact(&stderr_tail, &secrets) }),
    };
    outcome["duration_ms"] = json!(start.elapsed().as_millis() as u64);
    super::connections::record_mcp_check(&stored.id, &outcome);
    outcome
}

/// The kwant's servers, without the ones shared from a Mac unless the signed-in person asks.
async fn kwant_server_ids(state: &AppState, space: &SpaceId, kwant_id: &str, person: bool) -> Result<Vec<String>, ApiError> {
    let mut ids = state.db.get_kwant_mcp_server_ids(kwant_id).await.map_err(db_err)?;
    if !person {
        let servers = state.db.list_mcp_servers(space).await.map_err(db_err)?;
        ids.retain(|id| !servers.iter().any(|s| &s.id == id && s.is_device()));
    }
    Ok(ids)
}

pub async fn get_kwant_servers(State(state): State<AppState>, headers: HeaderMap, Path(kwant_id): Path<String>) -> ApiResult<Value> {
    let Some(space) = state.db.space_of_kwant(&kwant_id).await.map_err(db_err)? else {
        return Err(err(StatusCode::NOT_FOUND, "bot not found"));
    };
    let ids = kwant_server_ids(&state, &space, &kwant_id, is_signed_in(&state, &headers)).await?;
    Ok(Json(json!({ "server_ids": ids })))
}

#[derive(Debug, Deserialize)]
pub struct AssignServers {
    pub server_ids: Vec<String>,
}

/// Saves the kwant's servers. Only the signed-in person switches one shared from a Mac.
pub async fn set_kwant_servers(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(kwant_id): Path<String>,
    Json(body): Json<AssignServers>,
) -> ApiResult<Value> {
    let Some(space) = state.db.space_of_kwant(&kwant_id).await.map_err(db_err)? else {
        return Err(err(StatusCode::NOT_FOUND, "bot not found"));
    };
    // Only servers in the kwant's own space can be assigned to it
    let known = state.db.list_mcp_servers(&space).await.map_err(db_err)?;
    let person = is_signed_in(&state, &headers);
    for id in &body.server_ids {
        match known.iter().find(|s| &s.id == id) {
            None => return Err(err(StatusCode::BAD_REQUEST, format!("unknown MCP server id '{id}'"))),
            Some(s) if s.is_device() && !person => only_signed_in(&state, &headers)?,
            Some(_) => {}
        }
    }
    if person {
        state.db.set_kwant_mcp_servers(&kwant_id, &body.server_ids).await.map_err(db_err)?;
    } else {
        state.db.set_kwant_mcp_servers_for_bot(&kwant_id, &body.server_ids).await.map_err(db_err)?;
    }
    let ids = kwant_server_ids(&state, &space, &kwant_id, person).await?;
    Ok(Json(json!({ "server_ids": ids })))
}

#[cfg(test)]
mod tests {
    use super::same_server_name;

    #[test]
    fn names_match_ignoring_case_and_surrounding_spaces() {
        assert!(same_server_name("stripe", "Stripe"));
        assert!(same_server_name(" STRIPE ", "stripe"));
        assert!(!same_server_name("stripe", "stripe-2"));
    }
}
