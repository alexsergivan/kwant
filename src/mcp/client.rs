//! A small MCP client: JSON-RPC over a child process's stdio, or over streamable HTTP.
//! Supports what kwnt needs: initialize, tools/list, tools/call, timeouts and clean shutdown.

use super::device::{DeviceAccess, ToCall};
use crate::db::models::McpServer;
use crate::device_link::words::{CallFail, Why};
use futures::{FutureExt, StreamExt};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex as StdMutex};
use std::time::Duration;
use thiserror::Error;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin, Command};
use tokio::sync::{oneshot, Mutex, Notify};
use tokio::task::JoinHandle;
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

pub const PROTOCOL_VERSION: &str = "2025-06-18";
/// Variables a stdio server inherits from kwnt; everything else (API keys…) stays private.
const INHERITED_ENV: [&str; 5] = ["PATH", "HOME", "USER", "LANG", "TMPDIR"];
const STDERR_TAIL_BYTES: usize = 4096;
const MAX_TOOL_PAGES: usize = 20;
/// How many times one client starts a stdio server again after it exited (mcp-stdio-respawn), so
/// a server that crashes on start can't spin. A client lives for one turn.
const MAX_RESPAWNS: usize = 3;
/// How long a cancelled HTTP call waits for its server to take the notice.
const CANCEL_NOTICE_WAIT: Duration = Duration::from_secs(2);

#[derive(Error, Debug)]
pub enum McpError {
    #[error("could not start server: {0}")]
    Spawn(String),
    #[error("timed out after {0}s waiting for {1}")]
    Timeout(u64, String),
    #[error("server closed the connection")]
    Closed,
    #[error("server error {code}: {message}")]
    Rpc { code: i64, message: String },
    #[error("transport error: {0}")]
    Transport(String),
    /// HTTP 401: the server wants a (new) access token. Keeps its `WWW-Authenticate` header.
    /// `key`: the request carried a key header ([`is_key_header`]), so the fix is a new key, not
    /// a sign-in (sign-in-wall-uses-tools E: GitHub's MCP server takes a key and has no sign-in).
    #[error("transport error: HTTP 401 Unauthorized ({})", unauthorized_hint(.key))]
    Unauthorized { www_authenticate: Option<String>, key: bool },
    #[error("invalid response: {0}")]
    Protocol(String),
    /// The server failed before the handshake completed; keeps what it wrote to stderr.
    #[error("{message}")]
    Startup { message: String, stderr_tail: String },
    /// The caller cancelled this one call ([`McpClient::call_tool_or_cancel`]), with its reason. It
    /// may have run, or done part of its work, unless it was cancelled before it was sent.
    #[error("cancelled: {0}")]
    Cancelled(String),
    /// A call to a server shared from a Mac gave no result; the words say whether it ran.
    #[error("{0}")]
    Device(CallFail),
}

/// What a 401 tells the person to do: sign in for a server that signs in (OAuth), put in a new
/// key for one that sends a key header.
pub fn unauthorized_hint(key: &bool) -> &'static str {
    if *key {
        UNAUTHORIZED_KEY_HINT
    } else {
        "sign in to this server from the Tools screen"
    }
}

/// [`unauthorized_hint`] for a server with a key header.
pub const UNAUTHORIZED_KEY_HINT: &str = "the secret saved for this server was rejected; edit the server in Tools and paste a new one";

/// Whether a stored header carries a key or token (`Authorization`, `X-API-Key`, `X-Auth-Token`…).
/// Header names only: values are never read.
pub fn is_key_header(name: &str) -> bool {
    let n = name.trim().to_ascii_lowercase();
    n == "authorization"
        || n == "proxy-authorization"
        || n == "cookie"
        || ["key", "token", "secret", "auth", "password"].iter().any(|w| n.contains(w))
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct McpTool {
    pub name: String,
    pub description: Option<String>,
    pub input_schema: Value,
    /// The server marks it read-only (`readOnlyHint: true`). As the MCP spec says,
    /// `destructiveHint` means something only when `readOnlyHint` is false, so it's ignored here
    /// (Home Assistant sends both on every read). The server's own claim: kwnt can't check it.
    #[serde(default)]
    pub read_only: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ToolCallResult {
    pub text: String,
    pub is_error: bool,
    /// 26h: the whole `tools/call` result, so the caller can save the files in it
    /// ([`super::media`]); `text` stands each of them in as `[image: <mime>]`.
    pub raw: Value,
}

/// One `tools/list` entry, or `None` when it has no name.
pub(crate) fn tool_from_list_entry(t: &Value) -> Option<McpTool> {
    Some(McpTool {
        name: t["name"].as_str()?.to_string(),
        description: t["description"].as_str().map(str::to_string),
        input_schema: t.get("inputSchema").cloned().unwrap_or_else(|| json!({"type": "object"})),
        read_only: t["annotations"]["readOnlyHint"].as_bool() == Some(true),
    })
}

type Pending = Arc<StdMutex<HashMap<i64, oneshot::Sender<Value>>>>;

/// Ends one call when it completes, with the reason ([`McpClient::call_tool_or_cancel`]).
type Cancel<'a> = Pin<&'a mut (dyn Future<Output = String> + Send + 'a)>;

/// When a call last heard `notifications/progress` (mcp-progress-keeps-alive).
type Clock = Arc<StdMutex<Instant>>;
/// The idle clock of each `tools/call` kwnt waits on, by its progress token (its request id).
/// One per client: it outlives a stdio restart, and both transports' readers touch it.
type Progress = Arc<StdMutex<HashMap<i64, Clock>>>;

/// Call `id`'s idle clock, held in [`Progress`] while kwnt waits for that call. Dropping it takes
/// the clock out on every way the wait ends: reply, timeout, error, or a turn that drops the call.
struct ProgressWatch {
    map: Progress,
    id: i64,
    clock: Clock,
}

impl ProgressWatch {
    fn new(map: &Progress, id: i64) -> Self {
        let clock: Clock = Arc::new(StdMutex::new(Instant::now()));
        map.lock().unwrap().insert(id, clock.clone());
        Self { map: map.clone(), id, clock }
    }
}

impl Drop for ProgressWatch {
    fn drop(&mut self) {
        if let Ok(mut map) = self.map.lock() {
            map.remove(&self.id);
        }
    }
}

/// A `notifications/progress` for a call kwnt waits on starts that call's idle window again.
/// Anything else, and a token kwnt didn't hand out (or a string that isn't one), changes nothing.
fn note_progress(progress: &Progress, msg: &Value) -> bool {
    if msg["method"] != "notifications/progress" || msg.get("id").is_some() {
        return false;
    }
    let token = &msg["params"]["progressToken"];
    let Some(token) = token.as_i64().or_else(|| token.as_str().and_then(|t| t.parse().ok())) else {
        return false;
    };
    let Some(clock) = progress.lock().ok().and_then(|p| p.get(&token).cloned()) else {
        return false;
    };
    *clock.lock().unwrap() = Instant::now();
    true
}

/// Why kwnt stopped waiting: `Idle`, no reply and no progress for the server's `timeout_secs`;
/// `Ceiling`, the call ran for the whole [`McpClient::ceiling`] however much progress it sent.
#[derive(Debug, Clone, Copy, PartialEq)]
enum GaveUp {
    Idle,
    Ceiling,
}

/// Waits for `fut` until `idle` passes since `clock` last moved (since the start with no clock),
/// or `ceiling` since the start, whichever comes first. A clock older than this wait's start
/// counts from the start: a `tools/call` retried after a stdio respawn gets a full `idle`, not
/// what the restart left of it.
async fn wait_alive<F: Future>(fut: F, idle: Duration, ceiling: Duration, clock: Option<&Clock>) -> Result<F::Output, GaveUp> {
    let started = Instant::now();
    let last = || clock.map(|c| *c.lock().unwrap()).unwrap_or(started).max(started);
    tokio::pin!(fut);
    loop {
        let seen = last();
        let deadline = (seen + idle).min(started + ceiling);
        if let Ok(out) = tokio::time::timeout_at(deadline, &mut fut).await {
            return Ok(out);
        }
        if Instant::now() >= started + ceiling {
            return Err(GaveUp::Ceiling);
        }
        if last() == seen {
            return Err(GaveUp::Idle);
        }
    }
}

/// What a caller that keeps a stdio server running for days wants besides [`McpClient::connect`]
/// (mac-link: the Mac app sharing a server). A restart starts the server with the same ones.
#[derive(Clone, Default)]
pub struct StdioOptions {
    /// Starts the server as the leader of its own process group, so the caller can end everything
    /// it started. Ending that group is the caller's job: the client kills only the server itself.
    pub own_process_group: bool,
    /// The pid of every process this client starts, restarts included.
    pub on_spawn: Option<Arc<dyn Fn(u32) + Send + Sync>>,
    /// Told when the server says its tool list changed.
    pub tools_changed: Option<Arc<Notify>>,
    /// Keeps what the server writes to stderr out of kwnt's log: it can hold what a call was
    /// given, and [`McpClient::stderr_tail`] still has it.
    pub private_stderr: bool,
}

struct StdioTransport {
    child: Mutex<Option<Child>>,
    stdin: Arc<Mutex<Option<ChildStdin>>>,
    pending: Pending,
    closed: Arc<AtomicBool>,
    stderr_tail: Arc<StdMutex<String>>,
    tasks: StdMutex<Vec<JoinHandle<()>>>,
}

/// A stdio server, and what it takes to start it again when it exits mid-turn (mcp-stdio-respawn).
/// Calls clone `current` and send on that; a restart swaps in a new one.
struct StdioConn {
    current: StdMutex<Arc<StdioTransport>>,
    server: McpServer,
    cwd: Option<PathBuf>,
    options: StdioOptions,
    /// Held while the server is started again, so calls that found it exited start it once.
    restart: Mutex<()>,
    respawns: AtomicUsize,
    /// Set once `connect`'s handshake succeeded, cleared by `shutdown`: only a live client restarts.
    live: AtomicBool,
}

impl StdioConn {
    fn current(&self) -> Arc<StdioTransport> {
        self.current.lock().unwrap().clone()
    }

    /// What of a process's stderr goes into a log line.
    fn logged(&self, s: &StdioTransport) -> String {
        if self.options.private_stderr {
            String::new()
        } else {
            s.tail().trim().to_string()
        }
    }
}

/// Why a stdio request failed. `Unsent`: the message never reached the server (it had already
/// exited, or the write failed), so it is safe to send again on a new process.
enum StdioFail {
    Unsent,
    Error(McpError),
}

impl StdioFail {
    fn into_error(self) -> McpError {
        match self {
            StdioFail::Unsent => McpError::Closed,
            StdioFail::Error(e) => e,
        }
    }
}

struct HttpTransport {
    client: reqwest::Client,
    url: String,
    headers: reqwest::header::HeaderMap,
    /// A stored header carries a key ([`is_key_header`]): a 401 means that key was rejected.
    key: bool,
    session_id: StdMutex<Option<String>>,
    protocol_version: StdMutex<Option<String>>,
    /// Held while a new session is started after a 404, so calls that got the same 404 wait for
    /// it and then use the new id instead of starting one each.
    restart: Mutex<()>,
}

/// Why one HTTP POST failed. `SessionGone`: the server answered 404 to a message that carried our
/// session id `sent`, so it no longer knows that session (it restarted); the MCP spec says the
/// client starts a new one.
enum PostFail {
    SessionGone { sent: String },
    Error(McpError),
}

impl From<McpError> for PostFail {
    fn from(e: McpError) -> Self {
        PostFail::Error(e)
    }
}

impl PostFail {
    /// The error a caller sees: a 404 reads as it always did.
    fn into_error(self) -> McpError {
        match self {
            PostFail::SessionGone { .. } => McpError::Transport(format!("HTTP {}", reqwest::StatusCode::NOT_FOUND)),
            PostFail::Error(e) => e,
        }
    }
}

/// A server shared from a Mac (mac-link). Nothing is started or connected here: the Mac runs it,
/// and its tools are the ones the Mac last sent.
struct DeviceConn {
    access: DeviceAccess,
    /// Ends every call this client has running; replaced once used ([`McpClient::cancel_pending`]).
    stop: StdMutex<CancellationToken>,
}

enum Transport {
    Stdio(StdioConn),
    Http(HttpTransport),
    Device(DeviceConn),
}

pub struct McpClient {
    pub server_name: String,
    /// The stored server's id, for what kwnt notes about it ([`super::home_floor`]); empty for
    /// a server that isn't stored.
    server_id: String,
    pub server_info: Value,
    timeout: Duration,
    /// Longest a call may run while its server keeps sending progress: [`super::MAX_TIMEOUT_SECS`].
    /// A field so tests can make it short.
    ceiling: Duration,
    progress: Progress,
    next_id: AtomicI64,
    transport: Transport,
}

async fn write_line(stdin: &Mutex<Option<ChildStdin>>, msg: &Value) -> Result<(), McpError> {
    let mut guard = stdin.lock().await;
    let pipe = guard.as_mut().ok_or(McpError::Closed)?;
    let mut line = serde_json::to_vec(msg).map_err(|e| McpError::Protocol(e.to_string()))?;
    line.push(b'\n');
    pipe.write_all(&line).await.map_err(|_| McpError::Closed)?;
    pipe.flush().await.map_err(|_| McpError::Closed)
}

/// MCP's `notifications/cancelled` for request `id`: the server may stop that call and undo what it
/// had started. Built the same way for kwnt's own timeout and for a turn that ends.
fn cancelled_notice(id: i64, reason: &str) -> Value {
    json!({"jsonrpc": "2.0", "method": "notifications/cancelled", "params": {"requestId": id, "reason": reason}})
}

fn rpc_error(err: &Value) -> McpError {
    McpError::Rpc {
        code: err["code"].as_i64().unwrap_or(0),
        message: err["message"].as_str().unwrap_or("unknown error").to_string(),
    }
}

fn response_id(msg: &Value) -> Option<i64> {
    if msg.get("method").is_some() || (msg.get("result").is_none() && msg.get("error").is_none()) {
        return None;
    }
    msg.get("id")?.as_i64()
}

/// Text an agent can read from a `tools/call` result.
fn result_text(result: &Value) -> String {
    result_text_with(result, |_| None)
}

/// [`result_text`], with `instead(i)` standing in for the `i`th content part when it gives a line
/// (26h: what became of a picture kwnt saved).
pub(crate) fn result_text_with(result: &Value, instead: impl Fn(usize) -> Option<String>) -> String {
    let mut parts = Vec::new();
    for (i, item) in result["content"].as_array().into_iter().flatten().enumerate() {
        if let Some(line) = instead(i) {
            parts.push(line);
            continue;
        }
        match item["type"].as_str().unwrap_or("") {
            "text" => parts.push(item["text"].as_str().unwrap_or("").to_string()),
            "image" => parts.push(format!("[image: {}]", item["mimeType"].as_str().unwrap_or("?"))),
            "audio" => parts.push(format!("[audio: {}]", item["mimeType"].as_str().unwrap_or("?"))),
            "resource" => parts.push(
                item["resource"]["text"]
                    .as_str()
                    .map(str::to_string)
                    .unwrap_or_else(|| format!("[resource: {}]", item["resource"]["uri"].as_str().unwrap_or("?"))),
            ),
            "resource_link" => parts.push(format!("[resource link: {}]", item["uri"].as_str().unwrap_or("?"))),
            other => parts.push(format!("[{other} content]")),
        }
    }
    if parts.is_empty() {
        if let Some(structured) = result.get("structuredContent") {
            return structured.to_string();
        }
    }
    parts.join("\n")
}

impl McpClient {
    /// Starts or connects to `server` and completes the MCP handshake. Stdio servers run in `cwd`.
    pub async fn connect(server: &McpServer, cwd: Option<&Path>) -> Result<Self, McpError> {
        Self::connect_with(server, cwd, StdioOptions::default()).await
    }

    /// [`Self::connect`] with [`StdioOptions`]; they change nothing for a server over HTTP.
    pub async fn connect_with(server: &McpServer, cwd: Option<&Path>, options: StdioOptions) -> Result<Self, McpError> {
        let progress: Progress = Arc::default();
        let transport = match server.transport.as_str() {
            "stdio" => Transport::Stdio(StdioConn {
                current: StdMutex::new(Arc::new(Self::spawn_stdio(server, cwd, &options, progress.clone())?)),
                server: server.clone(),
                cwd: cwd.map(Path::to_path_buf),
                options,
                restart: Mutex::new(()),
                respawns: AtomicUsize::new(0),
                live: AtomicBool::new(false),
            }),
            "http" => Transport::Http(Self::http_transport(server)?),
            other => return Err(McpError::Spawn(format!("unknown transport '{other}'"))),
        };
        let mut client = Self::over(server, transport, progress);
        match client.handshake().await {
            Ok(()) => {
                if let Transport::Stdio(conn) = &client.transport {
                    conn.live.store(true, Ordering::SeqCst);
                }
                Ok(client)
            }
            Err(e @ McpError::Unauthorized { .. }) => Err(e),
            Err(e) => {
                client.shutdown().await;
                Err(McpError::Startup { message: e.to_string(), stderr_tail: client.stderr_tail() })
            }
        }
    }

    fn spawn_stdio(
        server: &McpServer,
        cwd: Option<&Path>,
        options: &StdioOptions,
        progress: Progress,
    ) -> Result<StdioTransport, McpError> {
        let program = server.command.as_deref().ok_or_else(|| McpError::Spawn("no command".into()))?;
        let mut cmd = Command::new(program);
        cmd.args(&server.args).env_clear();
        for key in INHERITED_ENV {
            if let Ok(v) = std::env::var(key) {
                cmd.env(key, v);
            }
        }
        cmd.envs(&server.env);
        if let Some(dir) = cwd.filter(|d| d.is_dir()) {
            cmd.current_dir(dir);
        }
        cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).kill_on_drop(true);
        if options.own_process_group {
            crate::drivers::cli::own_process_group(&mut cmd);
        }
        let mut child = cmd.spawn().map_err(|e| McpError::Spawn(format!("{program}: {e}")))?;
        if let (Some(told), Some(pid)) = (&options.on_spawn, child.id()) {
            told(pid);
        }
        let tools_changed = options.tools_changed.clone();

        let stdin = Arc::new(Mutex::new(child.stdin.take()));
        let stdout = child.stdout.take().ok_or_else(|| McpError::Spawn("no stdout".into()))?;
        let mut stderr = child.stderr.take().ok_or_else(|| McpError::Spawn("no stderr".into()))?;
        let pending: Pending = Arc::default();
        let closed = Arc::new(AtomicBool::new(false));
        let stderr_tail = Arc::new(StdMutex::new(String::new()));

        let reader = {
            let (pending, closed, stdin) = (pending.clone(), closed.clone(), stdin.clone());
            tokio::spawn(async move {
                let mut lines = BufReader::new(stdout).lines();
                while let Ok(Some(line)) = lines.next_line().await {
                    let Ok(msg) = serde_json::from_str::<Value>(line.trim()) else {
                        tracing::debug!("ignoring non-JSON line from MCP server");
                        continue;
                    };
                    if let Some(id) = response_id(&msg) {
                        if let Some(tx) = pending.lock().ok().and_then(|mut p| p.remove(&id)) {
                            let _ = tx.send(msg);
                        }
                    } else if let (Some(method), Some(id)) = (msg["method"].as_str(), msg.get("id")) {
                        // Requests from the server: answer ping, decline the rest
                        let reply = if method == "ping" {
                            json!({"jsonrpc": "2.0", "id": id, "result": {}})
                        } else {
                            json!({"jsonrpc": "2.0", "id": id, "error": {"code": -32601, "message": "method not supported by kwnt"}})
                        };
                        let _ = write_line(&stdin, &reply).await;
                    } else {
                        // Notifications: progress keeps the call it names alive; a changed tool list
                        // is passed on to whoever asked; the rest are ignored
                        if let Some(changed) = tools_changed.as_ref().filter(|_| msg["method"] == "notifications/tools/list_changed") {
                            changed.notify_one();
                        }
                        note_progress(&progress, &msg);
                    }
                }
                closed.store(true, Ordering::SeqCst);
                // Dropping the senders wakes every waiting request with `Closed`
                if let Ok(mut p) = pending.lock() {
                    p.clear();
                }
            })
        };
        let stderr_task = {
            let tail = stderr_tail.clone();
            tokio::spawn(async move {
                let mut buf = [0u8; 1024];
                while let Ok(n) = stderr.read(&mut buf).await {
                    if n == 0 {
                        break;
                    }
                    if let Ok(mut t) = tail.lock() {
                        t.push_str(&String::from_utf8_lossy(&buf[..n]));
                        if t.len() > STDERR_TAIL_BYTES {
                            let mut cut = t.len() - STDERR_TAIL_BYTES;
                            while !t.is_char_boundary(cut) {
                                cut += 1;
                            }
                            t.drain(..cut);
                        }
                    }
                }
            })
        };

        Ok(StdioTransport {
            child: Mutex::new(Some(child)),
            stdin,
            pending,
            closed,
            stderr_tail,
            tasks: StdMutex::new(vec![reader, stderr_task]),
        })
    }

    fn http_transport(server: &McpServer) -> Result<HttpTransport, McpError> {
        let url = server.url.clone().ok_or_else(|| McpError::Spawn("no url".into()))?;
        let mut headers = reqwest::header::HeaderMap::new();
        for (k, v) in &server.headers {
            let name = reqwest::header::HeaderName::from_bytes(k.as_bytes())
                .map_err(|_| McpError::Spawn(format!("invalid header name '{k}'")))?;
            let mut value = reqwest::header::HeaderValue::from_str(v)
                .map_err(|_| McpError::Spawn(format!("invalid value for header '{k}'")))?;
            value.set_sensitive(true);
            headers.insert(name, value);
        }
        let client = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|e| McpError::Spawn(e.to_string()))?;
        Ok(HttpTransport {
            client,
            url,
            key: server.headers.keys().any(|k| is_key_header(k)),
            headers,
            session_id: StdMutex::new(None),
            protocol_version: StdMutex::new(None),
            restart: Mutex::new(()),
        })
    }

    fn over(server: &McpServer, transport: Transport, progress: Progress) -> Self {
        Self {
            server_name: server.name.clone(),
            server_id: server.id.clone(),
            server_info: Value::Null,
            timeout: Duration::from_secs(server.timeout_secs.clamp(1, super::MAX_TIMEOUT_SECS) as u64),
            ceiling: Duration::from_secs(super::MAX_TIMEOUT_SECS as u64),
            progress,
            next_id: AtomicI64::new(1),
            transport,
        }
    }

    /// A client for a server shared from a Mac. It needs no connection now: the Mac may be away,
    /// and its tools are offered all the same.
    pub async fn connect_device(server: &McpServer, access: &DeviceAccess) -> Result<Self, McpError> {
        let transport = Transport::Device(DeviceConn { access: access.clone(), stop: Default::default() });
        let mut client = Self::over(server, transport, Progress::default());
        client.server_info = client.saved(access).await?.0;
        super::home_floor::note_server_info(&client.server_id, &client.server_info);
        Ok(client)
    }

    /// What the Mac last said about the shared server and its tools.
    async fn saved(&self, access: &DeviceAccess) -> Result<(Value, Vec<McpTool>), McpError> {
        let saved = access.calls.saved(&self.server_id).await.map_err(McpError::Protocol)?;
        saved.ok_or_else(|| McpError::Device(CallFail::new(Why::Off, &self.server_name, "")))
    }

    /// Whether a call can reach the server now, asked before anyone is asked to allow it. Only a
    /// server shared from a Mac can say no; the others find out when they are called. Gives such a
    /// server's mark, for [`Self::call_allowed`].
    pub async fn ready(&self) -> Result<Option<String>, McpError> {
        match &self.transport {
            Transport::Device(d) => {
                let ready = d.access.calls.ready(&self.server_id, &self.server_name, &d.access.caller.kwant_id).await;
                ready.map(Some).map_err(McpError::Device)
            }
            Transport::Stdio(_) | Transport::Http(_) => Ok(None),
        }
    }

    /// One call to a server shared from a Mac. Every way out drops the call, which cancels it there.
    async fn device_call(
        &self,
        d: &DeviceConn,
        name: &str,
        arguments: &Value,
        timeout: Duration,
        mark: Option<&str>,
        cancel: Option<Cancel<'_>>,
    ) -> Result<Value, McpError> {
        let stop = d.stop.lock().unwrap().clone();
        let cancelled = async {
            match cancel {
                Some(cancel) => cancel.await,
                None => std::future::pending().await,
            }
        };
        let call = ToCall {
            server_id: &self.server_id,
            server_name: &self.server_name,
            tool: name,
            arguments,
            timeout,
            caller: &d.access.caller,
            mark,
        };
        tokio::select! {
            biased;
            why = cancelled => Err(McpError::Cancelled(why)),
            _ = stop.cancelled() => Err(McpError::Cancelled("stopped".into())),
            done = d.access.calls.call(call) => done.map_err(McpError::Device),
        }
    }

    fn initialize_params() -> Value {
        json!({
            "protocolVersion": PROTOCOL_VERSION,
            "capabilities": {},
            "clientInfo": {"name": "kwnt", "version": env!("CARGO_PKG_VERSION")},
        })
    }

    async fn handshake(&mut self) -> Result<(), McpError> {
        let result = self.request("initialize", Self::initialize_params()).await?;
        self.server_info = result.get("serverInfo").cloned().unwrap_or(Value::Null);
        // 26f: what the server says it is decides whether its locks always ask
        super::home_floor::note_server_info(&self.server_id, &self.server_info);
        if let Transport::Http(ref http) = self.transport {
            let version = result["protocolVersion"].as_str().unwrap_or(PROTOCOL_VERSION).to_string();
            *http.protocol_version.lock().unwrap() = Some(version);
        }
        self.notify("notifications/initialized", json!({})).await
    }

    /// The last few KB the server wrote to stderr (stdio only).
    pub fn stderr_tail(&self) -> String {
        match &self.transport {
            Transport::Stdio(conn) => conn.current().tail(),
            Transport::Http(_) | Transport::Device(_) => String::new(),
        }
    }

    pub async fn list_tools(&self) -> Result<Vec<McpTool>, McpError> {
        if let Transport::Device(d) = &self.transport {
            let tools = self.saved(&d.access).await?.1;
            super::home_floor::note_tools(&self.server_id, tools.iter().map(|t| (t.name.as_str(), t.read_only)));
            return Ok(tools);
        }
        let tools: Vec<McpTool> = self.list_tool_entries().await?.iter().filter_map(tool_from_list_entry).collect();
        super::home_floor::note_tools(&self.server_id, tools.iter().map(|t| (t.name.as_str(), t.read_only)));
        Ok(tools)
    }

    /// The `tools/list` entries as the server sent them, all pages.
    pub async fn list_tool_entries(&self) -> Result<Vec<Value>, McpError> {
        let mut entries = Vec::new();
        let mut cursor: Option<String> = None;
        for _ in 0..MAX_TOOL_PAGES {
            let params = match &cursor {
                Some(c) => json!({"cursor": c}),
                None => json!({}),
            };
            let result = self.request("tools/list", params).await?;
            let page = result["tools"].as_array().ok_or_else(|| McpError::Protocol("tools/list without tools".into()))?;
            entries.extend(page.iter().cloned());
            cursor = result["nextCursor"].as_str().map(str::to_string);
            if cursor.is_none() {
                break;
            }
        }
        Ok(entries)
    }

    pub async fn call_tool(&self, name: &str, arguments: Value) -> Result<ToolCallResult, McpError> {
        self.call(name, arguments, self.timeout, None, None).await
    }

    /// [`Self::call_tool`] for a call that was allowed for the server with this `mark`
    /// ([`Self::ready`]). Only a server shared from a Mac has one: another one in its place by now
    /// doesn't get the call.
    pub async fn call_allowed(&self, name: &str, arguments: Value, mark: Option<&str>) -> Result<ToolCallResult, McpError> {
        self.call(name, arguments, self.timeout, mark, None).await
    }

    /// [`Self::call_tool`] that ends with [`McpError::Cancelled`] once `cancel` completes with a
    /// reason. Only this call ends: the server gets one `notifications/cancelled` with its id, a late
    /// answer is dropped, and every other call on this client goes on. For a client that several
    /// callers share, where [`Self::cancel_pending`] and dropping the call are both wrong: the first
    /// ends everyone's calls, the second tells the server nothing.
    ///
    /// Already complete: nothing is sent. While a stdio server is being started again, the call ends
    /// once that is done, because the others wait for the same start.
    pub async fn call_tool_or_cancel(
        &self,
        name: &str,
        arguments: Value,
        cancel: impl Future<Output = String> + Send,
    ) -> Result<ToolCallResult, McpError> {
        let cancel = std::pin::pin!(cancel);
        self.call(name, arguments, self.timeout, None, Some(cancel)).await
    }

    /// [`Self::call_tool_or_cancel`] that gives up after `idle` without a reply or progress, for a
    /// caller told how long each call may take (mac-link: the server's row decides, not this client).
    pub async fn call_tool_within(
        &self,
        name: &str,
        arguments: Value,
        idle: Duration,
        cancel: impl Future<Output = String> + Send,
    ) -> Result<ToolCallResult, McpError> {
        let cancel = std::pin::pin!(cancel);
        self.call(name, arguments, idle, None, Some(cancel)).await
    }

    async fn call(
        &self,
        name: &str,
        arguments: Value,
        idle: Duration,
        mark: Option<&str>,
        cancel: Option<Cancel<'_>>,
    ) -> Result<ToolCallResult, McpError> {
        let args = if arguments.is_object() { arguments } else { json!({}) };
        let result = match &self.transport {
            Transport::Device(d) => self.device_call(d, name, &args, idle, mark, cancel).await?,
            Transport::Stdio(_) | Transport::Http(_) => {
                self.send("tools/call", json!({"name": name, "arguments": args}), true, idle, cancel).await?
            }
        };
        Ok(ToolCallResult {
            text: result_text(&result),
            is_error: result["isError"].as_bool().unwrap_or(false),
            raw: result,
        })
    }

    async fn request(&self, method: &str, params: Value) -> Result<Value, McpError> {
        self.send(method, params, false, self.timeout, None).await
    }

    /// One request. With `progress` (only `tools/call`), it carries `_meta.progressToken` = its id,
    /// and the server's `notifications/progress` for it keep the wait going past `timeout`, up to
    /// `ceiling` in total (mcp-progress-keeps-alive). `cancel` ends it early.
    async fn send(
        &self,
        method: &str,
        mut params: Value,
        progress: bool,
        idle: Duration,
        cancel: Option<Cancel<'_>>,
    ) -> Result<Value, McpError> {
        let id = self.next_id.fetch_add(1, Ordering::SeqCst);
        let watch = progress.then(|| {
            params["_meta"] = json!({"progressToken": id});
            ProgressWatch::new(&self.progress, id)
        });
        let msg = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params});
        let response = match &self.transport {
            Transport::Stdio(conn) => self.stdio_call(conn, id, method, &msg, idle, cancel).await?,
            Transport::Http(h) => {
                let clock = watch.as_ref().map(|w| &w.clock);
                let answer = wait_alive(self.http_post(h, &msg, Some(id)), idle, self.ceiling, clock);
                self.http_or_cancel(id, answer, cancel)
                    .await?
                    .map_err(|why| self.gave_up(why, method, idle))??
                    .ok_or_else(|| McpError::Protocol(format!("no response to {method}")))?
            }
            Transport::Device(_) => return Err(McpError::Protocol(format!("a shared server takes no {method} from here"))),
        };
        drop(watch);
        if let Some(err) = response.get("error") {
            return Err(rpc_error(err));
        }
        Ok(response.get("result").cloned().unwrap_or(Value::Null))
    }

    /// Waits for `answer` to HTTP request `id`, or until `cancel` completes. The POST is dropped then,
    /// and the server is told as well, because a dropped connection alone cancels nothing in MCP.
    async fn http_or_cancel<T>(&self, id: i64, answer: impl Future<Output = T>, cancel: Option<Cancel<'_>>) -> Result<T, McpError> {
        let Some(mut cancel) = cancel else { return Ok(answer.await) };
        if let Some(why) = cancel.as_mut().now_or_never() {
            return Err(McpError::Cancelled(why));
        }
        let why = tokio::select! {
            biased;
            done = answer => return Ok(done),
            why = cancel => why,
        };
        let notice = self.notify("notifications/cancelled", json!({"requestId": id, "reason": why}));
        let _ = tokio::time::timeout(CANCEL_NOTICE_WAIT, notice).await;
        Err(McpError::Cancelled(why))
    }

    /// Sends one request to a stdio server. When the server had already exited and the message
    /// never reached it, starts the server again ([`Self::respawn`]) and sends it there, once.
    /// A message that was written is never sent again: the server may have acted on it before it
    /// died, so that call gets `Closed` and the next call restarts the server.
    async fn stdio_call(
        &self,
        conn: &StdioConn,
        id: i64,
        method: &str,
        msg: &Value,
        idle: Duration,
        mut cancel: Option<Cancel<'_>>,
    ) -> Result<Value, McpError> {
        let seen = conn.current();
        match self.stdio_request(&seen, id, method, msg, idle, &mut cancel).await {
            Err(StdioFail::Unsent) if conn.live.load(Ordering::SeqCst) => {}
            other => return other.map_err(StdioFail::into_error),
        }
        let fresh = self.respawn(conn, &seen).await?;
        self.stdio_request(&fresh, id, method, msg, idle, &mut cancel).await.map_err(StdioFail::into_error)
    }

    /// Starts the stdio server again after process `dead` exited: stops what is left of it, spawns
    /// the same command in the same folder and does the handshake. When another call already
    /// replaced `dead`, returns that one instead (compare before replacing). Past
    /// [`MAX_RESPAWNS`] for this client, or when the new process fails its handshake, `Closed`.
    async fn respawn(&self, conn: &StdioConn, dead: &Arc<StdioTransport>) -> Result<Arc<StdioTransport>, McpError> {
        let _one_at_a_time = conn.restart.lock().await;
        let now = conn.current();
        if !Arc::ptr_eq(&now, dead) {
            return Ok(now);
        }
        let used = conn.respawns.load(Ordering::SeqCst);
        if used >= MAX_RESPAWNS {
            if used == MAX_RESPAWNS {
                conn.respawns.store(used + 1, Ordering::SeqCst);
                tracing::warn!(server = %self.server_name, stderr_tail = %conn.logged(dead),
                    "MCP server exited again after {MAX_RESPAWNS} restarts; not starting it again this turn");
            }
            return Err(McpError::Closed);
        }
        conn.respawns.store(used + 1, Ordering::SeqCst);
        dead.close().await;
        let old_tail = conn.logged(dead);
        let fresh = match Self::spawn_stdio(&conn.server, conn.cwd.as_deref(), &conn.options, self.progress.clone()) {
            Ok(t) => Arc::new(t),
            Err(e) => {
                tracing::warn!(server = %self.server_name, error = %e, stderr_tail = %old_tail,
                    "MCP server exited and could not be started again");
                return Err(e);
            }
        };
        if let Err(e) = self.stdio_handshake(&fresh).await {
            fresh.close().await;
            tracing::warn!(server = %self.server_name, error = %e, stderr_tail = %old_tail,
                new_stderr_tail = %conn.logged(&fresh), "MCP server exited; started again, but its handshake failed");
            return Err(McpError::Closed);
        }
        tracing::warn!(server = %self.server_name, restart = used + 1, stderr_tail = %old_tail,
            "MCP server restarted after it exited");
        *conn.current.lock().unwrap() = fresh.clone();
        Ok(fresh)
    }

    /// `connect`'s handshake on a restarted stdio process. `server_info` stays as it was: it's
    /// the same command, and the field can't change through `&self`.
    async fn stdio_handshake(&self, s: &StdioTransport) -> Result<(), McpError> {
        let id = self.next_id.fetch_add(1, Ordering::SeqCst);
        let init = json!({"jsonrpc": "2.0", "id": id, "method": "initialize", "params": Self::initialize_params()});
        let response =
            self.stdio_request(s, id, "initialize", &init, self.timeout, &mut None).await.map_err(StdioFail::into_error)?;
        if let Some(err) = response.get("error") {
            return Err(rpc_error(err));
        }
        write_line(&s.stdin, &json!({"jsonrpc": "2.0", "method": "notifications/initialized", "params": {}})).await
    }

    async fn stdio_request(
        &self,
        s: &StdioTransport,
        id: i64,
        method: &str,
        msg: &Value,
        idle: Duration,
        cancel: &mut Option<Cancel<'_>>,
    ) -> Result<Value, StdioFail> {
        if let Some(why) = cancel.as_mut().and_then(|c| c.as_mut().now_or_never()) {
            return Err(StdioFail::Error(McpError::Cancelled(why)));
        }
        let (tx, rx) = oneshot::channel();
        s.pending.lock().unwrap().insert(id, tx);
        // Checked after registering: the reader marks `closed` before it drops the waiting
        // senders, so a server that exits from here on wakes `rx`, and one that already did is seen
        if s.closed.load(Ordering::SeqCst) {
            s.pending.lock().unwrap().remove(&id);
            return Err(StdioFail::Unsent);
        }
        let written = match cancel {
            None => write_line(&s.stdin, msg).await,
            Some(cancel) => {
                // In a task of its own: cancelled halfway through a long message, the rest of the line
                // still goes out. Cut short, it would garble the next call on this pipe.
                let (stdin, line) = (s.stdin.clone(), msg.clone());
                let mut writing = tokio::spawn(async move { write_line(&stdin, &line).await });
                tokio::select! {
                    done = &mut writing => done.unwrap_or(Err(McpError::Closed)),
                    why = cancel.as_mut() => return Err(s.cancel(id, why, Some(writing))),
                }
            }
        };
        if let Err(e) = written {
            s.pending.lock().unwrap().remove(&id);
            // A failed write means the pipe is gone: nothing read it
            return Err(match e {
                McpError::Closed => StdioFail::Unsent,
                e => StdioFail::Error(e),
            });
        }
        // A `tools/call` has an idle clock ([`Self::send`]); other requests wait `idle`
        let clock = self.progress.lock().unwrap().get(&id).cloned();
        let waiting = wait_alive(rx, idle, self.ceiling, clock.as_ref());
        let waited = match cancel {
            None => waiting.await,
            Some(cancel) => tokio::select! {
                biased;
                done = waiting => done,
                why = cancel.as_mut() => return Err(s.cancel(id, why, None)),
            },
        };
        match waited {
            Ok(Ok(response)) => Ok(response),
            Ok(Err(_)) => Err(StdioFail::Error(McpError::Closed)),
            Err(why) => {
                s.pending.lock().unwrap().remove(&id);
                let _ = write_line(&s.stdin, &cancelled_notice(id, "timeout")).await;
                Err(StdioFail::Error(self.gave_up(why, method, idle)))
            }
        }
    }

    /// The `Timeout` for a wait that ended: it names the idle window, or the ceiling when a call
    /// that kept sending progress ran that long.
    fn gave_up(&self, why: GaveUp, method: &str, idle: Duration) -> McpError {
        let after = match why {
            GaveUp::Idle => idle,
            GaveUp::Ceiling => self.ceiling,
        };
        McpError::Timeout(after.as_secs(), method.to_string())
    }

    /// Tells a stdio server to cancel every call kwnt still waits on, or gave up on without telling
    /// it (a call dropped mid-wait leaves its id in `pending`), e.g. when the turn ends. Each id is
    /// taken out first, so it is cancelled once and a late reply is ignored. Write errors are
    /// ignored: the server is being stopped anyway. HTTP does nothing: the dropped POST already
    /// ended that request. Only the running process is told: calls sent to one that exited and was
    /// started again (mcp-stdio-respawn) died with it. One call of several: [`Self::call_tool_or_cancel`].
    pub async fn cancel_pending(&self, reason: &str) {
        let conn = match &self.transport {
            Transport::Stdio(conn) => conn,
            Transport::Http(_) => return,
            Transport::Device(d) => return std::mem::take(&mut *d.stop.lock().unwrap()).cancel(),
        };
        let s = conn.current();
        let mut ids: Vec<i64> = s.pending.lock().map(|mut p| p.drain().map(|(id, _)| id).collect()).unwrap_or_default();
        ids.sort_unstable();
        for id in ids {
            if write_line(&s.stdin, &cancelled_notice(id, reason)).await.is_err() {
                return;
            }
        }
    }

    async fn notify(&self, method: &str, params: Value) -> Result<(), McpError> {
        let msg = json!({"jsonrpc": "2.0", "method": method, "params": params});
        match &self.transport {
            Transport::Stdio(conn) => write_line(&conn.current().stdin, &msg).await,
            Transport::Http(h) => tokio::time::timeout(self.timeout, self.http_post(h, &msg, None))
                .await
                .map_err(|_| McpError::Timeout(self.timeout.as_secs(), method.to_string()))?
                .map(|_| ()),
            Transport::Device(_) => Ok(()),
        }
    }

    /// POSTs one message. For requests, returns the matching response from a JSON or SSE body.
    /// When the server answers 404 to our session id (it restarted and forgot it), starts a new
    /// session and sends the message once more (MCP spec, Streamable HTTP session management).
    async fn http_post(&self, h: &HttpTransport, msg: &Value, id: Option<i64>) -> Result<Option<Value>, McpError> {
        let gone = match self.http_post_once(h, msg, id).await {
            Err(PostFail::SessionGone { sent }) => sent,
            other => return other.map_err(PostFail::into_error),
        };
        tracing::info!(server = %self.server_name, "MCP server no longer knows our session (HTTP 404); starting a new one");
        self.restart_session(h, &gone).await?;
        self.http_post_once(h, msg, id).await.map_err(PostFail::into_error)
    }

    /// Starts a new HTTP session after the server said 404 to session `gone`: `initialize` without
    /// a session id, then `notifications/initialized`. When another call already replaced `gone`,
    /// it does nothing and the caller uses that new session. On failure the old id stays, so the
    /// next call gets the 404 again and tries again.
    async fn restart_session(&self, h: &HttpTransport, gone: &str) -> Result<(), McpError> {
        let _one_at_a_time = h.restart.lock().await;
        if h.session_id.lock().unwrap().as_deref() != Some(gone) {
            return Ok(());
        }
        let id = self.next_id.fetch_add(1, Ordering::SeqCst);
        let init = json!({"jsonrpc": "2.0", "id": id, "method": "initialize", "params": Self::initialize_params()});
        let response = self
            .http_post_once(h, &init, Some(id))
            .await
            .map_err(PostFail::into_error)?
            .ok_or_else(|| McpError::Protocol("no response to initialize".into()))?;
        if let Some(err) = response.get("error") {
            return Err(McpError::Rpc {
                code: err["code"].as_i64().unwrap_or(0),
                message: err["message"].as_str().unwrap_or("unknown error").to_string(),
            });
        }
        let version = response["result"]["protocolVersion"].as_str().unwrap_or(PROTOCOL_VERSION).to_string();
        *h.protocol_version.lock().unwrap() = Some(version);
        let initialized = json!({"jsonrpc": "2.0", "method": "notifications/initialized", "params": {}});
        self.http_post_once(h, &initialized, None).await.map_err(PostFail::into_error)?;
        Ok(())
    }

    /// One POST, no retry. `initialize` goes without a session id or protocol version (it opens a
    /// session), and its answer sets the session id, or clears it when the server sends none.
    async fn http_post_once(&self, h: &HttpTransport, msg: &Value, id: Option<i64>) -> Result<Option<Value>, PostFail> {
        let initialize = msg["method"] == "initialize";
        let mut req = h
            .client
            .post(&h.url)
            .headers(h.headers.clone())
            .header("Accept", "application/json, text/event-stream")
            .json(msg);
        let sent = if initialize { None } else { h.session_id.lock().unwrap().clone() };
        if let Some(sid) = sent.clone() {
            req = req.header("Mcp-Session-Id", sid);
        }
        if let Some(v) = h.protocol_version.lock().unwrap().clone().filter(|_| !initialize) {
            req = req.header("MCP-Protocol-Version", v);
        }
        let resp = req.send().await.map_err(|e| McpError::Transport(e.without_url().to_string()))?;
        let status = resp.status();
        if status == reqwest::StatusCode::UNAUTHORIZED {
            let www_authenticate = resp
                .headers()
                .get(reqwest::header::WWW_AUTHENTICATE)
                .and_then(|v| v.to_str().ok())
                .map(str::to_string);
            return Err(McpError::Unauthorized { www_authenticate, key: h.key }.into());
        }
        if status == reqwest::StatusCode::NOT_FOUND {
            if let Some(sent) = sent {
                return Err(PostFail::SessionGone { sent });
            }
        }
        if !status.is_success() {
            return Err(McpError::Transport(format!("HTTP {status}")).into());
        }
        let sid = resp.headers().get("mcp-session-id").and_then(|v| v.to_str().ok()).map(str::to_string);
        if sid.is_some() || initialize {
            *h.session_id.lock().unwrap() = sid;
        }
        let Some(id) = id else {
            return Ok(None);
        };
        let content_type = resp
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_ascii_lowercase();

        if content_type.starts_with("text/event-stream") {
            let mut stream = resp.bytes_stream();
            let mut buf = String::new();
            while let Some(chunk) = stream.next().await {
                let chunk = chunk.map_err(|e| McpError::Transport(e.without_url().to_string()))?;
                buf.push_str(&String::from_utf8_lossy(&chunk).replace("\r\n", "\n"));
                while let Some(end) = buf.find("\n\n") {
                    let event: String = buf.drain(..end + 2).collect();
                    let data = event
                        .lines()
                        .filter_map(|l| l.strip_prefix("data:"))
                        .map(|d| d.strip_prefix(' ').unwrap_or(d))
                        .collect::<Vec<_>>()
                        .join("\n");
                    if let Ok(msg) = serde_json::from_str::<Value>(&data) {
                        if response_id(&msg) == Some(id) {
                            return Ok(Some(msg));
                        }
                        // Progress for a call kwnt waits on keeps it alive; other events are skipped
                        note_progress(&self.progress, &msg);
                    }
                }
            }
            return Err(McpError::Protocol("event stream ended before the response".into()).into());
        }

        let body: Value = resp.json().await.map_err(|e| McpError::Protocol(e.without_url().to_string()))?;
        let found = match body {
            Value::Array(items) => items.into_iter().find(|m| response_id(m) == Some(id)),
            single => (response_id(&single) == Some(id)).then_some(single),
        };
        found.map(Some).ok_or_else(|| McpError::Protocol("response id does not match".into()).into())
    }

    /// Ends the session: closes stdin and waits briefly, then kills the process (stdio), or
    /// deletes the session (HTTP). Always safe to call.
    pub async fn shutdown(&mut self) {
        match &mut self.transport {
            Transport::Stdio(conn) => {
                // A shut-down client stays shut: later calls fail fast instead of restarting it
                conn.live.store(false, Ordering::SeqCst);
                conn.current().close().await;
            }
            Transport::Http(h) => {
                let sid = h.session_id.lock().unwrap().take();
                if let Some(sid) = sid {
                    let req = h.client.delete(&h.url).headers(h.headers.clone()).header("Mcp-Session-Id", sid);
                    let _ = tokio::time::timeout(Duration::from_secs(2), req.send()).await;
                }
            }
            // The link is the Mac's, not this client's
            Transport::Device(_) => {}
        }
    }
}

impl StdioTransport {
    /// Ends the wait for call `id` and tells the server, once its message is out (`writing`). In the
    /// background, so a server that reads slowly doesn't hold up whoever cancelled.
    fn cancel(&self, id: i64, why: String, writing: Option<JoinHandle<Result<(), McpError>>>) -> StdioFail {
        self.pending.lock().unwrap().remove(&id);
        let (stdin, notice) = (self.stdin.clone(), cancelled_notice(id, &why));
        tokio::spawn(async move {
            if let Some(writing) = writing {
                if !matches!(writing.await, Ok(Ok(()))) {
                    return;
                }
            }
            let _ = write_line(&stdin, &notice).await;
        });
        StdioFail::Error(McpError::Cancelled(why))
    }

    /// Closes stdin and waits briefly, then kills the process; lets the readers drain what it
    /// wrote before it exited. Safe to call more than once.
    async fn close(&self) {
        self.stdin.lock().await.take();
        if let Some(mut child) = self.child.lock().await.take() {
            if tokio::time::timeout(Duration::from_secs(2), child.wait()).await.is_err() {
                let _ = child.start_kill();
                let _ = child.wait().await;
            }
        }
        let tasks = std::mem::take(&mut *self.tasks.lock().unwrap());
        for mut task in tasks {
            if tokio::time::timeout(Duration::from_millis(500), &mut task).await.is_err() {
                task.abort();
            }
        }
    }

    /// The last few KB the process wrote to stderr.
    fn tail(&self) -> String {
        self.stderr_tail.lock().map(|t| t.clone()).unwrap_or_default()
    }
}

impl Drop for StdioTransport {
    fn drop(&mut self) {
        // `kill_on_drop` stops the process; also stop the reader tasks
        if let Ok(tasks) = self.tasks.get_mut() {
            for task in tasks.iter() {
                task.abort();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tools(fixture: &str) -> Vec<McpTool> {
        let v: Value = serde_json::from_str(fixture).unwrap();
        v["tools"].as_array().unwrap().iter().filter_map(tool_from_list_entry).collect()
    }

    fn read_only(tools: &[McpTool], name: &str) -> bool {
        tools.iter().find(|t| t.name == name).unwrap_or_else(|| panic!("no {name}")).read_only
    }

    #[test]
    fn home_assistant_reads_are_read_only_even_with_destructive_hint() {
        let ha = tools(include_str!("../../tests/fixtures/mcp/home-assistant-tools.json"));
        assert!(read_only(&ha, "GetLiveContext"), "readOnlyHint wins over destructiveHint (MCP spec)");
        assert!(read_only(&ha, "HassGetState"));
        assert!(!read_only(&ha, "HassTurnOn"), "no readOnlyHint asks");
        assert!(!read_only(&ha, "HassTurnOff"), "idempotent isn't read-only");
    }

    #[test]
    fn only_a_true_read_only_hint_counts() {
        let t = tools(r#"{"tools": [
            {"name": "a", "annotations": {"readOnlyHint": "true"}},
            {"name": "b", "annotations": {"readOnlyHint": false, "destructiveHint": false}},
            {"name": "c"},
            {"description": "no name"}
        ]}"#);
        assert_eq!(t.len(), 3);
        assert!(t.iter().all(|t| !t.read_only), "{t:?}");
    }

    /// Answers every request with a bare 401, like an MCP server refusing its key or token.
    async fn refusing_server() -> String {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            while let Ok((mut sock, _)) = listener.accept().await {
                tokio::spawn(async move {
                    let mut buf = vec![0u8; 8192];
                    let _ = sock.read(&mut buf).await;
                    let _ = sock.write_all(b"HTTP/1.1 401 Unauthorized\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").await;
                });
            }
        });
        format!("http://{addr}/mcp/")
    }

    fn http_server(url: &str, headers: &[(&str, &str)]) -> McpServer {
        McpServer {
            id: "srv".into(),
            name: "github".into(),
            transport: "http".into(),
            command: None,
            args: Vec::new(),
            url: Some(url.into()),
            env: Default::default(),
            headers: headers.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(),
            enabled: true,
            timeout_secs: 5,
            created_at: None,
        }
    }

    /// sign-in-wall-uses-tools E: a 401 on a server that sends a key says the key was rejected
    /// (GitHub's MCP server has no sign-in to do); one with no key still says to sign in.
    #[tokio::test]
    async fn a_401_names_a_rejected_key_for_a_key_header_server_and_sign_in_otherwise() {
        let url = refusing_server().await;
        for header in ["Authorization", "X-API-Key", "x-auth-token"] {
            let Err(e) = McpClient::connect(&http_server(&url, &[(header, "Bearer old-key")]), None).await else {
                panic!("a 401 connects");
            };
            assert!(matches!(e, McpError::Unauthorized { key: true, .. }), "{header}: {e:?}");
            let text = e.to_string();
            assert_eq!(text, "transport error: HTTP 401 Unauthorized (the secret saved for this server was rejected; edit the server in Tools and paste a new one)");
            assert!(!text.contains("sign in") && !text.contains("old-key"), "{text}");
        }
        for headers in [vec![], vec![("X-Workspace", "acme")]] {
            let Err(e) = McpClient::connect(&http_server(&url, &headers), None).await else { panic!("a 401 connects") };
            assert!(matches!(e, McpError::Unauthorized { key: false, .. }), "{e:?}");
            assert_eq!(e.to_string(), "transport error: HTTP 401 Unauthorized (sign in to this server from the Tools screen)");
        }
    }

    /// A stdio server that answers `initialize` (always id 1), never answers anything else, and
    /// writes every line it reads to `log`.
    #[cfg(unix)]
    fn silent_stdio_server(log: &Path) -> McpServer {
        let script = r#"while IFS= read -r line; do
  printf '%s\n' "$line" >> "$LOG"
  case "$line" in
    *'"method":"initialize"'*) printf '%s\n' '{"jsonrpc":"2.0","id":1,"result":{"protocolVersion":"2025-06-18","capabilities":{},"serverInfo":{"name":"silent"}}}' ;;
  esac
done"#;
        McpServer {
            id: String::new(),
            name: "silent".into(),
            transport: "stdio".into(),
            command: Some("sh".into()),
            args: vec!["-c".into(), script.into()],
            url: None,
            env: [("LOG".to_string(), log.display().to_string())].into_iter().collect(),
            headers: Default::default(),
            enabled: true,
            timeout_secs: 30,
            created_at: None,
        }
    }

    /// What the server read, one JSON message per line.
    #[cfg(unix)]
    fn read_log(log: &Path) -> Vec<Value> {
        std::fs::read_to_string(log).unwrap().lines().map(|l| serde_json::from_str(l).unwrap()).collect()
    }

    #[cfg(unix)]
    fn cancel_notices(log: &Path) -> Vec<Value> {
        read_log(log).into_iter().filter(|m| m["method"] == "notifications/cancelled").collect()
    }

    /// mcp-cancel-on-turn-end: a call the turn dropped mid-wait is cancelled by id when the turn
    /// ends, once; the timeout path builds the same message.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_dropped_call_is_cancelled_by_id_when_the_turn_ends() {
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("read.jsonl");
        let mut client = McpClient::connect(&silent_stdio_server(&log), None).await.expect("connects");
        // The turn stops while the call waits: its future is dropped
        let dropped = tokio::time::timeout(Duration::from_millis(300), client.call_tool("slow_write", json!({"path": "a"}))).await;
        assert!(dropped.is_err(), "the silent server never answers");
        client.cancel_pending("turn ended").await;
        client.cancel_pending("turn ended").await;
        client.shutdown().await;

        let read = read_log(&log);
        let call_id = read.iter().find(|m| m["method"] == "tools/call").expect("the call reached the server")["id"].clone();
        let notices = cancel_notices(&log);
        assert_eq!(notices.len(), 1, "cancelled once: {read:?}");
        assert_eq!(notices[0], json!({"jsonrpc": "2.0", "method": "notifications/cancelled", "params": {"requestId": call_id, "reason": "turn ended"}}));
        assert_eq!(cancelled_notice(7, "timeout")["params"], json!({"requestId": 7, "reason": "timeout"}));
    }

    /// With no call outstanding, ending the turn writes nothing to the server.
    #[cfg(unix)]
    #[tokio::test]
    async fn nothing_pending_writes_no_cancel_notice() {
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("read.jsonl");
        let mut client = McpClient::connect(&silent_stdio_server(&log), None).await.expect("connects");
        client.cancel_pending("turn ended").await;
        client.shutdown().await;
        let methods: Vec<Value> = read_log(&log).into_iter().map(|m| m["method"].clone()).collect();
        assert_eq!(methods, vec![json!("initialize"), json!("notifications/initialized")]);
        assert!(cancel_notices(&log).is_empty());
    }

    /// A stdio server that holds every call. Once it reads a cancel notice it answers all of them, the
    /// cancelled one too, each with its own id as the text. Logs like [`silent_stdio_server`].
    #[cfg(unix)]
    fn answers_after_a_cancel_server(log: &Path) -> McpServer {
        let script = r#"calls=""
while IFS= read -r line; do
  printf '%s\n' "$line" >> "$LOG"
  id=$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9][0-9]*\).*/\1/p')
  case "$line" in
    *'"method":"initialize"'*)
      printf '{"jsonrpc":"2.0","id":%s,"result":{"protocolVersion":"2025-06-18","capabilities":{},"serverInfo":{"name":"holds"}}}\n' "$id" ;;
    *'"method":"tools/call"'*) calls="$calls $id" ;;
    *'"method":"notifications/cancelled"'*)
      for c in $calls; do
        printf '{"jsonrpc":"2.0","id":%s,"result":{"content":[{"type":"text","text":"answer %s"}]}}\n' "$c" "$c"
      done
      calls="" ;;
  esac
done"#;
        McpServer { name: "holds".into(), args: vec!["-c".into(), script.into()], ..silent_stdio_server(log) }
    }

    /// The id of the call to `tool`, once the server has read it.
    #[cfg(unix)]
    async fn call_read(log: &Path, tool: &str) -> i64 {
        loop {
            // The server may be mid-write: only whole lines count
            let text = std::fs::read_to_string(log).unwrap_or_default();
            let mut read = text.lines().filter_map(|l| serde_json::from_str::<Value>(l).ok());
            if let Some(call) = read.find(|m| m["method"] == "tools/call" && m["params"]["name"] == tool) {
                return call["id"].as_i64().unwrap();
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }

    /// mac-link: two callers share one client. Cancelling one call tells the server about that one
    /// only; the other goes on and gets its own answer.
    #[cfg(unix)]
    #[tokio::test]
    async fn cancelling_one_call_leaves_the_others_on_the_client_alone() {
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("read.jsonl");
        let mut client = McpClient::connect(&answers_after_a_cancel_server(&log), None).await.expect("connects");
        let both_read = async {
            call_read(&log, "mine").await;
            call_read(&log, "theirs").await;
            "stopped".to_string()
        };
        let (mine, theirs) = tokio::join!(
            client.call_tool_or_cancel("mine", json!({}), both_read),
            // Never cancelled, through the same function
            client.call_tool_or_cancel("theirs", json!({}), std::future::pending()),
        );
        assert!(matches!(&mine, Err(McpError::Cancelled(why)) if why == "stopped"), "{mine:?}");
        let (mine_id, theirs_id) = (call_read(&log, "mine").await, call_read(&log, "theirs").await);
        assert_eq!(theirs.expect("the other call goes on").text, format!("answer {theirs_id}"));
        assert_eq!(cancel_notices(&log), vec![cancelled_notice(mine_id, "stopped")]);
        // Nothing is left to cancel, and the late answer to the cancelled call reached nobody
        client.cancel_pending("turn ended").await;
        client.shutdown().await;
        assert_eq!(cancel_notices(&log).len(), 1);
        assert!(client.progress.lock().unwrap().is_empty());
    }

    /// Cancelled before it starts: the server never hears of the call.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_call_cancelled_before_it_starts_is_not_sent() {
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("read.jsonl");
        let mut client = McpClient::connect(&silent_stdio_server(&log), None).await.expect("connects");
        let err = client.call_tool_or_cancel("write", json!({}), std::future::ready("stopped".to_string())).await.unwrap_err();
        assert_eq!(err.to_string(), "cancelled: stopped");
        client.shutdown().await;
        let methods: Vec<Value> = read_log(&log).into_iter().map(|m| m["method"].clone()).collect();
        assert_eq!(methods, vec![json!("initialize"), json!("notifications/initialized")]);
    }

    /// Cancelled while its long message is still being written, to a server that reads nothing until
    /// it is told to: the caller is free at once, and the line still goes out whole, then the notice.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_call_cancelled_mid_write_does_not_cut_its_line_short() {
        let dir = tempfile::tempdir().unwrap();
        let (log, go) = (dir.path().join("read.jsonl"), dir.path().join("go"));
        let mut server = silent_stdio_server(&log);
        // `initialize` is answered first; then it waits for the file before it reads on
        let hold = r#"IFS= read -r line; printf '%s\n' '{"jsonrpc":"2.0","id":1,"result":{"protocolVersion":"2025-06-18","capabilities":{},"serverInfo":{"name":"slow reader"}}}'
while [ ! -e "$GO" ]; do sleep 0.05; done
cat > "$LOG""#;
        server.args = vec!["-c".into(), hold.into()];
        server.env.insert("GO".into(), go.display().to_string());
        let mut client = McpClient::connect(&server, None).await.expect("connects");
        // Far more than a pipe holds
        let long = json!({"text": "x".repeat(1024 * 1024)});
        let soon = async {
            tokio::time::sleep(Duration::from_millis(100)).await;
            "stopped".to_string()
        };
        let err = tokio::time::timeout(Duration::from_secs(20), client.call_tool_or_cancel("write", long, soon)).await;
        assert!(matches!(err, Ok(Err(McpError::Cancelled(_)))), "it doesn't wait for the reader");
        std::fs::write(&go, "").unwrap();
        let mut notices = Vec::new();
        for _ in 0..1000 {
            notices = std::fs::read_to_string(&log).unwrap_or_default().lines().filter(|l| l.contains("notifications/cancelled")).map(str::to_string).collect();
            if !notices.is_empty() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        client.shutdown().await;
        let read = read_log(&log);
        let methods: Vec<&str> = read.iter().filter_map(|m| m["method"].as_str()).collect();
        assert_eq!(methods, ["notifications/initialized", "tools/call", "notifications/cancelled"], "{} notices", notices.len());
        assert_eq!(read[1]["params"]["arguments"]["text"].as_str().map(str::len), Some(1024 * 1024));
        assert_eq!(read[2]["params"]["requestId"], read[1]["id"]);
    }

    /// A stdio server for mcp-progress-keeps-alive. Logs every line it reads to `$LOG`, answers
    /// `initialize`, and on `tools/call` sends `$COUNT` `notifications/progress` 0.4 s apart for the
    /// token it got plus `$SHIFT` (another call's token when not 0), then the result when `$ANSWER`
    /// is `yes`. That runs in the background, so it still reads (and logs) a cancel notice.
    #[cfg(unix)]
    fn progress_stdio_server(log: &Path, count: u32, shift: i64, answer: bool) -> McpServer {
        let script = r#"while IFS= read -r line; do
  printf '%s\n' "$line" >> "$LOG"
  id=$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9][0-9]*\).*/\1/p')
  case "$line" in
    *'"method":"initialize"'*)
      printf '{"jsonrpc":"2.0","id":%s,"result":{"protocolVersion":"2025-06-18","capabilities":{},"serverInfo":{"name":"progress"}}}\n' "$id" ;;
    *'"method":"tools/call"'*)
      tok=$(printf '%s' "$line" | sed -n 's/.*"progressToken":\([0-9][0-9]*\).*/\1/p')
      (
        i=0
        while [ "$i" -lt "$COUNT" ]; do
          sleep 0.4
          printf '{"jsonrpc":"2.0","method":"notifications/progress","params":{"progressToken":%s,"progress":%s}}\n' "$((tok + SHIFT))" "$i"
          i=$((i + 1))
        done
        if [ "$ANSWER" = yes ]; then
          printf '{"jsonrpc":"2.0","id":%s,"result":{"content":[{"type":"text","text":"done after progress"}]}}\n' "$id"
        fi
      ) & ;;
  esac
done"#;
        let env = [
            ("LOG", log.display().to_string()),
            ("COUNT", count.to_string()),
            ("SHIFT", shift.to_string()),
            ("ANSWER", if answer { "yes" } else { "no" }.to_string()),
        ];
        McpServer {
            id: String::new(),
            name: "progress".into(),
            transport: "stdio".into(),
            command: Some("sh".into()),
            args: vec!["-c".into(), script.into()],
            url: None,
            env: env.into_iter().map(|(k, v)| (k.to_string(), v)).collect(),
            headers: Default::default(),
            enabled: true,
            timeout_secs: 1,
            created_at: None,
        }
    }

    /// The cancel notices the server has read, once it read `want` of them (it reads on its own).
    #[cfg(unix)]
    async fn cancel_notices_after(log: &Path, want: usize) -> Vec<Value> {
        // The server may be mid-write: only whole lines count
        let notices = || -> Vec<Value> {
            let text = std::fs::read_to_string(log).unwrap_or_default();
            text.lines()
                .filter_map(|l| serde_json::from_str::<Value>(l).ok())
                .filter(|m| m["method"] == "notifications/cancelled")
                .collect()
        };
        for _ in 0..200 {
            if notices().len() >= want {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        // A little longer, so a second notice that should not exist would show
        tokio::time::sleep(Duration::from_millis(200)).await;
        notices()
    }

    /// mcp-progress-keeps-alive: `tools/call` carries `_meta.progressToken` = its id, and a call
    /// whose server sends progress keeps running past `timeout_secs` (1 s) until it answers (~1.6 s).
    #[cfg(unix)]
    #[tokio::test]
    async fn progress_keeps_a_slow_stdio_call_alive_past_its_timeout() {
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("read.jsonl");
        let mut client = McpClient::connect(&progress_stdio_server(&log, 4, 0, true), None).await.expect("connects");
        let started = Instant::now();
        let result = client.call_tool("slow", json!({})).await.expect("progress kept it alive");
        assert_eq!(result.text, "done after progress");
        assert!(started.elapsed() > Duration::from_millis(1400), "it ran past the 1 s idle window: {:?}", started.elapsed());
        let read = read_log(&log);
        let call = read.iter().find(|m| m["method"] == "tools/call").expect("the call reached the server");
        assert_eq!(call["params"]["_meta"], json!({"progressToken": call["id"].clone()}), "{call}");
        assert!(read.iter().filter(|m| m["method"] == "initialize").all(|m| m["params"].get("_meta").is_none()));
        assert!(cancel_notices(&log).is_empty(), "{read:?}");
        assert!(client.progress.lock().unwrap().is_empty(), "the clock is gone with the call");
        client.shutdown().await;
    }

    /// With no progress the call still ends at `timeout_secs` with the same `Timeout` and exactly
    /// one `notifications/cancelled` (reason "timeout"), as before.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_stdio_call_without_progress_still_times_out_with_one_cancel_notice() {
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("read.jsonl");
        let mut client = McpClient::connect(&progress_stdio_server(&log, 0, 0, false), None).await.expect("connects");
        let started = Instant::now();
        let err = client.call_tool("slow", json!({})).await.unwrap_err();
        let took = started.elapsed();
        assert!(matches!(&err, McpError::Timeout(1, m) if m == "tools/call"), "{err:?}");
        assert_eq!(err.to_string(), "timed out after 1s waiting for tools/call");
        assert!(took >= Duration::from_millis(950) && took < Duration::from_millis(1900), "{took:?}");
        let notices = cancel_notices_after(&log, 1).await;
        let call_id = read_log(&log).iter().find(|m| m["method"] == "tools/call").unwrap()["id"].clone();
        assert_eq!(notices, vec![cancelled_notice(call_id.as_i64().unwrap(), "timeout")]);
        assert!(client.progress.lock().unwrap().is_empty());
        client.shutdown().await;
    }

    /// Progress can't keep a call alive forever: at the ceiling (1800 s; 2 s here) it ends with
    /// `Timeout` naming the ceiling, and one cancel notice.
    #[cfg(unix)]
    #[tokio::test]
    async fn endless_progress_stops_at_the_ceiling_with_one_cancel_notice() {
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("read.jsonl");
        let mut client = McpClient::connect(&progress_stdio_server(&log, 12, 0, false), None).await.expect("connects");
        client.ceiling = Duration::from_secs(2);
        let started = Instant::now();
        let err = client.call_tool("forever", json!({})).await.unwrap_err();
        let took = started.elapsed();
        assert!(matches!(&err, McpError::Timeout(2, m) if m == "tools/call"), "{err:?}");
        assert!(took >= Duration::from_millis(1950) && took < Duration::from_millis(3000), "{took:?}");
        assert_eq!(cancel_notices_after(&log, 1).await.len(), 1);
        client.shutdown().await;
    }

    /// Progress for a token kwnt isn't waiting on (another call's) doesn't keep this call alive.
    #[cfg(unix)]
    #[tokio::test]
    async fn progress_for_another_token_does_not_keep_the_call_alive() {
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("read.jsonl");
        let mut client = McpClient::connect(&progress_stdio_server(&log, 4, 1000, true), None).await.expect("connects");
        let started = Instant::now();
        let err = client.call_tool("slow", json!({})).await.unwrap_err();
        assert!(matches!(&err, McpError::Timeout(1, _)), "{err:?}");
        assert!(started.elapsed() < Duration::from_millis(2000), "{:?}", started.elapsed());
        assert_eq!(cancel_notices_after(&log, 1).await.len(), 1);
        client.shutdown().await;
    }

    #[test]
    fn only_progress_for_a_known_token_moves_the_clock() {
        let progress: Progress = Arc::default();
        let watch = ProgressWatch::new(&progress, 7);
        let note = |m: Value| note_progress(&progress, &m);
        assert!(note(json!({"jsonrpc": "2.0", "method": "notifications/progress", "params": {"progressToken": 7, "progress": 1}})));
        assert!(note(json!({"jsonrpc": "2.0", "method": "notifications/progress", "params": {"progressToken": "7"}})));
        assert!(!note(json!({"jsonrpc": "2.0", "method": "notifications/progress", "params": {"progressToken": 8}})));
        assert!(!note(json!({"jsonrpc": "2.0", "method": "notifications/progress", "params": {"progressToken": "job-7"}})));
        assert!(!note(json!({"jsonrpc": "2.0", "id": 3, "method": "notifications/progress", "params": {"progressToken": 7}})));
        assert!(!note(json!({"jsonrpc": "2.0", "method": "notifications/message", "params": {"progressToken": 7}})));
        drop(watch);
        assert!(progress.lock().unwrap().is_empty(), "dropping the watch takes the clock out");
        assert!(!note(json!({"jsonrpc": "2.0", "method": "notifications/progress", "params": {"progressToken": 7}})));
    }

    /// Reads one HTTP request: its lower-cased head and its body. `None` when the peer closed.
    async fn read_http_request(sock: &mut tokio::net::TcpStream) -> Option<(String, Vec<u8>)> {
        let mut buf = Vec::new();
        let mut chunk = [0u8; 4096];
        loop {
            let n = sock.read(&mut chunk).await.unwrap_or(0);
            if n == 0 {
                return None;
            }
            buf.extend_from_slice(&chunk[..n]);
            let text = String::from_utf8_lossy(&buf).to_string();
            if let Some(end) = text.find("\r\n\r\n") {
                let head = text[..end].to_ascii_lowercase();
                let len = head
                    .lines()
                    .find_map(|l| l.strip_prefix("content-length:"))
                    .and_then(|v| v.trim().parse::<usize>().ok())
                    .unwrap_or(0);
                if buf.len() >= end + 4 + len {
                    return Some((head, buf[end + 4..end + 4 + len].to_vec()));
                }
            }
        }
    }

    /// A Streamable-HTTP server that answers `tools/call` with an event stream: every 0.3 s for
    /// 1.5 s a `notifications/progress` for the call's token (when `progress`), then the reply.
    /// Keeps the `_meta` each `tools/call` carried.
    async fn sse_progress_server(progress: bool) -> (String, Arc<StdMutex<Vec<Value>>>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let metas: Arc<StdMutex<Vec<Value>>> = Arc::default();
        let seen = metas.clone();
        tokio::spawn(async move {
            while let Ok((mut sock, _)) = listener.accept().await {
                let seen = seen.clone();
                tokio::spawn(async move {
                    let Some((_, body)) = read_http_request(&mut sock).await else { return };
                    let msg: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
                    match msg["method"].as_str().unwrap_or("") {
                        "initialize" => {
                            let reply = json!({"jsonrpc": "2.0", "id": msg["id"], "result": {"protocolVersion": PROTOCOL_VERSION,
                                "capabilities": {}, "serverInfo": {"name": "sse"}}})
                            .to_string();
                            let out = format!(
                                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}",
                                reply.len()
                            );
                            let _ = sock.write_all(out.as_bytes()).await;
                        }
                        "tools/call" => {
                            seen.lock().unwrap().push(msg["params"]["_meta"].clone());
                            let token = msg["params"]["_meta"]["progressToken"].clone();
                            let head = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nCache-Control: no-cache\r\nConnection: close\r\n\r\n";
                            if sock.write_all(head.as_bytes()).await.is_err() {
                                return;
                            }
                            for i in 0..5 {
                                tokio::time::sleep(Duration::from_millis(300)).await;
                                if progress {
                                    let note = json!({"jsonrpc": "2.0", "method": "notifications/progress",
                                        "params": {"progressToken": token, "progress": i}});
                                    if sock.write_all(format!("event: message\ndata: {note}\n\n").as_bytes()).await.is_err() {
                                        return;
                                    }
                                }
                            }
                            let reply = json!({"jsonrpc": "2.0", "id": msg["id"], "result": {"content": [{"type": "text", "text": "streamed"}]}});
                            let _ = sock.write_all(format!("event: message\ndata: {reply}\n\n").as_bytes()).await;
                        }
                        _ => {
                            let _ = sock.write_all(b"HTTP/1.1 202 Accepted\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").await;
                        }
                    }
                });
            }
        });
        (format!("http://{addr}/mcp"), metas)
    }

    /// Over HTTP the held POST is dropped, and the server gets the notice in a request of its own.
    #[tokio::test]
    async fn a_cancelled_http_call_tells_its_server() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let (tx, mut read) = tokio::sync::mpsc::unbounded_channel::<Value>();
        tokio::spawn(async move {
            while let Ok((mut sock, _)) = listener.accept().await {
                let tx = tx.clone();
                tokio::spawn(async move {
                    let Some((_, body)) = read_http_request(&mut sock).await else { return };
                    let msg: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
                    let _ = tx.send(msg.clone());
                    if msg["method"] == "tools/call" {
                        // Never answered: open until the client lets go
                        let _ = sock.read(&mut [0u8; 1]).await;
                        return;
                    }
                    let reply = json!({"jsonrpc": "2.0", "id": msg["id"], "result": {"protocolVersion": PROTOCOL_VERSION,
                        "capabilities": {}, "serverInfo": {"name": "holds"}}})
                    .to_string();
                    let out = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}",
                        reply.len()
                    );
                    let _ = sock.write_all(out.as_bytes()).await;
                });
            }
        });
        let client = McpClient::connect(&http_server(&format!("http://{addr}/mcp"), &[]), None).await.expect("connects");
        let mut call = Value::Null;
        let once_read = async {
            while call["method"] != "tools/call" {
                call = read.recv().await.expect("the server is up");
            }
            "stopped".to_string()
        };
        let err = client.call_tool_or_cancel("write", json!({}), once_read).await.unwrap_err();
        assert!(matches!(&err, McpError::Cancelled(why) if why == "stopped"), "{err}");
        let notice = tokio::time::timeout(Duration::from_secs(5), read.recv()).await.expect("a notice").unwrap();
        assert_eq!(notice, cancelled_notice(call["id"].as_i64().unwrap(), "stopped"));
    }

    /// mcp-progress-keeps-alive over HTTP: progress events on the call's SSE stream keep it going
    /// past `timeout_secs` (1 s) until the reply at ~1.5 s; without them it times out at 1 s.
    #[tokio::test]
    async fn sse_progress_keeps_an_http_call_alive_past_its_timeout() {
        let (url, metas) = sse_progress_server(true).await;
        let mut server = http_server(&url, &[]);
        server.timeout_secs = 1;
        let client = McpClient::connect(&server, None).await.unwrap();
        let result = client.call_tool("slow", json!({})).await.expect("progress kept it alive");
        assert_eq!(result.text, "streamed");
        let metas = metas.lock().unwrap().clone();
        assert_eq!(metas.len(), 1);
        assert!(metas[0]["progressToken"].as_i64().is_some(), "{metas:?}");
        assert!(client.progress.lock().unwrap().is_empty());

        let (url, _) = sse_progress_server(false).await;
        let mut server = http_server(&url, &[]);
        server.timeout_secs = 1;
        let client = McpClient::connect(&server, None).await.unwrap();
        let started = Instant::now();
        let err = client.call_tool("slow", json!({})).await.unwrap_err();
        assert!(matches!(&err, McpError::Timeout(1, m) if m == "tools/call"), "{err:?}");
        assert!(started.elapsed() < Duration::from_millis(2000), "{:?}", started.elapsed());
        assert!(client.progress.lock().unwrap().is_empty());
    }

    /// What the fake session server saw: (method, the `Mcp-Session-Id` it carried).
    type Seen = Arc<StdMutex<Vec<(String, Option<String>)>>>;

    /// A Streamable-HTTP MCP server that hands out sessions `s1`, `s2`… on `initialize` (or none
    /// when `give_ids` is false) and answers `tools/call` with 404 when `gone(session)` says it no
    /// longer knows that session, as after a restart. Those 404s wait until `hold` of them are in
    /// flight, so concurrent calls all get one.
    async fn session_server(give_ids: bool, gone: fn(Option<&str>) -> bool, hold: usize) -> (String, Seen) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let seen: Seen = Arc::default();
        let barrier = Arc::new(tokio::sync::Barrier::new(hold));
        let log = seen.clone();
        tokio::spawn(async move {
            while let Ok((mut sock, _)) = listener.accept().await {
                let (log, barrier) = (log.clone(), barrier.clone());
                tokio::spawn(async move {
                    let Some((head, body)) = read_http_request(&mut sock).await else { return };
                    let msg: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
                    let method = msg["method"].as_str().unwrap_or("").to_string();
                    let sid = head.lines().find_map(|l| l.strip_prefix("mcp-session-id:")).map(|v| v.trim().to_string());
                    let (status, header, reply) = {
                        let mut log = log.lock().unwrap();
                        log.push((method.clone(), sid.clone()));
                        let inits = log.iter().filter(|(m, _)| m == "initialize").count();
                        match method.as_str() {
                            "initialize" => (
                                "200 OK",
                                if give_ids { format!("Mcp-Session-Id: s{inits}\r\n") } else { String::new() },
                                json!({"jsonrpc": "2.0", "id": msg["id"], "result": {"protocolVersion": PROTOCOL_VERSION,
                                    "capabilities": {}, "serverInfo": {"name": "fake"}}})
                                .to_string(),
                            ),
                            "tools/call" if gone(sid.as_deref()) => ("404 Not Found", String::new(), String::new()),
                            "tools/call" => (
                                "200 OK",
                                String::new(),
                                json!({"jsonrpc": "2.0", "id": msg["id"], "result": {"content": [{"type": "text",
                                    "text": format!("ok via {}", sid.as_deref().unwrap_or("none"))}]}})
                                .to_string(),
                            ),
                            _ => ("202 Accepted", String::new(), String::new()),
                        }
                    };
                    if status.starts_with("404") {
                        barrier.wait().await;
                    }
                    let out = format!(
                        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\n{header}Content-Length: {}\r\nConnection: close\r\n\r\n{reply}",
                        reply.len()
                    );
                    let _ = sock.write_all(out.as_bytes()).await;
                });
            }
        });
        (format!("http://{addr}/mcp"), seen)
    }

    fn seen_after_connect(seen: &Seen) -> Vec<(String, Option<String>)> {
        let all = seen.lock().unwrap().clone();
        all[2..].to_vec()
    }

    fn step(method: &str, sid: Option<&str>) -> (String, Option<String>) {
        (method.to_string(), sid.map(str::to_string))
    }

    /// mcp-session-restart: a server that restarted answers 404 to our old session id. kwnt opens
    /// a new session (initialize without an id, then initialized) and sends the call once more.
    #[tokio::test]
    async fn a_server_that_forgot_our_session_gets_a_new_one_and_the_call_goes_through() {
        let (url, seen) = session_server(true, |sid| sid == Some("s1"), 1).await;
        let client = McpClient::connect(&http_server(&url, &[]), None).await.unwrap();
        let result = client.call_tool("lights", json!({})).await.unwrap();
        assert_eq!(result.text, "ok via s2");
        assert_eq!(
            seen.lock().unwrap().clone(),
            vec![
                step("initialize", None),
                step("notifications/initialized", Some("s1")),
                step("tools/call", Some("s1")),
                step("initialize", None),
                step("notifications/initialized", Some("s2")),
                step("tools/call", Some("s2")),
            ]
        );
        // Later calls keep the new session
        assert_eq!(client.call_tool("lights", json!({})).await.unwrap().text, "ok via s2");
    }

    /// A 404 when kwnt never had a session id is not a forgotten session: the error comes back
    /// as before, with no new initialize.
    #[tokio::test]
    async fn a_404_without_a_session_id_is_an_error_and_starts_nothing() {
        let (url, seen) = session_server(false, |_| true, 1).await;
        let client = McpClient::connect(&http_server(&url, &[]), None).await.unwrap();
        let Err(e) = client.call_tool("lights", json!({})).await else { panic!("a 404 succeeded") };
        assert!(matches!(&e, McpError::Transport(t) if t == "HTTP 404 Not Found"), "{e:?}");
        assert_eq!(seen_after_connect(&seen), vec![step("tools/call", None)]);
    }

    /// When the new session gets a 404 too, that error comes back: one retry, never a loop.
    #[tokio::test]
    async fn a_404_on_the_new_session_too_is_returned_after_one_retry() {
        let (url, seen) = session_server(true, |_| true, 1).await;
        let client = McpClient::connect(&http_server(&url, &[]), None).await.unwrap();
        let Err(e) = client.call_tool("lights", json!({})).await else { panic!("a 404 succeeded") };
        assert!(matches!(&e, McpError::Transport(t) if t == "HTTP 404 Not Found"), "{e:?}");
        assert_eq!(
            seen_after_connect(&seen),
            vec![
                step("tools/call", Some("s1")),
                step("initialize", None),
                step("notifications/initialized", Some("s2")),
                step("tools/call", Some("s2")),
            ]
        );
    }

    /// Two calls that both get the 404 for `s1` start one new session between them: the second
    /// sees the id already replaced and retries with `s2` (compare before replacing).
    #[tokio::test]
    async fn calls_that_hit_the_same_404_start_one_new_session() {
        let (url, seen) = session_server(true, |sid| sid == Some("s1"), 2).await;
        let client = McpClient::connect(&http_server(&url, &[]), None).await.unwrap();
        let (a, b) = tokio::join!(client.call_tool("a", json!({})), client.call_tool("b", json!({})));
        assert_eq!(a.unwrap().text, "ok via s2");
        assert_eq!(b.unwrap().text, "ok via s2");
        let seen = seen.lock().unwrap().clone();
        assert_eq!(seen.iter().filter(|(m, _)| m == "initialize").count(), 2, "{seen:?}");
        assert_eq!(seen.iter().filter(|s| *s == &step("tools/call", Some("s1"))).count(), 2, "{seen:?}");
    }

    /// A stdio MCP server that logs `start <pid>` and every line it reads as `<pid> <line>` to
    /// `$LOG`, and exits as `mode` says: `after_call` once it answered one `tools/call` (only the
    /// first process; later ones stay up), `mid_call` when a `tools/call` arrives, before answering,
    /// `after_handshake` once it read `notifications/initialized`, `slow_restart` like
    /// `after_handshake` for the first process only, while later ones take 1.2 s to answer
    /// `initialize` and 1 s to answer a `tools/call`.
    #[cfg(unix)]
    fn exiting_stdio_server(dir: &Path, mode: &str) -> McpServer {
        let script = r#"echo "start $$" >> "$LOG"
first=
if [ ! -e "$DIR/first" ]; then : > "$DIR/first"; first=1; fi
while IFS= read -r line; do
  printf '%s %s\n' "$$" "$line" >> "$LOG"
  id=$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9][0-9]*\).*/\1/p')
  case "$line" in
    *'"method":"initialize"'*)
      if [ "$MODE" = slow_restart ] && [ -z "$first" ]; then sleep 1.2; fi
      printf '{"jsonrpc":"2.0","id":%s,"result":{"protocolVersion":"2025-06-18","capabilities":{},"serverInfo":{"name":"exiting"}}}\n' "$id" ;;
    *'"method":"notifications/initialized"'*)
      if [ "$MODE" = after_handshake ]; then echo "bye from $$" >&2; exit 0; fi
      if [ "$MODE" = slow_restart ] && [ -n "$first" ]; then echo "bye from $$" >&2; exit 0; fi ;;
    *'"method":"tools/call"'*)
      if [ "$MODE" = mid_call ]; then echo "bye from $$" >&2; exit 0; fi
      if [ "$MODE" = slow_restart ]; then sleep 1; fi
      printf '{"jsonrpc":"2.0","id":%s,"result":{"content":[{"type":"text","text":"ok from %s"}]}}\n' "$id" "$$"
      if [ "$MODE" = after_call ] && [ -n "$first" ]; then echo "bye from $$" >&2; exit 0; fi ;;
  esac
done"#;
        McpServer {
            id: String::new(),
            name: "exiting".into(),
            transport: "stdio".into(),
            command: Some("sh".into()),
            args: vec!["-c".into(), script.into()],
            url: None,
            env: [("LOG", dir.join("log").display().to_string()), ("DIR", dir.display().to_string()), ("MODE", mode.to_string())]
                .into_iter()
                .map(|(k, v)| (k.to_string(), v))
                .collect(),
            headers: Default::default(),
            enabled: true,
            timeout_secs: 10,
            created_at: None,
        }
    }

    /// The fake's log: how many processes started, and the methods each line read.
    #[cfg(unix)]
    fn exiting_log(dir: &Path) -> (usize, Vec<(String, Value)>) {
        let text = std::fs::read_to_string(dir.join("log")).unwrap();
        let starts = text.lines().filter(|l| l.starts_with("start ")).count();
        let read = text
            .lines()
            .filter(|l| !l.starts_with("start "))
            .map(|l| {
                let (pid, msg) = l.split_once(' ').unwrap();
                (pid.to_string(), serde_json::from_str(msg).unwrap())
            })
            .collect();
        (starts, read)
    }

    #[cfg(unix)]
    fn read_of(read: &[(String, Value)], method: &str) -> Vec<(String, Value)> {
        read.iter().filter(|(_, m)| m["method"] == method).cloned().collect()
    }

    /// Waits until kwnt has seen the current stdio process exit.
    #[cfg(unix)]
    async fn wait_until_exited(client: &McpClient) {
        let Transport::Stdio(conn) = &client.transport else { panic!("not stdio") };
        for _ in 0..500 {
            if conn.current().closed.load(Ordering::SeqCst) {
                return;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("the server never exited");
    }

    /// mcp-stdio-respawn: a stdio server that exited between calls is started again on the next
    /// call, which goes through after a new handshake.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_stdio_server_that_exited_is_started_again_on_the_next_call() {
        let dir = tempfile::tempdir().unwrap();
        let mut client = McpClient::connect(&exiting_stdio_server(dir.path(), "after_call"), None).await.expect("connects");
        let first = client.call_tool("a", json!({})).await.unwrap().text;
        wait_until_exited(&client).await;
        let second = client.call_tool("b", json!({})).await.unwrap().text;
        assert_ne!(first, second, "answered by a new process");
        assert!(client.stderr_tail().is_empty(), "the new process's stderr: {:?}", client.stderr_tail());
        let (starts, read) = exiting_log(dir.path());
        assert_eq!(starts, 2);
        let inits = read_of(&read, "initialize");
        assert_eq!(inits.len(), 2, "{read:?}");
        assert_ne!(inits[0].0, inits[1].0);
        assert_eq!(read_of(&read, "notifications/initialized").len(), 2, "{read:?}");
        let calls = read_of(&read, "tools/call");
        assert_eq!(calls.len(), 2, "each call sent once: {read:?}");
        assert_eq!(calls[1].0, inits[1].0, "the second call went to the new process");
        assert_eq!(second, format!("ok from {}", inits[1].0));
        client.shutdown().await;
    }

    /// A call the server read before it died is not sent again (the tool may have run): it gets
    /// `Closed`. The next call starts the server again and sends only itself.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_call_the_server_read_before_it_exited_is_not_sent_again() {
        let dir = tempfile::tempdir().unwrap();
        let mut client = McpClient::connect(&exiting_stdio_server(dir.path(), "mid_call"), None).await.expect("connects");
        let err = client.call_tool("write", json!({"path": "a"})).await.unwrap_err();
        assert!(matches!(err, McpError::Closed), "{err:?}");
        let (starts, read) = exiting_log(dir.path());
        assert_eq!(starts, 1, "no restart for a call that was sent: {read:?}");
        assert_eq!(read_of(&read, "tools/call").len(), 1, "{read:?}");
        // stderr is read on its own task: give it a moment
        for _ in 0..200 {
            if client.stderr_tail().contains("bye from") {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert!(client.stderr_tail().contains("bye from"), "the dead process's stderr: {:?}", client.stderr_tail());

        let err = client.call_tool("write", json!({"path": "b"})).await.unwrap_err();
        assert!(matches!(err, McpError::Closed), "{err:?}");
        let (starts, read) = exiting_log(dir.path());
        assert_eq!(starts, 2, "{read:?}");
        let calls = read_of(&read, "tools/call");
        assert_eq!(calls.len(), 2, "{read:?}");
        assert_eq!(calls[0].1["params"]["arguments"]["path"], "a");
        assert_eq!(calls[1].1["params"]["arguments"]["path"], "b", "only the new call went to the new process");
        assert_ne!(calls[0].0, calls[1].0);
        client.shutdown().await;
    }

    /// A server that exits right after every handshake is started again at most
    /// [`MAX_RESPAWNS`] times per client; after that calls get `Closed` and nothing is spawned.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_server_that_keeps_exiting_is_restarted_three_times_at_most() {
        let dir = tempfile::tempdir().unwrap();
        let mut client = McpClient::connect(&exiting_stdio_server(dir.path(), "after_handshake"), None).await.expect("connects");
        for call in 0..MAX_RESPAWNS + 2 {
            wait_until_exited(&client).await;
            let err = client.call_tool("a", json!({})).await.unwrap_err();
            assert!(matches!(err, McpError::Closed), "call {call}: {err:?}");
            let (starts, _) = exiting_log(dir.path());
            assert_eq!(starts, 1 + (call + 1).min(MAX_RESPAWNS), "call {call}");
        }
        let (_, read) = exiting_log(dir.path());
        assert_eq!(read_of(&read, "initialize").len(), 1 + MAX_RESPAWNS, "{read:?}");
        client.shutdown().await;
    }

    /// Two calls that both find the server exited start it once: the second waits for the
    /// restart, sees the process already replaced and sends on the new one.
    #[cfg(unix)]
    #[tokio::test]
    async fn calls_that_find_the_server_exited_start_it_once() {
        let dir = tempfile::tempdir().unwrap();
        let mut client = McpClient::connect(&exiting_stdio_server(dir.path(), "after_call"), None).await.expect("connects");
        client.call_tool("a", json!({})).await.unwrap();
        wait_until_exited(&client).await;
        let (b, c) = tokio::join!(client.call_tool("b", json!({})), client.call_tool("c", json!({})));
        let (b, c) = (b.unwrap().text, c.unwrap().text);
        assert_eq!(b, c, "both answered by the same new process");
        let (starts, read) = exiting_log(dir.path());
        assert_eq!(starts, 2, "{read:?}");
        assert_eq!(read_of(&read, "initialize").len(), 2, "{read:?}");
        assert_eq!(read_of(&read, "tools/call").len(), 3, "{read:?}");
        client.shutdown().await;
    }

    /// mcp-progress-keeps-alive: a `tools/call` retried after a respawn gets a full idle window
    /// from when it is sent again, not what the restart left of it. Here (timeout 2 s) the
    /// restart's handshake takes 1.2 s and the call 1 s more: counted from the first send it
    /// would give up at 2 s, before the reply at ~2.2 s.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_call_retried_after_a_slow_respawn_gets_a_full_idle_window() {
        let dir = tempfile::tempdir().unwrap();
        let mut server = exiting_stdio_server(dir.path(), "slow_restart");
        server.timeout_secs = 2;
        let mut client = McpClient::connect(&server, None).await.expect("connects");
        wait_until_exited(&client).await;
        let started = Instant::now();
        let text = client.call_tool("a", json!({})).await.expect("the retried call has its own idle window").text;
        assert!(started.elapsed() >= Duration::from_millis(2100), "{:?}", started.elapsed());
        let (starts, read) = exiting_log(dir.path());
        assert_eq!(starts, 2, "{read:?}");
        let inits = read_of(&read, "initialize");
        let calls = read_of(&read, "tools/call");
        assert_eq!(calls.len(), 1, "sent once, to the new process: {read:?}");
        assert_eq!(calls[0].0, inits[1].0);
        assert_eq!(text, format!("ok from {}", inits[1].0));
        assert!(read_of(&read, "notifications/cancelled").is_empty(), "{read:?}");
        assert!(client.progress.lock().unwrap().is_empty());
        client.shutdown().await;
    }

    /// A client that was shut down is not started again by a later call.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_shut_down_stdio_client_is_not_started_again() {
        let dir = tempfile::tempdir().unwrap();
        let mut client = McpClient::connect(&exiting_stdio_server(dir.path(), "after_call"), None).await.expect("connects");
        client.shutdown().await;
        let err = client.call_tool("a", json!({})).await.unwrap_err();
        assert!(matches!(err, McpError::Closed), "{err:?}");
        assert_eq!(exiting_log(dir.path()).0, 1);
    }

    #[test]
    fn key_headers_are_told_apart_by_name() {
        for name in ["Authorization", "authorization", "X-API-Key", "api-key", "X-Auth-Token", "Private-Token", "X-Client-Secret", "Cookie"] {
            assert!(is_key_header(name), "{name}");
        }
        for name in ["X-Workspace", "Accept", "User-Agent", "X-Region"] {
            assert!(!is_key_header(name), "{name}");
        }
    }
}
