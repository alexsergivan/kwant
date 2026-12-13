//! RED PROOF STUB (never merges): the sidebar-count DB calls exist so the tests compile, but
//! there is no read marker: nothing is ever unread and reading changes nothing.

use super::{Database, DbError};
use std::collections::HashMap;

impl Database {
    pub async fn channel_unread_counts(&self, _space: &super::spaces::SpaceId) -> Result<HashMap<String, i64>, DbError> {
        Ok(HashMap::new())
    }

    pub async fn channel_unread(&self, _channel_id: &str) -> Result<i64, DbError> {
        Ok(0)
    }

    pub async fn mark_channel_read(&self, _channel_id: &str, _upto: Option<&str>) -> Result<bool, DbError> {
        Ok(true)
    }
}
