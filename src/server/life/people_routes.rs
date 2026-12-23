//! kwant Life onboarding G1d (onboarding spec §3): the person's People list.
//!
//! - `GET /api/life/people` → `{people: [{id, name, relation, birthday, email, origin, …}]}`.
//! - `POST /api/life/people` `{name, relation?, birthday?, email?}` → 201 with the person. The
//!   first one makes the space's `people` source ("Your people"). 422 `bad_name`,
//!   `bad_relation`, `bad_birthday` (`MM-DD`, a real day; `02-29` kept) or `bad_email`, and
//!   nothing is saved; 409 `too_many` past 200.
//! - `PATCH /api/life/people/:id`: only the named fields change, `null` clears one. 404 unknown.
//! - `DELETE /api/life/people/:id` → 204. Their future birthday Moment goes `gone`.
//! - `POST /api/life/people/import` with a `text/vcard` body (≤ 2 MB, else 413; another type
//!   415) → `{imported, skipped, over_cap, people}`. `skipped` is every card left out (no birthday,
//!   a duplicate, a full list); `over_cap` only the people left out because the list is full. Only
//!   name + birthday are kept, never an email, phone, address or note. 409 `gone` when "Forget
//!   your life" (or a source delete) landed during the import: nothing from the file is kept.
//!
//! Every write syncs the people source at once. All take `?space=<id>` (Default otherwise), are
//! the person's by path (`auth::person_only`) and refuse a bot's turn token again here.

// Handler helpers return the ready-made error `Response`
#![allow(clippy::result_large_err)]

use super::super::spaces::Scope;
use super::super::AppState;
use crate::db::life_people::{NewPerson, PeopleRefused, PersonChange};
use crate::db::spaces::SpaceId;
use crate::life::people;
use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, Path, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, patch, post};
use axum::{Json, Router};
use serde::{Deserialize, Deserializer};
use serde_json::json;

const REFUSAL: &str = "only the person reads and changes their People list";

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/life/people", get(list).post(add))
        .route("/api/life/people/:id", patch(change).delete(remove))
        .route("/api/life/people/import", post(import).layer(DefaultBodyLimit::max(people::MAX_IMPORT_BYTES)))
}

fn error(status: StatusCode, code: &str, message: &str) -> Response {
    (status, Json(json!({"error": message, "code": code}))).into_response()
}

fn internal(e: impl std::fmt::Display) -> Response {
    tracing::warn!("life people: {e}");
    error(StatusCode::INTERNAL_SERVER_ERROR, "internal", "kwant could not read or save your people")
}

/// A write raced "Forget your life" or a source delete and kept nothing (G1h F1).
fn gone() -> Response {
    error(StatusCode::CONFLICT, "gone", "Your Life data was just forgotten, so kwant kept nothing from that file.")
}

fn not_found() -> Response {
    error(StatusCode::NOT_FOUND, "not_found", "There's no such person here.")
}

fn invalid(code: &str) -> Response {
    let message = match code {
        "bad_name" => "A name is 1 to 60 characters.",
        "bad_relation" => "A relation is at most 40 characters.",
        "bad_birthday" => "A birthday is month and day, like 03-14.",
        _ => "That isn't one email address.",
    };
    error(StatusCode::UNPROCESSABLE_ENTITY, code, message)
}

async fn guard(state: &AppState, headers: &HeaderMap) -> Result<(), Response> {
    super::super::mcp_suggest::refuse_agent_tokens(state, headers, REFUSAL).await
}

/// After a write: the people source turns the list into signals now, not at the next tick.
async fn synced(state: &AppState, space: &SpaceId) -> Result<(), Response> {
    people::sync_now(state, space).await.map_err(internal)
}

fn double_option<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Option<String>>, D::Error> {
    Ok(Some(Option::deserialize(d)?))
}

async fn list(State(state): State<AppState>, headers: HeaderMap, Scope(space): Scope) -> Response {
    if let Err(r) = guard(&state, &headers).await {
        return r;
    }
    match state.db.life_people(space.as_str()).await {
        Ok(p) => Json(json!({"people": p})).into_response(),
        Err(e) => internal(e),
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AddBody {
    name: String,
    #[serde(default)]
    relation: Option<String>,
    #[serde(default)]
    birthday: Option<String>,
    #[serde(default)]
    email: Option<String>,
}

fn checked_new(b: &AddBody) -> Result<NewPerson, &'static str> {
    Ok(NewPerson {
        name: people::check_name(&b.name)?,
        relation: people::check_relation(b.relation.as_deref())?,
        birthday: b.birthday.as_deref().map(people::check_birthday).transpose()?,
        email: b.email.as_deref().map(people::check_email).transpose()?,
    })
}

async fn add(State(state): State<AppState>, headers: HeaderMap, Scope(space): Scope, Json(body): Json<AddBody>) -> Response {
    if let Err(r) = guard(&state, &headers).await {
        return r;
    }
    let new = match checked_new(&body) {
        Ok(n) => n,
        Err(code) => return invalid(code),
    };
    if let Err(e) = people::ensure_source(&state, &space).await {
        return internal(e);
    }
    let person = match state.db.life_person_add(space.as_str(), &new).await {
        Ok(Ok(p)) => p,
        Ok(Err(PeopleRefused::TooMany)) => return error(StatusCode::CONFLICT, "too_many", "Life keeps at most 200 people."),
        Err(e) => return internal(e),
    };
    if let Err(r) = synced(&state, &space).await {
        return r;
    }
    (StatusCode::CREATED, Json(person)).into_response()
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PatchBody {
    #[serde(default)]
    name: Option<String>,
    #[serde(default, deserialize_with = "double_option")]
    relation: Option<Option<String>>,
    #[serde(default, deserialize_with = "double_option")]
    birthday: Option<Option<String>>,
    #[serde(default, deserialize_with = "double_option")]
    email: Option<Option<String>>,
}

fn checked_change(b: &PatchBody) -> Result<PersonChange, &'static str> {
    let opt = |v: &Option<Option<String>>, check: fn(&str) -> Result<String, &'static str>| -> Result<Option<Option<String>>, &'static str> {
        match v {
            None => Ok(None),
            Some(None) => Ok(Some(None)),
            Some(Some(s)) => Ok(Some(Some(check(s)?))),
        }
    };
    Ok(PersonChange {
        name: b.name.as_deref().map(people::check_name).transpose()?,
        relation: match &b.relation {
            None => None,
            Some(r) => Some(people::check_relation(r.as_deref())?),
        },
        birthday: opt(&b.birthday, people::check_birthday)?,
        email: opt(&b.email, people::check_email)?,
    })
}

async fn change(State(state): State<AppState>, headers: HeaderMap, Scope(space): Scope, Path(id): Path<String>, Json(body): Json<PatchBody>) -> Response {
    if let Err(r) = guard(&state, &headers).await {
        return r;
    }
    let change = match checked_change(&body) {
        Ok(c) => c,
        Err(code) => return invalid(code),
    };
    let person = match state.db.life_person_update(space.as_str(), &id, &change).await {
        Ok(Some(p)) => p,
        Ok(None) => return not_found(),
        Err(e) => return internal(e),
    };
    if let Err(r) = synced(&state, &space).await {
        return r;
    }
    Json(person).into_response()
}

async fn remove(State(state): State<AppState>, headers: HeaderMap, Scope(space): Scope, Path(id): Path<String>) -> Response {
    if let Err(r) = guard(&state, &headers).await {
        return r;
    }
    match state.db.life_person_delete(space.as_str(), &id).await {
        Ok(true) => {}
        Ok(false) => return not_found(),
        Err(e) => return internal(e),
    }
    if let Err(r) = synced(&state, &space).await {
        return r;
    }
    StatusCode::NO_CONTENT.into_response()
}

/// A contacts file's content type: `text/vcard` (RFC 6350), or the older names for it.
fn is_vcard(headers: &HeaderMap) -> bool {
    let ct = headers.get(header::CONTENT_TYPE).and_then(|v| v.to_str().ok()).unwrap_or_default();
    let mime = ct.split(';').next().unwrap_or_default().trim().to_ascii_lowercase();
    matches!(mime.as_str(), "text/vcard" | "text/x-vcard" | "text/directory")
}

async fn import(State(state): State<AppState>, headers: HeaderMap, Scope(space): Scope, body: Bytes) -> Response {
    if let Err(r) = guard(&state, &headers).await {
        return r;
    }
    if !is_vcard(&headers) {
        return error(StatusCode::UNSUPPORTED_MEDIA_TYPE, "not_vcard", "Upload a contacts file (.vcf).");
    }
    if body.len() > people::MAX_IMPORT_BYTES {
        return error(StatusCode::PAYLOAD_TOO_LARGE, "too_big", "A contacts file is at most 2 MB.");
    }
    let text = String::from_utf8_lossy(&body);
    // The file has its own cap of 200, so people past it never reach the database's count
    let (found, skipped, over_in_file) = people::people_of_vcf(&text);
    let source = match people::ensure_source(&state, &space).await {
        Ok(s) => s,
        Err(e) => return internal(e),
    };
    let (imported, over_in_list) = match state.db.life_people_import(space.as_str(), &source.id, &found).await {
        Ok(n) => n,
        // Forgotten (or the source deleted) since ensure_source: nothing was kept
        Err(e) if crate::db::life::source_gone(&e) => return gone(),
        Err(e) => return internal(e),
    };
    if let Err(r) = synced(&state, &space).await {
        return r;
    }
    match state.db.life_people(space.as_str()).await {
        Ok(p) => {
            Json(json!({"imported": imported, "skipped": skipped + over_in_list, "over_cap": over_in_file + over_in_list, "people": p})).into_response()
        }
        Err(e) => internal(e),
    }
}
