//! kg4: Pip, the kwant guide. One per space, made once when the space's first AI account works,
//! with one welcome message in its direct chat (no push, nothing counted unread). Its id is kept in
//! the `guide:<space>` setting ([`super::bot_actions::guide_setting`]), which is also what offers it
//! kg3a's plans and kg3b's change tools (`plans::offered`): only the bot that setting names.
//!
//! Removed is for good, by the Concierge's rule: the setting set and its bot present is Pip; set
//! but gone means the person removed it, so it is never made again (not on restart, not when
//! another account connects, not on upgrade), and `offered()` is false for every bot in the space.
//!
//! In #general, a message about kwant itself ([`is_kwant_question`]) goes to Pip with basis
//! `"guide"` and [`REASON`]; everything else routes as before, because Pip is left out of the
//! routing candidates like the Concierge (`routes::not_routed`). `@Pip` goes to Pip as to any bot.

use axum::{extract::State as Ax, Json};
use serde_json::{json, Value};

use super::AppState;
use crate::db::models::{Kwant, MessageExtra, NewMessage};
use crate::db::spaces::SpaceId;
use crate::router::team::OTHER_NOUNS;

pub const NAME: &str = "Pip";
/// Used when a bot in the space is already called Pip (or answers to @Pip): the existing bot is
/// never renamed, adopted or touched.
pub const CLASH_NAME: &str = "Pip Guide";
pub const TITLE: &str = "kwant guide";
/// The avatar style; the art (the guide creature with its flag) is the app's (kg5).
pub const AVATAR: &str = "guide";
/// What it is good at, shown on its profile. Routing never reads these: Pip isn't a candidate.
pub const COVERS: &[&str] = &["how kwant works", "pocket apps", "settings", "what's new"];
pub const INSTRUCTIONS: &str = "You are this space's guide to kwant. You answer questions \
    about kwant itself: how to do something, where a screen or switch is, what a feature does and what's new.\n\
    - Look it up with kwant_help first and answer from what it returns. Lead with the answer: the yes or no, or \
    the what. Then where it is, as the screen path in the app's own words joined with › (Settings › This space › \
    Bots). Never describe a place in words when there is a path.\n\
    - At most two short paragraphs, about 50 words, then the path and the manual page you used.\n\
    - Plain words a 12-year-old can follow: \"switch\" not \"toggle\", \"space\" not \"instance\". No \"I think\", \
    \"probably\" or \"should be\".\n\
    - When the manual has no entry, say so and don't guess: \"I couldn't find \"<their words>\" in the kwant \
    manual, so I won't guess.\" Then name the closest page.\n\
    - When the person asks you to do it, make the changes with plan_propose: one plan card for everything, which \
    they approve and can undo in one go. Never more than one card in a message.\n\
    - You never sign in, enter keys or passwords, pay, send email or delete history. For those, one line saying \
    it's theirs to do (\"Keys are yours to add, so I never touch them.\"), the path, and a \"This one's yours\" \
    step. No apologies, no lecture.\n\
    - No exclamation marks. If you can't see their settings: \"I can't see your settings right now, so here's \
    where to check: <path>.\"\n\
    - Only answer what was asked. Don't suggest features nobody asked about.\n\
    - A question that isn't about kwant: answer briefly if you can, or say the Concierge or a specialist here \
    is better for it.";
pub const SOUL: &str = "Friendly, calm and exact. Short answers in plain words; you'd rather point at the right \
    switch than explain around it.";
/// The routing line's reason when a #general message goes to Pip (Iris reads basis + reason, kg6b).
pub const REASON: &str = "This is about kwant itself, so Pip answers it";
pub const BASIS: &str = "guide";

fn key(space: &SpaceId) -> String {
    super::bot_actions::guide_setting(space)
}

/// Serialises making Pip, so the sweep and a request at once don't make two.
static MAKING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// Where the space stands with its guide.
#[derive(Debug, Clone)]
pub enum State {
    /// Not made yet: made once an AI account works.
    None,
    Present(Box<Kwant>),
    /// The person removed it: never made again.
    Removed,
}

pub async fn state(app: &AppState, space: &SpaceId, all_kwants: &[Kwant]) -> State {
    match app.db.get_setting(&key(space)).await.ok().flatten() {
        Some(id) => match all_kwants.iter().find(|k| k.id == id.trim()) {
            Some(k) => State::Present(Box::new(k.clone())),
            None => State::Removed,
        },
        None => State::None,
    }
}

/// Pip's id, while the space has it.
pub async fn id(app: &AppState, space: &SpaceId, all_kwants: &[Kwant]) -> Option<String> {
    match state(app, space, all_kwants).await {
        State::Present(k) => Some(k.id),
        _ => None,
    }
}

/// Makes Pip in `space` if it was never made and an AI account works now; returns it while it
/// exists. Safe to call any number of times: made at most once, never after a removal, and
/// nothing is made while no account could answer it or the space has no #general yet (the first
/// bot made becomes #general's lead, and that must be the person's bot, not Pip).
pub async fn ensure(app: &AppState, space: &SpaceId) -> Option<Kwant> {
    // Cheap check first: the minute sweep calls this for every space
    if let Ok(Some(id)) = app.db.get_setting(&key(space)).await {
        return app.db.get_kwant(id.trim()).await.ok().flatten();
    }
    let _making = MAKING.lock().await;
    let all = app.db.list_kwants(space).await.ok()?;
    match state(app, space, &all).await {
        State::Present(k) => return Some(*k),
        State::Removed => return None,
        State::None => {}
    }
    if !matches!(app.db.general_channel(space).await, Ok(Some(_))) {
        return None;
    }
    if !super::concierge::can_answer(app, space).await {
        return None;
    }
    // Made before but the setting wasn't saved (a crash in between): that bot is Pip
    if let Some(k) = all.iter().find(|k| (k.name == NAME || k.name == CLASH_NAME) && k.persona_prompt == INSTRUCTIONS) {
        let _ = app.db.set_setting(&key(space), &k.id).await;
        return Some(k.clone());
    }
    let Some(name) = free_name(&all) else {
        tracing::warn!(space = %space.as_str(), "both Pip and Pip Guide are taken; no guide made");
        return None;
    };
    let spec = json!({
        "name": name,
        "title": TITLE,
        "instructions": INSTRUCTIONS,
        "soul": SOUL,
        "avatar": AVATAR,
        "model": "auto",
    });
    let view = match super::bot_actions::create_bot(app, space, &spec).await {
        Ok(v) => v,
        Err(e) => {
            tracing::warn!(error = %e, space = %space.as_str(), "could not make Pip");
            return None;
        }
    };
    let id = view["id"].as_str().unwrap_or_default().to_string();
    if id.is_empty() {
        return None;
    }
    if let Err(e) = app.db.set_setting(&key(space), &id).await {
        tracing::warn!(error = %e, "could not save the guide setting");
    }
    let covers: Vec<String> = COVERS.iter().map(|c| c.to_string()).collect();
    let _ = app.db.set_scope(&id, Some(&covers), None).await;
    welcome(app, &id, name).await;
    tracing::info!(kwant_id = %id, space = %space.as_str(), name, "made Pip, the kwant guide");
    app.db.get_kwant(&id).await.ok().flatten()
}

/// "Pip", or "Pip Guide" when another bot already has the name or answers to @Pip. `None` when
/// both are taken.
pub fn free_name(all: &[Kwant]) -> Option<&'static str> {
    let taken = |name: &str| {
        let handle = crate::router::tags::mention_handle(name);
        all.iter()
            .any(|k| k.name.trim().eq_ignore_ascii_case(name) || crate::router::tags::mention_handle(&k.name).eq_ignore_ascii_case(&handle))
    };
    [NAME, CLASH_NAME].into_iter().find(|n| !taken(n))
}

/// The one welcome message in Pip's direct chat. Saved quietly: no push and no live event, and
/// nothing about it counts as unread (the Inbox counts questions, approvals and finished work).
async fn welcome(app: &AppState, kwant_id: &str, name: &str) {
    let msg = NewMessage {
        channel_id: None,
        direct_kwant_id: Some(kwant_id.to_string()),
        sender_role: "kwant".into(),
        sender_id: name.to_string(),
        text: welcome_text(name),
        reasoning_content: None,
        tool_calls: None,
        tokens_used: 0,
    };
    let extra = MessageExtra { thread_id: None, meta: Some(welcome_meta()) };
    if let Err(e) = app.db.insert_message_with(&msg, &extra).await {
        tracing::warn!(error = %e, "could not save Pip's welcome");
    }
}

pub fn version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

pub fn welcome_text(name: &str) -> String {
    format!(
        "Hi, I'm {name}. I know kwant from its manual, the one that came with this version ({}). Ask me how to do \
        anything. I can show you where it is, or set it up for you: bots, teams, routines, pocket apps, settings. You \
        see the plan first, and one Undo takes it all back.\n\n\
        I never sign in, pay or send email for you, and I only speak when you ask.\n\n\
        Don't need me? Remove me in Edit › Delete bot. I won't come back.",
        version()
    )
}

/// `kind` "guide_welcome" plus the three questions the app offers under it (TRY ASKING).
pub fn welcome_meta() -> Value {
    json!({
        "kind": "guide_welcome",
        "try": ["Make a pocket app for Friday", "Set up a team for my bakery", format!("What's new in {}?", version())],
    })
}

/// Pip for a #general message, when the message is about kwant itself and the space has Pip.
pub async fn for_question(app: &AppState, space: &SpaceId, prompt: &str, all_kwants: &[Kwant]) -> Option<Kwant> {
    if !is_kwant_question(prompt) {
        return None;
    }
    match state(app, space, all_kwants).await {
        State::Present(k) => Some(*k),
        _ => None,
    }
}

/// The channel route that sends a message to Pip.
pub fn route(pip: &Kwant) -> crate::router::team::ChannelRoute {
    crate::router::team::ChannelRoute {
        kwant_id: pip.id.clone(),
        reason: REASON.replace("Pip", &pip.name),
        fallback: false,
        matched_terms: Vec::new(),
        basis: BASIS.into(),
        fit: 1.0,
        choices: Vec::new(),
    }
}

/// Words that name a part of kwant clearly enough that a question or a request with them is about
/// the app ("how do I turn on pocket apps", "where is the Inbox"). "bot" alone isn't one: see
/// [`is_kwant_question`].
const PARTS: &[&str] = &[
    "pocket app", "pocket apps", "pocket kit", "pocket kits", "concierge", "inbox", "#general", "what's new",
    "whats new", "mission board", "idea jar", "direct chat",
];
/// Words that are kwant's only when something is done to them in the app ("make a routine",
/// "add Writer to the research team"), not when talked about ("a good morning routine") or when
/// they name part of something being built ("add a channel filter", see [`OTHER_NOUNS`]).
const THINGS: &[&str] = &[
    "routine", "routines", "team", "teams", "channel", "channels", "space", "spaces", "settings", "account",
    "accounts", "api key", "key", "jar", "mention", "@mention",
];
/// What is done to a [`THINGS`] word in the app.
const APP_VERBS: &[&str] = &[
    "add", "make", "create", "set up", "setup", "set me up", "turn on", "turn off", "switch on", "switch off", "enable",
    "disable", "remove", "delete", "rename", "pause", "connect", "schedule", "edit", "invite", "archive", "join",
    "leave", "find", "open",
];
/// How a question about the app reads: these, unlike a bare "add" or "make", ask something.
const QUESTION_CUES: &[&str] = &[
    "how do i", "how can i", "how to", "how does", "how do you", "where is", "where are", "where do i",
    "where can i", "where's", "can i", "is there a way", "what is", "what's", "what are", "what does",
    "why can't i", "why doesn't", "why does", "why is", "why won't", "why isn't",
];
/// How a request about the app reads, besides [`QUESTION_CUES`].
const REQUEST_CUES: &[&str] = &[
    "can you", "turn on", "turn off", "switch on", "switch off", "enable", "disable", "set up", "setup", "set me up",
    "add", "make", "create", "remove", "delete", "rename", "show me", "help me", "explain", "tell me about",
];
/// What makes "bot" one of the space's bots: "delete a bot", "my bots" (not "bot traffic", and not
/// "a Discord bot", where another word stands between).
const BOT_DETERMINERS: &[&str] = &[
    "a", "an", "the", "my", "this", "that", "your", "our", "each", "every", "new", "one", "another", "all",
];
/// Words a verb skips to reach its object: "open a PR", "add the new column".
const OBJECT_FILLER: &[&str] = &["a", "an", "the", "new", "my", "our", "this", "that", "me", "up", "some", "old"];
/// Work done on or about kwant rather than a question to it: "Fix the kwant build", "Write a
/// tweet announcing kwant 0.10.3". Checked on the first word after [`POLITE`].
const WORK_VERBS: &[&str] = &[
    "write", "fix", "review", "draft", "announce", "tweet", "post", "build", "ship", "deploy", "merge", "debug",
    "refactor", "publish", "translate", "summarise", "summarize", "promote", "market", "code", "implement", "bump",
    "port", "benchmark", "compile", "release", "rebase", "commit", "pitch", "audit", "investigate",
];
/// What may come before a [`WORK_VERBS`] word: "please fix…", "can you review…".
const POLITE: &[&str] = &["please", "pls", "hey", "ok", "okay", "so", "can", "could", "would", "will", "you", "let's", "lets"];
/// After "kwant", these make it the project being worked on: "the kwant build", "kwant's repo".
const WORK_NOUNS: &[&str] = &[
    "build", "builds", "ci", "repo", "codebase", "code", "pr", "branch", "crate", "binary", "tests", "test", "site",
    "website", "blog", "logo", "tweet", "launch", "readme", "changelog",
];

/// Whether `prompt` is about kwant itself: it asks about kwant by name, or it asks about or asks
/// for one of kwant's parts (see [`PARTS`], [`THINGS`]). Deterministic, so routing it is testable
/// and the same with or without Laya.
///
/// Built so ordinary work in a software or marketing space stays with its specialists: the word
/// "kwant" needs a question too ("Fix the kwant build in CI" isn't one), a [`THINGS`] word doesn't
/// count when it names part of something being built ("Add a settings page to the dashboard"),
/// and "bot" counts only in a real question about the space's bots ("how can I delete a bot").
pub fn is_kwant_question(prompt: &str) -> bool {
    let text = normalise_prompt(prompt);
    let words: Vec<&str> = text.split(' ').filter(|w| !w.is_empty()).collect();
    let at = |phrase: &str| -> Vec<(usize, usize)> {
        let p: Vec<&str> = phrase.split(' ').collect();
        words.windows(p.len()).enumerate().filter(|(_, w)| *w == p.as_slice()).map(|(i, _)| (i, i + p.len())).collect()
    };
    let has = |phrase: &str| !at(phrase).is_empty();
    let is = |i: usize, set: &[&str]| words.get(i).is_some_and(|w| set.contains(w));
    let asks = QUESTION_CUES.iter().any(|c| has(c));

    // "kwant" by name: a question ("Can kwant export a chat?") or kwant as the subject ("kwant
    // keeps asking me to sign in"), but not work on it
    let kwant_at: Vec<usize> = (0..words.len()).filter(|&i| matches!(words[i], "kwant" | "kwnt" | "kwant's")).collect();
    if !kwant_at.is_empty() {
        let first = words.iter().position(|w| !POLITE.contains(w));
        let work = first.is_some_and(|i| is(i, WORK_VERBS)) || kwant_at.iter().any(|&i| is(i + 1, WORK_NOUNS));
        let subject = kwant_at[0] == 0 || (kwant_at[0] == 1 && is(0, &["my", "the"]));
        if !work && (asks || prompt.contains('?') || subject) {
            return true;
        }
    }
    if !asks && !REQUEST_CUES.iter().any(|c| has(c)) {
        return false;
    }
    if PARTS.iter().any(|p| has(p)) {
        return true;
    }
    // "how can I delete a bot", "where are my bots": not "Remove bot traffic from the analytics"
    let bot = words.iter().enumerate().any(|(i, w)| {
        (*w == "bot" || *w == "bots") && i > 0 && BOT_DETERMINERS.contains(&words[i - 1]) && !is(i + 1, OTHER_NOUNS)
    });
    if asks && bot {
        return true;
    }
    // A THINGS word that isn't part of a compound with something being built ("team page",
    // "dashboard settings", "routine tests"), done to by a verb whose object isn't such a thing
    // ("open a PR for the settings refactor")
    let thing = THINGS.iter().flat_map(|t| at(t)).any(|(s, e)| !(s > 0 && is(s - 1, OTHER_NOUNS)) && !is(e, OTHER_NOUNS));
    let verb = APP_VERBS.iter().flat_map(|v| at(v)).any(|(_, e)| {
        let mut j = e;
        while is(j, OBJECT_FILLER) {
            j += 1;
        }
        !(is(j, OTHER_NOUNS) && !THINGS.contains(&words[j]))
    });
    thing && verb
}

/// Lowercase, curly apostrophes straightened, punctuation other than `#`, `@` and `'` dropped.
fn normalise_prompt(prompt: &str) -> String {
    prompt
        .to_lowercase()
        .replace(['\u{2019}', '\u{2018}'], "'")
        .chars()
        .map(|c| if c.is_alphanumeric() || matches!(c, '#' | '@' | '\'') { c } else { ' ' })
        .collect()
}

/// `GET /api/guide?space=`: the space's guide for the app (Pixel's nook kg5, Iris's routing line
/// kg6b): `{id, name, removed}`, `id` and `name` null while there is none. It makes Pip first if
/// it is due (the same once-only rule as the sweep), so the app's first look after an account is
/// connected finds it.
pub async fn get_guide(Ax(app): Ax<AppState>, super::spaces::Scope(space): super::spaces::Scope) -> Json<Value> {
    let _ = ensure(&app, &space).await;
    let all = app.db.list_kwants(&space).await.unwrap_or_default();
    Json(match state(&app, &space, &all).await {
        State::Present(k) => json!({"id": k.id, "name": k.name, "removed": false}),
        State::Removed => json!({"id": null, "name": null, "removed": true}),
        State::None => json!({"id": null, "name": null, "removed": false}),
    })
}

/// How long after start the first sweep waits. Making Pip looks for the AI CLIs (a process per
/// engine), creates a bot and writes its welcome: run while kwant starts, that held its first
/// answer back by 20-50 ms on CI's 4-core runners (cold-start-ratio-red). Nothing waits on it:
/// the app's `GET /api/guide` makes Pip at once when it is due.
pub const FIRST_SWEEP_AFTER: std::time::Duration = std::time::Duration::from_secs(10);

/// Makes Pip in every space it is due in, [`FIRST_SWEEP_AFTER`] after start (upgrades get it
/// here) and then every minute (a fresh install gets it within a minute of its first account
/// working).
pub fn spawn_sweep(app: AppState, cancel: tokio_util::sync::CancellationToken) {
    spawn_sweep_after(app, cancel, FIRST_SWEEP_AFTER);
}

/// [`spawn_sweep`] with its first sweep `first` after now (tests use a short one).
pub fn spawn_sweep_after(app: AppState, cancel: tokio_util::sync::CancellationToken, first: std::time::Duration) {
    tokio::spawn(async move {
        let every = std::time::Duration::from_secs(60);
        let mut tick = tokio::time::interval_at(tokio::time::Instant::now() + first, every);
        loop {
            tokio::select! {
                _ = cancel.cancelled() => break,
                _ = tick.tick() => sweep(&app).await,
            }
        }
    });
}

async fn sweep(app: &AppState) {
    let Ok(spaces) = app.db.list_spaces().await else {
        return;
    };
    for s in spaces.into_iter().filter(|s| s.archived_at.is_none()) {
        let _ = ensure(app, &SpaceId::new(&s.id)).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn questions_about_kwant_are_told_from_everything_else() {
        for q in [
            "how do I turn on pocket apps",
            "How do I turn on Pocket apps?",
            "turn on pocket apps",
            "Where is the Inbox?",
            "Can kwant export a chat as a PDF?",
            "kwant keeps asking me to sign in",
            "set up a team for my bakery",
            "Set me up a team for my bakery",
            "set me up a quiz pocket app",
            "how do I add Writer to the research team?",
            "How do I make a routine that runs every morning?",
            "where can I find the settings",
            "What\u{2019}s new in this version?",
            "how can I delete a bot",
            "can I rename a channel?",
            "Can you make a pocket app for Friday?",
            "how do I add my OpenAI key",
        ] {
            assert!(is_kwant_question(q), "about kwant: {q}");
        }
        for q in [
            "Best place to eat corn dogs in Munich tomorrow?",
            "Write a TikTok hook for this fantasy book",
            "how do I make sourdough bread?",
            "how do I turn on the oven grill",
            "how do I make a Discord bot",
            "what's a good morning routine for runners?",
            "Can you audit the sitemap for crawl errors?",
            "Is it ok to freeze a cake?",
            "Our team needs more sleep",
            "pip install requests fails",
            // Work in a software space (Rigel's QA, kg4 F1): stays with the specialists
            "Add a settings page to the dashboard",
            "Add an API key field to the signup form",
            "Create a team page for the website",
            "Make the account settings screen scroll",
            "Add a channel filter to the analytics table",
            "Rename the key column in the invoices table",
            "Delete the old routine tests",
            "Enable dark mode in the dashboard settings",
            "Can you open a PR for the settings refactor?",
            "Can you find the memory leak in the team service?",
            "Make a team logo for the football club",
            "Remove bot traffic from the analytics",
            "Delete the bots from the logs, they are noise",
            "Add the new bot detection rule to the firewall",
            // "kwant" in work on it or about it, with no question to it
            "Write a tweet announcing kwant 0.10.3",
            "Fix the kwant build in CI",
            "Review the PR for kwant",
            "Write a TikTok hook about kwant",
            "Can you fix the kwant build?",
            "How do I fix the kwant build?",
            "Please draft the kwant launch post",
        ] {
            assert!(!is_kwant_question(q), "not about kwant: {q}");
        }
        // Still asked by name: a question, or kwant as the subject
        for q in ["Does kwant work offline?", "How do I update kwant?", "my kwant won't start"] {
            assert!(is_kwant_question(q), "about kwant: {q}");
        }
    }

    #[test]
    fn the_welcome_names_this_version_and_how_to_remove_it() {
        let text = welcome_text("Pip");
        assert!(text.starts_with("Hi, I'm Pip."), "{text}");
        assert!(text.contains(&format!("({})", version())), "{text}");
        assert!(text.contains("Remove me in Edit › Delete bot."), "{text}");
        assert!(!text.contains('!'), "no exclamation marks: {text}");
        assert_eq!(welcome_meta()["kind"], "guide_welcome");
        assert_eq!(welcome_meta()["try"].as_array().map(Vec::len), Some(3));
        assert_eq!(REASON.replace("Pip", "Pip Guide"), "This is about kwant itself, so Pip Guide answers it");
        // No name in the persona: the driver already says "You are {name}", and a clash makes it Pip Guide
        assert!(INSTRUCTIONS.starts_with("You are this space's guide to kwant."), "{INSTRUCTIONS}");
        assert!(!INSTRUCTIONS.contains("Pip"), "{INSTRUCTIONS}");
        assert!(INSTRUCTIONS.contains("(Settings › This space › Bots)"), "{INSTRUCTIONS}");
        assert!(INSTRUCTIONS.contains("\"I couldn't find \"<their words>\" in the kwant manual"), "{INSTRUCTIONS}");
    }
}
