// search-finds-everything (#1812): Ctrl K also finds bots, teams, channels and pages. Everything here is matched on
// the client from lists the app already holds; no server call, no new numbers.
import { channelLabel } from './continuity';
import { teamOfChannel } from './teamChannel';
import {
  APP_SETTINGS_PAGES,
  APP_SETTINGS_PAGE_LABELS,
  SETTINGS_SCOPE_LABELS,
  SPACE_SETTINGS_TABS,
  SPACE_SETTINGS_TAB_LABELS,
  type SpaceView,
} from './nav';
import type { Channel, Kwant, Team } from './components/Sidebar';

/** A page search can open: its words on screen, where it sits, and the view that opens it. */
export interface SearchPage {
  id: string;
  label: string;
  /** "Settings › This space" for a Settings tab; absent for a page in the sidebar. */
  path?: string;
  view: SpaceView;
  /** Other words people type for it ("board", "tasks"). Matched, never shown. */
  words?: string[];
}

/** What a picked place opens. */
export type PlaceTarget =
  | { kind: 'bot'; kwant: Kwant }
  | { kind: 'team'; team: Team }
  | { kind: 'channel'; channel: Channel }
  | { kind: 'page'; page: SearchPage };

export type PlaceRow = PlaceTarget & { key: string };

export interface PlaceGroups {
  /** Bots & teams: teams before bots when they match as well. */
  bots: PlaceRow[];
  channels: PlaceRow[];
  pages: PlaceRow[];
}

/** Rows per group, so message results stay in view under them. */
export const PLACE_ROWS = 5;

/** Which sidebar pages are on in this space; Settings tabs are always there. */
export interface PageSwitches {
  missionBoard?: boolean;
  devDesk?: boolean;
  ideaJar?: boolean;
  pocketApps?: boolean;
  parallel?: boolean;
  plugins?: boolean;
  life?: boolean;
}

const SPACE = SETTINGS_SCOPE_LABELS.space;
const APP = SETTINGS_SCOPE_LABELS.app;

/** Every page search offers, in the order the sidebar shows them, then Settings. */
export function searchPages(on: PageSwitches): SearchPage[] {
  const pages: SearchPage[] = [
    { id: 'inbox', label: 'Inbox', view: { kind: 'inbox', tab: 'new' }, words: ['new', 'needs you'] },
    { id: 'loose', label: 'Loose ends', path: 'Inbox', view: { kind: 'inbox', tab: 'loose' } },
  ];
  if (on.missionBoard) pages.push({ id: 'board', label: 'Mission board', view: { kind: 'board' }, words: ['missions', 'tasks', 'kanban'] });
  if (on.devDesk) pages.push({ id: 'dev', label: 'Dev desk', view: { kind: 'dev' }, words: ['code', 'tickets', 'github'] });
  if (on.ideaJar) pages.push({ id: 'jar', label: 'Idea jar', view: { kind: 'jar' }, words: ['ideas'] });
  if (on.pocketApps) pages.push({ id: 'pocket', label: 'Pocket apps', view: { kind: 'pocket' }, words: ['apps'] });
  pages.push({ id: 'routines', label: 'Routines', view: { kind: 'settings', scope: 'space', tab: 'routines' }, words: ['schedule', 'automations'] });
  if (on.plugins) pages.push({ id: 'plugins', label: 'Plugins & MCPs', view: { kind: 'plugins' }, words: ['tools', 'connections', 'mcp'] });
  if (on.parallel) pages.push({ id: 'parallel', label: 'Parallel Universe', view: { kind: 'parallel' } });
  for (const tab of SPACE_SETTINGS_TABS) {
    // Routines is listed above under its own name; Life only where it's on.
    if (tab === 'routines' || (tab === 'life' && !on.life)) continue;
    pages.push({ id: `settings-${tab}`, label: SPACE_SETTINGS_TAB_LABELS[tab], path: `Settings › ${SPACE}`, view: { kind: 'settings', scope: 'space', tab } });
  }
  for (const page of APP_SETTINGS_PAGES) {
    pages.push({ id: `settings-app-${page}`, label: APP_SETTINGS_PAGE_LABELS[page], path: `Settings › ${APP}`, view: { kind: 'settings', scope: 'app', page } });
  }
  return pages;
}

/** 0: a name is the term, 1: it starts with it, 2: one of its words does, 3: it's inside; -1: no match. */
export function matchRank(term: string, ...texts: Array<string | undefined | null>): number {
  const t = term.trim().toLowerCase();
  if (!t) return -1;
  let best = -1;
  for (const raw of texts) {
    if (!raw) continue;
    const s = raw.toLowerCase();
    const r = s === t ? 0 : s.startsWith(t) ? 1 : new RegExp(`(^|[^\\p{L}\\p{N}])${escape(t)}`, 'u').test(s) ? 2 : s.includes(t) ? 3 : -1;
    if (r !== -1 && (best === -1 || r < best)) best = r;
  }
  return best;
}

const escape = (s: string) => s.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');

function ranked<T>(items: T[], rank: (x: T) => number): T[] {
  return items
    .map((x, i) => ({ x, i, r: rank(x) }))
    .filter((e) => e.r !== -1)
    .sort((a, b) => a.r - b.r || a.i - b.i)
    .map((e) => e.x);
}

export function matchPlaces(
  term: string,
  lists: { kwants: Kwant[]; teams?: Team[]; channels?: Channel[]; pages?: SearchPage[] },
  limit = PLACE_ROWS,
): PlaceGroups {
  // The sidebar writes a team as @name and a channel as #name, so either sign typed first is not part of the name.
  const t = term.trim().replace(/^[@#]/, '');
  if (!/[\p{L}\p{N}]/u.test(t)) return { bots: [], channels: [], pages: [] };
  const teams = ranked(lists.teams ?? [], (x) => matchRank(t, x.name));
  const bots = ranked(lists.kwants, (x) => {
    const r = matchRank(t, x.name);
    // Its role counts too, below any name match.
    const role = matchRank(t, x.title);
    return r !== -1 ? r : role !== -1 ? 4 : -1;
  });
  const teamRows: PlaceRow[] = teams.map((team) => ({ kind: 'team', key: `team-${team.id}`, team }));
  const botRows: PlaceRow[] = bots.map((kwant) => ({ kind: 'bot', key: `bot-${kwant.id}`, kwant }));
  // A whole name typed ("baker") wins over a longer one that starts with it ("bakery-crew"), bot or team.
  const byRank = (row: PlaceRow) =>
    row.kind === 'team' ? matchRank(t, row.team.name) : row.kind === 'bot' ? (matchRank(t, row.kwant.name) === -1 ? 4 : matchRank(t, row.kwant.name)) : 9;
  const both = [...teamRows, ...botRows].map((row, i) => ({ row, i, r: byRank(row) })).sort((a, b) => a.r - b.r || a.i - b.i);
  const channels = ranked(
    // A team's own chat is found under Bots & teams, not again under Channels. Which channel is a team's chat is
    // kwant's own rule (teamOfChannel), so a `team-lunch` no team owns is a channel here, as in the sidebar.
    (lists.channels ?? []).filter((c) => !teamOfChannel(lists.teams ?? [], c)),
    (c) => matchRank(t, c.name, channelLabel(c.name), c.description),
  );
  const pages = ranked(lists.pages ?? [], (p) => {
    const r = matchRank(t, p.label);
    if (r !== -1) return r;
    // Other words and where it sits count only from the start of a word ("ba" is not "kanban"), and every word
    // typed must be there: "settings usage" finds Settings › All spaces › Usage.
    const all = [p.path, p.label, ...(p.words ?? [])].filter(Boolean).join(' ');
    const typed = t.split(/\s+/).filter(Boolean);
    return typed.every((w) => { const x = matchRank(w, all); return x >= 0 && x <= 2; }) ? 4 : -1;
  });
  return {
    bots: both.slice(0, limit).map((e) => e.row),
    channels: channels.slice(0, limit).map((channel): PlaceRow => ({ kind: 'channel', key: `channel-${channel.id}`, channel })),
    pages: pages.slice(0, limit).map((page): PlaceRow => ({ kind: 'page', key: `page-${page.id}`, page })),
  };
}

/** A chat the person opened: shown, newest first, while the search box is empty. */
export interface RecentChat {
  kind: 'bot' | 'team' | 'channel';
  id: string;
}

const RECENT_MAX = 5;
const recentKey = (spaceId: string) => `kwant.search.recent.${spaceId}`;

export function readRecentChats(spaceId: string): RecentChat[] {
  try {
    const raw = JSON.parse(localStorage.getItem(recentKey(spaceId)) ?? '[]');
    if (!Array.isArray(raw)) return [];
    return raw
      .filter((r): r is RecentChat => !!r && typeof r.id === 'string' && (r.kind === 'bot' || r.kind === 'team' || r.kind === 'channel'))
      .slice(0, RECENT_MAX);
  } catch {
    return [];
  }
}

/** Puts a chat first in this space's recent list (on this device). Storage refusing is fine: no recent list. */
export function rememberChat(spaceId: string, chat: RecentChat): RecentChat[] {
  const next = [chat, ...readRecentChats(spaceId).filter((r) => !(r.kind === chat.kind && r.id === chat.id))].slice(0, RECENT_MAX);
  try {
    localStorage.setItem(recentKey(spaceId), JSON.stringify(next));
  } catch {
    /* private mode or full */
  }
  return next;
}

/**
 * The recent chats that still exist, as rows. A deleted bot or channel just drops out.
 * search-enter-skips-open-chat: `open` (the chat on screen now) is left out, so Ctrl K then Enter goes back to the
 * previous chat instead of re-opening this one.
 */
export function recentRows(
  recent: RecentChat[],
  lists: { kwants: Kwant[]; teams?: Team[]; channels?: Channel[] },
  open?: RecentChat | null,
): PlaceRow[] {
  const rows: PlaceRow[] = [];
  for (const r of recent) {
    if (open && r.kind === open.kind && r.id === open.id) continue;
    if (r.kind === 'bot') {
      const kwant = lists.kwants.find((k) => k.id === r.id);
      if (kwant) rows.push({ kind: 'bot', key: `recent-bot-${kwant.id}`, kwant });
    } else if (r.kind === 'team') {
      const team = (lists.teams ?? []).find((x) => x.id === r.id);
      if (team) rows.push({ kind: 'team', key: `recent-team-${team.id}`, team });
    } else {
      const channel = (lists.channels ?? []).find((c) => c.id === r.id);
      if (channel) rows.push({ kind: 'channel', key: `recent-channel-${channel.id}`, channel });
    }
  }
  return rows;
}

/**
 * The chat on screen now, as search's recent list names it: a team's own channel is the team. None while a page,
 * Settings or a conversation covers the chat, or the phone shows the list: then its recent row still takes you there.
 */
export function shownChat(view: {
  page: string;
  settingsOpen: boolean;
  threadOpen: boolean;
  phoneList: boolean;
  selectedId: string;
  isChannel: boolean;
  teamId: string | null;
}): RecentChat | null {
  if (view.page !== 'chat' || view.settingsOpen || view.threadOpen || view.phoneList || !view.selectedId) return null;
  if (view.teamId) return { kind: 'team', id: view.teamId };
  return { kind: view.isChannel ? 'channel' : 'bot', id: view.selectedId };
}

/** What search hands back: a place row, or a message hit. */
export type SearchPick<Hit> = { place: PlaceTarget } | { hit: Hit };

/**
 * #1812 F1: the one way a search pick opens. A chat or message picked while Settings is up closes Settings first,
 * or the chat changes underneath and stays hidden. A page opens its own view, which closes or replaces Settings.
 */
export function openSearchPick<Hit>(
  pick: SearchPick<Hit>,
  to: { settingsOpen: boolean; closeSettings: () => void; openPlace: (t: PlaceTarget) => void; jump: (hit: Hit) => void },
): void {
  const isPage = 'place' in pick && pick.place.kind === 'page';
  if (to.settingsOpen && !isPage) to.closeSettings();
  if ('place' in pick) to.openPlace(pick.place);
  else to.jump(pick.hit);
}
