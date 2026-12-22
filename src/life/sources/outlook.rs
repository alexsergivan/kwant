//! Red proof for G1l (never merge): the names the Outlook tests use, with nothing behind them.

use crate::life::ics::Event;
use chrono::{DateTime, Utc};
use serde_json::Value;

pub const CALENDAR_VIEW: &str = "OUTLOOK_GET_CALENDAR_VIEW";
pub const MAIL_LIST: &str = "OUTLOOK_LIST_MESSAGES";
pub const MAIL_MESSAGE: &str = "OUTLOOK_GET_MESSAGE";
pub const TRUSTED: &[String] = &[];

pub fn message_bytes(_data: &Value) -> Option<Vec<u8>> {
    None
}

pub fn outlook_event(_v: &Value, _person_tz: &str, _from: DateTime<Utc>, _to: DateTime<Utc>) -> Option<Event> {
    None
}
