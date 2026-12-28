use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::FromRow;

#[derive(Debug, Clone, Serialize, Deserialize, FromRow)]
pub struct Kwant {
    pub id: String,
    pub name: String,
    pub title: String,
    pub persona_prompt: String,
    /// Personality, voice and values, kept apart from the job description in `persona_prompt`.
    #[serde(default)]
    #[sqlx(default)]
    pub soul: String,
    /// How much of kwant's own prompt text this bot's turns carry: `standard` (all of it) or
    /// `lean` (the bot's own words plus kwant's safety and honesty rules). A row from before the
    /// column, or an unknown stored value, reads as `standard` (lean-bot-prompt, #2055).
    #[serde(default)]
    #[sqlx(default, try_from = "String")]
    pub prompt_mode: PromptMode,
    /// Whether this bot keeps notes: `on` (default) or `off`, where its turns get no `memory_*`
    /// tools, no notes block and no rule to save notes; its saved notes stay. A row from before the
    /// column, or an unknown stored value, reads as `on` (memory-off-per-bot, #2055).
    #[serde(default)]
    #[sqlx(default, try_from = "String")]
    pub memory_mode: MemoryMode,
    /// Whether this bot may use its bot browser: `on` (default) or `off`, where its turns get no
    /// `[Bot Browser]` block, no `browser_*` tools and no browser sign-in step. A row from before
    /// the column, or an unknown stored value, reads as `on` (prompt-blocks-scoped, #2055).
    #[serde(default)]
    #[sqlx(default, try_from = "String")]
    pub browser_mode: BrowserMode,
    pub avatar_sprite: String,
    pub driver_type: String,
    pub preferred_model: String,
    pub temperature: f64,
    pub max_tokens: i64,
    pub level: i64,
    pub turns_completed: i64,
    pub created_at: Option<DateTime<Utc>>,
    /// The space this row belongs to.
    #[serde(default = "crate::db::spaces::default_space_id")]
    pub space_id: String,
}

/// A bot's prompt mode (lean-bot-prompt, #2055). `Standard` is today's prompt, unchanged byte for
/// byte; `Lean` drops kwant's advisory blocks and keeps the safety and honesty rules.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PromptMode {
    #[default]
    Standard,
    Lean,
}

impl PromptMode {
    pub const VALUES: [&'static str; 2] = ["standard", "lean"];

    pub fn as_str(self) -> &'static str {
        match self {
            PromptMode::Standard => "standard",
            PromptMode::Lean => "lean",
        }
    }

    pub fn is_lean(self) -> bool {
        self == PromptMode::Lean
    }

    /// Strict parse for anything a person or a bot sends: only the two names, exactly.
    pub fn parse(value: &str) -> Result<Self, String> {
        match value {
            "standard" => Ok(PromptMode::Standard),
            "lean" => Ok(PromptMode::Lean),
            _ => Err("prompt_mode must be \"standard\" or \"lean\"".to_string()),
        }
    }

    /// Strict parse of a JSON value from a request body: `None` when absent or null (no change),
    /// an error with a plain reason for anything other than the two names.
    pub fn from_json(value: Option<&serde_json::Value>) -> Result<Option<Self>, String> {
        match value {
            None | Some(serde_json::Value::Null) => Ok(None),
            Some(serde_json::Value::String(s)) => Self::parse(s).map(Some),
            Some(_) => Self::parse("").map(Some),
        }
    }
}

/// Lenient read of a stored value: whatever is not `lean` is `standard`, so a row can never fail
/// to load over this column.
impl From<String> for PromptMode {
    fn from(value: String) -> Self {
        if value == "lean" { PromptMode::Lean } else { PromptMode::Standard }
    }
}

/// Whether a bot keeps notes (memory-off-per-bot, #2055). `On` is today's behaviour; `Off` takes
/// the notes, the memory tools and the rule to save notes out of its turns and keeps the notes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MemoryMode {
    #[default]
    On,
    Off,
}

impl MemoryMode {
    pub const VALUES: [&'static str; 2] = ["on", "off"];

    pub fn as_str(self) -> &'static str {
        match self {
            MemoryMode::On => "on",
            MemoryMode::Off => "off",
        }
    }

    pub fn is_off(self) -> bool {
        self == MemoryMode::Off
    }

    /// Strict parse for anything a person or a bot sends: only the two names, exactly.
    pub fn parse(value: &str) -> Result<Self, String> {
        match value {
            "on" => Ok(MemoryMode::On),
            "off" => Ok(MemoryMode::Off),
            _ => Err("memory_mode must be \"on\" or \"off\"".to_string()),
        }
    }

    /// Strict parse of a JSON value from a request body: `None` when absent or null (no change),
    /// an error with a plain reason for anything other than the two names.
    pub fn from_json(value: Option<&serde_json::Value>) -> Result<Option<Self>, String> {
        match value {
            None | Some(serde_json::Value::Null) => Ok(None),
            Some(serde_json::Value::String(s)) => Self::parse(s).map(Some),
            Some(_) => Self::parse("").map(Some),
        }
    }
}

/// Lenient read of a stored value: whatever is not `off` is `on`, so a row can never fail to load
/// over this column and a bad value never hides notes.
impl From<String> for MemoryMode {
    fn from(value: String) -> Self {
        if value == "off" { MemoryMode::Off } else { MemoryMode::On }
    }
}

/// Whether a bot may use its bot browser (prompt-blocks-scoped, #2055). `On` is today's
/// behaviour; `Off` leaves the browser text and tools out of its turns and refuses its browser calls.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BrowserMode {
    #[default]
    On,
    Off,
}

impl BrowserMode {
    pub const VALUES: [&'static str; 2] = ["on", "off"];

    pub fn as_str(self) -> &'static str {
        match self {
            BrowserMode::On => "on",
            BrowserMode::Off => "off",
        }
    }

    pub fn is_off(self) -> bool {
        self == BrowserMode::Off
    }

    /// Strict parse for anything a person or a bot sends: only the two names, exactly.
    pub fn parse(value: &str) -> Result<Self, String> {
        match value {
            "on" => Ok(BrowserMode::On),
            "off" => Ok(BrowserMode::Off),
            _ => Err("browser_mode must be \"on\" or \"off\"".to_string()),
        }
    }

    /// Strict parse of a JSON value from a request body: `None` when absent or null (no change),
    /// an error with a plain reason for anything other than the two names.
    pub fn from_json(value: Option<&serde_json::Value>) -> Result<Option<Self>, String> {
        match value {
            None | Some(serde_json::Value::Null) => Ok(None),
            Some(serde_json::Value::String(s)) => Self::parse(s).map(Some),
            Some(_) => Self::parse("").map(Some),
        }
    }
}

/// Lenient read of a stored value: whatever is not `off` is `on`, so a row can never fail to load
/// over this column and a bad value never takes the browser away.
impl From<String> for BrowserMode {
    fn from(value: String) -> Self {
        if value == "off" { BrowserMode::Off } else { BrowserMode::On }
    }
}

impl Kwant {
    /// "Remy (Support lead)", or just "Remy" for a bot without a title: a new bot's title comes
    /// from its job's first line, so a bot made without a job has none (names-and-handles, #1806).
    pub fn name_and_title(&self) -> String {
        match self.title.trim() {
            "" => self.name.clone(),
            title => format!("{} ({title})", self.name),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NewKwant {
    pub name: String,
    pub title: String,
    pub persona_prompt: String,
    #[serde(default)]
    pub soul: String,
    pub avatar_sprite: String,
    pub driver_type: String,
    pub preferred_model: String,
}

/// Editable fields of an existing kwant.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UpdateKwant {
    pub name: String,
    pub title: String,
    pub persona_prompt: String,
    #[serde(default)]
    pub soul: String,
    pub avatar_sprite: String,
    pub preferred_model: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, FromRow)]
pub struct Channel {
    pub id: String,
    pub name: String,
    pub description: Option<String>,
    pub lead_kwant_id: String,
    pub member_kwants: String, // JSON array of string IDs
    pub routing_mode: String,
    pub created_at: Option<DateTime<Utc>>,
    /// Pinned instructions every agent turn in this channel sees.
    #[serde(default)]
    #[sqlx(default)]
    pub instructions: Option<String>,
    /// The space this row belongs to.
    #[serde(default = "crate::db::spaces::default_space_id")]
    pub space_id: String,
    /// When it was archived (read-only since); `null` while it isn't. See [`crate::db::channel_archive`].
    #[serde(default)]
    #[sqlx(default)]
    pub archived_at: Option<DateTime<Utc>>,
    /// Routines its archive paused; restoring it turns them back on.
    #[serde(default)]
    #[sqlx(default)]
    pub paused_routines: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NewChannel {
    pub name: String,
    #[serde(default)]
    pub description: Option<String>,
    /// `""` from the API: the first member leads.
    #[serde(default)]
    pub lead_kwant_id: String,
    #[serde(default)]
    pub member_kwants: Vec<String>,
    /// One of [`ROUTING_MODES`]; the API defaults it to `auto`.
    #[serde(default = "default_routing_mode")]
    pub routing_mode: String,
}

/// The longest name a bot, a team or a channel may have, in characters (names-and-handles, #1806).
/// Checked on create, and on rename only when the name changes, so a longer name saved before
/// keeps working. The frontend's `MAX_NAME_CHARS` (frontend/src/names.ts) is the same number.
pub const MAX_NAME_CHARS: usize = 40;

/// `auto`: Laya picks who answers each message (once the channel has two or more bots).
/// `lead`: the lead answers everything.
pub const ROUTING_MODES: [&str; 2] = ["auto", "lead"];

pub fn default_routing_mode() -> String {
    "auto".into()
}

/// The lead first, then the other members, each once.
pub fn members_with_lead(lead: &str, members: &[String]) -> Vec<String> {
    let mut out = vec![lead.to_string()];
    for m in members {
        if !out.contains(m) {
            out.push(m.clone());
        }
    }
    out
}

#[derive(Debug, Clone, Serialize, Deserialize, FromRow)]
pub struct Message {
    pub id: String,
    pub channel_id: Option<String>,
    pub direct_kwant_id: Option<String>,
    pub sender_role: String, // 'user', 'kwant', 'system'
    pub sender_id: String,
    pub text: String,
    pub reasoning_content: Option<String>,
    pub tool_calls: Option<String>, // JSON serialized tool calls & outputs
    pub tokens_used: i64,
    pub created_at: Option<DateTime<Utc>>,
    /// Set for messages in a thread (see `crate::db::threads`); `channel_id` and
    /// `direct_kwant_id` are then both empty.
    #[serde(default)]
    #[sqlx(default)]
    pub thread_id: Option<String>,
    /// JSON for messages kwnt writes itself, e.g. `{"kind":"delegation_result",…}`.
    #[serde(default)]
    #[sqlx(default)]
    pub meta: Option<String>,
    /// Smart Results: the reply's block set (`crate::server::smart_results::ResultSet`), or
    /// `null`. Stored in `message_results`, not in this row.
    #[serde(default)]
    #[sqlx(skip)]
    pub results: Option<serde_json::Value>,
    /// The message this one replies to (see `crate::db::reactions`).
    #[serde(default)]
    #[sqlx(default)]
    pub reply_to_message_id: Option<String>,
    /// The person's 👍 (`"up"`) or 👎 (`"down"`) on a bot message, or `null`. Stored in
    /// `message_reactions`, not in this row.
    #[serde(default)]
    #[sqlx(skip)]
    pub reaction: Option<String>,
    /// `{id, sender_role, sender_id, excerpt}` of the message this one replies to (and `author`
    /// when it's a "user" message the person didn't write), `{id, missing: true}` once that one is
    /// deleted, or `null`.
    #[serde(default)]
    #[sqlx(skip)]
    pub reply_to: Option<serde_json::Value>,
}

/// Where a message goes besides [`NewMessage`]'s channel or direct chat.
#[derive(Debug, Clone, Default)]
pub struct MessageExtra {
    pub thread_id: Option<String>,
    pub meta: Option<serde_json::Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NewMessage {
    pub channel_id: Option<String>,
    pub direct_kwant_id: Option<String>,
    pub sender_role: String,
    pub sender_id: String,
    pub text: String,
    pub reasoning_content: Option<String>,
    pub tool_calls: Option<serde_json::Value>,
    pub tokens_used: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, FromRow)]
pub struct Approval {
    pub id: String,
    pub turn_id: String,
    pub kwant_id: String,
    pub tool_name: String,
    pub parameters: String, // JSON string
    pub status: String,     // 'pending', 'allowed', 'denied'
    pub created_at: Option<DateTime<Utc>>,
    /// Where it was answered: "telegram", or `None` (in kwant, or not answered).
    #[sqlx(default)]
    #[serde(default)]
    pub answered_via: Option<String>,
    /// The chat the call happened in, `{"thread_id"|"channel_id"|"direct_kwant_id": …}` (a card's,
    /// or a refused customer call's since 22a); `None` when stored without one. Never serialised:
    /// `GET /api/approvals` shows it as `link`.
    #[sqlx(default)]
    #[serde(skip)]
    pub resume: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NewApproval {
    pub turn_id: String,
    pub kwant_id: String,
    pub tool_name: String,
    pub parameters: serde_json::Value,
}

#[derive(Debug, Clone, Serialize, Deserialize, FromRow)]
pub struct Team {
    pub id: String,
    pub name: String,
    pub description: Option<String>,
    pub icon: String,
    pub lead_kwant_id: String,
    pub member_kwants: String, // JSON array string
    pub workspace_path: Option<String>,
    /// As typed: what a clone uses. As JSON it's [`shown_link`](crate::server::dev::git::shown_link).
    #[serde(serialize_with = "as_shown_link")]
    pub repo_url: Option<String>,
    pub created_at: Option<DateTime<Utc>>,
    /// Pinned instructions every agent turn in the team's channel sees.
    #[serde(default)]
    #[sqlx(default)]
    pub instructions: Option<String>,
    /// The space this row belongs to.
    #[serde(default = "crate::db::spaces::default_space_id")]
    pub space_id: String,
}

fn as_shown_link<S: serde::Serializer>(link: &Option<String>, s: S) -> Result<S::Ok, S::Error> {
    link.as_deref().map(crate::server::dev::git::shown_link).serialize(s)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NewTeam {
    pub name: String,
    pub description: Option<String>,
    pub icon: Option<String>,
    pub lead_kwant_id: String,
    pub member_kwants: Vec<String>,
    #[serde(default)]
    pub workspace_path: Option<String>,
    #[serde(default)]
    pub repo_url: Option<String>,
}


/// Raw `mcp_servers` row; JSON columns are decoded by [`McpServer::from_row`].
#[derive(Clone, FromRow)]
pub struct McpServerRow {
    pub id: String,
    pub name: String,
    pub transport: String,
    pub command: Option<String>,
    pub args: String,
    pub url: Option<String>,
    pub env: String,
    pub headers: String,
    pub enabled: bool,
    pub timeout_secs: i64,
    pub created_at: Option<DateTime<Utc>>,
}

/// A registered MCP server, secrets included. Deliberately not `Serialize`: the API returns
/// `crate::mcp::McpServerView`, which masks `env` and `headers`.
#[derive(Clone, PartialEq)]
pub struct McpServer {
    pub id: String,
    pub name: String,
    pub transport: String, // "stdio" | "http" | "device"
    pub command: Option<String>,
    pub args: Vec<String>,
    pub url: Option<String>,
    pub env: std::collections::BTreeMap<String, String>,
    pub headers: std::collections::BTreeMap<String, String>,
    pub enabled: bool,
    pub timeout_secs: i64,
    pub created_at: Option<DateTime<Utc>>,
}

impl McpServer {
    pub fn from_row(row: McpServerRow) -> Self {
        Self {
            id: row.id,
            name: row.name,
            transport: row.transport,
            command: row.command,
            args: serde_json::from_str(&row.args).unwrap_or_default(),
            url: row.url,
            env: serde_json::from_str(&row.env).unwrap_or_default(),
            headers: serde_json::from_str(&row.headers).unwrap_or_default(),
            enabled: row.enabled,
            timeout_secs: row.timeout_secs,
            created_at: row.created_at,
        }
    }

    /// Shared from a linked Mac: nothing here starts or reaches it but that Mac's own link.
    pub fn is_device(&self) -> bool {
        self.transport == super::device_links::DEVICE_TRANSPORT
    }

    /// Every stored secret value, for redacting text that may echo them.
    pub fn secret_values(&self) -> Vec<String> {
        self.env.values().chain(self.headers.values()).cloned().collect()
    }
}

/// Never prints secret values.
impl std::fmt::Debug for McpServer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("McpServer")
            .field("id", &self.id)
            .field("name", &self.name)
            .field("transport", &self.transport)
            .field("command", &self.command)
            .field("args", &self.args)
            .field("url", &self.url)
            .field("env_keys", &self.env.keys().collect::<Vec<_>>())
            .field("header_keys", &self.headers.keys().collect::<Vec<_>>())
            .field("enabled", &self.enabled)
            .field("timeout_secs", &self.timeout_secs)
            .finish()
    }
}

/// A dynamic client registration with one authorization server, for one redirect URI.
#[derive(Clone, PartialEq, FromRow)]
pub struct McpOAuthClient {
    pub server_id: String,
    pub redirect_uri: String,
    pub issuer: String,
    pub client_id: String,
    pub client_secret: Option<String>,
    /// Token endpoint auth: "none", "client_secret_post" or "client_secret_basic".
    pub auth_method: String,
}

impl std::fmt::Debug for McpOAuthClient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("McpOAuthClient")
            .field("server_id", &self.server_id)
            .field("redirect_uri", &self.redirect_uri)
            .field("issuer", &self.issuer)
            .field("client_id", &self.client_id)
            .field("client_secret", &self.client_secret.as_ref().map(|_| "<set>"))
            .field("auth_method", &self.auth_method)
            .finish()
    }
}

/// OAuth tokens for an http MCP server, with what a refresh needs. Deliberately not `Serialize`;
/// the API only exposes [`crate::mcp::OAuthStatus`].
#[derive(Clone, PartialEq, FromRow)]
pub struct McpOAuthToken {
    pub server_id: String,
    pub access_token: String,
    pub refresh_token: Option<String>,
    pub expires_at: Option<DateTime<Utc>>,
    pub token_endpoint: String,
    pub client_id: String,
    pub client_secret: Option<String>,
    pub auth_method: String,
    pub resource: String,
}

impl McpOAuthToken {
    pub fn secret_values(&self) -> Vec<String> {
        [Some(&self.access_token), self.refresh_token.as_ref(), self.client_secret.as_ref()]
            .into_iter()
            .flatten()
            .cloned()
            .collect()
    }
}

/// Never prints token values.
impl std::fmt::Debug for McpOAuthToken {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("McpOAuthToken")
            .field("server_id", &self.server_id)
            .field("refresh_token", &self.refresh_token.as_ref().map(|_| "<set>"))
            .field("expires_at", &self.expires_at)
            .field("token_endpoint", &self.token_endpoint)
            .field("client_id", &self.client_id)
            .field("auth_method", &self.auth_method)
            .field("resource", &self.resource)
            .finish()
    }
}

/// A kwant plus its LLM profile binding, as the kwant routes return it.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct KwantView {
    #[serde(flatten)]
    pub kwant: Kwant,
    /// `None` uses the engine's default profile.
    pub profile_id: Option<String>,
    /// Whether a turn may move to the engine's next profile when this one is out of quota or signed out.
    pub profile_failover: bool,
    /// Which sites the bot's browser may open.
    #[serde(flatten)]
    pub browser: super::browser_sites::BrowserSites,
    #[serde(default)]
    /// What the bot is for, in the person's words: routing counts these like words in its title.
    pub covers: Vec<String>,
    #[serde(default)]
    /// What it is not for: a message with one of these words isn't routed to it by its role or
    /// words (naming or @mentioning it still is).
    pub avoids: Vec<String>,
}

/// One LLM account for an engine. Holds no secret: API keys live in `llm_profile_secrets`.
#[derive(Debug, Clone, Serialize, Deserialize, FromRow, PartialEq)]
pub struct LlmProfile {
    pub id: String,
    /// "claude", "codex" or "grok".
    pub engine: String,
    pub name: String,
    /// "system", "cli_home" or "api_key".
    pub kind: String,
    /// The CLI config dir of a `cli_home` profile.
    pub home_dir: Option<String>,
    pub priority: i64,
    pub enabled: bool,
    pub is_default: bool,
    pub created_at: Option<DateTime<Utc>>,
    /// The space this row belongs to.
    #[serde(default = "crate::db::spaces::default_space_id")]
    pub space_id: String,
}

#[derive(Debug, Clone)]
pub struct NewLlmProfile {
    pub engine: String,
    pub name: String,
    pub kind: String,
    pub home_dir: Option<String>,
    pub priority: i64,
    pub enabled: bool,
    pub is_default: bool,
}

#[derive(Debug, Clone, Default)]
pub struct LlmProfilePatch {
    pub name: Option<String>,
    pub priority: Option<i64>,
    pub enabled: Option<bool>,
    /// Only `Some(true)` does anything: a profile stops being the default when another becomes it.
    pub is_default: Option<bool>,
}

/// Failover state of a profile. `last_error` is a class ("quota", "auth"), never provider text.
#[derive(Debug, Clone, Default, FromRow, PartialEq)]
pub struct LlmProfileState {
    pub profile_id: String,
    pub limited_until: Option<DateTime<Utc>>,
    pub last_error: Option<String>,
}

/// A stored provider API key. Never prints its value.
#[derive(Clone)]
pub struct ProfileKey(pub String);

impl std::fmt::Debug for ProfileKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ProfileKey(<redacted>)")
    }
}

#[cfg(test)]
mod prompt_mode_tests {
    use super::PromptMode;
    use serde_json::json;

    /// lean-bot-prompt (#2055): requests are strict, stored values are lenient.
    #[test]
    fn requests_take_only_the_two_names_and_stored_values_fall_back_to_standard() {
        assert_eq!(PromptMode::parse("lean"), Ok(PromptMode::Lean));
        assert_eq!(PromptMode::parse("standard"), Ok(PromptMode::Standard));
        for bad in ["Lean", " lean", "", "turbo"] {
            assert_eq!(PromptMode::parse(bad), Err("prompt_mode must be \"standard\" or \"lean\"".to_string()), "{bad}");
        }
        assert_eq!(PromptMode::from_json(None), Ok(None));
        assert_eq!(PromptMode::from_json(Some(&json!(null))), Ok(None));
        assert_eq!(PromptMode::from_json(Some(&json!("lean"))), Ok(Some(PromptMode::Lean)));
        for bad in [json!(1), json!(true), json!(["lean"]), json!({"mode": "lean"}), json!("LEAN")] {
            assert!(PromptMode::from_json(Some(&bad)).is_err(), "{bad}");
        }
        assert_eq!(PromptMode::from("lean".to_string()), PromptMode::Lean);
        for stored in ["standard", "", "turbo", "LEAN"] {
            assert_eq!(PromptMode::from(stored.to_string()), PromptMode::Standard, "{stored}");
        }
        assert_eq!(PromptMode::default(), PromptMode::Standard);
        assert_eq!(PromptMode::VALUES.map(|v| PromptMode::parse(v).unwrap().as_str()), PromptMode::VALUES);
        assert_eq!(serde_json::to_value(PromptMode::Lean).unwrap(), json!("lean"));
    }
}

#[cfg(test)]
mod memory_mode_tests {
    use super::MemoryMode;
    use serde_json::json;

    /// memory-off-per-bot (#2055): requests are strict, stored values are lenient and read as on.
    #[test]
    fn requests_take_only_the_two_names_and_stored_values_fall_back_to_on() {
        assert_eq!(MemoryMode::parse("off"), Ok(MemoryMode::Off));
        assert_eq!(MemoryMode::parse("on"), Ok(MemoryMode::On));
        for bad in ["Off", " off", "", "false", "no"] {
            assert_eq!(MemoryMode::parse(bad), Err("memory_mode must be \"on\" or \"off\"".to_string()), "{bad}");
        }
        assert_eq!(MemoryMode::from_json(None), Ok(None));
        assert_eq!(MemoryMode::from_json(Some(&json!(null))), Ok(None));
        assert_eq!(MemoryMode::from_json(Some(&json!("off"))), Ok(Some(MemoryMode::Off)));
        for bad in [json!(false), json!(0), json!(["off"]), json!({"memory": "off"}), json!("OFF")] {
            assert!(MemoryMode::from_json(Some(&bad)).is_err(), "{bad}");
        }
        assert_eq!(MemoryMode::from("off".to_string()), MemoryMode::Off);
        for stored in ["on", "", "OFF", "false"] {
            assert_eq!(MemoryMode::from(stored.to_string()), MemoryMode::On, "{stored}");
        }
        assert_eq!(MemoryMode::default(), MemoryMode::On);
        assert_eq!(MemoryMode::VALUES.map(|v| MemoryMode::parse(v).unwrap().as_str()), MemoryMode::VALUES);
        assert_eq!(serde_json::to_value(MemoryMode::Off).unwrap(), json!("off"));
    }
}

#[cfg(test)]
mod browser_mode_tests {
    use super::BrowserMode;
    use serde_json::json;

    /// prompt-blocks-scoped (#2055): requests are strict, stored values are lenient and read as on.
    #[test]
    fn requests_take_only_the_two_names_and_stored_values_fall_back_to_on() {
        assert_eq!(BrowserMode::parse("off"), Ok(BrowserMode::Off));
        assert_eq!(BrowserMode::parse("on"), Ok(BrowserMode::On));
        for bad in ["Off", " off", "", "false", "no"] {
            assert_eq!(BrowserMode::parse(bad), Err("browser_mode must be \"on\" or \"off\"".to_string()), "{bad}");
        }
        assert_eq!(BrowserMode::from_json(None), Ok(None));
        assert_eq!(BrowserMode::from_json(Some(&json!(null))), Ok(None));
        assert_eq!(BrowserMode::from_json(Some(&json!("off"))), Ok(Some(BrowserMode::Off)));
        for bad in [json!(false), json!(0), json!(["off"]), json!({"browser": "off"}), json!("OFF")] {
            assert!(BrowserMode::from_json(Some(&bad)).is_err(), "{bad}");
        }
        assert_eq!(BrowserMode::from("off".to_string()), BrowserMode::Off);
        for stored in ["on", "", "OFF", "false"] {
            assert_eq!(BrowserMode::from(stored.to_string()), BrowserMode::On, "{stored}");
        }
        assert_eq!(BrowserMode::default(), BrowserMode::On);
        assert_eq!(BrowserMode::VALUES.map(|v| BrowserMode::parse(v).unwrap().as_str()), BrowserMode::VALUES);
        assert_eq!(serde_json::to_value(BrowserMode::Off).unwrap(), json!("off"));
    }
}
