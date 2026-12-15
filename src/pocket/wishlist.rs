//! Wishlist (kit `wishlist`, kwant Life S11). Spec:
//! /home/maus/shared/ship-software-safely/autonomy/kwant-life/spec.md §8 and review R5c.
//!
//! The owner (the person) lists what they'd like; guests open one link, with no account, and
//! claim a thing so two people don't buy the same gift. The promise is Santa's: **nobody learns
//! who claimed what, and the owner doesn't even learn what was claimed** (unless the spec turns on
//! `show_claimed_to_owner`, which shows a claimed-or-not flag per item, never who).
//!
//! - A claim is stored under `sha256(token)[..12]` (hex), where the token is made and kept by the
//!   guest's phone (32 lowercase hex characters) and never stored here: Gather's secret-ballot
//!   pattern (`gather.rs`, secret-ballot-open-phase). Nothing in the state leads from a claim to a
//!   player row. The phone remembers which items it claimed and marks them "you claimed this";
//!   only the same token can undo or annotate a claim. A lost phone can't unclaim: the owner can
//!   reset the claims on one item, and learns nothing by doing it.
//! - The 10-claims-per-guest limit keeps a count per player, never which items.
//! - Claims write no event rows, so the event log doesn't pair a person with a time either.
//! - An item's `url` is an https-only link (≤ 500 characters, no user name or password); the guest
//!   page renders it as a link with `rel="noopener noreferrer nofollow"` (F4).
//!
//! Spec (`POST /api/pockets` with `kit: "wishlist"`, or Life's `pocket.create`): `title` (1-80),
//! `owner_name` (1-40), `items` (1-50: `{id, title 1-120, note? ≤ 300, url?, price_hint? ≤ 40}`),
//! `closes_at?` (RFC 3339 or a day), `show_claimed_to_owner?` (bool, default false).
//!
//! Registered only with `KWNT_POCKET_WISHLIST=1` until the guest and host pages (F4) and Life's
//! create path ship: see [`super::kits::kit`].

use super::kits::{
    spec_date, Kit, KitCtx, KitError, KitRules, Retention, Viewer, DEFAULT_MAX_PLAYERS,
};
use super::words;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;

pub const ID: &str = "wishlist";
pub const TITLE_MAX: usize = 80;
pub const OWNER_MAX: usize = 40;
pub const ITEM_TITLE_MAX: usize = 120;
pub const ITEM_NOTE_MAX: usize = 300;
pub const URL_MAX: usize = 500;
pub const PRICE_MAX: usize = 40;
pub const ITEM_ID_MAX: usize = 40;
pub const MAX_ITEMS: usize = 50;
/// Claims one guest key may hold at once.
pub const MAX_CLAIMS_PER_GUEST: u32 = 10;
/// A guest's note on their claim ("we're 3 chipping in"), shown to other guests only.
pub const GUEST_NOTE_MAX: usize = 120;
/// Removed-while-claimed lines kept for guests ("removed by Oleks"); the oldest go first.
const REMOVED_KEPT: usize = 50;
const RETENTION_DAYS: i64 = 7;
const DATE_FIELDS: &[&str] = &["closes_at"];

pub const GUEST_ACTIONS: &[&str] = &["claim", "unclaim", "note"];
pub const HOST_ACTIONS: &[&str] = &[
    "add_item",
    "edit_item",
    "remove_item",
    "reset_claims",
    "end",
];

/// A claim from a page that doesn't send a claim token (an old cached copy).
pub const UPDATE_THE_PAGE: &str = "Reload this page to claim.";
pub const NOT_YOURS: &str =
    "Someone else claimed this. Only the phone that claimed it can undo it.";

// ---- Spec ----

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
struct Item {
    id: String,
    title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    note: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    price_hint: Option<String>,
}

impl Item {
    fn json(&self) -> Value {
        json!({ "id": self.id, "title": self.title, "note": self.note, "url": self.url, "price_hint": self.price_hint })
    }
}

/// Text the person (or their bot) typed: flattened (no control or invisible characters, one
/// space), at most `max` characters. `None` when empty.
fn host_text(v: Option<&Value>, field: &str, max: usize) -> Result<Option<String>, String> {
    let s = match v {
        None | Some(Value::Null) => return Ok(None),
        Some(Value::String(s)) => words::flatten(s),
        Some(_) => return Err(format!("{field} must be text.")),
    };
    if s.chars().count() > max {
        return Err(format!("{field} is at most {max} characters."));
    }
    Ok((!s.is_empty()).then_some(s))
}

/// An item's link: https only, at most [`URL_MAX`] characters, a host name, no user name or
/// password, no spaces. A `javascript:`, `data:` or `http:` address is refused, not rewritten.
pub fn clean_url(raw: &str) -> Result<String, String> {
    let t = raw.trim();
    if t.chars().count() > URL_MAX {
        return Err(format!("A link is at most {URL_MAX} characters."));
    }
    if t.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err("A link can't have spaces in it.".into());
    }
    // The text itself must read `https://<host>`: the URL standard also accepts `https:host`,
    // `https:///host` and `https:\\host` and quietly rewrites them, which would show the host a
    // link they never typed.
    let rest = t
        .get(..8)
        .filter(|p| p.eq_ignore_ascii_case("https://"))
        .map(|_| &t[8..]);
    if rest.is_none_or(|r| r.is_empty() || r.starts_with(['/', '\\'])) {
        return Err("A link must start with https:// and then the website.".into());
    }
    let u = url::Url::parse(t).map_err(|_| "That link isn't a web address.".to_string())?;
    if u.scheme() != "https" {
        return Err("A link must start with https://.".into());
    }
    if u.host_str().is_none_or(str::is_empty) {
        return Err("That link has no website in it.".into());
    }
    if !u.username().is_empty() || u.password().is_some() {
        return Err("A link can't hold a user name or password.".into());
    }
    let out = u.to_string();
    if out.chars().count() > URL_MAX {
        return Err(format!("A link is at most {URL_MAX} characters."));
    }
    Ok(out)
}

fn clean_item_id(v: Option<&Value>) -> Result<String, String> {
    let id = v.and_then(Value::as_str).unwrap_or("").trim();
    if id.is_empty()
        || id.len() > ITEM_ID_MAX
        || !id
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_')
    {
        return Err(format!(
            "Each item needs an id: 1-{ITEM_ID_MAX} letters, digits, - or _."
        ));
    }
    Ok(id.to_string())
}

/// One item's fields (all but its id) from a spec item or a host action's body.
fn clean_item_fields(v: &Value, id: String) -> Result<Item, String> {
    if !v.is_object() {
        return Err("Each item must be a JSON object.".into());
    }
    let title = host_text(v.get("title"), "An item's title", ITEM_TITLE_MAX)?
        .ok_or("Each item needs a title.")?;
    let note = host_text(v.get("note"), "An item's note", ITEM_NOTE_MAX)?;
    let price_hint = host_text(v.get("price_hint"), "A price hint", PRICE_MAX)?;
    let url = match v.get("url") {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) if s.trim().is_empty() => None,
        Some(Value::String(s)) => Some(clean_url(s)?),
        Some(_) => return Err("A link must be text.".into()),
    };
    Ok(Item {
        id,
        title,
        note,
        url,
        price_hint,
    })
}

/// The spec checked, and its items cleaned (the rest is read from the spec where it is used).
fn clean_spec(spec: &Value) -> Result<Vec<Item>, String> {
    if !spec.is_object() {
        return Err("The spec must be a JSON object.".into());
    }
    host_text(spec.get("title"), "The title", TITLE_MAX)?.ok_or("The wishlist needs a title.")?;
    let owner_name = host_text(spec.get("owner_name"), "owner_name", OWNER_MAX)?
        .ok_or("The wishlist needs owner_name: whose list it is.")?;
    if owner_name.contains(['<', '>']) {
        return Err("owner_name can't contain < or >.".into());
    }
    let raw = spec
        .get("items")
        .and_then(Value::as_array)
        .ok_or("The wishlist needs items: a list of 1 to 50 things.")?;
    if raw.is_empty() {
        return Err("The wishlist needs at least one item.".into());
    }
    if raw.len() > MAX_ITEMS {
        return Err(format!("A wishlist holds at most {MAX_ITEMS} items."));
    }
    let mut items: Vec<Item> = Vec::with_capacity(raw.len());
    for v in raw {
        let id = clean_item_id(v.get("id"))?;
        if items.iter().any(|i| i.id == id) {
            return Err(format!("Two items have the id {id}."));
        }
        items.push(clean_item_fields(v, id)?);
    }
    if let Some(v) = spec.get("closes_at").filter(|v| !v.is_null()) {
        spec_date(v)
            .ok_or("closes_at must be a date (2026-12-18) or a time (2026-12-18T19:00:00Z).")?;
    }
    if spec
        .get("show_claimed_to_owner")
        .is_some_and(|v| !v.is_null() && !v.is_boolean())
    {
        return Err("show_claimed_to_owner must be true or false.".into());
    }
    Ok(items)
}

// ---- Claim tokens ----

/// A phone's claim token: 32 lowercase hex characters (16 random bytes), as Gather's ballot token.
fn claim_token(v: Option<&Value>) -> Option<&str> {
    v?.as_str()
        .filter(|t| t.len() == 32 && t.bytes().all(|c| matches!(c, b'0'..=b'9' | b'a'..=b'f')))
}

/// Where a token's claims are stored: `sha256(token)`, 12 bytes in hex.
pub fn claim_key(token: &str) -> String {
    ring::digest::digest(&ring::digest::SHA256, token.as_bytes()).as_ref()[..12]
        .iter()
        .map(|x| format!("{x:02x}"))
        .collect()
}

// ---- State ----

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
struct Claim {
    key: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    note: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
struct Removed {
    id: String,
    title: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
struct St {
    v: u32,
    items: Vec<Item>,
    /// item id → claim, under the phone's token hash (never a player id).
    claims: BTreeMap<String, Claim>,
    /// player id → how many claims they made and still hold (a count, never which items). The
    /// owner's "reset claims" can't know whose count to lower, so it stays: 10 is generous.
    per_guest: BTreeMap<String, u32>,
    /// Items the owner removed while someone had claimed them: guests see "removed by <owner>".
    removed: Vec<Removed>,
    /// The next number for an item the owner adds (`i1`, `i2`, ...).
    next: u32,
    done: bool,
}

fn load(state: &Value) -> St {
    serde_json::from_value(state.clone()).unwrap_or_default()
}

fn store(state: &mut Value, s: &St) {
    if let Ok(v) = serde_json::to_value(s) {
        *state = v;
    }
}

fn bad(m: impl Into<String>) -> KitError {
    KitError::BadInput(m.into())
}

fn coded(status: u16, code: &'static str, message: impl Into<String>) -> KitError {
    KitError::Coded {
        status,
        code,
        message: message.into(),
        extra: json!({}),
    }
}

fn owner(spec: &Value) -> String {
    spec.get("owner_name")
        .and_then(Value::as_str)
        .map(words::flatten)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "the owner".into())
}

fn show_claimed(spec: &Value) -> bool {
    spec.get("show_claimed_to_owner")
        .and_then(Value::as_bool)
        .unwrap_or(false)
}

fn closes_at(spec: &Value) -> Option<DateTime<Utc>> {
    spec.get("closes_at").and_then(spec_date)
}

impl St {
    fn item(&self, body: &Value) -> Result<&Item, KitError> {
        let id = body
            .get("item")
            .and_then(Value::as_str)
            .ok_or_else(|| bad("item is required"))?;
        self.items
            .iter()
            .find(|i| i.id == id)
            .ok_or_else(|| coded(404, "no_item", "That item isn't on the list any more."))
    }

    fn new_id(&mut self) -> String {
        loop {
            self.next += 1;
            let id = format!("i{}", self.next);
            if !self.items.iter().any(|i| i.id == id) {
                return id;
            }
        }
    }

    fn closed(&self, spec: &Value, now: DateTime<Utc>) -> bool {
        self.done || closes_at(spec).is_some_and(|t| t <= now)
    }
}

// ---- The kit ----

pub struct Wishlist;

impl Kit for Wishlist {
    fn id(&self) -> &'static str {
        ID
    }

    /// Rigel QA finding 1: a claim bumps the pocket's version, so the owner mustn't see it.
    fn hides_activity_from_host(&self) -> bool {
        true
    }

    fn name(&self) -> &'static str {
        "Wishlist"
    }

    /// F4: the guest page joins as it opens, with no name, so "opened by N" counts people who
    /// looked, and a join never lines up with a claim (the owner sees the count). A claim's only
    /// tie to a guest is the phone's token.
    fn nameless_join(&self) -> bool {
        true
    }

    fn rules(&self, _spec: &Value) -> KitRules {
        KitRules {
            retention: Retention::AfterDate {
                fields: DATE_FIELDS,
                days: RETENTION_DAYS,
            },
            needs_pin: false,
            max_players: DEFAULT_MAX_PLAYERS,
            guest_actions: GUEST_ACTIONS,
            host_actions: HOST_ACTIONS,
        }
    }

    fn validate_spec(&self, spec: &Value) -> Result<(), String> {
        clean_spec(spec).map(|_| ())
    }

    fn init(&self, spec: &Value) -> Value {
        let s = St {
            v: 1,
            items: clean_spec(spec).unwrap_or_default(),
            ..St::default()
        };
        serde_json::to_value(&s).unwrap_or(Value::Null)
    }

    fn on_remove(&self, _ctx: &mut KitCtx, state: &mut Value, player_id: &str) {
        let mut s = load(state);
        if s.per_guest.remove(player_id).is_some() {
            store(state, &s);
        }
    }

    fn act(
        &self,
        ctx: &mut KitCtx,
        state: &mut Value,
        actor: &Viewer,
        name: &str,
        body: &Value,
    ) -> Result<(), KitError> {
        let mut s = load(state);
        if s.closed(ctx.spec, ctx.now) {
            return Err(KitError::NotNow("This wishlist has closed.".into()));
        }
        match (actor, name) {
            (Viewer::Guest(pid), "claim") => {
                let key = claim_token(body.get("token"))
                    .map(claim_key)
                    .ok_or_else(|| bad(UPDATE_THE_PAGE))?;
                let note = guest_note(body.get("note"))?;
                let item = s.item(body)?.id.clone();
                match s.claims.get_mut(&item) {
                    Some(c) if c.key == key => {
                        if note.is_some() {
                            c.note = note;
                        }
                    }
                    Some(_) => {
                        return Err(coded(409, "taken", "Someone already claimed this one."))
                    }
                    None => {
                        let n = s.per_guest.get(pid).copied().unwrap_or(0);
                        if n >= MAX_CLAIMS_PER_GUEST {
                            return Err(coded(
                                409,
                                "too_many",
                                format!("You can claim up to {MAX_CLAIMS_PER_GUEST} things."),
                            ));
                        }
                        s.claims.insert(item, Claim { key, note });
                        s.per_guest.insert(pid.clone(), n + 1);
                    }
                }
            }
            (Viewer::Guest(pid), "unclaim") => {
                let key = claim_token(body.get("token"))
                    .map(claim_key)
                    .ok_or_else(|| bad(UPDATE_THE_PAGE))?;
                let item = s.item(body)?.id.clone();
                match s.claims.get(&item) {
                    None => return Err(KitError::NotNow("Nobody has claimed this.".into())),
                    Some(c) if c.key != key => return Err(coded(403, "not_yours", NOT_YOURS)),
                    Some(_) => {}
                }
                s.claims.remove(&item);
                match s.per_guest.get(pid).copied().unwrap_or(0) {
                    0 | 1 => {
                        s.per_guest.remove(pid);
                    }
                    n => {
                        s.per_guest.insert(pid.clone(), n - 1);
                    }
                }
            }
            (Viewer::Guest(_), "note") => {
                let key = claim_token(body.get("token"))
                    .map(claim_key)
                    .ok_or_else(|| bad(UPDATE_THE_PAGE))?;
                let note = guest_note(body.get("note"))?;
                let item = s.item(body)?.id.clone();
                match s.claims.get_mut(&item) {
                    Some(c) if c.key == key => c.note = note,
                    Some(_) => return Err(coded(403, "not_yours", NOT_YOURS)),
                    None => return Err(KitError::NotNow("Claim it first.".into())),
                }
            }
            (Viewer::Host, "add_item") => {
                if s.items.len() >= MAX_ITEMS {
                    return Err(coded(
                        409,
                        "full",
                        format!("A wishlist holds at most {MAX_ITEMS} items."),
                    ));
                }
                let id = s.new_id();
                let item = clean_item_fields(body, id).map_err(bad)?;
                s.items.push(item);
            }
            (Viewer::Host, "edit_item") => {
                let id = s.item(body)?.id.clone();
                let item = clean_item_fields(body, id.clone()).map_err(bad)?;
                if let Some(slot) = s.items.iter_mut().find(|i| i.id == id) {
                    *slot = item;
                }
            }
            (Viewer::Host, "remove_item") => {
                let item = s.item(body)?.clone();
                s.items.retain(|i| i.id != item.id);
                // The owner gets the same answer and the same view either way
                if s.claims.remove(&item.id).is_some() {
                    s.removed.push(Removed {
                        id: item.id,
                        title: item.title,
                    });
                    let over = s.removed.len().saturating_sub(REMOVED_KEPT);
                    s.removed.drain(..over);
                }
            }
            (Viewer::Host, "reset_claims") => {
                let id = s.item(body)?.id.clone();
                s.claims.remove(&id);
            }
            (Viewer::Host, "end") => s.done = true,
            _ => return Err(bad(format!("unknown action {name}"))),
        }
        store(state, &s);
        Ok(())
    }

    /// The closing time ends the wishlist (the core then ends the pocket).
    fn tick(&self, ctx: &mut KitCtx, state: &mut Value) -> bool {
        let mut s = load(state);
        if s.done || !closes_at(ctx.spec).is_some_and(|t| t <= ctx.now) {
            return false;
        }
        s.done = true;
        store(state, &s);
        true
    }

    fn ticks_unwatched(&self) -> bool {
        true
    }

    fn stable_address_only(&self) -> bool {
        true
    }

    fn notice(&self, spec: &Value) -> Option<&'static str> {
        Some(if show_claimed(spec) {
            "Nobody sees who claimed what. The owner sees which things are taken, never by whom."
        } else {
            "Nobody sees who claimed what, and the owner doesn't see what's taken."
        })
    }

    fn taking_part(&self) -> (&'static str, &'static str) {
        ("person", "people")
    }

    fn finished(&self, state: &Value) -> bool {
        load(state).done
    }

    fn view(&self, ctx: &KitCtx, state: &Value, viewer: &Viewer) -> Value {
        let s = load(state);
        let closed = s.closed(ctx.spec, ctx.now);
        let base = |items: Vec<Value>| {
            json!({
                "kind": ID,
                "title": self.title(ctx.spec),
                "owner_name": owner(ctx.spec),
                "closes_at": closes_at(ctx.spec),
                "closed": closed,
                "items": items,
            })
        };
        match viewer {
            // A guest sees each item as free or claimed (their phone marks its own) and other
            // guests' notes; never a key, never who.
            Viewer::Guest(pid) => {
                let items = s
                    .items
                    .iter()
                    .map(|i| {
                        let mut v = i.json();
                        let c = s.claims.get(&i.id);
                        v["status"] = json!(if c.is_some() { "claimed" } else { "free" });
                        v["guest_note"] = json!(c.and_then(|c| c.note.clone()));
                        v
                    })
                    .collect();
                let mut v = base(items);
                let by = owner(ctx.spec);
                v["removed"] = json!(s
                    .removed
                    .iter()
                    .map(|r| json!({ "id": r.id, "title": r.title, "by": by }))
                    .collect::<Vec<_>>());
                v["claims_left"] =
                    json!(MAX_CLAIMS_PER_GUEST
                        .saturating_sub(s.per_guest.get(pid).copied().unwrap_or(0)));
                v
            }
            // The owner: the items and how many opened the link. Nothing about claims, unless
            // the spec shows a claimed-or-not flag (never who, never a note).
            Viewer::Host => {
                let show = show_claimed(ctx.spec);
                let items = s
                    .items
                    .iter()
                    .map(|i| {
                        let mut v = i.json();
                        if show {
                            v["claimed"] = json!(s.claims.contains_key(&i.id));
                        }
                        v
                    })
                    .collect();
                let mut v = base(items);
                v["guests"] = json!(ctx.players.len());
                v["show_claimed_to_owner"] = json!(show);
                v
            }
            Viewer::BigScreen => self.lobby(ctx, state),
        }
    }

    fn lobby(&self, ctx: &KitCtx, state: &Value) -> Value {
        json!({ "title": self.title(ctx.spec), "owner_name": owner(ctx.spec), "items": load(state).items.len() })
    }

    fn host_summary(&self, ctx: &KitCtx, state: &Value) -> Value {
        let s = load(state);
        let mut v = json!({ "items": s.items.len(), "guests": ctx.players.len() });
        if show_claimed(ctx.spec) {
            v["claimed"] = json!(s
                .items
                .iter()
                .filter(|i| s.claims.contains_key(&i.id))
                .count());
        }
        v
    }
}

/// A guest's note on their claim: other guests read it, so links come out and the word filter
/// applies ([`words::clean_text`]). Empty or missing: no note.
fn guest_note(v: Option<&Value>) -> Result<Option<String>, KitError> {
    match v {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) if words::flatten(s).is_empty() => Ok(None),
        Some(Value::String(s)) => words::clean_text(s, GUEST_NOTE_MAX)
            .map(Some)
            .map_err(|e| bad(e.message())),
        Some(_) => Err(bad("note must be text")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pocket::kits::Player;

    fn spec() -> Value {
        json!({
            "title": "Mia's 30th",
            "owner_name": "Mia",
            "items": [
                { "id": "a", "title": "Pasta maker", "url": "https://shop.example/pasta", "price_hint": "€60" },
                { "id": "b", "title": "Hiking socks", "note": "Size 38" },
                { "id": "c", "title": "A book" },
            ],
        })
    }

    fn now() -> DateTime<Utc> {
        DateTime::parse_from_rfc3339("2026-12-14T10:00:00Z")
            .unwrap()
            .with_timezone(&Utc)
    }

    fn player(id: &str) -> Player {
        Player {
            id: id.into(),
            name: id.into(),
            avatar: String::new(),
            team: None,
            joined_at: now(),
        }
    }

    const TA: &str = "0123456789abcdef0123456789abcdef";
    const TB: &str = "fedcba9876543210fedcba9876543210";

    #[test]
    fn rules_and_registration() {
        let r = Wishlist.rules(&spec());
        assert_eq!(
            r.retention,
            Retention::AfterDate {
                fields: &["closes_at"],
                days: 7
            }
        );
        assert!(!r.needs_pin);
        assert!(Wishlist.stable_address_only());
        assert!(Wishlist.ticks_unwatched());
        assert!(Wishlist.nameless_join());
        assert!(Wishlist.validate_spec(&spec()).is_ok());
    }

    #[test]
    fn urls_are_https_links_only() {
        assert_eq!(
            clean_url(" https://shop.example/a?b=1 ").unwrap(),
            "https://shop.example/a?b=1"
        );
        for bad in [
            "javascript:alert(1)",
            "JavaScript:alert(1)",
            "http://shop.example/a",
            "data:text/html,<b>x</b>",
            "https://user:pw@shop.example/",
            "https://user@shop.example/",
            "https:///nohost",
            "https:shop.example/a",
            "https:\\\\shop.example/a",
            "https://",
            "https://shop.example/a b",
            "shop.example/a",
            "",
        ] {
            assert!(clean_url(bad).is_err(), "{bad:?}");
        }
        let long = format!("https://shop.example/{}", "a".repeat(URL_MAX));
        assert!(clean_url(&long).is_err());
    }

    #[test]
    fn spec_limits() {
        let mut s = spec();
        s["items"] = json!((0..=MAX_ITEMS)
            .map(|i| json!({ "id": format!("x{i}"), "title": "t" }))
            .collect::<Vec<_>>());
        assert!(Wishlist
            .validate_spec(&s)
            .unwrap_err()
            .contains("at most 50"));
        s["items"].as_array_mut().unwrap().pop();
        assert!(Wishlist.validate_spec(&s).is_ok());
        for (field, v) in [
            ("title", json!("x".repeat(81))),
            ("owner_name", json!("x".repeat(41))),
            ("owner_name", json!("<b>Mia</b>")),
            ("items", json!([])),
            ("items", json!([{ "id": "a", "title": "x".repeat(121) }])),
            (
                "items",
                json!([{ "id": "a", "title": "t", "note": "x".repeat(301) }]),
            ),
            (
                "items",
                json!([{ "id": "a", "title": "t", "price_hint": "x".repeat(41) }]),
            ),
            (
                "items",
                json!([{ "id": "a", "title": "t", "url": "javascript:alert(1)" }]),
            ),
            (
                "items",
                json!([{ "id": "a", "title": "t" }, { "id": "a", "title": "u" }]),
            ),
            ("items", json!([{ "id": "a b", "title": "t" }])),
            ("closes_at", json!("soon")),
            ("show_claimed_to_owner", json!("yes")),
        ] {
            let mut s = spec();
            s[field] = v.clone();
            assert!(Wishlist.validate_spec(&s).is_err(), "{field} = {v}");
        }
    }

    #[test]
    fn a_claim_is_keyed_by_the_token_hash_and_only_that_token_undoes_it() {
        let spec = spec();
        let ps = [player("pl_a"), player("pl_b")];
        let mut st = Wishlist.init(&spec);
        let mut ctx = KitCtx::new(&spec, &ps, now());
        let a = Viewer::Guest("pl_a".into());
        let b = Viewer::Guest("pl_b".into());
        Wishlist
            .act(
                &mut ctx,
                &mut st,
                &a,
                "claim",
                &json!({ "item": "a", "token": TA }),
            )
            .unwrap();
        assert_eq!(st["claims"]["a"]["key"], json!(claim_key(TA)));
        assert!(!st["claims"].to_string().contains("pl_a"));
        assert!(ctx.events.is_empty(), "a claim writes no event row");
        assert!(matches!(
            Wishlist.act(
                &mut ctx,
                &mut st,
                &b,
                "claim",
                &json!({ "item": "a", "token": TB })
            ),
            Err(KitError::Coded { code: "taken", .. })
        ));
        assert!(matches!(
            Wishlist.act(
                &mut ctx,
                &mut st,
                &b,
                "unclaim",
                &json!({ "item": "a", "token": TB })
            ),
            Err(KitError::Coded {
                code: "not_yours",
                ..
            })
        ));
        assert!(matches!(
            Wishlist.act(&mut ctx, &mut st, &a, "claim", &json!({ "item": "b" })),
            Err(KitError::BadInput(_))
        ));
        Wishlist
            .act(
                &mut ctx,
                &mut st,
                &a,
                "unclaim",
                &json!({ "item": "a", "token": TA }),
            )
            .unwrap();
        assert_eq!(st["claims"], json!({}));
        assert_eq!(st["per_guest"], json!({}));
    }

    #[test]
    fn closing_time_ends_it() {
        let mut spec = spec();
        spec["closes_at"] = json!("2026-12-14T09:00:00Z");
        let mut st = Wishlist.init(&spec);
        let mut ctx = KitCtx::new(&spec, &[], now());
        assert!(matches!(
            Wishlist.act(
                &mut ctx,
                &mut st,
                &Viewer::Guest("p".into()),
                "claim",
                &json!({ "item": "a", "token": TA })
            ),
            Err(KitError::NotNow(_))
        ));
        assert!(Wishlist.tick(&mut ctx, &mut st));
        assert!(Wishlist.finished(&st));
        assert!(!Wishlist.tick(&mut ctx, &mut st));
    }

    #[test]
    fn a_broken_state_never_panics() {
        let spec = spec();
        for mut st in [
            Value::Null,
            json!({}),
            json!({ "items": [{ "id": 3 }], "claims": { "zz": {} } }),
        ] {
            let mut ctx = KitCtx::new(&spec, &[], now());
            for v in [Viewer::Host, Viewer::Guest("p".into()), Viewer::BigScreen] {
                let _ = Wishlist.view(&ctx, &st, &v);
            }
            let _ = Wishlist.host_summary(&ctx, &st);
            let _ = Wishlist.act(
                &mut ctx,
                &mut st,
                &Viewer::Host,
                "remove_item",
                &json!({ "item": "zz" }),
            );
        }
    }
}
