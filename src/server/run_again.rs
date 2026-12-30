//! Whether kwant may start a failed routine run again by itself (AutoFix's `routine` retry), or run
//! the turn of a routine, a hand-off or a board task again inside its run (after a look at a busy
//! browser, [`super::busy_retry::unwatched`]).
//!
//! The rule: only when every step of the run just read something. Each turn that works for the run
//! (its first, its busy retries, its continuations and a held reply's second go) notes its first
//! step that isn't known to only read, with the run (`routine_runs.acted`), as the step starts, so
//! the note is there however the turn ends: an error, a dead model, a Stop, or a kwant that went
//! away. AutoFix reads it before it plans anything (`missions::autofix`), and so does the notice
//! about the failure (`scheduler`).
//!
//! What only reads is decided by [`only_reads`]. It fails closed: a name kwant doesn't know, or a
//! command it didn't see whole, counts as a step that did something. A step that never ran doesn't
//! count ([`super::activity::TurnActivity::never_ran`]), nor does one the browser was too busy to take
//! ([`RunSteps::ended`]).

use super::busy_retry::Step as BusyStep;
use super::AppState;
use crate::db::Database;
use crate::drivers::events::RuntimeEvent;
use serde_json::Value;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex};

/// What the person reads first about a run that isn't started again because of its steps: in the
/// notice, in Needs you and in the run's history. What to check fits a phone's 160 characters.
pub const CHECK_FIRST: &str =
    "It may have sent, posted, paid for or changed something before it failed. Check what it did before you run it again.";

/// AutoFix's reason for leaving a run alone whose engine would only say the same again.
pub const SAME_AGAIN: &str = "not_retryable: running it again would end the same way";

/// The start of AutoFix's reason for leaving such a run alone.
pub const NOT_AGAIN: &str = "not_retryable: a step of this run may have changed something, so check that first";

/// `why` without its sentences that say to try again: here the person checks first. One that says
/// nothing else stays whole.
pub fn without_try_again(why: &str) -> String {
    let (mut kept, mut rest) = (String::new(), why);
    while !rest.is_empty() {
        // A sentence ends at its line's end, or at a mark with a space after it ("0.12" has none)
        let ends = |(i, c): (usize, char)| {
            let after = &rest[i + c.len_utf8()..];
            (c == '\n' || matches!(c, '.' | '!' | '?') && after.starts_with(char::is_whitespace)).then(|| rest.len() - after.len())
        };
        let (sentence, after) = rest.split_at(rest.char_indices().find_map(ends).unwrap_or(rest.len()));
        if !sentence.to_lowercase().contains("try again") {
            kept.push_str(sentence);
        }
        rest = after;
    }
    let kept = if kept.trim().is_empty() { why } else { &kept };
    kept.trim().to_string()
}

/// [`CHECK_FIRST`], then why the run failed ([`without_try_again`]).
pub fn check_first(why: Option<&str>) -> String {
    match why.map(without_try_again).filter(|w| !w.is_empty()) {
        Some(why) => format!("{CHECK_FIRST} Why it failed: {why}"),
        None => CHECK_FIRST.to_string(),
    }
}

/// The reason in a text [`check_first`] made; `None` for any other text.
pub fn reason_in(text: &str) -> Option<&str> {
    text.strip_prefix(CHECK_FIRST)?.strip_prefix(" Why it failed: ")
}

/// Reading tools past [`super::restart_resume::reads_by_name`]: kwant's own page fetch (a plain GET, as
/// Claude's `WebFetch`), a look at the bot browser's page, and Codex's plan.
const ALSO_READ: &[&str] = &["web_fetch", "browser_page", "browser_read", "todo_list"];

/// Looks at a browser's page and waits for it, by the whole name (after `agent_`): a word such as
/// "snapshot" elsewhere may be a server's copy that costs money (`snapshot-droplet`).
const PAGE_LOOKS: &[&str] = &[
    "browser_snapshot", "browser_screenshot", "browser_take_screenshot", "take_screenshot", "screenshot", "browser_tab_list",
    "wait_for", "browser_wait_for", "browser_wait_for_text", "browser_wait_for_selector", "browser_wait_for_load", "browser_wait_for_url",
];

/// Words in a tool's name that say it does more than read, whatever the name starts with
/// (`get_or_create_page`, `find_and_replace`).
const DOING_WORDS: &[&str] = &[
    "and", "or", "send", "create", "add", "insert", "write", "set", "update", "edit", "replace", "delete", "remove", "archive",
    "mark", "move", "publish", "submit", "upload", "pay", "buy", "run", "execute", "start", "cancel",
    "restore", "rollback", "share", "click", "press", "approve", "unsubscribe",
];

/// Whether a step is known to only read: by its tool's name, or for a shell step by its command,
/// judged inside `folder`, where the bot's commands run.
pub fn only_reads(name: &str, args: &Value, folder: Option<&Path>) -> bool {
    if let Some(command) = shell_command(name, args) {
        return folder.is_some_and(|f| crate::mcp::shell_risk::reads_only(command, f));
    }
    let tool = name.rsplit("__").next().unwrap_or(name);
    if super::missions::checkpoints::NO_EFFECT_TOOLS.contains(&name)
        || ALSO_READ.contains(&tool)
        || super::continuity::READ_ONLY_SELF_TOOLS.contains(&tool)
    {
        return true;
    }
    let lower = tool.to_ascii_lowercase();
    let looks = PAGE_LOOKS.contains(&lower.strip_prefix("agent_").unwrap_or(&lower));
    (looks || super::restart_resume::reads_by_name(name)) && !lower.split(|c: char| !c.is_ascii_alphanumeric()).any(|w| DOING_WORDS.contains(&w))
}

/// The whole command of a step of the engine's own shell (Claude's `Bash`, Codex's
/// `command_execution`, kwant's `execute_shell`). `None` for any other tool, and for a command that
/// came cut short (then its arguments are plain text).
fn shell_command<'a>(name: &str, args: &'a Value) -> Option<&'a str> {
    if !matches!(name, "Bash" | "command_execution" | "execute_shell") {
        return None;
    }
    let command = args["command"].as_str()?;
    if name != "command_execution" {
        return Some(command);
    }
    // Codex prints `/bin/bash -lc 'git status'`. Anything but one plain quoted text stays as it is,
    // and `reads_only` doesn't take a shell for a read
    let script = ["/bin/bash -lc ", "bash -lc ", "/bin/zsh -lc ", "zsh -lc "].iter().find_map(|p| command.strip_prefix(p));
    let plain = script.and_then(|s| s.strip_prefix('\'')?.strip_suffix('\'')).filter(|s| !s.contains('\''));
    Some(plain.unwrap_or(command))
}

/// Runs whose note couldn't be saved (a full disk): kept here, so they aren't started again either.
static UNSAVED: LazyLock<Mutex<HashSet<String>>> = LazyLock::new(Default::default);

fn unsaved() -> std::sync::MutexGuard<'static, HashSet<String>> {
    UNSAVED.lock().unwrap_or_else(|e| e.into_inner())
}

/// Runs whose turn ended on an error that asking again won't change
/// ([`crate::drivers::TurnOutput::ends_the_same`]), until AutoFix has decided about them.
static SAME: LazyLock<Mutex<HashSet<String>>> = LazyLock::new(Default::default);

fn same() -> std::sync::MutexGuard<'static, HashSet<String>> {
    SAME.lock().unwrap_or_else(|e| e.into_inner())
}

/// Run `run_id` would end the same way if it were started again.
pub fn ends_the_same(run_id: &str) {
    same().insert(run_id.to_string());
}

/// Why kwant doesn't start run `run_id` again by itself, as AutoFix's reason; `None` when it may.
pub async fn left_alone(state: &AppState, run_id: &str) -> Option<&'static str> {
    if acted(state, run_id).await {
        return Some(NOT_AGAIN);
    }
    same().contains(run_id).then_some(SAME_AGAIN)
}

/// AutoFix has decided about the run: what was kept in memory for that goes.
pub(super) fn decided(run_id: &str) {
    same().remove(run_id);
}

/// Notes with run `run_id` that `step` of turn `by` did something. The first note stays.
async fn note(db: &Database, run_id: &str, by: &str, step: &str) {
    if let Err(e) = db.note_run_acted(run_id, &mark(by, step)).await {
        tracing::warn!(error = %e, run_id, "could not note a routine run's step");
        unsaved().insert(run_id.to_string());
    }
}

fn mark(by: &str, step: &str) -> String {
    format!("{by} {step}")
}

/// Notes that the run's reply handed work to teammates: that has gone out as well.
pub(super) async fn handed_on(state: &AppState, run_id: &str) {
    note(&state.db, run_id, "reply", "hand-off").await;
}

/// Whether a step of the run may have done something. Yes too when that can't be read.
pub async fn acted(state: &AppState, run_id: &str) -> bool {
    unsaved().contains(run_id) || state.db.run_acted(run_id).await.unwrap_or(true)
}

/// Watches the steps of one turn that nobody watches: a routine run's, a hand-off's or a board task's.
pub(super) struct RunSteps {
    /// The routine run it works for, if any: the note is saved with that.
    run_id: Option<String>,
    turn_id: String,
    folder: Option<PathBuf>,
    /// This turn's steps that count, oldest first.
    did: Vec<Did>,
}

struct Did {
    /// The engine's id for the call.
    id: String,
    tool: String,
    /// Its tool and arguments as a browser call has them.
    call: BusyStep,
    failed: bool,
}

impl Did {
    fn new(id: String, tool: &str, args: &Value) -> Self {
        let call = BusyStep::of(tool.rsplit("__").next().unwrap_or(tool), args);
        Self { id, tool: tool.to_string(), call, failed: false }
    }
}

impl RunSteps {
    pub(super) fn new(run_id: Option<&str>, turn_id: &str, folder: Option<&Path>) -> Self {
        Self {
            run_id: run_id.map(str::to_string),
            turn_id: turn_id.to_string(),
            folder: crate::mcp::builtin_tools::canonical_folder(folder),
            did: Vec::new(),
        }
    }

    /// Takes an event of the turn, after `activity` has: a step that starts is noted with the run,
    /// and one that turned out not to run is taken back. One of a kind kwant doesn't know stays.
    pub(super) async fn saw(&mut self, db: &Database, activity: &super::activity::TurnActivity, event: &RuntimeEvent) {
        let before = self.first();
        match event.unscoped() {
            RuntimeEvent::ToolCallPending { id, name, args } if !only_reads(name, args, self.folder.as_deref()) => {
                self.did.push(Did::new(id.clone(), name, args));
            }
            RuntimeEvent::UnknownStep { kind } => self.did.push(Did::new(format!("unknown {kind}"), kind, &Value::Null)),
            RuntimeEvent::ToolCallCompleted { id, .. } if self.did.iter().any(|d| &d.id == id) && activity.never_ran(id) => {
                self.did.retain(|d| &d.id != id);
            }
            RuntimeEvent::ToolCallCompleted { id, result } => {
                self.did.iter_mut().filter(|d| &d.id == id).for_each(|d| d.failed = result["status"] == "error");
                return;
            }
            _ => return,
        }
        self.save(db, before).await;
    }

    /// The turn got through. Takes back the calls the browser was too busy to take
    /// ([`super::busy_retry::never_happened`]), each once and only one the engine saw fail too, and
    /// says whether any other step counts.
    pub(super) async fn ended(&mut self, db: &Database) -> bool {
        let before = self.first();
        for step in super::busy_retry::never_happened(&self.turn_id) {
            let same = |d: &Did| d.failed && d.call.tool == step.tool && d.call.args == step.args;
            if let Some(i) = self.did.iter().rposition(same) {
                self.did.remove(i);
            }
        }
        self.save(db, before).await;
        !self.did.is_empty()
    }

    fn first(&self) -> Option<(String, String)> {
        self.did.first().map(|d| (d.id.clone(), d.tool.clone()))
    }

    /// Saves this turn's first step with the routine's run, when it isn't `before` any more.
    async fn save(&self, db: &Database, before: Option<(String, String)>) {
        let now = self.first();
        let Some(run_id) = self.run_id.as_deref().filter(|_| before != now) else { return };
        if let Some((_, tool)) = before {
            if let Err(e) = db.forget_run_acted(run_id, &mark(&self.turn_id, &tool)).await {
                tracing::warn!(error = %e, run_id, "could not take back a routine run's step");
            }
        }
        if let Some((_, tool)) = now {
            note(db, run_id, &self.turn_id, &tool).await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn reads(name: &str) -> bool {
        only_reads(name, &json!({}), None)
    }

    #[test]
    fn lookups_searches_and_page_reads_only_read() {
        for name in [
            "Read", "Grep", "WebSearch", "WebFetch", "ToolSearch", "TodoWrite", "TaskCreate", "web_search", "web_fetch", "todo_list",
            "mcp__kwnt_tools__memory_search", "mcp__kwnt_tools__browser_page", "mcp__gmail__get_message", "mcp__gmail__search_emails",
            "mcp__calendar__list_events", "mcp__x__browser_snapshot",
            "mcp__browser__agent_browser_snapshot", "mcp__browser__agent_browser_get_text", "mcp__browser__agent_browser_tab_list",
            "mcp__browser__agent_browser_wait_for_text", "mcp__playwright__browser_take_screenshot", "mcp__playwright__browser_wait_for",
            "mcp__gmail__read_email", "mcp__db__list_snapshots",
        ] {
            assert!(reads(name), "{name}");
        }
    }

    #[test]
    fn a_step_that_may_do_something_or_that_kwant_does_not_know_does_not_count_as_reading() {
        for name in [
            "tool", "", "Write", "Edit", "Task", "Skill", "use_tool", "file_change", "echo", "mcp__gmail__send_email",
            "mcp__composio__COMPOSIO_MULTI_EXECUTE_TOOL", "mcp__kwnt_tools__delegate", "mcp__kwnt_tools__browser_open",
            "mcp__notion__get_or_create_page", "mcp__docs__find_and_replace", "mcp__chat__send_and_wait_for_reply",
            "mcp__cloud__snapshot-droplet", "mcp__cloud__snapshot-droplets-tag", "mcp__cloud__take_snapshot", "mcp__db__restore_snapshot",
            "mcp__vm__rollback_snapshot", "mcp__x__post_screenshot", "mcp__x__screenshot_to_slack", "mcp__x__submit_form_wait_for",
            "mcp__x__click_wait_for_navigation", "mcp__browser__agent_browser_wait_for_download", "mcp__x__view_and_approve",
        ] {
            assert!(!reads(name), "{name}");
        }
    }

    #[test]
    fn a_shell_step_reads_only_when_its_whole_command_was_seen_and_only_reads() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().canonicalize().unwrap();
        std::fs::write(folder.join("notes.md"), "x").unwrap();
        let shell = |name: &str, args: Value| only_reads(name, &args, Some(&folder));
        assert!(shell("Bash", json!({"command": "cat notes.md | head -5"})));
        assert!(shell("execute_shell", json!({"command": "git log --oneline -5"})));
        assert!(shell("command_execution", json!({"command": "/bin/bash -lc 'cat notes.md'"})));
        for command in ["./report.sh", "cat notes.md > copy.md", "cat notes.md\nrm notes.md", "curl https://example.com", "cat notes.md && npm test"] {
            assert!(!shell("Bash", json!({"command": command})), "{command}");
            assert!(!shell("command_execution", json!({"command": format!("/bin/bash -lc '{command}'")})), "{command}");
        }
        // Cut short, missing, or two texts in one
        assert!(!shell("Bash", json!("{\"command\":\"cat notes.md")));
        assert!(!shell("Bash", json!({})));
        assert!(!shell("command_execution", json!({"command": "bash -lc 'cat notes.md' 'x'"})));
        // Another server's shell runs somewhere kwant can't judge, and so does one with no folder
        assert!(!shell("mcp__box__bash", json!({"command": "cat notes.md"})));
        assert!(!only_reads("Bash", &json!({"command": "cat notes.md"}), None));
    }

    /// A run in a database of its own, a turn's activity, and that turn's steps.
    async fn turn(dir: &Path, name: &str) -> (Database, String, std::sync::Arc<crate::server::activity::TurnActivity>, RunSteps) {
        let db = Database::init(dir).await.unwrap();
        let run = db.start_routine_run("r1", "manual", "running", None).await.unwrap().id;
        let (tx, _) = tokio::sync::broadcast::channel(64);
        let tag = crate::drivers::events::TurnTag { turn_id: name.into(), kwant_id: "k".into(), context_id: "c".into(), thread_id: None };
        let steps = RunSteps::new(Some(&run), name, Some(dir));
        (db, run, crate::server::activity::TurnActivity::start(tx, tag), steps)
    }

    #[tokio::test]
    async fn a_step_whose_card_got_a_no_or_no_answer_does_not_count() {
        for (how, counts) in [("declined", false), ("stopped", false), ("ok", true)] {
            let dir = tempfile::tempdir().unwrap();
            let name = format!("run-again-card-{how}");
            let (db, run, activity, mut steps) = turn(dir.path(), &name).await;
            let call = |id: &str| RuntimeEvent::ToolCallPending { id: id.into(), name: "Bash".into(), args: json!({"command": "./report.sh"}) };
            let refused = |id: &str| RuntimeEvent::ToolCallCompleted { id: id.into(), result: json!({"status": "error", "error": crate::mcp::DENIED_TEXT}) };
            let start = call("c1");
            activity.relay(&start);
            steps.saw(&db, &activity, &start).await;
            assert!(db.run_acted(&run).await.unwrap(), "{how}: noted as it starts");
            crate::server::activity::approval_waiting(&name, "ticket", "Bash");
            crate::server::activity::approval_settled(&name, "ticket", how);
            let end = refused("c1");
            activity.relay(&end);
            steps.saw(&db, &activity, &end).await;
            assert_eq!(db.run_acted(&run).await.unwrap(), counts, "{how}");
            // A second one that ran counts, and one with no card of its own does too
            let second = call("c2");
            activity.relay(&second);
            steps.saw(&db, &activity, &second).await;
            let end = refused("c2");
            activity.relay(&end);
            steps.saw(&db, &activity, &end).await;
            assert!(db.run_acted(&run).await.unwrap(), "{how}: the second one");
        }
    }

    /// From Codex's own line to the note with the run.
    #[tokio::test]
    async fn a_codex_step_of_a_kind_kwant_does_not_know_is_noted_with_the_run() {
        let item = |kind: &str, item: Value| json!({"type": kind, "item": item}).to_string();
        let helper = json!({"id": "i1", "type": "collab_tool_call", "tool": "spawn_agent", "status": "in_progress"});
        for (lines, counts) in [
            (vec![item("item.started", helper.clone())], true),
            (vec![item("item.completed", helper)], true),
            (vec![item("item.started", json!({"type": "mcp_tool_call", "server": "x", "tool": "get_it"}))], true),
            (
                vec![
                    item("item.completed", json!({"id": "i1", "type": "reasoning", "text": "hm"})),
                    item("item.completed", json!({"id": "i2", "type": "web_search", "query": "news"})),
                    item("item.completed", json!({"id": "i3", "type": "agent_message", "text": "hi"})),
                ],
                false,
            ),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let (db, run, activity, mut steps) = turn(dir.path(), "run-again-codex").await;
            let mut codex = crate::drivers::codex_json::CodexStream::default();
            for event in lines.iter().flat_map(|l| codex.line(l)) {
                steps.saw(&db, &activity, &event).await;
            }
            assert_eq!(db.run_acted(&run).await.unwrap(), counts, "{lines:?}");
        }
    }

    /// The engine reports the look the browser was too busy for as a call that failed.
    #[tokio::test]
    async fn a_call_the_busy_browser_never_took_does_not_count() {
        let look = json!({"action": "scroll"});
        let tool = "mcp__kwnt_tools__browser_act";
        // Each call: its tool, its arguments and how the engine saw it end
        type Calls<'a> = &'a [(&'a str, &'a Value, &'a str)];
        let cases: [(&str, Calls, usize, bool); 6] = [
            ("the look alone", &[(tool, &look, "error")], 1, false),
            ("tried twice", &[(tool, &look, "error"), (tool, &look, "error")], 2, false),
            ("one of two failed another way", &[(tool, &look, "error"), (tool, &look, "error")], 1, true),
            ("the same step went through before", &[(tool, &look, "ok"), (tool, &look, "error")], 1, true),
            ("after a script", &[("Bash", &json!({"command": "./report.sh"}), "ok"), (tool, &look, "error")], 1, true),
            ("after a read", &[("WebSearch", &json!({"query": "news"}), "ok"), (tool, &look, "error")], 1, false),
        ];
        for (i, (what, calls, busy, counts)) in cases.into_iter().enumerate() {
            let dir = tempfile::tempdir().unwrap();
            let name = format!("run-again-busy-{i}");
            let (db, run, activity, mut steps) = turn(dir.path(), &name).await;
            // A hand-off's turn: the same steps, with no run to save them with
            let mut unsaved = RunSteps::new(None, &name, Some(dir.path()));
            for (n, (tool, args, status)) in calls.iter().enumerate() {
                let id = format!("c{n}");
                let start = RuntimeEvent::ToolCallPending { id: id.clone(), name: tool.to_string(), args: (*args).clone() };
                let end = RuntimeEvent::ToolCallCompleted { id, result: json!({"status": status}) };
                for event in [start, end] {
                    activity.relay(&event);
                    steps.saw(&db, &activity, &event).await;
                    unsaved.saw(&db, &activity, &event).await;
                }
            }
            for _ in 0..busy {
                crate::server::busy_retry::note(&name, "browser_act", &look, true);
            }
            assert_eq!(steps.ended(&db).await, counts, "{what}");
            assert_eq!(unsaved.ended(&db).await, counts, "{what}, not saved");
            assert_eq!(db.run_acted(&run).await.unwrap(), counts, "{what}, with the run");
            crate::server::busy_retry::take(&name);
        }
    }

    #[test]
    fn a_reason_is_read_only_from_a_text_that_says_to_check_first() {
        assert_eq!(reason_in(&check_first(Some("it died"))), Some("it died"));
        for other in [CHECK_FIRST, "it died", "Why it failed: it died"] {
            assert_eq!(reason_in(other), None, "{other}");
        }
    }

    #[tokio::test]
    async fn only_the_turn_that_noted_a_step_takes_it_back() {
        let dir = tempfile::tempdir().unwrap();
        let (db, run, ..) = turn(dir.path(), "run-again-turns").await;
        note(&db, &run, "turn-1", "Bash").await;
        note(&db, &run, "turn-2", "Bash").await;
        db.forget_run_acted(&run, &mark("turn-2", "Bash")).await.unwrap();
        assert!(db.run_acted(&run).await.unwrap());
        db.forget_run_acted(&run, &mark("turn-1", "Bash")).await.unwrap();
        assert!(!db.run_acted(&run).await.unwrap());
    }

    #[test]
    fn what_to_check_comes_first_and_fits_a_phone() {
        assert!(CHECK_FIRST.chars().count() < 160);
        assert_eq!(check_first(Some(" it died ")), format!("{CHECK_FIRST} Why it failed: it died"));
        assert_eq!(check_first(None), CHECK_FIRST);
    }

    #[test]
    fn a_reason_beside_what_to_check_doesnt_say_to_try_again() {
        for (why, said) in [
            ("its model stopped without an answer. Try again, or switch its model.", "its model stopped without an answer."),
            ("529 Overloaded. This is usually temporary — try again in a moment.", "529 Overloaded."),
            ("Try again later.\nThe disk is full", "The disk is full"),
            ("claude 2.1 died! Please TRY AGAIN. It said: no", "claude 2.1 died! It said: no"),
            (" exit 7: the report wasn't there ", "exit 7: the report wasn't there"),
            ("Please try again.", "Please try again."),
            ("", ""),
        ] {
            assert_eq!(without_try_again(why), said, "{why:?}");
        }
        assert_eq!(
            check_first(Some("its model stopped without an answer. Try again, or switch its model.")),
            "It may have sent, posted, paid for or changed something before it failed. Check what it did before you run it again. \
             Why it failed: its model stopped without an answer."
        );
    }
}
