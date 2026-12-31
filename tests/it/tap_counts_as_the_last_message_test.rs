//! a-tap-counts-as-the-last-message: the person taps an answer on one bot's card and writes one more
//! line seconds later. Only written messages counted as "their last one" (two-quick-messages-one-bot),
//! so that line was routed by its words, and a second bot did the same job. Now it goes to the bot that
//! asked, while that bot still goes on with the answer. An answer typed in the chat counts the same way
//! (a-typed-answer-counts-too).

use crate::common::*;
use axum::http::StatusCode;
use kwnt::server::questions;
use serde_json::{json, Value};
use std::time::Duration;

/// Whose name kwant's app sends with what the person writes.
const APP: &str = "PlayerHero";
/// Words only the frontend bot's work has; they name no bot.
const NEXT: &str = "The save button on this page is too small, make the button bigger";
/// Why, after an answer typed in the chat: that is a message too.
const TYPED_REASON: &str = "You sent this right after your last message, so the same bot answers both";
const REASON: &str = "You sent this right after answering this bot's question, so it gets this too";

/// A team chat in which Ben has asked the person something on a card.
struct Asked {
    env: Env,
    team: String,
    chat: String,
    /// Marks this test's turns.
    tag: &'static str,
    card: String,
}

impl Asked {
    /// Ben still waits for the answer, and goes on after it until [`end_held`].
    async fn waiting(tag: &'static str) -> Self {
        Self::new(tag, Duration::from_secs(60)).await
    }

    /// Nobody answered in time, so Ben's run is over and the answer starts a new one.
    async fn over(tag: &'static str) -> Self {
        let a = Self::new(tag, Duration::from_millis(300)).await;
        // Held after the tool call: this run ends without the person
        end_held(tag, false);
        wait_reply(&a.env, &a.chat, &format!("answer {tag}asked")).await;
        wait_turns_over(&a.env).await;
        wait_for("the chat to be free", || async { !a.env.state.turns.has_job(&a.chat) }).await;
        a
    }

    async fn new(tag: &'static str, wait: Duration) -> Self {
        let env = setup().await;
        env.state.db.set_setting("mission_board", "false").await.unwrap();
        env.state.questions.set_wait(wait);
        let mut bots = Vec::new();
        for (name, title) in [("Ann", "Tech Lead"), ("Ben", "Backend Engineer"), ("Fay", "Frontend Engineer")] {
            let body = json!({"name": name, "title": title, "persona_prompt": "", "avatar_sprite": "s", "driver_type": "cli", "preferred_model": "claude"});
            bots.push(post(&env, "/api/kwants", body).await["id"].as_str().unwrap().to_string());
        }
        let team = post(&env, "/api/teams", json!({"name": "kiosk", "lead_kwant_id": bots[0], "member_kwants": bots})).await;
        let team = team["id"].as_str().or(team["team"]["id"].as_str()).expect("the team's id").to_string();
        env.state.db.set_team_instructions(&team, "Keep replies short.").await.unwrap();
        let (_, channels) = call(&env.app, "GET", "/api/channels", None).await;
        let chat = channels.as_array().unwrap().iter().find(|c| c["name"] == "team-kiosk").expect("the team's chat")["id"].as_str().unwrap().to_string();
        let mut a = Self { env, team, chat, tag, card: String::new() };

        let args = json!({"question": "May I upload the files?", "choices": ["Yes, upload the files", "No"], "why_you": "irreversible", "checked": "Read the notes."});
        // Written under another name, so the person's own last message is the tap
        a.send("earlier", &format!("@Ben get it ready.\n{} HOLDAFTER:{tag} REPLYTAG:{tag}asked", call_tool_marker("ask_user", args))).await;
        let open = || async { a.env.state.db.list_questions(Some("open"), Some(&a.chat), None).await.unwrap() };
        wait_for("Ben's card", || async { !open().await.is_empty() }).await;
        let card = open().await.remove(0);
        assert_eq!((card.kwant_id.as_str(), card.channel_id.as_deref()), (bots[1].as_str(), Some(a.chat.as_str())));
        a.card = card.id;
        a
    }

    /// `sender` writes `text` in the team's chat; returns who gets it.
    async fn send(&self, sender: &str, text: &str) -> String {
        let body = json!({"channel_id": self.chat, "team_id": self.team, "sender_id": sender, "prompt": text});
        let v = post(&self.env, "/api/chat/send", body).await;
        v["kwant"].as_str().unwrap_or_else(|| panic!("no bot got it: {v}")).to_string()
    }

    /// The person answers on Ben's card; `resumed` says which of his runs has the answer.
    async fn tap(&self, answer: Value, resumed: &str) {
        let v = post(&self.env, &format!("/api/questions/{}/answer", self.card), answer).await;
        assert_eq!(v["resumed"], resumed, "{v}");
    }

    /// The person types the answer in the team's chat, as the app sends it, while Ben's run waits for it.
    async fn type_answer(&self) {
        let body = json!({"channel_id": self.chat, "team_id": self.team, "sender_id": APP, "prompt": "yes, upload them"});
        let v = post(&self.env, "/api/chat/send", body).await;
        assert_eq!((&v["status"], &v["question_id"]), (&json!("answered"), &json!(self.card)), "{v}");
    }

    /// The person's own words on the card: Ben's new run goes on with them until [`end_held`].
    fn own_words(&self) -> Value {
        json!({"text": format!("Yes, all of them. HOLDTURN:{0}late REPLYTAG:{0}late", self.tag)})
    }

    /// Why the reply with `needle` came from its bot, as "Who answers" shows it.
    async fn why(&self, needle: &str) -> (String, String) {
        let reply = wait_reply(&self.env, &self.chat, needle).await;
        let meta: Value = serde_json::from_str(reply.meta.as_deref().expect("its routing")).unwrap();
        (meta["routing"]["basis"].as_str().unwrap().into(), meta["routing"]["reason"].as_str().unwrap().into())
    }
}

async fn post(env: &Env, uri: &str, body: Value) -> Value {
    let (s, v) = call(&env.app, "POST", uri, Some(body)).await;
    assert!(s.is_success() && s != StatusCode::NO_CONTENT, "{uri}: {s} {v}");
    v
}

#[tokio::test]
async fn a_message_after_a_tap_goes_to_the_bot_whose_run_waited_for_it() {
    let a = Asked::waiting("tapwaited").await;
    a.tap(json!({"choice": 0}), "turn").await;
    assert_eq!(a.send(APP, &format!("{NEXT} REPLYTAG:tapwaitednext")).await, "Ben", "he still goes on with the answer");
    end_held(a.tag, false);
    assert_eq!(a.why("answer tapwaitednext").await, ("followup".to_string(), REASON.to_string()));
}

#[tokio::test]
async fn a_message_after_a_tap_goes_to_the_bot_whose_new_run_has_the_answer() {
    let a = Asked::over("tapover").await;
    a.tap(a.own_words(), "new_turn").await;
    assert_eq!(a.send(APP, &format!("{NEXT} REPLYTAG:tapovernext")).await, "Ben", "his new run goes on with the answer");
    end_held("tapoverlate", false);
    assert_eq!(a.why("answer tapovernext").await, ("followup".to_string(), REASON.to_string()));
}

/// Somebody else's message, and one after an answer that wasn't the person's own, are routed by their words.
#[tokio::test]
async fn only_the_person_who_tapped_is_followed() {
    let a = Asked::waiting("tapother").await;
    a.tap(json!({"choice": 0}), "turn").await;
    assert_eq!(a.send("somebody", NEXT).await, "Fay", "another person");
    end_held(a.tag, false);

    let a = Asked::waiting("tapsorted").await;
    let (_, live) = questions::answer_with(&a.env.state, &a.card, "Yes, upload the files").await.expect("it was open");
    assert!(live);
    assert_eq!(a.send(APP, NEXT).await, "Fay", "a bot sorted the card out");
    end_held(a.tag, false);
}

#[tokio::test]
async fn once_the_bot_is_done_with_the_answer_the_words_pick_again() {
    let a = Asked::waiting("tapdone").await;
    a.tap(json!({"choice": 0}), "turn").await;
    end_held(a.tag, false);
    wait_reply(&a.env, &a.chat, "answer tapdoneasked").await;
    wait_turns_over(&a.env).await;
    assert_eq!(a.send(APP, NEXT).await, "Fay");
}

/// The bot a message names gets it, also right after a tap.
#[tokio::test]
async fn a_message_after_a_tap_that_names_a_bot_goes_to_that_bot() {
    let a = Asked::waiting("tapnamed").await;
    a.tap(json!({"choice": 0}), "turn").await;
    assert_eq!(a.send(APP, "Ann, please look at this too").await, "Ann");
    end_held(a.tag, false);
}

#[tokio::test]
async fn a_message_after_a_typed_answer_goes_to_the_bot_whose_run_waited_for_it() {
    let a = Asked::waiting("typedwaited").await;
    a.type_answer().await;
    assert_eq!(a.send(APP, &format!("{NEXT} REPLYTAG:typedwaitednext")).await, "Ben", "he still goes on with the answer");
    end_held(a.tag, false);
    assert_eq!(a.why("answer typedwaitednext").await, ("followup".to_string(), TYPED_REASON.to_string()));
}

#[tokio::test]
async fn after_a_typed_answer_others_and_a_bot_that_is_done_are_picked_as_before() {
    let a = Asked::waiting("typedother").await;
    a.type_answer().await;
    assert_eq!(a.send("somebody", NEXT).await, "Fay", "another person");
    end_held(a.tag, false);

    let a = Asked::waiting("typeddone").await;
    a.type_answer().await;
    end_held(a.tag, false);
    wait_reply(&a.env, &a.chat, "answer typeddoneasked").await;
    wait_turns_over(&a.env).await;
    assert_eq!(a.send(APP, NEXT).await, "Fay", "Ben is done");
}

/// Nobody waits for the answer any more: it goes to the bot that asked as a message of its own.
#[tokio::test]
async fn a_message_after_a_late_typed_answer_goes_to_the_bot_that_asked() {
    let a = Asked::over("typedlate").await;
    let body = json!({"channel_id": a.chat, "sender_id": APP, "prompt": "yes, upload them HOLDTURN:typedlatelate REPLYTAG:typedlatelate"});
    let v = post(&a.env, "/api/chat/send", body).await;
    assert_eq!((&v["status"], &v["kwant"]), (&json!("dispatched"), &json!("Ben")), "{v}");
    assert_eq!(a.send(APP, &format!("{NEXT} REPLYTAG:typedlatenext")).await, "Ben");
    end_held("typedlatelate", false);
    assert_eq!(a.why("answer typedlatenext").await, ("followup".to_string(), TYPED_REASON.to_string()));
}
