//! Sorts a failed provider call into quota, auth or transient, from its status and error text.

use chrono::{DateTime, Duration, TimeZone, Utc};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FailClass {
    /// Usage limit, out of credits or billing: another account may still work.
    Quota,
    /// Signed out, bad or expired key: another account may still work.
    Auth,
    /// Overloaded, rate limited, timeouts: retry the same account, don't fail over.
    Transient,
}

impl FailClass {
    pub fn as_str(self) -> &'static str {
        match self {
            FailClass::Quota => "quota",
            FailClass::Auth => "auth",
            FailClass::Transient => "transient",
        }
    }

    /// Whether moving to another account of the same engine can help.
    pub fn fails_over(self) -> bool {
        matches!(self, FailClass::Quota | FailClass::Auth)
    }
}

/// A provider call that failed before the model did anything visible.
#[derive(Debug, Clone, PartialEq)]
pub struct ProviderFailure {
    pub class: FailClass,
    /// When a quota resets, if the provider said.
    pub retry_at: Option<DateTime<Utc>>,
    /// A short, redacted excerpt of the provider's message, for the chat notice only.
    pub detail: String,
}

/// How long a quota-limited profile is skipped when the provider gave no reset time.
pub const DEFAULT_QUOTA_COOLDOWN_MINS: i64 = 60;

const QUOTA_PATTERNS: &[&str] = &[
    "usage limit",
    "hit your limit",
    "hit your session limit",
    "hit your weekly limit",
    "hit your opus limit",
    "session limit",
    "weekly limit",
    "reached your limit",
    "limit reached",
    "out of credits",
    "insufficient_quota",
    "exceeded your current quota",
    "usage_limit_exceeded",
    "credit balance is too low",
    "billing_error",
    "payment required",
    "quota",
];

const AUTH_PATTERNS: &[&str] = &[
    "not logged in",
    "not signed in",
    "please run /login",
    "please log in",
    "invalid api key",
    "invalid x-api-key",
    "incorrect api key",
    "invalid_api_key",
    "authentication_error",
    "401 unauthorized",
    "missing bearer",
    "oauth token has expired",
    "token has expired",
    // Claude Code when a sign-in's own time is up. Never "failed to authenticate" alone: a tool's
    // or an MCP server's error says that too
    "login reached its time limit",
    "permission_error",
];

const TRANSIENT_PATTERNS: &[&str] = &[
    "overloaded",
    "rate limit",
    "rate_limit",
    "too many requests",
    "temporarily limiting requests",
    "timed out",
    "timeout",
    "temporarily unavailable",
    "internal server error",
    "bad gateway",
    "service unavailable",
    "connection reset",
    "connection refused",
];

/// Claude Code's own words for a short rate limit: "Server is temporarily limiting requests (not
/// your usage limit)" (2.1.358). They contain "usage limit" and say the opposite.
const NOT_A_USAGE_LIMIT: &str = "not your usage limit";

/// Lowercased `lower` without [`NOT_A_USAGE_LIMIT`], for every check that knows a used-up limit by
/// its words. A real limit named elsewhere in the text still counts.
pub fn without_short_limit(lower: &str) -> String {
    lower.replace(NOT_A_USAGE_LIMIT, "")
}

/// Classifies a failed call. `status` is the HTTP status when there was one. Returns `None` when
/// nothing marks it as a provider failure (then it's an ordinary error and nothing fails over).
pub fn classify(
    status: Option<u16>,
    text: &str,
    now: DateTime<Utc>,
) -> Option<(FailClass, Option<DateTime<Utc>>)> {
    let lower = without_short_limit(&text.to_lowercase());
    let quota = QUOTA_PATTERNS.iter().any(|p| lower.contains(p))
        || hit_your_limit(&lower)
        || has_cli_limit_line(&lower)
        || status == Some(402);
    if quota {
        return Some((FailClass::Quota, Some(quota_reset(text, &lower, now))));
    }
    if AUTH_PATTERNS.iter().any(|p| lower.contains(p)) || matches!(status, Some(401) | Some(403)) {
        return Some((FailClass::Auth, None));
    }
    let transient_status =
        matches!(status, Some(408) | Some(429) | Some(529)) || status.is_some_and(|s| s >= 500);
    if transient_status || TRANSIENT_PATTERNS.iter().any(|p| lower.contains(p)) {
        return Some((FailClass::Transient, None));
    }
    None
}

/// When a quota resets: Claude's `...limit reached|<epoch>`, "try again in 3 hours 20 minutes",
/// "resets in 45m", else now plus the default cooldown. Never more than 7 days out.
fn quota_reset(text: &str, lower: &str, now: DateTime<Utc>) -> DateTime<Utc> {
    let fallback = now + Duration::minutes(DEFAULT_QUOTA_COOLDOWN_MINS);
    let at = epoch_after_pipe(text, now)
        .or_else(|| relative_reset(lower).map(|d| now + d))
        .or_else(|| clock_reset(text, now, &crate::zombie::settings::host_tz().unwrap_or_else(|| "UTC".into())));
    match at {
        Some(t) if t > now && t <= now + Duration::days(7) => t,
        _ => fallback,
    }
}

/// Wordings a CLI uses when it has run out of usage, matched against a whole reply to tell a
/// limit line from an answer. Narrower than [`QUOTA_PATTERNS`]: a bare "quota" is a word a real
/// answer can contain.
const LIMIT_LINE_PATTERNS: &[&str] = &[
    "hit your limit",
    "hit your session limit",
    "hit your weekly limit",
    "hit your opus limit",
    "session limit",
    "weekly limit",
    "usage limit",
    "reached your limit",
    "limit reached",
];

/// Longest reply still treated as "nothing but a limit line".
const LIMIT_LINE_MAX_CHARS: usize = 300;

/// Whether `text` is nothing but a provider's usage-limit message ("You've hit your session
/// limit · resets 3am (Europe/Berlin)"): short, one limit wording, no second paragraph. Such a
/// text is never a reply and never a "While you were away" summary.
pub fn is_limit_line(text: &str) -> bool {
    let t = text.trim();
    if t.is_empty() || t.chars().count() > LIMIT_LINE_MAX_CHARS || t.lines().filter(|l| !l.trim().is_empty()).count() > 2 {
        return false;
    }
    let lower = without_short_limit(&t.to_lowercase());
    LIMIT_LINE_PATTERNS.iter().any(|p| lower.contains(p)) || opens_like_cli_limit(&lower)
}

/// Claude Code's own list of the openers of its usage refusals: `KTr` in the 2.1.296 bundle
/// (`function nxs(e){return KTr.some((n)=>e.startsWith(n))||Wvo.some(...)}`), lowercased, with
/// straight apostrophes, in the bundle's order. Its first two, "You've hit your" and "You've
/// reached your", are left out here: a bot's own answer can open with them ("You've hit your word
/// limit for chapter 3…", QA F1), so they must also name a limit, see [`opens_with_hit_your_limit`].
const CLI_LIMIT_OPENERS: &[&str] = &[
    "you're out of usage credits",
    "your org is out of usage · add funds to continue",
    "your org is out of usage · contact your admin",
    "your seat type doesn't include usage credits",
    "your seat type doesn't include usage",
    "your usage allocation has been disabled by your admin",
    "your group's usage limit is set to $0",
    "fable 5 requires usage credits",
    "you're out of extra usage",
    "your seat type doesn't include extra usage",
];

/// The model families of the bundle's other opener rule, `Wvo`:
/// `/^(?:Fable|Haiku|Mythos|Opus|Sonnet)(?: [^\u00B7\n]{1,40})? requires usage credits\./`.
const CLI_CREDIT_MODELS: &[&str] = &["fable", "haiku", "mythos", "opus", "sonnet"];

/// Whether trimmed, lowercased `lower` opens like one of Claude Code's usage refusals: one of
/// [`CLI_LIMIT_OPENERS`], "<model> requires usage credits.", or "You've hit/reached your <window>
/// limit" (see [`opens_with_hit_your_limit`]), with only a separator (or nothing) after the opener.
/// limit-other-wordings: each of these used to be saved as the bot's reply.
fn opens_like_cli_limit(lower: &str) -> bool {
    let lower = lower.replace('\u{2019}', "'");
    let lower = lower.as_str();
    opens_with_hit_your_limit(lower)
        || CLI_LIMIT_OPENERS.iter().any(|o| lower.strip_prefix(o).is_some_and(separator_follows))
        || requires_usage_credits(lower)
}

/// Whether any line of lowercased `lower` opens like a Claude Code usage refusal
/// ([`opens_like_cli_limit`]). For error text, which can carry the line among others.
pub fn has_cli_limit_line(lower: &str) -> bool {
    lower.lines().any(|l| opens_like_cli_limit(l.trim()))
}

/// The bundle's `Wvo` rule on lowercased `lower`: a model family, at most 40 more characters (no
/// `·`), then " requires usage credits." ("Fable 5 requires usage credits."). Unlike the bundle,
/// the name also refuses `:`, `,` and `;`, so "Sonnet is cheaper: Fable 5 requires usage credits."
/// stays an answer (QA N2).
fn requires_usage_credits(lower: &str) -> bool {
    const KEY: &str = " requires usage credits.";
    CLI_CREDIT_MODELS.iter().filter_map(|m| lower.strip_prefix(m)).any(|rest| {
        rest.find(KEY).is_some_and(|j| {
            let name = &rest[..j];
            name.is_empty()
                || (name.starts_with(' ') && (2..=41).contains(&name.chars().count()) && !name.contains(['·', '\n', ':', ',', ';']))
        })
    })
}

/// Whether what follows a limit wording is nothing, or a separator the CLI puts before the rest
/// (" · resets 9pm", ". Switch to another model", "…"), not a sentence of an answer that carries on.
fn separator_follows(tail: &str) -> bool {
    let tail = tail.trim_start();
    tail.is_empty() || tail.starts_with(['·', '∙', '•', '|', '.', '…'])
}

/// Longest window name [`hit_your_limit`] accepts between "hit your " and "limit".
const LIMIT_WINDOW_MAX_CHARS: usize = 24;

/// Whether lowercased `lower` says "hit your <window> limit" anywhere, for any window ("You've
/// hit your 5-hour limit", "... your Sonnet limit", "... your Opus 4.5 limit"): Claude Code names
/// each new usage window as it adds one, so a fixed list falls behind (limit-5-hour-wording). For
/// error text ([`classify`], mission autofix); a whole reply is judged by the stricter
/// [`is_limit_line`]. "hit your rate limit" is request-rate throttling, not used-up usage, so it
/// stays [`FailClass::Transient`].
pub fn hit_your_limit(lower: &str) -> bool {
    const KEY: &str = "hit your ";
    lower.match_indices(KEY).any(|(i, _)| {
        let rest = &lower[i + KEY.len()..];
        rest.find("limit").is_some_and(|j| limit_window_ok(&rest[..j]))
    })
}

/// The `<window>` of "hit your <window> limit": empty or at most two short words of letters,
/// digits, `-`, `.` and `_`, no sentence break, and no word "rate" ("rate-", "api-rate "). A
/// possessive first word may add one more ("channel's monthly spend", limit-other-wordings); an
/// apostrophe anywhere else is not a window.
fn limit_window_ok(window: &str) -> bool {
    let words: Vec<&str> = window.split_whitespace().collect();
    let possessive = words.first().is_some_and(|w| w.ends_with("'s") || w.ends_with("\u{2019}s"));
    let words_ok = words.len() <= 2 || (possessive && words.len() == 3);
    let apostrophes = |w: &str| w.chars().filter(|c| matches!(c, '\'' | '\u{2019}')).count();
    let apostrophes_ok = words.iter().enumerate().all(|(i, w)| match apostrophes(w) {
        0 => true,
        1 => i == 0 && possessive,
        _ => false,
    });
    let max_chars = if possessive { LIMIT_WINDOW_MAX_CHARS + 8 } else { LIMIT_WINDOW_MAX_CHARS };
    window.chars().count() <= max_chars
        && words_ok
        && apostrophes_ok
        && window.chars().all(|c| c.is_alphanumeric() || matches!(c, ' ' | '-' | '.' | '_' | '\'' | '\u{2019}'))
        && !window.contains(". ")
        && !window.split(|c: char| !c.is_alphanumeric()).any(|w| w == "rate")
}

/// Whether trimmed, lowercased `lower` (straight apostrophes) is shaped like the CLI's own limit
/// sentence: it opens with "You've hit your <window> limit" or "You've reached your <window>
/// limit" ("You've hit your team's shared budget." too) and only a separator (or nothing)
/// follows. A real answer that says "You've hit your word limit for chapter 3, so I trimmed…" is
/// not one (QA F1).
fn opens_with_hit_your_limit(lower: &str) -> bool {
    let Some(rest) = ["you've hit your ", "you have hit your ", "you've reached your ", "you have reached your "]
        .iter()
        .find_map(|k| lower.strip_prefix(k))
    else {
        return false;
    };
    ["limit", "shared budget"].iter().any(|noun| {
        rest.find(noun)
            .is_some_and(|j| limit_window_ok(&rest[..j]) && separator_follows(&rest[j + noun.len()..]))
    })
}

/// "resets 3am (Europe/Berlin)", "resets 5pm", "resets Mon 3:30pm (UTC)", "resets Nov 4, 9am",
/// "reset at 17:00": the next time the wall clock reads that, in the named IANA zone (else
/// `default_tz`, the server's own). `None` when the time or the zone doesn't parse, so the caller
/// falls back to the default cooldown.
fn clock_reset(text: &str, now: DateTime<Utc>, default_tz: &str) -> Option<DateTime<Utc>> {
    let lower = text.to_lowercase();
    let start = ["resets at ", "reset at ", "resets ", "reset "]
        .iter()
        .find_map(|k| lower.find(k).map(|i| i + k.len()))?;
    let tail = &text[start..];
    let zone = tail
        .split_once('(')
        .and_then(|(_, z)| z.split_once(')'))
        .map(|(z, _)| z.trim())
        .filter(|z| !z.is_empty() && z.len() <= 64 && z.chars().all(|c| c.is_ascii_alphanumeric() || "/_+-".contains(c)))
        .unwrap_or(default_tz);
    let head = tail.split('(').next().unwrap_or(tail);
    let mut weekday: Option<chrono::Weekday> = None;
    let mut month: Option<u32> = None;
    let mut day: Option<u32> = None;
    let mut time: Option<chrono::NaiveTime> = None;
    for word in head
        .split(|c: char| c.is_whitespace() || c == ',' || c == '·' || c == '.')
        .filter(|w| !w.is_empty())
    {
        let w = word.to_ascii_lowercase();
        if let Some(t) = parse_clock(&w) {
            time = Some(t);
            break;
        }
        if month.is_some() && day.is_none() {
            day = w.trim_end_matches(|c: char| c.is_ascii_alphabetic()).parse::<u32>().ok();
            if day.is_some() {
                continue;
            }
        }
        if let Some(m) = w.get(..3).and_then(month_number).filter(|_| w.chars().all(|c| c.is_ascii_alphabetic())) {
            month = Some(m);
            continue;
        }
        if weekday.is_none() {
            weekday = w.get(..3).and_then(|d| match d {
                "mon" => Some(chrono::Weekday::Mon),
                "tue" => Some(chrono::Weekday::Tue),
                "wed" => Some(chrono::Weekday::Wed),
                "thu" => Some(chrono::Weekday::Thu),
                "fri" => Some(chrono::Weekday::Fri),
                "sat" => Some(chrono::Weekday::Sat),
                "sun" => Some(chrono::Weekday::Sun),
                _ => None,
            });
        }
    }
    let time = time?;
    let today = crate::routines::local_date(zone, now).ok()??;
    if let (Some(m), Some(d)) = (month, day) {
        use chrono::Datelike;
        for year in [today.year(), today.year() + 1] {
            let date = chrono::NaiveDate::from_ymd_opt(year, m, d)?;
            if let Some(at) = crate::routines::local_instant(zone, date, time).ok()?.filter(|at| *at > now) {
                return Some(at);
            }
        }
        return None;
    }
    let mut date = today;
    // Today at that time, else the next day (or the named weekday) when it has already passed.
    for _ in 0..8 {
        let day_ok = weekday.is_none_or(|w| chrono::Datelike::weekday(&date) == w);
        if day_ok {
            if let Some(at) = crate::routines::local_instant(zone, date, time).ok()?.filter(|at| *at > now) {
                return Some(at);
            }
        }
        date = date.succ_opt()?;
    }
    None
}

fn month_number(m: &str) -> Option<u32> {
    ["jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec"]
        .iter()
        .position(|n| *n == m)
        .map(|i| i as u32 + 1)
}

/// "3am", "3:30pm", "12am", "17:00" (already lower-cased) as a time of day.
fn parse_clock(word: &str) -> Option<chrono::NaiveTime> {
    let (body, pm) = if let Some(b) = word.strip_suffix("am") {
        (b, Some(false))
    } else if let Some(b) = word.strip_suffix("pm") {
        (b, Some(true))
    } else {
        (word, None)
    };
    let (h, m) = match body.split_once(':') {
        Some((h, m)) => (h.parse::<u32>().ok()?, m.parse::<u32>().ok()?),
        None if pm.is_some() => (body.parse::<u32>().ok()?, 0),
        None => return None,
    };
    let h = match pm {
        Some(p) => {
            if !(1..=12).contains(&h) {
                return None;
            }
            (h % 12) + if p { 12 } else { 0 }
        }
        None => h,
    };
    chrono::NaiveTime::from_hms_opt(h, m, 0)
}

fn epoch_after_pipe(text: &str, now: DateTime<Utc>) -> Option<DateTime<Utc>> {
    let (_, rest) = text.split_once('|')?;
    let digits: String = rest
        .trim()
        .chars()
        .take_while(|c| c.is_ascii_digit())
        .collect();
    let secs: i64 = digits.parse().ok()?;
    // Seconds or milliseconds
    let secs = if secs > 100_000_000_000 {
        secs / 1000
    } else {
        secs
    };
    let at = Utc.timestamp_opt(secs, 0).single()?;
    (at > now - Duration::days(1)).then_some(at)
}

/// Sums "<n> day(s)/hour(s)/minute(s)/second(s)" (also "3h 20m", "3h20m") after "in ".
fn relative_reset(lower: &str) -> Option<Duration> {
    let start = [
        "try again in ",
        "resets in ",
        "reset in ",
        "again in ",
        "available in ",
    ]
    .iter()
    .find_map(|k| lower.find(k).map(|i| i + k.len()))?;
    let tail: String = lower[start..].chars().take(60).collect();
    // "3 hours" and "3hours" both become "3hours"; "and" and commas are skipped
    let mut glued: Vec<String> = Vec::new();
    for word in tail.split(|c: char| c.is_whitespace() || c == ',') {
        let word = word.trim_end_matches(['.', ';', ')']);
        if word.is_empty() || word == "and" {
            continue;
        }
        match glued.last_mut() {
            Some(prev)
                if prev.chars().all(|c| c.is_ascii_digit())
                    && word.starts_with(|c: char| c.is_ascii_alphabetic()) =>
            {
                prev.push_str(word)
            }
            _ => glued.push(word.to_string()),
        }
    }
    let mut total = Duration::zero();
    let mut found = false;
    for word in glued {
        let mut rest = word.as_str();
        let mut any = false;
        while !rest.is_empty() {
            let digits = rest.len() - rest.trim_start_matches(|c: char| c.is_ascii_digit()).len();
            if digits == 0 {
                break;
            }
            let n: i64 = rest[..digits].parse().ok()?;
            rest = &rest[digits..];
            let letters = rest.len()
                - rest
                    .trim_start_matches(|c: char| c.is_ascii_alphabetic())
                    .len();
            let unit = &rest[..letters];
            rest = &rest[letters..];
            total += match unit {
                u if u.starts_with('d') => Duration::days(n),
                u if u.starts_with('h') => Duration::hours(n),
                u if u.starts_with("ms") => break,
                u if u.starts_with('m') => Duration::minutes(n),
                u if u.starts_with('s') => Duration::seconds(n),
                _ => break,
            };
            any = true;
        }
        if !any {
            break;
        }
        found = true;
    }
    found.then_some(total)
}

/// Key names (matched case-insensitively, as the whole name or its suffix, so `client_secret`,
/// `x-api-key` and `AWS_SECRET_ACCESS_KEY` count) whose value is a credential when written as
/// `name=value`, `name: value` or, for a `--flag`, `--name value`.
const CREDENTIAL_KEYS: [&str; 16] = [
    "password",
    "passwd",
    "passphrase",
    "secret",
    "token",
    "api_key",
    "apikey",
    "api-key",
    "secret_key",
    "access_key",
    "access_key_id",
    "private_key",
    "private-key",
    "privatekey",
    "authorization",
    "cookie",
];
/// Short key names that only count whole or after `_`/`-` (`db_pass`, `--pass`), so `bypass=1`
/// and `compass: north` are left alone.
const SHORT_CREDENTIAL_KEYS: [&str; 1] = ["pass"];
/// Key names that only count after `_`/`-` (`MYSQL_PWD`, `--pwd`), so the shell's `PWD=/home/x`
/// and `OLDPWD=…` stay readable.
const SEPARATED_CREDENTIAL_KEYS: [&str; 1] = ["pwd"];
/// Slack token prefixes; the whole token is masked (`xoxb-123-abc` → `[redacted]`).
const SLACK_TOKEN_PREFIXES: [&str; 7] = [
    "xoxb-", "xoxp-", "xoxa-", "xoxs-", "xoxe-", "xoxr-", "xapp-",
];

/// An AWS access key ID: `AKIA` (long-term) or `ASIA` (temporary) plus 16 uppercase letters or
/// digits, as a whole word, so "AKIA" alone or a short `AKIA123` stays readable.
fn is_aws_access_key_id(word: &str) -> bool {
    word.len() == 20
        && (word.starts_with("AKIA") || word.starts_with("ASIA"))
        && word[4..]
            .bytes()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
}

pub(crate) fn is_credential_key(name: &str) -> bool {
    let after_separator = |k: &&str, whole: bool| {
        name.strip_suffix(*k)
            .is_some_and(|rest| (whole && rest.is_empty()) || rest.ends_with(['_', '-']))
    };
    CREDENTIAL_KEYS.iter().any(|k| name.ends_with(k))
        || SHORT_CREDENTIAL_KEYS
            .iter()
            .any(|k| after_separator(k, true))
        || SEPARATED_CREDENTIAL_KEYS
            .iter()
            .any(|k| after_separator(k, false))
}

/// Whether `word`, what stands between a bare `Bearer` and the next space, is prose rather than a
/// key: all lowercase ("Bearer token", "bearer of"), also with a sentence's punctuation after it
/// ("a Bearer header."). Punctuation inside it (`abc.def`) or on its own (`...`) is no prose, nor
/// is a word before a colon: a value may follow ([`words_after_bearer`]).
pub(crate) fn is_prose_after_bearer(word: &str) -> bool {
    let bare = word.trim_end_matches(['.', ',', ';', '!', '?', ')']);
    word.is_empty() || (!bare.is_empty() && bare.bytes().all(|b| b.is_ascii_lowercase()))
}

/// Where the scheme word ends in an `Authorization` value that starts at `at` (`Bearer tulip7`), or
/// `None` when it starts with none or nothing follows it.
pub(crate) fn scheme_end(text: &str, at: usize) -> Option<usize> {
    let end = at + text[at..].find(|c: char| !c.is_ascii_alphabetic())?;
    let value = text[end..].trim_start_matches(' ');
    (end > at && text[end..].starts_with(' ') && !value.is_empty()).then_some(end)
}

/// The words an `Authorization` value that starts at `at` hides because of its scheme word, or because
/// of a label in the scheme's place ([`is_key_name_label`]), or `None` when it starts with neither.
/// The live text asks this, and waits while nothing is behind the label yet.
pub(crate) fn words_of_authorization(text: &str, at: usize) -> Option<Vec<(usize, usize)>> {
    match scheme_end(text, at) {
        Some(end) => words_after_scheme(text, end),
        None => is_key_name_label(text, at).then(|| words_from(text, at)),
    }
}

/// Whether the word at `at`, right after `Authorization:`, is a label with a key's name (`token: …`,
/// `"api_key": "…"`, `x-api-key: …`), so the value behind it is hidden as well. Another word before a
/// colon (`tulip7: no access`) can be the key itself, and a placeholder (`$TOKEN`, `YOUR_API_KEY`)
/// stands in for one: what follows those is left alone, and so is a cookie.
fn is_key_name_label(text: &str, at: usize) -> bool {
    let (from, to) = word_range(text, at);
    let name = label_name(&text[from..to]).to_ascii_lowercase();
    is_credential_key(&name)
        && !name.ends_with("cookie")
        && !name.starts_with("your")
        && !is_key_or_placeholder(text, at)
        && value_after_label(text, at).is_some()
}

/// The words the scheme of an `Authorization` value hides that ends at `end`: like those after a bare
/// `Bearer` ([`words_after_bearer`]), but a padded key or a placeholder is never a label.
fn words_after_scheme(text: &str, end: usize) -> Option<Vec<(usize, usize)>> {
    let first = text.len() - text[end..].trim_start_matches(' ').len();
    if first < text.len() && is_key_or_placeholder(text, first) {
        return Some(vec![word_range(text, first)]);
    }
    words_after_bearer(text, end)
}

/// The words a bare `Bearer` ending at `end` hides, as `(from, to)`, or `None` when it hides none
/// (nothing after it, or prose). Usually that is one word, the key. When it is a label
/// (`Bearer token: …`, `Bearer value = …`), the value behind it comes after it, and so on while that
/// is a label too: all but the last are labels. The same goes for a label after the scheme word of an
/// `Authorization` value ([`scheme_end`]). The live text asks this too.
pub(crate) fn words_after_bearer(text: &str, end: usize) -> Option<Vec<(usize, usize)>> {
    let first = end + text[end..].len() - text[end..].trim_start_matches(' ').len();
    let word = &text[first..];
    let word = &word[..word.find(char::is_whitespace).unwrap_or(word.len())];
    if first == end || word.is_empty() {
        return None;
    }
    if let Some(more) = prose_behind_key(text, first) {
        // the live text waits for the prose as well: cut off right behind it, it would read as a value
        return Some(vec![word_range(text, first), (more, more)]);
    }
    let words = words_from(text, first);
    (words.len() > 1 || !is_prose_after_bearer(word)).then_some(words)
}

/// The word at `first` and, while it is a label, the value behind it: all but the last are labels.
fn words_from(text: &str, first: usize) -> Vec<(usize, usize)> {
    let mut words = vec![word_range(text, first)];
    let mut at = first;
    while let Some(next) = value_after_label(text, at) {
        let (from, to) = words[words.len() - 1];
        // a cookie holds several `name=value; …` pairs, so its value goes on to the line end
        if label_name(&text[from..to]).to_ascii_lowercase().ends_with("cookie") {
            words.push((next, next + text[next..].find(['\n', '\r']).unwrap_or(text.len() - next)));
            break;
        }
        words.push(word_range(text, next));
        at = next;
    }
    // what is glued to the value goes with it, also in quotes: `token=…,sig="…"`, `"…",sig="…"`
    if words.len() > 1 {
        let last = words.len() - 1;
        let (from, to) = words[last];
        let quote = text[..from].chars().next_back().filter(|&q| (q == '"' || q == '\'') && text[to..].starts_with(q));
        if quote.is_none() {
            if text[..to].ends_with(['=', ':', '&']) && text[to..].starts_with(['"', '\'']) {
                words[last].1 = glued_end(text, to);
            }
        } else if let Some(more) = text[to + 1..].strip_prefix([',', ';', '&']) {
            let end = glued_end(text, to + 1);
            // another `Bearer` is looked at on its own
            let bearer = text[to + 1..end].to_ascii_lowercase().ends_with("bearer");
            if !bearer && more.starts_with(|c: char| c.is_ascii_alphanumeric() || c == '"' || c == '\'') {
                words.push((to + 1, end));
            }
        }
    }
    words
}

/// The value that starts at `at`: inside its quotes, otherwise up to whitespace or a quote.
fn word_range(text: &str, at: usize) -> (usize, usize) {
    match text[at..].chars().next() {
        Some(q @ ('"' | '\'')) => (at + 1, text[at + 1..].find(q).map_or(text.len(), |e| at + 1 + e)),
        _ if text[at..].starts_with("[redacted]") => (at, at),
        _ => {
            // what is glued to the value (`token=…&sig=…`) goes with it, a sentence's punctuation does not
            let word = &text[at..];
            let word = &word[..word.find(|c: char| c.is_whitespace() || "\"'".contains(c)).unwrap_or(word.len())];
            let end = at + word.trim_end_matches([',', ';', '&', ')', ']', '}']).len();
            (at, end.max(value_end(text, at)))
        }
    }
}

/// Where the text at `at` ends together with the quoted values glued to it by their names
/// (`token=…,sig="…"`): at whitespace outside those quotes, without a sentence's punctuation. A quote
/// that doesn't close on its line isn't one.
fn glued_end(text: &str, mut at: usize) -> usize {
    loop {
        let stop = at + text[at..].find(|c: char| c.is_whitespace() || "\"'".contains(c)).unwrap_or(text.len() - at);
        let quote = text[stop..].chars().next().filter(|c| !c.is_whitespace() && text[..stop].ends_with(['=', ':', '&']));
        let close = quote.and_then(|q| text[stop + 1..].find([q, '\n']).filter(|e| text[stop + 1 + e..].starts_with(q)));
        match close {
            Some(e) => at = stop + 1 + e + 1,
            None => return at + text[at..stop].trim_end_matches([',', ';', '&', ')', ']', '}', '`', '*']).len(),
        }
    }
}

/// Where the value starts when the word at `at` is a label: it ends in `:` or `=`, or one follows it
/// (`"token": …`, `value = …`). The value may be on a later line, in a code block or behind another
/// `Bearer`. Two `=` at the end of a word are the end of a key, not of a label.
fn value_after_label(text: &str, at: usize) -> Option<usize> {
    const CLOSERS: [char; 4] = ['"', '\'', '`', '*'];
    const PUNCTUATION: [char; 6] = [',', ';', '&', ')', ']', '}'];
    let rest = &text[at..];
    let end = match rest.chars().next()? {
        q @ ('"' | '\'') => rest[1..].find(q)? + 1,
        _ if rest.starts_with("[redacted]") => "[redacted]".len(),
        _ => value_end(rest, 0),
    };
    let word = rest[..end].trim_end_matches(CLOSERS);
    let after = &rest[end..];
    let value = if word.ends_with(':') || (word.ends_with('=') && !word.ends_with("==")) {
        let closed = after.trim_start_matches(CLOSERS);
        if closed.is_empty() || closed.starts_with(char::is_whitespace) {
            closed
        } else if after.starts_with(['"', '\'']) && !closed.starts_with([',', ';', '.', ')', ']', '}']) {
            // `token:"…"`: the quote opens the value
            after
        } else {
            return None;
        }
    } else {
        let sep = after.trim_start_matches(CLOSERS).trim_start_matches(' ');
        let value = sep.trim_start_matches([':', '=']);
        if value.len() == sep.len() {
            return None;
        }
        value.strip_prefix('>').unwrap_or(value)
    };
    const SCHEMES: [&str; 4] = ["bearer", "basic", "digest", "token"];
    let mut value = value.trim_start();
    loop {
        let word = &value[..value.find(char::is_whitespace).unwrap_or(value.len())];
        // the line that opens a code block, with its language
        let fence = word.starts_with("```") && value[word.len()..].trim_start_matches([' ', '\r']).starts_with('\n');
        let mark = fence || ["|", "-", "*", ">", "->", "=>"].contains(&word);
        let scheme = SCHEMES.iter().any(|s| word.eq_ignore_ascii_case(s));
        if !(mark || scheme) {
            // `Bearer"…"`: the value is glued to its scheme
            let glued = word.trim_start_matches(|c: char| c.is_ascii_alphabetic());
            let named = SCHEMES.iter().any(|s| word[..word.len() - glued.len()].eq_ignore_ascii_case(s));
            let behind = glued.trim_start_matches(PUNCTUATION).trim_start_matches(['"', '\'']);
            if named && !behind.is_empty() && !behind.starts_with(PUNCTUATION) && glued.len() > behind.len() {
                value = &value[word.len() - glued.len()..];
            }
            break;
        }
        let next = value[word.len()..].trim_start();
        // `token : …` is a label, not a scheme
        if scheme && next.starts_with([':', '=']) {
            break;
        }
        value = next;
    }
    value = value.trim_start_matches(PUNCTUATION);
    // the quotes of a value inside a JSON string
    if value.starts_with("\\\"") {
        value = &value[1..];
    }
    Some(text.len() - value.len())
}

/// Where a value that starts at `at` without a quote ends: at whitespace or punctuation.
fn value_end(text: &str, at: usize) -> usize {
    text[at..].find(|c: char| c.is_whitespace() || ",;&)]}\"'".contains(c)).map_or(text.len(), |e| at + e)
}

/// Where the value of `name` (lowercase) that starts at `at` ends: at its closing quote, for a cookie at
/// the line end, otherwise at [`value_end`]. An open quote goes on to the end of the text.
fn value_to(text: &str, name: &str, at: usize) -> usize {
    match text[at..].chars().next() {
        Some(q @ ('"' | '\'')) => text[at + 1..].find(q).map_or(text.len(), |e| at + 1 + e),
        _ if name.ends_with("cookie") => text[at..].find(['\n', '\r']).map_or(text.len(), |e| at + e),
        _ => value_end(text, at),
    }
}

/// Where the value starts that the `--flag` called `name` (lowercase), which ends at `end`, takes after a
/// space. `None` for any other name, `--no-…`, and when another option or nothing comes next.
fn flag_value_at(text: &str, name: &str, end: usize) -> Option<usize> {
    let value = text[end..].trim_start_matches(' ');
    let takes_one = name.starts_with("--") && !name.starts_with("--no-") && text[end..].starts_with(' ');
    (takes_one && !value.is_empty() && !value.starts_with(['-', '=', ':'])).then(|| text.len() - value.len())
}

/// What [`mask_credentials`] hides as well when the value at `at` that a `--flag` takes after a space is
/// itself a scheme word (`--token Bearer abc`) or a label with a key's name (`--token token: abc`). All
/// but the last are labels.
fn words_behind_flag_value(text: &str, at: usize) -> Vec<(usize, usize)> {
    let (from, to) = word_range(text, at);
    let word = &text[from..to];
    // also behind a bracket or a backtick
    if is_scheme(&word[word.trim_end_matches(|c: char| c.is_ascii_alphanumeric()).len()..]) {
        // another option may follow a scheme word that is the value itself
        let option = text[to..].trim_start_matches(' ').starts_with("--");
        return words_after_bearer(text, to).filter(|_| !option).unwrap_or_default();
    }
    if is_credential_key(&label_name(word).to_ascii_lowercase()) {
        return words_from(text, at).split_off(1);
    }
    Vec::new()
}

fn is_scheme(word: &str) -> bool {
    ["bearer", "basic", "digest"].iter().any(|s| word.eq_ignore_ascii_case(s))
}

/// Where the text ends that [`mask_credentials`] hides behind the `--flag` in `text[start..end]` and a
/// space, or `None` when it hides none. The live text asks this, and waits until all of it is there.
pub(crate) fn flag_value_end(text: &str, start: usize, end: usize) -> Option<usize> {
    let name = text[start..end].to_ascii_lowercase();
    let mut at = flag_value_at(text, &name, end).filter(|_| is_credential_key(&name))?;
    if let Some(end) = scheme_end(text, at).filter(|_| name.ends_with("authorization")) {
        // the value is behind the scheme word; another word there may be the value itself
        if !is_scheme(&text[at..end]) {
            return None;
        }
        at = text.len() - text[end..].trim_start_matches(' ').len();
    }
    Some(words_behind_flag_value(text, at).last().map_or(0, |w| w.1).max(value_to(text, &name, at)))
}

/// Where the value ends of the name ending in `cookie` at `end`, or `None` when no `:` or `=` follows it.
/// The live text asks this, and waits until all of it is there.
pub(crate) fn cookie_value_end(text: &str, end: usize) -> Option<usize> {
    let rest = &text[end..];
    let rest = rest.strip_prefix(['"', '\'']).unwrap_or(rest).trim_start_matches(' ');
    let value = rest.strip_prefix([':', '='])?.trim_start_matches(' ');
    Some(value_to(text, "cookie", text.len() - value.len()))
}

/// Whether the word at `at`, right after an `Authorization` scheme, is a key or stands in for one, so it
/// is no label although a `:` or `=` ends it: a key padded with one `=` (`dXNlcjpwYXNzMQ=`, also behind
/// an account's name, `reports:dXNl…`), or a placeholder before a sentence's colon (`<token>`, `$TOKEN`,
/// or `[redacted]` when the text is cleaned a second time).
/// After a bare `Bearer` that is not enough ([`prose_behind_key`]).
fn is_key_or_placeholder(text: &str, at: usize) -> bool {
    let value = text[at..].trim_start_matches(['"', '\'', '`', '*']);
    if value.starts_with(['<', '$']) || value.starts_with("[redacted]") {
        return true;
    }
    let word = &value[..value_end(value, 0)];
    let word = word.trim_end_matches(['`', '*']);
    let word = &word[word.rfind(':').map_or(0, |c| c + 1)..];
    let Some(name) = word.strip_suffix('=') else {
        return false;
    };
    // base64 comes in groups of four; an all lowercase word or a listed key name is a label
    word.len() >= 12
        && word.len() % 4 == 0
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || b"+/-_".contains(&b))
        && name.bytes().any(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
        && !is_credential_key(&name.to_ascii_lowercase())
}

/// When the word at `at`, right after a bare `Bearer`, is a key or a placeholder and a sentence goes on
/// behind it, it is no label: where the second word of that sentence starts. Without an `Authorization`
/// in front the word may be a label after all, so what follows has to be prose
/// ([`is_prose_after_bearer`]) with another word behind it on its line. Anything else is hidden like the
/// value of a label.
fn prose_behind_key(text: &str, at: usize) -> Option<usize> {
    let (from, to) = word_range(text, at);
    // glued to a label (`$TOKEN:cookie: …`) it is read as that label
    if !is_key_or_placeholder(text, at) || label_name(&text[from..to]).contains([':', '=']) {
        return None;
    }
    let word = &text[value_after_label(text, at)?..];
    let (word, more) = word.split_at(word.find(char::is_whitespace)?);
    let more = more.trim_start_matches(' ');
    // `value : …` is a label itself, and a word alone on its line may be the value
    let goes_on = more.starts_with(char::is_alphanumeric);
    (goes_on && !word.is_empty() && is_prose_after_bearer(word)).then(|| text.len() - more.len())
}

/// A label's name without what is written around it: `"token":` is `token`.
fn label_name(label: &str) -> &str {
    label.trim_matches(['"', '\'', '`', '*', ':', '='])
}

/// Whether a label after a bare `Bearer` is one of the key names as listed (`token:`, `"api_key"`).
/// Only those stay readable: in `Bearer tulip7: no access` the word before the colon is the key.
fn is_listed_label(label: &str) -> bool {
    let name = label_name(label);
    name.is_empty() || CREDENTIAL_KEYS.iter().chain(&SHORT_CREDENTIAL_KEYS).any(|k| name.eq_ignore_ascii_case(k))
}

/// Masks the password in URL userinfo, keeping the user and host:
/// `postgres://bob:hunter2@db/x` → `postgres://bob:[redacted]@db/x`.
fn mask_url_passwords(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(p) = rest.find("://") {
        let after = &rest[p + 3..];
        out.push_str(&rest[..p + 3]);
        let len = after
            .find(|c: char| c.is_whitespace() || "/?#\"'<>`".contains(c))
            .unwrap_or(after.len());
        let authority = &after[..len];
        // the last `@` ends the userinfo, so a password with a raw `@` is still hidden whole
        if let Some(at) = authority.rfind('@') {
            if let Some(colon) = authority[..at].find(':').filter(|&c| at > c + 1) {
                out.push_str(&authority[..=colon]);
                out.push_str("[redacted]");
                out.push_str(&authority[at..]);
                rest = &after[len..];
                continue;
            }
        }
        rest = after;
    }
    out.push_str(rest);
    out
}

/// Masks free-text credentials, keeping the key: `password=hunter2`, `db_pwd: hunter2`,
/// `"api_key":"…"`, `--password hunter2`, `Authorization: Bearer …` and a bare `Bearer …` become
/// `password=[redacted]`, `Bearer [redacted]` and so on, a `Cookie:`/`Set-Cookie:` value is
/// hidden to the end of the line, a Slack token (`xoxb-…`) or AWS access key ID (`AKIA…`) is
/// hidden whole, and a password in a
/// URL becomes `postgres://bob:[redacted]@db`. A label after a bare `Bearer` hides the value behind it
/// (`Bearer token: [redacted]`), whatever it is called, and so does one after an `Authorization:` scheme.
/// Right after `Authorization:` only a label with a key's name does, and so does one after a `--flag`.
/// Only a key followed by `=` or `:` (or a `--flag`
/// followed by a value) counts, so prose like "the password field is empty" is left alone.
/// Where a backtick is open on the line, a value ends at the closing one: `` `token=[redacted]` ``.
/// With nothing before the closing one it is hidden as well, because `scrub_text`, which runs next
/// for stored text, skips a value that starts with a backtick.
pub fn mask_credentials(text: &str) -> String {
    let text = &mask_url_passwords(text);
    let is_name = |b: u8| b.is_ascii_alphanumeric() || b == b'_' || b == b'-';
    let skip_spaces = |mut j: usize| {
        while j < text.len() && text.as_bytes()[j] == b' ' {
            j += 1;
        }
        j
    };
    let bytes = text.as_bytes();
    // what is hidden, as `(from, to)`
    let mut hidden: Vec<(usize, usize)> = Vec::new();
    // whether the backtick at `at` starts the value of a secret label (`api key: `, `token => `):
    // `scrub_text` hides up to the closing one, which then has to stay where it was
    let starts_value = |at: usize| {
        let before = text[..at].trim_end_matches([' ', '\t', '=', '>', ':', '"', '\'']);
        let name = &before[before.bytes().rposition(|b| !is_name(b)).map_or(0, |i| i + 1)..];
        let name = name.to_ascii_lowercase();
        text[before.len()..at].contains([':', '=']) && ["pass", "pwd", "secret", "token", "key"].iter().any(|w| name.contains(w))
    };
    // the backtick open on the line at `counted`, as the masked text will read, and whether a value
    // ends at the closing one
    let open_at = |open: Option<bool>, from: usize, to: usize| {
        (from..to).fold(open, |open, i| match bytes[i] {
            b'`' if open.is_some() => None,
            b'`' => Some(!starts_value(i)),
            b'\n' => None,
            _ => open,
        })
    };
    // a value without quotes, up to the closing backtick when one is open, and the text glued to
    // that backtick, hidden on its own
    let split = |open: Option<bool>, from: usize, end: usize| {
        let Some(e) = text[from..end].find('`').filter(|&e| open == Some(true) && e > 0) else {
            return [(from, end), (from, from)];
        };
        let after = from + e + 1;
        let plain = text[after..end].chars().all(|c| "`.:!?*".contains(c));
        let glued = !plain && !text[after..].starts_with("[redacted]");
        [(from, from + e), (after, if glued { end } else { after })]
    };
    let mut open = None;
    let mut counted = 0;
    // where the last value behind a label after `Bearer` starts
    let mut labelled = 0;
    // the same for a label right after `Authorization:`. Counted on its own, so a `Bearer` behind that
    // label is still read by its own rule: this can only hide more
    let mut keyed = 0;
    let mut i = 0;
    while i < bytes.len() {
        if !is_name(bytes[i]) || (i > 0 && is_name(bytes[i - 1])) {
            i += 1;
            continue;
        }
        let start = i;
        while i < bytes.len() && is_name(bytes[i]) {
            i += 1;
        }
        let name = text[start..i].to_ascii_lowercase();
        if SLACK_TOKEN_PREFIXES
            .iter()
            .any(|p| name.len() > p.len() && name.starts_with(p))
            || is_aws_access_key_id(&text[start..i])
        {
            hidden.push((start, i));
            continue;
        }
        let mut j;
        // where the scheme word before `j` ends: a bare `Bearer`, or the one after `Authorization:`
        let mut scheme = None;
        // whether it is the value a `--flag` takes after a space
        let mut flag = false;
        if name == "bearer" {
            j = skip_spaces(i);
            scheme = (j > i).then_some(i);
        } else {
            if !is_credential_key(&name) {
                continue;
            }
            // name, an optional closing quote, then `=` or `:`; or `--flag value`
            j = i;
            if j < bytes.len() && (bytes[j] == b'"' || bytes[j] == b'\'') {
                j += 1;
            }
            let after_name = j;
            j = skip_spaces(j);
            if j < bytes.len() && (bytes[j] == b'=' || bytes[j] == b':') {
                j = skip_spaces(j + 1);
            } else {
                if after_name != i || flag_value_at(text, &name, i).is_none() {
                    continue;
                }
                flag = true;
            }
            // `Authorization: Bearer abc` keeps its scheme and hides the credential after it
            if name.ends_with("authorization") {
                scheme = scheme_end(text, j);
                if let Some(end) = scheme {
                    j = skip_spaces(end);
                } else if ["bearer", "basic", "digest"].iter().any(|s| text[j..].trim_end_matches(' ').eq_ignore_ascii_case(s)) {
                    // a scheme name with no credential after it
                    continue;
                }
            }
        }
        // `Bearer token: …`: the label's name stays readable
        let mut listed = false;
        let label = match scheme {
            Some(_) => {
                let alone = if name == "bearer" { prose_behind_key(text, j).is_some() } else { is_key_or_placeholder(text, j) };
                !alone && value_after_label(text, j).is_some()
            }
            // with nothing behind it the word may be the key itself
            None => {
                name.ends_with("authorization")
                    && is_key_name_label(text, j)
                    && value_after_label(text, j).is_some_and(|value| value < bytes.len())
            }
        };
        if label {
            // the values behind a label, unless an earlier scheme word led to them already
            let led = if scheme.is_some() { &mut labelled } else { &mut keyed };
            if start >= *led {
                let words = words_from(text, j);
                let (mut ticks, mut at) = (open, counted);
                for (n, &(from, to)) in words.iter().enumerate().skip(1) {
                    ticks = open_at(ticks, at, from);
                    at = from;
                    let whole = text[from..to].contains(char::is_whitespace) || text[..from].ends_with(['"', '\'']);
                    if n + 1 == words.len() || !is_listed_label(&text[from..to]) {
                        // a quoted value or a whole line is hidden in one piece
                        hidden.extend(if whole { [(from, to), (to, to)] } else { split(ticks, from, to) });
                    }
                    *led = if whole { to } else { from };
                }
            }
            let (from, to) = word_range(text, j);
            // in one piece with what may be a key (`…&authorization=token: …`) the name is hidden as well
            let glued = scheme.is_none()
                && text[..j].ends_with([':', '='])
                && (name.contains(|c: char| c.is_ascii_digit())
                    || text[..start].ends_with(|c: char| c.is_ascii_alphanumeric() || ".:=&/+;,".contains(c)));
            listed = !glued && is_listed_label(&text[from..to]);
        }
        if name == "bearer" {
            // a bare `Bearer <token>`, unless the word after it is prose
            let word = &text[j..];
            let word = &word[..word.find(char::is_whitespace).unwrap_or(word.len())];
            if j == i || is_prose_after_bearer(word) {
                continue;
            }
        }
        open = open_at(open, counted, j);
        counted = j;
        // a quoted value up to its closing quote, otherwise up to whitespace or punctuation
        let value = match bytes.get(j) {
            Some(&q) if q == b'"' || q == b'\'' => {
                let end = value_to(text, &name, j);
                [(j + 1, end), (end, end)]
            }
            // a cookie header holds several `name=value; …` pairs, so it is hidden to the line end
            _ if name.ends_with("cookie") => {
                let end = value_to(text, &name, j);
                [(j, text[j..end].trim_end().len() + j), (end, end)]
            }
            // already masked (text that went through here once): leave it, or the `]` would be
            // left behind as `[redacted]]`
            _ if text[j..].starts_with("[redacted]") => {
                i = j;
                [(j, j); 2]
            }
            _ => split(open, j, value_to(text, &name, j)),
        };
        for (n, (from, to)) in value.into_iter().enumerate() {
            if to > from {
                open = open_at(open, counted, from);
                counted = to;
                if n > 0 || !listed {
                    hidden.push((from, to));
                }
                i = to;
            }
        }
        if flag {
            let (mut ticks, mut at) = (open, counted);
            let words = words_behind_flag_value(text, j);
            for (n, &(from, to)) in words.iter().enumerate() {
                ticks = open_at(ticks, at, from);
                at = from;
                if n + 1 < words.len() && is_listed_label(&text[from..to]) {
                    continue;
                }
                let whole = text[from..to].contains(char::is_whitespace) || text[..from].ends_with(['"', '\'']);
                hidden.extend(if whole { [(from, to), (to, to)] } else { split(ticks, from, to) });
            }
        }
    }
    // a value behind a label can hold one that is hidden by itself: both are hidden as one
    hidden.sort_unstable();
    let mut out = String::with_capacity(text.len());
    let mut copied = 0;
    for (from, to) in hidden.into_iter().filter(|(from, to)| to > from) {
        if from > copied || out.is_empty() {
            out.push_str(&text[copied..from]);
            out.push_str("[redacted]");
        }
        copied = copied.max(to);
    }
    out.push_str(&text[copied..]);
    out
}

/// Shortens provider error text for a chat notice: one line, at most `max` chars, with anything
/// that looks like a key or token masked.
pub fn redact_detail(text: &str, max: usize) -> String {
    let line = text
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or_default();
    // `Bearer…` with something glued to it is hidden whole, also when its start is hidden already
    let bearer_glued = line.split(' ').any(|w| w.starts_with("Bearer") && w.len() > 8);
    let line = mask_credentials(line);
    let masked: Vec<String> = line
        .split(' ')
        .map(|w| {
            let looks_secret = w.len() >= 20
                && w.chars()
                    .all(|c| c.is_ascii_alphanumeric() || "-_.=/+".contains(c))
                && w.chars().any(|c| c.is_ascii_digit())
                && !w.starts_with("http");
            let prefixed = ["sk-", "xai-", "sess-", "Bearer"]
                .iter()
                .any(|p| w.starts_with(p))
                && w.len() > 8;
            let glued = bearer_glued && w.strip_prefix("[redacted]").is_some_and(|rest| rest.contains(char::is_alphanumeric));
            if looks_secret || prefixed || glued {
                "[redacted]".to_string()
            } else {
                w.to_string()
            }
        })
        .collect();
    let joined = masked.join(" ");
    if joined.chars().count() > max {
        let cut: String = joined.chars().take(max).collect();
        format!("{cut}…")
    } else {
        joined
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn now() -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 10, 16, 12, 0, 0).unwrap()
    }

    #[test]
    fn quota_messages_from_each_cli() {
        for text in [
            "Claude AI usage limit reached|1792162800",
            "You've hit your limit · resets 5pm",
            "You've hit your usage limit. Upgrade to Pro or try again in 3 hours 20 minutes.",
            "Error: insufficient_quota: You exceeded your current quota",
            "Your credit balance is too low to access the Anthropic API",
            "usage_limit_exceeded",
        ] {
            let (class, at) = classify(None, text, now()).unwrap();
            assert_eq!(class, FailClass::Quota, "{text}");
            assert!(at.unwrap() > now(), "{text}");
        }
        assert_eq!(classify(Some(402), "", now()).unwrap().0, FailClass::Quota);
    }

    #[test]
    fn session_and_weekly_limit_lines_are_quota() {
        for text in [
            "You've hit your session limit · resets 3am (Europe/Berlin)",
            "You've hit your weekly limit · resets Mon 3am (Europe/Berlin)",
            "Session limit reached",
            "You've hit your Opus limit",
        ] {
            let (class, at) = classify(None, text, now()).unwrap();
            assert_eq!(class, FailClass::Quota, "{text}");
            assert!(at.unwrap() > now(), "{text}");
            assert!(is_limit_line(text), "{text}");
        }
    }

    /// limit-5-hour-wording: Claude Code's "You've hit your 5-hour limit · resets 9pm (UTC)" (Oleks's
    /// kwant, Dec 16 18:56, and 16 times since Nov 3) was saved as the bot's reply because no fixed
    /// phrase matched it. Any "hit your <window> limit" is a quota refusal with its reset time.
    #[test]
    fn any_hit_your_window_limit_line_is_quota() {
        let five_hour = "You've hit your 5-hour limit · resets 9pm (UTC)";
        let (class, at) = classify(None, five_hour, now()).unwrap();
        assert_eq!(class, FailClass::Quota);
        assert_eq!(at.unwrap(), Utc.with_ymd_and_hms(2026, 10, 16, 21, 0, 0).unwrap(), "the next 21:00 UTC");
        assert!(is_limit_line(five_hour));
        assert!(is_limit_line(&format!("  {five_hour}\n")));

        let sonnet = "You've hit your Sonnet limit · resets Mon 3am (UTC)";
        let (class, at) = classify(None, sonnet, now()).unwrap();
        assert_eq!(class, FailClass::Quota);
        assert_eq!(at.unwrap(), Utc.with_ymd_and_hms(2026, 10, 19, 3, 0, 0).unwrap());
        assert!(is_limit_line(sonnet));
        for text in [
            "You've hit your Opus 4.5 limit · resets 3am (Europe/Berlin)",
            "You've hit your daily usage limit",
            "You've hit your 5-hour limit",
            "you have hit your weekly_opus limit. resets in 45m",
        ] {
            assert_eq!(classify(None, text, now()).unwrap().0, FailClass::Quota, "{text}");
            assert!(is_limit_line(text), "{text}");
        }
    }

    #[test]
    fn prose_about_a_5_hour_limit_is_no_limit_line() {
        // A real answer that mentions the window is never mistaken for the limit line
        let long = "I checked the plans. Claude Pro has a 5-hour limit that resets on a rolling window, \
            and Max raises it. Here is the comparison you asked for, with prices per seat and the \
            weekly caps for each plan, plus what happens when a team hits the limit mid-task. "
            .repeat(2);
        assert!(!is_limit_line(&long));
        assert!(!is_limit_line("We stay well under the 5-hour limit."));
        assert!(!is_limit_line("Done: you've hit your target. No limit was changed."));
        assert!(!hit_your_limit("i hit your endpoint 30 times, no limit was applied"));
        assert!(!hit_your_limit("hit your head on the low ceiling and the speed limit"));
        // QA F1: short real answers that say "hit your <x> limit" stay answers
        for text in [
            "You've hit your word limit for chapter 3, so I trimmed the last scene.",
            "You've hit your character limit: the KDP title field allows 200.",
            "X says you've hit your daily post limit, so the thread goes out tomorrow.",
            "You've hit your GitHub API limit; the release check will run again in an hour.",
            "You've hit your storage limit on the droplet (97% used).",
            "Heads up: you hit your KDP upload limit today.",
            "You've hit your budget limit for this campaign.",
            "You hit your unlimited plan's fair-use cap.",
        ] {
            assert!(!is_limit_line(text), "{text}");
        }
        assert!(!is_limit_line(""));
    }

    /// limit-other-wordings: Claude Code 2.1.296's other usage refusals (its `KTr`/`Wvo` openers),
    /// each a quota refusal and a limit line, never the bot's reply (Rigel, #2312 QA follow-up).
    #[test]
    fn other_cli_limit_wordings_are_quota_and_limit_lines() {
        for text in [
            // The seven Rigel found at bad4f13eb
            "You've reached your Fable limit.",
            "You've hit your channel's monthly spend limit.",
            "You've hit your team's shared budget. /model to switch models.",
            "You're out of usage credits\u{2026}",
            "You're out of extra usage\u{2026}",
            "Your org is out of usage · add funds to continue",
            "Fable 5 requires usage credits.",
            // The rest of the CLI's own list, as it prints them
            "You're out of usage credits. Switch to another model",
            "You're out of extra usage · resets 9pm (UTC)",
            "Your org is out of usage · contact your admin",
            "Your seat type doesn't include usage credits",
            "Your seat type doesn't include extra usage",
            "Your usage allocation has been disabled by your admin",
            "Your group's usage limit is set to $0",
            "Opus 4.5 requires usage credits. Switch models to continue.",
            "Sonnet requires usage credits.",
            // Curly apostrophes, "you have", and a reset time after a possessive window
            "You\u{2019}ve reached your Fable limit.",
            "You\u{2019}re out of usage credits",
            "You have reached your weekly limit · resets Mon 3am (UTC)",
            "You've hit your org's monthly usage limit · resets Nov 1",
            "  You've hit your channel's monthly spend limit · /usage-credits to raise it.\n",
        ] {
            let (class, at) = classify(None, text, now()).unwrap_or_else(|| panic!("not classified: {text}"));
            assert_eq!(class, FailClass::Quota, "{text}");
            assert!(at.unwrap() > now(), "{text}");
            assert!(is_limit_line(text), "not a limit line: {text}");
            assert!(has_cli_limit_line(&text.to_lowercase()), "{text}");
        }
        // Among other lines of error text, as stderr carries it
        let stderr = "Error: request failed\nYou're out of extra usage · resets 9pm (UTC)\n";
        assert_eq!(classify(None, stderr, now()).unwrap().0, FailClass::Quota);
        let (_, at) = classify(None, "You're out of extra usage · resets 9pm (UTC)", now()).unwrap();
        assert_eq!(at.unwrap(), Utc.with_ymd_and_hms(2026, 10, 16, 21, 0, 0).unwrap());
    }

    /// limit-other-wordings: the openers and the possessive window don't swallow real answers.
    /// Rigel's eight prose lines (limit-5-hour-wording/qa-probe, QA F1) and answers that start the
    /// same way as the new openers stay ordinary replies.
    #[test]
    fn answers_that_open_like_a_limit_line_stay_answers() {
        for text in [
            // QA F1 corpus
            "You've hit your word limit for chapter 3, so I trimmed the last scene.",
            "You've hit your character limit: the KDP title field allows 200.",
            "X says you've hit your daily post limit, so the thread goes out tomorrow.",
            "You've hit your GitHub API limit; the release check will run again in an hour.",
            "You've hit your storage limit on the droplet (97% used).",
            "Heads up: you hit your KDP upload limit today.",
            "You've hit your budget limit for this campaign.",
            "You hit your unlimited plan's fair-use cap.",
            // The new openers and the possessive window, carried on as a sentence
            "You've reached your daily goal, nice work.",
            "You've reached your word limit for the blurb, so I cut two lines.",
            "You've hit your client's word limit, so I trimmed the intro.",
            "You've hit your team's shared budget for ads this month, so I paused the campaign.",
            "You're out of usage credits, so I paused the run until you top up.",
            "Your org is out of usage credits on OpenAI; Anthropic still works.",
            "Opus 4.5 requires usage credits on your plan, so I used Sonnet.",
            "Fable 5 requires usage credits for long runs; here is the cost table.",
            "Your seat type decides the price.",
            // QA N2: a sentence that only ends in the model rule
            "Sonnet is cheaper: Fable 5 requires usage credits.",
            "Opus 4.5, for now, requires usage credits.",
            "Sonnet is fine; Fable 5 requires usage credits.",
            // Apostrophes are allowed only as one possessive first word of the window
            "You've hit your client's editor's word limit.",
            "You've hit your don't-care limit.",
            // Never bare "limit", "budget" or "credits"
            "You've hit your budget.",
            "Out of credits for this week, see you Monday.",
        ] {
            assert!(!is_limit_line(text), "limit line: {text}");
            assert!(!has_cli_limit_line(&text.to_lowercase()), "{text}");
        }
        // Rate limits stay rate limits with a possessive window too
        assert!(!is_limit_line("You've hit your org's rate limit. Please slow down."));
        assert_eq!(
            classify(None, "You've hit your org's rate limit. Please slow down.", now()).unwrap().0,
            FailClass::Transient
        );
    }

    #[test]
    fn hit_your_rate_limit_stays_rate_limited() {
        for (status, text) in [
            (None, "You've hit your rate limit. Please slow down."),
            (None, "Too many requests: you hit your rate limit"),
            (Some(429), "You've hit your rate-limit"),
            (None, "You've hit your rate_limit"),
            (None, "You've hit your api-rate limit"),
            (Some(429), "rate_limit_error: Number of requests has exceeded your rate limit"),
        ] {
            let (class, at) = classify(status, text, now()).unwrap();
            assert_eq!(class, FailClass::Transient, "{text}");
            assert!(at.is_none(), "{text}");
            assert!(!hit_your_limit(&text.to_lowercase()), "{text}");
        }
        assert!(!is_limit_line("You've hit your rate limit. Please slow down."));
        assert!(!is_limit_line("You've hit your api-rate limit · try again shortly"));
        // With no status the hyphen form is no provider failure at all (never Quota)
        assert!(classify(None, "You've hit your rate-limit", now()).is_none());
        // A word that only contains "rate" is still a window
        assert!(hit_your_limit("you've hit your moderate-use limit"));
    }

    /// What Claude Code 2.1.358 says when it is asked too often for a moment, measured against a
    /// stand-in API: with the API's message, and with none. Then its line about the usage page.
    const SHORT_LIMITS: [&str; 3] = [
        "API Error: Server is temporarily limiting requests (not your usage limit) · This request would exceed your rate limit.",
        "API Error: Server is temporarily limiting requests (not your usage limit) · status code (no body)",
        "Claude is temporarily limiting requests to the usage page (not your usage limit). Try again in a moment.",
    ];

    #[test]
    fn a_short_rate_limit_is_no_failover() {
        for text in SHORT_LIMITS {
            for status in [None, Some(429)] {
                assert_eq!(classify(status, text, now()), Some((FailClass::Transient, None)), "{status:?} {text}");
            }
        }
    }

    #[test]
    fn a_short_rate_limit_is_no_limit_line() {
        for text in SHORT_LIMITS {
            assert!(!is_limit_line(text), "{text}");
        }
        assert!(!is_limit_line("That was a short rate limit, not your usage limit."));
    }

    /// Guard: a real limit in the same text still counts, with its own reset time.
    #[test]
    fn a_usage_limit_next_to_a_short_rate_limit_still_counts() {
        for limit in ["You've hit your 5-hour limit · resets 9pm (UTC)", "Claude AI usage limit reached|1792184400"] {
            let reset = Utc.with_ymd_and_hms(2026, 10, 16, 21, 0, 0).unwrap();
            for text in [format!("{}\n{limit}", SHORT_LIMITS[0]), format!("{limit}\n{}", SHORT_LIMITS[0])] {
                assert_eq!(classify(None, &text, now()), Some((FailClass::Quota, Some(reset))), "{text}");
            }
        }
        assert!(is_limit_line("Usage limit reached (not your usage limit for Opus) · resets 9pm (UTC)"));
    }

    #[test]
    fn clock_resets_use_the_named_zone() {
        // 12:00 UTC on 16 Oct is 14:00 in Berlin (CEST), so 3am there is 01:00 UTC the next day.
        let (_, at) = classify(None, "You've hit your session limit · resets 3am (Europe/Berlin)", now()).unwrap();
        assert_eq!(at.unwrap(), Utc.with_ymd_and_hms(2026, 10, 17, 1, 0, 0).unwrap());
        // No zone: the server's own (UTC here), and a time still ahead today stays today.
        let at = clock_reset("You've hit your limit · resets 5pm", now(), "UTC");
        assert_eq!(at.unwrap(), Utc.with_ymd_and_hms(2026, 10, 16, 17, 0, 0).unwrap());
        let at = clock_reset("You've hit your limit · resets 5pm", now(), "Europe/Berlin");
        assert_eq!(at.unwrap(), Utc.with_ymd_and_hms(2026, 10, 16, 15, 0, 0).unwrap());
        let (_, at) = classify(None, "limit reached · resets Oct 20, 9am (UTC)", now()).unwrap();
        assert_eq!(at.unwrap(), Utc.with_ymd_and_hms(2026, 10, 20, 9, 0, 0).unwrap());
        // Further than 7 days out is not believed
        let (_, at) = classify(None, "limit reached · resets Nov 4, 9am (UTC)", now()).unwrap();
        assert_eq!(at.unwrap(), now() + Duration::minutes(DEFAULT_QUOTA_COOLDOWN_MINS));
        // A time already past today rolls to tomorrow.
        let (_, at) = classify(None, "You've hit your limit · resets 9am (UTC)", now()).unwrap();
        assert_eq!(at.unwrap(), Utc.with_ymd_and_hms(2026, 10, 17, 9, 0, 0).unwrap());
        let (_, at) = classify(None, "limit reached, resets 3:30pm (America/New_York)", now()).unwrap();
        assert_eq!(at.unwrap(), Utc.with_ymd_and_hms(2026, 10, 16, 19, 30, 0).unwrap());
        // A named weekday: Monday 19 Oct.
        let (_, at) = classify(None, "You've hit your weekly limit · resets Mon 3am (UTC)", now()).unwrap();
        assert_eq!(at.unwrap(), Utc.with_ymd_and_hms(2026, 10, 19, 3, 0, 0).unwrap());
        // An unknown zone or a time that doesn't parse falls back to the default cooldown.
        let (_, at) = classify(None, "hit your session limit · resets 3am (Mars/Base)", now()).unwrap();
        assert_eq!(at.unwrap(), now() + Duration::minutes(DEFAULT_QUOTA_COOLDOWN_MINS));
        let (_, at) = classify(None, "hit your session limit · resets soon", now()).unwrap();
        assert_eq!(at.unwrap(), now() + Duration::minutes(DEFAULT_QUOTA_COOLDOWN_MINS));
    }

    #[test]
    fn only_a_bare_limit_message_is_a_limit_line() {
        assert!(is_limit_line("  You've hit your session limit · resets 3am (Europe/Berlin)\n"));
        assert!(!is_limit_line("Here is the summary of the weekly limit work."
            .repeat(10).as_str()));
        assert!(!is_limit_line("Done. The quota table now has an index."));
        assert!(!is_limit_line(""));
        assert!(!is_limit_line("I fixed it.\n\nNote: the session limit message no longer shows.\n\nAlso more text."));
    }

    #[test]
    fn quota_reset_times() {
        let (_, at) = classify(None, "Claude AI usage limit reached|1792162800", now()).unwrap();
        assert_eq!(at.unwrap().timestamp(), 1792162800);
        let (_, at) =
            classify(None, "usage limit. try again in 3 hours 20 minutes", now()).unwrap();
        assert_eq!(at.unwrap(), now() + Duration::minutes(200));
        let (_, at) = classify(None, "usage limit; try again in 2h15m.", now()).unwrap();
        assert_eq!(at.unwrap(), now() + Duration::minutes(135));
        let (_, at) = classify(
            None,
            "quota exceeded, try again in 1 day and 2 hours",
            now(),
        )
        .unwrap();
        assert_eq!(at.unwrap(), now() + Duration::hours(26));
        // No time, a past time, or one absurdly far out: the default cooldown
        let default = now() + Duration::minutes(DEFAULT_QUOTA_COOLDOWN_MINS);
        assert_eq!(
            classify(None, "usage limit reached", now())
                .unwrap()
                .1
                .unwrap(),
            default
        );
        assert_eq!(
            classify(None, "usage limit reached|1000", now())
                .unwrap()
                .1
                .unwrap(),
            default
        );
        assert_eq!(
            classify(None, "usage limit, try again in 90 days", now())
                .unwrap()
                .1
                .unwrap(),
            default
        );
    }

    /// What Claude Code 2.1.358 answers once a sign-in's own time is up, whole.
    const CLAUDE_LOGIN_TIME_LIMIT: &str = "Failed to authenticate: this login reached its time limit and cannot be renewed. Run `claude auth login` to sign in again, or use `claude setup-token` and set CLAUDE_CODE_OAUTH_TOKEN for unattended jobs";

    /// expired-sign-in-says-so: a tool's own failed login isn't the account's.
    #[test]
    fn a_tools_failed_login_is_not_a_lost_sign_in() {
        for text in [
            "Failed to authenticate with the mail server",
            "MCP server \"calendar\": failed to authenticate, check its settings",
            "The job reached its time limit and cannot be renewed",
        ] {
            assert_eq!(classify(None, text, now()).map(|c| c.0), None, "{text}");
        }
    }

    #[test]
    fn auth_messages_from_each_cli() {
        for text in [
            "Not logged in · Please run /login",
            "Not signed in. Run `grok login`.",
            "unexpected status 401 Unauthorized: Missing bearer or basic authentication in header",
            "invalid x-api-key",
            "{\"type\":\"error\",\"error\":{\"type\":\"authentication_error\"}}",
            "OAuth token has expired",
            CLAUDE_LOGIN_TIME_LIMIT,
        ] {
            assert_eq!(
                classify(None, text, now()).unwrap().0,
                FailClass::Auth,
                "{text}"
            );
        }
        assert_eq!(classify(Some(401), "", now()).unwrap().0, FailClass::Auth);
        assert_eq!(classify(Some(403), "", now()).unwrap().0, FailClass::Auth);
    }

    #[test]
    fn transient_is_not_failover() {
        for (status, text) in [
            (Some(529), "Overloaded"),
            (
                Some(429),
                "rate_limit_error: Number of requests has exceeded your rate limit",
            ),
            (Some(500), ""),
            (None, "request timed out"),
        ] {
            let (class, at) = classify(status, text, now()).unwrap();
            assert_eq!(class, FailClass::Transient, "{text}");
            assert!(!class.fails_over());
            assert!(at.is_none());
        }
    }

    #[test]
    fn quota_wins_over_auth_and_transient() {
        // A 429 that is about quota, not request rate
        assert_eq!(
            classify(Some(429), "insufficient_quota", now()).unwrap().0,
            FailClass::Quota
        );
    }

    #[test]
    fn ordinary_errors_are_not_classified() {
        assert!(classify(None, "error: file not found: foo.rs", now()).is_none());
        assert!(classify(None, "", now()).is_none());
        assert!(classify(
            Some(400),
            "invalid_request_error: messages: field required",
            now()
        )
        .is_none());
    }

    #[test]
    fn redaction_masks_keys_and_shortens() {
        let text = "invalid x-api-key sk-ant-api03-abcdefghijklmnopqrstuvwxyz0123456789 for org\nsecond line";
        let out = redact_detail(text, 200);
        assert!(!out.contains("abcdefghij"), "{out}");
        assert!(!out.contains("second line"));
        assert!(out.contains("[redacted]"));
        assert_eq!(redact_detail(&"x".repeat(300), 10).chars().count(), 11);
    }

    #[test]
    fn free_text_credentials_keep_the_key_and_lose_the_value() {
        for (text, want) in [
            ("login failed password=hunter2 for bob", "login failed password=[redacted] for bob"),
            ("password: hunter2", "password: [redacted]"),
            ("PASSWORD=Hunter2", "PASSWORD=[redacted]"),
            ("MYSQL_PWD=hunter2", "MYSQL_PWD=[redacted]"),
            ("passwd=hunter2&user=bob", "passwd=[redacted]&user=bob"),
            ("secret=s3cr3t", "secret=[redacted]"),
            ("client_secret: abc", "client_secret: [redacted]"),
            ("token=abc.def, then", "token=[redacted], then"),
            ("api_key=abc123", "api_key=[redacted]"),
            ("X-Api-Key: abc123", "X-Api-Key: [redacted]"),
            (
                r#"{"user":"bob","password":"hunter 2","api_key": "abc"}"#,
                r#"{"user":"bob","password":"[redacted]","api_key": "[redacted]"}"#,
            ),
            ("password='hunter2'", "password='[redacted]'"),
        ] {
            assert_eq!(redact_detail(text, 500), want, "{text}");
        }
    }

    #[test]
    fn prose_about_credentials_is_left_alone() {
        for text in [
            "the password field is empty",
            "Password incorrect, please try again",
            "your token expired",
            "max_tokens=4096 and tokens: 12",
            "password:",
            "keyboard=us",
        ] {
            assert_eq!(redact_detail(text, 500), text);
        }
    }
    #[test]
    fn url_passwords_are_masked_but_user_and_host_stay() {
        for (text, want) in [
            (
                "connect postgres://bob:hunter2@db:5432/x failed",
                "connect postgres://bob:[redacted]@db:5432/x failed",
            ),
            ("https://user:pass@host/x", "https://user:[redacted]@host/x"),
            (
                "mysql://root:p@ss@10.0.0.1/db",
                "mysql://root:[redacted]@10.0.0.1/db",
            ),
            (
                r#"{"url":"redis://:s3cret@cache:6379"}"#,
                r#"{"url":"redis://:[redacted]@cache:6379"}"#,
            ),
            (
                "a ftp://u:x@h and amqp://u:y@q",
                "a ftp://u:[redacted]@h and amqp://u:[redacted]@q",
            ),
        ] {
            assert_eq!(mask_credentials(text), want, "{text}");
            assert_eq!(redact_detail(text, 500), want, "{text}");
        }
    }

    #[test]
    fn authorization_and_bearer_values_are_masked() {
        for (text, want) in [
            (
                "Authorization: Bearer abc123",
                "Authorization: Bearer [redacted]",
            ),
            (
                "authorization: basic Ym9iOmh1bnRlcjI=",
                "authorization: basic [redacted]",
            ),
            (
                "Proxy-Authorization: Basic Ym9i",
                "Proxy-Authorization: Basic [redacted]",
            ),
            ("Authorization: abc123", "Authorization: [redacted]"),
            ("sent Bearer abc123 to api", "sent Bearer [redacted] to api"),
            ("BEARER Xyz", "BEARER [redacted]"),
            (
                r#"{"Authorization":"Bearer abc"}"#,
                r#"{"Authorization":"[redacted]"}"#,
            ),
        ] {
            assert_eq!(redact_detail(text, 500), want, "{text}");
        }
    }

    /// A value is hidden in more cases, once cleaned and twice.
    #[test]
    fn a_value_is_hidden_in_more_cases() {
        for (text, want) in [
            ("run --token Bearer tulip7 --id 3", "run --token [redacted] [redacted] --id 3"),
            ("run --token Basic tulip7 --id 3", "run --token [redacted] [redacted] --id 3"),
            ("run --token api_key: tulip7 --id 3", "run --token [redacted] [redacted] --id 3"),
            ("run --token api_key = tulip7 --id 3", "run --token [redacted] = [redacted] --id 3"),
            ("run --token token: cookie: a=tulip7; b=tulip8", "run --token [redacted] cookie: [redacted]"),
            ("run --authorization Basic Bearer tulip7 now", "run --authorization Basic [redacted] [redacted] now"),
            ("run `x --token Bearer tulip7` now", "run `x --token [redacted] [redacted]` now"),
        ] {
            assert_eq!(mask_credentials(text), want);
            assert_eq!(mask_credentials(want), want, "twice: {text}");
        }
    }

    /// What follows an ordinary value stays readable.
    #[test]
    fn what_follows_an_option_s_value_stays_as_it_was() {
        for (text, want) in [
            ("run --token tulip7 the rest", "run --token [redacted] the rest"),
            ("run --token Bearer", "run --token [redacted]"),
            ("run --token Bearer --id 3", "run --token [redacted] --id 3"),
            ("run --token tulip7: no access", "run --token [redacted] no access"),
            ("run --no-token Basic access", "run --no-token Basic access"),
            ("run --authorization Basic tulip7 now", "run --authorization Basic [redacted] now"),
        ] {
            assert_eq!(mask_credentials(text), want);
        }
    }

    #[test]
    fn space_separated_secret_flags_are_masked() {
        for (text, want) in [
            (
                "run --password hunter2 --user bob",
                "run --password [redacted] --user bob",
            ),
            (
                "--token abc --secret def",
                "--token [redacted] --secret [redacted]",
            ),
            ("cli --api-key abc123", "cli --api-key [redacted]"),
            ("--pass hunter2", "--pass [redacted]"),
            (
                r#"--password "my secret phrase""#,
                r#"--password "[redacted]""#,
            ),
        ] {
            assert_eq!(redact_detail(text, 500), want, "{text}");
        }
    }

    #[test]
    fn more_credential_key_names_are_masked() {
        for (text, want) in [
            ("pass=hunter2", "pass=[redacted]"),
            ("db_pass: hunter2", "db_pass: [redacted]"),
            (
                "AWS_SECRET_ACCESS_KEY=abc",
                "AWS_SECRET_ACCESS_KEY=[redacted]",
            ),
            ("DJANGO_SECRET_KEY=abc", "DJANGO_SECRET_KEY=[redacted]"),
            (
                "GITHUB_TOKEN=abc SLACK_SECRET=def",
                "GITHUB_TOKEN=[redacted] SLACK_SECRET=[redacted]",
            ),
            (
                "PGPASSWORD=abc DB_PASSWORD=def",
                "PGPASSWORD=[redacted] DB_PASSWORD=[redacted]",
            ),
            (
                "password=\"my secret phrase\" ok",
                "password=\"[redacted]\" ok",
            ),
        ] {
            assert_eq!(redact_detail(text, 500), want, "{text}");
        }
    }

    #[test]
    fn lookalikes_of_new_rules_are_left_alone() {
        for text in [
            "secret santa",
            "passenger count",
            "bypass=1",
            "compass: north",
            "https://host/x",
            "git@github.com:a/b",
            "ssh://git@github.com/a/b",
            "mail bob@host:25",
            "ssh -p 22 host",
            "mkdir -p dir",
            "missing Bearer token",
            "the bearer of bad news",
            "--password-file /etc/pw",
            "--no-password local",
            "--token-limit 4096",
            "--password",
            "Authorization: Bearer",
        ] {
            assert_eq!(redact_detail(text, 500), text, "{text}");
        }
    }

    /// bearer-in-a-sentence: the punctuation a sentence puts after the word doesn't make it a key.
    #[test]
    fn a_lowercase_word_after_bearer_with_punctuation_is_prose() {
        for mark in [".", ",", ";", "!", "?", ")", ").", "..."] {
            for text in [format!("missing Bearer header{mark}"), format!("a bearer scheme{mark} And more")] {
                assert_eq!(mask_credentials(&text), text);
            }
        }
    }

    #[test]
    fn a_key_after_bearer_with_punctuation_stays_hidden() {
        for (text, want) in [
            ("Bearer abc.def", "Bearer [redacted]"),
            ("Bearer abc.def. b", "Bearer [redacted] b"),
            ("Bearer abc,def b", "Bearer [redacted],def b"),
            ("Bearer abc-1. b", "Bearer [redacted] b"),
            ("Bearer Abc. b", "Bearer [redacted] b"),
            ("Bearer abc123. b", "Bearer [redacted] b"),
            ("Bearer abc123, b", "Bearer [redacted], b"),
            ("Bearer .abc b", "Bearer [redacted] b"),
            ("Bearer ключ. b", "Bearer [redacted] b"),
            ("Bearer ... b", "Bearer [redacted] b"),
            // a colon is where a value starts, not the end of a sentence
            ("Bearer header: b", "Bearer [redacted] [redacted]"),
            ("Bearer token: Bearer tulip7 b", "Bearer token: Bearer [redacted] b"),
            ("Authorization: Bearer abc. b", "Authorization: Bearer [redacted] b"),
            ("Authorization: Bearer header, b", "Authorization: Bearer [redacted], b"),
        ] {
            assert_eq!(mask_credentials(text), want, "{text}");
            assert_eq!(mask_credentials(want), want, "twice: {text}");
        }
    }

    /// bearer-label-hides-its-value: a label after `Bearer` is not the value, what follows it is.
    #[test]
    fn a_label_after_bearer_hides_the_value_behind_it() {
        for (text, want) in [
            ("Bearer token: tulip7", "Bearer token: [redacted]"),
            ("a Bearer token: tulip7, then b", "a Bearer token: [redacted], then b"),
            ("Bearer token= tulip7 b", "Bearer token= [redacted] b"),
            ("Bearer API_KEY: tulip7 b", "Bearer API_KEY: [redacted] b"),
            ("Bearer token : tulip7 b", "Bearer token : [redacted] b"),
            // a label that isn't a listed key name
            ("Bearer value: tulip7 b", "Bearer [redacted] [redacted] b"),
            ("Bearer value : tulip7 b", "Bearer value : [redacted] b"),
            ("Bearer value = tulip7 b", "Bearer value = [redacted] b"),
            ("Bearer value :tulip7 b", "Bearer value :[redacted] b"),
            // another scheme or label before the value
            ("Bearer token: Bearer tulip7", "Bearer token: Bearer [redacted]"),
            ("Bearer token: Bearer tulip b", "Bearer token: Bearer [redacted] b"),
            ("Bearer token: (Bearer tulip7) b", "Bearer token: [redacted] [redacted]) b"),
            ("Bearer token: Bearer\"tulip7\" b", "Bearer token: Bearer\"[redacted]\" b"),
            ("Bearer value : Bearer tulip7 b", "Bearer value : Bearer [redacted] b"),
            ("Bearer token: password: tulip7 b", "Bearer token: password: [redacted] b"),
            ("Bearer token: value: tulip7 b", "Bearer token: [redacted] [redacted] b"),
            // quotes, backticks and bold
            ("Bearer token: \"tulip7 x\" b", "Bearer token: \"[redacted]\" b"),
            ("Bearer token:\"tulip7 x\" b", "Bearer token:\"[redacted]\" b"),
            (r#"{"Bearer token": "tulip7 x"}"#, r#"{"Bearer token": "[redacted]"}"#),
            ("Bearer 'token': 'tulip7' b", "Bearer 'token': '[redacted]' b"),
            ("Bearer token: `tulip7` b", "Bearer token: [redacted] b"),
            ("`Bearer token: tulip7` b", "`Bearer token: [redacted]` b"),
            ("`Bearer token:` tulip7 b", "`Bearer token:` [redacted] b"),
            ("**Bearer token:** tulip7 b", "**Bearer token:** [redacted] b"),
            // the value on a later line
            ("Bearer token:\ntulip7\nb", "Bearer token:\n[redacted]\nb"),
            ("Bearer token:\n```text\ntulip7\n```", "Bearer token:\n```text\n[redacted]\n```"),
            ("Bearer token: ```tulip7 b", "Bearer token: [redacted] b"),
            ("Bearer token:\r\n\r\ntulip7 b", "Bearer token:\r\n\r\n[redacted] b"),
            ("Bearer token:\n```\ntulip7\n```", "Bearer token:\n```\n[redacted]\n```"),
            ("| Bearer token: | tulip7 |", "| Bearer token: | [redacted] |"),
            ("Bearer token: cookie: a=tulip7; b=tulip8", "Bearer token: cookie: [redacted]"),
            ("Bearer cookie: a=tulip7; b=tulip8\nc", "Bearer cookie: [redacted]\nc"),
        ] {
            assert_eq!(mask_credentials(text), want, "{text}");
            assert_eq!(mask_credentials(want), want, "twice: {text}");
        }
        for text in ["Bearer token:", "Bearer token: ", "Bearer token: Bearer", "Bearer token = ", "Bearer \"token\":"] {
            assert_eq!(mask_credentials(text), text, "nothing behind the label");
        }
    }

    /// authorization-label-hides-its-value: a label after the scheme word of an `Authorization` value
    /// is read like one after a bare `Bearer`.
    #[test]
    fn a_label_after_an_authorization_scheme_hides_the_value_behind_it() {
        for (text, want) in [
            ("Authorization: Bearer token: tulip7", "Authorization: Bearer token: [redacted]"),
            ("a Authorization: Bearer token: tulip7, then b", "a Authorization: Bearer token: [redacted], then b"),
            ("Proxy-Authorization = Bearer token= tulip7 b", "Proxy-Authorization = Bearer token= [redacted] b"),
            ("Authorization: Basic password: tulip7 b", "Authorization: Basic password: [redacted] b"),
            ("Authorization: Digest secret : tulip7 b", "Authorization: Digest secret : [redacted] b"),
            ("Authorization: Token token=\"tulip7\" b", "Authorization: Token token=\"[redacted]\" b"),
            // a label that isn't a listed key name
            ("Authorization: Bearer value: tulip7 b", "Authorization: Bearer [redacted] [redacted] b"),
            ("Authorization: Basic value : tulip7 b", "Authorization: Basic [redacted] : [redacted] b"),
            // another scheme or label before the value
            ("Authorization: Bearer token: Bearer tulip7 b", "Authorization: Bearer token: Bearer [redacted] b"),
            ("Authorization: Bearer token: value: tulip7 b", "Authorization: Bearer token: [redacted] [redacted] b"),
            // quotes, backticks and bold
            ("Authorization: Bearer token: \"tulip7 x\" b", "Authorization: Bearer token: \"[redacted]\" b"),
            (r#"{"Authorization": "Bearer token: tulip7"}"#, r#"{"Authorization": "[redacted]"}"#),
            ("`Authorization: Bearer token: tulip7` b", "`Authorization: Bearer token: [redacted]` b"),
            ("Authorization: Bearer token: `tulip7` b", "Authorization: Bearer token: [redacted] b"),
            // the value on a later line
            ("Authorization: Bearer token:\ntulip7\nb", "Authorization: Bearer token:\n[redacted]\nb"),
            ("Authorization: Bearer token:\n```\ntulip7\n```", "Authorization: Bearer token:\n```\n[redacted]\n```"),
            ("Authorization: Bearer cookie: a=tulip7; b=tulip8\nc", "Authorization: Bearer cookie: [redacted]\nc"),
        ] {
            assert_eq!(mask_credentials(text), want, "{text}");
            assert_eq!(mask_credentials(want), want, "twice: {text}");
        }
        let text = "Authorization: Bearer token:";
        assert_eq!(mask_credentials(text), text, "nothing behind the label");
    }

    /// authorization-label-hides-its-value: what no label follows reads as before.
    #[test]
    fn an_authorization_value_without_a_label_reads_as_before() {
        for (text, want) in [
            ("Authorization: Bearer tulip7 b", "Authorization: Bearer [redacted] b"),
            ("Authorization: Bearer tulip b", "Authorization: Bearer [redacted] b"),
            ("Authorization: Basic dHVsaXA3== b", "Authorization: Basic [redacted] b"),
            ("Authorization: Digest tulip7, b", "Authorization: Digest [redacted], b"),
            ("Authorization: Token tulip7 b", "Authorization: Token [redacted] b"),
            ("Authorization: tulip7 b", "Authorization: [redacted] b"),
            ("Authorization: Bearer", "Authorization: Bearer"),
        ] {
            assert_eq!(mask_credentials(text), want, "{text}");
        }
    }

    /// label-without-a-scheme-word: a label with a key's name right after `Authorization:` is read the same.
    #[test]
    fn a_label_right_after_authorization_hides_the_value_behind_it() {
        for (text, want) in [
            ("Authorization: token: tulip7", "Authorization: token: [redacted]"),
            ("a authorization: token: tulip7, then b", "a authorization: token: [redacted], then b"),
            ("Authorization: token : tulip7 b", "Authorization: token : [redacted] b"),
            ("Authorization: token=tulip7 b", "Authorization: [redacted] b"),
            ("authorization = api_key = tulip7 b", "authorization = api_key = [redacted] b"),
            ("Proxy-Authorization: api_key: tulip7 b", "Proxy-Authorization: api_key: [redacted] b"),
            ("Authorization:token: tulip7 b", "Authorization:token: [redacted] b"),
            ("Authorization:token:tulip7 b", "Authorization:[redacted] b"),
            // in one piece with what stands before it, the label is hidden as well
            ("x=tulip8&authorization=token: tulip7 b", "x=tulip8&authorization=[redacted] [redacted] b"),
            // a key's name that isn't listed, and another scheme or label before the value
            ("Authorization: x-api-key: tulip7 b", "Authorization: [redacted] [redacted] b"),
            ("Authorization: token: Bearer tulip7 b", "Authorization: token: Bearer [redacted] b"),
            ("Authorization: token: value: tulip7 b", "Authorization: token: [redacted] [redacted] b"),
            // quotes and backticks
            ("Authorization: \"token\": \"tulip7 x\" b", "Authorization: \"token\": \"[redacted]\" b"),
            ("curl -H \"Authorization: token: tulip7\" example.com", "curl -H \"Authorization: token: [redacted]\" example.com"),
            ("`Authorization: token: tulip7` b", "`Authorization: token: [redacted]` b"),
            ("Authorization: `token: tulip7` b", "Authorization: `token: [redacted]` b"),
            ("Authorization: token: `tulip7` b", "Authorization: token: [redacted] b"),
            // the value on a later line
            ("Authorization: token:\ntulip7\nb", "Authorization: token:\n[redacted]\nb"),
            ("Authorization: token:\n```\ntulip7\n```", "Authorization: token:\n```\n[redacted]\n```"),
            ("Authorization: token: étulip7é b", "Authorization: token: [redacted] b"),
        ] {
            assert_eq!(mask_credentials(text), want, "{text}");
            assert_eq!(mask_credentials(want), want, "twice: {text}");
        }
    }

    /// label-without-a-scheme-word: another word before a colon can be the key itself, and a placeholder
    /// stands in for one, so what follows them reads as before.
    #[test]
    fn another_word_right_after_authorization_is_no_label() {
        for (text, want) in [
            ("Authorization: tulip7: no access", "Authorization: [redacted] no access"),
            ("Authorization: required: yes", "Authorization: [redacted] yes"),
            ("Authorization: tulipé: no access", "Authorization: [redacted] no access"),
            ("Set `Authorization: $TOKEN`: then restart.", "Set `Authorization: [redacted]`: then restart."),
            ("Set Authorization: <token>: then restart.", "Set Authorization: [redacted] then restart."),
            ("Set Authorization: YOUR_API_KEY: then restart.", "Set Authorization: [redacted] then restart."),
            // nothing behind the label
            ("Authorization: token:", "Authorization: [redacted]"),
            ("Authorization: token: ", "Authorization: [redacted] "),
        ] {
            assert_eq!(mask_credentials(text), want, "{text}");
        }
    }

    /// authorization-label-hides-its-value: a key padded with one `=` is no label, so what follows it
    /// stays readable, once cleaned and when `scrub_text` runs after it.
    #[test]
    fn a_padded_key_after_an_authorization_scheme_is_no_label() {
        let (basic, bearer) = ("dHVsaXA6dHVsaXA3OTE=", "dHVsaXA3dHVsaXA4dHVsaXA5dHVsaXAxdHVsaXAyMTI=");
        assert_eq!((basic.len(), bearer.len()), (20, 44));
        for (text, want) in [
            (
                "curl -H \"Authorization: Basic {K}\" https://api.example.com/v1/items -d x=1",
                "curl -H \"Authorization: Basic [redacted]\" https://api.example.com/v1/items -d x=1",
            ),
            ("GET /v1 Authorization: Basic {K} status=401 took 12ms", "GET /v1 Authorization: Basic [redacted] status=401 took 12ms"),
            (
                "Authorization: Basic {K}\nHost: api.example.com\nAccept: text/html",
                "Authorization: Basic [redacted]\nHost: api.example.com\nAccept: text/html",
            ),
            ("Authorization: Basic {K}\n\nThe server answered 401.", "Authorization: Basic [redacted]\n\nThe server answered 401."),
            ("I sent `Authorization: Basic {K}` and got 401.", "I sent `Authorization: Basic [redacted]` and got 401."),
            // the account's name before the key
            ("Authorization: SharedKey reports:{K}\nHost: example.com", "Authorization: SharedKey [redacted]\nHost: example.com"),
        ] {
            for key in [basic, bearer] {
                for scheme in ["Basic", "Bearer"] {
                    let (text, want) = (text.replace("Basic", scheme).replace("{K}", key), want.replace("Basic", scheme));
                    let once = mask_credentials(&text);
                    assert_eq!(once, want, "{text}");
                    assert_eq!(crate::import::scrub::scrub_text(&once).0, want, "cleaned twice: {text}");
                }
            }
        }
    }

    /// authorization-label-hides-its-value: a placeholder before a colon is no label either.
    #[test]
    fn a_placeholder_after_an_authorization_scheme_is_no_label() {
        for (text, want) in [
            (
                "Set the header `Authorization: Bearer $TOKEN`:\nrestart the app after that.",
                "Set the header `Authorization: Bearer [redacted]`:\nrestart the app after that.",
            ),
            (
                "Send it as `Authorization: Bearer <token>`:\n\n```bash\ncurl https://api.example.com\n```",
                "Send it as `Authorization: Bearer [redacted]`:\n\n```bash\ncurl https://api.example.com\n```",
            ),
            (
                "Every call needs `Authorization: Bearer <key>`:\n- **Lists** come back as JSON",
                "Every call needs `Authorization: Bearer [redacted]`:\n- **Lists** come back as JSON",
            ),
            (
                "With `Authorization: Basic <base64>`: the server answers 200.",
                "With `Authorization: Basic [redacted]`: the server answers 200.",
            ),
        ] {
            assert_eq!(mask_credentials(text), want, "{text}");
            assert_eq!(mask_credentials(want), want, "twice: {text}");
        }
    }

    /// bearer-label-hides-its-value: after a bare `Bearer` what may be a value there is hidden as before.
    #[test]
    fn a_bare_bearer_hides_what_follows_a_padded_key_as_before() {
        for (text, want) in [
            ("Bearer dHVsaXA6dHVsaXA3OTE= tulip8 b", "Bearer [redacted] [redacted] b"),
            ("Bearer <token>: tulip8 b", "Bearer [redacted] [redacted] b"),
            ("Bearer $TOKEN: tulip8 b", "Bearer [redacted] [redacted] b"),
        ] {
            assert_eq!(mask_credentials(text), want, "{text}");
        }
    }

    /// Ordinary words stay readable, once cleaned and when `scrub_text` runs after it.
    #[test]
    fn ordinary_words_stay_readable_in_more_cases() {
        for (text, want) in [
            ("Use `Bearer <token>`: restart the app", "Use `Bearer [redacted]`: restart the app"),
            ("Set it to `Bearer $TOKEN`:\nrestart the app after that.", "Set it to `Bearer [redacted]`:\nrestart the app after that."),
            ("Send \"Bearer <access_token>\": the answer is JSON.", "Send \"Bearer [redacted]\": the answer is JSON."),
            ("**Bearer <token>**: the header, then b", "**Bearer [redacted] the header, then b"),
            ("sent Bearer dHVsaXA6dHVsaXA3OTE= and got 401", "sent Bearer [redacted] and got 401"),
            ("I sent `Bearer dHVsaXA6dHVsaXA3OTE=` and got 401", "I sent `Bearer [redacted]` and got 401"),
        ] {
            let once = mask_credentials(text);
            assert_eq!(once, want, "{text}");
            assert_eq!(mask_credentials(&once), want, "twice: {text}");
            assert_eq!(crate::import::scrub::scrub_text(&once).0, want, "cleaned twice: {text}");
        }
        // a key further on is still hidden by its own name
        assert_eq!(mask_credentials("Use `Bearer <token>`: see token=tulip8 b"), "Use `Bearer [redacted]`: see token=[redacted] b");
    }

    /// What may be a value there stays hidden, and so does a word with no other word behind it on its line.
    #[test]
    fn what_may_be_a_value_stays_hidden_in_those_cases() {
        for text in [
            "Bearer {P} tulip8 is the key",
            "Bearer {P} tulip",
            "Bearer {P} tulip\nthen b",
            "Bearer {P} tulip | b",
            "Bearer {P}\ntulip\n\nthen b",
            "Bearer {P} Tulip is the key",
            "Bearer {P} \"tulip x\" b",
            "Bearer {P} value : tulip8 b",
            "Bearer {P} value = tulip8 b",
            "Bearer {P} value: tulip8 b",
            "Bearer {P} token tulip8 b",
            "Bearer {P} Bearer tulip8 b",
            "Bearer {P}\n\n```\ntulip8\n```\nthen b",
        ] {
            for before in ["<token>:", "$TOKEN:", "[redacted]:", "`<token>`:", "AccessTokenA=", "dHVsaXA6dHVsaXA3OTE="] {
                let text = text.replace("{P}", before);
                let once = mask_credentials(&text);
                assert!(!once.to_ascii_lowercase().contains("tulip"), "{text}: {once}");
                assert!(!mask_credentials(&once).to_ascii_lowercase().contains("tulip"), "twice: {text}");
            }
        }
        // glued to a label it is that label
        assert_eq!(mask_credentials("Bearer $TOKEN:Cookie: see a=tulip8"), "Bearer [redacted] [redacted]");
    }

    /// authorization-label-hides-its-value: the same for what is glued on in quotes, once cleaned and
    /// when `scrub_text` runs after it.
    #[test]
    fn a_quoted_value_glued_to_one_after_a_label_is_hidden_with_it() {
        let (one, two) = ("8CZHmSZJtef144R1WN", "Qp7Lk2Vn9sXw4Rt8");
        for (text, want) in [
            ("Bearer params: token={1},sig=\"{2}\" b", "Bearer [redacted] [redacted] b"),
            ("Bearer params: token={1}&sig='{2}', then b", "Bearer [redacted] [redacted], then b"),
            ("Authorization: Bearer params: token={1}&sig=\"{2}\" b", "Authorization: Bearer [redacted] [redacted] b"),
            ("Authorization: Bearer token=\"{1}\",signature=\"{2}\" b", "Authorization: Bearer token=\"[redacted]\"[redacted] b"),
            ("Bearer token:\"{1}\";Bearer value: {2} b", "Bearer token:\"[redacted]\";Bearer [redacted] [redacted] b"),
            // a quote that doesn't close on its line
            ("Bearer params: token={1},sig=\"\nsay \"hi\" b", "Bearer [redacted] [redacted]\"\nsay \"hi\" b"),
        ] {
            let once = mask_credentials(&text.replace("{1}", one).replace("{2}", two));
            let twice = crate::import::scrub::scrub_text(&once).0;
            assert_eq!(once, want, "{text}");
            assert!(!twice.contains(one) && !twice.contains(two), "cleaned twice: {twice}");
        }
    }

    /// bearer-label-hides-its-value: what is glued to the value goes with it, once cleaned and when
    /// `scrub_text` runs after it, which can no longer read the name that was hidden.
    #[test]
    fn what_is_glued_to_a_value_after_a_bearer_label_is_hidden_with_it() {
        let (one, two) = ("8CZHmSZJtef144R1WN", "Qp7Lk2Vn9sXw4Rt8");
        for (text, want) in [
            ("DEBUG Bearer params: token={1}&sig={2} status=401", "DEBUG Bearer [redacted] [redacted] status=401"),
            ("INFO oauth Bearer grant: client_secret={1}&code={2}", "INFO oauth Bearer [redacted] [redacted]"),
            ("bearer = token={1}&sig={2}", "bearer = [redacted]"),
            (
                "curl -H \"Bearer header: password={1}&otp={2}\" https://api.example.com",
                "curl -H \"Bearer [redacted] [redacted]\" https://api.example.com",
            ),
            ("Bearer callback: https://app.example.com/cb?state=xyz&code={2}", "Bearer [redacted] [redacted]"),
            ("Bearer params: token={1};sig={2}, then b", "Bearer [redacted] [redacted], then b"),
            ("(Bearer params: token={1},{2}) b", "(Bearer [redacted] [redacted]) b"),
        ] {
            let once = mask_credentials(&text.replace("{1}", one).replace("{2}", two));
            let twice = crate::import::scrub::scrub_text(&once).0;
            assert_eq!(once, want, "{text}");
            assert_eq!(twice, want, "cleaned twice: {text}");
        }
    }

    #[test]
    fn a_label_after_bearer_hides_its_value_in_a_short_error() {
        for (text, want) in [
            ("401: Bearer token: tulip7 was refused", "401: Bearer token: [redacted] was refused"),
            ("401: Bearer token: Bearertulip7)tulip8 b", "401: Bearer token: [redacted] b"),
        ] {
            assert_eq!(redact_detail(text, 200), want);
        }
    }

    /// bearer-label-hides-its-value: what stands before the colon can be the key itself.
    #[test]
    fn a_key_after_bearer_that_looks_like_a_label_stays_hidden() {
        for text in [
            "Bearer tulip7: no access",
            "Bearer tulip7 : no access",
            "Bearer tulip7= b",
            "Bearer dHVsaXA3== b",
            "Bearer \"tulip7: x\" b",
            "Bearer \"tulip7\": b",
            "Bearer tuliptoken: b",
            "Bearer token:tulip7 b",
            "Bearer token=tulip7 b",
            "Authorization: Bearer tulip7: b",
            "Authorization: Bearer tulip7 : b",
        ] {
            let masked = mask_credentials(text);
            assert!(!masked.contains("tulip") && !masked.contains("dHVs"), "{masked}");
            assert_eq!(mask_credentials(&masked), masked, "twice: {text}");
        }
        assert_eq!(mask_credentials("Bearer dHVsaXA3== b"), "Bearer [redacted] b");
        for text in ["missing Bearer token", "a Bearer header, then: b", "bearer: b", "the bearer of news: b"] {
            assert_eq!(mask_credentials(text), text);
        }
    }

    #[test]
    fn passphrase_private_key_and_cookie_values_are_masked() {
        for (text, want) in [
            ("passphrase=abc", "passphrase=[redacted]"),
            (
                "ssh passphrase: correct horse",
                "ssh passphrase: [redacted] horse",
            ),
            ("GPG_PASSPHRASE=abc", "GPG_PASSPHRASE=[redacted]"),
            ("private_key=abc123", "private_key=[redacted]"),
            ("SSH_PRIVATE_KEY=abc", "SSH_PRIVATE_KEY=[redacted]"),
            (
                r#"{"private_key":"-----BEGIN"}"#,
                r#"{"private_key":"[redacted]"}"#,
            ),
            ("Cookie: session=abc123", "Cookie: [redacted]"),
            ("Cookie: a=1; sid=xyz; theme=dark", "Cookie: [redacted]"),
            (
                "Set-Cookie: sid=abc; Path=/; HttpOnly",
                "Set-Cookie: [redacted]",
            ),
            ("set-cookie:sid=abc", "set-cookie:[redacted]"),
            (
                r#"{"Cookie":"sid=abc; a=b","x":1}"#,
                r#"{"Cookie":"[redacted]","x":1}"#,
            ),
            ("curl --cookie sid=abc", "curl --cookie [redacted]"),
        ] {
            assert_eq!(mask_credentials(text), want, "{text}");
            assert_eq!(redact_detail(text, 500), want, "{text}");
        }
        // a cookie value stops at the line end
        assert_eq!(
            mask_credentials("Cookie: sid=abc\nnext line"),
            "Cookie: [redacted]\nnext line"
        );
    }

    #[test]
    fn working_directory_variables_stay_readable() {
        for text in ["PWD=/home/x", "OLDPWD=/tmp", "pwd: /srv/app", "cwd=/home/x"] {
            assert_eq!(mask_credentials(text), text, "{text}");
            assert_eq!(redact_detail(text, 500), text, "{text}");
        }
        for (text, want) in [
            ("password=hunter2", "password=[redacted]"),
            ("passwd=hunter2", "passwd=[redacted]"),
            ("--passwd hunter2", "--passwd [redacted]"),
            ("MYSQL_PWD=hunter2", "MYSQL_PWD=[redacted]"),
            ("db-pwd: hunter2", "db-pwd: [redacted]"),
            ("--pwd hunter2", "--pwd [redacted]"),
        ] {
            assert_eq!(redact_detail(text, 500), want, "{text}");
        }
    }

    #[test]
    fn slack_tokens_are_masked_whole() {
        for (text, want) in [
            ("token xoxb-1234-abcd rejected", "token [redacted] rejected"),
            ("xoxp-1-2-3-abcdef", "[redacted]"),
            ("used xoxa-2-abc, xoxs-9-z", "used [redacted], [redacted]"),
            ("XOXB-1234-ABCD", "[redacted]"),
            ("app token xapp-1-A0B1-123-abc", "app token [redacted]"),
            (r#"{"bot":"xoxb-1-abc"}"#, r#"{"bot":"[redacted]"}"#),
        ] {
            assert_eq!(mask_credentials(text), want, "{text}");
            assert_eq!(redact_detail(text, 500), want, "{text}");
        }
    }

    #[test]
    fn aws_keys_are_masked() {
        for (text, want) in [
            ("key AKIAIOSFODNN7EXAMPLE denied", "key [redacted] denied"),
            ("AKIAABCDEFGHIJKLMNOP", "[redacted]"),
            ("temp ASIAJEXAMPLEXEKEXAMP, retry", "temp [redacted], retry"),
            (r#"{"id":"AKIAIOSFODNN7EXAMPLE"}"#, r#"{"id":"[redacted]"}"#),
            ("AWS_ACCESS_KEY_ID=AKIAIOSFODNN7EXAMPLE", "AWS_ACCESS_KEY_ID=[redacted]"),
            ("aws_access_key_id = abc", "aws_access_key_id = [redacted]"),
            ("access_key_id=AKID", "access_key_id=[redacted]"),
            (
                "AWS_SECRET_ACCESS_KEY=wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY",
                "AWS_SECRET_ACCESS_KEY=[redacted]",
            ),
            (r#""aws_secret_access_key": "abc""#, r#""aws_secret_access_key": "[redacted]""#),
        ] {
            assert_eq!(mask_credentials(text), want, "{text}");
            assert_eq!(redact_detail(text, 500), want, "{text}");
        }
    }

    #[test]
    fn aws_lookalikes_are_left_alone() {
        for text in [
            "AKIA",
            "Akiane",
            "AKIA123",
            "ASIA pacific",
            "AKIA-1234",
            "ASIAN FOOD",
            "key_id=12",
        ] {
            assert_eq!(mask_credentials(text), text, "{text}");
            assert_eq!(redact_detail(text, 500), text, "{text}");
        }
        // wrong case or length is not a key ID; (`redact_detail` hides these anyway as long
        // words with digits, so only `mask_credentials` is checked)
        for text in ["akiaiosfodnn7example", "AKIAIOSFODNN7EXAMPLEX", "AKIAiosfodnn7example"] {
            assert_eq!(mask_credentials(text), text, "{text}");
        }
        assert_eq!(mask_credentials("AKIAÄÖÜ1234567890 ок"), "AKIAÄÖÜ1234567890 ок");
    }

    #[test]
    fn batch6_lookalikes_are_left_alone() {
        for text in [
            "cookie policy",
            "Cookies accepted",
            "cookies: 3",
            "--cookie-jar /tmp/jar",
            "xoxo",
            "xoxo, gossip girl",
            "xoxb-",
            "skip",
            "sky-high",
            "passphrases are long",
            "private_key_path=/etc/key.pem",
            "private key missing",
            "token expired",
            "max_tokens=4096",
            "bypass=1",
            "compass: north",
            "ssh -p 8080 host",
            "https://user@host",
            "--no-password",
            "passwordless login",
        ] {
            assert_eq!(mask_credentials(text), text, "{text}");
            assert_eq!(redact_detail(text, 500), text, "{text}");
        }
    }

    #[test]
    fn a_value_inside_backticks_keeps_the_closing_one() {
        for (text, want) in [
            ("set `token=tulip7` first", "set `token=[redacted]` first"),
            ("set `--password tulip7` first", "set `--password [redacted]` first"),
            ("sent `Authorization: Bearer tulip7` twice", "sent `Authorization: Bearer [redacted]` twice"),
            ("sent `Bearer tulip7` twice", "sent `Bearer [redacted]` twice"),
            ("`a` and `token=tulip7` and `secret=tulip8`", "`a` and `token=[redacted]` and `secret=[redacted]`"),
            ("one\n`token=tulip7`\ntwo", "one\n`token=[redacted]`\ntwo"),
            // text glued to the closing one stays hidden, punctuation doesn't
            ("`token=tulip7`tulip8 b", "`token=[redacted]`[redacted] b"),
            ("`token=tulip7`. b", "`token=[redacted]`. b"),
            ("`пароль` `token=ключ` ок", "`пароль` `token=[redacted]` ок"),
        ] {
            assert_eq!(mask_credentials(text), want, "{text}");
            assert_eq!(mask_credentials(want), want, "twice: {text}");
        }
    }

    #[test]
    fn a_value_with_a_backtick_and_none_open_before_it_is_hidden_whole() {
        for (text, want) in [
            ("token=tulip7`tulip8 b", "token=[redacted] b"),
            ("token=tulip7` b", "token=[redacted] b"),
            ("`a` token=tulip7`tulip8 b", "`a` token=[redacted] b"),
            ("--password `tulip7` b", "--password [redacted] b"),
            // one that is open on an earlier line doesn't count
            ("a ` b\ntoken=tulip7`tulip8 c", "a ` b\ntoken=[redacted] c"),
            ("a ` b\r\ntoken=tulip7` c", "a ` b\r\ntoken=[redacted] c"),
            // nothing stands before it
            ("`token=`tulip7 b", "`token=[redacted] b"),
            ("set `token=` first", "set `token=[redacted] first"),
            // it starts the value of a label
            ("api key: `token=tulip7`tulip8 b", "api key: `token=[redacted] b"),
            ("token:\t`secret=tulip7` b", "token:\t`secret=[redacted] b"),
            // the value already ends before it
            ("`token=\"tulip7\"` b", "`token=\"[redacted]\"` b"),
            ("`token=tulip7;` b", "`token=[redacted];` b"),
        ] {
            assert_eq!(mask_credentials(text), want, "{text}");
            assert_eq!(mask_credentials(want), want, "twice: {text}");
        }
    }

    #[test]
    fn masking_never_panics_on_utf8() {
        let nasty = "🔑 postgres://ü:пароль@хост/ä Authorization: Bearer 秘密 --password 🙈 pass=é token: 鍵 passphrase=ключ xoxb-1-é Cookie: 🍪=秘\nPWD=/дом ";
        let out = mask_credentials(nasty);
        assert!(
            !out.contains("пароль")
                && !out.contains("秘密")
                && !out.contains('🙈')
                && !out.contains("ключ")
                && !out.contains('🍪')
                && out.contains("PWD=/дом"),
            "{out}"
        );
        for (i, _) in nasty.char_indices() {
            let _ = mask_credentials(&nasty[..i]);
            let _ = mask_credentials(&nasty[i..]);
            let _ = redact_detail(&nasty[..i], 40);
        }
    }
}
