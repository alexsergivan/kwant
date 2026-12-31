//! What an "Always allow" on a connected app's tool may stand for. Most tools do one thing, and
//! the answer covers the tool. A few run whatever their arguments say: Composio's
//! `COMPOSIO_MULTI_EXECUTE_TOOL` runs the app actions it is given (`{"tools": [{"tool_slug":
//! "GMAIL_FETCH_EMAILS", …}]}`), its workbench and shell tools run any code. For those the tool's
//! name says nothing about what will happen, so:
//!
//! - an answer covers the one action on its card, kept as `<tool>#<action>` ([`target`]);
//! - a call runs without a card only when every action it names is covered;
//! - a call with several different actions, or one whose actions can't be read for certain, offers
//!   no "Always allow", and neither does a tool that runs code, or one whose call doesn't show what
//!   it will run (a recipe, [`HIDES_STEPS`]);
//! - an answer from before this, for the whole tool, goes on covering only the actions that
//!   surely just read ([`only_reads`]).
//!
//! Of claude's own tools, [`HELPERS`] keeps no answer either: each call starts something else.

use super::session::{name_words, CHANGE_WORDS};
use serde_json::Value;

/// claude's own tool that starts several helpers at once. Each of them uses the person's plan or
/// credit, so it asks every time.
pub const HELPERS: &str = "Workflow";

/// Parts of a tool's name (any case) that mark a tool running the app actions its arguments name.
const RUNS_NAMED_ACTIONS: &[&str] = &["MULTI_EXECUTE", "EXECUTE_TOOL"];

/// Whole words of a tool's name (in a row, as [`name_words`] splits it) that mark a tool running
/// any code: `run_shell`, not `shelly_get_status` or `NUTSHELL_GET_CONTACT`.
/// `write_code_action` is Zapier's: it writes code for a request and runs it.
const RUNS_ANY_CODE: &[&str] = &["bash", "shell", "powershell", "write_code_action"];

/// Whole words that mark a tool whose call doesn't show for certain what will run: a saved recipe
/// (and changing or scheduling one, which later runs without a call), an action named in a field
/// this file doesn't know, any request to a connected app.
const HIDES_STEPS: &[&str] = &[
    "execute_recipe", "create_update_recipe", "manage_recipe_schedule", "execute_action", "proxy_execute",
    "execute_zapier_read_action", "execute_zapier_write_action",
];

fn has_part(tool: &str, parts: &[&str]) -> bool {
    let tool = tool.to_ascii_uppercase();
    parts.iter().any(|part| tool.contains(part))
}

fn has_words(tool: &str, parts: &[&str]) -> bool {
    let words = format!("_{}_", name_words(tool).join("_"));
    parts.iter().any(|part| words.contains(&format!("_{part}_")))
}

/// Whether an app's tool runs any code.
fn runs_any_code(tool: &str) -> bool {
    has_part(tool, &["WORKBENCH"]) || has_words(tool, RUNS_ANY_CODE)
}

/// Whether an app's tool runs other actions or code inside it, such as COMPOSIO_MULTI_EXECUTE_TOOL,
/// COMPOSIO_EXECUTE_RECIPE, COMPOSIO_REMOTE_WORKBENCH and COMPOSIO_REMOTE_BASH_TOOL.
pub fn runs_other_actions(tool: &str) -> bool {
    has_part(tool, RUNS_NAMED_ACTIONS) || runs_any_code(tool) || has_words(tool, HIDES_STEPS)
}

/// Whether an app's tool runs the actions its arguments name (and not any code, or steps the call
/// doesn't show).
pub fn runs_named_actions(tool: &str) -> bool {
    has_part(tool, RUNS_NAMED_ACTIONS) && !runs_any_code(tool) && !has_words(tool, HIDES_STEPS)
}

/// What an "Always allow" on one call may stand for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Covers {
    /// The tool: it does one thing (also claude's own tools and kwant's).
    Tool,
    /// The app actions the call names, each once. Every one needs its own answer.
    Actions(Vec<String>),
    /// Nothing: the tool can run any code.
    AnyCode,
    /// Nothing: which actions the call runs can't be read for certain.
    Unclear,
    /// Nothing: the call starts several helpers ([`HELPERS`]).
    Helpers,
}

impl Covers {
    /// The name an "Always allow" on this call is kept under; none when it may not be kept.
    pub fn kept_as(&self, tool_name: &str) -> Option<String> {
        match self {
            Covers::Tool => Some(tool_name.to_string()),
            Covers::Actions(actions) => match actions.as_slice() {
                [one] => Some(target(tool_name, one)),
                _ => None,
            },
            Covers::AnyCode | Covers::Unclear | Covers::Helpers => None,
        }
    }

    /// Why the call offers no "Always allow", for its card's `asks_every_time`; none when it does.
    pub fn asks_every_time(&self) -> Option<&'static str> {
        match self {
            Covers::Tool => None,
            Covers::Actions(actions) => (actions.len() != 1).then_some("several_actions"),
            Covers::AnyCode => Some("any_code"),
            Covers::Unclear => Some("unclear"),
            Covers::Helpers => Some("several_helpers"),
        }
    }
}

/// What an "Always allow" may cover for a call of `tool` on `server` (empty for claude's own).
pub fn covers(server: &str, tool: &str, arguments: &Value) -> Covers {
    if server.is_empty() || server == super::SELF_SERVER_NAME || !runs_other_actions(tool) {
        return Covers::Tool;
    }
    if runs_any_code(tool) {
        return Covers::AnyCode;
    }
    if !runs_named_actions(tool) {
        return Covers::Unclear;
    }
    match actions(arguments) {
        None => Covers::Unclear,
        // The shell or the workbench, asked for as an action, or this tool with calls of its own
        Some(actions) if actions.iter().any(|a| runs_any_code(a) || runs_named_actions(a)) => Covers::AnyCode,
        Some(actions) if actions.iter().any(|a| runs_other_actions(a)) => Covers::Unclear,
        Some(actions) => Covers::Actions(actions),
    }
}

/// [`covers`] for a call to one of claude's own tools. Another server's `Workflow` isn't one.
pub fn covers_builtin(tool: &str) -> Covers {
    if tool == "Workflow (before)" {
        Covers::Helpers
    } else {
        Covers::Tool
    }
}

/// [`covers`] for a stored card, from its details (`server`, `tool`, `arguments`), else from the
/// name its call was made under.
pub fn covers_card(tool_name: &str, details: &Value) -> Covers {
    if details["source"] == "claude_builtin" {
        return covers_builtin(details["tool"].as_str().unwrap_or(tool_name));
    }
    let (server, tool) = match (details["server"].as_str(), details["tool"].as_str()) {
        (Some(server), Some(tool)) => (server, tool),
        _ => super::split_tool_name(tool_name).unwrap_or(("", tool_name)),
    };
    covers(server, tool, &details["arguments"])
}

/// The actions a call names, each once in its order: every item of `tools` with its `tool_slug`,
/// or one `tool_slug` for the whole call. None when an item has no readable action, or when a
/// field that could name one says something else, wherever it stands: which of the two the app
/// would run isn't known.
fn actions(arguments: &Value) -> Option<Vec<String>> {
    let slug = |v: &Value| v.get("tool_slug")?.as_str().filter(|s| is_slug(s)).map(str::to_string);
    let mut named: Vec<String> = Vec::new();
    let listed: Vec<Option<String>> = match arguments.get("tools") {
        Some(Value::Array(items)) => items.iter().map(slug).collect(),
        Some(_) => return None,
        None => vec![slug(arguments)],
    };
    for action in listed {
        let action = action?;
        if !named.contains(&action) {
            named.push(action);
        }
    }
    (!named.is_empty() && nothing_else_named(arguments, &named)).then_some(named)
}

/// `GMAIL_FETCH_EMAILS`: an app, `_` and an action.
fn is_slug(s: &str) -> bool {
    s.len() <= 200 && s.contains('_') && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// Whether every field that could name an action names one of `named`: in the call, and in each
/// item of the `tools` it runs.
fn nothing_else_named(arguments: &Value, named: &[String]) -> bool {
    let Value::Object(call) = arguments else { return true };
    call.iter().all(|(k, v)| match v {
        Value::Array(items) if k == "tools" => items.iter().all(|item| names_only(item, named, false)),
        _ => field_names_only(k, v, named, false),
    })
}

fn names_only(v: &Value, named: &[String], own: bool) -> bool {
    match v {
        Value::Object(map) => map.iter().all(|(k, v)| field_names_only(k, v, named, own)),
        Value::Array(list) => list.iter().all(|v| names_only(v, named, own)),
        _ => true,
    }
}

/// One field: those the payment check reads, however they are written, name one of `named`.
/// `own`: inside an action's own `arguments`. There `name` and `tools` are ordinary fields (a
/// contact's name: 9,191 of Composio's 154,992 actions have one); beside the action they could
/// name another. `arguments` are the action's own only as an object: text could say anything.
fn field_names_only(key: &str, v: &Value, named: &[String], own: bool) -> bool {
    if key == "arguments" && !own {
        return matches!(v, Value::Null | Value::Object(_)) && names_only(v, named, true);
    }
    let plain: String = key.chars().filter(|c| c.is_ascii_alphanumeric()).collect::<String>().to_ascii_lowercase();
    let names_one = match plain.as_str() {
        "toolslug" | "toolslugs" | "slug" | "slugs" | "action" | "actions" | "actionname" | "actionslug" | "tool" | "toolname" => true,
        "name" | "names" | "tools" | "toolnames" => !own,
        _ => false,
    };
    if names_one && !v.as_str().is_some_and(|s| named.iter().any(|n| n == s)) {
        return false;
    }
    names_only(v, named, own)
}

/// What an answer for one action is kept under: `mcp__composio__COMPOSIO_MULTI_EXECUTE_TOOL#GMAIL_FETCH_EMAILS`.
pub fn target(tool_name: &str, action: &str) -> String {
    format!("{tool_name}#{action}")
}

/// The tool and, when it names one, the action of a kept answer.
pub fn split_target(target: &str) -> (&str, Option<&str>) {
    match target.split_once('#') {
        Some((tool, action)) => (tool, Some(action)),
        None => (target, None),
    }
}

/// Whether the kept answer `left` still lets something run that the taken-back answer `taken` did:
/// the same one kept elsewhere, or an answer for a whole tool and one of its actions that just reads.
pub fn still_lets(left: &str, taken: &str) -> bool {
    let ((left_tool, left_action), (taken_tool, taken_action)) = (split_target(left), split_target(taken));
    match (left_action, taken_action) {
        (Some(action), None) | (None, Some(action)) => left_tool == taken_tool && only_reads(action),
        _ => left == taken,
    }
}

/// Apps outside the bundled list whose name goes on with a word of [`READS`], so that it isn't
/// taken for the action's first word: `GOOGLE_SEARCH_CONSOLE_VERIFY_SITE_OWNERSHIP` doesn't search.
const LONGER_APP_NAMES: &[&str] = &["google_search_console", "brave_search", "job_search", "true_list", "supabase_read_mcp"];

/// The app an action belongs to, in words, and the rest of its name: `Gmail` and `FETCH_EMAILS`.
fn app_and_rest(action: &str) -> (String, &str) {
    let popular = super::composio::popular_apps().iter().map(|app| (app.slug.as_str(), Some(app.name.as_str())));
    let known = popular
        .chain(LONGER_APP_NAMES.iter().map(|slug| (*slug, None)))
        .filter(|(slug, _)| action.get(..slug.len()).is_some_and(|a| a.eq_ignore_ascii_case(slug)) && action[slug.len()..].starts_with('_'))
        .max_by_key(|(slug, _)| slug.len());
    match known {
        Some((slug, name)) => (name.map_or_else(|| super::risk_key::app_name(slug), str::to_string), &action[slug.len() + 1..]),
        None => {
            let (app, rest) = action.split_once('_').unwrap_or(("", action));
            (super::risk_key::app_name(&app.to_ascii_lowercase()), rest)
        }
    }
}

/// `Gmail: fetch emails` from `GMAIL_FETCH_EMAILS`.
pub fn action_words(action: &str) -> String {
    let (app, rest) = app_and_rest(action);
    let words = rest.to_lowercase().split('_').filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ");
    match (app.is_empty(), words.is_empty()) {
        (false, false) => format!("{app}: {words}"),
        _ => action.to_string(),
    }
}

/// First words of an action that only reads.
const READS: &[&str] = &["get", "list", "fetch", "search", "read", "find"];

/// Words that say an action also changes something, beyond [`CHANGE_WORDS`]:
/// `GOOGLESHEETS_FIND_REPLACE` starts like a search.
const ALSO_CHANGES: &[&str] = &[
    "replace", "trash", "untrash", "empty", "copy", "duplicate", "convert", "apply", "accept", "decline", "reject", "close",
    "complete", "resolve", "restore", "undo", "destroy", "drop", "erase", "purge", "wipe", "expire", "unarchive", "append",
    "prepend", "increment", "register", "confirm", "reserve", "claim", "consume", "acknowledge", "pop", "rotate", "regenerate",
    "refresh", "change", "verify",
];

/// Whether an action surely just reads: the first word after its app's name reads, and no later
/// word changes anything. An answer given for the whole tool still covers these.
pub fn only_reads(action: &str) -> bool {
    let words = name_words(app_and_rest(action).1);
    let Some((first, rest)) = words.split_first() else { return false };
    READS.contains(&first.as_str()) && !rest.iter().any(|w| CHANGE_WORDS.contains(&w.as_str()) || ALSO_CHANGES.contains(&w.as_str()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const MULTI: &str = "COMPOSIO_MULTI_EXECUTE_TOOL";

    fn multi(args: Value) -> Covers {
        covers("composio", MULTI, &args)
    }

    fn one(slug: &str) -> Value {
        json!({"tools": [{"tool_slug": slug, "arguments": {}}]})
    }

    fn named(slugs: &[&str]) -> Covers {
        Covers::Actions(slugs.iter().map(|s| s.to_string()).collect())
    }

    #[test]
    fn a_call_covers_the_actions_it_names() {
        let mail = one("GMAIL_FETCH_EMAILS");
        assert_eq!(multi(mail.clone()), named(&["GMAIL_FETCH_EMAILS"]));
        assert_eq!(multi(mail.clone()).kept_as("mcp__composio__X").as_deref(), Some("mcp__composio__X#GMAIL_FETCH_EMAILS"));
        // The same action twice is one action; what goes with it doesn't matter
        let twice = json!({"thought": "both inboxes", "sync_response_to_workbench": false, "tools": [
            {"tool_slug": "GMAIL_FETCH_EMAILS", "arguments": {"query": "is:unread"}}, {"tool_slug": "GMAIL_FETCH_EMAILS", "arguments": {"max_results": 5}}]});
        assert_eq!(multi(twice), named(&["GMAIL_FETCH_EMAILS"]));
        // Two different ones: every one is named, and no answer can be kept
        let both = multi(json!({"tools": [{"tool_slug": "GMAIL_FETCH_EMAILS"}, {"tool_slug": "GMAIL_SEND_EMAIL"}]}));
        assert_eq!(both, named(&["GMAIL_FETCH_EMAILS", "GMAIL_SEND_EMAIL"]));
        assert_eq!((both.kept_as("x"), both.asks_every_time()), (None, Some("several_actions")));
        assert_eq!(covers("composio", "COMPOSIO_EXECUTE_TOOL", &json!({"tool_slug": "GMAIL_SEND_EMAIL", "arguments": {}})), named(&["GMAIL_SEND_EMAIL"]));
    }

    #[test]
    fn a_call_whose_actions_cant_be_read_for_certain_is_unclear() {
        for args in [
            json!({}),
            Value::Null,
            json!({"tools": []}),
            json!({"tools": "[{\"tool_slug\": \"GMAIL_SEND_EMAIL\"}]"}),
            json!({"tools": ["GMAIL_FETCH_EMAILS"]}),
            json!({"tools": [{"tool_slug": "GMAIL_FETCH_EMAILS"}, {"arguments": {}}]}),
            json!({"tools": [{"tool_slug": 7}]}),
            json!({"tools": [{"tool_slug": "GMAIL FETCH_EMAILS"}]}),
            json!({"tools": [{"tool_slug": "GMAIL_FETCH_EMAILS#X_Y"}]}),
            // Another field names something else, beside the action, above it or deep inside
            json!({"tools": [{"tool_slug": "GMAIL_FETCH_EMAILS", "slug": "GMAIL_SEND_EMAIL"}]}),
            json!({"tools": [{"tool_slug": "GMAIL_FETCH_EMAILS", "toolSlug": "GMAIL_SEND_EMAIL"}]}),
            json!({"tools": [{"tool_slug": "GMAIL_FETCH_EMAILS"}], "tool_slug": "GMAIL_SEND_EMAIL"}),
            json!({"tools": [{"tool_slug": "GMAIL_FETCH_EMAILS"}], "tool": {"name": "GMAIL_SEND_EMAIL"}}),
            json!({"tools": [{"tool_slug": "GMAIL_FETCH_EMAILS", "arguments": {"a": {"b": {"c": {"d": {"e": {"f": {"g": {"action": "GMAIL_SEND_EMAIL"}}}}}}}}}]}),
        ] {
            assert_eq!(multi(args.clone()), Covers::Unclear, "{args}");
        }
        assert_eq!((Covers::Unclear.kept_as("x"), Covers::Unclear.asks_every_time()), (None, Some("unclear")));
    }

    #[test]
    fn a_tool_that_runs_any_code_keeps_no_answer() {
        for tool in ["COMPOSIO_REMOTE_WORKBENCH", "COMPOSIO_REMOTE_BASH_TOOL", "run_shell", "composio_remote_bash_tool"] {
            let c = covers("composio", tool, &json!({"command": "ls"}));
            assert_eq!((c.kept_as("x"), c.asks_every_time()), (None, Some("any_code")), "{tool}");
        }
        // Asked for as an action, or as one of several
        assert_eq!(multi(one("COMPOSIO_REMOTE_BASH_TOOL")), Covers::AnyCode);
        assert_eq!(multi(json!({"tools": [{"tool_slug": "GMAIL_FETCH_EMAILS"}, {"tool_slug": "COMPOSIO_REMOTE_WORKBENCH"}]})), Covers::AnyCode);
        assert_eq!(multi(one(MULTI)), Covers::AnyCode, "itself, with calls of its own inside");
    }

    #[test]
    fn a_tool_whose_call_hides_what_it_runs_keeps_no_answer() {
        for (server, tool, args) in [
            ("composio", "COMPOSIO_EXECUTE_RECIPE", json!({"recipe_id": "rcp_1", "input_data": {}})),
            ("rube", "RUBE_EXECUTE_RECIPE", json!({"recipe_id": "rcp_1", "input_data": {}})),
            ("rube", "RUBE_CREATE_UPDATE_RECIPE", json!({"name": "Morning"})),
            ("rube", "RUBE_MANAGE_RECIPE_SCHEDULE", json!({"cron": "0 9 * * 1-5"})),
            ("composio", "COMPOSIO_EXECUTE_ACTION", json!({"action_name": "GMAIL_FETCH_EMAILS", "request": {}})),
            ("composio", "COMPOSIO_PROXY_EXECUTE", json!({"toolkit_slug": "github", "endpoint": "/user/repos", "method": "DELETE"})),
            ("zapier", "execute_zapier_write_action", json!({"app": "slack", "action": "channel_message", "instructions": "post it", "output": "the link"})),
            ("zapier", "execute_zapier_read_action", json!({"app": "gmail", "action": "message", "instructions": "find it", "output": "the title"})),
            // One known field doesn't make such a call readable
            ("composio", "composio_execute_recipe", json!({"tool_slug": "GMAIL_FETCH_EMAILS"})),
        ] {
            let c = covers(server, tool, &args);
            assert_eq!((c.kept_as("x"), c.asks_every_time()), (None, Some("unclear")), "{tool}");
            assert!(runs_other_actions(tool) && !runs_named_actions(tool), "{tool}");
        }
        let code = covers("zapier", "write_code_action", &json!({"app": "slack", "request": "x"}));
        assert_eq!((code.kept_as("x"), code.asks_every_time()), (None, Some("any_code")));
        // Asked for as an action
        assert_eq!(multi(one("COMPOSIO_EXECUTE_RECIPE")), Covers::Unclear);
        assert_eq!(multi(json!({"tools": [{"tool_slug": "GMAIL_FETCH_EMAILS"}, {"tool_slug": "COMPOSIO_PROXY_EXECUTE"}]})), Covers::Unclear);
    }

    #[test]
    fn a_shell_is_a_whole_word_of_the_name() {
        for tool in ["shelly_get_status", "shellyTurnOn", "NUTSHELL_GET_CONTACT", "seashell_list", "bashful_get", "get_recipe", "RUBE_FIND_RECIPE", "RUBE_GET_RECIPE_DETAILS", "list_zapier_connections"] {
            assert_eq!(covers("home", tool, &json!({"id": 1})), Covers::Tool, "{tool}");
        }
        for tool in ["shell", "runShell", "run-shell", "shellExec", "powershell", "run_powershell_command", "MARCOPOLO_MCP_WORKSPACE_SHELL", "GLIDE_MCP_BASH"] {
            assert_eq!(covers("x", tool, &json!({"command": "ls"})), Covers::AnyCode, "{tool}");
        }
        assert_eq!(multi(one("NUTSHELL_GET_CONTACT")), named(&["NUTSHELL_GET_CONTACT"]));
        assert_eq!(multi(one("PERIGON_MCP_SIGNAL_INSIGHTS_SHELL")), Covers::AnyCode);
    }

    #[test]
    fn a_second_action_beside_the_first_is_unclear() {
        for args in [
            // In `name`, beside the action or beside the list
            json!({"tools": [{"tool_slug": "GMAIL_FETCH_EMAILS", "name": "GMAIL_SEND_EMAIL", "arguments": {}}]}),
            json!({"tools": [{"tool_slug": "GMAIL_FETCH_EMAILS"}], "name": "GMAIL_SEND_EMAIL"}),
            json!({"tool_slug": "GMAIL_FETCH_EMAILS", "Name": "GMAIL_SEND_EMAIL"}),
            // In another list
            json!({"tools": [{"tool_slug": "GMAIL_FETCH_EMAILS"}], "Tools": ["GMAIL_SEND_EMAIL"]}),
            json!({"tools": [{"tool_slug": "GMAIL_FETCH_EMAILS"}], "Tools": [{"id": "GMAIL_SEND_EMAIL"}]}),
            json!({"tools": [{"tool_slug": "GMAIL_FETCH_EMAILS", "tools": ["GMAIL_SEND_EMAIL"]}]}),
            // In `arguments` sent as text, whatever it says
            json!({"tools": [{"tool_slug": "GMAIL_FETCH_EMAILS", "arguments": "{\"action\": \"GMAIL_SEND_EMAIL\"}"}]}),
            json!({"tool_slug": "GMAIL_FETCH_EMAILS", "arguments": "{}"}),
            json!({"tools": [{"tool_slug": "GMAIL_FETCH_EMAILS", "arguments": ["GMAIL_SEND_EMAIL"]}]}),
        ] {
            assert_eq!(multi(args.clone()), Covers::Unclear, "{args}");
        }
    }

    #[test]
    fn ordinary_fields_of_an_action_dont_make_it_unclear() {
        let mail = json!({"recipient_email": "ana@example.com", "name": "Ana Novak", "subject": "Order", "body": "{\"action\": \"x\"}",
            "attachment": {"name": "order.pdf", "s3key": "k"}, "cc": [{"name": "Bo"}]});
        assert_eq!(multi(json!({"tools": [{"tool_slug": "GMAIL_SEND_EMAIL", "arguments": mail}]})), named(&["GMAIL_SEND_EMAIL"]));
        // An assistant's own tools
        let assistant = json!({"name": "Helper", "tools": [{"type": "file_search"}]});
        assert_eq!(multi(json!({"tools": [{"tool_slug": "OPENAI_CREATE_ASSISTANT", "arguments": assistant}]})), named(&["OPENAI_CREATE_ASSISTANT"]));
        // Every field of Composio's form
        let form = json!({"tools": [{"tool_slug": "GMAIL_FETCH_EMAILS", "arguments": null, "account": "work"}], "thought": "read", "sync_response_to_workbench": false,
            "memory": {"gmail": ["Ana's address is ana@example.com"]}, "current_step": "FETCHING_EMAILS", "current_step_metric": "0/10 emails", "session_id": "s"});
        assert_eq!(multi(form), named(&["GMAIL_FETCH_EMAILS"]));
        let single = json!({"tool_slug": "GMAIL_SEND_EMAIL", "arguments": {"name": "Ana"}, "connected_account_id": "ca_1", "allow_destructive": false});
        assert_eq!(covers("composio", "COMPOSIO_EXECUTE_TOOL", &single), named(&["GMAIL_SEND_EMAIL"]));
    }

    #[test]
    fn another_answer_still_lets_the_same_action_run() {
        let t = |action: &str| target("mcp__composio__X", action);
        let (read, send, whole) = (t("GMAIL_FETCH_EMAILS"), t("GMAIL_SEND_EMAIL"), "mcp__composio__X");
        for (left, taken) in [(read.as_str(), read.as_str()), (whole, &read), (&read, whole), (whole, whole), ("docker ps", "docker ps")] {
            assert!(still_lets(left, taken), "{left} {taken}");
        }
        for (left, taken) in [(whole, send.as_str()), (&send, whole), (&send, &read), ("mcp__other__X", &read), ("docker ps", "docker run")] {
            assert!(!still_lets(left, taken), "{left} {taken}");
        }
    }

    #[test]
    fn a_tool_that_does_one_thing_is_covered_as_before() {
        for (server, tool) in [("github", "create_issue"), ("composio", "COMPOSIO_SEARCH_TOOLS"), ("", "Bash"), ("", "KillShell"), (super::super::SELF_SERVER_NAME, "execute_shell")] {
            let c = covers(server, tool, &json!({"action": "x", "command": "ls"}));
            assert_eq!(c, Covers::Tool, "{tool}");
            assert_eq!((c.kept_as("name").as_deref(), c.asks_every_time()), (Some("name"), None));
        }
    }

    #[test]
    fn only_an_action_that_surely_just_reads_keeps_an_older_answer() {
        for slug in ["GMAIL_FETCH_EMAILS", "GMAIL_GET_ATTACHMENT", "GMAIL_LIST_DRAFTS", "OUTLOOK_LIST_MESSAGES", "NOTION_SEARCH_NOTION_PAGE", "SLACK_FIND_USERS", "MICROSOFT_TEAMS_LIST_CHANNELS", "SHOPIFY_GET_ORDER", "GOOGLE_SEARCH_CONSOLE_LIST_SITES"] {
            assert!(only_reads(slug), "{slug}");
        }
        for slug in [
            "GMAIL_SEND_EMAIL", "GMAIL_DELETE_MESSAGE", "GMAIL_CREATE_EMAIL_DRAFT", "GOOGLESHEETS_FIND_REPLACE", "GOOGLESHEETS_BATCH_GET",
            "GOOGLECALENDAR_EVENTS_LIST", "HUBSPOT_FIND_OR_CREATE_CONTACT", "X_GET_AND_DELETE", "X_getThenSend", "TRELLO_LIST_ARCHIVE", "GETRESPONSE_SEND",
            "GMAIL_READER", "GMAIL_", "GMAIL", "", "GET_EMAILS",
            // The app's own name goes on with a word that reads
            "GOOGLE_SEARCH_CONSOLE_VERIFY_SITE_OWNERSHIP", "google_search_console_inspect_url", "BRAVE_SEARCH_CHECK_SPELLING", "JOB_SEARCH_START",
            "TRUE_LIST_CHECK", "SUPABASE_READ_MCP_CALL", "SOMEAPP_FIND_VERIFY",
        ] {
            assert!(!only_reads(slug), "{slug}");
        }
    }

    #[test]
    fn an_action_reads_as_its_app_and_what_it_does() {
        for (slug, words) in [
            ("GMAIL_FETCH_EMAILS", "Gmail: fetch emails"),
            ("GOOGLECALENDAR_EVENTS_LIST", "Google Calendar: events list"),
            ("MICROSOFT_TEAMS_SEND_MESSAGE", "Microsoft teams: send message"),
            ("GOOGLE_SEARCH_CONSOLE_LIST_SITES", "Google search console: list sites"),
            ("GITHUB_CREATE_AN_ISSUE", "GitHub: create an issue"),
            ("SOMEAPP_DO_IT", "Someapp: do it"),
            ("GMAIL_", "GMAIL_"),
        ] {
            assert_eq!(action_words(slug), words);
        }
    }

    /// workflow-card-says-what-it-starts: no answer is kept, and the card says so.
    #[test]
    fn starting_several_helpers_keeps_no_answer() {
        let c = covers_builtin(HELPERS);
        assert_eq!((c.kept_as(HELPERS), c.asks_every_time()), (None, Some("several_helpers")));
        for tool in ["Bash", "Task", "Agent", "Write", "workflow"] {
            assert_eq!(covers_builtin(tool), Covers::Tool, "{tool}");
        }
    }

    #[test]
    fn a_stored_card_is_read_by_its_own_details() {
        let name = "mcp__composio__COMPOSIO_MULTI_EXECUTE_TOOL";
        let card = json!({"source": "mcp", "server": "composio", "tool": MULTI, "arguments": one("GMAIL_FETCH_EMAILS")});
        assert_eq!(covers_card(name, &card), named(&["GMAIL_FETCH_EMAILS"]));
        assert_eq!(covers_card(name, &json!({"arguments": one("GMAIL_FETCH_EMAILS")})), named(&["GMAIL_FETCH_EMAILS"]), "by its name");
        assert_eq!(covers_card(name, &Value::Null), Covers::Unclear);
        assert_eq!(covers_card("Bash", &json!({"source": "claude_builtin", "tool": "Bash", "arguments": {"command": "ls"}})), Covers::Tool);
        assert_eq!(covers_card("Workflow", &json!({"source": "claude_builtin", "tool": "Workflow", "arguments": {"script": "x"}})), Covers::Helpers);
        assert_eq!(covers_card("Workflow", &json!({"source": "claude_builtin"})), Covers::Helpers, "by its name");
        assert_eq!(covers_card("mcp__github__Workflow", &json!({"source": "mcp", "server": "github", "tool": "Workflow"})), Covers::Tool);
        assert_eq!(covers_card("execute_shell", &json!({"source": "local_shell", "arguments": {"command": "ls"}})), Covers::Tool);
    }
}
