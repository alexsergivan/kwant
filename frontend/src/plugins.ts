// plugins-page: what the "Plugins & MCPs" page, its sidebar row, the phone's More row and the line in Settings all
// say about one space. One function (`pluginItems`) decides what counts, so the four places can't disagree.
// Counted: MCP servers, the apps signed in on Composio, and the mail and GitHub sources of Loose ends.
// Not counted: AI accounts, website logins, Telegram and bots' notes.
import { useEffect, useState, useSyncExternalStore } from 'react';
import { atClock, timeText } from './clock';
import { connectionsApi, isRawCommand, type CatalogEntry, type Connection, type ConnectionsList, type StoredConnections, type UsedBy } from './connections';
import { shownCount } from './sidebarCounts';

export const PLUGINS_NAME = 'Plugins & MCPs';

export type PluginState = 'on' | 'off' | 'need';
export type PluginKind = 'mcp' | 'app' | 'source' | 'composio';

export interface PluginItem {
  /** The connection id; `composio:<slug>` for an app. */
  id: string;
  kind: PluginKind;
  name: string;
  state: PluginState;
  used_by: UsedBy[];
  /** The row behind it: none for an app that comes through Composio. */
  conn: Connection | null;
  slug: string | null;
  production: boolean;
}

export interface PluginCounts {
  on: number;
  need: number;
  off: number;
}

type Listed = StoredConnections & Pick<Partial<ConnectionsList>, 'production'>;

export const composioOf = (list: Pick<ConnectionsList, 'catalog'>): CatalogEntry | null => list.catalog.find((c) => c.kind === 'composio' || c.id === 'composio') ?? null;

const stateOf = (status: string): PluginState => (status === 'off' ? 'off' : status === 'needs_sign_in' || status === 'error' ? 'need' : 'on');

/** Composio's own MCP row: it's the connector behind the apps, so it never shows as one more server. */
export function composioRow(list: StoredConnections): Connection | null {
  const id = composioOf(list)?.connection_id;
  return list.connections.find((c) => c.kind === 'mcp' && (id ? c.id === id : c.logins_stored === 'composio')) ?? null;
}

/** True when Composio itself is what's broken. A missing key or the offer to switch isn't. */
export function composioNeedsYou(list: StoredConnections): boolean {
  const entry = composioOf(list);
  if (!entry?.added || !entry.enabled) return false;
  const action = entry.problem?.action;
  if (entry.can_search && (action === 'replace_key' || action === 'try_again')) return true;
  return stateOf(composioRow(list)?.status ?? '') === 'need';
}

/** Everything the page lists, in order: servers and apps as they come, the ones that are off last. */
export function pluginItems(list: Listed): PluginItem[] {
  const entry = composioOf(list);
  const behind = composioRow(list);
  const marked = new Set(list.production ?? []);
  const of = (c: Connection, kind: PluginKind): PluginItem => ({ id: c.id, kind, name: c.name, state: stateOf(c.status), used_by: c.used_by, conn: c, slug: null, production: !!c.production });

  const servers = list.connections.filter((c) => c.kind === 'mcp' && c !== behind && c.logins_stored !== 'composio').map((c) => of(c, 'mcp'));
  const sources = list.connections.filter((c) => c.id.startsWith('source:')).map((c) => ({ ...of(c, 'source'), name: /loose ends/i.test(c.name) ? c.name : `${c.name} for Loose ends` }));

  const apps: PluginItem[] = [];
  if (entry?.added && entry.enabled) {
    const used_by = behind?.used_by ?? [];
    const itself = (state: PluginState): PluginItem => ({ id: entry.connection_id ?? 'composio', kind: 'composio', name: entry.name, state, used_by, conn: behind, slug: null, production: !!behind?.production });
    if (composioNeedsYou(list)) apps.push(itself('need'));
    else if (!entry.can_connect || entry.apps_known === false) apps.push(itself('on'));
    else
      for (const a of entry.apps_connected ?? []) {
        const id = `composio:${a.slug}`;
        apps.push({ id, kind: 'app', name: a.name, state: 'on', used_by, conn: null, slug: a.slug, production: marked.has(id) });
      }
  }
  const all = [...servers, ...apps, ...sources];
  return [...all.filter((i) => i.state !== 'off'), ...all.filter((i) => i.state === 'off')];
}

export function pluginCounts(items: Array<Pick<PluginItem, 'state'>>): PluginCounts {
  const n = (s: PluginState) => items.filter((i) => i.state === s).length;
  return { on: n('on'), need: n('need'), off: n('off') };
}

// ── The words ────────────────────────────────────────────────────────────────────────────────

const needs = (n: number) => `${n} ${n === 1 ? 'needs' : 'need'} you`;

/** The page's line under its title. Null counts: still loading, or the list couldn't be read. */
export function headerLine(space: string, counts: PluginCounts | null): string {
  const what = `What the bots in ${space} can use.`;
  if (!counts) return what;
  const parts = [counts.on ? `${counts.on} on` : '', counts.need ? needs(counts.need) : '', counts.off ? `${counts.off} off` : ''].filter(Boolean);
  return `${what} ${parts.length ? parts.join(', ') : 'Nothing connected yet'}.`;
}

/** What a row says about the count: "4 on", "1 needs you", or nothing (zero, loading, failed). */
export function countWords(counts: PluginCounts | null): { text: string; need: number | null; on: number | null } | null {
  const need = shownCount(counts?.need);
  if (need) return { text: needs(need), need, on: null };
  const on = shownCount(counts?.on);
  return on ? { text: `${on} on`, need: null, on } : null;
}

/** The sidebar row as a screen reader says it: "Plugins & MCPs, 4 on". */
export function rowLabel(counts: PluginCounts | null): string {
  const w = countWords(counts);
  return w ? `${PLUGINS_NAME}, ${w.text}` : PLUGINS_NAME;
}

/** Where its login is, and what it is: the second line of a row in Connected. */
export function aboutLine(item: Pick<PluginItem, 'kind' | 'conn'>, hosted: boolean): string {
  const here = hosted ? 'on kwant Cloud' : 'on this computer';
  const c = item.conn;
  if (item.kind === 'app') return 'App through Composio. Composio keeps its login.';
  if (item.kind === 'composio') return 'Apps through Composio. Composio keeps their logins.';
  if (item.kind === 'source') {
    const vault = c?.logins_stored === 'vault' ? ' Its login is in your vault.' : '';
    // A mailbox comes as "ana@example.com @ imap.example.com".
    const [who, host] = (c?.detail ?? '').split(' @ ');
    if (c?.kind === 'email') return `Reads your mail${host ? ` for ${who} at ${host}` : ''}.${vault}`;
    return `Reads your issues${c?.detail ? ` at ${c.detail}` : ''}.${vault}`;
  }
  if (!c || isRawCommand(c) || !c.detail) return `MCP server ${here}.`;
  return `MCP server at ${c.detail}. Its login is kept ${here}.`;
}

/** "Checked today at 9:12.", "Checked yesterday.", "Checked on Nov 10 at 9:12."; null when it never was. */
export function checkedText(at: string | null | undefined, now: number = Date.now(), locale?: string): string | null {
  if (!at) return null;
  const d = new Date(at);
  if (Number.isNaN(d.getTime())) return null;
  const day = (t: Date) => new Date(t.getFullYear(), t.getMonth(), t.getDate()).getTime();
  const today = new Date(now);
  if (day(d) === day(today)) return `Checked today at ${timeText(d, { locale })}.`;
  if (day(d) === day(new Date(today.getFullYear(), today.getMonth(), today.getDate() - 1))) return 'Checked yesterday.';
  return `Checked ${atClock(d, now, locale)}.`;
}

/** The sentence on a Needs you card. */
export function needText(item: PluginItem): string {
  const c = item.conn;
  if (c?.status === 'needs_sign_in') {
    const n = item.used_by.length;
    const out = `${item.name} signed kwant out.`;
    if (n === 0) return `${out} Sign in again to use it.`;
    return `${out} ${n === 1 ? '1 bot' : `${n} bots`} can’t use it until you sign in again.`;
  }
  return c?.status_detail?.trim() || 'The last check failed.';
}

// ── The shared list ──────────────────────────────────────────────────────────────────────────
// The sidebar asks for the stored list, which never calls Composio or an MCP server. The page reads the full one
// and shares it here, so the number beside the row is the number in its header.

interface Shared {
  space: string | null;
  list: Listed | null;
}

let shared: Shared = { space: null, list: null };
let seq = 0;
let held = 0;
const listeners = new Set<() => void>();
const put = (next: Shared) => {
  shared = next;
  listeners.forEach((l) => l());
};

export const pluginsStore = {
  get: (): Shared => shared,
  subscribe: (l: () => void) => {
    listeners.add(l);
    return () => {
      listeners.delete(l);
    };
  },
  /** The page's own fresh list. Anything still on its way for the row is older, so it's dropped. */
  publish: (space: string, list: Listed) => {
    seq += 1;
    put({ space, list });
  },
  /** While the page is open its list is the one to show; the row doesn't load its own. */
  hold: () => {
    held += 1;
    return () => {
      held -= 1;
    };
  },
  /** Reads the stored list for the row. A failure shows no number, and never asks the person for anything. */
  load: async (space: string, read: () => Promise<StoredConnections | null> = connectionsApi.listStored): Promise<void> => {
    if (held > 0 && shared.space === space && shared.list) return;
    const mine = ++seq;
    if (shared.space !== space) put({ space, list: null });
    const list = await read().catch(() => null);
    if (mine === seq) put({ space, list });
  },
  reset: () => {
    seq += 1;
    held = 0;
    put({ space: null, list: null });
  },
};

export const countsIn = (s: Shared, space: string): PluginCounts | null => (s.space === space && s.list ? pluginCounts(pluginItems(s.list)) : null);

/**
 * The counts for a space. Loads on a space switch, when `refresh` changes and when the window gets focus; no polling.
 * A space switch never shows the old space's number. Call it once (App) and hand the answer down.
 */
export function usePluginCounts(spaceId: string, refresh: unknown): PluginCounts | null {
  const s = useSyncExternalStore(pluginsStore.subscribe, pluginsStore.get, pluginsStore.get);
  const [focusTick, setFocusTick] = useState(0);
  useEffect(() => {
    const onFocus = () => setFocusTick((t) => t + 1);
    window.addEventListener('focus', onFocus);
    return () => window.removeEventListener('focus', onFocus);
  }, []);
  useEffect(() => {
    void pluginsStore.load(spaceId);
  }, [spaceId, refresh, focusTick]);
  return countsIn(s, spaceId);
}
