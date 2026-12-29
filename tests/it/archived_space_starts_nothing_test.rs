//! archived-space-starts-nothing: no bot starts in a space the person archived. Work that was already
//! under way there (a step they did late, a usage limit's retry, a hand-off, a lead's results, a
//! mission's task) waits, and goes on once after the restore. An active space beside it isn't touched.

use crate::common::*;
use axum::http::StatusCode;
use kwnt::db::channel_archive::SPACE_ARCHIVED;
use kwnt::db::human_steps::{HumanStepPlace, ToolsFix};
use kwnt::db::dev_mode::{PENDING, REVIEW};
use kwnt::db::missions::NewCheck;
use kwnt::db::parked::ParkedTurn;
use kwnt::db::questions::QuestionPlace;
use kwnt::db::spaces::SpaceId;
use kwnt::db::threads::{Delegation, NewDelegation};
use kwnt::db::waiting::NewWaitingItem;
use kwnt::server::dev::generate;
use kwnt::server::{delegation, missions, parked, waiting};
use serde_json::{json, Value};
use std::time::Duration;

/// A second space with a team of two bots: the lead, its teammate, and the team's chat.
struct Side {
    space: String,
    lead: String,
    mate: String,
    chat: String,
}

async fn ok(env: &Env, method: &str, uri: &str, body: Option<Value>) -> Value {
    let (s, v) = call(&env.app, method, uri, body).await;
    assert!(s.is_success(), "{method} {uri}: {s} {v}");
    v
}

fn id(v: &Value) -> String {
    v["id"].as_str().unwrap_or_else(|| panic!("no id: {v}")).to_string()
}

async fn side(env: &Env) -> Side {
    // No third bot looks at a result, so only the test's own turns run
    ok(env, "POST", "/api/settings", Some(json!({"auditor": "off"}))).await;
    let space = id(&ok(env, "POST", "/api/spaces", Some(json!({"name": "Side", "this_machine_enabled": true}))).await);
    let mut bots = Vec::new();
    for name in ["Lena", "Milo"] {
        let bot = json!({"name": name, "title": "Specialist", "persona_prompt": "", "avatar_sprite": "default", "driver_type": "cli", "preferred_model": "claude"});
        bots.push(id(&ok(env, "POST", &format!("/api/kwants?space={space}"), Some(bot)).await));
    }
    let team = json!({"name": "side", "lead_kwant_id": bots[0], "member_kwants": bots});
    ok(env, "POST", &format!("/api/teams?space={space}"), Some(team)).await;
    let chats = ok(env, "GET", &format!("/api/channels?space={space}"), None).await;
    let chat = id(chats.as_array().unwrap().iter().find(|c| c["name"] == "team-side").expect("the team's chat"));
    let mate = bots.pop().unwrap();
    Side { space, lead: bots.pop().unwrap(), mate, chat }
}

async fn archive(env: &Env, side: &Side, archived: bool) {
    ok(env, "PATCH", &format!("/api/spaces/{}", side.space), Some(json!({"archived": archived}))).await;
}

/// Runs what waits and is due, as the scheduler's pass does. Returns how much it started.
async fn run_due(env: &Env) -> usize {
    parked::run_due(&env.state, chrono::Utc::now() + chrono::Duration::seconds(30)).await
}

async fn waiting(env: &Env) -> Vec<ParkedTurn> {
    env.state.db.list_parked().await.unwrap().into_iter().filter(|p| p.status == "pending").collect()
}

/// Long enough for a turn that shouldn't start to show, then no turn runs.
async fn quiet(env: &Env) {
    tokio::time::sleep(Duration::from_millis(1500)).await;
    wait_for("every turn to end", || async { env.state.turns.active_turns().is_empty() }).await;
}

/// A step `bot` asked for in `place`, whose turn is over: the person's Done starts a new one.
async fn step(env: &Env, bot: &str, place: HumanStepPlace, reason: &str) -> String {
    let tag = reason.split(' ').next().unwrap();
    let place = HumanStepPlace {
        kwant_id: bot.into(),
        turn_id: Some(format!("over-{tag}")),
        tools: Some(ToolsFix { server_id: format!("mcp-{tag}"), server: "github".into() }),
        ..place
    };
    let (s, created, _) = env.state.db.create_human_step_with_card(&place, "other", reason, None, None, "auto", |_| None).await.unwrap();
    assert!(created, "{reason}");
    s.id
}

async fn done(env: &Env, step: &str) {
    let (s, v) = call(&env.app, "POST", &format!("/api/human-steps/{step}/done"), None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["resumed"], "new_turn");
}

fn direct(bot: &str) -> HumanStepPlace {
    HumanStepPlace { direct_kwant_id: Some(bot.into()), ..Default::default() }
}

/// A hand-off from the side's lead to its teammate, from the lead's direct chat.
async fn hand_off(env: &Env, side: &Side, task: &str, title: &str) -> Delegation {
    let body = json!({"lead_kwant_id": side.lead, "specialist_kwant_id": side.mate, "kwant_id": side.lead, "task": task, "title": title});
    let (s, d) = call(&env.app, "POST", "/api/delegations", Some(body)).await;
    assert_eq!(s, StatusCode::ACCEPTED, "{d}");
    row(env, d["id"].as_str().unwrap()).await
}

async fn row(env: &Env, id: &str) -> Delegation {
    env.state.db.get_delegation(id).await.unwrap().unwrap()
}

/// How many turns the lead got with the result of the hand-off `title`.
fn heard(title: &str) -> usize {
    let results = invocations_with("Check each result against what the user asked");
    results.iter().filter(|p| p.contains(&format!("“{title}”\n"))).count()
}

/// A mission of the side's space with one task, both the lead's: (mission, task).
async fn mission(env: &Env, side: &Side, title: &str) -> (String, String) {
    ok(env, "POST", "/api/settings", Some(json!({"mission_board": true}))).await;
    let body = json!({"title": title, "goal": "a release", "lead_kwant_id": side.lead, "tasks": [{"title": "Tag it", "owner": side.lead}]});
    let m = id(&ok(env, "POST", &format!("/api/missions?space={}", side.space), Some(body)).await);
    let detail = ok(env, "GET", &format!("/api/missions/{m}?space={}", side.space), None).await;
    let row = env.state.db.get_mission(&m).await.unwrap().unwrap();
    std::fs::create_dir_all(&row.workspace_path).unwrap();
    (m, id(&detail["tasks"][0]))
}

/// Puts `task` in `state` as if it had been there for five minutes.
async fn long_in(env: &Env, task: &str, state: &str) {
    let old = "strftime('%Y-%m-%dT%H:%M:%S+00:00', 'now', '-5 minutes')";
    let db = &env.state.db;
    // The event log is append-only; this test's own database lifts that to age it
    db.exec_raw_for_test("DROP TRIGGER IF EXISTS task_events_append_only_update").await.unwrap();
    db.exec_raw_for_test(&format!("UPDATE tasks SET state = '{state}', updated_at = {old} WHERE id = '{task}'")).await.unwrap();
    db.exec_raw_for_test(&format!("UPDATE task_events SET created_at = {old} WHERE task_id = '{task}'")).await.unwrap();
}

/// The lines in `chat` that say `text`.
async fn lines(env: &Env, chat: &str, text: &str) -> usize {
    messages(env, chat).await.iter().filter(|m| m.text.contains(text)).count()
}

#[tokio::test]
async fn two_refused_turns_of_a_direct_chat_go_on_as_one_after_the_restore() {
    let env = setup().await;
    let side = side(&env).await;
    let one = step(&env, &side.lead, direct(&side.lead), "ARCHONE the first server is fixed").await;
    let two = step(&env, &side.lead, direct(&side.lead), "ARCHTWO the second one is fixed too").await;
    let beside = step(&env, &env.a, direct(&env.a), "ARCHBESIDE in the space that stays active").await;
    archive(&env, &side, true).await;

    for s in [&one, &two, &beside] {
        done(&env, s).await;
    }
    wait_for("the active space's turn", || async { !invocations_with("Step: ARCHBESIDE").is_empty() }).await;
    quiet(&env).await;
    assert!(invocations_with("Step: ARCHONE").is_empty() && invocations_with("Step: ARCHTWO").is_empty(), "nothing starts there");
    assert_eq!(run_due(&env).await, 0, "nor from the scheduler's pass");
    assert_eq!(env.state.db.next_parked_due().await.unwrap(), None, "which isn't woken for it");
    assert!(messages(&env, &side.lead).await.iter().all(|m| m.sender_role == "user"), "the chat says nothing went wrong");

    archive(&env, &side, false).await;
    assert_eq!(run_due(&env).await, 1);
    wait_for("the turn after the restore", || async { !invocations_with("Step: ARCHONE").is_empty() }).await;
    quiet(&env).await;
    assert_eq!(run_due(&env).await, 0, "once");
    let turns = invocations_with("Step: ARCHONE");
    assert_eq!(turns.len(), 1);
    assert!(turns[0].contains("Step: ARCHTWO"), "one turn answers both: {}", turns[0]);
    assert_eq!(invocations_with("Step: ARCHBESIDE").len(), 1, "the active space's turn ran once, too");
}

#[tokio::test]
async fn a_limits_retry_waits_for_the_restore() {
    let env = setup().await;
    let side = side(&env).await;
    send_direct(&env, &side.lead, "do it QUOTAONCE:archlimit REPLYTAG:archlimit", json!({})).await;
    wait_reply(&env, &side.lead, "I'll answer then").await;
    let at = waiting(&env).await[0].retry_at;
    archive(&env, &side, true).await;
    tokio::time::sleep((at - chrono::Utc::now()).to_std().unwrap_or_default() + Duration::from_millis(1200)).await;

    assert_eq!(run_due(&env).await, 0, "the limit is over, the archive isn't");
    quiet(&env).await;
    assert_eq!(invocations_with("REPLYTAG:archlimit").len(), 1, "only the first try ran");
    assert_eq!(waiting(&env).await.len(), 1, "and it isn't used up");

    archive(&env, &side, false).await;
    assert_eq!(run_due(&env).await, 1);
    wait_reply(&env, &side.lead, "answer archlimit").await;
    assert_eq!(run_due(&env).await, 0, "once");
    assert_eq!(invocations_with("REPLYTAG:archlimit").len(), 2);
}

#[tokio::test]
async fn a_team_chats_turn_goes_on_after_the_restore_and_hands_on() {
    let env = setup().await;
    let side = side(&env).await;
    let place = HumanStepPlace { channel_id: Some(side.chat.clone()), ..Default::default() };
    let reason = format!("ARCHTEAM {}", reply_once_marker("Going on.\n@Milo please check the ARCHPARSER."));
    let s = step(&env, &side.lead, place, &reason).await;
    archive(&env, &side, true).await;
    done(&env, &s).await;
    quiet(&env).await;
    assert!(invocations_with("Step: ARCHTEAM").is_empty(), "nothing starts there");
    assert_eq!(run_due(&env).await, 0);

    archive(&env, &side, false).await;
    assert_eq!(run_due(&env).await, 1);
    wait_for("the lead's hand-off to end", || async {
        let all = env.state.db.list_delegations(Some(&side.lead), None, 10).await.unwrap();
        all.iter().any(|d| d.specialist_kwant_id == side.mate && d.status == "completed")
    })
    .await;
    quiet(&env).await;
    assert_eq!(invocations_with("Step: ARCHTEAM").len(), 1, "the lead's turn ran once");
    assert_eq!(env.state.db.list_delegations(Some(&side.lead), None, 10).await.unwrap().len(), 1, "and handed on once");
    assert_eq!(run_due(&env).await, 0);
}

#[tokio::test]
async fn a_waiting_hand_off_starts_only_after_the_restore() {
    let env = setup().await;
    let side = side(&env).await;
    let first = hand_off(&env, &side, "Find the facts SLEEPONCE:archfacts:4000 REPLYTAG:archfacts", "Arch facts").await;
    let next = NewDelegation {
        lead_kwant_id: side.lead.clone(),
        specialist_kwant_id: side.mate.clone(),
        origin_channel_id: None,
        origin_kwant_id: Some(side.lead.clone()),
        origin_thread_id: None,
        team_id: None,
        task: "Write it up ARCHDRAFT".into(),
        title: "Arch draft".into(),
        continue_lead: true,
        depth: 1,
        follow_up_at: Some(chrono::Utc::now()),
    };
    let (_, next) = env.state.db.create_delegation(&next).await.unwrap();
    env.state.db.set_delegation_after(&next.id, &first.id).await.unwrap();
    wait_for("the first hand-off's turn", || async { !invocations_with("REPLYTAG:archfacts").is_empty() }).await;
    archive(&env, &side, true).await;

    // The turn that already ran ends by itself; what waited for it doesn't start
    wait_for("the first hand-off to end", || async { row(&env, &first.id).await.status == "completed" }).await;
    quiet(&env).await;
    assert!(invocations_with("ARCHDRAFT").is_empty(), "nothing starts there");
    assert_eq!(row(&env, &next.id).await.status, "queued", "it waits, and nothing failed");
    assert_eq!(heard("Arch facts"), 0, "the lead hears both once the second is done");
    // Two restarts meanwhile use up no attempt, and nobody is reminded of it
    for _ in 0..2 {
        delegation::interrupt_open(&env.state).await;
        delegation::follow_ups(&env.state, chrono::Utc::now()).await;
    }
    assert_eq!(run_due(&env).await, 0);
    quiet(&env).await;
    let d = row(&env, &next.id).await;
    assert_eq!((d.status.as_str(), d.retries, d.error), ("queued", 0, None));
    assert_eq!(lines(&env, &side.lead, "still waiting for").await, 0);

    archive(&env, &side, false).await;
    assert_eq!(run_due(&env).await, 1);
    wait_for("the second hand-off to end", || async { row(&env, &next.id).await.status == "completed" }).await;
    wait_for("the lead to hear the results", || async { heard("Arch draft") > 0 }).await;
    delegation::follow_ups(&env.state, chrono::Utc::now()).await;
    quiet(&env).await;
    assert_eq!(run_due(&env).await, 0, "once");
    assert_eq!((heard("Arch facts"), heard("Arch draft")), (1, 1));
    assert_eq!(lines(&env, &side.lead, "still waiting for").await, 0, "nor is anyone reminded afterwards");
    assert_eq!(lines(&env, &side.lead, "Couldn't finish").await, 0);
}

#[tokio::test]
async fn a_lead_hears_its_results_after_the_restore() {
    let env = setup().await;
    let side = side(&env).await;
    let d = hand_off(&env, &side, "Check the links SLEEPONCE:archlinks:4000 REPLYTAG:archlinks", "Arch links").await;
    wait_for("the hand-off's turn", || async { !invocations_with("REPLYTAG:archlinks").is_empty() }).await;
    archive(&env, &side, true).await;
    wait_for("the hand-off to end", || async { row(&env, &d.id).await.status == "completed" }).await;
    quiet(&env).await;
    assert_eq!(heard("Arch links"), 0, "the lead's next turn doesn't start there");
    assert_eq!(run_due(&env).await, 0);

    archive(&env, &side, false).await;
    assert_eq!(run_due(&env).await, 1);
    wait_for("the lead to hear the result", || async { heard("Arch links") > 0 }).await;
    quiet(&env).await;
    assert_eq!(run_due(&env).await, 0, "once");
    assert_eq!(heard("Arch links"), 1);
}

#[tokio::test]
async fn a_late_answer_to_an_ended_hand_off_goes_on_after_the_restore() {
    let env = setup().await;
    let side = side(&env).await;
    let d = hand_off(&env, &side, "Read the repo REPLYTAG:archrepo", "Arch repo").await;
    wait_for("the lead to hear the result", || async { heard("Arch repo") == 1 }).await;
    quiet(&env).await;
    let place = HumanStepPlace { thread_id: Some(d.thread_id.clone()), ..Default::default() };
    let s = step(&env, &side.mate, place, "ARCHLATE the server is fixed").await;
    archive(&env, &side, true).await;
    done(&env, &s).await;
    quiet(&env).await;
    assert!(invocations_with("Step: ARCHLATE").is_empty(), "nothing starts there");
    let now = row(&env, &d.id).await;
    assert_eq!((now.status.as_str(), now.error), ("running", None), "it is open again until that turn has run");
    assert_eq!(lines(&env, &side.lead, "Couldn't finish").await, 0);
    assert_eq!(run_due(&env).await, 0);

    archive(&env, &side, false).await;
    assert_eq!(run_due(&env).await, 1);
    wait_for("the hand-off to end again", || async { row(&env, &d.id).await.status == "completed" }).await;
    wait_for("the lead to hear the new result", || async { heard("Arch repo") == 2 }).await;
    quiet(&env).await;
    assert_eq!(run_due(&env).await, 0, "once");
    assert_eq!(invocations_with("Step: ARCHLATE").len(), 1);
    assert_eq!(heard("Arch repo"), 2);
}

#[tokio::test]
async fn a_missions_task_stays_ready_until_the_restore() {
    let env = setup().await;
    let side = side(&env).await;
    let (_, task) = mission(&env, &side, "ARCHMISSION").await;
    archive(&env, &side, true).await;

    // One the runner had just taken when the space was archived: its turn is refused
    let db = &env.state.db;
    assert!(db.claim_task(&task, &side.lead, None, Some(&side.lead), 600_000, false, "kwant").await.unwrap().is_ok());
    missions::runner::after_turn(&env.state, &task, Some(SPACE_ARCHIVED), chrono::Utc::now()).await;
    let t = db.get_task(&task).await.unwrap().unwrap();
    assert_eq!((t.state.as_str(), t.attempts), ("ready", 0), "it goes back, with no attempt used up");
    missions::runner::tick(&env.state).await;
    quiet(&env).await;
    assert!(invocations_with("ARCHMISSION").is_empty(), "nothing starts there");
    let t = db.get_task(&task).await.unwrap().unwrap();
    assert_eq!((t.state.as_str(), t.attempts), ("ready", 0), "and the next pass doesn't take it");

    archive(&env, &side, false).await;
    missions::runner::tick(&env.state).await;
    wait_for("the task's turn", || async { !invocations_with("ARCHMISSION").is_empty() }).await;
    quiet(&env).await;
}

#[tokio::test]
async fn dev_mode_polls_no_archived_space() {
    let env = setup().await;
    let side = side(&env).await;
    let db = &env.state.db;
    db.set_dev_mode(&side.space, true, None, None).await.unwrap();
    let polled = || async { db.dev_mode_on_spaces().await.unwrap().into_iter().map(|r| r.space_id).collect::<Vec<_>>() };
    assert_eq!(polled().await, std::slice::from_ref(&side.space));
    archive(&env, &side, true).await;
    assert!(polled().await.is_empty(), "a poll starts reviews and Fix-it turns");
    archive(&env, &side, false).await;
    assert_eq!(polled().await, std::slice::from_ref(&side.space));
}

#[tokio::test]
async fn an_autofix_retry_stays_scheduled_until_the_restore() {
    let env = setup().await;
    let side = side(&env).await;
    let (_, task) = mission(&env, &side, "ARCHFIX").await;
    ok(&env, "POST", "/api/settings", Some(json!({"autofix": "on"}))).await;
    long_in(&env, &task, "failed").await;
    let db = &env.state.db;
    let text = "API Error: 429 rate_limit_error: This request would exceed your rate limit";
    missions::autofix::record(&env.state, &task, "turn", "error", text, "rate limited").await.expect("a failure");
    let tries = || async { db.attempts_of(&task).await.unwrap().into_iter().map(|a| a.status).collect::<Vec<_>>() };
    assert_eq!(tries().await, ["scheduled"]);
    db.exec_raw_for_test(&format!("UPDATE autofix_attempts SET not_before = '2026-01-01T00:00:00Z' WHERE task_id = '{task}'")).await.unwrap();
    archive(&env, &side, true).await;

    missions::autofix::run_due(&env.state).await;
    quiet(&env).await;
    assert_eq!(tries().await, ["scheduled"], "it is due, and waits");
    let t = db.get_task(&task).await.unwrap().unwrap();
    assert_eq!((t.state.as_str(), t.attempts), ("failed", 0), "with no attempt used up");
    assert!(invocations_with("ARCHFIX").is_empty(), "nothing starts there");

    archive(&env, &side, false).await;
    missions::autofix::run_due(&env.state).await;
    wait_for("the retry's turn", || async { !invocations_with("ARCHFIX").is_empty() }).await;
    quiet(&env).await;
}

#[tokio::test]
async fn a_verification_waits_for_the_restore_also_over_a_restart() {
    let env = setup().await;
    let side = side(&env).await;
    let (_, task) = mission(&env, &side, "ARCHVERIFY").await;
    long_in(&env, &task, "review").await;
    let db = &env.state.db;
    // What the move to review leaves when kwant stops before the verifier starts
    let hold = NewCheck {
        task_id: task.clone(),
        kind: "peer_review".into(),
        spec: json!({"verifier": true}),
        required: true,
        approved: true,
        requested_by: "verifier".into(),
        approved_by: Some("kwant".into()),
    };
    let hold = db.add_check(&hold).await.unwrap().id;
    archive(&env, &side, true).await;

    missions::verifier::resume_after_restart(&env.state).await;
    quiet(&env).await;
    assert!(db.latest_verdict(&task).await.unwrap().is_none(), "nothing is said of a check that never ran");
    assert_eq!(db.pending_verifier_holds(&task).await.unwrap(), std::slice::from_ref(&hold), "it still waits");

    archive(&env, &side, false).await;
    // It looks every 30 seconds
    let verdict = tokio::time::timeout(Duration::from_secs(90), async {
        loop {
            if let Some(v) = db.latest_verdict(&task).await.unwrap() {
                return v;
            }
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
    });
    let verdict = verdict.await.expect("the verifier goes on after the restore");
    assert_eq!(verdict.check_id.as_deref(), Some(hold.as_str()));
    assert!(!verdict.summary.contains("restarted"), "it ran: {}", verdict.summary);
    quiet(&env).await;
    assert_eq!(db.verdicts_of(&task).await.unwrap().len(), 1, "once");
}

#[tokio::test]
async fn a_watched_mission_is_checked_only_after_the_restore() {
    let env = setup().await;
    let side = side(&env).await;
    let (m, task) = mission(&env, &side, "ARCHWATCH").await;
    let watch = format!("/api/missions/{m}/watch?space={}", side.space);
    ok(&env, "PUT", &watch, Some(json!({"kwant_id": side.mate}))).await;
    long_in(&env, &task, "review").await;
    let v = ok(&env, "GET", &watch, None).await;
    assert_eq!(v["watch"]["stopped"], true, "it is due a check: {v}");
    let checks = || async { env.state.db.watch_checks(&m, 10).await.unwrap().len() };
    archive(&env, &side, true).await;

    missions::watch::tick(&env.state).await;
    quiet(&env).await;
    assert_eq!(checks().await, 0, "no check starts there");
    assert!(invocations_with("ARCHWATCH").is_empty());

    archive(&env, &side, false).await;
    missions::watch::tick(&env.state).await;
    wait_for("the watcher's turn", || async { !invocations_with("ARCHWATCH").is_empty() }).await;
    quiet(&env).await;
    assert_eq!(checks().await, 1, "once");
}

/// A question card of the side's lead in its direct chat, with a reminder due in `hours`.
async fn asks(env: &Env, side: &Side, text: &str, hours: i64) -> String {
    let place = QuestionPlace { kwant_id: side.lead.clone(), direct_kwant_id: Some(side.lead.clone()), channel_id: None, thread_id: None, turn_id: None };
    let q = env.state.db.create_question(&place, text, &["Yes".into(), "No".into()]).await.unwrap().id;
    let item = NewWaitingItem {
        kwant_id: side.lead.clone(),
        channel_id: None,
        direct_kwant_id: Some(side.lead.clone()),
        thread_id: None,
        question_id: Some(q.clone()),
        message_id: None,
        question: text.into(),
        due_at: Some(chrono::Utc::now() + chrono::Duration::hours(hours)),
    };
    env.state.db.add_waiting(&item).await.unwrap().expect("a new item");
    q
}

async fn remind(env: &Env, hours: i64) -> usize {
    waiting::run_due(&env.state, chrono::Utc::now() + chrono::Duration::hours(hours)).await
}

/// The questions the side's Needs you lists.
async fn listed(env: &Env, side: &Side) -> Vec<String> {
    let v = ok(env, "GET", &format!("/api/waiting?space={}", side.space), None).await;
    let mut ids: Vec<String> = v["items"].as_array().unwrap().iter().filter_map(|i| i["question_id"].as_str().map(str::to_string)).collect();
    ids.sort();
    ids
}

#[tokio::test]
async fn a_question_due_meanwhile_is_open_after_the_restore_and_brings_no_late_reminder() {
    let env = setup().await;
    let side = side(&env).await;
    let meanwhile = asks(&env, &side, "Ship the ARCHASK release?", 1).await;
    let later = asks(&env, &side, "Tell the ARCHASK customers?", 5).await;
    archive(&env, &side, true).await;
    assert_eq!(remind(&env, 2).await, 0, "nobody is reminded there");

    archive(&env, &side, false).await;
    let mut both = vec![meanwhile, later];
    both.sort();
    assert_eq!(listed(&env, &side).await, both, "both questions still wait for the person");
    assert_eq!(remind(&env, 3).await, 0, "and the first one isn't reminded of late");
    assert_eq!(lines(&env, &side.lead, "Still waiting on you").await, 0);
    assert_eq!(remind(&env, 6).await, 1, "one that is due after the restore is, as ever");
    assert_eq!(lines(&env, &side.lead, "Tell the ARCHASK customers?").await, 1);
}

#[tokio::test]
async fn a_failed_read_of_the_space_sends_no_reminder_and_closes_no_question() {
    let env = setup().await;
    let side = side(&env).await;
    let q = asks(&env, &side, "Ship the ARCHREAD release?", 1).await;
    let db = &env.state.db;
    // The table goes away, not the column: a connection that ran the read before keeps its old
    // column names, so the read goes on working after a column is renamed
    db.exec_raw_for_test("ALTER TABLE spaces RENAME TO spaces_away").await.unwrap();
    let sent = remind(&env, 2).await;
    let space = db.get_space(&SpaceId::new(&side.space)).await;
    let bot = db.get_kwant(&side.lead).await;
    db.exec_raw_for_test("ALTER TABLE spaces_away RENAME TO spaces").await.unwrap();
    // Only the space can't be read: the question was due and taken up, and its bot is there
    assert!(space.is_err(), "the space can't be read");
    assert!(matches!(bot, Ok(Some(_))), "its bot can");
    let taken = format!("UPDATE waiting_on_person SET status = status WHERE question_id = '{q}' AND status = 'reminded'");
    assert_eq!(db.exec_raw_for_test(&taken).await.unwrap(), 1, "it was due");
    assert_eq!(sent, 0);
    assert_eq!(lines(&env, &side.lead, "Still waiting on you").await, 0);
    assert_eq!(listed(&env, &side).await, [q], "it is still open");
}

/// How often `task` was started.
async fn starts(env: &Env, task: &str) -> usize {
    env.state.db.task_events(task, 500).await.unwrap().iter().filter(|e| e.kind == "claimed").count()
}

/// `task`'s state and the tries it has used, once it is no longer worked on.
async fn let_go(env: &Env, task: &str) -> (String, i64) {
    wait_for("the task's turn to be over", || async { env.state.db.get_task(task).await.unwrap().unwrap().state != "working" }).await;
    quiet(env).await;
    let t = env.state.db.get_task(task).await.unwrap().unwrap();
    (t.state, t.attempts)
}

#[tokio::test]
async fn a_task_cut_off_by_the_archive_has_all_its_tries_after_the_restore() {
    let env = setup().await;
    let side = side(&env).await;
    // The first turn is cut off while it works; every later one ends with an error of its own
    let (_, task) = mission(&env, &side, "ARCHTRIES SLEEPONCE:archtries:25000 LATEERROR:").await;
    ok(&env, "POST", "/api/settings", Some(json!({"autofix": "off"}))).await;
    missions::runner::tick(&env.state).await;
    wait_for("the task's turn", || async { !invocations_with("ARCHTRIES").is_empty() }).await;
    archive(&env, &side, true).await;
    assert_eq!(let_go(&env, &task).await, ("ready".to_string(), 0), "the archive ended it, so no try is used up");
    let failures = env.state.db.failures_of(&task).await.unwrap();
    assert!(failures.is_empty(), "and nothing failed: {}", failures.len());
    missions::runner::tick(&env.state).await;
    assert_eq!(starts(&env, &task).await, 1, "nothing starts there");

    archive(&env, &side, false).await;
    let max = env.state.db.get_task(&task).await.unwrap().unwrap().max_attempts;
    for n in 1..=max {
        missions::runner::tick(&env.state).await;
        let state = if n < max { "ready" } else { "blocked" };
        assert_eq!(let_go(&env, &task).await, (state.to_string(), n), "try {n} of {max}");
    }
    missions::runner::tick(&env.state).await;
    quiet(&env).await;
    assert_eq!(starts(&env, &task).await as i64, 1 + max, "never more than it may have");
}

#[tokio::test]
async fn a_task_that_failed_by_itself_in_an_archived_space_has_used_a_try() {
    let env = setup().await;
    let side = side(&env).await;
    ok(&env, "POST", "/api/settings", Some(json!({"mission_board": true, "autofix": "off"}))).await;
    // The archive lets a thread's turn run to its end
    let thread = id(&ok(&env, "POST", &format!("/api/kwants/{}/threads", side.lead), Some(json!({"title": "The release"}))).await);
    let body = json!({"title": "ARCHOWN SLEEPONCE:archown:5000 LATEERROR:", "goal": "a release", "lead_kwant_id": side.lead, "thread_id": thread,
                      "tasks": [{"title": "Tag it", "owner": side.lead}]});
    let m = id(&ok(&env, "POST", &format!("/api/missions?space={}", side.space), Some(body)).await);
    let task = id(&ok(&env, "GET", &format!("/api/missions/{m}?space={}", side.space), None).await["tasks"][0]);
    std::fs::create_dir_all(&env.state.db.get_mission(&m).await.unwrap().unwrap().workspace_path).unwrap();
    missions::runner::tick(&env.state).await;
    wait_for("the task's turn", || async { !invocations_with("ARCHOWN").is_empty() }).await;
    archive(&env, &side, true).await;
    assert_eq!(env.state.db.get_task(&task).await.unwrap().unwrap().state, "working", "it is still at work");
    assert_eq!(let_go(&env, &task).await, ("ready".to_string(), 1), "its own error counts");
}

#[tokio::test]
async fn a_task_cut_off_after_a_send_nobody_saw_end_waits_for_the_person() {
    let env = setup().await;
    let side = side(&env).await;
    let (_, task) = mission(&env, &side, "ARCHSENT SLEEPONCE:archsent:25000").await;
    ok(&env, "POST", "/api/settings", Some(json!({"autofix": "off"}))).await;
    missions::runner::tick(&env.state).await;
    wait_for("the task's turn", || async { !invocations_with("ARCHSENT").is_empty() }).await;
    let turn = env.state.turns.active_turns().into_iter().find(|t| t.kwant_id == side.lead).expect("its turn").turn_id;
    // As right before the browser presses Send: the step is kept with the task's run
    let send = json!({"id": turn, "name": "browser_act", "args": json!({"action": "click", "name": "Send"}).to_string(), "read_only": false, "done": false, "sends": true});
    env.state.db.set_claim_browser_step(&turn, &send.to_string()).await.unwrap();
    assert!(env.state.db.open_browser_step(&task).await.unwrap().is_some());
    archive(&env, &side, true).await;
    assert_eq!(let_go(&env, &task).await, ("failed".to_string(), 1), "only the person can tell whether it went out");

    archive(&env, &side, false).await;
    missions::runner::tick(&env.state).await;
    quiet(&env).await;
    assert_eq!(starts(&env, &task).await, 1, "so it isn't run again by itself");
}

#[tokio::test]
async fn a_dev_card_cut_off_by_the_archive_is_written_after_the_restore() {
    let env = setup().await;
    let side = side(&env).await;
    let facts = json!({
        "repo": "demo-org/demo-app", "kind": "review", "pr": 7, "title": "ARCHCARD SLEEPONCE:archcard:25000", "body": "",
        "head_sha": "a".repeat(40), "base_branch": "main", "merged_at": null, "merged_by": null,
        "author": {"login": "sam", "name": "Sam", "email": null, "bot": null},
        "files": [], "cut": null, "checks": [], "ci": "none", "task": null, "first_edit_files": [],
    });
    let db = &env.state.db;
    let card = db.insert_dev_card(&side.space, REVIEW, "pr:7", &"a".repeat(40), &facts.to_string()).await.unwrap().unwrap().id;
    let status = || async { db.dev_card(&card).await.unwrap().unwrap().status };
    let writing = tokio::spawn(generate(env.state.clone(), card.clone()));
    wait_for("the card's turn", || async { !invocations_with("ARCHCARD").is_empty() }).await;
    archive(&env, &side, true).await;
    writing.await.unwrap();
    assert_eq!(status().await, PENDING, "the archive ended its turn, so it isn't failed");
    // As the start after a restart does with every pending card: it doesn't wait there
    let asked = invocations_with("ARCHCARD").len();
    let again = tokio::time::timeout(Duration::from_secs(5), generate(env.state.clone(), card.clone())).await;
    assert!(again.is_ok(), "a start isn't held up by it");
    quiet(&env).await;
    assert_eq!((status().await.as_str(), invocations_with("ARCHCARD").len()), (PENDING, asked), "nothing starts there");

    archive(&env, &side, false).await;
    // It looks every 30 seconds
    let written = tokio::time::timeout(Duration::from_secs(90), async {
        while status().await == PENDING {
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
    });
    written.await.expect("the card is written after the restore");
    assert!(invocations_with("ARCHCARD").len() > asked, "by a turn of its own");
}
