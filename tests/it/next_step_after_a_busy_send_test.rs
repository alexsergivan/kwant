//! next-step-waits-for-the-check: a turn on a Framework team finishes a step, and its last browser
//! step met a busy browser and may have reached outside. kwant asked the person to check it, so the
//! next step doesn't start by itself, whichever turn it was: the answer to the person's message, the
//! watchdog's, one kwant started for a step, or a teammate's. Once the person has dealt with it the
//! work goes on, once.

use crate::chat_busy_send_test::CHECK;
use crate::common::*;
use crate::unwatched_busy_send_test::busy_step;
use axum::http::StatusCode;
use kwnt::db::{
    continuity::RunningTurn,
    framework_changes::DriveState,
    models::{MessageExtra, NewApproval, NewMessage},
    waiting::STOPPED,
};
use kwnt::server::{keep_going, mcp_runtime, routes, stage_engine, waiting};
use serde_json::{json, Value};

/// Words only the prompt of a turn kwant starts for a next step has, and the watchdog's.
const NEXT: &str = "step is next";
const CARRY_ON: &str = "Carry on with the";
/// The watchdog's prompt has this too when a browser step was checked during the step it carries on.
const EARLIER: &str = "An earlier browser step of this work may already have gone through";
const BRIEF_DONE: &str = "Done: brief at `_bmad-output/brief-search/brief-search.md`.";
const PRD_DONE: &str = "Done: requirements at `_bmad-output/prd-search/prd-search.md`.";
const LEAD: (&str, &str) = ("Ann", "Tech Lead");
const BUILDER: (&str, &str) = ("Bob", "Backend Engineer");

/// A team on a Framework, its first bot the lead.
struct Team {
    env: Env,
    bots: Vec<String>,
    chat: String,
    /// In every prompt of this test, and the name of its planned answers.
    tag: &'static str,
}

fn send() -> Value {
    json!({"action": "click", "name": "Send"})
}

/// A turn whose text has this takes a while, once.
fn hang(tag: &str) -> String {
    format!("HANGONCE:{tag}:2500")
}

async fn post(env: &Env, path: &str, body: Value) -> Value {
    let (s, v) = call(&env.app, "POST", path, Some(body)).await;
    assert!(s.is_success(), "{path}: {s} {v}");
    v
}

/// The team's turns answer `plan` in turn, whichever bot's they are.
async fn team(tag: &'static str, framework: &str, stops: Option<&str>, who: &[(&str, &str)], plan: &[&str]) -> Team {
    let env = setup().await;
    env.state.db.set_setting(keep_going::SETTING, "0").await.unwrap();
    env.state.db.set_setting("mission_board", "false").await.unwrap();
    plan_replies(tag, plan);
    let mut bots = Vec::new();
    for (name, title) in who {
        let body = json!({"name": name, "title": title, "persona_prompt": "", "avatar_sprite": "s", "driver_type": "cli", "preferred_model": "claude"});
        bots.push(post(&env, "/api/kwants", body).await["id"].as_str().unwrap().to_string());
    }
    let team = post(&env, "/api/teams", json!({"name": "search", "lead_kwant_id": bots[0], "member_kwants": bots})).await;
    let team = team["id"].as_str().or(team["team"]["id"].as_str()).expect("the team's id").to_string();
    env.state.db.set_team_framework(&team, Some(framework), stops).await.unwrap();
    let (s, channels) = call(&env.app, "GET", "/api/channels", None).await;
    assert_eq!(s, StatusCode::OK, "{channels}");
    let mut listed = channels.as_array().or_else(|| channels["channels"].as_array()).unwrap().iter();
    let chat = listed.find(|c| c["name"] == "team-search").expect("the team's chat")["id"].as_str().unwrap().to_string();
    Team { env, bots, chat, tag }
}

impl Team {
    async fn say(&self, text: &str) {
        let prompt = format!("{text} REPLYSEQ:{}", self.tag);
        post(&self.env, "/api/chat/send", json!({"channel_id": self.chat, "sender_id": "user", "prompt": prompt})).await;
    }

    /// How many of the team's turns got a prompt with `words`.
    fn turns(&self, words: &str) -> usize {
        invocations_with(words).iter().filter(|p| p.contains(self.tag)).count()
    }

    /// How many turns got the block of the step named `label`.
    fn turns_on(&self, label: &str) -> usize {
        self.turns(&format!("step \"{label}\". You are wearing"))
    }

    /// Everything that follows in the chat is over.
    async fn over(&self) {
        let turns = &self.env.state.turns;
        wait_for("the chain to end", || async { !turns.has_job(&self.chat) && turns.active_turns().is_empty() }).await;
    }

    async fn said(&self, text: &str) -> bool {
        messages(&self.env, &self.chat).await.iter().any(|m| m.text.contains(text))
    }

    async fn drive_state(&self) -> DriveState {
        self.env.state.db.open_framework_change(&self.chat).await.unwrap().expect("the change is open").drive
    }

    /// The watchdog looks `minutes` from now; whether it carried the change on.
    async fn watchdog(&self, minutes: i64) -> bool {
        let at = chrono::Utc::now() + chrono::Duration::minutes(minutes);
        !stage_engine::drive(&self.env.state, at).await.is_empty()
    }

    /// Moves all that happened so far `hours` back: the change, its chat and the item to check.
    async fn hours_pass(&self, hours: i64) {
        for (table, column, chat) in [
            ("framework_changes", "created_at", "context_id"),
            ("framework_changes", "updated_at", "context_id"),
            ("messages", "created_at", "channel_id"),
            ("waiting_on_person", "created_at", "channel_id"),
        ] {
            let sql = format!("UPDATE {table} SET {column} = datetime({column}, '-{hours} hours') WHERE {chat} = '{}'", self.chat);
            self.env.state.db.exec_raw_for_test(&sql).await.unwrap();
        }
    }

    async fn dismiss(&self, item: &str) {
        post(&self.env, &format!("/api/waiting/{item}/dismiss"), json!({})).await;
    }

    async fn change_id(&self) -> String {
        self.env.state.db.open_framework_change(&self.chat).await.unwrap().expect("the change is open").change_id
    }

    /// The person was asked to check the browser step, once. Returns the item's id.
    async fn asked_once(&self) -> String {
        let waiting = self.env.state.db.list_waiting(None).await.unwrap();
        let asks: Vec<_> = waiting.iter().filter(|i| i.kind.as_deref() == Some(STOPPED)).collect();
        assert!(asks.len() == 1 && asks[0].question.contains(CHECK), "{waiting:?}");
        asks[0].id.clone()
    }
}

/// The lead's answer to the person finished the Brief and ended on the Send.
async fn brief_done_on_a_busy_send(tag: &'static str, stops: Option<&str>, next: &[&str]) -> Team {
    let brief = format!("Brief drafted.\n{BRIEF_DONE}");
    let plan: Vec<&str> = std::iter::once(brief.as_str()).chain(next.iter().copied()).collect();
    let t = team(tag, "bmad", stops, &[LEAD, BUILDER], &plan).await;
    t.say(&format!("@Ann add a search page {}", hang(tag))).await;
    busy_step(&t.env, &t.bots[0], &send()).await;
    t.over().await;
    assert!(t.said("Brief drafted.").await, "the Brief is done");
    t
}

#[tokio::test]
async fn a_chat_reply_that_ends_on_a_busy_send_does_not_start_the_next_step() {
    let t = brief_done_on_a_busy_send("nsschat", None, &["Requirements drafted for your read."]).await;
    assert_eq!(t.turns(NEXT), 0, "the Requirements wait for the person's check");
    t.asked_once().await;
}

/// The step sat idle, and the turn the watchdog gave it finished it.
#[tokio::test]
async fn a_watchdog_turn_that_ends_on_a_busy_send_does_not_start_the_next_step() {
    let outline = format!("Here is a first outline. {}", hang("nssnudge"));
    let brief = format!("Brief drafted.\n{BRIEF_DONE}");
    let plan = [outline.as_str(), &brief, "Requirements drafted for your read."];
    let t = team("nssnudge", "bmad", Some("never"), &[LEAD, BUILDER], &plan).await;
    t.say("@Ann add a search page").await;
    wait_for("the outline", || async { t.said("a first outline").await }).await;
    t.over().await;
    assert!(t.watchdog(11).await, "the Brief sat idle");
    busy_step(&t.env, &t.bots[0], &send()).await;
    t.over().await;
    assert!(t.said("Brief drafted.").await, "the watchdog's turn finished the Brief");
    assert_eq!(t.turns(NEXT), 0, "the Requirements wait for the person's check");
    t.asked_once().await;
}

/// The Brief's turn was fine; the one kwant started for the Requirements ended on the Send.
#[tokio::test]
async fn a_next_steps_turn_that_ends_on_a_busy_send_does_not_start_the_step_after_it() {
    let brief = format!("Brief drafted. {}\n{BRIEF_DONE}", hang("nssloop"));
    let prd = format!("Requirements drafted.\n{PRD_DONE}");
    let t = team("nssloop", "bmad", None, &[LEAD, BUILDER], &[&brief, &prd, "Screens drafted for your read."]).await;
    t.say("@Ann add a search page").await;
    wait_for("the Requirements' turn", || async { t.turns(NEXT) == 1 }).await;
    busy_step(&t.env, &t.bots[0], &send()).await;
    t.over().await;
    assert!(t.said("Requirements drafted.").await, "the Requirements are done");
    assert_eq!(t.turns(NEXT), 1, "the step after them waits for the person's check");
    t.asked_once().await;
}

/// The Analyst named the lead in the reply that finished the Brief: the lead's turn runs in the same
/// job, finishes the Requirements and ends on the Send.
#[tokio::test]
async fn a_teammate_named_in_the_reply_that_ends_on_a_busy_send_holds_the_next_step_too() {
    let analyst = ("Rita", "Research Analyst");
    let brief = format!("Brief drafted. @Ann please write the requirements. {}\n{BRIEF_DONE}", hang("nssnamed"));
    let prd = format!("Requirements drafted.\n{PRD_DONE}");
    let plan = [brief.as_str(), &prd, "Screens drafted for your read."];
    let t = team("nssnamed", "bmad", None, &[LEAD, analyst, BUILDER], &plan).await;
    t.say("@Rita add a search page").await;
    busy_step(&t.env, &t.bots[0], &send()).await;
    t.over().await;
    assert!(t.said("Requirements drafted.").await, "the lead finished the Requirements");
    assert_eq!(t.turns(NEXT), 0, "the step after them waits for the person's check");
    t.asked_once().await;
}

/// While the lead's check is open, another bot of the team gets a hand-off's result in the chat.
#[tokio::test]
async fn another_bots_turn_in_the_chat_does_not_start_the_step_that_waits() {
    let writer = ("Cid", "Technical Writer");
    let brief = format!("Brief drafted.\n{BRIEF_DONE}");
    let plan = [brief.as_str(), "Noted, the links are fine.", "Requirements drafted for your read."];
    let t = team("nssother", "bmad", None, &[LEAD, BUILDER, writer], &plan).await;
    t.say(&format!("@Ann add a search page {}", hang("nssother"))).await;
    busy_step(&t.env, &t.bots[0], &send()).await;
    t.over().await;
    let body = json!({"lead_kwant_id": t.bots[1], "specialist_kwant_id": t.bots[2], "channel_id": t.chat,
        "title": "Check the links", "task": "Check the links. REPLYTAG:nssotherlinks"});
    post(&t.env, "/api/delegations", body).await;
    wait_for("Bob's turn on the result", || async { t.turns("finished the task you delegated (“Check the links”)") == 1 }).await;
    t.over().await;
    assert_eq!(t.turns(NEXT), 0, "the Requirements still wait for the person's check");
    t.asked_once().await;
}

/// Dismiss writes nothing in the chat: the watchdog goes on once the chat was quiet for a while.
#[tokio::test]
async fn after_dismiss_the_step_that_waited_starts_once() {
    let t = brief_done_on_a_busy_send("nssdismiss", None, &["Requirements drafted for your read."]).await;
    let item = t.asked_once().await;
    for minutes in [11, 22, 33, 44, 55] {
        assert!(!t.watchdog(minutes).await, "{minutes} minutes: it waits for the person");
    }
    let drive = t.drive_state().await;
    assert!(drive.nudges == 0 && drive.stuck_at.is_none(), "waiting uses up no nudge and isn't Stuck: {drive:?}");

    post(&t.env, &format!("/api/waiting/{item}/dismiss"), json!({})).await;
    assert!(!t.watchdog(5).await, "not idle for 10 minutes yet");
    assert!(t.watchdog(11).await, "the watchdog goes on");
    wait_for("the Requirements' turn", || async { t.said("Requirements drafted").await }).await;
    t.over().await;
    assert_eq!((t.turns_on("Requirements"), t.turns(CARRY_ON), t.turns(NEXT)), (1, 1, 0), "one turn, the watchdog's");
    assert!(!t.watchdog(30).await, "the draft is for the person to read now");
}

/// The bot the person answers wears the next step: that very turn starts it.
#[tokio::test]
async fn after_the_persons_reply_the_step_that_waited_starts_once() {
    let t = brief_done_on_a_busy_send("nssreply", None, &["Requirements drafted for your read."]).await;
    t.asked_once().await;
    t.say("@Ann it went out").await;
    wait_for("the Requirements' turn", || async { t.said("Requirements drafted").await }).await;
    t.over().await;
    assert_eq!((t.turns_on("Requirements"), t.turns(NEXT)), (1, 0), "one turn, the one on the person's reply");
    assert!(!t.watchdog(30).await, "the draft is for the person to read now");
    assert_eq!(t.turns(CARRY_ON), 0);
}

/// The next step is a teammate's, and the lead only thanks the person: the watchdog goes on.
#[tokio::test]
async fn after_a_reply_the_lead_only_thanks_for_a_teammates_step_starts_once() {
    let product = ("Pam", "Product Manager");
    let rules = "Constitution written.\nDone: the constitution is in `.specify/memory/constitution.md`.";
    let plan = [rules, "Good, thanks for checking.", "Spec written for your read."];
    let t = team("nssthanks", "spec-kit", None, &[LEAD, product, BUILDER], &plan).await;
    t.say(&format!("@Ann add a search page {}", hang("nssthanks"))).await;
    busy_step(&t.env, &t.bots[0], &send()).await;
    t.over().await;
    t.asked_once().await;
    t.say("@Ann it went out").await;
    wait_for("the lead's thanks", || async { t.said("thanks for checking").await }).await;
    t.over().await;
    assert_eq!(t.turns(NEXT), 0, "nothing started before the person checked, nor on their words");
    assert!(t.watchdog(11).await, "the watchdog goes on");
    wait_for("the spec's turn", || async { t.said("Spec written").await }).await;
    t.over().await;
    assert_eq!((t.turns_on("Specify"), t.turns(CARRY_ON)), (1, 1), "one turn, its own bot's");
    assert!(!t.watchdog(30).await, "the spec is for the person to read now");
}

/// The person answers the check, then presses Stop on the lead's reply: the step stays put until
/// they write again.
#[tokio::test]
async fn after_a_stop_on_that_reply_the_step_waits_until_the_person_writes_again() {
    let product = ("Pam", "Product Manager");
    let rules = "Constitution written.\nDone: the constitution is in `.specify/memory/constitution.md`.";
    let plan = [rules, "Good, thanks for checking.", "Spec written for your read."];
    let t = team("nssstop", "spec-kit", None, &[LEAD, product, BUILDER], &plan).await;
    t.say(&format!("@Ann add a search page {}", hang("nssstop"))).await;
    busy_step(&t.env, &t.bots[0], &send()).await;
    t.over().await;
    t.asked_once().await;
    t.say("@Ann it went out HANGONCE:nssstopreply:20000").await;
    wait_for("the lead's turn on the reply", || async { t.turns("it went out") > 0 }).await;
    let turn = t.env.state.turns.active_turns().first().expect("the lead's turn runs").turn_id.clone();
    post(&t.env, "/api/chat/cancel", json!({"turn_id": turn})).await;
    t.over().await;
    assert!(t.said("You stopped this reply.").await && !t.said("thanks for checking").await, "the reply was stopped");
    let waiting = t.env.state.db.list_waiting(None).await.unwrap();
    assert!(waiting.iter().all(|i| i.kind.as_deref() != Some(STOPPED)), "the check itself is answered: {waiting:?}");
    for minutes in [11, 30] {
        assert!(!t.watchdog(minutes).await, "{minutes} minutes: the person stopped it");
    }
    assert_eq!((t.turns_on("Specify"), t.turns(NEXT)), (0, 0));

    t.say("@Ann you can go on").await;
    wait_for("the lead's thanks", || async { t.said("thanks for checking").await }).await;
    t.over().await;
    assert!(t.watchdog(11).await, "they wrote again: the watchdog goes on");
    wait_for("the spec's turn", || async { t.said("Spec written").await }).await;
    t.over().await;
    assert_eq!((t.turns_on("Specify"), t.turns(CARRY_ON)), (1, 1), "one turn, its own bot's");
}

// dismissed-check-after-a-day: the watchdog leaves a change alone a day after its last step, but the
// person may deal with the check later than that

#[tokio::test]
async fn a_check_dismissed_after_a_day_starts_the_next_step_once() {
    let t = brief_done_on_a_busy_send("nsslate", None, &["Requirements drafted for your read."]).await;
    let item = t.asked_once().await;
    t.hours_pass(30).await;
    t.dismiss(&item).await;
    for minutes in [1, 9] {
        assert!(!t.watchdog(minutes).await, "{minutes} minutes: not quiet for 10 minutes since the Dismiss");
    }
    assert!(t.watchdog(11).await, "the watchdog goes on");
    wait_for("the Requirements' turn", || async { t.said("Requirements drafted").await }).await;
    t.over().await;
    assert_eq!((t.turns_on("Requirements"), t.turns(CARRY_ON), t.turns(NEXT)), (1, 1, 0), "one turn, the watchdog's");
    assert!(!t.watchdog(30).await, "the draft is for the person to read now");
}

/// What kwant keeps in memory about a change is under its id: under a new one it knows only what the
/// database says, as after a restart.
#[tokio::test]
async fn a_check_dismissed_after_a_day_starts_the_next_step_after_a_restart_too() {
    let t = brief_done_on_a_busy_send("nsslateboot", None, &["Requirements drafted for your read."]).await;
    let item = t.asked_once().await;
    t.hours_pass(30).await;
    t.dismiss(&item).await;
    let id = t.change_id().await;
    let sql = format!("UPDATE framework_changes SET change_id = '{id}-restarted' WHERE change_id = '{id}'");
    assert_eq!(t.env.state.db.exec_raw_for_test(&sql).await.unwrap(), 1);
    assert!(!t.watchdog(9).await, "not quiet for 10 minutes since the Dismiss");
    assert!(t.watchdog(11).await, "the watchdog goes on");
    wait_for("the Requirements' turn", || async { t.said("Requirements drafted").await }).await;
    t.over().await;
    assert_eq!((t.turns_on("Requirements"), t.turns(CARRY_ON), t.turns(NEXT)), (1, 1, 0), "one turn, the watchdog's");
    assert!(!t.watchdog(30).await, "the draft is for the person to read now");
}

#[tokio::test]
async fn a_reply_after_a_day_the_lead_only_thanks_for_starts_a_teammates_step_once() {
    let product = ("Pam", "Product Manager");
    let rules = "Constitution written.\nDone: the constitution is in `.specify/memory/constitution.md`.";
    let plan = [rules, "Good, thanks for checking.", "Spec written for your read."];
    let t = team("nsslatethanks", "spec-kit", None, &[LEAD, product, BUILDER], &plan).await;
    t.say(&format!("@Ann add a search page {}", hang("nsslatethanks"))).await;
    busy_step(&t.env, &t.bots[0], &send()).await;
    t.over().await;
    t.asked_once().await;
    t.hours_pass(30).await;
    t.say("@Ann it went out").await;
    wait_for("the lead's thanks", || async { t.said("thanks for checking").await }).await;
    t.over().await;
    assert_eq!((t.turns_on("Specify"), t.turns(NEXT)), (0, 0), "nothing starts on their words");
    assert!(t.watchdog(11).await, "the watchdog goes on");
    wait_for("the spec's turn", || async { t.said("Spec written").await }).await;
    t.over().await;
    assert_eq!((t.turns_on("Specify"), t.turns(CARRY_ON)), (1, 1), "one turn, its own bot's");
    assert!(!t.watchdog(30).await, "the spec is for the person to read now");
}

// Guards, green before the change too

#[tokio::test]
async fn a_check_still_open_after_a_day_starts_nothing() {
    let t = brief_done_on_a_busy_send("nssopen", None, &["Requirements drafted for your read."]).await;
    t.hours_pass(30).await;
    for minutes in [1, 11, 60] {
        assert!(!t.watchdog(minutes).await, "{minutes} minutes: it waits for the person");
    }
    t.asked_once().await;
}

/// The Brief isn't done and there is nothing to check: the person's words don't wake it after a day.
#[tokio::test]
async fn a_change_a_day_old_with_nothing_to_check_starts_nothing() {
    let plan = ["Here is a first outline.", "Glad to hear it.", "Brief drafted."];
    let t = team("nssnocheck", "bmad", Some("never"), &[LEAD, BUILDER], &plan).await;
    t.say("@Ann add a search page").await;
    wait_for("the outline", || async { t.said("a first outline").await }).await;
    t.over().await;
    let id = t.change_id().await;
    t.hours_pass(30).await;
    assert!(!t.watchdog(11).await, "a day old");
    t.say("@Ann it went out").await;
    wait_for("the lead's answer", || async { t.said("Glad to hear it").await }).await;
    t.over().await;
    assert_eq!(t.change_id().await, id, "still the same change");
    for minutes in [11, 60] {
        assert!(!t.watchdog(minutes).await, "{minutes} minutes: a day old, and nobody was asked to check a step");
    }
    assert_eq!(t.turns(CARRY_ON), 0);
}

#[tokio::test]
async fn a_check_dismissed_over_a_week_after_the_step_starts_nothing() {
    let t = brief_done_on_a_busy_send("nssweek", None, &["Requirements drafted for your read."]).await;
    let item = t.asked_once().await;
    t.hours_pass(8 * 24).await;
    t.dismiss(&item).await;
    for minutes in [1, 11, 60] {
        assert!(!t.watchdog(minutes).await, "{minutes} minutes: old work stays put");
    }
    assert_eq!(t.turns(CARRY_ON), 0);
}

/// Within the day nothing changed: the chat was quiet for long enough already.
#[tokio::test]
async fn a_check_dismissed_within_the_day_starts_the_next_step_at_the_next_look() {
    let t = brief_done_on_a_busy_send("nssday", None, &["Requirements drafted for your read."]).await;
    let item = t.asked_once().await;
    t.hours_pass(20).await;
    assert!(!t.watchdog(1).await, "it waits for the person");
    t.dismiss(&item).await;
    assert!(t.watchdog(1).await, "the watchdog goes on");
    wait_for("the Requirements' turn", || async { t.said("Requirements drafted").await }).await;
    t.over().await;
    assert_eq!((t.turns_on("Requirements"), t.turns(CARRY_ON)), (1, 1));
}

#[tokio::test]
async fn after_a_late_dismiss_a_new_request_still_replaces_the_old_change() {
    let t = brief_done_on_a_busy_send("nssreplace", None, &["Here is a first outline."]).await;
    let (item, old) = (t.asked_once().await, t.change_id().await);
    t.hours_pass(30).await;
    t.dismiss(&item).await;
    t.say("@Ann add a contact page").await;
    wait_for("the outline", || async { t.said("a first outline").await }).await;
    t.over().await;
    assert_ne!(t.change_id().await, old, "the new request has its own change");
}

/// A bot's message closes the note of a step that sent nothing: the person dealt with nothing.
#[tokio::test]
async fn a_bots_message_after_a_day_that_closes_the_note_starts_nothing() {
    let t = brief_done_on_a_busy_send("nssbotwrote", None, &["Requirements drafted for your read."]).await;
    t.asked_once().await;
    t.hours_pass(30).await;
    let kind = "json_extract(meta, '$.kind') = 'browser_busy_stopped'";
    let sql = format!("UPDATE messages SET meta = json_set(meta, '$.outward', json('false')) WHERE channel_id = '{}' AND {kind}", t.chat);
    t.env.state.db.exec_raw_for_test(&sql).await.unwrap();
    waiting::person_wrote(&t.env.state, Some(&t.chat), None, None, false).await;
    assert!(t.env.state.db.list_waiting(None).await.unwrap().iter().all(|i| i.kind.as_deref() != Some(STOPPED)), "the note is closed");
    for minutes in [11, 60] {
        assert!(!t.watchdog(minutes).await, "{minutes} minutes: a day old, and the person said nothing");
    }
    assert_eq!(t.turns(CARRY_ON), 0);
}

/// The person's message and a next step's own turn each finish a step: the next one starts at once.
#[tokio::test]
async fn finished_steps_without_a_busy_step_start_the_next_one_at_once() {
    let brief = format!("Brief drafted.\n{BRIEF_DONE}");
    let prd = format!("Requirements drafted.\n{PRD_DONE}");
    let t = team("nssplain", "bmad", None, &[LEAD, BUILDER], &[&brief, &prd, "Screens drafted for your read."]).await;
    t.say("@Ann add a search page").await;
    wait_for("the step after the Requirements", || async { t.said("Screens drafted").await }).await;
    t.over().await;
    assert_eq!(t.turns(NEXT), 2, "the Requirements, then the step after them");
}

#[tokio::test]
async fn a_watchdog_turn_without_a_busy_step_starts_the_next_step_at_once() {
    let brief = format!("Brief drafted.\n{BRIEF_DONE}");
    let plan = ["Here is a first outline.", &brief, "Requirements drafted for your read."];
    let t = team("nssidle", "bmad", Some("never"), &[LEAD, BUILDER], &plan).await;
    t.say("@Ann add a search page").await;
    wait_for("the outline", || async { t.said("a first outline").await }).await;
    t.over().await;
    assert!(t.watchdog(11).await, "the Brief sat idle");
    wait_for("the Requirements' turn", || async { t.said("Requirements drafted").await }).await;
    t.over().await;
    assert_eq!((t.turns(CARRY_ON), t.turns(NEXT)), (1, 1));
}

/// kwant runs a harmless step again by itself, so there is nothing for the person to check.
#[tokio::test]
async fn a_harmless_busy_step_holds_no_next_step_back() {
    let brief = format!("Brief drafted.\n{BRIEF_DONE}");
    let t = team("nssscroll", "bmad", None, &[LEAD, BUILDER], &[&brief, "Requirements drafted for your read."]).await;
    t.say(&format!("@Ann add a search page {}", hang("nssscroll"))).await;
    busy_step(&t.env, &t.bots[0], &json!({"action": "scroll"})).await;
    wait_for("the Requirements' turn", || async { t.said("Requirements drafted").await }).await;
    t.over().await;
    assert_eq!(t.turns(NEXT), 1, "the Requirements start at once");
    let waiting = t.env.state.db.list_waiting(None).await.unwrap();
    assert!(waiting.iter().all(|i| i.kind.as_deref() != Some(STOPPED)), "and nobody is asked: {waiting:?}");
}

// nudge-says-check-an-earlier-step: the watchdog carries on a step during which the person was asked
// to check a browser step, and its prompt says to check that first

/// The lead's first turn on the Brief ended on the Send, and the Brief isn't done.
async fn brief_begun_on_a_busy_send(tag: &'static str, next: &[&str]) -> Team {
    let plan: Vec<&str> = std::iter::once("Here is a first outline.").chain(next.iter().copied()).collect();
    let t = team(tag, "bmad", Some("never"), &[LEAD, BUILDER], &plan).await;
    t.say(&format!("@Ann add a search page {}", hang(tag))).await;
    busy_step(&t.env, &t.bots[0], &send()).await;
    t.over().await;
    assert!(t.said("a first outline").await, "the Brief is begun");
    t
}

/// The second time too, though the change was saved inside the step in between.
#[tokio::test]
async fn every_nudge_of_a_step_with_a_dismissed_check_says_to_check_it() {
    let t = brief_begun_on_a_busy_send("nsecheck", &["Here is a second outline.", "Here is a third outline."]).await;
    t.dismiss(&t.asked_once().await).await;
    assert!(t.watchdog(11).await, "the Brief sat idle");
    wait_for("the second outline", || async { t.said("a second outline").await }).await;
    t.over().await;
    assert_eq!((t.turns(CARRY_ON), t.turns(EARLIER)), (1, 1));

    let mut change = t.env.state.db.open_framework_change(&t.chat).await.unwrap().expect("the change is open");
    change.updated_at = chrono::Utc::now();
    t.env.state.db.update_framework_change(&change).await.unwrap();
    assert!(t.watchdog(30).await, "the Brief sat idle again");
    wait_for("the third outline", || async { t.said("a third outline").await }).await;
    t.over().await;
    assert_eq!((t.turns(CARRY_ON), t.turns(EARLIER)), (2, 2));
}

#[tokio::test]
async fn a_nudge_after_the_person_wrote_about_the_check_says_to_check_it() {
    let t = brief_begun_on_a_busy_send("nsewrote", &["Good, thanks for checking.", "Here is a second outline."]).await;
    t.asked_once().await;
    t.say("@Ann it went out").await;
    wait_for("the lead's thanks", || async { t.said("thanks for checking").await }).await;
    t.over().await;
    assert!(t.watchdog(11).await, "the Brief sat idle");
    wait_for("the second outline", || async { t.said("a second outline").await }).await;
    t.over().await;
    assert_eq!((t.turns(CARRY_ON), t.turns(EARLIER)), (1, 1));
}

/// The Brief was fine; the Requirements' own turn ended on the Send and didn't finish them.
#[tokio::test]
async fn a_nudge_of_a_later_step_with_its_own_check_says_to_check_it() {
    let brief = format!("Brief drafted. {}\n{BRIEF_DONE}", hang("nselater"));
    let plan = [brief.as_str(), "Requirements begun.", "Requirements half written."];
    let t = team("nselater", "bmad", Some("never"), &[LEAD, BUILDER], &plan).await;
    t.say("@Ann add a search page").await;
    wait_for("the Requirements' turn", || async { t.turns(NEXT) == 1 }).await;
    busy_step(&t.env, &t.bots[0], &send()).await;
    t.over().await;
    assert!(t.said("Requirements begun.").await, "the Requirements aren't done");
    t.dismiss(&t.asked_once().await).await;
    assert!(t.watchdog(11).await, "the Requirements sat idle");
    wait_for("their next turn", || async { t.said("half written").await }).await;
    t.over().await;
    assert_eq!((t.turns(CARRY_ON), t.turns(EARLIER)), (1, 1));
}

// Guards, green before the change too

#[tokio::test]
async fn a_nudge_of_the_step_after_the_checked_one_does_not_mention_it() {
    let t = brief_done_on_a_busy_send("nsenext", Some("never"), &["Requirements begun."]).await;
    t.dismiss(&t.asked_once().await).await;
    assert!(t.watchdog(11).await, "the Requirements sat idle");
    wait_for("the Requirements' turn", || async { t.said("Requirements begun").await }).await;
    t.over().await;
    assert_eq!((t.turns(CARRY_ON), t.turns(EARLIER)), (1, 0));
}

#[tokio::test]
async fn a_nudge_does_not_mention_another_chats_check() {
    let plan = ["Here is a first outline.", "Here is a second outline."];
    let t = team("nseelse", "bmad", Some("never"), &[LEAD, BUILDER], &plan).await;
    t.say("@Ann add a search page").await;
    wait_for("the outline", || async { t.said("a first outline").await }).await;
    t.over().await;
    let elsewhere = post(&t.env, "/api/channels", json!({"name": "elsewhere", "member_kwants": [t.bots[0]]})).await["id"].as_str().unwrap().to_string();
    let note = NewMessage {
        channel_id: Some(elsewhere.clone()),
        direct_kwant_id: None,
        sender_role: "system".into(),
        sender_id: "kwnt".into(),
        text: CHECK.into(),
        reasoning_content: None,
        tool_calls: None,
        tokens_used: 0,
    };
    let meta = json!({"kind": "browser_busy_stopped", "outward": true});
    let note = t.env.state.db.insert_message_with(&note, &MessageExtra { thread_id: None, meta: Some(meta) }).await.unwrap();
    t.env.state.db.add_stopped(&t.bots[0], Some(&elsewhere), None, None, Some(&note.id), CHECK, None).await.unwrap();
    t.dismiss(&t.asked_once().await).await;
    assert!(t.watchdog(11).await, "the Brief sat idle");
    wait_for("the second outline", || async { t.said("a second outline").await }).await;
    t.over().await;
    assert_eq!((t.turns(CARRY_ON), t.turns(EARLIER)), (1, 0));
}

// nudge-counts-every-check-question: a restart cut a browser step off that may have gone out, and
// asked the person to check it, as a busy browser does. A step that can't have gone out asks nothing

/// The first bot's turn drafted an outline, and the Brief isn't done.
async fn brief_begun(tag: &'static str, stops: Option<&str>, next: &[&str]) -> Team {
    let plan: Vec<&str> = std::iter::once("Here is a first outline.").chain(next.iter().copied()).collect();
    let t = team(tag, "bmad", stops, &[LEAD, BUILDER], &plan).await;
    t.say("@Ann add a search page").await;
    wait_for("the outline", || async { t.said("a first outline").await }).await;
    t.over().await;
    t
}

/// kwant restarts while the lead is in the middle of `step` in the team's chat. The reply was a
/// continuation already, so it isn't continued again, whatever the step.
async fn cut_off(t: &Team, step: Value, asks: bool) {
    let steps = json!([{"id": "s1", "name": "browser_act", "args": step.to_string(), "read_only": false, "done": false}]);
    let turn = RunningTurn {
        turn_id: format!("cut-off-{}", t.tag),
        kwant_id: t.bots[0].clone(),
        kwant_name: "Ann".into(),
        channel_id: Some(t.chat.clone()),
        started_at: chrono::Utc::now(),
        asks: Some(asks),
        prompt: Some("add a search page".into()),
        steps: Some(steps.to_string()),
        resumed: Some(true),
        ..Default::default()
    };
    t.env.state.db.add_running_turn(&turn).await.unwrap();
    assert_eq!(routes::interrupt_running_turns(&t.env.state).await, 1);
    assert!(t.said("Ann").await && t.said("restart").await, "the notice is in the chat");
}

/// The one item the restart left in Needs you, which asks to check the step or doesn't.
async fn restart_asked_once(t: &Team, check: bool) -> String {
    let waiting = t.env.state.db.list_waiting(None).await.unwrap();
    let asks: Vec<_> = waiting.iter().filter(|i| i.kind.as_deref() == Some(STOPPED)).collect();
    assert!(asks.len() == 1 && asks[0].check_question == check, "{waiting:?}");
    asks[0].id.clone()
}

/// Something in the team's chat, saved without starting a turn.
async fn write(t: &Team, role: &str, text: &str, meta: Option<Value>) -> String {
    let note = NewMessage {
        channel_id: Some(t.chat.clone()),
        direct_kwant_id: None,
        sender_role: role.into(),
        sender_id: if role == "user" { "user" } else { "kwnt" }.into(),
        text: text.into(),
        reasoning_content: None,
        tool_calls: None,
        tokens_used: 0,
    };
    t.env.state.db.insert_message_with(&note, &MessageExtra { thread_id: None, meta }).await.unwrap().id
}

/// The person's message whose turn a restart cuts off.
async fn person_writes(t: &Team) {
    write(t, "user", &format!("@Ann go on REPLYSEQ:{}", t.tag), None).await;
}

/// The busy browser's notes in the chat are about a step that can't have gone out.
async fn make_harmless(t: &Team) {
    let kind = "json_extract(meta, '$.kind') = 'browser_busy_stopped'";
    let sql = format!("UPDATE messages SET meta = json_set(meta, '$.outward', json('false')) WHERE channel_id = '{}' AND {kind}", t.chat);
    t.env.state.db.exec_raw_for_test(&sql).await.unwrap();
}

/// The second outline is written; how many nudges there were, and how many said to check.
async fn second_outline(t: &Team) -> (usize, usize) {
    wait_for("the second outline", || async { t.said("a second outline").await }).await;
    t.over().await;
    (t.turns(CARRY_ON), t.turns(EARLIER))
}

#[tokio::test]
async fn a_nudge_after_a_restarts_check_says_to_check_it() {
    let t = brief_begun("ncerestart", Some("never"), &["Here is a second outline."]).await;
    cut_off(&t, send(), true).await;
    let item = restart_asked_once(&t, true).await;
    assert!(!t.watchdog(11).await, "it waits for the person");
    t.dismiss(&item).await;
    assert!(t.watchdog(11).await, "the Brief sat idle");
    assert_eq!(second_outline(&t).await, (1, 1));
}

#[tokio::test]
async fn a_nudge_after_a_harmless_busy_step_does_not_mention_it() {
    let t = brief_begun_on_a_busy_send("nceharmless", &["Here is a second outline."]).await;
    let item = t.asked_once().await;
    make_harmless(&t).await;
    t.dismiss(&item).await;
    assert!(t.watchdog(11).await, "the Brief sat idle");
    assert_eq!(second_outline(&t).await, (1, 0));
}

/// Outside `never` the watchdog waits for a bot that spoke last. The restart's note is no such bot
/// once the person has dealt with it.
#[tokio::test]
async fn a_restarts_check_the_person_dealt_with_does_not_hold_the_team() {
    let t = brief_begun("ncespoke", None, &["Here is a second outline."]).await;
    person_writes(&t).await;
    cut_off(&t, send(), true).await;
    let item = restart_asked_once(&t, true).await;
    assert!(!t.watchdog(11).await, "it waits for the person");
    t.dismiss(&item).await;
    assert!(t.watchdog(11).await, "the watchdog goes on");
    assert_eq!(second_outline(&t).await, (1, 1));
}

/// A restart asked the person to check a step of the Brief. Then the Analyst's turn on a hand-off's
/// result finishes the Brief. The writer's task quotes the person's request, so the writer takes a
/// planned answer too.
async fn brief_done_beside_a_restarts_check(tag: &'static str) -> Team {
    let who = [LEAD, ("Rita", "Research Analyst"), BUILDER, ("Cid", "Technical Writer")];
    let brief = format!("Brief drafted.\n{BRIEF_DONE}");
    let plan = ["Here is a first outline.", "The links are fine.", &brief, "Requirements drafted for your read."];
    let t = team(tag, "bmad", None, &who, &plan).await;
    t.say("@Rita add a search page").await;
    wait_for("the outline", || async { t.said("a first outline").await }).await;
    t.over().await;
    cut_off(&t, send(), true).await;
    let body = json!({"lead_kwant_id": t.bots[1], "specialist_kwant_id": t.bots[3], "channel_id": t.chat,
        "title": "Check the links", "task": "Check the links."});
    post(&t.env, "/api/delegations", body).await;
    wait_for("Rita's turn on the result", || async { t.said("Brief drafted.").await }).await;
    t.over().await;
    t
}

#[tokio::test]
async fn a_restarts_open_check_holds_the_next_step() {
    let t = brief_done_beside_a_restarts_check("nceholds").await;
    assert_eq!(t.turns(NEXT), 0, "the Requirements wait for the person's check");
    let item = restart_asked_once(&t, true).await;
    assert!(!t.watchdog(11).await, "so does the watchdog");
    t.dismiss(&item).await;
    assert!(t.watchdog(11).await, "the watchdog goes on");
    wait_for("the Requirements' turn", || async { t.said("Requirements drafted").await }).await;
    t.over().await;
    assert_eq!((t.turns_on("Requirements"), t.turns(CARRY_ON), t.turns(NEXT)), (1, 1, 0), "one turn, the watchdog's");
}

#[tokio::test]
async fn a_restarts_check_dismissed_after_a_day_starts_the_next_step_once() {
    let t = brief_done_beside_a_restarts_check("ncelate").await;
    let item = restart_asked_once(&t, true).await;
    t.hours_pass(30).await;
    t.dismiss(&item).await;
    assert!(!t.watchdog(9).await, "not quiet for 10 minutes since the Dismiss");
    assert!(t.watchdog(11).await, "the watchdog goes on");
    wait_for("the Requirements' turn", || async { t.said("Requirements drafted").await }).await;
    t.over().await;
    assert_eq!((t.turns_on("Requirements"), t.turns(CARRY_ON), t.turns(NEXT)), (1, 1, 0), "one turn, the watchdog's");
}

// Guards, green before the change too

#[tokio::test]
async fn a_nudge_after_a_restart_in_a_harmless_step_does_not_mention_it() {
    let t = brief_begun("nceplain", Some("never"), &["Here is a second outline."]).await;
    cut_off(&t, json!({"action": "scroll"}), true).await;
    t.dismiss(&restart_asked_once(&t, false).await).await;
    assert!(t.watchdog(11).await, "the Brief sat idle");
    assert_eq!(second_outline(&t).await, (1, 0));
}

/// Outside `never` too, whichever turn left the note: the person's own here, so no step waited for it.
#[tokio::test]
async fn a_harmless_busy_step_the_person_dealt_with_does_not_hold_the_team() {
    let t = brief_begun("nceown", None, &["Here is a second outline."]).await;
    person_writes(&t).await;
    let note = write(&t, "system", CHECK, Some(json!({"kind": "browser_busy_stopped", "outward": false}))).await;
    let item = t.env.state.db.add_stopped(&t.bots[0], Some(&t.chat), None, None, Some(&note), CHECK, None).await.unwrap().0;
    t.dismiss(&item.id).await;
    assert!(t.watchdog(11).await, "the watchdog goes on");
    assert_eq!(second_outline(&t).await.0, 1);
}

#[tokio::test]
async fn a_harmless_busy_step_dismissed_after_a_day_starts_the_next_step() {
    let t = brief_done_on_a_busy_send("nceaday", None, &["Requirements drafted for your read."]).await;
    let item = t.asked_once().await;
    make_harmless(&t).await;
    t.hours_pass(30).await;
    t.dismiss(&item).await;
    assert!(t.watchdog(11).await, "the watchdog goes on");
    wait_for("the Requirements' turn", || async { t.said("Requirements drafted").await }).await;
    t.over().await;
    assert_eq!((t.turns_on("Requirements"), t.turns(CARRY_ON), t.turns(NEXT)), (1, 1, 0), "one turn, the watchdog's");
}

/// Nobody was asked about the step, so nobody can have dealt with it: the note is a reason to wait.
#[tokio::test]
async fn a_restarts_note_nobody_was_asked_about_still_holds_the_team() {
    let t = brief_begun("ncenobody", None, &["Here is a second outline."]).await;
    person_writes(&t).await;
    cut_off(&t, send(), false).await;
    for minutes in [11, 60] {
        assert!(!t.watchdog(minutes).await, "{minutes} minutes: it waits for the person");
    }
    assert_eq!(t.turns(CARRY_ON), 0);
}

// stop-holds-after-a-late-dismiss: a pressed Stop holds the team until the person writes again, on a
// team that never stops for them too, whatever they do with an older check

/// The person presses Stop on the turn whose prompt has `words`.
async fn stop(t: &Team, words: &str) {
    wait_for("the turn to stop", || async { t.turns(words) > 0 }).await;
    post(&t.env, "/api/chat/cancel", json!({"channel_id": t.chat})).await;
    t.over().await;
    assert!(t.said("You stopped this reply.").await, "the reply was stopped");
}

/// The person writes again: the lead answers, and after that the watchdog goes on by itself.
async fn goes_on_once_they_write(t: &Team, minutes: i64) {
    t.say("@Ann go on").await;
    second_outline(t).await;
    assert!(t.watchdog(minutes).await, "they wrote again: the watchdog goes on");
    wait_for("the third outline", || async { t.said("a third outline").await }).await;
    t.over().await;
}

const TWO_MORE: [&str; 2] = ["Here is a second outline.", "Here is a third outline."];

#[tokio::test]
async fn a_stop_holds_a_team_that_never_stops_until_the_person_writes_again() {
    let t = brief_begun("shlplain", Some("never"), &TWO_MORE).await;
    t.say("@Ann it looks good so far HANGONCE:shlplainreply:20000").await;
    stop(&t, "it looks good so far").await;
    for minutes in [11, 30] {
        assert!(!t.watchdog(minutes).await, "{minutes} minutes: the person stopped it");
    }
    goes_on_once_they_write(&t, 11).await;
    assert_eq!(t.turns(CARRY_ON), 1, "one turn, after they wrote");
}

/// The turn they stopped is one the watchdog gave the team, not an answer to them.
#[tokio::test]
async fn a_stop_on_the_watchdogs_turn_holds_the_team_too() {
    let plan = ["Here is a first outline. HANGONCE:shlnudgeturn:20000", TWO_MORE[0], TWO_MORE[1]];
    let t = team("shlnudge", "bmad", Some("never"), &[LEAD, BUILDER], &plan).await;
    t.say("@Ann add a search page").await;
    wait_for("the outline", || async { t.said("a first outline").await }).await;
    t.over().await;
    assert!(t.watchdog(11).await, "the Brief sat idle");
    stop(&t, CARRY_ON).await;
    for minutes in [40, 60] {
        assert!(!t.watchdog(minutes).await, "{minutes} minutes: the person stopped it");
    }
    goes_on_once_they_write(&t, 40).await;
    assert_eq!(t.turns(CARRY_ON), 2, "the one they stopped, and one after they wrote");
}

/// Another turn asked them to check a browser step before they pressed Stop; they deal with it a day
/// later.
#[tokio::test]
async fn a_check_dismissed_a_day_after_a_stop_starts_nothing() {
    let t = brief_begun("shllate", Some("never"), &TWO_MORE).await;
    t.say("@Ann it looks good so far HANGONCE:shllatereply:20000").await;
    wait_for("the lead's turn", || async { t.turns("it looks good so far") > 0 }).await;
    let note = write(&t, "system", CHECK, Some(json!({"kind": "browser_busy_stopped", "outward": true}))).await;
    t.env.state.db.add_stopped(&t.bots[0], Some(&t.chat), None, None, Some(&note), CHECK, None).await.unwrap();
    stop(&t, "it looks good so far").await;
    let item = t.asked_once().await;
    assert!(!t.watchdog(11).await, "it waits for the person");
    // Saved after they were asked, as a finished step is: a later check wakes no old change
    let mut change = t.env.state.db.open_framework_change(&t.chat).await.unwrap().expect("the change is open");
    change.updated_at = chrono::Utc::now();
    t.env.state.db.update_framework_change(&change).await.unwrap();

    t.hours_pass(30).await;
    t.dismiss(&item).await;
    for minutes in [11, 30] {
        assert!(!t.watchdog(minutes).await, "{minutes} minutes: the check is dealt with, the Stop still holds");
    }
    goes_on_once_they_write(&t, 11).await;
    assert_eq!(t.turns(CARRY_ON), 1, "one turn, after they wrote");
}

/// They stopped the Analyst's reply. Its turn on a hand-off's result then finishes the Brief.
#[tokio::test]
async fn after_a_stop_another_turn_of_the_chat_does_not_start_the_next_step() {
    let who = [LEAD, ("Rita", "Research Analyst"), BUILDER, ("Cid", "Technical Writer")];
    let brief = format!("Brief drafted.\n{BRIEF_DONE}");
    let plan = ["Here is a first outline.", "The links are fine.", &brief, "Requirements drafted for your read."];
    let t = team("shlnext", "bmad", Some("never"), &who, &plan).await;
    t.say("@Rita add a search page").await;
    wait_for("the outline", || async { t.said("a first outline").await }).await;
    t.over().await;
    t.say("@Rita it looks good so far HANGONCE:shlnextreply:20000").await;
    stop(&t, "it looks good so far").await;
    let body = json!({"lead_kwant_id": t.bots[1], "specialist_kwant_id": t.bots[3], "channel_id": t.chat,
        "title": "Check the links", "task": "Check the links."});
    post(&t.env, "/api/delegations", body).await;
    wait_for("Rita's turn on the result", || async { t.said("Brief drafted.").await }).await;
    t.over().await;
    assert_eq!(t.turns(NEXT), 0, "the person stopped it: the Requirements wait");
    assert!(!t.watchdog(11).await, "so does the watchdog");

    t.say("@Ann go on").await;
    wait_for("the Requirements' turn", || async { t.said("Requirements drafted").await }).await;
    t.over().await;
    assert_eq!((t.turns_on("Requirements"), t.turns(NEXT)), (1, 0), "one turn, the one on the person's message");
}

// Guards, green before the change too

#[tokio::test]
async fn without_a_stop_a_check_dismissed_after_a_day_starts_the_next_step_of_a_team_that_never_stops() {
    let t = brief_done_on_a_busy_send("shlnostop", Some("never"), &["Requirements drafted for your read."]).await;
    let item = t.asked_once().await;
    t.hours_pass(30).await;
    t.dismiss(&item).await;
    assert!(t.watchdog(11).await, "the watchdog goes on");
    wait_for("the Requirements' turn", || async { t.said("Requirements drafted").await }).await;
    t.over().await;
    assert_eq!((t.turns_on("Requirements"), t.turns(CARRY_ON), t.turns(NEXT)), (1, 1, 0), "one turn, the watchdog's");
}

/// An archive or a move ends a turn too, and leaves the same line in the chat.
#[tokio::test]
async fn a_turn_ended_by_something_else_than_a_stop_does_not_hold_the_team() {
    let t = brief_begun("shlother", Some("never"), &TWO_MORE).await;
    t.say("@Ann it looks good so far HANGONCE:shlotherreply:20000").await;
    wait_for("the lead's turn", || async { t.turns("it looks good so far") > 0 }).await;
    assert!(t.env.state.turns.cancel(Some(&t.chat)) > 0);
    t.over().await;
    assert!(t.watchdog(11).await, "the watchdog goes on");
    assert_eq!(second_outline(&t).await.0, 1);
}

/// Retry on an approval card that ran out writes nothing in the chat, but the person wants it to go on.
#[tokio::test]
async fn retry_on_an_expired_card_after_a_stop_lets_the_team_go_on() {
    let t = brief_begun("shlretry", Some("never"), &TWO_MORE).await;
    t.say("@Ann it looks good so far HANGONCE:shlretryreply:20000").await;
    stop(&t, "it looks good so far").await;
    let db = &t.env.state.db;
    let card = NewApproval {
        turn_id: "shlretry-turn".into(),
        kwant_id: t.bots[0].clone(),
        tool_name: "Bash".into(),
        parameters: json!({"arguments": {"command": "ls"}}),
    };
    let card = db.save_approval(&card).await.unwrap().id;
    assert!(db.park_approval(&card, &json!({"channel_id": t.chat})).await.unwrap());
    db.backdate_approval_for_test(&card, 25).await.unwrap();
    assert_eq!(mcp_runtime::expire_unanswered(&t.env.state).await, 1);
    assert!(!t.watchdog(11).await, "the card's Retry waits for the person");

    let v = post(&t.env, &format!("/api/approvals/{card}/retry"), json!({})).await;
    assert_eq!(v["resumed"], "new_turn", "{v}");
    second_outline(&t).await;
    assert!(t.watchdog(11).await, "they pressed Retry: the watchdog goes on");
    wait_for("the third outline", || async { t.said("a third outline").await }).await;
    t.over().await;
    assert_eq!(t.turns(CARRY_ON), 1);
}
