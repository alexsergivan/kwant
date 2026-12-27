//! What the Share window shows for one server: its rows and its one status line. The words are
//! Mira's (mac-link design, "Exact words"); share.html only draws what is here.

use super::found::{self, Found};
use super::run::State;
use super::store::{Cleared, Program, Saved};
use super::{Inner, Status};
use serde_json::{json, Value};

/// One row of the window, before its words.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    /// What the page calls it: the share's id, or a hash of an unshared server's name and command.
    pub id: String,
    pub share_id: Option<String>,
    pub name: String,
    /// What a switch turned on would run, or what runs now.
    pub program: Program,
    pub found_in: Vec<String>,
    pub by_command: bool,
    pub on: bool,
    /// The config file has a different command than the one that is shared.
    pub newer: Option<(Program, Vec<String>)>,
}

/// Names a server by its name and everything that would run. It is an unshared row's id, and what
/// the page sends back with a click that starts a command: the one it was showing.
pub(super) fn stamp(name: &str, program: &Program) -> String {
    let text = json!([name, program.command, program.args, program.env]).to_string();
    let digest = ring::digest::digest(&ring::digest::SHA256, text.as_bytes());
    format!("f:{}", super::store::hex(&digest.as_ref()[..12]))
}

/// The servers found on this Mac and those added by command, with what is shared with `origin`
/// laid over them. Those added by command come first.
pub fn rows(saved: &Saved, origin: &str, found: &[Found]) -> Vec<Row> {
    let shares = saved.servers.get(origin).map(|s| s.shares.as_slice()).unwrap_or_default();
    let mut base: Vec<Found> = found::added_rows(&saved.added).collect();
    base.reverse(); // the last one added goes to the top
    base.extend(found.iter().cloned());
    let mut taken = vec![false; base.len()];
    // exact matches first: the same name can be found twice with two commands
    let matched: Vec<Option<usize>> = shares
        .iter()
        .map(|share| {
            let at = base.iter().enumerate().position(|(i, b)| {
                !taken[i]
                    && b.name == share.name
                    && b.program == share.program
                    && b.found_in.is_empty() == share.found_in.is_empty()
            })?;
            taken[at] = true;
            Some(at)
        })
        .collect();
    let mut rows: Vec<(usize, Row)> = Vec::new();
    for (share, at) in shares.iter().zip(matched) {
        let mut row = Row {
            id: share.share_id.clone(),
            share_id: Some(share.share_id.clone()),
            name: share.name.clone(),
            program: share.program.clone(),
            found_in: share.found_in.clone(),
            by_command: share.found_in.is_empty(),
            on: share.on,
            newer: None,
        };
        let at = match at {
            Some(at) => {
                row.found_in = base[at].found_in.clone();
                at
            }
            // the config it came from has another command under this name now
            None => match base.iter().enumerate().position(|(i, b)| {
                !taken[i] && b.name == share.name && b.found_in.iter().any(|s| share.found_in.contains(s))
            }) {
                Some(at) => {
                    taken[at] = true;
                    if share.on {
                        row.newer = Some((base[at].program.clone(), base[at].found_in.clone()));
                    } else {
                        row.program = base[at].program.clone();
                        row.found_in = base[at].found_in.clone();
                    }
                    at
                }
                // gone from the config: the shared copy keeps working, and is listed while on
                None if share.on => usize::MAX,
                None => continue,
            },
        };
        rows.push((at, row));
    }
    for (at, b) in base.into_iter().enumerate() {
        if !taken[at] {
            let row = Row {
                id: stamp(&b.name, &b.program),
                share_id: None,
                by_command: b.found_in.is_empty(),
                name: b.name,
                program: b.program,
                found_in: b.found_in,
                on: false,
                newer: None,
            };
            rows.push((at, row));
        }
    }
    rows.sort_by_key(|(at, _)| *at);
    rows.into_iter().map(|(_, row)| row).collect()
}

fn and(names: &[String]) -> String {
    match names {
        [] => String::new(),
        [one] => one.clone(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

/// Why the server didn't take it, after "didn't take it: ".
fn why(code: &str) -> &'static str {
    use kwnt::device_link::proto::refused;
    match code {
        refused::REMOVED => "it was removed there.",
        refused::TOO_MANY => "you already share 32 servers with it.",
        refused::TOO_MANY_TOOLS => "it has more than 256 tools.",
        refused::TOOLS_TOO_BIG => "its list of tools is too big.",
        refused::SPACE => "that space isn’t there any more.",
        _ => "it couldn’t read what this Mac sent.",
    }
}

/// The env variable names a server is given. Never their values.
fn uses(program: &Program) -> Option<String> {
    let names: Vec<String> = program.env.keys().cloned().collect();
    (!names.is_empty()).then(|| format!("Uses {}", and(&names)))
}

/// Which state of the connection the window says, and its dot.
fn say(inner: &Inner, origin: &str, host: &str, label: &str, signed_in: bool) -> Value {
    let server = inner.saved.servers.get(origin);
    let status = inner.links.get(origin).map(|l| l.status.clone()).unwrap_or_default();
    let any_on = server.is_some_and(|s| s.any_on());
    let line = |dot: &str, text: String| json!({"dot": dot, "text": text, "button": null});
    if !signed_in || status == Status::SignedOut {
        return json!({"dot": "warn", "text": format!("You’re signed out of {host}, so nothing is shared."), "button": "sign_in"});
    }
    if server.is_some_and(|s| s.cleared == Some(Cleared::Removed)) && !any_on {
        return line(
            "mut",
            format!("This Mac was removed on {host}, so everything is off. Turn on what you want to share again."),
        );
    }
    match status {
        Status::AppTooOld => {
            json!({"dot": "warn", "text": "This kwant is too old to share with this server. Your choices are kept.", "button": "update"})
        }
        _ if !any_on => line("mut", "Nothing is shared yet.".into()),
        Status::ServerTooOld => {
            line("mut", format!("kwant on {host} needs an update before you can share with it. Your choices are kept."))
        }
        Status::Unreachable => {
            line("mut", format!("Can’t reach {host}. Your choices are kept and start working when it’s back."))
        }
        Status::Replaced => line(
            "mut",
            format!(
                "Another copy of kwant on this Mac is sharing with {host}, so this one isn’t. Quit both copies, \
                 then open kwant again."
            ),
        ),
        Status::Connected => line("ok", format!("Connected. The server calls this Mac “{label}”.")),
        _ => line("mut", "Connecting…".into()),
    }
}

/// Everything the window for `origin` draws.
pub(super) fn window(inner: &Inner, origin: &str, host: &str, label: &str, signed_in: bool, found: &[Found]) -> Value {
    let link = inner.links.get(origin);
    let signed_out = !signed_in || link.is_some_and(|l| l.status == Status::SignedOut);
    let spaces = link.map(|l| l.spaces.clone()).unwrap_or_default();
    let server = inner.saved.servers.get(origin);
    let rows: Vec<Value> = rows(&inner.saved, origin, found)
        .into_iter()
        .map(|row| {
            let key = (origin.to_string(), row.id.clone());
            let share = row.share_id.as_deref().and_then(|id| server?.share(id));
            let on = row.on && !signed_out;
            let runner = inner.runners.get(&key).map(|r| r.state());
            let refused = link.and_then(|l| l.refused.get(&row.id));
            let mut switch = "off";
            let mut tone = "mut";
            let mut acts: Vec<&str> = Vec::new();
            let mut pick = false;
            let line = if on {
                switch = "on";
                let needs_space = share.is_some_and(|s| s.space_id.is_none() && !s.accepted) && spaces.len() > 1;
                if needs_space {
                    switch = "busy";
                    pick = true;
                    "Which space gets it?".to_string()
                } else {
                    // where the config file now has another command than the shared copy
                    let changed = row.newer.as_ref().map(|(_, from)| and(from));
                    match (runner, changed) {
                        // "bots still use it" is only true of a copy that runs
                        (Some(State::Ready { .. }), Some(from)) => {
                            acts = vec!["use_new", "show_new"];
                            format!("Its command changed in {from}. Bots still use the one you shared.")
                        }
                        (Some(State::Ready { tools, .. }), None) => {
                            if link.is_some_and(|l| l.ids.contains_key(&row.id)) {
                                acts.push("choose_bots");
                            }
                            acts.push("show_command");
                            let space = share
                                .and_then(|s| s.space_id.as_ref())
                                .filter(|_| spaces.len() > 1)
                                .and_then(|id| spaces.iter().find(|s| &s.id == id))
                                .map(|s| format!(" in {}", super::strip::one_line(&s.name, 40)))
                                .unwrap_or_default();
                            match tools.len() {
                                0 => format!("On{space}, no tools yet"),
                                1 => format!("On{space}, 1 tool"),
                                n => format!("On{space}, {n} tools"),
                            }
                        }
                        (Some(State::Failed { .. }), Some(from)) => {
                            tone = "warn";
                            acts = vec!["use_new", "show_new", "show_details"];
                            format!("It isn’t running, and its command changed in {from}.")
                        }
                        (Some(State::Failed { .. }), None) => {
                            tone = "warn";
                            acts = vec!["show_details", "show_command"];
                            "It isn’t running. kwant keeps trying.".to_string()
                        }
                        _ => {
                            switch = "busy";
                            "Starting…".to_string()
                        }
                    }
                }
            } else if inner.did_not_start.contains_key(&key) {
                tone = "warn";
                acts = vec!["show_details", "try_again"];
                "Didn’t start, so it isn’t shared.".to_string()
            } else {
                acts.push("show_command");
                if row.by_command {
                    acts.push("remove");
                }
                match refused {
                    Some(code) => {
                        tone = "warn";
                        format!("{host} didn’t take it: {}", why(code))
                    }
                    None if row.by_command => "Added by you".to_string(),
                    None => format!("Found in {}", and(&row.found_in)),
                }
            };
            json!({
                "id": row.id,
                "name": super::strip::one_line(&row.name, 80),
                "switch": switch,
                "line": line,
                "tone": tone,
                "actions": acts,
                "pick_space": pick,
                "command": found::shown_command(&row.program),
                "uses": uses(&row.program),
                "new_command": row.newer.as_ref().map(|(p, _)| found::shown_command(p)),
                "stamp": stamp(&row.name, &row.program),
                "new_stamp": row.newer.as_ref().map(|(p, _)| stamp(&row.name, p)),
            })
        })
        .collect();
    json!({
        "host": host,
        "status": say(inner, origin, host, label, signed_in),
        "signed_out": signed_out,
        "spaces": spaces.iter().map(|s| json!({"id": s.id, "name": super::strip::one_line(&s.name, 40)})).collect::<Vec<_>>(),
        "rows": rows,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::share::store::Share;

    fn program(command: &str) -> Program {
        Program { command: command.into(), args: Vec::new(), env: Default::default() }
    }

    fn found(name: &str, command: &str) -> Found {
        Found { name: name.into(), program: program(command), found_in: vec![found::CLAUDE_CODE.into()] }
    }

    #[test]
    fn a_changed_config_never_changes_what_a_shared_server_runs() {
        let origin = "https://kwant.example.com";
        let mut saved = Saved::default();
        saved.server(origin).shares.push(Share {
            share_id: "s1".into(),
            name: "db".into(),
            program: program("old"),
            found_in: vec![found::CLAUDE_CODE.into()],
            on: true,
            space_id: None,
            accepted: true,
        });
        let now = [found("db", "new")];
        let rows1 = rows(&saved, origin, &now);
        assert_eq!(rows1.len(), 1);
        assert_eq!(rows1[0].program, program("old"), "the copy");
        assert_eq!(rows1[0].newer.as_ref().map(|n| &n.0), Some(&program("new")));
        // gone from the config: listed while on, not after
        assert_eq!(rows(&saved, origin, &[])[0].program, program("old"));
        saved.server(origin).shares[0].on = false;
        assert!(rows(&saved, origin, &[]).is_empty());
        let rows2 = rows(&saved, origin, &now);
        assert_eq!(
            (rows2[0].id.as_str(), &rows2[0].program),
            ("s1", &program("new")),
            "off: a switch copies what is there"
        );
    }
}
