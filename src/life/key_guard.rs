//! G1e API shell (red proof, not for merge): kwant Life's key guard. The texts the tests read,
//! and checks that refuse nothing and are called from nowhere.
#![allow(dead_code, unused_variables)]

#[cfg(test)]
use base64::Engine;

pub const SAME_AS_LIFE: &str = "That key belongs to kwant Life. Use a different Composio project for your bots.";
pub const SAME_AS_BOTS: &str = "That's your bots' Composio key. Life needs its own project so your bots can't reach \
    these apps. Make a second project at composio.dev and paste its key.";
pub const MOVE_SAME_AS_LIFE: &str =
    "This space carries kwant Life's Composio key in one of its connections. Remove it there, then move again.";

pub fn matches(value: &str, key: &str) -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY: &str = "ak_LifeKey0123456789abcdef";

    #[test]
    fn matches_percent_encoded_and_basic_auth() {
        let b64 = |s: &str| base64::engine::general_purpose::STANDARD.encode(s);
        // raw, Bearer, contained
        assert!(matches(KEY, KEY));
        assert!(matches(&format!("  Bearer {KEY} "), KEY));
        assert!(matches(&format!("bEaReR {KEY}"), KEY));
        assert!(matches(&format!("https://x.example/mcp?api_key={KEY}&u=1"), KEY));
        // fully percent-encoded
        let enc: String = KEY.bytes().map(|b| format!("%{b:02X}")).collect();
        assert!(matches(&format!("https://x.example/mcp?api_key={enc}"), KEY));
        // Basic with user:key, with key:, lower-case basic, without padding
        assert!(matches(&format!("Basic {}", b64(&format!("user:{KEY}"))), KEY));
        assert!(matches(&format!("Basic {}", b64(&format!("{KEY}:"))), KEY));
        assert!(matches(&format!("basic {}", b64(&format!("{KEY}:"))), KEY));
        assert!(matches(&format!("Basic {}", b64(&format!("u:{KEY}")).trim_end_matches('=')), KEY));
        // a non-base64 Basic value: no match, no panic
        assert!(!matches("Basic %%%not-base64%%%", KEY));
        assert!(!matches("Basic ", KEY));
        // a different key, a short key by containment, empty
        assert!(!matches("Bearer ak_SomeOtherKey9876543210zyx", KEY));
        assert!(!matches("Basic dXNlcjphawo=", KEY));
        assert!(!matches("xx-short-key-xx", "short-key"));
        assert!(matches("short-key", "short-key"));
        assert!(!matches(KEY, "  "));
    }
}
