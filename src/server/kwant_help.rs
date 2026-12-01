//! The `kwant_help` tool (kwant-help, kg2): any bot asks the built-in kwant manual
//! ([`crate::kwant_manual`]) a "how do I… / can kwant…" question and gets the answer, the real UI
//! path, the source page and this kwant's live state, or `found: false` with the line to say
//! instead of a guess (design.md A.7). Read-only: it reads the manual in the binary, the pocket
//! setting and the names of the space's AI accounts, never a key, an email or an account id.

use super::AppState;
use crate::kwant_manual::{self as manual, Entry, Hit};
use serde_json::{json, Value};

pub const TOOL: &str = "kwant_help";
/// The longest question read; the rest is ignored.
const MAX_QUESTION_CHARS: usize = 300;

pub fn tool() -> Value {
    json!({
        "name": TOOL,
        "description": format!("kwant's own manual (kwant {v}). Ask it before you answer any \"how do I…\", \"can kwant…\" or \"what's new\" \
            question about kwant itself (settings, pocket apps, accounts, bots, teams, routines). \
            Returns {{found, answer_md, path, source{{title,url,version}}, show_me?, live}}. \
            Answer only from answer_md and add no steps it doesn't have. \
            Name the path as the person sees it, joined with › (Settings › All spaces › …), and link source.url. \
            Use live (pocket apps and kits on now, the space's AI account names) for what is true on this kwant. \
            show_me is for the app's Show me button: never read its ids out. \
            found: false means it isn't in the manual: say the `say` line word for word \
            (\"I couldn't find “…” in the kwant {v} manual, so I won't guess.\"), then offer closest (its title and url) if it's related; \
            never answer from memory. Read-only.", v = manual::VERSION),
        "inputSchema": {
            "type": "object",
            "properties": {
                "question": {"type": "string", "description": "The person's question about kwant, in their words, e.g. how do I turn on pocket apps?"},
            },
            "required": ["question"],
        },
    })
}

fn source(e: &Entry) -> Value {
    let title = if e.page.is_empty() || e.page == e.title { e.title.to_string() } else { format!("{} › {}", e.page, e.title) };
    json!({"title": title, "url": e.url, "version": e.version.unwrap_or(manual::VERSION)})
}

/// The answer for `question`, with `live` as given. Pure, for tests.
pub fn answer(question: &str, live: Value) -> Value {
    let question: String = question.chars().take(MAX_QUESTION_CHARS).collect();
    match manual::search(&question) {
        Hit::Found(e) => {
            let mut out = json!({
                "found": true,
                "answer_md": manual::answer_md(e),
                "path": e.path,
                "source": source(e),
                "live": live,
            });
            if let Some(screen) = e.screen_id {
                out["show_me"] = json!({"screen_id": screen, "control_id": e.control_id});
            }
            out
        }
        Hit::NotFound { closest } => {
            let mut out = json!({
                "found": false,
                "say": manual::not_found_line(&question),
                "live": live,
            });
            if let Some(c) = closest {
                out["closest"] = json!({"title": c.title, "path": c.path, "url": c.url});
            }
            out
        }
    }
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
    if question.is_empty() {
        return ("question is required: the person's question about kwant".into(), true);
    }
    (answer(question, live(state, &scope.kwant_id).await).to_string(), false)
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
