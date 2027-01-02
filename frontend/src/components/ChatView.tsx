import React, { Fragment, Suspense, useState, useRef, useEffect, useLayoutEffect, useMemo, useCallback, useSyncExternalStore } from 'react';
import { Message } from './Message';
import type { PlainError } from '../plainWords';
import { parseWatchMeta, type WatchMeta } from '../missionWatch';
import { flushSync } from 'react-dom';
import { useHeaderFit } from '../headerFit';
import { useHosted } from '../hosted';
import { createStreamText, useStreamPart, useStreamThinking, useStreamWriting, type StreamText, type StreamView } from '../streamText';
import { queuedText } from '../claudeVm';
import { stepsWho } from '../toolLabel';
import { QueuedBeside } from './QueuedBeside';
import { WaitingBanner } from './WaitingBanner';
import { StripAside, type NeedsYouStripProps } from './NeedsYouStrip';
import { answerPlaceholder, bannerYieldsToStrip, isTeamTurn, onlyAskOpen, turnRail, waitingStopLabel } from '../waitingState';
import type { SwitchEntry } from '../watchLive';
import { emptyTrialReplyLine, trialCardsAfter, trialOf } from '../showOnce';
import { parsePick } from '../engines';
import { onContinuity } from '../continuity';
import { TrialWaitsCard } from './SkillsPanel';
import { agentSenderLabel, messageAbout, otherSenderLabel, senderLetter } from '../agentConnections';
import { ArrowDown, ArrowUp, AtSign, Paperclip, Sparkles, ChevronDown, ChevronRight, Check, ChevronLeft, User, Users, Square, Settings2, Folder, GitBranch, Pencil, Pin, Monitor, CircleSlash, PanelRight } from 'lucide-react';
import { ModernAvatar, creatureFor, useKwantWorking, useModelBadge } from './ModernAvatar';
import { StatusLine } from './StatusLine';
import { headStatusLine, statusLineText, type CardLine, type StatusLineValue } from '../statusLine';
import { replyThreadStyle } from './replyThread';
import { botLooksRev, subscribeBotLooks } from '../botLooks';
import { WorkingAvatar } from './WorkingAvatar';
import { ChannelHome } from './ChannelHome';
import { BotHome } from './BotHome';
import { accountCardShows } from '../firstScreen';
import { ChatHome, answerTarget, goodAt, recipientsOf, teamAnswerLine } from '../botHome';
import { moodNoticed } from '../kwantMood';
import { perkBot } from '../avatarLife';
import { newestReplyIds } from '../avatarFaces';
import { ComposerPlusMenu } from './ComposerPlusMenu';
import { PHONE_QUERY, SM_QUERY, TOUCH_QUERY } from '../layout';
import { useLowView, useMedia } from '../useMedia';
import { accountNeededPlaceholder, answersChip, composerNeedsRows, composerStacked, fitPlaceholder, hintLearned, hintLineShows, keyboardMode, markHintLearned, measureText16, phonePlaceholder, suggestedShows } from '../composer';
import { ModernApprovalCard, PendingApproval, approvalAction } from './ModernApprovalCard';
import { placeSettled } from '../settledPlace';
import { deskGuestOf, deskHandoff, deskSentTo } from '../deskThread';
import { DeskHandoffChip, DeskReplyComposer, DeskSentRow, useDeskThread } from './DeskReplyComposer';
import { MentionPopover, MentionItem } from './MentionPopover';
import { mentionHandle } from '../mentionHandle';
import { isTyped, matchesTyped, nameAtStart, nameBeingTyped, splitAtNames } from '../atNames';
import { MarkdownRenderer } from './MarkdownRenderer';
import { BubbleFold } from './BubbleFold';
import { StreamMarkdown } from './StreamMarkdown';
import { ToolCallsList } from './ToolCallsList';
import { useMoreDetail } from '../moreDetail';
import { localClock } from '../clock';
import { VirtualMachinePane, TerminalLogEntry, chosenPaneTab, useNarrow as usePaneNarrow } from './VirtualMachinePane';
import { Panel } from './Panel';
import { PageViewer, type ViewedPage } from './PageViewer';
import { PanelFiles, PanelSideTasks, type PanelSideTasksProps } from './PanelTabs';
import { PanelTools, type PanelToolsProps } from './PanelTools';
import { PanelTab, PanelView, chatFiles, chosenPanelView, rememberPanelView, saveChatHidden, savedChatHidden, shownTab, toolLog } from '../panel';
import { playSfx } from '../audio/chiptune';
import { groupDiscussionThreads, stripDiscussionMarkers } from '../discussionThreads';
import { PinnedInstructions, PinnedItem } from './Instructions';
import { DelegationMeta, notStartedReason, parseDelegationMeta } from '../threads';
import { QuestionMeta, answerCardId, foldedAnswerIds, foldedAnswerTexts, parseMetaObject, parseQuestionMeta } from '../questions';
import { fromTelegram, sentToTelegram } from '../telegram';
import { AllowedFromTelegram, AllowedInApp, DeniedInApp, ViaTelegram } from './TelegramMarks';
import { RefusedCustomerCall } from './RefusedCustomerCall';
import { HumanStep, HumanStepClosedNote, HumanStepMeta, closedReasonLine, parseHumanStepClosedNote, parseHumanStepMeta, withClosedNote } from '../humanSteps';
import { HumanStepClosedLine } from './HumanStepCard';
import { LiveActivity, foldLiveSteps, hasThinkingText, parseActivityMeta } from '../activity';
import { focusLost } from '../liveStepsKeep';
import { LiveActivityList, SavedActivityList } from './ActivityList';
import { BrowsedChip } from './BrowsedChip';
import { pagesOfReply, type ReplyPage } from '../browserPages';
import { ReplyCheckLine } from './ReplyCheckLine';
import { replyOutcome } from '../replyOutcome';
import { effortWords, isCliRunLine } from '../reasoningEcho';
import { FailoverNote, MessageTime, REPLY_NAME, REPLY_NAME_LINE_LIVE_HEIGHT, ReplyMeta, replyNameLine } from './ReplyMeta';
import { assignSwitchNotes, liveSwitchNote, type SwitchNote } from '../failoverNotes';
import { savedFailoverHandoff, savedFailoverNotice } from '../failover';
import { SuggestionMeta, parseSuggestionMeta } from '../mcpSuggestions';
import { BotActionMeta, HireMeta, parseBotActionMeta, parseHireMeta } from '../botActions';
import { BotPlanMeta, parseBotPlanMeta } from '../botPlans';
import {
  AttachmentRef,
  MAX_ATTACHMENTS,
  PendingUpload,
  UploadError,
  composerReady,
  filesFrom,
  isSharedFileMessage,
  parseAttachments,
  preflightFile,
  readyAttachments,
  uploadWithRetry,
  uploadRetryable,
  uploadSlotsLeft,
  pointPicks,
  ATTACH_TITLE,
} from '../attachments';
import type { Attachment } from '../attachments';
import { dropDraftUpload, patchDraftUpload, trackUpload, useComposerDraft } from '../composerDrafts';
import { newSendId } from '../sendOnce';
import type { PointSink } from './PointLayer';
import { DropRecipient, FOLDER_NOTE, dragHasFiles, dropAnnouncement, dropCard, leaveMs, modalOpen, previewDrag, splitDrop, windowDragWatch } from '../dragPreview';
import { DropBot, DropLayer, DropPhase } from './DropLayer';
import { EarlierCopies, FileTiles, KeepFilesChip, PointChip, UploadChip } from './Attachments';
import { KeepTarget, saysCantSeeFile } from '../keepFile';
import { arrangeSharedFiles, botDisplayName, botOf, madeWithCaption, shareInfo } from '../sharedFiles';
import { parseToolNoteMeta } from '../toolNotes';
import { parseStandingYesUsed } from '../standingYes';
import { TeamRuleMeta, parseTeamRule } from '../teamRules';
import { ToolFailureLine } from './ToolFailureLine';
import { parseToolFailureMeta } from '../toolFailures';
import { ToolNoteLine } from './ToolNoteLine';
import { StandingYesLine } from './StandingYesNote';
import { TeamRuleLine } from './TeamRules';
import { ranOnLabel } from '../engines';
import { replyCostWords, replyTokens } from '../modelUsage';
import { parseRoutingMeta, ranOnAccount } from '../spaces';
import { SetupNeededCard, newestSetupId, parseSetupMeta } from './SetupNeededCard';
import { ConnectionSuggestionMeta, parseConnectionMeta } from '../connectionSuggestions';
import { pickedLine, routeLineWhy, routeRole, routeWhyText } from '../routeReason';
import { guideAnswerOf } from '../guideAnswer';
import { GuideAnswerPieces, GuideRouteLine, GuideTag } from './GuideAnswer';
import { useInbox } from '../inboxStore';
import { doneItemsOf, doneOf, onlyNoteSteps } from '../replyDone';
import { parseToolCalls } from '../mcp';
import { APPROVE_TEXT, approveRowId, changePlaceholder, refocusAfterApprove } from '../approvalAsk';
import { DoneCheckLine } from './DoneMarker';
import { ApproveRow } from './ApproveRow';
import { CopyGhost } from './CopyGhost';
import { copyText } from '../copyText';
import { ContinuedLine, MessageMore, MessageMoreError } from './MessageMore';
import { ChatStartLine, EarlierButton, type EarlierState } from './ChatStart';
import { CONTINUE_LABEL, canContinueFrom } from '../continueChat';
import { RoutineRow } from './RoutineRow';
import { routineOf } from '../routineRow';
import { BudgetPausedNotice, ExpiredApprovalNotice, HandoffCappedNotice, InterruptedNotice, SystemNotice } from './SystemNotice';
import { chainBudgetApi, parseBudgetPaused, parseHandoffCapped } from '../chainBudget';
import { parseSpendStopped } from '../spendStop';
import { SpendStoppedNotice } from './SpendStop';
import { awayApi } from '../away';
import { NOT_NOW } from '../checkFirst';
import { parseBudgetNotice } from '../botBudget';
import { BudgetNotice, BudgetPausedBanner, useBudgets } from './BotBudget';
import { isSystemNotice, parseExpiredApproval, parseInterruption, retryTargets } from '../interruptions';
import { parseIsolationFailed, parseRequestLimit } from '../isolationNotice';
import { IsolationNotice, RequestLimitNotice } from './IsolationNotice';
import { IDEA_MAX, isIdeaCommand } from '../ideas';
import { ideaBlockedLine, ideaLength } from '../ideaShell';
import { JarIcon } from './JarIcon';
import { consultedNames, hideStreamingDecisions, messageDecisions, parseWorkAhead } from '../decideFirst';
import { approvalScrollAction, boxSettling, fullyVisible, streamView, holdPlaceBy, inputStopsFollowing, isAtBottom, isNearBottom, lazyRowsHold, movedByShrinking, nextFollowing, roomForCards, scrollIntent } from '../approvalVisibility';
import { HOLD_SETTLE_MS, approvalPillShows, isBlockedOnPerson, isolationCardAsks, replyPlaceholder, stripOnlyGaveUpNotice, stripStepsAside } from '../askHere';
import { DecidingLine, DecisionChips, WorkAheadBody } from './Proactive';
import { RouteChoiceMeta, parseRouteChoiceMeta, questionsOfReplies } from '../routeChoice';
import { SmartActionsSlot } from './results/SmartActions';
import { WorkingStrip } from './WorkingStrip';
import { ScrollRow } from './ScrollRow';
import { liveBubble, liveTurnStart, waitingOn } from '../workingStrip';
import { continuationOf, foldContinuations, showsGroup, type WorkingRow } from '../workingGroup';
import { WorkingGroup } from './WorkingGroup';
import { ContinuedHead, ContinuedPart } from './ContinuedPart';
import { COMPOSE_PREFILL_EVENT, withPrefill } from './results/SmartResult';
import { FilesPreviewOnly } from './results/Files';
import { ReactionButtons, ReplyButton, ReplyChip, ReplyQuote } from './MessageReactions';
import { replyRateable } from '../replyActions';
import { DictationAnnouncer, DictationLine, DictationSetupPopover, MicButton, useDictation } from './DictationMic';
import { ReactResult, Reaction, ReplyRef, botNameOf, excerptOf, questionMessageId, reactionOf, replyRefOf } from '../reactReply';
import type { FloorResolveOpts } from '../dev/types';
import { useAfterRender, useFocusAfterRender } from '../focusAfterRender';
import { StepsPathChip } from './StepsPathChip';
import type { FrameworkTeam } from './FrameworkSettings';
import { WorkTab } from './work/WorkTab';
import { WorkButton, WorkSheet } from './work/WorkSheet';
import { parsePlan, planCounts, workView } from './work/workModel';
import { chatWorkInput } from './work/chatWork';
import { onOpenWork, openWork } from './work/openWork';
import { PlannedLine } from './work/PlannedLine';
import { savedPlanCount } from './work/savedPlan';
import type { StripPlan } from './work/planLine';
import { StepsPath } from '../stepsPath';
import { lazyPreload } from '../lazyPreload';
import { catalogRowsOf, engineRows, modelChipLabel as chipLabelOf, preloadCatalog, replyModelName, subscribeCatalogRows, whenIdle } from '../modelPick';
import { type EngineInfo } from '../engines';
import { leaveToIme } from '../ime';
import { type Profile } from '../profiles';
import { REPLY_GRACE_MS, lastReplyId, removedWords, turnEndWords, type RemovedBot } from '../botRemoved';

// new-look-pickers (F, ui-perf budget): the big model picker (with the catalog) and the Skills sheet load on first
// open, in one chunk, which starts loading when the pointer or focus reaches a chip; the chips stay in the first load.
const loadPickers = () => import('./composerPickers');
const ModelPickerPanel = lazyPreload('modelPicker', () => loadPickers().then((m) => ({ default: m.ModelPickerPanel })));
const SkillsSheet = lazyPreload('skills', () => loadPickers().then((m) => ({ default: m.SkillsSheet })));
const warmPickers = () => {
  void ModelPickerPanel.preload();
  void SkillsSheet.preload();
};

// chat-scroll-holds-place: 33q's lazy rows only where they hold still (not WebKit, see lazyRowsHold).
const LAZY_ROWS = typeof navigator === 'undefined' || lazyRowsHold(navigator.userAgent);

/** new-look-composer C1: the gap between the last message and the floating composer's top edge. */
const STREAM_CLEAR = 16;

export interface ChatMessage {
  id: string;
  sender_role: 'user' | 'kwant' | 'system';
  sender_id: string;
  text: string;
  reasoning_content?: string | null;
  tool_calls?: string | null;
  tokens_used?: number;
  channel_id?: string | null;
  direct_kwant_id?: string | null;
  thread_id?: string | null;
  /** JSON string kwnt sets on messages it writes itself, e.g. delegation notes. */
  meta?: string | null;
  created_at?: string | null;
  /** Smart Results blocks for a bot reply; null or absent while the setting is off. */
  results?: unknown;
  /** The person's thumbs on a bot reply; absent on servers before reactions (read as none). */
  reaction?: Reaction | null;
  /** The message the person replied to; absent or null when it isn't a reply. */
  reply_to?: ReplyRef | null;
}

/** Extra details of a message being sent. */
export interface SendOptions {
  /** errors-once IR-03: the caller says the failure itself (a card's own line), so no "Message not sent." toast. */
  quiet?: boolean;
  /** The bot message this one replies to. */
  replyTo?: ChatMessage;
  /** The id this message goes out with; the same one when a failed send's text is sent again unchanged. Absent: a new one. */
  clientId?: string;
  /** steps-path-chip: the steps the person picked for this message; absent when the lead picks. */
  stepsPath?: 'all' | 'fewer';
  /** Retry: the person's last message again. The server refuses it while the chat asks to check a step first, and the app asks. */
  retry?: boolean;
  /** Retry above the message box: the "needs you" item it belongs to. If that was closed meanwhile, nothing is sent and the server's sentence comes back. */
  waitingId?: string;
  /** The person answered that question with Not now: nothing was sent, and that is no failure. */
  onNotNow?: () => void;
}

/** The open chat's turn is waiting for a free slot. */
export interface QueuedState {
  position: number | null;
  reason: 'agent_busy' | 'server_busy' | 'vm_busy';
  /** vm_busy only: how many replies run inside the VM at once. */
  slots?: number;
  speaker: string;
  /** The waiting turn, when known (keys the chips under a running reply). */
  turnId?: string;
  /** Under a running reply: the waiting turn is for a different bot than the one replying (a room), so the line leads with `speaker`. */
  named?: boolean;
}

/**
 * 33a: "Drafter wanted to run a command" for a kept approval line (app or Telegram): the card's own
 * "<Bot> wants to …" words (approvalAction), in the past.
 */
function approvalLead(a: PendingApproval): string {
  const d = (a.details ?? {}) as Record<string, unknown>;
  const who = typeof d.kwant_name === 'string' && d.kwant_name ? d.kwant_name : null;
  const action = approvalAction(a);
  return who ? `${who} wanted to ${action}` : `Wanted to ${action}`;
}

export interface DiscussionState {
  inProgress: boolean;
  teamId?: string;
  contextId?: string;
  teamName?: string;
  currentSpeaker?: string;
  currentTurn?: number;
  totalTurns?: number;
  /** 'handoff' when kwants pulled each other in with @mentions. */
  kind?: string;
  /** Who handed the current speaker the turn. */
  askedBy?: string;
  /** Team discussion phase of the current turn: 'open', 'reply' or 'summary'. */
  phase?: string;
}

export interface RoutingCandidate {
  id: string;
  name: string;
  title: string;
}

export interface RoutingState {
  phase: 'deciding' | 'decided';
  contextId?: string;
  candidates: RoutingCandidate[];
  kwantId?: string;
  kwantName?: string;
  kwantTitle?: string;
  reason?: string;
  mode?: 'direct' | 'discuss' | string;
  /** How many bots Laya chose from, and whether keyword matching stood in for her. */
  candidateCount?: number | null;
  fallback?: boolean;
  matchedTerms?: string[];
  /** How the bot was picked: by role, the team lead as fallback, keywords, or the only choice. */
  basis?: string;
}

// One reply row geometry, shared by the live row and the finished one (16a), so a reply lands without a shift:
// a 36 px avatar column from sm up, a 20 px avatar in the name line on phones, and the same bubble padding.
const REPLY_AVATAR = 36;
// chat-column-760: a log this wide has room for a reply's table or code to grow past the 896 px column
export const CHAT_WIDE_MIN = 1000;
export const chatWide = (logWidth: number) => logWidth >= CHAT_WIDE_MIN;

/** 23c: someone else's "user" message (a customer, a bot's chat-API post) gets their letter, never the person's avatar. */
function SenderLetter({ name }: { name: string }) {
  const letter = senderLetter(name);
  return (
    <span
      aria-hidden="true"
      data-sender-letter={letter}
      className="w-9 h-9 shrink-0 rounded-full bg-zinc-800 border border-zinc-700/60 text-zinc-200 text-ui font-semibold inline-flex items-center justify-center select-none"
    >
      {letter || <User size={16} className="text-zinc-400" />}
    </span>
  );
}
const REPLY_AVATAR_PHONE = 20;
const REPLY_BUBBLE = 'px-3.5 py-3 sm:p-5 rounded-2xl text-ui leading-relaxed shadow-sm w-full';
/** bubble-not-alert: a bot reply is text on the page with its creature thread; boxes are for yours, guests and status. */
const REPLY_PLAIN = 'kw-reply-plain text-ui leading-relaxed text-zinc-200 w-full';
// 25b: a customer's or a bot's chat-API message, on the left. Outline only: not yours (filled, lighter), not a bot reply (filled); never violet.
const OTHER_BUBBLE = 'bg-transparent text-zinc-200 rounded-tl-sm border border-zinc-700';

export interface ChatViewProps {
  /** away-p1b-move-ui: a moved space's turned-off composer, shown in place of the composer. */
  movedComposer?: React.ReactNode;
  /** archived-channel-quiet: the archived channel's line and Restore, in place of the composer. Given, the chat is
   * read-only: no Reply, Approve, Retry or Continue, and nothing can fill a composer that isn't there. Copy stays. */
  archivedBar?: React.ReactNode;
  /** new-look-layers 1a: the desktop status bar, drawn at the bottom of the main sheet under the chat column. */
  sheetTail?: React.ReactNode;
  /** kg5: the "?" that opens Pip about this chat (null without a guide). */
  helpButton?: React.ReactNode;
  /** new-look-monitor B2a: the "N working · View" pill, first in the header's right group (desktop only). */
  monitor?: React.ReactNode;
  /** kg5: the line under Pip's welcome: where Pip lives ("I’m the face in the rail." on a computer, the perch on the phone). */
  guideLiveLine?: string | null;
  /** kg6b: this space's guide (Pip) from GET /api/guide, for its tag, routing line and answer pieces. Null without one. */
  guideId?: string | null;
  /** kg1: given, the paperclip becomes "+" (Attach files, New pocket app) and this opens the gallery sheet. */
  onNewPocketApp?: () => void;
  /** Pocket kits this kwant can make, for the menu's teaser line. */
  pocketTeaser?: string;
  /** H3: a line under the person's held message ("Waiting for Juno: …", Try again), by message id. */
  heldNotes?: Record<string, React.ReactNode>;
  /**
   * The chat is mounted but covered by a page (Settings): it isn't a drop target, so a file drag
   * shows the "Open a chat" pill instead of a layer nobody can see (#478 L4).
   */
  dropOff?: boolean;
  title: string;
  subtitle: string;
  /** The open space, for "Message #general in Work" and Laya's lines. */
  spaceName?: string;
  /** Phones: back to the list. */
  onBack?: () => void;
  /** new-look-layers 1b: Show sidebar, the header's first button while the sidebar is folded (768 to 1279). */
  headerLead?: React.ReactNode;
  messages: ChatMessage[];
  /**
   * The open chat's streaming reply (14b): only the live reply's body subscribes to it, so a token never
   * re-renders this view or its finished messages. App passes this.
   */
  stream?: StreamText;
  /** Without `stream`: the streaming reply as plain props (tests, previews). */
  streamingText?: string;
  streamingThinking?: string;
  /** Tool approvals waiting in this chat, oldest first. */
  pendingApprovals: PendingApproval[];
  /** 0.8.0 B3: this bot's pre-push cards (Dev mode), shown above its approvals. */
  prepush?: React.ReactNode;
  /** Approvals answered in Telegram (G4), kept as a resolved row; `refused` marks a customer's call nobody allowed (22d). */
  settledApprovals?: (PendingApproval & { refused?: true; via?: 'app'; denied?: { reason: string | null } })[];
  isStreaming: boolean;
  streamingSpeakerName?: string;
  /** `attachments` are files already uploaded from the composer. */
  /** Resolves to false when the message couldn't be sent. */
  /** A string back is a `/idea` that didn't go in: the composer gets the text back with that line. */
  onSendMessage: (text: string, attachments: AttachmentRef[], opts?: SendOptions) => void | Promise<boolean | string | void>;
  /** errors-said-once PX-01: the last send in this chat that didn't go. Shown once, right above the composer. */
  sendFail?: PlainError | null;
  onDismissSendFail?: () => void;
  /** Whether the send with this id arrived after all and someone took it up; a new function whenever that may have changed. */
  sendTakenUp?: (clientId: string) => boolean;
  /** deleted-bot-says-so (#1814): this bot was deleted (another tab, the API). One calm line, composer read-only. */
  removed?: RemovedBot | null;
  /** Saves the person's thumbs on a bot reply; absent hides the thumbs. */
  onReact?: (msg: ChatMessage, reaction: Reaction | null) => Promise<ReactResult> | void;
  onResolveApproval: (id: string, decision: 'allow_once' | 'always_allow' | 'deny', opts?: FloorResolveOpts) => void;
  /** Lighter approvals part 4: the one-time "Ask only when risky" offer, under the approval cards. */
  approvalsTip?: React.ReactNode;
  kwants?: Array<{ id: string; name: string; title: string; avatar_sprite: string; preferred_model?: string; profile_id?: string | null }>;
  /** new-look-pickers (F): what can run, for the Model chip and the big model picker. Absent hides the Model chip. */
  engines?: EngineInfo[] | null;
  profiles?: Profile[];
  /** Saves a bot's model the way Edit bot does (preferred_model, and the account for a Custom API pick). */
  onSetBotModel?: (kwantId: string, value: string, accountId?: string) => void;
  teams?: Array<{ id: string; name: string; description?: string; member_kwants?: string[] }>;
  /** Prompts offered above an empty chat, made from who is in it; none hides the bar. */
  suggestions?: string[];
  /** What kind of chat this is, for the empty-chat home and the composer's "who answers" pill. */
  home?: ChatHome;
  discussionState?: DiscussionState;
  routingState?: RoutingState | null;
  onCancelDiscussion?: () => void;
  teamMembers?: Array<{ id: string; name: string; title: string; avatar_sprite: string }>;
  /** The team's lead, for the Answers chip's "<lead> leads" (composer-diet a). */
  teamLeadId?: string | null;
  /** steps-path-chip: the open team with its Framework fields; the chip shows when that Framework has two paths. */
  frameworkTeam?: FrameworkTeam | null;
  teamId?: string;
  teamName?: string;
  workspacePath?: string;
  repoUrl?: string;
  onManageTeam?: () => void;
  onEditKwant?: () => void;
  /** Open a bot's Skills tab (the trial card's Open in Skills, A29). */
  onOpenSkills?: (kwantId: string) => void;
  // Grok-style Sandbox VM Pane props
  isVmPaneOpen?: boolean;
  onToggleVmPane?: () => void;
  activeUrl?: string;
  pageTitle?: string;
  screenshotBase64?: string | null;
  isRunning?: boolean;
  browserError?: string | null;
  terminalLogs?: TerminalLogEntry[];
  onRefreshVm?: () => void;
  onRestartVm?: () => void;
  onNavigateVm?: (url: string, page?: string | null) => void;
  /** Some bot in the space runs without asking (the saved-passwords note). */
  vmApprovalsOff?: boolean;
  /** The CAPTCHA the open bot's browser waits on, and a counter that opens it to solve. */
  vmCaptchaStep?: HumanStep | null;
  /** The newest open step (any kind) holding this browser. */
  vmHumanStep?: HumanStep | null;
  /** W1: set while this chat's browser is active; the working strip offers Watch when the panel is closed. */
  onWatchBrowser?: () => void;
  /** W3: the panel's switcher between browsing chats. */
  vmSwitcher?: { entries: SwitchEntry[]; current: string; onPick: (owner: string) => void } | null;
  /** Answers that step as done from the browser; resolves to an error message on failure. */
  onVmStepDone?: (id: string) => Promise<string | void> | void;
  vmSolveRequest?: number;
  /** 0.9.3: show this page of the team's browser (a card's Sign in / Solve); `n` goes up per ask. */
  vmPagePick?: { page: string; n: number } | null;
  /** Bot names by id, for the pane's page strip. */
  vmBotNames?: Record<string, string>;
  /** Show it once: the single bot this chat's browser belongs to (absent in teams and channels). */
  vmShowOnceBot?: { id: string; name: string };
  /** 0.9.8 browser panel: this chat's browser owner has a turn running (Live / Browsing now). */
  vmRunning?: boolean;
  /** 0.9.8: the person opened the panel (a chip): opens it, or marks a panel the bot opened as theirs. */
  onVmOpenByPerson?: () => void;
  /** 0.9.8: the person used the panel, so it won't close itself. */
  onVmTouch?: () => void;
  /** 0.9.8: control and pending Point picks, which also keep it open. */
  onVmUsage?: (u: { control: boolean; pointPending: boolean }) => void;
  /** 0.9.8: the panel is playing its close animation. */
  vmClosing?: boolean;
  /** B2b: a bot opened the panel (its browser started): the desktop Panel shows Browser. */
  vmOpenedByBot?: boolean;
  /** B2b: the desktop Panel's Side tasks tab (a bot's chat only): the thread list, New, Stop and Archive. */
  sideTasks?: PanelSideTasksProps | null;
  /** B2c: the desktop Panel's Tools tab (a direct chat only): this bot's tool switches and servers. The log is built here. */
  panelTools?: Omit<PanelToolsProps, 'log' | 'onJump'> | null;
  /** Pinned team/channel instructions, shown collapsed above the messages. */
  pinned?: PinnedItem[];
  /** Opens the channel's instructions editor; only for channels. */
  onEditInstructions?: () => void;
  /**
   * Continue in a new chat from here (continueChat.ts): set only in a chat with one bot on a person's session.
   * Resolves to an error line when it failed; on success the app opens the new chat.
   */
  onContinueFrom?: (msg: ChatMessage) => Promise<string | void>;
  /** The open thread's kind ('chat' or 'delegation'); absent in the bot's main chat. */
  threadKind?: string | null;
  /**
   * failed-handoff-retry: in a hand-off's thread, the failed hand-off's board task; Retry reruns it, so the result goes
   * back to the chat that asked. Null when this thread has no failed hand-off with a task: its notices then offer no
   * Retry, since sending the message again here would rerun the helper without ever reaching the lead.
   */
  handOffTaskId?: string | null;
  /** errors-once IR-18: the strip here has the one Run again for a failed routine run, so notices offer no second Retry. */
  stripRetry?: boolean;
  /** The open thread's `created_by` and title: "pocket-guest" is a front desk guest's thread (its composer replies to the guest). */
  threadCreatedBy?: string | null;
  threadTitle?: string | null;
  /** A continued chat's quiet first line, linking back to the message it came from. */
  continuedFrom?: { text: string; onOpen: () => void } | null;
  /** Goes up when the composer should take focus (a new continued chat just opened). */
  focusComposerKey?: number;
  /** A message to scroll to and flash (from search). */
  highlightMessageId?: string | null;
  /** 22i: also ring what `highlightMessageId` lands on (a Needs-attention row's ask), like a pre-push card. */
  highlightRing?: boolean;
  /** 22i: the "Needs you" strip, right above the composer. */
  needsYouStrip?: React.ReactNode;
  /** 22i: the strip shows an ask here, so the working line drops its own "Answer ↑". */
  needsYouOpen?: boolean;
  /** thread-waiting-once: the bots with an open question on the Needs-you strip here (their ids). */
  stripQuestionBots?: string[];
  /** 29w: the strip's only ask is this chat's live approval, so it steps aside while that card's buttons are on screen. */
  stripOnlyApproval?: boolean;
  /**
   * errors-said-once B3 (Mira, fix 1): the strip's only ask is a push this pre-push card holds (its id), so the strip
   * steps aside while that card's button row is on screen, the same way as for an approval.
   */
  stripHoldCard?: string | null;
  /** Changes when that card's phase does, so its button row is measured again. */
  stripHoldKey?: string;
  /** 30a: the strip offers "Go to the approval" for a live approval here, so the "Approval waiting" pill steps aside. */
  stripHasApproval?: boolean;
  onHighlightDone?: () => void;
  /** Set while `messages` is an older window (a search hit beyond the latest page). */
  viewingHistory?: boolean;
  /** Leaves that window for the latest messages. */
  onJumpToLatest?: () => void;
  /** 33k: whether earlier messages exist ('more'), are loading, or the first message is shown ('start'). Unset: neither line. */
  earlier?: EarlierState;
  /** 33k: the start line's words ("Start of this conversation" in a thread); defaults to the direct-chat line. */
  startLabel?: string;
  /** 33k: loads the page before the first message and puts it in front of `messages`; true when messages came in front. */
  onLoadEarlier?: () => boolean | Promise<boolean>;
  /** Under the header: the bot's conversations and the open thread's controls. */
  subHeader?: React.ReactNode;
  /** Phone only: the header's second line in place of the subtitle (the thread picker in a bot's chat). */
  threadLine?: React.ReactNode;
  /** A note under the sub-header (the setup banner); hidden while `welcome` fills an empty chat. */
  notice?: React.ReactNode;
  /** Drawn in place of an empty chat (the first-run welcome). */
  welcome?: React.ReactNode;
  /** 0.7.7 T5: first in the message stream (a template team's Needs card); not a message. */
  topCard?: React.ReactNode;
  /** Next to the title, e.g. "Working on …" while the bot has background turns. */
  titleExtra?: React.ReactNode;
  /** Set while the open chat's turn waits in the queue. */
  queued?: QueuedState | null;
  /** P6: turns waiting behind the reply that runs in this chat, oldest first. Drawn under that reply. */
  queuedBeside?: QueuedState[];
  /** Draws a delegation note or result (messages with delegation `meta`). */
  renderDelegation?: (msg: ChatMessage, meta: DelegationMeta, flash: boolean, reasonBelow: boolean) => React.ReactNode;
  /** Draws a bot's question card (messages with `ask_user` meta). */
  renderQuestion?: (msg: ChatMessage, meta: QuestionMeta, flash: boolean) => React.ReactNode;
  /** Draws a bot's tool suggestion card (messages with `mcp_suggestion` meta). */
  renderMcpSuggestion?: (msg: ChatMessage, meta: SuggestionMeta, flash: boolean) => React.ReactNode;
  /** Draws a bot's offer to connect an app (message meta kind "connection_suggestion"). */
  renderConnectionSuggestion?: (msg: ChatMessage, meta: ConnectionSuggestionMeta, flash: boolean) => React.ReactNode;
  /** A change a bot made in the app (message meta kind "bot_action"). */
  renderBotAction?: (msg: ChatMessage, meta: BotActionMeta, flash: boolean) => React.ReactNode;
  /** kg6a: a bot's plan (`meta.kind` "bot_plan") as one card with Set it all up and Undo all. */
  renderBotPlan?: (msg: ChatMessage, meta: BotPlanMeta, flash: boolean) => React.ReactNode;
  /** 0.9.0 P5: a bot's tool-note line (meta kind "tool_note"); "See the note" opens it on Connections. */
  onOpenToolNote?: (noteId: string) => void;
  /** A team rule's line (meta kind "team_rule"); "See team rules" opens the list on the Memory tab. */
  onOpenTeamRules?: (meta: TeamRuleMeta) => void;
  /** 0.9.5: a connection-failure line's fix button (meta kind "tool_failure") opens Connections; 34h: on that row. */
  onOpenConnections?: (connectionId?: string) => void;
  /** A mission watcher's check report (message meta kind "watch"). */
  renderWatchReport?: (msg: ChatMessage, meta: WatchMeta, flash: boolean) => React.ReactNode;
  /** A bot's proposal to hire a new bot (message meta kind "hire_proposal"). */
  renderHire?: (msg: ChatMessage, meta: HireMeta, flash: boolean) => React.ReactNode;
  /** Laya's "Who should answer this?" card (message meta kind "route_choice"); `question` is the
   *  person's message it is about, when it's loaded. */
  renderRouteChoice?: (msg: ChatMessage, meta: RouteChoiceMeta, flash: boolean, question?: string) => React.ReactNode;
  /** Bots a routed reply can be sent to instead ("Wrong bot? Send to…"); empty hides it. */
  rerouteTargets?: Array<{ id: string; name: string; title: string }>;
  /** Teaches routing that `question` should have gone to `kwantId` and asks that bot now.
   *  Resolves to an error message on failure. */
  onSendToOtherBot?: (question: ChatMessage, kwantId: string) => Promise<string | void>;
  /** Opens Space settings → Apps & accounts (at one account when given); turns a "nothing can run" reply into a card with a button. */
  onOpenAccounts?: (profileId?: string) => void;
  /** team-card-says-why: each bot's rank 2 / rank 4 attention line (cardLines), for the team home's Stuck and Done cards. */
  cardLines?: Record<string, CardLine>;
  /** bot-row-followups: the open bot's status from its attention row (statusLine.ts attentionStatus), as its sidebar row says it. */
  headAttention?: StatusLineValue;
  /** The space's real id (spc_…): the dictation mic asks it whether it can turn speech into text. */
  spaceId?: string;
  /** A short notice at the corner of the window (dictation stopped because you left the chat). */
  onToast?: (title: string, detail?: string) => void;
  /** routine-row-opens-history: a routine row's History opens Routines on the routine with that name. */
  onOpenRoutineHistory?: (name: string) => void;
  /** Opens Settings › All spaces › Usage at the daily spending stop. */
  onOpenUsage?: () => void;
  /** Opens App settings at the Computer card, "Run Claude inside the VM" focused (isolation notices). */
  onOpenComputerSettings?: () => void;
  /** 0.9.5: the bot this 1:1 chat is with; its monthly-budget pause shows above the box. */
  budgetBotId?: string | null;
  /** 0.9.5: opens a bot's settings at its monthly budget, the first field focused. */
  onRaiseBudget?: (kwantId: string) => void;
  /** Opens Manage Team with its folder input focused (isolation notices 6 and 7). */
  onChangeTeamFolder?: (teamId: string) => void;
  /** Opens the named bot's Edit modal on Profile, where its AI is picked (notice 7). */
  onEditBot?: (botName: string) => void;
  /** Whether anything can run a bot in this space now (null while unknown). */
  canRun?: boolean | null;
  /** Whether Ollama answers now (null while unknown), for a bot's "Ollama isn't answering" card. */
  ollamaReady?: boolean | null;
  /** Checks the engines again, from that card's Re-check button. */
  onRecheckEngines?: () => void;
  recheckingEngines?: boolean;
  /** The open chat's turn is paused on a question: it is waiting for the person, not working. */
  awaitingAnswer?: boolean;
  /** …and the pause is a browser step (sign-in, CAPTCHA) rather than a question. */
  awaitingBrowser?: boolean;
  /** 0.9.55: the step wait is a Tools fix (with awaitingBrowser): Tools words instead of browser ones. */
  awaitingTools?: boolean;
  /** The bot whose question the open chat's turn waits on (its id and name), for the waiting banner. */
  awaitingBot?: { id: string; name: string } | null;
  /** The running reply's steps so far (thinking, tools, waits). */
  liveActivity?: LiveActivity | null;
  /** #1815: when the running turn started, from the server (/api/turns): the clock and the row's time survive a refresh. */
  liveSince?: string | null;
  /** #1815: the live connection to kwant is lost (the "Offline · reconnecting…" bar shows): Send waits, the text stays. */
  offline?: boolean;
  /** one-ask-one-reply F1 (#1808): every bot working in this chat, one row per turn. 2 or more draw the group card. */
  working?: WorkingRow[] | null;
  /** Turn ids whose Stop was pressed and that haven't ended yet ("Stopping…"). */
  workingStopping?: ReadonlySet<string>;
  /** Stops one working row's turn. */
  onStopTurn?: (row: WorkingRow) => void;
  /** The composer's "Stop all N" while the group card shows. */
  onStopAll?: () => void;
  /** 16b: the running turn double-checks another bot's work: its line and a way to the audited task. */
  liveAudit?: { line: string; short?: string; onOpenTask?: () => void } | null;
  /** Draws a bot's browser-step card (message meta kind "human_step"). */
  renderHumanStep?: (msg: ChatMessage, meta: HumanStepMeta, flash: boolean) => React.ReactNode;
  /** Changes when another chat opens, so the view jumps to its bottom. */
  contextKey?: string;
  /** Set while a held reply in this chat is being decided ("Team is deciding…"). */
  deciding?: { botName: string; consulted: string[] } | null;
  /** Change on a decision chip; resolves to an error message on failure. */
  onChangeDecision?: (msg: ChatMessage, index: number, picked: string) => Promise<string | void>;
  /** Quiet "answered on another account" lines, one per outage; each shows under that bot's name. */
  switchNotes?: SwitchNote[];
}

export const renderFormattedText = (text: string): React.ReactNode => {
  if (!text) return null;
  const parts = splitAtNames(text);
  return parts.map((part, index) => {
    if (index % 2) {
      return (
        <span
          key={index}
          className="inline-flex items-center px-1.5 py-0.5 rounded text-sky-400 bg-sky-500/10 font-medium text-meta border border-sky-500/20"
        >
          {part}
        </span>
      );
    }
    return part;
  });
};

/**
 * 36c router-one-line: who answers, as one quiet line. "✦ Sent to the team lead · Why · Who else" (name-once: the
 * reply header below names the bot; with no role it reads "Sent to Quant").
 * The short why shows inline from md up and behind "Why" on phones; "Change" opens the candidates in place.
 * The router's own name and its offline note never show here: Details (routeWhyText) and Settings keep them.
 */
export const LayaRoutingCard: React.FC<{ routing: RoutingState; spaceName?: string }> = ({ routing }) => {
  const [whyOpen, setWhyOpen] = useState(false);
  const [othersOpen, setOthersOpen] = useState(false);
  const deciding = routing.phase === 'deciding';
  const isDiscuss = routing.mode === 'discuss';
  const role = routeRole(routing);
  const why = routeLineWhy(routing);
  const others = routing.candidates;
  const ids = `kw-route-${routing.contextId ?? 'live'}`;
  const link =
    'inline-flex items-center min-h-[44px] -my-3 px-1.5 rounded-md text-sky-300 font-medium hover:text-sky-200 md:min-h-0 md:my-0 md:py-0.5 focus-visible:outline focus-visible:outline-2 focus-visible:outline-sky-400 focus-visible:outline-offset-2';

  return (
    <div className="flex flex-col items-start w-full pl-1 text-ui leading-5 text-zinc-400" data-route-line>
      <div className="flex items-center gap-x-2 gap-y-1 flex-wrap min-w-0" aria-live="polite">
        <Sparkles size={14} aria-hidden="true" className={`text-sky-300 flex-shrink-0 ${deciding ? 'motion-safe:animate-pulse' : ''}`} />
        {deciding ? (
          <span className="inline-flex items-center gap-1.5">
            <span>Choosing who answers</span>
            <span className="inline-flex gap-0.5" aria-hidden="true">
              {[0, 1, 2].map((i) => (
                <span key={i} className="w-1 h-1 rounded-full bg-sky-300 motion-safe:animate-bounce" style={{ animationDelay: `${i * 150}ms` }} />
              ))}
            </span>
          </span>
        ) : (
          <>
            <span className="min-w-0">
              {/* name-once (Oleks, Dec 19): the reply header right below names the bot, so with a role the line
                  says only the role ("Sent to the team lead"); with no role it keeps the name. A typed title's leading capital article is lowercased mid-sentence
                  ("Sent to the Team Lead", not "The Team Lead"; Mira's design check). A discussion keeps
                  its lead's name: several bots are in play. */}
              {isDiscuss ? 'Team discussion led by ' : 'Sent to '}
              {role && !isDiscuss ? (
                <b className="font-semibold text-zinc-200" data-route-role="">{/^(the|a|an|your)\s/i.test(role) ? role.replace(/^(The|A|An|Your)\s/, (m) => m.toLowerCase()) : `the ${role}`}</b>
              ) : (
                <b className="font-semibold text-zinc-200">{routing.kwantName}</b>
              )}
              {why && <span className="hidden md:inline"> · {why}</span>}
            </span>
            {why && (
              <button type="button" className={`${link} md:hidden`} aria-expanded={whyOpen} aria-controls={`${ids}-why`} onClick={() => setWhyOpen((o) => !o)}>
                Why
              </button>
            )}
            {others.length > 1 && (
              <button type="button" className={link} aria-expanded={othersOpen} aria-controls={`${ids}-others`} onClick={() => setOthersOpen((o) => !o)}>
                Who else
              </button>
            )}
          </>
        )}
      </div>
      {!deciding && why && whyOpen && (
        <p id={`${ids}-why`} className="md:hidden mt-1 pl-[22px] text-meta text-zinc-400 motion-safe:animate-[kw-opacity-in_160ms_ease-out_both]">
          {why}
        </p>
      )}
      {!deciding && othersOpen && others.length > 1 && (
        <div
          id={`${ids}-others`}
          role="group"
          aria-label="Who else could answer"
          className="mt-2 pl-[22px] flex flex-col gap-1.5 motion-safe:animate-[kw-opacity-in_160ms_ease-out_both]"
        >
          <div className="flex items-center gap-1.5 flex-wrap">
            {others.map((c) => {
              const chosen = c.id === routing.kwantId;
              return (
                <span
                  key={c.id}
                  title={c.title && c.title !== c.name ? `${c.name}, ${c.title}` : c.name}
                  className={`flex items-center gap-1.5 pl-0.5 pr-2.5 py-0.5 rounded-full border text-meta ${
                    chosen ? 'border-sky-400/60 bg-sky-500/20 text-sky-100' : 'border-transparent bg-transparent text-zinc-400 cursor-default'
                  }`}
                >
                  <ModernAvatar role={c.name} name={c.name} size={18} mood="idle" />
                  <span>{c.name}</span>
                  {chosen && <Check size={11} className="text-info" aria-label="answering" />}
                </span>
              );
            })}
          </div>
          <span className="text-meta text-zinc-400">After {routing.kwantName} replies, tap “Wrong bot?” in its Details to send your message to one of them.</span>
        </div>
      )}
    </div>
  );
};

/**
 * The live reply's words or thinking line (14b): the one place that re-renders with the stream, at most
 * once a frame. The finished messages around it never do. `onGrow` keeps the bottom pinned. Its markdown
 * renders a block at a time (15a, StreamMarkdown): only the open block at the end is parsed each frame.
 */
/** The words the live bubble shows from the raw stream: no reply markers, no decisions block being written. */
const shownWords = (text: string): string => hideStreamingDecisions(stripDiscussionMarkers(text));

const StreamPart = React.memo(function StreamPart({ stream, part, onGrow }: { stream: StreamText; part: keyof StreamView; onGrow: () => void }) {
  const streamingText = useStreamPart(stream, part);
  useEffect(onGrow, [streamingText, onGrow]);
  if (part === 'thinking') return <>{streamingText}</>;
  // 36d: the words stream under the scene (behind its hairline); the scene stays, so nothing holds its height.
  return <StreamMarkdown content={shownWords(streamingText)} />;
});

/** 33j: one empty list, so a chat without reroute targets doesn't hand the rows a new array on every render. */
const NO_REROUTE_TARGETS: Array<{ id: string; name: string; title: string }> = [];
/** 33j: likewise for kept approval lines, which the rows place among the messages (33a). */
const NO_SETTLED: NonNullable<ChatViewProps['settledApprovals']> = [];

/**
 * 33j: the loaded message rows, drawn by ChatView through a ref so a keystroke in the composer doesn't redraw them.
 * `deps` lists every ChatView value the rows read (directly or through the handlers they hold); the rows redraw
 * only when one of them changes. The composer's own state (its text, focus, dictation, uploads) is never in it.
 * A fragment: no box of its own, so the log's spacing and layout are as before.
 */
const MessageRows = React.memo(
  function MessageRows({ draw }: { draw: React.MutableRefObject<() => React.ReactNode>; deps: readonly unknown[] }) {
    return <>{draw.current()}</>;
  },
  (a, b) => a.draw === b.draw && a.deps.length === b.deps.length && a.deps.every((v, i) => Object.is(v, b.deps[i])),
);

// Rigel N2: the Solve and page-pick requests the Panel already showed Browser for. Module-wide like the pane's
// own handledSolve: ChatView remounts (a page like the Mission board and back), and the counters stay up.
let panelHandledSolve = 0;
let panelHandledPagePick = 0;

export const ChatView: React.FC<ChatViewProps> = ({
  movedComposer: movedBar,
  archivedBar,
  sheetTail,
  helpButton,
  monitor,
  guideLiveLine,
  guideId = null,
  onNewPocketApp,
  pocketTeaser,
  heldNotes,
  dropOff = false,
  title,
  subtitle,
  spaceName,
  onBack,
  headerLead,
  messages,
  stream: streamProp,
  streamingText: streamingTextProp = '',
  streamingThinking: streamingThinkingProp = '',
  pendingApprovals,
  prepush,
  approvalsTip,
  settledApprovals = NO_SETTLED,
  isStreaming,
  streamingSpeakerName,
  onSendMessage,
  sendFail,
  sendTakenUp,
  onDismissSendFail,
  removed = null,
  onReact,
  onResolveApproval,
  kwants: kwantsProp,
  teams: teamsProp,
  suggestions = [],
  home,
  discussionState,
  routingState,
  onCancelDiscussion,
  teamMembers,
  teamLeadId,
  frameworkTeam,
  teamId,
  teamName,
  workspacePath,
  repoUrl,
  onManageTeam,
  onEditKwant,
  onOpenSkills,
  engines: enginesProp,
  profiles: profilesProp,
  onSetBotModel,
  isVmPaneOpen,
  onToggleVmPane,
  activeUrl,
  pageTitle,
  screenshotBase64,
  isRunning = true,
  browserError,
  terminalLogs = [],
  onRefreshVm,
  onRestartVm,
  onNavigateVm,
  vmApprovalsOff,
  vmCaptchaStep,
  vmHumanStep,
  onWatchBrowser,
  vmSwitcher,
  onVmStepDone,
  vmSolveRequest,
  vmPagePick,
  vmBotNames,
  vmShowOnceBot,
  vmRunning = false,
  onVmOpenByPerson,
  onVmTouch,
  onVmUsage,
  vmClosing = false,
  vmOpenedByBot = false,
  sideTasks = null,
  panelTools = null,
  pinned = [],
  onEditInstructions,
  highlightMessageId,
  highlightRing,
  needsYouStrip,
  needsYouOpen,
  stripQuestionBots,
  stripOnlyApproval = false,
  stripHoldCard = null,
  stripHoldKey = '',
  stripHasApproval = false,
  onContinueFrom,
  threadKind,
  handOffTaskId = null,
  stripRetry = false,
  threadCreatedBy,
  threadTitle,
  continuedFrom,
  focusComposerKey,
  onHighlightDone,
  viewingHistory,
  onJumpToLatest,
  earlier,
  startLabel,
  onLoadEarlier,
  subHeader,
  threadLine,
  notice,
  welcome,
  topCard,
  titleExtra,
  queued,
  queuedBeside,
  renderDelegation,
  renderQuestion,
  switchNotes,
  renderMcpSuggestion,
  renderConnectionSuggestion,
  renderBotAction,
  renderBotPlan,
  onOpenToolNote,
  onOpenTeamRules,
  onOpenConnections,
  renderWatchReport,
  renderHire,
  renderRouteChoice,
  rerouteTargets = NO_REROUTE_TARGETS,
  onSendToOtherBot,
  onOpenAccounts,
  cardLines,
  headAttention,
  spaceId,
  onToast,
  onOpenRoutineHistory,
  onOpenUsage,
  onOpenComputerSettings,
  budgetBotId = null,
  onRaiseBudget,
  onChangeTeamFolder,
  onEditBot,
  canRun = null,
  ollamaReady = null,
  onRecheckEngines,
  recheckingEngines,
  awaitingAnswer,
  awaitingBrowser,
  awaitingTools,
  awaitingBot,
  liveActivity,
  liveSince,
  offline = false,
  working,
  workingStopping,
  onStopTurn,
  onStopAll,
  liveAudit,
  renderHumanStep,
  contextKey,
  deciding,
  onChangeDecision,
}) => {
  // archived-channel-quiet: read-only. `noRun` also covers a space where nothing can run.
  const archived = !!archivedBar;
  // Either one takes the composer's place.
  const movedComposer = archivedBar ?? movedBar;
  const noRun = canRun === false || archived;
  const archivedRef = useRef(archived);
  archivedRef.current = archived;
  const toastRef = useRef(onToast);
  toastRef.current = onToast;
  // A changed avatar look re-tints the reply bubbles, as it already redraws the avatars.
  useSyncExternalStore(subscribeBotLooks, botLooksRev, botLooksRev);
  const [internalIsVmPaneOpen, setInternalIsVmPaneOpen] = useState(false);
  const vmOpen = isVmPaneOpen !== undefined ? isVmPaneOpen : internalIsVmPaneOpen;
  const toggleVm = onToggleVmPane || (() => setInternalIsVmPaneOpen((prev) => !prev));
  // new-look B2b: on desktop the bot computer pane is the right Panel (tabs, width per space). Below 640 px the
  // pane stays the bottom sheet it is today until B3.
  const paneNarrow = usePaneNarrow();
  // new-look-composer C1: Hide chat gives the open Panel the whole width; the composer floats over it. Kept per space.
  const [chatHiddenKept, setChatHiddenKept] = useState(() => savedChatHidden(spaceId));
  useEffect(() => setChatHiddenKept(savedChatHidden(spaceId)), [spaceId]);
  const chatHidden = chatHiddenKept && !paneNarrow && vmOpen;
  const setChatHidden = (v: boolean) => {
    setChatHiddenKept(v);
    saveChatHidden(spaceId, v);
  };
  // Rigel N1: the Panel closed from outside (a bot's browser closing) clears Hide chat too, as Close does, so the
  // next Panel open (also one a bot makes) starts beside the chat. Only on open → closed: a reload starts closed.
  const vmWasOpen = useRef(vmOpen);
  useEffect(() => {
    if (vmWasOpen.current && !vmOpen && chatHiddenKept) setChatHidden(false);
    vmWasOpen.current = vmOpen;
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [vmOpen]);
  const panelToggle = useRef<HTMLButtonElement>(null);
  const [panelFocus, setPanelFocus] = useState(0);
  const [panelView, setPanelViewState] = useState<PanelView>(() => chosenPanelView(teamId, chosenPaneTab(teamId)));
  useEffect(() => setPanelViewState(chosenPanelView(teamId, chosenPaneTab(teamId))), [teamId]);
  const setPanelView = useCallback(
    (v: PanelView) => {
      rememberPanelView(teamId, v);
      setPanelViewState(v);
    },
    [teamId],
  );
  const panelTabs = useMemo<PanelTab[]>(() => {
    const tabs: PanelTab[] = ['work', 'browser', 'terminal', 'files'];
    if (sideTasks) tabs.push('sidetasks');
    if (panelTools) tabs.push('tools');
    return tabs;
  }, [!!sideTasks, !!panelTools]);
  const panelTab = shownTab(panelView.tab, panelTabs);
  // work-transparency slice 1: the Work tab (desktop Panel) and the phone's Work sheet read the same view.
  const workShown = paneNarrow ? false : vmOpen && panelTab === 'work';
  const [workSheetOpen, setWorkSheetOpen] = useState(false);
  const workBtn = useRef<HTMLButtonElement>(null);
  useEffect(() => setWorkSheetOpen(false), [contextKey]);
  useEffect(() => {
    if (!paneNarrow) setWorkSheetOpen(false);
  }, [paneNarrow]);
  // The bot of a 1:1 chat: its earlier plan carries over to a turn that doesn't change it (s1-contract.md §4).
  const workBotId = home?.kind === 'bot' ? home.bot?.id : undefined;
  // Replies may name their bot by name rather than id, and a room's live turn only has the speaker's name (F2).
  const workBotName = streamingSpeakerName || (home?.kind === 'bot' ? home.bot?.name : undefined);
  const work = useMemo(
    () => workView(chatWorkInput({ messages, live: liveActivity, streaming: isStreaming, liveBotId: workBotId, liveBotName: workBotName })),
    // Only while it is on screen: a hidden tab costs nothing per streamed event.
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [workShown || workSheetOpen ? messages : null, workShown || workSheetOpen ? liveActivity : null, isStreaming, workShown, workSheetOpen, workBotId, workBotName],
  );
  const openWorkHere = useCallback(() => {
    if (paneNarrow) {
      setWorkSheetOpen(true);
      return;
    }
    setPanelView({ tab: 'work', logins: false });
    if (!vmOpen) {
      setPanelFocus((n) => n + 1);
      toggleVm();
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [paneNarrow, vmOpen, setPanelView]);
  useEffect(() => onOpenWork(openWorkHere), [openWorkHere]);
  // Anything that asks for the page (a bot opening its browser, Solve, a card's Sign in) shows Browser
  const showBrowser = useCallback(() => setPanelViewState((v) => (v.tab === 'browser' ? v : { tab: 'browser', logins: false })), []);
  useEffect(() => {
    if (vmOpenedByBot) showBrowser();
  }, [vmOpenedByBot, showBrowser]);
  // Rigel N2: both are counters that stay up after one request, so a remount alone must not count as a new
  // one (the pane guards the same way with its handledSolve)
  useEffect(() => {
    if (!vmSolveRequest || vmSolveRequest <= panelHandledSolve) return;
    panelHandledSolve = vmSolveRequest;
    showBrowser();
  }, [vmSolveRequest, showBrowser]);
  useEffect(() => {
    if (!vmPagePick || vmPagePick.n <= panelHandledPagePick) return;
    panelHandledPagePick = vmPagePick.n;
    showBrowser();
  }, [vmPagePick, showBrowser]);

  // draft-stays-in-its-chat: the words and files belong to the open chat, and so do these setters.
  const composer = useComposerDraft(spaceId, contextKey);
  const { text: inputVal, uploads } = composer.draft;
  const { setText: setInputVal, setUploads } = composer;
  const [modelOpen, setModelOpen] = useState(false);
  const [skillsOpen, setSkillsOpen] = useState(false);
  // Once opened, each stays mounted (closed), so it keeps its state and the catalog is read once.
  const [modelSeen, setModelSeen] = useState(false);
  const [skillsSeen, setSkillsSeen] = useState(false);
  // Kept per space outside this view: the status bar names the bot's model from the same rows.
  const catalogRows = useSyncExternalStore(subscribeCatalogRows, () => catalogRowsOf(spaceId), () => null);
  // Up here because the rows read it too: on kwant Cloud a reply's Details call the AI "kwant AI" (rowDeps).
  const { hosted } = useHosted();
  // Declared up here and kept stable: renderMessage (Details' Ran on) reads it as well as the Model chip, and it is in rowDeps.
  const fallbackRows = useMemo(() => engineRows(enginesProp, profilesProp), [enginesProp, profilesProp]);
  // settings-model-name-match: the catalog's names reach the chip and the bar before the big picker is opened.
  // Read once per space, after first paint (ui-perf budget); without it the engines' names stay.
  useEffect(() => whenIdle(() => void preloadCatalog(spaceId)), [spaceId]);
  const focusAfterRender = useFocusAfterRender();
  // Phone (spec A1): keyboard mode while the composer has focus on a touch screen; the composer is two
  // rows while in use. Desktop never changes.
  const phone = useMedia(PHONE_QUERY);
  const touch = useMedia(TOUCH_QUERY);
  const low = useLowView();
  // 33q: a row draws only the avatar this width shows (gutter from `sm` up, name line below), not both behind CSS.
  const wideRows = useMedia(SM_QUERY);

  const [composerFocused, setComposerFocused] = useState(false);
  // 34c: a tap elsewhere takes the focus on its press (mousedown), and leaving keyboard mode reflows the chat (the
  // header grows, the thread bar comes back, the list pins to the bottom). Done inside the tap, that moved what the
  // finger pressed before the release, so the click hit something else ("Show details" took two taps). A blur during
  // a press leaves keyboard mode once that press is released (after its click); any other blur leaves at once.
  const pressingRef = useRef(false);
  const leaveAfterPressRef = useRef<(() => void) | null>(null);
  useEffect(() => {
    const down = () => { pressingRef.current = true; };
    const up = () => {
      pressingRef.current = false;
      const leave = leaveAfterPressRef.current;
      leaveAfterPressRef.current = null;
      // After the click this release sends, which comes in the same task.
      if (leave) window.setTimeout(leave, 0);
    };
    window.addEventListener('mousedown', down, true);
    window.addEventListener('mouseup', up, true);
    // A press that turns into a drag or a scroll never sends mouseup.
    window.addEventListener('dragstart', up, true);
    window.addEventListener('touchcancel', up, true);
    return () => {
      window.removeEventListener('mousedown', down, true);
      window.removeEventListener('mouseup', up, true);
      window.removeEventListener('dragstart', up, true);
      window.removeEventListener('touchcancel', up, true);
      leaveAfterPressRef.current = null;
    };
  }, []);
  const composerBlurred = () => {
    if (!pressingRef.current) {
      setComposerFocused(false);
      return;
    }
    leaveAfterPressRef.current = () => setComposerFocused(!!textareaRef.current && document.activeElement === textareaRef.current);
  };
  const composerFocusedIn = () => {
    leaveAfterPressRef.current = null;
    setComposerFocused(true);
  };
  const kbd = keyboardMode({ phone, touch, focused: composerFocused });
  const [fieldWidth, setFieldWidth] = useState(0);
  // composer-diet b: the hint line under the field is learned once; the first sent message puts it away for good.
  const [hintDone, setHintDone] = useState(hintLearned);
  const [uploadNote, setUploadNote] = useState<string | null>(null);
  const fileInputRef = useRef<HTMLInputElement>(null);
  // 0.8.0 drag and drop (Mira's design): the window knows a file drag is in it; this chat knows the
  // pointer is over its column (header, list and composer, not a side pane).
  const dragWatch = windowDragWatch();
  const winDrag = useSyncExternalStore(dragWatch.subscribe, dragWatch.get, dragWatch.get);
  useEffect(() => (dropOff ? undefined : dragWatch.registerChat()), [dragWatch, dropOff]);
  const overDepth = useRef(0);
  const [overChat, setOverChat] = useState(false);
  // The window watch renders the armed card at sync priority; the pane's own over/refused change has to
  // land in that same task, or the browser can paint one frame of "Drop here…" before the real card
  // (drag events are continuous priority, so a plain setState renders a scheduler task later).
  const overNow = useRef(false);
  const markOver = (v: boolean) => {
    if (overNow.current === v) return;
    overNow.current = v;
    flushSync(() => setOverChat(v));
  };
  const headerRef = useRef<HTMLDivElement>(null);
  useHeaderFit(headerRef);
  const columnRef = useRef<HTMLDivElement>(null);
  const composerWrapRef = useRef<HTMLDivElement>(null);
  const { byBot: budgetsByBot } = useBudgets();
  const chatBudget = budgetBotId ? budgetsByBot[budgetBotId] : undefined;
  // new-look-composer C1: the floating composer's height, measured; the stream is padded by it (plus STREAM_CLEAR),
  // so the last message never sits under the card. While the reader follows the bottom, a taller composer (a second
  // line, a reply chip, the Needs-you card) keeps the newest line in view.
  const [composerRoom, setComposerRoom] = useState(0);
  // Rigel F1: read by the approval check, whose closure can be older than the last measure.
  // What the composer covers now. The room is the same, except around a sealed box card (roomForCards).
  const composerRoomRef = useRef(0);
  useLayoutEffect(() => {
    const wrap = composerWrapRef.current;
    if (!wrap) return;
    const measure = () => {
      composerRoomRef.current = Math.ceil(wrap.offsetHeight);
      checkApprovalVisible('resize');
    };
    measure();
    if (typeof ResizeObserver === 'undefined') return;
    const ro = new ResizeObserver(measure);
    ro.observe(wrap);
    return () => ro.disconnect();
  }, []);
  const rootRef = useRef<HTMLDivElement>(null);
  // new-look-layers 1a: the status bar's height, so Hide chat's full-width Panel stops above it (--kw-tail-h).
  const tailRef = useRef<HTMLDivElement>(null);
  const [tailH, setTailH] = useState(0);
  useLayoutEffect(() => {
    const el = tailRef.current;
    if (!el || typeof ResizeObserver === 'undefined') return setTailH(0);
    const ro = new ResizeObserver(() => setTailH(Math.round(el.getBoundingClientRect().height)));
    ro.observe(el);
    return () => ro.disconnect();
  }, [!!sheetTail]);
  // Chips that came with the drop that just landed, by key, with their place in it (for the stagger).
  const [freshChips, setFreshChips] = useState<Record<string, number>>({});
  // The drop card's words for screen readers, and "3 files added for Frontend. Uploading." after a drop;
  // cleared shortly after so the same line can be read again.
  const [dropAnnounce, setDropAnnounce] = useState('');
  useEffect(() => {
    if (!dropAnnounce) return;
    const t = setTimeout(() => setDropAnnounce(''), 4000);
    return () => clearTimeout(t);
  }, [dropAnnounce]);
  const [openThoughts, setOpenThoughts] = useState<Record<string, boolean>>({});
  const [copiedId, setCopiedId] = useState<{ id: string; ok: boolean } | null>(null);
  const scrollRef = useRef<HTMLDivElement>(null);
  // chat-column-760 (#1816): the log's width, so a bot reply's wide table or code may grow past the chat column
  // (modern.css .kw-wide). Set on the element directly: no re-render on every resize.
  useLayoutEffect(() => {
    const el = scrollRef.current;
    if (!el || typeof ResizeObserver === 'undefined') return;
    const measure = () => {
      const w = el.clientWidth;
      el.style.setProperty('--kw-chat-room', `${w}px`);
      el.toggleAttribute('data-chat-wide', chatWide(w));
    };
    measure();
    const ro = new ResizeObserver(measure);
    // border box, not content box: above ~944 px the content box is always the column (the padding takes the rest),
    // so opening the Panel or resizing between two wide windows would never fire (QA D1).
    ro.observe(el, { box: 'border-box' });
    return () => ro.disconnect();
  }, []);
  const textareaRef = useRef<HTMLTextAreaElement>(null);
  // Dictation (design.md): the mic between @ and Send; one line at the top of the box says what's happening.
  const reducedMotion = useMedia('(prefers-reduced-motion: reduce)');
  const dict = useDictation({
    spaceId,
    chatKey: contextKey,
    phone,
    touch,
    value: inputVal,
    textareaRef,
    setValue: setInputVal,
    onToast: onToast ? (t) => onToast(t) : undefined,
  });
  // the-message-box-is-one-row-while-a-card-waits: under 400 px in view an approval's card gets the room of the second
  // row while the box is empty or holds one line. Words from the mic take the rows at once: its button keeps the focus.
  const hasContent = inputVal.length > 0 || uploads.length > 0;
  // `crampedIn`: where even "Write" had no room beside the buttons (Large text at 320 px). There the two rows stay.
  const [crampedIn, setCrampedIn] = useState('');
  const waits = phone && low && pendingApprovals.length > 0;
  const besideField = waits ? `${window.innerWidth} ${isStreaming} ${dict.view} ${document.documentElement.dataset.textSize}` : '';
  const tight = waits && crampedIn !== besideField;
  const [rows, setRows] = useState(hasContent);
  const needsRows = composerNeedsRows({
    had: rows,
    hasContent,
    tight,
    more: uploads.length > 0 || isIdeaCommand(inputVal) || dict.phase !== 'idle' || dict.line?.kind === 'added',
  });
  if (needsRows !== rows) setRows(needsRows);
  const oneRow = tight && !needsRows;
  // In one row with words in it, Send takes the mic's place and the two buttons left of it make room for the words.
  // Only where Send is drawn: not for a space, nor in a discussion, or Stop would slide under the finger on the mic.
  const oneRowWords = oneRow && inputVal.trim() !== '' && !(isStreaming && discussionState?.inProgress);
  const stacked = composerStacked({ phone, focused: composerFocused, hasContent, oneRow });

  // Fallback to fetch kwants and teams if not provided as props
  const [internalKwants, setInternalKwants] = useState<Array<{ id: string; name: string; title: string; avatar_sprite: string; preferred_model?: string; profile_id?: string | null }>>([]);
  const [internalTeams, setInternalTeams] = useState<Array<{ id: string; name: string; description?: string; member_kwants?: string[] }>>([]);

  useEffect(() => {
    if (!kwantsProp) {
      fetch('/api/kwants')
        .then((r) => (r.ok ? r.json() : []))
        .then((data) => setInternalKwants(data))
        .catch(() => {});
    }
  }, [kwantsProp]);

  useEffect(() => {
    if (!teamsProp) {
      fetch('/api/teams')
        .then((r) => (r.ok ? r.json() : []))
        .then((data) => setInternalTeams(data))
        .catch(() => {});
    }
  }, [teamsProp]);

  const activeKwants = kwantsProp || internalKwants;
  // Every bot a message here can come from: names and ids resolve against these, never the chat title (P4).
  // desk-host-reply-composer: a front desk guest's thread replies to the guest, never to the bot.
  const deskGuest = useMemo(() => deskGuestOf(threadCreatedBy, messages, threadTitle), [threadCreatedBy, messages, threadTitle]);
  const desk = useDeskThread(deskGuest, messages.length);
  const deskBot = (home?.kind === 'bot' ? home.bot?.name : undefined) ?? title;
  // keep-file-for-bot: a chat file the person keeps goes to this space's documents; the label names this
  // chat's bot (a bot chat or its thread), or "your bots" in a channel or team chat.
  const keepBot = home?.kind === 'bot' ? home.bot?.name ?? null : null;
  const keepTarget = useMemo<KeepTarget | undefined>(() => (spaceId ? { space: spaceId, bot: keepBot } : undefined), [spaceId, keepBot]);
  const knownBots = useMemo(() => {
    const all: Array<{ id: string; name: string; avatar_sprite?: string }> = [...activeKwants, ...(teamMembers ?? [])];
    if (home?.kind === 'bot' && home.bot) all.push({ id: home.bot.id, name: home.bot.name, avatar_sprite: home.bot.avatar_sprite });
    return all;
  }, [activeKwants, teamMembers, home]);
  // B2b Panel › Files: the files FileTiles show in this chat, newest first
  const panelFiles = useMemo(() => chatFiles(messages, (m) => botDisplayName(m.sender_id ?? undefined, knownBots)), [messages, knownBots]);
  // a-bots-website-can-be-looked-at: the page that is open. Held here, not on its card: a card moves under its bot's
  // reply when that lands, and the window would close while somebody reads the page.
  const [viewedPage, setViewedPage] = useState<ViewedPage | null>(null);
  useEffect(() => setViewedPage(null), [contextKey]);
  const viewPage = (file: ViewedPage['file'], senderId: string | undefined) => {
    const bot = botOf(senderId, knownBots);
    setViewedPage({ file, by: { name: botDisplayName(senderId, knownBots), role: bot ? knownBots.find((b) => b.id === bot.id)?.avatar_sprite || bot.name : title, kwantId: bot?.id } });
  };
  const panelToolLog = useMemo(() => (panelTools ? toolLog(messages) : []), [messages, !!panelTools]);

  // ---------- 0.9.8 browser panel (design browser-panel/design.md A, B) ----------
  // The trail the panel shows: the reply whose chip was tapped; else the running turn's; else the newest reply that browsed.
  const [trailFrom, setTrailFrom] = useState<string | null>(null);
  const liveTurnId = liveActivity?.turnId ?? null;
  useEffect(() => {
    // A new turn browses: the panel follows it, not an older chip's reply
    if (liveTurnId) setTrailFrom(null);
  }, [liveTurnId]);

  // live-steps-keep-open: the running turn's Steps toggle is kept here, per turn, so it survives the live row changing
  // form (the steps card while the turn waits on the person, the working scene once it works or writes: each a fresh
  // component) and carries into the landed reply. `before`: the messages on screen when the turn began; its reply is
  // the first message with steps from the bot that was working, below all of them (history that loads in above never
  // counts). `chat`: a turn's toggle never opens a reply in another chat. `landed`: that reply's id, latched once found;
  // `done`: no more looking (it landed, or the turn ended with no reply).
  const [liveSteps, setLiveSteps] = useState<{ turn: string; chat?: string; before: ReadonlySet<string>; open: boolean; landed?: string; done?: boolean } | null>(null);
  const liveStepsFocused = useRef(false);
  useEffect(() => {
    if (!liveTurnId || liveSteps?.turn === liveTurnId) return;
    setLiveSteps({ turn: liveTurnId, chat: contextKey, before: new Set(messages.map((x) => x.id)), open: false });
    liveStepsFocused.current = false;
  }, [liveTurnId]); // eslint-disable-line react-hooks/exhaustive-deps
  const liveKeep = useMemo(
    () =>
      liveTurnId
        ? {
            open: liveSteps?.turn === liveTurnId && liveSteps.open,
            setOpen: (open: boolean) => setLiveSteps((st) => (st && st.turn === liveTurnId ? { ...st, open } : st)),
            focused: liveStepsFocused,
          }
        : undefined,
    [liveTurnId, liveSteps],
  );
  const liveSpeaker = streamingSpeakerName || title;
  // Who the live row shows: the current speaker in a discussion, else the replying bot.
  const liveName = discussionState?.inProgress && discussionState.currentSpeaker ? discussionState.currentSpeaker : liveSpeaker;
  // Who the turn's reply comes from: the bot named as speaking while it was live (never the chat's title; no name
  // known matches any bot).
  const liveStepsWho = useRef('');
  if (liveTurnId) liveStepsWho.current = (discussionState?.inProgress && discussionState.currentSpeaker) || streamingSpeakerName || '';
  const landedSteps = useMemo(() => {
    if (!liveSteps || liveSteps.chat !== contextKey) return null;
    if (liveSteps.landed) return { id: liveSteps.landed, open: liveSteps.open };
    if (liveSteps.done) return null;
    let from = 0;
    messages.forEach((x, i) => { if (liveSteps.before.has(x.id)) from = i + 1; });
    const who = liveStepsWho.current;
    const m = messages
      .slice(from)
      .find((x) => x.sender_role === 'kwant' && !liveSteps.before.has(x.id) && !!parseActivityMeta(x.meta) && (!who || botDisplayName(x.sender_id, knownBots) === who));
    return m ? { id: m.id, open: liveSteps.open } : null;
  }, [liveSteps, messages, contextKey, knownBots]);
  // Latch the landed reply once, so later loads never move it; a turn that ends with no reply stops looking, and its
  // focus note goes (a reply that lands minutes later never takes focus).
  useEffect(() => {
    if (!liveSteps || liveSteps.done) return;
    if (landedSteps) setLiveSteps((st) => (st && st.turn === liveSteps.turn ? { ...st, landed: landedSteps.id, done: true } : st));
    else if (!liveTurnId && !isStreaming) {
      liveStepsFocused.current = false;
      setLiveSteps((st) => (st && st.turn === liveSteps.turn ? { ...st, done: true } : st));
    }
  });
  // Focus follows only when the live toggle had it as the live row left (focus fell to the page), and only once:
  // to the landed steps row when it lands open, else to its Details, where the steps now are.
  useLayoutEffect(() => {
    if (!liveStepsFocused.current || !landedSteps) return;
    liveStepsFocused.current = false;
    if (!focusLost()) return;
    const row = Array.from(scrollRef.current?.querySelectorAll('[data-message-id]') ?? []).find((r) => r.getAttribute('data-message-id') === landedSteps.id);
    const steps = landedSteps.open ? row?.querySelector('[data-steps-summary]')?.closest('button') : null;
    (steps ?? row?.querySelector<HTMLElement>('[data-details-toggle]'))?.focus({ preventScroll: true });
  });
  // The live reply's creature thread wears the live avatar's colour from its first frame (same args as that ModernAvatar).
  const liveThread = replyThreadStyle(creatureFor(liveName, liveName).body);
  // 36a: who the live steps' words name; never the team or room chat's title (stepsWho).
  const stepsName = stepsWho({
    discussing: discussionState?.inProgress,
    currentSpeaker: discussionState?.currentSpeaker,
    streamingSpeakerName,
    title,
    direct: home?.kind === 'bot',
  });
  const livePages = useMemo(() => pagesOfReply(liveActivity?.steps), [liveActivity?.steps]);
  const savedTrail = useMemo((): { id: string; bot: string; pages: ReplyPage[] } | null => {
    const from = (m: ChatMessage) => {
      if (m.sender_role !== 'kwant' || !m.meta) return null;
      const pages = pagesOfReply(parseActivityMeta(m.meta)?.steps);
      return pages.length ? { id: m.id, bot: botDisplayName(m.sender_id, knownBots), pages } : null;
    };
    if (trailFrom) {
      const m = messages.find((x) => x.id === trailFrom);
      const t = m && from(m);
      if (t) return t;
    }
    for (let i = messages.length - 1; i >= 0; i--) {
      const t = from(messages[i]);
      if (t) return t;
    }
    return null;
  }, [messages, trailFrom, knownBots]);
  const showLiveTrail = !trailFrom && livePages.length > 0;
  const paneTrail = showLiveTrail ? livePages : savedTrail?.pages ?? [];
  const paneBot = showLiveTrail ? liveSpeaker : savedTrail?.bot ?? (home?.kind === 'bot' ? home.bot?.name ?? null : null);
  // "Finished 10:46 PM": when this chat's turn ended here, else the newest page of the shown trail
  const [endedAt, setEndedAt] = useState<string | null>(null);
  const wasRunning = useRef(vmRunning);
  useEffect(() => {
    if (wasRunning.current && !vmRunning) setEndedAt(new Date().toISOString());
    wasRunning.current = vmRunning;
  }, [vmRunning]);
  useEffect(() => setEndedAt(null), [teamId]);
  const paneFinishedAt = trailFrom ? paneTrail[0]?.at ?? null : endedAt ?? paneTrail[0]?.at ?? null;
  const openBrowserFor = (msgId: string | null) => {
    playSfx('click');
    setTrailFrom(msgId);
    showBrowser();
    if (onVmOpenByPerson) onVmOpenByPerson();
    else if (!vmOpen) toggleVm();
  };
  // Each routed reply's question: the person's latest saved message before it ("Wrong bot?").
  const questionOf = useMemo(() => questionsOfReplies(messages), [messages]);
  const activeTeams = teamsProp || internalTeams;

  const mentionItems: MentionItem[] = [
    ...activeKwants.map((k) => ({
      type: 'kwant' as const,
      id: k.id,
      name: k.name,
      handle: mentionHandle(k.name),
      title: k.title,
      goodAt: goodAt(k),
      avatar_sprite: k.avatar_sprite,
    })),
    ...activeTeams.map((t) => ({
      type: 'team' as const,
      id: t.id,
      name: t.name,
      title: t.description || 'Team',
      memberCount: t.member_kwants?.length || 0,
    })),
  ];

  const [mentionQuery, setMentionQuery] = useState<string | null>(null);
  const [mentionStartIndex, setMentionStartIndex] = useState<number>(-1);
  const [selectedIndex, setSelectedIndex] = useState(0);
  // composer-diet a: the "@" the Answers chip typed, and how its list closed (see answersChipTap).
  const chipUndo = useRef<{ before: string; after: string } | null>(null);
  const chipClose = useRef<'pick' | 'dismiss' | null>(null);

  // `composing`: a dead key waits for its letter (´ before é), so the list stays open meanwhile.
  const checkMention = (text: string, cursorPos: number | null, composing = false) => {
    if (cursorPos === null || cursorPos === undefined) {
      setMentionQuery(null);
      setMentionStartIndex(-1);
      return;
    }
    const textBeforeCursor = text.slice(0, cursorPos);
    const query = nameBeingTyped(textBeforeCursor, composing);
    if (query !== null) {
      const atIndex = textBeforeCursor.lastIndexOf('@');
      setMentionQuery(query);
      setMentionStartIndex(atIndex);
    } else {
      setMentionQuery(null);
      setMentionStartIndex(-1);
    }
  };

  const matchingItems = mentionQuery !== null
    ? mentionItems.filter((item) => matchesTyped(mentionQuery, item, [item.title ?? '', ...(item.goodAt ?? [])]))
    : [];

  const isMentionOpen = mentionQuery !== null && matchingItems.length > 0;
  const safeSelectedIndex = Math.min(
    selectedIndex,
    Math.max(0, matchingItems.length - 1)
  );

  useEffect(() => {
    setSelectedIndex(0);
  }, [mentionQuery]);

  const afterRender = useAfterRender();
  // QA F1: a slow send that fails after the person moved to another chat must not put its text into that chat.
  const contextKeyRef = useRef(contextKey);
  contextKeyRef.current = contextKey;
  // Gone from the page, no chat is open here: a send that fails after that only gives its draft back.
  useLayoutEffect(() => {
    contextKeyRef.current = contextKey;
    return () => {
      contextKeyRef.current = undefined;
    };
  }, [contextKey]);
  const handleSelectMention = (item: MentionItem) => {
    if (mentionStartIndex < 0) return;
    const cursorPos = textareaRef.current?.selectionStart ?? inputVal.length;
    const textBefore = inputVal.slice(0, mentionStartIndex);
    const textAfter = inputVal.slice(cursorPos);
    chipClose.current = 'pick';
    const mentionText = `@${item.handle ?? item.name} `;
    const newVal = `${textBefore}${mentionText}${textAfter}`;
    setInputVal(newVal);
    setMentionQuery(null);
    setMentionStartIndex(-1);

    const nextCursor = mentionStartIndex + mentionText.length;
    // After the render that shows the new text, so the caret and the height are set on it.
    afterRender(() => {
      if (textareaRef.current) {
        textareaRef.current.focus();
        textareaRef.current.setSelectionRange(nextCursor, nextCursor);
        textareaRef.current.style.height = 'auto';
        textareaRef.current.style.height = `${Math.min(textareaRef.current.scrollHeight, 160)}px`;
      }
    });
  };

  // Follow new tokens only while the reader is at the bottom; scrolling up to read stays put.
  const stickRef = useRef(true);
  // The streaming reply (14b). Given as props instead of a store, those props feed a store of this view's own.
  const [propStream] = useState(() => createStreamText({ text: streamingTextProp, thinking: streamingThinkingProp }));
  const stream = streamProp ?? propStream;
  useLayoutEffect(() => {
    if (!streamProp) propStream.show({ text: streamingTextProp, thinking: streamingThinkingProp });
  }, [streamProp, propStream, streamingTextProp, streamingThinkingProp]);
  // Whether the reply is writing (has words) or thinking (has a thinking line) yet; each flips once per reply.
  // The words themselves reach StreamPart alone. 32e: words the bubble would show, so the working scene stays
  // while the text is only a marker or a held decision, instead of an empty bubble.
  const writing = useStreamWriting(stream, shownWords) || (!streamProp && !!shownWords(streamingTextProp).trim());
  const thinking = useStreamThinking(stream) || (!streamProp && !!streamingThinkingProp);
  const replyStreamsRef = useRef(false);
  replyStreamsRef.current = writing || thinking;
  const lastScrollTopRef = useRef(0);
  // The chat's box (width x height), looked at when it scrolls or changes size. A scroll that comes with another box, or
  // while its rows still settle, is the resize's, unless a jump runs: a search hit's jump stops following by its own scroll.
  const boxOf = (el: HTMLElement) => `${el.clientWidth}x${el.clientHeight}`;
  const boxRef = useRef(boxSettling());
  // The empty chat's home and Get started open at their top: on a phone both are taller than the screen, and their heads come first (13d, 29u).
  const homeShowingRef = useRef(false);
  const pinToBottom = (el: HTMLDivElement) => {
    el.scrollTop = homeShowingRef.current ? 0 : el.scrollHeight;
    lastScrollTopRef.current = el.scrollTop;
    lastHeightRef.current = el.scrollHeight;
  };
  /** Follows the newest message, unless the person reads further up. A jump on its way goes first: pinning would stop
   *  its scroll. One whose message was on screen anyway gives way to something new (a card, a message, a taller field);
   *  a row settling or a streamed word (`small`) waits for it, and so does all else while a reply streams in: the
   *  reader tapped to leave it. */
  const keepFollowing = (small = false) => {
    if (!scrollRef.current || !stickRef.current) return;
    if (jumpingRef.current) {
      if (small || jumpTravelsRef.current || replyStreamsRef.current) return;
      jumpEndRef.current?.();
    }
    pinToBottom(scrollRef.current);
  };
  // The chat's height when it last scrolled: a view that moves up as the chat gets shorter wasn't scrolled by anyone.
  const lastHeightRef = useRef(0);
  // C1: the composer grew or shrank (its room is the stream's bottom padding): keep following the bottom.
  useLayoutEffect(() => {
    keepFollowing();
    checkApprovalVisible();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [composerRoom]);
  // chat-scroll-holds-place: while the person reads (not following), nothing but their own input moves the messages.
  // `userScrollAtRef`: when their last scrolling input came (wheel, touch, a scrolling key, a scrollbar drag); a scroll
  // event soon after it is theirs. `placeRef`: the message they're looking at (nearest the middle) and its offset.
  const userScrollAtRef = useRef(-Infinity);
  const scrollbarDragRef = useRef(false);
  const placeRef = useRef<{ row: Element; top: number; atScrollTop: number } | null>(null);
  const userScrolling = () => scrollbarDragRef.current || performance.now() - userScrollAtRef.current < 400;
  // When Tab was pressed, until the next key (Tab, then Enter, may open a panel). Focus it took into the chat moves the
  // view: the person's own move, never the resize's (see `boxRef`). Not in `userScrolling`: Tab never starts following.
  const tabAtRef = useRef(-Infinity);
  const tabbedInto = (el: HTMLElement) => performance.now() - tabAtRef.current < 400 && el.contains(document.activeElement);
  /** Takes the reader's place: the message row at the middle of the chat (a few points tried, rows have gaps). */
  const takePlace = () => {
    const el = scrollRef.current;
    // While earlier messages load, the reader keeps scrolling and rows keep settling: the place 33k restores once
    // they're drawn is where the first message is now, not where it was when the load began.
    const a = earlierAnchorRef.current;
    if (el && a) {
      const first = el.querySelector(`[data-message-id="${CSS.escape(a.id)}"]`);
      if (first) a.top = first.getBoundingClientRect().top - el.getBoundingClientRect().top;
      a.fromBottom = el.scrollHeight - el.scrollTop;
    }
    if (!el || stickRef.current || jumpingRef.current) {
      placeRef.current = null;
      return;
    }
    const box = el.getBoundingClientRect();
    const x = box.left + box.width / 2;
    let row: Element | null = null;
    for (const dy of [0, -40, 40, -120, 120]) {
      row = document.elementFromPoint?.(x, box.top + box.height / 2 + dy)?.closest('[data-message-id]') ?? null;
      if (row && el.contains(row)) break;
      row = null;
    }
    placeRef.current = row ? { row, top: row.getBoundingClientRect().top - box.top, atScrollTop: el.scrollTop } : null;
  };
  /** Puts the reader's message back where it was when something above it changed height (a row settling from its
   *  33q estimate, a chart measuring itself, a card above opening). Runs from the ResizeObservers, before the paint. */
  const holdPlace = () => {
    const el = scrollRef.current;
    const p = placeRef.current;
    if (!el || !p || stickRef.current || jumpingRef.current) return;
    // Its row drawn anew (React replaced the element): the same message, found by its id.
    const id = p.row.getAttribute('data-message-id');
    const row = p.row.isConnected ? p.row : id ? el.querySelector(`[data-message-id="${CSS.escape(id)}"]`) : null;
    if (!row) return takePlace();
    const by = holdPlaceBy(p, { top: row.getBoundingClientRect().top - el.getBoundingClientRect().top, scrollTop: el.scrollTop });
    if (by) {
      el.scrollTop += by;
      lastScrollTopRef.current = el.scrollTop;
    }
    takePlace();
  };
  // 33q: a jump (search hit, quote, waiting card) scrolls smoothly from the bottom. While it runs, rows it passes settle
  // from their kw-row-lazy estimate, and the row re-pin below must not pull the view back. When it ends, one instant
  // scroll lands it on the real heights (the smooth scroll set off from the estimates). Reduced motion is instant already.
  const jumpingRef = useRef(false);
  /** Its message was off screen when it set off. */
  const jumpTravelsRef = useRef(false);
  const jumpEndRef = useRef<(() => void) | null>(null);
  const onScreen = (target: HTMLElement, box: HTMLElement) => {
    const r = target.getBoundingClientRect();
    const b = box.getBoundingClientRect();
    return r.bottom > b.top && r.top < b.bottom;
  };
  const jumpTo = (target: HTMLElement, block: ScrollLogicalPosition) => {
    jumpEndRef.current?.();
    const reduce = window.matchMedia?.('(prefers-reduced-motion: reduce)').matches;
    const box = scrollRef.current;
    if (reduce || !box) {
      target.scrollIntoView({ block, behavior: 'auto' });
      // A tall message just above gets its real height a moment later and pushes the target away: land once more,
      // unless the reader moved.
      const again = window.setTimeout(() => {
        drop();
        if (target.isConnected) target.scrollIntoView({ block, behavior: 'auto' });
      }, 200);
      const drop = () => {
        window.clearTimeout(again);
        if (jumpEndRef.current === drop) jumpEndRef.current = null;
      };
      jumpEndRef.current = drop;
      return;
    }
    jumpingRef.current = true;
    jumpTravelsRef.current = !onScreen(target, box);
    let t = 0;
    let landings = 0;
    // A reader who scrolled away mid-jump is not pulled back: their own input ends the jump first.
    const stop = () => {
      box.removeEventListener('scrollend', onEnd);
      box.removeEventListener('scroll', wait);
      window.clearTimeout(t);
      if (jumpEndRef.current === stop) jumpEndRef.current = null;
      jumpingRef.current = false;
    };
    // Over once a landing moves nothing. One that moved the chat drew rows at their estimate, and those settle after it
    // and push the target away again (on a slow phone, by whole screens). Eight at most, should the rows never rest.
    const land = () => {
      const was = box.scrollTop;
      if (target.isConnected) target.scrollIntoView({ block, behavior: 'auto' });
      landings += 1;
      if (Math.abs(box.scrollTop - was) <= 1 || landings === 8) {
        stop();
        // No scroll event follows, so the reader's place is taken here: what grows above later must not push it away.
        return takePlace();
      }
      // This landing's own scrollend can come before its rows settle, so it ends nothing. Its scroll event, sent when
      // the page gets to draw, starts the wait; the second here is only for a page that never sends it. Only the first
      // event: others (a reply streaming in) would keep the jump waiting, and pull the reader back once they stop.
      box.removeEventListener('scrollend', onEnd);
      box.removeEventListener('scroll', wait);
      box.addEventListener('scroll', wait, { passive: true, once: true });
      window.clearTimeout(t);
      t = window.setTimeout(land, 1000);
    };
    // A scrollend with the target still off screen: rows that settled on the way moved it past where the scroll was
    // heading. A moment for the reader to take over, then it lands on the real heights.
    const onEnd = () => {
      if (!target.isConnected) return;
      if (onScreen(target, box)) return land();
      window.clearTimeout(t);
      t = window.setTimeout(land, 100);
    };
    jumpEndRef.current = stop;
    box.addEventListener('scrollend', onEnd);
    // A target already in place scrolls nothing, so no scrollend comes (nor in a browser without it): 400 ms without a
    // scroll lands it too. Any longer, and the jump would take back what moves the chat next.
    const wait = () => {
      window.clearTimeout(t);
      t = window.setTimeout(land, 400);
    };
    box.addEventListener('scroll', wait, { passive: true });
    wait();
    target.scrollIntoView({ block, behavior: 'smooth' });
  };
  /** The person sent something, or opened another chat: to the newest message, also when a jump hasn't landed yet. */
  const followNewest = () => {
    jumpEndRef.current?.();
    stickRef.current = true;
  };
  // A waiting card whose buttons are off screen while the person reads further up.
  const [approvalOffscreen, setApprovalOffscreen] = useState(false);
  // 29w: some card's Allow / Deny row is fully on screen (the same measurement), so the strip need not repeat it.
  const [approvalCardInView, setApprovalCardInView] = useState(false);
  // ...or the chat follows the bottom with a card in it (the follow pin would undo the strip coming back there).
  const [followingCard, setFollowingCard] = useState(false);
  // errors-said-once B3: the held pre-push card's button row, measured the same way (Mira, fix 1).
  const [holdInView, setHoldInView] = useState(false);
  const [followingHold, setFollowingHold] = useState(false);
  // Read through a ref: the ResizeObserver keeps the measuring function from an earlier render.
  const holdCardRef = useRef(stripHoldCard);
  holdCardRef.current = stripHoldCard;
  // isolation-notice-once: which of these cards (isolationCardAsks, below) are on screen, their message ids joined.
  const isolationCardsRef = useRef<string[]>([]);
  const [isolationInView, setIsolationInView] = useState('');
  // The strip as drawn (its asks, and those left to a card), and its height when the chat is at the bottom.
  const stripNowRef = useRef({ asks: '', count: 0, onCards: '' });
  const cardsSoonRef = useRef(false);
  const stripAtBottomRef = useRef<{ asks: string; height: number } | null>(null);
  const approvalKey = pendingApprovals.map((a) => a.id).join(',');
  /** What the strip above the box takes up now, with its margins. */
  const stripHeight = () => {
    const strip = stripSlotRef.current?.querySelector<HTMLElement>('[data-needs-you-strip]');
    const css = strip?.offsetHeight ? getComputedStyle(strip) : null;
    return css ? strip!.offsetHeight + parseFloat(css.marginTop) + parseFloat(css.marginBottom) : 0;
  };
  /** The held push's button row, while its card is in this chat. */
  const holdActions = () => {
    const id = holdCardRef.current;
    const row = id ? document.getElementById(`prepush-${id}`)?.querySelector<HTMLElement>('[data-prepush-actions]') : null;
    return row && scrollRef.current?.contains(row) ? row : null;
  };
  const checkApprovalVisible = (from?: 'scroll' | 'resize') => {
    const el = scrollRef.current;
    if (!el) return;
    // Rigel F1: the floating composer covers the last composerRoom px of the stream, so a row in that band is not
    // on screen (and the "Approval waiting" pointer shows for it).
    const view = streamView(el.getBoundingClientRect(), composerRoomRef.current);
    const rows = Array.from(el.querySelectorAll<HTMLElement>('[data-approval-actions]'));
    const holdRow = holdActions();
    // Rows coming into view have an estimated height until the frame is drawn, and settling to the height they had before
    // tells no observer. So after a scroll, and when the composer changes (rows above may have settled and not be held in
    // place yet), whether a card is on screen is judged right after the frame. One way for every card the strip leaves to.
    if (from && (rows.length || holdRow || isolationCardsRef.current.length)) {
      if (!cardsSoonRef.current) {
        cardsSoonRef.current = true;
        requestAnimationFrame(() =>
          setTimeout(() => {
            cardsSoonRef.current = false;
            checkApprovalVisible();
          }),
        );
      }
      if (from === 'scroll') return;
    }
    const buttonsVisible = rows.some((r) => fullyVisible(r.getBoundingClientRect(), view));
    const action = approvalScrollAction({ waiting: rows.length, following: stickRef.current, buttonsVisible });
    setApprovalOffscreen(action === 'notify');
    setApprovalCardInView(buttonsVisible);
    setFollowingCard(stickRef.current && rows.length > 0);
    setHoldInView(!!holdRow && fullyVisible(holdRow.getBoundingClientRect(), view));
    setFollowingHold(!!holdRow && stickRef.current);
    // isolation-notice-once: the strip leaves its cards' failures out while they're on screen, and the room under the
    // chat stays the same as it comes and goes.
    // Measured now, with the strip below: a strip that just left is still in the last measure.
    const cover = Math.ceil(composerWrapRef.current?.offsetHeight ?? composerRoomRef.current);
    let room = cover;
    let inView: string[] = [];
    const cards = isolationCardsRef.current.flatMap((id) => {
      const card = el.querySelector(`[data-isolation-notice][data-message-id="${CSS.escape(id)}"]`);
      const box = (card?.querySelector('[data-isolation-action="retry"]') ?? card)?.getBoundingClientRect();
      const top = el.getBoundingClientRect().top;
      return box ? [{ id, top: box.top - top, bottom: box.bottom - top }] : [];
    });
    if (cards.length) {
      const height = stripHeight();
      const now = stripNowRef.current;
      const known = stripAtBottomRef.current;
      const at = roomForCards({
        scroll: el,
        padding: parseFloat(el.style.paddingBottom) || 0,
        clear: STREAM_CLEAR,
        composer: cover - height,
        strip: known?.asks === now.asks ? known.height : height,
        onlyCards: now.count === cards.length,
        cards,
        following: stickRef.current,
      });
      // The strip as it is at the bottom of the chat: its height is the one to keep room for.
      if (now.onCards === at.atBottom.join(' ')) {
        stripAtBottomRef.current = { asks: now.asks, height };
        at.room = cover;
      }
      ({ room, onScreen: inView } = at);
    }
    if (from !== 'resize' || !cards.length) setIsolationInView(inView.join(' '));
    setComposerRoom((was) => (Math.abs(was - room) >= 1 ? Math.ceil(room) : was));
  };
  /** How much taller rows are now than when last measured (px): one drawn at its estimate again, until it settles. */
  const rowsGrown = (el: HTMLElement) => {
    let px = 0;
    el.querySelectorAll('[data-message-id]').forEach((r) => {
      const h = r.getBoundingClientRect().height;
      px += Math.max(0, h - (rowHeightsRef.current.get(r) ?? h));
    });
    return px;
  };
  const onScroll = () => {
    const el = scrollRef.current;
    if (el) {
      // The chat got shorter under a reader who follows it, and that moved the view: back to the newest message.
      const was = { scrollTop: lastScrollTopRef.current, scrollHeight: lastHeightRef.current };
      if (stickRef.current && !jumpingRef.current && el.scrollTop < was.scrollTop - 1 && movedByShrinking(was, el, rowsGrown(el))) pinToBottom(el);
      lastHeightRef.current = el.scrollHeight;
      boxRef.current.saw(boxOf(el));
      stickRef.current = nextFollowing(stickRef.current, {
        // The strip leaves once the chat follows its card, and takes its room along: that much is no distance to scroll.
        nearBottom: isNearBottom(el, (stripOnlyApproval && el.querySelector('[data-approval-actions]')) || holdActions() ? stripHeight() : 0),
        atBottom: isAtBottom(el),
        scrollTop: el.scrollTop,
        lastScrollTop: lastScrollTopRef.current,
        user: userScrolling(),
        resized: boxRef.current.settling() && !jumpEndRef.current && !tabbedInto(el),
      });
      lastScrollTopRef.current = el.scrollTop;
      // A scroll event at the very position the place was taken at is one the chat made itself (33k's restore, a
      // hold) arriving late: rows that settled since must still be held against that place, not baked into a new one.
      const p = placeRef.current;
      if (!p || userScrolling() || Math.abs(el.scrollTop - p.atScrollTop) > 0.5) takePlace();
    }
    checkApprovalVisible('scroll');
  };
  // Phone (0.6.13 spec A3/C2): the working strip is the one live line, so the stream drops what repeats it.
  // (`phone` is the A1 PHONE_QUERY flag above).
  // new look D: the bot chat's header says the bot's state in one <StatusLine>; the model it runs on (which left the
  // avatar tile) is in that line's tooltip.
  const headBotId = home?.kind === 'bot' ? home.bot?.id : undefined;
  const headWorking = useKwantWorking(headBotId);
  const headBadge = useModelBadge(headBotId);
  const headWaits = !!headBotId && isStreaming && (!!awaitingAnswer || !!awaitingBrowser);
  // bot-row-followups: what waits on the person comes from the bot's attention row, the same one its sidebar row reads
  // (App passes attentionStatus), so the header never says Standing by while the row says Waiting for you.
  const headLine: StatusLineValue = headStatusLine({
    waits: headWaits && (awaitingBrowser ? (awaitingTools ? 'tools' : 'browser') : 'question'),
    working: headWorking,
    subtitle,
    attention: headBotId ? headAttention : undefined,
  });
  // one-ask-one-reply F1: the group card takes over from the single scene with 2 or more working rows (D1).
  const grouped = showsGroup(working) && !discussionState?.inProgress;
  // work-transparency slice 1 (Iris): the running plan's place for the strip's second line ("Step 4 of 7 | Next: ...").
  // The live plan rides the turn's activity (data.plan, seeded from /api/turns on load); counts are the plan's own.
  const stripPlan = useMemo<StripPlan | null>(() => {
    if (!isStreaming) return null;
    const plan = parsePlan(liveActivity?.plan);
    if (!plan) return null;
    const c = planCounts(plan);
    return { step: c.n, total: c.m, next: c.next ?? undefined };
  }, [isStreaming, liveActivity?.plan]);
  const stripWaitsOn = isStreaming ? waitingOn({ live: liveActivity, queued: !!queued, awaitingAnswer: !!awaitingAnswer, awaitingBrowser: !!awaitingBrowser }) : null;
  // #1278: when the live turn started, for the time on its name line. Taken once, when the row stops waiting in line,
  // so it never ticks or moves; a step that started well before that (the chat was reopened mid-turn) moves it back.
  // One ChatView serves every chat, so the start belongs to the chat and the bot it was taken for.
  const liveStartRef = useRef<{ key: string; at: number } | null>(null);
  const liveStartKey = `${contextKey ?? ''}|${streamingSpeakerName ?? ''}`;
  if (!isStreaming || queued) liveStartRef.current = null;
  else if (liveStartRef.current === null || liveStartRef.current.key !== liveStartKey) liveStartRef.current = { key: liveStartKey, at: Date.now() };
  const liveStartedAt = liveStartRef.current === null ? null : liveTurnStart(liveActivity, liveStartRef.current.at, liveSince);
  // What the live bubble holds before its first words: a pending approval reads as "waiting for your OK", not loading.
  const bubble = liveBubble({ live: liveActivity, queued: !!queued, awaitingAnswer: !!awaitingAnswer, awaitingBrowser: !!awaitingBrowser, writing });
  // 36d: the scene is the one working status: getting started, a step, writing. Queued and waiting on the person stay plain.
  // A step that waits on the person while words stream keeps today's open steps card (an ask never hides, 18f).
  const sceneShown = bubble === 'starting' || (bubble === 'text' && !liveActivity?.steps.some((st) => st.status === 'waiting'));
  // The strip's "Answer ↑": the open question card, else the approval card, fully in view.
  const showWaitingCard = (on: 'question' | 'approval') => {
    if (on === 'approval') return showApproval();
    const cards = scrollRef.current?.querySelectorAll<HTMLElement>('[data-question-card="open"]');
    const card = cards?.[cards.length - 1];
    if (!card) return;
    const reduce = window.matchMedia?.('(prefers-reduced-motion: reduce)').matches;
    jumpEndRef.current?.();
    card.scrollIntoView({ block: 'nearest', behavior: reduce ? 'auto' : 'smooth' });
    // Keyboard users land on the card: its first choice, else its answer field (the amber ring shows where).
    const target = card.querySelector<HTMLElement>('button[aria-pressed]') ?? card.querySelector<HTMLElement>('textarea');
    target?.focus({ preventScroll: true });
  };
  // Waiting state (UX audit #2): the only open thing is a question, so the chat waits for the person.
  const askOnly = onlyAskOpen({
    streaming: isStreaming,
    awaitingAnswer: !!awaitingAnswer,
    awaitingBrowser: !!awaitingBrowser,
    approvalOpen: pendingApprovals.length > 0,
    queued: !!queued,
    writing,
  });
  // Team words ("Stop team", the rail) only for a team turn; a single bot asking in a channel gets "Stop".
  const teamChat = isTeamTurn(home?.kind, !!discussionState?.inProgress);
  const askRail = askOnly && teamChat ? turnRail(messages, awaitingBot?.id, (id) => botOf(id, knownBots)) : [];
  const showApproval = () => {
    const cards = scrollRef.current?.querySelectorAll<HTMLElement>('[data-approval-card]');
    const card = cards?.[cards.length - 1];
    if (!card) return;
    // 30a: started from the keyboard (the pill or "Answer ↑" had keyboard focus), focus lands on the card itself,
    // never on Allow / Deny, so a second Enter can't approve. A tap or click never moves focus.
    const from = document.activeElement;
    const keyboard = from instanceof HTMLButtonElement && from.matches(':focus-visible');
    const reduce = window.matchMedia?.('(prefers-reduced-motion: reduce)').matches;
    jumpEndRef.current?.();
    card.scrollIntoView({ block: 'end', behavior: reduce ? 'auto' : 'smooth' });
    setApprovalOffscreen(false);
    if (keyboard) card.focus({ preventScroll: true });
  };
  // 29w: the Needs-you strip steps aside while its one ask is the live approval whose buttons are on screen.
  const stripAsks = React.isValidElement<NeedsYouStripProps>(needsYouStrip) ? needsYouStrip.props.asks ?? [] : [];
  // #1798: the gave-up notice in the chat already carries Update key and Retry: said once, there.
  const gaveUpInChat = !!onOpenAccounts && stripOnlyGaveUpNotice(stripAsks, messages);
  // The one ask the strip left to its held push card. When that card moves on first, the strip stays aside for it a moment.
  const leftToHoldRef = useRef<string | null>(null);
  const [, holdSettled] = useState(0);
  const onlyAsk = stripAsks.length === 1 ? stripAsks[0].id : null;
  if (stripHoldCard) leftToHoldRef.current = holdInView || followingHold ? onlyAsk : null;
  else if (leftToHoldRef.current !== onlyAsk) leftToHoldRef.current = null;
  const holdSettling = !stripHoldCard && leftToHoldRef.current !== null;
  useEffect(() => {
    if (!holdSettling) return;
    const t = window.setTimeout(() => {
      leftToHoldRef.current = null;
      holdSettled((n) => n + 1);
    }, HOLD_SETTLE_MS);
    return () => window.clearTimeout(t);
  }, [holdSettling]);
  const stripAside = stripStepsAside({
    strip: !!needsYouStrip,
    onlyApproval: stripOnlyApproval,
    cardInView: approvalCardInView,
    followingCard,
    onlyHold: !!stripHoldCard || holdSettling,
    holdInView: holdInView || holdSettling,
    followingHold,
  }) || gaveUpInChat;
  // The strip's line to another place stays without it, except where that takes the room the card's buttons need.
  const lineAside = stripAside && (kbd || low);
  // thread-waiting-once (Mira's m6): the strip shows the same question, so the banner isn't drawn; the strip takes
  // its Stop (not in a thread: the thread header has Stop) and the team rail. Without the strip the banner stays.
  const bannerYields = bannerYieldsToStrip({ askOnly, askerId: awaitingBot?.id, stripQuestionBots, stripAside });
  const stripDrawn =
    (bannerYields || isolationInView) && React.isValidElement<NeedsYouStripProps>(needsYouStrip)
      ? React.cloneElement(needsYouStrip, {
          ...(isolationInView && { onCards: isolationInView.split(' ') }),
          ...(bannerYields && {
            waitTurn: { bot: awaitingBot!.id, rail: askRail, stopLabel: waitingStopLabel(teamChat), onStop: threadKind ? undefined : onCancelDiscussion },
          }),
        })
      : needsYouStrip;
  const stripNode = <StripAside.Provider value={stripAside}>{stripDrawn}</StripAside.Provider>;
  const stripSlotRef = useRef<HTMLDivElement | null>(null);
  const stripHadFocusRef = useRef(false);
  // Its "Go to the approval" brings the card into view and the strip goes: focus that was in it goes to the
  // composer (as when the strip leaves), never to the page body.
  useLayoutEffect(() => {
    if (!stripAside || !stripHadFocusRef.current) return;
    const a = document.activeElement;
    // The line to another place stays on screen, and so does focus on its Open, until the line goes too.
    if (!lineAside && a?.closest('[data-needs-elsewhere]')) return;
    stripHadFocusRef.current = false;
    if (!a || a === document.body || stripSlotRef.current?.contains(a)) textareaRef.current?.focus({ preventScroll: true });
  }, [stripAside, lineAside]);
  // The running turn's summary line (WorkingStrip): inside the composer section, right above the box.
  const budgetBanner = chatBudget?.state === 'paused' ? <BudgetPausedBanner budget={chatBudget} onRaise={onRaiseBudget} /> : null;
  // Waiting state: the banner says whose move it is, so no strip and no running clock.
  // new-look-monitor B2a (audit C12): desktop has no strip. The header's monitor pill and the bot's own status line
  // carry who is working; the question card in the stream and the approval pill carry "Answer", and the header's
  // Bot browser button carries "Watch". Phones (≤ 767 px) keep the strip exactly as before.
  // work-transparency slice 1 (design.md section 2 point 2): with a running plan the strip shows on desktop too, while
  // the bot works and while it waits on you, with "Step N of M | Next: ..." and See plan (the Work tab or sheet).
  // Mira's re-check of #2409: on desktop the strip is the plan strip only, for one bot; with several bots working the
  // group card carries them and desktop keeps no strip (B2a). The strip never gets Stop: the composer's Stop is the one.
  const workingStrip = askOnly || (!phone && (!stripPlan || grouped)) || (grouped && !stripWaitsOn) ? null : (
    <WorkingStrip
      active={isStreaming}
      name={discussionState?.inProgress && discussionState.currentSpeaker ? discussionState.currentSpeaker : streamingSpeakerName || title}
      title={title}
      live={liveActivity}
      since={liveSince}
      queued={!!queued}
      awaitingAnswer={!!awaitingAnswer}
      awaitingBrowser={!!awaitingBrowser}
      awaitingTools={!!awaitingTools}
      writing={writing}
      // 22i: one ask gets one button. While the Needs-you strip shows it, the strip's Go to … is that button.
      onAnswer={needsYouOpen ? undefined : showWaitingCard}
      onWatch={onWatchBrowser && !vmOpen ? onWatchBrowser : undefined}
      phone={phone}
      audit={liveAudit}
      plan={grouped ? null : stripPlan}
      // See plan only when it would open something: not while the Work tab already shows beside the chat.
      onSeePlan={workShown ? undefined : openWork}
    />
  );
  // Cards are last in the stream. While the person follows the chat, keep the bottom pinned when a
  // card grows after it appears (its details arrive from the server) or the composer grows and
  // grows (C1: its room is the stream's bottom padding), so Deny / Allow never sit under the composer.
  useEffect(() => {
    const el = scrollRef.current;
    if (!el || typeof ResizeObserver === 'undefined') return;
    const ro = new ResizeObserver(() => {
      boxRef.current.saw(boxOf(el));
      if (stickRef.current) keepFollowing();
      else holdPlace();
      checkApprovalVisible();
    });
    ro.observe(el);
    el.querySelectorAll('[data-approval-card]').forEach((c) => ro.observe(c));
    return () => ro.disconnect();
  }, [approvalKey]);
  // 33q: rows settle to their real height after the first paint (kw-row-lazy rows start at an estimate, a chart
  // measures its width), so while the person follows the bottom a row changing height keeps the newest in view.
  // Only a real change of height counts, and never during a jump. chat-gap-scroll: a row new to this list is measured
  // when it's observed, before the pin below lands on it: a row below the screen still has its 160 px estimate then,
  // and draws at its real height a frame later. Its first observation used to be ignored, so with no reply streaming
  // (nothing else re-pins) the newest message stayed that difference below the view.
  const rowHeightsRef = useRef(new WeakMap<Element, number>());
  useEffect(() => {
    const el = scrollRef.current;
    if (!el || typeof ResizeObserver === 'undefined') return;
    const heights = rowHeightsRef.current;
    const ro = new ResizeObserver((entries) => {
      let grew = false;
      for (const e of entries) {
        const h = e.borderBoxSize?.[0]?.blockSize ?? e.contentRect.height;
        const was = heights.get(e.target);
        heights.set(e.target, h);
        if (was !== undefined && Math.abs(was - h) > 0.5) grew = true;
      }
      if (grew && stickRef.current) keepFollowing(true);
      // Reading: every callback, also a row's first one. Rows come under watch after they're drawn (this effect),
      // so a new row that settled in between is no "change" here, yet it moved the messages below it.
      else if (!stickRef.current) holdPlace();
      // Rows that settle move a card without a scroll event.
      if (isolationCardsRef.current.length) checkApprovalVisible();
    });
    el.querySelectorAll('[data-message-id]').forEach((r) => {
      if (!heights.has(r)) heights.set(r, r.getBoundingClientRect().height);
      ro.observe(r);
    });
    return () => ro.disconnect();
  }, [messages, contextKey]);
  useEffect(() => () => jumpEndRef.current?.(), []);
  // chat-scroll-holds-place: the person's own scrolling input, seen before the scroll it makes. Scrolling up (or
  // dragging the scrollbar) stops following at once, so a streamed word or a row settling in the same frame can't pin
  // the view back down over it; any of it ends a running jump without its late settle. Passive: scrolling stays as is.
  useEffect(() => {
    const el = scrollRef.current;
    if (!el) return;
    const took = (dir: 'up' | 'down' | null) => {
      if (!dir) return;
      userScrollAtRef.current = performance.now();
      if (inputStopsFollowing(dir, el.scrollTop)) stickRef.current = false;
      jumpEndRef.current?.();
    };
    let touchY: number | null = null;
    const onWheel = (e: WheelEvent) => took(scrollIntent({ kind: 'wheel', deltaY: e.deltaY }));
    const onTouchStart = (e: TouchEvent) => {
      touchY = e.touches[0]?.clientY ?? null;
    };
    const onTouchMove = (e: TouchEvent) => {
      const y = e.touches[0]?.clientY;
      if (y === undefined) return;
      if (touchY !== null) took(scrollIntent({ kind: 'touch', dy: y - touchY }));
      touchY = y;
    };
    const onKey = (e: KeyboardEvent) => {
      const t = e.target as HTMLElement | null;
      // The reader moves on without a scroll this chat is told about: Tab takes the view along with the focus, and
      // PageDown and the like scroll the chat from a focused button too. A running jump ends there.
      const tabbed = e.key === 'Tab' && !e.ctrlKey && !e.altKey && !e.metaKey;
      const fromButton = !!t && t.tagName === 'BUTTON' && el.contains(t) && e.key !== ' ' && !!scrollIntent({ kind: 'key', key: e.key });
      if (tabbed || fromButton) jumpEndRef.current?.();
      tabAtRef.current = tabbed ? performance.now() : -Infinity;
      // Only keys that scroll this chat: focus in it, or nowhere (the page). A focused button or field keeps its keys.
      if (t && t !== document.body && !el.contains(t)) return;
      const editable = !!t && (t.isContentEditable || /^(INPUT|TEXTAREA|SELECT|BUTTON)$/.test(t.tagName));
      took(scrollIntent({ kind: 'key', key: e.key, shiftKey: e.shiftKey, editable }));
    };
    // The scrollbar: a press on the scroller itself, right of its content box (rows cover the rest).
    const onDown = (e: PointerEvent) => {
      // The middle button starts the browser's own autoscroll, from anywhere in the chat.
      if (e.button === 1) jumpEndRef.current?.();
      if (e.target !== el || e.offsetX < el.clientWidth) return;
      scrollbarDragRef.current = true;
      took('up');
    };
    const onUp = () => {
      if (!scrollbarDragRef.current) return;
      scrollbarDragRef.current = false;
      userScrollAtRef.current = performance.now();
    };
    const opts = { passive: true } as const;
    el.addEventListener('wheel', onWheel, opts);
    el.addEventListener('touchstart', onTouchStart, opts);
    el.addEventListener('touchmove', onTouchMove, opts);
    el.addEventListener('pointerdown', onDown, opts);
    window.addEventListener('pointerup', onUp, opts);
    window.addEventListener('pointercancel', onUp, opts);
    document.addEventListener('keydown', onKey, opts);
    return () => {
      el.removeEventListener('wheel', onWheel);
      el.removeEventListener('touchstart', onTouchStart);
      el.removeEventListener('touchmove', onTouchMove);
      el.removeEventListener('pointerdown', onDown);
      window.removeEventListener('pointerup', onUp);
      window.removeEventListener('pointercancel', onUp);
      document.removeEventListener('keydown', onKey);
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);
  useEffect(() => {
    followNewest();
    placeRef.current = null;
    // 33k: an earlier page for the chat left behind never lands here.
    earlierAnchorRef.current = null;
    focusStartRef.current = false;
    if (scrollRef.current) scrollRef.current.style.overflowAnchor = '';
  }, [contextKey]);
  // The field's width picks the placeholder (A1 on phones; composer-diet d on desktop too), and its height
  // follows when it moves between one row and two. Keyboard mode keeps the last message in view.
  useEffect(() => {
    const el = textareaRef.current;
    if (!el) return;
    const measure = () => setFieldWidth(el.clientWidth);
    measure();
    if (typeof ResizeObserver === 'undefined') return;
    const ro = new ResizeObserver(measure);
    ro.observe(el);
    return () => ro.disconnect();
  }, [phone]);
  useLayoutEffect(() => {
    const el = textareaRef.current;
    if (el && phone && el.value) {
      el.style.height = 'auto';
      el.style.height = `${Math.min(el.scrollHeight, 160)}px`;
    }
    keepFollowing();
  }, [kbd, stacked]);
  // Asked of the drawn field, before the paint: a text that no longer fits on the one line gets the two rows. An emptied
  // field lets its height go: the line of the other layout is 4 px lower or higher.
  useLayoutEffect(() => {
    const el = textareaRef.current;
    if (!el || !phone || (el.value && !oneRow)) return;
    el.style.height = el.value ? 'auto' : '';
    if (el.value && el.scrollHeight > el.clientHeight + 1) setRows(true);
    if (!el.value && oneRow) {
      const css = getComputedStyle(el);
      if (measureText16('Write', css.fontFamily) > el.clientWidth - 2 * parseFloat(css.paddingLeft)) setCrampedIn(besideField);
    }
  }, [phone, stacked, oneRow, oneRowWords, inputVal, fieldWidth, besideField]);
  // 33k: "Earlier messages". The page comes in above what the person reads; the first message shown before it stays
  // where it was on screen (the browser's own scroll anchoring is off meanwhile, so it doesn't move it twice).
  const earlierBtnRef = useRef<HTMLButtonElement>(null);
  const chatStartRef = useRef<HTMLParagraphElement>(null);
  const earlierAnchorRef = useRef<{ id: string; top: number; fromBottom: number; hadFocus: boolean } | null>(null);
  /** The button had focus and the chat reached its start with nothing new: focus goes to the start line once drawn. */
  const focusStartRef = useRef(false);
  const firstId = messages[0]?.id;
  const loadEarlier = () => {
    const el = scrollRef.current;
    if (!onLoadEarlier || earlier !== 'more' || !firstId || !el) return;
    stickRef.current = false;
    const row = el.querySelector<HTMLElement>(`[data-message-id="${CSS.escape(firstId)}"]`);
    earlierAnchorRef.current = {
      id: firstId,
      top: row ? row.getBoundingClientRect().top - el.getBoundingClientRect().top : 0,
      fromBottom: el.scrollHeight - el.scrollTop,
      hadFocus: document.activeElement === earlierBtnRef.current,
    };
    el.style.overflowAnchor = 'none';
    // When messages came in front, the layout effect below puts the view back once they're drawn. When nothing
    // did (an error, an empty last page, another chat), the browser gets its own anchoring back now.
    const nothingCame = () => {
      const a = earlierAnchorRef.current;
      if (a?.id !== firstId) return;
      earlierAnchorRef.current = null;
      if (scrollRef.current) scrollRef.current.style.overflowAnchor = '';
      // An empty last page (an exact multiple of 100): the start line replaces the button with no new first
      // message, so the layout effect below never runs. Focus follows to the line now, or once it's drawn.
      if (!a.hadFocus) return;
      if (chatStartRef.current?.isConnected && !earlierBtnRef.current?.isConnected) chatStartRef.current.focus({ preventScroll: true });
      else focusStartRef.current = true;
    };
    void Promise.resolve(onLoadEarlier()).then((came) => {
      if (!came) nothingCame();
    }, nothingCame);
  };
  useLayoutEffect(() => {
    const a = earlierAnchorRef.current;
    const el = scrollRef.current;
    if (!a || !el || firstId === a.id) return;
    earlierAnchorRef.current = null;
    const row = el.querySelector<HTMLElement>(`[data-message-id="${CSS.escape(a.id)}"]`);
    // chat-scroll-holds-place: the message the reader is on goes back where it was. The old first one can change
    // itself as earlier ones arrive in front of it (its name line folds into theirs), so it's only the fallback.
    const p = placeRef.current;
    const placeId = p?.row.getAttribute('data-message-id');
    const placeRow = p && (p.row.isConnected ? p.row : placeId ? el.querySelector(`[data-message-id="${CSS.escape(placeId)}"]`) : null);
    if (p && placeRow) el.scrollTop += placeRow.getBoundingClientRect().top - el.getBoundingClientRect().top - p.top;
    else if (row) el.scrollTop += row.getBoundingClientRect().top - el.getBoundingClientRect().top - a.top;
    else el.scrollTop = el.scrollHeight - a.fromBottom;
    lastScrollTopRef.current = el.scrollTop;
    el.style.overflowAnchor = '';
    // chat-scroll-holds-place: the new rows still hold their 33q estimate; as they settle, the place taken here holds.
    takePlace();
    // At the start the button gives way to the start line: focus follows it there.
    if (a.hadFocus && !earlierBtnRef.current?.isConnected) chatStartRef.current?.focus({ preventScroll: true });
  }, [firstId]);
  useLayoutEffect(() => {
    if (!focusStartRef.current) return;
    if (earlier !== 'start') {
      if (earlier !== 'loading') focusStartRef.current = false;
      return;
    }
    focusStartRef.current = false;
    if (!earlierBtnRef.current?.isConnected) chatStartRef.current?.focus({ preventScroll: true });
  }, [earlier]);
  // Scrolled up to the button: it loads by itself (only once the person has left the bottom, never on open).
  useEffect(() => {
    const btn = earlierBtnRef.current;
    const root = scrollRef.current;
    if (earlier !== 'more' || !btn || !root || typeof IntersectionObserver === 'undefined') return;
    const io = new IntersectionObserver(
      (entries) => {
        if (entries.some((e) => e.isIntersecting) && !stickRef.current) loadEarlier();
      },
      { root },
    );
    io.observe(btn);
    return () => io.disconnect();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [earlier, firstId, viewingHistory]);
  // Back from an older window: land on the newest message
  useEffect(() => {
    if (!viewingHistory) followNewest();
  }, [viewingHistory]);
  useEffect(() => {
    keepFollowing();
    checkApprovalVisible();
  }, [messages, writing, thinking, approvalKey, routingState, queued, contextKey, desk.lines, stripHoldCard, stripHoldKey]);
  // Each streamed update (at most one a frame) keeps the bottom pinned while the person follows the chat.
  const onStreamGrowRef = useRef(() => {});
  onStreamGrowRef.current = () => {
    keepFollowing(true);
    checkApprovalVisible();
  };
  const [onStreamGrow] = useState(() => () => onStreamGrowRef.current());

  // Jump to a search hit: open its folded discussion if needed, then centre and flash it.
  // Runs after the auto-scroll above, so it wins.
  // One value holds the ring that is asked for or drawn, and each request makes a new one: a request that lands in the same
  // update as the end of another is never lost, also when it is for the same message.
  const [flash, setFlash] = useState<{ id: string; kind: 'search' | 'quote' | 'ask'; on: boolean } | null>(null);
  const flashId = flash?.on ? flash.id : null;
  // A search hit glows amber for 2.4 s; the original of a reply quote gets a violet ring for 1.6 s.
  // 22i: a Needs-attention landing ('ask') is the same amber flash as search, tagged so tests tell them apart.
  const flashKind = flash?.on ? flash.kind : 'search';
  // 30n: a second "Go to the approval" (or search hit) on what is already flashing restarts the ring and its 2.4 s;
  // 30q: so does a second quote jump (1.6 s). Clear the flash, then set it again. Setting the same id again would
  // change nothing. The second step waits for the cleared flash to commit, then two frames, so the browser draws a frame without
  // kw-flash and the CSS animation starts over (rAFs queued at once can both run before React commits the null).
  const restartFlash = (id: string, kind: 'search' | 'quote' | 'ask') => setFlash({ id, kind, on: false });
  // B2c: a Tools log row shows the reply that made the call, the way a search hit does
  const jumpToToolReply = (id: string) => {
    const el = scrollRef.current?.querySelector<HTMLElement>(`[data-message-id="${CSS.escape(id)}"]`);
    if (!el) return;
    jumpTo(el, 'center');
    restartFlash(id, 'search');
  };
  useEffect(() => {
    if (!flash || flash.on) return;
    let f = requestAnimationFrame(() => {
      f = requestAnimationFrame(() => setFlash((now) => (now === flash ? { ...flash, on: true } : now)));
    });
    return () => cancelAnimationFrame(f);
  }, [flash]);
  // An answer given on a question card has no row of its own (14c), so a jump to it lands on that card.
  const landingId = (id: string) => (renderQuestion ? answerCardId(messages, id) : id);
  useEffect(() => {
    if (!highlightMessageId) return;
    // 0.8.1 F6: an approval's card (a notification names it), not a message
    if (pendingApprovals.some((a) => a.id === highlightMessageId)) {
      const card = scrollRef.current?.querySelector<HTMLElement>(`[data-approval-card="${CSS.escape(highlightMessageId)}"]`);
      if (!card) return;
      jumpTo(card, 'center');
      // 30a: the strip's "Go to the approval" pressed from the keyboard lands focus on the card (as the question
      // card's first choice does), never on Allow / Deny. A tap, an Inbox row or a notification leaves focus alone.
      const from = document.activeElement;
      if (from instanceof HTMLElement && stripSlotRef.current?.contains(from) && from.matches('[data-strip-action="decide"]:focus-visible')) card.focus({ preventScroll: true });
      restartFlash(highlightMessageId, highlightRing ? 'ask' : 'search');
      onHighlightDone?.();
      return;
    }
    if (!messages.some((m) => m.id === highlightMessageId)) return;
    const landing = landingId(highlightMessageId);
    const thread = groupDiscussionThreads(messages, { foldOpen: askOnly }).find(
      (item) => item.kind === 'thread' && item.turns.some((t) => t.id === landing),
    );
    if (thread && thread.kind === 'thread' && !openThoughts[`thread:${thread.id}`]) {
      setOpenThoughts((prev) => ({ ...prev, [`thread:${thread.id}`]: true }));
      return;
    }
    const el = scrollRef.current?.querySelector<HTMLElement>(`[data-message-id="${CSS.escape(landing)}"]`);
    if (!el) return;
    jumpTo(el, 'center');
    restartFlash(landing, highlightRing ? 'ask' : 'search');
    onHighlightDone?.();
  }, [highlightMessageId, highlightRing, messages, openThoughts, onHighlightDone, pendingApprovals]);
  useEffect(() => {
    if (!flash?.on) return;
    const t = setTimeout(() => setFlash((now) => (now === flash ? null : now)), flash.kind === 'quote' ? 1600 : 2400);
    return () => clearTimeout(t);
  }, [flash]);

  // Reply: the bot message the next send answers. Cleared on send and when the chat changes.
  const [replyTo, setReplyTo] = useState<ChatMessage | null>(null);
  // steps-path-chip: the steps picked for the next message only. Another team, or a send, puts it back to Lead picks.
  const [stepsPath, setStepsPath] = useState<StepsPath>('lead');
  const frameworkTeamId = frameworkTeam?.id ?? null;
  useEffect(() => setStepsPath('lead'), [frameworkTeamId]);
  useEffect(() => {
    setReplyTo(null);
  }, [contextKey]);
  // Another chat's draft, or one a failed send put back: the box fits it (it grows by itself only on typing).
  useLayoutEffect(() => {
    const el = textareaRef.current;
    if (!el || (!el.value && !el.style.height)) return;
    el.style.height = 'auto';
    if (el.value) el.style.height = `${Math.min(el.scrollHeight, 160)}px`;
  }, [composer.id, composer.draft.back]);
  // a-message-sent-again-arrives-once: the text a failed send gave back did arrive and was taken up, so the unchanged box lets it go.
  const firstSend = composer.draft.sent;
  useLayoutEffect(() => {
    if (!firstSend || !sendTakenUp?.(firstSend.id)) return;
    setInputVal('');
    setUploads([]);
    setReplyTo((now) => (now?.id === firstSend.replyTo ? null : now));
    setStepsPath('lead');
    if (textareaRef.current) textareaRef.current.style.height = 'auto';
  }, [firstSend, sendTakenUp]);
  // Two sends lost at once: the second waited with its reply and steps, and takes the box once the first has left it.
  const boxEmpty = !inputVal && uploads.length === 0;
  useEffect(() => {
    const next = boxEmpty ? composer.takeNext() : null;
    if (!next) return;
    setReplyTo(next.replyTo);
    setStepsPath(next.stepsPath ?? 'lead');
  }, [composer.id, boxEmpty]);
  // The @ list and the note under the files were about the chat that was open.
  useLayoutEffect(() => {
    chipUndo.current = null;
    setMentionQuery(null);
    setMentionStartIndex(-1);
    setUploadNote(null);
  }, [composer.id]);
  const focusComposer = () => {
    const ta = textareaRef.current;
    if (!ta) return;
    ta.focus();
    ta.setSelectionRange(ta.value.length, ta.value.length);
  };
  // Continue in a new chat: the message whose request runs, and the one plain line when it failed.
  const [continuing, setContinuing] = useState<string | null>(null);
  const [continueError, setContinueError] = useState<{ id: string; text: string } | null>(null);
  useEffect(() => {
    setContinuing(null);
    setContinueError(null);
  }, [contextKey]);
  useEffect(() => {
    if (!focusComposerKey) return;
    // After the new chat's first paint, so its composer is the one that takes focus
    // Focus on a frame, not after render (kept): an effect after the commit; the composer is already rendered and the frame is cancelled on cleanup
    const raf = requestAnimationFrame(() => focusComposer());
    return () => cancelAnimationFrame(raf);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [focusComposerKey]);
  const continueFrom = async (msg: ChatMessage) => {
    if (!onContinueFrom || continuing) return;
    setContinuing(msg.id);
    setContinueError(null);
    try {
      const err = await onContinueFrom(msg);
      if (err) setContinueError({ id: msg.id, text: err });
    } finally {
      setContinuing((cur) => (cur === msg.id ? null : cur));
    }
  };
  const newestId = messages.length ? messages[messages.length - 1].id : null;
  const continueMenu = (msg: ChatMessage, about: string, align: 'start' | 'end', reveal?: 'hover') =>
    onContinueFrom &&
    canContinueFrom({
      chatKind: home?.kind,
      threadKind,
      message: msg,
      newest: msg.id === newestId,
      streaming: isStreaming,
      botSession: false,
    }) ? (
      <MessageMore
        messageId={msg.id}
        about={about}
        align={align}
        reveal={reveal}
        busy={continuing === msg.id}
        busyLabel="Starting a new chat…"
        items={[{ label: CONTINUE_LABEL, run: () => void continueFrom(msg) }]}
      />
    ) : null;
  const startReply = (msg: ChatMessage) => {
    if (msg.id !== replyTo?.id) composer.changed();
    setReplyTo(msg);
    setChangeFor(null);
    focusComposer();
  };
  // reply-chrome part 2: Change… starts a reply whose placeholder asks what to change; any other reply drops it.
  const [changeFor, setChangeFor] = useState<string | null>(null);
  useEffect(() => {
    if (!replyTo) setChangeFor(null);
  }, [replyTo]);
  const [approving, setApproving] = useState<string | null>(null);
  /** The chip's name: the bot by id or name, else this chat's title. */
  const replyBotName = (msg: ChatMessage) => {
    return botDisplayName(msg.sender_id, knownBots);
  };
  // C1: the newest bot reply, for the peek above the composer while the chat is hidden.
  const peek = useMemo(() => {
    if (!chatHidden) return null;
    for (let i = messages.length - 1; i >= 0; i--) {
      const m = messages[i];
      if (m.sender_role !== 'kwant' || !m.text?.trim()) continue;
      const bot = botOf(m.sender_id, knownBots);
      return { id: m.id, name: botDisplayName(m.sender_id, knownBots), kwantId: bot?.id, at: localClock(m.created_at), text: excerptOf(m.text, 140) };
    }
    return null;
  }, [chatHidden, messages, knownBots]);
  const cancelReply = () => {
    composer.changed();
    setReplyTo(null);
    setChangeFor(null);
    focusComposer();
  };
  /**
   * Jumps to a quote's original: opens its folded discussion if needed, centres it, moves focus there
   * and rings it. False when it isn't loaded in this chat.
   */
  const [quoteJump, setQuoteJump] = useState<{ id: string; n: number } | null>(null);
  const showOriginal = (id: string): boolean => {
    if (!messages.some((m) => m.id === id)) return false;
    stickRef.current = false;
    setQuoteJump((p) => ({ id, n: (p?.n ?? 0) + 1 }));
    return true;
  };
  useEffect(() => {
    if (!quoteJump) return;
    const landing = landingId(quoteJump.id);
    const thread = groupDiscussionThreads(messages, { foldOpen: askOnly }).find((item) => item.kind === 'thread' && item.turns.some((t) => t.id === landing));
    if (thread && thread.kind === 'thread' && !openThoughts[`thread:${thread.id}`]) {
      setOpenThoughts((prev) => ({ ...prev, [`thread:${thread.id}`]: true }));
      return;
    }
    const el = scrollRef.current?.querySelector<HTMLElement>(`[data-message-id="${CSS.escape(landing)}"]`);
    setQuoteJump(null);
    if (!el) return;
    jumpTo(el, 'center');
    if (el.tabIndex < 0 || el.hasAttribute('tabindex')) el.focus({ preventScroll: true });
    // 30q: same race-free restart as search and approvals, so a second click on a quote always rings again.
    restartFlash(landing, 'quote');
  }, [quoteJump, messages, openThoughts]);

  // Thumbs on the bot's newest question are a yes or no; once one has answered it, they're feedback again.
  const [answered, setAnswered] = useState<ReadonlySet<string>>(() => new Set());
  const questionId = questionMessageId(messages, isStreaming);
  // reply-chrome part 1: Inbox done items (finished, to review) by the reply they point at, for the Done marker.
  const inboxData = useInbox().data;
  const doneItems = useMemo(() => doneItemsOf([...(inboxData?.items ?? []), ...(inboxData?.batch_items ?? [])]), [inboxData]);
  // reply-chrome part 2: the newest message, when it's a bot reply asking for an OK and nothing else is open.
  // 22r: a 👍 that answered it counts as answered for good, across the turn-end reload.
  const approveId = useMemo(() => {
    const last = messages[messages.length - 1];
    if (archived) return null;
    return approveRowId(last, last ? parseMetaObject(last.meta) : null, { busy: isStreaming || !!awaitingAnswer || pendingApprovals.length > 0, answered });
  }, [messages, isStreaming, awaitingAnswer, pendingApprovals.length, answered, archived]);
  const approve = async (msg: ChatMessage) => {
    if (approving) return;
    setApproving(msg.id);
    playSfx('click');
    followNewest();
    // 18e: remember the row so focus can come back to the composer instead of the page top.
    const row = (document.activeElement as HTMLElement | null)?.closest?.('[data-approve-row]') ?? null;
    try {
      const sent = await onSendMessage(APPROVE_TEXT, [], { replyTo: msg });
      // A failed send keeps the row (it is still the newest message) and offers the words in the composer.
      if (sent === false) setInputVal((now) => now || APPROVE_TEXT);
    } finally {
      setApproving(null);
      // After React commits (the row may unmount, the button re-enables), check where focus ended up.
      setTimeout(() => {
        const active = document.activeElement;
        const focusLost = !active || active === document.body || !active.isConnected;
        const inRow = !!row && row.isConnected && !!active && row.contains(active);
        if (refocusAfterApprove({ phone, focusLost, inRow })) focusComposer();
      }, 0);
    }
  };
  const react = async (msg: ChatMessage, reaction: Reaction | null): Promise<boolean> => {
    const result = await onReact?.(msg, reaction);
    if (result?.answered) setAnswered((prev) => new Set(prev).add(msg.id));
    return result ? result.ok : true;
  };

  // 26d: the line under a reply opens its Details at the step that failed or didn't run (a nonce per message).
  const [detailsAsk, setDetailsAsk] = useState<Record<string, number>>({});
  const askDetails = (id: string) => setDetailsAsk((m) => ({ ...m, [id]: (m[id] ?? 0) + 1 }));
  // new-look-composer C1: with Show more detail on, reasoning starts open; a toggle by hand is kept per message.
  const moreDetail = useMoreDetail();
  const toggleThought = (id: string) => {
    setOpenThoughts((prev) => ({ ...prev, [id]: !(prev[id] ?? moreDetail) }));
  };

  // 31u: one 2 s Copied window for the list. A click on any reply restarts it, and unmount clears it.
  const copyTimer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  useEffect(() => () => clearTimeout(copyTimer.current), []);
  const handleCopy = async (text: string, id: string) => {
    const ok = await copyText(text);
    setCopiedId({ id, ok });
    if (ok) playSfx('click');
    clearTimeout(copyTimer.current);
    copyTimer.current = setTimeout(() => setCopiedId(null), 2000);
  };

  const patchUpload = (key: string, patch: Partial<PendingUpload>) =>
    patchDraftUpload(key, (u) => ({ ...u, ...patch }));

  const startUpload = (key: string, file: File) => {
    const { signal, end } = trackUpload(key);
    const upload = uploadWithRetry(file, (progress) => patchUpload(key, { progress, retrying: false }), signal, {
      onRetrying: () => patchUpload(key, { retrying: true, progress: 0 }),
    });
    upload.then(end, end);
    upload.then(
      (attachment) => patchUpload(key, { state: 'done', progress: 1, attachment, error: undefined, retrying: false }),
      (err: Error) => {
        if (err.name === 'AbortError') return;
        const retryable = !(err instanceof UploadError) || uploadRetryable(err.status, err.code);
        patchUpload(key, { state: 'error', error: err.message, retryable, retrying: false });
      },
    );
  };

  /** Files from the picker, a drop or a paste: checked here, then uploaded right away. */
  const addFiles = (files: File[], extraNotes: string[] = []): string[] => {
    if (removed) return []; // #1814: a deleted bot's chat takes no files (drop, paste or pick).
    if (archived) return [];
    if (!files.length) {
      if (extraNotes.length) setUploadNote(extraNotes.join(' '));
      return [];
    }
    const room = uploadSlotsLeft(uploads);
    const notes: string[] = [...extraNotes];
    if (files.length > room) notes.push(`Up to ${MAX_ATTACHMENTS} files per message; ${files.length - room === 1 ? 'one was' : `${files.length - room} were`} left out.`);
    const added: PendingUpload[] = [];
    for (const file of files.slice(0, room)) {
      const problem = preflightFile(file);
      if (problem) {
        notes.push(problem);
        continue;
      }
      const key = `${Date.now()}-${Math.random().toString(36).slice(2)}`;
      added.push({ key, name: file.name || 'pasted file', size: file.size, mime: file.type || undefined, file, progress: 0, state: 'uploading' });
      startUpload(key, file);
    }
    setUploadNote(notes.length ? notes.join(' ') : null);
    if (added.length) setUploads((list) => [...list, ...added]);
    return added.map((u) => u.key);
  };

  const removeUpload = dropDraftUpload;

  // G3 Point at it: a pick from the browser pane is a composer upload with a `point`
  // 30o: counts the sent messages that carried a pick; the pane turns Point off when it goes up.
  const [sentPicks, setSentPicks] = useState(0);
  const pointSink: PointSink = {
    sentPicks,
    picks: pointPicks(uploads),
    filesLeft: uploadSlotsLeft(uploads),
    start: (label, n, { fromMouse }) => {
      const key = `point-${Date.now()}-${Math.random().toString(36).slice(2)}`;
      setUploads((list) => [...list, { key, name: `pointed-${n}.png`, size: 0, mime: 'image/png', progress: 0, state: 'uploading', point: { label } }]);
      // A mouse pick hands over to the composer only when nothing was typed yet
      if (fromMouse && !inputVal.trim()) textareaRef.current?.focus({ preventScroll: true });
      return key;
    },
    done: (key, pick) =>
      patchDraftUpload(key, (u) => ({
        ...u,
        state: 'done',
        progress: 1,
        mime: pick.picture ? 'image/png' : 'text/plain',
        point: { label: u.point?.label ?? pick.label, pick },
        attachment: { id: pick.attachment_id, name: u.name, mime: pick.picture ? 'image/png' : 'text/plain', size: 0 } as Attachment,
      })),
    fail: dropDraftUpload,
  };

  const retryUpload = (key: string) => {
    const f = uploads.find((u) => u.key === key)?.file;
    if (!f) return;
    patchUpload(key, { state: 'uploading', progress: 0, error: undefined });
    startUpload(key, f);
  };

  // `/idea …` goes in the idea jar, not to a bot (spec §2.3): the field dresses violet and blocks a send it can't take.
  const ideaMode = isIdeaCommand(inputVal);
  const ideaBlocked = ideaMode ? ideaBlockedLine(inputVal, IDEA_MAX, uploads.length > 0) : null;
  // A failed drop's reason, shown while the field still holds the words it gave back.
  const [ideaError, setIdeaError] = useState<{ text: string; line: string } | null>(null);
  const [ideaTried, setIdeaTried] = useState(false);
  useEffect(() => {
    if (!ideaMode) setIdeaTried(false);
  }, [ideaMode]);
  // The one-item "/" popover: shows while the field holds a start of "/idea" and nothing else.
  const slashOpen = !ideaMode && inputVal.length > 0 && inputVal.length < 5 && '/idea'.startsWith(inputVal.toLowerCase()) && !uploads.length;
  const completeIdea = () => {
    setInputVal('/idea ');
    // Focus on a frame, not after render (kept): only Tab, Enter or a click calls this, and React renders that update before the next frame
    requestAnimationFrame(() => {
      const el = textareaRef.current;
      if (el) {
        el.focus();
        el.setSelectionRange(6, 6);
      }
    });
  };

  // Send waits for dictation to finish, like it waits for uploads.
  // #1815: and for the connection to come back; the text stays in the box meanwhile.
  const canSend = !removed && !dict.busy && !offline && (ideaMode ? !ideaBlocked : composerReady(inputVal, uploads));
  // The line under the field: too long or a file shows at once; an empty idea only once Enter was tried.
  const ideaLine = (ideaError && ideaError.text === inputVal ? ideaError.line : null) ?? (ideaBlocked && (ideaTried || ideaLength(inputVal) > 0 || uploads.length > 0) ? ideaBlocked : null);
  const stillUploading = uploads.some((u) => u.state === 'uploading');

  const handleSubmit = (e?: React.FormEvent) => {
    if (e) e.preventDefault();
    // #1814: a deleted bot gets nothing; the text stays in the box.
    if (removed || dict.busy) return;
    // #1815: offline, Send waits: nothing is sent and the text stays.
    if (offline) return;
    dict.noteSent();
    // A reply in progress doesn't block the next message (it waits its turn); a team discussion does.
    if (ideaMode) {
      // Ideas never wait on a reply or a discussion: the jar is not a bot.
      if (ideaBlocked) {
        setIdeaTried(true);
        return;
      }
      const draft = inputVal;
      const draftKey = contextKey;
      playSfx('click');
      const sent = onSendMessage(draft.trim(), [], undefined);
      setInputVal('');
      if (textareaRef.current) textareaRef.current.style.height = 'auto';
      if (sent && typeof (sent as Promise<unknown>).then === 'function')
        void (sent as Promise<boolean | string | void>).then((r) => {
          // A failed drop gives the words back to the chat it came from, with the reason under the field while it is open.
          if (typeof r === 'string') setInputVal((now) => (now ? now : draft));
          if (typeof r === 'string' && contextKeyRef.current === draftKey) {
            setIdeaError({ text: draft, line: r });
          }
        });
      return;
    }
    // While the only open thing is a question, a typed message answers it (the server closes the question).
    if (!canSend || (isStreaming && discussionState?.inProgress && !askOnly)) return;
    playSfx('click');
    followNewest();
    const replying = replyTo;
    // PX-01: a send that fails gives the text and files back (never lost), unless the person typed something new.
    const draftText = inputVal;
    const draftUploads = uploads;
    const draftKey = contextKey;
    const refs = readyAttachments(uploads);
    const steps = frameworkTeam && stepsPath !== 'lead' ? stepsPath : undefined;
    // Given back by a failed send and not changed since: the same message, so the same id.
    const again = composer.draft.sent;
    const first = again && again.replyTo === replying?.id ? again : { id: newSendId(), replyTo: replying?.id };
    const sent = onSendMessage(inputVal.trim(), refs, { clientId: first.id, ...(replying ? { replyTo: replying } : {}), ...(steps ? { stepsPath: steps } : {}) });
    if (steps) setStepsPath('lead');
    if (!hintDone) {
      markHintLearned();
      setHintDone(true);
    }
    if (refs.some((r) => r.point)) setSentPicks((n) => n + 1);
    setReplyTo(null);
    // A send that fails keeps the reply, the steps pick, the text and the files, unless the person has moved on.
    if (sent && typeof (sent as Promise<unknown>).then === 'function')
      void (sent as Promise<boolean | void>).then((ok) => {
        if (ok !== false) return;
        // Another failed send is in the box: this one waits, with all that belongs to it.
        if (!composer.giveBack(draftText, draftUploads, first) && composer.wait({ text: draftText, uploads: draftUploads, sent: first, replyTo: replying, stepsPath: steps })) return;
        // Moved to another chat meanwhile: the toast says it; this chat's box stays as it is (QA F1).
        if (contextKeyRef.current !== draftKey) return;
        if (replying) setReplyTo((now) => now ?? replying);
        if (steps) setStepsPath((now) => (now === 'lead' ? steps : now));
        setInputVal((now) => (now ? now : draftText));
        setUploads((now) => (now.length ? now : draftUploads));
        // The box grows only on typing; fit it to the text that came back (two lines on a phone).
        afterRender(() => {
          const el = textareaRef.current;
          if (!el) return;
          el.style.height = 'auto';
          el.style.height = `${Math.min(el.scrollHeight, 160)}px`;
        });
      });
    // The bots this goes to blink once, so you see who received it. The bot whose chat this is also perks up
    // (living avatars: wide eyes, "o", one hop on its live avatars); an @mentioned bot keeps the plain blink.
    const directId = home?.kind === 'bot' ? home.bot?.id : undefined;
    recipientsOf(inputVal, activeKwants, directId).forEach(moodNoticed);
    if (directId) perkBot(directId);
    setInputVal('');
    setUploads([]);
    setUploadNote(null);
    setMentionQuery(null);
    setMentionStartIndex(-1);
    if (textareaRef.current) {
      textareaRef.current.style.height = 'auto';
    }
  };

  const handleKeyDown = (e: React.KeyboardEvent<HTMLTextAreaElement>) => {
    if (leaveToIme(e)) return;
    // Backspace in an empty composer takes back the last part of the page that was picked
    if (e.key === 'Backspace' && !inputVal && !e.repeat) {
      const lastPick = [...uploads].reverse().find((u) => u.point);
      if (lastPick) {
        e.preventDefault();
        removeUpload(lastPick.key);
        return;
      }
    }
    if (slashOpen && (e.key === 'Tab' || (e.key === 'Enter' && !e.shiftKey))) {
      e.preventDefault();
      completeIdea();
      return;
    }
    if (isMentionOpen) {
      if (e.key === 'ArrowDown') {
        e.preventDefault();
        setSelectedIndex((prev) => (prev + 1) % matchingItems.length);
        return;
      }
      if (e.key === 'ArrowUp') {
        e.preventDefault();
        setSelectedIndex((prev) => (prev - 1 + matchingItems.length) % matchingItems.length);
        return;
      }
      if (e.key === 'Enter' || e.key === 'Tab') {
        e.preventDefault();
        if (matchingItems[safeSelectedIndex]) {
          handleSelectMention(matchingItems[safeSelectedIndex]);
        }
        return;
      }
      if (e.key === 'Escape') {
        e.preventDefault();
        chipClose.current = 'dismiss';
        setMentionQuery(null);
        return;
      }
    }

    if (e.key === 'Escape' && replyTo) {
      e.preventDefault();
      composer.changed();
      setReplyTo(null);
      return;
    }

    if (e.key === 'Enter' && !e.shiftKey) {
      e.preventDefault();
      handleSubmit();
    }
  };

  // "Ask about this" on a Smart Results row, card or finding: fill in the composer, never send.
  const setInputValRef = useRef(setInputVal);
  setInputValRef.current = setInputVal;
  useEffect(() => {
    const prefill = (e: Event) => {
      const text = (e as CustomEvent<{ text?: unknown }>).detail?.text;
      if (typeof text !== 'string' || !text) return;
      if (archivedRef.current) {
        toastRef.current?.('This channel is archived', 'Restore it to ask here.');
        return;
      }
      setInputValRef.current((prev) => withPrefill(prev, text));
      // After the render that shows the new text: the caret and height need it (the event can come from any caller)
      afterRender(() => {
        const el = textareaRef.current;
        if (!el) return;
        el.focus();
        el.setSelectionRange(el.value.length, el.value.length);
        el.style.height = 'auto';
        el.style.height = `${Math.min(el.scrollHeight, 160)}px`;
      });
    };
    window.addEventListener(COMPOSE_PREFILL_EVENT, prefill);
    return () => window.removeEventListener(COMPOSE_PREFILL_EVENT, prefill);
  }, []);

  const handlePromptSuggestion = (prompt: string) => {
    setInputVal(prompt);
    playSfx('click');
    if (textareaRef.current) {
      textareaRef.current.focus();
    }
  };

  // 33j: memoized, so the message rows (MessageRows' deps) don't see a new map on every render
  const retries = useMemo(() => (archived ? new Map<string, never>() : retryTargets(messages)), [messages, archived]);
  const retrySend = async (target: { text: string; attachments: AttachmentRef[] }) => {
    followNewest();
    if ((await onSendMessage(target.text, target.attachments, { retry: true })) === false) throw new Error('not sent');
  };
  // failed-handoff-retry: a hand-off's thread retries the hand-off itself (or offers no Retry), never a resend.
  const handOffThread = threadKind === 'delegation';
  const retryFor = (id: string) => (stripRetry || (handOffThread && !handOffTaskId) ? null : retries.get(id));
  const retryTaskHere = async () => {
    if ((await awayApi.retryTask(handOffTaskId!)) === NOT_NOW) throw new Error('not sent');
  };
  const retryHere = handOffThread && handOffTaskId ? retryTaskHere : retrySend;
  // isolation-notice-once: measured before the first paint, so the strip doesn't flash under the card.
  // Hide chat puts the card away too, so the strip says it there.
  isolationCardsRef.current = chatHidden ? [] : isolationCardAsks(stripAsks, messages, (id) => canRun !== false && !!retryFor(id));
  stripNowRef.current = { asks: stripAsks.map((a) => a.id).join(' '), count: stripAsks.length, onCards: isolationInView };
  const isolationCardsKey = isolationCardsRef.current.join(' ');
  useLayoutEffect(() => checkApprovalVisible(), [isolationCardsKey]);

  const switchNoteFor = useMemo(
    () => assignSwitchNotes(switchNotes ?? [], messages, (m) => botDisplayName(m.sender_id, knownBots)),
    [switchNotes, messages, knownBots],
  );
  // P4: each turn's shared files move under their bot's reply, and repeats of one file fold into the newest.
  // While a bot's live row is on screen, its shares this turn sit under that row from the start (Mira, P4).
  const liveRowShown = isStreaming && !grouped && !deciding && routingState?.phase !== 'deciding' && !discussionState?.inProgress;
  const liveBot = liveRowShown && streamingSpeakerName ? streamingSpeakerName : null;
  const arranged = useMemo(() => arrangeSharedFiles(messages, knownBots, liveBot), [messages, knownBots, liveBot]);
  const liveShareIds = useMemo(() => new Set(arranged.live.map((m) => m.id)), [arranged.live]);
  // 14c: an answer given on a question card shows once, on the card; its saved "You" message is not
  // drawn while that card is loaded (nothing folds when this chat doesn't draw question cards).
  const askCards = !!renderQuestion;
  // one-ask-one-reply F2 (#1808): a reply kwant's check continued folds into the reply it continues (`under`); one whose
  // first reply isn't loaded stays a reply of its own with the same head line (`loose`).
  const { listed, continued, savedAnswers } = useMemo(() => {
    const folded = askCards ? foldedAnswerIds(arranged.messages) : null;
    const kept = folded?.size ? arranged.messages.filter((m) => !folded.has(m.id)) : arranged.messages;
    const f = foldContinuations(kept);
    const savedAnswers = folded?.size ? foldedAnswerTexts(arranged.messages, folded) : null;
    return { listed: f.list, continued: { under: f.under, loose: f.loose }, savedAnswers };
  }, [arranged.messages, askCards]);
  // 32l: a teammate that waits on another gets a second `delegation_started` (same delegation_id) when it starts.
  // Only the first one on screen is the live handoff card; later ones are the quiet line with their own text.
  // not-started-says-it-once: `reasonBelow` is the hand-offs whose result here says why they never began.
  const { repeatStarts, reasonBelow } = useMemo(() => {
    const seen = new Set<string>();
    const repeats = new Set<string>();
    const told = new Set<string>();
    for (const m of renderDelegation ? listed : []) {
      const d = m.meta ? parseDelegationMeta(m.meta) : null;
      if (d && notStartedReason(d, m.text)) told.add(d.delegation_id);
      if (d?.kind !== 'delegation_started') continue;
      if (seen.has(d.delegation_id)) repeats.add(m.id);
      else seen.add(d.delegation_id);
    }
    return { repeatStarts: repeats, reasonBelow: told };
  }, [listed, renderDelegation]);
  const liveNote = isStreaming ? liveSwitchNote(switchNotes ?? [], switchNoteFor, streamingSpeakerName || title) : null;
  // 36d (working-scene/design.md §5): the scene's region goes with the scene, so the end of the turn is said once
  // here: "Quant replied." or, after the composer's Stop, "Quant stopped.". Not on opening another chat.
  const [turnEndSaid, setTurnEndSaid] = useState('');
  // #1814: "replied." only once a reply is really here (a failed send or a deleted bot ends the live row too).
  const replyIdNow = useMemo(() => lastReplyId(messages), [messages]);
  const replyIdRef = useRef(replyIdNow);
  replyIdRef.current = replyIdNow;
  const liveTurnRef = useRef<{ name: string; key: string | undefined; replyBefore: string | null } | null>(null);
  const [replyAwaited, setReplyAwaited] = useState<{ name: string; key: string | undefined; replyBefore: string | null } | null>(null);
  const stopPressedRef = useRef(false);
  useEffect(() => {
    if (isStreaming) {
      liveTurnRef.current = { name: streamingSpeakerName || title, key: contextKey, replyBefore: replyIdRef.current };
      setTurnEndSaid('');
      setReplyAwaited(null);
      return;
    }
    const was = liveTurnRef.current;
    liveTurnRef.current = null;
    const stopped = stopPressedRef.current;
    stopPressedRef.current = false;
    if (!was || was.key !== contextKey) return;
    const replied = !!replyIdRef.current && replyIdRef.current !== was.replyBefore;
    const words = turnEndWords(was.name, { stopped, replied });
    if (words) setTurnEndSaid(words);
    // The saved reply can land a moment after the live row goes: wait for it a little, then say nothing.
    else setReplyAwaited(was);
  }, [isStreaming, contextKey]); // eslint-disable-line react-hooks/exhaustive-deps
  useEffect(() => {
    if (!replyAwaited) return;
    if (replyAwaited.key !== contextKey || removed) {
      setReplyAwaited(null);
      return;
    }
    if (replyIdNow && replyIdNow !== replyAwaited.replyBefore) {
      setReplyAwaited(null);
      setTurnEndSaid(turnEndWords(replyAwaited.name, { stopped: false, replied: true }) ?? '');
      return;
    }
    const id = window.setTimeout(() => setReplyAwaited(null), REPLY_GRACE_MS);
    return () => window.clearTimeout(id);
  }, [replyAwaited, replyIdNow, contextKey, removed]);
  useEffect(() => {
    if (!turnEndSaid) return;
    const id = window.setTimeout(() => setTurnEndSaid(''), 5000);
    return () => window.clearTimeout(id);
  }, [turnEndSaid]);

  // Replies that arrive while the chat is open slide in; the first load and a stream handing over to its saved copy do not
  // `landed`: bot replies that are a stream handing over to its saved copy (Ada's "one bot on screen while it works":
  // the row avatar comes back with one hop, the bot stepping away from the laptop). The saved copy can mount while the
  // live row is still up, so the hop waits for `!isStreaming`: it plays as the live row leaves, not beside it.
  const freshTrack = useRef<{ key: string | undefined; seen: Set<string> | null; fresh: Set<string>; landed: Set<string>; streamEnded: number; wasStreaming: boolean }>({
    key: undefined,
    seen: null,
    fresh: new Set(),
    landed: new Set(),
    streamEnded: 0,
    wasStreaming: false,
  });
  {
    const t = freshTrack.current;
    if (isStreaming) t.wasStreaming = true;
    else if (t.wasStreaming) {
      t.wasStreaming = false;
      t.streamEnded = Date.now();
    }
    if (t.key !== contextKey || t.seen === null) {
      t.key = contextKey;
      t.seen = new Set(messages.map((m) => m.id));
      t.fresh = new Set();
      t.landed = new Set();
    } else {
      for (const m of messages) {
        if (t.seen.has(m.id)) continue;
        t.seen.add(m.id);
        if (!isStreaming && Date.now() - t.streamEnded > 2500) t.fresh.add(m.id);
        else if (m.sender_role !== 'user') t.landed.add(m.id);
      }
    }
  }

  // Show it once trials (A29): which trials ended in this tab (SSE); history covers a reload
  const [endedTrials, setEndedTrials] = useState<ReadonlySet<string>>(() => new Set());
  useEffect(() => onContinuity('trial_ended', (t) => setEndedTrials((prev) => (prev.has(t.skill_id) ? prev : new Set(prev).add(t.skill_id)))), []);
  const trialCards = useMemo(() => trialCardsAfter(messages, endedTrials), [messages, endedTrials]);
  // Living avatars: only each bot's newest reply row shows its mood face; older rows keep the plain face (reading stays calm).
  const newestReplies = useMemo(() => newestReplyIds(messages), [messages]);
  // team-needs-you-closed-chip: kwnt's line for each step it closed for the person, so the step's card reads the reason too
  const closedNotes = useMemo(() => {
    const out: Record<string, HumanStepClosedNote> = {};
    for (const m of messages) {
      const note = m.sender_role === 'system' && m.meta ? parseHumanStepClosedNote(m.meta) : null;
      if (note) out[note.human_step_id] = note;
    }
    return out;
  }, [messages]);
  // Each failed turn adds a setup card; only the newest shows, older ones don't render.
  const newestSetup = useMemo(() => newestSetupId(messages), [messages]);

  // The landed set is spent once the live row is gone and the rows have drawn: a later re-render, scroll-back or
  // remount never hops again (ModernAvatar's own effects run before this one).
  useEffect(() => {
    if (!isStreaming && freshTrack.current.landed.size) freshTrack.current.landed.clear();
  });

  // `prev`: the message shown just above, so a kwant line under another sits close to it (0.9.5 F5)
  const renderMessage = (msg: ChatMessage, prev?: ChatMessage) => {
    const interruption = parseInterruption(msg);
    if (interruption)
      return (
        <InterruptedNotice
          key={msg.id}
          messageId={msg.id}
          interruption={interruption}
          retry={retryFor(msg.id)}
          onRetry={retryHere}
          handOff={handOffThread}
          onFixAccount={onOpenAccounts}
          flash={flashId === msg.id}
        />
      );
    const isolation = parseIsolationFailed(msg);
    if (isolation)
      return (
        <IsolationNotice
          key={msg.id}
          messageId={msg.id}
          meta={isolation}
          text={msg.text}
          retry={canRun === false ? null : retryFor(msg.id)}
          onRetry={retryHere}
          onOpenComputerSettings={onOpenComputerSettings}
          onOpenAccounts={onOpenAccounts}
          onChangeTeamFolder={onChangeTeamFolder}
          onEditBot={onEditBot}
          flash={flashId === msg.id}
        />
      );
    const requestLimit = parseRequestLimit(msg);
    if (requestLimit)
      return (
        <RequestLimitNotice
          key={msg.id}
          messageId={msg.id}
          meta={requestLimit}
          canContinue={canRun !== false && retries.has(msg.id)}
          onSend={async (text) => {
            followNewest();
            if ((await onSendMessage(text, [])) === false) throw new Error('not sent');
          }}
          flash={flashId === msg.id}
        />
      );
    const meta = msg.meta && renderDelegation ? parseDelegationMeta(msg.meta) : null;
    if (meta && repeatStarts.has(msg.id)) return <SystemNotice key={msg.id} messageId={msg.id} text={msg.text} flash={flashId === msg.id} />;
    if (meta && renderDelegation) return <React.Fragment key={msg.id}>{renderDelegation(msg, meta, flashId === msg.id, meta.kind !== 'delegation_result' && reasonBelow.has(meta.delegation_id))}</React.Fragment>;
    const question = msg.meta && renderQuestion ? parseQuestionMeta(msg.meta) : null;
    if (question && renderQuestion) return <React.Fragment key={msg.id}>{renderQuestion(msg, { ...question, saved_answer: savedAnswers?.get(question.question_id) }, flashId === msg.id)}</React.Fragment>;
    const humanStep = msg.meta && renderHumanStep ? parseHumanStepMeta(msg.meta) : null;
    if (humanStep && renderHumanStep)
      return <React.Fragment key={msg.id}>{renderHumanStep(msg, withClosedNote(humanStep, closedNotes[humanStep.human_step_id]), flashId === msg.id)}</React.Fragment>;
    const suggestion = msg.meta && renderMcpSuggestion ? parseSuggestionMeta(msg.meta) : null;
    if (suggestion && renderMcpSuggestion) return <React.Fragment key={msg.id}>{renderMcpSuggestion(msg, suggestion, flashId === msg.id)}</React.Fragment>;
    const connection = msg.meta && renderConnectionSuggestion ? parseConnectionMeta(msg.meta) : null;
    if (connection && renderConnectionSuggestion)
      return <React.Fragment key={msg.id}>{renderConnectionSuggestion(msg, connection, flashId === msg.id)}</React.Fragment>;
    const watch = msg.meta && renderWatchReport ? parseWatchMeta(msg.meta) : null;
    if (watch && renderWatchReport) return <React.Fragment key={msg.id}>{renderWatchReport(msg, watch, flashId === msg.id)}</React.Fragment>;
    const botPlan = msg.meta && renderBotPlan ? parseBotPlanMeta(msg.meta) : null;
    if (botPlan && renderBotPlan) return <React.Fragment key={msg.id}>{renderBotPlan(msg, botPlan, flashId === msg.id)}</React.Fragment>;
    const botAction = msg.meta && renderBotAction ? parseBotActionMeta(msg.meta) : null;
    if (botAction && renderBotAction) return <React.Fragment key={msg.id}>{renderBotAction(msg, botAction, flashId === msg.id)}</React.Fragment>;
    const toolFailure = msg.meta ? parseToolFailureMeta(msg.meta) : null;
    if (toolFailure)
      return (
        <ToolFailureLine
          key={msg.id}
          meta={toolFailure}
          messageId={msg.id}
          flash={flashId === msg.id}
          tight={!!prev?.meta && !!(parseToolFailureMeta(prev.meta) || parseToolNoteMeta(prev.meta))}
          onFix={onOpenConnections}
        />
      );
    const toolNote = msg.meta ? parseToolNoteMeta(msg.meta) : null;
    if (toolNote)
      return (
        <ToolNoteLine
          key={msg.id}
          meta={toolNote}
          messageId={msg.id}
          botName={botDisplayName(toolNote.kwant_id ?? msg.sender_id, knownBots)}
          flash={flashId === msg.id}
          onOpen={onOpenToolNote}
        />
      );
    const yesUsed = msg.meta ? parseStandingYesUsed(msg.meta) : null;
    if (yesUsed) return <StandingYesLine key={msg.id} meta={yesUsed} text={msg.text} messageId={msg.id} flash={flashId === msg.id} />;
    const teamRule = msg.meta ? parseTeamRule(msg.meta) : null;
    if (teamRule) return <TeamRuleLine key={msg.id} meta={teamRule} messageId={msg.id} flash={flashId === msg.id} onOpenRules={onOpenTeamRules} />;
    const hire = msg.meta && renderHire ? parseHireMeta(msg.meta) : null;
    if (hire && renderHire) return <React.Fragment key={msg.id}>{renderHire(msg, hire, flashId === msg.id)}</React.Fragment>;
    const routeChoice = msg.meta && renderRouteChoice ? parseRouteChoiceMeta(msg.meta) : null;
    if (routeChoice && renderRouteChoice) {
      const asked = messages.find((m) => m.id === routeChoice.user_message_id);
      return <React.Fragment key={msg.id}>{renderRouteChoice(msg, routeChoice, flashId === msg.id, asked?.text)}</React.Fragment>;
    }
    const setup = msg.meta && onOpenAccounts ? parseSetupMeta(msg.meta) : null;
    if (setup && onOpenAccounts && msg.id !== newestSetup) return null;
    if (setup && onOpenAccounts)
      return (
        <div key={msg.id} data-message-id={msg.id} className="kw-row-lazy w-full">
          <SetupNeededCard
            meta={setup}
            botName={botDisplayName(msg.sender_id, knownBots)}
            spaceName={spaceName ?? 'this space'}
            canRun={canRun}
            onOpenAccounts={onOpenAccounts}
            ollamaReady={ollamaReady}
            onRecheck={onRecheckEngines}
            rechecking={recheckingEngines}
            retry={retryFor(msg.id)}
            onSendAgain={retryHere}
            flash={flashId === msg.id}
          />
        </div>
      );
    const budgetNote = parseBudgetNotice(msg.meta);
    if (budgetNote && (budgetNote.kind === 'bot_budget_stopped' || budgetNote.kind === 'bot_budget_warn'))
      return (
        <BudgetNotice
          key={msg.id}
          messageId={msg.id}
          text={msg.text}
          meta={budgetNote}
          onRaise={onRaiseBudget}
          canAct={!(budgetBotId === budgetNote.kwant_id && chatBudget?.state === 'paused')}
          flash={flashId === msg.id}
        />
      );
    const spend = parseSpendStopped(msg.meta);
    if (spend)
      return (
        <SpendStoppedNotice
          key={msg.id}
          messageId={msg.id}
          text={msg.text}
          meta={spend}
          onOpenSettings={onOpenUsage}
          flash={flashId === msg.id}
        />
      );
    const paused = parseBudgetPaused(msg.meta);
    if (paused)
      return (
        <BudgetPausedNotice
          key={msg.id}
          messageId={msg.id}
          text={msg.text}
          meta={paused}
          onContinue={noRun ? undefined : chainBudgetApi.continue}
          flash={flashId === msg.id}
        />
      );
    const capped = parseHandoffCapped(msg.meta);
    if (capped)
      return (
        <HandoffCappedNotice
          key={msg.id}
          messageId={msg.id}
          meta={capped}
          onContinue={noRun ? undefined : chainBudgetApi.continue}
          flash={flashId === msg.id}
        />
      );
    const expired = parseExpiredApproval(msg);
    if (expired)
      return (
        <ExpiredApprovalNotice
          key={msg.id}
          messageId={msg.id}
          text={msg.text}
          expired={expired}
          onRetry={noRun ? undefined : awayApi.retryApproval}
          flash={flashId === msg.id}
        />
      );
    // team-needs-you-closed-chip: kwnt closed a step for the person. The same quiet past-tense line as its card, once,
    // never a card or a new ask. Right under that step's own card the card already says it (Mira fix 1), so nothing;
    // further down the chat it stays, so the end of the chat still says the step closed.
    const closedNote = msg.sender_role === 'system' && msg.meta ? parseHumanStepClosedNote(msg.meta) : null;
    if (closedNote && prev?.meta && parseHumanStepMeta(prev.meta)?.human_step_id === closedNote.human_step_id) return null;
    const closedText = closedNote ? closedReasonLine(closedNote.closed_reason, closedNote.closed_at ?? msg.created_at) : null;
    if (closedText)
      return (
        <div key={msg.id} data-message-id={msg.id} data-hs-closed-note="" role="note" className={`w-full flex justify-center ${flashId === msg.id ? 'kw-flash rounded-xl' : ''}`}>
          <p className="max-w-full px-3 py-1.5 rounded-full text-meta bg-zinc-900/60 border border-zinc-800">
            <HumanStepClosedLine text={closedText} />
          </p>
        </div>
      );
    if (isSystemNotice(msg) && !parseAttachments(msg.meta).length)
      return <SystemNotice key={msg.id} messageId={msg.id} text={msg.text} flash={flashId === msg.id} />;
    // UX audit #5: a routine's run is not the person speaking; it gets its own row, not a "You" bubble
    const routine = routineOf(msg);
    if (routine !== null)
      return (
        <RoutineRow
          key={msg.id}
          messageId={msg.id}
          name={routine}
          text={msg.text}
          body={renderFormattedText(msg.text)}
          at={msg.created_at}
          flash={flashId === msg.id}
          onOpenHistory={onOpenRoutineHistory && routine ? () => onOpenRoutineHistory(routine) : undefined}
        />
      );
    const isUser = msg.sender_role === 'user';
    // desk-host-reply-composer: the host's reply the server saved here (meta `to_guest`) is the "You → Tom" line.
    if (deskGuest && isUser && deskSentTo(msg))
      return <DeskSentRow key={msg.id} line={{ id: msg.id, text: msg.text, at: msg.created_at ?? '', asked_at: msg.created_at ?? '' }} guestName={deskGuest.guestName} />;
    const files = msg.meta ? parseAttachments(msg.meta) : [];
    // A bot's share_file note: the file tiles say it all.
    const filesOnly = files.length > 0 && isSharedFileMessage(msg.meta);
    const isThoughtOpen = openThoughts[msg.id] ?? moreDetail;
    const savedActivity = !isUser && msg.meta ? parseActivityMeta(msg.meta) : null;
    // work-transparency slice 1: this reply's turn wrote a plan (meta.activity.plan, contract v1): "7 steps planned  See plan".
    const plannedCount = msg.sender_role === 'kwant' && !msg.id.startsWith('temp-') ? savedPlanCount(msg.meta) : 0;
    const outcome = replyOutcome(savedActivity?.steps);
    const ranOn = isUser ? null : ranOnLabel(msg.meta);
    // reply-details-model-name: Details names the model like the chip and the bar (per-space store, no fetch).
    const replyModel = isUser ? null : replyModelName(msg.meta, catalogRows, fallbackRows);
    const account = isUser ? null : ranOnAccount(msg.meta);
    const tokens = isUser ? null : replyTokens(msg.tokens_used, msg.meta);
    const cost = isUser ? null : replyCostWords(msg.meta);
    const asksOk = msg.id === approveId;
    // A reply that asks (the Approve row, or the thumbs as yes/no) is never marked done.
    const done = isUser
      ? null
      : doneOf(msg, doneItems, {
          asks: asksOk || (msg.id === questionId && !answered.has(msg.id)),
          notesOnly: onlyNoteSteps(savedActivity?.steps, savedActivity ? null : msg.tool_calls ? parseToolCalls(msg.tool_calls) : null),
        });
    // Any auto-routed channel, not only #general: the server attaches `routing` wherever it picked the bot.
    const routed = isUser ? null : parseRoutingMeta(msg.meta);
    // A stream's saved copy, once the live row is gone: its avatar hops (after a routed reply's 200 ms hand-off).
    const landHop = !isStreaming && newestReplies.has(msg.id) && freshTrack.current.landed.has(msg.id) ? (routed ? 200 : 0) : undefined;
    // Older channel replies still hold a raw [DECISIONS] block: hidden here, its lines shown as chips
    const shownDecisions = isUser ? null : messageDecisions(msg.text, msg.meta);
    const decisions = shownDecisions?.decisions ?? [];
    // desk-host-reply-composer: the bot's raw `[[person]] …` line shows as the hand-off chip.
    const handoff = deskGuest && !isUser ? deskHandoff(shownDecisions ? shownDecisions.text : msg.text, deskBot) : null;
    const text = handoff ? handoff.text : shownDecisions ? shownDecisions.text : msg.text;
    // S-F7: a trial turn that came back empty says so, in muted text, instead of a blank bubble.
    const emptyTrial =
      !isUser && msg.sender_role === 'kwant' && !(text ?? '').trim() && !files.length && msg.results == null && trialOf(msg)
        ? emptyTrialReplyLine(parsePick(activeKwants.find((k) => k.id === msg.sender_id || k.name === msg.sender_id)?.preferred_model).family)
        : null;
    // #1807: the Stopped line and a reply with no words get no thumbs and no Copy
    const rateable = replyRateable(text, msg.meta);
    const workAhead = isUser ? null : parseWorkAhead(msg.meta);
    // 23c: a customer's or a bot's "user" message says who wrote it; the person (Telegram too) and a coding agent as before
    const otherSender = isUser ? otherSenderLabel(msg.meta, knownBots, msg.sender_id) : null;
    const displayName = isUser ? otherSender ?? agentSenderLabel(msg.meta) ?? 'You' : botDisplayName(msg.sender_id, knownBots);
    // 25b: only what you wrote sits on your side (you, you from Telegram, your coding agent). A customer or a bot's
    // chat-API message sits on the left in a neutral bubble. Side and look only; content still follows isUser.
    const onYourSide = isUser && !otherSender;
    // P4: a share that now sits under its bot's reply reads as part of it, without a second header.
    const underReply = !isUser && filesOnly && (arranged.attached.has(msg.id) || liveShareIds.has(msg.id));
    const olderCopies = filesOnly ? arranged.earlier.get(msg.id) : undefined;
    const replyQuote = isUser ? replyRefOf(msg.reply_to) : null;
    // Whose avatar, mood and thread colour the reply shows (Pixel's AvatarMood, drawn by ModernAvatar given a kwantId):
    // Laya's pick, else the bot that sent it, else this bot chat's bot. Unknown everywhere: no mood.
    // chat-avatar-fixes: the sender comes before the chat's bot, so QA's message in TechLead's chat wears QA's look.
    const replyKwantId = isUser
      ? undefined
      : routed?.kwant_id ?? botOf(msg.sender_id, knownBots)?.id ?? (home?.kind === 'bot' ? home.bot?.id : undefined);
    const replyBot = replyKwantId ? knownBots.find((b) => b.id === replyKwantId) : undefined;
    // The style hint the avatar draws from: that bot's saved look or name, as the sidebar does; else the chat's title.
    const replyRole = replyBot ? replyBot.avatar_sprite || replyBot.name : title;
    // kg6b: Pip's own replies (matched by GET /api/guide's id, or the router's "guide" pick) get the tag; their
    // kwant_help result adds the path, the source and Show me, or the not-sure block. Other bots' replies stay as they are.
    // The sender wins over the chat's home bot, so another bot's reply in Pip's own chat stays plain.
    const replyBotId = isUser ? undefined : routed?.kwant_id ?? botOf(msg.sender_id, knownBots)?.id ?? replyKwantId;
    const fromGuide = !isUser && !workAhead && (routed?.basis === 'guide' || (!!guideId && replyBotId === guideId));
    const guideAnswer = fromGuide && msg.tool_calls ? guideAnswerOf(msg.tool_calls) : null;
    const guideRoute = fromGuide && routed?.basis === 'guide' ? pickedLine({ basis: 'guide', kwantName: routed.kwant_name || displayName }) : null;

    // A bot reply's creature thread takes its avatar's colour, resolved with the avatar's own args so the two always agree.
    // kg6b A.7: a not-sure answer keeps the quiet hairline rule instead (the thread's own fallback colour), same geometry.
    const replyThread =
      isUser || onYourSide || workAhead || guideAnswer?.kind === 'notsure' ? undefined : replyThreadStyle(creatureFor(replyRole, displayName, replyKwantId).body);
    return (
      <div
        key={msg.id}
        data-message-id={msg.id}
        data-flash-kind={flashId === msg.id ? flashKind : undefined}
        tabIndex={-1}
        data-shared-under={underReply ? '' : undefined}
        // The log's space-y gap would win over a margin class; inline style pulls the tiles up to the reply's actions
        style={underReply ? { marginTop: '0.5rem' } : undefined}
        className={`kw-row-lazy group/msg flex items-start gap-3.5 w-full rounded-xl focus:outline-none ${onYourSide ? 'ml-auto flex-row-reverse justify-start' : ''} ${
          flashId === msg.id ? (flashKind === 'quote' ? 'kw-flash-quote' : 'kw-flash') : ''
        } ${freshTrack.current.fresh.has(msg.id) ? 'kws-in' : ''}`}
      >
        {/* Phones show the avatar inside the name line instead, so the bubble gets the full width */}
        {underReply ? (
          // Keeps the tiles lined up with the reply bubble above, where the avatar would be
          <span className="hidden sm:block w-9 shrink-0" aria-hidden="true" />
        ) : (
        <span className="hidden sm:contents">
          {/* Laya hand-off: a reply she just routed brings the chosen bot's avatar up into the header */}
          <span className={routed && freshTrack.current.fresh.has(msg.id) ? 'kws-handoff inline-flex' : 'contents'}>
            {otherSender ? (
              <SenderLetter name={otherSender} />
            ) : wideRows ? (
              <ModernAvatar
                role={isUser ? 'user' : replyRole}
                name={displayName}
                size={REPLY_AVATAR}
                kwantId={replyKwantId}
                modelBadge={false}
                face={newestReplies.has(msg.id) ? 'mood' : 'plain'}
                land={landHop}
              />
            ) : null}
          </span>
        </span>
        )}

        <div className={`flex flex-col min-w-0 ${onYourSide ? 'max-w-[85%] sm:max-w-2xl items-end' : isUser ? 'max-w-[85%] sm:max-w-2xl items-start' : 'flex-1 max-w-4xl items-start'}`} data-chat-reply={onYourSide || isUser ? undefined : ''}>
          {underReply ? (
            <span className="sr-only">Shared by {displayName}</span>
          ) : isUser ? (
            // #1278: the time sits next to the name as on a bot reply; on your side the row mirrors, so the name stays by your avatar
            <div className={`flex items-center gap-2 mb-1.5 text-meta text-zinc-400 font-medium max-w-full min-w-0 whitespace-nowrap ${onYourSide ? 'flex-row-reverse' : ''}`} data-sender={otherSender ? 'other' : undefined}>
              <span className={otherSender ? 'text-zinc-200 min-w-0 truncate' : 'text-zinc-200 shrink-0'}>{displayName}</span>
              <MessageTime at={msg.created_at} kind="user" />
              {fromTelegram(parseMetaObject(msg.meta)) && <ViaTelegram />}
            </div>
          ) : (
            // One line, "Name · 3:42 PM"; the model, account, tokens, steps and reasoning wait behind Details
            <>
            {guideRoute && <GuideRouteLine line={guideRoute} />}
            <ReplyMeta
              name={displayName}
              tag={fromGuide ? <GuideTag /> : undefined}
              at={msg.created_at}
              sentToTelegram={sentToTelegram(parseMetaObject(msg.meta))}
              avatar={wideRows ? undefined : <span className={routed && freshTrack.current.fresh.has(msg.id) ? 'kws-handoff inline-flex' : 'inline-flex'} style={{ ['--kw-avatar-cut' as string]: 'var(--kw-surface-main)' }}><ModernAvatar role={replyRole} name={displayName} size={REPLY_AVATAR_PHONE} kwantId={replyKwantId} modelBadge={false} face={newestReplies.has(msg.id) ? 'mood' : 'plain'} land={landHop} /></span>}
              ranOn={ranOn}
              model={replyModel}
              account={account}
              effort={effortWords(msg.reasoning_content)}
              tokens={tokens}
              cost={cost}
              done={done}
              outcome={outcome}
              openRequest={detailsAsk[msg.id]}
              defaultOpen={landedSteps?.id === msg.id && landedSteps.open}
              note={savedFailoverNotice(msg.meta) ?? switchNoteFor.get(msg.id)}
              handoff={savedFailoverHandoff(msg.meta)}
              route={
                routed
                  ? {
                      text: routeWhyText({
                        kwantName: routed.kwant_name,
                        basis: routed.basis,
                        reason: routed.reason,
                        fallback: routed.fallback,
                        matchedTerms: routed.matched_terms,
                        handedBackBy: routed.handed_back_by ? activeKwants.find((k) => k.id === routed.handed_back_by)?.name : undefined,
                      }),
                      fallback: !!routed.fallback,
                      reroute:
                        onSendToOtherBot && questionOf.get(msg.id)
                          ? {
                              key: msg.id,
                              targets: rerouteTargets.filter((k) => k.id !== routed.kwant_id && k.name !== displayName),
                              onPick: (kwantId) => onSendToOtherBot(questionOf.get(msg.id)!, kwantId),
                            }
                          : undefined,
                    }
                  : undefined
              }
            >
              {/* What the reply did: "12 steps · 41s", opening to the steps; each tool call opens inside its step (#1810) */}
              {savedActivity && (
                <SavedActivityList activity={savedActivity} idBase={`act-${msg.id}`} defaultOpen={moreDetail || (landedSteps?.id === msg.id && landedSteps.open)} openRequest={detailsAsk[msg.id]} focusStep={outcome?.stepId ?? null} who={displayName} toolCalls={msg.tool_calls} />
              )}

              {/* Collapsible Reasoning Disclosure (the steps above already hold the thinking when they have it) */}
              {/* 30e: a CLI reply's only "reasoning" is its run line, which Ran on already says; its effort moves there */}
              {msg.reasoning_content && !isCliRunLine(msg.reasoning_content) && !hasThinkingText(savedActivity) && (
                <div className="mb-2 max-w-full">
                  <button
                    type="button"
                    onClick={() => toggleThought(msg.id)}
                    aria-expanded={isThoughtOpen}
                    data-reasoning-toggle=""
                    className="max-w-full min-w-0 flex items-center gap-2 px-3 py-1.5 rounded-xl text-meta text-zinc-400 hover:text-zinc-200 bg-zinc-900/80 hover:bg-zinc-900 border border-zinc-800 hover:border-zinc-700/80 transition-all motion-reduce:transition-none cursor-pointer shadow-sm group"
                  >
                    <Sparkles size={13} className="text-sky-400 group-hover:rotate-12 transition-transform flex-shrink-0" />
                    <span className="truncate min-w-0 sm:max-w-md">
                      {msg.reasoning_content.split('\n')[0].replace(/^🔮\s*/, '')}
                    </span>
                    {isThoughtOpen ? <ChevronDown size={13} className="text-zinc-500 flex-shrink-0" /> : <ChevronRight size={13} className="text-zinc-500 flex-shrink-0" />}
                  </button>

                  {isThoughtOpen && (
                    <div className="mt-1.5 p-3.5 rounded-xl bg-zinc-950/90 border border-zinc-800 text-meta text-zinc-300 whitespace-pre-wrap leading-relaxed shadow-inner max-h-80 overflow-y-auto">
                      {msg.reasoning_content}
                    </div>
                  )}
                </div>
              )}
            </ReplyMeta>
            </>
          )}

          {/* Message Body Bubble */}
          {!filesOnly && (text.trim() || !files.length) && (
          <div className={isUser ? 'relative w-full max-w-2xl' : 'contents'}>
          {isUser && (() => {
            // A "user" message: the overflow sits in the empty gutter beside the bubble, bottom-aligned, no row.
            // Yours: left of your bubble. A customer's or a bot's (25b, on the left): right of theirs.
            const more = continueMenu(msg, messageAbout(otherSender), onYourSide ? 'end' : 'start', 'hover');
            return more ? (
              <div className={onYourSide ? 'absolute right-full bottom-0 mr-1' : 'absolute left-full bottom-0 ml-1'} data-message-more-gutter="">
                {more}
              </div>
            ) : null;
          })()}
          <div
            className={
              onYourSide
                ? `${REPLY_BUBBLE} bg-zinc-800 text-zinc-100 rounded-tr-sm border border-zinc-700/60 max-w-2xl`
                : isUser
                  ? `${REPLY_BUBBLE} ${OTHER_BUBBLE} max-w-2xl`
                  : workAhead
                    ? `${REPLY_BUBBLE} bg-sky-950/15 text-zinc-200 rounded-tl-sm border border-dashed border-sky-400/25`
                    : REPLY_PLAIN
            }
            style={replyThread}
            data-guide-notsure={guideAnswer?.kind === 'notsure' ? '' : undefined}
            data-reply-plain={!isUser && !workAhead ? '' : undefined}
            data-other-bubble={isUser && !onYourSide ? '' : undefined}
            data-work-ahead={workAhead ? '' : undefined}
          >
            {isUser ? (
              <>
                {replyQuote && (
                  <ReplyQuote reply={replyQuote} botName={botNameOf(replyQuote.sender_id, activeKwants)} onOpen={() => showOriginal(replyQuote.id)} />
                )}
                <BubbleFold>
                  <MarkdownRenderer content={msg.text} plain />
                </BubbleFold>
              </>
            ) : workAhead ? (
              <WorkAheadBody messageId={msg.id} text={text} />
            ) : emptyTrial ? (
              <p className="flex items-start gap-2 text-ui leading-5 text-zinc-400" data-empty-trial-reply="">
                <CircleSlash size={14} aria-hidden="true" className="mt-[3px] shrink-0" />
                <span>{emptyTrial}</span>
              </p>
            ) : handoff ? (
              <>
                {(text.trim() || msg.results != null) && <MarkdownRenderer content={text} results={msg.results} messageId={msg.id} />}
                <DeskHandoffChip reason={handoff.reason} />
              </>
            ) : (
              <>
                {continued.loose.has(msg.id) && (
                  <div className="mb-1.5">
                    <ContinuedHead reason={continuationOf(msg.meta)?.reason} />
                  </div>
                )}
                <MarkdownRenderer content={text} results={msg.results} messageId={msg.id} />
              </>
            )}
            {!isUser &&
              continued.under.get(msg.id)?.map((c) => (
                <ContinuedPart key={c.id} id={c.id} reason={continuationOf(c.meta)?.reason}>
                  <MarkdownRenderer content={c.text} results={c.results} messageId={c.id} />
                </ContinuedPart>
              ))}
          </div>
          </div>
          )}
          {guideAnswer && !underReply && <GuideAnswerPieces answer={guideAnswer} replyText={text} />}
          {!isUser && !underReply && <ReplyCheckLine outcome={outcome} onDetails={() => askDetails(msg.id)} />}
          {!isUser && guideLiveLine && parseMetaObject(msg.meta)?.kind === 'guide_welcome' && (
            // kg5: where Pip lives, said live (the stored welcome never names the rail or perch).
            <p className="mt-1 text-meta text-zinc-400" data-guide-live-line>{guideLiveLine}</p>
          )}
          {!isUser && !underReply && keepTarget && saysCantSeeFile(text) && (
            // keep-file-for-bot: the reply says it can't see a file in this chat; Space docs is where every chat can.
            <KeepFilesChip bot={displayName || keepTarget.bot} />
          )}
          {files.length > 0 && <FileTiles files={files} align={onYourSide ? 'end' : 'start'} sharedBy={filesOnly && !isUser ? displayName : undefined} at={msg.created_at ?? null} keep={keepTarget} onViewPage={(f) => viewPage(f, msg.sender_id)} />}
          {isUser && heldNotes?.[msg.id]}
          {filesOnly && !isUser && files.length > 0 && shareInfo(msg.meta).auto && (
            // P4: kwnt posted the turn's last screenshot because the reply claimed a picture and none was shared.
            // 26h: a file an MCP tool made names the app (its preset label, else the server name as typed).
            <p data-shared-auto="" className="mt-1 text-meta text-zinc-500">
              {madeWithCaption(shareInfo(msg.meta).madeWith)}
            </p>
          )}
          {olderCopies && olderCopies.length > 0 && (
            <EarlierCopies
              idBase={`earlier-${msg.id}`}
              sharedBy={displayName}
              copies={olderCopies.map((m) => ({ id: m.id, at: m.created_at ?? null, files: parseAttachments(m.meta) }))}
              onViewPage={(f) => viewPage(f, msg.sender_id)}
            />
          )}
          {/* A shared-file card has no bubble, so the files block (the table or text preview) is mounted here, after the tiles. */}
          {filesOnly && !isUser && msg.results != null && (
            // The column is `items-start`, so without a width cap a long cell stretches the preview past the message.
            <div className="w-full min-w-0 max-w-full">
              <FilesPreviewOnly.Provider value={true}>
                <MarkdownRenderer content="" results={msg.results} messageId={msg.id} />
              </FilesPreviewOnly.Provider>
            </div>
          )}

          {decisions.length > 0 && (
            <DecisionChips
              messageId={msg.id}
              decisions={decisions}
              consulted={consultedNames(msg.meta)}
              onChange={onChangeDecision && !shownDecisions?.readOnly ? (index, picked) => onChangeDecision(msg, index, picked) : undefined}
            />
          )}

          {!isUser && msg.tool_calls && !savedActivity && <ToolCallsList raw={msg.tool_calls} />}

          {done && <DoneCheckLine done={done} />}

          {plannedCount > 0 && <PlannedLine count={plannedCount} botName={displayName} onSeePlan={openWork} />}

          {asksOk && (
            <ApproveRow
              name={displayName}
              busy={approving === msg.id}
              onApprove={() => void approve(msg)}
              onChange={() => {
                startReply(msg);
                setChangeFor(displayName);
              }}
            />
          )}

          {/* Action row (reply-chrome part 3): Reply, the thumbs, then Copy as a quiet icon; smart-result actions portal in after Copy */}
          {/* 0.9.8: on a phone the browsed chip gets its own 44 px row above the action row (it would wrap) */}
          {/* 19f: only when the reply opened pages; BrowsedChip draws nothing otherwise, and the 44 px row was an empty gap */}
          {!isUser && !filesOnly && phone && savedActivity && pagesOfReply(savedActivity.steps).length > 0 && (
            <div className="mt-1 flex items-center min-h-[44px] max-w-full min-w-0" data-phone-browsed-row="">
              <BrowsedChip botName={displayName} steps={savedActivity.steps} live={false} phone onOpen={() => openBrowserFor(msg.id)} />
            </div>
          )}
          {!isUser && !filesOnly && (
            <>
            {/* 19f: on a phone the ghost icons keep one row (no wrap) and the smart-result actions get their own row below */}
            <div
              className={`mt-2 flex ${phone ? 'flex-nowrap' : 'flex-wrap'} items-center gap-0 sm:gap-1 text-zinc-400 text-meta max-w-full min-w-0`}
              data-reply-actions={phone ? 'phone' : 'desktop'}
            >
              {!phone && savedActivity && (
                <BrowsedChip botName={displayName} steps={savedActivity.steps} live={false} onOpen={() => openBrowserFor(msg.id)} />
              )}
              {msg.sender_role === 'kwant' && !workAhead && !archived && !msg.id.startsWith('temp-') && (
                <>
                  {/* desk-host-reply-composer F1: a guest thread has no bot composer, so Reply would be a dead control */}
                  {!deskGuest && <ReplyButton botName={displayName} active={replyTo?.id === msg.id} onReply={() => startReply(msg)} />}
                  {onReact && rateable && (
                    <ReactionButtons
                      messageId={msg.id}
                      reaction={reactionOf(msg.reaction)}
                      asks={msg.id === questionId && !answered.has(msg.id)}
                      onReact={(r) => react(msg, r)}
                    />
                  )}
                </>
              )}
              {rateable && <CopyGhost copied={copiedId?.id === msg.id ? (copiedId.ok ? 'ok' : 'failed') : null} tipId={`copy-tip-${msg.id}`} onCopy={() => handleCopy(text, msg.id)} />}
              {continueMenu(msg, `${displayName}'s reply`, 'start')}
              {!phone && msg.results != null && <SmartActionsSlot messageId={msg.id} />}
            </div>
            {phone && msg.results != null && (
              <div className="mt-1 flex flex-wrap items-center gap-2 text-zinc-400 text-meta max-w-full min-w-0 empty:hidden" data-smart-row="">
                <SmartActionsSlot messageId={msg.id} />
              </div>
            )}
            </>
          )}
          {continueError?.id === msg.id && <MessageMoreError text={continueError.text} align={onYourSide ? 'end' : 'start'} />}
        </div>
      </div>
    );
  };

  // 33a: the chat's items, and where each kept approval line sits among them (Mira's fix 1).
  const chatItems = groupDiscussionThreads(listed, { foldOpen: askOnly });
  const itemTime = (item: (typeof chatItems)[number]) => (item.kind === 'message' ? item.message.created_at : item.turns[item.turns.length - 1]?.created_at);
  const settledPlaced = placeSettled(chatItems.map(itemTime), settledApprovals);
  // desk-host-reply-composer: a reply on its way (its echo), in time order among the messages until the saved copy lands.
  const deskPlaced = placeSettled(chatItems.map(itemTime), deskGuest ? desk.lines : []);
  const renderDeskSent = (line: (typeof desk.lines)[number]) => <DeskSentRow key={line.id} line={line} guestName={deskGuest?.guestName ?? ''} />;
  const renderSettled = (approval: (typeof settledApprovals)[number]) =>
    approval.refused ? (
      <RefusedCustomerCall key={approval.id} approval={approval} />
    ) : approval.denied ? (
      <DeniedInApp key={approval.id} lead={approvalLead(approval)} reason={approval.denied.reason} />
    ) : approval.via === 'app' ? (
      <AllowedInApp key={approval.id} lead={approvalLead(approval)} />
    ) : (
      <AllowedFromTelegram key={approval.id} lead={approvalLead(approval)} />
    );
  const renderItem = (item: (typeof chatItems)[number], n: number, items: typeof chatItems) => {
    if (item.kind === 'message') {
      const trial = trialCards.get(item.message.id);
      const above = items[n - 1];
      // A kept line between two messages starts the next one's header again.
      const prev = above?.kind === 'message' && !trialCards.has(above.message.id) && !settledPlaced.after.has(n - 1) ? above.message : undefined;
      if (!trial) return renderMessage(item.message, prev);
      return (
        <Fragment key={item.message.id}>
          {renderMessage(item.message, prev)}
          <TrialWaitsCard key={`trial:${trial.skill_id}`} skillId={trial.skill_id} kwantId={item.message.sender_role === 'kwant' ? item.message.sender_id : (item.message.direct_kwant_id ?? item.message.sender_id)} onOpenSkills={onOpenSkills} />
        </Fragment>
      );
    }
      const threadKey = `thread:${item.id}`;
      const isThreadOpen = !!openThoughts[threadKey];
      return (
        <div key={threadKey} className="w-full">
          <button
            type="button"
            onClick={() => toggleThought(threadKey)}
            className="sm:ml-[48px] max-w-full flex items-center gap-2.5 px-3 py-1.5 rounded-xl text-meta text-zinc-400 hover:text-zinc-200 bg-zinc-900/60 hover:bg-zinc-900 border border-zinc-800 hover:border-zinc-700/80 transition-all motion-reduce:transition-none cursor-pointer"
          >
            {isThreadOpen ? <ChevronDown size={13} className="text-zinc-500" /> : <ChevronRight size={13} className="text-zinc-500" />}
            <span className="flex -space-x-1.5">
              {item.speakers.map((name) => (
                <ModernAvatar key={name} role={name} name={name} size={18} />
              ))}
            </span>
            <span className="min-w-0 truncate">
              Team discussed • {item.turns.length} {item.turns.length === 1 ? 'turn' : 'turns'} • {item.speakers.join(', ')}
            </span>
          </button>
          {isThreadOpen && (
            <div className="mt-4 ml-2 pl-3 sm:ml-[30px] sm:pl-4 border-l border-zinc-800 space-y-6">
              {item.turns.map((t, i, all) => renderMessage(t, all[i - 1]))}
            </div>
          )}
        </div>
      );
  };
  // 33j: the rows live in MessageRows, which redraws only when something they read changes, never on a keystroke.
  // Everything renderMessage and the list read (and the handlers they hand the rows use), minus the composer's state
  // and React's own setters and refs, which never change. A value missing here leaves a row stale: add it.
  const rowDeps = [
    // props
    messages, canRun, title, spaceName, home, threadKind, isStreaming, budgetBotId, ollamaReady, recheckingEngines,
    rerouteTargets, settledApprovals, heldNotes, renderDelegation, renderQuestion, renderHumanStep, renderMcpSuggestion,
    renderConnectionSuggestion, renderWatchReport, renderBotAction, renderBotPlan, renderHire, renderRouteChoice, onSendMessage,
    onOpenComputerSettings, onOpenAccounts, onChangeTeamFolder, onEditBot, onOpenConnections, onOpenToolNote, onOpenTeamRules,
    onRecheckEngines, onRaiseBudget, onOpenUsage, onSendToOtherBot, onChangeDecision, onReact, onOpenSkills,
    onContinueFrom, onVmOpenByPerson, onToggleVmPane, handOffTaskId, stripRetry,
    // ChatView's own
    listed, continued, savedAnswers, askOnly, trialCards, openThoughts, retries, flashId, flashKind, repeatStarts, reasonBelow, knownBots, chatBudget,
    approveId, doneItems, questionId, answered, activeKwants, arranged, liveShareIds, detailsAsk, switchNoteFor,
    questionOf, approving, phone, replyTo, copiedId, continueError, continuing, newestId, vmOpen,
    deskGuest, deskBot, desk.lines, newestSetup, guideId, archived,
    // reply-details-model-name: Details' Ran on names the model from these (the catalog arrives after idle).
    catalogRows, fallbackRows,
    // cloud-hides-the-internal-model-name: Details' effort and run line are read differently on kwant Cloud.
    hosted,
  ];
  const drawRows = () => (
    <>
      {settledPlaced.after.get(-1)?.map(renderSettled)}
      {deskPlaced.after.get(-1)?.map(renderDeskSent)}
      {chatItems.map((item, n, items) => {
        // 33a: kept approval lines sit after the item that came before their card.
        const linesAfter = settledPlaced.after.get(n);
        const sentAfter = deskPlaced.after.get(n);
        if (linesAfter || sentAfter)
          return (
            <Fragment key={`settled-after:${item.kind === 'message' ? item.message.id : item.id}`}>
              {renderItem(item, n, items)}
              {linesAfter?.map(renderSettled)}
              {sentAfter?.map(renderDeskSent)}
            </Fragment>
          );
        return renderItem(item, n, items);
      })}
      {deskPlaced.end.map(renderDeskSent)}
    </>
  );
  const drawRowsRef = useRef(drawRows);
  drawRowsRef.current = drawRows;
  const drawLiveShares = () => arranged.live.map((m) => renderMessage(m));
  const drawLiveSharesRef = useRef(drawLiveShares);
  drawLiveSharesRef.current = drawLiveShares;

  // The empty chat shows a home (a bot's own chat, #general, or a team's chat) instead of a bare pane and a row of chips
  // Nothing in the chat yet and nothing on its way: no message, reply, queued turn, routing or waiting card.
  const chatIsEmpty = messages.length === 0 && !isStreaming && !queued && !deciding && pendingApprovals.length === 0;
  // desk-guest-home-and-landed-empty: never in a front desk guest's thread, even while its messages load: the host
  // replies to the guest there ("Reply to Tom") and can't start a bot turn, so neither the home nor Suggested shows.
  const showHome =
    !!home &&
    (home.kind === 'bot' || home.kind === 'general' || (home.kind === 'team' && !!home.team) || (home.kind === 'channel' && !!home.channel)) &&
    !welcome && !deskGuest && chatIsEmpty;
  // The home and Get started (the welcome) both open at their top (13d, 29u); once anything is in, the chat pins to the bottom.
  homeShowingRef.current = showHome || (!!welcome && chatIsEmpty);
  // first-screen E: nothing can run and Get started (the welcome) isn't on screen. The home shows it in place of its asks.
  const accountCard = accountCardShows({ canRun, getStartedShowing: !!welcome });
  // Who answers what's typed: the chat decides, an @mention overrides
  const target = answerTarget({
    kind: home?.kind ?? 'channel',
    text: inputVal,
    botName: home?.bot?.name ?? title,
    teamName,
    names: activeKwants.map((k) => mentionHandle(k.name)).concat(activeTeams.map((t) => t.name)),
    bots: activeKwants.map((k) => k.name),
    teams: activeTeams.map((t) => t.name),
  });

  // ---------- 0.8.0 drop files into the chat (design.md §2–§6) ----------
  // Who gets the files: the same answer as the "Answers:" hint, so the two never disagree.
  const mentioned = target.kind === 'mention' ? target.label.replace(/^@/, '') : '';
  const typedWho = target.who;
  const mentionedBot = typedWho
    ? activeKwants.find((k) => typedWho.type === 'kwant' && k.name === typedWho.name)
    : mentioned ? activeKwants.find((k) => mentionHandle(k.name).toLowerCase() === mentioned.toLowerCase()) : undefined;
  const asDropBot = (k: { id: string; name: string; avatar_sprite?: string }): DropBot => ({ id: k.id, name: k.name, avatar: k.avatar_sprite });
  const roomBots: DropBot[] = (teamMembers?.length ? teamMembers : activeKwants).map(asDropBot);
  // A team @mention shows that team's bots, like a room (#478 M4); never a made-up face for the team.
  const mentionedTeamName = mentioned.replace(/ team$/i, '');
  const mentionedTeam = typedWho
    ? activeTeams.find((t) => typedWho.type === 'team' && t.name === typedWho.name)
    : mentioned && !mentionedBot
      ? activeTeams.find((t) => t.name.toLowerCase() === mentioned.toLowerCase() || t.name.toLowerCase() === mentionedTeamName.toLowerCase())
      : undefined;
  const mentionedTeamBots: DropBot[] = (mentionedTeam?.member_kwants ?? [])
    .map((id) => activeKwants.find((k) => k.id === id))
    .filter((k): k is (typeof activeKwants)[number] => !!k)
    .map(asDropBot);
  const dropTo: { recipient: DropRecipient; single: boolean; bots: DropBot[]; botId?: string } =
    target.kind === 'mention'
      ? mentionedBot
        ? { recipient: { kind: 'bot', name: mentionedBot.name }, single: true, bots: [asDropBot(mentionedBot)], botId: mentionedBot.id }
        : { recipient: { kind: 'team', name: mentionedTeam?.name ?? mentionedTeamName }, single: false, bots: mentionedTeamBots }
      : home?.kind === 'bot'
        ? {
            recipient: { kind: 'bot', name: home.bot?.name ?? title },
            single: true,
            bots: [{ id: home.bot?.id, name: home.bot?.name ?? title, avatar: home.bot?.avatar_sprite }],
            botId: home.bot?.id,
          }
        : home?.kind === 'general'
          ? { recipient: { kind: 'general', name: 'General' }, single: false, bots: roomBots }
          : home?.kind === 'team' || (target.kind === 'team' && teamName)
            ? { recipient: { kind: 'team', name: teamName ?? title }, single: false, bots: roomBots }
            : { recipient: { kind: 'channel', name: title }, single: false, bots: roomBots };
  // A modal open when the drag came in keeps the layer away (the Import dialog has its own drop zone).
  const modalUp = useMemo(() => winDrag.active && typeof document !== 'undefined' && modalOpen(document), [winDrag.active]);
  const dragOn = winDrag.active && !modalUp && !dropOff;
  const dropPreview = previewDrag(winDrag.items, uploads.length);
  const card = dropCard({ preview: dropPreview, recipient: dropTo.recipient, ideaMode });
  const livePhase: DropPhase | null = !dragOn ? null : overChat ? (card.state === 'refused' ? 'refused' : 'over') : 'armed';
  useEffect(() => {
    if (!winDrag.active) {
      overDepth.current = 0;
      overNow.current = false;
      setOverChat(false);
    }
  }, [winDrag.active]);
  // The layer runs its exit after the drag ends: the landing (160 ms) after a drop, else a fade (100 ms;
  // 120 ms with reduced motion, which is how long that fade runs there, #478 L7).
  const lastCard = useRef(card);
  if (livePhase) lastCard.current = card;
  const landed = useRef(false);
  const [exiting, setExiting] = useState<'landing' | 'leaving' | null>(null);
  const wasLive = useRef(false);
  useEffect(() => {
    if (livePhase) {
      // A new drag: a drop that landed after the last one ended must not play this one's exit as a landing.
      if (!wasLive.current) landed.current = false;
      wasLive.current = true;
      setExiting(null);
      return;
    }
    if (!wasLive.current) return;
    wasLive.current = false;
    const how = landed.current ? 'landing' : 'leaving';
    landed.current = false;
    setExiting(how);
    const t = setTimeout(() => setExiting(null), how === 'landing' ? 160 : leaveMs());
    return () => clearTimeout(t);
  }, [livePhase]);
  // Spoken on state changes only, never on every dragover.
  const announceLine = livePhase === 'over' || livePhase === 'refused' ? card.announce : '';
  useEffect(() => {
    if (announceLine) setDropAnnounce(announceLine);
  }, [announceLine]);
  // Card height room: the composer's height + 24 px; a side pane's width stays out of the layer.
  const [layerBox, setLayerBox] = useState({ bottomPad: 120, rightGap: 0 });
  useLayoutEffect(() => {
    if (!dragOn) return;
    const root = rootRef.current?.getBoundingClientRect();
    const col = columnRef.current?.getBoundingClientRect();
    const bottomPad = (composerWrapRef.current?.offsetHeight ?? 96) + 24;
    const rightGap = root && col && col.width ? Math.max(0, Math.round(root.right - col.right)) : 0;
    setLayerBox((b) => (b.bottomPad === bottomPad && b.rightGap === rightGap ? b : { bottomPad, rightGap }));
  }, [dragOn, uploads.length, vmOpen]);
  const inColumn = (t: EventTarget | null) => {
    if (!(t instanceof Node)) return false;
    if (t instanceof Element && t.closest('[data-drop-layer]')) return true;
    return !!(headerRef.current?.contains(t) || columnRef.current?.contains(t));
  };
  const dropHandlers = {
    onDragEnter: (e: React.DragEvent) => {
      if (!dragHasFiles(e.dataTransfer)) return;
      overDepth.current += 1;
      markOver(inColumn(e.target));
    },
    onDragOver: (e: React.DragEvent) => {
      if (!dragHasFiles(e.dataTransfer)) return;
      e.preventDefault();
      const inside = inColumn(e.target);
      markOver(inside);
      e.dataTransfer.dropEffect = inside && dragOn && card.state === 'over' ? 'copy' : 'none';
    },
    onDragLeave: (e: React.DragEvent) => {
      if (!dragHasFiles(e.dataTransfer)) return;
      overDepth.current = Math.max(0, overDepth.current - 1);
      if (overDepth.current === 0) markOver(false);
    },
    onDrop: (e: React.DragEvent) => {
      if (!dragHasFiles(e.dataTransfer)) return;
      e.preventDefault();
      // The window watch ends a drag one task after the drop so this handler gets it (the layer it
      // landed on is still mounted). End it here instead, in this same render, so no "Drop here…"
      // frame shows between the drop and the landing; `landed` is set before React renders.
      try {
        takeDrop(e);
      } finally {
        dragWatch.end();
      }
    },
  };
  // What a drop on this chat does (from onDrop above).
  const takeDrop = (e: React.DragEvent) => {
    overDepth.current = 0;
    // Not flushed: the drop ends the drag anyway, and the exit must see `landed` first.
    overNow.current = false;
    setOverChat(false);
    if (!inColumn(e.target) || modalUp || dropOff) return;
    // What the drop itself holds decides, the same way the card did (an ignored drop does nothing).
    const items = e.dataTransfer.items as unknown as ArrayLike<DataTransferItem>;
    const now = dropCard({ preview: previewDrag(items?.length ? items : winDrag.items, uploads.length), recipient: dropTo.recipient, ideaMode });
    if (now.state === 'refused') return;
    const dropped = splitDrop(items, e.dataTransfer.files);
    const keys = addFiles(dropped.files, dropped.folders.length ? [FOLDER_NOTE] : []);
    landed.current = true;
    textareaRef.current?.focus();
    playSfx('blip');
    if (dropTo.single && dropTo.botId) moodNoticed(dropTo.botId);
    setDropAnnounce(dropAnnouncement(keys.length, dropTo.recipient));
    if (keys.length) {
      setFreshChips((m) => ({ ...m, ...Object.fromEntries(keys.map((k, i) => [k, i])) }));
      setTimeout(() => setFreshChips((m) => Object.fromEntries(Object.entries(m).filter(([k]) => !keys.includes(k)))), 800);
    }
  };
  const layerPhase: DropPhase | null = livePhase ?? exiting;
  const composerLit = livePhase === 'over';
  const toolDesk = 'w-11 h-11 sm:w-9 sm:h-9 text-zinc-300 hover:text-zinc-50 hover:bg-ink/[0.08] focus-visible:outline-sky-400';
  const toolPhone = 'w-11 h-11 text-muted hover:text-zinc-100 hover:bg-ink/[0.06] active:bg-ink/[0.06] focus-visible:outline-accent-ink';
  // Phone hint row (spec A2): no "@ mention · attach files" on touch, and "Answers:" only where it isn't
  // obvious (channels and team chats, or a direct chat with an @mention typed).
  // #1814: a deleted bot's chat has nobody to answer.
  const showAnswers = !ideaMode && !removed && (!phone || home?.kind !== 'bot' || target.kind === 'mention');
  const showHintText = !removed && hintLineShows({ phone, touch, learned: hintDone });
  // composer-diet a: the lead's face and name ride in the Answers chip while the team answers (not after an @mention).
  const lead = target.kind === 'team' && teamLeadId ? teamMembers?.find((m) => m.id === teamLeadId) ?? null : null;
  const chip = answersChip({ who: target.kind === 'laya' ? target.label : target.label.replace(/^@/, ''), lead: lead?.name });
  // new-look-pickers (F): the Model and Skills chips, when one bot is who answers (its own chat, or an @mention).
  const chipBot = mentionedBot ?? (home?.kind === 'bot' && home.bot ? activeKwants.find((k) => k.id === home.bot?.id) : undefined);
  const botModel = chipBot?.preferred_model || 'auto';
  const modelChipLabel = chipLabelOf(chipBot, catalogRows, fallbackRows);
  // H2: on kwant Cloud the model is picked for each job, so no model chip under the composer.
  const showModelChip = !hosted && !!chipBot && !!onSetBotModel && enginesProp !== undefined && !ideaMode;
  const showSkillsChip = !!chipBot && !ideaMode;
  const openModelPicker = () => {
    setModelOpen(true);
    setModelSeen(true);
  };
  const toggleSkills = () => {
    setSkillsOpen((o) => !o);
    setSkillsSeen(true);
  };
  const insertSkill = (text: string) => {
    setInputVal((v) => (v.trim() ? `${v.replace(/\s*$/, ' ')}${text}` : text));
    focusAfterRender(() => {
      const ta = textareaRef.current;
      ta?.setSelectionRange(ta.value.length, ta.value.length);
      return ta;
    });
  };
  const measure16 = (t: string) => measureText16(t, textareaRef.current ? getComputedStyle(textareaRef.current).fontFamily : '');
  // bot-remembers-minors d: a bot here blocked on the person's answer ("Blocked: your opening hours") asks for it.
  const blockedOn = React.isValidElement<NeedsYouStripProps>(needsYouStrip) ? needsYouStrip.props.asks?.find(isBlockedOnPerson)?.kwant_name ?? null : null;
  const removedLine = removed ? removedWords(removed.name, !!inputVal.trim() || uploads.length > 0) : null;
  const placeholder = dict.phase === 'recording' && !inputVal
    ? 'Speak now…'
    : changeFor && replyTo
    ? changePlaceholder(changeFor)
    : askOnly
    ? phone
      ? fitPlaceholder(answerPlaceholder(awaitingBot?.name || streamingSpeakerName || title), 'Your answer…', fieldWidth, measure16)
      : answerPlaceholder(awaitingBot?.name || streamingSpeakerName || title)
    : blockedOn
    ? phone
      ? fitPlaceholder(replyPlaceholder(blockedOn), 'Your answer…', fieldWidth, measure16)
      : replyPlaceholder(blockedOn)
    : canRun === false
    ? accountNeededPlaceholder(fieldWidth, measure16)
    : // composer-diet d: "Message {title}" when it fits the field, else "Message", on desktop as on the phone. No
      // " in {space}": the sidebar and the header already say where you are.
      phonePlaceholder(title, fieldWidth, measure16, oneRow);
  const insertAt = () => {
    playSfx('click');
    const el = textareaRef.current;
    const next = inputVal && !/\s$/.test(inputVal) ? `${inputVal} @` : `${inputVal}@`;
    setInputVal(next);
    el?.focus();
    requestAnimationFrame(() => checkMention(next, next.length));
    return next;
  };
  // composer-diet a (Mira F1, F1b): the Answers chip opens the list by typing "@"; that "@" is the chip's, not the
  // person's. How the list closes decides what happens to it:
  //   a pick keeps "@Name "; Escape, a second tap or a tap outside take the "@" back when nothing was typed after it
  //   (a typed "@Qu" stays: the person wrote a name); closing by typing words that aren't a name drops only the "@".
  // The @ button and a hand-typed "@" never set chipUndo, so they keep today's behaviour (Rigel F2: second tap closes).
  const answersChipTap = () => {
    if (isMentionOpen && chipUndo.current) {
      chipClose.current = 'dismiss';
      setMentionQuery(null);
      setMentionStartIndex(-1);
      return;
    }
    const before = inputVal;
    chipClose.current = null;
    chipUndo.current = { before, after: insertAt() };
  };
  // F1b: a tap outside the list (and the chip and the field) closes a list the chip opened. Layout effect: listening
  // from the same frame the list appears, so a quick tap away is never missed.
  useLayoutEffect(() => {
    if (!isMentionOpen || !chipUndo.current) return;
    const away = (e: PointerEvent) => {
      const t = e.target as Element | null;
      if (t?.closest?.('#kw-mention-list, [data-answers-chip], textarea[data-composer]')) return;
      chipClose.current = 'dismiss';
      setMentionQuery(null);
      setMentionStartIndex(-1);
    };
    document.addEventListener('pointerdown', away, true);
    return () => document.removeEventListener('pointerdown', away, true);
  }, [isMentionOpen]);
  const mentionWasOpen = useRef(false);
  useEffect(() => {
    if (isMentionOpen) {
      mentionWasOpen.current = true;
      return;
    }
    if (!mentionWasOpen.current) return;
    mentionWasOpen.current = false;
    const undo = chipUndo.current;
    const how = chipClose.current;
    chipUndo.current = null;
    chipClose.current = null;
    if (!undo || how === 'pick') return;
    if (inputVal === undo.after) {
      setInputVal(undo.before);
      return;
    }
    if (how === 'dismiss' || !inputVal.startsWith(undo.after)) return;
    // Closed by typing: keep a typed name ("@Quant "), else drop only the chip's "@" and keep every word.
    const rest = inputVal.slice(undo.after.length);
    const word = nameAtStart(rest);
    if (word && mentionItems.some((i) => isTyped(word, i))) return;
    const next = undo.after.slice(0, -1) + rest;
    setInputVal(next);
    afterRender(() => textareaRef.current?.setSelectionRange(next.length, next.length));
  }, [isMentionOpen]); // eslint-disable-line react-hooks/exhaustive-deps

  // 18f: once the reply has words the steps fold (desktop: the saved reply's row; phone: the compact row as is) and
  // move below the bubble, into the landed action row's place, so landing moves nothing above the words.
  const stepsBelow = !!liveActivity && foldLiveSteps({ writing, steps: liveActivity.steps });
  const liveStepsList = liveActivity ? (
    <LiveActivityList
      live={liveActivity}
      idBase={`live-${liveActivity.turnId}`}
      keep={liveKeep}
      compact={phone}
      folded={stepsBelow}
      who={stepsName}
      lead={
        livePages.length > 0 ? (
          <BrowsedChip botName={liveSpeaker} steps={liveActivity.steps} live phone={phone} onOpen={() => openBrowserFor(null)} />
        ) : undefined
      }
    />
  ) : null;

  // 14c: on a phone the header's icon buttons carry a small caption under the icon (no hover there,
  // so a title alone was never seen); from sm up they keep their inline word.
  const headLabel = (wide: string, short: string = wide) => (
    <>
      <span className="hidden sm:inline" data-head-word="">{wide}</span>
      <span className="sm:hidden text-meta leading-3 font-medium" data-head-caption>{short}</span>
    </>
  );
  // The chip's tooltip and name: it can be just its icon (headerFit.css step 1).
  const repoWords = workspacePath ? `Team folder: ${workspacePath}` : `Team repo: ${repoUrl}`;
  const headPhone = 'max-sm:flex-col max-sm:gap-0.5 max-sm:h-11 max-sm:min-w-11 max-sm:px-1';
  return (
    <div
      ref={rootRef}
      className="kw-chat-panes relative flex-1 min-w-0 flex h-full [overflow:clip] [overflow-clip-margin:24px]"
      style={tailH ? ({ '--kw-tail-h': `${tailH}px` } as React.CSSProperties) : undefined}
      data-keyboard-mode={kbd ? 'on' : undefined}
      data-drop-target="chat"
      data-drop-active={livePhase && livePhase !== 'armed' ? 'true' : undefined}
      data-drop-phase={layerPhase ?? undefined}
      {...dropHandlers}
    >
      {/* new-look-layers 1a: the main sheet (header, stream, composer, status bar) floats on the canvas; the Panel is its
          own pane beside it, the shell gap between them (kw-chat-panes in layers.css). */}
      <div data-main-sheet="" className="kw-main-sheet relative flex-1 min-w-0 flex flex-col h-full overflow-hidden">
      {/* Channel / bot header: 56 px on a phone, 48 px in keyboard mode (instant, no animation). relative z-20: its
          backdrop-blur makes it a stacking context, and without a z-index the message list (relative, later in the
          DOM) sat above the Running now popover and took its clicks. */}
      <div
        ref={headerRef}
        data-chat-header
        className={`${chatHidden ? 'hidden ' : ''}${kbd ? 'h-12' : 'h-14'} relative z-20 shrink-0 border-b border-hairline px-2 sm:px-6 gap-2 flex items-center justify-between bg-surface-main/80 backdrop-blur-md select-none`}
      >
        {!onBack && headerLead}
        {onBack && (
          <button
            type="button"
            onClick={onBack}
            aria-label="Back to chats"
            className="shrink-0 w-11 h-11 -ml-1 inline-flex items-center justify-center rounded-lg text-zinc-300 hover:text-zinc-100 hover:bg-zinc-800 focus-visible:outline focus-visible:outline-2 focus-visible:outline-accent-ink"
          >
            <ChevronLeft size={18} />
          </button>
        )}
        {home?.kind === 'bot' && home.bot && (
          <ModernAvatar role={home.bot.avatar_sprite} name={home.bot.name} size={32} kwantId={home.bot.id} status={headWaits ? 'needs_you' : undefined} life="header" lineKind={headLine.kind} />
        )}
        <div className="min-w-0 flex-1" data-head-title="">
          <h2
            className={`${phone ? (kbd ? 'text-body leading-5' : 'text-body leading-5') : 'text-ui'} font-semibold text-zinc-50 flex items-center gap-2 min-w-0`}
          >
            <span className="truncate" title={title} data-head-name="">{title}</span>
            {titleExtra}
          </h2>
          {kbd ? null : phone && threadLine ? (
            <div className="flex min-w-0 mt-0.5">{threadLine}</div>
          ) : headBotId ? (
            <StatusLine
              {...headLine}
              className={`${phone ? 'mt-0.5' : ''} max-w-lg`}
              title={[statusLineText(headLine), headBadge?.label].filter(Boolean).join('\n')}
              data={{ 'data-head-status': headLine.kind }}
            />
          ) : (
            <p className={`${phone ? 'text-ui leading-4 mt-0.5' : 'text-meta'} text-zinc-400 truncate max-w-lg`} title={subtitle}>{subtitle}</p>
          )}
        </div>

        <div className="flex items-center gap-0.5 sm:gap-3 shrink-0" data-head-actions="">
          {!phone && monitor}
          {/* Active Team Workspace Badge */}
          {(workspacePath || repoUrl) && (
            <div
              className="hidden sm:flex items-center gap-1.5 px-2.5 py-1 rounded-lg text-meta font-mono text-zinc-300 bg-zinc-900 border border-zinc-700/60 max-w-[200px] truncate"
              role="img"
              aria-label={repoWords}
              title={repoWords}
              data-fit-repo=""
            >
              {workspacePath ? (
                <Folder size={12} className="text-warn flex-shrink-0" />
              ) : (
                <GitBranch size={12} className="text-ok flex-shrink-0" />
              )}
              <span className="truncate">
                {workspacePath
                  ? workspacePath.replace(/^\/Users\/[^/]+/, '~')
                  : repoUrl?.replace(/^https?:\/\/github\.com\//, '').replace(/\.git$/, '')}
              </span>
            </div>
          )}

          {teamMembers && teamMembers.length > 0 && (
            <div className="flex items-center gap-0.5 sm:gap-2 sm:pl-3 sm:border-l border-zinc-800" data-fit-team="">
              <div className="hidden sm:flex -space-x-2 items-center px-1 py-1 -my-0.5" data-fit-faces="">
                {teamMembers.map((member) => (
                  <div
                    key={member.id}
                    title={`${member.name} (${member.title})`}
                    className="inline-block ring-2 ring-zinc-950 rounded-full"
                  >
                    <ModernAvatar role={member.avatar_sprite} name={member.name} size={24} kwantId={member.id} />
                  </div>
                ))}
              </div>
              {onManageTeam && (
                <button
                  type="button"
                  onClick={onManageTeam}
                  className={`kw-head-btn ${headPhone} flex items-center justify-center gap-1.5 px-2.5 py-1 rounded-lg text-meta font-medium text-zinc-200 bg-ink/[0.04] hover:bg-ink/[0.09] hover:text-zinc-50 border border-hairline-strong transition-colors cursor-pointer focus-visible:outline focus-visible:outline-2 focus-visible:outline-sky-400`}
                  title="Team members and settings"
                  aria-label="Manage team"
                >
                  <Settings2 size={12} className="text-zinc-400" aria-hidden="true" />
                  {headLabel('Manage team', 'Team')}
                </button>
              )}
            </div>
          )}

          {onEditInstructions && pinned.length === 0 && (
            <button
              type="button"
              onClick={onEditInstructions}
              className={`kw-head-btn ${headPhone} flex items-center justify-center gap-1.5 max-md:min-w-11 px-2.5 py-1 rounded-lg text-meta font-medium text-zinc-200 bg-ink/[0.04] hover:bg-ink/[0.09] hover:text-zinc-50 border border-hairline-strong transition-colors cursor-pointer focus-visible:outline focus-visible:outline-2 focus-visible:outline-sky-400`}
              title="Pin instructions every bot reads in this channel"
              aria-label="Pin instructions"
            >
              <Pin size={12} className="text-warn" aria-hidden="true" />
              {headLabel('Pin')}
            </button>
          )}

          {onEditKwant && (
            <button
              type="button"
              onClick={onEditKwant}
              className={`kw-head-btn ${headPhone} flex items-center justify-center gap-1.5 px-2.5 py-1 rounded-lg text-meta font-medium text-zinc-200 bg-ink/[0.04] hover:bg-ink/[0.09] hover:text-zinc-50 border border-hairline-strong transition-colors cursor-pointer focus-visible:outline focus-visible:outline-2 focus-visible:outline-sky-400`}
              title={`Edit ${title}'s name, avatar, model and persona`}
              aria-label={`Edit ${title}`}
            >
              <Pencil size={12} className="text-zinc-400" aria-hidden="true" />
              {headLabel('Edit')}
            </button>
          )}

          {/* work-transparency slice 1: the phone's Work sheet (the desktop has the Panel's Work tab) */}
          {paneNarrow && <WorkButton open={workSheetOpen} onClick={() => setWorkSheetOpen((o) => !o)} buttonRef={workBtn} />}
          {/* No header Stop while the working strip shows (always, when a reply runs): the composer's stop square is the one Stop. */}
          {/* Sandbox VM & Live Browser Toggle Button */}
          <button
            ref={panelToggle}
            type="button"
            onClick={() => {
              playSfx('click');
              if (!vmOpen && !paneNarrow) setPanelFocus((n) => n + 1);
              toggleVm();
            }}
            data-panel-toggle=""
            aria-expanded={paneNarrow ? undefined : vmOpen}
            className={`kw-head-btn ${headPhone} max-sm:rounded-lg flex items-center justify-center gap-1.5 max-md:min-w-11 px-2.5 py-1 rounded-full text-meta font-medium transition-colors bg-raised cursor-pointer focus-visible:outline focus-visible:outline-2 focus-visible:outline-sky-400 ${
              vmOpen
                ? 'text-sky-200 bg-sky-400/15 border-sky-300/40'
                : 'text-zinc-200 bg-ink/[0.04] hover:bg-ink/[0.09] border-hairline-strong hover:text-zinc-50'
            }`}
            title={paneNarrow ? "Show or hide the bot's browser" : 'Show or hide the Panel: browser, terminal, files and side tasks'}
            aria-label={paneNarrow ? 'Bot browser' : 'Panel'}
            aria-pressed={vmOpen}
          >
            {paneNarrow ? <Monitor size={12} aria-hidden="true" /> : <PanelRight size={13} aria-hidden="true" />}
            {paneNarrow ? headLabel('Bot browser', 'Browser') : headLabel('Panel')}
          </button>
          {helpButton}
        </div>
      </div>

      {/* In keyboard mode the thread controls and pinned instructions step aside (display: none) */}
      <div data-thread-bar className={kbd || chatHidden ? 'hidden' : 'contents'}>
        {subHeader}
      </div>
      {!(welcome && messages.length === 0) && notice}

      <div className={kbd || chatHidden ? 'hidden' : 'contents'}>
        <PinnedInstructions items={pinned} onEdit={onEditInstructions} />
      </div>

      {/* Waiting for the person: replaces the discussion banner while the only open thing is a question */}
      {askOnly && !bannerYields && (
        <WaitingBanner
          lines={[{ kind: 'answer', bot: awaitingBot?.name || streamingSpeakerName || title }]}
          rail={askRail}
          stopLabel={waitingStopLabel(teamChat)}
          onStop={onCancelDiscussion}
          onShow={() => showWaitingCard('question')}
        />
      )}
      {/* Discussion In-Flight Banner */}
      {discussionState?.inProgress && !askOnly && (
        <div className="px-3 sm:px-6 pt-3 select-none flex-shrink-0">
          <div className="flex items-center justify-between gap-2 px-3 sm:px-4 py-2 bg-sky-950/40 border border-sky-800/40 rounded-xl mb-3 text-meta">
            <div className="flex items-center gap-2 text-sky-200 min-w-0">
              <Users size={14} className="text-sky-400 animate-pulse shrink-0" />
              <span className="min-w-0">
                {discussionState.kind === 'handoff' ? (
                  <>
                    Handoff: <strong>{discussionState.currentSpeaker || 'Teammate'}</strong> is replying
                    {discussionState.askedBy ? <> (asked by {discussionState.askedBy})</> : null}
                    {' '}• {discussionState.currentTurn || 1} of {discussionState.totalTurns || 1}
                  </>
                ) : discussionState.phase === 'summary' ? (
                  <>
                    <strong>{discussionState.currentSpeaker || 'The lead'}</strong> is summarizing the team's answer
                  </>
                ) : (
                  <>
                    Team discussion: <strong>{discussionState.currentSpeaker || 'Team member'}</strong>
                    {discussionState.phase === 'open'
                      ? ' is opening'
                      : discussionState.askedBy
                        ? <> is answering {discussionState.askedBy}</>
                        : ' is responding'}
                    {' '}• turn {discussionState.currentTurn || 1}, up to {discussionState.totalTurns || 1}
                  </>
                )}
              </span>
            </div>
            {onCancelDiscussion && (
              <button
                type="button"
                onClick={onCancelDiscussion}
                className="shrink-0 flex items-center gap-1 px-2.5 py-1 max-sm:min-h-[44px] bg-bad-soft kw-hover-bad text-bad rounded border border-bad/30 transition-colors cursor-pointer"
              >
                <Square size={11} fill="currentColor" />
                {/* 32n: a handoff has no discussion, so it just says Stop, like its cards in the stream */}
                <span>Stop{discussionState.kind !== 'handoff' && <span className="hidden sm:inline"> Discussion</span>}</span>
              </button>
            )}
          </div>
        </div>
      )}

      {/* Main Split Layout: Messages/Input on Left + Virtual Machine Side Drawer on Right */}
      <div className="relative flex-1 flex overflow-hidden min-h-0">
        {/* new-look-composer C1: relative, so the composer floats over the end of the stream (data-composer-float) */}
        <div ref={columnRef} className="relative flex-1 flex flex-col h-full overflow-hidden min-w-0">
          {/* Messages Stream. Its bottom padding is the floating composer's measured height, so the last message
              never sits under it. Behind a hidden chat (Hide chat) it is inert.
              transition-none: with Reduce motion on, new padding would come a frame late, after the pin to the bottom. */}
          <div
            ref={scrollRef}
            onScroll={onScroll}
            className={`kw-chat-log relative flex-1 overflow-y-auto px-3 py-4 sm:py-6 space-y-5 sm:space-y-6 transition-none ${LAZY_ROWS ? '' : 'kw-no-lazy'}`}
            style={{ paddingBottom: composerRoom + STREAM_CLEAR, scrollPaddingBottom: composerRoom + STREAM_CLEAR }}
            data-composer-room={composerRoom}
            {...(chatHidden ? { inert: true, 'aria-hidden': true } : {})}
            role="log"
            aria-label={`Messages in ${title}`}
            aria-busy={isStreaming}
          >
        {topCard}
        {!viewingHistory && messages.length > 0 && (earlier === 'more' || earlier === 'loading') && (
          <EarlierButton ref={earlierBtnRef} loading={earlier === 'loading'} onLoad={loadEarlier} />
        )}
        {!viewingHistory && messages.length > 0 && earlier === 'start' && <ChatStartLine ref={chatStartRef} label={startLabel ?? `Start of your chat with ${title}`} firstAt={messages[0].created_at} />}
        {continuedFrom && <ContinuedLine text={continuedFrom.text} onOpen={continuedFrom.onOpen} />}
        {welcome && messages.length === 0 && welcome}
        {showHome && home?.channel && (
          // #1805 / D2: a channel opens on its own home (its bots, what it's for, two starters), never a blank stream
          <div className="flex min-h-full items-center justify-center">
            {/* bothome-starters-after-move (Mira, away-p1b-move-ui/design-check.md:242): a moved space has no message box to fill, so no starters */}
            <ChannelHome channel={home.channel} onPick={handlePromptSuggestion} canRun={canRun} starters={!movedComposer} />
          </div>
        )}
        {showHome && home && !home.channel && (
          <div className="flex min-h-full items-center justify-center">
            <BotHome
              home={home}
              spaceName={spaceName}
              team={home.kind === 'team' ? home.team?.members : activeKwants}
              prompts={movedComposer ? [] : suggestions}
              answerLine={home.kind === 'team' ? teamAnswerLine(teamName) : undefined}
              canRun={canRun}
              onPick={handlePromptSuggestion}
              accountCard={accountCard}
              onOpenAccounts={onOpenAccounts}
              cardLines={cardLines}
            />
          </div>
        )}
        <MessageRows draw={drawRowsRef} deps={rowDeps} />

        {/* Laya routing: which agent will answer */}
        {isStreaming && routingState && !discussionState?.inProgress && (
          <LayaRoutingCard routing={routingState} spaceName={spaceName} />
        )}

        {/* A held reply is being decided: the line stands in for the streamed draft and the consults */}
        {deciding && <DecidingLine botName={deciding.botName} consulted={deciding.consulted} />}

        {/* P6: turns waiting behind the held reply stay visible while the team decides (under the line, aligned with its card).
            !mt-2 beats the list's space-y-5/6, so the line sits 8 px under the card as it does under a reply (#476 L7). */}
        {(deciding || (isStreaming && routingState?.phase === 'deciding')) && !queued && (queuedBeside?.length ?? 0) > 0 && (
          <div className="w-full pl-12 !mt-2" data-queued-beside-deciding="">
            <div className="max-w-4xl">
              <QueuedBeside items={queuedBeside} />
            </div>
          </div>
        )}

        {/* 36d: "Quant replied." / "Quant stopped." once, after the scene (and its region) goes */}
        <p className="sr-only" role="status" aria-live="polite" data-turn-end-said="">{turnEndSaid}</p>

        {/* one-ask-one-reply F1 / D1: 2 or more bots working here get one group card, one row each, instead of one scene */}
        {grouped && !deciding && routingState?.phase !== 'deciding' && !askOnly && (
          <WorkingGroup rows={working} stopping={workingStopping} onStop={onStopTurn} phone={phone} />
        )}

        {/* Live Streaming Assistant Message (or its place in the queue, in the same frame) */}
        {isStreaming && !deciding && routingState?.phase !== 'deciding' && !grouped && !askOnly && (
          <div className="flex items-start gap-3.5 w-full" data-live-row="">
            {/* The finished reply's geometry (16a): avatar column from sm up, in the name line on phones. While the scene
                shows, its bot at the laptop is the row's only bot: an empty slot of the avatar's size holds the place, so
                the name line and bubble don't move when the reply lands (Ada, Nov 26: "one bot on screen while it works"). */}
            {sceneShown ? (
              <span className="hidden sm:block w-9 h-9 shrink-0" aria-hidden="true" data-live-avatar-slot="" />
            ) : (
              <span className="hidden sm:contents">
                <ModernAvatar role={liveName} name={liveName} size={REPLY_AVATAR} />
              </span>
            )}
            <div className="flex flex-col items-start min-w-0 flex-1 max-w-4xl" data-chat-reply="">
              {/* The finished name line's type and height (17c), so it doesn't grow when the reply lands */}
              <div className={replyNameLine(REPLY_NAME_LINE_LIVE_HEIGHT)} data-live-name-line="">
                {sceneShown ? (
                  <span className="sm:hidden shrink-0 w-5 h-5" aria-hidden="true" data-live-avatar-slot="" />
                ) : (
                  <span className="sm:hidden shrink-0 inline-flex">
                    <ModernAvatar role={liveName} name={liveName} size={REPLY_AVATAR_PHONE} />
                  </span>
                )}
                <span className={REPLY_NAME}>{liveName}</span>
                {/* #1278: when this turn started, where the finished reply's time will sit; not while it waits in line */}
                {!queued && <MessageTime at={liveStartedAt} kind="live" />}
                {queued ? (
                  <span className="inline-flex items-center gap-1 text-zinc-400 text-meta">
                    <span className="w-1.5 h-1.5 rounded-full bg-zinc-500" aria-hidden="true" />
                    In line
                  </span>
                ) : (awaitingAnswer || bubble === 'approval') && !phone ? (
                  <span className="inline-flex items-center gap-1 text-warn text-meta">
                    <span className="w-1.5 h-1.5 rounded-full bg-warn" aria-hidden="true" />
                    {bubble === 'approval' ? 'Waiting for your OK' : awaitingBrowser ? (awaitingTools ? 'Waiting for you in Tools' : 'Waiting for you in the browser') : 'Waiting for your answer'}
                  </span>
                ) : discussionState?.inProgress ? (
                  <span className="inline-flex items-center gap-1 text-sky-400 text-meta">
                    <span className="w-1.5 h-1.5 rounded-full bg-sky-400 animate-ping motion-reduce:animate-none" aria-hidden="true" />
                    Speaking...
                  </span>
                ) : null /* "Generating" would repeat the working strip */}
              </div>

              {/* 36d: while the scene shows, the steps and the engine note are under its Steps toggle; a turn that
                  waits on the person (or in line) keeps them here, above its plain line, as before. */}
              {!sceneShown && liveNote && <FailoverNote text={liveNote} />}

              {!sceneShown && liveActivity && !stepsBelow && liveStepsList}

              {thinking && (
                <div className="mb-2 p-2.5 rounded-xl bg-sky-950/20 border border-sky-500/20 text-meta text-sky-300/90 flex items-center gap-2 animate-pulse motion-reduce:animate-none max-w-full">
                  <Sparkles size={13} className="text-sky-400 flex-shrink-0" />
                  <span className="truncate"><StreamPart stream={stream} part="thinking" onGrow={onStreamGrow} /></span>
                </div>
              )}

              {/* 36d: the scene is the one working status, on a phone too. On a phone the strip still says "waiting" (with Answer ↑), so no "Paused on…" bubble there. */}
              {sceneShown ? (
                <div className={`${REPLY_PLAIN} kw-live-in`} style={liveThread} data-live-bubble-body="" data-reply-scene="">
                  <WorkingAvatar
                    name={
                      discussionState?.inProgress && discussionState.currentSpeaker
                        ? discussionState.currentSpeaker
                        : streamingSpeakerName || title
                    }
                    showName={false}
                    audit={liveAudit}
                    live={liveActivity}
                    since={liveSince}
                    writing={writing}
                    phone={phone}
                    footer={liveNote}
                    who={stepsName}
                    onWatch={onWatchBrowser && !vmOpen ? onWatchBrowser : undefined}
                    idBase={liveActivity ? `live-${liveActivity.turnId}` : undefined}
                    keep={liveKeep}
                    lead={
                      liveActivity && livePages.length > 0 ? (
                        <BrowsedChip botName={liveSpeaker} steps={liveActivity.steps} live phone={phone} onOpen={() => openBrowserFor(null)} />
                      ) : undefined
                    }
                  >
                    {writing ? <StreamPart stream={stream} part="text" onGrow={onStreamGrow} /> : null}
                  </WorkingAvatar>
                </div>
              ) : (!phone || queued || writing) && (
              <div className={`${REPLY_PLAIN} min-h-[3.5rem] kw-live-in`} style={liveThread} data-live-bubble-body="">
                {queued ? (
                  <p className="text-zinc-300" role="status">
                    {queued.position ? <strong className="font-medium text-zinc-100">#{queued.position} in line.</strong> : <strong className="font-medium text-zinc-100">In line.</strong>}{' '}
                    {queuedText(queued.reason, queued.slots)}
                  </p>
                ) : writing ? (
                  <StreamPart stream={stream} part="text" onGrow={onStreamGrow} />
                ) : awaitingAnswer ? (
                  <p className="text-zinc-400" role="status">
                    {awaitingBrowser && awaitingTools
                      ? 'Paused on the Tools step above. Open Tools and fix it, then press Done on the card; this reply carries on from it.'
                      : awaitingBrowser
                      ? 'Paused on the browser step above. Do it in the browser panel and press Done; this reply carries on from it.'
                      : 'Paused on the question above. Answer it there; this reply carries on from it.'}
                  </p>
                ) : (
                  <p className="text-zinc-400" role="status" data-live-bubble="approval">
                    Paused on the approval below. Allow or deny it there; this reply carries on from it.
                  </p>
                )}
              </div>
              )}

              {/* 18f: once words stream, the steps row sits below the bubble, where the landed action row goes */}
              {!sceneShown && liveActivity && stepsBelow && liveStepsList}

              {!queued && <QueuedBeside items={queuedBeside} />}
            </div>
          </div>
        )}

        {/* P4: the running bot's shares, already in the place its saved reply will give them */}
        {liveRowShown && <MessageRows draw={drawLiveSharesRef} deps={rowDeps} />}

        {/* Approvals allowed in Telegram (G4): "✓ Allowed once from Telegram", live and after a reload;
            33a: allowed once here, "✓ You allowed once"; 22d: a customer's call nobody allowed, in that customer's chat.
            33a: a line whose card came before a later message sits among the messages (renderSettled above); these are
            the newest ones and the ones with no time. */}
        {settledPlaced.end.map(renderSettled)}

        {/* 0.8.0 B3: checks before this bot pushes */}
        {prepush}

        {/* Pending Security Approval Ticket */}
        {pendingApprovals.map((approval) => (
          // 0.8.1 F6: a notification's tap lands on this card and flashes it. 30a: the wrapper is always there
          // (display: contents when not flashing), so the flash never remounts the card: focus that "Go to the
          // approval" put on it stays, and so does a half-typed Deny reason. 30h: while flashing, the wrapper is as wide
          // as the card (the card's own max-w-2xl), so the amber box hugs the card instead of running to the column's
          // edge. Top and bottom already match: the card's my-3 collapses through the wrapper. 30j: the wrapper has
          // the same box idle and flashing (only kw-flash toggles), and !mt-0 cancels the list's space-y gap, so the
          // card stays where it sat idle instead of hopping 8 / 12 px as the flash starts and ends. It is the one
          // amber ring (the card root no longer gets its own), tagged with the flash kind as message rows are.
          <div
            key={approval.id}
            className={`max-w-2xl rounded-xl !mt-0${flashId === approval.id ? ' kw-flash' : ''}`}
            data-flash-kind={flashId === approval.id ? flashKind : undefined}
          >
            <ModernApprovalCard approval={approval} onResolve={onResolveApproval} />
          </div>
        ))}
        {approvalsTip}
      </div>

      {/* Modern Composer Input Bar */}
      {/* new-look-composer C1: it floats over the end of the stream (and over the Panel when
          the chat is hidden). The wrap itself lets clicks through to what is under it; its children take them. A soft
          fade of the main surface under it keeps the stream's last lines from reading through the chips and hints. */}
      <div
        ref={composerWrapRef}
        data-composer-float={chatHidden ? 'over-panel' : 'stream'}
        className={`kw-composer-float absolute inset-x-0 bottom-0 z-40 pointer-events-none [&>*]:pointer-events-auto px-3 ${phone ? 'pt-6 pb-[max(0.5rem,env(safe-area-inset-bottom))]' : 'pt-6 pb-[max(0.75rem,env(safe-area-inset-bottom))]'} sm:px-6 sm:pb-4${
          chatHidden ? ' kw-composer-over' : ''
        }${kbd && pendingApprovals.length ? ' low-phone:!pt-3' : ''}`}
      >
        {/* Suggested prompts for who is in this chat: one swipeable row on phones */}
        {/* O2 §6: hidden while nothing can run, instead of shown disabled. composer-diet c: and while a reply streams */}
        {!deskGuest && suggestedShows({ messages: messages.length, suggestions: suggestions.length, showHome, canRun: movedComposer ? false : canRun, streaming: isStreaming }) && (
          <ScrollRow
            className="kw-scroll-row max-w-chat mx-auto pb-2 flex flex-nowrap sm:flex-wrap items-center gap-2 overflow-x-auto sm:overflow-visible select-none"
            role="group"
            aria-label="Suggested prompts"
          >
            <span className="shrink-0 text-meta font-medium text-zinc-500">Suggested:</span>
            {suggestions.map((prompt) => (
              <button
                key={prompt}
                type="button"
                onClick={() => handlePromptSuggestion(prompt)}
                className="shrink-0 whitespace-nowrap px-2.5 py-1 rounded-full text-meta text-zinc-400 bg-zinc-900 border border-zinc-800 hover:border-zinc-700 hover:text-zinc-200 transition-all shadow-sm focus-visible:outline focus-visible:outline-2 focus-visible:outline-sky-500"
              >
                {prompt}
              </button>
            ))}
          </ScrollRow>
        )}
        {/* composer-diet a: the Ask row is gone; the Answers chip under the field opens the member list. */}

        {/* On a phone the strip's "Answer ↑" stands in for this pill while the bot waits on the card. */}
        {/* 30a: one pointer per card: it also steps aside while the Needs-you strip offers "Go to the approval". */}
        {approvalPillShows({ offscreen: approvalOffscreen, waiting: pendingApprovals.length, phoneAnswerUp: phone && stripWaitsOn === 'approval', stripHasApproval }) && (
          <div role="status" className="max-w-chat mx-auto mb-2 flex justify-center">
            <button
              type="button"
              onClick={() => {
                playSfx('click');
                showApproval();
              }}
              className="flex items-center gap-1.5 px-3 py-1.5 min-h-[36px] rounded-full border border-warn/40 bg-warn-soft/70 text-meta font-medium text-warn hover:bg-warn-soft/70 shadow-lg focus-visible:outline focus-visible:outline-2 focus-visible:outline-sky-500"
            >
              <ArrowDown size={12} aria-hidden="true" />
              {pendingApprovals.length === 1 ? 'Approval waiting' : `${pendingApprovals.length} approvals waiting`}
            </button>
          </div>
        )}

        {viewingHistory && (
          <div role="status" className="max-w-chat mx-auto mb-2 flex items-center justify-between gap-2 px-3 py-1.5 rounded-xl border border-sky-800/50 bg-sky-950/40 text-meta text-sky-200">
            <span className="min-w-0">Showing older messages around the search result.</span>
            <button
              type="button"
              onClick={() => {
                playSfx('click');
                onJumpToLatest?.();
              }}
              className="shrink-0 flex items-center gap-1 px-2 py-0.5 rounded-lg border border-sky-700/60 text-sky-100 hover:bg-sky-900/60 focus-visible:outline focus-visible:outline-2 focus-visible:outline-sky-500"
            >
              <ArrowDown size={12} aria-hidden="true" /> Jump to latest
            </button>
          </div>
        )}

        {/* C1: with the chat hidden, the newest reply peeks above the composer (above the working and
            Needs-you lines, which stay right above the box); it (or the Panel's Show chat) brings
            the chat back. Its name is its visible text. */}
        {chatHidden && peek && (
          <button
            type="button"
            data-reply-peek={peek.id}
            onClick={() => {
              playSfx('click');
              setChatHidden(false);
            }}
            className="kw-pop-in w-full max-w-xl mx-auto mb-2 flex items-center gap-2.5 min-h-11 px-3 py-2 rounded-xl border border-hairline-strong bg-glass shadow-float text-left cursor-pointer hover:border-sky-400/50 focus-visible:outline focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-sky-400"
          >
            <ModernAvatar role={peek.name} name={peek.name} size={24} kwantId={peek.kwantId} modelBadge={false} face="mood" />
            <span className="min-w-0 flex-1">
              <span className="flex items-center gap-1.5 text-meta">
                <span className="font-semibold text-zinc-100 truncate">{peek.name}</span>
                {peek.at && <span className="shrink-0 text-zinc-400">{peek.at}</span>}
                <span className="ml-auto shrink-0 font-medium text-sky-300">Show chat</span>
              </span>
              <span className="block truncate text-ui text-zinc-200">{peek.text}</span>
            </span>
          </button>
        )}
        {/* new-look-pickers (F): the Skills sheet and the big model picker open above the box. */}
        <Suspense fallback={null}>
        {chipBot && (skillsOpen || skillsSeen) && (
          <SkillsSheet
            open={skillsOpen}
            kwantId={chipBot.id}
            botName={chipBot.name}
            busy={isStreaming}
            phone={phone}
            onUse={insertSkill}
            onManage={onOpenSkills ? () => onOpenSkills(chipBot.id) : undefined}
            onClose={() => setSkillsOpen(false)}
          />
        )}
        {chipBot && onSetBotModel && (modelOpen || modelSeen) && (
          <ModelPickerPanel
            open={modelOpen}
            botName={chipBot.name}
            value={botModel}
            profileId={chipBot.profile_id}
            fallbackRows={fallbackRows}
            profiles={profilesProp}
            spaceId={spaceId}
            phone={phone}
            onPick={(value, accountId) => onSetBotModel(chipBot.id, value, accountId)}
            onOpenAccounts={onOpenAccounts}
            onClose={() => setModelOpen(false)}
          />
        )}
        </Suspense>
        {/* Phone and desktop (0.8.1 F4): the quiet line sits inside the composer section, right above the box. */}
        {budgetBanner}
        {workingStrip}
        {/* 22i: below the working line, right above the box (design.md §2 order). */}
        {/* 29w: it steps aside (instantly, kept mounted) while it only repeats the approval card on screen.
            Its line to another place (data-needs-elsewhere) stays: nothing else in the chat leads there. Only over an
            open phone keyboard and in a low window it goes too, so the card's buttons and command have the room. */}
        <div ref={stripSlotRef} className={lineAside ? 'hidden' : stripAside ? 'contents [&>:not([data-needs-elsewhere])]:hidden' : 'contents'} data-needs-you-slot={stripAside ? 'aside' : 'shown'} onFocus={(e) => (stripHadFocusRef.current = (e.target as HTMLElement).matches(':focus-visible'))} onBlur={() => (stripHadFocusRef.current = false)}>
          {stripNode}
        </div>

        {/* desk-host-reply-composer: a front desk guest's thread gets "Reply to Tom", never the bot's composer. */}
        {movedComposer ? (
          movedComposer
        ) : deskGuest ? (
          <DeskReplyComposer
            guest={deskGuest}
            bot={deskBot}
            desk={desk}
            phone={phone}
            onSend={followNewest}
          />
        ) : (
        <>
        {/* PX-01/11/13: one line, 8 px above the composer, that keeps the text; never a toast while this is on screen.
            Above the New tag's room: the room is measured from the last box above it, so below it would chase itself. */}
        {removed ? (
          <Message
            tone="info"
            problem="bot-removed"
            head={removedLine!.head}
            why={removedLine!.why}
            className="max-w-chat mx-auto mb-2"
          />
        ) : sendFail && (inputVal.trim() || uploads.length > 0 || !sendFail.retry) && (
          <Message
            tone={sendFail.tone}
            problem="chat-send"
            head={sendFail.head}
            why={sendFail.why}
            details={sendFail.raw}
            className="max-w-chat mx-auto mb-2"
            action={
              sendFail.retry
                ? {
                    label: 'Send again',
                    onClick: () => {
                      onDismissSendFail?.();
                      handleSubmit();
                    },
                  }
                : undefined
            }
          />
        )}
        <form
          onSubmit={handleSubmit}
          aria-label={`Message ${title}`}
          data-composer-form
          data-stacked={phone ? String(stacked) : undefined}
          // new-look-composer C1: one floating frosted card (bg-glass + the glass backdrop; with blur off it is the
          // opaque overlay surface). kw-composer: the pop easing on focus only, none with reduce motion.
          className={`kw-composer relative ${chatHidden ? 'max-w-3xl' : 'max-w-chat'} mx-auto flex flex-wrap items-end ${stacked ? 'gap-x-1.5 gap-y-1' : 'gap-1.5'} border rounded-2xl p-2 bg-glass shadow-float ${
            phone ? 'border-ink/10 focus-within:border-accent/70' : 'border-hairline-strong focus-within:border-sky-400/50'
          }${
            layerPhase ? ' kw-dd-raised' : ''
          }${composerLit ? ' kw-dd-lit' : ''}`}
          data-drop-lit={composerLit ? 'true' : undefined}
        >
          {replyTo && (
            <ReplyChip
              key={replyTo.id}
              botName={replyBotName(replyTo)}
              excerpt={excerptOf(replyTo.text, 200)}
              onOpen={() => showOriginal(replyTo.id)}
              onCancel={cancelReply}
            />
          )}
          {(uploads.length > 0 || uploadNote) && (
            <div className="basis-full min-w-0 px-1 pt-0.5 space-y-1.5">
              {uploads.length > 0 && (
                <ul className="flex flex-wrap gap-1.5 min-w-0" aria-label="Files to send">
                  {uploads.map((u) =>
                    u.point ? (
                      <PointChip key={u.key} item={u} onRemove={() => removeUpload(u.key)} />
                    ) : (
                      <UploadChip key={u.key} item={u} onRemove={() => removeUpload(u.key)} onRetry={() => retryUpload(u.key)} fresh={freshChips[u.key]} />
                    ),
                  )}
                </ul>
              )}
              {uploadNote && (
                <p role="alert" className="flex items-start gap-2 text-meta text-warn">
                  <span className="min-w-0">{uploadNote}</span>
                  <button type="button" onClick={() => setUploadNote(null)} className="shrink-0 text-zinc-500 hover:text-zinc-300 underline-offset-2 hover:underline">
                    Dismiss
                  </button>
                </p>
              )}
            </div>
          )}
          {ideaMode && (
            <p data-idea-hint className="basis-full min-w-0 px-1 pt-0.5 flex items-center gap-1.5 text-meta leading-4 text-sky-200">
              <JarIcon size={13} className="shrink-0 text-info" />
              <span className="min-w-0 line-clamp-2">
                Goes in the idea jar, not to{' '}
                <span className="font-medium text-sky-100">
                  {home?.kind === 'bot' ? home.bot?.name ?? title : title.startsWith('#') || home?.kind === 'team' ? title : `#${title}`}
                </span>
                . No bot reads it now.
              </span>
            </p>
          )}
          {slashOpen && (
            <div
              role="listbox"
              id="kw-slash-list"
              aria-label="Commands"
              data-slash-popover
              className="kw-fade-in absolute bottom-full left-0 mb-2 bg-surface-overlay border border-hairline-strong rounded-xl shadow-raised p-1.5 min-w-[260px] z-50"
            >
              <button
                type="button"
                role="option"
                id="kw-slash-idea"
                aria-selected="true"
                onMouseDown={(e) => e.preventDefault()}
                onClick={completeIdea}
                className="w-full flex items-center gap-2.5 px-2.5 min-h-11 sm:min-h-9 rounded-lg bg-ink/[0.06] text-left text-ui text-zinc-100 hover:bg-ink/[0.08]"
              >
                <JarIcon size={15} className="text-info shrink-0" />
                <span className="font-semibold text-info">/idea</span>
                <span className="text-zinc-400">Drop an idea in the jar</span>
                <kbd className="ml-auto font-sans text-meta text-zinc-500">Tab</kbd>
              </button>
            </div>
          )}
          {isMentionOpen && (
            <MentionPopover
              items={matchingItems}
              selectedIndex={safeSelectedIndex}
              onSelect={handleSelectMention}
            />
          )}
          <DictationSetupPopover d={dict} phone={phone} onOpenAccounts={onOpenAccounts} />
          <DictationLine d={dict} phone={phone} botName={title} reduced={reducedMotion} />
          <DictationAnnouncer d={dict} />

          <textarea
            ref={textareaRef}
            data-composer
            // a11y-pass (#1817): a textarea can't be a combobox (axe aria-allowed-role) and a title alone isn't a
            // name (label-title-only). It is a named textbox; ARIA 1.2 lets a textbox keep aria-autocomplete,
            // aria-controls and aria-activedescendant for the @ and / lists.
            // composer-label-and-move-wrap: a deleted bot's read-only box says so (deleted-bot-says-so/design-check.md:109).
            aria-label={removed ? `${removed.name} was deleted` : `Message ${title}`}
            aria-controls={isMentionOpen ? 'kw-mention-list' : slashOpen ? 'kw-slash-list' : undefined}
            aria-activedescendant={isMentionOpen ? `kw-mention-${safeSelectedIndex}` : slashOpen ? 'kw-slash-idea' : undefined}
            aria-invalid={ideaLine ? true : undefined}
            aria-describedby={ideaLine ? 'kw-idea-line' : undefined}
            aria-autocomplete="list"
            rows={1}
            value={inputVal}
            onFocus={composerFocusedIn}
            onBlur={composerBlurred}
            onChange={(e) => {
              const val = e.target.value;
              setInputVal(val);
              // QA F2: emptying the box lets the "Not sent" line go, so it never comes back over different text.
              if (sendFail?.retry && !val.trim() && uploads.length === 0) onDismissSendFail?.();
              dict.noteTyping();
              e.target.style.height = 'auto';
              e.target.style.height = `${Math.min(e.target.scrollHeight, 160)}px`;
              checkMention(val, e.target.selectionStart, (e.nativeEvent as InputEvent).isComposing);
            }}
            onKeyDown={handleKeyDown}
            onPaste={(e) => {
              const pasted = filesFrom(e.clipboardData.items);
              if (pasted.length) {
                e.preventDefault();
                addFiles(pasted);
              }
            }}
            onClick={(e) => {
              checkMention(inputVal, (e.target as HTMLTextAreaElement).selectionStart);
            }}
            onKeyUp={(e) => {
              if (['ArrowLeft', 'ArrowRight', 'Home', 'End'].includes(e.key)) {
                checkMention(inputVal, (e.target as HTMLTextAreaElement).selectionStart);
              }
            }}
            // Phones: "Message {name}" only when it fits on one line, else "Message" (the header names the chat)
            placeholder={removed ? `${removed.name} was deleted` : placeholder}
            readOnly={!!removed}
            aria-readonly={removed ? true : undefined}
            title="Enter to send, Shift+Enter for a new line, @ to mention"

            className={
              phone
                ? `${stacked ? 'basis-full w-full py-2' : 'flex-1 py-2.5'} transition-none min-w-0 bg-transparent px-3 text-body leading-6 text-zinc-50 placeholder:text-muted placeholder:whitespace-nowrap placeholder:overflow-hidden placeholder:text-ellipsis focus:outline-none resize-none max-h-40 font-sans`
                : 'flex-1 min-w-0 bg-transparent px-3 py-1.5 text-body text-zinc-50 placeholder-zinc-400 focus:outline-none resize-none max-h-40 font-sans'
            }
          />
          <input
            ref={fileInputRef}
            type="file"
            multiple
            hidden
            tabIndex={-1}
            onChange={(e) => {
              addFiles(filesFrom(e.target.files));
              e.target.value = '';
            }}
          />
          {/* Phone, in use: the tools get their own 44 px row under the text. Elsewhere this wrapper is
              display: contents, so the buttons sit beside the field as before. */}
          <div data-composer-tools className={stacked ? 'basis-full flex items-center h-11' : 'contents'}>
          {oneRowWords ? null : onNewPocketApp && !removed ? (
            <ComposerPlusMenu
              phone={phone}
              toolClass={phone ? toolPhone : toolDesk}
              attachDisabled={uploadSlotsLeft(uploads) === 0}
              attachTitle={uploadSlotsLeft(uploads) === 0 ? `Up to ${MAX_ATTACHMENTS} files per message` : ATTACH_TITLE}
              onAttach={() => fileInputRef.current?.click()}
              onNewPocketApp={onNewPocketApp}
              teaser={pocketTeaser ?? 'Quiz, Secret Santa and more'}
            />
          ) : (
          <button
            type="button"
            onClick={() => fileInputRef.current?.click()}
            disabled={!!removed || uploadSlotsLeft(uploads) === 0}
            title={uploadSlotsLeft(uploads) === 0 ? `Up to ${MAX_ATTACHMENTS} files per message` : ATTACH_TITLE}
            aria-label="Attach files"
            className={`${phone ? toolPhone : toolDesk} rounded-xl flex items-center justify-center flex-shrink-0 disabled:opacity-40 disabled:cursor-not-allowed transition-colors focus-visible:outline focus-visible:outline-2`}
          >
            <Paperclip size={phone ? 18 : 17} aria-hidden="true" />
          </button>
          )}
          {!oneRowWords && <button
            type="button"
            onClick={() => insertAt()}
            title="Mention a bot: it answers instead of the default"
            aria-label="Mention a bot"
            disabled={!!removed}
            className={`relative ${phone ? toolPhone : 'w-11 h-11 sm:w-9 sm:h-9 text-zinc-300 hover:text-zinc-50 hover:bg-ink/[0.08] focus-visible:outline-sky-400'} rounded-xl flex items-center justify-center flex-shrink-0 disabled:opacity-40 disabled:cursor-not-allowed transition-colors focus-visible:outline focus-visible:outline-2`}
          >
            <AtSign size={phone ? 18 : 17} aria-hidden="true" />
          </button>}
          {stacked && <span className="flex-1" aria-hidden="true" />}

          {grouped && !askOnly && !inputVal.trim() ? (
            // D1: while 2 or more bots work, Send is "Stop all": quiet, never red (nothing failed); typing brings Send back.
            <button
              type="button"
              onClick={() => {
                stopPressedRef.current = true;
                (onStopAll ?? onCancelDiscussion)?.();
              }}
              className="w-11 h-11 sm:w-9 sm:h-9 rounded-xl flex items-center justify-center transition-colors motion-reduce:transition-none flex-shrink-0 bg-surface-raised hover:bg-surface-overlay text-ink border border-hairline-strong cursor-pointer focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-focus"
              title={`Stop all ${working.length}`}
              aria-label={`Stop all ${working.length}`}
              data-stop-all=""
            >
              <Square size={10} fill="currentColor" aria-hidden="true" />
            </button>
          ) : isStreaming && !askOnly && (
            <button
              type="button"
              onClick={() => {
                stopPressedRef.current = true;
                onCancelDiscussion?.();
              }}
              className="w-11 h-11 sm:w-9 sm:h-9 rounded-xl flex items-center justify-center transition-colors flex-shrink-0 bg-bad-soft kw-hover-bad text-bad border border-bad/30 cursor-pointer focus-visible:outline focus-visible:outline-2 focus-visible:outline-bad"
              title={discussionState?.inProgress && discussionState.kind !== 'handoff' ? 'Stop Discussion' : 'Stop'}
              aria-label={discussionState?.inProgress && discussionState.kind !== 'handoff' ? 'Stop discussion' : 'Stop'}
            >
              <Square size={12} fill="currentColor" aria-hidden="true" />
            </button>
          )}
          {ideaMode && (
            <span
              data-idea-counter
              aria-hidden="true"
              className={`flex-shrink-0 px-1.5 text-meta tabular-nums ${ideaLength(inputVal) > IDEA_MAX ? 'text-bad' : 'text-zinc-500'}`}
            >
              {ideaLength(inputVal).toLocaleString('en-US')} / {IDEA_MAX.toLocaleString('en-US')}
            </span>
          )}
          {!removed && !oneRowWords && <MicButton d={dict} phone={phone} />}
          {ideaMode ? (
            <button
              type="submit"
              aria-label="Drop in the jar"
              title="Drop in the jar"
              disabled={!canSend}
              data-send-ready={canSend ? 'true' : 'false'}
              data-idea-send
              className={`w-11 h-11 ${phone ? '' : 'sm:w-9 sm:h-9'} rounded-xl flex items-center justify-center flex-shrink-0 transition-[transform,background-color] duration-150 focus-visible:outline focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-sky-400 ${
                canSend
                  ? 'bg-sky-600 text-white hover:bg-sky-700 active:scale-95 motion-reduce:transition-none motion-reduce:active:scale-100'
                  : 'bg-sky-500/20 text-sky-300/60 cursor-not-allowed'
              }`}
            >
              <JarIcon size={phone ? 18 : 17} />
            </button>
          ) : !(phone && !stacked && !oneRowWords && dict.view !== 'hidden') && (askOnly || !(isStreaming && (discussionState?.inProgress || (!canSend && !dict.busy && !offline)))) && (
            <button
              type="submit"
              aria-label={offline ? 'Send (waiting for the connection)' : dict.busy ? 'Send (waiting for dictation)' : stillUploading ? 'Send (waiting for uploads)' : askOnly ? 'Send (answers the question)' : isStreaming ? 'Send (waits for the current reply)' : 'Send'}
              title={offline ? 'Waiting for the connection to come back' : dict.busy ? 'Waiting for dictation to finish' : stillUploading ? 'Waiting for uploads to finish' : undefined}
              disabled={!canSend}
              data-send-ready={canSend ? 'true' : 'false'}
              className={`${phone ? 'w-11 h-11 ml-1.5 focus-visible:outline-accent-ink' : 'w-11 h-11 sm:w-9 sm:h-9 focus-visible:outline-sky-300'} rounded-xl flex items-center justify-center flex-shrink-0 transition-[transform,filter,box-shadow,background-color] duration-150 focus-visible:outline focus-visible:outline-2 focus-visible:outline-offset-2 ${
                canSend
                  ? phone
                    ? 'bg-sky-600 text-white hover:bg-sky-700 active:scale-95 motion-reduce:transition-none motion-reduce:active:scale-100'
                    : 'bg-accent-gradient kw-hover-deepen text-white shadow-glow active:scale-95 motion-reduce:transition-none motion-reduce:active:scale-100'
                  : phone
                    ? 'bg-zinc-800 text-zinc-500 cursor-not-allowed'
                    : 'bg-surface-overlay text-zinc-400 cursor-not-allowed'
              }`}
            >
              <ArrowUp size={phone ? 18 : 17} strokeWidth={2.4} aria-hidden="true" />
            </button>
          )}
          </div>
        </form>
        {ideaLine && (
          <p id="kw-idea-line" role="alert" data-idea-line className={`${chatHidden ? 'max-w-3xl' : 'max-w-chat'} mx-auto mt-1.5 px-1 text-meta text-bad`}>
            {ideaLine}
          </p>
        )}
        {/* Under the field: who will answer, and what the field understands. Phone (Mira 10): up to four chips
            (Answers, Skills, Model, Steps) wrap, and gap-y-4 keeps their 44 px hit areas apart. */}
        <div
          className={`${chatHidden ? 'max-w-3xl' : 'max-w-chat'} mx-auto mt-1.5 px-1 flex items-center justify-start gap-3${phone ? ' flex-wrap gap-y-4' : ''} text-meta text-zinc-400${kbd || (!showAnswers && !showModelChip && !showSkillsChip && (!showHintText || chatHidden)) ? ' hidden' : ''}`}
          data-composer-hints
        >
          {showAnswers && (
            // composer-diet a: one "who answers" control. It reads "Answers: <who> · <lead> leads ▾" and opens the
            // member list the @ button opens; picking someone puts their @name in the field, as the Ask row did.
            // Phone: drawn 32 px tall, 44 px to the touch (kws-hit), and a known lead stands alone ("Answers: <lead>
            // leads"): both names don't fit at 390 px, and the header already names the team.
            <button
              type="button"
              onClick={answersChipTap}
              aria-haspopup="listbox"
              aria-expanded={isMentionOpen}
              aria-label={chip.name}
              className={`kw-chip min-w-0 ${showHintText ? 'max-w-[min(26rem,62%)]' : 'max-w-full'} ${phone ? 'kws-hit h-8' : ''} ${target.kind === 'laya' ? 'kw-chip-accent' : target.kind === 'mention' ? 'kw-chip-info' : ''} cursor-pointer hover:border-sky-800 focus-visible:outline focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-sky-400`}
              title={target.detail}
              data-answer-target={target.kind}
              data-answers-chip=""
              data-compact={phone ? '' : undefined}
            >
              {target.kind === 'laya' ? <Sparkles size={12} className="shrink-0" aria-hidden="true" /> : !lead ? <AtSign size={12} className="shrink-0" aria-hidden="true" /> : null}
              <span className="shrink-0 whitespace-nowrap text-zinc-400 font-normal">Answers:</span>
              {!(phone && lead) && (
                <span className="min-w-0 truncate" data-answer-name="">{target.kind === 'laya' ? target.label : target.label.replace(/^@/, '')}</span>
              )}
              {lead && (
                <span className={`flex items-center gap-1 min-w-0${phone ? '' : ' pl-2 ml-0.5 border-l border-hairline'} text-zinc-300 font-normal`} data-answer-lead="">
                  {/* Resting face: at 14 px the working ring ran into "leads" (Mira F2); the reply header shows the mood. */}
                  <ModernAvatar role={lead.avatar_sprite} name={lead.name} size={14} kwantId={lead.id} mood="idle" />
                  <span className="truncate">{chip.lead} leads</span>
                </span>
              )}
              <ChevronDown
                size={12}
                className={`shrink-0 text-zinc-400 transition-transform duration-150 motion-reduce:transition-none ${isMentionOpen ? 'rotate-180' : ''}`}
                aria-hidden="true"
              />
            </button>
          )}
          {(showModelChip || showSkillsChip) && chipBot && (
            <span className="flex items-center gap-1.5 shrink-0" data-picker-chips="">
              {showSkillsChip && (
                <button
                  type="button"
                  onClick={toggleSkills}
                  onPointerEnter={warmPickers}
                  onFocus={warmPickers}
                  aria-haspopup="dialog"
                  aria-expanded={skillsOpen}
                  title={`${chipBot.name}’s skills`}
                  className={`kw-chip ${skillsOpen ? 'kw-chip-accent' : ''} ${phone ? 'kws-hit h-8' : ''} cursor-pointer focus-visible:outline focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-focus`}
                  data-skills-chip=""
                  data-compact={phone ? '' : undefined}
                >
                  <Sparkles size={12} className="shrink-0" aria-hidden="true" />
                  Skills
                </button>
              )}
              {showModelChip && (
                <button
                  type="button"
                  onClick={openModelPicker}
                  onPointerEnter={warmPickers}
                  onFocus={warmPickers}
                  aria-haspopup="dialog"
                  aria-expanded={modelOpen}
                  aria-label={`Model: ${modelChipLabel}. Change ${chipBot.name}’s model`}
                  className={`kw-chip min-w-0 max-w-[12rem] ${modelOpen ? 'kw-chip-accent' : ''} ${phone ? 'kws-hit h-8' : ''} cursor-pointer focus-visible:outline focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-focus`}
                  data-model-chip=""
                  data-compact={phone ? '' : undefined}
                >
                  <span className="truncate">{modelChipLabel}</span>
                  <ChevronDown size={12} className="shrink-0" aria-hidden="true" />
                </button>
              )}
            </span>
          )}
          {frameworkTeam && !ideaMode && (
            // steps-path-chip (design.md §6): "{Framework} · Lead picks ▾", only for a Framework with two paths.
            <StepsPathChip
              team={frameworkTeam}
              bots={teamMembers ?? []}
              leadName={teamMembers?.find((m) => m.id === teamLeadId)?.name ?? null}
              path={stepsPath}
              onPick={setStepsPath}
              phone={phone}
            />
          )}
          {showHintText && !chatHidden && (
            // ml-auto: the chips pack left, the hint stays right.
            <span className="min-w-0 truncate text-right ml-auto">
              <span className="sm:hidden">@ mention · attach files</span>
              <span className="hidden sm:inline">
                <kbd className="font-sans text-zinc-300">@</kbd> mention a bot · <kbd className="font-sans text-zinc-300">Enter</kbd> send · <kbd className="font-sans text-zinc-300">Shift+Enter</kbd> new line · drop or paste files
              </span>
            </span>
          )}
        </div>
        </>
        )}
      </div>
    </div>
      </div>
      {/* new-look-layers 1a: the status bar sits at the bottom of the main sheet, under the chat column only. */}
      {sheetTail && (
        <div ref={tailRef} data-sheet-tail="" className="shrink-0">
          {sheetTail}
        </div>
      )}
    </div>

    {/* The bot computer: the right Panel on desktop (B2b), the bottom sheet on a phone */}
    {paneNarrow ? (
      <VirtualMachinePane
        key={teamId}
        isOpen={paneNarrow ? vmOpen : panelTab === 'browser' || panelTab === 'terminal'}
        onClose={() => {
          if (onToggleVmPane) {
            onToggleVmPane();
          } else {
            setInternalIsVmPaneOpen(false);
          }
        }}
        teamId={teamId}
        teamName={teamName}
        activeUrl={activeUrl}
        pageTitle={pageTitle}
        screenshotBase64={screenshotBase64}
        isRunning={isRunning}
        browserError={browserError}
        terminalLogs={terminalLogs}
        onRefresh={onRefreshVm}
        onRestartVm={onRestartVm}
        onNavigate={onNavigateVm}
        approvalsOff={vmApprovalsOff}
        captchaStep={vmCaptchaStep}
        humanStep={vmHumanStep}
        switcher={vmSwitcher}
        onStepDone={onVmStepDone}
        solveRequest={vmSolveRequest}
        pagePick={vmPagePick}
        botNames={vmBotNames}
        showOnceBot={vmShowOnceBot}
        point={pointSink}
        running={vmRunning}
        finishedAt={paneFinishedAt}
        browsingBot={paneBot}
        trail={paneTrail}
        onTouch={onVmTouch}
        onUsage={onVmUsage}
        closing={paneNarrow ? vmClosing : false}
        embedded={
          paneNarrow
            ? null
            : { tab: panelTab === 'terminal' ? 'terminal' : 'browser', logins: panelTab === 'browser' && panelView.logins, onView: setPanelView }
        }
      />
    ) : vmOpen ? (
      <Panel
        space={spaceId}
        tabs={panelTabs}
        tab={panelTab}
        onTab={(t) => setPanelView({ tab: t, logins: false })}
        onClose={() => {
          if (onToggleVmPane) onToggleVmPane();
          else setInternalIsVmPaneOpen(false);
          // C1: with the chat hidden the header's toggle was display:none; focus it once the chat is back.
          if (chatHidden) afterRender(() => panelToggle.current?.focus());
        }}
        toggleRef={panelToggle}
        focusRequest={panelFocus}
        onTouch={onVmTouch}
        closing={vmClosing}
        chatHidden={chatHidden}
        onChatHidden={setChatHidden}
        bottomRoom={chatHidden ? composerRoom : 0}
      >
          <VirtualMachinePane
            key={teamId}
            isOpen={paneNarrow ? vmOpen : panelTab === 'browser' || panelTab === 'terminal'}
            onClose={() => {
              if (onToggleVmPane) {
                onToggleVmPane();
              } else {
                setInternalIsVmPaneOpen(false);
              }
            }}
            teamId={teamId}
            teamName={teamName}
            activeUrl={activeUrl}
            pageTitle={pageTitle}
            screenshotBase64={screenshotBase64}
            isRunning={isRunning}
            browserError={browserError}
            terminalLogs={terminalLogs}
            onRefresh={onRefreshVm}
            onRestartVm={onRestartVm}
            onNavigate={onNavigateVm}
            approvalsOff={vmApprovalsOff}
            captchaStep={vmCaptchaStep}
            humanStep={vmHumanStep}
            switcher={vmSwitcher}
            onStepDone={onVmStepDone}
            solveRequest={vmSolveRequest}
            pagePick={vmPagePick}
            botNames={vmBotNames}
            showOnceBot={vmShowOnceBot}
            point={pointSink}
            running={vmRunning}
            finishedAt={paneFinishedAt}
            browsingBot={paneBot}
            trail={paneTrail}
            onTouch={onVmTouch}
            onUsage={onVmUsage}
            closing={paneNarrow ? vmClosing : false}
            embedded={
              paneNarrow
                ? null
                : { tab: panelTab === 'terminal' ? 'terminal' : 'browser', logins: panelTab === 'browser' && panelView.logins, onView: setPanelView }
            }
          />
        {panelTab === 'work' && (
          <WorkTab view={work} botName={liveSpeaker} botId={headBotId} onShowMessage={jumpToToolReply} onBackToChat={focusComposer} />
        )}
        {panelTab === 'files' && <PanelFiles files={panelFiles} bot={keepBot} canKeep={!!keepTarget} onViewPage={(f) => viewPage(f.file, f.sharedById)} />}
        {panelTab === 'sidetasks' && sideTasks && <PanelSideTasks {...sideTasks} />}
        {panelTab === 'tools' && panelTools && <PanelTools {...panelTools} log={panelToolLog} onJump={jumpToToolReply} />}
      </Panel>
    ) : null}
      {paneNarrow && (
        <WorkSheet open={workSheetOpen} onClose={() => setWorkSheetOpen(false)} returnFocus={workBtn}>
          <WorkTab
            view={work}
            botName={liveSpeaker}
            botId={headBotId}
            phone
            onShowMessage={(id) => {
              setWorkSheetOpen(false);
              jumpToToolReply(id);
            }}
            onBackToChat={() => {
              setWorkSheetOpen(false);
              focusComposer();
            }}
          />
        </WorkSheet>
      )}
      {viewedPage && <PageViewer key={viewedPage.file.id} {...viewedPage} onClose={() => setViewedPage(null)} />}
      {layerPhase && (
        <DropLayer
          phase={layerPhase}
          card={livePhase ? card : lastCard.current}
          single={dropTo.single}
          bots={dropTo.bots}
          bottomPad={layerBox.bottomPad}
          rightGap={layerBox.rightGap}
        />
      )}
      {/* The drop card's words, and "3 files added for Frontend. Uploading." after a drop. */}
      <div role="status" aria-live="polite" className="sr-only" data-drop-announce>
        {dropAnnounce}
      </div>
</div>
  );
};
