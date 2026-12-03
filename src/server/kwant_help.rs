//! The `kwant_help` tool (kwant-help, kg2): any bot asks the built-in kwant manual
//! ([`crate::kwant_manual`]) a "how do I… / can kwant…" question and gets the answer, the real UI
//! path, the source page and this kwant's live state, or `found: false` with the line to say
//! instead of a guess (design.md A.7). Read-only: it reads the manual in the binary, the pocket
//! setting and the names of the space's AI accounts, never a key, an email or an account id.

use super::AppState;
use crate::kwant_manual::{self as manual, Answer, Entry, Screen};
use serde_json::{json, Value};

pub const TOOL: &str = "kwant_help";
/// The longest question read; the rest is ignored.
const MAX_QUESTION_CHARS: usize = 300;
/// The longest `more_md` a `page` call returns.
pub const MORE_CHARS: usize = 1500;
/// A `page` id: at most this long, of `[a-z0-9._-]`.
const MAX_PAGE_ID: usize = 120;
/// A `screen` id: at most this long, of `[a-z0-9/_-]`.
const MAX_SCREEN_ID: usize = 80;
/// A `screen` path: at most this many labels of at most [`MAX_SCREEN_LABEL`] characters.
const MAX_SCREEN_LABELS: usize = 6;
const MAX_SCREEN_LABEL: usize = 40;

pub fn tool() -> Value {
    json!({
        "name": TOOL,
        "description": format!("kwant's own manual (kwant {v}). Ask it before you answer any \"how do I…\", \"can kwant…\" or \"what's new\" \
            question about kwant itself (settings, pocket apps, accounts, bots, teams, routines, versions). \
            When the person is looking at a screen, pass it as screen {{id, path}}: then \"here\", \"this\" and \"it\" mean that screen. \
            Returns {{found, answer_md, path, source{{title,url,version}}, show_me?, matches, live}}: matches are up to 3 entries, best first, \
            each {{id, title, answer_md, path, source, show_me?}}, and the top-level fields are the first one. \
            Answer only from them and add no steps they don't have. \
            Name the path as the person sees it, joined with › (Settings › All spaces › …), and link source.url. \
            A what's new question returns kind \"versions\": versions [{{version, date, headline, highlights, fixed?}}], newest first; fixed is there when they asked what was fixed: answer from it, not from headline; \
            more counts older versions left out, and source.url lists them all. \
            For more on one entry, call again with page set to its id: you get more_md. \
            Use live (pocket apps and kits on now, the space's AI account names) for what is true on this kwant. \
            show_me is for the app's Show me button: never read its ids out. \
            found: false means no entry clearly answers. If one of maybe plainly answers the question, answer from it and name its page; \
            otherwise say the `say` line word for word (\"I couldn't find “…” in the kwant {v} manual, so I won't guess.\"), \
            then offer closest (its title and url) if it's related; never answer from memory. Read-only.", v = manual::VERSION),
        "inputSchema": {
            "type": "object",
            "properties": {
                "question": {"type": "string", "description": "The person's question about kwant, in their words, e.g. how do I turn on pocket apps?"},
                "screen": {
                    "type": "object",
                    "description": "The screen the person is looking at, when you know it, e.g. {\"id\": \"settings/app/bots\", \"path\": [\"Settings\", \"All spaces\", \"Bots on their own\"]}.",
                    "properties": {
                        "id": {"type": "string", "maxLength": MAX_SCREEN_ID},
                        "path": {"type": "array", "items": {"type": "string", "maxLength": MAX_SCREEN_LABEL}, "maxItems": MAX_SCREEN_LABELS},
                    },
                    "required": ["id"],
                },
                "page": {"type": "string", "description": "An entry id from an earlier answer (matches[].id or maybe[].id), for its full text. question is then optional."},
            },
        },
    })
}

fn source(e: &Entry) -> Value {
    let title = if e.page.is_empty() || e.page == e.title { e.title.to_string() } else { format!("{} › {}", e.page, e.title) };
    json!({"title": title, "url": e.url, "version": e.version.unwrap_or(manual::VERSION)})
}

fn show_me(e: &Entry) -> Option<Value> {
    e.screen_id.map(|screen| json!({"screen_id": screen, "control_id": e.control_id}))
}

/// One entry as an answer: {id, title, answer_md, path, source, show_me?}.
fn entry_json(e: &Entry) -> Value {
    let mut out = json!({"id": e.id, "title": e.title, "answer_md": manual::answer_md(e), "path": e.path, "source": source(e)});
    if let Some(s) = show_me(e) {
        out["show_me"] = s;
    }
    out
}

/// Whether this build registers pocket kit `kit` (a kit can be in the manual before its PR lands).
fn kit_registered(kit: &str) -> bool {
    crate::pocket::kits::kit(kit).is_some()
}

/// The screen in a tool call's `screen`, when it is valid: an id of at most 80 characters of
/// `[a-z0-9/_-]` and a path of at most 6 labels of at most 40 characters, none a control
/// character. Anything else is ignored (the question is then answered as with no screen).
pub fn screen_arg(v: &Value) -> Option<Screen> {
    let id = v.get("id")?.as_str()?.trim();
    if id.is_empty() || id.len() > MAX_SCREEN_ID || !id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"/_-".contains(&b)) {
        return None;
    }
    let path = match v.get("path") {
        None | Some(Value::Null) => Vec::new(),
        Some(Value::Array(labels)) if labels.len() <= MAX_SCREEN_LABELS => {
            let mut out = Vec::new();
            for l in labels {
                let l = l.as_str()?.trim();
                if l.is_empty() || l.chars().count() > MAX_SCREEN_LABEL || l.chars().any(char::is_control) {
                    return None;
                }
                out.push(l.to_string());
            }
            out
        }
        Some(_) => return None,
    };
    Some(Screen { id: id.to_string(), path })
}

/// The answer for `question`, with `live` as given. Never an entry, found or closest, for a pocket
/// kit this build doesn't register.
pub fn answer(question: &str, live: Value) -> Value {
    answer_on(question, None, live, kit_registered)
}

/// [`answer`] with `registered` deciding which kits exist. Pure, for tests.
pub fn answer_with(question: &str, live: Value, registered: impl Fn(&str) -> bool) -> Value {
    answer_on(question, None, live, registered)
}

/// The answer for `question` asked on `screen` (or nowhere). Pure, for tests.
pub fn answer_on(question: &str, screen: Option<&Screen>, live: Value, registered: impl Fn(&str) -> bool) -> Value {
    let question: String = question.chars().take(MAX_QUESTION_CHARS).collect();
    match manual::find(&question, screen, |e| e.kit.is_none_or(&registered)) {
        Answer::Found(matches) => {
            let best = matches[0];
            let mut out = json!({
                "found": true,
                "kind": "answer",
                "answer_md": manual::answer_md(best),
                "path": best.path,
                "source": source(best),
                "matches": matches.iter().map(|e| entry_json(e)).collect::<Vec<_>>(),
                "live": live,
            });
            if let Some(s) = show_me(best) {
                out["show_me"] = s;
            }
            out
        }
        Answer::Versions(v) => versions_json(&v, live),
        Answer::NotFound { maybe, closest } => {
            let mut out = json!({
                "found": false,
                "say": manual::not_found_line(&question),
                "live": live,
            });
            if let Some(c) = maybe.first().copied().or(closest) {
                out["closest"] = json!({"id": c.id, "title": c.title, "path": c.path, "url": c.url});
            }
            if !maybe.is_empty() {
                out["maybe"] = json!(maybe.iter().map(|e| entry_json(e)).collect::<Vec<_>>());
            }
            out
        }
    }
}

/// A fixes question's answer for one version: `**0.10.5** fixed:` and one `- line` per fixed
/// line, or `**0.10.4**: no fixes listed.`
fn fixed_md(e: &&manual::Entry) -> String {
    let (_, _, fixed) = manual::release_notes(e, true);
    let v = e.version.unwrap_or("");
    if fixed.is_empty() {
        return format!("**{v}**: no fixes listed.");
    }
    std::iter::once(format!("**{v}** fixed:")).chain(fixed.iter().map(|l| format!("- {l}"))).collect::<Vec<_>>().join("\n")
}

/// A "what's new" answer: the versions newest first, the changelog link, and the What's new
/// screen. One version also keeps its What's new answer at the top level, as before.
fn versions_json(v: &manual::Versions, live: Value) -> Value {
    let versions: Vec<Value> = v
        .list
        .iter()
        .map(|e| {
            let (headline, highlights, fixed) = manual::release_notes(e, v.fixes);
            let mut one = json!({"version": e.version, "date": e.date, "headline": headline, "highlights": highlights});
            if v.fixes {
                one["fixed"] = json!(fixed);
            }
            one
        })
        .collect();
    // the changelog page itself, without a version's #anchor
    let changelog = manual::MANUAL.iter().find(|e| e.kind == "changelog").map(|e| e.url.split('#').next().unwrap_or(e.url)).unwrap_or("");
    let url = match (v.list.as_slice(), v.more) {
        ([one], 0) => one.url,
        _ => changelog,
    };
    let whats_new = manual::entry("feature-whats-new");
    let answer_md = match v.single {
        _ if v.fixes && !v.list.is_empty() => v.list.iter().map(fixed_md).collect::<Vec<_>>().join("\n"),
        Some(s) if v.list.is_empty() || !v.fixes => manual::answer_md(s),
        _ => v.list.iter().map(|e| format!("**{}**: {}", e.version.unwrap_or(""), e.summary)).collect::<Vec<_>>().join("\n"),
    };
    let path = v.single.or(whats_new).map(|e| e.path).unwrap_or(&[]);
    let mut out = json!({
        "found": true,
        "kind": "versions",
        "versions": versions,
        "answer_md": answer_md,
        "path": path,
        "source": {"title": "Changelog", "url": url, "version": manual::VERSION},
        "live": live,
    });
    if let Some(s) = v.single {
        out["matches"] = json!([entry_json(s)]);
        if v.list.is_empty() {
            out["source"] = source(s);
        }
    }
    if v.more > 0 {
        out["more"] = json!(v.more);
    }
    if let Some(s) = whats_new.and_then(show_me) {
        out["show_me"] = s;
    }
    out
}

/// "Tell me more" about entry `id`: its full text (at most [`MORE_CHARS`]), path and source. An
/// id that isn't a valid entry id, isn't in the manual or is a pocket kit this build lacks is an
/// error.
pub fn page(id: &str, live: Value, registered: impl Fn(&str) -> bool) -> Result<Value, String> {
    let id = id.trim();
    let valid = !id.is_empty() && id.len() <= MAX_PAGE_ID && id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"._-".contains(&b));
    let e = valid.then(|| manual::entry(id)).flatten().filter(|e| e.kit.is_none_or(&registered));
    let Some(e) = e else {
        return Err("page must be an id from an earlier kwant_help answer (matches[].id or maybe[].id)".into());
    };
    let mut out = json!({
        "found": true,
        "kind": "page",
        "id": e.id,
        "title": e.title,
        "more_md": manual::more_md(e, MORE_CHARS),
        "path": e.path,
        "source": source(e),
        "live": live,
    });
    if let Some(s) = show_me(e) {
        out["show_me"] = s;
    }
    Ok(out)
}

/// An account's name as safe to show a bot: one that holds an `@`, a word starting `sk-` or a long
/// token (a pasted email or key) becomes "<Engine> account".
pub fn safe_account_name(engine: &str, name: &str) -> String {
    let looks_secret = name.contains('@')
        || name.split(|c: char| c.is_whitespace() || c == '/' || c == ':').any(|w| w.len() >= 20 && w.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.'))
        || name.split(|c: char| !(c.is_ascii_alphanumeric() || c == '-')).any(|w| w.to_ascii_lowercase().starts_with("sk-"));
    let name = name.trim();
    if looks_secret || name.is_empty() {
        let mut e = engine.chars();
        let label = e.next().map(|c| c.to_uppercase().collect::<String>() + e.as_str()).unwrap_or_default();
        return format!("{label} account");
    }
    name.chars().take(60).collect()
}

/// What is on for this bot's kwant now: the pocket switch, the kits that are on, and the space's
/// enabled AI accounts (engine and name only).
pub async fn live(state: &AppState, kwant_id: &str) -> Value {
    let switch = crate::pocket::switch(&state.db).await;
    let kits: Vec<&str> = switch.kits().into_iter().filter(|k| *k != "test").collect();
    let mut accounts = Vec::new();
    if let Ok(Some(space)) = state.db.space_of_kwant(kwant_id).await {
        if let Ok(profiles) = state.db.list_profiles(&space).await {
            for p in profiles.iter().filter(|p| p.enabled) {
                accounts.push(json!({"engine": p.engine, "name": safe_account_name(&p.engine, &p.name)}));
            }
        }
    }
    json!({"pocket_apps_on": switch.any(), "kits_on": kits, "accounts": accounts})
}

/// [`TOOL`] for the turn's own bot.
pub async fn tool_call(state: &AppState, scope: &super::continuity::SelfScope, args: &Value) -> (String, bool) {
    let question = args["question"].as_str().unwrap_or("").trim();
    if let Some(id) = args["page"].as_str().filter(|p| !p.trim().is_empty()) {
        return match page(id, live(state, &scope.kwant_id).await, kit_registered) {
            Ok(v) => (v.to_string(), false),
            Err(e) => (e, true),
        };
    }
    if question.is_empty() {
        return ("question is required: the person's question about kwant".into(), true);
    }
    // The bot's own `screen` wins; without a valid one, the screen the person asked from (Pip's turn)
    let screen = screen_arg(&args["screen"]).or_else(|| scope.guide_screen.clone());
    (answer_on(question, screen.as_ref(), live(state, &scope.kwant_id).await, kit_registered).to_string(), false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_kit_and_always_on_tool_has_a_manual_entry() {
        for kit in crate::pocket::kits::kit_ids().into_iter().filter(|k| *k != "test") {
            assert!(manual::MANUAL.iter().any(|e| e.kit == Some(kit)), "pocket kit {kit} has no entry in docs/manual/features.json");
        }
        for tool in crate::drivers::api::CORE_SELF_TOOLS {
            assert!(manual::MANUAL.iter().any(|e| e.tools.contains(&tool)), "always-on tool {tool} has no entry in docs/manual/features.json");
        }
        assert!(crate::drivers::api::CORE_SELF_TOOLS.contains(&TOOL));
    }

    #[test]
    fn found_and_not_found_answers() {
        let live = json!({"pocket_apps_on": true, "kits_on": ["quiz"], "accounts": []});
        let a = answer("How do I turn on pocket apps?", live.clone());
        assert_eq!(a["found"], true);
        assert_eq!(a["path"], json!(["Settings", "All spaces", "Bots on their own", "Pocket apps"]));
        assert_eq!(a["show_me"], json!({"screen_id": "settings/app/bots", "control_id": "pocket-apps"}));
        assert_eq!(a["source"]["url"], "https://kwant.si/pocket-apps#off");
        assert_eq!(a["live"], live);
        assert!(a["answer_md"].as_str().unwrap().split_whitespace().count() <= 50);
        let n = answer("Can I pay with Stripe?", live);
        assert_eq!(n["found"], false);
        assert!(n["say"].as_str().unwrap().starts_with("I couldn't find “pay with Stripe” in the kwant "), "{n}");
        assert!(n.get("answer_md").is_none());
    }

    fn kit_of(a: &Value) -> Option<String> {
        let title = if a["found"] == true { a["source"]["title"].as_str() } else { a["closest"]["title"].as_str() };
        title.map(str::to_string)
    }

    #[test]
    fn split_question_answers_with_split_only_when_split_is_registered() {
        let live = json!({"pocket_apps_on": true, "kits_on": [], "accounts": []});
        let q = "how do I split trip costs?";
        let on = answer_with(q, live.clone(), |_| true);
        assert_eq!(on["found"], true, "{on}");
        assert_eq!(on["source"]["title"], "Pocket app: Split costs", "{on}");
        assert!(on["answer_md"].as_str().unwrap().contains("who pays whom"), "{on}");
        let off = answer_with(q, live.clone(), |k| k != "split");
        assert_ne!(kit_of(&off).as_deref(), Some("Pocket app: Split costs"), "{off}");
        // Other kits are untouched by the filter.
        assert_eq!(answer_with("make a pub quiz", live.clone(), |k| k != "split")["source"]["title"], "Pocket app: Quiz night");
        // And the real registry: the split entry shows exactly when this build has the Split kit.
        let real = answer(q, live);
        let shows = kit_of(&real).as_deref() == Some("Pocket app: Split costs");
        assert_eq!(shows, crate::pocket::kits::kit("split").is_some(), "{real}");
    }

    #[test]
    fn no_answer_names_a_kit_this_build_lacks() {
        let live = json!({});
        for e in manual::MANUAL.iter().filter(|e| e.kit.is_some_and(|k| !kit_registered(k))) {
            for k in e.keywords {
                let a = answer(k, live.clone());
                assert_ne!(kit_of(&a).as_deref(), Some(e.title), "{k:?} -> {a}");
            }
        }
    }

    #[test]
    fn found_answers_carry_up_to_three_matches_with_the_best_on_top() {
        let a = answer("How do I delete a bot?", json!({}));
        assert_eq!((a["found"].clone(), a["kind"].clone()), (json!(true), json!("answer")), "{a}");
        let m = a["matches"].as_array().unwrap();
        assert!(!m.is_empty() && m.len() <= 3, "{a}");
        assert_eq!(m[0]["id"], "feature-bot-delete");
        // the top level is the first match, so the app's guide answer renders as before
        for k in ["answer_md", "path", "source"] {
            assert_eq!(a[k], m[0][k], "{k}");
        }
        for e in m {
            assert!(e["id"].is_string() && e["title"].is_string() && e["answer_md"].is_string() && e["path"].is_array() && e["source"]["url"].is_string(), "{e}");
        }
    }

    #[test]
    fn below_found_at_the_bot_gets_say_and_maybe() {
        let a = answer_with("Can I pay with Stripe?", json!({}), |_| true);
        assert_eq!(a["found"], false);
        assert!(a.get("answer_md").is_none() && a.get("matches").is_none(), "{a}");
        let maybe = a["maybe"].as_array().map(Vec::len).unwrap_or(0);
        assert!(maybe <= 3, "{a}");
        if maybe > 0 {
            assert_eq!(a["closest"]["id"], a["maybe"][0]["id"], "{a}");
            assert!(a["maybe"][0]["answer_md"].is_string() && a["maybe"][0]["source"]["url"].is_string(), "{a}");
        }
        let desc = tool()["description"].as_str().unwrap().to_string();
        assert!(desc.contains("If one of maybe plainly answers the question, answer from it and name its page; otherwise say the `say` line word for word"), "{desc}");
        assert!(desc.contains("never answer from memory") && desc.contains(manual::VERSION));
    }

    #[test]
    fn whats_new_for_a_range_lists_the_versions() {
        let a = answer("What's is new in kwant 0.10.1 - 0.10.6?", json!({}));
        assert_eq!((a["found"].clone(), a["kind"].clone()), (json!(true), json!("versions")), "{a}");
        let v = a["versions"].as_array().unwrap();
        let listed: Vec<&str> = v.iter().map(|x| x["version"].as_str().unwrap()).collect();
        assert_eq!(listed, ["0.10.6", "0.10.5", "0.10.4", "0.10.3", "0.10.2", "0.10.1"]);
        for x in v {
            assert!(x["headline"].as_str().is_some_and(|h| !h.is_empty()) && x["date"].is_string(), "{x}");
            assert!(x["highlights"].as_array().unwrap().len() <= 3, "{x}");
            assert!(x.get("fixed").is_none(), "{x}");
        }
        assert_eq!(a["source"]["title"], "Changelog");
        assert!(a["source"]["url"].as_str().unwrap().ends_with("/changelog"), "{a}");
        assert_eq!(a["path"], json!(["Settings", "All spaces", "General", "What’s new"]));
        assert!(a.get("more").is_none());
        assert!(a["answer_md"].as_str().unwrap().starts_with("**0.10.6**: "), "{a}");
        // more than 10: the rest is counted
        let all = answer("what's new since 0.1.0", json!({}));
        assert_eq!(all["versions"].as_array().unwrap().len(), manual::MAX_VERSIONS);
        assert!(all["more"].as_u64().unwrap() >= 1, "{all}");
    }

    #[test]
    fn what_was_fixed_lists_the_fixes() {
        let a = answer("what was fixed in 0.10.5", json!({}));
        assert_eq!(a["kind"], "versions", "{a}");
        let v = &a["versions"][0];
        assert_eq!(v["version"], "0.10.5");
        assert!(v["fixed"].is_array(), "{a}");
        // the answer is the fixes, not the headline
        let md = a["answer_md"].as_str().unwrap();
        let headline = v["headline"].as_str().unwrap();
        assert!(md.starts_with("**0.10.5** fixed:\n- "), "{a}");
        assert!(!md.contains(headline), "{a}");
        for l in v["fixed"].as_array().unwrap() {
            assert!(md.contains(&format!("- {}", l.as_str().unwrap())), "{a}");
        }
        // one version links its own section
        assert!(a["source"]["url"].as_str().unwrap().contains('#'), "{a}");
        // a version without a Fixed section says so
        let none = answer("what was fixed in 0.10.6", json!({}));
        assert_eq!(none["answer_md"], "**0.10.6**: no fixes listed.", "{none}");
    }

    #[test]
    fn one_version_answers_as_before_and_an_unknown_one_is_not_found() {
        let a = answer("What's new in 0.10.4?", json!({}));
        assert_eq!((a["found"].clone(), a["kind"].clone()), (json!(true), json!("versions")), "{a}");
        assert_eq!(a["matches"][0]["source"]["version"], "0.10.4");
        assert_eq!(a["versions"][0]["version"], "0.10.4");
        assert!(!a["answer_md"].as_str().unwrap().is_empty());
        let since_newest = format!("what's new since {}", manual::VERSION);
        for q in ["what's new in 0.99.0", since_newest.as_str()] {
            let n = answer(q, json!({}));
            assert_eq!(n["found"], false, "{q}: {n}");
            assert!(n["say"].as_str().unwrap().starts_with("I couldn't find “"), "{n}");
            assert!(n.get("closest").is_none() && n.get("versions").is_none(), "{q}: {n}");
        }
    }

    #[test]
    fn the_screen_is_validated_and_lifts_its_entries() {
        let ok = screen_arg(&json!({"id": "settings/app/bots", "path": ["Settings", "All spaces", "Bots on their own"]})).unwrap();
        assert_eq!((ok.id.as_str(), ok.path.len()), ("settings/app/bots", 3));
        assert!(screen_arg(&json!({"id": "jar"})).is_some_and(|s| s.path.is_empty()));
        for bad in [
            json!(null),
            json!("settings"),
            json!({"path": ["Settings"]}),
            json!({"id": ""}),
            json!({"id": "Settings/App"}),
            json!({"id": "settings app"}),
            json!({"id": "a".repeat(81)}),
            json!({"id": "x", "path": "Settings"}),
            json!({"id": "x", "path": ["a", "b", "c", "d", "e", "f", "g"]}),
            json!({"id": "x", "path": ["a".repeat(41)]}),
            json!({"id": "x", "path": ["Set\ntings"]}),
            json!({"id": "x", "path": [1]}),
        ] {
            assert!(screen_arg(&bad).is_none(), "{bad}");
        }
        let jar = screen_arg(&json!({"id": "jar", "path": ["Idea jar"]})).unwrap();
        let here = answer_on("How do I turn it off?", Some(&jar), json!({}), |_| true);
        assert_eq!(here["found"], true, "{here}");
        let id = here["matches"][0]["id"].as_str().unwrap();
        assert!(manual::on_screen(manual::entry(id).unwrap(), &jar), "{here}");
    }

    #[test]
    fn page_tells_more_about_one_entry() {
        let live = json!({"pocket_apps_on": false});
        let p = page("changelog-0.10.5", live.clone(), |_| true).unwrap();
        assert_eq!((p["found"].clone(), p["kind"].clone(), p["id"].clone()), (json!(true), json!("page"), json!("changelog-0.10.5")));
        let md = p["more_md"].as_str().unwrap();
        assert!(!md.is_empty() && md.chars().count() <= MORE_CHARS, "{p}");
        assert!(p["path"].is_array() && p["source"]["url"].is_string() && p["live"] == live, "{p}");
        let long = manual::MANUAL.iter().map(|e| page(e.id, json!({}), |_| true).unwrap()).map(|p| p["more_md"].as_str().unwrap().chars().count()).max().unwrap();
        assert!(long <= MORE_CHARS, "{long}");
        for bad in ["", "no-such-entry", "../etc/passwd", "FEATURE-UNDO", "feature undo", &"a".repeat(121)] {
            assert!(page(bad, json!({}), |_| true).is_err(), "{bad:?}");
        }
        // a pocket kit this build lacks has no page either
        if let Some(e) = manual::MANUAL.iter().find(|e| e.kit.is_some()) {
            assert!(page(e.id, json!({}), |_| true).is_ok());
            assert!(page(e.id, json!({}), |_| false).is_err());
        }
    }

    #[test]
    fn account_names_never_carry_an_email_or_a_key() {
        assert_eq!(safe_account_name("claude", "Work Max"), "Work Max");
        assert_eq!(safe_account_name("claude", "ann@example.com"), "Claude account");
        assert_eq!(safe_account_name("codex", "sk-proj-abcdefghijklmnopqrstuvwxyz"), "Codex account");
        assert_eq!(safe_account_name("grok", "key xai-0123456789abcdefghijKLMN"), "Grok account");
        assert_eq!(safe_account_name("grok", "  "), "Grok account");
        assert_eq!(safe_account_name("claude", "my sk-ant-x"), "Claude account");
        // QA (Rigel): "sk-" inside a plain word is not a key
        assert_eq!(safe_account_name("claude", "Task-bot"), "Task-bot");
    }
}
