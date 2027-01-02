//! Sticky answers: when a bot in a channel asked the person something and the person replies
//! without an @mention, the reply goes back to that bot instead of being routed afresh. On the live
//! kwant (2026-10-25) Community asked "Which city are you in?", the answer "Munich" was routed to
//! Architect, and Architect set up a routine Community had been asked for.
//!
//! The stickiness ends by itself: only what was said since the person's last message counts, so
//! once the bot has had its answer (and replied without a new question) routing is back to normal.
//! A routine's own text is saved as a "user" message too, but the person didn't write it, so it
//! doesn't end the wait (see [`awaiting_answer`]).

use crate::db::models::{Kwant, Message};
use crate::db::questions::Question;
use crate::drivers::{from_routine, ROUTINE_RUN_KEY};
use chrono::{DateTime, Utc};

/// The bot among `members` a saved message is from. Replies are saved under the bot's name and some
/// lines under its id, so both count. A name two of them share is nobody's.
pub fn speaker<'a>(members: &'a [Kwant], sender_id: &str) -> Option<&'a Kwant> {
    if let Some(k) = members.iter().find(|k| k.id == sender_id) {
        return Some(k);
    }
    let mut named = members.iter().filter(|k| k.name == sender_id);
    named.next().filter(|_| named.next().is_none())
}

/// The newest bot message in `recent` (oldest first) that isn't part of a routine's run: who spoke
/// last in #general, where a routine's post says nothing about whom the person writes to next. A
/// message is a run's when it carries the run's id, or when a routine's text is the last "user"
/// line before it (a teammate the routine's bot handed on to) and it isn't a routed reply to the
/// person that only finished after that text.
pub fn last_speaker_outside_routines(recent: &[Message]) -> Option<&Message> {
    (0..recent.len()).rev().find(|&i| recent[i].sender_role == "kwant" && !of_a_run(recent, i)).map(|i| &recent[i])
}

/// Whether the bot message `recent[i]` is part of a routine's run (see [`last_speaker_outside_routines`]).
fn of_a_run(recent: &[Message], i: usize) -> bool {
    let meta = meta_of(&recent[i]);
    meta[ROUTINE_RUN_KEY].is_string()
        || (meta["routing"].is_null() && recent[..i].iter().rev().find(|m| m.sender_role == "user").is_some_and(from_routine))
}

/// The bot message a bare yes, no, thanks or go-ahead in #general is about
/// ([`super::team::is_go_ahead`]): the newest one, a routine's post included, since that bot may be
/// waiting for exactly this. A bot still waiting for the person's answer comes first: one with an open
/// card or a gathered list since the person last wrote, else one whose question only routines' posts
/// followed, else one whose offer ("Shall I continue?") only routines' posts without an offer followed.
pub fn last_speaker_for_a_go_ahead<'a>(recent: &'a [Message], members: &[Kwant]) -> Option<&'a Message> {
    let wrote = recent.iter().rposition(|m| m.sender_role == "user" && !from_routine(m)).map_or(0, |i| i + 1);
    let said = || (0..recent.len()).rev().filter(|&i| recent[i].sender_role == "kwant");
    let since = || said().take_while(|&i| i >= wrote);
    let card = since().find(|&i| open_card(&recent[i]) || !meta_of(&recent[i])["consolidated_asks"].is_null());
    // The newest one that `waits`, past routines' posts that don't
    let past_runs = |waits: fn(&Message, &[Kwant]) -> bool| {
        since().find(|&i| waits(&recent[i], members) || !of_a_run(recent, i)).filter(|&i| waits(&recent[i], members))
    };
    card.or_else(|| past_runs(asks)).or_else(|| past_runs(offers)).or_else(|| said().next()).map(|i| &recent[i])
}

fn meta_of(m: &Message) -> serde_json::Value {
    m.meta.as_deref().and_then(|m| serde_json::from_str(m).ok()).unwrap_or_default()
}

/// Whether `m` is an `ask_user` card nobody answered yet.
fn open_card(m: &Message) -> bool {
    let meta = meta_of(m);
    meta["kind"] == "ask_user" && meta["status"] == "open"
}

/// Whether `m` ends by asking the person something, and isn't handing on to a teammate with an @mention.
fn asks(m: &Message, members: &[Kwant]) -> bool {
    asks_the_person(&m.text) && !hands_on(m, members)
}

/// Whether `m` ends by offering the person to do something ([`OFFERS`]), and isn't handing on.
fn offers(m: &Message, members: &[Kwant]) -> bool {
    questions(last_line(&m.text)).iter().any(|q| has_phrase(q, OFFERS)) && !hands_on(m, members)
}

/// Whether the last line of `m` hands on to a teammate with an @mention.
fn hands_on(m: &Message, members: &[Kwant]) -> bool {
    members.iter().any(|k| crate::router::handoff_targets(last_line(&m.text), &[k.name.as_str()]).contains(&0))
}

/// The bot waiting for the person's answer, and the open `ask_user` question it waits on (if it
/// asked with one).
#[derive(Debug, Clone)]
pub struct Awaiting<'a> {
    pub kwant: &'a Kwant,
    pub question_id: Option<String>,
    /// It asked with an `ask_user` question or card. A plain reply ending in "?" is weaker: a
    /// confident router pick of another bot wins over it ([`yields_to_route`]).
    pub card: bool,
    /// Where the messages that counted start in `recent`: right after the person's last one.
    pub from: usize,
}

impl PartialEq for Awaiting<'_> {
    fn eq(&self, other: &Self) -> bool {
        self.kwant.id == other.kwant.id && self.question_id == other.question_id && self.card == other.card
    }
}

/// The bot waiting for the person's answer in a chat, if any. `recent` is the chat oldest first,
/// without the message being routed; `open` are the chat's open `ask_user` questions. Only what
/// came after the person's last message counts:
/// 0. a list that gathered several bots' questions into one (`meta.consolidated_asks`, see
///    `server::asks`): its bot gets the answer and passes it on;
/// 1. the newest open `ask_user` question asked since then by one of `members`, or the one that
///    message left open (`server::stage_engine::KEPT_KEY`);
/// 2. else the last bot message since then, when it is an `ask_user` card or ends by asking
///    something (and isn't handing on to a teammate with an @mention).
///
/// A routine that ran since then doesn't end the wait, unless a bot other than the asker has posted
/// after the routine's text: the person may be commenting on that, so only what came after the
/// newest routine counts, as if the person had written it.
pub fn awaiting_answer<'a>(recent: &[Message], open: &[Question], members: &'a [Kwant]) -> Option<Awaiting<'a>> {
    let last_user = recent.iter().rposition(|m| m.sender_role == "user");
    if last_user.is_some_and(|i| from_routine(&recent[i])) {
        let wrote = recent.iter().rposition(|m| m.sender_role == "user" && !from_routine(m));
        // `recent` is only the chat's newest messages. When the person wrote none of them, a
        // question older than all of them may be one they already wrote after.
        let since = recent[wrote.unwrap_or(0)].created_at;
        let asked = awaiting_since(recent, wrote.map_or(0, |i| i + 1), since, open, members);
        if let Some((a, _)) = asked.filter(|(a, at)| !another_bot_spoke(&recent[a.from..], *at, a.kwant, members)) {
            return Some(a);
        }
    }
    let since = last_user.and_then(|i| recent[i].created_at);
    awaiting_since(recent, last_user.map_or(0, |i| i + 1), since, open, members).map(|(a, _)| a)
}

/// Whether a bot other than `asker` posted after a routine that ran once `asker` had asked (`at`).
fn another_bot_spoke(tail: &[Message], at: Option<DateTime<Utc>>, asker: &Kwant, members: &[Kwant]) -> bool {
    tail.iter()
        .skip_while(|m| !(from_routine(m) && m.created_at >= at))
        .any(|m| m.sender_role == "kwant" && speaker(members, &m.sender_id).is_none_or(|k| k.id != asker.id))
}

/// [`awaiting_answer`] counting only `recent[from..]` and the questions asked at `since` or later,
/// with when the bot asked.
fn awaiting_since<'a>(
    recent: &[Message],
    from: usize,
    since: Option<DateTime<Utc>>,
    open: &[Question],
    members: &'a [Kwant],
) -> Option<(Awaiting<'a>, Option<DateTime<Utc>>)> {
    let member = |id: &str| members.iter().find(|k| k.id == id);
    let tail = &recent[from..];

    let gathered = tail.iter().rev().find_map(|m| {
        let meta = serde_json::from_str::<serde_json::Value>(m.meta.as_deref()?).ok()?;
        let id = meta.get("consolidated_asks")?["kwant_id"].as_str()?.to_string();
        Some((member(&id)?, m.created_at))
    });
    if let Some((kwant, at)) = gathered {
        return Some((Awaiting { kwant, question_id: None, card: true, from }, at));
    }

    // A card the person's last message left open waits on, as if asked again after it
    let kept = from.checked_sub(1).map(|i| meta_of(&recent[i])[crate::server::stage_engine::KEPT_KEY].clone()).unwrap_or_default();
    let asked = open
        .iter()
        .filter(|q| q.status == "open" && (since.is_none_or(|t| q.created_at >= t) || kept == q.id.as_str()))
        .filter_map(|q| member(&q.kwant_id).map(|k| (q.created_at, k, q)))
        .max_by_key(|(at, _, _)| *at);
    if let Some((at, kwant, q)) = asked {
        return Some((Awaiting { kwant, question_id: Some(q.id.clone()), card: true, from }, Some(at)));
    }

    let last_bot = tail.iter().rev().find(|m| m.sender_role == "kwant")?;
    let k = speaker(members, &last_bot.sender_id)?;
    let card = open_card(last_bot);
    (card || asks(last_bot, members)).then_some((Awaiting { kwant: k, question_id: None, card, from }, last_bot.created_at))
}

/// What bots other than the asker said in a chat after a card ([`others_since`]).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Others {
    /// One of them asked the person something: a bare "Yes" may be the answer to that.
    pub asked: bool,
    /// Words of the person left the card open (`server::stage_engine::KEPT_KEY`) and one of them spoke
    /// after that: what comes next may be about what it said, however much was written in between.
    pub went_on: bool,
}

/// What bots other than the one that asked `card` said after it. `page`: the chat's messages before the
/// person's new one, oldest first. Only the order of the messages says what came after the card, as
/// their times are whole seconds; its time counts when it isn't on the page.
pub fn others_since(page: &[Message], card: &Question, members: &[Kwant]) -> Others {
    let at = match page.iter().position(|m| card.message_id.as_deref() == Some(m.id.as_str())) {
        Some(i) => i + 1,
        None => page.iter().position(|m| m.created_at.is_none_or(|t| t.timestamp() >= card.created_at.timestamp())).unwrap_or(page.len()),
    };
    let tail = &page[at..];
    let other = |m: &Message| m.sender_role == "kwant" && speaker(members, &m.sender_id).is_none_or(|k| k.id != card.kwant_id);
    let kept = |m: &Message| crate::drivers::from_person(m) && meta_of(m)[crate::server::stage_engine::KEPT_KEY] == card.id.as_str();
    Others {
        asked: tail.iter().any(|m| other(m) && waits_for_a_word(m, members)),
        went_on: tail.iter().skip_while(|m| !kept(m)).any(other),
    }
}

/// Whether `m` ends with something a bare "Yes" can answer: any question in its last two paragraphs, as
/// the choices or a reason may stand under it, or a last line that offers something ("say yes and I'll
/// ...", "let me know if ..."). A `Done:` line doesn't count as the end. Not a card that is answered
/// already, and not a question to a teammate.
fn waits_for_a_word(m: &Message, members: &[Kwant]) -> bool {
    const OFFERS: [&str; 8] =
        ["let me know if", "let me know whether", "if you want", "if you'd like", "if you’d like", "if you like", "say the word", "please confirm"];
    let meta = meta_of(m);
    if meta["kind"] == "ask_user" && meta["status"] != "open" {
        return false;
    }
    let done = |l: &str| l.trim_start_matches('*').to_lowercase().starts_with("done:");
    let to_a_teammate = |l: &str| members.iter().any(|k| crate::router::handoff_targets(l, &[k.name.as_str()]).contains(&0));
    let (mut paragraphs, mut between) = (0, true);
    let mut end = m.text.lines().rev().map(str::trim).filter(|l| !done(l)).take_while(|l| {
        paragraphs += usize::from(between && !l.is_empty());
        between = l.is_empty();
        paragraphs <= 2
    });
    let Some(last) = end.find(|l| !l.is_empty()) else { return false };
    // "Yes, the tests are green." answers, "Say yes and I'll ..." asks
    let says_yes = last.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).skip(1).any(|w| w.eq_ignore_ascii_case("yes"));
    let offers = (says_yes || has_phrase(last, &OFFERS)) && !to_a_teammate(last);
    offers || std::iter::once(last).chain(end).any(|l| !questions(l).is_empty() && !to_a_teammate(l))
}

/// Whether a plain-text ask should give way to the router's pick: the router named another bot
/// on a clear match (a role's words, a bot's name, Laya's confident pick, or a message like one
/// the person already sent to that bot). A greeting, a
/// small reply or no match ("lead", "last", "several") stays with the bot that asked.
pub fn yields_to_route(awaiting: &Awaiting<'_>, route: &crate::router::team::ChannelRoute) -> bool {
    !awaiting.card
        && route.kwant_id != awaiting.kwant.id
        && matches!(route.basis.as_str(), "skills" | "keywords" | "learned")
        && route.fit >= crate::router::team::ROUTE_AT
}

/// Whether the last line of `text` asks the person something real: a question on it that isn't
/// only a polite closer ("Anything else?", "Want me to also add a chart?").
pub fn asks_the_person(text: &str) -> bool {
    questions(last_line(text)).iter().any(|q| !is_closer(q))
}

/// The question the last line of `text` asks the person, if it asks one (see [`asks_the_person`]).
pub fn person_question(text: &str) -> Option<String> {
    questions(last_line(text)).into_iter().rev().find(|q| !is_closer(q)).map(|q| q.trim().to_string())
}

/// Every question the last line of `text` asks the person, on one line, if it asks any (see
/// [`asks_the_person`]).
pub fn person_questions(text: &str) -> Option<String> {
    let asked: Vec<String> = questions(last_line(text)).into_iter().filter(|q| !is_closer(q)).map(|q| q.trim().to_string()).collect();
    (!asked.is_empty()).then(|| asked.join(" "))
}

/// Closing offers that end a finished answer rather than wait for one. Matched on the question
/// sentence alone, so "Which city are you in? Anything else?" still asks.
const CLOSERS: &[&str] = &[
    "anything else",
    "anything more",
    "help with anything",
    "help you with anything",
    "want me to also",
    "would you like me to also",
    "shall i also",
    "should i also",
    "should i continue",
    "shall i continue",
    "should i keep going",
    "let me know",
    "help further",
    "help you further",
    "anything further",
    "need more help",
    "need any more help",
    "need further help",
    "any other questions",
    "else i can help",
    "else i can do",
    "else can i help",
    "else can i do",
];

/// The [`CLOSERS`] that offer to do something, so a bare "yes" can be the answer to one: not
/// "Anything else?" or "Let me know". Only [`last_speaker_for_a_go_ahead`] tells them apart.
const OFFERS: &[&str] = &[
    "want me to also",
    "would you like me to also",
    "shall i also",
    "should i also",
    "should i continue",
    "shall i continue",
    "should i keep going",
];

pub fn is_closer(question: &str) -> bool {
    has_phrase(question, CLOSERS)
}

/// Whether `question` has one of `phrases` in it, whatever its case and punctuation.
fn has_phrase(question: &str, phrases: &[&str]) -> bool {
    let q: String = question
        .chars()
        .map(|c| if c.is_alphanumeric() || c == '\'' || c == '’' { c.to_ascii_lowercase() } else { ' ' })
        .collect();
    let q = q.split_whitespace().collect::<Vec<_>>().join(" ");
    phrases.iter().any(|p| q.contains(p))
}

/// The question sentences on one line: each runs from the last sentence end to a "?" that ends a
/// sentence (see [`ends_with_question`]).
fn questions(line: &str) -> Vec<String> {
    let chars: Vec<char> = line.chars().collect();
    let mut out = Vec::new();
    let mut start = 0;
    for (i, &c) in chars.iter().enumerate() {
        let ends = chars.get(i + 1).is_none_or(|n| n.is_whitespace() || "*_)\"'”’`".contains(*n));
        if ends && "?.!".contains(c) {
            if c == '?' {
                out.push(chars[start..=i].iter().collect());
            }
            start = i + 1;
        }
    }
    out
}

/// The last non-empty line of `text`.
fn last_line(text: &str) -> &str {
    text.lines().rev().map(str::trim).find(|l| !l.is_empty()).unwrap_or("")
}

/// Whether the last line of `text` asks something: a sentence on it ends with "?" (a "?" inside a
/// link's query string doesn't count).
pub fn ends_with_question(text: &str) -> bool {
    let line = last_line(text);
    let chars: Vec<char> = line.chars().collect();
    chars.iter().enumerate().any(|(i, &c)| {
        c == '?' && chars.get(i + 1).is_none_or(|n| n.is_whitespace() || "*_)\"'”’`".contains(*n))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{Duration, TimeZone, Utc};

    fn bot(id: &str) -> Kwant {
        Kwant {
            prompt_mode: Default::default(),
            memory_mode: Default::default(),
            browser_mode: Default::default(),
            space_id: crate::db::spaces::DEFAULT_SPACE_ID.into(),
            id: id.into(),
            name: id.into(),
            title: String::new(),
            persona_prompt: String::new(),
            soul: String::new(),
            avatar_sprite: String::new(),
            driver_type: "api".into(),
            preferred_model: "auto".into(),
            temperature: 0.7,
            max_tokens: 4096,
            level: 1,
            turns_completed: 0,
            created_at: None,
        }
    }

    fn msg(at: i64, role: &str, sender: &str, text: &str) -> Message {
        Message {
            id: format!("m{at}"),
            channel_id: Some("c".into()),
            direct_kwant_id: None,
            sender_role: role.into(),
            sender_id: sender.into(),
            text: text.into(),
            reasoning_content: None,
            tool_calls: None,
            tokens_used: 0,
            created_at: Some(t(at)),
            thread_id: None,
            meta: None,
            results: None,
            reply_to_message_id: None,
            reaction: None,
            reply_to: None,
        }
    }

    fn t(at: i64) -> chrono::DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 10, 25, 22, 0, 0).unwrap() + Duration::seconds(at)
    }

    fn question(at: i64, kwant: &str, status: &str) -> Question {
        Question {
            id: format!("q{at}"),
            kwant_id: kwant.into(),
            channel_id: Some("c".into()),
            direct_kwant_id: None,
            thread_id: None,
            turn_id: None,
            question: "Which city?".into(),
            choices: "[]".into(),
            status: status.into(),
            answer: None,
            message_id: None,
            created_at: t(at),
            answered_at: None,
            why_you: None,
            checked: None,
            answered_via: None,
            closed_reason: None,
        }
    }

    fn members() -> Vec<Kwant> {
        vec![bot("Architect"), bot("Community"), bot("Analyst")]
    }

    /// The live case: Community asked for the city, the person's "Munich" belongs to Community.
    #[test]
    fn an_answer_goes_back_to_the_bot_that_asked() {
        let m = members();
        let chat = [
            msg(0, "user", "user", "Every morning send me an overview of my day at 7:00"),
            msg(10, "kwant", "Community", "Happy to set that up. **Which city are you in?**"),
        ];
        assert_eq!(awaiting_answer(&chat, &[], &m).map(|a| a.kwant.id.as_str()), Some("Community"));
    }

    /// review-card-takes-a-question: the person asked something about an open card instead of
    /// answering it. The card waits on, so what they write next can answer it; a newer one wins.
    #[test]
    fn a_card_their_last_message_left_open_still_waits() {
        let m = members();
        let mut asked = msg(20, "user", "user", "which ones?");
        let chat = |asked: Message| [msg(10, "kwant", "Architect", "It found two things."), asked, msg(30, "kwant", "Architect", "The retry and the title.")];
        let open = [question(5, "Architect", "open"), question(6, "Analyst", "open")];
        assert_eq!(awaiting_answer(&chat(asked.clone()), &open, &m), None, "an older card alone doesn't");
        asked.meta = Some(r#"{"kept_card":"q5"}"#.into());
        let a = awaiting_answer(&chat(asked.clone()), &open, &m).expect("the card waits");
        assert_eq!((a.kwant.id.as_str(), a.question_id.as_deref(), a.card), ("Architect", Some("q5"), true));
        let newer = [question(5, "Architect", "open"), question(25, "Analyst", "open")];
        assert_eq!(awaiting_answer(&chat(asked.clone()), &newer, &m).map(|a| a.kwant.id.as_str()), Some("Analyst"));
        let closed = [question(5, "Architect", "answered")];
        assert_eq!(awaiting_answer(&chat(asked), &closed, &m), None);
    }

    /// a-plans-ok-is-only-an-ok: what another bot said after a card, by the order of the messages.
    #[test]
    fn another_bots_question_after_a_card_counts_until_it_is_no_question() {
        let m = members();
        let mut q = question(10, "Architect", "open");
        q.message_id = Some("m10".into());
        let card = msg(10, "kwant", "Architect", "The plan is ready.");
        let asked = |who: &str, text: &str| others_since(&[card.clone(), msg(10, "kwant", who, text)], &q, &m).asked;
        for text in ["Shall I delete the old branch?", "On 8080. Anything else?", "Delete it?\nDone: checked.", "Say yes and I'll delete it.",
            "Let me know if you want me to delete it.", "If you’d like, I can delete it too.", "Shall I delete it?\n\nIt has 3 commits.\n\nDone: checked.",
            "Shall I delete it?\n- Delete it\n- Keep it",
        ] {
            assert!(asked("Community", text), "{text}");
            assert!(!asked("Architect", text), "the bot that asked: {text}");
        }
        for text in ["Noted.", "Yes, the tests are green.", "Why did it fail?\n\nThe port was taken.\n\nIt works now.", "@Analyst can you check the docs?"] {
            assert!(!asked("Community", text), "{text}");
        }
        let before = [msg(10, "kwant", "Community", "Shall I delete it?"), card.clone()];
        assert_eq!(others_since(&before, &q, &m), Others::default(), "the same second, but before the card");
        let mut answered = msg(11, "kwant", "Community", "Which week?");
        answered.meta = Some(r#"{"kind":"ask_user","status":"answered"}"#.into());
        assert!(!others_since(&[card.clone(), answered], &q, &m).asked, "a card that is answered already");
        let mut kept = msg(12, "user", "user", "what does step 3 mean?");
        kept.meta = Some(r#"{"kept_card":"q10"}"#.into());
        let on = |who: &str| others_since(&[card.clone(), kept.clone(), msg(13, "kwant", who, "The export.")], &q, &m);
        assert_eq!(on("Community"), Others { asked: false, went_on: true });
        assert_eq!(on("Architect"), Others::default());
        let more = [card.clone(), kept.clone(), msg(13, "kwant", "Community", "The export."), msg(14, "user", "user", "thanks")];
        assert!(others_since(&more, &q, &m).went_on, "also once the person wrote again");
    }

    /// Two bots asked, the lead gathered both into one list: the answer goes to the lead,
    /// not to whichever card is newest.
    #[test]
    fn an_answer_to_a_gathered_list_goes_to_its_lead() {
        let m = members();
        let mut list = msg(30, "kwant", "Architect", "Two things I need from you:\n1. Community: which city?\n2. Analyst: which week?");
        list.meta = Some(r#"{"consolidated_asks":{"kwant_id":"Architect","askers":["Community","Analyst"]}}"#.into());
        let chat = [
            msg(0, "user", "user", "Plan the launch"),
            msg(10, "kwant", "Community", "Which city are you in?"),
            msg(20, "kwant", "Analyst", "Which week should I chart?"),
            list,
        ];
        let open = [question(25, "Analyst", "open")];
        let a = awaiting_answer(&chat, &open, &m).expect("someone waits");
        assert_eq!((a.kwant.id.as_str(), a.question_id, a.card), ("Architect", None, true));
        // Without the list, the newest open card wins as before
        let a = awaiting_answer(&chat[..3], &open, &m).expect("someone waits");
        assert_eq!(a.kwant.id, "Analyst");
    }

    #[test]
    fn the_question_asked_is_the_last_real_one() {
        assert_eq!(person_question("Done.\nWhich city are you in? Anything else?").as_deref(), Some("Which city are you in?"));
        assert_eq!(person_question("Done. Anything else?"), None);
        assert_eq!(person_question("Which week?\nI'll start once you say."), None);
    }

    #[test]
    fn every_real_question_of_the_last_line_is_told() {
        let line = "Which week?\n**Open:** May I publish it? And may I tell the list? Until then it stays a draft. Anything else?";
        assert_eq!(person_questions(line).as_deref(), Some("**Open:** May I publish it? And may I tell the list?"));
        for none in ["Done. Anything else?", "Which week?\nI'll start once you say.", "It is at https://example.com/?a=1 now.", ""] {
            assert_eq!(person_questions(none), None, "{none}");
            assert!(!asks_the_person(none), "{none}");
        }
    }

    fn after(reply: &str) -> Option<String> {
        let m = members();
        let chat = [msg(0, "user", "user", "chart last week's signups"), msg(10, "kwant", "Analyst", reply)];
        awaiting_answer(&chat, &[], &m).map(|a| a.kwant.id.clone())
    }

    /// Rigel's #70 review: a finished answer ending in a polite closer trapped the person's next,
    /// unrelated request on the same bot.
    #[test]
    fn closing_questions_dont_stick() {
        for closer in [
            "Here's the chart.\n\nAnything else?",
            "Here's the chart.\n\nWant me to also add a chart?",
            "Done for now. Should I continue?",
            "Here's the chart.\n\nIs there anything else I can help with?",
            "Here's the chart.\n\n**Anything more?**",
            "Here's the chart. Let me know if you need anything else?",
            "Is there anything else I can help you with today?",
            "Would you like me to also send it to the team?",
            "Shall I continue?",
            "Happy to help further?",
            "Here's the chart.\n\nNeed anything else?",
            "Can I help you further with this?",
            "Need any more help with the chart?",
            "Any other questions?",
            "Is there something else I can help with?",
            "What else can I do for you?",
        ] {
            assert_eq!(after(closer), None, "{closer:?}");
        }
    }

    #[test]
    fn a_real_question_still_sticks() {
        for ask in [
            "Happy to.\n\nWhich city are you in?",
            "Which city are you in? Anything else?",
            "Done. Which week should I compare it with?",
            "Should I use DWD or the Met Office?",
        ] {
            assert_eq!(after(ask).as_deref(), Some("Analyst"), "{ask:?}");
        }
        assert!(asks_the_person("Want the metric version? (I can switch.)"));
        assert!(!asks_the_person("Anything else? Let me know."));
    }

    fn route(kwant: &str, basis: &str) -> crate::router::team::ChannelRoute {
        crate::router::team::ChannelRoute {
            kwant_id: kwant.into(),
            reason: String::new(),
            fallback: false,
            matched_terms: vec![],
            basis: basis.into(),
            fit: 1.0,
            choices: vec![],
        }
    }

    /// A plain "…?" gives way to a clear match for another bot; a card or open question never does,
    /// and a greeting, a tie or no match stays with the asker.
    #[test]
    fn a_clear_match_for_another_bot_wins_over_a_plain_question() {
        let m = members();
        let chat = [msg(0, "user", "user", "set up my mornings"), msg(10, "kwant", "Community", "Which city are you in?")];
        let a = awaiting_answer(&chat, &[], &m).unwrap();
        assert!(!a.card);
        assert!(yields_to_route(&a, &route("Analyst", "keywords")));
        assert!(yields_to_route(&a, &route("Analyst", "skills")));
        assert!(yields_to_route(&a, &route("Analyst", "learned")), "the person sent one like it to Analyst before");
        for basis in ["lead", "last", "several", "team", "only"] {
            assert!(!yields_to_route(&a, &route("Analyst", basis)), "{basis}");
        }
        assert!(!yields_to_route(&a, &route("Community", "keywords")), "the router agrees with the asker");

        let open = [question(10, "Community", "open")];
        let a = awaiting_answer(&chat, &open, &m).unwrap();
        assert!(a.card && !yields_to_route(&a, &route("Analyst", "keywords")), "an open question always sticks");
        let mut card = msg(10, "kwant", "Community", "Pick a source");
        card.meta = Some(r#"{"kind":"ask_user","status":"open"}"#.into());
        let chat = [msg(0, "user", "user", "weather"), card];
        let a = awaiting_answer(&chat, &[], &m).unwrap();
        assert!(a.card && !yields_to_route(&a, &route("Analyst", "skills")), "an open card always sticks");
    }

    #[test]
    fn an_open_ask_user_question_wins_over_a_later_bot_message() {
        let m = members();
        let chat = [
            msg(0, "user", "user", "plan the launch"),
            msg(5, "kwant", "Community", "Which city are you in?\n\nChoices: Munich · Berlin"),
            msg(9, "kwant", "Analyst", "Here are the numbers."),
        ];
        let open = [question(5, "Community", "open")];
        let a = awaiting_answer(&chat, &open, &m).unwrap();
        assert_eq!((a.kwant.id.as_str(), a.question_id.as_deref()), ("Community", Some("q5")));
        // A question from before the person's last message was already answered in chat
        let open = [question(-5, "Community", "open")];
        assert_eq!(awaiting_answer(&chat, &open, &m), None, "Analyst's last line asks nothing");
        // An answered question doesn't count
        let open = [question(5, "Community", "answered")];
        assert_eq!(awaiting_answer(&chat, &open, &m), None);
    }

    #[test]
    fn an_open_question_card_counts_without_a_question_mark() {
        let m = members();
        let mut card = msg(5, "kwant", "Analyst", "Pick a source\n\nChoices: DWD · Met Office");
        card.meta = Some(r#"{"kind":"ask_user","status":"open"}"#.into());
        let chat = [msg(0, "user", "user", "weather please"), card];
        assert_eq!(awaiting_answer(&chat, &[], &m).map(|a| a.kwant.id.as_str()), Some("Analyst"));
    }

    /// Bots whose id differs from their name, as every real one.
    fn named() -> Vec<Kwant> {
        [("k-1", "Painter"), ("k-2", "Printer"), ("k-3", "Planner")]
            .map(|(id, name)| Kwant { name: name.into(), ..bot(id) })
            .into()
    }

    #[test]
    fn a_line_is_its_bots_by_id_or_by_name_but_not_by_a_shared_name() {
        let mut m = named();
        assert_eq!(speaker(&m, "k-2").map(|k| k.id.as_str()), Some("k-2"));
        assert_eq!(speaker(&m, "Printer").map(|k| k.id.as_str()), Some("k-2"));
        assert_eq!(speaker(&m, "Stranger").map(|k| k.id.as_str()), None);
        m[2].name = "Printer".into();
        assert_eq!(speaker(&m, "Printer").map(|k| k.id.as_str()), None, "two bots share it");
        assert_eq!(speaker(&m, "k-3").map(|k| k.id.as_str()), Some("k-3"));
    }

    #[test]
    fn a_question_saved_under_the_bots_name_sticks() {
        let m = named();
        let chat = [msg(0, "user", "user", "make a poster"), msg(10, "kwant", "Painter", "Which colour should it be?")];
        assert_eq!(awaiting_answer(&chat, &[], &m).map(|a| a.kwant.id.as_str()), Some("k-1"));
    }

    /// The person's request, Painter's card (`q10`), then a routine at 20 and `after`.
    fn after_a_routine(after: &[(i64, &str, &str)]) -> Option<(String, Option<String>)> {
        let m = named();
        let mut chat = vec![
            msg(0, "user", "user", "make a poster"),
            msg(10, "kwant", "Painter", "Which colour?\n\nChoices: Blue · Green"),
            msg(20, "user", "Routine: Poster check", "Check whether the poster can go on."),
        ];
        chat.extend(after.iter().map(|(at, who, text)| msg(*at, if who.starts_with("Routine: ") { "user" } else { "kwant" }, who, text)));
        awaiting_answer(&chat, &[question(10, "k-1", "open")], &m).map(|a| (a.kwant.id.clone(), a.question_id))
    }

    #[test]
    fn a_routine_doesnt_end_the_wait_unless_another_bot_spoke_after_it() {
        let painter = Some(("k-1".to_string(), Some("q10".to_string())));
        assert_eq!(after_a_routine(&[]), painter);
        assert_eq!(after_a_routine(&[(30, "Painter", "Still waiting.")]), painter);
        assert_eq!(after_a_routine(&[(30, "Painter", "Still waiting."), (40, "Routine: Poster check", "Check again."), (50, "Painter", "Same.")]), painter);
        assert_eq!(after_a_routine(&[(30, "Printer", "The daily print is done.")]), None);
        // Any routine since the ask, not only the newest
        assert_eq!(after_a_routine(&[(30, "Printer", "Done."), (40, "Routine: Poster check", "Check again."), (50, "Painter", "Same.")]), None);
        // Printer's own question after the routine is the one waiting
        assert_eq!(after_a_routine(&[(30, "Printer", "Which paper should I use?")]), Some(("k-2".into(), None)));
    }

    #[test]
    fn a_routines_run_doesnt_speak_last_outside_its_routine() {
        let last = |chat: &[Message]| last_speaker_outside_routines(chat).map(|m| m.id.clone());
        let with = |mut m: Message, meta: &str| {
            m.meta = Some(meta.into());
            m
        };
        let asked = msg(0, "user", "user", "make a poster");
        let answer = msg(10, "kwant", "Painter", "Here it is.");
        let routine = msg(20, "user", "Routine: Morning print", "Print the daily sheet.");
        let run = with(msg(30, "kwant", "Printer", "Printed."), r#"{"routine_run":"r1"}"#);
        assert_eq!(last(&[asked.clone(), answer.clone()]), Some("m10".into()));
        assert_eq!(last(&[routine.clone(), run.clone()]), None);
        assert_eq!(last(&[asked.clone(), answer.clone(), routine.clone(), run.clone()]), Some("m10".into()));
        // A teammate the routine's bot handed on to is part of the run too
        assert_eq!(last(&[asked.clone(), answer, routine.clone(), run.clone(), msg(40, "kwant", "Painter", "Checked.")]), Some("m10".into()));
        // A reply to the person that finished after the routine's text is an ordinary one
        let late = with(msg(40, "kwant", "Painter", "Here it is."), r#"{"routing":{"basis":"keywords"}}"#);
        assert_eq!(last(&[asked.clone(), routine.clone(), run.clone(), late]), Some("m40".into()));
        // The person wrote while the routine ran: its reply is still the run's
        assert_eq!(last(&[routine, asked, run]), None);
    }

    #[test]
    fn a_go_ahead_goes_to_the_newest_post_unless_a_bot_still_waits() {
        let m = named();
        let last = |chat: &[Message]| last_speaker_for_a_go_ahead(chat, &m).map(|m| m.id.clone());
        let with = |mut m: Message, meta: &str| {
            m.meta = Some(meta.into());
            m
        };
        let run = |at: i64, who: &str, text: &str| with(msg(at, "kwant", who, text), r#"{"routine_run":"r1"}"#);
        let you = msg(0, "user", "user", "make a poster");
        let answer = msg(10, "kwant", "Painter", "Here it is.");
        let asked = msg(10, "kwant", "Painter", "Which colour should it be?");
        let routine = msg(20, "user", "Routine: Morning print", "Print the daily sheet.");
        let post = run(30, "Printer", "I will print it once you agree.");
        let offer = run(30, "Printer", "It is ready. Shall I continue?");
        assert_eq!(last(&[you.clone(), answer.clone()]), Some("m10".into()));
        assert_eq!(last(&[you.clone(), answer.clone(), routine.clone(), post.clone()]), Some("m30".into()));
        assert_eq!(last(&[you.clone(), answer.clone(), routine.clone(), offer]), Some("m30".into()));
        assert_eq!(last(&[routine.clone(), post.clone()]), Some("m30".into()));
        // A bot that asked first still waits, also one another routine's bot posted after
        assert_eq!(last(&[you.clone(), asked.clone(), routine.clone(), post.clone()]), Some("m10".into()));
        let paper = run(30, "Printer", "Which paper should I use?");
        let plan = msg(40, "user", "Routine: Plan", "Check the plan.");
        assert_eq!(last(&[you.clone(), answer.clone(), routine.clone(), paper, plan, run(50, "Planner", "All set.")]), Some("m30".into()));
        // ...unless the person wrote since, or a bot spoke after it outside a routine
        let wrote = msg(15, "user", "user", "leave it for now");
        assert_eq!(last(&[you.clone(), asked.clone(), wrote, routine.clone(), post.clone()]), Some("m30".into()));
        let after = msg(15, "kwant", "Planner", "The plan is done.");
        assert_eq!(last(&[you.clone(), asked, after.clone(), routine.clone(), post.clone()]), Some("m30".into()));
        // An open card and a gathered list wait whatever was said after them
        let card = |status: &str| with(msg(10, "kwant", "Painter", "Pick a colour"), &format!(r#"{{"kind":"ask_user","status":"{status}"}}"#));
        assert_eq!(last(&[you.clone(), card("open"), after.clone(), routine.clone(), post.clone()]), Some("m10".into()));
        assert_eq!(last(&[you.clone(), card("answered"), routine.clone(), post.clone()]), Some("m30".into()));
        let list = with(msg(10, "kwant", "Planner", "Two things I need."), r#"{"consolidated_asks":{"kwant_id":"k-3"}}"#);
        assert_eq!(last(&[you, list, routine, post]), Some("m10".into()));
    }

    /// general-lead-ins-and-offers: "Shall I continue?" doesn't count as a question, but a "yes"
    /// after a routine's post that offered nothing is still the answer to it.
    #[test]
    fn a_go_ahead_goes_to_the_bot_that_offered_past_a_routines_post() {
        let m = named();
        let last = |chat: &[Message]| last_speaker_for_a_go_ahead(chat, &m).map(|m| m.id.clone());
        let run = |at: i64, who: &str, text: &str| Message {
            meta: Some(r#"{"routine_run":"r1"}"#.into()),
            ..msg(at, "kwant", who, text)
        };
        let you = msg(0, "user", "user", "make a poster");
        let painter = |text: &str| msg(10, "kwant", "Painter", text);
        let routine = msg(20, "user", "Routine: Morning print", "Print the daily sheet.");
        let done = run(30, "Printer", "The daily sheet is printed.");
        for offer in [
            "The first page is ready. Shall I continue?",
            "Done.\n\n**Want me to also make a flyer?**",
            "Should I keep going? Anything else?",
        ] {
            assert_eq!(last(&[you.clone(), painter(offer), routine.clone(), done.clone()]), Some("m10".into()), "{offer}");
        }
        // Not an offer, or not to the person
        for text in ["Here it is. Anything else?", "Here it is. Let me know?", "Shall I continue?\nIt is ready.", "@Planner shall I continue?"] {
            assert_eq!(last(&[you.clone(), painter(text), routine.clone(), done.clone()]), Some("m30".into()), "{text}");
        }
        let offer = painter("Shall I continue?");
        // The routine's own offer or question is the newer one, also past another routine's post
        let theirs = run(30, "Printer", "It is ready. Should I also bind it?");
        assert_eq!(last(&[you.clone(), offer.clone(), routine.clone(), theirs.clone()]), Some("m30".into()));
        let plan = [msg(40, "user", "Routine: Plan", "Check the plan."), run(50, "Planner", "All set.")];
        assert_eq!(last(&[&[you.clone(), offer.clone(), routine.clone(), theirs][..], &plan].concat()), Some("m30".into()));
        assert_eq!(last(&[&[you.clone(), offer.clone(), routine.clone(), done.clone()][..], &plan].concat()), Some("m10".into()));
        let paper = run(30, "Printer", "Which paper should I use?");
        assert_eq!(last(&[you.clone(), offer.clone(), routine.clone(), paper]), Some("m30".into()));
        // A real question before it still comes first
        let asked = painter("Which colour should it be?");
        assert_eq!(last(&[you.clone(), asked, routine.clone(), run(30, "Printer", "Shall I continue?")]), Some("m10".into()));
        // The person wrote since, or a bot spoke after it outside a routine
        let wrote = msg(15, "user", "user", "leave it for now");
        assert_eq!(last(&[you.clone(), offer.clone(), wrote, routine.clone(), done.clone()]), Some("m30".into()));
        let after = msg(15, "kwant", "Planner", "The plan is done.");
        assert_eq!(last(&[you, offer, after, routine, done]), Some("m30".into()));
    }

    /// Every offer is one of the closers, so it still doesn't hold on to the person's next message.
    #[test]
    fn an_offer_is_a_closer() {
        for offer in OFFERS {
            assert!(CLOSERS.contains(offer), "{offer}");
        }
    }

    #[test]
    fn a_card_the_person_wrote_after_stays_out_of_it_after_a_routine() {
        let m = named();
        let open = [question(10, "k-1", "open")];
        let routine = msg(30, "user", "Routine: Poster check", "Check whether the poster can go on.");
        let chat = [msg(20, "user", "user", "leave it for now"), routine.clone(), msg(40, "kwant", "Painter", "Nothing to do.")];
        assert_eq!(awaiting_answer(&chat, &open, &m), None);
        // Only the newest messages are here and none is the person's: a card older than all of them
        // may be one they already wrote after
        let chat = [msg(25, "kwant", "Painter", "Done."), routine, msg(40, "kwant", "Painter", "Nothing to do.")];
        assert_eq!(awaiting_answer(&chat, &open, &m), None);
    }

    /// A list that gathered several bots' questions still gets its answer after its bot's routine,
    /// and `from` still covers the list, which the route reads again.
    #[test]
    fn a_gathered_list_still_waits_after_a_routine() {
        let m = named();
        let mut list = msg(10, "kwant", "Planner", "Two things I need from you.");
        list.meta = Some(r#"{"consolidated_asks":{"kwant_id":"k-3","askers":["Painter","Printer"]}}"#.into());
        let chat = [
            msg(0, "user", "user", "plan the fair"),
            list,
            msg(20, "user", "Routine: Fair check", "Check the plan."),
            msg(30, "kwant", "Planner", "Still waiting."),
        ];
        let a = awaiting_answer(&chat, &[], &m).expect("Planner waits");
        assert_eq!((a.kwant.id.as_str(), a.card, a.from), ("k-3", true, 1));
    }

    /// Once the bot that asked has its answer and replies without a new question, routing is normal.
    #[test]
    fn stickiness_ends_once_the_bot_has_answered() {
        let m = members();
        let chat = [
            msg(0, "user", "user", "Every morning send me an overview"),
            msg(10, "kwant", "Community", "Which city are you in?"),
            msg(20, "user", "user", "Munich"),
            msg(30, "kwant", "Community", "Done: every day at 07:00 Europe/Berlin."),
        ];
        assert_eq!(awaiting_answer(&chat, &[], &m), None);
        // Nor does it stick while the person writes twice before the bot replies
        let chat = &chat[..3];
        assert_eq!(awaiting_answer(chat, &[], &m), None);
    }

    #[test]
    fn a_question_to_a_teammate_or_an_old_question_is_not_sticky() {
        let m = members();
        let chat = [msg(0, "user", "user", "go"), msg(5, "kwant", "Community", "@Analyst can you pull last week's numbers?")];
        assert_eq!(awaiting_answer(&chat, &[], &m), None, "a handoff, not a question to the person");
        let chat = [msg(5, "kwant", "Community", "Which city?\n\nI'll wait for that, then set it up.")];
        assert_eq!(awaiting_answer(&chat, &[], &m), None, "the last line asks nothing");
        let chat = [msg(5, "kwant", "Stranger", "Which city?")];
        assert_eq!(awaiting_answer(&chat, &[], &m), None, "not a member of this chat");
        assert_eq!(awaiting_answer(&[], &[], &m), None);
    }

    #[test]
    fn question_marks_in_links_dont_count() {
        assert!(ends_with_question("Should I go ahead?"));
        assert!(ends_with_question("Want the metric version? (I can switch.)"));
        assert!(ends_with_question("**Which city are you in?**"));
        assert!(!ends_with_question("Source: https://example.com/forecast?city=munich"));
        assert!(!ends_with_question("Done."));
        assert!(!ends_with_question(""));
    }
}
