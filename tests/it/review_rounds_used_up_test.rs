//! last-review-gets-its-fix: a Framework's review used up its three rounds and still found things.
//! In `never`, with nothing critical open, the Build gets one last fix and the next step follows,
//! which says that fix wasn't reviewed again. Otherwise the change stops on a card that says what is
//! open, and its two choices do what they say: fix it, or go on with it open.
//!
//! The team's lead wears every coding step here (nobody else can), so each turn is its own and the
//! planned answers come in order. Everything goes through the API and the database.

use crate::common::*;
use axum::http::StatusCode;
use kwnt::db::framework_changes::{DriveState, NewChange, StepState};
use kwnt::server::{keep_going, stage_engine};
use kwnt::teams::methods;
use serde_json::{json, Value};

const ONE_IMPORTANT: &str = "The retry isn't covered by a test.\nDone: reviewed lin-x, 0 critical, 1 important, 9 minor";
const ONE_CRITICAL: &str = "Anyone can read the notes.\nDone: reviewed lin-x, 1 critical, 2 important, 0 minor";
const FIXED: &str = "Fixed what the review found. test result: ok. 5 passed; 0 failed\nDone: fixed on lin-x";
const CLEAN: &str = "All good now.\nDone: reviewed lin-x, 0 critical, 0 important, 1 minor";
const FINISHED: &str = "Branch is ready. test result: ok. 9 passed; 0 failed\nDone: lin-x is ready";
/// Only the last fix's block says this, and only the block of the step after it says the second.
const LAST_FIX: &str = "This is the last fix: no review follows it";
const NOT_REVIEWED: &str = "the last fix after it wasn't reviewed again";
/// Only the block of the step after "Don’t fix it" says this.
const LEFT_OPEN: &str = "The person chose to go on with them open";

struct Team {
    env: Env,
    id: String,
    chat: String,
    change: String,
    /// In every prompt of this test, and the name of its planned answers.
    tag: &'static str,
}

/// A change of `framework` on its review step, whose three rounds are used up; the team's turns
/// answer `plan` in turn.
async fn on_the_last_review(tag: &'static str, framework: &str, stops: &str, review: &str, plan: &[&str]) -> Team {
    let env = setup().await;
    env.state.db.set_setting(keep_going::SETTING, "0").await.unwrap();
    env.state.db.set_setting("mission_board", "false").await.unwrap();
    plan_replies(tag, plan);
    let mut bots = Vec::new();
    for (name, title) in [("Ann", "Tech Lead"), ("Cid", "Technical Writer")] {
        let body = json!({"name": name, "title": title, "persona_prompt": "", "avatar_sprite": "s", "driver_type": "cli", "preferred_model": "claude"});
        bots.push(post(&env, "/api/kwants", body).await["id"].as_str().unwrap().to_string());
    }
    let team = post(&env, "/api/teams", json!({"name": "search", "lead_kwant_id": bots[0], "member_kwants": bots})).await;
    let id = team["id"].as_str().or(team["team"]["id"].as_str()).expect("the team's id").to_string();
    env.state.db.set_team_framework(&id, Some(framework), Some(stops)).await.unwrap();
    let (s, channels) = call(&env.app, "GET", "/api/channels", None).await;
    assert_eq!(s, StatusCode::OK, "{channels}");
    let mut listed = channels.as_array().or_else(|| channels["channels"].as_array()).unwrap().iter();
    let chat = listed.find(|c| c["name"] == "team-search").expect("the team's chat")["id"].as_str().unwrap().to_string();

    let all = &methods::get(framework).unwrap().tracks.all;
    let at = all.iter().position(|s| s == review).expect("the review step");
    let status = |i: usize| if i < at { "done" } else if i == at { "now" } else { "upcoming" };
    let steps = all.iter().enumerate().map(|(i, s)| StepState { id: s.clone(), status: status(i).into(), file_path: None, since: None }).collect();
    let new = NewChange {
        team_id: id.clone(),
        lead_bot_id: bots[0].clone(),
        context_id: chat.clone(),
        message_id: None,
        title: "add a search page".into(),
        framework_id: framework.into(),
        stop_mode: stops.into(),
        path: "all".into(),
        path_by: "person".into(),
        fallback_reason: None,
        steps,
    };
    let change = env.state.db.create_framework_change(&new).await.unwrap().change_id;
    let drive = DriveState { review_rounds: 3, findings: Some("Done: reviewed lin-x, 0 critical, 1 important".into()), ..Default::default() };
    env.state.db.set_framework_change_drive(&change, &drive).await.unwrap();
    Team { env, id, chat, change, tag }
}

async fn post(env: &Env, path: &str, body: Value) -> Value {
    let (s, v) = call(&env.app, "POST", path, Some(body)).await;
    assert!(s.is_success(), "{path}: {s} {v}");
    v
}

impl Team {
    /// The person asks for the review's turn, and everything that follows is over once `said` is.
    async fn review(&self, said: &str) {
        let prompt = format!("@Ann go on with the review REPLYSEQ:{}", self.tag);
        self.say(&prompt).await;
        self.until(said).await;
    }

    async fn say(&self, prompt: &str) {
        post(&self.env, "/api/chat/send", json!({"channel_id": self.chat, "sender_id": "user", "prompt": prompt})).await;
    }

    async fn until(&self, said: &str) {
        wait_for(said, || async { messages(&self.env, &self.chat).await.iter().any(|m| m.sender_role == "kwant" && m.text.contains(said)) }).await;
        self.over().await;
    }

    async fn over(&self) {
        let turns = &self.env.state.turns;
        wait_for("the chain to end", || async { !turns.has_job(&self.chat) && turns.active_turns().is_empty() }).await;
    }

    /// The prompts of this test with `words`.
    fn prompts(&self, words: &str) -> Vec<String> {
        invocations_with(words).into_iter().filter(|p| p.contains(self.tag)).collect()
    }

    /// How many turns got the block of each step in `labels`.
    fn turns_on(&self, labels: &[&str]) -> Vec<usize> {
        labels.iter().map(|l| self.prompts(&format!("step \"{l}\". You are wearing")).len()).collect()
    }

    /// The change as the person's app reads it.
    async fn view(&self) -> Value {
        let (s, v) = call(&self.env.app, "GET", &format!("/api/teams/{}/changes", self.id), None).await;
        assert_eq!(s, StatusCode::OK, "{v}");
        let all = v.as_array().expect("the team's changes");
        assert_eq!(all.len(), 1, "{all:?}");
        all[0].clone()
    }

    async fn all_done(&self) {
        let c = self.view().await;
        assert!(c["steps"].as_array().unwrap().iter().all(|s| s["status"] == "done") && !c["closed_at"].is_null(), "{c}");
    }

    /// The one open card in the chat: its id, words and choices.
    async fn card(&self) -> (String, String, Vec<String>) {
        let open = self.env.state.db.list_questions(Some("open"), Some(&self.chat), None).await.unwrap();
        assert_eq!(open.len(), 1, "one card: {open:?}");
        (open[0].id.clone(), open[0].question.clone(), open[0].choice_list())
    }

    async fn no_card_was_asked(&self) {
        let all = self.env.state.db.list_questions(None, Some(&self.chat), None).await.unwrap();
        assert!(all.is_empty(), "{all:?}");
    }

    async fn answer(&self, card: &str, body: Value) {
        post(&self.env, &format!("/api/questions/{card}/answer"), body).await;
    }

    async fn gate(&self, body: Value) -> (StatusCode, Value) {
        call(&self.env.app, "POST", &format!("/api/teams/{}/changes/{}/gate", self.id, self.change), Some(body)).await
    }

    /// The change as a kwnt from before this card left it: the old choices, and no counts kept.
    async fn as_an_older_kwnt_saved_it(&self, card: &str) {
        let sql = format!("UPDATE questions SET choices = '[\"Approve\",\"Ask for changes\"]' WHERE id = '{card}'");
        self.env.state.db.exec_raw_for_test(&sql).await.unwrap();
        let drive = r#"{"review_rounds":3,"findings":"Done: reviewed lin-x, 0 critical, 1 important, 9 minor"}"#;
        let sql = format!("UPDATE framework_changes SET drive = '{drive}' WHERE change_id = '{}'", self.change);
        self.env.state.db.exec_raw_for_test(&sql).await.unwrap();
    }
}

const STEPS: [&str; 3] = ["Build", "Code review", "Finish"];

#[tokio::test]
async fn never_gives_the_build_one_last_fix_and_then_finishes() {
    let t = on_the_last_review("rrunever", "superpowers", "never", "review", &[ONE_IMPORTANT, FIXED, FINISHED]).await;
    t.review("Branch is ready.").await;
    t.no_card_was_asked().await;
    assert_eq!(t.turns_on(&STEPS), [1, 1, 1], "one fix, no further review");
    let fix = t.prompts(LAST_FIX);
    assert!(fix.len() == 1 && fix[0].contains("step \"Build\". You are wearing"), "{fix:?}");
    let next = t.prompts(NOT_REVIEWED);
    assert!(next.len() == 1 && next[0].contains("step \"Finish\". You are wearing"), "{next:?}");
    t.all_done().await;
}

/// BMad's "(1 high)" is important, and its review is the last step: the last fix ends the change.
#[tokio::test]
async fn never_gives_bmads_build_its_last_fix_too() {
    let high = "One of them matters.\nDone: review of story-2, 4 findings (1 high)";
    let t = on_the_last_review("rrubmad", "bmad", "never", "review", &[high, FIXED]).await;
    t.review("Fixed what the review found.").await;
    t.no_card_was_asked().await;
    assert_eq!((t.turns_on(&["Build", "Code review"]), t.prompts(LAST_FIX).len()), (vec![1, 1], 1));
    t.all_done().await;
}

/// Spec Kit's review adds tasks; they are important, and its review is the last step.
#[tokio::test]
async fn never_gives_spec_kits_build_its_last_fix_too() {
    let tasks = "Two gaps left.\nDone: 2 tasks appended to specs/001-search/tasks.md";
    let t = on_the_last_review("rruspec", "spec-kit", "never", "converge", &[tasks, FIXED]).await;
    t.review("Fixed what the review found.").await;
    t.no_card_was_asked().await;
    assert_eq!((t.turns_on(&["Implement", "Converge"]), t.prompts(LAST_FIX).len()), (vec![1, 1], 1));
    t.all_done().await;
}

/// The last fix's turn ended without `Done:` (kwnt restarted, say): it is carried on as the same
/// last fix, and still no review follows.
#[tokio::test]
async fn a_last_fix_cut_short_is_carried_on_as_the_last_fix() {
    let t = on_the_last_review("rrucut", "superpowers", "never", "review", &[ONE_IMPORTANT, "Halfway through the fix.", FIXED, FINISHED]).await;
    t.review("Halfway through the fix.").await;
    let later = chrono::Utc::now() + chrono::Duration::minutes(11);
    assert_eq!(stage_engine::drive(&t.env.state, later).await.len(), 1, "the Build sat idle");
    t.until("Branch is ready.").await;
    t.no_card_was_asked().await;
    assert_eq!(t.turns_on(&STEPS), [2, 1, 1]);
    assert_eq!((t.prompts(LAST_FIX).len(), t.prompts(NOT_REVIEWED).len()), (2, 1));
    t.all_done().await;
}

/// The card says what is open, and "Fix it" is a Build turn with the findings, then a review.
async fn fix_it_fixes(tag: &'static str, stops: &str, review: &str, open: &str) {
    let t = on_the_last_review(tag, "superpowers", stops, "review", &[review, FIXED, CLEAN, FINISHED]).await;
    t.review(review.lines().next().unwrap()).await;
    let (card, words, choices) = t.card().await;
    assert!(words.contains(&format!("Code review still found {open} to fix in “add a search page”")), "{words}");
    assert!(!words.contains("starts building"), "{words}");
    assert_eq!(choices, ["Fix it", "Don’t fix it"]);
    assert_eq!(t.turns_on(&STEPS), [0, 1, 0], "it waits for the person");

    t.answer(&card, json!({"choice": 0})).await;
    t.until("Branch is ready.").await;
    assert_eq!(t.turns_on(&STEPS), [1, 2, 1]);
    let fix = t.prompts("The person asked you to fix them.");
    assert!(fix.len() == 1 && fix[0].contains("step \"Build\". You are wearing"), "{fix:?}");
    assert!(t.prompts(LEFT_OPEN).is_empty() && t.prompts(NOT_REVIEWED).is_empty(), "the review came back clean");
    t.all_done().await;
}

#[tokio::test]
async fn never_with_a_critical_finding_asks_and_fix_it_fixes() {
    fix_it_fixes("rrufixn", "never", ONE_CRITICAL, "1 critical and 2 important things").await;
}

#[tokio::test]
async fn before_build_asks_and_fix_it_fixes() {
    fix_it_fixes("rrufixb", "before_build", ONE_IMPORTANT, "1 important thing").await;
}

#[tokio::test]
async fn every_asks_and_fix_it_fixes() {
    fix_it_fixes("rrufixe", "every", ONE_IMPORTANT, "1 important thing").await;
}

/// "Don’t fix it", picked or typed, goes on, and the next step is told what stays open.
async fn skipping_the_fix_goes_on(tag: &'static str, stops: &str, review: &str, answer: Value) {
    let t = on_the_last_review(tag, "superpowers", stops, "review", &[review, FINISHED]).await;
    t.review(review.lines().next().unwrap()).await;
    let (card, _, choices) = t.card().await;
    assert_eq!(choices, ["Fix it", "Don’t fix it"]);
    t.answer(&card, answer).await;
    t.until("Branch is ready.").await;
    assert_eq!(t.turns_on(&STEPS), [0, 1, 1]);
    let told = t.prompts(LEFT_OPEN);
    assert!(told.len() == 1 && told[0].contains("step \"Finish\". You are wearing"), "{told:?}");
    t.all_done().await;
}

#[tokio::test]
async fn never_with_a_critical_finding_skips_the_fix() {
    skipping_the_fix_goes_on("rruleaven", "never", ONE_CRITICAL, json!({"choice": 1})).await;
}

#[tokio::test]
async fn before_build_skips_the_fix() {
    skipping_the_fix_goes_on("rruleaveb", "before_build", ONE_IMPORTANT, json!({"text": "don't fix it"})).await;
}

#[tokio::test]
async fn every_skips_the_fix() {
    skipping_the_fix_goes_on("rruleavee", "every", ONE_IMPORTANT, json!({"text": "no"})).await;
}

/// A plain yes says neither choice, so nothing is left open on it.
#[tokio::test]
async fn a_plain_yes_on_the_card_sends_the_build_back() {
    let t = on_the_last_review("rruyes", "superpowers", "before_build", "review", &[ONE_IMPORTANT, "Looking at it now."]).await;
    t.review("The retry isn't covered").await;
    let (card, ..) = t.card().await;
    t.answer(&card, json!({"text": "yes"})).await;
    t.until("Looking at it now.").await;
    assert_eq!(t.turns_on(&STEPS), [1, 1, 0]);
}

/// Words typed in the chat go to the Build with the findings.
#[tokio::test]
async fn words_typed_in_the_chat_send_the_build_back_with_them() {
    let t = on_the_last_review("rrutyped", "superpowers", "before_build", "review", &[ONE_IMPORTANT, "Looking at it now."]).await;
    t.review("The retry isn't covered").await;
    t.say("keep the old button colour while you do").await;
    t.until("Looking at it now.").await;
    assert_eq!(t.turns_on(&STEPS), [1, 1, 0]);
    let told = t.prompts("The person asked you to fix them, and said: “keep the old button colour while you do”");
    assert_eq!(told.len(), 1, "{told:?}");
}

/// The words are for the builder, who also wears Finish: they don't approve anything.
#[tokio::test]
async fn words_to_the_builder_by_name_send_the_build_back_too() {
    let t = on_the_last_review("rrunamed", "superpowers", "before_build", "review", &[ONE_IMPORTANT, "Looking at it now."]).await;
    t.review("The retry isn't covered").await;
    t.say("@Ann fix the retry first").await;
    t.until("Looking at it now.").await;
    assert_eq!(t.turns_on(&STEPS), [1, 1, 0]);
    assert!(t.prompts(LEFT_OPEN).is_empty());
}

/// A card asked by an older kwnt still offers "Approve" and "Ask for changes".
#[tokio::test]
async fn ask_for_changes_on_an_older_card_sends_the_build_back() {
    for (tag, answer) in [("rruoldbare", json!({"choice": 1})), ("rruoldnote", json!({"text": "cover the retry"}))] {
        let t = on_the_last_review(tag, "superpowers", "before_build", "review", &[ONE_IMPORTANT, "Looking at it now."]).await;
        t.review("The retry isn't covered").await;
        let (card, ..) = t.card().await;
        t.as_an_older_kwnt_saved_it(&card).await;
        t.answer(&card, answer.clone()).await;
        t.until("Looking at it now.").await;
        assert_eq!(t.turns_on(&STEPS), [1, 1, 0], "{answer}: the Build, not the review again");
        assert_eq!(t.prompts("and said: “cover the retry”").len(), usize::from(answer["text"].is_string()), "{answer}");
    }
}

#[tokio::test]
async fn approve_on_an_older_card_still_goes_on() {
    let t = on_the_last_review("rruoldyes", "superpowers", "never", "review", &[ONE_CRITICAL, FINISHED]).await;
    t.review("Anyone can read the notes.").await;
    let (card, ..) = t.card().await;
    t.as_an_older_kwnt_saved_it(&card).await;
    t.answer(&card, json!({"choice": 0})).await;
    t.until("Branch is ready.").await;
    assert_eq!(t.turns_on(&STEPS), [0, 1, 1]);
    t.all_done().await;
}

/// The Building tab's API: it says what is open and names both choices; "ask_changes" needs no note
/// here, since the review says what to fix.
#[tokio::test]
async fn the_changes_api_names_the_choices_and_takes_both() {
    let t = on_the_last_review("rruapifix", "superpowers", "never", "review", &[ONE_CRITICAL, "Looking at it now."]).await;
    t.review("Anyone can read the notes.").await;
    let gate = t.view().await["gate"].clone();
    assert_eq!(gate["choices"], json!(["Fix it", "Don’t fix it"]), "{gate}");
    assert_eq!(gate["tab_line"], "Code review found 3 things to fix", "{gate}");
    let (s, v) = t.gate(json!({"action": "ask_changes"})).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    t.until("Looking at it now.").await;
    assert_eq!(t.turns_on(&STEPS), [1, 1, 0]);

    let t = on_the_last_review("rruapigo", "superpowers", "never", "review", &[ONE_CRITICAL, FINISHED]).await;
    t.review("Anyone can read the notes.").await;
    let (s, v) = t.gate(json!({"action": "approve"})).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    t.until("Branch is ready.").await;
    assert_eq!((t.turns_on(&STEPS), t.prompts(LEFT_OPEN).len()), (vec![0, 1, 1], 1));
    t.all_done().await;
}

/// The review is BMad's last step: its card keeps the change open until the person answers.
#[tokio::test]
async fn a_last_step_that_waits_on_its_card_keeps_the_change_open() {
    let high = "One of them matters.\nDone: review of story-2, 4 findings (1 high)";
    let t = on_the_last_review("rrulast", "bmad", "before_build", "review", &[high, FIXED, "All good now.\nDone: review of story-2, 0 findings. 5 tests passed"]).await;
    t.review("One of them matters.").await;
    assert!(t.view().await["closed_at"].is_null(), "the card can still be answered");
    let (card, words, _) = t.card().await;
    assert!(words.contains("the change ends with it open"), "{words}");
    t.answer(&card, json!({"choice": 0})).await;
    t.until("All good now.").await;
    assert_eq!(t.turns_on(&["Build", "Code review"]), [1, 2]);
    t.all_done().await;

    let t = on_the_last_review("rrulastgo", "bmad", "before_build", "review", &[high, "Ending it here."]).await;
    t.review("One of them matters.").await;
    let (card, ..) = t.card().await;
    t.answer(&card, json!({"choice": 1})).await;
    t.until("Ending it here.").await;
    assert_eq!(t.turns_on(&["Build", "Code review"]), [0, 1]);
    t.all_done().await;
}

/// critical-counts-however-written: out of rounds in `never`, `said` leaves something critical open,
/// or may: the card asks, with `open` in its words, and "Fix it" fixes.
async fn never_asks_about(tag: &'static str, framework: &str, said: &str, open: &str) {
    let spec_kit = framework == "spec-kit";
    let (review, steps) = if spec_kit { ("converge", ["Implement", "Converge"]) } else { ("review", ["Build", "Code review"]) };
    let reply = format!("Looked at every change {tag}.\n{said}");
    let t = on_the_last_review(tag, framework, "never", review, &[&reply, "Looking at it now."]).await;
    t.review(&format!("Looked at every change {tag}.")).await;
    assert_eq!(t.turns_on(&steps), [0, 1], "{said}: it waits for the person");
    let (card, words, choices) = t.card().await;
    assert!(words.contains(&format!("{} still found {open} to fix in “add a search page”", steps[1])), "{said}: {words}");
    assert_eq!(choices, ["Fix it", "Don’t fix it"]);
    t.answer(&card, json!({"choice": 0})).await;
    t.until("Looking at it now.").await;
    assert_eq!(t.turns_on(&steps), [1, 1]);
}

/// The other half: nothing critical is open, so the Build gets its last fix and nobody is asked.
async fn never_fixes_without_asking(tag: &'static str, framework: &str, said: &str) {
    let spec_kit = framework == "spec-kit";
    let (review, steps) = if spec_kit { ("converge", ["Implement", "Converge"]) } else { ("review", ["Build", "Code review"]) };
    let t = on_the_last_review(tag, framework, "never", review, &[said, "Looking at it now."]).await;
    t.review("Looking at it now.").await;
    t.no_card_was_asked().await;
    assert_eq!((t.turns_on(&steps), t.prompts(LAST_FIX).len()), (vec![1, 1], 1), "{said}");
}

/// Spec Kit's closing line says how many of its tasks are critical, and they count once.
#[tokio::test]
async fn never_asks_about_spec_kits_critical_tasks() {
    never_asks_about("rruskcrit", "spec-kit", "Done: 5 tasks appended to specs/001-search/tasks.md (2 critical)", "5 things").await;
}

#[tokio::test]
async fn never_asks_when_spec_kit_names_critical_without_a_number() {
    never_asks_about("rruskdoubt", "spec-kit", "Done: 5 tasks appended to specs/001-search/tasks.md, critical ones first", "things").await;
}

#[tokio::test]
async fn never_takes_no_critical_from_a_spec_kit_folders_name() {
    never_fixes_without_asking("rruskname", "spec-kit", "Done: 3 tasks appended to specs/003-critical-alerts/tasks.md (0 critical)").await;
}

/// Spec Kit is told to write that number.
#[test]
fn spec_kit_is_told_to_count_its_critical_tasks() {
    let text = include_str!("../../packs/methods/spec-kit/stages/converge.md");
    assert!(text.contains("`Done: converged` or `Done: <n> tasks appended to specs/<folder>/tasks.md (<n> critical)`"), "{text}");
}

#[tokio::test]
async fn never_asks_about_a_critical_counted_after_its_word() {
    never_asks_about("rruafter", "superpowers", "Done: reviewed b, critical: 1, important: 2", "1 critical and 2 important things").await;
}

#[tokio::test]
async fn never_asks_about_a_critical_with_words_around_its_number() {
    never_asks_about("rrunew", "superpowers", "Done: reviewed b, 1 new critical, 2 important", "1 critical and 2 important things").await;
    never_asks_about("rruone", "superpowers", "Done: reviewed b, one critical, 2 important", "1 critical and 2 important things").await;
}

#[tokio::test]
async fn never_asks_when_only_the_verdict_names_a_critical() {
    never_asks_about("rruverdict", "superpowers", "1 critical: anyone can read the notes. Ready after the fixes.\nDone: reviewed b", "things").await;
}

/// The review that passed with two important findings open.
#[tokio::test]
async fn never_fixes_what_is_counted_after_critical_zero() {
    never_fixes_without_asking("rruzero", "superpowers", "Done: reviewed b, critical: 0, important: 2, minor: 3").await;
}

/// A clean review of a branch whose name reads like a count goes on to Finish.
#[tokio::test]
async fn never_takes_no_finding_from_a_branchs_name() {
    let clean = "All good now.\nDone: reviewed 12-high-contrast, 0 critical, 0 important, 1 minor";
    let t = on_the_last_review("rrubranch", "superpowers", "never", "review", &[clean, FINISHED]).await;
    t.review("Branch is ready.").await;
    t.no_card_was_asked().await;
    assert_eq!(t.turns_on(&STEPS), [0, 1, 1]);
    t.all_done().await;
}

/// Two answers at once on the card: one counts, and one turn follows it.
#[tokio::test]
async fn of_two_answers_at_once_one_counts() {
    let t = on_the_last_review("rrutwo", "superpowers", "never", "review", &[ONE_CRITICAL, "Looking at it now."]).await;
    t.review("Anyone can read the notes.").await;
    let (card, ..) = t.card().await;
    let path = format!("/api/questions/{card}/answer");
    let (a, b) = tokio::join!(
        call(&t.env.app, "POST", &path, Some(json!({"choice": 0}))),
        call(&t.env.app, "POST", &path, Some(json!({"choice": 1}))),
    );
    let won = [&a, &b].iter().filter(|r| r.0.is_success()).count();
    assert_eq!(won, 1, "{a:?} {b:?}");
    t.until("Looking at it now.").await;
    let turns = t.turns_on(&STEPS);
    let want = if a.0.is_success() { [1, 1, 0] } else { [0, 1, 1] };
    assert_eq!(turns, want, "the one that counted does what it says");
}

/// The answer to the card arrives while another turn of the chat runs, and the change's title reads
/// like an approval: it lets the review go, and isn't also the yes that finishes the step after it.
#[tokio::test]
async fn an_answer_to_the_card_finishes_no_other_step() {
    let t = on_the_last_review("rruonce", "superpowers", "never", "review", &[ONE_CRITICAL, "The notes are tidy.", FINISHED]).await;
    let sql = format!("UPDATE framework_changes SET title = 'approve button for orders' WHERE change_id = '{}'", t.change);
    t.env.state.db.exec_raw_for_test(&sql).await.unwrap();
    t.review("Anyone can read the notes.").await;
    let (card, ..) = t.card().await;
    t.say("@Cid tidy the notes SLEEPONCE:rruonce:4000 REPLYSEQ:rruonce").await;
    wait_for("Cid's turn", || async { !t.prompts("SLEEPONCE:rruonce").is_empty() }).await;
    assert!(t.env.state.db.close_question(&card, "answered", Some("ok, don’t fix it")).await.unwrap());
    t.until("Branch is ready.").await;
    assert_eq!(t.turns_on(&STEPS), [0, 1, 1], "Finish gets its own turn");
    t.all_done().await;
}

/// review-card-takes-a-question: what the person writes picks neither choice. The card stays open
/// with both, no step moves, and one turn answers them; the person's words stay in the chat.
impl Team {
    async fn still_waits(&self, card: &str, wrote: &str, reply: &str) {
        self.until(reply).await;
        let (id, _, choices) = self.card().await;
        assert_eq!((id.as_str(), choices), (card, vec!["Fix it".to_string(), "Don’t fix it".to_string()]), "{wrote}");
        assert_eq!(self.turns_on(&STEPS), [0, 1, 0], "{wrote}: no step moved");
        let said = messages(&self.env, &self.chat).await;
        assert_eq!(said.iter().filter(|m| m.sender_role == "kwant" && m.text.contains(reply)).count(), 1, "{wrote}: one reply");
        let theirs: Vec<_> = said.iter().filter(|m| m.sender_role == "user" && m.text == wrote).collect();
        assert_eq!(theirs.len(), 1, "{wrote}");
        assert!(!theirs[0].meta.as_deref().unwrap_or_default().contains("question_answer"), "the app would fold it into the card");
        assert_eq!(self.view().await["gate"]["choices"], json!(["Fix it", "Don’t fix it"]), "{wrote}");
    }

    /// A real note, typed without a name, starts the Build once.
    async fn a_note_starts_the_build(&self) {
        self.say("cover the retry").await;
        self.until("Looking at it now.").await;
        assert_eq!(self.turns_on(&STEPS), [1, 1, 0]);
        assert_eq!(self.prompts("The person asked you to fix them, and said: “cover the retry”").len(), 1);
        assert!(self.env.state.db.list_questions(Some("open"), Some(&self.chat), None).await.unwrap().is_empty());
    }
}

#[tokio::test]
async fn a_question_typed_in_the_chat_keeps_the_card() {
    let t = on_the_last_review("rruqchat", "superpowers", "before_build", "review", &[ONE_IMPORTANT, "It is the one in b.rs.", "Looking at it now."]).await;
    t.review("The retry isn't covered").await;
    let (card, ..) = t.card().await;
    t.say("which ones?").await;
    t.still_waits(&card, "which ones?", "It is the one in b.rs.").await;
    t.a_note_starts_the_build().await;
}

/// Typed in the team's own chat, where the app names the team: the bot that asked answers.
#[tokio::test]
async fn a_question_typed_in_the_teams_chat_keeps_the_card() {
    let t = on_the_last_review("rruqteam", "superpowers", "before_build", "review", &[ONE_IMPORTANT, "It is the one in b.rs.", "Looking at it now."]).await;
    t.review("The retry isn't covered").await;
    let (card, ..) = t.card().await;
    post(&t.env, "/api/chat/send", json!({"channel_id": t.chat, "team_id": t.id, "sender_id": "user", "prompt": "which ones?"})).await;
    t.still_waits(&card, "which ones?", "It is the one in b.rs.").await;
    t.a_note_starts_the_build().await;
}

/// A bot's post in the chat decides nothing about the open findings, also when it reads like a choice.
/// Nor does the person's "yes" after it, which goes to the builder that asked something else. What they
/// write on the card does.
#[tokio::test]
async fn a_bots_post_answers_no_open_findings() {
    let t = on_the_last_review("rrubot", "superpowers", "before_build", "review", &[ONE_IMPORTANT, "Noted, it waits for them.", "The card is still open.", "Looking at it now."]).await;
    t.review("The retry isn't covered").await;
    let (card, ..) = t.card().await;
    let scope = kwnt::server::continuity::SelfScope { kwant_id: t.env.b.clone(), kwant_name: "Cid".into(), ..Default::default() };
    t.env.state.self_tools.lock().await.insert("rrubot-token".into(), scope);
    let body = json!({"channel_id": t.chat, "sender_id": "user", "prompt": "Skip it"});
    let (s, v) = call_with(&t.env.app, "POST", "/api/chat/send", Some(body), &[("authorization", "Bearer rrubot-token")]).await;
    assert_eq!((s, &v["status"]), (StatusCode::OK, &json!("dispatched")), "{v}");
    t.still_waits(&card, "Skip it", "Noted, it waits for them.").await;
    let asks = kwnt::db::models::NewMessage {
        channel_id: Some(t.chat.clone()),
        direct_kwant_id: None,
        sender_role: "kwant".into(),
        sender_id: "Ann".into(),
        text: "Can I delete the old branch?".into(),
        reasoning_content: None,
        tool_calls: None,
        tokens_used: 0,
    };
    t.env.state.db.insert_message(&asks).await.unwrap();
    t.say("yes").await;
    t.still_waits(&card, "yes", "The card is still open.").await;
    t.answer(&card, json!({"text": "cover the retry"})).await;
    t.until("Looking at it now.").await;
    assert_eq!(t.turns_on(&STEPS), [1, 1, 0]);
}

#[tokio::test]
async fn a_question_on_the_card_keeps_it() {
    let t = on_the_last_review("rruqcard", "superpowers", "never", "review", &[ONE_CRITICAL, "It is the one in b.rs.", "Looking at it now."]).await;
    t.review("Anyone can read the notes.").await;
    let (card, ..) = t.card().await;
    let v = post(&t.env, &format!("/api/questions/{card}/answer"), json!({"text": "which ones?"})).await;
    assert_eq!((&v["question"]["status"], &v["question"]["answer"]), (&json!("open"), &Value::Null), "{v}");
    t.still_waits(&card, "which ones?", "It is the one in b.rs.").await;
    t.a_note_starts_the_build().await;
}

#[tokio::test]
async fn wait_to_the_builder_keeps_the_card() {
    let t = on_the_last_review("rruqwait", "superpowers", "before_build", "review", &[ONE_IMPORTANT, "Nothing starts until you say.", "Looking at it now."]).await;
    t.review("The retry isn't covered").await;
    let (card, ..) = t.card().await;
    t.say("@Ann wait").await;
    t.still_waits(&card, "@Ann wait", "Nothing starts until you say.").await;
    t.a_note_starts_the_build().await;
}

/// a-routine-approves-nothing: a routine of the builder is no answer to the open findings, also when its
/// text reads like one. The person's message to the same bot is.
#[tokio::test]
async fn a_routine_of_the_builder_answers_no_open_findings() {
    let plan = [ONE_IMPORTANT, "The routine ran.", "The routine ran.", "The routine ran.", "Looking at it now."];
    let t = on_the_last_review("rruroutine", "superpowers", "before_build", "review", &plan).await;
    t.review("The retry isn't covered").await;
    let (card, ..) = t.card().await;
    let ann = t.env.state.db.get_question(&card).await.unwrap().unwrap().kwant_id;
    for text in ["Approve the invoices of this week.", "Go ahead with the weekly report.", "Skip it"] {
        // A message's time has whole seconds only, and the routine's text has to be later than the card
        tokio::time::sleep(std::time::Duration::from_millis(1100)).await;
        let body = json!({"kwant_id": ann, "channel_id": t.chat, "name": "Weekly", "instructions": text, "schedule": {"type": "daily", "time": "09:00", "tz": "UTC"}});
        let id = post(&t.env, "/api/routines", body).await["id"].as_str().unwrap().to_string();
        post(&t.env, &format!("/api/routines/{id}/run"), json!({})).await;
        wait_for("the routine's run to end", || async { t.env.state.db.list_routine_runs(&id, 10).await.unwrap().iter().any(|r| r.status != "running") }).await;
        t.over().await;
        assert_eq!((t.card().await.0, t.turns_on(&STEPS)), (card.clone(), vec![0, 1, 0]), "{text}: no step moved");
        let said = messages(&t.env, &t.chat).await;
        let its = said.iter().find(|m| m.sender_role == "user" && m.text == text).expect("the routine's text");
        assert!(!its.meta.as_deref().unwrap_or_default().contains("kept_card"), "{text}: noted as an answer to the card");
    }
    tokio::time::sleep(std::time::Duration::from_millis(1100)).await;
    t.say("@Ann cover the retry").await;
    t.until("Looking at it now.").await;
    assert_eq!(t.turns_on(&STEPS), [1, 1, 0]);
    assert_eq!(t.prompts("The person asked you to fix them, and said: “cover the retry”").len(), 1);
}

/// The Building tab's API: a question can come as the note of "ask_changes".
#[tokio::test]
async fn a_question_as_the_changes_apis_note_keeps_the_card() {
    let t = on_the_last_review("rruqgate", "superpowers", "before_build", "review", &[ONE_IMPORTANT, "It is the one in b.rs.", "Looking at it now."]).await;
    t.review("The retry isn't covered").await;
    let (card, ..) = t.card().await;
    let (s, v) = t.gate(json!({"action": "ask_changes", "note": "which ones?"})).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    t.still_waits(&card, "which ones?", "It is the one in b.rs.").await;
    t.a_note_starts_the_build().await;
}

/// The answer list closes cards through this path.
#[tokio::test]
async fn a_question_through_the_answer_list_keeps_the_card() {
    let t = on_the_last_review("rruqlist", "superpowers", "before_build", "review", &[ONE_IMPORTANT]).await;
    t.review("The retry isn't covered").await;
    let (card, ..) = t.card().await;
    assert!(!kwnt::server::questions::answer_by_message(&t.env.state, &card, "wait").await);
    assert_eq!(t.card().await.0, card);
}

/// A kwnt before this one closed the card on a question: the next turn asks again.
#[tokio::test]
async fn a_card_closed_on_a_question_is_asked_again() {
    let t = on_the_last_review("rruqagain", "superpowers", "before_build", "review", &[ONE_IMPORTANT, "The notes are tidy."]).await;
    t.review("The retry isn't covered").await;
    let (card, ..) = t.card().await;
    assert!(t.env.state.db.close_question(&card, "answered", Some("which ones?")).await.unwrap());
    t.say("@Cid tidy the notes").await;
    t.until("The notes are tidy.").await;
    let (again, _, choices) = t.card().await;
    assert_ne!(again, card);
    assert_eq!(choices, ["Fix it", "Don’t fix it"]);
    assert_eq!(t.turns_on(&STEPS), [0, 1, 0]);
}
