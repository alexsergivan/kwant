//! map-draw-quiet-failure: a project-map drawing whose engine dies says so on the map (`stale` is
//! `draw_failed`, which the Map tab shows with Try again) and nowhere else: its chat keeps no
//! "Couldn't finish this reply" note and Needs you gets no card with nothing to answer.
//!
//! The drawing's turn runs for real, through the fake claude CLI. It's its own binary: the harness
//! changes PATH, and dev_project_map_test holds every drawing turn.

use crate::common;

use axum::http::StatusCode;
use common::*;
use kwnt::db::{models::NewTeam, spaces::SpaceId};
use serde_json::{json, Value};
use std::path::Path;
use std::time::Duration;

fn git(dir: &Path, args: &[&str]) {
    let out = std::process::Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["-c", "user.name=Oleks", "-c", "user.email=someone@example.com", "-c", "commit.gpgsign=false"])
        .args(args)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .output()
        .unwrap();
    assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
}

#[tokio::test]
async fn a_drawing_whose_engine_dies_fails_the_map_and_leaves_no_needs_you_card() {
    let env = setup().await;
    let dir = env.tmp.path().join("app");
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(dir.join("src/main.rs"), "fn main() {}\n").unwrap();
    git(&dir, &["init", "-q", "-b", "main"]);
    git(&dir, &["add", "-A"]);
    git(&dir, &["commit", "-q", "-m", "Start"]);
    let sp = SpaceId::default_space();
    let team = NewTeam {
        name: "App".into(),
        description: None,
        icon: None,
        lead_kwant_id: env.a.clone(),
        member_kwants: vec![env.a.clone()],
        workspace_path: Some(dir.to_string_lossy().to_string()),
        repo_url: None,
    };
    let team_id = env.state.db.create_team(&sp, &team).await.unwrap().id;
    // The fake CLI's FAILTURN rides in the repo's name, which the drawing's fixed prompt quotes:
    // the CLI dies with no output, as a model that stops without an answer
    let key = "you/FAILTURN";
    env.state.db.add_dev_repo_git(sp.as_str(), key, Some(&team_id), key, None, "main", &dir.to_string_lossy(), "team").await.unwrap();
    let uri = |tail: &str| format!("/api/spaces/{}/dev/map{tail}?repo=you%2FFAILTURN", sp.as_str());

    let (status, body) = call(&env.app, "POST", &uri("/draw"), None).await;
    assert_eq!(status, StatusCode::ACCEPTED, "{body}");
    let mut map = Value::Null;
    for _ in 0..300 {
        map = call(&env.app, "GET", &uri(""), None).await.1;
        if map["map"]["stale"]["kind"] == "draw_failed" {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    // The Map tab says so, in its own words (it offers Try again on draw_failed)
    assert_eq!(map["map"]["stale"], json!({"kind": "draw_failed", "why": "The bot couldn't finish the drawing."}), "{map}");
    assert!(!invocations_with("Draw the project map for the repo \"you/FAILTURN\"").is_empty(), "the drawing's turn ran");

    // …and nowhere else: no failed-reply note in the drawing's chat, nothing waiting in Needs you
    let thread = env
        .state
        .db
        .list_threads(&env.a, true, 50)
        .await
        .unwrap()
        .into_iter()
        .find(|t| t.title.starts_with("Draw the project map"))
        .expect("the drawing's chat");
    let notes: Vec<_> = messages(&env, &thread.id)
        .await
        .into_iter()
        .filter(|m| m.meta.as_deref().is_some_and(|x| x.contains("\"turn_failed\"")) || m.text.contains("Couldn't finish this reply"))
        .map(|m| m.text)
        .collect();
    assert!(notes.is_empty(), "the map already says it failed: {notes:?}");
    let asks: Vec<_> = env.state.db.list_waiting(None).await.unwrap().into_iter().filter(|w| w.kwant_id == env.a).collect();
    assert!(asks.is_empty(), "Needs you has nothing to answer here: {asks:?}");
}
