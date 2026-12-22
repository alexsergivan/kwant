//! kwant Life S6 (autonomy/kwant-life/spec.md §3.3, §11 row S6, Lin review R5b): the
//! `life-playbook/1` checker. A playbook can't send, pay or buy, an outward step must be "ask",
//! `bot.task` is refused in v1, and the four built-ins are valid. Each §3.3 rule has one failing
//! spec with its exact sentence.

use kwnt::life::playbook::{self, builtin, builtins, validate, validate_str, Kind, Mode, Problem, Verb, BUILTIN_SOURCES};
use serde_json::{json, Value};

/// A small valid playbook to break one rule at a time.
fn base() -> Value {
    json!({
        "format": "life-playbook/1",
        "kind": "trip",
        "version": 1,
        "title": "{dest.city}, {dates}",
        "notice": { "lead_days": 45, "ready_by_days": 10, "requires": ["dest.city", "start"] },
        "steps": [
            { "key": "flights", "mode": "auto", "do": "facts.show", "uses": ["flight.*"] },
            { "key": "check",   "mode": "auto", "do": "facts.check", "fact": "me.passport_valid_until", "rule": "valid_6_months_after_end" },
            { "key": "ooo",     "mode": "ask",  "do": "draft.text", "template": "out_of_office" },
            { "key": "split",   "mode": "ask",  "do": "pocket.create", "kit": "split", "if": "people_count >= 2" }
        ],
        "card": { "icon": "✈️", "lines": ["flights", "ooo", "split"] }
    })
}

fn messages(v: &Value) -> Vec<String> {
    match validate(v) {
        Ok(_) => Vec::new(),
        Err(problems) => problems.into_iter().map(|p| p.message).collect(),
    }
}

/// Exactly this one problem.
fn only(v: &Value, want: &str) {
    assert_eq!(messages(v), vec![want.to_string()], "spec: {v}");
}

fn step(v: &mut Value, i: usize) -> &mut Value {
    &mut v["steps"][i]
}

#[test]
fn the_base_spec_is_valid() {
    let p = validate(&base()).expect("base is valid");
    assert_eq!(p.kind, Kind::Trip);
    assert_eq!(p.steps.len(), 4);
}

// ---- the three refusals of §11 row S6 ----

#[test]
fn email_send_is_an_ask_step_only() {
    // G1n (onboarding spec §5.7): a send step, as ask, with where it goes
    let mut v = base();
    step(&mut v, 2)["do"] = json!("email.send");
    step(&mut v, 2)["to"] = json!("person.email");
    step(&mut v, 2)["template"] = json!("card_message");
    assert!(validate(&v).is_ok(), "{:?}", validate(&v).err());
    // never auto, with the error pointing at the step
    step(&mut v, 2)["mode"] = json!("auto");
    let errs = validate(&v).unwrap_err();
    assert_eq!(errs.len(), 1);
    assert_eq!(errs[0].step.as_deref(), Some("ooo"));
    assert_eq!(errs[0].to_string(), "1. step \"ooo\": \"email.send\" only goes out after the person taps Send, so it must be \"ask\"");
}

#[test]
fn no_verb_sends_pays_books_or_buys() {
    for verb in ["mail.send", "send", "payment.pay", "pay", "flight.book", "book", "shop.buy", "order.place", "gift.purchase", "bank.transfer", "Email.Send"] {
        let mut v = base();
        step(&mut v, 2)["do"] = json!(verb);
        step(&mut v, 2).as_object_mut().unwrap().remove("template");
        only(&v, &format!("step \"ooo\": \"{verb}\" is not a kwant Life step"));
    }
}

#[test]
fn pocket_create_in_auto_reaches_other_people() {
    let mut v = base();
    step(&mut v, 3)["mode"] = json!("auto");
    only(&v, "step \"split\" reaches other people, so it must be \"ask\"");
}

#[test]
fn calendar_and_reminders_must_be_ask() {
    let mut v = base();
    v["steps"].as_array_mut().unwrap().push(json!({ "key": "cal", "mode": "auto", "do": "calendar.add" }));
    only(&v, "step \"cal\": \"calendar.add\" only runs after the person's yes, so it must be \"ask\"");
    let mut v = base();
    v["steps"].as_array_mut().unwrap().push(json!({ "key": "remind", "mode": "auto", "do": "reminder.arm", "at": ["start"] }));
    only(&v, "step \"remind\": \"reminder.arm\" only runs after the person's yes, so it must be \"ask\"");
}

#[test]
fn bot_task_comes_in_a_later_kwant() {
    // Lin review R5b.2: refused everywhere, even as "ask" with a valid check
    for mode in ["ask", "auto"] {
        let mut v = base();
        v["steps"].as_array_mut().unwrap().push(json!({ "key": "quotes", "mode": mode, "do": "bot.task", "check": "person" }));
        let errs = validate(&v).unwrap_err();
        assert_eq!(errs.iter().map(|p| p.message.as_str()).collect::<Vec<_>>(), vec!["step \"quotes\": \"bot.task\" comes in a later kwant"], "mode {mode}");
        assert_eq!(errs[0].step.as_deref(), Some("quotes"));
    }
}

#[test]
fn all_four_builtins_are_valid() {
    assert_eq!(BUILTIN_SOURCES.len(), 4);
    for (name, src) in BUILTIN_SOURCES {
        let p = validate_str(src).unwrap_or_else(|e| panic!("{name}: {}", e.iter().map(Problem::to_string).collect::<Vec<_>>().join(" ")));
        assert_eq!(p.kind.as_str(), name);
        // nothing outward runs before the yes, nothing spends, and at most one step sends
        for s in p.auto_steps() {
            assert!(!s.verb.outward(), "{name}: {} is outward but auto", s.key);
        }
        let a = p.after_yes(&[]);
        assert!(a.sends <= 1, "{name}: at most one send step");
        assert_eq!(a.spends, 0, "{name}");
    }
    assert_eq!(builtins().len(), 4);
    for k in [Kind::Trip, Kind::BirthdayMine, Kind::BirthdayTheirs, Kind::Appointment] {
        assert!(builtin(k).is_some(), "{k:?}");
    }
}

#[test]
fn the_trip_builtin_matches_the_spec_table() {
    let trip = builtin(Kind::Trip).unwrap();
    assert_eq!((trip.notice.lead_days, trip.notice.ready_by_days), (45, 10));
    let asks: Vec<&str> = trip.ask_steps().map(|s| s.verb.name()).collect();
    assert_eq!(asks, vec!["draft.text", "pocket.create", "calendar.invite", "calendar.add", "reminder.arm"]);
    assert!(matches!(&trip.step("split").unwrap().verb, Verb::PocketCreate { kit } if kit == "split"));
    assert_eq!(trip.step("ooo").unwrap().mode, Mode::Ask);
    let a = trip.after_yes(&["split"]);
    assert_eq!((a.calendar, a.reminders, a.pockets, a.drafts), (1, 2, 0, 1));
    let appt = builtin(Kind::Appointment).unwrap();
    assert_eq!(appt.notice.lead_days, 1);
    assert!(matches!(&appt.step("parking").unwrap().verb, Verb::DataNearby { what, .. } if what == "parking"));
}

// ---- one failing spec per §3.3 rule ----

#[test]
fn rule1_format_keys_and_size() {
    let mut v = base();
    v["format"] = json!("life-playbook/2");
    only(&v, "The playbook needs \"format\": \"life-playbook/1\".");
    let mut v = base();
    v["script"] = json!("x");
    only(&v, "The playbook has a key \"script\" that life-playbook/1 doesn't know. Known keys: format, kind, version, title, notice, steps, card.");
    let mut v = base();
    v["title"] = json!("x".repeat(40 * 1024));
    only(&v, "The playbook is bigger than 32 KB.");
    assert_eq!(validate(&json!([1])).unwrap_err()[0].message, "The playbook must be a JSON object.");
}

#[test]
fn rule2_kind_and_version() {
    let mut v = base();
    v["kind"] = json!("payday");
    only(&v, "\"kind\" \"payday\" is not a kwant Life kind. Kinds: trip, birthday_mine, birthday_theirs, appointment, renewal, return_by, parked.");
    let mut v = base();
    v["version"] = json!(0);
    only(&v, "\"version\" must be a whole number, 1 or more.");
}

#[test]
fn rule3_notice() {
    let mut v = base();
    v["notice"]["lead_days"] = json!(181);
    only(&v, "\"notice.lead_days\" must be a whole number from 0 to 180.");
    let mut v = base();
    v["notice"]["ready_by_days"] = json!(46);
    only(&v, "\"notice.ready_by_days\" must be a whole number no bigger than \"lead_days\".");
    let mut v = base();
    v["notice"]["requires"] = json!(["dest.city", "me.iban"]);
    only(&v, "\"notice.requires\" names \"me.iban\", which is not a kwant Life fact.");
}

#[test]
fn rule4_step_count_and_keys() {
    let mut v = base();
    v["steps"] = json!([]);
    v["card"]["lines"] = json!(["flights"]);
    assert!(messages(&v).contains(&"\"steps\" must be a list of 1 to 20 steps.".to_string()));
    let mut v = base();
    let many: Vec<Value> = (0..21).map(|i| json!({ "key": format!("s{}", "x".repeat(i % 5 + 1)), "mode": "auto", "do": "facts.show", "uses": ["start"] })).collect();
    v["steps"] = json!(many);
    assert!(messages(&v).contains(&"\"steps\" must be a list of 1 to 20 steps.".to_string()));
    let mut v = base();
    step(&mut v, 1)["key"] = json!("flights");
    only(&v, "step \"flights\" is there twice: each step key is used once.");
    let mut v = base();
    step(&mut v, 1)["key"] = json!("Check-1");
    only(&v, "step 2 has \"Check-1\": a step \"key\" is 1 to 24 lowercase letters or _.");
}

#[test]
fn rule5_hidden_sends_and_spends_are_refused() {
    let mut v = base();
    v["card"]["sends"] = json!(true);
    assert!(messages(&v).contains(&"\"sends\": true is refused (at card.sends): a kwant Life playbook never sends or spends.".to_string()));
    let mut v = base();
    v["notice"]["spends"] = json!(true);
    assert!(messages(&v).contains(&"\"spends\": true is refused (at notice.spends): a kwant Life playbook never sends or spends.".to_string()));
}

#[test]
fn a_playbook_cant_mark_anything_critical() {
    let mut v = base();
    step(&mut v, 0)["critical"] = json!(true);
    assert!(messages(&v).contains(&"\"critical\" is refused (at steps[0].critical): only kwant itself decides what is urgent.".to_string()));
}

#[test]
fn rule6_unknown_settings_are_refused() {
    let mut v = base();
    step(&mut v, 3)["to"] = json!("anna@example.com");
    only(&v, "step \"split\": \"to\" is not a setting of \"pocket.create\". It takes: key, mode, do, uses, when, if, kit.");
    let mut v = base();
    step(&mut v, 3)["kit"] = json!("quiz");
    only(&v, "step \"split\": \"pocket.create\" needs \"kit\": one of wishlist, gather, split.");
}

#[test]
fn rule7_title_placeholders_and_html() {
    let mut v = base();
    v["title"] = json!("Trip to {dest.city} for {me.iban}");
    only(&v, "\"title\" uses {me.iban}, which is not a kwant Life fact.");
    let mut v = base();
    v["title"] = json!("<b>{dest.city}</b>");
    only(&v, "\"title\" is plain text: no HTML and no control characters.");
    let mut v = base();
    v["title"] = json!("x".repeat(141));
    only(&v, "\"title\" is at most 140 characters.");
}

#[test]
fn rule8_the_condition_grammar_has_no_eval() {
    let mut v = base();
    step(&mut v, 3)["if"] = json!("people_count >= 2 || true");
    only(&v, "step \"split\": \"if\" must be \"<fact> exists\", \"<fact> >= <n>\" or \"<check step> flagged\".");
    let mut v = base();
    step(&mut v, 3)["if"] = json!("std::process::exit(1) >= 2");
    only(&v, "step \"split\": \"if\" names \"std::process::exit(1)\", which is not a kwant Life fact.");
    let mut v = base();
    step(&mut v, 3)["if"] = json!("flights flagged");
    only(&v, "step \"split\": \"if\" can only say \"flagged\" of an earlier facts.check step, and \"flights\" isn't one.");
    let mut v = base();
    step(&mut v, 3)["if"] = json!("check flagged");
    assert!(validate(&v).is_ok());
    let mut v = base();
    step(&mut v, 0)["when"] = json!({ "days_before_lte": "14" });
    only(&v, "step \"flights\": \"when.days_before_lte\" must be a whole number from 0 to 365.");
}

#[test]
fn rule9_card_lines_name_real_steps() {
    let mut v = base();
    v["card"]["lines"] = json!(["flights", "pay"]);
    only(&v, "\"card.lines\" names \"pay\", which is not a step of this playbook.");
}

#[test]
fn every_problem_is_numbered() {
    let mut v = base();
    v["kind"] = json!("x");
    v["version"] = json!(-1);
    step(&mut v, 2)["do"] = json!("email.send");
    let errs = validate(&v).unwrap_err();
    assert_eq!(errs.iter().map(|p| p.n).collect::<Vec<_>>(), (1..=errs.len()).collect::<Vec<_>>());
    assert!(errs.len() >= 3);
    assert_eq!(playbook::FORMAT, "life-playbook/1");
}
