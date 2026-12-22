// The Dev desk: a row pinned at the top of the sidebar in a Dev space, and its page with two tabs,
// What landed and Reviews. The page fetches plan §3.2's routes, updates live on the `dev_card`
// SSE (App re-sends it as DEV_CARD_EVENT) and mounts Iris's cards (#314) through DevDeskSlots.

import React, { Suspense, useCallback, useEffect, useId, useMemo, useRef, useState, useSyncExternalStore } from 'react';
import { ChevronLeft, Code, RefreshCw } from 'lucide-react';
import { PageHeader } from './PageHeader';
import { DEV_FEATURES, DEV_OFF, DevModeState, checkedLabel, DevTeamRef, cardRepoLabel, cardsOfRepo, gitOnlyRepo, devApi, devStore, deskStatus, firstRun, freshReviewsLine, repoFilters, reposSummary } from '../devMode';
import { FindingAction, LandedPage, ShellCard, asCard, parseCards, parseLandedPage } from '../dev/shellTypes';
import { LandedList, ReleaseNotesSheet, ReviewCard, Rollup } from './DevDeskSlots';
import { useDevMode } from './DevModeSwitch';
import { DevStatusLine } from './DevStatusLine';
import { TicketsPanel, useTickets } from './dev/TicketsTab';
import { siteOrigins } from '../dev/tickets';
import { openGitHubConnect } from './GitHubConnect';
import { JiraHint, useJira } from './JiraSettings';
import { deskBadge } from '../dev/jiraSetup';
import { fetchCaller, lineNotesApi } from '../dev/lineNotesApi';
import { personFetch } from '../auth';
import { buttonClass } from './Button';
import { WorktreesPanel, useWorktrees } from './dev/WorktreesTab';
import { worktreeCount, worktreeStore } from '../dev/worktrees';
import { usePhoneLayout } from '../usePhoneLayout';
import { BuildingPanel, buildingOn, useBuilding } from './dev/BuildingTab';
import { buildingCounts, buildingStore, type Change } from '../dev/building';
import { frameworksApi, type Framework } from '../frameworks';
import { parseRecipients, type DevRecipients } from '../dev/types';
import { useMap } from '../dev/useMap';
import { mapStore } from '../dev/map';
import { NewTag } from './NewTag';
import { PlainMessage } from './Message';
import { plainError, type PlainError } from '../plainWords';
import { markNewSeen } from '../whatsNew';
import { lazyPreload } from '../lazyPreload';

// The Map tab's UI loads with the tab, not in the app's first load (ui-perf budget, #1595).
// The Map tab needs Dev mode: the idle warm-up skips it once the open space is known to have Dev mode off (unknown still
// warms it), and the tab itself warms it on hover or focus.
const MapPanel = lazyPreload('devMap', () => import('./dev/MapTab').then((m) => ({ default: m.MapPanel })), {
  idle: () => devStore.get(devStore.current())?.on !== false,
});

/** Fix it "Send to…" (#609): the card's recipients. Module-level, so each card fetches once. */
const RECIPIENTS = (cardId: string): Promise<DevRecipients> =>
  devApi.recipients(cardId).then((v) => {
    const r = parseRecipients(v);
    if (!r) throw new Error('bad recipients answer');
    return r;
  });
/** 0.9.0 G1: the review cards' line notes, over the person's session. */
const LINE_NOTES = lineNotesApi(fetchCaller((input, init) => personFetch(input as string, init)));

/** App re-sends the `dev_card` SSE as this window event: detail `{space_id, id, kind, status}`. */
export const DEV_CARD_EVENT = 'kwant:dev-card';
export interface DevCardEvent {
  space_id: string;
  id: string;
  kind: string;
  status: string;
}

const focusRing = 'focus-visible:outline focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-sky-400';

// ---------------------------------------------------------------------------
// One shared cache per space: the sidebar row and the page read the same lists.

export interface DeskData {
  landed: LandedPage | null;
  reviews: ShellCard[] | null;
  loading: boolean;
  error: string | null;
  /** The failed load's HTTP status, so the plain words can tell a restart from a crash (errors-once IR-05). */
  errorStatus?: number | null;
  /** When the last load succeeded (ms), for the header's "Checked 14:32". */
  checkedAt: number | null;
}

const EMPTY: DeskData = { landed: null, reviews: null, loading: false, error: null, checkedAt: null };
const desks = new Map<string, DeskData>();
/** The cache key: the space, or the space and one repo (0.7.2 `?repo=`). The row reads the space's. */
const deskKey = (space: string, repo: string | null = null) => (repo ? `${space}\u0000${repo}` : space);
const deskListeners = new Set<() => void>();
const inflight = new Map<string, Promise<void>>();

function setDesk(space: string, patch: Partial<DeskData>) {
  desks.set(space, { ...(desks.get(space) ?? EMPTY), ...patch });
  deskListeners.forEach((l) => l());
}

export const deskStore = {
  get: (space: string, repo: string | null = null): DeskData => desks.get(deskKey(space, repo)) ?? EMPTY,
  subscribe(l: () => void) {
    deskListeners.add(l);
    return () => void deskListeners.delete(l);
  },
  /** Loads both lists, of the whole space or of one repo; concurrent calls share one request. */
  load(space: string, repo: string | null = null): Promise<void> {
    const key = deskKey(space, repo);
    const running = inflight.get(key);
    if (running) return running;
    setDesk(key, { loading: true });
    const p = Promise.all([devApi.landed(space, undefined, repo), devApi.reviews(space, repo)])
      .then(([l, r]) => {
        const page = parseLandedPage(l);
        setDesk(key, { landed: { ...page, cards: cardsOfRepo(page.cards, repo) }, reviews: cardsOfRepo(parseCards(r), repo), loading: false, error: null, errorStatus: null, checkedAt: Date.now() });
      })
      .catch((e: unknown) =>
        setDesk(key, {
          loading: false,
          error: e instanceof Error ? e.message : 'The Dev desk couldn’t load.',
          errorStatus: e && typeof e === 'object' && typeof (e as { status?: unknown }).status === 'number' ? (e as { status: number }).status : null,
        }),
      )
      .finally(() => inflight.delete(key));
    inflight.set(key, p);
    return p;
  },
  /** Tests and shots: `space`, or `space` and a repo key. */
  _set: (space: string, patch: Partial<DeskData>, repo: string | null = null) => setDesk(deskKey(space, repo), patch),
  _reset() {
    desks.clear();
    inflight.clear();
  },
};

/** A finding or post changed a review card: the space's list and the filtered one both show it. */
function patchReview(space: string, repo: string | null, card: ShellCard) {
  for (const r of repo ? [null, repo] : [null]) {
    const list = deskStore.get(space, r).reviews;
    if (list) deskStore._set(space, { reviews: list.map((c) => (c.id === card.id ? card : c)) }, r);
  }
}

/** "14:32", 24-hour local time (now in devMode.ts, shared with the repo rows). */
export { checkedLabel };

export function useDesk(space: string, on: boolean, repo: string | null = null): DeskData {
  const data = useSyncExternalStore(deskStore.subscribe, () => deskStore.get(space, repo), () => EMPTY);
  useEffect(() => {
    if (!on) return undefined;
    void deskStore.load(space, repo);
    const onCard = (e: Event) => {
      const d = (e as CustomEvent<DevCardEvent>).detail;
      if (d?.space_id === space && d.kind !== 'release_notes') void deskStore.load(space, repo);
    };
    window.addEventListener(DEV_CARD_EVENT, onCard);
    return () => window.removeEventListener(DEV_CARD_EVENT, onCard);
  }, [space, on, repo]);
  return data;
}

export const openReviews = (reviews: ShellCard[] | null) => (reviews ?? []).filter((c) => c.status !== 'stale').length;

/** The Dev desk row badge (flow F6): new review cards from the server, else the open reviews. */
export const rowBadge = (dev: DevModeState | null, openReviewCount: number): number => dev?.new_reviews ?? openReviewCount;

/** Flow F4: while the first poll reads the last merges, the desk shows still placeholder cards. */
export const firstPolling = (dev: DevModeState | null, landedCount: number): boolean =>
  !!dev?.on && dev.status === 'watching' && !dev.polled_at && !dev.repos.some((r) => r.polled_at) && landedCount === 0;

// ---------------------------------------------------------------------------
// The sidebar row

/** The Dev desk's load failure in plain words (errors-once IR-05). */
/** errors-once IR-05 / Mira S1: a restart reloads by itself every 5 s, at most 12 times (a minute). */
export const RESTART_TRY_MS = 5000;
export const RESTART_TRIES = 12;

/** The load block's words. `gaveUp`: a restart has run out of tries, so it turns red with its one Try again. */
export function loadPlain(error: string, status?: number | null, gaveUp = false): PlainError {
  const p = plainError({ message: error, status: status ?? undefined }, { what: 'load the Dev desk' });
  if (!gaveUp || p.kind !== 'restarting') return p;
  return { ...p, tone: 'bad', head: 'kwant hasn’t come back yet.', why: 'It’s been over a minute. Try again, or check the server.', retry: true, raw: p.raw ?? error };
}

// new-look-phone-tabs: the phone Pinned tile's one line ("N building"), no other counts (Mira #1690 item 2)
export const useDevBuildingCount = (spaceId: string, teams: DevTeamRef[]): number => {
  const dev = useDevMode(spaceId);
  const building = useBuilding(spaceId, teams, !!dev?.on);
  return buildingOn(!!dev?.on, teams, building) ? buildingCounts(building.changes).open : 0;
};

export const DevDeskRow: React.FC<{ spaceId: string; active: boolean; onOpen: () => void; className?: string; teams?: DevTeamRef[] }> = ({ spaceId, active, onOpen, className, teams }) => {
  const desk = useDesk(spaceId, true);
  const dev = useDevMode(spaceId);
  const landed = desk.landed?.rollup?.count ?? 0;
  const reviews = openReviews(desk.reviews);
  // Flow F6: the badge is review cards new since the desk was last opened (the server keeps "seen",
  // so phone and desktop agree). Landed cards are news, not needs; floor approvals stay in the chat.
  // An older server without new_reviews falls back to the open reviews.
  // 0.7.6 (design §7): plus tickets waiting on you (questions, Brief ready); amber when there's one.
  // With Jira never connected (or an older server) tickets are null and the badge is the 0.7.5 one.
  const jira = useJira(spaceId, !!dev?.on);
  // df6b (design.md §3 "Other places"): "1 needs you · 2 building" ahead of the landed/reviews status.
  const building = useBuilding(spaceId, teams ?? [], !!dev?.on);
  const bc = buildingOn(!!dev?.on, teams, building) ? buildingCounts(building.changes) : { open: 0, waiting: 0 };
  const badge = deskBadge(rowBadge(dev, reviews), jira?.site ? jira.tickets : null);
  const count = badge.count;
  // Flow F4: one soft highlight the first time the row appears in this space; never again, never looping.
  const [fresh] = useState(() => !firstRun.rowSeen(spaceId));
  useEffect(() => {
    firstRun.claimRow(spaceId);
  }, [spaceId]);
  // Flow copy §4: one 160 ms pop when the count goes up, never when it goes down.
  const prev = useRef(count);
  const [pop, setPop] = useState(0);
  useEffect(() => {
    if (count > prev.current) setPop((n) => n + 1);
    prev.current = count;
  }, [count]);
  const name = badge.label;
  return (
    <button
      type="button"
      onClick={onOpen}
      aria-current={active ? 'page' : undefined}
      aria-label={name}
      data-dev-desk-row
      data-dev-row-fresh={fresh || undefined}
      className={`${
        className ??
        `w-full flex items-center gap-2.5 rounded-xl px-2.5 py-1.5 text-left ${focusRing} ${active ? 'bg-accent-soft text-zinc-50' : 'text-zinc-300 hover:bg-ink/[0.05] hover:text-zinc-50'}`
      }${fresh ? ' kw-dv-row-fresh' : ''}`}
    >
      <span className="w-7 h-7 shrink-0 rounded-lg bg-accent-soft text-sky-300 flex items-center justify-center" aria-hidden="true">
        <Code size={14} />
      </span>
      <span className="min-w-0 flex-1">
        <span className="block text-ui font-medium truncate">
          Dev desk<span className="sr-only">, </span>
        </span>
        <span className="block text-meta text-zinc-400 truncate" data-dev-desk-status>
          {badge.lead && (
            <span className="text-warn" data-dev-desk-needs>
              {badge.lead}
              {' · '}
            </span>
          )}
          {bc.open > 0 && (
            <span data-dev-desk-building>
              {bc.waiting > 0 && (
                <>
                  <span className="text-warn" data-dev-desk-building-needs>
                    {bc.waiting} {bc.waiting === 1 ? 'needs' : 'need'} you
                  </span>
                  {' · '}
                </>
              )}
              {bc.open} building{' · '}
            </span>
          )}
          {desk.landed || desk.reviews ? deskStatus(landed, reviews) : desk.error ? (active ? '' : 'Couldn’t load') : 'Loading…'}
        </span>
      </span>
      {count > 0 && (
        <span
          key={pop}
          className={`kw-dv-row-badge shrink-0${badge.tone === 'needs' ? ' kw-dv-row-badge-needs' : ''}${pop ? ' kw-dv-row-badge-pop' : ''}`}
          aria-hidden="true"
          title={badge.tickets ? badge.label : `${count === 1 ? '1 new review' : `${count} new reviews`} to look at`}
          data-dev-row-badge
          data-tone={badge.tone === 'needs' ? 'needs' : undefined}
        >
          {count > 9 ? '9+' : count}
        </span>
      )}
    </button>
  );
};

// ---------------------------------------------------------------------------
// The page

type Tab = 'landed' | 'reviews' | 'building' | 'map' | 'tickets' | 'worktrees';

export interface DevDeskViewProps {
  spaceId: string;
  spaceName: string;
  onBack?: () => void;
  /** Shown only when Notion is connected (Iris's sheet hides "Save to Notion" otherwise). */
  onSaveToNotion?: (markdown: string) => Promise<void>;
  initialTab?: Tab;
  now?: number;
  /** Connect GitHub (the status line and the empty state). Defaults to the shared connect form in place (0.7.3 B1);
   * the name stays from when it opened Loose ends. */
  onOpenLooseEnds?: (anchor?: HTMLElement) => void;
  /** The space's teams, so a team with no repo gets "Link a repo" in the repo list. */
  teams?: DevTeamRef[];
  /** 0.7.6: the space's bots, so a ticket's work reads "Built by Ann and Ben", not ids. */
  bots?: { id: string; name: string; role?: string | null; rank?: number }[];
  /** Opens a bot's chat: 0.9.0 G1 "Open {bot}'s chat" after line notes are sent (1:1, no thread), and
   * 0.9.0 H1 the Worktrees tab's "Open chat" (that thread when the worktree has one). */
  onOpenChat?: (botId: string, threadId?: string | null) => void;
  /** 0.9.0 H1: the create dialog's default bot. */
  defaultBotId?: string | null;
  /** Fix it "Send to…": "Open task ›" on a sent finding opens it on the board. */
  onOpenTask?: (taskId: string) => void;
  /** df6b: "Open the approval ›" on a waiting change: the team chat at the lead's Needs-you card. */
  onOpenApproval?: (change: Change) => void;
}

export const DevDeskView: React.FC<DevDeskViewProps> = ({ spaceId, onBack, onSaveToNotion, initialTab = 'landed', now, onOpenLooseEnds, teams, bots, onOpenChat, defaultBotId, onOpenTask, onOpenApproval }) => {
  const dev = useDevMode(spaceId);
  const connect = (anchor?: HTMLElement) => (onOpenLooseEnds ? onOpenLooseEnds(anchor) : openGitHubConnect({ space: spaceId, anchor }));
  // 0.7.2: with several repos, both lists filter by one (All · app · site) through `?repo=`.
  const filters = repoFilters(dev);
  const [repoPick, setRepoPick] = useState<string | null>(null);
  const repo = repoPick && filters.some((f) => f.key === repoPick) ? repoPick : null;
  const desk = useDesk(spaceId, true, repo);
  // errors-once IR-05: "kwant is restarting" promises it comes back by itself, so while the page is open it tries again
  // every 5 s on its own; the block has no button then.
  // Mira S1: at most RESTART_TRIES tries (a minute); then the block turns red with its one Try again and the timer stops.
  const [restartTries, setRestartTries] = useState(0);
  useEffect(() => {
    if (!desk.error) setRestartTries(0);
  }, [desk.error]);
  const gaveUp = restartTries >= RESTART_TRIES;
  // The load block's words, computed once: the block shows them and the header's Refresh reads them (Mira M1).
  const loadWords = desk.error ? loadPlain(desk.error, desk.errorStatus, gaveUp) : null;
  const restarting = !!loadWords && !desk.loading && !gaveUp && loadWords.kind === 'restarting';
  useEffect(() => {
    if (!restarting) return undefined;
    const t = window.setTimeout(() => {
      setRestartTries((n) => n + 1);
      void deskStore.load(spaceId, repo);
    }, RESTART_TRY_MS);
    return () => window.clearTimeout(t);
  }, [restarting, desk, spaceId, repo]);
  const repoLabel = useCallback((key: string | null, name?: string | null) => cardRepoLabel(dev, key, name), [dev]);
  // 0.7.3 (any-git): a repo read with plain git has no forge: no CI tile, no Post button, no "Open on" link.
  const gitOnly = useCallback((key: string | null) => gitOnlyRepo(dev, key), [dev]);
  const [tab, setTab] = useState<Tab>(initialTab);
  // 0.7.6: the Tickets tab exists only while Jira is connected; without it the desk is exactly 0.7.5's.
  const jira = useTickets(spaceId, !!dev?.on);
  const ticketsOn = !!jira.site;
  const jiraOrigins = useMemo(() => siteOrigins(jira.site), [jira.site]);
  const ticketNames = useMemo(
    () => ({ bots: Object.fromEntries((bots ?? []).map((b) => [b.id, b.name])), teams: Object.fromEntries((teams ?? []).map((t) => [t.id, t.name])) }),
    [bots, teams],
  );
  useEffect(() => {
    if (tab === 'tickets' && !ticketsOn && !jira.loading) setTab('landed');
  }, [tab, ticketsOn, jira.loading]);
  // 0.9.0 H1: Worktrees shows while Dev mode is on and the server has the routes (#486).
  const wt = useWorktrees(spaceId, !!dev?.on);
  const worktreesOn = !!dev?.on && !wt.missing;
  const phone = usePhoneLayout();
  useEffect(() => {
    if (tab === 'worktrees' && !worktreesOn) setTab('landed');
  }, [tab, worktreesOn]);
  // 0.10.9 project-map-tab: Map shows while Dev mode is on and the server has the map route. One map per repo: with
  // several repos it follows the repo picked above (All reads the first).
  const watched = (dev?.repos ?? []).filter((r) => r.status !== 'too_many' && r.status !== 'other_host' && r.status !== 'no_git' && r.status !== 'no_repo');
  const mapRepoRow = (repo ? watched.find((r) => r.key === repo) : null) ?? watched[0] ?? null;
  // One repo: no ?repo=, like the other tabs; the server maps the space's only repo.
  const mapRepo = watched.length > 1 ? mapRepoRow?.key ?? null : null;
  const mapData = useMap(spaceId, mapRepo, !!dev?.on);
  const mapOn = !!dev?.on && !mapData.missing;
  const mapHasRepo = !!mapRepoRow || (!!dev?.repo && dev.status !== 'no_repo');
  const mapRepoName = (mapRepoRow?.repo ?? dev?.repo ?? '').replace(/\/+$/, '').split('/').pop() || null;
  // B2a: the project's team reads a linked folder; the repo's team, else the first team (the server's rule), else unknown.
  const mapTeam = useMemo(() => {
    const t = (teams ?? []).find((x) => !!mapRepoRow?.team_id && x.id === mapRepoRow.team_id) ?? (teams ?? [])[0];
    if (!t?.members?.length) return null;
    const role = new Map((bots ?? []).map((b) => [b.id, b.role ?? null]));
    return t.members.map((m) => ({ id: m.id, name: m.name, role: role.get(m.id) ?? null }));
  }, [teams, bots, mapRepoRow?.team_id]);
  useEffect(() => {
    if (tab === 'map' && !mapOn) setTab('landed');
  }, [tab, mapOn]);
  useEffect(() => {
    if (tab === 'map') markNewSeen('dev-map');
  }, [tab]);
  // df6b: Building shows while Dev mode is on, a coding team exists and the server has /changes.
  const building = useBuilding(spaceId, teams ?? [], !!dev?.on);
  const isBuildingOn = buildingOn(!!dev?.on, teams, building);
  const bc = buildingCounts(building.changes);
  const codingTeams = useMemo(() => (teams ?? []).filter((t) => t.coding), [teams]);
  const [frameworks, setFrameworks] = useState<Framework[] | null>(null);
  useEffect(() => {
    if (!isBuildingOn) return undefined;
    let live = true;
    frameworksApi.list().then(
      (l) => live && setFrameworks(l),
      () => undefined,
    );
    return () => {
      live = false;
    };
  }, [isBuildingOn]);
  const reloadBuilding = useCallback(
    () => void buildingStore.load(spaceId, codingTeams.map((t) => ({ id: t.id, name: t.name, hats: t.hats }))),
    [spaceId, codingTeams],
  );
  useEffect(() => {
    if (tab === 'building' && !isBuildingOn && !building.loading) setTab('landed');
  }, [tab, isBuildingOn, building.loading]);
  // Flow F6: opening the desk clears the row badge on every device. On a deep link to /s/<space>/dev
  // the store is still empty here, so the first state to arrive (fetched before the server saw the
  // desk) is cleared too, and again once the server has it.
  useEffect(() => {
    let live = true;
    const clear = () => {
      const s = devStore.get(spaceId);
      if (live && s?.new_reviews) devStore.set(spaceId, { ...s, new_reviews: 0 });
    };
    let waiting = !devStore.get(spaceId);
    clear();
    const stop = devStore.subscribe(() => {
      if (!waiting || !devStore.get(spaceId)) return;
      waiting = false;
      clear();
    });
    devApi.deskSeen(spaceId).then(clear, () => undefined);
    return () => {
      live = false;
      stop();
    };
  }, [spaceId]);
  // Flow F4: what Dev mode does, on the first visit only; it can be closed and stays gone.
  const [intro, setIntro] = useState(() => !firstRun.introSeen(spaceId));
  // Flow copy §6: on the first visit the empty states speak in git terms and never say "Nothing has landed yet".
  const [firstVisit] = useState(() => !firstRun.introSeen(spaceId));
  useEffect(() => {
    firstRun.claimIntro(spaceId);
  }, [spaceId]);
  const [marking, setMarking] = useState(false);
  const [notes, setNotes] = useState<ShellCard | null>(null);
  const [notesError, setNotesError] = useState<string | null>(null);
  // errors-once IR-05: what failed and the raw error; the words come from plainWords.ts.
  const [actionError, setActionError] = useState<{ err: unknown; what: string } | null>(null);
  const tabsId = useId();
  const tabRefs = useRef<Array<HTMLButtonElement | null>>([]);
  // At 390 px five tabs (Map with its New tag) are wider than the track, and focus() leaves a partly visible
  // tab where it is. When the selected tab changes (End, an arrow, "Open worktrees" on a card), scroll the row
  // sideways only, as an instant jump (static under reduced motion), so the selected tab is fully in view.
  const tablistRef = useRef<HTMLDivElement | null>(null);
  useEffect(() => {
    const row = tablistRef.current;
    const el = row?.querySelector<HTMLElement>('[aria-selected="true"]');
    if (!row || !el) return;
    const r = row.getBoundingClientRect();
    const b = el.getBoundingClientRect();
    if (b.left < r.left) row.scrollLeft -= r.left - b.left + 2;
    else if (b.right > r.right) row.scrollLeft += b.right - r.right + 2;
  }, [tab]);
  const panelRef = useRef<HTMLDivElement>(null);
  const notesId = notes?.id ?? null;
  // "Open review" on a landed card: the PR whose review card gets scrolled to and focused once the
  // Reviews tab has rendered.
  const [openPr, setOpenPr] = useState<{ pr: number; repo: string | null } | null>(null);

  const openReview = useCallback((pr: number, repoKey: string | null = null) => {
    setTab('reviews');
    setOpenPr({ pr, repo: repoKey });
  }, []);

  useEffect(() => {
    if (openPr === null || tab !== 'reviews') return;
    const panel = panelRef.current;
    // The same PR number can be open in two repos: the landed card's repo picks which.
    const card =
      (openPr.repo ? panel?.querySelector<HTMLElement>(`[data-dev-card="review"][data-pr="${openPr.pr}"][data-repo="${openPr.repo.replace(/["\\]/g, '')}"]`) : null) ??
      panel?.querySelector<HTMLElement>(`[data-dev-card="review"][data-pr="${openPr.pr}"]`);
    const heading = card?.querySelector<HTMLElement>('h3');
    setOpenPr(null);
    if (!card || !heading) {
      // Not on the desk (closed since, or not reviewed yet): focus the Reviews tab so the move is still visible.
      tabRefs.current[1]?.focus();
      return;
    }
    if (!heading.hasAttribute('tabindex')) heading.setAttribute('tabindex', '-1');
    const reduce = typeof window.matchMedia === 'function' && window.matchMedia('(prefers-reduced-motion: reduce)').matches;
    card.scrollIntoView?.({ block: 'start', behavior: reduce ? 'auto' : 'smooth' });
    heading.focus({ preventScroll: true });
  }, [openPr, tab, desk.reviews]);

  // The release-notes draft: 202 gives the pending card; its ready card comes after the SSE.
  useEffect(() => {
    if (!notesId) return undefined;
    const onCard = (e: Event) => {
      const d = (e as CustomEvent<DevCardEvent>).detail;
      if (!d || d.id !== notesId || d.status === 'pending') return;
      devApi.card(notesId).then(
        (raw) => {
          const c = asCard(raw);
          if (c) setNotes(c);
          else setNotesError('The draft came back in a shape this app doesn’t know.');
        },
        (err: unknown) =>
          setNotesError(
            err && typeof err === 'object' && 'status' in err && ((err as { status: number }).status === 404 || (err as { status: number }).status === 405)
              ? 'The draft is ready, but this server can’t send it to the app yet. Update the server.'
              : err instanceof Error
                ? err.message
                : 'The draft couldn’t load.',
          ),
      );
    };
    window.addEventListener(DEV_CARD_EVENT, onCard);
    return () => window.removeEventListener(DEV_CARD_EVENT, onCard);
  }, [notesId]);

  const markSeen = useCallback(() => {
    if (marking) return;
    setMarking(true);
    setActionError(null);
    devApi
      .seen(spaceId)
      .then(() => Promise.all([deskStore.load(spaceId), repo ? deskStore.load(spaceId, repo) : undefined]))
      .catch((e: unknown) => setActionError({ err: e, what: 'mark them seen' }))
      .finally(() => setMarking(false));
  }, [spaceId, marking, repo]);

  const draftNotes = useCallback(() => {
    setActionError(null);
    setNotesError(null);
    devApi.releaseNotes(spaceId, repo).then(
      (raw) => {
        const c = asCard(raw);
        if (c) setNotes(c);
        else setActionError({ err: 'The draft came back in a shape this app doesn’t know.', what: 'start the draft' });
      },
      (e: unknown) => setActionError({ err: e, what: 'start the draft' }),
    );
  }, [spaceId, repo]);

  const onFinding = useCallback(
    async (cardId: string, findingId: string, action: FindingAction): Promise<ShellCard> => {
      const card = asCard(await devApi.finding(cardId, findingId, action));
      if (!card) throw new Error('The review came back in a shape this app doesn’t know.');
      patchReview(spaceId, repo, card);
      return card;
    },
    [spaceId, repo],
  );

  const onPost = useCallback(
    async (cardId: string): Promise<ShellCard> => {
      const card = asCard(await devApi.post(cardId));
      if (!card) throw new Error('The review came back in a shape this app doesn’t know.');
      patchReview(spaceId, repo, card);
      return card;
    },
    [spaceId, repo],
  );

  const landed = desk.landed;
  const reviews = desk.reviews ?? [];
  const landedCards = (landed?.cards ?? []).filter((c) => c.kind === 'landed');
  const newest = landedCards[0];
  const lastMerge = newest && typeof newest.pr === 'number' ? { pr: newest.pr, merged_at: newest.merged_at ?? null } : null;
  const unseen = landed?.rollup?.count ?? 0;
  // Style-v2 review (Mira, 23:30): the rollup, the tab count and the list must agree.
  // No cards and a zero rollup: the empty card alone says it (no merges yet, or nothing new); a
  // "Nothing landed since you last looked" rollup above it would only repeat it.
  const nothingLanded = !landedCards.length && unseen === 0;
  const rollupSaysLanded = unseen > 0 && !landedCards.length;
  const showRollup =
    dev?.status !== 'not_connected' && dev?.status !== 'no_repo' && !firstVisit && !nothingLanded && !rollupSaysLanded;
  const open = openReviews(desk.reviews);
  const first = !landed && !desk.reviews;
  const polling = firstPolling(dev, landedCards.length);
  // 0.7.7: older branches and pull requests get no review; one quiet line says how many were left out.
  const freshLine = freshReviewsLine(dev, repo);

  const tabs: Array<{ key: Tab; label: string; count: number; tone?: 'needs'; waiting?: number }> = [
    { key: 'landed', label: 'What landed', count: unseen },
    { key: 'reviews', label: 'Reviews', count: open },
    ...(isBuildingOn ? [{ key: 'building' as Tab, label: 'Building', count: bc.open, tone: bc.waiting ? ('needs' as const) : undefined, waiting: bc.waiting }] : []),
    ...(mapOn ? [{ key: 'map' as Tab, label: 'Map', count: 0 }] : []),
    ...(worktreesOn ? [{ key: 'worktrees' as Tab, label: 'Worktrees', count: worktreeCount(wt.list) }] : []),
    ...(ticketsOn ? [{ key: 'tickets' as Tab, label: 'Tickets', count: jira.needs, tone: 'needs' as const }] : []),
  ];
  const onTabKey = (e: React.KeyboardEvent, i: number) => {
    const n = e.key === 'ArrowRight' ? i + 1 : e.key === 'ArrowLeft' ? i - 1 : e.key === 'Home' ? 0 : e.key === 'End' ? tabs.length - 1 : null;
    if (n === null) return;
    e.preventDefault();
    const k = (n + tabs.length) % tabs.length;
    setTab(tabs[k].key);
    tabRefs.current[k]?.focus();
  };

  return (
    <div className="flex-1 flex flex-col h-full overflow-hidden" data-dev-desk>
      {/* new-look-layers 5: the shared sheet title. The quiet "Watching <repo> · <branch> · checked <when>" line is its
          subtitle; a server with a status line says that there, so the subtitle keeps to the page's purpose. */}
      <PageHeader
        title="Dev desk"
        // new-look-devdesk M1a: with the status line below, no subtitle repeats it
        subtitle={
          dev?.on && dev.status ? undefined : (
          <>
            {dev && !dev.on ? (
              <span data-dev-desk-sub>
                {DEV_OFF}
              </span>
            ) : dev?.repo && !dev.status ? (
              <span data-dev-desk-sub data-dev-desk-line>
                <span data-dev-repo-chip>
                  Watching <span className="font-mono text-zinc-300">{dev.repo}</span> · {dev.branch || 'main'}
                </span>
                {/* An older server has no status line, so "Checked" stays up here for it. */}
                {desk.checkedAt != null && (
                  <>
                    {' · '}
                    <span className="tabular-nums" data-dev-checked>
                        Checked {checkedLabel(desk.checkedAt)}
                    </span>
                  </>
                )}
              </span>
            ) : (
              'What your bots are building, and what landed.'
            )}
          </>
          )
        }
        lead={
          onBack && (
            <button type="button" onClick={onBack} aria-label="Back to chats" className={`shrink-0 ${buttonClass({ variant: 'quiet', icon: true })} max-sm:w-11 max-sm:h-11`}>
              <ChevronLeft size={18} />
            </button>
          )
        }
        actions={
          <>
            {/* Mira M1: while the desk's load block shows with its own Try again, or says kwant is restarting (it tries again by
                itself), the header has no Refresh. When the block offers no way forward ("This one is gone.", "Already
                answered."), the header keeps Refresh so the page is never a dead end (devdesk-gone-keeps-refresh). */}
            {!(loadWords && (loadWords.retry || loadWords.kind === 'restarting') && tab !== 'worktrees' && tab !== 'building' && tab !== 'map') && (
              <button
                type="button"
                onClick={() => void (tab === 'worktrees' ? worktreeStore.load(spaceId) : tab === 'building' ? reloadBuilding() : tab === 'map' ? mapStore.load(spaceId, mapRepo) : deskStore.load(spaceId, repo))}
                disabled={tab === 'worktrees' ? wt.loading : tab === 'building' ? building.loading : tab === 'map' ? mapData.loading : desk.loading}
                aria-label="Refresh"
                data-dev-refresh
                className={`shrink-0 max-sm:w-11 max-sm:h-11 max-sm:!px-0 ${buttonClass({ variant: 'quiet', edge: true })}`}
              >
                <RefreshCw size={14} className={(tab === 'worktrees' ? wt.loading : tab === 'building' ? building.loading : tab === 'map' ? mapData.loading : desk.loading) ? 'animate-spin motion-reduce:animate-none' : ''} aria-hidden="true" />
                <span className="hidden sm:inline">Refresh</span>
              </button>
            )}
          </>
        }
      />
      <DevStatusLine
        spaceId={spaceId}
        state={dev}
        teams={teams}
        onConnect={connect}
        checked={desk.checkedAt != null ? checkedLabel(desk.checkedAt) : null}
        checkedAt={desk.checkedAt ?? null}
      />

      <div className="flex-1 overflow-y-auto overflow-x-hidden px-5 pb-5 pt-6 md:px-10 md:pb-6" aria-busy={desk.loading}>
        <div className={`${tab === 'map' ? 'max-w-[1392px]' : 'max-w-[760px]'} space-y-4`}>
          {intro && dev?.on && (
            <DevIntro cmd="kwant dev --on" repo={(dev.status ?? (dev.repo ? 'watching' : 'no_repo')) !== 'watching' ? null : dev.repos.length > 1 ? reposSummary(dev).replace(/^Watching /, '') : dev.repos[0]?.repo ?? dev.repo} onClose={() => setIntro(false)} />
          )}
          <div ref={tablistRef} role="tablist" aria-label="Dev desk" className="kw-dv-tabs">
            {tabs.map((t, i) => {
              const on = t.key === tab;
              return (
                <button
                  key={t.key}
                  ref={(el) => { tabRefs.current[i] = el; }}
                  type="button"
                  role="tab"
                  id={`${tabsId}-${t.key}`}
                  aria-selected={on}
                  aria-controls={`${tabsId}-panel`}
                  tabIndex={on ? 0 : -1}
                  onKeyDown={(e) => onTabKey(e, i)}
                  onClick={() => setTab(t.key)}
                  data-dev-tab={t.key}
                  data-preload={t.key === 'map' ? 'devMap' : undefined}
                  className={`kw-dv-tab ${focusRing}`}
                >
                  {t.label}
                  {t.key === 'map' && <NewTag id="dev-map" className="ml-1" />}
                  {t.count > 0 && (
                    <span className="kw-dv-tab-count" data-tone={t.tone}>
                      {t.count}
                      {t.key === 'building' ? (
                        <span className="sr-only">
                          {' '}
                          building{t.waiting ? `, ${t.waiting} ${t.waiting === 1 ? 'needs' : 'need'} you` : ''}
                        </span>
                      ) : (
                        t.tone === 'needs' && <span className="sr-only"> {t.count === 1 ? 'needs you' : 'need you'}</span>
                      )}
                    </span>
                  )}
                </button>
              );
            })}
          </div>

          {filters.length > 1 && tab !== 'worktrees' && tab !== 'building' && (
            <div role="group" aria-label={tab === 'map' ? 'Show the map of' : 'Show cards from'} className="kw-dv-filters" data-dev-repo-filters>
              {[...(tab === 'map' ? [] : [{ key: null as string | null, label: 'All', repo: 'All repos' }]), ...filters].map((f) => (
                <button
                  key={f.key ?? 'all'}
                  type="button"
                  aria-pressed={tab === 'map' ? mapRepo === f.key : repo === f.key}
                  title={f.key ? f.repo : undefined}
                  onClick={() => setRepoPick(f.key)}
                  data-dev-repo-filter={f.key ?? 'all'}
                  className={`kw-dv-filter ${focusRing}`}
                >
                  {f.label}
                </button>
              ))}
            </div>
          )}

          {/* errors-once IR-05: while the page is open this is the one place a load failure shows (the sidebar row goes
              quiet). Plain headline, raw text behind Show details, and its retry is never hidden by an action's failure. */}
          {(desk.error || actionError) && tab !== 'worktrees' && tab !== 'building' && tab !== 'map' && (
            <div className="space-y-2" data-dev-desk-problem>
              {desk.error && (
                <PlainMessage
                  error={loadWords ?? loadPlain(desk.error, desk.errorStatus, gaveUp)}
                  problem="devdesk-load"
                  retry={{ label: 'Try again', busy: desk.loading, busyLabel: 'Loading…', onClick: () => void deskStore.load(spaceId, repo) }}
                />
              )}
              {actionError && <PlainMessage error={plainError(actionError.err, { what: actionError.what })} problem="devdesk-action" />}
            </div>
          )}

          <div ref={panelRef} role="tabpanel" id={`${tabsId}-panel`} aria-labelledby={`${tabsId}-${tab}`} className="space-y-3">
            {tab === 'map' && mapOn ? (
              <Suspense fallback={<p role="status" className="text-ui text-zinc-400 py-6 text-center">Loading the map…</p>}>
              <MapPanel
                space={spaceId}
                repo={mapRepo}
                repoName={mapRepoName}
                hasRepo={mapHasRepo}
                data={mapData}
                bots={bots ?? []}
                phone={phone}
                now={now}
                onOpenWorktrees={worktreesOn ? () => setTab('worktrees') : undefined}
                team={mapTeam}
              />
              </Suspense>
            ) : tab === 'worktrees' && worktreesOn ? (
              <WorktreesPanel space={spaceId} data={wt} bots={bots ?? []} defaultBotId={defaultBotId} onOpenChat={onOpenChat} phone={phone} now={now} />
            ) : tab === 'building' && isBuildingOn ? (
              <BuildingPanel
                data={building}
                teams={codingTeams}
                frameworks={frameworks}
                phone={phone}
                repoName={dev?.repos.length === 1 ? dev.repos[0].repo : dev?.repo ?? null}
                now={now}
                onRetry={reloadBuilding}
                onOpenApproval={onOpenApproval}
              />
            ) : tab === 'tickets' && ticketsOn ? (
              <TicketsPanel space={spaceId} data={jira} names={ticketNames} />
            ) : tab === 'landed' && polling ? (
              <SkeletonCards />
            ) : first && desk.loading ? (
              // Flow copy §6 on the first visit; style-v2 §9 "Reading main" with 2 cards on later loads.
              firstVisit ? <SkeletonCards /> : <SkeletonCards line="Reading main" n={2} />
            ) : tab === 'landed' ? (
              <>
                {/* No repo or no connection: the empty below says why; a "nothing landed" rollup would contradict it.
                    First visit: there is no "last look" yet; the first-run block and the empty say it all.
                    A non-zero rollup only shows with the cards it counts. */}
                {showRollup && landed?.rollup && (
                  <Rollup
                    rollup={landed.rollup}
                    last_tag={landed.last_tag}
                    last_merge={lastMerge}
                    cards={landedCards}
                    branch={(repo ? dev?.repos.find((r) => r.key === repo)?.branch : null) || dev?.branch || dev?.repos[0]?.branch || 'main'}
                    onMarkSeen={markSeen}
                    onDraftNotes={draftNotes}
                    drafting={!!notes && notes.status === 'pending'}
                    marking={marking}
                  />
                )}
                {landedCards.length ? (
                  <LandedList cards={landedCards} reviews={reviews} now={now} onOpenReview={openReview} forge={dev?.forge ?? null} repoLabel={repoLabel} gitOnly={gitOnly} />
                ) : dev?.status === 'not_connected' ? (
                  <TermEmpty out="(needs a GitHub connection)" title="Connect GitHub to see what landed." line="The last 5 merges show up here right after.">
                    <button type="button" onClick={(e) => connect(e.currentTarget)} className={`mt-3 ${buttonClass({ variant: 'primary' })}`} data-dev-empty-connect>
                      Connect GitHub
                    </button>
                  </TermEmpty>
                ) : desk.error ? (
                  // desk-guest-home-and-landed-empty: while the load block above shows, it alone explains the pane;
                  // a no-repo or "nothing landed" empty under it would say a second, contradicting thing.
                  null
                ) : dev?.status === 'no_repo' ? (
                  <TermEmpty out="(no repo yet)" title="Cards show up once there’s a repo." line="The production floor already works." />
                ) : (
                  landed &&
                  !rollupSaysLanded &&
                  (firstVisit ? (
                    <TermEmpty out="(no merges yet)" title="No merges on main yet." line="They show up here as short cards in plain words." />
                  ) : (
                    <TermEmpty
                      cmd='git log main --since="your last look"'
                      out="(nothing new)"
                      title="Nothing new on main"
                      line="Merges show up here as short cards in plain words. kwant checks every 5 minutes."
                    />
                  ))
                )}
              </>
            ) : reviews.length ? (
              <>
                {freshLine && <FreshLine text={freshLine} />}
                {reviews.map((c) => <ReviewCard key={c.id} card={c} onFinding={onFinding} onPost={onPost} forge={dev?.forge ?? null} forgeLogin={dev?.forge_login ?? null} gitOnly={gitOnly(typeof c.repo === 'string' ? c.repo : null)} now={now} repoLabel={repoLabel} jiraOrigins={jiraOrigins} lineNotes={LINE_NOTES} onOpenChat={onOpenChat} recipients={RECIPIENTS} onOpenTask={onOpenTask} />)}
              </>
            ) : (
              desk.reviews && (
                <>
                  {freshLine && <FreshLine text={freshLine} />}
                  <TermEmpty
                    cmd="kwant reviews --open"
                    out="0 open changes"
                    title="No open changes to review"
                    line="When a bot opens a pull request, a second bot reads it and the card lands here."
                  >
                    <JiraHint space={spaceId} teams={teams} />
                  </TermEmpty>
                </>
              )
            )}
          </div>
        </div>
      </div>

      {notes && (
        <>
          <ReleaseNotesSheet
            card={notes}
            onSaveToNotion={onSaveToNotion}
            onClose={() => setNotes(null)}
            onDiscard={() => {
              setNotes(null);
              setNotesError(null);
            }}
          />
          {notesError && (
            <p role="alert" className="fixed left-1/2 -translate-x-1/2 bottom-6 z-[60] max-w-[90vw] rounded-lg border border-warn/30 bg-surface-overlay px-3 py-2 text-meta text-warn">
              {notesError}
            </p>
          )}
        </>
      )}
    </div>
  );
};

/** Still placeholders (no shimmer, style v2 §9) while the first poll reads the last 5 merges. */
const SkeletonCards: React.FC<{ line?: string; n?: number }> = ({ line = 'Reading the last 5 merges…', n = 3 }) => (
  <div data-dev-skeleton data-dev-loading>
    <p role="status" className="flex items-center gap-2 pb-1 font-mono text-meta text-zinc-300">
      <span className="dv-led" data-s="run" aria-hidden="true" />
      {line}
      <span className="kw-dv-intro-caret" aria-hidden="true" />
    </p>
    <div className="space-y-3" aria-hidden="true">
      {[0, 1, 2].slice(0, n).map((i) => (
        <div key={i} className="kw-dv-skel rounded-2xl border border-hairline px-4 py-3.5">
          <div className="flex items-center gap-2">
            <span className="kw-dv-skel-bar w-12 h-3" />
            <span className="kw-dv-skel-bar w-20 h-3" />
          </div>
          <span className="kw-dv-skel-bar block mt-3 h-3.5" style={{ width: `${78 - i * 12}%` }} />
          <span className="kw-dv-skel-bar block mt-2 h-3" style={{ width: `${56 - i * 8}%` }} />
        </div>
      ))}
    </div>
  </div>
);

/** 0.7.7: the Reviews tab's quiet caption: no link, no setting. Plain text, read in order by a screen reader. */
const FreshLine: React.FC<{ text: string }> = ({ text }) => (
  <p className="px-1 text-meta text-zinc-400" data-dev-fresh-line>
    {text}
  </p>
);

/** Flow copy §6: a first-visit empty state as a tiny terminal, `$ git log main -5` and its output. */
const TermEmpty: React.FC<{ cmd?: string; out: string; title: string; line: string; children?: React.ReactNode }> = ({ cmd = 'git log main -5', out, title, line, children }) => (
  <div className="rounded-2xl border border-dashed border-hairline-strong px-5 py-6" data-dev-empty data-dev-empty-term>
    <p className="font-mono text-meta text-zinc-500 break-words" aria-hidden="true">
      <span className="text-sky-300">$</span> {cmd}
      <br />
      {out}
      <span className="kw-dv-intro-caret" />
    </p>
    <p className="mt-3 text-ui font-medium text-zinc-200">{title}</p>
    <p className="mt-1 text-meta text-zinc-400">{line}</p>
    {children}
  </div>
);

// ---------------------------------------------------------------------------
// First run (flow copy §5): a terminal-style block above the cards on the first visit only. Got it hides
// it for good; it is the only control.

/** Shared with the explainer card (spec §4); re-exported for callers. */
export { DEV_FEATURES };

// cmd is the terminal line the intro types out (copy.md §5), not prose.
const DevIntro: React.FC<{ repo: string | null; onClose: () => void; cmd: string }> = ({ repo, onClose, cmd }) => (
  <section className="kw-dv-intro relative" aria-labelledby="dv-intro-h" data-dev-intro>
    <p className="font-mono text-meta leading-relaxed text-zinc-500" aria-hidden="true">
      <span className="text-sky-300">$</span> {cmd}
      <br />
      <span className="text-sky-300">HEAD → dev</span> · {repo ? `watching ${repo}` : 'guards up'}
      <span className="kw-dv-intro-caret" />
    </p>
    <h3 id="dv-intro-h" className="mt-2 text-ui font-semibold text-zinc-100">
      Here’s what Dev mode does
    </h3>
    <ol className="mt-2.5 flex flex-col gap-2">
      {DEV_FEATURES.map((f) => (
        <li key={f.key} className="flex items-baseline gap-2.5 text-meta" data-dev-feature={f.key}>
          <span className="font-mono text-meta font-semibold text-sky-300" aria-hidden="true">
            {f.n}
          </span>
          <span className="min-w-0 flex-1 text-zinc-400">
            <strong className="font-semibold text-zinc-100">{f.title}</strong> {f.line}
          </span>
        </li>
      ))}
    </ol>
    <button
      type="button"
      onClick={onClose}
      data-dev-intro-close
      className={`mt-2.5 -ml-1 ${buttonClass({ variant: 'quiet', size: 'sm' })}`}
    >
      Got it
    </button>
  </section>
);
