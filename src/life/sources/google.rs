//! G1f's API shell (red proof only, not for merge): Gmail and Google Calendar through Life's
//! own Composio are not read yet, so `life_composio_google_test` fails on what G1f brings.

use serde_json::Value;

pub const CALENDAR_LIST: &str = "GOOGLECALENDAR_EVENTS_LIST";
pub const GMAIL_LIST: &str = "GMAIL_FETCH_EMAILS";
pub const GMAIL_MESSAGE: &str = "GMAIL_FETCH_MESSAGE_BY_MESSAGE_ID";
pub const GMAIL_MAX_RESULTS: usize = 50;

/// One address a reply could go to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReplyAddr {
    pub addr: String,
    pub via: String,
    pub new_to_you: bool,
}

/// Shell: nothing is rebuilt yet.
pub fn rebuild_rfc822(_data: &Value) -> Option<Vec<u8>> {
    None
}

/// Shell: no reply addresses yet.
pub fn reply_addrs(_raw: &[u8]) -> Vec<ReplyAddr> {
    Vec::new()
}
