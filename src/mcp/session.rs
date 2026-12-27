//! One API-agent turn's MCP connections: offers the servers' tools to the model and runs the
//! calls it makes, each one approved through the turn's [`ToolApprover`] and recorded.

use super::{
    client::{McpClient, McpError, McpTool},
    namespaced_tool_name, redact, truncate_text, McpTurnContext, ToolApprovalRequest, RECORD_RESULT_MAX_CHARS,
};
use serde_json::{json, Value};
use std::path::Path;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

/// OpenAI-compatible APIs reject function names outside `^[a-zA-Z0-9_-]{1,64}$`.
fn valid_function_name(name: &str) -> bool {
    !name.is_empty() && name.len() <= 64 && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

struct OfferedTool {
    name: String,
    server_index: usize,
    tool: McpTool,
    /// The name grok sees (see [`grok_tool_names`]).
    grok_name: String,
}

/// How kwnt's gateway names the tools it offers an agent CLI.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GatewayNaming {
    /// `<server>__<tool>` (codex).
    Plain,
    /// `<server>-<tool>` with no `__` (grok rejects `__` inside an MCP tool name).
    Grok,
}

/// grok's name for `<server>`'s `<tool>`: `<server>-<tool>`, every character outside
/// `[A-Za-z0-9_-]` replaced by `_` and runs of `_` collapsed, so there is never a `__`.
fn grok_base_name(server: &str, tool: &str) -> String {
    let mut name = String::with_capacity(server.len() + tool.len() + 1);
    for c in format!("{server}-{tool}").chars() {
        let c = if c.is_ascii_alphanumeric() || c == '-' {
            c
        } else {
            '_'
        };
        if !(c == '_' && name.ends_with('_')) {
            name.push(c);
        }
    }
    name
}

/// grok names for `(server, tool)` pairs, in order. Distinct tools whose names map to the same
/// grok name get a `-2`, `-3`, … suffix (first one keeps the plain name), never reusing a name
/// another tool maps to plainly, so every grok name stands for exactly one tool.
pub fn grok_tool_names(tools: &[(&str, &str)]) -> Vec<String> {
    let bases: Vec<String> = tools
        .iter()
        .map(|(server, tool)| grok_base_name(server, tool))
        .collect();
    let mut taken: std::collections::HashSet<String> = bases.iter().cloned().collect();
    let mut seen = std::collections::HashSet::new();
    bases
        .into_iter()
        .map(|base| {
            if seen.insert(base.clone()) {
                return base;
            }
            let name = (2..)
                .map(|n| format!("{base}-{n}"))
                .find(|candidate| !taken.contains(candidate))
                .unwrap();
            taken.insert(name.clone());
            name
        })
        .collect()
}

/// Who is asking, for approval cards.
#[derive(Debug, Clone)]
pub struct Caller {
    pub kwant_id: String,
    pub kwant_name: String,
    pub turn_id: String,
}

pub struct McpToolSession {
    ctx: McpTurnContext,
    clients: Vec<(String, McpClient)>,
    tools: Vec<OfferedTool>,
    secrets: Vec<String>,
    /// 15c: this turn's identical failing calls (one session per turn).
    repeats: super::repeat_guard::RepeatGuard,
    /// The folder the turn works in, for the plan lock's path rules (#1880).
    cwd: Option<std::path::PathBuf>,
}

/// The outcome of one call, already redacted; `text` goes back to the model.
#[derive(Debug, Clone)]
pub struct CallOutcome {
    pub text: String,
    pub status: &'static str,
    pub record: Value,
    /// 26b: this is the turn's first call that failed or didn't run, so the model's copy of
    /// `text` gets [`super::NO_FALSE_CLAIMS_TEXT`] (see [`CallOutcome::model_text`]).
    pub remind: bool,
    /// 27e: a hint for the model after Home Assistant's `GetLiveContext` with a filter (see
    /// [`super::home_floor::live_context_hint`]). Never in the record or in Details.
    pub hint: Option<&'static str>,
}

/// run-details-once (#1810): a recorded call whose engine id (`step_id`, its activity step's
/// `call_id`) differs from kwant's own `call_id` (the gateway's) carries it as `step_id`, so the
/// saved reply's Details open the call inside its step instead of listing it a second time.
fn mark_step(record: &mut Value, call_id: &str, step_id: Option<&str>) {
    if let Some(step) = step_id.filter(|s| !s.is_empty() && *s != call_id) {
        record["step_id"] = json!(step);
    }
}

impl CallOutcome {
    /// What goes back to the model: `text`, plus the 27e hint, plus the once-per-turn reminder
    /// when `remind`.
    pub fn model_text(&self) -> String {
        let text = match self.hint {
            Some(hint) => format!("{}\n\n{hint}", self.text.trim_end()),
            None => self.text.clone(),
        };
        if self.remind {
            super::with_no_false_claims(&text)
        } else {
            text
        }
    }
}

impl McpToolSession {
    /// Connects to every server and lists its tools. Servers that fail are skipped; their
    /// (redacted) errors are returned so the user can be told.
    pub async fn open(ctx: &McpTurnContext, cwd: Option<&Path>) -> (Self, Vec<String>) {
        let secrets = ctx.secret_values();
        let mut session =
            Self { ctx: ctx.clone(), clients: Vec::new(), tools: Vec::new(), secrets, repeats: Default::default(), cwd: cwd.map(Path::to_path_buf) };
        let mut problems = Vec::new();
        let connections = ctx.servers.iter().map(|s| async move {
            let client = match &ctx.devices {
                Some(access) if s.is_device() => McpClient::connect_device(s, access).await?,
                _ => McpClient::connect(s, cwd).await?,
            };
            match client.list_tools().await {
                Ok(tools) => Ok((client, tools)),
                Err(e) => {
                    let mut client = client;
                    client.shutdown().await;
                    Err(e)
                }
            }
        });
        let results = futures::future::join_all(connections).await;
        for (server, result) in ctx.servers.iter().zip(results) {
            match result {
                Ok((client, tools)) => {
                    let index = session.clients.len();
                    for tool in tools {
                        let name = namespaced_tool_name(&server.name, &tool.name);
                        if valid_function_name(&name) {
                            session.tools.push(OfferedTool {
                                name,
                                server_index: index,
                                tool,
                                grok_name: String::new(),
                            });
                        } else {
                            tracing::warn!(server = %server.name, tool = %tool.name, "MCP tool name not usable as a function name; skipped");
                        }
                    }
                    session.clients.push((server.name.clone(), client));
                }
                Err(e) => problems.push(format!("{}: {}", server.name, redact(&e.to_string(), &session.secrets))),
            }
        }
        let pairs: Vec<(&str, &str)> = session
            .tools
            .iter()
            .map(|t| {
                (
                    session.clients[t.server_index].0.as_str(),
                    t.tool.name.as_str(),
                )
            })
            .collect();
        let grok_names = grok_tool_names(&pairs);
        for (tool, grok_name) in session.tools.iter_mut().zip(grok_names) {
            tool.grok_name = grok_name;
        }
        (session, problems)
    }

    /// The `tools` field for an OpenAI-compatible chat completion request.
    pub fn openai_tools(&self) -> Vec<Value> {
        self.tools
            .iter()
            .map(|t| {
                let mut parameters = t.tool.input_schema.clone();
                if !parameters.is_object() {
                    parameters = json!({"type": "object", "properties": {}});
                }
                json!({
                    "type": "function",
                    "function": {
                        "name": t.name,
                        "description": t.tool.description.clone().unwrap_or_default(),
                        "parameters": parameters,
                    }
                })
            })
            .collect()
    }

    /// The `tools/list` result for kwnt's MCP gateway. Tools are named `<server>__<tool>` (or
    /// grok's `<server>-<tool>`), so an agent CLI that prefixes its own server name still shows
    /// which server a tool belongs to.
    pub fn gateway_tools(&self, naming: GatewayNaming) -> Vec<Value> {
        self.tools
            .iter()
            .map(|t| {
                let mut schema = t.tool.input_schema.clone();
                if !schema.is_object() {
                    schema = json!({"type": "object", "properties": {}});
                }
                let name = match naming {
                    GatewayNaming::Plain => t.name.strip_prefix("mcp__").unwrap_or(&t.name),
                    GatewayNaming::Grok => &t.grok_name,
                };
                json!({
                    "name": name,
                    "description": t.tool.description.clone().unwrap_or_default(),
                    "inputSchema": schema,
                })
            })
            .collect()
    }

    /// The `mcp__<server>__<tool>` name a gateway tool name stands for; the approval card and
    /// the call record use it. `None` for a grok name the gateway never offered.
    pub fn canonical_name(&self, naming: GatewayNaming, gateway_name: &str) -> Option<String> {
        match naming {
            GatewayNaming::Plain => Some(format!("mcp__{gateway_name}")),
            GatewayNaming::Grok => self
                .tools
                .iter()
                .find(|t| t.grok_name == gateway_name)
                .map(|t| t.name.clone()),
        }
    }

    /// The turn's guard against repeats, for an API turn's own lookups and the end of its steps.
    pub fn repeats(&self) -> &super::repeat_guard::RepeatGuard {
        &self.repeats
    }

    /// Whether the offered tool `name` (`mcp__<server>__<tool>`) says it is read-only; `None`
    /// for a tool this session doesn't offer.
    pub fn read_only(&self, name: &str) -> Option<bool> {
        self.tools.iter().find(|t| t.name == name).map(|t| t.tool.read_only)
    }

    /// Runs one model-requested call: approval first, then the MCP call. The record is also
    /// appended to the turn's `tool_calls`. `call_id` is also the engine's id for the call, the one
    /// its activity step carries (the API driver's).
    pub async fn call(&self, caller: &Caller, call_id: &str, name: &str, raw_arguments: &str) -> CallOutcome {
        self.call_step(caller, call_id, Some(call_id), None, name, raw_arguments).await
    }

    /// [`call`](Self::call) for a call whose engine id, `step_id`, differs from kwnt's `call_id`
    /// (the gateway's), or is unknown: a refusal kwnt notes on its activity step is keyed to it (28q).
    /// `called_as` is the name the engine called `name` under when that differs (grok's, 29g), so
    /// the refusal also finds a step that carries that name and no id.
    pub async fn call_step(
        &self,
        caller: &Caller,
        call_id: &str,
        step_id: Option<&str>,
        called_as: Option<&str>,
        name: &str,
        raw_arguments: &str,
    ) -> CallOutcome {
        let start = Instant::now();
        // tool-call-wall-span: the call's start on the wall clock, so the folded "Used N tools"
        // header can show how long calls that ran at the same time took, not their sum
        let started_at = epoch_ms();
        let arguments: Value = if raw_arguments.trim().is_empty() {
            json!({})
        } else {
            match serde_json::from_str(raw_arguments) {
                Ok(v) => v,
                Err(_) => Value::String(raw_arguments.to_string()),
            }
        };
        // 15c: the same call that already failed 3 times the same way isn't sent (no card either)
        let repeat_key = super::repeat_guard::RepeatGuard::key(name, &arguments);
        if let Some(stopped) = self.repeats.check(&repeat_key) {
            let (server, tool) = super::split_tool_name(name).unwrap_or(("", name));
            let mut record = json!({
                "id": call_id,
                "name": name,
                "server": server,
                "tool": tool,
                "arguments": arguments,
                "status": "error",
                "started_at": started_at,
                "duration_ms": start.elapsed().as_millis() as u64,
                "result": truncate_text(&stopped.text, RECORD_RESULT_MAX_CHARS),
                "repeat_stopped": stopped.count,
            });
            mark_step(&mut record, call_id, step_id);
            let remind = !self.ctx.had_miss();
            self.ctx.record(record.clone());
            self.repeats.result(name, &arguments, false, "error", &stopped.text);
            return CallOutcome {
                text: stopped.text,
                status: "error",
                record,
                remind,
                hint: None,
            };
        }
        let offered = self.tools.iter().find(|t| t.name == name);
        // mac-link: before any card, so nobody is asked about a step their Mac can't take now
        let (mark, away) = match offered {
            Some(t) if arguments.is_object() => match self.clients[t.server_index].1.ready().await {
                Ok(mark) => (mark, None),
                Err(e) => (None, Some(e.to_string())),
            },
            _ => (None, None),
        };
        let (status, text) = match offered {
            None => ("error", format!("Unknown tool {name}.")),
            Some(_) if !arguments.is_object() => ("error", "Tool arguments must be a JSON object.".to_string()),
            Some(_) if away.is_some() => ("error", away.unwrap_or_default()),
            Some(t) => {
                let (server, client) = &self.clients[t.server_index];
                let server_url = self.ctx.servers.iter().find(|s| &s.name == server).and_then(|s| s.url.as_deref());
                let req = ToolApprovalRequest {
                    kwant_id: caller.kwant_id.clone(),
                    kwant_name: caller.kwant_name.clone(),
                    turn_id: caller.turn_id.clone(),
                    tool_name: name.to_string(),
                    server: server.clone(),
                    tool: t.tool.name.clone(),
                    arguments: arguments.clone(),
                    builtin: None,
                    smart: Some(app_tool_verdict(t.tool.read_only, &t.tool.name, &arguments)),
                    // 26h: a paid generation (FLUX, Picsart credits) always asks, also by its address
                    payment: super::payment_floor::credits_reason(server, server_url, &t.tool.name),
                    click: None,
                };
                // B2: a write to a GitHub branch waits for its pre-push card before any card or rule
                // 28k: a push the gate holds shows "Blocked before push" on its step; the bot
                // gets the gate's own text. 28q: on its own step, never on another call of the tool
                let held = || {
                    crate::server::activity::refused_as(&caller.turn_id, name, called_as, step_id, &arguments, super::PREPUSH_BLOCKED_STEP_DETAIL)
                };
                // #1880: the plan waits for the person, so no code edit or commit yet, on any
                // engine (claude, codex, grok and the API engines all call app tools through here),
                // before any card or rule
                let plan_lock =
                    crate::server::plan_lock::check_mcp(&caller.turn_id, server, &t.tool.name, t.tool.read_only, &arguments, self.cwd.as_deref()).await;
                if let Some(why) = plan_lock {
                    tracing::info!(kwant = %caller.kwant_id, turn = %caller.turn_id, tool = %name, "plan lock: refused an app tool call before the plan's approval");
                    crate::server::activity::refused_as(&caller.turn_id, name, called_as, step_id, &arguments, crate::server::plan_lock::STEP_DETAIL);
                    ("denied", why)
                } else {
                    match self.ctx.approver.prepush_gate(&req).await {
                        Err(why) => {
                            held();
                            ("denied", why)
                        }
                        Ok(pass) => {
                            // A push the person's Retry or Override covers skips the ordinary card (0.9.7)
                            // 29o: and a Deny may come with the person's reason
                            let decided = super::hear_deny_reason(async {
                                match &pass.grant {
                                    Some(g) => self.ctx.approver.decide_granted(req, g).await,
                                    None => self.ctx.approver.decide(req).await,
                                }
                            });
                            // mac-link: the call goes to the server that was decided about, no other
                            let ((outcome, reason), decided_for) = super::hear_device_mark(decided).await;
                            let mark = decided_for.or(mark);
                            if !outcome.allowed() {
                                (outcome.record_status(), outcome.refusal(reason.as_deref()))
                            } else if let Some(why) = self.ctx.approver.prepush_use(&pass.overrides).await {
                                held();
                                ("denied", why)
                            } else {
                                match client.call_allowed(&t.tool.name, arguments.clone(), mark.as_deref()).await {
                                    Ok(r) if r.is_error => ("error", r.text),
                                    // 26h: files it returned are saved in the chat and named, never sent as base64.
                                    // kwnt's own tools are not (bot-remembers-minors): read_attachment hands back
                                    // the person's own file, and a screenshot shares itself only when asked, so
                                    // nothing is posted as the bot's new file; the CLI's media hook skips them too
                                    Ok(r) if !super::media::saves_media_for(server) => ("ok", r.text),
                                    Ok(r) => ("ok", super::media::finish(&r, server, server_url, &t.tool.name, self.ctx.media.as_deref()).await),
                                    // Its words are the whole answer, also whether the step ran
                                    Err(e @ McpError::Device(_)) => ("error", e.to_string()),
                                    Err(e) => ("error", format!("Tool call failed: {e}")),
                                }
                            }
                        }
                    }
                }
            }
        };
        let text = redact(&text, &self.secrets);
        self.repeats.after(&repeat_key, status, &text);
        let reads = offered.is_some_and(|t| t.tool.read_only) || crate::server::restart_resume::read_only(name);
        self.repeats.result(name, &arguments, reads, status, &text);
        // cb5a: the watchdog notes a result that tries to steer the bot (it never changes it)
        crate::server::watchdog::saw_result(&caller.turn_id, name, &text);
        // 22t: a call that worked and may have changed something gives the stopped calls their
        // tries again. Read-only by the server's own claim (readOnlyHint) or by its name (the
        // restart classifier's list) changes nothing.
        if status == "ok" && offered.is_some() && !reads {
            self.repeats.changed();
        }
        // 26b: the turn's first call that failed or went unanswered carries the one reminder
        let remind = super::reminds(status) && !self.ctx.had_miss();
        let (server, tool) = super::split_tool_name(name).unwrap_or(("", name));
        let mut record = json!({
            "id": call_id,
            "name": name,
            "server": server,
            "tool": tool,
            "arguments": arguments,
            "status": status,
            "started_at": started_at,
            "duration_ms": start.elapsed().as_millis() as u64,
        });
        if status != "denied" && status != "unanswered" {
            record["result"] = json!(truncate_text(&text, RECORD_RESULT_MAX_CHARS));
        }
        mark_step(&mut record, call_id, step_id);
        self.ctx.record(record.clone());
        // 27e: a filtered read of the home says how to see all of it
        let hint = offered
            .filter(|t| super::home_floor::reported_name(&self.clients[t.server_index].1.server_info).is_some_and(|n| super::home_floor::is_home_assistant(&n)))
            .and_then(|t| super::home_floor::live_context_hint(&t.tool.name, &arguments, status));
        CallOutcome {
            text,
            status,
            record,
            remind,
            hint,
        }
    }

    /// Tells each stdio server which of this session's calls to cancel ([`McpClient::cancel_pending`]).
    pub async fn cancel_pending(&self, reason: &str) {
        for (_, client) in &self.clients {
            client.cancel_pending(reason).await;
        }
    }

    pub async fn shutdown(mut self) {
        for (_, client) in &mut self.clients {
            client.shutdown().await;
        }
    }
}

/// "Ask only when risky" for an MCP tool: read-only tools run, all others ask.
pub fn read_only_verdict(read_only: bool) -> super::SmartVerdict {
    if read_only {
        super::SmartVerdict::Allow("the MCP server marks this tool read-only".into())
    } else {
        super::SmartVerdict::Ask("this MCP tool can change things".into())
    }
}

/// lighter-approvals (rule 7): what a tool's name starts with when it only looks something up.
const LOOKUP_VERBS: &[&str] = &["get", "list", "search", "read", "fetch", "find", "query"];

/// Words in a tool's name that mean it may change, send or pay for something: a lookup name with
/// one of these (`get_and_delete`, `fetchAndSend`) still asks.
const CHANGE_WORDS: &[&str] = &[
    "send", "create", "update", "delete", "remove", "post", "write", "set", "put", "patch", "add",
    "insert", "move", "run", "exec", "execute", "pay", "buy", "purchase", "publish", "upload", "cancel", "archive",
    "merge", "push", "turn", "start", "stop", "toggle", "lock", "unlock", "reply", "invite", "share", "approve",
    "submit", "transfer", "charge", "refund", "deploy", "trigger", "modify", "edit", "rename", "save", "mark",
    "assign", "schedule", "and", "or", "then", "upsert", "sync", "import", "export", "clear", "reset", "revoke",
    "grant", "enable", "disable", "subscribe", "unsubscribe", "forward", "react", "follow", "unfollow", "block",
    "ban", "kick", "mute", "vote", "transcribe", "generate", "render", "invoke", "dispatch", "notify", "sms", "tweet",
];

/// The words of a tool name: split at `_`, `-`, `.`, spaces and camelCase, lowercased.
pub(crate) fn name_words(name: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut word = String::new();
    let mut prev_lower = false;
    for c in name.chars() {
        if !c.is_alphanumeric() {
            if !word.is_empty() {
                words.push(std::mem::take(&mut word));
            }
            prev_lower = false;
            continue;
        }
        if c.is_uppercase() && prev_lower && !word.is_empty() {
            words.push(std::mem::take(&mut word));
        }
        prev_lower = c.is_lowercase() || c.is_ascii_digit();
        word.extend(c.to_lowercase());
    }
    if !word.is_empty() {
        words.push(word);
    }
    words
}

/// lighter-approvals (rule 7): "Ask only when risky" for an app's tool. It runs when the server
/// marks it read-only (`readOnlyHint: true`), or when its name starts with a lookup verb (get,
/// list, search, read, fetch, find, query) and has no word that changes, sends or pays. A web
/// address in its arguments that reaches the local network or this computer still asks, on any
/// port ([`local_address`]). Everything else asks.
pub fn app_tool_verdict(read_only: bool, tool: &str, arguments: &serde_json::Value) -> super::SmartVerdict {
    if let Some(why) = local_address(arguments) {
        return super::SmartVerdict::Ask(why);
    }
    if read_only {
        return read_only_verdict(true);
    }
    let words = name_words(tool);
    let lookup = words.first().is_some_and(|w| LOOKUP_VERBS.contains(&w.as_str()));
    if lookup && !words.iter().skip(1).any(|w| CHANGE_WORDS.contains(&w.as_str())) {
        return super::SmartVerdict::Allow("its name says it only looks something up".into());
    }
    read_only_verdict(false)
}

/// Why an app tool call asks for a web address in its arguments that reaches the local network
/// or this computer, or `None`. Looks two levels deep. Rule 7: any address on this computer asks,
/// whatever its port, so this is [`super::fetch_risk::public_only`] and not `fetch_risk`, whose
/// dev-server exemption lets a loopback port that isn't kwnt's through (and so depended on which
/// port kwnt serves on).
fn local_address(arguments: &serde_json::Value) -> Option<String> {
    local_address_with(arguments, &super::fetch_risk::system_resolve)
}

/// [`local_address`] with the name lookup supplied (tests).
fn local_address_with(arguments: &serde_json::Value, resolve: &dyn Fn(&str, u16) -> Option<Vec<std::net::IpAddr>>) -> Option<String> {
    fn walk(v: &serde_json::Value, depth: u8, resolve: &dyn Fn(&str, u16) -> Option<Vec<std::net::IpAddr>>) -> Option<String> {
        match v {
            serde_json::Value::String(s) => {
                let t = s.trim();
                let lower = t.to_ascii_lowercase();
                (lower.starts_with("http://") || lower.starts_with("https://")).then(|| super::fetch_risk::public_only_with(t, resolve).err()).flatten()
            }
            serde_json::Value::Object(m) if depth < 2 => m.values().find_map(|v| walk(v, depth + 1, resolve)),
            serde_json::Value::Array(a) if depth < 2 => a.iter().find_map(|v| walk(v, depth + 1, resolve)),
            _ => None,
        }
    }
    walk(arguments, 0, resolve)
}

/// Now as epoch milliseconds (0 if the clock reads before 1970).
fn epoch_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// lighter-approvals (rule 7): an app tool named for a lookup runs; send/create/update/delete
    /// and mixed names ask; a local address asks even on a read-only tool.
    #[test]
    fn app_tools_named_for_lookups_run() {
        let args = serde_json::json!({});
        for name in ["get_issue", "listRepos", "search", "read_file", "fetch_page", "find-user", "query_db", "GetLiveContext", "list_open_issues"] {
            assert!(app_tool_verdict(false, name, &args).is_allowed(), "{name}");
        }
        for name in ["send_email", "create_issue", "update_page", "delete_row", "get_and_delete", "fetchAndSend", "post", "getaway", "HassTurnOn", "get_or_create_user", "list_and_archive"] {
            assert!(!app_tool_verdict(false, name, &args).is_allowed(), "{name}");
        }
        assert!(app_tool_verdict(true, "do_anything", &args).is_allowed(), "readOnlyHint");
        let local = serde_json::json!({"url": "http://127.0.0.1:8080/admin"});
        assert!(!app_tool_verdict(true, "fetch", &local).is_allowed(), "this computer keeps asking");
        let nested = serde_json::json!({"req": {"url": "http://localhost/"}});
        assert!(!app_tool_verdict(false, "get_page", &nested).is_allowed());
    }

    /// Rule 7: an address on this computer asks for an app tool on any port. Before, the
    /// WebFetch dev-server exemption let a loopback port through unless it was kwnt's own, so
    /// the answer for `127.0.0.1:8080` hung on which port kwnt served on (Windows CI, #1712).
    /// No lookup: every case here is an IP or answered by `offline`.
    #[test]
    fn app_tool_local_addresses_ask_on_any_port() {
        let offline = |name: &str, _port: u16| -> Option<Vec<std::net::IpAddr>> {
            match name {
                "localhost" => Some(vec!["127.0.0.1".parse().unwrap()]),
                "api.example.com" => Some(vec!["93.184.216.34".parse().unwrap()]),
                _ => None,
            }
        };
        for url in [
            "http://127.0.0.1:5173/",
            "http://127.0.0.1:3000/admin",
            "http://localhost:5173/",
            "http://[::1]:8000/",
            "http://0.0.0.0:9000/",
            "http://2130706433:4000/",
            "http://192.168.1.1/",
            "http://169.254.169.254/latest/meta-data",
            "http://127.0.0.1:8799/api/settings",
        ] {
            let args = serde_json::json!({ "url": url });
            assert!(local_address_with(&args, &offline).is_some(), "{url}");
        }
        for url in ["https://93.184.216.34/weather", "https://api.example.com/v1/x"] {
            let args = serde_json::json!({ "url": url });
            assert_eq!(local_address_with(&args, &offline), None, "{url}");
        }
    }

    /// run-details-once (#1810): a gateway call's record carries the engine's id as `step_id`
    /// only when it differs from kwant's own id.
    #[test]
    fn record_carries_step_id_only_when_it_differs() {
        let mut r = json!({ "id": "kw-1" });
        mark_step(&mut r, "kw-1", Some("toolu_9"));
        assert_eq!(r["step_id"], "toolu_9");
        for step in [Some("kw-1"), Some(""), None] {
            let mut r = json!({ "id": "kw-1" });
            mark_step(&mut r, "kw-1", step);
            assert!(r.get("step_id").is_none(), "{step:?}");
        }
    }

    #[test]
    fn grok_names_have_no_double_underscore() {
        let names = grok_tool_names(&[
            ("alpha", "alpha_ping"),
            ("gh", "create__issue"),
            ("a-b", "x__y___z_"),
        ]);
        assert_eq!(names, ["alpha-alpha_ping", "gh-create_issue", "a-b-x_y_z_"]);
        assert!(names.iter().all(|n| !n.contains("__")));
    }

    #[test]
    fn grok_name_collisions_get_unique_suffixes() {
        let names = grok_tool_names(&[
            ("a", "b-c"),
            ("a-b", "c"),    // same base as the first
            ("gh", "x__y"),  // `gh-x_y`
            ("gh", "x_y"),   // same base
            ("gh", "x_y-2"), // the suffix the previous one would naively get
            ("a", "b-c"),    // a third `a-b-c`
        ]);
        assert_eq!(
            names,
            ["a-b-c", "a-b-c-2", "gh-x_y", "gh-x_y-3", "gh-x_y-2", "a-b-c-3"]
        );
        let unique: std::collections::HashSet<_> = names.iter().collect();
        assert_eq!(unique.len(), names.len());
        assert!(names.iter().all(|n| !n.contains("__")));
    }
}
