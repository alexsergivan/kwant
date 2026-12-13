//! A new API key is tried once against its provider's free model list before it is saved
//! (accounts-tell-the-truth, #1798). A key the provider refuses (401, or 400 from xAI, which
//! answers a wrong key with 400 "Incorrect API key provided") is never saved; a key the
//! check couldn't settle (403, network error, timeout, a 5xx) is saved without counting as
//! checked, and kwant checks it again by itself, at most once a minute, when the accounts are
//! listed. A 403 doesn't refuse: an OpenAI restricted key without the model-list permission
//! answers 403 on the model list and still works for turns, so 403 says nothing about the key.
//! Custom API accounts have their own server check (`drivers::custom`) and aren't checked here.

use super::Engine;
use chrono::{DateTime, Utc};
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::Duration;

/// Test seam: one address that stands in for every provider. Read only with the `test-seams`
/// feature; without it (unset) a test build checks nothing, so no test ever reaches a provider.
pub const BASE_ENV: &str = "KWNT_TEST_KEY_CHECK_BASE";
/// How long adding a key waits for the provider.
pub const TIMEOUT: Duration = Duration::from_secs(6);
/// `last_error` of an API-key account whose key was saved but couldn't be checked yet.
pub const UNCHECKED: &str = "unchecked";
/// How often an unchecked key is tried again on its own.
pub const RECHECK_EVERY: chrono::Duration = chrono::Duration::seconds(60);
/// What Apps & accounts says about an unchecked key.
pub const UNCHECKED_DETAIL: &str = "Saved; the key couldn't be checked yet";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyCheck {
    /// The provider listed its models with this key.
    Accepted,
    /// 401 (or xAI's 400): the provider refused the key.
    Refused,
    /// No answer that says either way (403, network error, timeout, 5xx, 429).
    Unchecked,
}

/// The provider that holds an engine's API keys, as a person names it.
pub fn provider(engine: Engine) -> Option<&'static str> {
    match engine {
        Engine::Claude => Some("Anthropic"),
        Engine::Codex => Some("OpenAI"),
        Engine::Grok => Some("xAI"),
        Engine::Mistral => Some("Mistral"),
        Engine::Custom => None,
    }
}

fn real_base(engine: Engine) -> Option<&'static str> {
    match engine {
        Engine::Claude => Some("https://api.anthropic.com"),
        Engine::Codex => Some("https://api.openai.com"),
        Engine::Grok => Some("https://api.x.ai"),
        Engine::Mistral => Some(crate::drivers::engines::MISTRAL_API_BASE),
        Engine::Custom => None,
    }
}

/// Where the check goes. `None`: not checked at all (a Custom API account, or a test build with no
/// fake provider named).
pub fn base(engine: Engine) -> Option<String> {
    base_for(crate::clock::TEST_SEAMS, std::env::var(BASE_ENV).ok(), engine)
}

/// The override counts only with the test seams built in, and only as an http(s) address, so a
/// shipped build always sends a key to its own provider.
fn base_for(seams: bool, override_base: Option<String>, engine: Engine) -> Option<String> {
    let real = real_base(engine)?;
    if !seams {
        return Some(real.to_string());
    }
    let b = override_base?;
    let b = b.trim().trim_end_matches('/');
    (b.starts_with("http://") || b.starts_with("https://")).then(|| b.to_string())
}

/// Tries `key` on its provider; `None` when this engine's keys aren't checked here.
pub async fn check(engine: Engine, key: &str) -> Option<KeyCheck> {
    let base = base(engine)?;
    Some(check_at(engine, key, &base, TIMEOUT).await)
}

/// [`check`] against `base`, giving up after `limit`. Listing models is free on every provider.
pub async fn check_at(engine: Engine, key: &str, base: &str, limit: Duration) -> KeyCheck {
    let Ok(client) = reqwest::Client::builder().timeout(limit).build() else {
        return KeyCheck::Unchecked;
    };
    let req = client.get(format!("{}/v1/models", base.trim_end_matches('/')));
    let req = if engine == Engine::Claude {
        req.header("x-api-key", key).header("anthropic-version", "2023-06-01")
    } else {
        req.bearer_auth(key)
    };
    match req.send().await {
        Ok(resp) => verdict(engine, resp.status().as_u16()),
        Err(_) => KeyCheck::Unchecked,
    }
}

/// What an HTTP status from `engine`'s provider says about the key. 401 refuses, and so does a 400
/// from xAI, which answers a wrong key with 400 "Incorrect API key provided"; a 400 from anyone
/// else says nothing about the key. A 403 can mean a valid key that may not list models (OpenAI
/// restricted keys), so it's unchecked for every provider.
pub fn verdict(engine: Engine, status: u16) -> KeyCheck {
    match status {
        200..=299 => KeyCheck::Accepted,
        401 => KeyCheck::Refused,
        400 if engine == Engine::Grok => KeyCheck::Refused,
        _ => KeyCheck::Unchecked,
    }
}

/// The 400's words for a refused key.
pub fn refused_text(engine: Engine) -> String {
    let who = provider(engine).unwrap_or("the provider");
    format!("That key was refused by {who}. Check it and paste it again.")
}

/// When each unchecked key was last tried, so listing accounts tries it at most once a minute.
#[derive(Default)]
pub struct Rechecks(Mutex<HashMap<String, DateTime<Utc>>>);

impl Rechecks {
    /// Takes this account's turn to be checked now: `true` at most once per [`RECHECK_EVERY`].
    pub fn claim(&self, id: &str) -> bool {
        let now = crate::clock::now();
        let Ok(mut at) = self.0.lock() else { return false };
        if at.get(id).is_some_and(|t| now - *t < RECHECK_EVERY) {
            return false;
        }
        at.insert(id.to_string(), now);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_refusal_refuses_a_key() {
        for e in [Engine::Claude, Engine::Codex, Engine::Grok, Engine::Mistral] {
            assert_eq!(verdict(e, 200), KeyCheck::Accepted, "{e:?}");
            assert_eq!(verdict(e, 401), KeyCheck::Refused, "{e:?}");
            // A key that may not list models (OpenAI restricted keys answer 403) can still work
            assert_eq!(verdict(e, 403), KeyCheck::Unchecked, "{e:?}");
            // A busy or broken provider says nothing about the key
            for s in [403, 404, 429, 500, 502, 503, 529] {
                assert_eq!(verdict(e, s), KeyCheck::Unchecked, "{e:?} {s}");
            }
        }
    }

    #[test]
    fn xai_refuses_a_made_up_key_with_400() {
        // xAI answers a wrong key with 400 "Incorrect API key provided"
        assert_eq!(verdict(Engine::Grok, 400), KeyCheck::Refused);
        // Only xAI: a 400 from anyone else, or a 403 from xAI, says nothing about the key
        for e in [Engine::Claude, Engine::Codex, Engine::Mistral] {
            assert_eq!(verdict(e, 400), KeyCheck::Unchecked, "{e:?}");
        }
        assert_eq!(verdict(Engine::Grok, 403), KeyCheck::Unchecked);
    }

    #[test]
    fn a_shipped_build_always_asks_the_real_provider() {
        let fake = Some("http://127.0.0.1:9999/".to_string());
        assert_eq!(base_for(false, fake.clone(), Engine::Claude).as_deref(), Some("https://api.anthropic.com"));
        assert_eq!(base_for(false, None, Engine::Codex).as_deref(), Some("https://api.openai.com"));
        assert_eq!(base_for(false, None, Engine::Grok).as_deref(), Some("https://api.x.ai"));
        assert_eq!(base_for(false, None, Engine::Mistral).as_deref(), Some("https://api.mistral.ai"));
        // Test builds: only the named fake, and nothing at all without one
        assert_eq!(base_for(true, fake, Engine::Claude).as_deref(), Some("http://127.0.0.1:9999"));
        assert_eq!(base_for(true, None, Engine::Claude), None);
        assert_eq!(base_for(true, Some("file:///etc/passwd".into()), Engine::Claude), None);
        // Custom API accounts have their own check
        assert_eq!(base_for(false, None, Engine::Custom), None);
    }

    #[test]
    fn a_refusal_names_the_provider_and_never_the_key() {
        assert_eq!(refused_text(Engine::Claude), "That key was refused by Anthropic. Check it and paste it again.");
        assert_eq!(refused_text(Engine::Codex), "That key was refused by OpenAI. Check it and paste it again.");
        assert_eq!(refused_text(Engine::Mistral), "That key was refused by Mistral. Check it and paste it again.");
    }

    #[test]
    fn an_unchecked_key_is_tried_again_at_most_once_a_minute() {
        let r = Rechecks::default();
        assert!(r.claim("a"));
        assert!(!r.claim("a"));
        assert!(r.claim("b"), "each account has its own minute");
    }
}
