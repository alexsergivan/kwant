//! waiting-hand-off-keeps-its-place: a hand-off that waits for another one was saved first and
//! linked to it with a second write. When kwnt stopped between the two, or the second one failed,
//! the next start took it for a hand-off that waits for nothing and ran it without the result it
//! should wait for. It is now saved with its links in one write: what it waits for, the hand-off
//! whose result passed it on, and the lead's turn that started it.
//! A SQLite trigger that refuses a later link stands in for the stop.

use crate::common::*;
use axum::http::StatusCode;
use kwnt::db::models::{Kwant, MessageExtra, NewMessage};
use kwnt::db::questions::QuestionPlace;
use kwnt::db::threads::{Delegation, NewDelegation};
use kwnt::server::delegation::{self, Origin, StartRequest};

/// What a task that waited reads before the result it waited for.
pub(crate) const WAITED: &str = "which this task waited for";

/// Runs one statement on the test's database, past kwnt.
pub(crate) async fn run_sql(env: &Env, sql: &str) {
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

pub(crate) async fn bot(env: &Env, id: &str) -> Kwant {
    env.state.db.get_kwant(id).await.unwrap().unwrap()
}

/// A hand-off from bot A to bot B in A's own chat, saved and not started, as a stop leaves it.
pub(crate) fn saved(env: &Env, title: &str, task: &str) -> NewDelegation {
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

pub(crate) async fn save(env: &Env, new: NewDelegation) -> Delegation {
    env.state.db.create_delegation(&new).await.unwrap().1
}

/// The same hand-off as kwnt starts it, linked to nothing.
pub(crate) async fn request(env: &Env, title: &str, task: &str) -> StartRequest {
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

pub(crate) async fn stored(env: &Env, id: &str) -> Delegation {
    env.state.db.get_delegation(id).await.unwrap().unwrap()
}

pub(crate) async fn completed(env: &Env, d: &Delegation) {
    wait_for(&format!("“{}” to complete", d.title), || async { stored(env, &d.id).await.status == "completed" }).await;
}

/// The one prompt the hand-off `title` ran with.
pub(crate) fn only_run(title: &str) -> String {
    let mut runs = invocations_with(&format!("Task: {title}\n"));
    assert_eq!(runs.len(), 1, "“{title}” runs once: {runs:?}");
    runs.remove(0)
}

/// `d` ended with bot B's answer `text`, before anything else starts. Its lead hasn't heard it yet.
pub(crate) async fn end_with(env: &Env, d: &Delegation, text: &str) {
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
pub(crate) async fn lead_heard_once(env: &Env, marker: &str) -> String {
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

// --- ended-wait-is-read-right: what an ended hand-off left can't be read. That isn't "there is none" ---

/// The hand-off `<tag> first`, completed with bot B's answer `reply` (or without a word), and
/// `<tag> second`, still parked behind it: nothing has let it go on yet.
pub(crate) async fn ended_with_one_waiting(env: &Env, tag: &str, reply: Option<&str>) -> (Delegation, Delegation) {
    let first = save(env, saved(env, &format!("{tag} first"), "First")).await;
    let second = parked_behind(env, &first, &format!("{tag} second")).await;
    match reply {
        Some(text) => end_with(env, &first, text).await,
        None => assert!(env.state.db.finish_delegation(&first.id, "completed", None, None).await.unwrap()),
    }
    (first, second)
}

/// The hand-off `title`, parked behind `after`, which is still open.
pub(crate) async fn parked_behind(env: &Env, after: &Delegation, title: &str) -> Delegation {
    let mut req = request(env, title, &format!("Go on with {title} REPLYTAG:ewgoeson")).await;
    req.after = Some(after.id.clone());
    let d = delegation::start(&env.state, req).await.unwrap();
    assert_eq!((d.status.as_str(), &d.after_delegation_id), ("queued", &Some(after.id.clone())), "{title} waits");
    d
}

/// Lets what is parked behind an ended hand-off go on, as a restart does.
pub(crate) async fn go_on(env: &Env) {
    delegation::interrupt_open(&env.state).await;
}

/// `parked` don't move while they are let go on: not started, not ended, and no line in the chat.
async fn stay_parked(env: &Env, parked: &[&Delegation]) {
    let mut before = Vec::new();
    for d in parked {
        before.push(stored(env, &d.id).await);
    }
    let lines = messages(env, &env.a).await.len();
    go_on(env).await;
    for (d, before) in parked.iter().zip(before) {
        assert_eq!(stored(env, &d.id).await, before, "“{}” stays exactly as it was", d.title);
    }
    assert_eq!(messages(env, &env.a).await.len(), lines, "nothing in the chat");
    assert!(env.state.turns.active_turns().is_empty(), "nobody has a turn");
}

/// `d` ran once, with `result` as what it waited for.
pub(crate) async fn ran_with(env: &Env, d: &Delegation, result: &str) {
    completed(env, d).await;
    let run = only_run(&d.title);
    assert!(run.contains(WAITED) && run.contains(result), "it starts with the result it waited for: {run}");
}

#[tokio::test]
async fn a_task_whose_awaited_result_cant_be_read_stays_parked() {
    let env = setup().await;
    let (first, second) = ended_with_one_waiting(&env, "Ewresult", Some("The numbers are 42.")).await;
    run_sql(&env, &format!("UPDATE messages SET reasoning_content = x'ff' WHERE thread_id = '{}'", first.thread_id)).await;
    assert!(env.state.db.list_messages(&first.thread_id, 100).await.is_err(), "the result can't be read");
    stay_parked(&env, &[&second]).await;

    run_sql(&env, &format!("UPDATE messages SET reasoning_content = NULL WHERE thread_id = '{}'", first.thread_id)).await;
    go_on(&env).await;
    ran_with(&env, &second, "The numbers are 42.").await;
}

#[tokio::test]
async fn a_task_stays_parked_when_the_awaited_ones_question_cant_be_read() {
    let env = setup().await;
    let (first, second) = ended_with_one_waiting(&env, "Ewquestion", Some("I asked which region.")).await;
    let place = QuestionPlace { kwant_id: env.b.clone(), thread_id: Some(first.thread_id.clone()), ..Default::default() };
    let question = env.state.db.create_question(&place, "Which region?", &[]).await.unwrap();
    run_sql(&env, &format!("UPDATE questions SET checked = x'ff' WHERE id = '{}'", question.id)).await;
    assert!(env.state.db.list_questions(Some("open"), Some(&first.thread_id), None).await.is_err(), "the question can't be read");
    stay_parked(&env, &[&second]).await;

    // Read again, it is still open: the task waits for the answer, and the chat says so
    run_sql(&env, &format!("UPDATE questions SET checked = NULL WHERE id = '{}'", question.id)).await;
    go_on(&env).await;
    assert_eq!(stored(&env, &second.id).await.after_delegation_id, Some(first.id.clone()), "it waits for the answer");
    let said = messages(&env, &env.a).await.iter().filter(|m| m.text.contains("hasn't started “Ewquestion second”")).count();
    assert_eq!(said, 1, "the chat says what it waits for");
    assert!(env.state.db.close_question(&question.id, "answered", Some("eu")).await.unwrap());
    go_on(&env).await;
    ran_with(&env, &second, "I asked which region.").await;
}

/// The bot in `column` of the waiting hand-off can't be read: the hand-off and the one behind it stay
/// parked (both used to end as failed, "a bot it needed no longer exists"), and both run later.
async fn stays_parked_while_a_bot_cant_be_read(env: &Env, tag: &str, bot: &str) {
    let first = save(env, saved(env, &format!("{tag} first"), "First")).await;
    let second = parked_behind(env, &first, &format!("{tag} second")).await;
    let third = parked_behind(env, &second, &format!("{tag} third")).await;
    end_with(env, &first, "The plan is ready.").await;
    let title = env.state.db.get_kwant(bot).await.unwrap().unwrap().title;
    run_sql(env, &format!("UPDATE kwants SET title = x'ff' WHERE id = '{bot}'")).await;
    assert!(env.state.db.get_kwant(bot).await.is_err(), "the bot can't be read");
    stay_parked(env, &[&second, &third]).await;

    run_sql(env, &format!("UPDATE kwants SET title = '{}' WHERE id = '{bot}'", title.replace('\'', "''"))).await;
    go_on(env).await;
    ran_with(env, &second, "The plan is ready.").await;
    ran_with(env, &third, "answer ewgoeson").await;
}

#[tokio::test]
async fn a_task_whose_teammate_cant_be_read_stays_parked() {
    let env = setup().await;
    let teammate = env.b.clone();
    stays_parked_while_a_bot_cant_be_read(&env, "Ewteammate", &teammate).await;
}

#[tokio::test]
async fn a_task_whose_lead_cant_be_read_stays_parked() {
    let env = setup().await;
    let lead = env.a.clone();
    stays_parked_while_a_bot_cant_be_read(&env, "Ewlead", &lead).await;
}

/// Its row can't be read from the moment it is saved as no longer waiting: it starts all the same (it
/// used to stay behind, neither waiting nor started, until the next restart).
#[tokio::test]
async fn a_task_that_no_longer_waits_starts_even_if_its_row_cant_be_read() {
    let env = setup().await;
    let (_, second) = ended_with_one_waiting(&env, "Ewunparked", Some("The draft is ready.")).await;
    let sql = format!(
        "CREATE TRIGGER garble AFTER UPDATE OF after_delegation_id ON delegations WHEN NEW.id = '{}' AND NEW.after_delegation_id IS NULL \
         BEGIN UPDATE delegations SET error = x'ff' WHERE id = NEW.id; END",
        second.id
    );
    run_sql(&env, &sql).await;
    go_on(&env).await;
    let started = || !invocations_with("Task: Ewunparked second\n").is_empty();
    wait_for("“Ewunparked second” to start", || async { started() }).await;
    // Its end clears `error`, so the row can be read again
    wait_for("“Ewunparked second” to end", || async { env.state.db.get_delegation(&second.id).await.is_ok_and(|d| d.is_some_and(|d| !d.is_open())) }).await;
    ran_with(&env, &second, "The draft is ready.").await;
}

/// Really no message is still no message: the task starts and is told where to look.
#[tokio::test]
async fn a_task_whose_awaited_teammate_wrote_nothing_still_starts() {
    let env = setup().await;
    let (_, second) = ended_with_one_waiting(&env, "Ewsilent", None).await;
    go_on(&env).await;
    ran_with(&env, &second, "(The result is in the chat above.)").await;
}

/// Nothing of a failed hand-off decides anything but its status, so what it left isn't needed: the
/// task that waited for it ends, saying why.
#[tokio::test]
async fn a_task_that_waited_for_a_failed_one_ends_whatever_cant_be_read() {
    let env = setup().await;
    let first = save(&env, saved(&env, "Ewfailed first", "First")).await;
    let second = parked_behind(&env, &first, "Ewfailed second").await;
    let place = QuestionPlace { kwant_id: env.b.clone(), thread_id: Some(first.thread_id.clone()), ..Default::default() };
    env.state.db.create_question(&place, "Which region?", &[]).await.unwrap();
    assert!(env.state.db.finish_delegation(&first.id, "failed", Some("no luck"), None).await.unwrap());
    run_sql(&env, "UPDATE questions SET checked = x'ff'").await;
    go_on(&env).await;
    let second = stored(&env, &second.id).await;
    assert_eq!(second.status, "failed");
    assert!(second.error.as_deref().unwrap_or_default().ends_with("task was failed"), "{:?}", second.error);
}
