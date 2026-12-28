//! Sharing this Mac's MCP servers with a kwant server (mac-link S2; docs/device-link.md).
//!
//! [`Hub`] holds everything: what the person switched on ([`store`]), one running program per
//! switched-on server ([`run`]), one connection per kwant server that has something on ([`link`])
//! and the calls running now. It knows nothing of windows, so the tests run it as the app does.
//!
//! Nothing is shared until a switch is turned on, and only the app's own pages can turn one
//! (window.rs). The server is not trusted to respect a switch: every call is checked here.

pub mod found;
mod link;
pub mod log;
pub mod procs;
pub mod run;
pub mod store;
pub mod strip;
pub mod view;
pub mod window;

#[cfg(all(test, unix))]
mod tests;

use kwnt::device_link::proto::{self, SpaceRef};
use run::{Runner, State};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Instant;
use store::{Added, Cleared, Program, Saved, Share};
use tokio::runtime::Handle;
use tokio::sync::{oneshot, watch, Notify};
use tokio::task::JoinHandle;
use tokio_tungstenite::tungstenite::http::HeaderValue;

/// What the hub needs from the app around it.
pub trait Around: Send + Sync + 'static {
    /// The sign-in cookie header for a server, when there is a sign-in. Blocks: never called on
    /// the main thread.
    fn cookie(&self, origin: &str) -> Option<HeaderValue>;
    /// Something changed: the Share window, the menu and the strip look again.
    fn changed(&self);
    /// The Mac's name, as the server will call it.
    fn label(&self) -> String;
    fn version(&self) -> String;
}

/// Where the connection to one kwant server stands.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Status {
    /// Nothing on, so no connection.
    #[default]
    Idle,
    Connecting,
    Connected,
    SignedOut,
    Unreachable,
    /// The server has no address for a Mac to link to.
    ServerTooOld,
    /// This app is too old for the server.
    AppTooOld,
    /// A newer link of this Mac took over.
    Replaced,
}

#[derive(Debug, Clone, Default)]
struct Link {
    status: Status,
    /// The sign-in the link last went out with: `SignedOut` is about that one.
    sign_in: Option<HeaderValue>,
    spaces: Vec<SpaceRef>,
    /// Why the server didn't take a share (`refused`), by share id.
    refused: HashMap<String, String>,
    /// Shares the server has acknowledged.
    acked: HashSet<String>,
    /// The tool names in the list last sent, by share id.
    sent: HashMap<String, HashSet<String>>,
    /// The server's own id for a share: what its pages know it by.
    ids: HashMap<String, String>,
}

impl Link {
    /// Signed in again since the server turned this Mac away: signed out no longer holds, and
    /// nothing turns itself back on. The old sign-in can still be there just after, and doesn't
    /// count.
    fn signed_in_with(&mut self, now: &HeaderValue) {
        if self.status == Status::SignedOut && self.sign_in.as_ref() != Some(now) {
            self.status = Status::Idle;
        }
    }
}

/// Why a running call is being dropped.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DropCall {
    /// The server no longer waits for it: no answer is sent.
    Server,
    /// Switched off or stopped on this Mac: the server is told.
    Stopped,
}

struct Running {
    origin: String,
    share_id: String,
    bot: String,
    avatar: Option<String>,
    tool: String,
    cancel: Option<oneshot::Sender<DropCall>>,
    /// The order the calls arrived in.
    seq: u64,
}

/// The row a click was on is gone.
const GONE: &str = "That server is no longer there. Look again.";
/// The window showed another command than the one that click would start now.
const CHANGED: &str = "That command has changed. Look again.";

/// A shared server: the kwant server's origin and the share's id.
type Key = (String, String);

#[derive(Default)]
struct Inner {
    saved: Saved,
    runners: HashMap<Key, Runner>,
    /// Just switched on by the person: a start that fails switches it off again.
    first_start: HashSet<Key>,
    /// What a start that switched itself off printed.
    did_not_start: HashMap<Key, String>,
    links: HashMap<String, Link>,
    tasks: HashMap<String, (JoinHandle<()>, Arc<Notify>)>,
    calls: HashMap<Key, Running>,
    strips: HashMap<String, strip::Memory>,
    next_seq: u64,
}

pub struct Hub {
    data_dir: PathBuf,
    home: PathBuf,
    runtime: Handle,
    around: Arc<dyn Around>,
    ledger: Arc<procs::Ledger>,
    log: log::CallLog,
    inner: Mutex<Inner>,
    /// Bumped on every change that can change what a server should be told.
    rev: watch::Sender<u64>,
}

impl Hub {
    /// Ends what the last run of the app left behind, and reads what is shared. Starts nothing
    /// until [`Hub::start`].
    pub fn new(data_dir: PathBuf, home: PathBuf, runtime: Handle, around: Arc<dyn Around>) -> Arc<Hub> {
        let ledger = Arc::new(procs::Ledger::open(&data_dir));
        let saved = Saved::load(&data_dir);
        Arc::new(Hub {
            log: log::CallLog::new(&data_dir),
            data_dir,
            home,
            runtime,
            around,
            ledger,
            inner: Mutex::new(Inner { saved, ..Inner::default() }),
            rev: watch::channel(0).0,
        })
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap()
    }

    /// Something changed. Never call it while holding the lock.
    fn changed(&self) {
        self.rev.send_modify(|r| *r += 1);
        self.around.changed();
    }

    fn save(&self, inner: &Inner) -> bool {
        match inner.saved.save(&self.data_dir) {
            Ok(()) => true,
            Err(e) => {
                tracing::warn!(error = %e, "couldn't save what is shared");
                false
            }
        }
    }

    /// Starts what was on when the app last ran.
    pub fn start(self: &Arc<Self>) {
        let on: Vec<(String, Vec<String>)> = self
            .lock()
            .saved
            .servers
            .iter()
            .map(|(origin, s)| (origin.clone(), s.shares.iter().filter(|s| s.on).map(|s| s.share_id.clone()).collect()))
            .collect();
        for (origin, shares) in on {
            for share_id in shares {
                self.run(&origin, &share_id);
            }
            self.ensure_link(&origin);
        }
        self.changed();
    }

    /// Ends every shared program and connection (the app is exiting). What is on stays on.
    pub fn shutdown(&self) {
        let mut inner = self.lock();
        for (_, (task, _)) in inner.tasks.drain() {
            task.abort();
        }
        for (_, runner) in inner.runners.drain() {
            runner.stop();
        }
    }

    /// Starts the program of a share that is on, unless it runs already with the same command.
    fn run(self: &Arc<Self>, origin: &str, share_id: &str) {
        let _inside = self.runtime.enter();
        let key = (origin.to_string(), share_id.to_string());
        let mut inner = self.lock();
        let Some(share) = inner.saved.servers.get(origin).and_then(|s| s.share(share_id)).filter(|s| s.on) else {
            return;
        };
        let (name, program) = (share.name.clone(), share.program.clone());
        if inner.runners.get(&key).is_some_and(|r| *r.program() == program) {
            return;
        }
        let hub = Arc::downgrade(self);
        let told = key.clone();
        let changed: Arc<dyn Fn() + Send + Sync> = Arc::new(move || {
            if let Some(hub) = hub.upgrade() {
                hub.program_changed(&told);
            }
        });
        let runner = Runner::start(&name, program, self.home.clone(), self.ledger.clone(), changed);
        inner.runners.insert(key, runner);
    }

    fn program_changed(&self, key: &Key) {
        let mut inner = self.lock();
        let state = inner.runners.get(key).map(Runner::state);
        match state {
            Some(State::Failed { details }) if inner.first_start.remove(key) => {
                // "Didn't start, so it isn't shared."
                if let Some(share) = inner.saved.servers.get_mut(&key.0).and_then(|s| s.share_mut(&key.1)) {
                    share.on = false;
                }
                inner.did_not_start.insert(key.clone(), details);
                inner.runners.remove(key);
                self.save(&inner);
            }
            Some(State::Ready { .. }) => {
                inner.first_start.remove(key);
            }
            _ => {}
        }
        drop(inner);
        self.changed();
    }

    /// A switch turned on. `row` is the row's id in the Share window, and `shown` the stamp of the
    /// command that row showed there. "Turn back on", on the strip, shows no command and passes
    /// none: the copy that was stopped starts again.
    pub fn switch_on(self: &Arc<Self>, origin: &str, row: &str, shown: Option<&str>) -> Result<(), &'static str> {
        let found = found::look(&self.home);
        let share_id = {
            let mut inner = self.lock();
            let rows = view::rows(&inner.saved, origin, &found);
            let row = rows.into_iter().find(|r| r.id == row).ok_or(GONE)?;
            if shown.is_some_and(|shown| shown != view::stamp(&row.name, &row.program)) {
                return Err(CHANGED);
            }
            let server = inner.saved.server(origin);
            server.cleared = None;
            let share_id = match &row.share_id {
                Some(id) => id.clone(),
                None => {
                    server.shares.push(Share {
                        share_id: store::new_id(),
                        name: row.name.clone(),
                        program: row.program.clone(),
                        found_in: row.found_in.clone(),
                        on: false,
                        space_id: None,
                        accepted: false,
                    });
                    server.shares.last().expect("just pushed").share_id.clone()
                }
            };
            let share = server.share_mut(&share_id).ok_or(GONE)?;
            let before = share.clone();
            // off, the window shows the command its settings file has now: that one is copied
            if !share.on && shown.is_some() {
                share.program = row.program;
                share.found_in = row.found_in;
            }
            share.on = true;
            if !self.save(&inner) {
                if let Some(share) = inner.saved.server(origin).share_mut(&share_id) {
                    *share = before;
                }
                return Err("kwant couldn't save that. Check that ~/.kwnt can be written.");
            }
            let key = (origin.to_string(), share_id.clone());
            inner.did_not_start.remove(&key);
            inner.first_start.insert(key);
            if let Some(link) = inner.links.get_mut(origin) {
                link.refused.remove(&share_id);
            }
            if let Some(strip) = inner.strips.get_mut(origin) {
                strip.turned_on(&share_id);
            }
            share_id
        };
        self.run(origin, &share_id);
        self.ensure_link(origin);
        self.changed();
        Ok(())
    }

    /// The space the person picked for a new share.
    pub fn give_to_space(self: &Arc<Self>, origin: &str, share_id: &str, space_id: &str) {
        {
            let mut inner = self.lock();
            let known = inner.links.get(origin).is_some_and(|l| l.spaces.iter().any(|s| s.id == space_id));
            let Some(share) = inner.saved.server(origin).share_mut(share_id).filter(|_| known) else {
                return;
            };
            share.space_id = Some(space_id.to_string());
            self.save(&inner);
        }
        self.changed();
    }

    /// Switched off, or Stop: its calls are dropped, its program ends, and the server is told.
    pub fn switch_off(self: &Arc<Self>, origin: &str, share_id: &str) {
        {
            let mut inner = self.lock();
            let Some(share) = inner.saved.server(origin).share_mut(share_id) else {
                return;
            };
            share.on = false;
            self.save(&inner);
            self.drop_share(&mut inner, origin, share_id);
        }
        self.ensure_link(origin);
        self.changed();
    }

    /// Ends a share's calls, running or waiting for a place. The server is told.
    fn cancel_calls(inner: &mut Inner, origin: &str, share_id: &str) {
        for call in inner.calls.values_mut().filter(|c| c.origin == origin && c.share_id == share_id) {
            if let Some(cancel) = call.cancel.take() {
                let _ = cancel.send(DropCall::Stopped);
            }
        }
    }

    fn drop_share(&self, inner: &mut Inner, origin: &str, share_id: &str) {
        let key = (origin.to_string(), share_id.to_string());
        Self::cancel_calls(inner, origin, share_id);
        inner.first_start.remove(&key);
        inner.did_not_start.remove(&key);
        if let Some(runner) = inner.runners.remove(&key) {
            runner.stop();
        }
        if let Some(link) = inner.links.get_mut(origin) {
            link.acked.remove(share_id);
            link.sent.remove(share_id);
        }
    }

    /// Stop on the strip or in the menu: as switching off, and the strip offers to undo it.
    pub fn stop(self: &Arc<Self>, origin: &str, share_id: &str) {
        {
            let mut inner = self.lock();
            let Some(name) = inner.saved.server(origin).share(share_id).map(|s| s.name.clone()) else {
                return;
            };
            inner.strips.entry(origin.to_string()).or_default().stopped(share_id, &name, Instant::now());
        }
        self.switch_off(origin, share_id);
    }

    /// Everything for a server ends at once, with or without a network: signed out, or (`forget`)
    /// removed from the app.
    pub fn end_server(self: &Arc<Self>, origin: &str, forget: bool) {
        {
            let mut inner = self.lock();
            let shares: Vec<String> = match inner.saved.servers.get_mut(origin) {
                Some(server) => {
                    server.all_off();
                    // the server drops what it holds with the sign-in: nothing to tell it later
                    server.announced = false;
                    server.shares.iter().map(|s| s.share_id.clone()).collect()
                }
                None => return,
            };
            for share_id in shares {
                self.drop_share(&mut inner, origin, &share_id);
            }
            if let Some((task, _)) = inner.tasks.remove(origin) {
                task.abort();
            }
            link::drop_calls(&mut inner, origin);
            inner.links.remove(origin);
            inner.strips.remove(origin);
            if forget {
                inner.saved.servers.remove(origin);
            }
            self.save(&inner);
        }
        self.changed();
    }

    /// "Add by command". The server arrives off.
    pub fn add(self: &Arc<Self>, name: &str, command: &str) -> Result<(), &'static str> {
        let name: String = name.trim().chars().filter(|c| !c.is_control()).take(60).collect();
        if name.is_empty() {
            return Err("Type a name.");
        }
        let program: Program = found::split_command(command).ok_or("Type the command.")?;
        {
            let mut inner = self.lock();
            let added = Added { name, program };
            if !inner.saved.added.contains(&added) {
                inner.saved.added.push(added);
                if !self.save(&inner) {
                    inner.saved.added.pop();
                    return Err("kwant couldn't save that. Check that ~/.kwnt can be written.");
                }
            }
        }
        self.changed();
        Ok(())
    }

    /// Takes away a server that was added by command, everywhere.
    pub fn remove_added(self: &Arc<Self>, origin: &str, row: &str) {
        let found = found::look(&self.home);
        {
            let mut inner = self.lock();
            let Some(row) = view::rows(&inner.saved, origin, &found).into_iter().find(|r| r.id == row && r.by_command)
            else {
                return;
            };
            inner.saved.added.retain(|a| !(a.name == row.name && a.program == row.program));
            let shares: Vec<(String, String)> = inner
                .saved
                .servers
                .iter()
                .flat_map(|(o, s)| {
                    s.shares
                        .iter()
                        .filter(|s| s.found_in.is_empty() && s.name == row.name && s.program == row.program)
                        .map(|s| (o.clone(), s.share_id.clone()))
                })
                .collect();
            for (origin, share_id) in shares {
                self.drop_share(&mut inner, &origin, &share_id);
                if let Some(server) = inner.saved.servers.get_mut(&origin) {
                    server.shares.retain(|s| s.share_id != share_id);
                }
            }
            self.save(&inner);
        }
        self.changed();
    }

    /// "Use the new one": copies the command the config file has now, when that is still the one
    /// the window showed (`shown` is its stamp).
    pub fn use_new(self: &Arc<Self>, origin: &str, share_id: &str, shown: &str) -> Result<(), &'static str> {
        let found = found::look(&self.home);
        {
            let mut inner = self.lock();
            let row =
                view::rows(&inner.saved, origin, &found).into_iter().find(|r| r.share_id.as_deref() == Some(share_id));
            let (program, found_in) = row
                .and_then(|r| {
                    let (program, found_in) = r.newer?;
                    (view::stamp(&r.name, &program) == shown).then_some((program, found_in))
                })
                .ok_or(CHANGED)?;
            let share = inner.saved.server(origin).share_mut(share_id).ok_or(GONE)?;
            share.program = program;
            share.found_in = found_in;
            self.save(&inner);
            // a call allowed for the old command is not run on the new one
            Self::cancel_calls(&mut inner, origin, share_id);
        }
        self.run(origin, share_id);
        self.changed();
        Ok(())
    }

    pub fn details(&self, origin: &str, share_id: &str) -> Option<String> {
        let inner = self.lock();
        let key = (origin.to_string(), share_id.to_string());
        inner.did_not_start.get(&key).cloned().or_else(|| match inner.runners.get(&key)?.state() {
            State::Failed { details } => Some(details),
            _ => None,
        })
    }

    /// What the Share window for `origin` shows. Blocks (it reads the sign-in): never called on
    /// the main thread.
    pub fn window_state(&self, origin: &str, host: &str) -> Value {
        let found = found::look(&self.home);
        let sign_in = self.around.cookie(origin);
        let label = self.around.label();
        let mut inner = self.lock();
        if let (Some(link), Some(sign_in)) = (inner.links.get_mut(origin), &sign_in) {
            link.signed_in_with(sign_in);
        }
        view::window(&inner, origin, host, &label, sign_in.is_some(), &found)
    }

    /// The server's own id for a share, once it has taken it: "Choose bots" opens it there.
    pub fn server_id(&self, origin: &str, share_id: &str) -> Option<String> {
        self.lock().links.get(origin)?.ids.get(share_id).cloned()
    }

    /// What the strip for `origin` shows now, or `None` for no strip.
    pub fn strip(&self, origin: &str, host: &str, now: Instant) -> Option<strip::Strip> {
        self.lock().strips.get(origin)?.strip(host, now)
    }

    /// What the menu shows for a server while it uses something here: the strip's line, and what
    /// can be stopped as `(share_id, name)`.
    pub fn menu_use(&self, origin: &str, host: &str, now: Instant) -> Option<(String, Vec<(String, String)>)> {
        let inner = self.lock();
        let memory = inner.strips.get(origin)?;
        let shares = memory.in_view(now);
        (!shares.is_empty()).then(|| memory.strip(host, now).map(|s| (s.title, shares)))?
    }

    /// Origins with something on, or a strip still to show.
    pub fn origins(&self) -> Vec<String> {
        let inner = self.lock();
        let mut all: Vec<String> = inner.saved.servers.keys().chain(inner.strips.keys()).cloned().collect();
        all.sort();
        all.dedup();
        all
    }

    /// "Turn back on", on the strip after Stop.
    pub fn resume(self: &Arc<Self>, origin: &str) {
        let shares = self.lock().strips.get_mut(origin).map(strip::Memory::take_stopped).unwrap_or_default();
        for share_id in shares {
            if let Err(e) = self.switch_on(origin, &share_id, None) {
                tracing::info!(reason = e, "couldn't turn a shared server back on");
            }
        }
        self.changed();
    }

    /// Tries to reach a server again now (the person did something, or the Mac woke).
    pub fn ensure_link(self: &Arc<Self>, origin: &str) {
        let mut inner = self.lock();
        let wanted = inner.saved.servers.get(origin).is_some_and(|s| s.any_on() || s.announced);
        if !wanted {
            return;
        }
        if let Some((task, kick)) = inner.tasks.get(origin) {
            if !task.is_finished() {
                kick.notify_one();
                return;
            }
        }
        let kick = Arc::new(Notify::new());
        let task = self.runtime.spawn(link::run(self.clone(), origin.to_string(), kick.clone()));
        inner.tasks.insert(origin.to_string(), (task, kick));
    }

    fn set_status(&self, origin: &str, status: Status) {
        {
            let mut inner = self.lock();
            let link = inner.links.entry(origin.to_string()).or_default();
            if link.status == status {
                return;
            }
            link.status = status;
        }
        self.around.changed();
    }

    /// The server signed us out (`cleared: None`) or removed this Mac: everything off for it.
    fn server_dropped_us(self: &Arc<Self>, origin: &str, cleared: Option<Cleared>, status: Status) {
        {
            let mut inner = self.lock();
            let server = inner.saved.server(origin);
            server.all_off();
            server.announced = false;
            server.linked = cleared.is_none() && server.linked;
            server.cleared = cleared;
            let shares: Vec<String> = server.shares.iter().map(|s| s.share_id.clone()).collect();
            for share_id in shares {
                self.drop_share(&mut inner, origin, &share_id);
            }
            let link = inner.links.entry(origin.to_string()).or_default();
            link.status = status;
            link.acked.clear();
            link.sent.clear();
            self.save(&inner);
        }
        self.changed();
    }

    /// The shared servers being used now, by id and name.
    #[cfg(test)]
    pub fn in_use(&self, origin: &str) -> Vec<(String, String)> {
        let inner = self.lock();
        strip::using(&inner, origin).into_iter().map(|u| (u.share_id, u.name)).collect()
    }

    pub fn status(&self, origin: &str) -> Status {
        self.lock().links.get(origin).map(|l| l.status.clone()).unwrap_or_default()
    }
}

/// A tool as the server keeps it: name, description, input schema and annotations.
fn trimmed_tool(tool: &Value) -> Option<Value> {
    let name = tool["name"].as_str()?;
    let mut out = json!({ "name": name });
    for key in ["description", "inputSchema", "annotations"] {
        if let Some(value) = tool.get(key).filter(|v| !v.is_null()) {
            out[key] = value.clone();
        }
    }
    Some(out)
}

/// `serverInfo`, only what names it.
fn trimmed_info(info: &Value) -> Value {
    let mut out = serde_json::Map::new();
    for key in ["name", "version", "title"] {
        if let Some(value) = info[key].as_str() {
            out.insert(key.into(), value.chars().take(100).collect::<String>().into());
        }
    }
    out.into()
}

/// Why this Mac doesn't send a tool list the server would refuse, or close the link over.
fn too_big(tools: &[Value]) -> Option<&'static str> {
    if tools.len() > proto::MAX_TOOLS_PER_SHARE {
        return Some(proto::refused::TOO_MANY_TOOLS);
    }
    let bytes = serde_json::to_vec(tools).map_or(usize::MAX, |v| v.len());
    (bytes > proto::MAX_TOOL_LIST_BYTES).then_some(proto::refused::TOOLS_TOO_BIG)
}
