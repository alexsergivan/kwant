//! A team's repo link is shown in its plain form: in the API's team replies and in what a turn is
//! told. What was typed stays stored, the first clone uses it, and a save that sends the shown form
//! back leaves it alone. The values here are made up; nothing outside this computer is called.

use crate::common;

use base64::Engine;
use common::*;
use kwnt::db::spaces::SpaceId;
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::sync::{Arc, Mutex};

const MADE_UP: &str = "not-a-real-one";
/// Port 9 is closed, so a clone of it ends at once.
const TYPED: &str = "http://name:not-a-real-one@127.0.0.1:9/acme/web.git";
const PLAIN: &str = "http://127.0.0.1:9/acme/web.git";

fn body(env: &Env, name: &str, link: Option<&str>) -> Value {
    json!({"name": name, "lead_kwant_id": env.a, "member_kwants": [env.a, env.b], "repo_url": link})
}

async fn create(env: &Env, name: &str, link: &str) -> Value {
    let (s, v) = call(&env.app, "POST", "/api/teams", Some(body(env, name, Some(link)))).await;
    assert!(s.is_success(), "{s} {v}");
    v
}

async fn save(env: &Env, id: &str, name: &str, link: Option<&str>) -> Value {
    let (s, v) = call(&env.app, "PUT", &format!("/api/teams/{id}"), Some(body(env, name, link))).await;
    assert!(s.is_success(), "{s} {v}");
    v
}

async fn stored(env: &Env, id: &str) -> Option<String> {
    env.state.db.get_team(id).await.unwrap().unwrap().repo_url
}

fn id_of(team: &Value) -> String {
    team["id"].as_str().unwrap().to_string()
}

#[tokio::test]
async fn team_replies_show_the_plain_repo_link() {
    let env = setup().await;
    let made = create(&env, "Web", TYPED).await;
    let id = id_of(&made);
    let (_, all) = call(&env.app, "GET", "/api/teams", None).await;
    let listed = all.as_array().unwrap().iter().find(|t| t["id"] == id.as_str()).unwrap().clone();
    let (_, one) = call(&env.app, "GET", &format!("/api/teams/{id}"), None).await;
    let saved = save(&env, &id, "Web", Some(TYPED)).await;
    for (what, team) in [("create", made), ("list", listed), ("get", one), ("update", saved)] {
        assert_eq!(team["repo_url"], PLAIN, "{what}");
        assert!(!team.to_string().contains(MADE_UP), "{what}: {team}");
    }
    assert_eq!(stored(&env, &id).await.as_deref(), Some(TYPED), "stored as typed");

    let ssh = create(&env, "Ops", "git@host.example:acme/ops.git").await;
    assert_eq!(ssh["repo_url"], "git@host.example:acme/ops.git", "a link with nothing to leave out stays as typed");
}

/// Both ways a turn starts: the person's message in the team chat, and a teammate's hand-off.
#[tokio::test]
async fn a_turn_is_told_the_plain_repo_link() {
    let env = setup().await;
    create(&env, "Web", TYPED).await;
    let chat = env.state.db.team_channel(&SpaceId::default_space(), "Web").await.unwrap().unwrap();
    let lead = env.state.db.get_kwant(&env.a).await.unwrap().unwrap().name;
    let mate = env.state.db.get_kwant(&env.b).await.unwrap().unwrap().name;
    plan_replies("plainlink", &[&format!("On it.\n@{mate}, look at PLAINLINK too"), "All fine."]);
    let (s, v) = call(
        &env.app,
        "POST",
        "/api/chat/send",
        Some(json!({"prompt": "PLAINLINK REPLYSEQ:plainlink", "sender_id": "user", "channel_id": chat})),
    )
    .await;
    assert!(s.is_success(), "{v}");
    let told = || invocations_with("PLAINLINK").into_iter().filter(|p| p.contains("Git Repo: ")).collect::<Vec<_>>();
    wait_for("both bots' turns", || async { told().len() >= 2 && told().iter().any(|p| p.contains(&format!("{lead} mentioned you:"))) }).await;
    for p in told() {
        assert!(p.contains(&format!("Git Repo: {PLAIN}\n")), "the turn still names the repo");
    }
    assert!(invocations_with("PLAINLINK").iter().all(|p| !p.contains(MADE_UP)), "no turn is told the rest of the link");
}

#[tokio::test]
async fn a_save_with_the_shown_link_keeps_the_stored_one() {
    let env = setup().await;
    let id = id_of(&create(&env, "Web", TYPED).await);
    let renamed = save(&env, &id, "Site", Some(PLAIN)).await;
    assert_eq!(renamed["name"], "Site");
    assert_eq!(stored(&env, &id).await.as_deref(), Some(TYPED));
    save(&env, &id, "Site", Some(&format!(" {PLAIN} "))).await;
    assert_eq!(stored(&env, &id).await.as_deref(), Some(TYPED), "spaces around it don't count as a change");
}

#[tokio::test]
async fn another_repo_link_replaces_the_stored_one_and_an_empty_one_clears_it() {
    let env = setup().await;
    let id = id_of(&create(&env, "Web", TYPED).await);
    for link in ["http://name:another-made-up@127.0.0.1:9/acme/web.git", "http://127.0.0.1:9/acme/site.git", TYPED] {
        save(&env, &id, "Web", Some(link)).await;
        assert_eq!(stored(&env, &id).await.as_deref(), Some(link));
    }
    save(&env, &id, "Web", None).await;
    assert_eq!(stored(&env, &id).await, None);
    // Cleared first, the plain form is a new link like any other
    save(&env, &id, "Web", Some(PLAIN)).await;
    assert_eq!(stored(&env, &id).await.as_deref(), Some(PLAIN));
}

/// A space move can leave a marker where the sign-in part was; the next save tidies the link.
#[tokio::test]
async fn a_moved_teams_repo_link_loses_its_marker_on_the_next_save() {
    let env = setup().await;
    let made = create(&env, "Web", "http://[removed key]@127.0.0.1:9/acme/web.git").await;
    save(&env, &id_of(&made), "Web", Some(PLAIN)).await;
    assert_eq!(stored(&env, &id_of(&made)).await.as_deref(), Some(PLAIN));
}

/// Someone enters a new link for the same repo while someone else, who saw the shown form, renames
/// the team: whichever lands last, the new link is the one that stays.
#[tokio::test]
async fn two_saves_at_once_keep_the_new_repo_link() {
    let env = setup().await;
    let id = id_of(&create(&env, "Web", TYPED).await);
    let new = |n: usize| format!("http://name:made-up-{n}@127.0.0.1:9/acme/web.git");
    save(&env, &id, "Web", Some(&new(0))).await;
    save(&env, &id, "Site", Some(PLAIN)).await;
    assert_eq!(stored(&env, &id).await, Some(new(0)), "one after the other");
    for n in 1..=10 {
        let link = new(n);
        tokio::join!(save(&env, &id, "Web", Some(&link)), save(&env, &id, "Site", Some(PLAIN)));
        assert_eq!(stored(&env, &id).await, Some(link), "round {n}");
    }
}

#[tokio::test]
async fn dev_mode_finds_the_repo_of_a_link_stored_as_typed() {
    let env = setup().await;
    create(&env, "Web", "https://name:not-a-real-one@gitlab.example.com/acme/web.git").await;
    let uri = format!("/api/spaces/{}/dev_mode", SpaceId::default_space().as_str());
    let (s, on) = call(&env.app, "PUT", &uri, Some(json!({"on": true}))).await;
    assert_eq!(s.as_u16(), 200, "{on}");
    let rows = env.state.db.dev_repos(SpaceId::default_space().as_str()).await.unwrap();
    let rows: Vec<_> = rows.iter().map(|r| (r.key.as_str(), r.git_url.as_deref())).collect();
    assert_eq!(rows, [("gitlab.example.com/acme/web", Some("https://gitlab.example.com/acme/web.git"))]);
}

/// A git host on this computer that wants a sign-in and then has no such repo. Returns its port and
/// the `Authorization` headers it was sent.
fn git_host() -> (u16, Arc<Mutex<Vec<String>>>) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let out = seen.clone();
    std::thread::spawn(move || {
        for conn in listener.incoming() {
            let Ok(mut conn) = conn else { continue };
            let mut head = Vec::new();
            let mut buf = [0u8; 4096];
            while !head.windows(4).any(|w| w == b"\r\n\r\n") {
                match conn.read(&mut buf) {
                    Ok(n) if n > 0 => head.extend_from_slice(&buf[..n]),
                    _ => break,
                }
            }
            let head = String::from_utf8_lossy(&head).to_string();
            let sign_in = head.lines().find_map(|l| l.split_once(": ").filter(|(k, _)| k.eq_ignore_ascii_case("authorization")).map(|(_, v)| v.to_string()));
            let status = match sign_in {
                Some(v) => {
                    out.lock().unwrap().push(v);
                    "404 Not Found"
                }
                None => "401 Unauthorized\r\nWWW-Authenticate: Basic realm=\"test\"",
            };
            let _ = conn.write_all(format!("HTTP/1.1 {status}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").as_bytes());
        }
    });
    (port, seen)
}

#[tokio::test]
async fn the_first_clone_uses_the_repo_link_as_typed() {
    let env = setup().await;
    let (port, seen) = git_host();
    create(&env, "Web", &format!("http://name:{MADE_UP}@127.0.0.1:{port}/acme/web.git")).await;
    let chat = env.state.db.team_channel(&SpaceId::default_space(), "Web").await.unwrap().unwrap();
    let (s, v) = call(&env.app, "POST", "/api/chat/send", Some(json!({"prompt": "hello", "sender_id": "user", "channel_id": chat}))).await;
    assert!(s.is_success(), "{v}");
    wait_for("the clone", || async { !seen.lock().unwrap().is_empty() }).await;
    let want = format!("Basic {}", base64::engine::general_purpose::STANDARD.encode(format!("name:{MADE_UP}")));
    assert!(seen.lock().unwrap().iter().all(|got| *got == want));
}
