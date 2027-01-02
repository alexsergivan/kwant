import React, { Suspense, useState, useEffect, useLayoutEffect, useRef, useCallback, useMemo } from 'react';
import { useFocusAfterRender } from './focusAfterRender';
import { flushSync } from 'react-dom';
import { recordRunWait } from './routineRow';
import { askOrder } from './askOrder';
import { mentionHandle } from './mentionHandle';
import { refreshDictation } from './dictation';
import { DecidingMap, applyDecideEvent, decisionsApi, hydrateDeciding } from './decideFirst';
import { Sidebar, Kwant, Channel, Team, memberIdsOf } from './components/Sidebar';
import { botDeleteApi, chatAfterBotDelete, dropBotFromTeams, normalizeChannels, normalizeTeams } from './botDelete';
import { SpaceSettings, SpaceSettingsTab } from './components/SpaceSettings';
import { OPEN_SPACE_DOCS_EVENT } from './keepFile';
import { InboxPage } from './components/InboxPage';
import type { MessageTarget } from './components/DoneDetail';
import { AppSettingsPage, AppsSection, InboxTab, SettingsScope, SpaceView, appSettingsPageForRow, settingsScreen, viewSegment } from './nav';
import { PHONE_QUERY } from './layout';
import { useShellBand } from './shellBand';
import { useSettingsCover } from './settingsFocus';
import { WhatsNewHost } from './components/WhatsNewSheet';
import { GetStarted, GetStartedBanner } from './components/GetStarted';
import { focusPhoneApp } from './components/PhoneAppTip';
import { focusDevSettings } from './firstScreen';
import { dismiss as dismissGetStarted, isDismissed as getStartedDismissed, shortNameList, showCard as showGetStarted, showSetupBanner, wasStarted as getStartedWasStarted } from './gettingStarted';
import { useStartVersion } from './gettingStartedInstall';
import { SpaceTile } from './components/Spaces';
import { isBusinessSpace, preloadBusiness } from './business/space';
import { ChatView, ChatMessage, DiscussionState, RoutingState, QueuedState, SendOptions } from './components/ChatView';
import { DropPillHost } from './components/DropLayer';
import { ReactResult, Reaction, optimisticReplyRef, reactionOf, saveReaction, senderLabel } from './reactReply';
import { PhoneTabBar, type PhoneTabItem } from './components/PhoneTabBar';
import { ThreadHeader, ThreadPicker, type ThreadBarProps } from './components/ThreadBar';
import { DelegationCard } from './components/DelegationCard';
import { ApprovalsOffBadge } from './components/ApprovalsSetting';
import { APPROVALS_CHANGED_EVENT, approvalModeApi, approvalsOff } from './approvalMode';
import { closeTip, recordAllow, tipDue } from './approvalsTip';
import { ApprovalsTip, TIP_DONE } from './components/ApprovalsTip';
import { QuestionCard } from './components/QuestionCard';
import { HumanStepCard } from './components/HumanStepCard';
import { StarAsk } from './components/StarAsk';
import { starAskStore } from './starAsk';
import { LiveActivity, appendThinking, applyActivity, applyPlan, parseStep, seedActivity } from './activity';
import { liveNamingOrder, namesToFill, workingLabel } from './workingStrip';
import { WorkingRow, workingRows, cancelTurn, stopAllTargets } from './workingGroup';
import { StatusBar } from './components/StatusBar';
import { noteRunsOnUsage, noteTurnStartedUsage, noteTurnUsage, seedTurnUsage } from './statusBar';
import { doneLines, stepWaitFlags } from './waitingState';
import { botOf } from './sharedFiles';
import {
  HumanStep,
  HumanStepMeta,
  applyHumanStep,
  captchaStepFor,
  closedStepText,
  humanStepsApi,
  latestOpenStep,
  openStepFor,
  openStepsByKwant,
  turnsAwaitingStep,
  withToolsFix,
  humanStepView,
} from './humanSteps';
import { noteTitle, notifyBrowserPages, pageTeam, stepPage } from './browserPages';
import { AUTO_CLOSE_DELAY_MS, PANE_EXIT_MS, PHONE_PANE_QUERY, type PaneOpener, shouldAutoClose, shouldAutoOpen } from './browserPanel';
import { McpSuggestionCard, type SuggestionSignInResult } from './components/McpSuggestionCard';
import { ConnectionSuggestionCard } from './components/ConnectionSuggestionCard';
import { connectSheetFor, type ConnectionSuggestionMeta } from './connectionSuggestions';
import { Suggestion, SuggestionMeta, applySuggestion, sayNotNow, sendSuggestion, suggestionView, suggestionsApi } from './mcpSuggestions';
import { type ServerStates, chatInstalledServers, fetchServerStates, noteInstalledServers, suggestionServerState } from './suggestionServerState';
import { removedBotOf, sendFoundBotGone, type RemovedBot } from './botRemoved';
import { ApiError, BotActionMeta, HireMeta, applyBotAction, applyHire, botActionView, botActionsApi, changesBots, decisionError, hireView, hiresApi, parseBotActionMeta } from './botActions';
import { Reloader, debouncedReload, reloadListsFor } from './liveLists';
import { BotActionCard, type BotActionDecision } from './components/BotActionCard';
import { PlanCard, type PlanAct, type PlanActOutcome } from './components/PlanCard';
import { BotPlanMeta, applyBotPlan, botPlanView, botPlansApi, isUndoConflict, planOf, planResults } from './botPlans';
import { askAbout } from './components/results/SmartResult';
import { useHosted } from './hosted';
import { HostedFirstAnswer } from './components/HostedBits';
import { HireCard, type HireDecision } from './components/HireCard';
import { RouteChoiceCard } from './components/RouteChoiceCard';
import { RouteChoiceMeta, applyRouteChoice, correctRoute, isAskingReply, rerouteTargetsFor, resolveRouteChoice, routeChoiceView } from './routeChoice';
import type { RoutineFocus } from './components/RoutinesPanel';
import { failedRoutineToastAction, isWaitingNotice, noticeTone, openFailedRoutine, openRoutineHistory, runAgain } from './routineRunAgain';
import { InboxNew } from './components/InboxNew';
import { isReview, type InboxItem } from './api/inbox';
import { needsYouTotal, unreadRows } from './doneAway';
import { batchItems, inboxNav, loadInbox, openItem, useInbox } from './inboxStore';
import { LooseEndsPage } from './components/LooseEndsView';
import { MissionBoardPage } from './components/MissionBoardView';
import { WatchChatMessage } from './components/MissionWatch';
import type { WatchMeta } from './missionWatch';
import { MISSION_BOARD_SETTING_EVENT, emitMission, parseMissionBoardSetting, sourceChat } from './missions';
import { waitsForBox } from './composerDrafts';
import { deliveredBefore, newSendId, noteRefused, noteTrying, tookUpSend } from './sendOnce';
import { type ChatTarget, type NotifiedChat, notifiedPlace, planOpenTarget } from './chatTarget';
import { ParallelPage } from './components/ParallelUniverseView';
import { PluginsPage, type PluginsPageProps } from './components/PluginsPage';
import { PLUGINS_NAME, usePluginCounts } from './plugins';
import { IdeaJarView, deleteIdea, dropIdea, emitIdeaUpdated, isIdeaCommand, onIdeaUpdated, useIdeaJarBadge } from './components/ideas';
import { ideasApi, takeArrivedText } from './ideas';
import { IdeaDropToast, type IdeaDropToastState } from './components/IdeaDropToast';
import { JAR_DROPPED, JAR_SEND_FAILED, ideaSendOutcome, useJarWobble, wobbleJar } from './ideaShell';
import { Hand, HelpCircle, ListChecks, Loader2, MessageSquare, MoreHorizontal, PanelLeft, Pin, Search, Users } from 'lucide-react';
import { NewMenu } from './components/NewMenu';
import { PhoneMore, PhonePinned } from './components/PhoneTabs';
import { TodayPage } from './components/life/TodayPage';
import { lifeEventOf, lifeStore, useLifeOn } from './life/lifeStore';
import { lifeApi } from './life/settings';
import { TG_EVENT, TelegramEventDetail, forThisSpace } from './telegram';
import { approvalAction, grantOf } from './components/ModernApprovalCard';
import { ChatApproval, OpenChat, addSettled, answeredByPerson, keepAllowedOnce, keepDenied, refusedFromRecords, settledByTime, settledFromRecords, withdrawApproval, approvalFromEvent, lateAnswerText, markApprovalWaiting, approvalsForChat, approvalsFromAway, awayTitle, syncApprovals, upsertApproval, withoutApproval } from './approvals';
import type { AgentFormData } from './components/NewAgentModal';
import { NewTeamModal } from './components/NewTeamModal';
import { ReadyTeamsProvider, TeamNeedsTop, type ReadyTeam } from './components/ReadyTeams';
import { SpaceReadyCard } from './components/SpaceReadyCard';
import { afterNewBot, generalOf, phoneFirstView } from './firstBot';
import { NewChannelModal } from './components/NewChannelModal';
import type { NewChannelBody } from './channels';
import { archivedSubtitle, archivesChats, channelBotIds, channelSubtitle, closedByArchive, isArchivedChannel, liveChannels, sendFoundChannelArchived } from './channels';
import { ArchivedAsk, ArchivedBar } from './components/ArchivedChannel';
import { ManageTeamModal } from './components/ManageTeamModal';
import { playSfx } from './audio/chiptune';
import { haptic, messageHaptic } from './haptics';
import { showToast, type ToastTone } from './toastStore';
import { notSentTo, plainError, type PlainContext, type PlainError } from './plainWords';
import { keepStreamOpen, openTurnSince, streamSignInCheck, watchConnection, type ConnectionState } from './connection';
import { ConnectionBar } from './components/ConnectionBar';
import { readWithoutLive, type WithoutLive } from './withoutLive';
import { clearAllTurns, forgetLastRuns, resetTurns, turnEnded, turnRunsOn, turnStarted } from './kwantActivity';
import { setBadgeBots, setBadgeEngines, setBadgeProfiles, setBadgeSpace } from './modelBadgeData';
import { setKnownBots } from './botLooks';
import { clearMoods, moodOutput, moodTurnEnded, moodTurnStarted, restingUntil, setMoodNeedsYou, setMoodResting } from './kwantMood';
import { noteSpaceBots } from './avatarLife';
import { browserTabDoc, createTabSignal } from './tabSignal';
import { downSinceFlipped, stoppedByOutage } from './browserOutage';
import { setBrowserWaits } from './browserOutageStore';
import { recentWork, teamMembersLeadFirst, type ChatHome } from './botHome';
import { openSearchPick, readRecentChats, rememberChat, searchPages, shownChat, type PlaceTarget } from './searchPlaces';
import { approvalsDiffers } from './components/Sidebar';
import { botStatuses, busyLines } from './botStatus';
import { auditShortLine, auditTurnLine } from './auditor';
import { type H4Status, type HeldSend, afterRelease, applyBotStatusEvent, h4Api, heldFromReply, heldLine, heldMessages, stillHeld, withLimitLines, withLimitWaits, withQuietLines } from './h4Status';
import { HeldLine } from './components/HeldLine';
import { type BrowsingMap, expireBrowsing, globeRows, noteBrowser, ownerStillRunning, pruneBrowsing, seedBrowsing, switchEntries } from './watchLive';
import { LiveMissPage } from './components/WatchLive';
import { PAGE, mergeLatest, prependOlder, reachedStart, startLabel } from './chatPages';
import {
  ChatLoads,
  Delegation,
  DelegationMeta,
  Thread,
  TrackedTurn,
  TurnMap,
  applyDelegation,
  applyTurnEvent,
  backgroundTurns,
  delegationsToRefresh,
  hydrateTurns,
  isStaleDelegationFetch,
  messageContextId,
  parseDelegationMeta,
  delegationWaiting,
  delegationWaitingApproval,
  queuePosition,
  queuedInChat,
  reloadOnTurnEnd,
  landedNewReply,
  settlesOnTurnComplete,
  shouldRenderDelta,
  streamTarget,
  waitsForOtherBot,
  threadBadge,
  writingBadge,
  threadsApi,
  turnsIn,
  rereadDue,
  unlistedLive,
  upsertThread,
  sandboxTeamOfThread,
} from './threads';
import { createStreamText, NO_STREAM } from './streamText';
import { Profile, profilesApi } from './profiles';
import { FailoverEvent, createOutageLog, failoverNotice, outageKey } from './failover';
import type { SwitchNote } from './failoverNotes';
import {
  NotifyEvent,
  NotifyKind,
  SearchHit,
  TOAST_KINDS,
  browserNotifyEnabled,
  channelLabel,
  continuityApi,
  emitContinuity,
  jumpRoute,
  notificationPermission,
  shouldShowOsNotification,
} from './continuity';
import type { PinnedItem } from './components/Instructions';
import type { EditTab } from './components/NewAgentModal';
import { Skill, applySkillEvent, pendingByKwant, skillsApi } from './skills';
import { AttachmentRef, sendAttachmentErrorText } from './attachments';
import {
  Answer,
  AnswerOutcome,
  Question,
  QuestionMeta,
  applyQuestion,
  hydrateQuestions,
  latestOpenQuestion,
  questionsApi,
  standingYesRefused,
  turnsAwaitingAnswer,
  questionView,
} from './questions';
import { TeamRuleMeta, botForRule } from './teamRules';
import { AwayError, AwayItem, affectsAway, awayApi, clearAnswered, handOffRetryTask, resolveBody } from './away';
import { scrollToDispute } from './memoryTidy';
import { askAction, asksHere, closedId, markHolds, needsYouListedIds, onlyHeldPush, stripOwnsRetry, onlyLiveApproval, stripHasLiveApproval, isHandOff, dismissKind, dropClosed, loadAskWindow, openTarget as askOpenTarget, resendTarget, retryRoute, RetryStopped, switchFor, type AskAction, type Here } from './askHere';
import { NeedsYouStrip } from './components/NeedsYouStrip';
import { chainBudgetApi } from './chainBudget';
import { needsYouRows, attentionRows, NEEDS_YOU_LABEL, waitingMembers, needsElsewhere, elsewhereWords, rowText, waitsText, chatWaits, rowInStrip, unreadFinished, finishedLine, type AttentionRow, type NeedsYouRow } from './chatsTab';
import { loadOpenedAt, saveOpenedAt } from './openedAt';
import { attentionStatus, cardLines, headStatusLine, liveLineHides } from './statusLine';
import { monitorRows, type MonitorRow } from './monitor';
import { WorkingMonitor } from './components/WorkingMonitor';
import { Space, eventsUrl, getCurrentSpace, pickInitialChat } from './spaces';
import { MovedComposer, SpaceMoveHost, useMoveServers } from './components/SpaceMoveBits';
import { canRunNow, isUsable } from './engines';
import { lostAccount } from './lostAccount';
import { pinAfterPick } from './modelPick';
import { useEngines } from './useEngines';
import { useSignInEnds } from './useSignInEnds';
import { canInstall, setupApi } from './setupInstall';
import { claudeNeedsSignIn } from './claudeLogin';
import { PersonCancelledError, SIGNED_OUT_EVENT, personFetch } from './auth';
import { ContinueError, continueChatApi, continueErrorLine, continuedLine, forkOf } from './continueChat';
import { OPEN_ADD_TOOL_EVENT, type OpenAddTool, signInToServer } from './mcp';
import type { McpServerFocus } from './components/McpServersModal';
import { isTeamChannel, teamChannelOf, teamOfChannel } from './teamChannel';
import { PromptContext, suggestedPrompts } from './suggestedPrompts';
import { isNotificationOpen, placeOfNotification, showDeviceNotification } from './push';
import { requestSpendStopFocus } from './spendStop';
import { SpendStopNeedsYou } from './components/SpendStop';
import { SignInEndsNeedsYou } from './components/SignInEndsNeedsYou';
import { BudgetNeedsYou } from './components/BotBudget';
import { WorkFilesNeedsYou } from './components/WorkFilesNeedsYou';
import { useWorkFilesWaiting, workFilesStore } from './workFiles';
import { WatchdogNeedsYou, type WatchdogOpenTarget } from './components/WatchdogNeedsYou';
import { GoalsNeedYou } from './components/GoalsNeedYou';
import { ProposedFactsNeedYou } from './components/ProposedFactsNeedYou';
import { useProposedFacts } from './proposedFacts';
import { dropGoalIfNoBoard, openGoalNotice, openGoalOnBoard, parseGoalDraftFailed } from './goals';
import { budgetStore, isBudgetMessage, requestBudgetFocus, sendWaitsForBudget } from './botBudget';
import { EMPTY_PILL, NUDGES_SETTING_EVENT, browserIconDoc, createArrivals, createNudgeIcon, nudgesEnabled, pillAdd, pillPrune, setAppBadgeCount, shouldPill, type Nudge, type PillState } from './attention';
import { NeedsYouPill } from './components/NeedsYouPill';
import { DevModeError, devApi, devStore, devTeamRefs } from './devMode';
import { GitHubConnectHost, connectedToast, openGitHubConnect } from './components/GitHubConnect';
import { HomeAssistantHost, openHomeAssistant } from './components/HomeAssistantSheet';
import { SideToggleContext } from './components/PageHeader';
import { RoutinesPage } from './components/RoutinesPage';
import { emptyAddBox } from './components/RoutinesPanel';
import { PocketAppsPage, PocketGallerySheet, loadPocketSettings, usePocketSettings } from './components/PocketGallery';
import { galleryKits, kitsTeaser } from './pocketGallery';
import { JiraSetupHost } from './components/JiraSetup';
import { useDevMode, useDevModeOn } from './components/DevModeSwitch';
import { DevModeSuggestion, SUGGEST_HIDDEN } from './components/DevModeSuggestion';
import { dismissSuggest, ensureDevState, suggestDismissed, suggestShows } from './devSuggest';
import { DEV_CARD_EVENT, DevDeskView, type DevCardEvent } from './components/DevDesk';
import { DEV_TICKET_EVENT, DEV_TICKET_PROGRESS_EVENT } from './components/dev/TicketsTab';
import { PrepushNeedsYou, PrepushThread, jumpToCard, threadCards, usePrepushCards, type PrepushEventDetail } from './components/dev/PrepushThread';
import { PrepushPointers } from './components/dev/PrepushPointers';
import { ModernAvatar, useKwantWorking } from './components/ModernAvatar';
import { PREPUSH_EVENT, liveCard, messageNotSent as prepushMessageNotSent, needsYou as prepushNeedsYou, overrideMessage, prepushApi, type PrepushCard as PrepushCardData } from './dev/prepush';
import { StepReview } from './components/ShowOnce';
import { GuideHelpButton, GuideLayer, PIP_PHONE_LINE, PipPerch, PipRailHome, closeGuidePanel, guidePanelOpen, openGuidePanel, usePipPad } from './components/PipHome';
import { ShowMeLayer } from './components/ShowMe';
import { type GuideInfo, type GuideScreen, NO_GUIDE, fetchGuide, screenTarget, setPipHidden, withoutGuide } from './guide';
import { latestWhatsNew } from './whatsNewContent';
import { openWhatsNew, otherDialogOpen } from './whatsNewSheet';
import type { FloorResolveOpts } from './dev/types';
import type { FrameworkTeam } from './components/FrameworkSettings';
import { stepsBody } from './stepsPath';
import { NOT_NOW } from './checkFirst';
import { CheckFirstDialog, CheckFirstHost } from './components/CheckFirstDialog';
import { fetchListRetrying } from './firstLoad';
import { lazyPreload, preloadPanelsWhenIdle } from './lazyPreload';

// Kwant and Tools editors are their own chunks. They stay mounted (rendering nothing while closed),
// so both load right after start-up and opening them never waits.
const DeleteBotDialog = lazyPreload('deleteBot', () => import('./components/DeleteBotDialog').then((m) => ({ default: m.DeleteBotDialog })));
const NewAgentModal = lazyPreload('newBot', () => import('./components/NewAgentModal').then((m) => ({ default: m.NewAgentModal })));
const McpServersModal = lazyPreload('mcp', () => import('./components/McpServersModal').then((m) => ({ default: m.McpServersModal })));
const ChannelInstructionsModal = lazyPreload('channelInstructions', () =>
  import('./components/ChannelInstructionsModal').then((m) => ({ default: m.ChannelInstructionsModal })),
);
const BusinessView = lazyPreload('business', () => preloadBusiness().then((m) => ({ default: m.BusinessView })));
const SearchModal = lazyPreload('search', () => import('./components/SearchModal').then((m) => ({ default: m.SearchModal })));
/** No composer starters (kwant Cloud first run: Pip's own starters are the one row). */
const NO_SUGGESTIONS: never[] = [];
const SettingsModal = lazyPreload('settings', () => import('./components/SettingsModal').then((m) => ({ default: m.SettingsModal })));

/** Where to land when a space opens: a channel or a bot's direct chat. */
export interface SpaceTarget {
  channelId?: string;
  botId?: string;
  /** W2: the chat's `/live` address, with the browser panel open. */
  live?: boolean;
  /** 0.8.1 F6: one of the bot's conversations (`/b/<bot>/t/<thread>`). */
  threadId?: string;
  /** 0.8.1 F6: the card to show there (`?card=`), an approval's id. */
  cardId?: string;
}

export interface SpaceAppProps {
  space: Space;
  spaces: Space[];
  initialTarget: SpaceTarget | null;
  /** Where to open instead of a chat when the space mounts: an address like /inbox or
   * /settings/accounts (Accounts, right after creating a space). */
  initialView?: SpaceView | null;
  /** Asks the open space to show a view (the rail's gear, Back and Forward). `seq` makes a repeat count. */
  viewRequest?: { view: SpaceView | null; seq: number } | null;
  /** The view shown changed (null: a chat), for the address bar. */
  onViewChange?: (view: SpaceView | null) => void;
  onSwitchSpace: (id: string, to?: SpaceTarget | null) => void;
  onCreateSpace: () => void;
  onOpenArchived: () => void;
  /** Re-reads the space list (counts, #general appearing, a rename). */
  onSpacesChanged: () => void;
  onSpaceArchived: (space: Space) => void;
  /** The open chat changed, for the address bar and reopening it later. */
  onChatChange: (target: SpaceTarget) => void;
}

/** Below 768px the space is one column: a list or a chat, with a tab bar. */
function useIsPhone(): boolean {
  const [phone, setPhone] = useState(() => typeof window !== 'undefined' && !!window.matchMedia?.(PHONE_QUERY).matches);
  useEffect(() => {
    const mq = window.matchMedia?.(PHONE_QUERY);
    if (!mq) return;
    const on = () => setPhone(mq.matches);
    mq.addEventListener('change', on);
    return () => mq.removeEventListener('change', on);
  }, []);
  return phone;
}

/** The current space's channels from the server; rejects when they can't be read, so the list on screen stays. */
const fetchChannelList = async (): Promise<Channel[]> => {
  const cRes = await fetch('/api/channels');
  if (!cRes.ok) throw new Error(`HTTP ${cRes.status}`);
  return normalizeChannels<Channel>(await cRes.json());
};

// new-look-phone-tabs (B3, D3): Jar moved into Pinned, Inbox is Needs you, Space settings is in More.
type PhoneTab = 'chats' | 'bots' | 'needs' | 'pinned' | 'more';
type MainPage = 'inbox' | 'board' | 'parallel' | 'dev' | 'jar' | 'pocket' | 'routines' | 'today' | 'plugins' | 'business';

/** Phones: what a page shows, opened by a tap or by a link. Every page covers the list but the jar, a tab of it (spec §2.2). */
const phoneViewForPage = (page: MainPage): 'list' | 'chat' => (page === 'jar' ? 'list' : 'chat');

/** One space: its bots, teams, channels and chats. Remounted for every space, so nothing carries over. */
export const SpaceApp: React.FC<SpaceAppProps> = ({
  space,
  spaces,
  initialTarget,
  initialView = null,
  viewRequest = null,
  onViewChange,
  onSwitchSpace,
  onCreateSpace,
  onOpenArchived,
  onSpacesChanged,
  onSpaceArchived,
  onChatChange,
}) => {
  const isPhone = useIsPhone();
  // A Business space opens on Otto's desk, with no bot list beside it (business/space.ts).
  const [bizSpace] = useState(() => isBusinessSpace(space.id));
  // Phones: the list (one tab of it) or the open chat.
  // A link to a page opens it as a tap does (showPage): the Inbox, the Mission board, Parallel Universe
  // and the Dev desk cover the list; the Idea jar is a tab of it. Otherwise a chat link opens the chat.
  const [phoneView, setPhoneView] = useState<'list' | 'chat'>(() =>
    initialView && initialView.kind !== 'settings'
      ? phoneViewForPage(initialView.kind)
      : initialTarget?.channelId || initialTarget?.botId || initialTarget?.live || bizSpace
        ? 'chat'
        : 'list',
  );
  const [phoneTab, setPhoneTab] = useState<PhoneTab>(() => (initialView?.kind === 'jar' ? 'pinned' : 'chats'));
  const [loaded, setLoaded] = useState(false);
  // lazy-preload: once the space has loaded and the browser is idle, fetch the lazy panels so their first open is instant.
  useEffect(() => (loaded ? preloadPanelsWhenIdle() : undefined), [loaded]);
  const [kwants, setKwants] = useState<Kwant[]>([]);
  // Whether the bot list is as new as the last bot change seen. Until then cards can't tell a
  // deleted bot from one not fetched yet (a card for a new bot arrives before the list reloads).
  const [rosterFresh, setRosterFresh] = useState(false);
  const botIds = useMemo(() => (rosterFresh ? new Set(kwants.map((k) => k.id)) : null), [kwants, rosterFresh]);
  // Living avatars: a bot that joins this space after its first fresh roster says hello once (a happy hop).
  useEffect(() => {
    if (botIds) noteSpaceBots(space.id, [...botIds]);
  }, [botIds, space.id]);
  const [channels, setChannels] = useState<Channel[]>([]);
  const [teams, setTeams] = useState<Team[]>([]);
  /** The first load's /api/teams kept failing: the Bots section says so rather than showing no teams. */
  const [teamsFailed, setTeamsFailed] = useState(false);
  // The bot list still failed after the first load's retries: the Bots section says so instead of "No bots yet".
  const [kwantsFailed, setKwantsFailed] = useState(false);
  // How many whole team / bot lists have landed (first load, roster event, Retry, delete-bot reload). A load notes the
  // count when it starts and applies its answer, or its failure, only if none landed since: a late first-load answer
  // never puts "Couldn't load" over a list a roster event loaded, nor swaps it for an older list (Rigel R1/R4, #1735).
  const teamsLandedRef = useRef(0);
  const kwantsLandedRef = useRef(0);
  const [selectedId, setSelectedId] = useState<string>('');
  const [isChannel, setIsChannel] = useState(true);
  const [selectedTeamId, setSelectedTeamId] = useState<string | null>(null);
  const [messages, setMessages] = useState<ChatMessage[]>([]);
  const [messagesError, setMessagesError] = useState<string | null>(null);
  /** errors-said-once PX-01: the sends that didn't go, oldest first. A chat shows one, right above the composer: the one
   * its box holds. A second one lost at the same time waits behind it (composerDrafts.ts). */
  const [sendFails, setSendFails] = useState<{ ctx: string; error: PlainError; clientId: string }[]>([]);
  // deleted-bot-says-so (#1814): bots deleted elsewhere (another tab, the API) while this tab had them, by id.
  // An open chat with one stays on screen with one calm "Ava was deleted" line and the composer read-only.
  const [removedBots, setRemovedBots] = useState<Record<string, string>>({});
  /** A bot deleted somewhere else: out of the lists and its teams; its open chat says so. */
  const botWentAway = useCallback((id: string, name: string) => {
    setRemovedBots((prev) => (prev[id] === name ? prev : { ...prev, [id]: name }));
    setKwants((prev) => (prev.some((k) => k.id === id) ? prev.filter((k) => k.id !== id) : prev));
    setTeams((prev) => dropBotFromTeams(prev, id));
  }, []);
  /** The chat whose messages have finished loading at least once since it opened (What's new waits for it). */
  const [messagesLoadedFor, setMessagesLoadedFor] = useState<string | null>(null);
  // The open thread of the selected bot; null for its direct chat (and for channels).
  const [openThreadId, setOpenThreadId] = useState<string | null>(null);
  const openThreadIdRef = useRef(openThreadId);
  openThreadIdRef.current = openThreadId;
  const openCtx = openThreadId || selectedId;
  const openCtxRef = useRef(openCtx);
  openCtxRef.current = openCtx;
  // What the open chat is streaming; other chats' streams are kept in streamsRef until opened.
  // The open chat's streaming reply (14b): a store only the live reply subscribes to, not App state, so a
  // token never re-renders the app or the finished messages. Updates land once per frame, with one blip.
  // useState, not useMemo: React may drop a memo, and the store must live as long as the app (#642 QA).
  const [streamStore] = useState(() =>
    createStreamText({}, { onFrame: (prev, next) => next.text !== prev.text && playSfx('blip') }),
  );
  const streamsRef = useRef<Record<string, { text: string; thinking: string }>>({});
  // Running turns' live steps by turn id (with the chat they belong to), until the saved reply shows.
  const [activity, setActivity] = useState<Record<string, LiveActivity & { ctx: string }>>({});
  const activityRef = useRef(activity);
  const setActivityMap = (next: Record<string, LiveActivity & { ctx: string }>) => {
    activityRef.current = next;
    setActivity(next);
  };
  // Chats with a reply in flight -> who is replying. Several can stream at once.
  const [live, setLive] = useState<Record<string, string>>({});
  const liveRef = useRef(live);
  // Chat the last send or discussion started in; untagged events (team discussions) go here.
  const streamingContextIdRef = useRef<string | null>(null);
  const [turns, setTurns] = useState<TurnMap>({});
  // #1815: the live connection to kwant, as the quiet "Offline · reconnecting…" bar shows it.
  const [connection, setConnection] = useState<ConnectionState>('online');
  // one-ask-one-reply F1: the turns whose row Stop was pressed, until they leave `turns`.
  const [stoppingTurns, setStoppingTurns] = useState<Set<string>>(() => new Set());
  // Chats where a held reply is being decided ("Team is deciding…"), from decide_updated.
  const [deciding, setDeciding] = useState<DecidingMap>({});
  const turnsRef = useRef(turns);
  turnsRef.current = turns;
  const [threadsByKwant, setThreadsByKwant] = useState<Record<string, Thread[] | undefined>>({});
  const threadsByKwantRef = useRef(threadsByKwant);
  threadsByKwantRef.current = threadsByKwant;
  const [threadErrors, setThreadErrors] = useState<Record<string, string | null>>({});
  const [showArchived, setShowArchived] = useState(false);
  const [delegations, setDelegations] = useState<Record<string, Delegation>>({});
  const delegationsRef = useRef(delegations);
  delegationsRef.current = delegations;
  /** Ids known to be threads, so their messages load from the thread route. */
  const knownThreadsRef = useRef<Set<string>>(new Set());
  const threadsLoadingRef = useRef<Set<string>>(new Set());
  const delegationsFetchedRef = useRef<Set<string>>(new Set());
  /** One counter for live hand-off updates (`live[id]`) and refetches, so an older fetch can't win. */
  const delegationSeqRef = useRef<{ n: number; live: Record<string, number> }>({ n: 0, live: {} });
  const noteLiveDelegation = (id: string) => {
    delegationSeqRef.current.live[id] = ++delegationSeqRef.current.n;
  };
  const selectedIdRef = useRef<string>(selectedId);
  selectedIdRef.current = selectedId;
  const isChannelRef = useRef<boolean>(isChannel);
  isChannelRef.current = isChannel;
  const messagesCacheRef = useRef<Record<string, ChatMessage[]>>({});
  const [discussionState, setDiscussionState] = useState<DiscussionState>({ inProgress: false });
  const [routingState, setRoutingState] = useState<RoutingState | null>(null);
  const routingStartedAtRef = useRef<number>(0);
  const discussionInProgressRef = useRef(false);
  // 32g: counts handoffs, so only the newest one's reload swaps the speaker.
  const handoffRef = useRef(0);
  const kwantsRef = useRef<Kwant[]>(kwants);
  kwantsRef.current = kwants;
  const channelsRef = useRef<Channel[]>(channels);
  channelsRef.current = channels;
  const teamsRef = useRef<Team[]>(teams);
  teamsRef.current = teams;
  const activeTeamIdRef = useRef<string | null>(selectedTeamId);
  activeTeamIdRef.current = selectedTeamId;
  const activeSandboxIdRef = useRef<string>('default');
  const currentKwantRef = useRef<Kwant | null>(null);
  const currentTeamRef = useRef<Team | null>(null);
  // Every tool approval still waiting, from live events and, after a reload or reconnect, the server.
  const [pendingApprovals, setPendingApprovals] = useState<ChatApproval[]>([]);
  const pendingRef = useRef<ChatApproval[]>([]);
  pendingRef.current = pendingApprovals;
  // Approvals allowed in Telegram, kept in their chat as one line (live, and from the server after a reload).
  const [settledApprovals, setSettledApprovals] = useState<ChatApproval[]>([]);
  // Seen live since the last server list: kept even if that list was fetched just before.
  const liveApprovalIdsRef = useRef<Set<string>>(new Set());
  const dropApproval = (id: string) => {
    liveApprovalIdsRef.current.delete(id);
    setPendingApprovals((prev) => withoutApproval(prev, id));
  };
  const [tokensUsed, setTokensUsed] = useState(0);

  // Settings: open on This space (one tab) or All spaces, or closed (tab null).
  const [spaceSettingsTab, setSpaceSettingsTab] = useState<SpaceSettingsTab | null>(() =>
    initialView?.kind === 'settings' ? (initialView.scope === 'space' ? initialView.tab : 'general') : null,
  );
  const [settingsScope, setSettingsScope] = useState<SettingsScope>(() => (initialView?.kind === 'settings' ? initialView.scope : 'space'));
  // 36e: the open Settings › All spaces page (General, Bots on their own, Usage, Notifications); it shows in the address.
  const [appSettingsPage, setAppSettingsPage] = useState<AppSettingsPage>(() =>
    initialView?.kind === 'settings' && initialView.scope === 'app' ? initialView.page ?? 'general' : 'general',
  );
  // Bumped when Space settings closes, so open bot forms read account status again.
  const [settingsClosedCount, setSettingsClosedCount] = useState(0);
  // Set when Accounts opens from a "Sign in with Claude" hint, to focus that button.
  const [claudeSignInFocus, setClaudeSignInFocus] = useState(0);
  // keep-file-for-bot: bumped when a chat's "Keep files for <bot>" opens Documents, so its Add button takes focus.
  const [docsFocusAdd, setDocsFocusAdd] = useState(0);
  // Set by a routine card's Edit or Pause, so Routines opens at that routine.
  const [routineFocus, setRoutineFocus] = useState<RoutineFocus | null>(null);
  // Apps & accounts opens at a section (AI accounts); seq re-scrolls on a second ask.
  const [appsSection, setAppsSection] = useState<{ section: AppsSection; seq: number; account?: string } | null>(() =>
    initialView?.kind === 'settings' && initialView.scope === 'space' && initialView.section ? { section: initialView.section, seq: 1 } : null,
  );
  // A connection card's button: the Connect <App> sheet to open on Plugins & MCPs; gone once it's open.
  const [connectApp, setConnectApp] = useState<NonNullable<PluginsPageProps['connectApp']> | null>(null);
  const openSpaceSettings = (tab: SpaceSettingsTab = 'general', section?: AppsSection, account?: string) => {
    // new-look 4b: Routines is a page now; every "open Routines" (cards, notifications, Show me) lands there.
    if (tab === 'routines') {
      showPageRef.current('routines');
      playSfx('click');
      return;
    }
    setAppsSection(section ? { section, seq: Date.now(), ...(account ? { account } : {}) } : null);
    setClaudeSignInFocus(0);
    setRoutineFocus(null);
    setSettingsScope('space');
    setSpaceSettingsTab(tab);
    playSfx('click');
  };
  // keep-file-for-bot: a chat file's "Space docs" link and the "Keep files for <bot>" chip open Documents.
  const openSpaceSettingsRef = useRef(openSpaceSettings);
  openSpaceSettingsRef.current = openSpaceSettings;
  useEffect(() => {
    const onOpen = (e: Event) => {
      openSpaceSettingsRef.current('docs');
      if ((e as CustomEvent<{ focusAdd?: boolean }>).detail?.focusAdd) setDocsFocusAdd(Date.now());
    };
    window.addEventListener(OPEN_SPACE_DOCS_EVENT, onOpen);
    return () => window.removeEventListener(OPEN_SPACE_DOCS_EVENT, onOpen);
  }, []);
  // The suggestion's Turn on: Settings › This space › General, the Dev mode card (first there) in view and
  // focused. It doesn't switch Dev mode on: the person presses the button on the card.
  const openDevSuggest = () => {
    openSpaceSettings('general');
    focusDevSettings();
  };
  // Settings › All spaces: what applies to every space and to the app.
  const openAppSettings = (page: AppSettingsPage = 'general') => {
    setAppSettingsPage(page);
    setSettingsScope('app');
    setSpaceSettingsTab((t) => t ?? 'general');
    playSfx('click');
  };
  // At one account when given (a gave-up notice's Update key); a click handler's event is not an account.
  const openSettings = (account?: unknown) => openSpaceSettings('apps', 'accounts', typeof account === 'string' ? account : undefined);
  // Settings › All spaces › Usage, at the daily spending stop's fields.
  const openUsageSettings = () => {
    setSettingsFocusRow('spend-stop');
    openAppSettings(appSettingsPageForRow('spend-stop'));
  };
  // Isolation notices: App settings at the Computer card, "Run Claude inside the VM" focused.
  const openComputerSettings = () => {
    setSettingsFocusRow('claude-isolation');
    openAppSettings(appSettingsPageForRow('claude-isolation'));
  };
  // 34h: a "Sign in again" from a chat line or the Inbox opens Plugins & MCPs on that connection's row.
  const [connectionFocus, setConnectionFocus] = useState<{ id: string; seq: number } | null>(null);
  // 0.9.0 P5: "See the note" in a chat opens the page on that one note.
  const [toolNoteFocus, setToolNoteFocus] = useState<string | null>(null);
  // Each opener goes to the page first: showPage drops whatever an earlier link asked for.
  const openConnections = (focusId?: string) => {
    showPageRef.current('plugins');
    playSfx('click');
    // Callers wired straight to onClick pass an event: only a string is a row.
    if (typeof focusId === 'string' && focusId) setConnectionFocus({ id: focusId, seq: Date.now() });
  };
  // A bot's "suggests a connection" card: the page with that app's Connect sheet open and the bot ticked.
  const openConnectSheet = (meta: ConnectionSuggestionMeta) => {
    openConnections();
    setConnectApp({ ...connectSheetFor(meta), seq: Date.now() });
  };
  const openToolNote = (noteId: string) => {
    openConnections();
    setToolNoteFocus(noteId);
  };
  const openClaudeSignIn = () => {
    setClaudeSignInFocus(Date.now());
    setAppsSection({ section: 'accounts', seq: Date.now() });
    setSettingsScope('space');
    setSpaceSettingsTab('apps');
  };
  // This space's engine checks, shared with the sidebar: the setup banner, the "can't answer"
  // card and the bots' online dots all read whether anything can run.
  const engines = useEngines(true);
  const canRun = canRunNow(engines.engines);
  const ollamaReady = engines.engines ? engines.engines.some((e) => e.id === 'ollama' && isUsable(e)) : null;
  const offerClaude = canRun === false && claudeNeedsSignIn(engines.engines);
  // Claude Code isn't here but kwant can install it: "Set up Claude" installs, then signs in, in one go.
  const claudeMissing = canRun === false && !!engines.engines?.some((e) => e.id === 'claude' && e.status === 'not_installed' && e.enabled !== false);
  const [claudeInstallable, setClaudeInstallable] = useState(false);
  useEffect(() => {
    if (!claudeMissing) return;
    let gone = false;
    setupApi
      .status()
      .then((items) => !gone && setClaudeInstallable(canInstall(items, 'claude') === true))
      .catch(() => !gone && setClaudeInstallable(false));
    return () => void (gone = true);
  }, [claudeMissing]);
  const offerSetup = claudeMissing && claudeInstallable;
  const setupAction = offerSetup || offerClaude ? openClaudeSignIn : openSettings;
  // O2: the Get started card in #general (design next-076/onboarding §3–§13). Re-renders when this
  // browser's getting-started state changes (choice, kept, dismissed).
  useStartVersion();
  const gsDismissed = getStartedDismissed(space.id);
  // C1 + Minor d: on a phone, open #general while getting started is unfinished (not the chats list): when
  // nothing can run yet, or when #general shows its Get started card (firstBot.ts phoneFirstView). Once.
  const c1Done = useRef(false);
  useEffect(() => {
    if (c1Done.current || !isPhone || !loaded) return;
    const general = generalOf(channels, space.general_channel_id);
    const view = phoneFirstView({
      linked: !!(initialView || initialTarget?.channelId || initialTarget?.botId || initialTarget?.live),
      canRun,
      dismissed: gsDismissed,
      hasBots: kwants.length > 0,
      inGeneral: isChannel && !!general && selectedId === general.id && !openThreadId,
      generalLoaded: messagesLoadedFor === openCtx,
      // The same rule as the card itself (getStartedEligible, further down), read once #general has loaded.
      cardShows: showGetStarted({
        dismissed: gsDismissed,
        canRun,
        generalMessages: messages.length,
        teams: teams.length,
        started: getStartedWasStarted(space.id),
        mainSpace: space.is_default,
      }),
    });
    if (view === 'wait') return;
    c1Done.current = true;
    if (view !== 'general') return;
    if (general) handleSelectChannel(general);
    else setPhoneView('chat');
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [isPhone, loaded, canRun, channels, messagesLoadedFor]);
  // The sidebar and chat under Settings or the New bot modal: inert while either is open (the space rail stays usable).
  const contentRef = useRef<HTMLDivElement>(null);
  const changeSpaceSettingsTab = (tab: SpaceSettingsTab) => {
    setSpaceSettingsTab(tab);
    // new-look 4b: Settings › Routines closes Settings and opens the Routines page (the sidebar row's view).
    if (tab === 'routines') showPageRef.current('routines');
  };
  const closeSpaceSettings = () => {
    setSpaceSettingsTab(null);
    setSettingsFocusRow(null);
    setSettingsClosedCount((n) => n + 1);
    // A key may have been added or removed: the dictation mic asks again.
    refreshDictation();
    // Accounts may have changed: the getting-started list counts the ready ones.
    onSpacesChanged();
  };
  const [isMcpOpen, setIsMcpOpen] = useState(false);
  // B2c: goes up when Edit bot or the servers screen closes, so Panel › Tools loads this bot's switches again, and a chat's
  // tool cards their list
  const [toolsRefresh, setToolsRefresh] = useState(0);
  // Connections' "+ Add connection" opens Tools straight on adding a server.
  const [mcpStartAdding, setMcpStartAdding] = useState(false);
  // Add a tool opened from Plugins & MCPs' search, straight on that tool's form.
  const [mcpStartWith, setMcpStartWith] = useState<OpenAddTool | null>(null);
  // 0.9.55 (#1262): a Tools step's "Open Tools" opens Tools › MCP servers on that server's row (34h's row light).
  const [mcpFocus, setMcpFocus] = useState<McpServerFocus | null>(null);
  const openToolsAt = (serverId: string | null, serverName: string | null) => {
    playSfx('click');
    setMcpStartAdding(false);
    setMcpStartWith(null);
    setMcpFocus(serverId || serverName ? { id: serverId, name: serverName, seq: Date.now() } : null);
    setIsMcpOpen(true);
  };
  useEffect(() => {
    const open = (e: Event) => {
      setMcpStartWith((e as CustomEvent<OpenAddTool>).detail ?? null);
      setMcpStartAdding(true);
      setIsMcpOpen(true);
    };
    window.addEventListener(OPEN_ADD_TOOL_EVENT, open);
    return () => window.removeEventListener(OPEN_ADD_TOOL_EVENT, open);
  }, []);
  const [isSearchOpen, setIsSearchOpen] = useState(false);
  const [editingChannelInstructions, setEditingChannelInstructions] = useState<Channel | null>(null);
  const [highlightMessageId, setHighlightMessageId] = useState<string | null>(null);
  // 22i: the highlight a Needs-attention row asked for also gets the pre-push ring.
  const [ringId, setRingId] = useState<string | null>(null);
  // Older messages shown instead of the latest (a search hit beyond them). Kept apart from the
  // cache, which live updates keep current underneath.
  const [historyWindow, setHistoryWindow] = useState<{ ctx: string; messages: ChatMessage[] } | null>(null);
  const [profiles, setProfiles] = useState<Profile[]>([]);
  const [switchNotes, setSwitchNotes] = useState<SwitchNote[]>([]);
  const switchLogRef = useRef(createOutageLog());
  // What fills the main pane instead of a chat: the Inbox (New or Loose ends), the Mission board
  // or Parallel Universe. The Inbox's unseen count is the sidebar badge.
  const [page, setPage] = useState<'chat' | MainPage>(() =>
    initialView && initialView.kind !== 'settings'
      ? initialView.kind
      : bizSpace
        ? 'business'
        : 'chat',
  );
  const [inboxTab, setInboxTab] = useState<InboxTab>(() => (initialView?.kind === 'inbox' ? initialView.tab : 'new'));
  const showPage = (next: MainPage, tab: InboxTab = 'new') => {
    setPage(next);
    if (next === 'inbox') setInboxTab(tab);
    // What a link asked Plugins & MCPs to open on is for that one visit.
    setToolNoteFocus(null);
    setConnectionFocus(null);
    setConnectApp(null);
    if (spaceSettingsTab) closeSpaceSettings();
    // Phones keep the tab bar under the jar (it's a tab, spec §2.2); every other page covers the list.
    if (next === 'jar' && isPhoneRef.current) setPhoneTab('pinned');
    setPhoneView(isPhoneRef.current ? phoneViewForPage(next) : 'chat');
  };
  // plugins-page: the one count behind the sidebar's row, the phone's row and Settings' line. The stored list: no
  // Composio and no tool server is asked.
  const pluginCounts = usePluginCounts(space.id, `${page}:${toolsRefresh}:${settingsClosedCount}`);
  const showPageRef = useRef(showPage);
  showPageRef.current = showPage;
  const isPhoneRef = useRef(isPhone);
  isPhoneRef.current = isPhone;
  // kg1 pocket-gallery: the gallery sheet (from the composer's "+" or the Pocket apps page) and the page's list.
  const [pocketSheet, setPocketSheet] = useState<{ startKit: string | null; fromPage: boolean } | null>(null);
  const [pocketMade, setPocketMade] = useState(0);
  const pocketSettings = usePocketSettings();
  useEffect(() => {
    void loadPocketSettings();
  }, [space.id]);
  // kg5 Pip's home: this space's guide (GET /api/guide). No guide, or removed: no rail "?", perch, "?" or panel.
  const [guide, setGuide] = useState<GuideInfo>(NO_GUIDE);
  const botIdsKey = kwants.map((k) => k.id).join(',');
  useEffect(() => {
    let live = true;
    fetchGuide(space.id).then((g) => live && setGuide(g));
    return () => {
      live = false;
    };
  }, [space.id, botIdsKey]);
  const pipPad = usePipPad(guide);
  const whatsNewLatest = latestWhatsNew();
  // The screen Pip is asked about: a manual screen_id plus its real labels.
  const guideScreen: GuideScreen = (() => {
    if (spaceSettingsTab) return settingsScreen(settingsScope, spaceSettingsTab, appSettingsPage);
    if (page === 'inbox') return { id: 'inbox', path: ['Needs you'] };
    if (page === 'board') return { id: 'board', path: ['Mission board'] };
    if (page === 'jar') return { id: 'jar', path: ['Idea jar'] };
    if (page === 'plugins') return { id: 'plugins', path: [PLUGINS_NAME] };
    // The guide's screen id for Routines stays settings/routines (its manual pages use it).
    if (page === 'routines') return { id: 'settings/routines', path: ['Routines'] };
    if (isChannel) {
      const ch = channels.find((c) => c.id === selectedId);
      return { id: selectedId === space.general_channel_id ? 'chat/general' : 'chat/channel', path: [ch ? `#${ch.name}` : 'Chats'] };
    }
    if (selectedTeamId) return { id: 'chat/team', path: [teams.find((t) => t.id === selectedTeamId)?.name ?? 'Team'] };
    const bot = kwants.find((k) => k.id === selectedId);
    return { id: 'chat/bot', path: [bot?.name ?? 'Chats'] };
  })();
  // Show me: open the step's screen (Settings page or tab, Inbox, Board, Jar).
  const showMeNavigate = (screenId: string) => {
    const t = screenTarget(screenId);
    if (!t) return;
    closeGuidePanel();
    if (t.kind === 'app-settings') openAppSettings(t.page);
    else if (t.kind === 'space-settings') openSpaceSettings(t.tab as SpaceSettingsTab);
    else showPage(t.page);
  };
  const openPipChat = () => {
    const k = kwants.find((x) => x.id === guide.id);
    closeGuidePanel();
    if (spaceSettingsTab) closeSpaceSettings();
    if (page !== 'chat') setPage('chat');
    if (k) handleSelectKwant(k);
    else if (guide.id) openTarget({ channel_id: null, kwant_id: guide.id });
    setPhoneView('chat');
  };
  const removePip = async (): Promise<string | null> => {
    if (!guide.id) return null;
    const err = await botDeleteApi.remove(guide.id, guide.name ?? 'Pip');
    if (err) return err;
    setPipHidden(false);
    await handleKwantDeleted(guide.id);
    setGuide(await fetchGuide(space.id));
    return null;
  };
  // Today's spending stop: Needs you (Inbox › New) with its Continue today, focused.
  const [spendStopSeq, setSpendStopSeq] = useState(0);
  const openSpendStop = () => {
    requestSpendStopFocus();
    setSpendStopSeq((n) => n + 1);
    showPage('inbox', 'new');
  };
  // 0.9.5 monthly budgets: one shared list, re-read on a space switch and every minute (and on a budget notice, below)
  useEffect(() => {
    budgetStore.reset();
    void budgetStore.refresh();
    const t = window.setInterval(() => {
      if (document.visibilityState !== 'hidden') void budgetStore.refresh();
    }, 60_000);
    return () => window.clearInterval(t);
  }, [space.id]);
  // Raise the limit: the bot's settings at Usage, the budget's first field focused
  const raiseBudgetRef = useRef<(kwantId: string) => void>(() => {});
  const raiseBudget = useCallback((kwantId: string) => raiseBudgetRef.current(kwantId), []);
  // Home: the chat list on a phone, the open chat elsewhere, with nothing on top.
  const openHome = () => {
    if (spaceSettingsTab) closeSpaceSettings();
    setPage('chat');
    if (isPhoneRef.current) setPhoneView('list');
  };
  // Dev mode Connect (0.7.3 B1): the one GitHub connect form opens in place, next to the button (a
  // sheet on the phone); the host re-reads this space's Dev mode once the login is added.
  const connectDevGitHub = (anchor?: HTMLElement) => openGitHubConnect({ space: space.id, anchor });
  // Idea jar (0.7): the ready-takes badge, Open on board's mission, the drop toast and the
  // app-wide live region (a take is announced on any screen; the open jar announces its own).
  const ideaJarCount = useIdeaJarBadge(space.id);
  const jarWobble = useJarWobble();
  const [pendingMissionId, setPendingMissionId] = useState<string | null>(null);
  const [pendingWatchReport, setPendingWatchReport] = useState(false);
  const [ideaToast, setIdeaToast] = useState<{ id: string; state: IdeaDropToastState } | null>(null);
  const [jarAnnouncement, setJarAnnouncement] = useState('');
  const [settingsFocusRow, setSettingsFocusRow] = useState<string | null>(null);
  const closeIdeaToast = useCallback(() => setIdeaToast(null), []);
  // Open jar from the toast: land in the jar's own "Drop an idea…" field. The view may still be loading,
  // so look for it for a couple of seconds; give up quietly if focus has moved elsewhere meanwhile.
  const focusJarQuickAdd = useCallback(() => {
    let tries = 0;
    const tick = () => {
      const field = document.querySelector<HTMLElement>('[data-quick-add="hero"] input, [data-quick-add="phone"] input');
      const a = document.activeElement;
      if (a && a !== document.body) return;
      if (field) field.focus();
      else if (++tries < 40) setTimeout(tick, 50);
    };
    requestAnimationFrame(tick);
  }, []);
  const announceJar = (text: string) => {
    // Cleared first so the same words twice are read twice.
    setJarAnnouncement('');
    requestAnimationFrame(() => setJarAnnouncement(text));
  };
  useEffect(
    () =>
      onIdeaUpdated((e) => {
        if (e.status !== 'ready' || e.idea || (e.space_id && e.space_id !== space.id) || pageRef.current === 'jar') return;
        ideasApi.list(space.id).then(
          (l) => {
            const i = l.ideas.find((x) => x.id === e.id);
            if (i?.take) announceJar(takeArrivedText(kwantName(i.kwant_id) ?? null, i.take, i.text));
          },
          () => undefined,
        );
      }),
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [space.id],
  );
  // Mission board: shown in the sidebar only when the server has it switched on.
  const [missionBoard, setMissionBoard] = useState(false);
  // Dev mode (0.7): the open space's state, read by the switch, the hats and the grid.
  useEffect(() => devStore.setCurrent(space.id), [space.id]);
  const devOn = useDevModeOn(space.id);
  // kwant Life (F1): Today shows only while Life is on in this space. Until the S2 switch exists it reads off.
  const lifeOn = useLifeOn(space.id);
  // Dev mode visibility: the "this space has code" suggestion in #general reads the same cached state.
  const devState = useDevMode(space.id);
  useEffect(() => ensureDevState(space.id), [space.id]);
  // Not now: the space it was hidden in, for the one out-of-sight "Hidden." line.
  const [suggestHiddenIn, setSuggestHiddenIn] = useState<string | null>(null);
  // 0.8.0 B3: the space's pre-push cards (Dev mode only): the bot's thread and the Inbox read them.
  const prepush = usePrepushCards(space.id, devOn);
  const { reread: rereadPrepush } = prepush; // stable, so the event stream's effect can hold it
  const prepushWaiting = prepushNeedsYou(prepush.cards, prepush.acted).length;
  const kwantNames = useMemo(() => Object.fromEntries(kwants.map((k) => [k.id, k.name])), [kwants]);
  // proposed-fact-inbox-row: team and space facts a bot proposed wait on the person (Inbox row, badge, tab title).
  const [factProposedSeq, setFactProposedSeq] = useState(0);
  const proposedFacts = useProposedFacts(space.id, factProposedSeq);
  const factsWaiting = proposedFacts.facts.length;
  // M1 (Mira, #1634): each Needs you strip reports how many of its rows wait on the person; the page counts their sum.
  const [prepushRows, setPrepushRows] = useState(0);
  const [spendRows, setSpendRows] = useState(0);
  const [goalRows, setGoalRows] = useState(0);
  const [factRows, setFactRows] = useState(0);
  const [budgetRows, setBudgetRows] = useState(0);
  const [workFilesRows, setWorkFilesRows] = useState(0);
  const [watchdogRows, setWatchdogRows] = useState(0);
  const [endRows, setEndRows] = useState(0);
  // sign-in-ends-soon: a Claude sign-in that will stop bots soon. One item however many end, counted on every page.
  const signInEnds = useSignInEnds(profiles, engines.engines, kwants);
  // a-big-temp-folder-says-so: chats whose working files fill the disk, counted on every page.
  const workFilesWaiting = useWorkFilesWaiting(space.id);
  const stripsWaiting = prepushRows + spendRows + goalRows + factRows + budgetRows + workFilesRows + watchdogRows + endRows;
  // A task to open on the board once it shows (from a lesson on a bot's Memory tab).
  const [pendingTaskId, setPendingTaskId] = useState<string | null>(null);
  // Unseen counts from the Inbox's first load (older servers); the Needs you number no longer reads them.
  const [, setAwayCount] = useState(0);
  // 0.9.0 V1: the Inbox store (GET /api/inbox, or /api/away before the server has it).
  const inboxState = useInbox();
  const reviewItems: InboxItem[] = inboxState.data ? [...inboxState.data.items, ...batchItems(inboxState.data)].filter(isReview) : [];
  // "Needs you" nudges (attention.ts): what waits on the person, the pill, and the "Show nudges" setting.
  const [awayWaiting, setAwayWaiting] = useState(0);
  // needs-you-one-count R1: the one Needs you number (sidebar pill, phone tab, title, app badge), the same as the
  // page's "N waiting on you": counts.needs_you, else the Needs you rows, plus proposed facts. Never counts.badge,
  // which also counts the review backlog. With no Inbox list at all, what /api/away says waits.
  // R1 + M1 (#1634): the page counts every strip's rows (stripsWaiting, 0 while the page is closed), so the one number takes
  // them while they are known and the facts and pushes it can always count otherwise.
  const stripsNeeds = Math.max(factsWaiting + prepushWaiting + workFilesWaiting + (signInEnds.item ? 1 : 0), stripsWaiting);
  const inboxCount = useMemo(() => needsYouTotal(inboxState.data, stripsNeeds, awayWaiting), [inboxState.data, stripsNeeds, awayWaiting]);
  // R2: the New tab counts unread rows only.
  const inboxUnread = useMemo(() => unreadRows(inboxState.data), [inboxState.data]);
  /** What waits on you right now (approvals, questions), for the phone Chats tab's Needs you. */
  const [awayList, setAwayItems] = useState<AwayItem[]>([]);
  /** H5: unseen failed and finished items (ranks 2 and 3), and whether the first fetch has landed. */
  const [awayDone, setAwayDone] = useState<{ failed: AwayItem[]; finished: AwayItem[] } | null>(null);
  // 22i: items the person just resolved from the strip go from the row and the strip at once; an id
  // leaves this set once the server's list no longer has it.
  const [clearedAsks, setClearedAsks] = useState<ReadonlySet<string>>(() => new Set());
  const awayItemsRaw = useMemo(() => (clearedAsks.size ? awayList.filter((i) => !clearedAsks.has(i.id)) : awayList), [awayList, clearedAsks]);
  // Rank-2 failed rows, minus any just cleared (a failed hand-off's "Done, clear it").
  const awayFailed = useMemo(() => (awayDone?.failed ?? []).filter((i) => !clearedAsks.has(i.id)), [awayDone, clearedAsks]);
  useEffect(() => {
    setClearedAsks((prev) => {
      if (!prev.size) return prev;
      const live = new Set([...awayList, ...(awayDone?.failed ?? [])].map((i) => i.id));
      const next = new Set([...prev].filter((id) => live.has(id)));
      return next.size === prev.size ? prev : next;
    });
  }, [awayList, awayDone]);
  /** H5: when the person last opened each bot's chat (a finished item older than that is read). Kept in this browser
   * per space, so a reload doesn't bring back Done items already opened (the component remounts for every space). */
  const [openedAt, setOpenedAt] = useState<Record<string, number>>(() => loadOpenedAt(space.id));
  useEffect(() => saveOpenedAt(space.id, openedAt), [space.id, openedAt]);
  // H4 (#499): each bot's status from the server; null on an older server (today's lines stay).
  const [h4Status, setH4Status] = useState<Record<string, H4Status> | null>(null);
  const h4StatusRef = useRef(h4Status);
  h4StatusRef.current = h4Status;
  // a-message-sent-again-arrives-once: it did arrive and someone took it up, only its answer was lost: the line goes.
  const sendTakenUp = useCallback((clientId: string) => tookUpSend(messages, clientId, turns, h4Status), [messages, turns, h4Status]);
  useLayoutEffect(() => {
    if (sendFails.some((f) => sendTakenUp(f.clientId))) setSendFails((all) => all.filter((f) => !sendTakenUp(f.clientId)));
  }, [sendFails, sendTakenUp]);
  // H3: messages the server held instead of starting a turn (a stuck bot, or one waiting on you).
  const [heldSends, setHeldSends] = useState<HeldSend[]>([]);
  useEffect(() => {
    let live = true;
    setH4Status(null);
    setHeldSends([]);
    h4Api.list(space.id).then((m) => live && setH4Status(m), () => {});
    return () => {
      live = false;
    };
  }, [space.id]);
  // A held line goes once the bot's status no longer lists its message (the turn started).
  useEffect(() => {
    if (!h4Status) return;
    setHeldSends((prev) => {
      const next = prev.filter((h) => stillHeld(h, h4Status[h.kwantId]));
      return next.length === prev.length ? prev : next;
    });
  }, [h4Status]);
  const [pill, setPill] = useState<PillState>(EMPTY_PILL);
  const [nudgesOn, setNudgesOn] = useState(nudgesEnabled);
  const nudgesOnRef = useRef(nudgesOn);
  nudgesOnRef.current = nudgesOn;
  const pageRef = useRef(page);
  pageRef.current = page;
  const arrivalsRef = useRef(createArrivals(awayTitle));
  const offerNudges = (arrivals: Nudge[]) => {
    const view = { openCtx: pageRef.current === 'chat' ? openCtxRef.current : null, onInbox: pageRef.current === 'inbox', hidden: document.hidden, enabled: nudgesOnRef.current };
    const shown = arrivals.filter((n) => shouldPill(n, view));
    if (!shown.length) return;
    setPill((prev) => pillAdd(prev, shown));
    haptic('warning');
  };
  // H5: the chat open now is read; when it closes, the time it was last seen stays.
  const readChat = page === 'chat' && !isChannel && selectedId ? selectedId : null;
  // bot-row-followups: when this chat was last seen before it opened, and when it opened, so the chat can still offer the
  // finished item its row showed (opening counts it as read, so attention drops it to rank 6).
  const openedAtRef = useRef(openedAt);
  openedAtRef.current = openedAt;
  const [chatOpenedFrom, setChatOpenedFrom] = useState<{ kwantId: string; since: number; until: number } | null>(null);
  useEffect(() => {
    if (!readChat) return;
    setChatOpenedFrom({ kwantId: readChat, since: openedAtRef.current[readChat] ?? 0, until: Date.now() });
    setOpenedAt((prev) => ({ ...prev, [readChat]: Date.now() }));
    return () => setOpenedAt((prev) => ({ ...prev, [readChat]: Date.now() }));
  }, [readChat]);
  const awayTimerRef = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  // BR-03: each team's last `down_since` from sandbox_status, so only a flip refetches the away list.
  const downSinceRef = useRef(new Map<string, string | null>());
  const refreshAwayCount = (delay = 0) => {
    clearTimeout(awayTimerRef.current);
    awayTimerRef.current = setTimeout(() => {
      void loadInbox();
      awayApi.get().then((r) => {
        if (!r?.unseen) return; // no counts in it: what shows stays
        setAwayCount(r.unseen.total);
        setAwayWaiting(r.unseen.waiting);
        setAwayItems(r.waiting);
        // Mira D1 (#1846): the held items plus the listed ones, so a routine stopped by the outage reads Stopped once it's back.
        setBrowserWaits([...(r.browser_waiting ?? []), ...r.waiting, ...r.failed, ...r.finished]);
        setAwayDone({ failed: r.failed, finished: r.finished });
        const fresh = arrivalsRef.current.fromAway(r.waiting);
        setPill((prev) => pillPrune(prev, new Set(r.waiting.map((i) => `${i.kind}:${i.id}`))));
        offerNudges(fresh);
        const fromServer = approvalsFromAway(r.waiting);
        const live = liveApprovalIdsRef.current;
        setPendingApprovals((prev) => syncApprovals(prev, fromServer, live));
        for (const a of fromServer) live.delete(a.id);
      }, () => undefined);
    }, delay);
  };
  const applyReactionRef = useRef<((id: string, reaction: Reaction | null) => void) | null>(null);
  // Set each render once the select handlers exist; the SSE handler and notification clicks go through it.
  // Opens a bot's settings on the Skills tab (set once the bots are known).
  const openSkillsRef = useRef<(kwantId: string) => void>(() => undefined);
  // Opens the chat of a bot's newest open question; false when it has none.
  const openQuestionRef = useRef<(kwantId: string) => boolean>(() => false);
  // Opens the chat of a bot's newest open browser step; false when it has none.
  const openHumanStepRef = useRef<(kwantId: string) => boolean>(() => false);
  const openTargetRef = useRef<(t: ChatTarget) => boolean>(() => false);
  // 0.8.1 F6: opens the chat a notification names (thread, channel or team chat, 1:1) at its card.
  const openPlaceRef = useRef<(n: NotifiedChat) => boolean>(() => false);
  // A tier request or a fact dispute is decided on the board's Needs-you list.
  const openBoardForTier = () => showPage('board');
  // routine-run-again: the routine_failed toast's Open routine lands on that routine's row in Routines.
  const openFailedRoutineRef = useRef<(n: NotifyEvent) => Promise<unknown>>(async () => undefined);
  // errors-once IR-18: the strip of the chat on screen already has this failed run's one Run again, so no toast too.
  // A routine that waits didn't fail: that button is about something else, so its notice always shows.
  const stripAsksRef = useRef<AwayItem[]>([]);
  const failedRoutineHere = (n: NotifyEvent) =>
    !isWaitingNotice(n) && openCtxRef.current === (n.channel_id ?? (n.thread_id || n.kwant_id)) && stripOwnsRetry(stripAsksRef.current);
  const showNotification = (n: NotifyEvent) => {
    // Another space's news is the shell's to show, with a way to switch there.
    if (n.space_id && n.space_id !== space.id) return;
    if (n.kind === 'automation_suggested') emitContinuity({ type: 'automation_suggested', data: n });
    if (n.kind === 'fact_proposed') setFactProposedSeq((x) => x + 1);
    // Failed routines and finished or slow delegations show in the app; the OS notification is for a hidden tab.
    // A question or browser step gets the "needs you" pill instead of a toast (approvals get it from the away list too).
    if (!document.hidden && nudgesOnRef.current && (n.kind === 'question_asked' || n.kind === 'human_step')) {
      if (pageRef.current === 'chat' && openCtxRef.current === (n.channel_id ?? (n.thread_id || n.kwant_id))) return;
      if (n.kind === 'human_step') {
        const nudge = arrivalsRef.current.fromHumanStep(n);
        if (nudge) offerNudges([nudge]);
      } else refreshAwayCount(300);
      playSfx('alert');
      return;
    }
    if (!document.hidden && (TOAST_KINDS as string[]).includes(n.kind)) {
      if (n.kind === 'routine_failed' && failedRoutineHere(n)) return;
      if (n.kind !== 'routine_failed' && n.kind !== 'skill_proposed' && n.kind !== 'automation_suggested' && n.kind !== 'tier_proposed' && n.kind !== 'fact_disputed' && n.kind !== 'fact_proposed' && openCtxRef.current === (n.channel_id ?? (n.thread_id || n.kwant_id))) return;
      const action =
        n.kind === 'routine_failed'
          ? failedRoutineToastAction(() => void openFailedRoutineRef.current(n))
          : n.kind === 'skill_proposed'
            ? { label: 'Review', onClick: () => openSkillsRef.current(n.kwant_id) }
            : n.kind === 'automation_suggested'
              ? { label: 'Review', onClick: () => openSpaceSettings('routines') }
              : n.kind === 'tier_proposed'
              ? { label: 'Review', onClick: openBoardForTier }
              : n.kind === 'fact_disputed'
              ? { label: 'Settle', onClick: openBoardForTier }
              : n.kind === 'fact_proposed'
              ? { label: 'Review', onClick: () => showPage('inbox') }
              : n.kind === 'question_asked'
              ? { label: 'Answer', onClick: () => openQuestionRef.current(n.kwant_id) || openPlaceRef.current(n) }
              : n.kind === 'human_step'
                ? { label: 'Open', onClick: () => openHumanStepRef.current(n.kwant_id) || openPlaceRef.current(n) }
                : { label: 'Open', onClick: () => openPlaceRef.current(n) };
      showToast({ tone: noticeTone(n), title: n.title, detail: n.body, action });
      if (n.kind !== 'routine_failed') playSfx('alert');
      return;
    }
    if (!shouldShowOsNotification({ enabled: browserNotifyEnabled(), permission: notificationPermission(), hidden: document.hidden, kind: n.kind })) return;
    showDeviceNotification({ ...n, space_id: n.space_id ?? space.id }, () => openNotifiedRef.current(n)).catch(() => undefined);
  };
  // A tap on a notification: the bot's skill, question or browser step, else its chat. One about no
  // bot opens its place: today's spending stop opens Needs you on it, with Continue today; any other
  // kind (an app update, a loose-end reminder) opens home. 0.8.1 F6: an approval, and anything else
  // about a chat, opens the exact chat it came from (a thread, a channel or team chat, the 1:1) at
  // its card; when that chat is gone, the bot's direct chat.
  const openNotified = (n: Pick<NotifyEvent, 'kind' | 'kwant_id' | 'channel_id' | 'thread_id' | 'card_id' | 'goal_id'>) => {
    const place = placeOfNotification(n);
    if (place === 'spend_stop') openSpendStop();
    else if (place === 'home') openHome();
    else if (openGoalNotice(n, missionBoard, showPage)) {
      // 34d: a goal notice opens the Mission board with the goal's drawer (the bot's chat when the board is off)
    }
    else if (n.kind === 'skill_proposed') openSkillsRef.current(n.kwant_id);
    // A suggested routine is decided in Routines, not in the bot's chat
    else if (n.kind === 'automation_suggested') openSpaceSettings('routines');
    else if (n.kind === 'tier_proposed') openBoardForTier();
    else if (n.kind === 'fact_disputed') openBoardForTier();
    // Confirm is on the Inbox row, so a proposed fact opens the Inbox (a dispute is still settled on the board)
    else if (n.kind === 'fact_proposed') showPage('inbox');
    else if (n.kind === 'human_step' && openHumanStepRef.current(n.kwant_id)) {
      setIsVmPaneOpen(true);
      const step = latestOpenStep(humanStepsRef.current, n.kwant_id);
      // The step's own page, not whichever page the pane showed last
      pickPage(stepPage(step));
      // A CAPTCHA lands straight in the solve view
      if (step?.kind === 'captcha') setSolveRequest((v) => v + 1);
    }
    else if (!(n.kind === 'question_asked' && openQuestionRef.current(n.kwant_id))) openPlaceRef.current(n);
  };
  const openNotifiedRef = useRef(openNotified);
  const openSpendStopRef = useRef(openSpendStop);
  openSpendStopRef.current = openSpendStop;
  const openHomeRef = useRef(openHome);
  openHomeRef.current = openHome;
  openNotifiedRef.current = openNotified;
  // Taps on notifications shown through the service worker (pushes and this page's own) arrive
  // here; another space's are the shell's.
  useEffect(() => {
    const sw = 'serviceWorker' in navigator ? navigator.serviceWorker : null;
    if (!sw) return;
    const onMessage = (e: MessageEvent) => {
      const m = e.data;
      if (!isNotificationOpen(m)) return;
      // About no bot: the spending stop (server-wide) opens Needs you; other kinds open home.
      const place = placeOfNotification(m);
      if (place === 'spend_stop') return openSpendStopRef.current();
      if (m.space_id && m.space_id !== space.id) return;
      if (place === 'home') return openHomeRef.current();
      // 0.8.1 F6: a tap about a channel or team chat alone (no bot) opens it too
      openNotifiedRef.current({
        kind: m.kind as NotifyKind,
        kwant_id: m.kwant_id ?? '',
        channel_id: m.channel_id,
        thread_id: m.thread_id ?? null,
        card_id: m.card_id ?? null,
        goal_id: m.goal_id ?? null,
      });
    };
    sw.addEventListener('message', onMessage);
    return () => sw.removeEventListener('message', onMessage);
  }, [space.id]);
  // The Mission board shows once the server says it is on (the default); Settings tells us when it changes.
  useEffect(() => {
    let live = true;
    fetch('/api/settings')
      .then((r) => (r.ok ? r.json() : null))
      .then((d) => {
        const on = parseMissionBoardSetting(d);
        if (!live) return;
        if (on !== null) setMissionBoard(on);
        dropGoalIfNoBoard(on);
      })
      .catch(() => {
        if (live) dropGoalIfNoBoard(null);
      });
    const onSetting = (e: Event) => setMissionBoard(Boolean((e as CustomEvent<boolean>).detail));
    window.addEventListener(MISSION_BOARD_SETTING_EVENT, onSetting);
    return () => {
      live = false;
      window.removeEventListener(MISSION_BOARD_SETTING_EVENT, onSetting);
    };
  }, []);
  const showNotificationRef = useRef(showNotification);
  showNotificationRef.current = showNotification;
  const refreshProfiles = useCallback(() => {
    profilesApi.list().then(setProfiles, () => undefined);
  }, []);
  // Bots, teams and the space's counts again after a bot was hired, made, undone or deleted elsewhere, so the sidebar
  // matches the server without a reload. Bursts of events share one load; a late reply never
  // overwrites a newer one.
  const moveServers = useMoveServers(!!space.moved);
  const onSpacesChangedRef = useRef(onSpacesChanged);
  onSpacesChangedRef.current = onSpacesChanged;
  const rosterTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);
  const rosterSeqRef = useRef(0);
  const refreshRoster = useCallback(() => {
    if (rosterTimerRef.current) clearTimeout(rosterTimerRef.current);
    rosterTimerRef.current = setTimeout(async () => {
      rosterTimerRef.current = null;
      const seq = ++rosterSeqRef.current;
      try {
        const [kRes, tRes] = await Promise.all([
          fetch('/api/kwants').then((r) => (r.ok ? r.json() : Promise.reject(new Error(`HTTP ${r.status}`)))),
          fetch('/api/teams').then((r) => (r.ok ? r.json() : null)).catch(() => null),
        ]);
        if (seq !== rosterSeqRef.current || !Array.isArray(kRes)) return;
        // #1814: the open bot's chat lost its bot while no event reached this tab (asleep, reconnecting).
        const openBot = !isChannelRef.current ? kwantsRef.current.find((k) => k.id === selectedIdRef.current) : undefined;
        if (openBot && !kRes.some((k: Kwant) => k.id === openBot.id)) {
          setRemovedBots((prev) => ({ ...prev, [openBot.id]: openBot.name }));
        }
        kwantsLandedRef.current++;
        setKwants(kRes);
        setRosterFresh(true);
        setKwantsFailed(false);
        // The space header counts bots too.
        onSpacesChangedRef.current();
        if (Array.isArray(tRes)) {
          teamsLandedRef.current++;
          setTeams(normalizeTeams<Team>(tRes));
          setTeamsFailed(false);
        }
      } catch {
        // The next change or a reload tries again; the list on screen stays as it was.
      }
    }, 150);
  }, []);
  useEffect(() => () => {
    if (rosterTimerRef.current) clearTimeout(rosterTimerRef.current);
  }, []);
  // #1473: a channel or space a bot made, changed or undid shows in the sidebar and switcher without a reload.
  const applyFreshChannelsRef = useRef<(fresh: Channel[]) => void>(() => undefined);
  const liveListsRef = useRef<{ channels: Reloader; spaces: Reloader } | null>(null);
  if (!liveListsRef.current) {
    liveListsRef.current = {
      channels: debouncedReload(fetchChannelList, (fresh) => applyFreshChannelsRef.current(fresh)),
      spaces: debouncedReload(async () => undefined, () => onSpacesChangedRef.current()),
    };
  }
  useEffect(() => () => {
    liveListsRef.current?.channels.cancel();
    liveListsRef.current?.spaces.cancel();
  }, []);
  // "Turn approvals back on" from a password screen: the markers and space header catch up.
  useEffect(() => {
    window.addEventListener(APPROVALS_CHANGED_EVENT, refreshRoster);
    return () => window.removeEventListener(APPROVALS_CHANGED_EVENT, refreshRoster);
  }, [refreshRoster]);
  const markLive = (ctx: string | null | undefined, speaker?: string) => {
    if (!ctx) return;
    const name = speaker ?? liveRef.current[ctx] ?? '';
    if (liveRef.current[ctx] === name) return;
    liveRef.current = { ...liveRef.current, [ctx]: name };
    setLive(liveRef.current);
  };
  const clearLive = (ctx: string | null | undefined) => {
    if (ctx) {
      delete streamsRef.current[ctx];
      delete liveKwantRef.current[ctx];
    }
    if (ctx && ctx in liveRef.current) {
      const next = { ...liveRef.current };
      delete next[ctx];
      liveRef.current = next;
      // 22r: the working line goes in this commit, before its words are cleared below. The streamed text is an
      // outside store that repaints at once; cleared first, the line showed blank until React's next render.
      flushSync(() => setLive(next));
    }
    if (ctx === openCtxRef.current) {
      streamStore.show({ text: '', thinking: '' });
    }
  };
  const kwantName = (id: unknown) => (typeof id === 'string' ? kwantsRef.current.find((k) => k.id === id)?.name : undefined);
  // 0.8.1 F4: which bot runs in each live chat, so a name that wasn't known yet can be filled in. A page
  // opened mid-turn reads the running turns before the bot list arrives; without this the strip kept the
  // chat's own title ("@QATeam is getting started") for the whole turn.
  const liveKwantRef = useRef<Record<string, string>>({});
  const markLiveKwant = (ctx: string | null | undefined, kwantId: unknown) => {
    if (ctx && typeof kwantId === 'string' && kwantId) liveKwantRef.current[ctx] = kwantId;
    markLive(ctx, kwantName(kwantId));
  };
  // Once the bot list arrives (or changes), name the live chats still waiting for one.
  useEffect(() => {
    for (const [ctx, name] of namesToFill(liveRef.current, liveKwantRef.current, kwantName)) markLive(ctx, name);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [kwants]);

  const chatLoadsRef = useRef(new ChatLoads());
  // 33k long-chat-loads-earlier: chats whose first message is loaded (nothing earlier left), and the chat
  // loading its earlier page right now.
  const [chatStart, setChatStart] = useState<Record<string, boolean>>({});
  const [olderLoading, setOlderLoading] = useState<string | null>(null);
  const olderLoadingRef = useRef<string | null>(null);
  const markStart = (ctx: string, start: boolean) => setChatStart((prev) => (!!prev[ctx] === start ? prev : { ...prev, [ctx]: start }));
  /** The latest page merged into the cache (earlier pages kept, each id once); says whether the chat is at its start. */
  const keepEarlier = (ctx: string, latest: ChatMessage[]): ChatMessage[] => {
    const merged = mergeLatest(messagesCacheRef.current[ctx], latest);
    messagesCacheRef.current[ctx] = merged;
    // Merged means the earlier pages stayed, and so did whether they reach the start.
    if (merged === latest) markStart(ctx, reachedStart(latest));
    return merged;
  };
  /** 33k: loads the page before the chat's first message and puts it in front. True when messages came in front of it. */
  const loadOlder = async (ctx: string | null | undefined): Promise<boolean> => {
    const first = ctx ? messagesCacheRef.current[ctx]?.[0] : undefined;
    if (!ctx || !first || olderLoadingRef.current) return false;
    olderLoadingRef.current = ctx;
    setOlderLoading(ctx);
    try {
      const base = knownThreadsRef.current.has(ctx) ? `/api/threads/${encodeURIComponent(ctx)}` : `/api/channels/${encodeURIComponent(ctx)}`;
      const res = await fetch(`${base}/messages?before=${encodeURIComponent(first.id)}&limit=${PAGE}`);
      if (!res.ok) throw new Error(`HTTP ${res.status}`);
      const older: ChatMessage[] = await res.json();
      // The list was replaced meanwhile (a new latest page with a gap): this page no longer joins it.
      if (messagesCacheRef.current[ctx]?.[0]?.id !== first.id) return false;
      const next = prependOlder(messagesCacheRef.current[ctx], older);
      messagesCacheRef.current[ctx] = next;
      markStart(ctx, reachedStart(older));
      if (openCtxRef.current !== ctx) return false;
      setMessages(next);
      return next[0]?.id !== first.id;
    } catch {
      if (openCtxRef.current === ctx) pushToast('Couldn’t load earlier messages.', undefined, 'bad', 'load-earlier');
      return false;
    } finally {
      olderLoadingRef.current = null;
      setOlderLoading(null);
    }
  };
  /** Loads a chat's latest messages into the cache, and on screen if it's open. */
  const refreshContext = (ctx: string | null | undefined): Promise<void> => {
    if (!ctx) return Promise.resolve();
    // Resolves once the newest load of this chat has landed (22r), so a settle after it never ends the turn on an older list.
    return chatLoadsRef.current.run(ctx, async (isLatest, keepLive) => {
      try {
        let data: ChatMessage[];
        if (knownThreadsRef.current.has(ctx)) {
          data = await threadsApi.messages<ChatMessage>(ctx);
        } else {
          const res = await fetch(`/api/channels/${encodeURIComponent(ctx)}/messages`);
          if (!res.ok) throw new Error(`HTTP ${res.status}`);
          data = await res.json();
        }
        // A newer load of this chat started meanwhile: it has the newer messages
        if (!isLatest()) return;
        // 33k: keep the earlier pages already loaded in front of the latest page (and judge the chat's start on the
        // page itself, before anything live is added).
        data = keepEarlier(ctx, data);
        // 33c: plus what came live after this load started and isn't in it (the lead's hand-off card)
        data = keepLive(data);
        messagesCacheRef.current[ctx] = data;
        if (openCtxRef.current === ctx) {
          // 22r: on screen now, so a settle after this load (which clears the streamed words) never paints before the saved reply.
          flushSync(() => {
            setMessages(data);
            setMessagesError(null);
          });
        }
      } catch {
        if (openCtxRef.current === ctx && isLatest()) setMessagesError('Could not load this chat.');
      }
    });
  };

  const rememberThreads = (list: Thread[]) => list.forEach((t) => knownThreadsRef.current.add(t.id));

  const loadThreads = async (kwantId: string, includeArchived = false) => {
    if (!kwantId || threadsLoadingRef.current.has(kwantId)) return;
    threadsLoadingRef.current.add(kwantId);
    setThreadErrors((prev) => ({ ...prev, [kwantId]: null }));
    try {
      const list = await threadsApi.list(kwantId, includeArchived);
      rememberThreads(list);
      setThreadsByKwant((prev) => ({ ...prev, [kwantId]: list }));
      setDelegations((prev) => {
        const next = { ...prev };
        for (const t of list) if (t.delegation) next[t.delegation.id] = t.delegation;
        return next;
      });
    } catch (err) {
      setThreadErrors((prev) => ({ ...prev, [kwantId]: err instanceof Error ? err.message : 'Failed' }));
    } finally {
      threadsLoadingRef.current.delete(kwantId);
    }
  };

  /** Running turns after a (re)connect; chats whose reply ended meanwhile stop spinning. */
  const hydrateFromServer = async (fresh = false) => {
    skillsApi.list({ status: 'pending' }).then(setPendingSkills, () => undefined);
    // What each bot holds: a message held while live updates were away was taken up too.
    h4Api.list(space.id).then((m) => m && setH4Status(m), () => undefined);
    refreshAwayCount();
    // The pre-push cards too: a push checked while live updates were away would keep its old card.
    rereadPrepush();
    awayApi.approvals('allowed_once').then((rows) => setSettledApprovals((prev) => addSettled(prev, settledFromRecords(rows))), () => undefined);
    // 22d: a customer's call nobody allowed, as a quiet line in that customer's chat.
    awayApi.approvals('refused').then((rows) => setSettledApprovals((prev) => addSettled(prev, refusedFromRecords(rows))), () => undefined);
    questionsApi.listOpen().then((list) => {
      // Closed ones seen live stay; open ones come from the server.
      setQuestions((prev) => {
        const next = hydrateQuestions(list);
        for (const q of Object.values(prev)) if (q.status !== 'open' && !next[q.id]) next[q.id] = q;
        return next;
      });
    }, () => undefined);
    suggestionsApi.list().then((list) => setSuggestions((prev) => list.reduce(applySuggestion, prev)), () => undefined);
    humanStepsApi.listOpen().then((list) => {
      setHumanSteps((prev) => {
        const next: Record<string, HumanStep> = {};
        for (const st of list) next[st.id] = st;
        for (const st of Object.values(prev)) if (st.status !== 'open' && !next[st.id]) next[st.id] = st;
        return next;
      });
    }, () => undefined);
    try {
      await rereadTurns(fresh);
    } catch {
      if (!fresh) clearAllTurns();
    }
    setTurnsHydrated((n) => n + 1);
  };

  /** Bumped by every live turn event, so a re-read that a newer event overtook is dropped. */
  const turnEventsRef = useRef(0);
  /**
   * The running turns from the server; chats no longer listed stop showing a reply. On every connect,
   * and (stuck-getting-started, 0.9.51) when the window comes back and after Stop: a `turn_ended` the
   * app missed left a chat "getting started" for hours. `fresh`: dropped when a live turn event came
   * in while it loaded (that event is newer than the list).
   */
  const rereadTurns = async (fresh = false) => {
    const seen = turnEventsRef.current;
    const { turns: list } = await threadsApi.turns();
    if (fresh && turnEventsRef.current !== seen) return;
    const map = hydrateTurns(list);
    seedTurnUsage(list);
    setDeciding(hydrateDeciding(list));
    for (const t of Object.values(map)) if (t.thread_id) knownThreadsRef.current.add(t.thread_id);
    turnsRef.current = map;
    setTurns(map);
    resetTurns(Object.values(map).filter((t) => t.state === 'running'));
    // A page opened (or back) mid-turn: what each running bot is doing now, not "getting started".
    let seeded = activityRef.current;
    for (const t of Object.values(map)) {
      const next = t.state === 'running' ? seedActivity(seeded[t.turn_id], t.turn_id, t.activity) : null;
      if (next) seeded = { ...seeded, [t.turn_id]: { ...next, ctx: t.context_id } };
    }
    if (seeded !== activityRef.current) setActivityMap(seeded);
    for (const ctx of unlistedLive(liveRef.current, map)) {
      if (!discussionInProgressRef.current) clearLive(ctx);
    }
    // The strip names the bot that is replying: queued turns first, so a running one in the same chat wins.
    for (const t of liveNamingOrder(Object.values(map))) markLiveKwant(t.context_id, t.kwant_id);
    // Titles for the "working on" badges
    for (const t of Object.values(map)) {
      if (t.thread_id && !threadsByKwantRef.current[t.kwant_id]) loadThreads(t.kwant_id);
    }
  };
  const rereadTurnsRef = useRef(rereadTurns);
  rereadTurnsRef.current = rereadTurns;
  // Back to the window (focus, or the tab shown again): what runs now, at most every few seconds.
  useEffect(() => {
    let last = 0;
    const onBack = () => {
      const now = Date.now();
      if (!rereadDue(last, now, document.visibilityState === 'hidden')) return;
      last = now;
      rereadTurnsRef.current(true).catch(() => undefined);
      // #1814: a bot deleted in another tab while this one slept.
      refreshRoster();
      // D2: and a team deleted elsewhere: its chat is archived now.
      liveListsRef.current?.channels.schedule();
    };
    window.addEventListener('focus', onBack);
    document.addEventListener('visibilitychange', onBack);
    return () => {
      window.removeEventListener('focus', onBack);
      document.removeEventListener('visibilitychange', onBack);
    };
  }, []);

  const [isNewAgentOpen, setIsNewAgentOpen] = useState(false);
  useSettingsCover(!!spaceSettingsTab || isNewAgentOpen, contentRef);
  // Team that a newly created bot should join (set by a team's "Add member")
  const [newAgentTeam, setNewAgentTeam] = useState<Team | null>(null);
  const [isNewTeamOpen, setIsNewTeamOpen] = useState(false);
  const [isNewChannelOpen, setIsNewChannelOpen] = useState(false);
  // #1805 / D2: the channel home's "Add a bot" opens the same picker for that channel's bots
  const [editingChannel, setEditingChannel] = useState<Channel | null>(null);
  const [editingTeam, setEditingTeam] = useState<Team | null>(null);
  const [editingTeamFocusWs, setEditingTeamFocusWs] = useState<boolean | 'folder'>(false);
  useEffect(() => {
    if (!editingTeam) setEditingTeamFocusWs(false);
  }, [editingTeam]);
  const [editingKwant, setEditingKwant] = useState<Kwant | null>(null);
  const [deletingKwant, setDeletingKwant] = useState<Kwant | null>(null);
  const [editingTab, setEditingTab] = useState<EditTab>('profile');
  // search-notes-and-files: the Memory note a search row opened (cleared when the bot's settings close).
  const [focusNoteId, setFocusNoteId] = useState<string | null>(null);
  // Skills waiting for review, for the counts on the bot's header and Skills tab.
  const [pendingSkills, setPendingSkills] = useState<Skill[]>([]);
  // Bots' questions by id: open ones from the server, plus every question_updated since.
  const [questions, setQuestions] = useState<Record<string, Question>>({});
  const questionsRef = useRef(questions);
  questionsRef.current = questions;
  // Steps bots asked the person to do in the browser: open ones from the server, plus every human_step_updated.
  const [humanSteps, setHumanSteps] = useState<Record<string, HumanStep>>({});
  const humanStepsRef = useRef(humanSteps);
  // 0.9.55 (#1262): a Needs-you item for a Tools step says "Tools" like its card, from the step's own record when the item lacks the marker.
  const awayItems = useMemo(() => withToolsFix(awayItemsRaw, humanSteps), [awayItemsRaw, humanSteps]);
  humanStepsRef.current = humanSteps;
  // Bots' tool suggestions by id (from the list and mcp_suggestion_updated), and installed
  // servers that still need the person to sign in.
  const [suggestions, setSuggestions] = useState<Record<string, Suggestion>>({});
  const [needsSignIn, setNeedsSignIn] = useState<Record<string, boolean>>({});
  // 34i: installed servers' real state from the connections list. `needsSignIn` (from Install or a card
  // sign-in) is only the optimistic value until a list fetched after it answers.
  const [serverStates, setServerStates] = useState<ServerStates | null>(null);
  const serverSeqRef = useRef(0);
  // When this window first heard that a server is installed (its sequence number).
  const heardInstalledRef = useRef(new Map<string, number>());
  // Taken during render so the card never compares a new local value with an older sequence number.
  // eslint-disable-next-line react-hooks/exhaustive-deps
  const needsSignInSeq = useMemo(() => ++serverSeqRef.current, [needsSignIn]);
  // Cards for changes bots made (bot_action_updated) and hire proposals (hire_updated), by id.
  const [botActions, setBotActions] = useState<Record<string, BotActionMeta>>({});
  // kg6a: plan cards by plan id, from each step's bot_action_updated (`action.plan`) and the plan routes' replies.
  const [botPlans, setBotPlans] = useState<Record<string, BotPlanMeta>>({});
  const [hires, setHires] = useState<Record<string, HireMeta>>({});
  // Laya's "Who should answer this?" cards, by route_choice_id (route_choice_updated).
  const [routeChoices, setRouteChoices] = useState<Record<string, RouteChoiceMeta>>({});

  // Virtual Machine & Live Browser state
  // A `/live` address (W2) opens the chat with its browser showing, cold opens included, once the
  // running turns are in and the chat's browser is active. Otherwise (an unknown, malformed or idle
  // link) it shows the plain "this bot isn't browsing now" page (W-L4).
  const [isVmPaneOpen, setIsVmPaneOpen] = useState(false);
  // 0.9.8 browser panel (design browser-panel/design.md D): who opened it, and whether the person used it.
  // Only a panel a bot opened closes itself, after that bot's turn, and never while the person uses it.
  const [paneOpenedBy, setPaneOpenedBy] = useState<PaneOpener | null>(null);
  const [paneTouched, setPaneTouched] = useState(false);
  const [paneUsage, setPaneUsage] = useState({ control: false, pointPending: false });

  // new-look-layers 1b (direction.md "1024 px and 390 px behaviour"): from 768 to 1023 the sidebar is folded; from
  // 1024 to 1279 opening the Panel in a chat folds it (the Hide sidebar state), so the Panel sits beside main and never
  // over it. While folded, Show sidebar (the header's first button) opens it as a drawer over main. Picking a row, Esc
  // or a click outside closes the drawer; unfolding (closing the Panel) closes it and the sidebar docks again.
  const shellBand = useShellBand();
  const bandFolded = shellBand === 'narrow' || (shellBand === 'mid' && isVmPaneOpen && page === 'chat');
  // new-look-layers 3: the sidebar header's Hide sidebar folds it at any width too, remembered on this device.
  // Show sidebar then docks it again where the width allows it, and opens the drawer where it doesn't.
  const [sideHidden, setSideHidden] = useState(() => {
    try {
      return localStorage.getItem('kwant:sidebar-hidden') === '1';
    } catch {
      return false;
    }
  });
  const saveSideHidden = (v: boolean) => {
    setSideHidden(v);
    try {
      if (v) localStorage.setItem('kwant:sidebar-hidden', '1');
      else localStorage.removeItem('kwant:sidebar-hidden');
    } catch {
      /* private mode: this session only */
    }
  };
  const sideFolded = !isPhone && (bandFolded || sideHidden);
  const [sideDrawer, setSideDrawer] = useState(false);
  const sideToggleRef = useRef<HTMLButtonElement>(null);
  const focusSideToggle = useFocusAfterRender();
  const sideDrawerId = 'kw-side-drawer';
  useEffect(() => {
    if (!sideFolded) setSideDrawer(false);
  }, [sideFolded]);
  useEffect(() => {
    setSideDrawer(false);
  }, [selectedId, page]);
  useEffect(() => {
    if (!sideDrawer) return;
    const drawerEl = () => document.getElementById(sideDrawerId);
    // Focus moves to the drawer's search field on open, and back to Show sidebar on close (Esc).
    const el = drawerEl();
    (el?.querySelector<HTMLElement>('[data-search-row]') ?? el?.querySelector<HTMLElement>('button, a[href], input'))?.focus();
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== 'Escape' || e.defaultPrevented) return;
      const d = drawerEl();
      // A menu or dialog of its own has Esc first
      if (document.querySelector('[aria-modal="true"]') || d?.querySelector('[role="menu"], [role="listbox"], [aria-expanded="true"][aria-haspopup]')) return;
      e.preventDefault();
      e.stopPropagation();
      setSideDrawer(false);
      sideToggleRef.current?.focus();
    };
    const onDown = (e: PointerEvent) => {
      const t = e.target as Node | null;
      if (!t || drawerEl()?.contains(t) || sideToggleRef.current?.contains(t)) return;
      // A menu the drawer opened (portalled) is still the drawer's
      if ((t as HTMLElement).closest?.('[role="menu"], [role="dialog"], [aria-modal="true"]')) return;
      setSideDrawer(false);
    };
    document.addEventListener('keydown', onKey, true);
    document.addEventListener('pointerdown', onDown, true);
    return () => {
      document.removeEventListener('keydown', onKey, true);
      document.removeEventListener('pointerdown', onDown, true);
    };
  }, [sideDrawer]);
  const sideToggle = sideFolded ? (
    <button
      ref={sideToggleRef}
      type="button"
      data-show-sidebar=""
      aria-label="Show sidebar"
      title="Show sidebar"
      aria-expanded={sideDrawer}
      aria-controls={sideDrawer ? sideDrawerId : undefined}
      onClick={() => (sideHidden && !bandFolded ? saveSideHidden(false) : setSideDrawer((v) => !v))}
      className="shrink-0 w-8 h-8 inline-flex items-center justify-center rounded-lg text-zinc-400 hover:text-zinc-100 hover:bg-ink/[0.06] aria-expanded:text-zinc-100 aria-expanded:bg-ink/[0.06] transition-colors motion-reduce:transition-none focus-visible:outline focus-visible:outline-2 focus-visible:outline-sky-400"
    >
      <PanelLeft size={16} aria-hidden="true" />
    </button>
  ) : null;
  /** new-look-layers 3: Hide sidebar. The drawer closes and focus goes back to Show sidebar; docked, it folds. */
  const hideSidebar = () => {
    if (sideDrawer) {
      setSideDrawer(false);
      sideToggleRef.current?.focus();
      return;
    }
    saveSideHidden(true);
    // Show sidebar appears in the header once the fold renders; focus follows so the keyboard isn't left on <body>.
    focusSideToggle(() => sideToggleRef.current);
  };
  const [paneClosing, setPaneClosing] = useState(false);
  const markPaneTouched = useCallback(() => setPaneTouched(true), []);
  // Set by autoOpenPane just before it opens the panel; the open effect below reads it to mark `bot`
  const autoOpeningRef = useRef<string | null>(null);
  const isVmPaneOpenRef = useRef(false);
  isVmPaneOpenRef.current = isVmPaneOpen;
  /** A browser event opens the panel: on desktop, when it's closed. Never on a phone (the live chip is the way in). */
  const autoOpenPane = (owner: string) => {
    const narrow = typeof window !== 'undefined' && !!window.matchMedia?.(PHONE_PANE_QUERY).matches;
    if (!shouldAutoOpen({ open: isVmPaneOpenRef.current, narrow })) return;
    autoOpeningRef.current = owner;
    isVmPaneOpenRef.current = true;
    setIsVmPaneOpen(true);
  };
  const wasPaneOpen = useRef(false);
  useEffect(() => {
    if (isVmPaneOpen && !wasPaneOpen.current) {
      // Every open but a browser event's is the person's: the chip, the Bot browser button, a step, a link
      const bot = autoOpeningRef.current;
      setPaneOpenedBy(bot ? { by: 'bot', owner: bot } : { by: 'person', owner: activeSandboxIdRef.current || 'default' });
      setPaneTouched(false);
      setPaneUsage({ control: false, pointPending: false });
    }
    if (!isVmPaneOpen) {
      setPaneOpenedBy(null);
      setPaneClosing(false);
    }
    autoOpeningRef.current = null;
    wasPaneOpen.current = isVmPaneOpen;
  }, [isVmPaneOpen]);
  const [liveGate, setLiveGate] = useState<null | 'pending' | 'miss'>(() => (initialTarget?.live ? 'pending' : null));
  // W1: chats whose browser is active right now, from the browser events every stream gets
  const [browsing, setBrowsing] = useState<BrowsingMap>({});
  // Bumped each time the running turns come in from the server (first connect and every reconnect)
  const [turnsHydrated, setTurnsHydrated] = useState(0);
  const [browsingSeeded, setBrowsingSeeded] = useState(0);
  const [solveRequest, setSolveRequest] = useState(0);
  // 0.9.3: a card's Sign in / Solve (or a step notification) asks the pane to show that step's own page
  const [pagePick, setPagePick] = useState<{ page: string; n: number } | null>(null);
  const pickPage = (page: string | null | undefined) => {
    if (page) setPagePick((p) => ({ page, n: (p?.n ?? 0) + 1 }));
  };
  const [activeUrl, setActiveUrl] = useState('');
  const [pageTitle, setPageTitle] = useState('');
  const [screenshotBase64, setScreenshotBase64] = useState<string | null>(null);
  const [isVmRunning, setIsVmRunning] = useState(true);
  const [browserError, setBrowserError] = useState<string | null>(null);
  const [terminalLogs, setTerminalLogs] = useState<Array<{ command: string; output: string; timestamp?: string }>>([]);

  // Load initial Kwants, Channels, and Teams. A 500 or a non-list answer is a failure, retried with backoff
  // (firstLoad.ts): it never becomes the list, and teams that still can't load say so in the Bots section.
  useEffect(() => {
    let live = true;
    const alive = () => live;
    // The chat the first load opened, when it's a channel: its team is picked once teams are in.
    let initialChannel: Channel | null = null;
    async function loadInitialData() {
      const teamsAt = teamsLandedRef.current;
      const kwantsAt = kwantsLandedRef.current;
      const teamsP = fetchListRetrying('/api/teams', alive);
      try {
        const [kList, cList] = await Promise.all([fetchListRetrying('/api/kwants', alive), fetchListRetrying('/api/channels', alive)]);
        if (!live) return;
        const kRes = (kList ?? []) as Kwant[];
        const firstChannels = normalizeChannels<Channel>(cList ?? []);
        // Still failing after the retries: the lists stay empty (the next roster event or a reload fills them).
        // A bot list a roster event loaded meanwhile is newer than either answer, so it stays as it is.
        if (kwantsLandedRef.current === kwantsAt) {
          if (kList) {
            kwantsLandedRef.current++;
            setKwants(kRes);
            setRosterFresh(true);
          } else setKwantsFailed(true);
        }
        if (cList) setChannels(firstChannels);
        // The chat asked for (a link, a reload, a notification, the last one open here) if it still exists.
        const first = pickInitialChat(initialTarget, kRes, firstChannels as Channel[], space.general_channel_id);
        if (first?.kind === 'bot') {
          setSelectedId(first.bot.id);
          selectedIdRef.current = first.bot.id;
          setIsChannel(false);
          isChannelRef.current = false;
          setSelectedTeamId(null);
          // 0.8.1 F6: a notification about one of the bot's conversations opens that one
          if (initialTarget?.threadId && initialTarget.botId === first.bot.id) openThreadChecked(first.bot.id, initialTarget.threadId);
        } else if (first?.kind === 'channel') {
          const init = first.channel;
          setSelectedId(init.id);
          selectedIdRef.current = init.id;
          setIsChannel(true);
          isChannelRef.current = true;
          setSelectedTeamId(null);
          initialChannel = init;
        }
        // 0.8.1 F6: and shows the approval's card it names, when that chat opened
        const landed = first?.kind === 'bot' ? initialTarget?.botId === first.bot.id : first?.kind === 'channel' && initialTarget?.channelId === first.channel.id;
        if (landed && initialTarget?.cardId) setHighlightMessageId(initialTarget.cardId);
      } catch (err) {
        console.error('Failed to load initial data:', err);
      } finally {
        if (live) setLoaded(true);
      }
      const tList = await teamsP;
      if (!live || teamsLandedRef.current !== teamsAt) return;
      if (!tList) {
        setTeamsFailed(true);
        return;
      }
      const normalizedTeams: Team[] = normalizeTeams<Team>(tList);
      teamsLandedRef.current++;
      setTeams(normalizedTeams);
      setTeamsFailed(false);
      const ch = initialChannel;
      if (ch && selectedIdRef.current === ch.id) {
        const matchedTeam = teamOfChannel(normalizedTeams, ch);
        setSelectedTeamId(matchedTeam ? matchedTeam.id : null);
      }
    }
    loadInitialData();
    refreshProfiles();
    return () => {
      live = false;
    };
  }, [refreshProfiles]);

  // "Couldn't load teams. Retry" in the Bots section: one more round of tries.
  const [teamsRetrying, setTeamsRetrying] = useState(false);
  const retryTeams = useCallback(async () => {
    setTeamsRetrying(true);
    const at = teamsLandedRef.current;
    const tList = await fetchListRetrying('/api/teams');
    setTeamsRetrying(false);
    if (!tList || teamsLandedRef.current !== at) return;
    teamsLandedRef.current++;
    setTeams(normalizeTeams<Team>(tList));
    setTeamsFailed(false);
  }, []);

  // "Couldn't load bots. Retry" in the Bots section: the same, for the bot list.
  const [kwantsRetrying, setKwantsRetrying] = useState(false);
  const retryKwants = useCallback(async () => {
    setKwantsRetrying(true);
    const at = kwantsLandedRef.current;
    const kList = await fetchListRetrying('/api/kwants');
    setKwantsRetrying(false);
    if (!kList || kwantsLandedRef.current !== at) return;
    kwantsLandedRef.current++;
    setKwants(kList as Kwant[]);
    setRosterFresh(true);
    setKwantsFailed(false);
  }, []);

  // The open chat (channel, direct chat or thread): show what's cached, then load the latest.
  useEffect(() => {
    setHistoryWindow((w) => (w && w.ctx !== openCtx ? null : w));
    if (!openCtx) return;
    const b = streamsRef.current[openCtx];
    streamStore.show({ text: b?.text ?? '', thinking: b?.thinking ?? '' });
    setMessages(messagesCacheRef.current[openCtx] || []);
    setMessagesError(null);
    refreshContext(openCtx).then(() => {
      if (openCtxRef.current !== openCtx) return;
      setMessagesLoadedFor(openCtx);
      const data = messagesCacheRef.current[openCtx] || [];
      setTokensUsed(data.reduce((acc, m) => acc + (m.tokens_used || 0), 0));
    });
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [openCtx]);

  // A bot's conversations load when its chat opens; SSE keeps them current from then on.
  useEffect(() => {
    if (!selectedId || isChannel || threadsByKwantRef.current[selectedId] !== undefined) return;
    loadThreads(selectedId);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [selectedId, isChannel]);

  // Delegation notes need the live record for their status; fetch each unknown one once.
  useEffect(() => {
    for (const m of messages) {
      const meta = parseDelegationMeta(m.meta);
      if (!meta || delegationsRef.current[meta.delegation_id] || delegationsFetchedRef.current.has(meta.delegation_id)) continue;
      delegationsFetchedRef.current.add(meta.delegation_id);
      knownThreadsRef.current.add(meta.thread_id);
      threadsApi.delegation(meta.delegation_id).then(
        (d) => setDelegations((prev) => (prev[d.id] ? prev : { ...prev, [d.id]: d })),
        () => undefined,
      );
    }
  }, [messages]);

  /** After a stream drop: refetch hand-offs still open here (and failed first fetches), whose cards may
   *  have missed their running/finished event. A live update that lands first is kept. */
  const refreshOpenDelegations = () => {
    for (const id of delegationsToRefresh(delegationsRef.current, delegationsFetchedRef.current)) {
      const sent = ++delegationSeqRef.current.n;
      threadsApi.delegation(id).then(
        (d) => {
          if (isStaleDelegationFetch(delegationSeqRef.current.live, d.id, sent)) return;
          setDelegations((prev) => ({ ...prev, [d.id]: d }));
          setThreadsByKwant((prev) => {
            const next = applyDelegation(prev[d.specialist_kwant_id], d);
            return next === prev[d.specialist_kwant_id] ? prev : { ...prev, [d.specialist_kwant_id]: next };
          });
        },
        () => undefined,
      );
    }
  };

  const withoutLiveRef = useRef<WithoutLive | null>(null);
  const sendingRef = useRef(0);
  // Connect to SSE stream
  useEffect(() => {
    let dropped = false;
    // #1815: about 3 s of errors without a reconnect shows the offline bar; the reconnect clears it ("Back online").
    const link = watchConnection(setConnection);
    /** Turns whose TurnComplete came: their live steps can go once the reply is on screen. */
    const completed = new Set<string>();

    /** After a reply: drop the chat's stream once nothing else runs or waits there. */
    /** Live steps of turns in `ctx` that have finished: their saved reply carries them now. */
    const dropActivity = (ctx: string) => {
      const cur = activityRef.current;
      const running = new Set(turnsIn(turnsRef.current, ctx).map((t) => t.turn_id));
      const gone = Object.keys(cur).filter((id) => cur[id].ctx === ctx && (completed.has(id) || !running.has(id)));
      if (!gone.length) return;
      const next = { ...cur };
      for (const id of gone) delete next[id];
      setActivityMap(next);
    };
    const settle = (ctx: string | null) => {
      if (!ctx) return;
      dropActivity(ctx);
      if (discussionInProgressRef.current && ctx === streamingContextIdRef.current) return;
      if (turnsIn(turnsRef.current, ctx).length > 0) {
        streamsRef.current[ctx] = { text: '', thinking: '' };
        if (ctx === openCtxRef.current) {
          streamStore.show({ text: '', thinking: '' });
        }
        return;
      }
      clearLive(ctx);
      if (ctx === streamingContextIdRef.current) {
        streamingContextIdRef.current = null;
        setRoutingState(null);
      }
    };

    const setTurnMap = (next: TurnMap) => {
      if (next === turnsRef.current) return;
      turnEventsRef.current += 1;
      turnsRef.current = next;
      setTurns(next);
    };

    const onStreamError = () => {
      dropped = true;
      link.error();
    };
    // First connect and every reconnect: running turns from the server. After a drop, also
    // whatever changed meanwhile in the open chat, the open bot's conversations and open hand-offs.
    const onStreamOpen = () => {
      link.open();
      hydrateFromServer();
      if (dropped) {
        refreshContext(openCtxRef.current);
        if (!isChannelRef.current && selectedIdRef.current) loadThreads(selectedIdRef.current);
        refreshOpenDelegations();
        void workFilesStore.refresh();
      }
      dropped = false;
    };

    const onStreamMessage = (e: MessageEvent) => {
      try {
        const event = JSON.parse(e.data);
        if (event.type === 'waiting_updated' || event.type === 'WaitingUpdated') {
          // 22i (#700): a closed item leaves Needs attention and the strip now; an open one comes with the refetch.
          const gone = closedId(event.data);
          if (gone) {
            setAwayItems((prev) => dropClosed(prev, gone));
            setAwayDone((prev) => (prev ? { failed: dropClosed(prev.failed, gone), finished: prev.finished } : prev));
          }
        }
        if (affectsAway(event.type)) refreshAwayCount(800);
        const goneBot = removedBotOf(event.type, event.data);
        if (goneBot) botWentAway(goneBot.id, goneBot.name);
        if (changesBots(event.type, event.data)) {
          setRosterFresh(false);
          refreshRoster();
        }
        if (liveListsRef.current) reloadListsFor(event.type, event.data, liveListsRef.current);
        if (event.type === 'bot_status') setH4Status((prev) => applyBotStatusEvent(prev ?? {}, event.data));
        switch (event.type) {
          case 'turn_queued':
          case 'TurnQueued':
          case 'turn_started':
          case 'TurnStarted':
          case 'turn_ended':
          case 'TurnEnded': {
            const d = event.data ?? {};
            const ctx: string | null = d.context_id ?? d.thread_id ?? d.kwant_id ?? null;
            setTurnMap(applyTurnEvent(turnsRef.current, event));
            if (d.thread_id) {
              knownThreadsRef.current.add(d.thread_id);
              const list = threadsByKwantRef.current[d.kwant_id];
              if (list && !list.some((t) => t.id === d.thread_id)) loadThreads(d.kwant_id);
            }
            const key = d.turn_id ?? d.context_id;
            if (event.type === 'turn_ended' || event.type === 'TurnEnded') {
              turnEnded(d.kwant_id, key);
              moodTurnEnded(d.kwant_id, d.outcome);
              starAskStore().turnFinished();
              if (d.turn_id) completed.delete(d.turn_id);
              // The reply is saved by now; TurnComplete's load may have come back without it
              if (reloadOnTurnEnd(d.turn_id)) refreshContext(ctx).then(() => settle(ctx));
              else settle(ctx);
            } else {
              if (event.type === 'turn_started' || event.type === 'TurnStarted') {
                noteTurnStartedUsage(d);
                turnStarted(d.kwant_id, key);
                moodTurnStarted(d.kwant_id);
              }
              if (!discussionInProgressRef.current || ctx !== streamingContextIdRef.current) markLiveKwant(ctx, d.kwant_id);
            }
            break;
          }
          case 'turn_usage':
            // new-look-statusbar: the running turn's tokens, cost and speed (per attempt; restarts on failover).
            noteTurnUsage(event.data);
            break;
          case 'turn_runs_on':
            // The engine and model a turn runs on: at its start, and again when it fails over (model badge).
            if (event.data?.kwant_id) turnRunsOn(event.data.kwant_id, event.data);
            noteRunsOnUsage(event.data);
            break;
          case 'thread_updated':
          case 'ThreadUpdated': {
            const t: Thread | undefined = event.data?.thread;
            if (!t?.id) break;
            knownThreadsRef.current.add(t.id);
            setThreadsByKwant((prev) =>
              prev[t.kwant_id] === undefined ? prev : { ...prev, [t.kwant_id]: upsertThread(prev[t.kwant_id], t) },
            );
            break;
          }
          case 'delegation_updated':
          case 'DelegationUpdated': {
            const dl: Delegation | undefined = event.data?.delegation;
            if (!dl?.id) break;
            knownThreadsRef.current.add(dl.thread_id);
            noteLiveDelegation(dl.id);
            setDelegations((prev) => ({ ...prev, [dl.id]: dl }));
            const list = threadsByKwantRef.current[dl.specialist_kwant_id];
            if (list && !list.some((t) => t.id === dl.thread_id)) loadThreads(dl.specialist_kwant_id);
            else setThreadsByKwant((prev) => {
              const next = applyDelegation(prev[dl.specialist_kwant_id], dl);
              return next === prev[dl.specialist_kwant_id] ? prev : { ...prev, [dl.specialist_kwant_id]: next };
            });
            break;
          }
          case 'message_added':
          case 'MessageAdded': {
            const m: ChatMessage | undefined = event.data?.message;
            if (m && isBudgetMessage(m)) void budgetStore.refresh();
            const ctx = m ? messageContextId(m) : null;
            if (!m?.id || !ctx) break;
            if (m.thread_id) knownThreadsRef.current.add(m.thread_id);
            // 33c: a load of this chat that is still running may have read it before this message was saved
            chatLoadsRef.current.noteLive(ctx, m);
            const list = messagesCacheRef.current[ctx];
            if (!list) {
              if (ctx === openCtxRef.current) refreshContext(ctx);
              break;
            }
            // The same message again is an update (e.g. a decision the person changed): replace it.
            if (list.some((x) => x.id === m.id)) {
              const replaced = list.map((x) => (x.id === m.id ? m : x));
              messagesCacheRef.current[ctx] = replaced;
              if (ctx === openCtxRef.current) setMessages(replaced);
              break;
            }
            // The person's own message replaces its optimistic copy.
            let base = list;
            if (m.sender_role === 'user') {
              const i = list.findIndex((x) => x.id.startsWith('temp-') && x.text === m.text);
              if (i >= 0) base = list.filter((_, j) => j !== i);
            }
            const updated = [...base, m];
            messagesCacheRef.current[ctx] = updated;
            if (ctx === openCtxRef.current) setMessages(updated);
            break;
          }
          case 'decide_updated':
          case 'DecideUpdated': {
            const d = event.data ?? {};
            const ctx: string | null = d.context_id ?? d.thread_id ?? d.kwant_id ?? null;
            setDeciding((prev) => applyDecideEvent(prev, event));
            if (!ctx) break;
            // The held draft is never saved: drop it, the line stands in for it.
            if (d.state === 'deciding') {
              if (streamsRef.current[ctx]) streamsRef.current[ctx] = { text: '', thinking: '' };
              if (ctx === openCtxRef.current) {
                streamStore.show({ text: '', thinking: '' });
              }
            } else {
              refreshContext(ctx);
            }
            break;
          }
          case 'profile_switched':
          case 'ProfileSwitched': {
            // A quiet line under the bot's name, once per chat per outage; no toast and no sound.
            const sw = event.data as FailoverEvent | undefined;
            const botName = kwantName(sw?.kwant_id);
            if (sw && botName && switchLogRef.current.first(outageKey(sw, sw.context_id))) {
              const note: SwitchNote = { name: botName, text: failoverNotice(sw), at: Date.now() };
              setSwitchNotes((prev) => [...prev.filter((n) => Date.now() - n.at < 24 * 3600_000).slice(-19), note]);
            }
            refreshProfiles();
            break;
          }
          case 'skill_updated':
          case 'SkillUpdated': {
            const sk = event.data?.skill;
            if (!sk?.id) break;
            emitContinuity({ type: 'skill_updated', data: sk });
            setPendingSkills((prev) => applySkillEvent(prev, sk).filter((x) => x.status === 'pending'));
            break;
          }
          case 'skill_recording_updated':
          case 'SkillRecordingUpdated': {
            // Show it once (api.md §5): state changes only, never steps
            const rec = event.data?.recording;
            if (rec?.id) emitContinuity({ type: 'recording_updated', data: rec });
            break;
          }
          case 'show_once_trial_ended':
          case 'ShowOnceTrialEnded': {
            // Show it once (api.md §10): a trial finished, so the chat can show the "still waits" card
            const t = event.data;
            if (t && typeof t.skill_id === 'string' && t.skill_id)
              emitContinuity({
                type: 'trial_ended',
                data: { skill_id: t.skill_id, recording_id: typeof t.recording_id === 'string' ? t.recording_id : null, bot: String(t.bot ?? ''), outcome: String(t.outcome ?? '') },
              });
            break;
          }
          case 'mcp_suggestion_updated':
          case 'McpSuggestionUpdated': {
            const sg: Suggestion | undefined = event.data?.suggestion;
            if (sg?.id) setSuggestions((prev) => applySuggestion(prev, sg));
            break;
          }
          case 'bot_action_updated':
          case 'BotActionUpdated': {
            const a = event.data?.action;
            if (a?.id) setBotActions((prev) => applyBotAction(prev, a));
            if (a?.plan) setBotPlans((prev) => applyBotPlan(prev, a.plan));
            // A bot's routine change (or its undo) moves the routine; routine cards read it again.
            const card = parseBotActionMeta(a?.card);
            if (card?.target_kind === 'routine') emitContinuity({ type: 'routines_changed', data: { routine_id: card.target_id } });
            break;
          }
          case 'route_choice_updated':
          case 'RouteChoiceUpdated': {
            const c = event.data?.choice;
            if (c) setRouteChoices((prev) => applyRouteChoice(prev, c));
            break;
          }
          case 'hire_updated':
          case 'HireUpdated': {
            const h = event.data?.hire;
            if (h?.id) {
              setHires((prev) => applyHire(prev, h));
              window.dispatchEvent(new Event('kwnt:hire-updated'));
            }
            break;
          }
          case 'question_updated':
          case 'QuestionUpdated': {
            const q: Question | undefined = event.data?.question;
            if (q?.id) setQuestions((prev) => applyQuestion(prev, q));
            break;
          }
          case 'memory_changed':
          case 'MemoryChanged':
            emitContinuity({ type: 'memory_changed', data: event.data });
            break;
          case 'idea_updated':
          case 'IdeaUpdated':
            emitIdeaUpdated(event.data);
            break;
          case 'task_updated':
            if (event.data?.task) emitMission({ type: 'task_updated', data: { task: event.data.task } });
            break;
          case 'mission_updated':
            if (event.data?.mission) emitMission({ type: 'mission_updated', data: { mission: event.data.mission } });
            break;
          case 'capability_changed':
          case 'CapabilityChanged':
            if (event.data?.capability?.kwant_id) emitMission({ type: 'capability_changed', data: { capability: event.data.capability } });
            break;
          // Truth Ledger (C2): the board's Facts reload; the stream is already this space's.
          case 'fact_changed':
          case 'FactChanged':
            if (event.data?.fact?.id) emitMission({ type: 'fact_changed', data: { fact: event.data.fact } });
            break;
          case 'fact_dispute':
          case 'FactDispute':
            if (event.data?.dispute?.id) emitMission({ type: 'fact_dispute', data: { dispute: event.data.dispute } });
            break;
          // Dev mode (0.7): the switch, tiles, hats and grid follow `dev_mode`; the desk refetches on `dev_card`.
          // kwant Life (F1, spec §5.3): a Moment changed or the switch flipped; Today refetches in place.
          case 'life':
          case 'Life': {
            const e = lifeEventOf(event.data);
            if (e) lifeStore.event(e);
            break;
          }
          // The list of chats with a lot of working files changed; the event carries no numbers, so it is read again.
          case 'work_files':
            if (event.data?.space_id === space.id) void workFilesStore.refresh();
            break;
          case 'dev_mode':
          case 'DevMode': {
            const d = event.data ?? {};
            if (typeof d.space_id === 'string' && typeof d.on === 'boolean') {
              devStore.setOn(d.space_id, d.on);
              devApi.get(d.space_id).then((st) => devStore.set(d.space_id, st), () => undefined);
            }
            break;
          }
          case 'dev_card':
          case 'DevCard': {
            const d = event.data ?? {};
            if (typeof d.space_id === 'string' && typeof d.id === 'string') {
              window.dispatchEvent(new CustomEvent<DevCardEvent>(DEV_CARD_EVENT, { detail: { space_id: d.space_id, id: d.id, kind: String(d.kind ?? ''), status: String(d.status ?? '') } }));
            }
            break;
          }
          // 0.8.0 B3: a pre-push card changed; the space's list refetches that card.
          case 'dev_prepush':
          case 'DevPrepush': {
            const d = event.data ?? {};
            if (typeof d.space_id === 'string' && typeof d.id === 'string') {
              window.dispatchEvent(
                new CustomEvent<PrepushEventDetail>(PREPUSH_EVENT, { detail: { space_id: d.space_id, id: d.id, kwant_id: typeof d.kwant_id === 'string' ? d.kwant_id : undefined, status: typeof d.status === 'string' ? d.status : undefined } }),
              );
            }
            break;
          }
          // 0.7.6 Work from Jira: the Tickets tab refetches on `dev_ticket`; a reading card folds in `dev_ticket_progress`.
          case 'dev_ticket':
          case 'dev_ticket_progress': {
            const d = event.data ?? {};
            if (typeof d.space_id === 'string' && typeof d.key === 'string') {
              window.dispatchEvent(new CustomEvent(event.type === 'dev_ticket' ? DEV_TICKET_EVENT : DEV_TICKET_PROGRESS_EVENT, { detail: d }));
            }
            break;
          }
          // Goals (0.6.5): the board's Goals strip reads the goal again.
          case 'goal_updated':
          case 'GoalUpdated': {
            const id = event.data?.id ?? event.data?.goal?.id;
            if (typeof id === 'string' && id) emitMission({ type: 'goal_updated', data: { id, status: event.data?.status ?? event.data?.goal?.status ?? null } });
            break;
          }
          // 34f: a goal draft turn saved no draft; the strip waiting on that bot says why.
          case 'goal_draft_failed':
          case 'GoalDraftFailed': {
            const failed = parseGoalDraftFailed(event.data);
            if (failed) emitMission({ type: 'goal_draft_failed', data: failed });
            break;
          }
          case 'routine_run':
          case 'RoutineRun':
            recordRunWait(event.data);
            emitContinuity({ type: 'routine_run', data: event.data });
            break;
          case 'notify':
          case 'Notify':
            showNotificationRef.current(event.data as NotifyEvent);
            break;
          case 'TextDelta':
          case 'ThinkingDelta': {
            moodOutput(event.kwant_id);
            // Each chat streams into its own buffer; only the open chat's is drawn.
            const ctx = streamTarget(event, streamingContextIdRef.current);
            if (!ctx) break;
            const buf = (streamsRef.current[ctx] ??= { text: '', thinking: '' });
            if (event.type === 'ThinkingDelta' && typeof event.turn_id === 'string') {
              // Thinking under an open thinking step goes into it; anything else is a status line.
              const cur = activityRef.current[event.turn_id];
              const next = appendThinking(cur, event.turn_id, String(event.data ?? ''));
              if (cur && next) {
                setActivityMap({ ...activityRef.current, [event.turn_id]: { ...next, ctx: cur.ctx } });
                break;
              }
            }
            if (event.type === 'TextDelta') buf.text += event.data;
            else buf.thinking = event.data;
            if (!(ctx in liveRef.current)) markLiveKwant(ctx, event.kwant_id);
            // At most one update per frame (14b); the blip goes with it (streamStore's onFrame).
            if (shouldRenderDelta(event, openCtxRef.current, streamingContextIdRef.current)) streamStore.schedule(() => ({ ...buf }));
            break;
          }
          case 'activity':
          case 'Activity': {
            moodOutput(event.kwant_id);
            const step = parseStep(event.data?.step);
            const ctx = streamTarget(event, streamingContextIdRef.current);
            const turnId: string | undefined = typeof event.turn_id === 'string' ? event.turn_id : undefined;
            if (!step || !ctx || !turnId) break;
            const cur = activityRef.current[turnId];
            setActivityMap({ ...activityRef.current, [turnId]: { ...applyPlan(applyActivity(cur, turnId, step), event.data?.plan), ctx } });
            if (!(ctx in liveRef.current)) markLiveKwant(ctx, event.kwant_id);
            break;
          }
          case 'human_step_updated':
          case 'HumanStepUpdated': {
            const st: HumanStep | undefined = event.data?.step;
            if (!st?.id) break;
            setHumanSteps((prev) => applyHumanStep(prev, st));
            notifyBrowserPages(stepPage(st));
            if (st.status === 'open') playSfx('alert');
            break;
          }
          case 'routing_started':
          case 'RoutingStarted': {
            const ctx = event.data?.context_id;
            const targetId = streamingContextIdRef.current;
            if (ctx && targetId && ctx !== targetId) break;
            routingStartedAtRef.current = Date.now();
            setRoutingState({
              phase: 'deciding',
              contextId: ctx || targetId || undefined,
              candidates: event.data?.candidates || [],
            });
            markLive(ctx || targetId);
            break;
          }
          case 'routing_decided':
          case 'RoutingDecided': {
            const ctx = event.data?.context_id;
            const targetId = streamingContextIdRef.current;
            if (ctx && targetId && ctx !== targetId) break;
            const name: string = event.data?.kwant_name;
            const startedAt = routingStartedAtRef.current;
            const applyDecision = () => {
            if (routingStartedAtRef.current !== startedAt) return;
            setRoutingState((prev) => (startedAt && !prev) ? prev : ({
              phase: 'decided',
              contextId: ctx || targetId || undefined,
              candidates: prev?.candidates || [],
              kwantId: event.data?.kwant_id,
              kwantName: name,
              kwantTitle: event.data?.kwant_title,
              reason: event.data?.reason,
              mode: event.data?.mode,
              candidateCount: typeof event.data?.candidate_count === 'number' ? event.data.candidate_count : prev?.candidateCount ?? null,
              fallback: !!event.data?.fallback,
              matchedTerms: Array.isArray(event.data?.matched_terms) ? event.data.matched_terms : undefined,
              basis: typeof event.data?.basis === 'string' ? event.data.basis : undefined,
            }));
            if (name && (ctx || targetId) && (ctx || targetId) in liveRef.current) markLive(ctx || targetId, name);
            playSfx('blip');
            };
            // Keep Laya's "deciding" visible briefly so instant heuristic routing doesn't just flash.
            const remaining = 700 - (Date.now() - startedAt);
            if (startedAt && remaining > 0) setTimeout(applyDecision, remaining);
            else applyDecision();
            break;
          }
          case 'ApprovalRequired': {
            const approval = approvalFromEvent(event.data);
            liveApprovalIdsRef.current.add(approval.id);
            setPendingApprovals((prev) => upsertApproval(prev, approval));
            playSfx('alert');
            break;
          }
          case 'ApprovalWaiting':
            // Lighter approvals part 3: the bot carried on without this step; its card becomes "Waiting for your OK".
            setPendingApprovals((prev) => markApprovalWaiting(prev, event.data));
            break;
          case 'ApprovalWithdrawn': {
            // Answered in Telegram (when the server says so): kept in the chat as a resolved row (G4).
            // Allowed in Telegram: the card stays as one line. Old {id}-only events just close it.
            const { settled } = withdrawApproval(pendingRef.current, [], event.data);
            if (settled.length) setSettledApprovals((prev) => addSettled(prev, settled));
            dropApproval(event.data?.id);
            // The server says this before it answers the press: its ask leaves the strip and the sidebar with the card.
            if (typeof event.data?.id === 'string' && answeredByPerson(event.data)) setClearedAsks((prev) => clearAnswered(prev, event.data.id));
            break;
          }
          case 'telegram.status':
          case 'telegram.paired':
          case 'telegram.expired':
            if (forThisSpace(event.data?.space_id, getCurrentSpace()))
              window.dispatchEvent(new CustomEvent<TelegramEventDetail>(TG_EVENT, { detail: { type: event.type, data: event.data ?? {} } }));
            break;
          case 'discussion_started':
          case 'DiscussionStarted': {
            discussionInProgressRef.current = true;
            handoffRef.current += 1; // 32g: a handoff still waiting on its reload belongs to the run before
            const teamId = event.data?.team_id;
            const initialSpeakerId = event.data?.speakers?.[0];
            const initialSpeakerName =
              kwantsRef.current.find((k) => k.id === initialSpeakerId)?.name || initialSpeakerId;

            const matchedChannel = teamChannelOf(channelsRef.current, { id: teamId ?? '', name: event.data?.team_name ?? '' });
            const contextId = matchedChannel ? matchedChannel.id : (teamId || selectedIdRef.current);

            // 32s: a reply-mention handoff starts after the replying bot is done, with its words still the live text. Those
            // words keep their author's name (band "<author> is replying · 1 of N") until DiscussionTurnStarted's swap
            // moves name and text together. A discussion, or a handoff with no live text, names the next speaker at once.
            const author = liveRef.current[contextId];
            const keepAuthor =
              event.data?.kind === 'handoff' && !!author && author !== initialSpeakerName && !!streamsRef.current[contextId]?.text;
            const shownSpeaker = keepAuthor ? author : initialSpeakerName;

            streamingContextIdRef.current = contextId;
            markLive(contextId, shownSpeaker);

            setDiscussionState({
              inProgress: true,
              teamId,
              contextId,
              teamName: event.data?.team_name,
              totalTurns: event.data?.total_turns,
              currentSpeaker: shownSpeaker,
              currentTurn: 1,
              kind: event.data?.kind,
            });
            playSfx('alert');
            break;
          }
          case 'discussion_turn_started':
          case 'DiscussionTurnStarted': {
            discussionInProgressRef.current = true;
            const spkName = event.data?.speaker_name;
            // 32g: the new speaker's name (live card and Handoff band) and the cleared text land in one render, after the
            // reload that brings the previous reply in, so B's name never shows over A's words. A failed reload swaps too;
            // an older handoff whose reload lands after a newer one's (A to B to C) changes nothing.
            const handoff = ++handoffRef.current;
            const swap = () => {
              if (handoff !== handoffRef.current || !discussionInProgressRef.current) return;
              flushSync(() => {
                setDiscussionState((prev) => ({
                  ...prev,
                  inProgress: true,
                  currentSpeaker: spkName,
                  askedBy: event.data?.asked_by,
                  phase: event.data?.phase,
                  currentTurn: event.data?.turn_index,
                  totalTurns: event.data?.total_turns ?? prev.totalTurns,
                }));
                if (!targetId) return;
                streamsRef.current[targetId] = { text: '', thinking: '' };
                if (openCtxRef.current === targetId) {
                  streamStore.show({ text: '', thinking: '' });
                }
                markLive(targetId, spkName);
              });
            };
            const targetId = streamingContextIdRef.current || selectedIdRef.current;
            if (targetId) refreshContext(targetId).then(swap, swap);
            else swap();
            break;
          }
          case 'discussion_completed':
          case 'DiscussionCompleted': {
            discussionInProgressRef.current = false;
            setDiscussionState({ inProgress: false });
            setRoutingState(null);
            const targetId = streamingContextIdRef.current || selectedIdRef.current;
            streamingContextIdRef.current = null;
            playSfx('coin');
            messageHaptic();
            refreshContext(targetId).then(() => settle(targetId));
            break;
          }
          case 'TurnComplete': {
            const ctx = streamTarget(event, streamingContextIdRef.current);
            // The last tokens show now, not a frame later (14b): the stream stays up until the saved reply lands.
            if (ctx === openCtxRef.current) streamStore.flush();
            if (ctx === openCtxRef.current) {
              playSfx('coin');
              // Live events only (the stream has no replay; history loads via refreshContext).
              messageHaptic({ id: typeof event.turn_id === 'string' ? event.turn_id : undefined });
              setTokensUsed((prev) => prev + (event.data?.tokens || 0));
            }
            if (typeof event.turn_id === 'string') completed.add(event.turn_id);
            // The stream stays up until the saved reply is on screen, so nothing jumps.
            const shown = ctx ? messagesCacheRef.current[ctx] : undefined;
            refreshContext(ctx).then(() => {
              // 22r: a turn still running waits for turn_ended, whose load has the saved reply, unless this load has it.
              if (discussionInProgressRef.current) return;
              if (settlesOnTurnComplete(turnsRef.current, event.turn_id) || landedNewReply(shown, ctx ? messagesCacheRef.current[ctx] : undefined)) settle(ctx);
            });
            break;
          }
          case 'browser_navigated':
          case 'BrowserNavigated': {
            const teamId = event.data?.team_id;
            notifyBrowserPages(teamId);
            noteTitle(event.data?.url, event.data?.title);
            setBrowsing((m) => noteBrowser(m, teamId, event.data?.url, Date.now()));
            const currentTid = activeSandboxIdRef.current;
            const k = currentKwantRef.current;
            const t = currentTeamRef.current;
            const isMatch =
              !currentTid ||
              !teamId ||
              currentTid === teamId ||
              teamId === 'default' ||
              teamId === selectedIdRef.current ||
              teamId === streamingContextIdRef.current ||
              (k && (k.id === teamId || k.name.toLowerCase() === teamId.toLowerCase())) ||
              (t && (t.id === teamId || t.name.toLowerCase() === teamId.toLowerCase()));
            if (isMatch) {
              if (event.data?.url) setActiveUrl(event.data.url);
              if (event.data?.title) setPageTitle(event.data.title);
              autoOpenPane(activeSandboxIdRef.current || teamId || 'default');
              playSfx('blip');
            }
            break;
          }
          case 'browser_screenshot':
          case 'BrowserScreenshot': {
            const teamId = event.data?.team_id;
            setBrowsing((m) => noteBrowser(m, teamId, event.data?.url, Date.now()));
            const currentTid = activeSandboxIdRef.current;
            const k = currentKwantRef.current;
            const t = currentTeamRef.current;
            const isMatch =
              !currentTid ||
              !teamId ||
              currentTid === teamId ||
              teamId === 'default' ||
              teamId === selectedIdRef.current ||
              teamId === streamingContextIdRef.current ||
              (k && (k.id === teamId || k.name.toLowerCase() === teamId.toLowerCase())) ||
              (t && (t.id === teamId || t.name.toLowerCase() === teamId.toLowerCase()));
            if (isMatch) {
              setBrowserError(null);
              setIsVmRunning(true);
              if (event.data?.image_base64) setScreenshotBase64(event.data.image_base64);
              if (event.data?.url) setActiveUrl(event.data.url);
              autoOpenPane(activeSandboxIdRef.current || teamId || 'default');
              playSfx('blip');
            }
            break;
          }
          case 'sandbox_status':
          case 'SandboxStatusChanged': {
            const teamId = event.data?.team_id;
            notifyBrowserPages(teamId);
            // BR-03: the browser went down or answers again (`down_since` flipped): held stops move in or out of Needs you.
            if (downSinceFlipped(downSinceRef.current, String(teamId ?? 'default'), event.data)) refreshAwayCount(300);
            const currentTid = activeSandboxIdRef.current;
            const k = currentKwantRef.current;
            const t = currentTeamRef.current;
            const isMatch =
              !currentTid ||
              !teamId ||
              currentTid === teamId ||
              teamId === 'default' ||
              teamId === selectedIdRef.current ||
              teamId === streamingContextIdRef.current ||
              (k && (k.id === teamId || k.name.toLowerCase() === teamId.toLowerCase())) ||
              (t && (t.id === teamId || t.name.toLowerCase() === teamId.toLowerCase()));
            if (isMatch) {
              if (typeof event.data?.is_running === 'boolean') {
                setIsVmRunning(event.data.is_running);
              }
            }
            break;
          }
          case 'ToolCallCompleted': {
            const result = event.data?.result;
            if (result && typeof result === 'object' && ('command' in result || 'stdout' in result)) {
              const cmd = result.command || 'bash';
              const output = result.stdout || result.stderr || JSON.stringify(result);
              setTerminalLogs((prev) => [
                ...prev,
                { command: cmd, output, timestamp: new Date().toLocaleTimeString() },
              ]);
            }
            break;
          }
          case 'Error': {
            const ctx = streamTarget(event, streamingContextIdRef.current);
            if (ctx === openCtxRef.current) streamStore.flush();
            if (ctx && ctx === streamingContextIdRef.current) {
              discussionInProgressRef.current = false;
              setDiscussionState({ inProgress: false });
              setRoutingState(null);
            }
            refreshContext(ctx).then(() => settle(ctx));
            break;
          }
        }
      } catch (err) {
        console.error('Failed parsing SSE event:', err);
      }
    };

    // send-works-without-live-updates: kwant answers but the stream isn't open, so the open chat is read instead.
    const openChatBusy = () => {
      const ctx = openCtxRef.current;
      return !!ctx && (ctx in liveRef.current || turnsIn(turnsRef.current, ctx).length > 0 || !!messagesCacheRef.current[ctx]?.some((m) => m.id.startsWith('temp-')));
    };
    const withoutLive = (withoutLiveRef.current = readWithoutLive({
      busy: openChatBusy,
      sending: () => sendingRef.current > 0,
      readChat: () => refreshContext(openCtxRef.current),
      readTurns: () => rereadTurnsRef.current(true),
      readCards: () => hydrateFromServer(true),
    }));

    // QA F1/F2 (#2321): a closed stream (a proxy's 502 while kwant restarts) is reopened, a blip in about 1 s; signed
    // out from another device, the sign-in screen takes over instead of a bar that never clears.
    const stream = keepStreamOpen({
      open: () => {
        const sse = new EventSource(eventsUrl(space.id));
        sse.onmessage = onStreamMessage;
        return sse;
      },
      onOpen: onStreamOpen,
      onError: onStreamError,
      signedIn: (left) => streamSignInCheck(undefined, left),
      onSignedOut: () => window.dispatchEvent(new Event(SIGNED_OUT_EVENT)),
      onReach: (answered) => {
        link.reach(answered);
        if (!answered) return;
        dropped = true; // when the stream is live, the chat is read once more
        void withoutLive.read();
      },
      held: () => link.waiting(),
      // Any chat of this space, not only the open one.
      busy: () => openChatBusy() || sendingRef.current > 0 || Object.keys(turnsRef.current).length > 0 || Object.keys(liveRef.current).length > 0,
    });

    return () => {
      stream.dispose();
      link.dispose();
      setConnection('online');
      clearAllTurns();
      clearMoods();
    };
  }, [refreshProfiles]);

  /** Stop in the composer: the open thread's turn, the direct chat's, or the channel's. */
  const handleCancelDiscussion = async () => {
    const ctx = openCtxRef.current;
    // What already streamed shows at once (14b), so Stop never leaves the last words a frame behind.
    streamStore.flush();
    const threadId = openThreadId;
    try {
      if (threadId) {
        await threadsApi.cancel(threadId);
      } else {
        const running = turnsIn(turnsRef.current, ctx).find((t) => t.state === 'running');
        const direct = !isChannelRef.current;
        const res = await fetch('/api/chat/cancel', {
          method: 'POST',
          headers: { 'Content-Type': 'application/json' },
          body: JSON.stringify(
            direct
              ? { kwant_id: ctx, turn_id: running?.turn_id }
              : { channel_id: ctx, team_id: activeTeamIdRef.current || null },
          ),
        });
        if (!res.ok) throw new Error(`HTTP ${res.status}`);
      }
    } catch (err) {
      console.error('Failed cancelling chat/discussion:', err);
      failToast(err, { what: 'stop the reply' }, 'stop-reply');
      return;
    }
    if (ctx === streamingContextIdRef.current) {
      discussionInProgressRef.current = false;
      setDiscussionState({ inProgress: false });
      setRoutingState(null);
      streamingContextIdRef.current = null;
    }
    // stuck-getting-started (0.9.51): the running turns again first. A turn whose end the app missed
    // stayed in its list, so Stop never cleared the chat
    refreshContext(ctx)
      .then(() => rereadTurns(true))
      .catch(() => undefined)
      .then(() => {
        if (turnsIn(turnsRef.current, ctx).length === 0) clearLive(ctx);
      });
  };

  /** retry-asks-while-a-question-is-open: the question a Retry met, until the person answers. */
  const [checkFirst, setCheckFirst] = useState<{ question: string; answer: (again: boolean) => void } | null>(null);
  const handleSendMessage = async (text: string, attachments: AttachmentRef[] = [], opts: SendOptions = {}): Promise<boolean | string> => {
    haptic('tap');
    setHistoryWindow(null);
    // O2 §3: the Get started card goes after the person's first message in any chat, once something can answer.
    if (canRun !== false && !getStartedDismissed(space.id)) dismissGetStarted(space.id);
    const targetId = openCtx;
    const threadId = openThreadId;
    const isTargetChannel = isChannel;
    const targetTeam = selectedTeamId;
    // `/idea …` (spec §2.3): the server files it and starts no turn, so no bubble and no "thinking".
    // A string back is the composer's error line; the text goes back into the box.
    if (isIdeaCommand(text) && !attachments.length) {
      try {
        const res = await fetch('/api/chat/send', {
          method: 'POST',
          headers: { 'Content-Type': 'application/json' },
          body: JSON.stringify(
            threadId
              ? { thread_id: threadId, prompt: text, sender_id: 'PlayerHero', attachment_ids: [] }
              : { channel_id: isTargetChannel ? targetId : null, kwant_id: !isTargetChannel ? targetId : null, team_id: targetTeam || null, prompt: text, sender_id: 'PlayerHero', attachment_ids: [] },
          ),
        });
        const out = ideaSendOutcome(res.status, await res.json().catch(() => null));
        if (out.kind === 'error') {
          haptic('warning');
          return out.line;
        }
        if (out.kind === 'dropped') {
          emitIdeaUpdated({ id: out.idea.id, status: out.idea.status, space_id: out.idea.space_id || space.id, idea: out.idea });
          setIdeaToast({ id: out.idea.id, state: 'dropped' });
          wobbleJar();
          haptic('success');
          return true;
        }
        // An older server ran it as a chat message: show it the usual way.
        refreshContext(targetId);
        return true;
      } catch {
        haptic('warning');
        return JAR_SEND_FAILED;
      }
    }
    const speakerName = !isTargetChannel ? (currentKwant?.name || 'Bot') : chatTitle;
    // PX-01: a new send clears this chat's "Not sent" line; a failure below sets it again. One still waiting keeps its own.
    setSendFails((all) => all.filter((f) => f.ctx !== targetId || waitsForBox(f.clientId)));

    if (!threadId) {
      discussionInProgressRef.current = false;
      setDiscussionState({ inProgress: false });
      setRoutingState(null);
    }
    // A bot paused at its monthly budget: the message is saved and waits, and nothing starts (QA F1), so
    // no "getting started", timer or Stop. Continue starts the turn, and its events show it working.
    const budgetWait = (): boolean => !threadId && !isTargetChannel && sendWaitsForBudget(budgetStore.get().byBot, targetId);
    if (!budgetWait()) {
      streamingContextIdRef.current = targetId;
      if (!(targetId in liveRef.current)) {
        streamsRef.current[targetId] = { text: '', thinking: '' };
        streamStore.show({ text: '', thinking: '' });
      }
      markLive(targetId, speakerName);
    }

    // Optimistically add user message
    const tempId = `temp-${Date.now()}`;
    const userMsg: ChatMessage = {
      id: tempId,
      sender_role: 'user',
      sender_id: 'PlayerHero',
      text,
      meta: attachments.length ? JSON.stringify({ attachments }) : null,
      reply_to: opts.replyTo ? optimisticReplyRef(opts.replyTo) : null,
    };
    const reply_to_message_id = opts.replyTo?.id;
    // Retry and a card's "Send again" bring none: they want a second run, so they are a new message.
    const client_message_id = opts.clientId ?? newSendId();
    noteTrying(client_message_id);
    const cached = messagesCacheRef.current[targetId] || messages;
    const updated = [...cached, userMsg];
    messagesCacheRef.current[targetId] = updated;
    if (openCtxRef.current === targetId) {
      setMessages(updated);
    }

    const attachment_ids = attachments.map((a) => a.id);
    // Which "needs you" item it retries, on "Send again" too: one that is closed by now sends nothing.
    const retry = { ...(opts.retry ? { retry: true } : {}), ...(opts.waitingId ? { waiting_id: opts.waitingId } : {}) };
    // Retry while this chat asks the person to check a step first: that question. Nothing was saved or started.
    let question: string | null = null;
    // Its item was closed meanwhile: the server's sentence, for the caller to show. Nothing was saved or started.
    let handled: string | false = false;
    const given = opts;
    // A read without live updates that began before this send doesn't take its message or its working line away.
    if (withoutLiveRef.current?.reading()) chatLoadsRef.current.noteLive(targetId, userMsg);
    turnEventsRef.current += 1;
    sendingRef.current += 1;
    try {
      const res = await fetch('/api/chat/send', {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify(
          threadId
            ? { thread_id: threadId, prompt: text, sender_id: 'PlayerHero', client_message_id, attachment_ids, ...(reply_to_message_id ? { reply_to_message_id } : {}), ...stepsBody(opts.stepsPath), ...retry }
            : {
                channel_id: isTargetChannel ? targetId : null,
                kwant_id: !isTargetChannel ? targetId : null,
                team_id: targetTeam || null,
                prompt: text,
                sender_id: 'PlayerHero',
                client_message_id,
                attachment_ids,
                ...(reply_to_message_id ? { reply_to_message_id } : {}),
                // steps-path-chip: "all" | "fewer" only when the person picked one; Lead picks sends nothing.
                ...stepsBody(opts.stepsPath),
                ...retry,
              },
        ),
      });
      if (!res.ok) {
        let message = attachments.length ? sendAttachmentErrorText(res.status) ?? `HTTP ${res.status}` : `HTTP ${res.status}`;
        let code: string | undefined;
        try {
          const data = await res.json();
          if (typeof data?.error === 'string') message = data.error;
          if (typeof data?.code === 'string') code = data.code;
          if ((opts.retry || opts.waitingId) && code === 'check_first') {
            question = String(data.question ?? message);
            opts = { ...opts, quiet: true }; // it asks, so no "Not sent" line or toast
          } else if (opts.waitingId && code === 'already_handled') {
            handled = message;
            opts = { ...opts, quiet: true }; // the caller says it, so no "Not sent" line or toast
          }
        } catch {
          // no JSON body
        }
        // QA F3: keep the status with the body's words, so a 401 "unauthorized" still reads as the access token.
        // #1814: and the code, so "bot_removed" shows the chat as removed rather than "Not sent".
        throw Object.assign(new Error(message), { status: res.status, code });
      }
      const reply = await res.json().catch(() => null);
      // Paused while this was on its way (the list caught up since): drop the working state it started
      if (budgetWait() && turnsIn(turnsRef.current, targetId).length === 0) {
        clearLive(targetId);
        if (streamingContextIdRef.current === targetId) streamingContextIdRef.current = null;
      }
      const before = deliveredBefore(reply);
      if (before) {
        // An earlier try brought it: no second bubble and no new turn. The chat is read for what came since.
        const list = messagesCacheRef.current[targetId] || [];
        const saved = before.pending ? null : before.messageId;
        const once = saved && !list.some((m) => m.id === saved) ? list.map((m) => (m.id === tempId ? { ...m, id: saved } : m)) : list.filter((m) => m.id !== tempId);
        messagesCacheRef.current[targetId] = once;
        if (openCtxRef.current === targetId) setMessages(once);
        chatLoadsRef.current.forgetLive(targetId, tempId);
        await refreshContext(targetId);
        // Not saved when it answered: only the chat can say it arrived. Else the text stays, with the same id.
        if (before.pending && !messagesCacheRef.current[targetId]?.some((m) => m.id === before.messageId)) throw new Error('Failed to fetch');
        if (turnsIn(turnsRef.current, targetId).length === 0) clearLive(targetId);
        if (streamingContextIdRef.current === targetId) streamingContextIdRef.current = null;
        return true;
      }
      // A second try can start the message that is already in the chat: then this copy goes.
      const inChat = messagesCacheRef.current[targetId] || [];
      if (inChat.some((m) => m.id === tempId) && inChat.some((m) => m.id === reply?.user_message_id)) {
        const once = inChat.filter((m) => m.id !== tempId);
        messagesCacheRef.current[targetId] = once;
        if (openCtxRef.current === targetId) setMessages(once);
      }
      const held = heldFromReply(reply, tempId);
      if (held) {
        // H3: saved, but no turn starts yet, so no "thinking" for it; the line under the message says why.
        if (turnsIn(turnsRef.current, targetId).length === 0) clearLive(targetId);
        if (streamingContextIdRef.current === targetId) streamingContextIdRef.current = null;
        setHeldSends((prev) => [...prev.filter((h) => h.messageId !== held.messageId), held]);
        h4Api.list(space.id).then((m) => m && setH4Status(m), () => {});
      }
      if (isAskingReply(reply)) {
        // A close call: Laya posted "Who should answer this?" and nothing runs until the person picks.
        if (turnsIn(turnsRef.current, targetId).length === 0) clearLive(targetId);
        if (streamingContextIdRef.current === targetId) {
          setRoutingState(null);
          streamingContextIdRef.current = null;
        }
      }
      return true;
    } catch (err) {
      noteRefused(client_message_id, err);
      // The answer was lost, but the live stream already showed the saved message and who took it up.
      const arrived = tookUpSend(messagesCacheRef.current[targetId] || [], client_message_id, turnsRef.current, h4StatusRef.current);
      if (question === null && !arrived) {
        console.error('Failed sending chat:', err);
        haptic('warning');
      }
      const rest = (messagesCacheRef.current[targetId] || []).filter((m) => m.id !== tempId);
      messagesCacheRef.current[targetId] = rest;
      if (openCtxRef.current === targetId) setMessages(rest);
      if (arrived) {
        if (turnsIn(turnsRef.current, targetId).length === 0) clearLive(targetId);
        if (streamingContextIdRef.current === targetId) streamingContextIdRef.current = null;
        chatLoadsRef.current.forgetLive(targetId, tempId);
        return true;
      }
      // #1814: deleted elsewhere, nothing saved: its chat says so once (text kept, read-only), no "Not sent" on top.
      const botGone = sendFoundBotGone(err) && !isTargetChannel && !threadId;
      if (botGone) {
        botWentAway(targetId, speakerName);
        refreshRoster(); // the space header's bot count too
      }
      // PX-01: while this chat's composer is on screen, the composer keeps the text and says "Not sent to Pike"
      // right above it, once. A toast only when the person has moved to another chat.
      // IR-03 (#1838): a quiet send (the card's own Send again) says it on the card, so neither the line nor a toast.
      if (openCtxRef.current === targetId) {
        if (!opts.quiet) {
          const failed = notSentTo(err, speakerName);
          if (failed.raw) console.warn('[send]', failed.raw);
          if (!botGone) setSendFails((all) => [...all, { ctx: targetId, error: failed, clientId: client_message_id }]);
        }
      } else {
        if (!opts.quiet) failToast(err, { what: 'send your message' }, 'send');
      }
      // D2: archived meanwhile: the channel list catches up and the chat turns read-only, with Restore.
      if (isTargetChannel && sendFoundChannelArchived(err)) liveListsRef.current?.channels.schedule();
      if (turnsIn(turnsRef.current, targetId).length === 0) clearLive(targetId);
      if (streamingContextIdRef.current === targetId) {
        setRoutingState(null);
        streamingContextIdRef.current = null;
      }
      chatLoadsRef.current.forgetLive(targetId, tempId); // or a read still on its way would bring it back
      if (question === null && !handled) return false;
      if (question === null) return handled;
    } finally {
      sendingRef.current -= 1;
    }
    // Asked only now: that send is over, so the chat is still read while the question is open.
    const ask = question;
    const again = await new Promise<boolean>((answer) => setCheckFirst({ question: ask, answer }));
    setCheckFirst(null);
    if (again) return handleSendMessage(text, attachments, { ...given, retry: false });
    given.onNotNow?.();
    return false;
  };

  /** Change on a decision chip: record the new pick, show it, then ask the bot to redo it in this chat. */
  const handleChangeDecision = async (msg: ChatMessage, index: number, picked: string): Promise<string | void> => {
    haptic('tap');
    let prompt: string;
    try {
      const res = await decisionsApi.change<ChatMessage>(msg.id, index, picked);
      prompt = res.prompt;
      const ctx = messageContextId(res.message ?? msg);
      if (ctx && res.message?.id) {
        const list = messagesCacheRef.current[ctx];
        if (list) {
          const replaced = list.map((x) => (x.id === res.message.id ? res.message : x));
          messagesCacheRef.current[ctx] = replaced;
          if (ctx === openCtxRef.current) setMessages(replaced);
        }
      }
    } catch (err) {
      haptic('warning');
      return err instanceof Error ? err.message : 'Couldn’t change it.';
    }
    if (prompt && !(await handleSendMessage(prompt))) return 'Your choice is saved, but the bot wasn’t told. Ask it in this chat to redo it with your choice.';
  };

  // Lighter approvals part 4: the one-time "Ask only when risky" offer after the 3rd allow today here.
  const [approvalsTip, setApprovalsTip] = useState<{ allows: number; busy: boolean; error: string | null } | null>(null);
  const noteAllowed = () => {
    const allows = recordAllow(space.id);
    if (tipDue(space)) setApprovalsTip((t) => t ?? { allows, busy: false, error: null });
  };
  const acceptApprovalsTip = async () => {
    setApprovalsTip((t) => (t ? { ...t, busy: true, error: null } : t));
    try {
      await approvalModeApi.setSpace(space.id, 'smart');
      closeTip(space.id);
      setApprovalsTip(null);
      pushToast('Ask only when risky', TIP_DONE);
      window.dispatchEvent(new Event(APPROVALS_CHANGED_EVENT));
      onSpacesChanged();
    } catch (err) {
      const error = err instanceof Error ? err.message : 'Couldn’t change approvals. Try again.';
      setApprovalsTip((t) => (t ? { ...t, busy: false, error } : t));
    }
  };
  const dismissApprovalsTip = () => {
    closeTip(space.id);
    setApprovalsTip(null);
  };

  const handleResolveApproval = async (
    ticketId: string,
    decision: 'allow_once' | 'always_allow' | 'deny',
    opts?: FloorResolveOpts
  ) => {
    haptic('tap');
    try {
      const res = await fetch(`/api/approvals/${ticketId}/resolve`, {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        // The person's own "Allow without a backup" (any floor card since 0.12.14), or Always allow without one.
        // 29p: a Deny with words from "Say why" carries them as `reason`.
        body: JSON.stringify(resolveBody(decision, opts)),
      });
      // Production floor (Dev mode): a plain Allow with no fresh backup is sent back, so skipping one is always the
      // person's explicit "Allow without a backup". The card stays waiting with that button on it.
      if (res.status === 409) {
        const body = await res.clone().json().catch(() => null);
        if (body && typeof body === 'object' && (body as { status?: unknown }).status === 'needs_backup') {
          haptic('warning');
          pushToast('No fresh backup', 'A backup is suggested, not required. On the card, back up first or press Allow without a backup.', 'warn', 'backup-required');
          return;
        }
      }
      // 409/404: it lapsed meanwhile (turn ended, expired, answered elsewhere).
      if (res.ok || res.status === 409 || res.status === 404) {
        const card = pendingApprovals.find((a) => a.id === ticketId);
        dropApproval(ticketId);
        // 31y: its "Needs you" strip and sidebar row go with the card, not on the refetch.
        setClearedAsks((prev) => clearAnswered(prev, ticketId));
        // 33a: Allow once leaves "✓ You allowed once" in the chat, as Telegram's Allow once does.
        // deny-row-stays: a Deny leaves "✕ You said no", with the Say-why words that were sent.
        if (res.ok) setSettledApprovals((prev) => keepDenied(keepAllowedOnce(prev, card, decision), card, decision, resolveBody(decision, opts).reason));
        if (res.ok && decision !== 'deny') noteAllowed();
        if (!res.ok) pushToast('This request expired', 'The bot is no longer waiting for this answer.', 'info');
        else if (decision !== 'deny') {
          // A late Allow resumes the bot; an Always allow on a card with a grant saved it bot-wide (lighter approvals part 2).
          const bot = typeof card?.details.kwant_name === 'string' ? card.details.kwant_name : null;
          // #1712: the reply has no grant_saved; the card's own always_allow says what was saved.
          const saved = decision === 'always_allow' && card ? grantOf(card) : null;
          const text = lateAnswerText(await res.json().catch(() => null), bot, saved);
          if (text) pushToast(card?.waiting ? 'Card answered' : 'Always allowed', text);
        }
        refreshAwayCount(300);
      } else if (res.status === 401) {
        // Person-only: the token dialog is open; the card stays so the person can answer again.
        pushToast('Enter your access token', 'Answering approval cards needs your token. Then answer the card again.', 'bad', 'answer-card');
      } else {
        haptic('warning');
        pushToast('Couldn’t send your answer.', res.status === 503 ? 'kwant is restarting. Answer the card again in a moment.' : 'kwant hit an error. Answer the card again.', 'bad', 'answer-card');
      }
    } catch (err) {
      console.error('Failed resolving approval:', err);
      haptic('warning');
      pushToast('Couldn’t send your answer.', 'kwant didn’t answer. Check the connection.', 'bad', 'answer-card');
    }
  };

  const handleSelectTeam = (team: Team) => {
    rememberChat(space.id, { kind: 'team', id: team.id });
    setOpenThreadId(null);
    setPage('chat');
    setPhoneView('chat');
    setSelectedTeamId(team.id);
    const targetChannel = teamChannelOf(channels, team);
    if (targetChannel) {
      setSelectedId(targetChannel.id);
      selectedIdRef.current = targetChannel.id;
      setIsChannel(true);
      isChannelRef.current = true;
      setMessages(messagesCacheRef.current[targetChannel.id] || []);
    } else {
      setSelectedId(team.id);
      selectedIdRef.current = team.id;
      setIsChannel(true);
      isChannelRef.current = true;
      setMessages(messagesCacheRef.current[team.id] || []);
      fetch('/api/channels')
        .then((r) => (r.ok ? r.json() : []))
        .then((answer: unknown) => {
          const freshChannels: Channel[] = normalizeChannels<Channel>(answer);
          setChannels(freshChannels);
          const match = teamChannelOf(freshChannels, team);
          if (match) {
            setSelectedId(match.id);
            selectedIdRef.current = match.id;
            setIsChannel(true);
            isChannelRef.current = true;
            setMessages(messagesCacheRef.current[match.id] || []);
          }
        })
        .catch(() => {});
    }
    playSfx('click');
  };

  // 0.8.1 F3: where phone Back returns after a team chat's pointer line opened a 1:1. Any other
  // chat open clears it (openPrepushFromTeam sets it after its own open), so it never goes stale.
  const prepushReturnRef = useRef<{ channel: string; kwant: string } | null>(null);

  const handleSelectChannel = (channel: Channel) => {
    prepushReturnRef.current = null;
    setOpenThreadId(null);
    setPage('chat');
    setPhoneView('chat');
    setSelectedId(channel.id);
    selectedIdRef.current = channel.id;
    setIsChannel(true);
    isChannelRef.current = true;
    const matchedTeam = teamOfChannel(teams, channel);
    setSelectedTeamId(matchedTeam ? matchedTeam.id : null);
    // A team's own channel is that team's chat: search lists it as the team.
    rememberChat(space.id, matchedTeam ? { kind: 'team', id: matchedTeam.id } : { kind: 'channel', id: channel.id });
    setMessages(messagesCacheRef.current[channel.id] || []);
    playSfx('click');
  };

  const handleSelectKwant = (kwant: Kwant) => {
    rememberChat(space.id, { kind: 'bot', id: kwant.id });
    prepushReturnRef.current = null;
    setOpenThreadId(null);
    setPage('chat');
    setPhoneView('chat');
    setSelectedId(kwant.id);
    selectedIdRef.current = kwant.id;
    setIsChannel(false);
    isChannelRef.current = false;
    setSelectedTeamId(null);
    setMessages(messagesCacheRef.current[kwant.id] || []);
    playSfx('click');
  };

  /** Closes the page on top of the chat (board, Loose ends, Away…) and shows the chat pane. */
  const revealChat = () => {
    setPage('chat');
    setPhoneView('chat');
  };

  /** Opens a channel, or the direct chat with a bot when there's no channel. False if it's gone. */
  const openTarget = (t: ChatTarget): boolean => {
    const plan = planOpenTarget(
      t,
      { selectedId: selectedIdRef.current, isChannel: isChannelRef.current, openThreadId },
      { channel: (id) => channels.some((c) => c.id === id), kwant: (id) => kwants.some((k) => k.id === id) },
    );
    if (plan === 'gone') return false;
    // Already the selected chat: the board or Loose ends may still cover it.
    if (plan === 'reveal') revealChat();
    else if (t.channel_id) handleSelectChannel(channels.find((c) => c.id === t.channel_id)!);
    else handleSelectKwant(kwants.find((k) => k.id === t.kwant_id)!);
    return true;
  };
  openTargetRef.current = openTarget;
  const openAgentSettings = (kwant: Kwant, tab: EditTab = 'profile', noteId: string | null = null) => {
    setFocusNoteId(noteId);
    setEditingTab(tab);
    setEditingKwant(kwant);
    playSfx('click');
  };
  const openTeamRules = (meta: TeamRuleMeta) => {
    const id = botForRule(meta, teams);
    const k = kwants.find((x) => x.id === id);
    if (k) openAgentSettings(k, 'memory', meta.rule_id);
    else pushToast('That bot no longer exists.');
  };
  raiseBudgetRef.current = (kwantId: string) => {
    const k = kwants.find((x) => x.id === kwantId);
    if (!k) return;
    requestBudgetFocus(kwantId);
    openAgentSettings(k, 'usage');
  };
  openQuestionRef.current = (kwantId: string) => {
    const q = latestOpenQuestion(questionsRef.current, kwantId);
    if (!q) return false;
    if (q.thread_id) openThread(q.kwant_id, q.thread_id);
    else openTarget({ channel_id: q.channel_id, kwant_id: q.channel_id ? null : q.kwant_id });
    if (q.message_id) setHighlightMessageId(q.message_id);
    return true;
  };
  openHumanStepRef.current = (kwantId: string) => {
    const st = latestOpenStep(humanStepsRef.current, kwantId);
    if (!st) return false;
    if (st.thread_id) openThread(st.kwant_id, st.thread_id);
    else openTarget({ channel_id: st.channel_id, kwant_id: st.channel_id ? null : st.kwant_id });
    if (st.message_id) setHighlightMessageId(st.message_id);
    return true;
  };
  openSkillsRef.current = (kwantId: string) => {
    const k = kwants.find((x) => x.id === kwantId);
    if (k) openAgentSettings(k, 'skills');
  };

  /** A toast in the one host (toastStore). Only for things that aren't on screen; a failure gets tone `bad` and its
   *  words from plainError, never raw server text. */
  const pushToast = (title: string, detail?: string, tone: ToastTone = 'info', key?: string) => {
    showToast({ title, detail, tone, key });
  };
  /** A failure toast in plain words (plainWords.ts); the raw server text never shows in a toast. */
  const failToast = (err: unknown, ctx: PlainContext, key: string) => {
    const p = plainError(err, { ...ctx, surface: 'toast' });
    if (p.raw) console.warn(`[${key}]`, p.raw);
    pushToast(p.head, p.why, p.tone, key);
  };

  /** Sets one message's reaction wherever it is shown: every cached chat and the open history window. */
  const applyReaction = (messageId: string, reaction: Reaction | null) => {
    const patch = (list: ChatMessage[]) =>
      list.some((m) => m.id === messageId) ? list.map((m) => (m.id === messageId ? { ...m, reaction } : m)) : list;
    for (const ctx of Object.keys(messagesCacheRef.current)) {
      const list = messagesCacheRef.current[ctx];
      const next = patch(list);
      if (next !== list) {
        messagesCacheRef.current[ctx] = next;
        if (ctx === openCtxRef.current) setMessages(next);
      }
    }
    setHistoryWindow((w) => {
      if (!w) return w;
      const next = patch(w.messages);
      return next === w.messages ? w : { ...w, messages: next };
    });
  };
  applyReactionRef.current = applyReaction;

  /**
   * Shows the new reaction at once; if the save fails, puts the old one back (ChatView says so).
   * A thumb on the bot's newest question is the person's yes or no: the server starts a turn, and the
   * chat shows the bot working exactly as after a send.
   */
  const handleReact = async (msg: ChatMessage, reaction: Reaction | null): Promise<ReactResult> => {
    const before = reactionOf(msg.reaction);
    applyReaction(msg.id, reaction);
    try {
      const saved = await saveReaction(fetch, msg.id, reaction);
      if (saved.reaction !== reaction) applyReaction(msg.id, saved.reaction);
      if (saved.answered) {
        const ctx = messageContextId(msg) ?? openCtxRef.current;
        if (ctx) {
          haptic('tap');
          streamingContextIdRef.current = ctx;
          if (!(ctx in liveRef.current)) {
            streamsRef.current[ctx] = { text: '', thinking: '' };
            if (ctx === openCtxRef.current) {
              streamStore.show({ text: '', thinking: '' });
            }
          }
          markLive(ctx, senderLabel(msg.sender_role, msg.sender_id, liveRef.current[ctx] || 'Bot', msg.meta));
        }
      }
      return { ok: true, answered: saved.answered };
    } catch (err) {
      applyReaction(msg.id, before);
      haptic('warning');
      return { ok: false, answered: false, error: err instanceof Error ? err.message : undefined };
    }
  };

  /** Opens one of a bot's threads (from the thread list, a delegation card or a badge). */
  const openThread = (kwantId: string, threadId: string) => {
    const kwant = kwants.find((k) => k.id === kwantId);
    if (!kwant) {
      pushToast('That bot no longer exists.');
      return;
    }
    knownThreadsRef.current.add(threadId);
    setPage('chat');
    if (selectedIdRef.current !== kwant.id || isChannelRef.current) handleSelectKwant(kwant);
    else playSfx('click');
    setOpenThreadId(threadId);
    if (threadsByKwantRef.current[kwantId] === undefined) loadThreads(kwantId);
  };

  /**
   * 0.8.1 F6: shows one of a bot's conversations a link or notification names. When kwant doesn't
   * know it yet, asks the server (archived ones included); if it is gone, the bot's direct chat
   * shows instead, with a line saying so, never an empty pane.
   */
  function openThreadChecked(kwantId: string, threadId: string) {
    const known = knownThreadsRef.current.has(threadId);
    knownThreadsRef.current.add(threadId);
    setOpenThreadId(threadId);
    if (known) return;
    threadsApi.list(kwantId, true).then((list) => {
      rememberThreads(list);
      if (list.some((t) => t.id === threadId)) return;
      knownThreadsRef.current.delete(threadId);
      setOpenThreadId((cur) => (cur === threadId ? null : cur));
      pushToast('That conversation no longer exists, so here is the direct chat.');
    }, () => undefined);
  }

  /** 0.8.1 F6: opens the chat a notification names, at its card; false when neither it nor the bot exists. */
  const openPlace = (n: NotifiedChat): boolean => {
    const place = notifiedPlace(n, {
      channel: (id) => channels.some((c) => c.id === id),
      kwant: (id) => kwants.some((k) => k.id === id),
    });
    if (place.kind === 'gone') {
      pushToast('That chat no longer exists.');
      return false;
    }
    if (place.kind === 'thread') {
      const kwant = kwants.find((k) => k.id === place.kwant_id)!;
      setPage('chat');
      setPhoneView('chat');
      if (selectedIdRef.current !== kwant.id || isChannelRef.current) handleSelectKwant(kwant);
      openThreadChecked(place.kwant_id, place.thread_id);
    } else {
      // A gone channel lands in the bot's direct chat: say so
      if (n.channel_id && !place.target.channel_id) pushToast('That chat no longer exists, so here is the direct chat.');
      openTarget(place.target);
      setPage('chat');
    }
    if (n.card_id) setHighlightMessageId(n.card_id);
    return true;
  };
  openPlaceRef.current = openPlace;

  // 22i: whether the last open came from the keyboard (Enter or Space), so a row's open focuses the strip.
  const keyboardOpenRef = useRef(false);
  useEffect(() => {
    const key = (e: KeyboardEvent) => {
      if (e.key === 'Enter' || e.key === ' ') keyboardOpenRef.current = true;
    };
    const pointer = () => {
      keyboardOpenRef.current = false;
    };
    window.addEventListener('keydown', key, true);
    window.addEventListener('pointerdown', pointer, true);
    return () => {
      window.removeEventListener('keydown', key, true);
      window.removeEventListener('pointerdown', pointer, true);
    };
  }, []);
  const [stripFocusKey, setStripFocusKey] = useState(0);
  // The question a tapped card or row named, for the strip to open on. It lasts one render, the one that opens the chat:
  // so it counts once, the same card works again, and nothing waits for a later chat.
  const [stripOpensOn, setStripOpensOn] = useState<string | null>(null);
  useEffect(() => {
    if (stripOpensOn !== null) setStripOpensOn(null);
  }, [stripOpensOn]);
  // The messages the chat shows now (the latest page, or a history window), and the pending landing.
  const shownMessagesRef = useRef<ChatMessage[]>([]);
  const highlightRef = useRef<string | null>(null);
  highlightRef.current = highlightMessageId;

  /**
   * 22i: scrolls to an ask's card or message in the chat on screen and rings it (design.md §1). Loads the
   * messages around it when it is older than the latest page. False when it can't be found, or (quiet,
   * when stepping) isn't already rendered. `done`: looked at once those messages are in, true when they aren't needed any more.
   */
  const findAsk = async (item: AwayItem, quiet = false, done?: () => boolean): Promise<boolean> => {
    const t = awayLanding(item);
    const focus = t.focus;
    if (!focus) return false;
    const ring = () => {
      setRingId(focus);
      setHighlightMessageId(focus);
      return true;
    };
    if (t.focusKind === 'approval') return document.querySelector(`[data-approval-card="${CSS.escape(focus)}"]`) ? ring() : false;
    if (shownMessagesRef.current.some((m) => m.id === focus)) return ring();
    if (quiet) return false;
    // 22x: a thread too (its route takes `around`); the window shows only while that chat is open.
    const w = await loadAskWindow<ChatMessage>(t, focus);
    if (done?.()) return true;
    if (!w || openCtxRef.current !== w.ctx) return false;
    setHistoryWindow(w);
    return ring();
  };

  /** 22i: where an away item lands: its exact chat, and its own message or card to ring there. */
  const awayLanding = (item: AwayItem) =>
    askOpenTarget(item, {
      questionMessage: (id) => questionsRef.current[id]?.message_id,
      stepMessage: (id) => humanStepsRef.current[id]?.message_id,
    });
  /** Opens the thread, channel or direct chat an away item links to, scrolled to its ask and ringed. */
  const openAwayItem = (item: AwayItem) => {
    // 0.9.0 P1: a watch item opens its mission's report on the board, where the needs-you line is.
    if (item.kind === 'watch' && item.mission_id) {
      setPendingMissionId(item.mission_id);
      setPendingWatchReport(true);
      showPage('board');
      return;
    }
    const t = awayLanding(item);
    // 0.8.1 F6: the same opener as a notification's tap, so a gone chat lands in the bot's 1:1. 22i:
    // every kind names its message (a question's or browser step's card, a stopped reply's notice),
    // not only approvals, and the landing gets the ring.
    if (!openPlace({ channel_id: t.channel_id, kwant_id: t.kwant_id, thread_id: t.thread_id, card_id: t.focus })) return;
    setRingId(t.focus);
    setStripOpensOn(item.id);
    // Enter on a row: focus goes to the strip, so a screen reader reads the ask and Tab reaches its button.
    if (keyboardOpenRef.current) setStripFocusKey((k) => k + 1);
    // Older than the latest page: once the chat has loaded, load the messages around it and ring it. Not
    // found at all: no toast and no scroll, the strip is the landing (design.md §1).
    const focus = t.focus;
    if (!focus || t.focusKind === 'approval') return;
    // The chat's own messages can come while those load: then the message is ringed already, and showing the older window
    // would swap the chat, ring it again and pull a reader back.
    const landed = () => highlightRef.current !== focus || shownMessagesRef.current.some((m) => m.id === focus);
    window.setTimeout(() => {
      if (landed()) return;
      void findAsk(item, false, landed).then((found) => {
        if (found) return;
        setHighlightMessageId((h) => (h === focus ? null : h));
        setRingId((r) => (r === focus ? null : r));
      });
    }, 700);
  };
  /** df6b: "Open the approval ›" on a Building card: the lead's Needs-you card (its away item's id is the gate id),
   * else the team chat. */
  const openChangeApproval = (change: { gate_id: string | null; team_id: string }) => {
    const item = change.gate_id ? awayItems.find((i) => i.id === change.gate_id) : undefined;
    if (item) return openAwayItem(item);
    const team = teams.find((t) => t.id === change.team_id);
    const chan = team ? teamChannelOf(channels, team) : null;
    if (!chan || !openTarget({ channel_id: chan.id, kwant_id: null })) return pushToast('That team chat is gone.');
    setPage('chat');
  };
  /** 0.8.0 B3: a pre-push Inbox item opens the bot's chat at its card. */
  const openPrepush = (card: PrepushCardData) => {
    const c = liveCard(card, prepush.cards); // a replaced card opens the push that counts
    if (!openTarget({ channel_id: null, kwant_id: c.kwant_id })) return pushToast('That bot no longer exists.');
    setPage('chat');
    window.setTimeout(() => {
      const el = document.getElementById(`prepush-${c.id}`);
      el?.scrollIntoView?.({ block: 'center' });
      // 0.8.1 F3: a short ring so the eye finds the card it landed on (none under reduced motion, in CSS).
      if (el) {
        el.classList.remove('kw-prepush-flash');
        void el.offsetWidth;
        el.classList.add('kw-prepush-flash');
        window.setTimeout(() => el.classList.remove('kw-prepush-flash'), 1300);
      }
    }, 250);
  };
  // 0.8.1 F3: a team chat's pointer line opens the bot's 1:1; on a phone, back returns to that team chat.
  const openPrepushFromTeam = (c: PrepushCardData) => {
    const from = isChannelRef.current ? selectedIdRef.current : null;
    openPrepush(c);
    prepushReturnRef.current = from ? { channel: from, kwant: liveCard(c, prepush.cards).kwant_id } : null;
  };
  const phoneBackFromChat = () => {
    const r = prepushReturnRef.current;
    prepushReturnRef.current = null;
    if (r && !isChannelRef.current && selectedIdRef.current === r.kwant && !openThreadId && openTarget({ channel_id: r.channel, kwant_id: null })) return;
    setPhoneView('list');
  };
  // The card call first; a 409 means the card moved on, so fetch it again (Rigel QA 1). Then the
  // chat message: if only that fails, say the change applied (Ada Later 7).
  // 0.9.7 prepush-grant: the Inbox item goes the moment the person presses, before the server answers;
  // it comes back only if the press didn't apply.
  // prepush-friction d: the message is written from the card the press answered with (kwant may have pushed it).
  const prepushAct = async (c: PrepushCardData, act: () => Promise<PrepushCardData>, messageFor: (after: PrepushCardData) => string) => {
    prepush.setActed(c.id, true);
    let message: string;
    try {
      const after = await act();
      prepush.put(after);
      message = messageFor(after);
    } catch (e) {
      prepush.setActed(c.id, false);
      if (e instanceof DevModeError && e.status === 409) void prepush.refresh(c.id);
      throw e;
    }
    let sent: boolean | string = false;
    try {
      // errors-once IR-03: quiet, since the card says it on its own line, with its one Send again.
      sent = await handleSendMessage(message, [], { quiet: true });
    } catch {
      sent = false;
    }
    if (sent !== true) throw new DevModeError(prepushMessageNotSent(kwantNames[c.kwant_id] || 'the bot'), 0, 'message_not_sent', message);
  };
  const prepushOverride = (c: PrepushCardData, reason: string) => prepushAct(c, () => prepushApi.override(c.id, reason), overrideMessage);

  const openDirectChat = () => {
    if (!openThreadId) return;
    setOpenThreadId(null);
    playSfx('click');
  };

  const errText = (err: unknown) => (err instanceof Error ? err.message : 'Something went wrong.');
  /** The server's own `error` text, e.g. why a team name isn't allowed. */
  const serverError = async (res: Response): Promise<string | null> => {
    try {
      const body = await res.clone().json();
      const text = typeof body?.error === 'string' ? body.error.trim() : '';
      // The server writes lowercase fragments ("a team called x already exists…"); the UI shows sentences.
      return text ? text[0].toUpperCase() + text.slice(1) : null;
    } catch {
      return null;
    }
  };

  const handleNewThread = async (): Promise<string | void> => {
    const kwantId = selectedIdRef.current;
    try {
      const t = await threadsApi.create(kwantId);
      knownThreadsRef.current.add(t.id);
      messagesCacheRef.current[t.id] = [];
      setThreadsByKwant((prev) => ({ ...prev, [kwantId]: upsertThread(prev[kwantId], t) }));
      if (selectedIdRef.current === kwantId) setOpenThreadId(t.id);
    } catch (err) {
      return `Couldn't start a conversation: ${errText(err)}`;
    }
  };

  // Continue in a new chat from here (continueChat.ts). A 403 means this session is a bot's: the item hides.
  const [botSession, setBotSession] = useState(false);
  const [focusComposerKey, setFocusComposerKey] = useState(0);
  const handleContinueFrom = async (msg: ChatMessage): Promise<string | void> => {
    const kwantId = selectedIdRef.current;
    try {
      const t = await continueChatApi.fromMessage<Thread>(msg.id, personFetch);
      knownThreadsRef.current.add(t.id);
      setThreadsByKwant((prev) => ({ ...prev, [t.kwant_id]: upsertThread(prev[t.kwant_id], t) }));
      if (selectedIdRef.current !== kwantId || isChannelRef.current) return;
      setOpenThreadId(t.id);
      setFocusComposerKey((n) => n + 1);
      playSfx('click');
    } catch (err) {
      if (err instanceof PersonCancelledError) return err.message;
      if (err instanceof ContinueError && err.status === 403) setBotSession(true);
      return continueErrorLine(err);
    }
  };

  /** Stops a thread's work: its delegation when one is open (so the lead hears), else its turns. */
  const handleStopThread = async (t: Thread): Promise<string | void> => {
    const d = t.delegation ? delegationsRef.current[t.delegation.id] ?? t.delegation : null;
    try {
      if (d && (d.status === 'queued' || d.status === 'running')) {
        const next = await threadsApi.cancelDelegation(d.id);
        noteLiveDelegation(next.id);
        setDelegations((prev) => ({ ...prev, [next.id]: next }));
      } else {
        await threadsApi.cancel(t.id);
      }
    } catch (err) {
      return `Couldn't stop it: ${errText(err)}`;
    }
  };

  const handleArchiveThread = async (t: Thread, archived: boolean): Promise<string | void> => {
    try {
      const next = await threadsApi.patch(t.id, { archived });
      setThreadsByKwant((prev) => ({ ...prev, [next.kwant_id]: upsertThread(prev[next.kwant_id], next, 'archived') }));
      if (archived && openThreadId === t.id) {
        setOpenThreadId(null);
        pushToast(`Archived “${next.title}”`, 'Find it under Archived in the conversation list.', 'ok');
      }
    } catch (err) {
      return `Couldn't ${archived ? 'archive' : 'unarchive'} it: ${errText(err)}`;
    }
  };

  const handleRenameThread = async (t: Thread, title: string): Promise<string | void> => {
    try {
      const next = await threadsApi.patch(t.id, { title });
      setThreadsByKwant((prev) => ({ ...prev, [next.kwant_id]: upsertThread(prev[next.kwant_id], next, 'title') }));
    } catch (err) {
      // The same tap can leave the conversation (Direct chat, Archive); its bar can't say it then.
      if (openThreadIdRef.current !== t.id) return failToast(err, { what: `rename “${t.title}”`, unchanged: 'It keeps its old name.' }, 'rename-thread');
      return `Couldn't rename it: ${errText(err)}`;
    }
  };

  const handleCancelDelegation = async (id: string): Promise<string | void> => {
    try {
      const next = await threadsApi.cancelDelegation(id);
      noteLiveDelegation(next.id);
      setDelegations((prev) => ({ ...prev, [next.id]: next }));
    } catch (err) {
      return `Couldn't stop it: ${errText(err)}`;
    }
  };

  const handleAnswerQuestion = async (id: string, answer: Answer): Promise<AnswerOutcome> => {
    haptic('tap');
    try {
      const { question } = await questionsApi.answer(id, answer);
      setQuestions((prev) => applyQuestion(prev, question));
      if (question.status === 'open') return { stillOpen: true };
    } catch (err) {
      // Answered from another tab, dismissed, or its turn was stopped: show what happened.
      try {
        const { question } = await questionsApi.get(id);
        setQuestions((prev) => applyQuestion(prev, question));
        if (question.status === 'answered') return 'This was already answered.';
        if (question.status === 'cancelled') return 'This question was closed.';
      } catch {
        // keep the first error
      }
      haptic('warning');
      // Still open, only "don't ask again" couldn't be saved: the server's words say what to do
      return standingYesRefused(err) ?? `Couldn't send your answer: ${errText(err)}`;
    }
  };
  const handleDismissQuestion = async (id: string): Promise<string | void> => {
    try {
      const q = await questionsApi.cancel(id);
      setQuestions((prev) => applyQuestion(prev, q));
    } catch (err) {
      return `Couldn't skip it: ${errText(err)}`;
    }
  };
  // archived-channel-quiet: an ask still open in an archived channel reads as closed, with nothing to press.
  const openChannel = isChannel ? channels.find((c) => c.id === selectedId) : undefined;
  const readOnlyChat = isArchivedChannel(openChannel);
  // D1: after a reload only open questions are loaded, so an archived chat reads its cancelled ones (with when they
  // closed) to tell the archive's close from a skip.
  const archivedOpenId = readOnlyChat ? openChannel?.id : undefined;
  useEffect(() => {
    if (!archivedOpenId) return;
    let live = true;
    questionsApi.listCancelledIn(archivedOpenId).then((list) => {
      if (live) setQuestions((prev) => list.reduce(applyQuestion, prev));
    }, () => undefined);
    return () => {
      live = false;
    };
  }, [archivedOpenId]);
  const closedAsk = (msg: ChatMessage, flash: boolean, text: string) => (
    <ArchivedAsk messageId={msg.id} from={kwantName(msg.sender_id) ?? (msg.sender_id && msg.sender_id.length <= 20 ? msg.sender_id : 'kwant')} text={text} flash={flash} />
  );
  const renderQuestion = (msg: ChatMessage, meta: QuestionMeta, flash: boolean) => {
    const q = questionView(meta, questions[meta.question_id]);
    // D1: closed by the archive, also after a Restore; by time when it has no reason (older).
    if (q.status === 'cancelled' && q.closed_reason === 'channel_archived') return closedAsk(msg, flash, meta.question);
    if (readOnlyChat) {
      if (q.status === 'open' || closedByArchive(openChannel, q.status, questions[meta.question_id]?.answered_at)) return closedAsk(msg, flash, meta.question);
    }
    const live = questions[meta.question_id];
    const turnId = live?.turn_id;
    const name = live ? kwantName(live.kwant_id) : undefined;
    return (
      <QuestionCard
        meta={meta}
        messageId={msg.id}
        kwantName={name ?? (msg.sender_id && msg.sender_id.length <= 20 ? msg.sender_id : chatTitle)}
        kwantId={live?.kwant_id}
        live={live}
        waiting={!!turnId && !!turns[turnId]}
        onAnswer={handleAnswerQuestion}
        onDismiss={handleDismissQuestion}
        flash={flash}
      />
    );
  };

  /** Done or Skip on a browser step. A 409 means it was answered elsewhere: show how it ended. */
  const answerHumanStep = async (id: string, which: 'done' | 'decline'): Promise<string | void> => {
    haptic('tap');
    try {
      const { step } = await (which === 'done' ? humanStepsApi.done(id) : humanStepsApi.decline(id));
      setHumanSteps((prev) => applyHumanStep(prev, step));
      if (which === 'done') haptic('success');
    } catch (err) {
      try {
        const { step } = await humanStepsApi.get(id);
        setHumanSteps((prev) => applyHumanStep(prev, step));
        const closed = closedStepText(step.status, which, kwantName(step.kwant_id) ?? 'the bot');
        if (closed !== undefined) return closed ?? undefined;
      } catch {
        // keep the first error
      }
      haptic('warning');
      return `Couldn't send that: ${errText(err)}`;
    }
  };
  const renderHumanStep = (msg: ChatMessage, meta: HumanStepMeta, flash: boolean) => {
    if (readOnlyChat && humanStepView(meta, humanSteps[meta.human_step_id]).status === 'open') return closedAsk(msg, flash, msg.text);
    const st = humanSteps[meta.human_step_id];
    const turnId = st?.turn_id;
    const name = st ? kwantName(st.kwant_id) : undefined;
    return (
      <HumanStepCard
        meta={meta}
        messageId={msg.id}
        kwantName={name ?? (msg.sender_id && msg.sender_id.length <= 20 ? msg.sender_id : chatTitle)}
        kwantId={st?.kwant_id}
        live={st}
        waiting={!!turnId && !!turns[turnId]}
        onOpenBrowser={(_target, solve, page) => {
          pickPage(page);
          setIsVmPaneOpen(true);
          if (solve) {
            setSolveRequest((v) => v + 1);
            haptic('tap');
          }
          playSfx('click');
        }}
        onOpenTools={openToolsAt}
        onDone={(id) => answerHumanStep(id, 'done')}
        onSkip={(id) => answerHumanStep(id, 'decline')}
        flash={flash}
      />
    );
  };

  const showSuggestion = (sg: Suggestion) => setSuggestions((prev) => applySuggestion(prev, sg));
  const handleInstallSuggestion = async (id: string, body: { env?: Record<string, string>; headers?: Record<string, string> }) => {
    const { res, ...failed } = await sendSuggestion(suggestionsApi.install(id, body), showSuggestion);
    if (!res) return failed;
    showSuggestion(res.suggestion);
    // 34i: false too, so the card says Ready right away instead of an older list's "Removed".
    if (res.server?.id) setNeedsSignIn((prev) => ({ ...prev, [res.server.id]: !!res.oauth_required }));
    return {};
  };
  const handleDismissSuggestion = (id: string) => sayNotNow(id, showSuggestion);
  // 34h: the flow lives in mcp.ts (signInToServer), shared with the Connections row's "Sign in again".
  const handleSuggestionSignIn = async (serverId: string): Promise<SuggestionSignInResult> => {
    const result = await signInToServer(serverId);
    if (result === undefined) setNeedsSignIn((prev) => ({ ...prev, [serverId]: false }));
    return result;
  };
  // 34i: the open chat shows installed tool suggestions, so their cards need the servers' real state; also around an older
  // message opened from search.
  const cardsHere = historyWindow?.ctx === openCtx ? historyWindow.messages : messages;
  const installedHere = useMemo(() => chatInstalledServers(cardsHere, suggestions), [cardsHere, suggestions]);
  // Noted during render, before the read below, so that read is the newer one.
  useMemo(() => noteInstalledServers(heardInstalledRef.current, installedHere, suggestions, () => ++serverSeqRef.current), [installedHere, suggestions]);
  // Once per opened chat, again when Settings or the tools window closes, when a tool is installed here or in another window,
  // and after a card sign-in. No polling.
  // A failed list keeps what the card had: an error never shows "Removed".
  useEffect(() => {
    if (!installedHere) return;
    const seq = ++serverSeqRef.current;
    fetchServerStates(seq)
      .then((r) => setServerStates((prev) => (prev && prev.seq > r.seq ? prev : r)))
      .catch(() => {});
  }, [installedHere, openCtx, settingsClosedCount, toolsRefresh, needsSignIn]);
  const renderMcpSuggestion = (msg: ChatMessage, meta: SuggestionMeta, flash: boolean) => {
    if (readOnlyChat && ['pending', 'installing'].includes(suggestionView(meta, suggestions[meta.suggestion_id]).status)) return closedAsk(msg, flash, msg.text);
    const live = suggestions[meta.suggestion_id];
    const owner = live?.kwant_id ?? meta.kwant_id ?? undefined;
    const name = kwantName(owner);
    const serverId = live?.server_id ?? meta.server_id;
    return (
      <McpSuggestionCard
        meta={meta}
        messageId={msg.id}
        kwantName={name ?? (msg.sender_id && msg.sender_id.length <= 20 ? msg.sender_id : chatTitle)}
        kwantId={owner}
        live={live}
        serverState={serverId ? suggestionServerState(serverId, serverStates, needsSignIn[serverId], needsSignInSeq, heardInstalledRef.current.get(serverId)) : undefined}
        onInstall={handleInstallSuggestion}
        onDismiss={handleDismissSuggestion}
        onSignIn={handleSuggestionSignIn}
        flash={flash}
      />
    );
  };

  const renderConnectionSuggestion = (msg: ChatMessage, meta: ConnectionSuggestionMeta, flash: boolean) => {
    if (readOnlyChat) return closedAsk(msg, flash, msg.text);
    const name = kwantName(meta.kwant_id ?? undefined);
    return (
      <ConnectionSuggestionCard
        meta={meta}
        messageId={msg.id}
        kwantName={name ?? (msg.sender_id && msg.sender_id.length <= 20 ? msg.sender_id : chatTitle)}
        kwantId={meta.kwant_id ?? undefined}
        onOpenConnections={openConnectSheet}
        recheck={settingsClosedCount}
        flash={flash}
      />
    );
  };

  // A routine card's Edit or Pause: open Space settings → Routines at that routine.
  const handleOpenRoutine = (id: string, mode: RoutineFocus['mode']) => {
    setRoutineFocus({ id, mode, nonce: Date.now() });
    openSpaceSettings('routines');
  };
  openFailedRoutineRef.current = (n) =>
    openFailedRoutine(n, {
      routines: continuityApi.routines,
      openRoutines: () => openSpaceSettings('routines'),
      focusRoutine: (id, mode) => setRoutineFocus({ id, mode, nonce: Date.now() }),
    });
  // routine-row-opens-history: a chat routine row's History. A bot's chat (or its thread) matches by that bot plus the
  // name; a channel by the name among its routines. No match: Routines opens unfocused.
  const handleOpenRoutineHistory = (name: string) =>
    void openRoutineHistory(isChannel ? { channelId: currentChannel?.id ?? null } : { kwantId: currentKwant?.id ?? null }, name, {
      routines: continuityApi.routines,
      openRoutines: () => openSpaceSettings('routines'),
      focusRoutine: (id) => setRoutineFocus({ id, mode: 'history', nonce: Date.now() }),
    });
  const handleBotActionDecision = async (actionId: string, d: BotActionDecision): Promise<string | void> => {
    try {
      const a = d === 'undo' ? await botActionsApi.undo(actionId) : d === 'confirm' ? await botActionsApi.confirm(actionId) : await botActionsApi.decline(actionId);
      setBotActions((prev) => applyBotAction(prev, a));
      // U-1: an Undo from the history can remove a team and its chat; pick up the lists without a reload.
      if (d === 'undo') {
        refreshRoster();
        void syncChannelsAfterUndo();
      }
      playSfx('click');
    } catch (err) {
      // Already decided elsewhere: pick up the real state so the card stops offering the button.
      if (err instanceof ApiError && err.status === 409) {
        // "The bot no longer exists": the bot list drops it and the card settles.
        setRosterFresh(false);
        refreshRoster();
        botActionsApi
          .list()
          .then((list) => setBotActions((prev) => list.reduce((m, a) => applyBotAction(m, a), prev)))
          .catch(() => {});
      }
      return decisionError(err, d === 'undo' ? 'undo it' : d === 'confirm' ? 'confirm it' : 'decline it');
    }
  };
  // kg6a: Set it all up, Undo all and Not now on a plan card; [I added it] on a yours step.
  const rereadPlan = (planId: string) =>
    botPlansApi
      .get(planId)
      .then((card) => setBotPlans((prev) => applyBotPlan(prev, card)))
      .catch(() => {});
  const handleBotPlan = async (planId: string, act: PlanAct): Promise<PlanActOutcome> => {
    try {
      const reply = act === 'apply' ? await botPlansApi.apply(planId) : act === 'undo' ? await botPlansApi.undo(planId) : await botPlansApi.decline(planId);
      setBotPlans((prev) => applyBotPlan(prev, planOf(reply)));
      if (act !== 'decline') {
        // A plan can add or remove bots, teams and channels: pick up the lists without a reload.
        refreshRoster();
        void syncChannelsAfterUndo();
      }
      playSfx('click');
      return { results: planResults(reply) };
    } catch (err) {
      // Undo all after a newer change: the button stays, and the server's line says why.
      if (act === 'undo' && isUndoConflict(err)) return { conflict: (err as Error).message };
      // A double tap or another tab got there first: read the plan again, quietly.
      if (err instanceof ApiError && err.status === 409) {
        void rereadPlan(planId);
        return;
      }
      if (err instanceof PersonCancelledError) return { error: err.message };
      const why = err instanceof Error && err.message ? err.message.replace(/[.!]+$/, '') : 'something went wrong';
      return { error: `I couldn’t finish: ${why}. Nothing else changed.` };
    }
  };
  const handlePlanStepDone = async (planId: string, step: number): Promise<string | void> => {
    try {
      const card = await botPlansApi.stepDone(planId, step);
      setBotPlans((prev) => applyBotPlan(prev, card));
      playSfx('click');
    } catch (err) {
      if (err instanceof ApiError && err.status === 409) {
        void rereadPlan(planId);
        return;
      }
      if (err instanceof PersonCancelledError) return err.message;
      const why = err instanceof Error && err.message ? err.message.replace(/[.!]+$/, '') : 'something went wrong';
      return `I couldn’t finish: ${why}. Nothing else changed.`;
    }
  };
  const refreshHires = () =>
    hiresApi
      .list()
      .then((list) => setHires((prev) => list.reduce((m, h) => applyHire(m, h), prev)))
      .catch(() => {});
  const handleHireDecision = async (hire: HireMeta, d: HireDecision): Promise<string | void> => {
    try {
      if (d === 'undo') {
        if (!hire.action_id) return 'Couldn’t undo it: this hire has nothing to undo.';
        await botActionsApi.undo(hire.action_id);
        refreshHires();
      } else {
        const h = d === 'deny' ? await hiresApi.deny(hire.hire_id) : await hiresApi.accept(hire.hire_id, d === 'always_accept');
        setHires((prev) => applyHire(prev, h));
      }
      window.dispatchEvent(new Event('kwnt:hire-updated'));
      playSfx('click');
    } catch (err) {
      if (err instanceof ApiError && err.status === 409) {
        refreshHires();
        setRosterFresh(false);
        refreshRoster();
      }
      return decisionError(err, d === 'deny' ? 'say no' : d === 'undo' ? 'undo the hire' : 'hire it');
    }
  };
  const renderWatchReport = (msg: ChatMessage, meta: WatchMeta, flash: boolean) => (
    <WatchChatMessage
      report={meta.report}
      failed={meta.failed}
      fallbackText={msg.text}
      watcherName={kwantName(msg.sender_id) ?? chatTitle}
      watcherId={msg.sender_id}
      at={msg.created_at ?? null}
      messageId={msg.id}
      flash={flash}
      onSeeClaims={
        meta.missionId
          ? () => {
              setPendingMissionId(meta.missionId);
              setPendingWatchReport(true);
              showPage('board');
            }
          : undefined
      }
    />
  );
  const renderBotAction = (msg: ChatMessage, meta: BotActionMeta, flash: boolean) => {
    if (readOnlyChat && botActionView(meta, botActions[meta.action_id]).status === 'pending') return closedAsk(msg, flash, msg.text);
    const owner = meta.kwant_id ?? undefined;
    return (
      <BotActionCard
        meta={meta}
        messageId={msg.id}
        kwantName={kwantName(owner) ?? (msg.sender_id && msg.sender_id.length <= 20 ? msg.sender_id : chatTitle)}
        kwantId={owner}
        live={botActions[meta.action_id]}
        onDecide={handleBotActionDecision}
        onOpenRoutine={handleOpenRoutine}
        flash={flash}
        botIds={botIds}
      />
    );
  };
  const renderBotPlan = (msg: ChatMessage, meta: BotPlanMeta, flash: boolean) => {
    if (readOnlyChat && botPlanView(meta, botPlans[meta.plan_id]).status === 'proposed') return closedAsk(msg, flash, msg.text);
    const owner = meta.kwant_id ?? undefined;
    return (
      <PlanCard
        meta={meta}
        messageId={msg.id}
        kwantName={kwantName(owner) ?? (msg.sender_id && msg.sender_id.length <= 20 ? msg.sender_id : chatTitle)}
        kwantId={owner}
        live={botPlans[meta.plan_id]}
        onAct={handleBotPlan}
        onStepDone={handlePlanStepDone}
        onChange={askAbout}
        flash={flash}
      />
    );
  };
  const renderHire = (msg: ChatMessage, meta: HireMeta, flash: boolean) => {
    if (readOnlyChat && hireView(meta, hires[meta.hire_id]).status === 'pending') return closedAsk(msg, flash, msg.text);
    const owner = meta.kwant_id ?? undefined;
    return (
      <HireCard
        meta={meta}
        messageId={msg.id}
        kwantName={meta.proposer_name || kwantName(owner) || chatTitle}
        kwantId={owner}
        live={hires[meta.hire_id]}
        onDecide={handleHireDecision}
        flash={flash}
        botIds={botIds}
      />
    );
  };

  const renderRouteChoice = (msg: ChatMessage, meta: RouteChoiceMeta, flash: boolean, question?: string) =>
    readOnlyChat && routeChoiceView(meta, routeChoices[meta.route_choice_id]).status === 'open' ? closedAsk(msg, flash, msg.text) : (
    <RouteChoiceCard
      meta={meta}
      messageId={msg.id}
      live={routeChoices[meta.route_choice_id]}
      question={question}
      flash={flash}
      onResolve={async (id, pick) => {
        haptic('tap');
        const r = await resolveRouteChoice(id, pick);
        if (r.kind === 'error') haptic('warning');
        return r;
      }}
    />
  );

  /** "Wrong bot?": teach routing that this message is the other bot's, then ask that bot now. */
  const handleSendToOtherBot = async (question: ChatMessage, kwantId: string): Promise<string | void> => {
    haptic('tap');
    const err = await correctRoute(question.id, kwantId);
    if (err) {
      haptic('warning');
      return err;
    }
    const name = kwants.find((k) => k.id === kwantId)?.name;
    if (!name) return 'That bot is gone.';
    const handle = mentionHandle(name);
    if (!(await handleSendMessage(`@${handle} ${question.text}`))) return `Saved: ${name} answers these from now on. It wasn’t asked this time, so send it again with @${handle}.`;
  };

  const renderDelegation = (msg: ChatMessage, meta: DelegationMeta, flash: boolean, reasonBelow: boolean) => {
    const queued = turnsIn(turns, meta.thread_id).find((t) => t.state === 'queued');
    // 32j: a teammate blocked on the person's OK or answer says so here, not "working on it",
    // naming the approval's action in the approval card's own words; one a usage limit holds
    // says when it's back (limit-wait-says-so).
    const ask = delegationWaitingApproval(meta, pendingApprovals);
    const live = delegations[meta.delegation_id];
    return (
      <DelegationCard
        meta={meta}
        text={msg.text}
        messageId={msg.id}
        live={live}
        queuePos={queued ? queuePosition(turns, queued.turn_id) : null}
        waiting={delegationWaiting(meta, pendingApprovals, questions, live)}
        waitingAction={ask ? approvalAction(ask) : null}
        reasonBelow={reasonBelow}
        onOpenThread={(m) => openThread(m.specialist_id, m.thread_id)}
        onCancel={handleCancelDelegation}
        flash={flash}
      />
    );
  };

  // Search result picked: open its chat (33i: or its thread) and scroll to the message, loading the
  // messages around it when it's older than the latest page.
  const handleJump = async (hit: SearchHit) => {
    const route = jumpRoute(hit);
    if (route?.kind === 'thread') {
      if (!kwants.some((k) => k.id === route.kwant_id)) {
        pushToast('That chat no longer exists.');
        return;
      }
      openThread(route.kwant_id, route.thread_id);
      setPhoneView('chat');
    } else if (!route || !openTarget(hit)) {
      pushToast('That chat no longer exists.');
      return;
    }
    const { ctx } = route;
    const what = route.kind === 'thread' ? 'conversation' : 'chat';
    try {
      const res = await fetch(route.latest);
      if (!res.ok) throw new Error(`HTTP ${res.status}`);
      // 33k: the latest page joins the earlier pages already loaded (keepEarlier caches it); 33i: by the route's ctx.
      const data = keepEarlier(ctx, await res.json());
      if (openCtxRef.current === ctx) setMessages(data);
      if (data.some((m) => m.id === hit.message_id)) {
        setHistoryWindow(null);
        setHighlightMessageId(hit.message_id);
        return;
      }
      const around = await fetch(route.around);
      if (around.status === 404) {
        pushToast(`Opened the ${what}`, 'That message is no longer there.');
        return;
      }
      if (!around.ok) throw new Error(`HTTP ${around.status}`);
      const older: ChatMessage[] = await around.json();
      if (openCtxRef.current !== ctx) return;
      // An older server's thread route ignores `around`: no window without the message in it.
      if (!older.some((m) => m.id === hit.message_id)) {
        pushToast(`Opened the ${what}`, 'That message is no longer there.');
        return;
      }
      setHistoryWindow({ ctx, messages: older });
      setHighlightMessageId(hit.message_id);
    } catch {
      pushToast(`Couldn’t load that ${what}.`, undefined, 'bad');
    }
  };

  // #1812: every search pick goes through openSearchPick, so a chat or message picked from Settings closes Settings.
  const searchPickTo = {
    settingsOpen: !!spaceSettingsTab,
    closeSettings: closeSpaceSettings,
    openPlace: (t: PlaceTarget) => {
      if (t.kind === 'bot') handleSelectKwant(t.kwant);
      else if (t.kind === 'team') handleSelectTeam(t.team);
      else if (t.kind === 'channel') handleSelectChannel(t.channel);
      else {
        // Like the sidebar's Routines row: no card's Edit or Pause focus carries over.
        setRoutineFocus(null);
        applyViewRef.current(t.page.view);
      }
    },
    jump: (hit: SearchHit) => void handleJump(hit),
  };

  /** 0.9.5 F: a done item's Open in chat, and a routine run's History row: the chat, at the answer. */
  // 26d: a waiting routine run's "Open the card" lands on its approval card in the routine's chat.
  const openRunCard = (n: NotifiedChat) => {
    if (spaceSettingsTab) closeSpaceSettings();
    openPlace(n);
  };

  /** cb5b: a watchdog row's Open: its chat, at its message when the bot has posted there (as a run result opens). */
  const openWatchdogFinding = (t: WatchdogOpenTarget) => {
    if (spaceSettingsTab) closeSpaceSettings();
    if (t.kind === 'thread') {
      openThread(t.bot_id, t.id);
      return;
    }
    const channel_id = t.kind === 'channel' ? t.id : null;
    const kwant_id = t.kind === 'direct' ? t.id : null;
    setPage('chat');
    if (t.message_id) {
      void handleJump({ message_id: t.message_id, channel_id, channel_name: null, kwant_id, author: '', snippet: '', created_at: null });
      return;
    }
    if (!openTarget({ channel_id, kwant_id })) pushToast('That chat is gone.');
  };

  const openRunResult = (t: MessageTarget) => {
    if (spaceSettingsTab) closeSpaceSettings();
    if (t.thread_id) {
      openThread(t.kwant_id, t.thread_id);
      return;
    }
    setPage('chat');
    void handleJump({ message_id: t.message_id, channel_id: t.channel_id, channel_name: null, kwant_id: t.kwant_id, author: '', snippet: '', created_at: null });
  };

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if ((e.metaKey || e.ctrlKey) && !e.altKey && !e.shiftKey && e.key.toLowerCase() === 'k') {
        e.preventDefault();
        setIsSearchOpen((v) => !v);
      }
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, []);

  const saveChannelInstructions = async (text: string): Promise<string | void> => {
    const channel = editingChannelInstructions;
    if (!channel) return;
    try {
      const updated = await continuityApi.setChannelInstructions(channel.id, text);
      setChannels((prev) => prev.map((c) => (c.id === channel.id ? { ...c, instructions: updated.instructions } : c)));
    } catch (err) {
      return err instanceof Error ? err.message : 'Could not save.';
    }
  };

  const saveKwantMcpServers = async (kwantId: string, serverIds: string[] | undefined): Promise<string | void> => {
    if (serverIds === undefined) return;
    const res = await fetch(`/api/kwants/${kwantId}/mcp-servers`, {
      method: 'PUT',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ server_ids: serverIds }),
    });
    if (!res.ok) return `Saved, but the tool servers couldn't be updated (HTTP ${res.status}).`;
  };

  const handleUpdateAgent = async (kwant: Kwant, agentData: AgentFormData): Promise<string | void> => {
    try {
      const { mcp_server_ids, ...kwantData } = agentData;
      const res = await fetch(`/api/kwants/${kwant.id}`, {
        method: 'PUT',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify(kwantData),
      });
      if (res.status === 409) return (await serverError(res)) ?? `Another bot in ${space.name} is already named "${agentData.name}".`;
      if (res.status === 400) return (await serverError(res)) ?? 'Check the name (no @) and that the account belongs to the chosen AI.';
      if (!res.ok) return (await serverError(res)) ?? `Couldn't save the bot (HTTP ${res.status}).`;

      const updated: Kwant = await res.json();
      setKwants((prev) => prev.map((k) => (k.id === updated.id ? updated : k)));
      if (updated.name !== kwant.name) {
        const rename = (list: ChatMessage[]) =>
          list.map((m) =>
            m.sender_role === 'kwant' && m.sender_id === kwant.name ? { ...m, sender_id: updated.name } : m,
          );
        for (const key of Object.keys(messagesCacheRef.current)) {
          messagesCacheRef.current[key] = rename(messagesCacheRef.current[key]);
        }
        setMessages((prev) => rename(prev));
      }
      const mcpError = await saveKwantMcpServers(updated.id, mcp_server_ids);
      if (mcpError) return mcpError;
      playSfx('click');
    } catch (err) {
      console.error('Failed updating bot:', err);
      return 'Could not reach the server.';
    }
  };

  // new-look-pickers (F): the big model picker saves what Edit bot's Model field saves, through the same route.
  // new-look-pickers (F): the big model picker saves the bot's model the way Edit bot does. PUT /api/kwants/:id needs
  // the editable fields (a missing soul would clear it), so they go back as they are, with the new preferred_model.
  // A Custom API pick pins its account; a pick in another family drops an account that belongs to the old one.
  const setBotModel = async (kwantId: string, value: string, accountId?: string) => {
    const k = kwants.find((x) => x.id === kwantId);
    if (!k) return;
    const pinned = k.profile_id ? profiles.find((p) => p.id === k.profile_id) : undefined;
    const profile_id = pinAfterPick(pinned?.engine, value, accountId);
    try {
      const res = await fetch(`/api/kwants/${kwantId}`, {
        method: 'PUT',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({
          name: k.name,
          title: k.title ?? '',
          persona_prompt: k.persona_prompt ?? '',
          soul: k.soul ?? '',
          avatar_sprite: k.avatar_sprite,
          preferred_model: value,
          ...(profile_id !== undefined ? { profile_id } : {}),
          // Back as it is, so a model change never turns Short prompt off.
          ...(k.prompt_mode ? { prompt_mode: k.prompt_mode } : {}),
        }),
      });
      if (!res.ok) {
        pushToast("Couldn't change the model", (await serverError(res)) ?? `HTTP ${res.status}`);
        return;
      }
      const updated: Kwant = await res.json();
      setKwants((prev) => prev.map((k) => (k.id === updated.id ? updated : k)));
      playSfx('click');
    } catch {
      pushToast("Couldn't change the model", 'Could not reach the server.');
    }
  };

  const handleCreateAgent = async (agentData: AgentFormData): Promise<string | void> => {
    try {
      const res = await fetch('/api/kwants', {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({
          name: agentData.name,
          title: agentData.title,
          persona_prompt: agentData.persona_prompt,
          soul: agentData.soul ?? '',
          avatar_sprite: agentData.avatar_sprite,
          driver_type: 'api',
          preferred_model: agentData.preferred_model,
          ...(agentData.profile_id !== undefined ? { profile_id: agentData.profile_id } : {}),
          ...(agentData.profile_failover !== undefined ? { profile_failover: agentData.profile_failover } : {}),
          ...(agentData.covers?.length ? { covers: agentData.covers } : {}),
          ...(agentData.avoids?.length ? { avoids: agentData.avoids } : {}),
          ...(agentData.prompt_mode ? { prompt_mode: agentData.prompt_mode } : {}),
          ...(agentData.memory_mode ? { memory_mode: agentData.memory_mode } : {}),
          ...(agentData.browser_mode ? { browser_mode: agentData.browser_mode } : {}),
        }),
      });

      if (res.ok) {
        const created: Kwant = await res.json();
        const team = newAgentTeam && (teams.find((t) => t.id === newAgentTeam.id) ?? newAgentTeam);
        const opens = afterNewBot({ botsBefore: kwants.length, inTeam: !!team });
        // Saved even when empty: switching every server off means none.
        const mcpError = await saveKwantMcpServers(created.id, agentData.mcp_server_ids);
        if (mcpError) console.error(mcpError);
        // The server makes #general with the space's first bot: read it before the checklist goes, so the
        // first bot lands in #general as the checklist says, with no blank pane in between.
        const readChannels = (): Promise<Channel[] | null> =>
          fetch('/api/channels')
            .then((r) => (r.ok ? r.json() : null))
            .then((c) => (Array.isArray(c) ? (normalizeChannels<Channel>(c) as Channel[]) : null))
            .catch(() => null);
        const fresh = opens === 'general' ? await readChannels() : null;
        setKwants((prev) => [...prev, created]);
        setIsNewAgentOpen(false);
        playSfx('fanfare');
        setNewAgentTeam(null);
        if (team) {
          const memberIds = memberIdsOf(team);
          await handleUpdateTeamMembers(team, [...memberIds.filter((id) => id !== created.id), created.id]);
          handleSelectTeam(team);
          return;
        }
        // Counts change either way (and #general appears in the space's details).
        onSpacesChanged();
        if (fresh) setChannels(fresh);
        else void readChannels().then((c) => c && setChannels(c));
        const general = fresh ? generalOf(fresh, space.general_channel_id) : null;
        if (general) {
          handleSelectChannel(general);
          return;
        }
        setSelectedId(created.id);
        selectedIdRef.current = created.id;
        setPhoneView('chat');
        setIsChannel(false);
        isChannelRef.current = false;
        setSelectedTeamId(null);
        messagesCacheRef.current[created.id] = [];
        setMessages([]);
        return;
      }
      if (res.status === 409) return (await serverError(res)) ?? `Another bot in ${space.name} is already named "${agentData.name}".`;
      if (res.status === 400) return (await serverError(res)) ?? 'Check the name (no @) and that the account belongs to the chosen AI.';
      return (await serverError(res)) ?? `Couldn't create the bot (HTTP ${res.status}).`;
    } catch (err) {
      console.error('Failed creating bot:', err);
      return 'Could not reach the server.';
    }
  };

  /** Creates a channel and opens it; resolves to what went wrong, or null. */
  const handleCreateChannel = async (body: NewChannelBody): Promise<string | null> => {
    try {
      const res = await fetch('/api/channels', {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify(body),
      });
      if (!res.ok) {
        const data = await res.json().catch(() => null);
        return typeof data?.error === 'string' ? data.error : `Could not create the channel (HTTP ${res.status}).`;
      }
      const created: Channel = normalizeChannels<Channel>([await res.json()])[0];
      setChannels((prev) => (prev.some((c) => c.id === created.id) ? prev : [...prev, created]));
      messagesCacheRef.current[created.id] = [];
      setIsNewChannelOpen(false);
      handleSelectChannel(created);
      playSfx('fanfare');
      onSpacesChanged();
      return null;
    } catch {
      return 'Could not reach the server.';
    }
  };

  /** The channel home's "Add a bot": PATCH the channel's bots (the server keeps the lead in). */
  const handleSaveChannelMembers = async (channel: Channel, members: string[]): Promise<string | null> => {
    try {
      const res = await fetch(`/api/channels/${encodeURIComponent(channel.id)}`, {
        method: 'PATCH',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ member_kwants: members }),
      });
      if (!res.ok) {
        const data = await res.json().catch(() => null);
        return typeof data?.error === 'string' ? data.error : `Could not save the bots (HTTP ${res.status}).`;
      }
      // The PATCH answer is one channel, not a /api/channels load; still normalized (member_kwants may be a string)
      const [saved] = normalizeChannels([(await res.json()) as Channel]) as Channel[];
      setChannels((prev) => prev.map((c) => (c.id === saved.id ? saved : c)));
      setEditingChannel(null);
      return null;
    } catch {
      return 'Could not reach the server.';
    }
  };

  const handleCreateTeam = async (teamData: {
    name: string;
    description?: string;
    workspace_path?: string;
    repo_url?: string;
    lead_kwant_id: string;
    member_kwants: string[];
    icon?: string;
  }) => {
    try {
      const res = await fetch('/api/teams', {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify(teamData),
      });

      if (res.ok) {
        const createdRaw = await res.json();
        const created: Team = {
          ...createdRaw,
          member_kwants: Array.isArray(createdRaw.member_kwants)
            ? createdRaw.member_kwants
            : JSON.parse(createdRaw.member_kwants || '[]'),
        };
        setTeams((prev) => {
          const exists = prev.some((t) => t.id === created.id);
          return exists ? prev.map((t) => (t.id === created.id ? created : t)) : [...prev, created];
        });
        setSelectedTeamId(created.id);

        // Fetch refreshed channels because backend auto-creates team-${created.name}
        const cRes = await fetch('/api/channels');
        if (cRes.ok) {
          const freshChannels: Channel[] = normalizeChannels<Channel>(await cRes.json());
          setChannels(freshChannels);
          const teamChan = teamChannelOf(freshChannels, created);
          if (teamChan) {
            setSelectedId(teamChan.id);
            selectedIdRef.current = teamChan.id;
            setIsChannel(true);
            isChannelRef.current = true;
            messagesCacheRef.current[teamChan.id] = [];
            setMessages([]);
          }
        }

        setIsNewTeamOpen(false);
        playSfx('fanfare');
        onSpacesChanged();
        return;
      }
      throw new Error((await serverError(res)) ?? `Couldn't create the team (HTTP ${res.status}).`);
    } catch (err) {
      console.error('Failed creating team:', err);
      throw err instanceof Error ? err : new Error('Could not reach the server.');
    }
  };

  // 0.7.7 T: a template team was made; open its chat (the server answers with its channel id).
  // U-1: where the person was before a new team's chat opened, so Undo can take them back there.
  const beforeNewTeamRef = useRef<{ id: string; isChannel: boolean } | null>(null);
  const openNewTeamChat = async (created: { id: string; name: string }, channelId: string) => {
    if (selectedIdRef.current) beforeNewTeamRef.current = { id: selectedIdRef.current, isChannel: isChannelRef.current };
    // U-2: the team is known at once (the roster reload brings the full row), so its chat is a team
    // chat from the first frame: the Needs card, never the first-run welcome.
    setTeams((prev) => (prev.some((t) => t.id === created.id) ? prev : [...prev, { id: created.id, name: created.name, icon: '', lead_kwant_id: '', member_kwants: [], created_at: new Date().toISOString() }]));
    setSelectedTeamId(created.id);
    let chan: Channel | undefined;
    try {
      const cRes = await fetch('/api/channels');
      if (cRes.ok) {
        const freshChannels: Channel[] = normalizeChannels<Channel>(await cRes.json());
        setChannels(freshChannels);
        chan = freshChannels.find((c) => c.id === channelId) ?? teamChannelOf(freshChannels, created as Team);
      }
    } catch {
      /* the channel event selects nothing; the id alone is enough below */
    }
    const id = chan?.id ?? channelId;
    if (!id) return;
    setSelectedId(id);
    selectedIdRef.current = id;
    setIsChannel(true);
    isChannelRef.current = true;
    messagesCacheRef.current[id] = [];
    setMessages([]);
    setPage('chat');
    setPhoneView('chat');
  };
  // U-1: Undo removed a team. Its chat leaves the lists at once; if it was open, go back to where the
  // person was before (or the space's home). Then the server's channel list confirms it.
  const leaveRemovedChat = (gone: Set<string>) => {
    if (!isChannelRef.current || !selectedIdRef.current || !gone.has(selectedIdRef.current)) return;
    const prev = beforeNewTeamRef.current;
    beforeNewTeamRef.current = null;
    const left = channelsRef.current.filter((c) => !gone.has(c.id));
    if (prev && !prev.isChannel && kwants.some((k) => k.id === prev.id)) {
      handleSelectKwant(kwants.find((k) => k.id === prev.id)!);
      return;
    }
    const back =
      (prev?.isChannel && !gone.has(prev.id) && left.find((c) => c.id === prev.id)) ||
      left.find((c) => c.id === space.general_channel_id) ||
      left[0];
    if (back) handleSelectChannel(back);
    else {
      setSelectedId('');
      selectedIdRef.current = '';
      setSelectedTeamId(null);
      setMessages([]);
    }
  };
  // The channel list from the server replaces the sidebar's; a channel that is gone drops out and its open chat is left.
  // A new one just appears: the open chat stays where it is.
  const applyFreshChannels = (fresh: Channel[]) => {
    const ids = new Set(fresh.map((c) => c.id));
    const gone = new Set(channelsRef.current.filter((c) => !ids.has(c.id)).map((c) => c.id));
    // D2: a team deleted elsewhere (another tab, device or a bot): its chat comes back archived. Its team is gone, so
    // the open team view becomes the archived chat's read-only view with Restore, and the team leaves the list.
    const nowArchived = channelsRef.current.filter((c) => !isArchivedChannel(c) && isArchivedChannel(fresh.find((f) => f.id === c.id)));
    setChannels(fresh);
    channelsRef.current = fresh;
    for (const id of gone) delete messagesCacheRef.current[id];
    if (gone.size) leaveRemovedChat(gone);
    if (nowArchived.length) {
      setTeams((prev) => prev.filter((t) => !nowArchived.some((c) => isTeamChannel(c, t))));
      if (isChannelRef.current && nowArchived.some((c) => c.id === selectedIdRef.current)) setSelectedTeamId(null);
    }
  };
  applyFreshChannelsRef.current = applyFreshChannels;
  const syncChannelsAfterUndo = async () => {
    try {
      applyFreshChannels(await fetchChannelList());
    } catch {
      /* the next load brings it */
    }
  };
  /** archived-channel-quiet: Restore. The channel stays open under its plain name; answers with a plain line when it failed. */
  const handleRestoreChannel = async (channel: Channel): Promise<string | void> => {
    haptic('tap');
    try {
      const res = await fetch(`/api/channels/${encodeURIComponent(channel.id)}/restore`, { method: 'POST' });
      if (!res.ok) throw new Error((await serverError(res)) ?? `HTTP ${res.status}`);
    } catch (err) {
      haptic('warning');
      return `Couldn’t restore it: ${errText(err)}`;
    }
    playSfx('click');
    let fresh: Channel[];
    try {
      fresh = await fetchChannelList();
    } catch {
      return 'It’s restored, but the channel list didn’t load. Reload the page to use it.';
    }
    applyFreshChannels(fresh);
    const name = fresh.find((c) => c.id === channel.id)?.name ?? channel.name;
    pushToast(`Restored as #${name}`, channel.paused_routines ? `${channel.paused_routines === 1 ? 'Its routine is' : `Its ${channel.paused_routines} routines are`} back on.` : undefined, 'ok');
    // Restore is gone with its bar, so keyboard focus goes to the composer that took its place (a phone would pop its keyboard).
    if (!isPhone && selectedIdRef.current === channel.id) setFocusComposerKey((n) => n + 1);
  };
  const handleTeamUndone = (team: { id: string; name: string }) => {
    const chan = teamChannelOf(channelsRef.current, team);
    setTeams((prev) => prev.filter((t) => t.id !== team.id));
    if (chan) {
      const gone = new Set([chan.id]);
      leaveRemovedChat(gone);
      const left = channelsRef.current.filter((c) => c.id !== chan.id);
      setChannels(left);
      channelsRef.current = left;
      delete messagesCacheRef.current[chan.id];
    } else if (selectedTeamId === team.id) setSelectedTeamId(null);
    void syncChannelsAfterUndo();
  };
  const [looseAddImap, setLooseAddImap] = useState(0);
  const openTeamNeed = (opens: string, team: ReadyTeam) => {
    if (opens === 'loose_ends_imap') {
      setLooseAddImap((n) => n + 1);
      showPage('inbox', 'loose');
    } else if (opens === 'connections') openConnections();
    else if (opens === 'home_assistant') openHomeAssistant({ door: 'team', teamId: team.id });
    else if (opens === 'accounts') openSettings();
    else if (opens === 'dev_mode_setup') {
      // The team's repo is set in Manage team (Team settings > Git Repo), where Dev mode's line shows.
      const t = teams.find((x) => x.id === team.id);
      if (t) {
        setEditingTeamFocusWs(true);
        setEditingTeam(t);
      }
    }
  };

  const handleUpdateTeam = async (
    id: string,
    data: {
      name: string;
      description?: string;
      workspace_path?: string;
      repo_url?: string;
      lead_kwant_id: string;
      member_kwants: string[];
      instructions?: string;
    }
  ) => {
    try {
      const res = await fetch(`/api/teams/${id}`, {
        method: 'PUT',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify(data),
      });

      if (res.ok) {
        const updatedRaw = await res.json();
        const updated: Team = {
          ...updatedRaw,
          member_kwants: Array.isArray(updatedRaw.member_kwants)
            ? updatedRaw.member_kwants
            : JSON.parse(updatedRaw.member_kwants || '[]'),
        };
        setTeams((prev) => prev.map((t) => (t.id === id ? updated : t)));

        // Refresh channels in case team name or description changed
        const cRes = await fetch('/api/channels');
        if (cRes.ok) {
          const freshChannels: Channel[] = normalizeChannels<Channel>(await cRes.json());
          setChannels(freshChannels);
        }

        setEditingTeam(null);
        playSfx('fanfare');
        return;
      }
      throw new Error((await serverError(res)) ?? `Couldn't save the team (HTTP ${res.status}).`);
    } catch (err) {
      console.error('Failed updating team:', err);
      throw err instanceof Error ? err : new Error('Could not reach the server.');
    }
  };

  const handleUpdateTeamMembers = async (team: Team, memberIds: string[]) => {
    const previous = teams;
    // Optimistic update so the sidebar reacts instantly
    setTeams((prev) => prev.map((t) => (t.id === team.id ? { ...t, member_kwants: memberIds } : t)));
    try {
      const res = await fetch(`/api/teams/${team.id}`, {
        method: 'PUT',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({
          name: team.name,
          description: team.description,
          icon: team.icon,
          workspace_path: team.workspace_path,
          repo_url: team.repo_url,
          lead_kwant_id: team.lead_kwant_id,
          member_kwants: memberIds,
        }),
      });
      if (!res.ok) throw new Error((await serverError(res)) ?? `HTTP ${res.status}`);
      const cRes = await fetch('/api/channels');
      if (cRes.ok) setChannels(normalizeChannels<Channel>(await cRes.json()));
      playSfx('click');
    } catch (err) {
      console.error('Failed updating team members:', err);
      setTeams(previous);
      failToast(err, { what: 'change the team' }, 'team-change');
    }
  };

  // Throws when the team wasn't deleted, so the dialog stays open and says why.
  const handleDeleteTeam = async (id: string) => {
    // Person-only: after "Confirm it's you" the delete goes through without pressing it again.
    const res = await personFetch(`/api/teams/${encodeURIComponent(id)}`, { method: 'DELETE' });
    if (!res.ok && res.status !== 404) throw new Error(`Couldn’t delete the team (HTTP ${res.status}).`);
    setTeams((prev) => prev.filter((t) => t.id !== id));
    if (selectedTeamId === id) {
      setSelectedTeamId(null);
      const next = liveChannels(channels)[0];
      if (next) {
        setSelectedId(next.id);
        setIsChannel(true);
      }
    }
    setEditingTeam(null);
    playSfx('click');
    // Refresh channels
    try {
      const cRes = await fetch('/api/channels');
      if (cRes.ok) {
        const freshChannels: Channel[] = normalizeChannels<Channel>(await cRes.json());
        setChannels(freshChannels);
      }
    } catch (err) {
      console.error('Failed refreshing channels after deleting a team:', err);
    }
  };

  const currentChannel = isChannel ? channels.find((c) => c.id === selectedId) : null;
  const currentKwant = !isChannel ? kwants.find((k) => k.id === selectedId) : null;
  // new-look-layers 3 (#2064): an open channel is read. POST /api/channels/:id/read up to the newest message on screen
  // (so a reply landing meanwhile stays unread), again as messages arrive; the sidebar count takes the answer's `unread`.
  // Only on a server that sends `unread` (older ones have no route), and never on a phone's list view.
  const readChannelId = page === 'chat' && currentChannel && currentChannel.unread !== undefined ? currentChannel.id : null;
  const newestMessageId = messages.length ? messages[messages.length - 1]?.id ?? null : null;
  // qa-3 F2: only once this channel's own list has landed (never the last chat's, never on a failed load), so the
  // first POST already carries message_id; `{}` is left for a channel that loaded empty.
  const readReady = readChannelId !== null && messagesLoadedFor === readChannelId && !messagesError;
  useEffect(() => {
    if (!readChannelId || !readReady) return;
    let live = true;
    const post = (body: object) =>
      fetch(`/api/channels/${encodeURIComponent(readChannelId)}/read`, { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify(body) });
    void (async () => {
      try {
        let res = await post(newestMessageId ? { message_id: newestMessageId } : {});
        // The list on screen is still the last chat's, or the newest is a reply not saved yet: read up to the latest.
        if (res.status === 404 && newestMessageId) res = await post({});
        if (!res.ok || !live) return;
        const d = (await res.json()) as { unread?: unknown };
        if (typeof d.unread === 'number') setChannels((prev) => prev.map((c) => (c.id === readChannelId ? { ...c, unread: d.unread as number } : c)));
      } catch {
        /* offline: the next open tries again */
      }
    })();
    return () => {
      live = false;
    };
  }, [readChannelId, readReady, newestMessageId]);
  // Approvals belong in the asking bot's chat, or a channel it's in.
  const openChat: OpenChat | null = isChannel
    ? currentChannel
      ? { kind: 'channel', channelId: currentChannel.id, memberIds: [currentChannel.lead_kwant_id, ...(currentChannel.member_kwants ?? [])] }
      : null
    : selectedId
      ? { kind: 'kwant', kwantId: selectedId, threadId: openThreadId }
      : null;
  const approvalsHere = approvalsForChat(pendingApprovals, openChat);
  const currentTeam = selectedTeamId
    ? teams.find((t) => t.id === selectedTeamId)
    : isChannel && currentChannel?.name.startsWith('team-')
    ? teamOfChannel(teams, currentChannel)
    : null;

  // team-needs-you-lands: a thread that belongs to a team (a lead's hand-off) runs in that team's browser on the
  // server (routes.rs scope_for: the thread's team_id picks the sandbox), so its steps and pages are the team's.
  // Showing the bot's own browser there dropped the step's page and its Done (Oleks, Dec 9).
  const threadTeam = sandboxTeamOfThread(teams, !isChannel && currentKwant && openThreadId ? threadsByKwant[currentKwant.id]?.find((t) => t.id === openThreadId) : null);
  const activeSandboxId = currentTeam?.id || threadTeam?.id || currentKwant?.id || selectedTeamId || (isChannel ? selectedId : 'default');
  const activeSandboxName = currentTeam?.name || threadTeam?.name || currentKwant?.name || (isChannel ? currentChannel?.name.replace(/^team-/, '') : 'Sandbox');

  activeTeamIdRef.current = activeSandboxId;
  activeSandboxIdRef.current = activeSandboxId;
  currentKwantRef.current = currentKwant || null;
  currentTeamRef.current = currentTeam || null;

  const currentTeamMemberIds: string[] = currentTeam
    ? Array.isArray(currentTeam.member_kwants)
      ? currentTeam.member_kwants
      : typeof currentTeam.member_kwants === 'string'
      ? JSON.parse(currentTeam.member_kwants || '[]')
      : []
    : [];

  // 15e: the lead first (the "Ask:" row and the header's faces), the rest in roster order, like the team home.
  const currentTeamMembers = currentTeam
    ? askOrder(kwants.filter((k) => currentTeamMemberIds.includes(k.id)), currentTeam.lead_kwant_id)
    : [];
  // 0.8.1 F3: whose pre-push lines a team chat or channel shows (membership, like approvalsForChat).
  const pointerMemberIds: string[] = currentTeam ? currentTeamMemberIds : openChat?.kind === 'channel' ? openChat.memberIds.filter((id): id is string => !!id) : [];

  // #1814: the open chat's bot was deleted elsewhere.
  const removedHere: RemovedBot | null =
    !isChannel && selectedId && !currentKwant && removedBots[selectedId] ? { id: selectedId, name: removedBots[selectedId] } : null;
  const chatTitle = !isChannel
    ? currentKwant?.name || removedHere?.name || 'Bot'
    : currentTeam
    ? `@${currentTeam.name}`
    : currentChannel?.name.startsWith('team-')
    ? `@${currentChannel.name.replace(/^team-/, '')}`
    : `#${currentChannel?.name || 'general'}`;

  const isGeneral = isChannel && !currentTeam && currentChannel?.name === 'general';
  // Pip is the space's guide, not one of "your bots".
  const ownBots = withoutGuide(kwants, guide.id);
  const ownBotCount = ownBots.length;
  const chatSubtitle = !isChannel
    ? currentKwant?.title || (removedHere ? 'Deleted' : 'Kwant bot')
    : isGeneral
      ? kwantsFailed
        ? 'The best fit of your bots answers' // the list didn't load: no false "0 bots"
        : canRun === false
          ? ownBotCount
            ? shortNameList(ownBots.map((k) => k.name))
            : 'No bots yet'
          : `The best fit of your ${ownBotCount} ${ownBotCount === 1 ? 'bot' : 'bots'} answers`
      : currentTeam
        ? currentTeam.description || `A team in ${space.name}`
        : // #1805 / D2: a channel is never called a team; what it's for lives in its home
          readOnlyChat && currentChannel
          ? archivedSubtitle(channelBotIds(currentChannel).length)
          : channelSubtitle(currentChannel ? channelBotIds(currentChannel).length : 0);

  // "Suggested:" prompts from who is in this chat, so a kitchen team isn't offered developer prompts
  const idsOf = (v: string[] | string | undefined): string[] => {
    if (Array.isArray(v)) return v;
    try {
      const parsed = JSON.parse(v || '[]');
      return Array.isArray(parsed) ? parsed : [];
    } catch {
      return [];
    }
  };
  const channelMembers = currentChannel
    ? kwants.filter((k) => k.id === currentChannel.lead_kwant_id || idsOf(currentChannel.member_kwants).includes(k.id))
    : [];
  const promptContext: PromptContext | null = currentKwant
    ? { kind: 'bot', bot: currentKwant }
    : isGeneral
      ? { kind: 'general', bots: kwants }
      : currentTeam
        ? {
            kind: 'team',
            members: currentTeamMembers,
            lead: kwants.find((k) => k.id === currentTeam.lead_kwant_id)?.name,
            purpose: currentTeam.description,
          }
        : currentChannel
          ? {
              kind: 'team',
              members: channelMembers,
              lead: kwants.find((k) => k.id === currentChannel.lead_kwant_id)?.name,
              purpose: currentChannel.description,
            }
          : null;
  const chatSuggestions = promptContext ? suggestedPrompts(promptContext) : [];

  // A different team or bot: forget the last one's page
  useEffect(() => {
    setScreenshotBase64(null);
    setActiveUrl('');
    setPageTitle('');
    setBrowserError(null);
  }, [activeSandboxId]);

  // Load container status and screenshot once the pane is open. Both start the bot's browser
  // container, which can take half a minute, and two such requests on every chat opened tie up
  // the browser's few connections to this server, so the rest of the page loads late.
  useEffect(() => {
    const sid = activeSandboxId;
    let cancelled = false;
    if (!isVmPaneOpen || !sid || sid === 'default') return;

    fetch(`/api/sandbox/${sid}/status`)
      .then((r) => (r.ok ? r.json() : null))
      .then((data) => {
        if (!cancelled && data && typeof data.is_running === 'boolean') {
          setIsVmRunning(data.is_running);
        }
      })
      .catch(() => {});

    fetch(`/api/sandbox/${sid}/screenshot`)
      .then(async (r) => {
        const data = await r.json();
        if (!r.ok) throw new Error(data.error || 'Could not load the sandbox browser.');
        return data;
      })
      .then((data) => {
        if (!cancelled && data) {
          setIsVmRunning(true);
          setBrowserError(null);
          if (data.image_base64 || data.screenshot) {
            setScreenshotBase64(data.image_base64 || data.screenshot);
          }
          if (data.url) {
            setActiveUrl(data.url);
          }
        }
      })
      .catch((err) => {
        if (!cancelled) {
          setIsVmRunning(false);
          setBrowserError(err instanceof Error ? err.message : 'Could not reach the sandbox browser.');
        }
      });
    return () => { cancelled = true; };
  }, [activeSandboxId, isVmPaneOpen]);

  const handleRefreshVm = async () => {
    const sid = activeSandboxId;
    if (!sid || sid === 'default') return;
    try {
      const res = await fetch(`/api/sandbox/${sid}/screenshot`);
      const data = await res.json();
      if (activeSandboxIdRef.current !== sid) return;
      if (!res.ok) throw new Error(data.error || 'Could not load the sandbox browser.');
      setBrowserError(null);
      setIsVmRunning(true);
      if (data.image_base64 || data.screenshot) {
        setScreenshotBase64(data.image_base64 || data.screenshot);
      }
      if (data.url) {
        setActiveUrl(data.url);
      }
    } catch (err) {
      if (activeSandboxIdRef.current !== sid) return;
      setScreenshotBase64(null);
      setIsVmRunning(false);
      setBrowserError(err instanceof Error ? err.message : 'Could not reach the sandbox browser.');
    }
  };

  const handleRestartVm = async () => {
    const sid = activeSandboxId;
    if (!sid || sid === 'default') return;
    setBrowserError(null);
    setScreenshotBase64(null);
    try {
      const res = await fetch(`/api/sandbox/${sid}/restart`, {
        method: 'POST',
      });
      const data = await res.json();
      if (activeSandboxIdRef.current !== sid) return;
      if (!res.ok || !data.is_running) throw new Error(data.error || 'Sandbox could not start. Check Docker and try again.');
      setIsVmRunning(true);
      setTerminalLogs((prev) => [
        ...prev,
        {
          command: 'docker restart sandbox',
          output: `Sandbox container (@${activeSandboxName}) reset and restarted.`,
          timestamp: new Date().toLocaleTimeString(),
        },
      ]);
      setTimeout(() => {
        handleRefreshVm();
      }, 1000);
    } catch (err) {
      if (activeSandboxIdRef.current !== sid) return;
      setIsVmRunning(false);
      setBrowserError(err instanceof Error ? err.message : 'Could not restart the sandbox browser.');
    }
  };

  // `page`: the page the pane shows (0.9.3), so the address bar drives that page and not the team page
  const handleNavigateVm = async (url: string, page?: string | null) => {
    const sid = activeSandboxId;
    if (!sid || sid === 'default') return;
    const target = page && pageTeam(page) === sid ? page : sid;
    setBrowserError(null);
    setIsVmPaneOpen(true);
    try {
      const res = await fetch(`/api/sandbox/${encodeURIComponent(target)}/navigate`, {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ url }),
      });
      const data = await res.json();
      if (activeSandboxIdRef.current !== sid) return;
      if (!res.ok) throw new Error(data.error || 'Browser navigation failed.');
      if (data.url) setActiveUrl(data.url);
      if (data.title) setPageTitle(data.title);
      setIsVmPaneOpen(true);
      handleRefreshVm();
    } catch (err) {
      if (activeSandboxIdRef.current !== sid) return;
      setBrowserError(err instanceof Error ? err.message : 'Browser navigation failed.');
    }
  };



  // The address bar and "reopen where I was" follow the open chat.
  const chatChangeRef = useRef(onChatChange);
  chatChangeRef.current = onChatChange;
  // W-L4: the chat a `/live` link names is one of this space's
  const liveTargetKnown = !!(initialTarget?.botId ? kwants.some((k) => k.id === initialTarget.botId) : initialTarget?.channelId && channels.some((c) => c.id === initialTarget.channelId));
  useEffect(() => {
    if (!loaded || !selectedId) return;
    // The address says `/live` while the panel is open; closing it rewrites it back to the chat in
    // place (the Shell replaces, never pushes), so Back doesn't reopen the panel.
    // A `/live` link that is still being checked, or showing "isn't browsing now", keeps its address.
    const live = isVmPaneOpen || (liveGate && liveTargetKnown) ? { live: true } : {};
    chatChangeRef.current(isChannel ? { channelId: selectedId, ...live } : { botId: selectedId, ...live });
  }, [loaded, selectedId, isChannel, isVmPaneOpen, liveGate, liveTargetKnown]);

  const isCurrentContextStreaming = openCtx in live;
  const decidingHere = deciding[openCtx] ?? null;
  const openTurns = turnsIn(turns, openCtx);
  const sendFail = sendFails.find((f) => f.ctx === openCtx);
  // Turns paused on a question wait for the person; they don't make the bot "busy".
  // 0.9.55 (#1262): a step fixed in Tools isn't a browser step: its turns say "in Tools"
  const browserTurns = turnsAwaitingStep(humanSteps, false);
  const toolsTurns = turnsAwaitingStep(humanSteps, true);
  const awaitingTurns = new Set([...turnsAwaitingAnswer(questions), ...browserTurns, ...toolsTurns]);
  // A Tools step is a step wait too (never the question layout); awaitingToolsHere only changes its words (Rigel F1).
  const { answer: awaitingHere, step: awaitingBrowserHere, tools: awaitingToolsHere } = stepWaitFlags(openTurns, awaitingTurns, browserTurns, toolsTurns);
  // The bot whose question the chat waits on, for the waiting banner (UX audit #2).
  const awaitingTurnHere = awaitingHere ? openTurns.find((t) => t.state === 'running' && awaitingTurns.has(t.turn_id)) : undefined;
  const awaitingBotHere = awaitingTurnHere ? { id: awaitingTurnHere.kwant_id, name: kwants.find((k) => k.id === awaitingTurnHere.kwant_id)?.name ?? '' } : null;
  // The open chat's running turn's live steps (the newest, when several reply at once).
  const activityHere = Object.values(activity).filter((a) => a.ctx === openCtx && turns[a.turnId]).pop() ?? null;
  // 16b: the open chat's running turn double-checks another bot's work (the challenger's own chat).
  const auditHere = isCurrentContextStreaming ? Object.values(turns).find((t) => t.context_id === openCtx && t.state === 'running' && t.audit)?.audit ?? null : null;
  const liveAudit = useMemo(
    () =>
      auditHere
        ? {
            line: auditTurnLine(auditHere, kwantNames),
            // The phone strip is narrow: the Live now chip's words, the full line stays as its title.
            short: auditShortLine(auditHere, kwantNames),
            onOpenTask: missionBoard && auditHere.task_id
              ? () => {
                  setPendingTaskId(auditHere.task_id);
                  showPage('board');
                }
              : undefined,
          }
        : null,
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [auditHere?.audit_id, auditHere?.stage, auditHere?.task_title, kwantNames, missionBoard],
  );
  // one-ask-one-reply F1 (D1): one row per running or queued turn in the open chat, keyed by turn id.
  const workingHere: WorkingRow[] = workingRows(turns, activity, openCtx, {
    nameOf: (id) => kwantName(id) ?? 'The bot',
    awaiting: awaitingTurns,
    messages,
  });
  // A stopped turn leaves `turns`; its "Stopping…" mark goes with it.
  useEffect(() => {
    setStoppingTurns((s) => {
      if (![...s].some((id) => !turns[id])) return s;
      return new Set([...s].filter((id) => turns[id]));
    });
  }, [turns]);
  const stoppingHere = stoppingTurns.size ? new Set(workingHere.filter((r) => stoppingTurns.has(r.turnId)).map((r) => r.turnId)) : undefined;
  const needsYouByKwant = openStepsByKwant(humanSteps);
  const needsYouToolsByKwant = openStepsByKwant(humanSteps, true);
  const chatQueue = queuedInChat(turns, openCtx);
  const asQueued = (t: TrackedTurn): QueuedState => ({
    position: queuePosition(turns, t.turn_id),
    reason: t.reason ?? 'agent_busy',
    slots: t.slots,
    speaker: kwantName(t.kwant_id) ?? live[openCtx] ?? 'The bot',
    turnId: t.turn_id,
  });
  const queuedHere: QueuedState | null = chatQueue.alone ? asQueued(chatQueue.alone) : null;
  // new-look-statusbar: the bottom bar follows the open chat's running turn, else the chat's own bot.
  const barTurn = openTurns.find((t) => t.state === 'running') ?? null;
  const barBot = (barTurn ? kwants.find((k) => k.id === barTurn.kwant_id) : null) ?? currentKwant ?? null;
  const barAction = barTurn
    ? workingLabel({ live: activityHere, queued: !!queuedHere, awaitingAnswer: awaitingHere, awaitingBrowser: awaitingBrowserHere, awaitingTools: awaitingToolsHere })
    : null;
  // P6: a turn waiting behind the reply that runs here shows under it, not hidden until it starts.
  const queuedBeside: QueuedState[] = chatQueue.beside.map((t) => ({ ...asQueued(t), named: waitsForOtherBot(turns, openCtx, t) }));

  // The bot's conversations, the open thread's controls, and "working on…" elsewhere.
  const agentThreads = currentKwant ? threadsByKwant[currentKwant.id] : undefined;
  const shownThread = openThreadId ? agentThreads?.find((t) => t.id === openThreadId) ?? null : null;
  // Continue in a new chat: only in a chat with one bot (its main chat or a `chat` thread we know), never a team's.
  const canContinueHere = !!currentKwant && !currentTeam && !botSession && (!openThreadId || shownThread?.kind === 'chat');
  const fork = forkOf(shownThread);
  const continuedFrom =
    fork && currentKwant
      ? {
          text: continuedLine(
            fork.context === currentKwant.id ? currentKwant.name : agentThreads?.find((t) => t.id === fork.context)?.title ?? 'an earlier chat',
            fork.copied,
            fork.truncated,
            fork.context === currentKwant.id,
          ),
          onOpen: () => {
            if (fork.context === currentKwant.id) setOpenThreadId(null);
            else openThreadChecked(currentKwant.id, fork.context);
            setHighlightMessageId(fork.messageId);
            playSfx('click');
          },
        }
      : null;
  const elsewhere = currentKwant ? backgroundTurns(turns, currentKwant.id).filter((t) => t.context_id !== openCtx) : [];
  const describeContext = (ctx: string, kwantId: string): string =>
    threadsByKwant[kwantId]?.find((t) => t.id === ctx)?.title ??
    (ctx === kwantId ? 'the direct chat' : channels.find((c) => c.id === ctx) ? channelLabel(channels.find((c) => c.id === ctx)!.name) : 'another conversation');
  const workingBadge =
    currentKwant && elsewhere.length > 0 ? (
      <button
        type="button"
        onClick={() => {
          const t = elsewhere[0];
          if (t.thread_id) openThread(t.kwant_id, t.thread_id);
          else if (t.context_id === t.kwant_id) openDirectChat();
          else openTarget({ channel_id: t.context_id, kwant_id: null });
        }}
        className="inline-flex items-center gap-1.5 min-w-0 max-w-[16rem] sm:max-w-xs px-2 py-0.5 rounded-full border border-sky-500/30 bg-sky-500/10 text-meta text-sky-200 hover:bg-sky-500/20 focus-visible:outline focus-visible:outline-2 focus-visible:outline-sky-500"
        data-head-shrinks=""
        title={elsewhere.map((t) => (t.audit ? auditTurnLine(t.audit, kwantNames, { subject: false }) : describeContext(t.context_id, t.kwant_id))).join(', ')}
      >
        {awaitingTurns.has(elsewhere[0].turn_id) ? (
          <HelpCircle size={10} className="shrink-0 text-warn" aria-hidden="true" />
        ) : (
          <Loader2 size={10} className="shrink-0 animate-spin motion-reduce:animate-none" aria-hidden="true" />
        )}
        <span className="truncate">
          {elsewhere[0].audit && elsewhere[0].state === 'running' && !browserTurns.has(elsewhere[0].turn_id) && !awaitingTurns.has(elsewhere[0].turn_id) ? auditShortLine(elsewhere[0].audit, kwantNames) : <>
          {elsewhere[0].state === 'queued' ? 'Waiting to work on ' : browserTurns.has(elsewhere[0].turn_id) ? 'Needs you in the browser in ' : toolsTurns.has(elsewhere[0].turn_id) ? 'Needs you in Tools in ' : awaitingTurns.has(elsewhere[0].turn_id) ? 'Asked you a question in ' : 'Working on '}
          {describeContext(elsewhere[0].context_id, elsewhere[0].kwant_id)}
          </>}
          {/* Inside the text that shortens, so in a narrow header "+1 more" goes before "Working". The space is for screen readers. */}
          {elsewhere.length > 1 && <>{' '}<span className="ml-0.5 text-sky-300/80">+{elsewhere.length - 1} more</span></>}
        </span>
      </button>
    ) : null;
  const pendingSkillCounts = pendingByKwant(pendingSkills);
  const pendingHere = currentKwant ? pendingSkillCounts[currentKwant.id] ?? 0 : 0;
  // "Approvals off" is said once in the sidebar for the whole space; here only a bot that differs says it.
  const approvalsBadge = approvalsOff(currentKwant) && approvalsDiffers(currentKwant!, space.approvals) ? (
    <ApprovalsOffBadge onClick={() => currentKwant && openAgentSettings(currentKwant)} title={`${currentKwant?.name} acts without asking, including deletions, publishing and sign-ins. Payments still ask you. Open its settings to change it.`} />
  ) : null;
  const skillsBadge =
    currentKwant && pendingHere > 0 ? (
      <button
        type="button"
        onClick={() => openAgentSettings(currentKwant, 'skills')}
        className="inline-flex items-center gap-1 shrink-0 px-2 py-0.5 rounded-full border border-warn/30 bg-warn/10 text-meta text-warn hover:bg-warn/20 focus-visible:outline focus-visible:outline-2 focus-visible:outline-warn"
      >
        <ListChecks size={11} aria-hidden="true" />
        {pendingHere === 1 ? '1 skill to review' : `${pendingHere} skills to review`}
      </button>
    ) : null;
  // W1–W3 Watch live. An owner stays while a running turn drives its browser, and drops after a minute
  // with no browser event.
  const teamOfCh = (c: { id: string; name: string }) => teamOfChannel(teams, c);
  const runningTurns = Object.values(turns);
  const liveBrowsing: BrowsingMap = Object.fromEntries(
    Object.entries(browsing).filter(([owner]) => ownerStillRunning(owner, runningTurns, channels, teamOfCh)),
  );
  const browsingKey = Object.keys(liveBrowsing).sort().join(',');
  useEffect(() => {
    // Forget owners whose last turn ended, so an old page never comes back with the next turn. The
    // check reads the newest turns inside the updater: a key from this render could be older than a
    // browser event queued meanwhile, and dropped it (QA F6).
    if (!loaded) return;
    setBrowsing((m) => pruneBrowsing(m, Object.values(turnsRef.current), channelsRef.current, (c) => teamOfChannel(teamsRef.current, c)));
  }, [turns, loaded]);
  useEffect(() => {
    // A page opened mid-turn: a running turn whose newest step is a browser tool is browsing already
    if (!loaded || !turnsHydrated) return;
    const withSteps = Object.values(turnsRef.current).map((t) => ({ ...t, steps: activityRef.current[t.turn_id]?.steps }));
    setBrowsing((m) => seedBrowsing(m, withSteps, channelsRef.current, (c) => teamOfChannel(teamsRef.current, c), Date.now()));
    setBrowsingSeeded(turnsHydrated);
  }, [turnsHydrated, loaded]);
  useEffect(() => {
    if (!browsingKey) return;
    const id = window.setInterval(() => setBrowsing((m) => expireBrowsing(m, Date.now())), 5_000);
    return () => window.clearInterval(id);
  }, [browsingKey]);
  const globes = globeRows(liveBrowsing, runningTurns, channels, teamOfCh);
  const browserNeedsYou = new Set(Object.values(humanSteps).filter((st) => st.status === 'open' && st.sandbox_target).map((st) => st.sandbox_target!));

  // 0.9.8 D: close a panel the bot opened once that bot's turn ends (not the one-minute browsing expiry,
  // which fires mid-turn while a bot reads), 600 ms later so the final step lands, unless the person uses it.
  const openerRunning = !!paneOpenedBy && ownerStillRunning(paneOpenedBy.owner, runningTurns, channels, teamOfCh);
  // Only a turn the app saw running ends: a panel opened before the turns are in must not close at once
  const [openerSeenRunning, setOpenerSeenRunning] = useState(false);
  useEffect(() => {
    if (!paneOpenedBy) setOpenerSeenRunning(false);
    else if (openerRunning) setOpenerSeenRunning(true);
  }, [paneOpenedBy, openerRunning]);
  const openerHumanStep =
    !!paneOpenedBy && [...browserNeedsYou].some((target) => target === paneOpenedBy.owner || pageTeam(target) === paneOpenedBy.owner);
  const paneAutoCloses =
    isVmPaneOpen &&
    openerSeenRunning &&
    shouldAutoClose({
      by: paneOpenedBy?.by ?? null,
      touched: paneTouched,
      control: paneUsage.control,
      humanStep: openerHumanStep,
      pointPending: paneUsage.pointPending,
      running: openerRunning,
    });
  useEffect(() => {
    if (!paneAutoCloses) return;
    const still = !!window.matchMedia?.('(prefers-reduced-motion: reduce)').matches;
    let exit: number | undefined;
    const wait = window.setTimeout(() => {
      if (still) {
        setIsVmPaneOpen(false);
        return;
      }
      setPaneClosing(true);
      exit = window.setTimeout(() => setIsVmPaneOpen(false), PANE_EXIT_MS);
    }, AUTO_CLOSE_DELAY_MS);
    return () => {
      window.clearTimeout(wait);
      if (exit !== undefined) window.clearTimeout(exit);
      setPaneClosing(false);
    };
  }, [paneAutoCloses]);
  /** The person opens the panel (a reply's chip): open it, or make a panel the bot opened theirs. */
  const openPaneByPerson = () => {
    if (isVmPaneOpen) setPaneOpenedBy({ by: 'person', owner: activeSandboxId });
    else setIsVmPaneOpen(true);
  };
  const describeOwner = (owner: string) => {
    const t = teams.find((x) => x.id === owner);
    if (t) return { kind: 'team' as const, label: t.name };
    const c = channels.find((x) => x.id === owner);
    if (c) {
      const ct = teamOfCh(c);
      return ct ? { kind: 'team' as const, label: ct.name } : { kind: 'channel' as const, label: c.name };
    }
    const k = kwants.find((x) => x.id === owner);
    return k ? { kind: 'bot' as const, label: k.name, sprite: k.avatar_sprite } : null;
  };
  /** Opens the chat a browser belongs to, with the panel open (the W2 `/live` address follows). */
  const watchOwner = (owner: string) => {
    const t = teams.find((x) => x.id === owner);
    const c = !t ? channels.find((x) => x.id === owner) : undefined;
    const k = !t && !c ? kwants.find((x) => x.id === owner) : undefined;
    if (t) handleSelectTeam(t);
    else if (c) handleSelectChannel(c);
    else if (k) handleSelectKwant(k);
    else return;
    setIsVmPaneOpen(true);
  };
  // W-L4: decide a `/live` link once the chats, the running turns and the seeded browsers are in.
  const liveHere = !!liveBrowsing[activeSandboxId];
  useEffect(() => {
    if (!liveGate || !loaded || !browsingSeeded) return;
    if (liveTargetKnown && liveHere) {
      setIsVmPaneOpen(true);
      setLiveGate(null);
    } else if (liveGate === 'pending') setLiveGate('miss');
  }, [liveGate, loaded, browsingSeeded, liveTargetKnown, liveHere]);
  // Opening any other chat (or a page) leaves the "isn't browsing now" page
  const missChatRef = useRef<string | null>(null);
  useEffect(() => {
    if (liveGate !== 'miss') return;
    if (missChatRef.current === null) missChatRef.current = selectedId;
    else if (missChatRef.current !== selectedId) setLiveGate(null);
  }, [liveGate, selectedId]);
  const switcherEntries = switchEntries(liveBrowsing, describeOwner, (o) => browserNeedsYou.has(o));
  const vmSwitcher = switcherEntries.length >= 2 ? { entries: switcherEntries, current: activeSandboxId, onPick: watchOwner } : null;

  // Sidebar: what busy bots are doing, "here" for the open chat.
  const busyTitles: Record<string, string> = {};
  // m7: a bot whose model has been silent 3 min says so instead of "Working …" (server `quiet`/`model_silent`).
  // limit-wait-status (m3): a bot whose turn is parked on a usage limit says "Back 16:42 · usage limit".
  const busyKwants = withLimitLines(
    withQuietLines(
      busyLines({ turns: Object.values(turns), openCtx, awaiting: awaitingTurns, browser: browserTurns, tools: toolsTurns, describe: describeContext, names: kwantNames, titles: busyTitles }),
      h4Status,
      busyTitles,
    ),
    h4Status,
  );
  // A team turn waiting on one bot's question: its teammates that already replied read "Done" (UX audit #2).
  const doneKwants = doneLines(messages, awaitingBotHere, isChannel, (id) => botOf(id, kwants));
  // avatar-dot-matches-needs-you: the bots in the Needs you list, one set for the avatar dot and the header pill, built
  // from the same markHolds asks as the list, so a bot's face, ring and team card say Waiting for you only when it is listed.
  const needsYouListed = useMemo(
    () => needsYouListedIds(awayItems, prepush.cards, devOn, openStepsByKwant(humanSteps), new Set(kwants.map((k) => k.id)), openStepsByKwant(humanSteps, true)),
    [awayItems, prepush.cards, devOn, humanSteps, kwants],
  );
  const botStatus = withLimitWaits(botStatuses({ turns: Object.values(turns), awaiting: awaitingTurns, needsYou: needsYouByKwant, listed: needsYouListed }), h4Status);

  // Avatar moods and the background-tab signal come from the same state as the sidebar's dots.
  const needsYouNow = Object.entries(botStatus).filter(([, st]) => st === 'needs_you').map(([id]) => id);
  const needsYouKey = needsYouNow.join(',');
  useEffect(() => setMoodNeedsYou(needsYouKey ? needsYouKey.split(',') : []), [needsYouKey]);
  useEffect(() => {
    const apply = () => {
      const now = Date.now();
      setMoodResting(Object.fromEntries(kwants.map((k) => [k.id, restingUntil(k.preferred_model, profiles, now)])));
    };
    apply();
    const t = setInterval(apply, 30_000);
    return () => clearInterval(t);
  }, [kwants, profiles]);
  const tabSignal = useMemo(() => createTabSignal(browserTabDoc()), []);
  // needs-you-one-count R1: the title says the one Needs you number (the sidebar pill's); "Show nudges" off keeps
  // the plain title.
  const tabNeedsYou = nudgesOn ? inboxCount : 0;
  const anyRunning = Object.values(turns).some((t) => t.state === 'running');
  useEffect(() => {
    tabSignal.setNeedsYou(tabNeedsYou);
    // Something else (the sandbox viewer) may set the title later: put the count back in front.
    const el = document.querySelector('title');
    if (!el || typeof MutationObserver === 'undefined') return;
    const mo = new MutationObserver(() => tabSignal.setNeedsYou(tabNeedsYou));
    mo.observe(el, { childList: true, characterData: true, subtree: true });
    return () => mo.disconnect();
  }, [tabSignal, tabNeedsYou]);
  // While something waits the "!" favicon wins over the working dot; the app icon badge always shows the count.
  const nudgeIcon = useMemo(() => createNudgeIcon(browserIconDoc()), []);
  const markIcon = nudgesOn && inboxCount > 0;
  useEffect(() => {
    void nudgeIcon.set(markIcon);
    void tabSignal.setWorking(anyRunning && !markIcon);
  }, [nudgeIcon, tabSignal, anyRunning, markIcon]);
  useEffect(() => {
    setAppBadgeCount(inboxCount);
  }, [inboxCount]);
  useEffect(() => {
    const on = (e: Event) => setNudgesOn(Boolean((e as CustomEvent<boolean>).detail));
    window.addEventListener(NUDGES_SETTING_EVENT, on);
    return () => window.removeEventListener(NUDGES_SETTING_EVENT, on);
  }, []);
  useEffect(() => {
    if (!nudgesOn) setPill(EMPTY_PILL);
  }, [nudgesOn]);
  const dismissPill = useCallback((rev: number) => setPill((p) => (p.rev === rev ? EMPTY_PILL : p)), []);
  const openPill = (items: Nudge[]) => {
    setPill(EMPTY_PILL);
    const n = items[0];
    if (items.length > 1 || !n) return showPage('inbox');
    if (n.away) return openAwayItem(n.away);
    openNotified({ kind: 'human_step', kwant_id: n.kwantId, channel_id: n.channelId ?? null });
  };
  const spriteOf = useCallback((id: string) => kwants.find((k) => k.id === id)?.avatar_sprite, [kwants]);
  // Avatars that only know a bot's title or name look its saved style up here.
  useEffect(() => setKnownBots(kwants), [kwants]);
  // The model badge on each bot's avatar: its pick and last reply's engine (which now carries what a
  // turn that just ended ran on), and which engines can run.
  useEffect(() => {
    setBadgeBots(kwants);
    forgetLastRuns();
  }, [kwants]);
  useEffect(() => setBadgeEngines(engines.engines), [engines.engines]);
  useEffect(() => setBadgeProfiles(profiles), [profiles]);
  // The tip names the model from this space's catalog, like the chip (badge-tip-uses-chips-words).
  useEffect(() => setBadgeSpace(space.id), [space.id]);

  // What the empty chat shows: a bot's home, #general's, a team's home, or nothing special for another channel.
  const chatHome: ChatHome = currentKwant
    ? {
        kind: 'bot',
        bot: currentKwant,
        recent: recentWork(threadsByKwant[currentKwant.id]),
        onOpenRecent: (id: string) => openThread(currentKwant.id, id),
      }
    : currentTeam && !isGeneral
      ? {
          kind: 'team',
          team: {
            name: currentTeam.name,
            purpose: currentTeam.description,
            lead: kwants.find((k) => k.id === currentTeam.lead_kwant_id)?.name,
            members: teamMembersLeadFirst(
              [...kwants.filter((k) => k.id === currentTeam.lead_kwant_id), ...currentTeamMembers],
              currentTeam.lead_kwant_id,
            ),
          },
        }
      : !isGeneral && currentChannel && !currentChannel.name.startsWith('team-')
        ? {
            kind: 'channel',
            channel: {
              name: currentChannel.name,
              purpose: currentChannel.description,
              leadId: currentChannel.lead_kwant_id,
              members: channelBotIds(currentChannel)
                .map((id) => kwants.find((k) => k.id === id))
                .filter((k): k is Kwant => !!k),
              onOpenBot: (id: string) => {
                const k = kwants.find((b) => b.id === id);
                if (k) handleSelectKwant(k);
              },
              onAddBot: () => setEditingChannel(currentChannel),
            },
          }
        : { kind: isGeneral ? 'general' : 'channel' };

  // Delete is off while the bot runs anywhere, the open chat included.
  const workingKwants = new Set(Object.values(turns).map((t) => t.kwant_id));

  /** Drops a deleted bot from the lists; leaves its chat if it was open. */
  const handleKwantDeleted = async (id: string) => {
    const gone = kwants.find((k) => k.id === id);
    setDeletingKwant(null);
    setEditingKwant(null);
    setKwants((prev) => prev.filter((k) => k.id !== id));
    // #1301: it leaves its teams now; its messages there stay and render without it.
    setTeams((prev) => dropBotFromTeams(prev, id));
    const next = chatAfterBotDelete({
      deletedId: id,
      selectedId: selectedIdRef.current,
      isChannel: isChannelRef.current,
      channels: channelsRef.current,
      botsLeft: kwants.filter((k) => k.id !== id),
      generalChannelId: space.general_channel_id,
    });
    if (next.kind === 'channel') handleSelectChannel(next.channel);
    else if (next.kind === 'bot') handleSelectKwant(next.bot);
    else if (next.kind === 'none') {
      setOpenThreadId(null);
      setSelectedId('');
      selectedIdRef.current = '';
      setSelectedTeamId(null);
      setMessages([]);
    }
    if (next.kind === 'stay' || next.kind === 'none') playSfx('click');
    delete messagesCacheRef.current[id];
    try {
      const [cRes, tRes] = await Promise.all([fetch('/api/channels'), fetch('/api/teams')]);
      if (cRes.ok) {
        const answer = await cRes.json();
        if (Array.isArray(answer)) {
          const fresh: Channel[] = normalizeChannels<Channel>(answer);
          setChannels(fresh);
          channelsRef.current = fresh;
        }
      }
      // /api/teams sends member_kwants as a JSON string: stored raw, the next render threw and blanked the page.
      const tList: unknown = tRes.ok ? await tRes.json() : null;
      if (Array.isArray(tList)) {
        teamsLandedRef.current++;
        setTeams(normalizeTeams<Team>(tList));
      }
    } catch {
      /* the next refresh picks it up */
    }
    // The space header counts bots too.
    onSpacesChangedRef.current();
    pushToast(gone ? `Deleted ${gone.name}.` : 'Bot deleted.', undefined, 'ok');
  };

  const viewingHistory = !!historyWindow && historyWindow.ctx === openCtx;

  shownMessagesRef.current = viewingHistory ? historyWindow.messages : messages;
  const errorBar = messagesError ? (
    <div role="alert" className="px-3 sm:px-6 py-2 border-b border-bad/20 bg-bad/5 flex items-center gap-2 text-meta text-bad">
      <span>{messagesError}</span>
      <button
        type="button"
        onClick={() => refreshContext(openCtx)}
        className="px-2 py-0.5 rounded border border-bad/30 hover:bg-bad/10 focus-visible:outline focus-visible:outline-2 focus-visible:outline-bad"
      >
        Retry
      </button>
    </div>
  ) : null;
  const threadBarProps: ThreadBarProps | null = currentKwant
    ? {
        kwantName: currentKwant.name,
        threads: agentThreads,
        error: threadErrors[currentKwant.id] ?? null,
        openThreadId,
        turns,
        awaiting: awaitingTurns,
        // 25a: the open chat's badge stays "Working" while its live card is up, so it goes idle with the body
        directBadge: writingBadge(threadBadge({ id: currentKwant.id, delegation: null }, turns, awaitingTurns), !openThreadId && currentKwant.id in live),
        openWriting: isCurrentContextStreaming,
        showArchived,
        onToggleArchived: () => setShowArchived((v) => !v),
        onOpenDirect: openDirectChat,
        onOpenThread: (t) => openThread(t.kwant_id, t.id),
        onNewThread: handleNewThread,
        onRetry: () => loadThreads(currentKwant.id),
      }
    : null;
  // new-look B2b: on desktop the conversations live in the Panel's Side tasks tab (the thread bar is gone);
  // on a phone in the header's second line (ThreadPicker) until B3
  const sideTasks = threadBarProps
    ? { ...threadBarProps, onStop: (t: Thread) => handleStopThread(t), onArchive: (t: Thread, archived: boolean) => handleArchiveThread(t, archived) }
    : null;
  // new-look B2c: Panel › Tools, in a chat with one bot only (team tools are B2d's call)
  const panelTools =
    currentKwant && !currentTeam
      ? {
          kwantId: currentKwant.id,
          botName: currentKwant.name,
          avatar: currentKwant.avatar_sprite,
          model: currentKwant.preferred_model,
          approvalsOff: approvalsOff(currentKwant),
          save: (id: string, ids: string[]) => saveKwantMcpServers(id, ids),
          onManageServers: () => setIsMcpOpen(true),
          onAddServer: () => {
            setMcpStartAdding(true);
            setIsMcpOpen(true);
          },
          refreshKey: toolsRefresh,
        }
      : null;
  const subHeader = currentKwant ? (
    <>
      {shownThread && (
        <ThreadHeader
          thread={shownThread}
          // 25a: "Working" and its Stop stay up while the body still shows the live card; header, body and
          // composer go idle in the one commit that drops it (clearLive), with the saved reply
          badge={writingBadge(
            threadBadge(
              { id: shownThread.id, delegation: shownThread.delegation ? delegations[shownThread.delegation.id] ?? shownThread.delegation : null },
              turns,
              awaitingTurns,
            ),
            shownThread.id in live,
          )}
          delegatedBy={kwantName(shownThread.delegation?.lead_kwant_id ?? shownThread.created_by)}
          onBack={openDirectChat}
          onStop={() => handleStopThread(shownThread)}
          onArchive={(archived) => handleArchiveThread(shownThread, archived)}
          onRename={(title) => handleRenameThread(shownThread, title)}
        />
      )}
      {errorBar}
    </>
  ) : (
    errorBar
  );
  const pinned: PinnedItem[] = [];
  if (currentTeam?.instructions?.trim()) pinned.push({ label: `Team @${currentTeam.name}`, text: currentTeam.instructions });
  if (isChannel && currentChannel?.instructions?.trim())
    pinned.push({ label: `Channel ${channelLabel(currentChannel.name)}`, text: currentChannel.instructions });

  const isDiscussionActiveHere =
    discussionState.inProgress &&
    (discussionState.contextId === selectedId ||
      discussionState.teamId === selectedTeamId ||
      (isChannel && currentTeam && discussionState.teamId === currentTeam.id));

  // No bots *loaded* is not no bots: while the bot list failed (sidebar "Couldn't load bots. Retry"), never the
  // first-run "Get {space} ready / Add your bots" card under a header that says "4 bots".
  // Plugins & MCPs opens before there is a bot too, as it did in Settings.
  const needsSetup = loaded && kwants.length === 0 && !kwantsFailed && page !== 'plugins' && !(bizSpace && page === 'business');
  const readyAccounts = space.counts?.ready_accounts ?? 0;
  // The space has bots but nothing can run them (a fresh install's starter bots): the checklist's
  // first step, kept above the chat until an account works.
  // §7.1: outside #general the banner is the card's one-liner; Open goes to #general and the card.
  const openGetStarted = () => {
    const general = channels.find((c) => c.id === space.general_channel_id) ?? channels.find((c) => c.name === 'general');
    if (general) handleSelectChannel(general);
    window.setTimeout(() => document.querySelector('[data-get-started]')?.scrollIntoView({ block: 'start', behavior: 'auto' }), 60);
  };
  // H2: on kwant Cloud the AI is included, so first run has no engine, sign-in or key step (M0c 02e → 02f).
  const { hosted } = useHosted();
  const getStartedEligible = !hosted && showGetStarted({
    dismissed: gsDismissed,
    canRun,
    generalMessages: messages.length,
    teams: teams.length,
    started: getStartedWasStarted(space.id),
    mainSpace: space.is_default,
  });
  // An account that worked until its sign-in or key was refused: the sidebar says that, so the bar never asks to start over.
  const lost = useMemo(() => lostAccount(profiles, engines.engines), [profiles, engines.engines]);
  const setupBanner = !hosted && showSetupBanner({ loaded, hasKwants: kwants.length > 0, canRun, dismissed: gsDismissed, isGeneral, cardShowing: getStartedEligible }) && !lost ? (
    <GetStartedBanner space={space.id} engines={engines.engines} onOpen={openGetStarted} />
  ) : null;
  // New bots, teams and their team chats after an import (Space settings or Get started).
  const reloadAfterImport = () => {
    refreshRoster();
    fetch('/api/channels')
      .then((r) => (r.ok ? r.json() : null))
      .then((c) => Array.isArray(c) && setChannels(normalizeChannels<Channel>(c)))
      .catch(() => undefined);
  };
  const firstAnswerGuide = guide.id ? kwants.find((k) => k.id === guide.id) ?? null : null;
  // Mira, design check #2194: 02f has one row of starters, so the composer's Suggested row waits while Pip's first answer shows.
  const hostedFirstAnswer = hosted && loaded && (!openCtx || messagesLoadedFor === openCtx) && kwants.length > 0 && isGeneral && messages.length === 0;
  const getStartedCard =
    hostedFirstAnswer ? (
      <HostedFirstAnswer
        guide={firstAnswerGuide ?? (guide.id ? { id: guide.id, name: guide.name ?? 'Pip' } : null)}
        onStarter={(text) => askAbout(text)}
      />
    ) : loaded && (!openCtx || messagesLoadedFor === openCtx) && kwants.length > 0 && isGeneral && getStartedEligible ? (
      <GetStarted
        space={space.id}
        bots={kwants}
        engines={engines.engines}
        reloadEngines={engines.reload}
        spaceName={space.name}
        onImported={reloadAfterImport}
        mainSpace={space.is_default}
        teams={teams}
      />
    ) : null;
  const devSuggest = suggestShows({ inGeneral: isGeneral, state: devState, dismissed: suggestDismissed(space.id), gettingStarted: !!setupBanner || !!getStartedCard, canRun }) && devState ? (
    <DevModeSuggestion
      spaceName={space.name}
      state={devState}
      onOpen={openDevSuggest}
      onDismiss={() => {
        dismissSuggest(space.id);
        setSuggestHiddenIn(space.id);
        document.querySelector<HTMLTextAreaElement>('[data-composer-form] textarea')?.focus();
      }}
    />
  ) : null;
  // Mounted (empty) in #general before Not now fills it, so a screen reader hears the line.
  const devSuggestStatus = isGeneral ? (
    <p role="status" className="sr-only" data-dev-suggestion-status>
      {suggestHiddenIn === space.id ? SUGGEST_HIDDEN : ''}
    </p>
  ) : null;
  const setupChecklist = (
    <SpaceReadyCard
      spaceName={space.name}
      tile={<SpaceTile space={space} size={40} />}
      readyAccounts={readyAccounts}
      botCount={kwants.length}
      onAddAccount={() => openSpaceSettings('apps', 'accounts')}
      onNewBot={() => {
        setNewAgentTeam(null);
        setIsNewAgentOpen(true);
        playSfx('click');
      }}
    />
  );

  // new-look-monitor B2a: the header's "N working · View" pill. Same busy lines and the same needs-you set as the
  // sidebar rows and the phone Chats "Working" section, so they agree; a bot waiting on the person is not listed.
  // A bot fixing its own held push (Dev mode) is working, so it counts here and is not hidden as waiting on you.
  const monitorNeeds = new Set([...needsYouListed, ...needsYouNow]);
  const runningRows = monitorRows(kwants, busyKwants, busyTitles, monitorNeeds, Object.values(turns));
  const openRunning = (r: MonitorRow<Kwant>) => {
    const t = r.turn;
    if (t?.thread_id) return openThread(r.kwant.id, t.thread_id);
    const ch = t && t.context_id !== r.kwant.id ? channels.find((c) => c.id === t.context_id) : undefined;
    if (ch) handleSelectChannel(ch);
    else handleSelectKwant(r.kwant);
  };
  // one-ask-one-reply F1: a row's Stop ends only that turn (the server matches turn_id first); the others keep going.
  const stopTurn = async (row: WorkingRow) => {
    setStoppingTurns((s) => new Set(s).add(row.turnId));
    try {
      await cancelTurn(row.turnId, (url, init) => fetch(url, init));
    } catch (err) {
      setStoppingTurns((s) => {
        const n = new Set(s);
        n.delete(row.turnId);
        return n;
      });
      pushToast(`Couldn't stop ${row.name}`, errText(err));
      return;
    }
    void rereadTurns().catch(() => {});
  };
  const stopAllHere = () => {
    for (const r of stopAllTargets(workingHere, stoppingTurns)) void stopTurn(r);
  };
  const stopRunning = async (r: MonitorRow<Kwant>): Promise<string | void> => {
    const t = r.turn;
    // B2b (Rigel N3): busy with no turn yet means the reply hasn't started, not that it ended
    if (!t) return "Couldn't stop it yet: its reply hasn't started. Try again in a moment.";
    // A side task (or delegation): the chat's own thread Stop.
    if (t.thread_id) {
      const th = threadsByKwant[t.kwant_id]?.find((x) => x.id === t.thread_id) ?? ({ id: t.thread_id, delegation: null } as unknown as Thread);
      return handleStopThread(th);
    }
    // A direct chat or a channel: the composer's own Stop request (handleCancelDiscussion), for that chat.
    const direct = t.context_id === t.kwant_id;
    const ch = direct ? undefined : channels.find((c) => c.id === t.context_id);
    const team = ch ? teamOfChannel(teams, ch) : null;
    try {
      const res = await fetch('/api/chat/cancel', {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify(direct ? { kwant_id: t.context_id, turn_id: t.turn_id } : { channel_id: t.context_id, team_id: team?.id ?? null }),
      });
      if (!res.ok) throw new Error(`HTTP ${res.status}`);
    } catch (err) {
      return `Couldn't stop it: ${errText(err)}`;
    }
    const ctx = t.context_id;
    // Rigel N1: the open chat's composer goes back to "send", as with its own Stop.
    if (ctx === streamingContextIdRef.current) {
      discussionInProgressRef.current = false;
      setDiscussionState({ inProgress: false });
      setRoutingState(null);
      streamingContextIdRef.current = null;
    }
    // Rigel S1 (stuck-getting-started, as the composer's Stop): re-read the running turns, so a turn whose end the
    // app missed leaves the pill, and a bot's next turn shows up with a fresh Stop.
    refreshContext(ctx)
      .then(() => rereadTurns(true))
      .catch(() => undefined)
      .then(() => {
        if (turnsIn(turnsRef.current, ctx).length === 0) clearLive(ctx);
      });
  };
  const monitorPill = <WorkingMonitor rows={runningRows} onOpen={openRunning} onStop={stopRunning} />;

  /** A Needs-you row: a question or approval opens its chat (or thread) on the card; a browser step, the chat it was
   * asked in (team-needs-you-lands: a lead's hand-off thread, not the bot's 1:1), else the bot's chat. */
  const openNeedsRow = (row: NeedsYouRow) => {
    if (row.item) openAwayItem(row.item);
    else if (!openHumanStepRef.current(row.kwant_id)) {
      const k = kwants.find((x) => x.id === row.kwant_id);
      if (k) handleSelectKwant(k);
    }
    setPhoneView('chat');
  };
  /** A bot's own row opens its chat, the strip on the question the row names. */
  const openBotRow = (k: Kwant) => {
    handleSelectKwant(k);
    setStripOpensOn(attention?.find((a) => a.kwant.id === k.id)?.needs?.item?.id ?? null);
  };
  /** Where a waiting bot's ask opens, as its sidebar row does (Sidebar openAttention). */
  const openAttention = (a: AttentionRow<Kwant>) => {
    if (a.needs) return openNeedsRow(a.needs);
    if (a.review) {
      openItem(a.review.id, null);
      return showPage('inbox', 'new');
    }
    if (a.item) return openNeedsRow({ kwant_id: a.kwant.id, line: a.line ?? '', item: a.item });
    handleSelectKwant(a.kwant);
  };

  // H5: every bot in the one attention order. Not computed until the Inbox's first fetch lands, so the
  // pinned block never flashes empty-then-full. The open chat counts as read while it is open.
  const attention = awayDone
    ? attentionRows({
        kwants,
        needs: needsYouRows(markHolds(awayItems, devOn ? prepush.cards : []), needsYouByKwant, new Set(kwants.map((k) => k.id)), needsYouToolsByKwant),
        failed: awayFailed,
        finished: awayDone.finished,
        busy: busyKwants,
        status: botStatus,
        reviews: reviewItems,
        h4: h4Status ?? undefined,
        openedAt: page === 'chat' && !isChannel && selectedId ? { ...openedAt, [selectedId]: Date.now() } : openedAt,
      })
    : undefined;
  // team-card-says-why: a team home's Stuck and Done cards say why, from the same lines the sidebar rows show.
  const teamCardLines = cardLines(attention);

  // H3 + N3: the line under each held message of this space, keyed by the bubble's temp and saved ids.
  const tryAgainFor = (kwantId: string, name: string) => async (): Promise<string | void> => {
    haptic('tap');
    try {
      const out = await h4Api.retry(kwantId);
      if (out.status) setH4Status((prev) => ({ ...(prev ?? {}), [kwantId]: out.status! }));
      setHeldSends((prev) => afterRelease(prev, kwantId, out.status));
      pushToast(out.released > 0 ? `Sent to ${name} again.` : `${name} can take messages again.`, undefined, 'ok');
    } catch {
      haptic('warning');
      return 'Couldn’t try again. Check your connection, then press it again.';
    }
  };
  const heldNotes: Record<string, React.ReactNode> = {};
  // The session's send replies plus every message the server still holds (reload, other device, earlier sends).
  for (const h of heldMessages(heldSends, h4Status, (id) => kwants.find((k) => k.id === id)?.name)) {
    const { text, tryAgain } = heldLine(h, h4Status?.[h.kwantId]);
    const node = <HeldLine key={h.messageId} text={text} onTryAgain={tryAgain ? tryAgainFor(h.kwantId, h.name) : undefined} />;
    heldNotes[h.tempId] = node;
    heldNotes[h.messageId] = node;
  }

  // The perch (phone tab bar), or on a computer what the rail "?" needs for its peek and mark (Pip is the rail "?"
  // there, #2282); the peek waits while a chat runs or a dialog is open.
  const pipHome = (where: 'rail' | 'perch') => {
    const Home = where === 'rail' ? PipRailHome : PipPerch;
    const busy = turnsIn(turns, openCtx).length > 0 || otherDialogOpen() || guidePanelOpen() || !!spaceSettingsTab;
    return (
      <Home
        guide={guide}
        latest={whatsNewLatest?.version ?? null}
        latestLine={whatsNewLatest?.highlights?.[0]?.title ?? null}
        busy={busy}
        // Only once the bots have loaded: before that the list is empty in every space.
        emptyScreen={kwants.length > 0 && kwants.every((k) => k.id === guide.id) ? 'space-empty' : null}
        onWhatsNew={() => whatsNewLatest && openWhatsNew(whatsNewLatest.version)}
        onOpenChat={openPipChat}
      />
    );
  };
  const sidebar = (section: 'all' | 'chats' | 'bots', tab?: { top?: React.ReactNode; body?: React.ReactNode }, drawer = false) => (
    <Sidebar
      drawer={drawer}
      onHideSidebar={isPhone ? undefined : hideSidebar}
      drawerId={drawer ? sideDrawerId : undefined}
      phoneTop={isPhone ? tab?.top : undefined}
      phoneBody={isPhone ? tab?.body : undefined}
      space={space}
      spaces={spaces}
      onSwitchSpace={onSwitchSpace}
      onCreateSpace={onCreateSpace}
      onOpenSpaceSettings={() => openSpaceSettings('general')}
      onOpenPhoneApp={() => {
        openAppSettings();
        focusPhoneApp();
      }}
      onOpenArchived={onOpenArchived}
      onOpenSearch={() => setIsSearchOpen(true)}
      section={section}
      phone={isPhone}
      guideId={guide.id}
      pipPad={pipPad}
      onOpenAccounts={openSettings}
      lostAccount={lost}
      onSignInClaude={openClaudeSignIn}
      enginesRefreshKey={settingsClosedCount}
      engines={engines}
      kwants={kwants}
      channels={channels}
      teams={teams}
      teamsFailed={teamsFailed}
      teamsRetrying={teamsRetrying}
      onRetryTeams={retryTeams}
      kwantsFailed={kwantsFailed}
      kwantsRetrying={kwantsRetrying}
      onRetryKwants={retryKwants}
      selectedId={selectedId}
      isChannel={isChannel}
      selectedTeamId={selectedTeamId}
      busyKwants={busyKwants}
      busyTitles={busyTitles}
      doneKwants={doneKwants}
      browsingOwners={globes.owners}
      browsingBots={globes.bots}
      browserNeedsYou={browserNeedsYou}
      onWatchBrowser={watchOwner}
      botStatus={botStatus}
      needsYou={needsYouByKwant}
      needsYouTools={needsYouToolsByKwant}
      needsYouRows={isPhone && section === 'chats' ? needsYouRows(awayItems, needsYouByKwant, new Set(kwants.map((k) => k.id)), needsYouToolsByKwant) : undefined}
      attention={attention}
      onOpenNeedsYou={openNeedsRow}
      onSelectKwant={openBotRow}
      onSelectChannel={handleSelectChannel}
      onSelectTeam={handleSelectTeam}
      onUpdateTeamMembers={handleUpdateTeamMembers}
      onManageTeam={(team) => {
        setEditingTeam(team);
        playSfx('click');
      }}
      onEditKwant={(kwant) => {
        openAgentSettings(kwant);
      }}
      onSummonKwant={(team) => {
        setNewAgentTeam(team ?? null);
        setIsNewAgentOpen(true);
        playSfx('click');
      }}
      onCreateTeam={() => {
        setIsNewTeamOpen(true);
        playSfx('click');
      }}
      onCreateChannel={() => {
        setIsNewChannelOpen(true);
        playSfx('click');
      }}
      inboxCount={inboxCount}
      onOpenReview={(i: InboxItem) => {
        openItem(i.id, null);
        showPage('inbox', 'new');
      }}
      inboxActive={page === 'inbox'}
      onChat={page === 'chat'}
      onOpenInbox={() => {
        showPage('inbox');
        playSfx('click');
      }}
      parallelActive={page === 'parallel'}
      onOpenParallel={() => {
        showPage('parallel');
        playSfx('click');
      }}
      missionBoard={missionBoard}
      missionsActive={page === 'board'}
      onOpenMissions={() => {
        showPage('board');
        playSfx('click');
      }}
      todayActive={page === 'today'}
      onOpenToday={
        lifeOn
          ? () => {
              showPage('today');
              playSfx('click');
            }
          : undefined
      }
      businessActive={page === 'business'}
      onOpenBusiness={
        bizSpace
          ? () => {
              showPage('business');
              playSfx('click');
            }
          : undefined
      }
      pocketAppsActive={page === 'pocket'}
      routinesActive={page === 'routines' && !spaceSettingsTab}
      onOpenPocketApps={() => {
        showPage('pocket');
        playSfx('click');
      }}
      onOpenRoutines={() => {
        // From the sidebar, no card's Edit or Pause focus carries over.
        setRoutineFocus(null);
        openSpaceSettings('routines');
      }}
      pluginsActive={page === 'plugins' && !spaceSettingsTab}
      pluginCounts={pluginCounts}
      onOpenPlugins={() => openConnections()}
      devDeskActive={page === 'dev'}
      onOpenDevDesk={() => {
        showPage('dev');
        playSfx('click');
      }}
      onConnectDevGitHub={connectDevGitHub}
      ideaJarCount={ideaJarCount}
      ideaJarActive={page === 'jar'}
      onOpenIdeaJar={() => {
        showPage('jar');
        playSfx('click');
      }}
      onDropIdea={async (text) => {
        await dropIdea(space.id, text);
        wobbleJar();
        announceJar(JAR_DROPPED);
      }}
    />
  );

  // 22i: the "Needs you" strip above the composer: the open asks of the chat on screen, from the same
  // list as the Needs-attention rows, so both go the moment the item closes.
  const askHere: Here | null =
    page !== 'chat' || !selectedId ? null : openThreadId ? { thread: openThreadId, kwant: selectedId } : isChannel ? { channel: selectedId } : { direct: selectedId };
  // A failed hand-off or run also shows on its thread's strip (#700: Retry with a board task, else Done only).
  // errors-said-once B3: an ask about a push its pre-push card is holding only points at that card.
  const asks = markHolds(asksHere([...awayItems, ...awayFailed.filter(isHandOff)], askHere), devOn ? prepush.cards : []);
  stripAsksRef.current = asks;
  // failed-handoff-retry: the thread's failed hand-off with a board task; its chat notice's Retry reruns that task.
  // Mira's fix 1: the strip's one ask is a held push, so it steps aside while that card's buttons are on screen.
  const stripHoldCard = onlyHeldPush(asks);
  const stripHoldCardData = stripHoldCard ? prepush.cards.find((c) => c.id === stripHoldCard) : undefined;
  const stripHoldKey = stripHoldCardData ? `${stripHoldCardData.id}:${stripHoldCardData.status}:${stripHoldCardData.needs_you}` : '';
  const handOffTaskId = asks.map(handOffRetryTask).find((id): id is string => !!id) ?? null;
  const askHereKey = !askHere ? '' : 'thread' in askHere ? `t:${askHere.thread}` : 'channel' in askHere ? `c:${askHere.channel}` : `d:${askHere.direct}`;
  const runAsk = async (item: AwayItem, action: AskAction) => {
    playSfx('click');
    if (action === 'answer' || action === 'decide') return findAsk(item);
    if (action === 'check') {
      const card = prepush.cards.find((c) => c.id === item.prepush_hold?.card);
      if (!card) throw new Error('its check card isn’t here anymore');
      // Mira's fix 2: from the keyboard, focus lands on the card itself (never its buttons, so a second Enter can't
      // push); a tap or click doesn't move focus.
      // The strip only shows this chat's asks, so the card is normally on screen already: jump there now (no timer).
      const from = document.activeElement;
      const keyboard = from instanceof HTMLElement && from.matches(':focus-visible');
      const here = document.getElementById(`prepush-${card.id}`);
      if (!here) return openPrepush(card);
      jumpToCard(card.id);
      if (keyboard) here.focus({ preventScroll: true });
      return;
    }
    if (action === 'tools') return openToolsAt(item.tools_server_id ?? null, item.tools_server ?? null);
    if (action === 'browser') {
      const st = item.human_step_id ? humanStepsRef.current[item.human_step_id] : undefined;
      if (!st) return findAsk(item);
      pickPage(st.page_key);
      setIsVmPaneOpen(true);
      return;
    }
    if (action === 'run_again') {
      // routine-run-again: the routine runs again; the item leaves Needs you once the run starts.
      // 'skipped' (a run is still going) goes back to the strip, which says so in its hint (Mira's design check).
      return runAgain(item);
    }
    if (action === 'ask_again') {
      if (item.retry?.type !== 'approval') throw new Error('this ask has no approval to ask again');
      await awayApi.retryApproval(item.retry.approval_id);
    } else if (action === 'continue') {
      if (!item.message_id) throw new Error('its notice isn’t in this chat anymore');
      await chainBudgetApi.continue(item.message_id);
    } else {
      // Retry (#700 has no /api/waiting/:id/retry): an approval that ran out asks again, a failed task
      // or run retries its task, a stopped turn or reply sends the person's last message again.
      const route = retryRoute(item);
      if (!route) throw new Error('there’s nothing here to run again');
      if (route.via === 'approval') await awayApi.retryApproval(route.id);
      else if (route.via === 'task') {
        if ((await awayApi.retryTask(route.id)) === NOT_NOW) return 'skipped';
      } else {
        const asksFirst = action === 'retry' && item.check_question === true;
        let target = resendTarget(messages, item.message_id, asksFirst);
        if (!target) throw new Error('there’s no message of yours here to send again');
        if (asksFirst) {
          if (!(await awayApi.asksBeforeRetry())) throw new Error('this server would send it without asking first');
          // Mark handled and the message box work during that wait. Once the item is closed, here or on another device,
          // nothing would ask, so look again: the list first, then the chat, which has what they're sending right now.
          const { waiting } = await awayApi.get();
          target = resendTarget(messagesCacheRef.current[openCtx] ?? messages, item.message_id, asksFirst);
          // Their message closes the item too, so this reason goes first.
          if (!target) throw new RetryStopped('You’ve written in this chat since, so your earlier message wasn’t sent again.');
          if (!waiting.some((w) => w.id === item.id && w.check_question)) throw new RetryStopped('This is already handled, so your message wasn’t sent again.');
        }
        let notNow = false;
        const sent = await handleSendMessage(target.text, target.attachments, { retry: true, waitingId: item.id, onNotNow: () => (notNow = true) });
        if (notNow) return 'skipped';
        if (sent === false) throw new Error('your message wasn’t sent');
        if (typeof sent === 'string') throw new Error(sent);
      }
    }
    // Sent: the strip waits for the close event (design.md §2); the list refreshes in case it was missed.
    refreshAwayCount(300);
  };
  const dismissAsk = async (item: AwayItem): Promise<{ use: AskAction } | void> => {
    if (item.human_step_id && item.dismissable === undefined) {
      // An older server: a browser step clears by marking it done.
      const err = await answerHumanStep(item.human_step_id, 'done');
      if (err) throw new Error(err);
    } else {
      try {
        await awayApi.dismiss(item.id, dismissKind(item));
      } catch (e) {
        if (!(e instanceof AwayError)) throw e;
        // 409: it has its own answer, which tells the bot; the strip switches to that button.
        const use = e.status === 409 ? switchFor(e.code, item) : null;
        if (use) return { use };
        if (e.code === 'person_only') throw new Error('only you can clear it, from your own sign-in');
        if (e.code === 'not_found') {
          // Already gone on the server: it leaves the row and the strip now.
          setClearedAsks((prev) => new Set(prev).add(item.id));
          refreshAwayCount(300);
          return;
        }
        if (e.status === 404 || e.status === 405) throw new Error('this version can’t clear it yet. Update the app, or resolve it in the chat');
        throw e;
      }
    }
    // Cleared at once, with its sidebar row, before the server's close event (design.md §2).
    setClearedAsks((prev) => new Set(prev).add(item.id));
    refreshAwayCount(300);
  };
  // team-needs-you-lands: in a team chat, a member who needs you elsewhere (its thread, its 1:1) gets one quiet line
  // in the strip, since that ask never shows here. The oldest first; it goes once the ask closes. Another ask of that
  // member's in this strip doesn't count (rowInStrip), or the one its row names would be out of reach.
  const stripTeam = isChannel && page === 'chat' ? currentTeam : null;
  const teamWaitsElsewhere = stripTeam
    ? needsElsewhere(waitingMembers(attention, memberIdsOf(stripTeam)), asks, (id) => {
        const st = latestOpenStep(humanSteps, id);
        return !st ? null : st.thread_id ? 'thread' : st.channel_id ? 'channel' : 'chat';
      })
    : null;
  const teamWords = teamWaitsElsewhere && elsewhereWords(teamWaitsElsewhere);
  // bot-row-opens-chat: a bot's row always opens its chat, so the chat carries the one click to what the bot waits on
  // when that isn't already on screen here: a review (Needs you page), an ask in a thread or another chat, a browser
  // step, or a stuck run's item. When the row's own item is in this chat's strip, it is left to the strip (rowInStrip).
  const botWaits = !isChannel && page === 'chat' && currentKwant ? attention?.find((a) => a.kwant.id === currentKwant.id) : undefined;
  // bot-row-followups: the chat header's status from the same attention row and rule as the sidebar row (a working
  // bot says Working for ranks 2–4, statusLine.ts liveLineHides), never from the live turn alone.
  const headAttention = botWaits
    ? attentionStatus(botWaits, {
        working: liveLineHides(busyKwants[botWaits.kwant.id], botWaits.rank),
        stopped: !!botWaits.item && stoppedByOutage(botWaits.item),
      })
    : undefined;
  // statusbar-reads-row F1 (Mira): the bar takes the header's rule, so a bot working in another chat says Working there
  // too. Same hook as the header (ChatView headWorking).
  const headBotWorking = useKwantWorking(!isChannel && page === 'chat' ? currentKwant?.id : undefined);
  const openedFinished =
    botWaits && chatOpenedFrom?.kwantId === botWaits.kwant.id
      ? unreadFinished(awayDone?.finished ?? [], botWaits.kwant.id, chatOpenedFrom.since, chatOpenedFrom.until)
      : undefined;
  const chatWait = chatWaits(botWaits, { inStrip: rowInStrip(botWaits, asks), finished: openedFinished });
  const waitsOwnText = chatWait?.kind === 'attention' ? rowText(chatWait.row) : undefined;
  const waitsHere =
    botWaits && chatWait
      ? {
          kwantId: botWaits.kwant.id,
          name: botWaits.kwant.name,
          avatar: botWaits.kwant.avatar_sprite,
          // bot-row-followups: a finished item reads "Finished: <title>" in the calm colour, and Open lands where it finished.
          text:
            chatWait.kind === 'finished'
              ? finishedLine(chatWait.item)
              : waitsText(chatWait.row, (id) => {
                  const st = latestOpenStep(humanSteps, id);
                  return !st ? null : st.thread_id ? 'thread' : st.channel_id ? 'channel' : 'chat';
                }),
          // The line may be cut with "…", so Open's name has the whole text.
          openLabel:
            chatWait.kind === 'finished'
              ? `Open what ${botWaits.kwant.name} finished${chatWait.item.title ? `: ${chatWait.item.title}` : ''}`
              : waitsOwnText
                ? `Open: ${waitsOwnText}`
                : chatWait.row.rank === 3
                  ? `Open ${botWaits.kwant.name}’s result`
                  : chatWait.row.review && !chatWait.row.needs
                    ? `Open ${botWaits.kwant.name}’s review`
                    : undefined,
          calm: chatWait.calm,
          onOpen: () => {
            playSfx('click');
            if (chatWait.kind === 'finished') {
              setChatOpenedFrom(null);
              return openNeedsRow({ kwant_id: botWaits.kwant.id, line: finishedLine(chatWait.item), item: chatWait.item });
            }
            openAttention(chatWait.row);
          },
        }
      : null;
  const needsYouStrip = (
    <NeedsYouStrip
      elsewhere={
        waitsHere ??
        (teamWaitsElsewhere && teamWords && {
          kwantId: teamWaitsElsewhere.row.kwant.id,
          name: teamWaitsElsewhere.row.kwant.name,
          avatar: teamWaitsElsewhere.row.kwant.avatar_sprite,
          ...teamWords,
          onOpen: () => {
            playSfx('click');
            openAttention(teamWaitsElsewhere.row);
          },
        })
      }
      asks={asks}
      onAction={runAsk}
      onDismiss={dismissAsk}
      onShow={(item, o) => findAsk(item, o?.quiet)}
      onOpenInbox={() => showPage('inbox', 'new')}
      focusKey={stripFocusKey}
      opensOn={stripOpensOn}
      hereKey={askHereKey}
      phone={isPhone}
    />
  );

  const away = (
    <InboxNew
      titled
      onOpen={openAwayItem}
      onCounts={setAwayCount}
      extraNeeds={stripsWaiting}
      onApprovalResolved={dropApproval}
      onOpenConnections={openConnections}
      onOpenTools={openToolsAt}
      steps={humanSteps}
      onCrumb={(c) => showPage(c === 'board' ? 'board' : 'dev')}
      onOpenMessage={openRunResult}
      onEditRoutine={(id) => handleOpenRoutine(id, 'edit')}
      placeName={(id) => {
        const c = id ? channels.find((x) => x.id === id) : null;
        return c ? channelLabel(c.name) : null;
      }}
      top={
        <>
          <PrepushNeedsYou cards={prepush.cards} names={kwantNames} onOpen={openPrepush} acted={prepush.acted} onWaiting={setPrepushRows} />
          <SpendStopNeedsYou refreshKey={spendStopSeq} onOpenSettings={openUsageSettings} onWaiting={setSpendRows} />
          <SignInEndsNeedsYou item={signInEnds.item} onSignIn={openSettings} onPutAway={signInEnds.putAway} onOpened={refreshProfiles} onWaiting={setEndRows} />
          {/* Each block here has a key of its own: with the same key, React kept old copies on the page. */}
          {missionBoard && (
            <GoalsNeedYou
              key={`goals:${space.id}`}
              onWaiting={setGoalRows}
              onOpen={(id) => {
                showPage('board');
                openGoalOnBoard(id);
              }}
            />
          )}
          <ProposedFactsNeedYou key={`facts:${space.id}`} facts={proposedFacts.facts} names={kwantNames} onChanged={proposedFacts.reload} onWaiting={setFactRows} />
          <BudgetNeedsYou onRaise={raiseBudget} onWaiting={setBudgetRows} />
          <WorkFilesNeedsYou spaceId={space.id} names={kwantNames} onWaiting={setWorkFilesRows} />
          {/* cb5b: the watchdog's open findings, after the other strips (Mira's design.md). */}
          <WatchdogNeedsYou key={`watchdog:${space.id}`} onWaiting={setWatchdogRows} onOpen={openWatchdogFinding} onOpenTask={missionBoard ? (id) => { setPendingTaskId(id); showPage('board'); } : undefined} />
        </>
      }
    />
  );
  // The board card, drawer and Dev desk open review items here (crumb set by the caller).
  inboxNav.go = () => showPage('inbox', 'new');
  const backToList = isPhone ? () => { setPage('chat'); setPhoneView('list'); } : undefined;
  const parallel = <ParallelPage onBack={backToList} />;
  // plugins-page: apps, tool servers, Telegram and notes from bots (AI accounts stay in Settings).
  const pluginsPage = (
    <PluginsPage
      key={space.id}
      spaceId={space.id}
      spaceName={space.name}
      spaceMode={space.approvals}
      kwants={kwants}
      kwantsFailed={kwantsFailed}
      onBack={backToList}
      refresh={toolsRefresh}
      onManageTools={() => setIsMcpOpen(true)}
      onAddServer={() => { setMcpStartAdding(true); setIsMcpOpen(true); }}
      onOpenLooseEnds={() => showPage('inbox', 'loose')}
      focusNote={toolNoteFocus}
      onClearFocusNote={() => setToolNoteFocus(null)}
      focusConnection={connectionFocus}
      onFocusConnectionDone={() => setConnectionFocus(null)}
      connectApp={connectApp}
      onConnectAppDone={() => setConnectApp(null)}
      onSignIn={signInToServer}
      onOpenNoteWhere={(w) => openPlace({ channel_id: w.channel_id, kwant_id: w.direct_kwant_id, thread_id: w.thread_id, card_id: w.message_id })}
    />
  );
  const missionNames = Object.fromEntries(kwants.map((k) => [k.id, k.name]));
  const missionAvatars = Object.fromEntries(kwants.map((k) => [k.id, k.avatar_sprite ?? '']));
  const missionTurns = useMemo(() => Object.values(turns), [turns]);
  const missionRooms = useMemo(() => Object.fromEntries(channels.map((c) => [c.id, c.name])), [channels]);
  const missionThreadTitles = useMemo(
    () => Object.fromEntries(Object.values(threadsByKwant).flatMap((list) => (list ?? []).map((t) => [t.id, t.title]))),
    [threadsByKwant],
  );
  const missionsPage = (
    <MissionBoardPage
      key={space.id}
      spaceId={space.id}
      names={missionNames}
      avatars={missionAvatars}
      onBack={backToList}
      // #1813: the empty board's one action lands in the first team's chat (Home when there is no team yet)
      onGiveTask={() => (teams[0] ? handleSelectTeam(teams[0]) : openHome())}
      onOpenChat={(t, place) => {
        const c = place ?? sourceChat(t);
        if (!c) return;
        if (c.kwantId && c.threadId) return openThread(c.kwantId, c.threadId);
        if (!openTarget({ channel_id: c.channelId, kwant_id: c.kwantId })) pushToast('That chat no longer exists.');
      }}
      turns={missionTurns}
      teams={teams}
      rooms={missionRooms}
      threadTitles={missionThreadTitles}
      onOpenPlace={(c) => {
        if (c.kwantId && c.threadId) return openThread(c.kwantId, c.threadId);
        if (!openTarget({ channel_id: c.channelId, kwant_id: c.kwantId })) pushToast('That chat no longer exists.');
      }}
      openTaskId={pendingTaskId}
      onOpenedTaskId={() => setPendingTaskId(null)}
      openMissionId={pendingMissionId}
      openWatchReport={pendingWatchReport}
      onOpenedMissionId={() => {
        setPendingMissionId(null);
        setPendingWatchReport(false);
      }}
    />
  );
  const loose = (
    <LooseEndsPage
      key={`loose-${looseAddImap}`}
      onOpenChat={openThread}
      addImap={looseAddImap > 0}
    />
  );
  const inbox = <InboxPage tab={inboxTab} onTab={setInboxTab} count={inboxUnread} onBack={backToList} newPage={away} loosePage={loose} />;
  // away-p1b-move-ui: a moved space's chat can't send from here (P1b); the composer says where it runs.
  const movedComposer = space.moved ? <MovedComposer space={space} servers={moveServers} /> : undefined;
  // new-look-layers 1a: the desktop status bar sits at the bottom of the main sheet: a chat's own line (ChatView draws it
  // under the chat column), or only the update chip on a page view (plan.md L4). The phone has none (0.12.9).
  // new-look-layers 1a: one status bar, at the bottom of the main sheet. In a chat it is the bot's line; on a page view it
  // holds only the update chip (plan.md L4). The phone has none.
  const sheetStatusBar = (inChat: boolean) => (
    <>{!isPhone && <StatusBar bot={inChat ? barBot : null} contextId={inChat ? openCtx || null : null} turn={inChat ? barTurn : null} action={inChat ? barAction : null} status={inChat ? headStatusLine({ working: headBotWorking, attention: headAttention }) : undefined} steps={inChat && barTurn ? activityHere?.steps ?? null : null} engines={engines.engines} profiles={profiles} spaceId={space.id} />}</>
  );
  const chatStatusBar = isPhone ? null : sheetStatusBar(true);
  const pageStatusBar = isPhone ? null : sheetStatusBar(false);
  // archived-channel-quiet: read-only, so everything that asks, sends or reacts is left out. Spread last, so it wins.
  const readOnlyProps: Partial<React.ComponentProps<typeof ChatView>> =
    readOnlyChat && currentChannel
      ? {
          archivedBar: <ArchivedBar key={currentChannel.id} paused={currentChannel.paused_routines} onRestore={() => handleRestoreChannel(currentChannel)} />,
          dropOff: true,
          home: undefined,
          pendingApprovals: [],
          approvalsTip: undefined,
          prepush: undefined,
          suggestions: [],
          onReact: undefined,
          onEditInstructions: undefined,
          onChangeDecision: undefined,
          onSendToOtherBot: undefined,
          needsYouStrip: undefined,
          needsYouOpen: false,
        }
      : {};
  const chat = (
        <ChatView
          spaceId={space.id}
          cardLines={teamCardLines}
          headAttention={headAttention}
          movedComposer={movedComposer}
          sheetTail={chatStatusBar}
          sendFail={sendFail?.error ?? null}
          onDismissSendFail={() => setSendFails((all) => all.filter((f) => f !== sendFail))}
          sendTakenUp={sendTakenUp}
          removed={removedHere}
          onToast={pushToast}
          onOpenRoutineHistory={handleOpenRoutineHistory}
          heldNotes={heldNotes}
          dropOff={!!spaceSettingsTab}
          title={chatTitle}
          subtitle={chatSubtitle}
          spaceName={space.name}
          onBack={isPhone ? phoneBackFromChat : undefined}
          headerLead={sideToggle}
          messages={viewingHistory ? historyWindow.messages : messages}
          viewingHistory={viewingHistory}
          onJumpToLatest={() => setHistoryWindow(null)}
          earlier={!openCtx || viewingHistory ? undefined : chatStart[openCtx] ? 'start' : olderLoading === openCtx ? 'loading' : 'more'}
          startLabel={startLabel({ thread: !!openThreadId, channel: isChannel, title: chatTitle })}
          onLoadEarlier={() => loadOlder(openCtx)}
          stream={isCurrentContextStreaming ? streamStore : NO_STREAM}
          pendingApprovals={approvalsHere}
          prepush={
            devOn && currentKwant && !viewingHistory ? (
              <PrepushThread
                cards={threadCards(prepush.cards, currentKwant.id)}
                all={prepush.cards}
                bot={currentKwant.name}
                live={prepush.live}
                onOverride={prepushOverride}
                onSendAgain={(text) => handleSendMessage(text, [], { quiet: true }).then((r) => r === true, () => false)}
                approvals={approvalsHere}
                onOpenApproval={setHighlightMessageId}
                onOpenCard={openPrepush}
              />
            ) : devOn && isChannel && !viewingHistory && pointerMemberIds.length > 0 ? (
              // 0.8.1 F3: team chats and channels get one pointer line per member bot; the card stays in the 1:1.
              <PrepushPointers
                cards={prepush.cards}
                memberIds={pointerMemberIds}
                names={kwantNames}
                onOpen={openPrepushFromTeam}
                onOpenInbox={() => showPage('inbox')}
                avatar={(id, name) => <ModernAvatar role={name} name={name} size={20} kwantId={id} />}
              />
            ) : undefined
          }
          settledApprovals={settledByTime(approvalsForChat(settledApprovals, openChat))}
          home={chatHome}
          isStreaming={isCurrentContextStreaming}
          streamingSpeakerName={live[openCtx] || undefined}
          onSendMessage={handleSendMessage}
          onNewPocketApp={() => setPocketSheet({ startKit: null, fromPage: false })}
          pocketTeaser={kitsTeaser(galleryKits(pocketSettings.kits))}
          onReact={handleReact}
          onResolveApproval={handleResolveApproval}
          approvalsTip={
            approvalsTip ? (
              <ApprovalsTip
                spaceName={space.name}
                allows={approvalsTip.allows}
                busy={approvalsTip.busy}
                error={approvalsTip.error}
                onAccept={acceptApprovalsTip}
                onDismiss={dismissApprovalsTip}
              />
            ) : undefined
          }
          kwants={kwants}
          teams={teams}
          suggestions={hostedFirstAnswer ? NO_SUGGESTIONS : chatSuggestions}
          discussionState={isDiscussionActiveHere ? discussionState : { inProgress: false }}
          routingState={isCurrentContextStreaming ? routingState : null}
          onCancelDiscussion={handleCancelDiscussion}
          working={workingHere}
          workingStopping={stoppingHere}
          onStopTurn={stopTurn}
          onStopAll={stopAllHere}
          teamMembers={currentTeamMembers}
          teamLeadId={currentTeam?.lead_kwant_id ?? null}
          frameworkTeam={currentTeam ? (currentTeam as FrameworkTeam) : null}
          teamId={activeSandboxId}
          teamName={activeSandboxName}
          workspacePath={currentTeam?.workspace_path}
          repoUrl={currentTeam?.repo_url}
          onManageTeam={
            currentTeam
              ? () => {
                  setEditingTeam(currentTeam);
                  playSfx('click');
                }
              : undefined
          }
          onEditKwant={
            currentKwant
              ? () => {
                  openAgentSettings(currentKwant);
                }
              : undefined
          }
          onOpenSkills={(kwantId) => openSkillsRef.current(kwantId)}
          engines={engines.engines}
          profiles={profiles}
          onSetBotModel={setBotModel}
          isVmPaneOpen={isVmPaneOpen}
          onToggleVmPane={() => setIsVmPaneOpen((prev) => !prev)}
          activeUrl={activeUrl}
          pageTitle={pageTitle}
          screenshotBase64={screenshotBase64}
          browserError={browserError}
          isRunning={isVmRunning}
          terminalLogs={terminalLogs}
          onRefreshVm={handleRefreshVm}
          onRestartVm={handleRestartVm}
          onNavigateVm={handleNavigateVm}
          vmApprovalsOff={space.approvals === 'off' || kwants.some(approvalsOff)}
          vmCaptchaStep={captchaStepFor(humanSteps, activeSandboxId)}
          vmHumanStep={openStepFor(humanSteps, activeSandboxId)}
          onWatchBrowser={liveBrowsing[activeSandboxId] ? () => setIsVmPaneOpen(true) : undefined}
          vmSwitcher={vmSwitcher}
          onVmStepDone={(id) => answerHumanStep(id, 'done')}
          vmSolveRequest={solveRequest}
          vmPagePick={pagePick}
          vmBotNames={kwantNames}
          vmRunning={ownerStillRunning(activeSandboxId, runningTurns, channels, teamOfCh)}
          onVmOpenByPerson={openPaneByPerson}
          onVmTouch={markPaneTouched}
          onVmUsage={setPaneUsage}
          vmClosing={paneClosing}
          vmOpenedByBot={paneOpenedBy?.by === 'bot'}
          sideTasks={sideTasks}
          panelTools={panelTools}
          vmShowOnceBot={currentKwant && !currentTeam ? { id: currentKwant.id, name: currentKwant.name } : undefined}
          pinned={pinned}
          onEditInstructions={
            isChannel && currentChannel
              ? () => {
                  setEditingChannelInstructions(currentChannel);
                  playSfx('click');
                }
              : undefined
          }
          onContinueFrom={canContinueHere ? handleContinueFrom : undefined}
          threadKind={shownThread?.kind ?? null}
          handOffTaskId={handOffTaskId}
          stripRetry={stripOwnsRetry(asks)}
          threadCreatedBy={shownThread?.created_by ?? null}
          threadTitle={shownThread?.title ?? null}
          continuedFrom={continuedFrom}
          focusComposerKey={focusComposerKey}
          highlightMessageId={highlightMessageId}
          highlightRing={!!ringId && ringId === highlightMessageId}
          onHighlightDone={() => {
            setHighlightMessageId(null);
            setRingId(null);
          }}
          needsYouStrip={needsYouStrip}
          needsYouOpen={asks.length > 0}
          stripQuestionBots={asks.filter((a) => askAction(a) === 'answer').map((a) => a.kwant_id)}
          stripOnlyApproval={onlyLiveApproval(asks)}
          stripHoldCard={stripHoldCard}
          stripHoldKey={stripHoldKey}
          stripHasApproval={stripHasLiveApproval(asks)}
          subHeader={subHeader}
          threadLine={isPhone && threadBarProps ? <ThreadPicker {...threadBarProps} /> : undefined}
          notice={
            setupBanner ?? (
              <>
                {devSuggest}
                {devSuggestStatus}
              </>
            )
          }
          topCard={
            isChannel && currentTeam ? (
              <TeamNeedsTop
                team={currentTeam}
                canRun={canRun !== false}
                personPosts={messages.filter((m) => m.sender_role === 'user').length}
                refreshKey={settingsClosedCount}
                onAddAccount={setupAction}
                onOpenNeed={(opens) => openTeamNeed(opens, currentTeam)}
              />
            ) : getStartedCard && messages.length > 0 ? (
              getStartedCard
            ) : undefined
          }
          welcome={getStartedCard && messages.length === 0 ? getStartedCard : undefined}
          onOpenAccounts={openSettings}
          onOpenUsage={openUsageSettings}
          budgetBotId={!isChannel ? currentKwant?.id ?? null : null}
          onRaiseBudget={raiseBudget}
          onOpenComputerSettings={openComputerSettings}
          onChangeTeamFolder={(teamId) => {
            const t = teams.find((x) => x.id === teamId);
            if (!t) return;
            setEditingTeamFocusWs('folder');
            setEditingTeam(t);
          }}
          onEditBot={(name) => {
            const k = kwants.find((x) => x.name === name) ?? kwants.find((x) => x.name.toLowerCase() === name.toLowerCase());
            if (k) openAgentSettings(k, 'profile');
          }}
          canRun={canRun}
          ollamaReady={ollamaReady}
          onRecheckEngines={() => void engines.recheck()}
          recheckingEngines={engines.rechecking}
          titleExtra={
            workingBadge || skillsBadge || approvalsBadge ? (
              <>
                {approvalsBadge}
                {workingBadge}
                {skillsBadge}
              </>
            ) : null
          }
          queued={queuedHere}
          queuedBeside={queuedBeside}
          renderDelegation={renderDelegation}
          switchNotes={switchNotes}
          renderQuestion={renderQuestion}
          renderMcpSuggestion={renderMcpSuggestion}
          renderConnectionSuggestion={renderConnectionSuggestion}
          renderBotAction={renderBotAction}
          renderBotPlan={renderBotPlan}
          onOpenToolNote={openToolNote}
          onOpenTeamRules={openTeamRules}
          onOpenConnections={openConnections}
          renderWatchReport={renderWatchReport}
          renderHire={renderHire}
          renderRouteChoice={renderRouteChoice}
          rerouteTargets={openThreadId ? [] : rerouteTargetsFor(currentChannel, kwants)}
          onSendToOtherBot={openThreadId ? undefined : handleSendToOtherBot}
          awaitingAnswer={awaitingHere}
          awaitingBrowser={awaitingBrowserHere}
          awaitingTools={awaitingToolsHere}
          awaitingBot={awaitingBotHere}
          liveActivity={isCurrentContextStreaming ? activityHere : null}
          liveSince={isCurrentContextStreaming ? openTurnSince(turns, openCtx, activityHere?.turnId) : null}
          offline={connection === 'offline'}
          liveAudit={liveAudit}
          renderHumanStep={renderHumanStep}
          contextKey={openCtx}
          deciding={decidingHere ? { botName: kwantName(decidingHere.kwantId) ?? chatTitle, consulted: decidingHere.consulted } : null}
          onChangeDecision={handleChangeDecision}
          helpButton={isPhone ? <GuideHelpButton guide={guide} phone /> : undefined}
          monitor={monitorPill}
          guideLiveLine={isPhone ? (pipPad ? PIP_PHONE_LINE : null) : guide.id ? 'I’m the face in the rail.' : null}
          guideId={guide.id}
          {...readOnlyProps}
        />
  );
  // The view on screen, for the address bar; and views asked for from outside (the rail's gear,
  // Back and Forward). The board stays the view while its setting loads; the pane shows a chat if it's off.
  const currentView: SpaceView | null = spaceSettingsTab
    ? settingsScope === 'app'
      ? { kind: 'settings', scope: 'app', page: appSettingsPage }
      : { kind: 'settings', scope: 'space', tab: spaceSettingsTab }
    : page === 'inbox'
      ? { kind: 'inbox', tab: inboxTab }
      : page === 'chat' || page === 'today' // kwant Life F1: Today has no address until Life ships.
        ? null
        : { kind: page };
  const viewKey = currentView ? viewSegment(currentView) : '';
  const viewChangeRef = useRef(onViewChange);
  viewChangeRef.current = onViewChange;
  const currentViewRef = useRef(currentView);
  currentViewRef.current = currentView;
  useEffect(() => {
    viewChangeRef.current?.(currentViewRef.current);
  }, [viewKey]);
  const applyViewRef = useRef<(v: SpaceView | null) => void>(() => undefined);
  applyViewRef.current = (v) => {
    if (!v) {
      if (spaceSettingsTab) closeSpaceSettings();
      setPage('chat');
      return;
    }
    if (v.kind === 'settings') return v.scope === 'app' ? openAppSettings(v.page) : openSpaceSettings(v.tab, v.section);
    showPage(v.kind, v.kind === 'inbox' ? v.tab : 'new');
  };
  useEffect(() => {
    if (viewRequest) applyViewRef.current(viewRequest.view);
  }, [viewRequest?.seq]);

  const jarBots = useMemo(() => kwants.map((k) => ({ id: k.id, name: k.name, role: k.title || null })), [kwants]);
  const jarPage = (
    <IdeaJarView
      key={space.id}
      spaceId={space.id}
      spaceName={space.name}
      bots={jarBots}
      onOpenMission={(id) => {
        setPendingMissionId(id);
        showPage('board');
      }}
      onOpenSettings={() => {
        setSettingsFocusRow('idea-jar');
        openAppSettings(appSettingsPageForRow('idea-jar'));
      }}
    />
  );
  const attentionRankOf = new Map((attention ?? []).map((a) => [a.kwant.id, a.rank]));
  const devDeskPage = <DevDeskView key={space.id} spaceId={space.id} spaceName={space.name} onBack={backToList} onOpenLooseEnds={connectDevGitHub} teams={devTeamRefs(teams, kwants)} bots={kwants.map((k) => ({ id: k.id, name: k.name, role: k.title, rank: attentionRankOf.get(k.id) }))} defaultBotId={!isChannel ? selectedId : null} onOpenTask={missionBoard ? (id) => { setPendingTaskId(id); showPage('board'); } : undefined} onOpenChat={(id, thread) => { if (thread) { openThread(id, thread); return; } if (!openTarget({ channel_id: null, kwant_id: id })) pushToast('That bot no longer exists.'); }} onOpenApproval={openChangeApproval} />;
  const pocketPage = (
    <PocketAppsPage
      key={space.id}
      phone={isPhone}
      refreshKey={pocketMade}
      onBack={backToList}
      onUse={(kit) => setPocketSheet({ startKit: kit, fromPage: true })}
      onOpenPocket={(p) => {
        const owner = kwants.find((k) => k.id === p.owner_kwant_id);
        if (owner) handleSelectKwant(owner);
        else pushToast('That bot no longer exists.');
      }}
    />
  );
  const todayPage = <TodayPage key={space.id} spaceId={space.id} phone={isPhone} onOpenMenu={backToList} onOpenSettings={() => openSpaceSettings(lifeApi.ready ? 'life' : 'general')} />;
  // A phone and a wide window draw the page in different places, so a turned phone builds it anew: its add box's words
  // wait here (a ref: typing draws nothing else), until the page closes.
  const addBoxKept = useRef(emptyAddBox());
  const routinesPage = (
    <RoutinesPage
      key={space.id}
      addBoxKept={addBoxKept}
      kwants={kwants}
      channels={channels}
      focus={routineFocus}
      space={space}
      phone={isPhone}
      onBack={backToList}
      onOpenSettings={() => {
        setSettingsFocusRow('automation-discovery');
        openAppSettings(appSettingsPageForRow('automation-discovery'));
      }}
      onOpenRunResult={openRunResult}
      onOpenRunCard={openRunCard}
    />
  );
  const businessPage = (
    <Suspense fallback={<main className="flex-1 kw-main-sheet" aria-busy="true" aria-label="Opening Business" />}>
      <BusinessView
        key={space.id}
        spaceId={space.id}
        kwants={kwants}
        phone={isPhone}
        onBack={backToList}
        onBotsAdded={(bots) => setKwants((prev) => [...prev, ...bots.filter((b) => !prev.some((k) => k.id === b.id))])}
        onBotsChanged={(bots) => setKwants((prev) => prev.map((k) => ({ ...k, ...bots.find((b) => b.id === k.id) })))}
        onOpenBot={(id) => {
          const k = kwants.find((x) => x.id === id);
          if (k) handleSelectKwant(k);
          else pushToast('That bot no longer exists.');
        }}
        onOpenInbox={() => showPage('inbox')}
        onOpenConnectors={() => openSpaceSettings('apps')}
        onOpenRoutines={() => openSpaceSettings('routines')}
      />
    </Suspense>
  );
  const mainPane = needsSetup ? setupChecklist : page === 'today' && lifeOn ? todayPage : page === 'business' ? businessPage : page === 'routines' ? routinesPage : page === 'plugins' ? pluginsPage : page === 'pocket' ? pocketPage : page === 'parallel' ? parallel : page === 'board' && missionBoard ? missionsPage : page === 'dev' && devOn ? devDeskPage : page === 'jar' ? jarPage : page === 'inbox' ? inbox : !loaded ? (
    <main className="flex-1 flex items-center justify-center text-meta text-zinc-500">
      <Loader2 size={14} className="mr-2 animate-spin motion-reduce:animate-none" aria-hidden="true" /> Opening {space.name}…
    </main>
  ) : liveGate === 'miss' ? (
    <LiveMissPage
      chatLabel={isChannel ? (currentTeam?.name ? `@${currentTeam.name}` : currentChannel?.name ? `#${currentChannel.name}` : '') : currentKwant?.name ? `@${mentionHandle(currentKwant.name)}` : ''}
      kind={isChannel ? 'place' : 'bot'}
      onOpenChat={() => setLiveGate(null)}
      onBack={isPhone ? () => { setLiveGate(null); setPhoneView('list'); } : undefined}
    />
  ) : liveGate === 'pending' ? (
    <main className="flex-1 flex items-center justify-center text-meta text-zinc-500">
      <Loader2 size={14} className="mr-2 animate-spin motion-reduce:animate-none" aria-hidden="true" /> Opening the live page…
    </main>
  ) : chat;

  // new-look-layers 1a: a chat brings its own sheet (ChatView); any other view gets the page sheet below.
  const chatShown = mainPane === chat;
  // new-look-layers 5: the pages whose PageHeader holds Show sidebar in its lead slot.
  const titledPage = mainPane === routinesPage || mainPane === pluginsPage || mainPane === missionsPage || mainPane === devDeskPage || mainPane === jarPage || mainPane === inbox;
  const phoneTabs: Array<PhoneTabItem<PhoneTab>> = [
    { id: 'chats', label: 'Chats', icon: <MessageSquare size={20} aria-hidden="true" /> },
    { id: 'bots', label: 'Bots', icon: <Users size={20} aria-hidden="true" /> },
    // needs-you-one-count R1: the one Needs you number, amber when above 0, no badge at 0.
    { id: 'needs', label: NEEDS_YOU_LABEL, icon: <Hand size={20} aria-hidden="true" />, badge: inboxCount, badgeTone: 'amber', badgeNoun: 'waiting on you' },
    {
      id: 'pinned',
      label: 'Pinned',
      icon: (
        <span key={jarWobble} className={`flex h-5 w-5 items-center justify-center ${jarWobble ? 'kw-jar-wobble' : ''}`}>
          <Pin size={20} aria-hidden="true" />
        </span>
      ),
    },
    { id: 'more', label: 'More', icon: <MoreHorizontal size={20} aria-hidden="true" /> },
  ];
  const guideBot = kwants.find((k) => k.id === guide.id);
  const phoneTop = (withNew: boolean) => (
    <div className="shrink-0 flex items-center gap-0.5" data-phone-top>
      {monitorPill}
      {withNew && (
        <NewMenu
          section="top bar"
          phone
          sheet
          onBot={() => {
            setNewAgentTeam(null);
            setIsNewAgentOpen(true);
            playSfx('click');
          }}
          onTeam={() => {
            setIsNewTeamOpen(true);
            playSfx('click');
          }}
          onChannel={kwants.length > 0 ? () => { setIsNewChannelOpen(true); playSfx('click'); } : undefined}
        />
      )}
      <button type="button" onClick={() => setIsSearchOpen(true)} aria-label={`Search ${space.name}`} data-phone-search data-preload="search" className="h-11 w-11 inline-flex items-center justify-center rounded-lg text-zinc-400 hover:text-zinc-50 hover:bg-ink/[0.06] kw-focus">
        <Search size={20} aria-hidden="true" />
      </button>
    </div>
  );
  const phonePinned = (
    <PhonePinned
      spaceId={space.id}
      ideaJarCount={ideaJarCount}
      onOpenIdeaJar={() => showPage('jar')}
      devOn={!!devOn}
      onOpenDevDesk={() => showPage('dev')}
      devTeams={devTeamRefs(teams, kwants)}
      onOpenPocketApps={() => showPage('pocket')}
      onOpenToday={lifeOn ? () => showPage('today') : undefined}
      onOpenRoutines={() => {
        setRoutineFocus(null);
        openSpaceSettings('routines');
      }}
      onOpenMissions={missionBoard ? () => showPage('board') : undefined}
      onOpenParallel={() => showPage('parallel')}
    />
  );
  const phoneMore = (
    <PhoneMore
      spaceName={space.name}
      // Nothing can run yet: the fix is in Accounts, so start there (as the old Space tab did)
      onOpenSpaceSettings={() => (canRun === false ? openSpaceSettings('apps', 'accounts') : openSpaceSettings('general'))}
      onOpenPlugins={() => openConnections()}
      pluginCounts={pluginCounts}
      onOpenAppSettings={(pg) => openAppSettings(pg)}
      guide={guideBot ? { id: guideBot.id, name: guideBot.name, avatar_sprite: guideBot.avatar_sprite } : null}
      onAskPip={guideBot ? openPipChat : undefined}
      onShowMeAround={() => openGuidePanel('help')}
      onThisPhone={() => {
        openAppSettings();
        focusPhoneApp();
      }}
    />
  );
  const showPhoneList = isPhone && phoneView === 'list' && !needsSetup;
  const routinesShown = mainPane === routinesPage && !showPhoneList;
  useEffect(() => {
    if (!routinesShown) addBoxKept.current = emptyAddBox();
  }, [routinesShown]);
  const readyBots = useMemo(() => kwants.map((k) => ({ id: k.id, name: k.name, role: k.avatar_sprite })), [kwants]);

  return (
    <ReadyTeamsProvider
      space={space.id}
      bots={readyBots}
      teams={teams}
      onChanged={refreshRoster}
      onOpenTeam={(t, channelId) => void openNewTeamChat(t, channelId)}
      onUndone={handleTeamUndone}
      readyAccounts={readyAccounts}
      onOpenAccounts={() => openSpaceSettings('apps', 'accounts')}
    >
    {/* overflow: clip, not just hidden: a hidden box can still be scrolled from script (scrollIntoView), which
        once slid the whole chat under its header (P1-7). Browsers without clip keep hidden. */}
    <div className="relative flex-1 min-w-0 h-full flex flex-col max-md:bg-surface-main text-zinc-100 overflow-hidden [overflow:clip]" data-space={space.id}>
      {/* new-look-layers 1a: on desktop the sidebar and the main sheet float on the canvas, the shell gap between them.
          overflow stays visible on desktop so the panes' shadows aren't cut at the gap. */}
      <div ref={contentRef} className={`flex-1 min-h-0 flex ${isPhone ? 'flex-col' : 'kw-space-row'}`}>
        {isPhone ? (
          <>
            {showPhoneList || needsSetup ? (
              <div className="flex-1 min-h-0 flex flex-col">
                {needsSetup ? (
                  <>
                    {/* U-4: the Bots tab has "+ Team", "+ Bot" and the ready-teams box with zero bots, as on desk.
                        It gets the full height: split with the checklist, the box was cut in half. */}
                    {phoneTab === 'bots' ? (
                      sidebar('bots')
                    ) : (
                      <>
                        {sidebar('chats')}
                        {setupChecklist}
                      </>
                    )}
                  </>
                ) : phoneTab === 'pinned' && page === 'jar' ? (
                  <main id="main-pane" tabIndex={-1} className="flex-1 min-h-0 flex focus:outline-none" data-main-pane>{jarPage}</main>
                ) : phoneTab === 'pinned' ? (
                  sidebar('chats', { top: phoneTop(false), body: phonePinned })
                ) : phoneTab === 'more' ? (
                  sidebar('chats', { top: phoneTop(false), body: phoneMore })
                ) : (
                  sidebar(phoneTab === 'bots' ? 'bots' : 'chats', { top: phoneTop(true) })
                )}
              </div>
            ) : (
              <main id="main-pane" tabIndex={-1} className={`relative flex-1 min-h-0 flex focus:outline-none ${devOn ? 'kw-blueprint' : ''}`} data-main-pane>
                {mainPane}
                <DropPillHost />
              </main>
            )}
            {(showPhoneList || needsSetup) && pipHome('perch')}
            {(showPhoneList || needsSetup) && (
              <PhoneTabBar
                label={`${space.name} sections`}
                tabs={phoneTabs}
                active={phoneTab}
                onSelect={(id) => {
                  playSfx('click');
                  // Needs you is today's Inbox page, opened over the list as before
                  if (id === 'needs') {
                    showPage('inbox');
                    return;
                  }
                  if (page === 'jar') setPage('chat');
                  setPhoneTab(id);
                }}
              />
            )}
          </>
        ) : (
          <>
            {!sideFolded && !(bizSpace && page === 'business') && sidebar('all')}
            {/* new-look-layers 1a: a chat draws its own main sheet and Panel (ChatView, the status bar at the sheet's
                bottom); any other view is one sheet here, with the collapsed status line (update chip) at its bottom. */}
            <main id="main-pane" tabIndex={-1} className={`relative flex-1 min-w-0 min-h-0 flex focus:outline-none ${chatShown ? '' : 'kw-main-sheet flex-col overflow-hidden'} ${devOn ? 'kw-blueprint' : ''}`} data-main-pane>
              {chatShown ? (
                mainPane
              ) : (
                <>
                  <div className="relative flex-1 min-h-0 flex">
                    {/* new-look-layers 5: a page with a PageHeader puts Show sidebar first in its title row; only the
                        pages without one (Pocket apps, Parallel, setup) keep 1b's 40 px strip. */}
                    {sideToggle && !titledPage && !(bizSpace && page === 'business') && <div className="shrink-0 w-10 flex justify-end pt-3">{sideToggle}</div>}
                    <SideToggleContext.Provider value={titledPage ? sideToggle : null}>{mainPane}</SideToggleContext.Provider>
                  </div>
                  {pageStatusBar}
                </>
              )}
              {/* 1b: the folded sidebar opens as a drawer over main (layers.css .drawer-float) */}
              {sideFolded && sideDrawer && sidebar('all', undefined, true)}
              <DropPillHost />
            </main>
          </>
        )}
      </div>

      {/* New bot */}
      <Suspense fallback={null}>
        {/* Show it once: the review sheet sits over the Take over stage, outside it (design §S) */}
        <StepReview />

        <NewAgentModal
          isOpen={isNewAgentOpen}
          onClose={() => {
            setIsNewAgentOpen(false);
            setNewAgentTeam(null);
          }}
          joinTeamName={newAgentTeam?.name}
          approvalsOff={space.approvals === 'off'}
          takenNames={kwants.map((k) => k.name)}
          profiles={profiles}
          onManageProfiles={openSettings}
          onManageServers={() => setIsMcpOpen(true)}
          onOpenSettings={openSettings}
          onSignInClaude={openClaudeSignIn}
          enginesRefreshKey={settingsClosedCount}
          onSubmit={handleCreateAgent}
        />

        {/* Edit a bot */}
        <NewAgentModal
          isOpen={!!editingKwant}
          initial={editingKwant}
          kwantId={editingKwant?.id}
          kwants={kwants}
          channels={channels}
          profiles={profiles}
          onManageProfiles={openSettings}
          onManageServers={() => setIsMcpOpen(true)}
          onOpenSettings={openSettings}
          onSignInClaude={openClaudeSignIn}
          enginesRefreshKey={settingsClosedCount}
          initialTab={editingTab}
          focusNoteId={focusNoteId}
          pendingSkills={editingKwant ? pendingSkillCounts[editingKwant.id] ?? 0 : 0}
          onClose={() => {
            setEditingKwant(null);
            setFocusNoteId(null);
            setToolsRefresh((n) => n + 1);
          }}
          onOpenTask={
            missionBoard
              ? (id) => {
                  setEditingKwant(null);
                  setPendingTaskId(id);
                  showPage('board');
                }
              : undefined
          }
          onOpenDispute={
            missionBoard
              ? (id) => {
                  setEditingKwant(null);
                  setFocusNoteId(null);
                  showPage('board');
                  scrollToDispute(id);
                }
              : undefined
          }
          onOpenTidySetting={() => {
            setEditingKwant(null);
            setFocusNoteId(null);
            setSettingsFocusRow('memory-tidy');
            openAppSettings(appSettingsPageForRow('memory-tidy'));
          }}
          onShowOnce={
            editingKwant
              ? () => {
                  const k = editingKwant;
                  setEditingKwant(null);
                  openTarget({ kwant_id: k.id, channel_id: null });
                  setIsVmPaneOpen(true);
                }
              : undefined
          }
          browserUrl={editingKwant && editingKwant.id === activeSandboxId ? activeUrl : undefined}
          onSubmit={(data) => (editingKwant ? handleUpdateAgent(editingKwant, data) : undefined)}
          onRequestDelete={editingKwant ? () => setDeletingKwant(editingKwant) : undefined}
          onApprovalsChanged={refreshRoster}
          approvalsOff={approvalsOff(editingKwant)}
        />

        {deletingKwant && (
          <DeleteBotDialog
            kwant={deletingKwant}
            busy={workingKwants.has(deletingKwant.id) ? busyKwants[deletingKwant.id] ?? 'Working' : null}
            onClose={() => setDeletingKwant(null)}
            onDeleted={handleKwantDeleted}
          />
        )}
      </Suspense>

      {checkFirst && <CheckFirstDialog question={checkFirst.question} onAnswer={checkFirst.answer} />}
      <CheckFirstHost />

      <NewChannelModal
        isOpen={isNewChannelOpen || !!editingChannel}
        onClose={() => {
          setIsNewChannelOpen(false);
          setEditingChannel(null);
        }}
        kwants={kwants}
        channels={channels}
        teams={teams}
        spaceLeadId={generalOf(channels, space.general_channel_id)?.lead_kwant_id}
        onCreate={handleCreateChannel}
        editing={editingChannel}
        onSaveMembers={handleSaveChannelMembers}
      />

      {/* New Team Modal */}
      <NewTeamModal
        isOpen={isNewTeamOpen}
        onClose={() => setIsNewTeamOpen(false)}
        kwants={kwants}
        onCreateTeam={handleCreateTeam}
        kwantsFailed={kwantsFailed}
        kwantsRetrying={kwantsRetrying}
        onRetryKwants={retryKwants}
      />

      {/* Manage Team Modal */}
      <ManageTeamModal
        isOpen={!!editingTeam}
        team={editingTeam}
        kwants={kwants}
        onClose={() => setEditingTeam(null)}
        onUpdateTeam={handleUpdateTeam}
        onDeleteTeam={handleDeleteTeam}
        archivedChatId={editingTeam && archivesChats(channels) ? teamChannelOf(channels, editingTeam)?.id ?? null : null}
        focusWorkspace={editingTeamFocusWs}
      />

      {/* away-p1b-move-ui: the move dialog (Mac app only), from the space menu or History's tip. */}
      <SpaceMoveHost space={space} kwants={kwants} onMoved={onSpacesChanged} />

      {spaceSettingsTab && (
        <SpaceSettings
          space={space}
          spaces={spaces}
          tab={spaceSettingsTab}
          onTab={changeSpaceSettingsTab}
          onClose={closeSpaceSettings}
          kwants={kwants}
          kwantsFailed={kwantsFailed}
          channels={channels}
          teams={teams}
          focusClaudeSignIn={claudeSignInFocus}
          docsFocusAdd={docsFocusAdd}
          onProfilesChanged={setProfiles}
          pendingSkills={pendingSkillCounts}
          onSpaceSaved={() => onSpacesChanged()}
          onArchived={(s) => {
            setSpaceSettingsTab(null);
            onSpaceArchived(s);
          }}
          onNewBot={() => {
            setNewAgentTeam(null);
            setIsNewAgentOpen(true);
          }}
          onEditBot={(k) => openAgentSettings(k)}
          onOpenSkills={(k) => openAgentSettings(k, 'skills')}
          onNewTeam={() => setIsNewTeamOpen(true)}
          onManageTeam={(t) => setEditingTeam(t)}
          onOpenTools={() => setIsMcpOpen(true)}
          scope={settingsScope}
          onScope={setSettingsScope}
          appPage={appSettingsPage}
          onAppPage={setAppSettingsPage}
          onOpenArchived={onOpenArchived}
          onOpenPlugins={() => openConnections()}
          pluginCounts={pluginCounts}
          appsSection={appsSection}
          appSettings={(page) => (
            <Suspense
              fallback={
                <p className="flex items-center gap-2 text-meta text-zinc-400">
                  <Loader2 size={13} className="animate-spin motion-reduce:animate-none" /> Loading…
                </p>
              }
            >
              <SettingsModal
                embedded
                isOpen
                onClose={closeSpaceSettings}
                tokensUsed={tokensUsed}
                onOpenApiKeys={() => openSpaceSettings('apps', 'accounts')}
                focusRow={settingsFocusRow}
                onOpenBotBudget={raiseBudget}
                page={page}
                onOpenExport={() => openSpaceSettings('import')}
              />
            </Suspense>
          )}
          routineFocus={routineFocus}
          onOpenRunResult={openRunResult}
          onOpenRunCard={openRunCard}
          isPhone={isPhone}
          onApprovalsChanged={refreshRoster}
          onImported={reloadAfterImport}
        />
      )}

      {/* MCP tool servers (opened last so it sits above the bot form) */}
      <Suspense fallback={null}>
        <McpServersModal
          isOpen={isMcpOpen}
          startAdding={mcpStartAdding}
          startWith={mcpStartWith}
          focusServer={mcpFocus}
          onFocusShown={() => setMcpFocus(null)}
          onClose={() => { setIsMcpOpen(false); setMcpStartAdding(false); setMcpStartWith(null); setMcpFocus(null); setToolsRefresh((n) => n + 1); }}
          kwants={kwants}
          onOpenConnections={() => {
            setIsMcpOpen(false);
            setMcpStartAdding(false);
            setMcpStartWith(null);
            setToolsRefresh((n) => n + 1);
            openConnections();
          }}
        />
        {isSearchOpen && (
          <SearchModal
            isOpen
            onClose={() => setIsSearchOpen(false)}
            kwants={kwants}
            channels={channels}
            teams={teams}
            pages={searchPages({ missionBoard, devDesk: devOn, ideaJar: true, pocketApps: true, parallel: true, plugins: true, life: lifeOn })}
            recent={readRecentChats(space.id)}
            openChat={shownChat({ page, settingsOpen: !!spaceSettingsTab, threadOpen: !!openThreadId, phoneList: isPhone && phoneView !== 'chat', selectedId, isChannel, teamId: selectedTeamId })}
            onOpenPlace={(place: PlaceTarget) => openSearchPick({ place }, searchPickTo)}
            onJump={(hit) => openSearchPick({ hit }, searchPickTo)}
            onOpenNote={(kwantId, noteId) => {
              const k = kwants.find((x) => x.id === kwantId);
              if (k) openAgentSettings(k, 'memory', noteId);
              else pushToast('That bot no longer exists.');
            }}
          />
        )}
      </Suspense>

      {editingChannelInstructions && (
        <Suspense fallback={null}>
          <ChannelInstructionsModal
            channelLabel={channelLabel(editingChannelInstructions.name)}
            initial={editingChannelInstructions.instructions ?? ''}
            onClose={() => setEditingChannelInstructions(null)}
            onSave={saveChannelInstructions}
          />
        </Suspense>
      )}

      <StarAsk needsYou={Object.keys(needsYouByKwant).length > 0} waiting={awaitingTurns.size > 0 || pendingApprovals.length > 0} />
      <JiraSetupHost onSaved={() => pushToast('Taking tickets from Jira', 'Tickets you hand over show up on the Dev desk.', 'ok')} />
      {pocketSheet && (
        <PocketGallerySheet
          key={`${pocketSheet.startKit ?? 'gallery'}`}
          botName={chatTitle}
          channel={isChannel ? currentChannel?.name ?? null : null}
          phone={isPhone}
          startKit={pocketSheet.startKit || null}
          startDescribe={pocketSheet.startKit === ''}
          send={(text) => handleSendMessage(text)}
          onClose={() => setPocketSheet(null)}
          onSent={() => {
            setPocketMade((n) => n + 1);
            if (pocketSheet.fromPage) {
              setPage('chat');
              setPhoneView('chat');
            }
          }}
        />
      )}
      <HomeAssistantHost
        teamIds={teams.map((t) => t.id)}
        teamKwants={(id) => {
          const t = teams.find((x) => x.id === id);
          return t ? channelBotIds(t) : [];
        }}
      />
      <GitHubConnectHost
        onConnected={(_space, source, test) => {
          const t = connectedToast(source, test);
          pushToast(t.title, t.body);
        }}
      />
      {ideaToast && (
        <IdeaDropToast
          key={ideaToast.id}
          state={ideaToast.state}
          onClose={closeIdeaToast}
          onReturnFocus={() => document.querySelector<HTMLElement>('[data-composer]')?.focus()}
          onOpenJar={page === 'jar' ? undefined : () => {
            setIdeaToast(null);
            showPage('jar');
            focusJarQuickAdd();
          }}
          onUndo={() => {
            if (ideaToast.state !== 'dropped') return;
            const id = ideaToast.id;
            setIdeaToast({ id, state: 'undoing' });
            deleteIdea(id, space.id).then(
              () => setIdeaToast((t) => (t?.id === id ? { id, state: 'undone' } : t)),
              () => setIdeaToast((t) => (t?.id === id ? { id, state: 'undo_failed' } : t)),
            );
          }}
        />
      )}
      <p role="status" aria-live="polite" className="sr-only" data-jar-live>
        {jarAnnouncement}
      </p>
      <ConnectionBar state={connection} chat={page === 'chat'} />
      <NeedsYouPill items={pill.items} rev={pill.rev} spriteOf={spriteOf} onOpen={openPill} onDismiss={dismissPill} />
      <WhatsNewHost firstVersion={space.first_version ?? null} onOpen={(v) => applyViewRef.current(v)} />
      {!isPhone && pipHome('rail')}
      <GuideLayer guide={guide} phone={isPhone} screen={guideScreen} version={whatsNewLatest?.version ?? null} onOpenChat={openPipChat} onRemove={removePip} />
      <ShowMeLayer phone={isPhone} navigate={showMeNavigate} guideId={guide.id} guideName={guide.name} />
    </div>
    </ReadyTeamsProvider>
  );
};
