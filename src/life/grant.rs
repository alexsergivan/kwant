//! "My bots may use it too" (kwant Life onboarding spec §7, slice G1i). Life reads through its
//! own Composio project, which the bots can't reach. The grant connects the same app for the
//! bots on the bots' **own** Composio connector, with the bots' key and the bots' Composio user:
//! Life's key is never copied or used here, and a bots' key that is Life's is refused.
//!
//! - On: no bots' Composio → [`GrantError::BotsNeedComposio`]. The bots' user already has the app
//!   → recorded as theirs (`created_by_life = 0`), nothing else. Else the bots' sign-in link; the
//!   person signs in and confirms (`done`) → the bots' account is recorded as Life's
//!   (`created_by_life = 1`), but only when it is the account a link Life handed out opened: one
//!   the person made meanwhile, or the bots had, is theirs. That the link was handed out is
//!   forgotten only once its account is saved, and any `on` in between counts, with `done` or
//!   without.
//! - Off: an account Life made is removed only after Composio says it is still the bots' user's,
//!   for this app; any mismatch (or no such account) forgets the row and touches nothing on
//!   Composio. An account the bots had before is never removed. An account Life made whose id it
//!   never learned (Composio Connect has no user to look it up by) is left too, and the person is
//!   told it is still there. A sign-in Life opened that is still unfinished is cancelled.
//! - The grant is on only once its row is saved. While the bots' sign-in isn't finished it is
//!   [`Turned::waiting`], never on.
//! - Not offered on kwant Cloud (hosted).

use crate::db::spaces::SpaceId;
use crate::life::key_guard::{refuse_life_key, KeyClash};
use crate::life::sources::{app_name, Kind};
use crate::mcp::composio::{ComposioError, SignInLink};
use crate::server::connections::{bots_composio, BotsComposio};
use crate::server::AppState;
use chrono::Utc;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

/// The bots have no Composio connector of their own (409 `bots_need_composio`).
pub const NEED_COMPOSIO: &str =
    "Your bots need their own Composio first. Add it in Plugins & MCPs with a key from a **different** Composio project.";
/// Off found an account that isn't (or is no longer) the one Life made for the bots.
pub const UNMATCHED: &str = "I couldn't match that connection; check Plugins & MCPs";

/// How long a sign-in link Life handed out may be confirmed with `done`.
const PENDING_FOR: Duration = Duration::from_secs(30 * 60);

#[derive(Debug)]
pub enum GrantError {
    /// kwant Cloud: the grant isn't offered.
    NotOffered,
    NotFound,
    /// Not a Composio source: nothing to give the bots.
    NotComposio,
    BotsNeedComposio,
    /// The bots' connector carries Life's key.
    Clash(KeyClash),
    /// The bots' Composio doesn't say which Composio user its apps belong to.
    NoUser,
    /// `done` with no sign-in link waiting (it ran out, or kwant restarted) and no account.
    NotSignedIn,
    Composio(ComposioError),
    Db,
}

impl From<crate::db::DbError> for GrantError {
    fn from(e: crate::db::DbError) -> Self {
        tracing::warn!("life grant: {e}");
        Self::Db
    }
}

impl From<ComposioError> for GrantError {
    fn from(e: ComposioError) -> Self {
        Self::Composio(e)
    }
}

/// What turning the grant on or off did.
#[derive(Debug, Default, PartialEq)]
pub struct Turned {
    /// The grant is confirmed and its row saved.
    pub on: bool,
    /// Not on yet: the bots' sign-in isn't finished. Nothing is saved.
    pub waiting: bool,
    /// The bots' sign-in link to open, when this answer made one.
    pub url: Option<String>,
    /// Whether the account the bots use was made by Life (on only).
    pub created_by_life: Option<bool>,
    /// A sentence for the person.
    pub message: Option<String>,
}

impl Turned {
    /// `on`, `waiting` or `off`, for the screen.
    pub fn state(&self) -> &'static str {
        match (self.on, self.waiting) {
            (true, _) => "on",
            (false, true) => "waiting",
            (false, false) => "off",
        }
    }

    fn waiting(toolkit: &str, url: Option<String>) -> Self {
        let message = format!("Finish signing in to {} for your bots. It's off until then.", app_name(toolkit));
        Self { waiting: true, url, message: Some(message), ..Self::default() }
    }
}

/// The sign-ins Life opened for one source and that aren't recorded as a grant yet.
struct Pending {
    /// When the last link was handed out.
    at: Instant,
    /// The bots' accounts Composio opened for the links (none on Composio Connect).
    accounts: Vec<String>,
}

/// Links Life handed out, per Composio client (tests make their own), space and source.
fn pending() -> &'static Mutex<HashMap<String, Pending>> {
    static PENDING: OnceLock<Mutex<HashMap<String, Pending>>> = OnceLock::new();
    PENDING.get_or_init(Default::default)
}

fn pending_key(state: &AppState, space: &SpaceId, source: &str) -> String {
    format!("{:p}:{}:{source}", Arc::as_ptr(&state.composio_api), space.as_str())
}

fn mark_pending(state: &AppState, space: &SpaceId, source: &str, account: Option<String>) {
    let mut p = pending().lock().unwrap_or_else(|e| e.into_inner());
    p.retain(|_, open| open.at.elapsed() < PENDING_FOR);
    let open = p.entry(pending_key(state, space, source)).or_insert_with(|| Pending { at: Instant::now(), accounts: Vec::new() });
    open.at = Instant::now();
    open.accounts.extend(account);
}

fn clear_pending(state: &AppState, space: &SpaceId, source: &str) {
    pending().lock().unwrap_or_else(|e| e.into_inner()).remove(&pending_key(state, space, source));
}

/// The bots' accounts of the links Life handed out that can still be confirmed (they stay
/// pending), or `None` when no link is open. Empty when Composio named no account for them.
fn pending_accounts(state: &AppState, space: &SpaceId, source: &str) -> Option<Vec<String>> {
    let p = pending().lock().unwrap_or_else(|e| e.into_inner());
    p.get(&pending_key(state, space, source)).filter(|open| open.at.elapsed() < PENDING_FOR).map(|open| open.accounts.clone())
}

/// The grant is offered for this kwant and source kind.
pub fn offered(state: &AppState, kind: &str) -> bool {
    !state.config.hosted && toolkit_of(kind).is_some()
}

fn toolkit_of(kind: &str) -> Option<&'static str> {
    Kind::parse(kind).filter(|k| k.is_composio()).and_then(crate::life::composio::toolkit)
}

/// The source's app, or why there is nothing to grant.
async fn source_toolkit(state: &AppState, space: &SpaceId, source: &str) -> Result<&'static str, GrantError> {
    if state.config.hosted {
        return Err(GrantError::NotOffered);
    }
    let row = state.db.life_source(space.as_str(), source).await?.ok_or(GrantError::NotFound)?;
    toolkit_of(&row.kind).ok_or(GrantError::NotComposio)
}

/// The bots' own Composio, checked: it exists and isn't Life's key.
async fn bots(state: &AppState, space: &SpaceId) -> Result<BotsComposio, GrantError> {
    let bots = bots_composio(state, space).await.ok_or(GrantError::BotsNeedComposio)?;
    refuse_life_key(state, &bots.key).await.map_err(GrantError::Clash)?;
    Ok(bots)
}

/// Whether the bots' Composio has a working account for `toolkit`.
async fn bots_have(state: &AppState, bots: &BotsComposio, toolkit: &str) -> Result<bool, GrantError> {
    if bots.connect {
        return Ok(state.composio_api.connect_active(&bots.key, &[toolkit]).await?.contains(toolkit));
    }
    let user = bots.user.as_deref().ok_or(GrantError::NoUser)?;
    Ok(state.composio_api.is_connected(&bots.key, user, toolkit).await?)
}

/// Turns the grant on (`done`: the person finished the bots' sign-in, or the screen asks whether
/// they have).
pub async fn turn_on(state: &AppState, space: &SpaceId, source: &str, done: bool) -> Result<Turned, GrantError> {
    let toolkit = source_toolkit(state, space, source).await?;
    let bots = bots(state, space).await?;
    if let Some(g) = state.db.life_grant(space.as_str(), source).await? {
        return Ok(Turned { on: true, created_by_life: Some(g.created_by_life), ..Turned::default() });
    }
    let have = bots_have(state, &bots, toolkit).await?;
    if have {
        // Only looked at here: if Composio or the save fails below, the next try must still know
        // Life made it
        let (made_by_life, account) = match (pending_accounts(state, space, source), &bots.user) {
            // No link of Life's: the bots had it already
            (None, _) => (false, None),
            // Life's only if it is an account Life's link opened, whether or not this is a `done`.
            // Any other one the person made themselves while the link was open
            (Some(opened), Some(user)) if !opened.is_empty() => {
                let working = state.composio_api.active_account_ids(&bots.key, user, toolkit).await?;
                let lifes = opened.into_iter().find(|id| working.contains(id));
                (lifes.is_some(), lifes)
            }
            // Composio named no account for the link (Composio Connect): Life's as far as kwant
            // can tell, and with no id it is never removed, only named
            (Some(_), _) => (true, None),
        };
        if !state.db.life_grant_set(space.as_str(), source, toolkit, account.as_deref(), made_by_life, Utc::now()).await? {
            return Err(GrantError::NotFound);
        }
        if made_by_life {
            // Else Life's link may still be open: turning this off or Forget cancels it
            clear_pending(state, space, source);
        }
        // What is saved: a second answer at the same time may have recorded it as Life's
        let saved = state.db.life_grant(space.as_str(), source).await?.map_or(made_by_life, |g| g.created_by_life);
        return Ok(Turned { on: true, created_by_life: Some(saved), ..Turned::default() });
    }
    if done {
        // The link that is open still works, so no second one is made
        return if pending_accounts(state, space, source).is_some() { Ok(Turned::waiting(toolkit, None)) } else { Err(GrantError::NotSignedIn) };
    }
    let link = if bots.connect {
        SignInLink { url: state.composio_api.connect_add_link(&bots.key, toolkit).await?, account_id: None }
    } else if let Some(session) = &bots.session_id {
        state.composio_api.open_session_link(&bots.key, session, toolkit).await?
    } else {
        let user = bots.user.as_deref().ok_or(GrantError::NoUser)?;
        state.composio_api.open_connect_link(&bots.key, user, toolkit).await?
    };
    mark_pending(state, space, source, link.account_id);
    Ok(Turned::waiting(toolkit, Some(link.url)))
}

/// What happened to the bots' account Life made.
enum TakenBack {
    /// Removed on Composio.
    Removed,
    /// Not the account Life made (or gone): nothing on Composio was touched.
    Unmatched,
    /// The bots' Composio it was made on isn't connected any more, so kwant can't look: it may
    /// still be there.
    CouldNotLook,
}

/// Removes the bots' account Life made, after Composio says it is still the bots' user's, for
/// `toolkit`. Never with Life's key.
async fn take_back(state: &AppState, space: &SpaceId, toolkit: &str, account: Option<&str>) -> Result<TakenBack, GrantError> {
    let bots = match bots(state, space).await {
        Ok(b) => b,
        // The bots' Composio is gone: there is nothing kwant may look or remove with
        Err(GrantError::BotsNeedComposio) => return Ok(TakenBack::CouldNotLook),
        Err(e) => return Err(e),
    };
    let Some(account) = account else { return Ok(TakenBack::Unmatched) };
    // Changed to one that names no user (Composio Connect): not the one it was made on
    let Some(user) = bots.user.as_deref() else { return Ok(TakenBack::CouldNotLook) };
    match state.composio_api.connected_account(&bots.key, account).await? {
        Some((owner, app)) if owner == user && app == toolkit => {
            state.composio_api.delete_connected_account_id(&bots.key, account).await?;
            Ok(TakenBack::Removed)
        }
        _ => Ok(TakenBack::Unmatched),
    }
}

/// Cancels the sign-ins Life opened for the bots that aren't recorded yet: the accounts Composio
/// opened for them go, checked like any other ([`take_back`]). Whether kwant could look at each;
/// if not, or on a failure, they stay pending, so it can be tried again. Composio Connect gives no
/// account to cancel by, so there the link stays.
async fn cancel_pending(state: &AppState, space: &SpaceId, source: &str, toolkit: &str) -> Result<bool, GrantError> {
    let accounts = pending_accounts(state, space, source).unwrap_or_default();
    if accounts.is_empty() {
        return Ok(true);
    }
    for account in &accounts {
        if let TakenBack::CouldNotLook = take_back(state, space, toolkit, Some(account.as_str())).await? {
            return Ok(false);
        }
    }
    clear_pending(state, space, source);
    Ok(true)
}

/// Turns the grant off. A Composio or key failure keeps the row, so the person can try again.
pub async fn turn_off(state: &AppState, space: &SpaceId, source: &str) -> Result<Turned, GrantError> {
    let toolkit = source_toolkit(state, space, source).await?;
    let Some(grant) = state.db.life_grant(space.as_str(), source).await? else {
        // Unticked while the sign-in is still open: finishing it must not give the bots the app
        cancel_pending(state, space, source, toolkit).await?;
        return Ok(Turned::default());
    };
    if !grant.created_by_life {
        // The bots use another account than the one Life's link opened: that sign-in goes, theirs
        // stays
        cancel_pending(state, space, source, toolkit).await?;
        state.db.life_grant_delete(space.as_str(), source).await?;
        let message = format!("Your bots still have {} from before; remove it in Plugins & MCPs.", app_name(toolkit));
        return Ok(Turned { message: Some(message), ..Turned::default() });
    }
    if grant.bots_account_id.is_none() {
        // Life made it but never learned its id (Composio Connect has no user to look it up by):
        // nothing on Composio is touched, and the person is told it is still there
        state.db.life_grant_delete(space.as_str(), source).await?;
        return Ok(Turned { message: Some(no_id(toolkit)), ..Turned::default() });
    }
    let taken = take_back(state, space, &grant.toolkit, grant.bots_account_id.as_deref()).await?;
    state.db.life_grant_delete(space.as_str(), source).await?;
    Ok(Turned { message: (!matches!(taken, TakenBack::Removed)).then(|| UNMATCHED.to_string()), ..Turned::default() })
}

/// Off for an account Life made without learning its id: it stays on the bots' Composio.
fn no_id(toolkit: &str) -> String {
    format!("Your bots still have the {} Life connected for them; I can't remove it from here. Remove it in Plugins & MCPs.", app_name(toolkit))
}

/// A source is being removed (§8.3): takes back the bots' account Life made for it, or cancels the
/// bots' sign-in that is still open. The caller deletes the row with the source. Whether nothing
/// Life made is left on the bots' Composio.
pub async fn source_removed(state: &AppState, space: &SpaceId, source: &str) -> bool {
    let grant = match state.db.life_grant(space.as_str(), source).await {
        // Life made it but has no id to remove it by: it is left on the bots' Composio
        Ok(Some(g)) if g.created_by_life && g.bots_account_id.is_none() => return false,
        Ok(Some(g)) if g.created_by_life => g,
        // The bots' own account stays; a sign-in Life opened may still be there beside it
        Ok(_) => return pending_removed(state, space, source).await,
        Err(e) => {
            tracing::warn!("life grant: {e}");
            return false;
        }
    };
    match take_back(state, space, &grant.toolkit, grant.bots_account_id.as_deref()).await {
        Ok(TakenBack::Removed | TakenBack::Unmatched) => true,
        Ok(TakenBack::CouldNotLook) => {
            tracing::warn!("life grant: the bots' {} account stays, their Composio isn't connected any more", grant.toolkit);
            false
        }
        Err(e) => {
            tracing::warn!("life grant: couldn't take back the bots' {} account ({})", grant.toolkit, grant_error_word(&e));
            false
        }
    }
}

/// [`source_removed`] for a source with no account of Life's saved. Whether no sign-in is left
/// open.
async fn pending_removed(state: &AppState, space: &SpaceId, source: &str) -> bool {
    let cancelled = match source_toolkit(state, space, source).await {
        Ok(toolkit) => cancel_pending(state, space, source, toolkit).await,
        // Nothing was ever offered for it, so no sign-in is open
        Err(GrantError::NotOffered | GrantError::NotFound | GrantError::NotComposio) => return true,
        Err(e) => Err(e),
    };
    match cancelled {
        Ok(looked) => looked,
        Err(e) => {
            tracing::warn!("life grant: couldn't cancel the bots' open sign-in ({})", grant_error_word(&e));
            false
        }
    }
}

fn grant_error_word(e: &GrantError) -> &'static str {
    match e {
        GrantError::Composio(c) if c.is_key() => "key refused",
        GrantError::Composio(_) => "not reached",
        GrantError::Clash(_) => "the bots' key is Life's",
        _ => "kwant error",
    }
}
