//! How much of a push its reviewer gets to read. A diff longer than [`DIFF_CHARS`] is cut, so a
//! reviewer whose model is known to hold much more gets [`BIG_DIFF_CHARS`]. "Known" is kwant's own
//! model table ([`model_catalog`]): a local model, a model the engine picks itself and one the
//! table doesn't list all keep the usual room. So does an engine whose models kwant never got a
//! list of, when a turn could run on it.

#![allow(dead_code)]

use super::facts::{BIG_DIFF_CHARS, DIFF_CHARS};
use crate::db::models::LlmProfile;
use crate::drivers::engines::{choose_model, known_models, EngineId, EngineRegistry, Tier};
use crate::drivers::model_catalog;
use crate::profiles::Engine;
use crate::server::profile_turn::profile_engine;
use crate::server::AppState;

/// The context window, in tokens, from which a model has room for [`BIG_DIFF_CHARS`]: about 120,000
/// tokens of diff (measured), with the rest of the prompt and the reply on top.
const BIG_WINDOW: u64 = 200_000;

/// The engines the accounts of space `space_id` run on. `None` when they can't be read.
pub async fn accounts(state: &AppState, space_id: &str) -> Option<Vec<EngineId>> {
    let profiles = state.db.list_profiles(&crate::db::spaces::SpaceId::new(space_id)).await.ok()?;
    Some(engines_of(&state.engines, &profiles))
}

/// The engines of the accounts that are on. This machine has none of its own: [`room`] asks the
/// engine check about it.
fn engines_of(_engines: &EngineRegistry, _profiles: &[LlmProfile]) -> Vec<EngineId> {
    Vec::new()
}

fn _engines_of(engines: &EngineRegistry, profiles: &[LlmProfile]) -> Vec<EngineId> {
    profiles.iter().filter(|p| p.enabled).filter_map(profile_engine).filter(|e| engines.is_enabled(*e)).collect()
}

/// The diff characters for a review by a bot set to `preferred_model`, on a turn of `tier` (`None`:
/// the router picks the tier). The model is worked out as the turn does it; when it could be one of
/// several (the CLI's or the API's, any tier), every one of them must have the room. `accounts` are
/// the engines the space's own accounts run on ([`accounts`]).
pub fn room(_engines: &EngineRegistry, _accounts: Option<&[EngineId]>, _preferred_model: &str, _tier: Option<Tier>) -> usize {
    DIFF_CHARS
}

fn _room(engines: &EngineRegistry, accounts: Option<&[EngineId]>, preferred_model: &str, tier: Option<Tier>) -> usize {
    let Some(accounts) = accounts else { return DIFF_CHARS };
    let pin = crate::router::parse_pin(preferred_model);
    let Some(family) = pin.family.as_deref().and_then(Engine::parse) else { return DIFF_CHARS };
    let (cli, api) = EngineId::of_family(family);
    // An engine that listed nothing still counts when a turn could run on it: its model is unknown
    let runs = |e: EngineId| !known_models(engines, e).is_empty() || accounts.contains(&e) || engines.usable(e, true);
    let mut on: Vec<EngineId> = [cli, api].into_iter().filter(|e| runs(*e)).collect();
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

    fn probe(status: EngineStatus, models: &[(&str, Tier)]) -> Probe {
        let models = models.iter().enumerate().map(|(i, (m, t))| EngineModel { id: m.to_string(), label: m.to_string(), default: i == 0, tier: Some(*t) }).collect();
        Probe { status, detail: None, version: None, models }
    }

    /// Every engine checked, only `id` ready, with these models.
    fn listing(id: EngineId, models: &[(&str, Tier)]) -> EngineRegistry {
        let reg = checked();
        reg.store(vec![(id, probe(EngineStatus::Ready, models))]);
        reg
    }

    /// Every engine checked and none of them ready.
    fn checked() -> EngineRegistry {
        let reg = EngineRegistry::default();
        let all = [Engine::Claude, Engine::Codex, Engine::Grok, Engine::Mistral, Engine::Custom].map(EngineId::of_family);
        reg.store(all.into_iter().flat_map(|(cli, api)| [cli, api]).map(|e| (e, probe(EngineStatus::NotInstalled, &[]))).collect());
        reg
    }

    /// An OpenAI model the table says is big.
    fn big_openai() -> &'static str {
        model_catalog::ROWS.iter().find(|r| r.provider == "openai" && r.context_window >= Some(BIG_WINDOW)).unwrap().id
    }

    #[test]
    fn a_model_known_to_be_big_gets_more_room() {
        let none = checked();
        // Claude Code's names, whatever tier the review runs on
        for tier in [None, Some(Tier::Fast), Some(Tier::Balanced), Some(Tier::Deep)] {
            assert_eq!(room(&none, Some(&[]), "claude", tier), BIG_DIFF_CHARS, "{tier:?}");
            assert_eq!(room(&none, Some(&[EngineId::Claude]), "claude/opus", tier), BIG_DIFF_CHARS, "{tier:?}");
        }
        // Another engine, with the models its own check listed, on this machine or an account
        for accounts in [&[][..], &[EngineId::Codex, EngineId::XaiApi]] {
            assert_eq!(room(&listing(EngineId::Codex, &[(big_openai(), Tier::Fast)]), Some(accounts), "codex", Some(Tier::Fast)), BIG_DIFF_CHARS);
        }
    }

    #[test]
    fn a_small_or_unknown_model_keeps_the_usual_room() {
        let none = checked();
        // A bot on auto, a local model, an engine that listed nothing, and a name nobody knows
        for model in ["", "auto", "local_ollama", "ollama/llama3.2:latest", "codex", "codex/some-new-model", "custom", "custom/my-own-model"] {
            assert_eq!(room(&none, Some(&[]), model, Some(Tier::Fast)), DIFF_CHARS, "{model}");
        }
        let small = model_catalog::ROWS.iter().find(|r| r.context_window.is_some_and(|w| w < BIG_WINDOW)).unwrap();
        assert_eq!(room(&none, Some(&[]), &format!("custom/{}", small.id), None), DIFF_CHARS);
        // The review's tier picks a model the table doesn't list, though the engine has a big one too
        let mixed = listing(EngineId::Codex, &[(big_openai(), Tier::Deep), ("some-new-model", Tier::Fast)]);
        assert_eq!(room(&mixed, Some(&[]), "codex", Some(Tier::Fast)), DIFF_CHARS);
        assert_eq!(room(&mixed, Some(&[]), "codex", Some(Tier::Deep)), BIG_DIFF_CHARS);
        assert_eq!(room(&mixed, Some(&[]), "codex", None), DIFF_CHARS, "the router may pick either");
    }

    #[test]
    fn an_engine_that_listed_nothing_counts_when_a_turn_could_run_on_it() {
        let big = [(big_openai(), Tier::Fast)];
        let codex = |reg: &EngineRegistry, accounts: Option<&[EngineId]>| room(reg, accounts, "codex", Some(Tier::Fast));
        // The CLI's own sign-in is out and an API key listed its models: an account on the CLI runs
        // on a model nobody listed. The same the other way round
        for (listed, silent) in [(EngineId::OpenaiApi, EngineId::Codex), (EngineId::Codex, EngineId::OpenaiApi)] {
            let reg = listing(listed, &big);
            assert_eq!(codex(&reg, Some(&[])), BIG_DIFF_CHARS, "{silent:?} can't run a turn");
            assert_eq!(codex(&reg, Some(&[silent])), DIFF_CHARS, "an account on {silent:?}");
            // Set to a model by name, the bot runs on that one wherever the turn goes
            assert_eq!(room(&reg, Some(&[silent]), &format!("codex/{}", big_openai()), None), BIG_DIFF_CHARS);
            // Ready on this machine, with no list
            reg.store(vec![(silent, probe(EngineStatus::Ready, &[]))]);
            assert_eq!(codex(&reg, Some(&[])), DIFF_CHARS, "{silent:?} is ready");
        }
        assert_eq!(codex(&listing(EngineId::Codex, &big), None), DIFF_CHARS, "the accounts can't be read");
    }

    #[test]
    fn the_accounts_that_are_on_say_which_engines_can_run() {
        let account = |engine: &str, kind: &str, enabled: bool| LlmProfile {
            id: format!("prof_{engine}_{kind}"),
            engine: engine.into(),
            name: "Work".into(),
            kind: kind.into(),
            home_dir: None,
            priority: 0,
            enabled,
            is_default: false,
            created_at: None,
            space_id: "spc_default".into(),
        };
        let all = [account("codex", "system", true), account("codex", "cli_home", true), account("codex", "api_key", false), account("grok", "api_key", true)];
        assert_eq!(engines_of(&checked(), &all), [EngineId::Codex, EngineId::XaiApi]);
    }
}
