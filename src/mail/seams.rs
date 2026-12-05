//! Test seams (only in a build with the `test-seams` feature): a test adds a hosted provider to
//! the provider list and says how to open it, so the whole server path runs against a fake
//! "assigning" provider (addresses chosen by the service, a token, no IMAP or SMTP). A release
//! build has none of this: [`super::open`] refuses every hosted provider there.

use super::config::{MailConfig, ProviderInfo};
use super::MailProvider;
use std::sync::{Arc, Mutex};

/// Builds the provider for a saved mailbox and its secret (the token).
pub type Opener = Arc<dyn Fn(&MailConfig, &str) -> Arc<dyn MailProvider> + Send + Sync>;

static ADDED: Mutex<Vec<(&'static ProviderInfo, Opener)>> = Mutex::new(Vec::new());

/// Adds `info` to the provider list (replacing one with the same id) and opens it with `opener`.
/// The entry lives for the test process.
pub fn add_provider(info: ProviderInfo, opener: Opener) {
    let info: &'static ProviderInfo = Box::leak(Box::new(info));
    let mut added = ADDED.lock().unwrap_or_else(|e| e.into_inner());
    added.retain(|(p, _)| p.id != info.id);
    added.push((info, opener));
}

pub(super) fn provider(id: &str) -> Option<&'static ProviderInfo> {
    let added = ADDED.lock().unwrap_or_else(|e| e.into_inner());
    added.iter().find(|(p, _)| p.id == id).map(|(p, _)| *p)
}

pub(super) fn open(cfg: &MailConfig, secret: &str) -> Option<Arc<dyn MailProvider>> {
    let opener = {
        let added = ADDED.lock().unwrap_or_else(|e| e.into_inner());
        added.iter().find(|(p, _)| p.id == cfg.provider).map(|(_, o)| o.clone())?
    };
    Some(opener(cfg, secret))
}
