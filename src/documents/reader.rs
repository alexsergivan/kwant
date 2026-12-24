//! The one model call that reads a letter: no tools, the page images (and PDFs with no text) as
//! image and document blocks, the PDF text in the prompt. Claude only, like the zombie check: the
//! Messages API with the person's key (no `tools` field), or the signed-in `claude` CLI with every
//! tool, MCP server and customization off, in an empty folder, everything on stdin.
//!
//! Errors are kwant's own short reasons, never the letter's text.
//!
//! The same two backends serve every server-side read (letters, loose ends, kwant Life): see
//! [`crate::drivers::engines::server_reader_route`]. [`ApiReader::call`] and [`CliReader::call`]
//! return the usage and cost with the text, refuse locally a request estimated over
//! [`MAX_ESTIMATED_TOKENS`] (nothing is sent), and read kwant Cloud's gateway answers (402
//! `kwant_ai_paused` and `kwant_ai_not_active`, 413 `kwant_ai_too_long`, 503) into [`CallError`].
//! A read that goes to the gateway ([`ApiReader::for_gateway`]) has its pictures made small enough
//! for it first ([`super::shrink`]); every other read is sent as it is.

use base64::Engine;
use std::time::Duration;

const TIMEOUT: Duration = Duration::from_secs(180);
/// The API model when the settings name none: what `sonnet` means now, as the catalog resolves it
/// (the API takes full ids only). It must see images.
pub fn default_api_model() -> &'static str {
    crate::drivers::model_catalog::newest_of("sonnet")
}
const MAX_TOKENS: u32 = 4000;
/// A server read estimated over this many input tokens is refused before it is sent (Life spec,
/// Lin review R3.6): far under the gateway's 100k, where the price is 5×.
pub const MAX_ESTIMATED_TOKENS: u64 = 60_000;
/// What one page image counts for in [`estimate_tokens`].
pub const TOKENS_PER_PAGE: u64 = 1_600;
/// What the hosted account's gateway counts for each page inside a PDF.
const GATEWAY_TOKENS_PER_PDF_PAGE: u64 = 4_568;
/// The sentence for a read refused by the 60k guard (or the gateway's 413).
pub const TOO_LONG: &str = "This is too long for me to read";
/// The largest request body sent to the hosted account's gateway, just under what it takes.
const MAX_GATEWAY_BODY: usize = 1_900_000;
/// What a page adds to the body besides its data (its block's fields), rounded up.
const PAGE_FIELDS: usize = 200;
/// The sentence for a page that can't be made small enough for the hosted account: a large PDF, a
/// picture kwant can't open, or one with too many pixels.
const TOO_BIG: &str =
    "This file is too big for kwant AI, but photos of the pages that matter should work";

/// Estimated input tokens of one read: characters ÷ 3, plus [`TOKENS_PER_PAGE`] per page.
pub fn estimate_tokens(system: &str, prompt: &str, pages: &[Page]) -> u64 {
    let chars = system.chars().count() as u64 + prompt.chars().count() as u64;
    chars.div_ceil(3) + TOKENS_PER_PAGE * pages.len() as u64
}

/// `Err(TooLong)` when the read must not be sent.
pub fn guard(system: &str, prompt: &str, pages: &[Page]) -> Result<(), CallError> {
    if estimate_tokens(system, prompt, pages) > MAX_ESTIMATED_TOKENS {
        return Err(CallError::TooLong(TOO_LONG.into()));
    }
    Ok(())
}

/// Tokens one call used, as the provider reported them.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CallUsage {
    pub input: i64,
    pub output: i64,
    pub cache_read: i64,
    pub cache_write: i64,
}

/// One answered call.
#[derive(Debug, Clone, PartialEq)]
pub struct Reply {
    pub text: String,
    pub usage: CallUsage,
    /// What the call cost: kwant Cloud's gateway says (`x-kwant-ai-cost-usd`), the CLI says
    /// (`total_cost_usd`); the plain API doesn't.
    pub cost_usd: Option<f64>,
    /// kwant Cloud's allowance state after the call (`x-kwant-ai-state`: normal, light, paused).
    pub ai_state: Option<String>,
    /// The model that answered, for the usage row.
    pub model: String,
}

/// Why a call has no answer. Every message is kwant's own or the gateway's, never the source text.
#[derive(Debug, Clone, PartialEq)]
pub enum CallError {
    /// Over [`MAX_ESTIMATED_TOKENS`] (nothing was sent), or the gateway's 413.
    TooLong(String),
    /// kwant Cloud's 402 `kwant_ai_paused`: its own sentence and, when it said, the reset time (a
    /// pause for everyone has none).
    Paused { message: String, resets_at: Option<chrono::DateTime<chrono::Utc>> },
    /// kwant Cloud's other 402s (`kwant_ai_not_active`: this kwant's AI is off): its own sentence.
    /// Not a used-up month, so there is no day to wait for.
    NotActive(String),
    /// A 503 or 529, or the model could not be reached: try again later.
    Unavailable(String),
    Other(String),
}

impl CallError {
    /// The reason as one string (what [`LetterReader::read`] returns).
    pub fn reason(&self) -> String {
        match self {
            CallError::TooLong(m) | CallError::NotActive(m) | CallError::Unavailable(m) | CallError::Other(m) => m.clone(),
            CallError::Paused { message, .. } => message.clone(),
        }
    }
}

/// A non-2xx answer read as a [`CallError`]. The gateway uses Anthropic's error shape
/// (`{"type":"error","error":{"type","message","resets_at"}}`); only its own `kwant_ai_*`
/// messages are passed on, since they are written for the person.
pub fn call_error(status: u16, body: &str) -> CallError {
    let v: serde_json::Value = serde_json::from_str(body).unwrap_or_default();
    let kind = v["error"]["type"].as_str().unwrap_or_default();
    let own = kind.starts_with("kwant_ai_");
    let message = v["error"]["message"].as_str().filter(|m| own && !m.trim().is_empty()).map(|m| m.chars().take(400).collect::<String>());
    // A 402 without one of the gateway's own codes reads as its pause, as it always has
    let paused = kind == "kwant_ai_paused" || (status == 402 && !own);
    match (status, kind) {
        _ if paused => CallError::Paused {
            message: message.unwrap_or_else(|| "kwant's AI has reached this month's limit".into()),
            resets_at: v["error"]["resets_at"].as_str().and_then(|t| chrono::DateTime::parse_from_rfc3339(t).ok()).map(|t| t.with_timezone(&chrono::Utc)),
        },
        (413, _) | (_, "kwant_ai_too_long") => CallError::TooLong(TOO_LONG.into()),
        (503 | 529, _) | (_, "kwant_ai_unavailable" | "kwant_ai_busy") => {
            CallError::Unavailable(message.unwrap_or_else(|| "kwant's AI provider is having trouble".into()))
        }
        // Its AI is off, or a refusal this kwant doesn't know yet: never a used-up month
        (402, _) => message.map_or_else(|| CallError::Other("the model API answered 402".into()), CallError::NotActive),
        _ => CallError::Other(format!("the model API answered {status}")),
    }
}

fn usage_of(u: &serde_json::Value) -> CallUsage {
    let n = |k: &str| u[k].as_i64().unwrap_or(0).max(0);
    CallUsage { input: n("input_tokens"), output: n("output_tokens"), cache_read: n("cache_read_input_tokens"), cache_write: n("cache_creation_input_tokens") }
}

/// One page handed to the model: an image, or a PDF with no text layer.
#[derive(Debug, Clone)]
pub struct Page {
    pub mime: String,
    pub bytes: Vec<u8>,
}

impl Page {
    /// The Messages API content block for the page.
    pub fn block(&self) -> serde_json::Value {
        let data = base64::engine::general_purpose::STANDARD.encode(&self.bytes);
        let kind = if self.mime == "application/pdf" { "document" } else { "image" };
        serde_json::json!({"type": kind, "source": {"type": "base64", "media_type": self.mime, "data": data}})
    }
}

/// Something that reads a letter with one toolless model call.
#[async_trait::async_trait]
pub trait LetterReader: Send + Sync {
    /// Who read it, for the record: `api:<model>`, `cli` or a test stub's name.
    fn name(&self) -> String;
    /// The model's raw answer. `Err` is a short reason, never the letter's text.
    async fn read(&self, system: &str, prompt: &str, pages: &[Page]) -> Result<String, String>;
}

/// The content of the one user message: the pages, then the prompt.
pub fn content(prompt: &str, pages: &[Page]) -> serde_json::Value {
    let mut blocks: Vec<serde_json::Value> = pages.iter().map(Page::block).collect();
    blocks.push(serde_json::json!({"type": "text", "text": prompt}));
    serde_json::Value::Array(blocks)
}

/// The Messages API with the person's key. The request has no `tools`.
pub struct ApiReader {
    http: reqwest::Client,
    url: String,
    key: zeroize::Zeroizing<String>,
    model: String,
    max_tokens: u32,
    /// The hosted "kwant AI" account's gateway: pictures are made small enough for it.
    gateway: bool,
}

impl ApiReader {
    pub fn new(base: &str, key: String, model: &str) -> Self {
        let http = reqwest::Client::builder()
            .timeout(TIMEOUT)
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .unwrap_or_default();
        let model = if model.trim().is_empty() || model == "claude" { default_api_model() } else { model.trim() };
        Self { http, url: messages_url(base), key: key.into(), model: model.into(), max_tokens: MAX_TOKENS, gateway: false }
    }

    /// The answer's length cap (Life reads use 1,500; letters keep 4,000).
    pub fn with_max_tokens(mut self, max_tokens: u32) -> Self {
        self.max_tokens = max_tokens;
        self
    }

    /// For the hosted "kwant AI" account: pictures are made small enough for its gateway.
    pub fn for_gateway(mut self) -> Self {
        self.gateway = true;
        self
    }

    /// Where the request goes.
    pub fn url(&self) -> &str {
        &self.url
    }

    /// The request body (tested: it never has `tools`).
    pub fn body(&self, system: &str, prompt: &str, pages: &[Page]) -> serde_json::Value {
        serde_json::json!({
            "model": self.model,
            "max_tokens": self.max_tokens,
            "system": system,
            "messages": [{"role": "user", "content": content(prompt, pages)}],
        })
    }
}

impl ApiReader {
    /// The body to send: [`ApiReader::body`], with the pictures made smaller when it goes to the
    /// hosted account's gateway and wouldn't fit it.
    async fn body_to_send(&self, system: &str, prompt: &str, pages: &[Page]) -> Result<serde_json::Value, CallError> {
        let body = self.body(system, prompt, pages);
        let fits = |body: &serde_json::Value| body.to_string().len() <= MAX_GATEWAY_BODY;
        if !self.gateway || pages.is_empty() || (fits(&body) && !pages.iter().any(super::shrink::oversized)) {
            return Ok(body);
        }
        drop(body);
        let words = self.body(system, prompt, &[]).to_string().len() + PAGE_FIELDS * pages.len();
        let smaller = super::shrink::fit(pages, MAX_GATEWAY_BODY.saturating_sub(words)).await;
        smaller.map(|pages| self.body(system, prompt, &pages)).ok_or_else(|| CallError::Other(TOO_BIG.into()))
    }

    /// [`guard`]; for the hosted account a PDF counts as its gateway counts it, by the pages
    /// inside it. One whose pages kwant can't count is one page here: the gateway looks again.
    async fn guard(&self, system: &str, prompt: &str, pages: &[Page]) -> Result<(), CallError> {
        guard(system, prompt, pages)?;
        let mut tokens = estimate_tokens(system, prompt, pages);
        for pdf in pages.iter().filter(|p| self.gateway && p.mime == "application/pdf") {
            let inside = crate::server::space_docs::pdf_page_count(pdf.bytes.clone()).await.unwrap_or(1).max(1) as u64;
            tokens += inside * GATEWAY_TOKENS_PER_PDF_PAGE - TOKENS_PER_PAGE;
        }
        if tokens > MAX_ESTIMATED_TOKENS {
            return Err(CallError::TooLong(TOO_LONG.into()));
        }
        Ok(())
    }

    /// One call: refused locally over the 60k guard; the usage, cost and allowance state with
    /// the text.
    pub async fn call(&self, system: &str, prompt: &str, pages: &[Page]) -> Result<Reply, CallError> {
        self.guard(system, prompt, pages).await?;
        let body = self.body_to_send(system, prompt, pages).await?;
        let res = self
            .http
            .post(&self.url)
            .header("x-api-key", self.key.as_str())
            .header("anthropic-version", crate::drivers::api::ANTHROPIC_VERSION)
            .json(&body)
            .send()
            .await
            .map_err(|e| CallError::Unavailable(format!("the model could not be reached: {}", e.without_url())))?;
        let status = res.status();
        let header = |name: &str| res.headers().get(name).and_then(|v| v.to_str().ok()).map(|v| v.trim().to_string());
        let cost_usd = header("x-kwant-ai-cost-usd").and_then(|c| c.parse::<f64>().ok()).filter(|c| c.is_finite() && *c >= 0.0);
        let ai_state = header("x-kwant-ai-state").filter(|s| !s.is_empty());
        if !status.is_success() {
            let body = res.text().await.unwrap_or_default();
            return Err(call_error(status.as_u16(), &body));
        }
        let v: serde_json::Value = res.json().await.map_err(|_| CallError::Other("the model API sent an unreadable answer".into()))?;
        let text: String = v["content"]
            .as_array()
            .map(|parts| parts.iter().filter_map(|p| p["text"].as_str()).collect::<Vec<_>>().join(""))
            .unwrap_or_default();
        if text.is_empty() {
            return Err(CallError::Other("the model API sent no text".into()));
        }
        let model = v["model"].as_str().filter(|m| !m.is_empty()).unwrap_or(&self.model).to_string();
        Ok(Reply { text, usage: usage_of(&v["usage"]), cost_usd, ai_state, model })
    }
}

/// `{base}/v1/messages`, whether or not the base already ends at `/v1` (kwant Cloud's
/// `KWNT_AI_URL` is `https://ai.kwant.si/v1`).
pub fn messages_url(base: &str) -> String {
    let base = base.trim().trim_end_matches('/');
    let base = base.strip_suffix("/v1").unwrap_or(base);
    format!("{base}/v1/messages")
}

#[async_trait::async_trait]
impl LetterReader for ApiReader {
    fn name(&self) -> String {
        format!("api:{}", self.model)
    }

    async fn read(&self, system: &str, prompt: &str, pages: &[Page]) -> Result<String, String> {
        self.call(system, prompt, pages).await.map(|r| r.text).map_err(|e| e.reason())
    }
}

/// The signed-in `claude` CLI: one stream-json user message on stdin with the page blocks, every
/// tool, MCP server and customization off, run in an empty folder.
pub struct CliReader {
    bin: String,
    model: Option<String>,
}

impl CliReader {
    pub fn new(bin: &str, model: &str) -> Self {
        let model = model.trim();
        let model = (!model.is_empty() && model != "claude").then(|| model.to_string());
        Self { bin: bin.into(), model }
    }

    /// The arguments; the letter goes on stdin, never in argv (where `ps` would show it).
    pub fn args(&self, system: &str) -> Vec<String> {
        let mut a: Vec<String> = [
            "-p",
            "--tools",
            "",
            "--strict-mcp-config",
            "--safe-mode",
            "--no-session-persistence",
            "--input-format",
            "stream-json",
            "--output-format",
            "stream-json",
            "--verbose",
            "--system-prompt",
            system,
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        if let Some(m) = &self.model {
            a.push("--model".into());
            a.push(m.clone());
        }
        a
    }

    /// The stdin line: one user message.
    pub fn stdin_line(prompt: &str, pages: &[Page]) -> String {
        let msg = serde_json::json!({"type": "user", "message": {"role": "user", "content": content(prompt, pages)}});
        format!("{msg}\n")
    }

    /// The model's text from the stream: the `result` event's `result`.
    pub fn result_of(stdout: &str) -> Result<String, String> {
        for line in stdout.lines().rev() {
            let Ok(v) = serde_json::from_str::<serde_json::Value>(line.trim()) else { continue };
            if v["type"] == "result" {
                if v["is_error"].as_bool() == Some(true) {
                    return Err("claude reported an error (signed out or out of quota?)".into());
                }
                return v["result"].as_str().map(str::to_string).ok_or_else(|| "claude sent no answer".to_string());
            }
        }
        Err("claude sent no answer".into())
    }
}

impl CliReader {
    /// The model's text, usage and cost from the stream's `result` event.
    pub fn reply_of(stdout: &str, model: &str) -> Result<Reply, CallError> {
        for line in stdout.lines().rev() {
            let Ok(v) = serde_json::from_str::<serde_json::Value>(line.trim()) else { continue };
            if v["type"] == "result" {
                if v["is_error"].as_bool() == Some(true) {
                    return Err(CallError::Other("claude reported an error (signed out or out of quota?)".into()));
                }
                let text = v["result"].as_str().map(str::to_string).ok_or_else(|| CallError::Other("claude sent no answer".into()))?;
                let cost_usd = v["total_cost_usd"].as_f64().filter(|c| c.is_finite() && *c >= 0.0);
                return Ok(Reply { text, usage: usage_of(&v["usage"]), cost_usd, ai_state: None, model: model.to_string() });
            }
        }
        Err(CallError::Other("claude sent no answer".into()))
    }

    /// One call: refused locally over the 60k guard.
    pub async fn call(&self, system: &str, prompt: &str, pages: &[Page]) -> Result<Reply, CallError> {
        use tokio::io::AsyncWriteExt;
        guard(system, prompt, pages)?;
        let other = |m: &str| CallError::Other(m.to_string());
        let dir = ScratchDir::new().map_err(|_| other("could not make a scratch folder for reading"))?;
        let mut child = tokio::process::Command::new(&self.bin)
            .args(self.args(system))
            .current_dir(&dir.0)
            .env("BROWSER", "none")
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .map_err(|_| other("the claude command could not start"))?;
        if let Some(mut stdin) = child.stdin.take() {
            stdin.write_all(Self::stdin_line(prompt, pages).as_bytes()).await.map_err(|_| other("could not hand the text to claude"))?;
            // Dropping stdin closes it: the CLI answers and exits
        }
        let out = tokio::time::timeout(TIMEOUT, child.wait_with_output())
            .await
            .map_err(|_| other("the claude command took too long"))?
            .map_err(|_| other("the claude command failed"))?;
        if !out.status.success() {
            return Err(CallError::Other(format!("the claude command exited with {}", out.status.code().unwrap_or(-1))));
        }
        Self::reply_of(&String::from_utf8_lossy(&out.stdout), self.model.as_deref().unwrap_or("claude"))
    }
}

#[async_trait::async_trait]
impl LetterReader for CliReader {
    fn name(&self) -> String {
        "cli".into()
    }

    async fn read(&self, system: &str, prompt: &str, pages: &[Page]) -> Result<String, String> {
        self.call(system, prompt, pages).await.map(|r| r.text).map_err(|e| e.reason())
    }
}

/// An empty folder for the CLI to run in, removed when dropped.
struct ScratchDir(std::path::PathBuf);

impl ScratchDir {
    fn new() -> std::io::Result<Self> {
        let p = std::env::temp_dir().join(format!("kwnt-letter-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir(&p)?;
        Ok(Self(p))
    }
}

impl Drop for ScratchDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The reader for this server ([`crate::drivers::engines::server_reader_route`]): kwant Cloud's
/// gateway in hosted mode; else Claude through the API (key set) or the signed-in CLI, on the
/// Loose ends model setting when it names a Claude model. `Err` says why none can run.
pub async fn reader_for(state: &crate::server::AppState) -> Result<std::sync::Arc<dyn LetterReader>, String> {
    if let Some(r) = state.documents.reader.clone() {
        return Ok(r);
    }
    let settings = crate::zombie::settings::Settings::load(&state.db).await.unwrap_or_default();
    let model = settings.llm_model.trim();
    let model = if model.is_empty() || crate::profiles::Engine::from_model(model) != Some(crate::profiles::Engine::Claude) { "claude" } else { model };
    use crate::drivers::engines::ServerReaderRoute;
    match crate::drivers::engines::server_reader_route(state, model).await? {
        ServerReaderRoute::Gateway { base, key, model } => Ok(std::sync::Arc::new(ApiReader::new(&base, key, &model).for_gateway())),
        ServerReaderRoute::Api { key, model } => Ok(std::sync::Arc::new(ApiReader::new("https://api.anthropic.com", key, &model))),
        ServerReaderRoute::Cli { bin, model } => Ok(std::sync::Arc::new(CliReader::new(&bin, &model))),
        ServerReaderRoute::Ollama => Err("reading letters needs Claude, which can see images".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn png() -> Page {
        Page { mime: "image/png".into(), bytes: vec![0x89, b'P', b'N', b'G'] }
    }

    #[test]
    fn the_api_request_has_no_tools_and_carries_the_pages() {
        let r = ApiReader::new("https://api.example", "k".into(), "");
        let b = r.body("sys", "read it", &[png(), Page { mime: "application/pdf".into(), bytes: b"%PDF".to_vec() }]);
        assert!(b.get("tools").is_none());
        assert_eq!(b["model"], default_api_model());
        let content = b["messages"][0]["content"].as_array().unwrap();
        assert_eq!(content[0]["type"], "image");
        assert_eq!(content[0]["source"]["media_type"], "image/png");
        assert_eq!(content[1]["type"], "document");
        assert_eq!(content[2]["text"], "read it");
        assert_eq!(r.name(), format!("api:{}", default_api_model()));
    }

    /// With no model in the settings, letters are read by the model `sonnet` names in the picker,
    /// so a new Sonnet reaches them with the alias. It has to see the pages.
    #[test]
    fn the_default_model_follows_the_sonnet_alias() {
        use crate::drivers::{engines::EngineId, model_catalog::facts};
        let sonnet = facts(Some(EngineId::Claude), "sonnet");
        for unset in ["", "  ", "claude"] {
            let b = ApiReader::new("https://api.example", "k".into(), unset).body("sys", "read it", &[]);
            assert_eq!(b["model"].as_str(), sonnet.catalog_id, "{unset:?}");
        }
        assert_eq!(sonnet.abilities.vision, Some(true));
        // A model the settings do name is used as it is
        let b = ApiReader::new("https://api.example", "k".into(), "claude-opus-5-5").body("sys", "read it", &[]);
        assert_eq!(b["model"], "claude-opus-5-5");
    }

    #[test]
    fn the_cli_runs_toolless_and_takes_the_letter_on_stdin() {
        let r = CliReader::new("/bin/claude", "claude-opus-5-5");
        let a = r.args("sys");
        let tools = a.iter().position(|x| x == "--tools").unwrap();
        assert_eq!(a[tools + 1], "");
        for flag in ["--strict-mcp-config", "--safe-mode", "--no-session-persistence"] {
            assert!(a.iter().any(|x| x == flag), "{flag}");
        }
        assert!(!a.iter().any(|x| x.contains("read it")));
        let line = CliReader::stdin_line("read it", &[png()]);
        let v: serde_json::Value = serde_json::from_str(line.trim()).unwrap();
        assert_eq!(v["message"]["content"][0]["type"], "image");
        assert_eq!(v["message"]["content"][1]["text"], "read it");
    }

    #[test]
    fn the_cli_result_comes_from_the_result_event() {
        let out = "{\"type\":\"system\"}\n{\"type\":\"result\",\"is_error\":false,\"result\":\"{}\"}\n";
        assert_eq!(CliReader::result_of(out).unwrap(), "{}");
        assert!(CliReader::result_of("{\"type\":\"result\",\"is_error\":true}").is_err());
        assert!(CliReader::result_of("garbage").is_err());
    }

    #[test]
    fn a_read_estimated_over_60k_tokens_is_refused_and_pages_count() {
        assert!(guard("s", &"x".repeat(150_000), &[]).is_ok());
        assert_eq!(guard("s", &"x".repeat(180_003), &[]), Err(CallError::TooLong(TOO_LONG.into())));
        let pages = vec![png(); 5];
        assert_eq!(estimate_tokens("", "abc", &pages), 1 + 5 * TOKENS_PER_PAGE);
    }

    #[test]
    fn gateway_errors_keep_its_own_sentence_only() {
        let paused = r#"{"type":"error","error":{"type":"kwant_ai_paused","message":"kwant's AI has reached this month's limit and pauses until Jan 1.","resets_at":"2027-01-01T00:00:00Z"}}"#;
        match call_error(402, paused) {
            CallError::Paused { message, resets_at } => {
                assert!(message.contains("pauses until Jan 1"));
                assert_eq!(resets_at.unwrap().to_rfc3339(), "2027-01-01T00:00:00+00:00");
            }
            e => panic!("{e:?}"),
        }
        // Its other 402s are not a used-up month, a code kwant doesn't know yet included
        for code in ["kwant_ai_not_active", "kwant_ai_something_new"] {
            let off = format!(r#"{{"type":"error","error":{{"type":"{code}","message":"This kwant is suspended, so its AI is off."}}}}"#);
            assert_eq!(call_error(402, &off), CallError::NotActive("This kwant is suspended, so its AI is off.".into()));
            let bare = format!(r#"{{"error":{{"type":"{code}"}}}}"#);
            assert_eq!(call_error(402, &bare), CallError::Other("the model API answered 402".into()));
        }
        // A pause for everyone names no day
        let fleet = r#"{"type":"error","error":{"type":"kwant_ai_paused","reason":"fleet","message":"kwant's AI is paused for everyone."}}"#;
        assert_eq!(call_error(402, fleet), CallError::Paused { message: "kwant's AI is paused for everyone.".into(), resets_at: None });
        // A 402 that isn't the gateway's reads as before
        assert!(matches!(call_error(402, r#"{"error":{"type":"billing_error"}}"#), CallError::Paused { resets_at: None, .. }));
        assert_eq!(call_error(413, "{}"), CallError::TooLong(TOO_LONG.into()));
        assert!(matches!(call_error(503, "{}"), CallError::Unavailable(_)));
        // Another provider's message is not passed on
        let other = r#"{"type":"error","error":{"type":"invalid_request_error","message":"secret text echoed"}}"#;
        assert_eq!(call_error(400, other), CallError::Other("the model API answered 400".into()));
    }

    #[test]
    fn the_messages_url_ends_at_one_v1() {
        assert_eq!(messages_url("https://ai.kwant.si/v1"), "https://ai.kwant.si/v1/messages");
        assert_eq!(messages_url("https://api.anthropic.com/"), "https://api.anthropic.com/v1/messages");
    }
}
