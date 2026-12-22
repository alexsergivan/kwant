//! Work transparency slice 1: the engine's own work plan, kept. Claude's `TodoWrite` and Codex's
//! `update_plan` / `todo_list` send the bot's whole to-do list on every change; kwnt turns each list
//! into [`PlanItem`]s with ids that stay put while the list is re-sent, reordered or ticked.
//!
//! Titles only: an item's text is the bot's own one-line to-do, masked like a step title
//! ([`super::activity::redact`] and [`super::activity::hide_home_paths`]) and cut to [`MAX_TEXT`]
//! characters. No thinking text and no tool arguments beyond the list itself are kept.
//!
//! Ids: an item is matched to the scope's earlier items by its normalized text (trimmed, spaces
//! collapsed, lowercased, after masking). A match keeps its `n`, so `p<n>` is stable; a new text
//! gets the next `n`. An item missing from the newest list becomes `dropped`, never deleted. A
//! scope keeps at most [`MAX_ITEMS`]: dropped items go first, oldest first; items past the cap in
//! an over-long list are counted in `truncated`.
//!
//! "completed" is the bot's own word. Nothing here checks that the work was done.
//!
//! Claude's task tools (`TaskCreate`, `TaskUpdate`, `TaskList`, `TaskGet`, on when kwnt starts
//! claude with `CLAUDE_CODE_ENABLE_TODO_TOOLS=1`) send one task per call instead of the whole list:
//! [`TaskBoard`] keeps the turn's tasks by Claude's id and [`Plan::apply_tasks`] merges each change
//! (source `task_tools`). Only `TaskList` sends the whole list, so only it drops what it leaves out.
//!
//! The wire shape is `s1-contract.md` (v1): see [`Plan::to_json`].

use serde::Serialize;
use serde_json::{json, Value};

/// Most items kept per scope, dropped ones included.
pub const MAX_ITEMS: usize = 50;
/// Longest item text, in characters, cut after masking.
pub const MAX_TEXT: usize = 160;
/// The plan's wire version.
pub const VERSION: u32 = 1;

/// Where an item stands, by the bot's own account.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ItemStatus {
    Pending,
    InProgress,
    Completed,
    /// It was in the plan and the newest list left it out.
    Dropped,
}

impl ItemStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::InProgress => "in_progress",
            Self::Completed => "completed",
            Self::Dropped => "dropped",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "pending" => Self::Pending,
            "in_progress" => Self::InProgress,
            "completed" => Self::Completed,
            "dropped" => Self::Dropped,
            _ => return None,
        })
    }

    /// An engine's status word: the three the plan tools use, and near spellings. Anything else
    /// reads as pending, so an unknown word never ticks an item.
    fn from_engine(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().replace(['-', ' '], "_").as_str() {
            "in_progress" | "active" | "doing" | "running" => Self::InProgress,
            "completed" | "complete" | "done" | "finished" => Self::Completed,
            _ => Self::Pending,
        }
    }
}

/// One item of a plan.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PlanItem {
    /// `p<n>`: stable within the bot's scope.
    pub id: String,
    /// First-seen order within the scope, from 1.
    pub n: u32,
    pub text: String,
    /// Claude's `activeForm` ("Running the tests"), masked and cut like `text`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub active_text: Option<String>,
    pub status: ItemStatus,
    pub updated_at: String,
}

impl PlanItem {
    /// The normalized text items are matched by.
    pub fn key(&self) -> String {
        key_of(&self.text)
    }
}

/// An item as an engine sent it, before masking.
#[derive(Debug, Clone, PartialEq)]
pub struct Incoming {
    pub text: String,
    pub active_text: Option<String>,
    pub status: ItemStatus,
}

/// A plan tool call's whole list.
#[derive(Debug, Clone, PartialEq)]
pub struct PlanList {
    /// "todowrite", "update_plan", "todo_list" or [`TASK_SOURCE`].
    pub source: &'static str,
    pub items: Vec<Incoming>,
}

/// Whether `name` is an engine's own plan tool, whose arguments [`parse`] reads.
pub fn is_plan_tool(name: &str) -> bool {
    source_of(name).is_some()
}

fn source_of(name: &str) -> Option<&'static str> {
    match name.to_ascii_lowercase().as_str() {
        "todowrite" => Some("todowrite"),
        "update_plan" => Some("update_plan"),
        "todo_list" => Some("todo_list"),
        _ => None,
    }
}

/// The list a plan tool call sends: Claude `TodoWrite {todos:[{content,status,activeForm}]}`,
/// Codex `update_plan {plan:[{step,status}]}` and the Codex `todo_list` item
/// `{items:[{text,completed}]}`. `None` for any other tool, and for arguments that aren't that
/// shape (a driver that cut long arguments to a string, say).
pub fn parse(name: &str, args: &Value) -> Option<PlanList> {
    let source = source_of(name)?;
    let text = |v: &Value, k: &str| v[k].as_str().map(str::to_string);
    let items: Vec<Incoming> = match source {
        "todowrite" => args["todos"]
            .as_array()?
            .iter()
            .filter_map(|t| {
                Some(Incoming {
                    text: text(t, "content")?,
                    active_text: text(t, "activeForm"),
                    status: ItemStatus::from_engine(t["status"].as_str().unwrap_or_default()),
                })
            })
            .collect(),
        "update_plan" => args["plan"]
            .as_array()?
            .iter()
            .filter_map(|t| {
                Some(Incoming {
                    text: text(t, "step")?,
                    active_text: None,
                    status: ItemStatus::from_engine(t["status"].as_str().unwrap_or_default()),
                })
            })
            .collect(),
        _ => args["items"]
            .as_array()?
            .iter()
            .filter_map(|t| {
                Some(Incoming {
                    text: text(t, "text")?,
                    active_text: None,
                    // Codex marks nothing in progress: only done or not
                    status: if t["completed"] == true { ItemStatus::Completed } else { ItemStatus::Pending },
                })
            })
            .collect(),
    };
    Some(PlanList { source, items })
}

/// The plan source of Claude's task tools.
pub const TASK_SOURCE: &str = "task_tools";

/// Whether `name` is one of Claude's task tools, whose finished calls [`TaskBoard::finish`] reads.
/// `TaskStop` (stops a background task) and `Task` (a helper) aren't.
pub fn is_task_tool(name: &str) -> bool {
    matches!(name, "TaskCreate" | "TaskUpdate" | "TaskList" | "TaskGet")
}

/// One of Claude's tasks, as its task tools said.
#[derive(Debug, Clone, PartialEq)]
struct Task {
    /// Claude's id: "1", "2"… within its session.
    id: String,
    subject: String,
    active_form: Option<String>,
    status: ItemStatus,
}

impl Task {
    fn incoming(&self) -> Incoming {
        Incoming { text: self.subject.clone(), active_text: self.active_form.clone(), status: self.status }
    }
}

/// One finished task tool call's change to the plan, before masking.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct BoardChange {
    /// `TaskList`: `items` is the whole list, and the plan drops what it leaves out.
    pub whole: bool,
    /// Tasks added or changed (or, when `whole`, all of them).
    pub items: Vec<Incoming>,
    /// Subjects no longer in the list: a deleted task, or a task's old subject.
    pub drop: Vec<String>,
}

/// The turn's tasks from Claude's task tools, by Claude's id. Only tasks this turn created or
/// listed are known: an update to an earlier turn's task is skipped until a `TaskList` shows it.
#[derive(Debug, Default, Clone)]
pub struct TaskBoard {
    tasks: Vec<Task>,
}

impl TaskBoard {
    /// A task tool call that finished without error: its input, Claude's `tool_use_result` (`data`,
    /// `Null` when the line didn't carry it) and the result's text. Shapes are Claude Code 2.1's:
    /// - `TaskCreate {subject, description, activeForm?}` → `{"task":{"id":"1","subject":…}}`,
    ///   text `Task #1 created successfully: <subject>`;
    /// - `TaskUpdate {taskId, status?, subject?, activeForm?}` → `{"success":true,"taskId":"1",…}`;
    ///   status `deleted` takes the task off;
    /// - `TaskList {}` → `{"tasks":[{"id","subject","status","blockedBy"}]}`, text
    ///   `#1 [completed] <subject>` per line.
    ///
    /// The description is never read: titles only. `None` when the plan doesn't change.
    pub fn finish(&mut self, name: &str, input: &Value, data: &Value, text: &str) -> Option<BoardChange> {
        let s = |v: &Value| v.as_str().map(str::trim).filter(|t| !t.is_empty()).map(str::to_string);
        let id_of = |v: &Value| s(v).or_else(|| v.as_u64().map(|n| n.to_string()));
        match name {
            "TaskCreate" => {
                let subject = s(&input["subject"]).or_else(|| s(&data["task"]["subject"]))?;
                let id = id_of(&data["task"]["id"]).or_else(|| created_id(text))?;
                self.tasks.retain(|t| t.id != id);
                let task = Task { id, subject, active_form: s(&input["activeForm"]), status: ItemStatus::Pending };
                let items = vec![task.incoming()];
                self.tasks.push(task);
                Some(BoardChange { items, ..BoardChange::default() })
            }
            "TaskUpdate" => {
                if data["success"] == false {
                    return None;
                }
                let id = id_of(&input["taskId"]).or_else(|| id_of(&data["taskId"]))?;
                let at = self.tasks.iter().position(|t| t.id == id)?;
                let status = s(&input["status"]);
                if status.as_deref() == Some("deleted") {
                    let gone = self.tasks.remove(at);
                    return Some(BoardChange { drop: vec![gone.subject], ..BoardChange::default() });
                }
                let mut change = BoardChange::default();
                let task = &mut self.tasks[at];
                if let Some(subject) = s(&input["subject"]) {
                    let old = std::mem::replace(&mut task.subject, subject);
                    if key_of(&old) != key_of(&task.subject) {
                        change.drop.push(old);
                    }
                }
                if let Some(active) = s(&input["activeForm"]) {
                    task.active_form = Some(active);
                }
                if let Some(status) = status {
                    task.status = ItemStatus::from_engine(&status);
                }
                change.items.push(task.incoming());
                Some(change)
            }
            "TaskList" => {
                let listed: Vec<Listed> = match data["tasks"].as_array() {
                    Some(tasks) => tasks
                        .iter()
                        .filter_map(|t| {
                            let status = ItemStatus::from_engine(t["status"].as_str().unwrap_or_default());
                            Some((id_of(&t["id"])?, s(&t["subject"])?, status))
                        })
                        .collect(),
                    None => listed_lines(text)?,
                };
                let old = std::mem::take(&mut self.tasks);
                self.tasks = listed
                    .into_iter()
                    .map(|(id, subject, status)| {
                        let active_form = old.iter().find(|t| t.id == id).and_then(|t| t.active_form.clone());
                        Task { id, subject, active_form, status }
                    })
                    .collect();
                Some(BoardChange { whole: true, items: self.tasks.iter().map(Task::incoming).collect(), drop: Vec::new() })
            }
            _ => None,
        }
    }
}

/// The id in `Task #12 created successfully: …`.
fn created_id(text: &str) -> Option<String> {
    let rest = text.trim().strip_prefix("Task #")?;
    let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
    (!digits.is_empty() && rest[digits.len()..].starts_with(" created")).then_some(digits)
}

/// A listed task: Claude's id, its subject and status.
type Listed = (String, String, ItemStatus);

/// `TaskList`'s text, one `#<id> [<status>] <subject>` per line; `None` when no line reads so.
fn listed_lines(text: &str) -> Option<Vec<Listed>> {
    let tasks: Vec<_> = text
        .lines()
        .filter_map(|line| {
            let (id, rest) = line.trim().strip_prefix('#')?.split_once(" [")?;
            let (status, subject) = rest.split_once("] ")?;
            let subject = subject.trim();
            (id.chars().all(|c| c.is_ascii_digit()) && !id.is_empty() && !subject.is_empty())
                .then(|| (id.to_string(), subject.to_string(), ItemStatus::from_engine(status)))
        })
        .collect();
    (!tasks.is_empty()).then_some(tasks)
}

/// Trimmed, spaces collapsed, lowercased.
pub fn key_of(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase()
}

/// At most `max` characters, with `…` when cut, spaces collapsed to one line.
fn one_line(text: &str, max: usize) -> String {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.chars().count() <= max {
        return text;
    }
    let kept: String = text.chars().take(max.saturating_sub(1)).collect();
    format!("{kept}…")
}

/// One bot's plan in one scope (a thread, else a chat).
#[derive(Debug, Default, Clone)]
pub struct Plan {
    /// The plan tool that sent the newest list this turn; `None` until one did.
    pub source: Option<&'static str>,
    /// Live items in the engine's newest order, then dropped ones by `n`.
    items: Vec<PlanItem>,
    next_n: u32,
    /// Items left out of the newest list because it was longer than [`MAX_ITEMS`].
    pub truncated: usize,
    pub updated_at: String,
    /// Keys of the tasks left out past the cap this turn, so each counts once in `truncated`.
    cut: std::collections::HashSet<String>,
}

impl Plan {
    /// The scope's items from earlier turns, so their ids hold. Not shown until this turn sends a
    /// list of its own ([`Plan::touched`]).
    pub fn seed(&mut self, mut items: Vec<PlanItem>) {
        items.sort_by_key(|i| (i.status == ItemStatus::Dropped, i.n));
        self.next_n = items.iter().map(|i| i.n).max().unwrap_or(0).max(self.next_n);
        self.items = items;
    }

    /// Whether a plan tool sent a list this turn.
    pub fn touched(&self) -> bool {
        self.source.is_some()
    }

    pub fn items(&self) -> &[PlanItem] {
        &self.items
    }

    /// Takes the newest whole list, already masked (`clean` masks one text). Returns whether
    /// anything a person would see changed: an item added, dropped, ticked, reworded in case,
    /// given another active text, or moved. A re-sent identical list changes nothing.
    pub fn apply(&mut self, list: PlanList, clean: impl Fn(&str) -> String, now: &str) -> bool {
        let first_list = self.source.is_none();
        self.source = Some(list.source);
        let mut seen = std::collections::HashSet::new();
        let mut incoming: Vec<(String, Incoming)> = Vec::new();
        for item in list.items {
            let text = one_line(&clean(&item.text), MAX_TEXT);
            let key = key_of(&text);
            if key.is_empty() || !seen.insert(key.clone()) {
                continue;
            }
            let active_text = item.active_text.map(|a| one_line(&clean(&a), MAX_TEXT)).filter(|a| !a.is_empty());
            incoming.push((key, Incoming { text, active_text, status: item.status }));
        }
        let truncated = incoming.len().saturating_sub(MAX_ITEMS);
        incoming.truncate(MAX_ITEMS);
        self.cut.clear();
        let mut changed = first_list || truncated != self.truncated;
        self.truncated = truncated;

        let old_order: Vec<String> =
            self.items.iter().filter(|i| i.status != ItemStatus::Dropped).map(|i| i.id.clone()).collect();
        let mut old: Vec<Option<PlanItem>> = std::mem::take(&mut self.items).into_iter().map(Some).collect();
        let mut live = Vec::with_capacity(incoming.len());
        for (key, item) in incoming {
            let found = old.iter().position(|o| o.as_ref().is_some_and(|o| o.key() == key));
            let next = match found.and_then(|at| old[at].take()) {
                Some(mut kept) => {
                    if kept.text != item.text || kept.active_text != item.active_text || kept.status != item.status {
                        kept.text = item.text;
                        kept.active_text = item.active_text;
                        kept.status = item.status;
                        kept.updated_at = now.to_string();
                        changed = true;
                    }
                    kept
                }
                None => {
                    self.next_n += 1;
                    changed = true;
                    PlanItem {
                        id: format!("p{}", self.next_n),
                        n: self.next_n,
                        text: item.text,
                        active_text: item.active_text,
                        status: item.status,
                        updated_at: now.to_string(),
                    }
                }
            };
            live.push(next);
        }
        let mut dropped: Vec<PlanItem> = old
            .into_iter()
            .flatten()
            .map(|mut gone| {
                if gone.status != ItemStatus::Dropped {
                    gone.status = ItemStatus::Dropped;
                    gone.updated_at = now.to_string();
                    changed = true;
                }
                gone
            })
            .collect();
        dropped.sort_by_key(|i| i.n);
        // the cap: the oldest dropped items make room
        let room = MAX_ITEMS.saturating_sub(live.len());
        if dropped.len() > room {
            dropped.drain(..dropped.len() - room);
        }
        changed |= live.iter().map(|i| &i.id).ne(old_order.iter());
        self.items = live;
        self.items.extend(dropped);
        if changed {
            self.updated_at = now.to_string();
        }
        changed
    }

    /// One task tool call's change ([`TaskBoard::finish`]), texts not yet masked. A whole list
    /// (`TaskList`) goes through [`Plan::apply`]; otherwise the change touches only its own tasks:
    /// a new subject is added after the live items, a known one updated in place (a dropped one
    /// comes back with its id), and `drop` subjects are dropped. Same masking, cut and cap.
    ///
    /// The turn's first task change starts the plan afresh: kwnt starts claude as a new session
    /// each turn and its task list starts empty, so items earlier turns left live are dropped
    /// (their ids stay, and a task with the same title comes back with its old id).
    pub fn apply_tasks(&mut self, change: BoardChange, clean: impl Fn(&str) -> String, now: &str) -> bool {
        if change.whole {
            return self.apply(PlanList { source: TASK_SOURCE, items: change.items }, clean, now);
        }
        let changed_source = self.source != Some(TASK_SOURCE);
        let mut changed = changed_source;
        if changed_source {
            for item in self.items.iter_mut().filter(|i| i.status != ItemStatus::Dropped) {
                item.status = ItemStatus::Dropped;
                item.updated_at = now.to_string();
            }
            self.truncated = 0;
            self.cut.clear();
        }
        self.source = Some(TASK_SOURCE);
        for text in change.drop {
            let key = key_of(&one_line(&clean(&text), MAX_TEXT));
            if let Some(item) = self.items.iter_mut().find(|i| i.key() == key && i.status != ItemStatus::Dropped) {
                item.status = ItemStatus::Dropped;
                item.updated_at = now.to_string();
                changed = true;
            }
        }
        for item in change.items {
            let text = one_line(&clean(&item.text), MAX_TEXT);
            let key = key_of(&text);
            if key.is_empty() {
                continue;
            }
            let active_text = item.active_text.map(|a| one_line(&clean(&a), MAX_TEXT)).filter(|a| !a.is_empty());
            match self.items.iter_mut().find(|i| i.key() == key) {
                Some(kept) => {
                    if kept.text != text || kept.active_text != active_text || kept.status != item.status {
                        kept.text = text;
                        kept.active_text = active_text;
                        kept.status = item.status;
                        kept.updated_at = now.to_string();
                        changed = true;
                    }
                }
                None => {
                    if self.total() >= MAX_ITEMS {
                        // a task past the cap counts once, however often it is updated
                        if self.cut.insert(key) {
                            self.truncated += 1;
                            changed = true;
                        }
                        continue;
                    }
                    self.next_n += 1;
                    self.items.push(PlanItem {
                        id: format!("p{}", self.next_n),
                        n: self.next_n,
                        text,
                        active_text,
                        status: item.status,
                        updated_at: now.to_string(),
                    });
                    changed = true;
                }
            }
        }
        // live items first in their order (a new or revived one last), then dropped ones by `n`;
        // the cap: the oldest dropped items make room
        let (live, mut dropped): (Vec<PlanItem>, Vec<PlanItem>) =
            std::mem::take(&mut self.items).into_iter().partition(|i| i.status != ItemStatus::Dropped);
        dropped.sort_by_key(|i| i.n);
        let room = MAX_ITEMS.saturating_sub(live.len());
        if dropped.len() > room {
            dropped.drain(..dropped.len() - room);
        }
        self.items = live;
        self.items.extend(dropped);
        if changed {
            self.updated_at = now.to_string();
        }
        changed
    }

    /// Items not dropped.
    pub fn total(&self) -> usize {
        self.items.iter().filter(|i| i.status != ItemStatus::Dropped).count()
    }

    pub fn done(&self) -> usize {
        self.items.iter().filter(|i| i.status == ItemStatus::Completed).count()
    }

    /// The first item in progress.
    pub fn current(&self) -> Option<&PlanItem> {
        self.items.iter().find(|i| i.status == ItemStatus::InProgress)
    }

    /// The plan on the wire (contract v1): `{v, source, scope, updated_at, total, done, current,
    /// truncated, items}`. `None` until a plan tool sent a list this turn.
    pub fn to_json(&self, scope_kind: &str, scope_id: &str) -> Option<Value> {
        let source = self.source?;
        Some(json!({
            "v": VERSION,
            "source": source,
            "scope": { "kind": scope_kind, "id": scope_id },
            "updated_at": self.updated_at,
            "total": self.total(),
            "done": self.done(),
            "current": self.current().map(|i| i.id.clone()),
            "truncated": self.truncated,
            "items": self.items,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn todo(content: &str, status: &str) -> Value {
        json!({ "content": content, "status": status, "activeForm": format!("Doing {content}") })
    }

    fn todowrite(todos: Vec<Value>) -> PlanList {
        parse("TodoWrite", &json!({ "todos": todos })).unwrap()
    }

    fn same(t: &str) -> String {
        t.to_string()
    }

    fn r(id: &str, text: &str, status: &'static str) -> (String, String, &'static str) {
        (id.to_string(), text.to_string(), status)
    }

    fn rows(plan: &Plan) -> Vec<(String, String, &'static str)> {
        plan.items().iter().map(|i| (i.id.clone(), i.text.clone(), i.status.as_str())).collect()
    }

    #[test]
    fn claude_todowrite_is_read_with_its_active_form() {
        let list = todowrite(vec![todo("Read the ticket", "completed"), todo("Write the fix", "in_progress"), todo("Run tests", "pending")]);
        assert_eq!(list.source, "todowrite");
        let mut plan = Plan::default();
        assert!(plan.apply(list, same, "t1"));
        let v = plan.to_json("thread", "th1").unwrap();
        assert_eq!(v["v"], 1);
        assert_eq!(v["source"], "todowrite");
        assert_eq!(v["scope"], json!({"kind": "thread", "id": "th1"}));
        assert_eq!((v["total"].as_u64(), v["done"].as_u64()), (Some(3), Some(1)));
        assert_eq!(v["current"], "p2");
        assert_eq!(v["items"][1], json!({"id": "p2", "n": 2, "text": "Write the fix", "active_text": "Doing Write the fix", "status": "in_progress", "updated_at": "t1"}));
    }

    #[test]
    fn codex_shapes_are_read_and_codex_marks_nothing_in_progress() {
        let list = parse("todo_list", &json!({"items": [{"text": "Inspect", "completed": true}, {"text": "Patch", "completed": false}]})).unwrap();
        let mut plan = Plan::default();
        plan.apply(list, same, "t1");
        assert_eq!(rows(&plan), vec![r("p1", "Inspect", "completed"), r("p2", "Patch", "pending")]);
        assert_eq!(plan.to_json("chat", "c").unwrap()["current"], Value::Null);
        assert!(plan.items().iter().all(|i| i.active_text.is_none()));

        let list = parse("update_plan", &json!({"explanation": "x", "plan": [{"step": "A", "status": "completed"}, {"step": "B", "status": "in_progress"}]})).unwrap();
        assert_eq!(list.source, "update_plan");
        assert_eq!(list.items[1].status, ItemStatus::InProgress);
    }

    #[test]
    fn other_tools_and_other_shapes_are_no_plan() {
        assert!(parse("Bash", &json!({"todos": []})).is_none());
        assert!(parse("todo_list", &json!({})).is_none(), "the old empty todo_list args");
        assert!(parse("TodoWrite", &Value::String("{\"todos\":[… (cut)".into())).is_none());
        assert!(!is_plan_tool("TaskCreate"), "a task tool sends one task, not the whole list: TaskBoard reads it");
        assert!(is_plan_tool("TodoWrite") && is_plan_tool("update_plan") && is_plan_tool("todo_list"));
    }

    #[test]
    fn a_resent_or_reordered_list_keeps_ids_and_ticks() {
        let mut plan = Plan::default();
        plan.apply(todowrite(vec![todo("A", "completed"), todo("B", "in_progress"), todo("C", "pending")]), same, "t1");
        assert!(!plan.apply(todowrite(vec![todo("A", "completed"), todo("B", "in_progress"), todo("C", "pending")]), same, "t2"), "same list: nothing to send");
        assert_eq!(plan.updated_at, "t1");
        // reordered, re-spaced and re-cased: same ids, same ticks
        assert!(plan.apply(todowrite(vec![todo("c", "pending"), todo("  A ", "completed"), todo("B", "in_progress")]), same, "t3"));
        assert_eq!(rows(&plan), vec![r("p3", "c", "pending"), r("p1", "A", "completed"), r("p2", "B", "in_progress")]);
        assert_eq!(plan.items()[1].updated_at, "t1", "untouched item keeps its time");
    }

    #[test]
    fn a_missing_item_is_dropped_not_deleted_and_comes_back_with_its_id() {
        let mut plan = Plan::default();
        plan.apply(todowrite(vec![todo("A", "pending"), todo("B", "pending")]), same, "t1");
        plan.apply(todowrite(vec![todo("B", "in_progress"), todo("New", "pending")]), same, "t2");
        assert_eq!(rows(&plan), vec![r("p2", "B", "in_progress"), r("p3", "New", "pending"), r("p1", "A", "dropped")]);
        assert_eq!(plan.total(), 2);
        plan.apply(todowrite(vec![todo("A", "pending"), todo("B", "in_progress")]), same, "t3");
        assert_eq!(plan.items()[0].id, "p1");
        assert_eq!(plan.items()[0].status, ItemStatus::Pending);
    }

    #[test]
    fn seeded_items_keep_their_ids_across_turns() {
        let mut first = Plan::default();
        first.apply(todowrite(vec![todo("A", "completed"), todo("B", "pending")]), same, "t1");
        let mut next = Plan::default();
        next.seed(first.items().to_vec());
        assert!(next.to_json("chat", "c").is_none(), "seeded but not sent this turn: no plan");
        next.apply(todowrite(vec![todo("B", "in_progress"), todo("C", "pending")]), same, "t2");
        assert_eq!(rows(&next), vec![r("p2", "B", "in_progress"), r("p3", "C", "pending"), r("p1", "A", "dropped")]);
    }

    #[test]
    fn texts_are_masked_cut_and_kept_on_one_line() {
        let mut plan = Plan::default();
        let long = "x".repeat(400);
        plan.apply(todowrite(vec![todo(&long, "pending"), todo("a\n  secret", "pending")]), |t| t.replace("secret", "[redacted]"), "t1");
        assert_eq!(plan.items()[0].text.chars().count(), MAX_TEXT);
        assert!(plan.items()[0].text.ends_with('…'));
        assert_eq!(plan.items()[1].text, "a [redacted]");
        assert_eq!(plan.items()[1].active_text.as_deref(), Some("Doing a [redacted]"));
    }

    #[test]
    fn the_cap_drops_the_oldest_dropped_first_and_counts_an_over_long_list() {
        let mut plan = Plan::default();
        let first: Vec<Value> = (1..=40).map(|i| todo(&format!("old {i}"), "pending")).collect();
        plan.apply(todowrite(first), same, "t1");
        let second: Vec<Value> = (1..=30).map(|i| todo(&format!("new {i}"), "pending")).collect();
        plan.apply(todowrite(second), same, "t2");
        assert_eq!(plan.items().len(), MAX_ITEMS);
        let dropped: Vec<u32> = plan.items().iter().filter(|i| i.status == ItemStatus::Dropped).map(|i| i.n).collect();
        assert_eq!(dropped, (21..=40).collect::<Vec<u32>>(), "old 1..20 made room");

        let huge: Vec<Value> = (1..=60).map(|i| todo(&format!("huge {i}"), "pending")).collect();
        let mut plan = Plan::default();
        plan.apply(todowrite(huge), same, "t1");
        assert_eq!(plan.items().len(), MAX_ITEMS);
        assert_eq!(plan.truncated, 10);
        assert_eq!(plan.to_json("chat", "c").unwrap()["truncated"], 10);
    }

    #[test]
    fn duplicate_and_empty_texts_count_once() {
        let mut plan = Plan::default();
        plan.apply(todowrite(vec![todo("A", "pending"), todo("a", "completed"), todo("   ", "pending")]), same, "t1");
        assert_eq!(rows(&plan), vec![r("p1", "A", "pending")]);
    }

    // Claude Code 2.1.353 with CLAUDE_CODE_ENABLE_TODO_TOOLS=1, from a real haiku run (Dec 19):
    // each call's input, `tool_use_result` and result text, as claude printed them
    // (tests/fixtures/claude_task_tools.jsonl, replayed whole in drivers::cli's tests).
    fn create(board: &mut TaskBoard, plan: &mut Plan, id: &str, subject: &str, now: &str) -> bool {
        let input = json!({ "subject": subject, "description": subject });
        let data = json!({ "task": { "id": id, "subject": subject, "description": subject } });
        let change = board.finish("TaskCreate", &input, &data, &format!("Task #{id} created successfully: {subject}")).unwrap();
        plan.apply_tasks(change, same, now)
    }

    fn update(board: &mut TaskBoard, plan: &mut Plan, id: &str, from: &str, to: &str, now: &str) -> bool {
        let input = json!({ "taskId": id, "status": to });
        let data = json!({ "success": true, "taskId": id, "updatedFields": ["status"], "statusChange": { "from": from, "to": to } });
        match board.finish("TaskUpdate", &input, &data, &format!("Updated task #{id} status")) {
            Some(change) => plan.apply_tasks(change, same, now),
            None => false,
        }
    }

    #[test]
    fn claude_task_tools_build_the_plan_one_task_at_a_time() {
        let (mut board, mut plan) = (TaskBoard::default(), Plan::default());
        assert!(create(&mut board, &mut plan, "1", "Read the brief", "t1"));
        assert!(create(&mut board, &mut plan, "2", "Write the table", "t2"));
        assert!(update(&mut board, &mut plan, "1", "pending", "in_progress", "t3"));
        assert_eq!(plan.source, Some(TASK_SOURCE));
        assert_eq!(rows(&plan), vec![r("p1", "Read the brief", "in_progress"), r("p2", "Write the table", "pending")]);
        assert!(update(&mut board, &mut plan, "1", "in_progress", "completed", "t4"));
        assert!(update(&mut board, &mut plan, "2", "pending", "in_progress", "t5"));
        assert!(!update(&mut board, &mut plan, "2", "in_progress", "in_progress", "t6"), "nothing new");
        assert_eq!(rows(&plan), vec![r("p1", "Read the brief", "completed"), r("p2", "Write the table", "in_progress")]);
        let v = plan.to_json("thread", "th1").unwrap();
        assert_eq!(v["source"], "task_tools");
        assert_eq!((v["done"].as_u64(), v["total"].as_u64()), (Some(1), Some(2)));
    }

    #[test]
    fn task_list_resyncs_the_whole_plan_from_data_or_text() {
        let (mut board, mut plan) = (TaskBoard::default(), Plan::default());
        create(&mut board, &mut plan, "1", "Read the brief", "t1");
        create(&mut board, &mut plan, "2", "Write the table", "t2");
        create(&mut board, &mut plan, "3", "Old idea", "t3");
        let data = json!({ "tasks": [
            { "id": "1", "subject": "Read the brief", "status": "completed", "blockedBy": [] },
            { "id": "2", "subject": "Write the table", "status": "in_progress", "blockedBy": [] },
        ] });
        let text = "#1 [completed] Read the brief\n#2 [in_progress] Write the table";
        let change = board.finish("TaskList", &json!({}), &data, text).unwrap();
        assert!(change.whole);
        assert!(plan.apply_tasks(change, same, "t4"));
        let want = vec![r("p1", "Read the brief", "completed"), r("p2", "Write the table", "in_progress"), r("p3", "Old idea", "dropped")];
        assert_eq!(rows(&plan), want, "only the whole list drops what it leaves out");

        // the same list from its text alone (a line that carried two results has no data)
        let mut from_text = TaskBoard::default();
        let change = from_text.finish("TaskList", &json!({}), &Value::Null, text).unwrap();
        assert_eq!(change.items.iter().map(|i| (i.text.as_str(), i.status)).collect::<Vec<_>>(), vec![
            ("Read the brief", ItemStatus::Completed),
            ("Write the table", ItemStatus::InProgress)
        ]);
        assert_eq!(from_text.finish("TaskList", &json!({}), &Value::Null, "No tasks found"), None);
    }

    #[test]
    fn one_task_change_keeps_the_rest_of_the_plan() {
        // a task call isn't the whole list: this turn's other tasks stay as they are
        let (mut board, mut plan) = (TaskBoard::default(), Plan::default());
        create(&mut board, &mut plan, "6", "First step", "t1");
        update(&mut board, &mut plan, "6", "pending", "in_progress", "t1");
        create(&mut board, &mut plan, "7", "New step", "t1");
        assert_eq!(rows(&plan), vec![r("p1", "First step", "in_progress"), r("p2", "New step", "pending")]);

        // an update to a task this turn never saw changes nothing
        assert!(!update(&mut board, &mut plan, "3", "pending", "completed", "t2"));
        // a failed update changes nothing
        let failed = json!({ "success": false, "taskId": "7" });
        assert_eq!(board.finish("TaskUpdate", &json!({ "taskId": "7", "status": "completed" }), &failed, ""), None);
        // TaskGet and TaskStop aren't plan changes
        assert_eq!(board.finish("TaskGet", &json!({ "taskId": "7" }), &json!({ "task": { "id": "7" } }), ""), None);
        assert!(!is_task_tool("TaskStop") && !is_task_tool("Task") && is_task_tool("TaskCreate"));
    }

    #[test]
    fn a_new_claude_session_starts_the_task_plan_afresh() {
        // QA F1: each turn is a new claude session with an empty task list, so what the last
        // turn left live is dropped at this turn's first task call; ids hold
        let mut earlier = Plan::default();
        earlier.apply(todowrite(vec![todo("Old done", "completed"), todo("Old current", "in_progress"), todo("Old next", "pending")]), same, "t0");
        let (mut board, mut plan) = (TaskBoard::default(), Plan::default());
        plan.seed(earlier.items().to_vec());
        assert!(create(&mut board, &mut plan, "1", "New step", "t1"));
        update(&mut board, &mut plan, "1", "pending", "in_progress", "t1");
        assert_eq!(
            rows(&plan),
            vec![r("p4", "New step", "in_progress"), r("p1", "Old done", "dropped"), r("p2", "Old current", "dropped"), r("p3", "Old next", "dropped")]
        );
        assert_eq!((plan.total(), plan.done(), plan.current().map(|i| i.id.as_str())), (1, 0, Some("p4")));
        // the same title again comes back with its old id
        create(&mut board, &mut plan, "2", "Old next", "t2");
        assert_eq!(plan.items()[1].id, "p3");
        assert_eq!(plan.total(), 2);

        // QA F1b: a scope full of live items from earlier turns still shows the new tasks
        let mut full = Plan::default();
        full.apply(todowrite((1..=MAX_ITEMS).map(|i| todo(&format!("old {i}"), "pending")).collect()), same, "t0");
        let (mut board, mut plan) = (TaskBoard::default(), Plan::default());
        plan.seed(full.items().to_vec());
        create(&mut board, &mut plan, "1", "Fresh", "t1");
        assert_eq!((plan.total(), plan.truncated, plan.items().len()), (1, 0, MAX_ITEMS));
        assert_eq!(plan.items()[0].text, "Fresh");
        assert_eq!(plan.items()[0].id, format!("p{}", MAX_ITEMS + 1));
    }

    #[test]
    fn a_task_is_renamed_deleted_and_its_id_read_from_the_text() {
        let (mut board, mut plan) = (TaskBoard::default(), Plan::default());
        // no `tool_use_result` on the line: the id comes from the result text
        let input = json!({ "subject": "Draft", "description": "long description, never kept", "activeForm": "Drafting" });
        let change = board.finish("TaskCreate", &input, &Value::Null, "Task #12 created successfully: Draft").unwrap();
        plan.apply_tasks(change, same, "t1");
        assert_eq!(plan.items()[0].active_text.as_deref(), Some("Drafting"));
        assert!(!format!("{:?}", plan.items()).contains("never kept"), "titles only");

        let change = board.finish("TaskUpdate", &json!({ "taskId": "12", "subject": "Draft v2" }), &json!({ "success": true }), "").unwrap();
        assert_eq!(change.drop, vec!["Draft".to_string()]);
        plan.apply_tasks(change, same, "t2");
        assert_eq!(rows(&plan), vec![r("p2", "Draft v2", "pending"), r("p1", "Draft", "dropped")]);

        let change = board.finish("TaskUpdate", &json!({ "taskId": "12", "status": "deleted" }), &json!({ "success": true }), "").unwrap();
        plan.apply_tasks(change, same, "t3");
        assert_eq!(rows(&plan), vec![r("p1", "Draft", "dropped"), r("p2", "Draft v2", "dropped")]);
        assert_eq!(board.finish("TaskUpdate", &json!({ "taskId": "12", "status": "completed" }), &json!({ "success": true }), ""), None);
        assert_eq!(board.finish("TaskCreate", &json!({ "subject": "x" }), &Value::Null, "something else"), None, "no id, no task");
    }

    #[test]
    fn task_texts_are_masked_cut_and_capped_like_todos() {
        let (mut board, mut plan) = (TaskBoard::default(), Plan::default());
        let mask = |t: &str| t.replace("SECRET", "[redacted]");
        let long = format!("SECRET {}", "x".repeat(300));
        let change = board.finish("TaskCreate", &json!({ "subject": long }), &json!({ "task": { "id": "1" } }), "").unwrap();
        plan.apply_tasks(change, mask, "t1");
        let text = &plan.items()[0].text;
        assert!(text.starts_with("[redacted] ") && text.ends_with('…'));
        assert_eq!(text.chars().count(), MAX_TEXT);

        for i in 2..=60 {
            let change = board.finish("TaskCreate", &json!({ "subject": format!("t {i}") }), &json!({ "task": { "id": i.to_string() } }), "").unwrap();
            plan.apply_tasks(change, same, "t2");
        }
        assert_eq!(plan.total(), MAX_ITEMS);
        assert_eq!(plan.truncated, 10);
        // QA F2: updating a task past the cap doesn't count it again
        let ticked = json!({ "success": true, "taskId": "60", "statusChange": { "from": "pending", "to": "completed" } });
        let change = board.finish("TaskUpdate", &json!({ "taskId": "60", "status": "completed" }), &ticked, "").unwrap();
        assert!(!plan.apply_tasks(change, same, "t3"));
        assert_eq!(plan.truncated, 10);
    }
}
