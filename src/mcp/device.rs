//! mac-link: what [`McpClient`](super::McpClient) needs from the links to the person's Macs to use
//! a server one of them shares (`transport = 'device'`). `device_link::DeviceLinks` does the work;
//! this is only the seam, so the client doesn't know about sockets.

use super::client::McpTool;
use crate::device_link::words::CallFail;
use async_trait::async_trait;
use serde_json::Value;
use std::sync::Arc;
use std::time::Duration;

/// The bot a call is made for: named on the Mac while it works there, and in the log.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DeviceCaller {
    pub kwant_id: String,
    /// The bot's display name.
    pub bot: String,
    /// Its picture's short key (`avatar_sprite`), never an image.
    pub avatar: Option<String>,
    pub turn_id: String,
}

/// One tool call to a shared server.
#[derive(Debug, Clone, Copy)]
pub struct ToCall<'a> {
    pub server_id: &'a str,
    /// The server's name in kwnt, for the words when its row is gone by now.
    pub server_name: &'a str,
    pub tool: &'a str,
    pub arguments: &'a Value,
    /// How long the tool may be silent; the Mac keeps this clock.
    pub timeout: Duration,
    pub caller: &'a DeviceCaller,
    /// The server the call was allowed for (`DeviceShare::mark`): it isn't sent to another one.
    /// `None` when nobody decided about it.
    pub mark: Option<&'a str>,
}

#[async_trait]
pub trait DeviceCalls: Send + Sync {
    /// What the server said it is and its tools, as the Mac last sent them, whether it is there now
    /// or not. `None` when the server isn't shared from a Mac any more.
    async fn saved(&self, server_id: &str) -> Result<Option<(Value, Vec<McpTool>)>, String>;

    /// Whether a call of the bot `kwant_id` would reach the server now, else why not. Waits a few
    /// seconds for a Mac that was there a moment ago. What it gives stands for the server and its
    /// program (`DeviceShare::mark`): an answer about one isn't for another.
    async fn ready(&self, server_id: &str, server_name: &str, kwant_id: &str) -> Result<String, CallFail>;

    /// Makes one call and waits for the raw `tools/call` result. It is sent at most once, and
    /// dropping the wait cancels it on the Mac.
    async fn call(&self, call: ToCall<'_>) -> Result<Value, CallFail>;
}

/// How a turn reaches the shared servers of its bot.
#[derive(Clone)]
pub struct DeviceAccess {
    pub calls: Arc<dyn DeviceCalls>,
    pub caller: DeviceCaller,
}
