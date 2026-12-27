//! mac-link: what the Mac app and the server say to each other over `GET /api/device-link/ws`.
//! One definition for both sides (`apps/mac` depends on this crate). Contract: docs/device-link.md.
//!
//! One JSON object per text message, its type in `t`. An unknown type or field is ignored, so
//! either side can be the newer one; a message without a type, or a known one with the wrong
//! shape, breaks the protocol ([`close::PROTOCOL`]). No message carries a shared server's command,
//! arguments, environment, URL or path.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::time::Duration;

/// The WebSocket subprotocol both sides ask for.
pub const SUBPROTOCOL: &str = "kwant-device-link.1";
/// The protocol version this build speaks.
pub const VERSION: u32 = 1;
/// The oldest version the server still answers; an older Mac is closed with [`close::TOO_OLD`].
pub const MIN_VERSION: u32 = 1;

/// One message, either way.
pub const MAX_MESSAGE_BYTES: usize = 1024 * 1024;
/// What the socket itself takes before it gives up on a message. Above [`MAX_MESSAGE_BYTES`], so a
/// message a little too long is read and answered with a close code instead of a dropped socket.
pub const MAX_SOCKET_MESSAGE_BYTES: usize = 2 * MAX_MESSAGE_BYTES;
/// How long the Mac has to say `hello`.
pub const HELLO_WAIT: Duration = Duration::from_secs(10);
/// How often each side pings.
pub const PING_EVERY: Duration = Duration::from_secs(20);
/// Nothing heard for this long: the other side is gone.
pub const SILENT_AFTER: Duration = Duration::from_secs(45);
/// A socket that takes no write for this long is closed.
pub const WRITE_WAIT: Duration = Duration::from_secs(20);
/// How often the server checks that the sign-in behind a link still holds.
pub const SESSION_CHECK_EVERY: Duration = Duration::from_secs(60);
/// Frames waiting to be written that go before calls (answers, `cancel`, `unshare`).
pub const CONTROL_QUEUE: usize = 64;
/// Calls waiting to be written. More than can be running, because one that ended while it waited is
/// only left out when the writer gets to it.
pub const CALL_QUEUE: usize = 32;

/// Servers one Mac may share.
pub const MAX_SHARES: usize = 32;
/// Entries one `shares` list may have before the link is closed. Those between [`MAX_SHARES`] and
/// this are refused one by one.
pub const MAX_LISTED_SHARES: usize = 4 * MAX_SHARES;
/// Tools of one shared server.
pub const MAX_TOOLS_PER_SHARE: usize = 256;
/// The JSON of one shared server's tool list.
pub const MAX_TOOL_LIST_BYTES: usize = 512 * 1024;
/// The Mac sends `shares` one share per message when the whole list is bigger than this.
pub const SPLIT_SHARES_ABOVE_BYTES: usize = 256 * 1024;
/// Macs linked to one server at a time.
pub const MAX_LINKS: usize = 20;
/// Tries to link, per sign-in and minute.
pub const MAX_ATTEMPTS_PER_MINUTE: usize = 30;
/// Characters kept of a Mac's name.
pub const MAX_LABEL_CHARS: usize = 40;
/// Characters kept of a share's `problem`.
pub const MAX_PROBLEM_CHARS: usize = 200;

// Calls. Here so both sides are built with the same numbers.

/// A result whose JSON is bigger than this goes in parts.
pub const SPLIT_RESULT_ABOVE_BYTES: usize = 256 * 1024;
/// The JSON text in one `part`.
pub const PART_BYTES: usize = 128 * 1024;
/// One call's result.
pub const MAX_RESULT_BYTES: usize = 32 * 1024 * 1024;
/// Unfinished results in parts, per link and for the whole server.
pub const MAX_PARTS_PER_LINK_BYTES: usize = 64 * 1024 * 1024;
pub const MAX_PARTS_BYTES: usize = 128 * 1024 * 1024;
/// One call's arguments.
pub const MAX_ARGUMENTS_BYTES: usize = 900 * 1024;
/// Calls running at once, per link and per shared server.
pub const MAX_CALLS_PER_LINK: usize = 8;
pub const MAX_CALLS_PER_SHARE: usize = 4;
/// How long a call waits for a free place before it is `busy`.
pub const CALL_SLOT_WAIT: Duration = Duration::from_secs(10);
/// How often the Mac says a call is still running.
pub const WORKING_EVERY: Duration = Duration::from_secs(10);
/// How long a tool of a shared server may take without an answer, unless its row says otherwise.
pub const DEFAULT_TIMEOUT_SECS: i64 = 60;

/// Why a link was closed: the WebSocket close code. Any other code means "try again".
pub mod close {
    /// Broke the protocol. The Mac stops.
    pub const PROTOCOL: u16 = 4400;
    /// Signed out, or the sign-in ran out. The Mac switches everything off for this server.
    pub const SIGNED_OUT: u16 = 4401;
    /// A newer link of the same Mac took over.
    pub const REPLACED: u16 = 4409;
    /// The person removed this Mac on the server. The Mac switches everything off for it.
    pub const REMOVED: u16 = 4410;
    /// The Mac's kwant is too old.
    pub const TOO_OLD: u16 = 4426;
    /// Something went wrong on the server; try again.
    pub const TRY_AGAIN: u16 = 1011;
}

/// Why the server didn't take a share (`shares_ok`, `refused`). The Mac switches it off.
pub mod refused {
    /// The person removed it on the server. Switching it on again makes a new `share_id`.
    pub const REMOVED: &str = "removed";
    /// Over [`super::MAX_SHARES`].
    pub const TOO_MANY: &str = "too_many";
    /// Over [`super::MAX_TOOLS_PER_SHARE`].
    pub const TOO_MANY_TOOLS: &str = "too_many_tools";
    /// Over [`super::MAX_TOOL_LIST_BYTES`].
    pub const TOOLS_TOO_BIG: &str = "tools_too_big";
    /// No usable `share_id` or `fingerprint`, or the same `share_id` twice.
    pub const INVALID: &str = "invalid";
    /// Its space doesn't exist here, is archived or was moved away.
    pub const SPACE: &str = "space";
}

/// `result.error.code`.
pub mod call_error {
    pub const NOT_SHARED: &str = "not_shared";
    pub const NOT_RUNNING: &str = "not_running";
    pub const TIMEOUT: &str = "timeout";
    pub const BUSY: &str = "busy";
    pub const TOO_LARGE: &str = "too_large";
    pub const CANCELLED: &str = "cancelled";
    pub const FAILED: &str = "failed";
}

/// Whether a shared server runs on the Mac.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", from = "String")]
pub enum ShareState {
    Ready,
    Starting,
    Failed,
}

impl From<String> for ShareState {
    /// A state this build doesn't know isn't one it can use.
    fn from(s: String) -> Self {
        match s.as_str() {
            "ready" => ShareState::Ready,
            "starting" => ShareState::Starting,
            _ => ShareState::Failed,
        }
    }
}

impl ShareState {
    pub fn as_str(self) -> &'static str {
        match self {
            ShareState::Ready => "ready",
            ShareState::Starting => "starting",
            ShareState::Failed => "failed",
        }
    }
}

/// One server the person switched on for this kwant server, in the Mac's `shares`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Share {
    /// A random id made when the person first shares it; the same across restarts.
    #[serde(default)]
    pub share_id: String,
    #[serde(default)]
    pub name: String,
    /// The space that gets it. Left out: the server's first one. Only read for a new share.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub space_id: Option<String>,
    pub state: ShareState,
    /// One plain sentence, without a command line or a program's output.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub problem: Option<String>,
    /// HMAC with a key that stays on the Mac: tells that the program changed, not what it is.
    #[serde(default)]
    pub fingerprint: String,
    #[serde(default)]
    pub server_info: Value,
    /// `tools/list` entries.
    #[serde(default)]
    pub tools: Vec<Value>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CallError {
    /// One of [`call_error`].
    pub code: String,
    #[serde(default)]
    pub message: String,
}

/// Mac to server.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum MacFrame {
    /// The first message, within [`HELLO_WAIT`].
    Hello {
        v: u32,
        device_id: String,
        #[serde(default)]
        label: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        app_version: Option<String>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        features: Vec<String>,
    },
    /// The whole list, at the start and after any change; what is missing is no longer shared.
    /// With `more`, further messages with the same `rev` carry the rest.
    Shares {
        rev: u64,
        shares: Vec<Share>,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        more: bool,
    },
    /// Every [`WORKING_EVERY`] for each running call.
    Working { id: String },
    /// `result` is the raw MCP `tools/call` result.
    Result {
        id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        result: Option<Value>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        error: Option<CallError>,
    },
    /// A piece of a big result's JSON text, in order.
    Part {
        id: String,
        seq: u32,
        #[serde(default)]
        last: bool,
        data: String,
    },
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpaceRef {
    pub id: String,
    pub name: String,
}

/// The numbers the Mac keeps to, in `welcome`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Limits {
    pub message_bytes: usize,
    pub shares: usize,
    pub tools_per_share: usize,
    pub tool_list_bytes: usize,
    pub result_bytes: usize,
    pub calls: usize,
    pub calls_per_share: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            message_bytes: MAX_MESSAGE_BYTES,
            shares: MAX_SHARES,
            tools_per_share: MAX_TOOLS_PER_SHARE,
            tool_list_bytes: MAX_TOOL_LIST_BYTES,
            result_bytes: MAX_RESULT_BYTES,
            calls: MAX_CALLS_PER_LINK,
            calls_per_share: MAX_CALLS_PER_SHARE,
        }
    }
}

/// What became of one entry of `shares`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShareAnswer {
    pub share_id: String,
    /// The server's own id and name for it; missing when it was refused.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub server_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub space_id: Option<String>,
    /// One of [`refused`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refused: Option<String>,
}

/// Server to Mac.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum ServerFrame {
    /// The answer to `hello`. `known` is false when the server holds nothing for this Mac under
    /// this sign-in: a Mac that was linked before was signed out or removed while it was away, and
    /// switches everything off.
    Welcome {
        v: u32,
        link_id: String,
        server_version: String,
        known: bool,
        spaces: Vec<SpaceRef>,
        limits: Limits,
        #[serde(default)]
        features: Vec<String>,
    },
    SharesOk { rev: u64, shares: Vec<ShareAnswer> },
    /// Run this tool. Never sent for a share that isn't acknowledged.
    Call {
        id: String,
        share_id: String,
        tool: String,
        arguments: Value,
        timeout_secs: i64,
        /// The bot's display name.
        bot: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        avatar: Option<String>,
    },
    /// Removed on the server: switch it off on the Mac too.
    Unshare { share_id: String },
    /// Stop waiting for this call.
    Cancel { id: String, reason: String },
    #[serde(other)]
    Unknown,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn mac(v: Value) -> Result<MacFrame, serde_json::Error> {
        serde_json::from_str(&v.to_string())
    }

    #[test]
    fn a_newer_macs_types_and_fields_are_ignored_and_a_broken_message_is_not() {
        assert_eq!(mac(json!({"t": "dance", "steps": 3})).unwrap(), MacFrame::Unknown);
        let hello = mac(json!({"t": "hello", "v": 1, "device_id": "d1", "label": "Mac", "colour": "grey"})).unwrap();
        assert!(matches!(hello, MacFrame::Hello { v: 1, ref device_id, .. } if device_id == "d1"));
        assert!(mac(json!({"v": 1, "device_id": "d1"})).is_err(), "no type");
        assert!(mac(json!({"t": "hello", "device_id": "d1"})).is_err(), "no version");
        assert!(mac(json!({"t": "shares", "rev": 1, "shares": "all"})).is_err(), "the wrong shape");
    }

    #[test]
    fn a_share_is_read_with_only_what_it_must_say() {
        let frame = mac(json!({"t": "shares", "rev": 1, "shares": [{"share_id": "s", "state": "warming_up"}]})).unwrap();
        let MacFrame::Shares { shares, more, .. } = frame else { panic!("{frame:?}") };
        assert!(!more);
        assert_eq!(shares[0].state, ShareState::Failed, "a state this build doesn't know isn't usable");
        assert_eq!(shares[0].fingerprint, "");
    }

    #[test]
    fn the_server_frames_read_back() {
        for frame in [
            ServerFrame::Unshare { share_id: "s".into() },
            ServerFrame::Cancel { id: "c".into(), reason: "stopped".into() },
            ServerFrame::SharesOk {
                rev: 4,
                shares: vec![ShareAnswer {
                    share_id: "s".into(),
                    server_id: None,
                    name: None,
                    space_id: None,
                    refused: Some(refused::REMOVED.into()),
                }],
            },
        ] {
            let text = serde_json::to_string(&frame).unwrap();
            assert_eq!(serde_json::from_str::<ServerFrame>(&text).unwrap(), frame, "{text}");
        }
        assert_eq!(serde_json::from_str::<ServerFrame>(r#"{"t":"later"}"#).unwrap(), ServerFrame::Unknown);
    }
}
