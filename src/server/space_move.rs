//! Moving a space to your own kwant server (away P1a, server side). Each space lives in one
//! place: the Mac makes an archive, the server brings it in under fresh ids, and once both sides
//! count the same, the Mac pauses its copy.
//!
//! - `GET /api/spaces/:id/move/archive` (this computer only): the space as a `kwant.move/2` zip,
//!   streamed. `move.json` comes first: format, kwant version, the source space, `exported_at`,
//!   `counts` and `left_behind`; then `rows/<table>.jsonl` and `files/…`. Keys never go in.
//! - `POST /api/spaces/move/import[?name=]` (the signed-in person): the zip as the raw body. One
//!   transaction, fresh ids, files copied; answers `{space_id, name, counts}` read back from this
//!   kwant's own database and disk. Refusals: `name_clash` (409), `too_old` (409, with
//!   `server_version`), `bad_archive` (422), `too_big` (413, with `limit_bytes`). A refused
//!   import leaves nothing behind.
//! - `POST /api/spaces/:id/move/finish {server_url, server_space_id, counts}` (this computer
//!   only): with the server's counts equal to the archive's, the space is paused here (routines,
//!   turns, Telegram; a chat message gets a refusal naming the server). Otherwise nothing is paused
//!   and the answer is `count_mismatch` with both sides.
//! - `POST /api/spaces/:id/move/back` (this computer only): lifts the pause.
//! - `DELETE /api/spaces/:id/move` (the signed-in person, on the server): deletes a half copy,
//!   only a space a move import made and only while nothing has happened in it since.
#![allow(clippy::result_large_err)]

use super::{move_seal, AppState};
use crate::db::space_move::{
    plan_ids, Counts, FolderLeft, IdPlan, KeyName, LeftBehind, MoveInError, MovedTo, NewMovedSpace, RowMap, SealedKeys, MOVED_TABLES,
    MOVE_FORMAT, MOVE_FORMAT_OLDEST, MOVE_FORMAT_PREFIX, MOVE_FORMAT_VERSION,
};
use crate::db::spaces::{space_data_dir, SpaceId};
use crate::db::DbError;
use axum::{
    body::{Body, Bytes},
    extract::{ConnectInfo, Path, Query, State},
    http::{header, HeaderMap, HeaderValue, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use futures::StreamExt;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::net::SocketAddr;
use std::path::{Path as FsPath, PathBuf};
use tokio::io::AsyncWriteExt;

/// The largest archive an import takes (the upload itself).
pub const MAX_ARCHIVE_BYTES: u64 = 1024 * 1024 * 1024;
/// The most a space's files may add up to, unpacked.
pub const MAX_FILE_TOTAL_BYTES: u64 = 2 * 1024 * 1024 * 1024;
/// The most files a move carries.
pub const MAX_FILES: usize = 50_000;
/// The most the rows may take as JSON lines (they are held in memory on both ends).
pub const MAX_ROWS_BYTES: u64 = 512 * 1024 * 1024;
/// `move.json` is small; anything bigger isn't one.
const MAX_HEADER_BYTES: u64 = 4 * 1024 * 1024;
/// Text files up to this size are scrubbed of key-shaped words on the way out.
const SCRUB_FILE_BYTES: u64 = 1024 * 1024;
/// Folders that are rebuilt, not moved.
const SKIPPED_DIRS: [&str; 1] = ["node_modules"];

const NOT_LOCAL: &str = "Only the kwant app on this computer can do this.";

fn error(status: StatusCode, code: &str, message: impl Into<String>) -> Response {
    (status, Json(json!({ "error": message.into(), "code": code }))).into_response()
}

fn internal(e: impl std::fmt::Display) -> Response {
    tracing::warn!(error = %e, "space move failed");
    error(StatusCode::INTERNAL_SERVER_ERROR, "internal", "Something went wrong on this computer; nothing was changed.")
}

fn bad_archive(why: impl std::fmt::Display) -> Response {
    error(StatusCode::UNPROCESSABLE_ENTITY, "bad_archive", format!("This isn't a space archive kwant can bring in: {why}."))
}

fn too_big(limit: u64, what: &str) -> Response {
    (
        StatusCode::PAYLOAD_TOO_LARGE,
        Json(json!({
            "error": format!("{what} can be at most {}.", human_bytes(limit)),
            "code": "too_big",
            "limit_bytes": limit,
        })),
    )
        .into_response()
}

fn human_bytes(n: u64) -> String {
    const GB: u64 = 1024 * 1024 * 1024;
    const MB: u64 = 1024 * 1024;
    if n >= GB && n.is_multiple_of(GB) {
        format!("{} GB", n / GB)
    } else {
        format!("{} MB", n / MB)
    }
}

fn is_local(headers: &HeaderMap, peer: &Option<ConnectInfo<SocketAddr>>) -> bool {
    super::auth::is_local(headers, peer.as_ref().map(|c| c.0.ip()))
}

/// The refusal anything new in a moved space gets: it runs on `to` now. While a move job holds
/// the space (away P1b) it is `space_moving` instead: it takes messages again when the job ends.
pub fn moved_refusal(to: &MovedTo) -> Response {
    if to.is_moving() {
        let server = super::space_move_relay::server_name(&to.server_url);
        return (
            StatusCode::CONFLICT,
            Json(json!({
                "error": format!("This space is moving to {server}. It can take messages again when the move is done, or here if it stops."),
                "code": "space_moving",
                "moving_to": to.server_url,
            })),
        )
            .into_response();
    }
    (
        StatusCode::CONFLICT,
        Json(json!({
            "error": format!("This space runs on {} now, so nothing new starts here. Open it there, or move it back to this computer.", to.server_url),
            "code": "space_moved",
            "moved_to": to,
        })),
    )
        .into_response()
}

/// The refusal for a moved space, if `space` is one.
pub async fn refuse_if_moved(state: &AppState, space: &SpaceId) -> Option<Response> {
    state.db.space_moved_to(space).await.ok().flatten().map(|to| moved_refusal(&to))
}

// --- The space's files ----------------------------------------------------------------------

/// One file a move carries.
#[derive(Debug, Clone)]
pub struct FileEntry {
    /// The path inside the zip: `files/bot-workspaces/<bot id>/…`, `files/docs/…`, `files/workspace/…`.
    pub name: String,
    pub path: PathBuf,
    pub size: u64,
    /// The file with keys scrubbed, when that changed it (small text files only).
    pub replacement: Option<Vec<u8>>,
}

#[derive(Debug, Default)]
pub struct FileWalk {
    pub entries: Vec<FileEntry>,
    pub bytes: u64,
    /// Skipped because the name says it holds a secret, or a folder that is rebuilt.
    pub skipped: Vec<String>,
}

/// A file whose name says it holds a key, a password or a sign-in.
fn secret_file(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    n == ".env"
        || n.starts_with(".env.")
        || [".pem", ".key", ".p12", ".pfx", ".keystore", ".jks"].iter().any(|e| n.ends_with(e))
        || ["id_rsa", "id_dsa", "id_ecdsa", "id_ed25519"].iter().any(|p| n.starts_with(p))
        || matches!(n.as_str(), ".netrc" | ".git-credentials" | ".npmrc" | ".pypirc" | ".dockercfg" | "credentials" | "credentials.json")
}

fn secret_dir(name: &str) -> bool {
    matches!(name.to_ascii_lowercase().as_str(), ".ssh" | ".gnupg" | ".aws" | ".docker")
}

/// The folders of a space a move carries, as (zip prefix, folder): each bot's work folder, the
/// space's documents and its shared team folder.
fn file_roots(data_dir: &FsPath, space: &SpaceId, bots: &[String]) -> Vec<(String, PathBuf)> {
    let base = space_data_dir(data_dir, space);
    let mut roots: Vec<(String, PathBuf)> =
        bots.iter().map(|id| (format!("files/bot-workspaces/{id}"), crate::tools::bot_workspace_path(&base, id))).collect();
    roots.push(("files/docs".into(), base.join("docs")));
    roots.push(("files/workspace".into(), base.join("workspace")));
    roots
}

/// Every file under the roots, links never followed. With `scrub`, small text files are read and
/// cleaned of keys, so the sizes are what the archive will hold. Over [`MAX_FILES`] or
/// [`MAX_FILE_TOTAL_BYTES`] is `Err` with the limit's words.
pub fn walk_files(roots: &[(String, PathBuf)], scrub: bool) -> Result<FileWalk, (u64, &'static str)> {
    let mut walk = FileWalk::default();
    for (prefix, root) in roots {
        let Ok(meta) = std::fs::symlink_metadata(root) else { continue };
        if !meta.is_dir() {
            continue;
        }
        let mut stack = vec![(root.clone(), prefix.clone(), String::new())];
        while let Some((dir, prefix, rel)) = stack.pop() {
            let Ok(read) = std::fs::read_dir(&dir) else { continue };
            let mut items: Vec<_> = read.flatten().collect();
            items.sort_by_key(|e| e.file_name());
            for item in items {
                let Some(name) = item.file_name().to_str().map(str::to_string) else { continue };
                let Ok(meta) = std::fs::symlink_metadata(item.path()) else { continue };
                let rel_name = if rel.is_empty() { name.clone() } else { format!("{rel}/{name}") };
                let shown = format!("{}/{rel_name}", prefix.trim_start_matches("files/"));
                if meta.file_type().is_symlink() {
                    continue;
                }
                if meta.is_dir() {
                    if secret_dir(&name) || SKIPPED_DIRS.contains(&name.as_str()) {
                        walk.skipped.push(format!("{shown}/"));
                    } else {
                        stack.push((item.path(), prefix.clone(), rel_name));
                    }
                    continue;
                }
                if !meta.is_file() {
                    continue;
                }
                if secret_file(&name) {
                    walk.skipped.push(shown);
                    continue;
                }
                let mut size = meta.len();
                let mut replacement = None;
                if scrub && size <= SCRUB_FILE_BYTES {
                    if let Ok(text) = std::fs::read_to_string(item.path()) {
                        let (clean, n) = crate::import::scrub::scrub_text(&text);
                        if n > 0 {
                            size = clean.len() as u64;
                            replacement = Some(clean.into_bytes());
                        }
                    }
                }
                walk.bytes += size;
                walk.entries.push(FileEntry { name: format!("{prefix}/{rel_name}"), path: item.path(), size, replacement });
                if walk.entries.len() > MAX_FILES {
                    return Err((MAX_FILES as u64, "files"));
                }
                if walk.bytes > MAX_FILE_TOTAL_BYTES {
                    return Err((MAX_FILE_TOTAL_BYTES, "bytes"));
                }
            }
        }
    }
    walk.entries.sort_by(|a, b| a.name.cmp(&b.name));
    walk.skipped.sort();
    Ok(walk)
}

// --- The archive ----------------------------------------------------------------------------

/// The space an archive came from.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Source {
    pub space_id: String,
    pub name: String,
    pub icon: String,
    pub color: Option<String>,
    pub approvals: String,
    /// Whether the person chose `approvals` themselves (`approval_modes.chosen`). Absent in
    /// archives from before it, which read as false: nothing is guessed.
    #[serde(default)]
    pub approvals_chosen: bool,
}

/// `move.json`, the archive's first entry.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Header {
    pub format: String,
    pub kwant_version: String,
    pub source: Source,
    pub exported_at: String,
    pub counts: Counts,
    pub left_behind: LeftBehind,
}

fn counts_of(rows: &BTreeMap<String, Vec<RowMap>>, walk: &FileWalk) -> Counts {
    let n = |t: &str| rows.get(t).map_or(0, |r| r.len() as i64);
    Counts {
        bots: n("kwants"),
        threads: n("threads"),
        messages: n("messages"),
        memories: n("kwant_memories"),
        routines: n("routines"),
        skills: n("skills"),
        teams: n("teams"),
        channels: n("channels"),
        files: walk.entries.len() as i64,
        file_bytes: walk.bytes as i64,
        life_moments: n("life_moments"),
    }
}

/// Teams whose folder is somewhere a move doesn't carry: their own path, or a repo clone.
fn folders_left(rows: &BTreeMap<String, Vec<RowMap>>) -> Vec<FolderLeft> {
    let mut out = Vec::new();
    for t in rows.get("teams").map(Vec::as_slice).unwrap_or_default() {
        let name = t.get("name").and_then(Value::as_str).unwrap_or_default().to_string();
        let path = t.get("workspace_path").and_then(Value::as_str).map(str::trim).filter(|p| !p.is_empty());
        let repo = t.get("repo_url").and_then(Value::as_str).map(str::trim).filter(|p| !p.is_empty());
        if let Some(p) = path {
            out.push(FolderLeft { team: name, path: p.to_string(), why: "a folder on this computer; the team uses its space's shared folder there".into() });
        } else if let Some(r) = repo {
            out.push(FolderLeft { team: name, path: format!("workspaces/{}", t.get("name").and_then(Value::as_str).unwrap_or_default()), why: format!("a clone of {}; it is cloned again there", super::dev::git::shown_link(r)) });
        }
    }
    out
}

/// Each moved table as JSON lines.
fn rows_jsonl(rows: &BTreeMap<String, Vec<RowMap>>) -> Result<Vec<(String, Vec<u8>)>, u64> {
    let mut out = Vec::new();
    let mut total = 0u64;
    for table in MOVED_TABLES {
        let mut buf = Vec::new();
        for r in rows.get(table).map(Vec::as_slice).unwrap_or_default() {
            serde_json::to_writer(&mut buf, r).map_err(|_| 0u64)?;
            buf.push(b'\n');
        }
        total += buf.len() as u64;
        if total > MAX_ROWS_BYTES {
            return Err(MAX_ROWS_BYTES);
        }
        out.push((format!("rows/{table}.jsonl"), buf));
    }
    Ok(out)
}

/// Sends what a zip writer writes to the response (or a request body) in 64 KB chunks.
pub(super) struct ChanWriter {
    tx: tokio::sync::mpsc::Sender<Result<Bytes, std::io::Error>>,
    buf: Vec<u8>,
}

const CHUNK: usize = 64 * 1024;

impl ChanWriter {
    pub(super) fn new(tx: tokio::sync::mpsc::Sender<Result<Bytes, std::io::Error>>) -> Self {
        Self { tx, buf: Vec::with_capacity(CHUNK) }
    }

    fn send(&mut self) -> std::io::Result<()> {
        if self.buf.is_empty() {
            return Ok(());
        }
        let chunk = Bytes::from(std::mem::replace(&mut self.buf, Vec::with_capacity(CHUNK)));
        self.tx.blocking_send(Ok(chunk)).map_err(|_| std::io::Error::new(std::io::ErrorKind::BrokenPipe, "the download stopped"))
    }
}

impl Write for ChanWriter {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        self.buf.extend_from_slice(b);
        if self.buf.len() >= CHUNK {
            self.send()?;
        }
        Ok(b.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.send()
    }
}

/// How far an archive being written got (away P1b's move job shows it): the rows are handed to
/// the zip writer, and how many uncompressed file bytes followed.
#[derive(Debug, Default)]
pub struct Progress {
    pub rows_sent: std::sync::atomic::AtomicBool,
    pub files_done_bytes: std::sync::atomic::AtomicU64,
}

/// Counts what passes through into [`Progress::files_done_bytes`].
struct Counted<'a, W: Write> {
    inner: &'a mut W,
    progress: Option<&'a Progress>,
}

impl<W: Write> Write for Counted<'_, W> {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        let n = self.inner.write(b)?;
        if let Some(p) = self.progress {
            p.files_done_bytes.fetch_add(n as u64, std::sync::atomic::Ordering::Relaxed);
        }
        Ok(n)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.inner.flush()
    }
}

/// Writes the archive: `move.json`, the rows, the sealed keys when the move carries them
/// (away P1c), then the files. Without `sealed` it is byte for byte the plain move's.
pub(super) fn write_archive<W: Write>(
    w: W,
    header: &[u8],
    rows: Vec<(String, Vec<u8>)>,
    sealed: Option<&[u8]>,
    files: Vec<FileEntry>,
    progress: Option<&Progress>,
) -> zip::result::ZipResult<W> {
    let mut z = zip::ZipWriter::new_stream(w);
    let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    z.start_file("move.json", opts)?;
    z.write_all(header)?;
    for (name, bytes) in rows {
        z.start_file(name, opts)?;
        z.write_all(&bytes)?;
    }
    if let Some(sealed) = sealed {
        z.start_file(move_seal::SEALED_ENTRY, opts)?;
        z.write_all(sealed)?;
    }
    if let Some(p) = progress {
        p.rows_sent.store(true, std::sync::atomic::Ordering::Relaxed);
    }
    for f in files {
        z.start_file(f.name, opts)?;
        let mut out = Counted { inner: &mut z, progress };
        match f.replacement {
            Some(b) => out.write_all(&b)?,
            None => {
                // Exactly the size counted: a file that grew since is cut there, one that shrank
                // counts short on the other end, and the move stops at finish
                let file = std::fs::File::open(&f.path)?;
                std::io::copy(&mut file.take(f.size), &mut out)?;
            }
        }
    }
    Ok(z.finish()?.into_inner())
}

/// `GET /api/spaces/:id/move/archive`: the space as a `kwant.move/2` zip (this computer only).
pub async fn archive(
    State(state): State<AppState>,
    Path(id): Path<String>,
    peer: Option<ConnectInfo<SocketAddr>>,
    headers: HeaderMap,
) -> Response {
    if !is_local(&headers, &peer) {
        return error(StatusCode::FORBIDDEN, "local_only", NOT_LOCAL);
    }
    let space = SpaceId::new(id.trim());
    let current = match state.db.get_space(&space).await {
        Ok(Some(s)) => s,
        Ok(None) => return error(StatusCode::NOT_FOUND, "not_found", "no such space"),
        Err(e) => return internal(e),
    };
    if current.archived_at.is_some() {
        return error(StatusCode::CONFLICT, "archived", "this space is archived; restore it first");
    }
    if let Some(r) = refuse_if_moved(&state, &space).await {
        return r;
    }
    let built = match build(&state, &space, current.name, current.icon, current.color).await {
        Ok(b) => b,
        Err(r) => return r,
    };
    if let Err(e) = state.db.record_move_out(&space, &built.header.counts, &built.header.exported_at).await {
        return internal(e);
    }
    let header = match serde_json::to_vec_pretty(&built.header) {
        Ok(h) => h,
        Err(e) => return internal(e),
    };
    let (tx, rx) = tokio::sync::mpsc::channel::<Result<Bytes, std::io::Error>>(4);
    let (rows, files) = (built.rows, built.files);
    tokio::task::spawn_blocking(move || {
        let err_tx = tx.clone();
        let res = write_archive(ChanWriter::new(tx), &header, rows, None, files, None).and_then(|mut w| Ok(w.flush()?));
        if let Err(e) = res {
            let _ = err_tx.blocking_send(Err(std::io::Error::other(e.to_string())));
        }
    });
    let stem = super::import_routes::file_stem(&built.header.source.name, space.as_str());
    let disposition = format!("attachment; filename=\"{stem}.kwant-move.zip\"");
    let mut resp = Body::from_stream(tokio_stream::wrappers::ReceiverStream::new(rx)).into_response();
    let h = resp.headers_mut();
    h.insert(header::CONTENT_TYPE, HeaderValue::from_static("application/zip"));
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    if let Ok(v) = HeaderValue::from_str(&disposition) {
        h.insert(header::CONTENT_DISPOSITION, v);
    }
    resp
}

pub(super) struct Built {
    pub header: Header,
    pub rows: Vec<(String, Vec<u8>)>,
    pub files: Vec<FileEntry>,
}

/// The archive's header, rows and files, ready to write. Writes nothing itself.
pub(super) async fn build(state: &AppState, space: &SpaceId, name: String, icon: String, color: Option<String>) -> Result<Built, Response> {
    let (header, rows, walk) = gather(state, space, name, icon, color, true).await?;
    let jsonl = match tokio::task::spawn_blocking(move || rows_jsonl(&rows)).await {
        Ok(Ok(j)) => j,
        Ok(Err(limit)) => return Err(too_big(limit, "A space's chats and settings")),
        Err(e) => return Err(internal(e)),
    };
    Ok(Built { header, rows: jsonl, files: walk.entries })
}

/// `move.json` as an archive made now would carry it, for the move preview (away P1b). Files are
/// walked without the scrub, so `file_bytes` can be a little over the real archive's.
pub(super) async fn preview_header(state: &AppState, space: &SpaceId, name: String, icon: String, color: Option<String>) -> Result<Header, Response> {
    Ok(gather(state, space, name, icon, color, false).await?.0)
}

/// The header, the rows and the file walk of the space; `scrub` as in [`walk_files`].
async fn gather(
    state: &AppState,
    space: &SpaceId,
    name: String,
    icon: String,
    color: Option<String>,
    scrub: bool,
) -> Result<(Header, BTreeMap<String, Vec<RowMap>>, FileWalk), Response> {
    let (rows, _removed) = state.db.move_rows(space).await.map_err(internal)?;
    let bots: Vec<String> =
        rows.get("kwants").map(Vec::as_slice).unwrap_or_default().iter().filter_map(|r| r.get("id").and_then(Value::as_str).map(str::to_string)).collect();
    let roots = file_roots(&state.config.data_dir, space, &bots);
    let walk = match tokio::task::spawn_blocking(move || walk_files(&roots, scrub)).await {
        Ok(Ok(w)) => w,
        Ok(Err((limit, "files"))) => {
            return Err((
                StatusCode::PAYLOAD_TOO_LARGE,
                Json(json!({ "error": format!("A space can move with at most {limit} files."), "code": "too_big", "limit_files": limit })),
            )
                .into_response())
        }
        Ok(Err((limit, _))) => return Err(too_big(limit, "A space's files")),
        Err(e) => return Err(internal(e)),
    };
    let mut left = state.db.move_left_behind(space).await.map_err(internal)?;
    left.folders = folders_left(&rows);
    left.files = walk.skipped.clone();
    let header = Header {
        format: MOVE_FORMAT.into(),
        kwant_version: env!("CARGO_PKG_VERSION").into(),
        source: Source {
            space_id: space.as_str().into(),
            name,
            icon,
            color,
            approvals: state.db.space_approvals(space).await.map_err(internal)?,
            approvals_chosen: state.db.space_approvals_chosen(space).await.map_err(internal)?,
        },
        exported_at: chrono::Utc::now().to_rfc3339(),
        counts: counts_of(&rows, &walk),
        left_behind: left,
    };
    Ok((header, rows, walk))
}

// --- Bringing a space in --------------------------------------------------------------------

#[derive(Debug, Deserialize)]
pub struct ImportQuery {
    /// Bring it in under another name (the archive's clashes with a space here).
    pub name: Option<String>,
}

/// Saves the body to `path`, at most `limit` bytes.
async fn save_upload(headers: &HeaderMap, body: Body, path: &FsPath, limit: u64) -> Result<(), Response> {
    let declared = headers.get(header::CONTENT_LENGTH).and_then(|v| v.to_str().ok()).and_then(|v| v.parse::<u64>().ok());
    if declared.is_some_and(|n| n > limit) {
        return Err(too_big(limit, "A space archive"));
    }
    let mut file = tokio::fs::File::create(path).await.map_err(internal)?;
    let mut stream = body.into_data_stream();
    let mut total = 0u64;
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|_| error(StatusCode::BAD_REQUEST, "bad_archive", "The upload was interrupted."))?;
        total += chunk.len() as u64;
        if total > limit {
            return Err(too_big(limit, "A space archive"));
        }
        file.write_all(&chunk).await.map_err(internal)?;
    }
    file.flush().await.map_err(internal)?;
    Ok(())
}

/// Numeric `major.minor.patch`, anything after a `-` or `+` ignored.
pub(super) fn version_tuple(v: &str) -> Option<(u64, u64, u64)> {
    let core = v.trim().trim_start_matches('v').split(['-', '+']).next()?;
    let mut parts = core.split('.').map(|p| p.parse::<u64>().ok());
    Some((parts.next()??, parts.next().flatten().unwrap_or(0), parts.next().flatten().unwrap_or(0)))
}

enum ReadError {
    Bad(String),
    TooOld { format: String, from: String },
    TooBig(u64, &'static str),
}

/// The sealed keys part of an archive (away P1c): absent, a box, or something that isn't one.
type SealedPart = Option<Result<move_seal::Envelope, ()>>;

/// An archive as read: header, rows by table, sealed keys part, and the row tables this kwant
/// doesn't know (from a newer kwant), which stay unread and are named in the import report.
type ReadArchive = (Header, BTreeMap<String, Vec<RowMap>>, SealedPart, Vec<String>);

/// At most this many unknown tables are named in an import report.
const MAX_UNKNOWN_TABLES: usize = 64;

/// The row tables an archive carries that this kwant doesn't move: `rows/<name>.jsonl` entries
/// whose name is a plain table name (lowercase, digits, `_`; never echoed otherwise), sorted.
fn unknown_tables<'a>(names: impl Iterator<Item = &'a str>) -> Vec<String> {
    let mut out: Vec<String> = names
        .filter_map(|n| n.strip_prefix("rows/")?.strip_suffix(".jsonl"))
        .filter(|t| !t.is_empty() && t.len() <= 64 && t.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_'))
        .filter(|t| !MOVED_TABLES.contains(t))
        .map(str::to_string)
        .collect();
    out.sort();
    out.dedup();
    out.truncate(MAX_UNKNOWN_TABLES);
    out
}

/// What an archive holds, read from the saved upload: its header, rows and sealed keys part.
/// Files come later, once the new ids are known.
fn read_archive(path: &FsPath) -> Result<ReadArchive, ReadError> {
    let bad = |m: &str| ReadError::Bad(m.to_string());
    let file = std::fs::File::open(path).map_err(|_| bad("the upload couldn't be read back"))?;
    let mut zip = zip::ZipArchive::new(file).map_err(|_| bad("it isn't a zip"))?;
    if zip.len() > MAX_FILES + MOVED_TABLES.len() + 2 {
        return Err(ReadError::TooBig(MAX_FILES as u64, "files"));
    }
    let raw = {
        let entry = zip.by_name("move.json").map_err(|_| bad("it has no move.json"))?;
        let mut raw = Vec::new();
        entry.take(MAX_HEADER_BYTES + 1).read_to_end(&mut raw).map_err(|_| bad("its move.json can't be read"))?;
        if raw.len() as u64 > MAX_HEADER_BYTES {
            return Err(bad("its move.json is too big"));
        }
        raw
    };
    let loose: Value = serde_json::from_slice(&raw).map_err(|_| bad("its move.json isn't JSON"))?;
    let format = loose.get("format").and_then(Value::as_str).unwrap_or_default().to_string();
    let from = loose.get("kwant_version").and_then(Value::as_str).unwrap_or_default().to_string();
    match format.strip_prefix(MOVE_FORMAT_PREFIX).and_then(|n| n.parse::<u32>().ok()) {
        Some(n) if n > MOVE_FORMAT_VERSION => return Err(ReadError::TooOld { format, from }),
        // G1c: a v1 archive from an older kwant still comes in (it has no new kind or table)
        Some(n) if (MOVE_FORMAT_OLDEST..=MOVE_FORMAT_VERSION).contains(&n) => {}
        _ => return Err(ReadError::Bad(format!("its format isn't kwant.move/{MOVE_FORMAT_OLDEST}–{MOVE_FORMAT_VERSION}"))),
    }
    if let (Some(theirs), Some(ours)) = (version_tuple(&from), version_tuple(env!("CARGO_PKG_VERSION"))) {
        if theirs > ours {
            return Err(ReadError::TooOld { format, from });
        }
    }
    let header: Header = serde_json::from_value(loose).map_err(|e| ReadError::Bad(format!("its move.json is incomplete ({e})")))?;
    let mut rows = BTreeMap::new();
    let mut total = 0u64;
    for table in MOVED_TABLES {
        let mut list = Vec::new();
        if let Ok(entry) = zip.by_name(&format!("rows/{table}.jsonl")) {
            let left = MAX_ROWS_BYTES.saturating_sub(total);
            let mut buf = Vec::new();
            entry.take(left + 1).read_to_end(&mut buf).map_err(|_| ReadError::Bad(format!("rows/{table}.jsonl can't be read")))?;
            total += buf.len() as u64;
            if total > MAX_ROWS_BYTES {
                return Err(ReadError::TooBig(MAX_ROWS_BYTES, "rows"));
            }
            for line in buf.split(|b| *b == b'\n').filter(|l| !l.iter().all(u8::is_ascii_whitespace)) {
                match serde_json::from_slice::<Value>(line) {
                    Ok(Value::Object(m)) => list.push(m),
                    _ => return Err(ReadError::Bad(format!("a line of rows/{table}.jsonl isn't a row"))),
                }
            }
        }
        rows.insert(table.to_string(), list);
    }
    // A part that can't be read refuses the keys only, never the move
    let sealed = zip.by_name(move_seal::SEALED_ENTRY).ok().map(|entry| {
        let mut buf = Vec::new();
        entry.take(move_seal::MAX_SEALED_BYTES + 1).read_to_end(&mut buf).map_err(|_| ())?;
        if buf.len() as u64 > move_seal::MAX_SEALED_BYTES {
            return Err(());
        }
        serde_json::from_slice::<move_seal::Envelope>(&buf).map_err(|_| ())
    });
    let names: Vec<String> = zip.file_names().filter_map(|n| n.ok().map(|n| n.into_owned())).collect();
    let unknown = unknown_tables(names.iter().map(String::as_str));
    Ok((header, rows, sealed, unknown))
}

/// Where a zip's `files/…` entry goes in the new space's folder, under the new bot ids.
fn file_target(staging: &FsPath, name: &str, plan: &IdPlan) -> Result<Option<PathBuf>, String> {
    let Some(rest) = name.strip_prefix("files/") else { return Ok(None) };
    let safe = crate::import::archive::safe_path(rest).ok_or_else(|| format!("the path {name} leaves the archive"))?;
    let mut parts = safe.splitn(2, '/');
    let top = parts.next().unwrap_or_default();
    let tail = parts.next().unwrap_or_default();
    let (base, tail) = match top {
        "bot-workspaces" => {
            let mut p = tail.splitn(2, '/');
            let old = p.next().unwrap_or_default();
            let new = plan.kwants.get(old).ok_or_else(|| format!("{name} is the folder of a bot the archive doesn't carry"))?;
            (crate::tools::bot_workspace_path(staging, new), p.next().unwrap_or_default().to_string())
        }
        "docs" | "workspace" => (staging.join(top), tail.to_string()),
        _ => return Err(format!("{name} isn't a space folder kwant knows")),
    };
    if tail.is_empty() || tail.split('/').any(|p| p.is_empty() || p == "." || p == "..") {
        return Err(format!("the path {name} isn't a file"));
    }
    Ok(Some(base.join(tail)))
}

/// Writes the archive's files into `staging`, under the new bot ids.
fn extract_files(path: &FsPath, staging: &FsPath, plan: &IdPlan) -> Result<(), ReadError> {
    let file = std::fs::File::open(path).map_err(|_| ReadError::Bad("the upload couldn't be read back".into()))?;
    let mut zip = zip::ZipArchive::new(file).map_err(|_| ReadError::Bad("it isn't a zip".into()))?;
    let mut total = 0u64;
    let mut count = 0usize;
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i).map_err(|_| ReadError::Bad("an entry can't be read".into()))?;
        if entry.is_dir() {
            continue;
        }
        let name = entry.name().map_err(|_| ReadError::Bad("an entry has a name kwant can't read".into()))?.to_string();
        let Some(target) = file_target(staging, &name, plan).map_err(ReadError::Bad)? else { continue };
        count += 1;
        if count > MAX_FILES {
            return Err(ReadError::TooBig(MAX_FILES as u64, "files"));
        }
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent).map_err(|e| ReadError::Bad(format!("a folder couldn't be made ({e})")))?;
        }
        let mut out = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&target)
            .map_err(|e| ReadError::Bad(format!("{name} couldn't be written ({e})")))?;
        let left = MAX_FILE_TOTAL_BYTES.saturating_sub(total);
        let n = std::io::copy(&mut (&mut entry).take(left + 1), &mut out).map_err(|e| ReadError::Bad(format!("{name} couldn't be unpacked ({e})")))?;
        total += n;
        if total > MAX_FILE_TOTAL_BYTES {
            return Err(ReadError::TooBig(MAX_FILE_TOTAL_BYTES, "bytes"));
        }
    }
    Ok(())
}

fn read_error(e: ReadError) -> Response {
    match e {
        ReadError::Bad(m) => bad_archive(m),
        ReadError::TooOld { format, from } => (
            StatusCode::CONFLICT,
            Json(json!({
                "error": format!(
                    "This kwant ({}) is older than the one that made the archive ({}, {format}). Update kwant here, then try again.",
                    env!("CARGO_PKG_VERSION"),
                    if from.is_empty() { "unknown version" } else { from.as_str() }
                ),
                "code": "too_old",
                "server_version": env!("CARGO_PKG_VERSION"),
                "archive_version": from,
                "archive_format": format,
            })),
        )
            .into_response(),
        ReadError::TooBig(limit, "files") => (
            StatusCode::PAYLOAD_TOO_LARGE,
            Json(json!({ "error": format!("A space can move with at most {limit} files."), "code": "too_big", "limit_files": limit })),
        )
            .into_response(),
        ReadError::TooBig(limit, "rows") => too_big(limit, "A space's chats and settings"),
        ReadError::TooBig(limit, _) => too_big(limit, "A space's files"),
    }
}

/// Removes a file or folder on drop: the upload and a staging folder never outlive the request.
struct Cleanup(Option<PathBuf>);

impl Cleanup {
    fn keep(&mut self) {
        self.0 = None;
    }
}

impl Drop for Cleanup {
    fn drop(&mut self) {
        if let Some(p) = self.0.take() {
            if p.is_dir() {
                let _ = std::fs::remove_dir_all(&p);
            } else {
                let _ = std::fs::remove_file(&p);
            }
        }
    }
}

/// A `move-in-*.zip` upload older than this in `<data_dir>/tmp` belongs to an import that was cut off
/// (`kill -9`, an OOM kill, a power cut) before its [`Cleanup`] ran. A running upload is never this old:
/// its file's mtime moves with every chunk written.
const MOVE_IN_ORPHAN_AGE: std::time::Duration = std::time::Duration::from_secs(3600);

/// Removes the `move-in-*.zip` files in `tmp_dir` older than [`MOVE_IN_ORPHAN_AGE`], so a move cut off
/// mid-upload doesn't leave up to [`MAX_ARCHIVE_BYTES`] behind for good. Every error is ignored and
/// nothing else in the folder is touched.
async fn sweep_move_in_tmp(tmp_dir: &FsPath) {
    let Ok(mut entries) = tokio::fs::read_dir(tmp_dir).await else { return };
    let cutoff = std::time::SystemTime::now() - MOVE_IN_ORPHAN_AGE;
    while let Ok(Some(entry)) = entries.next_entry().await {
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue };
        if !(name.starts_with("move-in-") && name.ends_with(".zip")) {
            continue;
        }
        let Ok(meta) = entry.metadata().await else { continue };
        if meta.is_file() && meta.modified().is_ok_and(|m| m < cutoff) {
            let _ = tokio::fs::remove_file(entry.path()).await;
        }
    }
}

/// The counts of a space as this kwant holds it: rows from its database, files from its disk.
pub async fn local_counts(state: &AppState, space: &SpaceId) -> Result<Counts, DbError> {
    let mut c = state.db.move_counts(space).await?;
    let bots: Vec<String> = state.db.list_kwants(space).await?.into_iter().map(|k| k.id).collect();
    let roots = file_roots(&state.config.data_dir, space, &bots);
    let walk = tokio::task::spawn_blocking(move || walk_files(&roots, false)).await.ok().and_then(Result::ok).unwrap_or_default();
    c.files = walk.entries.len() as i64;
    c.file_bytes = walk.bytes as i64;
    Ok(c)
}

/// `POST /api/spaces/move/import[?name=]`: the archive as the raw body (the signed-in person).
pub async fn import(State(state): State<AppState>, Query(q): Query<ImportQuery>, headers: HeaderMap, body: Body) -> Response {
    let tmp_dir = state.config.data_dir.join("tmp");
    if let Err(e) = tokio::fs::create_dir_all(&tmp_dir).await {
        return internal(e);
    }
    sweep_move_in_tmp(&tmp_dir).await;
    let upload = tmp_dir.join(format!("move-in-{}.zip", uuid::Uuid::new_v4().simple()));
    let _upload_cleanup = Cleanup(Some(upload.clone()));
    if let Err(r) = save_upload(&headers, body, &upload, MAX_ARCHIVE_BYTES).await {
        return r;
    }
    let read_path = upload.clone();
    let (header, mut rows, sealed, unknown) = match tokio::task::spawn_blocking(move || read_archive(&read_path)).await {
        Ok(Ok(v)) => v,
        Ok(Err(e)) => return read_error(e),
        Err(e) => return internal(e),
    };
    let name = q.name.as_deref().unwrap_or(&header.source.name).trim().to_string();
    if name.is_empty() || name.chars().count() > 60 {
        return error(StatusCode::BAD_REQUEST, "bad_name", "a space name is 1 to 60 characters");
    }
    match state.db.list_spaces().await {
        Ok(spaces) if spaces.iter().any(|s| s.name.eq_ignore_ascii_case(&name)) => return name_clash(&name),
        Ok(_) => {}
        Err(e) => return internal(e),
    }
    let plan = match plan_ids(&rows) {
        Ok(p) => p,
        Err(m) => return bad_archive(m),
    };
    let row_counts = counts_of(&rows, &FileWalk::default());
    if !row_counts.same_rows(&header.counts) {
        return bad_archive("its counts don't match the rows it carries");
    }
    let final_dir = space_data_dir(&state.config.data_dir, &plan.space);
    let staging = final_dir.with_extension("moving");
    let mut staging_cleanup = Cleanup(Some(staging.clone()));
    {
        let (path, staging, plan) = (upload.clone(), staging.clone(), plan.clone());
        match tokio::task::spawn_blocking(move || extract_files(&path, &staging, &plan)).await {
            Ok(Ok(())) => {}
            Ok(Err(e)) => return read_error(e),
            Err(e) => return internal(e),
        }
    }
    let icon = Some(header.source.icon.trim()).filter(|i| !i.is_empty() && i.chars().count() <= 16).unwrap_or("box").to_string();
    // The person's choice comes along only with the mode they chose: a mode this server picks
    // (Ask for its saved passwords, or the new-space default) isn't theirs
    let (approvals, approvals_chosen) = if super::passwords::local_count(&state).await > 0 {
        (crate::db::approval_modes::ASK.to_string(), false)
    } else if matches!(header.source.approvals.as_str(), "ask" | "smart" | "off") {
        (header.source.approvals.clone(), header.source.approvals_chosen)
    } else {
        (crate::db::approval_modes::NEW_SPACE.to_string(), false)
    };
    let new = NewMovedSpace {
        name: name.clone(),
        icon,
        color: header.source.color.clone().filter(|c| !c.trim().is_empty() && c.len() <= 32),
        approvals,
        approvals_chosen,
        source_space_id: header.source.space_id.clone(),
        source_version: header.kwant_version.clone(),
        exported_at: header.exported_at.clone(),
        counts: header.counts,
    };
    let mut keys = open_sealed(&state, sealed, &header);
    if state.config.hosted {
        super::hosted::strip_moved_space(&mut rows, keys.opened.as_mut());
    }
    // Life spec §5.1 (N1d): a moved-in connection that carries kwant Life's key refuses the whole
    // move, so nothing is imported and the person sees why
    if let Some(opened) = keys.opened.as_ref() {
        if let Err(clash) = crate::life::key_guard::refuse_life_key_in_sealed(&state, &opened.connections).await {
            return error(StatusCode::UNPROCESSABLE_ENTITY, clash.code(), clash.message());
        }
    }
    let not_written = match state.db.import_moved_space_with_keys(&new, &rows, &plan, keys.opened.as_ref()).await {
        Ok(why) => why,
        Err(MoveInError::NameClash) => return name_clash(&name),
        Err(MoveInError::BadArchive(m)) => return bad_archive(m),
        Err(MoveInError::Db(e)) => return internal(e),
    };
    if let Some(why) = not_written {
        tracing::warn!(space = %plan.space.as_str(), why, "the sealed keys weren't written");
        keys.refuse("keys_not_written", "they couldn't be saved here, so none of them was");
    }
    if staging.exists() {
        if let Err(e) = std::fs::create_dir_all(final_dir.parent().unwrap_or(&state.config.data_dir)).and_then(|_| std::fs::rename(&staging, &final_dir)) {
            // The rows without their files would be a half copy: take the rows out again
            let _ = state.db.delete_moved_in_space(&plan.space).await;
            return internal(e);
        }
    }
    staging_cleanup.keep();
    let counts = match local_counts(&state, &plan.space).await {
        Ok(c) => c,
        Err(e) => return internal(e),
    };
    tracing::info!(space = %plan.space.as_str(), from = %header.source.space_id, keys = keys.opened_count(), "space moved in");
    let keys = keys.answer(&header.left_behind.keys);
    (StatusCode::CREATED, Json(json!({ "space_id": plan.space.as_str(), "name": name, "counts": counts, "keys": keys, "unknown_tables": unknown }))).into_response()
}

/// The keys part of a move as the import found it (away P1c).
struct KeysIn {
    /// How many keys the box says it holds (0 without one, or when it can't be read).
    sent: usize,
    opened: Option<SealedKeys>,
    refused: Option<(&'static str, String)>,
}

impl KeysIn {
    fn refuse(&mut self, code: &'static str, why: &str) {
        self.opened = None;
        self.refused = Some((code, format!("The keys sent encrypted weren't opened: {why}. Enter them again on this kwant.")));
    }

    fn opened_count(&self) -> usize {
        self.opened.as_ref().map_or(0, |k| k.covers.len())
    }

    /// `keys: {sent, opened, left, refused?}`: names and counts only, never a value.
    fn answer(&self, named: &[KeyName]) -> Value {
        let covers: &[KeyName] = self.opened.as_ref().map_or(&[], |k| &k.covers);
        let left: Vec<&KeyName> = named.iter().filter(|k| !covers.contains(k)).collect();
        let mut v = json!({ "sent": self.sent, "opened": covers.len(), "left": left });
        if let Some((code, error)) = &self.refused {
            v["refused"] = json!({ "code": code, "error": error });
        }
        v
    }
}

/// Opens the sealed keys part with this server's move key. Any failure refuses the keys only.
/// The import never makes a key: a box sealed to one that's gone can't open with a new one.
fn open_sealed(state: &AppState, sealed: SealedPart, header: &Header) -> KeysIn {
    let mut keys = KeysIn { sent: 0, opened: None, refused: None };
    let env = match sealed {
        None => return keys,
        Some(Err(())) => {
            keys.refuse("keys_unreadable", "the locked part can't be read");
            return keys;
        }
        Some(Ok(env)) => env,
    };
    keys.sent = env.count;
    let key = move_seal::load(&state.config.data_dir).unwrap_or_else(|e| {
        tracing::warn!(error = %e, "the move key can't be read");
        None
    });
    let context = move_seal::archive_context(&header.source.space_id, &header.exported_at);
    match move_seal::open(key.as_ref(), &env, &context) {
        Ok(plain) => match serde_json::from_slice::<SealedKeys>(&plain) {
            Ok(k) => keys.opened = Some(k),
            Err(_) => keys.refuse("keys_unreadable", "what's inside the locked part isn't a list of keys"),
        },
        Err(e) => {
            let code = match e {
                move_seal::OpenError::NoKey => "keys_no_key",
                move_seal::OpenError::OtherKey => "keys_other_key",
                move_seal::OpenError::Unknown => "keys_unreadable",
                move_seal::OpenError::Tampered => "keys_tampered",
            };
            keys.refuse(code, &e.to_string());
        }
    }
    keys
}

/// `GET /api/spaces/move/key`: this server's public move key, made on first use (the signed-in
/// person). A Mac seals keys to it for a move (away P1c). The private half never leaves the
/// data folder.
pub async fn move_key(State(state): State<AppState>) -> Response {
    let dir = state.config.data_dir.clone();
    match tokio::task::spawn_blocking(move || move_seal::load_or_create(&dir)).await {
        Ok(Ok(k)) => Json(k.public()).into_response(),
        Ok(Err(e)) => {
            tracing::warn!(error = %e, "the move key can't be read or made");
            error(StatusCode::INTERNAL_SERVER_ERROR, "no_move_key", "This kwant's move key can't be read. Its file is in the data folder (move-key.json).")
        }
        Err(e) => internal(e),
    }
}

fn name_clash(name: &str) -> Response {
    error(
        StatusCode::CONFLICT,
        "name_clash",
        format!("A space called \"{name}\" is already here. Rename one of them, or bring it in under another name (?name=)."),
    )
}

// --- Finishing on the Mac -------------------------------------------------------------------

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FinishBody {
    pub server_url: String,
    pub server_space_id: String,
    pub counts: Counts,
}

async fn space_view(state: &AppState, space: &SpaceId) -> Response {
    match state.db.get_space(space).await {
        Ok(Some(s)) => match super::spaces::view(state, s).await {
            Ok(v) => Json(v).into_response(),
            Err(e) => internal(e),
        },
        Ok(None) => error(StatusCode::NOT_FOUND, "not_found", "no such space"),
        Err(e) => internal(e),
    }
}

/// `POST /api/spaces/:id/move/finish`: pauses the space here once the server holds the same.
pub async fn finish(
    State(state): State<AppState>,
    Path(id): Path<String>,
    peer: Option<ConnectInfo<SocketAddr>>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    if !is_local(&headers, &peer) {
        return error(StatusCode::FORBIDDEN, "local_only", NOT_LOCAL);
    }
    let Ok(body) = serde_json::from_slice::<FinishBody>(&body) else {
        return error(StatusCode::BAD_REQUEST, "bad_request", "Send {\"server_url\", \"server_space_id\", \"counts\"} from the server's import.");
    };
    let url = body.server_url.trim();
    if !(url.starts_with("https://") || url.starts_with("http://")) || url.len() > 500 || body.server_space_id.trim().is_empty() {
        return error(StatusCode::BAD_REQUEST, "bad_request", "server_url is the server's http(s) address and server_space_id the id its import answered.");
    }
    let space = SpaceId::new(id.trim());
    match finish_move(&state, &space, url, body.server_space_id.trim(), &body.counts, false).await {
        Ok(()) => space_view(&state, &space).await,
        Err(r) => r.into_response(),
    }
}

/// A refusal as status and body, so the move job (away P1b) can read its code and fields.
#[derive(Debug)]
pub struct Refusal {
    pub status: StatusCode,
    pub body: Value,
}

impl Refusal {
    fn new(status: StatusCode, code: &str, message: impl Into<String>) -> Self {
        Self { status, body: json!({ "error": message.into(), "code": code }) }
    }

    fn internal(e: impl std::fmt::Display) -> Self {
        tracing::warn!(error = %e, "space move failed");
        Self::new(StatusCode::INTERNAL_SERVER_ERROR, "internal", "Something went wrong on this computer; nothing was changed.")
    }
}

impl IntoResponse for Refusal {
    fn into_response(self) -> Response {
        (self.status, Json(self.body)).into_response()
    }
}

/// `finish` as a function: with the server's counts equal to the latest archive's, and the
/// space's rows unchanged since, pauses the space here (it runs on `url` now). `held`: the move
/// job holds the space for `url` (away P1b), which only this call may turn into a finished move;
/// without it a held space is refused like a moved one.
pub(super) async fn finish_move(
    state: &AppState,
    space: &SpaceId,
    url: &str,
    server_space_id: &str,
    counts: &Counts,
    held: bool,
) -> Result<(), Refusal> {
    match state.db.get_space(space).await {
        Ok(Some(_)) => {}
        Ok(None) => return Err(Refusal::new(StatusCode::NOT_FOUND, "not_found", "no such space")),
        Err(e) => return Err(Refusal::internal(e)),
    }
    let to = state.db.space_moved_to(space).await.map_err(Refusal::internal)?;
    match (&to, held) {
        (None, false) => {}
        (Some(m), true) if m.is_moving() && m.server_url == url => {}
        (Some(m), _) => {
            let r = moved_refusal(m);
            let status = r.status();
            let body = axum::body::to_bytes(r.into_body(), 64 * 1024).await.ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or(Value::Null);
            return Err(Refusal { status, body });
        }
        (None, true) => return Err(Refusal::new(StatusCode::CONFLICT, "not_held", "The move's hold on this space was lifted, so nothing was paused here.")),
    }
    let archived = match state.db.last_move_out(space).await {
        Ok(Some(c)) => c,
        Ok(None) => return Err(Refusal::new(StatusCode::CONFLICT, "no_archive", "This space hasn't been archived for a move yet.")),
        Err(e) => return Err(Refusal::internal(e)),
    };
    if *counts != archived {
        return Err(Refusal {
            status: StatusCode::CONFLICT,
            body: json!({
                "error": "The server holds a different amount than the archive carried, so nothing was paused here. Delete the copy on the server and try again.",
                "code": "count_mismatch",
                "archive": archived,
                "server": counts,
            }),
        });
    }
    let now = state.db.move_counts(space).await.map_err(Refusal::internal)?;
    if !now.same_rows(&archived) {
        return Err(Refusal {
            status: StatusCode::CONFLICT,
            body: json!({
                "error": "Something changed in this space since the archive was made, so nothing was paused here. Delete the copy on the server and move it again.",
                "code": "changed_since_archive",
                "archive": archived,
                "now": Counts { files: archived.files, file_bytes: archived.file_bytes, ..now },
            }),
        });
    }
    state.db.set_space_moved(space, url, server_space_id).await.map_err(Refusal::internal)?;
    let stopped = super::spaces::stop_turns(state, space).await;
    super::telegram::stop(state, space.as_str());
    super::telegram::customers::stop(state, space.as_str());
    state.scheduler_wake.notify_one();
    tracing::info!(space = %space.as_str(), to = %url, stopped, "space moved away; paused here");
    Ok(())
}

/// `POST /api/spaces/:id/move/back`: the space runs here again.
pub async fn back(State(state): State<AppState>, Path(id): Path<String>, peer: Option<ConnectInfo<SocketAddr>>, headers: HeaderMap) -> Response {
    if !is_local(&headers, &peer) {
        return error(StatusCode::FORBIDDEN, "local_only", NOT_LOCAL);
    }
    let space = SpaceId::new(id.trim());
    // A move job's hold ends with the job (move/stop), never here
    if let Ok(Some(to)) = state.db.space_moved_to(&space).await {
        if to.is_moving() {
            return moved_refusal(&to);
        }
    }
    match state.db.clear_space_moved(&space).await {
        Ok(true) => {}
        Ok(false) => return error(StatusCode::CONFLICT, "not_moved", "This space runs here already."),
        Err(e) => return internal(e),
    }
    runs_here_again(&state, &space).await;
    tracing::info!(space = %space.as_str(), "space moved back; runs here again");
    space_view(&state, &space).await
}

/// After the pause is lifted (`back`, or a move job that ended without moving): next runs that
/// passed meanwhile move to their next slot, the scheduler wakes and Telegram listens again.
pub(super) async fn runs_here_again(state: &AppState, space: &SpaceId) {
    let now = chrono::Utc::now();
    // Slots that passed while it ran elsewhere (or was held) aren't missed here: no late run
    if let Err(e) = state.db.drop_missed_slots(space, now).await {
        tracing::warn!(error = %e, space = %space.as_str(), "could not clear the slots that passed while the space was away");
    }
    super::scheduler::reschedule_all(state, now).await;
    state.scheduler_wake.notify_one();
    if state.db.telegram_link(space.as_str()).await.ok().flatten().is_some() {
        super::telegram::ensure_running(state).await;
    }
    super::telegram::customers::ensure_running(state).await;
}

/// `DELETE /api/spaces/:id/move`: deletes a half copy a move import made.
pub async fn delete_moved_in(State(state): State<AppState>, Path(id): Path<String>) -> Response {
    let space = SpaceId::new(id.trim());
    if space.is_default() {
        return error(StatusCode::CONFLICT, "not_moved_in", "The Default space never came in by a move.");
    }
    match state.db.delete_moved_in_space(&space).await {
        Ok(true) => {
            let dir = space_data_dir(&state.config.data_dir, &space);
            let _ = tokio::fs::remove_dir_all(&dir).await;
            Json(json!({ "deleted": true, "space_id": space.as_str() })).into_response()
        }
        Ok(false) => error(StatusCode::CONFLICT, "not_moved_in", "Only a space a move brought in can be deleted this way."),
        Err(DbError::Conflict(m)) => error(StatusCode::CONFLICT, "in_use", m),
        Err(e) => internal(e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secret_files_are_named() {
        for n in [".env", ".env.local", "server.pem", "id_ed25519", "id_rsa.pub", ".git-credentials", "credentials.json"] {
            assert!(secret_file(n), "{n}");
        }
        for n in ["notes.md", "environment.txt", "keys.md", "README"] {
            assert!(!secret_file(n), "{n}");
        }
    }

    #[test]
    fn versions_compare() {
        assert!(version_tuple("0.12.1").unwrap() > version_tuple("0.12.0").unwrap());
        assert_eq!(version_tuple("0.12.0-beta.1"), Some((0, 12, 0)));
        assert_eq!(version_tuple("nope"), None);
    }

    #[tokio::test]
    async fn move_in_sweep_removes_only_old_move_in_zips() {
        let dir = tempfile::tempdir().unwrap();
        let two_hours_ago = std::time::SystemTime::now() - std::time::Duration::from_secs(2 * 3600);
        let make = |name: &str, old: bool| {
            let p = dir.path().join(name);
            std::fs::write(&p, b"zip").unwrap();
            if old {
                std::fs::File::options().write(true).open(&p).unwrap().set_modified(two_hours_ago).unwrap();
            }
            p
        };
        let old_zip = make("move-in-0123abcd.zip", true);
        let fresh_zip = make("move-in-4567ef01.zip", false);
        let old_other = make("usage-check.json", true);
        let old_other_zip = make("backup.zip", true);

        sweep_move_in_tmp(dir.path()).await;

        assert!(!old_zip.exists(), "an upload cut off 2 h ago is removed");
        assert!(fresh_zip.exists(), "a running upload stays");
        assert!(old_other.exists(), "other files in tmp stay");
        assert!(old_other_zip.exists(), "only move-in zips are swept");
        sweep_move_in_tmp(&dir.path().join("missing")).await;
    }

    #[test]
    fn file_targets_stay_inside() {
        let plan = IdPlan {
            space: SpaceId::new("spc_x"),
            ids: Default::default(),
            kwants: [("old".to_string(), "new".to_string())].into_iter().collect(),
        };
        let s = FsPath::new("/data/spaces/spc_x.moving");
        assert_eq!(file_target(s, "files/docs/faq.md", &plan).unwrap(), Some(s.join("docs/faq.md")));
        assert_eq!(file_target(s, "files/bot-workspaces/old/a/b.txt", &plan).unwrap(), Some(s.join("bot-workspaces/new/a/b.txt")));
        assert_eq!(file_target(s, "rows/kwants.jsonl", &plan).unwrap(), None);
        assert!(file_target(s, "files/docs/../../etc/passwd", &plan).is_err());
        assert!(file_target(s, "files/bot-workspaces/stranger/x", &plan).is_err());
        assert!(file_target(s, "files/elsewhere/x", &plan).is_err());
    }

    #[test]
    fn unknown_row_tables_are_named_plainly() {
        let names = ["move.json", "rows/kwants.jsonl", "rows/life_moments.jsonl", "rows/life_wishes.jsonl", "rows/a_b.jsonl", "rows/Evil<b>.jsonl", "rows/.jsonl", "files/rows/x.jsonl", "rows/life_wishes.jsonl"];
        assert_eq!(unknown_tables(names.into_iter()), vec!["a_b".to_string(), "life_wishes".to_string()]);
        let many: Vec<String> = (0..200).map(|i| format!("rows/t{i}.jsonl")).collect();
        assert_eq!(unknown_tables(many.iter().map(String::as_str)).len(), MAX_UNKNOWN_TABLES);
    }
}
