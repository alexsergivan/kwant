//! One shared server running on this Mac: one [`McpClient`] for as long as its switch is on,
//! started again by the client itself when it exits, and by this supervisor with a new client
//! once the client has given up. Every change is reported, so the server hears the new list.

use super::procs::Ledger;
use super::store::Program;
use kwnt::db::models::McpServer;
use kwnt::mcp::client::{McpClient, McpError, StdioOptions, ToolCallResult};
use serde_json::Value;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::Notify;
use tokio::task::JoinHandle;

/// How long a start (the handshake and the first tool list) may take.
const START_WAIT_SECS: i64 = 60;
/// Waits before a new client, from the first failure on.
const AGAIN_AFTER: [u64; 5] = [2, 5, 15, 30, 60];
/// A server with no tools yet (Studio before it is open) is asked again this often.
const EMPTY_EVERY: Duration = Duration::from_secs(5);
/// How often the processes of a running server are written down again.
const NOTE_EVERY: Duration = Duration::from_secs(30);
/// Lines of a failed start that "Show details" shows.
const DETAIL_LINES: usize = 12;

#[derive(Debug, Clone, PartialEq)]
pub enum State {
    Starting,
    /// `tools` as the server sent them.
    Ready {
        tools: Vec<Value>,
        server_info: Value,
    },
    /// `details`: what it printed, keys hidden. Stays on this Mac.
    Failed {
        details: String,
    },
}

struct Inner {
    state: Mutex<State>,
    client: Mutex<Option<Arc<McpClient>>>,
    /// The process groups of this server that are running.
    groups: Mutex<Vec<u32>>,
    stopped: Mutex<bool>,
    ledger: Arc<Ledger>,
    changed: Arc<dyn Fn() + Send + Sync>,
    relist: Arc<Notify>,
    program: Program,
}

impl Inner {
    fn set(&self, state: State) {
        let changed = {
            let mut now = self.state.lock().unwrap();
            let changed = *now != state;
            *now = state;
            changed
        };
        if changed && !*self.stopped.lock().unwrap() {
            (self.changed)();
        }
    }

    /// Ends every process group but the newest `keep`.
    fn end_groups(&self, keep: usize) {
        let old: Vec<u32> = {
            let mut groups = self.groups.lock().unwrap();
            let n = groups.len().saturating_sub(keep);
            groups.drain(..n).collect()
        };
        for group in old {
            self.ledger.end(group);
        }
    }

    fn note(&self) {
        let groups = self.groups.lock().unwrap().clone();
        for group in groups {
            self.ledger.note(group);
        }
    }
}

pub struct Runner {
    inner: Arc<Inner>,
    task: JoinHandle<()>,
}

/// Why a call gave no result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Fail {
    /// The server isn't running.
    NotRunning,
    Timeout,
    Cancelled,
    Failed(String),
}

impl Runner {
    /// Starts `program` in `home`. `changed` is called whenever [`Runner::state`] would answer
    /// differently. Must be called inside a tokio runtime.
    pub fn start(
        name: &str,
        program: Program,
        home: PathBuf,
        ledger: Arc<Ledger>,
        changed: Arc<dyn Fn() + Send + Sync>,
    ) -> Runner {
        let inner = Arc::new(Inner {
            state: Mutex::new(State::Starting),
            client: Mutex::new(None),
            groups: Mutex::new(Vec::new()),
            stopped: Mutex::new(false),
            ledger,
            changed,
            relist: Arc::new(Notify::new()),
            program,
        });
        let task = tokio::spawn(supervise(inner.clone(), name.to_string(), home));
        Runner { inner, task }
    }

    pub fn program(&self) -> &Program {
        &self.inner.program
    }

    pub fn state(&self) -> State {
        self.inner.state.lock().unwrap().clone()
    }

    /// The one place a shared server's tool is called. `cancel` ends this call alone: the server
    /// is told, and the others on this client go on. Never `cancel_pending`, which would cancel
    /// every bot's call.
    pub fn call(
        &self,
        tool: String,
        arguments: Value,
        idle: Duration,
        cancel: impl std::future::Future<Output = ()> + Send + 'static,
    ) -> impl std::future::Future<Output = Result<ToolCallResult, Fail>> + Send + 'static {
        let inner = self.inner.clone();
        async move {
            let client = inner.client.lock().unwrap().clone().ok_or(Fail::NotRunning)?;
            let cancel = async move {
                cancel.await;
                "stopped".to_string()
            };
            client.call_tool_within(&tool, arguments, idle, cancel).await.map_err(|e| match e {
                McpError::Cancelled(_) => Fail::Cancelled,
                McpError::Timeout(..) => Fail::Timeout,
                McpError::Rpc { message, .. } => Fail::Failed(message),
                McpError::Closed | McpError::Spawn(_) => {
                    // the supervisor looks whether this client still starts the server
                    inner.relist.notify_one();
                    Fail::NotRunning
                }
                _ => Fail::Failed("The server on the Mac answered in a way kwant couldn't read.".into()),
            })
        }
    }

    /// Ends the server and everything it started, now.
    pub fn stop(&self) {
        *self.inner.stopped.lock().unwrap() = true;
        self.task.abort();
        *self.inner.client.lock().unwrap() = None;
        self.inner.end_groups(0);
    }
}

impl Drop for Runner {
    fn drop(&mut self) {
        self.stop();
    }
}

fn row(name: &str, program: &Program) -> McpServer {
    McpServer {
        id: String::new(),
        name: name.to_string(),
        transport: "stdio".into(),
        command: Some(program.command.clone()),
        args: program.args.clone(),
        url: None,
        env: program.env.clone(),
        headers: Default::default(),
        enabled: true,
        timeout_secs: START_WAIT_SECS,
        created_at: None,
    }
}

fn options(inner: &Arc<Inner>) -> StdioOptions {
    let spawned = Arc::downgrade(inner);
    StdioOptions {
        own_process_group: true,
        private_stderr: true,
        tools_changed: Some(inner.relist.clone()),
        on_spawn: Some(Arc::new(move |pid| {
            let Some(inner) = spawned.upgrade() else {
                return;
            };
            let again = {
                let mut groups = inner.groups.lock().unwrap();
                groups.push(pid);
                groups.len() > 1
            };
            // the client started it again: the old process's helpers go, and the list is read anew
            inner.end_groups(1);
            inner.ledger.note(pid);
            if *inner.stopped.lock().unwrap() {
                inner.end_groups(0);
            } else if again {
                inner.relist.notify_one();
            }
        })),
    }
}

async fn supervise(inner: Arc<Inner>, name: String, home: PathBuf) {
    let server = row(&name, &inner.program);
    let mut failures = 0;
    loop {
        match McpClient::connect_with(&server, Some(&home), options(&inner)).await {
            Ok(client) => match client.list_tool_entries().await {
                Ok(tools) => {
                    failures = 0;
                    let client = Arc::new(client);
                    *inner.client.lock().unwrap() = Some(client.clone());
                    inner.set(State::Ready { tools, server_info: client.server_info.clone() });
                    inner.note();
                    watch(&inner, &client).await;
                    *inner.client.lock().unwrap() = None;
                    inner.set(State::Failed { details: details(&client.stderr_tail(), &inner.program) });
                }
                Err(e) => inner
                    .set(State::Failed { details: details(&format!("{}\n{e}", client.stderr_tail()), &inner.program) }),
            },
            Err(e) => {
                let said = match &e {
                    McpError::Startup { message, stderr_tail } => format!("{stderr_tail}\n{message}"),
                    other => other.to_string(),
                };
                inner.set(State::Failed { details: details(&said, &inner.program) });
            }
        }
        inner.end_groups(0);
        tokio::time::sleep(Duration::from_secs(AGAIN_AFTER[failures.min(AGAIN_AFTER.len() - 1)])).await;
        failures += 1;
    }
}

/// Keeps the tool list current while the client works. Returns when it has given up.
async fn watch(inner: &Arc<Inner>, client: &McpClient) {
    loop {
        let empty = matches!(&*inner.state.lock().unwrap(), State::Ready { tools, .. } if tools.is_empty());
        let ask = tokio::select! {
            _ = inner.relist.notified() => true,
            _ = tokio::time::sleep(if empty { EMPTY_EVERY } else { NOTE_EVERY }) => empty,
        };
        inner.note();
        if !ask {
            continue;
        }
        // on a server that exited this starts it again, while the client still will
        match client.list_tool_entries().await {
            Ok(tools) => inner.set(State::Ready { tools, server_info: client.server_info.clone() }),
            Err(McpError::Closed | McpError::Spawn(_)) => return,
            Err(e) => tracing::debug!(error = %e, "a shared server didn't list its tools"),
        }
    }
}

/// The last lines a server printed, with the values it was given hidden, and anything that looks
/// like a key.
pub fn details(said: &str, program: &Program) -> String {
    let mut text = crate::redact::redact(said).into_owned();
    let mut secrets: Vec<&str> = program.env.values().map(String::as_str).collect();
    let mut after_flag = false;
    for arg in &program.args {
        let (name, value) = arg.split_once('=').unwrap_or((arg, ""));
        if after_flag && !arg.starts_with('-') {
            secrets.push(arg);
        }
        if names_a_key(name) && !value.is_empty() {
            secrets.push(value);
        }
        after_flag = arg.starts_with('-') && value.is_empty() && names_a_key(arg);
    }
    secrets.sort_by_key(|s| std::cmp::Reverse(s.len()));
    for secret in secrets.into_iter().filter(|s| s.len() >= 4) {
        text = text.replace(secret, "••••");
    }
    let lines: Vec<String> = text
        .lines()
        .map(str::trim_end)
        .filter(|l| !l.is_empty())
        .map(|l| l.split(' ').map(|w| if looks_secret(w) { "••••" } else { w }).collect::<Vec<_>>().join(" "))
        .collect();
    lines[lines.len().saturating_sub(DETAIL_LINES)..].join("\n")
}

fn names_a_key(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    ["key", "token", "secret", "auth", "password"].iter().any(|w| n.contains(w))
}

/// A long run of letters and digits with no path in it: a key, more likely than a word.
fn looks_secret(word: &str) -> bool {
    let word = word.trim_matches(|c: char| !c.is_ascii_alphanumeric());
    word.len() >= 24
        && !word.contains('/')
        && word.chars().all(|c| c.is_ascii_alphanumeric() || "_-.=+".contains(c))
        && word.chars().any(|c| c.is_ascii_digit())
        && word.chars().any(|c| c.is_ascii_alphabetic())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn details_hide_the_keys_the_server_was_given() {
        let program = Program {
            command: "x".into(),
            args: ["--api-key", "hunter22", "--auth-token=abcd9999", "--verbose"].map(String::from).to_vec(),
            env: [("FIGMA_TOKEN".to_string(), "figd_123456".to_string())].into_iter().collect(),
        };
        let said = "bad token figd_123456\n\nkey hunter22 and abcd9999\nsk-proj-AbC123dEf456GhI789jKl012 refused\n--verbose /usr/lib/node_modules/a1b2c3d4e5f6/index.js";
        let shown = details(said, &program);
        for secret in ["figd_123456", "hunter22", "abcd9999", "AbC123dEf456"] {
            assert!(!shown.contains(secret), "{shown}");
        }
        assert!(shown.contains("--verbose /usr/lib/node_modules/a1b2c3d4e5f6/index.js"), "{shown}");
        assert_eq!(details(&"line\n".repeat(40), &program).lines().count(), DETAIL_LINES);
    }
}
