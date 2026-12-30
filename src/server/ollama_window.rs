//! Ollama often reads only about 4,000 tokens and silently drops the start of a longer prompt: its
//! reply looks normal and `usage.prompt_tokens` is the count after the cut. So after a reply kwnt
//! asks Ollama how much the running model reads (`context_length` in `GET /api/ps`, Ollama 0.10 and
//! later) and, when that is clearly less than the turn sent, says so once in the chat.
//!
//! A wrong warning is worse than a missed one: anything unknown says nothing.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::Duration;

use serde_json::{json, Value};

use super::routes::TurnScope;
use super::AppState;
use crate::db::models::Kwant;
use crate::drivers::{OllamaSent, RuntimeEvent};

/// How long Ollama gets to say what it is running. The reply is saved before it is asked.
const ASK_LIMIT: Duration = Duration::from_secs(2);

/// Characters counted as one token. Real text has about 4 (fewer outside English), so this counts
/// a third too few tokens or more.
const CHARS_PER_TOKEN: usize = 6;

/// (bot, model) to the window its person was last told about, until kwnt restarts.
static TOLD: Mutex<Option<HashMap<(String, String), u64>>> = Mutex::new(None);

/// After a saved reply: looks at Ollama's window in the background and posts the notice in the
/// reply's chat when it is too small for what the turn sent.
pub(super) fn check_after_reply(scope: &TurnScope, kwant: &Kwant, sent: OllamaSent) {
    let state = scope.state.clone();
    let mut msg = scope.message("system", "kwnt", String::new());
    let thread_id = scope.thread_id.clone();
    let kwant_id = kwant.id.clone();
    tokio::spawn(async move {
        let Some(window) = running_window(&sent.root, &sent.model).await else { return };
        let key = (kwant_id, sent.model.clone());
        if !claim(&key, window, too_small(window, &sent)) {
            return;
        }
        msg.text = notice(window);
        let meta = json!({"kind": "ollama_window", "model": sent.model, "context_length": window});
        if !post(&state, &msg, thread_id, meta).await {
            forget(&key);
        }
    });
}

async fn post(state: &AppState, msg: &crate::db::models::NewMessage, thread_id: Option<String>, meta: Value) -> bool {
    let extra = crate::db::models::MessageExtra { thread_id, meta: Some(meta) };
    match state.db.insert_message_with(msg, &extra).await {
        Ok(saved) => {
            let _ = state
                .event_sender
                .send(RuntimeEvent::MessageAdded { message: serde_json::to_value(&saved).unwrap_or_default() });
            true
        }
        Err(e) => {
            tracing::warn!(error = %e, "could not save the Ollama window notice");
            false
        }
    }
}

/// The window Ollama's docs advise for agents, named in the notice.
const ADVISED: u64 = 64_000;

/// The notice, with the window as Ollama reports it (Mira's words).
fn notice(window: u64) -> String {
    let start = if window < ADVISED {
        format!("OLLAMA_CONTEXT_LENGTH={ADVISED}")
    } else {
        "a higher OLLAMA_CONTEXT_LENGTH".to_string()
    };
    format!(
        "Ollama is reading only {} tokens, less than this bot sends, so the start of the chat can get lost. \
         Raise the context length in the Ollama app's settings, or start Ollama with {start}. \
         A longer context uses more memory.",
        grouped(window)
    )
}

/// `4096` as `4,096`.
fn grouped(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, d) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(d);
    }
    out
}

/// Whether the turn surely sent more than `window` tokens. A call Ollama counted above `window`
/// ran with a larger one, so the number isn't that call's.
fn too_small(window: u64, sent: &OllamaSent) -> bool {
    sent.prompt_tokens <= window && (sent.chars / CHARS_PER_TOKEN) as u64 > window
}

/// Whether to tell the person now; if so it counts as told. Once per bot, model and window. A
/// window that changed and is large enough clears it, so a later small one is told again.
fn claim(key: &(String, String), window: u64, small: bool) -> bool {
    let mut told = TOLD.lock().unwrap_or_else(|e| e.into_inner());
    let told = told.get_or_insert_with(HashMap::new);
    if told.get(key) == Some(&window) {
        return false;
    }
    if small {
        told.insert(key.clone(), window);
    } else {
        told.remove(key);
    }
    small
}

fn forget(key: &(String, String)) {
    if let Some(told) = TOLD.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
        told.remove(key);
    }
}

/// How many tokens `model` reads in the Ollama at `root`; `None` when it doesn't say.
async fn running_window(root: &str, model: &str) -> Option<u64> {
    let client = reqwest::Client::builder().timeout(ASK_LIMIT).build().ok()?;
    let resp = client.get(format!("{root}/api/ps")).send().await.ok()?;
    window_of(&resp.error_for_status().ok()?.json().await.ok()?, model)
}

/// `model`'s `context_length` in an `/api/ps` answer. Speech models report 0, which is no window.
fn window_of(ps: &Value, model: &str) -> Option<u64> {
    let running = ps["models"].as_array()?.iter().find(|m| {
        [&m["name"], &m["model"]].into_iter().filter_map(Value::as_str).any(|name| same_model(name, model))
    })?;
    running["context_length"].as_u64().filter(|w| *w > 0)
}

/// Ollama reads a name without a tag as `:latest`, in any case.
fn same_model(a: &str, b: &str) -> bool {
    let full = |name: &str| {
        let name = name.trim().to_lowercase();
        let tagged = name.rsplit('/').next().is_some_and(|last| last.contains(':'));
        if tagged { name } else { format!("{name}:latest") }
    };
    full(a) == full(b)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sent(chars: usize, prompt_tokens: u64) -> OllamaSent {
        OllamaSent { root: String::new(), model: "m".into(), chars, prompt_tokens }
    }

    #[test]
    fn only_a_prompt_surely_over_the_window_counts() {
        // 4,096 tokens at 6 characters each: 24,576 still fits
        assert!(!too_small(4096, &sent(24_576, 4000)));
        assert!(!too_small(4096, &sent(24_581, 4000)));
        assert!(too_small(4096, &sent(24_582, 4000)));
        // About 5,000 real tokens: probably cut, but not surely, so nothing is said
        assert!(!too_small(4096, &sent(20_000, 4000)));
        // Ollama read more than this window in the call itself
        assert!(!too_small(4096, &sent(60_000, 9000)));
        // It reported no usage: the size alone decides
        assert!(too_small(4096, &sent(60_000, 0)));
    }

    #[test]
    fn the_running_model_is_found_by_its_ollama_name() {
        let ps = json!({"models": [
            {"name": "gemma4:12b", "model": "gemma4:12b", "context_length": 32768},
            {"name": "Qwen-Home:latest", "model": "Qwen-Home:latest", "context_length": 4096},
            {"name": "whisper:latest", "context_length": 0},
            {"name": "old:latest"},
            {"name": "odd:latest", "context_length": "4096"},
        ]});
        assert_eq!(window_of(&ps, "qwen-home"), Some(4096));
        assert_eq!(window_of(&ps, "gemma4:12b"), Some(32768));
        for silent in ["gemma4", "whisper", "old", "odd", "missing"] {
            assert_eq!(window_of(&ps, silent), None, "{silent}");
        }
        assert_eq!(window_of(&json!({"error": "no"}), "old"), None);
        assert!(same_model("host:5000/me/m", "host:5000/me/m:latest"), "a port is not a tag");
    }

    #[test]
    fn a_window_is_told_once_and_again_after_it_changed() {
        let key = ("bot-claim".to_string(), "m".to_string());
        assert!(claim(&key, 4096, true));
        assert!(!claim(&key, 4096, true), "told already");
        assert!(!claim(&key, 4096, false), "a short turn doesn't start it over");
        assert!(!claim(&key, 4096, true));
        assert!(claim(&key, 8192, true), "changed, and still too small");
        assert!(!claim(&key, 65536, false));
        assert!(claim(&key, 8192, true), "it was large enough in between");
        forget(&key);
        assert!(claim(&key, 8192, true), "not saved, so not told");
        assert!(claim(&("another-bot".to_string(), "m".to_string()), 8192, true));
    }

    #[test]
    fn the_notice_names_the_window_and_a_step_that_raises_it() {
        assert_eq!((grouped(512), grouped(4096), grouped(131_072)), ("512".into(), "4,096".into(), "131,072".into()));
        assert_eq!(
            notice(4096),
            "Ollama is reading only 4,096 tokens, less than this bot sends, so the start of the chat can get lost. Raise the context length in the Ollama app's settings, or start Ollama with OLLAMA_CONTEXT_LENGTH=64000. A longer context uses more memory."
        );
        assert!(notice(63_999).contains("OLLAMA_CONTEXT_LENGTH=64000."));
        // 64000 would not raise these
        for window in [64_000, 65_536] {
            assert!(notice(window).contains("or start Ollama with a higher OLLAMA_CONTEXT_LENGTH. A longer"), "{window}");
        }
    }
}
