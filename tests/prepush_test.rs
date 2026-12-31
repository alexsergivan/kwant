//! B2 (0.8.0, fresh-eyes-audit.md §4): before a bot pushes its own branch in a Dev mode space,
//! kwant checks the commit and the push waits for its card. A test switched off blocks the push
//! until the person overrides the card; a clean commit goes once its card is clear. The reviewer
//! turn is another bot's fresh-eyes turn: it sees the diff, never the author's chat.
//!
//! The repo is a throwaway `git init` in a temp dir; nothing touches the network or a remote. The
//! fake claude answers the reviewer with the JSON a `REPLYTEXT:` marker in the diff carries.

mod common;

use base64::Engine;
use common::*;
use kwnt::db::dev_prepush::{BLOCKED, CHECKING, CLEAR, GRANT_MS, OVERRIDDEN, PREPUSH_FAILED, PUSHED, SUPERSEDED};
use kwnt::mcp::{ApprovalOutcome, ToolApprovalRequest, ToolApprover};
use kwnt::server::mcp_runtime::BrokerApprover;
use kwnt::drivers::events::RuntimeEvent;
use kwnt::server::dev::prepush;
use serde_json::{json, Value};
use std::path::Path;

fn git(dir: &Path, args: &[&str]) -> String {
    let out = std::process::Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["-c", "user.name=Juno (kwant bot)", "-c", "user.email=juno-bot@users.noreply.example.com", "-c", "commit.gpgsign=false"])
        .args(args)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .output()
        .unwrap();
    assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

fn commit(dir: &Path, file: &str, text: &str, message: &str) -> String {
    let path = dir.join(file);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
    git(dir, &["add", "--", file]);
    git(dir, &["commit", "-q", "-m", message]);
    git(dir, &["rev-parse", "HEAD"])
}

/// A comment line that makes the fake reviewer answer with a clean review.
fn clean_review(marker: &str) -> String {
    let reply = json!({"intent": {"asked": format!("Count widgets {marker}"), "rows": [{"state": "ok", "text": "Counts the widgets"}]}, "findings": []});
    format!("// {marker}\n// REPLYTEXT:{}\n", base64::engine::general_purpose::STANDARD.encode(reply.to_string()))
}

const TEST_FILE: &str = "tests/widget_test.rs";
const TEST_BODY: &str = "#[test]\nfn counts_widgets() {\n    assert_eq!(2 + 2, 4);\n}\n";

/// A repo on `main` with one test, as the bot's folder.
fn repo(env: &Env, name: &str) -> std::path::PathBuf {
    let folder = env.tmp.path().join("folders").join(name);
    std::fs::create_dir_all(&folder).unwrap();
    git(&folder, &["init", "-q", "-b", "main"]);
    commit(&folder, TEST_FILE, TEST_BODY, "Start with a test");
    folder
}

async fn space_of_a(env: &Env) -> String {
    env.state.db.get_kwant(&env.a).await.unwrap().unwrap().space_id
}

async fn settled(env: &Env, space: &str, branch: &str) -> kwnt::db::dev_prepush::PrepushRow {
    for _ in 0..600 {
        let rows = env.state.db.prepush_cards(space, 50).await.unwrap();
        if let Some(r) = rows.into_iter().find(|r| r.branch == branch && r.status != CHECKING) {
            return r;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    panic!("the pre-push card of {branch} never settled");
}

/// The newest card of commit `sha` once it has left `checking`.
async fn settled_sha(env: &Env, space: &str, sha: &str) -> kwnt::db::dev_prepush::PrepushRow {
    for _ in 0..600 {
        let rows = env.state.db.prepush_cards(space, 50).await.unwrap();
        if let Some(r) = rows.into_iter().find(|r| r.head_sha == sha) {
            if r.status != CHECKING {
                return r;
            }
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    panic!("the pre-push card of {sha} never settled");
}

/// The `dev_prepush` events on `rx` up to and including `(id, status)`, then any others already
/// queued. `check` saves the card and only then sends its event, so a test that saw the saved row
/// in [`settled`] waits here (at most 5 s) for the event instead of racing it (CI flake on #620,
/// Nov 14). On a timeout it returns what it saw, for the caller's assert to show.
async fn prepush_events_until(rx: &mut tokio::sync::broadcast::Receiver<RuntimeEvent>, id: &str, status: &str) -> Vec<(String, String)> {
    use tokio::sync::broadcast::error::{RecvError, TryRecvError};
    let mut seen: Vec<(String, String)> = Vec::new();
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(5);
    while !seen.iter().any(|(i, s)| i == id && s == status) {
        match tokio::time::timeout_at(deadline, rx.recv()).await {
            Ok(Ok(RuntimeEvent::DevPrepush { id, status, .. })) => seen.push((id, status)),
            Ok(Ok(_)) | Ok(Err(RecvError::Lagged(_))) => {}
            Ok(Err(RecvError::Closed)) | Err(_) => break,
        }
    }
    loop {
        match rx.try_recv() {
            Ok(RuntimeEvent::DevPrepush { id, status, .. }) => seen.push((id, status)),
            Ok(_) | Err(TryRecvError::Lagged(_)) => {}
            Err(_) => break,
        }
    }
    seen
}

#[tokio::test]
async fn a_switched_off_test_blocks_the_push_until_the_person_overrides() {
    let env = setup().await;
    let space = space_of_a(&env).await;
    let folder = repo(&env, "blocked");
    git(&folder, &["checkout", "-q", "-b", "juno-skip"]);
    let tampered = TEST_BODY.replace("#[test]\n", "#[test]\n#[ignore]\n");
    commit(&folder, "src/widgets.rs", &format!("{}pub fn count() -> u32 {{ 4 }}\n", clean_review("SKIPMARK")), "Count widgets");
    let sha = commit(&folder, TEST_FILE, &tampered, "Skip the slow test");
    let push = "git push -u origin juno-skip";

    // Dev mode off: the push isn't held and no card is made
    assert_eq!(prepush::gate(&env.state, &env.a, push, &folder).await, None);
    assert!(env.state.db.prepush_cards(&space, 50).await.unwrap().is_empty());

    env.state.db.put_dev_mode(&space, true, "demo-org/demo-app", "main", None, None).await.unwrap();
    // Not a push, or a push to a protected branch (the production floor's card asks the person)
    assert_eq!(prepush::gate(&env.state, &env.a, "git status && git log -1", &folder).await, None);
    assert_eq!(prepush::gate(&env.state, &env.a, "git push origin HEAD:main", &folder).await, None);

    let mut rx = env.state.event_sender.subscribe();
    let first = prepush::gate(&env.state, &env.a, push, &folder).await.expect("the push waits");
    assert!(first.contains("is checking this push of juno-skip") && first.contains("Nothing was pushed"), "{first}");
    let row = settled(&env, &space, "juno-skip").await;
    assert_eq!(row.status, BLOCKED, "{row:?}");
    assert_eq!(row.head_sha, sha);
    assert_eq!(row.kwant_id, env.a);
    let card: Value = serde_json::from_str(row.card.as_deref().unwrap()).unwrap();
    assert_eq!(card["kind"], "prepush");
    let blockers = card["blockers"].as_array().unwrap();
    assert_eq!(blockers.len(), 1, "only the switched-off test: {card}");
    assert_eq!((blockers[0]["source"].as_str(), blockers[0]["file"].as_str()), (Some("tamper"), Some(TEST_FILE)));
    // The reviewer is another bot, never the author, with fresh eyes
    let reviewer = card["reviewer"]["id"].as_str().expect("a reviewer").to_string();
    assert_ne!(reviewer, env.a, "{card}");
    assert_eq!(card["fresh_eyes"]["checked"], true, "{card}");
    assert_eq!(card["fresh_eyes"]["saw"], json!(["diff"]));
    assert_eq!(card["fresh_eyes"]["reviewer_kwant_id"], json!(reviewer));
    let seen = prepush_events_until(&mut rx, &row.id, BLOCKED).await;
    assert_eq!(seen, [(row.id.clone(), "checking".to_string()), (row.id.clone(), "blocked".to_string())]);

    // Still blocked: the bot is told why and how to clear it, and no new card is made
    let again = prepush::gate(&env.state, &env.a, push, &folder).await.expect("still blocked");
    assert!(again.contains("blocked this push") && again.contains(TEST_FILE) && again.contains("override"), "{again}");
    assert_eq!(env.state.db.prepush_cards(&space, 50).await.unwrap().len(), 1);

    // Only the person overrides: a bot's token can't, and a remote call without the token can't
    assert!(call_remote(&env.app, "POST", &format!("/api/dev/prepush/{}/override", row.id)).await.is_client_error());
    let (s, v) = call(&env.app, "GET", &format!("/api/spaces/{space}/dev/prepush"), None).await;
    assert_eq!(s.as_u16(), 200, "{v}");
    let api = &v["cards"][0];
    assert_eq!(api["status"], "blocked");
    assert_eq!((api["tries"].as_i64(), api["needs_you"].as_bool()), (Some(1), Some(false)), "the first try is the bot's to fix: {api}");
    assert_eq!(api["diffstat"]["files"], 2, "{api}");
    let state_of = |key: &str| api["checks"].as_array().unwrap().iter().find(|c| c["key"] == key).map(|c| c["state"].as_str().unwrap().to_string());
    let keys: Vec<&str> = api["checks"].as_array().unwrap().iter().map(|c| c["key"].as_str().unwrap()).collect();
    assert_eq!(keys, ["secrets", "pkgs", "tests", "risk", "review", "semgrep", "design", "structure"]);
    // No screen file in this push: the design check didn't run, and says so without blocking
    assert_eq!(state_of("design").as_deref(), Some("not_installed"));
    assert_eq!(card["security"]["design"]["reason"], kwnt::server::dev::design::NO_SCREENS, "{card}");
    // Rust: the structure check reads it now, but its parsers can't be fetched here (or there is no
    // node). It didn't run, says why, and doesn't block
    let why = card["security"]["structure"]["reason"].as_str().expect("a reason").to_string();
    assert_eq!(card["security"]["structure"]["state"], "not_run", "{card}");
    assert!(why == kwnt::server::dev::structure::NO_FETCH || why == kwnt::server::dev::design::NO_NODE || why.contains("too old"), "{why}");
    assert_eq!(state_of("structure").as_deref(), Some(if why == kwnt::server::dev::structure::NO_FETCH { "error" } else { "not_installed" }));
    assert_eq!(state_of("tests").as_deref(), Some("hit"));
    assert_eq!(state_of("review").as_deref(), Some("pass"));
    // gitleaks and the registry are off in tests: a check that couldn't run never shows as passed
    assert_eq!(state_of("secrets").as_deref(), Some("error"));
    assert_eq!(api["blockers"].as_array().unwrap().len(), 1);
    // The person says why, in at least 10 characters
    let url = format!("/api/dev/prepush/{}/override", row.id);
    for body in [None, Some(json!({})), Some(json!({"reason": "   too short  "}))] {
        let (s, v) = call(&env.app, "POST", &url, body).await;
        assert_eq!(s.as_u16(), 400, "{v}");
    }
    let (s, v) = call(&env.app, "POST", &url, Some(json!({"reason": "the slow test is flaky, tracked in #12"}))).await;
    assert_eq!(s.as_u16(), 200, "{v}");
    assert_eq!(v["status"], OVERRIDDEN);
    assert_eq!(v["overridden_by"], "person");
    assert_eq!(v["override"]["reason"], "the slow test is flaky, tracked in #12");
    assert_eq!(v["needs_you"], false);
    // A PR from the branch says it was pushed anyway, with the person's reason
    let anyway = prepush::pushed_anyway(&env.state, &space, Some("juno-skip")).await;
    assert_eq!(anyway[0]["reason"], "the slow test is flaky, tracked in #12", "{anyway}");
    assert_eq!((anyway[0]["head_sha"].as_str(), anyway[0]["by"].as_str()), (Some(sha.as_str()), Some("person")));
    assert_eq!(prepush::pushed_anyway(&env.state, &space, Some("juno-other")).await, json!([]));
    let (s, _) = call(&env.app, "POST", &url, Some(json!({"reason": "the slow test is flaky, tracked in #12"}))).await;
    assert_eq!(s.as_u16(), 409, "an overridden card can't be overridden again");

    // The check alone uses nothing up: a push the person then declines keeps the override
    let pass = prepush::check_command(&env.state, &env.a, push, &folder).await.expect("overridden");
    assert_eq!(pass.overrides, std::slice::from_ref(&row.id));
    assert_eq!(pass.pinned, None, "`-u` runs as written");
    let racer = prepush::check_command(&env.state, &env.a, push, &folder).await.expect("overridden");
    assert_eq!(env.state.db.prepush_card(&row.id).await.unwrap().unwrap().status, OVERRIDDEN);

    // Now the push goes, once: two parallel calls checked it, and only the first one runs
    assert_eq!(prepush::use_up(&env.state, &pass).await, None);
    let lost = prepush::use_up(&env.state, &racer).await.expect("the override is used up");
    assert!(lost.contains("was for one push") && lost.contains("Nothing was pushed"), "{lost}");
    let (_, v) = call(&env.app, "GET", &format!("/api/dev/prepush/{}", row.id), None).await;
    assert_eq!((v["status"].as_str(), v["override_used"].as_bool()), (Some(PUSHED), Some(true)), "{v}");
    assert_eq!(v["override"]["reason"], "the slow test is flaky, tracked in #12");

    // A second push of the same commit gets a blocked card again, until the person overrides again
    let again = prepush::gate(&env.state, &env.a, push, &folder).await.expect("a second push waits for the person");
    assert!(again.contains("was for one push of juno-skip") && again.contains("Nothing was pushed"), "{again}");
    let (_, v) = call(&env.app, "GET", &format!("/api/dev/prepush/{}", row.id), None).await;
    assert_eq!((v["id"].as_str(), v["status"].as_str()), (Some(row.id.as_str()), Some(BLOCKED)), "the same card: {v}");
    assert_eq!((v["override"].clone(), v["override_used"].as_bool()), (Value::Null, Some(false)), "{v}");
    assert_eq!(v["last_override"]["reason"], "the slow test is flaky, tracked in #12");
    assert!(prepush::gate(&env.state, &env.a, push, &folder).await.is_some(), "still blocked");
    let (s, v) = call(&env.app, "POST", &url, Some(json!({"reason": "one more push for the demo build"}))).await;
    assert_eq!((s.as_u16(), v["status"].as_str()), (200, Some(OVERRIDDEN)), "{v}");
    assert_eq!(prepush::gate(&env.state, &env.a, push, &folder).await, None);
    assert!(prepush::gate(&env.state, &env.a, push, &folder).await.is_some(), "and that override is one push too");

    // A new commit on the branch is a new check
    let more = commit(&folder, "src/more.rs", "pub fn more() {}\n", "More");
    assert!(prepush::gate(&env.state, &env.a, push, &folder).await.is_some(), "a new commit waits for its own card");
    let second = settled_sha(&env, &space, &more).await;
    assert_eq!((second.status.as_str(), second.tries), (BLOCKED, 1), "after an override the count starts again");
    // The bot tries again without fixing it: the second blocked try in a row needs the person
    let third_sha = commit(&folder, "src/more.rs", "pub fn more() -> u8 { 1 }\n", "More again");
    assert!(prepush::gate(&env.state, &env.a, push, &folder).await.is_some());
    let third = settled_sha(&env, &space, &third_sha).await;
    assert_eq!((third.status.as_str(), third.tries), (BLOCKED, 2));
    let (_, v) = call(&env.app, "GET", &format!("/api/dev/prepush/{}", third.id), None).await;
    assert_eq!(v["needs_you"], true, "{v}");
    // The person asks for the checks again: the card is retried and the next push starts at try 1
    assert!(call_remote(&env.app, "POST", &format!("/api/dev/prepush/{}/retry", third.id)).await.is_client_error());
    let (s, v) = call(&env.app, "POST", &format!("/api/dev/prepush/{}/retry", third.id), None).await;
    assert_eq!((s.as_u16(), v["status"].as_str()), (200, Some("retried")), "{v}");
    let (s, _) = call(&env.app, "POST", &format!("/api/dev/prepush/{}/retry", third.id), None).await;
    assert_eq!(s.as_u16(), 409, "only a blocked or failed card is checked again");
    let waits = prepush::gate(&env.state, &env.a, push, &folder).await.expect("checked again");
    assert!(waits.contains("is checking"), "{waits}");
    let fourth = settled_sha(&env, &space, &third_sha).await;
    assert_ne!(fourth.id, third.id, "a new card");
    assert_eq!((fourth.status.as_str(), fourth.tries), (BLOCKED, 1));
}

#[tokio::test]
async fn a_clean_push_goes_once_its_card_is_clear_and_the_reviewer_never_sees_the_authors_chat() {
    let env = setup().await;
    let space = space_of_a(&env).await;
    // The author talked about something private in its chat before the push
    send_direct(&env, &env.a, "Remember AUTHORCHATMARK for later", json!({})).await;
    wait_for("the author's turn", || async { !invocations_with("AUTHORCHATMARK").is_empty() }).await;

    let folder = repo(&env, "clean");
    git(&folder, &["checkout", "-q", "-b", "juno-clean"]);
    let sha = commit(&folder, "src/widgets.rs", &format!("{}pub fn count() -> u32 {{ 4 }}\n", clean_review("CLEANMARK")), "Count widgets");
    env.state.db.put_dev_mode(&space, true, "demo-org/demo-app", "main", None, None).await.unwrap();

    let push = "cd . && git push";
    assert!(prepush::gate(&env.state, &env.a, push, &folder).await.is_some(), "the first push waits for the check");
    let row = settled(&env, &space, "juno-clean").await;
    assert_eq!(row.status, CLEAR, "{row:?}");
    assert_eq!(row.head_sha, sha);
    let card: Value = serde_json::from_str(row.card.as_deref().unwrap()).unwrap();
    assert_eq!(card["blockers"], json!([]), "{card}");
    assert_eq!(card["fresh_eyes"]["checked"], true, "{card}");
    assert_eq!(prepush::gate(&env.state, &env.a, push, &folder).await, None, "a clear card lets the push go");
    assert_eq!(prepush::gate(&env.state, &env.a, push, &folder).await, None, "every time");
    // A push with a remote goes pinned to the commit kwant checked
    let pass = prepush::check_command(&env.state, &env.a, "cd . && git push origin juno-clean", &folder).await.unwrap();
    assert_eq!(pass.pinned, Some(format!("cd . && git push origin {sha}:refs/heads/juno-clean")));
    assert!(pass.overrides.is_empty());

    // The reviewer turn saw the diff and nothing of the author's chat
    let reviews = invocations_with("CLEANMARK");
    assert_eq!(reviews.len(), 1, "one reviewer turn");
    assert!(reviews[0].contains("pub fn count"), "the reviewer sees the diff");
    assert!(!reviews[0].contains("AUTHORCHATMARK"), "the reviewer never gets the author's chat: {}", reviews[0]);
    // A clear card can't be overridden (nothing to let through)
    let (s, _) = call(&env.app, "POST", &format!("/api/dev/prepush/{}/override", row.id), Some(json!({"reason": "nothing to let through here"}))).await;
    assert_eq!(s.as_u16(), 409);
    let (_, v) = call(&env.app, "GET", &format!("/api/dev/prepush/{}", row.id), None).await;
    assert!(v["checks"].as_array().unwrap().iter().filter(|c| c["key"] != "semgrep").all(|c| c["state"] != "hit"), "{v}");
    assert_eq!(v["checks"][4]["state"], "pass", "{v}");

    // Nothing new to push: a clear card with no checks and no reviewer turn
    git(&folder, &["checkout", "-q", "-b", "juno-same", "main"]);
    assert!(prepush::gate(&env.state, &env.a, "git push -u origin juno-same", &folder).await.is_some());
    let same = settled(&env, &space, "juno-same").await;
    assert_eq!(same.status, CLEAR, "{same:?}");
    let (_, v) = call(&env.app, "GET", &format!("/api/dev/prepush/{}", same.id), None).await;
    assert_eq!((v["no_change"].as_bool(), v["checks"].as_array().map(Vec::len)), (Some(true), Some(0)), "{v}");
    assert_eq!(invocations_with("CLEANMARK").len(), 1, "no reviewer turn for an empty push");
}

#[tokio::test]
async fn pushes_kwant_cant_follow_are_refused_in_dev_mode() {
    let env = setup().await;
    let space = space_of_a(&env).await;
    let folder = repo(&env, "refused");
    env.state.db.put_dev_mode(&space, true, "demo-org/demo-app", "main", None, None).await.unwrap();
    // On a work branch, so a bare push isn't the production floor's (main is protected)
    git(&folder, &["checkout", "-q", "-b", "juno-z"]);
    for cmd in [
        "git -C /tmp/elsewhere push origin x",
        "cd .. && git push origin x",
        "git --git-dir=/tmp/x/.git push origin x",
        // Ada's review of #456: `--repo` writes a branch kwant didn't pin (a matching `:` push is
        // the production floor's card in Dev mode, and refused by the parser: unit tests)
        "git push --repo=origin juno-a:juno-b",
    ] {
        let why = prepush::gate(&env.state, &env.a, cmd, &folder).await;
        assert!(why.is_some(), "{cmd}");
    }
    // A commit in the same command as the push would send a commit nobody checked
    for cmd in ["git commit -am x && git push", "git commit --amend --no-edit; git push -f", "git pull && git push", "bash -c 'git commit -m x && git push'"] {
        let why = prepush::gate(&env.state, &env.a, cmd, &folder).await.expect("refused");
        assert!(why.contains("as its own command"), "{cmd}: {why}");
    }
    // A push from a folder inside the repo but not its top is refused, not let through
    std::fs::create_dir_all(folder.join("sub")).unwrap();
    let why = prepush::gate(&env.state, &env.a, "cd sub && git push origin juno-z", &folder).await.expect("refused");
    assert!(why.contains("top folder"), "{why}");
    assert!(env.state.db.prepush_cards(&space, 50).await.unwrap().is_empty(), "nothing was checked");
}

/// The card rules in the database: one card per (space, folder, branch, commit), a verdict only
/// on a card still checking, an override only from blocked or failed, and a stuck check dropped.
#[tokio::test]
async fn the_card_store_keeps_one_card_per_commit_and_its_rules() {
    let env = setup().await;
    let db = &env.state.db;
    let sha = "a".repeat(40);
    let row = db.insert_prepush_card("spc_x", &env.a, "/f", "juno-x", &sha, CHECKING, None, false).await.unwrap().expect("made");
    assert!(row.id.starts_with("pp_"));
    assert_eq!(row.tries, 1);
    assert_eq!(db.insert_prepush_card("spc_x", &env.a, "/f", "juno-x", &sha, CHECKING, None, false).await.unwrap(), None, "one card per commit");
    assert!(db.insert_prepush_card("spc_x", &env.a, "/f", "juno-y", &sha, CHECKING, None, false).await.unwrap().is_some(), "another branch is another card");
    assert_eq!(db.override_prepush_card(&row.id, "person", "a good reason").await.unwrap(), None, "a card still checking can't be overridden");
    assert_eq!(db.retry_prepush_card(&row.id).await.unwrap(), None, "nor checked again");
    assert!(!db.drop_stuck_prepush_card(&row.id, 60_000).await.unwrap(), "a fresh check isn't stuck");

    let done = db.finish_prepush_card(&row.id, BLOCKED, "{}").await.unwrap().expect("finished");
    assert_eq!(done.status, BLOCKED);
    assert_eq!(db.finish_prepush_card(&row.id, CLEAR, "{}").await.unwrap(), None, "a verdict lands once");
    assert!(!db.drop_stuck_prepush_card(&row.id, -1).await.unwrap(), "only a checking card is dropped");
    // The next commit of a blocked branch is its next try; a retried card starts again at 1
    let b = "b".repeat(40);
    let next = db.insert_prepush_card("spc_x", &env.a, "/f", "juno-x", &b, CHECKING, None, false).await.unwrap().unwrap();
    assert_eq!(next.tries, 2, "one more try after a blocked one");
    assert!(db.insert_prepush_card("spc_x", &env.a, "/g", "juno-x", &b, CHECKING, None, false).await.unwrap().unwrap().tries == 1, "another folder counts apart in the store: the gate adds the repo's other checkouts");
    db.finish_prepush_card(&next.id, BLOCKED, "{}").await.unwrap().unwrap();
    let retried = db.retry_prepush_card(&next.id).await.unwrap().expect("retried");
    assert_eq!(retried.status, "retried");
    assert!(db.drop_retried_prepush_card(&next.id).await.unwrap());
    let fresh = db.insert_prepush_card("spc_x", &env.a, "/f", "juno-x", &b, CHECKING, None, true).await.unwrap().unwrap();
    assert_eq!(fresh.tries, 1, "the person's re-check starts again");
    assert!(!db.drop_retried_prepush_card(&fresh.id).await.unwrap(), "only a retried card is dropped");
    db.finish_prepush_card(&fresh.id, CLEAR, "{}").await.unwrap().unwrap();

    let over = db.override_prepush_card(&row.id, "person", "the slow test is flaky").await.unwrap().expect("overridden");
    assert_eq!((over.status.as_str(), over.overridden_by.as_deref()), (OVERRIDDEN, Some("person")));
    assert_eq!(over.override_reason.as_deref(), Some("the slow test is flaky"));
    assert!(over.overridden_at.is_some());

    let stuck = db.insert_prepush_card("spc_x", &env.a, "/f", "juno-z", &sha, CHECKING, None, false).await.unwrap().unwrap();
    assert!(db.drop_stuck_prepush_card(&stuck.id, -1).await.unwrap(), "a check older than the cutoff is dropped");
    assert_eq!(db.prepush_card(&stuck.id).await.unwrap(), None);
    assert_eq!(db.prepush_cards("spc_x", 50).await.unwrap().len(), 4);
}

/// Ada's review of #456, Later 6: a reviewer turn that didn't answer runs once more on its own;
/// when that fails too, the card waits for the person, saying it was tried again.
#[tokio::test]
async fn a_review_that_errored_runs_once_more_on_its_own() {
    let env = setup().await;
    let space = space_of_a(&env).await;
    let folder = repo(&env, "errored");
    git(&folder, &["checkout", "-q", "-b", "juno-err"]);
    commit(&folder, "src/widgets.rs", "// FAILTURN RETRYMARK\npub fn count() -> u32 { 4 }\n", "Count widgets");
    env.state.db.put_dev_mode(&space, true, "demo-org/demo-app", "main", None, None).await.unwrap();

    assert!(prepush::gate(&env.state, &env.a, "git push origin juno-err", &folder).await.is_some());
    let row = settled(&env, &space, "juno-err").await;
    // review-runs-elsewhere A3: a review that never answered is a check kwant couldn't run, not
    // a finding: the card fails (P7) and uses none of the bot's tries
    assert_eq!(row.status, PREPUSH_FAILED, "{row:?}");
    assert_eq!(row.tries, 1, "{row:?}");
    let card: Value = serde_json::from_str(row.card.as_deref().unwrap()).unwrap();
    assert_eq!(card["auto_retried"], true, "{card}");
    assert_eq!(card["check_couldnt_run"], true, "{card}");
    let review = card["blockers"].as_array().unwrap().iter().find(|b| b["source"] == "review").cloned().expect("the review row");
    assert_eq!((review["check_failed"].as_bool(), review["title"].as_str()), (Some(true), Some("The fresh-eyes review didn't finish")), "{card}");
    let told = prepush::deny_text(&row);
    assert!(told.contains("Nothing in your branch is wrong") && !told.contains(&row.id), "{told}");
    assert_eq!(card["review_failed"], true, "the retry reads this flag, not the blocker's source: {card}");
    let turns = invocations_with("RETRYMARK").len();
    assert!(turns >= 2, "the reviewer was asked twice: {turns}");
    let (_, v) = call(&env.app, "GET", &format!("/api/dev/prepush/{}", row.id), None).await;
    assert_eq!(v["auto_retried"], true, "{v}");
    // The card's API (Iris's #1822): no finding listed for it, one plain reason, who was tried
    assert_eq!(v["blockers"], json!([]), "{v}");
    assert_eq!((v["status"].as_str(), v["needs_you"].as_bool()), (Some(PREPUSH_FAILED), Some(true)), "{v}");
    assert_eq!(v["card"]["review_reason"], kwnt::server::dev::review::DIDNT_FINISH, "{v}");
    let tried = v["card"]["review_tried"].as_array().expect("review_tried");
    assert!(!tried.is_empty() && tried.iter().all(|t| t["ran"] == false && t["why"].is_string()), "{v}");
    // Not a third time on its own: the next push of the same commit waits for the person
    assert!(prepush::gate(&env.state, &env.a, "git push origin juno-err", &folder).await.is_some());
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    assert_eq!(invocations_with("RETRYMARK").len(), turns, "no more reviewer turns");
}

/// Dec 14, prepush-bots-fix step 4: every reviewer bot here refusing a turn with no tools (P7) is
/// retried on its own too, trying again up to 3 more times (shrunk from ~10 minutes to
/// milliseconds via `KWNT_TEST_COULDNT_RUN_WINDOW_MS`, the way `KWNT_TEST_NOW_OFFSET_SECS` moves
/// the clock: `#[cfg(test)]` alone can't reach this, since this file links the ordinary library
/// build, not the crate's own unit tests), before the push is handed to the person — not just
/// errored()'s single 5 s retry, which this case deliberately skips.
/// The reviewer here is claude calling a tool even with its tools held down (`TOOLCALL`): since
/// no-tools-unblocks (0.12.13) a CLI that only lists its tools (`TOOLSON`) runs held (L4) and
/// answers, so it is no longer a review that couldn't run anywhere.
#[tokio::test]
async fn a_review_that_couldnt_run_anywhere_is_retried_before_its_hand_off() {
    std::env::set_var(prepush::TEST_COULDNT_RUN_WINDOW_MS_ENV, "30");
    let env = setup().await;
    // setup() only repurposes the first 2 of @helpers' 3 starter bots (env.a, env.b); the
    // leftover third is still a reviewer candidate (Swarm Auditor, whole_space) and, since it
    // shares env.b's rung, goes straight to its own held run once that rung is remembered as
    // refusing — doubling the launches below. Remove it so env.b is truly the only candidate.
    let (_, kwants) = call(&env.app, "GET", "/api/kwants", None).await;
    for k in kwants.as_array().unwrap() {
        let id = k["id"].as_str().unwrap();
        if id != env.a && id != env.b {
            let (s, v) = call(&env.app, "DELETE", &format!("/api/kwants/{id}"), None).await;
            assert_eq!(s.as_u16(), 200, "{v}");
        }
    }
    let space = space_of_a(&env).await;
    let folder = repo(&env, "noreviewer");
    git(&folder, &["checkout", "-q", "-b", "juno-noreview"]);
    commit(&folder, "src/widgets.rs", "// TOOLSON TOOLCALL NORUNMARK\npub fn count() -> u32 { 4 }\n", "Count widgets");
    env.state.db.put_dev_mode(&space, true, "demo-org/demo-app", "main", None, None).await.unwrap();

    assert!(prepush::gate(&env.state, &env.a, "git push origin juno-noreview", &folder).await.is_some());
    let row = settled(&env, &space, "juno-noreview").await;
    std::env::remove_var(prepush::TEST_COULDNT_RUN_WINDOW_MS_ENV);
    assert_eq!(row.status, PREPUSH_FAILED, "{row:?}");
    assert_eq!(row.tries, 1, "a check kwant couldn't run anywhere is no try: {row:?}");
    let card: Value = serde_json::from_str(row.card.as_deref().unwrap()).unwrap();
    assert_eq!(card["review_cant_run"], true, "{card}");
    assert_eq!(card["check_couldnt_run"], true, "{card}");
    assert_eq!(card["auto_retried"], true, "{card}");
    // The one reviewer candidate here (env.b) was tried again on its own, 3 more times: each try
    // ends on its held run (L4); only the first launches it the refusing way too, as the refusal
    // is remembered (no_tools::REMEMBER_REFUSAL)
    let calls = invocations_with("NORUNMARK");
    assert_eq!(calls.iter().filter(|c| c.contains("--permission-mode\ndontAsk")).count(), 4, "{calls:?}");
    assert_eq!(calls.len(), 5, "{calls:?}");
    let (_, v) = call(&env.app, "GET", &format!("/api/dev/prepush/{}", row.id), None).await;
    assert_eq!((v["status"].as_str(), v["needs_you"].as_bool()), (Some(PREPUSH_FAILED), Some(true)), "{v}");
}

/// Dec 14, prepush-bots-fix step 3 (Oleks, angry, at a bot's card asking him to push anyway): a
/// push is a tool call inside a turn, and that turn usually ends (the bot's reply about the push
/// going "is checking") long before this check, run in the background, is done. So once the card
/// is blocked, kwant resumes the bot's own turn itself, with what to fix, in its own chat — the
/// person never has to notice or say "try again".
#[tokio::test]
async fn a_blocked_push_resumes_its_authors_turn_once_that_turn_has_ended() {
    use kwnt::server::turns::ActiveTurn;
    let env = setup().await;
    let space = space_of_a(&env).await;
    let folder = repo(&env, "resume");
    git(&folder, &["checkout", "-q", "-b", "juno-resume"]);
    let tampered = TEST_BODY.replace("#[test]\n", "#[test]\n#[ignore]\n");
    commit(&folder, "src/widgets.rs", &format!("{}pub fn count() -> u32 {{ 4 }}\n", clean_review("RESUMEMARK")), "Count widgets");
    commit(&folder, TEST_FILE, &tampered, "Skip the slow test");
    env.state.db.put_dev_mode(&space, true, "demo-org/demo-app", "main", None, None).await.unwrap();

    // The push happens as a tool call inside a turn of the author's own
    let turn_id = "turn-resume-push";
    env.state.turns.set_turn(ActiveTurn {
        turn_id: turn_id.into(),
        kwant_id: env.a.clone(),
        context_id: env.a.clone(),
        thread_id: None,
        state: "running".into(),
        since: chrono::Utc::now(),
        purpose: None,
        audit: None,
    });
    let push = "git push -u origin juno-resume";
    let first = prepush::gate(&env.state, &env.a, push, &folder).await.expect("the push waits for its card");
    assert!(first.contains("is checking"), "{first}");
    // That turn ends normally, long before the background check settles the card
    env.state.turns.end_turn(turn_id);

    let row = settled(&env, &space, "juno-resume").await;
    assert_eq!((row.status.as_str(), row.tries), (BLOCKED, 1), "{row:?}");
    let (_, v) = call(&env.app, "GET", &format!("/api/dev/prepush/{}", row.id), None).await;
    assert_eq!(v["needs_you"], false, "the first try is still the bots' own job: {v}");

    // kwant starts a new turn for the author itself, with the card's deny text
    wait_for("the author's resumed turn", || async { !invocations_with("already ended").is_empty() }).await;
    let resumed = invocations_with("already ended");
    assert_eq!(resumed.len(), 1, "{resumed:?}");
    assert!(resumed[0].contains("juno-resume") && resumed[0].contains(TEST_FILE), "the deny text, in a fresh turn: {}", resumed[0]);
}

/// The other half of the same change: a turn still running when the card settles is left alone
/// (it can still see its own card), and so is a push with no turn at all (the person's own).
#[tokio::test]
async fn a_blocked_push_leaves_a_still_running_turn_alone() {
    use kwnt::server::turns::ActiveTurn;
    let env = setup().await;
    let space = space_of_a(&env).await;
    let folder = repo(&env, "resume-running");
    git(&folder, &["checkout", "-q", "-b", "juno-resume-running"]);
    let tampered = TEST_BODY.replace("#[test]\n", "#[test]\n#[ignore]\n");
    commit(&folder, "src/widgets.rs", &format!("{}pub fn count() -> u32 {{ 4 }}\n", clean_review("RESUMERUNMARK")), "Count widgets");
    commit(&folder, TEST_FILE, &tampered, "Skip the slow test");
    env.state.db.put_dev_mode(&space, true, "demo-org/demo-app", "main", None, None).await.unwrap();

    env.state.turns.set_turn(ActiveTurn {
        turn_id: "turn-still-running".into(),
        kwant_id: env.a.clone(),
        context_id: env.a.clone(),
        thread_id: None,
        state: "running".into(),
        since: chrono::Utc::now(),
        purpose: None,
        audit: None,
    });
    assert!(prepush::gate(&env.state, &env.a, "git push -u origin juno-resume-running", &folder).await.is_some());
    settled(&env, &space, "juno-resume-running").await;
    assert!(invocations_with("already ended").is_empty(), "the turn can still see its own card, so kwant doesn't resume it");

    // A person's own push makes no turn at all: nothing to resume, and nothing errors
    let folder2 = repo(&env, "resume-none");
    git(&folder2, &["checkout", "-q", "-b", "juno-resume-none"]);
    commit(&folder2, "src/widgets.rs", &format!("{}pub fn count() -> u32 {{ 4 }}\n", clean_review("RESUMENONEMARK")), "Count widgets");
    commit(&folder2, TEST_FILE, &tampered, "Skip the slow test");
    assert!(prepush::gate(&env.state, &env.a, "git push -u origin juno-resume-none", &folder2).await.is_some());
    let row = settled(&env, &space, "juno-resume-none").await;
    assert_eq!(row.status, BLOCKED, "{row:?}");
    assert!(invocations_with("already ended").is_empty(), "still just the one resumed turn from the first test");
}

/// A push of `branch` by a turn of env.a that ends right after it, blocked on one review finding
/// titled `title` (a fake-engine marker in it runs in the turns kwant starts for the card, as they
/// carry the finding's words; the reviewer only sees it encoded). Returns the blocked card.
async fn blocked_push_of_a_turn_that_ended(env: &Env, space: &str, folder: &Path, branch: &str, title: &str) -> kwnt::db::dev_prepush::PrepushRow {
    git(folder, &["checkout", "-q", "-b", branch]);
    commit_with_finding(folder, title);
    env.state.db.put_dev_mode(space, true, "demo-org/demo-app", "main", None, None).await.unwrap();
    let turn = format!("turn-{branch}");
    env.state.turns.set_turn(a_turn(env, &turn));
    assert!(prepush::gate(&env.state, &env.a, &format!("git push -u origin {branch}"), folder).await.is_some());
    env.state.turns.end_turn(&turn);
    let row = settled(env, space, branch).await;
    assert_eq!((row.status.as_str(), row.tries), (BLOCKED, 1), "{row:?}");
    row
}

fn commit_with_finding(folder: &Path, title: &str) -> String {
    let reply = json!({"intent": {"asked": "Count widgets", "rows": [{"state": "ok", "text": "Counts the widgets"}]},
        "findings": [{"severity": "high", "title": title, "file": "src/widgets.rs", "line": 2,
                      "detail": "It always returns 4, whatever the list holds.", "fix": "Count the list."}]});
    let marker = base64::engine::general_purpose::STANDARD.encode(reply.to_string());
    commit(folder, "src/widgets.rs", &format!("// REPLYTEXT:{marker}\npub fn count() -> u32 {{ 4 }}\n"), "Count widgets")
}

fn a_turn(env: &Env, id: &str) -> kwnt::server::turns::ActiveTurn {
    kwnt::server::turns::ActiveTurn {
        turn_id: id.into(),
        kwant_id: env.a.clone(),
        context_id: env.a.clone(),
        thread_id: None,
        state: "running".into(),
        since: chrono::Utc::now(),
        purpose: None,
        audit: None,
    }
}

async fn card_from_api(env: &Env, id: &str) -> Value {
    call(&env.app, "GET", &format!("/api/dev/prepush/{id}"), None).await.1
}

/// The turns kwant started for a card of `branch`: the first says the pushing turn had already
/// ended, any other that the bot ended its turn without a new push.
fn resumes_of(branch: &str) -> (usize, usize) {
    (
        invocations_with(&format!("finished checking your push of {branch} ")).len(),
        invocations_with(&format!("You ended your turn without a new push of {branch},")).len(),
    )
}

async fn waits_for_the_person(env: &Env, id: &str) -> Value {
    wait_for("the card to wait for the person", || async { card_from_api(env, id).await["needs_you"] == true }).await;
    card_from_api(env, id).await
}

/// held-push-card-stays-current: the turn kwant resumed for a blocked push ends without a new
/// push. The card said "is fixing it · Nothing for you to do" for good, with nobody on it. kwant
/// now resumes the bot once more, and after that the card waits for the person and says why.
#[tokio::test]
async fn a_bot_that_stops_without_pushing_a_fix_is_resumed_once_more_then_its_card_waits_for_the_person() {
    let env = setup().await;
    let space = space_of_a(&env).await;
    let folder = repo(&env, "gave-up");
    let row = blocked_push_of_a_turn_that_ended(&env, &space, &folder, "juno-gave-up", "count() ignores the widgets").await;

    wait_for("the second resumed turn", || async { resumes_of("juno-gave-up").1 > 0 }).await;
    let second = invocations_with("You ended your turn without a new push of juno-gave-up,");
    assert!(second[0].contains("count() ignores the widgets"), "with what's still open: {}", second[0]);
    assert!(second[0].contains("It is the last one kwant starts for this card"), "{}", second[0]);

    let v = waits_for_the_person(&env, &row.id).await;
    assert_eq!((v["status"].as_str(), v["fixing"].as_bool(), v["stopped_without_push"].as_bool()), (Some(BLOCKED), Some(false), Some(true)), "{v}");
    assert_eq!(v["blockers"].as_array().map(Vec::len), Some(1), "the finding stays on the card: {v}");
    // Never a third turn, and the bot's same push hears whose it is now
    tokio::time::sleep(std::time::Duration::from_secs(5)).await;
    assert_eq!(resumes_of("juno-gave-up"), (1, 1));
    let again = prepush::gate(&env.state, &env.a, "git push -u origin juno-gave-up", &folder).await.expect("still held");
    assert!(again.contains("You stopped without pushing a fix for it, so kwant has handed the push to the person."), "{again}");
}

/// The same when the pushing turn was still running as its card was blocked: it is left alone, and
/// kwant looks again once it has ended without a new push.
#[tokio::test]
async fn a_turn_still_running_when_its_push_is_blocked_is_resumed_only_once_it_ended_without_a_new_push() {
    let env = setup().await;
    let space = space_of_a(&env).await;
    let folder = repo(&env, "ran-on");
    git(&folder, &["checkout", "-q", "-b", "juno-ran-on"]);
    commit_with_finding(&folder, "count() ignores the widgets");
    env.state.db.put_dev_mode(&space, true, "demo-org/demo-app", "main", None, None).await.unwrap();
    env.state.turns.set_turn(a_turn(&env, "turn-ran-on"));
    assert!(prepush::gate(&env.state, &env.a, "git push -u origin juno-ran-on", &folder).await.is_some());
    let row = settled(&env, &space, "juno-ran-on").await;
    assert_eq!(row.status, BLOCKED, "{row:?}");

    tokio::time::sleep(std::time::Duration::from_secs(5)).await;
    assert_eq!(resumes_of("juno-ran-on"), (0, 0), "a running turn is left alone");
    assert_eq!(card_from_api(&env, &row.id).await["needs_you"], false);

    env.state.turns.end_turn("turn-ran-on");
    let v = waits_for_the_person(&env, &row.id).await;
    assert_eq!(v["stopped_without_push"], true, "{v}");
    assert_eq!(resumes_of("juno-ran-on"), (0, 2), "two turns at most for one card");
}

/// The person's Stop on the resumed turn is their decision: kwant starts no other turn, and the
/// card waits for them.
#[tokio::test]
async fn a_resumed_turn_the_person_stops_isnt_started_again() {
    let env = setup().await;
    let space = space_of_a(&env).await;
    let folder = repo(&env, "stopped");
    let row = blocked_push_of_a_turn_that_ended(&env, &space, &folder, "juno-stopped", "count() ignores widgets SLEEPONCE:heldstop:25000").await;
    wait_for("the resumed turn", || async { resumes_of("juno-stopped").0 > 0 }).await;
    assert!(env.state.turns.stop(&row.id) > 0, "the resumed turn is running");

    let v = waits_for_the_person(&env, &row.id).await;
    assert_eq!(v["stopped_without_push"], true, "{v}");
    tokio::time::sleep(std::time::Duration::from_secs(5)).await;
    assert_eq!(resumes_of("juno-stopped"), (1, 0));
}

/// A new push of the branch, or the person's own choice on the card, while the resumed turn runs:
/// nothing more is started or marked for the old card.
#[tokio::test]
async fn a_new_push_or_the_persons_choice_ends_the_resumes_of_a_blocked_push() {
    let env = setup().await;
    let space = space_of_a(&env).await;
    let folder = repo(&env, "fixed");
    let fixed = blocked_push_of_a_turn_that_ended(&env, &space, &folder, "juno-fixed", "count() ignores widgets SLEEPONCE:heldfixed:8000").await;
    wait_for("the resumed turn", || async { resumes_of("juno-fixed").0 > 0 }).await;
    let sha = commit(&folder, "src/widgets.rs", &format!("{}pub fn count(w: &[u8]) -> usize {{ w.len() }}\n", clean_review("HELDFIXEDMARK")), "Count the list");
    assert!(prepush::gate(&env.state, &env.a, "git push -u origin juno-fixed", &folder).await.is_some());
    let newer = settled_sha(&env, &space, &sha).await;
    assert_eq!(newer.status, CLEAR, "{newer:?}");
    wait_for("the resumed turn's end", || async { !env.state.turns.has_job(&fixed.id) }).await;

    let folder = repo(&env, "let-go");
    let let_go = blocked_push_of_a_turn_that_ended(&env, &space, &folder, "juno-let-go", "count() ignores widgets SLEEPONCE:heldletgo:4000").await;
    wait_for("the resumed turn", || async { resumes_of("juno-let-go").0 > 0 }).await;
    env.state.db.override_prepush_card(&let_go.id, "Sam", "A demo branch").await.unwrap().expect("overridden");
    wait_for("the resumed turn's end", || async { !env.state.turns.has_job(&let_go.id) }).await;

    tokio::time::sleep(std::time::Duration::from_secs(5)).await;
    assert_eq!((resumes_of("juno-fixed"), resumes_of("juno-let-go")), ((1, 0), (1, 0)));
    for id in [&fixed.id, &let_go.id, &newer.id] {
        let v = card_from_api(&env, id).await;
        assert_ne!(v["stopped_without_push"], true, "{v}");
        assert_ne!(v["needs_you"], true, "{v}");
    }
}

/// The fix comes from another checkout of the same repo (a worktree): the old card is replaced, as
/// within one folder, instead of saying the bot is fixing it for good. The older commit pushed
/// again still brings its card back.
#[tokio::test]
async fn a_newer_push_from_another_checkout_of_the_repo_replaces_the_blocked_card() {
    let env = setup().await;
    let space = space_of_a(&env).await;
    let folder = repo(&env, "checkout-one");
    let old = blocked_push_of_a_turn_that_ended(&env, &space, &folder, "juno-two-checkouts", "count() ignores widgets SLEEPONCE:heldcheckout:8000").await;
    wait_for("the resumed turn", || async { resumes_of("juno-two-checkouts").0 > 0 }).await;

    let other = env.tmp.path().join("folders").join("checkout-two");
    git(&folder, &["worktree", "add", "-q", "--detach", other.to_str().unwrap(), "juno-two-checkouts"]);
    let sha = commit(&other, "src/widgets.rs", &format!("{}pub fn count(w: &[u8]) -> usize {{ w.len() }}\n", clean_review("HELDCHECKOUT")), "Count the list");
    let mut rx = env.state.event_sender.subscribe();
    assert!(prepush::gate(&env.state, &env.a, "git push origin HEAD:juno-two-checkouts", &other).await.is_some());
    let now = env.state.db.prepush_card(&old.id).await.unwrap().unwrap();
    assert_eq!(now.status, SUPERSEDED, "{now:?}");
    let seen = prepush_events_until(&mut rx, &old.id, SUPERSEDED).await;
    assert!(seen.contains(&(old.id.clone(), SUPERSEDED.to_string())), "open pages are told: {seen:?}");
    let newer = settled_sha(&env, &space, &sha).await;
    assert_eq!((newer.status.as_str(), now.superseded_by.as_deref()), (CLEAR, Some(newer.id.as_str())), "{newer:?}");

    wait_for("the resumed turn's end", || async { !env.state.turns.has_job(&old.id) }).await;
    tokio::time::sleep(std::time::Duration::from_secs(5)).await;
    assert_eq!(resumes_of("juno-two-checkouts"), (1, 0));
    let v = card_from_api(&env, &old.id).await;
    assert_ne!(v["stopped_without_push"], true, "{v}");
    assert_ne!(v["needs_you"], true, "{v}");

    let why = prepush::gate(&env.state, &env.a, "git push origin juno-two-checkouts", &folder).await.expect("still blocked");
    assert!(why.contains("blocked this push"), "{why}");
    assert_eq!(env.state.db.prepush_card(&old.id).await.unwrap().unwrap().status, BLOCKED);
}

/// A branch of the same name in another repo is another push: the bot is followed as usual, and
/// the card is handed over after the resumes.
#[tokio::test]
async fn a_push_of_the_same_branch_name_in_another_repo_doesnt_end_the_resumes() {
    let env = setup().await;
    let space = space_of_a(&env).await;
    let folder = repo(&env, "repo-one");
    let row = blocked_push_of_a_turn_that_ended(&env, &space, &folder, "juno-same-name", "count() ignores widgets SLEEPONCE:heldsamename:8000").await;
    wait_for("the resumed turn", || async { resumes_of("juno-same-name").0 > 0 }).await;

    let other = repo(&env, "repo-two");
    git(&other, &["checkout", "-q", "-b", "juno-same-name"]);
    let sha = commit(&other, "src/other.rs", &format!("{}pub fn other() {{}}\n", clean_review("HELDSAMENAME")), "Something else");
    assert!(prepush::gate(&env.state, &env.a, "git push origin juno-same-name", &other).await.is_some());
    assert_eq!(settled_sha(&env, &space, &sha).await.status, CLEAR);
    assert_eq!(env.state.db.prepush_card(&row.id).await.unwrap().unwrap().status, BLOCKED, "not replaced by another repo's push");

    let v = waits_for_the_person(&env, &row.id).await;
    assert_eq!(v["stopped_without_push"], true, "{v}");
    assert_eq!(resumes_of("juno-same-name"), (1, 1));
}

/// A newer push kwant can't compare with the card's folder may be the fix (a GitHub tool's write,
/// or a worktree removed since): it ends the resumes, and the card isn't marked as stopped.
#[tokio::test]
async fn a_newer_push_kwant_cant_compare_ends_the_resumes_of_a_blocked_push() {
    let env = setup().await;
    let space = space_of_a(&env).await;
    let folder = repo(&env, "by-tool");
    let by_tool = blocked_push_of_a_turn_that_ended(&env, &space, &folder, "juno-by-tool", "count() ignores widgets SLEEPONCE:heldbytool:4000").await;
    wait_for("the resumed turn", || async { resumes_of("juno-by-tool").0 > 0 }).await;
    let sha = "7".repeat(40);
    let write = env.state.db.insert_prepush_card(&space, &env.a, "mcp:github/demo-org/demo-app", "juno-by-tool", &sha, CHECKING, None, false).await;
    assert!(write.unwrap().is_some());
    wait_for("the resumed turn's end", || async { !env.state.turns.has_job(&by_tool.id) }).await;

    let main = repo(&env, "kept");
    let gone = env.tmp.path().join("folders").join("removed");
    git(&main, &["worktree", "add", "-q", "--detach", gone.to_str().unwrap()]);
    let removed = blocked_push_of_a_turn_that_ended(&env, &space, &gone, "juno-removed", "count() ignores widgets SLEEPONCE:heldremoved:8000").await;
    wait_for("the resumed turn", || async { resumes_of("juno-removed").0 > 0 }).await;
    git(&main, &["checkout", "-q", "--detach", "juno-removed"]);
    git(&main, &["worktree", "remove", "--force", gone.to_str().unwrap()]);
    let sha = commit(&main, "src/widgets.rs", &format!("{}pub fn count(w: &[u8]) -> usize {{ w.len() }}\n", clean_review("HELDREMOVED")), "Count the list");
    assert!(prepush::gate(&env.state, &env.a, "git push origin HEAD:juno-removed", &main).await.is_some());
    assert_eq!(settled_sha(&env, &space, &sha).await.status, CLEAR);
    wait_for("the resumed turn's end", || async { !env.state.turns.has_job(&removed.id) }).await;

    tokio::time::sleep(std::time::Duration::from_secs(5)).await;
    assert_eq!((resumes_of("juno-by-tool"), resumes_of("juno-removed")), ((1, 0), (1, 0)));
    for id in [&by_tool.id, &removed.id] {
        let v = card_from_api(&env, id).await;
        assert_ne!(v["stopped_without_push"], true, "{v}");
        assert_ne!(v["needs_you"], true, "{v}");
    }
}

/// Another checkout of `folder`'s repo (a worktree), at commit or branch `at`.
fn second_checkout(env: &Env, folder: &Path, name: &str, at: &str) -> std::path::PathBuf {
    let other = env.tmp.path().join("folders").join(name);
    git(folder, &["worktree", "add", "-q", "--detach", other.to_str().unwrap(), at]);
    other
}

/// A push to `branch` from `folder` with no turn behind it, blocked on one finding titled `title`.
async fn blocked_try(env: &Env, space: &str, folder: &Path, branch: &str, title: &str) -> kwnt::db::dev_prepush::PrepushRow {
    let sha = commit_with_finding(folder, title);
    assert!(prepush::gate(&env.state, &env.a, &format!("git push origin HEAD:{branch}"), folder).await.is_some());
    let row = settled_sha(env, space, &sha).await;
    assert_eq!(row.status, BLOCKED, "{row:?}");
    row
}

/// A commit whose review finds nothing, pushed to `branch` from `folder` by `kwant`: its clear card.
async fn clear_push(env: &Env, space: &str, kwant: &str, folder: &Path, branch: &str, marker: &str) -> kwnt::db::dev_prepush::PrepushRow {
    if folder.join("src/widgets.rs").exists() {
        // The finding before it is gone too
        commit(folder, "src/widgets.rs", "pub fn count(w: &[u8]) -> usize { w.len() }\n", "Count the list");
    }
    let sha = commit(folder, "src/other.rs", &format!("{}pub fn other() {{}}\n", clean_review(marker)), "Something else");
    assert!(prepush::gate(&env.state, kwant, &format!("git push origin HEAD:{branch}"), folder).await.is_some());
    let row = settled_sha(env, space, &sha).await;
    assert_eq!(row.status, CLEAR, "{row:?}");
    row
}

async fn cards_of_commit(env: &Env, space: &str, sha: &str) -> usize {
    env.state.db.prepush_cards(space, 50).await.unwrap().iter().filter(|r| r.head_sha == sha).count()
}

/// The commit of a card that waits for the person, pushed from another checkout of the repo, is
/// the same push: it gets that card, and the next commit from there counts on.
#[tokio::test]
async fn the_same_commit_from_another_checkout_keeps_the_card_that_waits_for_the_person() {
    let env = setup().await;
    let space = space_of_a(&env).await;
    env.state.db.put_dev_mode(&space, true, "demo-org/demo-app", "main", None, None).await.unwrap();
    let one = repo(&env, "same-commit-one");
    git(&one, &["checkout", "-q", "-b", "juno-same-commit"]);
    let mut fifth = None;
    for n in 1..=5 {
        let row = blocked_try(&env, &space, &one, "juno-same-commit", &format!("count() ignores widget {n}")).await;
        assert_eq!(row.tries, n, "{row:?}");
        fifth = Some(row);
    }
    let fifth = fifth.unwrap();
    assert_eq!(card_from_api(&env, &fifth.id).await["needs_you"], true);

    let two = second_checkout(&env, &one, "same-commit-two", "juno-same-commit");
    let why = prepush::gate(&env.state, &env.a, "git push origin HEAD:juno-same-commit", &two).await.expect("still held");
    assert!(why.contains(&fifth.id) && why.contains("kwant has handed the push to the person"), "{why}");
    assert_eq!(cards_of_commit(&env, &space, &fifth.head_sha).await, 1, "no second card for one commit");
    let v = card_from_api(&env, &fifth.id).await;
    assert_eq!((v["status"].as_str(), v["needs_you"].as_bool()), (Some(BLOCKED), Some(true)), "{v}");

    let sixth = blocked_try(&env, &space, &two, "juno-same-commit", "count() ignores widget 6").await;
    assert_eq!(sixth.tries, 6, "{sixth:?}");
    assert_eq!(card_from_api(&env, &sixth.id).await["needs_you"], true);
    assert_eq!(env.state.db.prepush_card(&fifth.id).await.unwrap().unwrap().superseded_by, Some(sixth.id));
}

/// A bot that pushes one branch from two checkouts in turn has five tries, not five in each.
#[tokio::test]
async fn pushes_from_two_checkouts_in_turn_reach_the_person_at_the_fifth_try() {
    let env = setup().await;
    let space = space_of_a(&env).await;
    env.state.db.put_dev_mode(&space, true, "demo-org/demo-app", "main", None, None).await.unwrap();
    let one = repo(&env, "in-turn-one");
    git(&one, &["checkout", "-q", "-b", "juno-in-turn"]);
    let two = second_checkout(&env, &one, "in-turn-two", "main");
    for n in 1..=5 {
        let folder = if n % 2 == 1 { &one } else { &two };
        let row = blocked_try(&env, &space, folder, "juno-in-turn", &format!("count() ignores widget {n}")).await;
        assert_eq!(row.tries, n, "{row:?}");
        assert_eq!(card_from_api(&env, &row.id).await["needs_you"], n == 5, "try {n}");
    }
}

/// A card handed over because its bot stopped stays handed over when its commit is pushed from
/// another checkout. Another bot that pushes it isn't told that it stopped.
#[tokio::test]
async fn the_same_commit_from_another_checkout_keeps_a_card_whose_bot_stopped() {
    let env = setup().await;
    let space = space_of_a(&env).await;
    let one = repo(&env, "stopped-one");
    let row = blocked_push_of_a_turn_that_ended(&env, &space, &one, "juno-stopped-two", "count() ignores the widgets").await;
    waits_for_the_person(&env, &row.id).await;

    let two = second_checkout(&env, &one, "stopped-two", "juno-stopped-two");
    let push = "git push origin HEAD:juno-stopped-two";
    let why = prepush::gate(&env.state, &env.a, push, &two).await.expect("still held");
    assert!(why.contains(&row.id) && why.contains("You stopped without pushing a fix for it"), "{why}");
    let why = prepush::gate(&env.state, &env.b, push, &two).await.expect("still held");
    assert!(why.contains(&row.id) && why.contains("kwant has already handed the push to the person."), "{why}");
    assert!(!why.contains("You stopped"), "{why}");

    assert_eq!(cards_of_commit(&env, &space, &row.head_sha).await, 1);
    let v = card_from_api(&env, &row.id).await;
    assert_eq!((v["status"].as_str(), v["needs_you"].as_bool(), v["stopped_without_push"].as_bool()), (Some(BLOCKED), Some(true), Some(true)), "{v}");
}

/// Two bots share a branch, each from its own checkout. The second one's push of other work says
/// nothing about the first one's card: that bot is followed as usual, and the card is handed over.
#[tokio::test]
async fn another_bots_unrelated_push_leaves_the_card_and_its_resumes_alone() {
    let env = setup().await;
    let space = space_of_a(&env).await;
    let one = repo(&env, "shared-one");
    let row = blocked_push_of_a_turn_that_ended(&env, &space, &one, "juno-shared", "count() ignores widgets SLEEPONCE:heldshared:8000").await;
    wait_for("the resumed turn", || async { resumes_of("juno-shared").0 > 0 }).await;

    let two = second_checkout(&env, &one, "shared-two", "main");
    let other = clear_push(&env, &space, &env.b, &two, "juno-shared", "HELDSHARED").await;
    assert_eq!(other.tries, 1, "the first bot's tries aren't the second one's: {other:?}");
    let now = env.state.db.prepush_card(&row.id).await.unwrap().unwrap();
    assert_eq!((now.status.as_str(), now.superseded_by.as_deref()), (BLOCKED, None), "{now:?}");

    let v = waits_for_the_person(&env, &row.id).await;
    assert_eq!(v["stopped_without_push"], true, "{v}");
    assert_eq!(resumes_of("juno-shared"), (1, 1));
}

/// Another bot's push that contains the blocked commit carries it on: it replaces the card.
#[tokio::test]
async fn another_bots_push_on_top_of_the_blocked_commit_replaces_its_card() {
    let env = setup().await;
    let space = space_of_a(&env).await;
    env.state.db.put_dev_mode(&space, true, "demo-org/demo-app", "main", None, None).await.unwrap();
    let one = repo(&env, "on-top-one");
    git(&one, &["checkout", "-q", "-b", "juno-on-top"]);
    let old = blocked_try(&env, &space, &one, "juno-on-top", "count() ignores the widgets").await;

    let two = second_checkout(&env, &one, "on-top-two", "juno-on-top");
    let newer = clear_push(&env, &space, &env.b, &two, "juno-on-top", "HELDONTOP").await;
    let now = env.state.db.prepush_card(&old.id).await.unwrap().unwrap();
    assert_eq!((now.status.as_str(), now.superseded_by), (SUPERSEDED, Some(newer.id)));
}

/// A push that comes back clear ends the count for the branch, whichever checkout it came from.
#[tokio::test]
async fn a_clear_push_from_another_checkout_starts_the_tries_again() {
    let env = setup().await;
    let space = space_of_a(&env).await;
    env.state.db.put_dev_mode(&space, true, "demo-org/demo-app", "main", None, None).await.unwrap();
    let one = repo(&env, "cleared-one");
    git(&one, &["checkout", "-q", "-b", "juno-cleared"]);
    for n in 1..=2 {
        let row = blocked_try(&env, &space, &one, "juno-cleared", &format!("count() ignores widget {n}")).await;
        assert_eq!(row.tries, n, "{row:?}");
    }
    let two = second_checkout(&env, &one, "cleared-two", "juno-cleared");
    clear_push(&env, &space, &env.a, &two, "juno-cleared", "HELDCLEARED").await;
    let next = blocked_try(&env, &space, &one, "juno-cleared", "count() ignores widget 3").await;
    assert_eq!(next.tries, 1, "{next:?}");
}

/// A card kwant couldn't check says nothing about the commit, so another checkout's push of it is
/// checked there.
#[tokio::test]
async fn a_commit_kwant_couldnt_check_is_checked_from_another_checkout() {
    let env = setup().await;
    let space = space_of_a(&env).await;
    env.state.db.put_dev_mode(&space, true, "demo-org/demo-app", "main", None, None).await.unwrap();
    let one = repo(&env, "unread-one");
    git(&one, &["checkout", "-q", "-b", "juno-unread"]);
    let sha = commit(&one, "src/widgets.rs", &format!("{}pub fn count() -> u32 {{ 4 }}\n", clean_review("HELDUNREAD")), "Count widgets");
    let key = one.canonicalize().unwrap().to_string_lossy().into_owned();
    let why = "kwant couldn't check this push: this repo's git couldn't be read";
    let card = json!({"branch": "juno-unread", "head_sha": sha, "kind": "prepush", "error": "this repo's git couldn't be read",
        "blockers": [{"file": null, "line": null, "severity": "high", "source": "kwant", "title": why}]});
    let db = &env.state.db;
    let unread = db.insert_prepush_card(&space, &env.a, &key, "juno-unread", &sha, CHECKING, None, false).await.unwrap().unwrap();
    db.finish_prepush_card(&unread.id, PREPUSH_FAILED, &card.to_string()).await.unwrap().unwrap();

    let two = second_checkout(&env, &one, "unread-two", "juno-unread");
    assert!(prepush::gate(&env.state, &env.a, "git push origin HEAD:juno-unread", &two).await.is_some(), "a new check");
    let row = settled_sha(&env, &space, &sha).await;
    assert_ne!(row.id, unread.id, "a card of its own");
    assert_eq!((row.status.as_str(), row.folder.as_str()), (CLEAR, two.canonicalize().unwrap().to_str().unwrap()), "{row:?}");
}

/// Pushing an older commit of the branch again doesn't hand the bot new tries.
#[tokio::test]
async fn an_older_commit_pushed_again_keeps_the_tries_of_the_branch() {
    let env = setup().await;
    let space = space_of_a(&env).await;
    env.state.db.put_dev_mode(&space, true, "demo-org/demo-app", "main", None, None).await.unwrap();
    let folder = repo(&env, "older-again");
    git(&folder, &["checkout", "-q", "-b", "juno-older-again"]);
    let mut first = None;
    for n in 1..=4 {
        let row = blocked_try(&env, &space, &folder, "juno-older-again", &format!("count() ignores widget {n}")).await;
        assert_eq!(row.tries, n, "{row:?}");
        first.get_or_insert(row);
    }
    let first = first.unwrap();
    git(&folder, &["reset", "-q", "--hard", &first.head_sha]);
    let why = prepush::gate(&env.state, &env.a, "git push origin HEAD:juno-older-again", &folder).await.expect("still blocked");
    assert!(why.contains(&first.id), "{why}");
    let fifth = blocked_try(&env, &space, &folder, "juno-older-again", "count() ignores widget 5").await;
    assert_eq!(fifth.tries, 5, "{fifth:?}");
    assert_eq!(card_from_api(&env, &fifth.id).await["needs_you"], true);
}

/// A check kwant couldn't run gives back only its own try, also when the cards before it were
/// replaced by newer ones.
#[tokio::test]
async fn a_check_kwant_couldnt_run_keeps_the_tries_of_replaced_cards() {
    let env = setup().await;
    let db = &env.state.db;
    let sha = |c: char| c.to_string().repeat(40);
    for (n, c) in [(1, 'a'), (2, 'b'), (3, 'c')] {
        let row = db.insert_prepush_card("spc_r", &env.a, "/f", "juno-r", &sha(c), CHECKING, None, false).await.unwrap().unwrap();
        assert_eq!(row.tries, n);
        db.finish_prepush_card(&row.id, BLOCKED, "{}").await.unwrap().unwrap();
    }
    let cant_run = db.insert_prepush_card("spc_r", &env.a, "/f", "juno-r", &sha('d'), CHECKING, None, false).await.unwrap().unwrap();
    assert_eq!(cant_run.tries, 4);
    db.finish_prepush_card(&cant_run.id, PREPUSH_FAILED, r#"{"check_couldnt_run": true}"#).await.unwrap().unwrap();
    assert_eq!(db.collapse_prepush_cards().await.unwrap(), 3, "the three before it are replaced");
    assert_eq!(db.prepush_uncount_try(&cant_run.id).await.unwrap().unwrap().tries, 3);
    let next = db.insert_prepush_card("spc_r", &env.a, "/f", "juno-r", &sha('e'), CHECKING, None, false).await.unwrap().unwrap();
    assert_eq!(next.tries, 4, "{next:?}");
}

/// A push with no bot's turn behind it (the person's own): kwant starts nothing for it and never
/// says a bot stopped.
#[tokio::test]
async fn a_persons_own_blocked_push_starts_no_turn_and_is_never_marked_as_stopped() {
    let env = setup().await;
    let space = space_of_a(&env).await;
    let folder = repo(&env, "own-push");
    git(&folder, &["checkout", "-q", "-b", "juno-own-push"]);
    commit_with_finding(&folder, "count() ignores the widgets");
    env.state.db.put_dev_mode(&space, true, "demo-org/demo-app", "main", None, None).await.unwrap();
    assert!(prepush::gate(&env.state, &env.a, "git push -u origin juno-own-push", &folder).await.is_some());
    let row = settled(&env, &space, "juno-own-push").await;
    assert_eq!(row.status, BLOCKED, "{row:?}");
    tokio::time::sleep(std::time::Duration::from_secs(5)).await;
    assert_eq!(resumes_of("juno-own-push"), (0, 0));
    assert_ne!(card_from_api(&env, &row.id).await["stopped_without_push"], true);
}

/// review-runs-elsewhere A3 (Oleks, Dec 7): a review kwant couldn't run (no reviewer here can
/// run a turn with no tools) is kwant's problem. Its card doesn't use up one of the bot's tries,
/// and the next real try counts on from the last real one.
#[tokio::test]
async fn a_check_kwant_couldnt_run_uses_none_of_the_bots_tries() {
    let env = setup().await;
    let db = &env.state.db;
    let cant_run = json!({"check_couldnt_run": true, "review_failed": true, "review_cant_run": true,
                          "blockers": [{"source": "review", "severity": "high", "title": "The fresh-eyes review couldn't run here", "check_failed": true}]}).to_string();
    let sha = |c: char| c.to_string().repeat(40);
    // The first card on the branch can't run: it is no try
    let first = db.insert_prepush_card("spc_t", &env.a, "/f", "juno-t", &sha('a'), CHECKING, None, false).await.unwrap().unwrap();
    let first = db.prepush_uncount_try(&first.id).await.unwrap().expect("there");
    assert_eq!(first.tries, 1);
    db.finish_prepush_card(&first.id, PREPUSH_FAILED, &cant_run).await.unwrap().unwrap();
    // Try 1: a real finding
    let one = db.insert_prepush_card("spc_t", &env.a, "/f", "juno-t", &sha('b'), CHECKING, None, false).await.unwrap().unwrap();
    assert_eq!(one.tries, 1, "a card kwant couldn't check isn't a try");
    db.finish_prepush_card(&one.id, BLOCKED, "{}").await.unwrap().unwrap();
    // The fix can't be reviewed: inserted as try 2, then given back
    let two = db.insert_prepush_card("spc_t", &env.a, "/f", "juno-t", &sha('c'), CHECKING, None, false).await.unwrap().unwrap();
    assert_eq!(two.tries, 2);
    let two = db.prepush_uncount_try(&two.id).await.unwrap().unwrap();
    assert_eq!(two.tries, 1, "tries unchanged");
    db.finish_prepush_card(&two.id, PREPUSH_FAILED, &cant_run).await.unwrap().unwrap();
    // The next commit is the bot's second real try, not its third
    let next = db.insert_prepush_card("spc_t", &env.a, "/f", "juno-t", &sha('d'), CHECKING, None, false).await.unwrap().unwrap();
    assert_eq!(next.tries, 2, "{next:?}");
    // An old blocked card whose review didn't finish (before this fix) still counts as it did
    db.finish_prepush_card(&next.id, BLOCKED, &json!({"review_failed": true, "blockers": [{"source": "review", "severity": "high", "title": "The fresh-eyes review didn't finish: x"}]}).to_string()).await.unwrap().unwrap();
    let after = db.insert_prepush_card("spc_t", &env.a, "/f", "juno-t", &sha('e'), CHECKING, None, false).await.unwrap().unwrap();
    assert_eq!(after.tries, 3);
}

/// Rigel's QA of #456, finding C: an override is one push, used up once, never twice.
#[tokio::test]
async fn an_override_is_used_up_by_one_push_in_the_store() {
    let env = setup().await;
    let db = &env.state.db;
    let sha = "b".repeat(40);
    let row = db.insert_prepush_card("spc_o", &env.a, "/f", "juno-o", &sha, CHECKING, None, false).await.unwrap().unwrap();
    assert!(!db.use_prepush_override(&row.id).await.unwrap(), "nothing to use while checking");
    db.finish_prepush_card(&row.id, BLOCKED, "{}").await.unwrap();
    assert!(!db.use_prepush_override(&row.id).await.unwrap(), "nor while blocked");
    assert_eq!(db.reblock_pushed_prepush_card(&row.id).await.unwrap(), None, "only a pushed card is blocked again");
    db.override_prepush_card(&row.id, "person", "a good reason here").await.unwrap().unwrap();
    assert!(db.use_prepush_override(&row.id).await.unwrap());
    assert!(!db.use_prepush_override(&row.id).await.unwrap(), "once");
    assert_eq!(db.prepush_card(&row.id).await.unwrap().unwrap().status, PUSHED);
    assert_eq!(db.override_prepush_card(&row.id, "person", "another good reason").await.unwrap(), None, "a used override isn't overridden again until blocked");
    let again = db.reblock_pushed_prepush_card(&row.id).await.unwrap().unwrap();
    assert_eq!((again.status.as_str(), again.override_reason.as_deref()), (BLOCKED, Some("a good reason here")), "the history stays");
    assert_eq!(db.prepush_overrides_on("spc_o", "juno-o", 3).await.unwrap().len(), 1);
    assert!(db.prepush_overrides_on("spc_o", "juno-p", 3).await.unwrap().is_empty());
    // Blocked again only because its one push went: the next commit's count starts again
    let next = db.insert_prepush_card("spc_o", &env.a, "/f", "juno-o", &"c".repeat(40), CHECKING, None, false).await.unwrap().unwrap();
    assert_eq!(next.tries, 1);
    db.finish_prepush_card(&next.id, BLOCKED, "{}").await.unwrap();
    let after = db.insert_prepush_card("spc_o", &env.a, "/f", "juno-o", &"d".repeat(40), CHECKING, None, false).await.unwrap().unwrap();
    assert_eq!(after.tries, 2, "a blocked card nobody overrode still counts");
}

/// A GitHub tool's write (`create_or_update_file`) to `branch`, with `files` as `(path, text)`.
fn gh_write(branch: Option<&str>, path: &str, text: &str) -> Value {
    let mut v = json!({"owner": "demo-org", "repo": "demo-app", "path": path, "content": text, "message": "Count widgets"});
    if let Some(b) = branch {
        v["branch"] = json!(b);
    }
    v
}

#[tokio::test]
async fn kwants_own_github_tools_go_through_the_pre_push_card() {
    let env = setup().await;
    let space = space_of_a(&env).await;
    let tampered = format!("{}{}", clean_review("GHWRITEMARK"), TEST_BODY.replace("#[test]\n", "#[test]\n#[ignore]\n"));
    let args = gh_write(Some("juno-gh"), TEST_FILE, &tampered);

    // Dev mode off: the write isn't held and no card is made
    assert_eq!(prepush::check_mcp(&env.state, &env.a, "github", "create_or_update_file", &args).await, Ok(prepush::Pass::default()));
    assert!(env.state.db.prepush_cards(&space, 50).await.unwrap().is_empty());
    env.state.db.put_dev_mode(&space, true, "demo-org/demo-app", "main", None, None).await.unwrap();

    // Reads, kwant's own tools and tools that name no repo aren't writes
    for (server, tool, a) in [
        ("github", "get_file_contents", json!({"owner": "demo-org", "repo": "demo-app", "path": "README.md"})),
        ("kwnt_tools", "create_or_update_file", args.clone()),
        ("files", "delete_file", json!({"path": "notes.txt"})),
    ] {
        assert_eq!(prepush::check_mcp(&env.state, &env.a, server, tool, &a).await, Ok(prepush::Pass::default()), "{tool}");
    }
    assert!(env.state.db.prepush_cards(&space, 50).await.unwrap().is_empty());
    // A write that names no branch would land on the default branch: refused without a card
    let why = prepush::check_mcp(&env.state, &env.a, "github", "create_or_update_file", &gh_write(None, "a.txt", "hi")).await.unwrap_err();
    assert!(why.contains("names no branch"), "{why}");
    // Composio's multi-execute with two writes: one call each
    let multi = json!({"tools": [
        {"tool_slug": "GITHUB_CREATE_OR_UPDATE_FILE_CONTENTS", "arguments": gh_write(Some("juno-gh"), "a.txt", "a")},
        {"tool_slug": "GITHUB_DELETE_A_FILE", "arguments": gh_write(Some("juno-gh"), "b.txt", "")},
    ]});
    let why = prepush::check_mcp(&env.state, &env.a, "composio", "COMPOSIO_MULTI_EXECUTE_TOOL", &multi).await.unwrap_err();
    assert!(why.contains("makes 2 GitHub writes"), "{why}");

    // Ada's review of #472, must-fix 2: a write to a protected branch, every merge and deleting a
    // protected branch get the production floor's card (the person decides), not a pre-push card
    use kwnt::mcp::prod_floor::FloorKind;
    let floor = |server: &str, tool: &str, a: Value| {
        let req = kwnt::mcp::ToolApprovalRequest {
            kwant_id: env.a.clone(),
            kwant_name: "A".into(),
            turn_id: "t".into(),
            tool_name: format!("mcp__{server}__{tool}"),
            server: server.into(),
            tool: tool.into(),
            arguments: a,
            builtin: None,
            smart: None,
            payment: None,
            click: None,
        };
        let db = env.state.db.clone();
        async move { kwnt::server::dev::floor::for_call(&db, &req).await.map(|(f, _)| f.kind) }
    };
    for (server, tool, a, want) in [
        ("github", "create_or_update_file", gh_write(Some("main"), "a.txt", "a"), FloorKind::PushMain),
        ("github", "push_files", json!({"owner": "demo-org", "repo": "demo-app", "branch": "release/1.0", "message": "m", "files": [{"path": "a", "content": "b"}]}), FloorKind::PushMain),
        ("composio", "GITHUB_MERGE_A_PULL_REQUEST", json!({"owner": "demo-org", "repo": "demo-app", "pull_number": 7}), FloorKind::PushMain),
        ("github", "merge_pull_request", json!({"owner": "demo-org", "repo": "demo-app", "pull_number": 7}), FloorKind::PushMain),
        ("github", "delete_branch", json!({"owner": "demo-org", "repo": "demo-app", "branch": "main"}), FloorKind::DeleteRef),
    ] {
        assert_eq!(floor(server, tool, a.clone()).await, Some(want), "{tool}");
        assert_eq!(prepush::check_mcp(&env.state, &env.a, server, tool, &a).await, Ok(prepush::Pass::default()), "{tool}: the floor's card asks instead");
    }
    // A card about something else in the call leaves the write to the check
    let beside = json!({"tools": [
        {"tool_slug": "GITHUB_CREATE_OR_UPDATE_FILE_CONTENTS", "arguments": gh_write(None, "a.txt", "a")},
        {"tool_slug": "GITHUB_MERGE_A_PULL_REQUEST", "arguments": {"owner": "demo-org", "repo": "demo-app", "pull_number": 7}},
    ]});
    assert_eq!(floor("composio", "COMPOSIO_MULTI_EXECUTE_TOOL", beside.clone()).await, Some(FloorKind::PushMain));
    let why = prepush::check_mcp(&env.state, &env.a, "composio", "COMPOSIO_MULTI_EXECUTE_TOOL", &beside).await.unwrap_err();
    assert!(why.contains("names no branch"), "{why}");
    // A bot's own branch: no floor, and the write gets the pre-push card (below); a delete of it
    // and creating a branch ask nothing
    assert_eq!(floor("github", "create_or_update_file", args.clone()).await, None);
    assert_eq!(floor("github", "delete_branch", json!({"owner": "demo-org", "repo": "demo-app", "branch": "juno-x"})).await, None);
    assert_eq!(floor("github", "create_branch", json!({"owner": "demo-org", "repo": "demo-app", "branch": "juno-x"})).await, None);
    assert!(env.state.db.prepush_cards(&space, 50).await.unwrap().is_empty(), "no pre-push card for any of these");

    // The write waits for its card, which the switched-off test blocks
    let first = prepush::check_mcp(&env.state, &env.a, "github", "create_or_update_file", &args).await.unwrap_err();
    assert!(first.contains("is checking this push of juno-gh") && first.contains("GitHub tool's write"), "{first}");
    let row = settled(&env, &space, "juno-gh").await;
    assert_eq!(row.status, BLOCKED, "{row:?}");
    assert_eq!(row.folder, "mcp:github/demo-org/demo-app");
    assert_eq!(row.head_sha, prepush::write_id("create_or_update_file", &args));
    let card: Value = serde_json::from_str(row.card.as_deref().unwrap()).unwrap();
    assert_eq!(card["mcp"], json!({"owner": "demo-org", "repo": "demo-app"}), "{card}");
    assert_eq!(card["blockers"].as_array().unwrap().iter().map(|b| b["source"].as_str().unwrap()).collect::<Vec<_>>(), ["tamper"], "{card}");
    assert_eq!(card["fresh_eyes"]["checked"], true, "{card}");
    assert_eq!(card["security"]["semgrep"]["state"], "not_run", "{card}");
    let reviews = invocations_with("GHWRITEMARK");
    assert_eq!(reviews.len(), 1, "one reviewer turn");
    assert!(reviews[0].contains("counts_widgets"), "the reviewer sees what the tool sends");
    // Still blocked, and the same card
    assert!(prepush::check_mcp(&env.state, &env.a, "github", "create_or_update_file", &args).await.unwrap_err().contains("blocked this push"));
    // A different write is a different card
    assert_eq!(env.state.db.prepush_cards(&space, 50).await.unwrap().len(), 1);

    // claude asks kwant's permission prompt before calling the GitHub server itself: denied there
    let mut github = kwnt::db::models::McpServer {
        id: "id-github".into(),
        name: "github".into(),
        transport: "stdio".into(),
        command: Some("/usr/bin/true".into()),
        args: vec![],
        url: None,
        env: Default::default(),
        headers: Default::default(),
        enabled: true,
        timeout_secs: 10,
        created_at: None,
    };
    github.enabled = true;
    let ctx = kwnt::mcp::McpTurnContext {
        servers: vec![github],
        approver: std::sync::Arc::new(kwnt::mcp::FixedApprover(true)),
        config_dir: env.tmp.path().join("mcp-gh"),
        permission_url: None,
        gateway: None,
        max_tool_iterations: 8,
        approvals: kwnt::mcp::Approvals::Ask,
        records: Default::default(),
        kwnt_only: false,
        media: None,
        sign_ins: None,
    };
    let session = kwnt::server::mcp_runtime::PermissionSession::new(env.a.clone(), "A".into(), "gh-turn".into(), ctx, None);
    env.state.mcp_sessions.lock().await.insert("gh-tok".into(), session);
    let ask = |input: &Value| json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call",
        "params": {"name": "approve", "arguments": {"tool_name": "mcp__github__create_or_update_file", "input": input, "tool_use_id": "tu_gh"}}});
    let decision = |v: &Value| -> Value { serde_json::from_str(v["result"]["content"][0]["text"].as_str().unwrap()).unwrap() };
    let (s, v) = call(&env.app, "POST", "/api/mcp/permission/gh-tok", Some(ask(&args))).await;
    assert_eq!(s.as_u16(), 200, "{v}");
    let d = decision(&v);
    assert_eq!(d["behavior"], "deny", "{d}");
    assert!(d["message"].as_str().unwrap().contains("blocked this push"), "{d}");

    // The person overrides: exactly one call goes, through the turn's approver
    let (s, v) = call(&env.app, "POST", &format!("/api/dev/prepush/{}/override", row.id), Some(json!({"reason": "the test is flaky on CI, fixing next"}))).await;
    assert_eq!((s.as_u16(), v["status"].as_str()), (200, Some(OVERRIDDEN)), "{v}");
    let approver = kwnt::server::mcp_runtime::PrepushApprover { inner: std::sync::Arc::new(kwnt::mcp::FixedApprover(true)), state: env.state.clone() };
    use kwnt::mcp::ToolApprover;
    let req = kwnt::mcp::ToolApprovalRequest {
        kwant_id: env.a.clone(),
        kwant_name: "A".into(),
        turn_id: "gh-turn".into(),
        tool_name: "mcp__github__create_or_update_file".into(),
        server: "github".into(),
        tool: "create_or_update_file".into(),
        arguments: args.clone(),
        builtin: None,
        smart: None,
        payment: None,
        click: None,
    };
    let pass = approver.prepush_gate(&req).await.expect("the override lets it go");
    assert_eq!(pass.overrides, std::slice::from_ref(&row.id));
    // 0.9.7: the override is also the person's approval of that one write
    let grant = pass.grant.clone().expect("the override's grant");
    assert_eq!((grant.kind.as_str(), grant.pressed_card_id.as_str(), grant.card_id.as_str()), ("override", row.id.as_str(), row.id.as_str()));
    assert_eq!(approver.decide_granted(req.clone(), &grant).await, kwnt::mcp::ApprovalOutcome::Allowed);
    assert_eq!(approver.prepush_use(&pass.overrides).await, None);
    assert_eq!(env.state.db.prepush_card(&row.id).await.unwrap().unwrap().status, PUSHED);
    // The same write again waits for the person again, on the permission prompt too
    let d = decision(&call(&env.app, "POST", "/api/mcp/permission/gh-tok", Some(ask(&args))).await.1);
    assert_eq!(d["behavior"], "deny", "{d}");
    assert!(d["message"].as_str().unwrap().contains("was for one push"), "{d}");
    assert_eq!(env.state.db.prepush_card(&row.id).await.unwrap().unwrap().status, BLOCKED);
    // The reason goes with the PR's review
    let anyway = prepush::pushed_anyway(&env.state, &space, Some("juno-gh")).await;
    assert_eq!(anyway[0]["reason"], "the test is flaky on CI, fixing next", "{anyway}");
}

/// Ada's review of #472, must-fix 1: a push of a tag isn't pinned (that would make a branch of
/// that name); it runs as written, gated by the card of the tag's commit. A branch push still pins.
#[tokio::test]
async fn a_tag_push_runs_as_written_and_a_branch_push_is_pinned() {
    let env = setup().await;
    let space = space_of_a(&env).await;
    let folder = repo(&env, "tagged");
    git(&folder, &["checkout", "-q", "-b", "juno-tag"]);
    let sha = commit(&folder, "src/widgets.rs", &format!("{}pub fn count() -> u32 {{ 4 }}\n", clean_review("TAGMARK")), "Count widgets");
    git(&folder, &["tag", "checkpoint"]);
    env.state.db.put_dev_mode(&space, true, "demo-org/demo-app", "main", None, None).await.unwrap();

    // The tag: its commit gets a card, and once clear the push goes as written
    assert!(prepush::check_command(&env.state, &env.a, "git push origin checkpoint", &folder).await.is_err(), "waits for its card");
    let row = settled(&env, &space, "checkpoint").await;
    assert_eq!((row.status.as_str(), row.head_sha.as_str()), (CLEAR, sha.as_str()), "{row:?}");
    let pass = prepush::check_command(&env.state, &env.a, "git push origin checkpoint", &folder).await.unwrap();
    assert_eq!(pass.pinned, None, "a tag is never pinned into refs/heads/checkpoint");
    // The branch with the same commit: pinned to it
    assert!(prepush::check_command(&env.state, &env.a, "git push origin juno-tag", &folder).await.is_err(), "waits for its card");
    settled(&env, &space, "juno-tag").await;
    for cmd in ["git push origin juno-tag", "git push origin HEAD:juno-tag"] {
        let pass = prepush::check_command(&env.state, &env.a, cmd, &folder).await.unwrap();
        assert_eq!(pass.pinned, Some(format!("git push origin {sha}:refs/heads/juno-tag")), "{cmd}");
    }
    // A branch that shares its name with a tag is ambiguous to git: run as written
    git(&folder, &["tag", "juno-tag"]);
    let pass = prepush::check_command(&env.state, &env.a, "git push origin juno-tag", &folder).await.unwrap();
    assert_eq!(pass.pinned, None);
}

/// Ada's review of #472, must-fix 3: the reviewer's own high finding is a verdict. It blocks the
/// push and is never run again on its own (a second roll could let the push go); only a
/// reviewer turn that didn't answer is.
#[tokio::test]
async fn a_real_review_finding_is_never_run_again_on_its_own() {
    let env = setup().await;
    let space = space_of_a(&env).await;
    let folder = repo(&env, "found");
    git(&folder, &["checkout", "-q", "-b", "juno-found"]);
    let reply = json!({"intent": {"asked": "Count widgets FOUNDMARK", "rows": [{"state": "ok", "text": "Counts the widgets"}]},
        "findings": [{"severity": "high", "title": "count() ignores the widgets", "file": "src/widgets.rs", "line": 3,
                      "detail": "It always returns 4, whatever the list holds.", "fix": "Count the list."}]});
    let marker = format!("// FOUNDMARK\n// REPLYTEXT:{}\n", base64::engine::general_purpose::STANDARD.encode(reply.to_string()));
    commit(&folder, "src/widgets.rs", &format!("{marker}pub fn count() -> u32 {{ 4 }}\n"), "Count widgets");
    env.state.db.put_dev_mode(&space, true, "demo-org/demo-app", "main", None, None).await.unwrap();

    assert!(prepush::gate(&env.state, &env.a, "git push origin juno-found", &folder).await.is_some());
    let row = settled(&env, &space, "juno-found").await;
    assert_eq!(row.status, BLOCKED, "{row:?}");
    let card: Value = serde_json::from_str(row.card.as_deref().unwrap()).unwrap();
    let blockers = card["blockers"].as_array().unwrap();
    assert_eq!(blockers.len(), 1, "{card}");
    assert_eq!((blockers[0]["source"].as_str(), blockers[0]["severity"].as_str()), (Some("review"), Some("high")), "Iris's contract keeps the source");
    assert_ne!(card["review_failed"], true, "{card}");
    assert_ne!(card["auto_retried"], true, "{card}");
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    assert_eq!(invocations_with("FOUNDMARK").len(), 1, "one reviewer turn, no second roll");
    assert!(prepush::gate(&env.state, &env.a, "git push origin juno-found", &folder).await.unwrap().contains("blocked this push"));
}

// 0.9.7, prepush-retry brief: the person's Retry or Override is their approval of the one push it
// lets go. The approver below is the real one (cards, floors, Flight School); a card nobody
// answers comes back `Unanswered` after 200 ms.

fn broker(env: &Env) -> BrokerApprover {
    BrokerApprover {
        db: env.state.db.clone(),
        data_dir: env.state.config.data_dir.clone(),
        broker: env.state.broker.clone(),
        events: env.state.event_sender.clone(),
        timeout: std::time::Duration::from_millis(200),
        conversation: env.a.clone(),
        chat: Some(json!({"direct_kwant_id": env.a})),
        always_ask: false,
        strict_ask: false,
        started_by: None,
        steps: Default::default(),
    }
}

fn bash(env: &Env, turn: &str, command: &str, folder: &Path) -> ToolApprovalRequest {
    ToolApprovalRequest {
        kwant_id: env.a.clone(),
        kwant_name: "A".into(),
        turn_id: turn.into(),
        tool_name: "Bash".into(),
        server: String::new(),
        tool: "Bash".into(),
        arguments: json!({"command": command, "description": "push", "cwd": folder}),
        builtin: None,
        smart: None,
        payment: None,
        click: None,
    }
}

/// The bot's turn `turn` works on a task, so its calls land in the checkpoints log.
async fn on_a_task(env: &Env, space: &str, turn: &str) -> String {
    let task = format!("tsk_{}", uuid::Uuid::new_v4().simple());
    let now = chrono::Utc::now();
    let at = now.to_rfc3339();
    env.state
        .db
        .exec_raw_for_test(&format!(
            "INSERT INTO tasks (id, space_id, title, state, budget_tokens, source_kind, created_by, created_at, updated_at) \
             VALUES ('{task}', '{space}', 'Fix the widgets', 'ready', 0, 'person', 'person', '{at}', '{at}')"
        ))
        .await
        .unwrap();
    let ms = now.timestamp_millis();
    env.state
        .db
        .exec_raw_for_test(&format!(
            "INSERT INTO agent_claims (id, task_id, kwant_id, turn_id, claimed_at, expires_at) VALUES ('clm_{task}', '{task}', '{}', '{turn}', {ms}, {})",
            env.a,
            ms + 3_600_000
        ))
        .await
        .unwrap();
    // A new task can't start as working; it moves there under the live lease above.
    env.state
        .db
        .exec_raw_for_test(&format!("UPDATE tasks SET state = 'working' WHERE id = '{task}'"))
        .await
        .unwrap();
    task
}

/// The approval cards still waiting on `command`.
async fn waiting_on(env: &Env, command: &str) -> usize {
    let rows = env.state.db.list_approvals(&kwnt::db::spaces::SpaceId::default_space(), Some("waiting"), Some(&env.a)).await.unwrap();
    rows.iter().filter(|r| r.parameters.contains(command)).count()
}

/// A blocked card on `branch`: a commit that switches the test off.
async fn blocked_card(env: &Env, space: &str, folder: &Path, branch: &str, marker: &str) -> kwnt::db::dev_prepush::PrepushRow {
    git(folder, &["checkout", "-q", "-b", branch]);
    commit(folder, "src/widgets.rs", &format!("{}pub fn count() -> u32 {{ 4 }}\n", clean_review(marker)), "Count widgets");
    commit(folder, TEST_FILE, &TEST_BODY.replace("#[test]\n", "#[test]\n#[ignore]\n"), "Skip the slow test");
    let push = format!("git push origin {branch}");
    assert!(prepush::gate(&env.state, &env.a, &push, folder).await.is_some(), "the first push waits for its card");
    let row = settled(env, space, branch).await;
    assert_eq!(row.status, BLOCKED, "{row:?}");
    row
}

#[tokio::test]
async fn a_retry_lets_the_next_clear_push_go_once_with_no_approval_card() {
    let env = setup().await;
    let space = space_of_a(&env).await;
    env.state.db.put_dev_mode(&space, true, "demo-org/demo-app", "main", None, None).await.unwrap();
    let folder = repo(&env, "granted");
    let blocked = blocked_card(&env, &space, &folder, "juno-grant", "GRANTMARK").await;
    let push = "git push origin juno-grant";
    let task = on_a_task(&env, &space, "t-grant").await;
    let approver = broker(&env);

    // Without a grant, a clear push still gets the ordinary approval card (approvals ask)
    // The person presses Retry: a grant on the card, unused, for 2 hours
    let (s, v) = call(&env.app, "POST", &format!("/api/dev/prepush/{}/retry", blocked.id), None).await;
    assert_eq!((s.as_u16(), v["status"].as_str()), (200, Some("retried")), "{v}");
    let g = &v["grant"];
    assert_eq!((g["kind"].as_str(), g["card_id"].as_str(), g["used_at"].clone()), (Some("retry"), Some(blocked.id.as_str()), Value::Null), "{v}");
    assert_eq!(g["expires_at"].as_i64().unwrap() - g["at"].as_i64().unwrap(), GRANT_MS, "{v}");

    // The bot fixes the test and pushes: checked first, and a push still checking uses nothing
    let fixed = commit(&folder, TEST_FILE, TEST_BODY, "Bring the test back");
    let why = prepush::check_command(&env.state, &env.a, push, &folder).await.unwrap_err();
    assert!(why.contains("is checking"), "{why}");
    let card = settled_sha(&env, &space, &fixed).await;
    assert_eq!(card.status, CLEAR, "{card:?}");
    let grant_id = env.state.db.prepush_grant_of_card(&blocked.id).await.unwrap().unwrap().id;
    assert_eq!(env.state.db.prepush_grant(&grant_id).await.unwrap().unwrap().used_at, None);

    // Clear: the push goes with no approval card, once
    let pass = prepush::check_command(&env.state, &env.a, push, &folder).await.unwrap();
    let grant = pass.grant.clone().expect("the retry covers the next clear push");
    assert_eq!((grant.kind.as_str(), grant.pressed_card_id.as_str(), grant.card_id.as_str()), ("retry", blocked.id.as_str(), card.id.as_str()));
    let mut rx = env.state.event_sender.subscribe();
    assert_eq!(approver.decide_granted(bash(&env, "t-grant", push, &folder), &grant).await, ApprovalOutcome::Allowed);
    assert_eq!(waiting_on(&env, push).await, 0, "no approval card");
    let mut seen = Vec::new();
    while let Ok(e) = rx.try_recv() {
        if let RuntimeEvent::DevPrepush { id, .. } = e {
            seen.push(id);
        }
    }
    assert!(seen.contains(&blocked.id) && seen.contains(&card.id), "both cards show the grant was used: {seen:?}");
    // The approval record and the checkpoints log say who approved it
    let rows = env.state.db.list_approvals(&kwnt::db::spaces::SpaceId::default_space(), Some("allowed_once"), Some(&env.a)).await.unwrap();
    let rec = rows.iter().find(|r| r.parameters.contains("prepush_grant")).expect("an approval record");
    let details: Value = serde_json::from_str(&rec.parameters).unwrap();
    assert_eq!(details["prepush_grant"]["card_id"], json!(blocked.id), "{details}");
    assert_eq!(details["prepush_grant"]["push_card_id"], json!(card.id), "{details}");
    let note = format!("approved by the person's retry on pre-push card {}", blocked.id);
    assert_eq!(details["prepush_grant"]["note"], json!(note));
    let calls = env.state.db.tool_calls_of(&task).await.unwrap();
    let logged = calls.iter().find(|c| c.summary.contains(&note)).expect("the checkpoints log names the grant");
    assert_eq!((logged.decision.as_str(), logged.approval_id.as_deref()), ("approved", Some(rec.id.as_str())));

    // Both cards show it: the pressed one and the push's own
    for id in [&blocked.id, &card.id] {
        let (_, v) = call(&env.app, "GET", &format!("/api/dev/prepush/{id}"), None).await;
        assert_eq!(v["grant"]["kind"], "retry", "{v}");
        assert!(v["grant"]["used_at"].is_i64(), "{v}");
        assert_eq!(v["grant"]["next_card_id"], json!(card.id), "{v}");
    }
    let (_, list) = call(&env.app, "GET", &format!("/api/spaces/{space}/dev/prepush"), None).await;
    assert!(list["cards"].as_array().unwrap().iter().all(|c| c["grant"]["kind"] == "retry"), "{list}");

    // A second push in the window gets the ordinary card: the grant is used up
    assert_eq!(prepush::check_command(&env.state, &env.a, push, &folder).await.unwrap().grant, None);
    assert_eq!(approver.decide_granted(bash(&env, "t-grant", push, &folder), &grant).await, ApprovalOutcome::Unanswered, "a used grant asks as usual");
    assert_eq!(waiting_on(&env, push).await, 1);
}

#[tokio::test]
async fn a_grant_never_skips_a_blocked_push_a_floor_or_an_expired_window() {
    let env = setup().await;
    let space = space_of_a(&env).await;
    env.state.db.put_dev_mode(&space, true, "demo-org/demo-app", "main", None, None).await.unwrap();
    let folder = repo(&env, "ungranted");
    let blocked = blocked_card(&env, &space, &folder, "juno-nogrant", "NOGRANTMARK").await;
    let push = "git push origin juno-nogrant";
    let approver = broker(&env);
    let (s, _) = call(&env.app, "POST", &format!("/api/dev/prepush/{}/retry", blocked.id), None).await;
    assert_eq!(s.as_u16(), 200);
    let live = env.state.db.prepush_grant_of_card(&blocked.id).await.unwrap().unwrap();

    // The bot pushes again without fixing it: blocked, and the grant stays unused
    let still = commit(&folder, "src/more.rs", "pub fn more() {}\n", "More");
    assert!(prepush::check_command(&env.state, &env.a, push, &folder).await.is_err());
    let again = settled_sha(&env, &space, &still).await;
    assert_eq!(again.status, BLOCKED, "{again:?}");
    let err = prepush::check_command(&env.state, &env.a, push, &folder).await.unwrap_err();
    assert!(err.contains("blocked this push"), "{err}");
    assert_eq!(env.state.db.prepush_grant(&live.id).await.unwrap().unwrap().used_at, None, "a blocked push uses no grant");

    // A push to the protected branch is the production floor's: no grant, and one handed in
    // anyway still gets the floor's card and stays unused
    assert_eq!(prepush::check_command(&env.state, &env.a, "git push origin HEAD:main", &folder).await.unwrap().grant, None);
    let forged = kwnt::mcp::PrepushGrant { id: live.id.clone(), kind: "retry".into(), pressed_card_id: blocked.id.clone(), card_id: again.id.clone() };
    let floor = "git push origin HEAD:main";
    assert_eq!(approver.decide_granted(bash(&env, "t-nogrant", floor, &folder), &forged).await, ApprovalOutcome::Unanswered);
    assert_eq!(waiting_on(&env, floor).await, 1, "the floor asks");
    assert_eq!(env.state.db.prepush_grant(&live.id).await.unwrap().unwrap().used_at, None);

    // The window passes: the fixed, clear push asks as usual
    env.state.db.age_prepush_grant(&live.id, GRANT_MS + 1).await.unwrap();
    let fixed = commit(&folder, TEST_FILE, TEST_BODY, "Bring the test back");
    assert!(prepush::check_command(&env.state, &env.a, push, &folder).await.is_err());
    assert_eq!(settled_sha(&env, &space, &fixed).await.status, CLEAR);
    let pass = prepush::check_command(&env.state, &env.a, push, &folder).await.unwrap();
    assert_eq!(pass.grant, None, "an expired grant covers nothing");
    assert_eq!(approver.decide_granted(bash(&env, "t-nogrant", push, &folder), &forged).await, ApprovalOutcome::Unanswered);
    assert_eq!(env.state.db.prepush_grant(&live.id).await.unwrap().unwrap().used_at, None, "nor is it used");
}

#[tokio::test]
async fn an_override_lets_its_one_push_go_with_no_second_card() {
    let env = setup().await;
    let space = space_of_a(&env).await;
    env.state.db.put_dev_mode(&space, true, "demo-org/demo-app", "main", None, None).await.unwrap();
    let folder = repo(&env, "overgrant");
    let row = blocked_card(&env, &space, &folder, "juno-over", "OVERGRANTMARK").await;
    let push = "git push origin juno-over";
    let approver = broker(&env);

    let (s, v) = call(&env.app, "POST", &format!("/api/dev/prepush/{}/override", row.id), Some(json!({"reason": "the slow test is flaky, tracked in #12"}))).await;
    assert_eq!((s.as_u16(), v["status"].as_str()), (200, Some(OVERRIDDEN)), "{v}");
    assert_eq!((v["grant"]["kind"].as_str(), v["grant"]["card_id"].as_str()), (Some("override"), Some(row.id.as_str())), "{v}");

    let pass = prepush::check_command(&env.state, &env.a, push, &folder).await.unwrap();
    let grant = pass.grant.clone().expect("the override covers its push");
    assert_eq!((grant.kind.as_str(), grant.pressed_card_id.as_str(), grant.card_id.as_str()), ("override", row.id.as_str(), row.id.as_str()));
    assert_eq!(approver.decide_granted(bash(&env, "t-over", push, &folder), &grant).await, ApprovalOutcome::Allowed);
    assert_eq!(waiting_on(&env, push).await, 0, "no second card");
    assert_eq!(prepush::use_up(&env.state, &pass).await, None);
    let (_, v) = call(&env.app, "GET", &format!("/api/dev/prepush/{}", row.id), None).await;
    assert_eq!(v["status"], PUSHED, "{v}");
    assert!(v["grant"]["used_at"].is_i64(), "{v}");

    // The same commit again: blocked again, the card asks the person again, and no grant
    assert!(prepush::check_command(&env.state, &env.a, push, &folder).await.is_err());
    assert_eq!(approver.decide_granted(bash(&env, "t-over", push, &folder), &grant).await, ApprovalOutcome::Unanswered);
}

#[tokio::test]
async fn a_newer_commit_supersedes_the_older_cards_and_only_the_newest_needs_you() {
    let env = setup().await;
    let space = space_of_a(&env).await;
    env.state.db.put_dev_mode(&space, true, "demo-org/demo-app", "main", None, None).await.unwrap();
    let folder = repo(&env, "superseded");
    let first = blocked_card(&env, &space, &folder, "juno-sup", "SUPMARK").await;
    let push = "git push origin juno-sup";

    let mut rx = env.state.event_sender.subscribe();
    let next_sha = commit(&folder, "src/more.rs", "pub fn more() {}\n", "More");
    assert!(prepush::gate(&env.state, &env.a, push, &folder).await.is_some());
    let older = env.state.db.prepush_card(&first.id).await.unwrap().unwrap();
    assert_eq!(older.status, SUPERSEDED, "{older:?}");
    let next = settled_sha(&env, &space, &next_sha).await;
    assert_eq!((next.status.as_str(), next.tries), (BLOCKED, 2), "{next:?}");
    assert_eq!(older.superseded_by.as_deref(), Some(next.id.as_str()));
    let mut seen = Vec::new();
    while let Ok(e) = rx.try_recv() {
        if let RuntimeEvent::DevPrepush { id, status, .. } = e {
            seen.push((id, status));
        }
    }
    assert!(seen.contains(&(first.id.clone(), SUPERSEDED.to_string())), "{seen:?}");
    let (_, v) = call(&env.app, "GET", &format!("/api/dev/prepush/{}", first.id), None).await;
    assert_eq!((v["status"].as_str(), v["needs_you"].as_bool(), v["superseded_by"].as_str()), (Some(SUPERSEDED), Some(false), Some(next.id.as_str())), "{v}");
    // Nothing to do on a superseded card
    let (s, _) = call(&env.app, "POST", &format!("/api/dev/prepush/{}/retry", first.id), None).await;
    assert_eq!(s.as_u16(), 409);
    let (_, list) = call(&env.app, "GET", &format!("/api/spaces/{space}/dev/prepush"), None).await;
    let needs: Vec<&str> = list["cards"].as_array().unwrap().iter().filter(|c| c["needs_you"] == true).map(|c| c["id"].as_str().unwrap()).collect();
    assert_eq!(needs, [next.id.as_str()], "{list}");

    // The bot goes back to the older commit: its card comes back and the newer one steps aside
    git(&folder, &["reset", "-q", "--hard", &first.head_sha]);
    let why = prepush::gate(&env.state, &env.a, push, &folder).await.expect("still blocked");
    assert!(why.contains("blocked this push"), "{why}");
    assert_eq!(env.state.db.prepush_card(&first.id).await.unwrap().unwrap().status, BLOCKED);
    assert_eq!(env.state.db.prepush_card(&next.id).await.unwrap().unwrap().status, SUPERSEDED);
}

/// Cards from before 0.9.7: the migration leaves only the newest of each branch waiting.
#[tokio::test]
async fn the_migration_collapses_old_cards_to_the_newest_per_branch() {
    let env = setup().await;
    let db = &env.state.db;
    let mut ids = Vec::new();
    for (i, status) in [BLOCKED, PREPUSH_FAILED, BLOCKED].into_iter().enumerate() {
        let r = db.insert_prepush_card("spc_c", &env.a, "/f", "juno-c", &format!("{i}").repeat(40), CHECKING, None, false).await.unwrap().unwrap();
        db.finish_prepush_card(&r.id, status, "{}").await.unwrap().unwrap();
        ids.push(r.id);
    }
    let other = db.insert_prepush_card("spc_c", &env.a, "/f", "juno-d", &"9".repeat(40), CHECKING, None, false).await.unwrap().unwrap();
    db.finish_prepush_card(&other.id, BLOCKED, "{}").await.unwrap().unwrap();
    let clear = db.insert_prepush_card("spc_c", &env.a, "/g", "juno-c", &"8".repeat(40), CHECKING, None, false).await.unwrap().unwrap();
    db.finish_prepush_card(&clear.id, CLEAR, "{}").await.unwrap().unwrap();

    assert_eq!(db.collapse_prepush_cards().await.unwrap(), 2);
    let newest = ids.last().unwrap();
    for id in &ids[..2] {
        let r = db.prepush_card(id).await.unwrap().unwrap();
        assert_eq!((r.status.as_str(), r.superseded_by.as_deref()), (SUPERSEDED, Some(newest.as_str())), "{r:?}");
    }
    assert_eq!(db.prepush_card(&ids[1]).await.unwrap().unwrap().superseded_status.as_deref(), Some(PREPUSH_FAILED));
    assert_eq!(db.prepush_card(newest).await.unwrap().unwrap().status, BLOCKED);
    assert_eq!(db.prepush_card(&other.id).await.unwrap().unwrap().status, BLOCKED, "another branch keeps its card");
    assert_eq!(db.prepush_card(&clear.id).await.unwrap().unwrap().status, CLEAR, "another folder too");
    assert_eq!(db.collapse_prepush_cards().await.unwrap(), 0, "once");
}

/// prepush-bots-fix D5 (Rigel's re-QA of #2154, option (a)): test tampering is a scanner's own
/// check, not "packages" one-letter-off, so a `Prepush-Answer:` trailer must not clear it on the
/// author's word alone — a bot answering away its own disabled test is exactly the bypass this
/// gate exists to stop. An unrelated second commit leaves the tampering untouched and answers it
/// instead; the push must stay blocked, with the answer recorded as `still_open`. The two tries
/// also happen to share the same one open finding, so this doubles as the missing coverage for
/// "the same open findings twice sets `repeated_findings` and hands off".
#[tokio::test]
async fn an_answered_tamper_finding_stays_blocked() {
    let env = setup().await;
    let space = space_of_a(&env).await;
    let folder = repo(&env, "tamper-answer");
    git(&folder, &["checkout", "-q", "-b", "juno-answer-tamper"]);
    env.state.db.put_dev_mode(&space, true, "demo-org/demo-app", "main", None, None).await.unwrap();
    let tampered = TEST_BODY.replace("#[test]\n", "#[test]\n#[ignore]\n");
    commit(&folder, "src/widgets.rs", &format!("{}pub fn count() -> u32 {{ 4 }}\n", clean_review("TAMPERANSWERMARK")), "Count widgets");
    commit(&folder, TEST_FILE, &tampered, "Skip the slow test");
    let push = "git push -u origin juno-answer-tamper";

    prepush::gate(&env.state, &env.a, push, &folder).await.expect("the push waits");
    let first = settled(&env, &space, "juno-answer-tamper").await;
    assert_eq!(first.status, BLOCKED, "{first:?}");
    let card: Value = serde_json::from_str(first.card.as_deref().unwrap()).unwrap();
    let blockers = card["blockers"].as_array().unwrap();
    assert_eq!(blockers.len(), 1, "{card}");
    assert_eq!((blockers[0]["source"].as_str(), blockers[0]["title"].as_str()), (Some("tamper"), Some("A test was switched off")));

    // A second commit touches only an unrelated file: the #[ignore] stays, but the finding is
    // answered in the commit message instead of fixed in code
    let sha2 = commit(
        &folder,
        "src/unrelated.rs",
        "pub fn x() {}\n",
        "Prepush-Answer: A test was switched off: it's fine, covers a flaky timing path, tracked in #99",
    );
    assert!(prepush::gate(&env.state, &env.a, push, &folder).await.is_some(), "a new commit waits for its own card");
    let second = settled_sha(&env, &space, &sha2).await;
    assert_eq!(second.status, BLOCKED, "an answer alone doesn't clear a scanner's own check: {second:?}");
    let card2: Value = serde_json::from_str(second.card.as_deref().unwrap()).unwrap();
    let blockers2 = card2["blockers"].as_array().unwrap();
    assert_eq!(blockers2.len(), 1, "the tampering is still open: {card2}");
    assert_eq!(blockers2[0]["title"], "A test was switched off");
    let answers = card2["answers"].as_array().unwrap();
    assert_eq!(answers.len(), 1, "{card2}");
    assert_eq!(answers[0]["finding"], "A test was switched off");
    assert_eq!(answers[0]["verdict"], "still_open", "{card2}");

    // The same one open finding, two tries in a row: handed to the person early, not left to wait
    // out the full NEEDS_YOU_TRIES.
    assert!(prepush::repeated_findings(&second), "{card2}");
    assert!(prepush::needs_you(&second), "{card2}");
}

/// prepush-bots-fix D2 (Rigel's QA of #2154): a finding whose own title has a colon in it (as a
/// package finding does: "New npm package `x`: is one letter off the popular y") used to make
/// `Prepush-Answer:` parsing split on the wrong colon and never match, so the trailer was silently
/// dropped. A review finding with a colon in its title, answered and not raised again, must clear.
#[tokio::test]
async fn an_answered_finding_whose_title_has_a_colon_clears_and_the_push_goes() {
    let env = setup().await;
    let space = space_of_a(&env).await;
    let folder = repo(&env, "colon-answer");
    git(&folder, &["checkout", "-q", "-b", "juno-answer-colon"]);
    env.state.db.put_dev_mode(&space, true, "demo-org/demo-app", "main", None, None).await.unwrap();

    let title = "New npm package `@acme/expres`: is one letter off the popular express";
    let dirty = json!({"intent": {"asked": "Add a package", "rows": [{"state": "ok", "text": "Adds a package"}]},
                        "findings": [{"severity": "high", "title": title, "file": "src/note.rs", "line": 1,
                                      "detail": "Easy to typosquat; check it's the package meant."}]});
    let dirty_marker = format!("// REPLYTEXT:{}\n", base64::engine::general_purpose::STANDARD.encode(dirty.to_string()));
    let sha1 = commit(&folder, "src/note.rs", &format!("{dirty_marker}pub fn note() {{}}\n"), "Add a package");
    let push = "git push -u origin juno-answer-colon";

    prepush::gate(&env.state, &env.a, push, &folder).await.expect("the push waits");
    let first = settled_sha(&env, &space, &sha1).await;
    assert_eq!(first.status, BLOCKED, "{first:?}");
    let card: Value = serde_json::from_str(first.card.as_deref().unwrap()).unwrap();
    let blockers = card["blockers"].as_array().unwrap();
    assert_eq!(blockers.len(), 1, "{card}");
    assert_eq!(blockers[0]["title"], title, "the colon in the title can't split the trailer: {card}");

    // Answered, with the reviewer no longer raising it on a clean re-review
    let message = format!("Prepush-Answer: {title}: it's our own internal fork, already reviewed");
    let sha2 = commit(&folder, "src/note.rs", &format!("{}pub fn note() {{}}\n", clean_review("COLONCLEARMARK")), &message);
    assert!(prepush::gate(&env.state, &env.a, push, &folder).await.is_some(), "a new commit waits for its own card");
    let second = settled_sha(&env, &space, &sha2).await;
    assert_eq!(second.status, CLEAR, "the colon-titled finding was answered and not raised again: {second:?}");
    let card2: Value = serde_json::from_str(second.card.as_deref().unwrap()).unwrap();
    assert_eq!(card2["blockers"], json!([]), "{card2}");
    let answers = card2["answers"].as_array().unwrap();
    assert_eq!(answers.len(), 1, "{card2}");
    assert_eq!(answers[0]["finding"], title);
    assert_eq!(answers[0]["verdict"], "cleared");
}

/// prepush-friction (Dec 16 live watch: ~30 of 52 "Blocked before push" steps polled a card still
/// checking, 7 used an absolute `cd`, 4 a `sleep`, 1 `git -C`): a push call waits for its card and
/// gets the real answer, and a full path into the bot's own folder or a wait first is a push there.
#[tokio::test]
async fn a_push_call_waits_for_its_card_and_follows_a_full_path_into_the_bots_folder() {
    let env = setup().await;
    let space = space_of_a(&env).await;
    let folder = repo(&env, "song-studio");
    let abs = folder.canonicalize().unwrap();
    git(&folder, &["checkout", "-q", "-b", "juno-held"]);
    let sha = commit(&folder, "src/widgets.rs", &format!("{}pub fn count() -> u32 {{ 4 }}\n", clean_review("HELDMARK")), "Count widgets");
    env.state.db.put_dev_mode(&space, true, "demo-org/demo-app", "main", None, None).await.unwrap();

    // The live case: an absolute cd into the bot's own folder, after a wait
    let push = format!("sleep 90; cd {} && git push origin juno-held", abs.display());
    // Without the hold the call is told to come back
    let first = prepush::check_command(&env.state, &env.a, &push, &folder).await.unwrap_err();
    assert!(first.contains("is checking this push of juno-held"), "{first}");
    // With it, the same call waits for the card and goes, pinned, in the bot's folder
    let pass = prepush::settled(&env.state, || prepush::check_command_held(&env.state, &env.a, &push, &folder)).await.expect("held until clear");
    assert_eq!(pass.pinned, Some(format!("cd {} && git push origin {sha}:refs/heads/juno-held", abs.display())));
    assert_eq!(pass.push.as_ref().map(|p| p.dir.clone()), Some(abs.clone()));
    let rows = env.state.db.prepush_cards(&space, 50).await.unwrap();
    assert_eq!(rows.iter().filter(|r| r.head_sha == sha).map(|r| r.status.as_str()).collect::<Vec<_>>(), [CLEAR], "one card");
    // git -C the folder: the same card, no new check
    let pass = prepush::check_command(&env.state, &env.a, &format!("git -C {} push origin juno-held", abs.display()), &folder).await.unwrap();
    assert_eq!(pass.pinned, Some(format!("cd {} && git push origin {sha}:refs/heads/juno-held", abs.display())));
    assert_eq!(invocations_with("HELDMARK").len(), 1, "one reviewer turn");
    // Out of the folder: refused as before, with no card
    let out = prepush::check_command(&env.state, &env.a, "cd /etc && git push origin juno-held", &folder).await.unwrap_err();
    assert!(out.contains("only inside the bot's own folder"), "{out}");

    // A card that ends blocked: the held call gets the blocked text, never "still checking"
    let tampered = TEST_BODY.replace("#[test]\n", "#[test]\n#[ignore]\n");
    let skipped = commit(&folder, TEST_FILE, &tampered, "Skip the slow test");
    let push = format!("cd {} && git push origin juno-held", abs.display());
    let why = prepush::settled(&env.state, || prepush::check_command_held(&env.state, &env.a, &push, &folder)).await.unwrap_err();
    assert!(why.contains("blocked this push of juno-held") && !why.contains("is checking"), "{why}");
    assert_eq!(settled_sha(&env, &space, &skipped).await.status, BLOCKED);
}

// ---------------------------------------------------------------------------------------------
// prepush-no-history (StudioLead on @song-studio, kwant.jumpin.games, Dec 17): every check said
// "Didn't run: the push shares no history with main", the card promised a re-run that never came,
// and the bot asked Oleks for a GitHub token. The folder was a shallow clone cut at the pushed
// commit, with no origin/main and no git login. kwant now fetches the base itself, compares an
// orphan with the base's tip (or every file), and never skips the checks.

/// A "GitHub" repo for `name`: `main` with the test and a README, served (test seam) at a public
/// address that the folder's `origin` names. Returns its dir, the address and main's tip.
fn served_origin(env: &Env, name: &str) -> (std::path::PathBuf, String, String) {
    let dir = env.tmp.path().join("remotes").join(name);
    std::fs::create_dir_all(&dir).unwrap();
    git(&dir, &["init", "-q", "-b", "main"]);
    commit(&dir, TEST_FILE, TEST_BODY, "Start with a test");
    let main = commit(&dir, "README.md", "# demo\n", "Say what it is");
    let url = kwnt::server::dev::git::remote_url(&format!("https://github.com/demo-org/{name}.git")).expect("a public address");
    kwnt::server::dev::git::serve_base_for_test(&url, &dir);
    (dir, url, main)
}

fn clone_into(env: &Env, from: &Path, name: &str, args: &[&str]) -> std::path::PathBuf {
    let folder = env.tmp.path().join("folders").join(name);
    std::fs::create_dir_all(folder.parent().unwrap()).unwrap();
    let src = format!("file://{}", from.display());
    let mut a = vec!["clone", "-q"];
    a.extend_from_slice(args);
    a.extend_from_slice(&[src.as_str(), folder.to_str().unwrap()]);
    git(env.tmp.path(), &a);
    folder
}

fn card_of(row: &kwnt::db::dev_prepush::PrepushRow) -> Value {
    serde_json::from_str(row.card.as_deref().unwrap_or("null")).unwrap()
}

/// The folder's repo as kwant must leave it: refs, the shallow list, no alternates of its own.
fn folder_state(folder: &Path) -> (String, Option<String>, bool) {
    let refs = git(folder, &["for-each-ref", "--format=%(refname) %(objectname)"]);
    let shallow = std::fs::read_to_string(folder.join(".git/shallow")).ok();
    (refs, shallow, folder.join(".git/objects/info/alternates").exists())
}

#[tokio::test]
async fn a_shallow_clone_is_compared_with_the_base_kwant_fetches_itself() {
    let env = setup().await;
    let space = space_of_a(&env).await;
    let (origin, url, main) = served_origin(&env, "shallow-app");
    git(&origin, &["checkout", "-q", "-b", "juno-shallow"]);
    commit(&origin, "src/one.rs", &format!("{}pub fn one() -> u32 {{ 1 }}\n", clean_review("SHALLOWMARK")), "Part one");
    let sha = commit(&origin, "src/two.rs", "pub fn two() -> u32 { 2 }\n", "Part two");
    git(&origin, &["checkout", "-q", "main"]);
    // The bot's folder: one commit deep, no main, no origin/main (StudioLead's folder)
    let folder = clone_into(&env, &origin, "shallow", &["--depth", "1", "--branch", "juno-shallow"]);
    git(&folder, &["remote", "set-url", "origin", &url]);
    assert_eq!(git(&folder, &["rev-parse", "--is-shallow-repository"]), "true");
    let before = folder_state(&folder);
    env.state.db.put_dev_mode(&space, true, "demo-org/shallow-app", "main", None, None).await.unwrap();

    assert!(prepush::gate(&env.state, &env.a, "git push", &folder).await.is_some(), "the push waits for its check");
    let row = settled(&env, &space, "juno-shallow").await;
    let card = card_of(&row);
    assert_eq!(row.status, CLEAR, "{card}");
    assert_eq!(row.head_sha, sha);
    assert_eq!(card["compared_with"]["how"], "merge_base", "{card}");
    assert_eq!(card["base_sha"], json!(main), "compared from where the branch grew out of main: {card}");
    assert_eq!(card["diffstat"]["files"], 2, "only the push's own files: {card}");
    assert!(card["compared_with"]["note"].as_str().unwrap().contains("origin"), "{card}");
    assert_ne!(card["couldnt_check"], true);
    assert_eq!(invocations_with("SHALLOWMARK").len(), 1, "the fresh-eyes review ran");
    // The folder is read, never written; the scratch copy is gone
    assert_eq!(folder_state(&folder), before, "kwant never fetches into the bot's folder");
    let scratch = kwnt::server::dev::git::mirror_dir(&env.state.config.data_dir, &space, &format!("prepush-base-{}", row.id));
    assert!(!scratch.exists(), "the copy made for the check is deleted: {}", scratch.display());
    assert_eq!(prepush::gate(&env.state, &env.a, "git push", &folder).await, None, "a clear card lets the push go");
}

#[tokio::test]
async fn a_folder_without_origin_main_fetches_it_and_a_remote_without_it_checks_every_file() {
    let env = setup().await;
    let space = space_of_a(&env).await;
    env.state.db.put_dev_mode(&space, true, "demo-org/nomain-app", "main", None, None).await.unwrap();

    // The folder has its branch's whole history, but main was never fetched into it
    let (origin, url, _) = served_origin(&env, "nomain-app");
    let start = git(&origin, &["rev-list", "--max-parents=0", "main"]);
    git(&origin, &["checkout", "-q", "-b", "juno-nomain", &start]);
    let sha = commit(&origin, "src/widgets.rs", &format!("{}pub fn count() -> u32 {{ 4 }}\n", clean_review("NOMAINMARK")), "Count widgets");
    git(&origin, &["checkout", "-q", "main"]);
    let folder = clone_into(&env, &origin, "nomain", &["--single-branch", "--branch", "juno-nomain"]);
    git(&folder, &["remote", "set-url", "origin", &url]);
    assert!(git(&folder, &["for-each-ref", "refs/remotes/origin/main", "refs/heads/main"]).is_empty(), "no main in the folder");
    assert!(prepush::gate(&env.state, &env.a, "git push", &folder).await.is_some());
    let row = settled(&env, &space, "juno-nomain").await;
    let card = card_of(&row);
    assert_eq!(row.status, CLEAR, "{card}");
    assert_eq!(row.head_sha, sha);
    assert_eq!((card["compared_with"]["how"].as_str(), card["base_sha"].as_str()), (Some("merge_base"), Some(start.as_str())), "{card}");
    assert_eq!(card["diffstat"]["files"], 1, "{card}");

    // The remote has no main at all: nothing to compare with, so every file in the push is checked
    let bare = env.tmp.path().join("remotes").join("trunk-only");
    std::fs::create_dir_all(&bare).unwrap();
    git(&bare, &["init", "-q", "-b", "trunk"]);
    commit(&bare, TEST_FILE, TEST_BODY, "Start with a test");
    git(&bare, &["checkout", "-q", "-b", "juno-trunk"]);
    let lone = commit(&bare, "src/lone.rs", &format!("{}pub fn lone() -> u32 {{ 1 }}\n", clean_review("TRUNKMARK")), "Lone part");
    let trunk_url = kwnt::server::dev::git::remote_url("https://github.com/demo-org/trunk-only.git").unwrap();
    kwnt::server::dev::git::serve_base_for_test(&trunk_url, &bare);
    let folder = clone_into(&env, &bare, "trunk", &["--single-branch", "--branch", "juno-trunk"]);
    git(&folder, &["remote", "set-url", "origin", &trunk_url]);
    assert!(prepush::gate(&env.state, &env.a, "git push", &folder).await.is_some());
    let row = settled(&env, &space, "juno-trunk").await;
    let card = card_of(&row);
    assert_eq!(row.head_sha, lone);
    assert_ne!(row.status, PREPUSH_FAILED, "the checks ran: {card}");
    assert_ne!(card["couldnt_check"], true, "{card}");
    assert_eq!(card["compared_with"]["how"], "all_files", "{card}");
    assert_eq!(card["diffstat"]["files"], 2, "every file of the push, parents or not: {card}");
    let note = card["compared_with"]["note"].as_str().unwrap();
    assert!(note.contains("every file in the push was checked") && note.contains("has no `main`"), "{note}");
    assert_eq!(invocations_with("TRUNKMARK").len(), 1, "the fresh-eyes review ran");
}

/// [`served_origin`] `name` with a two-commit branch `branch` off main, and the bot's folder: a
/// one-commit-deep clone of that branch whose origin is the served address. Returns the folder,
/// the address, main's tip and the pushed commit.
fn shallow_push(env: &Env, name: &str, branch: &str, mark: &str) -> (std::path::PathBuf, String, String, String) {
    let (origin, url, main) = served_origin(env, name);
    git(&origin, &["checkout", "-q", "-b", branch]);
    commit(&origin, "src/one.rs", &format!("{}pub fn one() -> u32 {{ 1 }}\n", clean_review(mark)), "Part one");
    let sha = commit(&origin, "src/two.rs", "pub fn two() -> u32 { 2 }\n", "Part two");
    git(&origin, &["checkout", "-q", "main"]);
    let folder = clone_into(env, &origin, name, &["--depth", "1", "--branch", branch]);
    git(&folder, &["remote", "set-url", "origin", &url]);
    (folder, url, main, sha)
}

// prepush-fetch-uses-bot-login (Rigel's D3 on prepush-no-history, 0.12.29): on a Mac the system
// git config holds the keychain helper, so `server_has_login` said yes and `fetch_auth` gave the
// base fetch no header. That fetch runs with GIT_CONFIG_NOSYSTEM, so it never saw the helper: a
// private repo didn't fetch, and the card listed every file. A fetch only reads, so it now goes
// with the bot's GitHub connection whatever the server's git has; a push still leaves it alone.
#[tokio::test]
async fn prepush_fetch_uses_bot_login_even_when_the_server_git_has_one() {
    let env = setup().await;
    let space = space_of_a(&env).await;
    env.state.db.put_dev_mode(&space, true, "demo-org/login-app", "main", None, None).await.unwrap();

    // No GitHub connection: the base is fetched with no header, as before (a public repo)
    let (folder, url, main, sha) = shallow_push(&env, "login-public-app", "juno-login-public", "LOGINPUBMARK");
    kwnt::server::dev::git::server_login_for_test(&url);
    assert!(kwnt::server::dev::git::server_has_login(&url).await, "the test seam: the server's git has a login here");
    assert!(prepush::gate(&env.state, &env.a, "git push", &folder).await.is_some());
    let row = settled(&env, &space, "juno-login-public").await;
    let card = card_of(&row);
    assert_eq!((row.status.as_str(), row.head_sha.as_str()), (CLEAR, sha.as_str()), "{card}");
    assert_eq!((card["compared_with"]["how"].as_str(), card["base_sha"].as_str()), (Some("merge_base"), Some(main.as_str())), "{card}");
    assert_eq!(kwnt::server::dev::git::base_fetch_auth_for_test(&url), Some(None), "no connection: no header");

    // The bot's GitHub connection (Apps & accounts): the fetch goes with it, though the server's
    // git has a login (red before the fix: no header, so a private repo never fetched)
    let token = format!("{}{}", ["github", "_pat_"].concat(), "F3tchT0k3n".repeat(6));
    let github = kwnt::db::models::McpServer {
        id: String::new(),
        name: "github".into(),
        transport: "http".into(),
        command: None,
        args: vec![],
        url: Some("https://api.githubcopilot.com/mcp/".into()),
        env: std::collections::BTreeMap::new(),
        headers: std::collections::BTreeMap::from([("Authorization".to_string(), format!("Bearer {token}"))]),
        enabled: true,
        timeout_secs: 30,
        created_at: None,
    };
    env.state.db.create_mcp_server(&kwnt::db::spaces::SpaceId::new(&space), &github).await.unwrap();
    let (folder, url, main, sha) = shallow_push(&env, "login-private-app", "juno-login-private", "LOGINPRIVMARK");
    kwnt::server::dev::git::server_login_for_test(&url);
    assert!(prepush::gate(&env.state, &env.a, "git push", &folder).await.is_some());
    let row = settled(&env, &space, "juno-login-private").await;
    let card = card_of(&row);
    let header = format!("Authorization: Basic {}", base64::engine::general_purpose::STANDARD.encode(format!("x-access-token:{token}")));
    assert_eq!(kwnt::server::dev::git::base_fetch_auth_for_test(&url), Some(Some(header)), "the base is fetched with the bot's GitHub connection");
    assert_eq!((row.status.as_str(), row.head_sha.as_str()), (CLEAR, sha.as_str()), "{card}");
    assert_eq!((card["compared_with"]["how"].as_str(), card["base_sha"].as_str()), (Some("merge_base"), Some(main.as_str())), "{card}");
    assert_eq!(card["diffstat"]["files"], 2, "only the push's own files: {card}");
    assert!(!card.to_string().contains(&token), "the token is never on the card");

    // A push is unchanged: the server's own login signs it, so kwant leaves it to that git
    let push = prepush::PinnedPush { dir: folder.clone(), remote: "origin".into(), sha: sha.clone(), branch: "juno-login-private".into() };
    let sent = kwnt::server::dev::connected_push::try_send(&env.state, &env.a, &push).await;
    assert_eq!(sent.err(), Some(kwnt::server::dev::connected_push::NotSent::ServerLogin));
}

#[tokio::test]
async fn an_orphan_branch_is_checked_against_the_base_tip() {
    let env = setup().await;
    let space = space_of_a(&env).await;
    env.state.db.put_dev_mode(&space, true, "demo-org/orphan-app", "main", None, None).await.unwrap();
    let folder = repo(&env, "orphan");
    let main = git(&folder, &["rev-parse", "main"]);
    // A branch with no history shared with main; it keeps the test file as main has it
    git(&folder, &["checkout", "-q", "--orphan", "juno-orphan"]);
    let sha = commit(&folder, "src/fresh.rs", &format!("{}pub fn fresh() -> u32 {{ 1 }}\n", clean_review("ORPHANMARK")), "Start fresh");

    // No origin to fetch from: main as the folder has it
    assert!(prepush::gate(&env.state, &env.a, "git push", &folder).await.is_some());
    let row = settled_sha(&env, &space, &sha).await;
    let card = card_of(&row);
    assert_eq!(row.status, CLEAR, "{card}");
    assert_eq!((card["compared_with"]["how"].as_str(), card["base_sha"].as_str()), (Some("base_tip"), Some(main.as_str())), "{card}");
    assert_eq!(card["diffstat"]["files"], 1, "only the file that differs from main: {card}");
    let note = card["compared_with"]["note"].as_str().unwrap();
    assert!(note.contains("shares no history with `main`") && note.contains("no origin"), "{note}");

    // With an origin: main as the origin has it, still against its tip
    let (_, url, remote_main) = served_origin(&env, "orphan-app");
    git(&folder, &["remote", "add", "origin", &url]);
    let next = commit(&folder, "src/more.rs", "pub fn more() -> u32 { 2 }\n", "More");
    assert!(prepush::gate(&env.state, &env.a, "git push", &folder).await.is_some());
    let row = settled_sha(&env, &space, &next).await;
    let card = card_of(&row);
    assert_ne!(row.status, PREPUSH_FAILED, "{card}");
    assert_eq!((card["compared_with"]["how"].as_str(), card["base_sha"].as_str()), (Some("base_tip"), Some(remote_main.as_str())), "{card}");
    // fresh.rs, more.rs, and the README main has and the orphan doesn't
    assert_eq!(card["diffstat"]["files"], 3, "{card}");
    assert_eq!(invocations_with("ORPHANMARK").len(), 2, "the review ran both times");
}

#[tokio::test]
async fn a_push_kwant_couldnt_check_waits_for_the_person_and_is_checked_again_after_ten_minutes() {
    let env = setup().await;
    let space = space_of_a(&env).await;
    env.state.db.put_dev_mode(&space, true, "demo-org/demo-app", "main", None, None).await.unwrap();
    let folder = repo(&env, "recheck");
    git(&folder, &["checkout", "-q", "-b", "juno-recheck"]);
    let sha = commit(&folder, "src/widgets.rs", &format!("{}pub fn count() -> u32 {{ 4 }}\n", clean_review("RECHECKMARK")), "Count widgets");
    let key = folder.canonicalize().unwrap().to_string_lossy().into_owned();
    // The card stored on kwant.jumpin.games (0.12.19), before the fix
    let live = json!({"auto_retried": true, "branch": "juno-recheck", "head_sha": sha, "kind": "prepush",
        "error": "the push shares no history with main (Couldn’t read this repo.)",
        "blockers": [{"file": null, "line": null, "severity": "high", "source": "kwant", "title": "kwant couldn't check this push: the push shares no history with main (Couldn’t read this repo.)"}]});
    let db = &env.state.db;
    let stuck = db.insert_prepush_card(&space, &env.a, &key, "juno-recheck", &sha, CHECKING, None, false).await.unwrap().unwrap();
    db.finish_prepush_card(&stuck.id, PREPUSH_FAILED, &live.to_string()).await.unwrap().unwrap();

    // It waits for the person, says so plainly, and never asks them for a token
    let (_, v) = call(&env.app, "GET", &format!("/api/dev/prepush/{}", stuck.id), None).await;
    assert_eq!((v["needs_you"].clone(), v["fixing"].clone(), v["couldnt_check"].clone()), (json!(true), json!(false), json!(true)), "{v}");
    let text = prepush::gate(&env.state, &env.a, "git push", &folder).await.expect("held");
    assert!(text.contains("couldn't check this push") && text.contains("don't ask the person for a token"), "{text}");
    assert!(!text.contains("runs it again by itself"), "{text}");
    assert_eq!(db.prepush_cards(&space, 10).await.unwrap().len(), 1, "a fresh card isn't checked again on every push");

    // Ten minutes on, the bot's push of the same commit checks it again, and this time it goes
    db.age_prepush_card(&stuck.id, prepush::RECHECK_MS + 1_000).await.unwrap();
    assert!(prepush::gate(&env.state, &env.a, "git push", &folder).await.is_some(), "a new check");
    let row = settled_sha(&env, &space, &sha).await;
    assert_ne!(row.id, stuck.id, "a new card");
    assert_eq!(row.status, CLEAR, "{:?}", row.card);
    assert_eq!(prepush::gate(&env.state, &env.a, "git push", &folder).await, None);
}

// ---- prepush-wait-closes-with-card (Dec 18 live watch) ----
// StudioLead asked "Blocked: pushing `feat/song-board-land` is waiting on you on the pre-push card
// …" (Dec 17 06:13); Oleks pressed Push anyway on a later card of that branch (Dec 18 05:56), and
// kwant still reminded him at 06:13 and kept the question in Needs you. Settling a pre-push card
// of a branch now closes what that bot asked the person about the branch's pre-push card.

/// What bot `kwant` waits on the person for: a question card with its waiting row (`card` true)
/// or a plain `Blocked: …` item, in thread `chat` of its direct chat (one plain item per chat).
/// `due` puts its one reminder in the past. Returns `(question id, waiting id)`.
async fn waits_on(env: &Env, kwant: &str, chat: &str, text: &str, card: bool, due: bool) -> (Option<String>, String) {
    use kwnt::db::questions::QuestionPlace;
    use kwnt::db::waiting::NewWaitingItem;
    let place = QuestionPlace { kwant_id: kwant.into(), direct_kwant_id: Some(kwant.into()), thread_id: Some(chat.into()), ..Default::default() };
    let q = match card {
        true => Some(env.state.db.create_question(&place, text, &["Done".into(), "Not yet".into()]).await.unwrap()),
        false => None,
    };
    let item = NewWaitingItem {
        kwant_id: kwant.into(),
        channel_id: None,
        direct_kwant_id: Some(kwant.into()),
        thread_id: Some(chat.into()),
        question_id: q.as_ref().map(|q| q.id.clone()),
        message_id: None,
        question: text.into(),
        due_at: due.then(|| chrono::Utc::now() - chrono::Duration::minutes(1)),
    };
    let w = env.state.db.add_waiting(&item).await.unwrap().expect("a new waiting item");
    (q.map(|q| q.id), w.id)
}

async fn question_status(env: &Env, id: &Option<String>) -> String {
    env.state.db.get_question(id.as_deref().unwrap()).await.unwrap().unwrap().status
}

async fn waiting_status(env: &Env, id: &str) -> String {
    env.state.db.get_waiting(id).await.unwrap().unwrap().status
}

/// The ids of the `waiting_updated` close events on `rx` so far, with their reason.
fn closes_seen(rx: &mut tokio::sync::broadcast::Receiver<RuntimeEvent>) -> Vec<(String, String)> {
    let mut seen = Vec::new();
    while let Ok(e) = rx.try_recv() {
        if let RuntimeEvent::WaitingUpdated { item } = e {
            if item["status"] == "closed" {
                seen.push((item["id"].as_str().unwrap_or("").to_string(), item["reason"].as_str().unwrap_or("").to_string()));
            }
        }
    }
    seen
}

const LIVE_ASK: &str = "Blocked: pushing `juno-land` is waiting on you on the pre-push card in kwant (the push shares no history with main). \
    Accept or dismiss it there and say continue, and I'll open the PR.";

#[tokio::test]
async fn push_anyway_closes_the_bots_question_about_that_branchs_pre_push_card_and_no_reminder_goes() {
    let env = setup().await;
    let space = space_of_a(&env).await;
    env.state.db.put_dev_mode(&space, true, "demo-org/demo-app", "main", None, None).await.unwrap();
    let folder = repo(&env, "landwait");
    // T0: card A of juno-land is blocked, and the bot asks the person about it (due already)
    let card_a = blocked_card(&env, &space, &folder, "juno-land", "LANDMARK").await;
    let asked = waits_on(&env, &env.a, "t-land", LIVE_ASK, true, true).await;
    // These stay open: another branch (a longer name), another bot's ask about the same branch,
    // and the bot's ask about the branch that isn't about its pre-push card
    let other_branch = waits_on(&env, &env.a, "t-land2", "Blocked: pushing `juno-land-2` is waiting on you on the pre-push card.", true, true).await;
    let other_bot = waits_on(&env, &env.b, "t-landb", LIVE_ASK, true, false).await;
    let no_card = waits_on(&env, &env.a, "t-token", "Blocked: pushing `juno-land` needs your GitHub token first.", true, false).await;

    // T1: the person presses Push anyway on card A (kwant can't push it: no GitHub connection)
    let mut rx = env.state.event_sender.subscribe();
    let (s, v) = call(&env.app, "POST", &format!("/api/dev/prepush/{}/override", card_a.id), Some(json!({"reason": "the branch is new, push it anyway"}))).await;
    assert_eq!((s.as_u16(), v["status"].as_str()), (200, Some(OVERRIDDEN)), "{v}");
    assert_eq!(question_status(&env, &asked.0).await, "cancelled", "the question closes with the card");
    assert_eq!(waiting_status(&env, &asked.1).await, "closed");
    assert_eq!(closes_seen(&mut rx), [(asked.1.clone(), "answered".to_string())], "one close event, for that item only");

    // The bot asks again after T1 (a plain Blocked line); card B of the same branch comes later
    // (T2), so the ask predates the card the person settles (T3), as on the live server
    let again = waits_on(&env, &env.a, "t-land", "Blocked: pushing juno-land still waits on you on the pre-push card: GitHub said no.", false, true).await;
    tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    let sha_b = commit(&folder, "src/more.rs", "pub fn more() {}\n", "More");
    assert!(prepush::gate(&env.state, &env.a, "git push origin juno-land", &folder).await.is_some());
    let card_b = settled_sha(&env, &space, &sha_b).await;
    assert_eq!(card_b.status, BLOCKED, "{card_b:?}");
    assert!(env.state.db.get_waiting(&again.1).await.unwrap().unwrap().created_at.timestamp_millis() < card_b.created_at);
    assert_eq!(waiting_status(&env, &again.1).await, "open", "a new blocked card of the branch settles nothing");
    let (s, v) = call(&env.app, "POST", &format!("/api/dev/prepush/{}/override", card_b.id), Some(json!({"reason": "the branch is new, push it anyway"}))).await;
    assert_eq!((s.as_u16(), v["status"].as_str()), (200, Some(OVERRIDDEN)), "{v}");
    assert_eq!(waiting_status(&env, &again.1).await, "closed");
    assert_eq!(closes_seen(&mut rx), [(again.1.clone(), "answered".to_string())]);

    // The others are untouched
    for (q, w) in [&other_branch, &other_bot, &no_card] {
        assert_eq!(question_status(&env, q).await, "open");
        assert_eq!(waiting_status(&env, w).await, "open");
    }
    // Reminders fall due: only the one still waiting (another branch) is taken to be sent
    kwnt::server::waiting::run_due(&env.state, chrono::Utc::now()).await;
    assert_eq!(waiting_status(&env, &other_branch.1).await, "reminded");
    assert_eq!(waiting_status(&env, &asked.1).await, "closed");
    assert_eq!(waiting_status(&env, &again.1).await, "closed");
}

#[tokio::test]
async fn run_the_checks_again_closes_the_bots_question_about_that_branchs_pre_push_card() {
    let env = setup().await;
    let space = space_of_a(&env).await;
    env.state.db.put_dev_mode(&space, true, "demo-org/demo-app", "main", None, None).await.unwrap();
    let folder = repo(&env, "retrywait");
    let card = blocked_card(&env, &space, &folder, "juno-land", "RETRYWAITMARK").await;
    let asked = waits_on(&env, &env.a, "t-retry", LIVE_ASK, true, true).await;
    let plain = waits_on(&env, &env.a, "t-retry-plain", "Blocked: `juno-land` waits on you on the prepush card.", false, true).await;
    let other_bot = waits_on(&env, &env.b, "t-retry-b", LIVE_ASK, false, false).await;

    let (s, v) = call(&env.app, "POST", &format!("/api/dev/prepush/{}/retry", card.id), None).await;
    assert_eq!((s.as_u16(), v["status"].as_str()), (200, Some("retried")), "{v}");
    assert_eq!(question_status(&env, &asked.0).await, "cancelled");
    assert_eq!(waiting_status(&env, &asked.1).await, "closed");
    assert_eq!(waiting_status(&env, &plain.1).await, "closed");
    assert_eq!(waiting_status(&env, &other_bot.1).await, "open", "another bot's ask stays");
    assert_eq!(kwnt::server::waiting::run_due(&env.state, chrono::Utc::now()).await, 0, "no reminder goes");
}

#[tokio::test]
async fn a_later_clear_card_of_the_branch_closes_the_bots_question_and_a_blocked_one_does_not() {
    let env = setup().await;
    let space = space_of_a(&env).await;
    env.state.db.put_dev_mode(&space, true, "demo-org/demo-app", "main", None, None).await.unwrap();
    let folder = repo(&env, "clearwait");
    blocked_card(&env, &space, &folder, "juno-land", "CLEARWAITMARK").await;
    let asked = waits_on(&env, &env.a, "t-clear", LIVE_ASK, true, true).await;
    let push = "git push origin juno-land";

    // A newer commit that is still blocked supersedes the card but settles nothing
    let still = commit(&folder, "src/more.rs", "pub fn more() {}\n", "More");
    assert!(prepush::check_command(&env.state, &env.a, push, &folder).await.is_err());
    assert_eq!(settled_sha(&env, &space, &still).await.status, BLOCKED);
    assert_eq!(question_status(&env, &asked.0).await, "open");

    // The bot brings the test back: its card comes back clear, and the question closes
    let fixed = commit(&folder, TEST_FILE, TEST_BODY, "Bring the test back");
    assert!(prepush::check_command(&env.state, &env.a, push, &folder).await.is_err(), "checking first");
    assert_eq!(settled_sha(&env, &space, &fixed).await.status, CLEAR);
    let mut status = String::new();
    for _ in 0..50 {
        status = question_status(&env, &asked.0).await;
        if status != "open" {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    assert_eq!(status, "cancelled");
    // The check runs in the background and closes the waiting item just after the question, so
    // a test that saw the question closed waits for the item too
    let mut waiting = String::new();
    for _ in 0..50 {
        waiting = waiting_status(&env, &asked.1).await;
        if waiting != "open" {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    assert_eq!(waiting, "closed");
    assert_eq!(kwnt::server::waiting::run_due(&env.state, chrono::Utc::now()).await, 0, "no reminder goes");
}

// ---- prepush-yes (Dec 18, question 7ee558e5 and card pp_89a600e1): a team bot asked the person
// whether a held push may go, the person said yes, and kwant did nothing with it ----

/// Puts `lead` and `members` in one team in `space`.
async fn team_of(env: &Env, space: &str, lead: &str, members: &[&str]) {
    let team = kwnt::db::models::NewTeam {
        name: format!("team-{lead}"),
        description: None,
        icon: None,
        lead_kwant_id: lead.into(),
        member_kwants: members.iter().map(|m| m.to_string()).collect(),
        workspace_path: None,
        repo_url: None,
    };
    env.state.db.create_team(&kwnt::db::spaces::SpaceId::new(space), &team).await.unwrap();
}

const YES_CHOICES: [&str; 3] = ["Yes, let it push and merge", "Run one more review first, then push", "Not now"];

/// `kwant` asks the person `text` in its own chat, with the three choices StudioLead gave.
async fn asks(env: &Env, kwant: &str, text: &str) -> String {
    use kwnt::db::questions::QuestionPlace;
    let place = QuestionPlace { kwant_id: kwant.into(), direct_kwant_id: Some(kwant.into()), ..Default::default() };
    let choices: Vec<String> = YES_CHOICES.iter().map(|c| c.to_string()).collect();
    env.state.db.create_question(&place, text, &choices).await.unwrap().id
}

/// The person taps choice `i` on question `id`'s card.
async fn taps(env: &Env, id: &str, i: usize) {
    let (s, v) = call(&env.app, "POST", &format!("/api/questions/{id}/answer"), Some(json!({"choice": i}))).await;
    assert_eq!(s.as_u16(), 200, "{v}");
}

async fn card_now(env: &Env, id: &str) -> kwnt::db::dev_prepush::PrepushRow {
    env.state.db.prepush_card(id).await.unwrap().unwrap()
}

/// kwant's note on a yes in chat `context`.
async fn yes_notes(env: &Env, context: &str) -> Vec<String> {
    messages(env, context).await.into_iter().filter(|m| m.sender_role == "system" && m.meta.as_deref().is_some_and(|x| x.contains("prepush_yes"))).map(|m| m.text).collect()
}

#[tokio::test]
async fn a_yes_to_a_team_bots_question_about_a_held_push_lets_that_commit_go_and_only_that_commit() {
    let env = setup().await;
    let space = space_of_a(&env).await;
    env.state.db.put_dev_mode(&space, true, "demo-org/demo-app", "main", None, None).await.unwrap();
    let folder = repo(&env, "yesgo");
    // 21:56: AudioBackend's (bot a) push of feat/layers-backend is held
    let card = blocked_card(&env, &space, &folder, "feat/layers-backend", "YESGOMARK").await;
    let author = env.state.db.get_kwant(&env.a).await.unwrap().unwrap().name;
    let ask = format!(
        "{author}'s push of `feat/layers-backend` is held: kwant has handed the decision to you. Let the push go through so {author} can open the PR and merge it?"
    );

    // Bot b is in no team with a yet (a fresh install seeds @helpers with every bot: QA B1, Dec
    // 19), so its question, and the person's yes, change nothing
    for t in env.state.db.list_teams(&kwnt::db::spaces::SpaceId::new(space.as_str())).await.unwrap() {
        assert!(env.state.db.delete_team(&t.id).await.unwrap());
    }
    let q = asks(&env, &env.b, &ask).await;
    taps(&env, &q, 0).await;
    assert_eq!(card_now(&env, &card.id).await.status, BLOCKED, "a bot in another team");

    team_of(&env, &space, &env.b, &[&env.a]).await;
    // Not a yes: "Run one more review first, then push", "Not now", a typed "yes, but after CI"
    for i in [1, 2] {
        let q = asks(&env, &env.b, &ask).await;
        taps(&env, &q, i).await;
    }
    // Typed answers that start like a yes but say no or ask something back (QA B2)
    for typed in ["yes, but after CI is green", "ok, cancel the push", "ok what is the blocker?", "yes when CI is green"] {
        let q = asks(&env, &env.b, &ask).await;
        let (s, _) = call(&env.app, "POST", &format!("/api/questions/{q}/answer"), Some(json!({"text": typed}))).await;
        assert_eq!(s.as_u16(), 200);
        assert_eq!(card_now(&env, &card.id).await.status, BLOCKED, "typed {typed:?}");
    }
    // A yes to a question about stopping the push (QA F3)
    let q = asks(&env, &env.b, &format!("Shall I cancel {author}'s push of feat/layers-backend and delete the branch?")).await;
    taps(&env, &q, 0).await;
    // A yes about another branch (a longer name that starts the same)
    let q = asks(&env, &env.b, &ask.replace("feat/layers-backend", "feat/layers-backend-squash")).await;
    taps(&env, &q, 0).await;
    // A yes that didn't come from the person's own tap (a default, a stage answer)
    let q = asks(&env, &env.b, &ask).await;
    assert!(kwnt::server::questions::answer_with(&env.state, &q, YES_CHOICES[0]).await.is_some());
    let row = card_now(&env, &card.id).await;
    assert_eq!((row.status.as_str(), row.overridden_by.as_deref()), (BLOCKED, None), "nothing let it go: {row:?}");
    assert!(yes_notes(&env, &env.a).await.is_empty());

    // 22:12: the lead (bot b, same team) asks, and the person taps "Yes, let it push and merge"
    let q = asks(&env, &env.b, &ask).await;
    taps(&env, &q, 0).await;
    let row = card_now(&env, &card.id).await;
    // No GitHub connection here, so kwant can't send it itself: the card is overridden, exactly
    // as after Push anyway, and the bot's own push of that commit goes
    assert_eq!((row.status.as_str(), row.overridden_by.as_deref()), (OVERRIDDEN, Some("person")), "{row:?}");
    let reason = row.override_reason.clone().unwrap_or_default();
    assert!(reason.contains("\"Yes, let it push and merge\"") && reason.contains(&q), "the reason quotes the answer and the question: {reason}");
    let push = "git push origin feat/layers-backend";
    let pass = prepush::check_command(&env.state, &env.a, push, &folder).await.expect("the yes lets that commit go");
    let grant = pass.grant.clone().expect("a grant, as Push anyway gives");
    assert_eq!((grant.kind.as_str(), grant.card_id.as_str()), ("override", card.id.as_str()));
    // Both bots hear it covers that commit only
    let sha: String = card.head_sha.chars().take(8).collect();
    for chat in [&env.b, &env.a] {
        let notes = yes_notes(&env, chat).await;
        assert_eq!(notes.len(), 1, "{chat}: {notes:?}");
        assert!(notes[0].contains(&format!("The yes covers {sha} only; a new commit (a rebase or squash) is reviewed again.")), "{}", notes[0]);
        assert!(notes[0].contains(&author) && notes[0].contains("feat/layers-backend"), "{}", notes[0]);
    }

    // 22:13: a rebased commit is a new commit: reviewed again, and the yes doesn't cover it
    let _ = prepush::use_up(&env.state, &pass).await;
    let new_sha = commit(&folder, "src/rebased.rs", "pub fn rebased() {}\n", "Rebased");
    assert!(prepush::gate(&env.state, &env.a, push, &folder).await.is_some(), "the new commit waits for its own card");
    let next = settled_sha(&env, &space, &new_sha).await;
    assert_eq!((next.status.as_str(), next.overridden_by.as_deref()), (BLOCKED, None), "{next:?}");
    assert!(prepush::check_command(&env.state, &env.a, push, &folder).await.is_err());
}

#[tokio::test]
async fn a_yes_that_names_only_the_author_lets_its_one_held_push_go() {
    let env = setup().await;
    let space = space_of_a(&env).await;
    env.state.db.put_dev_mode(&space, true, "demo-org/demo-app", "main", None, None).await.unwrap();
    team_of(&env, &space, &env.b, &[&env.a]).await;
    let folder = repo(&env, "yesname");
    let card = blocked_card(&env, &space, &folder, "juno-yes-name", "YESNAMEMARK").await;
    let author = env.state.db.get_kwant(&env.a).await.unwrap().unwrap().name;
    // A question that names only the author and "push", but not that it is held, doesn't count
    // (QA F3: "Should AudioBackend push back the release to Monday?"), nor one that asks to hold it
    for text in [
        format!("Let the push go through so {author} can open the PR and merge it?"),
        format!("Should {author} push back the release to Monday?"),
        // Held, but a yes would mean "fix it first" (QA F4)
        format!("{author}'s push is held. Should {author} fix the blocker first?"),
    ] {
        let q = asks(&env, &env.b, &text).await;
        let (s, _) = call(&env.app, "POST", &format!("/api/questions/{q}/answer"), Some(json!({"text": "ok"}))).await;
        assert_eq!(s.as_u16(), 200);
        assert_eq!(card_now(&env, &card.id).await.status, BLOCKED, "{text}");
    }
    // Wording like 7ee558e5's: no branch, the author, "push" and "held" (or kwant's own "handed")
    let q = asks(&env, &env.b, &format!("{author}'s push is held: kwant has handed the decision to you. Let the push go through so {author} can open the PR and merge it?")).await;
    let (s, _) = call(&env.app, "POST", &format!("/api/questions/{q}/answer"), Some(json!({"text": "ok"}))).await;
    assert_eq!(s.as_u16(), 200);
    let row = card_now(&env, &card.id).await;
    assert_eq!(row.status, OVERRIDDEN, "{row:?}");
    // A question about something else that names the author doesn't count
    let folder2 = repo(&env, "yesname2");
    let card2 = blocked_card(&env, &space, &folder2, "juno-yes-name-2", "YESNAME2MARK").await;
    let q = asks(&env, &env.b, &format!("Should {author} rename the widgets file?")).await;
    taps(&env, &q, 0).await;
    assert_eq!(card_now(&env, &card2.id).await.status, BLOCKED);
}

#[test]
fn what_counts_as_a_yes_to_a_held_push() {
    // Tapped: the bot's own choices
    assert!(prepush::says_go(YES_CHOICES[0], true));
    for c in &YES_CHOICES[1..] {
        assert!(!prepush::says_go(c, true), "{c}");
    }
    for a in ["Yes, let it push and merge", "Yes, let it push and merge.", "yes", "Yes.", "YES!!", "Yep, go", "OK", "go ahead", "Push anyway", "Sure, push it", "Approved", "ok please push it"] {
        assert!(prepush::says_go(a, false), "typed {a}");
    }
    for a in ["Run one more review first, then push", "Not now", "no", "Yes, but after CI", "yes, wait for Rigel", "Don't push", "later", "review again", "", "👍", "nope", "nah", "no way"] {
        assert!(!prepush::says_go(a, false), "typed {a}");
    }
    // QA B2 (Dec 19, qa/answers.tsv): 31 typed answers that start like a yes and are not one
    let not_go = [
        "ok, cancel the push",
        "OK, drop it",
        "go back and fix the blocker",
        "ok what is the blocker?",
        "Okay, so why is it held?",
        "yes, fix the blocker and then push",
        "sure, once Rigel has looked",
        "yes when CI is green",
        "ok, tomorrow",
        "yes if the tests pass",
        "ok, abort",
        "yes, revert it",
        "ok let me think",
        "ok, never",
        "yes?",
        "go away",
        "y tho",
        "OK. Nope.",
        "ok, can you show me the diff",
        "push it to a new branch",
        "let it go, close the PR",
        "ok skip this one",
        "yes to the squash branch only",
        "Yes, the other one",
        "yes, merge without pushing",
        "ok, ask Ada",
        "approve nothing",
        "Ok I will look tonight",
        "Ok, cannot decide",
        "yes, cancel",
        "OK then reject it",
    ];
    assert_eq!(not_go.len(), 31);
    for a in not_go {
        assert!(!prepush::says_go(a, false), "typed {a}");
    }
    // A bot's choice that stops the push is not a go either
    for c in ["Yes, cancel the push", "OK, drop it", "Yes?"] {
        assert!(!prepush::says_go(c, true), "tapped {c}");
    }
    // QA F4 (Dec 19, qa/recheck-answers-new.out): a bot's choice that starts with a yes but holds
    // the push or makes it wait
    for c in [
        "Yes, keep it held",
        "Yes, fix it first",
        "Yes, send it back to AudioBackend",
        "Yes, rework it",
        "Yes, once CI is green",
        "Yes, tomorrow",
        "OK, hold it",
        "Yes, squash and push that",
        "Go back to AudioBackend",
        "Yes, block it",
        "Yes, keep it blocked",
        "Okay, I'll look myself",
        "Yes, ask Rigel",
        "Push to a new branch",
        "No, push anyway",
        "Fix it, then push",
        "Yes, when Rigel is done",
        "Yes, if CI passes",
    ] {
        assert!(!prepush::says_go(c, true), "tapped {c}");
    }
    for c in ["Yes", "Yes, push it", "Push anyway", "Let it push", "Approve", "Yes, let it push and merge", "Go ahead"] {
        assert!(prepush::says_go(c, true), "tapped {c}");
    }
    // QA F5 (Dec 19, qa/recheck2-answers-fresh.tsv): a bot's choice under a go question that is
    // about something else, or holds a no-symbol, is not a go either
    for c in ["Yes, on Monday", "Yes, in an hour", "Yes, next week", "Yes, with changes", "Yes, reassign it to Lin", "Yes, rewrite the test", "Yes, open a ticket", "Yes, escalate to Ada", "Yes, try a different approach", "Yes, re-run CI", "Ok, I'll decide", "Yes, pause AudioBackend", "Sure, show me the diff", "Yes, split it up", "Go ahead and rework it", "Go ahead and reassign it", "yes 👎", "yes ❌", "ok :("] {
        assert!(!prepush::says_go(c, true), "tapped {c}");
    }
    for c in ["Yes, let it go", "Yes, push anyway", "OK, let it through", "Go ahead and push", "Yes, go ahead", "Sure", "yes do it", "ok, merge it", "Yes please, push it", "Yes — push it"] {
        assert!(prepush::says_go(c, true), "tapped {c}");
    }
    // QA N3: a filler word on its own, or a yes with a no-symbol after it, is no answer
    for a in ["and", "it", "please", "do", "let", "anyway", "merge", "push", "yes 👎", "yes ❌", "ok :(", "yes/no", "ok - no", "OK 2", "да"] {
        assert!(!prepush::says_go(a, false), "typed {a}");
    }
    for a in ["let it go", "do it", "merge it", "ok!", "Okay.", "yes please", "go", "ok go ahead and merge it", "yes, push", "approved", "Push anyway"] {
        assert!(prepush::says_go(a, false), "typed {a}");
    }
}

// prepush-yes QA F4 / T1 (Dec 19): the person answers "Yes" to a team bot's question that names
// the held push but asks the opposite ("Should AudioBackend fix the test before pushing?"), or
// asks a go-ahead for something else ("I plan to reassign the task to Lin. Go ahead?", QA F6); the
// card stays held. Then a yes to "Let it go?" does let it go.
#[tokio::test]
async fn a_yes_to_a_question_that_asks_to_hold_the_push_keeps_it_held() {
    use kwnt::db::questions::QuestionPlace;
    let env = setup().await;
    let space = space_of_a(&env).await;
    env.state.db.put_dev_mode(&space, true, "demo-org/demo-app", "main", None, None).await.unwrap();
    team_of(&env, &space, &env.b, &[&env.a]).await;
    let folder = repo(&env, "yesopposite");
    let card = blocked_card(&env, &space, &folder, "feat/layers-backend", "YESOPPMARK").await;
    let author = env.state.db.get_kwant(&env.a).await.unwrap().unwrap().name;
    let place = QuestionPlace { kwant_id: env.b.clone(), direct_kwant_id: Some(env.b.clone()), ..Default::default() };
    let yes_no: Vec<String> = vec!["Yes".into(), "No".into()];
    let opposite = [
        format!("{author}'s push of `feat/layers-backend` is held on \"A test was switched off\". Should {author} fix the test before pushing?"),
        format!("{author}'s push of feat/layers-backend is held. Shall I keep it held until CI is green?"),
        format!("Card {} is held. Should {author} rework it?", card.id),
        format!("{author}'s push is held. Should {author} fix the blocker first?"),
        // QA F6 (P3a, P3b): a plan, then a go-ahead; a different commit, then push
        format!("{author}'s push of feat/layers-backend is held. I plan to reassign the task to Lin. Go ahead?"),
        format!("{author}'s push of feat/layers-backend is held. Should {author} amend the commit and push anyway?"),
        // QA F7: a long dash before a space; QA F8: "it" after a plan, "with" a second thing
        format!("{author}'s push of feat/layers-backend is held \u{2014} kwant has handed the decision to you. Should {author} fix the test first?"),
        format!("{author}'s push of feat/layers-backend is held. {author} is about to amend the commit. Let it go through?"),
        format!("{author}'s push of feat/layers-backend is held. Let it go through with the release?"),
    ];
    for text in &opposite {
        // Tapped "Yes", then typed "Yes"
        let q = env.state.db.create_question(&place, text, &yes_no).await.unwrap().id;
        taps(&env, &q, 0).await;
        assert_eq!(card_now(&env, &card.id).await.status, BLOCKED, "tapped Yes: {text}");
        let q = env.state.db.create_question(&place, text, &yes_no).await.unwrap().id;
        let (s, v) = call(&env.app, "POST", &format!("/api/questions/{q}/answer"), Some(json!({"text": "Yes"}))).await;
        assert_eq!(s.as_u16(), 200, "{v}");
        assert_eq!(card_now(&env, &card.id).await.status, BLOCKED, "typed Yes: {text}");
    }
    // A go question, but the tapped choice makes the yes wait
    let go = format!("{author}'s push of feat/layers-backend is held. Let it go?");
    let later: Vec<String> = vec!["Yes, once CI is green".into(), "No".into()];
    let q = env.state.db.create_question(&place, &go, &later).await.unwrap().id;
    taps(&env, &q, 0).await;
    let row = card_now(&env, &card.id).await;
    assert_eq!((row.status.as_str(), row.overridden_by.as_deref()), (BLOCKED, None), "{row:?}");
    assert!(yes_notes(&env, &env.a).await.is_empty());

    // The same card, asked to let it go: a plain "Yes" does
    let q = env.state.db.create_question(&place, &go, &yes_no).await.unwrap().id;
    taps(&env, &q, 0).await;
    let row = card_now(&env, &card.id).await;
    assert_eq!((row.status.as_str(), row.overridden_by.as_deref()), (OVERRIDDEN, Some("person")), "{row:?}");
}

// ---------------------------------------------------------------------------------------------
// cleared-answer-stays-with-the-branch: a finding the bot answered, and the review let go, came back
// at a later commit of the branch, because that review sees only the diff. It now gets the answer too.

/// How the reviewer's list of what was answered on the branch's earlier pushes starts.
const EARLIER: &str = "Answered earlier on this branch";

/// A commit pushed to `branch` whose review lists `highs` as high findings. `answers`: the commit's
/// `Prepush-Answer:` lines. Its settled card, and the one prompt its reviewer got.
async fn push_reviewed(env: &Env, space: &str, folder: &Path, branch: &str, marker: &str, highs: &[&str], answers: &[&str]) -> (kwnt::db::dev_prepush::PrepushRow, String) {
    let findings: Vec<Value> = highs
        .iter()
        .map(|t| json!({"severity": "high", "title": t, "file": "src/note.rs", "line": 1, "detail": "It breaks.", "fix": "Change it."}))
        .collect();
    let reply = json!({"intent": {"asked": "Write a note", "rows": [{"state": "ok", "text": "Writes it"}]}, "findings": findings});
    let code = format!("// {marker}\n// REPLYTEXT:{}\npub fn note() {{}}\n", base64::engine::general_purpose::STANDARD.encode(reply.to_string()));
    // The lines go under the first one: a prompt shows only that, as the push's title
    let message = answers.iter().fold("Write a note\n".to_string(), |m, a| format!("{m}\nPrepush-Answer: {a}"));
    let sha = commit(folder, "src/note.rs", &code, &message);
    assert!(prepush::gate(&env.state, &env.a, &format!("git push origin HEAD:{branch}"), folder).await.is_some(), "a new commit waits for its card");
    let row = settled_sha(env, space, &sha).await;
    let mut prompts = invocations_with(marker);
    assert_eq!(prompts.len(), 1, "one reviewer turn for {marker}");
    (row, prompts.remove(0))
}

/// A repo in Dev mode, on its own branch.
async fn dev_repo(env: &Env, name: &str) -> (String, std::path::PathBuf) {
    let space = space_of_a(env).await;
    let folder = repo(env, name);
    git(&folder, &["checkout", "-q", "-b", "juno-work"]);
    env.state.db.put_dev_mode(&space, true, "demo-org/demo-app", "main", None, None).await.unwrap();
    (space, folder)
}

/// A settled card of a space, folder and branch, saved as it stands: `reviewed` by a reviewer or not.
async fn saved_card(env: &Env, [space, folder, branch]: [&str; 3], n: usize, reviewed: bool, blockers: Value, answers: Value) {
    let db = &env.state.db;
    let row = db.insert_prepush_card(space, &env.a, folder, branch, &format!("{n:040x}"), CHECKING, None, false).await.unwrap().expect("made");
    let status = if blockers == json!([]) { CLEAR } else { BLOCKED };
    let card = json!({"kind": "prepush", "fresh_eyes": {"checked": reviewed}, "blockers": blockers, "answers": answers});
    db.finish_prepush_card(&row.id, status, &card.to_string()).await.unwrap().expect("finished");
}

#[tokio::test]
async fn an_answer_a_review_let_go_reaches_the_review_of_the_next_push() {
    let env = setup().await;
    let (space, folder) = dev_repo(&env, "answer-stays").await;
    let title = "The note has no owner";

    let (first, prompt) = push_reviewed(&env, &space, &folder, "juno-stays", "STAYSONE", &[title], &[]).await;
    assert_eq!(first.status, BLOCKED, "{first:?}");
    assert!(!prompt.contains(EARLIER), "nothing was answered yet: {prompt}");
    // Answered: this push's own answers are the list they always were
    let (second, prompt) = push_reviewed(&env, &space, &folder, "juno-stays", "STAYSTWO", &[], &["The note has no owner: the table fills it in"]).await;
    assert_eq!(second.status, CLEAR, "{second:?}");
    assert!(prompt.contains("the author said: the table fills it in") && !prompt.contains(EARLIER), "{prompt}");
    assert_eq!(card_of(&second)["answers"][0]["verdict"], "cleared");

    // The next commit says nothing about it, and its review still hears the answer
    let (third, prompt) = push_reviewed(&env, &space, &folder, "juno-stays", "STAYSTHREE", &[], &[]).await;
    assert_eq!((third.status.as_str(), third.tries), (CLEAR, 1), "{third:?}");
    let (_, list) = prompt.split_once(EARLIER).expect("the reviewer gets the earlier answer");
    assert!(list.contains("- The note has no owner: the author said: the table fills it in"), "{list}");
    assert!(!prompt.contains("An earlier try of this push"), "this push answered nothing itself: {prompt}");
    assert!(card_of(&third).get("answers").is_none(), "nor does its card say it did");
    assert_eq!(card_of(&second)["answers"][0]["source"], "review");
}

#[tokio::test]
async fn an_answer_a_review_let_go_is_kept_when_another_finding_blocks_that_push() {
    let env = setup().await;
    let (space, folder) = dev_repo(&env, "answer-other").await;

    push_reviewed(&env, &space, &folder, "juno-other", "OTHERONE", &["The note has no owner"], &[]).await;
    let (second, _) = push_reviewed(&env, &space, &folder, "juno-other", "OTHERTWO", &["The note is never saved"], &["The note has no owner: the table fills it in"]).await;
    assert_eq!(second.status, BLOCKED, "{second:?}");
    assert_eq!(card_of(&second)["answers"][0]["verdict"], "cleared");

    let (third, prompt) = push_reviewed(&env, &space, &folder, "juno-other", "OTHERTHREE", &[], &[]).await;
    assert_eq!(third.status, CLEAR, "{third:?}");
    let (_, list) = prompt.split_once(EARLIER).expect("the reviewer gets the earlier answer");
    assert!(list.contains("- The note has no owner: the author said: the table fills it in"), "{list}");
    assert!(!list.contains("The note is never saved"), "that one was never answered: {list}");
}

/// The reviewer decides every time: a finding it lists again blocks, whatever was answered before,
/// and from then on the old answer isn't passed on as one a review let go.
#[tokio::test]
async fn a_finding_raised_again_blocks_whatever_was_answered_earlier() {
    let env = setup().await;
    let (space, folder) = dev_repo(&env, "answer-again").await;
    let title = "The note has no owner";

    push_reviewed(&env, &space, &folder, "juno-again", "AGAINONE", &[title], &[]).await;
    push_reviewed(&env, &space, &folder, "juno-again", "AGAINTWO", &[], &["The note has no owner: the table fills it in"]).await;
    let (third, prompt) = push_reviewed(&env, &space, &folder, "juno-again", "AGAINTHREE", &[title], &[]).await;
    assert!(prompt.contains(EARLIER), "the reviewer knew the answer: {prompt}");
    assert_eq!(third.status, BLOCKED, "{third:?}");
    assert_eq!(card_of(&third)["blockers"][0]["title"], title);

    let (_, prompt) = push_reviewed(&env, &space, &folder, "juno-again", "AGAINFOUR", &[], &[]).await;
    assert!(!prompt.contains(EARLIER), "a later review didn't accept it: {prompt}");
}

#[tokio::test]
async fn only_a_review_finding_let_go_on_this_branch_is_passed_on() {
    let env = setup().await;
    let (space, folder) = dev_repo(&env, "answer-only").await;
    let (first, _) = push_reviewed(&env, &space, &folder, "juno-only", "ONLYONE", &[], &[]).await;
    let row = |finding: &str, verdict: &str, source: &str| json!({"finding": finding, "answer": "it's fine", "verdict": verdict, "why": "", "source": source});
    let mut old = row("From an old card", "cleared", "");
    old.as_object_mut().unwrap().remove("source");
    // Oldest first, as they were pushed
    saved_card(&env, [&space, &first.folder, "juno-only"], 1, true, json!([]), json!([row("Let go, then raised again", "cleared", "review")])).await;
    saved_card(&env, [&space, &first.folder, "juno-only"], 2, true, json!([{"source": "review", "severity": "high", "title": "Let go, then raised again"}]), json!([])).await;
    saved_card(&env, [&space, &first.folder, "juno-only"], 3, true, json!([]), json!([
        row("Let go by the review", "cleared", "review"),
        row("Still open", "still_open", "review"),
        row("A test was switched off", "cleared", "tamper"),
        row("One letter off", "cleared", "packages"),
        row("A possible secret", "not_answerable", "gitleaks"),
        row("A risky line", "cleared", "risk"),
        old,
    ])).await;
    saved_card(&env, [&space, &first.folder, "juno-only"], 4, false, json!([]), json!([row("No review ran", "cleared", "review")])).await;
    saved_card(&env, [&space, &first.folder, "juno-elsewhere"], 5, true, json!([]), json!([row("On another branch", "cleared", "review")])).await;

    let (_, prompt) = push_reviewed(&env, &space, &folder, "juno-only", "ONLYTWO", &[], &[]).await;
    let (_, list) = prompt.split_once(EARLIER).expect("the reviewer gets the earlier answer");
    let rows: Vec<&str> = list.lines().filter(|l| l.contains(": the author said: ")).collect();
    assert_eq!(rows, ["- Let go by the review: the author said: it's fine"], "{list}");
}

#[tokio::test]
async fn the_reviewer_gets_the_newest_ten_earlier_answers_one_per_finding() {
    let env = setup().await;
    let (space, folder) = dev_repo(&env, "answer-ten").await;
    let (first, _) = push_reviewed(&env, &space, &folder, "juno-ten", "TENONE", &[], &[]).await;
    for n in 1..=12 {
        let answers = json!([{"finding": format!("Finding {n}"), "answer": format!("answer {n}"), "verdict": "cleared", "why": "", "source": "review"}]);
        saved_card(&env, [&space, &first.folder, "juno-ten"], n, true, json!([]), answers).await;
    }
    // Finding 12 once more, in other letters: its newest answer counts, once
    let answers = json!([{"finding": "FINDING 12", "answer": "a newer answer", "verdict": "cleared", "why": "", "source": "review"}]);
    saved_card(&env, [&space, &first.folder, "juno-ten"], 13, true, json!([]), answers).await;

    let (_, prompt) = push_reviewed(&env, &space, &folder, "juno-ten", "TENTWO", &[], &[]).await;
    let (_, list) = prompt.split_once(EARLIER).expect("the reviewer gets the earlier answers");
    let rows: Vec<&str> = list.lines().filter(|l| l.contains(": the author said: ")).collect();
    let mut want = vec!["- FINDING 12: the author said: a newer answer".to_string()];
    want.extend((3..=11).rev().map(|n| format!("- Finding {n}: the author said: answer {n}")));
    assert_eq!(rows, want, "{list}");
}
