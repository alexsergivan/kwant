//! Money apps you make (pa12-money, autonomy/pocket-apps/pa12/money/brief.md): the `money` and
//! `people` field types, and the fixed actions `split_add` and `settle`, configured by the spec's
//! `actions.split`. The maths is the Split kit's, from the toolkit (`shares`, `balances`,
//! `settle`), so a made app and the Split kit give the same numbers for the same costs.
//!
//! - A `money` value is whole cents (the currency's minor unit) or a text like `"12,50"`, read by
//!   the toolkit's `parse_amount`. A number with a point (`12.5`) is refused with one line, and so
//!   is a text that names another currency (`"$12"` in a EUR app): one app has one currency.
//! - A `people` value is a list of the ids of players in the pocket now (1 to the field's `max`).
//! - `split_add {amount, paid_by?, split, what?, id?, client_id?}` writes one cost row into the
//!   split collection (write `server`, so nothing else writes it). A guest's `paid_by` is themselves
//!   unless they say; the host names it. With `id` it replaces a cost: a guest only their own,
//!   and someone else's id gets the same answer as one that doesn't exist. A plain add with a
//!   `client_id` the same person already sent is the same cost sent again (a phone that slept
//!   mid-send, a double tap): nothing is added, as the Split kit's `add_cost`.
//! - `settle {from, to, cents}` marks one line of the current who-pays-whom list paid, as the
//!   Split kit's `mark_paid`: only those two people or the host, and only an exact current line.
//!   Nobody pays through kwant.
//! - `undo_paid {payment_id}` takes one of those marks back, as the Split kit's `undo_paid`: only
//!   whoever marked it or the host, and the line is owed again (the books are worked out from the
//!   costs and payments, so removing the payment is all it takes).
//! - The view's `money` part has the totals, every player's balance, the who-pays-whom lines and
//!   the payments, all worked out here; a screen only draws them.

use super::super::kits::{KitCtx, KitError, Player, Viewer};
use super::super::split::{CLIENT_ID_MAX, MAX_COSTS, MAX_PAYMENTS, WHAT_MAX};
use super::super::toolkit::{self, Currency, MathCost, MathPayment, CURRENCIES, DEFAULT_CURRENCY, MAX_MINOR};
use super::super::words;
use super::collections::{self, HOST_OWNER};
use super::spec::{self, MAX_POCKET_ROWS, PEOPLE_MAX, ROWS_FULL};
use chrono::SecondsFormat;
use serde_json::{json, Map, Value};

/// The split collection's fields: `amount` (money), `paid_by` (people, max 1), `split` (people)
/// and, if the app wants a label, `what` (text).
pub const SPLIT_FIELDS: &[&str] = &["amount", "paid_by", "split", "what"];
/// Payments the view lists (the newest; `payments_count` is the true number).
pub const PAYMENTS_SHOWN: usize = 20;
/// A guest's own shares the view lists (the newest costs).
pub const SHARES_SHOWN: usize = 200;

pub const NOT_YOURS: &str = "Only the two people in a payment, or the host, can mark it paid.";
pub const SETTLE_CHANGED: &str = "The list just changed: someone changed a cost or marked a payment. Here it is again.";
/// The Split kit's words for a payment that was already undone (or never marked).
pub const GONE: &str = "That payment isn't marked paid any more.";

fn bad(m: impl Into<String>) -> KitError {
    KitError::BadInput(m.into())
}

fn coded(status: u16, code: &'static str, message: &str, extra: Value) -> KitError {
    KitError::Coded { status, code, message: message.into(), extra }
}

/// The app's currency (EUR when it has no money field).
pub fn currency(spec: &Value) -> Currency {
    spec::app_currency(spec).or_else(|| Currency::of(DEFAULT_CURRENCY)).expect("EUR is in the table")
}

// ---- field values ----

/// Every mark a text may carry for a currency (its code and its symbol), longest first, with
/// the codes each one can mean (`kr` is SEK, NOK or DKK).
fn marks() -> Vec<(String, Vec<&'static str>)> {
    let mut m: Vec<(String, Vec<&'static str>)> = Vec::new();
    for &(code, symbol, _, _) in CURRENCIES.iter() {
        for mark in [code.to_string(), symbol.trim().to_string()] {
            match m.iter_mut().find(|(k, _)| *k == mark) {
                Some((_, codes)) => codes.push(code),
                None => m.push((mark, vec![code])),
            }
        }
    }
    m.sort_by_key(|a| std::cmp::Reverse(a.0.len()));
    m
}

/// The first currency mark in `raw` that can't mean `cur` (`"CA$"` in a USD app), read left to
/// right with the longest mark first, so `CA$` is never read as `$`.
fn other_currency(raw: &str, cur: Currency) -> Option<&'static str> {
    let marks = marks();
    let mut rest = raw;
    while !rest.is_empty() {
        if let Some((mark, codes)) = marks.iter().find(|(k, _)| rest.starts_with(k.as_str())) {
            if !codes.contains(&cur.code) {
                return Some(codes[0]);
            }
            rest = &rest[mark.len()..];
        } else {
            let c = rest.chars().next().expect("not empty");
            rest = &rest[c.len_utf8()..];
        }
    }
    None
}

/// A `money` value in whole cents: an integer, or a text the toolkit's `parse_amount` reads.
/// `Err` is one plain line naming the field.
pub fn money_value(field: &str, v: &Value, cur: Currency) -> Result<i64, String> {
    let example = toolkit::fmt(1250, cur);
    let code = match v {
        Value::Number(n) => match n.as_i64() {
            Some(c) if c <= 0 => {
                if c == 0 {
                    "amount_zero"
                } else {
                    "amount_bad"
                }
            }
            Some(c) if c > MAX_MINOR => "amount_too_big",
            Some(c) => return Ok(c),
            None if n.is_u64() => "amount_too_big",
            // 12.5, or 12.0: a number with a point is never read as money
            None => {
                return Err(format!(
                    "{field}: send whole cents as a number (1250 is {example}) or the amount as a text like \"12.50\", not a number with a point."
                ))
            }
        },
        Value::String(s) => {
            if let Some(other) = other_currency(s, cur) {
                return Err(format!("{field}: this app counts money in {} only, not {other}.", cur.code));
            }
            // "12.50 EUR": the app's own code is fine (parse_amount strips only the symbols)
            match toolkit::parse_amount(&s.replace(cur.code, ""), cur) {
                Ok(c) => return Ok(c),
                Err(code) => code,
            }
        }
        _ => return Err(format!("{field}: send an amount, like \"12.50\" or 1250 (whole cents).")),
    };
    Err(match code {
        "amount_empty" => format!("{field}: send an amount, like \"12.50\"."),
        "amount_zero" => format!("{field}: an amount can't be 0."),
        "amount_too_big" => format!("{field}: one amount can be at most {}.", toolkit::fmt(MAX_MINOR, cur)),
        _ if cur.minor == 0 => format!("{field}: send a whole amount, like \"1500\", with no point."),
        _ => format!("{field}: send an amount like \"12.50\": digits, then at most {} after the point.", cur.minor),
    })
}

/// A `people` value: the ids of 1 to `max` players in the pocket now, each once, in the
/// pocket's player order.
pub fn people_value(field: &str, v: &Value, players: &[Player], max: usize) -> Result<Vec<String>, String> {
    let list: Vec<&str> = match v {
        Value::String(s) => vec![s.as_str()],
        Value::Array(a) => a.iter().map(|x| x.as_str().ok_or_else(|| format!("{field}: send a list of player ids."))).collect::<Result<_, _>>()?,
        _ => return Err(format!("{field}: send a list of player ids.")),
    };
    if list.is_empty() {
        return Err(format!("{field}: pick at least one person."));
    }
    if list.iter().any(|id| !players.iter().any(|p| p.id == *id)) {
        return Err(format!("{field}: pick people who are in the app now."));
    }
    let out: Vec<String> = players.iter().filter(|p| list.contains(&p.id.as_str())).map(|p| p.id.clone()).collect();
    if out.len() > max {
        return Err(if max == 1 { format!("{field}: pick one person.") } else { format!("{field}: pick at most {max} people.") });
    }
    Ok(out)
}

/// The most a `people` field picks: its `max`, else every player there can be.
pub fn people_max(def: &Value) -> usize {
    def["max"].as_u64().unwrap_or(PEOPLE_MAX).min(PEOPLE_MAX) as usize
}

// ---- the spec's `actions.split` ----

/// The split collection's name, when the spec configures `actions.split`.
pub fn split_coll(spec: &Value) -> Option<&str> {
    spec["actions"].get("split").filter(|v| v.is_object())?["collection"].as_str()
}

/// `actions.split {collection}`: the collection's write is `server`, its read `everyone` (the
/// balances are everyone's anyway), and its fields are `amount` (money), `paid_by` (people,
/// max 1), `split` (people) and optionally `what` (text). `Err` is one plain sentence.
pub fn check_split(spec: &Value) -> Result<(), String> {
    let Some(s) = spec["actions"].get("split").filter(|v| v.is_object()) else { return Ok(()) };
    if let Some(k) = s.as_object().and_then(|o| o.keys().find(|k| *k != "collection")) {
        return Err(format!("actions.split doesn't take {:?}. It takes collection.", k.chars().take(40).collect::<String>()));
    }
    let coll = s["collection"].as_str().ok_or("actions.split needs collection: where the costs go.")?;
    let def = spec["collections"].get(coll).filter(|v| v.is_object()).ok_or_else(|| format!("actions.split: there's no collection called {:?}.", coll.chars().take(40).collect::<String>()))?;
    if def["write"] != "server" {
        return Err(format!("actions.split: collection {coll:?} needs write \"server\", so costs come only through split_add."));
    }
    if def["read"] != "everyone" {
        return Err(format!("actions.split: collection {coll:?} needs read \"everyone\": everyone sees the balances the costs make."));
    }
    let fields = def["fields"].as_object().cloned().unwrap_or_default();
    let ty = |f: &str| fields.get(f).and_then(|d| d["type"].as_str()).unwrap_or("");
    if ty("amount") != "money" {
        return Err(format!("actions.split: collection {coll:?} needs a money field called \"amount\"."));
    }
    if ty("paid_by") != "people" || fields["paid_by"]["max"].as_u64() != Some(1) {
        return Err(format!("actions.split: collection {coll:?} needs a people field \"paid_by\" with max 1 (who paid)."));
    }
    if ty("split") != "people" {
        return Err(format!("actions.split: collection {coll:?} needs a people field called \"split\" (who it's for)."));
    }
    if fields.contains_key("what") && ty("what") != "text" {
        return Err(format!("actions.split: field \"what\" in {coll:?} is a text."));
    }
    if let Some(k) = fields.keys().find(|k| !SPLIT_FIELDS.contains(&k.as_str())) {
        return Err(format!("actions.split: collection {coll:?} has only the fields amount, paid_by, split and what, not {:?}.", k.chars().take(40).collect::<String>()));
    }
    Ok(())
}

// ---- the books ----

/// The costs and payments as the toolkit sees them: player indexes in `players` order. A cost
/// or payment naming someone no longer in the pocket is left out (removing them is refused
/// while they're in one, so only a damaged state has one).
struct Books {
    costs: Vec<(String, MathCost)>,
    payments: Vec<MathPayment>,
}

fn index(players: &[Player], id: &str) -> Option<usize> {
    players.iter().position(|p| p.id == id)
}

fn ids(v: &Value) -> Vec<&str> {
    match v {
        Value::Array(a) => a.iter().filter_map(Value::as_str).collect(),
        Value::String(s) => vec![s.as_str()],
        _ => vec![],
    }
}

fn books(spec: &Value, state: &Value, players: &[Player]) -> Books {
    let mut costs = Vec::new();
    if let Some(coll) = split_coll(spec) {
        for r in collections::rows(state, coll) {
            let v = &r["values"];
            let cents = v["amount"].as_i64().unwrap_or(0);
            let paid_by = ids(&v["paid_by"]).first().and_then(|id| index(players, id));
            let split: Option<Vec<usize>> = ids(&v["split"]).iter().map(|id| index(players, id)).collect();
            if let (true, Some(paid_by), Some(split)) = (cents > 0, paid_by, split) {
                costs.push((r["id"].as_str().unwrap_or("").to_string(), MathCost { cents, paid_by, split }));
            }
        }
    }
    let payments = state["payments"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|p| Some(MathPayment { from: index(players, p["from"].as_str()?)?, to: index(players, p["to"].as_str()?)?, cents: p["cents"].as_i64()? }))
                .collect()
        })
        .unwrap_or_default();
    Books { costs, payments }
}

/// The who-pays-whom lines now, as `(from id, to id, cents)`.
fn lines(spec: &Value, state: &Value, players: &[Player]) -> Vec<(String, String, i64)> {
    let b = books(spec, state, players);
    let costs: Vec<MathCost> = b.costs.into_iter().map(|(_, c)| c).collect();
    let nets: Vec<i64> = toolkit::balances(players.len(), &costs, &b.payments).iter().map(|x| x.net).collect();
    toolkit::settle(&nets).into_iter().map(|(d, c, x)| (players[d].id.clone(), players[c].id.clone(), x)).collect()
}

fn name(players: &[Player], id: &str) -> String {
    players.iter().find(|p| p.id == id).map(|p| p.name.clone()).unwrap_or_default()
}

fn lines_json(lines: &[(String, String, i64)], players: &[Player], cur: Currency) -> Value {
    json!(lines
        .iter()
        .map(|(from, to, cents)| json!({ "from": from, "from_name": name(players, from), "to": to, "to_name": name(players, to), "cents": cents, "text": toolkit::fmt(*cents, cur) }))
        .collect::<Vec<_>>())
}

// ---- actions ----

/// `split_add {amount, paid_by?, split, what?, id?, client_id?}`: one cost into the split collection.
pub fn split_add(ctx: &mut KitCtx, state: &mut Value, actor: &Viewer, body: &Value) -> Result<(), KitError> {
    let coll = split_coll(ctx.spec).ok_or_else(|| bad("This app has no split action."))?.to_string();
    let o = super::actions::only(body, &["amount", "paid_by", "split", "what", "id", "client_id"], "split_add")?;
    let who = match actor {
        Viewer::Guest(id) => id.as_str(),
        Viewer::Host => HOST_OWNER,
        Viewer::BigScreen => return Err(bad("The big screen can't add costs.")),
    };
    // As `put`: a lock (or a timer that ran out) closes the costs to guests; the host may still
    if matches!(actor, Viewer::Guest(_)) && super::actions::coll_locked(state, &coll, ctx.now) {
        return Err(KitError::NotNow("Adding costs is closed right now.".into()));
    }
    // As the Split kit's add_cost (split.rs): absent or null is none, else 1 to CLIENT_ID_MAX characters
    let client_id = match o.get("client_id") {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) if !s.is_empty() && s.chars().count() <= CLIENT_ID_MAX => Some(s.clone()),
        Some(_) => return Err(bad(format!("client_id is 1 to {CLIENT_ID_MAX} characters."))),
    };
    let def = &ctx.spec["collections"][coll.as_str()]["fields"];
    let cur = currency(ctx.spec);
    let amount = money_value("amount", o.get("amount").unwrap_or(&Value::Null), cur).map_err(bad)?;
    let paid_by = match (o.get("paid_by").filter(|v| !v.is_null()), actor) {
        (Some(v), _) => people_value("paid_by", v, ctx.players, 1).map_err(bad)?,
        (None, Viewer::Guest(me)) => vec![me.clone()],
        (None, _) => return Err(bad("paid_by: say who paid.")),
    };
    let split = people_value("split", o.get("split").unwrap_or(&Value::Null), ctx.players, people_max(&def["split"])).map_err(bad)?;
    let mut values = json!({ "amount": amount, "paid_by": paid_by, "split": split });
    if let Some(w) = o.get("what").filter(|v| !v.is_null()) {
        if !def.get("what").is_some_and(Value::is_object) {
            return Err(bad("what: this app's costs have no label."));
        }
        let max = def["what"]["max"].as_u64().unwrap_or(WHAT_MAX as u64) as usize;
        let s = w.as_str().ok_or_else(|| bad("what: send a text."))?;
        values["what"] = json!(words::clean_text(s, max).map_err(|e| bad(format!("what: {}", e.message())))?);
    }
    let at = ctx.now.to_rfc3339_opts(SecondsFormat::Secs, true);
    if !state["rows"].is_object() {
        state["rows"] = json!({});
    }
    if !state["rows"][coll.as_str()].is_array() {
        state["rows"][coll.as_str()] = json!([]);
    }
    let full = collections::total_rows(state) >= MAX_POCKET_ROWS;
    let list = state["rows"][coll.as_str()].as_array_mut().expect("just made a list");
    if let Some(id) = o.get("id").filter(|v| !v.is_null()) {
        // Someone else's cost gets the same answer as one that doesn't exist (the write rule)
        let id = id.as_str().unwrap_or("");
        let row = list.iter_mut().find(|r| r["id"].as_str() == Some(id) && (matches!(actor, Viewer::Host) || r["owner"].as_str() == Some(who)));
        let row = row.ok_or_else(|| bad("id: you have no cost with that id."))?;
        row["values"] = values;
        row["at"] = json!(at);
        return Ok(());
    }
    // The same cost sent again by the same person (a phone that slept mid-send): already there.
    // Before the limits, so a resend is never refused as full because other costs came in between.
    if let Some(cid) = client_id.as_deref() {
        if list.iter().any(|r| r["client_id"].as_str() == Some(cid) && r["owner"].as_str() == Some(who)) {
            return Ok(());
        }
    }
    if list.len() >= MAX_COSTS {
        return Err(KitError::NotNow(format!("This app holds at most {MAX_COSTS} costs.")));
    }
    if full {
        return Err(KitError::NotNow(ROWS_FULL.into()));
    }
    let mut row = json!({ "id": collections::new_row_id(), "owner": who, "values": values, "at": at });
    if let Some(cid) = client_id {
        row["client_id"] = json!(cid);
    }
    list.push(row);
    Ok(())
}

/// `settle {from, to, cents}`: marks one line of the current who-pays-whom list paid.
pub fn settle(ctx: &mut KitCtx, state: &mut Value, actor: &Viewer, body: &Value) -> Result<(), KitError> {
    split_coll(ctx.spec).ok_or_else(|| bad("This app has no split action."))?;
    let o = super::actions::only(body, &["from", "to", "cents"], "settle")?;
    let from = o.get("from").and_then(Value::as_str).ok_or_else(|| bad("from: the id of the person who pays."))?.to_string();
    let to = o.get("to").and_then(Value::as_str).ok_or_else(|| bad("to: the id of the person who gets the money."))?.to_string();
    let cents = o.get("cents").and_then(Value::as_i64).ok_or_else(|| bad("cents: the line's amount in whole cents."))?;
    let who = match actor {
        Viewer::Guest(me) if *me == from || *me == to => me.as_str(),
        Viewer::Guest(_) => return Err(coded(403, "not_yours", NOT_YOURS, Value::Null)),
        Viewer::Host => HOST_OWNER,
        Viewer::BigScreen => return Err(bad("The big screen can't mark payments.")),
    };
    let now = lines(ctx.spec, state, ctx.players);
    if !now.iter().any(|(d, c, x)| *d == from && *c == to && *x == cents) {
        let settle = lines_json(&now, ctx.players, currency(ctx.spec));
        return Err(coded(409, "settle_changed", SETTLE_CHANGED, json!({ "settle": settle })));
    }
    if !state["payments"].is_array() {
        state["payments"] = json!([]);
    }
    let list = state["payments"].as_array_mut().expect("just made a list");
    if list.len() >= MAX_PAYMENTS {
        return Err(coded(409, "too_many_payments", "This app can't take more payments.", Value::Null));
    }
    let at = ctx.now.to_rfc3339_opts(SecondsFormat::Secs, true);
    list.push(json!({ "id": collections::new_row_id(), "from": from, "to": to, "cents": cents, "by": who, "at": at }));
    Ok(())
}

/// `undo_paid {payment_id}`: takes back one payment `settle` marked, as the Split kit's
/// `undo_paid`. Only whoever marked it (`by`) or the host may; anyone else gets 403 `not_yours`
/// naming who can. An id that isn't marked paid (undone already, or never) gets 404 `gone`.
pub fn undo_paid(ctx: &mut KitCtx, state: &mut Value, actor: &Viewer, body: &Value) -> Result<(), KitError> {
    split_coll(ctx.spec).ok_or_else(|| bad("This app has no split action."))?;
    let o = super::actions::only(body, &["payment_id"], "undo_paid")?;
    let id = o.get("payment_id").and_then(Value::as_str).ok_or_else(|| bad("Which payment?"))?;
    let who = match actor {
        Viewer::Guest(me) => me.as_str(),
        Viewer::Host => HOST_OWNER,
        Viewer::BigScreen => return Err(bad("The big screen can't undo payments.")),
    };
    let list = state["payments"].as_array_mut().ok_or_else(|| coded(404, "gone", GONE, Value::Null))?;
    let i = list.iter().position(|p| p["id"].as_str() == Some(id)).ok_or_else(|| coded(404, "gone", GONE, Value::Null))?;
    let by = list[i]["by"].as_str().unwrap_or("");
    if !(matches!(actor, Viewer::Host) || by == who) {
        let msg = if by == HOST_OWNER {
            "Only the host can undo this.".to_string()
        } else {
            let n = name(ctx.players, by);
            format!("Only {} (who marked it) or the host can undo this.", if n.is_empty() { "Someone" } else { n.as_str() })
        };
        return Err(coded(403, "not_yours", &msg, Value::Null));
    }
    list.remove(i);
    Ok(())
}

/// Removing a player who is in a cost (added it, paid it or shares it) or a payment would
/// change everyone else's balances, so it is refused.
pub fn may_remove(spec: &Value, state: &Value, player_id: &str) -> Result<(), KitError> {
    let Some(coll) = split_coll(spec) else { return Ok(()) };
    let in_cost = collections::rows(state, coll).iter().any(|r| {
        r["owner"].as_str() == Some(player_id) || ids(&r["values"]["paid_by"]).contains(&player_id) || ids(&r["values"]["split"]).contains(&player_id)
    });
    let in_payment = state["payments"].as_array().is_some_and(|a| a.iter().any(|p| p["from"].as_str() == Some(player_id) || p["to"].as_str() == Some(player_id)));
    if in_cost || in_payment {
        return Err(KitError::NotNow("This player is in the costs, so removing them would change everyone's balances.".into()));
    }
    Ok(())
}

// ---- the view ----

/// The view's `money` part (`None` without `actions.split`): the same for every viewer, except
/// that a guest also gets `my_shares`, their own share of each of the newest costs, and each
/// payment's `mine` says whether this viewer may `undo_paid` it (they marked it, or they're the
/// host); `by` is who marked it (a player id, or `"host"`).
pub fn view(spec: &Value, state: &Value, players: &[Player], viewer: &Viewer) -> Option<Value> {
    split_coll(spec)?;
    let cur = currency(spec);
    let b = books(spec, state, players);
    let costs: Vec<MathCost> = b.costs.iter().map(|(_, c)| c.clone()).collect();
    let bal = toolkit::balances(players.len(), &costs, &b.payments);
    let nets: Vec<i64> = bal.iter().map(|x| x.net).collect();
    let settle: Vec<(String, String, i64)> = toolkit::settle(&nets).into_iter().map(|(d, c, x)| (players[d].id.clone(), players[c].id.clone(), x)).collect();
    let total: i64 = costs.iter().map(|c| c.cents).sum();
    let balances: Vec<Value> = players
        .iter()
        .zip(&bal)
        .map(|(p, x)| json!({ "id": p.id, "name": p.name, "paid": x.paid, "share": x.share, "sent": x.sent, "received": x.received, "net": x.net, "net_text": toolkit::fmt(x.net, cur) }))
        .collect();
    let all: &[Value] = state["payments"].as_array().map_or(&[][..], Vec::as_slice);
    let payments: Vec<Value> = all[all.len().saturating_sub(PAYMENTS_SHOWN)..]
        .iter()
        .map(|p| {
            let cents = p["cents"].as_i64().unwrap_or(0);
            let by = p["by"].as_str().unwrap_or("");
            let mine = match viewer {
                Viewer::Host => true,
                Viewer::Guest(me) => !by.is_empty() && by == me,
                Viewer::BigScreen => false,
            };
            json!({ "id": p["id"], "from": p["from"], "to": p["to"], "cents": cents, "text": toolkit::fmt(cents, cur), "by": by, "mine": mine, "at": p["at"] })
        })
        .collect();
    let mut out = json!({
        "currency": cur.json(),
        "total": total,
        "total_text": toolkit::fmt(total, cur),
        "balances": balances,
        "settle": lines_json(&settle, players, cur),
        "square": settle.is_empty(),
        "payments": payments,
        "payments_count": all.len(),
    });
    if let Viewer::Guest(me) = viewer {
        if let Some(i) = index(players, me) {
            let mut mine = Map::new();
            for (id, c) in b.costs.iter().rev().take(SHARES_SHOWN) {
                if let Some((_, s)) = toolkit::shares(c.cents, c.paid_by, &c.split).into_iter().find(|(m, _)| *m == i) {
                    mine.insert(id.clone(), json!(s));
                }
            }
            out["my_shares"] = Value::Object(mine);
        }
    }
    Some(out)
}
