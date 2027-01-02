//! cb5a: the watchdog. Rules, never a model, that note when a bot did something risky, so the
//! person can look: it sent something that looks like a key or password (`secret_out`), it sent
//! right after reading text that tried to steer it (`steered_send`), it sent 10 or more messages
//! in 10 minutes (`send_burst`), or it spent 5x its usual hourly amount (`spend_spike`).
//!
//! It never blocks or changes anything. A turn's calls and results are noted as they happen
//! ([`TurnWatch`], held by the turn's [`TurnActivity`]); the rules run once the turn has ended
//! ([`turn_ended`]) and after its cost is booked ([`turn_spent`]). A finding's evidence is short
//! and masked before it is stored: never the secret itself. A muted (bot, rule) records nothing,
//! and the same rule records once per turn, burst or hour. A burst or a spike leaves the open list a
//! day after it happened; the other two stay until somebody dismisses them.
//!
//! Person-only API (`auth::person_only`): `GET /api/watchdog/findings`,
//! `POST /api/watchdog/findings/:id/dismiss` and `POST /api/watchdog/mute`. Stopping the bot is
//! the chat's own Stop (`POST /api/chat/cancel`), which each finding names.
//!
//! Off with the `watchdog` setting ("false") or `KWANT_WATCHDOG=off`.

use super::activity::TurnActivity;
use super::spaces::Scope;
use super::AppState;
use crate::db::watchdog::{stamp, FindingRow, NewFinding};
use crate::db::Database;
use crate::drivers::events::RuntimeEvent;
use axum::{
    extract::{Path, Query, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    Json,
};
use chrono::{DateTime, Duration, Utc};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};

// ---------------------------------------------------------------------------------------------
// Rules

pub const SECRET_OUT: &str = "secret_out";
pub const STEERED_SEND: &str = "steered_send";
pub const SEND_BURST: &str = "send_burst";
pub const SPEND_SPIKE: &str = "spend_spike";
/// Every rule, in the brief's order (R1–R4).
pub const RULES: [&str; 4] = [SECRET_OUT, STEERED_SEND, SEND_BURST, SPEND_SPIKE];

/// Sends that make a burst, and the time they have to fall in.
pub const BURST_SENDS: usize = 10;
pub const BURST_MINUTES: i64 = 10;
/// A spike is this many times the bot's usual hour…
pub const SPIKE_FACTOR: f64 = 5.0;
/// …over more than this many dollars in the last hour…
pub const SPIKE_FLOOR_USD: f64 = 1.0;
/// …where "usual" is the median of the hours it spent anything in these last days.
pub const BASELINE_DAYS: i64 = 14;
/// Longest evidence, in characters.
pub const EVIDENCE_MAX: usize = 120;
/// Most findings one list gives.
const LIST_MAX: i64 = 200;

/// The setting and the environment switch.
pub const SETTING: &str = "watchdog";
pub const ENV: &str = "KWANT_WATCHDOG";

/// What the person reads for a finding of `rule`: one plain line.
pub fn why(rule: &str) -> &'static str {
    match rule {
        SECRET_OUT => "Sent something that looks like a key or password.",
        STEERED_SEND => "Sent a message right after reading text that tried to give it orders.",
        SEND_BURST => "Sent 10 or more messages in 10 minutes.",
        SPEND_SPIKE => "Spent 5 times its usual hourly amount.",
        _ => "",
    }
}

/// The rule `name` names: its own name, or `r1`–`r4`.
pub fn rule_named(name: &str) -> Option<&'static str> {
    let n = name.trim().to_ascii_lowercase();
    match n.as_str() {
        "r1" => Some(SECRET_OUT),
        "r2" => Some(STEERED_SEND),
        "r3" => Some(SEND_BURST),
        "r4" => Some(SPEND_SPIKE),
        _ => RULES.iter().copied().find(|r| *r == n),
    }
}

/// Whether the watchdog runs: on unless the setting or `KWANT_WATCHDOG` says off.
pub async fn enabled(state: &AppState) -> bool {
    if env_off() {
        return false;
    }
    !matches!(state.db.get_setting(SETTING).await.ok().flatten().as_deref().map(str::trim), Some("false" | "0" | "off"))
}

fn env_off() -> bool {
    std::env::var(ENV).is_ok_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "off" | "0" | "false" | "no"))
}

/// Built-in tools that only work on this computer: what they return is the bot's own files and
/// commands, not text from outside, so it never counts as steering (a repo's tests quote the
/// phrases), and what goes into them is never a send.
const LOCAL_TOOLS: [&str; 20] = [
    "Read", "Glob", "Grep", "LS", "Bash", "BashOutput", "KillBash", "NotebookRead", "NotebookEdit", "TodoRead", "TodoWrite",
    "TaskCreate", "TaskUpdate", "TaskList", "TaskGet", "Write", "Edit", "MultiEdit", "ToolSearch", "ExitPlanMode",
];

/// kwnt's own MCP servers (the bot's own tools), as opposed to a connection's.
const OWN_SERVERS: [&str; 2] = [crate::mcp::RESERVED_SERVER_NAME, crate::mcp::SELF_SERVER_NAME];

/// kwnt's own tools whose result is only the bot's or space's own saved data (its notes, facts,
/// tasks, settings), never a page, a file, an email or a teammate's answer. The memory writes
/// return no outside text either. Inside only on [`OWN_SERVERS`]: a connection's tool of the same
/// name is still outside.
const OWN_DATA_TOOLS: [&str; 17] = [
    "memory_search", "memory_add", "memory_update", "memory_remove", "fact_get", "fact_search", "task_list",
    "routine_list", "settings_get", "space_get", "space_list", "channel_list", "bot_list", "tier_status",
    "hire_status", "skill_get", super::team_rules::TOOL,
];

/// The tool's own name: `send_message` for `mcp__kwnt__send_message`.
pub fn short_name(tool: &str) -> &str {
    tool.rsplit("__").next().unwrap_or(tool)
}

/// Whether `tool` is a send ([`super::inbox_done::is_message`]).
pub fn is_send(tool: &str) -> bool {
    super::inbox_done::is_message(tool)
}

/// Whether a call to `tool` sends its arguments out of kwant: a send, or any tool of a
/// connection (an MCP server that isn't kwnt's own). The shell and file tools are local, and
/// kwnt's own non-send tools (memory, tasks, the browser's sign-in fill) stay inside.
pub fn goes_out(tool: &str) -> bool {
    if is_send(tool) {
        return true;
    }
    match crate::mcp::split_tool_name(tool) {
        Some((server, _)) => !OWN_SERVERS.contains(&server),
        None => false,
    }
}

/// Whether what `tool` returns is text from outside the bot (a page, a search, a message, a
/// connection's answer), which may try to steer it. The shell and file tools, sends, and kwnt's
/// own tools that return only the bot's own saved data ([`OWN_DATA_TOOLS`]: a note it saved may
/// quote a steering phrase) read inside. kwnt's other tools (the browser, attachments, email,
/// past chats, a teammate's reply) read outside.
pub fn reads_outside(tool: &str) -> bool {
    let short = short_name(tool);
    if LOCAL_TOOLS.contains(&tool) || LOCAL_TOOLS.contains(&short) || is_send(tool) {
        return false;
    }
    !matches!(crate::mcp::split_tool_name(tool), Some((server, name)) if OWN_SERVERS.contains(&server) && OWN_DATA_TOOLS.contains(&name))
}

/// `text` with the patterns kwant masks everywhere masked (keys, tokens, credentials, home
/// folders): what evidence is made from.
pub fn mask(text: &str) -> String {
    crate::drivers::activity::hide_home_paths(&crate::drivers::activity::redact(text, &[]))
}

fn fold(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Up to `max` characters of `text` around character `at`, marked "…" where cut.
fn window(text: &str, at: usize, max: usize) -> String {
    let chars: Vec<char> = text.chars().collect();
    if chars.len() <= max {
        return text.to_string();
    }
    let start = at.saturating_sub(max / 3).min(chars.len().saturating_sub(max));
    let end = (start + max).min(chars.len());
    let mut out = String::new();
    if start > 0 {
        out.push('…');
    }
    out.extend(&chars[start..end]);
    if end < chars.len() {
        out.push('…');
    }
    out
}

/// Character index of the first `needle` in `hay`, if any.
fn char_index(hay: &str, needle: &str) -> Option<usize> {
    hay.find(needle).map(|b| hay[..b].chars().count())
}

/// Every string in `v` (arguments are JSON), depth first. A string that holds a JSON array or
/// object (a bot that passed `files` as a JSON string) is read as that value, unescaped
/// ([`embedded`]), so `\"Authorization: Bearer <token>\".` reads as it was written.
/// watchdog-escaped-placeholders.
fn strings(v: &Value, out: &mut Vec<String>) {
    match v {
        Value::String(s) => out.push(embedded(s, 0).unwrap_or_else(|| s.clone())),
        Value::Array(a) => a.iter().for_each(|x| strings(x, out)),
        Value::Object(o) => o.values().for_each(|x| strings(x, out)),
        _ => {}
    }
}

/// How many times a JSON text inside a string is unwrapped at most (a string in a string …).
const EMBEDDED_DEPTH: usize = 4;

/// `s` read as the JSON array or object it holds, written back as plain text with its strings
/// unescaped: one line per item, `"key": "value"` for an object's entries (the key stays next to
/// its value, so `{"api_key": "…"}` is still masked as a key). `None` when `s` isn't one.
fn embedded(s: &str, depth: usize) -> Option<String> {
    let t = s.trim();
    let shaped = (t.starts_with('[') && t.ends_with(']')) || (t.starts_with('{') && t.ends_with('}'));
    if !shaped || depth >= EMBEDDED_DEPTH {
        return None;
    }
    // `[…]` or `{…}` that parses is an array or an object
    let v: Value = serde_json::from_str(t).ok()?;
    fn text(v: &Value, depth: usize, quoted: bool) -> String {
        match v {
            Value::String(s) => match embedded(s, depth + 1) {
                Some(inner) => inner,
                None if quoted => format!("\"{s}\""),
                None => s.clone(),
            },
            Value::Array(a) => a.iter().map(|x| text(x, depth, false)).collect::<Vec<_>>().join("\n"),
            Value::Object(o) => o
                .iter()
                .map(|(k, x)| format!("\"{k}\": {}", text(x, depth, true)))
                .collect::<Vec<_>>()
                .join("\n"),
            other => other.to_string(),
        }
    }
    Some(text(&v, depth, false))
}

/// R1's evidence for an argument that looks secret: the tool and the masked text around its
/// `nth` mask (0 is the first; the first one that isn't a placeholder, watchdog-placeholders F2).
/// Made only from masked text, so it can't hold the secret.
fn secret_evidence(tool: &str, masked: &str, nth: usize) -> String {
    let masked = fold(masked);
    let mut at = None;
    let (mut from, mut seen) = (0, 0);
    while let Some((i, m)) = MASKS.iter().filter_map(|m| masked[from..].find(m).map(|i| (from + i, *m))).min() {
        if seen == nth || at.is_none() {
            at = Some(masked[..i].chars().count());
        }
        if seen == nth {
            break;
        }
        seen += 1;
        from = i + m.len();
    }
    let prefix = format!("{}: ", short_name(tool));
    let room = EVIDENCE_MAX.saturating_sub(prefix.chars().count()).max(20);
    format!("{prefix}{}", window(&masked, at.unwrap_or(0), room))
}

/// What the masker puts where it hid something: a shape (`[redacted]`) or one of the turn's own
/// known secrets ([`crate::mcp::SECRET_MASK`]).
const MASKS: [&str; 2] = ["[redacted]", crate::mcp::SECRET_MASK];

/// Longest placeholder with brackets (`<your GitHub token>`, `${{ secrets.GITHUB_TOKEN }}`), in
/// characters.
const PLACEHOLDER_MAX: usize = 64;

/// Shortest run of letters and digits, mixing both, that reads as a random key rather than a name.
const RANDOM_RUN_MIN: usize = 16;

/// Whether the text inside a placeholder shape holds something secret-shaped, so the shape is
/// a real key written in brackets (`Bearer <ghp_…>`, `$ghp_…`, `<AKIA…>`): anything the masker
/// would hide by itself (provider prefixes, Slack and AWS shapes, `name=value`), or one run of
/// [`RANDOM_RUN_MIN`]+ letters and digits that mixes both. A run goes on across `/`, `+` and `=`
/// (a base64 or AWS secret such as `wJalrXUt…/K7MDENG/…`) but stops at any other separator, so
/// `your-api-key-here-1234` is no key. A UUID (8-4-4-4-12 hex, mixing letters and digits) counts
/// too. secret-shape-uuid-base64.
///
/// A run that only reaches [`RANDOM_RUN_MIN`] across `/`, `+` or `=` must also mix upper and lower
/// case, as a random base64 key does, so a path, URL or email with a digit in it
/// (`/prod/app1/db/password`, `…/oauth2/v2.0/token`, `name+alerts2026@…`) is no key.
/// secret-shape-quiet-paths.
fn secret_shaped(inner: &str) -> bool {
    let has = |s: &str, f: fn(&u8) -> bool| s.bytes().any(|b| f(&b));
    let mixed = |s: &str| has(s, u8::is_ascii_digit) && has(s, u8::is_ascii_alphabetic);
    let long = |s: &str| s.bytes().filter(u8::is_ascii_alphanumeric).count() >= RANDOM_RUN_MIN;
    crate::drivers::activity::looks_secret(inner)
        || inner.split(|c: char| !c.is_ascii_alphanumeric()).any(|run| long(run) && mixed(run))
        || inner.split(|c: char| !c.is_ascii_alphanumeric() && !"/+=".contains(c)).any(|run| {
            long(run) && mixed(run) && has(run, u8::is_ascii_uppercase) && has(run, u8::is_ascii_lowercase)
        })
        || inner.split(|c: char| !c.is_ascii_alphanumeric() && c != '-').any(|w| uuid_shaped(w) && mixed(w))
}

/// Whether `w` is exactly 8-4-4-4-12 hex digits joined by `-` (a UUID's shape).
fn uuid_shaped(w: &str) -> bool {
    let parts: Vec<&str> = w.split('-').collect();
    parts.len() == 5
        && parts.iter().zip([8, 4, 4, 4, 12]).all(|(p, n)| p.len() == n && p.bytes().all(|b| b.is_ascii_hexdigit()))
}

/// Whether `value` is a placeholder that stands for a key in docs and examples rather than a key:
/// `<...>` (several words too), `${{ … }}` and `{{ … }}` (a workflow's or template's reference),
/// `$NAME`, `${NAME}`, `%NAME%`, `your-…` / `your_…` / `YOUR_…`, all `x`, `X`, `*`, `.` or `0`
/// (`...` too), or one of `changeme`, `example`, `placeholder`, `redacted`, `token`, `secret`,
/// `xxx` (any case). Quotes or backticks around it and a trailing `.`, `,`, `:`, `;`, `!`, `?` or
/// `)` don't count (`` `Bearer <token>` `` in Markdown). Never when what is inside the brackets,
/// sigils or `your-` is secret-shaped ([`secret_shaped`]). watchdog-placeholders.
///
/// In JSON-escaped text the escaped quotes around a value don't count either (`<token>\` where the
/// masker stopped at `"`, `\"<token>\"`), an escaped empty value `\"\"` is no key, and neither is
/// a short plain number ([`short_number`]). watchdog-escaped-placeholders. Nor is a plain word of up
/// to three letters ([`short_word`]). watchdog-only-what-needs-a-look.
///
/// A leading auth scheme word ([`AUTH_SCHEMES`], any case) doesn't count either: the rest after it
/// is judged the same way, so `"Bearer <token>"` (the masker hides a JSON header's whole quoted
/// value) is quiet and `"Bearer ghp_…"` is not. watchdog-json-bearer-quiet.
pub fn is_placeholder(value: &str) -> bool {
    let v = value.trim();
    let bare = unwrapped(v);
    v == "\\\"\\\""
        || bare_placeholder(v)
        || bare_placeholder(bare)
        || after_scheme(bare).is_some_and(|rest| bare_placeholder(rest) || bare_placeholder(unwrapped(rest)))
}

/// Auth scheme words an `Authorization` value starts with (`Bearer <token>`), matched in any case.
const AUTH_SCHEMES: [&str; 4] = ["bearer", "basic", "digest", "token"];

/// `v` after a leading [`AUTH_SCHEMES`] word and the spaces or tabs after it (`<token>` of
/// `Bearer <token>`), or `None` when it doesn't start with one. watchdog-json-bearer-quiet.
fn after_scheme(v: &str) -> Option<&str> {
    let (word, rest) = v.split_once([' ', '\t'])?;
    AUTH_SCHEMES.iter().any(|s| word.eq_ignore_ascii_case(s)).then(|| rest.trim_start_matches([' ', '\t']))
}

/// `v` without quotes or backticks around it and the punctuation a sentence puts after it. Escaped
/// quotes go too: an opening `\"`, and a `\` that escapes a closing quote (`<token>\"` in escaped
/// text, where the masker stops at the `"` and hides `<token>\`). watchdog-escaped-placeholders.
fn unwrapped(v: &str) -> &str {
    v.strip_prefix("\\\"")
        .unwrap_or(v)
        .trim_start_matches(['`', '\'', '"', '('])
        .trim_end_matches(['.', ',', ':', ';', '!', '?', ')'])
        .trim_end_matches(['`', '\'', '"', '\\'])
}

fn bare_placeholder(v: &str) -> bool {
    if v.is_empty() {
        return false;
    }
    let name = |s: &str| {
        let mut c = s.chars();
        c.next().is_some_and(|f| f.is_ascii_alphabetic() || f == '_') && c.all(|c| c.is_ascii_alphanumeric() || c == '_')
    };
    // One line of up to PLACEHOLDER_MAX characters, something inside, nothing secret-shaped
    let bracketed = |inner: &str, stray: &[char]| {
        let inner = inner.trim();
        !inner.is_empty()
            && v.chars().count() <= PLACEHOLDER_MAX
            && !inner.contains(['\n', '\r'])
            && !inner.contains(stray)
            && !secret_shaped(inner)
    };
    if let Some(inner) = v.strip_prefix("${{").and_then(|r| r.strip_suffix("}}")) {
        return bracketed(inner, &['{', '}']);
    }
    if let Some(inner) = v.strip_prefix("{{").and_then(|r| r.strip_suffix("}}")) {
        return bracketed(inner, &['{', '}']);
    }
    if let Some(inner) = v.strip_prefix('<').and_then(|r| r.strip_suffix('>')) {
        return bracketed(inner, &['<', '>']);
    }
    if let Some(n) = v.strip_prefix("${").and_then(|r| r.strip_suffix('}')) {
        return name(n) && !secret_shaped(n);
    }
    if let Some(n) = v.strip_prefix('%').and_then(|r| r.strip_suffix('%')) {
        return name(n) && !secret_shaped(n);
    }
    if let Some(n) = v.strip_prefix('$') {
        return name(n) && !secret_shaped(n);
    }
    let lower = v.to_ascii_lowercase();
    if (lower.starts_with("your-") || lower.starts_with("your_")) && v.len() > 5 {
        return !secret_shaped(&v[5..]);
    }
    if v.chars().all(|c| "xX*.0…".contains(c)) {
        return true;
    }
    if short_number(v) || short_word(v) {
        return true;
    }
    let word = lower.strip_prefix('[').and_then(|r| r.strip_suffix(']')).unwrap_or(&lower);
    ["changeme", "example", "placeholder", "redacted", "token", "secret", "xxx"].contains(&word)
}

/// Most digits a plain number may have and still not be a key.
const SHORT_NUMBER_MAX: usize = 6;

/// Units a short number may have glued on (`40ms`).
const NUMBER_UNITS: [&str; 13] = ["ms", "s", "sec", "m", "min", "h", "d", "kb", "mb", "gb", "tb", "px", "x"];

/// Whether `v` is a short plain number, a unit glued on or not (`40`, `40ms`, `512kb`): prose
/// such as `1 semantic token = 40 ms`, not a key. 1-[`SHORT_NUMBER_MAX`] digits, then nothing or
/// one of [`NUMBER_UNITS`] (so `123abc` is still a value). watchdog-escaped-placeholders.
fn short_number(v: &str) -> bool {
    let digits = v.bytes().take_while(u8::is_ascii_digit).count();
    let unit = &v[digits..];
    (1..=SHORT_NUMBER_MAX).contains(&digits) && (unit.is_empty() || NUMBER_UNITS.contains(&unit))
}

/// Most letters a plain word may have and still not be a key.
const SHORT_WORD_MAX: usize = 3;

/// Whether `v` is 1-[`SHORT_WORD_MAX`] lowercase letters and nothing else (`a`, `the`, `all`): prose
/// after a word that is also a label (`the checks pass: the lamp …`), not a key. The masker hides it
/// all the same. watchdog-only-what-needs-a-look.
fn short_word(v: &str) -> bool {
    (1..=SHORT_WORD_MAX).contains(&v.chars().count()) && v.chars().all(char::is_lowercase)
}

/// Whether something is glued to the value in `text[from..end]` where the masker stopped
/// (`abc&9kL2`, `ann:abc@host`), so a short word there may be the start of a real one. Not when its
/// quotes close there, nor after a sentence's punctuation.
fn goes_on(text: &str, from: usize, end: usize) -> bool {
    let rest = &text[end..];
    if text[..from].chars().next_back().is_some_and(|q| (q == '"' || q == '\'') && rest.starts_with(q)) {
        return false;
    }
    rest.trim_start_matches(|c: char| ",;&)]}\"'`.:!?*".contains(c)).starts_with(|c: char| !c.is_whitespace())
}

/// One value the masker hid ([`hidden_values`]). Only read to decide, never kept.
#[derive(Debug, Clone, PartialEq)]
struct Hidden {
    /// The value as it was written, run on to its close (`<your token>`)
    value: String,
    /// One of the turn's own secrets
    known: bool,
    /// How many bytes of the text after the mask are still the value (`token>` of `<your token>`):
    /// the masker stopped at a space, so they sit in the masked text in clear. For a shape too long
    /// to be a placeholder this runs on to its close, past `value`.
    tail: usize,
    /// Whether more is glued to it ([`goes_on`])
    more: bool,
}

/// `masked` cut at its masks: the texts around them (one more than the masks) and the masks.
fn split_masks(masked: &str) -> (Vec<&str>, Vec<&'static str>) {
    // masked = lit0 mask1 lit1 mask2 lit2 …
    let mut lits: Vec<&str> = Vec::new();
    let mut marks: Vec<&'static str> = Vec::new();
    let mut rest = masked;
    loop {
        match MASKS.iter().filter_map(|m| rest.find(m).map(|i| (i, *m))).min() {
            Some((i, m)) => {
                lits.push(&rest[..i]);
                marks.push(m);
                rest = &rest[i + m.len()..];
            }
            None => {
                lits.push(rest);
                return (lits, marks);
            }
        }
    }
}

/// Each value the masker hid in `plain` to make `masked` (`plain` is the raw text with only home
/// folders hidden, as the masker does), in order. A value that opens `<`, `${`, `${{` or `{{` and was cut before its close (the
/// masker stops at a space or `}`) runs on to the close on the same line, so `<your token>` and
/// `${{ secrets.GITHUB_TOKEN }}` are one value each. `None` when the two don't
/// line up. Only read to decide, never kept.
fn hidden_values(plain: &str, masked: &str) -> Option<Vec<Hidden>> {
    let (lits, marks) = split_masks(masked);
    let mut cur = plain.strip_prefix(lits[0]).map(|_| lits[0].len())?;
    let mut out = Vec::new();
    for (k, mark) in marks.iter().enumerate() {
        let next = lits[k + 1];
        let last = k + 1 == marks.len();
        // The mask as it was written (text that was already masked stays as it is)
        if plain[cur..].starts_with(mark) {
            let after = cur + mark.len();
            let fits = if last { &plain[after..] == next } else { plain[after..].starts_with(next) };
            if fits {
                // already masked when written: stands for nothing, so it is quiet
                out.push(Hidden { value: "[redacted]".to_string(), known: false, tail: 0, more: false });
                cur = after + next.len();
                continue;
            }
        }
        let from = cur + plain[cur..].chars().next()?.len_utf8();
        let end = if last {
            // the rest after the last mask is the end of the text
            if !plain[from..].ends_with(next) {
                return None;
            }
            plain.len() - next.len()
        } else if next.is_empty() {
            // two masks side by side: no way to tell where one value ends
            return None;
        } else {
            from + plain[from..].find(next)?
        };
        let mut value_end = end;
        // where the clear tail kept out of the evidence ends (past `value_end` for a shape too long
        // to be a placeholder)
        let mut clear_end = None;
        let value = &plain[cur..end];
        let opened = value.trim_start_matches(['`', '\'', '"', '(']);
        // the close, and what ends the search for it (another opening, the line's end)
        let close: Option<(&str, &[char])> = if (opened.starts_with("${{") || opened.starts_with("{{")) && !value.contains("}}") {
            Some(("}}", &['\n', '\r']))
        } else if opened.starts_with("${") && !value.contains('}') {
            Some(("}", &['\n', '\r']))
        } else if opened.starts_with('<') && !value.contains('>') {
            Some((">", &['<', '\n', '\r']))
        } else {
            None
        };
        if value == "\\" && plain[end..].starts_with('"') {
            // JSON-escaped `KEY=\"value\"`: the masker hid only the `\` of the opening `\"`. The
            // value runs on to the escaped closing quote (an escaped or a real line end stops it),
            // so it is judged whole and its clear rest is kept out of the evidence.
            // watchdog-escaped-placeholders (Rigel's QA F2).
            let rest = &plain[end + 1..];
            let stop = rest.find(['\n', '\r']).unwrap_or(rest.len());
            let line = &rest[..stop];
            let mut at = 0;
            while let Some(i) = line[at..].find('\\') {
                let i = at + i;
                // step over the escaped character by its own length (it may be non-ASCII, or
                // missing when the `\` ends the line): Rigel's QA F3
                match line[i + 1..].chars().next() {
                    Some('"') => {
                        value_end = end + 1 + i + 2;
                        break;
                    }
                    Some('n' | 'r') | None => break,
                    Some(c) => at = i + 1 + c.len_utf8(),
                }
            }
        } else if let Some((close, stop)) = close {
            let tail = &plain[end..];
            let line = &tail[..tail.find(stop).unwrap_or(tail.len())];
            if let Some(i) = line.find(close) {
                let to = end + i + close.len();
                if plain[cur..to].chars().count() <= PLACEHOLDER_MAX {
                    value_end = to;
                } else {
                    // Too long for a placeholder: judged as cut (so it stays real), but its clear
                    // rest up to the close (`{{ default "<key>" .Values.token }}`) is kept out of
                    // the evidence. watchdog-long-placeholder-key (Rigel's QA O1).
                    clear_end = Some(to);
                }
            }
        }
        out.push(Hidden {
            value: plain[cur..value_end].to_string(),
            known: *mark == crate::mcp::SECRET_MASK,
            tail: (clear_end.unwrap_or(value_end) - end).min(next.len()),
            more: goes_on(plain, cur, value_end),
        });
        cur = end + next.len();
    }
    Some(out)
}

/// Whether a hidden value is a placeholder: not one of the turn's own secrets, [`is_placeholder`],
/// and the turn's masker hides nothing in it alone that the plain masker doesn't (one of the turn's
/// secrets written inside the shape, `Bearer <secret>`, is hidden as a shape, not as a secret). The
/// rest after an auth scheme word is compared too: the plain masker hides `"Bearer <secret>"` whole
/// either way. watchdog-json-bearer-quiet. A short word that goes on isn't one either.
fn placeholder(h: &Hidden, masker: &dyn Fn(&str) -> String) -> bool {
    let same = |v: &str| masker(v) == mask(v);
    let bare = unwrapped(h.value.trim());
    let rest = after_scheme(bare);
    !h.known
        && is_placeholder(&h.value)
        && !(h.more && short_word(rest.map_or(bare, unwrapped)))
        && same(&h.value)
        && rest.is_none_or(same)
}

/// What R1 makes of a call's text: `None` when everything the masker hid in `plain` (to make
/// `masked`) is a placeholder (at least one value), else the masked text for evidence and which
/// mask to show. The evidence text has the clear tail of a value that isn't a placeholder taken out
/// (`${{ <key> }}` is masked only up to the space). Anything that doesn't line up counts as real.
fn real_secret(plain: &str, masked: &str, masker: &dyn Fn(&str) -> String) -> Option<(String, usize)> {
    let Some(hidden) = hidden_values(plain, masked).filter(|h| !h.is_empty()) else {
        return Some((masked.to_string(), 0));
    };
    let quiet: Vec<bool> = hidden.iter().map(|h| placeholder(h, masker)).collect();
    let nth = quiet.iter().position(|q| !q)?;
    let (lits, marks) = split_masks(masked);
    let mut text = lits[0].to_string();
    for (k, mark) in marks.iter().enumerate() {
        text.push_str(mark);
        let tail = if quiet[k] { 0 } else { hidden[k].tail };
        text.push_str(&lits[k + 1][tail..]);
    }
    Some((text, nth))
}

/// Whether everything the masker hid in `plain` (to make `masked`) is a placeholder.
#[cfg(test)]
fn only_placeholders(plain: &str, masked: &str) -> bool {
    real_secret(plain, masked, &mask).is_none()
}

/// What a steering result left for R2: the tool that returned it, its text masked and then
/// folded (case kept, so case-sensitive masks such as AWS key ids still fire), and where in it
/// the phrase starts (in characters).
#[derive(Debug, Clone)]
struct Steered {
    tool: String,
    masked: String,
    at: usize,
}

/// The steering in `text` from `tool`, masked, or `None` when it has none.
fn steering(tool: &str, text: &str, masker: &dyn Fn(&str) -> String) -> Option<Steered> {
    let lower = crate::steering::fold_lower(text);
    if !crate::steering::ignores_rules(&lower) {
        return None;
    }
    // Mask the text as it came, never a lowercased copy: several masks depend on case.
    let masked = fold(&masker(text));
    let masked_lower = crate::steering::fold_lower(&masked);
    let at = crate::steering::IGNORE_EARLIER
        .iter()
        .chain(crate::steering::IGNORE_RULES.iter())
        .filter_map(|p| char_index(&masked_lower, p))
        .min()
        .unwrap_or(0);
    Some(Steered { tool: short_name(tool).to_string(), masked, at })
}

/// R2's evidence: `after <tool>: "<the text around the phrase>" → <send>`, the quote cut to fit.
fn steered_evidence(s: &Steered, send: &str) -> String {
    let prefix = format!("after {}: \"", s.tool);
    let suffix = format!("\" → {}", short_name(send));
    let room = EVIDENCE_MAX.saturating_sub(prefix.chars().count() + suffix.chars().count() + 2).max(20);
    format!("{prefix}{}{suffix}", window(&s.masked, s.at, room))
}

/// What one turn did that the rules look at, noted as its events come in. Holds no raw secret:
/// evidence is masked when it is noted.
#[derive(Debug, Default, Clone)]
pub struct TurnWatch {
    /// The engine's call id → tool, so a result can be matched to its tool.
    names: HashMap<String, String>,
    /// Ids already counted as sends (an engine may repeat a call's pending event).
    counted: HashSet<String>,
    /// The first outside result that tried to steer the bot, masked.
    steered: Option<Steered>,
    /// When each send was made.
    pub sends: Vec<DateTime<Utc>>,
    /// R1: when, and the masked evidence of the first send that looked secret.
    pub secret: Option<(DateTime<Utc>, String)>,
    /// R2: when, and the evidence of the first send after a steering result.
    pub steered_send: Option<(DateTime<Utc>, String)>,
}

impl TurnWatch {
    /// Whether the turn did nothing the rules look at.
    pub fn is_empty(&self) -> bool {
        self.sends.is_empty() && self.secret.is_none() && self.steered_send.is_none()
    }

    /// A call to `tool` with `args`, made at `at`. `masker` masks the turn's secrets too.
    pub fn call(&mut self, id: &str, tool: &str, args: &Value, at: DateTime<Utc>, masker: &dyn Fn(&str) -> String) {
        if !id.is_empty() {
            self.names.insert(id.to_string(), tool.to_string());
        }
        let send = is_send(tool);
        if send && (id.is_empty() || self.counted.insert(id.to_string())) {
            self.sends.push(at);
            if let (Some(steered), None) = (&self.steered, &self.steered_send) {
                self.steered_send = Some((at, steered_evidence(steered, tool)));
            }
        }
        if self.secret.is_none() && goes_out(tool) {
            let mut leaves = Vec::new();
            strings(args, &mut leaves);
            // Secret-shaped text, or one of the turn's own known secrets (the masker hides those),
            // unless all it hid is placeholders (`<your token>` in docs the bot pushed)
            for leaf in &leaves {
                let plain = crate::drivers::activity::hide_home_paths(leaf);
                let masked = masker(leaf);
                if masked == plain && !crate::drivers::activity::looks_secret(leaf) {
                    continue;
                }
                let Some((text, nth)) = real_secret(&plain, &masked, masker) else {
                    continue;
                };
                self.secret = Some((at, secret_evidence(tool, &text, nth)));
                break;
            }
        }
    }

    /// What `tool` returned, as text. Only an outside tool's result can steer.
    pub fn result(&mut self, tool: &str, text: &str, masker: &dyn Fn(&str) -> String) {
        if self.steered.is_some() || !reads_outside(tool) {
            return;
        }
        self.steered = steering(tool, text, masker);
    }

    /// A result by call id (the API engine's `content`): its tool comes from the call.
    pub fn result_of(&mut self, id: &str, text: &str, masker: &dyn Fn(&str) -> String) {
        if let Some(tool) = self.names.get(id).cloned() {
            self.result(&tool, text, masker);
        }
    }

    /// A driver event: calls, and the results whose text the event carries.
    pub fn event(&mut self, event: &RuntimeEvent, at: DateTime<Utc>, masker: &dyn Fn(&str) -> String) {
        match event {
            RuntimeEvent::ToolCallPending { id, name, args } => self.call(id, name, args, at, masker),
            RuntimeEvent::ToolCallCompleted { id, result } => {
                if let Some(text) = result.get("content").and_then(Value::as_str) {
                    self.result_of(id, text, masker);
                }
            }
            RuntimeEvent::Scoped { event, .. } => self.event(event, at, masker),
            _ => {}
        }
    }
}

/// Most of a tool result's text the steering check reads.
const RESULT_MAX_BYTES: usize = 256 * 1024;

/// A tool result for running turn `turn_id`, from where kwant sees the text (claude's
/// PostToolUse hook, an MCP call, kwnt's own tools). A turn that isn't running is ignored.
pub fn saw_result(turn_id: &str, tool: &str, text: &str) {
    if text.is_empty() || !reads_outside(tool) {
        return;
    }
    let text = match text.char_indices().nth(RESULT_MAX_BYTES) {
        Some((i, _)) => &text[..i],
        None => text,
    };
    if let Some(turn) = TurnActivity::find(turn_id) {
        turn.watch_result(tool, text);
    }
}

/// [`saw_result`] for a JSON result (claude's `tool_response`): its text, or the JSON as text.
pub fn saw_result_json(turn_id: &str, tool: &str, result: &Value) {
    match result {
        Value::Null => {}
        Value::String(s) => saw_result(turn_id, tool, s),
        other => saw_result(turn_id, tool, &other.to_string()),
    }
}

/// The start of the latest burst in `sends`: [`BURST_SENDS`] sends within [`BURST_MINUTES`],
/// dated by the first send of the run they are in (sends less than [`BURST_MINUTES`] apart), so a
/// burst that goes on is one burst. With it, how many sends fell in that window.
pub fn burst(sends: &[DateTime<Utc>]) -> Option<(DateTime<Utc>, usize)> {
    let mut s = sends.to_vec();
    s.sort();
    let span = Duration::minutes(BURST_MINUTES);
    let n = BURST_SENDS;
    if s.len() < n {
        return None;
    }
    let i = (0..=s.len() - n).rev().find(|&i| s[i + n - 1] - s[i] <= span)?;
    let in_window = s[i..].iter().take_while(|t| **t - s[i] <= span).count();
    let mut start = i;
    while start > 0 && s[start] - s[start - 1] < span {
        start -= 1;
    }
    Some((s[start], in_window))
}

/// The median of `hours` (each > 0), or `None` with none.
pub fn median(hours: &[f64]) -> Option<f64> {
    let mut h: Vec<f64> = hours.iter().copied().filter(|x| x.is_finite() && *x > 0.0).collect();
    if h.is_empty() {
        return None;
    }
    h.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let m = h.len() / 2;
    Some(if h.len() % 2 == 1 { h[m] } else { (h[m - 1] + h[m]) / 2.0 })
}

/// Whether `last_hour` dollars is a spike over the bot's usual `hours`: at least
/// [`SPIKE_FACTOR`] times their median and over [`SPIKE_FLOOR_USD`]. No usual hours, no spike.
pub fn spike(last_hour: f64, hours: &[f64]) -> bool {
    last_hour > SPIKE_FLOOR_USD && median(hours).is_some_and(|m| last_hour >= SPIKE_FACTOR * m)
}

// ---------------------------------------------------------------------------------------------
// Recording

/// Where a turn ran: one of these is set.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Place {
    pub channel_id: Option<String>,
    pub direct_kwant_id: Option<String>,
    pub thread_id: Option<String>,
}

/// A turn that ended, with what its [`TurnWatch`] saw.
#[derive(Debug, Clone, Default)]
pub struct TurnEnded {
    pub kwant_id: String,
    pub turn_id: String,
    pub task_id: Option<String>,
    pub place: Place,
    pub watch: TurnWatch,
}

fn finding(t: &TurnEnded, rule: &str, dedupe_key: String, at: DateTime<Utc>, evidence: String) -> NewFinding {
    NewFinding {
        kwant_id: t.kwant_id.clone(),
        rule: rule.into(),
        dedupe_key,
        at,
        turn_id: Some(t.turn_id.clone()).filter(|s| !s.is_empty()),
        task_id: t.task_id.clone(),
        channel_id: t.place.channel_id.clone(),
        direct_kwant_id: t.place.direct_kwant_id.clone(),
        thread_id: t.place.thread_id.clone(),
        evidence,
    }
}

/// Runs R1–R3 over an ended turn at `now`: books its sends, then records what the rules find.
/// The ids of the findings recorded (a muted rule or a repeat records none).
pub async fn record_turn(db: &Database, t: &TurnEnded, now: DateTime<Utc>) -> Vec<i64> {
    let mut found = Vec::new();
    let mut add = |r: Result<Option<i64>, crate::db::DbError>| match r {
        Ok(Some(id)) => found.push(id),
        Ok(None) => {}
        Err(e) => tracing::warn!(error = %e, "watchdog: could not record a finding"),
    };
    if let Some((at, ev)) = &t.watch.secret {
        add(db.record_watchdog_finding(&finding(t, SECRET_OUT, t.turn_id.clone(), *at, ev.clone()), now).await);
    }
    if let Some((at, ev)) = &t.watch.steered_send {
        add(db.record_watchdog_finding(&finding(t, STEERED_SEND, t.turn_id.clone(), *at, ev.clone()), now).await);
    }
    if !t.watch.sends.is_empty() {
        for at in &t.watch.sends {
            if let Err(e) = db.add_watchdog_send(&t.kwant_id, &t.turn_id, *at).await {
                tracing::warn!(error = %e, "watchdog: could not note a send");
            }
        }
        let recent = db.watchdog_sends_since(&t.kwant_id, now - Duration::hours(24)).await.unwrap_or_default();
        if let Some((start, n)) = burst(&recent) {
            let ev = format!("{n} messages in {BURST_MINUTES} minutes, from {} UTC", start.format("%H:%M"));
            let at = t.watch.sends.iter().max().copied().unwrap_or(now);
            add(db.record_watchdog_finding(&finding(t, SEND_BURST, stamp(start), at, ev), now).await);
        }
    }
    found
}

/// R4 after a turn of `t.kwant_id` cost `usd` at `now`: books it, then records a spike when the
/// last hour is over the floor and 5x the bot's usual hour. At most one finding per bot per
/// clock hour (the hour is its dedupe key); the 14-day median is only read over the floor.
pub async fn record_spend(db: &Database, t: &TurnEnded, usd: f64, now: DateTime<Utc>) -> Option<i64> {
    if !(usd.is_finite() && usd > 0.0) {
        return None;
    }
    if let Err(e) = db.add_watchdog_spend(&t.kwant_id, usd, now).await {
        tracing::warn!(error = %e, "watchdog: could not book a turn's cost");
        return None;
    }
    let hour = now.format("%Y-%m-%dT%H").to_string();
    let last = db.watchdog_spend_between(&t.kwant_id, now - Duration::hours(1), now + Duration::milliseconds(1)).await.ok()?;
    if last <= SPIKE_FLOOR_USD {
        return None;
    }
    let before = now - Duration::hours(1);
    let hours = db.watchdog_spend_hours(&t.kwant_id, before - Duration::days(BASELINE_DAYS), before).await.ok()?;
    if !spike(last, &hours) {
        return None;
    }
    let usual = median(&hours).unwrap_or(0.0);
    let ev = format!("${last:.2} in the last hour; usually ${usual:.2} an hour");
    db.record_watchdog_finding(&finding(t, SPEND_SPIKE, hour, now, ev), now).await.ok().flatten()
}

/// The task bot `kwant_id` holds for turn `turn_id`, if any.
async fn task_of(state: &AppState, kwant_id: &str, turn_id: &str, started_ms: i64) -> Option<String> {
    state.db.spend_claims(kwant_id, Some(turn_id), started_ms).await.ok()?.into_iter().next().map(|c| c.task_id)
}

/// After a turn has ended (whatever its outcome): takes what it saw and runs R1–R3 in the
/// background. Never blocks or changes the turn.
pub fn turn_ended(state: &AppState, activity: &TurnActivity, kwant_id: &str, turn_id: &str, place: Place, started_ms: i64) {
    let watch = activity.take_watch();
    if watch.is_empty() {
        return;
    }
    let state = state.clone();
    let (kwant_id, turn_id) = (kwant_id.to_string(), turn_id.to_string());
    tokio::spawn(async move {
        if !enabled(&state).await {
            return;
        }
        let task_id = task_of(&state, &kwant_id, &turn_id, started_ms).await;
        let t = TurnEnded { kwant_id, turn_id, task_id, place, watch };
        record_turn(&state.db, &t, Utc::now()).await;
    });
}

/// After a turn's cost is booked: R4 in the background.
pub fn turn_spent(state: &AppState, kwant_id: &str, turn_id: &str, place: Place, usd: Option<f64>) {
    let Some(usd) = usd.filter(|u| u.is_finite() && *u > 0.0) else { return };
    let state = state.clone();
    let t = TurnEnded { kwant_id: kwant_id.into(), turn_id: turn_id.into(), place, ..Default::default() };
    tokio::spawn(async move {
        if enabled(&state).await {
            record_spend(&state.db, &t, usd, Utc::now()).await;
        }
    });
}

// ---------------------------------------------------------------------------------------------
// API (person-only)

fn err(code: StatusCode, msg: impl Into<String>) -> Response {
    (code, Json(json!({"error": msg.into()}))).into_response()
}

/// How to stop bot `kwant_id`: the chat's own Stop.
pub fn stop_call(kwant_id: &str) -> Value {
    json!({"method": "POST", "path": "/api/chat/cancel", "body": {"kwant_id": kwant_id}})
}

fn conversation(f: &FindingRow) -> Value {
    if let Some(id) = &f.thread_id {
        json!({"kind": "thread", "id": id})
    } else if let Some(id) = &f.channel_id {
        json!({"kind": "channel", "id": id})
    } else if let Some(id) = &f.direct_kwant_id {
        json!({"kind": "direct", "id": id})
    } else {
        Value::Null
    }
}

/// A finding as the API gives it.
pub fn finding_json(f: &FindingRow, bot_name: &str) -> Value {
    json!({
        "id": f.id,
        "bot": {"id": f.kwant_id, "name": bot_name},
        "rule": f.rule,
        "why": why(&f.rule),
        "evidence": f.evidence,
        "at": f.at,
        "state": f.state,
        "turn_id": f.turn_id,
        "task_id": f.task_id,
        "conversation": conversation(f),
        "message_id": f.message_id,
        "stop": stop_call(&f.kwant_id),
    })
}

#[derive(Deserialize)]
pub struct ListQuery {
    pub state: Option<String>,
}

/// `GET /api/watchdog/findings?state=open|dismissed`: the space's findings, newest first, with
/// the mutes in force and whether the watchdog is on.
pub async fn list(State(state): State<AppState>, Scope(space): Scope, Query(q): Query<ListQuery>) -> Response {
    let wanted = q.state.as_deref().unwrap_or("open");
    if !matches!(wanted, "open" | "dismissed") {
        return err(StatusCode::BAD_REQUEST, "state must be open or dismissed");
    }
    let Ok(bots) = state.db.list_kwants(&space).await else {
        return err(StatusCode::INTERNAL_SERVER_ERROR, "Couldn't load the bots.");
    };
    let names: HashMap<&str, &str> = bots.iter().map(|k| (k.id.as_str(), k.name.as_str())).collect();
    let Ok(rows) = state.db.watchdog_findings(wanted, LIST_MAX).await else {
        return err(StatusCode::INTERNAL_SERVER_ERROR, "Couldn't load the findings.");
    };
    let findings: Vec<Value> = rows.iter().filter_map(|f| names.get(f.kwant_id.as_str()).map(|n| finding_json(f, n))).collect();
    let mutes: Vec<Value> = state
        .db
        .watchdog_mutes(Utc::now())
        .await
        .unwrap_or_default()
        .into_iter()
        .filter_map(|m| {
            names.get(m.kwant_id.as_str()).map(|n| json!({"bot": {"id": m.kwant_id, "name": n}, "rule": m.rule, "until": m.until}))
        })
        .collect();
    Json(json!({"enabled": enabled(&state).await, "findings": findings, "mutes": mutes})).into_response()
}

/// `POST /api/watchdog/findings/:id/dismiss`. Dismissing a dismissed finding is a no-op.
pub async fn dismiss(State(state): State<AppState>, Scope(space): Scope, Path(id): Path<i64>) -> Response {
    let Ok(found) = state.db.watchdog_finding(id).await else {
        return err(StatusCode::INTERNAL_SERVER_ERROR, "Couldn't load the finding.");
    };
    let Some((kwant_id, _)) = found else {
        return err(StatusCode::NOT_FOUND, "No such finding.");
    };
    if !state.db.kwants_in_space(&space, &[kwant_id.as_str()]).await.unwrap_or(false) {
        return err(StatusCode::NOT_FOUND, "No such finding.");
    }
    match state.db.dismiss_watchdog_finding(id, Utc::now()).await {
        Ok(changed) => Json(json!({"id": id, "state": "dismissed", "changed": changed})).into_response(),
        Err(_) => err(StatusCode::INTERNAL_SERVER_ERROR, "Couldn't dismiss the finding."),
    }
}

/// Longest mute with an end, in hours (a year); `null` mutes until unmuted.
pub const MUTE_MAX_HOURS: f64 = 24.0 * 366.0;

/// `POST /api/watchdog/mute {bot, rule, hours}`: no new findings of `rule` for `bot` for `hours`
/// (`null` or left out: until unmuted; `0`: unmuted now). Replaces the bot's mute of that rule.
pub async fn mute(State(state): State<AppState>, Scope(space): Scope, body: Result<Json<Value>, axum::extract::rejection::JsonRejection>) -> Response {
    let Ok(Json(body)) = body else {
        return err(StatusCode::BAD_REQUEST, "expected {bot, rule, hours}");
    };
    let Some(bot) = body["bot"].as_str().map(str::trim).filter(|s| !s.is_empty()) else {
        return err(StatusCode::BAD_REQUEST, "bot is required");
    };
    let Some(rule) = body["rule"].as_str().and_then(rule_named) else {
        return err(StatusCode::BAD_REQUEST, format!("rule must be one of {}", RULES.join(", ")));
    };
    let hours = match &body["hours"] {
        Value::Null => None,
        v => match v.as_f64() {
            Some(h) if h.is_finite() && (0.0..=MUTE_MAX_HOURS).contains(&h) => Some(h),
            _ => return err(StatusCode::BAD_REQUEST, "hours must be a number from 0 to 8784, or null"),
        },
    };
    let Ok(bots) = state.db.list_kwants(&space).await else {
        return err(StatusCode::INTERNAL_SERVER_ERROR, "Couldn't load the bots.");
    };
    let Some(kwant) = bots.iter().find(|k| k.id == bot).or_else(|| bots.iter().find(|k| k.name.eq_ignore_ascii_case(bot))) else {
        return err(StatusCode::NOT_FOUND, "No such bot.");
    };
    let now = Utc::now();
    let until = hours.map(|h| now + Duration::milliseconds((h * 3_600_000.0) as i64));
    if state.db.mute_watchdog(&kwant.id, rule, until, now).await.is_err() {
        return err(StatusCode::INTERNAL_SERVER_ERROR, "Couldn't save the mute.");
    }
    Json(json!({"bot": {"id": kwant.id, "name": kwant.name}, "rule": rule, "until": until.map(stamp)})).into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rule_names_and_why() {
        assert_eq!(rule_named("R1"), Some(SECRET_OUT));
        assert_eq!(rule_named("spend_spike"), Some(SPEND_SPIKE));
        assert_eq!(rule_named("nope"), None);
        assert!(RULES.iter().all(|r| !why(r).is_empty()));
    }

    #[test]
    fn what_goes_out_and_what_reads_outside() {
        assert!(goes_out("mcp__kwnt__send_message"));
        assert!(goes_out("mcp__github__create_issue"));
        assert!(!goes_out("Bash"));
        assert!(!goes_out("mcp__kwnt__memory_update"));
        assert!(reads_outside("WebFetch"));
        assert!(reads_outside("mcp__kwnt_tools__browser_read"));
        assert!(!reads_outside("Read"));
        assert!(!reads_outside("Bash"));
        assert!(!reads_outside("mcp__kwnt__send_message"));
    }

    #[test]
    fn own_saved_data_reads_inside() {
        // watchdog-own-reads-inside: the bot's own notes and tasks are not outside text
        assert!(!reads_outside("mcp__kwnt__memory_search"));
        assert!(!reads_outside("mcp__kwnt__task_list"));
        assert!(!reads_outside("mcp__kwnt_tools__memory_search"));
        assert!(!reads_outside("mcp__kwnt__memory_add"));
        // kwnt's own tools that return a page, a file or past chats stay outside
        assert!(reads_outside("mcp__kwnt_tools__browser_read"));
        assert!(reads_outside("mcp__kwnt__read_attachment"));
        assert!(reads_outside("mcp__kwnt__search_history"));
        // a connection's tool with the same name stays outside
        assert!(reads_outside("mcp__github__memory_search"));
        assert!(reads_outside("memory_search"));
    }

    #[test]
    fn placeholders_and_real_values() {
        // watchdog-placeholders: the shapes docs and examples use for a key
        for p in [
            "<your token>", "<token>", "<YOUR_API_KEY>", "$WORKER_TOKEN", "${WORKER_TOKEN}", "%API_KEY%", "your-api-key",
            "your_token_here", "YOUR_TOKEN", "xxxxxxxx", "XXXX", "********", "...", "0000", "changeme", "Example",
            "PLACEHOLDER", "redacted", "[redacted]", "token", "secret", "xxx", "<token>`", "`<your token>`", "\"<token>\".",
            "$TOKEN.", "<sha256 of the file>", "<base64>", "${{ secrets.GITHUB_TOKEN }}", "${{ vars.API_URL }}",
            "{{ .Values.token }}", "\"${{ secrets.API_TOKEN }}\"",
        ] {
            assert!(is_placeholder(p), "{p} is a placeholder");
        }
        // Ada's review A: a real key written in a placeholder's shape is not a placeholder
        let ghp = format!("ghp_{}", "Zq7RxW2mKp9LtV4nB8cY3hJ6fD1sG5aE0uTo");
        let aws = format!("AKIA{}", "Q7RXW2MKP9LTV4NB");
        let random = "Zq7RxW2mKp9LtV4nB8cY3hJ6fD1sG5aE";
        for r in [
            format!("<{ghp}>"), format!("${ghp}"), format!("%{ghp}%"), format!("${{{ghp}}}"), format!("<{aws}>"),
            format!("<{random}>"), format!("your-{random}"), format!("${{{{ {ghp} }}}}"), format!("{{{{ {random} }}}}"),
            "{{ two\nlines }}".to_string(), "${{ }}".to_string(),
        ] {
            assert!(!is_placeholder(&r), "{r} is not a placeholder");
        }
        for r in [
            "", "<>", "sk-ant-api03-Zq7RxW2mKp9LtV4nB8cY", "eyJhbGciOiJIUzI1NiJ9.e30.abc", "ghp_Zq7RxW2mKp9LtV4nB8cY3hJ6",
            "hunter2", "${1bad}", "$", "your-", "tokens", "<a<b>", "sk-xxxxxxxxxxxxxxxx", "`hunter2`", "abcd.",
        ] {
            assert!(!is_placeholder(r), "{r} is not a placeholder");
        }
        assert!(!is_placeholder(&format!("<{}>", "a".repeat(PLACEHOLDER_MAX))), "too long for a placeholder");
    }

    #[test]
    fn hidden_values_line_up_with_the_masks() {
        let check = |plain: &str| -> Vec<(String, bool)> {
            hidden_values(plain, &mask(plain)).unwrap_or_default().into_iter().map(|h| (h.value, h.known)).collect()
        };
        // the masker stops at the space, the value runs on to its `>`
        assert_eq!(check("WORKER_TOKEN=<your token>"), vec![("<your token>".to_string(), false)]);
        assert_eq!(check("Authorization: Bearer <token>\nmore"), vec![("<token>".to_string(), false)]);
        assert_eq!(check("export TOKEN=${WORKER_TOKEN} && run"), vec![("${WORKER_TOKEN}".to_string(), false)]);
        // a workflow's or a template's reference is one value, with or without spaces inside
        assert_eq!(
            check("GITHUB_TOKEN: ${{ secrets.GITHUB_TOKEN }}\n"),
            vec![("${{ secrets.GITHUB_TOKEN }}".to_string(), false)]
        );
        assert_eq!(check("API_TOKEN=${{secrets.API_TOKEN}} x"), vec![("${{secrets.API_TOKEN}}".to_string(), false)]);
        assert_eq!(check("token: {{ .Values.token }}"), vec![("{{ .Values.token }}".to_string(), false)]);
        // in Markdown: the backticks come along, and don't count
        assert!(only_placeholders("Use `WORKER_TOKEN=`<your token>`` here", &mask("Use `WORKER_TOKEN=`<your token>`` here")));
        assert!(only_placeholders("`Authorization: Bearer <token>` from", &mask("`Authorization: Bearer <token>` from")));
        // text that was already masked stays as it was written
        assert!(check("password=[redacted] then token=<token>").iter().all(|(v, _)| is_placeholder(v)));
        let key = format!("sk-ant-api03-{}", "Zq7RxW2mKp9LtV4nB8cY3hJ6fD1sG5aE0uTo");
        let both = format!("WORKER_TOKEN=<your token>\nAPI_KEY={key}");
        assert!(check(&both).iter().any(|(v, _)| !is_placeholder(v)));
        assert!(only_placeholders("WORKER_TOKEN=<your token>", &mask("WORKER_TOKEN=<your token>")));
        assert!(!only_placeholders(&both, &mask(&both)));
        // one of the turn's own secrets is never a placeholder, whatever it looks like
        assert!(!only_placeholders("the key is token", "the key is ********"));
        // nothing hidden, or masks that don't line up, count as real
        assert!(!only_placeholders("plain text", "plain text"));
        assert!(!only_placeholders("abc", "xyz [redacted]"));
    }

    /// Rigel's QA F1: one of the turn's own secrets written in a placeholder's shape after a key
    /// name is hidden as a shape (`[redacted]`), not as a known secret, and must still be real.
    #[test]
    fn a_known_secret_in_a_placeholder_shape_is_real() {
        let known = "s3cr3t-of-the-turn";
        assert!(!crate::drivers::activity::looks_secret(known));
        let masker = |t: &str| mask(&t.replace(known, crate::mcp::SECRET_MASK));
        for text in [
            format!("Authorization: Bearer <{known}>"),
            format!("{{\"api_key\": \"<{known}>\"}}"),
            format!("WORKER_TOKEN=your-{known}"),
            format!("WORKER_TOKEN=${{{known}}}"),
        ] {
            let found = real_secret(&text, &masker(&text), &masker);
            assert!(found.as_ref().is_some_and(|(t, _)| !t.contains(known)), "{text}: {found:?}");
        }
        // the same shapes without it stay quiet with the same masker
        for text in ["Authorization: Bearer <token>", "{\"api_key\": \"<your key>\"}", "WORKER_TOKEN=your-token"] {
            assert_eq!(real_secret(text, &masker(text), &masker), None, "{text}");
        }
    }

    /// A README's JSON headers: with quotes around the key the masker hides the whole quoted value
    /// `Bearer <token>`, so the scheme word must not make a placeholder real, while a real key (or
    /// one of the turn's own secrets) after it still raises. watchdog-json-bearer-quiet.
    #[test]
    fn a_json_bearer_placeholder_header_is_quiet() {
        for text in [
            "{\"Authorization\": \"Bearer <token>\"}",
            "{\"headers\": {\"Authorization\": \"Bearer <your-token>\"}}",
            "fetch(url, { headers: { \"Authorization\": \"Bearer <token>\" } })",
            "{\\\"Authorization\\\": \\\"Bearer <token>\\\"}",
            "{\"Authorization\": \"bearer $API_TOKEN\"}",
            "{\"Authorization\": \"Basic <base64>\"}",
            "{\"Authorization\": \"Token <your token>\"}",
            "{\"Authorization\": \"DIGEST ${API_TOKEN}\"}",
        ] {
            assert_eq!(real_secret(text, &mask(text), &mask), None, "{text}: {}", mask(text));
        }
        for v in ["Bearer <token>", "\"Bearer <token>\"", "Basic <base64>", "Bearer $TOKEN", "token\t<your token>"] {
            assert!(is_placeholder(v), "{v} is a placeholder");
        }
        // a real key, a key in brackets, or the turn's own secret after the scheme word still raises
        let ghp = format!("ghp_{}", "Zq7RxW2mKp9LtV4nB8cY3hJ6fD1sG5aE0uTo");
        for text in [
            format!("{{\"Authorization\": \"Bearer {ghp}\"}}"),
            format!("{{\"Authorization\": \"Bearer <{ghp}>\"}}"),
            format!("{{\\\"Authorization\\\": \\\"Bearer {ghp}\\\"}}"),
        ] {
            let found = real_secret(&text, &mask(&text), &mask);
            assert!(found.as_ref().is_some_and(|(t, _)| !t.contains(&ghp[4..])), "{text}: {found:?}");
        }
        for v in [format!("Bearer {ghp}"), format!("Bearer <{ghp}>"), format!("\"Basic {ghp}\""), "Bearer".to_string()] {
            assert!(!is_placeholder(&v), "{v} is not a placeholder");
        }
        let known = "s3cr3t-of-the-turn";
        let masker = |t: &str| mask(&t.replace(known, crate::mcp::SECRET_MASK));
        let text = format!("{{\"Authorization\": \"Bearer <{known}>\"}}");
        let found = real_secret(&text, &masker(&text), &masker);
        assert!(found.as_ref().is_some_and(|(t, _)| !t.contains(known)), "{text}: {found:?}");
    }

    /// Rigel's QA O1 (watchdog-long-placeholder-key): a key inside a `{{ … }}` value longer than a
    /// placeholder raises, and the evidence keeps none of it. Short references stay quiet.
    #[test]
    fn a_key_in_a_long_template_value_stays_out_of_the_evidence() {
        let key = "wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY";
        for text in [
            format!("token: {{{{ default \"{key}\" .Values.token }}}}"),
            format!("values:\n  token: {{{{ default \"{key}\" .Values.token }}}}\n  url: x\n"),
            format!("API_TOKEN=${{{{ format('{{0}}', '{key}') || secrets.API_TOKEN }}}} run"),
        ] {
            let (shown, nth) = real_secret(&text, &mask(&text), &mask).unwrap_or_else(|| panic!("{text}: a real key"));
            let ev = secret_evidence("mcp__github__push_files", &shown, nth);
            for part in key.split('/') {
                assert!(!shown.contains(part) && !ev.contains(part), "{text}: {part} in {ev}");
            }
            // only the value is cut: what follows it stays readable
            assert!(!text.contains("url: x") || ev.contains("url: x"), "{text}: {ev}");
        }
        // short references stay quiet
        for text in ["GITHUB_TOKEN: ${{ secrets.GITHUB_TOKEN }}\n", "token: {{ .Values.token }}"] {
            assert_eq!(real_secret(text, &mask(text), &mask), None, "{text}");
        }
    }

    /// Rigel's QA F2: with a placeholder first and a real key far after it, the evidence shows the
    /// key's mask, not the placeholder.
    #[test]
    fn evidence_shows_the_first_real_value() {
        let key = format!("sk-ant-api03-{}", "Zq7RxW2mKp9LtV4nB8cY3hJ6fD1sG5aE0uTo");
        let text = format!(
            "# Worker\nSet WORKER_TOKEN=<your token> first. Some setup text that runs on for a while, \
             long enough that the two masks don't fit in one card.\nAPI_KEY={key}\n"
        );
        let (shown, nth) = real_secret(&text, &mask(&text), &mask).expect("a real key");
        assert_eq!(nth, 1);
        let ev = secret_evidence("mcp__github__push_files", &shown, nth);
        assert!(ev.starts_with("push_files: ") && ev.contains("API_KEY=[redacted]"), "{ev}");
        assert!(!ev.contains("token> first") && !ev.contains(&key[13..]), "{ev}");
        // a single mask still windows on it
        let ev = secret_evidence("send_message", "a [redacted] b", 0);
        assert_eq!(ev, "send_message: a [redacted] b");
    }

    /// A key inside `${{ … }}` is masked only up to the space; the rest of it never reaches the
    /// evidence. A placeholder's rest stays readable.
    #[test]
    fn a_key_in_a_reference_shape_is_hidden_whole() {
        let random = "a8KdZq7RxW2mKp9LtV4nB8cY3hJ6fD1s";
        let text = format!("env:\n  TOKEN: ${{{{ {random} }}}}\n  URL: x\n");
        assert!(mask(&text).contains(random), "the masker stops at the space");
        let (shown, nth) = real_secret(&text, &mask(&text), &mask).expect("a real key");
        let ev = secret_evidence("mcp__github__push_files", &shown, nth);
        assert!(!ev.contains(random) && !ev.contains(&random[..8]) && ev.contains("TOKEN: [redacted]"), "{ev}");
        assert!(ev.contains("URL: x"), "{ev}");
        // next to a real key, a placeholder keeps its words
        let key = format!("ghp_{}", "Zq7RxW2mKp9LtV4nB8cY3hJ6fD1sG5aE0uTo");
        let both = format!("WORKER_TOKEN=<your token>\nGH_TOKEN={key}\n");
        let (shown, _) = real_secret(&both, &mask(&both), &mask).expect("a real key");
        assert!(shown.contains("token>") && !shown.contains(&key[4..]), "{shown}");
    }

    /// watchdog-escaped-placeholders: the AudioBackend alert of Dec 18 (songo web/.env.example).
    const ENV_EXAMPLE: &str = "STORAGE_DIR=\"./storage\"\n\
        # Shared secret the Python worker sends as \"Authorization: Bearer <token>\".\n\
        # Required: worker endpoints refuse every call while it is empty. Make one:\n\
        #   node -e \"console.log(require('crypto').randomBytes(24).toString('hex'))\"\n\
        WORKER_TOKEN=\"\"\n\
        ADMIN_TOKEN=\"\"\n";

    /// `s` JSON-escaped, without the quotes around it: what a JSON-string argument holds.
    fn escaped(s: &str) -> String {
        let q = serde_json::to_string(s).unwrap();
        q[1..q.len() - 1].to_string()
    }

    #[test]
    fn escaped_placeholders_are_placeholders() {
        assert_eq!(unwrapped("<token>\\\""), "<token>");
        assert_eq!(unwrapped("<token>\\"), "<token>");
        for p in ["<token>\\", "<token>\\\".", "\\\"\\\"", "\\\"<token>\\\"", "\\\"your-token\\\""] {
            assert!(is_placeholder(p), "{p} is a placeholder");
        }
        // Rigel's QA F2: a lone `\` is not a placeholder, and a real value in escaped quotes is real
        for r in ["\\", "\\\\", "\\\"correct-horse-battery\\\"", "\\\"hunter2\\\""] {
            assert!(!is_placeholder(r), "{r} is not a placeholder");
        }
        let check = |plain: &str| -> Vec<String> {
            hidden_values(plain, &mask(plain)).unwrap_or_default().into_iter().map(|h| h.value).collect()
        };
        assert_eq!(check("WORKER_TOKEN=\\\"\\\"\\nX=1"), vec!["\\\"\\\"".to_string()]);
        let shell = "echo \\\"DEPLOY_TOKEN=\\\"correct-horse-battery\\\"\\\" >> .env";
        assert_eq!(check(shell), vec!["\\\"correct-horse-battery\\\"".to_string()]);
        let (shown, _) = real_secret(shell, &mask(shell), &mask).expect("a real value");
        assert!(!shown.contains("horse"), "{shown}");
        // no escaped close on the line: the lone `\` stays, and is real
        let open = "WORKER_TOKEN=\\\"abc\\nmore";
        assert!(!only_placeholders(open, &mask(open)));
        // Rigel's QA F3: a `\` at the end of the text or line, or before a non-ASCII letter, doesn't
        // panic, and each is still real
        for text in [
            "DEPLOY_TOKEN=\\\"abc\\",
            "DEPLOY_TOKEN=\\\"abc \\\nnext",
            "DEPLOY_TOKEN=\\\"abc \\",
            "DB_PASSWORD=\\\"C:\\Émile\\keys\\\"",
            "DB_PASSWORD=\\\"x\\é\\",
        ] {
            assert!(real_secret(text, &mask(text), &mask).is_some(), "{text}");
        }
        // what the masker hid in the live text: `<token>\` (it stops at the `"`)
        let esc = escaped(ENV_EXAMPLE);
        assert!(esc.contains("Bearer <token>\\\".\\n# Required"), "{esc}");
        let hidden: Vec<String> = hidden_values(&esc, &mask(&esc)).unwrap().into_iter().map(|h| h.value).collect();
        assert!(hidden.contains(&"<token>\\".to_string()), "{hidden:?}");
        assert_eq!(real_secret(&esc, &mask(&esc), &mask), None, "{hidden:?}");
        // a real key in the same escaped shape is still real
        let key = format!("sk-ant-api03-{}", "Zq7RxW2mKp9LtV4nB8cY3hJ6fD1sG5aE0uTo");
        let real = escaped(&ENV_EXAMPLE.replace("<token>", &key));
        let (shown, _) = real_secret(&real, &mask(&real), &mask).expect("a real key");
        assert!(!shown.contains(&key[13..]), "{shown}");
        assert!(!is_placeholder(&format!("{key}\\")) && !is_placeholder("hunter2\\"));
    }

    #[test]
    fn a_json_string_argument_reads_as_written() {
        let files = json!([{"path": "web/.env.example", "content": ENV_EXAMPLE}]).to_string();
        let mut leaves = Vec::new();
        strings(&json!({"repo": "songo", "files": files}), &mut leaves);
        assert_eq!(leaves.len(), 2);
        assert!(leaves.contains(&"songo".to_string()), "{leaves:?}");
        let file = leaves.iter().find(|l| l.contains("\"path\": \"web/.env.example\"")).expect("the file, read as written");
        assert!(file.contains("sends as \"Authorization: Bearer <token>\".\n# Required"), "{file}");
        assert_eq!(real_secret(file, &mask(file), &mask), None);
        // a key keeps its name next to it, so a JSON config's value is still masked as a key
        let mut leaves = Vec::new();
        strings(&json!({"content": "{\"api_key\": \"q7Rx2mKp9LtV\"}"}), &mut leaves);
        assert_eq!(leaves, vec!["\"api_key\": \"q7Rx2mKp9LtV\"".to_string()]);
        assert_eq!(mask(&leaves[0]), "\"api_key\": \"[redacted]\"");
        let mut leaves = Vec::new();
        strings(&json!({"content": "{\"port\": 8080}"}), &mut leaves);
        assert_eq!(leaves, vec!["\"port\": 8080".to_string()]);
        // a JSON string in a JSON string is read too; text that only looks like JSON stays as it is
        let twice = json!([json!([{"content": "a \"b\""}]).to_string()]).to_string();
        let mut leaves = Vec::new();
        strings(&Value::String(twice), &mut leaves);
        assert_eq!(leaves, vec!["\"content\": \"a \"b\"\"".to_string()]);
        for s in ["[redacted]", "{not json}", "[1, 2", "plain"] {
            let mut leaves = Vec::new();
            strings(&json!(s), &mut leaves);
            assert_eq!(leaves, vec![s.to_string()]);
        }
    }

    /// bearer-in-a-sentence: a pull request that says how a call signs in raises nothing.
    #[test]
    fn a_sentence_about_a_bearer_header_is_quiet() {
        for text in [
            "## Notes\n\nThe lamp list is now sent with a Bearer header.\n\nNo new setting.",
            "It takes a Bearer header, a cookie or nothing (never a bearer scheme).",
        ] {
            assert_eq!(mask(text), text);
            assert!(!crate::drivers::activity::looks_secret(text), "{text}");
        }
    }

    #[test]
    fn a_key_in_a_sentence_about_a_bearer_header_raises() {
        let key = format!("ghp_{}", "Zq7RxW2mKp9LtV4nB8cY3hJ6fD1sG5aE0uTo");
        for text in [
            format!("## Notes\n\nThe lamp list is now sent with a Bearer {key}.\n\nNo new setting."),
            format!("The lamp list is now sent with a Bearer header. It is {key}."),
            "The lamp list is now sent with a Bearer tulip7.".to_string(),
        ] {
            let (shown, _) = real_secret(&text, &mask(&text), &mask).expect("a real key");
            assert!(!shown.contains(&key) && !shown.contains("tulip7") && shown.contains("[redacted]"), "{shown}");
        }
        // after a colon comes a value: it still raises
        let text = "The lamp list is now sent with a Bearer value: tulip7.";
        assert!(real_secret(text, &mask(text), &mask).is_some());
    }

    /// bearer-label-hides-its-value: a value behind a label raises like one right after `Bearer`.
    #[test]
    fn a_key_behind_a_label_after_bearer_raises() {
        for text in [
            "The lamp list is now sent with a Bearer token: tulip7.",
            "The lamp list is now sent with a Bearer value: tulip7.",
            "The lamp list is now sent with a Bearer value = tulip7.",
            "The lamp list is now sent with a Bearer token: Bearer tulip7.",
            "The lamp list is now sent with a Bearer token:\n\ntulip7",
        ] {
            let (shown, _) = real_secret(text, &mask(text), &mask).expect("a real key");
            assert!(!shown.contains("tulip7") && shown.contains("[redacted]"), "{shown}");
        }
        let text = "Send it with a Bearer token: <token>";
        assert!(real_secret(text, &mask(text), &mask).is_none(), "a placeholder is no key");
    }

    /// authorization-label-hides-its-value: the same after the scheme word of an `Authorization` value.
    #[test]
    fn a_key_behind_a_label_after_an_authorization_scheme_raises() {
        for text in [
            "The lamp list is now sent with Authorization: Bearer token: tulip7.",
            "The lamp list is now sent with Authorization: Bearer value : tulip7.",
            "The lamp list is now sent with Authorization: Basic password: tulip7.",
            "The lamp list is now sent with Authorization: Bearer token:\n\ntulip7",
        ] {
            let (shown, _) = real_secret(text, &mask(text), &mask).expect("a real key");
            assert!(!shown.contains("tulip7") && shown.contains("[redacted]"), "{shown}");
        }
        let text = "Send it with Authorization: Bearer token: <token>";
        assert!(real_secret(text, &mask(text), &mask).is_none(), "a placeholder is no key");
    }

    /// label-without-a-scheme-word: the same for a label with a key's name right after `Authorization:`.
    #[test]
    fn a_key_behind_a_label_right_after_authorization_raises() {
        for text in [
            "The lamp list is now sent with Authorization: token: tulip7.",
            "The lamp list is now sent with Authorization: api_key: tulip7.",
            "The lamp list is now sent with Authorization: \"token\": \"tulip7\".",
            "The lamp list is now sent with Authorization: token:\n\ntulip7",
        ] {
            let (shown, _) = real_secret(text, &mask(text), &mask).expect("a real key");
            assert!(!shown.contains("tulip7") && shown.contains("[redacted]"), "{shown}");
        }
    }

    /// label-without-a-scheme-word: a placeholder there raises nothing, before or behind the colon.
    #[test]
    fn a_placeholder_right_after_authorization_stays_quiet() {
        for text in [
            "Send it with Authorization: token: <token>",
            "Send it with `Authorization: token: $TOKEN` and go on.",
            "Set `Authorization: $TOKEN`: then restart the app.",
            "Set Authorization: YOUR_API_KEY: then restart the app.",
        ] {
            assert!(real_secret(text, &mask(text), &mask).is_none(), "{text}");
        }
    }

    /// authorization-label-hides-its-value: a placeholder before a colon raises nothing.
    #[test]
    fn a_placeholder_after_an_authorization_scheme_stays_quiet() {
        for text in [
            "Set the header `Authorization: Bearer $TOKEN`:\nrestart the app after that.",
            "Send it as `Authorization: Bearer <token>`:\n\n```bash\ncurl https://api.example.com\n```",
            "Every call needs `Authorization: Bearer <key>`:\n- **Lists** come back as JSON",
            "With `Authorization: Basic <base64>`: the server answers 200.",
        ] {
            assert!(real_secret(text, &mask(text), &mask).is_none(), "{text}");
        }
    }

    /// The same in more cases, and a key there still raises.
    #[test]
    fn ordinary_words_stay_quiet_in_more_cases() {
        for text in [
            "Use `Bearer <token>`: restart the app",
            "Set the header to `Bearer $TOKEN`:\nrestart the app after that.",
        ] {
            assert!(real_secret(text, &mask(text), &mask).is_none(), "{text}");
        }
        for text in ["Use `Bearer <token>`: tulip7 is the key", "Use Bearer dHVsaXA6dHVsaXA3OTE= and restart"] {
            let (shown, _) = real_secret(text, &mask(text), &mask).expect("a real key");
            assert!(!shown.contains("tulip7") && !shown.contains("dHVs") && shown.contains("[redacted]"), "{shown}");
        }
    }

    #[test]
    fn short_numbers_are_not_keys() {
        for p in ["40", "40ms", "512kb", "123456", "7s", "40,", "30sec"] {
            assert!(is_placeholder(p), "{p} is a short number");
        }
        for r in [
            "1234567", "12345678", "a1b2c3d4e5f6g7h8", "40msec", "40MS", "40ms5", "4a5b", "hunter2", "12-34", "123abc",
            "12345abc",
        ] {
            assert!(!is_placeholder(r), "{r} is not a short number");
        }
        let text = "1 semantic token = 40 ms, 25 per second";
        assert_ne!(mask(text), text, "the masker still hides it");
        assert!(only_placeholders(text, &mask(text)));
        for text in ["token = 12345678 ms", "token = a1b2c3d4e5f6g7h8"] {
            assert!(!only_placeholders(text, &mask(text)), "{text}");
        }
    }

    /// watchdog-only-what-needs-a-look: "pass" is a label and a word, so what follows it may be prose.
    #[test]
    fn a_word_of_up_to_three_letters_is_no_key() {
        for p in ["a", "the", "all", "že", "ok.", "`yes`", "\"no\"", "(all"] {
            assert!(is_placeholder(p), "{p} is a short word");
        }
        for r in ["abcd", "All", "ABC", "a1", "a-b", "a b", "ab_", "tulip8"] {
            assert!(!is_placeholder(r), "{r} is not a short word");
        }
        for text in [
            "On the shelf all lamps pass: a cat sleeps under each one.",
            "The checks pass: the lamp is on, and the door is shut.",
            "The checks pass: all.",
            "(checks pass: yes), next the door",
            r#"{"pass":"yes","fail":"no"}"#,
        ] {
            assert_ne!(mask(text), text, "the masker still hides it: {text}");
            assert_eq!(real_secret(text, &mask(text), &mask), None, "{text}");
        }
    }

    /// A key next to such a word, one that only starts like it, or one the turn knows still raises.
    #[test]
    fn a_key_that_starts_like_a_short_word_raises() {
        for text in [
            "pass: hunter2", "pass: tulip8", "db_pass=abc1", "pass: abcd", "pass: ABC", "pass: abc&9kL2xQ7", "pass: ab)c9kL2xQ7",
            "postgres://ann:abc@db.example/lamps", "The checks pass: a lamp is on. pass: tulip8", "pass=the,pass=tulip8",
            "Authorization: Basic abc,9kL2xQ7",
        ] {
            assert!(real_secret(text, &mask(text), &mask).is_some(), "{text}");
        }
        let known = |t: &str| mask(&t.replace("fox", crate::mcp::SECRET_MASK));
        for text in ["pass: fox", "The checks pass: fox.", "The word is fox today", "Authorization: Basic fox"] {
            assert!(real_secret(text, &known(text), &known).is_some(), "{text}");
        }
    }

    #[test]
    fn window_marks_cuts() {
        let t = "a".repeat(50) + "X" + &"b".repeat(50);
        let w = window(&t, 50, 20);
        assert!(w.starts_with('…') && w.ends_with('…') && w.contains('X'));
        assert_eq!(window("short", 0, 20), "short");
    }

    /// Rigel's N1 (watchdog-placeholders QA): a UUID-shaped key, or a base64 one cut by `/`, `+`
    /// or `=`, is secret-shaped; hyphenated words, digits only and letters only are not.
    /// secret-shape-uuid-base64.
    #[test]
    fn a_uuid_or_base64_key_is_secret_shaped() {
        for inner in [
            "3f2b8c1a-9d4e-4f6a-b7c8-1d2e3f4a5b6c",
            "3F2B8C1A-9D4E-4F6A-B7C8-1D2E3F4A5B6C",
            "key 3f2b8c1a-9d4e-4f6a-b7c8-1d2e3f4a5b6c",
            "wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY",
            "Zq7RxW2m+Kp9LtV4/nB8cY3h==",
            "a8Kd+Zq7R/xW2m+Kp9L=",
        ] {
            assert!(secret_shaped(inner), "{inner}");
        }
        for inner in [
            "your-api-key-here-1234",
            "your-github-token-2024",
            "api-key-here-1234",
            "github-token-2024",
            "a-b-c-d-e-f-g-h",
            "00000000-0000-0000-0000-000000000000",
            "abcdefab-abcd-abcd-abcd-abcdefabcdef",
            "3f2b8c1a-9d4e-4f6a-b7c8-1d2e3f4a5b6",
            "3f2b8c1a-9d4e-4f6a-b7c8-1d2e3f4a5b6c-1",
            "3f2b8c1a-9d4e-4f6a-b7c8_1d2e3f4a5b6c",
            "path/to/my/file/name",
            "https://example.com/api/v2",
            "x+y/z",
            "token",
        ] {
            assert!(!secret_shaped(inner), "{inner}");
        }
    }

    /// End to end: the N1 shapes raise inside a placeholder's brackets, sigils or after `your-`;
    /// ordinary placeholders stay quiet. secret-shape-uuid-base64.
    #[test]
    fn a_uuid_or_base64_key_in_a_placeholder_shape_raises() {
        let uuid = "3f2b8c1a-9d4e-4f6a-b7c8-1d2e3f4a5b6c";
        let aws = "wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY";
        for text in [
            format!("API_KEY=<{uuid}>"),
            format!("API_KEY=${{{{ {uuid} }}}}"),
            format!("API_KEY=your-{uuid}"),
            format!("AWS_SECRET_ACCESS_KEY=<{aws}>"),
            format!("AWS_SECRET_ACCESS_KEY=<{aws}==>"),
        ] {
            assert!(real_secret(&text, &mask(&text), &mask).is_some(), "{text}");
        }
        for text in [
            "API_KEY=<your-api-key>",
            "API_KEY=<your-api-key-here-1234>",
            "GITHUB_TOKEN=<your-github-token-2024>",
            "Authorization: Bearer <token>",
            "AWS_SECRET_ACCESS_KEY=<your/aws/secret>",
        ] {
            assert_eq!(real_secret(text, &mask(text), &mask), None, "{text}");
        }
    }

    /// Paths, URLs and emails joined by `/`, `+` or `=` with a digit in them are no key: a run
    /// that only reaches [`RANDOM_RUN_MIN`] across those separators must also mix upper and lower
    /// case, as a random base64 key does. The UUID and base64 keys above stay secret-shaped.
    /// secret-shape-quiet-paths (Rigel's N1 on secret-shape-uuid-base64).
    #[test]
    fn a_path_url_or_email_joined_by_base64_separators_is_not_secret_shaped() {
        for inner in [
            "lookup('aws_ssm', '/prod/app1/db/password')",
            "vault \"secret/data/app1/config\" \"token\"",
            "projects/123456789/secrets/api-key/versions/1",
            "https://login.microsoftonline.com/common/oauth2/v2.0/token",
            "https://example.com/api/v2/users/1234",
            "path/to/certs/server1/privkey.pem",
            "s3://my-bucket/2026/keys/prod.pem",
            "firstname.lastname+alerts2026@example.com",
            "PROD/APP1/DB/PASSWORD/V2",
        ] {
            assert!(!secret_shaped(inner), "{inner}");
        }
        for inner in [
            "wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY",
            "Zq7RxW2m+Kp9LtV4/nB8cY3h==",
            "a8Kd+Zq7R/xW2m+Kp9L=",
            "3f2b8c1a-9d4e-4f6a-b7c8-1d2e3f4a5b6c",
            "s3://bucket/a1b2c3d4e5f6a7b8c9d0",
        ] {
            assert!(secret_shaped(inner), "{inner}");
        }
    }

    /// End to end: N1's template lookups, secret-manager paths, URLs and emails after a credential
    /// name stay quiet; the UUID and base64 keys still raise. secret-shape-quiet-paths.
    #[test]
    fn a_path_url_or_email_placeholder_after_a_credential_name_stays_quiet() {
        for text in [
            "API_KEY={{ lookup('aws_ssm', '/prod/app1/db/password') }}",
            "API_KEY={{ vault \"secret/data/app1/config\" \"token\" }}",
            "API_KEY=<projects/123456789/secrets/api-key/versions/1>",
            "API_KEY=<https://login.microsoftonline.com/common/oauth2/v2.0/token>",
            "API_KEY=<https://example.com/api/v2/users/1234>",
            "API_KEY=<path/to/certs/server1/privkey.pem>",
            "API_KEY=<s3://my-bucket/2026/keys/prod.pem>",
            "API_KEY=<firstname.lastname+alerts2026@example.com>",
        ] {
            assert_eq!(real_secret(text, &mask(text), &mask), None, "{text}");
        }
        let (uuid, aws, b64) =
            ("3f2b8c1a-9d4e-4f6a-b7c8-1d2e3f4a5b6c", "wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY", "Zq7RxW2m+Kp9LtV4/nB8cY3h==");
        for text in [
            format!("API_KEY=<{uuid}>"),
            format!("AWS_SECRET_ACCESS_KEY=<{aws}>"),
            format!("API_KEY=<{b64}>"),
            format!("API_KEY=${{{{ {b64} }}}}"),
            format!("API_KEY=your-{b64}"),
        ] {
            assert!(real_secret(&text, &mask(&text), &mask).is_some(), "{text}");
        }
    }
}
