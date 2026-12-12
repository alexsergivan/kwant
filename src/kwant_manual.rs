//! The kwant manual (kwant-help, kg2): what kwant can do and where it is in the app, built into
//! the binary by build.rs (`build_manual.rs`) from the docs pages, the features registry
//! (`docs/manual/features.json`) and What's new. [`search`] answers a question from it with a
//! plain local score (word matches on title, keywords, path and text; no model, no network), and
//! says nothing was found below [`FOUND_AT`] rather than guess. `server::kwant_help` is the tool.
//!
//! Std only on purpose: it is the part with the rules, and it can be tested without the server.

/// One manual entry. `kind`: setting, howto, kit or tool (the registry), docs (a docs page or one
/// of its sections), whatsnew (one version), whatsnew_item (one highlight) or changelog (one
/// released version's CHANGELOG.md section).
#[derive(Debug)]
pub struct Entry {
    pub id: &'static str,
    pub kind: &'static str,
    pub title: &'static str,
    /// The docs page (or What's new version) a section belongs to; empty for the registry.
    pub page: &'static str,
    /// The answer: at most 50 words.
    pub summary: &'static str,
    /// More words to match on (a docs section's text); returned only by "tell me more".
    pub text: &'static str,
    /// The real UI labels to reach it, e.g. Settings › All spaces › Bots on their own › Pocket apps.
    pub path: &'static [&'static str],
    pub url: &'static str,
    /// The frontend's Settings address (`settings/app/bots`), for Show me.
    pub screen_id: Option<&'static str>,
    /// The row's id on that screen (`pocket-apps`), for Show me.
    pub control_id: Option<&'static str>,
    pub keywords: &'static [&'static str],
    /// The always-on tools this entry explains.
    pub tools: &'static [&'static str],
    /// The pocket kit this entry explains.
    pub kit: Option<&'static str>,
    /// For What's new and the changelog: the version it is about.
    pub version: Option<&'static str>,
    /// For the changelog: the release date.
    pub date: Option<&'static str>,
    /// Screens this entry is about besides `screen_id` (`chat/channel`, `inbox`, `settings/*`).
    pub screens: &'static [&'static str],
    /// For the changelog: (Added | Changed | Fixed, line).
    pub notes: &'static [(&'static str, &'static str)],
}

include!(concat!(env!("OUT_DIR"), "/kwant_manual.rs"));

/// The version of kwant this manual describes.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
/// The lowest score an answer needs (see [`score`]): about every word of the question has to be
/// in the entry's title, keywords or path, or most of them plus the rest in its text.
pub const FOUND_AT: f32 = 0.75;
/// The lowest score of a `maybe` entry: near enough for the bot to judge, never answered as found.
pub const MAYBE_AT: f32 = 0.4;
/// The most entries one answer offers (`matches` or `maybe`).
pub const MAX_MATCHES: usize = 3;
/// The most versions one answer lists; the rest are counted in `more`.
pub const MAX_VERSIONS: usize = 10;
/// What being on an entry's screen adds to its score.
pub const SCREEN_BOOST: f32 = 0.25;
/// The most words of an answer.
pub const ANSWER_WORDS: usize = 50;

/// Words that say nothing about which part of kwant is meant.
const STOP: &[&str] = &[
    "a", "an", "the", "how", "do", "does", "did", "i", "i'm", "im", "can", "could", "would", "should", "will", "my", "me", "we", "our", "you",
    "your", "it", "its", "is", "are", "was", "be", "to", "of", "in", "for", "with", "from", "about", "at", "by", "this", "that", "these", "those",
    "what", "whats", "where", "which", "who", "when", "why", "there", "here", "please", "want", "need", "way", "get", "kwant", "kwnt", "and", "or",
    "into", "up", "some", "any", "just", "also", "so", "if", "then", "than", "one", "is", "am", "has", "have", "tell", "show", "help", "find",
    "possible", "s", "let", "able", "not", "don't", "dont", "doesn't", "isn't", "much", "many", "really", "only", "own",
];

/// Words that mean the same thing to a person asking about kwant. Each group is here for a
/// question in tests/kwant_help_eval.tsv, and none names a feature kwant doesn't have.
const SYNONYMS: &[&[&str]] = &[
    &["delete", "remove", "erase"],                 // How do I delete a bot? (Delete bot)
    &["model", "engine"],                           // How do I change its model? (Models & routing: Engines)
    &["make", "create", "build", "set"],            // Set up a team for my bakery / create a new bot
    &["email", "mail", "gmail", "inbox"],           // Can bots read my email? (Gmail tile: Read mail)
    &["voice", "talk", "speak", "dictate", "dictation", "microphone", "mic"], // Can I talk to my bots by voice?
    &["channel", "room"],                           // a channel is what other apps call a room
    &["update", "upgrade"],                         // How do I update kwant?
    &["cost", "price", "free", "pricing"],          // How much does kwant cost? (Is kwant free?)
    &["fix", "bug"],                                // What did the last update fix?
    &["stuck", "frozen", "hang", "blocked"],        // My bot is stuck
    &["answer", "reply", "respond"],                // Why is my bot not answering?
    &["schedule", "routine", "recurring"],          // How do I schedule work?
    &["hide", "unpin"],                             // How do I hide Pip?
    &["clear", "dismiss"],                          // How do I clear it? (Inbox)
    &["task", "mission"],                           // How do I add a task? (Mission board)
    &["document", "doc", "file"],                   // How do I give it a document?
    &["member", "teammate"],                        // How do I add a member?
    &["lead", "leader"],                            // Who is the lead?
    &["backup", "export"],                          // How do I back up my data?
];

/// Lower-case words of `s` (a version like `0.10.1` or `v0.10.1` stays one word, without the `v`),
/// `'s` dropped, not stemmed.
fn raw_words(s: &str) -> Vec<String> {
    let lower = s.to_lowercase().replace(['’', '‘'], "'");
    lower
        .split(|c: char| !(c.is_alphanumeric() || c == '.' || c == '\''))
        .map(|w| w.trim_matches(|c| c == '.' || c == '\''))
        .map(|w| w.strip_suffix("'s").unwrap_or(w))
        // "v0.10.5" (as tags and release notes write it) is the version 0.10.5
        .map(|w| w.strip_prefix('v').filter(|rest| is_version(rest)).unwrap_or(w))
        .filter(|w| !w.is_empty())
        .map(str::to_string)
        .collect()
}

/// Lower-case, stemmed words of `s` (a version like `0.10.1` stays one word).
pub fn words(s: &str) -> Vec<String> {
    raw_words(s).iter().map(|w| stem(w)).collect()
}

/// A word's stem, the same for the question and the manual: plural `s`/`es`/`ies`, `-ing`, `-ed`
/// and a final `e` dropped (make, makes, making -> mak; pause, paused -> paus).
pub fn stem(w: &str) -> String {
    if !w.is_ascii() || w.chars().any(|c| c.is_ascii_digit()) {
        return w.to_string();
    }
    let mut s = w.to_string();
    if s.len() > 4 && s.ends_with("ies") {
        s.truncate(s.len() - 3);
        s.push('y');
    } else if s.len() > 4 && ["ches", "shes", "xes", "sses", "zes"].iter().any(|x| s.ends_with(x)) {
        s.truncate(s.len() - 2);
    } else if s.len() > 3 && s.ends_with('s') && !s.ends_with("ss") && !s.ends_with("us") && !s.ends_with("is") {
        s.truncate(s.len() - 1);
    }
    let mut cut = false;
    if s.len() >= 6 && s.ends_with("ing") {
        s.truncate(s.len() - 3);
        cut = true;
    } else if s.len() >= 5 && s.ends_with("ed") && !s.ends_with("eed") {
        s.truncate(s.len() - 2);
        cut = true;
    }
    let b = s.as_bytes();
    // stopped -> stop, pinned -> pin; never add, call, pass, buzz or set(t)
    if cut && b.len() >= 3 && b[b.len() - 1] == b[b.len() - 2] && !b"aeioulszdt".contains(&b[b.len() - 1]) {
        s.pop();
    }
    if s.len() > 3 && s.ends_with('e') && !s.ends_with("ee") {
        s.pop();
    }
    s
}

/// The words of a question that can pick an entry.
pub fn content_words(question: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for raw in raw_words(question) {
        let w = stem(&raw);
        if !STOP.contains(&raw.as_str()) && !STOP.contains(&w.as_str()) && !out.contains(&w) {
            out.push(w);
        }
    }
    out
}

fn is_version(w: &str) -> bool {
    w.contains('.') && w.split('.').all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()))
}

/// The other stems that mean what stem `w` means ([`SYNONYMS`]).
fn synonyms(w: &str) -> &'static [String] {
    static TABLE: std::sync::OnceLock<std::collections::HashMap<String, Vec<String>>> = std::sync::OnceLock::new();
    let table = TABLE.get_or_init(|| {
        let mut t: std::collections::HashMap<String, Vec<String>> = std::collections::HashMap::new();
        for group in SYNONYMS {
            let stems: Vec<String> = group.iter().map(|g| stem(g)).collect();
            for a in &stems {
                let others = t.entry(a.clone()).or_default();
                for b in &stems {
                    if b != a && !others.contains(b) {
                        others.push(b.clone());
                    }
                }
            }
        }
        t
    });
    table.get(w).map_or(&[], |v| v.as_slice())
}

struct Index {
    strong: Vec<std::collections::HashSet<String>>,
    weak: Vec<std::collections::HashSet<String>>,
    phrases: Vec<Vec<Vec<String>>>,
}

fn index() -> &'static Index {
    static INDEX: std::sync::OnceLock<Index> = std::sync::OnceLock::new();
    INDEX.get_or_init(|| {
        let mut idx = Index { strong: Vec::new(), weak: Vec::new(), phrases: Vec::new() };
        for e in MANUAL {
            let mut strong: std::collections::HashSet<String> = words(e.title).into_iter().collect();
            for k in e.keywords.iter().chain(e.path.iter()) {
                strong.extend(words(k));
            }
            for t in e.tools {
                strong.extend(words(&t.replace('_', " ")));
            }
            if let Some(v) = e.version {
                strong.insert(v.to_string());
            }
            // A docs section's own title is often generic ("Turn it on"): its page names the feature.
            if e.kind == "docs" {
                strong.extend(words(e.page));
            }
            let mut weak: std::collections::HashSet<String> = words(e.summary).into_iter().collect();
            weak.extend(words(e.text));
            weak.extend(words(e.page));
            idx.strong.push(strong);
            idx.weak.push(weak);
            idx.phrases.push(e.keywords.iter().map(|k| content_words(k)).filter(|p| p.len() >= 2).collect());
        }
        idx
    })
}

/// How well entry `i` answers the question's content words `q`: each word counts 1 when it is in
/// the title, keywords, path or tool names (0.85 for a synonym), 0.4 when only in the summary or
/// text (0.3 for a synonym), 0 otherwise, averaged over the words; a keyword phrase whose every
/// word is asked adds 0.25. A version in the question must be the entry's own version or the
/// entry doesn't count. Returns (score, words found in the strong fields).
fn score(i: usize, q: &[String]) -> (f32, usize) {
    let idx = index();
    let e = &MANUAL[i];
    if q.is_empty() {
        return (0.0, 0);
    }
    let mut sum = 0.0;
    let mut strong = 0;
    for w in q {
        if is_version(w) && e.version.is_some_and(|v| v != w) {
            return (0.0, 0);
        }
        let syn = synonyms(w);
        if idx.strong[i].contains(w) {
            sum += 1.0;
            strong += 1;
        } else if syn.iter().any(|s| idx.strong[i].contains(s)) {
            sum += 0.85;
            strong += 1;
        } else if idx.weak[i].contains(w) {
            sum += 0.4;
        } else if syn.iter().any(|s| idx.weak[i].contains(s)) {
            sum += 0.3;
        }
    }
    let mut s = sum / q.len() as f32;
    if idx.phrases[i].iter().any(|p| p.iter().all(|w| q.contains(w) || synonyms(w).iter().any(|s| q.contains(s)))) {
        s += 0.25;
    }
    (s, strong)
}

/// The registry first, then What's new, docs, highlights and the changelog: on a tie the entry
/// made for answering wins.
fn rank(kind: &str) -> u8 {
    match kind {
        "setting" | "howto" | "kit" | "tool" => 0,
        "whatsnew" => 1,
        "docs" => 2,
        "whatsnew_item" => 3,
        _ => 4,
    }
}

/// Words that point at what's on screen ("Who answers here?", "How do I clear it?").
const DEICTIC: &[&str] = &["here", "this", "it", "its", "it's", "these"];

/// The screen the person is looking at: a manual screen id (`settings/app/bots`, `chat/bot`,
/// `inbox`) and its real UI labels.
#[derive(Debug, Clone, Default)]
pub struct Screen {
    pub id: String,
    pub path: Vec<String>,
}

/// Whether entry `e` is about `screen`: its screen_id or one of its screens is the screen's id
/// (`settings/*` covers every Settings screen), or its path starts with the screen's path.
pub fn on_screen(e: &Entry, screen: &Screen) -> bool {
    let id = screen.id.as_str();
    if id.is_empty() {
        return false;
    }
    e.screen_id == Some(id)
        || e.screens.iter().any(|s| *s == id || s.strip_suffix('*').is_some_and(|p| id.starts_with(p)))
        || (!screen.path.is_empty() && e.path.len() >= screen.path.len() && e.path.iter().zip(&screen.path).all(|(a, b)| a == b))
}

/// [`search`]'s answer: the best entry when it clears [`FOUND_AT`], else the closest one (if any
/// entry shares a word with the question).
#[derive(Debug)]
pub enum Hit {
    Found(&'static Entry),
    NotFound { closest: Option<&'static Entry> },
}

/// A "what's new" question's versions: changelog entries, newest first.
#[derive(Debug)]
pub struct Versions {
    /// At most [`MAX_VERSIONS`] changelog entries, newest first.
    pub list: Vec<&'static Entry>,
    /// Versions in the range left out of `list`.
    pub more: usize,
    /// The question asks what was fixed: every Fixed line goes with each version.
    pub fixes: bool,
    /// One version asked about: its What's new entry when it has one (the answer as before).
    pub single: Option<&'static Entry>,
}

/// [`find`]'s answer.
#[derive(Debug)]
pub enum Answer {
    /// Up to [`MAX_MATCHES`] entries, best first; the best cleared [`FOUND_AT`].
    Found(Vec<&'static Entry>),
    /// A "what's new" question about versions this manual has.
    Versions(Versions),
    /// Nothing cleared [`FOUND_AT`]: up to [`MAX_MATCHES`] entries at [`MAYBE_AT`] or more for the
    /// bot to judge, and the closest entry sharing a word (or none, e.g. for a version this manual
    /// doesn't have).
    NotFound { maybe: Vec<&'static Entry>, closest: Option<&'static Entry> },
}

/// The best entry for `question`. "What's new" with no version means this build's version.
pub fn search(question: &str) -> Hit {
    search_where(question, |_| true)
}

/// [`search`] over only the entries `keep` allows: a skipped entry is neither the answer nor the
/// closest one (kwant_help skips a pocket kit this build doesn't register).
pub fn search_where(question: &str, keep: impl Fn(&Entry) -> bool) -> Hit {
    match find(question, None, keep) {
        Answer::Found(m) => Hit::Found(m[0]),
        Answer::Versions(v) => Hit::Found(v.single.unwrap_or(v.list[0])),
        Answer::NotFound { closest, .. } => Hit::NotFound { closest },
    }
}

/// The answer for `question` asked on `screen` (or nowhere), over the entries `keep` allows.
pub fn find(question: &str, screen: Option<&Screen>, keep: impl Fn(&Entry) -> bool) -> Answer {
    let lower = question.to_lowercase().replace(['’', '‘'], "'");
    match version_question(&lower) {
        VersionAsk::No => {}
        VersionAsk::Missing => return Answer::NotFound { maybe: Vec::new(), closest: None },
        VersionAsk::Versions(v) => return Answer::Versions(v),
        VersionAsk::Which(q) => {
            // "Which version added Split costs?": only highlights and release notes say when
            let ranked = ranked(&q, None, false, |e| (e.kind == "whatsnew_item" || e.kind == "changelog") && keep(e));
            if ranked.first().is_some_and(|&(s, strong, _)| s >= FOUND_AT && strong >= 1) {
                return Answer::Found(ranked.iter().take(MAX_MATCHES).filter(|r| r.0 >= MAYBE_AT).map(|r| &MANUAL[r.2]).collect());
            }
        }
    }
    // a question that is one of an entry's keywords word for word ("What can kwant do?")
    let plain = lower.trim().trim_end_matches(['?', '.', '!']).trim();
    let exact = MANUAL.iter().find(|e| keep(e) && !plain.is_empty() && e.keywords.iter().any(|k| k.eq_ignore_ascii_case(plain)));
    let q = content_words(question);
    let pointing = screen.is_some() && raw_words(&lower).iter().any(|w| DEICTIC.contains(&w.as_str()));
    let mut ranked = ranked(&q, screen, pointing, &keep);
    if let Some(e) = exact {
        ranked.retain(|r| MANUAL[r.2].id != e.id);
        let i = MANUAL.iter().position(|m| m.id == e.id).unwrap();
        ranked.insert(0, (1.0, 1, i));
    }
    let near: Vec<&'static Entry> = ranked.iter().filter(|r| r.0 >= MAYBE_AT && r.1 >= 1).take(MAX_MATCHES).map(|r| &MANUAL[r.2]).collect();
    match ranked.first() {
        Some(&(s, strong, _)) if s >= FOUND_AT && strong >= 1 => Answer::Found(near),
        Some(&(_, _, i)) => Answer::NotFound { maybe: near, closest: Some(&MANUAL[i]) },
        None => Answer::NotFound { maybe: Vec::new(), closest: None },
    }
}

/// Every entry `keep` allows that shares a word with `q`, best first: (score, strong words, index).
/// On `screen`, the screen's entries gain [`SCREEN_BOOST`] once most of the question's words are
/// strong words of theirs. Two
/// entries with the same title count once.
fn ranked(q: &[String], screen: Option<&Screen>, pointing: bool, keep: impl Fn(&Entry) -> bool) -> Vec<(f32, usize, usize)> {
    let mut all: Vec<(f32, usize, usize)> = Vec::new();
    for (i, e) in MANUAL.iter().enumerate() {
        if !keep(e) {
            continue;
        }
        let here = screen.is_some_and(|sc| on_screen(e, sc));
        let (mut s, mut strong) = score(i, q);
        if pointing {
            // "here", "this", "it": the screen is one more word of the question, and only its entries have it
            let n = q.len() as f32;
            s = (s * n + if here { 1.0 } else { 0.0 }) / (n + 1.0);
            strong += usize::from(here);
        }
        if s <= 0.0 {
            continue;
        }
        // the screen lifts its entries once they match most of the question: "dark mode" on a
        // screen with a Work-ahead mode is still not found
        let n = q.len() + usize::from(pointing);
        if here && strong >= 1 && strong * 2 > n {
            s += SCREEN_BOOST;
        }
        all.push((s, strong, i));
    }
    all.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal).then(rank(MANUAL[a.2].kind).cmp(&rank(MANUAL[b.2].kind))).then(a.2.cmp(&b.2)));
    let mut seen = std::collections::HashSet::new();
    all.retain(|r| seen.insert(MANUAL[r.2].title));
    all
}

// ── Versions ──────────────────────────────────────────────────────────────────────────────

enum VersionAsk {
    /// Not a question about versions.
    No,
    /// About a version this manual doesn't have (newer than this build, or a typo).
    Missing,
    Versions(Versions),
    /// "Which version added …": the question's other content words.
    Which(Vec<String>),
}

fn version_key(v: &str) -> Vec<u32> {
    v.split('.').map(|p| p.parse::<u32>().unwrap_or(0)).collect()
}

/// The changelog's versions, newest first.
fn changelog_versions() -> &'static [&'static Entry] {
    static LIST: std::sync::OnceLock<Vec<&'static Entry>> = std::sync::OnceLock::new();
    LIST.get_or_init(|| {
        // through this build: a newer section (a release being cut) isn't this kwant's
        let this = version_key(VERSION);
        let mut v: Vec<&'static Entry> = MANUAL.iter().filter(|e| e.kind == "changelog" && e.version.is_some_and(|v| version_key(v) <= this)).collect();
        v.sort_by_key(|e| std::cmp::Reverse(version_key(e.version.unwrap())));
        v
    })
}

/// The version What's new means with no version named: this build's, else the newest one.
fn this_version() -> &'static str {
    if MANUAL.iter().any(|e| e.version == Some(VERSION)) {
        VERSION
    } else {
        latest_version().unwrap_or(VERSION)
    }
}

/// Phrases that ask what a release brought.
const NEWS: &[&str] = &[
    "what's new", "whats new", "what is new", "what's is new", "whats is new", "what are new", "what changed", "what has changed", "what's changed",
    "whats changed", "what have changed", "what was changed", "what's different", "release notes", "release note", "changelog", "change log",
    "changes in", "changes since", "new in", "new since", "new features", "latest update", "latest version", "latest release", "last update",
    "last version", "last release", "recent update", "recent version", "recent release", "newest update", "newest version", "newest release",
];
/// Words for "the last N releases".
const RELEASES: &[&str] = &["version", "versions", "update", "updates", "release", "releases"];

fn number_word(w: &str) -> Option<usize> {
    let n = match w {
        "two" | "couple" => 2,
        "three" | "few" => 3,
        "four" => 4,
        "five" | "several" => 5,
        "six" => 6,
        "seven" => 7,
        "eight" => 8,
        "nine" => 9,
        "ten" => 10,
        _ => w.parse::<usize>().ok()?,
    };
    Some(n)
}

fn version_question(lower: &str) -> VersionAsk {
    let raw = raw_words(lower);
    let has = |w: &str| raw.iter().any(|r| r == w);
    let named: Vec<(usize, &str)> = raw.iter().enumerate().filter(|(_, w)| is_version(w)).map(|(i, w)| (i, w.as_str())).collect();
    let fixes = raw.iter().any(|w| ["fix", "fixed", "fixes", "bug", "bugs", "bugfix", "bugfixes"].contains(&w.as_str()));
    // "what was added in 0.10.3", "what did 0.10.5 add": an add word counts only next to a named
    // version (NEWS itself stays strict for questions with no version)
    let added = !named.is_empty() && raw.iter().any(|w| ["add", "added", "adds", "brought", "bring", "brings"].contains(&w.as_str()));
    let news = NEWS.iter().any(|p| lower.contains(p)) || added || (fixes && (has("update") || has("release") || has("version") || !named.is_empty()));
    // "between 0.10.3 and now": the named version and everything newer
    let open_ended = has("now") || has("today");
    // "the last 3 versions", "the last few updates", "recent updates"
    let mut last_n: Option<usize> = None;
    for (i, w) in raw.iter().enumerate() {
        if ["last", "latest", "recent", "past", "newest"].contains(&w.as_str()) {
            let next = raw.get(i + 1).map(String::as_str).unwrap_or("");
            let after = raw.get(i + 2).map(String::as_str).unwrap_or("");
            if let Some(n) = number_word(next).filter(|_| RELEASES.contains(&after)) {
                last_n = Some(n.clamp(1, 50));
            } else if RELEASES.contains(&next) {
                last_n = Some(if next.ends_with('s') { 3 } else { 1 });
            }
        }
    }
    let which = (lower.starts_with("when did ") || lower.starts_with("when was ") || lower.starts_with("when were "))
        && ["arrive", "come", "land", "ship", "launch", "appear", "added", "add", "introduced", "released", "start"].iter().any(|w| has(w))
        || ["which version", "what version", "which update", "which release", "in which version", "what release"].iter().any(|p| lower.contains(p));
    if which && named.is_empty() && !news {
        let skip = ["version", "update", "release", "arrive", "come", "land", "ship", "launch", "appear", "added", "add", "introduced", "released", "start", "brought", "bring"];
        let q: Vec<String> = content_words(lower).into_iter().filter(|w| !skip.iter().any(|s| stem(s) == *w)).collect();
        return if q.is_empty() { VersionAsk::No } else { VersionAsk::Which(q) };
    }
    if !news && last_n.is_none() && !(!named.is_empty() && (has("since") || has("after"))) {
        return VersionAsk::No;
    }
    let all = changelog_versions();
    if all.is_empty() {
        return VersionAsk::No;
    }
    let known = |v: &str| all.iter().any(|e| e.version == Some(v));
    if let Some((_, v)) = named.iter().find(|(_, v)| !known(v)) {
        // a version this manual doesn't describe: say so instead of guessing (What's new keeps its own entries)
        if !MANUAL.iter().any(|e| e.kind == "whatsnew" && e.version == Some(v)) {
            return VersionAsk::Missing;
        }
    }
    let key = |e: &&Entry| version_key(e.version.unwrap());
    let pick: Vec<&'static Entry> = if named.len() >= 2 {
        let (a, b) = (version_key(named[0].1), version_key(named[named.len() - 1].1));
        let (lo, hi) = if a <= b { (a, b) } else { (b, a) };
        all.iter().filter(|e| key(e) >= lo && key(e) <= hi).copied().collect()
    } else if let Some(&(i, v)) = named.first() {
        let before = if i > 0 { raw[i - 1].as_str() } else { "" };
        let k = version_key(v);
        match before {
            "since" | "after" => all.iter().filter(|e| key(e) > k).copied().collect(),
            "from" => all.iter().filter(|e| key(e) >= k).copied().collect(),
            _ if open_ended => all.iter().filter(|e| key(e) >= k).copied().collect(),
            _ => all.iter().filter(|e| key(e) == k).copied().collect(),
        }
    } else if let Some(n) = last_n {
        all.iter().take(n).copied().collect()
    } else {
        let v = this_version();
        all.iter().filter(|e| e.version == Some(v)).copied().collect()
    };
    let single_version = match (named.len(), last_n) {
        (1, _) if !has("since") && !has("after") && !has("from") && !open_ended => Some(named[0].1.to_string()),
        (0, None) => Some(this_version().to_string()),
        (0, Some(1)) => pick.first().and_then(|e| e.version).map(str::to_string),
        _ => None,
    };
    let single = single_version.as_deref().and_then(|v| MANUAL.iter().find(|e| e.kind == "whatsnew" && e.version == Some(v)));
    if pick.is_empty() {
        // "since 0.10.6" on 0.10.6: nothing newer in this manual
        return match single {
            Some(s) => VersionAsk::Versions(Versions { list: Vec::new(), more: 0, fixes, single: Some(s) }),
            None => VersionAsk::Missing,
        };
    }
    let more = pick.len().saturating_sub(MAX_VERSIONS);
    VersionAsk::Versions(Versions { list: pick.into_iter().take(MAX_VERSIONS).collect(), more, fixes, single })
}

fn latest_version() -> Option<&'static str> {
    MANUAL.iter().filter(|e| e.kind == "whatsnew").filter_map(|e| e.version).max_by_key(|v| version_key(v))
}

/// A changelog entry's headline and lines for the answer: (headline, highlights, fixed). The
/// highlights are its Added and Changed lines, at most 3; fixed is every Fixed line (at most 10)
/// when `fixes`, else empty.
pub fn release_notes(e: &Entry, fixes: bool) -> (&'static str, Vec<&'static str>, Vec<&'static str>) {
    let highlights = e.notes.iter().filter(|(k, _)| *k != "Fixed").map(|(_, l)| *l).take(3).collect();
    let fixed = if fixes { e.notes.iter().filter(|(k, _)| *k == "Fixed").map(|(_, l)| *l).take(10).collect() } else { Vec::new() };
    (e.summary, highlights, fixed)
}

/// The manual entry with id `id`, for "tell me more".
pub fn entry(id: &str) -> Option<&'static Entry> {
    MANUAL.iter().find(|e| e.id == id)
}

/// An entry's full text for "tell me more": its summary, then its text (release notes as lines),
/// at most `max` characters.
pub fn more_md(e: &Entry, max: usize) -> String {
    let mut out = e.summary.to_string();
    if !e.notes.is_empty() {
        for (k, l) in e.notes {
            out.push_str(&format!("\n- {k}: {l}"));
        }
    } else if !e.text.is_empty() && e.text != e.summary {
        out.push_str("\n\n");
        out.push_str(e.text);
    }
    if out.chars().count() <= max {
        return out;
    }
    let mut t: String = out.chars().take(max - 1).collect();
    if let Some(i) = t.rfind(' ') {
        t.truncate(i);
    }
    t + "…"
}

/// `summary` cut to [`ANSWER_WORDS`] words.
pub fn answer_md(e: &Entry) -> String {
    let words: Vec<&str> = e.summary.split_whitespace().collect();
    if words.len() <= ANSWER_WORDS {
        return words.join(" ");
    }
    format!("{}…", words[..ANSWER_WORDS].join(" "))
}

/// `s` starts with the ASCII `prefix`, ignoring case (byte-safe for any input).
fn starts_with_ascii(s: &str, prefix: &str) -> bool {
    s.len() >= prefix.len() && s.is_char_boundary(prefix.len()) && s[..prefix.len()].eq_ignore_ascii_case(prefix)
}

/// What the person asked about, for "I couldn't find “<thing>” in the kwant manual": the question
/// without a lead such as "how do I", a trailing "in kwant", quotes and its question mark, at most
/// 80 characters. Leads are tried in order and the first wins ("what's new in 9.9.9" stays whole).
pub fn thing(question: &str) -> String {
    let mut t = question.trim().trim_end_matches(['?', '.', '!']).trim().to_string();
    for lead in [
        "how do i ", "how can i ", "how do you ", "how do we ", "how to ", "can i ", "can you ", "can kwant ", "does kwant have ", "does kwant support ", "does kwant ",
        "is there a way to ", "is there an ", "is there a ", "where do i ", "where is ", "where can i ", "is it possible to ",
    ] {
        if starts_with_ascii(&t, lead) {
            t = t[lead.len()..].to_string();
            break;
        }
    }
    for tail in [" in kwant", " on kwant", " with kwant", " from kwant"] {
        let cut = t.len().wrapping_sub(tail.len());
        if t.len() > tail.len() && t.is_char_boundary(cut) && t[cut..].eq_ignore_ascii_case(tail) {
            t.truncate(cut);
            break;
        }
    }
    // the line puts the thing in “ ”, so quotes of its own would pair up wrongly (QA, Rigel)
    let mut t: String = t.chars().filter(|c| !matches!(c, '"' | '“' | '”')).collect::<String>().trim().to_string();
    if t.chars().count() > 80 {
        t = t.chars().take(79).collect::<String>() + "…";
    }
    t
}

/// The line a bot says when the manual has no answer (design.md A.7).
pub fn not_found_line(question: &str) -> String {
    format!("I couldn't find “{}” in the kwant {VERSION} manual, so I won't guess.", thing(question))
}

#[cfg(test)]
#[path = "kwant_manual_eval.rs"]
mod eval;

#[cfg(test)]
mod tests {
    use super::*;

    fn found(q: &str) -> &'static Entry {
        match search(q) {
            Hit::Found(e) => e,
            Hit::NotFound { closest } => panic!("{q:?}: not found (closest {:?})", closest.map(|e| e.id)),
        }
    }

    #[test]
    fn the_build_embeds_every_source() {
        let count = |k: &str| MANUAL.iter().filter(|e| e.kind == k).count();
        assert!(MANUAL.len() >= 300, "{} entries", MANUAL.len());
        assert!(count("setting") + count("howto") + count("kit") + count("tool") >= 30);
        // every docs page (27) and the Pocket apps page has its page entry
        let pages = MANUAL.iter().filter(|e| e.kind == "docs" && !e.url.contains('#')).count();
        assert!(pages >= 28, "{pages} docs pages");
        assert!(MANUAL.iter().any(|e| e.url == "https://kwant.si/pocket-apps#off"));
        assert!(count("whatsnew") >= 60, "{} versions", count("whatsnew"));
        assert!(MANUAL.iter().any(|e| e.kind == "whatsnew" && e.version == Some(VERSION)), "What's new for {VERSION}");
        for e in MANUAL {
            assert!(e.summary.split_whitespace().count() <= ANSWER_WORDS, "{}: summary over {ANSWER_WORDS} words", e.id);
            assert!(!e.title.is_empty() && e.url.starts_with("https://"), "{}", e.id);
            // a Windows (CRLF) checkout builds the same manual
            assert!(![e.title, e.page, e.summary, e.text, e.url].iter().any(|s| s.contains('\r')), "{}: carriage return", e.id);
            // no HTML tags or shot markers left (placeholders like `<server>` or `<pid>` in code samples are text)
            let tag = ["<p>", "<p class", "</", "<a href", "<code>", "<span", "<br>", "<br/", "<li>", "<em>", "<strong>", "{{"];
            assert!(!tag.iter().any(|t| e.summary.contains(t) || e.text.contains(t)), "{}: markup left in {:?}", e.id, e.summary);
        }
    }

    #[test]
    fn how_to_questions_find_the_right_place() {
        let fixtures: &[(&str, &str, &[&str])] = &[
            ("How do I turn on pocket apps?", "feature-pocket-apps-switch", &["Settings", "All spaces", "Bots on their own", "Pocket apps"]),
            ("turn off pocket apps", "feature-pocket-apps-switch", &["Settings", "All spaces", "Bots on their own", "Pocket apps"]),
            ("How do I add a Claude account?", "feature-accounts-add", &["Settings", "This space", "Apps & accounts", "AI accounts", "Add an account"]),
            ("How can I make a team?", "feature-team-make", &["Team chats", "New team"]),
            ("create a new bot", "feature-bot-make", &["Direct chats", "New bot"]),
            ("How do I schedule a routine every morning?", "feature-routine-make", &["Settings", "This space", "Routines", "New routine"]),
            ("connect Telegram", "feature-telegram-pair", &["Settings", "This space", "Apps & accounts", "Advanced", "Telegram"]),
            ("How do I add an MCP server?", "feature-mcp-add", &["Settings", "This space", "Apps & accounts", "Advanced"]),
            ("Where do I set the daily spending stop?", "feature-spend-stop", &["Settings", "All spaces", "Usage"]),
            ("how do I install kwant on my iPhone", "feature-phone-install", &["Settings", "All spaces", "General", "Use kwant on your phone"]),
            ("Can kwant run a Secret Santa?", "feature-kit-santa", &[]),
            // pocket-telegram: every kwant bot can explain it, and pairing your own Telegram stays its own entry
            ("Can my pocket app open in Telegram?", "feature-pocket-apps-telegram", &["Settings", "All spaces", "Bots on their own", "Pocket apps"]),
            ("send in telegram", "feature-pocket-apps-telegram", &["Settings", "All spaces", "Bots on their own", "Pocket apps"]),
            ("turn off open in telegram", "feature-pocket-apps-telegram", &["Settings", "All spaces", "Bots on their own", "Pocket apps"]),
        ];
        for (q, id, path) in fixtures {
            let e = found(q);
            assert_eq!(e.id, *id, "{q:?}");
            assert_eq!(e.path, *path, "{q:?}");
        }
        let e = found("How do I turn on pocket apps?");
        assert_eq!((e.screen_id, e.control_id), (Some("settings/app/bots"), Some("pocket-apps")));
    }

    #[test]
    fn whats_new_names_the_version() {
        let e = found("what's new in 0.10.1");
        assert_eq!((e.kind, e.version), ("whatsnew", Some("0.10.1")));
        assert_eq!(e.path, ["Settings", "All spaces", "General", "What’s new"]);
        let e = found("What’s new in 0.9.62?");
        assert_eq!(e.version, Some("0.9.62"));
        let e = found("what's new?");
        assert_eq!(e.kind, "whatsnew");
        assert!(e.version.is_some());
    }

    #[test]
    fn what_isnt_in_the_manual_is_not_found() {
        for q in ["How do I export to PDF?", "dark mode for the TV page", "Can I pay with Stripe?", "what's new in 9.9.9", "", "how do I"] {
            assert!(matches!(search(q), Hit::NotFound { .. }), "{q:?} found {:?}", search(q));
        }
        assert_eq!(not_found_line("How do I export to PDF?"), format!("I couldn't find “export to PDF” in the kwant {VERSION} manual, so I won't guess."));
        // copy-check fix 2: the person's words in quotes, leads and a trailing "kwant" dropped
        assert_eq!(thing("Does kwant have dark mode?"), "dark mode");
        assert_eq!(thing("Can you send SMS from kwant?"), "send SMS");
        assert_eq!(thing("Is there an \"undo\" button?"), "undo button");
        assert_eq!(thing("“dark mode”"), "dark mode");
        assert_eq!(thing("what's new in 9.9.9"), "what's new in 9.9.9");
        // untrusted input never panics: a Kelvin sign lowercases to an ASCII k of another length
        assert_eq!(thing("Can \u{212A}want export?"), "Can \u{212A}want export");
        assert_eq!(thing("x in \u{212A}want"), "x in \u{212A}want");
    }

    #[test]
    fn answers_stay_short() {
        for e in MANUAL {
            assert!(answer_md(e).split_whitespace().count() <= ANSWER_WORDS, "{}", e.id);
        }
        assert_eq!(thing(&"x".repeat(200)).chars().count(), 80);
    }

    #[test]
    fn words_and_stems() {
        assert_eq!(content_words("How do I turn on Pocket Apps?"), ["turn", "on", "pocket", "app"]);
        assert_eq!(content_words("what’s new in 0.10.1"), ["new", "0.10.1"]);
        assert!(is_version("0.10.1") && !is_version("e.g"));
        // -s, -es, -ies, -ing, -ed: the question's word meets the manual's
        for (w, st) in [("bots", "bot"), ("switches", "switch"), ("replies", "reply"), ("pausing", "paus"), ("paused", "paus"), ("pause", "paus"), ("pinned", "pin"), ("pinning", "pin")] {
            assert_eq!(stem(w), st, "{w}");
        }
        assert_eq!(stem("routines"), stem("routine"));
        assert_eq!(stem("answering"), stem("answer"));
        // short words and versions are left alone
        assert_eq!(stem("is"), "is");
        assert_eq!(stem("0.10.5"), "0.10.5");
        // "does", "this", "it" are never what a question is about
        assert_eq!(content_words("What does this do?"), Vec::<String>::new());
        // a synonym meets the manual's word, both ways
        assert!(synonyms(&stem("remove")).contains(&stem("delete")));
        assert!(synonyms(&stem("engine")).contains(&stem("model")));
        assert!(synonyms("bot").is_empty());
    }

    #[test]
    fn the_synonym_table_stays_small_and_points_at_real_words() {
        // a pair is a word and its group's first word: at most 40 (pip-smarter brief)
        let pairs: usize = SYNONYMS.iter().map(|g| g.len() - 1).sum();
        assert!(pairs <= 40, "{pairs} synonym pairs");
        // every group leads to words the manual has, and no word is in two groups
        let idx = index();
        let mut seen = std::collections::HashSet::new();
        for g in SYNONYMS {
            assert!(g.iter().any(|w| idx.strong.iter().chain(&idx.weak).any(|set| set.contains(&stem(w)))), "{g:?}: no word is in the manual");
            let stems: std::collections::HashSet<String> = g.iter().map(|w| stem(w)).collect();
            for w in stems {
                assert!(seen.insert(w.clone()), "{w} is in two synonym groups");
            }
        }
    }

    /// The eval (tests/kwant_help_eval.tsv): the app's own suggested questions with their screen,
    /// everyday questions, questions about what kwant lacks, and version questions.
    #[test]
    fn the_eval_questions_find_their_answers() {
        let lines = eval::run(include_str!("../tests/kwant_help_eval.tsv"));
        let misses: Vec<String> = lines.iter().filter(|l| !l.right).map(|l| format!("{}\t{}\t-> {} (want {})", l.group, l.question, l.got, l.expected)).collect();
        let report = misses.join("\n");
        let (chips, n) = eval::tally(&lines, "chips");
        assert_eq!((chips, n), (39, 39), "suggested questions:\n{report}");
        let (everyday, n) = eval::tally(&lines, "everyday");
        assert!(n == 50 && everyday >= 45, "everyday {everyday}/{n}:\n{report}");
        let (lacks, n) = eval::tally(&lines, "not-in-kwant");
        assert_eq!((lacks, n), (6, 6), "not in kwant:\n{report}");
        let (versions, n) = eval::tally(&lines, "versions");
        assert!(n >= 6 && versions == n, "versions {versions}/{n}:\n{report}");
    }

    #[test]
    fn the_changelog_is_in_the_manual() {
        let list = changelog_versions();
        assert!(list.len() >= 30, "{} changelog versions", list.len());
        assert!(list.iter().all(|e| version_key(e.version.unwrap()) <= version_key(VERSION)), "a version newer than this build");
        assert!(!MANUAL.iter().any(|e| e.kind == "changelog" && e.title.to_lowercase().contains("unreleased")));
        let e = MANUAL.iter().find(|e| e.id == "changelog-0.10.5").expect("0.10.5 release notes");
        assert_eq!((e.version, e.page), (Some("0.10.5"), "Changelog"));
        assert!(e.date.is_some_and(|d| d.len() == 10), "{:?}", e.date);
        assert!(e.url.starts_with("https://") && e.url.contains("changelog"), "{}", e.url);
        assert!(!e.summary.is_empty() && !e.notes.is_empty());
        for (k, line) in e.notes {
            assert!(["Added", "Changed", "Fixed"].contains(k), "{k}");
            assert!(line.split_whitespace().count() <= 25 && !line.is_empty(), "{line}");
        }
    }

    fn versions(q: &str) -> Versions {
        match find(q, None, |_| true) {
            Answer::Versions(v) => v,
            other => panic!("{q:?}: {other:?}"),
        }
    }

    fn listed(v: &Versions) -> Vec<&'static str> {
        v.list.iter().map(|e| e.version.unwrap()).collect()
    }

    #[test]
    fn eval_at_n_is_the_nth_newest_changelog_version() {
        let list = changelog_versions();
        let (v0, v1) = (list[0].version.unwrap(), list[1].version.unwrap());
        assert_eq!(eval::relative("since @1\tversions:@0"), format!("since {v1}\tversions:{v0}"));
        assert_eq!(eval::relative("me@ x @"), "me@ x @");
        assert_eq!(eval::relative("0.10.4"), "0.10.4");
        assert!(std::panic::catch_unwind(|| eval::relative("@9999")).is_err());
    }

    #[test]
    fn version_questions_and_ranges() {
        // Oleks's question (pip-smarter): a range, both ends included, newest first
        let v = versions("What's is new in kwant 0.10.1 - 0.10.6?");
        assert_eq!(listed(&v), ["0.10.6", "0.10.5", "0.10.4", "0.10.3", "0.10.2", "0.10.1"]);
        assert!(!v.fixes && v.single.is_none());
        for q in ["what changed from 0.10.1 to 0.10.6", "whats new 0.10.1–0.10.6", "what's new between 0.10.6 and 0.10.1"] {
            assert_eq!(listed(&versions(q)), listed(&v), "{q}");
        }
        // since/after leave the named version out, from keeps it (@N: the Nth newest, so these
        // hold after every release)
        let at = |q: &str| listed(&versions(&eval::relative(q))).join(",");
        assert_eq!(at("what's new since @3"), eval::relative("@0,@1,@2"));
        assert_eq!(at("what changed after @2"), eval::relative("@0,@1"));
        assert_eq!(at("what's new from @2"), eval::relative("@0,@1,@2"));
        // the last N, newest first
        let last = versions("what's new in the last 3 versions?");
        assert_eq!(last.list.len(), 3);
        assert_eq!(last.list[0].version, changelog_versions()[0].version);
        assert_eq!(versions("recent updates").list.len(), 3);
        assert_eq!(versions("what was in the latest update?").list.len(), 1);
        // fixes
        let f = versions("what was fixed in 0.10.5");
        assert!(f.fixes && listed(&f) == ["0.10.5"]);
        assert!(versions("what did the last update fix?").fixes);
        // at most 10, the rest counted
        let all = versions("what's new since 0.1.0");
        assert_eq!(all.list.len(), MAX_VERSIONS);
        assert!(all.more >= 1, "{}", all.more);
        // one version is still its What's new entry
        let one = versions("What's new in 0.10.4?");
        assert_eq!(one.single.map(|e| (e.kind, e.version)), Some(("whatsnew", Some("0.10.4"))));
        // a version this manual lacks is not found, never a neighbour
        for q in ["what's new in 0.99.0", "what changed in 0.10.99", "what was fixed in 9.9.9"] {
            assert!(matches!(find(q, None, |_| true), Answer::NotFound { ref maybe, closest: None } if maybe.is_empty()), "{q}");
        }
        // not a version question
        assert!(!matches!(find("How do I pause a routine?", None, |_| true), Answer::Versions(_)));
    }

    #[test]
    fn a_v_before_a_version_is_that_version() {
        // Rigel's pip-smarter QA D1: "v0.10.5" was one word that is_version rejects, so Pip
        // answered about the running version instead
        assert_eq!(listed(&versions("what's new in v0.10.5")), ["0.10.5"]);
        assert_eq!(listed(&versions("What's new in kwant V0.10.5?")), ["0.10.5"]);
        assert_eq!(versions("what's new in v0.10.4").single.map(|e| e.version), Some(Some("0.10.4")));
        for (q, bare) in [
            ("what's new since v0.10.3", "what's new since 0.10.3"),
            ("what's new between v0.10.2 and v0.10.4", "what's new between 0.10.2 and 0.10.4"),
            ("what changed from v0.10.4", "what changed from 0.10.4"),
            ("what was fixed in v0.10.5", "what was fixed in 0.10.5"),
        ] {
            assert_eq!(listed(&versions(q)), listed(&versions(bare)), "{q}");
        }
        // no stripping without a full version after the v
        assert_eq!(raw_words("v vision v1 v.2 v0. vv0.1"), ["v", "vision", "v1", "v.2", "v0", "vv0.1"]);
        assert_eq!(raw_words("v0.10.5's notes"), ["0.10.5", "notes"]);
    }

    #[test]
    fn version_questions_with_add_and_an_open_end() {
        // Rigel's D2 (pip-smarter qa.md): "added"/"add" with a version is a release question
        let in_ = |v: &str| versions(&format!("what's new in {v}")).single.map(|e| (e.kind, e.version));
        for (q, v) in [("what was added in 0.10.3", "0.10.3"), ("what did 0.10.5 add", "0.10.5"), ("What did 0.10.4 bring?", "0.10.4")] {
            let a = versions(q);
            assert_eq!(listed(&a), [v], "{q}");
            assert_eq!(a.single.map(|e| (e.kind, e.version)), in_(v), "{q}");
            assert!(a.single.is_some() && !a.fixes, "{q}");
        }
        // "between X and now/today" is X and everything newer, like "from X"
        let at = |q: &str| listed(&versions(&eval::relative(q))).join(",");
        assert_eq!(at("what's new between @3 and now"), eval::relative("@0,@1,@2,@3"));
        assert_eq!(at("what's new between @3 and now"), at("what's new from @3"));
        assert_eq!(at("what changed between @2 and today?"), at("what changed from @2"));
        for q in ["what's new between @3 and now", "what changed between @2 and today?"] {
            assert!(versions(&eval::relative(q)).single.is_none(), "{q}");
        }
        // unchanged answers
        assert_eq!(at("what's new since @3"), eval::relative("@0,@1,@2"));
        assert_eq!(at("what changed after @2"), eval::relative("@0,@1"));
        assert_eq!(at("what's new from @2"), eval::relative("@0,@1,@2"));
        assert_eq!(at("what's new since @2 until now"), eval::relative("@0,@1"));
        let one = versions("what's new in 0.10.5");
        assert_eq!((listed(&one), one.single.map(|e| e.version)), (vec!["0.10.5"], Some(Some("0.10.5"))));
        assert_eq!(listed(&versions("what's new between 0.10.3 and 0.10.5")), ["0.10.5", "0.10.4", "0.10.3"]);
        assert!(matches!(version_question("when did split costs arrive?"), VersionAsk::Which(_)));
        assert!(matches!(version_question("which version added split costs?"), VersionAsk::Which(_)));
        // "add" with no version is not a version question
        for q in ["How do I add a bot?", "what did the bot add to my project?", "Can I add a file now?"] {
            assert!(matches!(version_question(&q.to_lowercase()), VersionAsk::No), "{q}");
            assert!(!matches!(find(q, None, |_| true), Answer::Versions(_)), "{q}");
        }
    }

    #[test]
    fn several_matches_and_maybe() {
        match find("How do I delete a bot?", None, |_| true) {
            Answer::Found(m) => {
                assert!(!m.is_empty() && m.len() <= MAX_MATCHES);
                assert_eq!(m[0].id, "feature-bot-delete");
                let titles: std::collections::HashSet<_> = m.iter().map(|e| e.title).collect();
                assert_eq!(titles.len(), m.len(), "a title twice");
            }
            other => panic!("{other:?}"),
        }
        // below FOUND_AT: maybe holds up to 3 near entries, each with a strong word
        match find("How do I export to PDF?", None, |_| true) {
            Answer::NotFound { maybe, .. } => assert!(maybe.len() <= MAX_MATCHES && maybe.iter().all(|e| e.id != "feature-kit-split")),
            other => panic!("{other:?}"),
        }
        // keep is honoured for maybe and closest too
        match find("Can I pay with Stripe?", None, |e| e.kit != Some("split")) {
            Answer::NotFound { maybe, closest } => {
                assert!(maybe.iter().chain(closest.iter()).all(|e| e.kit != Some("split")));
            }
            other => panic!("{other:?}"),
        }
    }

    fn top(q: &str, screen: Option<&Screen>) -> Option<&'static str> {
        match find(q, screen, |_| true) {
            Answer::Found(m) => Some(m[0].id),
            _ => None,
        }
    }

    #[test]
    fn the_screen_answers_here_this_and_it() {
        let bots = Screen { id: "settings/app/bots".into(), path: vec!["Settings".into(), "All spaces".into(), "Bots on their own".into()] };
        let jar = Screen { id: "jar".into(), path: vec!["Idea jar".into()] };
        // "it" and "this" mean something on the screen
        for (q, sc) in [("How do I turn it off?", &jar), ("What does this do?", &bots), ("What does this setting do?", &bots)] {
            let id = top(q, Some(sc)).unwrap_or_else(|| panic!("{q:?} on {}: not found", sc.id));
            assert!(on_screen(entry(id).unwrap(), sc), "{q:?} on {}: {id}", sc.id);
        }
        assert_eq!(top("How do I turn it off?", Some(&jar)), Some("feature-idea-jar-switch"));
        assert_ne!(top("How do I turn it off?", Some(&jar)), top("How do I turn it off?", None));
        // with no screen, "this" names nothing
        assert_eq!(top("What does this do?", None), None);
        // on_screen: the id, a screens entry (settings/* covers every settings screen), or the path
        let undo = entry("feature-undo").unwrap();
        assert!(on_screen(undo, &bots) && on_screen(undo, &Screen { id: "settings/routines".into(), path: vec![] }));
        assert!(!on_screen(undo, &jar));
        let pocket = entry("feature-pocket-apps-switch").unwrap();
        assert!(on_screen(pocket, &bots));
        assert!(on_screen(pocket, &Screen { id: "x".into(), path: vec!["Settings".into(), "All spaces".into()] }));
        assert!(!on_screen(pocket, &Screen::default()));
        // a screen never makes what kwant lacks found: every not-in-kwant eval question, on every
        // screen the eval knows
        let lines: Vec<Vec<&str>> = include_str!("../tests/kwant_help_eval.tsv").lines().filter(|l| !l.starts_with('#')).map(|l| l.split('\t').collect()).collect();
        let mut screens: Vec<Screen> = lines
            .iter()
            .filter(|c| c.len() >= 5 && !c[3].is_empty())
            .map(|c| Screen { id: c[3].into(), path: c[4].split(" › ").map(str::to_string).collect() })
            .collect();
        screens.sort_by(|a, b| a.id.cmp(&b.id));
        screens.dedup_by(|a, b| a.id == b.id);
        assert!(screens.len() >= 8, "{} screens", screens.len());
        for c in lines.iter().filter(|c| c[0] == "not-in-kwant") {
            for sc in &screens {
                assert_eq!(top(c[1], Some(sc)), None, "{:?} on {}", c[1], sc.id);
            }
        }
    }

    #[test]
    fn tell_me_more_is_the_full_text_cut_at_a_word() {
        let e = entry("changelog-0.10.5").unwrap();
        let md = more_md(e, 1500);
        assert!(md.starts_with(e.summary) && md.contains("\n- "), "{md}");
        assert!(md.chars().count() <= 1500);
        let long = MANUAL.iter().find(|e| e.summary.len() + e.text.len() > 400).unwrap();
        let cut = more_md(long, 200);
        assert!(cut.chars().count() <= 200 && cut.ends_with('…'), "{cut}");
        assert!(entry("no-such-entry").is_none());
    }
}
