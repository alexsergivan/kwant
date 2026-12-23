use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "type", content = "data")]
pub enum RuntimeEvent {
    TextDelta(String),
    ThinkingDelta(String),
    ToolCallPending {
        id: String,
        name: String,
        args: Value,
    },
    ToolCallCompleted {
        id: String,
        result: Value,
    },
    /// A driver is still working: it printed something that isn't reply text or a tool call.
    /// Only feeds the turn's stall watchdog; it is never broadcast.
    Progress,
    /// The driver waits for room before its engine can start: an isolated Claude reply behind
    /// others in the VM (`reason` "vm_busy"; `position` 1 is next; `slots` run at once). The
    /// server stops the turn's stall watchdog and shows the turn as queued (`turn_queued`) until
    /// [`RuntimeEvent::RoomTaken`]. Never broadcast as is.
    WaitingForRoom {
        reason: String,
        position: usize,
        slots: usize,
    },
    /// The wait in [`RuntimeEvent::WaitingForRoom`] is over: the stall watchdog starts again from
    /// now and the server sends `turn_started` again. Never broadcast as is.
    RoomTaken,
    /// The turn's fresh tokens so far (see `TurnUsage::fresh`), when the engine reports usage
    /// mid-turn, so a task the bot hands in during the turn can pay for it then. Never broadcast.
    UsageSoFar {
        fresh: u64,
    },
    /// The turn's usage so far in more detail, sent after each model call by the drivers that
    /// see one (the API driver; the Claude CLI). The server sends it on as `turn_usage` with the
    /// turn's ids, tool calls and elapsed time. Never broadcast as is.
    UsageDetail(Box<UsageDetail>),
    ApprovalRequired {
        id: String,
        tool_name: String,
        details: Value,
    },
    /// A pending approval is closed: answered (in kwant or from Telegram), or it can no longer
    /// be answered (its turn ended, or it expired). Both fields are absent on events stored
    /// before they existed, so `{id}` alone still reads.
    ApprovalWithdrawn {
        id: String,
        /// Where it was answered: "telegram", or absent (null) when answered in kwant or when
        /// nobody answered it. The same value as the approval's `answered_via` in `GET /api/approvals`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        answered_via: Option<String>,
        /// The approval's stored status after closing: "allowed_once", "always_allowed",
        /// "denied" (answered), "expired" (nobody answered in time, or an audit/generate card
        /// closed) or "cancelled" (its turn ended or was stopped while waiting).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        outcome: Option<String>,
    },
    /// lighter-approvals: a card passed 2 minutes unanswered. The bot carried on ("Waiting for
    /// your OK") and the card stays answerable until `expires_at` (RFC 3339, asked + 24 h); a late
    /// Allow starts a new turn. The same card `/api/away` lists with `status: "waiting"`.
    ApprovalWaiting {
        id: String,
        kwant_id: String,
        expires_at: String,
    },
    TurnComplete {
        tokens: usize,
        duration_ms: u64,
        /// Kwant whose turn ended; set on the events the server broadcasts.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        kwant_id: Option<String>,
        /// Profile that served the turn, when the engine has profiles.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        profile_id: Option<String>,
    },
    /// A kwant started working on a turn (its avatar can show it's busy until `turn_ended`).
    #[serde(rename = "turn_started", alias = "TurnStarted")]
    TurnStarted {
        kwant_id: String,
        context_id: Option<String>,
        /// This turn; matches `turn_id` on the turn's streamed events.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        turn_id: Option<String>,
        /// Set when the turn runs in a thread (then `context_id` is the thread id too).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        thread_id: Option<String>,
        /// An audit turn's who and why (`server::turns::AuditTurn`), so the app can say whose work
        /// is being double-checked. Boxed so the event (held across awaits in turn futures) stays small.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        audit: Option<Box<serde_json::Value>>,
    },
    /// A kwant's turn is over, however it ended: "completed", "failed" or "cancelled".
    #[serde(rename = "turn_ended", alias = "TurnEnded")]
    TurnEnded {
        kwant_id: String,
        context_id: Option<String>,
        outcome: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        turn_id: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        thread_id: Option<String>,
        /// No notification for this turn: a mission runner turn, whose runner notifies once for
        /// the task's outcome instead (an AutoFix retry stays silent); for a failed turn also any
        /// turn outside the person's own chat (a hand-off, routine run, discussion round, unsaved
        /// view…), which reports its failure where it belongs.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        quiet: bool,
        /// A completed turn's reply text, so its notification can say it ended `Blocked:` or
        /// `Done:` (33e). Server-side only: never sent to the app.
        #[serde(skip)]
        reply: Option<std::sync::Arc<str>>,
    },
    /// A turn is waiting for a free slot: its agent already runs as many turns as allowed
    /// (`reason` "agent_busy") or the whole server does ("server_busy"). It starts on its own,
    /// with `turn_started`; it is never dropped. `position` is 1 for the next to start.
    ///
    /// `reason` "vm_busy": a turn that had started waits for a free spot in the VM, because
    /// `slots` isolated Claude replies already run there. It is sent after that turn's
    /// `turn_started`, and a second `turn_started` follows when it gets its spot.
    #[serde(rename = "turn_queued", alias = "TurnQueued")]
    TurnQueued {
        turn_id: String,
        kwant_id: String,
        context_id: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        thread_id: Option<String>,
        position: usize,
        reason: String,
        /// "vm_busy" only: how many isolated Claude replies run at once.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        slots: Option<usize>,
    },
    /// The engine and model a kwant's turn runs on, sent as its driver starts (before any reply
    /// text) and again with the new values when the turn moves to another engine, model or
    /// account (failover). Placed like `turn_started`. `model`, `model_label` and `tier` are the
    /// same values the saved reply's `meta.ran_on` carries; `model` is null when the engine picks
    /// its own. `picked_by` is "laya" (an auto bot: Laya picked), "pinned" (the bot's settings
    /// pin the engine or the model) or "fallback" (the turn left its first account).
    #[serde(rename = "turn_runs_on", alias = "TurnRunsOn")]
    TurnRunsOn {
        kwant_id: String,
        turn_id: String,
        context_id: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        thread_id: Option<String>,
        /// The engine id: "claude", "codex", "grok", "anthropic_api", "ollama", "custom", …
        engine: String,
        /// The model family: "claude", "codex", "grok" or "ollama" (a custom API's own family).
        family: String,
        model: Option<String>,
        model_label: Option<String>,
        /// "fast", "balanced" or "deep"; null when the model has no known tier.
        tier: Option<String>,
        picked_by: String,
    },
    /// A running turn's numbers for its status bar: tokens, model calls, tool calls, context
    /// used, cost estimate, speed and elapsed time. Sent after each model call by engines that
    /// report usage mid-turn (the API engines and Claude Code; not Codex or Grok's CLIs). Placed
    /// like `turn_started`. See [`TurnLive`].
    #[serde(rename = "turn_usage", alias = "TurnUsage")]
    TurnLive(Box<TurnLive>),
    /// A thread was created, renamed or archived.
    #[serde(rename = "thread_updated", alias = "ThreadUpdated")]
    ThreadUpdated { thread: Value },
    /// A delegation changed state; `delegation` is the whole record (see `crate::db::threads`).
    #[serde(rename = "delegation_updated", alias = "DelegationUpdated")]
    DelegationUpdated { delegation: Value },
    /// kwnt wrote a message outside a streamed turn (delegation notes and results); `message` is
    /// the saved message, with `channel_id` / `direct_kwant_id` / `thread_id` saying which chat.
    #[serde(rename = "message_added", alias = "MessageAdded")]
    MessageAdded { message: Value },
    /// A skill was proposed, reviewed, edited or deleted; `skill` is the whole record (or
    /// `{id, kwant_id, deleted: true}`). See `crate::db::skills`.
    #[serde(rename = "skill_updated", alias = "SkillUpdated")]
    SkillUpdated { skill: Value },
    /// A Show-it-once recording started, stopped, was written or lost its steps; `recording` is
    /// the recording without any step (steps never go out on SSE). See `crate::db::show_once`.
    #[serde(rename = "skill_recording_updated", alias = "RecordingUpdated")]
    RecordingUpdated { recording: Value },
    /// Show it once (A29): a Try it once turn ended. `outcome` is `done`, `failed` or `cancelled`;
    /// `bot` is the bot whose chat ran it.
    #[serde(rename = "show_once_trial_ended", alias = "TrialEnded")]
    TrialEnded { skill_id: String, recording_id: Option<String>, bot: String, outcome: String },
    /// A question an agent asked the user was asked, answered or cancelled.
    #[serde(rename = "question_updated", alias = "QuestionUpdated")]
    QuestionUpdated { question: Value },
    /// A step of a running turn started or changed (thinking, a tool run, a wait for an approval
    /// or for the person). Only sent inside a turn (`Scoped`); `step` is the whole step, so a
    /// client replaces the one with the same `id`. See [`crate::drivers::activity::Step`].
    /// `plan` (work transparency slice 1, `s1-contract.md`) is the bot's whole plan, only on the
    /// event where it changed; it replaces the turn's plan. A client that doesn't know it ignores it.
    #[serde(rename = "activity", alias = "Activity")]
    Activity {
        step: Value,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        plan: Option<Value>,
    },
    /// A bot asked the person to do a step in the browser (sign in, solve a CAPTCHA), or the
    /// step was done, declined or cancelled; `step` is the whole record. See
    /// `crate::db::human_steps`.
    #[serde(rename = "human_step_updated", alias = "HumanStepUpdated")]
    HumanStepUpdated { step: Value },
    /// 22i: an item in Needs you opened or closed, so clients refresh it live (the Needs-you
    /// list and the badge re-read `GET /api/away`). `item` is `{id, kind, status, reason,
    /// kwant_id, channel_id, direct_kwant_id, thread_id}`: `kind` "stopped", "reply" or
    /// "question" (a waiting item), "delegation" or "routine_run" (a failed or stuck one);
    /// `status` "open" or "closed"; `reason` why it closed ("later_reply", "person_wrote",
    /// "answered", "replaced", "resumed", "place_gone", "dismissed"), `null` when it opened.
    /// Questions, browser steps and approvals keep their own events too.
    #[serde(rename = "waiting_updated", alias = "WaitingUpdated")]
    WaitingUpdated { item: Value },
    /// An MCP server an agent suggested was suggested, installed or dismissed; `suggestion` is the
    /// whole record. See `crate::db::mcp_suggestions`.
    #[serde(rename = "mcp_suggestion_updated", alias = "McpSuggestionUpdated")]
    McpSuggestionUpdated { suggestion: Value },
    /// A change an agent made from a chat was made, undone, confirmed or declined; `action` is the
    /// whole record with its card. See `crate::db::bot_actions` and docs/bot-actions.md.
    #[serde(rename = "bot_action_updated", alias = "BotActionUpdated")]
    BotActionUpdated { action: Value },
    /// A bot proposed hiring a new bot, or the person decided on (or undid) a hire; `hire` is the
    /// whole proposal with its `card`. See `crate::db::hires` and docs/bot-actions.md → "Hiring".
    #[serde(rename = "hire_updated", alias = "HireUpdated")]
    HireUpdated { hire: Value },
    /// A close call the person was asked to settle was asked or settled; `choice` is its card's
    /// meta (see `crate::server::rerouting`).
    #[serde(rename = "route_choice_updated", alias = "RouteChoiceUpdated")]
    RouteChoiceUpdated { choice: Value },
    /// Flight School (C4): a bot proposed a tier, or the person granted, declined or kwant marked
    /// a proposal stale. `capability` is `{space_id, kwant_id, task_class, proposal?}`; clients
    /// reload `GET /api/capabilities`. See docs/mission-control.md §14.
    #[serde(rename = "capability_changed", alias = "CapabilityChanged")]
    CapabilityChanged { capability: Value },
    /// A Truth Ledger fact changed status (written, accepted, disputed, superseded, expired);
    /// `fact` is `{id, status, space_id, scope, scope_id, kwant_id}`. Clients refetch it. See
    /// docs/mission-control.md §21.
    #[serde(rename = "fact_changed", alias = "FactChanged")]
    FactChanged { fact: Value },
    /// A dispute between two facts opened, was resolved or was dismissed; `dispute` is
    /// `{id, status, space_id, fact_a, fact_b, cause, winner}`.
    #[serde(rename = "fact_dispute", alias = "FactDispute")]
    FactDispute { dispute: Value },
    /// An event from inside one turn, tagged with the turn and its chat. On the SSE wire it is
    /// the inner event with `turn_id`, `kwant_id`, `context_id` and `thread_id` added at the top
    /// level (see [`RuntimeEvent::to_wire`]), so clients that ignore the tags still work.
    #[serde(rename = "scoped")]
    Scoped {
        tag: TurnTag,
        event: Box<RuntimeEvent>,
    },
    /// A turn moved to another account because the first ran out of quota or was signed out,
    /// on the same engine or another one (`from_engine` ≠ `to_engine`). `class` is "quota" or
    /// "auth". Sent once per chat per outage. Engines are "claude", "codex", "grok" or "custom".
    #[serde(rename = "profile_switched", alias = "ProfileSwitched")]
    ProfileSwitched {
        kwant_id: String,
        from_profile_id: String,
        from_name: String,
        to_profile_id: String,
        to_name: String,
        class: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        retry_at: Option<chrono::DateTime<chrono::Utc>>,
        #[serde(default)]
        from_engine: String,
        #[serde(default)]
        to_engine: String,
        /// The model the turn was on, when it had started one; the one it moved to.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        from_model: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        to_model: Option<String>,
    },
    #[serde(rename = "discussion_started", alias = "DiscussionStarted")]
    DiscussionStarted {
        team_id: String,
        team_name: String,
        total_turns: usize,
        speakers: Vec<String>,
        plan: Vec<String>,
        /// "discussion" for a planned team discussion, "handoff" when kwants @mentioned each other.
        #[serde(default)]
        kind: String,
    },
    #[serde(rename = "discussion_turn_started", alias = "DiscussionTurnStarted")]
    DiscussionTurnStarted {
        speaker_id: String,
        speaker_name: String,
        turn_index: usize,
        total_turns: usize,
        prompt: String,
        /// Kwant that handed this speaker the turn with an @mention (handoffs only).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        asked_by: Option<String>,
        /// "open", "reply" or "summary" for team discussions; None for handoffs.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        phase: Option<String>,
    },
    #[serde(rename = "discussion_completed", alias = "DiscussionCompleted")]
    DiscussionCompleted {
        total_turns: usize,
        /// The channel or team the discussion ran in, so the event reaches only its space.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        context_id: Option<String>,
    },
    #[serde(rename = "browser_navigated", alias = "BrowserNavigated")]
    BrowserNavigated {
        team_id: String,
        url: String,
        title: String,
        status_code: u16,
    },
    #[serde(rename = "browser_screenshot", alias = "BrowserScreenshot")]
    BrowserScreenshot {
        team_id: String,
        url: String,
        image_base64: String,
        timestamp: String,
    },
    #[serde(rename = "sandbox_status", alias = "SandboxStatusChanged")]
    SandboxStatusChanged {
        team_id: String,
        container_name: String,
        is_running: bool,
        /// browser-outage-cause: since when nothing answers at the bot browser's address
        /// (RFC 3339), `null` while it answers. Its flip to `null` is the "browser is back" event.
        #[serde(default)]
        down_since: Option<String>,
    },
    #[serde(rename = "routing_started", alias = "RoutingStarted")]
    RoutingStarted {
        context_id: Option<String>,
        candidates: Vec<RoutingCandidate>,
    },
    /// A reply with open choices is held while its bot decides them (see `crate::server::decide`):
    /// `state` is "deciding", then "done" with `outcome` "decided", "posted_original" or "cancelled".
    #[serde(rename = "decide_updated", alias = "DecideUpdated")]
    DecideUpdated {
        kwant_id: String,
        context_id: Option<String>,
        thread_id: Option<String>,
        state: String,
        held_turn_id: String,
        consulted: Vec<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        outcome: Option<String>,
    },
    #[serde(rename = "routing_decided", alias = "RoutingDecided")]
    RoutingDecided {
        context_id: Option<String>,
        kwant_id: String,
        kwant_name: String,
        kwant_title: String,
        reason: String,
        /// "direct" for a single responder, "discuss" for a multi-turn team discussion.
        mode: String,
        /// How many agents were considered.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        candidate_count: Option<usize>,
        /// True when Laya was unreachable and keyword matching picked instead.
        #[serde(default)]
        fallback: bool,
        /// Prompt words that matched the picked agent's name, title, persona or role.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        matched_terms: Vec<String>,
        /// How the pick was made: only, keywords, skills, lead, several, or discuss.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        basis: Option<String>,
    },
    Error {
        code: String,
        message: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        kwant_id: Option<String>,
    },
    /// A kwant's memory changed (by the user or by the kwant's own tools); refetch it.
    #[serde(rename = "memory_changed", alias = "MemoryChanged")]
    MemoryChanged { kwant_id: String },
    /// A bot uses the Mac's screen in this turn (screen-control S3b): the apps so far, how many
    /// steps it took, and whether one waits for the person. Sent on the first look or act and on
    /// every change.
    #[serde(rename = "screen_session", alias = "ScreenSession")]
    ScreenSession { agent_id: String, turn_id: String, apps: Vec<String>, actions: u32, waiting: bool },
    /// It stopped using it. `reason`: `finished` (the turn ended), `stopped` (the person's Stop) or
    /// `switched_off`; `turn_id` only for `finished`. `cleared_grants`: the apps whose "Always allow
    /// in <App>" is gone (a turn that reached its own end clears none; one cut off before it does).
    #[serde(rename = "screen_session_ended", alias = "ScreenSessionEnded")]
    ScreenSessionEnded {
        agent_id: String,
        #[serde(default)]
        turn_id: Option<String>,
        reason: String,
        cleared_grants: Vec<String>,
    },
    /// A bot's status, its reason and since when changed (H4); `status` is the whole status
    /// object of `release-090/h4-contract.md` §1 (see `crate::server::bot_status`).
    #[serde(rename = "bot_status", alias = "BotStatus")]
    BotStatus { kwant_id: String, status: Value },
    /// A routine run started or finished. `status` is "running", "ok", "error", "skipped",
    /// "needs_you" (a step waits on an approval card nobody answered, so it didn't run) or
    /// "incomplete" (a step failed and no later call of that tool worked) (26b).
    #[serde(rename = "routine_run", alias = "RoutineRun")]
    RoutineRun {
        routine_id: String,
        run_id: String,
        status: String,
        /// 26b: a "running" run whose turn waits on an approval card right now. Sent `true` when
        /// the card opens and `false` when it's answered or the turn stops waiting. Old events and
        /// old clients: missing means `false`.
        #[serde(default)]
        waiting: bool,
        /// The approval card the run waits on, while `waiting`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        approval_id: Option<String>,
    },
    /// A Mission Control task changed (state, claim, checks, evidence). `task` is the board's Task
    /// shape and carries `space_id`.
    #[serde(rename = "task_updated", alias = "TaskUpdated")]
    TaskUpdated { task: Value },
    /// A mission changed (status, budget, counts). `mission` carries `space_id`.
    #[serde(rename = "mission_updated", alias = "MissionUpdated")]
    MissionUpdated { mission: Value },
    /// A goal changed (status, checks, schedule, its fix task); `GET /api/goals/:id` has the rest.
    #[serde(rename = "goal_updated", alias = "GoalUpdated")]
    GoalUpdated { id: String, status: String, space_id: String },
    /// 34f: a bot's goal draft turn (Mission board > New goal > Draft checks) ended without saving
    /// a draft. `reason` is short and plain: kwant's last refusal of its `goal_propose`, else why the
    /// turn failed, else "it didn't propose any checks". It never holds the person's words or the
    /// bot's tool arguments.
    #[serde(rename = "goal_draft_failed", alias = "GoalDraftFailed")]
    GoalDraftFailed { space_id: String, kwant_id: String, reason: String },
    /// A Dev mode card was added or changed (plan §3.2); refetch `GET /api/spaces/:id/dev/…`.
    /// `kind` is `landed`, `review`, `release_notes` or `map` (a project map: id `map:<repo key>`); `status` `pending`, `ready`, `failed` or `stale`.
    #[serde(rename = "dev_card", alias = "DevCard")]
    DevCard { space_id: String, id: String, kind: String, status: String },
    /// B2: a bot's pre-push card was made or changed (fresh-eyes-audit.md §4); refetch
    /// `GET /api/dev/prepush/:id`. `status` is `checking`, `blocked`, `clear`, `overridden` or `failed`.
    #[serde(rename = "dev_prepush", alias = "DevPrepush")]
    DevPrepush { space_id: String, id: String, kwant_id: String, status: String },
    /// Dev mode was turned on or off in a space.
    #[serde(rename = "dev_mode", alias = "DevMode")]
    DevMode { space_id: String, on: bool },
    /// kwant Life changed in a space (spec autonomy/kwant-life/spec.md §5.3, §9). `on` is set only
    /// when the switch itself flipped (or "Forget my Life data" turned it off), and then
    /// `moment_id` and `state` are null; otherwise a Moment moved to `state`: refetch Today.
    #[serde(rename = "life", alias = "Life")]
    Life {
        space_id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        on: Option<bool>,
        moment_id: Option<String>,
        state: Option<String>,
    },
    /// A Jira ticket picked up by Dev mode changed state (jira-tickets J4–J14); refetch
    /// `GET /api/spaces/:id/dev/tickets/:key`. Carries no ticket text, only its key.
    #[serde(rename = "dev_ticket", alias = "DevTicket")]
    DevTicket { space_id: String, key: String, state: String },
    /// One line of a ticket's reading checklist (jira-tickets api.md 1.7): `step` is `ticket`,
    /// `comments`, `links`, `confluence` or `code`; `state` is `running`, `done` or `skipped`;
    /// `detail` is kwant's own short line ("2 comments"). Sent on the bus only, never stored.
    #[serde(rename = "dev_ticket_progress", alias = "DevTicketProgress")]
    DevTicketProgress { space_id: String, key: String, step: String, state: String, detail: String },
    /// A Telegram account paired with the space (next-077 §G). Never carries the bot token.
    #[serde(rename = "telegram.paired", alias = "TelegramPaired")]
    TelegramPaired { space_id: String, name: String, username: Option<String> },
    /// The space's Telegram pairing code ran out before anyone used it.
    #[serde(rename = "telegram.expired", alias = "TelegramExpired")]
    TelegramExpired { space_id: String },
    /// Something on the Telegram status changed (state, listening/offline, queue); refetch
    /// `GET /api/connections/telegram`.
    #[serde(rename = "telegram.status", alias = "TelegramStatus")]
    TelegramStatus { space_id: String },
    /// An idea in the idea jar changed (dropped in, peeked at, picked, edited, shelved, deleted:
    /// `status` is then `deleted`); `GET /api/ideas/:id` has the rest.
    #[serde(rename = "idea_updated", alias = "IdeaUpdated")]
    IdeaUpdated { id: String, status: String, space_id: String },
    /// #1814: the person deleted a bot (`DELETE /api/kwants/:id`, or Undo of a card that made it).
    /// It carries the bot's space because the bot can no longer be looked up. Every open tab of
    /// that space drops it from its lists; one with its chat open shows that chat as removed.
    #[serde(rename = "bot_removed", alias = "BotRemoved")]
    BotRemoved { space_id: String, kwant_id: String, name: String },
    /// #1814: a bot's settings were saved (`PUT /api/kwants/:id`), its name perhaps among them;
    /// open tabs of its space read `GET /api/kwants` again.
    #[serde(rename = "bot_updated", alias = "BotUpdated")]
    BotUpdated { space_id: String, kwant_id: String, name: String },
    /// Something the user asked to be told about. `kind` is one of `continuity::NOTIFY_KINDS`
    /// ("turn_finished", "approval_needed", "human_step", …). `body` never holds chat text, tool arguments or secrets,
    /// except a reply's own closing `Blocked:` / `Done:` line (33e) and the bot's one-line description of a
    /// built-in tool call it asks approval for (33g), clipped and masked.
    #[serde(rename = "notify", alias = "Notify")]
    Notify {
        kind: String,
        kwant_id: String,
        kwant_name: String,
        channel_id: Option<String>,
        title: String,
        body: String,
        /// The space the kwant lives in, so the UI can label and filter the notification.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        space_id: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        space_name: Option<String>,
        /// `spend_stopped` only: what the stop held was the person's own message, not a routine,
        /// a mission or a Jira task, so Telegram may tell them to send it again.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        held_message: bool,
        /// The bot's conversation (thread) the notification is about, when it is one: a tap
        /// opens it instead of the bot's direct chat (0.8.1 F6). Absent on older events.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        thread_id: Option<String>,
        /// The card to show in that chat: an approval's id (0.8.1 F6).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        card_id: Option<String>,
        /// The goal a goal notice is about (34d): a tap opens it on the Mission board. Absent on other kinds.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        goal_id: Option<String>,
    },
}

/// Which turn and chat an event belongs to.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct TurnTag {
    pub turn_id: String,
    pub kwant_id: String,
    /// Channel id, kwant id (direct chat) or thread id.
    pub context_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread_id: Option<String>,
}

impl RuntimeEvent {
    /// An `ApprovalWithdrawn` saying how the card closed: `outcome` is the approval's stored
    /// status, `answered_via` where it was answered ("telegram"; `None` in kwant or unanswered).
    pub fn approval_withdrawn(id: impl Into<String>, outcome: &str, answered_via: Option<&str>) -> Self {
        RuntimeEvent::ApprovalWithdrawn {
            id: id.into(),
            answered_via: answered_via.map(str::to_string),
            outcome: Some(outcome.to_string()),
        }
    }

    /// Whether an approval outcome is a person's answer (Allow once, Always allow, Deny), not a
    /// card that closed on its own (expired, its turn ended).
    pub fn is_answer(outcome: Option<&str>) -> bool {
        matches!(outcome, Some("allowed_once" | "always_allowed" | "denied"))
    }

    /// The JSON sent to SSE clients.
    pub fn to_wire(&self) -> Value {
        match self {
            RuntimeEvent::Scoped { tag, event } => {
                let mut v = event.to_wire();
                if let Value::Object(map) = &mut v {
                    map.insert("turn_id".into(), Value::String(tag.turn_id.clone()));
                    map.entry("kwant_id").or_insert_with(|| Value::String(tag.kwant_id.clone()));
                    map.insert("context_id".into(), Value::String(tag.context_id.clone()));
                    if let Some(t) = &tag.thread_id {
                        map.insert("thread_id".into(), Value::String(t.clone()));
                    }
                }
                v
            }
            // 34f: the bot whose draft failed sits beside `type` and `space_id`, as on scoped
            // events, so a stream reader can tell whose draft it is without opening `data`
            RuntimeEvent::GoalDraftFailed { kwant_id, .. } => {
                let mut v = serde_json::to_value(self).unwrap_or(Value::Null);
                if let Value::Object(map) = &mut v {
                    map.insert("kwant_id".into(), Value::String(kwant_id.clone()));
                }
                v
            }
            other => serde_json::to_value(other).unwrap_or(Value::Null),
        }
    }

    /// The event without its turn tag.
    pub fn unscoped(&self) -> &RuntimeEvent {
        match self {
            RuntimeEvent::Scoped { event, .. } => event.unscoped(),
            other => other,
        }
    }
}

/// What a driver knows about its turn's usage after a model call (see
/// [`RuntimeEvent::UsageDetail`]). Counts are for this attempt of the turn: an attempt that
/// moves to another account starts again from zero.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct UsageDetail {
    /// The model id the provider answered with (or was asked for).
    pub model: Option<String>,
    /// Its name in the model catalog; `None` when the catalog doesn't know it.
    pub model_name: Option<String>,
    /// The attempt's model calls added up.
    pub so_far: super::TurnUsage,
    pub model_calls: u32,
    /// Prompt tokens of the newest call (fresh + cache read + cache write): how full the
    /// context is now.
    pub last_prompt: u64,
    /// The model's context window from the catalog.
    pub context_window: Option<u64>,
    /// Time spent in model calls, in ms; 0 when not measured.
    pub generating_ms: u64,
    /// The calls priced from the model catalog; `None` when any call's price is unknown.
    pub catalog_cost_usd: Option<f64>,
}

/// The `turn_usage` event (see [`RuntimeEvent::TurnLive`]). Every number is the turn's so far;
/// a turn that fails over to another account starts its token counts again.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct TurnLive {
    pub kwant_id: String,
    pub turn_id: String,
    pub context_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread_id: Option<String>,
    /// The model id the provider answered with; null when it didn't say.
    pub model: Option<String>,
    /// Its name in the model catalog ("Claude Sonnet 5.5"); null when the catalog doesn't know it.
    pub model_name: Option<String>,
    /// All input: fresh + cache read + cache write.
    pub input_tokens: u64,
    pub fresh_input_tokens: u64,
    pub cache_read_tokens: u64,
    pub cache_write_tokens: u64,
    pub output_tokens: u64,
    pub model_calls: u32,
    /// Tools the model called so far this turn (every attempt).
    pub tool_calls: u32,
    /// How full the context is: the newest call's prompt tokens.
    pub context_tokens: u64,
    /// The model's context window; null when the catalog doesn't know it.
    pub context_window: Option<u64>,
    /// `context_tokens` as a percentage of `context_window`, one decimal; null without a window.
    pub context_pct: Option<f64>,
    /// What the turn has cost so far in USD; null when unknown.
    pub cost_usd: Option<f64>,
    /// "provider" (the engine said) or "catalog" (list prices × tokens, an estimate); null when
    /// `cost_usd` is.
    pub cost_basis: Option<String>,
    /// Output tokens per second of model time, one decimal; null when not measured.
    pub output_tps: Option<f64>,
    /// Since the turn started, in ms (time it waited for a slot included).
    pub elapsed_ms: u64,
    /// run-cost-live: the nearest limit the bot is heading for right now (its monthly budget,
    /// today's spending stop, or the token budget of the goal its task restores), with this
    /// turn's usage so far counted in; absent when none is set. Only shown, never a stop: see
    /// `crate::server::run_cost`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<TurnLimit>,
}

/// The `limit` of a `turn_usage` event (see [`TurnLive::limit`]).
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct TurnLimit {
    /// "bot_month" (the bot's monthly budget), "space_day" (today's spending stop) or "goal"
    /// (the token budget of the goal the turn's task restores).
    pub kind: String,
    /// Dollars used so far, this turn's estimate included; null for a goal (tokens only).
    pub used_usd: Option<f64>,
    /// The dollar limit; null when only a token limit is set.
    pub cap_usd: Option<f64>,
    /// Fresh tokens used so far, this turn's included.
    pub used_tokens: Option<u64>,
    /// The token limit; null when only a dollar limit is set.
    pub cap_tokens: Option<u64>,
    /// The higher of the set limits' percentages, rounded down (over 100 after a Continue).
    pub pct: u8,
    /// When the limit starts again from 0; null for a goal.
    pub resets_at: Option<chrono::DateTime<chrono::Utc>>,
}

impl TurnLive {
    /// The event for `tag`'s turn from a driver's `detail`, `tool_calls` and `elapsed_ms`.
    pub fn from_detail(tag: &TurnTag, d: &UsageDetail, tool_calls: u32, elapsed_ms: u64) -> Self {
        let u = &d.so_far;
        let round1 = |x: f64| (x * 10.0).round() / 10.0;
        let (cost_usd, cost_basis) = match (u.cost_usd, d.catalog_cost_usd) {
            (Some(c), _) => (Some(c), Some("provider")),
            (None, Some(c)) => (Some(c), Some("catalog")),
            (None, None) => (None, None),
        };
        Self {
            kwant_id: tag.kwant_id.clone(),
            turn_id: tag.turn_id.clone(),
            context_id: Some(tag.context_id.clone()),
            thread_id: tag.thread_id.clone(),
            model: d.model.clone(),
            model_name: d.model_name.clone(),
            input_tokens: u.fresh_input + u.cache_read + u.cache_write,
            fresh_input_tokens: u.fresh_input,
            cache_read_tokens: u.cache_read,
            cache_write_tokens: u.cache_write,
            output_tokens: u.output,
            model_calls: d.model_calls,
            tool_calls,
            context_tokens: d.last_prompt,
            context_window: d.context_window.filter(|w| *w > 0),
            context_pct: d.context_window.filter(|w| *w > 0).map(|w| round1(d.last_prompt as f64 * 100.0 / w as f64)),
            cost_usd: cost_usd.filter(|c| c.is_finite() && *c >= 0.0).map(|c| (c * 1e6).round() / 1e6),
            cost_basis: cost_usd.filter(|c| c.is_finite() && *c >= 0.0).and(cost_basis).map(str::to_string),
            output_tps: (d.generating_ms > 0 && u.output > 0).then(|| round1(u.output as f64 * 1000.0 / d.generating_ms as f64)),
            elapsed_ms,
            limit: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct RoutingCandidate {
    pub id: String,
    pub name: String,
    pub title: String,
}

#[cfg(test)]
mod approval_withdrawn_tests {
    use super::RuntimeEvent;
    use serde_json::json;

    #[test]
    fn an_old_id_only_withdrawn_event_still_reads() {
        let old: RuntimeEvent = serde_json::from_value(json!({"type": "ApprovalWithdrawn", "data": {"id": "a1"}})).unwrap();
        assert_eq!(old, RuntimeEvent::ApprovalWithdrawn { id: "a1".into(), answered_via: None, outcome: None });
        assert!(!RuntimeEvent::is_answer(None));
    }

    #[test]
    fn waiting_sends_id_kwant_id_and_expires_at_like_approval_required() {
        let ev = RuntimeEvent::ApprovalWaiting { id: "a1".into(), kwant_id: "k1".into(), expires_at: "2026-12-06T10:00:00.000Z".into() };
        let v = serde_json::to_value(&ev).unwrap();
        assert_eq!(v, json!({"type": "ApprovalWaiting", "data": {"id": "a1", "kwant_id": "k1", "expires_at": "2026-12-06T10:00:00.000Z"}}));
        assert_eq!(serde_json::from_value::<RuntimeEvent>(v).unwrap(), ev);
    }

    #[test]
    fn withdrawn_carries_where_and_how_it_closed() {
        let tg = serde_json::to_value(RuntimeEvent::approval_withdrawn("a1", "allowed_once", Some("telegram"))).unwrap();
        assert_eq!(tg, json!({"type": "ApprovalWithdrawn", "data": {"id": "a1", "answered_via": "telegram", "outcome": "allowed_once"}}));
        // answered in kwant: no answered_via key (reads as null)
        let app = serde_json::to_value(RuntimeEvent::approval_withdrawn("a2", "denied", None)).unwrap();
        assert_eq!(app, json!({"type": "ApprovalWithdrawn", "data": {"id": "a2", "outcome": "denied"}}));
        assert!(app["data"].get("answered_via").is_none());
        let back: RuntimeEvent = serde_json::from_value(tg).unwrap();
        assert_eq!(back, RuntimeEvent::approval_withdrawn("a1", "allowed_once", Some("telegram")));
        for o in ["allowed_once", "always_allowed", "denied"] {
            assert!(RuntimeEvent::is_answer(Some(o)));
        }
        for o in ["expired", "cancelled"] {
            assert!(!RuntimeEvent::is_answer(Some(o)));
        }
    }
}

#[cfg(test)]
mod turn_live_tests {
    use super::{RuntimeEvent, TurnLive, TurnTag, UsageDetail};
    use crate::drivers::TurnUsage;
    use serde_json::json;

    fn tag() -> TurnTag {
        TurnTag { turn_id: "t1".into(), kwant_id: "k1".into(), context_id: "c1".into(), thread_id: None }
    }

    fn detail() -> UsageDetail {
        UsageDetail {
            model: Some("claude-sonnet-5-5".into()),
            model_name: Some("Claude Sonnet 5.5".into()),
            so_far: TurnUsage { fresh_input: 1_000, cache_read: 9_000, cache_write: 2_000, output: 500, cost_usd: None },
            model_calls: 2,
            last_prompt: 7_000,
            context_window: Some(1_000_000),
            generating_ms: 4_000,
            catalog_cost_usd: Some(0.0123456789),
        }
    }

    #[test]
    fn turn_usage_adds_up_the_detail_for_the_status_bar() {
        let live = TurnLive::from_detail(&tag(), &detail(), 3, 12_345);
        let wire = RuntimeEvent::TurnLive(Box::new(live)).to_wire();
        assert_eq!(
            wire,
            json!({"type": "turn_usage", "data": {
                "kwant_id": "k1", "turn_id": "t1", "context_id": "c1",
                "model": "claude-sonnet-5-5", "model_name": "Claude Sonnet 5.5",
                "input_tokens": 12_000, "fresh_input_tokens": 1_000, "cache_read_tokens": 9_000, "cache_write_tokens": 2_000,
                "output_tokens": 500, "model_calls": 2, "tool_calls": 3,
                "context_tokens": 7_000, "context_window": 1_000_000, "context_pct": 0.7,
                "cost_usd": 0.012346, "cost_basis": "catalog", "output_tps": 125.0, "elapsed_ms": 12_345,
            }})
        );
    }

    #[test]
    fn the_providers_own_cost_wins_and_unknowns_stay_null() {
        let mut d = detail();
        d.so_far.cost_usd = Some(0.5);
        let live = TurnLive::from_detail(&tag(), &d, 0, 1);
        assert_eq!((live.cost_usd, live.cost_basis.as_deref()), (Some(0.5), Some("provider")));

        let unknown = UsageDetail { so_far: TurnUsage { output: 10, ..Default::default() }, ..Default::default() };
        let live = TurnLive::from_detail(&tag(), &unknown, 0, 1);
        assert_eq!((live.cost_usd, live.cost_basis), (None, None));
        assert_eq!((live.context_window, live.context_pct, live.output_tps), (None, None, None));
        let mut zero = detail();
        zero.context_window = Some(0);
        zero.catalog_cost_usd = Some(f64::NAN);
        let live = TurnLive::from_detail(&tag(), &zero, 0, 1);
        assert_eq!((live.context_window, live.context_pct, live.cost_usd, live.cost_basis), (None, None, None, None));
    }

    #[test]
    fn turn_usage_reads_back_and_detail_round_trips() {
        let e = RuntimeEvent::TurnLive(Box::new(TurnLive::from_detail(&tag(), &detail(), 1, 2)));
        let back: RuntimeEvent = serde_json::from_value(serde_json::to_value(&e).unwrap()).unwrap();
        assert_eq!(back, e);
        let d = RuntimeEvent::UsageDetail(Box::new(detail()));
        let back: RuntimeEvent = serde_json::from_value(serde_json::to_value(&d).unwrap()).unwrap();
        assert_eq!(back, d);
    }
}

#[cfg(test)]
mod goal_draft_failed_wire_tests {
    use super::RuntimeEvent;
    use serde_json::json;

    #[test]
    fn a_failed_draft_names_its_bot_on_the_wire() {
        let e = RuntimeEvent::GoalDraftFailed { space_id: "spc_a".into(), kwant_id: "k1".into(), reason: "no checks".into() };
        let wire = e.to_wire();
        assert_eq!(wire["type"], "goal_draft_failed");
        assert_eq!(wire["kwant_id"], json!("k1"), "the bot sits beside `type`");
        assert_eq!(wire["data"], json!({"space_id": "spc_a", "kwant_id": "k1", "reason": "no checks"}), "`data` keeps its shape");
    }
}
