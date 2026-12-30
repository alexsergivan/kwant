//! What kwant knows about each model it can offer: context window, max output, list prices,
//! abilities. A checked-in table, never scraped at run time and never fetched from a paid API.
//! Each row names the pages its numbers come from and the day they were checked.
//!
//! A model with no row stays an explicit unknown: every fact `None`, never a guess from a
//! similar name. Local models (Ollama, a Custom API account on this machine or a private
//! network) cost nothing per token; their other facts are unknown.

use super::engines::EngineId;
use super::TurnUsage;
use serde::Serialize;

/// The day the rows below were checked against their sources; a row added later has its own day.
pub const CHECKED_ON: &str = "2026-12-03";

/// Where Claude Code's own model aliases point (`opus` → Opus 5.6 …).
pub const CLAUDE_CODE_ALIASES_SOURCE: &str = "https://code.claude.com/docs/en/model-config.md";

/// Claude Code's aliases and the model each one runs, per [`CLAUDE_CODE_ALIASES_SOURCE`].
/// `default` is missing on purpose: it depends on the account.
const CLAUDE_CODE_ALIASES: [(&str, &str); 4] = [
    ("opus", "claude-opus-5-6"),
    ("sonnet", "claude-sonnet-5-6"),
    ("haiku", "claude-haiku-5-5"),
    ("fable", "claude-fable-5-2"),
];

/// The first Claude Code whose `opus` and `sonnet` run 5.6 (same source, its version history).
const ALIASES_RUN_5_6_FROM: [u32; 3] = [2, 1, 354];

/// What those two aliases run on an older Claude Code. Versions before 5.5 aren't kept.
const OLDER_CLAUDE_CODE_ALIASES: [(&str, &str); 2] = [("opus", "claude-opus-5-5"), ("sonnet", "claude-sonnet-5-5")];

/// What a model can do. `None` when its sources don't say.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Abilities {
    pub vision: Option<bool>,
    pub tools: Option<bool>,
    pub reasoning: Option<bool>,
    pub web: Option<bool>,
}

impl Abilities {
    const UNKNOWN: Abilities = Abilities { vision: None, tools: None, reasoning: None, web: None };
}

/// Higher prices for a call whose prompt (fresh + cache read + cache write) is over `over`
/// tokens. The whole call pays them; earlier calls keep their own prices.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct LongContext {
    pub over: u64,
    pub price_in: f64,
    pub price_out: f64,
    pub price_cache_read: Option<f64>,
    pub price_cache_write: Option<f64>,
}

/// One model as its provider publishes it. Prices are USD per 1M tokens; cache write is the
/// 5-minute write where a provider has several.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct CatalogRow {
    pub id: &'static str,
    /// Other ids the provider serves the same model under (dated ids, `-latest`).
    pub aliases: &'static [&'static str],
    pub provider: &'static str,
    pub name: &'static str,
    pub context_window: Option<u64>,
    pub max_output: Option<u64>,
    pub price_in: Option<f64>,
    pub price_out: Option<f64>,
    pub price_cache_read: Option<f64>,
    pub price_cache_write: Option<f64>,
    pub long_context: Option<LongContext>,
    pub abilities: Abilities,
    /// The provider has announced its retirement.
    pub deprecated: bool,
    pub sources: &'static [&'static str],
    pub checked_on: &'static str,
}

/// Every row. Keep ids lower case; see the tests for the rules a new row must pass.
pub static ROWS: &[CatalogRow] = &[
    CatalogRow {
        id: "claude-fable-5-2",
        aliases: &[],
        provider: "anthropic",
        name: "Claude Fable 5.2",
        context_window: Some(1_000_000),
        max_output: Some(128_000),
        price_in: Some(8.0),
        price_out: Some(40.0),
        price_cache_read: Some(0.2),
        price_cache_write: Some(10.0),
        long_context: None,
        abilities: Abilities { vision: Some(true), tools: Some(true), reasoning: Some(true), web: Some(true) },
        deprecated: false,
        sources: &["https://platform.claude.com/docs/en/about-claude/models/overview.md", "https://platform.claude.com/docs/en/about-claude/pricing.md"],
        checked_on: CHECKED_ON,
    },
    CatalogRow {
        id: "claude-fable-5-1",
        aliases: &[],
        provider: "anthropic",
        name: "Claude Fable 5.1",
        context_window: Some(1_000_000),
        max_output: Some(128_000),
        price_in: Some(10.0),
        price_out: Some(50.0),
        price_cache_read: Some(0.25),
        price_cache_write: Some(12.5),
        long_context: None,
        abilities: Abilities { vision: Some(true), tools: Some(true), reasoning: Some(true), web: Some(true) },
        deprecated: false,
        sources: &["https://platform.claude.com/docs/en/about-claude/models/overview.md", "https://platform.claude.com/docs/en/about-claude/pricing.md"],
        checked_on: CHECKED_ON,
    },
    CatalogRow {
        id: "claude-fable-5",
        aliases: &[],
        provider: "anthropic",
        name: "Claude Fable 5",
        context_window: Some(1_000_000),
        max_output: Some(128_000),
        price_in: Some(10.0),
        price_out: Some(50.0),
        price_cache_read: Some(1.0),
        price_cache_write: Some(12.5),
        long_context: None,
        abilities: Abilities { vision: Some(true), tools: Some(true), reasoning: Some(true), web: Some(true) },
        deprecated: false,
        sources: &["https://platform.claude.com/docs/en/about-claude/models/overview.md", "https://platform.claude.com/docs/en/about-claude/pricing.md"],
        checked_on: CHECKED_ON,
    },
    CatalogRow {
        id: "claude-opus-5-6",
        aliases: &[],
        provider: "anthropic",
        name: "Claude Opus 5.6",
        context_window: Some(1_000_000),
        max_output: Some(128_000),
        price_in: Some(4.0),
        price_out: Some(20.0),
        price_cache_read: Some(0.2),
        price_cache_write: Some(5.0),
        long_context: None,
        abilities: Abilities { vision: Some(true), tools: Some(true), reasoning: Some(true), web: Some(true) },
        deprecated: false,
        sources: &["https://platform.claude.com/docs/en/about-claude/models/overview.md", "https://platform.claude.com/docs/en/about-claude/pricing.md"],
        checked_on: "2026-12-23",
    },
    CatalogRow {
        id: "claude-opus-5-5",
        aliases: &[],
        provider: "anthropic",
        name: "Claude Opus 5.5",
        context_window: Some(1_000_000),
        max_output: Some(128_000),
        price_in: Some(4.0),
        price_out: Some(20.0),
        price_cache_read: Some(0.2),
        price_cache_write: Some(5.0),
        long_context: None,
        abilities: Abilities { vision: Some(true), tools: Some(true), reasoning: Some(true), web: Some(true) },
        deprecated: false,
        sources: &["https://platform.claude.com/docs/en/about-claude/models/overview.md", "https://platform.claude.com/docs/en/about-claude/pricing.md"],
        checked_on: CHECKED_ON,
    },
    CatalogRow {
        id: "claude-opus-5",
        aliases: &[],
        provider: "anthropic",
        name: "Claude Opus 5",
        context_window: Some(1_000_000),
        max_output: Some(128_000),
        price_in: Some(5.0),
        price_out: Some(25.0),
        price_cache_read: Some(0.5),
        price_cache_write: Some(6.25),
        long_context: None,
        abilities: Abilities { vision: Some(true), tools: Some(true), reasoning: Some(true), web: Some(true) },
        deprecated: false,
        sources: &["https://platform.claude.com/docs/en/about-claude/models/overview.md", "https://platform.claude.com/docs/en/about-claude/pricing.md"],
        checked_on: CHECKED_ON,
    },
    CatalogRow {
        id: "claude-opus-4-8",
        aliases: &[],
        provider: "anthropic",
        name: "Claude Opus 4.8",
        context_window: Some(1_000_000),
        max_output: Some(128_000),
        price_in: Some(5.0),
        price_out: Some(25.0),
        price_cache_read: Some(0.5),
        price_cache_write: Some(6.25),
        long_context: None,
        abilities: Abilities { vision: Some(true), tools: Some(true), reasoning: Some(true), web: Some(true) },
        deprecated: false,
        sources: &["https://platform.claude.com/docs/en/about-claude/models/overview.md", "https://platform.claude.com/docs/en/about-claude/pricing.md"],
        checked_on: CHECKED_ON,
    },
    CatalogRow {
        id: "claude-opus-4-7",
        aliases: &[],
        provider: "anthropic",
        name: "Claude Opus 4.7",
        context_window: Some(1_000_000),
        max_output: Some(128_000),
        price_in: Some(5.0),
        price_out: Some(25.0),
        price_cache_read: Some(0.5),
        price_cache_write: Some(6.25),
        long_context: None,
        abilities: Abilities { vision: Some(true), tools: Some(true), reasoning: Some(true), web: Some(true) },
        deprecated: false,
        sources: &["https://platform.claude.com/docs/en/about-claude/models/overview.md", "https://platform.claude.com/docs/en/about-claude/pricing.md"],
        checked_on: CHECKED_ON,
    },
    CatalogRow {
        id: "claude-opus-4-6",
        aliases: &[],
        provider: "anthropic",
        name: "Claude Opus 4.6",
        context_window: Some(1_000_000),
        max_output: Some(128_000),
        price_in: Some(5.0),
        price_out: Some(25.0),
        price_cache_read: Some(0.5),
        price_cache_write: Some(6.25),
        long_context: None,
        abilities: Abilities { vision: Some(true), tools: Some(true), reasoning: Some(true), web: Some(true) },
        deprecated: false,
        sources: &["https://platform.claude.com/docs/en/about-claude/models/overview.md", "https://platform.claude.com/docs/en/about-claude/pricing.md"],
        checked_on: CHECKED_ON,
    },
    CatalogRow {
        id: "claude-opus-4-5",
        aliases: &[],
        provider: "anthropic",
        name: "Claude Opus 4.5",
        context_window: Some(200_000),
        max_output: Some(64_000),
        price_in: Some(5.0),
        price_out: Some(25.0),
        price_cache_read: Some(0.5),
        price_cache_write: Some(6.25),
        long_context: None,
        abilities: Abilities { vision: Some(true), tools: Some(true), reasoning: Some(true), web: None },
        deprecated: false,
        sources: &["https://platform.claude.com/docs/en/about-claude/models/overview.md", "https://platform.claude.com/docs/en/about-claude/pricing.md"],
        checked_on: CHECKED_ON,
    },
    CatalogRow {
        id: "claude-sonnet-5-6",
        aliases: &[],
        provider: "anthropic",
        name: "Claude Sonnet 5.6",
        context_window: Some(1_000_000),
        max_output: Some(128_000),
        price_in: Some(2.0),
        price_out: Some(10.0),
        price_cache_read: Some(0.1),
        price_cache_write: Some(2.5),
        long_context: None,
        abilities: Abilities { vision: Some(true), tools: Some(true), reasoning: Some(true), web: Some(true) },
        deprecated: false,
        sources: &["https://platform.claude.com/docs/en/about-claude/models/overview.md", "https://platform.claude.com/docs/en/about-claude/pricing.md"],
        checked_on: "2026-12-23",
    },
    CatalogRow {
        id: "claude-sonnet-5-5",
        aliases: &[],
        provider: "anthropic",
        name: "Claude Sonnet 5.5",
        context_window: Some(1_000_000),
        max_output: Some(128_000),
        price_in: Some(2.0),
        price_out: Some(10.0),
        price_cache_read: Some(0.1),
        price_cache_write: Some(2.5),
        long_context: None,
        abilities: Abilities { vision: Some(true), tools: Some(true), reasoning: Some(true), web: Some(true) },
        deprecated: false,
        sources: &["https://platform.claude.com/docs/en/about-claude/models/overview.md", "https://platform.claude.com/docs/en/about-claude/pricing.md"],
        checked_on: CHECKED_ON,
    },
    CatalogRow {
        id: "claude-sonnet-5",
        aliases: &[],
        provider: "anthropic",
        name: "Claude Sonnet 5",
        context_window: Some(1_000_000),
        max_output: Some(128_000),
        price_in: Some(2.0),
        price_out: Some(10.0),
        price_cache_read: Some(0.2),
        price_cache_write: Some(2.5),
        long_context: None,
        abilities: Abilities { vision: Some(true), tools: Some(true), reasoning: Some(true), web: Some(true) },
        deprecated: false,
        sources: &["https://platform.claude.com/docs/en/about-claude/models/overview.md", "https://platform.claude.com/docs/en/about-claude/pricing.md"],
        checked_on: CHECKED_ON,
    },
    CatalogRow {
        id: "claude-sonnet-4-6",
        aliases: &[],
        provider: "anthropic",
        name: "Claude Sonnet 4.6",
        context_window: Some(1_000_000),
        max_output: Some(128_000),
        price_in: Some(3.0),
        price_out: Some(15.0),
        price_cache_read: Some(0.3),
        price_cache_write: Some(3.75),
        long_context: None,
        abilities: Abilities { vision: Some(true), tools: Some(true), reasoning: Some(true), web: Some(true) },
        deprecated: false,
        sources: &["https://platform.claude.com/docs/en/about-claude/models/overview.md", "https://platform.claude.com/docs/en/about-claude/pricing.md"],
        checked_on: CHECKED_ON,
    },
    CatalogRow {
        id: "claude-haiku-5-5",
        aliases: &[],
        provider: "anthropic",
        name: "Claude Haiku 5.5",
        context_window: Some(1_000_000),
        max_output: Some(128_000),
        price_in: Some(0.1),
        price_out: Some(0.5),
        price_cache_read: Some(0.01),
        price_cache_write: Some(0.125),
        long_context: Some(LongContext { over: 100_000, price_in: 0.5, price_out: 2.5, price_cache_read: Some(0.05), price_cache_write: Some(0.625) }),
        abilities: Abilities { vision: Some(true), tools: Some(true), reasoning: Some(true), web: None },
        deprecated: false,
        sources: &["https://platform.claude.com/docs/en/about-claude/models/overview.md", "https://platform.claude.com/docs/en/about-claude/pricing.md"],
        checked_on: CHECKED_ON,
    },
    CatalogRow {
        id: "claude-haiku-4-5",
        aliases: &["claude-haiku-4-5-20251001"],
        provider: "anthropic",
        name: "Claude Haiku 4.5",
        context_window: Some(200_000),
        max_output: Some(64_000),
        price_in: Some(1.0),
        price_out: Some(5.0),
        price_cache_read: Some(0.1),
        price_cache_write: Some(1.25),
        long_context: None,
        abilities: Abilities { vision: Some(true), tools: Some(true), reasoning: Some(true), web: None },
        deprecated: false,
        sources: &["https://platform.claude.com/docs/en/about-claude/models/overview.md", "https://platform.claude.com/docs/en/about-claude/pricing.md"],
        checked_on: CHECKED_ON,
    },
    CatalogRow {
        id: "gpt-6.2-astra",
        aliases: &[],
        provider: "openai",
        name: "GPT-6.2 Astra",
        context_window: Some(1_050_000),
        max_output: Some(128_000),
        price_in: Some(8.0),
        price_out: Some(40.0),
        price_cache_read: Some(0.4),
        price_cache_write: None,
        long_context: Some(LongContext { over: 272_000, price_in: 16.0, price_out: 60.0, price_cache_read: Some(0.8), price_cache_write: None }),
        abilities: Abilities { vision: Some(true), tools: Some(true), reasoning: Some(true), web: Some(true) },
        deprecated: false,
        sources: &["https://developers.openai.com/api/docs/models/gpt-6.2-astra.md", "https://developers.openai.com/api/docs/pricing.md"],
        checked_on: CHECKED_ON,
    },
    CatalogRow {
        id: "gpt-6.2-sol",
        aliases: &[],
        provider: "openai",
        name: "GPT-6.2 Sol",
        context_window: Some(1_050_000),
        max_output: Some(128_000),
        price_in: Some(2.0),
        price_out: Some(10.0),
        price_cache_read: Some(0.1),
        price_cache_write: None,
        long_context: Some(LongContext { over: 272_000, price_in: 4.0, price_out: 15.0, price_cache_read: Some(0.2), price_cache_write: None }),
        abilities: Abilities { vision: Some(true), tools: Some(true), reasoning: Some(true), web: Some(true) },
        deprecated: false,
        sources: &["https://developers.openai.com/api/docs/models/gpt-6.2-sol.md", "https://developers.openai.com/api/docs/pricing.md"],
        checked_on: CHECKED_ON,
    },
    CatalogRow {
        id: "gpt-6.1-sol",
        aliases: &[],
        provider: "openai",
        name: "GPT-6.1 Sol",
        context_window: Some(1_050_000),
        max_output: Some(128_000),
        price_in: Some(2.0),
        price_out: Some(10.0),
        price_cache_read: Some(0.1),
        price_cache_write: None,
        long_context: Some(LongContext { over: 272_000, price_in: 4.0, price_out: 15.0, price_cache_read: Some(0.2), price_cache_write: None }),
        abilities: Abilities { vision: Some(true), tools: Some(true), reasoning: Some(true), web: Some(true) },
        deprecated: false,
        sources: &["https://developers.openai.com/api/docs/models/gpt-6.1-sol.md", "https://developers.openai.com/api/docs/pricing.md"],
        checked_on: CHECKED_ON,
    },
    CatalogRow {
        id: "gpt-6.1-terra",
        aliases: &[],
        provider: "openai",
        name: "GPT-6.1 Terra",
        context_window: Some(1_050_000),
        max_output: Some(128_000),
        price_in: Some(1.0),
        price_out: Some(5.0),
        price_cache_read: Some(0.05),
        price_cache_write: None,
        long_context: Some(LongContext { over: 272_000, price_in: 2.0, price_out: 7.5, price_cache_read: Some(0.1), price_cache_write: None }),
        abilities: Abilities { vision: Some(true), tools: Some(true), reasoning: Some(true), web: Some(true) },
        deprecated: false,
        sources: &["https://developers.openai.com/api/docs/models/gpt-6.1-terra.md", "https://developers.openai.com/api/docs/pricing.md"],
        checked_on: CHECKED_ON,
    },
    CatalogRow {
        id: "gpt-6-luna",
        aliases: &[],
        provider: "openai",
        name: "GPT-6 Luna",
        context_window: Some(1_050_000),
        max_output: Some(128_000),
        price_in: Some(0.1),
        price_out: Some(0.5),
        price_cache_read: Some(0.01),
        price_cache_write: None,
        long_context: None,
        abilities: Abilities { vision: Some(true), tools: Some(true), reasoning: Some(true), web: Some(true) },
        deprecated: false,
        sources: &["https://developers.openai.com/api/docs/models/gpt-6-luna.md", "https://developers.openai.com/api/docs/pricing.md"],
        checked_on: CHECKED_ON,
    },
    CatalogRow {
        id: "gpt-6-astra",
        aliases: &[],
        provider: "openai",
        name: "GPT-6 Astra",
        context_window: Some(1_050_000),
        max_output: Some(128_000),
        price_in: Some(10.0),
        price_out: Some(50.0),
        price_cache_read: Some(1.0),
        price_cache_write: None,
        long_context: None,
        abilities: Abilities { vision: Some(true), tools: Some(true), reasoning: Some(true), web: Some(true) },
        deprecated: false,
        sources: &["https://developers.openai.com/api/docs/models/gpt-6-astra.md", "https://developers.openai.com/api/docs/pricing.md"],
        checked_on: CHECKED_ON,
    },
    CatalogRow {
        id: "gpt-6-sol",
        aliases: &[],
        provider: "openai",
        name: "GPT-6 Sol",
        context_window: Some(1_050_000),
        max_output: Some(128_000),
        price_in: Some(2.0),
        price_out: Some(10.0),
        price_cache_read: Some(0.2),
        price_cache_write: None,
        long_context: None,
        abilities: Abilities { vision: Some(true), tools: Some(true), reasoning: Some(true), web: Some(true) },
        deprecated: false,
        sources: &["https://developers.openai.com/api/docs/models/gpt-6-sol.md", "https://developers.openai.com/api/docs/pricing.md"],
        checked_on: CHECKED_ON,
    },
    CatalogRow {
        id: "gpt-5.6-sol",
        aliases: &[],
        provider: "openai",
        name: "GPT-5.6 Sol",
        context_window: Some(1_050_000),
        max_output: Some(128_000),
        price_in: Some(5.0),
        price_out: Some(30.0),
        price_cache_read: Some(0.5),
        price_cache_write: None,
        long_context: None,
        abilities: Abilities { vision: Some(true), tools: Some(true), reasoning: Some(true), web: Some(true) },
        deprecated: false,
        sources: &["https://developers.openai.com/api/docs/models/gpt-5.6-sol.md", "https://developers.openai.com/api/docs/pricing.md"],
        checked_on: CHECKED_ON,
    },
    CatalogRow {
        id: "gpt-5.6-terra",
        aliases: &[],
        provider: "openai",
        name: "GPT-5.6 Terra",
        context_window: Some(1_050_000),
        max_output: Some(128_000),
        price_in: Some(2.0),
        price_out: Some(12.0),
        price_cache_read: Some(0.2),
        price_cache_write: None,
        long_context: None,
        abilities: Abilities { vision: Some(true), tools: Some(true), reasoning: Some(true), web: Some(true) },
        deprecated: false,
        sources: &["https://developers.openai.com/api/docs/models/gpt-5.6-terra.md", "https://developers.openai.com/api/docs/pricing.md"],
        checked_on: CHECKED_ON,
    },
    CatalogRow {
        id: "gpt-5.6-luna",
        aliases: &[],
        provider: "openai",
        name: "GPT-5.6 Luna",
        context_window: Some(1_050_000),
        max_output: Some(128_000),
        price_in: Some(0.2),
        price_out: Some(1.2),
        price_cache_read: Some(0.02),
        price_cache_write: None,
        long_context: None,
        abilities: Abilities { vision: Some(true), tools: Some(true), reasoning: Some(true), web: Some(true) },
        deprecated: false,
        sources: &["https://developers.openai.com/api/docs/models/gpt-5.6-luna.md", "https://developers.openai.com/api/docs/pricing.md"],
        checked_on: CHECKED_ON,
    },
    CatalogRow {
        id: "gpt-5.5",
        aliases: &[],
        provider: "openai",
        name: "GPT-5.5",
        context_window: Some(1_050_000),
        max_output: Some(128_000),
        price_in: Some(5.0),
        price_out: Some(30.0),
        price_cache_read: Some(0.5),
        price_cache_write: None,
        long_context: None,
        abilities: Abilities { vision: Some(true), tools: Some(true), reasoning: Some(true), web: Some(true) },
        deprecated: false,
        sources: &["https://developers.openai.com/api/docs/models/gpt-5.5.md", "https://developers.openai.com/api/docs/pricing.md"],
        checked_on: CHECKED_ON,
    },
    CatalogRow {
        id: "gpt-5.4-mini",
        aliases: &[],
        provider: "openai",
        name: "GPT-5.4 mini",
        context_window: Some(400_000),
        max_output: Some(128_000),
        price_in: Some(0.75),
        price_out: Some(4.5),
        price_cache_read: Some(0.075),
        price_cache_write: None,
        long_context: None,
        abilities: Abilities { vision: Some(true), tools: Some(true), reasoning: Some(true), web: Some(true) },
        deprecated: false,
        sources: &["https://developers.openai.com/api/docs/models/gpt-5.4-mini.md", "https://developers.openai.com/api/docs/pricing.md"],
        checked_on: CHECKED_ON,
    },
    CatalogRow {
        id: "gpt-5.4-nano",
        aliases: &[],
        provider: "openai",
        name: "GPT-5.4 nano",
        context_window: None,
        max_output: None,
        price_in: Some(0.2),
        price_out: Some(1.25),
        price_cache_read: Some(0.02),
        price_cache_write: None,
        long_context: None,
        abilities: Abilities { vision: Some(true), tools: Some(true), reasoning: Some(true), web: Some(true) },
        deprecated: true,
        sources: &["https://developers.openai.com/api/docs/models/gpt-5.4-nano.md", "https://developers.openai.com/api/docs/pricing.md"],
        checked_on: CHECKED_ON,
    },
    CatalogRow {
        id: "gpt-5.3-codex",
        aliases: &[],
        provider: "openai",
        name: "GPT-5.3 Codex",
        context_window: Some(400_000),
        max_output: Some(128_000),
        price_in: Some(1.75),
        price_out: Some(14.0),
        price_cache_read: Some(0.175),
        price_cache_write: None,
        long_context: None,
        abilities: Abilities { vision: Some(true), tools: Some(true), reasoning: Some(true), web: Some(true) },
        deprecated: true,
        sources: &["https://developers.openai.com/api/docs/models/gpt-5.3-codex.md", "https://developers.openai.com/api/docs/pricing.md"],
        checked_on: CHECKED_ON,
    },
    CatalogRow {
        id: "o3",
        aliases: &[],
        provider: "openai",
        name: "o3",
        context_window: Some(200_000),
        max_output: Some(100_000),
        price_in: Some(2.0),
        price_out: Some(8.0),
        price_cache_read: Some(0.5),
        price_cache_write: None,
        long_context: None,
        abilities: Abilities { vision: Some(true), tools: Some(true), reasoning: Some(true), web: Some(true) },
        deprecated: true,
        sources: &["https://developers.openai.com/api/docs/models/o3.md", "https://developers.openai.com/api/docs/pricing.md"],
        checked_on: CHECKED_ON,
    },
    CatalogRow {
        id: "grok-4.7",
        aliases: &["grok-4.7-latest"],
        provider: "xai",
        name: "Grok 4.7",
        context_window: Some(500_000),
        max_output: None,
        price_in: Some(2.0),
        price_out: Some(6.0),
        price_cache_read: Some(0.5),
        price_cache_write: None,
        long_context: Some(LongContext { over: 200_000, price_in: 4.0, price_out: 12.0, price_cache_read: Some(1.0), price_cache_write: None }),
        abilities: Abilities { vision: Some(true), tools: Some(true), reasoning: Some(true), web: Some(true) },
        deprecated: false,
        sources: &["https://docs.grok.com/developers/models/grok-4.7.md", "https://docs.grok.com/developers/pricing.md"],
        checked_on: CHECKED_ON,
    },
    CatalogRow {
        id: "grok-4.6",
        aliases: &[],
        provider: "xai",
        name: "Grok 4.6",
        context_window: Some(500_000),
        max_output: None,
        price_in: Some(2.0),
        price_out: Some(6.0),
        price_cache_read: Some(0.5),
        price_cache_write: None,
        long_context: None,
        abilities: Abilities { vision: Some(true), tools: Some(true), reasoning: Some(true), web: Some(true) },
        deprecated: false,
        sources: &["https://docs.grok.com/developers/models/grok-4.6.md", "https://docs.grok.com/developers/pricing.md"],
        checked_on: CHECKED_ON,
    },
    CatalogRow {
        id: "grok-4.5",
        aliases: &["grok-4.5-latest", "grok-build-latest"],
        provider: "xai",
        name: "Grok 4.5",
        context_window: Some(500_000),
        max_output: None,
        price_in: Some(2.0),
        price_out: Some(6.0),
        price_cache_read: Some(0.3),
        price_cache_write: None,
        long_context: None,
        abilities: Abilities { vision: Some(true), tools: Some(true), reasoning: Some(true), web: Some(true) },
        deprecated: false,
        sources: &["https://docs.grok.com/developers/models/grok-4.5.md", "https://docs.grok.com/developers/pricing.md"],
        checked_on: CHECKED_ON,
    },
    CatalogRow {
        id: "grok-4.3",
        aliases: &[],
        provider: "xai",
        name: "Grok 4.3",
        context_window: Some(1_000_000),
        max_output: None,
        price_in: Some(1.25),
        price_out: Some(2.5),
        price_cache_read: Some(0.2),
        price_cache_write: None,
        long_context: None,
        abilities: Abilities { vision: Some(true), tools: Some(true), reasoning: Some(true), web: Some(true) },
        deprecated: false,
        sources: &["https://docs.grok.com/developers/models/grok-4.3.md", "https://docs.grok.com/developers/pricing.md"],
        checked_on: CHECKED_ON,
    },
    CatalogRow {
        id: "grok-4.20-0309-reasoning",
        aliases: &["grok-4.20", "grok-4.20-reasoning"],
        provider: "xai",
        name: "Grok 4.20 Reasoning",
        context_window: Some(1_000_000),
        max_output: None,
        price_in: Some(1.25),
        price_out: Some(2.5),
        price_cache_read: Some(0.2),
        price_cache_write: None,
        long_context: None,
        abilities: Abilities { vision: Some(true), tools: Some(true), reasoning: Some(true), web: Some(true) },
        deprecated: false,
        sources: &["https://docs.grok.com/developers/models/grok-4.20-0309-reasoning.md", "https://docs.grok.com/developers/pricing.md"],
        checked_on: CHECKED_ON,
    },
    CatalogRow {
        id: "grok-4.20-0309-non-reasoning",
        aliases: &[],
        provider: "xai",
        name: "Grok 4.20 Non-Reasoning",
        context_window: Some(1_000_000),
        max_output: None,
        price_in: Some(1.25),
        price_out: Some(2.5),
        price_cache_read: Some(0.2),
        price_cache_write: None,
        long_context: None,
        abilities: Abilities { vision: Some(true), tools: Some(true), reasoning: Some(false), web: Some(true) },
        deprecated: false,
        sources: &["https://docs.grok.com/developers/models/grok-4.20-0309-non-reasoning.md", "https://docs.grok.com/developers/pricing.md"],
        checked_on: CHECKED_ON,
    },
    CatalogRow {
        id: "grok-4.20-multi-agent-0309",
        aliases: &[],
        provider: "xai",
        name: "Grok 4.20 Multi-Agent",
        context_window: Some(1_000_000),
        max_output: None,
        price_in: Some(1.25),
        price_out: Some(2.5),
        price_cache_read: Some(0.2),
        price_cache_write: None,
        long_context: None,
        abilities: Abilities { vision: Some(true), tools: Some(true), reasoning: Some(true), web: Some(true) },
        deprecated: false,
        sources: &["https://docs.grok.com/developers/models/grok-4.20-multi-agent-0309.md", "https://docs.grok.com/developers/pricing.md"],
        checked_on: CHECKED_ON,
    },
    CatalogRow {
        id: "mistral-large-4-0",
        aliases: &["mistral-large-latest"],
        provider: "mistral",
        name: "Mistral Large 4",
        context_window: Some(1_000_000),
        max_output: None,
        price_in: Some(0.7),
        price_out: Some(2.1),
        price_cache_read: Some(0.07),
        price_cache_write: None,
        long_context: None,
        abilities: Abilities { vision: Some(true), tools: Some(true), reasoning: Some(true), web: None },
        deprecated: false,
        sources: &["https://docs.mistral.ai/models/mistral-large-4-0", "https://docs.mistral.ai/inference/pricing"],
        checked_on: CHECKED_ON,
    },
    CatalogRow {
        id: "mistral-medium-3-5",
        aliases: &["mistral-medium-latest"],
        provider: "mistral",
        name: "Mistral Medium 3.5",
        context_window: Some(256_000),
        max_output: None,
        price_in: Some(1.5),
        price_out: Some(7.5),
        price_cache_read: None,
        price_cache_write: None,
        long_context: None,
        abilities: Abilities { vision: Some(true), tools: Some(true), reasoning: Some(true), web: None },
        deprecated: true,
        sources: &["https://docs.mistral.ai/models/mistral-medium-3-5", "https://docs.mistral.ai/inference/pricing"],
        checked_on: CHECKED_ON,
    },
    CatalogRow {
        id: "mistral-small-2603",
        aliases: &["mistral-small-latest"],
        provider: "mistral",
        name: "Mistral Small",
        context_window: Some(256_000),
        max_output: None,
        price_in: Some(0.15),
        price_out: Some(0.6),
        price_cache_read: None,
        price_cache_write: None,
        long_context: None,
        abilities: Abilities { vision: Some(true), tools: Some(true), reasoning: Some(true), web: None },
        deprecated: false,
        sources: &["https://docs.mistral.ai/models/mistral-small-2603", "https://docs.mistral.ai/inference/pricing"],
        checked_on: CHECKED_ON,
    },
    CatalogRow {
        id: "ministral-14b-2512",
        aliases: &[],
        provider: "mistral",
        name: "Ministral 14B",
        context_window: Some(256_000),
        max_output: None,
        price_in: Some(0.2),
        price_out: Some(0.2),
        price_cache_read: None,
        price_cache_write: None,
        long_context: None,
        abilities: Abilities { vision: Some(true), tools: Some(true), reasoning: Some(false), web: None },
        deprecated: false,
        sources: &["https://docs.mistral.ai/models/ministral-14b-2512", "https://docs.mistral.ai/inference/pricing"],
        checked_on: CHECKED_ON,
    },
    CatalogRow {
        id: "ministral-8b-2512",
        aliases: &[],
        provider: "mistral",
        name: "Ministral 8B",
        context_window: Some(256_000),
        max_output: None,
        price_in: Some(0.15),
        price_out: Some(0.15),
        price_cache_read: None,
        price_cache_write: None,
        long_context: None,
        abilities: Abilities { vision: Some(true), tools: Some(true), reasoning: Some(false), web: None },
        deprecated: false,
        sources: &["https://docs.mistral.ai/models/ministral-8b-2512", "https://docs.mistral.ai/inference/pricing"],
        checked_on: CHECKED_ON,
    },
    CatalogRow {
        id: "ministral-3b-2512",
        aliases: &[],
        provider: "mistral",
        name: "Ministral 3B",
        context_window: Some(256_000),
        max_output: None,
        price_in: Some(0.1),
        price_out: Some(0.1),
        price_cache_read: None,
        price_cache_write: None,
        long_context: None,
        abilities: Abilities { vision: Some(true), tools: Some(true), reasoning: Some(false), web: None },
        deprecated: false,
        sources: &["https://docs.mistral.ai/models/ministral-3b-2512", "https://docs.mistral.ai/inference/pricing"],
        checked_on: CHECKED_ON,
    },
    CatalogRow {
        id: "codestral-2508",
        aliases: &[],
        provider: "mistral",
        name: "Codestral",
        context_window: Some(128_000),
        max_output: None,
        price_in: Some(0.3),
        price_out: Some(0.9),
        price_cache_read: None,
        price_cache_write: None,
        long_context: None,
        abilities: Abilities { vision: Some(false), tools: Some(true), reasoning: Some(false), web: None },
        deprecated: true,
        sources: &["https://docs.mistral.ai/models/codestral-2508", "https://docs.mistral.ai/inference/pricing"],
        checked_on: CHECKED_ON,
    },
];

/// Where a model runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Place {
    Cloud,
    Local,
}

/// Why a model has no catalog facts.
pub mod unknown {
    /// The id isn't in the table (a new or unlisted model, or a router's own id).
    pub const NOT_IN_CATALOG: &str = "not_in_catalog";
    /// The CLI picks the model itself (`default`), and which one depends on the account.
    pub const ENGINE_PICKS: &str = "engine_picks";
    /// Runs on this machine or a private network: free per token, other facts unknown.
    pub const LOCAL_MODEL: &str = "local_model";
}

/// Where a model's prices come from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PriceBasis {
    /// The provider's published list price (a catalog row).
    List,
    /// A local model: 0 per token.
    Local,
}

/// The per-token prices that apply to one model on one engine or account.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Prices {
    pub price_in: Option<f64>,
    pub price_out: Option<f64>,
    pub price_cache_read: Option<f64>,
    pub price_cache_write: Option<f64>,
    pub long_context: Option<LongContext>,
    pub basis: Option<PriceBasis>,
}

impl Prices {
    const UNKNOWN: Prices =
        Prices { price_in: None, price_out: None, price_cache_read: None, price_cache_write: None, long_context: None, basis: None };
    const FREE: Prices = Prices {
        price_in: Some(0.0),
        price_out: Some(0.0),
        price_cache_read: Some(0.0),
        price_cache_write: Some(0.0),
        long_context: None,
        basis: Some(PriceBasis::Local),
    };

    fn list(row: &CatalogRow) -> Prices {
        Prices {
            price_in: row.price_in,
            price_out: row.price_out,
            price_cache_read: row.price_cache_read,
            price_cache_write: row.price_cache_write,
            long_context: row.long_context,
            basis: Some(PriceBasis::List),
        }
    }

    /// What one model call with this usage costs at these prices, in USD. `None` when any token
    /// class the call used has no known price: never a partial sum passed off as the total.
    pub fn call_cost(&self, u: &TurnUsage) -> Option<f64> {
        let prompt = u.fresh_input + u.cache_read + u.cache_write;
        let (pin, pout, pread, pwrite) = match self.long_context {
            Some(l) if prompt > l.over => (Some(l.price_in), Some(l.price_out), l.price_cache_read, l.price_cache_write),
            _ => (self.price_in, self.price_out, self.price_cache_read, self.price_cache_write),
        };
        let part = |tokens: u64, price: Option<f64>| -> Option<f64> {
            if tokens == 0 {
                Some(0.0)
            } else {
                price.map(|p| tokens as f64 * p / 1_000_000.0)
            }
        };
        Some(part(u.fresh_input, pin)? + part(u.cache_read, pread)? + part(u.cache_write, pwrite)? + part(u.output, pout)?)
    }
}

/// Everything kwant knows about one model as offered by one engine or account.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ModelFacts {
    /// A catalog row matched.
    pub known: bool,
    /// The row's id (`opus` → `claude-opus-5-6`).
    pub catalog_id: Option<&'static str>,
    pub provider: Option<&'static str>,
    pub name: Option<&'static str>,
    #[serde(rename = "where")]
    pub place: Option<Place>,
    pub context_window: Option<u64>,
    pub max_output: Option<u64>,
    #[serde(flatten)]
    pub prices: Prices,
    pub abilities: Abilities,
    pub deprecated: Option<bool>,
    pub sources: Vec<&'static str>,
    pub checked_on: Option<&'static str>,
    /// Set when `known` is false: one of the [`unknown`] reasons.
    pub unknown_reason: Option<&'static str>,
}

impl ModelFacts {
    fn unknown(reason: &'static str) -> Self {
        Self {
            known: false,
            catalog_id: None,
            provider: None,
            name: None,
            place: None,
            context_window: None,
            max_output: None,
            prices: Prices::UNKNOWN,
            abilities: Abilities::UNKNOWN,
            deprecated: None,
            sources: Vec::new(),
            checked_on: None,
            unknown_reason: Some(reason),
        }
    }

    fn local() -> Self {
        Self { place: Some(Place::Local), prices: Prices::FREE, ..Self::unknown(unknown::LOCAL_MODEL) }
    }

    fn of_row(row: &'static CatalogRow, prices: Prices) -> Self {
        Self {
            known: true,
            catalog_id: Some(row.id),
            provider: Some(row.provider),
            name: Some(row.name),
            place: Some(Place::Cloud),
            context_window: row.context_window,
            max_output: row.max_output,
            prices,
            abilities: row.abilities,
            deprecated: Some(row.deprecated),
            sources: row.sources.to_vec(),
            checked_on: Some(row.checked_on),
            unknown_reason: None,
        }
    }
}

/// An id as the table spells it: trimmed, lower case, without Claude Code's `[1m]` suffix.
fn normalize(id: &str) -> String {
    let id = id.trim().to_lowercase();
    match id.find('[') {
        Some(i) if id.ends_with(']') => id[..i].trim().to_string(),
        _ => id,
    }
}

/// The row for an id or one of its aliases; a dated id (`…-20251001`) falls back to its
/// undated row only when the dated one isn't listed itself.
pub fn row(id: &str) -> Option<&'static CatalogRow> {
    let id = normalize(id);
    let find = |id: &str| ROWS.iter().find(|r| r.id == id || r.aliases.contains(&id));
    find(&id).or_else(|| {
        let (base, date) = id.rsplit_once('-')?;
        (date.len() == 8 && date.bytes().all(|b| b.is_ascii_digit())).then(|| find(base)).flatten()
    })
}

/// The row an id means on `engine`: Claude Code's aliases resolve on the Claude CLI (and on a
/// usage row with no engine, where only the Claude CLI writes them).
fn row_on(engine: Option<EngineId>, id: &str) -> Option<&'static CatalogRow> {
    let n = normalize(id);
    let alias = matches!(engine, None | Some(EngineId::Claude))
        .then(|| CLAUDE_CODE_ALIASES.iter().find(|(a, _)| *a == n).map(|(_, to)| *to))
        .flatten();
    row(alias.unwrap_or(&n))
}

/// The facts for model `id` on a built-in engine (not a Custom API account: see
/// [`facts_on_account`]). Ollama is always local.
pub fn facts(engine: Option<EngineId>, id: &str) -> ModelFacts {
    if engine == Some(EngineId::Ollama) {
        return ModelFacts::local();
    }
    if normalize(id) == "default" {
        return ModelFacts::unknown(unknown::ENGINE_PICKS);
    }
    match row_on(engine, id) {
        Some(r) => ModelFacts::of_row(r, Prices::list(r)),
        None => ModelFacts::unknown(unknown::NOT_IN_CATALOG),
    }
}

/// [`facts`] for a model an installed CLI offers, at the version kwant's check read: a Claude Code
/// older than 2.1.354 still runs 5.5 under `opus` and `sonnet`, so it must not read as 5.6. An
/// unread version counts as current.
pub fn facts_on_version(engine: EngineId, version: Option<&str>, id: &str) -> ModelFacts {
    if engine == EngineId::Claude && version.and_then(release).is_some_and(|v| v < ALIASES_RUN_5_6_FROM) {
        let n = normalize(id);
        if let Some((_, older)) = OLDER_CLAUDE_CODE_ALIASES.iter().find(|(a, _)| *a == n) {
            return facts(Some(engine), older);
        }
    }
    facts(Some(engine), id)
}

/// The full id one of Claude Code's aliases names now, for a caller that talks to the API itself
/// (it knows no aliases). An id that is no alias comes back as it is.
pub fn newest_of(alias: &'static str) -> &'static str {
    CLAUDE_CODE_ALIASES.iter().find(|(a, _)| *a == alias).map_or(alias, |(_, id)| *id)
}

/// "2.1.354" as numbers, so 2.1.99 is older than 2.1.354; a suffix ("2.1.354-beta.1") is ignored.
fn release(version: &str) -> Option<[u32; 3]> {
    let mut parts = version.trim().split(['.', '-', '+']).map(|p| p.parse().ok());
    Some([parts.next()??, parts.next()??, parts.next()??])
}

/// The provider's own API host for a catalog provider: only there do list prices apply.
fn provider_host(provider: &str) -> Option<&'static str> {
    match provider {
        "anthropic" => Some("api.anthropic.com"),
        "openai" => Some("api.openai.com"),
        "xai" => Some("api.x.ai"),
        "mistral" => Some("api.mistral.ai"),
        _ => None,
    }
}

/// The facts for model `id` on a Custom API account whose server is at `base_url`.
///
/// A catalog model keeps its facts, but its list prices only when the account talks to the
/// provider's own API; through a router or a local proxy the account's own prices apply, which
/// kwant doesn't know. A model not in the catalog on a local address is a local model (free).
pub fn facts_on_account(base_url: &str, id: &str) -> ModelFacts {
    let host = url::Url::parse(base_url).ok().and_then(|u| u.host_str().map(|h| h.to_lowercase()));
    match row(id) {
        Some(r) => {
            let own = host.is_some() && host.as_deref() == provider_host(r.provider);
            ModelFacts::of_row(r, if own { Prices::list(r) } else { Prices::UNKNOWN })
        }
        None if is_local_base(base_url) => ModelFacts::local(),
        None => ModelFacts::unknown(unknown::NOT_IN_CATALOG),
    }
}

/// Whether a server address is this machine or a private network: loopback, RFC 1918 and
/// unique-local addresses, link-local, shared address space (100.64.0.0/10, which Tailscale
/// and carrier NAT use), `localhost` and `*.local`, and an IPv4-mapped IPv6 address of any of
/// those. A name that only resolves privately (a VPN host) counts as cloud: kwant doesn't look
/// names up here.
pub fn is_local_base(base_url: &str) -> bool {
    let Ok(url) = url::Url::parse(base_url.trim()) else {
        return false;
    };
    match url.host() {
        Some(url::Host::Domain(d)) => {
            let d = d.trim_end_matches('.').to_lowercase();
            d == "localhost" || d.ends_with(".localhost") || d.ends_with(".local")
        }
        Some(url::Host::Ipv4(ip)) => is_local_v4(ip),
        Some(url::Host::Ipv6(ip)) => {
            if let Some(v4) = ip.to_ipv4_mapped() {
                return is_local_v4(v4);
            }
            let first = ip.segments()[0];
            ip.is_loopback() || ip.is_unspecified() || (first & 0xfe00) == 0xfc00 || (first & 0xffc0) == 0xfe80
        }
        None => false,
    }
}

fn is_local_v4(ip: std::net::Ipv4Addr) -> bool {
    let [a, b, ..] = ip.octets();
    let shared = a == 100 && (b & 0xc0) == 64;
    ip.is_loopback() || ip.is_private() || ip.is_link_local() || ip.is_unspecified() || shared
}

/// The key a usage row's model groups under for speed: the catalog id when the model has a row
/// (`opus` and `claude-opus-5-6` are one model), else the id as recorded.
pub fn speed_key(model: &str) -> String {
    row_on(None, model).map(|r| r.id.to_string()).unwrap_or_else(|| model.trim().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::drivers::engines::{claude_cli_models, mistral_fallback_models, parse_api_models, parse_grok_models};

    fn usage(fresh: u64, read: u64, write: u64, out: u64) -> TurnUsage {
        TurnUsage { fresh_input: fresh, cache_read: read, cache_write: write, output: out, cost_usd: None }
    }

    fn close(a: Option<f64>, b: f64) -> bool {
        a.is_some_and(|a| (a - b).abs() < 1e-9)
    }

    #[test]
    fn every_row_names_its_sources_and_the_day_they_were_checked() {
        assert!(!ROWS.is_empty());
        for r in ROWS {
            assert!(!r.sources.is_empty(), "{} has no source", r.id);
            for s in r.sources {
                let u = url::Url::parse(s).unwrap_or_else(|_| panic!("{}: bad source {s}", r.id));
                assert_eq!(u.scheme(), "https", "{}: {s}", r.id);
            }
            assert!(chrono::NaiveDate::parse_from_str(r.checked_on, "%Y-%m-%d").is_ok(), "{}: {}", r.id, r.checked_on);
            assert!(!r.provider.is_empty() && !r.name.is_empty(), "{}", r.id);
        }
        assert!(chrono::NaiveDate::parse_from_str(CHECKED_ON, "%Y-%m-%d").is_ok());
    }

    #[test]
    fn ids_and_aliases_are_lower_case_and_unique() {
        let mut seen = std::collections::HashSet::new();
        for r in ROWS {
            for id in std::iter::once(&r.id).chain(r.aliases) {
                assert_eq!(*id, normalize(id), "{id} isn't normalized");
                assert!(seen.insert(*id), "{id} is listed twice");
            }
        }
        for (alias, to) in CLAUDE_CODE_ALIASES {
            assert!(!seen.contains(alias), "{alias} would shadow a row");
            assert!(row(to).is_some(), "Claude Code alias {alias} points at {to}, which has no row");
        }
    }

    #[test]
    fn prices_are_never_negative_and_long_context_never_cheaper() {
        for r in ROWS {
            for p in [r.price_in, r.price_out, r.price_cache_read, r.price_cache_write].into_iter().flatten() {
                assert!(p.is_finite() && p >= 0.0, "{}: {p}", r.id);
            }
            if let Some(l) = r.long_context {
                assert!(l.price_in >= r.price_in.unwrap(), "{}", r.id);
                assert!(l.price_out >= r.price_out.unwrap(), "{}", r.id);
                assert!(r.context_window.is_none_or(|c| l.over < c), "{}", r.id);
            }
            if let (Some(c), Some(m)) = (r.context_window, r.max_output) {
                assert!(m <= c, "{}", r.id);
            }
        }
    }

    /// The brief's rule: every model the picker can offer has a row or an explicit unknown.
    /// The models kwant ships itself (Claude Code's aliases, Mistral's fallback list, the
    /// built-in defaults) must all have rows.
    #[test]
    fn every_model_kwant_ships_has_a_row() {
        for m in claude_cli_models() {
            let f = facts(Some(EngineId::Claude), &m.id);
            assert!(f.known, "Claude Code's {} has no row", m.id);
            assert_eq!(f.place, Some(Place::Cloud));
        }
        for m in mistral_fallback_models() {
            assert!(facts(Some(EngineId::MistralApi), &m.id).known, "Mistral's {} has no row", m.id);
        }
        for id in [
            crate::drivers::api::DEFAULT_CLAUDE_MODEL,
            crate::documents::reader::default_api_model(),
            crate::zombie::classify::DEFAULT_API_MODEL,
        ] {
            assert!(facts(Some(EngineId::AnthropicApi), id).known, "default {id} has no row");
        }
    }

    /// Models a provider's `GET /v1/models` lists today: the current ones have rows, and
    /// anything else comes back as an explicit unknown, never a guess.
    #[test]
    fn listed_provider_models_get_a_row_or_an_explicit_unknown() {
        let body = |ids: &[&str]| serde_json::json!({ "data": ids.iter().map(|i| serde_json::json!({ "id": i })).collect::<Vec<_>>() });
        let cases: [(EngineId, &[&str]); 3] = [
            (EngineId::AnthropicApi, &["claude-opus-5-6", "claude-sonnet-5-6", "claude-opus-5-5", "claude-sonnet-5-5", "claude-haiku-5-5", "claude-fable-5-2", "claude-haiku-4-5-20251001", "claude-next-9"]),
            (EngineId::OpenaiApi, &["gpt-6.2-astra", "gpt-6.2-sol", "gpt-6.1-terra", "gpt-5.5", "o3", "gpt-7-mini"]),
            (EngineId::XaiApi, &["grok-4.7", "grok-4.7-latest", "grok-4.20-0309-non-reasoning", "grok-5-preview"]),
        ];
        for (engine, ids) in cases {
            let offered = parse_api_models(engine, &body(ids));
            assert_eq!(offered.len(), ids.len(), "{engine:?}");
            for m in offered {
                let f = facts(Some(engine), &m.id);
                let new = ["claude-next-9", "gpt-7-mini", "grok-5-preview"].contains(&m.id.as_str());
                assert_eq!(f.known, !new, "{}", m.id);
                assert_eq!(f.unknown_reason.is_some(), new, "{}", m.id);
            }
        }
        let (_, grok) = parse_grok_models("Available models:\n* grok-4.6 (default)\n- grok-4.5\n- grok-code-fast-9\n");
        let known: Vec<bool> = grok.iter().map(|m| facts(Some(EngineId::Grok), &m.id).known).collect();
        assert_eq!(known, [true, true, false]);
    }

    #[test]
    fn an_unknown_model_stays_null_and_says_why() {
        for id in ["gpt-7-mini", "grok-fast", "llama3.2", "anthropic/claude-opus-5-5", ""] {
            let f = facts(Some(EngineId::OpenaiApi), id);
            assert_eq!(f, ModelFacts::unknown(unknown::NOT_IN_CATALOG), "{id}");
            let v = serde_json::to_value(&f).unwrap();
            for k in ["catalog_id", "where", "context_window", "max_output", "price_in", "price_out", "price_cache_read", "price_cache_write", "long_context", "basis", "deprecated", "checked_on"] {
                assert!(v[k].is_null(), "{id}: {k} = {}", v[k]);
            }
            assert_eq!(v["known"], false);
            assert_eq!(v["abilities"], serde_json::json!({ "vision": null, "tools": null, "reasoning": null, "web": null }));
            assert_eq!(v["unknown_reason"], "not_in_catalog");
        }
    }

    #[test]
    fn a_cli_picking_its_own_model_is_unknown() {
        for e in [EngineId::Claude, EngineId::Codex, EngineId::Grok] {
            assert_eq!(facts(Some(e), "default"), ModelFacts::unknown(unknown::ENGINE_PICKS));
        }
    }

    #[test]
    fn claude_code_aliases_resolve_only_on_claude() {
        assert_eq!(facts(Some(EngineId::Claude), "opus").catalog_id, Some("claude-opus-5-6"));
        assert_eq!(facts(Some(EngineId::Claude), "opus").name, Some("Claude Opus 5.6"));
        assert_eq!(facts(Some(EngineId::Claude), "fable").catalog_id, Some("claude-fable-5-2"));
        assert_eq!(facts(Some(EngineId::Claude), "sonnet[1m]").catalog_id, Some("claude-sonnet-5-6"));
        assert!(!facts(Some(EngineId::OpenaiApi), "opus").known);
        assert!(!facts(Some(EngineId::AnthropicApi), "haiku").known);
    }

    /// Prices and sizes from the two pages each row names, read Dec 23 2026.
    #[test]
    fn opus_and_sonnet_5_6_have_their_published_facts() {
        for (id, name, [pin, pout, read, write]) in [
            ("claude-opus-5-6", "Claude Opus 5.6", [4.0, 20.0, 0.2, 5.0]),
            ("claude-sonnet-5-6", "Claude Sonnet 5.6", [2.0, 10.0, 0.1, 2.5]),
        ] {
            let f = facts(Some(EngineId::AnthropicApi), id);
            assert_eq!((f.name, f.context_window, f.max_output), (Some(name), Some(1_000_000), Some(128_000)), "{id}");
            let p = &f.prices;
            assert!(close(p.price_in, pin) && close(p.price_out, pout), "{id}: {p:?}");
            assert!(close(p.price_cache_read, read) && close(p.price_cache_write, write), "{id}: {p:?}");
            let older = facts(Some(EngineId::AnthropicApi), &id.replace("5-6", "5-5"));
            assert_eq!(f.abilities, older.abilities, "{id}: the abilities of its 5.5");
            assert_eq!((f.checked_on, f.sources), (Some("2026-12-23"), older.sources), "{id}");
        }
    }

    #[test]
    fn ids_match_whatever_their_case_suffix_or_date() {
        assert_eq!(row(" Claude-Opus-5-5 ").map(|r| r.id), Some("claude-opus-5-5"));
        assert_eq!(row("claude-opus-5-5[1m]").map(|r| r.id), Some("claude-opus-5-5"));
        assert_eq!(row("claude-haiku-4-5-20251001").map(|r| r.id), Some("claude-haiku-4-5"));
        assert_eq!(row("claude-sonnet-5-5-20261101").map(|r| r.id), Some("claude-sonnet-5-5"));
        assert_eq!(row("mistral-large-latest").map(|r| r.id), Some("mistral-large-4-0"));
        assert!(row("claude-sonnet-5-5-2026").is_none());
        assert!(row("claude-sonnet").is_none());
    }

    #[test]
    fn ollama_models_are_local_and_free() {
        for id in ["llama3.2", "qwen3:8b", "claude-opus-5-5"] {
            let f = facts(Some(EngineId::Ollama), id);
            assert_eq!(f.place, Some(Place::Local));
            assert_eq!(f.prices.basis, Some(PriceBasis::Local));
            assert!(!f.known);
            assert_eq!(f.unknown_reason, Some(unknown::LOCAL_MODEL));
            assert!(f.context_window.is_none());
            assert_eq!(f.prices.call_cost(&usage(1_000_000, 5, 5, 1_000_000)), Some(0.0));
        }
    }

    #[test]
    fn custom_accounts_get_list_prices_only_from_the_providers_own_api() {
        let own = facts_on_account("https://api.anthropic.com/v1", "claude-sonnet-5-5");
        assert!(own.known);
        assert_eq!(own.prices.basis, Some(PriceBasis::List));
        assert!(close(own.prices.price_in, 2.0));

        // A router or a local proxy (Agent Maestro, LiteLLM): the model's facts, no prices.
        for base in ["https://openrouter.ai/api/v1", "http://127.0.0.1:23333/api/anthropic/v1"] {
            let f = facts_on_account(base, "claude-sonnet-5-5");
            assert!(f.known, "{base}");
            assert_eq!(f.place, Some(Place::Cloud), "{base}");
            assert_eq!(f.context_window, Some(1_000_000));
            assert_eq!(f.prices, Prices::UNKNOWN, "{base}");
            assert_eq!(f.prices.call_cost(&usage(10, 0, 0, 10)), None);
        }
        // A model the table doesn't know: local on a local address, unknown elsewhere.
        let lm = facts_on_account("http://localhost:1234/v1", "qwen3-coder-30b");
        assert_eq!((lm.place, lm.prices.basis), (Some(Place::Local), Some(PriceBasis::Local)));
        let far = facts_on_account("https://llm.example.com/v1", "qwen3-coder-30b");
        assert_eq!(far, ModelFacts::unknown(unknown::NOT_IN_CATALOG));
        // A host that only looks like the provider's.
        let fake = facts_on_account("https://api.anthropic.com.evil.example/v1", "claude-sonnet-5-5");
        assert_eq!(fake.prices, Prices::UNKNOWN);
        assert_eq!(facts_on_account("not a url", "claude-sonnet-5-5").prices, Prices::UNKNOWN);
    }

    #[test]
    fn local_addresses_are_loopback_private_and_dot_local() {
        for u in [
            "http://localhost:11434",
            "http://127.0.0.1:8080/v1",
            "http://[::1]:8000/v1",
            "http://10.0.0.5/v1",
            "http://192.168.1.20:1234/v1",
            "http://172.16.3.4/v1",
            "http://mac-studio.local:1234/v1",
            "http://[fd12::1]/v1",
            "http://169.254.1.1/v1",
            // Tailscale and carrier NAT (100.64.0.0/10), both ends
            "http://100.64.0.1:11434/v1",
            "http://100.101.102.103:1234/v1",
            "http://100.127.255.254/v1",
            // IPv4-mapped IPv6 of a local address
            "http://[::ffff:10.0.0.1]/v1",
            "http://[::ffff:127.0.0.1]:8080/v1",
            "http://[::ffff:100.100.1.1]/v1",
        ] {
            assert!(is_local_base(u), "{u}");
        }
        for u in [
            "https://api.openai.com/v1",
            "https://8.8.8.8/v1",
            "http://172.32.0.1/v1",
            "https://localhost.example.com/v1",
            "nonsense",
            "",
            // just outside 100.64.0.0/10
            "http://100.63.255.255/v1",
            "http://100.128.0.1/v1",
            // IPv4-mapped IPv6 of a public address
            "http://[::ffff:8.8.8.8]/v1",
        ] {
            assert!(!is_local_base(u), "{u}");
        }
    }

    #[test]
    fn a_call_costs_its_token_classes_at_their_prices() {
        let p = facts(Some(EngineId::AnthropicApi), "claude-sonnet-5-5").prices;
        // 1M fresh at $2, 1M out at $10, 1M cache read at $0.10, 1M cache write at $2.50.
        assert!(close(p.call_cost(&usage(1_000_000, 0, 0, 1_000_000)), 12.0));
        assert!(close(p.call_cost(&usage(0, 1_000_000, 1_000_000, 0)), 2.6));
        assert_eq!(p.call_cost(&usage(0, 0, 0, 0)), Some(0.0));
    }

    #[test]
    fn a_call_over_the_long_context_threshold_pays_the_long_prices() {
        let haiku = facts(Some(EngineId::AnthropicApi), "claude-haiku-5-5").prices;
        // 100,000 prompt tokens is not over the threshold.
        assert!(close(haiku.call_cost(&usage(100_000, 0, 0, 0)), 0.01));
        // 100,001: the whole call pays $0.50 in, $2.50 out.
        assert!(close(haiku.call_cost(&usage(60_001, 40_000, 0, 1_000)), 60_001.0 * 0.5 / 1e6 + 40_000.0 * 0.05 / 1e6 + 1_000.0 * 2.5 / 1e6));

        let sol = facts(Some(EngineId::OpenaiApi), "gpt-6.2-sol").prices;
        assert!(close(sol.call_cost(&usage(300_000, 0, 0, 0)), 300_000.0 * 4.0 / 1e6));
    }

    #[test]
    fn a_token_class_with_no_known_price_makes_the_cost_unknown() {
        // OpenAI publishes no cache-write price.
        let p = facts(Some(EngineId::OpenaiApi), "gpt-6.1-sol").prices;
        assert_eq!(p.price_cache_write, None);
        assert_eq!(p.call_cost(&usage(10, 0, 5, 10)), None);
        assert!(p.call_cost(&usage(10, 0, 0, 10)).is_some());
    }

    #[test]
    fn speed_groups_one_model_under_one_key() {
        assert_eq!(speed_key("opus"), "claude-opus-5-6");
        assert_eq!(speed_key("claude-opus-5-5"), "claude-opus-5-5");
        assert_eq!(speed_key("claude-haiku-4-5-20251001"), "claude-haiku-4-5");
        assert_eq!(speed_key(" llama3.2 "), "llama3.2");
        assert_eq!(speed_key("default"), "default");
    }
}
