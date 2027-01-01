//! Decide first: a reply that ends by asking the person to pick between reversible options is held,
//! the bot hears a teammate and decides, and one decided reply reaches the person, with a Change
//! that keeps a note of how the person decides. A fake claude CLI answers by keyword. Its own test
//! binary: it changes PATH.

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
    db::{models::Message, spaces::SpaceId, Database},
    router::LayaRouter,
    server::{create_router, AppState},
    tools::ToolRunner,
    RuntimeEvent,
};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::OnceLock;
use std::time::Duration;
use tower::ServiceExt;

/// - kwant's one automatic delivery continuation: a reply with a PR link;
/// - the hidden round's prompt for REFUSED's held reply: a decided reply that waits on the person;
/// - the hidden round's prompt: a decided reply with a [DECISIONS] block;
/// - a teammate's view: "I'd pick B";
/// - CHOICE: the screenshot's ending ("A, B or C?"), naming Bob;
/// - CHOICEPLUM: CHOICE's ending, and the teammate's model fails after a few steps, so its result is
///   an error (a decided reply that was shown that error as a view says so);
/// - CHOICEPEAR: CHOICE's ending, and the bot's own model fails that way in the hidden round;
/// - SEND: an ask about sending an email;
/// - TRYIT: a finished job that asks the person to try it and say what is wrong;
/// - TRYLIST: a finished job with a list of questions about how the result looks and sounds;
/// - REFUSED: a Bash step that fails (refused), then an ask to pick (13a);
/// - anything else: "answer".
///
/// Only the run's own request picks the answer, not the chat quoted before it. Two marks in it show
/// how runs follow each other (the held reply repeats them, so its second go has them too):
/// - RUN:<tag>: the run's tag in the log every run writes its start and end to ([`Env::runs`]), and
///   the name its whole prompt is kept under ([`prompt_of`]);
/// - SLOW:<kinds>: the runs of these kinds (first, view, decide; `first-decide` is two) take 4 s.
const FAKE_CLAUDE: &str = r#"#!/bin/sh
case "$1" in
  auth) echo '{"loggedIn":true}'; exit 0 ;;
esac
for a; do last="$a"; done
last="${last##*Current User Request:}"
tag=$(printf '%s\n' "$last" | sed -n 's/.*RUN:\([a-z0-9]*\).*/\1/p' | head -n 1)
slow=$(printf '%s\n' "$last" | sed -n 's/.*\(SLOW:[a-z-]*\).*/\1/p' | head -n 1)
case "$last" in
  *"[kwnt: one automatic continuation."*) kind=continue ;;
  *"[Decide first] Your last reply"*) kind=decide ;;
  *"[Decide first]"*) kind=view ;;
  *) kind=first ;;
esac
mark=""
if [ -n "$tag" ]; then
  mark=" RUN:$tag $slow"
  printf '%s\n' "$*" > "$KWNT_TEST_RUNS/prompt-$kind-$tag"
fi
log() { printf '%s\n' "$1 $kind $tag|$PWD" >> "$KWNT_TEST_RUNS/log"; }
log start
case "$slow" in *"$kind"*) sleep 4 ;; esac
is_error=false; turns=1
case "$last" in
  *"[kwnt: one automatic continuation."*) out='Pushed the footer change: https://github.com/o/r/pull/7' ;;
  *"[Decide first] Your last reply"*"unittest run was refused"*)
    out="I went with B and read the code: one test should fail.\n\nIf you approve the command, I'll run the unittest suite and confirm." ;;
  *"[Decide first] Your last reply"*CHOICEPEAR*) is_error=true; turns=3; out='API Error: 500 Internal server error' ;;
  *"[Decide first] Your last reply"*"API Error: 500"*) out='Bob said: API Error. I went with B.' ;;
  *"[Decide first] Your last reply"*)
    out='I checked contrast on A and C and went with B: Wax seal. Change it any time.\n\n[DECISIONS]\nquestion: Which direction? | options: A: Classic; B: Wax seal; C: Green desk | picked: B: Wax seal | why: reads best\n[/DECISIONS]' ;;
  *"[Decide first]"*CHOICEPLUM*) is_error=true; turns=3; out='API Error: 500 Internal server error' ;;
  *"[Decide first]"*) out="I'd pick B: it reads best." ;;
  *CHOICEPLUM*) out="Three directions are ready (CHOICEPLUM).$mark Bob only looked at B.\n\nTwo decisions for you:\n1. A, B or C?\n2. FM monogram or plain?" ;;
  *CHOICEPEAR*) out="Three directions are ready (CHOICEPEAR).$mark Bob only looked at B.\n\nTwo decisions for you:\n1. A, B or C?\n2. FM monogram or plain?" ;;
  *CHOICE*) out="Three directions are ready.$mark Bob only looked at B; nobody looked at A and C.\n\nTwo decisions for you:\n1. A, B or C?\n2. FM monogram or plain?" ;;
  *REFUSED*)
    printf '{"type":"assistant","message":{"id":"msg_f","content":[{"type":"tool_use","id":"toolu_f","name":"Bash","input":{"command":"python3 -m unittest"}}]}}\n'
    printf '{"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"toolu_f","is_error":true,"content":"The user denied this tool call."}]}}\n'
    out='The unittest run was refused, so I have no result yet. Bob can check the code.\n\nTwo decisions for you:\n1. A, B or C?\n2. Verbose or quiet?' ;;
  *TRYIT*) out='The six door sounds are in.\n\nOpen the demo and try a few doors. Tell me which ones still feel or sound wrong.' ;;
  *TRYLIST*) out='The six door sounds are in.\n\nOpen the demo, try a few doors, then tell me:\n- **Front door:** is it a clear creak, or just a click?\n- **Lift:** too loud or too quiet?' ;;
  *SEND*) out='The draft is ready.\n\nShould I send the email to Mia now, or wait until Monday?' ;;
  *) out="answer" ;;
esac
printf '%s\n' "{\"type\":\"result\",\"is_error\":$is_error,\"num_turns\":$turns,\"result\":\"$out\",\"usage\":{\"input_tokens\":10,\"cache_creation_input_tokens\":0,\"cache_read_input_tokens\":0,\"output_tokens\":90}}"
log end
"#;

/// Puts the fake claude on PATH, once, and gives the folder its runs are logged in.
fn fake_cli() -> &'static PathBuf {
    static DONE: OnceLock<PathBuf> = OnceLock::new();
    DONE.get_or_init(|| {
        let root = tempfile::tempdir().unwrap().keep();
        let (bin, runs) = (root.join("bin"), root.join("runs"));
        std::fs::create_dir_all(&bin).unwrap();
        std::fs::create_dir_all(&runs).unwrap();
        std::env::set_var("KWNT_TEST_RUNS", &runs);
        let fake = bin.join("claude");
        exe::write_executable(&fake, FAKE_CLAUDE);
        std::env::set_var("PATH", format!("{}:{}", bin.display(), std::env::var("PATH").unwrap_or_default()));
        runs
    })
}

/// Everything the run of this kind and tag was given: its instructions, the chat and its request.
fn prompt_of(kind: &str, tag: &str) -> String {
    std::fs::read_to_string(fake_cli().join(format!("prompt-{kind}-{tag}"))).unwrap()
}

async fn call(app: &Router, method: &str, uri: &str, body: Option<Value>) -> (StatusCode, Value) {
    let req = Request::builder().method(method).uri(uri).header("content-type", "application/json");
    let body = body.map(|v| Body::from(v.to_string())).unwrap_or_else(Body::empty);
    let resp = app.clone().oneshot(req.body(body).unwrap()).await.unwrap();
    let s = resp.status();
    let bytes = to_bytes(resp.into_body(), usize::MAX).await.unwrap();
    (s, serde_json::from_slice(&bytes).unwrap_or_else(|_| Value::String(String::from_utf8_lossy(&bytes).into())))
}

async fn ok(app: &Router, method: &str, uri: &str, body: Option<Value>) -> Value {
    let (s, v) = call(app, method, uri, body).await;
    assert!(s.is_success(), "{method} {uri}: {s} {v}");
    v
}

struct Env {
    app: Router,
    state: AppState,
    channel: String,
    ann: String,
    tmp: tempfile::TempDir,
}

/// Ann and Bob on the fake claude in one channel; Ann leads.
async fn setup() -> Env {
    fake_cli();
    let tmp = tempfile::tempdir().unwrap();
    let db = Database::init(tmp.path()).await.unwrap();
    let config = Config {
        data_dir: tmp.path().to_path_buf(),
        laya_url: "http://127.0.0.1:9".into(),
        browser_cdp_url: Some("http://127.0.0.1:9".into()),
        ..Config::default()
    };
    let state = AppState::new(
        config.clone(),
        db,
        ToolRunner::new(tmp.path().join("workspace")),
        PermissionBroker::new(),
        LayaRouter::new(config.laya_url.clone()),
    );
    let app = create_router(state.clone());
    let bot = |name: &str| {
        json!({"name": name, "title": format!("{name} the tester"), "persona_prompt": "Test persona",
            "avatar_sprite": "s", "driver_type": "cli", "preferred_model": "claude"})
    };
    let ann = ok(&app, "POST", "/api/kwants", Some(bot("Ann"))).await["id"].as_str().unwrap().to_string();
    let bob = ok(&app, "POST", "/api/kwants", Some(bot("Bob"))).await["id"].as_str().unwrap().to_string();
    let c = ok(&app, "POST", "/api/channels", Some(json!({"name": "desk", "lead_kwant_id": ann, "member_kwants": [bob]}))).await;
    Env { app, state, channel: c["id"].as_str().unwrap().to_string(), ann, tmp }
}

impl Env {
    async fn say(&self, prompt: &str) {
        ok(&self.app, "POST", "/api/chat/send", Some(json!({"channel_id": self.channel, "prompt": prompt, "sender_id": "user"}))).await;
    }

    async fn messages(&self) -> Vec<Message> {
        self.state.db.list_messages(&self.channel, 100).await.unwrap()
    }

    async fn replies(&self) -> Vec<Message> {
        self.messages().await.into_iter().filter(|m| m.sender_role == "kwant").collect()
    }

    async fn wait_for_reply(&self) -> Message {
        for _ in 0..200 {
            if let Some(m) = self.replies().await.pop() {
                // Let anything still on its way arrive
                tokio::time::sleep(Duration::from_millis(1500)).await;
                let all = self.replies().await;
                assert_eq!(all.len(), 1, "{:#?}", all.iter().map(|m| (&m.sender_id, &m.text)).collect::<Vec<_>>());
                return all.into_iter().next().unwrap_or(m);
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        panic!("no reply: {:#?}", self.messages().await.iter().map(|m| (&m.sender_id, &m.text)).collect::<Vec<_>>());
    }

    /// A message in the person's own chat with Ann.
    async fn say_to_ann(&self, prompt: &str) {
        ok(&self.app, "POST", "/api/chat/send", Some(json!({"kwant_id": self.ann, "prompt": prompt, "sender_id": "user"}))).await;
    }

    /// The starts and ends of this test's runs so far, in order: "start decide one", "end decide
    /// one", … The binary's other tests write to the same log, each from its own folder.
    fn runs(&self) -> Vec<String> {
        let mine = self.tmp.path().file_name().unwrap().to_str().unwrap();
        let log = std::fs::read_to_string(fake_cli().join("log")).unwrap_or_default();
        log.lines().filter_map(|l| l.split_once('|')).filter(|(_, dir)| dir.contains(mine)).map(|(run, _)| run.trim().to_string()).collect()
    }

    async fn wait_for_run(&self, run: &str) {
        for _ in 0..600 {
            if self.runs().iter().any(|r| r == run) {
                return;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        panic!("no {run:?}: {:#?}", self.runs());
    }

    /// The texts of the bots' replies in `chat`, once there are at least `n` and every bot is done.
    async fn settled(&self, chat: &str, n: usize) -> Vec<String> {
        let mut texts = Vec::new();
        for _ in 0..600 {
            let all = self.state.db.list_messages(chat, 100).await.unwrap();
            texts = all.into_iter().filter(|m| m.sender_role == "kwant").map(|m| m.text).collect();
            if texts.len() >= n && self.state.turns.active_turns().is_empty() {
                return texts;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        panic!("not {n} replies, or a bot isn't done: {texts:#?}\n{:#?}\n{:#?}", self.state.turns.active_turns(), self.runs());
    }
}

/// The start and end of each of these runs, one run after the other.
fn one_by_one(runs: &[&str]) -> Vec<String> {
    runs.iter().flat_map(|r| [format!("start {r}"), format!("end {r}")]).collect()
}

const DECIDED: &str = "I checked contrast on A and C and went with B: Wax seal. Change it any time.";

fn meta(m: &Message) -> Value {
    m.meta.as_deref().and_then(|s| serde_json::from_str(s).ok()).unwrap_or(Value::Null)
}

#[tokio::test]
async fn a_reply_asking_to_pick_is_decided_with_a_teammate_and_can_be_changed() {
    let env = setup().await;
    let mut rx = env.state.event_sender.subscribe();
    env.say("@Ann make three directions for the hero CHOICE").await;
    let reply = env.wait_for_reply().await;

    // Only the decided reply reached the chat, without the block; the choices are in meta
    assert_eq!(reply.sender_id, "Ann");
    assert_eq!(reply.text, "I checked contrast on A and C and went with B: Wax seal. Change it any time.");
    let m = meta(&reply);
    assert_eq!(m["decisions"][0]["picked"], "B: Wax seal");
    assert_eq!(m["decisions"][0]["options"], json!(["A: Classic", "B: Wax seal", "C: Green desk"]));
    assert_eq!(m["decisions"][0]["status"], "decided");
    assert_eq!(m["decide_first"]["consulted"], json!(["Bob"]), "Bob was named in the held reply");

    let (mut deciding, mut done) = (false, None);
    while let Ok(e) = rx.try_recv() {
        if let RuntimeEvent::DecideUpdated { state, outcome, consulted, .. } = e.unscoped() {
            match state.as_str() {
                "deciding" => {
                    deciding = true;
                    assert_eq!(consulted, &vec!["Bob".to_string()]);
                }
                _ => done = outcome.clone(),
            }
        }
    }
    assert!(deciding);
    assert_eq!(done.as_deref(), Some("decided"));

    // Change: bad picks are refused, a good one marks it and returns the prompt to send
    let url = format!("/api/messages/{}/decisions/0/change", reply.id);
    for bad in [json!({"picked": "D: Neon"}), json!({"picked": "B: Wax seal"}), json!({})] {
        let (s, v) = call(&env.app, "POST", &url, Some(bad.clone())).await;
        assert_eq!(s, StatusCode::BAD_REQUEST, "{bad}: {v}");
    }
    let (s, _) = call(&env.app, "POST", &format!("/api/messages/{}/decisions/5/change", reply.id), Some(json!({"picked": "A: Classic"}))).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let (s, _) = call(&env.app, "POST", "/api/messages/nope/decisions/0/change", Some(json!({"picked": "A: Classic"}))).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let v = ok(&env.app, "POST", &url, Some(json!({"picked": "A: Classic"}))).await;
    assert_eq!(
        v["prompt"],
        "@Ann Change of decision: for “Which direction?” use “A: Classic” instead of “B: Wax seal”. Redo what depended on it."
    );
    let changed: Value = serde_json::from_str(v["message"]["meta"].as_str().unwrap()).unwrap();
    assert_eq!((changed["decisions"][0]["status"].as_str(), changed["decisions"][0]["changed_to"].as_str()), (Some("changed"), Some("A: Classic")));
    let (s, _) = call(&env.app, "POST", &url, Some(json!({"picked": "C: Green desk"}))).await;
    assert_eq!(s, StatusCode::CONFLICT, "one change per decision");

    // Notes: the bot's pick and the person's change; the prompt block shows the change
    let space = SpaceId::default_space();
    let notes = env.state.db.list_decision_notes(&space, &[], 10).await.unwrap();
    let sources: Vec<&str> = notes.iter().map(|n| n.source.as_str()).collect();
    assert_eq!(sources, vec!["changed", "bot"]);
    assert_eq!(notes[0].bot_pick.as_deref(), Some("B: Wax seal"));
    assert_eq!(env.state.db.decision_keep_rate(&space, 20).await.unwrap(), (0, 1));
    let block = kwnt::server::decide::prompt_block(&env.state, &space).await;
    assert!(block.contains("[How the person usually decides]"), "{block}");
    assert!(block.contains("changed the bot's “B: Wax seal” to “A: Classic”"), "{block}");
    assert!(block.len() <= kwnt::server::decide::MAX_BLOCK_BYTES);
}

/// The decided reply to a routed message keeps the held reply's routing, so it still shows why that
/// bot answered and "Wrong bot?". In QA two of twelve Concierge answers lost it this way.
#[tokio::test]
async fn a_decided_reply_keeps_the_routing_of_the_held_one() {
    let env = setup().await;
    let mut rx = env.state.event_sender.subscribe();
    let prompt = "make three directions for the hero CHOICE";
    env.say(prompt).await;
    let reply = env.wait_for_reply().await;
    assert_eq!(reply.text, "I checked contrast on A and C and went with B: Wax seal. Change it any time.", "the decided reply");
    let m = meta(&reply);
    assert!(m["decide_first"]["held_turn_id"].is_string(), "{m}");

    let mut routed = None;
    while let Ok(e) = rx.try_recv() {
        if let RuntimeEvent::RoutingDecided { kwant_id, basis, .. } = e.unscoped() {
            routed = Some((kwant_id.clone(), basis.clone()));
        }
    }
    let (kwant_id, basis) = routed.expect("the message was routed, not @mentioned");
    let asked = env.messages().await.into_iter().find(|m| m.text == prompt).expect("the person's message");
    assert_eq!(m["routing"]["kwant_id"].as_str(), Some(kwant_id.as_str()), "{m}");
    assert_eq!(m["routing"]["basis"].as_str(), basis.as_deref(), "{m}");
    assert_eq!(m["routing"]["message_id"].as_str(), Some(asked.id.as_str()), "{m}");
}

#[tokio::test]
async fn an_ask_about_sending_is_posted_as_is() {
    let env = setup().await;
    env.say("@Ann draft the email to Mia SEND").await;
    let reply = env.wait_for_reply().await;
    assert!(reply.text.ends_with("Should I send the email to Mia now, or wait until Monday?"), "{}", reply.text);
    assert!(meta(&reply).get("decide_first").is_none());
}

/// Asking the person to try the result is no choice: they get the reply at once, with no second go.
#[tokio::test]
async fn a_reply_asking_what_is_still_wrong_is_posted_at_once() {
    let env = setup().await;
    env.say("@Ann how do the doors sound now TRYIT RUN:tryit").await;
    let reply = env.wait_for_reply().await;
    assert_eq!(env.runs(), one_by_one(&["first tryit"]), "no second go");
    assert_eq!(reply.text, "The six door sounds are in.\n\nOpen the demo and try a few doors. Tell me which ones still feel or sound wrong.");
    assert!(meta(&reply).get("decide_first").is_none(), "{}", meta(&reply));
}

/// A list of questions about how the result sounds is no choice either: no second go.
#[tokio::test]
async fn a_reply_with_a_list_of_test_questions_is_posted_at_once() {
    let env = setup().await;
    env.say("@Ann how do the doors sound now TRYLIST RUN:trylist").await;
    let reply = env.wait_for_reply().await;
    assert_eq!(env.runs(), one_by_one(&["first trylist"]), "no second go");
    assert!(reply.text.ends_with("- **Front door:** is it a clear creak, or just a click?\n- **Lift:** too loud or too quiet?"), "{}", reply.text);
    assert!(meta(&reply).get("decide_first").is_none(), "{}", meta(&reply));
}

/// The reply the person sees keeps the lines that held the first one, decided or posted as it was.
#[tokio::test]
async fn a_held_reply_keeps_the_lines_that_held_it() {
    for (ask, outcome) in [("CHOICE", None), ("CHOICEPEAR", Some("posted_original"))] {
        let env = setup().await;
        env.say(&format!("@Ann make three directions for the hero {ask}")).await;
        let m = meta(&env.wait_for_reply().await);
        assert_eq!(m["decide_first"]["outcome"].as_str(), outcome, "{m}");
        assert_eq!(m["decide_first"]["held_for"], json!(["Two decisions for you:", "1. A, B or C?"]), "{ask}: {m}");
    }
}

#[tokio::test]
async fn the_person_asking_to_pick_gets_the_options() {
    let env = setup().await;
    env.say("@Ann give me three directions, let me pick CHOICE").await;
    let reply = env.wait_for_reply().await;
    assert!(reply.text.ends_with("2. FM monogram or plain?"), "{}", reply.text);
    assert!(meta(&reply).get("decide_first").is_none());
}

#[tokio::test]
async fn over_the_budget_the_original_reply_is_posted() {
    let env = setup().await;
    // The first turn fits; the hidden round's reserve doesn't
    ok(&env.app, "POST", "/api/settings", Some(json!({"chain_token_budget": 1000}))).await;
    env.say("@Ann make three directions CHOICE").await;
    let reply = env.wait_for_reply().await;
    assert!(reply.text.ends_with("2. FM monogram or plain?"), "{}", reply.text);
    assert_eq!(meta(&reply)["decide_first"]["outcome"], "posted_original");
}

#[tokio::test]
async fn with_decide_first_off_nothing_is_held() {
    let env = setup().await;
    ok(&env.app, "POST", "/api/settings", Some(json!({"decide_first": false}))).await;
    env.say("@Ann make three directions CHOICE").await;
    let reply = env.wait_for_reply().await;
    assert!(reply.text.ends_with("2. FM monogram or plain?"), "{}", reply.text);
    assert!(meta(&reply).get("decide_first").is_none());
}

#[tokio::test]
async fn the_settings_round_trip_and_are_validated() {
    let env = setup().await;
    let s = ok(&env.app, "GET", "/api/settings", None).await;
    assert_eq!((s["decide_first"].as_bool(), s["work_ahead"].as_bool(), s["work_ahead_daily_cap"].as_u64()), (Some(true), Some(true), Some(3)));
    ok(&env.app, "POST", "/api/settings", Some(json!({"decide_first": false, "work_ahead": false, "work_ahead_daily_cap": 7}))).await;
    let s = ok(&env.app, "GET", "/api/settings", None).await;
    assert_eq!((s["decide_first"].as_bool(), s["work_ahead"].as_bool(), s["work_ahead_daily_cap"].as_u64()), (Some(false), Some(false), Some(7)));
    for bad in [0, 11] {
        let (s, v) = call(&env.app, "POST", "/api/settings", Some(json!({"work_ahead_daily_cap": bad}))).await;
        assert_eq!(s, StatusCode::BAD_REQUEST);
        assert_eq!(v["error"], "work_ahead_daily_cap must be 1–10");
    }
}

/// #469 round 5 (0.8.1 F1): a firm Change whose reply is held and decided. The decided reply runs on
/// the held turn's chat slot; it has no PR link, so the delivery check continues it once, and that
/// continuation runs on the same slot. Two replies reach the chat, in order: the decided one, then the continuation.
#[tokio::test]
async fn a_decided_change_without_a_link_is_continued_once() {
    let env = setup().await;
    // Ann's folder is a git repository, so "Fix the design ..." is a firm visible Change
    let data = kwnt::db::spaces::space_data_dir(env.tmp.path(), &SpaceId::default_space());
    std::fs::create_dir_all(kwnt::tools::bot_workspace(&data, &env.ann).join(".git")).unwrap();
    // Routed to Ann, the lead: a leading "@Ann" makes the keyword plan a lean Visual today
    env.say("Fix the design of the footer CHOICE").await;

    for _ in 0..300 {
        if env.replies().await.len() >= 2 && env.state.turns.active_turns().is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    tokio::time::sleep(Duration::from_millis(500)).await;
    let replies = env.replies().await;
    let texts: Vec<(&str, &str, Value)> = replies.iter().map(|m| (m.sender_id.as_str(), m.text.as_str(), meta(m))).collect();
    assert_eq!(replies.len(), 2, "the decided reply and its one continuation: {texts:#?}");

    // The decided reply: the plan the held turn had, missing the link (and the picture), continues
    let decided = meta(&replies[0]);
    assert_eq!(replies[0].text, "I checked contrast on A and C and went with B: Wax seal. Change it any time.");
    assert!(decided["decide_first"]["held_turn_id"].is_string(), "{decided}");
    assert_eq!(decided["delivery"]["continues"], true, "{decided}");
    assert_eq!(decided["delivery"]["missing"], json!(["image", "link"]), "{decided}");

    // The continuation ran (it wasn't stuck behind the decided reply) and is never continued
    let cont = meta(&replies[1]);
    assert_eq!(replies[1].sender_id, "Ann");
    assert!(replies[1].text.starts_with("Pushed the footer change: https://github.com/o/r/pull/7"), "{}", replies[1].text);
    assert_eq!(cont["delivery"]["continues"], false, "{cont}");
    assert_eq!(cont["delivery"]["missing"], json!(["image"]), "the link is there now: {cont}");
    assert!(cont.get("decide_first").is_none(), "the continuation isn't held again: {cont}");
    // one-ask-one-reply (S2): it folds under the reply the person saw (the decided one, not the
    // held one) and says why it ran; the decided reply itself continues nothing
    assert_eq!(cont["continues"], json!(replies[0].id), "{cont}");
    assert_eq!(cont["continue_reason"], json!("The reply was missing what the person expected"), "{cont}");
    assert!(decided.get("continues").is_none() && decided.get("continue_reason").is_none(), "{decided}");
    assert!(replies[1].text.ends_with("No picture was attached to this reply."), "{}", replies[1].text);
    assert!(replies[0].created_at <= replies[1].created_at);
}

/// 13a: the held turn's step was refused and the decided reply (a new turn, with none of its own
/// steps) ends waiting on the person in prose: it is blocked, in the decided reply's own words.
/// Task 9 of the long-task suite missed this way on the PR build before the held turn's steps
/// were carried over.
#[tokio::test]
async fn a_refused_step_in_the_held_turn_makes_the_decided_reply_blocked() {
    let env = setup().await;
    env.say("@Ann run the tests REFUSED").await;
    let reply = env.wait_for_reply().await;
    assert_eq!(reply.text, "I went with B and read the code: one test should fail.\n\nIf you approve the command, I'll run the unittest suite and confirm.");
    let m = meta(&reply);
    assert!(m["decide_first"]["held_turn_id"].is_string(), "{m}");
    assert!(!m["activity"]["steps"].as_array().into_iter().flatten().any(|s| s["status"] == "failed"), "the failed step was in the held turn: {m}");
    assert_eq!(m["blocked"], json!({"text": "If you approve the command, I'll run the unittest suite and confirm.", "from": "failed_step"}));
}

/// ...and a held reply with no failed step stays unblocked when decided.
#[tokio::test]
async fn a_decided_reply_without_a_failed_step_is_not_blocked() {
    let env = setup().await;
    env.say("@Ann make three directions for the hero CHOICE").await;
    let reply = env.wait_for_reply().await;
    assert!(meta(&reply)["blocked"].is_null(), "{}", meta(&reply));
}

/// background-posts-skip-model-errors: a teammate whose model failed has no view. The bot decides
/// without it, and the reply doesn't say the teammate was heard.
#[tokio::test]
async fn a_view_whose_model_failed_is_left_out() {
    let env = setup().await;
    env.say("@Ann make three directions for the hero CHOICEPLUM").await;
    let reply = env.wait_for_reply().await;
    assert_eq!(reply.text, "I checked contrast on A and C and went with B: Wax seal. Change it any time.", "decided without the error");
    let m = meta(&reply);
    assert_eq!(m["decide_first"]["consulted"], json!([]), "{m}");
}

/// ...and when the bot's own model fails in the hidden round, the held reply is posted, once, with
/// what it had: its question and its routing line.
#[tokio::test]
async fn a_decided_reply_whose_model_failed_posts_the_held_one_once() {
    let env = setup().await;
    let mut rx = env.state.event_sender.subscribe();
    let prompt = "make three directions for the hero CHOICEPEAR";
    env.say(prompt).await;
    let reply = env.wait_for_reply().await;
    assert_eq!(reply.text, "Three directions are ready (CHOICEPEAR). Bob only looked at B.\n\nTwo decisions for you:\n1. A, B or C?\n2. FM monogram or plain?");
    let m = meta(&reply);
    assert_eq!((m["decide_first"]["outcome"].as_str(), &m["decide_first"]["consulted"]), (Some("posted_original"), &json!(["Bob"])), "{m}");
    let all = env.messages().await;
    assert!(!all.iter().any(|m| m.text.contains("API Error")), "{:#?}", all.iter().map(|m| (&m.sender_id, &m.text)).collect::<Vec<_>>());
    let asked = all.iter().find(|m| m.text == prompt).expect("the person's message");
    assert_eq!(m["routing"]["message_id"].as_str(), Some(asked.id.as_str()), "{m}");

    let mut done = Vec::new();
    while let Ok(e) = rx.try_recv() {
        if let RuntimeEvent::DecideUpdated { state, outcome, .. } = e.unscoped() {
            if state != "deciding" {
                done.push(outcome.clone());
            }
        }
    }
    assert_eq!(done, [Some("posted_original".to_string())]);
}

// A held reply's second go keeps the chat's place: a message sent meanwhile waits until the reply
// the person sees is saved, as behind any other reply.

#[tokio::test]
async fn two_held_messages_in_one_chat_run_one_after_the_other() {
    let env = setup().await;
    env.say("@Ann make three directions for the hero CHOICE RUN:both1 SLOW:first-decide").await;
    env.wait_for_run("start first both1").await;
    env.say("@Ann make three directions for the footer CHOICE RUN:both2").await;

    let replies = env.settled(&env.channel, 2).await;
    assert_eq!(
        env.runs(),
        one_by_one(&["first both1", "view both1", "decide both1", "first both2", "view both2", "decide both2"]),
        "the second message starts after the first one's second go"
    );
    assert_eq!(replies, [DECIDED, DECIDED]);
}

#[tokio::test]
async fn the_next_message_sees_the_decided_reply() {
    let env = setup().await;
    env.say("@Ann make three directions for the hero CHOICE RUN:seen1 SLOW:decide").await;
    env.wait_for_run("start decide seen1").await;
    env.say("@Ann which one is it RUN:seen2").await;

    let replies = env.settled(&env.channel, 2).await;
    let prompt = prompt_of("first", "seen2");
    assert!(prompt.contains(DECIDED), "{prompt}");
    assert_eq!(replies, [DECIDED, "answer"]);
}

/// The held turn's share of the limits is free while the teammate looks, or the second go would
/// wait for itself. Its chat isn't: the waiting message has the only share in reach and still waits.
#[tokio::test]
async fn with_the_limits_at_1_a_second_go_with_a_teammates_view_finishes_first() {
    let env = setup().await;
    ok(&env.app, "POST", "/api/settings", Some(json!({"max_turns_per_agent": 1, "max_turns_global": 1}))).await;
    env.say("@Ann make three directions for the hero CHOICE RUN:limit1 SLOW:first").await;
    env.wait_for_run("start first limit1").await;
    env.say("@Ann which one is it RUN:limit2").await;

    let replies = env.settled(&env.channel, 2).await;
    assert_eq!(env.runs(), one_by_one(&["first limit1", "view limit1", "decide limit1", "first limit2"]));
    assert_eq!(replies, [DECIDED, "answer"]);
}

#[tokio::test]
async fn a_message_waiting_behind_a_reply_posted_as_it_was_starts() {
    let env = setup().await;
    // The first turn fits; the second go's reserve doesn't
    ok(&env.app, "POST", "/api/settings", Some(json!({"chain_token_budget": 1000}))).await;
    env.say("@Ann make three directions for the hero CHOICE RUN:budget1 SLOW:first").await;
    env.wait_for_run("start first budget1").await;
    env.say("@Ann which one is it RUN:budget2").await;

    let replies = env.settled(&env.channel, 2).await;
    assert_eq!(env.runs(), one_by_one(&["first budget1", "first budget2"]));
    assert!(replies[0].ends_with("2. FM monogram or plain?"), "{replies:#?}");
    assert_eq!(replies[1..], ["answer"]);
}

#[tokio::test]
async fn a_message_waiting_behind_a_failed_second_go_starts_after_the_held_reply_is_posted() {
    let env = setup().await;
    env.say("@Ann make three directions for the hero CHOICEPEAR RUN:failed1 SLOW:decide").await;
    env.wait_for_run("start decide failed1").await;
    env.say("@Ann which one is it RUN:failed2").await;

    let replies = env.settled(&env.channel, 2).await;
    let runs = env.runs();
    let failed = runs.iter().rposition(|r| r == "end decide failed1").expect("the second go ended");
    let next = runs.iter().position(|r| r == "start first failed2").expect("the next message started");
    assert!(failed < next, "{runs:#?}");
    assert!(replies[0].ends_with("2. FM monogram or plain?"), "{replies:#?}");
    assert_eq!(replies[1..], ["answer"]);
}

/// In a chat with Ann alone: no teammate is asked, so the second go keeps the whole slot.
#[tokio::test]
async fn a_message_waiting_behind_a_stopped_second_go_starts() {
    let env = setup().await;
    env.say_to_ann("make three directions for the hero CHOICE RUN:stopped1 SLOW:decide").await;
    env.wait_for_run("start decide stopped1").await;
    env.say_to_ann("which one is it RUN:stopped2").await;
    let state_of = |state: &str| env.state.turns.active_turns().into_iter().find(|t| t.kwant_id == env.ann && t.state == state);
    let next_started = || env.runs().iter().any(|r| r == "start first stopped2");
    for _ in 0..60 {
        if state_of("queued").is_some() || next_started() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(state_of("queued").is_some() && !next_started(), "the message waits for the second go: {:#?}", env.runs());

    let second_go = state_of("running").expect("the second go runs");
    assert_eq!(second_go.purpose.as_deref(), Some("decide"));
    ok(&env.app, "POST", "/api/chat/cancel", Some(json!({"turn_id": second_go.turn_id}))).await;
    env.wait_for_run("end first stopped2").await;
    let replies = env.settled(&env.ann, 1).await;
    assert!(replies.iter().any(|r| r == "answer"), "{replies:#?}");
    assert!(!replies.iter().any(|r| r == DECIDED), "the second go was stopped: {replies:#?}");
}

/// The decided reply hands the chat on to its own continuation (see
/// [`a_decided_change_without_a_link_is_continued_once`]).
#[tokio::test]
async fn nothing_gets_between_a_decided_reply_and_its_continuation() {
    let env = setup().await;
    let data = kwnt::db::spaces::space_data_dir(env.tmp.path(), &SpaceId::default_space());
    std::fs::create_dir_all(kwnt::tools::bot_workspace(&data, &env.ann).join(".git")).unwrap();
    env.say("Fix the design of the footer CHOICE RUN:next1 SLOW:decide").await;
    env.wait_for_run("start decide next1").await;
    env.say("@Ann which one is it RUN:next2").await;

    let replies = env.settled(&env.channel, 3).await;
    let runs = env.runs();
    let kinds: Vec<&str> = runs.iter().filter(|r| r.starts_with("start ") && !r.contains(" view")).map(|r| r.split(' ').nth(1).unwrap()).collect();
    assert_eq!(kinds, ["first", "decide", "continue", "first"], "{runs:#?}");
    assert_eq!(runs.last().map(String::as_str), Some("end first next2"), "{runs:#?}");
    assert_eq!(replies.len(), 3, "{replies:#?}");
    assert_eq!(replies[0], DECIDED);
    assert!(replies[1].starts_with("Pushed the footer change: https://github.com/o/r/pull/7"), "{replies:#?}");
    assert_eq!(replies[2], "answer");
}

#[tokio::test]
async fn other_chats_and_other_bots_go_on_during_a_second_go() {
    let env = setup().await;
    env.say("@Ann make three directions for the hero CHOICE RUN:other1 SLOW:decide").await;
    env.wait_for_run("start decide other1").await;
    env.say_to_ann("which one is it RUN:other2").await;
    env.say("@Bob which one is it RUN:other3").await;
    env.wait_for_run("end first other2").await;
    env.wait_for_run("end first other3").await;
    assert!(!env.runs().iter().any(|r| r == "end decide other1"), "they didn't wait for it: {:#?}", env.runs());
    env.settled(&env.channel, 2).await;
}
