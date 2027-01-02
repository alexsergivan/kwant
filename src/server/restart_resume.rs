//! 0.9.5 "Runs never stop silently": a reply that a kwnt restart cut off continues by itself,
//! once. A running turn records its tool steps as they start and finish
//! ([`crate::db::continuity::RunningTurn::steps`]); at the next start the turn runs again with
//! a note saying what was cut off. A step that only reads may simply run again. A step that acted
//! locally (a shell command, an edit, a click) is never re-run blindly: the bot is told it was cut
//! off mid-call, checks whether it took effect, and only then retries; if it can't tell, it asks
//! the person once. A step that reaches outside (send, post, push, pay, publish, merge, deploy;
//! see [`outward`]) isn't continued at all: kwant asks the person instead ([`outward_line`]), with
//! no Retry, since Retry would resend the whole request and could do it twice. The same goes for a
//! browser step that may reach outside and that the browser hadn't answered, or answered "busy"
//! ([`crate::db::continuity::RunningTurn::browser_step`]).
//!
//! Bounded: the continuation is itself marked ([`crate::db::continuity::RunningTurn::resumed`]),
//! so a second restart asks the person instead (the notice with Retry and a Needs-you item). A
//! turn with a card or a browser step still waiting on the person isn't continued: answering
//! that resumes the work. The exact in-flight call isn't resumed (that needs a durable record per
//! call); the model makes it again or not, after checking.

use crate::db::continuity::RunningTurn;
use crate::drivers::RuntimeEvent;
use crate::server::tool_words;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Steps kept per turn (the newest).
pub const MAX_STEPS: usize = 12;
/// A step's arguments are kept this short.
const MAX_ARGS_CHARS: usize = 200;

/// One tool step of a running turn.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Step {
    pub id: String,
    pub name: String,
    /// Its arguments as JSON, clipped.
    #[serde(default)]
    pub args: String,
    /// It only reads (see [`read_only`]).
    pub read_only: bool,
    /// It finished before the turn ended.
    pub done: bool,
    /// A browser click on a control that says it sends ([`says_it_sends`]): it reaches outside,
    /// whatever its arguments say.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub sends: bool,
}

/// A turn's steps as they happen.
#[derive(Debug, Default)]
pub struct Steps(Vec<Step>);

impl Steps {
    /// Notes a step starting or finishing; true when the record changed.
    pub fn saw(&mut self, e: &RuntimeEvent) -> bool {
        match e {
            RuntimeEvent::ToolCallPending { id, name, args } => {
                let args = clip(&args.to_string(), MAX_ARGS_CHARS);
                self.0.push(Step { id: id.clone(), read_only: read_only(name), name: name.clone(), args, done: false, sends: false });
                if self.0.len() > MAX_STEPS {
                    self.0.remove(0);
                }
                true
            }
            RuntimeEvent::ToolCallCompleted { id, .. } => match self.0.iter_mut().rev().find(|s| &s.id == id && !s.done) {
                Some(s) => {
                    s.done = true;
                    true
                }
                None => false,
            },
            _ => false,
        }
    }

    pub fn json(&self) -> String {
        serde_json::to_string(&self.0).unwrap_or_else(|_| "[]".into())
    }
}

fn clip(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_string();
    }
    let cut: String = s.chars().take(max).collect();
    format!("{cut}…")
}

/// Tool names (after any `mcp__<server>__` prefix) that only read.
const READ_ONLY_TOOLS: &[&str] = &[
    "read", "grep", "glob", "ls", "websearch", "webfetch", "notebookread", "todowrite", "todoread", "bashoutput",
    "view_image", "web_search",
    // claude's task tools only touch its own to-do list
    "taskcreate", "taskupdate", "tasklist", "taskget",
];
/// Name prefixes and parts that only read (a browser look, a lookup).
const READ_ONLY_PREFIXES: &[&str] = &["get_", "list_", "read_", "search_", "find_", "view_", "describe_", "fetch_"];
const READ_ONLY_PARTS: &[&str] = &["snapshot", "screenshot", "get_text", "get_url", "get_title", "wait_for", "tab_list"];

/// Whether a step only reads, so running it again is harmless. Anything not known to read (a
/// shell command, a click, a send) counts as able to change something.
pub fn read_only(name: &str) -> bool {
    let lower = name.rsplit("__").next().unwrap_or(name).to_ascii_lowercase();
    reads_by_name(name) || READ_ONLY_PARTS.iter().any(|p| lower.contains(p))
}

/// [`read_only`] by the whole name or how it starts, never by a word somewhere in it.
pub(super) fn reads_by_name(name: &str) -> bool {
    let tool = name.rsplit("__").next().unwrap_or(name);
    let lower = tool.to_ascii_lowercase();
    if crate::server::continuity::READ_ONLY_SELF_TOOLS.contains(&tool) || READ_ONLY_TOOLS.contains(&lower.as_str()) {
        return true;
    }
    // A browser tool's own name follows its prefix (agent_browser_snapshot, browser_get_text)
    let bare = lower.trim_start_matches("agent_").trim_start_matches("browser_");
    READ_ONLY_PREFIXES.iter().any(|p| bare.starts_with(p))
}

/// Words in a tool's own name that mean it reaches outside: a message, a post, a push, a payment.
const OUTWARD_NAME_PARTS: &[&str] = &[
    "send", "post", "publish", "tweet", "reply", "comment", "email", "mail", "message", "push", "merge", "deploy", "release",
    "pay", "charge", "checkout", "purchase", "buy", "order", "transfer", "invoice", "refund", "submit", "invite", "share",
    "upload", "create_pull_request", "create_issue", "dm",
];
/// What a shell command or a click's arguments say when the step reaches outside.
const OUTWARD_ARG_PARTS: &[&str] = &[
    "git push", "gh pr merge", "gh pr create", "gh release", "npm publish", "cargo publish", "docker push", "twine upload",
    "kubectl apply", "wrangler deploy", "fly deploy", "vercel deploy", "vercel --prod", "sendmail", "mailx ", "curl -x post", "curl -x put",
    "curl -x delete", "curl --data", "curl -d ", "\"send\"", "\"post\"", "\"publish\"", "\"pay", "\"buy", "\"submit\"", "\"tweet\"",
    "\"reply\"",
];

/// Whether a step reaches outside, so it may already have gone out and must not run again without
/// the person: its name says so, or (a shell command, a click) its arguments do. Unknown names
/// that don't say so count as local (checked first, see [`prompt`]); reads are never outward.
pub fn outward(name: &str, args: &str) -> bool {
    if read_only(name) {
        return false;
    }
    let tool = name.rsplit("__").next().unwrap_or(name).to_ascii_lowercase();
    let bare = tool.trim_start_matches("agent_").trim_start_matches("browser_");
    let words: Vec<&str> = bare.split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty()).collect();
    let named = OUTWARD_NAME_PARTS.iter().any(|p| if p.contains('_') { bare.contains(p) } else { words.contains(p) });
    let args = args.to_ascii_lowercase();
    named || OUTWARD_ARG_PARTS.iter().any(|p| args.contains(p))
}

/// Words that, standing whole in what a clicked control reads, say the click may send something.
const SENDING_WORDS: &[&str] = &["send", "post", "publish", "pay", "buy", "submit", "tweet", "reply", "checkout", "subscribe"];

/// Words that say it only next to each other: "Confirm" alone may be anything.
const SENDING_PAIRS: &[[&str; 2]] = &[["place", "order"], ["confirm", "order"], ["confirm", "purchase"], ["confirm", "payment"], ["confirm", "booking"]];

/// Whether a control that reads `label` sends something: one of the words stands in it as a whole
/// word ("Send newsletter", "Post reply"; not "Posts" or "Sender"), or a pair does ("Place your
/// order"), or it says to check out ([`checks_out`]). For browser steps only.
pub fn says_it_sends(label: &str) -> bool {
    let label = label.to_ascii_lowercase();
    let words: Vec<&str> = label.split(|c: char| !c.is_alphanumeric()).filter(|w| !matches!(*w, "" | "your" | "my")).collect();
    words.iter().any(|w| SENDING_WORDS.contains(w))
        || words.windows(2).any(|pair| SENDING_PAIRS.iter().any(|p| p == pair))
        || words.windows(2).enumerate().any(|(at, pair)| pair == ["check", "out"] && checks_out(&words[at + 2..]))
}

/// First words after "check out with" that name no way to pay.
const NOT_PAID_WITH: &[&str] = &["our", "us", "the", "these", "this", "friends"];

/// Whether `rest`, the words after "check out", keep it about an order: none, or only "now",
/// "securely", "as guest", the cart, and "with" a short name ("Check out your cart with PayPal").
/// Any other word makes it something to look at ("Check out our blog").
fn checks_out(rest: &[&str]) -> bool {
    match rest {
        [] => true,
        ["now" | "securely" | "cart" | "bag" | "basket" | "order", rest @ ..] | ["as", "guest", rest @ ..] | ["as", "a", "guest", rest @ ..] => checks_out(rest),
        ["with", name @ ..] => (1..=3).contains(&name.len()) && !NOT_PAID_WITH.contains(&name[0]),
        _ => false,
    }
}

/// The step a restart cut off mid-call that reaches outside, if any: then the reply isn't
/// continued and the person is asked instead. A browser step saved with the reply
/// ([`RunningTurn::browser_step`]) counts too, also when the engine never reported it or
/// reported it finished: the browser was busy, so nobody knows whether it went out.
pub fn cut_off_outward(t: &RunningTurn) -> Option<Step> {
    let reported = steps_of(t).into_iter().rev().find(|s| !s.done && outward(&s.name, &s.args));
    reported.or_else(|| browser_step(t))
}

fn browser_step(t: &RunningTurn) -> Option<Step> {
    let step: Step = serde_json::from_str(t.browser_step.as_deref()?).ok()?;
    (step.sends || outward(&step.name, &step.args)).then_some(step)
}

/// The chat's notice for a reply that isn't continued: Retry resends the message.
pub fn interrupted_line(t: &RunningTurn) -> String {
    let why = if t.memory_ran_out { ", probably because the computer ran out of memory" } else { "" };
    format!("This reply from {} was interrupted by a restart{why}. Send your message again to retry.", t.kwant_name)
}

/// [`interrupted_line`] in Needs you, where a row shows only the first 120 characters.
pub fn interrupted_ask(t: &RunningTurn) -> String {
    let why = if t.memory_ran_out { ": the computer probably ran out of memory" } else { " when kwant restarted" };
    format!("{}'s reply was cut off{why}. Retry in the chat sends your message again.", t.kwant_name)
}

/// The chat notice and Needs-you line when the cut-off step reaches outside: what stopped, why
/// it isn't continued, and the one action (tell the bot in the chat).
pub fn outward_line(t: &RunningTurn, step: &Step) -> String {
    let (name, step) = (&t.kwant_name, tool_words::doing(&step.name, None));
    if t.memory_ran_out {
        return format!(
            "{name}'s reply was cut off in the middle of {step}, which may already have gone out: the computer probably ran out \
             of memory, so kwant restarted. kwant won't run that step again by itself. Check whether it went out, then tell {name} \
             in the chat whether to do it again."
        );
    }
    format!(
        "{name}'s reply was cut off when kwant restarted, in the middle of {step}, which may already have gone out. \
         kwant won't run it again by itself. Check whether it went out, then tell {name} in the chat whether to do it again."
    )
}

fn steps_of(t: &RunningTurn) -> Vec<Step> {
    t.steps.as_deref().and_then(|s| serde_json::from_str(s).ok()).unwrap_or_default()
}

fn step_line(s: &Step) -> String {
    if s.args.is_empty() || s.args == "{}" || s.args == "null" {
        format!("`{}`", s.name)
    } else {
        format!("`{}` with {}", s.name, s.args)
    }
}

/// How the note in [`prompt`] begins and ends.
const NOTE_HEAD: &str = "[kwnt restarted while you were working on the message below";
const NOTE_TAIL: &str = "\nThen finish the person's request.]";

/// The note's last line when memory probably ran out: the same work, all at once, would end the same way.
const MEMORY_NOTE: &str = "\n- kwnt probably restarted because the computer ran out of memory. The programs that used it up may have been yours or \
     another chat's. Start fewer programs at once this time. For example, run checks one after another instead of all together.";

/// The request in a continuation's [`prompt`]; `None` for any other prompt.
pub(super) fn request(prompt: &str) -> Option<&str> {
    prompt.strip_prefix(NOTE_HEAD)?.split_once(NOTE_TAIL)?.1.strip_prefix("\n\n")
}

/// The prompt that continues `t` after a restart; `None` when it isn't continued (no message
/// recorded, already a continuation, or the cut-off step reaches outside: [`cut_off_outward`]).
pub fn prompt(t: &RunningTurn) -> Option<String> {
    let original = t.prompt.as_deref().filter(|p| !p.trim().is_empty())?;
    if t.resumed == Some(true) || cut_off_outward(t).is_some() {
        return None;
    }
    let steps = steps_of(t);
    let mut note = format!(
        "{NOTE_HEAD}, which cut your turn off; kwnt is continuing it once, now. \
         What you did before the restart isn't in this conversation.",
    );
    let done_acting: Vec<String> = steps.iter().filter(|s| s.done && !s.read_only).map(step_line).collect();
    if !done_acting.is_empty() {
        note.push_str(&format!(
            "\n- These steps finished before the restart and may have changed something: {}. Don't do them again; check their result instead if you need it.",
            done_acting.join("; ")
        ));
    }
    for s in steps.iter().filter(|s| !s.done) {
        if s.read_only {
            note.push_str(&format!(
                "\n- The step {} was cut off mid-call. It only reads, so run it again if you still need it.",
                step_line(s)
            ));
        } else {
            note.push_str(&format!(
                "\n- The step {} was cut off mid-call, so it may or may not have taken effect. Check first whether it took effect \
                 (look for the sent message, the post, the push, the payment or the changed file). Run it again only if it clearly \
                 didn't. If you can't tell, don't run it again: ask the person once, in one short question, whether to.",
                step_line(s)
            ));
        }
    }
    if t.memory_ran_out {
        note.push_str(MEMORY_NOTE);
    }
    note.push_str(NOTE_TAIL);
    Some(format!("{note}\n\n{original}"))
}

fn cut_off(t: &RunningTurn) -> Option<Step> {
    steps_of(t).into_iter().rev().find(|s| !s.done)
}

/// The step that was cut off mid-call (its raw name, for the note's meta).
pub fn cut_off_step(t: &RunningTurn) -> Option<String> {
    cut_off(t).map(|s| s.name)
}

/// The chat's note when the reply continues by itself. The cut-off step is said in plain words
/// ([`tool_words::doing`], 33n), set off by commas so an MCP fallback's "(server)" never nests in
/// brackets; a step that doesn't change anything needs no checking, so the bot just carries on.
pub fn note_text(t: &RunningTurn) -> String {
    let name = &t.kwant_name;
    if t.memory_ran_out {
        let begins = format!("The computer probably ran out of memory, so kwant restarted while {name} was replying");
        return match cut_off(t) {
            Some(step) if step.read_only => format!(
                "{begins}, in the middle of {}. That step doesn't change anything, so {name} is carrying on.",
                tool_words::doing(&step.name, None)
            ),
            Some(step) => format!(
                "{begins}, in the middle of {}. {name} is continuing now and checks first whether that step already took effect.",
                tool_words::doing(&step.name, None)
            ),
            None => format!("{begins}. {name} is continuing now."),
        };
    }
    match cut_off(t) {
        Some(step) if step.read_only => format!(
            "kwant restarted while {name} was replying, in the middle of {}. That step doesn't change anything, so {name} is carrying on.",
            tool_words::doing(&step.name, None)
        ),
        Some(step) => format!(
            "kwant restarted while {name} was replying, in the middle of {}, so {name} is continuing it now and checks first whether that step already took effect.",
            tool_words::doing(&step.name, None)
        ),
        None => format!("kwant restarted while {name} was replying, so {name} is continuing it now."),
    }
}

/// The meta that note is saved with.
pub fn note_meta(t: &RunningTurn) -> Value {
    serde_json::json!({
        "kind": "turn_resumed_after_restart",
        "kwant_id": t.kwant_id,
        "kwant_name": t.kwant_name,
        "turn_id": t.turn_id,
        "started_at": t.started_at,
        "cut_off_step": cut_off_step(t),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn turn(steps: &[Step], resumed: Option<bool>) -> RunningTurn {
        RunningTurn {
            turn_id: "t1".into(),
            kwant_id: "k1".into(),
            kwant_name: "Ben".into(),
            prompt: Some("post the launch note".into()),
            steps: Some(serde_json::to_string(steps).unwrap()),
            resumed,
            ..Default::default()
        }
    }

    fn step(name: &str, done: bool) -> Step {
        Step { id: format!("id-{name}"), name: name.into(), args: r#"{"x":1}"#.into(), read_only: read_only(name), done, sends: false }
    }

    #[test]
    fn a_control_says_it_sends_when_a_sending_word_stands_whole_in_it() {
        for label in ["Send", "SEND", "Send newsletter", "Post reply", "Pay €60", "Buy now", "Re-send", "Reply (field)"] {
            assert!(says_it_sends(label), "{label}");
        }
        for label in ["Posts", "Sender", "Payments", "PayPal", "Next page", ""] {
            assert!(!says_it_sends(label), "{label}");
        }
    }

    #[test]
    fn a_control_that_orders_books_or_subscribes_says_it_sends() {
        for label in [
            "Place order", "Place your order", "PLACE ORDER \u{2192}", "Checkout", "Check out", "Subscribe", "Subscribe now",
            "Confirm order", "Confirm my purchase", "Confirm payment", "Confirm booking",
        ] {
            assert!(says_it_sends(label), "{label}");
        }
        for label in [
            "Subscribed", "Subscribers", "Unsubscribe", "Confirm", "Confirm age", "Order history", "Your order", "Place", "Order a place",
            "Check out our blog", "Booking",
        ] {
            assert!(!says_it_sends(label), "{label}");
        }
    }

    #[test]
    fn a_control_that_checks_out_says_it_sends_whatever_follows_about_the_order() {
        for label in [
            "Check out now", "CHECK OUT NOW \u{2192}", "Check out with PayPal", "Check out with Shop Pay", "Check out with a credit card",
            "Check out as guest", "Check out as a guest", "Check out your cart", "Check out my bag", "Check out your basket",
            "Check out your order", "Check out securely", "Check out securely with Klarna", "Check out your cart now", "Continue to check out now",
        ] {
            assert!(says_it_sends(label), "{label}");
        }
    }

    #[test]
    fn a_control_that_shows_something_to_look_at_does_not_say_it_sends() {
        for label in [
            "Check out our blog", "Check out the new collection", "Check out what's new", "Check out now trending", "Check out with our guide",
            "Check out with", "Check out as seen on TV", "Check out your order history", "Check out our bags", "Check out my bag collection",
            "Check out your basketball stats", "Check out secure payments", "Check in now", "Checked out now",
        ] {
            assert!(!says_it_sends(label), "{label}");
        }
    }

    #[test]
    fn reads_are_told_apart_from_steps_that_act() {
        for name in ["Read", "Grep", "WebFetch", "TaskCreate", "TaskUpdate", "TaskList", "TaskGet", "mcp__browser__agent_browser_snapshot", "mcp__kwnt_tools__memory_search", "mcp__x__list_issues", "mcp__browser__agent_browser_get_text", "mcp__gh__get_file"] {
            assert!(read_only(name), "{name}");
        }
        for name in ["Bash", "Write", "Edit", "mcp__browser__agent_browser_click", "mcp__slack__send_message", "mcp__gh__create_pull_request", "mcp__stripe__charge", "shell", "apply_patch", "mcp__browser__agent_browser_open", "Task", "TaskStop"] {
            assert!(!read_only(name), "{name}");
        }
    }

    #[test]
    fn steps_are_recorded_as_they_start_and_finish() {
        let mut s = Steps::default();
        assert!(s.saw(&RuntimeEvent::ToolCallPending { id: "a".into(), name: "Bash".into(), args: json!({"command": "x".repeat(500)}) }));
        assert!(!s.saw(&RuntimeEvent::Progress));
        assert!(s.saw(&RuntimeEvent::ToolCallCompleted { id: "a".into(), result: json!({}) }));
        assert!(!s.saw(&RuntimeEvent::ToolCallCompleted { id: "zz".into(), result: json!({}) }));
        let v: Vec<Step> = serde_json::from_str(&s.json()).unwrap();
        assert_eq!(v.len(), 1);
        assert!(v[0].done && !v[0].read_only);
        assert!(v[0].args.chars().count() <= MAX_ARGS_CHARS + 1, "args are clipped");
        for i in 0..20 {
            s.saw(&RuntimeEvent::ToolCallPending { id: i.to_string(), name: "Read".into(), args: json!({}) });
        }
        let v: Vec<Step> = serde_json::from_str(&s.json()).unwrap();
        assert_eq!(v.len(), MAX_STEPS, "only the newest are kept");
        assert_eq!(v.last().unwrap().id, "19");
    }

    #[test]
    fn a_step_that_acts_locally_is_checked_before_it_runs_again() {
        let p = prompt(&turn(&[step("Read", true), step("Edit", false)], None)).unwrap();
        assert!(p.contains("`Edit` with {\"x\":1} was cut off mid-call"), "{p}");
        assert!(p.contains("Check first whether it took effect"), "{p}");
        assert!(p.contains("If you can't tell, don't run it again: ask the person once"), "{p}");
        assert!(!p.contains("Don't do them again"), "a finished read isn't listed: {p}");
        assert!(p.ends_with("\n\npost the launch note"), "{p}");
    }

    /// deer-flow row (Ada): a step that reaches outside, cut off mid-call, is never run again by
    /// kwant or the bot on its own: the reply isn't continued and the person is asked instead.
    #[test]
    fn a_cut_off_step_that_reaches_outside_is_not_continued_and_the_person_is_asked() {
        for name in ["mcp__slack__send_message", "mcp__x__create_post", "mcp__gmail__send_email", "mcp__stripe__charge", "mcp__gh__merge_pull_request", "mcp__gh__create_pull_request", "mcp__shop__checkout", "mcp__tg__send"] {
            assert!(outward(name, "{}"), "{name}");
            let t = turn(&[step("Read", true), step(name, false)], None);
            assert!(prompt(&t).is_none(), "{name} is not continued");
            let line = outward_line(&t, &cut_off_outward(&t).unwrap());
            assert!(line.contains(", which may already have gone out. "), "{line}");
            assert!(!line.contains(name) && !line.contains('`'), "the person reads plain words, not the tool id: {line}");
            assert!(line.ends_with("then tell Ben in the chat whether to do it again."), "{line}");
        }
        // A shell command or a click is outward when its arguments say so
        assert!(outward("Bash", r#"{"command":"git push origin main"}"#));
        assert!(outward("Bash", r#"{"command":"curl -X POST https://api.example.com/pay"}"#));
        assert!(outward("mcp__browser__agent_browser_click", r#"{"element":"Post","ref":"\"post\""}"#));
        assert!(!outward("Bash", r#"{"command":"cargo test"}"#));
        assert!(!outward("mcp__browser__agent_browser_click", r#"{"ref":"e12"}"#));
        // Reads and local edits never are, even when a word matches
        for name in ["Read", "mcp__gmail__list_messages", "mcp__slack__get_message", "Edit", "Write", "mcp__x__search_posts", "mcp__gh__get_pull_request"] {
            assert!(!outward(name, "{}"), "{name}");
        }
        // A finished outward step isn't cut off: it's listed as done, never repeated
        let t = turn(&[step("mcp__slack__send_message", true), step("Read", false)], None);
        assert!(cut_off_outward(&t).is_none());
        assert!(prompt(&t).unwrap().contains("Don't do them again"));
    }

    /// The browser step saved with the reply counts like a cut-off one, whatever the engine
    /// reported about it; a harmless or unreadable one changes nothing.
    #[test]
    fn a_saved_browser_step_that_reaches_outside_is_not_continued() {
        let saved = |name: &str, args: &str| Some(json!({"id": "", "name": name, "args": args, "read_only": false, "done": false}).to_string());
        let click = r#"{"action":"click","text":"Send"}"#;
        let send = saved("browser_act", click);
        let reported_done = Step { args: click.into(), ..step("mcp__kwnt_tools__browser_act", true) };
        for steps in [vec![], vec![step("Read", true)], vec![reported_done]] {
            let t = RunningTurn { browser_step: send.clone(), ..turn(&steps, None) };
            assert!(prompt(&t).is_none(), "{steps:?}");
            let line = outward_line(&t, &cut_off_outward(&t).unwrap());
            assert!(line.contains("in the middle of using the browser, which may already have gone out."), "{line}");
        }
        // A reported cut-off step that reaches outside is still the one named
        let t = RunningTurn { browser_step: send, ..turn(&[step("mcp__slack__send_message", false)], None) };
        assert_eq!(cut_off_outward(&t).unwrap().name, "mcp__slack__send_message");
        for other in [None, Some(String::new()), Some("not json".into()), saved("browser_act", r#"{"action":"scroll"}"#), saved("browser_page", "{}")] {
            let t = RunningTurn { browser_step: other.clone(), ..turn(&[step("Bash", false)], None) };
            assert!(cut_off_outward(&t).is_none(), "{other:?}");
            assert_eq!(prompt(&t), prompt(&turn(&[step("Bash", false)], None)), "{other:?}");
        }
    }

    #[test]
    fn a_read_is_simply_run_again_and_finished_actions_are_not_repeated() {
        let p = prompt(&turn(&[step("Bash", true), step("mcp__browser__agent_browser_snapshot", false)], None)).unwrap();
        assert!(p.contains("It only reads, so run it again if you still need it."), "{p}");
        assert!(!p.contains("Check first whether it took effect"), "{p}");
        assert!(p.contains("These steps finished before the restart and may have changed something: `Bash`"), "{p}");
    }

    #[test]
    fn a_continuation_is_not_continued_again_and_an_old_row_is_not_continued() {
        assert!(prompt(&turn(&[], Some(true))).is_none());
        assert!(prompt(&RunningTurn { prompt: None, ..turn(&[], None) }).is_none());
        // No steps at all: still continued, with no step lines
        let p = prompt(&turn(&[], None)).unwrap();
        assert!(!p.contains("mid-call"), "{p}");
    }

    /// 33n: the chat note says the cut-off step in plain words, never a backticked tool id. A
    /// step that acted keeps the "checks first" clause; a step that only read just carries on.
    #[test]
    fn the_chat_note_says_the_cut_off_step_in_plain_words() {
        let t = turn(&[step("Read", true), step("Bash", false)], None);
        assert_eq!(
            note_text(&t),
            "kwant restarted while Ben was replying, in the middle of running a command, so Ben is continuing it now and checks first whether that step already took effect."
        );
        assert_eq!(note_meta(&t)["cut_off_step"], "Bash", "the meta keeps the raw name");

        let t = turn(&[step("WebFetch", false)], None);
        assert_eq!(note_text(&t), "kwant restarted while Ben was replying, in the middle of opening a page. That step doesn't change anything, so Ben is carrying on.");
        assert_eq!(note_meta(&t)["cut_off_step"], "WebFetch");

        // An MCP read reads as its server's words; an unknown one as its spaced name and server
        let t = turn(&[step("mcp__gh__get_file", false)], None);
        assert_eq!(note_text(&t), "kwant restarted while Ben was replying, in the middle of using get file (gh). That step doesn't change anything, so Ben is carrying on.");
        let t = turn(&[step("mcp__srv__foo_bar", false)], None);
        assert!(note_text(&t).contains(", in the middle of using foo bar (srv), so Ben is continuing it now and checks first"), "{}", note_text(&t));

        // No step: today's sentence, byte for byte
        assert_eq!(note_text(&turn(&[], None)), "kwant restarted while Ben was replying, so Ben is continuing it now.");
        // Only finished steps: nothing was cut off
        assert_eq!(note_text(&turn(&[step("Bash", true)], None)), "kwant restarted while Ben was replying, so Ben is continuing it now.");

        for name in ["Bash", "Edit", "Write", "WebFetch", "WebSearch", "Read", "mcp__slack__send_message", "mcp__gh__create_pull_request", "mcp__browser__agent_browser_snapshot", "Task", "mcp__x__`q`"] {
            let text = note_text(&turn(&[step(name, false)], None));
            assert!(!text.contains('`'), "no backtick in the person's note: {text}");
            assert!(!text.contains("(in the middle of"), "commas set off the step, never brackets: {text}");
        }
    }

    /// 33n: the note when a step that reaches outside was cut off says it in plain words too.
    #[test]
    fn the_outward_note_says_the_step_in_plain_words() {
        let t = turn(&[step("Read", true), step("mcp__slack__send_message", false)], None);
        let line = outward_line(&t, &cut_off_outward(&t).unwrap());
        assert_eq!(
            line,
            "Ben's reply was cut off when kwant restarted, in the middle of sending a message on Slack, which may already have gone out. \
             kwant won't run it again by itself. Check whether it went out, then tell Ben in the chat whether to do it again."
        );
        let t = turn(&[step("mcp__shop__checkout", false)], None);
        let line = outward_line(&t, &cut_off_outward(&t).unwrap());
        assert!(line.contains("in the middle of using checkout (shop), which may already have gone out."), "{line}");
        // A shell command that pushes
        let t = turn(&[Step { args: r#"{"command":"git push origin main"}"#.into(), ..step("Bash", false) }], None);
        let line = outward_line(&t, &cut_off_outward(&t).unwrap());
        assert!(line.contains("in the middle of running a command, which may already have gone out."), "{line}");
    }

    /// check-question-row-says-check: a bot's row shows only the question of both lines that ask the person to check
    /// first (`checkLine`, frontend/src/chatsTab.ts), so each has a sentence that starts with "Check whether".
    /// Reword that opening only together with the row.
    #[test]
    fn both_lines_that_ask_to_check_first_have_a_sentence_the_row_can_show() {
        use crate::server::busy_retry::{ask_line, Exit};
        for name in ["Ben", "Dr. Ann", "O'Neil"] {
            let mut t = turn(&[step("mcp__slack__send_message", false)], None);
            t.kwant_name = name.into();
            let restart = outward_line(&t, &cut_off_outward(&t).unwrap());
            let busy = ask_line(name, &Exit::Outward);
            for (line, went) in [(restart, "out"), (busy, "through")] {
                let question = format!(". Check whether it went {went}, then tell {name} in the chat whether to do it again.");
                assert!(line.ends_with(&question), "{line}");
            }
        }
    }

    fn out_of_memory(steps: &[Step]) -> RunningTurn {
        RunningTurn { memory_ran_out: true, ..turn(steps, None) }
    }

    #[test]
    fn after_memory_ran_out_the_chat_note_says_so() {
        assert_eq!(
            note_text(&out_of_memory(&[step("Bash", false)])),
            "The computer probably ran out of memory, so kwant restarted while Ben was replying, in the middle of running a command. \
             Ben is continuing now and checks first whether that step already took effect."
        );
        assert_eq!(
            note_text(&out_of_memory(&[step("WebFetch", false)])),
            "The computer probably ran out of memory, so kwant restarted while Ben was replying, in the middle of opening a page. \
             That step doesn't change anything, so Ben is carrying on."
        );
        assert_eq!(note_text(&out_of_memory(&[])), "The computer probably ran out of memory, so kwant restarted while Ben was replying. Ben is continuing now.");
    }

    #[test]
    fn after_memory_ran_out_the_line_that_asks_to_check_says_so_and_keeps_its_question() {
        let t = out_of_memory(&[step("mcp__slack__send_message", false)]);
        let line = outward_line(&t, &cut_off_outward(&t).unwrap());
        assert_eq!(
            line,
            "Ben's reply was cut off in the middle of sending a message on Slack, which may already have gone out: the computer probably \
             ran out of memory, so kwant restarted. kwant won't run that step again by itself. Check whether it went out, then tell Ben \
             in the chat whether to do it again."
        );
        let row = crate::server::stopped::title(&line, 120);
        assert!(row.ends_with("Check whether it went out, then tell Ben in the chat whether to do it again."), "{row}");
        // Needs you keeps at most 320 characters: a bot's name of 20 letters fits
        let long = RunningTurn { kwant_name: "N".repeat(20), ..t };
        assert!(outward_line(&long, &cut_off_outward(&long).unwrap()).chars().count() <= 320);
    }

    #[test]
    fn after_memory_ran_out_a_reply_that_does_not_go_on_says_so_in_both_places() {
        let (plain, memory) = (turn(&[], Some(true)), RunningTurn { resumed: Some(true), ..out_of_memory(&[]) });
        assert_eq!(interrupted_line(&plain), "This reply from Ben was interrupted by a restart. Send your message again to retry.");
        assert_eq!(interrupted_ask(&plain), "Ben's reply was cut off when kwant restarted. Retry in the chat sends your message again.");
        assert_eq!(
            interrupted_line(&memory),
            "This reply from Ben was interrupted by a restart, probably because the computer ran out of memory. Send your message again to retry."
        );
        let ask = interrupted_ask(&memory);
        assert_eq!(ask, "Ben's reply was cut off: the computer probably ran out of memory. Retry in the chat sends your message again.");
        assert_eq!(crate::server::stopped::title(&ask, 120), ask, "a row shows all of it");
    }

    /// The bot's note gets one more line, before its end; the person's message is found in both.
    #[test]
    fn after_memory_ran_out_the_bot_is_told_to_start_fewer_programs() {
        for steps in [vec![], vec![step("Bash", true), step("Bash", false)]] {
            let (plain, memory) = (prompt(&turn(&steps, None)).unwrap(), prompt(&out_of_memory(&steps)).unwrap());
            assert!(!plain.contains("memory"), "{plain}");
            assert_eq!(memory, plain.replacen(NOTE_TAIL, &format!("{MEMORY_NOTE}{NOTE_TAIL}"), 1));
            assert_eq!(request(&plain), Some("post the launch note"));
            assert_eq!(request(&memory), Some("post the launch note"));
        }
        assert!(MEMORY_NOTE.contains("Start fewer programs at once"));
    }

    /// 33n: the model still gets the exact tool names in its bracketed note.
    #[test]
    fn the_models_note_keeps_the_exact_tool_names() {
        let p = prompt(&turn(&[step("Bash", true), step("WebFetch", false)], None)).unwrap();
        assert!(p.contains("These steps finished before the restart and may have changed something: `Bash` with {\"x\":1}"), "{p}");
        assert!(p.contains("The step `WebFetch` with {\"x\":1} was cut off mid-call."), "{p}");
    }
}
