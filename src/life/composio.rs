//! G1e API shell (red proof, not for merge): kwant Life's own Composio reader. Every type and
//! name the G1e tests use, with no behaviour: nothing is allowed, nothing runs, no key is found.
#![allow(dead_code, unused_variables)]

use crate::config::Config;
use crate::db::{Database, DbError};
use crate::life::sources::Kind;
use crate::mcp::composio::ComposioApi;
use crate::server::AppState;
use chrono::{DateTime, Utc};
use serde_json::Value;
#[cfg(test)]
use std::sync::Arc;
use zeroize::Zeroizing;

pub const READS_PER_MONTH_SELF: i64 = 3000;
pub const READS_PER_MONTH_CLOUD: i64 = 500;
pub const MAX_IN_FLIGHT: usize = 3;
pub const KEY_NAME: &str = "composio-key";
pub const KEY_ORIGIN: &str = "https://backend.composio.dev";
pub const INSTALL_SETTING: &str = "life_install_id";

pub const ALLOWED: &[(Kind, &[&str])] = &[];
pub const SEND_AFTER_YES: &[(Kind, &[&str])] = &[];

pub fn allowed_slugs(kind: Kind) -> &'static [&'static str] {
    &[]
}

pub fn allowed(kind: Kind, slug: &str) -> bool {
    false
}

pub fn send_allowed(kind: Kind, slug: &str) -> bool {
    false
}

pub fn toolkit(kind: Kind) -> Option<&'static str> {
    None
}

pub fn kind_of_toolkit(toolkit: &str) -> Option<Kind> {
    None
}

pub fn life_user(install: &str, space: &str) -> String {
    String::new()
}

pub async fn install_id(db: &Database) -> Result<String, DbError> {
    Ok(String::new())
}

pub enum KeySource {
    Vault(Zeroizing<String>),
    Cloud(Zeroizing<String>),
    None { reason: &'static str },
}

impl KeySource {
    pub fn secret(&self) -> Option<&str> {
        None
    }

    pub fn name(&self) -> &'static str {
        ""
    }
}

pub async fn vault_key(state: &AppState) -> Option<Zeroizing<String>> {
    None
}

pub async fn key(state: &AppState) -> KeySource {
    KeySource::None { reason: "" }
}

pub fn reads_cap(config: &Config) -> i64 {
    0
}

pub struct LifeCall {
    pub slug: &'static str,
    pub args: Value,
}

pub struct Life<'a> {
    pub api: &'a ComposioApi,
    pub db: &'a Database,
    pub key: &'a str,
    pub user: &'a str,
    pub space: &'a str,
    pub reads_cap: i64,
    pub now: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Ran {
    pub data: Value,
    pub session_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LifeComposioError {
    Refused,
    Budget,
    Reconnect,
    Waiting { retry_after: Option<u64> },
    Error(String),
}

impl LifeComposioError {
    pub fn status(&self) -> &'static str {
        ""
    }

    pub fn message(&self) -> String {
        String::new()
    }
}

pub async fn run(life: &Life<'_>, kind: Kind, session: Option<&str>, call: LifeCall) -> Result<Ran, LifeComposioError> {
    Err(LifeComposioError::Refused)
}

pub(crate) async fn run_send(life: &Life<'_>, kind: Kind, slug: &str, args: &Value, account_id: Option<&str>) -> Result<Value, LifeComposioError> {
    Err(LifeComposioError::Refused)
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{routing::post, Json, Router};
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// §5.8: a month whose reads are used up still sends what the person approved.
    #[tokio::test]
    async fn sends_not_blocked_by_read_budget() {
        let hits = Arc::new(AtomicUsize::new(0));
        let h = hits.clone();
        let app = Router::new().route(
            "/api/v3.1/tools/execute/:slug",
            post(move || {
                let h = h.clone();
                async move {
                    h.fetch_add(1, Ordering::SeqCst);
                    Json(serde_json::json!({"data": {"id": "sent-1"}, "error": null, "successful": true}))
                }
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let tmp = tempfile::tempdir().unwrap();
        let db = Database::init(tmp.path()).await.unwrap();
        let api = ComposioApi::new(&url);
        let now = Utc::now();
        let life = Life { api: &api, db: &db, key: "ak_life_test_key_0123456789", user: "kwant-life-0a1b2c3d-default", space: "default", reads_cap: 1, now };
        assert!(db.life_composio_claim_read("default", 1, now).await.unwrap());
        assert!(!db.life_composio_claim_read("default", 1, now).await.unwrap(), "the read budget is used up");
        let read = run(&life, Kind::ComposioGmail, Some("sess_1"), LifeCall { slug: "GMAIL_FETCH_EMAILS", args: serde_json::json!({}) }).await;
        assert_eq!(read, Err(LifeComposioError::Budget));
        let sent = run_send(&life, Kind::ComposioGmail, "GMAIL_SEND_EMAIL", &serde_json::json!({"to": "a@example.com"}), Some("ca_1")).await;
        assert_eq!(sent, Ok(serde_json::json!({"id": "sent-1"})));
        assert_eq!(hits.load(Ordering::SeqCst), 1);
        assert_eq!(db.life_composio_calls("default", now).await.unwrap(), (1, 1));
        assert_eq!(run_send(&life, Kind::ComposioGmail, "GMAIL_FETCH_EMAILS", &serde_json::json!({}), None).await, Err(LifeComposioError::Refused));
        assert_eq!(hits.load(Ordering::SeqCst), 1, "a read slug never goes through the send door");
    }
}
