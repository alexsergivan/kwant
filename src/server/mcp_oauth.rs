//! OAuth sign-in for http MCP servers: the start/callback/disconnect endpoints, and the token
//! handling every connection goes through (refresh before expiry, inject `Authorization`).
//! Contract: docs/mcp-api.md.

use super::AppState;
use crate::db::models::{McpOAuthClient, McpOAuthToken, McpServer};
use crate::db::DbError;
use crate::mcp::oauth::{self, ClientAuth, OAuthError, OAuthStatus, PendingStore};
use crate::mcp::sign_in::SignIns;
use axum::{
    extract::{Path, Query, State},
    http::{header, HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use chrono::Utc;
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

/// Process-wide sign-in state: open sign-ins and the lock that serializes refreshes, so two
/// turns never spend the same (rotating) refresh token.
pub struct OAuthState {
    pub pending: PendingStore,
    /// Built on first use: a client loads the system TLS roots (~0.6 MB of heap), and most servers
    /// never sign in to an MCP server (heap-growth-find, fresh-machine `idle_anon_mb`).
    http: std::sync::OnceLock<reqwest::Client>,
    refresh_lock: tokio::sync::Mutex<()>,
}

impl Default for OAuthState {
    fn default() -> Self {
        Self { pending: PendingStore::default(), http: std::sync::OnceLock::new(), refresh_lock: tokio::sync::Mutex::new(()) }
    }
}

impl OAuthState {
    /// The client sign-ins and refreshes use, built the first time one happens.
    pub fn http(&self) -> &reqwest::Client {
        self.http.get_or_init(oauth::http_client)
    }
}

/// How a server's `Authorization` header was decided for one connection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TokenUse {
    /// stdio, or http without a stored token.
    None,
    /// The user configured their own Authorization header; kwnt's token is not used.
    UserHeader,
    /// kwnt added `Authorization: Bearer <stored token>`.
    Injected,
}

type ApiError = (StatusCode, Json<Value>);

fn err(status: StatusCode, message: impl Into<String>) -> ApiError {
    (status, Json(json!({ "error": message.into() })))
}

fn db_err(e: DbError) -> ApiError {
    tracing::warn!(error = %e, "MCP OAuth database error");
    err(StatusCode::INTERNAL_SERVER_ERROR, "database error")
}

/// Why a stored token is looked at, which decides whether it is renewed.
#[derive(Debug, Clone, Copy)]
enum Renew<'a> {
    /// Only when it is about to run out.
    WhenDue,
    /// Whatever its expiry says.
    Now,
    /// A server refused this token: now, unless another turn has replaced it already.
    Refused(&'a str),
}

async fn refresh_stored(state: &AppState, server_id: &str, renew: Renew<'_>) -> Result<Option<McpOAuthToken>, DbError> {
    let _guard = state.mcp_oauth.refresh_lock.lock().await;
    // Re-read under the lock: another turn may have refreshed already
    let Some(token) = state.db.get_mcp_oauth_token(server_id).await? else {
        return Ok(None);
    };
    let force = match renew {
        Renew::WhenDue => false,
        Renew::Now => true,
        Renew::Refused(refused) => refused == token.access_token,
    };
    let now = Utc::now();
    if !force && !oauth::needs_refresh(token.expires_at, now) {
        return Ok(Some(token));
    }
    let expired = token.expires_at.is_some_and(|t| t <= now);
    let Some(refresh_token) = token.refresh_token.clone() else {
        if expired || matches!(renew, Renew::Now) {
            state.db.delete_mcp_oauth_token(server_id).await?;
            return Ok(None);
        }
        // One refused call isn't proof that a sign-in kwnt can't renew is gone: it stays stored
        return Ok((!force).then_some(token));
    };
    let client = ClientAuth {
        client_id: &token.client_id,
        client_secret: token.client_secret.as_deref(),
        auth_method: &token.auth_method,
    };
    match oauth::refresh(state.mcp_oauth.http(), &token.token_endpoint, &client, &refresh_token, &token.resource).await {
        Ok(set) => {
            let updated = McpOAuthToken {
                access_token: set.access_token,
                refresh_token: set.refresh_token,
                expires_at: set.expires_at,
                ..token
            };
            state.db.save_mcp_oauth_token(&updated).await?;
            Ok(Some(updated))
        }
        // The authorization server said no: the grant is gone, so the user has to sign in again
        Err(e @ OAuthError::Token(_)) => {
            tracing::info!(server_id, error = %e, "MCP OAuth refresh rejected; sign-in needed");
            state.db.delete_mcp_oauth_token(server_id).await?;
            Ok(None)
        }
        // Network trouble: keep the grant, and use the current token while it is still valid
        Err(e) => {
            tracing::warn!(server_id, error = %e, "MCP OAuth refresh failed");
            Ok((!expired && !force).then_some(token))
        }
    }
}

/// Adds the stored access token to an http server's headers, refreshing it first if it
/// expires within a minute. A user-set Authorization header wins.
pub async fn authorize_server(state: &AppState, server: &mut McpServer) -> TokenUse {
    authorize(state, server).await.0
}

/// [`authorize_server`], with the token kwnt added.
async fn authorize(state: &AppState, server: &mut McpServer) -> (TokenUse, Option<McpOAuthToken>) {
    if server.transport != "http" {
        return (TokenUse::None, None);
    }
    if oauth::has_user_authorization(&server.headers) {
        return (TokenUse::UserHeader, None);
    }
    match refresh_stored(state, &server.id, Renew::WhenDue).await {
        Ok(Some(token)) if oauth::apply_bearer(&mut server.headers, &token.access_token) => (TokenUse::Injected, Some(token)),
        Ok(_) => (TokenUse::None, None),
        Err(e) => {
            tracing::warn!(error = %e, "could not load MCP OAuth token");
            (TokenUse::None, None)
        }
    }
}

/// [`authorize_server`] for every server of the turn `turn_id`. Returns what keeps the headers
/// kwnt added good while the turn runs; `None` when it added none.
pub async fn authorize_servers(state: &AppState, servers: &mut [McpServer], turn_id: &str) -> Option<Arc<dyn SignIns>> {
    let mut signed_in = TurnSignIns {
        state: state.clone(),
        turn_id: turn_id.to_string(),
        resources: HashMap::new(),
        helper: AtomicBool::new(false),
        tokens: Mutex::default(),
    };
    for server in servers {
        if let (TokenUse::Injected, Some(token)) = authorize(state, server).await {
            signed_in.resources.insert(server.id.clone(), token.resource);
            signed_in.tokens.get_mut().unwrap_or_else(|e| e.into_inner()).push(token.access_token);
        }
    }
    if signed_in.resources.is_empty() {
        return None;
    }
    Some(Arc::new(signed_in))
}

/// One turn's [`SignIns`]: the servers whose header kwnt added when the turn started.
struct TurnSignIns {
    state: AppState,
    turn_id: String,
    /// Server id → the address its sign-in was for when the turn started.
    resources: HashMap<String, String>,
    /// The turn's engine was given the helper ([`SignIns::allow_helper`]).
    helper: AtomicBool,
    /// Every token this turn has used, for masking.
    tokens: Mutex<Vec<String>>,
}

impl TurnSignIns {
    /// The token for `server_id`, renewed when it is due or was `refused`.
    async fn token(&self, server_id: &str, refused: Option<&str>) -> Option<String> {
        let resource = self.resources.get(server_id)?;
        let (state, id, refused) = (self.state.clone(), server_id.to_string(), refused.map(str::to_string));
        // On its own task: a call dropped half-way (its turn ended, the helper gave up) must not
        // lose the new refresh token, as the old one may be spent by then
        let stored = tokio::spawn(async move {
            let renew = refused.as_deref().map_or(Renew::WhenDue, Renew::Refused);
            refresh_stored(&state, &id, renew).await
        })
        .await;
        let token = match stored {
            Ok(Ok(token)) => token?,
            Ok(Err(e)) => {
                tracing::warn!(error = %e, "could not renew an MCP sign-in during a turn");
                return None;
            }
            Err(_) => return None,
        };
        // The person pointed the server somewhere else meanwhile and signed in there: this turn
        // still talks to the old address, which must not get that sign-in
        if &token.resource != resource {
            return None;
        }
        self.note(&token.access_token);
        Some(token.access_token)
    }

    /// Masks a new token wherever the turn's text is shown.
    fn note(&self, token: &str) {
        {
            let mut tokens = self.tokens.lock().unwrap_or_else(|e| e.into_inner());
            if tokens.iter().any(|t| t == token) {
                return;
            }
            tokens.push(token.to_string());
        }
        if let Some(turn) = super::activity::TurnActivity::find(&self.turn_id) {
            turn.add_secrets(vec![token.to_string()]);
        }
        if let Some(watch) = super::tool_failures::TurnWatch::find(&self.turn_id) {
            watch.add_secret(token.to_string());
        }
    }
}

#[async_trait::async_trait]
impl SignIns for TurnSignIns {
    fn manages(&self, server_id: &str) -> bool {
        self.resources.contains_key(server_id)
    }

    async fn current(&self, server_id: &str) -> Option<String> {
        if !self.helper.load(Ordering::SeqCst) {
            return None;
        }
        self.token(server_id, None).await
    }

    async fn renew(&self, server_id: &str, refused: &str) -> Option<String> {
        self.token(server_id, Some(refused)).await.filter(|token| token != refused)
    }

    fn allow_helper(&self) {
        self.helper.store(false, Ordering::SeqCst);
    }

    fn secrets(&self) -> Vec<String> {
        self.tokens.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
}

/// After a 401 with kwnt's token: refresh once and return the server with the new token, or
/// drop the token (the server then needs sign-in) and return `None`.
pub async fn retry_after_unauthorized(state: &AppState, original: &McpServer) -> Option<McpServer> {
    match refresh_stored(state, &original.id, Renew::Now).await {
        Ok(Some(token)) => {
            let mut server = original.clone();
            oauth::apply_bearer(&mut server.headers, &token.access_token);
            Some(server)
        }
        Ok(None) => None,
        Err(e) => {
            tracing::warn!(error = %e, "could not refresh MCP OAuth token");
            None
        }
    }
}

/// Sign-in status for every server, for list/get responses.
pub async fn statuses(state: &AppState) -> std::collections::HashMap<String, OAuthStatus> {
    state
        .db
        .list_mcp_oauth_expiries()
        .await
        .unwrap_or_default()
        .into_iter()
        .map(|(id, expires_at)| (id, OAuthStatus { connected: true, expires_at }))
        .collect()
}

#[derive(Debug, Deserialize)]
pub struct StartBody {
    pub origin: String,
}

/// Hosts the request was addressed to: `Host` and every `X-Forwarded-Host` value.
fn request_hosts(headers: &HeaderMap) -> Vec<String> {
    let mut hosts = Vec::new();
    for name in [header::HOST.as_str(), "x-forwarded-host"] {
        for value in headers.get_all(name) {
            if let Ok(v) = value.to_str() {
                hosts.extend(v.split(',').map(|h| h.trim().to_string()).filter(|h| !h.is_empty()));
            }
        }
    }
    hosts
}

/// `POST /api/mcp/servers/:id/oauth/start` `{origin}` → `{authorize_url}`.
pub async fn start(
    State(state): State<AppState>,
    Path(id): Path<String>,
    headers: HeaderMap,
    Json(body): Json<StartBody>,
) -> Result<Json<Value>, ApiError> {
    let server = state
        .db
        .get_mcp_server(&id)
        .await
        .map_err(db_err)?
        .ok_or_else(|| err(StatusCode::NOT_FOUND, "MCP server not found"))?;
    let Some(server_url) = server.url.clone().filter(|_| server.transport == "http") else {
        return Err(err(StatusCode::BAD_REQUEST, "sign-in only applies to http servers"));
    };
    let hosts = request_hosts(&headers);
    let host_refs: Vec<&str> = hosts.iter().map(String::as_str).collect();
    let origin = oauth::validate_origin(&body.origin, &host_refs).map_err(|m| err(StatusCode::BAD_REQUEST, m))?;
    let redirect_uri = oauth::callback_url(&origin);
    let http = state.mcp_oauth.http();
    let upstream = |e: OAuthError| {
        let mut body = json!({ "error": e.to_string() });
        if let Some(code) = e.code() {
            body["code"] = json!(code);
        }
        (StatusCode::BAD_GATEWAY, Json(body))
    };

    let challenge = oauth::probe_challenge(http, &server_url).await;
    let discovery = oauth::discover(http, &server_url, challenge.as_ref()).await.map_err(upstream)?;
    let client = match state.db.get_mcp_oauth_client(&id, &redirect_uri, &discovery.issuer).await.map_err(db_err)? {
        Some(c) => oauth::ClientRegistration {
            client_id: c.client_id,
            client_secret: c.client_secret,
            auth_method: c.auth_method,
        },
        None => {
            let reg = oauth::obtain_client(http, &discovery.metadata, &origin, &redirect_uri).await.map_err(upstream)?;
            state
                .db
                .save_mcp_oauth_client(&McpOAuthClient {
                    server_id: id.clone(),
                    redirect_uri: redirect_uri.clone(),
                    issuer: discovery.issuer.clone(),
                    client_id: reg.client_id.clone(),
                    client_secret: reg.client_secret.clone(),
                    auth_method: reg.auth_method.clone(),
                })
                .await
                .map_err(db_err)?;
            reg
        }
    };
    let pkce = oauth::Pkce::new();
    let pending = oauth::pending_auth(&id, &pkce, &redirect_uri, &discovery, &client);
    let state_param = state.mcp_oauth.pending.insert(pending);
    let authorize_url = oauth::authorize_url(&discovery, &client.client_id, &redirect_uri, &state_param, &pkce).map_err(upstream)?;
    Ok(Json(json!({ "authorize_url": authorize_url })))
}

/// `GET /api/mcp/oauth/client.json`: this kwant's client ID metadata document, fetched by
/// authorization servers that use them (no login). Only on a public https name; kwant on
/// loopback uses the document on kwant.si instead.
pub async fn client_document(headers: HeaderMap) -> Response {
    // The public name: a proxy's X-Forwarded-Host (its first value), else Host
    let host = ["x-forwarded-host", header::HOST.as_str()]
        .iter()
        .find_map(|name| headers.get(*name)?.to_str().ok()?.split(',').next().map(|h| h.trim().to_string()))
        .filter(|h| !h.is_empty() && !h.contains(['/', '\\', '@', '?', '#']));
    let document = host.and_then(|h| oauth::self_hosted_client_document(&format!("https://{h}")));
    match document {
        Some(doc) => (
            StatusCode::OK,
            [
                (header::CONTENT_TYPE, "application/json"),
                (header::CACHE_CONTROL, "public, max-age=300"),
                // Built from the request's host, so a shared cache must not hand one name's
                // document to another
                (header::VARY, "Host, X-Forwarded-Host"),
            ],
            doc.to_string(),
        )
            .into_response(),
        None => (StatusCode::NOT_FOUND, Json(json!({ "error": "no client document on this address" }))).into_response(),
    }
}

#[derive(Debug, Deserialize)]
pub struct CallbackQuery {
    pub code: Option<String>,
    pub state: Option<String>,
    pub error: Option<String>,
    pub error_description: Option<String>,
}

fn html_escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;").replace('\'', "&#39;")
}

/// JSON that is safe inside a `<script>` element.
fn script_json(v: &Value) -> String {
    v.to_string()
        .replace('<', "\\u003c")
        .replace('>', "\\u003e")
        .replace('&', "\\u0026")
        .replace('\u{2028}', "\\u2028")
        .replace('\u{2029}', "\\u2029")
}

/// The sessionStorage key the app sets before it leaves its own tab to sign in.
pub const RETURN_KEY: &str = "kwnt-mcp-oauth-return";

/// The page the sign-in popup lands on: tells the opener the outcome and closes. Without an
/// opener it goes back to the app only when this tab left kwant to sign in ([`RETURN_KEY`]);
/// a browser tab the Mac app opened just says to go back, and the app notices the sign-in itself.
pub fn callback_page(server_id: Option<&str>, result: Result<(), String>) -> Response {
    let (ok, error) = match &result {
        Ok(()) => (true, None),
        Err(e) => (false, Some(crate::mcp::truncate_text(e, 300))),
    };
    let mut message = json!({ "type": "kwnt-mcp-oauth", "server_id": server_id, "ok": ok });
    if let Some(e) = &error {
        message["error"] = json!(e);
    }
    let (text, next) = match &error {
        None => ("Signed in.".to_string(), "You can close this tab and go back to kwant."),
        Some(e) => (format!("Sign-in failed: {e}"), "Go back to kwant and try Connect again."),
    };
    let page = format!(
        "<!doctype html><html><head><meta charset=\"utf-8\"><title>kwnt sign-in</title></head>\
         <body><p>{}</p><p>{}</p><script>(function(){{var m={},k={};\
         if(window.opener){{try{{window.opener.postMessage(m,location.origin)}}catch(e){{}}window.close();return}}\
         try{{if(sessionStorage.getItem(k)){{sessionStorage.removeItem(k);location.replace(\"/\")}}}}catch(e){{}}\
         }})();</script></body></html>",
        html_escape(&text),
        html_escape(next),
        script_json(&message),
        script_json(&json!(RETURN_KEY))
    );
    (
        StatusCode::OK,
        [
            (header::CONTENT_TYPE, "text/html; charset=utf-8"),
            (header::CACHE_CONTROL, "no-store"),
            (header::REFERRER_POLICY, "no-referrer"),
            (header::CONTENT_SECURITY_POLICY, "default-src 'none'; script-src 'unsafe-inline'"),
        ],
        page,
    )
        .into_response()
}

/// `GET /api/mcp/oauth/callback?code&state` (or `?error&state`).
pub async fn callback(State(state): State<AppState>, Query(q): Query<CallbackQuery>) -> Response {
    let Some(pending) = q.state.as_deref().and_then(|s| state.mcp_oauth.pending.take(s)) else {
        return callback_page(None, Err("this sign-in link has expired or was already used; try Connect again".into()));
    };
    let server_id = pending.server_id.clone();
    if let Some(code) = q.error.as_deref() {
        let detail = q.error_description.as_deref().map(|d| format!("{code}: {d}")).unwrap_or_else(|| code.to_string());
        return callback_page(Some(&server_id), Err(detail));
    }
    let Some(code) = q.code.as_deref().filter(|c| !c.is_empty()) else {
        return callback_page(Some(&server_id), Err("the sign-in response had no code".into()));
    };
    let server = match state.db.get_mcp_server(&server_id).await {
        Ok(Some(server)) => server,
        Ok(None) => return callback_page(Some(&server_id), Err("this server was deleted".into())),
        Err(e) => {
            tracing::warn!(error = %e, "MCP OAuth callback database error");
            return callback_page(Some(&server_id), Err("database error".into()));
        }
    };
    let set = match oauth::exchange_code(state.mcp_oauth.http(), &pending, code).await {
        Ok(set) => set,
        Err(e) => return callback_page(Some(&server_id), Err(e.to_string())),
    };
    let token = McpOAuthToken {
        server_id: server_id.clone(),
        access_token: set.access_token,
        refresh_token: set.refresh_token,
        expires_at: set.expires_at,
        token_endpoint: pending.token_endpoint,
        client_id: pending.client_id,
        client_secret: pending.client_secret,
        auth_method: pending.auth_method,
        resource: pending.resource,
    };
    // A first sign-in: nothing was stored for this server before
    let first = matches!(state.db.get_mcp_oauth_token(&server_id).await, Ok(None));
    if let Err(e) = state.db.save_mcp_oauth_token(&token).await {
        tracing::warn!(error = %e, "could not store MCP OAuth token");
        return callback_page(Some(&server_id), Err("could not store the sign-in".into()));
    }
    signed_in(&state, &server, first).await;
    callback_page(Some(&server_id), Ok(()))
}

/// 34g: the person signed in to `server`. Its open lines close for every bot (and leave Needs
/// you), and each chat that stopped on it carries on once. The first sign-in of a server a bot
/// suggested carries the suggestion's chat on instead, when the bot is still waiting there.
async fn signed_in(state: &AppState, server: &McpServer, first: bool) {
    use super::tool_failures::{carry_on, resolve_connection, signed_in_prompt, Closed};
    let stopped = resolve_connection(state, &format!("mcp:{}", server.id), Closed::Fixed).await;
    let suggested = if first { super::mcp_suggest::carry_on_connected(state, &server.id).await } else { Vec::new() };
    for s in stopped {
        let context_id = s.context_id();
        if suggested.iter().any(|(kwant_id, chat)| *kwant_id == s.kwant_id && *chat == context_id) {
            continue;
        }
        let label = if s.connection.is_empty() { server.name.clone() } else { s.connection.clone() };
        carry_on(state, &s.kwant_id, s.channel_id, s.thread_id, context_id, signed_in_prompt(&label), s.turn_ids).await;
    }
}

/// `DELETE /api/mcp/servers/:id/oauth`: forgets the tokens (the registration is kept).
pub async fn disconnect(State(state): State<AppState>, Path(id): Path<String>) -> Result<Json<Value>, ApiError> {
    if state.db.get_mcp_server(&id).await.map_err(db_err)?.is_none() {
        return Err(err(StatusCode::NOT_FOUND, "MCP server not found"));
    }
    state.db.delete_mcp_oauth_token(&id).await.map_err(db_err)?;
    Ok(Json(json!({ "status": "disconnected" })))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// heap-growth-find: no MCP sign-in, no client (and no TLS roots loaded for it).
    #[test]
    fn the_sign_in_client_is_built_on_the_first_sign_in_only() {
        let state = OAuthState::default();
        assert!(state.http.get().is_none());
        let _ = state.http();
        assert!(state.http.get().is_some());
    }

    #[test]
    fn callback_page_escapes_everything() {
        let resp = callback_page(Some("id\"</script>"), Err("<img src=x onerror=alert(1)>\u{2028}".into()));
        let headers = resp.headers().clone();
        assert_eq!(headers[header::CACHE_CONTROL], "no-store");
        let body = futures::executor::block_on(axum::body::to_bytes(resp.into_body(), 1 << 16)).unwrap();
        let body = String::from_utf8(body.to_vec()).unwrap();
        assert!(!body.contains("<img"), "{body}");
        assert!(!body.contains("</script>\""), "{body}");
        assert_eq!(body.matches("</script>").count(), 1, "{body}");
        assert!(body.contains("&lt;img"));
        assert!(body.contains("\\u003cimg"));
        assert!(body.contains("postMessage(m,location.origin)"));
    }

    /// A browser tab the Mac app opened has no opener and no return mark: it stays on the page
    /// and says to go back, instead of loading kwant in the browser.
    #[test]
    fn callback_page_without_opener_returns_only_when_marked() {
        let resp = callback_page(Some("s1"), Ok(()));
        let body = futures::executor::block_on(axum::body::to_bytes(resp.into_body(), 1 << 16)).unwrap();
        let body = String::from_utf8(body.to_vec()).unwrap();
        assert!(body.contains("You can close this tab and go back to kwant."), "{body}");
        assert!(body.contains("k=\"kwnt-mcp-oauth-return\""), "{body}");
        assert!(body.contains("if(sessionStorage.getItem(k)){sessionStorage.removeItem(k);location.replace(\"/\")}"), "{body}");
        assert_eq!(body.matches("location.replace").count(), 1, "{body}");
    }

    #[test]
    fn collects_request_hosts() {
        let mut h = HeaderMap::new();
        h.insert(header::HOST, "127.0.0.1:7777".parse().unwrap());
        h.insert("x-forwarded-host", "k.dev, proxy.internal".parse().unwrap());
        assert_eq!(request_hosts(&h), vec!["127.0.0.1:7777", "k.dev", "proxy.internal"]);
    }
}
