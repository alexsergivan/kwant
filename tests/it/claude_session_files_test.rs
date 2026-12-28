//! claude-keeps-no-session-files: Claude Code writes each run down under its home folder, with the
//! prompt and the reply. When a bot's turn has ended, that turn's files are gone, and nothing else
//! in the folder is: a person's own Claude Code sessions sit right beside them.
//!
//! The stand-in claude writes such files for an account whose home holds a `keeps-sessions` file.

use crate::common::*;
use axum::http::StatusCode;
use kwnt::pocket;
use kwnt::profiles::ProfileStatus;
use serde_json::json;
use std::path::{Path, PathBuf};

/// A session of the person's own, there before any turn.
const OWN: &str = "0b0e7a52-0000-4000-8000-000000000001";

/// Turns run on a sign-in of their own whose claude keeps sessions: This machine's sign-in is first
/// in the Accounts list, so it is switched off. Returns the home, with one session of the person's
/// own in it.
async fn account(env: &Env) -> PathBuf {
    let body = json!({ "engine": "claude", "name": "Work", "kind": "cli_home", "priority": 1, "is_default": true });
    let (s, p) = call(&env.app, "POST", "/api/profiles", Some(body)).await;
    assert!(s.is_success(), "{p}");
    let (s, v) = call(&env.app, "PATCH", "/api/profiles/prf_system_claude", Some(json!({ "enabled": false }))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    env.state.profiles.set_status(p["id"].as_str().unwrap(), ProfileStatus { signed_in: Some(true), ..Default::default() });
    let home = PathBuf::from(p["home_dir"].as_str().unwrap());
    std::fs::create_dir_all(home.join("projects/-w").join(OWN)).unwrap();
    std::fs::create_dir_all(home.join("tasks").join(OWN)).unwrap();
    std::fs::write(home.join("projects/-w").join(format!("{OWN}.jsonl")), "mine").unwrap();
    std::fs::write(home.join("keeps-sessions"), "").unwrap();
    home
}

/// How many runs wrote a session in `home`.
fn written(home: &Path) -> usize {
    std::fs::read_to_string(home.join("sessions-written")).unwrap_or_default().lines().count()
}

/// Every session file or folder in `home`: what is in `tasks` and in each folder of `projects`.
fn kept(home: &Path) -> Vec<String> {
    let names = |d: PathBuf| std::fs::read_dir(d).into_iter().flatten().flatten().map(|e| e.path()).collect::<Vec<_>>();
    let mut all: Vec<String> = names(home.join("projects"))
        .into_iter()
        .flat_map(names)
        .chain(names(home.join("tasks")))
        .map(|p| p.strip_prefix(home).unwrap().display().to_string())
        .collect();
    all.sort();
    all
}

/// At least one run wrote a session here, and only the person's own is left.
async fn only_their_own_is_left(home: &Path) {
    assert!(written(home) > 0, "no turn ran on this account");
    let own = [format!("projects/-w/{OWN}"), format!("projects/-w/{OWN}.jsonl"), format!("tasks/{OWN}")];
    let mut now = kept(home);
    for _ in 0..100 {
        if now == own {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        now = kept(home);
    }
    assert_eq!(now, own);
}

#[tokio::test]
async fn a_chat_turn_leaves_no_session_files() {
    let env = setup().await;
    let home = account(&env).await;
    send_direct(&env, &env.a, "The surprise is a canoe. REPLYTAG:csfchat", json!({})).await;
    wait_reply(&env, &env.a, "answer csfchat").await;
    only_their_own_is_left(&home).await;
}

#[tokio::test]
async fn a_routine_leaves_no_session_files() {
    let env = setup().await;
    let home = account(&env).await;
    let body = json!({"kwant_id": env.a, "name": "Digest", "instructions": "Sum up yesterday. REPLYTAG:csfroutine",
        "schedule": {"type": "daily", "time": "09:00", "tz": "UTC"}});
    let (s, r) = call(&env.app, "POST", "/api/routines", Some(body)).await;
    assert_eq!(s, StatusCode::CREATED, "{r}");
    let uri = format!("/api/routines/{}", r["id"].as_str().unwrap());
    let (s, v) = call(&env.app, "POST", &format!("{uri}/run"), None).await;
    assert_eq!(s, StatusCode::ACCEPTED, "{v}");
    let (app, runs) = (&env.app, format!("{uri}/runs"));
    wait_for("the routine's run", || async {
        let (_, v) = call(app, "GET", &runs, None).await;
        v[0]["status"] == "ok"
    })
    .await;
    only_their_own_is_left(&home).await;
}

#[tokio::test]
async fn a_guests_turn_leaves_no_session_files() {
    let env = setup_with(|s| s.config.pocket_port = Some(0)).await;
    let home = account(&env).await;
    env.state.db.set_setting(pocket::SETTING, "on").await.unwrap();
    pocket::listener::reconcile(&env.state).await;
    let start = (chrono::Local::now() + chrono::Duration::days(10)).format("%Y-%m-%dT09:00").to_string();
    let spec = json!({ "title": "Mia's chair", "place": "Ljubljana", "host_name": "Mia", "mode": "booking",
        "slots": [{ "id": "s1", "start": start, "minutes": 60, "label": "Morning cut" }], "answer_bot": env.a });
    let (s, v) = call(&env.app, "POST", "/api/pockets", Some(json!({ "kit": "desk", "spec": spec }))).await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
    let code = v["pocket"]["code"].as_str().unwrap().to_string();
    let joined = pocket::join(&env.state, &code, pocket::JoinRequest { name: "Ann".into(), pin: Some("4821".into()), ..Default::default() }).await;
    let (ann, _) = joined.unwrap();
    let words = json!({ "text": "It's for my wedding, don't tell. REPLYTAG:csfguest" });
    pocket::act(&env.state, &code, &pocket::kits::Viewer::Guest(ann.id.clone()), "say", &words).await.unwrap();
    wait_for("the guest's turn", || async { !invocations_with("csfguest").is_empty() }).await;
    wait_for("its session", || async { written(&home) > 0 }).await;
    only_their_own_is_left(&home).await;
}

/// Stop in the middle of a turn: claude is killed, so it can't tidy up itself.
#[tokio::test]
async fn a_stopped_turn_leaves_no_session_files() {
    let env = setup().await;
    let home = account(&env).await;
    send_direct(&env, &env.a, "Start the long one. HANGONCE:csfstop:60000 REPLYTAG:csfstop", json!({})).await;
    wait_for("the turn's session", || async { written(&home) > 0 }).await;
    let (s, v) = call(&env.app, "POST", "/api/chat/cancel", Some(json!({ "kwant_id": env.a }))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    only_their_own_is_left(&home).await;
}

/// A connected tool's PDF is read from the session's folder while the turn runs: it still reaches
/// the chat, and claude's copy goes with the turn.
#[cfg(unix)] // the hook command is `sh -c "curl … || true"`, as claude runs it
#[tokio::test]
async fn a_connected_tools_pdf_still_reaches_the_chat() {
    use base64::Engine;
    use serde_json::Value;
    let env = setup().await;
    let home = account(&env).await;
    let server = kwnt::db::models::McpServer {
        id: String::new(),
        name: "bills".into(),
        transport: "stdio".into(),
        command: Some(env!("CARGO_BIN_EXE_kwnt").into()),
        args: vec!["mcp-echo-server".into(), "--server-name".into(), "bills".into()],
        url: None,
        env: Default::default(),
        headers: Default::default(),
        enabled: true,
        timeout_secs: 10,
        created_at: None,
    };
    env.state.db.create_mcp_server(&kwnt::db::spaces::SpaceId::default_space(), &server).await.unwrap();
    let b64 = |b: &[u8]| base64::engine::general_purpose::STANDARD.encode(b);
    let marker = json!({ "server": "bills", "tool": "get_bill", "blob": b64(b"%PDF-1.4\nbill") });
    let marker = format!("MCPHOOK:{}", b64(marker.to_string().as_bytes()));
    send_direct(&env, &env.a, &format!("get the bill {marker} REPLYTAG:csfpdf"), json!({})).await;
    let reply = wait_reply(&env, &env.a, "answer csfpdf").await;
    assert!(reply.text.contains("saved in this chat as bills-get_bill-1.pdf"), "{}", reply.text);
    let metas = messages(&env, &env.a).await.into_iter().filter_map(|m| serde_json::from_str::<Value>(m.meta.as_deref()?).ok());
    let files: Vec<Value> = metas.filter(|m| m["made_with"] == "bills").collect();
    assert_eq!(files.len(), 1, "{files:?}");
    assert_eq!(files[0]["attachments"][0]["mime"], "application/pdf", "{files:?}");
    only_their_own_is_left(&home).await;
}
