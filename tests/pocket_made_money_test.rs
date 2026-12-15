//! pa12-money (autonomy/pocket-apps/pa12/money/brief.md): money apps you make. A made app with a
//! `money` + `people` split collection and `actions.split` gets the fixed actions `split_add` and
//! `settle`, and its balances are worked out on the box with the Split kit's maths, which now
//! lives in the toolkit. These drive the kits directly: the made app settles the Lisbon trip the
//! same as the Split kit, the leftover cent goes to the payer, a guest can't edit someone else's
//! cost, and a float or a second currency is refused with its one line.
//!
//! made-money-undo (autonomy/pocket-apps/pa12/money-undo/brief.md): `undo_paid {payment_id}`
//! takes a "marked paid" back with the Split kit's rules and words, each view payment says `by`
//! and `mine`, and the go-live dry run marks a line paid and undoes it.

use chrono::{DateTime, TimeZone, Utc};
use kwnt::{
    broker::PermissionBroker,
    config::Config,
    db::Database,
    pocket::{
        self,
        kits::{Kit, KitCtx, KitError, Player, Viewer},
        made::{dry_run, money, Made},
        split::Split,
    },
    router::LayaRouter,
    server::AppState,
    tools::ToolRunner,
};
use serde_json::{json, Value};

fn now() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 6, 13, 10, 0, 0).unwrap()
}

fn player(id: &str, name: &str) -> Player {
    Player { id: id.into(), name: name.into(), avatar: "fox".into(), team: None, joined_at: Utc.with_ymd_and_hms(2026, 6, 12, 9, 0, 0).unwrap() }
}

/// Oleks, Ana, Ben, Kai and Zoe, in this order (the Split kit's m1..m5).
fn players() -> Vec<Player> {
    ["Oleks", "Ana", "Ben", "Kai", "Zoe"].iter().enumerate().map(|(i, n)| player(&format!("p{}", i + 1), n)).collect()
}

fn costs_coll() -> Value {
    json!({
        "read": "everyone",
        "write": "server",
        "fields": {
            "amount": { "type": "money", "currency": "EUR" },
            "paid_by": { "type": "people", "max": 1 },
            "split": { "type": "people" },
            "what": { "type": "text", "max": 60 }
        }
    })
}

fn made_spec() -> Value {
    json!({
        "format": "made/1",
        "title": "Lisbon trip",
        "retention": "after_end",
        "collections": { "costs": costs_coll() },
        "actions": { "split": { "collection": "costs" } }
    })
}

fn guest(id: &str) -> Viewer {
    Viewer::Guest(id.into())
}

fn made_act(spec: &Value, ps: &[Player], state: &mut Value, who: &Viewer, name: &str, body: Value) -> Result<(), KitError> {
    Made.act(&mut KitCtx::new(spec, ps, now()), state, who, name, &body)
}

fn made_view(spec: &Value, ps: &[Player], state: &Value, who: &Viewer) -> Value {
    Made.view(&KitCtx::new(spec, ps, now()), state, who)
}

fn bad(r: Result<(), KitError>) -> String {
    match r {
        Err(KitError::BadInput(m)) => m,
        other => panic!("expected a 400 line, got {other:?}"),
    }
}

/// A fresh made app with all five people in it.
fn made_app() -> (Value, Value, Vec<Player>) {
    let spec = made_spec();
    assert_eq!(Made.validate_spec(&spec), Ok(()));
    let mut state = Made.init(&spec);
    let ps = players();
    for i in 0..ps.len() {
        Made.on_join(&mut KitCtx::new(&spec, &ps[..=i], now()), &mut state, &ps[i]);
    }
    (spec, state, ps)
}

const ALL: [&str; 5] = ["1", "2", "3", "4", "5"];

/// The eight Lisbon costs from the Split kit's tests: (what, amount, paid by, split), people by number.
fn lisbon() -> Vec<(&'static str, &'static str, &'static str, Vec<&'static str>)> {
    vec![
        ("Taxi from the airport", "38,50", "4", ALL.to_vec()),
        ("Airbnb, 3 nights", "612", "1", ALL.to_vec()),
        ("Groceries", "47.23", "4", ALL.to_vec()),
        ("Tram 28", "31.80", "2", vec!["2", "3", "4"]),
        ("Pastéis de nata", "12.40", "2", ALL.to_vec()),
        ("Dinner at Taberna", "143.50", "3", ALL.to_vec()),
        ("Fado tickets", "100", "3", vec!["1", "3", "5"]),
        ("Train to Sintra", "54", "5", vec!["2", "3", "4", "5"]),
    ]
}

fn ids(prefix: &str, nums: &[&str]) -> Vec<String> {
    nums.iter().map(|n| format!("{prefix}{n}")).collect()
}

/// `(from, to, cents)` with the people as their numbers, so both kits' lines compare.
fn numbered(lines: &Value) -> Vec<(String, String, i64)> {
    lines
        .as_array()
        .unwrap()
        .iter()
        .map(|l| (l["from"].as_str().unwrap()[1..].to_string(), l["to"].as_str().unwrap()[1..].to_string(), l["cents"].as_i64().unwrap()))
        .collect()
}

#[test]
fn a_made_money_app_settles_the_same_as_the_split_kit() {
    // The made app: each cost added by the guest who paid it
    let (spec, mut state, ps) = made_app();
    for (what, amount, paid_by, split) in lisbon() {
        let body = json!({ "what": what, "amount": amount, "split": ids("p", &split) });
        assert_eq!(made_act(&spec, &ps, &mut state, &guest(&format!("p{paid_by}")), "split_add", body), Ok(()), "{what}");
    }
    let m = made_view(&spec, &ps, &state, &guest("p2"))["money"].clone();

    // The Split kit: the same costs (Oleks is the host seat there)
    let sspec = json!({"title": "Lisbon trip", "people": ["Oleks", "Ana", "Ben", "Kai", "Zoe"], "host_name": "Oleks", "currency": "EUR"});
    let mut sstate = Split.init(&sspec);
    let sps: Vec<Player> = ps[1..].to_vec();
    for i in 0..sps.len() {
        let ctx = KitCtx::new(&sspec, &sps[..i], now());
        assert_eq!(Split.admit(&ctx, &sstate, &sps[i].name.to_lowercase()), Ok(()));
        Split.on_join(&mut KitCtx::new(&sspec, &sps[..=i], now()), &mut sstate, &sps[i]);
    }
    for (i, (what, amount, paid_by, split)) in lisbon().into_iter().enumerate() {
        let who = if paid_by == "1" { Viewer::Host } else { guest(&format!("p{paid_by}")) };
        let body = json!({"client_id": format!("k{i}"), "what": what, "amount": amount, "paid_by": format!("m{paid_by}"), "split": ids("m", &split)});
        assert_eq!(Split.act(&mut KitCtx::new(&sspec, &sps, now()), &mut sstate, &who, "add_cost", &body), Ok(()), "{what}");
    }
    let s = Split.view(&KitCtx::new(&sspec, &sps, now()), &sstate, &Viewer::Host);

    assert_eq!(numbered(&m["settle"]), numbered(&s["settle"]), "same who-pays-whom lines");
    assert_eq!(
        numbered(&m["settle"]),
        [("2", "1", 15062), ("4", "1", 9378), ("4", "3", 1534), ("5", "1", 16355)].map(|(a, b, c)| (a.to_string(), b.to_string(), c)).to_vec(),
        "settle.py's Lisbon lines"
    );
    let nets = |list: &Value| list.as_array().unwrap().iter().map(|b| b["net"].as_i64().unwrap()).collect::<Vec<_>>();
    assert_eq!(nets(&m["balances"]), nets(&s["members"]), "same balances, person by person");
    assert_eq!(m["total"], 103943);
    assert_eq!(m["total_text"], "€1,039.43");
    assert_eq!(m["balances"][0]["net_text"], "€407.95");
    assert_eq!(m["square"], false);
    assert_eq!(m["currency"]["code"], "EUR");

    // Ana marks her line paid in both: she drops out, nobody else's line changes
    assert_eq!(made_act(&spec, &ps, &mut state, &guest("p2"), "settle", json!({"from": "p2", "to": "p1", "cents": 15062})), Ok(()));
    let s_line = s["settle"][0].clone();
    assert_eq!(Split.act(&mut KitCtx::new(&sspec, &sps, now()), &mut sstate, &guest("p2"), "mark_paid", &json!({"from": s_line["from"], "to": s_line["to"], "cents": s_line["cents"]})), Ok(()));
    let m2 = made_view(&spec, &ps, &state, &Viewer::Host)["money"].clone();
    let s2 = Split.view(&KitCtx::new(&sspec, &sps, now()), &sstate, &Viewer::Host);
    assert_eq!(numbered(&m2["settle"]), numbered(&s2["settle"]));
    assert_eq!(numbered(&m2["settle"]).len(), 3);
    assert_eq!(m2["payments_count"], 1);
    assert_eq!(m2["payments"][0]["text"], "€150.62");

    // Every line marked by the host: all square
    for l in numbered(&m2["settle"]) {
        let body = json!({"from": format!("p{}", l.0), "to": format!("p{}", l.1), "cents": l.2});
        assert_eq!(made_act(&spec, &ps, &mut state, &Viewer::Host, "settle", body), Ok(()));
    }
    let m3 = made_view(&spec, &ps, &state, &Viewer::BigScreen)["money"].clone();
    assert_eq!(m3["square"], true);
    assert!(m3["settle"].as_array().unwrap().is_empty());
    assert!(m3.get("my_shares").is_none(), "only a guest gets their own shares");
}

#[test]
fn the_leftover_cent_goes_to_whoever_paid() {
    let (spec, mut state, ps) = made_app();
    // €100 for three, paid by Ben: 33.33 + 33.34 + 33.33, Ben takes the cent
    assert_eq!(made_act(&spec, &ps, &mut state, &guest("p3"), "split_add", json!({"amount": 10000, "split": ["p1", "p3", "p5"]})), Ok(()));
    let share = |who: &str| -> i64 {
        let m = &made_view(&spec, &ps, &state, &guest(who))["money"];
        m["my_shares"].as_object().unwrap().values().next().unwrap().as_i64().unwrap()
    };
    assert_eq!((share("p1"), share("p3"), share("p5")), (3333, 3334, 3333));
    let m = made_view(&spec, &ps, &state, &Viewer::Host)["money"].clone();
    let b: Vec<(i64, i64)> = m["balances"].as_array().unwrap().iter().map(|x| (x["share"].as_i64().unwrap(), x["net"].as_i64().unwrap())).collect();
    assert_eq!(b, vec![(3333, -3333), (0, 0), (3334, 6666), (0, 0), (3333, -3333)]);
    assert_eq!(b.iter().map(|x| x.0).sum::<i64>(), 10000, "no cent lost or made");
    // Ana isn't in it: she has no share, and the host's view has no my_shares
    assert!(made_view(&spec, &ps, &state, &guest("p2"))["money"]["my_shares"].as_object().unwrap().is_empty());
    assert!(m.get("my_shares").is_none());
}

#[test]
fn a_guest_cant_edit_someone_elses_cost() {
    let (spec, mut state, ps) = made_app();
    assert_eq!(made_act(&spec, &ps, &mut state, &guest("p2"), "split_add", json!({"what": "Tram", "amount": "31.80", "split": ["p2", "p3"]})), Ok(()));
    let row = state["rows"]["costs"][0].clone();
    assert_eq!(row["owner"], "p2");
    assert_eq!(row["values"], json!({"amount": 3180, "paid_by": ["p2"], "split": ["p2", "p3"], "what": "Tram"}));
    let id = row["id"].as_str().unwrap().to_string();

    // Ben tries to rewrite Ana's cost: the same answer as an id that doesn't exist, and nothing changes
    let nosy = bad(made_act(&spec, &ps, &mut state, &guest("p3"), "split_add", json!({"id": id, "amount": 1, "split": ["p3"]})));
    let unknown = bad(made_act(&spec, &ps, &mut state, &guest("p3"), "split_add", json!({"id": "nope", "amount": 1, "split": ["p3"]})));
    assert_eq!(nosy, "id: you have no cost with that id.");
    assert_eq!(nosy, unknown);
    assert_eq!(state["rows"]["costs"][0], row);
    // Nor through the plain row actions: the collection is written only by split_add
    assert!(made_act(&spec, &ps, &mut state, &guest("p3"), "put", json!({"collection": "costs", "values": {"amount": 1, "paid_by": ["p3"], "split": ["p3"]}})).is_err());
    assert!(made_act(&spec, &ps, &mut state, &guest("p3"), "take_back", json!({"collection": "costs", "id": id})).is_err());
    assert_eq!(state["rows"]["costs"].as_array().unwrap().len(), 1);

    // Ana can change her own; the host can change anyone's
    assert_eq!(made_act(&spec, &ps, &mut state, &guest("p2"), "split_add", json!({"id": id, "amount": "32", "split": ["p2", "p3"]})), Ok(()));
    assert_eq!(state["rows"]["costs"][0]["values"]["amount"], 3200);
    assert_eq!(made_act(&spec, &ps, &mut state, &Viewer::Host, "split_add", json!({"id": id, "amount": 3300, "paid_by": "p2", "split": ["p2", "p3"]})), Ok(()));
    assert_eq!(state["rows"]["costs"][0]["values"]["amount"], 3300);
    assert_eq!(state["rows"]["costs"][0]["owner"], "p2", "the owner stays");

    // A guest can't mark someone else's payment, and a stale line comes back with the new list
    let r = made_act(&spec, &ps, &mut state, &guest("p4"), "settle", json!({"from": "p3", "to": "p2", "cents": 1650}));
    assert!(matches!(r, Err(KitError::Coded { status: 403, code: "not_yours", .. })), "{r:?}");
    match made_act(&spec, &ps, &mut state, &guest("p3"), "settle", json!({"from": "p3", "to": "p2", "cents": 1590})) {
        Err(KitError::Coded { status: 409, code: "settle_changed", message, extra }) => {
            assert_eq!(message, money::SETTLE_CHANGED);
            assert_eq!(extra["settle"][0]["cents"], 1650);
            assert_eq!(extra["settle"][0]["text"], "€16.50");
        }
        other => panic!("expected settle_changed, got {other:?}"),
    }
    assert_eq!(made_act(&spec, &ps, &mut state, &guest("p3"), "settle", json!({"from": "p3", "to": "p2", "cents": 1650})), Ok(()));
    assert_eq!(state["payments"][0]["by"], "p3");

    // Removing someone in the costs would change everyone's balances; Zoe isn't in any
    let ctx = KitCtx::new(&spec, &ps, now());
    assert!(matches!(Made.may_remove(&ctx, &state, "p3"), Err(KitError::NotNow(_))));
    assert!(matches!(Made.may_remove(&ctx, &state, "p2"), Err(KitError::NotNow(_))));
    assert_eq!(Made.may_remove(&ctx, &state, "p5"), Ok(()));
}

#[test]
fn a_float_or_a_second_currency_is_refused_with_its_line() {
    let (spec, mut state, ps) = made_app();
    let add = |state: &mut Value, amount: Value| bad(made_act(&spec, &ps, state, &guest("p2"), "split_add", json!({"amount": amount, "split": ["p2", "p3"]})));
    assert_eq!(add(&mut state, json!(12.5)), "amount: send whole cents as a number (1250 is €12.50) or the amount as a text like \"12.50\", not a number with a point.");
    assert_eq!(add(&mut state, json!(12.0)), add(&mut state, json!(12.5)), "a point is a point");
    assert_eq!(add(&mut state, json!("$12")), "amount: this app counts money in EUR only, not USD.");
    assert_eq!(add(&mut state, json!("12 GBP")), "amount: this app counts money in EUR only, not GBP.");
    assert_eq!(add(&mut state, json!("A$15")), "amount: this app counts money in EUR only, not AUD.");
    assert_eq!(add(&mut state, json!(0)), "amount: an amount can't be 0.");
    assert_eq!(add(&mut state, json!("1.234,50")), "amount: send an amount like \"12.50\": digits, then at most 2 after the point.");
    assert!(state["rows"]["costs"].is_null(), "nothing was added");
    // Its own currency is fine, as a symbol or a code
    for ok in [json!("€12.50"), json!("12.50 EUR"), json!(1250), json!("12,5")] {
        assert_eq!(made_act(&spec, &ps, &mut state, &guest("p2"), "split_add", json!({"amount": ok, "split": ["p2"]})), Ok(()), "{ok}");
    }
    assert!(state["rows"]["costs"].as_array().unwrap().iter().all(|r| r["values"]["amount"] == 1250));

    // A money field anywhere else (a plain collection, through put) has the same lines
    let mut s = made_spec();
    s["collections"]["tips"] = json!({"read": "everyone", "write": "guest_many", "max_per_guest": 3, "fields": {"tip": {"type": "money", "currency": "EUR"}}});
    assert_eq!(Made.validate_spec(&s), Ok(()));
    let mut st = Made.init(&s);
    let put = |st: &mut Value, v: Value| made_act(&s, &ps, st, &guest("p2"), "put", json!({"collection": "tips", "values": {"tip": v}}));
    assert_eq!(bad(put(&mut st, json!(2.5))), "tip: send whole cents as a number (1250 is €12.50) or the amount as a text like \"12.50\", not a number with a point.");
    assert_eq!(bad(put(&mut st, json!("£2"))), "tip: this app counts money in EUR only, not GBP.");
    assert_eq!(put(&mut st, json!("2,50")), Ok(()));
    assert_eq!(st["rows"]["tips"][0]["values"]["tip"], 250);

    // And a spec that counts in two currencies is refused before it runs
    s["collections"]["tips"]["fields"]["tip"]["currency"] = json!("USD");
    assert_eq!(
        Made.validate_spec(&s),
        Err("Collection \"tips\": field \"tip\" counts money in USD, but \"costs\".\"amount\" counts it in EUR; one app has one currency.".into())
    );
    s["collections"]["tips"]["fields"]["tip"]["currency"] = json!("BTC");
    assert!(Made.validate_spec(&s).unwrap_err().contains("is money and its currency must be one of EUR, USD"), "{:?}", Made.validate_spec(&s));
}

#[test]
fn people_fields_take_players_in_the_app() {
    let (spec, mut state, ps) = made_app();
    let add = |state: &mut Value, body: Value| bad(made_act(&spec, &ps, state, &guest("p2"), "split_add", body));
    assert_eq!(add(&mut state, json!({"amount": 100, "split": []})), "split: pick at least one person.");
    assert_eq!(add(&mut state, json!({"amount": 100, "split": ["p9"]})), "split: pick people who are in the app now.");
    assert_eq!(add(&mut state, json!({"amount": 100, "split": ["p2"], "paid_by": ["p2", "p3"]})), "paid_by: pick one person.");
    assert_eq!(bad(made_act(&spec, &ps, &mut state, &Viewer::Host, "split_add", json!({"amount": 100, "split": ["p2"]}))), "paid_by: say who paid.");
    // Repeats and order don't matter: kept once each, in the app's player order
    assert_eq!(made_act(&spec, &ps, &mut state, &guest("p2"), "split_add", json!({"amount": 100, "split": ["p4", "p2", "p4"]})), Ok(()));
    assert_eq!(state["rows"]["costs"][0]["values"]["split"], json!(["p2", "p4"]));
}

#[test]
fn the_split_action_needs_its_collection_shape() {
    let with = |f: &dyn Fn(&mut Value)| {
        let mut s = made_spec();
        f(&mut s);
        Made.validate_spec(&s)
    };
    assert_eq!(with(&|_| {}), Ok(()));
    assert_eq!(with(&|s| s["collections"]["costs"]["write"] = json!("guest_many")).unwrap_err(), "actions.split: collection \"costs\" needs write \"server\", so costs come only through split_add.");
    assert_eq!(with(&|s| s["collections"]["costs"]["read"] = json!("mine")).unwrap_err(), "actions.split: collection \"costs\" needs read \"everyone\": everyone sees the balances the costs make.");
    assert_eq!(with(&|s| s["collections"]["costs"]["fields"]["paid_by"]["max"] = json!(2)).unwrap_err(), "actions.split: collection \"costs\" needs a people field \"paid_by\" with max 1 (who paid).");
    assert_eq!(with(&|s| s["actions"]["split"]["collection"] = json!("nope")).unwrap_err(), "actions.split: there's no collection called \"nope\".");
    assert!(with(&|s| s["collections"]["costs"]["fields"]["amount"] = json!({"type": "int", "min": 1, "max": 9})).unwrap_err().contains("needs a money field called \"amount\""));
    // Without actions.split, the money actions aren't there
    let mut s = made_spec();
    s.as_object_mut().unwrap().remove("actions");
    s["collections"]["costs"]["write"] = json!("guest_many");
    s["collections"]["costs"]["max_per_guest"] = json!(5);
    assert_eq!(Made.validate_spec(&s), Ok(()));
    let ps = players();
    let mut st = Made.init(&s);
    assert_eq!(bad(made_act(&s, &ps, &mut st, &guest("p2"), "split_add", json!({"amount": 100, "split": ["p2"]}))), "This app has no split action.");
    assert!(made_view(&s, &ps, &st, &Viewer::Host).get("money").is_none());
}

// ---- made-money-undo ----

/// `(status, code, message)` of a coded refusal.
fn refused(r: Result<(), KitError>) -> (u16, &'static str, String) {
    match r {
        Err(KitError::Coded { status, code, message, .. }) => (status, code, message),
        other => panic!("expected a coded refusal, got {other:?}"),
    }
}

/// Ana (p2) pays €31.80 for herself and Ben (p3), so Ben owes Ana €15.90; Ben marks it paid.
/// Returns the app and the payment's id.
fn ben_marked_paid() -> (Value, Value, Vec<Player>, String) {
    let (spec, mut state, ps) = made_app();
    assert_eq!(made_act(&spec, &ps, &mut state, &guest("p2"), "split_add", json!({"what": "Tram", "amount": "31.80", "split": ["p2", "p3"]})), Ok(()));
    assert_eq!(made_act(&spec, &ps, &mut state, &guest("p3"), "settle", json!({"from": "p3", "to": "p2", "cents": 1590})), Ok(()));
    let id = state["payments"][0]["id"].as_str().unwrap().to_string();
    (spec, state, ps, id)
}

fn owed(spec: &Value, ps: &[Player], state: &Value) -> Value {
    made_view(spec, ps, state, &Viewer::Host)["money"]["settle"].clone()
}

#[test]
fn a_guest_undoes_their_own_mark_and_the_line_is_owed_again() {
    let (spec, mut state, ps) = made_app();
    assert_eq!(made_act(&spec, &ps, &mut state, &guest("p2"), "split_add", json!({"amount": "31.80", "split": ["p2", "p3"]})), Ok(()));
    let before = owed(&spec, &ps, &state);
    assert_eq!(numbered(&before), vec![("3".to_string(), "2".to_string(), 1590)]);
    assert_eq!(made_act(&spec, &ps, &mut state, &guest("p3"), "settle", json!({"from": "p3", "to": "p2", "cents": 1590})), Ok(()));
    assert_eq!(owed(&spec, &ps, &state), json!([]), "square after the mark");
    let id = state["payments"][0]["id"].as_str().unwrap().to_string();

    // Ben takes his mark back: the payment goes and the line is owed again, exactly as before
    assert_eq!(made_act(&spec, &ps, &mut state, &guest("p3"), "undo_paid", json!({"payment_id": id})), Ok(()));
    assert_eq!(state["payments"], json!([]));
    assert_eq!(owed(&spec, &ps, &state), before);
    let m = &made_view(&spec, &ps, &state, &guest("p3"))["money"];
    assert_eq!((m["square"].as_bool(), m["payments_count"].as_u64()), (Some(false), Some(0)));
    // And the line can be marked again
    assert_eq!(made_act(&spec, &ps, &mut state, &guest("p3"), "settle", json!({"from": "p3", "to": "p2", "cents": 1590})), Ok(()));
    assert_eq!(owed(&spec, &ps, &state), json!([]));
}

#[test]
fn a_second_undo_of_the_same_payment_is_gone() {
    let (spec, mut state, ps, id) = ben_marked_paid();
    assert_eq!(made_act(&spec, &ps, &mut state, &guest("p3"), "undo_paid", json!({"payment_id": id})), Ok(()));
    assert_eq!(refused(made_act(&spec, &ps, &mut state, &guest("p3"), "undo_paid", json!({"payment_id": id}))), (404, "gone", money::GONE.to_string()));
    assert_eq!(money::GONE, "That payment isn't marked paid any more.", "the Split kit's words");
    // So is an id that was never marked, for the host too
    assert_eq!(refused(made_act(&spec, &ps, &mut state, &Viewer::Host, "undo_paid", json!({"payment_id": "nope"}))).0, 404);
    // The body is checked like settle's
    assert_eq!(bad(made_act(&spec, &ps, &mut state, &guest("p3"), "undo_paid", json!({}))), "Which payment?");
    assert_eq!(bad(made_act(&spec, &ps, &mut state, &guest("p3"), "undo_paid", json!({"payment_id": 7}))), "Which payment?");
    assert!(bad(made_act(&spec, &ps, &mut state, &guest("p3"), "undo_paid", json!({"payment_id": id, "cents": 1}))).starts_with("undo_paid takes only payment_id;"));
}

#[test]
fn only_whoever_marked_it_or_the_host_can_undo_a_payment() {
    let (spec, mut state, ps, id) = ben_marked_paid();
    let paid = state["payments"].clone();
    // Ana (who got the money) and Kai (not in it) are told who can; nothing changes
    let msg = "Only Ben (who marked it) or the host can undo this.".to_string();
    for who in ["p2", "p4"] {
        assert_eq!(refused(made_act(&spec, &ps, &mut state, &guest(who), "undo_paid", json!({"payment_id": id}))), (403, "not_yours", msg.clone()), "{who}");
    }
    // The big screen can't
    assert_eq!(bad(made_act(&spec, &ps, &mut state, &Viewer::BigScreen, "undo_paid", json!({"payment_id": id}))), "The big screen can't undo payments.");
    assert_eq!(state["payments"], paid, "nothing was undone");

    // The host undoes anyone's
    assert_eq!(made_act(&spec, &ps, &mut state, &Viewer::Host, "undo_paid", json!({"payment_id": id})), Ok(()));
    assert_eq!(state["payments"], json!([]));

    // A mark the host made: only the host can take it back, not even the two people in it
    assert_eq!(made_act(&spec, &ps, &mut state, &Viewer::Host, "settle", json!({"from": "p3", "to": "p2", "cents": 1590})), Ok(()));
    assert_eq!(state["payments"][0]["by"], "host");
    let id = state["payments"][0]["id"].as_str().unwrap().to_string();
    for who in ["p2", "p3"] {
        assert_eq!(refused(made_act(&spec, &ps, &mut state, &guest(who), "undo_paid", json!({"payment_id": id}))), (403, "not_yours", "Only the host can undo this.".to_string()), "{who}");
    }
    assert_eq!(made_act(&spec, &ps, &mut state, &Viewer::Host, "undo_paid", json!({"payment_id": id})), Ok(()));
}

#[test]
fn each_payment_in_the_view_says_who_marked_it_and_whether_its_mine() {
    let (spec, mut state, ps, _) = ben_marked_paid();
    assert_eq!(made_act(&spec, &ps, &mut state, &guest("p2"), "split_add", json!({"amount": 1000, "split": ["p2", "p4"]})), Ok(()));
    assert_eq!(made_act(&spec, &ps, &mut state, &Viewer::Host, "settle", json!({"from": "p4", "to": "p2", "cents": 500})), Ok(()));
    let pays = |who: &Viewer| -> Vec<(String, bool)> {
        made_view(&spec, &ps, &state, who)["money"]["payments"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| (p["by"].as_str().unwrap().to_string(), p["mine"].as_bool().unwrap()))
            .collect()
    };
    let by = |m: [bool; 2]| vec![("p3".to_string(), m[0]), ("host".to_string(), m[1])];
    assert_eq!(pays(&guest("p3")), by([true, false]), "Ben marked the first");
    assert_eq!(pays(&guest("p2")), by([false, false]), "Ana got both, marked neither");
    assert_eq!(pays(&guest("p4")), by([false, false]), "Kai is in the second, the host marked it");
    assert_eq!(pays(&Viewer::Host), by([true, true]), "the host may undo any");
    assert_eq!(pays(&Viewer::BigScreen), by([false, false]));
    // The fields that were there are unchanged
    let p = &made_view(&spec, &ps, &state, &guest("p3"))["money"]["payments"][0];
    assert_eq!((p["from"].as_str(), p["to"].as_str(), p["cents"].as_i64(), p["text"].as_str()), (Some("p3"), Some("p2"), Some(1590), Some("€15.90")));
    assert!(p["id"].is_string() && p["at"].is_string(), "{p}");
}

#[test]
fn undo_paid_needs_the_split_action() {
    let mut s = made_spec();
    s.as_object_mut().unwrap().remove("actions");
    s["collections"]["costs"]["write"] = json!("guest_many");
    s["collections"]["costs"]["max_per_guest"] = json!(5);
    assert_eq!(Made.validate_spec(&s), Ok(()));
    let ps = players();
    let mut st = Made.init(&s);
    st["payments"] = json!([{"id": "x", "from": "p3", "to": "p2", "cents": 1, "by": "p3", "at": "2026-06-13T10:00:00Z"}]);
    for who in [guest("p3"), Viewer::Host] {
        assert_eq!(bad(made_act(&s, &ps, &mut st, &who, "undo_paid", json!({"payment_id": "x"}))), "This app has no split action.");
    }
    assert_eq!(st["payments"].as_array().unwrap().len(), 1);
}

#[test]
fn undo_paid_is_a_guest_and_host_action_a_phone_screen_may_send() {
    use kwnt::pocket::made::{
        lint::{lint, Surface},
        GUEST_ACTIONS, HOST_ACTIONS,
    };
    assert!(GUEST_ACTIONS.contains(&"undo_paid") && HOST_ACTIONS.contains(&"undo_paid"));
    // J3: a made phone screen may call kwant.act('undo_paid', ...); the big screen still can't
    let js = "kwant.act('undo_paid', { payment_id: id });";
    assert!(!lint(Surface::Phone, "", "", js).refusals.iter().any(|f| f.rule == "J3"), "phone");
    assert!(lint(Surface::Screen, "", "", js).refusals.iter().any(|f| f.rule == "J3"), "screen");
}

/// `pocket_apps` and `pocket_make` on; the dry run drives the pocket directly, so no listener.
async fn app_state() -> (AppState, tempfile::TempDir) {
    let tmp = tempfile::tempdir().unwrap();
    let data = tmp.path().join("data");
    let db = Database::init(&data).await.unwrap();
    let config = Config { data_dir: data.clone(), pocket_port: Some(0), browser_cdp_url: Some("http://127.0.0.1:9".into()), ..Config::default() };
    let state = AppState::new(config.clone(), db, ToolRunner::new(data.join("workspace")), PermissionBroker::new(), LayaRouter::new(config.laya_url.clone()));
    state.db.set_setting(pocket::SETTING, "on").await.unwrap();
    state.db.set_setting(pocket::MAKE_SETTING, "on").await.unwrap();
    (state, tmp)
}

#[tokio::test]
async fn the_dry_run_of_a_money_app_marks_a_line_paid_and_undoes_it() {
    let (state, _tmp) = app_state().await;
    let done = dry_run::run(&state, &made_spec()).await.expect("the dry run passes");
    for a in ["join", "split_add", "settle", "undo_paid", "adjust"] {
        assert!(done.iter().any(|d| d == a), "{a} in {done:?}");
    }
    // A JPY app too (no cents: the odd guest sends "1235")
    let mut spec = made_spec();
    spec["collections"]["costs"]["fields"]["amount"]["currency"] = json!("JPY");
    let done = dry_run::run(&state, &spec).await.expect("the JPY dry run passes");
    assert!(done.iter().any(|d| d == "undo_paid"), "{done:?}");
}

// ---- money-split-add-client-id (autonomy/money-split-add-client-id/brief.md, pa12/money qa.md MN19) ----
// `split_add` takes an optional `client_id`, as the Split kit's add_cost: the same cost sent again by
// the same person (a phone that slept mid-send, a double tap) is a no-op, not a second cost.

fn costs(state: &Value) -> &Vec<Value> {
    state["rows"]["costs"].as_array().unwrap()
}

#[test]
fn a_resent_split_add_with_the_same_client_id_is_not_duplicated() {
    let (spec, mut state, ps) = made_app();
    let body = json!({ "client_id": "c1", "amount": "10.00", "split": ids("p", &["1", "2"]) });
    assert_eq!(made_act(&spec, &ps, &mut state, &guest("p1"), "split_add", body.clone()), Ok(()), "first send");
    let first = costs(&state)[0].clone();
    assert_eq!(made_act(&spec, &ps, &mut state, &guest("p1"), "split_add", body), Ok(()), "the resend is a no-op, not a second cost");
    assert_eq!(costs(&state).len(), 1, "a resent client_id must not duplicate the cost");
    assert_eq!(costs(&state)[0], first, "the resend leaves the first row as it was");
    assert_eq!(first["client_id"], "c1", "the row keeps its client_id");
    // Balances: Ana owes Oleks €5, once
    let lines = made_view(&spec, &ps, &state, &Viewer::Host)["money"]["settle"].clone();
    assert_eq!(numbered(&lines), vec![("2".to_string(), "1".to_string(), 500)]);

    // A cost without a client_id stores none, and two of them are two costs, as before
    let plain = json!({ "amount": "4", "split": ["p1"] });
    assert_eq!(made_act(&spec, &ps, &mut state, &guest("p1"), "split_add", plain.clone()), Ok(()));
    assert_eq!(made_act(&spec, &ps, &mut state, &guest("p1"), "split_add", plain), Ok(()));
    assert_eq!(costs(&state).len(), 3);
    assert!(costs(&state)[1].get("client_id").is_none(), "no client_id key on a row sent without one: {}", costs(&state)[1]);
    // client_id: null is the same as leaving it out
    assert_eq!(made_act(&spec, &ps, &mut state, &guest("p1"), "split_add", json!({ "client_id": null, "amount": "4", "split": ["p1"] })), Ok(()));
    assert_eq!(costs(&state).len(), 4);
    assert!(costs(&state)[3].get("client_id").is_none());
    // A new client_id from the same guest is a new cost
    assert_eq!(made_act(&spec, &ps, &mut state, &guest("p1"), "split_add", json!({ "client_id": "c2", "amount": "4", "split": ["p1"] })), Ok(()));
    assert_eq!(costs(&state).len(), 5);
}

#[test]
fn the_same_client_id_from_someone_else_is_their_own_cost() {
    let (spec, mut state, ps) = made_app();
    let body = json!({ "client_id": "c1", "amount": "10", "split": ["p1", "p2"] });
    assert_eq!(made_act(&spec, &ps, &mut state, &guest("p1"), "split_add", body.clone()), Ok(()));
    assert_eq!(made_act(&spec, &ps, &mut state, &guest("p2"), "split_add", body.clone()), Ok(()));
    assert_eq!(made_act(&spec, &ps, &mut state, &Viewer::Host, "split_add", json!({ "client_id": "c1", "amount": "10", "paid_by": "p3", "split": ["p1", "p3"] })), Ok(()));
    let owners: Vec<&str> = costs(&state).iter().map(|r| r["owner"].as_str().unwrap()).collect();
    assert_eq!(owners.len(), 3, "dedup is per person, like the Split kit: {owners:?}");
    assert_eq!(owners[..2], ["p1", "p2"]);
    // Each one's own resend is still a no-op
    assert_eq!(made_act(&spec, &ps, &mut state, &guest("p2"), "split_add", body), Ok(()));
    assert_eq!(made_act(&spec, &ps, &mut state, &Viewer::Host, "split_add", json!({ "client_id": "c1", "amount": "10", "paid_by": "p3", "split": ["p1", "p3"] })), Ok(()));
    assert_eq!(costs(&state).len(), 3);
}

#[test]
fn a_resend_is_not_refused_as_full_when_other_costs_came_in_between() {
    use kwnt::pocket::split::MAX_COSTS;
    let (spec, mut state, ps) = made_app();
    let body = json!({ "client_id": "c1", "amount": "10", "split": ["p1", "p2"] });
    assert_eq!(made_act(&spec, &ps, &mut state, &guest("p1"), "split_add", body.clone()), Ok(()));
    // Ana's other costs fill the app up to MAX_COSTS
    let at = costs(&state)[0]["at"].clone();
    let list = state["rows"]["costs"].as_array_mut().unwrap();
    for i in 1..MAX_COSTS {
        list.push(json!({ "id": format!("fill{i}"), "owner": "p2", "values": { "amount": 1, "paid_by": ["p2"], "split": ["p2"] }, "at": at.clone() }));
    }
    assert_eq!(costs(&state).len(), MAX_COSTS);
    // A new cost is refused as before, but Oleks's resend is still the same cost, already there
    let r = made_act(&spec, &ps, &mut state, &guest("p1"), "split_add", json!({ "client_id": "c2", "amount": "10", "split": ["p1"] }));
    assert!(matches!(r, Err(KitError::NotNow(_))), "{r:?}");
    assert_eq!(made_act(&spec, &ps, &mut state, &guest("p1"), "split_add", body), Ok(()), "a resend is never refused as full");
    assert_eq!(costs(&state).len(), MAX_COSTS);
}

#[test]
fn a_client_id_is_1_to_40_characters() {
    let (spec, mut state, ps) = made_app();
    for cid in [json!("x".repeat(41)), json!(""), json!(7), json!(true), json!(["c1"])] {
        let r = made_act(&spec, &ps, &mut state, &guest("p1"), "split_add", json!({ "client_id": cid.clone(), "amount": "10", "split": ["p1"] }));
        assert_eq!(bad(r), "client_id is 1 to 40 characters.", "client_id {cid}");
    }
    assert!(state["rows"]["costs"].as_array().is_none_or(|l| l.is_empty()), "nothing stored for a bad client_id");
    // 40 characters, counted as characters, not bytes
    assert_eq!(made_act(&spec, &ps, &mut state, &guest("p1"), "split_add", json!({ "client_id": "é".repeat(40), "amount": "10", "split": ["p1"] })), Ok(()));
    assert_eq!(costs(&state).len(), 1);
}

#[test]
fn editing_a_cost_by_id_works_as_before_with_or_without_a_client_id() {
    let (spec, mut state, ps) = made_app();
    assert_eq!(made_act(&spec, &ps, &mut state, &guest("p2"), "split_add", json!({ "client_id": "c1", "amount": "31.80", "split": ["p2", "p3"] })), Ok(()));
    let id = costs(&state)[0]["id"].as_str().unwrap().to_string();
    // An edit with the same client_id is an edit, not a resend
    assert_eq!(made_act(&spec, &ps, &mut state, &guest("p2"), "split_add", json!({ "id": id, "client_id": "c1", "amount": "32", "split": ["p2", "p3"] })), Ok(()));
    assert_eq!(costs(&state).len(), 1);
    assert_eq!(costs(&state)[0]["values"]["amount"], 3200);
    // Without one, too; the row keeps its client_id, so a later resend of the add is still a no-op
    assert_eq!(made_act(&spec, &ps, &mut state, &Viewer::Host, "split_add", json!({ "id": id, "amount": 3300, "paid_by": "p2", "split": ["p2", "p3"] })), Ok(()));
    assert_eq!(costs(&state)[0]["values"]["amount"], 3300);
    assert_eq!(costs(&state)[0]["client_id"], "c1");
    assert_eq!(costs(&state)[0]["owner"], "p2", "the owner stays");
    assert_eq!(made_act(&spec, &ps, &mut state, &guest("p2"), "split_add", json!({ "client_id": "c1", "amount": "31.80", "split": ["p2", "p3"] })), Ok(()));
    assert_eq!(costs(&state).len(), 1);
    assert_eq!(costs(&state)[0]["values"]["amount"], 3300, "the resend doesn't undo the edit");
    // Someone else's id is still the same answer as one that doesn't exist
    let nosy = bad(made_act(&spec, &ps, &mut state, &guest("p3"), "split_add", json!({ "id": id, "client_id": "c1", "amount": 1, "split": ["p3"] })));
    assert_eq!(nosy, "id: you have no cost with that id.");
    assert_eq!(costs(&state).len(), 1);
}
