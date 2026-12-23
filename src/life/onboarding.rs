//! kwant Life's "Get to know you" onboarding (spec autonomy/kwant-life/onboarding/spec.md §1, §5.6;
//! slice G1a): the steps, how a `PUT /api/life/onboarding` moves them, and the app tiles the
//! server owns, so their copy and order change without a client release.
//!
//! The state is one `life_onboarding` row per space (`crate::db::life_onboarding`); no row means
//! never started. Everything here is pure: the route reads the row, [`apply`] says what it becomes,
//! and the database writes it (with Life turned on in the same transaction when the person leaves
//! hello, [`Applied::leaves_hello`]).

use crate::life::composio::KeySource;
use chrono::{DateTime, Utc};
use serde::Serialize;

/// The steps, in order. `step` only moves forward, except through a Back (`back: true`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Step {
    Hello,
    You,
    People,
    Apps,
    Nudge,
    Found,
    Done,
}

impl Step {
    pub const ALL: [Step; 7] = [Step::Hello, Step::You, Step::People, Step::Apps, Step::Nudge, Step::Found, Step::Done];

    pub fn parse(s: &str) -> Option<Step> {
        Step::ALL.into_iter().find(|step| step.as_str() == s)
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Step::Hello => "hello",
            Step::You => "you",
            Step::People => "people",
            Step::Apps => "apps",
            Step::Nudge => "nudge",
            Step::Found => "found",
            Step::Done => "done",
        }
    }

    /// The step after this one; `Done` stays `Done`.
    pub fn next(self) -> Step {
        Step::ALL.into_iter().find(|s| *s > self).unwrap_or(Step::Done)
    }

    /// Hello has "Later" instead, and done is the end: neither is skipped.
    pub fn skippable(self) -> bool {
        !matches!(self, Step::Hello | Step::Done)
    }
}

/// One space's onboarding, as the row holds it. [`OnboardingState::default`] is "never started".
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OnboardingState {
    pub step: Step,
    /// Steps the person skipped on their last pass, each at most once, in step order.
    pub skipped: Vec<Step>,
    /// Tile ids the person skipped: shown as `skipped`, never offered again unasked (plan §4 rule 1).
    pub skipped_tiles: Vec<String>,
    pub later_at: Option<DateTime<Utc>>,
    pub first_read_at: Option<DateTime<Utc>>,
    /// `None` only while there is no row.
    pub started_at: Option<DateTime<Utc>>,
    pub done_at: Option<DateTime<Utc>>,
}

impl Default for OnboardingState {
    fn default() -> Self {
        Self { step: Step::Hello, skipped: Vec::new(), skipped_tiles: Vec::new(), later_at: None, first_read_at: None, started_at: None, done_at: None }
    }
}

/// A `PUT /api/life/onboarding` body, checked: `step` is a known step.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Change {
    pub step: Option<Step>,
    pub skip: bool,
    pub skip_tile: Option<String>,
    pub back: bool,
    pub later: bool,
}

/// Why a change is refused; nothing is saved.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refused {
    /// The body asks for nothing.
    Nothing,
    /// `skip_tile` names no tile of [`TILES`].
    UnknownTile,
    /// An earlier step without `back: true`.
    Backwards,
    /// `back: true` without a step to go back to.
    BackNeedsStep,
    /// `skip` on hello or done, or together with `back`, or to a step that isn't later.
    CannotSkip,
}

impl Refused {
    pub fn code(self) -> &'static str {
        match self {
            Refused::Nothing => "nothing_to_change",
            Refused::UnknownTile => "unknown_tile",
            Refused::Backwards => "backwards",
            Refused::BackNeedsStep => "back_needs_step",
            Refused::CannotSkip => "cannot_skip",
        }
    }

    pub fn message(self) -> &'static str {
        match self {
            Refused::Nothing => "say which step to go to, or skip, later or skip_tile",
            Refused::UnknownTile => "that is not one of the app tiles",
            Refused::Backwards => "onboarding only moves forward; Back sends back: true",
            Refused::BackNeedsStep => "back: true needs the step to go back to",
            Refused::CannotSkip => "only the steps from you to found can be skipped, and only forward",
        }
    }
}

/// What [`apply`] made of a change.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Applied {
    pub state: OnboardingState,
    /// The person left hello ("Let's go"): Life is turned on in the same transaction.
    pub leaves_hello: bool,
}

/// The state after `change`, or why it is refused. `now` stamps `later_at`, `done_at` and, for a
/// space that never started, `started_at`.
pub fn apply(before: &OnboardingState, change: &Change, now: DateTime<Utc>) -> Result<Applied, Refused> {
    if change.step.is_none() && !change.skip && change.skip_tile.is_none() && !change.later && !change.back {
        return Err(Refused::Nothing);
    }
    if change.back && change.step.is_none() {
        return Err(Refused::BackNeedsStep);
    }
    let mut s = before.clone();
    s.started_at.get_or_insert(now);

    if let Some(tile) = &change.skip_tile {
        if !TILES.iter().any(|t| t.id == tile.as_str()) {
            return Err(Refused::UnknownTile);
        }
        if !s.skipped_tiles.iter().any(|t| t == tile) {
            s.skipped_tiles.push(tile.clone());
        }
    }
    if change.later {
        s.later_at = Some(now);
    }

    let from = before.step;
    let to = if change.skip {
        if change.back || !from.skippable() {
            return Err(Refused::CannotSkip);
        }
        let to = change.step.unwrap_or_else(|| from.next());
        if to <= from {
            return Err(Refused::CannotSkip);
        }
        if !s.skipped.contains(&from) {
            s.skipped.push(from);
            s.skipped.sort();
        }
        Some(to)
    } else {
        change.step
    };
    let mut leaves_hello = false;
    if let Some(to) = to {
        if to < from && !change.back {
            return Err(Refused::Backwards);
        }
        if to > from && !change.skip {
            // Done properly this time: no longer listed as skipped
            s.skipped.retain(|x| *x != from);
        }
        leaves_hello = from == Step::Hello && to > Step::Hello;
        if to == Step::Done && from != Step::Done {
            s.done_at = Some(now);
        }
        // "Run Get to know you again" goes back from done and keeps `done_at`
        s.step = to;
    }
    Ok(Applied { state: s, leaves_hello })
}

/// Where the tile's sign-in or link is kept.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Kept {
    Kwant,
    Composio,
}

/// How the tile connects: quick connect (Composio) or a no-account route.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Route {
    Quick,
    Link,
    Imap,
    Upload,
    Token,
}

/// One app tile as the server defines it. `kind` is the `life_sources` kind it adds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TileDef {
    pub id: &'static str,
    /// `calendar`, `email`, `notes`, `people` or `tasks`.
    pub group: &'static str,
    pub kind: &'static str,
    pub name: &'static str,
    /// What kwant reads from it.
    pub reads: &'static str,
    /// True only for Gmail and Google Calendar quick connect (send after your yes, §5.7).
    pub sends: bool,
    pub kept: Kept,
    pub route: Route,
    /// Ada's meta line: what it may do and where the sign-in is kept.
    pub meta: &'static str,
}

const META_SENDS: &str = "Reads to learn · sends only when you tap Send · sign-in kept by Composio";
const META_READS_COMPOSIO: &str = "Reads to learn · sign-in kept by Composio";
const META_READS_ONLY: &str = "Reads only · stays in your kwant";

/// The app tiles, in the order the Apps step shows them (Radar's ranking; Mira's design gives the
/// final strings). Outlook joins in wave 3 (G1l) with its read route.
pub const TILES: [TileDef; 8] = [
    TileDef {
        id: "google_calendar",
        group: "calendar",
        kind: "composio_calendar",
        name: "Google Calendar",
        reads: "Your events and invitations",
        sends: true,
        kept: Kept::Composio,
        route: Route::Quick,
        meta: META_SENDS,
    },
    TileDef {
        id: "calendar_link",
        group: "calendar",
        kind: "ics",
        name: "Calendar link",
        reads: "Events from any calendar's secret link",
        sends: false,
        kept: Kept::Kwant,
        route: Route::Link,
        meta: META_READS_ONLY,
    },
    TileDef {
        id: "gmail",
        group: "email",
        kind: "composio_gmail",
        name: "Gmail",
        reads: "Only bookings, tickets and receipts",
        sends: true,
        kept: Kept::Composio,
        route: Route::Quick,
        meta: META_SENDS,
    },
    TileDef {
        id: "notion",
        group: "notes",
        kind: "composio_notion",
        name: "Notion",
        reads: "Only the pages you pick",
        sends: false,
        kept: Kept::Composio,
        route: Route::Quick,
        meta: META_READS_COMPOSIO,
    },
    TileDef {
        id: "notion_token",
        group: "notes",
        kind: "notion_token",
        name: "Notion token",
        reads: "Only the pages you pick",
        sends: false,
        kept: Kept::Kwant,
        route: Route::Token,
        meta: META_READS_ONLY,
    },
    TileDef {
        id: "mailbox",
        group: "email",
        kind: "mailbox",
        name: "Any mailbox (IMAP)",
        reads: "Only bookings, tickets and receipts",
        sends: false,
        kept: Kept::Kwant,
        route: Route::Imap,
        meta: META_READS_ONLY,
    },
    TileDef {
        id: "todoist",
        group: "tasks",
        kind: "ics",
        name: "Todoist",
        reads: "Tasks with a date, from its calendar feed link",
        sends: false,
        kept: Kept::Kwant,
        route: Route::Link,
        meta: META_READS_ONLY,
    },
    TileDef {
        id: "contacts_file",
        group: "people",
        kind: "vcard",
        name: "Contacts file",
        reads: "Names and birthdays only",
        sends: false,
        kept: Kept::Kwant,
        route: Route::Upload,
        meta: META_READS_ONLY,
    },
];

/// The label a Todoist feed is added with (`POST /api/life/sources {kind:"ics", label:"Todoist"}`).
pub const TODOIST_LABEL: &str = "Todoist";

/// Whether quick connect can run, and if not why (`can_quick_connect` in the GET answer): what
/// Life's Composio key says (`life::composio::key`, spec §5.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct QuickConnect {
    /// `vault`, `env` or `none`.
    pub mode: &'static str,
    /// Why not, as a tile state: `needs_key`, `needs_project_key`, `cloud_off` or `error` (the
    /// password store couldn't be read); `None` when it can.
    pub reason: Option<&'static str>,
}

impl QuickConnect {
    pub fn of(key: &KeySource) -> QuickConnect {
        match key {
            KeySource::Vault(_) => QuickConnect { mode: "vault", reason: None },
            KeySource::Cloud(_) => QuickConnect { mode: "env", reason: None },
            KeySource::None { .. } | KeySource::Unreadable(_) => QuickConnect { mode: "none", reason: Some(key.name()) },
        }
    }
}

/// One tile as `GET /api/life/onboarding` answers it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Tile {
    pub id: &'static str,
    pub group: &'static str,
    pub kind: &'static str,
    pub name: &'static str,
    pub meta: &'static str,
    pub reads: &'static str,
    pub sends: bool,
    pub kept: Kept,
    pub route: Route,
    /// `not_connected`, `needs_key`, `needs_project_key`, `cloud_off`, `connected`,
    /// `reconnect_to_send`, `error` or `skipped`.
    pub state: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source_id: Option<String>,
}

/// A source of the space, as the tiles need it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceSeen {
    pub id: String,
    pub kind: String,
    pub label: String,
    /// It waits for the person to connect it again (`last_status` `reconnect`: Life's key was
    /// removed, the app signed Life out, or it moved here from another kwant).
    pub waiting: bool,
}

/// Which tile a source belongs to: an `ics` source is Todoist's only when it was added with
/// Todoist's label.
fn tile_of(source: &SourceSeen) -> Option<&'static str> {
    let tile = TILES.iter().find(|t| {
        t.kind == source.kind
            && match t.id {
                "todoist" => source.label == TODOIST_LABEL,
                "calendar_link" => source.label != TODOIST_LABEL,
                _ => true,
            }
    })?;
    Some(tile.id)
}

/// The tiles for a space: a connected tile shows its source (the person connected it, so it is
/// never hidden as skipped); a skipped one is `skipped`; a quick tile without a usable key shows
/// why. A source that waits for a new sign-in isn't connected: its tile shows what it would
/// without one, never `skipped`, and connecting again reuses it (`life::sources::add`). On Cloud
/// without kwant's key (`cloud_off`) only the no-account routes are listed.
pub fn tiles(skipped_tiles: &[String], sources: &[SourceSeen], quick: QuickConnect) -> Vec<Tile> {
    TILES
        .iter()
        .filter(|t| !(t.route == Route::Quick && quick.reason == Some("cloud_off")))
        .map(|t| {
            let mine = || sources.iter().filter(|s| tile_of(s) == Some(t.id));
            let source = mine().find(|s| !s.waiting);
            let waiting = mine().any(|s| s.waiting);
            let state = if source.is_some() {
                "connected"
            } else if !waiting && skipped_tiles.iter().any(|s| s == t.id) {
                "skipped"
            } else if t.route == Route::Quick {
                quick.reason.unwrap_or("not_connected")
            } else {
                "not_connected"
            };
            Tile {
                id: t.id,
                group: t.group,
                kind: t.kind,
                name: t.name,
                meta: t.meta,
                reads: t.reads,
                sends: t.sends,
                kept: t.kept,
                route: t.route,
                state,
                source_id: source.map(|s| s.id.clone()),
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(n: i64) -> DateTime<Utc> {
        DateTime::from_timestamp(1_766_000_000 + n, 0).unwrap()
    }

    fn go(step: Step) -> Change {
        Change { step: Some(step), ..Default::default() }
    }

    #[test]
    fn steps_parse_and_order() {
        for s in Step::ALL {
            assert_eq!(Step::parse(s.as_str()), Some(s));
        }
        assert_eq!(Step::parse("Hello"), None);
        assert_eq!(Step::Found.next(), Step::Done);
        assert_eq!(Step::Done.next(), Step::Done);
    }

    #[test]
    fn forward_only_unless_back() {
        let fresh = OnboardingState::default();
        let a = apply(&fresh, &go(Step::You), at(0)).unwrap();
        assert!(a.leaves_hello);
        assert_eq!(a.state.started_at, Some(at(0)));
        let b = apply(&a.state, &go(Step::Apps), at(1)).unwrap();
        assert!(!b.leaves_hello);
        assert_eq!(b.state.started_at, Some(at(0)), "started_at is set once");
        assert_eq!(apply(&b.state, &go(Step::You), at(2)), Err(Refused::Backwards));
        let back = apply(&b.state, &Change { step: Some(Step::People), back: true, ..Default::default() }, at(2)).unwrap();
        assert_eq!(back.state.step, Step::People);
        assert_eq!(apply(&b.state, &Change { back: true, ..Default::default() }, at(2)), Err(Refused::BackNeedsStep));
        assert_eq!(apply(&b.state, &Change::default(), at(2)), Err(Refused::Nothing));
    }

    #[test]
    fn skip_marks_the_step_once_and_doing_it_clears_it() {
        let s = apply(&OnboardingState::default(), &go(Step::You), at(0)).unwrap().state;
        let s = apply(&s, &Change { skip: true, ..Default::default() }, at(1)).unwrap().state;
        assert_eq!((s.step, s.skipped.clone()), (Step::People, vec![Step::You]));
        let s = apply(&s, &Change { step: Some(Step::You), back: true, ..Default::default() }, at(2)).unwrap().state;
        let again = apply(&s, &Change { skip: true, ..Default::default() }, at(3)).unwrap().state;
        assert_eq!(again.skipped, vec![Step::You], "at most once");
        let done = apply(&s, &go(Step::People), at(3)).unwrap().state;
        assert!(done.skipped.is_empty(), "done this time: {:?}", done.skipped);
        assert_eq!(apply(&OnboardingState::default(), &Change { skip: true, ..Default::default() }, at(0)), Err(Refused::CannotSkip), "hello has Later");
        assert_eq!(apply(&s, &Change { skip: true, step: Some(Step::You), ..Default::default() }, at(0)), Err(Refused::CannotSkip));
    }

    #[test]
    fn done_sets_done_at_and_run_again_keeps_it() {
        let s = apply(&OnboardingState::default(), &go(Step::Done), at(5)).unwrap();
        assert!(s.leaves_hello);
        assert_eq!(s.state.done_at, Some(at(5)));
        let again = apply(&s.state, &Change { step: Some(Step::You), back: true, ..Default::default() }, at(9)).unwrap();
        assert!(!again.leaves_hello);
        assert_eq!((again.state.step, again.state.done_at), (Step::You, Some(at(5))));
    }

    #[test]
    fn tiles_are_unique_and_states_follow_sources() {
        let mut ids: Vec<_> = TILES.iter().map(|t| t.id).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), TILES.len());
        assert!(TILES.iter().all(|t| t.sends == matches!(t.id, "gmail" | "google_calendar")));
        let sources = vec![
            SourceSeen { id: "src_t".into(), kind: "ics".into(), label: TODOIST_LABEL.into(), waiting: false },
            SourceSeen { id: "src_v".into(), kind: "vcard".into(), label: "Contacts".into(), waiting: false },
        ];
        let got = tiles(&["todoist".into(), "mailbox".into()], &sources, QuickConnect::of(&KeySource::None { reason: "needs_key" }));
        let state = |id: &str| got.iter().find(|t| t.id == id).map(|t| (t.state, t.source_id.clone()));
        assert_eq!(state("todoist"), Some(("connected", Some("src_t".into()))));
        assert_eq!(state("calendar_link"), Some(("not_connected", None)), "a Todoist feed is not the calendar link");
        assert_eq!(state("contacts_file"), Some(("connected", Some("src_v".into()))));
        assert_eq!(state("mailbox"), Some(("skipped", None)));
        assert_eq!(state("gmail"), Some(("needs_key", None)));
        let cloud = tiles(&[], &[], QuickConnect::of(&KeySource::None { reason: "cloud_off" }));
        assert!(cloud.iter().all(|t| t.route != Route::Quick), "cloud_off shows only no-account routes");
    }

    #[test]
    fn a_source_waiting_for_a_sign_in_is_not_connected() {
        let seen = |id: &str, kind: &str, waiting: bool| SourceSeen { id: id.into(), kind: kind.into(), label: "x".into(), waiting };
        let state = |sources: &[SourceSeen], skipped: &[String], key: KeySource, id: &str| {
            tiles(skipped, sources, QuickConnect::of(&key)).into_iter().find(|t| t.id == id).map(|t| (t.state, t.source_id))
        };
        let vault = || KeySource::Vault(zeroize::Zeroizing::new("ak_x".into()));
        let unreadable = || KeySource::Unreadable(crate::sandbox::credentials::StoreError::Crypto);
        let waits = [seen("g", "composio_gmail", true)];
        let skipped = ["gmail".to_string()];
        assert_eq!(state(&waits, &[], KeySource::None { reason: "needs_key" }, "gmail"), Some(("needs_key", None)));
        assert_eq!(state(&waits, &[], KeySource::None { reason: "needs_project_key" }, "gmail"), Some(("needs_project_key", None)));
        assert_eq!(state(&waits, &[], vault(), "gmail"), Some(("not_connected", None)));
        assert_eq!(state(&waits, &skipped, vault(), "gmail"), Some(("not_connected", None)), "waiting wins over skipped");
        assert_eq!(state(&waits, &[], unreadable(), "gmail"), Some(("error", None)));
        // Nothing connected and the store can't be read: never "paste a key"
        assert_eq!(state(&[], &[], unreadable(), "gmail"), Some(("error", None)));
        assert_eq!(state(&[], &skipped, unreadable(), "gmail"), Some(("skipped", None)));
        assert_eq!(state(&[], &[], unreadable(), "calendar_link"), Some(("not_connected", None)), "a link needs no key");
        // Connected and fine stays connected, whatever the key says
        let fine = [seen("g", "composio_gmail", false)];
        assert_eq!(state(&fine, &[], vault(), "gmail"), Some(("connected", Some("g".into()))));
        assert_eq!(state(&fine, &[], unreadable(), "gmail"), Some(("connected", Some("g".into()))));
        // One of two calendar links waits: the other one is the tile's
        let two = [seen("old", "ics", true), seen("new", "ics", false)];
        assert_eq!(state(&two, &[], vault(), "calendar_link"), Some(("connected", Some("new".into()))));
        assert_eq!(state(&two[..1], &[], vault(), "calendar_link"), Some(("not_connected", None)));
    }
}
