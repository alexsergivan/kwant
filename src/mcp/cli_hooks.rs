//! 21d: on the claude engine, the CLI's own tools (Bash, Read, WebFetch…) stop repeating a call
//! that keeps failing.
//!
//! kwnt only sees a built-in call's permission prompt, never its result, and claude allows some
//! calls (Read, Grep…) without asking at all. So the turn's one `--settings` gets three command
//! hooks that post claude's hook payload to [`hook_url`] for this turn's token:
//! - `PreToolUse`: kwnt checks the turn's [`RepeatGuard`]; on a stop it answers
//!   `permissionDecision: "deny"` with the same [`stop_text`](super::repeat_guard::stop_text) as
//!   kwnt's own tools (18a), so the model reads the same words. Claude runs PreToolUse before its
//!   permission check, so a stopped call never shows a card.
//! - `PostToolUse` (claude 2.1.325: a call that worked) clears the call. 22t: when that call
//!   changed something ([`changes_something`]: an edit, or a shell command that isn't stopped and
//!   may write, 23b), every stopped call gets its tries again ([`RepeatGuard::changed`]), so a fixed test runs.
//! - `PostToolUseFailure` (a call that failed, with its `error` text, e.g. `"Exit code 1\n…"`)
//!   counts one more identical failure. A call claude or the person denied fires neither event.
//!
//! 26h D3: claude also calls the bot's own MCP servers itself (`--mcp-config`), so kwnt never sees
//! their results either. With a chat to save files in, one more `PostToolUse` hook for `mcp__…`
//! tools posts the result; kwnt saves its pictures, audio and video in the chat (and FLUX's
//! delivery links, [`super::media::finish_claude`]) and answers `updatedMCPToolOutput`, so the
//! model reads "Image saved in this chat as …" instead of the base64. That hook waits longer
//! ([`MEDIA_HOOK_SECS`]): a delivery download may take up to a minute.
//!
//! Before a command (Bash, PowerShell), a file write and the bot's own MCP servers' tools the hook also answers `ask` ([`asks`])
//! for a call kwnt has a question about (a payment, a production step, a lock, a bot's tool settings),
//! and when kwnt gives no answer in time it says `ask` by itself ([`asking_command`], on Windows
//! [`answered_hook`]). It never says `allow`. For a call kwnt refuses without asking anyone (a linked
//! folder, a no the person gave before, a turn that only reads) the hook of any of these tools answers
//! `ask` too, and the question that follows refuses it: one place decides and keeps the record.
//!
//! Every other hook never blocks a turn on its own error: `curl -sf -m 2 … || true` exits 0 with no output
//! when kwnt is unreachable, slow, or answers with an error, and claude then runs the call as usual.
//! The URL (it carries the turn's token) sits in a 0600 curl config file, never in argv.
//! On Windows the same curl runs without a shell ([`hook_entry`]).

use super::cli_config::{create_private_dir, ConfigFile};
use super::repeat_guard::{is_stop_text, RepeatGuard};
use super::shell_risk;
use serde_json::{json, Value};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// The hook events kwnt asks claude to post.
pub const HOOK_EVENTS: [&str; 3] = ["PreToolUse", "PostToolUse", "PostToolUseFailure"];

/// Only claude's own tools: MCP tools (`mcp__…`) are left to their own guards (kwnt's own tools
/// have 18a's). claude's matcher is a JavaScript regular expression.
pub const BUILTIN_MATCHER: &str = "^(?!mcp__)";

/// What the hooks for every other tool match before a call: claude's own tools but its shells and [`WRITE_TOOLS`].
pub const OTHERS_MATCHER: &str = "^(?!mcp__|(?:Bash|Write|Edit|MultiEdit|NotebookEdit)$)";

/// Bash, PowerShell and [`WRITE_TOOLS`], and with `servers` the bot's MCP servers' tools too (not kwnt's own,
/// [`MCP_MATCHER`]): the calls the asking hook is for.
fn asking_matcher(servers: bool) -> &'static str {
    if servers {
        "^(?:(?:Bash|Write|Edit|MultiEdit|NotebookEdit)$|mcp__(?!kwnt(?:_tools)?__))"
    } else {
        "^(?:Bash|Write|Edit|MultiEdit|NotebookEdit)$"
    }
}

/// claude's own rule for a turn whose shell is PowerShell, for its `--settings`: every command asks,
/// also one claude would run without a question. Beside the asking hook, not instead of it.
pub fn powershell_asks() -> Value {
    json!({})
}

/// Seconds the asking hook waits for kwnt. Longer than the others: past it claude asks about a call
/// that may need no question.
pub const ASK_HOOK_SECS: u64 = 10;

/// Seconds claude waits for the hook before it runs the call anyway (curl itself gives up after 2).
const HOOK_TIMEOUT_SECS: u64 = 5;

/// 26h D3: the bot's MCP servers' tools, not kwnt's own (its permission server, `kwnt`, and its
/// tools for the bot, `kwnt_tools`, whose results kwnt already made).
pub const MCP_MATCHER: &str = "^mcp__(?!kwnt(?:_tools)?__)";

// 26h D3: whether a server's tool results go through the media hook: every server but kwnt's own.
pub use super::media::saves_media_for;

/// 26h D3: how long the media hook's curl waits for kwnt (a delivery download takes up to 60 s);
/// claude waits 5 s more. Past it the call goes on with claude's own output, nothing saved.
pub const MEDIA_HOOK_SECS: u64 = 90;

/// Where the hooks post for the turn whose permission endpoint is `permission_url`.
pub fn hook_url(permission_url: &str) -> String {
    format!("{}/hook", permission_url.trim_end_matches('/'))
}

pub(super) fn sh_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

/// The hook command: posts claude's payload (stdin) to the URL in `curl_config`. Silent and
/// exit 0 whatever happens, so a failure never blocks the call (exit 2 would).
pub fn hook_command(curl_config: &Path) -> String {
    hook_command_for(curl_config, 2)
}

/// [`hook_command`], with curl giving up after `secs`.
pub fn hook_command_for(curl_config: &Path, secs: u64) -> String {
    format!(
        "curl -sf -m {secs} -H 'Content-Type: application/json' --data-binary @- -K {} || true",
        sh_quote(&curl_config.to_string_lossy())
    )
}

/// The PreToolUse answer for a call kwnt has a question about (tried with claude 2.1.358).
pub fn asks() -> Value {
    json!({"hookSpecificOutput": {"hookEventName": "PreToolUse", "permissionDecision": "ask"}})
}

/// [`hook_command`] for the asking hook: kwnt's answer, or [`asks`] when there is none (kwnt is slow,
/// gone or answers with an error, or the answer was cut off).
pub fn asking_command(curl_config: &Path) -> String {
    let curl = format!("curl -sf -m {ASK_HOOK_SECS} -H 'Content-Type: application/json' --data-binary @- -K {}", sh_quote(&curl_config.to_string_lossy()));
    format!("if out=$({curl}); then printf '%s' \"$out\"; else echo {}; fi", sh_quote(&asks().to_string()))
}

/// One hook for claude: [`hook_command_for`], and on Windows the same curl as a program and its
/// words (claude 2.1.139 and later), which claude starts without a shell, so it works with Git's
/// bash and without. curl then ends with its own error when kwant doesn't answer, and claude runs
/// the call as usual. Windows' own curl by its full path: a bare name could be a file in the bot's
/// folder. Goes with `ClaudeShell` in `drivers::cli`: change both or neither.
fn hook_entry(curl_config: &Path, secs: u64, timeout: u64, windows: bool) -> Value {
    if !windows {
        return json!({"type": "command", "command": hook_command_for(curl_config, secs), "timeout": timeout});
    }
    let root = std::env::var("SystemRoot").ok().filter(|r| !r.trim().is_empty()).unwrap_or_else(|| "C:\\Windows".into());
    json!({
        "type": "command",
        "command": format!("{}\\System32\\curl.exe", root.trim_end_matches('\\')),
        "args": ["-sf", "-m", secs.to_string(), "-H", "Content-Type: application/json", "--data-binary", "@-", "-K", curl_config.to_string_lossy()],
        "timeout": timeout,
    })
}

/// The hidden command the asking hook starts on Windows, with the curl config's path after it.
pub const ASK_COMMAND: &str = "claude-hook";

/// [`asking_command`] as a hook for claude. On Windows, where no shell is sure to be there and curl
/// has no words of its own, it is this program with [`ASK_COMMAND`].
fn asking_entry(curl_config: &Path, windows: bool) -> Value {
    let timeout = ASK_HOOK_SECS + 5;
    if windows {
        let me = std::env::current_exe().map_or_else(|_| "kwnt.exe".into(), |p| p.to_string_lossy().into_owned());
        return json!({"type": "command", "command": me, "args": [ASK_COMMAND, curl_config.to_string_lossy()], "timeout": timeout});
    }
    json!({"type": "command", "command": asking_command(curl_config), "timeout": timeout})
}

/// Whether this program was started as [`ASK_COMMAND`], and then its answer is printed. Comes first in
/// the `main` of both programs kwnt runs in (`kwnt` and the desktop app): it opens and logs nothing.
pub fn answered_hook() -> bool {
    let mut args = std::env::args_os().skip(1);
    if args.next().is_none_or(|a| a != ASK_COMMAND) {
        return false;
    }
    let config = PathBuf::from(args.next().unwrap_or_default());
    let _ = std::io::stdout().write_all(answer_or_ask(config, std::io::stdin(), Duration::from_secs(ASK_HOOK_SECS)).as_bytes());
    true
}

/// kwnt's answer to the call in `payload`, or [`asks`] when none came whole within `wait`.
fn answer_or_ask(curl_config: PathBuf, mut payload: impl std::io::Read + Send + 'static, wait: Duration) -> String {
    let post = move || -> Option<String> {
        let text = std::fs::read_to_string(curl_config).ok()?;
        let url = text.trim().strip_prefix("url = \"")?.strip_suffix('"')?.replace("\\\"", "\"").replace("\\\\", "\\");
        let mut body = Vec::new();
        payload.read_to_end(&mut body).ok()?;
        // Straight to kwnt on this computer, like the sign-in helper
        let client = reqwest::Client::builder().no_proxy().redirect(reqwest::redirect::Policy::none()).timeout(wait).build().ok()?;
        tokio::runtime::Builder::new_current_thread().enable_all().build().ok()?.block_on(async {
            let answer = client.post(url).header("Content-Type", "application/json").body(body).send().await.ok()?;
            if answer.status().is_success() { answer.text().await.ok() } else { None }
        })
    };
    let (done, answer) = std::sync::mpsc::channel();
    std::thread::spawn(move || done.send(post()));
    answer.recv_timeout(wait).ok().flatten().unwrap_or_else(|| asks().to_string())
}

/// The `hooks` object merged into the turn's one `--settings`: the repeat guard's hooks for
/// claude's own tools (`builtins`), the asking hook for commands, file writes and, with `servers`, the bot's MCP tools,
/// and 26h's media hook for those (`media`). With any of them the settings also say hooks are on.
pub fn settings(curl_config: &Path, builtins: bool, servers: bool, media: bool) -> Value {
    settings_on(curl_config, builtins, servers, media, cfg!(windows))
}

/// [`settings`] on Windows or not, so both are tested everywhere.
fn settings_on(curl_config: &Path, builtins: bool, servers: bool, media: bool, windows: bool) -> Value {
    let entry = json!({
        "matcher": BUILTIN_MATCHER,
        "hooks": [hook_entry(curl_config, 2, HOOK_TIMEOUT_SECS, windows)],
    });
    let mut hooks = serde_json::Map::new();
    if builtins {
        for event in HOOK_EVENTS {
            hooks.insert(event.to_string(), json!([entry.clone()]));
        }
        let mut others = entry.clone();
        others["matcher"] = json!(OTHERS_MATCHER);
        let asking = json!({
            "matcher": asking_matcher(servers),
            "hooks": [asking_entry(curl_config, windows)],
        });
        hooks.insert("PreToolUse".to_string(), json!([others, asking]));
    }
    if media {
        let media_entry = json!({
            "matcher": MCP_MATCHER,
            "hooks": [hook_entry(curl_config, MEDIA_HOOK_SECS, MEDIA_HOOK_SECS + 5, windows)],
        });
        match hooks.get_mut("PostToolUse") {
            Some(Value::Array(list)) => list.push(media_entry),
            _ => {
                hooks.insert("PostToolUse".to_string(), json!([media_entry]));
            }
        }
    }
    if hooks.is_empty() { json!({ "hooks": hooks }) } else { json!({ "hooks": hooks, "disableAllHooks": false }) }
}

/// 26h D3: the server and tool of a PostToolUse payload for one of the bot's MCP tools
/// (`mcp__<server>__<tool>`; a server name never holds `__`). `None` for anything else.
pub fn mcp_call(msg: &Value) -> Option<(&str, &str)> {
    if msg["hook_event_name"] != "PostToolUse" {
        return None;
    }
    let (server, tool) = msg["tool_name"].as_str()?.strip_prefix("mcp__")?.split_once("__")?;
    (!server.is_empty() && !tool.is_empty()).then_some((server, tool))
}

/// 26h D3: the folder claude keeps this session's saved tool output in: next to the transcript
/// (`<dir>/<session_id>.jsonl`), `<dir>/<session_id>/tool-results`. `None` when the payload
/// doesn't say, or the transcript isn't named for the session.
pub fn tool_results_dir(msg: &Value) -> Option<PathBuf> {
    let session = msg["session_id"].as_str().filter(|s| !s.is_empty() && !s.contains(['/', '\\', '.']))?;
    let transcript = Path::new(msg["transcript_path"].as_str()?);
    if transcript.file_name()?.to_str()? != format!("{session}.jsonl") {
        return None;
    }
    Some(transcript.parent()?.join(session).join("tool-results"))
}

/// 26h D3: the PostToolUse answer that gives the model `text` instead of the tool's own output.
pub fn replace_output(text: &str) -> Value {
    json!({
        "hookSpecificOutput": {
            "hookEventName": "PostToolUse",
            "updatedMCPToolOutput": [{"type": "text", "text": text}],
        }
    })
}

/// 0.11: the PostToolUse answer that adds `text` for the model after a call's own output (the
/// pre-push design note after a push that went).
pub fn add_context(text: &str) -> Value {
    add_context_after("PostToolUse", text)
}

/// [`add_context`] for a call that worked (`PostToolUse`) or one that failed (`PostToolUseFailure`).
/// Either way claude gives the model `text` beside the call's own output, which stays as it is
/// (tried with claude 2.1.358).
pub fn add_context_after(event: &str, text: &str) -> Value {
    json!({
        "hookSpecificOutput": {
            "hookEventName": event,
            "additionalContext": text,
        }
    })
}

/// Writes the curl config (`url = "…"`, mode 0600) for this turn's hooks next to its MCP config.
/// Removed when the returned guard drops.
pub fn write_curl_config(config_dir: &Path, permission_url: &str) -> std::io::Result<ConfigFile> {
    create_private_dir(config_dir)?;
    let path = config_dir.join(format!("claude-hook-{}.curl", uuid::Uuid::new_v4().simple()));
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(&path)?;
    let guard = ConfigFile { path };
    let url = hook_url(permission_url).replace('\\', "\\\\").replace('"', "\\\"");
    file.write_all(format!("url = \"{url}\"\n").as_bytes())?;
    file.sync_all()?;
    Ok(guard)
}

/// The same call is the same key as 18a's (tool name plus arguments), except Bash's
/// `description`: the model writes a new one for the same command, and it changes nothing.
pub fn key(tool: &str, input: &Value) -> [u8; 32] {
    match input {
        Value::Object(map) if tool == "Bash" && map.contains_key("description") => {
            let mut map = map.clone();
            map.remove("description");
            RepeatGuard::key(tool, &Value::Object(map))
        }
        _ => RepeatGuard::key(tool, input),
    }
}

/// 22t: claude's tools that write files. A read (Read, Grep, Glob, LS, WebFetch…) changes nothing.
pub const WRITE_TOOLS: [&str; 4] = ["Write", "Edit", "MultiEdit", "NotebookEdit"];

/// 22t: whether a call that worked may have changed what a stopped call would see: a file write,
/// or a shell command other than a stopped one (Rigel, #693 QA).
/// [`REPEAT_CEILING`](super::repeat_guard::REPEAT_CEILING) still ends a loop.
/// 23b: a shell command that only reads inside the turn's folder (`cat a.js`, `git status`,
/// `ls && grep -n x a.js`, judged by [`shell_risk::reads_only`]) changes nothing either, so
/// "cat the file, rerun the same failing test" can't loop. With no `command` or no `cwd` (the
/// payload's working folder) kwnt can't tell, and the call counts as a change, as before.
pub fn changes_something(guard: &RepeatGuard, tool: &str, key: &[u8; 32], input: &Value, cwd: Option<&str>) -> bool {
    if WRITE_TOOLS.contains(&tool) {
        return true;
    }
    if tool != "Bash" || guard.check(key).is_some() {
        return false;
    }
    !shell_reads_only(input, cwd)
}

/// 23b: whether a Bash call's `command` only reads inside `cwd`. `false` when either is missing.
fn shell_reads_only(input: &Value, cwd: Option<&str>) -> bool {
    let (Some(command), Some(cwd)) = (input["command"].as_str(), cwd.filter(|c| !c.trim().is_empty())) else {
        return false;
    };
    // reads_only compares real paths: resolve the folder (macOS /var is /private/var)
    let folder = std::fs::canonicalize(cwd).unwrap_or_else(|_| PathBuf::from(cwd));
    shell_risk::reads_only(command, &folder)
}

/// What kwnt does with one hook payload. `Some` is the hook's stdout (a PreToolUse deny);
/// `None` means no output, and claude goes on as usual.
pub fn on_event(guard: &RepeatGuard, msg: &Value) -> Option<Value> {
    let tool = msg["tool_name"].as_str().unwrap_or("");
    if tool.is_empty() || tool.starts_with("mcp__") {
        return None;
    }
    let input = msg.get("tool_input").cloned().unwrap_or_else(|| json!({}));
    let k = key(tool, &input);
    match msg["hook_event_name"].as_str().unwrap_or("") {
        "PreToolUse" => {
            let stopped = guard.check(&k)?;
            tracing::info!(tool = %tool, count = stopped.count, "repeat guard: didn't run a claude tool call that kept failing the same way");
            Some(json!({
                "hookSpecificOutput": {
                    "hookEventName": "PreToolUse",
                    "permissionDecision": "deny",
                    "permissionDecisionReason": stopped.text,
                }
            }))
        }
        "PostToolUse" => {
            let changed = changes_something(guard, tool, &k, &input, msg["cwd"].as_str());
            guard.after(&k, "ok", "");
            if changed {
                guard.changed();
            }
            None
        }
        "PostToolUseFailure" => {
            let error = msg["error"].as_str().unwrap_or("");
            // The person pressing stop isn't a failure; a stop text is the guard's own words
            if msg["is_interrupt"] != json!(true) && !is_stop_text(error) {
                guard.after(&k, "error", error);
            }
            None
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mcp::repeat_guard::{stop_text, REPEAT_CEILING, REPEAT_LIMIT, STOP_PREFIX};

    // Shapes recorded from claude 2.1.325 (Nov 15), see autonomy/cli-tools-repeat-guard/impl.md
    fn pre(tool: &str, input: Value) -> Value {
        json!({"session_id": "s", "hook_event_name": "PreToolUse", "tool_name": tool, "tool_input": input, "tool_use_id": "toolu_1"})
    }
    fn failed(tool: &str, input: Value, error: &str) -> Value {
        json!({"hook_event_name": "PostToolUseFailure", "tool_name": tool, "tool_input": input, "tool_use_id": "toolu_1",
               "error": error, "is_interrupt": false, "duration_ms": 19})
    }
    fn worked(tool: &str, input: Value) -> Value {
        json!({"hook_event_name": "PostToolUse", "tool_name": tool, "tool_input": input, "tool_use_id": "toolu_1",
               "tool_response": {"stdout": "x", "stderr": "", "interrupted": false}})
    }
    const CAT_ERR: &str = "Exit code 1\ncat: /tmp/missing-a.txt: No such file or directory";

    fn bash(description: &str) -> Value {
        json!({"command": "cat /tmp/missing-a.txt", "description": description})
    }

    #[test]
    fn three_failures_deny_the_fourth_with_the_same_stop_text() {
        let g = RepeatGuard::default();
        for i in 0..REPEAT_LIMIT {
            assert_eq!(on_event(&g, &pre("Bash", bash(&format!("try {i}")))), None, "call {} runs", i + 1);
            assert_eq!(on_event(&g, &failed("Bash", bash(&format!("try {i}")), CAT_ERR)), None);
        }
        let out = on_event(&g, &pre("Bash", bash("one more"))).expect("4th call denied");
        let o = &out["hookSpecificOutput"];
        assert_eq!(o["hookEventName"], "PreToolUse");
        assert_eq!(o["permissionDecision"], "deny");
        let reason = o["permissionDecisionReason"].as_str().unwrap();
        assert!(reason.starts_with(STOP_PREFIX), "{reason}");
        assert!(reason.contains("already failed 3 times in this turn"), "{reason}");
        assert!(reason.contains("cat: /tmp/missing-a.txt: No such file or directory"), "{reason}");
        assert_eq!(
            reason,
            crate::mcp::repeat_guard::stop_text(3, CAT_ERR),
            "the same words as kwant's own tools (18a)"
        );
        // A different command isn't stopped
        assert_eq!(on_event(&g, &pre("Bash", json!({"command": "cat /tmp/other"}))), None);
    }

    #[test]
    fn a_different_error_starts_again_and_ok_clears() {
        let g = RepeatGuard::default();
        let input = json!({"file_path": "/tmp/nope.txt"});
        for _ in 0..2 {
            on_event(&g, &failed("Read", input.clone(), "File does not exist."));
        }
        on_event(&g, &failed("Read", input.clone(), "EACCES: permission denied"));
        on_event(&g, &failed("Read", input.clone(), "EACCES: permission denied"));
        assert_eq!(on_event(&g, &pre("Read", input.clone())), None, "2 of the new error so far");
        on_event(&g, &failed("Read", input.clone(), "EACCES: permission denied"));
        assert!(on_event(&g, &pre("Read", input.clone())).is_some(), "3 of the new error");
        // The file appears: an ok clears the call
        on_event(&g, &worked("Read", input.clone()));
        assert_eq!(on_event(&g, &pre("Read", input.clone())), None);
        for _ in 0..2 {
            on_event(&g, &failed("Read", input.clone(), "EACCES: permission denied"));
        }
        assert_eq!(on_event(&g, &pre("Read", input)), None, "counting starts again after an ok");
    }

    #[test]
    fn interrupts_stop_texts_and_mcp_tools_are_not_counted() {
        let g = RepeatGuard::default();
        let input = json!({"url": "https://x.test"});
        for _ in 0..5 {
            let mut m = failed("WebFetch", input.clone(), "Request aborted");
            m["is_interrupt"] = json!(true);
            on_event(&g, &m);
            let stop = crate::mcp::repeat_guard::stop_text(3, "boom");
            on_event(&g, &failed("WebFetch", input.clone(), &format!("PreToolUse:WebFetch hook error: {stop}")));
        }
        assert_eq!(on_event(&g, &pre("WebFetch", input)), None);
        let mcp = json!({"q": 1});
        for _ in 0..5 {
            on_event(&g, &failed("mcp__github__create_issue", mcp.clone(), "422"));
        }
        assert_eq!(on_event(&g, &pre("mcp__github__create_issue", mcp)), None, "left to the MCP guards");
        // kwnt's own ask_user (and its question tool) never pass through these hooks: a question
        // that "fails" (dismissed, timed out) any number of times is never denied or counted
        for tool in ["mcp__kwnt_tools__ask_user", "mcp__kwnt__ask_user", "mcp__kwnt_tools__question"] {
            let ask = json!({"question": "Ship it?", "choices": ["yes", "no"]});
            for _ in 0..5 {
                assert_eq!(on_event(&g, &pre(tool, ask.clone())), None, "{tool}");
                assert_eq!(on_event(&g, &failed(tool, ask.clone(), "The person dismissed the question.")), None, "{tool}");
            }
            assert_eq!(on_event(&g, &pre(tool, ask)), None, "{tool} is never denied");
        }
        // Junk never panics and never denies
        for junk in [json!(null), json!({}), json!({"hook_event_name": "PreToolUse"}), json!({"tool_name": "Bash"})] {
            assert_eq!(on_event(&g, &junk), None);
        }
    }

    // ---- 22t: a stopped call gets its tries again once something changed ----

    const NPM_ERR: &str = "Exit code 1\nFAIL src/sum.test.js\n  expected 3, received 4";

    fn npm(description: &str) -> Value {
        json!({"command": "npm test", "description": description})
    }

    /// `npm test` fails the same way 3 times; the 4th is denied.
    fn npm_fails_three_times(g: &RepeatGuard) {
        for i in 0..REPEAT_LIMIT {
            assert_eq!(on_event(g, &pre("Bash", npm("run tests"))), None, "npm test {} runs", i + 1);
            on_event(g, &failed("Bash", npm("run tests"), NPM_ERR));
        }
        assert!(on_event(g, &pre("Bash", npm("again"))).is_some(), "4th npm test denied");
    }

    #[test]
    fn a_an_edit_that_worked_lets_the_stopped_test_run_again() {
        let g = RepeatGuard::default();
        npm_fails_three_times(&g);
        let edit = json!({"file_path": "/w/src/sum.js", "old_string": "a + b + 1", "new_string": "a + b"});
        assert_eq!(on_event(&g, &pre("Edit", edit.clone())), None);
        on_event(&g, &worked("Edit", edit));
        assert_eq!(on_event(&g, &pre("Bash", npm("after the fix"))), None, "the 4th npm test runs after the edit");
        on_event(&g, &worked("Bash", npm("after the fix")));
        assert_eq!(on_event(&g, &pre("Bash", npm("once more"))), None);
        // Write, MultiEdit and NotebookEdit change files too
        for tool in ["Write", "MultiEdit", "NotebookEdit"] {
            let g = RepeatGuard::default();
            npm_fails_three_times(&g);
            on_event(&g, &worked(tool, json!({"file_path": "/w/x"})));
            assert_eq!(on_event(&g, &pre("Bash", npm("again"))), None, "{tool} reopens it");
        }
        // An edit that failed changed nothing
        let g = RepeatGuard::default();
        npm_fails_three_times(&g);
        on_event(&g, &failed("Edit", json!({"file_path": "/w/x"}), "String to replace not found in file."));
        assert!(on_event(&g, &pre("Bash", npm("again"))).is_some());
    }

    #[test]
    fn b_a_different_shell_command_that_worked_lets_it_run_again() {
        let g = RepeatGuard::default();
        npm_fails_three_times(&g);
        let sed = json!({"command": "sed -i 's/a + b + 1/a + b/' src/sum.js", "description": "fix the sum"});
        assert_eq!(on_event(&g, &pre("Bash", sed.clone())), None);
        on_event(&g, &worked("Bash", sed));
        assert_eq!(on_event(&g, &pre("Bash", npm("after sed"))), None, "the 4th npm test runs after sed");
        // A different shell command that failed changed nothing
        let g = RepeatGuard::default();
        npm_fails_three_times(&g);
        on_event(&g, &failed("Bash", json!({"command": "sed -i 's/x/y/' nope.js"}), "Exit code 2\nsed: can't read nope.js"));
        assert!(on_event(&g, &pre("Bash", npm("again"))).is_some());
    }

    #[test]
    fn c_a_read_does_not_reopen_it_but_a_later_edit_does() {
        let g = RepeatGuard::default();
        npm_fails_three_times(&g);
        for (tool, input) in [
            ("Read", json!({"file_path": "/w/src/sum.js"})),
            ("Grep", json!({"pattern": "a \\+ b", "path": "/w/src"})),
            ("Glob", json!({"pattern": "**/*.test.js"})),
            ("LS", json!({"path": "/w/src"})),
            ("WebFetch", json!({"url": "https://jestjs.io/docs/expect", "prompt": "toBe"})),
            ("TodoWrite", json!({"todos": [{"content": "fix sum", "status": "in_progress"}]})),
        ] {
            assert_eq!(on_event(&g, &pre(tool, input.clone())), None, "{tool} runs");
            on_event(&g, &worked(tool, input));
            let out = on_event(&g, &pre("Bash", npm("again"))).unwrap_or_else(|| panic!("{tool} reopened npm test"));
            assert_eq!(out["hookSpecificOutput"]["permissionDecisionReason"], stop_text(3, NPM_ERR));
        }
        // Then the bot really fixes the file
        on_event(&g, &worked("Edit", json!({"file_path": "/w/src/sum.js", "old_string": "+ 1", "new_string": ""})));
        assert_eq!(on_event(&g, &pre("Bash", npm("after the fix"))), None);
    }

    #[test]
    fn d_with_an_edit_between_every_failure_it_stops_at_the_turn_ceiling() {
        let g = RepeatGuard::default();
        for i in 1..=REPEAT_CEILING {
            assert_eq!(on_event(&g, &pre("Bash", npm(&format!("try {i}")))), None, "npm test {i} runs");
            on_event(&g, &failed("Bash", npm(&format!("try {i}")), NPM_ERR));
            on_event(&g, &worked("Edit", json!({"file_path": "/w/src/sum.js", "old_string": format!("v{i}"), "new_string": format!("v{}", i + 1)})));
        }
        let out = on_event(&g, &pre("Bash", npm("try 7"))).expect("the 7th npm test is denied");
        let reason = out["hookSpecificOutput"]["permissionDecisionReason"].as_str().unwrap();
        assert_eq!(reason, stop_text(REPEAT_CEILING, NPM_ERR));
        assert!(reason.contains("already failed 6 times in this turn"), "{reason}");
        // Neither an edit nor another shell command lifts the ceiling
        on_event(&g, &worked("Write", json!({"file_path": "/w/src/sum.js"})));
        on_event(&g, &worked("Bash", json!({"command": "git stash"})));
        assert!(on_event(&g, &pre("Bash", npm("try 8"))).is_some());
        // 3 in a row, an edit, 3 in a row: the 6th is the ceiling too
        let g = RepeatGuard::default();
        npm_fails_three_times(&g);
        on_event(&g, &worked("Edit", json!({"file_path": "/w/a"})));
        for i in 4..=6 {
            assert_eq!(on_event(&g, &pre("Bash", npm("t"))), None, "npm test {i} runs");
            on_event(&g, &failed("Bash", npm("t"), NPM_ERR));
        }
        on_event(&g, &worked("Edit", json!({"file_path": "/w/b"})));
        assert!(on_event(&g, &pre("Bash", npm("t"))).is_some(), "stopped after 6 in the turn");
    }

    #[test]
    fn e_a_different_error_still_starts_again_at_1() {
        let g = RepeatGuard::default();
        let edit = |i: u32| worked("Edit", json!({"file_path": "/w/src/sum.js", "old_string": format!("v{i}"), "new_string": "x"}));
        // 5 identical failures with edits between: under the ceiling, so each one ran
        for i in 1..REPEAT_CEILING {
            assert_eq!(on_event(&g, &pre("Bash", npm("t"))), None, "npm test {i} runs");
            on_event(&g, &failed("Bash", npm("t"), NPM_ERR));
            on_event(&g, &edit(i));
        }
        // The fix moved the failure on: a new error counts from 1, for both counts
        let other = "Exit code 1\nFAIL src/mul.test.js\n  expected 6, received 5";
        for i in 1..REPEAT_CEILING {
            assert_eq!(on_event(&g, &pre("Bash", npm("t"))), None, "npm test with the new error {i} runs");
            on_event(&g, &failed("Bash", npm("t"), other));
            on_event(&g, &edit(10 + i));
        }
        on_event(&g, &failed("Bash", npm("t"), other));
        let out = on_event(&g, &pre("Bash", npm("t"))).expect("6 of the new error stop it");
        assert_eq!(out["hookSpecificOutput"]["permissionDecisionReason"], stop_text(6, other));
        // Without edits, the new error still stops at 3, as before
        let g = RepeatGuard::default();
        npm_fails_three_times(&g);
        on_event(&g, &edit(1));
        for _ in 0..REPEAT_LIMIT {
            on_event(&g, &failed("Bash", npm("t"), other));
        }
        let out = on_event(&g, &pre("Bash", npm("t"))).expect("3 of the new error in a row");
        assert_eq!(out["hookSpecificOutput"]["permissionDecisionReason"], stop_text(3, other));
    }

    // ---- 23b: a read-only shell command doesn't give a stopped call its tries again ----

    /// The turn's folder, with the file the bot reads (canonical, as reads_only compares real paths).
    fn ws() -> (tempfile::TempDir, String) {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::write(tmp.path().join("a.js"), "module.exports = (a, b) => a + b + 1;\n").unwrap();
        let cwd = tmp.path().canonicalize().unwrap().to_string_lossy().into_owned();
        (tmp, cwd)
    }
    /// A shell command that worked, with claude's `cwd`.
    fn ran(command: &str, cwd: &str) -> Value {
        let mut m = worked("Bash", json!({"command": command, "description": "look"}));
        m["cwd"] = json!(cwd);
        m
    }

    #[test]
    fn f_a_shell_command_that_only_reads_does_not_reopen_it() {
        let (_tmp, cwd) = ws();
        let g = RepeatGuard::default();
        npm_fails_three_times(&g);
        for cmd in ["cat a.js", "git status", "git diff", "ls -la && grep -n x a.js", "git log --oneline -3", "head -5 a.js | wc -l"] {
            assert!(shell_risk::reads_only(cmd, Path::new(&cwd)), "{cmd} is a read for reads_only");
            assert_eq!(on_event(&g, &pre("Bash", json!({"command": cmd, "description": "look"}))), None, "{cmd} runs");
            on_event(&g, &ran(cmd, &cwd));
            let out = on_event(&g, &pre("Bash", npm("again"))).unwrap_or_else(|| panic!("{cmd} reopened npm test"));
            assert_eq!(out["hookSpecificOutput"]["permissionDecisionReason"], stop_text(3, NPM_ERR), "after {cmd}");
        }
        // Then the bot really changes the file
        on_event(&g, &ran("sed -i 's/ + 1//' a.js", &cwd));
        assert_eq!(on_event(&g, &pre("Bash", npm("after the fix"))), None, "sed -i reopens it");
    }

    #[test]
    fn g_a_shell_command_that_may_write_reopens_it() {
        let (_tmp, cwd) = ws();
        for cmd in [
            "sed -i 's/ + 1//' a.js",
            "npm install",
            "git checkout a.js",
            "echo x > a.js",
            "cat a.js > b.js",
            "ls && rm b.js",
            // Outside the folder reads_only can't vouch for it: it still counts (conservative)
            #[cfg(unix)]
            "cat /etc/hosts",
        ] {
            assert!(!shell_risk::reads_only(cmd, Path::new(&cwd)), "{cmd} may write for reads_only");
            let g = RepeatGuard::default();
            npm_fails_three_times(&g);
            on_event(&g, &ran(cmd, &cwd));
            assert_eq!(on_event(&g, &pre("Bash", npm("again"))), None, "{cmd} reopens npm test");
        }
    }

    #[test]
    fn h_without_a_cwd_or_a_command_any_shell_command_still_reopens_it() {
        let (_tmp, cwd) = ws();
        // No cwd (worked() has none) or an empty one
        for msg in [worked("Bash", json!({"command": "cat a.js"})), ran("cat a.js", ""), ran("cat a.js", "  ")] {
            let g = RepeatGuard::default();
            npm_fails_three_times(&g);
            on_event(&g, &msg);
            assert_eq!(on_event(&g, &pre("Bash", npm("again"))), None, "{msg} reopens npm test");
        }
        // No command at all
        let g = RepeatGuard::default();
        npm_fails_three_times(&g);
        let mut m = worked("Bash", json!({"description": "?"}));
        m["cwd"] = json!(cwd);
        on_event(&g, &m);
        assert_eq!(on_event(&g, &pre("Bash", npm("again"))), None);
    }

    #[test]
    fn the_bash_description_is_not_part_of_the_call() {
        assert_eq!(key("Bash", &bash("a")), key("Bash", &bash("b")));
        assert_eq!(key("Bash", &bash("a")), key("Bash", &json!({"command": "cat /tmp/missing-a.txt"})));
        assert_ne!(key("Bash", &bash("a")), key("Bash", &json!({"command": "cat /tmp/missing-b.txt", "description": "a"})));
        // Other tools keep every argument
        assert_ne!(key("Task", &json!({"description": "a"})), key("Task", &json!({"description": "b"})));
    }

    #[test]
    fn settings_post_three_events_for_builtin_tools_and_fail_open() {
        let path = Path::new("/Users/o/Library/Application Support/kwnt/mcp/claude-hook-1.curl");
        let v = settings_on(path, true, false, false, false);
        let hooks = v["hooks"].as_object().unwrap();
        assert_eq!(hooks.len(), 3);
        for event in HOOK_EVENTS {
            let e = &hooks[event][0];
            assert_eq!(e["matcher"], if event == "PreToolUse" { OTHERS_MATCHER } else { BUILTIN_MATCHER });
            let h = &e["hooks"][0];
            assert_eq!(h["type"], "command");
            assert_eq!(h["timeout"], 5);
            let cmd = h["command"].as_str().unwrap();
            assert!(cmd.starts_with("curl -sf -m 2 "), "{cmd}");
            assert!(cmd.ends_with(" || true"), "never exits 2: {cmd}");
            assert!(cmd.contains("-K '/Users/o/Library/Application Support/kwnt/mcp/claude-hook-1.curl'"), "{cmd}");
            assert!(!cmd.contains("/api/mcp/permission"), "the token stays out of argv: {cmd}");
        }
        assert_eq!(hook_command(Path::new("/a/it's")), "curl -sf -m 2 -H 'Content-Type: application/json' --data-binary @- -K '/a/it'\\''s' || true");
    }

    #[test]
    fn on_windows_the_hooks_run_without_a_shell() {
        let path = Path::new("C:\\Users\\Jo O'Neil\\kwant data\\mcp\\claude-hook-1.curl");
        let v = settings_on(path, true, true, true, true);
        let entries = |v: &Value| -> Vec<Value> { v["hooks"].as_object().unwrap().values().flat_map(|e| e.as_array().unwrap().clone()).collect() };
        assert_eq!(entries(&v).len(), HOOK_EVENTS.len() + 2, "the repeat guard's three, the asking hook and the media hook");
        for e in entries(&v) {
            let h = &e["hooks"][0];
            if e["matcher"] == asking_matcher(true) {
                let me = std::env::current_exe().unwrap();
                assert_eq!(h, &json!({"type": "command", "command": me, "args": [ASK_COMMAND, path], "timeout": ASK_HOOK_SECS + 5}), "kwnt itself");
                continue;
            }
            let (secs, timeout) = if e["matcher"] == MCP_MATCHER { (MEDIA_HOOK_SECS, MEDIA_HOOK_SECS + 5) } else { (2, HOOK_TIMEOUT_SECS) };
            assert!(h["command"].as_str().unwrap().ends_with("\\System32\\curl.exe"), "the program alone, by its full path: {h}");
            let secs = secs.to_string();
            let want = ["-sf", "-m", &secs, "-H", "Content-Type: application/json", "--data-binary", "@-", "-K", path.to_str().unwrap()];
            assert_eq!(h["args"], json!(want), "each word apart, nothing quoted");
            assert_eq!(h["timeout"], timeout);
            assert!(h.get("shell").is_none(), "{h}");
        }
        // Linux and Mac keep their line
        for e in entries(&settings_on(path, true, true, true, false)) {
            let (h, asking) = (&e["hooks"][0], e["matcher"] == asking_matcher(true));
            assert!(h.get("args").is_none() && h["command"].as_str().unwrap().ends_with(if asking { "; fi" } else { " || true" }), "{h}");
        }
        assert_eq!(settings(path, true, true, true), settings_on(path, true, true, true, cfg!(windows)));
    }

    #[test]
    fn the_curl_config_holds_the_url_privately_and_goes_with_its_guard() {
        let dir = tempfile::tempdir().unwrap();
        let mcp = dir.path().join("mcp");
        let f = write_curl_config(&mcp, "http://127.0.0.1:8790/api/mcp/permission/tok_A-1").unwrap();
        let text = std::fs::read_to_string(&f.path).unwrap();
        assert_eq!(text, "url = \"http://127.0.0.1:8790/api/mcp/permission/tok_A-1/hook\"\n");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(&f.path).unwrap().permissions().mode() & 0o777, 0o600);
        }
        let path = f.path.clone();
        drop(f);
        assert!(!path.exists());
    }

    #[test]
    fn the_media_hook_posts_mcp_results_and_waits_longer() {
        let path = Path::new("/d/mcp/claude-hook-1.curl");
        let both = settings_on(path, true, true, true, false);
        let post = both["hooks"]["PostToolUse"].as_array().unwrap();
        assert_eq!(post.len(), 2, "the repeat guard's entry and the media entry: {post:?}");
        assert_eq!(post[0]["matcher"], BUILTIN_MATCHER);
        assert_eq!(post[1]["matcher"], MCP_MATCHER);
        let h = &post[1]["hooks"][0];
        assert_eq!(h["timeout"], MEDIA_HOOK_SECS + 5);
        let cmd = h["command"].as_str().unwrap();
        assert!(cmd.starts_with(&format!("curl -sf -m {MEDIA_HOOK_SECS} ")), "{cmd}");
        assert!(cmd.ends_with(" || true"), "{cmd}");
        assert!(!both["hooks"]["PreToolUse"].to_string().contains(&format!("-m {MEDIA_HOOK_SECS} ")), "media only after the call");
        // A turn whose builtins aren't guarded still gets the media hook alone
        let media = settings(path, false, true, true);
        assert_eq!(media["hooks"].as_object().unwrap().len(), 1);
        assert_eq!(media["hooks"]["PostToolUse"][0]["matcher"], MCP_MATCHER);
        assert_eq!(settings(path, false, false, false)["hooks"], json!({}));
    }

    #[test]
    fn the_asking_hook_takes_commands_file_writes_and_the_bots_servers() {
        let path = Path::new("/d/it's/claude-hook-1.curl");
        let own = "(?:Bash|PowerShell|Write|Edit|MultiEdit|NotebookEdit)$";
        for (servers, matcher) in [(false, format!("^{own}")), (true, format!("^(?:{own}|mcp__(?!kwnt(?:_tools)?__))"))] {
            for windows in [false, true] {
                let v = settings_on(path, true, servers, false, windows);
                let pre = v["hooks"]["PreToolUse"].as_array().unwrap();
                assert_eq!(pre.len(), 2, "{pre:?}");
                assert_eq!(pre[0]["matcher"], format!("^(?!mcp__|{own})"), "every other tool of claude's");
                assert_eq!(pre[1]["matcher"], matcher);
                assert_eq!(v["disableAllHooks"], false);
                let h = &pre[1]["hooks"][0];
                assert!(h["timeout"].as_u64().unwrap() > ASK_HOOK_SECS, "claude waits longer than the hook: {h}");
                assert_eq!(h.get("args").is_none(), !windows, "{h}");
                assert!(windows || h["command"] == asking_command(path), "{h}");
            }
        }
        assert!(WRITE_TOOLS.iter().all(|t| own.contains(t)));
        assert_eq!(
            asking_command(path),
            "if out=$(curl -sf -m 10 -H 'Content-Type: application/json' --data-binary @- -K '/d/it'\\''s/claude-hook-1.curl'); then printf '%s' \"$out\"; else echo \
'{\"hookSpecificOutput\":{\"hookEventName\":\"PreToolUse\",\"permissionDecision\":\"ask\"}}'; fi"
        );
    }

    /// claude's own rule for the shell kwnt's rules don't read: the whole tool, not one command.
    #[test]
    fn with_powershell_claude_gets_a_rule_that_every_command_asks() {
        assert_eq!(powershell_asks(), json!({"permissions": {"ask": ["PowerShell"]}}));
        // Beside the hooks in the same `--settings`
        let mut args = vec!["--settings".to_string(), settings_on(Path::new("C:\\d\\hook.curl"), true, false, false, true).to_string()];
        crate::drivers::mac_local::merge_settings_arg(&mut args, powershell_asks());
        let v: Value = serde_json::from_str(&args[1]).unwrap();
        assert_eq!((args.len(), &v["permissions"]["ask"][0]), (2, &json!("PowerShell")));
        assert_eq!(v["hooks"]["PreToolUse"].as_array().unwrap().len(), 2, "{v}");
    }

    /// What the asking hook prints on Windows, tried on every system.
    #[test]
    fn the_hidden_command_prints_kwnts_answer_or_asks() {
        use std::io::Read;
        let dir = tempfile::tempdir().unwrap();
        let config = |at: std::net::SocketAddr| write_curl_config(dir.path(), &format!("http://{at}/api/mcp/permission/tok")).unwrap();
        let long = Duration::from_secs(10);
        // One connection, answered with `reply` once the whole call is in
        let run = |reply: &'static str| {
            let kwnt = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            let at = kwnt.local_addr().unwrap();
            let served = std::thread::spawn(move || {
                let (mut call, _) = kwnt.accept().unwrap();
                let (mut seen, mut part) = (Vec::new(), [0; 1024]);
                while !seen.ends_with(b"{\"a\":1}") {
                    let n = call.read(&mut part).unwrap();
                    assert!(n > 0, "cut off");
                    seen.extend(&part[..n]);
                }
                call.write_all(reply.as_bytes()).unwrap();
                String::from_utf8(seen).unwrap()
            });
            let said = answer_or_ask(config(at).path.clone(), &b"{\"a\":1}"[..], long);
            // A call that never came fails the test instead of leaving it waiting
            let _ = std::net::TcpStream::connect(at);
            let seen = served.join().unwrap().to_lowercase();
            assert!(seen.starts_with("post /api/mcp/permission/tok/hook http/1.1") && seen.contains("content-type: application/json"), "{seen}");
            said
        };
        let ask = asks().to_string();
        assert_eq!(run("HTTP/1.1 200 OK\r\ncontent-length: 4\r\nconnection: close\r\n\r\n{\"\"}"), "{\"\"}", "kwnt's own answer");
        assert_eq!(run("HTTP/1.1 204 No Content\r\nconnection: close\r\n\r\n"), "", "nothing to ask");
        assert_eq!(run("HTTP/1.1 404 Not Found\r\ncontent-length: 2\r\nconnection: close\r\n\r\n{}"), ask, "the turn is over");
        assert_eq!(run("HTTP/1.1 200 OK\r\ncontent-length: 40\r\nconnection: close\r\n\r\n{\"\"}"), ask, "cut off");
        let slow = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        assert_eq!(answer_or_ask(config(slow.local_addr().unwrap()).path.clone(), &b"{}"[..], Duration::from_millis(300)), ask, "too slow");
        let open = std::net::TcpStream::connect(slow.local_addr().unwrap()).unwrap();
        assert_eq!(answer_or_ask(config(slow.local_addr().unwrap()).path.clone(), open, Duration::from_millis(300)), ask, "the call never ends");
        let gone = write_curl_config(dir.path(), "http://127.0.0.1:1/x").unwrap();
        assert_eq!(answer_or_ask(gone.path.clone(), &b"{}"[..], long), ask, "nobody there");
        assert_eq!(answer_or_ask(dir.path().join("none.curl"), &b"{}"[..], long), ask, "no config");
    }

    #[test]
    fn mcp_calls_and_the_sessions_tool_results_folder_come_from_the_payload() {
        // Recorded from claude 2.1.326 (Nov 17), the image trimmed
        let msg = json!({"session_id": "1e0695b0-0780-4de2-8bde-9303851e57f9",
            "transcript_path": "/home/o/.claude/projects/-w/1e0695b0-0780-4de2-8bde-9303851e57f9.jsonl",
            "hook_event_name": "PostToolUse", "tool_name": "mcp__flux__generate_image", "tool_input": {},
            "tool_response": [{"type": "text", "text": "Here is your picture."}],
            "tool_use_id": "toolu_01", "mcp_server": {"name": "flux", "source": "dynamic"}});
        assert_eq!(mcp_call(&msg), Some(("flux", "generate_image")));
        assert_eq!(
            tool_results_dir(&msg).unwrap(),
            Path::new("/home/o/.claude/projects/-w/1e0695b0-0780-4de2-8bde-9303851e57f9/tool-results")
        );
        let mut other = msg.clone();
        other["hook_event_name"] = json!("PreToolUse");
        assert_eq!(mcp_call(&other), None);
        other = msg.clone();
        other["tool_name"] = json!("Bash");
        assert_eq!(mcp_call(&other), None);
        // A transcript that isn't the session's, or a session id that walks out, gives no folder
        other = msg.clone();
        other["transcript_path"] = json!("/home/o/.claude/projects/-w/other.jsonl");
        assert_eq!(tool_results_dir(&other), None);
        other = msg.clone();
        other["session_id"] = json!("../x");
        other["transcript_path"] = json!("/home/o/../x.jsonl");
        assert_eq!(tool_results_dir(&other), None);
        // 0.11: the pre-push design note goes after a Bash call's own output, which stays
        let out = add_context("The push went. kwant's design check found 1 AI-design tell");
        assert_eq!(out["hookSpecificOutput"]["hookEventName"], "PostToolUse");
        assert_eq!(out["hookSpecificOutput"]["additionalContext"], "The push went. kwant's design check found 1 AI-design tell");
        assert!(out["hookSpecificOutput"].get("updatedMCPToolOutput").is_none());
        let out = replace_output("Image saved in this chat as flux-generate_image-1.png (id a1); the person sees it there.");
        assert_eq!(out["hookSpecificOutput"]["hookEventName"], "PostToolUse");
        assert_eq!(out["hookSpecificOutput"]["updatedMCPToolOutput"][0]["type"], "text");
        // The media hook's matcher leaves kwnt's own permission server alone (claude's regexes are JavaScript's)
        assert_eq!(MCP_MATCHER, "^mcp__(?!kwnt(?:_tools)?__)");
        assert!(saves_media_for("flux") && saves_media_for("kwnt-images"));
        assert!(!saves_media_for("kwnt") && !saves_media_for("kwnt_tools"));
    }
}
