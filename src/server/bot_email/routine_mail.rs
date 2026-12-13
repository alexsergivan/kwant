//! cb2b routines-on-mail: new mail in a space's bot mailbox starts that space's mail routines
//! (schedule `{"type":"mail"}`).
//!
//! Only the shared bot mailbox ([`Mailbox::Bots`](crate::mail::config::Mailbox::Bots)) starts
//! routines: in the person's own mailbox every mail is theirs, so none does. The tick reads asks'
//! answers first; only mail no open ask claims comes here. A mail starts routines only when:
//! - it isn't for kwant's own mail: not to an address kwant made (asks, tests, sign-ups; a sign-up
//!   code wait still gets its mail) and not a reply to a mail kwant sent;
//! - its sender passes the answer rules ([`flow::sender_in`]: no bounce, not our own, not a robot
//!   or another kwant, on the send list with DMARC passed aligned) and is under the hourly cap;
//! - it was received after the routine's mail start was turned on, and within [`LOOKBACK_HOURS`];
//! - its subject has the routine's `subject_contains`, when set (any case).
//!
//! Each mail is marked seen once, so it starts its routines at most once, restarts included. A
//! refused mail is marked `refused`, logged by sender and reason only (never its body), and starts
//! nothing. The run's turn gets From (address), Subject, Date and the plain text, fenced as outside
//! data ([`scheduler::mail_block`]); attachments never. One run at a time per routine: a mail while
//! a run is still going is recorded as a skipped run, not queued.

use std::collections::HashSet;

use chrono::{DateTime, Duration, Utc};

use super::{bot_on, may_receive, Ready};
use crate::db::continuity::RoutineRow;
use crate::mail::flow;
use crate::mail::inbox::{Polled, RefusedKind};
use crate::mail::safety::{base_address, domain_of, single_from, Mail};
use crate::routines::Schedule;
use crate::server::{scheduler, AppState};

/// Mail older than this never starts a routine, even unseen (seen marks are pruned after
/// [`crate::db::bot_email::KEEP_DAYS`], so an old mail must not start anything a second time).
pub const LOOKBACK_HOURS: i64 = 48;

/// The space's enabled mail routines whose bots have email on.
pub(super) async fn routines_for(state: &AppState, space: &str) -> Vec<RoutineRow> {
    let mut out = Vec::new();
    for r in state.db.mail_routines(space).await.unwrap_or_default() {
        if bot_on(state, &r.kwant_id).await {
            out.push(r);
        }
    }
    out
}

/// Where reading for routines starts: the oldest mail start, but no further back than
/// [`LOOKBACK_HOURS`]. `None` without mail routines.
pub(super) fn window(routines: &[RoutineRow], now: DateTime<Utc>) -> Option<DateTime<Utc>> {
    window_of(routines.iter().map(|r| r.mail_since), now)
}

fn window_of(since: impl Iterator<Item = Option<DateTime<Utc>>>, now: DateTime<Utc>) -> Option<DateTime<Utc>> {
    let first = since.flatten().min()?;
    Some(first.max(now - Duration::hours(LOOKBACK_HOURS)))
}

/// What the rest of the tick knows about kwant's own addresses.
struct Known {
    tagged: bool,
    /// Every address kwant made in the space (tagged providers only).
    tags: HashSet<String>,
    /// Open sign-up addresses: their code waits read that mail.
    open_signups: HashSet<String>,
    /// The sites open sign-ups wait on (one shared address: the site tells the mail apart).
    signup_sites: Vec<String>,
    own: Vec<String>,
    oldest: DateTime<Utc>,
}

/// Starts the space's mail routines from the mail no open ask claimed.
pub(super) async fn start_from(state: &AppState, r: &Ready, routines: &[RoutineRow], list: Vec<Polled>) {
    if routines.is_empty() || list.is_empty() {
        return;
    }
    // Without these the mail can't be told apart from kwant's own: leave it for the next tick
    let Ok(tags) = state.db.bot_email_tag_addresses(&r.space).await else {
        return;
    };
    let Ok(signups) = state.db.bot_email_open_tags(&r.space, "signup").await else {
        return;
    };
    let known = Known {
        tagged: r.provider.tagged(),
        tags,
        open_signups: signups.iter().map(|t| t.address.to_ascii_lowercase()).collect(),
        signup_sites: signups.iter().filter_map(|t| t.site.clone()).collect(),
        own: r.provider.own_addresses(),
        oldest: crate::clock::now() - Duration::hours(LOOKBACK_HOURS),
    };
    for m in list {
        one(state, r, routines, &known, &m).await;
    }
}

/// `true` when `domain` is `site` or under it.
fn from_site(domain: &str, site: &str) -> bool {
    let site = site.to_ascii_lowercase();
    domain == site || domain.ends_with(&format!(".{site}"))
}

async fn mark(state: &AppState, r: &Ready, key: &str, outcome: &str) -> bool {
    state.db.bot_email_mark_seen(&r.space, key, outcome).await.unwrap_or(false)
}

async fn one(state: &AppState, r: &Ready, routines: &[RoutineRow], known: &Known, m: &Polled) {
    let Some(p) = &m.parsed else {
        mark(state, r, &m.key, "refused").await;
        return;
    };
    if known.tagged {
        // A sign-up's code wait reads its own address: leave the mail to it
        if p.recipients.iter().any(|a| known.open_signups.contains(a)) {
            return;
        }
        if p.recipients.iter().any(|a| known.tags.contains(a)) {
            mark(state, r, &m.key, "other").await;
            return;
        }
    }
    // A reply to a mail kwant sent (an ask that's closed by now, a test): never a routine's mail
    if p.refers_to.iter().any(|id| id.to_ascii_lowercase().ends_with("@kwant")) {
        mark(state, r, &m.key, "other").await;
        return;
    }
    let from_addr = single_from(&p.mail).from.map(|f| base_address(&f));
    let sender = flow::sender_in(&p.mail, &r.cfg.send_to, &known.own);
    // One shared address: while a sign-up waits for its code, mail from its site, and any mail
    // kwant would refuse, stays unseen so that wait still finds it
    if !known.tagged && !known.open_signups.is_empty() {
        let domain = from_addr.as_deref().map(domain_of).unwrap_or_default();
        if sender.is_err() || known.signup_sites.iter().any(|s| from_site(&domain, s)) {
            return;
        }
    }
    let from = match sender {
        Ok(f) => f,
        Err(reason) => {
            if mark(state, r, &m.key, "refused").await {
                let kind = RefusedKind::of(&reason);
                if kind != RefusedKind::Ignored {
                    let _ = state
                        .db
                        .bot_email_log(&r.space, "in", None, None, None, from_addr.as_deref(), "refused", Some(kind.as_str()))
                        .await;
                }
            }
            return;
        }
    };
    if !may_receive(state, r, &from).await {
        if mark(state, r, &m.key, "capped").await {
            let _ = state
                .db
                .bot_email_log(&r.space, "in", None, None, None, Some(&from), "refused", Some("hourly limit"))
                .await;
        }
        return;
    }
    let Some(received) = m.received.filter(|t| *t >= known.oldest) else {
        mark(state, r, &m.key, "old").await;
        return;
    };
    let matching: Vec<&RoutineRow> = routines
        .iter()
        .filter(|rt| rt.mail_since.is_some_and(|since| received >= since))
        .filter(|rt| serde_json::from_str::<Schedule>(&rt.schedule).is_ok_and(|s| s.mail_matches(&p.mail.subject)))
        .collect();
    if matching.is_empty() {
        mark(state, r, &m.key, "unmatched").await;
        return;
    }
    // Marked before anything starts: a mail starts its routines once, whatever happens next
    if !mark(state, r, &m.key, "routine").await {
        return;
    }
    let _ = state
        .db
        .bot_email_log(&r.space, "in", Some(&matching[0].kwant_id), None, None, Some(&from), "routine", None)
        .await;
    let text = event_text(&from, &p.mail, received);
    for rt in matching {
        scheduler::start_run_with_event(state, rt.clone(), scheduler::MAIL, None, Some(text.clone())).await;
    }
}

/// What the run's turn reads: From (address only), Subject, Date and the plain text (HTML made
/// plain when there's no text part). No other headers, no attachments; clipped to
/// [`scheduler::MAX_EVENT_CHARS`].
pub fn event_text(from: &str, mail: &Mail, received: DateTime<Utc>) -> String {
    let one_line = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ");
    let date = one_line(&mail.header("date"));
    let date = if date.is_empty() { received.to_rfc3339() } else { date };
    let body = if mail.text.trim().is_empty() {
        mail.html.as_deref().map(crate::mail::html::html_to_text).unwrap_or_default()
    } else {
        mail.text.clone()
    };
    let text = format!("From: {}\nSubject: {}\nDate: {date}\n\n{}", one_line(from), one_line(&mail.subject), body.trim());
    text.chars().take(scheduler::MAX_EVENT_CHARS).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mail(subject: &str, text: &str, html: Option<&str>) -> Mail {
        Mail {
            headers: vec![("date".into(), "Mon, 7 Dec 2026 09:00:00 +0000".into()), ("x-secret".into(), "nope".into())],
            from: None,
            mail_from: None,
            dmarc: None,
            subject: subject.into(),
            text: text.into(),
            html: html.map(str::to_string),
        }
    }

    #[test]
    fn the_event_has_from_subject_date_and_plain_text_only() {
        let at = Utc::now();
        let t = event_text("owner@example.org", &mail("Invoice\r\n 42", "Pay it\n", None), at);
        assert_eq!(t, "From: owner@example.org\nSubject: Invoice 42\nDate: Mon, 7 Dec 2026 09:00:00 +0000\n\nPay it");
        assert!(!t.contains("nope"), "no other headers");
        let h = event_text("a@b.c", &mail("S", " ", Some("<p>Hello <b>there</b></p>")), at);
        assert!(h.ends_with("Hello there"), "{h}");
        assert!(!h.contains('<'), "{h}");
        let mut no_date = mail("S", "x", None);
        no_date.headers.clear();
        assert!(event_text("a@b.c", &no_date, at).contains(&format!("Date: {}", at.to_rfc3339())));
        let long = event_text("a@b.c", &mail("S", &"é".repeat(scheduler::MAX_EVENT_CHARS + 10), None), at);
        assert_eq!(long.chars().count(), scheduler::MAX_EVENT_CHARS);
    }

    #[test]
    fn sites_match_their_subdomains_only() {
        assert!(from_site("tiktok.com", "tiktok.com"));
        assert!(from_site("mail.tiktok.com", "TikTok.com"));
        assert!(!from_site("nottiktok.com", "tiktok.com"));
        assert!(!from_site("", "tiktok.com"));
    }

    #[test]
    fn the_window_starts_at_the_oldest_mail_start_but_not_before_the_lookback() {
        let now = Utc::now();
        let w = |v: Vec<Option<DateTime<Utc>>>| window_of(v.into_iter(), now);
        assert_eq!(w(vec![]), None);
        assert_eq!(w(vec![None]), None);
        let a = now - Duration::hours(1);
        let b = now - Duration::hours(3);
        assert_eq!(w(vec![Some(a), Some(b), None]), Some(b));
        assert_eq!(w(vec![Some(now - Duration::days(9))]), Some(now - Duration::hours(LOOKBACK_HOURS)));
    }
}
