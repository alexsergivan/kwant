//! teammate-at-work-isnt-asked-twice: a member of a team @mentions a teammate, who then works in the
//! team's chat itself. That is no hand-off, so the lead, asked about it a few minutes later, handed the
//! same teammate the same job again and it ran twice at once in one folder. Now the lead's turn says who
//! is at work in the chat, and a hand-off to that teammate starts once its run has ended, with its reply.

use crate::common::*;
use axum::http::StatusCode;
use kwnt::broker::PermissionBroker;
use kwnt::db::threads::Delegation;
use kwnt::router::LayaRouter;
use kwnt::server::{delegation, AppState};
use kwnt::tools::ToolRunner;
use serde_json::{json, Value};
use std::time::Duration;

/// How the lead's note about teammates at work begins.
const NOTE: &str = "[At work in this chat now]";
/// What a task that waited reads before the reply it waited for.
const WAITED: &str = "which this task waited for";
/// How a turn a teammate's mention started in the chat itself begins.
const IN_THE_CHAT: &str = "handed this conversation to you by mentioning you";
/// How a hand-off's own turn begins.
const HANDED_OFF: &str = "delegated this task to you";

/// Ann leads the team; Ben, Cleo and Dot are in it.
struct Team {
    env: Env,
    chat: String,
    bots: Vec<String>,
    /// Marks this test's turns.
    tag: &'static str,
}

impl Team {
    async fn new(tag: &'static str) -> Self {
        let env = setup().await;
        // Only the hand-offs themselves: no cards, so no review turns
        env.state.db.set_setting("mission_board", "false").await.unwrap();
        let mut bots = Vec::new();
        for name in ["Ann", "Ben", "Cleo", "Dot"] {
            let body = json!({"name": name, "title": "Maker", "persona_prompt": "", "avatar_sprite": "s", "driver_type": "cli", "preferred_model": "claude"});
            bots.push(post(&env, "/api/kwants", body).await["id"].as_str().unwrap().to_string());
        }
        post(&env, "/api/teams", json!({"name": "kiosk", "lead_kwant_id": bots[0], "member_kwants": bots})).await;
        let (_, channels) = call(&env.app, "GET", "/api/channels", None).await;
        let chat = channels.as_array().unwrap().iter().find(|c| c["name"] == "team-kiosk").expect("the team's chat")["id"].as_str().unwrap().to_string();
        Self { env, chat, bots, tag }
    }

    /// The person writes in the team's chat.
    async fn say(&self, text: &str) {
        post(&self.env, "/api/chat/send", json!({"channel_id": self.chat, "sender_id": "user", "prompt": text})).await;
    }

    /// Cleo mentions `who`, whose run in the chat then goes on until [`end_held`].
    async fn cleo_asks(&self, who: &str) {
        let ask = format!("@{who} please write the kiosk plan {tag}.\nHOLDTURN:{tag} REPLYTAG:{tag}first", tag = self.tag);
        self.say(&format!("@Cleo pass it on. {}", reply_once_marker(&ask))).await;
        wait_for("the mentioned teammate to work in the chat", || async { self.runs(IN_THE_CHAT).len() == 1 }).await;
    }

    /// Ann, asked how it goes, mentions Ben with the same job.
    async fn ann_asks_ben(&self) -> Delegation {
        let ask = format!("Nothing there yet, so again: @Ben write the kiosk plan {tag}. REPLYTAG:{tag}second", tag = self.tag);
        self.say(&format!("@Ann how far is it? {}", reply_once_marker(&ask))).await;
        self.handed_off().await
    }

    async fn handed_off(&self) -> Delegation {
        let list = || async { self.env.state.db.list_delegations(Some(&self.bots[0]), None, 10).await.unwrap() };
        wait_for("Ann's hand-off", || async { !list().await.is_empty() }).await;
        let mut all = list().await;
        assert_eq!(all.len(), 1, "one hand-off: {all:?}");
        all.remove(0)
    }

    /// The prompts of this test's turns that hold `what`.
    fn runs(&self, what: &str) -> Vec<String> {
        invocations_with(what).into_iter().filter(|p| p.contains(&format!("kiosk plan {}", self.tag))).collect()
    }

    async fn status(&self, d: &Delegation) -> String {
        self.env.state.db.get_delegation(&d.id).await.unwrap().unwrap().status
    }

    /// `d` hasn't started, and doesn't while the run before it goes on.
    async fn waits(&self, d: &Delegation) {
        tokio::time::sleep(Duration::from_millis(1500)).await;
        assert_eq!(self.status(d).await, "queued", "it waits for the run that goes on in the chat");
        assert!(self.runs(HANDED_OFF).is_empty(), "so it runs nothing yet");
    }

    /// `d` ran to its end, once. Returns its prompt.
    async fn ran_once(&self, d: &Delegation) -> String {
        wait_for("the hand-off to complete", || async { self.status(d).await == "completed" }).await;
        wait_for("every turn to end", || async { self.env.state.turns.active_turns().is_empty() }).await;
        let mut runs = self.runs(HANDED_OFF);
        assert_eq!(runs.len(), 1, "it ran once: {runs:?}");
        runs.remove(0)
    }

    /// The turn of `bot` that runs in the team's chat.
    fn turn_in_chat(&self, bot: usize) -> String {
        let turns = self.env.state.turns.active_turns();
        turns.into_iter().find(|t| t.kwant_id == self.bots[bot] && t.context_id == self.chat).expect("its turn in the chat").turn_id
    }
}

async fn post(env: &Env, uri: &str, body: Value) -> Value {
    let (s, v) = call(&env.app, "POST", uri, Some(body)).await;
    assert!(s.is_success(), "{uri}: {s} {v}");
    v
}

#[tokio::test]
async fn a_leads_mention_waits_for_the_run_a_member_started() {
    let t = Team::new("tawmention").await;
    t.cleo_asks("Ben").await;
    let d = t.ann_asks_ben().await;
    t.waits(&d).await;

    end_held(t.tag, false);
    let run = t.ran_once(&d).await;
    assert!(run.contains(WAITED) && run.contains("answer tawmentionfirst"), "it starts with the first run's reply: {run}");
    let kept = t.env.state.db.get_delegation(&d.id).await.unwrap().unwrap().task;
    assert!(kept.contains("answer tawmentionfirst"), "a retry would have it too: {kept}");
    assert_eq!(t.runs(IN_THE_CHAT).len(), 1, "and the first run was the only one in the chat");
}

/// The person asks Ben how far he is while he works: his short answer comes after the result, and both
/// go to the hand-off.
#[tokio::test]
async fn a_short_answer_after_the_result_does_not_replace_it() {
    let t = Team::new("tawtwo").await;
    t.cleo_asks("Ben").await;
    t.say("@Ben how far is it? REPLYTAG:tawtwoasked").await;
    let in_chat = || t.env.state.turns.active_turns().iter().filter(|x| x.kwant_id == t.bots[1] && x.context_id == t.chat).count();
    wait_for("the question to wait behind his run", || async { in_chat() == 2 }).await;
    let d = t.ann_asks_ben().await;
    t.waits(&d).await;

    end_held(t.tag, false);
    let run = t.ran_once(&d).await;
    let (_, before) = run.split_once(WAITED).expect("it starts with what was replied");
    let (result, short) = (before.find("answer tawtwofirst"), before.find("answer tawtwoasked"));
    assert!(result.is_some() && short.is_some() && result < short, "both, the result first: {run}");
}

#[tokio::test]
async fn the_delegate_tool_waits_too_and_says_so() {
    let t = Team::new("tawtool").await;
    t.cleo_asks("Ben").await;
    let args = json!({"to": "Ben", "task": "Write the kiosk plan tawtool. REPLYTAG:tawtoolsecond", "title": "Kiosk plan"});
    t.say(&format!("@Ann how far is it? {} REPLYTAG:tawtoolann", call_tool_marker("delegate", args))).await;
    let d = t.handed_off().await;
    let told = wait_reply(&t.env, &t.chat, "TOOL[").await.text;
    assert!(told.contains("Ben is still at work in this chat") && told.contains("Don't send it again"), "{told}");
    t.waits(&d).await;

    end_held(t.tag, false);
    let run = t.ran_once(&d).await;
    assert!(run.contains(WAITED) && run.contains("answer tawtoolfirst"), "it starts with the first run's reply: {run}");
}

#[tokio::test]
async fn the_leads_turn_says_who_is_at_work_and_nothing_when_nobody_is() {
    let t = Team::new("tawnote").await;
    t.say("@Ann is the kiosk plan tawnote on its way? REPLYTAG:tawnotebefore").await;
    wait_reply(&t.env, &t.chat, "answer tawnotebefore").await;
    assert!(t.runs(NOTE).is_empty(), "nobody is at work");

    t.cleo_asks("Ben").await;
    t.say("@Ann and now? REPLYTAG:tawnoteduring").await;
    wait_reply(&t.env, &t.chat, "answer tawnoteduring").await;
    let told = t.runs(NOTE);
    assert_eq!(told.len(), 1, "only the lead's turn has it: {told:?}");
    let (_, note) = told[0].split_once(NOTE).unwrap();
    assert!(note.contains("- Ben, since ") && note.contains(", asked by Cleo: “@Ben please write the kiosk plan tawnote.”"), "{note}");
    assert!(note.contains("Don't hand them the same job again and don't start on it yourself"), "{note}");

    end_held(t.tag, false);
    wait_reply(&t.env, &t.chat, "answer tawnotefirst").await;
    wait_for("every turn to end", || async { t.env.state.turns.active_turns().is_empty() }).await;
    t.say("@Ann done? REPLYTAG:tawnoteafter").await;
    wait_reply(&t.env, &t.chat, "answer tawnoteafter").await;
    assert_eq!(t.runs(NOTE).len(), 1, "it is over, so nothing is said of it");
}

/// Another hand-off of the lead ends while a teammate works on what the person wrote: the turn that
/// tells the lead of its result reads the chat too, so it says who is on that and to leave it to them.
#[tokio::test]
async fn the_leads_turn_after_a_hand_off_says_who_is_at_work_too() {
    let t = Team::new("tawresult").await;
    let ask = "@Dot please count the shelf for kiosk plan tawresult. HOLDTURN:tawresultshelf REPLYTAG:tawresultcounted";
    t.say(&format!("@Ann pass the shelf on. {}", reply_once_marker(ask))).await;
    let d = t.handed_off().await;
    wait_for("Dot's hand-off to run", || async { t.runs(HANDED_OFF).len() == 1 }).await;
    t.say("@Ben the door of kiosk plan tawresult makes no sound.\nHOLDTURN:tawresult REPLYTAG:tawresultfixed").await;
    let ben_works = || t.env.state.turns.active_turns().iter().any(|x| x.kwant_id == t.bots[1] && x.state == "running");
    wait_for("Ben to work on it", || async { ben_works() }).await;

    end_held("tawresultshelf", false);
    wait_for("the hand-off to complete", || async { t.status(&d).await == "completed" }).await;
    wait_for("the lead's turn with its result", || async { t.runs("Check each result against what the user asked").len() == 1 }).await;
    assert!(ben_works(), "he is still on it");
    let told = t.runs("Check each result against what the user asked").remove(0);
    let (_, note) = told.split_once(NOTE).expect("the note is in it");
    assert!(note.contains("- Ben, since ") && note.contains(", asked by the person: “@Ben the door of kiosk plan tawresult makes no sound.”"), "{note}");
    assert!(note.contains("don't start on it yourself") && note.contains("You can still answer questions about it."), "{note}");
    end_held(t.tag, false);
}

#[tokio::test]
async fn a_run_that_fails_lets_the_hand_off_start_once() {
    let t = Team::new("tawfails").await;
    t.cleo_asks("Ben").await;
    let d = t.ann_asks_ben().await;
    t.waits(&d).await;

    end_held(t.tag, true);
    let run = t.ran_once(&d).await;
    assert!(!run.contains(WAITED), "there is no reply to start with: {run}");
}

#[tokio::test]
async fn a_run_the_person_stops_lets_the_hand_off_start_once() {
    let t = Team::new("tawstopped").await;
    t.cleo_asks("Ben").await;
    let d = t.ann_asks_ben().await;
    t.waits(&d).await;

    let (s, v) = call(&t.env.app, "POST", "/api/chat/cancel", Some(json!({"turn_id": t.turn_in_chat(1)}))).await;
    assert!(s == StatusCode::OK && v["cancelled"].as_u64() >= Some(1), "{s} {v}");
    let run = t.ran_once(&d).await;
    assert!(!run.contains(WAITED), "there is no reply to start with: {run}");
}

/// The run ended with the kwant it ran in: the next one waits for nothing.
#[tokio::test]
async fn a_restart_lets_the_hand_off_start_once() {
    let t = Team::new("tawrestart").await;
    t.cleo_asks("Ben").await;
    let d = t.ann_asks_ben().await;
    t.waits(&d).await;

    // The kwant that starts next has the same database and nothing else of the first one, whose held
    // turn is never let go here
    let (config, db) = (t.env.state.config.clone(), t.env.state.db.clone());
    let next = AppState::new(
        config.clone(),
        db,
        ToolRunner::new(config.data_dir.join("workspace")),
        PermissionBroker::new(),
        LayaRouter::new(config.laya_url.clone()),
    );
    delegation::interrupt_open(&next).await;
    wait_for("the hand-off to complete", || async { t.status(&d).await == "completed" }).await;
    let runs = t.runs(HANDED_OFF);
    assert!(runs.len() == 1 && !runs[0].contains(WAITED), "it ran once, with no reply to start with: {runs:?}");
}

#[tokio::test]
async fn a_waiting_hand_off_can_be_stopped() {
    let t = Team::new("tawcancel").await;
    t.cleo_asks("Ben").await;
    let d = t.ann_asks_ben().await;
    t.waits(&d).await;

    post(&t.env, &format!("/api/delegations/{}/cancel", d.id), json!({})).await;
    wait_for("the hand-off to be stopped", || async { t.status(&d).await == "cancelled" }).await;
    end_held(t.tag, false);
    wait_reply(&t.env, &t.chat, "answer tawcancelfirst").await;
    wait_for("every turn to end", || async { t.env.state.turns.active_turns().is_empty() }).await;
    assert!(t.runs(HANDED_OFF).is_empty(), "it never starts");
}

/// Another teammate's run, and Ben's own in his direct chat and in a thread, hold nothing up.
#[tokio::test]
async fn work_of_others_or_elsewhere_holds_nothing_up() {
    let t = Team::new("tawelsewhere").await;
    t.cleo_asks("Dot").await;
    let ben = t.bots[1].clone();
    send_direct(&t.env, &ben, "Sort the shelf. HOLDTURN:tawelsewhere", json!({})).await;
    let thread = post(&t.env, &format!("/api/kwants/{ben}/threads"), json!({"title": "Shelf"})).await["id"].as_str().unwrap().to_string();
    post(&t.env, "/api/chat/send", json!({"thread_id": thread, "sender_id": "user", "prompt": "Count the shelf. HOLDTURN:tawelsewhere"})).await;
    let at_work = || t.env.state.turns.active_turns().iter().filter(|x| x.state == "running" && (x.kwant_id == ben || x.kwant_id == t.bots[3])).count();
    wait_for("Dot's run and both of Ben's", || async { at_work() == 3 }).await;

    let d = t.ann_asks_ben().await;
    wait_for("the hand-off to complete beside them", || async { t.status(&d).await == "completed" }).await;
    assert_eq!(at_work(), 3, "they all still go on");
    let runs = t.runs(HANDED_OFF);
    assert!(runs.len() == 1 && !runs[0].contains(WAITED), "{runs:?}");
    end_held(t.tag, false);
}
