// #1812: Ctrl K jumps anywhere, not only to messages. Bots & teams, channels and pages are matched here, in the
// app, from the lists it already has (no server call); message, note and file results come after them.
import type { SpaceView } from './nav';
import { APP_SETTINGS_PAGE_LABELS, APP_SETTINGS_PAGES, SPACE_SETTINGS_TAB_LABELS, SPACE_SETTINGS_TABS } from './nav';

export interface JumpBot { id: string; name: string; title?: string }
export interface JumpTeam { id: string; name: string; description?: string }
export interface JumpChannel { id: string; name: string; archived_at?: string | null }
export interface JumpPage { id: string; label: string; view: SpaceView }

/** Pages every space has. Mission board is added only where it is on. */
export function jumpPages(opts: { missionBoard?: boolean } = {}): JumpPage[] {
  const pages: JumpPage[] = [
    { id: 'inbox', label: 'Needs you', view: { kind: 'inbox', tab: 'new' } },
    ...(opts.missionBoard ? [{ id: 'board', label: 'Mission board', view: { kind: 'board' } } as JumpPage] : []),
    { id: 'routines', label: 'Routines', view: { kind: 'routines' } },
    { id: 'pocket', label: 'Pocket apps', view: { kind: 'pocket' } },
    { id: 'plugins', label: 'Plugins & MCPs', view: { kind: 'plugins' } },
  ];
  for (const tab of SPACE_SETTINGS_TABS)
    pages.push({ id: `settings-${tab}`, label: `Settings › ${SPACE_SETTINGS_TAB_LABELS[tab]}`, view: { kind: 'settings', scope: 'space', tab } });
  for (const page of APP_SETTINGS_PAGES)
    pages.push({ id: `app-${page}`, label: `Settings › All spaces › ${APP_SETTINGS_PAGE_LABELS[page]}`, view: { kind: 'settings', scope: 'app', page } });
  return pages;
}

const norm = (s: string | undefined) => (s ?? '').toLocaleLowerCase().normalize('NFKD').replace(/\p{M}/gu, '');

/** 0 = the name starts with the term, 1 = a word in it does, 2 = it is anywhere in the name, 3 = in the other text; null = no match. */
export function matchRank(term: string, name: string, other = ''): number | null {
  const t = norm(term).trim();
  if (!t) return null;
  const n = norm(name);
  if (n.startsWith(t)) return 0;
  if (n.split(/[\s\-_·]+/).some((w) => w.startsWith(t))) return 1;
  if (n.includes(t)) return 2;
  if (norm(other).includes(t)) return 3;
  return null;
}

/** The items that match `term`, best first (then by name), at most `limit`. */
export function rankMatches<T>(term: string, items: T[], text: (x: T) => [string, string?], limit = 5): T[] {
  return items
    .map((x) => ({ x, r: matchRank(term, ...text(x)), n: text(x)[0] }))
    .filter((m): m is { x: T; r: number; n: string } => m.r !== null)
    .sort((a, b) => a.r - b.r || a.n.localeCompare(b.n))
    .slice(0, limit)
    .map((m) => m.x);
}

// Recent chats for the empty box: this tab's last opened bots, teams and channels, newest first.
export type RecentChat = { kind: 'bot' | 'team' | 'channel'; id: string };
const RECENT_MAX = 5;
let recent: RecentChat[] = [];
export function noteOpened(kind: RecentChat['kind'], id: string): void {
  recent = [{ kind, id }, ...recent.filter((r) => !(r.kind === kind && r.id === id))].slice(0, RECENT_MAX);
}
export const recentChats = (): RecentChat[] => recent;
