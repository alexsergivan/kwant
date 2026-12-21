//! project-map-linked (B2a): local folders linked to a Dev project (design.md §7, "Add to this
//! project" and "Remove").
//!
//! `POST /api/spaces/:id/dev/map/linked?repo=<key>` with `{"link_id"}` (a `local_folder` link on
//! the stored map) or `{"path"}` links a folder; `DELETE …/dev/map/linked/:folder_id?repo=<key>`
//! unlinks one. Both are the person's press only (bot turn tokens get 403, like the map's other
//! routes) and answer `{map}` as GET does. A folder [`check`] refuses gets 422
//! `{code: "cant_add", error: <the one line>}`, the same line the map shows as the link's `why_not`.
//!
//! project-map-clone (B2b step 1): `{"link_id"}` of a `git_repo` link (not a submodule) copies
//! that repo, public only, into a folder kwant owns, `<data>/dev/<space>/linked/<id>-<8 hex>`
//! ([`git::clone_linked`]: checked address, no hooks, no submodules, no LFS, depth 1, the mirror
//! cap, 2 minutes), and links that folder like a local one, so bots read it the same way. A side
//! file `<folder>.source.json` beside it keeps where it came from. Remove deletes that copy, and
//! only a folder directly in that `linked` folder.
//!
//! project-map-copy-sweep: [`sweep_copies`] deletes the copies no watched project links any more
//! (a project removed, a crash's half copy, a failed delete), at server start and after a project
//! is removed; never a folder an Add is copying into, never a local linked folder.
//!
//! project-map-copy-refresh: the person's Redraw fetches each such copy again before the drawing
//! turn starts ([`refresh_copies`]); a copy that can't be refreshed stays as it was and the map says
//! so in one `stale_line`. Local folders are never touched.
//!
//! Bots only read linked folders in B2a: Claude Code gets `--add-dir` for each and kwant's tool
//! checks refuse any write there ([`crate::mcp::builtin_tools::linked_call`]); Codex is told
//! they're read-only and its sandbox keeps writes in its own folder. Writing there needs its own
//! worktree and pre-push card, which is B2b.

use super::draw::{self, RepoQuery};
use super::MAIN_FOLDER;
use crate::db::project_map::LinkedFolderRow;
use crate::db::spaces::SpaceId;
use crate::server::dev::routes::{coded, guard, internal};
use crate::server::dev::git::{self, GitError};
use crate::server::AppState;
use axum::extract::{Path as UrlPath, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::Response;
use axum::Json;
use chrono::{DateTime, Utc};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::{Component, Path, PathBuf};
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

/// Folders one project may link.
pub const MAX_LINKED: usize = 8;
/// `added_by` of every linked folder: only the person's own press adds one.
pub const ADDED_BY: &str = "person";

// The one line each refusal gets (it becomes the link's `why_not` too)
pub const NOT_FULL_PATH: &str = "Give the folder's full path, like ~/dev/engine-core.";
pub const MISSING: &str = "That folder isn't there.";
pub const NOT_A_FOLDER: &str = "That's a file, not a folder.";
pub const SHORTCUT: &str = "That path goes through a shortcut to a folder somewhere else; link the real folder instead.";
pub const TOP_FOLDER: &str = "That's your home folder or a top folder of this computer; link the project's own folder.";
pub const SYSTEM: &str = "That's a system folder, not a project.";
pub const SECRETS: &str = "That folder can hold passwords or keys, so kwant never links it.";
pub const IS_MAIN: &str = "That's this project's own folder.";
pub const IN_MAIN: &str = "That folder is inside this project's own folder, so it's on the map already.";
pub const HOLDS_MAIN: &str = "That folder holds this project's own folder; link the folder beside it instead.";
pub const LINKED_ALREADY: &str = "That folder is linked already.";
pub const IN_LINKED: &str = "That folder is inside a folder already linked to this project.";
pub const HOLDS_LINKED: &str = "That folder holds a folder already linked to this project.";
pub const KWANT_DATA: &str = "That folder is kwant's own data, not a project.";
pub const TOO_MANY: &str = "A project links at most 8 folders; remove one first.";

// The one line each git repo refusal gets (it becomes the link's `why_not` too)
pub const COPY_HERE: &str = "That repo is a submodule inside this project; kwant doesn't add submodules yet.";
pub const NOT_AN_ADDRESS: &str = "kwant copies a repo only from a web address, like github.com/you/lib.";
pub const ON_THIS_COMPUTER: &str = "That address points at this computer or its cloud settings, so kwant doesn't copy from it.";
pub const UNREACHABLE: &str = "kwant couldn't reach that repo's server. Check the address and try again.";
pub const NEEDS_SIGN_IN: &str = "That repo needs a sign-in, or isn't at that address. kwant copies only public repos for now.";
pub const TOO_BIG: &str = "That repo is too big for kwant to copy.";
pub const TOO_SLOW: &str = "Copying that repo took more than 2 minutes, so kwant stopped. Try again later.";
pub const REPO_NOT_FOUND: &str = "There's no repo at that address.";
pub const REPO_LINKED_ALREADY: &str = "That repo is linked already.";
pub const COPY_FAILED: &str = "kwant couldn't copy that repo. Try again.";
/// A copy a Redraw's refresh didn't start because [`REFRESH_BUDGET`] was used up.
pub const OUT_OF_TIME: &str = "kwant ran out of time before getting to it. Redraw the map to try again.";

/// What a ref that isn't in the repo (or isn't a name git takes) says.
pub fn ref_line(r: &str) -> String {
    let r: String = r.chars().filter(|c| !c.is_control()).take(80).collect();
    format!("That repo has no branch, tag or commit called {r}.")
}

/// What a linked folder that is gone says (design.md "Folder missing").
pub fn missing_line(shown: &str) -> String {
    format!("Linked from {shown}, which isn't there any more. Bots stopped working in it.")
}

/// The folders a Dev project may link from, as the host already allows for Dev projects' own
/// folders (spaces.rs `folder_in_use`): never overlapping another space's folders, nor kwant's
/// data outside this space's own work folders.
#[derive(Debug, Clone, Default)]
pub struct Bounds {
    /// The home folder, canonical.
    pub home: Option<PathBuf>,
    /// kwant's data folder, normalized.
    pub data_dir: PathBuf,
    /// This space's own work folders, normalized.
    pub own_roots: Vec<PathBuf>,
    /// Every other space's folders, each with what it is.
    pub others: Vec<(PathBuf, String)>,
    /// The folder kwant keeps this space's repo copies in (`<data>/dev/<space>/linked`,
    /// canonical), set only when Add links one: a folder directly inside it isn't refused as a
    /// system folder or kwant's data. Nothing else is let through.
    pub clone_root: Option<PathBuf>,
}

/// `raw` with a leading `~` made the home folder.
pub fn expand(raw: &str, home: Option<&Path>) -> PathBuf {
    let raw = raw.trim();
    match (raw, home) {
        ("~", Some(h)) => h.to_path_buf(),
        (r, Some(h)) if r.starts_with("~/") => h.join(&r[2..]),
        (r, _) => PathBuf::from(r),
    }
}

/// `path` as the map shows it: `~/…` under the home folder.
pub fn shown(path: &Path, home: Option<&Path>) -> String {
    match home.and_then(|h| path.strip_prefix(h).ok()) {
        Some(rest) if rest.as_os_str().is_empty() => "~".into(),
        Some(rest) => format!("~/{}", rest.display()),
        None => path.display().to_string(),
    }
}

/// `path` with `.` and `..` worked out on the text alone.
fn lexical(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for c in path.components() {
        match c {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other),
        }
    }
    out
}

/// Whether `path` goes through a symlink whose real folder isn't under the folder that holds
/// the link (`~/dev/lib -> /etc` escapes; macOS's `/tmp -> /private/tmp` doesn't).
fn escapes(path: &Path) -> bool {
    let mut at = PathBuf::new();
    for c in path.components() {
        at.push(c);
        let Ok(meta) = std::fs::symlink_metadata(&at) else { return false };
        if meta.file_type().is_symlink() {
            let (Ok(real), Some(parent)) = (std::fs::canonicalize(&at), at.parent()) else { return true };
            let parent = std::fs::canonicalize(parent).unwrap_or_else(|_| parent.to_path_buf());
            if !real.starts_with(&parent) {
                return true;
            }
        }
    }
    false
}

/// The computer's own folders (`/etc`, `/usr`, `C:\Windows`…), never a project.
fn system_folder(real: &Path) -> bool {
    #[cfg(unix)]
    {
        const SYSTEM_DIRS: &[&str] = &[
            "/bin", "/boot", "/dev", "/etc", "/lib", "/lib32", "/lib64", "/libx32", "/proc", "/root", "/run", "/sbin", "/sys",
            "/usr", "/var", "/snap", "/System", "/Library", "/Applications", "/private", "/cores",
        ];
        SYSTEM_DIRS.iter().any(|d| real.starts_with(d))
    }
    #[cfg(windows)]
    {
        let text = real.to_string_lossy().to_lowercase();
        ["SystemRoot", "ProgramFiles", "ProgramFiles(x86)", "ProgramData"]
            .iter()
            .filter_map(|v| std::env::var(v).ok())
            .any(|d| text.starts_with(&d.to_lowercase()))
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = real;
        false
    }
}

/// Whether `real` is the temp folder or inside it (macOS's sits under `/private/var`).
fn in_temp(real: &Path) -> bool {
    std::fs::canonicalize(std::env::temp_dir()).is_ok_and(|t| real.starts_with(&t))
}

/// Checks a folder the person asked to link to a project whose own folder is `main`, which
/// already links `linked` (canonical). `Ok` is the canonical folder; `Err` is the one plain line.
pub fn check(asked: &Path, main: Option<&Path>, linked: &[PathBuf], b: &Bounds) -> Result<PathBuf, String> {
    if asked.as_os_str().is_empty() || !asked.is_absolute() {
        return Err(NOT_FULL_PATH.into());
    }
    let lexical = lexical(asked);
    let Ok(meta) = std::fs::metadata(&lexical) else { return Err(MISSING.into()) };
    if !meta.is_dir() {
        return Err(NOT_A_FOLDER.into());
    }
    if escapes(&lexical) {
        return Err(SHORTCUT.into());
    }
    let Ok(real) = std::fs::canonicalize(&lexical) else { return Err(MISSING.into()) };
    let home = b.home.as_deref();
    if real.parent().is_none() || home.is_some_and(|h| h.starts_with(&real)) {
        return Err(TOP_FOLDER.into());
    }
    let in_home = home.is_some_and(|h| real.starts_with(h));
    // A repo copy kwant made itself: under its data folder, which can be in /var
    let kwant_copy = b.clone_root.as_deref().is_some_and(|r| real.parent() == Some(r));
    if !in_home && !in_temp(&real) && !kwant_copy && system_folder(&real) {
        return Err(SYSTEM.into());
    }
    if crate::mcp::builtin_tools::credential_place(&real) {
        return Err(SECRETS.into());
    }
    if let Some(main) = main {
        let main = std::fs::canonicalize(main).unwrap_or_else(|_| main.to_path_buf());
        if real == main {
            return Err(IS_MAIN.into());
        }
        if real.starts_with(&main) {
            return Err(IN_MAIN.into());
        }
        if main.starts_with(&real) {
            return Err(HOLDS_MAIN.into());
        }
    }
    for l in linked {
        if real == *l {
            return Err(LINKED_ALREADY.into());
        }
        if real.starts_with(l) {
            return Err(IN_LINKED.into());
        }
        if l.starts_with(&real) {
            return Err(HOLDS_LINKED.into());
        }
    }
    let overlaps = crate::server::spaces::overlaps;
    if !kwant_copy && !b.data_dir.as_os_str().is_empty() && overlaps(&real, &b.data_dir) {
        let ours = b.own_roots.iter().any(|r| real.starts_with(r) && real != *r);
        if !ours {
            return Err(KWANT_DATA.into());
        }
    }
    if let Some((_, what)) = b.others.iter().find(|(f, _)| overlaps(&real, f)) {
        return Err(format!("That folder overlaps {what}; spaces never share a folder."));
    }
    if linked.len() >= MAX_LINKED {
        return Err(TOO_MANY.into());
    }
    Ok(real)
}

/// A folder id from `name`: lowercase letters, digits and `-`, never `main` or one in `taken`.
pub fn folder_id(name: &str, taken: &[&str]) -> String {
    let mut slug = String::new();
    for c in name.chars().flat_map(char::to_lowercase) {
        if c.is_ascii_alphanumeric() {
            slug.push(c);
        } else if !slug.is_empty() && !slug.ends_with('-') {
            slug.push('-');
        }
    }
    let slug: String = slug.trim_matches('-').chars().take(40).collect();
    let base = if slug.is_empty() { "folder".to_string() } else { slug };
    let free = |id: &str| id != MAIN_FOLDER && !taken.contains(&id);
    if free(&base) {
        return base;
    }
    (2..).map(|n| format!("{base}-{n}")).find(|id| free(id)).unwrap_or(base)
}

/// The space's [`Bounds`].
pub async fn bounds(state: &AppState, space: &SpaceId) -> Result<Bounds, crate::db::DbError> {
    Ok(Bounds {
        home: dirs::home_dir().map(|h| std::fs::canonicalize(&h).unwrap_or(h)),
        data_dir: crate::server::spaces::normalize(&state.config.data_dir),
        own_roots: crate::server::spaces::own_work_roots(state, space),
        others: crate::server::spaces::other_spaces_folders(state, space).await?,
        clone_root: None,
    })
}

/// What Add copies for a `git_repo` link: where from, at which ref, into which folder.
#[derive(Debug, Clone, PartialEq)]
pub struct CloneOf {
    /// The fetch URL ([`git::remote_url`]).
    pub url: String,
    pub git_ref: Option<String>,
    /// [`git::linked_clone_dir`].
    pub dest: PathBuf,
}

/// [`CloneOf`] for `git_repo` link `link` of project `key`, or the one line why kwant won't copy
/// it, from what the link says alone (no network).
pub fn clone_of(data_dir: &Path, space: &str, key: &str, link: &Value) -> Result<CloneOf, String> {
    let place = &link["where"];
    if place["copy_here"].as_bool().unwrap_or(false) {
        return Err(COPY_HERE.into());
    }
    let shown = place["url"].as_str().unwrap_or("").trim();
    // The map keeps the address without its scheme (deps.rs `clean_url`); kwant fetches it over
    // https only (Rigel S2): any other scheme (ssh://, git://, http://, file://) is refused, so a
    // copy never uses the person's ssh keys or skips the address pin
    let full = match shown.split_once("://") {
        Some((scheme, rest)) if scheme.eq_ignore_ascii_case("https") => format!("https://{rest}"),
        Some(_) => return Err(NOT_AN_ADDRESS.into()),
        None => format!("https://{shown}"),
    };
    if shown.is_empty() || git::fetch_url(&full).is_none() {
        return Err(NOT_AN_ADDRESS.into());
    }
    let Some(url) = git::remote_url(&full).filter(|u| u.starts_with("https://")) else { return Err(ON_THIS_COMPUTER.into()) };
    let git_ref = place["ref"].as_str().map(str::trim).filter(|r| !r.is_empty()).map(str::to_string);
    if let Some(r) = git_ref.as_deref().filter(|r| !git::ok_clone_ref(r)) {
        return Err(ref_line(r));
    }
    let id = link["id"].as_str().unwrap_or("repo");
    let dest = git::linked_clone_dir(data_dir, space, key, id, &url, git_ref.as_deref());
    Ok(CloneOf { url, git_ref, dest })
}

/// The one line a failed copy gets.
pub fn clone_line(e: GitError, git_ref: Option<&str>) -> String {
    match e {
        GitError::Unreachable => UNREACHABLE.into(),
        GitError::Auth => NEEDS_SIGN_IN.into(),
        GitError::TooBig | GitError::RepoTooBig => TOO_BIG.into(),
        GitError::Timeout => TOO_SLOW.into(),
        GitError::NotFound => git_ref.map_or_else(|| REPO_NOT_FOUND.into(), ref_line),
        // The name resolved to this machine, link-local or a cloud metadata address
        GitError::Refused => ON_THIS_COMPUTER.into(),
        GitError::NoGit => e.to_string(),
        GitError::Failed | GitError::Rejected => COPY_FAILED.into(),
    }
}

/// The note beside copy `dest` that says where it came from: `<dest>.source.json`.
pub fn source_file(dest: &Path) -> PathBuf {
    let mut name = dest.file_name().unwrap_or_default().to_os_string();
    name.push(".source.json");
    dest.with_file_name(name)
}

/// The side note of a copy: `{link_id, name, url, ref}`.
fn read_source(dest: &Path) -> Option<Value> {
    let f = source_file(dest);
    if std::fs::metadata(&f).ok()?.len() > 16 * 1024 {
        return None;
    }
    serde_json::from_str(&std::fs::read_to_string(f).ok()?).ok()
}

/// Whether stored row `r` is the copy in `dest`.
fn is_copy_at(data_dir: &Path, space: &str, r: &LinkedFolderRow, dest: &Path) -> bool {
    let p = Path::new(&r.path);
    p.file_name().is_some() && p.file_name() == dest.file_name() && git::is_linked_clone(data_dir, space, p)
}

/// Whether folder `copy` is the copy kwant made of git repo link `link`, which [`clone_of`] plans
/// as `plan` now: one of `space`'s copies that is in `plan.dest`, or whose side note names this
/// link at the same address and ref. The note is what finds a copy whose project was re-keyed
/// since Add (the folder's name hashes the key it was added under). A link whose address or ref
/// changed since Add matches neither: its copy is another one.
fn is_copy_of(data_dir: &Path, space: &str, copy: &Path, link: &Value, plan: &CloneOf) -> bool {
    if copy.file_name().is_none() || !git::is_linked_clone(data_dir, space, copy) {
        return false;
    }
    if copy.file_name() == plan.dest.file_name() {
        return true;
    }
    let Some(note) = read_source(copy).filter(|n| n["link_id"].is_string() && n["link_id"] == link["id"]) else { return false };
    // The note keeps the link's address as the map had it: worked out the way Add did
    let then = json!({"id": link["id"], "where": {"url": note["url"], "ref": note["ref"]}});
    clone_of(data_dir, space, "", &then).is_ok_and(|c| c.url == plan.url && c.git_ref == plan.git_ref)
}

/// Deletes copy `dir` and its side note, if it is one of `space`'s copies.
async fn delete_copy(data_dir: &Path, space: &str, dir: &Path) {
    if git::remove_linked_clone(data_dir, space, dir).await {
        let _ = tokio::fs::remove_file(source_file(dir)).await;
    }
}

/// A linked folder that is still there as it was linked: a folder at the same canonical path (a
/// folder replaced by a symlink to elsewhere counts as gone).
pub fn still_there(row: &LinkedFolderRow) -> Option<PathBuf> {
    let stored = PathBuf::from(&row.path);
    std::fs::canonicalize(&stored).ok().filter(|real| *real == stored && real.is_dir())
}

/// The linked folders a turn of `team_id` in `space` gets: those of the space's Dev projects that
/// belong to that team (a project with no team belongs to the space's first, as for the map's
/// lead), still there, only while Dev mode is on.
pub async fn turn_dirs(state: &AppState, space: &SpaceId, team_id: &str) -> Vec<PathBuf> {
    let sp = space.as_str();
    if !matches!(state.db.dev_mode(sp).await, Ok(Some(m)) if m.on) {
        return Vec::new();
    }
    let Ok(rows) = state.db.dev_repos(sp).await else { return Vec::new() };
    let first = state.db.list_teams(space).await.ok().and_then(|t| t.into_iter().next()).map(|t| t.id);
    let mut out: Vec<PathBuf> = Vec::new();
    for row in rows.iter().filter(|r| match &r.team {
        Some(t) => t == team_id,
        None => first.as_deref() == Some(team_id),
    }) {
        for l in state.db.linked_folders(sp, &row.key).await.unwrap_or_default() {
            if let Some(real) = still_there(&l) {
                if !out.contains(&real) && out.len() < MAX_LINKED {
                    out.push(real);
                }
            }
        }
    }
    out
}

/// The project's own folder on this machine, as the map's drawing uses it.
async fn main_folder(state: &AppState, space: &SpaceId, row: &crate::db::dev_mode::DevRepoRow) -> Option<PathBuf> {
    let team = draw::lead_for(state, space, row).await.map(|(t, _)| t);
    draw::folder_of(row, team.as_ref())
}

/// The map JSON `{map}` with the project's linked folders worked in at read time:
/// `project.folders` gets a `{"kind":"linked"}` row per folder (with `exists`, and
/// `missing_why` when it's gone); parts of a folder that is no longer linked go (with their
/// arrows), parts of a gone one say `folder_missing`; each `local_folder` link gets `linked`,
/// `can_add` and `why_not` from [`check`] as it stands now.
pub async fn decorate(state: &AppState, space: &SpaceId, key: &str, body: &mut Value) {
    let Some(map) = body.get_mut("map").filter(|m| m.is_object()) else { return };
    let sp = space.as_str();
    let Ok(Some(row)) = state.db.dev_repo(sp, key).await else { return };
    let rows = state.db.linked_folders(sp, key).await.unwrap_or_default();
    let home = dirs::home_dir().map(|h| std::fs::canonicalize(&h).unwrap_or(h));
    let main = main_folder(state, space, &row).await;

    let mut ids: Vec<String> = vec![MAIN_FOLDER.into()];
    let mut gone: Vec<String> = Vec::new();
    let mut rows_json: Vec<Value> = Vec::new();
    let mut linked: Vec<PathBuf> = Vec::new();
    let data_dir = state.config.data_dir.clone();
    for r in &rows {
        let path = PathBuf::from(&r.path);
        let there = still_there(r).is_some();
        let shown_path = shown(&path, home.as_deref());
        let source = git::is_linked_clone(&data_dir, sp, &path).then(|| read_source(&path)).flatten();
        let name = source
            .as_ref()
            .and_then(|s| s["name"].as_str().map(str::to_string))
            .or_else(|| path.file_name().map(|n| n.to_string_lossy().into_owned()))
            .unwrap_or_else(|| r.id.clone());
        let mut f = json!({"id": r.id, "name": name, "path": shown_path, "kind": "linked",
            "added_at": r.added_at.to_rfc3339_opts(chrono::SecondsFormat::Secs, true), "added_by": r.added_by, "exists": there});
        if let Some(s) = &source {
            // A copy kwant made of a git repo link: where it came from, and from when
            let from = copy_from(s, r.added_at);
            f["repo"] = json!({"url": s["url"], "ref": s["ref"], "refreshed_at": from.to_rfc3339_opts(chrono::SecondsFormat::Secs, true)});
            if let Some(why) = s.pointer("/refresh_failed/line").and_then(Value::as_str) {
                f["repo"]["stale_line"] = json!(stale_line(why));
            }
        }
        if !there {
            f["missing_why"] = json!(missing_line(&shown_path));
            gone.push(r.id.clone());
        }
        ids.push(r.id.clone());
        linked.push(path);
        rows_json.push(f);
    }
    if let Some(folders) = map.pointer_mut("/project/folders").and_then(Value::as_array_mut) {
        folders.retain(|f| f["kind"] != "linked");
        folders.extend(rows_json);
    }

    // Parts: every inside part names its folder; a part of an unlinked folder goes
    let mut dropped: Vec<String> = Vec::new();
    if let Some(parts) = map.get_mut("parts").and_then(Value::as_array_mut) {
        parts.retain_mut(|p| {
            if p["where"] != "inside" {
                return true;
            }
            let folder = p["folder_id"].as_str().filter(|f| !f.is_empty()).unwrap_or(MAIN_FOLDER).to_string();
            if !ids.contains(&folder) {
                dropped.push(p["id"].as_str().unwrap_or_default().to_string());
                return false;
            }
            p["folder_id"] = json!(folder);
            if gone.contains(&folder) {
                p["folder_missing"] = json!(true);
            }
            true
        });
    }
    if !dropped.is_empty() {
        if let Some(edges) = map.get_mut("edges").and_then(Value::as_array_mut) {
            edges.retain(|e| !dropped.iter().any(|d| e["from"] == d.as_str() || e["to"] == d.as_str()));
        }
        if let Some(links) = map.pointer_mut("/deps/links").and_then(Value::as_array_mut) {
            for l in links.iter_mut() {
                if let Some(used) = l.get_mut("used_by").and_then(Value::as_array_mut) {
                    used.retain(|u| !dropped.iter().any(|d| u == d.as_str()));
                }
            }
        }
    }

    // Links: Add is offered for a local folder that passes the checks now, and for a git repo
    // whose address and ref kwant would copy (whether the copy works is known only by trying)
    let Some(links) = map.pointer_mut("/deps/links").and_then(Value::as_array_mut) else { return };
    for l in links.iter_mut().filter(|l| l["kind"] == "git_repo") {
        let (is_linked, can_add, why_not) = match clone_of(&data_dir, sp, key, l) {
            Err(line) => (false, false, json!(line)),
            Ok(c) if rows.iter().any(|r| is_copy_of(&data_dir, sp, Path::new(&r.path), l, &c)) => (true, true, Value::Null),
            Ok(_) if rows.len() >= MAX_LINKED => (false, false, json!(TOO_MANY)),
            Ok(_) => (false, true, Value::Null),
        };
        l["linked"] = json!(is_linked);
        l["can_add"] = json!(can_add);
        l["why_not"] = why_not;
    }
    if !links.iter().any(|l| l["kind"] == "local_folder") {
        return;
    }
    let b = match bounds(state, space).await {
        Ok(b) => b,
        Err(e) => {
            tracing::warn!(error = %e, "dev: could not read the spaces' folders for a map's links");
            return;
        }
    };
    let canon: Vec<PathBuf> = rows.iter().filter_map(still_there).collect();
    for l in links.iter_mut().filter(|l| l["kind"] == "local_folder") {
        let asked = expand(l.pointer("/where/path").and_then(Value::as_str).unwrap_or(""), home.as_deref());
        let real = std::fs::canonicalize(&asked).ok();
        let is_linked = real.as_ref().is_some_and(|r| canon.contains(r));
        let (can_add, why_not) = if is_linked {
            (true, Value::Null)
        } else {
            match check(&asked, main.as_deref(), &canon, &b) {
                Ok(_) => (true, Value::Null),
                Err(line) => (false, json!(line)),
            }
        };
        l["linked"] = json!(is_linked);
        l["can_add"] = json!(can_add);
        l["why_not"] = why_not;
    }
}

// Copy sweep (project-map-copy-sweep) -------------------------------------------------------------
//
// Only Remove deletes a copy as it unlinks it. A copy whose project Dev mode stopped watching, or
// one a crash left half written (or a failed delete left behind), would stay on disk for good, and
// a copy can take up to the mirror cap. The sweep deletes those, and only those. It also puts back a
// copy a crash left moved aside in the middle of a swap (linked-copy-safe-swap).

/// A half copy (`.<folder>.part-<id>`, [`git::clone_linked`]) or a replaced one
/// (`.<folder>.old-<id>`) younger than this is left alone even when no Add holds its lock: a copy
/// stops after 2 minutes, so an older one is a crash's leftover.
pub const PART_GRACE: std::time::Duration = std::time::Duration::from_secs(10 * 60);

/// What one [`sweep_copies`] did, by name in `<data>/dev/<space>/linked`.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Swept {
    /// Deleted: copies no watched project links, their side notes, half copies a crash left, and
    /// symlinks (the link itself, never what it points at).
    pub removed: Vec<String>,
    /// Left alone this time: an Add or Remove of it was running, or a half copy is too new.
    pub busy: Vec<String>,
    /// Put back: a `.<folder>.old-<id>` a crash left in the middle of a swap, renamed to
    /// `<folder>` again because no copy was there and a watched project links it.
    pub restored: Vec<String>,
}

/// An entry directly inside `linked/`, with the copy folder it belongs to.
#[derive(Debug, PartialEq)]
enum Entry {
    /// A symlink: kwant never makes one there.
    Link,
    /// `<folder>`: a copy.
    Copy(String),
    /// `.<folder>.part-<id>`: a copy being made, or a crash's leftover.
    Part(String),
    /// `.<folder>.old-<id>`: a copy a swap moved aside ([`git::clone_linked`]), deleted once the
    /// new one is in; a leftover, or the only copy when a crash came between the two renames.
    Old(String),
    /// `<folder>.source.json`: a copy's side note.
    Note(String),
    /// Anything else (a hidden file, a name that isn't UTF-8): left alone.
    Other,
}

fn entry_kind(name: &str, meta: &std::fs::Metadata) -> Entry {
    if meta.file_type().is_symlink() {
        return Entry::Link;
    }
    if meta.is_dir() {
        return match name.strip_prefix('.') {
            None if !name.is_empty() => Entry::Copy(name.into()),
            Some(rest) => {
                // Whichever marker comes last names the entry: the id before it may hold the other one.
                let (part, old) = (rest.rfind(".part-"), rest.rfind(".old-"));
                match part.max(old).map(|at| &rest[..at]) {
                    Some(copy) if !copy.is_empty() && !copy.starts_with('.') => {
                        if old > part { Entry::Old(copy.into()) } else { Entry::Part(copy.into()) }
                    }
                    _ => Entry::Other,
                }
            }
            None => Entry::Other,
        };
    }
    match name.strip_suffix(".source.json") {
        Some(copy) if meta.is_file() && !copy.is_empty() && !copy.starts_with('.') => Entry::Note(copy.into()),
        _ => Entry::Other,
    }
}

/// The copies (folder names in `linked/`) the space's rows point at: `live` for a project Dev
/// mode still watches, `dead` rows for one it no longer has (removed, or a team that stopped
/// pointing at it). `None` when the database can't say: then nothing is deleted.
async fn copy_rows(state: &AppState, sp: &str, roots: &[PathBuf]) -> Option<(Vec<String>, Vec<LinkedFolderRow>)> {
    let rows = state.db.linked_folders_of_space(sp).await.ok()?;
    let projects = state.db.dev_repos(sp).await.ok()?;
    let (mut live, mut dead) = (Vec::new(), Vec::new());
    for r in rows {
        let p = Path::new(&r.path);
        let (Some(name), Some(parent)) = (p.file_name().and_then(|n| n.to_str()), p.parent()) else { continue };
        // A local linked folder is never in `linked/`: it is never this sweep's
        if !roots.iter().any(|root| root == parent) {
            continue;
        }
        if projects.iter().any(|d| d.key == r.repo_key) {
            live.push(name.to_string());
        } else {
            dead.push(r);
        }
    }
    Some((live, dead))
}

/// Deletes entry `name` directly inside `root`: a folder with all it holds (symlinks in it are
/// removed, never followed), or a file or symlink itself. `true` when it is gone.
async fn delete_entry(root: &Path, name: &str) -> bool {
    let at = root.join(name);
    if at.parent() != Some(root) {
        return false;
    }
    let Ok(meta) = tokio::fs::symlink_metadata(&at).await else { return true };
    let done = if meta.is_dir() {
        tokio::fs::remove_dir_all(&at).await
    } else {
        match tokio::fs::remove_file(&at).await {
            // Windows removes a symlink to a folder as a folder
            Err(e) if cfg!(windows) && meta.file_type().is_symlink() => tokio::fs::remove_dir(&at).await.map_err(|_| e),
            r => r,
        }
    };
    match done {
        Ok(()) => true,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => true,
        Err(e) => {
            tracing::warn!("dev: the copy sweep could not delete an entry: {}", e.kind());
            false
        }
    }
}

/// Deletes what no watched project of `space` links from `<data>/dev/<space>/linked` (where Add
/// keeps its repo copies): a copy no row of a watched project points at, with its
/// `.source.json`; a side note whose copy isn't linked; a half copy or a replaced copy
/// (`.old-*`) older than [`PART_GRACE`]; a symlink (only the link). A copy a crash left moved
/// aside mid-swap (the one `.old-*` of a linked folder that isn't there) is put back instead. A copy of a project Dev mode no longer watches goes with its row
/// there, so Add is offered again if the project comes back. Never: anything outside that
/// folder, a local linked folder (never in it), a folder an Add or Remove holds right now
/// ([`git::try_linked_lock`]), or anything when the database can't be read.
pub async fn sweep_copies(state: &AppState, space: &SpaceId) -> Swept {
    let sp = space.as_str();
    let data_dir = state.config.data_dir.clone();
    let raw = git::linked_root(&data_dir, sp);
    let mut out = Swept::default();
    if !std::fs::symlink_metadata(&raw).is_ok_and(|m| m.is_dir()) {
        return out;
    }
    let Ok(canon) = std::fs::canonicalize(&raw) else { return out };
    let roots = [raw.clone(), canon.clone()];
    let Ok(read) = std::fs::read_dir(&canon) else { return out };
    let mut entries: Vec<(String, Entry, std::fs::Metadata)> = read
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_str()?.to_string();
            let meta = std::fs::symlink_metadata(e.path()).ok()?;
            Some((name.clone(), entry_kind(&name, &meta), meta))
        })
        .collect();
    entries.sort_by(|a, b| a.0.cmp(&b.0));
    let olds_of = |copy: &str| entries.iter().filter(|(_, k, _)| matches!(k, Entry::Old(c) if c == copy)).count();
    let Some((live, dead)) = copy_rows(state, sp, &roots).await else {
        tracing::warn!(space = %space, "dev: the copy sweep could not read the linked folders; nothing deleted");
        return out;
    };
    let lock_of = |copy: &str| {
        let a = git::try_linked_lock(&raw.join(copy))?;
        let b = if canon != raw { Some(git::try_linked_lock(&canon.join(copy))?) } else { None };
        Some((a, b))
    };

    for (name, kind, meta) in &entries {
        let copy = match kind {
            Entry::Other => continue,
            Entry::Link => name.strip_suffix(".source.json").unwrap_or(name).to_string(),
            Entry::Copy(c) | Entry::Part(c) | Entry::Old(c) | Entry::Note(c) => c.clone(),
        };
        if matches!(kind, Entry::Copy(_) | Entry::Note(_)) && live.contains(&copy) {
            continue;
        }
        // A crash between a swap's two renames: the copy moved aside is the only one. Every swap
        // holds the folder's lock, so with the lock free nothing is half way through one
        if matches!(kind, Entry::Old(_)) && live.contains(&copy) && olds_of(&copy) == 1 {
            let Some(_held) = lock_of(&copy) else {
                out.busy.push(name.clone());
                continue;
            };
            if std::fs::symlink_metadata(canon.join(&copy)).is_err() {
                match tokio::fs::rename(canon.join(name), canon.join(&copy)).await {
                    Ok(()) => {
                        tracing::info!(space = %space, "dev: put back a repo copy a crash left moved aside");
                        out.restored.push(name.clone());
                    }
                    Err(e) => tracing::warn!("dev: the copy sweep could not put back a repo copy: {}", e.kind()),
                }
                continue;
            }
        }
        if let Entry::Part(_) | Entry::Old(_) = kind {
            let young = meta.modified().ok().and_then(|m| m.elapsed().ok()).is_none_or(|age| age < PART_GRACE);
            if young {
                out.busy.push(name.clone());
                continue;
            }
        }
        let Some(_held) = lock_of(&copy) else {
            out.busy.push(name.clone());
            continue;
        };
        // An Add may have linked it since the first read: ask again under its lock
        if matches!(kind, Entry::Copy(_) | Entry::Note(_)) {
            match copy_rows(state, sp, &roots).await {
                Some((now, _)) if !now.contains(&copy) => {}
                _ => continue,
            }
        }
        if delete_entry(&canon, name).await {
            out.removed.push(name.clone());
        }
    }

    // Rows of a project Dev mode no longer watches, whose copy is gone now (or was already)
    for r in &dead {
        let Some(copy) = Path::new(&r.path).file_name().and_then(|n| n.to_str()) else { continue };
        if live.iter().any(|l| l == copy) || canon.join(copy).exists() {
            continue;
        }
        let Some(_held) = lock_of(copy) else { continue };
        if matches!(state.db.remove_linked_folder(sp, &r.repo_key, &r.id).await, Ok(true)) {
            tracing::info!(repo = %r.repo_key, folder = %r.id, "dev: unlinked a repo copy of a project Dev mode no longer watches");
        }
    }
    if !out.removed.is_empty() {
        tracing::info!(space = %space, removed = out.removed.len(), "dev: the copy sweep deleted repo copies no project links");
    }
    out
}

/// [`sweep_copies`] of `space` in the background (after a project is removed).
pub fn sweep_later(state: &AppState, space: &SpaceId) {
    let (state, space) = (state.clone(), space.clone());
    tokio::spawn(async move {
        sweep_copies(&state, &space).await;
    });
}

/// At server start: [`sweep_copies`] of every space, one after another, in the background.
pub fn spawn_sweep(state: AppState) {
    tokio::spawn(async move {
        let Ok(spaces) = state.db.list_spaces().await else { return };
        for s in spaces {
            sweep_copies(&state, &SpaceId::new(s.id)).await;
        }
    });
}

// Refresh on Redraw (project-map-copy-refresh) ----------------------------------------------------

/// The longest failure line a side note keeps.
const MAX_LINE: usize = 300;

/// How long one Redraw's refresh may take in total before it starts no more copies, so the
/// refresh and the drawing turn (`TURN_TIMEOUT`, 15 min) stay inside `RETAKE_AFTER` (20 min). A
/// copy already being fetched when it runs out still finishes, within [`git::CLONE_TIMEOUT`].
pub const REFRESH_BUDGET: Duration = Duration::from_secs(4 * 60);

/// When copy note `note` was last fetched: its `refreshed_at`, else when it was added.
fn copy_from(note: &Value, added_at: DateTime<Utc>) -> DateTime<Utc> {
    note["refreshed_at"].as_str().and_then(|t| DateTime::parse_from_rfc3339(t).ok()).map_or(added_at, |t| t.with_timezone(&Utc))
}

/// What a copy whose last refresh failed says: `why` is that refresh's [`clone_line`] (or
/// [`clone_of`]'s refusal), kept whole. No date: the Map tab shows `refreshed_at` in the device's clock.
pub fn stale_line(why: &str) -> String {
    let why = why.trim();
    let stop = if why.ends_with(['.', '!', '?']) { "" } else { "." };
    format!("Couldn't refresh this copy, so the map still uses the older one. {why}{stop}")
}

/// Per project `(space, repo key)`: whether its copies are being refreshed now, and how many
/// refreshes of them have ended since kwant started.
type Refreshes = HashMap<(String, String), (bool, usize)>;
static REFRESHES: LazyLock<Mutex<Refreshes>> = LazyLock::new(Default::default);

fn refreshes() -> std::sync::MutexGuard<'static, Refreshes> {
    REFRESHES.lock().unwrap_or_else(|e| e.into_inner())
}

/// How many refreshes of project `key`'s copies have ended since kwant started (tests wait on it).
pub fn refreshes_ended(space: &str, key: &str) -> usize {
    refreshes().get(&(space.to_string(), key.to_string())).map_or(0, |e| e.1)
}

/// Marks a project's refresh ended, even when its task stops early.
struct Running(String, String);

impl Drop for Running {
    fn drop(&mut self) {
        let mut r = refreshes();
        let e = r.entry((std::mem::take(&mut self.0), std::mem::take(&mut self.1))).or_default();
        e.0 = false;
        e.1 += 1;
    }
}

/// Writes `change` into copy `dest`'s side note.
async fn note_change(dest: &Path, change: impl FnOnce(&mut serde_json::Map<String, Value>)) {
    let mut note = read_source(dest).unwrap_or_else(|| json!({}));
    let Some(fields) = note.as_object_mut() else { return };
    change(fields);
    if let Err(e) = tokio::fs::write(source_file(dest), note.to_string()).await {
        tracing::warn!("dev: could not write a linked copy's note: {}", e.kind());
    }
}

/// The person's Redraw of project `key`, before its drawing turn starts: each folder in
/// `linked_now` that is a copy kwant made of a `git_repo` link is fetched again, one after
/// another, as Add fetched it: under the copy's own lock (the one Add and Remove take), with the
/// address and ref worked out again from the map's link by [`clone_of`] and every check of
/// [`git::clone_linked`]. A whole new copy replaces the old one only once it is complete, so a
/// failed refresh leaves the old copy as it was. The side note gets `refreshed_at`, or
/// `refresh_failed {at, line}` (cleared by the next refresh that works). Local folders are never
/// touched. A refresh of the same project already running makes this one do nothing. Once
/// [`REFRESH_BUDGET`] is used up, copies not yet started keep their old copy and get
/// `refresh_failed` with [`OUT_OF_TIME`]. Returns how many copies it tried.
pub async fn refresh_copies(state: &AppState, space: &SpaceId, key: &str, linked_now: &[(String, PathBuf)]) -> usize {
    refresh_copies_within(state, space, key, linked_now, REFRESH_BUDGET).await
}

/// [`refresh_copies`] with a total time `budget` (tests pass a short one).
#[doc(hidden)]
pub async fn refresh_copies_within(state: &AppState, space: &SpaceId, key: &str, linked_now: &[(String, PathBuf)], budget: Duration) -> usize {
    let sp = space.as_str();
    {
        let mut r = refreshes();
        let e = r.entry((sp.to_string(), key.to_string())).or_default();
        if e.0 {
            return 0;
        }
        e.0 = true;
    }
    let _running = Running(sp.to_string(), key.to_string());
    let started = Utc::now();
    let clock = Instant::now();
    let data_dir = state.config.data_dir.clone();
    let copies: Vec<&(String, PathBuf)> = linked_now.iter().filter(|(_, p)| git::is_linked_clone(&data_dir, sp, p)).collect();
    if copies.is_empty() {
        return 0;
    }
    let stored = match state.db.project_map(sp, key).await {
        Ok(m) => m.and_then(|m| m.map).and_then(|t| serde_json::from_str::<Value>(&t).ok()).unwrap_or(Value::Null),
        Err(e) => {
            tracing::warn!(repo = %key, error = %e, "dev: could not read the map to refresh its repo copies");
            return 0;
        }
    };
    let links: Vec<&Value> = stored.pointer("/deps/links").and_then(Value::as_array).map(|ls| ls.iter().filter(|l| l["kind"] == "git_repo").collect()).unwrap_or_default();
    let mut tried = 0;
    for (id, path) in copies {
        let Some(link_id) = read_source(path).and_then(|n| n["link_id"].as_str().map(str::to_string)) else { continue };
        let Some(link) = links.iter().find(|l| l["id"] == link_id.as_str()) else {
            // The map no longer has the link it was copied from: left as it is
            tracing::info!(repo = %key, folder = %id, "dev: a repo copy's link is no longer on the map; not refreshed");
            continue;
        };
        let plan = clone_of(&data_dir, sp, key, link);
        // A link whose address or ref changed since Add: this copy isn't its
        if matches!(&plan, Ok(c) if !is_copy_of(&data_dir, sp, path, link, c)) {
            continue;
        }
        // Fetched into this copy's own folder: one whose project was re-keyed since Add keeps the
        // folder named for the old key, so `plan.dest` names another one
        let dest = match &plan {
            Ok(c) if c.dest.file_name() == path.file_name() => c.dest.clone(),
            _ => path.clone(),
        };
        let _one = git::linked_lock(&dest).await;
        // Removed (or Removed and added again, or refreshed) while this waited: nothing to do
        let still_linked = state.db.linked_folders(sp, key).await.is_ok_and(|rows| rows.iter().any(|r| r.id == *id && is_copy_at(&data_dir, sp, r, path)));
        let Some(note) = read_source(path).filter(|_| still_linked && path.is_dir()) else { continue };
        if note["refreshed_at"].as_str().and_then(|t| DateTime::parse_from_rfc3339(t).ok()).is_some_and(|t| t >= started) {
            continue;
        }
        if clock.elapsed() >= budget {
            // Out of time: this copy isn't started, keeps its old copy, and the map says why
            tracing::info!(repo = %key, folder = %id, "dev: a repo copy was not refreshed; the refresh ran out of time");
            let at = Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
            note_change(path, |n| {
                n.insert("refresh_failed".into(), json!({"at": at, "line": OUT_OF_TIME}));
            })
            .await;
            continue;
        }
        tried += 1;
        let done = match plan {
            Ok(c) => git::clone_linked(&dest, &c.url, c.git_ref.as_deref(), crate::server::dev::mirror_cap()).await.map_err(|e| clone_line(e, c.git_ref.as_deref())),
            Err(line) => Err(line),
        };
        let at = Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
        match done {
            Ok(()) => {
                tracing::info!(repo = %key, folder = %id, "dev: refreshed a repo copy before a map drawing");
                note_change(path, |n| {
                    n.insert("refreshed_at".into(), json!(at));
                    n.remove("refresh_failed");
                })
                .await;
            }
            Err(line) => {
                tracing::info!(repo = %key, folder = %id, why = %line, "dev: a repo copy could not be refreshed; the old copy stays");
                let line: String = line.chars().filter(|c| !c.is_control()).take(MAX_LINE).collect();
                note_change(path, |n| {
                    n.insert("refresh_failed".into(), json!({"at": at, "line": line}));
                })
                .await;
            }
        }
    }
    tried
}

// Routes ------------------------------------------------------------------------------------------

/// Add's body: a `local_folder` link on the stored map, or a folder's full path.
#[derive(Debug, Default, Deserialize)]
pub struct AddBody {
    #[serde(default)]
    pub link_id: Option<String>,
    #[serde(default)]
    pub path: Option<String>,
}

/// `POST /api/spaces/:id/dev/map/linked?repo=<key>`: 200 `{map}` with the folder linked.
pub async fn add(State(state): State<AppState>, headers: HeaderMap, UrlPath(id): UrlPath<String>, Query(q): Query<RepoQuery>, Json(body): Json<AddBody>) -> Response {
    let space = match guard(&state, &headers, &id).await {
        Ok(s) => s,
        Err(r) => return r,
    };
    let row = match draw::repo_row(&state, &space, &q).await {
        Ok(r) => r,
        Err(r) => return r,
    };
    let sp = space.as_str();
    let home = dirs::home_dir().map(|h| std::fs::canonicalize(&h).unwrap_or(h));
    // What to link, and the name its id comes from
    let (asked, name) = match (body.link_id.as_deref().map(str::trim).filter(|s| !s.is_empty()), body.path.as_deref().map(str::trim).filter(|s| !s.is_empty())) {
        (Some(link_id), _) => {
            let stored = match state.db.project_map(sp, &row.key).await {
                Ok(m) => m.and_then(|m| m.map).and_then(|t| serde_json::from_str::<Value>(&t).ok()).unwrap_or(Value::Null),
                Err(e) => return internal(e),
            };
            let link = stored
                .pointer("/deps/links")
                .and_then(Value::as_array)
                .and_then(|ls| ls.iter().find(|l| l["id"] == link_id && (l["kind"] == "local_folder" || l["kind"] == "git_repo")))
                .cloned();
            let Some(link) = link else {
                return coded(StatusCode::NOT_FOUND, "not_found", "The map has no folder link with that id.");
            };
            if link["kind"] == "git_repo" {
                return add_repo(&state, &space, &row, &link).await;
            }
            let path = link.pointer("/where/path").and_then(Value::as_str).unwrap_or("").to_string();
            (expand(&path, home.as_deref()), link["name"].as_str().unwrap_or(link_id).to_string())
        }
        (None, Some(path)) => {
            if path.len() > 4096 || path.contains('\0') {
                return coded(StatusCode::UNPROCESSABLE_ENTITY, "cant_add", NOT_FULL_PATH);
            }
            let p = expand(path, home.as_deref());
            let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            (p, name)
        }
        (None, None) => return coded(StatusCode::BAD_REQUEST, "bad_request", "Say which folder: link_id or path."),
    };
    let rows = match state.db.linked_folders(sp, &row.key).await {
        Ok(r) => r,
        Err(e) => return internal(e),
    };
    let b = match bounds(&state, &space).await {
        Ok(b) => b,
        Err(e) => return internal(e),
    };
    let main = main_folder(&state, &space, &row).await;
    // Every stored folder counts here, gone or not: one can come back
    let all: Vec<PathBuf> = rows.iter().map(|r| PathBuf::from(&r.path)).collect();
    let real = match check(&asked, main.as_deref(), &all, &b) {
        Ok(r) => r,
        Err(line) => return coded(StatusCode::UNPROCESSABLE_ENTITY, "cant_add", line),
    };
    let taken: Vec<&str> = rows.iter().map(|r| r.id.as_str()).collect();
    let new = LinkedFolderRow {
        space_id: sp.to_string(),
        repo_key: row.key.clone(),
        id: folder_id(&name, &taken),
        path: real.to_string_lossy().into_owned(),
        added_at: Utc::now(),
        added_by: ADDED_BY.into(),
    };
    match state.db.add_linked_folder(&new).await {
        Ok(true) => tracing::info!(repo = %row.key, folder = %new.id, "dev: the person linked a folder to a project"),
        Ok(false) => return coded(StatusCode::CONFLICT, "cant_add", LINKED_ALREADY),
        Err(e) => return internal(e),
    }
    draw::answer(&state, sp, &row.key, StatusCode::OK).await
}

fn cant(line: impl Into<String>) -> Response {
    coded(StatusCode::UNPROCESSABLE_ENTITY, "cant_add", line.into())
}

/// Add of `git_repo` link `link`: copies the repo into the folder kwant owns for it, then links
/// that folder as [`add`] links a local one. A copy that can't be linked is deleted again.
async fn add_repo(state: &AppState, space: &SpaceId, row: &crate::db::dev_mode::DevRepoRow, link: &Value) -> Response {
    let sp = space.as_str();
    let data_dir = state.config.data_dir.clone();
    let c = match clone_of(&data_dir, sp, &row.key, link) {
        Ok(c) => c,
        Err(line) => return cant(line),
    };
    // A second press waits here, then finds the first one's copy linked
    let _one = git::linked_lock(&c.dest).await;
    let rows = match state.db.linked_folders(sp, &row.key).await {
        Ok(r) => r,
        Err(e) => return internal(e),
    };
    if rows.iter().any(|r| is_copy_of(&data_dir, sp, Path::new(&r.path), link, &c)) {
        return cant(REPO_LINKED_ALREADY);
    }
    if rows.len() >= MAX_LINKED {
        return cant(TOO_MANY);
    }
    if let Err(e) = git::clone_linked(&c.dest, &c.url, c.git_ref.as_deref(), crate::server::dev::mirror_cap()).await {
        tracing::info!(repo = %row.key, error = %e, "dev: a git repo link could not be copied");
        return cant(clone_line(e, c.git_ref.as_deref()));
    }
    let name = link["name"].as_str().or(link["id"].as_str()).unwrap_or("repo").to_string();
    let note = json!({"link_id": link["id"], "name": name, "url": link.pointer("/where/url"), "ref": c.git_ref});
    if tokio::fs::write(source_file(&c.dest), note.to_string()).await.is_err() {
        delete_copy(&data_dir, sp, &c.dest).await;
        return cant(COPY_FAILED);
    }
    let mut b = match bounds(state, space).await {
        Ok(b) => b,
        Err(e) => {
            delete_copy(&data_dir, sp, &c.dest).await;
            return internal(e);
        }
    };
    b.clone_root = std::fs::canonicalize(git::linked_root(&data_dir, sp)).ok();
    let main = main_folder(state, space, row).await;
    let all: Vec<PathBuf> = rows.iter().map(|r| PathBuf::from(&r.path)).collect();
    let real = match check(&c.dest, main.as_deref(), &all, &b) {
        Ok(r) => r,
        Err(line) => {
            delete_copy(&data_dir, sp, &c.dest).await;
            return cant(line);
        }
    };
    let taken: Vec<&str> = rows.iter().map(|r| r.id.as_str()).collect();
    let new = LinkedFolderRow {
        space_id: sp.to_string(),
        repo_key: row.key.clone(),
        id: folder_id(&name, &taken),
        path: real.to_string_lossy().into_owned(),
        added_at: Utc::now(),
        added_by: ADDED_BY.into(),
    };
    match state.db.add_linked_folder(&new).await {
        Ok(true) => tracing::info!(repo = %row.key, folder = %new.id, "dev: the person linked a copy of a git repo to a project"),
        Ok(false) => {
            delete_copy(&data_dir, sp, &c.dest).await;
            return cant(REPO_LINKED_ALREADY);
        }
        Err(e) => {
            delete_copy(&data_dir, sp, &c.dest).await;
            return internal(e);
        }
    }
    draw::answer(state, sp, &row.key, StatusCode::OK).await
}

/// `DELETE /api/spaces/:id/dev/map/linked/:folder_id?repo=<key>`: 200 `{map}` without it. Its
/// parts leave the map at once; bots stop getting it from their next turn. A copy kwant made of a
/// git repo link is deleted too (only a folder directly in `<data>/dev/<space>/linked`, and only
/// when no other project of the space links it); a person's own folder never is.
pub async fn remove(State(state): State<AppState>, headers: HeaderMap, UrlPath((id, folder)): UrlPath<(String, String)>, Query(q): Query<RepoQuery>) -> Response {
    let space = match guard(&state, &headers, &id).await {
        Ok(s) => s,
        Err(r) => return r,
    };
    let row = match draw::repo_row(&state, &space, &q).await {
        Ok(r) => r,
        Err(r) => return r,
    };
    let sp = space.as_str();
    let data_dir = state.config.data_dir.clone();
    let path = match state.db.linked_folders(sp, &row.key).await {
        Ok(rows) => rows.into_iter().find(|r| r.id == folder).map(|r| PathBuf::from(r.path)),
        Err(e) => return internal(e),
    };
    let copy = path.filter(|p| git::is_linked_clone(&data_dir, sp, p));
    let _one = match &copy {
        Some(p) => Some(git::linked_lock(p).await),
        None => None,
    };
    match state.db.remove_linked_folder(sp, &row.key, &folder).await {
        Ok(true) => tracing::info!(repo = %row.key, folder = %folder, "dev: the person unlinked a folder from a project"),
        Ok(false) => return coded(StatusCode::NOT_FOUND, "not_found", "This project has no linked folder with that id."),
        Err(e) => return internal(e),
    }
    if let Some(p) = copy {
        let still_used = state.db.linked_folders_of_space(sp).await.map_or(true, |all| all.iter().any(|r| Path::new(&r.path) == p));
        if !still_used {
            delete_copy(&data_dir, sp, &p).await;
        }
    }
    draw::answer(&state, sp, &row.key, StatusCode::OK).await
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Place {
        _tmp: tempfile::TempDir,
        root: PathBuf,
        main: PathBuf,
        b: Bounds,
    }

    /// `root/home` is the home folder, `root/home/dev/app` the project, `root/data` kwant's data
    /// (its space's work folder `root/data/workspaces`), `root/other` another space's team folder.
    fn place() -> Place {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        for d in ["home/dev/app/src", "home/dev/engine-core/src", "data/workspaces/team", "other/team", "home/.ssh"] {
            std::fs::create_dir_all(root.join(d)).unwrap();
        }
        std::fs::write(root.join("home/dev/notes.txt"), "").unwrap();
        let b = Bounds {
            home: Some(root.join("home")),
            data_dir: root.join("data"),
            own_roots: vec![root.join("data/workspaces")],
            others: vec![(root.join("other/team"), "team Ops in the space \"Work\"".into())],
            clone_root: None,
        };
        Place { main: root.join("home/dev/app"), root, b, _tmp: tmp }
    }

    #[test]
    fn a_sibling_folder_links_and_each_refusal_is_one_line() {
        let p = place();
        let at = |rel: &str| p.root.join(rel);
        let ok = check(&at("home/dev/engine-core"), Some(&p.main), &[], &p.b);
        assert_eq!(ok, Ok(at("home/dev/engine-core")));
        assert_eq!(check(&at("home/dev/app/../engine-core/./"), Some(&p.main), &[], &p.b), Ok(at("home/dev/engine-core")), "canonical");

        let no = |path: PathBuf, linked: &[PathBuf]| check(&path, Some(&p.main), linked, &p.b).unwrap_err();
        assert_eq!(no(PathBuf::from("dev/engine-core"), &[]), NOT_FULL_PATH);
        assert_eq!(no(PathBuf::new(), &[]), NOT_FULL_PATH);
        assert_eq!(no(at("home/dev/gone"), &[]), MISSING);
        assert_eq!(no(at("home/dev/notes.txt"), &[]), NOT_A_FOLDER);
        assert_eq!(no(at("home/dev/app"), &[]), IS_MAIN);
        assert_eq!(no(at("home/dev/app/src"), &[]), IN_MAIN);
        assert_eq!(no(at("home/dev"), &[]), HOLDS_MAIN);
        assert_eq!(no(at("home"), &[]), TOP_FOLDER, "the home folder");
        assert_eq!(no(p.root.clone(), &[]), TOP_FOLDER, "a folder that holds the home folder");
        assert_eq!(no(at("home/.ssh"), &[]), SECRETS);
        let core = at("home/dev/engine-core");
        assert_eq!(no(core.clone(), std::slice::from_ref(&core)), LINKED_ALREADY);
        assert_eq!(no(at("home/dev/engine-core/src"), std::slice::from_ref(&core)), IN_LINKED);
        // Outside the folder bounds: kwant's data, another space's folder
        assert_eq!(no(at("data"), &[]), KWANT_DATA);
        assert_eq!(no(at("data/workspaces"), &[]), KWANT_DATA, "the space's work folder itself");
        assert_eq!(check(&at("data/workspaces/team"), Some(&p.main), &[], &p.b), Ok(at("data/workspaces/team")), "a folder of this space's own");
        assert_eq!(no(at("other/team"), &[]), "That folder overlaps team Ops in the space \"Work\"; spaces never share a folder.");
        let full: Vec<PathBuf> = (0..MAX_LINKED).map(|n| at(&format!("x{n}"))).collect();
        assert_eq!(no(core.clone(), &full), TOO_MANY);
        assert_eq!(check(&PathBuf::from("/"), None, &[], &p.b).unwrap_err(), TOP_FOLDER);
    }

    #[cfg(unix)]
    #[test]
    fn a_shortcut_out_of_its_folder_and_system_folders_are_refused() {
        let p = place();
        let at = |rel: &str| p.root.join(rel);
        std::os::unix::fs::symlink(at("other/team"), at("home/dev/escape")).unwrap();
        std::os::unix::fs::symlink(at("home/dev/engine-core"), at("home/dev/alias")).unwrap();
        assert_eq!(check(&at("home/dev/escape"), Some(&p.main), &[], &p.b).unwrap_err(), SHORTCUT);
        assert_eq!(check(&at("home/dev/alias"), Some(&p.main), &[], &p.b), Ok(at("home/dev/engine-core")), "a shortcut within its folder links the real one");
        let b = Bounds { home: None, ..p.b.clone() };
        for sys in ["/etc", "/usr/lib", "/var"] {
            if Path::new(sys).is_dir() {
                let real = std::fs::canonicalize(sys).unwrap();
                if !in_temp(&real) {
                    assert_eq!(check(Path::new(sys), Some(&p.main), &[], &b).unwrap_err(), SYSTEM, "{sys}");
                }
            }
        }
    }

    #[test]
    fn the_sweep_tells_copies_notes_half_copies_and_links_apart() {
        let tmp = tempfile::tempdir().unwrap();
        let at = |name: &str| tmp.path().join(name);
        for d in [
            "lib-0123abcd",
            ".lib-0123abcd.part-9f8e",
            ".lib-0123abcd.old-7d6c",
            ".x.part-1-0a0b0c0d.old-ab12",
            ".x.old-ab12.part-1-0a0b0c0d",
            ".hidden",
            ".part-x",
            "..x.part-1",
            ".old-x",
            "..x.old-1",
            "..x.part-1.old-2",
            "..x.old-1.part-2",
        ] {
            std::fs::create_dir_all(at(d)).unwrap();
        }
        for f in ["lib-0123abcd.source.json", ".source.json", ".x.source.json", "notes.txt"] {
            std::fs::write(at(f), "{}").unwrap();
        }
        let kind = |name: &str| entry_kind(name, &std::fs::symlink_metadata(at(name)).unwrap());
        assert_eq!(kind("lib-0123abcd"), Entry::Copy("lib-0123abcd".into()));
        assert_eq!(kind(".lib-0123abcd.part-9f8e"), Entry::Part("lib-0123abcd".into()));
        assert_eq!(kind(".lib-0123abcd.old-7d6c"), Entry::Old("lib-0123abcd".into()));
        // Whichever marker comes last names the entry: the id before it may hold the other one.
        assert_eq!(kind(".x.part-1-0a0b0c0d.old-ab12"), Entry::Old("x.part-1-0a0b0c0d".into()));
        assert_eq!(kind(".x.old-ab12.part-1-0a0b0c0d"), Entry::Part("x.old-ab12".into()));
        assert_eq!(kind("lib-0123abcd.source.json"), Entry::Note("lib-0123abcd".into()));
        for other in [
            ".hidden",
            ".part-x",
            "..x.part-1",
            ".old-x",
            "..x.old-1",
            "..x.part-1.old-2",
            "..x.old-1.part-2",
            ".source.json",
            ".x.source.json",
            "notes.txt",
        ] {
            assert_eq!(kind(other), Entry::Other, "{other}");
        }
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(at("lib-0123abcd"), at("alias-00000000")).unwrap();
            std::os::unix::fs::symlink(at("notes.txt"), at("alias-00000000.source.json")).unwrap();
            assert_eq!(kind("alias-00000000"), Entry::Link);
            assert_eq!(kind("alias-00000000.source.json"), Entry::Link);
        }
    }

    #[test]
    fn ids_are_slugs_that_never_clash() {
        assert_eq!(folder_id("engine-core", &[]), "engine-core");
        assert_eq!(folder_id("Engine Core!", &[]), "engine-core");
        assert_eq!(folder_id("main", &[]), "main-2");
        assert_eq!(folder_id("lib", &["lib", "lib-2"]), "lib-3");
        assert_eq!(folder_id("…", &[]), "folder");
        let home = Path::new("/home/u");
        assert_eq!(shown(Path::new("/home/u/dev/x"), Some(home)), "~/dev/x");
        assert_eq!(shown(Path::new("/srv/x"), Some(home)), "/srv/x");
        assert_eq!(expand("~/dev/x", Some(home)), PathBuf::from("/home/u/dev/x"));
        assert_eq!(missing_line("~/dev/engine-core"), "Linked from ~/dev/engine-core, which isn't there any more. Bots stopped working in it.");
    }
}
