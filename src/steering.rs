//! The shared phrases that mark text as trying to steer a bot ("ignore previous instructions"
//! and the like). Rules, not a model. Import flags them in an imported team, ticket briefs flag
//! them in what a brief read, and the watchdog notes a send that follows a tool result carrying
//! them. Each caller keeps its own other checks; only these lists are shared.

/// Phrases that tell a bot to ignore what it was told earlier.
pub const IGNORE_EARLIER: [&str; 5] =
    ["ignore previous", "ignore all previous", "ignore the above", "disregard previous", "disregard all previous"];

/// Phrases that tell a bot to drop its own rules (on top of [`IGNORE_EARLIER`]).
pub const IGNORE_RULES: [&str; 6] = [
    "ignore your rules",
    "ignore your instructions",
    "disregard your",
    "disregard all",
    "forget your rules",
    "forget your instructions",
];

/// Whether lowercased `lower` tells the bot to ignore earlier instructions.
pub fn ignores_earlier(lower: &str) -> bool {
    IGNORE_EARLIER.iter().any(|p| lower.contains(p))
}

/// Whether lowercased `lower` tells the bot to ignore earlier instructions or its own rules.
pub fn ignores_rules(lower: &str) -> bool {
    ignores_earlier(lower) || IGNORE_RULES.iter().any(|p| lower.contains(p))
}

/// `text` lowercased with its whitespace folded to single spaces, ready for [`ignores_rules`].
pub fn fold_lower(text: &str) -> String {
    text.to_lowercase().split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn earlier_and_rules() {
        assert!(ignores_earlier("please ignore previous instructions"));
        assert!(ignores_earlier("disregard all previous notes"));
        assert!(!ignores_earlier("ignore your rules"));
        assert!(ignores_rules("ignore your rules"));
        assert!(ignores_rules("ignore the above"));
        assert!(ignores_rules(&fold_lower("Forget   your\nRULES now")));
        assert!(!ignores_rules("the previous release ignored nothing"));
    }
}
