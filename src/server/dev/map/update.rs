//! project-map-cards (brief items 2 and 3): the map follows landed changes on its own, always
//! announced, with Undo.
//!
//! - [`on_landed`]: right after a change lands, the landed card's writer's proposal (parts and
//!   arrows the diff adds or removes, [`super::cards::Proposal`]) is checked like a drawing and
//!   applied. It writes one `updates[]` entry and the card's `map_update`: `applied`, `none` (nothing
//!   to change, or no writer), or `failed` (the map's checks refused it; `stale` becomes
//!   `{"kind":"update_failed","change_id","why"}` and the last good map stays).
//! - [`undo`]: `POST /api/spaces/:id/dev/map/updates/:uid/undo?repo=<key>` marks an entry
//!   `undone` and puts back the parts and arrows from before it. Person only (a bot token gets
//!   403, like every Dev mode route).
//! - [`after_landing`]: the third landed change since the last full drawing starts an automatic
//!   redraw by the project's lead ([`super::draw::start`], `drawn.reason: "auto_redraw"`). A
//!   running drawing holds the row, so a fourth change in the meantime doesn't start a second.
//!
//! Every write is a compare-and-set on the stored map text, so an update, an Undo and a drawing
//! never overwrite each other. A redraw starts `updates[]` over.

use super::cards::Proposal;
use super::check;
use super::draw::{self, notify, parse, RepoQuery};
use super::{flags, Edge, Part, MAIN_FOLDER};
use crate::db::dev_mode::LANDED;
use crate::db::spaces::SpaceId;
use crate::drivers::events::RuntimeEvent;
use crate::server::dev::routes::{coded, guard, internal};
use crate::server::AppState;
use axum::extract::{Path as UrlPath, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use chrono::{DateTime, SecondsFormat, Utc};
use serde_json::{json, Value};

/// Landed changes since the last full drawing that start an automatic redraw.
pub const AUTO_REDRAW_AFTER: usize = 3;
/// Compare-and-set tries per write.
const TRIES: usize = 3;
/// What a failed update's card says.
pub const FAILED_LINE: &str = "Couldn't update the map after this change.";

/// What one landed change does to the map, checked against it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Change {
    pub added_parts: Vec<Part>,
    pub added_edges: Vec<Edge>,
    pub removed_parts: Vec<Part>,
    pub removed_edges: Vec<Edge>,
}

impl Change {
    pub fn is_empty(&self) -> bool {
        self.added_parts.is_empty() && self.added_edges.is_empty() && self.removed_parts.is_empty() && self.removed_edges.is_empty()
    }
}

fn same(e: &Edge, from: &str, to: &str) -> bool {
    e.from == from && e.to == to
}

/// The proposal as a change to this map: adds that are already there and removes that aren't
/// are dropped; a new part takes the next free row of its side (kwant's flags from `files` added);
/// removing a part removes its arrows too. An arrow naming no part is kept, so [`check::check`]
/// refuses the update rather than kwant guessing.
pub fn normalize(parts: &[Part], edges: &[Edge], p: &Proposal, files: &[String]) -> Change {
    let mut c = Change::default();
    let mut ids: Vec<String> = parts.iter().map(|p| p.id.clone()).collect();
    for id in &p.removed_parts {
        if let Some(part) = parts.iter().find(|q| &q.id == id) {
            if !c.removed_parts.iter().any(|q| q.id == part.id) {
                c.removed_parts.push(part.clone());
            }
        }
    }
    ids.retain(|id| !c.removed_parts.iter().any(|q| &q.id == id));
    let mut added: Vec<Part> = Vec::new();
    for part in &p.added_parts {
        let mut part = part.clone();
        part.id = part.id.trim().to_string();
        part.place = part.place.trim().to_lowercase();
        if ids.contains(&part.id) {
            continue;
        }
        let side = |q: &Part| q.place == part.place && (part.place != "inside" || q.folder_id.as_deref().unwrap_or(MAIN_FOLDER) == MAIN_FOLDER);
        let next = parts.iter().chain(&added).filter(|q| side(q)).map(|q| q.rank + 1).max().unwrap_or(0);
        (part.rank, part.order, part.folder_id) = (next, 0, None);
        ids.push(part.id.clone());
        added.push(part);
    }
    check::from_bot(&mut added);
    for part in added.iter_mut() {
        flags::merge(part, files);
    }
    c.added_parts = added;
    for e in edges {
        let gone = c.removed_parts.iter().any(|q| q.id == e.from || q.id == e.to) || p.removed_edges.iter().any(|(f, t)| same(e, f, t));
        if gone {
            c.removed_edges.push(e.clone());
        }
    }
    for e in &p.added_edges {
        let kept = edges.iter().any(|x| same(x, &e.from, &e.to)) && !c.removed_edges.iter().any(|x| same(x, &e.from, &e.to));
        if kept || c.added_edges.iter().any(|x| same(x, &e.from, &e.to)) || e.from == e.to {
            continue;
        }
        c.added_edges.push(e.clone());
    }
    c
}

/// The map's parts and arrows with `c` applied.
pub fn apply(parts: &[Part], edges: &[Edge], c: &Change) -> (Vec<Part>, Vec<Edge>) {
    let mut p: Vec<Part> = parts.iter().filter(|q| !c.removed_parts.iter().any(|r| r.id == q.id)).cloned().collect();
    p.extend(c.added_parts.iter().cloned());
    let mut e: Vec<Edge> = edges.iter().filter(|x| !c.removed_edges.iter().any(|r| same(r, &x.from, &x.to))).cloned().collect();
    e.extend(c.added_edges.iter().cloned());
    (p, e)
}

/// The map's parts and arrows from before `c`, or why that can't be: a later change built on it
/// (an arrow to a part it added, a part it removed that is back).
pub fn revert(parts: &[Part], edges: &[Edge], c: &Change) -> Result<(Vec<Part>, Vec<Edge>), String> {
    let added: Vec<&str> = c.added_parts.iter().map(|p| p.id.as_str()).collect();
    if let Some(e) = edges.iter().find(|e| (added.contains(&e.from.as_str()) || added.contains(&e.to.as_str())) && !c.added_edges.iter().any(|a| same(a, &e.from, &e.to))) {
        return Err(format!("A later update drew an arrow from {} to {}; undo that one first.", e.from, e.to));
    }
    if let Some(p) = c.removed_parts.iter().find(|p| parts.iter().any(|q| q.id == p.id)) {
        return Err(format!("The map shows {} again already.", p.name));
    }
    let mut p: Vec<Part> = parts.iter().filter(|q| !added.contains(&q.id.as_str())).cloned().collect();
    p.extend(c.removed_parts.iter().cloned());
    let mut e: Vec<Edge> = edges.iter().filter(|x| !c.added_edges.iter().any(|a| same(a, &x.from, &x.to))).cloned().collect();
    for r in &c.removed_edges {
        let ends = p.iter().any(|q| q.id == r.from) && p.iter().any(|q| q.id == r.to);
        if ends && !e.iter().any(|x| same(x, &r.from, &r.to)) {
            e.push(r.clone());
        }
    }
    Ok((p, e))
}

/// The landed card's one line: "The map now shows Tools & MCP → GitHub (changelog)." and/or
/// "It no longer shows Old cron." `before` and `after` are the map's parts around the change.
pub fn line(before: &[Part], after: &[Part], c: &Change) -> String {
    let name = |id: &str| after.iter().chain(before).find(|p| p.id == id).map_or_else(|| id.to_string(), |p| p.name.clone());
    let edge = |e: &Edge| match e.label.as_deref() {
        Some(l) => format!("{} → {} ({l})", name(&e.from), name(&e.to)),
        None => format!("{} → {}", name(&e.from), name(&e.to)),
    };
    // A new part's own arrows say it; the part is named on its own only when it has none
    let mut shows: Vec<String> = c.added_edges.iter().map(edge).collect();
    shows.extend(c.added_parts.iter().filter(|p| !c.added_edges.iter().any(|e| e.from == p.id || e.to == p.id)).map(|p| p.name.clone()));
    let mut gone: Vec<String> = c.removed_parts.iter().map(|p| p.name.clone()).collect();
    gone.extend(c.removed_edges.iter().filter(|e| !c.removed_parts.iter().any(|p| p.id == e.from || p.id == e.to)).map(edge));
    let mut out = Vec::new();
    if !shows.is_empty() {
        out.push(format!("The map now shows {}.", list(&shows)));
    }
    if !gone.is_empty() {
        out.push(format!("{} no longer shows {}.", if out.is_empty() { "The map" } else { "It" }, list(&gone)));
    }
    out.join(" ")
}

fn list(items: &[String]) -> String {
    match items {
        [] => String::new(),
        [a] => a.clone(),
        [a, b] => format!("{a} and {b}"),
        [a, b, c] => format!("{a}, {b} and {c}"),
        [a, b, rest @ ..] => format!("{a}, {b} and {} more", rest.len()),
    }
}

fn now() -> String {
    Utc::now().to_rfc3339_opts(SecondsFormat::Secs, true)
}

fn change_of(entry: &Value) -> Change {
    let take = |k: &str| entry.get(k).cloned().unwrap_or_else(|| json!([]));
    Change {
        added_parts: serde_json::from_value(take("added_parts")).unwrap_or_default(),
        added_edges: serde_json::from_value(take("added_edges")).unwrap_or_default(),
        removed_parts: serde_json::from_value(take("removed_parts")).unwrap_or_default(),
        removed_edges: serde_json::from_value(take("removed_edges")).unwrap_or_default(),
    }
}

/// The folders a checked update may name: the repo's own and the ones the map's parts are
/// already in (project-map-linked: a linked folder's parts stay until a drawing, even after the
/// folder is removed). New parts always go to the repo's own folder, see [`normalize`].
fn folders_of(parts: &[Part]) -> Vec<&str> {
    let mut out = vec![MAIN_FOLDER];
    for f in parts.iter().filter_map(|p| p.folder_id.as_deref()) {
        if !out.contains(&f) {
            out.push(f);
        }
    }
    out
}

fn parts_edges(map: &Value) -> Option<(Vec<Part>, Vec<Edge>)> {
    Some((serde_json::from_value(map["parts"].clone()).ok()?, serde_json::from_value(map["edges"].clone()).unwrap_or_default()))
}

/// What [`on_landed`] did: the card's `map_update` and the change it shows (`new_parts`,
/// `new_edges`).
#[derive(Debug, Clone, PartialEq)]
pub struct Landed {
    pub map_update: Value,
    pub change: Change,
}

fn none(change_id: &str, by_bot_id: Option<&str>) -> Landed {
    Landed { map_update: json!({"id": null, "change_id": change_id, "status": "none", "at": now(), "by_bot_id": by_bot_id, "line": null}), change: Change::default() }
}

/// Applies a landed change's proposal to the stored map of `repo_key` (see the module doc).
/// Running it again for the same change (a regenerated card) gives back the same entry.
#[allow(clippy::too_many_arguments)]
pub async fn on_landed(state: &AppState, space_id: &str, repo_key: &str, card_id: &str, change_id: &str, proposal: Option<&Proposal>, by_bot_id: Option<&str>, files: &[String]) -> Landed {
    for _ in 0..TRIES {
        let Ok(Some(row)) = state.db.project_map(space_id, repo_key).await else { return none(change_id, by_bot_id) };
        let Some(old) = row.map.clone() else { return none(change_id, by_bot_id) };
        let mut map = parse(Some(&old));
        let Some((parts, edges)) = parts_edges(&map).filter(|(p, _)| !p.is_empty()) else { return none(change_id, by_bot_id) };
        if let Some(e) = map["updates"].as_array().and_then(|u| u.iter().find(|e| e["change_id"] == change_id)) {
            return Landed { map_update: e.clone(), change: change_of(e) };
        }
        let stale = parse(row.stale.as_deref());
        if stale["kind"] == "update_failed" && stale["change_id"] == change_id {
            return failed(change_id, by_bot_id, stale["why"].as_str().unwrap_or_default());
        }
        let Some(p) = proposal else { return none(change_id, by_bot_id) };
        let change = normalize(&parts, &edges, p, files);
        if change.is_empty() {
            return none(change_id, by_bot_id);
        }
        let (new_parts, new_edges) = apply(&parts, &edges, &change);
        if let Err(why) = check::check(&new_parts, &new_edges, &folders_of(&parts)) {
            let stale = json!({"kind": "update_failed", "change_id": change_id, "why": why}).to_string();
            match state.db.fail_project_map_update(space_id, repo_key, &stale, Utc::now()).await {
                Ok(true) => notify(state, space_id, repo_key, "failed"),
                Ok(false) => {}
                Err(e) => tracing::warn!(error = %e, "dev: could not record a failed map update"),
            }
            return failed(change_id, by_bot_id, &why);
        }
        let entry = json!({
            "id": format!("mu_{}", &uuid::Uuid::new_v4().simple().to_string()[..8]),
            "change_id": change_id,
            "card_id": card_id,
            "status": "applied",
            "at": now(),
            "by_bot_id": by_bot_id,
            "added_parts": change.added_parts,
            "added_edges": change.added_edges,
            "removed_parts": change.removed_parts,
            "removed_edges": change.removed_edges,
            "undone": false,
            "undone_at": null,
            "line": line(&parts, &new_parts, &change),
        });
        map["parts"] = json!(new_parts);
        map["edges"] = json!(new_edges);
        match map["updates"].as_array_mut() {
            Some(u) => u.push(entry.clone()),
            None => map["updates"] = json!([entry.clone()]),
        }
        match state.db.swap_project_map(space_id, repo_key, &old, &map.to_string(), Utc::now()).await {
            Ok(true) => {
                notify(state, space_id, repo_key, "ready");
                return Landed { map_update: entry, change };
            }
            Ok(false) => continue,
            Err(e) => {
                tracing::warn!(error = %e, "dev: could not save a map update");
                return failed(change_id, by_bot_id, "kwant couldn't save the map.");
            }
        }
    }
    failed(change_id, by_bot_id, "The map kept changing while kwant updated it.")
}

fn failed(change_id: &str, by_bot_id: Option<&str>, why: &str) -> Landed {
    Landed {
        map_update: json!({"id": null, "change_id": change_id, "status": "failed", "at": now(), "by_bot_id": by_bot_id, "why": why, "line": FAILED_LINE}),
        change: Change::default(),
    }
}

/// After a landed card: the [`AUTO_REDRAW_AFTER`]th landed change of the repo since its last full
/// drawing starts an automatic redraw. Not while a drawing runs (the claim refuses a second),
/// and not after a drawing that failed (Redraw is then a person's press). True when it started.
pub async fn after_landing(state: &AppState, space_id: &str, repo_key: &str) -> bool {
    let Ok(Some(row)) = state.db.project_map(space_id, repo_key).await else { return false };
    if row.draw_id.is_some() || parse(row.stale.as_deref())["kind"] == "draw_failed" {
        return false;
    }
    let map = parse(row.map.as_deref());
    let Some(drawn_at) = map["drawn"]["at"].as_str().and_then(|a| DateTime::parse_from_rfc3339(a).ok()).map(|a| a.with_timezone(&Utc)) else {
        return false;
    };
    // Newest first; the cards are few between drawings, so one page is enough
    let Ok(cards) = state.db.dev_cards_in(space_id, Some(repo_key), LANDED, None, 50).await else { return false };
    let since: Vec<String> = cards
        .iter()
        .filter(|c| c.created_at > drawn_at)
        .rev()
        .map(|c| match serde_json::from_str::<crate::server::dev::facts::DevFacts>(&c.facts) {
            Ok(f) => super::cards::change_id(&f),
            Err(_) => format!("sha_{}", c.head_sha.chars().take(7).collect::<String>()),
        })
        .collect();
    if since.len() < AUTO_REDRAW_AFTER {
        return false;
    }
    let Ok(Some(repo)) = state.db.dev_repo(space_id, repo_key).await else { return false };
    match draw::start(state, &SpaceId::new(space_id), &repo, Some(since)).await {
        Ok(draw::Start::Started) => true,
        Ok(_) => false,
        Err(e) => {
            tracing::warn!(error = %e, "dev: could not start an automatic map redraw");
            false
        }
    }
}

/// `POST /api/spaces/:id/dev/map/updates/:uid/undo?repo=<key>`: 200 `{map}` with the entry
/// `undone` (again for one already undone), 404 when no entry has that id (a newer drawing
/// replaced it), 409 `in_use` when a later update built on it.
pub async fn undo(State(state): State<AppState>, headers: HeaderMap, UrlPath((id, uid)): UrlPath<(String, String)>, Query(q): Query<RepoQuery>) -> Response {
    let space = match guard(&state, &headers, &id).await {
        Ok(s) => s,
        Err(r) => return r,
    };
    let repo = match draw::repo_row(&state, &space, &q).await {
        Ok(r) => r,
        Err(r) => return r,
    };
    let (sp, key) = (space.as_str(), repo.key.as_str());
    for _ in 0..TRIES {
        let row = match state.db.project_map(sp, key).await {
            Ok(Some(r)) => r,
            Ok(None) => return gone(),
            Err(e) => return internal(e),
        };
        let Some(old) = row.map.clone() else { return gone() };
        let mut map = parse(Some(&old));
        let Some(i) = map["updates"].as_array().and_then(|u| u.iter().position(|e| e["id"] == uid.as_str())) else { return gone() };
        let entry = map["updates"][i].clone();
        if entry["undone"] == true {
            return Json(draw::body(Some(&row))).into_response();
        }
        let Some((parts, edges)) = parts_edges(&map) else { return gone() };
        let (new_parts, new_edges) = match revert(&parts, &edges, &change_of(&entry)) {
            Ok(r) => r,
            Err(why) => return coded(StatusCode::CONFLICT, "in_use", why),
        };
        if let Err(why) = check::check(&new_parts, &new_edges, &folders_of(&new_parts)) {
            return coded(StatusCode::CONFLICT, "in_use", format!("The map can't go back to before this update: {why}"));
        }
        let at = now();
        map["parts"] = json!(new_parts);
        map["edges"] = json!(new_edges);
        map["updates"][i]["undone"] = json!(true);
        map["updates"][i]["undone_at"] = json!(at);
        match state.db.swap_project_map(sp, key, &old, &map.to_string(), Utc::now()).await {
            Ok(true) => {}
            Ok(false) => continue,
            Err(e) => return internal(e),
        }
        notify(&state, sp, key, "ready");
        if let Some(card_id) = entry["card_id"].as_str() {
            mark_card(&state, sp, card_id, &uid, &at).await;
        }
        return match state.db.project_map(sp, key).await {
            Ok(r) => Json(draw::body(r.as_ref())).into_response(),
            Err(e) => internal(e),
        };
    }
    coded(StatusCode::CONFLICT, "in_use", "The map kept changing; try again.")
}

fn gone() -> Response {
    coded(StatusCode::NOT_FOUND, "not_found", "That map update isn't on the map any more; a newer drawing replaced it.")
}

/// The landed card's `touched.map_update` follows an Undo, so the card says "Map update undone."
async fn mark_card(state: &AppState, space_id: &str, card_id: &str, uid: &str, at: &str) {
    let Ok(Some(row)) = state.db.dev_card(card_id).await else { return };
    if row.space_id != space_id || row.kind != LANDED {
        return;
    }
    let Some(mut card) = row.card.as_deref().and_then(|c| serde_json::from_str::<Value>(c).ok()) else { return };
    let mu = &mut card["touched"]["map_update"];
    if mu["id"] != uid {
        return;
    }
    mu["undone"] = json!(true);
    mu["undone_at"] = json!(at);
    match state.db.set_dev_card(card_id, &row.status, Some(&card.to_string())).await {
        Ok(Some(r)) => {
            let _ = state.event_sender.send(RuntimeEvent::DevCard { space_id: r.space_id, id: r.id, kind: r.kind, status: r.status });
        }
        Ok(None) => {}
        Err(e) => tracing::warn!(error = %e, "dev: could not mark the landed card's map update undone"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::server::dev::map::cards::tests::{part, view};

    fn edge(from: &str, to: &str, label: Option<&str>) -> Edge {
        Edge { from: from.into(), to: to.into(), label: label.map(Into::into), kind: "calls".into() }
    }

    #[test]
    fn a_proposal_becomes_a_checked_change_and_undo_puts_the_map_back() {
        let v = view();
        let p = Proposal {
            added_parts: vec![part("notes", "inside", &["notes/"], 0, 0), part("risk", "inside", &[], 0, 0)],
            added_edges: vec![edge("risk", "gh", Some("posts")), edge("risk", "orders", None), edge("notes", "notes", None)],
            removed_parts: vec!["stops".into(), "nope".into()],
            removed_edges: vec![],
            disagrees: None,
        };
        let c = normalize(&v.parts, &v.edges, &p, &[]);
        assert_eq!(c.added_parts.iter().map(|p| (p.id.as_str(), p.rank, p.folder_id.as_deref())).collect::<Vec<_>>(), [("notes", 2, Some("main"))], "an id already there is not added; a new part takes the next row");
        assert_eq!(c.added_edges, [edge("risk", "gh", Some("posts"))], "an arrow already there or to itself is not added");
        assert_eq!(c.removed_parts.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(), ["stops"]);
        let (parts, edges) = apply(&v.parts, &v.edges, &c);
        check::check(&parts, &edges, &[MAIN_FOLDER]).unwrap();
        assert_eq!(line(&v.parts, &parts, &c), "The map now shows RISK → GH (posts) and NOTES. It no longer shows STOPS.");
        let (back_p, back_e) = revert(&parts, &edges, &c).unwrap();
        let mut ids: Vec<_> = back_p.iter().map(|p| p.id.clone()).collect();
        ids.sort();
        assert_eq!(ids, ["gh", "orders", "risk", "stops"]);
        assert_eq!(back_e, v.edges);

        // A later arrow to the added part blocks the Undo
        let mut later = edges.clone();
        later.push(edge("orders", "notes", None));
        assert!(revert(&parts, &later, &c).unwrap_err().contains("undo that one first"));
    }

    #[test]
    fn removing_a_part_takes_its_arrows_and_an_arrow_to_nowhere_fails_the_check() {
        let v = view();
        let c = normalize(&v.parts, &v.edges, &Proposal { removed_parts: vec!["orders".into()], ..Default::default() }, &[]);
        assert_eq!(c.removed_edges, v.edges);
        assert_eq!(line(&v.parts, &v.parts, &c), "The map no longer shows ORDERS.");
        let (parts, edges) = apply(&v.parts, &v.edges, &c);
        assert!(edges.is_empty() && parts.len() == 3);

        let c = normalize(&v.parts, &v.edges, &Proposal { added_edges: vec![edge("risk", "ghost", None)], ..Default::default() }, &[]);
        let (parts, edges) = apply(&v.parts, &v.edges, &c);
        assert!(check::check(&parts, &edges, &[MAIN_FOLDER]).unwrap_err().contains("ghost"));
        assert!(normalize(&v.parts, &v.edges, &Proposal::default(), &[]).is_empty());
    }

    #[test]
    fn a_map_with_a_linked_folders_part_still_takes_updates() {
        let mut v = view();
        let mut lib = part("engine", "inside", &["src/"], 0, 0);
        lib.folder_id = Some("engine-core".into());
        v.parts.push(lib);
        let folders = folders_of(&v.parts);
        assert_eq!(folders, [MAIN_FOLDER, "engine-core"]);
        let c = normalize(&v.parts, &v.edges, &Proposal { added_parts: vec![part("notes", "inside", &["notes/"], 0, 0)], ..Default::default() }, &[]);
        assert_eq!(c.added_parts[0].folder_id.as_deref(), Some(MAIN_FOLDER), "a new part goes to the repo's own folder");
        let (parts, edges) = apply(&v.parts, &v.edges, &c);
        check::check(&parts, &edges, &folders).unwrap();
        assert!(check::check(&parts, &edges, &[MAIN_FOLDER]).unwrap_err().contains("engine-core"), "main's folder alone refuses it");
        let (back_p, back_e) = revert(&parts, &edges, &c).unwrap();
        check::check(&back_p, &back_e, &folders_of(&back_p)).unwrap();
    }
}
