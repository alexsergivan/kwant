//! yes-once-for-the-same-update: the person's standing yes to updates of one public address.
//!
//! A bot that asks (`ask_user`) before it updates something already public says what in the
//! optional `update` field. After two yeses in a row for the same address, the card offers one more
//! choice of kwant's own: "Yes, and don't ask again before updating …". From then on the bot still
//! asks, and kwant answers it here with one line in the chat instead of a card. The bot is never
//! told it needn't ask, so every question is checked and Take back works from the next one on.
//!
//! What it may never do: only the person's own tap on that card in kwant makes one
//! ([`tap`]), and it ends 30 days later; it allows no tool and lets no held push go; it is neither offered nor used for money,
//! something that can't be undone, a secret or sign-in, failed or unfinished tests, a customer's or
//! guest's turn or a guarded one. When anything can't be read, the person is asked. Storage and
//! counting: `crate::db::standing_yes`.
//!
//! kwant can't check the address, nor most tests: it goes by what the bot says. So every sentence
//! here says who said it, and the line shows the address and what the bot said about the tests, for
//! the person to see a wrong claim afterwards. Without the app's card, line and Take back this must
//! not ship (`the_app_shows_it_and_takes_it_back`).
//!
//! On the card's message, beside the question's own `meta`: `offer` (only while it is open),
//! `asks_anyway` (it asks although a standing yes covers it, and why) and `standing` (it made one).
//! The line's `meta` is `{"kind": "standing_yes_used", "question_id", "bot", "tests", "standing"}`.

use super::continuity::SelfScope;
use super::AppState;
use crate::db::models::{Message, MessageExtra, NewMessage};
use crate::db::questions::{Question, QuestionPlace, QuestionReason};
use crate::db::standing_yes::{NewUpdate, StandingYes, Tap, Who, KIND, LASTS_DAYS, MAX_USES};
use crate::drivers::events::RuntimeEvent;
use axum::{
    http::StatusCode,
    response::{IntoResponse, Response},
    Json,
};
use chrono::{DateTime, Utc};
use serde_json::{json, Value};

/// Longest name of the thing that is updated, in characters.
const MAX_NAME_CHARS: usize = 40;
/// Longest address kept, in characters.
const MAX_ADDRESS_CHARS: usize = 300;
/// Yeses in a row before the card offers "don't ask again".
const YESES: usize = 2;
/// The kind of the line in the chat when kwant answered.
pub const LINE: &str = "standing_yes_used";

// What the bot says

/// `ask_user`'s optional `update` field. It doesn't say that kwant may answer by itself.
pub fn field() -> Value {
    json!({
        "type": "object",
        "description": "Only when this question asks for nothing but updating something that is already public at an address: \
            a game, a website or a page people can open today. Leave it out for a first publication, a new episode or post, \
            something private, or a question that also asks for something else. Leave it out as well when the update changes a \
            price or what people pay, even if that is all it changes. If the update also costs money or can't be undone, say \
            that in why_you.",
        "properties": {
            "name": {"type": "string", "description": "What the user calls it (max 40 characters, no link)"},
            "address": {"type": "string", "description": "Its public link"},
            "yes_choice": {"type": "integer", "minimum": 0, "maximum": 4, "description": "Which of choices means go ahead, counted from 0"},
            "tests": {"type": "string", "enum": ["passed", "failed", "unfinished", "none"],
                "description": "How the tests of this update went; none when there are no tests"},
        },
        "required": ["name", "address", "yes_choice", "tests"],
    })
}

/// How the tests of an update went.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tests {
    Passed,
    None,
    Unfinished,
    Failed,
}

impl Tests {
    fn read(v: &str) -> Option<Self> {
        Some(match v {
            "passed" => Tests::Passed,
            "none" => Tests::None,
            "unfinished" => Tests::Unfinished,
            "failed" => Tests::Failed,
            _ => return None,
        })
    }

    fn as_str(self) -> &'static str {
        match self {
            Tests::Passed => "passed",
            Tests::None => "none",
            Tests::Unfinished => "unfinished",
            Tests::Failed => "failed",
        }
    }

    /// What the line says after "Finn went ahead with …, and says ": the bot's word.
    fn said(self) -> &'static str {
        match self {
            Tests::Passed => "the tests passed",
            Tests::None => "there are no tests",
            Tests::Unfinished => "the tests didn’t finish",
            Tests::Failed => "a test failed",
        }
    }

    /// With kwant's own checks that failed or didn't finish (`outcome_checks.status`): they win
    /// over what the bot says, never the other way round.
    fn with_checks(self, checks: &[String]) -> Self {
        if self == Tests::Failed || checks.iter().any(|s| s == "failed") {
            Tests::Failed
        } else if checks.is_empty() {
            self
        } else {
            Tests::Unfinished
        }
    }
}

/// What a question asks to update, from the bot's `update` field.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Update {
    pub name: String,
    /// The address as it is compared and kept ([`clean_address`]).
    pub address: String,
    /// The same with its scheme, for the card's saved text.
    pub link: String,
    pub yes_choice: usize,
    pub tests: Tests,
}

/// Reads `ask_user`'s `update`; `None` when it isn't there or any part of it is missing or wrong,
/// and the question is then asked as always.
pub fn read(update: &Value, choices: usize) -> Option<Update> {
    let name = update["name"].as_str()?.trim();
    let (address, link) = clean_address(update["address"].as_str()?)?;
    let yes_choice = usize::try_from(update["yes_choice"].as_u64()?).ok().filter(|i| *i < choices)?;
    let tests = Tests::read(update["tests"].as_str()?)?;
    good_name(name).then(|| Update { name: name.to_string(), address, link, yes_choice, tests })
}

/// One line of at most [`MAX_NAME_CHARS`], without a link or characters that change how the
/// line around it reads.
fn good_name(name: &str) -> bool {
    let lower = name.to_lowercase();
    let odd = |c: char| c.is_control() || matches!(c, '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{2069}' | '\u{feff}');
    !name.is_empty() && name.chars().count() <= MAX_NAME_CHARS && !name.chars().any(odd) && !lower.contains("://") && !lower.contains("www.")
}

/// Sites that put more than the thing's number in its address: what follows the number is dropped.
const NUMBERED: [(&str, &str); 2] = [("roblox.com", "games"), ("store.steampowered.com", "app")];

/// Parameters that only say where a visitor came from.
const VISIT_PARAMS: [&str; 6] = ["ref", "source", "fbclid", "gclid", "si", "igshid"];

/// A public address as it is compared, and the same with its scheme: http(s) without a user name
/// or password, the host in lower case without `www.`, the path without a slash at the end, and
/// nothing from `?` or `#` on. `None` for anything else, also for an address whose `?` or `#` part
/// says which thing it is (`/details?id=…`, `#/game/2`): dropping that would make two things one.
pub fn clean_address(raw: &str) -> Option<(String, String)> {
    let raw = raw.trim();
    if raw.chars().count() > MAX_ADDRESS_CHARS {
        return None;
    }
    let url = url::Url::parse(raw).ok()?;
    if !matches!(url.scheme(), "http" | "https") || !url.username().is_empty() || url.password().is_some() {
        return None;
    }
    // A name people can open: not a bare IP address or a name of this computer or network
    let Some(url::Host::Domain(host)) = url.host() else { return None };
    let host = host.to_lowercase();
    let host = host.trim_end_matches('.');
    let host = host.strip_prefix("www.").unwrap_or(host);
    let last = host.rsplit('.').next().unwrap_or_default();
    if !host.contains('.') || ["local", "localhost", "internal", "lan", "home", "test", "invalid"].contains(&last) {
        return None;
    }
    let path = url.path().trim_end_matches('/');
    let numbered = NUMBERED.iter().filter(|(h, _)| *h == host).find_map(|(_, first)| {
        let mut parts = path.trim_start_matches('/').split('/');
        let number = (parts.next() == Some(first)).then(|| parts.next()).flatten()?;
        (!number.is_empty() && number.chars().all(|c| c.is_ascii_digit())).then(|| format!("/{first}/{number}"))
    });
    if numbered.is_none() {
        let only_visit = |k: &str| k.starts_with("utm_") || VISIT_PARAMS.contains(&k);
        let route = url.fragment().is_some_and(|f| f.starts_with('/') || f.starts_with('!'));
        if route || url.query_pairs().any(|(k, _)| !only_visit(&k)) {
            return None;
        }
    }
    let port = url.port().map(|p| format!(":{p}")).unwrap_or_default();
    let address = format!("{host}{port}{}", numbered.as_deref().unwrap_or(path));
    let link = format!("{}://{address}", url.scheme());
    Some((address, link))
}

// The rules

/// Why a question is asked although a standing yes covers it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Different {
    Money,
    Irreversible,
    TestsFailed,
    TestsUnfinished,
    HeldPush,
    UsedUp,
}

impl Different {
    pub fn key(self) -> &'static str {
        match self {
            Different::Money => "money",
            Different::Irreversible => "irreversible",
            Different::TestsFailed => "tests_failed",
            Different::TestsUnfinished => "tests_unfinished",
            Different::HeldPush => "held_push",
            Different::UsedUp => "used_up",
        }
    }

    /// Whether kwant has this only from the bot. `tests`: how the tests went is what the bot said,
    /// not what a check of kwant's own found.
    fn is_the_bots_word(self, tests: bool) -> bool {
        match self {
            Different::Money | Different::Irreversible => true,
            Different::TestsFailed | Different::TestsUnfinished => tests,
            Different::HeldPush | Different::UsedUp => false,
        }
    }

    /// `bot`: who said how the tests went; `None` when a check of kwant's own did.
    fn sentence(self, bot: Option<&str>) -> String {
        match self {
            Different::Money => "This time it costs money, so kwant asks.".into(),
            Different::Irreversible => "This time it can’t be undone, so kwant asks.".into(),
            Different::TestsFailed => match bot {
                Some(bot) => format!("This time {bot} says a test failed, so kwant asks."),
                None => "This time a check of kwant’s own failed, so kwant asks.".into(),
            },
            Different::TestsUnfinished => match bot {
                Some(bot) => format!("This time {bot} says the tests didn’t finish, so kwant asks."),
                None => "This time a check of kwant’s own didn’t finish, so kwant asks.".into(),
            },
            Different::HeldPush => "This time kwant’s review stopped the push, so kwant asks.".into(),
            Different::UsedUp => format!("This would be the {}th update today, so kwant asks.", MAX_USES + 1),
        }
    }
}

/// Everything the rules look at, as read when the question is asked or tapped.
#[derive(Debug, Clone)]
struct Facts<'a> {
    why_you: Option<&'a str>,
    tests: Tests,
    /// The person's own turn or a routine's, and not a guarded one.
    own_turn: bool,
    /// kwant holds a push the question is about.
    held: bool,
    /// A standing yes covers the bot, used this often in 24 hours.
    standing: Option<i64>,
    /// Yeses in a row for this address in this place.
    yeses: usize,
    /// An approval card came with one of the last two updates.
    card_came: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Verdict {
    /// The card, as always.
    Ask,
    /// The card with "don't ask again".
    Offer,
    /// The card, saying why it is there in spite of the standing yes.
    AskAnyway(Different),
    /// kwant answers.
    GoAhead,
}

fn verdict(f: &Facts) -> Verdict {
    if !f.own_turn {
        return Verdict::Ask;
    }
    let different = match (f.why_you, f.tests) {
        (Some("money"), _) => Some(Different::Money),
        (Some("irreversible"), _) => Some(Different::Irreversible),
        // A sign-in, a matter of taste or no reason: not a question about an update alone
        (why, _) if why != Some("outside") => return Verdict::Ask,
        (_, Tests::Failed) => Some(Different::TestsFailed),
        (_, Tests::Unfinished) => Some(Different::TestsUnfinished),
        _ if f.held => Some(Different::HeldPush),
        _ => None,
    };
    match (f.standing, different) {
        (Some(_), Some(d)) => Verdict::AskAnyway(d),
        (Some(uses), None) if uses >= MAX_USES => Verdict::AskAnyway(Different::UsedUp),
        (Some(_), None) => Verdict::GoAhead,
        (None, None) if f.yeses >= YESES && !f.card_came => Verdict::Offer,
        (None, _) => Verdict::Ask,
    }
}

// Asking

/// What [`before_asking`] found for a question about an update.
pub enum Before {
    /// kwant answered it; what the bot hears.
    WentAhead(String),
    /// It gets its card; `None` for a question that says nothing about an update.
    Card(Option<OnCard>),
}

/// What a card about an update is saved with.
pub struct OnCard {
    pub row: NewUpdate,
    /// Added to the card's text, so whoever reads the chat names the same address.
    pub text: String,
    /// The card's extra `meta` key, if any.
    pub extra: Option<(&'static str, Value)>,
}

impl OnCard {
    /// The card's `meta` with what this adds.
    pub fn onto(&self, mut meta: Value) -> Value {
        if let Some((key, value)) = &self.extra {
            meta[*key] = value.clone();
        }
        meta
    }
}

/// Where answers to a question of `kwant_id` asked in this chat count, and that place's name: the
/// team whose chat or thread it is, else the bot itself.
async fn place_of(state: &AppState, kwant_id: &str, place: &QuestionPlace) -> Result<(Who, String), crate::db::DbError> {
    if let Some(chat) = place.thread_id.as_deref().or(place.channel_id.as_deref()) {
        if let Some((id, name)) = state.db.team_of_conversation(chat, kwant_id).await? {
            return Ok((Who::Team(id), name));
        }
    }
    let name = state.db.get_kwant(kwant_id).await?.map(|k| k.name).unwrap_or_default();
    Ok((Who::Bot(kwant_id.to_string()), name))
}

/// A question about an update, as asked.
struct Asked<'a> {
    question: &'a str,
    address: &'a str,
    why_you: Option<&'a str>,
    /// What the bot said about its tests.
    tests: Tests,
    /// Asked in a guarded turn (`SelfScope::guarded`).
    guarded: bool,
    /// A push held since then isn't what it is about.
    at: DateTime<Utc>,
}

/// What is known about a question of `place.kwant_id` when it is asked or tapped.
struct Known {
    verdict: Verdict,
    standing: Option<StandingYes>,
    scope: Who,
    covers: String,
    yeses: usize,
    own_turn: bool,
    /// How the tests went, kwant's own checks included.
    tests: Tests,
}

/// Reads everything [`verdict`] looks at.
async fn look(state: &AppState, place: &QuestionPlace, asked: &Asked<'_>) -> Result<Known, crate::db::DbError> {
    let kwant_id = place.kwant_id.as_str();
    let (scope, covers) = place_of(state, kwant_id, place).await?;
    let own_turn = !asked.guarded && super::outsider_turns::follow_up_of(state, place.thread_id.as_deref(), place.turn_id.as_deref()).await.is_own();
    let checks = state.db.own_checks_not_passed(kwant_id, place.turn_id.as_deref()).await?;
    let held = super::dev::prepush::holds_push_in(state, kwant_id, asked.question, asked.at).await?;
    let standing = state.db.standing_yes_for(kwant_id, asked.address).await?;
    let uses = match &standing {
        Some(yes) => Some(state.db.standing_yes_uses(yes, Utc::now()).await?),
        None => None,
    };
    let yeses = state.db.yeses_in_a_row(&scope, asked.address).await?;
    let mut card_came = false;
    for yes in yeses.iter().take(YESES) {
        card_came |= state.db.card_came_after(&scope, *yes).await?;
    }
    let facts = Facts {
        why_you: asked.why_you,
        tests: asked.tests.with_checks(&checks),
        own_turn,
        held,
        standing: uses,
        yeses: yeses.len(),
        card_came,
    };
    Ok(Known { verdict: verdict(&facts), standing, scope, covers, yeses: yeses.len(), own_turn, tests: facts.tests })
}

/// Before `ask_user` makes its card: whether kwant answers the question from a standing yes, and
/// otherwise what the card is saved with. `update` is the tool's field.
pub async fn before_asking(state: &AppState, scope: &SelfScope, place: &QuestionPlace, question: &str, choices: &[String], reason: QuestionReason<'_>, update: &Value) -> Before {
    let Some(u) = read(update, choices.len()) else { return Before::Card(None) };
    let text = format!("\n\n{} says this updates {} ({}).", scope.kwant_name, u.name, u.link);
    let mut row = NewUpdate {
        name: u.name.clone(),
        address: u.address.clone(),
        yes_choice: u.yes_choice as i64,
        tests: u.tests.as_str().into(),
        scope: None,
        aside: true,
    };
    let asked = Asked { question, address: &u.address, why_you: reason.why_you, tests: u.tests, guarded: scope.guarded, at: Utc::now() };
    let known = match look(state, place, &asked).await {
        Ok(k) => k,
        Err(e) => {
            tracing::warn!(kwant_id = %place.kwant_id, error = %e, "couldn't look for a standing yes: the person is asked");
            return Before::Card(Some(OnCard { row, text, extra: None }));
        }
    };
    row.scope = Some(known.scope.clone());
    row.aside = !known.own_turn;
    let extra = match (known.verdict, &known.standing) {
        (Verdict::GoAhead, Some(yes)) => {
            if let Some(told) = go_ahead(state, scope, place, (question, choices), reason, &row, yes).await {
                return Before::WentAhead(told);
            }
            None
        }
        (Verdict::Offer, _) => Some(("offer", offer(&u, &known, &scope.kwant_name))),
        (Verdict::AskAnyway(d), Some(yes)) => Some(("asks_anyway", asks_anyway(yes, d, d.is_the_bots_word(known.tests == u.tests).then_some(scope.kwant_name.as_str())))),
        _ => None,
    };
    Before::Card(Some(OnCard { row, text, extra }))
}

/// The offer on a card: whom it covers and for how long, and what kwant has only from `bot`.
fn offer(u: &Update, known: &Known, bot: &str) -> Value {
    json!({
        "name": u.name,
        "address": u.address,
        "choice": u.yes_choice,
        "yeses": known.yeses,
        "scope": scope_word(&known.scope),
        "covers": known.covers,
        "bot": bot,
        "tests": u.tests.as_str(),
        "days": LASTS_DAYS,
        "a_day": MAX_USES,
    })
}

/// `bot`: whose word the reason is; `None` when kwant knows it itself.
fn asks_anyway(yes: &StandingYes, d: Different, bot: Option<&str>) -> Value {
    json!({
        "name": yes.name,
        "address": yes.address,
        "reason": d.key(),
        "said_by": bot,
        "text": format!("You said not to ask before updating {}. {}", yes.name, d.sentence(bot)),
    })
}

fn scope_word(who: &Who) -> &'static str {
    if who.is_team() {
        "team"
    } else {
        "bot"
    }
}

/// The standing yes as a card or a line shows it. `kwant_id` and `id` are what
/// `DELETE /api/kwants/:kwant_id/always-allowed` with `{id}` takes it back by.
fn shown(yes: &StandingYes, kwant_id: &str) -> Value {
    json!({
        "id": super::always_allowed::row_id(&yes.who, KIND, &yes.address),
        "kwant_id": kwant_id,
        "name": yes.name,
        "address": yes.address,
        "scope": scope_word(&yes.who),
        "covers": yes.covers,
        "since": yes.since,
        "until": yes.until(),
        "taken_back": false,
    })
}

/// "today", "yesterday" or "on Dec 28", as the person's calendar has it.
fn day_words(at: DateTime<Utc>, now: DateTime<Utc>, tz: &str) -> String {
    let local = |t: DateTime<Utc>| crate::routines::local_datetime(tz, t).ok().flatten().unwrap_or(t.naive_utc()).date();
    match (local(now) - local(at)).num_days() {
        0 => "today".into(),
        1 => "yesterday".into(),
        n if n < 300 => format!("on {}", local(at).format("%b %-d")),
        _ => format!("on {}", local(at).format("%b %-d, %Y")),
    }
}

/// Answers the question from standing yes `yes`: it is saved answered, and the chat gets one line.
/// Nobody is notified and nothing is said in the person's name. What the bot hears; `None` when it
/// couldn't be saved or the standing yes no longer holds, and the person is asked.
async fn go_ahead(state: &AppState, scope: &SelfScope, place: &QuestionPlace, (question, choices): (&str, &[String]), reason: QuestionReason<'_>, row: &NewUpdate, yes: &StandingYes) -> Option<String> {
    if scope.cancel.as_ref().is_some_and(|c| c.is_cancelled()) {
        return None;
    }
    let tz = crate::life::sources::person_tz(state).await;
    let day = day_words(yes.since, Utc::now(), &tz);
    let tests = Tests::read(&row.tests)?;
    let text = format!(
        "{} went ahead with updating {} ({}) without asking, and says {}. You allowed that {day}.",
        scope.kwant_name,
        yes.name,
        yes.address,
        tests.said()
    );
    let line = |id: &str| {
        let msg = NewMessage {
            channel_id: place.channel_id.clone(),
            direct_kwant_id: place.direct_kwant_id.clone(),
            sender_role: "system".into(),
            sender_id: "kwnt".into(),
            text,
            reasoning_content: None,
            tool_calls: None,
            tokens_used: 0,
        };
        let meta = json!({"kind": LINE, "question_id": id, "bot": scope.kwant_name, "tests": tests.as_str(), "standing": shown(yes, &place.kwant_id)});
        (msg, MessageExtra { thread_id: place.thread_id.clone(), meta: Some(meta) })
    };
    let (q, saved) = match state.db.create_used_question(place, (question, choices), reason, row, yes, line).await {
        Ok(Some(made)) => made,
        Ok(None) => return None,
        Err(e) => {
            tracing::warn!(kwant_id = %place.kwant_id, error = %e, "couldn't answer from a standing yes: the person is asked");
            return None;
        }
    };
    if let Some(t) = &q.thread_id {
        let _ = state.db.touch_thread(t).await;
    }
    send(state, &saved);
    tracing::info!(question_id = %q.id, kwant_id = %q.kwant_id, "answered from the person's standing yes to this update");
    Some(format!(
        "The person allowed updates of {} without asking, {day}: go ahead with “{}”. Say in your reply what you changed.",
        yes.name,
        q.answer.as_deref().unwrap_or_default()
    ))
}

fn send(state: &AppState, m: &Message) {
    let _ = state.event_sender.send(RuntimeEvent::MessageAdded { message: serde_json::to_value(m).unwrap_or(Value::Null) });
}

// The tap

/// A tap that can't be taken as a standing yes. Unlike a closed question's 409 it has a `code`,
/// and the card stays open.
fn refused(status: StatusCode, code: &str, message: &str) -> Response {
    (status, Json(json!({"error": message, "code": code}))).into_response()
}

/// The card can't take "don't ask again" (any more).
pub fn no_longer() -> Response {
    refused(StatusCode::CONFLICT, "standing_yes_refused", "kwant can’t save “don’t ask again” for this one now. You can still pick an answer.")
}

/// What the person's tap on choice `choice` of open question `q` is saved as: the bot's own yes
/// counts, and with `always` it makes the standing yes, if the card may still offer it. `None` for
/// any other answer. `person`: the caller is the person, never a bot's token.
#[allow(clippy::result_large_err)]
pub async fn tap(state: &AppState, q: &Question, choice: Option<usize>, always: bool, person: bool) -> Result<Option<Tap>, Response> {
    if always && !person {
        return Err(refused(StatusCode::FORBIDDEN, "person_only", "only the person can say that kwant needn't ask"));
    }
    let u = match state.db.asked_update(&q.id).await {
        Ok(Some(u)) if person => u,
        Ok(_) if always => return Err(no_longer()),
        Ok(_) => return Ok(None),
        Err(e) if always => {
            tracing::warn!(question = %q.id, error = %e, "couldn't read what a question updates");
            return Err(refused(StatusCode::SERVICE_UNAVAILABLE, "not_saved", "kwant couldn't save it. Try again"));
        }
        // A plain answer goes through; it just doesn't count
        Err(_) => return Ok(None),
    };
    let yes_choice = usize::try_from(u.update_yes).ok();
    if choice.is_none() || choice != yes_choice {
        return match always {
            true => Err(refused(StatusCode::BAD_REQUEST, "not_the_yes", "“don’t ask again” goes only with the choice that means yes")),
            false => Ok(None),
        };
    }
    let place = QuestionPlace {
        kwant_id: q.kwant_id.clone(),
        channel_id: q.channel_id.clone(),
        direct_kwant_id: q.direct_kwant_id.clone(),
        thread_id: q.thread_id.clone(),
        turn_id: q.turn_id.clone(),
    };
    if !always {
        // While a standing yes covers it, a plain yes is for this update only and counts for
        // nothing: after Take back the count starts at zero
        let covered = state.db.standing_yes_for(&q.kwant_id, &u.update_address).await.map_or(true, |y| y.is_some());
        return Ok((!covered).then_some(Tap { given: None }));
    }
    // Asked in a guarded or an outsider's turn, or offered nothing when it was asked
    if u.standing.is_some() || !offered(state, q).await {
        return Err(no_longer());
    }
    let tests = Tests::read(&u.update_tests).unwrap_or(Tests::Unfinished);
    let asked = Asked { question: &q.question, address: &u.update_address, why_you: q.why_you.as_deref(), tests, guarded: false, at: q.created_at };
    let known = match look(state, &place, &asked).await {
        Ok(k) if k.verdict == Verdict::Offer && Some(k.scope.key()) == u.update_scope => k,
        Ok(_) => return Err(no_longer()),
        Err(e) => {
            tracing::warn!(question = %q.id, error = %e, "couldn't check a standing yes again");
            return Err(refused(StatusCode::SERVICE_UNAVAILABLE, "not_saved", "kwant couldn't save it. Try again"));
        }
    };
    let yes = StandingYes { who: known.scope, covers: known.covers, name: u.update_name, address: u.update_address, since: Utc::now() };
    let card = shown(&yes, &q.kwant_id);
    Ok(Some(Tap { given: Some((yes, card)) }))
}

/// Whether the person saw the offer on `q`'s card.
async fn offered(state: &AppState, q: &Question) -> bool {
    let Some(id) = &q.message_id else { return false };
    let meta = state.db.get_message(id).await.ok().flatten().and_then(|m| serde_json::from_str::<Value>(m.meta.as_deref()?).ok());
    meta.is_some_and(|m| m["offer"].is_object())
}

/// The closed card of a question that just made a standing yes, sent again with it: `standing`.
pub async fn show_given(state: &AppState, q: &Question) -> Option<Value> {
    let m = state.db.get_message(q.message_id.as_deref()?).await.ok().flatten()?;
    send(state, &m);
    let meta: Value = serde_json::from_str(m.meta.as_deref()?).ok()?;
    meta.get("standing").cloned()
}

// Take back

/// The person took back `who`'s standing yes to `address`: the closed card it came from and every
/// line about it say so, now and after a reload.
pub async fn taken_back(state: &AppState, who: &Who, address: &str) {
    match state.db.mark_taken_back(who, address).await {
        Ok(changed) => changed.iter().for_each(|m| send(state, m)),
        Err(e) => tracing::warn!(who = %who.key(), error = %e, "couldn't show a standing yes as taken back"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn address(raw: &str) -> Option<String> {
        clean_address(raw).map(|(a, _)| a)
    }

    #[test]
    fn one_thing_has_one_address() {
        for (same, wants) in [
            (&["https://skyharbor.example", "http://www.SkyHarbor.example/", "https://skyharbor.example/?utm_source=x#top", " https://skyharbor.example. "][..], "skyharbor.example"),
            (&["https://bluebird.example/blog/", "https://bluebird.example/blog"], "bluebird.example/blog"),
            (&["https://bluebird.example:8443/blog"], "bluebird.example:8443/blog"),
            (
                &[
                    "https://www.roblox.com/games/7315550142",
                    "https://www.roblox.com/games/7315550142/Sky-Harbor-Storm-Season",
                    "https://roblox.com/games/7315550142/Sky-Harbor?privateServerLinkCode=1#!/about",
                ],
                "roblox.com/games/7315550142",
            ),
            (&["https://store.steampowered.com/app/440", "https://store.steampowered.com/app/440/Sky_Harbor/"], "store.steampowered.com/app/440"),
        ] {
            for raw in same {
                assert_eq!(address(raw).as_deref(), Some(wants), "{raw}");
            }
        }
        assert_eq!(clean_address("http://www.skyharbor.example/play/").unwrap().1, "http://skyharbor.example/play", "the card's text keeps the scheme");
    }

    #[test]
    fn another_thing_never_has_the_same_address() {
        for (a, b) in [
            ("https://example.com", "https://example.com/blog"),
            ("https://example.com/blog", "https://example.com/blog-2"),
            ("https://example.com/Blog", "https://example.com/blog"),
            ("https://example.com", "https://example.org"),
            ("https://example.com", "https://shop.example.com"),
            ("https://example.com", "https://example.com:8443"),
            ("https://www.roblox.com/games/7315550142", "https://www.roblox.com/games/73155501421"),
            ("https://www.roblox.com/games/7315550142", "https://www.roblox.com/games/7315550143/Sky-Harbor"),
            // Only on those two sites, and only after a number
            ("https://example.com/games/7315550142", "https://example.com/games/7315550142/Sky-Harbor"),
            ("https://roblox.com.example.com/games/1/a", "https://www.roblox.com/games/1"),
            ("https://www.roblox.com/games/start", "https://www.roblox.com/games"),
        ] {
            let (a, b) = (address(a).unwrap(), address(b).unwrap());
            assert_ne!(a, b);
        }
    }

    #[test]
    fn what_is_no_public_address_is_none() {
        for raw in [
            "",
            "skyharbor.example",
            "ftp://skyharbor.example",
            "javascript:alert(1)",
            "file:///etc/passwd",
            "https://robin@skyharbor.example",
            "https://robin:secret@skyharbor.example",
            "https://localhost:3000",
            "https://harbor",
            "https://192.0.2.7/play",
            "https://[2001:db8::1]/",
            "https://game.local",
            // What says which thing it is would be dropped, and two things would be one
            "https://play.example.com/store/apps/details?id=example.skyharbor",
            "https://example.com/watch?v=abc&utm_source=x",
            "https://example.com/#/game/2",
            "https://example.com/#!game/2",
        ] {
            assert_eq!(address(raw), None, "{raw}");
        }
        assert_eq!(address(&format!("https://example.com/{}", "a".repeat(300))), None);
    }

    #[test]
    fn the_field_says_when_to_leave_it_out() {
        let field = field();
        let says = field["description"].as_str().unwrap();
        for part in ["a first publication", "a new episode or post", "something private", "also asks for something else", "changes a price or what people pay"] {
            assert!(says.contains(part), "{part}: {says}");
        }
        assert!(!says.contains("  "), "{says}");
    }

    #[test]
    fn the_field_counts_only_when_every_part_is_right() {
        let good = json!({"name": " Sky Harbor ", "address": "https://www.skyharbor.example/", "yes_choice": 1, "tests": "passed"});
        let u = read(&good, 2).unwrap();
        assert_eq!((u.name.as_str(), u.address.as_str(), u.yes_choice, u.tests), ("Sky Harbor", "skyharbor.example", 1, Tests::Passed));
        for (part, bad) in [
            ("name", json!("")),
            ("name", json!("  ")),
            ("name", json!("n".repeat(41))),
            ("name", json!("Sky\nHarbor")),
            ("name", json!("Sky \u{202e}robraH")),
            ("name", json!("https://skyharbor.example")),
            ("name", json!("www.skyharbor.example")),
            ("name", json!(7)),
            ("address", json!("skyharbor.example")),
            ("address", Value::Null),
            ("yes_choice", json!(2)),
            ("yes_choice", json!(-1)),
            ("yes_choice", json!("1")),
            ("yes_choice", json!(0.5)),
            ("tests", json!("green")),
            ("tests", Value::Null),
        ] {
            let mut v = good.clone();
            v[part] = bad.clone();
            assert_eq!(read(&v, 2), None, "{part}: {bad}");
            v.as_object_mut().unwrap().remove(part);
            assert_eq!(read(&v, 2), None, "without {part}");
        }
        for none in [Value::Null, json!("Sky Harbor"), json!([]), json!({})] {
            assert_eq!(read(&none, 2), None);
        }
        assert!(!field().to_string().contains("kwant"), "the bot isn't told that kwant may answer");
    }

    /// Two yeses before, nothing in the way.
    fn third() -> Facts<'static> {
        Facts { why_you: Some("outside"), tests: Tests::Passed, own_turn: true, held: false, standing: None, yeses: 2, card_came: false }
    }

    #[test]
    fn the_card_offers_it_only_when_all_six_rules_hold() {
        assert_eq!(verdict(&third()), Verdict::Offer);
        assert_eq!(verdict(&Facts { tests: Tests::None, yeses: 7, ..third() }), Verdict::Offer);
        for (rule, f) in [
            ("1: money", Facts { why_you: Some("money"), ..third() }),
            ("1: irreversible", Facts { why_you: Some("irreversible"), ..third() }),
            ("1: secret or sign-in", Facts { why_you: Some("secret_or_signin"), ..third() }),
            ("1: taste", Facts { why_you: Some("taste_no_signal"), ..third() }),
            ("1: no reason", Facts { why_you: None, ..third() }),
            ("1: failed tests", Facts { tests: Tests::Failed, ..third() }),
            ("1: unfinished tests", Facts { tests: Tests::Unfinished, ..third() }),
            ("2: one yes", Facts { yeses: 1, ..third() }),
            ("3: an outsider's or a guarded turn", Facts { own_turn: false, ..third() }),
            ("4: a held push", Facts { held: true, ..third() }),
            ("6: an approval card came too", Facts { card_came: true, ..third() }),
        ] {
            assert_eq!(verdict(&f), Verdict::Ask, "rule {rule}");
        }
        assert_ne!(verdict(&Facts { standing: Some(0), ..third() }), Verdict::Offer, "rule 5: there is one already");
    }

    #[test]
    fn kwant_answers_only_the_same_update() {
        let covered = || Facts { standing: Some(0), yeses: 0, ..third() };
        assert_eq!(verdict(&covered()), Verdict::GoAhead);
        assert_eq!(verdict(&Facts { standing: Some(4), tests: Tests::None, card_came: true, ..covered() }), Verdict::GoAhead);
        for (f, why, says) in [
            (Facts { why_you: Some("money"), ..covered() }, Different::Money, "This time it costs money"),
            (Facts { why_you: Some("irreversible"), ..covered() }, Different::Irreversible, "This time it can’t be undone"),
            (Facts { tests: Tests::Failed, ..covered() }, Different::TestsFailed, "Finn says a test failed"),
            (Facts { tests: Tests::Unfinished, ..covered() }, Different::TestsUnfinished, "Finn says the tests didn’t finish"),
            (Facts { held: true, ..covered() }, Different::HeldPush, "kwant’s review stopped the push"),
            (Facts { standing: Some(5), ..covered() }, Different::UsedUp, "This would be the 6th update today"),
        ] {
            assert_eq!(verdict(&f), Verdict::AskAnyway(why));
            let sentence = why.sentence(Some("Finn"));
            assert!(sentence.contains(says) && sentence.ends_with("so kwant asks."), "{sentence}");
        }
        // Not an update alone, or not the person's turn: the card, without a word about it
        for f in [Facts { why_you: Some("secret_or_signin"), ..covered() }, Facts { why_you: None, ..covered() }, Facts { own_turn: false, ..covered() }] {
            assert_eq!(verdict(&f), Verdict::Ask);
        }
    }

    /// kwant goes by the bot's word for the address and the tests, and no sentence hides that.
    #[test]
    fn the_words_say_who_said_it() {
        for d in [Different::TestsFailed, Different::TestsUnfinished] {
            assert!(d.sentence(Some("Finn")).contains(" Finn says "), "{}", d.sentence(Some("Finn")));
            assert!(d.sentence(None).contains("a check of kwant’s own "), "only when one did: {}", d.sentence(None));
        }
        assert!(Different::Money.is_the_bots_word(false) && Different::TestsFailed.is_the_bots_word(true));
        assert!(!Different::TestsFailed.is_the_bots_word(false) && !Different::HeldPush.is_the_bots_word(true) && !Different::UsedUp.is_the_bots_word(true));
        let yes = StandingYes { who: Who::Bot("b".into()), covers: "Finn".into(), name: "Sky Harbor".into(), address: "skyharbor.example".into(), since: Utc::now() };
        assert_eq!(asks_anyway(&yes, Different::TestsFailed, Some("Finn"))["said_by"], "Finn");
        assert_eq!(asks_anyway(&yes, Different::TestsFailed, None)["said_by"], Value::Null);
        assert_eq!(shown(&yes, "b")["until"], json!(yes.since + chrono::Duration::days(30)));
    }

    #[test]
    fn a_check_of_kwants_own_wins_over_the_bots_word() {
        let checks = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(Tests::Passed.with_checks(&[]), Tests::Passed);
        assert_eq!(Tests::Passed.with_checks(&checks(&["running"])), Tests::Unfinished);
        assert_eq!(Tests::None.with_checks(&checks(&["error"])), Tests::Unfinished);
        assert_eq!(Tests::Passed.with_checks(&checks(&["waiting", "failed"])), Tests::Failed);
        assert_eq!(Tests::Failed.with_checks(&checks(&["running"])), Tests::Failed);
    }

    #[test]
    fn the_day_is_the_persons() {
        let at = |s: &str| DateTime::parse_from_rfc3339(s).unwrap().with_timezone(&Utc);
        let given = at("2026-12-27T23:30:00Z");
        assert_eq!(day_words(given, at("2026-12-27T23:50:00Z"), "UTC"), "today");
        assert_eq!(day_words(given, at("2026-12-28T09:00:00Z"), "UTC"), "yesterday");
        assert_eq!(day_words(given, at("2026-12-28T09:00:00Z"), "Europe/Berlin"), "today");
        assert_eq!(day_words(given, at("2027-01-20T09:00:00Z"), "UTC"), "on Dec 27");
        assert_eq!(day_words(given, at("2028-01-20T09:00:00Z"), "UTC"), "on Dec 27, 2026");
    }
}
