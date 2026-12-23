use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use thiserror::Error;

pub const DEFAULT_HOST: &str = "127.0.0.1";
pub const DEFAULT_PORT: u16 = 8799;
pub const DEFAULT_LAYA_URL: &str = "http://127.0.0.1:8000";
pub const DEFAULT_FALLBACK_MODEL: &str = "grok-beta";

#[derive(Error, Debug)]
pub enum ConfigError {
    #[error("I/O error accessing configuration: {0}")]
    Io(#[from] std::io::Error),

    #[error("Failed to parse TOML configuration: {0}")]
    Parse(#[from] toml::de::Error),

    #[error("Failed to serialize configuration to TOML: {0}")]
    Serialize(#[from] toml::ser::Error),

    #[error("Invalid configuration value: {0}")]
    Invalid(String),
}

fn default_host() -> String {
    DEFAULT_HOST.to_string()
}

fn default_port() -> u16 {
    DEFAULT_PORT
}

fn default_laya_url() -> String {
    DEFAULT_LAYA_URL.to_string()
}

fn default_true() -> bool {
    true
}

fn default_laya_models() -> String {
    "english".to_string()
}

fn default_fallback_model() -> String {
    DEFAULT_FALLBACK_MODEL.to_string()
}

pub fn default_data_dir() -> PathBuf {
    dirs::home_dir()
        .map(|h| h.join(".kwnt"))
        .unwrap_or_else(|| {
            std::env::var("HOME")
                .map(|h| PathBuf::from(h).join(".kwnt"))
                .unwrap_or_else(|_| PathBuf::from(".kwnt"))
        })
}

/// The environment variable that carries [`Config::cloud_token`].
pub const CLOUD_TOKEN_ENV: &str = "KWNT_CLOUD_TOKEN";

/// The environment variable that carries [`Config::ai_key`].
pub const AI_KEY_ENV: &str = "KWNT_AI_KEY";

/// The environment variable that carries [`Config::life_composio_key`]: kwant Cloud's own Composio
/// project key for kwant Life (the Cloud flag; unset means Life's quick connect is off on Cloud).
pub const LIFE_COMPOSIO_KEY_ENV: &str = "KWNT_LIFE_COMPOSIO_KEY";

/// The environment variable that carries [`Config::life_composio_reads_per_month`].
pub const LIFE_COMPOSIO_READS_ENV: &str = "KWNT_LIFE_COMPOSIO_READS_PER_MONTH";

/// What a hosted kwant shows kwant Cloud to prove which one it is. Never prints its value, and is
/// never written to `config.toml` or sent in an answer.
#[derive(Clone, PartialEq, Eq)]
pub struct CloudToken(String);

impl CloudToken {
    /// The value, for the one request header it belongs in.
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Debug for CloudToken {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("CloudToken(<redacted>)")
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Config {
    #[serde(default = "default_host")]
    pub host: String,

    #[serde(default = "default_port")]
    pub port: u16,

    #[serde(default = "default_data_dir")]
    pub data_dir: PathBuf,

    #[serde(default = "default_laya_url")]
    pub laya_url: String,

    /// When true, `kwnt serve` installs, starts and supervises a local `laya-serve`.
    #[serde(default = "default_true")]
    pub laya_managed: bool,

    /// Laya checkpoints the managed sidecar preloads (comma list).
    #[serde(default = "default_laya_models")]
    pub laya_models: String,

    #[serde(default = "default_fallback_model")]
    pub default_fallback_model: String,

    /// Optional private browser service URL (server-side only).
    #[serde(default)]
    pub browser_cdp_url: Option<String>,

    /// Limits for Claude replies that run inside the VM (`[agents_in_vm]`).
    #[serde(default)]
    pub agents_in_vm: AgentsInVmConfig,

    /// The pocket apps guest port (pa1); unset means the main port + 1. Env: `KWNT_POCKET_PORT`.
    /// Nothing listens there unless the `pocket_apps` setting is on (the default) and a pocket exists.
    #[serde(default)]
    pub pocket_port: Option<u16>,

    /// `kwnt serve --domain`: kwant gets and renews its own Let's Encrypt certificate for this name
    /// and serves HTTPS on 443 (and the redirect on 80). Env: `KWNT_DOMAIN`. Unset: plain HTTP only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub domain: Option<String>,

    /// kwant Cloud runs this kwant: the AI is included and the server is the service's, so both
    /// are locked (`server::hosted`). Server reads (letters, loose ends, kwant Life) then go to
    /// [`Config::ai_url`] with the "kwant AI" key. Env: `KWNT_HOSTED`, on only for `1` or `true`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hosted: bool,

    /// kwant Cloud's AI gateway (`https://ai.kwant.si/v1`). A hosted kwant's "kwant AI" account
    /// also sends its turns here (`server::hosted_ai`). Env: `KWNT_AI_URL`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ai_url: Option<String>,

    /// Where the person manages their kwant Cloud account. Env: `KWNT_CLOUD_URL`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cloud_url: Option<String>,

    /// The public key (32 bytes, base64url) that "Open my kwant" tickets are checked with
    /// (`server::cloud_signin`). Unset: this kwant takes no such tickets. Env: `KWNT_CLOUD_HANDOFF_PUBKEY`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cloud_handoff_pubkey: Option<String>,

    /// Env only: `KWNT_CLOUD_TOKEN`.
    #[serde(skip)]
    pub cloud_token: Option<CloudToken>,

    /// The gateway key of this kwant, moved into the vault at start. Env only: `KWNT_AI_KEY`.
    #[serde(skip)]
    pub ai_key: Option<CloudToken>,

    /// Hosted only: kwant Life's own Composio project key. Env only: `KWNT_LIFE_COMPOSIO_KEY`,
    /// read at start and taken out of the environment; never written to the DB, settings or logs.
    #[serde(skip)]
    pub life_composio_key: Option<CloudToken>,

    /// Hosted only: Life's Composio reads per space per month. Env only:
    /// `KWNT_LIFE_COMPOSIO_READS_PER_MONTH` (unset: `life::composio::READS_PER_MONTH_CLOUD`).
    #[serde(skip)]
    pub life_composio_reads_per_month: Option<i64>,
}

/// Server limits for isolated Claude replies. Env overrides: `KWNT_AGENT_REQUEST_LIMIT`,
/// `KWNT_AGENT_MEMORY_MB`, `KWNT_AGENT_MAX_TURNS`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct AgentsInVmConfig {
    /// Requests to Claude one reply may make before the broker answers 429.
    pub request_limit: u32,
    /// Memory per bot container, in MB.
    pub memory_mb: u32,
    /// Isolated replies that may run at once; the next one waits.
    pub max_turns: usize,
}

impl Default for AgentsInVmConfig {
    fn default() -> Self {
        Self { request_limit: 200, memory_mb: 1024, max_turns: 2 }
    }
}

impl AgentsInVmConfig {
    /// Clamps values to what still works (a 0 limit would stop every reply).
    pub fn sane(&self) -> Self {
        Self {
            request_limit: self.request_limit.clamp(1, 100_000),
            memory_mb: self.memory_mb.clamp(256, 65_536),
            max_turns: self.max_turns.clamp(1, 64),
        }
    }
}

impl Default for Config {
    fn default() -> Self {
        Self {
            host: default_host(),
            port: default_port(),
            data_dir: default_data_dir(),
            laya_url: default_laya_url(),
            laya_managed: true,
            laya_models: default_laya_models(),
            default_fallback_model: default_fallback_model(),
            browser_cdp_url: None,
            agents_in_vm: AgentsInVmConfig::default(),
            pocket_port: None,
            domain: None,
            hosted: false,
            ai_url: None,
            cloud_url: None,
            cloud_handoff_pubkey: None,
            cloud_token: None,
            ai_key: None,
            life_composio_key: None,
            life_composio_reads_per_month: None,
        }
    }
}

impl Config {
    /// Loads configuration from default file location (~/.kwnt/config.toml) if present,
    /// falling back to defaults and applying environment variable overrides.
    pub fn load() -> Result<Self, ConfigError> {
        let data_dir = if let Ok(dir) = std::env::var("KWNT_DATA_DIR") {
            PathBuf::from(dir)
        } else {
            default_data_dir()
        };

        let config_file = data_dir.join("config.toml");
        let mut cfg = if config_file.exists() {
            Self::from_file(&config_file)?
        } else {
            Self::default()
        };

        cfg.apply_env();
        Ok(cfg)
    }

    /// Loads default configuration overridden by environment variables.
    pub fn from_env_or_default() -> Self {
        let mut cfg = Self::default();
        cfg.apply_env();
        cfg
    }

    /// Loads configuration from a specific TOML file.
    pub fn from_file(path: impl AsRef<Path>) -> Result<Self, ConfigError> {
        let content = std::fs::read_to_string(path)?;
        let cfg: Config = toml::from_str(&content)?;
        Ok(cfg)
    }

    /// Saves configuration to a specific TOML file.
    pub fn save(&self, path: impl AsRef<Path>) -> Result<(), ConfigError> {
        let path = path.as_ref();
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let content = toml::to_string_pretty(self)?;
        std::fs::write(path, content)?;
        Ok(())
    }

    /// Applies environment variable overrides onto this configuration.
    pub fn apply_env(&mut self) {
        if let Ok(url) = std::env::var("KWNT_BROWSER_CDP_URL") {
            self.browser_cdp_url = Some(url);
        }
        if let Ok(host) = std::env::var("KWNT_HOST").or_else(|_| std::env::var("HOST")) {
            if !host.is_empty() {
                self.host = host;
            }
        }
        if let Ok(port_str) = std::env::var("KWNT_PORT").or_else(|_| std::env::var("PORT")) {
            if let Ok(port) = port_str.parse::<u16>() {
                self.port = port;
            }
        }
        if let Ok(port) = std::env::var("KWNT_POCKET_PORT") {
            if let Ok(port) = port.trim().parse::<u16>() {
                self.pocket_port = Some(port);
            }
        }
        if let Ok(domain) = std::env::var("KWNT_DOMAIN") {
            let domain = domain.trim();
            if !domain.is_empty() {
                self.domain = Some(domain.to_string());
            }
        }
        if let Ok(dir) = std::env::var("KWNT_DATA_DIR") {
            if !dir.is_empty() {
                self.data_dir = PathBuf::from(dir);
            }
        }
        if let Ok(url) = std::env::var("LAYA_URL").or_else(|_| std::env::var("KWNT_LAYA_URL")) {
            if !url.is_empty() {
                self.laya_url = url;
            }
        }
        if let Ok(v) = std::env::var("KWNT_LAYA_MANAGED") {
            self.laya_managed = !matches!(v.trim().to_lowercase().as_str(), "0" | "false" | "no" | "off");
        }
        if let Ok(models) = std::env::var("KWNT_LAYA_MODELS") {
            if !models.trim().is_empty() {
                self.laya_models = models.trim().to_string();
            }
        }
        let num = |k: &str| std::env::var(k).ok().and_then(|v| v.trim().parse::<u64>().ok());
        if let Some(v) = num("KWNT_AGENT_REQUEST_LIMIT") {
            self.agents_in_vm.request_limit = v.min(u32::MAX as u64) as u32;
        }
        if let Some(v) = num("KWNT_AGENT_MEMORY_MB") {
            self.agents_in_vm.memory_mb = v.min(u32::MAX as u64) as u32;
        }
        if let Some(v) = num("KWNT_AGENT_MAX_TURNS") {
            self.agents_in_vm.max_turns = v.min(1024) as usize;
        }
        if let Ok(url) = std::env::var("KWNT_AI_URL") {
            let url = url.trim();
            self.ai_url = (!url.is_empty()).then(|| url.to_string());
        }
        if let Ok(model) = std::env::var("KWNT_DEFAULT_FALLBACK_MODEL")
            .or_else(|_| std::env::var("DEFAULT_FALLBACK_MODEL"))
        {
            if !model.is_empty() {
                self.default_fallback_model = model;
            }
        }
        self.take_cloud_env();
    }

    /// Reads the kwant Cloud variables, and takes the token and the AI key out of this process's
    /// environment: the CLIs, shells and git hooks kwant starts inherit it, and neither is
    /// theirs. Call it at startup, before anything else runs.
    pub fn take_cloud_env(&mut self) {
        self.apply_cloud_vars(|k| std::env::var(k).ok());
        std::env::remove_var(CLOUD_TOKEN_ENV);
        std::env::remove_var(AI_KEY_ENV);
        std::env::remove_var(LIFE_COMPOSIO_KEY_ENV);
    }

    fn apply_cloud_vars(&mut self, var: impl Fn(&str) -> Option<String>) {
        if let Some(v) = var("KWNT_HOSTED") {
            let v = v.trim();
            self.hosted = v == "1" || v.eq_ignore_ascii_case("true");
        }
        let text = |k: &str| var(k).map(|v| v.trim().to_string()).filter(|v| !v.is_empty());
        if let Some(url) = text("KWNT_CLOUD_URL") {
            self.cloud_url = Some(url);
        }
        if let Some(key) = text("KWNT_CLOUD_HANDOFF_PUBKEY") {
            self.cloud_handoff_pubkey = Some(key);
        }
        if let Some(token) = text(CLOUD_TOKEN_ENV) {
            self.cloud_token = Some(CloudToken(token));
        }
        if let Some(url) = text("KWNT_AI_URL") {
            self.ai_url = Some(url);
        }
        if let Some(key) = text(AI_KEY_ENV) {
            self.ai_key = Some(CloudToken(key));
        }
        if let Some(key) = text(LIFE_COMPOSIO_KEY_ENV) {
            self.life_composio_key = Some(CloudToken(key));
        }
        if let Some(n) = text(LIFE_COMPOSIO_READS_ENV).and_then(|v| v.parse::<i64>().ok()).filter(|n| *n >= 0) {
            self.life_composio_reads_per_month = Some(n);
        }
    }
}

#[cfg(test)]
mod cloud_tests {
    use super::*;

    fn with(vars: &[(&str, &str)], mut cfg: Config) -> Config {
        cfg.apply_cloud_vars(|k| vars.iter().find(|(n, _)| *n == k).map(|(_, v)| v.to_string()));
        cfg
    }

    #[test]
    fn hosted_is_on_only_for_1_or_true() {
        for on in ["1", "true", "TRUE", " 1 "] {
            assert!(with(&[("KWNT_HOSTED", on)], Config::default()).hosted, "{on:?}");
        }
        for off in ["", "0", "false", "no", "off", "yes", "on", "2"] {
            assert!(!with(&[("KWNT_HOSTED", off)], Config::default()).hosted, "{off:?}");
        }
        assert_eq!(with(&[], Config::default()), Config::default());
        // Set, the variable decides over the file
        let file = Config { hosted: true, ..Config::default() };
        assert!(with(&[], file.clone()).hosted);
        assert!(!with(&[("KWNT_HOSTED", "0")], file).hosted);
    }

    #[test]
    fn the_cloud_token_is_never_printed_or_saved() {
        let cfg = with(&[("KWNT_HOSTED", "1"), ("KWNT_CLOUD_URL", "https://cloud.example.net"), (CLOUD_TOKEN_ENV, "kct_SECRET")], Config::default());
        assert_eq!(cfg.cloud_token.as_ref().map(CloudToken::expose), Some("kct_SECRET"));
        assert_eq!(cfg.cloud_url.as_deref(), Some("https://cloud.example.net"));
        let shown = format!("{cfg:?} {cfg:#?}");
        assert!(shown.contains("<redacted>") && !shown.contains("SECRET"), "{shown}");
        let saved = toml::to_string_pretty(&cfg).unwrap();
        assert!(saved.contains("hosted = true") && !saved.contains("SECRET") && !saved.contains("cloud_token"), "{saved}");
        // Nor read from the file, where it would lie in the clear
        let read: Config = toml::from_str("cloud_token = \"kct_SECRET\"").unwrap();
        assert_eq!(read.cloud_token, None);
        // A kwant you run yourself saves the same file as before
        let own = toml::to_string_pretty(&Config::default()).unwrap();
        assert!(!own.contains("hosted") && !own.contains("cloud"), "{own}");
    }

    #[test]
    fn the_handoff_key_comes_from_the_environment() {
        let set = with(&[("KWNT_CLOUD_HANDOFF_PUBKEY", " abc ")], Config::default());
        assert_eq!(set.cloud_handoff_pubkey.as_deref(), Some("abc"));
        assert_eq!(with(&[("KWNT_CLOUD_HANDOFF_PUBKEY", " ")], Config::default()).cloud_handoff_pubkey, None);
    }

    /// What kwant starts inherits its environment, so the token must be gone from it.
    #[test]
    fn reading_the_cloud_token_takes_it_out_of_the_environment() {
        std::env::set_var(CLOUD_TOKEN_ENV, "kct_SECRET");
        let mut cfg = Config::default();
        cfg.take_cloud_env();
        assert_eq!(cfg.cloud_token.as_ref().map(CloudToken::expose), Some("kct_SECRET"));
        assert!(std::env::var_os(CLOUD_TOKEN_ENV).is_none());
    }
}
