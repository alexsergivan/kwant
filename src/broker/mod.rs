use crate::mcp::builtin_tools::{ANY_FILE, WRITE_TOOLS};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Arc;
use tokio::sync::{oneshot, Mutex};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub enum ApprovalDecision {
    AllowOnce,
    AlwaysAllowSession,
    Deny,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ApprovalRequest {
    pub id: String,
    pub kwant_id: String,
    pub tool_name: String,
    pub details: Value,
}

#[derive(Clone, Debug, Default)]
pub struct PermissionBroker {
    pending: Arc<Mutex<HashMap<String, oneshot::Sender<ApprovalDecision>>>>,
    /// (kwant_id, conversation, tool_name) the user chose "always allow" for: that bot may use
    /// that tool again in that one conversation. The fast path: each one is also written to the
    /// `always_allowed` table once a database is attached, and loaded from it after a restart.
    always_allowed: Arc<Mutex<HashSet<(String, String, String)>>>,
    /// lighter-approvals: (kwant_id, kind, value) the person chose a bot-wide "Always allow" for
    /// (see `mcp::risk_key`), written through to `always_allowed_risks`.
    bot_wide: Arc<Mutex<HashSet<(String, String, String)>>>,
    /// Where "always allow" answers are kept across restarts (see [`attach_store`](Self::attach_store)).
    /// None: they last until kwnt restarts (a broker made on its own, in tests).
    store: Arc<std::sync::OnceLock<crate::db::Database>>,
    /// The stored answers were read into `always_allowed` (once per broker).
    loaded: Arc<tokio::sync::OnceCell<()>>,
    /// Calls the person allowed after their turn had stopped waiting: the resumed turn's same
    /// call runs once without a new card, until the grant lapses.
    grants: Arc<Mutex<Vec<Grant>>>,
    /// 27b: what the person declined, per bot and conversation, until they write there again.
    /// In memory only.
    pub declined: crate::mcp::declined::Declines,
    /// 29o: the person's reason on a Deny, by ticket, from [`resolve_with_reason`](Self::resolve_with_reason)
    /// until the waiting call takes it. At most [`DENY_REASONS_KEPT`]: a call whose turn ended
    /// in the same instant never takes its own, and the oldest goes first.
    deny_reasons: Arc<std::sync::Mutex<VecDeque<(String, String)>>>,
}

/// 29o: how many untaken Deny reasons the broker keeps at most.
pub const DENY_REASONS_KEPT: usize = 32;

/// How long a late Allow waits for the resumed turn to make its call again.
pub const GRANT_TTL: std::time::Duration = std::time::Duration::from_secs(30 * 60);

#[derive(Debug, Clone)]
struct Grant {
    kwant_id: String,
    /// The chat the card belonged to (thread, else channel or direct chat): the grant only
    /// works there, not in another conversation of the same bot.
    conversation: String,
    tool_name: String,
    arguments: Value,
    until: std::time::Instant,
}

/// Arguments compared for a grant: claude's free-text `description` of a Bash call may change
/// between attempts, what runs may not.
fn grant_arguments(arguments: &Value) -> Value {
    let mut a = arguments.clone();
    if let Some(map) = a.as_object_mut() {
        map.remove("description");
    }
    a
}

impl PermissionBroker {
    pub fn new() -> Self {
        Self {
            pending: Arc::new(Mutex::new(HashMap::new())),
            always_allowed: Arc::new(Mutex::new(HashSet::new())),
            bot_wide: Default::default(),
            grants: Default::default(),
            declined: Default::default(),
            deny_reasons: Default::default(),
            store: Default::default(),
            loaded: Default::default(),
        }
    }

    /// Keeps "always allow" answers in `db` from now on, and reads the ones stored there before
    /// the first lookup. The first database attached wins. [`AppState::new`](crate::server::AppState::new)
    /// attaches its own.
    pub fn attach_store(&self, db: crate::db::Database) {
        let _ = self.store.set(db);
    }

    /// Reads the stored "always allow" answers into memory, once; how many were read (0 on the
    /// later calls). kwnt calls it at startup; every lookup and change makes sure of it first.
    pub async fn load_saved(&self) -> usize {
        let mut read = 0;
        self.loaded
            .get_or_init(|| async {
                let Some(db) = self.store.get() else { return };
                match db.all_always_allowed().await {
                    Ok(rows) => {
                        read = rows.len();
                        self.always_allowed.lock().await.extend(rows);
                    }
                    // The answers in memory still hold for this run; a later start tries again
                    Err(e) => tracing::warn!(error = %e, "could not read the stored \"always allow\" answers"),
                }
                match db.all_bot_wide_allowed().await {
                    Ok(rows) => {
                        read += rows.len();
                        self.bot_wide.lock().await.extend(rows);
                    }
                    Err(e) => tracing::warn!(error = %e, "could not read the stored bot-wide \"always allow\" answers"),
                }
            })
            .await;
        read
    }

    /// Lets one later call of `tool_name` with these `arguments` by this kwant, in this
    /// `conversation`, run without a card (a late Allow). Lapses after [`GRANT_TTL`], or when
    /// [`drop_grant`](Self::drop_grant) is called because the resumed turn ended without it.
    pub async fn grant_once(&self, kwant_id: &str, conversation: &str, tool_name: &str, arguments: &Value) {
        let mut grants = self.grants.lock().await;
        grants.retain(|g| g.until > std::time::Instant::now());
        grants.push(Grant {
            kwant_id: kwant_id.to_string(),
            conversation: conversation.to_string(),
            tool_name: tool_name.to_string(),
            arguments: grant_arguments(arguments),
            until: std::time::Instant::now() + GRANT_TTL,
        });
    }

    /// Uses up a matching [`grant_once`](Self::grant_once); false when there is none.
    pub async fn take_grant(&self, kwant_id: &str, conversation: &str, tool_name: &str, arguments: &Value) -> bool {
        let mut grants = self.grants.lock().await;
        let now = std::time::Instant::now();
        grants.retain(|g| g.until > now);
        match Self::find_grant(&grants, kwant_id, conversation, tool_name, arguments) {
            Some(i) => {
                grants.remove(i);
                true
            }
            None => false,
        }
    }

    /// Forgets a [`grant_once`](Self::grant_once) the resumed turn didn't use, so the same call
    /// later asks again. True when there was one.
    pub async fn drop_grant(&self, kwant_id: &str, conversation: &str, tool_name: &str, arguments: &Value) -> bool {
        let mut grants = self.grants.lock().await;
        match Self::find_grant(&grants, kwant_id, conversation, tool_name, arguments) {
            Some(i) => {
                grants.remove(i);
                true
            }
            None => false,
        }
    }

    fn find_grant(grants: &[Grant], kwant_id: &str, conversation: &str, tool_name: &str, arguments: &Value) -> Option<usize> {
        let wanted = grant_arguments(arguments);
        grants.iter().position(|g| {
            g.kwant_id == kwant_id && g.conversation == conversation && g.tool_name == tool_name && g.arguments == wanted
        })
    }

    /// Registers a pending approval ticket and returns a receiver waiting for user choice.
    pub async fn request_approval(&self, request: ApprovalRequest) -> oneshot::Receiver<ApprovalDecision> {
        let (tx, rx) = oneshot::channel();
        let mut map = self.pending.lock().await;
        map.insert(request.id, tx);
        rx
    }

    /// Checks if a ticket is currently pending user resolution.
    pub async fn is_pending(&self, ticket_id: &str) -> bool {
        let map = self.pending.lock().await;
        map.contains_key(ticket_id)
    }

    /// Tickets still waiting for the user. A stored ticket not in here (kwnt restarted, the
    /// turn ended) can no longer be answered.
    pub async fn pending_ids(&self) -> Vec<String> {
        self.pending.lock().await.keys().cloned().collect()
    }

    /// Resolves an approval ticket by sending the user's decision to the waiting oneshot channel.
    pub async fn resolve(&self, ticket_id: &str, decision: ApprovalDecision) -> bool {
        self.resolve_with_reason(ticket_id, decision, None).await
    }

    /// [`resolve`](Self::resolve), with the reason the person gave for a Deny (29o): kept for
    /// the waiting call ([`take_deny_reason`](Self::take_deny_reason)) before it hears the
    /// decision. Ignored for an Allow, and dropped when no call waits (a late answer).
    pub async fn resolve_with_reason(&self, ticket_id: &str, decision: ApprovalDecision, reason: Option<String>) -> bool {
        let mut map = self.pending.lock().await;
        let Some(sender) = map.remove(ticket_id) else {
            return false;
        };
        let reason = reason.filter(|_| decision == ApprovalDecision::Deny);
        if let Some(why) = reason.clone() {
            self.keep_deny_reason(ticket_id, why);
        }
        let sent = sender.send(decision).is_ok();
        if !sent && reason.is_some() {
            self.take_deny_reason(ticket_id);
        }
        sent
    }

    fn keep_deny_reason(&self, ticket_id: &str, reason: String) {
        if let Ok(mut kept) = self.deny_reasons.lock() {
            kept.retain(|(t, _)| t != ticket_id);
            while kept.len() >= DENY_REASONS_KEPT {
                kept.pop_front();
            }
            kept.push_back((ticket_id.to_string(), reason));
        }
    }

    /// 29o: the reason the person gave when they denied `ticket_id`, once; `None` for a plain Deny.
    pub fn take_deny_reason(&self, ticket_id: &str) -> Option<String> {
        let mut kept = self.deny_reasons.lock().ok()?;
        let i = kept.iter().position(|(t, _)| t == ticket_id)?;
        kept.remove(i).map(|(_, why)| why)
    }

    /// 29o: how many Deny reasons wait for a call to take them.
    pub fn deny_reasons_held(&self) -> usize {
        self.deny_reasons.lock().map(|k| k.len()).unwrap_or(0)
    }

    /// Drops a pending ticket without a decision; its waiter sees the channel close.
    pub async fn cancel(&self, ticket_id: &str) -> bool {
        self.pending.lock().await.remove(ticket_id).is_some()
    }

    /// Remembers an "always allow" answer for this kwant and tool in one conversation (a thread,
    /// else the channel or direct chat), also after kwnt restarts. Another conversation with the
    /// same bot asks again. If it can't be stored it still holds until kwnt restarts.
    pub async fn allow_for_session(&self, kwant_id: &str, conversation: &str, tool_name: &str) {
        self.load_saved().await;
        // One file tool's answer has nothing to add to "any file"
        if WRITE_TOOLS.contains(&tool_name) && self.is_allowed_for_session(kwant_id, conversation, ANY_FILE).await {
            return;
        }
        if let Some(db) = self.store.get() {
            if let Err(e) = db.save_always_allowed(kwant_id, conversation, tool_name).await {
                tracing::warn!(kwant = %kwant_id, tool = %tool_name, error = %e, "could not store an \"always allow\": it lasts until kwnt restarts");
            }
        }
        self.always_allowed.lock().await.insert((
            kwant_id.to_string(),
            conversation.to_string(),
            tool_name.to_string(),
        ));
    }

    /// Remembers "Always allow any file" for this kwant in one conversation: one answer for every
    /// tool that writes files ([`ANY_FILE`]). The ones given for single file tools there go into it.
    pub async fn allow_any_file(&self, kwant_id: &str, conversation: &str) {
        self.load_saved().await;
        if let Some(db) = self.store.get() {
            if let Err(e) = db.save_always_allowed_for(kwant_id, conversation, ANY_FILE, WRITE_TOOLS).await {
                tracing::warn!(kwant = %kwant_id, error = %e, "could not store an \"always allow\" for files: it lasts until kwnt restarts");
            }
        }
        let mut set = self.always_allowed.lock().await;
        set.insert((kwant_id.to_string(), conversation.to_string(), ANY_FILE.to_string()));
        set.retain(|(k, c, t)| !(k == kwant_id && c == conversation && WRITE_TOOLS.contains(&t.as_str())));
    }

    /// Whether an earlier answer in this conversation covers one of claude's own tools: the tool's
    /// own, or "any file" for a tool that writes files.
    pub async fn is_builtin_allowed(&self, kwant_id: &str, conversation: &str, tool: &str) -> bool {
        self.is_allowed_for_session(kwant_id, conversation, tool).await
            || (WRITE_TOOLS.contains(&tool) && self.is_allowed_for_session(kwant_id, conversation, ANY_FILE).await)
    }

    /// The person takes back one "always allow": the next call asks again. True when it was
    /// there, in memory or stored. "Any file" goes with an answer for a single file tool, and the
    /// other way round: whichever is taken back, that tool asks again.
    pub async fn revoke(&self, kwant_id: &str, conversation: &str, tool_name: &str) -> Result<bool, crate::db::DbError> {
        self.load_saved().await;
        let mut names = vec![tool_name];
        if tool_name == ANY_FILE {
            names.extend(WRITE_TOOLS);
        } else if WRITE_TOOLS.contains(&tool_name) {
            names.push(ANY_FILE);
        }
        // Memory first: it stops working at once, even if the stored row can't be removed
        let mut found = false;
        {
            let mut set = self.always_allowed.lock().await;
            for name in &names {
                found |= set.remove(&(kwant_id.to_string(), conversation.to_string(), name.to_string()));
            }
        }
        if let Some(db) = self.store.get() {
            for name in &names {
                found |= db.delete_always_allowed(kwant_id, conversation, name).await?;
            }
        }
        Ok(found)
    }

    /// lighter-approvals: remembers a bot-wide "Always allow" for what a card said was risky:
    /// every chat of this bot, also after kwnt restarts.
    pub async fn allow_bot_wide(&self, kwant_id: &str, key: &crate::mcp::risk_key::RiskKey, tool_name: &str) {
        self.load_saved().await;
        if let Some(db) = self.store.get() {
            if let Err(e) = db.save_bot_wide_allowed(kwant_id, key.kind, &key.target, tool_name).await {
                tracing::warn!(kwant = %kwant_id, kind = key.kind, error = %e, "could not store a bot-wide \"always allow\": it lasts until kwnt restarts");
            }
        }
        self.bot_wide.lock().await.insert((kwant_id.to_string(), key.kind.to_string(), key.target.clone()));
    }

    pub async fn is_allowed_bot_wide(&self, kwant_id: &str, key: &crate::mcp::risk_key::RiskKey) -> bool {
        self.load_saved().await;
        self.bot_wide.lock().await.contains(&(kwant_id.to_string(), key.kind.to_string(), key.target.clone()))
    }

    /// team-always-allow: remembers an "Always allow" pressed on a card in a team's chat for
    /// every bot in that team, now and later. False when it can't be kept that way (no database,
    /// the team is gone, `kwant_id` isn't in it, or the store failed): the caller keeps today's
    /// grant for the one bot.
    pub async fn allow_team_wide(&self, team_id: &str, kwant_id: &str, key: &crate::mcp::risk_key::RiskKey, tool_name: &str) -> bool {
        let Some(db) = self.store.get() else { return false };
        match db.save_team_wide_allowed(team_id, kwant_id, key.kind, &key.target, tool_name).await {
            Ok(saved) => saved,
            Err(e) => {
                tracing::warn!(team = %team_id, kind = key.kind, error = %e, "could not store a team-wide \"always allow\"");
                false
            }
        }
    }

    /// Whether a team this bot is in now has a team-wide "Always allow" for this key. Read from the
    /// database each time, so a bot added to the team later is covered and one taken out isn't.
    pub async fn is_allowed_team_wide(&self, kwant_id: &str, key: &crate::mcp::risk_key::RiskKey) -> bool {
        let Some(db) = self.store.get() else { return false };
        match db.team_wide_allows(kwant_id, key.kind, &key.target).await {
            Ok(yes) => yes,
            // Can't tell: the card asks, as without a grant
            Err(e) => {
                tracing::warn!(kwant = %kwant_id, kind = key.kind, error = %e, "could not read the team-wide \"always allow\" answers");
                false
            }
        }
    }

    /// The "Always allow" a card offered (`key`), saved for every bot in `team` when the card was
    /// in that team's chat, else (or when that can't be kept) for this bot in every chat. True when
    /// it was saved team-wide. Both saves are idempotent: the route and the waiting call both make it.
    pub async fn allow_from_card(&self, kwant_id: &str, key: &crate::mcp::risk_key::RiskKey, tool_name: &str, team: Option<&str>) -> bool {
        if let Some(team) = team {
            if self.allow_team_wide(team, kwant_id, key, tool_name).await {
                return true;
            }
        }
        self.allow_bot_wide(kwant_id, key, tool_name).await;
        false
    }

    /// Whether an earlier "Always allow" covers every one of `actions` that one call of an app's
    /// tool runs (`mcp::app_actions`): each by its own answer, or, when it surely just reads, by
    /// one given for the whole tool before actions had their own. `conversation`: where an answer
    /// for one chat counts too (none in a turn kwant started). `wide`: whether an answer for the
    /// bot or its team counts.
    pub async fn covers_actions(&self, kwant_id: &str, conversation: Option<&str>, wide: bool, tool_name: &str, actions: &[String]) -> bool {
        use crate::mcp::{app_actions, risk_key::RiskKey};
        for action in actions {
            let mut names = vec![app_actions::target(tool_name, action)];
            if app_actions::only_reads(action) {
                names.push(tool_name.to_string());
            }
            let mut covered = false;
            for name in names {
                let here = match conversation {
                    Some(c) => self.is_allowed_for_session(kwant_id, c, &name).await,
                    None => false,
                };
                let key = RiskKey { kind: "app_tool", target: name };
                if here || (wide && (self.is_allowed_bot_wide(kwant_id, &key).await || self.is_allowed_team_wide(kwant_id, &key).await)) {
                    covered = true;
                    break;
                }
            }
            if !covered {
                return false;
            }
        }
        !actions.is_empty()
    }

    /// The person takes back one team-wide "Always allow", for every bot in the team.
    pub async fn revoke_team_wide(&self, team_id: &str, kind: &str, value: &str) -> Result<bool, crate::db::DbError> {
        match self.store.get() {
            Some(db) => db.delete_team_wide_allowed(team_id, kind, value).await,
            None => Ok(false),
        }
    }

    /// The person takes back one bot-wide "Always allow"; true when it was there.
    pub async fn revoke_bot_wide(&self, kwant_id: &str, kind: &str, value: &str) -> Result<bool, crate::db::DbError> {
        self.load_saved().await;
        let in_memory = self.bot_wide.lock().await.remove(&(kwant_id.to_string(), kind.to_string(), value.to_string()));
        let stored = match self.store.get() {
            Some(db) => db.delete_bot_wide_allowed(kwant_id, kind, value).await?,
            None => false,
        };
        Ok(in_memory || stored)
    }

    /// The person takes back all of a bot's "always allow" answers; how many there were.
    pub async fn revoke_all(&self, kwant_id: &str) -> Result<u64, crate::db::DbError> {
        self.load_saved().await;
        let in_memory = {
            let mut set = self.always_allowed.lock().await;
            let before = set.len();
            set.retain(|(k, _, _)| k != kwant_id);
            let mut wide = self.bot_wide.lock().await;
            let before_wide = wide.len();
            wide.retain(|(k, _, _)| k != kwant_id);
            (before - set.len() + before_wide - wide.len()) as u64
        };
        let stored = match self.store.get() {
            Some(db) => db.delete_all_always_allowed(kwant_id).await?,
            None => 0,
        };
        // team-always-allow: and the team-wide ones that cover it, so it asks again everywhere
        let team = match self.store.get() {
            Some(db) => db.delete_team_wide_allowed_for(kwant_id).await?,
            None => 0,
        };
        Ok(in_memory.max(stored) + team)
    }

    /// Forgets a deleted bot's "always allow" answers (its stored rows go with the bot).
    pub async fn forget_kwant(&self, kwant_id: &str) {
        self.load_saved().await;
        self.always_allowed.lock().await.retain(|(k, _, _)| k != kwant_id);
        self.bot_wide.lock().await.retain(|(k, _, _)| k != kwant_id);
        self.grants.lock().await.retain(|g| g.kwant_id != kwant_id);
        self.declined.forget_kwant(kwant_id);
        if let Some(db) = self.store.get() {
            if let Err(e) = db.delete_all_always_allowed(kwant_id).await {
                tracing::warn!(kwant = %kwant_id, error = %e, "could not forget a deleted bot's \"always allow\" answers");
            }
        }
    }

    /// Forgets the "always allow" answers in a deleted thread or channel.
    pub async fn forget_conversation(&self, conversation: &str) {
        self.load_saved().await;
        self.always_allowed.lock().await.retain(|(_, c, _)| c != conversation);
        self.grants.lock().await.retain(|g| g.conversation != conversation);
        self.declined.forget_conversation(conversation);
        if let Some(db) = self.store.get() {
            if let Err(e) = db.delete_always_allowed_in(conversation).await {
                tracing::warn!(conversation, error = %e, "could not forget a deleted conversation's \"always allow\" answers");
            }
        }
    }

    pub async fn is_allowed_for_session(&self, kwant_id: &str, conversation: &str, tool_name: &str) -> bool {
        self.load_saved().await;
        self.always_allowed.lock().await.contains(&(
            kwant_id.to_string(),
            conversation.to_string(),
            tool_name.to_string(),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ask(id: &str) -> ApprovalRequest {
        ApprovalRequest { id: id.into(), kwant_id: "k1".into(), tool_name: "Bash".into(), details: Value::Null }
    }

    /// 29o: a Deny's reason waits for its own call, once; an Allow, a late answer and a call that
    /// stopped waiting leave nothing behind, and untaken ones never pile up.
    #[tokio::test]
    async fn a_deny_reason_waits_for_its_own_call_only() {
        let b = PermissionBroker::new();
        let rx = b.request_approval(ask("a1")).await;
        assert!(b.resolve_with_reason("a1", ApprovalDecision::Deny, Some("use staging".into())).await);
        assert_eq!(rx.await.unwrap(), ApprovalDecision::Deny);
        assert_eq!(b.take_deny_reason("a1").as_deref(), Some("use staging"));
        assert_eq!(b.take_deny_reason("a1"), None, "taken once");

        let rx = b.request_approval(ask("a2")).await;
        assert!(b.resolve_with_reason("a2", ApprovalDecision::AllowOnce, Some("why".into())).await);
        assert_eq!(rx.await.unwrap(), ApprovalDecision::AllowOnce);
        assert_eq!(b.deny_reasons_held(), 0, "an Allow keeps no reason");

        assert!(!b.resolve_with_reason("gone", ApprovalDecision::Deny, Some("late".into())).await);
        assert_eq!(b.deny_reasons_held(), 0, "no call waits: dropped");

        let rx = b.request_approval(ask("a3")).await;
        drop(rx);
        assert!(!b.resolve_with_reason("a3", ApprovalDecision::Deny, Some("nobody hears".into())).await);
        assert_eq!(b.deny_reasons_held(), 0, "the call stopped waiting: dropped");

        for i in 0..DENY_REASONS_KEPT + 5 {
            let id = format!("n{i}");
            let _rx = b.request_approval(ask(&id)).await;
            assert!(b.resolve_with_reason(&id, ApprovalDecision::Deny, Some("x".into())).await);
        }
        assert_eq!(b.deny_reasons_held(), DENY_REASONS_KEPT);
        assert_eq!(b.take_deny_reason("n0"), None, "the oldest went first");
        assert!(b.take_deny_reason(&format!("n{}", DENY_REASONS_KEPT + 4)).is_some());
    }

    #[tokio::test]
    async fn without_a_store_an_answer_lasts_for_this_broker_only() {
        let b = PermissionBroker::new();
        b.allow_for_session("k1", "th1", "Bash").await;
        assert!(b.is_allowed_for_session("k1", "th1", "Bash").await);
        assert!(!b.is_allowed_for_session("k1", "th2", "Bash").await);
        assert!(!PermissionBroker::new().is_allowed_for_session("k1", "th1", "Bash").await);
        assert!(b.revoke("k1", "th1", "Bash").await.unwrap());
        assert!(!b.is_allowed_for_session("k1", "th1", "Bash").await);
        assert!(!b.revoke("k1", "th1", "Bash").await.unwrap());
    }

    /// "Always allow any file" is one answer for the four file tools of one bot in one chat; one
    /// given for a single tool before stays that narrow, and goes into it.
    #[tokio::test]
    async fn any_file_covers_every_file_tool_and_an_older_answer_only_its_own() {
        let b = PermissionBroker::new();
        b.allow_for_session("k1", "th1", "Write").await;
        assert!(b.is_builtin_allowed("k1", "th1", "Write").await);
        for tool in ["Edit", "MultiEdit", "NotebookEdit", "Bash"] {
            assert!(!b.is_builtin_allowed("k1", "th1", tool).await, "an older Write lets {tool} through");
        }
        b.allow_any_file("k1", "th1").await;
        for tool in WRITE_TOOLS {
            assert!(b.is_builtin_allowed("k1", "th1", tool).await, "{tool}");
            assert!(!b.is_builtin_allowed("k1", "th2", tool).await, "another chat: {tool}");
            assert!(!b.is_builtin_allowed("k2", "th1", tool).await, "another bot: {tool}");
        }
        for tool in ["Bash", "Read", "mcp__files__Write"] {
            assert!(!b.is_builtin_allowed("k1", "th1", tool).await, "{tool}");
        }
        // One take back ends all four, also the older one and one that came in late
        b.allow_for_session("k1", "th1", "Edit").await;
        assert!(b.revoke("k1", "th1", ANY_FILE).await.unwrap());
        for tool in WRITE_TOOLS {
            assert!(!b.is_builtin_allowed("k1", "th1", tool).await, "{tool}");
        }
    }

    /// Taking back an answer for one file tool ends "any file" too: that one may be in memory only.
    #[tokio::test]
    async fn taking_back_one_file_tool_ends_any_file_too() {
        for tool in WRITE_TOOLS {
            let b = PermissionBroker::new();
            b.allow_any_file("k1", "th1").await;
            b.allow_any_file("k1", "th2").await;
            assert!(b.revoke("k1", "th1", tool).await.unwrap());
            for t in WRITE_TOOLS {
                assert!(!b.is_builtin_allowed("k1", "th1", t).await, "{tool} taken back, {t} still runs");
                assert!(b.is_builtin_allowed("k1", "th2", t).await, "the other chat's answer stays");
            }
        }
    }

    /// An "Always allow" on an app's tool that runs other actions covers the one it was given for;
    /// one from before, for the whole tool, only the actions that surely just read.
    #[tokio::test]
    async fn every_app_action_of_a_call_needs_its_own_answer() {
        use crate::mcp::{app_actions::target, risk_key::RiskKey};
        const TOOL: &str = "mcp__composio__COMPOSIO_MULTI_EXECUTE_TOOL";
        let (read, send, list) = ("GMAIL_FETCH_EMAILS", "GMAIL_SEND_EMAIL", "OUTLOOK_LIST_MESSAGES");
        let own = |a: &[&str]| a.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        // For the bot, then for one chat
        for wide in [true, false] {
            let b = PermissionBroker::new();
            let ok = |actions: Vec<String>, chat: Option<&'static str>, w: bool| {
                let b = b.clone();
                async move { b.covers_actions("k1", chat, w, TOOL, &actions).await }
            };
            if wide {
                b.allow_bot_wide("k1", &RiskKey { kind: "app_tool", target: target(TOOL, read) }, TOOL).await;
            } else {
                b.allow_for_session("k1", "th1", &target(TOOL, read)).await;
            }
            assert!(ok(own(&[read]), Some("th1"), wide).await);
            for other in [own(&[send]), own(&[list]), own(&[read, send]), own(&[send, read]), own(&[])] {
                assert!(!ok(other.clone(), Some("th1"), wide).await, "{other:?}");
            }
            assert_eq!(ok(own(&[read]), Some("th2"), wide).await, wide, "another chat");
            assert_eq!(ok(own(&[read]), None, wide).await, wide, "a turn kwant started");
            assert!(!ok(own(&[read]), Some("th2"), false).await, "where only this chat's answers count");
            // The whole tool, from before
            if wide {
                b.allow_bot_wide("k1", &RiskKey { kind: "app_tool", target: TOOL.into() }, TOOL).await;
            } else {
                b.allow_for_session("k1", "th1", TOOL).await;
            }
            assert!(ok(own(&[read, list]), Some("th1"), wide).await, "reads go on");
            assert!(!ok(own(&[send]), Some("th1"), wide).await, "a send asks");
            assert!(!ok(own(&[list, send]), Some("th1"), wide).await);
        }
    }

    #[tokio::test]
    async fn revoke_all_counts_one_bots_answers_only() {
        let b = PermissionBroker::new();
        b.allow_for_session("k1", "th1", "Bash").await;
        b.allow_for_session("k1", "th2", "Write").await;
        b.allow_for_session("k2", "th1", "Bash").await;
        assert_eq!(b.revoke_all("k1").await.unwrap(), 2);
        assert!(b.is_allowed_for_session("k2", "th1", "Bash").await);
        b.forget_conversation("th1").await;
        assert!(!b.is_allowed_for_session("k2", "th1", "Bash").await);
    }
}
