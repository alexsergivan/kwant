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
//! A board task (`missions::runner`) has a rule of its own: its run may also have changed files in the
//! task's own folder ([`stays_in_the_task`]), since the next try finds them there. Its first other step
//! is noted with the run's claim (`agent_claims.acted`), in the runner's turn, a chat's, and that of a
//! hand-off or a routine in which the bot took the task, and
//! [`task_acted`] answers for everything that would start the task again.
//!
//! What only reads is decided by [`only_reads`]. It fails closed: a name kwant doesn't know, or a
//! command it didn't see whole, counts as a step that did something. A step that never ran doesn't
//! count ([`super::activity::TurnActivity::never_ran`]), nor does one the browser was too busy to take
//! ([`RunSteps::ended`]).

use super::busy_retry::Step as BusyStep;
use super::AppState;
use crate::db::{Database, DbError};
use crate::drivers::events::RuntimeEvent;
use serde_json::Value;
use std::collections::{HashMap, HashSet};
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

/// kwant's own tools that only write to the board, about the task the bot holds. Not
/// `task_request_check`, which can run a command.
const BOARD_NOTES: &[&str] = &["task_claim", "task_update", "task_attach_evidence"];

/// Whether all a board task's step can have changed is files in `task_folder` or the task's own row
/// on the board. `cwd` is where the bot's commands run. Fails closed, as [`only_reads`] does: a step
/// kwant doesn't know, or a file it can't place, doesn't stay there.
fn stays_in_the_task(name: &str, args: &Value, cwd: Option<&Path>, task_folder: &Path) -> bool {
    use crate::mcp::{builtin_tools::is_inside, is_own_server, shell_risk, split_tool_name};
    if let Some(command) = shell_command(name, args) {
        return cwd.is_some_and(|c| c.starts_with(task_folder) && shell_risk::works_only_inside(command, c));
    }
    let inside = |path: &Value| {
        path.as_str().filter(|p| !p.is_empty()).is_some_and(|p| match cwd {
            _ if Path::new(p).is_absolute() => is_inside(task_folder, p),
            Some(cwd) => !p.starts_with('~') && is_inside(task_folder, &cwd.join(p).to_string_lossy()),
            None => false,
        })
    };
    match name {
        "Write" | "Edit" | "MultiEdit" => inside(&args["file_path"]),
        "NotebookEdit" => inside(&args["notebook_path"]),
        // Codex names every file of a change that has more than one
        "file_change" => inside(&args["path"]) && args["paths"].as_array().is_none_or(|all| all.iter().all(inside)),
        _ => split_tool_name(name).is_some_and(|(server, tool)| is_own_server(server) && BOARD_NOTES.contains(&tool)),
    }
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

/// Bots with a board task's step that couldn't be noted (a full disk), and when (epoch ms): what
/// they had claimed by then isn't started again either.
static UNSAVED_TASKS: LazyLock<Mutex<HashMap<String, i64>>> = LazyLock::new(Default::default);

fn unsaved_tasks() -> std::sync::MutexGuard<'static, HashMap<String, i64>> {
    UNSAVED_TASKS.lock().unwrap_or_else(|e| e.into_inner())
}

/// Whether the latest run of board task `task_id` did something only the person can check, and
/// nobody put the task back since. An error when that can't be read.
pub(super) async fn task_acted(db: &Database, task_id: &str) -> Result<bool, DbError> {
    if db.open_acted(task_id).await? {
        return Ok(true);
    }
    if unsaved_tasks().is_empty() {
        return Ok(false);
    }
    let claim = db.latest_claim(task_id).await?.filter(|c| !c.system);
    Ok(claim.is_some_and(|c| unsaved_tasks().get(&c.kwant_id).is_some_and(|at| c.claimed_at <= *at)))
}

/// Whose turn it is and where, to find the board task it works on.
struct OnBoard {
    kwant_id: String,
    context_id: String,
    since_ms: i64,
    data_dir: PathBuf,
}

/// Watches the steps of one turn. They decide whether a routine run, a hand-off or a board task may be
/// run again by itself; any other turn's lead to nothing.
pub(super) struct RunSteps {
    /// The routine run it works for, if any: the note is saved with that.
    run_id: Option<String>,
    turn_id: String,
    folder: Option<PathBuf>,
    board: Option<OnBoard>,
    /// This turn's steps that don't only read, oldest first.
    did: Vec<Did>,
}

struct Did {
    /// The engine's id for the call.
    id: String,
    tool: String,
    /// Its tool and arguments as a browser call has them.
    call: BusyStep,
    failed: bool,
    /// The run of a board task it is noted with ([`Database::note_claim_acted`]).
    claim: Option<String>,
    /// It changed nothing but the own folder ([`stays_in_the_task`]) of the board task the turn runs
    /// for. A step of a hand-off's or a routine's turn that took a task along counts for those.
    stays: bool,
}

impl OnBoard {
    fn unsaved(&self, e: &DbError) {
        tracing::warn!(error = %e, kwant = %self.kwant_id, "could not note a board task's step");
        unsaved_tasks().insert(self.kwant_id.clone(), chrono::Utc::now().timestamp_millis());
    }
}

impl Did {
    fn new(id: String, tool: &str, args: &Value) -> Self {
        let call = BusyStep::of(tool.rsplit("__").next().unwrap_or(tool), args);
        Self { id, tool: tool.to_string(), call, failed: false, claim: None, stays: false }
    }
}

impl RunSteps {
    pub(super) fn new(run_id: Option<&str>, turn_id: &str, folder: Option<&Path>) -> Self {
        Self {
            run_id: run_id.map(str::to_string),
            turn_id: turn_id.to_string(),
            folder: crate::mcp::builtin_tools::canonical_folder(folder),
            board: None,
            did: Vec::new(),
        }
    }

    /// The turn is `kwant_id`'s in `context_id`, so its steps are also noted with the board task it
    /// works on, if any. `data_dir` is where bots have their folders.
    pub(super) fn on_board(mut self, kwant_id: &str, context_id: &str, data_dir: &Path) -> Self {
        let since_ms = chrono::Utc::now().timestamp_millis();
        self.board = Some(OnBoard { kwant_id: kwant_id.into(), context_id: context_id.into(), since_ms, data_dir: data_dir.into() });
        self
    }

    /// Keeps a step that starts, and notes it with the board task the turn works on. The task is
    /// asked for at each step: a bot can take one in the middle of a chat's turn.
    async fn starts(&mut self, db: &Database, mut did: Did, args: &Value) {
        if let Some(on) = &self.board {
            match db.board_claim(&on.kwant_id, &on.context_id, &self.turn_id, on.since_ms).await {
                Ok(Some(claim)) => {
                    let folder = match db.get_task(&claim.task_id).await {
                        Ok(Some(task)) => super::missions::task_folder_in(db, &on.data_dir, &task).await,
                        _ => None,
                    };
                    let folder = crate::mcp::builtin_tools::canonical_folder(folder.as_deref());
                    let stays = folder.is_some_and(|f| stays_in_the_task(&did.tool, args, self.folder.as_deref(), &f));
                    // The board's own turn: its claim names the chat, one the bot took itself doesn't
                    did.stays = stays && claim.context_id.is_some();
                    if !stays {
                        if let Err(e) = db.note_claim_acted(&claim.id, &mark(&self.turn_id, &did.tool)).await {
                            on.unsaved(&e);
                        }
                        did.claim = Some(claim.id);
                    }
                }
                Ok(None) => {}
                Err(e) => on.unsaved(&e),
            }
        }
        self.did.push(did);
    }

    /// Takes step `i` back from the board task's run too; the next one noted there takes its place.
    async fn take_back(&mut self, db: &Database, i: usize) {
        let gone = self.did.remove(i);
        let Some(claim) = &gone.claim else { return };
        let next = self.did.iter().find(|d| d.claim.as_ref() == Some(claim)).map(|d| mark(&self.turn_id, &d.tool));
        if let Err(e) = db.replace_claim_acted(claim, &mark(&self.turn_id, &gone.tool), next.as_deref()).await {
            tracing::warn!(error = %e, "could not take back a board task's step");
        }
    }

    /// Takes an event of the turn, after `activity` has: a step that starts is noted with the run,
    /// and one that turned out not to run is taken back. One of a kind kwant doesn't know stays.
    pub(super) async fn saw(&mut self, db: &Database, activity: &super::activity::TurnActivity, event: &RuntimeEvent) {
        let before = self.first();
        match event.unscoped() {
            RuntimeEvent::ToolCallPending { id, name, args } if !only_reads(name, args, self.folder.as_deref()) => {
                self.starts(db, Did::new(id.clone(), name, args), args).await;
            }
            RuntimeEvent::UnknownStep { kind } => self.starts(db, Did::new(format!("unknown {kind}"), kind, &Value::Null), &Value::Null).await,
            RuntimeEvent::ToolCallCompleted { id, .. } if self.did.iter().any(|d| &d.id == id) && activity.never_ran(id) => {
                while let Some(i) = self.did.iter().position(|d| &d.id == id) {
                    self.take_back(db, i).await;
                }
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
    /// says whether any other step counts: for a board task's turn, one that left its folder.
    pub(super) async fn ended(&mut self, db: &Database) -> bool {
        let before = self.first();
        for step in super::busy_retry::never_happened(&self.turn_id) {
            let same = |d: &Did| d.failed && d.call.tool == step.tool && d.call.args == step.args;
            if let Some(i) = self.did.iter().rposition(same) {
                self.take_back(db, i).await;
            }
        }
        self.save(db, before).await;
        self.did.iter().any(|d| self.run_id.is_some() || !d.stays)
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

    /// Each engine's own lines for one step, as the turn's events.
    fn claude(tool: &str, input: Value) -> Vec<RuntimeEvent> {
        let line = json!({"type": "assistant", "message": {"content": [{"type": "tool_use", "id": "s1", "name": tool, "input": input}]}});
        crate::drivers::cli::ClaudeStream::default().line(&line.to_string(), std::time::Instant::now())
    }

    fn codex(item: Value) -> Vec<RuntimeEvent> {
        crate::drivers::codex_json::CodexStream::default().line(&json!({"type": "item.completed", "item": item}).to_string())
    }

    fn grok(tool: &str, input: Value) -> Vec<RuntimeEvent> {
        let line = json!({"type": "tool_call", "toolCallId": "s1", "toolName": tool, "rawInput": input, "status": "pending"});
        let events = crate::drivers::grok::StreamParser::default().push(&format!("{line}\n"));
        let step = |e| match e {
            crate::drivers::grok::StreamEvent::ToolStart { id, name, args } => Some(RuntimeEvent::ToolCallPending { id, name, args }),
            _ => None,
        };
        events.into_iter().filter_map(step).collect()
    }

    /// A task of the board that `bot` runs in chat `c`, whose folder is `dir`/work. Returns its id.
    async fn on_the_board(db: &Database, bot: &str, dir: &Path) -> String {
        let task = ready(db, bot, dir).await;
        db.claim_task(&task, bot, None, Some("c"), 60_000, false, "kwant").await.unwrap().unwrap();
        task
    }

    /// A ready task of the board, whose folder is `dir`/work. Returns its id.
    async fn ready(db: &Database, bot: &str, dir: &Path) -> String {
        use crate::db::missions::{NewMission, NewTask};
        let space = crate::db::spaces::SpaceId::default_space();
        std::fs::create_dir_all(dir.join("work")).unwrap();
        let mission = NewMission {
            title: "M".into(),
            status: "active".into(),
            lead_kwant_id: bot.into(),
            workspace_path: dir.join("work").to_string_lossy().into(),
            created_by: "person".into(),
            ..Default::default()
        };
        let mission = db.create_mission(&space, &mission).await.unwrap().id;
        let task = NewTask {
            mission_id: Some(mission),
            title: "T".into(),
            state: "ready".into(),
            max_attempts: 3,
            source_kind: "mission".into(),
            created_by: "person".into(),
            ..Default::default()
        };
        db.create_task(&space, &task).await.unwrap().id
    }

    /// kwant holds a claim of its own for a hand-off or a routine's run in chat `c`.
    #[tokio::test]
    async fn a_task_taken_during_a_hand_off_or_a_routine_is_noted_with_its_own_run() {
        let dir = tempfile::tempdir().unwrap();
        let work = dir.path().join("work");
        let (db, _, activity, _) = turn(dir.path(), "run-again-taken").await;
        let bash = |command: &str| RuntimeEvent::ToolCallPending { id: "s1".into(), name: "Bash".into(), args: json!({"command": command}) };
        // When the task was taken, the chat its claim names (the board's own does), the turn of the
        // step, the step, and whether the task then waits for the person
        let cases = [
            ("in this turn", None, "t1", "./report.sh", true),
            ("in this turn, a file in its folder", None, "t1", "touch report.md", false),
            ("in the turn this one continues", None, "t2", "./report.sh", true),
            ("before the hand-off", None, "t2", "./report.sh", true),
            ("before the hand-off was sent back", None, "t2", "./report.sh", true),
            ("by the board, in another chat", Some("m"), "t2", "./report.sh", false),
        ];
        for (what, chat, turn_id, command, asks) in cases {
            let (held, task) = (ready(&db, what, dir.path()).await, ready(&db, what, dir.path()).await);
            let later = || tokio::time::sleep(std::time::Duration::from_millis(5));
            let take = || async { db.claim_task(&task, what, chat.is_none().then_some("t1"), chat, 60_000, false, what).await.unwrap().unwrap() };
            let hold = || async { db.claim_task(&held, what, None, Some("c"), 60_000, true, "kwant").await.unwrap().unwrap() };
            if what == "before the hand-off" {
                take().await;
                later().await;
                hold().await;
            } else {
                hold().await;
                take().await;
            }
            if what == "before the hand-off was sent back" {
                // kwant lets go of its claim and takes a new one for the next turn
                assert!(db.move_task(&held, "working", "ready", "kwant", &Default::default()).await.unwrap());
                later().await;
                hold().await;
            }
            let mut steps = RunSteps::new(None, turn_id, Some(&work)).on_board(what, "c", dir.path());
            steps.saw(&db, &activity, &bash(command)).await;
            assert_eq!(task_acted(&db, &task).await.unwrap(), asks, "{what}");
            assert!(!task_acted(&db, &held).await.unwrap(), "{what}: the hand-off's card has no note");
            // The hand-off itself would do the step again, wherever it was
            assert!(steps.ended(&db).await, "{what}, before a busy look");

            // A browser step left open goes to the same run
            let running = crate::db::continuity::RunningTurn {
                turn_id: turn_id.into(),
                kwant_id: what.into(),
                kwant_name: "K".into(),
                channel_id: Some("c".into()),
                started_at: chrono::Utc::now(),
                ..Default::default()
            };
            db.add_running_turn(&running).await.unwrap();
            db.set_claim_browser_step(turn_id, "open").await.unwrap();
            assert_eq!(db.open_browser_step(&task).await.unwrap().is_some(), chat.is_none(), "{what}, a browser step");
            db.clear_claim_browser_step("open").await.unwrap();
            db.remove_running_turn(turn_id).await.unwrap();
        }
    }

    #[tokio::test]
    async fn a_board_task_goes_by_what_each_engines_step_did() {
        let dir = tempfile::tempdir().unwrap();
        let work = dir.path().join("work");
        let (inside, outside) = (work.join("report.md"), dir.path().join("other.md"));
        let shell = |command: &str| json!({"id": "s1", "type": "command_execution", "command": format!("/bin/bash -lc '{command}'")});
        let changed = |paths: &[&PathBuf]| json!({"id": "s1", "type": "file_change", "changes": paths.iter().map(|p| json!({"path": p, "kind": "update"})).collect::<Vec<_>>()});
        // Each step, and whether the person checks before the task runs again
        let steps = [
            ("claude reads", claude("Read", json!({"file_path": outside})), false),
            ("claude looks around", claude("Bash", json!({"command": "ls && git status"})), false),
            ("claude writes in the folder", claude("Write", json!({"file_path": inside, "content": "x"})), false),
            ("claude writes a long file there", claude("Write", json!({"file_path": inside, "content": "x".repeat(9_000)})), false),
            ("claude edits a file by its name alone", claude("Edit", json!({"file_path": "report.md", "old_string": "a", "new_string": "b"})), false),
            ("claude makes a folder there", claude("Bash", json!({"command": "mkdir -p out && cp report.md out/"})), false),
            ("claude attaches evidence", claude("mcp__kwnt_tools__task_attach_evidence", json!({"task_id": "t", "kind": "note"})), false),
            ("claude writes elsewhere", claude("Write", json!({"file_path": outside, "content": "x"})), true),
            ("claude writes no known file", claude("Write", json!({"content": "x"})), true),
            ("claude runs the tests", claude("Bash", json!({"command": "cargo test 2>&1 | tail -5"})), false),
            ("claude installs what the project lists", claude("Bash", json!({"command": "npm install"})), false),
            ("claude commits", claude("Bash", json!({"command": "git add -A && git commit -m done"})), false),
            ("claude tests and pushes", claude("Bash", json!({"command": "cargo test && git push"})), true),
            ("claude deploys", claude("Bash", json!({"command": "npm run deploy"})), true),
            ("claude reads a page with curl", claude("Bash", json!({"command": "curl https://example.com"})), true),
            ("claude pushes", claude("Bash", json!({"command": "git push"})), true),
            ("claude posts", claude("Bash", json!({"command": "curl -d a=b https://example.com"})), true),
            ("claude asks for a check", claude("mcp__kwnt_tools__task_request_check", json!({"task_id": "t"})), true),
            ("claude uses an app", claude("mcp__composio__COMPOSIO_MULTI_EXECUTE_TOOL", json!({})), true),
            ("another server's tool of the board's name", claude("mcp__x__task_update", json!({})), true),
            ("codex looks around", codex(shell("git status")), false),
            ("codex changes files there", codex(changed(&[&inside, &work.join("b.md")])), false),
            ("codex runs the tests", codex(shell("npm test")), false),
            ("codex pushes", codex(shell("git push")), true),
            ("codex runs a script", codex(shell("./report.sh")), true),
            ("codex changes a file elsewhere too", codex(changed(&[&inside, &outside])), true),
            ("codex says no file", codex(json!({"id": "s1", "type": "file_change", "changes": []})), true),
            ("codex takes a step kwant doesn't know", codex(json!({"id": "s1", "type": "collab_tool_call"})), true),
            ("grok reads", grok("read_file", json!({"path": inside})), false),
            ("grok runs a command", grok("run_terminal_cmd", json!({"command": "cargo test"})), true),
            ("grok uses an app", grok("use_tool", json!({"tool_name": "gmail__send_email", "tool_input": {}})), true),
        ];
        let (db, _, activity, _) = turn(dir.path(), "run-again-board").await;
        for (what, events, asks) in steps {
            assert!(!events.is_empty(), "{what}");
            let task = on_the_board(&db, what, dir.path()).await;
            let mut steps = RunSteps::new(None, "t1", Some(&work)).on_board(what, "c", dir.path());
            let mut elsewhere = RunSteps::new(None, "t2", Some(&work)).on_board(what, "another chat", dir.path());
            for event in &events {
                elsewhere.saw(&db, &activity, event).await;
            }
            assert!(!task_acted(&db, &task).await.unwrap(), "{what}, in a turn that isn't the task's");
            for event in &events {
                steps.saw(&db, &activity, event).await;
            }
            assert_eq!(task_acted(&db, &task).await.unwrap(), asks, "{what}");
            assert_eq!(steps.ended(&db).await, asks, "{what}, before a busy look");
        }
    }

    #[tokio::test]
    async fn a_board_tasks_note_holds_until_somebody_puts_the_task_back() {
        use crate::db::missions::TaskChange;
        let dir = tempfile::tempdir().unwrap();
        let (db, _, activity, _) = turn(dir.path(), "run-again-notes").await;
        let task = on_the_board(&db, "k", dir.path()).await;
        let mut steps = RunSteps::new(None, "t1", None).on_board("k", "c", dir.path());
        let script = RuntimeEvent::ToolCallPending { id: "s1".into(), name: "Bash".into(), args: json!({"command": "./report.sh"}) };
        steps.saw(&db, &activity, &script).await;
        // Another kwant opens the same database
        let again = Database::init(dir.path()).await.unwrap();
        assert!(task_acted(&again, &task).await.unwrap(), "after a restart");
        let moves = |from: &'static str, to: &'static str| {
            let (db, task) = (&db, &task);
            async move { assert!(db.move_task(task, from, to, "kwant", &TaskChange::default()).await.unwrap(), "{from} to {to}") }
        };
        moves("working", "failed").await;
        assert!(task_acted(&db, &task).await.unwrap());
        moves("failed", "ready").await;
        assert!(!task_acted(&db, &task).await.unwrap(), "put back");
        db.claim_task(&task, "k", None, Some("c"), 60_000, false, "kwant").await.unwrap().unwrap();
        assert!(!task_acted(&db, &task).await.unwrap(), "a new run starts with nothing noted");
        steps.saw(&db, &activity, &RuntimeEvent::UnknownStep { kind: "x".into() }).await;
        assert!(task_acted(&db, &task).await.unwrap());
        moves("working", "review").await;
        assert!(!task_acted(&db, &task).await.unwrap(), "handed in");
    }

    /// A step that never ran leaves the next one noted, or nothing.
    #[tokio::test]
    async fn a_board_tasks_step_that_never_ran_is_taken_back() {
        let dir = tempfile::tempdir().unwrap();
        let (db, _, activity, _) = turn(dir.path(), "run-again-back").await;
        let task = on_the_board(&db, "k", dir.path()).await;
        let mut steps = RunSteps::new(None, "t1", None).on_board("k", "c", dir.path());
        for (id, tool) in [("s1", "Bash"), ("s2", "Skill")] {
            steps.saw(&db, &activity, &RuntimeEvent::ToolCallPending { id: id.into(), name: tool.into(), args: json!({}) }).await;
        }
        steps.take_back(&db, 0).await;
        assert!(task_acted(&db, &task).await.unwrap(), "the other one ran");
        steps.take_back(&db, 0).await;
        assert!(!task_acted(&db, &task).await.unwrap());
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
