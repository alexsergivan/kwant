//! Notion into Life (onboarding spec §5.3–§5.6, slice G1g): only the pages the person picked,
//! once a day ([`crate::db::life_sources::NOTION_SYNC_EVERY_HOURS`]).
//!
//! - **Quick connect** (`composio_notion`): `NOTION_GET_PAGE_MARKDOWN` for one picked page per
//!   call, and `NOTION_FETCH_BLOCK_CONTENTS` for the same page when the markdown doesn't come.
//!   `NOTION_SEARCH_NOTION_PAGE` only fills the picker. Every call goes through
//!   [`crate::life::composio::run`].
//! - **Token** (`notion_token`): [`NotionApi`], a client for `https://api.notion.com` that knows
//!   the [`PATHS`] and nothing else. The token is in the vault, never in `config` or a log.
//!
//! The picked-pages check sits in front of both ([`read_page`], [`NotionApi::send`]): a page id
//! that isn't in the source's `config.pages` is refused before any request.
//!
//! A page's text goes to the no-tools reader ([`crate::life::reader`]), which must quote every
//! fact. Nothing in a page is followed as an instruction, and a page picks no argument here. A
//! page whose text hasn't changed isn't read by the model again. Only the page's own blocks are
//! read: a sub-page or a nested block has an id the person didn't pick.

use super::google::{self, GoogleFail};
use super::{hint_of, mail, person_tz, secret_of, Kind, LifeSourceRow, Pass, Stop, SyncCtx};
use crate::db::life::NewSignal;
use crate::db::spaces::SpaceId;
use crate::life::composio::{self as lc, Life, LifeCall, LifeComposioError, Ran};
use crate::life::moments::SignalKind;
use crate::life::reader::{Ask, ReadError, ReadOutput, ReadRequest, MAX_SOURCE_CHARS};
use crate::server::AppState;
use reqwest::Method;
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::time::Duration;

pub const SEARCH: &str = "NOTION_SEARCH_NOTION_PAGE";
pub const PAGE_MARKDOWN: &str = "NOTION_GET_PAGE_MARKDOWN";
pub const BLOCKS: &str = "NOTION_FETCH_BLOCK_CONTENTS";
/// Most pages one source reads.
pub const MAX_PAGES: usize = 10;
/// Most pages the picker shows.
pub const MAX_PICKER: usize = 50;
pub const MAX_QUERY_CHARS: usize = 100;
/// The one host a Notion token is ever sent to.
pub const NOTION_HOST: &str = "https://api.notion.com";
/// The `Notion-Version` every request names.
pub const NOTION_VERSION: &str = "2022-06-28";
/// Every request the token client can make. `{id}` must be one of the picked pages.
pub const PATHS: &[(&str, &str)] =
    &[("GET", "/v1/users/me"), ("POST", "/v1/search"), ("GET", "/v1/pages/{id}"), ("GET", "/v1/blocks/{id}/children")];
/// Most `children` answers (100 blocks each) read for one page.
const MAX_CHILDREN_CALLS: usize = 5;
const MAX_BODY_BYTES: usize = 5 * 1024 * 1024;
const TIMEOUT_SECS: u64 = 20;
const SIGNAL_LABEL: &str = "your Notion";
const NOT_SAVED: &str = "kwant couldn't save what it found.";

/// A Notion page id as `8-4-4-4-12` lowercase, or `None` when it isn't one.
pub fn page_id(raw: &str) -> Option<String> {
    let raw = raw.trim();
    if !matches!(raw.len(), 32 | 36) {
        return None;
    }
    uuid::Uuid::parse_str(raw).ok().map(|u| u.hyphenated().to_string())
}

/// The pages a source may read, from its `config`.
pub fn picked(row: &LifeSourceRow) -> Vec<String> {
    let config = google::config_of(row);
    let mut out: Vec<String> = Vec::new();
    for id in config.get("pages").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).filter_map(page_id) {
        if !out.contains(&id) && out.len() < MAX_PAGES {
            out.push(id);
        }
    }
    out
}

/// The page ids a person picked, checked: at most [`MAX_PAGES`], each a page id, no repeats.
pub fn check_pages(pages: &[String]) -> Result<Vec<String>, String> {
    let mut out: Vec<String> = Vec::new();
    for p in pages {
        let id = page_id(p).ok_or("That isn't a Notion page.")?;
        if !out.contains(&id) {
            out.push(id);
        }
    }
    if out.len() > MAX_PAGES {
        return Err(format!("Pick at most {MAX_PAGES} Notion pages."));
    }
    Ok(out)
}

/// `raw` as a picked page's id, or `None`: the check in front of every page read.
fn allowed_page(raw: &str, picked: &[String]) -> Option<String> {
    page_id(raw).filter(|id| picked.contains(id))
}

// ---- The picker ----

/// One page in the picker. Shown to the person only: never stored, never sent to a model.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PickerPage {
    pub id: String,
    pub title: String,
}

/// The `plain_text` of a rich text list, joined.
fn plain(v: &Value) -> String {
    v.as_array().into_iter().flatten().filter_map(|t| t["plain_text"].as_str().or_else(|| t["text"]["content"].as_str())).collect()
}

/// A page object's title (its one `title` property).
fn title_of(page: &Value) -> String {
    let title = page["properties"].as_object().into_iter().flat_map(|p| p.values()).find(|p| p["title"].is_array()).map(|p| plain(&p["title"]));
    let title = title.or_else(|| page["title"].as_str().map(str::to_string)).unwrap_or_default();
    google::clean_text(&title, 200)
}

fn in_trash(page: &Value) -> bool {
    page["archived"] == true || page["in_trash"] == true
}

/// The pages in a search answer (Notion's own, or Composio's around it).
pub fn picker_pages(data: &Value) -> Vec<PickerPage> {
    let mut out: Vec<PickerPage> = Vec::new();
    for p in google::array_in(data, &["results", "pages"]) {
        let Some(id) = p["id"].as_str().and_then(page_id) else { continue };
        if p["object"].as_str().is_some_and(|o| o != "page") || in_trash(p) || out.iter().any(|o| o.id == id) {
            continue;
        }
        let title = title_of(p);
        out.push(PickerPage { id, title: if title.is_empty() { "Untitled".into() } else { title } });
        if out.len() >= MAX_PICKER {
            break;
        }
    }
    out
}

fn query_of(q: &str) -> String {
    google::clean_text(q, MAX_QUERY_CHARS)
}

/// The picker's pages through Life's Composio user `user`.
pub async fn search_composio(state: &AppState, space: &SpaceId, key: &str, user: &str, q: &str) -> Result<Vec<PickerPage>, LifeComposioError> {
    let life = Life { api: state.composio_api.as_ref(), db: &state.db, key, user, space: space.as_str(), reads_cap: lc::reads_cap(&state.config), now: crate::clock::now() };
    let args = json!({"query": query_of(q), "page_size": MAX_PICKER, "filter_property": "object", "filter_value": "page"});
    let ran = lc::run(&life, Kind::ComposioNotion, None, LifeCall { slug: SEARCH, args }).await?;
    Ok(picker_pages(&ran.data))
}

/// The picker's pages with a pasted token.
pub async fn search_token(api: &NotionApi, token: &str, q: &str) -> Result<Vec<PickerPage>, NotionFail> {
    let body = json!({"query": query_of(q), "page_size": MAX_PICKER, "filter": {"property": "object", "value": "page"}});
    Ok(picker_pages(&api.send(token, Method::POST, "/v1/search", &[], Some(&body), &[]).await?))
}

// ---- The token client ----

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NotionFail {
    /// Not one of [`PATHS`], not Notion's host, or not a picked page: no request was made (or a
    /// redirect wasn't followed).
    Refused,
    /// Notion doesn't take the token.
    Token,
    /// The token can't open this page (it was deleted, or isn't shared with the integration).
    NoPage,
    /// Notion asked kwant to slow down.
    Waiting,
    Unreachable,
}

impl NotionFail {
    pub fn status(&self) -> &'static str {
        match self {
            Self::Token => "reconnect",
            Self::Waiting => "waiting",
            Self::Refused | Self::NoPage | Self::Unreachable => "error",
        }
    }

    pub fn message(&self) -> &'static str {
        match self {
            Self::Refused => "Life doesn't read that.",
            Self::Token => "Notion didn't accept the token. Paste a new one.",
            Self::NoPage => "Notion didn't let me open that page.",
            Self::Waiting => "Notion asked me to wait; I'll try again later.",
            Self::Unreachable => "Notion couldn't be reached; I'll try again later.",
        }
    }
}

/// The Notion API with a pasted token: [`PATHS`] on [`NOTION_HOST`], nothing else.
#[derive(Debug, Clone)]
pub struct NotionApi {
    base: String,
}

impl Default for NotionApi {
    fn default() -> Self {
        NotionApi { base: NOTION_HOST.into() }
    }
}

impl NotionApi {
    /// The client for `base`: [`NOTION_HOST`], or a fake on this computer (`http://127.0.0.1:…`)
    /// in tests. Any other host is refused.
    pub fn at(base: &str) -> Result<Self, NotionFail> {
        let url = url::Url::parse(base).map_err(|_| NotionFail::Refused)?;
        let origin = url.origin().ascii_serialization();
        let fake = url.scheme() == "http" && url.host_str() == Some("127.0.0.1");
        if origin != NOTION_HOST && !fake {
            return Err(NotionFail::Refused);
        }
        Ok(NotionApi { base: origin })
    }

    /// Whether `path` is one of [`PATHS`] for `method`, with a picked page where it has an id.
    fn allowed(method: &Method, path: &str, picked: &[String]) -> bool {
        PATHS.iter().filter(|(m, _)| *m == method.as_str()).any(|(_, listed)| {
            let (want, got): (Vec<&str>, Vec<&str>) = (listed.split('/').collect(), path.split('/').collect());
            want.len() == got.len() && want.iter().zip(&got).all(|(w, g)| if *w == "{id}" { picked.iter().any(|p| p == g) } else { w == g })
        })
    }

    /// One request, after the path, page and host checks. Redirects aren't followed.
    pub async fn send(&self, token: &str, method: Method, path: &str, query: &[(&str, &str)], body: Option<&Value>, picked: &[String]) -> Result<Value, NotionFail> {
        if !Self::allowed(&method, path, picked) {
            tracing::warn!("life notion refused a {method} path");
            return Err(NotionFail::Refused);
        }
        let mut url = url::Url::parse(&format!("{}{path}", self.base)).map_err(|_| NotionFail::Refused)?;
        if url.origin().ascii_serialization() != self.base {
            return Err(NotionFail::Refused);
        }
        if !query.is_empty() {
            url.query_pairs_mut().extend_pairs(query);
        }
        let client = reqwest::Client::builder()
            .user_agent(super::fetch::USER_AGENT)
            .timeout(Duration::from_secs(TIMEOUT_SECS))
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|_| NotionFail::Unreachable)?;
        let mut req = client.request(method, url).bearer_auth(token).header("Notion-Version", NOTION_VERSION);
        if let Some(b) = body {
            req = req.json(b);
        }
        let mut resp = req.send().await.map_err(|_| NotionFail::Unreachable)?;
        match resp.status().as_u16() {
            200..=299 => {}
            300..=399 => return Err(NotionFail::Refused),
            401 => return Err(NotionFail::Token),
            400 | 403 | 404 => return Err(NotionFail::NoPage),
            429 => return Err(NotionFail::Waiting),
            _ => return Err(NotionFail::Unreachable),
        }
        let mut bytes = Vec::new();
        while let Some(chunk) = resp.chunk().await.map_err(|_| NotionFail::Unreachable)? {
            bytes.extend_from_slice(&chunk);
            if bytes.len() > MAX_BODY_BYTES {
                return Err(NotionFail::Unreachable);
            }
        }
        serde_json::from_slice(&bytes).map_err(|_| NotionFail::Unreachable)
    }

    /// Whether Notion takes this token.
    pub async fn check(&self, token: &str) -> Result<(), NotionFail> {
        self.send(token, Method::GET, "/v1/users/me", &[], None, &[]).await.map(|_| ())
    }

    /// A picked page's title, dates and own blocks as text. A page in the trash is empty.
    pub async fn page_text(&self, token: &str, page: &str, picked: &[String]) -> Result<String, NotionFail> {
        let id = allowed_page(page, picked).ok_or(NotionFail::Refused)?;
        let head = self.send(token, Method::GET, &format!("/v1/pages/{id}"), &[], None, picked).await?;
        if in_trash(&head) {
            return Ok(String::new());
        }
        let mut text = head_text(&head);
        let mut cursor: Option<String> = None;
        for _ in 0..MAX_CHILDREN_CALLS {
            let mut query = vec![("page_size", "100")];
            if let Some(c) = &cursor {
                query.push(("start_cursor", c));
            }
            let part = self.send(token, Method::GET, &format!("/v1/blocks/{id}/children"), &query, None, picked).await?;
            text.push_str(&blocks_text(&part));
            cursor = part["next_cursor"].as_str().filter(|_| part["has_more"] == true).map(str::to_string);
            if cursor.is_none() || text.chars().count() >= MAX_SOURCE_CHARS {
                break;
            }
        }
        Ok(text)
    }
}

/// A page object's title and its date properties, a line each.
fn head_text(page: &Value) -> String {
    let mut out = title_of(page);
    out.push('\n');
    for (name, p) in page["properties"].as_object().into_iter().flatten() {
        if let Some(start) = p["date"]["start"].as_str() {
            let end = p["date"]["end"].as_str().map(|e| format!(" to {e}")).unwrap_or_default();
            out.push_str(&format!("{name}: {start}{end}\n"));
        }
    }
    out
}

/// The text of a block list, a line per block.
fn blocks_text(data: &Value) -> String {
    let mut blocks = google::array_in(data, &["results", "blocks"]);
    if blocks.is_empty() {
        blocks = google::array_in(&data["block_child_data"], &["results"]);
    }
    let mut out = String::new();
    for b in blocks {
        let line = b["type"].as_str().map(|t| plain(&b[t]["rich_text"])).unwrap_or_default();
        if !line.trim().is_empty() {
            out.push_str(&line);
            out.push('\n');
        }
    }
    out
}

// ---- Composio page reads ----

/// Reads `page` with one of the two page slugs, only when it is one of `picked`.
pub async fn read_page(life: &Life<'_>, session: Option<&str>, slug: &'static str, page: &str, picked: &[String]) -> Result<Ran, LifeComposioError> {
    let Some(id) = allowed_page(page, picked) else {
        tracing::warn!("life notion refused a page that isn't picked");
        return Err(LifeComposioError::Refused);
    };
    let args = match slug {
        PAGE_MARKDOWN => json!({"page_id": id}),
        BLOCKS => json!({"block_id": id, "page_size": 100}),
        _ => return Err(LifeComposioError::Refused),
    };
    lc::run(life, Kind::ComposioNotion, session, LifeCall { slug, args }).await
}

// ---- Sync ----

/// Why one page has no text.
enum PageFail {
    /// Only this page: the others are still read.
    Page,
    /// The first read's calls are used up: the rest waits for the daily sync.
    Later,
    /// Every page: the sync ends.
    Stop(Stop),
}

fn google_stop(e: GoogleFail) -> Stop {
    match e {
        GoogleFail::Gone => Stop::Gone,
        other => Stop::Status(other.status(), other.message()),
    }
}

/// How the pages of one source are read.
enum Reads {
    Composio { ctx: google::Ctx, session: Option<String> },
    Token(zeroize::Zeroizing<String>),
}

impl Reads {
    async fn page(&mut self, state: &AppState, row: &LifeSourceRow, sync: &SyncCtx, page: &str, picked: &[String]) -> Result<String, PageFail> {
        let (ctx, session) = match self {
            Reads::Token(token) => {
                return state.notion_api.page_text(token, page, picked).await.map_err(|e| match e {
                    NotionFail::NoPage | NotionFail::Refused => PageFail::Page,
                    e => PageFail::Stop(Stop::Status(e.status(), e.message().into())),
                })
            }
            Reads::Composio { ctx, session } => (ctx, session),
        };
        let life = Life {
            api: state.composio_api.as_ref(),
            db: &state.db,
            key: ctx.key.secret().unwrap_or_default(),
            user: &ctx.user,
            space: &row.space_id,
            reads_cap: ctx.cap,
            now: crate::clock::now(),
        };
        for slug in [PAGE_MARKDOWN, BLOCKS] {
            if !sync.claim_call() {
                return Err(PageFail::Later);
            }
            let ran = match read_page(&life, session.as_deref(), slug, page, picked).await {
                Ok(r) => r,
                // This slug didn't work for this page: the next one, then the next page
                Err(LifeComposioError::Error(_) | LifeComposioError::Refused) => continue,
                Err(e) => return Err(PageFail::Stop(Stop::Status(e.status(), e.message()))),
            };
            if session.as_deref() != Some(ran.session_id.as_str()) {
                google::keep_session(state, row, &mut google::config_of(row), &ran.session_id).await.map_err(|e| PageFail::Stop(google_stop(e)))?;
                *session = Some(ran.session_id.clone());
            }
            if slug == BLOCKS {
                return Ok(blocks_text(&ran.data));
            }
            if let Some(md) = google::str_in(&ran.data, &["markdown", "page_markdown", "content"]) {
                return Ok(md.to_string());
            }
        }
        Err(PageFail::Page)
    }
}

/// One daily Notion sync: each picked page's text through the no-tools reader.
pub(super) async fn sync_notion(state: &AppState, space: &SpaceId, row: &LifeSourceRow, ctx: &SyncCtx) -> Result<Pass, Stop> {
    let mut reads = if row.kind == Kind::NotionToken.as_str() {
        let token = secret_of(state, &row.id).await.map_err(|e| e.message())?;
        Reads::Token(token.ok_or_else(|| Stop::Status("reconnect", "The Notion token is gone from the password vault. Paste it again.".into()))?)
    } else {
        let session = google::config_of(row).get("session_id").and_then(Value::as_str).map(str::to_string);
        Reads::Composio { ctx: google::ctx(state, row).await.map_err(google_stop)?, session }
    };
    let reader = ctx.reader(state);
    let tz = person_tz(state).await;
    let (mut signals, mut pages, mut closed, mut waiting) = (0, 0, 0, None);
    for page in picked(row) {
        // The person may unpick a page, or remove the source, while it syncs
        let now_picked = match state.db.life_source(space.as_str(), &row.id).await.map_err(|e| super::saved(e, NOT_SAVED))? {
            Some(r) => picked(&r),
            None => return Err(Stop::Gone),
        };
        if !now_picked.contains(&page) {
            continue;
        }
        let text = match reads.page(state, row, ctx, &page, &now_picked).await {
            Ok(t) => t,
            Err(PageFail::Page) => {
                closed += 1;
                continue;
            }
            Err(PageFail::Later) => {
                waiting = Some(ReadError::Deferred);
                break;
            }
            Err(PageFail::Stop(s)) => return Err(s),
        };
        pages += 1;
        let text: String = text.trim().chars().take(MAX_SOURCE_CHARS).collect();
        if text.is_empty() {
            continue;
        }
        let seen = format!("notion:{page}:{}", digest(&text));
        if state.db.life_mail_seen(&row.id, &seen).await.map_err(|e| super::saved(e, NOT_SAVED))? {
            continue;
        }
        let req = ReadRequest { space_id: space.as_str().to_string(), started: ctx.started, ask: Ask::Signals, text, facts: BTreeMap::new(), asked: Default::default() };
        let found = match reader.read(&req).await {
            Ok(ReadOutput::Signals(p)) => p,
            Ok(ReadOutput::Items(_)) => Vec::new(),
            Err(e) => {
                // One page that can't be read doesn't hold up the others; a limit does
                let this_page = matches!(e, ReadError::TooLong | ReadError::Failed(_));
                waiting = Some(e);
                if this_page {
                    continue;
                }
                break;
            }
        };
        let now = crate::clock::now();
        for (i, p) in found.into_iter().enumerate() {
            let Some(moment) = hint_of(&p.fields, p.kind, &tz, now, p.kind == SignalKind::Cancel) else { continue };
            let signal = NewSignal {
                source_id: row.id.clone(),
                source_ref: format!("{seen}#{i}"),
                kind: p.kind,
                strong_key: mail::first(&p.fields, &["booking_ref"]).map(|f| f.value.clone()),
                fields: p.fields,
                source_label: SIGNAL_LABEL.into(),
                parsed_by: "model".into(),
                observed_at: now,
                moment,
            };
            state.db.life_ingest_signal_from_source(space, signal).await.map_err(|e| super::saved(e, NOT_SAVED))?;
            signals += 1;
        }
        state.db.life_mail_mark_seen(space.as_str(), &row.id, &seen, now).await.map_err(|e| super::saved(e, NOT_SAVED))?;
    }
    if closed > 0 && waiting.is_none() {
        let line = if closed == 1 { "I couldn't open one of your Notion pages.".to_string() } else { format!("I couldn't open {closed} of your Notion pages.") };
        return Err(Stop::Status("error", line));
    }
    Ok((signals, pages, waiting))
}

fn digest(text: &str) -> String {
    use sha2::Digest;
    sha2::Sha256::digest(text.as_bytes()).iter().take(8).map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "1f0a2b3c-4d5e-4f60-8a7b-9c0d1e2f3a4b";

    #[test]
    fn a_page_id_is_a_uuid_with_or_without_dashes() {
        assert_eq!(page_id(&ID.replace('-', "").to_uppercase()).as_deref(), Some(ID));
        assert_eq!(page_id(ID).as_deref(), Some(ID));
        for bad in ["", "p-9", "../users", "{1f0a2b3c-4d5e-4f60-8a7b-9c0d1e2f3a4b}", "ntn_1234567890123456789012345678"] {
            assert_eq!(page_id(bad), None, "{bad}");
        }
    }

    #[test]
    fn picked_pages_are_checked() {
        assert_eq!(check_pages(&[ID.into(), ID.replace('-', "")]), Ok(vec![ID.to_string()]));
        assert!(check_pages(&["not a page".into()]).is_err());
        let many: Vec<String> = (0..11).map(|i| format!("1f0a2b3c-4d5e-4f60-8a7b-9c0d1e2f3a{i:02}")).collect();
        assert!(check_pages(&many).is_err());
        assert_eq!(check_pages(&many[..10]).map(|p| p.len()), Ok(10));
    }
}
