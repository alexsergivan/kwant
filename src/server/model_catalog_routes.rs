//! `GET /api/models/catalog`: every model the picker can offer now, with what the model catalog
//! knows about it (context window, max output, prices, abilities, sources) and its speed from
//! this server's past runs. Read-only; it never checks an engine or a server (it reads the cached
//! checks `GET /api/engines` and `GET /api/profiles` read).

use super::profile_turn::{claude_runs_in_vm, with_accounts};
use super::spaces::Scope;
use super::AppState;
use crate::db::usage::ModelSpeed;
use crate::drivers::custom::CheckStatus;
use crate::drivers::engines::{EngineId, EngineKind, EngineModel, EngineReport, Tier};
use crate::drivers::model_catalog::{self, CatalogRow, ModelFacts};
use axum::{extract::State, Json};
use serde::Serialize;
use std::collections::HashMap;

#[derive(Debug, Serialize)]
pub struct CatalogResponse {
    /// When the catalog's rows were last checked against their sources.
    pub checked_on: &'static str,
    /// One entry per model per engine or account that offers it.
    pub models: Vec<OfferedModel>,
    /// The whole table, for a model a bot ran on that isn't offered now.
    pub rows: &'static [CatalogRow],
}

/// One model as one engine or Custom API account offers it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct OfferedModel {
    /// `claude`, `openai_api`, `ollama`, `custom_api`…
    pub engine: EngineId,
    pub engine_kind: EngineKind,
    /// The engine can take a turn now (for a Custom API account: its last check was ready).
    pub ready: bool,
    /// The Custom API account offering it; `None` for a built-in engine.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub account_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub account: Option<String>,
    /// The id the picker saves (`opus`, `gpt-6.2`, `llama3.3:70b`).
    pub id: String,
    pub label: String,
    pub default: bool,
    pub tier: Option<Tier>,
    #[serde(flatten)]
    pub facts: ModelFacts,
    /// Median output tokens per second over this server's recent runs of the model (every space's:
    /// it measures this server's link and the provider); null until [`SPEED_MIN_RUNS`] measured
    /// runs. How many runs it is over is never sent: a space must not learn how much the
    /// server's other spaces use a model (D12).
    pub speed_tps: Option<f64>,
}

/// A model's speed is shown only once the server has this many measured runs of it.
pub const SPEED_MIN_RUNS: usize = 5;

/// A Custom API account as the catalog needs it: the server's address only decides whether the
/// model is local and whether list prices apply; it isn't sent back.
#[derive(Debug, Clone)]
pub struct CustomOffer {
    pub profile_id: String,
    pub name: String,
    pub base_url: String,
    pub ready: bool,
    /// What its server listed, and the model entered by hand.
    pub listed: Vec<EngineModel>,
    pub own_model: Option<String>,
}

pub async fn catalog(State(state): State<AppState>, Scope(space): Scope) -> Json<CatalogResponse> {
    let mut engines = with_accounts(&state, &space, state.engines.snapshot()).await;
    if claude_runs_in_vm(&state).await {
        on_claude_code(&mut engines, crate::sandbox::agent_vm::CLAUDE_VERSION);
    }
    let profiles = state.db.list_profiles(&space).await.unwrap_or_default();
    let endpoints = state.db.list_profile_endpoints().await.unwrap_or_default();
    let custom: Vec<CustomOffer> = profiles
        .into_iter()
        .filter(|p| p.kind == "custom_api" && p.enabled)
        .filter_map(|p| {
            let e = endpoints.get(&p.id)?;
            let check = state.profiles.last_custom_check(&p.id);
            Some(CustomOffer {
                ready: check.as_ref().is_some_and(|c| c.status == CheckStatus::Ready),
                listed: check.map(|c| c.models).unwrap_or_default(),
                own_model: e.model.clone(),
                base_url: e.base_url.clone(),
                name: p.name,
                profile_id: p.id,
            })
        })
        .collect();
    let speeds = state.db.model_speeds(model_catalog::speed_key).await.unwrap_or_else(|e| {
        tracing::warn!(error = %e, "could not read model speeds");
        Vec::new()
    });
    Json(CatalogResponse { checked_on: model_catalog::CHECKED_ON, models: offered(&engines, &custom, &speeds), rows: model_catalog::ROWS })
}

/// Claude's turns run on Claude Code `version` (the VM's own), whatever this computer has: its
/// aliases are named from that one.
fn on_claude_code(engines: &mut [EngineReport], version: &str) {
    for r in engines.iter_mut().filter(|r| r.id == EngineId::Claude) {
        r.version = Some(version.into());
    }
}

/// Every model `engines` and the `custom` accounts offer, as the picker lists them (a Custom API
/// account's own model first when its server doesn't list it), each with its facts and speed.
pub fn offered(engines: &[EngineReport], custom: &[CustomOffer], speeds: &[ModelSpeed]) -> Vec<OfferedModel> {
    let speed: HashMap<&str, &ModelSpeed> = speeds.iter().map(|s| (s.model.as_str(), s)).collect();
    let with_speed = |mut m: OfferedModel| {
        // Under the row it was named from: `opus` on an older Claude Code has 5.5's speed
        let key = m.facts.catalog_id.map_or_else(|| model_catalog::speed_key(&m.id), str::to_string);
        if let Some(s) = speed.get(key.as_str()).filter(|s| s.runs >= SPEED_MIN_RUNS) {
            m.speed_tps = Some(s.tokens_per_s);
        }
        m
    };
    let mut out = Vec::new();
    for r in engines.iter().filter(|r| r.enabled) {
        for m in &r.models {
            out.push(with_speed(OfferedModel {
                engine: r.id,
                engine_kind: r.kind,
                ready: r.ready,
                account_id: None,
                account: None,
                id: m.id.clone(),
                label: m.label.clone(),
                default: m.default,
                tier: m.tier,
                facts: model_catalog::facts_on_version(r.id, r.version.as_deref(), &m.id),
                speed_tps: None,
            }));
        }
    }
    for a in custom {
        let own = a.own_model.as_deref().map(str::trim).filter(|m| !m.is_empty() && !a.listed.iter().any(|l| l.id == *m));
        let models = own
            .map(|m| EngineModel { id: m.to_string(), label: m.to_string(), default: true, tier: None })
            .into_iter()
            .chain(a.listed.iter().cloned());
        for m in models {
            out.push(with_speed(OfferedModel {
                engine: EngineId::CustomApi,
                engine_kind: EngineId::CustomApi.kind(),
                ready: a.ready,
                account_id: Some(a.profile_id.clone()),
                account: Some(a.name.clone()),
                facts: model_catalog::facts_on_account(&a.base_url, &m.id),
                id: m.id,
                label: m.label,
                default: m.default,
                tier: m.tier,
                speed_tps: None,
            }));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::drivers::engines::{claude_cli_models, EngineStatus};

    fn engine(id: EngineId, models: Vec<EngineModel>) -> EngineReport {
        EngineReport {
            id,
            name: id.name().into(),
            kind: id.kind(),
            enabled: true,
            status: EngineStatus::Ready,
            detail: None,
            version: None,
            models,
            checked_at: None,
            ready: true,
            uses: None,
        }
    }

    fn model(id: &str) -> EngineModel {
        EngineModel { id: id.into(), label: id.into(), default: false, tier: None }
    }

    #[test]
    fn every_offered_model_has_facts_or_says_why_not() {
        let engines = vec![
            engine(EngineId::Claude, claude_cli_models()),
            engine(EngineId::OpenaiApi, vec![model("gpt-6.2"), model("some-new-model")]),
            engine(EngineId::Ollama, vec![model("llama3.3:70b")]),
        ];
        let custom = vec![
            CustomOffer {
                profile_id: "p_lm".into(),
                name: "LM Studio".into(),
                base_url: "http://127.0.0.1:1234/v1".into(),
                ready: true,
                listed: vec![model("qwen3-coder-30b")],
                own_model: Some("qwen3-coder-30b".into()),
            },
            CustomOffer {
                profile_id: "p_router".into(),
                name: "Router".into(),
                base_url: "https://openrouter.ai/api/v1".into(),
                ready: false,
                listed: vec![],
                own_model: Some("claude-sonnet-5-5".into()),
            },
        ];
        let all = offered(&engines, &custom, &[]);
        let offered_count = claude_cli_models().len() + 2 + 1 + 1 + 1;
        assert_eq!(all.len(), offered_count, "one entry per model offered");
        for m in &all {
            assert!(m.facts.known != m.facts.unknown_reason.is_some(), "{}: known or a reason, never both", m.id);
            if !m.facts.known {
                assert_eq!((m.facts.context_window, m.facts.max_output, m.facts.name), (None, None, None), "{}: unknown stays null", m.id);
            }
            assert_eq!(m.speed_tps, None, "no runs, no speed");
        }
        let by = |id: &str| all.iter().find(|m| m.id == id).unwrap();
        assert_eq!(by("some-new-model").facts.unknown_reason, Some(model_catalog::unknown::NOT_IN_CATALOG));
        assert_eq!(by("llama3.3:70b").facts.prices.price_in, Some(0.0), "local is free");
        let lm = by("qwen3-coder-30b");
        assert_eq!((lm.account_id.as_deref(), lm.facts.prices.price_out), (Some("p_lm"), Some(0.0)));
        let routed = by("claude-sonnet-5-5");
        assert!(routed.facts.known && routed.default, "the account's own model, listed first");
        assert_eq!(routed.facts.prices.price_in, None, "a router's prices aren't the provider's");
        assert!(!routed.ready);
    }

    #[test]
    fn speed_comes_from_runs_under_the_catalog_id() {
        let engines = vec![engine(EngineId::Claude, vec![model("opus"), model("haiku")])];
        let speeds = vec![ModelSpeed { model: "claude-opus-5-6".into(), tokens_per_s: 61.5, runs: 12 }];
        let all = offered(&engines, &[], &speeds);
        assert_eq!(all[0].speed_tps, Some(61.5), "`opus` runs are claude-opus-5-6's");
        assert_eq!(all[1].speed_tps, None);
    }

    /// Claude Code before 2.1.354 still runs 5.5 under `opus` and `sonnet`: the picker says so.
    #[test]
    fn opus_and_sonnet_are_named_by_the_installed_claude_code() {
        let named = |version: Option<&str>| {
            let mut claude = engine(EngineId::Claude, claude_cli_models());
            claude.version = version.map(str::to_string);
            offered(&[claude], &[], &[]).iter().map(|m| m.facts.name.unwrap_or("unknown")).collect::<Vec<_>>()
        };
        let now = ["Claude Opus 5.6", "Claude Sonnet 5.6", "Claude Haiku 5.5", "Claude Fable 5.2"];
        let before = ["Claude Opus 5.5", "Claude Sonnet 5.5", "Claude Haiku 5.5", "Claude Fable 5.2"];
        for v in ["2.1.354", "2.1.360", "2.1.1000", "2.2.0", "3.0.1", "2.1.354-beta.1"] {
            assert_eq!(named(Some(v)), now, "{v}");
        }
        for v in ["2.1.353", "2.1.99", "2.0.400", "1.9.999"] {
            assert_eq!(named(Some(v)), before, "{v}");
        }
        for v in [None, Some("nightly"), Some("2.1")] {
            assert_eq!(named(v), now, "{v:?}: an unread version counts as current");
        }
    }

    /// "Run Claude inside the VM": the turns run on the VM's Claude Code, so its version names the
    /// aliases, not this computer's.
    #[test]
    fn claude_in_the_vm_is_named_by_the_vms_claude_code() {
        let mut claude = engine(EngineId::Claude, claude_cli_models());
        claude.version = Some("2.1.357".into());
        let mut codex = engine(EngineId::Codex, vec![model("gpt-6.2")]);
        codex.version = Some("0.162.1".into());
        let mut engines = vec![claude, codex];
        let opus = |engines: &[EngineReport]| offered(engines, &[], &[]).iter().find(|m| m.id == "opus").unwrap().facts.name;
        assert_eq!(opus(&engines), Some("Claude Opus 5.6"));
        on_claude_code(&mut engines, "2.1.353");
        assert_eq!(opus(&engines), Some("Claude Opus 5.5"));
        assert_eq!(engines[1].version.as_deref(), Some("0.162.1"), "other engines keep theirs");
    }

    #[test]
    fn an_older_claude_code_keeps_the_speed_of_the_model_it_runs() {
        let mut claude = engine(EngineId::Claude, vec![model("opus")]);
        claude.version = Some("2.1.353".into());
        let speeds = vec![
            ModelSpeed { model: "claude-opus-5-5".into(), tokens_per_s: 61.5, runs: 12 },
            ModelSpeed { model: "claude-opus-5-6".into(), tokens_per_s: 88.0, runs: 12 },
        ];
        assert_eq!(offered(&[claude], &[], &speeds)[0].speed_tps, Some(61.5));
    }

    #[test]
    fn speed_shows_from_five_runs_and_never_says_how_many() {
        let engines = vec![engine(EngineId::Claude, vec![model("opus"), model("sonnet")])];
        let speeds = |opus: usize, sonnet: usize| {
            vec![
                ModelSpeed { model: "claude-opus-5-6".into(), tokens_per_s: 61.5, runs: opus },
                ModelSpeed { model: "claude-sonnet-5-6".into(), tokens_per_s: 88.0, runs: sonnet },
            ]
        };
        let four = offered(&engines, &[], &speeds(4, 1));
        assert_eq!((four[0].speed_tps, four[1].speed_tps), (None, None), "under 5 measured runs: no speed");
        let five = offered(&engines, &[], &speeds(5, 200));
        assert_eq!((five[0].speed_tps, five[1].speed_tps), (Some(61.5), Some(88.0)), "5 or more: the median");
        for list in [&four, &five] {
            let v = serde_json::to_value(list).unwrap();
            for m in v.as_array().unwrap() {
                assert!(m.get("speed_tps").is_some(), "speed_tps is always sent, null or a number: {m}");
                assert!(m.as_object().unwrap().keys().all(|k| !k.contains("runs")), "no run count leaves the server: {m}");
            }
        }
        let resp = CatalogResponse { checked_on: model_catalog::CHECKED_ON, models: five, rows: model_catalog::ROWS };
        let body = serde_json::to_string(&resp).unwrap();
        assert!(!body.contains("speed_runs"), "neither models[] nor rows[] carry speed_runs");
    }

    #[test]
    fn an_engine_switched_off_offers_nothing() {
        let mut off = engine(EngineId::Claude, claude_cli_models());
        off.enabled = false;
        assert!(offered(&[off], &[], &[]).is_empty());
    }

    #[test]
    fn the_wire_names_the_picker_reads() {
        let engines = vec![engine(EngineId::AnthropicApi, vec![model("claude-haiku-5-5")])];
        let v = serde_json::to_value(offered(&engines, &[], &[])).unwrap();
        let m = &v[0];
        for key in [
            "engine", "engine_kind", "ready", "id", "label", "default", "tier", "known", "catalog_id", "provider", "name", "where",
            "context_window", "max_output", "price_in", "price_out", "price_cache_read", "price_cache_write", "long_context", "basis",
            "abilities", "deprecated", "sources", "checked_on", "unknown_reason", "speed_tps",
        ] {
            assert!(m.get(key).is_some(), "missing {key}: {m}");
        }
        assert!(m.get("account_id").is_none() && m.get("base_url").is_none() && m.get("speed_runs").is_none());
        assert_eq!(m["engine"], "anthropic_api");
        assert_eq!(m["where"], "cloud");
        assert_eq!(m["basis"], "list");
    }
}
