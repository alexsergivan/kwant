//! The strip under the menu bar: what a server is using on this Mac, with Stop. This is what it
//! says; strip.html draws it and `window.rs` puts its window up.

use super::Inner;
use serde::Serialize;
use std::time::{Duration, Instant};

/// How long the strip stays after the last call ends, so it doesn't flicker between calls, and how
/// long "Turn back on" is offered after Stop.
pub const LINGER: Duration = Duration::from_secs(10);

/// One shared server with a call running.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Using {
    pub share_id: String,
    pub name: String,
    /// The bot of its newest call, and the tool it called.
    pub bot: String,
    pub avatar: Option<String>,
    pub tool: String,
}

/// What one strip shows. Every word of a server is text for the page, never markup.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Strip {
    /// "using" or "stopped".
    pub kind: &'static str,
    pub title: String,
    pub detail: Option<String>,
    pub bot: Option<String>,
    pub avatar: Option<String>,
    /// What Stop would stop.
    pub shares: Vec<String>,
}

/// The servers in use on `origin`, in the order their first running call arrived. A call that was
/// dropped doesn't count, even while its program still works on it.
pub(super) fn using(inner: &Inner, origin: &str) -> Vec<Using> {
    let mut calls: Vec<_> = inner.calls.values().filter(|c| c.origin == origin && c.cancel.is_some()).collect();
    calls.sort_by_key(|c| c.seq);
    let mut out: Vec<Using> = Vec::new();
    for call in calls {
        let Some(share) = inner.saved.servers.get(origin).and_then(|s| s.share(&call.share_id)) else {
            continue;
        };
        let now = Using {
            share_id: call.share_id.clone(),
            name: one_line(&share.name, 60),
            bot: one_line(&call.bot, 40),
            avatar: call.avatar.clone(),
            tool: one_line(&call.tool.replace('_', " "), 60),
        };
        match out.iter_mut().find(|u| u.share_id == now.share_id) {
            Some(seen) => *seen = now,
            None => out.push(now),
        }
    }
    out
}

/// A server's words on one line, cut to `max` characters.
pub fn one_line(text: &str, max: usize) -> String {
    let flat: String = text
        .chars()
        .map(|c| if c.is_control() || c.is_whitespace() { ' ' } else { c })
        // marks that reorder text could make one name read as another
        .filter(|c| !matches!(*c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'))
        .collect();
    let flat = flat.split(' ').filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ");
    if flat.chars().count() <= max {
        return flat;
    }
    let mut cut: String = flat.chars().take(max.saturating_sub(1)).collect();
    cut.push('…');
    cut
}

/// The server's address, cut in the middle when the line would be too long.
fn short(host: &str, room: usize) -> String {
    let chars: Vec<char> = host.chars().collect();
    let room = room.max(12);
    if chars.len() <= room {
        return host.to_string();
    }
    let tail = room / 2;
    let head = room - tail - 1;
    let mut out: String = chars[..head].iter().collect();
    out.push('…');
    out.extend(&chars[chars.len() - tail..]);
    out
}

fn listed(names: &[&str]) -> String {
    match names {
        [] => String::new(),
        [one] => one.to_string(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

/// What one server's strip remembers between calls.
#[derive(Debug, Default)]
pub struct Memory {
    shown: Vec<Using>,
    idle_since: Option<Instant>,
    stopped: Vec<(String, String)>,
    stopped_at: Option<Instant>,
}

impl Memory {
    /// The running calls changed.
    pub fn note(&mut self, using: Vec<Using>, now: Instant) {
        if !using.is_empty() {
            self.shown = using;
            self.idle_since = None;
        } else if !self.shown.is_empty() && self.idle_since.is_none() {
            self.idle_since = Some(now);
        }
    }

    pub fn stopped(&mut self, share_id: &str, name: &str, now: Instant) {
        // a later Stop adds to what "Turn back on" brings back while it is still offered
        if self.stopped_at.is_none_or(|at| now.duration_since(at) >= LINGER) {
            self.stopped.clear();
        }
        self.shown.retain(|u| u.share_id != share_id);
        if !self.stopped.iter().any(|(id, _)| id == share_id) {
            self.stopped.push((share_id.to_string(), one_line(name, 60)));
        }
        self.stopped_at = Some(now);
    }

    pub fn turned_on(&mut self, share_id: &str) {
        self.stopped.retain(|(id, _)| id != share_id);
    }

    pub fn take_stopped(&mut self) -> Vec<String> {
        self.stopped_at = None;
        std::mem::take(&mut self.stopped).into_iter().map(|(id, _)| id).collect()
    }

    fn lingering(&self, now: Instant) -> bool {
        !self.shown.is_empty() && self.idle_since.is_none_or(|at| now.duration_since(at) < LINGER)
    }

    /// The servers the strip names as in use, as `(share_id, name)`: the menu's Stop rows.
    pub fn in_view(&self, now: Instant) -> Vec<(String, String)> {
        if !self.lingering(now) {
            return Vec::new();
        }
        self.shown.iter().map(|u| (u.share_id.clone(), u.name.clone())).collect()
    }

    pub fn strip(&self, host: &str, now: Instant) -> Option<Strip> {
        if self.lingering(now) {
            let shares = self.shown.iter().map(|u| u.share_id.clone()).collect();
            return Some(match self.shown.as_slice() {
                [one] => {
                    let named = !one.bot.is_empty();
                    Strip {
                        kind: "using",
                        title: format!(
                            "{} is using {}",
                            short(host, 34usize.saturating_sub(one.name.chars().count())),
                            one.name
                        ),
                        detail: named.then(|| format!("{}: {}", one.bot, one.tool)),
                        bot: named.then(|| one.bot.clone()),
                        avatar: one.avatar.clone(),
                        shares,
                    }
                }
                many => Strip {
                    kind: "using",
                    title: format!("{} is using {} things", short(host, 28), many.len()),
                    detail: Some(listed(&many.iter().map(|u| u.name.as_str()).collect::<Vec<_>>())),
                    bot: None,
                    avatar: None,
                    shares,
                },
            });
        }
        let fresh = self.stopped_at.is_some_and(|at| now.duration_since(at) < LINGER);
        if !fresh || self.stopped.is_empty() {
            return None;
        }
        let names: Vec<&str> = self.stopped.iter().map(|(_, n)| n.as_str()).collect();
        Some(Strip {
            kind: "stopped",
            title: format!("{} {} stopped", listed(&names), if names.len() == 1 { "is" } else { "are" }),
            detail: Some(format!("Off for {host}")),
            bot: None,
            avatar: None,
            shares: Vec::new(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn using(id: &str, name: &str, bot: &str) -> Using {
        Using { share_id: id.into(), name: name.into(), bot: bot.into(), avatar: None, tool: "start playtest".into() }
    }

    #[test]
    fn the_strip_stays_for_ten_seconds_after_the_last_call_and_offers_to_undo_a_stop() {
        let t = Instant::now();
        let after = |s: u64| t + Duration::from_secs(s);
        let mut memory = Memory::default();
        assert_eq!(memory.strip("kwant.example.com", t), None);
        memory.note(vec![using("1", "Roblox Studio", "Scripter")], t);
        let strip = memory.strip("kwant.example.com", after(60)).expect("while a call runs, however long");
        assert_eq!(strip.title, "kwant.example.com is using Roblox Studio");
        assert_eq!(strip.detail.as_deref(), Some("Scripter: start playtest"));
        memory.note(Vec::new(), after(60));
        assert!(memory.strip("h", after(69)).is_some());
        assert_eq!(memory.strip("h", after(70)), None);

        memory.note(vec![using("1", "Roblox Studio", ""), using("2", "Blender", "Scripter")], after(80));
        let strip = memory.strip("h", after(80)).unwrap();
        assert_eq!(
            (strip.title.as_str(), strip.detail.as_deref()),
            ("h is using 2 things", Some("Roblox Studio and Blender"))
        );
        memory.stopped("1", "Roblox Studio", after(81));
        assert_eq!(memory.strip("h", after(81)).unwrap().title, "h is using Blender", "the other stays in view");
        memory.stopped("2", "Blender", after(82));
        memory.note(Vec::new(), after(82));
        let strip = memory.strip("h", after(83)).unwrap();
        assert_eq!((strip.kind, strip.title.as_str()), ("stopped", "Roblox Studio and Blender are stopped"));
        assert_eq!(strip.detail.as_deref(), Some("Off for h"));
        assert_eq!(memory.strip("h", after(92)), None);
        assert_eq!(memory.take_stopped(), ["1", "2"]);
    }

    #[test]
    fn a_servers_words_stay_on_one_line_and_long_addresses_are_cut_in_the_middle() {
        assert_eq!(one_line("a\nb\u{202e}c\t <b>", 40), "a bc <b>");
        assert_eq!(one_line(&"x".repeat(80), 10).chars().count(), 10);
        let mut memory = Memory::default();
        memory.note(vec![using("1", "Roblox Studio", "")], Instant::now());
        let title = memory.strip("a-very-long-host-name.kwant.example.com", Instant::now()).unwrap().title;
        assert!(
            title.ends_with(" is using Roblox Studio") && title.contains('…') && title.starts_with("a-very"),
            "{title}"
        );
    }
}
