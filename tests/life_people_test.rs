//! kwant Life onboarding "Get to know you", slice G1d life-people (onboarding spec §3, §1.2, §4, §10 row G1d).
//!
//! The per-space `life_people` list behind `GET/POST /api/life/people`, `PATCH/DELETE /api/life/people/:id` and
//! `POST /api/life/people/import`: a person with a birthday becomes a birthday Moment through the space's one
//! `people` source, deleting them sends their future Moment `gone`, a .vcf upload keeps only name + birthday,
//! only the person ever types an email, the email check refuses header tricks, the table moves with its space
//! (its `origin_source_id` remapped to the carried source) and Forget my Life data clears it.
//!
//! Round 2 (G1h F1, "nothing lands after a forget"): a people sync or a .vcf import that races Forget my Life
//! data writes nothing. Those two tests stop the write at an exact point through G1d's API
//! (`people::ensure_source`, `Database::life_people_import`, `people::sync_people_with` and its
//! `AfterBirthday` seam); every other test goes through the HTTP routes and plain SQL reads. Every wait in
//! them is bounded by [`within`], so a hang names what it waited for.

mod common;

use axum::{
    body::{to_bytes, Body},
    http::{Request, StatusCode},
};
use chrono::{Datelike, Duration, NaiveDate, Utc};
use common::*;
use kwnt::db::life::source_gone;
use kwnt::db::life_people::ImportedPerson;
use kwnt::db::spaces::SpaceId;
use kwnt::life::people::{self, AfterBirthday};
use serde_json::{json, Value};
use std::future::Future;
use std::sync::atomic::{AtomicUsize, Ordering};
use tower::ServiceExt;

const PEOPLE: &str = "/api/life/people";
const IMPORT: &str = "/api/life/people/import";

/// A .vcf with everything a phone exports: only the names and birthdays may stay.
const VCF: &str = "BEGIN:VCARD\r\nVERSION:3.0\r\nUID:ana-1\r\nFN:Ana Novak\r\nBDAY:1985-11-02\r\n\
EMAIL;TYPE=home:ana.private@example.com\r\nTEL;TYPE=cell:+386 40 123 456\r\n\
ADR;TYPE=home:;;Trubarjeva 7;Ljubljana;;1000;Slovenia\r\nNOTE:allergic to nuts\r\nEND:VCARD\r\n\
BEGIN:VCARD\r\nVERSION:3.0\r\nFN:Bo Leap\r\nBDAY:--0229\r\nEMAIL:bo@example.com\r\nEND:VCARD\r\n\
BEGIN:VCARD\r\nVERSION:3.0\r\nFN:Cy Nobirthday\r\nEMAIL:cy@example.com\r\nTEL:+386 1 555 000\r\nEND:VCARD\r\n";

/// Bounds one wait at 60 s; a hang panics with the wait's name instead of stalling the run.
async fn within<T>(what: &str, f: impl Future<Output = T>) -> T {
    tokio::time::timeout(std::time::Duration::from_secs(60), f).await.unwrap_or_else(|_| panic!("timed out after 60 s waiting for: {what}"))
}

async fn raw_pool(env: &Env) -> sqlx::SqlitePool {
    sqlx::SqlitePool::connect(&format!("sqlite://{}", env.tmp.path().join("data").join("kwnt.db").display())).await.unwrap()
}

/// A request with any body and content type (the .vcf upload, the move archive).
async fn send(env: &Env, method: &str, uri: &str, content_type: &str, body: Vec<u8>) -> (StatusCode, Vec<u8>) {
    let req = Request::builder()
        .method(method)
        .uri(uri)
        .header("content-type", content_type)
        .header("authorization", format!("Bearer {}", env.state.api_token.reveal()))
        .body(Body::from(body))
        .unwrap();
    let resp = env.app.clone().oneshot(req).await.unwrap();
    let status = resp.status();
    (status, to_bytes(resp.into_body(), usize::MAX).await.unwrap().to_vec())
}

fn json_of(b: &[u8]) -> Value {
    serde_json::from_slice(b).unwrap_or_else(|_| json!({"raw": String::from_utf8_lossy(b)}))
}

async fn import_vcf(env: &Env, uri: &str, text: &str) -> (StatusCode, Value) {
    let (s, b) = send(env, "POST", uri, "text/vcard", text.as_bytes().to_vec()).await;
    (s, json_of(&b))
}

async fn new_space(env: &Env, name: &str) -> String {
    let (s, v) = call(&env.app, "POST", "/api/spaces", Some(json!({"name": name}))).await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
    v["id"].as_str().unwrap().to_string()
}

async fn add(env: &Env, uri: &str, body: Value) -> Value {
    let (s, v) = call(&env.app, "POST", uri, Some(body.clone())).await;
    assert_eq!(s, StatusCode::CREATED, "POST {uri} {body}: {v}");
    assert!(v["id"].as_str().is_some_and(|id| !id.is_empty()), "a new person has an id: {v}");
    v
}

/// The date `days` from today (UTC, the test kwant's zone) and its `MM-DD`.
fn in_days(days: i64) -> (NaiveDate, String) {
    let d = Utc::now().date_naive() + Duration::days(days);
    (d, d.format("%m-%d").to_string())
}

/// `(id, space_id, name, relation, birthday, email, origin, origin_source_id, origin_ref)` of every row, by name.
type PersonRow = (String, String, String, Option<String>, Option<String>, Option<String>, String, Option<String>, Option<String>);

async fn people_rows(env: &Env, space: &str) -> Vec<PersonRow> {
    sqlx::query_as(
        "SELECT id, space_id, name, relation, birthday, email, origin, origin_source_id, origin_ref \
         FROM life_people WHERE space_id = ? ORDER BY name",
    )
    .bind(space)
    .fetch_all(&raw_pool(env).await)
    .await
    .unwrap()
}

/// The space's `people` sources: `(id, label, enabled)`.
async fn people_sources(env: &Env, space: &str) -> Vec<(String, String, i64)> {
    sqlx::query_as("SELECT id, label, enabled FROM life_sources WHERE space_id = ? AND kind = 'people'")
        .bind(space)
        .fetch_all(&raw_pool(env).await)
        .await
        .unwrap()
}

/// The person's birthday signals: `(strong_key, parsed_by, source_label, moment_id)`.
async fn signals_of(env: &Env, person_id: &str) -> Vec<(String, String, String, Option<String>)> {
    sqlx::query_as("SELECT strong_key, parsed_by, source_label, moment_id FROM life_signals WHERE strong_key LIKE ? ORDER BY created_at")
        .bind(format!("people:{person_id}#%"))
        .fetch_all(&raw_pool(env).await)
        .await
        .unwrap()
}

/// The Moment behind the person's birthday signal: `(id, kind, state, starts_at)`.
async fn moment_of(env: &Env, person_id: &str) -> (String, String, String, String) {
    let sig = signals_of(env, person_id).await;
    let moment_id = sig.last().and_then(|s| s.3.clone()).unwrap_or_else(|| panic!("{person_id} has a birthday signal with a Moment: {sig:?}"));
    sqlx::query_as("SELECT id, kind, state, CAST(starts_at AS TEXT) FROM life_moments WHERE id = ?")
        .bind(&moment_id)
        .fetch_one(&raw_pool(env).await)
        .await
        .unwrap()
}

async fn count(env: &Env, sql: &str) -> i64 {
    sqlx::query_scalar(sql).fetch_one(&raw_pool(env).await).await.unwrap()
}

#[tokio::test]
async fn person_birthday_makes_birthday_moment() {
    let env = setup().await;
    let (day, mmdd) = in_days(10);
    let mom = add(&env, PEOPLE, json!({"name": "Mom", "relation": "Mom", "birthday": mmdd})).await;
    let mom_id = mom["id"].as_str().unwrap().to_string();
    assert_eq!((&mom["name"], &mom["relation"], &mom["birthday"], &mom["origin"]), (&json!("Mom"), &json!("Mom"), &json!(mmdd), &json!("person")), "{mom}");

    let sources = people_sources(&env, "spc_default").await;
    assert_eq!(sources.len(), 1, "the first person makes the space's one people source: {sources:?}");
    assert_eq!(sources[0].1, "Your people");
    let source_id = sources[0].0.clone();

    let sig = signals_of(&env, &mom_id).await;
    assert_eq!(sig.len(), 1, "one birthday signal at once, no tick needed: {sig:?}");
    assert_eq!(sig[0].0, format!("people:{mom_id}#{}", day.year()), "strong key people:<id>#<year>");
    assert_eq!((sig[0].1.as_str(), sig[0].2.as_str()), ("person", "you told me"));
    let (moment_id, kind, state, starts_at) = moment_of(&env, &mom_id).await;
    assert!(kind.starts_with("birthday_"), "a birthday Moment: {kind}");
    assert_eq!(state, "noticed");
    assert!(starts_at.starts_with(&day.format("%Y-%m-%d").to_string()), "on the birthday: {starts_at}");
    let unconfirmed: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM life_facts WHERE moment_id = ? AND confirmed = 0")
        .bind(&moment_id)
        .fetch_one(&raw_pool(&env).await)
        .await
        .unwrap();
    let facts: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM life_facts WHERE moment_id = ?").bind(&moment_id).fetch_one(&raw_pool(&env).await).await.unwrap();
    assert!(facts > 0, "the Moment has facts");
    assert_eq!(unconfirmed, 0, "what the person typed is confirmed, as Tell does");

    // A person with no birthday makes no signal; a second person reuses the source
    let kid = add(&env, PEOPLE, json!({"name": "Kid"})).await;
    assert!(signals_of(&env, kid["id"].as_str().unwrap()).await.is_empty(), "no birthday, no Moment");
    assert_eq!(people_sources(&env, "spc_default").await.len(), 1, "still one people source");

    let (s, v) = call(&env.app, "GET", PEOPLE, None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let names: Vec<&str> = v["people"].as_array().unwrap_or_else(|| panic!("{v}")).iter().filter_map(|p| p["name"].as_str()).collect();
    assert_eq!(names, vec!["Kid", "Mom"], "{v}");

    // An unchanged list writes nothing on a sync
    let (s, v) = call(&env.app, "POST", &format!("/api/life/sources/{source_id}/sync"), None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!((&v["status"], &v["signals"]), (&json!("ok"), &json!(0)), "nothing changed: {v}");

    // A new date moves the same Moment
    let (day2, mmdd2) = in_days(20);
    let (s, v) = call(&env.app, "PATCH", &format!("{PEOPLE}/{mom_id}"), Some(json!({"birthday": mmdd2}))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["birthday"], json!(mmdd2), "{v}");
    let (moment2, _, state2, starts2) = moment_of(&env, &mom_id).await;
    if day2.year() == day.year() {
        assert_eq!(moment2, moment_id, "the same Moment, moved");
        assert_eq!(state2, "noticed");
    }
    assert!(starts2.starts_with(&day2.format("%Y-%m-%d").to_string()), "on the new date: {starts2}");
    let live: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM life_moments m WHERE m.state NOT IN ('gone','never') \
         AND EXISTS (SELECT 1 FROM life_signals s WHERE s.moment_id = m.id AND s.strong_key LIKE ?)",
    )
    .bind(format!("people:{mom_id}#%"))
    .fetch_one(&raw_pool(&env).await)
    .await
    .unwrap();
    assert_eq!(live, 1, "one live birthday Moment for Mom");
}

#[tokio::test]
async fn deleted_person_moment_goes_gone() {
    let env = setup().await;
    let mom = add(&env, PEOPLE, json!({"name": "Mom", "birthday": in_days(5).1})).await;
    let dad = add(&env, PEOPLE, json!({"name": "Dad", "birthday": in_days(6).1})).await;
    let (mom_id, dad_id) = (mom["id"].as_str().unwrap().to_string(), dad["id"].as_str().unwrap().to_string());
    let (mom_moment, _, state, _) = moment_of(&env, &mom_id).await;
    assert_eq!(state, "noticed");

    let (s, v) = call(&env.app, "DELETE", &format!("{PEOPLE}/{mom_id}"), None).await;
    assert_eq!(s, StatusCode::NO_CONTENT, "{v}");
    assert_eq!(people_rows(&env, "spc_default").await.len(), 1, "Mom's row is gone");
    let state: String = sqlx::query_scalar("SELECT state FROM life_moments WHERE id = ?").bind(&mom_moment).fetch_one(&raw_pool(&env).await).await.unwrap();
    assert_eq!(state, "gone", "a forgotten person's future birthday goes gone");
    assert_eq!(moment_of(&env, &dad_id).await.2, "noticed", "Dad's stays");

    // Clearing a birthday withdraws its Moment the same way
    let (dad_moment, _, _, _) = moment_of(&env, &dad_id).await;
    let (s, v) = call(&env.app, "PATCH", &format!("{PEOPLE}/{dad_id}"), Some(json!({"birthday": null}))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["birthday"], Value::Null, "{v}");
    let state: String = sqlx::query_scalar("SELECT state FROM life_moments WHERE id = ?").bind(&dad_moment).fetch_one(&raw_pool(&env).await).await.unwrap();
    assert_eq!(state, "gone", "no birthday, no Moment");

    for (method, body) in [("PATCH", Some(json!({"name": "X"}))), ("DELETE", None)] {
        let (s, v) = call(&env.app, method, &format!("{PEOPLE}/lpp_nobody"), body).await;
        assert_eq!(s, StatusCode::NOT_FOUND, "{method} an unknown person: {v}");
    }
}

#[tokio::test]
async fn vcf_import_keeps_only_name_and_birthday() {
    let env = setup().await;
    let (s, v) = import_vcf(&env, IMPORT, VCF).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!((&v["imported"], &v["skipped"]), (&json!(2), &json!(1)), "only cards with a name and a birthday: {v}");

    let sources = people_sources(&env, "spc_default").await;
    assert_eq!(sources.len(), 1, "{sources:?}");
    let rows = people_rows(&env, "spc_default").await;
    assert_eq!(rows.len(), 2, "{rows:?}");
    let (ana, bo) = (&rows[0], &rows[1]);
    assert_eq!((ana.2.as_str(), ana.4.as_deref()), ("Ana Novak", Some("11-02")), "the year is dropped");
    assert_eq!((bo.2.as_str(), bo.4.as_deref()), ("Bo Leap", Some("02-29")), "a leap-day birthday is kept");
    for r in &rows {
        assert_eq!((r.3.as_deref(), r.5.as_deref(), r.6.as_str()), (None, None, "contacts"), "no relation, no email: {r:?}");
        assert_eq!(r.7.as_deref(), Some(sources[0].0.as_str()), "from the people source: {r:?}");
    }
    assert_eq!(ana.8.as_deref(), Some("ana-1"), "deduped by the card's UID");
    let all = format!("{:?}", rows.iter().map(|r| (&r.2, &r.3, &r.4, &r.5, &r.8)).collect::<Vec<_>>());
    for kept_out in ["1985", "nuts", "+386", "Trubarjeva", "Ljubljana", "example.com", "Cy Nobirthday"] {
        assert!(!all.contains(kept_out), "{kept_out} is not stored: {all}");
    }

    // The same file again changes nothing
    let (s, v) = import_vcf(&env, IMPORT, VCF).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(people_rows(&env, "spc_default").await.len(), 2, "re-import upserts");

    // Only a contacts file, and not a huge one
    let (s, b) = send(&env, "POST", IMPORT, "application/json", br#"{"name":"x"}"#.to_vec()).await;
    assert_eq!(s, StatusCode::UNSUPPORTED_MEDIA_TYPE, "{}", String::from_utf8_lossy(&b));
    let big = format!("{VCF}NOTE:{}", "x".repeat(2 * 1024 * 1024 + 1));
    let (s, _) = import_vcf(&env, IMPORT, &big).await;
    assert_eq!(s, StatusCode::PAYLOAD_TOO_LARGE, "over 2 MB");
    assert_eq!(people_rows(&env, "spc_default").await.len(), 2);
}

/// A .vcf of `with` people who have a birthday, then `without` who have none.
fn vcf_of(with: usize, without: usize) -> String {
    let card = |uid: String, bday: &str| format!("BEGIN:VCARD\r\nVERSION:3.0\r\nUID:{uid}\r\nFN:Person {uid}\r\n{bday}END:VCARD\r\n");
    let mut out: String = (0..with).map(|i| card(format!("b{i}"), "BDAY:--0412\r\n")).collect();
    out.extend((0..without).map(|i| card(format!("n{i}"), "")));
    out
}

/// #2481 F7: most contacts have no birthday, so `skipped` alone can't say "your list is full".
#[tokio::test]
async fn vcf_import_says_how_many_the_full_list_left_out() {
    let counts = |v: &Value| (v["imported"].clone(), v["skipped"].clone(), v["over_cap"].clone());

    let env = setup().await;
    let (s, v) = import_vcf(&env, IMPORT, &vcf_of(0, 3)).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(counts(&v), (json!(0), json!(3), json!(0)), "no birthday is not a full list");

    // An empty list: the file alone goes past 200
    let (s, v) = import_vcf(&env, IMPORT, &vcf_of(205, 3)).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(counts(&v), (json!(200), json!(8), json!(5)), "5 of the 8 are left out for the cap");

    let env = setup().await;
    let (s, v) = import_vcf(&env, IMPORT, &vcf_of(4, 3)).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(counts(&v), (json!(4), json!(3), json!(0)), "room for everyone with a birthday");

    let env = setup().await;
    let (s, v) = import_vcf(&env, IMPORT, &vcf_of(250, 0)).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(counts(&v), (json!(200), json!(50), json!(50)), "250 birthdays on an empty list");

    // 198 on the list, then 5 new people
    let env = setup().await;
    let (s, v) = import_vcf(&env, IMPORT, &vcf_of(198, 0)).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let (s, v) = import_vcf(&env, IMPORT, &vcf_of(5, 0).replace("UID:b", "UID:new")).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(counts(&v), (json!(2), json!(3), json!(3)), "2 fit, 3 don't");

    // Two people already on the list: the file goes past 200, and the list fills up before the file's 200 are in
    let env = setup().await;
    for name in ["Mom", "Dad"] {
        add(&env, PEOPLE, json!({"name": name})).await;
    }
    let file = format!("{}{}", vcf_of(205, 3), vcf_of(1, 0));
    for round in ["first", "again"] {
        let (s, v) = import_vcf(&env, IMPORT, &file).await;
        assert_eq!(s, StatusCode::OK, "{round}: {v}");
        assert_eq!(counts(&v), (json!(198), json!(11), json!(7)), "{round}: 7 over the cap, 3 with no birthday, 1 duplicate");
    }
    assert_eq!(people_rows(&env, "spc_default").await.len(), 200);
}

/// Someone already listed isn't "left out", even past the 200th person of a bigger file.
#[tokio::test]
async fn vcf_import_updates_a_listed_person_past_the_files_200th() {
    let env = setup().await;
    let small = vcf_of(1, 0).replace("b0", "b202");
    let (s, v) = import_vcf(&env, IMPORT, &small).await;
    assert_eq!((s, &v["imported"]), (StatusCode::OK, &json!(1)), "{v}");

    // The 203rd of 205, with another birthday now
    let big = vcf_of(205, 0).replace("FN:Person b202\r\nBDAY:--0412", "FN:Person b202\r\nBDAY:--0506");
    assert!(big.contains("BDAY:--0506"), "the birthday changed in the file");
    let (s, v) = import_vcf(&env, IMPORT, &big).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!((&v["imported"], &v["skipped"], &v["over_cap"]), (&json!(200), &json!(5), &json!(5)), "199 new and the one listed; 5 new over the cap");
    let rows = people_rows(&env, "spc_default").await;
    assert_eq!(rows.len(), 200);
    let listed: Vec<_> = rows.iter().filter(|r| r.8.as_deref() == Some("b202")).collect();
    assert_eq!(listed.len(), 1, "{listed:?}");
    assert_eq!(listed[0].4.as_deref(), Some("05-06"), "their new birthday is saved");
}

#[tokio::test]
async fn import_never_fills_email() {
    let env = setup().await;
    let (s, v) = import_vcf(&env, IMPORT, VCF).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    for r in people_rows(&env, "spc_default").await {
        assert_eq!(r.5, None, "an import never fills email: {r:?}");
    }
    for (table, col) in [("life_people", "COALESCE(email,'') || name"), ("life_signals", "fields"), ("life_facts", "value || quote")] {
        let n = count(&env, &format!("SELECT COUNT(*) FROM {table} WHERE {col} LIKE '%example.com%'")).await;
        assert_eq!(n, 0, "no address from the file in {table}");
    }

    // The person types one; a later import with another address keeps it
    let ana = people_rows(&env, "spc_default").await.into_iter().find(|r| r.2 == "Ana Novak").unwrap();
    let (s, v) = call(&env.app, "PATCH", &format!("{PEOPLE}/{}", ana.0), Some(json!({"email": "ana@typed.si"}))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["email"], json!("ana@typed.si"));
    let changed = VCF.replace("ana.private@example.com", "ana.new@example.com");
    let (s, v) = import_vcf(&env, IMPORT, &changed).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let ana = people_rows(&env, "spc_default").await.into_iter().find(|r| r.2 == "Ana Novak").unwrap();
    assert_eq!(ana.5.as_deref(), Some("ana@typed.si"), "the typed address stays");
}

#[tokio::test]
async fn email_check_refuses_newlines_and_lists() {
    let env = setup().await;
    let long = format!("{}@example.com", "a".repeat(250));
    for bad in [
        "mom@example.com\nBcc: x@evil.test",
        "mom@example.com\r\nBcc: x@evil.test",
        "mom@example.com,x@evil.test",
        "mom@example.com;x@evil.test",
        "Mom <mom@example.com>",
        "mom @example.com",
        "@example.com",
        "mom.example.com",
        "mom@@example.com",
        "mom@a@example.com",
        "mom@",
        long.as_str(),
    ] {
        let (s, v) = call(&env.app, "POST", PEOPLE, Some(json!({"name": "Mom", "email": bad}))).await;
        assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{bad:?}: {v}");
        assert_eq!(v["code"], "bad_email", "{bad:?}: {v}");
    }
    assert!(people_rows(&env, "spc_default").await.is_empty(), "nothing stored");

    let mom = add(&env, PEOPLE, json!({"name": "Mom", "email": "mom@example.com"})).await;
    assert_eq!(mom["email"], json!("mom@example.com"));
    let id = mom["id"].as_str().unwrap();
    let (s, v) = call(&env.app, "PATCH", &format!("{PEOPLE}/{id}"), Some(json!({"email": "mom@example.com\nBcc: x@evil.test"}))).await;
    assert_eq!((s, &v["code"]), (StatusCode::UNPROCESSABLE_ENTITY, &json!("bad_email")), "{v}");
    assert_eq!(people_rows(&env, "spc_default").await[0].5.as_deref(), Some("mom@example.com"), "unchanged");

    // The other checks
    for (body, code) in [
        (json!({"name": "   "}), "bad_name"),
        (json!({"name": "x".repeat(61)}), "bad_name"),
        (json!({"name": "Mom", "relation": "r".repeat(41)}), "bad_relation"),
        (json!({"name": "Mom", "birthday": "02-30"}), "bad_birthday"),
        (json!({"name": "Mom", "birthday": "1985-11-02"}), "bad_birthday"),
        (json!({"name": "Mom", "birthday": "13-01"}), "bad_birthday"),
    ] {
        let (s, v) = call(&env.app, "POST", PEOPLE, Some(body.clone())).await;
        assert_eq!((s, &v["code"]), (StatusCode::UNPROCESSABLE_ENTITY, &json!(code)), "{body}: {v}");
    }
    add(&env, PEOPLE, json!({"name": "Leap", "birthday": "02-29"})).await;

    // The table refuses it even past the route
    let pool = raw_pool(&env).await;
    let r = sqlx::query(
        "INSERT INTO life_people (id, space_id, name, email, origin, created_at, updated_at) \
         VALUES ('lpp_raw', 'spc_default', 'Raw', 'a@b.si' || char(10) || 'Bcc: x@evil.test', 'person', datetime('now'), datetime('now'))",
    )
    .execute(&pool)
    .await;
    assert!(r.is_err(), "the DB CHECK refuses a newline in email");
}

#[tokio::test]
async fn move_people_origin_source_remapped() {
    let (mac, server) = (setup().await, setup().await);
    let home = new_space(&mac, "Home").await;
    add(&mac, &format!("{PEOPLE}?space={home}"), json!({"name": "Mom", "birthday": in_days(5).1, "email": "mom@example.com"})).await;
    let (s, v) = import_vcf(&mac, &format!("{IMPORT}?space={home}"), VCF).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert!(people_rows(&mac, "spc_default").await.is_empty(), "nothing lands in the default space");
    let old_source = people_sources(&mac, &home).await[0].0.clone();

    let (s, bytes) = send(&mac, "GET", &format!("/api/spaces/{home}/move/archive"), "application/json", vec![]).await;
    assert_eq!(s, StatusCode::OK, "archive: {}", String::from_utf8_lossy(&bytes));
    let (s, b) = send(&server, "POST", "/api/spaces/move/import", "application/zip", bytes).await;
    let got = json_of(&b);
    assert_eq!(s, StatusCode::CREATED, "import: {got}");
    let new_space = got["space_id"].as_str().unwrap().to_string();

    let sources = people_sources(&server, &new_space).await;
    assert_eq!(sources.len(), 1, "the people source moves: {sources:?}");
    let (new_source, _, enabled) = sources[0].clone();
    assert_eq!(enabled, 1, "People has no account: it arrives on");
    let rows = people_rows(&server, &new_space).await;
    assert_eq!(rows.len(), 3, "every person arrives: {rows:?}");
    for r in &rows {
        match r.6.as_str() {
            "person" => {
                assert_eq!(r.7, None, "a typed person has no origin source");
                assert_eq!((r.2.as_str(), r.5.as_deref()), ("Mom", Some("mom@example.com")), "{r:?}");
            }
            _ => {
                assert_eq!(r.7.as_deref(), Some(new_source.as_str()), "origin_source_id points at the carried source: {r:?}");
                assert_ne!(r.7.as_deref(), Some(old_source.as_str()));
            }
        }
    }
}

#[tokio::test]
async fn forget_clears_life_people() {
    let env = setup().await;
    let work = new_space(&env, "Work").await;
    for space in ["spc_default", work.as_str()] {
        add(&env, &format!("{PEOPLE}?space={space}"), json!({"name": "Mom", "birthday": in_days(5).1, "email": "mom@example.com"})).await;
    }
    let (s, v) = call(&env.app, "DELETE", "/api/spaces/spc_default/life/data", None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["forgot"]["people"], json!(1), "Forget counts the people it deleted: {v}");
    assert!(people_rows(&env, "spc_default").await.is_empty(), "Forget my Life data deletes life_people");
    assert_eq!(people_rows(&env, &work).await.len(), 1, "the other space keeps its own");
}

/// Zero rows for `space` in every `life_*` table that has a `space_id` (G1h's check).
async fn assert_no_life_rows(env: &Env, space: &str) {
    let pool = raw_pool(env).await;
    let tables: Vec<String> = sqlx::query_scalar("SELECT name FROM sqlite_master WHERE type = 'table' AND name LIKE 'life\\_%' ESCAPE '\\'")
        .fetch_all(&pool)
        .await
        .unwrap();
    assert!(tables.iter().any(|t| t == "life_people"), "{tables:?}");
    assert!(tables.len() >= 10, "{tables:?}");
    for t in &tables {
        let cols: Vec<String> = sqlx::query_scalar(&format!("SELECT name FROM pragma_table_info('{t}')")).fetch_all(&pool).await.unwrap();
        if !cols.iter().any(|c| c == "space_id") {
            continue;
        }
        let n: i64 = sqlx::query_scalar(&format!("SELECT COUNT(*) FROM {t} WHERE space_id = ?")).bind(space).fetch_one(&pool).await.unwrap();
        assert_eq!(n, 0, "{t} still has rows for the forgotten space");
    }
}

async fn forget(env: &Env) {
    let (s, v) = within("Forget my Life data", call(&env.app, "DELETE", "/api/spaces/spc_default/life/data", None)).await;
    assert_eq!(s, StatusCode::OK, "{v}");
}

#[tokio::test]
async fn forget_between_ensure_source_and_import_keeps_nothing() {
    let env = setup().await;
    let space = SpaceId::new("spc_default");
    let source = within("ensure_source", people::ensure_source(&env.state, &space)).await.expect("the people source is made");
    // Forget lands after the route made the source and before the import's transaction
    forget(&env).await;
    let found = vec![
        ImportedPerson { name: "Ana Novak".into(), birthday: in_days(5).1, origin_ref: "ana-1".into() },
        ImportedPerson { name: "Bo Leap".into(), birthday: "02-29".into(), origin_ref: "name:bo leap".into() },
    ];
    let res = within("life_people_import", env.state.db.life_people_import("spc_default", &source.id, &found)).await;
    match res {
        Err(e) => assert!(source_gone(&e), "the import answers source gone: {e}"),
        Ok(n) => panic!("the import wrote {n:?} into a forgotten space"),
    }
    assert!(people_rows(&env, "spc_default").await.is_empty(), "no imported name or birthday is kept");
    assert_no_life_rows(&env, "spc_default").await;
}

/// Forgets once, right after the people sync wrote its `at`-th birthday.
struct ForgetAfter<'a> {
    env: &'a Env,
    at: usize,
    fired: AtomicUsize,
}

#[async_trait::async_trait]
impl AfterBirthday for ForgetAfter<'_> {
    async fn after(&self, written: usize) {
        if written == self.at && self.fired.fetch_add(1, Ordering::SeqCst) == 0 {
            forget(self.env).await;
        }
    }
}

#[tokio::test]
async fn forget_mid_people_sync_leaves_nothing() {
    let env = setup().await;
    let space = SpaceId::new("spc_default");
    for (name, days) in [("Ana", 5), ("Bo", 9), ("Cy", 13)] {
        add(&env, PEOPLE, json!({"name": name, "birthday": in_days(days).1})).await;
    }
    assert_eq!(count(&env, "SELECT COUNT(*) FROM life_moments WHERE space_id = 'spc_default'").await, 3, "each birthday made a Moment");
    // The tick read the source before Forget: a snapshot that is due to write every birthday again
    let mut row = within("the people source", env.state.db.life_source_of_kind("spc_default", "people"))
        .await
        .unwrap()
        .expect("the first add made the people source");
    row.etag = None;
    let pause = ForgetAfter { env: &env, at: 1, fired: AtomicUsize::new(0) };
    let res = within("sync_people_with", people::sync_people_with(&env.state, &space, &row, &pause)).await;
    assert_eq!(pause.fired.load(Ordering::SeqCst), 1, "Forget ran mid-sync, after the first birthday");
    match res {
        Err(e) => assert!(source_gone(&e), "the sync ends with source gone: {e}"),
        Ok(n) => panic!("the sync went on after Forget: {n:?}"),
    }
    assert_no_life_rows(&env, "spc_default").await;
    assert_eq!(count(&env, "SELECT COUNT(*) FROM life_signals WHERE strong_key LIKE 'people:%'").await, 0, "no birthday signal came back");
}
