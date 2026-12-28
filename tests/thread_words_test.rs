//! lead-hears-what-you-told-a-teammate: the person can write in a hand-off's thread, and the
//! teammate answers there. The lead's next turn in the chat the hand-off came from quotes both,
//! once, and no turn starts just for that.
//!
//! A fake claude CLI on PATH reads only the current request (not the history above it, nor the
//! note under test): `HOLD:<file>` waits until that file exists, `FAILTURN` dies, and `SAY:<word>`
//! answers "teammate says <word>". Anything else is answered "noted", so no lead's reply repeats
//! what a teammate said. Its own test binary: it changes PATH.

#[path = "common/exe.rs"]
mod exe;

use axum::{
    body::{to_bytes, Body},
    http::{Request, StatusCode},
    Router,
};
use kwnt::{
    broker::PermissionBroker,
    config::Config,
    db::{
        threads::{Delegation, NewDelegation},
        Database,
    },
    router::LayaRouter,
    server::{create_router, AppState},
    tools::ToolRunner,
};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::Duration;
use tower::ServiceExt;

/// How the note in the lead's turn begins.
const NOTE: &str = "[What the person wrote to your teammates]";

const FAKE_CLAUDE: &str = r####"#!/usr/bin/env python3
import json, os, re, sys, time
args = sys.argv[1:]
if args and args[0] == "auth":
    print('{"loggedIn":true}'); sys.exit(0)
prompt = args[-1] if args else ""
out = os.path.join(os.environ["KWNT_TEST_PROMPTS"], "%d-%d" % (os.getpid(), time.time_ns()))
with open(out + ".part", "w") as f:
    f.write(prompt)
os.rename(out + ".part", out)
asked = prompt.rsplit("### Current User Request:\n", 1)[-1].split("[What the person wrote to your teammates]")[0]
if "FAILTURN" in asked:
    print("boom", file=sys.stderr); sys.exit(1)
hold = re.findall(r"HOLD:(\S+)", asked)
for _ in range(600):
    if not hold or os.path.exists(hold[-1]):
        break
    time.sleep(0.1)
say = re.findall(r"SAY:([a-z]+)", asked)
print(json.dumps({"type": "result", "is_error": False, "num_turns": 1,
    "result": "teammate says " + say[-1] if say else "noted"}))
"####;

fn prompts_dir() -> &'static PathBuf {
    static DIR: OnceLock<PathBuf> = OnceLock::new();
    DIR.get_or_init(|| {
        let root = tempfile::tempdir().unwrap().keep();
        let bin = root.join("bin");
        let prompts = root.join("prompts");
        std::fs::create_dir_all(&bin).unwrap();
        std::fs::create_dir_all(&prompts).unwrap();
        exe::write_executable(bin.join("claude"), FAKE_CLAUDE);
        std::env::set_var("KWNT_TEST_PROMPTS", &prompts);
        std::env::set_var("PATH", format!("{}:{}", bin.display(), std::env::var("PATH").unwrap_or_default()));
        prompts
    })
}

/// Prompts the fake CLI got that contain every one of `markers`.
fn prompts_with(markers: &[&str]) -> Vec<String> {
    std::fs::read_dir(prompts_dir())
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_none())
        .filter_map(|p| std::fs::read_to_string(p).ok())
        .filter(|p| markers.iter().all(|m| p.contains(m)))
        .collect()
}

/// The one prompt that contains every one of `markers`.
fn the_prompt(markers: &[&str]) -> String {
    let mut found = prompts_with(markers);
    assert_eq!(found.len(), 1, "prompts with {markers:?}");
    found.remove(0)
}

struct Env {
    app: Router,
    state: AppState,
    lead: String,
    /// Two teammates.
    ann: String,
    bob: String,
    tmp: tempfile::TempDir,
}

/// kwant on the data folder in `tmp`: once more on the same one is a restart.
async fn open(tmp: &Path) -> (Router, AppState) {
    prompts_dir();
    let data = tmp.join("data");
    let db = Database::init(&data).await.unwrap();
    // Only the turns the tests ask for: a stalled lead isn't nudged
    db.set_setting("keep_going_turns", "0").await.unwrap();
    // Laya is unreachable: turns use the kwant's preferred model, the fake claude
    let config = Config {
        data_dir: data.clone(),
        laya_url: "http://127.0.0.1:9".into(),
        browser_cdp_url: Some("http://127.0.0.1:9".into()),
        ..Config::default()
    };
    let tools = ToolRunner::new(data.join("workspace"));
    let state = AppState::new(config.clone(), db, tools, PermissionBroker::new(), LayaRouter::new(config.laya_url.clone()));
    (create_router(state.clone()), state)
}

async fn setup() -> Env {
    let tmp = tempfile::tempdir().unwrap();
    let (app, state) = open(tmp.path()).await;
    let kwants = ok(&app, "GET", "/api/kwants", None).await;
    let mut ids = Vec::new();
    for k in kwants.as_array().unwrap().iter().take(3) {
        let id = k["id"].as_str().unwrap().to_string();
        let mut body = k.clone();
        body.as_object_mut()
            .unwrap()
            .retain(|key, _| ["name", "title", "persona_prompt", "soul", "avatar_sprite"].contains(&key.as_str()));
        body["preferred_model"] = json!("claude");
        ok(&app, "PUT", &format!("/api/kwants/{id}"), Some(body)).await;
        ids.push(id);
    }
    assert_eq!(ids.len(), 3, "a lead and two teammates");
    Env { app, state, lead: ids[0].clone(), ann: ids[1].clone(), bob: ids[2].clone(), tmp }
}

async fn ok(app: &Router, method: &str, uri: &str, body: Option<Value>) -> Value {
    let req = Request::builder().method(method).uri(uri).header("content-type", "application/json");
    let body = body.map(|v| Body::from(v.to_string())).unwrap_or_else(Body::empty);
    let resp = app.clone().oneshot(req.body(body).unwrap()).await.unwrap();
    let s: StatusCode = resp.status();
    let bytes = to_bytes(resp.into_body(), usize::MAX).await.unwrap();
    let v = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    assert!(s.is_success(), "{method} {uri}: {s} {v}");
    v
}

async fn wait_for<F, Fut>(what: &str, mut check: F)
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = bool>,
{
    for _ in 0..300 {
        if check().await {
            return;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("timed out waiting for {what}");
}

/// The lead hands `task` to `to` from its own chat with the person; the hand-off's id and thread.
async fn hand_off(env: &Env, to: &str, title: &str, task: &str) -> (String, String) {
    hand_off_from(env, None, to, title, task).await
}

/// [`hand_off`] from the lead's thread `from`, or from its own chat.
async fn hand_off_from(env: &Env, from: Option<&str>, to: &str, title: &str, task: &str) -> (String, String) {
    let mut body = json!({"lead_kwant_id": env.lead, "specialist_kwant_id": to, "task": task, "title": title});
    match from {
        Some(thread) => body["thread_id"] = json!(thread),
        None => body["kwant_id"] = json!(env.lead),
    }
    let d = ok(&env.app, "POST", "/api/delegations", Some(body)).await;
    (d["id"].as_str().unwrap().to_string(), d["thread_id"].as_str().unwrap().to_string())
}

/// A hand-off to `to` that runs nothing, from the lead's own chat or its thread `from`.
async fn quiet_hand_off(env: &Env, to: &str, title: &str, from: Option<String>) -> Delegation {
    quiet_hand_off_by(env, &env.lead, to, title, from).await
}

/// [`quiet_hand_off`] by bot `lead`.
async fn quiet_hand_off_by(env: &Env, lead: &str, to: &str, title: &str, from: Option<String>) -> Delegation {
    let new = NewDelegation {
        lead_kwant_id: lead.into(),
        specialist_kwant_id: to.into(),
        origin_channel_id: None,
        origin_kwant_id: from.is_none().then(|| lead.to_string()),
        origin_thread_id: from,
        team_id: None,
        task: format!("{title} quietly"),
        title: title.into(),
        continue_lead: true,
        depth: 1,
        follow_up_at: None,
    };
    let d = env.state.db.create_delegation(&new).await.unwrap().1;
    assert!(env.state.db.finish_delegation(&d.id, "completed", None, None).await.unwrap());
    d
}

/// The person writes `text` in thread `thread`; the message's id.
async fn write_in(app: &Router, thread: &str, text: &str) -> String {
    let sent = ok(app, "POST", "/api/chat/send", Some(json!({"thread_id": thread, "prompt": text, "sender_id": "user"}))).await;
    sent["user_message_id"].as_str().unwrap().to_string()
}

/// The person writes `text` in the lead's own chat; the message's id.
async fn write_to_lead(app: &Router, lead: &str, text: &str) -> String {
    let sent = ok(app, "POST", "/api/chat/send", Some(json!({"kwant_id": lead, "prompt": text, "sender_id": "user"}))).await;
    sent["user_message_id"].as_str().unwrap().to_string()
}

/// Message `id`'s turn is over.
async fn turn_over(state: &AppState, id: &str) {
    wait_for("the message's turn to end", || async { !state.turns.on_its_way(id) }).await;
}

/// The person writes `text` in thread `thread` and the teammate answers.
async fn write_and_wait(env: &Env, thread: &str, text: &str) {
    let id = write_in(&env.app, thread, text).await;
    turn_over(&env.state, &id).await;
}

/// The person asks the lead `text`; that turn's prompt, once it is over.
async fn ask_lead(env: &Env, text: &str) -> String {
    let id = write_to_lead(&env.app, &env.lead, text).await;
    turn_over(&env.state, &id).await;
    the_prompt(&[&format!("### Current User Request:\n{text}")])
}

/// The case it was built for: the person asks in the hand-off's thread while the teammate still
/// works, the hand-off reports, and only then the teammate answers. The results turn says that an
/// answer is on its way, the lead's next turn has the question and the answer once, and the turn
/// after it has neither.
#[tokio::test]
async fn a_question_answered_after_the_result_reaches_the_leads_next_turn_once() {
    let env = setup().await;
    let (work, answer) = (env.tmp.path().join("work"), env.tmp.path().join("answer"));
    let (_, thread) = hand_off(&env, &env.ann, "Kite shop banner", &format!("Draw the kite banner SAY:bannerdone HOLD:{}", work.display())).await;
    wait_for("the teammate to start", || async { !prompts_with(&["Draw the kite banner"]).is_empty() }).await;
    let asked = write_in(&env.app, &thread, &format!("Use green kites, no red ones SAY:greenkites HOLD:{}", answer.display())).await;

    std::fs::write(&work, "go").unwrap();
    let results = ["finished the task you delegated", "Kite shop banner"];
    wait_for("the lead's results turn", || async { !prompts_with(&results).is_empty() }).await;
    let heard = the_prompt(&results);
    assert!(heard.contains("still answering"), "the lead knows an answer is on its way: {heard}");
    assert!(!heard.contains("Use green kites"), "the words come with their answer: {heard}");
    std::fs::write(&answer, "go").unwrap();
    turn_over(&env.state, &asked).await;

    let next = ask_lead(&env, "Kites: what is next?").await;
    assert_eq!(next.matches("Use green kites, no red ones").count(), 1, "{next}");
    assert_eq!(next.matches("teammate says greenkites").count(), 1, "{next}");
    assert!(next.contains(NOTE) && next.contains("Kite shop banner"), "{next}");
    let later = ask_lead(&env, "Kites: and after that?").await;
    assert!(!later.contains(NOTE) && !later.contains("green kites") && !later.contains("greenkites"), "told once: {later}");
    // One turn for the results and one for each of the person's two messages: none just to tell it
    assert_eq!(prompts_with(&["teammate says greenkites", NOTE]).len(), 1);
}

/// The person writes to the lead while it still answers their message before: the lead's reply to that
/// one is saved after the new message, so the chat's newest line isn't the person's any more. The new
/// message's turn still has what they told the teammate meanwhile.
#[tokio::test]
async fn a_message_sent_while_the_lead_answers_another_hears_the_words_too() {
    let env = setup().await;
    let d = quiet_hand_off(&env, &env.ann, "Tulip bed", None).await;
    let hold = env.tmp.path().join("lead");
    let before = write_to_lead(&env.app, &env.lead, &format!("Tulips: one moment HOLD:{}", hold.display())).await;
    wait_for("the lead's first turn to start", || async { !prompts_with(&["Tulips: one moment"]).is_empty() }).await;
    write_and_wait(&env, &d.thread_id, "Only white tulips SAY:whitetulips").await;

    let id = write_to_lead(&env.app, &env.lead, "Tulips: what is next?").await;
    assert!(env.state.turns.on_its_way(&before), "the lead still answers the first message");
    std::fs::write(&hold, "go").unwrap();
    turn_over(&env.state, &id).await;
    let next = the_prompt(&["### Current User Request:\nTulips: what is next?"]);
    assert!(next.split("### Current User Request:").next().unwrap().contains("noted"), "the first reply came in between: {next}");
    assert_eq!(next.matches("Only white tulips").count(), 1, "{next}");
    assert_eq!(next.matches("teammate says whitetulips").count(), 1, "{next}");
}

/// Two tasks go out together, `label` and `other`. The person writes `text` to the teammate that
/// finished first, and it answers; then the other one is done too. The turn with both results.
async fn written_between_two_results(env: &Env, label: &str, other: &str, text: &str) -> String {
    written_between_two_results_of(env, None, None, label, other, text).await
}

/// [`written_between_two_results`] for tasks from the lead's thread `from`, handed on by its turn `turn`.
async fn written_between_two_results_of(env: &Env, from: Option<&str>, turn: Option<&str>, label: &str, other: &str, text: &str) -> String {
    // The label waits until the box is handed on too, or it would have a results turn of its own
    let (both, work) = (env.tmp.path().join("both"), env.tmp.path().join("work"));
    let (first, thread) = hand_off_from(env, from, &env.ann, label, &format!("Write the label SAY:labeldone HOLD:{}", both.display())).await;
    let (second, _) = hand_off_from(env, from, &env.bob, other, &format!("Fold the box SAY:boxdone HOLD:{}", work.display())).await;
    if let Some(turn) = turn {
        for id in [&first, &second] {
            env.state.db.set_delegation_lead_turn(id, turn).await.unwrap();
        }
    }
    std::fs::write(&both, "go").unwrap();
    wait_for("the first task to finish", || async {
        env.state.db.get_delegation(&first).await.unwrap().is_some_and(|d| d.status == "completed")
    })
    .await;
    write_and_wait(env, &thread, text).await;

    std::fs::write(&work, "go").unwrap();
    let results = ["All 2 tasks you delegated have ended", label, other];
    wait_for("the turn with both results", || async { !prompts_with(&results).is_empty() }).await;
    the_prompt(&results)
}

/// What the results turn `prompt` quotes as the result of the task `title`.
fn result_in<'a>(prompt: &'a str, title: &str) -> &'a str {
    let request = prompt.rsplit("### Current User Request:\n").next().unwrap();
    let from = request.split(&format!(": “{title}”\n")).nth(1).unwrap_or_else(|| panic!("no result of {title}: {prompt}"));
    from.split("[End of message").next().unwrap()
}

/// The turn with both results has the person's words and the answer once, and the task's own result
/// is still what the teammate reported, not what it answered since.
#[tokio::test]
async fn words_answered_before_the_last_result_are_in_the_results_turn() {
    let env = setup().await;
    let heard = written_between_two_results(&env, "Tea label", "Tea box", "Call it Morning Mint SAY:morningmint").await;
    assert_eq!(heard.matches("Call it Morning Mint").count(), 1, "{heard}");
    assert_eq!(heard.matches("teammate says morningmint").count(), 1, "{heard}");
    assert!(result_in(&heard, "Tea label").contains("teammate says labeldone"), "{heard}");
}

/// An "ok" isn't told, so what the teammate wrote after it is still what the lead reads as the
/// result: nothing else would bring it.
#[tokio::test]
async fn what_follows_an_ok_is_still_the_result() {
    let env = setup().await;
    let heard = written_between_two_results(&env, "Soap label", "Soap box", "Ok, go ahead").await;
    assert!(!heard.contains(NOTE), "{heard}");
    assert!(result_in(&heard, "Soap label").contains("noted"), "{heard}");
}

/// Everything written in chat `thread`, once no turn runs any more.
async fn all_said_in(env: &Env, thread: &str) -> String {
    wait_for("every turn to end", || async { env.state.turns.active_turns().is_empty() }).await;
    let messages = env.state.db.list_messages(thread, 100).await.unwrap();
    messages.into_iter().map(|m| m.text + "\n").collect()
}

/// A task from a customer's chat, part of which the lead hands on: its turn gets no note, so what
/// the teammate answered the person is what it reads as that part's result. The customer's chat has
/// none of it.
#[tokio::test]
async fn a_lead_working_for_a_customer_reads_the_answer_as_the_result() {
    let env = setup().await;
    let shop = json!({"name": "Shopkeeper", "title": "Helper", "persona_prompt": "", "soul": "", "avatar_sprite": "s", "driver_type": "cli", "preferred_model": "claude"});
    let shop = ok(&env.app, "POST", "/api/kwants", Some(shop)).await["id"].as_str().unwrap().to_string();
    let customer = env.state.db.create_thread(&shop, "Customer", "chat", None, "telegram-customer").await.unwrap().id;
    let task = quiet_hand_off_by(&env, &shop, &env.lead, "Jam order", Some(customer.clone())).await;

    let text = "Call it Plum Sunday SAY:plumsunday";
    let heard = written_between_two_results_of(&env, Some(&task.thread_id), None, "Jam label", "Jam box", text).await;
    assert!(result_in(&heard, "Jam label").contains("teammate says plumsunday"), "{heard}");
    assert!(result_in(&heard, "Jam box").contains("teammate says boxdone"), "{heard}");
    assert!(!heard.contains(NOTE) && !heard.contains("Call it Plum Sunday"), "{heard}");
    let said = all_said_in(&env, &customer).await;
    assert!(!said.contains("Plum Sunday") && !said.contains("plumsunday"), "{said}");
}

/// The same for the person's own work in a customer's chat with the lead: the note stays out of that
/// chat, so the answer is the result there too.
#[tokio::test]
async fn the_persons_own_work_in_a_customers_chat_reads_the_answer_as_the_result() {
    let env = setup().await;
    let customer = env.state.db.create_thread(&env.lead, "Customer", "chat", None, "telegram-customer").await.unwrap().id;
    // The turn that hands the tasks on is recorded as the person's own
    env.state.db.note_outsider_thread_turn("persons-turn", &customer, "").await.unwrap();

    let text = "Call it Quiet Pear SAY:quietpear";
    let heard = written_between_two_results_of(&env, Some(&customer), Some("persons-turn"), "Pear label", "Pear box", text).await;
    assert!(result_in(&heard, "Pear label").contains("teammate says quietpear"), "{heard}");
    assert!(!heard.contains(NOTE) && !heard.contains("Call it Quiet Pear"), "{heard}");
    let said = all_said_in(&env, &customer).await;
    assert!(!said.contains("Call it Quiet Pear"), "{said}");
}

/// The words are kept with the message, so a restart between the answer and the lead's next turn
/// loses nothing.
#[tokio::test]
async fn words_reach_the_lead_after_a_restart() {
    let env = setup().await;
    let d = quiet_hand_off(&env, &env.ann, "Boat trip", None).await;
    write_and_wait(&env, &d.thread_id, "Leave from the north pier SAY:northpier").await;

    let (app, state) = open(env.tmp.path()).await;
    let id = write_to_lead(&app, &env.lead, "Boats: what is next?").await;
    turn_over(&state, &id).await;
    let next = the_prompt(&["### Current User Request:\nBoats: what is next?"]);
    assert_eq!(next.matches("Leave from the north pier").count(), 1, "{next}");
    assert_eq!(next.matches("teammate says northpier").count(), 1, "{next}");
}

/// A lead's turn that failed told nobody anything: the next one quotes the words again.
#[tokio::test]
async fn words_a_failed_turn_quoted_come_again() {
    let env = setup().await;
    let d = quiet_hand_off(&env, &env.ann, "Bread list", None).await;
    write_and_wait(&env, &d.thread_id, "Only rye bread SAY:ryebread").await;

    let id = write_to_lead(&env.app, &env.lead, "Bread FAILTURN").await;
    turn_over(&env.state, &id).await;
    assert!(!prompts_with(&["Bread FAILTURN", NOTE]).is_empty(), "the failed turn had them");
    let next = ask_lead(&env, "Bread: what is next?").await;
    assert_eq!(next.matches("Only rye bread").count(), 1, "{next}");
}

/// "Thanks!" in a hand-off's thread is nothing for the lead to plan with.
#[tokio::test]
async fn thanks_in_a_thread_is_not_told() {
    let env = setup().await;
    let d = quiet_hand_off(&env, &env.ann, "Clock face", None).await;
    write_and_wait(&env, &d.thread_id, "Thanks!").await;
    let next = ask_lead(&env, "Clocks: what is next?").await;
    assert!(!next.contains(NOTE), "{next}");
}

/// What the person writes to a teammate stays out of a customer's chat with the lead: the customer
/// reads the reply there.
#[tokio::test]
async fn words_stay_out_of_a_customers_chat() {
    let env = setup().await;
    let customer = env.state.db.create_thread(&env.lead, "Customer", "chat", None, "telegram-customer").await.unwrap().id;
    let d = quiet_hand_off(&env, &env.ann, "Lamp order", Some(customer.clone())).await;
    write_and_wait(&env, &d.thread_id, "Our margin is thin SAY:thinmargin").await;
    write_and_wait(&env, &customer, "Lamps: what is next?").await;
    let next = the_prompt(&["### Current User Request:\nLamps: what is next?"]);
    assert!(!next.contains(NOTE) && !next.contains("Our margin is thin"), "{next}");
}

/// The words go to the chat the hand-off came from, not to another chat with the same lead.
#[tokio::test]
async fn words_stay_out_of_the_leads_other_chats() {
    let env = setup().await;
    let d = quiet_hand_off(&env, &env.ann, "Stamp set", None).await;
    write_and_wait(&env, &d.thread_id, "Print the blue stamps SAY:bluestamps").await;
    let other = env.state.db.create_thread(&env.lead, "Other", "chat", None, "user").await.unwrap().id;
    write_and_wait(&env, &other, "Stamps: anything new?").await;
    let there = the_prompt(&["### Current User Request:\nStamps: anything new?"]);
    assert!(!there.contains(NOTE), "{there}");
}
