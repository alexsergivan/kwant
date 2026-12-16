//! pa12-V1/V2 (autonomy/pocket-apps/pa12/V1/brief.md, V2/brief.md): "Make your own". The bot's
//! `pocket_make` tool, offered beside `desk_create` only while pa12 L1's switch lets `made`
//! through (`pocket_make` on, and `pocket_apps` `on` or naming `made`).
//!
//! Builder path (a), V1's `remix`, **routes; it never makes**:
//! - With no arguments it answers with the order to try things in ([`RULES`]) and the kits that
//!   are on now.
//! - `kit` quiz, santa, desk or split (a kit whose chat tool exists and is on): the answer names
//!   that kit's own create tool (`pocket_create`, `santa_create`, `desk_create`, `split_create`) and carries that kit's
//!   own rules, so the bot makes the pocket through the kit's tool. The kit's card, checks and
//!   smart_results (which find the pocket by the kit tool's name) stay as they are.
//! - A kit that is off, or that has no chat tool on this build (queue, gather, wall here): a plain
//!   "nothing was made" naming the kits that are on.
//! - `kit` none (the ask needs its own lists, fields or steps that no kit has): the answer sends the
//!   bot on to path (b).
//!
//! Builder path (b), V2: a custom app built only from kwant's ready-made blocks, as a `made/1`
//! spec (no bot-written code is served to anyone):
//! - `draft {spec, code?}`: the spec is checked first ([`crate::pocket::made::spec::validate`],
//!   which also checks the blocks); a refusal is the validator's one sentence and makes nothing.
//!   With no `code` it makes a new `made` pocket owned by this bot (nobody gets its link until
//!   publish) and stores the spec as version 1; with the `code` of a made pocket this bot owns it
//!   stores the next version there, so a fix never leaves a second pocket behind.
//! - `check {code, version}`: the validator again, then the server's dry run
//!   ([`crate::pocket::made::dry_run`]) on a throwaway pocket; the result is the version's check
//!   (`versions::set_check`: checking, then passed or failed with the report).
//! - `publish {code, version}`: `versions::go_live`, which takes only a version whose check passed;
//!   the answer carries the guest link the way the kit tools give it.
//!
//! Builder path (c), V3: when the blocks can't show the ask, the bot writes the screens itself.
//! - `draft {spec, screens_code, code?}`: `screens_code` is `{"phone": {html, css, js}, "screen":
//!   {...}}`. Before anything is stored, each surface goes through the secret scan
//!   ([`crate::pocket::made::secrets::secrets_in`]) and then K2's lint
//!   ([`crate::pocket::made::lint::lint`]); the first finding refuses the draft with its own
//!   sentence and nothing is stored. Then `versions::draft` stores the spec and the documents.
//! - Every (c) answer that names the spec quotes only `secrets::spec_for_builder(spec)`, and a
//!   failed check's report is scanned again before it reaches the bot.
//! - Tries: screen refusals and failed (c) checks count together per app (per bot for a first
//!   draft that has no code yet); after [`MAX_TRIES`] in a row the answer tells the bot to stop and
//!   offers a version of the same app made from blocks that passed its check, if there is one.
//!
//! Edits by chat (V3): a later `draft` with the code of a live app is version n+1; guests stay on n
//! until n+1 passes its check, and then `check` makes it live by itself (plan.md section 7). The
//! additive rule (`versions::additive`, run inside `versions::draft`) refuses an edit that would drop
//! or retype what guests already wrote.
//!
//! Only `draft`, `check` and `publish` write, and only to a made pocket this bot owns. `why` is never
//! echoed, nor is a code that isn't the bot's own.

use super::continuity::SelfScope;
use super::quizmaster_tools::PocketOrigin;
use super::AppState;
use crate::pocket::made::{check, dry_run, lint, secrets, spec as made_spec, versions};
use crate::pocket::{desk, gather, kits, queue, santa, split, wall, CreateRequest};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};

type ToolResult = (String, bool);

pub const TOOL: &str = "pocket_make";
/// Path (a): find the kit that makes this.
pub const REMIX: &str = "remix";
/// Path (b): store a `made/1` spec as a draft version.
pub const DRAFT: &str = "draft";
/// Path (b): the server's dry run on a draft version.
pub const CHECK: &str = "check";
/// Path (b): make a version that passed its check live.
pub const PUBLISH: &str = "publish";
pub const ACTIONS: [&str; 4] = [REMIX, DRAFT, CHECK, PUBLISH];
/// The `kit` that means no kit fits.
pub const NONE: &str = "none";
/// What a `kit: none` answer tells the bot to say, word for word.
pub const CUSTOM_APP: &str = "None of kwant's ready-made apps fits this, so I'll make you a custom one from kwant's building blocks.";
/// What the bot says when even the blocks can't do the ask, word for word.
pub const BLOCKS_CANT: &str = "kwant's building blocks can't do that part yet.";
/// What every refusal for a code that isn't a made pocket this bot owns says (nothing about whether it exists).
/// QA F4: a first draft makes a real pocket, so a bot keeps at most this many it never published.
pub const MAX_UNPUBLISHED: usize = 5;
const NOT_YOURS: &str = "There's no custom app of yours with that code. Nothing was changed.";
/// Path (c): screen refusals and failed checks in a row before the bot is told to stop (plan.md:123).
pub const MAX_TRIES: u32 = 3;
/// The longest `why` (one line) a call may carry.
const WHY_MAX_CHARS: usize = 300;

/// The kits path (a) can name: (kit id, the name people know it by, what it is for).
const KITS: [(&str, &str, &str); 7] = [
    (crate::kits::quiz::KIT_ID, "quiz", "a pub quiz, class quiz or party quiz that guests play on their phones"),
    (santa::ID, "Secret Santa", "a Secret Santa or gift exchange: kwant draws the names, and each person sees only their own"),
    (desk::ID, "front desk", "a guest guide that answers guests' questions, or a booking desk where people ask for a time"),
    (queue::ID, "queue", "a walk-in queue: people take a ticket on their phone and wait to be called"),
    (gather::ID, "sign-up, RSVP or vote", "people say if they're coming, sign up for a slot, or vote"),
    (wall::ID, "photo wall", "guests send party photos, and the host picks which ones show"),
    (split::ID, "cost split", "a group shares the costs of a trip, a holiday house, a flat or a dinner, and kwant works out who pays whom"),
];

pub fn handles(name: &str) -> bool {
    name == TOOL
}

/// Whether "Make your own" is on: pa12 L1's switch lets `made` through (`pocket_make` on, and
/// `pocket_apps` `on` or naming `made`).
pub async fn enabled(state: &AppState) -> bool {
    crate::pocket::enabled_for(&state.db, kits::MADE_ID).await
}

pub fn tool() -> Value {
    // One surface of `screens_code`
    let surface = json!({"type": "object", "properties": {
        "html": {"type": "string", "description": "body markup only"},
        "css": {"type": "string", "description": "one stylesheet"},
        "js": {"type": "string", "description": "one script"}
    }});
    json!({
        "name": TOOL,
        "description": "Pocket app: use this first when the person asks for an app, game or page that their guests or group open on their phones \
            (\"make me an app for our book swap\", \"a game for the party\"). It finds which of kwant's ready-made pocket apps fits (a \
            quiz, a Secret Santa, a front desk or a cost split for a trip) and tells you which tool makes it with the person's own words. If none fits, it makes a \
            custom app from kwant's ready-made blocks: draft a made/1 spec, check it, then publish it. Only when the blocks can't show it \
            do you write the screens yourself (screens_code). Call it first with no arguments to get the rules.",
        "inputSchema": {"type": "object", "properties": {
            "action": {"type": "string", "enum": ACTIONS,
                "description": "remix: find the kit that makes this. draft: save a made/1 spec. check: try a draft with pretend guests. publish: make a checked version live."},
            "kit": {"type": "string", "enum": ["quiz", "santa", "desk", "queue", "gather", "wall", "split", NONE],
                "description": "remix only: the kit that fits, or none when the app needs its own lists, fields or steps that no kit has"},
            "why": {"type": "string", "description": "remix only: one line, why this kit fits (or why none does)"},
            "spec": {"type": "object", "description": "draft only: the made/1 spec (see the rules)"},
            "screens_code": {"type": "object",
                "description": "draft only, path (c) of the rules: the screens you wrote, {\"phone\": {\"html\", \"css\", \"js\"}, \"screen\": {...}}. \
                    phone is required. Leave it out when the blocks can show the app.",
                "properties": {"phone": surface.clone(), "screen": surface}},
            "code": {"type": "string", "description": "The custom app's code from draft's answer. Leave it out on the first draft; give it on every later draft, check and publish."},
            "version": {"type": "integer", "minimum": 1, "description": "check and publish: the version number from draft's answer"}
        }},
    })
}

/// What a call with no arguments answers (then the kits that are on now, see [`rules`]).
pub const RULES: &str = "Make your own: the rules.

Try these in order:
(a) Remix a kit first. Most asks are a kit kwant already has, with the person's own words: \"a Secret Santa for a book swap\" is a \
Secret Santa, \"a pub quiz about poetry\" is a quiz, and \"split our trip costs\" is a cost split. Pick the kit and call pocket_make with {\"action\": \"remix\", \"kit\": \
\"<kit>\", \"why\": \"<one line>\"}. Its answer names the tool that makes it and gives that kit's own rules. Make it with that tool, so \
the person gets the kit's normal card and checks.
(b) Only if no kit fits, because the app needs its own lists, fields or steps that no kit has, make a custom app from kwant's \
ready-made blocks. First check that the blocks can do the whole ask. They can't do sound, drawing, maps, photos, payments or sign-ins: \
if the ask needs one, name that part in the person's words, say \"kwant's building blocks can't do that part yet.\", offer the closest \
app the blocks can make, and go on only if the person wants it. When the blocks can do it all, tell the person \"None of kwant's \
ready-made apps fits this, so I'll make you a custom one from kwant's building blocks.\" Then:
1. Draft: {\"action\": \"draft\", \"spec\": {...}}, with the made/1 spec below. The answer gives the app's code and version 1. If the \
spec is refused, the answer is one sentence: fix that one thing and draft again. Give the code on every later draft, so it stays one app.
2. Check: {\"action\": \"check\", \"code\": \"<code>\", \"version\": <n>}. Pretend guests try every action on a copy. If it fails, fix \
what the report says, draft again with the code, and check the new version.
3. Publish: {\"action\": \"publish\", \"code\": \"<code>\", \"version\": <n>}, only after its check passed. The answer has the guest link.
Stop after 3 refused drafts or failed checks in a row. Tell the person in one plain line what you couldn't make, in their words, with \
no spec words (block, collection, version, code). If they ask you to try again, keep the same code, so it stays one app.
(c) Only if the blocks can't show something the ask needs (a game board, a bingo card or a puzzle grid that no block draws), write \
the screens yourself. Never for sound, drawing, maps, photos, payments or sign-ins: (c) can't do those either. Draft with the spec \
and screens_code: {\"action\": \"draft\", \"spec\": {...}, \"screens_code\": {\"phone\": {\"html\": \"...\", \"css\": \"...\", \
\"js\": \"...\"}, \"screen\": {...}}}. phone is what each guest sees and is required; screen, the big screen, only shows. Your code \
draws those two, so leave phone and screen out of the spec's screens. Then check and publish as in (b). You get 3 tries in a row: \
after the third refused screen code or failed check, pocket_make tells you to stop. Then tell the person in one plain line what you \
couldn't make, with no spec words, and offer only what pocket_make names.
To change a live app (\"make the timer 20 seconds\"), draft again with its code and check the new version. Guests keep the old \
version until the new one passes its check, and then it goes live by itself.

The made/1 spec:
{\"format\": \"made/1\", \"title\": \"<at most 80 characters>\", \"collections\": {...}, \"actions\": {...}, \"screens\": {...}}, and if \
needed \"secrets\", \"steps\", \"words\" (short texts by name), \"max_players\" (1 to 60) and \"reveal_at\" (a date like \
2026-12-18 or a time like 2026-12-18T19:00:00Z, at most a year away).
Names are lower-case letters, digits and _, starting with a letter, at most 24 characters.
- collections: 1 to 12, each {\"read\": R, \"write\": W, \"fields\": {\"<name>\": F}} with 1 to 12 fields.
  read: everyone (every guest sees every row), mine (each guest sees only their own), host (only the host), after_reveal (everyone, \
after the reveal).
  write: guest_one (one row per guest, replaced), guest_many (add \"max_per_guest\": 1 to 50), host, server (only the app writes it: \
the guesses of answer).
  F: {\"type\": \"text\", \"max\": 1-500}, {\"type\": \"int\", \"min\": a, \"max\": b}, {\"type\": \"choice\", \"of\": [2 to 20 \
options]}, {\"type\": \"bool\"}, {\"type\": \"time\"}, {\"type\": \"row\", \"of\": \"<collection>\"}, \
{\"type\": \"money\", \"currency\": \"EUR\"} (whole cents; one currency per app: EUR, USD, GBP, CHF, PLN, UAH, CZK, SEK, NOK, DKK, \
HUF, JPY, CAD or AUD), {\"type\": \"people\", \"max\": 1-60} (players picked from the app).
- actions, only the ones the app needs:
  vote {\"collection\": c}: guests vote for a row of c (read everyone). Add \"count\": \"ranked\" for ranked votes, \"tally\": \
\"after_reveal\" to hide counts until the reveal.
  answer {\"collection\": c, \"against\": \"secrets.<group>\"}: guesses checked against a secret group; c has write server, read mine \
and a text field \"text\" (plus an int field \"q\", min 0, max items-1, when the group has more than one item).
  reveal {\"secrets\": [groups], \"collections\": [after_reveal collections]}. timer {\"seconds\": 5-3600}. turns {\"order\": \"join\" \
or \"shuffled\"}; add \"gate\": true to let only the player whose turn it is put, answer or vote. draw {} (each guest draws another guest; needs 3 guests).
  split {\"collection\": c}: shared costs. Usually remix the split kit instead; use this only inside a bigger custom app. c has write \
server, read everyone and the fields \"amount\" (money), \"paid_by\" (people, max 1), \"split\" (people) and optionally \"what\" (text). \
Guests send split_add {amount, split, paid_by?, what?, id?, client_id?}, settle {from, to, cents} and undo_paid {payment_id} (whoever marked a \
payment, or the host, takes it back; s.view.money.payments[i].mine is true where this viewer may); kwant works out every share, balance and \
who pays whom (s.view.money), and nobody pays through kwant.
- secrets: {\"<group>\": [\"<text>\", ...]}. Nobody sees a secret until the reveal, so never write one anywhere else in the spec. \
The check can't spot a secret shorter than 4 letters or digits, so take extra care with those.
- steps: a list the host goes through with Next, each {\"say\": \"<line>\", \"open\": c, \"timer\": seconds, \"lock\": c, \"reveal\": \
true}.
- screens: {\"phone\": {\"blocks\": [...]}, \"screen\": {...}, \"remote\": {...}}: phone is what each guest sees, screen the big \
screen (it shows, never writes), remote the host's controls. Always give phone, and put everything guests do there. Until kwant shows this app's card \
in the chat, the person has no button for the remote or the big screen, so never promise them host buttons, a remote or a big screen. \
1 to 12 blocks each:
  say {\"type\": \"say\", \"text\": \"<up to 280>\"} or {\"type\": \"say\", \"from\": \"step\", \"size\": \"big\"}
  form {\"type\": \"form\", \"into\": c, \"fields\": [{\"name\": f, \"label\": \"<shown>\"}], \"submit\": \"<button>\", \
\"done\": \"<line after>\", \"noun\": [\"book\", \"books\"]}: one entry for every field of c, so c may only have text, int, choice, \
bool, money or people fields. A split_add form has \"action\": \"split_add\", goes on the phone, fills the split collection and leaves \
out \"paid_by\" (the guest who adds a cost paid it). An answer form has \"action\": \"answer\", goes on the phone, fills the answer collection and needs its field \
\"text\", plus \"q\" when that collection has one, so a guest can pick which item they answer.
  list {\"type\": \"list\", \"from\": c, \"show\": [1 to 3 fields], \"label\": \"<heading>\", \"empty\": \"<line>\", \"take_back\": true}
  board {\"type\": \"board\", \"from\": <the vote's collection>, \"show\": f, \"vote\": <the vote's collection again>, \"label\": \"<heading>\"}: \
the options and the votes.
  timer {\"type\": \"timer\"}, scores {\"type\": \"scores\", \"top\": 10}, turn {\"type\": \"turn\"}, reveal {\"type\": \"reveal\", \
\"secret\": <group>, \"show\": \"text\", \"hidden\": \"<line until then>\"}
  money {\"type\": \"money\", \"label\": \"<heading>\"} (needs split): the total and everyone's balance; on the phone also who pays whom \
with Mark paid on the guest's own lines, and Undo on payments they marked. The big screen shows the total and balances only.
  Every text is plain words: no links, no code, and never \"kwant\", \"made by\" or \"never type\" (kwant shows who made the app itself).
Example, \"a shelf where everyone adds a book and votes for the next read\":
{\"format\": \"made/1\", \"title\": \"Book swap shelf\", \"collections\": {\"shelf\": {\"read\": \"everyone\", \"write\": \
\"guest_many\", \"max_per_guest\": 3, \"fields\": {\"title\": {\"type\": \"text\", \"max\": 80}}}}, \"actions\": {\"vote\": \
{\"collection\": \"shelf\"}}, \"screens\": {\"phone\": {\"blocks\": [{\"type\": \"form\", \"into\": \"shelf\", \"fields\": [{\"name\": \
\"title\", \"label\": \"Book title\"}], \"submit\": \"Add to the shelf\"}, {\"type\": \"board\", \"from\": \"shelf\", \
\"show\": \"title\", \"vote\": \"shelf\", \"label\": \"Vote for the next read\"}]}}}

Screen code, path (c) only (kwant's style guide):
- html is body markup only, from div section header footer main h1 h2 h3 p span b strong em small ul ol li button label input select \
option textarea fieldset legend img svg rect circle path g title template time br hr. No form, script, style, link, a, iframe, canvas, \
video or audio, no style= or on...= attributes, nothing loaded from the web. input type is text, number, radio, checkbox or range, and \
autocomplete is left out or off. Never ask guests for a password, PIN, card, bank or sign-in details.
- css is one stylesheet in kwant's colour names (var(--kw-...), var(--zinc-...), var(--sky-...), var(--team-...)): no colours, fonts \
or imports of its own, no position: fixed, no z-index above 10, and motion only inside @media (prefers-reduced-motion: no-preference).
- js is one script, and it talks to kwant through exactly two calls:
  kwant.onState(function (s) { draw(s); });           // called with every new state, first call right after load
  kwant.act('vote', { collection: 'picks', value: id }); // phone only; fire and forget
  s.view has collections[name].rows/count/locked/tally, players[{id,name,avatar}], step, timer, turn, scores and revealed; \
s.faces[id] is a player's face. Guest actions are put, take_back, answer, vote, split_add, settle and undo_paid. Put guests' words in only through textContent, \
value, alt or aria-*, build with document.createElement and replaceChildren(), and wire events only with addEventListener. No \
fetch, storage, innerHTML, .style, eval, a timer given a string, location, parent, top or alert (a variable named top is refused too, so \
call it something else, like best).
- Use kwant's classes (pocket.css is already in the page): mblocks, mb (a card), h2 for the title, h3 for a card heading, lead, \
small, muted, mlbl, mbig, mcount, mdone, err, mempty, mline, mtag, mfield with lbl, input, gbtn (one main button per card; gbtn \
ghost, gbtn msm), mchoice with mopt, mrow (me for the viewer's own), mface, minit, mboard, mopt-row, mvote with mn, mbar, mtiles \
with mtile, mclock, mturn, mscores with mrank, mreveal. Buttons say what happens (\"Add to the shelf\", not \"Submit\").
- The code never holds a secret. Every (c) answer gives the spec back with each secret as ‹secret N›: write later drafts from \
that. A secret reaches a screen only in s.view.revealed after the host reveals it, so never put an answer in the code, even one the \
person typed in the chat. A screen that holds a secret is refused, and so is one that shows a secret before the reveal.
Example phone code for the shelf above (css may be empty):
html: <section class=\"mb\" aria-labelledby=\"ah\"><h3 id=\"ah\">Add a book</h3><label class=\"mfield\"><span class=\"lbl\">Book \
title</span><input id=\"title\" class=\"input\" maxlength=\"80\" autocomplete=\"off\"></label><button id=\"add\" class=\"gbtn\" \
type=\"button\">Add to the shelf</button></section><section class=\"mb\" aria-labelledby=\"sh\"><h3 id=\"sh\">On the shelf</h3><ul \
id=\"shelf\"></ul></section>
js: function h(tag, cls, text) { var e = document.createElement(tag); e.className = cls; e.textContent = text; return e; } \
kwant.onState(function (s) { var l = document.getElementById('shelf'); l.replaceChildren(); (s.view.collections.shelf.rows || \
[]).forEach(function (r) { l.appendChild(h('li', 'mrow', r.values.title)); }); }); \
document.getElementById('add').addEventListener('click', function () { var t = document.getElementById('title'); if \
(!t.value.trim()) return; kwant.act('put', { collection: 'shelf', values: { title: t.value.trim() } }); t.value = ''; });

Write code for a pocket app only as (c) says, and never make two pockets for one ask.

Kits:";

/// [`RULES`], each kit on one line, and which ones are on now.
fn rules(on: &[&str]) -> String {
    let mut out = String::from(RULES);
    for (id, name, what) in KITS {
        if id == name {
            out.push_str(&format!("\n- {id}: {what}."));
        } else {
            out.push_str(&format!("\n- {id} ({name}): {what}."));
        }
    }
    out.push_str(&format!("\n\n{}", on_now(on)));
    out
}

/// The tool that makes `kit` from chat on this build, and that kit's own rules. `None`: this build
/// has no chat tool for it (queue, gather and wall on this base).
pub(crate) fn kit_tool(kit: &str) -> Option<(&'static str, String)> {
    match kit {
        crate::kits::quiz::KIT_ID => Some(("pocket_create", super::quizmaster_tools::template())),
        santa::ID => Some((super::santa_tool::TOOL, super::santa_tool::RULES.to_string())),
        desk::ID => Some((super::desk_tool::TOOL, super::desk_tool::RULES.to_string())),
        split::ID => Some((super::split_tool::TOOL, super::split_tool::RULES.to_string())),
        _ => None,
    }
}

/// The kits with a chat tool that are on now, in [`KITS`] order.
async fn kits_on(state: &AppState) -> Vec<&'static str> {
    let mut on = Vec::new();
    for (id, ..) in KITS {
        if kit_tool(id).is_some() && crate::pocket::enabled_for(&state.db, id).await {
            on.push(id);
        }
    }
    on
}

/// "On this kwant now: quiz (pocket_create), santa (santa_create)." or that none is.
fn on_now(on: &[&str]) -> String {
    if on.is_empty() {
        return "On this kwant now: no kit you can make from chat.".into();
    }
    let list: Vec<String> = on.iter().filter_map(|id| kit_tool(id).map(|(t, _)| format!("{id} ({t})"))).collect();
    format!("On this kwant now: {}.", list.join(", "))
}

pub(crate) fn name_of(kit: &str) -> &'static str {
    KITS.iter().find(|(id, ..)| *id == kit).map(|(_, n, _)| *n).unwrap_or("kit")
}

fn fail(msg: impl Into<String>) -> ToolResult {
    (msg.into(), true)
}

/// A string argument: `Ok(None)` when absent, null or blank.
fn str_arg<'a>(args: &'a Value, key: &str) -> Result<Option<&'a str>, String> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) if s.trim().is_empty() => Ok(None),
        Some(Value::String(s)) => Ok(Some(s.trim())),
        Some(_) => Err(format!("`{key}` must be a string.")),
    }
}

pub async fn call(state: &AppState, scope: &SelfScope, args: &Value) -> ToolResult {
    if !enabled(state).await {
        return fail("Making your own pocket apps is off on this kwant. Nothing was made.");
    }
    if !args.is_object() && !args.is_null() {
        return fail("The arguments must be a JSON object.");
    }
    let action = match str_arg(args, "action") {
        Ok(a) => a.map(str::to_ascii_lowercase),
        Err(e) => return fail(format!("{e} Nothing was made.")),
    };
    match action.as_deref() {
        Some(DRAFT) => draft(state, scope, args).await,
        Some(CHECK) => check(state, scope, args).await,
        Some(PUBLISH) => publish(state, scope, args).await,
        None | Some(REMIX) => remix(state, args).await,
        Some(_) => fail("pocket_make's actions are remix, draft, check and publish. Nothing was made."),
    }
}

/// Path (a): route to the kit that makes this (V1).
async fn remix(state: &AppState, args: &Value) -> ToolResult {
    let (action, kit, why) = match (str_arg(args, "action"), str_arg(args, "kit"), str_arg(args, "why")) {
        (Ok(a), Ok(k), Ok(w)) => (a, k, w),
        (Err(e), ..) | (_, Err(e), _) | (.., Err(e)) => return fail(format!("{e} Nothing was made.")),
    };
    if why.is_some_and(|w| w.chars().count() > WHY_MAX_CHARS) {
        return fail(format!("`why` is one line, at most {WHY_MAX_CHARS} characters. Nothing was made."));
    }
    let on = kits_on(state).await;
    let kit = match (action, kit) {
        (None, None) => return (rules(&on), false),
        (Some(_), Some(k)) => k.to_ascii_lowercase(),
        _ => return fail("A remix needs both action \"remix\" and kit. Call pocket_make with no arguments for the rules. Nothing was made."),
    };
    if kit == NONE {
        return (
            format!(
                "No kit fits, so nothing was made yet. First check that kwant's building blocks can do the whole ask (path (b) of the \
                 rules). If they can, tell the person, in one line: \"{CUSTOM_APP}\" Then call pocket_make with {{\"action\": \"draft\", \
                 \"spec\": {{...}}}} and a made/1 spec built only from the ready-made blocks, then check it and publish it. If the ask \
                 needs sound, drawing, maps, photos, payments or sign-ins, name that part in the person's words, say \"{BLOCKS_CANT}\", \
                 offer the closest app the blocks can make, and draft it only if the person says yes. If the only part the blocks can't \
                 do is a screen they can't draw (a game board, a bingo card or a puzzle grid), write that screen yourself as path (c) of \
                 the rules says. Don't write code for anything else, and don't make it with another kit's tool unless the person picks \
                 that kit."
            ),
            false,
        );
    }
    if !KITS.iter().any(|(id, ..)| *id == kit) {
        let names: Vec<&str> = KITS.iter().map(|(id, ..)| *id).chain([NONE]).collect();
        return fail(format!("kit must be one of {}. Nothing was made.", names.join(", ")));
    }
    let name = name_of(&kit);
    let Some((next, kit_rules)) = kit_tool(&kit) else {
        return fail(format!(
            "kwant can't make a {name} from chat yet, so nothing was made. Tell the person plainly, and offer a kit that's on if one fits. {}",
            on_now(&on)
        ));
    };
    if !on.contains(&kit.as_str()) {
        return fail(format!(
            "The {name} kit is off on this kwant, so nothing was made. Tell the person plainly, and offer a kit that's on if one fits. {}",
            on_now(&on)
        ));
    }
    (
        format!(
            "Remix: make it as a {name} with {next}. Nothing was made yet. Call {next} next, with the person's own words in the kit's own \
             fields, and follow its rules below. Its card and checks come with it. Tell the person what you're making in their words (\"a \
             Secret Santa for your book swap\"), not \"remix\" or \"kit\".\n\n{kit_rules}"
        ),
        false,
    )
}

// ---- Path (b): draft, check, publish ----------------------------------------------------------

/// `spec`: an object, or a JSON text of one (some models send it as a string).
fn spec_arg(args: &Value) -> Result<Value, String> {
    let v = match args.get("spec") {
        None | Some(Value::Null) => return Err("A draft needs spec: the made/1 spec. Call pocket_make with no arguments for the rules.".into()),
        Some(Value::String(s)) => serde_json::from_str::<Value>(s).map_err(|_| "spec isn't valid JSON.".to_string())?,
        Some(v) => v.clone(),
    };
    if !v.is_object() {
        return Err("spec must be a JSON object.".into());
    }
    Ok(v)
}

fn version_arg(args: &Value) -> Result<i64, String> {
    match args.get("version") {
        Some(v) if v.as_i64().is_some_and(|n| n >= 1) => Ok(v.as_i64().unwrap_or(1)),
        Some(Value::String(s)) if s.trim().parse::<i64>().is_ok_and(|n| n >= 1) => Ok(s.trim().parse().unwrap_or(1)),
        _ => Err("Give version: the version number from draft's answer.".into()),
    }
}

/// A made pocket this bot owns, by `code`: its snapshot, or [`NOT_YOURS`] (also for a bad code,
/// another kit, another bot's pocket or one that's gone, so nothing tells them apart).
async fn owned(state: &AppState, scope: &SelfScope, code: &str) -> Result<std::sync::Arc<crate::pocket::Snapshot>, String> {
    if !crate::pocket::keys::valid_code(code) {
        return Err(NOT_YOURS.into());
    }
    match crate::pocket::snapshot(state, code).await {
        Ok(Some(s)) if s.row.kit == kits::MADE_ID && s.row.owner_kwant_id.as_deref() == Some(scope.kwant_id.as_str()) => Ok(s),
        _ => Err(NOT_YOURS.into()),
    }
}

/// `code` and `version`, both needed by check and publish, and the bot's own pocket.
async fn target(state: &AppState, scope: &SelfScope, args: &Value, action: &str) -> Result<(std::sync::Arc<crate::pocket::Snapshot>, i64), String> {
    let code = match str_arg(args, "code") {
        Ok(Some(c)) => c,
        Ok(None) => return Err(format!("A {action} needs code and version from draft's answer. Nothing was changed.")),
        Err(e) => return Err(format!("{e} Nothing was changed.")),
    };
    let version = version_arg(args).map_err(|e| format!("{e} Nothing was changed."))?;
    Ok((owned(state, scope, code).await?, version))
}

/// How a refused draft says to try again.
enum Retry<'a> {
    /// No code was given (or the new pocket was removed again).
    New,
    /// A code was given but isn't proven to be this bot's yet, so it isn't echoed (Mira F6).
    SameCode,
    /// The bot's own code, proven by [`owned`].
    Code(&'a str),
}

/// "Nothing was made: <the validator's sentence> Fix it and call pocket_make draft again."
fn refused_spec(msg: &str, retry: Retry) -> ToolResult {
    let again = match retry {
        Retry::New => "call pocket_make draft again".into(),
        Retry::SameCode => "call pocket_make draft again with the same code".into(),
        Retry::Code(c) => format!("call pocket_make draft again with code \"{c}\""),
    };
    fail(format!("Nothing was made: {msg} Fix that one thing and {again}."))
}

/// The codes of this owner's custom apps that are still open and have never had a live version.
async fn unpublished(state: &AppState, owner: &str) -> Vec<String> {
    let Ok(all) = state.db.pocket_list().await else { return Vec::new() };
    let mut out = Vec::new();
    for p in all.into_iter().filter(|p| p.kit == kits::MADE_ID && p.owner_kwant_id.as_deref() == Some(owner) && p.ended_at.is_none()) {
        if matches!(versions::list(state, &p.code).await, Ok((_, None))) {
            out.push(p.code);
        }
    }
    out
}

// ---- Path (c): the screens the bot wrote ------------------------------------------------------

/// `screens_code`, parsed: the phone's code and, if given, the big screen's.
#[derive(Debug, Clone, PartialEq)]
struct ScreensCode {
    phone: versions::Screen,
    screen: Option<versions::Screen>,
}

/// `screens_code`: `Ok(None)` when absent or null (path (b)); an object, or a JSON text of one.
fn screens_arg(args: &Value) -> Result<Option<ScreensCode>, String> {
    let v = match args.get("screens_code") {
        None | Some(Value::Null) => return Ok(None),
        Some(Value::String(s)) => serde_json::from_str::<Value>(s).map_err(|_| "screens_code isn't valid JSON.".to_string())?,
        Some(v) => v.clone(),
    };
    let o = v.as_object().ok_or("screens_code must be a JSON object: {\"phone\": {\"html\", \"css\", \"js\"}, \"screen\": {...}}.")?;
    if let Some(k) = o.keys().find(|k| *k != "phone" && *k != "screen") {
        let k: String = k.chars().take(24).collect();
        return Err(format!("screens_code takes phone and screen, not {k:?}; the host's remote is always kwant's own."));
    }
    let one = |name: &str| -> Result<Option<versions::Screen>, String> {
        let v = match o.get(name) {
            None | Some(Value::Null) => return Ok(None),
            Some(v) => v,
        };
        let part = v.as_object().ok_or(format!("screens_code.{name} must be an object with html, css and js."))?;
        if let Some(k) = part.keys().find(|k| !["html", "css", "js"].contains(&k.as_str())) {
            let k: String = k.chars().take(24).collect();
            return Err(format!("screens_code.{name} takes html, css and js, not {k:?}."));
        }
        let text = |k: &str| match part.get(k) {
            None | Some(Value::Null) => Ok(String::new()),
            Some(Value::String(s)) => Ok(s.clone()),
            Some(_) => Err(format!("screens_code.{name}.{k} must be a string.")),
        };
        let screen = versions::Screen { html: text("html")?, css: text("css")?, js: text("js")? };
        if screen.html.trim().is_empty() {
            return Err(format!("screens_code.{name} needs html: the body markup."));
        }
        Ok(Some(screen))
    };
    let phone = one("phone")?.ok_or("screens_code needs phone: what each guest sees.")?;
    Ok(Some(ScreensCode { phone, screen: one("screen")? }))
}

/// The two gates before a (c) draft is stored, per surface (phone first): the secret scan, then
/// K2's lint. The scan goes first so that no lint sentence (which may quote a button's text) can
/// carry a secret. `Err` is one sentence; it never holds a secret's value.
fn screens_gate(spec: &Value, code: &ScreensCode) -> Result<(), String> {
    let surfaces = [(versions::Surface::Phone, Some(&code.phone)), (versions::Surface::Screen, code.screen.as_ref())];
    for (surface, screen) in surfaces {
        let Some(sc) = screen else { continue };
        let name = surface_name(surface);
        for part in [&sc.html, &sc.css, &sc.js] {
            if let Some(leak) = secrets::secrets_in(part, spec).first() {
                return Err(format!(
                    "The {name} screen shows a secret before the reveal ({}): show a secret only from s.view.revealed, after the host reveals it.",
                    leak.item
                ));
            }
        }
        let lint_surface = match surface {
            versions::Surface::Phone => lint::Surface::Phone,
            versions::Surface::Screen => lint::Surface::Screen,
        };
        if let Some(f) = lint::lint(lint_surface, &sc.html, &sc.css, &sc.js).refusals.first() {
            return Err(format!("On the {name} screen: {}", f.sentence));
        }
    }
    Ok(())
}

/// How an answer names a surface: "the phone screen", "the big screen".
fn surface_name(surface: versions::Surface) -> &'static str {
    match surface {
        versions::Surface::Phone => "phone",
        versions::Surface::Screen => "big",
    }
}

/// What a lint warning says to the bot (the copy rules, style-guide.md section 7): it doesn't stop
/// the draft.
fn screens_warnings(code: &ScreensCode) -> Vec<String> {
    let mut out = Vec::new();
    let surfaces = [(lint::Surface::Phone, "phone", Some(&code.phone)), (lint::Surface::Screen, "big", code.screen.as_ref())];
    for (surface, name, screen) in surfaces {
        let Some(sc) = screen else { continue };
        for w in lint::lint(surface, &sc.html, &sc.css, &sc.js).warnings {
            out.push(format!("On the {name} screen: {}", w.sentence));
        }
    }
    out
}

/// The only spec text a (c) answer carries: the spec with every secret as `‹secret N›`.
fn builder_spec(spec: &Value) -> String {
    format!(
        "The spec as the screens see it, with each secret as ‹secret N› (write the code from this): {}",
        secrets::spec_for_builder(spec)
    )
}

/// A check report for a (c) answer: shown only when it holds none of the spec's secrets (SE2,
/// CK6; K3's own reports already never quote one, so this is the second lock).
fn scrubbed(report: &str, spec: &Value) -> String {
    if secrets::secrets_in(report, spec).is_empty() {
        report.to_string()
    } else {
        "the check found a problem, and its report named a secret, so it isn't shown here. Look for a place the screens could show \
         an answer before the reveal."
            .to_string()
    }
}

/// Path (c) tries in a row, per app code (or per bot for a first draft that has no code yet), on
/// this kwant (its data folder, so two kwants in one process never share a count). Kept in
/// memory: a restart starts the count again, which only ever gives the bot more tries.
static TRIES: LazyLock<Mutex<HashMap<String, u32>>> = LazyLock::new(Default::default);

fn tries_key(state: &AppState, owner: &str, code: Option<&str>) -> String {
    let dir = state.config.data_dir.display();
    match code {
        Some(c) => format!("{dir}|code:{c}"),
        None => format!("{dir}|new:{owner}"),
    }
}

/// One more failed try; returns how many in a row now.
fn bump_tries(key: &str) -> u32 {
    let mut m = TRIES.lock().unwrap_or_else(|e| e.into_inner());
    let n = m.entry(key.to_string()).or_insert(0);
    *n += 1;
    *n
}

fn clear_tries(key: &str) -> u32 {
    TRIES.lock().unwrap_or_else(|e| e.into_inner()).remove(key).unwrap_or(0)
}

/// A first (c) draft that made its app takes the bot's count for "a new app" with it.
fn carry_tries(from: &str, to: &str) {
    let mut m = TRIES.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(n) = m.remove(from) {
        m.insert(to.to_string(), n);
    }
}

/// The newest version of `code` made from blocks (no screen code) that passed its check and can be
/// offered: (its number, whether it's live).
async fn blocks_version(state: &AppState, code: &str) -> Option<(i64, bool)> {
    let (list, _) = versions::list(state, code).await.ok()?;
    for v in list.into_iter().filter(|v| v.state == versions::PASSED || v.state == versions::LIVE) {
        if let Ok(Some(row)) = state.db.pocket_app_version(code, v.version).await {
            if row.phone_doc.is_none() && row.screen_doc.is_none() {
                return Some((v.version, v.state == versions::LIVE));
            }
        }
    }
    None
}

/// Counts one failed (c) try and, at [`MAX_TRIES`], the stop: what the bot says, and the (b)
/// version to offer if `code` has one that passed its check. Empty before the limit.
async fn after_failed_try(state: &AppState, key: &str, code: Option<&str>) -> String {
    let n = bump_tries(key);
    if n < MAX_TRIES {
        return format!(" That's try {n} of {MAX_TRIES}.");
    }
    // The stop is said once; if the person asks for another go, it gets 3 more tries
    clear_tries(key);
    let mut out = format!(
        " That's {MAX_TRIES} tries in a row that didn't pass, so stop trying. Tell the person in one plain line what you couldn't \
         make, in their words, with no spec words (block, collection, version, code, screen code)."
    );
    let offer = match code {
        Some(c) => blocks_version(state, c).await,
        None => None,
    };
    // A live app made with code wins over any older blocks version: never offer one in its place
    let live = match code {
        Some(c) => versions::list(state, c).await.ok().and_then(|(_, live)| live),
        None => None,
    };
    match (code, offer, live) {
        (Some(_), Some((v, true)), _) => out.push_str(&format!(
            " Version {v} of this app, made from kwant's ready-made blocks, is live and stays live: tell the person their guests keep that one."
        )),
        (Some(_), _, Some(live)) => out.push_str(&format!(
            " Version {live} is still live and stays live: tell the person the change didn't go through, and their guests keep the app as it is."
        )),
        (Some(c), Some((v, false)), None) => out.push_str(&format!(
            " Version {v} of this app, made from kwant's ready-made blocks, passed its check: offer the person that one instead, and \
             publish it with {{\"action\": \"publish\", \"code\": \"{c}\", \"version\": {v}}} only if they say yes."
        )),
        _ => out.push_str(" There's no version made from kwant's ready-made blocks to offer, so don't offer one."),
    }
    out
}

async fn draft(state: &AppState, scope: &SelfScope, args: &Value) -> ToolResult {
    let spec = match spec_arg(args) {
        Ok(s) => s,
        Err(e) => return fail(format!("{e} Nothing was made.")),
    };
    let code = match str_arg(args, "code") {
        Ok(c) => c,
        Err(e) => return fail(format!("{e} Nothing was made.")),
    };
    let screens = match screens_arg(args) {
        Ok(s) => s,
        Err(e) => return fail(format!("{e} Nothing was made.")),
    };
    // Checked before anything is made, so a refused spec leaves nothing behind
    if let Err(m) = made_spec::validate(&spec) {
        return refused_spec(&m, if code.is_some() { Retry::SameCode } else { Retry::New });
    }
    // Path (c): the screens' gates, before anything is made or stored. A code must be the bot's
    // own first, so a try is only ever counted on its own app.
    if let Some(sc) = &screens {
        let owned_code = match code {
            Some(c) => match owned(state, scope, c).await {
                Ok(s) => Some(s.row.code.clone()),
                Err(e) => return fail(e),
            },
            None => None,
        };
        if let Err(m) = screens_gate(&spec, sc) {
            let key = tries_key(state, &scope.kwant_id, owned_code.as_deref());
            let retry = owned_code.as_deref().map_or(Retry::New, Retry::Code);
            let (text, _) = refused_spec(&m, retry);
            let tries = after_failed_try(state, &key, owned_code.as_deref()).await;
            return fail(format!("{text}{tries}\n{}", builder_spec(&spec)));
        }
    }
    let made_by = Some(scope.kwant_id.clone());
    let (code, new) = match code {
        Some(c) => match owned(state, scope, c).await {
            Ok(s) => (s.row.code.clone(), false),
            Err(e) => return fail(e),
        },
        None => {
            if state.db.get_kwant(&scope.kwant_id).await.ok().flatten().is_none() {
                return fail("Could not find your space. Nothing was made.");
            }
            let waiting = unpublished(state, &scope.kwant_id).await;
            if waiting.len() >= MAX_UNPUBLISHED {
                return fail(format!(
                    "Nothing was made: you have {} custom apps that were never published ({}). Carry on with one of them: call pocket_make draft with its code.",
                    waiting.len(),
                    waiting.join(", ")
                ));
            }
            let o = PocketOrigin::of(scope);
            let req = CreateRequest {
                kit: kits::MADE_ID.into(),
                spec: spec.clone(),
                owner_kwant_id: Some(o.kwant_id.clone()),
                opens_at: None,
                closes_at: None,
                origin: Some(crate::pocket::schedule::Origin { kwant_id: o.kwant_id, channel_id: o.channel_id, thread_id: o.thread_id }),
            };
            match crate::pocket::create(state, req).await {
                Ok((snap, _host_key)) => (snap.row.code.clone(), true),
                Err(e) => return refused_spec(&e.message, Retry::New),
            }
        }
    };
    let (phone, screen) = match &screens {
        Some(sc) => (Some(sc.phone.clone()), sc.screen.clone()),
        None => (None, None),
    };
    let d = versions::Draft { spec: spec.clone(), phone, screen, made_by };
    let version = match versions::draft(state, &code, d).await {
        Ok(v) => v,
        Err(e) => {
            // A first draft that can't be stored takes its new pocket with it
            if new {
                let _ = crate::pocket::delete(state, &code).await;
            }
            if e.code == "not_additive" {
                // An edit of an app guests are in: the live version stays, nothing to retry here
                return fail(format!(
                    "Nothing was changed: {} Guests keep the version they have. Tell the person in one plain line that this change \
                     needs a new app, and make one only if they ask.",
                    e.message
                ));
            }
            if e.code == "drafts_waiting" {
                // made-draft-flood: the cap's own sentence says what to do; nothing to fix in the spec
                return fail(format!("Nothing was saved: {}", e.message));
            }
            let retry = if new { Retry::New } else { Retry::Code(&code) };
            if screens.is_some() && e.code == "bad_screen" {
                let key = tries_key(state, &scope.kwant_id, (!new).then_some(code.as_str()));
                let (text, _) = refused_spec(&e.message, retry);
                let tries = after_failed_try(state, &key, (!new).then_some(code.as_str())).await;
                return fail(format!("{text}{tries}\n{}", builder_spec(&spec)));
            }
            return refused_spec(&e.message, retry);
        }
    };
    let live = versions::list(state, &code).await.ok().and_then(|(_, live)| live);
    let mut text = format!(
        "Draft saved: version {version} of the custom app {code}. It isn't live yet, and nobody has its link. Next, call pocket_make \
         with {{\"action\": \"check\", \"code\": \"{code}\", \"version\": {version}}}. Don't tell the person it's ready until it's \
         published."
    );
    if let Some(live) = live {
        text = format!(
            "Draft saved: version {version} of the custom app {code}. Guests stay on version {live} until this one passes its check, \
             and then it goes live by itself. Next, call pocket_make with {{\"action\": \"check\", \"code\": \"{code}\", \"version\": \
             {version}}}. Don't tell the person it changed until the check passed."
        );
    }
    if let Some(sc) = &screens {
        if new {
            carry_tries(&tries_key(state, &scope.kwant_id, None), &tries_key(state, &scope.kwant_id, Some(&code)));
        }
        for w in screens_warnings(sc) {
            text.push_str(&format!("\nThe check of the words says (it doesn't stop the draft): {w}"));
        }
        text.push_str(&format!("\n{}", builder_spec(&spec)));
    }
    (text, false)
}

async fn check(state: &AppState, scope: &SelfScope, args: &Value) -> ToolResult {
    let (snap, version) = match target(state, scope, args, CHECK).await {
        Ok(t) => t,
        Err(e) => return fail(e),
    };
    let code = snap.row.code.clone();
    let row = match state.db.pocket_app_version(&code, version).await {
        Ok(Some(r)) => r,
        _ => return fail(format!("The custom app {code} has no version {version}. Nothing was changed.")),
    };
    let publish_next = format!("{{\"action\": \"publish\", \"code\": \"{code}\", \"version\": {version}}}");
    match row.state.as_str() {
        versions::DRAFT => {}
        versions::PASSED => return (format!("Version {version} passed its check already. Next, call pocket_make with {publish_next}."), false),
        versions::LIVE => return (format!("Version {version} is live already. Nothing was changed."), false),
        _ => {
            return fail(format!(
                "Version {version} can't be checked again: it failed its check, was replaced or didn't finish. Fix the spec, call \
                 pocket_make draft with code \"{code}\", and check the new version."
            ))
        }
    }
    if let Err(e) = versions::set_check(state, &code, version, versions::CHECKING, None).await {
        return fail(format!("The check couldn't start: {} Nothing was changed.", e.message));
    }
    let spec: Value = serde_json::from_str(&row.spec).unwrap_or(Value::Null);
    let result = match made_spec::validate(&spec) {
        Err(m) => Err(m),
        Ok(()) => match dry_run::run(state, &spec).await {
            Ok(mut done) => match check::run(state, &code, version).await {
                Ok(more) => {
                    done.extend(more);
                    Ok(done)
                }
                Err(e) => Err(e),
            },
            Err(e) => Err(e),
        },
    };
    // Path (c): this version carries the bot's own screens
    let own_screens = row.phone_doc.is_some() || row.screen_doc.is_some();
    let key = tries_key(state, &scope.kwant_id, Some(&code));
    match result {
        Ok(done) => {
            let report = format!("Dry run passed: {}.", done.join(", "));
            if let Err(e) = versions::set_check(state, &code, version, versions::PASSED, Some(&report)).await {
                return fail(format!("The check ran but couldn't be saved: {} Check again.", e.message));
            }
            if own_screens {
                clear_tries(&key);
            }
            let tried = format!(
                "Check passed for version {version}: pretend guests tried {} and nothing was refused, and no secret showed before \
                 the reveal.",
                done.join(", ")
            );
            go_live_after_check(state, &code, version, &tried, &publish_next).await
        }
        Err(report) => {
            if let Err(e) = versions::set_check(state, &code, version, versions::FAILED, Some(&report)).await {
                tracing::warn!("pocket_make check: saving the failed check: {}", e.message);
            }
            if !own_screens {
                return fail(format!(
                    "Check failed for version {version}: {report} Nothing is live. Fix that in the spec, call pocket_make draft with code \
                     \"{code}\", then check the new version."
                ));
            }
            let tries = after_failed_try(state, &key, Some(&code)).await;
            fail(format!(
                "Check failed for version {version}: {} Nothing new is live. Fix that in the spec or the screens, call pocket_make \
                 draft with code \"{code}\", then check the new version.{tries}\n{}",
                scrubbed(&report, &spec),
                builder_spec(&spec)
            ))
        }
    }
}

/// The answer after a passed check (`tried` says what passed). An edit of a live app goes live by
/// itself (plan.md section 7; the person can roll it back with one tap on the card), but only while
/// the live version is still the one it was drafted from: a check never undoes the person's Roll
/// back or replaces a newer live version (made-live-keeps-rollback). Public for the tests.
pub async fn go_live_after_check(state: &AppState, code: &str, version: i64, tried: &str, publish_next: &str) -> (String, bool) {
    match versions::go_live_if_unchanged(state, code, version).await {
        Ok(versions::AutoLive::Replaced(old)) => (
            format!(
                "{tried} It's live now in place of version {old}: guests see the change on their next screen, and the person can go \
                 back to version {old} with Roll back, under Versions on the app's card. Tell the person in one line what changed, in \
                 their words."
            ),
            false,
        ),
        Ok(versions::AutoLive::LiveMoved(live)) => (format!("{tried} {}", live_moved_line(version, live)), false),
        Ok(versions::AutoLive::NothingLive) => (format!("{tried} Next, call pocket_make with {publish_next}."), false),
        Err(e) => {
            let stay = match state.db.pocket_app_live_version(code).await {
                Ok(Some(old)) => format!("Guests stay on version {old}."),
                _ => "Nothing new is live.".to_string(),
            };
            fail(format!(
                "{tried} But it couldn't go live: {} {stay} Tell the person in one plain line that the change didn't go through.",
                e.message
            ))
        }
    }
}

/// The one line a passed check adds when the live version changed since the draft (Mira's
/// copy-check.md, made-live-keeps-rollback).
pub fn live_moved_line(version: i64, live: i64) -> String {
    format!(
        "But the live version changed since version {version} was drafted (version {live} is live now, after a roll back or a newer \
         edit), so nothing went live. Tell the person in one plain line that version {version} passed its check but isn't live, and \
         publish it only if they ask for this change again."
    )
}

async fn publish(state: &AppState, scope: &SelfScope, args: &Value) -> ToolResult {
    let (snap, version) = match target(state, scope, args, PUBLISH).await {
        Ok(t) => t,
        Err(e) => return fail(e),
    };
    let code = snap.row.code.clone();
    if let Err(e) = versions::go_live(state, &code, version).await {
        let why = match e.code {
            "not_passed" => format!("version {version} hasn't passed its check. Call pocket_make check with code \"{code}\" and version {version} first."),
            "no_such_version" => format!("the custom app {code} has no version {version}."),
            _ => e.message.clone(),
        };
        return fail(format!("Nothing was published: {why}"));
    }
    let snap = match crate::pocket::snapshot(state, &code).await {
        Ok(Some(s)) => s,
        _ => snap,
    };
    let join = super::santa_tool::santa_join(&crate::pocket::address::join(state, &snap).await);
    super::santa_tool::remember_join(&code, join.clone());
    // pocket-telegram: built from the link the reply gives (never a quick tunnel's), so the two agree
    let telegram = crate::pocket::address::telegram_url_now(&state.db, &code, join.as_ref().and_then(|j| j["anywhere_url"].as_str())).await;
    (published_text(&code, &snap.row.title, version, join.as_ref(), telegram.as_deref()), false)
}

/// The answer to a publish: the link the way the kit tools give it (desk_tool's `made_text`), and
/// (pocket-telegram) the link that opens the app in Telegram when there is one.
fn published_text(code: &str, title: &str, version: i64, join: Option<&Value>, telegram: Option<&str>) -> String {
    let link = join.and_then(|j| j["anywhere_url"].as_str().or(j["wifi_url"].as_str()));
    const TELL: &str = "Tell the person in two or three lines what guests can do in it, in their words, and give them the link.";
    let link_lines = match (link, join.map(|j| j["mode"].as_str() == Some("wifi"))) {
        (Some(u), Some(true)) => format!(
            "Guest link: {u}\nIt works only for phones on the same Wi-Fi as this computer. For guests elsewhere, kwant needs an address \
             that stays the same: the person's own https address or Tailscale Funnel.\n{TELL}"
        ),
        (Some(u), _) => match telegram {
            Some(t) => format!(
                "Guest link: {u}\nOpen in Telegram: {t}\nTell the person in two or three lines what guests can do in it, in their words, and give them \
                 both links: the Telegram one opens the app inside Telegram, ready to send to a chat."
            ),
            None => format!("Guest link: {u}\n{TELL}"),
        },
        (None, _) => "No guest link works on this kwant yet, so guests can't open the app. Tell the person in one line that it's made but \
                      can't be shared until kwant can be reached on the same Wi-Fi or has an address that stays the same (their own https \
                      address or Tailscale Funnel). Don't write a link yourself, and don't call it ready."
            .into(),
    };
    format!("Published: \"{title}\" (custom app {code}, version {version}) is live.\n{link_lines}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_kit_is_a_real_kit_and_only_four_have_a_chat_tool() {
        for (id, ..) in KITS {
            assert!(kits::kit(id).is_some(), "{id} is a kit");
            assert_ne!(id, kits::MADE_ID);
        }
        let with_tool: Vec<&str> = KITS.iter().map(|(id, ..)| *id).filter(|id| kit_tool(id).is_some()).collect();
        assert_eq!(with_tool, ["quiz", "santa", "desk", "split"]);
    }

    #[test]
    fn the_rules_name_the_order_and_every_kit() {
        let r = rules(&["quiz", "santa"]);
        assert!(r.find("(a) Remix a kit first").unwrap() < r.find("(b) Only if no kit fits").unwrap(), "{r}");
        assert!(r.contains(CUSTOM_APP), "{r}");
        for (id, ..) in KITS {
            assert!(r.contains(&format!("\n- {id}")), "{id} in {r}");
        }
        assert!(r.ends_with("On this kwant now: quiz (pocket_create), santa (santa_create)."), "{r}");
        assert!(rules(&[]).ends_with("On this kwant now: no kit you can make from chat."));
    }

    #[test]
    fn the_rules_explain_path_b_and_every_block() {
        assert!(RULES.contains(BLOCKS_CANT), "{RULES}");
        for a in [DRAFT, CHECK, PUBLISH] {
            assert!(RULES.contains(&format!("{{\"action\": \"{a}\"")), "{a} in {RULES}");
        }
        for b in crate::pocket::made::blocks::BLOCK_TYPES {
            assert!(RULES.contains(&format!("{{\"type\": \"{b}\"")), "block {b} in {RULES}");
        }
        for r in ["everyone", "mine", "host", "after_reveal", "guest_one", "guest_many", "server"] {
            assert!(RULES.contains(r), "{r} in {RULES}");
        }
        // pa12-money: every field type, the split action and its two guest actions
        for ty in crate::pocket::made::spec::TYPES {
            assert!(RULES.contains(&format!("{{\"type\": \"{ty}\"")), "field type {ty} in {RULES}");
        }
        for a in ["split {", "split_add {", "settle {", "undo_paid {", "undo_paid."] {
            assert!(RULES.contains(a), "{a} in {RULES}");
        }
        assert!(!RULES.contains("can't make a custom app"), "{RULES}");
        // Decide what the blocks can't do before promising the custom app (Mira F1)
        assert!(RULES.find(BLOCKS_CANT).unwrap() < RULES.find(CUSTOM_APP).unwrap(), "{RULES}");
        assert!(RULES.contains("never promise them host buttons, a remote or a big screen"), "{RULES}");
    }

    #[test]
    fn the_shelf_example_in_the_rules_passes_the_validator() {
        let at = RULES.find("{\"format\": \"made/1\", \"title\": \"Book swap shelf\"").expect("the shelf example");
        let tail = &RULES[at..];
        let end = tail.find("\n\n").unwrap_or(tail.len());
        let spec: Value = serde_json::from_str(&tail[..end].replace('\n', "")).expect("the example is JSON");
        made_spec::validate(&spec).expect("the example is a valid made/1 spec");
    }

    #[test]
    fn spec_and_version_arguments() {
        assert!(spec_arg(&json!({"spec": {"format": "made/1"}})).is_ok());
        assert_eq!(spec_arg(&json!({"spec": "{\"format\": \"made/1\"}"})).unwrap()["format"], "made/1");
        assert_eq!(spec_arg(&json!({"spec": "{nope"})).unwrap_err(), "spec isn't valid JSON.");
        assert_eq!(spec_arg(&json!({"spec": [1]})).unwrap_err(), "spec must be a JSON object.");
        assert!(spec_arg(&json!({})).unwrap_err().starts_with("A draft needs spec"));
        assert_eq!(version_arg(&json!({"version": 2})), Ok(2));
        assert_eq!(version_arg(&json!({"version": " 3 "})), Ok(3));
        for bad in [json!({}), json!({"version": 0}), json!({"version": -1}), json!({"version": 1.5}), json!({"version": "x"})] {
            assert!(version_arg(&bad).is_err(), "{bad}");
        }
    }

    /// The (c) example code in RULES, joined the way the Rust string joins it.
    fn rules_example() -> versions::Screen {
        let at = RULES.find("\nhtml: ").expect("the example html") + "\nhtml: ".len();
        let html_end = RULES[at..].find("\njs: ").expect("the example js") + at;
        let js_at = html_end + "\njs: ".len();
        let js_end = RULES[js_at..].find("\n\n").expect("the end of the example") + js_at;
        versions::Screen { html: RULES[at..html_end].to_string(), css: String::new(), js: RULES[js_at..js_end].to_string() }
    }

    fn shelf_with_secret(secret: &str) -> Value {
        json!({
            "format": "made/1",
            "title": "Book swap shelf",
            "collections": {"shelf": {"read": "everyone", "write": "guest_many", "max_per_guest": 3,
                "fields": {"title": {"type": "text", "max": 80}}}},
            "secrets": {"answers": [secret]}
        })
    }

    #[test]
    fn the_rules_explain_path_c_and_edits() {
        let b = RULES.find("(b) Only if no kit fits").unwrap();
        let c = RULES.find("(c) Only if the blocks can't show something").expect("path (c)");
        assert!(b < c, "{RULES}");
        for want in [
            "\"screens_code\": {\"phone\": {\"html\"",
            "Never for sound, drawing, maps, photos, payments or sign-ins: (c) can't do those either.",
            "kwant.onState(function (s) { draw(s); });",
            "kwant.act('vote', { collection: 'picks', value: id });",
            "‹secret N›",
            "To change a live app (\"make the timer 20 seconds\"), draft again with its code",
            "Guests keep the old version until the new one passes its check",
            "Write code for a pocket app only as (c) says, and never make two pockets for one ask.",
        ] {
            assert!(RULES.contains(want), "{want} in {RULES}");
        }
        assert!(!RULES.contains("Don't write code, HTML or scripts for a pocket app yourself"), "{RULES}");
        assert!(RULES.contains(&MAX_TRIES.to_string()), "{RULES}");
    }

    #[test]
    fn the_screen_code_example_in_the_rules_passes_lint_and_holds_no_secret() {
        let ex = rules_example();
        assert!(ex.html.starts_with("<section class=\"mb\"") && ex.html.contains("Book title</span>"), "{}", ex.html);
        assert!(ex.js.starts_with("function h(") && ex.js.ends_with("t.value = ''; });"), "{}", ex.js);
        let report = lint::lint(lint::Surface::Phone, &ex.html, &ex.css, &ex.js);
        assert!(report.refusals.is_empty(), "{:?}", report.refusals);
        let code = ScreensCode { phone: ex.clone(), screen: None };
        assert_eq!(screens_gate(&shelf_with_secret("lighthouse9"), &code), Ok(()));
        versions::document(versions::Surface::Phone, &ex).expect("the example makes a document");
    }

    #[test]
    fn screens_code_argument() {
        let ok = json!({"phone": {"html": "<p>Hi</p>", "js": "kwant.onState(function (s) {});"}});
        let want = ScreensCode {
            phone: versions::Screen { html: "<p>Hi</p>".into(), css: String::new(), js: "kwant.onState(function (s) {});".into() },
            screen: None,
        };
        assert_eq!(screens_arg(&json!({})), Ok(None));
        assert_eq!(screens_arg(&json!({"screens_code": null})), Ok(None));
        assert_eq!(screens_arg(&json!({"screens_code": ok})), Ok(Some(want.clone())));
        assert_eq!(screens_arg(&json!({"screens_code": ok.to_string()})), Ok(Some(want)), "JSON text, as some models send it");
        let both = json!({"phone": {"html": "<p>a</p>"}, "screen": {"html": "<p>b</p>", "css": "p{margin:0}"}});
        let got = screens_arg(&json!({"screens_code": both})).unwrap().unwrap();
        assert_eq!(got.screen.unwrap().css, "p{margin:0}");
        for (bad, says) in [
            (json!("{nope"), "screens_code isn't valid JSON."),
            (json!([1]), "screens_code must be a JSON object"),
            (json!({"screen": {"html": "<p>b</p>"}}), "screens_code needs phone"),
            (json!({"phone": {"html": "<p>a</p>"}, "remote": {"html": "<p>r</p>"}}), "not \"remote\"; the host's remote is always kwant's own"),
            (json!({"phone": "<p>a</p>"}), "screens_code.phone must be an object"),
            (json!({"phone": {"html": "<p>a</p>", "head": "<script>"}}), "screens_code.phone takes html, css and js, not \"head\""),
            (json!({"phone": {"html": "<p>a</p>", "js": 3}}), "screens_code.phone.js must be a string."),
            (json!({"phone": {"html": "  ", "js": "x"}}), "screens_code.phone needs html"),
        ] {
            let e = screens_arg(&json!({"screens_code": bad})).unwrap_err();
            assert!(e.contains(says), "{bad}: {e}");
        }
    }

    #[test]
    fn the_gate_scans_for_secrets_before_lint_and_never_repeats_one() {
        let spec = shelf_with_secret("lighthouse9");
        let ex = rules_example();
        // A secret in a button's text, on a screen that also breaks a lint rule: the secret is
        // what's refused, and the answer names its place in the spec, not its value
        for (part, phone) in [
            ("html", versions::Screen { html: format!("<form></form><button type=\"button\">Lighthouse9</button>{}", ex.html), ..ex.clone() }),
            ("css", versions::Screen { css: "/* lighthouse9 */".into(), ..ex.clone() }),
            ("js", versions::Screen { js: format!("var a = 'lighthouse9'; {}", ex.js), ..ex.clone() }),
        ] {
            let e = screens_gate(&spec, &ScreensCode { phone, screen: None }).unwrap_err();
            assert!(e.starts_with("The phone screen shows a secret before the reveal (secrets.answers[0])"), "{part}: {e}");
            assert!(!e.to_lowercase().contains("lighthouse9"), "{part}: {e}");
        }
        // The big screen is gated too
        let screen = versions::Screen { html: "<p>lighthouse9</p>".into(), css: String::new(), js: String::new() };
        let e = screens_gate(&spec, &ScreensCode { phone: ex.clone(), screen: Some(screen) }).unwrap_err();
        assert!(e.starts_with("The big screen shows a secret before the reveal (secrets.answers[0])"), "{e}");
        // No secret: K2's first refusal, per surface
        let form = versions::Screen { html: format!("<form></form>{}", ex.html), ..ex.clone() };
        let e = screens_gate(&spec, &ScreensCode { phone: form, screen: None }).unwrap_err();
        assert!(e.starts_with("On the phone screen: "), "{e}");
        let pw = versions::Screen { html: format!("<input type=\"password\">{}", ex.html), ..ex.clone() };
        assert!(screens_gate(&spec, &ScreensCode { phone: pw, screen: None }).unwrap_err().starts_with("On the phone screen: "));
    }

    #[test]
    fn answers_quote_only_the_redacted_spec_and_reports_that_name_a_secret_are_hidden() {
        let spec = shelf_with_secret("lighthouse9");
        let b = builder_spec(&spec);
        assert!(b.contains("‹secret 1›") && !b.contains("lighthouse9"), "{b}");
        assert_eq!(scrubbed("found no button in the app to play a round with", &spec), "found no button in the app to play a round with");
        let s = scrubbed("the phone showed Lighthouse9", &spec);
        assert!(!s.to_lowercase().contains("lighthouse9") && s.contains("its report named a secret"), "{s}");
    }

    #[test]
    fn tries_count_in_a_row_and_move_with_a_new_app() {
        let (new, app) = ("test|new:k_tries", "test|code:TRIES1");
        assert_eq!(bump_tries(new), 1);
        assert_eq!(bump_tries(new), 2);
        carry_tries(new, app);
        assert_eq!(bump_tries(new), 1, "the new-app count moved to the app");
        assert_eq!(bump_tries(app), 3);
        assert_eq!(clear_tries(app), 3);
        assert_eq!(bump_tries(app), 1, "a passed check starts the count again");
        clear_tries(app);
        clear_tries(new);
    }

    #[test]
    fn the_published_answer_gives_the_link_like_the_kit_tools() {
        let any = json!({"mode": "anywhere", "anywhere_url": "https://a.example/p/ABC"});
        let t = published_text("ABC", "Shelf", 1, Some(&any), None);
        assert!(t.ends_with("Guest link: https://a.example/p/ABC\nTell the person in two or three lines what guests can do in it, in their words, and give them the link."), "{t}");
        let wifi = json!({"mode": "wifi", "wifi_url": "http://192.168.1.2:8790/p/ABC"});
        let t = published_text("ABC", "Shelf", 2, Some(&wifi), None);
        assert!(t.contains("Guest link: http://192.168.1.2:8790/p/ABC\nIt works only for phones on the same Wi-Fi") && t.contains("Tailscale Funnel"), "{t}");
        let t = published_text("ABC", "Shelf", 1, None, None);
        assert!(t.contains("No guest link works on this kwant yet") && t.ends_with("Don't write a link yourself, and don't call it ready."), "{t}");
        assert!(!t.contains("give them the link"), "no link to give (Mira F3): {t}");
        assert!(t.starts_with("Published: \"Shelf\" (custom app ABC, version 1) is live."), "{t}");
    }

    /// pocket-telegram: with a Telegram link the reply names it on its own line after the guest
    /// link and asks for both; without one (Wi-Fi, no link, setting off) nothing about Telegram.
    #[test]
    fn the_published_answer_names_the_telegram_link_when_there_is_one() {
        let tg = "https://t.me/kwantAppsBot?startapp=k1YS5leGFtcGxlL2FiY2RlZg";
        let any = json!({"mode": "anywhere", "anywhere_url": "https://a.example/p/abcdef"});
        let t = published_text("abcdef", "Shelf", 1, Some(&any), Some(tg));
        assert!(t.contains(&format!("Guest link: https://a.example/p/abcdef\nOpen in Telegram: {tg}\n")), "{t}");
        assert!(t.ends_with("give them both links: the Telegram one opens the app inside Telegram, ready to send to a chat."), "{t}");
        for t in [published_text("abcdef", "Shelf", 1, Some(&any), None), published_text("abcdef", "Shelf", 1, None, None)] {
            assert!(!t.contains("Telegram"), "{t}");
        }
    }
}
