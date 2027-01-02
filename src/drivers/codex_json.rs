//! What `codex exec --json` prints on stdout, one JSON event per line, turned into events as it
//! arrives: its reasoning summaries (`ThinkingDelta`) and each command, file change, MCP tool
//! call, web search and plan update it starts and finishes (each changed plan as its own
//! `todo_list` call carrying its items, see [`CodexStream::todo_list`]). The reply itself still comes from
//! codex's `-o` file. Errors are kept for the refusal check, since `--json` moves the final
//! error from stderr to stdout.

use super::events::RuntimeEvent;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};

/// Longest error text kept from codex's events, over all of them.
const ERRORS_MAX: usize = 4000;

#[derive(Default)]
pub struct CodexStream {
    /// Items started and not yet finished, by item id.
    running: HashSet<String>,
    /// Items already finished, so a repeated `item.completed` isn't reported twice.
    finished: HashSet<String>,
    /// It ran a command, changed a file or called a tool.
    pub had_effects: bool,
    /// The turn's errors, one per line, retries left out.
    pub errors: String,
    /// An item that is neither the reply, reasoning, an error nor a tool kwnt knows (a tool a
    /// later codex adds, say), or a tool without an id: counted as a tool by
    /// [`CodexStream::used_tools`], and told once ([`RuntimeEvent::UnknownStep`]).
    unknown_items: bool,
    /// Each open `todo_list` item: the id of the plan call that shows its newest list, and how
    /// many lists came before it.
    todo_open: HashMap<String, (String, u32)>,
    /// Each open `todo_list` item's newest list (`{"items": …}`), so a re-sent list is no change.
    todo_args: HashMap<String, Value>,
}

/// The tool name and arguments an item is shown with, or `None` for items that aren't tool runs.
fn as_tool(item: &Value) -> Option<(String, Value)> {
    let s = |k: &str| item[k].as_str().unwrap_or_default().to_string();
    Some(match item["type"].as_str()? {
        "command_execution" => ("command_execution".into(), json!({ "command": item["command"] })),
        "file_change" => {
            let paths: Vec<Value> = item["changes"].as_array().into_iter().flatten().map(|c| c["path"].clone()).collect();
            let mut args = json!({ "path": paths.first().unwrap_or(&Value::Null) });
            // The title names the first; what the step may have changed goes by all of them
            if paths.len() > 1 {
                args["paths"] = Value::Array(paths);
            }
            ("file_change".into(), args)
        }
        "mcp_tool_call" => (format!("mcp__{}__{}", s("server"), s("tool")), item["arguments"].clone()),
        "web_search" => ("web_search".into(), json!({ "query": item["query"] })),
        "todo_list" => ("todo_list".into(), json!({ "items": item["items"] })),
        _ => return None,
    })
}

/// The text an `mcp_tool_call` item's tool answered with (its `result.content` text parts).
fn mcp_result_text(item: &Value) -> String {
    match item["result"]["content"].as_array() {
        Some(parts) => parts.iter().filter_map(|p| p["text"].as_str()).collect::<Vec<_>>().join("\n"),
        None => String::new(),
    }
}

/// How a finished item went: `ok`, or `error` with why.
fn outcome(item: &Value) -> Value {
    let status = item["status"].as_str().unwrap_or_default();
    match item["type"].as_str() {
        Some("command_execution") => match item["exit_code"].as_i64() {
            Some(0) if status != "failed" => json!({ "status": "ok" }),
            Some(code) => json!({ "status": "error", "error": format!("exit code {code}") }),
            None if status == "failed" || status == "declined" => json!({ "status": "error", "error": status }),
            None => json!({ "status": "ok" }),
        },
        _ if status == "failed" || status == "declined" || item["error"].is_object() => {
            let why = item["error"]["message"].as_str().unwrap_or(status);
            json!({ "status": "error", "error": why })
        }
        _ => json!({ "status": "ok" }),
    }
}

impl CodexStream {
    /// codex started or finished any tool item at all, a plan update included.
    /// Fails closed: an item type kwnt doesn't know counts as a tool.
    pub fn used_tools(&self) -> bool {
        self.had_effects || self.unknown_items || !self.running.is_empty() || !self.finished.is_empty()
    }

    /// What codex 0.162.1 tells in every turn because kwnt switches `connectors` off, the older name
    /// of `apps` ([`super::cli::CODEX_DISABLED_FEATURES`]). Nothing went wrong.
    const OLD_NAME_NOTICE: &'static str = "`[features].connectors` is deprecated";

    fn keep_error(&mut self, message: &str) {
        let message = message.trim();
        // "Reconnecting... 2/5 (…)" is a retry; the error that ends the turn follows it
        if message.is_empty() || message.starts_with("Reconnecting") || message.starts_with(Self::OLD_NAME_NOTICE) {
            return;
        }
        if self.errors.len() >= ERRORS_MAX {
            return;
        }
        if !self.errors.lines().any(|l| l == message) {
            self.errors.push_str(message);
            self.errors.push('\n');
        }
    }

    /// Codex's plan, the `todo_list` item: started with the first list, updated each time an
    /// item ticks, completed when the turn ends. Each list that differs from the one before goes
    /// out as a plan call of its own (`<id>`, then `<id>#1`, `<id>#2`…) carrying its items, the
    /// way each Claude `TodoWrite` is a call: the step before it ends, and the plan reads the new
    /// list ([`super::plan`]). A re-sent list sends nothing.
    fn todo_list(&mut self, kind: &str, id: String, item: &Value) -> Vec<RuntimeEvent> {
        let mut events = Vec::new();
        if id.is_empty() || self.finished.contains(&id) {
            return events;
        }
        let args = json!({ "items": item["items"] });
        let changed = self.todo_args.get(&id) != Some(&args);
        match self.todo_open.get(&id).cloned() {
            None => {
                self.running.insert(id.clone());
                self.todo_open.insert(id.clone(), (id.clone(), 0));
                self.todo_args.insert(id.clone(), args.clone());
                events.push(RuntimeEvent::ToolCallPending { id: id.clone(), name: "todo_list".into(), args });
            }
            Some((call, n)) if changed => {
                events.push(RuntimeEvent::ToolCallCompleted { id: call, result: json!({ "status": "ok" }) });
                let next = format!("{id}#{}", n + 1);
                self.todo_open.insert(id.clone(), (next.clone(), n + 1));
                self.todo_args.insert(id.clone(), args.clone());
                events.push(RuntimeEvent::ToolCallPending { id: next, name: "todo_list".into(), args });
            }
            Some(_) => {}
        }
        if kind == "item.completed" {
            self.running.remove(&id);
            self.todo_args.remove(&id);
            if let Some((call, _)) = self.todo_open.remove(&id) {
                events.push(RuntimeEvent::ToolCallCompleted { id: call, result: outcome(item) });
            }
            self.finished.insert(id);
        }
        events
    }

    pub fn line(&mut self, line: &str) -> Vec<RuntimeEvent> {
        let Ok(v) = serde_json::from_str::<Value>(line.trim()) else {
            return Vec::new();
        };
        let mut events = Vec::new();
        let item = &v["item"];
        let id = item["id"].as_str().unwrap_or_default().to_string();
        if let Some(kind @ ("item.started" | "item.updated" | "item.completed")) = v["type"].as_str() {
            if item["type"] == "todo_list" {
                return self.todo_list(kind, id, item);
            }
        }
        if matches!(v["type"].as_str(), Some("item.started" | "item.updated" | "item.completed"))
            && !matches!(item["type"].as_str(), Some("agent_message" | "reasoning" | "error"))
            && (id.is_empty() || as_tool(item).is_none())
            && !std::mem::replace(&mut self.unknown_items, true)
        {
            let kind = item["type"].as_str().unwrap_or("unknown").chars().take(60).collect();
            events.push(RuntimeEvent::UnknownStep { kind });
        }
        match v["type"].as_str() {
            Some("error") => self.keep_error(v["message"].as_str().unwrap_or_default()),
            Some("turn.failed") => self.keep_error(v["error"]["message"].as_str().unwrap_or_default()),
            Some("item.started") => {
                if let Some((name, args)) = as_tool(item).filter(|_| !id.is_empty()) {
                    if self.running.insert(id.clone()) {
                        self.had_effects |= item["type"] != "todo_list";
                        events.push(RuntimeEvent::ToolCallPending { id, name, args });
                    }
                }
            }
            Some("item.completed") => match item["type"].as_str() {
                Some("reasoning") => {
                    if let Some(text) = item["text"].as_str().filter(|t| !t.trim().is_empty()) {
                        events.push(RuntimeEvent::ThinkingDelta(format!("{}\n", text.trim_end())));
                    }
                }
                Some("error") => self.keep_error(item["message"].as_str().unwrap_or_default()),
                _ => {
                    if let Some((name, args)) = as_tool(item).filter(|_| !id.is_empty()) {
                        if self.finished.insert(id.clone()) {
                            self.had_effects |= item["type"] != "todo_list";
                            // a file change is often only reported once it's done
                            if !self.running.remove(&id) {
                                events.push(RuntimeEvent::ToolCallPending { id: id.clone(), name: name.clone(), args });
                            }
                            let result = if super::activity::opens_page(&name) {
                                super::activity::with_page_title(outcome(item), &name, &mcp_result_text(item))
                            } else {
                                outcome(item)
                            };
                            events.push(RuntimeEvent::ToolCallCompleted { id, result });
                        }
                    }
                }
            },
            _ => {}
        }
        events
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_item_kwnt_does_not_know_counts_as_a_tool() {
        let mut s = CodexStream::default();
        s.line(r#"{"type":"item.completed","item":{"id":"r","type":"reasoning","text":"thinking"}}"#);
        s.line(r#"{"type":"item.completed","item":{"id":"m","type":"agent_message","text":"hi"}}"#);
        s.line(r#"{"type":"turn.completed","usage":{}}"#);
        assert!(!s.used_tools());
        let view = r#"{"type":"item.started","item":{"id":"x","type":"image_view","path":"/etc/passwd"}}"#;
        let told = s.line(view);
        assert!(matches!(told.as_slice(), [RuntimeEvent::UnknownStep { kind }] if kind == "image_view"), "{told:?}");
        assert!(s.used_tools(), "a new kind of item fails closed");
        assert!(s.line(view).is_empty(), "told once");
    }

    fn kinds(events: &[RuntimeEvent]) -> Vec<String> {
        events
            .iter()
            .map(|e| match e {
                RuntimeEvent::ThinkingDelta(t) => format!("think {}", t.trim()),
                RuntimeEvent::ToolCallPending { id, name, .. } => format!("start {id} {name}"),
                RuntimeEvent::ToolCallCompleted { id, result } => format!(
                    "end {id} {}{}",
                    result["status"].as_str().unwrap_or(""),
                    result["error"].as_str().map(|e| format!(" ({e})")).unwrap_or_default()
                ),
                other => format!("{other:?}"),
            })
            .collect()
    }

    fn run(fixture: &str) -> (CodexStream, Vec<String>) {
        let mut s = CodexStream::default();
        let events: Vec<RuntimeEvent> = fixture.lines().flat_map(|l| s.line(l)).collect();
        (s, kinds(&events))
    }

    /// A working codex turn, shaped like codex-cli 0.16x `exec --json` output.
    const WORKING: &str = include_str!("fixtures/codex_exec_json.jsonl");
    /// codex with no sign-in: retries, a fallback notice, then the error that ends the turn.
    const SIGNED_OUT: &str = include_str!("fixtures/codex_exec_json_401.jsonl");

    /// 0.9.8 browser panel: kwnt's `browser_open` run through codex carries the page title on.
    #[test]
    fn codex_json_passes_the_opened_pages_title_on() {
        let page = json!({"url": "http://roastco.example.com/", "title": "RoastCo · Shop"}).to_string();
        let item = |id: &str, tool: &str| {
            json!({"type":"item.completed","item":{"id":id,"type":"mcp_tool_call","server":"kwnt_tools","tool":tool,"arguments":{"url":"http://roastco.example.com/"},
                "result":{"content":[{"type":"text","text":page}],"structured_content":null},"error":null,"status":"completed"}})
            .to_string()
        };
        let mut s = CodexStream::default();
        let titles: Vec<Option<String>> = [item("a", "browser_open"), item("b", "browser_page")]
            .iter()
            .flat_map(|l| s.line(l))
            .filter_map(|e| match e {
                RuntimeEvent::ToolCallCompleted { result, .. } => Some(result["title"].as_str().map(str::to_string)),
                _ => None,
            })
            .collect();
        assert_eq!(titles, [Some("RoastCo · Shop".to_string()), None]);
    }

    #[test]
    fn codex_json_reports_reasoning_and_each_tool_run() {
        let (s, kinds) = run(WORKING);
        assert_eq!(
            kinds,
            [
                "think **Checking the tests**\n\nI'll run the test suite first.",
                "start item_1 command_execution",
                "end item_1 error (exit code 101)",
                "start item_2 file_change",
                "end item_2 ok",
                "start item_3 mcp__github__create_issue",
                "end item_3 error (forbidden)",
                "start item_4 web_search",
                "end item_4 ok",
            ]
        );
        assert!(s.had_effects);
        assert!(s.errors.is_empty());
    }

    #[test]
    fn codex_json_keeps_the_error_that_ended_the_turn_for_the_refusal_check() {
        let (s, kinds) = run(SIGNED_OUT);
        assert!(kinds.is_empty(), "{kinds:?}");
        assert!(!s.had_effects);
        assert!(!s.errors.contains("Reconnecting"), "{}", s.errors);
        assert!(s.errors.contains("unexpected status 401 Unauthorized"), "{}", s.errors);
        assert_eq!(s.errors.lines().count(), 2, "the fallback notice and the final error, once each: {}", s.errors);
    }

    /// codex's line about the older name kwnt switches off isn't why a turn failed; the line is as
    /// codex 0.162.1 writes it. Other notices are kept as before.
    #[test]
    fn codexs_notice_about_an_older_name_is_no_reason_for_a_failed_turn() {
        let notice = "`[features].connectors` is deprecated. Use `[features].apps` instead. (Enable it with `--enable apps` or `[features].apps` in config.toml. See https://developers.openai.com/codex/config-basic#feature-flags for details.)";
        let item = |message: &str| json!({"type": "item.completed", "item": {"id": "item_0", "type": "error", "message": message}}).to_string();
        let mut s = CodexStream::default();
        for l in [item(notice), item("another notice"), json!({"type": "turn.failed", "error": {"message": "You've hit your usage limit."}}).to_string()] {
            assert!(s.line(&l).is_empty(), "{l}");
        }
        assert_eq!(s.errors, "another notice\nYou've hit your usage limit.\n");
    }

    /// Work transparency slice 1: codex's `todo_list` keeps its items (it used to send `{}`), and
    /// each list that changes is a plan call of its own, so the plan ticks as codex works.
    #[test]
    fn codex_json_todo_list_keeps_its_items_and_each_change_is_a_call() {
        let line = |kind: &str, a: bool, b: bool| {
            json!({"type": kind, "item": {"id": "item_7", "type": "todo_list", "items": [
                {"text": "Inspect the parser", "completed": a},
                {"text": "Patch the bug", "completed": b},
            ]}})
            .to_string()
        };
        let mut s = CodexStream::default();
        let mut events = Vec::new();
        for l in [
            line("item.started", false, false),
            line("item.updated", false, false), // re-sent: no change
            line("item.updated", true, false),
            line("item.updated", true, true),
            line("item.completed", true, true),
            line("item.completed", true, true), // repeated: nothing
        ] {
            events.extend(s.line(&l));
        }
        assert_eq!(
            kinds(&events),
            [
                "start item_7 todo_list",
                "end item_7 ok",
                "start item_7#1 todo_list",
                "end item_7#1 ok",
                "start item_7#2 todo_list",
                "end item_7#2 ok",
            ]
        );
        let lists: Vec<Vec<bool>> = events
            .iter()
            .filter_map(|e| match e {
                RuntimeEvent::ToolCallPending { args, .. } => {
                    Some(args["items"].as_array().unwrap().iter().map(|i| i["completed"] == true).collect())
                }
                _ => None,
            })
            .collect();
        assert_eq!(lists, [vec![false, false], vec![true, false], vec![true, true]]);
        let RuntimeEvent::ToolCallPending { name, args, .. } = &events[0] else { panic!() };
        let plan = crate::drivers::plan::parse(name, args).expect("the activity observer reads the list");
        assert_eq!(plan.items.len(), 2);
        assert!(!s.had_effects, "a plan alone is not an effect");
        assert!(s.used_tools());
    }

    /// A `todo_list` reported only once it's done still shows its list, once.
    #[test]
    fn codex_json_todo_list_seen_only_completed() {
        let mut s = CodexStream::default();
        let l = r#"{"type":"item.completed","item":{"id":"t","type":"todo_list","items":[{"text":"Ship it","completed":true}]}}"#;
        let events = s.line(l);
        assert_eq!(kinds(&events), ["start t todo_list", "end t ok"]);
        let RuntimeEvent::ToolCallPending { args, .. } = &events[0] else { panic!() };
        assert_eq!(args["items"][0]["text"], "Ship it");
        assert!(s.line(l).is_empty());
    }

    #[test]
    fn codex_json_names_every_file_of_a_change() {
        for (paths, args) in [
            (vec!["/w/a.md"], json!({"path": "/w/a.md"})),
            (vec!["/w/a.md", "/b.md"], json!({"path": "/w/a.md", "paths": ["/w/a.md", "/b.md"]})),
            (vec![], json!({"path": null})),
        ] {
            let changes: Vec<Value> = paths.iter().map(|p| json!({"path": p, "kind": "add"})).collect();
            let events = CodexStream::default().line(&json!({"type": "item.completed", "item": {"id": "f", "type": "file_change", "changes": changes}}).to_string());
            assert!(matches!(&events[0], RuntimeEvent::ToolCallPending { args: a, .. } if *a == args), "{events:?}");
        }
    }

    #[test]
    fn codex_json_titles_read_like_people_wrote_them() {
        let mut s = CodexStream::default();
        let events = s.line(r#"{"type":"item.started","item":{"id":"i","type":"command_execution","command":"bash -lc 'cargo test'","status":"in_progress"}}"#);
        let RuntimeEvent::ToolCallPending { name, args, .. } = &events[0] else { panic!() };
        assert_eq!(crate::drivers::activity::summarize(name, args).0, "Running `cargo test`");
        assert!(s.line("not json").is_empty());
    }
}
