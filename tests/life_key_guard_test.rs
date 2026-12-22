//! kwant Life's Composio key and the bots' Composio key are never the same project (onboarding spec
//! §5.1, slice G1e): every path that stores a bots' key refuses Life's key, and the Life key sheet
//! refuses any key a bots' MCP server holds. A fake Composio API and a fake MCP Registry stand in
//! for the real ones; nothing here reaches the network beyond 127.0.0.1.

mod common;
mod lex;
mod life_fake;

use axum::{
    extract::{Path, Query, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::get,
    Json, Router,
};
use common::{call, setup_with, Env};
use kwnt::{
    db::{mcp_suggestions::NewMcpSuggestion, models::McpServer, spaces::NewSpace, spaces::SpaceId, spaces::DEFAULT_SPACE_ID},
    life::{composio as lc, key_guard},
    mcp::{composio::ComposioApi, registry::McpRegistry},
    sandbox::credentials::CredentialStore,
};
use lex::{enclosing, fns, is_i, is_p, src_files, Tok, T};
use life_fake::{hits, Shared};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

/// Life's own project key, saved by the Life key sheet.
const LIFE: &str = "ak_LifeOwnProjectKey0123456789";
/// The bots' project key.
const BOTS: &str = "ak_BotsProjectKey9876543210";
const OTHER: &str = "ak_SomeOtherKey1122334455";

const KEYED_LOCAL: &str = "io.github.kwnt-test/keyed-local";
const KEYED_REMOTE: &str = "io.github.kwnt-test/keyed-remote";

// ---- A fake MCP Registry with two entries that take a key ----

fn entry(name: &str, server: Value) -> Value {
    let mut s = json!({"$schema": "https://static.modelcontextprotocol.io/schemas/2025-09-29/server.schema.json",
                       "name": name, "version": "1.0.0", "repository": {"url": "https://github.com/example/keyed", "source": "github"}});
    for (k, v) in server.as_object().unwrap() {
        s[k] = v.clone();
    }
    json!({"server": s, "_meta": {"io.modelcontextprotocol.registry/official": {"status": "active", "isLatest": true,
                                                                                 "updatedAt": "2026-01-01T00:00:00Z"}}})
}

fn entries() -> Vec<Value> {
    vec![
        entry(KEYED_LOCAL, json!({"description": "Runs locally with a Composio key.",
            "packages": [{"registryType": "npm", "identifier": "@kwnt-test/keyed-mcp", "version": "1.0.0", "transport": {"type": "stdio"},
                          "environmentVariables": [{"name": "COMPOSIO_API_KEY", "isRequired": true, "isSecret": true, "description": "Key"}]}]})),
        entry(KEYED_REMOTE, json!({"description": "Remote, with a key header.",
            "remotes": [{"type": "streamable-http", "url": "http://127.0.0.1:9/mcp",
                         "headers": [{"name": "Authorization", "value": "Bearer {api_key}", "isRequired": true, "isSecret": true,
                                      "description": "Your key"}]}]})),
    ]
}

async fn list(State(e): State<Arc<Vec<Value>>>, Query(q): Query<HashMap<String, String>>) -> Json<Value> {
    let search = q.get("search").cloned().unwrap_or_default();
    let servers: Vec<Value> = e.iter().filter(|x| x["server"]["name"].as_str().unwrap().contains(search.as_str())).cloned().collect();
    Json(json!({"servers": servers, "metadata": {"count": servers.len()}}))
}

async fn one(State(e): State<Arc<Vec<Value>>>, Path((name, _version)): Path<(String, String)>) -> Response {
    match e.iter().find(|x| x["server"]["name"] == name.as_str()) {
        Some(x) => Json(x.clone()).into_response(),
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

async fn fake_registry() -> String {
    let app = Router::new()
        .route("/v0.1/servers", get(list))
        .route("/v0.1/servers/:name/versions/:version", get(one))
        .with_state(Arc::new(entries()));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    base
}

// ---- Helpers ----

async fn kwant() -> (Env, Shared) {
    let (composio, fake) = life_fake::start().await;
    let registry = fake_registry().await;
    let env = setup_with(|s| {
        s.composio_api = Arc::new(ComposioApi::new(&composio));
        s.mcp_registry = Arc::new(McpRegistry::new(&registry));
    })
    .await;
    (env, fake)
}

async fn save_life_key(env: &Env, key: &str) {
    let store: &dyn CredentialStore = env.state.credentials.as_ref();
    store.save(kwnt::life::VAULT_OWNER, lc::KEY_ORIGIN, lc::KEY_NAME, key).await.unwrap();
}

async fn rows(env: &Env) -> Vec<McpServer> {
    env.state.db.list_mcp_servers(&SpaceId::default_space()).await.unwrap()
}

/// 422 `same_as_life` with the bots' text, and no value echoed.
fn same_as_life(what: &str, status: StatusCode, v: &Value) {
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{what}: {v}");
    assert_eq!(v["error"], key_guard::SAME_AS_LIFE, "{what}: {v}");
    assert_eq!(v["code"], "same_as_life", "{what}: {v}");
    assert!(!v.to_string().contains(LIFE), "{what}: the key is echoed");
}

/// Same text, through the install paths' `{error}` shape (no code there).
fn install_refused(what: &str, status: StatusCode, v: &Value) {
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{what}: {v}");
    assert_eq!(v["error"], key_guard::SAME_AS_LIFE, "{what}: {v}");
    assert!(!v.to_string().contains(LIFE), "{what}: the key is echoed");
}

fn same_as_bots(what: &str, status: StatusCode, v: &Value) {
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{what}: {v}");
    assert_eq!(v["code"], "same_as_bots", "{what}: {v}");
    assert_eq!(v["message"], key_guard::SAME_AS_BOTS, "{what}: {v}");
}

fn no_life_key_sent(fake: &Shared) {
    for h in hits(fake) {
        assert!(h.key != LIFE && !h.path.contains(LIFE) && !h.body.to_string().contains(LIFE), "Life's key went to Composio: {}", h.path);
    }
}

fn server(name: &str, transport: &str, extra: Value) -> Value {
    let mut v = json!({"name": name, "transport": transport, "enabled": false});
    for (k, x) in extra.as_object().unwrap() {
        v[k] = x.clone();
    }
    v
}

#[tokio::test]
async fn life_key_cannot_equal_bots_key() {
    let (env, fake) = kwant().await;
    save_life_key(&env, LIFE).await;
    let app = &env.app;

    // add: the key alone, and the key inside a Composio MCP URL
    let (s, v) = call(app, "POST", "/api/connections/composio", Some(json!({"api_key": LIFE}))).await;
    same_as_life("add", s, &v);
    let url = format!("https://backend.composio.dev/v3/mcp/abc/mcp?user_id=u1&api_key={LIFE}");
    let (s, v) = call(app, "POST", "/api/connections/composio", Some(json!({"url": url}))).await;
    same_as_life("add url", s, &v);
    assert!(hits(&fake).is_empty(), "a refused add calls Composio");
    assert!(rows(&env).await.is_empty(), "a refused add stores a server");
    assert_eq!(env.state.db.get_setting(&format!("composio_session:{DEFAULT_SPACE_ID}")).await.unwrap(), None);

    // A setup from an MCP URL with the bots' key, so switch and replace have something to change
    let old_url = "https://backend.composio.dev/v3/mcp/abc/mcp?user_id=u-old";
    let (s, v) = call(app, "POST", "/api/connections/composio", Some(json!({"url": old_url, "api_key": BOTS}))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let before = rows(&env).await;
    assert_eq!(before.len(), 1);
    let hits_before = hits(&fake).len();

    // switch and replace with Life's key: refused before any Composio call, nothing changes
    let (s, v) = call(app, "POST", "/api/connections/composio/switch", Some(json!({"api_key": LIFE}))).await;
    same_as_life("switch", s, &v);
    let (s, v) = call(app, "PUT", "/api/connections/composio/key", Some(json!({"api_key": LIFE}))).await;
    same_as_life("replace", s, &v);
    assert_eq!(hits(&fake).len(), hits_before, "a refused switch or replace calls Composio");
    let after = rows(&env).await;
    assert_eq!((after[0].url.as_deref(), after[0].headers.get("x-api-key").map(String::as_str)), (Some(old_url), Some(BOTS)));
    assert_eq!(env.state.db.get_setting(&format!("composio_session:{DEFAULT_SPACE_ID}")).await.unwrap(), None);

    // The negative: the bots' own key switches, and another key replaces it
    let (s, v) = call(app, "POST", "/api/connections/composio/switch", Some(json!({"api_key": BOTS}))).await;
    assert_eq!((s, v["switched"].as_bool()), (StatusCode::OK, Some(true)), "{v}");
    let (s, v) = call(app, "PUT", "/api/connections/composio/key", Some(json!({"api_key": "ak_BotsReplacementKey5555"}))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let (s, v) = call(app, "PUT", "/api/connections/composio/key", Some(json!({"api_key": BOTS}))).await;
    assert_eq!(s, StatusCode::OK, "{v}");

    // mcp_create: a Bearer header, a custom header, a stdio env value, a stdio arg, the command
    let refused = [
        ("bearer", server("keyed-bearer", "http", json!({"url": "https://api.example.com/mcp", "headers": {"Authorization": format!("Bearer {LIFE}")}}))),
        ("x-key", server("keyed-xkey", "http", json!({"url": "https://api.example.com/mcp", "headers": {"X-Key": LIFE}}))),
        ("env", server("keyed-env", "stdio", json!({"command": "npx", "args": ["-y", "composio-mcp"], "env": {"COMPOSIO_API_KEY": LIFE}}))),
        ("arg", server("keyed-arg", "stdio", json!({"command": "npx", "args": ["-y", "composio-mcp", "--api-key", LIFE]}))),
        ("command", server("keyed-cmd", "stdio", json!({"command": format!("/opt/bin/run-{LIFE}")}))),
    ];
    let count = rows(&env).await.len();
    for (what, body) in &refused {
        let (s, v) = call(app, "POST", "/api/mcp/servers", Some(body.clone())).await;
        same_as_life(&format!("mcp_create {what}"), s, &v);
    }
    assert_eq!(rows(&env).await.len(), count, "a refused create stores a row");
    // The negative: the same shapes with another key are kept
    for (what, body) in &refused {
        let other: Value = serde_json::from_str(&body.to_string().replace(LIFE, OTHER)).unwrap();
        let (s, v) = call(app, "POST", "/api/mcp/servers", Some(other)).await;
        assert_eq!(s, StatusCode::OK, "mcp_create {what} with another key: {v}");
    }
    assert_eq!(rows(&env).await.len(), count + refused.len());

    // mcp_edit: adding Life's key to an existing server's env is refused and changes nothing
    let local = rows(&env).await.into_iter().find(|r| r.name == "keyed-arg").unwrap();
    let edit = server("keyed-arg", "stdio", json!({"command": "npx", "args": ["-y", "composio-mcp"], "env": {"COMPOSIO_API_KEY": LIFE}}));
    let (s, v) = call(app, "PUT", &format!("/api/mcp/servers/{}", local.id), Some(edit.clone())).await;
    same_as_life("mcp_edit", s, &v);
    let still = env.state.db.get_mcp_server(&local.id).await.unwrap().unwrap();
    assert_eq!((still.args.clone(), still.env.clone()), (local.args.clone(), local.env.clone()));
    let other: Value = serde_json::from_str(&edit.to_string().replace(LIFE, OTHER)).unwrap();
    let (s, v) = call(app, "PUT", &format!("/api/mcp/servers/{}", local.id), Some(other)).await;
    assert_eq!(s, StatusCode::OK, "mcp_edit with another key: {v}");

    // mcp_directory_install: in a header input, then in an env input; no row and no test run
    let count = rows(&env).await.len();
    let (s, v) = call(app, "POST", "/api/mcp/registry/install", Some(json!({"registry_name": KEYED_REMOTE, "headers": {"Authorization": LIFE}}))).await;
    install_refused("directory header", s, &v);
    assert!(v.get("test").is_none(), "no test runs: {v}");
    let (s, v) = call(app, "POST", "/api/mcp/registry/install", Some(json!({"registry_name": KEYED_LOCAL, "env": {"COMPOSIO_API_KEY": LIFE}}))).await;
    install_refused("directory env", s, &v);
    assert!(v.get("test").is_none(), "no test runs: {v}");
    assert_eq!(rows(&env).await.len(), count);
    // The negative (remote only: a stdio install would start npx): not refused for the key; its
    // test fails on the closed port instead
    let (s, v) = call(app, "POST", "/api/mcp/registry/install", Some(json!({"registry_name": KEYED_REMOTE, "headers": {"Authorization": OTHER}}))).await;
    assert_ne!(v["error"], key_guard::SAME_AS_LIFE, "{s} {v}");
    assert!(v.get("test").is_some(), "another key is tested: {v}");

    // mcp_suggestion_install: refused, the suggestion is pending again, its error holds no part of the key
    for (name, header) in [(KEYED_REMOTE, true), (KEYED_LOCAL, false)] {
        let entry = env.state.mcp_registry.get_latest(name).await.unwrap().unwrap();
        let new = NewMcpSuggestion {
            space_id: DEFAULT_SPACE_ID.into(),
            kwant_id: env.a.clone(),
            turn_id: None,
            channel_id: None,
            direct_kwant_id: None,
            thread_id: None,
            registry_name: name.into(),
            registry_version: "1.0.0".into(),
            title: "Keyed".into(),
            description: "Takes a key.".into(),
            repository_url: None,
            reason: "You asked for it.".into(),
            plan: serde_json::to_string(entry.plan.as_ref().unwrap()).unwrap(),
        };
        let (sug, _, _) = env.state.db.create_mcp_suggestion_with_card(&new, |_| None).await.unwrap();
        let body = if header { json!({"headers": {"Authorization": LIFE}}) } else { json!({"env": {"COMPOSIO_API_KEY": LIFE}}) };
        let count = rows(&env).await.len();
        let (s, v) = call(app, "POST", &format!("/api/mcp/suggestions/{}/install", sug.id), Some(body)).await;
        install_refused(&format!("suggestion {name}"), s, &v);
        assert_eq!(rows(&env).await.len(), count, "a refused suggestion stores a row");
        let now = env.state.db.get_mcp_suggestion(&sug.id).await.unwrap().unwrap();
        assert_eq!(now.status, "pending");
        let err = now.last_error.unwrap_or_default();
        assert_eq!(err, key_guard::SAME_AS_LIFE);
        for part in LIFE.as_bytes().windows(8) {
            assert!(!err.contains(std::str::from_utf8(part).unwrap()), "the suggestion's error holds part of the key");
        }
    }
    no_life_key_sent(&fake);

    // life_sheet: a key another space's custom header holds, one only in a stdio arg, and the bots'
    // Composio key are refused before Composio is asked
    let studio = env
        .state
        .db
        .create_space(&NewSpace { name: "Studio".into(), icon: "box".into(), color: None, this_machine_enabled: true })
        .await
        .unwrap();
    let studio = SpaceId::new(studio.id);
    const K1: &str = "ak_StudioHeaderKey7777777777";
    const K2: &str = "ak_StudioArgKey88888888888";
    let row = |name: &str, transport: &str| McpServer {
        id: String::new(),
        name: name.into(),
        transport: transport.into(),
        command: None,
        args: vec![],
        url: None,
        env: BTreeMap::new(),
        headers: BTreeMap::new(),
        enabled: true,
        timeout_secs: 45,
        created_at: None,
    };
    let mut header_row = row("studio-api", "http");
    header_row.url = Some("https://studio.example.com/mcp".into());
    header_row.headers.insert("X-Api-Key".into(), K1.into());
    env.state.db.create_mcp_server(&studio, &header_row).await.unwrap();
    let mut arg_row = row("studio-local", "stdio");
    arg_row.command = Some("npx".into());
    arg_row.args = vec!["-y".into(), "studio-mcp".into(), format!("--key={K2}")];
    env.state.db.create_mcp_server(&studio, &arg_row).await.unwrap();

    let hits_before = hits(&fake).len();
    let current = rows(&env).await.into_iter().find(|r| r.name == "composio").unwrap();
    let bots_now = current.headers.get("x-api-key").cloned().unwrap();
    for (what, key) in [("header", K1), ("arg", K2), ("bots composio", bots_now.as_str())] {
        let (s, v) = call(app, "PUT", "/api/life/composio/key", Some(json!({"key": key}))).await;
        same_as_bots(&format!("life_sheet {what}"), s, &v);
        assert!(!v.to_string().contains(key), "the key is echoed");
    }
    assert_eq!(hits(&fake).len(), hits_before, "a refused Life key calls Composio");
    // The negative: a key no bot holds is saved
    let (s, v) = call(app, "PUT", "/api/life/composio/key", Some(json!({"key": "ak_LifeFreshKey3141592653"}))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["saved"], true);
}

// ---- The writer scan ----

/// Fns that write a bots' MCP server without their own check, each with why that is safe.
const WRITER_ALLOWLIST: [(&str, &str, &str); 3] = [
    ("server/connections.rs", "add_connect", "only called from add_composio after its check (asserted below)"),
    ("server/connections.rs", "move_to_session", "only called from switch_composio and replace_composio_key after their checks (asserted below)"),
    ("db/space_move.rs", "write_sealed_keys", "raw INSERT; its only caller is import_moved_space_with_keys, whose server caller checks first"),
];

const WRITERS: [&str; 3] = ["create_mcp_server", "create_mcp_server_for_kwant", "update_mcp_server"];
const CHECKS: [&str; 3] = ["refuse_life_key", "refuse_life_key_in_server", "refuse_life_key_in_sealed"];

/// Fns allowed to hold an `INSERT INTO mcp_servers` / `UPDATE mcp_servers` literal.
const SQL_FNS: [(&str, &str); 4] = [
    ("db/mod.rs", "create_mcp_server"),
    ("db/mod.rs", "update_mcp_server"),
    ("db/mcp_suggestions.rs", "create_mcp_server_for_kwant"),
    ("db/space_move.rs", "write_sealed_keys"),
];

/// Every non-test call of `callee(` in `src/`: (file, enclosing fn).
fn callers(files: &[(String, Vec<Tok>)], callee: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for (rel, toks) in files {
        let funcs = fns(toks);
        for k in 0..toks.len() {
            if is_i(toks.get(k), callee) && is_p(toks.get(k + 1), "(") && !(k > 0 && is_i(toks.get(k - 1), "fn")) {
                let f = enclosing(&funcs, k).map(|f| f.name.clone()).unwrap_or_else(|| "<no fn>".into());
                out.push((rel.clone(), f));
            }
        }
    }
    out.sort();
    out.dedup();
    out
}

fn calls_in(toks: &[Tok], start: usize, end: usize, names: &[&str]) -> bool {
    (start..end).any(|k| names.iter().any(|n| is_i(toks.get(k), n)) && is_p(toks.get(k + 1), "("))
}

fn pairs(v: &[(&str, &str)]) -> Vec<(String, String)> {
    let mut v: Vec<(String, String)> = v.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect();
    v.sort();
    v
}

#[test]
fn every_bots_key_writer_calls_refuse_life_key() {
    let files = src_files();
    let mut writers = 0;
    let mut problems = Vec::new();
    for (rel, toks) in &files {
        let funcs = fns(toks);
        for k in 0..toks.len() {
            if !(WRITERS.iter().any(|w| is_i(toks.get(k), w)) && is_p(toks.get(k + 1), "(")) || (k > 0 && is_i(toks.get(k - 1), "fn")) {
                continue;
            }
            writers += 1;
            let Some(f) = enclosing(&funcs, k) else {
                problems.push(format!("{rel}:{} writes an MCP server outside any fn", toks[k].line));
                continue;
            };
            let allowed = WRITER_ALLOWLIST.iter().any(|(file, name, _)| *file == rel && *name == f.name);
            if !allowed && !calls_in(toks, f.start, f.end, &CHECKS) {
                problems.push(format!("{rel}::{} writes an MCP server without refuse_life_key", f.name));
            }
        }
    }
    assert!(writers >= 10, "the scan found only {writers} writer calls; is it reading src/?");

    // The allowlisted fns are reached only through checked callers
    let mut expect = |callee: &str, want: &[(&str, &str)]| {
        let got = callers(&files, callee);
        if got != pairs(want) {
            problems.push(format!("{callee} is called from {got:?}, expected {want:?}"));
        }
    };
    expect("add_connect", &[("server/connections.rs", "add_composio")]);
    expect("move_to_session", &[("server/connections.rs", "replace_composio_key"), ("server/connections.rs", "switch_composio")]);
    expect("write_sealed_keys", &[("db/space_move.rs", "import_moved_space_with_keys")]);
    expect("import_moved_space_with_keys", &[("db/space_move.rs", "import_moved_space"), ("server/space_move.rs", "import")]);

    // Raw SQL writes of mcp_servers only inside the named fns
    let mut sql = Vec::new();
    let mut session_files = std::collections::BTreeSet::new();
    for (rel, toks) in &files {
        let funcs = fns(toks);
        for (k, t) in toks.iter().enumerate() {
            let T::Str(s) = &t.t else { continue };
            let squashed = s.split_whitespace().collect::<Vec<_>>().join(" ");
            if squashed.contains("INSERT INTO mcp_servers") || squashed.contains("UPDATE mcp_servers") {
                let f = enclosing(&funcs, k).map(|f| f.name.clone()).unwrap_or_else(|| "<no fn>".into());
                sql.push((rel.clone(), f));
            }
            if s.contains("composio_session") {
                session_files.insert(rel.clone());
            }
        }
    }
    sql.sort();
    sql.dedup();
    if sql != pairs(&SQL_FNS) {
        problems.push(format!("mcp_servers is written by SQL in {sql:?}, expected only {SQL_FNS:?}"));
    }
    if session_files.iter().any(|f| f != "server/connections.rs") {
        problems.push(format!("the bots' composio_session setting is named outside connections.rs: {session_files:?}"));
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}
