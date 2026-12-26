import React, { useCallback, useEffect, useLayoutEffect, useRef, useState } from 'react';
import { countsWithoutGuide, withoutGuide } from '../guide';
import { Archive, Hash, Plus, CheckCircle2, ShieldCheck, KeyRound, Loader2, Users, ChevronDown, Settings, Settings2, X, UserPlus, Pencil, Search, Split, Hand, MoreHorizontal, UserMinus, MessageSquare, KanbanSquare, CalendarClock, Boxes, LayoutGrid, PanelLeft, Sun } from 'lucide-react';
import { channelUnread, countText, useSidebarCounts } from '../sidebarCounts';
import { NewTag } from './NewTag';
import { markNewSeen } from '../whatsNew';
import { ModernAvatar, modelBadgeNames, modelBadgeSnapshot, useModelBadge } from './ModernAvatar';
import { playSfx } from '../audio/chiptune';
import { badgeText } from '../away';
import { canRunNow, engineTip, isUsable, pinnedCantRun, type RunsOn } from '../engines';
import { fixAccountLabel } from '../interruptions';
import { lostAccountWhat, type LostAccount } from '../lostAccount';
import { statusOf, type BotStatus } from '../botStatus';
import { attentionRowInput, listRowAttention, rowLabelText, rowStatus, statusLineText } from '../statusLine';
import { StatusLine } from './StatusLine';
import { EnginesApi, useEngines } from '../useEngines';
import { claudeNeedsSignIn } from '../claudeLogin';
import { Space } from '../spaces';
import { teamNamed } from '../botHome';
import { SpaceSwitcher, SpaceTile } from './Spaces';
import { PlaceLine, useMoveServers } from './SpaceMoveBits';
import { inDesktopApp } from '../externalLinks';
import { useHosted } from '../hosted';
import { isMac } from './LayaStatus';
import { ApprovalsOffBadge } from './ApprovalsSetting';
import { approvalsOff } from '../approvalMode';
import { teamChannelOf } from '../teamChannel';
import { isArchivedChannel, layaRoutes, liveChannels } from '../channels';
import { PhoneAppTip } from './PhoneAppTip';
import { useMoreBelow } from './ScrollRow';
import { trapFocusTarget } from '../imports';
import { type AttentionRow, type NeedsYouRow, PINNED_RANK, NEEDS_YOU_LABEL, checkLine, workingIds, directIds, rollupLabel, waitingMembers } from '../chatsTab';
import { askAction, askKind, askLine, isAsk } from '../askHere';
import { approvalLine } from '../approvals';
import { localClock } from '../clock';
import type { InboxItem } from '../api/inbox';
import { useDevMode } from './DevModeSwitch';
import { SpaceSubline } from './FirstScreenBits';
import { DevDeskRow } from './DevDesk';
import { devTeamRefs } from '../devMode';
import { GlobeSlot, WatchGlobe, useFadeOut, useLingeringIds } from './WatchLive';
import type { Browsing } from '../watchLive';
import { IdeaJarRow } from './IdeaJarRow';
import { placeRows, readUsedRows, markRowUsed, type MoreRowKey } from '../sidebarRows';
import { NewMenu } from './NewMenu';
import { readSidebarWidth, saveSidebarWidth, clampSidebarWidth, SIDEBAR_MIN, SIDEBAR_MAX, SIDEBAR_DEFAULT, SIDEBAR_STEP } from '../sidebarWidth';
import { BudgetMeter, useBudgets } from './BotBudget';
import { PAUSED_ROW_LINE } from '../botBudget';
import { PlaceChipRow } from './PlaceChip';
import { PluginsRow } from './PluginsRow';
import type { PluginCounts } from '../plugins';
import { useBrowserWaits } from '../browserOutageStore';
import { stoppedByOutage } from '../browserOutage';

/** A bot's name in its row; the tooltip says what it runs on in the same words as its avatar's model badge. */
const BotName: React.FC<{ kwant: Kwant; className: string }> = ({ kwant: k, className }) => {
  const badge = useModelBadge(k.id);
  return (
    <span data-bot-name className={className} title={`${k.name} · ${badge?.label ?? engineTip(k.preferred_model)}`}>
      {k.name}
    </span>
  );
};

export interface Kwant {
  id: string;
  name: string;
  title: string;
  persona_prompt: string;
  soul?: string;
  avatar_sprite: string;
  driver_type: string;
  preferred_model: string;
  /** What its newest reply ran on (GET /api/kwants, 0.9.6+); null when it never replied. */
  last_ran_on?: RunsOn | null;
  /** Pinned LLM profile; null uses the engine's default. */
  profile_id?: string | null;
  /** Whether turns may move to the engine's next profile when this one is out of usage. */
  profile_failover?: boolean;
  /** Its own approvals setting, and what it comes to with the space's; absent on older servers. */
  approvals?: 'inherit' | 'ask' | 'smart' | 'off';
  approvals_effective?: 'ask' | 'smart' | 'off';
  /** "Good for" / "Not for" phrases routing reads; absent on older servers. */
  covers?: string[];
  avoids?: string[];
  /** Which sites its own browser may open (browser-borrowed/contract.md); absent on older servers. */
  browser_allowed_sites?: string[];
  browser_blocked_sites?: string[];
  browser_block_private_network?: boolean;
  /** lean-bot-prompt: "lean" sends only its own instructions and kwant's safety rules; absent on older servers (standard). */
  prompt_mode?: 'standard' | 'lean';
  /** memory-off-per-bot: "off" keeps it from saving or reading its notes (they're kept); absent on older servers (on). */
  memory_mode?: 'on' | 'off';
  /** prompt-blocks-scoped: "off" takes the bot's own browser away; absent on older servers (on). */
  browser_mode?: 'on' | 'off';
}

export interface Channel {
  id: string;
  name: string;
  description?: string;
  lead_kwant_id: string;
  member_kwants: string[];
  routing_mode: string;
  /** Pinned for every turn in this channel; null when unset. */
  instructions?: string | null;
  /** new-look-layers 3 (#2064): bot messages after the person's read marker; absent on older servers, null on a read error. */
  unread?: number | null;
  /** archived-channel-quiet: when it was archived, null when it wasn't; absent on older servers. */
  archived_at?: string | null;
  /** Routines the archive paused; Restore turns them back on. */
  paused_routines?: number;
}

export interface Team {
  id: string;
  name: string;
  description?: string;
  workspace_path?: string;
  repo_url?: string;
  icon: string;
  lead_kwant_id: string;
  member_kwants: string[];
  /** Pinned for every turn in the team's channels; null when unset. */
  instructions?: string | null;
  created_at?: string | null;
  /** 0.7.7 (api.md §0.8): which ready-made team made it, and the action Undo reverses. */
  created_from_template?: 'inbox' | 'sales' | 'coding' | 'suggested' | null;
  template_action_id?: string | null;
}

/** What the sidebar shows: everything, or one phone tab. */
export type SidebarSection = 'all' | 'chats' | 'bots';

/** While a first-load list is failed, notes whether its Retry has focus; once it loads, focus goes to the first match
 * of `next` in `root` (the Bots list by default; or its first button) instead of dropping to the page. */
export function useRetryFocus(failed: boolean, next: string, root = '[data-bot-list]') {
  const ref = useRef<HTMLButtonElement | null>(null);
  const hadFocus = useRef(false);
  if (failed) hadFocus.current = !!ref.current && document.activeElement === ref.current;
  useEffect(() => {
    if (failed || !hadFocus.current) return;
    hadFocus.current = false;
    const list = document.querySelector(root);
    (list?.querySelector<HTMLElement>(next) ?? list?.querySelector<HTMLElement>('button'))?.focus();
  }, [failed, next, root]);
  return ref;
}

/** "Couldn't load bots. Retry" / "Couldn't load teams. Retry": a quiet line in the Bots section (and New team). */
export function RetryLine({ what, buttonRef, retrying, onRetry, ...data }: {
  what: 'bots' | 'teams';
  buttonRef: React.MutableRefObject<HTMLButtonElement | null>;
  retrying: boolean;
  onRetry?: () => void;
  'data-bots-failed'?: boolean;
  'data-teams-failed'?: boolean;
}) {
  return (
    <div {...data} role="status" className="px-2.5 py-1 text-meta text-zinc-500">
      Couldn't load {what}.{' '}
      <button
        ref={buttonRef}
        type="button"
        onClick={() => {
          if (retrying || !onRetry) return;
          onRetry();
        }}
        // aria-disabled, not disabled: a disabled button drops keyboard focus to the page (Mira)
        aria-disabled={retrying || !onRetry || undefined}
        aria-busy={retrying || undefined}
        className="relative ml-0.5 after:absolute after:-inset-x-2 after:-inset-y-3.5 [@media(max-width:767px)_and_(pointer:coarse)]:after:inset-y-0 after:content-[''] font-medium text-zinc-300 underline underline-offset-2 rounded hover:text-zinc-100 aria-disabled:opacity-60 focus-visible:outline focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-sky-400"
      >
        Retry
      </button>
    </div>
  );
}

export interface SidebarProps {
  /** kg5: this space's guide (Pip). It leaves the BOTS list; its DM is reached from the rail "?" (the perch on the phone),
   * its menu or Settings › Bots. */
  guideId?: string | null;
  /** The phone's perch shows: lists get 56 px more bottom padding so the last row never hides under it. Never on a
   * computer, where Pip is the rail "?" and nothing sits under the list (#2282). */
  pipPad?: boolean;
  space: Space;
  spaces: Space[];
  onSwitchSpace: (id: string) => void;
  onCreateSpace: () => void;
  onOpenSpaceSettings: () => void;
  /** The phone tip: Settings › All spaces, at "Use kwant bots on your phone". */
  onOpenPhoneApp?: () => void;
  /** new-look-phone-tabs: the phone top bar's right side (working pill, + New, search), next to the space chip. */
  phoneTop?: React.ReactNode;
  /** new-look-phone-tabs: a phone tab of its own (Pinned, More) under the space chip, instead of the lists. */
  phoneBody?: React.ReactNode;
  onOpenArchived: () => void;
  onOpenSearch: () => void;
  /** Phones show one tab at a time, full width. */
  section?: SidebarSection;
  phone?: boolean;
  /** new-look-layers 1b: shown as the floating drawer over main (768 to 1279 with the sidebar folded): 248 wide, solid, no resize. */
  drawer?: boolean;
  /** new-look-layers 3: the header's Hide sidebar. Docked it folds the sidebar; as the drawer it closes it (focus back to Show sidebar). */
  onHideSidebar?: () => void;
  /** The drawer's id, for Show sidebar's aria-controls. */
  drawerId?: string;
  kwants: Kwant[];
  channels: Channel[];
  teams: Team[];
  /** /api/teams kept failing on the first load: the Bots section says so, with Retry, instead of showing no teams. */
  teamsFailed?: boolean;
  teamsRetrying?: boolean;
  onRetryTeams?: () => void;
  /** /api/kwants kept failing on the first load: "Couldn't load bots. Retry", never "No bots yet". */
  kwantsFailed?: boolean;
  kwantsRetrying?: boolean;
  onRetryKwants?: () => void;
  selectedId: string;
  isChannel: boolean;
  selectedTeamId?: string | null;
  /** What busy bots are doing ("Working on …", "Working here"), shown under their name. */
  busyKwants?: Record<string, string>;
  /** The full line behind a short busy line (an audit's who and why, 14a), for its tooltip. */
  busyTitles?: Record<string, string>;
  /** Teammates who already replied in a team turn now waiting on the person: "Done · replied in @team". */
  doneKwants?: Record<string, string>;
  /** Busy bots' status for the avatar dot; bots not listed are Available (or Can't run). */
  botStatus?: Record<string, BotStatus>;
  /** Open browser steps per bot ("Needs you" pill). */
  needsYou?: Record<string, number>;
  /** 0.9.55 (#1262): of those, the steps fixed in Tools › MCP servers; a bot with only these says "in Tools". */
  needsYouTools?: Record<string, number>;
  /** Phone Chats tab: bots waiting on you, one row each, first in the list. */
  needsYouRows?: NeedsYouRow[];
  /** W1: chats whose browser is active, by owner (team, channel, or bot for its direct chat). */
  browsingOwners?: Record<string, Browsing>;
  /** W1: bots whose running turn is in one of those chats, with that chat's browser. */
  browsingBots?: Record<string, Browsing>;
  /** Opens the owner's chat with the browser panel open (the W2 address). */
  onWatchBrowser?: (owner: string) => void;
  /** Owners whose browser holds an open step for the person: their rows show that, not the globe. */
  browserNeedsYou?: ReadonlySet<string>;
  /**
   * H5: every bot in the one attention order (`attentionRows`); undefined until the first status
   * fetch lands. Desktop pins ranks 1–4 above Channels; the phone's Chats tab moves bots into sections.
   */
  attention?: AttentionRow<Kwant>[];
  /** 0.9 V1: a row from a review item opens that item in Inbox › New. */
  onOpenReview?: (item: InboxItem) => void;
  /** Opens a Needs-you row's chat on its card. */
  onOpenNeedsYou?: (row: NeedsYouRow) => void;
  onSelectKwant: (kwant: Kwant) => void;
  onSelectChannel: (channel: Channel) => void;
  onSelectTeam: (team: Team) => void;
  onManageTeam?: (team: Team) => void;
  onUpdateTeamMembers?: (team: Team, memberIds: string[]) => void;
  onEditKwant?: (kwant: Kwant) => void;
  /** Opens the new-bot form; with a team, the new bot joins it. */
  onSummonKwant: (team?: Team) => void;
  onCreateTeam: () => void;
  /** Opens the new-channel form. */
  onCreateChannel?: () => void;
  /** Inbox: unseen count for the badge, whether it's open, and how to open it. */
  inboxCount?: number;
  inboxActive?: boolean;
  /** 31c: App's page is the chat. On Inbox, Mission board and the other pages no channel, team or bot row is "here". */
  onChat?: boolean;
  onOpenInbox?: () => void;
  /** kwant Life (F1): opens Today. Given only while Life is on in this space; without it there is no row. */
  onOpenToday?: () => void;
  todayActive?: boolean;
  /** Parallel Universe. 36i: waits under "More" until it has been opened in this space. */
  parallelActive?: boolean;
  onOpenParallel?: () => void;
  /** Shows the Mission board row; the server's mission_board setting decides. */
  missionBoard?: boolean;
  missionsActive?: boolean;
  /** kg1: the Pocket apps page. Without the opener the row isn't drawn. */
  pocketAppsActive?: boolean;
  /** new-look 4b: the Routines page is open. */
  routinesActive?: boolean;
  onOpenPocketApps?: () => void;
  onOpenMissions?: () => void;
  /** Routines setup A (0.9.9): opens Space settings › Routines. Without it the row isn't drawn. */
  onOpenRoutines?: () => void;
  /** Dev mode (0.7): the Dev desk row's page is open, and how to open it. */
  devDeskActive?: boolean;
  onOpenDevDesk?: () => void;
  /** Dev mode Connect (flow F5): opens Loose ends on the GitHub form; after connecting the app returns to the Dev desk. */
  onConnectDevGitHub?: () => void;
  /** Idea jar (0.7): ready takes for the violet badge, whether its page is open, how to open it, and the quick-add. Hidden on phone, which has the Jar tab. */
  ideaJarCount?: number;
  ideaJarActive?: boolean;
  onOpenIdeaJar?: () => void;
  onDropIdea?: (text: string) => Promise<unknown>;
  /** plugins-page: the row at the bottom of the space's own sidebar. Without the opener it isn't drawn. */
  onOpenPlugins?: () => void;
  pluginsActive?: boolean;
  pluginCounts?: PluginCounts | null;
  /** Opens Space settings → Accounts from the footer, at `profileId` when the line names an account. */
  onOpenAccounts?: (profileId?: string) => void;
  /** The account whose sign-in or key was refused, when that is why nothing can run (lostAccount.ts). */
  lostAccount?: LostAccount | null;
  /** Opens Accounts at "Sign in with Claude", when Claude being signed out is why nothing runs. */
  onSignInClaude?: () => void;
  /** Changes when Space settings closes, so the footer reads account status again. */
  enginesRefreshKey?: number;
  /** The space's engine checks when the app already loads them; the sidebar loads its own otherwise. */
  engines?: EnginesApi;
}

/** A bot's own approvals setting differs from its space's: the only time its row says anything about it. */
export const approvalsDiffers = (k: { approvals_effective?: string | null }, spaceApprovals: string | undefined): boolean =>
  !!k.approvals_effective && !!spaceApprovals && k.approvals_effective !== spaceApprovals;

// A bot's name wraps only between words or after a hyphen, on up to two lines, never inside a word
// ("Researche / r"); a word too long for its line ends in "…". Used by the sidebar row and the
// Add member picker. Prose, results and errors keep [overflow-wrap:anywhere] for long URLs.
const NAME_WRAP = 'line-clamp-2 [overflow-wrap:normal] [word-break:normal] text-ellipsis';

const navRow = (active: boolean) =>
  `kw-raise w-full flex items-center gap-2.5 px-2.5 py-1.5 rounded-[10px] text-ui font-medium text-left border border-transparent focus-visible:outline focus-visible:outline-2 focus-visible:outline-sky-400 ${
    active ? 'kw-raise-on' : 'text-zinc-300 hover:text-zinc-50'
  }`;

/** new-look-layers 3: a row's right-aligned count (meta, muted, tabular). The number is read once, in words. */
const RowCount: React.FC<{ n: number; what: string; kind: string }> = ({ n, what, kind }) => (
  <span data-row-count={kind} className="ml-auto shrink-0 pl-2 text-meta text-zinc-400 tabular-nums">
    <span aria-hidden="true">{countText(n)}</span>
    <span className="sr-only">, {n} {what}</span>
  </span>
);
/** 32 px ghost icon button for the sidebar header (Hide sidebar, Space settings). */
const headerGhost =
  'shrink-0 w-8 h-8 inline-flex items-center justify-center rounded-lg text-zinc-400 hover:text-zinc-100 hover:bg-ink/[0.06] transition-colors motion-reduce:transition-none focus-visible:outline focus-visible:outline-2 focus-visible:outline-sky-400';

export const memberIdsOf = (t: Team): string[] =>
  Array.isArray(t.member_kwants)
    ? t.member_kwants
    : typeof t.member_kwants === 'string'
    ? (JSON.parse(t.member_kwants || '[]') as string[])
    : [];

/**
 * The bot list: one group per team (its members, lead first), then the bots in no team. A bot in
 * two teams shows under each, because that's where you look for it.
 */
export function botGroups(teams: Team[], kwants: Kwant[]): Array<{ team: Team | null; bots: Kwant[] }> {
  const byId = new Map(kwants.map((k) => [k.id, k]));
  const placed = new Set<string>();
  const groups: Array<{ team: Team | null; bots: Kwant[] }> = teams.map((t) => {
    const ids = memberIdsOf(t);
    const ordered = [...ids.filter((id) => id === t.lead_kwant_id), ...ids.filter((id) => id !== t.lead_kwant_id)];
    const bots = ordered.map((id) => byId.get(id)).filter((k): k is Kwant => !!k);
    for (const k of bots) placed.add(k.id);
    return { team: t, bots };
  });
  groups.push({ team: null, bots: kwants.filter((k) => !placed.has(k.id)) });
  return groups;
}

/**
 * #1796: the "No team" heading over the bots in no team, shown only when there are teams to set them apart from and
 * they aren't just the Concierge (the space's generalist for #general, named as in src/server/concierge.rs), which
 * reads as a mistake under that heading on its own.
 */
export const showNoTeamHeading = (teams: Team[], teamless: Kwant[]): boolean =>
  teams.length > 0 && !(teamless.length === 1 && teamless[0].name === 'Concierge');

/** 31c: a real ask is rank 1–2 (a question, an approval, a browser step, a failed or stuck bot). The pinned heading,
 *  the Inbox pill and the phone's Inbox badge all go amber only when there is one. */
export const realAskCount = (rows?: AttentionRow<Kwant>[]): number => (rows ?? []).filter((a) => a.rank <= 2).length;

/** 31c: the Inbox count pill: amber when something really needs you, else a calm neutral count. */
export const inboxPillClass = (ask: boolean) => (ask ? 'bg-warn-soft text-warn' : 'bg-ink/10 text-zinc-200');

/**
 * new-look-shell B1 (audit.md §3-4): the desktop's pinned "Needs you · n" block and "Working · n" block are gone.
 * The Needs you row is the one count, every bot's own row in Bots says what it needs or is doing (the same
 * attention line those blocks copied), and the chat's WorkingStrip stays until the monitor pill (B2).
 */

/** new-look-phone-tabs: the Chats tab's "who waits" line, names only (the count lives on the Needs you tab). */
export const waitLine = (names: string[]): string => {
  if (names.length === 0) return '';
  if (names.length === 1) return `${names[0]} is waiting for you`;
  const shown = names.length > 3 ? [...names.slice(0, 2), 'others'] : names;
  return `${shown.slice(0, -1).join(', ')} and ${shown[shown.length - 1]} are waiting for you`;
};

export const Sidebar: React.FC<SidebarProps> = ({
  space,
  spaces,
  onSwitchSpace,
  onCreateSpace,
  onOpenSpaceSettings,
  onOpenPhoneApp,
  onOpenArchived,
  onOpenSearch,
  phoneTop,
  phoneBody,
  section = 'all',
  phone = false,
  drawer = false,
  onHideSidebar,
  drawerId,
  guideId = null,
  pipPad = false,
  kwants,
  channels,
  teams = [],
  teamsFailed = false,
  teamsRetrying = false,
  onRetryTeams,
  kwantsFailed = false,
  kwantsRetrying = false,
  onRetryKwants,
  selectedId,
  isChannel,
  selectedTeamId,
  busyKwants = {},
  busyTitles,
  doneKwants = {},
  botStatus = {},
  needsYou = {},
  needsYouTools = {},
  browsingOwners = {},
  browsingBots = {},
  onWatchBrowser,
  browserNeedsYou,
  needsYouRows = [],
  attention,
  onOpenReview,
  onOpenNeedsYou,
  onSelectKwant,
  onSelectChannel,
  onSelectTeam,
  onManageTeam,
  onUpdateTeamMembers,
  onEditKwant,
  onSummonKwant,
  onCreateTeam,
  onCreateChannel,
  inboxCount = 0,
  inboxActive = false,
  onChat = true,
  onOpenInbox,
  onOpenToday,
  todayActive = false,
  parallelActive = false,
  onOpenParallel,
  missionBoard = false,
  missionsActive = false,
  pocketAppsActive = false,
  routinesActive = false,
  onOpenPocketApps,
  devDeskActive = false,
  onOpenDevDesk,
  onOpenMissions,
  onOpenRoutines,
  ideaJarCount = 0,
  ideaJarActive = false,
  onOpenIdeaJar,
  onDropIdea,
  onOpenPlugins,
  pluginsActive = false,
  pluginCounts = null,
  onOpenAccounts,
  lostAccount = null,
  onSignInClaude,
  enginesRefreshKey = 0,
  engines: sharedEngines,
}) => {
  const ownEngines = useEngines(!sharedEngines);
  const engines = sharedEngines ?? ownEngines;
  const { reload: reloadEngines } = engines;
  useEffect(() => {
    if (enginesRefreshKey) reloadEngines();
  }, [enginesRefreshKey, reloadEngines]);
  const ready = engines.engines?.filter(isUsable) ?? null;
  const readyCount = ready?.length ?? null;
  const runsOn = ready?.map((e) => e.uses?.label ?? e.name) ?? [];
  // Nothing can run and Claude only needs signing in: the footer goes straight to that.
  const offerClaude = readyCount === 0 && !!onSignInClaude && claudeNeedsSignIn(engines.engines);
  const canRun = canRunNow(engines.engines);
  // One worked until its sign-in or key was refused: the footer names it and opens it, as the chat's card does.
  const lost = canRun === false ? lostAccount : null;
  // H2: on kwant Cloud there are no AI accounts, so no "signed in" footer.
  const { hosted } = useHosted();
  const [collapsedTeams, setCollapsedTeams] = useState<Set<string>>(new Set());
  const [addingTo, setAddingTo] = useState<string | null>(null);
  const [switcherOpen, setSwitcherOpen] = useState(false);
  // away-p1b: the Mac app opens the space menu on desktop too (its "Keep running while this Mac is off" item).
  const macApp = !phone && inDesktopApp();
  const moveServers = useMoveServers(!!space?.moved);
  // The footer's lines. On a phone's own tab pages (Pinned, More) there is no footer.
  const footHere = !(phone && phoneBody);
  const pluginsRow = !phone && !!onOpenPlugins;
  const placeLine = footHere && !!space?.moved;
  const accountsLine = footHere && !space?.moved && !hosted && engines.engines?.length !== 0 && (section !== 'chats' || canRun === false);
  /** Phones: the member whose actions sheet is open, and whether "Remove" is waiting for a confirm. */
  const [memberMenu, setMemberMenu] = useState<{ team?: Team; kwant: Kwant; confirmRemove?: boolean } | null>(null);
  // Cancel, Escape or Remove: focus goes back to the member's ✕ (or ⋯ on phones), or to the bot's
  // row when it has left the team.
  const asideRef = React.useRef<HTMLElement>(null);
  const listRef = React.useRef<HTMLDivElement>(null);
  useMoreBelow(listRef);
  const memberReturn = React.useRef<{ team: string; kwant: string } | null>(null);
  const closeMemberMenu = () => {
    if (memberMenu) memberReturn.current = { team: memberMenu.team?.id ?? 'none', kwant: memberMenu.kwant.id };
    setMemberMenu(null);
  };
  React.useLayoutEffect(() => {
    const r = memberReturn.current;
    if (memberMenu || !r) return;
    memberReturn.current = null;
    const box = asideRef.current;
    // A removable member has two openers (the hover ✕ and the touch-tablet ⋯); only one is rendered,
    // and focusing a display:none one is a silent no-op, so take the first one with a box (else the first, e.g. no layout).
    const openers = [...(box?.querySelectorAll<HTMLElement>(`[data-member-opener="${r.team}:${r.kwant}"]`) ?? [])];
    (openers.find((e) => e.getClientRects().length) ?? openers[0] ?? box?.querySelector<HTMLElement>(`[data-bot-row="${r.kwant}"] button`))?.focus();
  }, [memberMenu]);
  const closeSwitcher = useCallback(() => setSwitcherOpen(false), []);
  const showChats = section !== 'bots';
  const showBots = section !== 'chats';
  // The phone's Chats tab is a launcher for everything you talk to (B1): who needs you, who is
  // working, channels, team chats, then every other bot's direct chat. Nothing in it stays lit.
  const chatsTab = phone && section === 'chats';
  const needsRows = chatsTab ? needsYouRows.filter((r) => kwants.some((k) => k.id === r.kwant_id)) : [];
  const needsIds = new Set(needsRows.map((r) => r.kwant_id));
  const { byBot: budgetsByBot } = useBudgets();
  const busyNow = chatsTab ? workingIds(kwants, busyKwants, needsIds) : [];
  // A bot whose turn just ended stays in Working for its globe's fade-out, instead of jumping to Direct
  // chats (a new row, with no globe) in the same frame (QA F2 on phone)
  const lingering = useLingeringIds(busyNow.map((k) => k.id));
  const workingBots = chatsTab && lingering.size ? workingIds(kwants, { ...Object.fromEntries([...lingering].map((id) => [id, 'done'])), ...busyKwants }, needsIds) : busyNow;
  const directBotsOld = chatsTab ? directIds(kwants, new Set([...needsIds, ...workingBots.map((k) => k.id)])) : [];
  // H5: with the attention order, the Chats tab has a section per rank 1–6 and bots move into them (no
  // copies); a bot that finished and is read goes back to Direct chats, so no lingering under Working.
  const attOn = !!attention;
  const byRank = (r: number) => (chatsTab && attention ? attention.filter((a) => a.rank === r) : []);
  const phoneSections = chatsTab && attention
    ? ([
        { key: 'needs', head: NEEDS_YOU_LABEL, tone: '!text-meta !leading-4 !tracking-[0.06em] !text-warn', rows: byRank(1) },
        { key: 'stuck', head: 'Stuck', tone: '!text-bad', rows: byRank(2) },
        { key: 'review', head: 'To review', tone: '!text-sky-300', rows: byRank(3) },
        { key: 'finished', head: 'Finished', tone: '', rows: byRank(4) },
        { key: 'working', head: 'Working', tone: '', rows: byRank(5) },
        { key: 'waiting', head: 'Waiting', tone: '', rows: byRank(6) },
      ] as const)
    : [];
  const directBots = chatsTab && attention ? directIds(kwants, new Set(attention.filter((a) => a.rank < 7).map((a) => a.kwant.id))) : directBotsOld;
  const waitingNames = chatsTab ? (attention ? byRank(1).map((a) => a.kwant) : needsRows.map((r) => kwants.find((k) => k.id === r.kwant_id)!).filter(Boolean)) : [];
  // new-look-shell B1: no pinned copies. A bot's own row in Bots carries its attention line (ranks 1–4: what it
  // asks, what broke, what waits for review, what finished) and opens where that happened, as the copy did.
  const attOf = new Map((attention ?? []).filter((a) => a.rank <= PINNED_RANK).map((a) => [a.kwant.id, a]));
  const rankOf = new Map((attention ?? []).map((a) => [a.kwant.id, a.rank]));

  const toggleTeam = (id: string) =>
    setCollapsedTeams((prev) => {
      const next = new Set(prev);
      if (next.has(id)) next.delete(id);
      else next.add(id);
      return next;
    });

  // Channels to display: hide auto-created team channels to avoid duplication with Teams section
  const displayChannels = liveChannels(channels).filter(
    (c) => !teams.some((t) => teamChannelOf(channels, t)?.id === c.id)
  );
  // archived-channel-quiet: archived ones sit in one closed row under the list, with no count and no ring.
  const archivedChannels = channels.filter(isArchivedChannel);
  const [archivedOpen, setArchivedOpen] = useState(false);
  // Opening one (a link, search) opens the row, so the list still shows where you are; it can be closed again.
  const archivedHere = isChannel && onChat && !phone && archivedChannels.some((c) => c.id === selectedId);
  useEffect(() => {
    if (archivedHere) setArchivedOpen(true);
  }, [archivedHere]);

  const isTeamActive = (team: Team) => {
    if (phone || !onChat) return false;
    if (selectedTeamId !== undefined && selectedTeamId !== null) {
      return selectedTeamId === team.id;
    }
    return (
      (isChannel && selectedId === team.id) ||
      (!!selectedId && teamChannelOf(channels, team)?.id === selectedId)
    );
  };

  const isChannelActive = (c: Channel) => {
    if (phone || !onChat || !isChannel) return false;
    if (selectedTeamId && teams.some((t) => t.id === selectedTeamId)) {
      return false;
    }
    return selectedId === c.id;
  };

  // Dev mode and Approvals live in Space settings › General (first-screen A); the header names them.
  const dev = useDevMode(space.id);
  const devOn = !!dev?.on;
  // new-look-shell B1 (audit.md §4 Pinned): Board (when on), Idea jar, Pocket apps, Routines and, in Dev mode, Dev
  // desk are pinned by default. The rest (Parallel Universe today) wait under "All pages" until opened in this space
  // (36i's per-device memory, kept) or open now, then they are pinned too: never more clicks than before.
  const [usedRows, setUsedRows] = useState<MoreRowKey[]>(() => readUsedRows(space.id));
  const [moreOpen, setMoreOpen] = useState(false);
  // Resizable left sidebar, its width remembered per space (desktop only; phones are full width).
  const [width, setWidth] = useState(() => readSidebarWidth(space.id));
  // A space switch reseeds during render, so the new space never shows the old one's rows for a frame.
  const [usedFor, setUsedFor] = useState(space.id);
  if (usedFor !== space.id) {
    setUsedFor(space.id);
    setUsedRows(readUsedRows(space.id));
    setMoreOpen(false);
    setWidth(readSidebarWidth(space.id));
  }
  const openedRow: MoreRowKey | null = missionsActive ? 'missions' : ideaJarActive ? 'jar' : parallelActive ? 'parallel' : null;
  useEffect(() => {
    if (openedRow) setUsedRows(markRowUsed(space.id, openedRow));
  }, [space.id, openedRow]);
  const hasMissions = !!(missionBoard && onOpenMissions);
  const hasJar = !!(onOpenIdeaJar && onDropIdea && !phone);
  // new-look-layers 3 (decision 3): Routines and Mission board counts only from real data; none while it loads or is missing.
  const pageCounts = useSidebarCounts(space.id, { routines: !!onOpenRoutines && !phone, missions: hasMissions }, missionsActive);
  const rowPlace = placeRows({
    present: { parallel: !!onOpenParallel },
    used: usedRows,
    active: { parallel: parallelActive },
  });
  // A row opened from inside More moves to the top list, a new parent, so React remounts it: put keyboard
  // focus back on it once it is there (WCAG 2.4.3).
  const utilityRows = useRef<HTMLDivElement>(null);
  const focusAfterMove = useRef<MoreRowKey | null>(null);
  const ROW_SELECTOR: Record<MoreRowKey, string> = { missions: '[data-missions-row]', jar: '[data-nav="jar"]', parallel: '[data-parallel-row]' };
  const topKeys = rowPlace.top.join(',');
  useLayoutEffect(() => {
    const k = focusAfterMove.current;
    if (!k || !rowPlace.top.includes(k)) return;
    focusAfterMove.current = null;
    utilityRows.current?.querySelector<HTMLElement>(ROW_SELECTOR[k])?.focus();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [topKeys]);
  const fromMore = (k: MoreRowKey, open?: () => void) => () => {
    if (rowPlace.more.includes(k)) focusAfterMove.current = k;
    open?.();
  };
  const moreRow = (k: MoreRowKey) =>
    k === 'missions' ? (
      <button key={k} type="button" onClick={fromMore('missions', onOpenMissions)} aria-current={missionsActive ? 'page' : undefined} className={navRow(missionsActive)} data-missions-row>
        <KanbanSquare size={15} className={missionsActive ? 'text-accent-ink' : 'text-zinc-500'} aria-hidden="true" />
        <span className="truncate flex-1">Mission board</span>
        {pageCounts.missions !== null && <RowCount n={pageCounts.missions} what="open" kind="missions" />}
      </button>
    ) : k === 'jar' ? (
      <IdeaJarRow key={k} active={ideaJarActive} count={ideaJarCount} onOpen={fromMore('jar', onOpenIdeaJar)} onDrop={onDropIdea!} className={navRow(ideaJarActive)} />
    ) : (
      <button key={k} type="button" onClick={fromMore('parallel', onOpenParallel)} aria-current={parallelActive ? 'page' : undefined} className={navRow(parallelActive)} data-parallel-row>
        <Split size={15} className={parallelActive ? 'text-accent-ink' : 'text-zinc-500'} aria-hidden="true" />
        <span className="truncate flex-1">Parallel Universe</span>
      </button>
    );
  // Phones: section titles stay pinned while their list scrolls, so they are never cut off
  const sectionHead = `px-2 py-1 min-w-0 flex items-center justify-between gap-2 text-meta font-semibold text-zinc-400 tracking-wider${
    phone ? ' kw-sticky-head sticky top-0 z-10' : ''
  }`;
  // One row per bot: avatar with its status dot, name, what it is doing, and its actions. In a
  // team the lead is marked and others can be removed; on phones those sit in a sheet.
  // On the phone's Chats tab a row is a plain launcher (`chat`): taller, no actions, and a
  // Needs-you row says in amber what the bot is waiting for and opens the chat on that card.
  // 22i: the pinned row's tooltip (design.md §4): 300 ms after hover, at once on keyboard focus; to the
  // right of the row, or below it when the window has less than 328 px there.
  // BR-03: bots whose run waits for the browser to answer again (their stop is held out of Needs you meanwhile)
  const browserWaitsNow = useBrowserWaits();
  const [rowTip, setRowTip] = useState<{ id: string; top: number; left: number } | null>(null);
  const rowTipTimer = useRef<number | null>(null);
  const showRowTip = (id: string, el: HTMLElement, delay: number) => {
    if (rowTipTimer.current) window.clearTimeout(rowTipTimer.current);
    const place = () => {
      const r = el.getBoundingClientRect();
      const below = window.innerWidth - r.right < 328;
      setRowTip({ id, top: below ? r.bottom + 8 : r.top, left: below ? r.left : r.right + 8 });
    };
    if (delay) rowTipTimer.current = window.setTimeout(place, delay);
    else place();
  };
  const hideRowTip = () => {
    if (rowTipTimer.current) window.clearTimeout(rowTipTimer.current);
    rowTipTimer.current = null;
    setRowTip(null);
  };
  useEffect(() => () => {
    if (rowTipTimer.current) window.clearTimeout(rowTipTimer.current);
  }, []);
  const botRow = (k: Kwant, team?: Team, chat?: { needs?: NeedsYouRow; att?: AttentionRow<Kwant> }, pin?: { att: AttentionRow<Kwant>; alsoIn?: string }) => {
    // Phones never light a row: the list is a launcher, and coming back to it shows no stale selection
    const active = !phone && onChat && !isChannel && selectedId === k.id;
    // A working bot's list row says Working, like its chat header; its review stays in the Inbox and the team's count (statusLine.ts listRowAttention)
    const listAtt = !pin && !chat ? listRowAttention(attOf.get(k.id), busyKwants[k.id]) : undefined;
    const att = pin?.att ?? chat?.att ?? listAtt;
    // One bot can be in two teams, so its row (and tooltip) is keyed by both
    const rowKey = `${pin ? 'pin' : chat ? 'chat' : team?.id ?? 'none'}:${k.id}`;
    // H5 ranks 2–4 say what broke (Stuck), what waits for review (To review) or what finished (Done); a review that
    // needs you is Waiting for you. The chat header reads the same pieces (statusLine.ts attentionRowInput).
    const fromAtt = attentionRowInput(att);
    const asked = chat?.needs ?? fromAtt.asked;
    const attLine = fromAtt.attLine;
    // Pinned to an engine that can't run, with failover off: its turn would fail, so no green dot
    const pinnedTip = pinnedCantRun(k, engines.engines, modelBadgeNames());
    const status = asked ? 'needs_you' : statusOf(k.id, botStatus, pinnedTip ? false : canRun);
    const isLead = !!team && k.id === team.lead_kwant_id;
    const canRemove = !!team && !isLead && !!onUpdateTeamMembers;
    const hasRowActions = !!onEditKwant || canRemove;
    // Desktop: the one-line status under the name makes room for Edit and Remove on hover or focus.
    // It never wraps, so the room costs a few letters of the status, never the row's height.
    // a11y-pass (#1817): each button is 24×24 now, so Edit + Remove need 2×24 + the gap + the inset (pr-14).
    const actionRoom = !phone && hasRowActions
      ? !!onEditKwant && canRemove
        ? ' group-hover/fleet:pr-14 group-focus-within/fleet:pr-14'
        : ' group-hover/fleet:pr-9 group-focus-within/fleet:pr-9'
      : '';
    // An open browser step: the status line says so in words while it is open (the name line only has the hand)
    const needs = needsYou[k.id] ?? 0;
    // 0.9.55: every open step is a Tools fix (its tools can't connect): the words say Tools, not the browser
    const inTools = needs > 0 && (needsYouTools[k.id] ?? 0) >= needs;
    const needsWhere = inTools ? 'Needs you in Tools' : 'Needs you in the browser';
    const needsTip = `${k.name} ${inTools ? 'needs you in Tools' : 'needs you in the browser'}`;
    // 0.9.5: a bot paused at its monthly budget says so where its status goes; at 80% a small amber meter
    const budget = budgetsByBot[k.id];
    const budgetPaused = budget?.state === 'paused';
    const warn = needs > 0 || status === 'needs_you' || budgetPaused;
    const busyLine = asked
      ? asked.line
      : attLine
        ? attLine
      : needs > 0 && !busyKwants[k.id]?.startsWith(needsWhere)
        ? needsWhere
        : budgetPaused && !busyKwants[k.id]
          ? PAUSED_ROW_LINE
          : busyKwants[k.id];
    // A teammate who finished its part of a team turn that now waits on the person (UX audit #2)
    const doneLine = !busyLine && !warn ? doneKwants[k.id] : undefined;
    // 22i: a pinned row's line is cut to one line; hover and focus give the whole ask (the stopped
    // reply's full sentence, the approval's question), as a tooltip and as the row's name.
    // 22i: a pinned row's line is cut to one line; hover and focus show the whole ask in a small tooltip
    // (design.md §4): "Quant · Stopped · 18:44" over the full line. A native title never shows on focus.
    const rowItem = asked?.item ?? att?.item;
    const fullLine = (pin || listAtt) && busyLine ? (rowItem && isAsk(rowItem) ? (approvalLine(rowItem) ?? askLine(rowItem)) || busyLine : busyLine) : undefined;
    const tipKind = !att
      ? undefined
      : att.rank === 3
        ? 'To review'
        : att.rank === 4
          ? 'Finished'
          : rowItem
            ? askKind(rowItem, askAction(rowItem))
            : att.rank === 2
              ? 'Failed'
              : needs > 0
                ? inTools
                  ? 'Tools step'
                  : 'Browser step'
                : undefined;
    const tipHead = fullLine ? [k.name, tipKind, rowItem ? localClock(rowItem.timestamp) : null].filter(Boolean).join(' · ') : undefined;
    const tipId = fullLine ? `pin-tip-${rowKey.replace(':', '-')}` : undefined;
    const tipOpen = !!tipId && rowTip?.id === rowKey;
    // bot-row-opens-chat (Oleks, Dec 16: "why when i click on StudioLead it opens Needs you?"): a row with a bot's
    // name and face always opens that bot's chat, whatever its status says. What it waits on is one click away at the
    // top of that chat (App's waitsHere line). Items keep opening the item: the Needs you page, the team rollup's
    // "N needs you" (openAttention below) and the Needs you pill.
    const open = () => onSelectKwant(k);
    // The globe steps aside while the row says it needs you in the browser (that line leads there), and
    // while the browser it shows holds an open step: one browser per chat, so every row on it hides (Mira 3)
    const botWatch = browsingBots[k.id] ?? browsingOwners[k.id];
    const botBrowsing = onWatchBrowser && !warn && !asked && botWatch && !browserNeedsYou?.has(botWatch.owner) ? botWatch : undefined;
    // One real button opens the row; Edit, Remove, the globe and the phone's "more" are its siblings, not
    // its descendants (Finding 1: a button can't nest another interactive element). The row div keeps the
    // query hooks ("here", rank, the pinned/bot id) and its name and status as ordinary content; the
    // button carries the accessible name and the focus ring, since those belong on what's actually focused.
    // Pixel's FIX on #1186 (1 & 2): the overlay button hides every title the row used to show on hover
    // (name·engine, avatar status, the full busy/done line, the needs-you pill), and its accessible name
    // dropped what those conveyed too (needs-you count, lead, the approvals mark). Both are rebuilt here
    // from the same pieces, via modelBadgeSnapshot (a plain read, not useModelBadge: botRow runs a variable
    // number of times per render across several .map()s, so a real hook can't be called in it).
    const rowSl = rowStatus({ busyLine, warn, asked: !!asked, attRank: att?.rank, attLine: !!attLine && busyLine === attLine, attStopped: !!att?.item && stoppedByOutage(att.item), status, doneLine, title: k.title, spaceCantRun: canRun === false });
    // BR-03: an idle bot whose run stopped on the browser outage says so in a calm word, not Stuck or Waiting for you.
    // Anything live (an ask, a turn running, a browser step) keeps its own line.
    const sl = browserWaitsNow.bots.has(k.id) && !asked && !warn && !busyKwants[k.id] && (rowSl.kind === 'standing' || rowSl.kind === 'done') ? { kind: 'resting' as const } : rowSl;
    // waiting-row-says-what: a list row that waits for the person says what for on a line of its own; at the default
    // 256 px, "Waiting for you · " left it about four letters. Pinned and phone Chats rows wrap instead.
    const stacked = !pin && !chat && sl.kind === 'waiting' && !!sl.detail;
    // Rigel S2: the avatar's tooltip says the same five words as the row's StatusLine, never the old dot labels.
    const avatarStatusTitle = status === 'cant_run' ? pinnedTip ?? "Can't run yet: no account works here" : `${k.name} · ${statusLineText(sl)}`;
    // A phone Chats row has no tooltip of its own, so its title has the whole sentence of an item to check first.
    const busyTitle = busyLine ? (fullLine ? undefined : asked?.item && checkLine(asked.item) ? askLine(asked.item) : busyLine === busyKwants[k.id] ? busyTitles?.[k.id] ?? busyLine : busyLine) : doneLine;
    const needsLabel = needs > 0 && !asked ? `Needs you (${needs})` : undefined;
    const leadLabel = isLead ? `Leads @${team!.name}` : undefined;
    const approvalsLabel = approvalsDiffers(k, space.approvals) ? (approvalsOff(k) ? 'Approvals off' : 'Asks before acting') : undefined;
    // Rigel S4: the button's name says the same five words the row shows ("Lin, Waiting for you · asked a question"),
    // never the old ones ("Asked you a question", "Failed:", "Finished:").
    const rowLabel = rowLabelText(k.name, sl, [leadLabel, needsLabel, approvalsLabel]);
    const rowTitle = tipId
      ? undefined
      : [`${k.name} · ${modelBadgeSnapshot(k.id)?.label ?? engineTip(k.preferred_model)}`, leadLabel, avatarStatusTitle, busyTitle, needsLabel ? needsTip : undefined]
          .filter(Boolean)
          .join('\n');
    const rowDescribedBy = [tipId, pin?.alsoIn ? `pin-also-${k.id}` : null].filter(Boolean).join(' ') || undefined;
    // Mira F4: holo never sits inside the Needs you box (D6); a Done row there keeps the green word, without the foil.
    const ringKind = pin && pin.att.rank <= PINNED_RANK && sl.kind === 'done' ? 'none' : sl.kind;
    return (
      <div
        key={rowKey}
        onKeyDown={tipId ? (e) => e.key === 'Escape' && hideRowTip() : undefined}
        onMouseEnter={tipId ? (e) => showRowTip(rowKey, e.currentTarget, 300) : undefined}
        onMouseLeave={tipId ? hideRowTip : undefined}
        // The pinned copy is not the bot's row: focus returns to the one in its team
        data-bot-row={pin ? undefined : k.id}
        data-pin-row={pin ? k.id : undefined}
        data-rank={att?.rank}
        data-chat-row={chat ? (asked ? 'needs' : 'bot') : undefined}
        // Living avatars: blinks only in the list; hovering the row makes its avatar glance
        data-life-row=""
        className={`group/fleet relative w-full flex items-center gap-2.5 px-2 ${chat ? 'min-h-14 py-2' : 'py-1.5'} rounded-[10px] text-left border border-transparent kw-raise ${
          active ? 'kw-raise-on' : 'text-zinc-300 hover:text-zinc-50'
        }`}
      >
        <button
          type="button"
          onClick={open}
          onFocus={tipId ? (e) => e.currentTarget.matches?.(':focus-visible') && showRowTip(rowKey, e.currentTarget, 0) : undefined}
          onBlur={tipId ? hideRowTip : undefined}
          // The pinned copy lights with it but isn't "here"; the bot's own row is
          aria-current={active && !pin ? 'page' : undefined}
          aria-label={rowLabel}
          aria-describedby={rowDescribedBy}
          title={rowTitle}
          className="absolute inset-0 rounded-xl cursor-pointer focus-visible:outline focus-visible:outline-2 focus-visible:outline-sky-400 data-[arrived]:outline data-[arrived]:outline-2 data-[arrived]:outline-sky-400"
        />
        <span className="shrink-0" title={avatarStatusTitle}>
          <ModernAvatar role={k.avatar_sprite} name={k.name} size={32} status={warn ? 'needs_you' : status} kwantId={k.id} life="list" lineKind={ringKind} />
        </span>
        <div className="flex-1 min-w-0">
          {/* The name line never changes on hover: padding it here made the name wrap and the row jump */}
          <div data-bot-name-line className="flex items-start gap-1">
            {/* The full name, on up to two lines (QA a), wrapping only between words or after a hyphen:
                never inside a word ("Researche / r"). A word too long for the line ends in "…"; the
                whole name and what it runs on are in the tooltip */}
            <BotName kwant={k} className={`min-w-0 text-ui font-semibold leading-5 text-zinc-100 ${NAME_WRAP}`} />
            {/* new-look-shell B1: no crown chip. The lead is named in plain words (Mira M1); "Leads @team" is in the
                row's accessible name and tooltip, so this is hidden from screen readers. */}
            {isLead && (
              <span data-lead-word aria-hidden="true" className="shrink-0 whitespace-nowrap text-meta leading-5 text-zinc-400">
                · lead
              </span>
            )}
            {/* new-look-calm-pass (A2, Mira's N1): no ✋ count chip on the name line. The status line below says
                "Needs you in the browser" in words, and the one count lives on the Needs you row. */}
            {/* The space header already says when approvals are off for everyone: a bot only gets its own mark when it differs */}
            {approvalsDiffers(k, space.approvals) &&
              (approvalsOff(k) ? (
                <ApprovalsOffBadge compact title={`${k.name} acts without asking. Payments still ask you.`} />
              ) : (
                <span className="shrink-0 inline-flex items-center text-ok" title={`${k.name} still asks before acting, unlike the rest of ${space.name}.`}>
                  <ShieldCheck size={12} aria-hidden="true" />
                  <span className="sr-only">Asks before acting</span>
                </span>
              ))}
            {/* W1: this bot's current work is in a browser; the click opens the chat that browser belongs to.
                Last on the name line and pushed right, so every row's globe lines up in one column */}
            {budget?.state === 'warn' && <BudgetMeter budget={budget!} size="row" className="ml-0.5 self-center" />}
            {onWatchBrowser && <GlobeSlot browsing={botBrowsing} name={k.name} phone={phone} className="ml-auto mt-1" onWatch={onWatchBrowser} />}
            {/* Edit and Remove sit at the right end of the one-line status below the name, which makes room
                for them on hover: the name keeps its width and the row its height. a11y-pass (#1817): each is
                24×24 (WCAG 2.5.8) around the same 11px icon. Touch tablets have no hover, so they get the ⋯ below.
                In a stacked row they sit lower, on the detail's line, so they never cover "Waiting for you". */}
            {!phone && (
              <span data-bot-row-actions className={`absolute right-1.5 ${stacked ? 'bottom-0.5' : 'bottom-2'} flex items-center gap-0.5 rounded-md bg-zinc-800/95 opacity-0 group-hover/fleet:opacity-100 group-focus-within/fleet:opacity-100 empty:hidden [@media(min-width:768px)_and_(pointer:coarse)]:hidden`}>
                {onEditKwant && (
                  <button
                    type="button"
                    onClick={(e) => {
                      e.stopPropagation();
                      onEditKwant(k);
                    }}
                    className="kw-focus focus-visible:outline-offset-0 opacity-0 group-hover/fleet:opacity-100 group-focus-within/fleet:opacity-100 focus-visible:opacity-100 inline-flex items-center justify-center w-6 h-6 rounded text-zinc-500 hover:text-sky-300 hover:bg-sky-500/10 transition-[opacity,color,background-color] motion-reduce:transition-none"
                    title={`Edit or delete ${k.name}`}
                    aria-label={`Edit or delete ${k.name}`}
                  >
                    <Pencil size={11} />
                  </button>
                )}
                {canRemove && (
                  <button
                    type="button"
                    data-remove-member={k.id}
                    data-member-opener={`${team!.id}:${k.id}`}
                    onClick={(e) => {
                      e.stopPropagation();
                      // Asks first, like the phone sheet: a stray click can't take a bot out of its team.
                      setMemberMenu({ team: team!, kwant: k, confirmRemove: true });
                    }}
                    className="kw-focus focus-visible:outline-offset-0 opacity-0 group-hover/fleet:opacity-100 group-focus-within/fleet:opacity-100 focus-visible:opacity-100 inline-flex items-center justify-center w-6 h-6 rounded text-zinc-500 hover:text-bad hover:bg-bad/10 transition-[opacity,color,background-color] motion-reduce:transition-none"
                    title={`Remove ${k.name} from @${team!.name}`}
                    aria-label={`Remove ${k.name} from @${team!.name}`}
                  >
                    <X size={11} />
                  </button>
                )}
              </span>
            )}
          </div>
          {tipId && (
            <div
              role="tooltip"
              id={tipId}
              data-pin-tip={k.id}
              hidden={!tipOpen}
              style={tipOpen ? { top: rowTip!.top, left: rowTip!.left } : undefined}
              className="fixed z-50 max-w-[320px] rounded-lg border border-hairline-strong bg-surface-overlay px-2.5 py-2 text-meta shadow-float pointer-events-none"
            >
              <span className="block text-zinc-400">{tipHead}</span>
              <span className="block text-zinc-100 break-words whitespace-normal">{fullLine}</span>
            </div>
          )}
          {pin?.alsoIn && (
            <span id={`pin-also-${k.id}`} className="sr-only">
              Also listed in @{pin.alsoIn}
            </span>
          )}
          {/* new look D: one <StatusLine> per row (the coloured word, then the detail); "Waiting for you" replaces the
              avatar's "!" and the amber dot. An idle row says "Standing by · <title>". */}
          <StatusLine
            {...sl}
            wrap={!!((chat || pin) && (asked || attLine))}
            stacked={stacked}
            className={`${stacked ? '' : actionRoom}${!phone && hasRowActions ? ' min-h-[1.125rem]' : ''}`}
            detailClassName={stacked ? actionRoom : undefined}
            title={busyLine ? busyTitle ?? null : doneLine ?? k.title ?? null}
            data={busyLine ? { 'data-bot-busy': '' } : doneLine ? { 'data-bot-done': '' } : undefined}
          />
        </div>
        {/* Phones' Bots tab: the same ⋯ at every row's end (B4), 44×44; it opens the bot's actions,
            with Edit, and Remove when it is in a team. The Chats tab's rows have no actions. */}
        {/* a11y-pass (#1817): a touch tablet (≥768px, coarse pointer) shows the desktop list, where Edit and
            Remove only appear on hover. It gets the phone's 44px ⋯ instead; a mouse never sees it. */}
        {!chat && (phone || hasRowActions) && (onEditKwant || (team && onUpdateTeamMembers && !isLead)) && (
          <button
            type="button"
            onClick={(e) => {
              e.stopPropagation();
              playSfx('click');
              setMemberMenu({ team, kwant: k });
            }}
            data-member-opener={`${team?.id ?? 'none'}:${k.id}`}
            data-row-more
            aria-haspopup="dialog"
            aria-label={`More for ${k.name}`}
            title={`More for ${k.name}`}
            className={`${phone ? 'inline-flex' : 'hidden [@media(min-width:768px)_and_(pointer:coarse)]:inline-flex'} relative -mr-1.5 -my-1 w-11 h-11 shrink-0 items-center justify-center rounded-lg text-muted hover:text-zinc-100 hover:bg-ink/[0.06] active:bg-ink/[0.08] transition-colors focus-visible:outline focus-visible:outline-2 focus-visible:outline-sky-400`}
          >
            <MoreHorizontal size={16} aria-hidden="true" />
          </button>
        )}
      </div>
    );
  };

  // team-needs-you-lands: where a waiting bot's ask opens (the team rollup's "N needs you"). Its own row opens its chat.
  const openAttention = (a: AttentionRow<Kwant>) => {
    if (a.needs && onOpenNeedsYou) return onOpenNeedsYou(a.needs);
    if (a.review && onOpenReview) return onOpenReview(a.review);
    if (a.item && onOpenNeedsYou) return onOpenNeedsYou({ kwant_id: a.kwant.id, line: a.line ?? '', item: a.item });
    onSelectKwant(a.kwant);
  };

  // The same per-rank counts feed the visual rollup (teamRollup) and the team row's accessible name;
  // kept in one place so they can't drift apart.
  const teamCounts = (t: Team) => {
    const c = { needs: 0, stuck: 0, review: 0, finished: 0, working: 0 };
    for (const id of new Set(memberIdsOf(t))) {
      const r = rankOf.get(id);
      if (r === 1) c.needs++;
      else if (r === 2) c.stuck++;
      else if (r === 3) c.review++;
      else if (r === 4) c.finished++;
      else if (r === 5) c.working++;
    }
    return c;
  };

  // new-look-shell B1 (audit.md §4): a team group's rollup in words, "1 needs you · 2 working". No dots, no count
  // pill: the one count is on the Needs you row. Gone when nobody in the team needs anything or works.
  // new-look-monitor (Mira R2-1): its own second line under the name, so it isn't cut off at 216-256 px; each part
  // in its own tone (needs you warn, stuck bad, the rest zinc-400), and the full text in `title`. Mira M2: it wraps
  // between parts (a part never breaks inside), so the default 256 px sidebar shows all of it on at most two lines.
  const teamRollup = (t: Team, open?: () => void) => {
    if (!attention) return null;
    const c = teamCounts(t);
    const parts = [
      c.needs ? { k: 'needs', text: `${c.needs} ${c.needs === 1 ? 'needs' : 'need'} you`, tone: 'text-warn' } : null,
      c.stuck ? { k: 'stuck', text: `${c.stuck} stuck`, tone: 'text-bad' } : null,
      c.review ? { k: 'review', text: `${c.review} to review`, tone: 'text-zinc-400' } : null,
      c.finished ? { k: 'finished', text: `${c.finished} finished`, tone: 'text-zinc-400' } : null,
      c.working ? { k: 'working', text: `${c.working} working`, tone: 'text-zinc-400' } : null,
    ].filter((x): x is { k: string; text: string; tone: string } => !!x);
    if (!parts.length) return null;
    const full = parts.map((x) => x.text).join(' · ');
    // team-needs-you-lands: "N needs you" is its own target. It opens the oldest waiting member's ask the way that
    // member's row does (22i landing: its chat or thread, scrolled to the card, ringed), not the team chat, where
    // that ask never shows. The others stay on their own rows and in Needs you.
    const waiting = c.needs ? waitingMembers(attention, memberIdsOf(t)) : [];
    const first = waiting[0];
    const needsName = first
      ? waiting.length === 1
        ? `${first.kwant.name} needs you: open`
        : `${waiting.length} need you. Open ${first.kwant.name}, waiting longest`
      : undefined;
    return (
      <span
        data-team-rollup={t.id}
        title={full}
        // Above the row's covering button so its title shows on hover; a click outside "N needs you" still opens
        // the team chat. Only the needs part is a control; the rest is read by the row's own name.
        onClick={open}
        className="relative cursor-pointer basis-full order-last min-w-0 flex flex-wrap gap-x-1 pl-[42px] pr-1 -mt-0.5 text-meta leading-4 text-zinc-400"
      >
        {parts.map((x, i) => (
          // B2b (Rigel N5): the dot ends the part before it, so a wrapped second line never starts with "·"
          <span key={x.k} className="whitespace-nowrap">
            {x.k === 'needs' && first ? (
              <button
                type="button"
                data-rollup-part={x.k}
                data-rollup-open={first.kwant.id}
                aria-label={needsName}
                title={needsName}
                onClick={(e) => {
                  e.stopPropagation();
                  playSfx('click');
                  openAttention(first);
                }}
                // WCAG 2.2 target-size: a 24 px tall box (py-1) handed back with -my-1, so the line doesn't move.
                className={`${x.tone} relative -my-1 -mx-0.5 py-1 px-0.5 rounded leading-4 hover:underline underline-offset-2 focus-visible:outline focus-visible:outline-2 focus-visible:outline-sky-400`}
              >
                {x.text}
              </button>
            ) : (
              <span data-rollup-part={x.k} className={x.tone} aria-hidden="true">{x.text}</span>
            )}
            {i < parts.length - 1 && <span className="text-zinc-500" aria-hidden="true"> ·</span>}
          </span>
        ))}
      </span>
    );
  };

  // A team's chat row: opens the team chat; collapses its members, opens its settings.
  const teamRow = (t: Team, withMembers: boolean) => {
    const active = isTeamActive(t);
    const count = memberIdsOf(t).length;
    const expanded = withMembers && !collapsedTeams.has(t.id);
    // Pixel's FIX (2): the button's name should carry what the row shows when withMembers (the rollup
    // dots' counts, or the plain member count), not just "open the chat".
    const memberWord = `${count} ${count === 1 ? 'member' : 'members'}`;
    const rowLabel = withMembers
      ? [`Open the @${teamNamed(t.name)} chat`, attention ? rollupLabel(teamCounts(t)) : undefined, memberWord].filter(Boolean).join(', ')
      : `Open the @${teamNamed(t.name)} chat`;
    return (
      <div
        data-team-row={t.id}
        title={`Open the @${teamNamed(t.name)} chat`}
        className={`relative w-full flex flex-wrap items-center justify-between px-1.5 py-1.5 rounded-[10px] text-ui font-medium text-left group border border-transparent kw-raise ${
          active ? 'kw-raise-on' : 'text-zinc-300 hover:text-zinc-50'
        }`}
      >
        {/* One real button opens the row; the expand toggle, Team settings and the globe are its
            siblings, not its descendants (Finding 1: a button can't nest another interactive element). */}
        <button
          type="button"
          onClick={() => onSelectTeam(t)}
          aria-current={active ? 'page' : undefined}
          aria-label={rowLabel}
          className="absolute inset-0 rounded-lg cursor-pointer focus-visible:outline focus-visible:outline-2 focus-visible:outline-sky-400"
        />
        <div className="flex items-center gap-1.5 min-w-0 flex-1">
          {withMembers && (
            <button
              type="button"
              onClick={(e) => {
                e.stopPropagation();
                toggleTeam(t.id);
              }}
              aria-expanded={expanded}
              aria-label={expanded ? `Hide @${t.name} members` : `Show @${t.name} members`}
              // WCAG 2.2 target-size (axe, a11y-guard-blocks): the button's own box is 24x24 (p-1 around a 16px
              // chip), because axe measures the element, not a ::before halo. -m-1 hands the extra 4px per side
              // back, so it still takes 16x16 in the row and nothing moves. It looks as before: the hover fill
              // is the inner 16px chip, and the browser's own focus ring is pulled in 4px (rounded-lg minus 4px
              // keeps the old 4px corners) so it hugs the chip. Touch phones: the global 44px icon-button rule
              // (modern.css) only matches a direct svg child, so its 44px box, centring and zero margin are
              // restated here, with the fill and ring on the 44px button exactly as before.
              className="group/toggle kw-focus focus-visible:outline-offset-[-4px] [@media(max-width:767px)_and_(pointer:coarse)]:focus-visible:outline-offset-0 relative -m-1 p-1 rounded-lg outline-offset-[-4px] text-zinc-500 hover:text-zinc-200 [@media(max-width:767px)_and_(pointer:coarse)]:m-0 [@media(max-width:767px)_and_(pointer:coarse)]:min-w-11 [@media(max-width:767px)_and_(pointer:coarse)]:inline-flex [@media(max-width:767px)_and_(pointer:coarse)]:items-center [@media(max-width:767px)_and_(pointer:coarse)]:justify-center [@media(max-width:767px)_and_(pointer:coarse)]:rounded [@media(max-width:767px)_and_(pointer:coarse)]:outline-offset-0 [@media(max-width:767px)_and_(pointer:coarse)]:hover:bg-zinc-700/60"
            >
              <span className="block p-0.5 rounded group-hover/toggle:bg-zinc-700/60 [@media(max-width:767px)_and_(pointer:coarse)]:group-hover/toggle:bg-transparent">
                <ChevronDown size={12} className={`block transition-transform duration-150 motion-reduce:transition-none ${expanded ? '' : '-rotate-90'}`} />
              </span>
            </button>
          )}
          <Users size={14} className={active ? 'text-sky-400' : 'text-zinc-500 group-hover:text-zinc-400'} aria-hidden="true" />
          <span className="truncate min-w-0">@{t.name}</span>
        </div>
        <div className="flex items-center gap-1 flex-shrink-0">
          {/* The gear stays visible (audit S18): hover-only controls hide from touch and from discovery */}
          {onManageTeam && (
            <button
              type="button"
              onClick={(e) => {
                e.stopPropagation();
                playSfx('click');
                onManageTeam(t);
              }}
              // WCAG 2.2 target-size (axe): a 24x24 box (p-1.5 around 12px), -m-0.5 hands the extra back so the row
              // keeps its spacing; touch phones restate the 44px icon-button rule, as on the chevron
              className="kw-focus focus-visible:outline-offset-[-2px] relative -m-0.5 p-1.5 hover:text-zinc-100 hover:bg-ink/[0.06] rounded transition-colors motion-reduce:transition-none text-zinc-500 [@media(max-width:767px)_and_(pointer:coarse)]:m-0 [@media(max-width:767px)_and_(pointer:coarse)]:min-w-11 [@media(max-width:767px)_and_(pointer:coarse)]:min-h-11 [@media(max-width:767px)_and_(pointer:coarse)]:inline-flex [@media(max-width:767px)_and_(pointer:coarse)]:items-center [@media(max-width:767px)_and_(pointer:coarse)]:justify-center"
              title={`Team settings for @${t.name}`}
              aria-label={`Team settings for @${t.name}`}
            >
              <Settings2 size={12} />
            </button>
          )}
          {/* Last in the row, like the bot rows' globe, so every globe lines up in one column (QA N1) */}
          {onWatchBrowser && (
            <GlobeSlot browsing={!browserNeedsYou?.has(t.id) ? browsingOwners[t.id] : undefined} name={`@${t.name}`} phone={phone} className="mr-px" onWatch={onWatchBrowser} />
          )}
        </div>
        {/* new-look-layers 3: the member count closes the row, right of the gear (desktop; the row's name says it too) */}
        {withMembers && !phone && count > 0 && (
          <span data-row-count="members" aria-hidden="true" className="relative shrink-0 min-w-[14px] ml-1 text-right text-meta text-zinc-400 tabular-nums pointer-events-none">
            {count}
          </span>
        )}
        {withMembers && !phone && teamRollup(t, () => onSelectTeam(t))}
      </div>
    );
  };

  const addMember = (t: Team) => {
    const memberIds = memberIdsOf(t);
    const candidates = kwants.filter((k) => !memberIds.includes(k.id));
    // Bots failed to load: the team isn't empty, its members just aren't here, so no "Add member" over an empty picker (Mira).
    if (!onUpdateTeamMembers || kwantsFailed) return null;
    if (addingTo !== t.id) {
      return (
        <button
          type="button"
          onClick={() => {
            setAddingTo(t.id);
            playSfx('click');
          }}
          className="w-full flex items-center gap-2 px-2 py-1 rounded-md text-meta text-sky-400/90 hover:text-sky-300 hover:bg-sky-500/10 transition-colors"
        >
          <span className="w-[18px] h-[18px] flex items-center justify-center rounded border border-dashed border-sky-500/40">
            <Plus size={11} />
          </span>
          <span>Add member</span>
        </button>
      );
    }
    return (
      <div className="rounded-lg border border-zinc-700/60 bg-zinc-900/90 p-1 space-y-0.5">
        <div className="flex items-center justify-between px-1.5 pt-0.5 pb-1 text-meta text-zinc-500">
          <span>Add to @{t.name}</span>
          <button type="button" onClick={() => setAddingTo(null)} className="kw-focus -my-1 inline-flex items-center justify-center w-6 h-6 rounded hover:text-zinc-200 hover:bg-zinc-700/60" title="Cancel" aria-label="Cancel">
            <X size={11} />
          </button>
        </div>
        {candidates.map((k) => (
          <button
            key={k.id}
            type="button"
            onClick={() => {
              onUpdateTeamMembers(t, [...memberIds, k.id]);
              setAddingTo(null);
            }}
            className="w-full flex items-center gap-2 px-1.5 py-1 rounded-md text-meta text-zinc-300 hover:bg-sky-500/10 hover:text-zinc-100 text-left"
          >
            <ModernAvatar role={k.avatar_sprite} name={k.name} size={18} kwantId={k.id} />
            <span data-pick-name className={`flex-1 min-w-0 ${NAME_WRAP}`} title={k.name}>{k.name}</span>
            <span className="shrink-0 text-meta text-zinc-500 truncate max-w-[80px]">{k.title}</span>
          </button>
        ))}
        {candidates.length === 0 && <div className="px-1.5 py-1 text-meta text-zinc-500">Every bot is already in this team.</div>}
        <button
          type="button"
          onClick={() => {
            setAddingTo(null);
            onSummonKwant(t);
          }}
          className="w-full flex items-center gap-2 px-1.5 py-1 rounded-md text-meta text-sky-400 hover:bg-sky-500/10 border-t border-zinc-800 mt-0.5 pt-1.5"
        >
          <UserPlus size={13} />
          <span>Create a new bot…</span>
        </button>
      </div>
    );
  };

  // Pip isn't one of the person's bots: BOTS counts and lists only their own (kg5, A.2).
  const ownBots = withoutGuide(kwants, guideId);
  const groups = botGroups(teams, ownBots);
  // "Couldn't load teams/bots. Retry": when Retry worked while focused, the line goes, so focus moves to what loaded
  // (the first team, or the first bot) instead of dropping to the page.
  const retryTeamsRef = useRetryFocus(teamsFailed, '[data-team-group] [data-team-row] button');
  const retryKwantsRef = useRetryFocus(kwantsFailed, '[data-bot-row] button');
  // new-look-shell B1: one "+" per section, and every one opens the same "+ New" menu (Bot, Team, Channel, Team from
  // a template). Channel is offered once the space has a bot to answer in it.
  const newMenu = (section: string) => phone && phoneTop ? null : (
    <NewMenu
      section={section}
      phone={phone}
      onBot={() => onSummonKwant()}
      onTeam={onCreateTeam}
      onChannel={onCreateChannel && kwants.length > 0 ? onCreateChannel : undefined}
    />
  );
  // Resize: drag the right edge, or focus it and use the arrow keys (Home/End for the limits); a double click goes
  // back to the default. The width is saved per space when the drag or key press ends.
  const resizeFrom = useRef<{ x: number; w: number } | null>(null);
  const setAndSave = (w: number) => setWidth(saveSidebarWidth(space.id, w));
  const onResizeDown = (e: React.PointerEvent<HTMLDivElement>) => {
    if (e.button !== 0) return;
    e.preventDefault();
    e.currentTarget.setPointerCapture?.(e.pointerId);
    resizeFrom.current = { x: e.clientX, w: width };
  };
  const onResizeMove = (e: React.PointerEvent<HTMLDivElement>) => {
    const from = resizeFrom.current;
    if (from) setWidth(clampSidebarWidth(from.w + e.clientX - from.x));
  };
  const onResizeUp = () => {
    if (!resizeFrom.current) return;
    resizeFrom.current = null;
    setAndSave(width);
  };
  const onResizeKey = (e: React.KeyboardEvent<HTMLDivElement>) => {
    const to =
      e.key === 'ArrowLeft' ? width - SIDEBAR_STEP : e.key === 'ArrowRight' ? width + SIDEBAR_STEP : e.key === 'Home' ? SIDEBAR_MIN : e.key === 'End' ? SIDEBAR_MAX : null;
    if (to === null) return;
    e.preventDefault();
    setAndSave(to);
  };

  return (
    <aside
      ref={asideRef}
      aria-label={`${space.name} chats and bots`}
      data-kw-sidebar
      id={drawer ? drawerId : undefined}
      data-sidebar-drawer={drawer ? '' : undefined}
      style={phone || drawer ? undefined : { width }}
      className={`${
        phone ? 'w-full flex-1 min-h-0 bg-surface-side' : drawer ? 'drawer-float absolute z-50 w-[248px]' : 'kw-pane-side relative h-full'
      } flex flex-col select-none flex-shrink-0`}
    >
      {!phone && !drawer && (
        <div
          role="separator"
          aria-orientation="vertical"
          aria-label="Resize the sidebar"
          aria-valuemin={SIDEBAR_MIN}
          aria-valuemax={SIDEBAR_MAX}
          aria-valuenow={width}
          aria-valuetext={`${width} pixels`}
          tabIndex={0}
          title="Drag to resize. Double-click to reset."
          data-sidebar-resize
          onPointerDown={onResizeDown}
          onPointerMove={onResizeMove}
          onPointerUp={onResizeUp}
          onPointerCancel={onResizeUp}
          onDoubleClick={() => setAndSave(SIDEBAR_DEFAULT)}
          onKeyDown={onResizeKey}
          // new-look-layers 1a: the handle lives in the gap between the panes, a 4 x 32 grip (direction.md rule 6)
          className="kw-gap-handle-end group absolute top-0 bottom-0 z-20 w-3 cursor-col-resize touch-none focus-visible:outline-none"
        >
          <span aria-hidden className="kw-gap-grip absolute left-1/2 top-1/2 -translate-x-1/2 -translate-y-1/2 h-8 w-1 rounded-full" />
        </div>
      )}
      {/* Which place this window is (This Mac or a server) and the way to the place picker; desktop app only. */}
      <PlaceChipRow phone={phone} />
      {/* The open space. Desktop switches spaces on the rail, so this is its name and settings;
          phones have no rail, so here it is their one switcher. */}
      <div className="relative p-2 border-b border-zinc-800/60">
        {phone ? (
          <div className="flex items-center gap-1">
          <button
            type="button"
            onClick={() => {
              playSfx('click');
              setSwitcherOpen((v) => !v);
            }}
            data-space-toggle
            aria-label={`${space.name}: switch space`}
            title={space.name}
            aria-haspopup="menu"
            aria-expanded={switcherOpen}
            className={`${phoneTop ? 'flex-1 min-w-0 min-h-11' : 'w-full'} flex items-center gap-2.5 px-1.5 py-1.5 rounded-lg text-left hover:bg-zinc-800/60 transition-colors focus-visible:outline focus-visible:outline-2 focus-visible:outline-sky-500`}
          >
            <SpaceTile space={space} size={phoneTop ? 24 : 32} dev={false} />
            <span className="flex-1 min-w-0">
              <span className="block text-ui font-semibold text-zinc-50 truncate">{space.name}</span>
              {!phoneTop && <SpaceSubline counts={countsWithoutGuide(space.counts, guideId, kwants.map((k) => k.id))} devOn={devOn} approvals={space.approvals} />}
            </span>
            <ChevronDown size={14} className={`shrink-0 text-zinc-500 transition-transform motion-reduce:transition-none ${switcherOpen ? 'rotate-180' : ''}`} aria-hidden="true" />
          </button>
          {phoneTop}
          </div>
        ) : (
          <div className="flex items-center gap-2 pl-1.5 py-1.5" data-space-header>
            <SpaceTile space={space} size={32} dev={false} />
            <span className="flex-1 min-w-0">
              {/* design-check-3 round 3: in the Mac app the name is the space menu toggle (Move space lives there),
                  so the header group stays 2 buttons and the sub-line keeps its width */}
              <h1 className="text-ui font-semibold text-zinc-50 min-w-0" title={space.name}>
                {macApp ? (
                  <button
                    type="button"
                    data-space-toggle
                    onClick={() => {
                      playSfx('click');
                      setSwitcherOpen((v) => !v);
                    }}
                    aria-label={`${space.name}: space menu`}
                    aria-haspopup="menu"
                    aria-expanded={switcherOpen}
                    className="max-w-full inline-flex items-center gap-1 rounded-md hover:bg-ink/[0.06] transition-colors motion-reduce:transition-none focus-visible:outline focus-visible:outline-2 focus-visible:outline-sky-400"
                  >
                    <span className="truncate">{space.name}</span>
                    <ChevronDown
                      size={14}
                      aria-hidden="true"
                      className={`shrink-0 text-zinc-500 transition-transform motion-reduce:transition-none ${switcherOpen ? 'rotate-180' : ''}`}
                    />
                  </button>
                ) : (
                  <span className="block truncate">{space.name}</span>
                )}
              </h1>
              <SpaceSubline counts={countsWithoutGuide(space.counts, guideId, kwants.map((k) => k.id))} devOn={devOn} approvals={space.approvals} />
            </span>
            {/* design-check-3 fix 1: the two header buttons share one gap-1 group, so the sub-line keeps its width */}
            <span className="shrink-0 flex items-center gap-1" data-space-header-actions>
            {/* new-look-layers 3: Hide sidebar. As the drawer it is the visible close in the corner Show sidebar sits under (design-check-1b). */}
            {onHideSidebar && (
              <button type="button" onClick={onHideSidebar} data-hide-sidebar aria-label="Hide sidebar" title="Hide sidebar" className={headerGhost}>
                <PanelLeft size={16} aria-hidden="true" />
              </button>
            )}
            <button
              type="button"
              onClick={() => {
                playSfx('click');
                onOpenSpaceSettings();
              }}
              data-space-settings-open
              data-preload="settings"
              aria-label={`Settings for ${space.name}`}
              title={`Settings for ${space.name}`}
              className={headerGhost}
            >
              <Settings size={16} aria-hidden="true" />
            </button>
            </span>
          </div>
        )}
        {(phone || macApp) && switcherOpen && (
          <SpaceSwitcher
            spaces={spaces}
            currentId={space.id}
            onSwitch={onSwitchSpace}
            onCreate={onCreateSpace}
            onOpenSpaceSettings={onOpenSpaceSettings}
            onOpenArchived={onOpenArchived}
            onClose={closeSwitcher}
            sheet={phone}
            currentCounts={countsWithoutGuide(space.counts, guideId, kwants.map((k) => k.id))}
          />
        )}
      </div>

      {phone && phoneBody ? (
        <div className={`flex-1 overflow-y-auto ${pipPad ? 'pb-[64px]' : ''}`} data-phone-tab-body>
          {phoneBody}
        </div>
      ) : (
      /* #1801: fades at the bottom while more is below (Channels under the fold) */
      <div ref={listRef} className={`kw-fade-bottom flex-1 overflow-y-auto p-2 space-y-4 ${pipPad ? 'pb-[64px]' : ''}`} data-sidebar-list>
        {/* new-look-phone-tabs: Chats opens with who waits for you, by name; the number is on the Needs you tab only */}
        {chatsTab && phoneTop && waitingNames.length > 0 && (
          <button type="button" onClick={onOpenInbox} data-who-waits className="w-full min-h-11 flex items-center gap-2.5 px-3 py-2 rounded-xl bg-warn-soft text-ui font-medium text-zinc-100 text-left kw-focus">
            <Hand size={16} className="shrink-0 text-warn" aria-hidden="true" />
            <span className="flex-1 min-w-0">{waitLine(waitingNames.map((k) => k.name))}</span>
            <span className="shrink-0 flex -space-x-1.5" aria-hidden="true">
              {waitingNames.slice(0, 3).map((k) => (
                <ModernAvatar key={k.id} role={k.avatar_sprite} name={k.name} size={22} kwantId={k.id} />
              ))}
            </span>
            <ChevronDown size={14} className="shrink-0 -rotate-90 text-zinc-500" aria-hidden="true" />
          </button>
        )}
        {showChats && !(phone && phoneTop) && (
        <div className="space-y-0.5" data-utility-rows>
          <button type="button" onClick={onOpenSearch} className={navRow(false)} data-search-row data-preload="search">
            <Search size={15} className="text-zinc-500" aria-hidden="true" />
            <span className="truncate flex-1">Search {space.name}</span>
            {!phone && <kbd className="shrink-0 rounded border border-hairline-strong px-1 text-meta font-sans text-zinc-400">{isMac ? '⌘K' : 'Ctrl K'}</kbd>}
          </button>
          {/* kwant Life F1: Today, only while Life is on. Phones open it from Pinned. */}
          {onOpenToday && !phone && (
            <button type="button" onClick={onOpenToday} aria-current={todayActive ? 'page' : undefined} className={navRow(todayActive)} data-today-row>
              <Sun size={15} className={todayActive ? 'text-sky-400' : 'text-zinc-500'} aria-hidden="true" />
              <span className="truncate flex-1">Today</span>
            </button>
          )}
          {/* new-look-shell B1: Needs you (today's Inbox) holds the sidebar's one count. Phones have it as a tab. */}
          {onOpenInbox && !phone && (
          <button
            type="button"
            onClick={onOpenInbox}
            aria-current={inboxActive ? 'page' : undefined}
            className={navRow(inboxActive)}
            aria-label={inboxCount > 0 ? `${NEEDS_YOU_LABEL}, ${inboxCount} waiting on you` : undefined}
            data-needs-you-row
          >
            <Hand size={15} className={inboxActive ? 'text-sky-400' : inboxCount > 0 ? 'text-warn' : 'text-zinc-500'} aria-hidden="true" />
            <span className="truncate flex-1">{NEEDS_YOU_LABEL}</span>
            {/* needs-you-one-count R1: the one Needs you number, always amber when shown, nothing at 0. */}
            {inboxCount > 0 && (
              <span data-inbox-pill="ask" aria-hidden="true" className={`shrink-0 min-w-[18px] px-1.5 py-px rounded-full ${inboxPillClass(true)} text-meta font-semibold text-center tabular-nums`}>
                {badgeText(inboxCount)}
              </span>
            )}
          </button>
          )}
        </div>
        )}

        {showChats && !(phone && phoneTop) && (
        <section data-pinned-section aria-labelledby="kw-pinned-head">
          <div className={sectionHead}>
            <h2 id="kw-pinned-head" className="whitespace-nowrap shrink-0">Pinned</h2>
            {/* new-look-layers 3: Pin a page opens All pages, where the unpinned pages wait; nothing to pin, no + */}
            {rowPlace.more.length > 0 && (
              <button
                type="button"
                onClick={() => setMoreOpen(true)}
                aria-label="Pin a page"
                title="Pin a page"
                aria-controls="kw-sidebar-more"
                data-pin-page
                className="shrink-0 w-6 h-6 inline-flex items-center justify-center rounded-lg text-zinc-400 hover:text-zinc-100 hover:bg-ink/[0.06] focus-visible:outline focus-visible:outline-2 focus-visible:outline-sky-400"
              >
                <Plus size={14} aria-hidden="true" />
              </button>
            )}
          </div>
          <div ref={utilityRows} className="mt-1 space-y-0.5">
            {hasMissions && moreRow('missions')}
            {hasJar && moreRow('jar')}
            {onOpenPocketApps && (
            <button
              type="button"
              onClick={() => {
                markNewSeen('pocket-apps');
                onOpenPocketApps();
              }}
              aria-current={pocketAppsActive ? 'page' : undefined}
              className={navRow(pocketAppsActive)}
              data-pocket-apps-row
            >
              <Boxes size={15} className={pocketAppsActive ? 'text-accent-ink' : 'text-zinc-500'} aria-hidden="true" />
              <span className="truncate flex-1">Pocket apps</span>
              <NewTag id="pocket-apps" />
            </button>
            )}
            {/* new-look 4b: Routines is a page, current like the other Pinned rows. new-look-layers 3: the active count, when known. */}
            {onOpenRoutines && (
            <button type="button" onClick={onOpenRoutines} aria-current={routinesActive ? 'page' : undefined} className={navRow(routinesActive)} data-routines-row>
              <CalendarClock size={15} className={routinesActive ? 'text-accent-ink' : 'text-zinc-500'} aria-hidden="true" />
              <span className="truncate flex-1">Routines</span>
              {pageCounts.routines !== null && <RowCount n={pageCounts.routines} what="active" kind="routines" />}
            </button>
            )}
            {devOn && onOpenDevDesk && (
              <div data-dev-desk-pin>
                <DevDeskRow spaceId={space.id} active={devDeskActive} onOpen={onOpenDevDesk} className={navRow(devDeskActive)} teams={devTeamRefs(teams, kwants)} />
              </div>
            )}
            {rowPlace.top.map(moreRow)}
            {/* The pages not pinned yet wait here; with nothing to hold, no All pages row */}
            {rowPlace.more.length > 0 && (
              <div data-more-rows>
                <button
                  type="button"
                  onClick={() => setMoreOpen((o) => !o)}
                  aria-expanded={moreOpen}
                  aria-controls="kw-sidebar-more"
                  className={navRow(false)}
                  data-more-toggle
                >
                  <LayoutGrid size={15} className="text-zinc-500" aria-hidden="true" />
                  <span className="truncate flex-1">All pages</span>
                  <ChevronDown size={14} className={`shrink-0 text-zinc-500 transition-transform motion-reduce:transition-none ${moreOpen ? 'rotate-180' : ''}`} aria-hidden="true" />
                </button>
                <div id="kw-sidebar-more" hidden={!moreOpen} className="mt-0.5 space-y-0.5 pl-3">
                  {moreOpen && rowPlace.more.map(moreRow)}
                </div>
              </div>
            )}
          </div>
        </section>
        )}

        {/* H5 phone Chats tab: Needs you, Stuck, Finished, Working, Waiting; an empty section is not drawn */}
        {/* Phone tabs: the who-waits line already names who needs you, so its section isn't repeated (Mira #1690 item 5) */}
        {phoneSections.filter((sec) => !(phoneTop && waitingNames.length > 0 && sec.key === 'needs')).map(
          (sec) =>
            sec.rows.length > 0 && (
              <section key={sec.key} data-chats-section={sec.key} aria-labelledby={`chats-${sec.key}-head`}>
                <h2 id={`chats-${sec.key}-head`} className={`${sectionHead} ${sec.tone}`}>
                  {sec.head}
                  {!phoneTop && ` · ${sec.rows.length}`}
                </h2>
                <div className="mt-1 space-y-0.5">{sec.rows.map((a) => botRow(a.kwant, undefined, { att: a, needs: a.needs }))}</div>
              </section>
            ),
        )}
        {/* Phones' Chats tab: who needs you, then who is working, above the channels */}
        {!attOn && needsRows.length > 0 && !(phoneTop && waitingNames.length > 0) && (
          <section data-chats-section="needs" aria-labelledby="chats-needs-head">
            <h2 id="chats-needs-head" className={`${sectionHead} !text-meta !leading-4 !tracking-[0.06em] !text-warn`}>
              {NEEDS_YOU_LABEL}
              {!phoneTop && ` · ${needsRows.length}`}
            </h2>
            <div className="mt-1 space-y-0.5">
              {needsRows.map((r) => botRow(kwants.find((k) => k.id === r.kwant_id)!, undefined, { needs: r }))}
            </div>
          </section>
        )}
        {!attOn && workingBots.length > 0 && (
          <section data-chats-section="working" aria-labelledby="chats-working-head">
            <h2 id="chats-working-head" className={sectionHead}>Working</h2>
            <div className="mt-1 space-y-0.5">{workingBots.map((k) => botRow(k, undefined, {}))}</div>
          </section>
        )}

        {/* Channels Section */}
        {showChats && !phone && <div aria-hidden="true" className="kw-ghr" data-group-rule />}
        {showChats && (
        <div data-chats-section="channels">
          <div className={sectionHead}>
            <h2 className="whitespace-nowrap shrink-0">Channels</h2>
            {newMenu('Channels')}
          </div>
          <div className="mt-1 space-y-0.5">
            {displayChannels.map((c) => {
              const active = isChannelActive(c);
              const watching = onWatchBrowser && browsingOwners[c.id] && !browserNeedsYou?.has(c.id) ? browsingOwners[c.id] : null;
              return (
                <ChannelRowGlobe key={c.id} channelId={c.id} watching={watching} phone={phone} name={`#${c.name}`} onWatch={onWatchBrowser}>
                  {(pad) => (
                <button
                  key={c.id}
                  onClick={() => onSelectChannel(c)}
                  aria-current={active ? 'page' : undefined}
                  // The channel's header says it too; no pill on every row
                  title={layaRoutes(c, kwants.length) ? 'The best fit answers here' : undefined}
                  className={`kw-raise w-full flex items-center gap-2.5 px-2.5 py-1.5 rounded-[10px] text-ui font-medium text-left border border-transparent ${
                    active ? 'kw-raise-on' : 'text-zinc-400 hover:text-zinc-200'
                  }${pad ? (phone ? ' pr-12' : ' pr-8') : ''}`}
                >
                  <Hash size={15} className={active ? undefined : 'text-zinc-500'} />
                  <span className="truncate flex-1">{c.name}</span>
                  {!active && channelUnread(c) !== null && <RowCount n={channelUnread(c)!} what="unread" kind="unread" />}
                </button>
                  )}
                </ChannelRowGlobe>
              );
            })}
            {displayChannels.length === 0 && (
              <div className="px-2.5 py-1.5 text-meta text-zinc-500">#general opens once {space.name} has a bot.</div>
            )}
            {archivedChannels.length > 0 && (
              <div data-archived-channels>
                <button
                  type="button"
                  onClick={() => setArchivedOpen((o) => !o)}
                  aria-expanded={archivedOpen}
                  aria-controls="kw-archived-channels"
                  className={navRow(false)}
                  data-archived-toggle
                >
                  <Archive size={15} className="text-zinc-500" aria-hidden="true" />
                  <span className="truncate flex-1">Archived</span>
                  <ChevronDown size={14} className={`shrink-0 text-zinc-500 transition-transform motion-reduce:transition-none ${archivedOpen ? 'rotate-180' : ''}`} aria-hidden="true" />
                </button>
                <div id="kw-archived-channels" hidden={!archivedOpen} className="mt-0.5 space-y-0.5 pl-3">
                  {archivedOpen &&
                    archivedChannels.map((c) => {
                      const active = isChannelActive(c);
                      return (
                        <button
                          key={c.id}
                          type="button"
                          onClick={() => onSelectChannel(c)}
                          aria-current={active ? 'page' : undefined}
                          className={navRow(active)}
                        >
                          <Hash size={15} className={active ? undefined : 'text-zinc-500'} aria-hidden="true" />
                          <span className="truncate flex-1">{c.name}</span>
                        </button>
                      );
                    })}
                </div>
              </div>
            )}
          </div>
        </div>
        )}

        {/* Every bot once, grouped by team; bots in no team last. new-look-layers 3: below Channels (Pinned / Channels / Bots, home-1440) */}
        {showBots && !phone && <div aria-hidden="true" className="kw-ghr" data-group-rule />}
        {showBots && (
        <div data-bot-list>
          <div className={sectionHead}>
            <h2 className="whitespace-nowrap shrink-0">Bots</h2>
            {newMenu('Bots')}
          </div>
          <div className="mt-1 space-y-2">
            {kwantsFailed && (
              <RetryLine what="bots" data-bots-failed buttonRef={retryKwantsRef} retrying={kwantsRetrying} onRetry={onRetryKwants} />
            )}
            {teamsFailed && (
              <RetryLine what="teams" data-teams-failed buttonRef={retryTeamsRef} retrying={teamsRetrying} onRetry={onRetryTeams} />
            )}
            {ownBots.length === 0 && teams.length === 0 && !teamsFailed && !kwantsFailed && (
              <div className="px-2.5 py-1.5 text-meta text-zinc-500">No bots in {space.name} yet.</div>
            )}
            {groups.map((g) =>
              g.team ? (
                <div key={g.team.id} data-team-group={g.team.id}>
                  {teamRow(g.team, true)}
                  {!collapsedTeams.has(g.team.id) && (
                    <div className="ml-[13px] pl-1.5 border-l border-zinc-800 mt-0.5 space-y-0.5">
                      {g.bots.map((k) => botRow(k, g.team!))}
                      {addMember(g.team)}
                    </div>
                  )}
                </div>
              ) : (
                g.bots.length > 0 && (
                  <div key="no-team" data-team-group="none">
                    {showNoTeamHeading(teams, g.bots) && (
                      <div className="px-2 pt-1 pb-0.5 text-meta font-semibold text-zinc-500">No team</div>
                    )}
                    <div className="space-y-0.5">{g.bots.map((k) => botRow(k))}</div>
                  </div>
                )
              ),
            )}
          </div>
        </div>
        )}

        {/* Phones' Chats tab: team chats are chats too; their members live on the Bots tab */}
        {section === 'chats' && teams.length > 0 && (
        <div data-chats-section="teams">
          <div className={sectionHead}>
            <span>Team chats</span>
          </div>
          <div className="mt-1 space-y-0.5">
            {teams.map((t) => (
              <React.Fragment key={t.id}>{teamRow(t, false)}</React.Fragment>
            ))}
          </div>
        </div>
        )}

        {/* Phones' Chats tab: every other bot's direct chat, by name */}
        {directBots.length > 0 && (
          <section data-chats-section="direct" aria-labelledby="chats-direct-head">
            <h2 id="chats-direct-head" className={sectionHead}>Direct chats</h2>
            <div className="mt-1 space-y-0.5">{directBots.map((k) => botRow(k, undefined, {}))}</div>
          </section>
        )}

      </div>
      )}

      {/* Desktop: a one-time tip; Settings › All spaces keeps "Use kwant bots on your phone" for later.
          #1801: in its own slot, out of the scroll area, so it is never cut off. */}
      {section === 'all' && onOpenPhoneApp && <PhoneAppTip slot="mx-2 mt-2 shrink-0" className={navRow(false)} onOpen={onOpenPhoneApp} />}

      {/* Footer, one group under one line: Plugins & MCPs (plugins-page), then what this space's bots run on, from the
          real checks. The phone has the first in More, and the second on Chats only while nothing can run, so setup is
          never hidden there. */}
      {(pluginsRow || placeLine || accountsLine) && (
        <div className="plg-foot bg-surface-rail/60" data-sidebar-foot>
          {pluginsRow && <PluginsRow counts={pluginCounts} active={pluginsActive} className={navRow(pluginsActive)} onOpen={onOpenPlugins!} />}
          {placeLine && (
            /* away-p1b: a space moved to the person's server says where it runs instead (Mira's 07) */
            <div className="flex" data-place-footer>
              <PlaceLine space={space} servers={moveServers} />
            </div>
          )}
          {accountsLine && (
            <button
              type="button"
              onClick={lost ? () => onOpenAccounts?.(lost.profileId) : offerClaude ? onSignInClaude : () => onOpenAccounts?.()}
              disabled={!onOpenAccounts && (!!lost || !offerClaude)}
              className="plg-acct min-w-0 text-meta text-zinc-400 transition-colors hover:text-zinc-300 disabled:hover:text-zinc-400 motion-reduce:transition-none kw-focus"
              title={runsOn.length > 1 ? `Runs on ${runsOn.join(', ')}` : undefined}
              data-accounts-line
            >
              <span className="plg-acct-icon" aria-hidden="true">
                {readyCount === null ? (
                  <Loader2 size={13} className="text-sky-400 animate-spin motion-reduce:animate-none" />
                ) : readyCount > 0 ? (
                  <CheckCircle2 size={13} className="text-ok" />
                ) : (
                  <KeyRound size={13} className="text-info" />
                )}
              </span>
              {/* The prompt wraps, so its fix is never cut off */}
              <span className={readyCount === 0 ? 'text-left' : 'truncate'}>
                {readyCount === null
                  ? 'Checking accounts…'
                  : readyCount === 0
                    ? lost
                      ? <>{lostAccountWhat(lost)} · <span className="whitespace-nowrap">{fixAccountLabel(lost)}</span></>
                      : 'No account yet · Getting started'
                    : `${runsOn[0]} · signed in${runsOn.length > 1 ? ` +${runsOn.length - 1}` : ''}`}
              </span>
            </button>
          )}
        </div>
      )}
      {memberMenu && (
        <MemberSheet
          team={memberMenu.team}
          kwant={memberMenu.kwant}
          isLead={!!memberMenu.team && memberMenu.kwant.id === memberMenu.team.lead_kwant_id}
          confirmRemove={!!memberMenu.confirmRemove}
          onClose={closeMemberMenu}
          onChat={() => {
            setMemberMenu(null);
            onSelectKwant(memberMenu.kwant);
          }}
          onEdit={
            onEditKwant &&
            (() => {
              setMemberMenu(null);
              onEditKwant(memberMenu.kwant);
            })
          }
          onAskRemove={memberMenu.team && onUpdateTeamMembers && (() => setMemberMenu({ ...memberMenu, confirmRemove: true }))}
          onRemove={
            memberMenu.team &&
            onUpdateTeamMembers &&
            (() => {
              const { kwant } = memberMenu;
              const team = memberMenu.team!;
              closeMemberMenu();
              onUpdateTeamMembers(team, memberIdsOf(team).filter((id) => id !== kwant.id));
            })
          }
        />
      )}
    </aside>
  );
};

/** A team member's actions as a bottom sheet on phones. Removing asks once more, away from the
 * other buttons, so a stray tap can't take a bot out of its team; desktop's Remove opens straight
 * on that question, as a small centred dialog. */
const MemberSheet: React.FC<{
  /** None for a bot in no team: the sheet then has Chat and Edit only. */
  team?: Team;
  kwant: Kwant;
  isLead: boolean;
  confirmRemove: boolean;
  onClose: () => void;
  onChat: () => void;
  onEdit?: () => void;
  onAskRemove?: () => void;
  onRemove?: () => void;
}> = ({ team, kwant, isLead, confirmRemove, onClose, onChat, onEdit, onAskRemove, onRemove }) => {
  const ref = React.useRef<HTMLDivElement>(null);
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => e.key === 'Escape' && onClose();
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [onClose]);
  useEffect(() => {
    ref.current?.querySelector<HTMLElement>('button')?.focus();
  }, [confirmRemove]);
  // Tab stays inside the sheet.
  const onKeyDown = (e: React.KeyboardEvent) => {
    if (e.key !== 'Tab' || !ref.current) return;
    const items = Array.from(ref.current.querySelectorAll<HTMLElement>('button:not([disabled])'));
    const to = trapFocusTarget(items.length, items.indexOf(document.activeElement as HTMLElement), e.shiftKey);
    if (to !== null) {
      e.preventDefault();
      items[to]?.focus();
    }
  };
  const item = 'w-full flex items-center gap-3 px-3 py-2.5 rounded-lg text-left text-ui transition-colors focus-visible:outline focus-visible:outline-2 focus-visible:outline-sky-400';
  const titleId = `member-sheet-${kwant.id}`;
  return (
    <div className="fixed inset-0 z-50 bg-scrim flex items-end md:items-center md:justify-center md:p-4" onMouseDown={(e) => e.target === e.currentTarget && onClose()}>
      <div
        ref={ref}
        role="dialog"
        aria-modal="true"
        aria-labelledby={titleId}
        onKeyDown={onKeyDown}
        className="kw-sheet w-full max-h-[80vh] overflow-y-auto rounded-t-2xl bg-zinc-900 border-t border-zinc-800 p-3 shadow-2xl md:max-w-sm md:rounded-2xl md:border"
      >
        <div className="mx-auto mb-2 h-1 w-10 rounded-full bg-zinc-700 md:hidden" aria-hidden="true" />
        <div className="flex items-center gap-3 px-3 pb-3">
          <ModernAvatar role={kwant.avatar_sprite} name={kwant.name} size={32} kwantId={kwant.id} />
          <div className="min-w-0">
            <p id={titleId} className="text-ui font-semibold text-zinc-100 truncate">{kwant.name}</p>
            <p className="text-meta text-zinc-500 truncate">
              {team ? `${isLead ? 'Leads' : 'In'} @${team.name}${kwant.title ? ` · ${kwant.title}` : ''}` : kwant.title || 'No team'}
            </p>
          </div>
        </div>
        {confirmRemove && onRemove && team ? (
          <div className="px-3 pb-1 space-y-3">
            <p className="text-ui text-zinc-300">
              Remove {kwant.name} from @{team.name}? The bot stays in this space and keeps its chats.
            </p>
            <div className="grid grid-cols-2 gap-2">
              <button type="button" onClick={onClose} className="rounded-lg border border-zinc-700 px-3 py-2 text-ui text-zinc-200 hover:bg-zinc-800">
                Cancel
              </button>
              <button type="button" onClick={onRemove} className="rounded-lg bg-bad-soft px-3 py-2 text-ui font-medium text-bad hover:bg-bad/25">
                Remove
              </button>
            </div>
          </div>
        ) : (
          <div className="space-y-0.5">
            <button type="button" onClick={onChat} className={`${item} text-zinc-200 hover:bg-zinc-800`}>
              <MessageSquare size={16} className="text-zinc-400" aria-hidden="true" /> Chat with {kwant.name}
            </button>
            {onEdit && (
              <button type="button" onClick={onEdit} className={`${item} text-zinc-200 hover:bg-zinc-800`}>
                <Pencil size={16} className="text-zinc-400" aria-hidden="true" /> Edit or delete {kwant.name}
              </button>
            )}
            {team && onAskRemove && !isLead && (
              <>
                <div className="my-1 border-t border-zinc-800" />
                <button type="button" onClick={onAskRemove} className={`${item} text-bad hover:bg-bad/10`}>
                  <UserMinus size={16} aria-hidden="true" /> Remove from @{team.name}
                </button>
              </>
            )}
            {isLead && (
              <p className="px-3 pt-1 text-meta text-zinc-500">The lead can&apos;t be removed. Pick another lead in team settings first.</p>
            )}
          </div>
        )}
      </div>
    </div>
  );
};

/**
 * W1 on a channel row: the globe is its own button beside the row's, never inside it, at the right end
 * of the name line like every other row's. It stays for its 150 ms fade-out.
 */
const ChannelRowGlobe: React.FC<{
  channelId: string;
  watching: Browsing | null;
  name: string;
  phone?: boolean;
  onWatch?: (owner: string) => void;
  children: (pad: boolean) => React.ReactElement;
}> = ({ channelId, watching, name, phone, onWatch, children }) => {
  const { value, leaving } = useFadeOut(watching);
  if (!value || !onWatch) return children(false);
  return (
    <div className="relative" data-channel-browsing={channelId}>
      {children(true)}
      <span className="absolute right-2 top-1/2 -translate-y-1/2 flex">
        <WatchGlobe name={name} host={value.host} phone={phone} leaving={leaving} onWatch={() => onWatch(value.owner)} />
      </span>
    </div>
  );
};
