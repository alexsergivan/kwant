//! df7 framework-detect, server half (plan dev-mode/frameworks principle 5 "Detect, don't ask";
//! design §5 "This repo already uses X"): when a team's repo folder already has a Framework's
//! marker (`_bmad/` for BMad Method), Dev mode offers that Framework once, and nothing changes
//! until the person taps.
//!
//! - Markers come from the built-in Frameworks' `detect` lists (`packs/methods/<id>/method.json`),
//!   of **available** Frameworks only: a placeholder (`available: false`) is never offered. kwant
//!   default has no marker.
//! - A marker is looked for only at the root of a team folder that is a git checkout of its own
//!   ([`repo::Source::dir`]), with one `symlink_metadata` per marker: no network, no clone, no git
//!   command, never a file inside the marker. A trailing `/` wants a directory; a symlink never
//!   counts (it could point out of the repo).
//! - `GET /api/spaces/:id/dev_mode` carries `framework_offers` ([`offers_json`]).
//! - `POST /api/spaces/:id/dev/framework-offers/dismiss {repo, framework_id}` keeps "not for this
//!   repo + Framework" for the space; `POST /api/spaces/:id/dev/framework-offers/use {team_id,
//!   framework_id}` sets that team's Framework as `PUT /api/teams/:id/framework` does and returns
//!   `previous_framework_id` for Undo. Both are the person's (the auth layer's `/api/spaces/:id/dev`
//!   rule and [`super::routes::guard`] refuse a bot's token).
//!
//! Setting a team's Framework writes only the team's setting: a change already started keeps the
//! `framework_id` it started with.

use super::repo::{self, Source};
use super::routes::{coded, guard, internal};
use crate::db::spaces::SpaceId;
use crate::server::AppState;
use crate::teams::methods::{self, Method, DEFAULT_ID};
use axum::{
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;

/// Whether `marker` (a Framework's `detect` entry) is at the root of `dir`: a directory for a
/// trailing `/`, else a file. Never follows a symlink, never reads inside it, and refuses a marker
/// that isn't a plain relative path (absolute, `..`, `.`, a backslash or a colon).
pub fn marker_present(dir: &std::path::Path, marker: &str) -> bool {
    if !methods::plain_relative(marker) {
        return false;
    }
    let (path, want_dir) = match marker.strip_suffix('/') {
        Some(p) => (p, true),
        None => (marker, false),
    };
    match std::fs::symlink_metadata(dir.join(path)) {
        Ok(md) if want_dir => md.is_dir(),
        Ok(md) => md.is_file(),
        Err(_) => false,
    }
}

/// The available Frameworks whose marker is at the root of `dir`, in picker order, each with the
/// first of its markers found. kwant default and placeholders are never here.
pub fn found_in(dir: &std::path::Path) -> Vec<(&'static Method, &'static str)> {
    methods::builtin()
        .iter()
        .filter(|m| m.available && m.id != DEFAULT_ID)
        .filter_map(|m| m.detect.iter().find(|d| marker_present(dir, d)).map(|d| (m, d.as_str())))
        .collect()
}

/// One entry of `framework_offers`: a Framework found in one repo.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Offer {
    /// The repo as `repos[].key` shows it (`github.com/acme/web`, `local:<team>`).
    pub key: String,
    /// The repo as `repos[].repo` shows it (`acme/web`; a `local` folder's name).
    pub repo: String,
    /// The one coding team on the repo; `null` when two or more teams are on it ("Use it for a
    /// team?": the picker opens with no team picked).
    pub team_id: Option<String>,
    pub team: Option<String>,
    /// Every team on the repo, in team order (one id when `team_id` is set).
    pub team_ids: Vec<String>,
    pub framework_id: String,
    pub framework_name: String,
    /// The marker found, as the Framework names it (`_bmad/`).
    pub marker: String,
    /// Show the line: some team on the repo isn't on this Framework yet, and the person hasn't
    /// dismissed this repo + Framework in this space.
    pub offered: bool,
}

/// The offers for `all` (one source per team with a repo, [`repo::detect_all`]), grouped by repo
/// in first-seen order. `team_framework` gives each team's current Framework (kwant default when
/// missing); `dismissed` holds `(key, framework_id)` pairs; `found` reads one folder's markers
/// ([`found_in`]). A repo none of whose teams has a checkout is skipped: nothing is read remotely.
pub fn offers(
    all: &[Source],
    team_framework: &HashMap<String, String>,
    dismissed: &[(String, String)],
    found: impl Fn(&std::path::Path) -> Vec<(&'static Method, &'static str)>,
) -> Vec<Offer> {
    let mut keys: Vec<&str> = Vec::new();
    for s in all {
        if !keys.contains(&s.key()) {
            keys.push(s.key());
        }
    }
    let mut out = Vec::new();
    for key in keys {
        let group: Vec<&Source> = all.iter().filter(|s| s.key() == key).collect();
        let first = group[0];
        // Each team's checkout of this repo, once per folder
        let mut dirs: Vec<&std::path::Path> = Vec::new();
        for d in group.iter().filter_map(|s| s.dir.as_deref()) {
            if !dirs.contains(&d) {
                dirs.push(d);
            }
        }
        let mut hits: Vec<(&'static Method, &'static str)> = Vec::new();
        for d in dirs {
            for (m, marker) in found(d) {
                if !hits.iter().any(|(h, _)| h.id == m.id) {
                    hits.push((m, marker));
                }
            }
        }
        let api_key = first.api_key();
        let team_ids: Vec<String> = group.iter().map(|s| s.team_id.clone()).collect();
        let one = group.len() == 1;
        for (m, marker) in hits {
            let on = |id: &str| team_framework.get(id).map_or(DEFAULT_ID, String::as_str) == m.id;
            let someone_off = team_ids.iter().any(|id| !on(id));
            let gone = dismissed.iter().any(|(k, f)| k == &api_key && f == &m.id);
            out.push(Offer {
                key: api_key.clone(),
                repo: first.repo.clone(),
                team_id: one.then(|| first.team_id.clone()),
                team: one.then(|| first.team.clone()),
                team_ids: team_ids.clone(),
                framework_id: m.id.clone(),
                framework_name: m.name.clone(),
                marker: marker.to_string(),
                offered: someone_off && !gone,
            });
        }
    }
    out
}

/// The space's offers, read now: its teams' sources ([`repo::detect_all`] when `all` is `None`),
/// their Frameworks and the person's dismissals.
pub async fn current(state: &AppState, space: &SpaceId, all: Option<&[Source]>) -> Result<Vec<Offer>, crate::db::DbError> {
    let read;
    let all = match all {
        Some(a) => a,
        None => {
            read = repo::detect_all(state, space).await;
            &read
        }
    };
    let team_framework: HashMap<String, String> = state.db.team_frameworks(space).await?.into_iter().map(|(id, tf)| (id, tf.framework_id)).collect();
    let dismissed = state.db.dismissed_framework_offers(space.as_str()).await?;
    Ok(offers(all, &team_framework, &dismissed, found_in))
}

/// `framework_offers` of the Dev mode reply. A read error leaves the list empty (logged): the
/// line is an offer, never a reason for the desk to fail.
pub async fn offers_json(state: &AppState, space: &SpaceId, all: &[Source]) -> Value {
    match current(state, space, Some(all)).await {
        Ok(o) => json!(o),
        Err(e) => {
            tracing::warn!("dev: framework offers: {e}");
            json!([])
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DismissBody {
    /// The offer's `key` (or its `repo`).
    pub repo: String,
    pub framework_id: String,
}

/// The offer `repo` (a key or a repo name) and `framework_id` name, if the space has it now.
fn find<'a>(offers: &'a [Offer], repo: &str, framework_id: &str) -> Option<&'a Offer> {
    let repo = repo.trim();
    offers.iter().find(|o| o.framework_id == framework_id.trim() && (o.key.eq_ignore_ascii_case(repo) || o.repo.eq_ignore_ascii_case(repo)))
}

/// `POST /api/spaces/:id/dev/framework-offers/dismiss {repo, framework_id}` ("Keep kwant
/// default"): this repo + Framework isn't offered again in the space. 404 `not_found` when the
/// space has no such offer now. Replies `{dismissed: {key, framework_id}, framework_offers}`.
pub async fn dismiss(State(state): State<AppState>, headers: HeaderMap, Path(id): Path<String>, body: axum::body::Bytes) -> Response {
    let space = match guard(&state, &headers, &id).await {
        Ok(s) => s,
        Err(r) => return r,
    };
    let body: DismissBody = match serde_json::from_slice(&body) {
        Ok(b) => b,
        Err(e) => return coded(StatusCode::BAD_REQUEST, "bad_request", format!("Send {{\"repo\": \"<the offer's key>\", \"framework_id\": \"bmad\"}} ({e}).")),
    };
    let all = match current(&state, &space, None).await {
        Ok(o) => o,
        Err(e) => return internal(e),
    };
    let Some(offer) = find(&all, &body.repo, &body.framework_id) else {
        return coded(StatusCode::NOT_FOUND, "not_found", "There's no Framework offer for that repo now.");
    };
    let (key, framework_id) = (offer.key.clone(), offer.framework_id.clone());
    if let Err(e) = state.db.dismiss_framework_offer(space.as_str(), &key, &framework_id).await {
        return internal(e);
    }
    let after = match current(&state, &space, None).await {
        Ok(o) => o,
        Err(e) => return internal(e),
    };
    Json(json!({ "dismissed": { "key": key, "framework_id": framework_id }, "framework_offers": after })).into_response()
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UseBody {
    pub team_id: String,
    pub framework_id: String,
}

/// `POST /api/spaces/:id/dev/framework-offers/use {team_id, framework_id}` ("Use {Framework}"):
/// sets that team's Framework (its stop choice stays) and replies `{team_id, team, framework_id,
/// stop_mode, previous_framework_id, framework_offers}`; Undo is `PUT /api/teams/:id/framework
/// {framework_id: previous_framework_id}`. 404 for a team not in this space; 400 for a Framework
/// this build doesn't have or that isn't available; 409 `no_offer` when that Framework wasn't found
/// in the team's repo (this route only takes an offer; the picker sheet uses the PUT).
pub async fn use_offer(State(state): State<AppState>, headers: HeaderMap, Path(id): Path<String>, body: axum::body::Bytes) -> Response {
    let space = match guard(&state, &headers, &id).await {
        Ok(s) => s,
        Err(r) => return r,
    };
    let body: UseBody = match serde_json::from_slice(&body) {
        Ok(b) => b,
        Err(e) => return coded(StatusCode::BAD_REQUEST, "bad_request", format!("Send {{\"team_id\": \"<team>\", \"framework_id\": \"bmad\"}} ({e}).")),
    };
    let (team_id, framework_id) = (body.team_id.trim(), body.framework_id.trim());
    let team = match state.db.get_team(team_id).await {
        Ok(Some(t)) if t.space_id == space.as_str() => t,
        Ok(_) => return coded(StatusCode::NOT_FOUND, "not_found", "no such team in this space"),
        Err(e) => return internal(e),
    };
    if let Some(why) = methods::refuse_id(framework_id) {
        return coded(StatusCode::BAD_REQUEST, "bad_request", why);
    }
    let all = match current(&state, &space, None).await {
        Ok(o) => o,
        Err(e) => return internal(e),
    };
    if !all.iter().any(|o| o.framework_id == framework_id && o.team_ids.iter().any(|t| t == team_id)) {
        return coded(StatusCode::CONFLICT, "no_offer", format!("{framework_id} wasn't found in {}'s repo; change it in Settings › Dev mode.", team.name));
    }
    let previous = match state.db.set_team_framework(team_id, Some(framework_id), None).await {
        Ok(Some(p)) => p,
        Ok(None) => return coded(StatusCode::NOT_FOUND, "not_found", "no such team in this space"),
        Err(e) => return internal(e),
    };
    let now = match state.db.team_framework(team_id).await {
        Ok(Some(tf)) => tf,
        Ok(None) => return coded(StatusCode::NOT_FOUND, "not_found", "no such team in this space"),
        Err(e) => return internal(e),
    };
    let after = match current(&state, &space, None).await {
        Ok(o) => o,
        Err(e) => return internal(e),
    };
    Json(json!({
        "team_id": team.id,
        "team": team.name,
        "framework_id": now.framework_id,
        "stop_mode": now.stop_mode,
        "previous_framework_id": previous.framework_id,
        "framework_offers": after,
    }))
    .into_response()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::server::dev::repo::{detect_teams_all, TeamRef};

    fn git(dir: &std::path::Path, args: &[&str]) {
        let out = std::process::Command::new("git").arg("-C").arg(dir).args(args).env("GIT_CONFIG_NOSYSTEM", "1").output().unwrap();
        assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    }

    /// A git folder `name` under `root` with `origin` set to `remote` (none: a `local` folder).
    fn checkout(root: &std::path::Path, name: &str, remote: Option<&str>) -> std::path::PathBuf {
        let d = root.join(name);
        std::fs::create_dir_all(&d).unwrap();
        git(&d, &["init", "-q", "-b", "main"]);
        if let Some(r) = remote {
            git(&d, &["remote", "add", "origin", r]);
        }
        d
    }

    fn gh() -> Vec<String> {
        vec!["github.com".to_string()]
    }

    fn on(pairs: &[(&str, &str)]) -> HashMap<String, String> {
        pairs.iter().map(|(t, f)| (t.to_string(), f.to_string())).collect()
    }

    /// `(key, team_id, framework_id, marker, offered)` of each offer.
    fn brief(o: &[Offer]) -> Vec<(String, Option<String>, String, String, bool)> {
        o.iter().map(|o| (o.key.clone(), o.team_id.clone(), o.framework_id.clone(), o.marker.clone(), o.offered)).collect()
    }

    #[test]
    fn markers_are_plain_relative_paths_at_the_root_only() {
        let tmp = tempfile::tempdir().unwrap();
        let d = tmp.path();
        assert!(!marker_present(d, "_bmad/"), "nothing there yet");
        std::fs::write(d.join("_bmad"), "a file, not the folder").unwrap();
        assert!(!marker_present(d, "_bmad/"), "a trailing / wants a directory");
        assert!(marker_present(d, "_bmad"), "no trailing /: a file");
        std::fs::remove_file(d.join("_bmad")).unwrap();
        std::fs::create_dir(d.join("_bmad")).unwrap();
        assert!(marker_present(d, "_bmad/"));
        // Never outside the folder, never an absolute path, never `.`
        std::fs::create_dir_all(tmp.path().join("inner")).unwrap();
        let inner = tmp.path().join("inner");
        for bad in ["../_bmad/", "inner/../../_bmad/", "/tmp/", ".", "./", "C:/x/", "a\\b/", "", " "] {
            assert!(!marker_present(&inner, bad), "{bad:?}");
            assert!(!marker_present(d, bad), "{bad:?}");
        }
        // Only deeper, never above: `inner/` has no `_bmad/` of its own
        assert!(!marker_present(&inner, "_bmad/"));
    }

    #[cfg(unix)]
    #[test]
    fn a_symlinked_marker_never_counts() {
        let tmp = tempfile::tempdir().unwrap();
        let elsewhere = tmp.path().join("elsewhere");
        std::fs::create_dir_all(&elsewhere).unwrap();
        let repo = tmp.path().join("repo");
        std::fs::create_dir_all(&repo).unwrap();
        std::os::unix::fs::symlink(&elsewhere, repo.join("_bmad")).unwrap();
        assert!(!marker_present(&repo, "_bmad/"));
        assert!(found_in(&repo).is_empty());
    }

    #[test]
    fn only_available_frameworks_are_found() {
        let tmp = tempfile::tempdir().unwrap();
        let d = tmp.path();
        // Placeholders' markers stay silent (read from the built-ins: each adapter makes one live)
        let plant = |dir: &std::path::Path, marker: &str| match marker.strip_suffix('/') {
            Some(p) => std::fs::create_dir_all(dir.join(p)).unwrap(),
            None => std::fs::write(dir.join(marker), "").unwrap(),
        };
        for m in methods::builtin().iter().filter(|m| !m.available) {
            for k in &m.detect {
                plant(d, k);
            }
        }
        assert!(found_in(d).is_empty(), "{:?}", found_in(d).iter().map(|(m, _)| &m.id).collect::<Vec<_>>());
        // Every available Framework (kwant default aside) is found by each of its markers
        for m in methods::builtin().iter().filter(|m| m.available && m.id != DEFAULT_ID) {
            for k in &m.detect {
                let one = tempfile::tempdir().unwrap();
                plant(one.path(), k);
                assert!(found_in(one.path()).iter().any(|(f, at)| f.id == m.id && *at == k.as_str()), "{} {k}", m.id);
            }
        }
        std::fs::create_dir(d.join("_bmad")).unwrap();
        let got: Vec<(&str, &str)> = found_in(d).iter().map(|(m, k)| (m.id.as_str(), *k)).collect();
        assert_eq!(got, [("bmad", "_bmad/")]);
        // Every built-in marker is a plain relative path (method.json's own check, held here too)
        for m in methods::builtin() {
            for d in &m.detect {
                assert!(methods::plain_relative(d), "{} detect {d:?}", m.id);
            }
        }
    }

    #[tokio::test]
    async fn a_marker_in_a_team_folder_is_offered_until_the_team_is_on_it_or_it_is_dismissed() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let web = checkout(root, "web", Some("https://github.com/acme/web.git"));
        let plain = checkout(root, "plain", Some("https://github.com/acme/plain.git"));
        let local = checkout(root, "notes", None);
        std::fs::create_dir(web.join("_bmad")).unwrap();
        std::fs::create_dir(local.join("_bmad")).unwrap();
        let (w, p, l) = (web.to_string_lossy(), plain.to_string_lossy(), local.to_string_lossy());
        let teams = [
            TeamRef { id: "t_web", name: "Web", workspace_path: Some(&w), repo_url: None },
            TeamRef { id: "t_plain", name: "Plain", workspace_path: Some(&p), repo_url: None },
            TeamRef { id: "t_notes", name: "Notes", workspace_path: Some(&l), repo_url: None },
            // A repo link with no checkout: nothing is read remotely, so no offer
            TeamRef { id: "t_far", name: "Far", workspace_path: None, repo_url: Some("acme/far") },
        ];
        let all = detect_teams_all(&teams, root, &gh()).await;
        assert_eq!(all.len(), 4);
        assert!(all.iter().find(|s| s.team_id == "t_far").unwrap().dir.is_none());

        // Found, not found, and the local folder keyed by its team, never by its path
        let got = offers(&all, &HashMap::new(), &[], found_in);
        assert_eq!(
            brief(&got),
            [
                ("github.com/acme/web".to_string(), Some("t_web".to_string()), "bmad".to_string(), "_bmad/".to_string(), true),
                ("local:notes".to_string(), Some("t_notes".to_string()), "bmad".to_string(), "_bmad/".to_string(), true),
            ]
        );
        assert_eq!((got[0].repo.as_str(), got[0].team.as_deref(), got[0].framework_name.as_str()), ("acme/web", Some("Web"), "BMad Method"));
        assert!(!serde_json::to_string(&got).unwrap().contains(&*l), "a folder path left the server");

        // The team already on it: still listed, not offered
        let got = offers(&all, &on(&[("t_web", "bmad")]), &[], found_in);
        assert_eq!((got[0].offered, got[1].offered), (false, true));
        // Dismissed for this repo + Framework: not offered; another repo's line stays
        let got = offers(&all, &HashMap::new(), &[("github.com/acme/web".into(), "bmad".into())], found_in);
        assert_eq!((got[0].offered, got[1].offered), (false, true));
        // A dismissal of another Framework on the same repo doesn't hide it
        let got = offers(&all, &HashMap::new(), &[("github.com/acme/web".into(), "spec-kit".into())], found_in);
        assert!(got[0].offered);
    }

    #[tokio::test]
    async fn two_teams_on_one_repo_get_one_line_with_no_team() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let a = checkout(root, "a", Some("git@github.com:acme/web.git"));
        let b = checkout(root, "b", Some("https://github.com/Acme/Web"));
        // The marker is in the second team's checkout only: still found for the repo
        std::fs::create_dir(b.join("_bmad")).unwrap();
        let (sa, sb) = (a.to_string_lossy(), b.to_string_lossy());
        let teams = [
            TeamRef { id: "t_web", name: "Web", workspace_path: Some(&sa), repo_url: None },
            TeamRef { id: "t_platform", name: "Platform", workspace_path: Some(&sb), repo_url: None },
        ];
        let all = detect_teams_all(&teams, root, &gh()).await;
        let got = offers(&all, &HashMap::new(), &[], found_in);
        assert_eq!(got.len(), 1, "{got:?}");
        assert_eq!((got[0].key.as_str(), got[0].team_id.as_deref(), got[0].team.as_deref()), ("github.com/acme/web", None, None));
        assert_eq!(got[0].team_ids, ["t_web", "t_platform"]);
        assert!(got[0].offered);
        // One team moved, the other not: still offered (for the other)
        assert!(offers(&all, &on(&[("t_web", "bmad")]), &[], found_in)[0].offered);
        // Both on it: not offered
        assert!(!offers(&all, &on(&[("t_web", "bmad"), ("t_platform", "bmad")]), &[], found_in)[0].offered);
        // The deduped list keeps one source for the repo, as before
        assert_eq!(repo::dedupe(all).len(), 1);
    }

    #[test]
    fn dismiss_finds_the_offer_by_key_or_repo() {
        let o = Offer {
            key: "github.com/acme/web".into(),
            repo: "acme/web".into(),
            team_id: Some("t".into()),
            team: Some("Web".into()),
            team_ids: vec!["t".into()],
            framework_id: "bmad".into(),
            framework_name: "BMad Method".into(),
            marker: "_bmad/".into(),
            offered: true,
        };
        let list = [o];
        assert!(find(&list, "github.com/acme/web", "bmad").is_some());
        assert!(find(&list, " Acme/Web ", "bmad").is_some());
        assert!(find(&list, "acme/web", "spec-kit").is_none());
        assert!(find(&list, "acme/site", "bmad").is_none());
    }
}
