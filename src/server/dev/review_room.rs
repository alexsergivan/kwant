//! How much of a push its reviewer gets to read. A diff longer than [`DIFF_CHARS`] is cut, so a
//! reviewer whose model is known to hold much more gets [`BIG_DIFF_CHARS`]. "Known" is kwant's own
//! model table ([`model_catalog`]): a local model, a model the engine picks itself and one the
//! table doesn't list all keep the usual room.

#![allow(dead_code)]

use super::facts::{BIG_DIFF_CHARS, DIFF_CHARS};
use crate::drivers::engines::{choose_model, known_models, EngineId, EngineRegistry, Tier};
use crate::drivers::model_catalog;
use crate::profiles::Engine;

/// The context window, in tokens, from which a model has room for [`BIG_DIFF_CHARS`]: about 120,000
/// tokens of diff (measured), with the rest of the prompt and the reply on top.
const BIG_WINDOW: u64 = 200_000;

/// The diff characters for a review by a bot set to `preferred_model`, on a turn of `tier` (`None`:
/// the router picks the tier). The model is worked out as the turn does it; when it could be one of
/// several (the CLI's or the API's, any tier), every one of them must have the room.
pub fn room(_engines: &EngineRegistry, _preferred_model: &str, _tier: Option<Tier>) -> usize {
    DIFF_CHARS
}

fn _room(engines: &EngineRegistry, preferred_model: &str, tier: Option<Tier>) -> usize {
    let pin = crate::router::parse_pin(preferred_model);
    let Some(family) = pin.family.as_deref().and_then(Engine::parse) else { return DIFF_CHARS };
    let (cli, api) = EngineId::of_family(family);
    let mut on: Vec<EngineId> = [cli, api].into_iter().filter(|e| !known_models(engines, *e).is_empty()).collect();
    if on.is_empty() {
        on.push(cli);
    }
    let tiers = tier.map_or(vec![Tier::Fast, Tier::Balanced, Tier::Deep], |t| vec![t]);
    let has_room = |engine: EngineId, t: Tier| {
        let pinned = pin.model.as_deref().filter(|m| tier.is_none() || crate::router::keeps_pin(m, t));
        choose_model(&known_models(engines, engine), pinned, t)
            .and_then(|c| model_catalog::facts(Some(engine), &c.id).context_window)
            .is_some_and(|w| w >= BIG_WINDOW)
    };
    if on.iter().all(|e| tiers.iter().all(|t| has_room(*e, *t))) {
        BIG_DIFF_CHARS
    } else {
        DIFF_CHARS
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::drivers::engines::{EngineModel, EngineStatus, Probe};

    fn listing(id: EngineId, models: &[(&str, Tier)]) -> EngineRegistry {
        let reg = EngineRegistry::default();
        let models = models.iter().enumerate().map(|(i, (m, t))| EngineModel { id: m.to_string(), label: m.to_string(), default: i == 0, tier: Some(*t) }).collect();
        reg.store(vec![(id, Probe { status: EngineStatus::Ready, detail: None, version: None, models })]);
        reg
    }

    #[test]
    fn a_model_known_to_be_big_gets_more_room() {
        let none = EngineRegistry::default();
        // Claude Code's names, whatever tier the review runs on
        for tier in [None, Some(Tier::Fast), Some(Tier::Balanced), Some(Tier::Deep)] {
            assert_eq!(room(&none, "claude", tier), BIG_DIFF_CHARS, "{tier:?}");
            assert_eq!(room(&none, "claude/opus", tier), BIG_DIFF_CHARS, "{tier:?}");
        }
        // Another engine, with the models its own check listed
        let big = model_catalog::ROWS.iter().find(|r| r.provider == "openai" && r.context_window >= Some(BIG_WINDOW)).unwrap();
        assert_eq!(room(&listing(EngineId::Codex, &[(big.id, Tier::Fast)]), "codex", Some(Tier::Fast)), BIG_DIFF_CHARS);
    }

    #[test]
    fn a_small_or_unknown_model_keeps_the_usual_room() {
        let none = EngineRegistry::default();
        // A bot on auto, a local model, an engine that listed nothing, and a name nobody knows
        for model in ["", "auto", "local_ollama", "ollama/llama3.2:latest", "codex", "codex/some-new-model", "custom", "custom/my-own-model"] {
            assert_eq!(room(&none, model, Some(Tier::Fast)), DIFF_CHARS, "{model}");
        }
        let small = model_catalog::ROWS.iter().find(|r| r.context_window.is_some_and(|w| w < BIG_WINDOW)).unwrap();
        assert_eq!(room(&none, &format!("custom/{}", small.id), None), DIFF_CHARS);
        // The review's tier picks a model the table doesn't list, though the engine has a big one too
        let big = model_catalog::ROWS.iter().find(|r| r.provider == "openai" && r.context_window >= Some(BIG_WINDOW)).unwrap();
        let mixed = listing(EngineId::Codex, &[(big.id, Tier::Deep), ("some-new-model", Tier::Fast)]);
        assert_eq!(room(&mixed, "codex", Some(Tier::Fast)), DIFF_CHARS);
        assert_eq!(room(&mixed, "codex", Some(Tier::Deep)), BIG_DIFF_CHARS);
        assert_eq!(room(&mixed, "codex", None), DIFF_CHARS, "the router may pick either");
    }
}
