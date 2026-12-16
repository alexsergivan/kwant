//! What a planned part of the work runs on: a model tier and, apart from it, a reasoning effort.
//! The bot that plans runs on the deepest model; a part it hands out is already thought through, so
//! a small model can do a clear one with more effort, and the deepest a hard one with little.

use super::tags::mention_handle;
use crate::drivers::engines::Tier;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RunsOn {
    pub tier: Tier,
    pub effort: &'static str,
}

impl RunsOn {
    /// `tier` at the effort a planned part needs on it.
    fn planned(tier: Tier) -> Self {
        RunsOn { tier, effort: if tier == Tier::Deep { "low" } else { "medium" } }
    }

    /// What `name`'s part `brief` runs on: what the bot that planned it wrote in brackets ("@Ann
    /// (fast, high): …", or first in a `delegate` task), else the balanced tier, or the deepest when
    /// the part asks for depth in so many words. The fast tier is never a guess.
    pub fn of_part(brief: &str, name: &str) -> Self {
        let tag = format!("@{}", mention_handle(name));
        brief
            .match_indices('(')
            .filter(|(i, _)| {
                let before = brief[..*i].trim_end();
                let word = before.rsplit(char::is_whitespace).next().unwrap_or_default();
                before.is_empty() || word.trim_matches(['*', '_', '`']).eq_ignore_ascii_case(&tag)
            })
            .find_map(|(i, _)| in_brackets(&brief[i..]))
            .map(|(said, _)| said)
            .unwrap_or_else(|| {
                RunsOn::planned(if super::fallback::brief_effort(brief) == "high" { Tier::Deep } else { Tier::Balanced })
            })
    }

    /// The effort for the model the part got. Not every account has a model of each tier, and a
    /// pinned one stays: on another model the effort alone says how hard the part is.
    pub fn effort_on(self, model: Option<Tier>) -> &'static str {
        if model == Some(self.tier) { self.effort } else { self.tier.as_effort() }
    }
}

/// `text` without a "(fast, high)" it starts with, for a task's title.
pub fn without_brackets(text: &str) -> &str {
    in_brackets(text).map_or(text, |(_, rest)| rest)
}

/// The "(tier)" or "(tier, effort)" `text` starts with, and the rest. Any other word in the brackets
/// makes them the person's or the bot's own words.
fn in_brackets(text: &str) -> Option<(RunsOn, &str)> {
    let (inside, rest) = text.strip_prefix('(')?.split_once(')')?;
    let inside = inside.to_lowercase();
    let mut words = inside.split([',', ' ']).filter(|w| !w.is_empty());
    let tier = match words.next()? {
        "fast" => Tier::Fast,
        "balanced" => Tier::Balanced,
        "deep" => Tier::Deep,
        _ => return None,
    };
    let effort = match words.next() {
        Some(e) => ["low", "medium", "high", "xhigh"].into_iter().find(|k| *k == e)?,
        None => RunsOn::planned(tier).effort,
    };
    words.next().is_none().then_some((RunsOn { tier, effort }, rest))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn on(tier: Tier, effort: &'static str) -> RunsOn {
        RunsOn { tier, effort }
    }

    #[test]
    fn the_planner_says_what_a_part_runs_on() {
        for (brief, want) in [
            ("@ann (fast, high): rename the button", on(Tier::Fast, "high")),
            ("- **@Ann** (balanced, low) write the intro", on(Tier::Balanced, "low")),
            ("(deep, xhigh) find the leak", on(Tier::Deep, "xhigh")),
            // The tier alone: the effort a planned part needs on it
            ("@Ann (fast): rename the button", on(Tier::Fast, "medium")),
            ("@Ann (deep): the migration", on(Tier::Deep, "low")),
            // Each teammate on a shared line gets its own
            ("@Bob (deep) and @Ann (fast), the export", on(Tier::Fast, "medium")),
        ] {
            assert_eq!(RunsOn::of_part(brief, "Ann"), want, "{brief}");
        }
    }

    #[test]
    fn other_brackets_are_words_and_the_part_is_rated() {
        for brief in ["@Ann (fast please): the button", "@Ann (the new page): the button", "@Ann the (fast, high) row", "@Ann (fast, quick)", "@Ann ("] {
            assert_eq!(RunsOn::of_part(brief, "Ann"), on(Tier::Balanced, "medium"), "{brief}");
        }
        assert_eq!(RunsOn::of_part("@Ann find the root cause of the crash", "Ann"), on(Tier::Deep, "low"));
        assert_eq!(without_brackets("(fast, high): Rename"), ": Rename");
        assert_eq!(without_brackets("(new) Rename"), "(new) Rename");
    }

    #[test]
    fn on_another_model_the_effort_says_how_hard_the_part_is() {
        let hard = on(Tier::Deep, "low");
        assert_eq!(hard.effort_on(Some(Tier::Deep)), "low");
        // A bot pinned to Sonnet, or an account with one model: a hard part isn't done at low effort
        assert_eq!(hard.effort_on(Some(Tier::Balanced)), "high");
        assert_eq!(hard.effort_on(None), "high");
        assert_eq!(on(Tier::Fast, "xhigh").effort_on(Some(Tier::Deep)), "low");
    }
}
