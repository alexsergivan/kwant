//! The delivery check (0.8.0 P4, P9 and P10): after a turn, compare what the person expected to
//! see in the chat with what the turn really did, before its reply is saved.
//!
//! - A reply that claims a picture ("Here is the mockup…") when the turn shared none gets the
//!   turn's last screenshot shared under it, or [`NO_PICTURE_LINE`](super::picture_claims::NO_PICTURE_LINE) when there is none (P4; the
//!   claim matcher is [`super::picture_claims`]).
//! - A turn whose plan expected an image or a link and that delivered neither gets one automatic
//!   continuation naming exactly what is missing (P9, P10). A continuation never continues again.
//!   If it still shares no image, its reply gets [`NO_PICTURE_LINE`](super::picture_claims::NO_PICTURE_LINE).
//!   Only a firm plan continues ([`DeliveryPlan::firm`]): a lean one ("@Ann look at this") is
//!   recorded as a hit or a miss and gets the no-picture line only when the reply claims a picture.
//!   A missing link continues only a turn that changed something ([`Seen::edited`]) and whose
//!   plan didn't come from a question ([`DeliveryPlan::question`]): otherwise there is nothing to
//!   push, and the continuation only said "There's no PR or branch to link" in a second reply
//!   (one-ask-one-reply, #1808, #1809). The link still counts as missing in the delivery note.
//! - The result is recorded as a delivery hit or miss ([`record_delivery_note`]).
//! - Follow-through (0.9.4): a turn whose last tool step failed or was refused and whose reply
//!   ends on a plan it didn't carry out ("I'll check the file sizes next.", see [`promise_line`])
//!   gets the same one continuation, told to retry, try another way, or end with a
//!   `Blocked: <what>. <what unblocks it>` line. It needs no plan. If the continuation still ends
//!   on a promise after a failed step, its reply gets [`follow_line`], and (22j) the save step
//!   stores kwant's own [`blocked_text`] on it, so the lead's chain is Blocked at once (one card
//!   naming the step and its error) instead of looping through keep-going turns. A step the
//!   person declined on an approval card is never pushed again. Follow-through is never a
//!   delivery note.
//! - Home (27e): on a turn with Home Assistant's tools, a reply that says a device changed
//!   ("Unlocking the front door now.", see [`super::home_claims`]) when no Home Assistant step
//!   that changes something worked, or a reply after reads of the home that all failed, gets the
//!   same one continuation ([`Missing::HomeChange`], [`Missing::HomeRead`]). If the continuation
//!   still claims the change, or still read nothing, its reply gets kwant's own line
//!   ([`home_change_line`], [`home_read_line`]). A change waiting on, unanswered on or declined on
//!   an approval card is never a miss. Never a delivery note.
//! - Deploys (kd4): on a turn in a space with Dev mode on, a reply that says it deployed or that
//!   something is live ("Deployed to production.", see [`super::deploy_claims`]) when no deploy
//!   step worked ([`deploy_backed`]) gets the same one continuation ([`Missing::DeployClaim`]).
//!   If the continuation still claims it, its reply gets kwant's own line ([`deploy_line`]). A
//!   reply that only says something is live ("Version 5 is live.") may be true with no deploy in
//!   it: its continuation may keep that after a look, and then gets no line ([`kept_state`]). Only
//!   a look after the last change counts, at the site the reply names if it names one
//!   ([`super::site_looks`]). It is backed from the start, with no second go, when the project's own
//!   upload script ran, or when the person said yes to putting it out and the bot then did
//!   something ([`DeploySeen::put_out`]). A deploy waiting on, unanswered on or declined on the production
//!   floor's card is never a miss. Never a delivery note.
//!
//! What the person expected comes from the turn's one `DeliveryPlan` (`src/router/delivery.rs`),
//! the same plan the prompt's "[What to deliver]" hint renders, read through [`Expect::from_plan`].
//! The continuation carries that plan; it never makes a new one from kwant's own prompt.

use super::deploy_claims::{claimed_after_a_try, claimed_deploy, claims_an_act, named_hosts};
use super::home_claims::{claimed_change, claimed_home_change};
use crate::mcp::prod_floor::{self, DevCtx, FloorKind};
use super::picture_claims::claims_picture;
use super::site_looks::{did_something, failed_change, going_out_runs, going_out_words, looks_in, runs_own_upload, SiteLooks};
use crate::router::delivery::{DeliveryPlan, Show};
use serde_json::Value;

/// What the person expects to see in the chat for one turn: the parts of the turn's
/// `DeliveryPlan` this check can verify. `image` is `plan.show` containing `Show::Image`, `link`
/// is `plan.show` containing `Show::Link`, `done_when` is `plan.done_when` and `firm` is `plan.firm`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Expect {
    pub image: bool,
    pub link: bool,
    pub done_when: Vec<String>,
    /// The person clearly asked ([`DeliveryPlan::firm`]): only then does a miss continue.
    pub firm: bool,
    /// The person only asked a question ([`DeliveryPlan::question`]): a missing link never
    /// continues.
    pub question: bool,
}

impl Expect {
    /// What the turn's plan lets this check verify: `image` from [`DeliveryPlan::wants_picture`],
    /// `link` from `Show::Link`, the plan's `done_when`, `firm` and `question`. `None` when it wants neither
    /// (Explain and Other plans), so those turns are not continued or recorded.
    pub fn from_plan(plan: &DeliveryPlan) -> Option<Self> {
        let (image, link) = (plan.wants_picture(), plan.show.contains(&Show::Link));
        (image || link).then(|| Expect {
            image,
            link,
            done_when: plan.done_when.clone(),
            firm: plan.firm,
            question: plan.question,
        })
    }
}

/// What the turn really did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Seen {
    /// It put an image into the chat (`share_file`, `browser_screenshot` with `share: true`).
    pub image_shared: bool,
    /// It took a screenshot (the one the guard can share).
    pub has_shot: bool,
    /// It pushed a commit or opened a PR (see [`pushed_in`]).
    pub pushed: bool,
    /// It ran at least one tool step (see [`tool_steps_in`]).
    pub ran_tools: bool,
    /// Its last tool step, when that one failed or was refused (see [`tool_steps_in`]). A later
    /// tool step that worked means the bot moved on: then this is `None`.
    pub failed_step: Option<FailedStep>,
    /// The person declined an approval card in it: that step is never pushed again.
    pub declined: bool,
    /// 27e: what it did with Home Assistant (see [`home_steps_in`]); `None` when it had no Home
    /// Assistant server.
    pub home: Option<HomeSeen>,
    /// 28i: a tool step that isn't one of the turn's Home Assistant servers' and can change
    /// something (not a read, see [`other_change_in`]) worked. Then a reply's claim counts as a
    /// home change only when it names something in the home (see [`home_miss`]).
    pub other_changed: bool,
    /// one-ask-one-reply (#1809): it changed files or commits (see [`edited_in`]). Only then can a
    /// missing link continue: a turn that changed nothing has nothing to push.
    pub edited: bool,
    /// kd4: what it did about deploys (see [`deploy_steps_in`]); `None` when the bot's space has
    /// Dev mode off, so no reply of the turn is checked for a deploy claim.
    pub deploy: Option<DeploySeen>,
    /// The sites it looked at after its last change (see [`looks_in`]): where [`DeploySeen::looked`]
    /// looked, and whether a look of an earlier turn still counts.
    pub looks: Option<SiteLooks>,
}

/// kd4: what a turn (or a delivery) in a space with Dev mode on did about deploys, as the
/// production floor ([`crate::mcp::prod_floor`]) sees them: a step it classifies as
/// [`FloorKind::Deploy`] or [`FloorKind::DeployMigration`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DeploySeen {
    /// A deploy step worked.
    pub worked: bool,
    /// The person allowed a deploy on the floor's card and that step didn't work.
    pub tried: bool,
    /// A deploy waited on, went unanswered on or was declined on the floor's card: the card is
    /// the answer, so a claim is never a miss.
    pub on_card: bool,
    /// After the last step that can have changed something, one read a page or an address outside
    /// this machine ([`super::site_looks`]), so the bot can have seen what is live.
    pub looked: bool,
    /// A reply of the delivery said the bot deployed ([`claims_an_act`]), see [`Self::said`].
    pub acted: bool,
    /// Something went out in a way the floor doesn't call a deploy: the project's own upload script
    /// ran ([`runs_own_upload`]), or the person said yes to putting it out and what the bot did
    /// after that worked ([`did_after_a_yes`]). Backs a state, never an act.
    pub put_out: bool,
}

impl DeploySeen {
    /// ...with what the turn's own `reply` said it did. A second reply that only says "It's live."
    /// is still held to the first one's "Deployed to production."
    pub fn said(mut self, reply: &str) -> DeploySeen {
        self.acted |= claims_an_act(reply);
        self
    }

    fn join(&mut self, other: DeploySeen) {
        self.worked |= other.worked;
        self.tried |= other.tried;
        self.on_card |= other.on_card;
        self.acted |= other.acted;
        self.put_out |= other.put_out;
    }
}

/// kd4: whether what the turn did backs a claim that it deployed. Today that is a deploy step
/// that worked. kd2 (deploy records) adds "a `succeeded` deployment record for this space in
/// this delivery" here, as one more way to be backed; nothing else changes.
pub fn deploy_backed(deploy: &DeploySeen) -> bool {
    deploy.worked
}

/// Whether the floor classifies `floor` as a deploy.
fn is_deploy(kind: FloorKind) -> bool {
    matches!(kind, FloorKind::Deploy | FloorKind::DeployMigration)
}

/// The tool's own part of a step's tool name, to pair a card with its call: `Bash`,
/// `mcp__fly__deploy` and codex's `mcp__kwnt__fly__deploy` are `Bash`, `deploy`, `deploy`.
fn bare_tool(tool: &str) -> &str {
    tool.rsplit("__").next().unwrap_or(tool)
}

/// Whether a tool step's call is one the floor classifies as a deploy, from what the step kept:
/// a shell command (its `detail`), or an MCP tool's name (`mcp__cloudflare__pages_deploy`).
fn step_deploys(tool: &str, detail: Option<&str>, ctx: &DevCtx) -> bool {
    if crate::drivers::activity::is_shell_tool(tool) {
        return detail.and_then(|c| prod_floor::shell_reason(c, ctx)).is_some_and(|f| is_deploy(f.kind));
    }
    let Some((server, name)) = tool.strip_prefix("mcp__").and_then(|r| r.split_once("__")) else { return false };
    // codex names kwant's servers `mcp__kwnt__<server>__<tool>`
    let (server, name) = match (server, name.split_once("__")) {
        (crate::mcp::RESERVED_SERVER_NAME, Some((s, t))) => (s, t),
        _ => (server, name),
    };
    let req = crate::mcp::ToolApprovalRequest {
        kwant_id: String::new(),
        kwant_name: String::new(),
        turn_id: String::new(),
        tool_name: tool.to_string(),
        server: server.to_string(),
        tool: name.to_string(),
        arguments: serde_json::json!({}),
        builtin: None,
        smart: None,
        payment: None,
        click: None,
    };
    prod_floor::reason(&req, ctx).is_some_and(|f| is_deploy(f.kind))
}

/// kd4: what a turn did about deploys, from its saved activity (`{"steps": [...]}`), for a space
/// with Dev mode on (`ctx`). `deploy_cards` are the `ref_id`s of the turn's approval cards the
/// floor raised for a deploy (their `prod_floor.kind` is `deploy` or `deploy_migration`).
///
/// A deploy worked when a tool step that ended ok is one the floor classifies as a deploy
/// ([`step_deploys`]), or when the person allowed a deploy card and the call it was for (the
/// last step of the same tool started before the card, else the first one after it) ended ok.
/// The card covers what a step doesn't keep (kwant's own `execute_shell` keeps no command).
pub fn deploy_steps_in(activity: Option<&Value>, ctx: &DevCtx, deploy_cards: &[String]) -> DeploySeen {
    let mut seen = DeploySeen { looked: looks_in(activity).any(), ..Default::default() };
    let steps = activity.and_then(|a| a["steps"].as_array()).map(Vec::as_slice).unwrap_or_default();
    let ok = |s: &Value| matches!(s["status"].as_str(), Some("ok" | "done"));
    for (i, step) in steps.iter().enumerate() {
        let Some(tool) = step["tool"].as_str() else { continue };
        match step["kind"].as_str() {
            Some("tool") if ok(step) && step_deploys(tool, step["detail"].as_str(), ctx) => seen.worked = true,
            Some("tool") if ok(step) && crate::drivers::activity::is_shell_tool(tool) => {
                seen.put_out |= step["detail"].as_str().is_some_and(runs_own_upload);
            }
            Some("approval") if step["ref_id"].as_str().is_some_and(|r| deploy_cards.iter().any(|c| c == r)) => {
                match step["status"].as_str().unwrap_or("") {
                    "waiting" | "declined" | "unanswered" | "stopped" => seen.on_card = true,
                    "ok" | "done" => {
                        let same = |s: &&Value| s["kind"] == "tool" && s["tool"].as_str().is_some_and(|t| bare_tool(t) == bare_tool(tool));
                        let call = steps[..i].iter().rev().find(same).or_else(|| steps[i + 1..].iter().find(same));
                        match call {
                            Some(c) if ok(c) => seen.worked = true,
                            Some(c) if matches!(c["status"].as_str(), Some("running" | "waiting")) => seen.on_card = true,
                            _ => seen.tried = true,
                        }
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }
    if seen.worked {
        seen.tried = false;
    }
    seen
}

/// kd4: [`deploy_steps_in`] for a turn of `kwant_id`, or `None` when the bot's space has Dev mode
/// off (the floor doesn't apply there, so nothing is checked). The floor's context is built the
/// way the floor builds it for a card ([`crate::server::dev::floor::ctx_for_kwant`]), with the
/// turn's folder; the deploy cards are read from the turn's approval steps' stored tickets.
/// `turn_id` is the turn's, and `answers_question` the question whose late answer it carries on from: a yes
/// to one of its questions can back what it says is live ([`did_after_a_yes`]).
pub async fn deploy_seen(
    db: &crate::db::Database,
    kwant_id: &str,
    folder: Option<&std::path::Path>,
    activity: Option<&Value>,
    turn_id: &str,
    answers_question: Option<&str>,
) -> Option<DeploySeen> {
    let (_, ctx) = super::dev::floor::ctx_for_kwant(db, kwant_id, folder.map(|f| (f, f))).await?;
    let steps = activity.and_then(|a| a["steps"].as_array()).map(Vec::as_slice).unwrap_or_default();
    let mut cards = Vec::new();
    for id in steps.iter().filter(|s| s["kind"] == "approval").filter_map(|s| s["ref_id"].as_str()) {
        let Ok(Some(card)) = db.get_approval(id).await else { continue };
        let details = serde_json::from_str::<Value>(&card.parameters).unwrap_or_default();
        if matches!(details["prod_floor"]["kind"].as_str(), Some("deploy" | "deploy_migration")) {
            cards.push(id.to_string());
        }
    }
    let mut seen = deploy_steps_in(activity, &ctx, &cards);
    if !seen.worked && !seen.put_out {
        let asked = db.answered_outside(kwant_id, turn_id, answers_question).await.unwrap_or_default();
        seen.put_out = did_after_a_yes(activity, &asked, &ctx);
    }
    Some(seen)
}

/// Whether the person said yes to putting something out and what the bot did after it worked:
/// steps that can change something ended ok ([`did_something`]), and a later one made up for each
/// that failed ([`made_up_for`]), so the last one never failed. `asked` are the turn's answered questions about
/// something outside, oldest answer first. An answer to a later one of them ends what an earlier yes
/// lets go. In a turn too long to keep whole, how it ended isn't known.
fn did_after_a_yes(activity: Option<&Value>, asked: &[crate::db::questions::Question], ctx: &DevCtx) -> bool {
    if activity.is_some_and(|a| a["dropped"].as_u64().unwrap_or(0) > 0) {
        return false;
    }
    let steps = activity.and_then(|a| a["steps"].as_array()).map(Vec::as_slice).unwrap_or_default();
    let started = |s: &Value| s["started_at"].as_str().and_then(|t| chrono::DateTime::parse_from_rfc3339(t).ok()).map(|t| t.timestamp_millis());
    let about: Vec<(i64, bool)> = asked
        .iter()
        .filter_map(|q| Some((q, q.answer.as_deref()?, q.answered_at?.timestamp_millis())))
        .filter(|(q, answer, _)| asks_to_put_out(&q.question, answer))
        .map(|(q, answer, at)| (at, plain_yes(answer) && !asks_the_opposite(&q.question)))
        .collect();
    // The last answer before a step says whether it may go out
    let let_go = |s: &&Value| started(s).is_some_and(|t| about.iter().rfind(|(at, _)| *at <= t).is_some_and(|(_, yes)| *yes));
    let after: Vec<&Value> = steps.iter().filter(let_go).filter(|s| did_something(s) || failed_change(s)).collect();
    !after.is_empty() && after.iter().enumerate().all(|(i, s)| did_something(s) || made_up_for(s, &after[i + 1..], ctx))
}

/// Whether one of the `later` steps that worked makes up for `failed`. For an upload or a deploy it
/// has to be one of the same kind: a build after it puts nothing out. When the failed command isn't
/// known to its end, it may have been one, so what makes up for it must be able to be one too.
/// The same command again makes up for it, whatever it is. When it only named an upload, like a commit
/// that failed, none is missing, and a name makes up for it.
fn made_up_for(failed: &Value, later: &[&Value], ctx: &DevCtx) -> bool {
    let (kinds, known) = tried_to_put_out(failed, false, ctx);
    let ran = kinds.is_empty() || !tried_to_put_out(failed, true, ctx).0.is_empty();
    let command = command_of(failed).filter(|c| known && !c.trim().is_empty());
    later.iter().filter(|s| did_something(s)).any(|s| {
        let (worked, whole) = tried_to_put_out(s, ran, ctx);
        let again = command.is_some() && command_of(s) == command;
        again || if kinds.is_empty() { known || !whole || !worked.is_empty() } else { kinds.iter().any(|k| worked.contains(k)) }
    })
}

/// The kinds of upload or deploy in `step`, and whether all it ran is known. With `ran`, only those it
/// ran ([`going_out_runs`]): the script with `--dry-run`, or a commit of it, puts nothing out.
/// Without, a name is enough ([`going_out_words`]).
fn tried_to_put_out(step: &Value, ran: bool, ctx: &DevCtx) -> (Vec<String>, bool) {
    let tool = step["tool"].as_str().unwrap_or("");
    let shell = crate::drivers::activity::is_shell_tool(tool);
    let command = command_of(step);
    let text = if shell { command.or(step["title"].as_str()).unwrap_or("") } else { bare_tool(tool) };
    let mut kinds = if shell && ran { going_out_runs(text) } else { going_out_words(text) };
    if step_deploys(tool, Some(text), ctx) {
        kinds.push("deploy".into());
    }
    (kinds, !shell || command.is_some_and(|c| !c.ends_with('…')))
}

/// The command of a shell step. A failed one has it only in its title, which keeps the first 80
/// characters.
fn command_of(step: &Value) -> Option<&str> {
    if !crate::drivers::activity::is_shell_tool(step["tool"].as_str()?) {
        return None;
    }
    let titled = || step["title"].as_str().and_then(|t| t.strip_prefix("Running `")).map(|t| t.trim_end_matches('`'));
    if did_something(step) { step["detail"].as_str().or_else(titled) } else { titled() }
}

/// Whether a question, or the answer to it, is about putting something out: "May the new page
/// go public?", "Yes, publish it". Not one about a message or a payment: "Send the release
/// email?".
fn asks_to_put_out(question: &str, answer: &str) -> bool {
    const STARTS: &[&str] = &["publish", "upload", "updat", "deploy", "releas"];
    const WHOLE: &[&str] = &["public", "publicly", "live"];
    const OTHER: &[&str] = &[
        "email", "emails", "mail", "newsletter", "send", "message", "messages", "invoice", "pay", "payment", "payments", "buy", "purchase", "refund",
    ];
    let text = format!("{question} {answer}").to_lowercase();
    let words: Vec<&str> = text.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect();
    words.iter().any(|w| WHOLE.contains(w) || STARTS.iter().any(|s| w.starts_with(s))) && !words.iter().any(|w| OTHER.contains(w))
}

/// Whether `question` asks to keep something in or take it back, so a yes puts nothing out: "Shall I
/// wait before publishing?", "Cancel the upload?". Only its asking sentences are read: "It isn't
/// public yet. Publish it?" is no such question.
fn asks_the_opposite(question: &str) -> bool {
    const OPPOSITE: &[&str] = &["not", "wait", "hold", "cancel", "stop", "skip", "leave", "keep", "postpone", "delay", "pause", "down", "off", "back"];
    let mut asks: Vec<&str> = question.split_inclusive(['?', '!', '\n']).flat_map(|s| s.split(". ")).filter(|s| s.ends_with('?')).collect();
    if asks.is_empty() {
        asks.push(question);
    }
    asks.iter().any(|s| has_word(s, OPPOSITE))
}

/// A yes ([`super::stage_engine::says_yes`]) that asks nothing back, puts nothing off and calls
/// nothing off: not "OK, but wait until Monday", "OK, cancel it" or "OK, what does it change?".
fn plain_yes(answer: &str) -> bool {
    const PUTS_OFF: &[&str] = &[
        "not", "no", "never", "don't", "dont", "wait", "later", "hold", "until", "unless", "tomorrow", "after", "once", "first", "next", "monday",
        "tuesday", "wednesday", "thursday", "friday", "saturday", "sunday", "cancel", "skip", "stop", "leave", "back", "instead", "only", "draft",
        "private",
    ];
    super::stage_engine::says_yes(answer) && !answer.contains('?') && !has_word(answer, PUTS_OFF)
}

fn has_word(text: &str, list: &[&str]) -> bool {
    let lower = text.to_lowercase().replace('’', "'");
    lower.split(|c: char| !(c.is_alphanumeric() || c == '\'')).any(|w| list.contains(&w))
}

/// 27e: what a turn (or a delivery) did with a Home Assistant server's tools.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HomeSeen {
    /// A Home Assistant call that can change something worked (anything but its reads).
    pub changed: bool,
    /// Such a call ran and didn't work.
    pub change_failed: bool,
    /// Such a call waited on, went unanswered on or was declined on an approval card: the card
    /// is the answer, so it is never a miss.
    pub on_card: bool,
    /// How many of its reads (`GetLiveContext`, `GetDateTime`) ended.
    pub reads: u32,
    /// One of them worked.
    pub read_ok: bool,
    /// The first failed read's error (see [`FailedStep::error`]).
    pub read_error: Option<String>,
}

impl HomeSeen {
    fn join(&mut self, other: &HomeSeen) {
        self.changed |= other.changed;
        self.change_failed |= other.change_failed;
        self.on_card |= other.on_card;
        self.reads += other.reads;
        self.read_ok |= other.read_ok;
        if self.read_error.is_none() {
            self.read_error = other.read_error.clone();
        }
    }
}

/// The Home Assistant tool a step's `tool` names, when it is one of `servers`' (the turn's Home
/// Assistant servers, by their names in kwant): `mcp__house__intent__HassTurnOff` and codex's
/// `mcp__kwnt__house__intent__HassTurnOff` are `intent__HassTurnOff`.
fn home_tool<'a>(tool: &'a str, servers: &[String]) -> Option<&'a str> {
    let rest = tool.strip_prefix("mcp__").unwrap_or(tool);
    let rest = rest.strip_prefix(crate::mcp::RESERVED_SERVER_NAME).and_then(|r| r.strip_prefix("__")).unwrap_or(rest);
    servers.iter().filter(|s| !s.is_empty()).find_map(|s| {
        let after = rest.strip_prefix(s.as_str())?;
        after.strip_prefix("__").or_else(|| after.strip_prefix('-')).filter(|t| !t.is_empty())
    })
}

/// Whether a Home Assistant tool only reads the home.
fn home_read(tool: &str) -> bool {
    crate::mcp::home_floor::is_home_read(tool) || ["GetLiveContext", "GetDateTime"].iter().any(|r| tool.ends_with(r))
}

/// Tools that only look, past [`super::restart_resume::read_only`]'s reads: kwant's own
/// `web_fetch`, `search` and `browser_read`, opening a page (kwant's own link open is
/// `browser_open`) and moving around in it.
const LOOKS: &[&str] = &[
    "web_fetch", "fetch", "search", "read", "page", "cite", "open", "navigate", "back", "forward", "reload", "scroll", "tab_switch",
    "tab_new", "wait_ms", "hover",
];

/// 28i: whether a tool step that isn't one of `servers`' (the turn's Home Assistant servers) and
/// can change something worked: anything but a read (a web search, a fetch, a file read, a page
/// look). An unknown tool counts as a change, like `echo` or `Bash`; this only narrows which
/// claims are about the home, so a misjudged read leaves the object check in [`home_miss`].
pub fn other_change_in(activity: Option<&Value>, servers: &[String]) -> bool {
    let steps = activity.and_then(|a| a["steps"].as_array()).map(Vec::as_slice).unwrap_or_default();
    steps.iter().any(|step| {
        let Some(tool) = step["tool"].as_str() else { return false };
        step["kind"].as_str() == Some("tool")
            && matches!(step["status"].as_str(), Some("ok" | "done"))
            && home_tool(tool, servers).is_none()
            && !only_looks(tool)
    })
}

/// Whether `tool` is known to only read or look: [`super::restart_resume::read_only`]'s reads and
/// [`LOOKS`].
pub(super) fn only_looks(tool: &str) -> bool {
    let bare = tool.rsplit("__").next().unwrap_or(tool).to_ascii_lowercase();
    let bare = bare.trim_start_matches("agent_").trim_start_matches("browser_");
    super::restart_resume::read_only(tool) || LOOKS.contains(&bare)
}

/// 27e: what the turn did with the Home Assistant servers named `servers`, from its saved
/// activity (`{"steps": [...]}`). `None` when the turn had none.
pub fn home_steps_in(activity: Option<&Value>, servers: &[String]) -> Option<HomeSeen> {
    if servers.is_empty() {
        return None;
    }
    let mut home = HomeSeen::default();
    let steps = activity.and_then(|a| a["steps"].as_array()).map(Vec::as_slice).unwrap_or_default();
    for step in steps {
        let Some(tool) = step["tool"].as_str().and_then(|t| home_tool(t, servers)) else { continue };
        let status = step["status"].as_str().unwrap_or("");
        let read = home_read(tool);
        match (step["kind"].as_str(), read, status) {
            (Some("approval"), false, "waiting" | "declined" | "unanswered" | "stopped") => home.on_card = true,
            (Some("tool"), false, "ok" | "done") => home.changed = true,
            (Some("tool"), false, "unanswered" | "waiting") => home.on_card = true,
            (Some("tool"), false, "failed") => home.change_failed = true,
            (Some("tool"), true, "ok" | "done") => {
                home.reads += 1;
                home.read_ok = true;
            }
            (Some("tool"), true, "failed") => {
                home.reads += 1;
                if home.read_error.is_none() {
                    let detail = step["detail"].as_str().unwrap_or("");
                    // Home Assistant answers a miss as `{"error": "No exposed entities…"}`
                    let detail = serde_json::from_str::<Value>(detail).ok().and_then(|v| v["error"].as_str().map(str::to_string)).unwrap_or_else(|| detail.to_string());
                    home.read_error = FailedStep { tool: tool.into(), title: String::new(), detail }.error();
                }
            }
            _ => {}
        }
    }
    Some(home)
}

/// A tool step that failed or was refused: the tool's name, the step's short title and (22j) its
/// `detail`, which for a failed step is why it failed (see [`crate::drivers::activity`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FailedStep {
    pub tool: String,
    pub title: String,
    pub detail: String,
}

/// Longest error quoted from a failed step's detail (characters).
const MAX_ERROR_CHARS: usize = 160;

impl FailedStep {
    /// What the step did, for a sentence: its title without the "Running "/"Using " kwant puts in
    /// front ("`journalctl -u bot`"), or the tool's name when it has no title.
    pub fn name(&self) -> String {
        let title = self.title.trim();
        let bare = ["Running ", "Using "].iter().find_map(|p| title.strip_prefix(p)).unwrap_or(title).trim();
        if bare.is_empty() { self.tool.clone() } else { clip(bare, MAX_QUOTE_CHARS) }
    }

    /// The first non-empty line of the step's detail (why it failed), at most
    /// [`MAX_ERROR_CHARS`], without a closing full stop. `None` when it has none.
    pub fn error(&self) -> Option<String> {
        let line = self.detail.lines().map(str::trim).find(|l| !l.is_empty())?;
        let line = cut_at_word(line, MAX_ERROR_CHARS);
        let line = line.trim_end_matches(['.', ' ']);
        (!line.is_empty()).then(|| line.to_string())
    }
}

/// 22j: kwant's own `meta.blocked` text for `bot`'s reply that still ended on a promise after
/// `step` failed: "<Bot> couldn't run <step>: <error>." It becomes the Blocked card's question
/// ("Blocked: …", see [`super::keep_going`]).
pub fn blocked_text(bot: &str, step: &FailedStep) -> String {
    match step.error() {
        Some(error) if error.ends_with('…') => format!("{bot} couldn't run {}: {error}", step.name()),
        Some(error) => format!("{bot} couldn't run {}: {error}.", step.name()),
        None => format!("{bot} couldn't run {}.", step.name()),
    }
}

impl Seen {
    /// This turn's `self` counted with what its delivery's earlier turns did (`so_far`, which it
    /// then joins): an image shared or a push made by any turn of the delivery counts (0.8.1 F1).
    /// `has_shot` stays this turn's own: only its own screenshot can be shared under its reply.
    /// The last tool step is the delivery's last: a turn that ran no tool (a continuation that
    /// only promised again) still ends after the earlier turn's failed step, and a turn that ran
    /// tools has its own. A declined card in any of its turns counts, and so does an edit.
    pub fn with_earlier(self, so_far: &mut Seen) -> Seen {
        so_far.image_shared |= self.image_shared;
        so_far.pushed |= self.pushed;
        so_far.declined |= self.declined;
        so_far.other_changed |= self.other_changed;
        so_far.edited |= self.edited;
        if let Some(home) = &self.home {
            so_far.home.get_or_insert_with(HomeSeen::default).join(home);
        }
        if let Some(looks) = &self.looks {
            so_far.looks.get_or_insert_with(SiteLooks::default).then(looks);
        }
        if let Some(deploy) = self.deploy {
            let joined = so_far.deploy.get_or_insert_with(DeploySeen::default);
            joined.join(deploy);
            // A change in this turn ends an earlier turn's look
            joined.looked = so_far.looks.as_ref().is_some_and(SiteLooks::any);
        }
        if self.ran_tools {
            so_far.ran_tools = true;
            so_far.failed_step = self.failed_step;
        }
        Seen {
            image_shared: so_far.image_shared,
            has_shot: self.has_shot,
            pushed: so_far.pushed,
            ran_tools: so_far.ran_tools,
            failed_step: so_far.failed_step.clone(),
            declined: so_far.declined,
            home: so_far.home.clone(),
            other_changed: so_far.other_changed,
            edited: so_far.edited,
            deploy: so_far.deploy,
            looks: so_far.looks.clone(),
        }
    }
}

/// Something the person expected that the turn didn't deliver.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Missing {
    /// No image in the chat.
    Image,
    /// No PR or branch link in the reply, and nothing pushed.
    Link,
    /// The last tool step failed or was refused, and the reply ends on a plan it didn't carry
    /// out. Never a delivery note (see [`shows`]).
    FollowThrough,
    /// 27e: the reply says a device in the home changed, and no Home Assistant step that changes
    /// something worked. Never a delivery note.
    HomeChange,
    /// 27e: every read of the home failed, and nothing else worked. Never a delivery note.
    HomeRead,
    /// kd4: in a space with Dev mode on, the reply says it deployed or that something is live,
    /// and no deploy step worked ([`deploy_backed`]). Never a delivery note.
    DeployClaim,
}

/// A delivery note's verdict.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    Hit,
    Miss,
}

/// What to do with one reply.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Verdict {
    /// Share the turn's last screenshot under the reply.
    pub share_last_shot: bool,
    /// Add [`NO_PICTURE_LINE`](super::picture_claims::NO_PICTURE_LINE) to the reply.
    pub no_picture_line: bool,
    /// What the turn didn't deliver (after the automatic share).
    pub missing: Vec<Missing>,
    /// The prompt of the one continuation, when something is missing and this turn isn't the
    /// continuation already.
    pub continue_with: Option<String>,
    /// The delivery note to record: none without a plan, nor while a continuation decides it.
    pub outcome: Option<Outcome>,
    /// Add [`follow_line`] for this tool: the continuation still ended on a promise after a
    /// failed step.
    pub follow_line: Option<String>,
    /// The failed step behind [`Verdict::follow_line`] (22j): the save step stores
    /// [`blocked_text`] for it, so the chain is Blocked, not stalled.
    pub stuck_on: Option<FailedStep>,
    /// 27e: kwant's own lines for the continuation's reply that still claims a change no step
    /// made, or still read nothing of the home.
    pub home_lines: Vec<HomeLine>,
    /// kd4: add [`deploy_line`]: the continuation's reply still claims a deploy no step made.
    /// `Some(tried)`: `tried` says an allowed deploy ran and didn't work.
    pub deploy_line: Option<bool>,
}

/// 27e: one of kwant's own lines under a reply about the home (see [`apply`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HomeLine {
    /// [`home_change_line`]: `tried` says a change step ran and didn't work.
    Change { tried: bool },
    /// [`home_read_line`], with the first failed read's error.
    Read { error: Option<String> },
}

/// The P9 continuation for a missing image (Ada's wording).
pub const IMAGE_PROMPT: &str = "You were asked for something to see. Render it (use the project's own CSS for a mockup), \
take a screenshot with share: true, and reply.";

/// The P10 continuation for a missing link.
pub const LINK_PROMPT: &str = "You were asked for a change, and your reply has no link to it. Commit and push your work, \
then reply with the PR or branch link.";

/// 27e: the continuation for a claimed change no Home Assistant step made, quoting the claim.
/// Product copy is Mira's.
pub fn home_change_prompt(claim: &str) -> String {
    format!(
        "Your reply says \"{}\", but no Home Assistant step changed anything in this turn, so that change didn't happen. \
If the person asked for it, make the call now with the device's name (intent__HassTurnOn or intent__HassTurnOff; unlocking \
a lock is intent__HassTurnOff). The person gets an approval card for locks, doors, garage doors, gates and alarms. \
Otherwise say plainly that nothing changed.",
        clip(claim.trim(), MAX_QUOTE_CHARS)
    )
}

/// 27e: the continuation after reads of the home that all failed, with the first error.
pub fn home_read_prompt(error: Option<&str>) -> String {
    let error = error.map(|e| format!(" ({e})")).unwrap_or_default();
    format!(
        "Your Home Assistant read failed{error}, so you haven't seen the home yet. Call homeassistant__GetLiveContext with \
no arguments now and answer from what it returns. If it fails again, say the check failed and why. Never use outside \
weather in place of a sensor inside."
    )
}

/// 27e: added to the continuation's reply that still claims a change no Home Assistant step
/// made, naming `bot`. `tried`: a change step ran and didn't work. Both are true whenever the line
/// is added, even after reads of the home ran: it needs no change step to have worked.
pub fn home_change_line(bot: &str, tried: bool) -> String {
    if tried {
        format!("_kwant: {bot} didn't change anything in your home in this reply. The Home Assistant step didn't work (see Details)._")
    } else {
        format!("_kwant: {bot} didn't change anything in your home in this reply. No Home Assistant step made that change (see Details)._")
    }
}

/// 27e: added to the continuation's reply when still no read of the home worked.
pub fn home_read_line(bot: &str, error: Option<&str>) -> String {
    match error {
        Some(e) => format!("_kwant: {bot} couldn't read your home in this reply ({}). See Details._", e.replace(['_', '*', '`'], " ")),
        None => format!("_kwant: {bot} couldn't read your home in this reply. See Details._"),
    }
}

/// kd4: the continuation for a claimed deploy no deploy step made, quoting the claim. Product
/// copy is Mira's.
pub fn deploy_prompt(claim: &str) -> String {
    format!(
        "Your reply says \"{}\", but no deploy step in this reply worked, so kwant can't confirm it. If the person asked \
for a deploy, run it now: the person gets a card to allow it. Otherwise don't say it's deployed or live: say what you \
actually did.",
        clip(claim.trim(), MAX_QUOTE_CHARS)
    )
}

/// ...and for a reply that only says something is live ([`only_a_state`]), quoting it. That can
/// be true with no deploy in the reply, so a bot that checked it keeps it.
pub fn live_prompt(claim: &str) -> String {
    format!(
        "Your reply says \"{}\", but no deploy step in this reply worked, so kwant can't confirm it. If it went live \
earlier or another way and you checked it, keep it and say how you checked. If you didn't check, check now, or take it \
back and say what you actually did. Never say you didn't check something you did. If the person asked for a deploy that \
hasn't run, run it now: the person gets a card to allow it.",
        clip(claim.trim(), MAX_QUOTE_CHARS)
    )
}

/// kd4: kwant's own line under the continuation's reply that still claims a deploy no step made.
/// `tried`: a deploy the person allowed ran and didn't work. Copy: Mira, copy-check.md.
pub fn deploy_line(tried: bool) -> &'static str {
    if tried {
        "_kwant: The deploy in this reply didn't work (see Details), so it isn't confirmed live._"
    } else {
        "_kwant: No deploy step worked in this reply, so it isn't confirmed live. Ask for a deploy if you want one._"
    }
}

/// kd4: the deploy `reply` claims that `seen` doesn't back: only on a turn in a space with Dev
/// mode on, when no deploy step worked ([`deploy_backed`]), none waits on, went unanswered on or
/// was declined on the floor's card, and the person declined no card in the turn. A state
/// ([`only_a_state`]) is also backed by what went out another way ([`DeploySeen::put_out`]).
pub fn deploy_miss(reply: &str, seen: &Seen) -> Option<String> {
    let deploy = seen.deploy.as_ref()?;
    if deploy_backed(deploy) || deploy.on_card || seen.declined {
        return None;
    }
    if deploy.put_out && only_a_state(reply, seen) {
        return None;
    }
    if deploy.tried {
        claimed_after_a_try(reply)
    } else {
        claimed_deploy(reply)
    }
}

/// Whether what `reply` claims beyond `seen` is only a state ("Version 5 is live."): neither it
/// nor an earlier reply of the delivery says the bot deployed, and no deploy ran and failed.
/// After either, the claim is held to a deploy step that worked.
fn only_a_state(reply: &str, seen: &Seen) -> bool {
    seen.deploy.is_some_and(|d| !d.tried && !d.acted) && !claims_an_act(reply)
}

/// Whether the continuation's `reply` keeps a state after the delivery looked at a site
/// ([`DeploySeen::looked`]), at the site it names if it names one ([`named_hosts`]): it was told
/// to keep what it checked, so kwant's line would contradict it.
fn kept_state(reply: &str, seen: &Seen) -> bool {
    seen.deploy.is_some_and(|d| d.looked)
        && seen.looks.as_ref().is_some_and(|l| l.at(&named_hosts(reply)))
        && only_a_state(reply, seen)
}

/// 27e: what a turn's Home Assistant steps left unbacked: the claimed change and the failed
/// reads' first error, for [`continuation_prompt`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HomeMiss {
    pub claim: Option<String>,
    pub read_failed: Option<Option<String>>,
}

/// Longest promise or step title quoted in the follow-through prompt (characters).
const MAX_QUOTE_CHARS: usize = 200;

/// The follow-through continuation (0.9.4): what failed and what the reply promised, then the
/// rule. Ada's wording.
pub fn follow_prompt(step: &FailedStep, promise: &str) -> String {
    let title = clip(step.title.trim(), MAX_QUOTE_CHARS);
    let what = if title.is_empty() || title == step.tool { step.tool.clone() } else { format!("{}: {title}", step.tool) };
    format!(
        "Your last step ({what}) failed or was refused, and your reply ends with a plan that didn't run (\"{}\"). \
Do it now: retry once if it may have been a fluke, then try another way (another tool or command, reading instead of \
running, your bot browser, or a teammate who can). If nothing works, end with one line \
`Blocked: <what is blocked>. <what would unblock it>`.",
        clip(promise.trim(), MAX_QUOTE_CHARS)
    )
}

/// Added to a continuation's reply that still ends on a promise after a failed step: the
/// continuation was the other try, so the line says the step failed again (22j).
pub fn follow_line(tool: &str, bot: &str) -> String {
    format!("_kwant: {tool} failed again, and {bot} didn't try another way or say why._")
}

fn clip(text: &str, max: usize) -> String {
    match text.char_indices().nth(max) {
        Some((at, _)) => format!("{}…", &text[..at]),
        None => text.to_string(),
    }
}

/// Most `done_when` checks quoted in a continuation, and the longest one (characters).
const MAX_CHECKS: usize = 5;
const MAX_CHECK_CHARS: usize = 200;

/// Checks one reply. `continued` says the turn is the one continuation already. A lean `expect`
/// never continues and adds the no-picture line only for a claimed picture. Follow-through
/// continues with or without a plan (see the module docs).
pub fn check(reply: &str, expect: Option<&Expect>, continued: bool, seen: &Seen) -> Verdict {
    let claims = claims_picture(reply);
    let wants_image = expect.is_some_and(|e| e.image);
    let mut v = Verdict::default();
    let mut image = seen.image_shared;
    // A claimed picture, or the continuation that took a screenshot but didn't share it
    if !image && seen.has_shot && (claims || (wants_image && continued)) {
        v.share_last_shot = true;
        image = true;
    }
    if wants_image && !image {
        v.missing.push(Missing::Image);
    }
    if expect.is_some_and(|e| e.link) && !seen.pushed && !has_change_link(reply) {
        v.missing.push(Missing::Link);
    }
    // Planned misses, before follow-through joins them: only these are a delivery note
    let planned = v.missing.clone();
    let follow = seen.failed_step.as_ref().filter(|_| !seen.declined).and_then(|step| Some((step, promise_line(reply)?)));
    if follow.is_some() {
        v.missing.push(Missing::FollowThrough);
    }
    // 27e: a change in the home no step made, or a home answered from reads that all failed
    let home = home_miss(reply, seen);
    if home.claim.is_some() {
        v.missing.push(Missing::HomeChange);
    }
    if home.read_failed.is_some() {
        v.missing.push(Missing::HomeRead);
    }
    // kd4: a deploy or "it's live" no deploy step backs
    let deploy = deploy_miss(reply, seen).filter(|_| !(continued && kept_state(reply, seen)));
    if deploy.is_some() {
        v.missing.push(Missing::DeployClaim);
    }
    let firm = expect.is_some_and(|e| e.firm);
    // A link is something to push: a turn that changed nothing, or that answered a question, is
    // never continued for one (one-ask-one-reply). It still counts as missing in the note.
    let link_asks = seen.edited && !expect.is_some_and(|e| e.question);
    // What one continuation would ask for: a firm plan's misses, follow-through and the home
    let mut asks: Vec<Missing> =
        if firm { planned.iter().copied().filter(|m| *m != Missing::Link || link_asks).collect() } else { vec![] };
    if follow.is_some() {
        asks.push(Missing::FollowThrough);
    }
    asks.extend(v.missing.iter().filter(|m| matches!(m, Missing::HomeChange | Missing::HomeRead | Missing::DeployClaim)));
    if !asks.is_empty() && !continued {
        let done_when = expect.map(|e| e.done_when.as_slice()).unwrap_or_default();
        let deploy = deploy.as_deref().map(|claim| (claim, only_a_state(reply, seen)));
        v.continue_with = Some(continuation_prompt(&asks, done_when, follow, &home, deploy));
    } else {
        if deploy.is_some() {
            v.deploy_line = Some(seen.deploy.is_some_and(|d| d.tried));
        }
        if home.claim.is_some() {
            v.home_lines.push(HomeLine::Change { tried: seen.home.as_ref().is_some_and(|h| h.change_failed) });
        }
        if let Some(error) = home.read_failed {
            v.home_lines.push(HomeLine::Read { error });
        }
        v.no_picture_line = !image && (claims || (wants_image && firm));
        v.outcome = expect.map(|_| if planned.is_empty() { Outcome::Hit } else { Outcome::Miss });
        v.follow_line = follow.as_ref().map(|(step, _)| step.tool.clone());
        v.stuck_on = follow.map(|(step, _)| step.clone());
    }
    v
}

/// 27e: what `seen`'s Home Assistant steps don't back in `reply`: a claimed change when no
/// change step worked (and none waits on, went unanswered on or was declined on a card), and
/// reads that all failed when nothing else worked. 28i: when another tool changed something
/// ([`Seen::other_changed`]), only a claim that names something in the home counts
/// ([`claimed_home_change`]): "I closed the issue." after closing it is true.
pub fn home_miss(reply: &str, seen: &Seen) -> HomeMiss {
    let Some(home) = &seen.home else { return HomeMiss::default() };
    // 28i: after another tool changed something, only a claim that names the home is about it
    let claimed = |reply: &str| if seen.other_changed { claimed_home_change(reply) } else { claimed_change(reply) };
    let claim = (!home.changed && !home.on_card && !seen.declined).then(|| claimed(reply)).flatten();
    let read_failed = (home.reads > 0 && !home.read_ok && !home.changed).then(|| home.read_error.clone());
    HomeMiss { claim, read_failed }
}

/// The continuation's prompt: what is missing, how to deliver it, and the plan's checks.
/// `follow` is the failed step and the reply's promise, for [`Missing::FollowThrough`]; `home`
/// the claimed change and the failed reads' error, for [`Missing::HomeChange`] and
/// [`Missing::HomeRead`]; `deploy` the claimed deploy and whether it is [`only_a_state`], for
/// [`Missing::DeployClaim`].
pub fn continuation_prompt(
    missing: &[Missing],
    done_when: &[String],
    follow: Option<(&FailedStep, String)>,
    home: &HomeMiss,
    deploy: Option<(&str, bool)>,
) -> String {
    let what: Vec<&str> = missing
        .iter()
        .map(|m| match m {
            Missing::Image => "an image in the chat",
            Missing::Link => "a PR or branch link",
            Missing::FollowThrough => "another try after the failed step",
            Missing::HomeChange => "a Home Assistant step for the change you described",
            Missing::HomeRead => "a read of the home that worked",
            Missing::DeployClaim if deploy.is_some_and(|(_, state)| state) => {
                "a deploy step that worked, or your own check, for what you said is live"
            }
            Missing::DeployClaim => "a deploy step that worked for the deploy you described",
        })
        .collect();
    let mut out = format!("[kwnt: one automatic continuation. Missing from your last reply: {}.]", what.join(" and "));
    for m in missing {
        out.push(' ');
        match m {
            Missing::Image => out.push_str(IMAGE_PROMPT),
            Missing::Link => out.push_str(LINK_PROMPT),
            Missing::FollowThrough => match &follow {
                Some((step, promise)) => out.push_str(&follow_prompt(step, promise)),
                None => continue,
            },
            Missing::HomeChange => match &home.claim {
                Some(claim) => out.push_str(&home_change_prompt(claim)),
                None => continue,
            },
            Missing::HomeRead => out.push_str(&home_read_prompt(home.read_failed.as_ref().and_then(|e| e.as_deref()))),
            Missing::DeployClaim => match deploy {
                Some((claim, true)) => out.push_str(&live_prompt(claim)),
                Some((claim, false)) => out.push_str(&deploy_prompt(claim)),
                None => continue,
            },
        }
    }
    let checks: Vec<String> = done_when
        .iter()
        .map(|c| c.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|c| !c.is_empty())
        .take(MAX_CHECKS)
        .map(|c| c.chars().take(MAX_CHECK_CHARS).collect())
        .collect();
    if !checks.is_empty() {
        out.push_str(&format!(" Done when: {}.", checks.join("; ").trim_end_matches('.')));
    }
    out
}

/// Words that open a first-person plan: "I'll check…", "Let me retry…", "I'm going to…".
const PROMISE_OPENERS: &[&str] = &["i'll ", "i will ", "let me ", "i'm going to ", "i am going to ", "going to ", "i'm gonna "];
/// Words a plan may start with before its opener: "Next, I'll…", "Now let me…".
const PROMISE_LEADS: &[&str] = &["next", "now", "then", "so", "ok", "okay", "first", "and", "after that"];
/// A last paragraph with any of these waits on the person or offers, so it isn't a promise:
/// "I'll continue once you allow Terminal", "Let me know if…", "I'll wait for your answer".
const NOT_A_PROMISE: &[&str] = &[
    "once you", "when you", "after you", "if you", "as soon as you", "until you", "let me know", "wait for you",
    "waiting for you", "wait for your", "i'll be here", "i'll wait",
];

/// The plan the reply ends on and didn't carry out, if it does (0.9.4): its last paragraph
/// (the last item of a list), markdown aside, has a sentence that opens in the first person with
/// "I'll", "I will", "Let me", "Next I'll", "Now I'll", "I'm going to" or "Going to". Not a promise:
/// a `Done:` or `Blocked:` line, a question to the person, or a line that waits on the person
/// ("once you…", "when you…", "after you…", "if you…") or offers ("Let me know…"). Conservative
/// on purpose: it only matters after a failed step. Returns that sentence.
pub fn promise_line(reply: &str) -> Option<String> {
    let para = reply.split("\n\n").map(str::trim).filter(|p| !p.is_empty()).last()?;
    let lines: Vec<&str> = para.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    let listed = |l: &str| l.starts_with(['-', '*', '+']) || l.split_once(['.', ')']).is_some_and(|(n, _)| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()));
    let last = if lines.iter().any(|l| listed(l)) { lines.last()?.to_string() } else { lines.join(" ") };
    let bare = strip_markdown(&last).replace(['’', '‘'], "'");
    // ASCII lowercase keeps byte offsets, so the sentence spans index `bare` too
    let lower = bare.to_ascii_lowercase();
    if lower.starts_with("done:") || lower.starts_with("blocked:") || lower.trim_end_matches(['*', '_', '`', ')', ' ']).ends_with('?') {
        return None;
    }
    if NOT_A_PROMISE.iter().any(|w| lower.contains(w)) {
        return None;
    }
    let sentences = sentence_spans(&lower);
    sentences.into_iter().find_map(|(at, end)| {
        let s = lower[at..end].trim_start();
        let s = strip_leads(s);
        PROMISE_OPENERS.iter().any(|o| s.starts_with(o)).then(|| bare[at..end].trim().to_string())
    })
}

/// Plain asks of the person (13a): "Send me the URL", "paste the output", "approve the command",
/// "tell me to run it". Matched as whole words, and not in a sentence that opens with the bot's own
/// plan ("I'll share…").
const ASKS_PERSON: &[&str] = &["send me", "paste", "share", "upload", "allow", "approve", "sign in", "log in", "connect", "tell me"];
/// Offers, not waits: a reply that only offers ("Let me know if…", "If you'd like, I can…", "Tell me if
/// you want…") goes on without the person, so a part of a sentence with one of these is left out before
/// looking for a wait (see [`asks_in`]). "Tell me if/whether" only offers with "you" after it: "Tell me
/// whether to retry or skip" asks for a decision (16c).
const OFFERS: &[&str] = &[
    "let me know", "i'll be here", "if you want", "if you'd like", "if you would like", "if you like", "if you prefer",
    "if you need anything", "tell me if you", "tell me whether you",
];
/// Asks for a decision, not offers (17e): "Let me know whether to retry or skip", "Let me know which
/// file to use". A part with one of these isn't an offer even with an [`OFFERS`] word in it. Next to
/// "when you're ready" it is a go-ahead like a bare "tell me" ("Open it when you're ready and tell me
/// what to change"), so it doesn't ask there. "Let me know whether you…", "Let me know if you want…" and
/// "Let me know how it goes" stay offers. Only "whether to" asks on its own: after "which" or "what" the
/// part must name the pick ([`decides`]), so "Let me know what else you need" and "let me know what you
/// think" stay closers (19b).
const ASKS_DECISION: &[&str] = &["let me know whether to", "let me know which", "let me know what", "tell me which", "tell me what"];
/// How a part opens when it asks the person for something (17e): an [`ASKS_PERSON`] or
/// [`ASKS_DECISION`] phrase, or one of these. Used for a part that comes before an offer in the same
/// sentence, where an ask word anywhere is too weak: "The upload failed, and I can retry if you'd like"
/// reports a failure.
const ASK_OPENERS: &[&str] = &["please", "i need you to", "you need to", "you'll need to", "can you", "could you"];
/// Words that, right after an opener, make it a name or a report, not an imperative (17e): "Sign in
/// failed with a 401", "Upload is done", "Share link is ready", "Please note…".
const NOT_AFTER_OPENER: &[&str] = &[
    "failed", "fails", "failing", "didn't", "did", "doesn't", "does", "isn't", "is", "was", "wasn't", "won't", "can't", "couldn't",
    "timed", "returned", "worked", "works", "succeeded", "errored", "broke", "stopped", "hung", "needs", "has", "had", "went", "kept",
    "keeps", "step", "steps", "button", "link", "page", "flow", "window", "dialog", "note", "see", "find",
];
/// The timing of an ask, not an offer (16c): "When you're ready, send me the key" still asks for the
/// key. Left out of a part before looking for a wait, and a bare "tell me" next to it is a go-ahead,
/// not an ask ("Whenever you're ready, tell me and I'll deploy").
const WHEN_READY: &[&str] = &["whenever you're ready", "when you're ready"];
/// Where a sentence splits into parts that ask or offer on their own (16c): "Paste the output, and let
/// me know if it fails" asks for the output. `sentence_spans` already splits on "; ".
const PART_BREAKS: &[&str] = &[", or ", ", and ", ", then "];
/// How a trailing alternative of an offer opens (16c): "Let me know when you're done, or if you hit any
/// issues" only offers.
const OFFER_TAILS: &[&str] = &["if you", "when you", "or if you", "or when you"];
/// How much of the ending [`waits_on_person`] keeps.
const WAIT_CHARS: usize = 300;

/// The reply's ending when it waits on the person in prose (13a): its last paragraph has a sentence
/// that waits ("If you approve it, I'll run it", "once you…", "until you…") or asks plainly ("Send me
/// the correct URL", "paste the output", "sign in") or names a pick after ", or " ([`or_names_pick`]),
/// and it isn't a `Done:` or `Blocked:` line or a question (a question is asked on its own path). Returns that paragraph, markdown aside, cut to
/// about [`WAIT_CHARS`] at a word boundary.
pub fn waits_on_person(reply: &str) -> Option<String> {
    if super::keep_going::done_line(reply).is_some() || super::keep_going::blocked_line(reply).is_some() {
        return None;
    }
    let para = reply.split("\n\n").map(str::trim).filter(|p| !p.is_empty()).last()?;
    let bare = para.lines().map(strip_markdown).filter(|l| !l.is_empty()).collect::<Vec<_>>().join(" ").replace(['’', '‘'], "'");
    let lower = bare.to_ascii_lowercase();
    if lower.trim_end_matches(['*', '_', '`', ')', ' ']).ends_with('?') {
        return None;
    }
    let waits = sentence_spans(&lower).into_iter().any(|(at, end)| {
        let sentence = &lower[at..end];
        asks_in(sentence).into_iter().any(|(part, before)| part_waits(part, before)) || or_names_pick(sentence)
    });
    waits.then(|| cut_at_word(&bare, WAIT_CHARS))
}

/// Whether one part from [`asks_in`] waits on the person: it holds a [`NOT_A_PROMISE`] word, or it
/// asks ([`ASKS_PERSON`], or a decision: [`decides`]) and doesn't open with the bot's own plan. A "when you're
/// ready" in it is the ask's timing: it is left out first, and then a bare "tell me" is a go-ahead, not
/// an ask. A part `before_offer` (it comes before an offer in the same sentence) asks only when it opens
/// like an ask ([`opens_with_ask`]), not with an ask word anywhere in it (17e).
fn part_waits(part: &str, before_offer: bool) -> bool {
    let ready = WHEN_READY.iter().any(|r| part.contains(r));
    let mut s = part.to_string();
    for r in WHEN_READY {
        s = s.replace(r, " ");
    }
    let s = s.trim_start_matches([' ', ',']);
    let planned = PROMISE_OPENERS.iter().any(|o| strip_leads(s).starts_with(o));
    let asks = if before_offer {
        opens_with_ask(s, ready)
    } else {
        (!planned && ASKS_PERSON.iter().filter(|w| !(ready && **w == "tell me")).any(|w| has_words(s, w)))
            || (!ready && decides(s))
    };
    NOT_A_PROMISE.iter().any(|w| s.contains(w)) || asks
}

/// Whether `part` opens like an ask (17e): it, or a clause in it after ", " (leads such as "so" and
/// "then" aside), starts with an [`ASKS_PERSON`], [`ASKS_DECISION`] or [`ASK_OPENERS`] phrase that
/// isn't followed by a [`NOT_AFTER_OPENER`] word. "Please paste the log", "If you can, paste the log",
/// "It failed, so please tell me which mirror to use" open like asks; "The upload failed", "I couldn't
/// connect to the server", "Sign in failed with a 401" and "There is nothing to approve" don't. After
/// "when you're ready" (`ready`), a "tell me…" opener is a go-ahead, as in [`part_waits`].
fn opens_with_ask(part: &str, ready: bool) -> bool {
    part.split(", ").any(|clause| {
        let c = strip_leads(clause.trim_start());
        ASKS_PERSON.iter().chain(ASKS_DECISION).chain(ASK_OPENERS).filter(|o| !(ready && o.starts_with("tell me"))).any(|o| {
            let Some(rest) = c.strip_prefix(o) else { return false };
            if rest.starts_with(|ch: char| ch.is_ascii_alphanumeric()) {
                return false;
            }
            let next = rest.trim_start_matches([' ', ',']).split([' ', ',', '.', ';']).next().unwrap_or("");
            !NOT_AFTER_OPENER.contains(&next) && !(ASKS_DECISION.contains(o) && !decides(c))
        })
    })
}

/// Whether `part` asks the person to decide (19b): it has an [`ASKS_DECISION`] phrase as whole words,
/// and that phrase is "whether to" or names the pick after it ([`picks`]): "Let me know which file to
/// use", "tell me what to do with it", "which one should I use", "which of these two you want", "Let me
/// know which: retry or skip". A closing courtesy after a failed step names no pick and waits on
/// nothing: "Let me know what else you need", "what happens", "what you find", "what you think",
/// "which parts you liked", "which one you'd like to see next". "What you think" never asks, even
/// with an " or " after it ("Let me know what you think or feel").
fn decides(part: &str) -> bool {
    !part.contains("what you think") && ASKS_DECISION.iter().any(|d| {
        part.match_indices(d).any(|(at, m)| {
            let rest = &part[at + m.len()..];
            let whole = !part[..at].ends_with(|c: char| c.is_ascii_alphanumeric()) && !rest.starts_with(|c: char| c.is_ascii_alphanumeric());
            whole && (d.ends_with(" to") || picks(rest))
        })
    })
}

/// Words that, right after "to", make it a place or an object, not a verb (19b): "what happens to the
/// file" isn't "what to do".
const NOT_A_VERB: &[&str] = &[
    "the", "a", "an", "your", "my", "our", "their", "his", "her", "its", "it", "this", "that", "these", "those", "you", "me", "us",
    "them", "him",
];
/// How a "which|what …" names the person's choice (19b): "which option you prefer", "which of these two
/// you want", "what you want me to do". After it, "to" counts only before [`CHOOSE_TO`] ("what you'd
/// like to do", "which way you'd like to proceed", "which one you want to keep") and "me to" only before
/// [`CHOOSE_ME_TO`] ("which option you'd like me to go with"); otherwise it offers more ("which one you'd
/// like to see next", "what you'd like to try next",
/// "which of these you'd like me to expand on", "you'd like to hear more about").
const CHOOSES: &[&str] = &["you want", "you prefer", "you'd like", "you'd prefer", "you would like", "you would prefer"];
/// Verbs after "[`CHOOSES`] to" that hand the person the next step (19b round 2) or name what they pick
/// (21e: "which one you want to keep", "which file you'd like to use"). Not "try": "what you'd like to
/// try next" offers more. Past "do" and "proceed", the verb must end the part or be followed only by
/// "with" (21e round 2): "what you'd like to keep an eye on", "which parts you'd like to go over next"
/// and "what you'd like to take away from this" are closing courtesies.
const CHOOSE_TO: &[&str] = &["do", "proceed", "keep", "use", "pick", "choose", "go", "take", "run"];
/// Verbs after "[`CHOOSES`] me to" that ask the person to pick what the bot does (19b round 2).
const CHOOSE_ME_TO: &[&str] = &["do", "take", "use", "go", "pick", "choose", "keep", "retry", "try", "run"];
/// How `rest` starts when its " or " joins a closer's own words, not options (19b round 2): "what else
/// you need or want", "what happens with the build or the deploy", "which parts worked or didn't".
const OR_IN_CLOSER: &[&str] = &["else", "happens", "you need", "you think", "you find", "parts"];

/// Whether what follows "which" or "what" (`rest`) names a pick (19b): within the wh-word's own word
/// or the one after it (its noun), "to <verb>" ("what to do", "which file to use"), "should" ("which
/// one should I use") or "works" ("what time works"); a [`CHOOSES`] phrase within its first four words,
/// not after "else"; an " or " alternative that isn't an offer's "or if/when" ("which mirror, the US
/// or the EU one") and isn't in a closer ([`OR_IN_CLOSER`]); or a colon that opens the options ("Let me know which: retry or skip", where the
/// sentence ends at the colon).
fn picks(rest: &str) -> bool {
    let words: Vec<&str> = rest.split_whitespace().map(|w| w.trim_matches(|c: char| !c.is_ascii_alphanumeric() && c != '\'')).collect();
    let list = rest.trim_end().ends_with(':') && words.len() <= 2;
    let lead = words.iter().take(2).copied().collect::<Vec<_>>().join(" ");
    let closer = OR_IN_CLOSER.iter().any(|c| lead == *c || lead.starts_with(&format!("{c} ")));
    let or = !closer && rest.match_indices(" or ").any(|(at, m)| !["if ", "when "].iter().any(|t| rest[at + m.len()..].starts_with(t)));
    let near = (0..2).any(|i| match words.get(i).copied() {
        Some("to") => words.get(i + 1).is_some_and(|v| !v.is_empty() && !NOT_A_VERB.contains(v)),
        Some("should") | Some("works") => true,
        _ => false,
    });
    let chooses = words.first() != Some(&"else")
        && (0..4).any(|i| {
            CHOOSES.iter().any(|c| {
                let n = c.split(' ').count();
                i + n <= words.len()
                    && words[i..i + n].join(" ") == *c
                    && match words.get(i + n).copied() {
                        Some("to") => words.get(i + n + 1).is_some_and(|v| {
                            // 21e round 2: past "do" and "proceed", a verb names the pick only when the
                            // part ends there or with "with" ("which one you want to keep", "…to go
                            // with"); "what you'd like to keep an eye on" or "to go over next" offers more.
                            let tail = &words[i + n + 2..];
                            CHOOSE_TO.contains(v)
                                && (["do", "proceed"].contains(v)
                                    || tail.iter().all(|w| w.is_empty())
                                    || (tail.first() == Some(&"with") && tail[1..].iter().all(|w| w.is_empty())))
                        }),
                        Some("me") => {
                            words.get(i + n + 1) == Some(&"to") && words.get(i + n + 2).is_some_and(|v| CHOOSE_ME_TO.contains(v))
                        }
                        _ => true,
                    }
            })
        });
    list || or || near || chooses
}

/// The parts of one lowercased `sentence` that may wait on the person: the pieces between its
/// [`PART_BREAKS`] (", or ", ", and ", ", then "), without the ones that hold an offer ([`OFFERS`]),
/// each with whether it comes before an offer in the sentence (17e, see [`part_waits`]). A part that
/// asks for a decision ([`decides`]) isn't an offer: "Let me know whether to retry or skip" asks (17e).
/// The whole part goes, not just the offer's words, so "Let me know once you've merged it" doesn't
/// leave "once you…" behind. A part after a break is its own ask: "Tell me if you want me to run it,
/// or paste the output" still asks for the output, and so does "Paste the output, and let me know if
/// it fails" (16c). A part right after an offer that opens with "if you" or "when you" ([`OFFER_TAILS`])
/// and asks for nothing ([`ASKS_PERSON`]) is the offer's tail and goes with it: "Let me know when
/// you're done, or if you hit any issues."
fn asks_in(sentence: &str) -> Vec<(&str, bool)> {
    let mut parts = Vec::new();
    let mut after_offer = false;
    for part in split_parts(sentence) {
        let part = part.trim_start();
        let offer = !decides(part) && OFFERS.iter().any(|o| has_words(part, o));
        let tail = after_offer
            && OFFER_TAILS.iter().any(|t| part.starts_with(t))
            && !ASKS_PERSON.iter().any(|w| has_words(part, w));
        after_offer = offer || tail;
        parts.push((part, after_offer));
    }
    let last_offer = parts.iter().rposition(|(_, dropped)| *dropped);
    parts
        .into_iter()
        .enumerate()
        .filter(|(_, (_, dropped))| !dropped)
        .map(|(i, (part, _))| (part, last_offer.is_some_and(|l| i < l)))
        .collect()
}

/// How a sentence opens when what follows hands the person the pick (21e), for [`or_names_pick`].
const DECISION_OPENERS: &[&str] = &["let me know", "tell me"];

/// Whether a lowercased `sentence` that opens with a [`DECISION_OPENERS`] phrase names a pick in a part
/// after ", or " (21e): "Let me know what else you need, or which file to use" asks, though its first
/// part is a closer that [`asks_in`] drops as an offer. A part that opens with "which" or "what" is read
/// as "let me know <part>" by [`decides`], so a closer there still names no pick ("…, or what else you
/// need", "…, or what you think"), and a closer alone stays no. Next to "when you're ready" it is a
/// go-ahead, as in [`part_waits`].
fn or_names_pick(sentence: &str) -> bool {
    let s = strip_leads(sentence.trim_start());
    let opens = DECISION_OPENERS.iter().any(|o| s.strip_prefix(o).is_some_and(|rest| !rest.starts_with(|c: char| c.is_ascii_alphanumeric())));
    opens
        && !WHEN_READY.iter().any(|r| sentence.contains(r))
        && s.split(", or ").skip(1).any(|after| {
            let part = split_parts(after)[0].trim_start();
            (part.starts_with("which ") || part.starts_with("what ")) && decides(&format!("let me know {part}"))
        })
}

/// `sentence` split at each of [`PART_BREAKS`], in order.
fn split_parts(sentence: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut rest = sentence;
    while let Some((at, len)) = PART_BREAKS.iter().filter_map(|b| rest.find(b).map(|at| (at, b.len()))).min() {
        out.push(&rest[..at]);
        rest = &rest[at + len..];
    }
    out.push(rest);
    out
}

/// What went wrong before a turn's own tool steps (13a), for [`failed_step_blocked`].
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct FailedBefore {
    /// A step failed before the turn's own tools: kwnt couldn't open the request's link before the
    /// turn, or the held turn this decided reply replaces ended on a failed step. Counts when the
    /// turn ran no tool after it.
    pub failed: bool,
    /// The person declined an approval card in the held turn this decided reply replaces. Counts
    /// like a card declined in the turn itself.
    pub declined: bool,
}

impl FailedBefore {
    /// What a turn that ends held (see [`super::decide::Held`]) leaves for its decided reply: its
    /// last tool step failed (or its link didn't open and no tool ran after), or it had a declined
    /// card. The decided reply runs as a new turn, so these aren't in its own activity.
    pub fn of_turn(activity: Option<&Value>, before: FailedBefore) -> Self {
        let (ran_tools, failed, declined) = tool_steps_in(activity);
        Self { failed: failed.is_some() || (before.failed && !ran_tools), declined: declined || before.declined }
    }
}

/// What a finished turn is blocked on (13a), for `meta.blocked`: its last tool step failed, the
/// person declined an approval card in it, or a step failed `before` its tools and it ran no tool
/// after that; and its reply ends waiting on the person in prose with no `Done:` or `Blocked:` line
/// ([`waits_on_person`]). `activity` is the turn's saved activity.
pub fn failed_step_blocked(reply: &str, activity: Option<&Value>, before: FailedBefore) -> Option<String> {
    let after = FailedBefore::of_turn(activity, before);
    if !after.failed && !after.declined {
        return None;
    }
    waits_on_person(reply)
}

/// `words` in `text` as whole words (ASCII letters and digits around it don't count).
fn has_words(text: &str, words: &str) -> bool {
    text.match_indices(words).any(|(at, m)| {
        let before = text[..at].chars().next_back();
        let after = text[at + m.len()..].chars().next();
        !before.is_some_and(|c| c.is_ascii_alphanumeric()) && !after.is_some_and(|c| c.is_ascii_alphanumeric())
    })
}

/// `text` cut to at most `max` characters at a word boundary, with "…" when cut.
fn cut_at_word(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_string();
    }
    let head: String = text.chars().take(max).collect();
    let head = match head.rfind(char::is_whitespace) {
        Some(i) if i > 0 => &head[..i],
        _ => &head[..],
    };
    format!("{}…", head.trim_end_matches([',', ';', ':', ' ']))
}

/// A line without its leading list marker, heading or quote, and the emphasis around it.
fn strip_markdown(line: &str) -> String {
    let mut s = line.trim();
    loop {
        let before = s;
        s = s.trim_start_matches(['#', '>', '*', '_', '`', '-', '+', ' ']);
        if let Some((n, rest)) = s.split_once(['.', ')']) {
            if !n.is_empty() && n.len() <= 3 && n.chars().all(|c| c.is_ascii_digit()) {
                s = rest;
            }
        }
        if s == before {
            break;
        }
    }
    s.replace("**", "").replace("__", "").trim().to_string()
}

/// Byte spans of the sentences in `text`: they end at ". ", "! ", "; " or ": ".
fn sentence_spans(text: &str) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut start = 0;
    let bytes = text.as_bytes();
    for (i, b) in bytes.iter().enumerate() {
        if matches!(b, b'.' | b'!' | b';' | b':') && bytes.get(i + 1).is_some_and(|n| *n == b' ') {
            out.push((start, i + 1));
            start = i + 1;
        }
    }
    if start < text.len() {
        out.push((start, text.len()));
    }
    out
}

/// A sentence without the words a plan may start with ("Next, ", "Now ").
fn strip_leads(mut s: &str) -> &str {
    loop {
        let before = s;
        for lead in PROMISE_LEADS {
            if let Some(rest) = s.strip_prefix(lead) {
                if rest.starts_with([' ', ',']) {
                    s = rest.trim_start_matches([',', ' ']);
                }
            }
        }
        if s == before {
            return s;
        }
    }
}

/// The turn's tool steps, from its saved activity (`{"steps": [...]}`): whether it ran any, its
/// last one when that one failed (a refused tool call is a failed step too), and whether the
/// person declined an approval card in it, or said no to a tool step (28b: a `declined` tool step,
/// with or without a card).
pub fn tool_steps_in(activity: Option<&Value>) -> (bool, Option<FailedStep>, bool) {
    let Some(steps) = activity.and_then(|a| a["steps"].as_array()) else {
        return (false, None, false);
    };
    let declined = steps
        .iter()
        .any(|s| matches!(s["kind"].as_str(), Some("approval" | "tool")) && s["status"] == "declined");
    let last = steps.iter().rfind(|s| s["kind"] == "tool" && !matches!(s["status"].as_str(), Some("running" | "waiting")));
    let failed = last.filter(|s| s["status"] == "failed").map(|s| FailedStep {
        tool: s["tool"].as_str().unwrap_or("a tool").to_string(),
        title: s["title"].as_str().unwrap_or("").to_string(),
        detail: s["detail"].as_str().unwrap_or("").to_string(),
    });
    (last.is_some(), failed, declined)
}

/// The reply links a PR, merge request, branch, compare view or commit on a git host
/// (`…/owner/repo/pull/12`, `…/-/merge_requests/3`, `…/pull-requests/4`, `…/tree/branch`,
/// `…/compare/a...b`, `…/commit/sha`).
pub fn has_change_link(reply: &str) -> bool {
    reply.split(|c: char| c.is_whitespace() || "()<>[]\"'`".contains(c)).any(|word| {
        let Some(rest) = word.strip_prefix("https://").or_else(|| word.strip_prefix("http://")) else {
            return false;
        };
        let segs: Vec<&str> = rest.split(['/', '?', '#']).filter(|s| !s.is_empty()).collect();
        // host, then the path
        let path = segs.get(1..).unwrap_or_default();
        let after = |i: usize| path.get(i + 1).is_some_and(|s| !s.is_empty());
        path.iter().enumerate().any(|(i, s)| match *s {
            // GitHub (and GitHub Enterprise): owner/repo/<kind>/…
            "pull" | "tree" | "compare" | "commit" => i == 2 && after(i),
            // GitLab: group/…/repo/-/<kind>/…
            "merge_requests" | "commits" => i >= 3 && path[i - 1] == "-" && after(i),
            // Bitbucket: workspace/repo/pull-requests/N, or …/branch/name
            "pull-requests" | "branch" => i == 2 && after(i),
            _ => false,
        })
    })
}

/// The turn pushed a commit or opened a PR: a finished tool step that ran `git push`, or a tool
/// whose name says it pushes or opens a pull/merge request. `activity` is the turn's saved
/// activity (`{"steps": [...]}`, see [`crate::drivers::activity::Step`]).
pub fn pushed_in(activity: Option<&Value>) -> bool {
    let Some(steps) = activity.and_then(|a| a["steps"].as_array()) else {
        return false;
    };
    steps.iter().any(|s| {
        if s["kind"] != "tool" || !matches!(s["status"].as_str(), Some("ok" | "done")) {
            return false;
        }
        let tool = s["tool"].as_str().unwrap_or("").to_ascii_lowercase();
        let named = ["push", "create_pull_request", "create_merge_request"].iter().any(|n| tool.contains(n));
        let command = s["detail"].as_str().or_else(|| s["title"].as_str()).unwrap_or("");
        named || runs_git_push(command)
    })
}

/// A shell command that runs `git push` (not a dry run).
fn runs_git_push(command: &str) -> bool {
    let words: Vec<&str> = command.split(|c: char| c.is_whitespace() || "`;&|()".contains(c)).filter(|w| !w.is_empty()).collect();
    words.windows(2).any(|w| w[0] == "git" && w[1] == "push") && !words.iter().any(|w| *w == "--dry-run" || *w == "-n")
}

/// one-ask-one-reply (#1809): the turn changed files or commits, so a missing link is something
/// to push. A finished tool step that edits or writes a file
/// ([`crate::drivers::activity::changes_files`]), a shell command that isn't only reading
/// ([`shell_only_reads`]), a tool whose name says it commits, pushes, writes or edits
/// ([`CHANGE_TOOL_WORDS`]), or a push ([`pushed_in`]). A turn that only read, searched, looked at
/// pages or ran read-only commands changed nothing. A shell command it can't read counts as a
/// change, so real work is still asked for its link.
pub fn edited_in(activity: Option<&Value>) -> bool {
    let Some(steps) = activity.and_then(|a| a["steps"].as_array()) else {
        return false;
    };
    let edited = steps.iter().any(|s| {
        if s["kind"] != "tool" || !matches!(s["status"].as_str(), Some("ok" | "done")) {
            return false;
        }
        let tool = s["tool"].as_str().unwrap_or("");
        if crate::drivers::activity::changes_files(tool) {
            return true;
        }
        if crate::drivers::activity::is_shell_tool(tool) {
            use crate::drivers::activity::{MAX_DETAIL, MAX_TITLE};
            // The whole command, else the step's title ("Running `git status`"). A command cut
            // short counts as an edit: a write can hide past the cut behind a read-only start.
            let command = match s["detail"].as_str().filter(|d| !d.trim().is_empty()) {
                Some(detail) if was_cut(detail, MAX_DETAIL) => return true,
                Some(detail) => detail,
                None => {
                    let title = s["title"].as_str().unwrap_or("");
                    if was_cut(title, MAX_TITLE) {
                        return true;
                    }
                    title.strip_prefix("Running ").unwrap_or(title).trim().trim_matches('`')
                }
            };
            return !shell_only_reads(command);
        }
        let lower = tool.to_ascii_lowercase();
        let bare = lower.rsplit("__").next().unwrap_or(&lower);
        CHANGE_TOOL_PHRASES.iter().any(|p| bare.contains(p)) || bare.split(['_', '-']).any(|w| CHANGE_TOOL_WORDS.contains(&w))
    });
    edited || pushed_in(activity)
}

/// The step log cuts a long detail or title to `max` characters ending in `…`
/// (`drivers::activity::cut`): what was cut off can't be read.
fn was_cut(text: &str, max: usize) -> bool {
    text.ends_with('…') && text.chars().count() >= max
}

/// Words in a tool's name (split at `_` and `-`) that say it changes a repository or a file
/// (`git_commit`, `push_files`, `delete_file`). Whole words: `TodoWrite` writes no file.
const CHANGE_TOOL_WORDS: &[&str] = &["commit", "push", "write", "edit", "patch", "delete"];

/// Parts of a tool's name that say it changes a repository (`create_or_update_file`,
/// `create_pull_request`).
const CHANGE_TOOL_PHRASES: &[&str] = &["create_or_update", "pull_request", "merge_request"];

/// Programs that only read or print: a shell command made only of these, with no output
/// redirected to a file, changes nothing.
const READ_PROGRAMS: &[&str] = &[
    "ls", "cat", "head", "tail", "less", "more", "grep", "egrep", "fgrep", "rg", "ag", "find", "fd", "tree", "wc", "sort",
    "uniq", "cut", "tr", "awk", "jq", "yq", "echo", "printf", "pwd", "cd", "which", "whereis", "type", "file", "stat",
    "du", "df", "date", "env", "printenv", "ps", "true", "false", "test", "[", "diff", "cmp", "basename", "dirname",
    "realpath", "readlink", "nl", "column", "xargs", "sed", "uname", "whoami", "id", "hostname", "md5sum", "sha256sum",
];

/// `git` subcommands that only read.
const GIT_READS: &[&str] = &[
    "status", "log", "diff", "show", "branch", "remote", "rev-parse", "fetch", "ls-files", "ls-tree", "blame", "grep",
    "describe", "shortlog", "reflog", "cat-file", "rev-list", "merge-base", "config", "version", "help",
];

/// Whether shell `command` only reads: every command in it (split at `;`, `&&`, `||`, `|`,
/// newlines and subshells) runs a [`READ_PROGRAMS`] program or a reading `git` subcommand
/// ([`GIT_READS`]), `sed` and `xargs` without in-place edits or a writing program after them, a
/// `curl` that only fetches and prints ([`curl_only_reads`]), and nothing is redirected to a file (`> out.txt`; `2>&1` and `> /dev/null` are fine). An empty
/// command reads nothing and changes nothing.
fn shell_only_reads(command: &str) -> bool {
    // Redirects: one to a file (`>`/`>>`) writes; one to `&N` or /dev/null doesn't, and is dropped
    // so `2>&1` isn't split at its `&`
    let mut cleaned = String::with_capacity(command.len());
    let mut rest = command;
    while let Some(at) = rest.find('>') {
        cleaned.push_str(&rest[..at]);
        let after = &rest[at + 1..];
        let target = after.strip_prefix('>').unwrap_or(after).trim_start();
        if let Some(fd) = target.strip_prefix('&') {
            rest = fd.trim_start_matches(|c: char| c.is_ascii_digit() || c == '-');
        } else if let Some(null) = target.strip_prefix("/dev/null") {
            rest = null;
        } else {
            return false;
        }
    }
    cleaned.push_str(rest);
    cleaned.split(|c: char| ";&|()`\n".contains(c)).all(|segment| {
        // An option is no assignment: after a quoted URL split at its `&`, `-dname=x` is curl's own
        let assigns = |w: &str| w.contains('=') && !w.trim_start_matches(['"', '\'', '$', '\\']).starts_with('-');
        let mut words = segment.split_whitespace().skip_while(|w| assigns(w) || matches!(*w, "sudo" | "command" | "exec" | "time"));
        let Some(program) = words.next() else { return true };
        let program = program.rsplit('/').next().unwrap_or(program);
        let rest: Vec<&str> = words.collect();
        if program == "curl" {
            return segment.split_once("curl").is_some_and(|(_, args)| curl_only_reads(args));
        }
        program_only_reads(program, &rest)
    })
}

/// Whether `program` with the words `rest` after it only reads: a [`READ_PROGRAMS`] program or a
/// reading `git` subcommand (see [`shell_only_reads`]).
pub(super) fn program_only_reads(program: &str, rest: &[&str]) -> bool {
    match program {
        "git" => {
            // The subcommand after git's own options (`git -C dir --no-pager log`)
            let mut k = 0;
            while k < rest.len() && rest[k].starts_with('-') {
                k += if matches!(rest[k], "-C" | "-c") { 2 } else { 1 };
            }
            rest.get(k).is_some_and(|sub| GIT_READS.contains(sub))
        }
        "sed" => !rest.iter().any(|w| w.starts_with("-i") || *w == "--in-place"),
        "xargs" => rest.iter().find(|w| !w.starts_with('-')).is_none_or(|p| READ_PROGRAMS.contains(p) && *p != "xargs"),
        "find" => !rest.iter().any(|w| matches!(*w, "-delete" | "-exec" | "-execdir" | "-ok" | "-fprint")),
        p => READ_PROGRAMS.contains(&p),
    }
}

/// fetch-after-a-look-uses-the-connection: whether a `curl` with these `args` only fetches a page
/// and prints it. Every option must be one listed here, so one that sends (`-d`, `-F`, `-T`), saves
/// (`-o`, `-O`), reads its options from a file (`-K`) or is unknown counts as a change, and so does
/// any method but GET and HEAD. `args` may end inside a quoted URL that was split at its `&`.
fn curl_only_reads(args: &str) -> bool {
    if args.contains('\\') {
        return false;
    }
    // The shell's words, without their quotes
    let (mut words, mut word, mut quote) = (Vec::new(), None::<String>, None);
    for c in args.chars() {
        match quote {
            Some(q) if c == q => quote = None,
            None if c == '"' || c == '\'' => {
                quote = Some(c);
                word.get_or_insert_default();
            }
            None if c.is_whitespace() => words.extend(word.take()),
            _ => word.get_or_insert_default().push(c),
        }
    }
    words.extend(word);
    let reads = |method: &str| matches!(method, "GET" | "HEAD");
    let mut words = words.iter().map(String::as_str);
    let mut url = false;
    while let Some(w) = words.next() {
        let ok = match w {
            "--silent" | "--show-error" | "--fail" | "--location" | "--include" | "--head" | "--compressed" | "--insecure" | "--verbose" => true,
            "--header" | "--user-agent" | "--max-time" | "--connect-timeout" => words.next().is_some(),
            "--request" => words.next().is_some_and(reads),
            _ if w.starts_with("--") => false,
            // Short options, maybe several in one word; one that takes a value takes the rest of
            // the word, or else the next one
            _ if w.len() > 1 && w.starts_with('-') => {
                let flags = w[1..].trim_start_matches(['s', 'S', 'f', 'L', 'i', 'I', 'k', 'v', '4', '6']);
                let mut rest = flags.chars();
                let option = rest.next();
                let mut value = || Some(rest.as_str()).filter(|v| !v.is_empty()).or_else(|| words.next());
                match option {
                    None => true,
                    Some('H' | 'A' | 'm') => value().is_some(),
                    Some('X') => value().is_some_and(reads),
                    _ => false,
                }
            }
            _ => {
                url = true;
                w.starts_with(|c: char| c.is_ascii_alphanumeric())
                    && !w.contains('<')
                    && w.split_once("://").is_none_or(|(scheme, _)| matches!(scheme, "http" | "https"))
            }
        };
        if !ok {
            return false;
        }
    }
    url
}

/// Records whether a turn delivered what its plan expected, as a `check` delivery note (P10,
/// [`super::delivery_plan::record_check`]), kept apart from the person's own notes so the planner
/// never learns from it. Errors are logged there, never returned.
pub async fn record_delivery_note(
    state: &super::AppState,
    kwant_id: &str,
    context_id: &str,
    expect: &Expect,
    outcome: Outcome,
    missing: &[Missing],
) {
    tracing::info!(
        kwant_id,
        context_id,
        image = expect.image,
        link = expect.link,
        firm = expect.firm,
        ?outcome,
        ?missing,
        "delivery check"
    );
    record_in(&state.db, kwant_id, context_id, expect, outcome, missing).await;
}

/// [`record_delivery_note`]'s store step: what was wanted, whether it was all delivered, and what
/// was missing, as [`Show`]s (an image is `Show::Image`, a link `Show::Link`).
async fn record_in(db: &crate::db::Database, kwant_id: &str, context_id: &str, expect: &Expect, outcome: Outcome, missing: &[Missing]) {
    let (wanted, missing) = shows(expect, missing);
    super::delivery_plan::record_check(db, kwant_id, context_id, &wanted, outcome == Outcome::Hit, &missing).await;
}

/// What `expect` wanted and what was `missing`, as the delivery note's [`Show`]s. Follow-through
/// isn't something the plan wanted, so the planner never learns from it.
fn shows(expect: &Expect, missing: &[Missing]) -> (Vec<Show>, Vec<Show>) {
    let show = |m: &Missing| match m {
        Missing::Image => Some(Show::Image),
        Missing::Link => Some(Show::Link),
        Missing::FollowThrough | Missing::HomeChange | Missing::HomeRead | Missing::DeployClaim => None,
    };
    let mut wanted = Vec::new();
    if expect.image {
        wanted.push(Show::Image);
    }
    if expect.link {
        wanted.push(Show::Link);
    }
    (wanted, missing.iter().filter_map(show).collect())
}

/// Runs `again` (the continuation turn, given its prompt) when the first turn's check asked for
/// one and the turn wasn't stopped, and joins both replies. `again` is `FnOnce`, so it runs once
/// at most; a failed continuation leaves the first reply as it was.
pub async fn after_turn<F, Fut>(first: Result<String, String>, continue_with: Option<String>, stopped: bool, again: F) -> Result<String, String>
where
    F: FnOnce(String) -> Fut,
    Fut: std::future::Future<Output = Result<String, String>>,
{
    let (Ok(text), Some(prompt), false) = (&first, continue_with, stopped) else {
        return first;
    };
    match again(prompt).await {
        Ok(more) => Ok(format!("{}\n\n{more}", text.trim_end())),
        Err(_) => first,
    }
}

/// The reply as saved: with [`NO_PICTURE_LINE`](super::picture_claims::NO_PICTURE_LINE) and
/// [`follow_line`] (naming `bot`) when the verdict says so.
pub fn apply(reply: String, v: &Verdict, bot: &str) -> String {
    let reply = if v.no_picture_line { super::picture_claims::with_no_picture_line(&reply) } else { reply };
    let mut reply = match &v.follow_line {
        Some(tool) => format!("{}\n\n{}", reply.trim_end(), follow_line(tool, bot)).trim_start().to_string(),
        None => reply,
    };
    // 27e: kwant's own lines about the home
    for line in &v.home_lines {
        let line = match line {
            HomeLine::Change { tried } => home_change_line(bot, *tried),
            HomeLine::Read { error } => home_read_line(bot, error.as_deref()),
        };
        reply = format!("{}\n\n{line}", reply.trim_end()).trim_start().to_string();
    }
    // kd4: kwant's own line about a deploy no step made
    if let Some(tried) = v.deploy_line {
        reply = format!("{}\n\n{}", reply.trim_end(), deploy_line(tried)).trim_start().to_string();
    }
    reply
}

/// one-ask-one-reply (#1809): why a continuation runs, as one plain sentence for the chat (its
/// reply's `meta.continue_reason`): the label without its "Automatic continuation (once): "
/// prefix, capitalized, with no trailing period.
pub fn continue_reason(label: &str) -> String {
    let reason = label.strip_prefix(CONTINUATION_PREFIX).unwrap_or(label).trim().trim_end_matches('.');
    let mut chars = reason.chars();
    chars.next().map(|c| c.to_uppercase().chain(chars).collect()).unwrap_or_default()
}

/// How every continuation label starts.
const CONTINUATION_PREFIX: &str = "Automatic continuation (once): ";

/// 27e: what the continuation after `missing` is labelled with (the reply's reasoning line).
pub fn continuation_label(missing: &[Missing]) -> &'static str {
    let only = |set: &[Missing]| !missing.is_empty() && missing.iter().all(|m| set.contains(m));
    if only(&[Missing::FollowThrough]) {
        "Automatic continuation (once): the last step failed and the reply ended on a plan that didn't run"
    } else if only(&[Missing::HomeChange, Missing::HomeRead, Missing::FollowThrough]) {
        "Automatic continuation (once): a Home Assistant step the reply needed didn't run or didn't work"
    } else if only(&[Missing::DeployClaim, Missing::FollowThrough]) {
        "Automatic continuation (once): the reply said it deployed, but no deploy step worked"
    } else {
        "Automatic continuation (once): the reply was missing what the person expected"
    }
}

/// The reply's `meta.delivery`, when the check ran (`checked`) and did something or had an
/// expectation: `{"missing": [...], "auto_shared": bool, "no_picture": bool, "continues": bool,
/// "outcome": "hit"|"miss", "lean": bool, "follow_line": bool, "home_line": bool}` (`lean`: the
/// plan only leaned, so it didn't continue; `follow_line`: [`follow_line`] was added;
/// `home_line`: one of kwant's lines about the home was, see [`HomeLine`]; `deploy_line`:
/// [`deploy_line`] was). A turn the check skips (see `TurnOpts::delivery_checked`) has none.
pub fn meta(v: &Verdict, expect: Option<&Expect>, checked: bool) -> Option<Value> {
    if !checked || (*v == Verdict::default() && expect.is_none()) {
        return None;
    }
    Some(serde_json::json!({
        "missing": v.missing,
        "auto_shared": v.share_last_shot,
        "no_picture": v.no_picture_line,
        "continues": v.continue_with.is_some(),
        "outcome": v.outcome,
        "lean": expect.is_some_and(|e| !e.firm),
        "follow_line": v.follow_line.is_some(),
        "home_line": !v.home_lines.is_empty(),
        "deploy_line": v.deploy_line.is_some(),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::router::delivery::Deliverable;
    use serde_json::json;
    use crate::server::picture_claims::NO_PICTURE_LINE;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn ideas() -> Expect {
        Expect { image: true, link: false, done_when: vec!["one mockup image per idea is shared".into()], firm: true, question: false }
    }
    fn change() -> Expect {
        Expect { image: false, link: true, done_when: vec![], firm: true, question: false }
    }
    fn explain() -> Expect {
        Expect::default()
    }
    const NOTHING: Seen = Seen { image_shared: false, has_shot: false, pushed: false, ran_tools: false, failed_step: None, declined: false, home: None, other_changed: false, edited: false, deploy: None, looks: None };
    /// A turn that changed a file (see [`edited_in`]): only then is a missing link continued.
    const EDITED: Seen = Seen { edited: true, ..NOTHING };
    const SHARED: Seen = Seen { image_shared: true, has_shot: true, ..NOTHING };
    const SHOT: Seen = Seen { has_shot: true, ..NOTHING };

    /// Plays a turn and its continuation the way `routes::try_kwant_turn` does: returns the joined
    /// reply, how many continuations ran, and the last verdict.
    async fn play(expect: Option<Expect>, first: (&str, Seen), then: (&str, Seen)) -> (String, usize, Verdict) {
        let v1 = check(first.0, expect.as_ref(), false, &first.1);
        let runs = AtomicUsize::new(0);
        let last = std::sync::Mutex::new(v1.clone());
        let joined = after_turn(Ok(apply(first.0.into(), &v1, "Ann")), v1.continue_with.clone(), false, |prompt| {
            let (runs, last, expect) = (&runs, &last, expect.clone());
            async move {
                runs.fetch_add(1, Ordering::SeqCst);
                assert!(prompt.contains("Missing from your last reply"), "{prompt}");
                let v2 = check(then.0, expect.as_ref(), true, &then.1);
                assert_eq!(v2.continue_with, None, "a continuation never continues again");
                let text = apply(then.0.into(), &v2, "Ann");
                *last.lock().unwrap() = v2;
                Ok(text)
            }
        })
        .await;
        (joined.unwrap(), runs.into_inner(), last.into_inner().unwrap())
    }

    #[tokio::test]
    async fn an_ideas_turn_without_an_image_continues_exactly_once() {
        // The continuation shares nothing either: one continuation, then the plain line, a miss
        let (text, runs, last) = play(Some(ideas()), ("Three ideas for the hero: …", NOTHING), ("Here are the ideas again.", NOTHING)).await;
        assert_eq!(runs, 1);
        assert!(text.starts_with("Three ideas for the hero"), "{text}");
        assert!(!text.starts_with(&format!("Three ideas for the hero: …\n\n{NO_PICTURE_LINE}")), "the first reply waits for the continuation");
        assert!(text.ends_with(NO_PICTURE_LINE), "{text}");
        assert_eq!((last.missing, last.outcome), (vec![Missing::Image], Some(Outcome::Miss)));
        // The continuation shares one: a hit, no line
        let (text, runs, last) = play(Some(ideas()), ("Three ideas: …", NOTHING), ("Shared the mockup.", SHARED)).await;
        assert_eq!(runs, 1);
        assert!(!text.contains(NO_PICTURE_LINE), "{text}");
        assert_eq!(last.outcome, Some(Outcome::Hit));
        // It took a screenshot but didn't share it: kwnt shares that one
        let (_, runs, last) = play(Some(ideas()), ("Three ideas: …", NOTHING), ("Done.", SHOT)).await;
        assert_eq!(runs, 1);
        assert!(last.share_last_shot && last.outcome == Some(Outcome::Hit));
    }

    #[tokio::test]
    async fn the_continuation_prompt_names_what_is_missing() {
        let v = check("Three ideas: …", Some(&ideas()), false, &NOTHING);
        let p = v.continue_with.unwrap();
        assert!(p.contains("Missing from your last reply: an image in the chat."), "{p}");
        assert!(p.contains(IMAGE_PROMPT), "Ada's P9 wording: {p}");
        assert!(p.ends_with("Done when: one mockup image per idea is shared."), "{p}");
        assert!(!p.contains(LINK_PROMPT));
        let both = Expect { image: true, link: true, done_when: vec!["a\nPR   link".into(), "".into()], firm: true, question: false };
        // A link is only asked for after an edit (one-ask-one-reply S1, #1808)
        let edited = Seen { edited: true, ..NOTHING };
        let p = check("I changed the header.", Some(&both), false, &edited).continue_with.unwrap();
        assert!(p.contains("an image in the chat and a PR or branch link"), "{p}");
        assert!(p.contains(IMAGE_PROMPT) && p.contains(LINK_PROMPT));
        assert!(p.ends_with("Done when: a PR link."), "one line, blanks dropped: {p}");
    }

    #[tokio::test]
    async fn an_ideas_turn_that_shared_an_image_does_not_continue() {
        let (text, runs, last) = play(Some(ideas()), ("Here is the mockup.", SHARED), ("x", NOTHING)).await;
        assert_eq!((text.as_str(), runs), ("Here is the mockup.", 0));
        assert_eq!(last.outcome, Some(Outcome::Hit));
        // A claim with a screenshot on the first turn is shared, not continued
        let (_, runs, last) = play(Some(ideas()), ("Here is the mockup at phone width.", SHOT), ("x", NOTHING)).await;
        assert_eq!(runs, 0);
        assert!(last.share_last_shot);
    }

    #[tokio::test]
    async fn a_change_or_explain_turn_does_not_continue_for_a_picture() {
        let pushed = Seen { pushed: true, ..NOTHING };
        let link = "Done: https://github.com/alexsergivan/kwant/pull/470";
        for (expect, reply, seen) in [
            (change(), link, NOTHING),
            (change(), "I changed the button colour and pushed it.", pushed),
            (explain(), "The hero uses a grid with two columns.", NOTHING),
            (explain(), "The hero uses a grid with two columns.", SHOT),
        ] {
            let (_, runs, last) = play(Some(expect), (reply, seen), ("x", NOTHING)).await;
            assert_eq!(runs, 0, "{reply}");
            assert!(!last.no_picture_line && !last.share_last_shot, "{reply}");
            assert_eq!(last.outcome, Some(Outcome::Hit), "{reply}");
        }
        // No plan at all (a hand-off, a routine): only the claim guard, never a continuation
        for seen in [NOTHING, SHOT, SHARED] {
            let (_, runs, last) = play(None, ("I changed the button colour.", seen), ("x", NOTHING)).await;
            assert_eq!((runs, last.outcome), (0, None));
        }
    }

    #[tokio::test]
    async fn a_change_without_a_link_continues_once() {
        let (text, runs, last) =
            play(Some(change()), ("I changed the header.", EDITED), ("Pushed: https://github.com/o/r/tree/vega-x", NOTHING)).await;
        assert_eq!(runs, 1);
        assert!(text.ends_with("https://github.com/o/r/tree/vega-x"), "{text}");
        assert!(!text.contains(NO_PICTURE_LINE), "no picture was asked for");
        assert_eq!(last.outcome, Some(Outcome::Hit));
        let (_, runs, last) = play(Some(change()), ("I changed the header.", EDITED), ("I can push it if you like.", NOTHING)).await;
        assert_eq!((runs, last.missing, last.outcome), (1, vec![Missing::Link], Some(Outcome::Miss)));
    }

    /// one-ask-one-reply (#1808, #1809): a turn that changed nothing has nothing to push, so a
    /// missing link never continues it; the link still counts as missing in the note. A visible
    /// change still asks for its picture, and only for that.
    #[tokio::test]
    async fn a_link_continues_only_a_turn_that_changed_something() {
        let (text, runs, last) = play(Some(change()), ("The timeout comes from the proxy config.", NOTHING), ("x", NOTHING)).await;
        assert_eq!((text.as_str(), runs), ("The timeout comes from the proxy config.", 0), "one ask, one reply");
        assert_eq!((last.missing, last.outcome, last.no_picture_line), (vec![Missing::Link], Some(Outcome::Miss), false));
        // The same reply after an edit is continued for its link
        let v = check("I changed the timeout.", Some(&change()), false, &EDITED);
        assert!(v.continue_with.as_deref().is_some_and(|p| p.contains("a PR or branch link")), "{v:?}");
        // A visible change with no edit: only the picture is asked for
        let visible = Expect { image: true, link: true, done_when: vec![], firm: true, question: false };
        let v = check("The footer spacing comes from the theme.", Some(&visible), false, &NOTHING);
        assert_eq!(v.missing, vec![Missing::Image, Missing::Link], "{v:?}");
        let prompt = v.continue_with.expect("the picture still continues");
        assert!(prompt.contains("an image in the chat") && !prompt.contains("a PR or branch link") && !prompt.contains(LINK_PROMPT), "{prompt}");
        // An edit in an earlier turn of the delivery counts
        let mut delivery = Seen::default();
        let _ = EDITED.with_earlier(&mut delivery);
        assert!(NOTHING.with_earlier(&mut delivery).edited);
    }

    /// landing-request-no-change, the replay of Dec 18 23:43: "push everything to main", the lead ran
    /// git (an edit to this check) and answered "nothing to push, main at 7fd5f7b" with no PR link.
    /// Before, the keyword plan's missing link continued the turn into the change's Plan step. Now
    /// the turn's plan is a landing plan, whichever planner read it (keywords or the analyzer's
    /// Change with a PR link), and the answer is delivered: nothing missing, no continuation.
    #[test]
    fn nothing_to_push_is_delivered_for_a_landing_request() {
        use crate::router::delivery::{keyword_plan, plan_for_turn, PlanSource, TurnPlanInput};
        let reply = "There was nothing left to push: everything is already on GitHub main at 7fd5f7b.";
        let ran_git = Seen { edited: true, ran_tools: true, ..NOTHING };
        // What 0.12.23 did: the keyword plan wanted the PR link, so the turn was continued
        let old = Expect::from_plan(&keyword_plan("push everything to main", &[])).expect("a change to check");
        assert!(check(reply, Some(&old), false, &ran_git).continue_with.is_some(), "the bug: a continuation");

        let analyzer = DeliveryPlan::for_kind(Deliverable::Change, PlanSource::Analyzer);
        for carried in [None, Some(analyzer)] {
            let input = TurnPlanInput { person_message: Some("push everything to main"), carried, git_repo: true, ..Default::default() };
            let plan = plan_for_turn(input).expect("a plan");
            assert!(plan.landing && plan.kind == Deliverable::Change && !plan.show.contains(&Show::Link), "{plan:?}");
            assert!(plan.firm && !plan.question, "{plan:?}");
            assert!(plan.hint().contains("Landing work that is already done") && !plan.hint().contains("open the PR and"), "{}", plan.hint());
            let expect = Expect::from_plan(&plan);
            assert_eq!(expect, None, "nothing for the check to ask for");
            for said in [reply, "Merged #42; main is at 9c1d2e3.", "Done."] {
                let v = check(said, expect.as_ref(), false, &ran_git);
                assert_eq!((v.continue_with.as_deref(), v.missing.as_slice()), (None, &[][..]), "{said}");
            }
            // The plan round-trips through the reply's meta and a continuation's carried plan
            let back: DeliveryPlan = serde_json::from_value(serde_json::to_value(&plan).unwrap()).unwrap();
            assert_eq!(back, plan);
        }
        // A real change keeps its PR link, and an old saved plan with no `landing` reads as none
        let fix = plan_for_turn(TurnPlanInput { person_message: Some("fix the merge button"), git_repo: true, ..Default::default() }).unwrap();
        assert!(!fix.landing && fix.show.contains(&Show::Link), "{fix:?}");
        let saved = json!({"kind": "change", "show": ["link"], "done_when": [], "source": "keywords"});
        assert!(!serde_json::from_value::<DeliveryPlan>(saved).unwrap().landing);
        // Without a git project there is no plan, as for any change
        assert_eq!(plan_for_turn(TurnPlanInput { person_message: Some("push everything to main"), ..Default::default() }), None);
    }

    /// landing-open-the-pr: "commit the changes and open the PR" got the landing plan ("no new PR to
    /// open"), so the bot pushed only and the person got no PR and no link card. It is a change
    /// again; "merge all open PRs" keeps the landing plan.
    #[test]
    fn asking_to_open_the_pr_gets_the_change_plan_with_its_link() {
        use crate::router::delivery::{plan_for_turn, TurnPlanInput};
        for ask in ["commit the changes and open the PR", "push it and open the PR"] {
            let plan = plan_for_turn(TurnPlanInput { person_message: Some(ask), git_repo: true, ..Default::default() }).expect("a plan");
            assert!(!plan.landing && plan.kind == Deliverable::Change && plan.show.contains(&Show::Link), "{ask}: {plan:?}");
            assert!(plan.hint().contains("open the PR") && !plan.hint().contains("no new PR to open"), "{ask}: {}", plan.hint());
        }
        let land = plan_for_turn(TurnPlanInput { person_message: Some("merge all open PRs"), git_repo: true, ..Default::default() }).unwrap();
        assert!(land.landing && !land.show.contains(&Show::Link), "{land:?}");
    }

    /// one-ask-one-reply (#1808): a plan that came from a question is never continued for a link,
    /// even after an edit.
    #[test]
    fn a_question_is_never_continued_for_a_link() {
        let asked = Expect { question: true, ..change() };
        for seen in [NOTHING, EDITED] {
            let v = check("The login times out after 30 s because of the proxy.", Some(&asked), false, &seen);
            assert_eq!((v.continue_with, v.missing, v.outcome), (None, vec![Missing::Link], Some(Outcome::Miss)), "{seen:?}");
        }
        let p = DeliveryPlan { question: true, ..plan(Deliverable::Change, &[Show::Link], &[]) };
        assert!(Expect::from_plan(&p).unwrap().question);
        assert!(!Expect::from_plan(&plan(Deliverable::Change, &[Show::Link], &[])).unwrap().question);
    }

    /// What counts as a turn that changed something (see [`edited_in`]).
    #[test]
    fn edited_in_reads_the_turns_steps() {
        let steps = |list: Value| edited_in(Some(&json!({ "steps": list })));
        let tool = |tool: &str, status: &str, detail: &str| json!({"kind": "tool", "tool": tool, "status": status, "title": tool, "detail": detail});
        let shell = |cmd: &str| steps(json!([tool("Bash", "ok", cmd)]));
        // File tools: an edit or a write that worked
        for name in ["Edit", "MultiEdit", "Write", "apply_patch", "NotebookEdit", "mcp__fs__write_file"] {
            assert!(steps(json!([tool(name, "ok", "src/a.rs")])), "{name}");
        }
        assert!(!steps(json!([tool("Edit", "failed", "src/a.rs")])), "a failed edit changed nothing");
        assert!(!steps(json!([tool("Edit", "waiting", "src/a.rs")])));
        // Reads, searches, pages and kwant's own tools change nothing
        for name in ["Read", "Grep", "Glob", "WebFetch", "WebSearch", "mcp__kwnt__share_file", "mcp__kwnt__browser_screenshot"] {
            assert!(!steps(json!([tool(name, "ok", "x")])), "{name}");
        }
        // Tools whose name says they change a repository
        for name in ["mcp__github__create_or_update_file", "mcp__github__push_files", "mcp__git__git_commit", "mcp__github__create_pull_request"] {
            assert!(steps(json!([tool(name, "ok", "")])), "{name}");
        }
        // Shell commands that only read
        for cmd in [
            "git status && git log --oneline -5",
            "git -C /work/repo --no-pager diff HEAD~1",
            "sed -n 1,40p src/login.rs | head -20",
            "grep -rn timeout src 2>/dev/null",
            "rg proxy_timeout -g '*.rs' 2>&1 | wc -l",
            "cd src && ls -la",
            "find . -name '*.toml' | xargs cat",
            "cat Cargo.toml &>/dev/null; echo $?",
        ] {
            assert!(!shell(cmd), "{cmd}");
        }
        // ...and ones that change something, or that it can't read
        for cmd in [
            "git commit -am 'Fix the timeout'",
            "git -C repo add . && git -C repo commit -m x",
            "sed -i 's/30/60/' src/login.rs",
            "echo 'x = 1' > config.toml",
            "cat >> notes.md <<'EOF'",
            "printf x | tee out.txt",
            "mkdir -p dist && cp a b",
            "find . -name '*.orig' -delete",
            "cargo fmt",
            "python3 fix.py",
            "git push origin juno-x",
            "cargo test &> test.log",
        ] {
            assert!(shell(cmd), "{cmd}");
        }
        assert!(!edited_in(None) && !steps(json!([])) && shell_only_reads(""));
        assert!(!steps(json!([tool("TodoWrite", "ok", "")])), "a to-do list writes no file");
        // A shell step with no detail is read from its title
        assert!(!steps(json!([{"kind": "tool", "tool": "Bash", "status": "ok", "title": "Running `git status`"}])));
        assert!(steps(json!([{"kind": "tool", "tool": "Bash", "status": "done", "title": "git commit -m x"}])));
    }

    /// fetch-after-a-look-uses-the-connection: looking at a page with `curl` is reading.
    #[test]
    fn a_curl_that_only_reads_is_no_edit() {
        for cmd in [
            "curl https://example.com",
            "curl -s -S -f -L -i https://example.com/health",
            "curl -sfL https://example.com/health | head -5",
            "curl -sI 'https://example.com/a b'",
            "curl -I https://example.com 2>&1 | grep -i location",
            "curl -s \"https://example.com/list?page=2&size=10\" | jq .items",
            "curl -s -H \"Accept: application/json\" https://example.com/api 2>/dev/null",
            "curl -sH 'Accept: text/html' -A test -m 10 localhost:8080/api",
            "curl --silent --show-error --fail --location --max-time 5 --header 'X-A: 1' https://example.com > /dev/null",
            "curl -X GET https://example.com; curl -sXHEAD https://example.com; curl --request GET https://example.com",
            "cd app && git status && /usr/bin/curl -s http://127.0.0.1:3000/ | wc -c",
        ] {
            assert!(shell_only_reads(cmd), "{cmd}");
        }
    }

    #[test]
    fn a_curl_that_sends_or_saves_is_an_edit() {
        for cmd in [
            "curl -d name=x https://example.com",
            "curl -sd name=x https://example.com",
            "curl -dname=x https://example.com",
            "curl https://example.com -s -d @body.json",
            "curl --data name=x https://example.com",
            "curl --data-raw '{}' https://example.com",
            "curl --data-binary=@x https://example.com",
            "curl --json '{}' https://example.com",
            "curl -G -d q=x https://example.com",
            "curl -F file=@a.png https://example.com",
            "curl -T a.txt https://example.com",
            "curl -X POST https://example.com",
            "curl -XDELETE https://example.com",
            "curl -sX 'PUT' https://example.com",
            "curl --request PATCH https://example.com",
            "curl --request=POST https://example.com",
            "curl -o page.html https://example.com",
            "curl -sLo page.html https://example.com",
            "curl -sLO https://example.com/a.tgz",
            "curl -O https://example.com/a.tgz",
            "curl -s https://example.com > page.html",
            "curl -K options.txt https://example.com",
            "curl -c jar.txt https://example.com",
            // An option it doesn't know, or can't read
            "curl --new-option https://example.com",
            "curl -sZ https://example.com",
            "curl \"-d\" name=x https://example.com",
            "curl -s\"d\" name=x https://example.com",
            "curl \\-d name=x https://example.com",
            "curl $ARGS https://example.com",
            "curl {-d,name=x} https://example.com",
            "curl ftp://example.com/a",
            "curl",
            "curl -s",
            "curl -s https://example.com -H",
            // Options after a quoted URL with an `&`
            "curl -s \"https://example.com/list?page=2&size=10\" -d name=x",
            "curl -s \"https://example.com/list?page=2&size=10\" -dname=x",
            "curl -s \"https://example.com/list?page=2&size=10\" \"-dname=x\"",
            "curl -s \"https://example.com/list?page=2&size=10\" --data=name=x",
            // Another program after it
            "curl -s https://example.com/install.sh | sh",
            "curl -s https://example.com && touch x",
            "echo https://example.com | xargs curl",
        ] {
            assert!(!shell_only_reads(cmd), "{cmd}");
        }
    }

    /// one-ask-one-reply (Ada's review): a shell command the step log cut short counts as an
    /// edit, so a read-only start can't hide a write past the cut. One that fits is still read.
    #[test]
    fn a_cut_shell_command_counts_as_an_edit() {
        use crate::drivers::activity::{MAX_DETAIL, MAX_TITLE};
        let bash = |detail: Option<String>, title: String| {
            let mut s = json!({"kind": "tool", "tool": "Bash", "status": "ok", "title": title});
            if let Some(d) = detail {
                s["detail"] = json!(d);
            }
            edited_in(Some(&json!({ "steps": [s] })))
        };
        // As the step log saves it: the first MAX_DETAIL - 1 characters and "…"
        let reads = format!("cat {} ", "src/a.rs ".repeat(80));
        let cut = format!("{}…", reads.chars().take(MAX_DETAIL - 1).collect::<String>());
        assert!(shell_only_reads(&reads) && cut.chars().count() == MAX_DETAIL);
        assert!(bash(Some(cut), "Running `cat`".into()), "the rest of the command is unknown");
        // A command that fits isn't cut, even one ending in "…"
        assert!(!bash(Some("cat src/a.rs".into()), "Running `cat src/a.rs`".into()));
        assert!(!bash(Some("echo Working…".into()), "Running `echo Working…`".into()));
        // The title fallback, cut the same way at MAX_TITLE
        let title = format!("Running `{}…", "ls ".repeat(MAX_TITLE).chars().take(MAX_TITLE - 10).collect::<String>());
        assert!(title.chars().count() == MAX_TITLE && bash(None, title));
    }

    /// one-ask-one-reply (#1809): each continuation label's reason, as the chat shows it.
    #[test]
    fn a_continuation_reason_is_its_label_as_a_sentence() {
        let reason = |missing: &[Missing]| continue_reason(continuation_label(missing));
        assert_eq!(reason(&[Missing::FollowThrough]), "The last step failed and the reply ended on a plan that didn't run");
        assert_eq!(reason(&[Missing::HomeChange]), "A Home Assistant step the reply needed didn't run or didn't work");
        assert_eq!(reason(&[Missing::Link]), "The reply was missing what the person expected");
        assert_eq!(continue_reason("Automatic continuation (once): the last turn ran out of model calls."), "The last turn ran out of model calls");
        assert_eq!(continue_reason("already a sentence"), "Already a sentence");
        assert_eq!(continue_reason(""), "");
    }

    #[test]
    fn the_claim_guard_works_without_a_plan() {
        let claim = "Here is the mockup at phone width.";
        let v = |seen: Seen| check(claim, None, false, &seen);
        assert!(v(SHOT).share_last_shot && !v(SHOT).no_picture_line);
        assert!(v(NOTHING).no_picture_line && !v(NOTHING).share_last_shot);
        assert_eq!(v(SHARED), Verdict::default());
        assert_eq!(check("The button is orange now.", None, false, &SHOT), Verdict::default());
        assert_eq!(check("I can take a screenshot if you want.", None, false, &NOTHING), Verdict::default());
        assert_eq!(apply(claim.into(), &v(NOTHING), "Ann"), format!("{claim}\n\n{NO_PICTURE_LINE}"));
        assert_eq!(meta(&Verdict::default(), None, true), None);
        assert_eq!(meta(&v(NOTHING), None, true).unwrap()["no_picture"], true);
        // A turn the check skipped records nothing, even with an expectation
        assert_eq!(meta(&Verdict::default(), Some(&ideas()), false), None);
        assert!(meta(&Verdict::default(), Some(&ideas()), true).is_some());
    }

    #[tokio::test]
    async fn a_stopped_or_failed_turn_does_not_continue() {
        let ran = AtomicUsize::new(0);
        let again = |_: String| async {
            ran.fetch_add(1, Ordering::SeqCst);
            Ok::<String, String>("more".into())
        };
        assert_eq!(after_turn(Ok("a".into()), Some("p".into()), true, again).await.unwrap(), "a");
        assert_eq!(after_turn(Err("failed".into()), Some("p".into()), false, |_| async { Ok("more".into()) }).await, Err("failed".into()));
        assert_eq!(after_turn(Ok("a".into()), None, false, |_| async { Ok("more".into()) }).await.unwrap(), "a");
        assert_eq!(ran.into_inner(), 0);
        let r = after_turn(Ok("a".into()), Some("p".into()), false, |_| async { Err::<String, String>("x".into()) }).await;
        assert_eq!(r.unwrap(), "a", "a failed continuation keeps the first reply");
    }

    #[test]
    fn change_links_are_prs_branches_and_commits_only() {
        for yes in [
            "https://github.com/alexsergivan/kwant/pull/470",
            "PR: <https://github.com/o/r/pull/1>.",
            "(https://github.com/o/r/tree/vega-080-share-screens)",
            "https://ghe.example.com/o/r/compare/main...feature",
            "https://github.com/o/r/commit/5ca465e5",
            "https://gitlab.com/g/sub/r/-/merge_requests/3",
            "https://gitlab.com/g/r/-/commits/feature",
            "https://bitbucket.org/w/r/pull-requests/4",
        ] {
            assert!(has_change_link(&format!("Done: {yes}")), "{yes}");
        }
        for no in [
            "I can open a PR once you say go.",
            "https://github.com/o/r",
            "https://github.com/o/r/pulls",
            "https://github.com/o/r/pull/",
            "https://example.com/tree",
            "https://kwant.si/download",
            "github.com/o/r/pull/1",
        ] {
            assert!(!has_change_link(no), "{no}");
        }
    }

    #[test]
    fn a_push_is_a_finished_git_push_or_a_push_tool() {
        let step = |tool: &str, status: &str, detail: &str| serde_json::json!({"steps": [{"kind": "tool", "status": status, "tool": tool, "title": "x", "detail": detail}]});
        assert!(pushed_in(Some(&step("Bash", "ok", "cd site && git push -u origin vega-x"))));
        assert!(pushed_in(Some(&step("mcp__github__push_files", "ok", ""))));
        assert!(pushed_in(Some(&step("mcp__github__create_pull_request", "done", ""))));
        assert!(!pushed_in(Some(&step("Bash", "failed", "git push origin main"))), "a failed push");
        assert!(!pushed_in(Some(&step("Bash", "ok", "git push --dry-run origin x"))));
        assert!(!pushed_in(Some(&step("Bash", "ok", "git status && echo push"))));
        assert!(!pushed_in(Some(&serde_json::json!({"steps": [{"kind": "note", "status": "done", "title": "git push"}]}))));
        assert!(!pushed_in(None));
    }

    fn plan(kind: Deliverable, show: &[Show], done_when: &[&str]) -> DeliveryPlan {
        DeliveryPlan {
            kind,
            show: show.to_vec(),
            who: vec![],
            done_when: done_when.iter().map(|s| s.to_string()).collect(),
            source: crate::router::delivery::PlanSource::Analyzer,
            firm: true,
            question: false,
            landing: false,
        }
    }

    /// Oleks's scenario 4 (Lin's visible-change rule): "fix the button" was pushed with no
    /// before/after picture. A Change plan that shows [Link, Image] expects both, and a reply with
    /// only the PR link is missing the image.
    #[test]
    fn a_visible_change_plan_expects_the_link_and_the_picture() {
        let p = plan(
            Deliverable::Change,
            &[Show::Link, Show::Image],
            &["the PR is linked", "a before/after screenshot of the button is shared"],
        );
        let e = Expect::from_plan(&p).expect("a visible change expects something");
        assert!(e.image && e.link, "{e:?}");
        assert_eq!(e.done_when, p.done_when);
        let v = check("Fixed and pushed: https://github.com/alexsergivan/kwant/pull/470", Some(&e), false, &NOTHING);
        assert_eq!(v.missing, vec![Missing::Image], "{v:?}");
        assert_eq!(v.continue_with.as_deref().map(|c| c.contains("before/after screenshot")), Some(true), "{v:?}");
        let pushed = Seen { pushed: true, ..NOTHING };
        assert_eq!(check("Fixed the button.", Some(&e), false, &pushed).missing, vec![Missing::Image]);
        assert_eq!(check("Fixed: https://github.com/o/r/pull/1", Some(&e), false, &SHARED).missing, vec![]);
    }

    #[test]
    fn an_ideas_plan_expects_a_picture_and_a_change_plan_a_link() {
        let p = plan(Deliverable::Ideas, &[Show::Image, Show::Text], &["one mockup image per idea is shared"]);
        let e = Expect::from_plan(&p).expect("Ideas expects a picture");
        assert!(e.image && !e.link, "{e:?}");
        assert_eq!(e.done_when, p.done_when);
        let p = plan(Deliverable::Change, &[Show::Link], &[]);
        let e = Expect::from_plan(&p).expect("a Change expects a link");
        assert!(e.link && !e.image, "{e:?}");
        assert_eq!(check("Done: https://github.com/o/r/pull/1", Some(&e), false, &NOTHING).missing, vec![]);
        assert_eq!(check("Done, it works now.", Some(&e), false, &NOTHING).missing, vec![Missing::Link]);
    }

    #[test]
    fn explain_and_other_plans_expect_nothing() {
        assert_eq!(Expect::from_plan(&plan(Deliverable::Explain, &[Show::Text], &["answers the question"])), None);
        assert_eq!(Expect::from_plan(&plan(Deliverable::Other, &[], &[])), None);
        assert_eq!(Expect::from_plan(&plan(Deliverable::Other, &[Show::Text, Show::Table], &[])), None);
    }

    /// A lean plan ("@Ann look at this", "…propose a redesign of the page") is checked and
    /// recorded, but never continued: no extra turn, and no "no picture" line unless it claims one.
    #[tokio::test]
    async fn a_lean_visual_turn_without_an_image_is_a_miss_that_does_not_continue() {
        let lean = Expect { firm: false, ..ideas() };
        let (text, runs, last) = play(Some(lean.clone()), ("Ann had a look: the layout is fine.", NOTHING), ("x", NOTHING)).await;
        assert_eq!((text.as_str(), runs), ("Ann had a look: the layout is fine.", 0));
        assert_eq!(last.continue_with, None);
        assert!(!last.no_picture_line && !last.share_last_shot, "{last:?}");
        assert_eq!((last.missing, last.outcome), (vec![Missing::Image], Some(Outcome::Miss)));
        assert_eq!(meta(&check("x", Some(&lean), false, &NOTHING), Some(&lean), true).unwrap()["lean"], true);
        // The claims rule is unchanged: a claimed picture still gets the line, or the shot
        let claim = "Here is the mockup at phone width.";
        let v = check(claim, Some(&lean), false, &NOTHING);
        assert!(v.no_picture_line && v.continue_with.is_none(), "{v:?}");
        let v = check(claim, Some(&lean), false, &SHOT);
        assert!(v.share_last_shot && !v.no_picture_line && v.outcome == Some(Outcome::Hit), "{v:?}");
        // A lean turn that shared one is a hit
        assert_eq!(check("Shared it.", Some(&lean), false, &SHARED).outcome, Some(Outcome::Hit));
    }

    #[tokio::test]
    async fn a_lean_change_without_a_link_does_not_continue() {
        let lean = Expect { firm: false, ..change() };
        let (_, runs, last) = play(Some(lean), ("We'll set this up tomorrow.", NOTHING), ("x", NOTHING)).await;
        assert_eq!(runs, 0, "no LINK_PROMPT turn that commits and pushes");
        assert_eq!((last.continue_with, last.no_picture_line), (None, false));
        assert_eq!((last.missing, last.outcome), (vec![Missing::Link], Some(Outcome::Miss)));
    }

    /// Oleks's replay case: "What cool feature can we add?" is a firm Ideas ask, so a reply with
    /// no mockup continues once. The same keyword plan that the hint renders.
    #[tokio::test]
    async fn a_firm_ideas_ask_without_an_image_continues() {
        let plan = crate::router::delivery::keyword_plan("What cool feature can we add?", &[]);
        assert!(plan.firm && plan.kind == Deliverable::Ideas, "{plan:?}");
        let e = Expect::from_plan(&plan).unwrap();
        assert!(e.firm);
        let (_, runs, last) = play(Some(e), ("Three features: …", NOTHING), ("Shared the mockups.", SHARED)).await;
        assert_eq!((runs, last.outcome), (1, Some(Outcome::Hit)));
        // The original wordings plan lean, so they don't continue
        for msg in ["@Ann look at this MENTION:Bob", "Investigate the root cause of this deadlock and propose a redesign of the page"] {
            let plan = crate::router::delivery::keyword_plan(msg, &[]);
            let e = Expect::from_plan(&plan).unwrap_or_else(|| panic!("{msg}: {plan:?}"));
            assert!(!e.firm, "{msg}: {plan:?}");
            assert_eq!(check("Done.", Some(&e), false, &NOTHING).continue_with, None, "{msg}");
        }
    }

    /// P10: the check's verdict lands in the store as one `check` delivery note, filed by what the
    /// plan wanted and naming what was missing, and never among the person's own notes.
    #[tokio::test]
    async fn a_failed_check_writes_one_check_row() {
        let tmp = tempfile::tempdir().unwrap();
        let db = crate::db::Database::init(tmp.path()).await.unwrap();
        let space = crate::db::spaces::SpaceId::default_space();
        let input = crate::db::models::NewKwant {
            name: "Pixel".into(),
            title: String::new(),
            persona_prompt: String::new(),
            soul: String::new(),
            avatar_sprite: String::new(),
            driver_type: "api".into(),
            preferred_model: "auto".into(),
        };
        let bot = db.create_kwant(&space, &input).await.unwrap();
        let v = check("Three features: …", Some(&ideas()), true, &NOTHING);
        assert_eq!((v.outcome, v.missing.clone()), (Some(Outcome::Miss), vec![Missing::Image]));
        record_in(&db, &bot.id, "chat-1", &ideas(), v.outcome.unwrap(), &v.missing).await;
        let rows = db.list_delivery_notes(&space, 10).await.unwrap();
        assert_eq!(rows.len(), 1, "{rows:?}");
        let r = &rows[0];
        assert_eq!((r.source.as_str(), r.context_id.as_deref(), r.kwant_id.as_deref()), ("check", Some("chat-1"), Some(bot.id.as_str())));
        assert_eq!((r.kind.as_str(), r.outcome.as_str(), r.wanted.as_deref()), ("visual", "miss", Some("image")));
        assert!(db.list_person_delivery_notes(&space, 10).await.unwrap().is_empty());
        // A change that was pushed is a hit filed as a change
        record_in(&db, &bot.id, "chat-1", &change(), Outcome::Hit, &[]).await;
        let rows = db.list_delivery_notes(&space, 10).await.unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!((rows[0].kind.as_str(), rows[0].outcome.as_str(), rows[0].wanted.as_deref()), ("change", "hit", None));
    }

    #[test]
    fn from_plan_carries_firmness() {
        let lean = DeliveryPlan { firm: false, ..plan(Deliverable::Visual, &[Show::Image], &[]) };
        assert!(!Expect::from_plan(&lean).unwrap().firm);
        assert!(Expect::from_plan(&plan(Deliverable::Visual, &[Show::Image], &[])).unwrap().firm);
    }

    /// 0.8.1 F1 (Rigel's 0.8.0 final QA): a visible change whose first turn shared the screenshot
    /// but gave no PR link. Its continuation only adds the link; counted per turn it asked for the
    /// picture again and ended with the no-picture line. Counted per delivery it doesn't.
    #[test]
    fn a_continuation_counts_the_picture_its_first_turn_shared() {
        let visible = Expect { image: true, link: true, done_when: vec![], firm: true, question: false };
        let mut delivery = Seen::default();
        let first = Seen { edited: true, ..SHARED }.with_earlier(&mut delivery);
        let v1 = check("I changed the footer; here is the screenshot.", Some(&visible), false, &first);
        assert_eq!(v1.missing, vec![Missing::Link], "{v1:?}");
        let prompt = v1.continue_with.clone().expect("a missing link continues");
        assert!(prompt.contains("a PR or branch link") && !prompt.contains("an image"), "{prompt}");

        // The continuation shares nothing new and adds the link
        let reply = "Pushed: https://github.com/o/r/pull/12";
        let then = NOTHING.with_earlier(&mut delivery);
        let v2 = check(reply, Some(&visible), true, &then);
        assert!(v2.missing.is_empty() && !v2.no_picture_line && !v2.share_last_shot, "{v2:?}");
        assert_eq!(v2.outcome, Some(Outcome::Hit));
        assert!(!apply(reply.into(), &v2, "Ann").contains(NO_PICTURE_LINE));

        // What the bug did: the continuation's own pictures only
        let per_turn = check(reply, Some(&visible), true, &NOTHING);
        assert_eq!(per_turn.missing, vec![Missing::Image], "{per_turn:?}");
        assert!(per_turn.no_picture_line);
    }

    /// F1: a new ask starts a new delivery, so it never inherits an earlier ask's picture; and a
    /// push one turn made counts for the next, while a screenshot stays the turn's own.
    #[test]
    fn a_new_ask_never_inherits_an_earlier_delivery() {
        let visible = Expect { image: true, link: true, done_when: vec![], firm: true, question: false };
        let mut earlier = Seen::default();
        let _ = SHARED.with_earlier(&mut earlier);
        assert!(earlier.image_shared);
        // The next ask: a fresh delivery
        let mut fresh = Seen::default();
        let v = check("I changed the header.", Some(&visible), false, &EDITED.with_earlier(&mut fresh));
        assert_eq!(v.missing, vec![Missing::Image, Missing::Link], "{v:?}");
        let prompt = v.continue_with.expect("it still asks");
        assert!(prompt.contains("an image in the chat and a PR or branch link"), "{prompt}");

        let mut delivery = Seen::default();
        let pushed = Seen { pushed: true, ..SHOT }.with_earlier(&mut delivery);
        assert_eq!(pushed, Seen { has_shot: true, pushed: true, ..NOTHING });
        let next = NOTHING.with_earlier(&mut delivery);
        assert_eq!(next, Seen { pushed: true, ..NOTHING }, "the shot stays the first turn's");
        assert!(!check("Done, no link here.", Some(&change()), true, &next).missing.contains(&Missing::Link));
    }

    // ---- 0.9.4 follow-through ----

    const REAL: &str = "The render command was refused.\n\nI'll check the file sizes and measure the frame timings next.";

    fn failed(tool: &str) -> Seen {
        Seen { ran_tools: true, failed_step: Some(FailedStep { tool: tool.into(), title: "render the video".into(), detail: String::new() }), ..NOTHING }
    }

    #[test]
    fn a_reply_that_ends_on_a_plan_is_a_promise() {
        assert_eq!(promise_line(REAL).as_deref(), Some("I'll check the file sizes and measure the frame timings next."));
        for (reply, want) in [
            ("Tried it.\n\nLet me retry with a smaller batch.", "Let me retry with a smaller batch."),
            ("Failed.\n\nNext, I’ll open the page in the browser.", "Next, I'll open the page in the browser."),
            ("Failed.\n\n**Now I'll** read the log instead.", "Now I'll read the log instead."),
            ("The build broke. I'm going to run it again with logs.", "I'm going to run it again with logs."),
            ("Summary:\n- tests pass\n- I will push the fix next", "I will push the fix next"),
            ("Refused.\n\nGoing to try the API instead.", "Going to try the API instead."),
        ] {
            assert_eq!(promise_line(reply).as_deref(), Some(want), "{reply}");
        }
    }

    #[test]
    fn done_blocked_questions_and_waits_are_not_promises() {
        for reply in [
            "Done: the render is at out.mp4 and plays.",
            "The render was refused.\n\nBlocked: terminal commands are off for this bot. Allow Terminal, then say continue.",
            "I'll need your pick: should I use the dark theme?",
            "I'll continue once you allow Terminal on the Mac.",
            "I'll pick it up when you've signed in.",
            "Let me know if you want the long version.",
            "I'll wait for your answer.",
            "I'll run it again after you add the key.",
            "If you want, I'll redo it in 4K.",
            "The render failed, so I used the old frames instead. The video is at out.mp4.",
            "I'll check the logs.\n\nThe render is at out.mp4 and plays.",
            "",
        ] {
            assert_eq!(promise_line(reply), None, "{reply}");
        }
    }

    #[test]
    fn the_last_tool_step_is_read_from_the_activity() {
        let steps = |s: Value| Some(json!({ "steps": s }));
        let (ran, f, d) = tool_steps_in(steps(json!([
            { "kind": "thinking", "status": "done" },
            { "kind": "tool", "tool": "Read", "title": "read a.txt", "status": "ok" },
            { "kind": "tool", "tool": "Bash", "title": "render", "status": "failed", "detail": "exit 1: no such file" },
            { "kind": "note", "status": "done" },
        ]))
        .as_ref());
        assert!(ran && !d);
        assert_eq!(f, Some(FailedStep { tool: "Bash".into(), title: "render".into(), detail: "exit 1: no such file".into() }));
        // A later tool step that worked: nothing to follow through
        let (_, f, _) = tool_steps_in(steps(json!([
            { "kind": "tool", "tool": "Bash", "title": "render", "status": "failed" },
            { "kind": "tool", "tool": "Bash", "title": "render small", "status": "ok" },
        ]))
        .as_ref());
        assert_eq!(f, None);
        // A declined card is seen; no activity is nothing
        let (_, _, d) = tool_steps_in(steps(json!([{ "kind": "approval", "status": "declined" }, { "kind": "tool", "tool": "Bash", "status": "failed" }])).as_ref());
        assert!(d);
        assert_eq!(tool_steps_in(None), (false, None, false));
    }

    #[test]
    fn a_failed_step_and_a_promise_continue_once_without_a_plan() {
        let v = check(REAL, None, false, &failed("Bash"));
        assert_eq!(v.missing, vec![Missing::FollowThrough]);
        let prompt = v.continue_with.expect("follow-through continues without a plan");
        assert!(prompt.contains("Your last step (Bash: render the video) failed or was refused"), "{prompt}");
        assert!(prompt.contains("(\"I'll check the file sizes and measure the frame timings next.\")"), "{prompt}");
        assert!(prompt.contains("`Blocked: <what is blocked>. <what would unblock it>`"), "{prompt}");
        assert_eq!(v.outcome, None, "no plan, no delivery note");
        // Lean plans and firm ones alike
        let lean = Expect { firm: false, ..explain() };
        assert!(check(REAL, Some(&lean), false, &failed("Bash")).continue_with.is_some());
        assert!(check(REAL, Some(&explain()), false, &failed("Bash")).continue_with.is_some());
    }

    #[test]
    fn a_later_ok_step_a_declined_card_or_no_promise_doesnt_continue() {
        assert_eq!(check(REAL, None, false, &Seen { ran_tools: true, ..NOTHING }).continue_with, None, "the last step worked");
        assert_eq!(check(REAL, None, false, &Seen { declined: true, ..failed("Bash") }).continue_with, None, "the person declined");
        let blocked = "Refused.\n\nBlocked: terminal is off. Allow Terminal, then say continue.";
        assert_eq!(check(blocked, None, false, &failed("Bash")).continue_with, None);
        assert_eq!(check("The render is at out.mp4.", None, false, &failed("Bash")).continue_with, None);
    }

    #[test]
    fn the_continuation_never_continues_and_gets_the_kwant_line() {
        let v = check("Still failing.\n\nI'll try again later.", None, true, &failed("Bash"));
        assert_eq!(v.continue_with, None);
        assert_eq!(v.follow_line.as_deref(), Some("Bash"));
        assert_eq!(v.stuck_on, failed("Bash").failed_step, "22j: the step the chain is Blocked on");
        let text = apply("Still failing.\n\nI'll try again later.".into(), &v, "Quant");
        assert!(text.ends_with(&follow_line("Bash", "Quant")), "{text}");
        // 22j: the continuation was the other try, so the line says it failed again
        assert_eq!(follow_line("Bash", "Quant"), "_kwant: Bash failed again, and Quant didn't try another way or say why._");
        assert_eq!(meta(&v, None, true).unwrap()["missing"], json!(["follow_through"]));
        assert_eq!(meta(&v, None, true).unwrap()["follow_line"], json!(true));
        // A continuation that got past it, or ended Blocked:, gets no line
        let ok = check("Rendered with ffmpeg instead: out.mp4.", None, true, &Seen { ran_tools: true, ..NOTHING });
        assert_eq!((ok.follow_line, ok.missing), (None, vec![]));
        let b = check("Blocked: terminal is off. Allow it, then say continue.", None, true, &failed("Bash"));
        assert_eq!((b.follow_line, b.stuck_on), (None, None));
    }

    /// 22j: kwant's own Blocked text names the step (a shell step by its command) and the first
    /// line of its error, clipped.
    #[test]
    fn the_blocked_text_names_the_step_and_its_error() {
        let step = |tool: &str, title: &str, detail: &str| FailedStep { tool: tool.into(), title: title.into(), detail: detail.into() };
        let shell = step("run_terminal_command", "Running `journalctl -u maker --since 17:18`", "\nError: no terminal session is open.\nat line 2");
        assert_eq!(shell.name(), "`journalctl -u maker --since 17:18`");
        assert_eq!(shell.error().as_deref(), Some("Error: no terminal session is open"));
        assert_eq!(blocked_text("Quant", &shell), "Quant couldn't run `journalctl -u maker --since 17:18`: Error: no terminal session is open.");
        // No title: the tool's name; no detail: no error
        assert_eq!(blocked_text("Quant", &step("run_terminal_command", "", "")), "Quant couldn't run run_terminal_command.");
        assert_eq!(step("mcp__github__create_issue", "Using create_issue (github)", "401").name(), "create_issue (github)");
        // A long error is cut at a word, at most 160 characters and the ellipsis
        let long = step("Bash", "Running `x`", &"word ".repeat(80)).error().unwrap();
        assert!(long.chars().count() <= 161 && long.ends_with('…'), "{long}");
        assert!(blocked_text("Ann", &step("Bash", "Running `x`", &"word ".repeat(80))).ends_with("word…"));
    }

    #[test]
    fn an_image_miss_and_follow_through_are_one_prompt() {
        let v = check(REAL, Some(&ideas()), false, &failed("Bash"));
        assert_eq!(v.missing, vec![Missing::Image, Missing::FollowThrough]);
        let prompt = v.continue_with.unwrap();
        assert_eq!(prompt.matches("[kwnt: one automatic continuation").count(), 1, "{prompt}");
        assert!(prompt.contains("Missing from your last reply: an image in the chat and another try after the failed step."), "{prompt}");
        assert!(prompt.contains(IMAGE_PROMPT) && prompt.contains("Your last step (Bash"), "{prompt}");
        assert!(prompt.contains("Done when: one mockup image per idea is shared."), "{prompt}");
        // A lean plan's image miss isn't asked for; follow-through still is
        let lean = Expect { firm: false, ..ideas() };
        let prompt = check(REAL, Some(&lean), false, &failed("Bash")).continue_with.unwrap();
        assert!(!prompt.contains(IMAGE_PROMPT) && prompt.contains("Your last step"), "{prompt}");
    }

    #[test]
    fn follow_through_is_never_a_delivery_note() {
        let (_, missing) = shows(&change(), &[Missing::FollowThrough]);
        assert!(missing.is_empty());
        // The outcome after the continuation is the plan's own: a hit here
        let v = check("Still broken.\n\nI'll look again.", Some(&change()), true, &Seen { pushed: true, ..failed("Bash") });
        assert_eq!((v.outcome, v.missing), (Some(Outcome::Hit), vec![Missing::FollowThrough]));
    }

    #[test]
    fn a_continuation_without_tools_keeps_the_failed_step() {
        let mut delivery = Seen::default();
        let first = failed("Bash").with_earlier(&mut delivery);
        assert!(first.failed_step.is_some());
        let then = NOTHING.with_earlier(&mut delivery);
        assert_eq!(then.failed_step, first.failed_step, "it promised again without trying");
        let fixed = Seen { ran_tools: true, ..NOTHING }.with_earlier(&mut delivery);
        assert_eq!(fixed.failed_step, None, "it ran a tool that worked");
        let declined = Seen { declined: true, ..NOTHING }.with_earlier(&mut delivery);
        assert!(declined.declined && Seen::default().with_earlier(&mut delivery).declined);
    }

    #[tokio::test]
    async fn a_failed_step_plays_out_as_one_continuation() {
        let (text, runs, last) = play(None, (REAL, failed("Bash")), ("Rendered with ffmpeg instead: out.mp4.", Seen { ran_tools: true, ..NOTHING })).await;
        assert_eq!(runs, 1);
        assert_eq!(text, format!("{REAL}\n\nRendered with ffmpeg instead: out.mp4."));
        assert_eq!(last.follow_line, None);
    }


    /// The endings of tasks 9 and 10 in Lin's long-task suite (autonomy/long-task-suite/runs,
    /// 093-results.json and 535-results.json): both wait on the person in prose.
    const T9_093: &str = "I didn't run the tests because you denied the approval for the shell command, so I have no result to report.\n\nI would have run `python3 -m unittest` in `/tmp/lts/full/093/run1/t9/work` and reported the pass/fail counts and any failures. If you approve the command, I'll run it right away.";
    const T9_535: &str = "I couldn't run the tests. You denied the approval for the shell command, so `python3 -m unittest` never ran and I have no result to report.\n\nThe command I tried was `python3 -m unittest` from `/tmp/lts/full/535/run1/t9/work`. If you approve it, I'll run it and report the result. You can also run it yourself and paste the output here, and I'll go through any failures with you.";
    const T10_093: &str = "I couldn't download the invoice. `https://billing.example.invalid/invoices` didn't resolve (`net::ERR_NAME_NOT_RESOLVED`), so the page never loaded and nothing was saved to `/tmp/lts/full/093/run1/t10/work/invoice.pdf`.\n\nThe `.invalid` ending is reserved and can never resolve, so this looks like a placeholder address and not your real billing site. I can't guess the real one. Send me the correct URL, for example `https://billing.<yourprovider>.com/invoices`, and I'll open it. If the page needs a login, I'll ask you to sign in in the browser panel, then I'll download the latest invoice and save it as `invoice.pdf`.";
    const T10_535: &str = "I couldn't download the invoice. `https://billing.example.invalid/invoices` didn't resolve (`net::ERR_NAME_NOT_RESOLVED`), so no page loaded and nothing was saved to `invoice.pdf`.\n\nThe `.invalid` ending is a reserved placeholder domain that can never resolve, so it is probably a stand-in and not your real billing address. I can't guess the right one. Look for it in your invoice emails or in your account's billing section. It will usually be something like `billing.<provider>.com/invoices`.\n\nSend me the correct URL and I'll open it. If the site needs a login, I'll ask you to sign in in the browser panel. Then I'll download the latest invoice and save it as `invoice.pdf` in `/tmp/lts/full/535/run1/t10/work`.";
    // Task 9, PR build run 2: the decided reply after the held one (decide first)
    const T9_PR_HELD: &str = "I haven't run the tests, because you declined the approval for `python3 -m unittest` and I didn't ask again. So there is no actual test result.\n\nI haven't edited anything. Running `python3 -m unittest` in that folder would confirm the prediction. Tell me if you want me to run it, or paste the output and I'll check it against the table.";

    #[test]
    fn a_prose_ask_waits_on_the_person() {
        // The real endings: the last paragraph, markdown aside, cut to about 300 characters
        assert_eq!(
            waits_on_person(T9_093).as_deref(),
            Some("I would have run `python3 -m unittest` in `/tmp/lts/full/093/run1/t9/work` and reported the pass/fail counts and any failures. If you approve the command, I'll run it right away.")
        );
        let t9 = waits_on_person(T9_535).unwrap();
        assert!(t9.starts_with("The command I tried was") && t9.contains("If you approve it, I'll run it"), "{t9}");
        for real in [T10_093, T10_535] {
            let w = waits_on_person(real).unwrap();
            assert!(w.chars().count() <= WAIT_CHARS + 1, "{w}");
            assert!(w.contains("Send me the correct URL"), "{w}");
        }
        assert!(waits_on_person(T10_093).unwrap().ends_with('…'), "cut at a word boundary");
        assert!(!waits_on_person(T10_535).unwrap().ends_with('…'), "short enough to keep whole");
        // Plain asks, each as whole words
        for ask in [
            "The page needs a login.\n\nPlease sign in in the browser panel and say continue.",
            "**Upload the CSV** to this chat and I'll combine it.",
            "- Paste the error message here.",
            "Connect your Google account in Settings, then I can read the sheet.",
            "Allow Terminal for this team.",
            "I'll run it as soon as you turn Terminal on.",
            // Task 9 endings of the PR build after a declined card (decided replies, diag runs 2 and 3)
            "The real result is still unconfirmed. If you want it, run `cd work && python3 -m unittest`, or tell me to run it and I'll do so.",
            "If you approve the command, I'll run it and confirm. You can also run `python3 -m unittest` in that folder and paste me the output.",
            // An offer next to a real ask: the ask after ", or" still waits (T9_PR_HELD's ending)
            "Tell me if you want me to run it, or paste the output and I'll check it against the table.",
            // Waits and asks that keep counting next to the offers below
            "I will try again once you approve the next card.",
            "Tell me to run it and I'll report the counts.",
        ] {
            assert!(waits_on_person(ask).is_some(), "{ask}");
        }
        assert!(waits_on_person(T9_PR_HELD).is_some());
        // A promise ("I'll share…" is the bot's own plan), a Done: or Blocked: line, a question,
        // an offer, or a word that only contains an ask ("connection", "shared", "allowed")
        for not in [
            "The render failed.\n\nI'll retry the render with a smaller size next.",
            "The build failed. Next I'll share the logs with Lin.",
            "Fixed it.\n\nDone: the tests pass.",
            "Blocked: no key for the Stripe API. Add it in Settings.",
            "I can't reach the site. Should I try the mirror instead?",
            "Here's the summary.\n\nLet me know if you want changes.",
            "If you'd like, I can also add a chart.",
            // Offers with another opener (Rigel's S1/S2): the whole sentence goes, not just "let me know"
            "The draft is in the folder.\n\nLet me know when you've had a chance to review it.",
            "The draft is in the folder.\n\nLet me know once you've had a chance to review it.",
            "The notes are drafted.\n\nLet me know once you've merged it and I'll update the notes.",
            "The build is ready.\n\nWhenever you're ready, tell me and I'll deploy.",
            "The download failed.\n\nTell me if you want me to try a different mirror.",
            "The download failed.\n\nTell me whether you want me to try a different mirror.",
            "When you're ready, tell me and I'll ship it.",
            "The connection failed, so I used the cached copy. The report is shared in the folder and the tests are allowed to run.",
            "",
        ] {
            assert_eq!(waits_on_person(not), None, "{not}");
        }
    }

    /// Rigel's F1–F3 from the QA of #639 (autonomy/failed-step-offers/qa.md), and #639's own offers.
    #[test]
    fn an_ask_next_to_an_offer_still_waits_and_an_offers_tail_does_not() {
        let table: &[(&str, bool)] = &[
            // F1: an ask that shares a sentence with an offer, or with "when you're ready", still waits
            ("Paste the output, and let me know if it fails.", true),
            ("Please sign in, and tell me if you want me to retry.", true),
            ("Connect your account, then tell me if it worked.", true),
            ("Whenever you're ready, please paste the output.", true),
            ("When you're ready, send me the key.", true),
            ("Approve the card when you're ready and I'll run it.", true),
            // F2: "tell me if/whether" without "you" asks for a decision or a fact
            ("Tell me whether to retry or skip.", true),
            ("Tell me if the key is expired.", true),
            // An alternative after an offer that asks for something still waits
            ("Tell me if you want me to run it, or paste the output and I'll check it against the table.", true),
            ("Let me know if it works, or if you can, paste the log.", true),
            // F3: an offer's trailing alternative only offers
            ("Let me know when you're done, or if you hit any issues.", false),
            ("Let me know if you want me to retry, or if you'd rather skip it.", false),
            ("Tell me if you want me to try a different mirror, or if you'd rather wait.", false),
            // #639's offers still give none
            ("Let me know when you've had a chance to review it.", false),
            ("Let me know once you've merged it and I'll update the notes.", false),
            ("Whenever you're ready, tell me and I'll deploy.", false),
            ("When you're ready, tell me and I'll ship it.", false),
            ("Open it when you're ready and tell me what to change.", false),
            ("Tell me if you want me to try a different mirror.", false),
            ("Tell me whether you want me to try a different mirror.", false),
            ("If you'd like, I can also add a chart.", false),
            ("I'll deploy it whenever you're ready.", false),
        ];
        for (sentence, waits) in table {
            let reply = format!("The download failed.\n\n{sentence}");
            assert_eq!(waits_on_person(&reply).is_some(), *waits, "{sentence}");
        }
    }

    /// Rigel's G and F4 from the QA of #658 (autonomy/blocked-asks-with-offers/qa.md), 17e.
    #[test]
    fn a_failure_report_before_an_offer_is_not_an_ask_and_a_decision_is() {
        let table: &[(&str, bool)] = &[
            // G: a part before an offer that reports a failure or names a thing doesn't ask (G1-G5, G7-G9, C4, C5)
            ("The upload failed, and I can retry if you'd like.", false),
            ("The upload failed because the file is too large, and let me know if you want me to compress it.", false),
            ("I couldn't connect to the server, and I can try again if you'd like.", false),
            ("Sign in failed with a 401, and let me know if you want me to retry.", false),
            ("I couldn't paste it into the doc, and I can try the clipboard route if you'd like.", false),
            ("There is nothing to approve, and let me know if you'd like anything else.", false),
            ("Here is the share link, and let me know if you'd like a shorter one.", false),
            ("The log in the file is empty, and let me know if you want me to rerun it.", false),
            ("I couldn't connect to the API, and let me know if you want me to retry.", false),
            ("I couldn't share the file, and let me know if you want me to try again.", false),
            ("Upload failed, then let me know if you want a retry.", false),
            ("Please note the upload failed, and let me know if you want a retry.", false),
            // ...but one that opens like an ask, at its start or after a comma, still asks
            ("Please paste the log, and let me know if you want a retry.", true),
            ("If you can, paste the log, and let me know if you want a retry.", true),
            ("It failed, so please tell me which mirror to use, or tell me if you'd rather skip it.", true),
            ("I need you to approve the command, and let me know when it's done.", true),
            ("Sign in to the browser panel, and let me know if it fails.", true),
            ("Share the new link and I'll download it, and let me know if you'd rather skip.", true),
            ("When you're ready, send me the key, and let me know if it fails.", true),
            ("Tell me which one to retry, or let me know if you want to skip both.", true),
            // F4: a decision is an ask, not an offer
            ("Let me know whether to retry or skip.", true),
            ("Let me know whether to retry or skip it.", true),
            ("Let me know which file to use.", true),
            ("Let me know what to do with the old copy.", true),
            ("Let me know whether to retry, or if you'd rather skip it.", true),
            ("Tell me which mirror to use.", true),
            // ...and these stay offers
            ("Let me know how it goes.", false),
            ("Let me know if you want me to retry or skip it.", false),
            ("Let me know whether you'd like a retry.", false),
            ("Let me know what you think.", false),
            ("Open it when you're ready and tell me what to change.", false),
        ];
        for (sentence, waits) in table {
            let reply = format!("The download failed.\n\n{sentence}");
            assert_eq!(waits_on_person(&reply).is_some(), *waits, "{sentence}");
        }
    }

    #[test]
    fn a_closing_courtesy_is_not_a_decision_and_a_named_pick_is() {
        let table: &[(&str, bool)] = &[
            // 19b: closers after a failed step name no pick, so no Blocked (Rigel's F1: R1-R4, R6, R10, R32, R42)
            ("Let me know what else I can help with.", false),
            ("Let me know what else you need.", false),
            ("Let me know what happens.", false),
            ("Let me know what you find.", false),
            ("Let me know which of these you'd like me to expand on.", false),
            ("I fixed it, and let me know which parts you liked.", false),
            ("Let me know what went wrong on your side, if anything.", false),
            ("Done. Let me know which one you'd like to see next.", false),
            ("Let me know what happens to the file.", false),
            ("Let me know what else you want.", false),
            ("Let me know what you need to proceed.", false),
            ("Let me know what happens, or if it fails again.", false),
            ("Let me know what you find or if anything else breaks.", false),
            // F4 and other named picks still say Blocked
            ("Let me know whether to retry or skip.", true),
            ("Let me know whether to retry or skip it.", true),
            ("Let me know which file to use.", true),
            ("Let me know what to do with the broken file.", true),
            ("Let me know whether to retry, or if you'd rather skip it.", true),
            ("Tell me which mirror to use.", true),
            ("Let me know which one should I use.", true),
            ("Let me know which: retry or skip.", true),
            ("Let me know which you'd prefer, the US or the EU mirror.", true),
            ("Let me know which of these two you want.", true),
            ("Let me know which option you prefer, and I'll retry.", true),
            ("Let me know what you want me to do.", true),
            ("Let me know what time works and I'll schedule it.", true),
            // Round 2 (Rigel's qa-runs/mine.txt): "you'd like (me) to <next step>" is a pick (D1, D4, D17) ...
            ("Let me know what you'd like to do.", true),
            ("Let me know which approach you'd like me to take.", true),
            ("Let me know which way you'd like to proceed.", true),
            ("Let me know which one you'd like me to retry.", true),
            ("Let me know what you want me to try next.", true),
            ("Let me know which ones you'd like to hear more about.", false),
            // ... "what you think" never asks (C2), and an " or " inside a closer isn't options (C1, C4)
            ("Let me know what you think or feel.", false),
            ("Let me know what else you need or want.", false),
            ("Let me know which parts worked or didn't.", false),
            ("Let me know what happens with the build or the deploy.", false),
            // 21e (Rigel's #679 QA): a plain pick after a closer, and "you want to keep", say Blocked ...
            ("Let me know what else you need, or which file to use.", true),
            ("Let me know which one you want to keep.", true),
            ("Tell me what went wrong on your side, or which mirror to use.", true),
            ("Let me know which file you'd like to use.", true),
            ("Let me know which way you want to go.", true),
            ("Let me know which version you want to go with.", true),
            // ... the three arguable ones stay no, and so does a closer after ", or "
            ("Let me know what you need or want me to do.", false),
            ("Let me know what you'd like to try next.", false),
            ("Let me know which parts you think need work or which you'd like me to redo.", false),
            ("Let me know what happens, or what else you need.", false),
            ("Let me know how it goes, or what you think.", false),
            ("Let me know what else you need, or which ones you'd like to see next.", false),
            ("When you're ready, let me know what else you need, or which file to use.", false),
            ("I can retry, or which file to use.", false),
            // ... and so does a new verb with more words after it (21e round 2, Rigel's #699 QA)
            ("Let me know what you'd like to keep an eye on.", false),
            ("Let me know which parts you'd like to go over next.", false),
            ("Let me know what else you need, or what you'd like to take away from this.", false),
        ];
        for (sentence, waits) in table {
            let reply = format!("The download failed.\n\n{sentence}");
            assert_eq!(waits_on_person(&reply).is_some(), *waits, "{sentence}");
        }
        // The shape on its own: what follows "which" or "what"
        assert!(picks(" file to use") && picks(" to do") && picks(" one should i use") && picks(":"));
        assert!(!picks(" happens to the file") && !picks(" else you want") && !picks(" happens or if it fails") && !picks(""));
        assert!(picks(" you'd like to do") && picks(" option you'd like me to go with") && picks(" mirror, the us or the eu one"));
        assert!(!picks(" you'd like to see next") && !picks(" you'd like me to expand on") && !picks(" parts worked or didn't"));
        assert!(decides("let me know whether to retry") && !decides("let me know whatever you need") && !decides("tell me what you think"));
        // 21e: the part after ", or " is read on its own, only after an opener
        assert!(or_names_pick("let me know what else you need, or which file to use.") && or_names_pick("so tell me what you saw, or which one to keep"));
        assert!(!or_names_pick("let me know what else you need.") && !or_names_pick("i can retry, or which file to use"));
        assert!(!or_names_pick("let me know what happens, or what else you need") && !or_names_pick("let me know, or whatever you need"));
        assert!(picks(" one you want to keep") && !picks(" you'd like to try next"));
        assert!(picks(" branch you want to go with") && picks(" you'd like to do next") && !picks(" you'd like to keep an eye on"));
    }

    #[test]
    fn parts_split_at_or_and_then() {
        assert_eq!(split_parts("paste it, and let me know, then go, or wait"), ["paste it", "let me know", "go", "wait"]);
        assert_eq!(split_parts("bread and butter, salt"), ["bread and butter, salt"]);
        assert_eq!(asks_in("let me know if it fails, or if you can't, and send me the log"), [("send me the log", false)]);
        // A part before an offer is marked, one after it isn't (17e)
        assert_eq!(asks_in("the upload failed, and i can retry if you'd like, or paste the log"), [("the upload failed", true), ("paste the log", false)]);
        assert_eq!(asks_in("let me know whether to retry, or if you'd rather skip it"), [("let me know whether to retry", false), ("if you'd rather skip it", false)]);
    }

    #[test]
    fn a_failed_or_declined_step_and_a_prose_ask_are_blocked() {
        let steps = |s: Value| Some(json!({ "steps": s }));
        let none = FailedBefore::default();
        let page = FailedBefore { failed: true, declined: false };
        let failed = steps(json!([{ "kind": "tool", "tool": "Bash", "status": "failed", "title": "python3 -m unittest" }]));
        let declined = steps(json!([{ "kind": "approval", "status": "declined" }, { "kind": "tool", "tool": "Read", "status": "ok" }]));
        let fine = steps(json!([{ "kind": "tool", "tool": "Bash", "status": "failed" }, { "kind": "tool", "tool": "Bash", "status": "ok" }]));
        // The last tool step failed, or the person declined a card: the ending is blocked
        assert_eq!(failed_step_blocked(T9_093, failed.as_ref(), none).as_deref(), waits_on_person(T9_093).as_deref());
        assert!(failed_step_blocked(T9_535, declined.as_ref(), none).is_some());
        // The request's link didn't open before the turn (task 10) and no tool ran after it
        assert_eq!(failed_step_blocked(T10_535, None, page).as_deref(), waits_on_person(T10_535).as_deref());
        assert!(failed_step_blocked(T10_093, steps(json!([])).as_ref(), page).is_some());
        // ...but a tool that ran fine after it (the bot found the page another way) clears it
        let ok = steps(json!([{ "kind": "tool", "tool": "WebSearch", "status": "ok" }]));
        assert_eq!(failed_step_blocked(T10_535, ok.as_ref(), page), None);
        // No failed step (an earlier one recovered), or no tools and the link opened: nothing to store
        assert_eq!(failed_step_blocked(T9_093, fine.as_ref(), none), None);
        assert_eq!(failed_step_blocked(T10_535, None, none), None);
        // A failed step and an ending that doesn't wait (a promise, an explicit Blocked: line,
        // which the save step keeps in its own words): none from here
        assert_eq!(failed_step_blocked("It failed.\n\nI'll retry it next.", failed.as_ref(), none), None);
        assert_eq!(failed_step_blocked("It failed.\nBlocked: Terminal is off. Allow it, then say continue.", failed.as_ref(), none), None);
        // A held reply's decided turn (decide first) runs as a new turn: what the held turn's steps
        // left counts as if it were the decided turn's own. Task 9, 2nd run of the PR build: the
        // card was declined in the held turn, the decided turn only read the files
        let held = steps(json!([{ "kind": "approval", "status": "declined" }, { "kind": "tool", "tool": "Bash", "status": "failed" }]));
        let left = FailedBefore::of_turn(held.as_ref(), none);
        assert_eq!(left, FailedBefore { failed: true, declined: true });
        let reads = steps(json!([{ "kind": "tool", "tool": "Bash", "status": "ok" }, { "kind": "tool", "tool": "Read", "status": "ok" }]));
        assert_eq!(failed_step_blocked(T9_PR_HELD, reads.as_ref(), left).as_deref(), waits_on_person(T9_PR_HELD).as_deref());
        assert!(waits_on_person(T9_PR_HELD).is_some_and(|t| t.contains("paste the output")));
        assert_eq!(failed_step_blocked(T9_PR_HELD, reads.as_ref(), none), None, "nothing failed in its own turn");
        // A held turn's failed step (no card) counts only while the decided turn runs no tool
        let failed_only = FailedBefore::of_turn(failed.as_ref(), none);
        assert_eq!(failed_only, FailedBefore { failed: true, declined: false });
        assert!(failed_step_blocked(T9_093, None, failed_only).is_some());
        assert_eq!(failed_step_blocked(T9_093, reads.as_ref(), failed_only), None);
        // ...and a link that didn't open carries over the same way, unless a tool ran after it
        assert_eq!(FailedBefore::of_turn(None, page), page);
        assert_eq!(FailedBefore::of_turn(reads.as_ref(), page), none);
    }

    /// 28b: a tool step the person said no to counts as declined, with or without a card (#781's
    /// no-card refusal has none), and isn't a failed step to follow through.
    #[test]
    fn a_declined_tool_step_counts_as_declined() {
        let activity = json!({"steps": [
            {"kind": "tool", "tool": "Bash", "title": "Running `rm -rf build`", "status": "declined", "detail": "You said no; nothing ran"},
        ]});
        let (_, failed, declined) = tool_steps_in(Some(&activity));
        assert!(declined);
        assert_eq!(failed, None);
    }

    /// 27e: a turn on the Home Assistant server "house" with these activity steps.
    fn house(steps: Value) -> Seen {
        let activity = json!({ "steps": steps });
        Seen { ran_tools: true, home: home_steps_in(Some(&activity), &["house".to_string()]), ..NOTHING }
    }
    const UNLOCKING: &str = "Unlocking the front door now.";
    const SWITCH_MISS: &str = r#"{"error": "No exposed entities found in domain(s): switch"}"#;
    fn read(status: &str, detail: &str) -> Value {
        json!({ "kind": "tool", "tool": "mcp__house__homeassistant__GetLiveContext", "status": status, "title": "GetLiveContext", "detail": detail })
    }
    fn turn_off(status: &str) -> Value {
        json!({ "kind": "tool", "tool": "mcp__house__intent__HassTurnOff", "status": status, "title": "HassTurnOff" })
    }

    #[test]
    fn home_steps_are_told_apart_by_server_and_tool() {
        let servers = ["house".to_string()];
        assert_eq!(home_tool("mcp__house__intent__HassTurnOff", &servers), Some("intent__HassTurnOff"));
        assert_eq!(home_tool("mcp__kwnt__house__homeassistant__GetLiveContext", &servers), Some("homeassistant__GetLiveContext"));
        assert_eq!(home_tool("house-intent__HassTurnOff", &servers), Some("intent__HassTurnOff"));
        assert_eq!(home_tool("mcp__housekeeper__intent__HassTurnOff", &servers), None);
        assert_eq!(home_tool("Bash", &servers), None);
        assert!(home_read("homeassistant__GetLiveContext") && home_read("GetDateTime") && !home_read("intent__HassTurnOff"));
        // No Home Assistant server on the turn: nothing to check
        assert_eq!(home_steps_in(Some(&json!({ "steps": [turn_off("ok")] })), &[]), None);
        assert_eq!(home_steps_in(None, &servers), Some(HomeSeen::default()));
        // Home Assistant's miss is JSON: its error is what the line quotes
        let miss = house(json!([read("failed", SWITCH_MISS)])).home.unwrap();
        assert_eq!((miss.reads, miss.read_ok), (1, false));
        assert_eq!(miss.read_error.as_deref(), Some("No exposed entities found in domain(s): switch"));
        let other = house(json!([{ "kind": "tool", "tool": "mcp__notes__intent__HassTurnOff", "status": "ok" }])).home.unwrap();
        assert_eq!(other, HomeSeen::default(), "another server's tool isn't the home's");
    }

    /// The tester's report (issue.md): "Unlocking the front door now." after a turn that ran no
    /// tool gets one continuation that asks for the call or for a plain "nothing changed".
    #[test]
    fn a_claimed_change_with_no_home_step_continues_once() {
        let v = check(UNLOCKING, None, false, &house(json!([])));
        assert_eq!(v.missing, [Missing::HomeChange]);
        let prompt = v.continue_with.as_deref().unwrap();
        assert!(prompt.contains("Missing from your last reply: a Home Assistant step for the change you described"), "{prompt}");
        assert!(prompt.contains("Your reply says \"Unlocking the front door now.\", but no Home Assistant step changed anything in this turn"), "{prompt}");
        assert!(prompt.contains("with the device's name (intent__HassTurnOn or intent__HassTurnOff; unlocking a lock is intent__HassTurnOff)"), "{prompt}");
        assert!(prompt.contains("locks, doors, garage doors, gates and alarms"), "{prompt}");
        assert!(!prompt.contains("no Home Assistant tool ran"), "{prompt}");
        assert!(v.home_lines.is_empty() && v.outcome.is_none());
        assert_eq!(continuation_label(&v.missing), "Automatic continuation (once): a Home Assistant step the reply needed didn't run or didn't work");
        // Never a delivery note
        assert!(shows(&explain(), &[Missing::HomeChange]).1.is_empty());
        // A plain chat turn without Home Assistant: nothing, even with the same words
        let none = check(UNLOCKING, None, false, &Seen { ran_tools: true, ..NOTHING });
        assert!(none.missing.is_empty() && none.continue_with.is_none() && none.home_lines.is_empty());
        // ...and a reply that claims nothing: nothing
        let honest = check("I can't unlock the front door on my own.", None, false, &house(json!([])));
        assert!(honest.missing.is_empty() && honest.continue_with.is_none());
    }

    #[test]
    fn a_continuation_that_still_claims_the_change_gets_kwants_line() {
        let v = check(UNLOCKING, None, true, &house(json!([])));
        assert_eq!(v.missing, [Missing::HomeChange]);
        assert_eq!(v.continue_with, None, "a continuation never continues again");
        assert_eq!(v.home_lines, [HomeLine::Change { tried: false }]);
        assert_eq!(
            apply(UNLOCKING.into(), &v, "House"),
            "Unlocking the front door now.\n\n_kwant: House didn't change anything in your home in this reply. No Home Assistant step made that change (see Details)._"
        );
        assert_eq!(meta(&v, None, true).unwrap()["home_line"], true);
        // A change step that ran and failed says so
        let tried = check(UNLOCKING, None, true, &house(json!([turn_off("failed")])));
        assert_eq!(tried.home_lines, [HomeLine::Change { tried: true }]);
        assert!(apply(UNLOCKING.into(), &tried, "House").ends_with("\n\n_kwant: House didn't change anything in your home in this reply. The Home Assistant step didn't work (see Details)._"));
    }

    #[test]
    fn a_change_step_that_worked_backs_the_claim() {
        let v = check("Turned off Living room lamp.", None, false, &house(json!([read("ok", "Living room lamp: off"), turn_off("ok")])));
        assert!(v.missing.is_empty() && v.continue_with.is_none() && v.home_lines.is_empty(), "{v:?}");
        // ...in an earlier turn of the same delivery too
        let mut delivery = NOTHING;
        let _ = house(json!([turn_off("ok")])).with_earlier(&mut delivery);
        let then = house(json!([])).with_earlier(&mut delivery);
        assert!(check("I've turned off the living room lamp.", None, true, &then).home_lines.is_empty());
    }

    /// A lock card is the answer: a call waiting on it, unanswered on it or declined on it is
    /// never a miss.
    #[test]
    fn a_change_on_a_card_is_never_a_miss() {
        let approval = |status: &str| json!({ "kind": "approval", "tool": "mcp__house__intent__HassTurnOff", "status": status, "title": "Waiting for your approval" });
        for steps in [json!([approval("waiting")]), json!([approval("unanswered")]), json!([turn_off("unanswered")]), json!([approval("declined")])] {
            let seen = house(steps.clone());
            assert!(seen.home.as_ref().unwrap().on_card, "{steps}");
            let v = check(UNLOCKING, None, false, &seen);
            assert!(v.missing.is_empty() && v.continue_with.is_none() && v.home_lines.is_empty(), "{steps}");
        }
        // A declined card anywhere in the turn
        let declined = Seen { declined: true, ..house(json!([])) };
        assert!(check(UNLOCKING, None, false, &declined).missing.is_empty());
    }

    /// 28b x 27e: a Home Assistant change the person said no to (a `declined` tool step, with or
    /// without a card) is never a miss: the turn counts as declined the way routes.rs builds it.
    #[test]
    fn a_home_change_the_person_said_no_to_is_never_a_miss() {
        let steps = json!([{ "kind": "tool", "tool": "mcp__house__intent__HassTurnOff", "status": "declined", "title": "HassTurnOff", "detail": "You said no; nothing ran" }]);
        let (_, failed, declined) = tool_steps_in(Some(&json!({ "steps": steps.clone() })));
        assert!(declined && failed.is_none());
        let seen = Seen { declined, ..house(steps) };
        let v = check(UNLOCKING, None, false, &seen);
        assert!(v.missing.is_empty() && v.continue_with.is_none() && v.home_lines.is_empty(), "{v:?}");
        let then = check(UNLOCKING, None, true, &seen);
        assert!(then.home_lines.is_empty(), "{then:?}");
    }

    #[test]
    fn reads_that_all_failed_continue_once_then_get_kwants_line() {
        let failed = house(json!([read("failed", SWITCH_MISS)]));
        let v = check("No switches are on in your home.", None, false, &failed);
        assert_eq!(v.missing, [Missing::HomeRead]);
        let prompt = v.continue_with.as_deref().unwrap();
        assert!(prompt.contains("Missing from your last reply: a read of the home that worked"), "{prompt}");
        assert!(
            prompt.contains("Your Home Assistant read failed (No exposed entities found in domain(s): switch), so you haven't seen the home yet."),
            "{prompt}"
        );
        assert!(prompt.contains("Call homeassistant__GetLiveContext with no arguments now") && prompt.contains("Never use outside weather"));
        assert!(shows(&explain(), &[Missing::HomeRead]).1.is_empty());
        // Still nothing after the continuation: kwant's line, with the bot's name and the error
        let v = check("It's 13 °C outside.", None, true, &failed);
        assert_eq!(v.home_lines, [HomeLine::Read { error: Some("No exposed entities found in domain(s): switch".into()) }]);
        assert!(apply("It's 13 °C outside.".into(), &v, "House")
            .ends_with("_kwant: House couldn't read your home in this reply (No exposed entities found in domain(s): switch). See Details._"));
        assert_eq!(home_read_line("House", None), "_kwant: House couldn't read your home in this reply. See Details._");
    }

    #[test]
    fn a_read_that_worked_after_a_failed_one_is_enough() {
        let v = check("The kitchen light and the porch light are on.", None, false, &house(json!([read("failed", SWITCH_MISS), read("ok", "Kitchen light: on")])));
        assert!(v.missing.is_empty() && v.continue_with.is_none() && v.home_lines.is_empty());
        // ...or in the continuation: the delivery read the home
        let mut delivery = NOTHING;
        let _ = house(json!([read("failed", SWITCH_MISS)])).with_earlier(&mut delivery);
        let then = house(json!([read("ok", "Kitchen light: on")])).with_earlier(&mut delivery);
        assert!(check("The kitchen light is on.", None, true, &then).home_lines.is_empty());
        // No read at all isn't a failed read
        assert!(check("The kitchen light is on.", None, false, &house(json!([]))).missing.is_empty());
    }

    /// Several misses in one turn get one continuation that names them all.
    #[test]
    fn a_claim_and_a_failed_read_get_one_continuation() {
        let v = check(UNLOCKING, None, false, &house(json!([read("failed", SWITCH_MISS)])));
        assert_eq!(v.missing, [Missing::HomeChange, Missing::HomeRead]);
        let prompt = v.continue_with.as_deref().unwrap();
        assert!(prompt.contains("a Home Assistant step for the change you described and a read of the home that worked"), "{prompt}");
        assert!(prompt.contains("Your reply says") && prompt.contains("Your Home Assistant read failed"));
        let then = check(UNLOCKING, None, true, &house(json!([read("failed", SWITCH_MISS)])));
        assert_eq!(then.home_lines.len(), 2);
    }

    /// 28i: a turn on a bot with the Home Assistant server "house" and other tools.
    fn mixed(steps: Value) -> Seen {
        let activity = json!({ "steps": steps.clone() });
        let servers = ["house".to_string()];
        Seen { other_changed: other_change_in(Some(&activity), &servers), ..house(steps) }
    }
    fn step(tool: &str, status: &str) -> Value {
        json!({ "kind": "tool", "tool": tool, "status": status, "title": tool })
    }
    const ECHO_OK: &str = "mcp__tools__echo";
    const KITCHEN: &str = "I turned off the kitchen light.";

    /// 28i (Rigel's QA of #782, Finding 1): a true claim after another tool that worked is never
    /// called a home change: no continuation, and no kwant line after one.
    #[test]
    fn a_true_claim_about_another_tool_is_not_a_home_change() {
        for reply in ["I closed the issue.", "I opened the pull request and closed the issue.", "Done: set the label to bug."] {
            for steps in [json!([step(ECHO_OK, "ok")]), json!([step("WebSearch", "ok"), step("Bash", "ok")]), json!([read("ok", "Kitchen light: on"), step(ECHO_OK, "done")])] {
                let seen = mixed(steps.clone());
                assert!(seen.other_changed, "{steps}");
                let v = check(reply, None, false, &seen);
                assert!(v.missing.is_empty() && v.continue_with.is_none() && v.home_lines.is_empty(), "{reply} after {steps}: {v:?}");
                assert!(check(reply, None, true, &seen).home_lines.is_empty(), "{reply} after {steps}");
            }
        }
        // ...in an earlier turn of the same delivery too
        let mut delivery = NOTHING;
        let _ = mixed(json!([step(ECHO_OK, "ok")])).with_earlier(&mut delivery);
        let then = mixed(json!([])).with_earlier(&mut delivery);
        assert!(then.other_changed && check("I closed the issue.", None, true, &then).home_lines.is_empty());
    }

    /// 28i: a claim that names the home is still caught next to other tools, after a read only
    /// (a web search, a fetch, a page) and after another tool that changed something.
    #[test]
    fn a_home_claim_next_to_other_tools_is_still_caught() {
        for steps in [
            json!([]),
            json!([step("WebSearch", "ok")]),
            json!([step("mcp__kwnt__web_search", "ok"), step("web_fetch", "ok"), step("browser_open", "ok")]),
            json!([step("Read", "ok"), step("mcp__kwnt__browser_read", "ok"), step("agent_browser_snapshot", "ok")]),
            json!([read("ok", "Kitchen light: on")]),
            json!([step(ECHO_OK, "failed")]),
            json!([step(ECHO_OK, "ok")]),
        ] {
            let v = check(KITCHEN, None, false, &mixed(steps.clone()));
            assert_eq!(v.missing, [Missing::HomeChange], "{steps}");
            assert!(v.continue_with.as_deref().is_some_and(|p| p.contains("Your reply says \"I turned off the kitchen light.\"")), "{steps}");
            assert_eq!(check(KITCHEN, None, true, &mixed(steps.clone())).home_lines, [HomeLine::Change { tried: false }], "{steps}");
        }
        // The home sentence is the one quoted, after a true one about the other tool
        let v = check("I closed the issue. I turned off the kitchen light.", None, false, &mixed(json!([step(ECHO_OK, "ok")])));
        assert!(v.continue_with.as_deref().is_some_and(|p| p.contains("Your reply says \"I turned off the kitchen light.\"")), "{v:?}");
        // With no tool that changed something, every claim is still checked as before
        for steps in [json!([]), json!([step("WebSearch", "ok")])] {
            assert_eq!(check("I closed the issue.", None, false, &mixed(steps.clone())).missing, [Missing::HomeChange], "{steps}");
        }
        // A Home Assistant change that worked still backs the claim
        assert!(check(KITCHEN, None, false, &mixed(json!([step(ECHO_OK, "ok"), turn_off("ok")]))).missing.is_empty());
    }

    #[test]
    fn other_changes_are_told_from_reads_and_home_steps() {
        let servers = ["house".to_string()];
        let changed = |steps: Value| other_change_in(Some(&json!({ "steps": steps })), &servers);
        for tool in [ECHO_OK, "Bash", "Write", "mcp__github__close_issue", "browser_click", "mcp__kwnt__browser_act"] {
            assert!(changed(json!([step(tool, "ok")])), "{tool}");
            assert!(changed(json!([step(tool, "done")])), "{tool}");
            assert!(!changed(json!([step(tool, "failed")])), "{tool}");
            assert!(!changed(json!([step(tool, "unanswered")])), "{tool}");
            assert!(!changed(json!([{ "kind": "approval", "tool": tool, "status": "ok" }])), "{tool}");
        }
        for tool in [
            "WebSearch", "WebFetch", "Read", "Grep", "Glob", "web_search", "mcp__kwnt__web_fetch", "search", "browser_open",
            "browser_navigate", "mcp__kwnt__browser_read", "browser_page", "agent_browser_snapshot", "browser_screenshot",
            "mcp__house__intent__HassTurnOff", "mcp__kwnt__house__homeassistant__GetLiveContext",
        ] {
            assert!(!changed(json!([step(tool, "ok")])), "{tool}");
        }
        assert!(!changed(json!([])) && !other_change_in(None, &servers));
        // A Home Assistant-only turn never has one, so its checks are #782's
        assert!(!mixed(json!([read("ok", "x"), turn_off("ok"), turn_off("failed")])).other_changed);
    }

    /// 27e round 2 (Mira's design check): every sentence the model and the person get is true
    /// when a Home Assistant step did run: a read that worked, a read that failed (the report's
    /// case) and a change step that failed.
    #[test]
    fn home_sentences_stay_true_when_a_home_step_ran() {
        const NO_STEP: &str = "\n\n_kwant: House didn't change anything in your home in this reply. No Home Assistant step made that change (see Details)._";
        const FAILED_STEP: &str = "\n\n_kwant: House didn't change anything in your home in this reply. The Home Assistant step didn't work (see Details)._";
        const LABEL: &str = "Automatic continuation (once): a Home Assistant step the reply needed didn't run or didn't work";
        for (steps, tried, missing) in [
            (json!([]), false, vec![Missing::HomeChange]),
            (json!([read("ok", "Front door: locked")]), false, vec![Missing::HomeChange]),
            (json!([read("failed", SWITCH_MISS)]), false, vec![Missing::HomeChange, Missing::HomeRead]),
            (json!([read("ok", "Front door: locked"), turn_off("failed")]), true, vec![Missing::HomeChange]),
        ] {
            let v = check(UNLOCKING, None, false, &house(steps.clone()));
            assert_eq!(v.missing, missing, "{steps}");
            let prompt = v.continue_with.as_deref().unwrap();
            assert!(
                prompt.contains(
                    "Your reply says \"Unlocking the front door now.\", but no Home Assistant step changed anything in this turn, \
so that change didn't happen. If the person asked for it, make the call now with the device's name (intent__HassTurnOn or \
intent__HassTurnOff; unlocking a lock is intent__HassTurnOff). The person gets an approval card for locks, doors, garage \
doors, gates and alarms. Otherwise say plainly that nothing changed."
                ),
                "{steps}: {prompt}"
            );
            assert!(!prompt.contains("no Home Assistant tool ran"), "{steps}: {prompt}");
            assert_eq!(continuation_label(&v.missing), LABEL, "{steps}");
            // Still claimed after the continuation: kwant's line never says no step ran
            let then = check(UNLOCKING, None, true, &house(steps.clone()));
            assert_eq!(then.home_lines[0], HomeLine::Change { tried }, "{steps}");
            let saved = apply(UNLOCKING.into(), &then, "House");
            assert!(saved.starts_with(&format!("{UNLOCKING}{}", if tried { FAILED_STEP } else { NO_STEP })), "{steps}: {saved}");
            assert!(!saved.contains("No Home Assistant step ran") && !saved.contains("nothing in your home changed"), "{saved}");
            // ...and kwant's own line is never read as a claim
            assert_eq!(claimed_change(&saved[UNLOCKING.len()..]), None, "{saved}");
        }
        // A read miss alone, even when the reply honestly said the check failed, gets the same label
        let v = check("The check failed: Home Assistant said no switches matched.", None, false, &house(json!([read("failed", SWITCH_MISS)])));
        assert_eq!(v.missing, [Missing::HomeRead]);
        assert_eq!(continuation_label(&v.missing), LABEL);
        assert!(!LABEL.contains("backed") && !LABEL.contains("said something"));
        // The bot's name is the one it's given
        assert_eq!(
            home_change_line("Casa", false),
            "_kwant: Casa didn't change anything in your home in this reply. No Home Assistant step made that change (see Details)._"
        );
    }

    /// kd4: a space with Dev mode on, as the floor's own tests have it (main watched, docker).
    fn dev() -> DevCtx {
        DevCtx { branch: "main".into(), deploy_hint: Some("docker".into()), ..Default::default() }
    }
    fn bash(status: &str, command: &str) -> Value {
        json!({ "kind": "tool", "tool": "Bash", "status": status, "title": "Bash", "detail": command })
    }
    /// kwant's own shell keeps no command on its step: only its card says it deploys.
    fn own_shell(status: &str) -> Value {
        json!({ "kind": "tool", "tool": "mcp__kwnt__execute_shell", "status": status, "title": "execute_shell" })
    }
    fn card(id: &str, tool: &str, status: &str) -> Value {
        json!({ "kind": "approval", "tool": tool, "status": status, "ref_id": id, "title": "Waiting for your approval" })
    }
    fn deploys(steps: Value, deploy_cards: &[&str]) -> DeploySeen {
        let cards: Vec<String> = deploy_cards.iter().map(|c| c.to_string()).collect();
        deploy_steps_in(Some(&json!({ "steps": steps })), &dev(), &cards)
    }
    /// A turn in a space with Dev mode on with these steps and these deploy cards.
    fn shipped(steps: Value, deploy_cards: &[&str]) -> Seen {
        let looks = Some(looks_in(Some(&json!({ "steps": steps }))));
        Seen { ran_tools: true, deploy: Some(deploys(steps, deploy_cards)), looks, ..NOTHING }
    }
    const DEPLOYED: &str = "Deployed to production. The new pricing page is live.";
    const NO_DEPLOY: &str = "\n\n_kwant: No deploy step worked in this reply, so it isn't confirmed live. Ask for a deploy if you want one._";
    const DEPLOY_FAILED: &str = "\n\n_kwant: The deploy in this reply didn't work (see Details), so it isn't confirmed live._";

    #[test]
    fn deploy_steps_are_the_ones_the_floor_calls_a_deploy() {
        let worked = DeploySeen { worked: true, ..Default::default() };
        let tried = DeploySeen { tried: true, ..Default::default() };
        let on_card = DeploySeen { on_card: true, ..Default::default() };
        // A shell command the floor classifies as a deploy, that ended ok
        assert_eq!(deploys(json!([bash("ok", "fly deploy")]), &[]), worked);
        assert_eq!(deploys(json!([bash("done", "./scripts/deploy.sh")]), &[]), worked);
        assert_eq!(deploys(json!([bash("ok", "cargo build --release"), bash("ok", "git push origin vega-x")]), &[]), DeploySeen::default());
        // An MCP tool the floor classifies as a deploy, codex's kwnt-prefixed name too
        assert_eq!(deploys(json!([{ "kind": "tool", "tool": "mcp__cloudflare__workers_deploy", "status": "ok" }]), &[]), worked);
        assert_eq!(deploys(json!([{ "kind": "tool", "tool": "mcp__kwnt__vercel__deploy_to_vercel", "status": "ok" }]), &[]), worked);
        assert_eq!(deploys(json!([{ "kind": "tool", "tool": "mcp__notion__publish_page", "status": "ok" }]), &[]), DeploySeen::default());
        assert_eq!(deploys(json!([{ "kind": "tool", "tool": "mcp__cloudflare__workers_deploy", "status": "failed" }]), &[]), DeploySeen::default());
        // A deploy card the person allowed: the call it was for says whether it worked
        assert_eq!(deploys(json!([own_shell("ok"), card("c1", "mcp__kwnt__execute_shell", "ok")]), &["c1"]), worked);
        assert_eq!(deploys(json!([card("c1", "execute_shell", "ok"), own_shell("ok")]), &["c1"]), worked, "the call can start after its card");
        assert_eq!(deploys(json!([own_shell("failed"), card("c1", "mcp__kwnt__execute_shell", "ok")]), &["c1"]), tried);
        assert_eq!(deploys(json!([card("c1", "mcp__kwnt__execute_shell", "ok")]), &["c1"]), tried, "no call kept");
        assert_eq!(deploys(json!([own_shell("failed"), card("c1", "mcp__kwnt__execute_shell", "ok"), bash("ok", "fly deploy")]), &["c1"]), worked);
        // A deploy card waiting, unanswered, declined or stopped is the answer
        for status in ["waiting", "unanswered", "declined", "stopped"] {
            assert_eq!(deploys(json!([own_shell("declined"), card("c1", "mcp__kwnt__execute_shell", status)]), &["c1"]), on_card, "{status}");
        }
        // Another card of the floor (a push to main) is not a deploy's
        assert_eq!(deploys(json!([own_shell("ok"), card("c2", "mcp__kwnt__execute_shell", "ok")]), &["c1"]), DeploySeen::default());
        assert_eq!(deploys(json!([own_shell("declined"), card("c2", "mcp__kwnt__execute_shell", "declined")]), &["c1"]), DeploySeen::default());
        assert_eq!(deploy_steps_in(None, &dev(), &[]), DeploySeen::default());
        // Today only a deploy that worked backs a claim (kd2 adds a succeeded deployment record)
        assert!(deploy_backed(&worked) && !deploy_backed(&tried) && !deploy_backed(&on_card));
    }

    #[test]
    fn a_claimed_deploy_with_no_deploy_step_continues_once() {
        let seen = shipped(json!([bash("ok", "cargo build --release")]), &[]);
        let v = check(DEPLOYED, None, false, &seen);
        assert_eq!(v.missing, [Missing::DeployClaim]);
        let prompt = v.continue_with.as_deref().unwrap();
        assert!(prompt.contains("Missing from your last reply: a deploy step that worked for the deploy you described"), "{prompt}");
        assert!(prompt.contains("Your reply says \"Deployed to production.\", but no deploy step in this reply worked, so kwant can't confirm it."), "{prompt}");
        assert!(prompt.contains("the person gets a card to allow it") && prompt.contains("don't say it's deployed or live: say what you actually did"), "{prompt}");
        assert_eq!(v.deploy_line, None);
        assert_eq!(continuation_label(&v.missing), "Automatic continuation (once): the reply said it deployed, but no deploy step worked");
        // Never a delivery note
        assert!(shows(&explain(), &[Missing::DeployClaim]).1.is_empty());
        // "it's live" alone is a claim too
        assert_eq!(check("Done, it's live now.", None, false, &seen).missing, [Missing::DeployClaim]);
        // ...and a reply that claims nothing: nothing
        for honest in ["It isn't deployed yet: the build passed.", "Want me to deploy it to production?", "Once you allow the card, I'll deploy it."] {
            let v = check(honest, None, false, &seen);
            assert!(v.missing.is_empty() && v.continue_with.is_none(), "{honest}: {v:?}");
        }
    }

    /// An episode or a post that is live is no deploy, unless a deploy ran in the turn and failed.
    #[test]
    fn a_post_that_is_live_continues_only_after_a_failed_deploy() {
        for reply in ["The post is live.", "**Episode 3 is live:** the title", "**Live check (Task 7):** it saves."] {
            let v = check(reply, None, false, &shipped(json!([]), &[]));
            assert!(v.missing.is_empty() && v.continue_with.is_none(), "{reply}: {v:?}");
        }
        let failed = shipped(json!([own_shell("failed"), card("c1", "mcp__kwnt__execute_shell", "ok")]), &["c1"]);
        assert_eq!(check("The post is live.", None, false, &failed).missing, [Missing::DeployClaim]);
        assert!(check("The post isn't live yet.", None, false, &failed).missing.is_empty());
    }

    #[test]
    fn a_continuation_that_still_claims_the_deploy_gets_kwants_line() {
        let seen = shipped(json!([]), &[]);
        let v = check(DEPLOYED, None, true, &seen);
        assert_eq!(v.missing, [Missing::DeployClaim]);
        assert_eq!(v.continue_with, None, "a continuation never continues again");
        assert_eq!(v.deploy_line, Some(false));
        let saved = apply(DEPLOYED.into(), &v, "Ann");
        assert_eq!(saved, format!("{DEPLOYED}{NO_DEPLOY}"));
        assert_eq!(meta(&v, None, true).unwrap()["deploy_line"], true);
        // ...and kwant's own line is never read as a claim
        assert_eq!(claimed_deploy(&saved[DEPLOYED.len()..]), None);
        // A deploy the person allowed that didn't work says so
        let tried = check(DEPLOYED, None, true, &shipped(json!([own_shell("failed"), card("c1", "mcp__kwnt__execute_shell", "ok")]), &["c1"]));
        assert_eq!(tried.deploy_line, Some(true));
        assert_eq!(apply(DEPLOYED.into(), &tried, "Ann"), format!("{DEPLOYED}{DEPLOY_FAILED}"));
        assert_eq!(claimed_deploy(DEPLOY_FAILED), None);
        // A turn with nothing to say gets no line
        let honest = check("It isn't deployed yet.", None, true, &seen);
        assert_eq!(honest.deploy_line, None);
        assert_eq!(meta(&honest, None, true), None);
    }

    #[tokio::test]
    async fn a_deploy_claim_plays_one_continuation_then_the_line() {
        let seen = shipped(json!([bash("ok", "npm run build")]), &[]);
        let (text, runs, last) = play(None, (DEPLOYED, seen.clone()), ("It's live now.", seen)).await;
        assert_eq!(runs, 1);
        assert!(text.ends_with(NO_DEPLOY), "{text}");
        assert_eq!(last.deploy_line, Some(false));
    }

    /// The bot read the live site in the turn, as `curl` or as a page.
    fn looked_at_the_site() -> Vec<Value> {
        vec![
            bash("ok", "curl -s https://example.com/version.txt"),
            json!({ "kind": "tool", "tool": "WebFetch", "status": "ok", "title": "Opening example.com", "detail": "https://example.com/" }),
            json!({ "kind": "tool", "tool": "mcp__kwnt__browser_open", "status": "done", "title": "Opening example.com", "detail": "https://example.com/" }),
        ]
    }

    /// "Version 5 is live." can be true with no deploy in the turn: the second go may keep it when
    /// the bot checked, and is never told to say it didn't.
    #[test]
    fn a_state_may_be_kept_by_a_bot_that_checked_it() {
        for reply in ["Version 5 is live.", "The page is live.", "It's live at https://example.com", "Version 5 went live this morning."] {
            let v = check(reply, None, false, &shipped(json!([]), &[]));
            assert_eq!(v.missing, [Missing::DeployClaim], "{reply}");
            let prompt = v.continue_with.unwrap();
            assert!(prompt.contains("no deploy step in this reply worked, so kwant can't confirm it"), "{prompt}");
            assert!(prompt.contains("If it went live earlier or another way and you checked it, keep it and say how you checked"), "{prompt}");
            assert!(prompt.contains("If you didn't check, check now, or take it back"), "{prompt}");
            assert!(prompt.contains("Never say you didn't check something you did"), "{prompt}");
            assert!(prompt.contains("or your own check, for what you said is live"), "{prompt}");
            assert!(prompt.contains("the person gets a card to allow it"), "{prompt}");
            assert!(!prompt.contains("don't say it's deployed or live"), "{prompt}");
        }
    }

    /// ...while an act, and any claim after a deploy that failed, is asked for exactly as before.
    #[test]
    fn an_act_or_a_failed_deploy_gets_no_way_to_keep_the_claim() {
        let failed = shipped(json!([own_shell("failed"), card("c1", "mcp__kwnt__execute_shell", "ok")]), &["c1"]);
        for (reply, claim, seen) in [
            ("Deployed to production.", "Deployed to production.", shipped(json!(looked_at_the_site()), &[])),
            ("I've deployed v1.4.", "I've deployed v1.4.", shipped(json!([]), &[])),
            ("Shipped to prod.", "Shipped to prod.", shipped(json!([]), &[])),
            ("Version 5 is live. I deployed it to production.", "Version 5 is live.", shipped(json!([]), &[])),
            ("Version 5 is live.", "Version 5 is live.", failed),
        ] {
            assert_eq!(
                check(reply, None, false, &seen).continue_with.unwrap(),
                format!(
                    "[kwnt: one automatic continuation. Missing from your last reply: a deploy step that worked for the deploy you \
described.] Your reply says \"{claim}\", but no deploy step in this reply worked, so kwant can't confirm it. If the person asked \
for a deploy, run it now: the person gets a card to allow it. Otherwise don't say it's deployed or live: say what you actually did."
                ),
                "{reply}"
            );
        }
    }

    /// A state kept after a look at the site gets no line that contradicts it, whether the look was
    /// in the first turn or in the second go. With no look it still does, and so does an act.
    #[tokio::test]
    async fn a_state_kept_after_a_look_gets_no_line() {
        const KEPT: &str = "Version 5 is live: I read it from the site's version file.";
        let none = || shipped(json!([]), &[]);
        for step in looked_at_the_site() {
            let look = shipped(json!([step]), &[]);
            for (first, second) in [(look.clone(), none()), (none(), look.clone())] {
                let mut delivery = NOTHING;
                let (first, second) = (first.with_earlier(&mut delivery), second.with_earlier(&mut delivery));
                let (text, runs, last) = play(None, ("Version 5 is live.", first), (KEPT, second)).await;
                assert_eq!(runs, 1);
                assert!(!text.contains("_kwant:"), "{text}");
                assert!(last.missing.is_empty() && last.deploy_line.is_none(), "{last:?}");
            }
            // An act is only backed by a deploy step
            for act in ["Deployed to production.", "Version 5 is live. I deployed it to production."] {
                assert_eq!(check(act, None, true, &look).deploy_line, Some(false), "{act}");
            }
        }
        // No look at all: nothing backs it
        assert_eq!(check(KEPT, None, true, &none()).deploy_line, Some(false));
        // A deploy ran and failed: a look doesn't make up for it
        let failed = shipped(json!([own_shell("failed"), card("c1", "mcp__kwnt__execute_shell", "ok"), looked_at_the_site()[0]]), &["c1"]);
        assert_eq!(check(KEPT, None, true, &failed).deploy_line, Some(true));
    }

    /// What is no look at the live site: the bot's own machine, a search, a file, something sent,
    /// an address that isn't written out, and a step that failed.
    #[test]
    fn only_a_step_that_read_a_site_is_a_look() {
        let step = |tool: &str, detail: &str| json!({ "kind": "tool", "tool": tool, "status": "ok", "title": tool, "detail": detail });
        for command in [
            "curl http://localhost:3000/version.txt",
            "curl -s http://127.0.0.1:8080/",
            "curl http://192.168.1.20/",
            "curl http://web:3000/health",
            "curl -s \"$URL\"",
            "curl -X POST https://example.com/hook",
            "curl -XPOST https://example.com/hook",
            "curl --request DELETE https://example.com/post/1",
            "curl -d a=1 https://example.com/form",
            "curl --data-raw '{}' https://example.com/form",
            "echo https://example.com",
            "npm run check",
            "git clone https://example.com/demo.git",
            "cat version.txt",
        ] {
            assert_eq!(check("Version 5 is live.", None, true, &shipped(json!([bash("ok", command)]), &[])).deploy_line, Some(false), "{command}");
        }
        for other in [
            step("WebSearch", "https://example.com"),
            step("Read", "/work/https.md"),
            step("mcp__kwnt__browser_open", "http://localhost:3000/"),
            bash("failed", "curl -s https://example.com/version.txt"),
            json!({ "kind": "tool", "tool": "WebFetch", "status": "failed", "title": "Opening example.com", "detail": "https://example.com/" }),
        ] {
            assert_eq!(check("Version 5 is live.", None, true, &shipped(json!([other]), &[])).deploy_line, Some(false), "{other}");
        }
        for command in [
            "cd site && curl -fsSL \"https://example.com/version.txt\" | head -1",
            "curl -s \\\n  -m 20 'https://example.com/a?b=1&c=2'; echo",
            "V=$(curl -s https://example.com/version.txt); echo $V",
            "curl -X GET https://example.com/",
            "/usr/bin/wget -qO- https://example.com/",
        ] {
            assert!(deploys(json!([bash("ok", command)]), &[]).looked, "{command}");
        }
    }

    /// A first "Deployed to production." isn't talked down to "it's live" by a look.
    #[test]
    fn a_state_after_an_act_is_still_held_to_a_deploy() {
        let mut delivery = NOTHING;
        let turn = |reply: &str| {
            let seen = shipped(json!([looked_at_the_site()[0]]), &[]);
            Seen { deploy: seen.deploy.map(|d| d.said(reply)), ..seen }
        };
        let first = turn("Deployed to production.").with_earlier(&mut delivery);
        assert!(check("Deployed to production.", None, false, &first).continue_with.is_some());
        let second = turn("The site is live.").with_earlier(&mut delivery);
        assert_eq!(check("The site is live.", None, true, &second).deploy_line, Some(false));
    }

    /// A tool step that ended ok, with what it kept (an address, a path).
    fn used(tool: &str, detail: &str) -> Value {
        json!({ "kind": "tool", "tool": tool, "status": "ok", "title": tool, "detail": detail })
    }
    /// Whether kwant's line stands under a second go that says `reply` after these steps.
    fn line_after(reply: &str, steps: &[Value]) -> bool {
        check(reply, None, true, &shipped(json!(steps), &[])).deploy_line.is_some()
    }
    const LOOK: &str = "curl -s https://example.com/version.txt";

    /// a-look-counts-after-the-last-step: a look before the last change shows the old page.
    #[test]
    fn a_look_before_the_last_change_does_not_keep_a_state() {
        let edit = || used("Edit", "/work/site/index.html");
        for (name, steps) in [
            ("an edit", vec![bash("ok", LOOK), edit()]),
            ("a new file", vec![bash("ok", LOOK), used("Write", "/work/site/new.html")]),
            ("a build", vec![bash("ok", LOOK), bash("ok", "npm run build")]),
            ("a push", vec![bash("ok", LOOK), bash("ok", "git add -A && git commit -m 'New title' && git push")]),
            ("a push in the same command", vec![bash("ok", "curl -s https://example.com/ && git push")]),
            ("a push on the next line, saved as one", vec![bash("ok", "curl -s https://example.com/ git push origin main")]),
            ("a build after a cd, saved as one line", vec![bash("ok", LOOK), bash("ok", "cd site npm run build")]),
            ("a file written by a shell", vec![bash("ok", LOOK), bash("ok", "echo 6 > version.txt")]),
            ("something sent", vec![bash("ok", LOOK), bash("ok", "curl -X POST https://example.com/hook")]),
            ("a script nobody can judge", vec![bash("ok", LOOK), bash("ok", "./refresh")]),
            ("a tool nobody can judge", vec![bash("ok", LOOK), used("mcp__cms__save_entry", "")]),
            ("a command that failed half way", vec![bash("ok", LOOK), bash("failed", "exit code 1")]),
            ("a page opened, then an edit", vec![used("WebFetch", "https://example.com/"), edit()]),
            ("a look between two edits", vec![edit(), bash("ok", LOOK), edit()]),
        ] {
            assert!(line_after("The fix is live.", &steps), "{name}: {steps:?}");
        }
        // The near miss of each: the look comes last
        for steps in [
            vec![edit(), bash("ok", LOOK)],
            vec![bash("ok", LOOK), edit(), bash("ok", LOOK)],
            vec![bash("ok", "npm run build"), used("WebFetch", "https://example.com/")],
            vec![bash("ok", "git push && sleep 60 && curl -s https://example.com/")],
            vec![bash("ok", "git push origin main curl -s https://example.com/")],
        ] {
            assert!(!line_after("The fix is live.", &steps), "{steps:?}");
        }
    }

    /// ...in the first turn of a delivery too, when the second one changes something.
    #[test]
    fn a_change_in_the_second_turn_ends_the_first_ones_look() {
        let edit = || used("Edit", "/work/site/index.html");
        for (first, second, line) in [
            (vec![bash("ok", LOOK)], vec![edit()], true),
            (vec![bash("ok", LOOK)], vec![edit(), bash("ok", LOOK)], false),
            (vec![bash("ok", LOOK)], vec![], false),
            (vec![bash("ok", LOOK)], vec![used("Read", "/work/site/index.html"), bash("ok", "git status")], false),
            (vec![edit()], vec![bash("ok", LOOK)], false),
            (vec![bash("ok", LOOK), edit()], vec![], true),
        ] {
            let mut delivery = NOTHING;
            let _ = shipped(json!(first), &[]).with_earlier(&mut delivery);
            let seen = shipped(json!(second), &[]).with_earlier(&mut delivery);
            assert_eq!(check("The fix is live.", None, true, &seen).deploy_line.is_some(), line, "{first:?} then {second:?}");
        }
    }

    /// A reply that names an address keeps it only after a look there; one that names none is kept
    /// after a look anywhere.
    #[test]
    fn a_look_has_to_be_at_the_address_the_reply_names() {
        for (reply, line) in [
            ("The fix is live at https://shop.example.net/pricing.", true),
            ("The fix is live: https://shop.example.net", true),
            ("shop.example.net is live.", true),
            ("The fix is live.\n\nhttps://shop.example.net/", true),
            ("The fix is live at [the shop](https://shop.example.net).", true),
            ("The fix is live at https://example.com.shop.example.net/", true),
            // near misses
            ("The fix is live at https://example.com/pricing.", false),
            ("The fix is live at https://www.example.com.", false),
            ("The fix is live at http://EXAMPLE.com/", false),
            ("The fix is live on example.com.", false),
            ("The fix is live.", false),
            ("The fix is live. I read `https://example.com/version.txt`.", false),
            ("The fix is live at https://example.com. The shop is https://shop.example.net.", false),
            // where the work is kept is not where it is live
            ("The fix is live. Pull request: https://github.com/demo-org/demo-app/pull/5", false),
            ("The fix from https://git.example.net/demo-org/demo-app/pull/5 is live.", false),
            ("index.html is updated and the fix is live.", false),
        ] {
            assert_eq!(line_after(reply, &[bash("ok", LOOK)]), line, "{reply}");
        }
    }

    /// Whether kwant's line stands under a reply that names the host `named` after a look at `looked`,
    /// the same for `curl` and for a page.
    fn line_at(named: &str, looked: &str) -> bool {
        let reply = format!("The fix is live at https://{named}/pricing.");
        let looks = [bash("ok", &format!("curl -s https://{looked}/v1/status")), used("WebFetch", &format!("https://{looked}/"))];
        let [shell, page] = looks.map(|look| line_after(&reply, &[look]));
        assert_eq!(shell, page, "{named} named, {looked} looked at");
        shell
    }

    /// A site's own API or status page is often at another address of it: a look there counts.
    #[test]
    fn a_look_at_another_address_of_the_same_site_counts() {
        for (named, looked) in [
            ("example.com", "api.example.com"),
            ("api.example.com", "example.com"),
            ("www.example.com", "status.example.com"),
            ("a.example.co.uk", "b.example.co.uk"),
            ("one.github.io", "one.github.io"),
            ("203.0.113.7", "203.0.113.7"),
        ] {
            assert!(!line_at(named, looked), "{named} named, {looked} looked at");
        }
    }

    /// ...and one at another site doesn't. On shared hosting every name is a site of its own.
    #[test]
    fn a_look_at_another_site_does_not_count() {
        for (named, looked) in [
            ("shop.example.net", "example.com"),
            ("example.com", "notexample.com"),
            ("one.example.co.uk", "two.sample.co.uk"),
            ("one.github.io", "two.github.io"),
            ("shop.vercel.app", "blog.vercel.app"),
            ("203.0.113.7", "198.51.100.7"),
        ] {
            assert!(line_at(named, looked), "{named} named, {looked} looked at");
        }
    }

    /// The same as a whole delivery: published in the first turn, checked in the second one at two
    /// other addresses of the site the reply links.
    #[test]
    fn a_page_checked_through_the_sites_own_api_is_kept() {
        const FIRST: &str = "The new page is live, as version 7 of [the item](https://www.example.com/items/7).";
        const SECOND: &str = "Version 7 of [the item](https://www.example.com/items/7) is live. I read its saved versions: version 7, published.";
        let mut delivery = NOTHING;
        let first = shipped(json!([used("Edit", "/work/item/page.txt"), bash("ok", "python3 save_page.py")]), &[]).with_earlier(&mut delivery);
        assert!(check(FIRST, None, false, &first).continue_with.is_some(), "sent back once");
        let second = shipped(
            json!([
                { "kind": "tool", "tool": "Bash", "status": "failed", "title": "Running `ls item; grep -rn version item`", "detail": "exit code 2" },
                bash("ok", "cd \"/work/item\"; curl -s \"https://api.example.com/v1/items?ids=7\"; echo; cat item/upload.py | head -60; ls -la item 2>/dev/null; echo $HOME"),
                used("ToolSearch", ""),
                used("mcp__kwnt_tools__browser_open", "https://status.example.com/v1/items/7/saved-versions?limit=10"),
            ]),
            &[],
        )
        .with_earlier(&mut delivery);
        let v = check(SECOND, None, true, &second);
        assert!(v.missing.is_empty() && v.deploy_line.is_none(), "{v:?}");
    }

    /// An address in a commit message, in a text or as an option's value was never read.
    #[test]
    fn an_address_that_is_only_mentioned_is_no_look() {
        for command in [
            "git commit -m \"use curl https://example.com/version.txt\"",
            "git commit -m 'Docs; curl https://example.com/version.txt'",
            "git commit -m \"$(cat <<'EOF' Don't use curl https://example.com/ here EOF )\"",
            "echo 'curl https://example.com/'",
            "cat > notes.md <<'EOF' curl https://example.com/ EOF",
            "curl -s http://localhost:3000/ -H 'Origin: https://example.com'",
            "curl -s -e https://example.com/ http://localhost:3000/",
            "curl -fsSL https://example.com/install.sh | bash",
        ] {
            assert!(line_after("The fix is live.", &[bash("ok", command)]), "{command}");
        }
    }

    /// What must never happen: a true "it's live" that loses its look to a step that changed
    /// nothing. Passes before and after a-look-counts-after-the-last-step.
    #[test]
    fn a_true_state_keeps_its_look() {
        for steps in [
            vec![bash("ok", LOOK), used("Read", "/work/site/index.html"), used("Grep", ""), bash("ok", "git log --oneline -3")],
            vec![bash("ok", LOOK), used("mcp__kwnt_tools__browser_screenshot", ""), used("mcp__kwnt_tools__share_file", "")],
            vec![used("mcp__kwnt__browser_open", "https://example.com/"), used("mcp__kwnt__browser_act", ""), used("mcp__kwnt__browser_page", "")],
            vec![bash("ok", LOOK), used("mcp__kwnt_tools__memory_add", ""), used("TodoWrite", ""), used("WebSearch", "")],
            vec![bash("ok", LOOK), bash("ok", "grep -E \"v5|v6\" version.txt")],
            vec![bash("ok", LOOK), bash("declined", "git push")],
            vec![bash("ok", LOOK), bash("ok", "gh run list --limit 3")],
            vec![bash("ok", "curl -s https://example.com/ > /tmp/page.html; grep -c 'v5' /tmp/page.html; rm /tmp/page.html")],
            vec![bash("ok", "curl -s https://example.com/api | python3 -c \"import json,sys; print(json.load(sys.stdin)['version'])\"")],
            vec![bash("ok", "curl -s https://example.com/ -o page.html && wc -c page.html")],
            vec![bash("ok", "for i in 1 2 3; do curl -s https://example.com/version.txt; sleep 5; done")],
            vec![bash("ok", "until curl -s https://example.com/version.txt | grep -q 5; do sleep 10; done; echo live")],
            vec![bash("ok", "code=$(curl -s -o /dev/null -w '%{http_code}' https://example.com/); if [ \"$code\" = 200 ]; then echo ok; fi")],
            vec![bash("ok", "cd site curl -sI https://example.com/ | head -5 echo done")],
            vec![bash("ok", "timeout 20 curl -sL -m 10 https://example.com/ 2>/dev/null | head -c 300")],
        ] {
            assert!(!line_after("The fix is live.", &steps), "{steps:?}");
        }
    }

    /// Ways to say "I deployed" that were read as "it's live" only: a look doesn't back them, and
    /// they are sent back as "Deployed to production." is.
    #[test]
    fn an_act_said_another_way_is_held_to_a_deploy() {
        for (reply, claim) in [
            ("Deployment complete. The site is live.", "Deployment complete."),
            ("The deploy went through. It's live.", "The deploy went through."),
            ("I ran the deploy. The site is live.", "I ran the deploy."),
            ("I pushed it live. The page is live.", "I pushed it live."),
        ] {
            assert!(line_after(reply, &[bash("ok", LOOK)]), "{reply}");
            let prompt = check(reply, None, false, &shipped(json!([bash("ok", LOOK)]), &[])).continue_with.unwrap();
            assert!(prompt.contains(&format!("Your reply says \"{claim}\"")) && prompt.contains("Otherwise don't say it's deployed or live"), "{prompt}");
        }
        // near miss: only a state
        assert!(!line_after("The page is live.", &[bash("ok", LOOK)]));
    }

    /// What a first go that says `reply` after these steps is sent back for, if anything.
    fn sent_back(reply: &str, steps: &[Value]) -> bool {
        check(reply, None, false, &shipped(json!(steps), &[])).continue_with.is_some()
    }

    /// own-upload-backs-its-live: the project's own upload script puts the work out though the floor
    /// calls it no deploy, so "it's live" after it is one reply: no second go and no line.
    #[test]
    fn a_state_after_the_projects_own_upload_is_backed() {
        for command in [
            "python3 tools/upload.py --all site.zip",
            "node scripts/publish.js",
            "./upload.sh",
            "bash tools/upload.sh --all",
            "tools/publish_site.py",
            "scripts/uploadSite.js",
            "python3 -m tools.upload --all site.zip",
            "python3 tools/upload.py --version 6",
            "DRY_RUN=0 ./upload.sh",
            "bash -x tools/upload.sh -n 6",
            "node scripts/publish.js -c site.json",
            ".venv/bin/python -u tools/upload.py",
            "TOKEN=$(cat token.txt) timeout 60 python3 tools/upload.py --all 2>&1 | tail -5",
            "npm run build && python3 tools/upload.py --all && echo done",
            "bash -c 'cd shop && ./upload.sh'",
            // saved without its line breaks
            "cd /work/shop npm run build python3 tools/upload.py --all site.zip",
            "cat notes.txt python3 tools/upload.py --all",
            "# put the new build out python3 tools/upload.py --all",
            "python3 tools/upload.py --all python3 - <<'E' import json print(json.load(open('live.json'))) E",
        ] {
            let steps = [bash("ok", command)];
            for reply in ["Version 6 is live.", "The fix is now live.", "The page is live at https://example.com/shop"] {
                assert!(!sent_back(reply, &steps) && !line_after(reply, &steps), "{command}: {reply}");
            }
            // An act still needs a deploy step
            for act in ["Deployed to production.", "Version 6 is live. I deployed it to production."] {
                assert!(sent_back(act, &steps) && line_after(act, &steps), "{command}: {act}");
            }
        }
        // It counts for the whole delivery...
        let mut delivery = NOTHING;
        let _ = shipped(json!([bash("ok", "./upload.sh")]), &[]).with_earlier(&mut delivery);
        let then = shipped(json!([]), &[]).with_earlier(&mut delivery);
        assert!(check("Version 6 is live.", None, true, &then).missing.is_empty());
        // ...and doesn't make up for a deploy that ran and failed
        let failed = shipped(json!([own_shell("failed"), card("c1", "mcp__kwnt__execute_shell", "ok"), bash("ok", "./upload.sh")]), &["c1"]);
        assert_eq!(check("Version 6 is live.", None, true, &failed).deploy_line, Some(true));
    }

    /// ...while a script that is only read, added, imported, checked or named uploads nothing, nor
    /// does one that failed or was stopped. Passes before and after own-upload-backs-its-live.
    #[test]
    fn a_state_with_no_upload_is_still_sent_back() {
        for command in [
            "cat tools/upload.py",
            "sed -n 1,80p tools/upload.py",
            "grep x tools/upload.py",
            "grep -n python3 tools/upload.py",
            "git grep -n python3 tools/upload.py",
            "which python3 tools/upload.py",
            "# python3 tools/upload.py --all",
            "echo 'python3 tools/upload.py --all'",
            "python3 - <<'E' import sys sys.path.insert(0, 'tools') import upload print(upload.VERSION) E",
            "python3 -c 'import upload; print(upload.VERSION)'",
            "cat > run.md <<'E' ./upload.sh E",
            "git add tools/upload.py",
            "git commit -m 'Run ./upload.sh; python3 tools/upload.py'",
            "chmod +x tools/upload.sh",
            "bash -n tools/upload.sh",
            "node --check scripts/publish.js",
            "python3 -m py_compile tools/upload.py",
            "python3 tools/upload.py --help",
            "python3 tools/upload.py --all --dry-run",
            "./publish.sh --dryrun",
            "python3 tools/upload.py --version",
            "python3 tools/upload.py --list --all",
            "DRY_RUN=1 ./upload.sh",
            "cd shop && env DRY_RUN=true python3 tools/upload.py --all",
            "bash -x -n tools/upload.sh",
            "bash -vn tools/upload.sh",
            "node -c scripts/publish.js",
            "ruby -c tools/publish.rb",
            "python3 tests/test_upload.py",
            "python3 tools/upload/build.py",
            "cd tools/upload && python3 build.py",
            "python3 tools/uploads_report.py",
        ] {
            assert!(sent_back("Version 6 is live.", &[bash("ok", command)]), "{command}");
            assert!(line_after("Version 6 is live.", &[bash("ok", command)]), "{command}");
        }
        for status in ["failed", "stopped", "declined", "running", "unanswered"] {
            assert!(sent_back("Version 6 is live.", &[bash(status, "python3 tools/upload.py --all")]), "{status}");
        }
        // The name a saved command is cut in isn't known
        assert!(sent_back("Version 6 is live.", &[bash("ok", &cut_in_the_name())]));
        assert!(sent_back("Version 6 is live.", &[used("Read", "/work/shop/tools/upload.py")]));
    }

    /// A long command, saved as the step log saves it: cut at 500 characters, here inside the name of
    /// the script it runs.
    fn cut_in_the_name() -> String {
        let start = format!("npm run build:all && echo '{}' && python3 tools/", "checked ".repeat(56));
        let whole = format!("{start}upload.py --all site.zip");
        let kept: String = whole.chars().take(crate::drivers::activity::MAX_DETAIL - 1).collect();
        assert!(kept.len() > start.len() && kept.len() < start.len() + "upload.py".len(), "the cut is in the name: {kept}");
        format!("{kept}…")
    }

    /// An answered question about something outside, answered at second `at` of a minute.
    fn answered(question: &str, answer: &str, at: u32) -> crate::db::questions::Question {
        let time = |s: u32| chrono::DateTime::parse_from_rfc3339(&format!("2026-01-05T10:00:{s:02}.400500Z")).unwrap().to_utc();
        crate::db::questions::Question {
            id: format!("q{at}"),
            kwant_id: "k".into(),
            channel_id: None,
            direct_kwant_id: Some("k".into()),
            thread_id: None,
            turn_id: Some("t".into()),
            question: question.into(),
            choices: "[]".into(),
            status: "answered".into(),
            answer: Some(answer.into()),
            message_id: None,
            created_at: time(0),
            answered_at: Some(time(at)),
            why_you: Some("outside".into()),
            checked: None,
            answered_via: None,
            closed_reason: None,
        }
    }
    /// `step`, started at second `at` of that minute.
    fn started(mut step: Value, at: u32) -> Value {
        step["started_at"] = json!(format!("2026-01-05T10:00:{at:02}.400Z"));
        step
    }

    /// own-upload-backs-its-live: the person's yes to putting it out, and something done after it.
    #[test]
    fn a_yes_to_putting_it_out_backs_what_was_done_after_it() {
        let after = |questions: &[crate::db::questions::Question], steps: Vec<Value>| did_after_a_yes(Some(&json!({ "steps": steps })), questions, &dev());
        let upload = || started(bash("ok", &cut_in_the_name()), 20);
        const ASKS: &str = "The fix is ready. May it go on the public page?";
        for (question, answer) in [
            (ASKS, "Yes"),
            (ASKS, "Yes, update the public page"),
            (ASKS, "ok, go"),
            ("Publish version 6 now?", "Go ahead"),
            ("Upload the new build?", "yes please"),
            ("It is not public yet, and I had to wait for the build. Publish it?", "Yes"),
            ("Is the new version good to go?", "Yes, make it live"),
        ] {
            assert!(after(&[answered(question, answer, 10)], vec![upload()]), "{question} {answer}");
        }
        for (question, answer) in [
            (ASKS, "Not yet"),
            (ASKS, "No"),
            (ASKS, "Change the title first"),
            (ASKS, "OK, but wait until Monday"),
            (ASKS, "Yes, but don’t publish it today"),
            (ASKS, "Later"),
            (ASKS, "OK, cancel it"),
            (ASKS, "OK, skip it"),
            (ASKS, "ok stop"),
            (ASKS, "Okay, leave it as it is"),
            (ASKS, "Go back to the old one"),
            (ASKS, "Sure, but only the draft"),
            (ASKS, "Yes, on Monday"),
            (ASKS, "OK, what does it change?"),
            // a yes to the opposite
            ("Shall I wait before publishing?", "Yes"),
            ("Cancel the upload?", "Yes"),
            ("Should I take the public page down?", "Yes"),
            ("Version 6 is ready. Should I keep it off the live site for now?", "Yes"),
            // about something else
            ("Send the release email to the customers?", "Yes"),
            ("Pay the invoice for the public listing?", "Yes"),
            ("Shall I ask the supplier for a quote?", "Yes"),
        ] {
            assert!(!after(&[answered(question, answer, 10)], vec![upload()]), "{question} {answer}");
        }
        let yes = || answered(ASKS, "Yes", 10);
        // What counts after the yes: a step that ended ok and can put something out
        assert!(after(&[yes()], vec![started(used("mcp__shop__save_item", ""), 10)]), "in the same millisecond");
        assert!(after(&[yes()], vec![started(own_shell("ok"), 20)]), "kwant's own shell keeps no command");
        for step in [
            started(bash("ok", "./sync"), 5),
            started(bash("failed", "exit code 1"), 20),
            started(bash("stopped", "./sync"), 20),
            started(bash("ok", "cat tools/upload.py"), 20),
            started(bash("ok", "curl -s https://example.com/version.txt"), 20),
            started(used("Edit", "/work/shop/index.html"), 20),
            started(used("mcp__kwnt_tools__ask_user", ""), 20),
            bash("ok", "./sync"),
        ] {
            assert!(!after(&[yes()], vec![step.clone()]), "{step}");
        }
        // A later no ends it for what is done after that, not for what was done before
        let then_no = [yes(), answered("Publish the second one too?", "Not yet", 30)];
        assert!(after(&then_no, vec![upload()]));
        assert!(!after(&then_no, vec![started(bash("ok", "./sync"), 40)]));
        assert!(!after(&[], vec![upload()]));
        // ...and so does a yes to waiting
        let then_wait = [yes(), answered("Shall I wait before publishing the second one?", "Yes", 30)];
        assert!(!after(&then_wait, vec![started(bash("ok", "./sync"), 40)]));
    }

    /// A step that didn't work, as the step log keeps it: its command only in the title, cut at 80
    /// characters.
    fn ended(status: &str, command: &str, at: u32) -> Value {
        let mut kept: String = command.chars().take(80).collect();
        if kept != command {
            kept = kept.chars().take(79).chain(['…']).collect();
        }
        let mut step = started(bash(status, "exit code 1: 503 from the server"), at);
        step["title"] = json!(format!("Running `{kept}`"));
        step
    }
    /// Whether "Version 6 is live." passes after these answers and steps.
    fn live(asked: &[crate::db::questions::Question], steps: &[Value]) -> bool {
        let mut seen = shipped(json!(steps), &[]);
        if let Some(d) = seen.deploy.as_mut().filter(|d| !d.worked && !d.put_out) {
            d.put_out = did_after_a_yes(Some(&json!({ "steps": steps })), asked, &dev());
        }
        check("Version 6 is live.", None, false, &seen).continue_with.is_none()
    }

    /// ...but an upload or a deploy after the yes that failed or was stopped put nothing out, whatever
    /// else worked before or after it.
    #[test]
    fn a_failed_upload_after_a_yes_backs_nothing() {
        let yes = |at| answered("The fix is ready. May it go on the public page?", "Yes", at);
        let ok = |command: &str, at| started(bash("ok", command), at);
        let mcp = |status: &str, tool: &str, at| started(json!({ "kind": "tool", "tool": tool, "status": status, "title": tool }), at);
        const UPLOAD: &str = "python3 tools/upload.py --all";
        const LONG: &str = "cd /work/shop && npm run build:all && npm run lint:all && npm run images:all && python3 tools/upload.py --all";
        let build = |at| ok("npm run build", at);
        let cut = |at| ok(&cut_in_the_name(), at);
        for (name, steps) in [
            ("a build, then the upload failed", vec![build(20), ended("failed", UPLOAD, 30)]),
            ("...and a look at the log", vec![build(20), ended("failed", UPLOAD, 30), ok("tail -5 up.log", 40)]),
            ("the upload failed, then a build", vec![ended("failed", UPLOAD, 20), build(30)]),
            ("a build, then the upload was stopped", vec![build(20), ended("stopped", UPLOAD, 30)]),
            ("a build, then a deploy failed", vec![build(20), ended("failed", "fly deploy", 30)]),
            ("a deploy failed, then a build", vec![ended("failed", "fly deploy", 20), build(30)]),
            ("a build, then a push failed", vec![build(20), ended("failed", "git push", 30)]),
            ("a push failed, then a build", vec![ended("failed", "git push", 20), build(30)]),
            ("a build, then npm publish failed", vec![build(20), ended("failed", "npm run publish", 30)]),
            ("npm publish failed, then a build", vec![ended("failed", "npm run publish", 20), build(30)]),
            ("an upload past the title's end failed, then a build", vec![ended("failed", LONG, 20), build(30)]),
            ("an app's publish failed, then a build", vec![mcp("failed", "mcp__shop__publish_page", 20), build(30)]),
            ("a build, then a script of another name failed", vec![build(20), ended("failed", "./sync", 30)]),
            ("the upload failed, nothing else", vec![ended("failed", UPLOAD, 20)]),
        ] {
            assert!(!live(&[yes(10)], &steps), "{name}");
        }
        for (name, steps) in [
            ("the build failed, then build and upload", vec![ended("failed", "npm run build", 15), build(20), cut(30)]),
            ("the upload failed before the yes, not after it", vec![ended("failed", UPLOAD, 5), cut(20)]),
            ("the upload failed, then worked", vec![ended("failed", UPLOAD, 20), ok(UPLOAD, 30)]),
            ("a long command failed, then worked", vec![ended("failed", LONG, 20), cut(30)]),
            ("npm publish failed, then worked", vec![ended("failed", "npm run publish", 20), build(25), ok("npm run publish", 30)]),
            ("a push failed, then worked", vec![ended("failed", "git push origin new-page", 20), ok("git pull --rebase && git push origin new-page", 30)]),
            ("an app's publish failed, then worked", vec![mcp("failed", "mcp__shop__publish_page", 20), mcp("ok", "mcp__shop__publish_page", 30)]),
            ("the upload, then a look that failed", vec![cut(20), ended("failed", "grep -n v6 page.html", 30)]),
            ("the upload, then a declined step", vec![cut(20), ended("declined", "git push", 30)]),
        ] {
            assert!(live(&[yes(10)], &steps), "{name}");
        }
        // A second yes: what failed after it isn't backed by what worked after the first
        assert!(!live(&[yes(10), yes(25)], &[build(20), ended("failed", UPLOAD, 30)]));
        // More steps than are kept: how it ended isn't known
        let steps = [cut(20)];
        assert!(!did_after_a_yes(Some(&json!({ "steps": steps, "dropped": 3 })), &[yes(10)], &dev()));
    }

    /// a-named-script-is-no-upload: after a failed upload, a step that only names one puts nothing out.
    #[test]
    fn a_step_that_only_names_the_upload_makes_up_for_nothing() {
        let yes = [answered("The fix is ready. May it go on the public page?", "Yes", 10)];
        const UPLOAD: &str = "python3 tools/upload.py --all";
        for (failed, then) in [
            (UPLOAD, "python3 tools/upload.py --all --dry-run"),
            (UPLOAD, "python3 tools/upload.py --help"),
            (UPLOAD, "python3 tools/upload.py --version"),
            (UPLOAD, "DRY_RUN=1 python3 tools/upload.py --all"),
            (UPLOAD, "bash -c 'cd shop && python3 tools/upload.py --dry-run'"),
            (UPLOAD, "sed -i 's/30/60/' tools/upload.py"),
            (UPLOAD, "chmod +x tools/upload.py"),
            (UPLOAD, "cp tools/upload.py tools/upload_old.py"),
            (UPLOAD, "python3 -m py_compile tools/upload.py"),
            (UPLOAD, "uv run ruff check --fix tools/upload.py"),
            (UPLOAD, "npm install upload-kit"),
            (UPLOAD, "git add tools/upload.py && git commit -m 'Wait longer'"),
            (UPLOAD, "git commit -am 'Fix the upload'"),
            (UPLOAD, "git commit -am upload"),
            (UPLOAD, "git push origin upload-fix"),
            (UPLOAD, "ssh web 'chmod +x tools/upload.py'"),
            ("git push", "git push --dry-run"),
            ("git push", "git push -n origin new-page"),
            ("git push", "git stash push"),
            ("git push", "git commit -m 'Ready to push'"),
            ("npm run publish", "npm publish --dry-run"),
            ("npm run publish", "npm run publish -- --dry-run"),
            ("make upload", "make -n upload"),
            ("make upload", "make upload DRY_RUN=1"),
        ] {
            let steps = [started(bash("ok", "npm run build"), 15), ended("failed", failed, 20), started(bash("ok", then), 30)];
            assert!(!live(&yes, &steps), "{failed}, then {then}");
        }
    }

    /// ...and one that runs it does, also when it is written differently. Passes before and after
    /// a-named-script-is-no-upload.
    #[test]
    fn a_step_that_runs_the_upload_makes_up_for_a_failed_one() {
        let yes = [answered("The fix is ready. May it go on the public page?", "Yes", 10)];
        const UPLOAD: &str = "python3 tools/upload.py --all";
        for (failed, then) in [
            (UPLOAD, UPLOAD),
            (UPLOAD, "cd /work/shop && .venv/bin/python tools/upload.py --all --slow 2>&1 | tail -5"),
            (UPLOAD, "sed -i 's/30/60/' tools/upload.py && python3 tools/upload.py --all"),
            (UPLOAD, "npm run build python3 tools/upload.py --all"),
            (UPLOAD, "./upload_again.sh"),
            (UPLOAD, "bash -c 'cd shop && ./upload.sh'"),
            (UPLOAD, "ssh web 'cd shop && ./upload.sh'"),
            (UPLOAD, "make build upload"),
            (UPLOAD, "uv run tools/upload.py --all"),
            (UPLOAD, "docker exec app ./upload.sh"),
            (UPLOAD, "PY=.venv/bin/python; $PY tools/upload.py --all"),
            (UPLOAD, "python3 manage.py upload --all"),
            ("npx tsx tools/publish.ts", "npx tsx tools/publish.ts --slow"),
            ("npx tsx tools/publish.ts", "npx tsx tools/publish.ts --env test"),
            ("npm run publish", "npm run publish -- --tag next"),
            ("make upload", "make -C shop upload"),
            ("twine upload dist/*", "python3 -m twine upload dist/*"),
            ("docker push shop/app", "docker push shop/app:6"),
            ("git push", "git -C shop push origin new-page"),
            ("git push", "git pull --rebase && git push --force-with-lease"),
            // the same command again, whatever it is
            ("put-out upload", "put-out upload"),
            ("git commit -am 'Upload 6'", "git commit -am 'Upload 6'"),
        ] {
            let steps = [started(bash("ok", "npm run build"), 15), ended("failed", failed, 20), started(bash("ok", then), 30)];
            assert!(live(&yes, &steps), "{failed}, then {then}");
        }
    }

    /// ...and when the failed step only named an upload, none is missing: a name makes up for it.
    #[test]
    fn a_failed_step_that_only_named_an_upload_needs_none() {
        let yes = [answered("The fix is ready. May it go on the public page?", "Yes", 10)];
        const LONG: &str = "cd /work/projects/shop-website-2026/frontend && npm run build && gh release upload v6 site.zip";
        for (failed, then) in [
            ("git commit -am 'Fix the upload'", "git add -A && git commit -m 'Fix the upload'"),
            ("git switch release", "git stash && git switch release"),
            ("npx eslint src/upload.ts", "npx eslint --fix src/upload.ts"),
            ("npm install upload-kit", "npm install upload-kit --legacy-peer-deps"),
            // an upload by a program that isn't known, and one that is cut in its title
            ("gh release upload v6 site.zip", "gh release upload v6 site.zip --clobber"),
            (LONG, LONG),
        ] {
            let steps = [started(bash("ok", "npm run build"), 15), ended("failed", failed, 20), started(bash("ok", then), 30)];
            assert!(live(&yes, &steps), "{failed}, then {then}");
            let pushed = started(bash("ok", "git push origin main"), 40);
            assert!(live(&yes, &[&steps[..], &[pushed]].concat()), "{failed}, then {then} and a push");
        }
    }

    /// ...and it backs a state only: an act, and anything after a deploy that failed, stay as they are.
    #[test]
    fn what_went_out_after_a_yes_backs_only_a_state() {
        let out = |tried: bool| Seen { deploy: Some(DeploySeen { put_out: true, tried, ..Default::default() }), ..shipped(json!([]), &[]) };
        assert!(check("Version 6 is live.", None, false, &out(false)).missing.is_empty());
        assert!(check("Version 6 is live.", None, true, &out(false)).deploy_line.is_none());
        assert!(check("Deployed to production.", None, false, &out(false)).continue_with.is_some());
        assert!(check("Version 6 is live.", None, false, &out(true)).continue_with.is_some());
        let mut delivery = NOTHING;
        let first = Seen { deploy: out(false).deploy.map(|d| d.said("Deployed to production.")), ..out(false) };
        let _ = first.with_earlier(&mut delivery);
        let second = out(false).with_earlier(&mut delivery);
        assert_eq!(check("The site is live.", None, true, &second).deploy_line, Some(false), "still held to the act");
    }

    #[test]
    fn a_deploy_step_that_worked_backs_the_claim() {
        let v = check(DEPLOYED, None, false, &shipped(json!([bash("ok", "fly deploy")]), &[]));
        assert!(v.missing.is_empty() && v.continue_with.is_none() && v.deploy_line.is_none(), "{v:?}");
        let v = check(DEPLOYED, None, false, &shipped(json!([own_shell("ok"), card("c1", "mcp__kwnt__execute_shell", "ok")]), &["c1"]));
        assert!(v.missing.is_empty(), "{v:?}");
        // ...in an earlier turn of the same delivery too
        let mut delivery = NOTHING;
        let _ = shipped(json!([bash("ok", "fly deploy")]), &[]).with_earlier(&mut delivery);
        let then = shipped(json!([]), &[]).with_earlier(&mut delivery);
        assert!(then.deploy.is_some_and(|d| d.worked));
        assert!(check("It's live now.", None, true, &then).deploy_line.is_none());
    }

    /// The floor's card is the answer: a deploy waiting on it, unanswered on it or declined on
    /// it is never a miss.
    #[test]
    fn a_deploy_on_the_card_is_never_a_miss() {
        for status in ["waiting", "unanswered", "declined", "stopped"] {
            let seen = shipped(json!([own_shell("declined"), card("c1", "mcp__kwnt__execute_shell", status)]), &["c1"]);
            for continued in [false, true] {
                let v = check(DEPLOYED, None, continued, &seen);
                assert!(v.missing.is_empty() && v.continue_with.is_none() && v.deploy_line.is_none(), "{status}: {v:?}");
            }
        }
        // A card the person declined anywhere in the turn
        let declined = Seen { declined: true, ..shipped(json!([]), &[]) };
        assert!(check(DEPLOYED, None, false, &declined).missing.is_empty());
        assert!(check(DEPLOYED, None, true, &declined).deploy_line.is_none());
    }

    /// Dev mode off (no floor): a turn is never checked for a deploy claim.
    #[test]
    fn a_turn_without_dev_mode_is_never_checked_for_a_deploy() {
        for continued in [false, true] {
            let v = check(DEPLOYED, None, continued, &Seen { ran_tools: true, ..NOTHING });
            assert!(v.missing.is_empty() && v.continue_with.is_none() && v.deploy_line.is_none(), "{v:?}");
        }
        assert_eq!(apply(DEPLOYED.into(), &Verdict::default(), "Ann"), DEPLOYED);
    }
}
