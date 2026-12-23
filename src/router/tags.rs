use crate::db::models::{Kwant, Team};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum TagMention {
    Kwant(String),
    Team(String),
}

impl TagMention {
    pub fn name(&self) -> &str {
        match self {
            TagMention::Kwant(name) => name,
            TagMention::Team(name) => name,
        }
    }

    pub fn is_team(&self) -> bool {
        matches!(self, TagMention::Team(_))
    }

    pub fn is_kwant(&self) -> bool {
        matches!(self, TagMention::Kwant(_))
    }
}

/// The longest @handle a bot gets (names-and-handles, #1806): a 40-character name still has a
/// handle that fits in a sentence.
pub const MAX_HANDLE_CHARS: usize = 24;

/// The word a bot called `name` is @mentioned by: ASCII letters and digits only, so the mention
/// parser (see [`is_name_char`]) can always read it. Spaces, symbols and emoji split words; each word
/// after the first starts with a capital ("Shop helper" -> `ShopHelper`, "qa_bot" -> `qaBot`,
/// "Customer Success & Ops 🚀" -> `CustomerSuccessOps`). Accents are folded ("Zoë" -> `Zoe`), and
/// letters with no ASCII form are left out. At most [`MAX_HANDLE_CHARS`], cut after a whole word.
/// A name with no ASCII letter or digit at all keeps its [`legacy_handle`]. The frontend's
/// `mentionHandle` (frontend/src/mentionHandle.ts) is the same rule; both are checked against
/// tests/fixtures/mention_handles.json. Matching stays case-insensitive (see [`answers_to`]).
pub fn mention_handle(name: &str) -> String {
    use unicode_normalization::{char::is_combining_mark, UnicodeNormalization};
    let mut words: Vec<String> = Vec::new();
    let mut word = String::new();
    for c in name.chars() {
        if is_combining_mark(c) {
            continue;
        }
        if c.is_alphanumeric() {
            word.extend(std::iter::once(c).nfd().filter(char::is_ascii_alphanumeric));
        } else if !word.is_empty() {
            words.push(std::mem::take(&mut word));
        }
    }
    if !word.is_empty() {
        words.push(word);
    }
    let mut out = String::new();
    for (i, w) in words.iter().enumerate() {
        let w = if i == 0 { w.clone() } else { w[..1].to_ascii_uppercase() + &w[1..] };
        if out.len() + w.len() > MAX_HANDLE_CHARS {
            if i == 0 {
                out = w[..MAX_HANDLE_CHARS].to_string();
            }
            break;
        }
        out.push_str(&w);
    }
    if out.is_empty() { legacy_handle(name) } else { out }
}

/// The handle a bot had before names-and-handles (0.12.x): its whitespace-separated words joined,
/// each after the first capitalised, symbols and all ("Ann-Marie", "Ops🚀Team"). A bot still
/// answers to it, so saved prompts, routines and memories that wrote it keep reaching the bot.
pub fn legacy_handle(name: &str) -> String {
    let mut words = name.split_whitespace();
    let mut out = words.next().unwrap_or_default().to_string();
    for w in words {
        let mut chars = w.chars();
        if let Some(c) = chars.next() {
            out.extend(c.to_uppercase());
            out.push_str(chars.as_str());
        }
    }
    out
}

/// Every handle the bot called `name` answers to: its [`mention_handle`], then its
/// [`legacy_handle`] when that differs (in more than case).
pub fn handles(name: &str) -> Vec<String> {
    let (handle, legacy) = (mention_handle(name), legacy_handle(name));
    if legacy.is_empty() || legacy.eq_ignore_ascii_case(&handle) { vec![handle] } else { vec![handle, legacy] }
}

/// Whether `c` can be part of a name typed after an `@`: an ASCII letter or digit, `_`, `-`, a Latin
/// letter with an accent or of its own (é, ø, ł, ß, đ, ế) or a combining accent. Letters of other
/// scripts end the name, since Japanese and Chinese put no space after it (`@Growthさん`).
pub(crate) fn is_name_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_' || c == '-' || is_latin_beyond_ascii(c) || is_accent(c)
}

/// À to ʯ without × and ÷, and Ḁ to ỿ (Vietnamese and others).
fn is_latin_beyond_ascii(c: char) -> bool {
    matches!(c, '\u{C0}'..='\u{2AF}' | '\u{1E00}'..='\u{1EFF}') && !matches!(c, '×' | '÷')
}

/// An accent written as a character of its own, after its letter ("e" and U+0301 for é).
fn is_accent(c: char) -> bool {
    matches!(c, '\u{300}'..='\u{36F}')
}

/// The word someone types for the bot called `name` when they keep its accents: its Latin letters
/// and digits joined, each accent in one character with its letter ("Søren & Co" -> `SørenCo`).
fn accented_handle(name: &str) -> String {
    use unicode_normalization::UnicodeNormalization;
    name.nfc().filter(|&c| is_name_char(c) && c != '_' && c != '-').collect()
}

/// `s` in lower case without its accents ("José", "JOSÉ" -> "jose"), to compare a typed name with a
/// bot's. A letter that isn't an accented one (ø, ł, ß, đ) stays, so `@Øla` never finds "La".
fn without_accents(s: &str) -> String {
    use unicode_normalization::UnicodeNormalization;
    s.nfc()
        .filter(|&c| !is_accent(c))
        .flat_map(|c| if is_latin_beyond_ascii(c) { c.nfd().find(char::is_ascii_alphanumeric).unwrap_or(c) } else { c }.to_lowercase())
        .collect()
}

/// Whether two typed names are the same name, in any case and with either way to write an accent.
pub(crate) fn same_name(a: &str, b: &str) -> bool {
    a.eq_ignore_ascii_case(b) || (!a.is_ascii() && !b.is_ascii() && without_accents(a) == without_accents(b))
}

/// Each way the bot called `name` is @mentioned, as found in lower-cased text: `@` and one of its
/// [`handles`], or its name with its accents.
pub fn mention_tags(name: &str) -> Vec<String> {
    let mut tags: Vec<String> = handles(name).iter().map(|h| format!("@{}", h.to_lowercase())).collect();
    let accented = accented_handle(name);
    let accented_tag = format!("@{}", accented.to_lowercase());
    if !accented.is_ascii() && !tags.contains(&accented_tag) {
        tags.push(accented_tag);
    }
    tags
}

/// Whether `tag` (without its `@`) names the bot called `name`, in any case: one of its
/// [`handles`], or, for a tag typed with accents, its name whatever the accents (`@José`, `@JOSÉ`).
pub fn is_handle_of(name: &str, tag: &str) -> bool {
    if tag.is_ascii() {
        return !tag.is_empty() && handles(name).iter().any(|h| h.eq_ignore_ascii_case(tag));
    }
    let typed = without_accents(tag);
    !typed.is_empty() && handles(name).into_iter().chain([accented_handle(name)]).any(|h| without_accents(&h) == typed)
}

/// The handle two bot names would both answer to, if any: a second bot can't take it. Each
/// name's [`handles`] count, so a new bot can't take an old bot's legacy handle either.
pub fn shared_handle(a: &str, b: &str) -> Option<String> {
    let theirs = handles(b);
    handles(a).into_iter().find(|h| theirs.iter().any(|t| t.eq_ignore_ascii_case(h)))
}

/// `name` as a prompt shows it next to the handle a teammate writes: "Shop helper (@ShopHelper)",
/// or just the name when that is its handle.
pub fn name_with_handle(name: &str) -> String {
    let handle = mention_handle(name);
    if handle == name { handle } else { format!("{name} (@{handle})") }
}

/// Whether the bot called `name` answers to `tag` (with or without its `@`, any case): one of its
/// [`handles`] or its whole name as typed, so a tool argument naming "Shop helper" finds it as
/// well as `@ShopHelper` does, and a routine that still says `@Ann-Marie` finds `@AnnMarie`.
pub fn answers_to(name: &str, tag: &str) -> bool {
    let tag = tag.trim().trim_start_matches('@');
    !tag.is_empty() && (name.eq_ignore_ascii_case(tag) || is_handle_of(name, tag))
}

/// Whether `tag` names the team called `name`, in any case: its whole name, or, for a tag typed with
/// accents, its name whatever the accents (`@équipe` for "Équipe"), like a bot's ([`is_handle_of`]).
fn is_team_called(name: &str, tag: &str) -> bool {
    name.eq_ignore_ascii_case(tag) || (!tag.is_ascii() && without_accents(name) == without_accents(tag))
}

/// How far `name` is from the `tag` that found it: 0 when written exactly so, 1 in another case, 2 when
/// only its handle or its letters without accents match. What a tag can't have (spaces, symbols) is
/// left out of both.
pub(crate) fn distance(name: &str, tag: &str) -> u8 {
    use unicode_normalization::UnicodeNormalization;
    let typed = |s: &str| s.nfc().filter(|&c| is_name_char(c)).collect::<String>();
    let (name, tag) = (typed(name), typed(tag));
    if name == tag {
        0
    } else if name.to_lowercase() == tag.to_lowercase() {
        1
    } else {
        2
    }
}

/// The one of `items` that `tag` names, as `matches(name, tag)` says. When it names several (bots
/// called Zoe and Zoë from before names-and-handles), the nearest by [`distance`], then the first.
pub(crate) fn closest<T>(
    items: impl IntoIterator<Item = T>,
    name: impl Fn(&T) -> &str,
    tag: &str,
    matches: fn(&str, &str) -> bool,
) -> Option<T> {
    items.into_iter().filter(|i| matches(name(i), tag)).min_by_key(|i| distance(name(i), tag))
}

/// The bot `tag` names (see [`answers_to`] and [`closest`]).
pub fn bot_called<'a>(bots: &'a [Kwant], tag: &str) -> Option<&'a Kwant> {
    closest(bots, |k| k.name.as_str(), tag, answers_to)
}

/// The team `tag` names (see [`is_team_called`] and [`closest`]).
pub fn team_called<'a>(teams: &'a [Team], tag: &str) -> Option<&'a Team> {
    closest(teams, |t| t.name.as_str(), tag, is_team_called)
}

/// Parses @mentions in text and classifies them as Kwant or Team mentions.
/// A mention is an `@` and the characters a name can have (see [`is_name_char`]); a dotted handle or domain (`@mr.absurdia`) is skipped whole.
/// Mentions containing hyphens or matching team naming conventions (team, squad, group, engineering, etc.)
/// are classified as Team mentions, while other single-name tokens are classified as Kwants.
pub fn parse_mentions(text: &str) -> Vec<TagMention> {
    parse_mentions_with_lookup(text, |_| None)
}

/// Parses @mentions with an optional custom lookup function before falling back to heuristics.
pub fn parse_mentions_with_lookup(
    text: &str,
    lookup: impl Fn(&str) -> Option<bool>,
) -> Vec<TagMention> {
    let chars: Vec<char> = text.chars().collect();
    let classify = |token: String| {
        if lookup(&token).unwrap_or_else(|| is_team_mention(&token)) { TagMention::Team(token) } else { TagMention::Kwant(token) }
    };
    mention_spans(&chars).into_iter().map(|(start, end)| classify(chars[start..end].iter().collect())).collect()
}

/// Where each @mention's name is in `chars`, without its `@`: (start, end).
fn mention_spans(chars: &[char]) -> Vec<(usize, usize)> {
    let mut spans = Vec::new();
    let len = chars.len();
    let mut i = 0;

    while i < len {
        if chars[i] == '@' {
            let is_boundary = i == 0 || !is_name_char(chars[i - 1]);

            if is_boundary && !in_link(chars, i) {
                i += 1;
                let start = i;
                // An accent on its own has no letter to sit on, so it starts no name
                if !chars.get(i).is_some_and(|&c| is_accent(c)) {
                    while i < len && is_name_char(chars[i]) {
                        i += 1;
                    }
                }
                // A handle or domain ("@mr.absurdia", "@acme.io") is one token, not "@mr" plus text,
                // and isn't a teammate: skip all of it. "@Growth." ending a sentence is still a mention.
                let dotted = |j: usize| {
                    j + 1 < len && chars[j] == '.' && (chars[j + 1].is_ascii_alphanumeric() || chars[j + 1] == '_')
                };
                if i > start && dotted(i) {
                    while i < len && (is_name_char(chars[i]) || chars[i] == '.') {
                        i += 1;
                    }
                    continue;
                }
                if i > start {
                    spans.push((start, i));
                    continue;
                }
            }
        }
        i += 1;
    }

    spans
}

/// Whether a name that ends at `end` is a package's scope: right before `/` and a letter or digit
/// (`@types/node`). `@Growth/@Security` is two names.
fn is_package(chars: &[char], end: usize) -> bool {
    chars.get(end) == Some(&'/') && chars.get(end + 1).is_some_and(|c| c.is_alphanumeric())
}

/// Whether the `@` at `at` is part of a link, where it names an account on that site, not a
/// teammate: a URL (`https://www.tiktok.com/@munichspots/video/…`, `tiktok.com/@munichspots`) or a
/// markdown link's text (`[@munichspots](https://…)`). `@Growth/@Security` is still two mentions.
fn in_link(chars: &[char], at: usize) -> bool {
    let start = chars[..at].iter().rposition(|c| c.is_whitespace()).map_or(0, |i| i + 1);
    let word: String = chars[start..at].iter().collect();
    let host = word.split('/').next().unwrap_or_default();
    if word.contains("://") || (word.contains('/') && host.contains('.')) {
        return true;
    }
    let open = chars[..at].iter().rposition(|&c| c == '[' || c == ']' || c == '\n');
    if open.is_none_or(|o| chars[o] != '[') {
        return false;
    }
    let close = chars[at..].iter().position(|&c| c == ']' || c == '[' || c == '\n').map(|j| at + j);
    close.is_some_and(|c| chars[c] == ']' && chars.get(c + 1) == Some(&'('))
}

/// Whether `text` links the account `@name` (`https://www.tiktok.com/@munichspots/…`,
/// `[@munichspots](…)`, see [`in_link`]). A reply that then names it as plain `@munichspots` means
/// that account, not a teammate.
pub fn links_handle(text: &str, name: &str) -> bool {
    use unicode_normalization::UnicodeNormalization;
    let chars: Vec<char> = text.nfc().collect::<String>().to_lowercase().chars().collect();
    mention_tags(name).iter().any(|tag| {
        let tag: Vec<char> = tag.nfc().collect();
        (0..chars.len()).any(|at| {
            chars[at..].starts_with(&tag)
                && in_link(&chars, at)
                && !chars.get(at + tag.len()).is_some_and(|&c| is_name_char(c))
        })
    })
}

fn is_team_mention(token: &str) -> bool {
    if token.contains('-') {
        return true;
    }
    let lower = token.to_lowercase();
    lower.contains("team")
        || lower.contains("squad")
        || lower.contains("group")
        || lower.ends_with("engineering")
        || lower.ends_with("devops")
        || lower.ends_with("infra")
}

/// Teammates (as indices into `names`) that `text` hands the turn to with `@Name`,
/// in order of first mention. `@everyone` / `@all` selects every teammate.
/// See [`handoff_mentions`] for what counts.
pub fn handoff_targets(text: &str, names: &[&str]) -> Vec<usize> {
    handoff_mentions(text, names).targets
}

/// Words written after an `@` that address the person or the chat, not a bot.
const NOT_A_BOT: [&str; 7] = ["you", "user", "me", "here", "channel", "team", "person"];

/// What a reply's @mentions hand on, and the mentions that hand nothing on, so the caller can
/// say why instead of dropping them.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct HandoffMentions {
    /// Teammates handed the turn, as indices into `names`, in order of first mention.
    pub targets: Vec<usize>,
    /// Teammates mentioned only inside code: a ``` or ~~~ block, or inline code that is more
    /// than the name.
    pub in_code_block: Vec<usize>,
    /// `@Name`s in prose that match no teammate, as written, once each. Not a package's
    /// (`@types/node`).
    pub unknown: Vec<String>,
}

/// Reads the @mentions in `text` against `names`. Prose mentions count, and so does inline
/// code that is just a teammate's name (`` `@Growth` ``: models often format names that way).
/// Other inline code, ``` and ~~~ code blocks and email addresses hand nothing on; a teammate
/// mentioned only there is listed in `in_code_block`, so the caller can say so.
pub fn handoff_mentions(text: &str, names: &[&str]) -> HandoffMentions {
    let is_name = |tag: &str| closest(names.iter().enumerate(), |(_, n)| n, tag, is_handle_of).map(|(i, _)| i);
    let chars: Vec<char> = text.chars().collect();
    let find = |from: usize, pat: &[char]| (from..=chars.len().saturating_sub(pat.len())).find(|&j| chars[j..].starts_with(pat));
    let fences = [['`', '`', '`'], ['~', '~', '~']];
    let mut prose = String::with_capacity(text.len());
    let mut fenced = String::new();
    let mut i = 0;
    while i < chars.len() {
        if let Some(fence) = fences.iter().find(|f| chars[i..].starts_with(&f[..])) {
            let end = find(i + 3, fence).unwrap_or(chars.len());
            fenced.extend(&chars[i + 3..end]);
            fenced.push('\n');
            prose.push(' ');
            i = (end + 3).min(chars.len());
        } else if chars[i] == '`' {
            // A span opens and closes with the same number of backticks (`` x `` like ` x `)
            let run = chars[i..].iter().take_while(|&&c| c == '`').count();
            let close = (i + run..chars.len()).find(|&j| {
                chars[j] == '`' && chars[j - 1] != '`' && chars[j..].iter().take_while(|&&c| c == '`').count() == run
            });
            match close {
                Some(end) => {
                    let span: String = chars[i + run..end].iter().collect();
                    // `@Growth.` is still just the name, and so is `` `@Growth` ``
                    let span = span.trim().trim_matches('`').trim_end_matches(['.', ',', ':', ';', '!', '?']);
                    match span.strip_prefix('@').filter(|tag| is_name(tag).is_some()) {
                        Some(tag) => prose.push_str(&format!(" @{tag} ")),
                        None => {
                            // `run @Growth now` is code, but the mention is said, not dropped
                            fenced.push_str(span);
                            fenced.push('\n');
                            prose.push(' ');
                        }
                    }
                    i = end + run;
                }
                // Unmatched backticks are just characters
                None => {
                    prose.push(' ');
                    i += run;
                }
            }
        } else {
            prose.push(chars[i]);
            i += 1;
        }
    }

    let mut out = HandoffMentions::default();
    let prose: Vec<char> = prose.chars().collect();
    for (start, end) in mention_spans(&prose) {
        let tag: String = prose[start..end].iter().collect();
        let tag = tag.as_str();
        if tag.eq_ignore_ascii_case("everyone") || tag.eq_ignore_ascii_case("all") {
            for i in 0..names.len() {
                if !out.targets.contains(&i) {
                    out.targets.push(i);
                }
            }
        } else if let Some(i) = is_name(tag) {
            if !out.targets.contains(&i) {
                out.targets.push(i);
            }
        } else if !is_package(&prose, end)
            && !NOT_A_BOT.iter().any(|w| w.eq_ignore_ascii_case(tag))
            && !out.unknown.iter().any(|u| same_name(u, tag))
        {
            out.unknown.push(tag.to_string());
        }
    }
    for mention in parse_mentions_with_lookup(&fenced, |_| Some(false)) {
        if let Some(i) = is_name(mention.name()) {
            if !out.targets.contains(&i) && !out.in_code_block.contains(&i) {
                out.in_code_block.push(i);
            }
        }
    }
    out
}

/// The `@Name`s in the person's own message that nobody here has (`known` says who does), as
/// written, once each, to tell them. Read like a reply's ([`handoff_mentions`]): not inside code, not
/// `@you`, `@everyone` or a package (`@types/node`).
pub fn unknown_names(text: &str, known: impl Fn(&str) -> bool) -> Vec<String> {
    handoff_mentions(text, &[]).unknown.into_iter().filter(|n| !known(n)).collect()
}

/// Words right before an @mention that make it a credit ("as @Writer found", "thanks to @SEO").
const CREDIT_BEFORE: [&str; 8] = ["as", "per", "by", "from", "via", "thanks", "credit", "kudos"];
/// Past-tense words right after an @mention that report what the teammate did ("@SEO found …").
const CREDIT_AFTER: [&str; 14] = [
    "said", "noted", "found", "reported", "suggested", "wrote", "mentioned", "confirmed", "flagged", "pointed", "drafted",
    "shared", "delivered", "showed",
];

/// Whether every @mention of `name` in `text` only credits the teammate for what it did ("As @SEO
/// found, …", "thanks to @Writer", "@Social suggested …"), so the mention asks nothing new. A
/// mention without such words counts as an ask: this is deliberately narrow, and the exact-repeat
/// guard on hand-offs stops repeats it misses. `false` when `name` isn't mentioned at all.
pub fn only_credited(text: &str, name: &str) -> bool {
    let lower = text.to_lowercase();
    let word = |s: &str| s.trim_matches(|c: char| !c.is_alphanumeric()).to_string();
    let mut seen = false;
    // Each mention, by whichever handle it was written with (a legacy one too)
    let tags = mention_tags(name);
    let mut found: Vec<(usize, usize)> = tags.iter().flat_map(|t| lower.match_indices(t.as_str()).map(|(at, m)| (at, m.len()))).collect();
    found.sort_unstable();
    for (at, len) in found {
        let end = at + len;
        // `@Growthteam` isn't `@Growth`
        if lower[end..].chars().next().is_some_and(|c| c.is_alphanumeric() || c == '_') {
            continue;
        }
        seen = true;
        let before: Vec<String> = lower[..at].split_whitespace().rev().take(2).map(word).collect();
        let after = lower[end..].split_whitespace().next().map(word).unwrap_or_default();
        let credit = before.first().is_some_and(|w| CREDIT_BEFORE.contains(&w.as_str()))
            || (before.first().is_some_and(|w| w == "to")
                && before.get(1).is_some_and(|w| ["thanks", "according", "credit", "kudos"].contains(&w.as_str())))
            || CREDIT_AFTER.contains(&after.as_str());
        if !credit {
            return false;
        }
    }
    seen
}

#[cfg(test)]
mod tests {
    use super::*;

    /// names-and-handles (#1806): the shared table both copies of the rule are held to
    /// (tests/fixtures/mention_handles.json, also read by frontend/tests/mentionHandle.test.mjs).
    #[test]
    fn handles_follow_the_shared_table() {
        let table: serde_json::Value = serde_json::from_str(include_str!("../../tests/fixtures/mention_handles.json")).unwrap();
        for case in table["cases"].as_array().unwrap() {
            let name = case["name"].as_str().unwrap();
            let handle = case["handle"].as_str().unwrap();
            assert_eq!(mention_handle(name), handle, "{name:?}");
            let legacy = case["legacy"].as_str().unwrap_or(handle);
            assert_eq!(legacy_handle(name), legacy, "{name:?}");
            // The old handle still finds the bot, so saved prompts and routines keep working
            assert!(name.is_empty() || answers_to(name, legacy), "{name:?} answers to {legacy:?}");
            assert!(name.is_empty() || !handle.is_ascii() || answers_to(name, &format!("@{}", handle.to_lowercase())), "{name:?}");
            // A name with any ASCII letter or digit gets a handle the mention parser reads whole
            if name.chars().any(|c| c.is_ascii_alphanumeric()) {
                assert!(handle.len() <= MAX_HANDLE_CHARS && handle.chars().all(|c| c.is_ascii_alphanumeric()), "{name:?} -> {handle:?}");
                assert_eq!(parse_mentions_with_lookup(&format!("hi @{handle}, go"), |_| Some(false)), vec![TagMention::Kwant(handle.to_string())], "{name:?}");
            }
        }
    }

    /// The brief's case: an emoji-and-symbols name is mentionable, and both its handles hand it the turn.
    #[test]
    fn an_emoji_name_is_mentionable_by_its_new_and_old_handle() {
        let name = "Customer Success & Ops 🚀";
        assert_eq!(mention_handle(name), "CustomerSuccessOps");
        let names = [name, "Growth"];
        assert_eq!(handoff_targets("@CustomerSuccessOps can you reply to Ann?", &names), vec![0]);
        assert_eq!(handoff_targets("@customersuccessops and @Growth", &names), vec![0, 1]);
        // A saved prompt that says @Ann-Marie still reaches the bot now handled @AnnMarie
        assert_eq!(handoff_targets("@Ann-Marie please check", &["Ann-Marie"]), vec![0]);
        assert_eq!(handoff_targets("@AnnMarie please check", &["Ann-Marie"]), vec![0]);
        assert!(only_credited("As @Ann-Marie found, it's fine.", "Ann-Marie"));
        assert!(!only_credited("As @AnnMarie found, it's fine. @Ann-Marie check it", "Ann-Marie"));
        assert_eq!(handles("Ann-Marie"), ["AnnMarie", "Ann-Marie"]);
        assert_eq!(handles("Shop helper"), ["ShopHelper"]);
        assert_eq!(mention_tags("Ann-Marie"), ["@annmarie", "@ann-marie"]);
        // Two names that would answer to one handle, by either handle
        assert_eq!(shared_handle("AnnMarie", "Ann-Marie").as_deref(), Some("AnnMarie"));
        assert_eq!(shared_handle("Ann-Marie", "Ann Marie").as_deref(), Some("AnnMarie"));
        assert_eq!(shared_handle("Ann-Marie", "Anna"), None);
        assert!(links_handle("see https://x.com/@ann-marie/status", "Ann-Marie"));
    }

    #[test]
    fn a_handle_joins_the_words_of_a_name() {
        assert!(answers_to("Shop helper", "ShopHelper"));
        assert!(answers_to("Shop helper", "@shophelper"));
        assert!(answers_to("Shop helper", "shop helper"));
        assert!(!answers_to("Shop helper", "Shop"));
        assert!(!answers_to("Shop helper", "@"));
        assert!(answers_to("Growth", "@growth"));
        assert_eq!(name_with_handle("Shop helper"), "Shop helper (@ShopHelper)");
        assert_eq!(name_with_handle("Growth"), "Growth");
    }

    #[test]
    fn a_bot_with_spaces_is_handed_the_turn_by_its_handle() {
        let names = ["Shop helper", "Growth"];
        assert_eq!(handoff_targets("@ShopHelper can you check stock?", &names), vec![0]);
        assert_eq!(handoff_targets("@shophelper and @Growth", &names), vec![0, 1]);
        assert_eq!(handoff_targets("`@ShopHelper`", &names), vec![0]);
        // "@Shop helper" is the mention @Shop, which names nobody
        let m = handoff_mentions("@Shop helper, hi", &names);
        assert_eq!((m.targets, m.unknown), (vec![], vec!["Shop".to_string()]));
        assert!(only_credited("As @ShopHelper found, it's in stock.", "Shop helper"));
        assert!(!only_credited("@ShopHelper check it", "Shop helper"));
    }

    #[test]
    fn test_handoff_targets() {
        let names = ["Architect", "TechLead", "DevOps"];
        assert_eq!(handoff_targets("@techlead and @DevOps, say hi!", &names), vec![1, 2]);
        assert_eq!(handoff_targets("@DevOps then @devops again", &names), vec![2]);
        assert_eq!(handoff_targets("hey @everyone", &names), vec![0, 1, 2]);
        assert_eq!(handoff_targets("email me@TechLead.com or run `npm @DevOps`", &names), Vec::<usize>::new());
        assert_eq!(handoff_targets("run `@DevOps`", &names), vec![2]);
        assert_eq!(handoff_targets("@Stranger please help", &names), Vec::<usize>::new());
        assert_eq!(handoff_targets("```\n@Architect\n``` ok @Architect", &names), vec![0]);
    }

    /// The reply Product wrote in team-Startup on 2026-10-21: the model put the name in inline
    /// code, and Growth was never asked.
    #[test]
    fn a_name_in_inline_code_hands_on() {
        let names = ["Product", "TechLead", "Designer", "Security", "Growth"];
        let reply = "Security's and Designer's results cover what was asked, so no corrections were needed.\n\n\
            **One thing I need from you:** where should we host it?\n\n\
            `@Growth`, v0 is close to ready for the first 30 users. Please draft the launch plan: where to find \
            people who journal or set goals, the invite message, and a list of 5 people to interview.";
        assert_eq!(handoff_targets(reply, &names), vec![4]);
        assert_eq!(handoff_targets("ask ` @growth ` please", &names), vec![4], "spaces and case inside the span");
        assert_eq!(handoff_targets("`@Growth`/`@Security`", &names), vec![4, 3]);
        // Inline code that is more than a name stays code; so do fences and emails
        assert_eq!(handoff_targets("run `deploy @Growth` then", &names), Vec::<usize>::new());
        assert_eq!(handoff_targets("mail growth@Growth.io", &names), Vec::<usize>::new());
        assert_eq!(handoff_targets("an odd ` tick then @Growth", &names), vec![4], "a lone backtick hides nothing");
    }

    #[test]
    fn mentions_that_hand_nothing_on_are_reported() {
        let names = ["Product", "Growth", "Security"];
        let m = handoff_mentions("@Growth and @Marketer, cc @you\n```\n@Security run\n```\n@marketer again", &names);
        assert_eq!(m.targets, vec![1]);
        assert_eq!(m.unknown, vec!["Marketer".to_string()]);
        assert_eq!(m.in_code_block, vec![2]);
        // A teammate also named in prose isn't reported as only in code
        let m = handoff_mentions("```\n@Growth\n``` ok @Growth", &names);
        assert_eq!((m.targets, m.in_code_block), (vec![1], vec![]));
    }

    /// Rigel's gaps: inline code with a trailing period is still the name, inline code that is
    /// more than the name is reported instead of dropped, and ~~~ blocks are code like ```.
    #[test]
    fn inline_code_mentions_hand_on_or_are_reported() {
        let names = ["Product", "Growth", "Dev"];
        assert_eq!(handoff_mentions("`@Growth.` please draft the plan", &names).targets, vec![1]);
        assert_eq!(handoff_mentions("over to `@Growth:`", &names).targets, vec![1]);
        let m = handoff_mentions("`run @Growth now`", &names);
        assert_eq!((m.targets, m.in_code_block), (vec![], vec![1]));
        let m = handoff_mentions("~~~\n@Dev deploy\n~~~\nthat's all", &names);
        assert_eq!((m.targets, m.in_code_block), (vec![], vec![2]));
        let m = handoff_mentions("~~~\n@Dev\n~~~ then @Dev", &names);
        assert_eq!((m.targets, m.in_code_block), (vec![2], vec![]));
        // double-backtick spans are inline code too
        let m = handoff_mentions("``run @Dev now`` then ``@Growth``", &names);
        assert_eq!((m.targets, m.in_code_block), (vec![1], vec![2]));
        assert_eq!(handoff_mentions("`` `@Growth` `` go", &names).targets, vec![1]);
        let m = handoff_mentions("`` a ` @Dev `` ok", &names);
        assert_eq!((m.targets, m.in_code_block), (vec![], vec![2]));
        // an unmatched run is plain text, and a later single span still pairs up
        assert_eq!(handoff_mentions("`` @Dev and `x`", &names).targets, vec![2]);
        // an email in inline code is still no mention at all
        assert_eq!(handoff_mentions("`a@Growth.com`", &names), HandoffMentions::default());
    }

    #[test]
    fn test_mention_methods() {
        let k = TagMention::Kwant("Architect".into());
        assert_eq!(k.name(), "Architect");
        assert!(k.is_kwant());
        assert!(!k.is_team());

        let t = TagMention::Team("core-engineering".into());
        assert_eq!(t.name(), "core-engineering");
        assert!(t.is_team());
        assert!(!t.is_kwant());
    }

    #[test]
    fn test_parse_mentions_edge_cases() {
        // Email addresses should not trigger mentions
        let mentions = parse_mentions("Send an email to user@example.com or @admin.");
        assert_eq!(mentions.len(), 1);
        assert_eq!(mentions[0].name(), "admin");
        assert!(mentions[0].is_kwant());

        // Trailing punctuation and parenthesis
        let mentions = parse_mentions("Ping (@lead-architect)! And @qa-team?");
        assert_eq!(mentions.len(), 2);
        assert!(mentions[0].is_team());
        assert_eq!(mentions[0].name(), "lead-architect");
        assert!(mentions[1].is_team());
        assert_eq!(mentions[1].name(), "qa-team");
    }

    /// unknown-at-name-still-sends: which names of the person's message are said to be nobody's.
    #[test]
    fn unknown_names_are_said_but_packages_code_and_real_names_are_not() {
        let known = |n: &str| ["growth", "security", "core-team"].iter().any(|k| k.eq_ignore_ascii_case(n));
        let said = |text: &str| unknown_names(text, known);
        assert_eq!(said("ask @nobody please, @Nobody"), ["nobody"]);
        assert_eq!(said("see @media (max-width: 9px)"), ["media"]);
        assert_eq!(said("@no-team and @nobody"), ["no-team", "nobody"]);
        assert_eq!(said("@nobody/@Growth"), ["nobody"], "a slash before another @ joins two names");
        assert_eq!(said("@types/node for @types"), ["types"], "named once as a person too");
        for quiet in [
            "npm i @types/node @angular-devkit/core@17.1",
            "@Growth/@Security, @core-team and @growth/notes",
            "`ask @nobody` and ```\n@media print {}\n```",
            "hi @everyone, @all, @here and @you",
            "mail ann@example.com, see @acme.io",
        ] {
            assert_eq!(said(quiet), Vec::<String>::new(), "{quiet}");
        }
    }

    /// bot-package-name-is-not-a-handoff: a package in a bot's reply names no teammate.
    #[test]
    fn a_package_name_in_a_reply_is_not_an_unknown_name() {
        let names = ["Growth", "Security"];
        assert_eq!(handoff_mentions("npm i @types/node @angular-devkit/core@17.1", &names), HandoffMentions::default());
        // Next to a real hand-off and a real wrong name, which keep theirs
        let m = handoff_mentions("@Growth, add @types/node and ask @nobody", &names);
        assert_eq!((m.targets, m.unknown), (vec![0], vec!["nobody".to_string()]));
    }

    /// Guards, the same before and after bot-package-name-is-not-a-handoff: the slash changes
    /// neither who gets work nor a wrong name's line.
    #[test]
    fn names_next_to_a_slash_hand_on_and_wrong_ones_are_said() {
        let names = ["Growth", "Security"];
        let read = |text: &str| {
            let m = handoff_mentions(text, &names);
            assert_eq!(m.in_code_block, Vec::<usize>::new(), "{text}");
            (m.targets, m.unknown.join(" "))
        };
        assert_eq!(read("ask @nobody"), (vec![], "nobody".into()));
        assert_eq!(read("@Growth/@Security, please"), (vec![0, 1], String::new()));
        assert_eq!(read("@nobody/@Growth"), (vec![0], "nobody".into()));
        assert_eq!(read("@Growth/notes"), (vec![0], String::new()));
        assert_eq!(read("@everyone/x"), (vec![0, 1], String::new()));
        assert_eq!(read("@all/x"), (vec![0, 1], String::new()));
        assert_eq!(read("@types/node for @types"), (vec![], "types".into()), "named once as a teammate too");
        assert_eq!(read("@types/node, and @types can you look?"), (vec![], "types".into()));
        assert_eq!(read("`@types/node` and ```\nnpm i @types/node\n```"), (vec![], String::new()));
    }

    #[test]
    fn test_parse_mentions_with_custom_lookup() {
        let input = "Hey @customteam and @special-kwant";
        let mentions = parse_mentions_with_lookup(input, |tag| match tag {
            "customteam" => Some(true),
            "special-kwant" => Some(false),
            _ => None,
        });
        assert_eq!(mentions.len(), 2);
        assert!(mentions[0].is_team());
        assert!(mentions[1].is_kwant());
    }

    /// The live kwant, 2026-10-25: "manage @mr.absurdia tiktok channel" posted "Not sent to mr".
    #[test]
    fn a_dotted_handle_is_not_a_mention() {
        let names = ["Community", "Analyst", "mr"];
        let m = handoff_mentions("manage @mr.absurdia tiktok channel", &names);
        assert_eq!(m, HandoffMentions::default(), "neither a target nor an unknown name to report");
        let m = handoff_mentions("@Analyst, look at @some.brand_2.official and @acme.io", &names);
        assert_eq!((m.targets, m.unknown), (vec![1], vec![]));
        // A mention ending a sentence still counts, and so does one before "..."
        assert_eq!(handoff_targets("Over to @Analyst. Thanks!", &names), vec![1]);
        assert_eq!(handoff_targets("Over to @Analyst.", &names), vec![1]);
        assert_eq!(handoff_targets("@Community... then @Analyst", &names), vec![0, 1]);
        assert!(parse_mentions("follow @mr.absurdia on TikTok").is_empty());
    }

    /// QA on 0.6.4 (2026-11-02): the Concierge linked a TikTok video and got "Not sent to
    /// munichspots: no teammate has that name here". A handle in a link names an account, not a bot.
    #[test]
    fn a_handle_in_a_link_is_not_a_mention() {
        let names = ["Community", "Analyst", "Growth", "Security"];
        let reply = "Try https://www.tiktok.com/@munichspots/video/7273068214848982304 and @Analyst, check it";
        let m = handoff_mentions(reply, &names);
        assert_eq!((m.targets, m.unknown), (vec![1], vec![]));
        let m = handoff_mentions("See tiktok.com/@munichspots, (https://medium.com/@awriter) and @Community", &names);
        assert_eq!((m.targets, m.unknown), (vec![0], vec![]));
        let m = handoff_mentions("[@munichspots](https://www.tiktok.com/@munichspots) for @Analyst", &names);
        assert_eq!((m.targets, m.unknown), (vec![1], vec![]));
        assert!(parse_mentions("https://www.tiktok.com/@munichspots/video/7273068214848982304").is_empty());
        // Mentions next to a slash, or in brackets that aren't a link, still count
        assert_eq!(handoff_targets("@Growth/@Security, please", &names), vec![2, 3]);
        assert_eq!(handoff_targets("[@Analyst] and/or @Community", &names), vec![1, 0]);
    }

    /// QA on 0.6.4 (M1-2): a reply named the account the person linked as plain "@munichspots".
    #[test]
    fn a_linked_account_is_found_by_its_handle() {
        let link = "Like https://www.tiktok.com/@munichspots/video/7273068214848982304?";
        assert!(links_handle(link, "munichspots") && links_handle(link, "MunichSpots"));
        assert!(links_handle("by [@munichspots](https://www.tiktok.com/@munichspots)", "munichspots"));
        assert!(!links_handle(link, "munich") && !links_handle(link, "munichspots2"));
        // Plain mentions don't link an account
        assert!(!links_handle("Ask @munichspots, or @Analyst", "munichspots"));
    }

    /// Oleks's screenshot (2026-10-24): "Handing off now: @Social revise …, @Writer draft Pillar 1 …"
    /// asks; "As @SEO found, …" only credits.
    #[test]
    fn credit_only_mentions_ask_nothing_new() {
        let handoff = "Handing off now: @Social revise the hooks, @Writer draft Pillar 1, @SEO write the brief.";
        for n in ["Social", "Writer", "SEO"] {
            assert!(!only_credited(handoff, n), "{n} is asked");
        }
        assert!(only_credited("As @SEO found, the keyword is taken. Thanks to @Writer the draft is done.", "SEO"));
        assert!(only_credited("As @SEO found, the keyword is taken. Thanks to @Writer the draft is done.", "Writer"));
        assert!(only_credited("@Social suggested three hooks; I picked the second.", "social"));
        // One real ask among credits is an ask
        assert!(!only_credited("As @SEO found, the keyword is taken. @SEO, pick another one.", "SEO"));
        assert!(!only_credited("@Writer, thanks! Now tighten Pillar 2.", "Writer"));
        assert!(!only_credited("no mention here", "Writer"));
        assert!(!only_credited("@Writers found it", "Writer"), "another name");
    }

    /// accented-name-reaches-its-bot: which characters a typed name has, for the app's copy of the rule
    /// too (tests/fixtures/typed_names.json).
    #[test]
    fn typed_names_follow_the_shared_table() {
        let table: serde_json::Value = serde_json::from_str(include_str!("../../tests/fixtures/typed_names.json")).unwrap();
        for case in table["cases"].as_array().unwrap() {
            let text = case["text"].as_str().unwrap();
            let want: Vec<&str> = case["names"].as_array().unwrap().iter().map(|n| n.as_str().unwrap()).collect();
            let read = parse_mentions(text);
            assert_eq!(read.iter().map(|m| m.name()).collect::<Vec<_>>(), want, "{text:?}");
        }
    }

    /// accented-name-reaches-its-bot: a name typed with its accents was read up to the first one
    /// (`@José` as `@Jos`).
    #[test]
    fn a_name_typed_with_its_accents_finds_its_bot() {
        let names = ["Growth", "José", "Zoë", "Søren & Co"];
        for (text, bot) in [
            ("@José can you look?", 1),
            ("@JOSÉ can you look?", 1),
            ("@Jose\u{301} can you look?", 1),
            ("(@josé)", 1),
            ("ask `@José.` please", 1),
            ("over to @Zoë.", 2),
            ("@SørenCo, please", 3),
        ] {
            let m = handoff_mentions(text, &names);
            assert_eq!((m.targets, m.unknown), (vec![bot], vec![]), "{text:?}");
        }
        // The bot's own name may be stored with the accent as a second character
        assert_eq!(handoff_targets("@José", &["Jose\u{301}"]), vec![0]);
        assert!(links_handle("see https://x.com/@josé/status", "José") && !links_handle("https://x.com/@josé", "Jos"));
        assert!(only_credited("As @SørenCo found, it's fine.", "Søren & Co"));
    }

    #[test]
    fn a_name_that_differs_by_its_accented_letter_is_another_bot() {
        let names = ["Jos", "José"];
        assert_eq!(handoff_targets("@José can you look?", &names), vec![1]);
        assert_eq!(handoff_targets("@Jose can you look?", &names), vec![1]);
        assert_eq!(handoff_targets("@Jos can you look?", &names), vec![0]);
        // A letter of its own isn't dropped to make a name fit
        let m = handoff_mentions("@Øla can you look?", &["La"]);
        assert_eq!((m.targets, m.unknown), (vec![], vec!["Øla".to_string()]));
    }

    /// team-names-with-accents: two bots from before names-and-handles that answer to one handle. The
    /// message went to whichever was first in the list.
    #[test]
    fn of_two_bots_a_name_finds_the_one_written_so() {
        for (names, zoe, zoe_with_dots) in [(["Zoe", "Zoë"], 0, 1), (["Zoë", "Zoe"], 1, 0)] {
            for (tag, bot) in [
                ("@Zoë", zoe_with_dots),
                ("@ZOË", zoe_with_dots),
                ("@Zoe\u{308}", zoe_with_dots),
                ("`@Zoë`", zoe_with_dots),
                ("@Zoe", zoe),
                ("@zoe", zoe),
            ] {
                assert_eq!(handoff_targets(&format!("ask {tag} please"), &names), vec![bot], "{tag:?} in {names:?}");
            }
        }
        // In the same case before in another one
        assert_eq!(handoff_targets("@ShopHelper", &["Shop helper", "ShopHelper"]), vec![1]);
    }

    /// Guard, the same before and after team-names-with-accents: with no name written like the tag, the
    /// first bot that answers to it gets the message.
    #[test]
    fn a_name_nobody_has_exactly_still_finds_the_first_that_answers_to_it() {
        assert_eq!(handoff_targets("@Zoé", &["Ann", "Zoë", "Zoe"]), vec![1]);
        assert_eq!(handoff_targets("@Zoe", &["Ann", "Zoë"]), vec![1]);
        assert_eq!(handoff_targets("@Zoë", &["Ann", "Zoe"]), vec![1]);
        assert_eq!(handoff_targets("@shophelper", &["Shop helper", "ShopHelper"]), vec![0]);
    }

    #[test]
    fn a_wrong_name_with_accents_is_said_whole_and_once() {
        let m = handoff_mentions("@Renée or @RENÉE or @Rene\u{301}e", &["Growth"]);
        assert_eq!((m.targets, m.unknown), (vec![], vec!["Renée".to_string()]));
        assert_eq!(unknown_names("ask @Łukasz and josé@localhost", |_| false), ["Łukasz"]);
    }

    /// Guards, the same before and after accented-name-reaches-its-bot.
    #[test]
    fn other_scripts_still_end_a_name_and_plain_names_read_as_before() {
        let names = ["Growth", "Shop helper", "Søren", "José"];
        for (text, bot) in [
            ("@Growthさんお願いします", 0),
            ("お願い@Growth", 0),
            ("@Growth님 부탁해요", 0),
            ("请@Growth看一下", 0),
            ("@Growth×2", 0),
            ("@Growth.À toi", 0),
            ("@Sren please", 2),
            ("@Jose please", 3),
        ] {
            let m = handoff_mentions(text, &names);
            assert_eq!((m.targets, m.unknown), (vec![bot], vec![]), "{text:?}");
        }
        assert_eq!(handoff_mentions("@shop-helper", &names).unknown, ["shop-helper"]);
        // No Latin letter after the @: no mention, and an accent alone is no name
        for quiet in ["@Аня привет", "@\u{301} hi", "mail ann@example.com", "hi @you"] {
            assert_eq!(handoff_mentions(quiet, &names), HandoffMentions::default(), "{quiet:?}");
        }
    }
}
