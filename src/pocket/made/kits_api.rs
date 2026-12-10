//! pa12 L8 (autonomy/pocket-apps/pa12/L8/brief.md): "Save as my kit" and importing a kit file.
//! The person's routes on the main port, person-only in `auth::guard` like `/api/pockets` (a bot
//! token gets 403 `person_only`). While pocket apps are off every route answers 404
//! `pocket_apps_off`.
//!
//! - `GET    /api/pocket-kits`              `{kits: [{id, title, version, source, created_at}], max}`
//!   newest first, without the spec or the screens
//! - `POST   /api/pocket-kits`              `{code, version?}` → 201 `{id, title, version, source: "mine", created_at}`:
//!   a copy of that version (or the live one) of a made pocket. 409 `not_checked` for a version
//!   that didn't pass its check, 409 `too_many_kits` past [`MAX_MADE_KITS`]. pa12 IM8: a version
//!   copied from an imported kit saves as `source: "imported"`, so the label isn't laundered
//! - `POST   /api/pocket-kits/import`       a kit file (below, at most 512 KB) → 201 the same, `source: "imported"`
//! - `DELETE /api/pocket-kits/:id`          204; pockets made from it keep their own copy
//! - `GET    /api/pocket-kits/:id/file`     the kit file, as a download
//! - `POST   /api/pocket-kits/:id/pocket`   201 `{pocket: card, host_key, version}`: a new made pocket
//!   (owned by the person) holding a copy of the kit as version 1, a draft. Nothing is live: the
//!   card runs the full check (`POST /api/pockets/:code/app/check`) and only a version that passed
//!   goes live (`POST /api/pockets/:code/app/live`). 404 `pocket_make_off` while pocket apps are
//!   on and only "Make your own" is off (should-fix #16), 404 `pocket_apps_off` while `made` is off
//!   for any other reason
//!
//! The kit file: `{"format": "made-kit/1", "spec": {...}, "screens": {"phone"|"screen": {html, css, js}}}`.
//! An export replaces each secret's text with a placeholder ("‹secret 1›"), so a file passed on
//! never carries the answers (the kit on this box keeps them).
//!
//! An import is untrusted code (security-review.md T10, rigel-cases HI3/HI6): a duplicate or
//! unknown key is refused, as are bot hooks, a retention longer than the default, more than 60
//! players, a spec the validator refuses and a screen the lint refuses, each with one sentence,
//! and then nothing is stored. Any hashes in the file are ignored: each surface's document and its
//! CSP hashes are rebuilt here ([`versions::document`]). A pocket made from an imported kit marks
//! its versions [`IMPORTED_BY`], and the person's card says `imported: true` while the live (or,
//! with none live, the newest) version is one of them.

use super::super::host_api::{self, card};
use super::super::kits::{Kit, MADE_ID};
use super::super::{CreateRequest, PResult, PocketError};
use super::versions::{self, Screen, Surface};
use super::{check, dry_run, lint, secrets, spec, Made};
use crate::db::pocket::{MadeKitRow, MAX_MADE_KITS};
use crate::server::AppState;
use axum::extract::{DefaultBodyLimit, Path, State};
use axum::http::{header, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use chrono::Utc;
use serde::de::{self, Deserializer, MapAccess, SeqAccess, Visitor};
use serde::Deserialize;
use serde_json::{json, Map, Value};
use std::fmt;

/// The only kit file format this kwant reads and writes.
pub const FORMAT: &str = "made-kit/1";
/// The largest kit file an import takes.
pub const MAX_IMPORT_BYTES: usize = 512 * 1024;
/// `made_by` on a version copied from an imported kit (a kwant id is a UUID, so it never clashes).
pub const IMPORTED_BY: &str = "kit:imported";
pub const MINE: &str = "mine";
pub const IMPORTED: &str = "imported";

/// Keys that would wire a bot or an outside call into an app; a kit file brings none (HI3).
const HOOK_KEYS: &[&str] = &["hook", "hooks", "webhook", "webhooks", "bot", "bots", "answer_bot", "callback", "callbacks"];

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/pocket-kits", get(list).post(save))
        .route("/api/pocket-kits/import", post(import).layer(DefaultBodyLimit::max(MAX_IMPORT_BYTES)))
        .route("/api/pocket-kits/:id", delete(remove))
        .route("/api/pocket-kits/:id/file", get(file))
        .route("/api/pocket-kits/:id/pocket", post(make_pocket))
}

fn no_such_kit() -> PocketError {
    PocketError::new(StatusCode::NOT_FOUND, "no_such_kit", "There's no saved kit with that id.")
}

fn too_many() -> PocketError {
    PocketError::new(
        StatusCode::CONFLICT,
        "too_many_kits",
        format!("You have {MAX_MADE_KITS} saved kits, the most kwant keeps: delete one to save another."),
    )
}

fn bad_file(m: impl Into<String>) -> PocketError {
    PocketError::new(StatusCode::BAD_REQUEST, "bad_kit_file", m)
}

/// A kit id as this box makes them (32 lowercase hex); anything else is a missing kit.
fn valid_id(id: &str) -> bool {
    id.len() == 32 && id.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

async fn kit_row(state: &AppState, id: &str) -> PResult<MadeKitRow> {
    if !valid_id(id) {
        return Err(no_such_kit());
    }
    state.db.made_kit(id).await?.ok_or_else(no_such_kit)
}

fn info(k: &MadeKitRow) -> Value {
    json!({ "id": k.id, "title": k.title, "version": k.version, "source": k.source, "created_at": k.created_at })
}

async fn store(state: &AppState, k: MadeKitRow) -> PResult<Response> {
    if !state.db.made_kit_insert(&k).await? {
        return Err(too_many());
    }
    Ok((StatusCode::CREATED, Json(info(&k))).into_response())
}

async fn list(State(state): State<AppState>) -> PResult<Json<Value>> {
    host_api::on(&state).await?;
    let kits = state.db.made_kits().await?;
    Ok(Json(json!({ "kits": kits, "max": MAX_MADE_KITS })))
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct SaveRequest {
    code: String,
    #[serde(default)]
    version: Option<i64>,
}

/// Versions that passed the full check: `passed`, the live one, and ones that were live before.
/// A rolled-back version is `failed` (the person's "no") and isn't one.
fn checked(state: &str) -> bool {
    [versions::PASSED, versions::LIVE, versions::RETIRED].contains(&state)
}

async fn save(State(state): State<AppState>, Json(req): Json<SaveRequest>) -> PResult<Response> {
    let s = host_api::found(&state, &req.code).await?;
    if s.row.kit != MADE_ID {
        return Err(PocketError::not_found());
    }
    let not_checked = || PocketError::new(StatusCode::CONFLICT, "not_checked", "Only an app that passed its check can be saved.");
    let version = match req.version {
        Some(v) => v,
        None => state.db.pocket_app_live_version(&s.row.code).await?.ok_or_else(not_checked)?,
    };
    let row = state
        .db
        .pocket_app_version(&s.row.code, version)
        .await?
        .ok_or_else(|| PocketError::new(StatusCode::NOT_FOUND, "no_such_version", "That version isn't in this pocket."))?;
    if !checked(&row.state) {
        return Err(not_checked());
    }
    let spec: Value = serde_json::from_str(&row.spec).unwrap_or(Value::Null);
    let docs = json!({ "phone": row.phone_doc, "screen": row.screen_doc });
    store(
        &state,
        MadeKitRow {
            id: uuid::Uuid::new_v4().simple().to_string(),
            title: Made.title(&spec),
            version: row.version,
            spec: row.spec,
            docs: docs.to_string(),
            hashes: row.hashes,
            // pa12 IM8: a version copied from an imported kit stays `imported` when saved, so a
            // pocket made from the saved kit still tells guests it came from a file
            source: if row.made_by.as_deref() == Some(IMPORTED_BY) { IMPORTED } else { MINE }.into(),
            created_at: Utc::now(),
        },
    )
    .await
}

async fn remove(State(state): State<AppState>, Path(id): Path<String>) -> PResult<StatusCode> {
    host_api::on(&state).await?;
    if !valid_id(&id) || !state.db.made_kit_delete(&id).await? {
        return Err(no_such_kit());
    }
    Ok(StatusCode::NO_CONTENT)
}

/// The app's own html, css and js back out of a stored document. [`versions::document`] refuses
/// any part that could end its element early, so each boundary below is the first of its kind.
pub fn screen_of(surface: Surface, doc: &str) -> Option<Screen> {
    let head = format!("<!doctype html><html data-surface=\"{}\"><head><meta charset=\"utf-8\"><script>", surface.as_str());
    let rest = doc.strip_prefix(head.as_str())?;
    let (_prelude, rest) = rest.split_once("</script><style>")?;
    let (_pocket_css, rest) = rest.split_once("</style><style>")?;
    let (css, rest) = rest.split_once("</style></head><body>")?;
    let (html, rest) = rest.split_once("<script>")?;
    let js = rest.strip_suffix("</script></body></html>")?;
    Some(Screen { html: html.into(), css: css.into(), js: js.into() })
}

/// A kit's screens, per surface it has a document for.
fn screens(k: &MadeKitRow) -> PResult<[Option<Screen>; 2]> {
    let docs: Value = serde_json::from_str(&k.docs).unwrap_or(Value::Null);
    let mut out = [None, None];
    for (i, surface) in [Surface::Phone, Surface::Screen].into_iter().enumerate() {
        if let Some(doc) = docs[surface.as_str()].as_str() {
            out[i] = Some(screen_of(surface, doc).ok_or_else(|| {
                tracing::warn!("pocket kits: kit {}'s {} document doesn't read back", k.id, surface.as_str());
                PocketError::new(StatusCode::INTERNAL_SERVER_ERROR, "internal", "Something went wrong on the host's computer. Try again.")
            })?);
        }
    }
    Ok(out)
}

/// The kit file for one kit: secrets as placeholders, screens as the app wrote them.
pub fn file_json(k: &MadeKitRow) -> PResult<Value> {
    let spec: Value = serde_json::from_str(&k.spec).unwrap_or(Value::Null);
    let mut out = Map::new();
    for (surface, screen) in [Surface::Phone, Surface::Screen].into_iter().zip(screens(k)?) {
        if let Some(s) = screen {
            out.insert(surface.as_str().into(), json!({ "html": s.html, "css": s.css, "js": s.js }));
        }
    }
    Ok(json!({ "format": FORMAT, "spec": secrets::spec_for_builder(&spec), "screens": out }))
}

/// A file name from the title: ASCII letters and digits only, never a quote or a path.
fn file_name(title: &str) -> String {
    let mut slug = String::new();
    for c in title.chars() {
        if c.is_ascii_alphanumeric() {
            slug.push(c.to_ascii_lowercase());
        } else if !slug.ends_with('-') && !slug.is_empty() {
            slug.push('-');
        }
        if slug.len() >= 40 {
            break;
        }
    }
    let slug = slug.trim_end_matches('-');
    format!("{}.made-kit.json", if slug.is_empty() { "kit" } else { slug })
}

async fn file(State(state): State<AppState>, Path(id): Path<String>) -> PResult<Response> {
    host_api::on(&state).await?;
    let k = kit_row(&state, &id).await?;
    let body = serde_json::to_string_pretty(&file_json(&k)?).unwrap_or_default();
    let mut res = (StatusCode::OK, body).into_response();
    let h = res.headers_mut();
    h.insert(header::CONTENT_TYPE, HeaderValue::from_static("application/json"));
    h.insert(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    if let Ok(v) = HeaderValue::from_str(&format!("attachment; filename=\"{}\"", file_name(&k.title))) {
        h.insert(header::CONTENT_DISPOSITION, v);
    }
    Ok(res)
}

// ---- Import ----

/// JSON that refuses a key given twice in one object (HI3: which one wins differs between parsers).
struct Strict(Value);

impl<'de> Deserialize<'de> for Strict {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        d.deserialize_any(StrictVisitor).map(Strict)
    }
}

struct StrictVisitor;

impl<'de> Visitor<'de> for StrictVisitor {
    type Value = Value;

    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("JSON")
    }
    fn visit_bool<E>(self, v: bool) -> Result<Value, E> {
        Ok(Value::Bool(v))
    }
    fn visit_i64<E>(self, v: i64) -> Result<Value, E> {
        Ok(v.into())
    }
    fn visit_u64<E>(self, v: u64) -> Result<Value, E> {
        Ok(v.into())
    }
    fn visit_f64<E>(self, v: f64) -> Result<Value, E> {
        Ok(serde_json::Number::from_f64(v).map_or(Value::Null, Value::Number))
    }
    fn visit_str<E>(self, v: &str) -> Result<Value, E> {
        Ok(Value::String(v.to_owned()))
    }
    fn visit_string<E>(self, v: String) -> Result<Value, E> {
        Ok(Value::String(v))
    }
    fn visit_unit<E>(self) -> Result<Value, E> {
        Ok(Value::Null)
    }
    fn visit_none<E>(self) -> Result<Value, E> {
        Ok(Value::Null)
    }
    fn visit_some<D: Deserializer<'de>>(self, d: D) -> Result<Value, D::Error> {
        Strict::deserialize(d).map(|s| s.0)
    }
    fn visit_seq<A: SeqAccess<'de>>(self, mut a: A) -> Result<Value, A::Error> {
        let mut out = Vec::new();
        while let Some(Strict(v)) = a.next_element()? {
            out.push(v);
        }
        Ok(Value::Array(out))
    }
    fn visit_map<A: MapAccess<'de>>(self, mut a: A) -> Result<Value, A::Error> {
        let mut out = Map::new();
        while let Some(k) = a.next_key::<String>()? {
            if out.contains_key(&k) {
                return Err(de::Error::custom(format!("the key {:?} is there twice", short(&k))));
            }
            let Strict(v) = a.next_value()?;
            out.insert(k, v);
        }
        Ok(Value::Object(out))
    }
}

fn short(s: &str) -> String {
    s.chars().take(40).collect()
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct KitFile {
    format: String,
    spec: Value,
    #[serde(default)]
    screens: Map<String, Value>,
    /// Another tool's hashes; never used (they're rebuilt from the screens).
    #[serde(default, rename = "hashes")]
    _hashes: Option<Value>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct FileScreen {
    #[serde(default)]
    html: String,
    #[serde(default)]
    css: String,
    #[serde(default)]
    js: String,
}

fn refused(code: &'static str, m: impl Into<String>) -> PocketError {
    PocketError::new(StatusCode::BAD_REQUEST, code, m)
}

/// A hook key at the top of the file or the spec.
fn hook_in(v: &Value) -> Option<&str> {
    v.as_object()?.keys().map(String::as_str).find(|k| HOOK_KEYS.contains(&k.to_ascii_lowercase().as_str()) || k.starts_with("on_"))
}

/// Checks a kit file the way an untrusted one must be checked and returns the kit to store, its
/// documents and hashes rebuilt here. Every refusal is one sentence; nothing is stored on any.
pub fn read_file(body: &[u8]) -> PResult<MadeKitRow> {
    if body.len() > MAX_IMPORT_BYTES {
        return Err(PocketError::new(StatusCode::PAYLOAD_TOO_LARGE, "kit_too_big", "A kit file can be at most 512 KB."));
    }
    let Strict(raw) = serde_json::from_slice(body).map_err(|e| bad_file(format!("This isn't a kit file kwant can read: {e}.")))?;
    for v in [&raw, &raw["spec"]] {
        if let Some(k) = hook_in(v) {
            return Err(refused(
                "bot_hooks",
                format!("An imported kit can't bring bot hooks (\"{}\"): it runs only kwant's own blocks and its own screens.", short(k)),
            ));
        }
    }
    let f: KitFile = serde_json::from_value(raw).map_err(|e| bad_file(format!("This isn't a kit file kwant can read: {e}.")))?;
    if f.format != FORMAT {
        return Err(bad_file(format!("This kit file is \"{}\"; this kwant reads only {FORMAT}.", short(&f.format))));
    }
    let spec = f.spec;
    if spec["retention"].as_str().is_some_and(|r| r != "after_end" && r != "at_end") {
        return Err(refused(
            "retention_too_long",
            "An imported kit keeps data no longer than kwant's default (7 days after it ends): use retention \"after_end\" or \"at_end\".",
        ));
    }
    if spec["max_players"].as_f64().is_some_and(|n| n > spec::MAX_PLAYERS as f64) {
        return Err(refused("too_many_players", format!("An imported kit can have at most {} players.", spec::MAX_PLAYERS)));
    }
    spec::validate(&spec).map_err(|m| refused("bad_spec", m))?;
    let mut docs = Map::new();
    let mut hashes = Map::new();
    for (name, v) in f.screens {
        let Some(surface) = Surface::parse(&name) else {
            return Err(bad_file(format!("A kit file has a phone and a screen, not \"{}\".", short(&name))));
        };
        let s: FileScreen = serde_json::from_value(v).map_err(|e| bad_file(format!("The {name} screen isn't html, css and js: {e}.")))?;
        let which = match surface {
            Surface::Phone => lint::Surface::Phone,
            Surface::Screen => lint::Surface::Screen,
        };
        if let Some(r) = lint::lint(which, &s.html, &s.css, &s.js).refusals.into_iter().next() {
            return Err(refused("lint_refused", format!("The {name} screen was refused: {}", r.sentence)));
        }
        let screen = Screen { html: s.html, css: s.css, js: s.js };
        let (doc, h) = versions::document(surface, &screen).map_err(|m| refused("bad_screen", m))?;
        docs.insert(name.clone(), Value::String(doc));
        hashes.insert(name, h.to_json());
    }
    for surface in ["phone", "screen"] {
        docs.entry(surface).or_insert(Value::Null);
    }
    Ok(MadeKitRow {
        id: uuid::Uuid::new_v4().simple().to_string(),
        title: Made.title(&spec),
        version: 1,
        spec: serde_json::to_string(&spec).unwrap_or_default(),
        docs: Value::Object(docs).to_string(),
        hashes: Value::Object(hashes).to_string(),
        source: IMPORTED.into(),
        created_at: Utc::now(),
    })
}

async fn import(State(state): State<AppState>, body: axum::body::Bytes) -> PResult<Response> {
    host_api::on(&state).await?;
    let k = read_file(&body)?;
    store(&state, k).await
}

// ---- A pocket from a kit ----

async fn make_pocket(State(state): State<AppState>, Path(id): Path<String>) -> PResult<Response> {
    host_api::on(&state).await?;
    if !super::super::enabled_for(&state.db, MADE_ID).await {
        return Err(host_api::made_refused(&state).await);
    }
    let k = kit_row(&state, &id).await?;
    let spec: Value = serde_json::from_str(&k.spec).unwrap_or(Value::Null);
    let [phone, screen] = screens(&k)?;
    let req = CreateRequest { kit: MADE_ID.into(), spec: spec.clone(), ..Default::default() };
    let (s, host_key) = super::super::create(&state, req).await?;
    let code = s.row.code.clone();
    let made_by = (k.source == IMPORTED).then(|| IMPORTED_BY.to_string());
    let version = match versions::draft(&state, &code, versions::Draft { spec, phone, screen, made_by }).await {
        Ok(v) => v,
        Err(e) => {
            // A copy that can't be stored takes its new pocket with it
            let _ = super::super::delete(&state, &code).await;
            return Err(e);
        }
    };
    let s = super::super::snapshot(&state, &code).await?.ok_or_else(PocketError::not_found)?;
    let pocket = person_card(&state, &s).await?;
    Ok((StatusCode::CREATED, Json(json!({ "pocket": pocket, "host_key": host_key, "version": version }))).into_response())
}

/// The person's card, plus `imported` for a made pocket (P3 shows where the app came from).
pub async fn person_card(state: &AppState, s: &super::super::Snapshot) -> PResult<Value> {
    let mut c = card(s);
    if s.row.kit == MADE_ID {
        c["imported"] = json!(imported(state, &s.row.code).await?);
    }
    Ok(c)
}

/// The live version (or, with none live, the newest) came from an imported kit.
pub async fn imported(state: &AppState, code: &str) -> PResult<bool> {
    let versions = state.db.pocket_app_versions(code).await?;
    let pick = versions.iter().find(|v| v.state == versions::LIVE).or(versions.first());
    Ok(pick.is_some_and(|v| v.made_by.as_deref() == Some(IMPORTED_BY)))
}

// ---- The full check, for the person's card ----

/// Starts the full check on a draft (L5's dry run, then K3's browser check) in the background:
/// the version is `checking` when this returns and becomes `passed` or `failed` with its report.
/// The same steps as `pocket_make check`. 409 `version_moved_on` for anything but a draft.
pub async fn start_check(state: &AppState, code: &str, version: i64) -> PResult<()> {
    let row = state
        .db
        .pocket_app_version(code, version)
        .await?
        .ok_or_else(|| PocketError::new(StatusCode::NOT_FOUND, "no_such_version", "That version isn't in this pocket."))?;
    if row.state != versions::DRAFT {
        return Err(PocketError::new(StatusCode::CONFLICT, "version_moved_on", "That version's check is over."));
    }
    versions::set_check(state, code, version, versions::CHECKING, None).await?;
    let spec: Value = serde_json::from_str(&row.spec).unwrap_or(Value::Null);
    let (state, code) = (state.clone(), code.to_string());
    tokio::spawn(async move {
        let result = match spec::validate(&spec) {
            Err(m) => Err(m),
            Ok(()) => match dry_run::run(&state, &spec).await {
                Ok(mut done) => check::run(&state, &code, version).await.map(|more| {
                    done.extend(more);
                    done
                }),
                Err(e) => Err(e),
            },
        };
        let (to, report) = match result {
            Ok(done) => (versions::PASSED, format!("Dry run passed: {}.", done.join(", "))),
            Err(report) => (versions::FAILED, report),
        };
        if let Err(e) = versions::set_check(&state, &code, version, to, Some(&report)).await {
            tracing::warn!("pocket kits: saving the check of {code} v{version}: {}", e.message);
        }
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_document_reads_back_into_the_same_screen() {
        let s = Screen { html: "<main><h1>Hi</h1><p>a &lt;script&gt;</p></main>".into(), css: "h1{color:red}\r\n".into(), js: "kwant.on(()=>{});".into() };
        for surface in [Surface::Phone, Surface::Screen] {
            let (doc, _) = versions::document(surface, &s).unwrap();
            let back = screen_of(surface, &doc).unwrap();
            assert_eq!(back.html, s.html);
            assert_eq!(back.css, "h1{color:red}\n");
            assert_eq!(back.js, s.js);
            assert_eq!(versions::document(surface, &back).unwrap().0, doc);
        }
        assert!(screen_of(Surface::Phone, "<html></html>").is_none());
    }

    #[test]
    fn file_names_are_plain() {
        assert_eq!(file_name("Book club: who read it?"), "book-club-who-read-it.made-kit.json");
        assert_eq!(file_name("\"../../x\""), "x.made-kit.json");
        assert_eq!(file_name("Привіт"), "kit.made-kit.json");
    }

    #[test]
    fn duplicate_keys_are_refused_at_any_depth() {
        assert!(serde_json::from_str::<Strict>(r#"{"a":1,"b":{"c":[1,{"d":2}]}}"#).is_ok());
        assert!(serde_json::from_str::<Strict>(r#"{"a":1,"a":2}"#).is_err());
        assert!(serde_json::from_str::<Strict>(r#"{"s":{"x":[{"k":1,"k":1}]}}"#).is_err());
        let Strict(v) = serde_json::from_str(r#"{"n":1.5,"m":-2,"z":null}"#).unwrap();
        assert_eq!(v, json!({"n": 1.5, "m": -2, "z": null}));
    }

    #[test]
    fn only_ids_this_box_makes() {
        assert!(valid_id(&uuid::Uuid::new_v4().simple().to_string()));
        assert!(!valid_id("../etc"));
        assert!(!valid_id("ABCDEF0123456789ABCDEF0123456789"));
    }
}
