//! waiting-hand-off-keeps-its-place: a hand-off that waits for another one was saved first and
//! linked to it with a second write. When kwnt stopped between the two, or the second one failed,
//! the next start took it for a hand-off that waits for nothing and ran it without the result it
//! should wait for. It is now saved with its links in one write: what it waits for, the hand-off
//! whose result passed it on, and the lead's turn that started it.
//! A SQLite trigger that refuses a later link stands in for the stop.

use crate::common::*;
use axum::http::StatusCode;
use kwnt::db::models::{Kwant, MessageExtra, NewMessage};
use kwnt::db::threads::{Delegation, NewDelegation};
use kwnt::server::delegation::{self, Origin, StartRequest};

/// What a task that waited reads before the result it waited for.
const WAITED: &str = "which this task waited for";

/// Runs one statement on the test's database, past kwnt.
async fn run_sql(env: &Env, sql: &str) {
    let pool = sqlx::SqlitePool::connect(&format!("sqlite://{}", env.tmp.path().join("data/kwnt.db").display())).await.unwrap();
    sqlx::query(sql).execute(&pool).await.unwrap();
    pool.close().await;
}

/// From here on a hand-off can't get this link after it was saved. Clearing it, as a task that
/// waited does when it starts, still works.
async fn refuse_later_link(env: &Env, column: &str) {
    let sql = format!(
        "CREATE TRIGGER refuse_{column} BEFORE UPDATE OF {column} ON delegations WHEN NEW.{column} IS NOT NULL \
         BEGIN SELECT RAISE(ABORT, 'linked too late'); END"
    );
    run_sql(env, &sql).await;
}

async fn bot(env: &Env, id: &str) -> Kwant {
    env.state.db.get_kwant(id).await.unwrap().unwrap()
}

/// A hand-off from bot A to bot B in A's own chat, saved and not started, as a stop leaves it.
fn saved(env: &Env, title: &str, task: &str) -> NewDelegation {
    NewDelegation {
        lead_kwant_id: env.a.clone(),
        specialist_kwant_id: env.b.clone(),
        origin_channel_id: None,
        origin_kwant_id: Some(env.a.clone()),
        origin_thread_id: None,
        team_id: None,
        task: task.into(),
        title: title.into(),
        continue_lead: false,
        depth: 1,
        follow_up_at: None,
    }
}

async fn save(env: &Env, new: NewDelegation) -> Delegation {
    env.state.db.create_delegation(&new).await.unwrap().1
}

/// The same hand-off as kwnt starts it, linked to nothing.
async fn request(env: &Env, title: &str, task: &str) -> StartRequest {
    StartRequest {
        lead: bot(env, &env.a).await,
        specialist: bot(env, &env.b).await,
        task: task.into(),
        title: Some(title.into()),
        origin: Origin { kwant_id: Some(env.a.clone()), ..Default::default() },
        continue_lead: false,
        origin_depth: 0,
        allowed: None,
        after: None,
        relayed_from: None,
        lead_turn: None,
    }
}

async fn stored(env: &Env, id: &str) -> Delegation {
    env.state.db.get_delegation(id).await.unwrap().unwrap()
}

async fn completed(env: &Env, d: &Delegation) {
    wait_for(&format!("“{}” to complete", d.title), || async { stored(env, &d.id).await.status == "completed" }).await;
}

/// The one prompt the hand-off `title` ran with.
fn only_run(title: &str) -> String {
    let mut runs = invocations_with(&format!("Task: {title}\n"));
    assert_eq!(runs.len(), 1, "“{title}” runs once: {runs:?}");
    runs.remove(0)
}

/// `d` ended with bot B's answer `text`, before anything else starts. Its lead hasn't heard it yet.
async fn end_with(env: &Env, d: &Delegation, text: &str) {
    let reply = NewMessage {
        channel_id: None,
        direct_kwant_id: None,
        sender_role: "kwant".into(),
        sender_id: bot(env, &env.b).await.name,
        text: text.into(),
        reasoning_content: None,
        tool_calls: None,
        tokens_used: 0,
    };
    env.state.db.insert_message_with(&reply, &MessageExtra { thread_id: Some(d.thread_id.clone()), meta: None }).await.unwrap();
    assert!(env.state.db.finish_delegation(&d.id, "completed", None, None).await.unwrap());
}

/// The lead's one turn on the results of the hand-offs whose titles hold `marker`.
async fn lead_heard_once(env: &Env, marker: &str) -> String {
    let heard = || {
        let mut turns = invocations_with(marker);
        turns.retain(|p| p.contains("finished the task you delegated") || p.contains("tasks you delegated have ended"));
        turns
    };
    wait_for("the lead's turn with the results", || async { !heard().is_empty() }).await;
    wait_for("every turn to end", || async { env.state.turns.active_turns().is_empty() }).await;
    let mut turns = heard();
    assert_eq!(turns.len(), 1, "the lead hears them once: {turns:?}");
    turns.remove(0)
}

#[tokio::test]
async fn a_waiting_hand_off_still_waits_after_a_restart() {
    let env = setup().await;
    let first = save(&env, saved(&env, "Keepsplace numbers", "Get the numbers REPLYTAG:kpnumbers")).await;
    refuse_later_link(&env, "after_delegation_id").await;
    let mut req = request(&env, "Keepsplace report", "Write the report REPLYTAG:kpreport").await;
    req.after = Some(first.id.clone());
    let second = delegation::start(&env.state, req).await.unwrap();

    delegation::interrupt_open(&env.state).await;
    completed(&env, &first).await;
    completed(&env, &second).await;

    let run = only_run("Keepsplace report");
    assert!(run.contains(WAITED) && run.contains("answer kpnumbers"), "it starts with the result it waited for: {run}");
    assert!(!run.contains("kwnt restarted while"), "it never ran before: {run}");
    only_run("Keepsplace numbers");
}

#[tokio::test]
async fn a_hand_off_passed_on_by_a_result_is_reported_with_it() {
    let env = setup().await;
    let source = save(&env, NewDelegation { continue_lead: true, ..saved(&env, "Passedon plan", "Make the plan") }).await;
    end_with(&env, &source, "The plan has three steps.").await;
    refuse_later_link(&env, "relayed_from_delegation_id").await;
    let mut req = request(&env, "Passedon build", "Build it REPLYTAG:pobuild").await;
    req.continue_lead = true;
    req.relayed_from = Some(source.id.clone());
    let next = delegation::start(&env.state, req).await.unwrap();

    completed(&env, &next).await;
    let heard = lead_heard_once(&env, "Passedon").await;
    assert!(heard.contains("The plan has three steps.") && heard.contains("answer pobuild"), "both results in one turn: {heard}");
}

#[tokio::test]
async fn hand_offs_of_one_lead_turn_are_reported_together() {
    let env = setup().await;
    let first = save(&env, NewDelegation { continue_lead: true, ..saved(&env, "Oneturn text", "Write the text") }).await;
    env.state.db.set_delegation_lead_turn(&first.id, "oneturn-turn").await.unwrap();
    end_with(&env, &first, "The text is ready.").await;
    refuse_later_link(&env, "lead_turn_id").await;
    let mut req = request(&env, "Oneturn picture", "Draw the picture REPLYTAG:otpicture").await;
    req.continue_lead = true;
    req.lead_turn = Some("oneturn-turn".into());
    let second = delegation::start(&env.state, req).await.unwrap();

    completed(&env, &second).await;
    let heard = lead_heard_once(&env, "Oneturn").await;
    assert!(heard.contains("The text is ready.") && heard.contains("answer otpicture"), "both results in one turn: {heard}");
}

#[tokio::test]
async fn every_link_is_saved_with_the_hand_off() {
    let env = setup().await;
    let first = save(&env, saved(&env, "Alllinks first", "First")).await;
    for column in ["after_delegation_id", "relayed_from_delegation_id", "lead_turn_id"] {
        refuse_later_link(&env, column).await;
    }
    let mut req = request(&env, "Alllinks second", "Second").await;
    req.after = Some(first.id.clone());
    req.relayed_from = Some(first.id.clone());
    req.lead_turn = Some("alllinks-turn".into());
    let second = delegation::start(&env.state, req).await.unwrap();

    for d in [&second, &stored(&env, &second.id).await] {
        assert_eq!(d.after_delegation_id.as_ref(), Some(&first.id));
        assert_eq!(d.relayed_from_delegation_id.as_ref(), Some(&first.id));
        assert_eq!(d.lead_turn_id.as_deref(), Some("alllinks-turn"));
        assert_eq!(d.status, "queued");
    }
}

#[tokio::test]
async fn a_hand_off_that_cant_be_saved_leaves_nothing_behind() {
    let env = setup().await;
    let first = save(&env, saved(&env, "Notsaved first", "First")).await;
    run_sql(&env, "CREATE TRIGGER refuse_new BEFORE INSERT ON delegations BEGIN SELECT RAISE(ABORT, 'disk full'); END").await;
    let threads = env.state.db.list_threads(&env.b, true, 50).await.unwrap().len();
    let lines = messages(&env, &env.a).await.len();
    let mut req = request(&env, "Notsaved second", "Second").await;
    req.after = Some(first.id.clone());

    let err = delegation::start(&env.state, req).await.unwrap_err();
    assert_eq!(err, (StatusCode::INTERNAL_SERVER_ERROR, "database error".to_string()));
    let left = env.state.db.list_delegations(None, None, 50).await.unwrap();
    assert_eq!(left.iter().map(|d| &d.id).collect::<Vec<_>>(), [&first.id], "no half hand-off");
    assert_eq!(env.state.db.list_threads(&env.b, true, 50).await.unwrap().len(), threads, "and no thread for it");
    assert_eq!(messages(&env, &env.a).await.len(), lines, "the chat doesn't say it was handed on");
}

/// late-hand-off-check-waits-for-the-database: an error while reading what it should wait for was
/// taken for "nothing to wait for", so it ran at once without the result.
#[tokio::test]
async fn a_hand_off_whose_wait_cant_be_read_isnt_started() {
    let env = setup().await;
    let first = save(&env, saved(&env, "Unread numbers", "Get the numbers REPLYTAG:urnumbers")).await;
    // Not text, so reading the row is an error
    run_sql(&env, &format!("UPDATE delegations SET error = x'ff' WHERE id = '{}'", first.id)).await;
    assert!(env.state.db.get_delegation(&first.id).await.is_err(), "what it waits for can't be read");
    assert_eq!(env.state.db.count_open_delegations(&env.a).await.unwrap(), 1, "the check before it still works");
    let threads = env.state.db.list_threads(&env.b, true, 50).await.unwrap().len();
    let lines = messages(&env, &env.a).await.len();
    let mut req = request(&env, "Unread report", "Write the report REPLYTAG:urreport").await;
    req.after = Some(first.id.clone());

    let err = delegation::start(&env.state, req).await.unwrap_err();
    assert_eq!(err, (StatusCode::INTERNAL_SERVER_ERROR, "database error".to_string()));
    assert_eq!(env.state.db.list_threads(&env.b, true, 50).await.unwrap().len(), threads, "no thread for it");
    assert_eq!(messages(&env, &env.a).await.len(), lines, "the chat doesn't say it was handed on");
    assert!(env.state.turns.active_turns().is_empty(), "bot B has no turn");
    run_sql(&env, "UPDATE delegations SET error = NULL").await;
    let left = env.state.db.list_delegations(None, None, 50).await.unwrap();
    assert_eq!(left.iter().map(|d| &d.id).collect::<Vec<_>>(), [&first.id], "no half hand-off");

    // The same request again, now that the row can be read: it waits, then runs once with the result
    let mut req = request(&env, "Unread report", "Write the report REPLYTAG:urreport").await;
    req.after = Some(first.id.clone());
    let second = delegation::start(&env.state, req).await.unwrap();
    assert_eq!((second.status.as_str(), &second.after_delegation_id), ("queued", &Some(first.id.clone())));
    delegation::interrupt_open(&env.state).await;
    completed(&env, &second).await;
    let run = only_run("Unread report");
    assert!(run.contains(WAITED) && run.contains("answer urnumbers"), "it starts with the result it waited for: {run}");
}

#[tokio::test]
async fn a_hand_off_that_waits_for_nothing_restarts_once() {
    let env = setup().await;
    let d = save(&env, saved(&env, "Nowait task", "Do it REPLYTAG:nwtask")).await;
    assert_eq!((&d.after_delegation_id, &d.relayed_from_delegation_id, &d.lead_turn_id), (&None, &None, &None));

    delegation::interrupt_open(&env.state).await;
    completed(&env, &d).await;
    let run = only_run("Nowait task");
    assert!(run.contains("kwnt restarted while") && !run.contains(WAITED), "{run}");
    delegation::interrupt_open(&env.state).await;
    let retries = messages(&env, &env.a).await.iter().filter(|m| m.text.contains("retrying it once now")).count();
    assert_eq!(retries, 1, "the chat says so once");
    only_run("Nowait task");
}

#[tokio::test]
async fn waiting_for_an_ended_or_a_foreign_hand_off_is_ignored() {
    let env = setup().await;
    let ended = save(&env, saved(&env, "Ignored ended", "Ended")).await;
    end_with(&env, &ended, "Done long ago.").await;
    let other_lead = save(
        &env,
        NewDelegation {
            lead_kwant_id: env.b.clone(),
            specialist_kwant_id: env.a.clone(),
            origin_kwant_id: Some(env.b.clone()),
            ..saved(&env, "Ignored other lead", "Theirs")
        },
    )
    .await;
    // The same lead, from a thread of its own instead of its direct chat
    let other_chat = save(
        &env,
        NewDelegation {
            origin_kwant_id: None,
            origin_thread_id: Some(other_lead.thread_id.clone()),
            ..saved(&env, "Ignored other chat", "Elsewhere")
        },
    )
    .await;

    for (after, title) in [(&ended, "Goes on past ended"), (&other_lead, "Goes on past lead"), (&other_chat, "Goes on past chat")] {
        let mut req = request(&env, title, &format!("{title} REPLYTAG:igdone")).await;
        req.after = Some(after.id.clone());
        let d = delegation::start(&env.state, req).await.unwrap();
        assert_eq!(d.after_delegation_id, None, "{title}");
        completed(&env, &d).await;
        assert!(!only_run(title).contains(WAITED), "{title}");
    }
}

#[tokio::test]
async fn a_chain_of_three_keeps_its_order_over_a_restart() {
    let env = setup().await;
    let first = save(&env, saved(&env, "Chained one", "One REPLYTAG:chone")).await;
    let mut req = request(&env, "Chained two", "Two REPLYTAG:chtwo").await;
    req.after = Some(first.id.clone());
    let second = delegation::start(&env.state, req).await.unwrap();
    let mut req = request(&env, "Chained three", "Three REPLYTAG:chthree").await;
    req.after = Some(second.id.clone());
    let third = delegation::start(&env.state, req).await.unwrap();

    delegation::interrupt_open(&env.state).await;
    completed(&env, &third).await;
    assert!(!only_run("Chained one").contains(WAITED));
    let (two, three) = (only_run("Chained two"), only_run("Chained three"));
    assert!(two.contains(WAITED) && two.contains("answer chone"), "{two}");
    assert!(three.contains(WAITED) && three.contains("answer chtwo"), "{three}");
}

/// What it waits for ends in the very moment it is saved: it still runs, once, and doesn't stay
/// waiting for something that is over.
#[tokio::test]
async fn one_whose_wait_ends_as_it_is_saved_still_runs() {
    let env = setup().await;
    let first = save(&env, saved(&env, "Justended first", "First")).await;
    let sql = format!(
        "CREATE TRIGGER ends_first AFTER INSERT ON delegations WHEN NEW.title = 'Justended second' \
         BEGIN UPDATE delegations SET status = 'completed', ended_at = '{}' WHERE id = '{}'; END",
        chrono::Utc::now().to_rfc3339(),
        first.id
    );
    run_sql(&env, &sql).await;
    let mut req = request(&env, "Justended second", "Second REPLYTAG:jesecond").await;
    req.after = Some(first.id.clone());
    let second = delegation::start(&env.state, req).await.unwrap();

    completed(&env, &second).await;
    assert_eq!(stored(&env, &second.id).await.after_delegation_id, None);
    only_run("Justended second");
}
