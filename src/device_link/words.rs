//! mac-link: why a call to a server shared from a Mac didn't give a result, and the words for it.
//! One place for all of them: what the bot reads ([`CallFail`]'s `Display`), what the person reads
//! in the chat ([`CallFail::line`]), and telling one from the other in an engine's error text
//! ([`Why::read`]).

use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Why {
    /// The Mac isn't connected. The call was never sent.
    Offline,
    /// Switched off or stopped on the Mac, or removed here. Never sent, or refused there.
    Off,
    /// Shared, but the program isn't running. Never sent, or refused there.
    NotRunning,
    /// No place for one more call. Never sent, or refused there.
    Busy,
    /// Its arguments are over the limit. Never sent.
    InputTooLarge,
    /// The connection ended after the call was sent: nobody knows how far it got.
    Lost,
    /// Sent, and no answer within this many seconds.
    TooSlow(u64),
    /// Sent, and stopped on the Mac.
    Stopped,
    /// It ran, and its result is over the limit.
    ResultTooLarge,
    /// The server or the Mac answered with an error, in its own words.
    Failed(String),
}

/// Never sent: what a bot can rely on.
const NOT_RUN: &str = "It didn't run.";

impl Why {
    /// Whether nothing happened on the Mac.
    pub fn never_ran(&self) -> bool {
        matches!(self, Why::Offline | Why::Off | Why::NotRunning | Why::Busy | Why::InputTooLarge)
    }

    /// The word in the log and in a chat line's `meta`.
    pub fn as_str(&self) -> &'static str {
        match self {
            Why::Offline => "offline",
            Why::Off => "off",
            Why::NotRunning => "not_running",
            Why::Busy => "busy",
            Why::InputTooLarge => "input_too_large",
            Why::Lost => "lost",
            Why::TooSlow(_) => "timeout",
            Why::Stopped => "stopped",
            Why::ResultTooLarge => "too_large",
            Why::Failed(_) => "failed",
        }
    }

    /// What a failed call's text says about the connection, when it is one of the sentences below.
    /// An engine may put its own words around it. `None` for the tool's own errors, and for the
    /// ones that say nothing about the connection (busy, too large).
    pub fn read(text: &str) -> Option<Why> {
        let has = |s: &str| text.contains(s);
        if has(" is offline, so ") && has(NOT_RUN) {
            Some(Why::Offline)
        } else if has(" is no longer shared from ") && has(NOT_RUN) {
            Some(Why::Off)
        } else if has(" isn't running on ") && has(NOT_RUN) {
            Some(Why::NotRunning)
        } else if has("The connection to ") && has(" was lost during this step. ") {
            Some(Why::Lost)
        } else {
            let (_, rest) = text.split_once(" didn't answer within ")?;
            let (secs, rest) = rest.split_once(" seconds. ")?;
            rest.starts_with("It may still have done it.").then_some(Why::TooSlow(secs.parse().ok()?))
        }
    }
}

/// A shared server's name as people write it: "Photo Desk" for the row "Photo_Desk".
pub fn readable(name: &str) -> String {
    name.replace('_', " ")
}

/// One call that gave no result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CallFail {
    pub why: Why,
    /// The shared server, readable.
    pub server: String,
    /// The Mac's name; empty when it has none.
    pub mac: String,
}

impl CallFail {
    pub fn new(why: Why, server_name: &str, mac: &str) -> Self {
        Self { why, server: readable(server_name), mac: mac.to_string() }
    }

    fn mac(&self, starts: bool) -> &str {
        match (self.mac.is_empty(), starts) {
            (false, _) => &self.mac,
            (true, true) => "Your Mac",
            (true, false) => "your Mac",
        }
    }

    /// The chat line for the person, about the connection only. `None`: nothing to tell them.
    pub fn line(&self, bot: &str) -> Option<String> {
        let (server, mac) = (&self.server, self.mac(false));
        Some(match &self.why {
            Why::Offline => format!("{bot} couldn’t use {server}: {mac} is offline. Open kwant on it."),
            Why::Off => format!("{server} was turned off on {mac}. Turn it on there to use it again."),
            Why::NotRunning => {
                format!("{bot} couldn’t use {server}: it isn’t running on {mac}. Open Share in kwant’s menu there to see why.")
            }
            Why::Lost => {
                format!("{} went offline while {bot} was using {server}. What it had started may have finished there.", self.mac(true))
            }
            Why::TooSlow(secs) => format!("{server} on {mac} didn’t answer {bot} in {secs} seconds. It may still have done it."),
            Why::Busy | Why::InputTooLarge | Why::Stopped | Why::ResultTooLarge | Why::Failed(_) => return None,
        })
    }

    /// [`Self::line`] once the server can be used again. The page adds "It works again." to it.
    /// `None`: that says nothing about this failure, so the line stays as it is.
    pub fn line_when_back(&self, bot: &str) -> Option<String> {
        let (server, mac) = (&self.server, self.mac(false));
        match &self.why {
            Why::Offline => Some(format!("{bot} couldn’t use {server}: {mac} was offline.")),
            Why::Off => Some(format!("{bot} couldn’t use {server}: it was turned off on {mac}.")),
            Why::NotRunning => Some(format!("{bot} couldn’t use {server}: it wasn’t running on {mac}.")),
            Why::Lost => self.line(bot),
            _ => None,
        }
    }
}

/// What the bot reads.
impl fmt::Display for CallFail {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (server, mac) = (&self.server, self.mac(false));
        match &self.why {
            Why::Offline => {
                write!(f, "{} is offline, so {server} can't be used right now. {NOT_RUN} Ask them to open kwant on that Mac.", self.mac(true))
            }
            Why::Off => write!(f, "{server} is no longer shared from {mac}. {NOT_RUN}"),
            Why::NotRunning => write!(f, "{server} isn't running on {mac}. {NOT_RUN}"),
            Why::Busy => write!(f, "{} is busy with other steps. {NOT_RUN} Try again in a moment.", self.mac(true)),
            Why::InputTooLarge => write!(f, "This step's input is too large to send to {mac} (over 900 KB). {NOT_RUN}"),
            Why::Lost => {
                write!(f, "The connection to {mac} was lost during this step. It may or may not have finished. Check before trying again.")
            }
            Why::TooSlow(secs) => write!(f, "{server} on {mac} didn't answer within {secs} seconds. It may still have done it."),
            Why::Stopped => write!(f, "This step was stopped on {mac}. It may have done part of its work."),
            Why::ResultTooLarge => {
                write!(f, "{server} on {mac} finished this step, but its result is too large to send. Ask for less at once.")
            }
            Why::Failed(said) if said.is_empty() => write!(f, "{server} on {mac} couldn't finish this step."),
            Why::Failed(said) => write!(f, "{server} on {mac} couldn't finish this step: {said}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: fn() -> Vec<Why> = || {
        vec![
            Why::Offline,
            Why::Off,
            Why::NotRunning,
            Why::Busy,
            Why::InputTooLarge,
            Why::Lost,
            Why::TooSlow(60),
            Why::Stopped,
            Why::ResultTooLarge,
            Why::Failed("unknown tool".into()),
        ]
    };

    #[test]
    fn the_bots_sentence_names_the_server_and_the_mac_and_says_whether_it_ran() {
        let say = |why| CallFail::new(why, "Photo_Desk", "Ben's Mac").to_string();
        assert_eq!(
            say(Why::Offline),
            "Ben's Mac is offline, so Photo Desk can't be used right now. It didn't run. Ask them to open kwant on that Mac."
        );
        assert_eq!(say(Why::TooSlow(60)), "Photo Desk on Ben's Mac didn't answer within 60 seconds. It may still have done it.");
        for why in ALL() {
            assert_eq!(why.never_ran(), say(why.clone()).contains(NOT_RUN), "{why:?}");
        }
    }

    #[test]
    fn a_sentence_is_known_again_inside_an_engines_own_words() {
        for why in ALL() {
            let text = format!("<tool_use_error>{}</tool_use_error>", CallFail::new(why.clone(), "echo", ""));
            let known = CallFail::new(why.clone(), "echo", "").line("Ben").is_some();
            assert_eq!(Why::read(&text), known.then_some(why), "{text}");
        }
        for tools_own in ["Blender isn't running on port 9876", "the server didn't answer within a minute", "", "It didn't run."] {
            assert_eq!(Why::read(tools_own), None, "{tools_own}");
        }
    }

    #[test]
    fn a_mac_without_a_name_is_your_mac() {
        let fail = |why| CallFail::new(why, "echo", "");
        assert!(fail(Why::Offline).to_string().starts_with("Your Mac is offline"));
        assert_eq!(fail(Why::Offline).line("Ben").unwrap(), "Ben couldn’t use echo: your Mac is offline. Open kwant on it.");
        assert!(fail(Why::Lost).line("Ben").unwrap().starts_with("Your Mac went offline while Ben"));
    }
}
