// mac-link: a person's own Mac can share its MCP servers with this kwant (docs/device-link.md). This is what the app
// knows about those Macs, read from GET /api/device-link/devices: Plugins & MCPs lists them, Choose bots sets how bots
// may use one, and a waiting approval card says when its Mac is offline. The Mac app writes the names, so they are
// always shown as text, on one line.
import { useEffect, useMemo, useSyncExternalStore } from 'react';
import { personFetch, PERSON_SIGNED_IN_EVENT } from './auth';
import { dateText, timeText } from './clock';

/** What a share is doing now. `stopped`: turned off on the Mac. `offline`: the Mac isn't linked right now. */
export type ShareState = 'ready' | 'starting' | 'failed' | 'stopped' | 'offline';
/** `ask`: every use asks the person first. `bot`: each bot's own approval setting decides. */
export type ShareApproval = 'ask' | 'bot';

export interface MacShare {
  server_id: string;
  name: string;
  state: ShareState;
  approval: ShareApproval;
  tool_count: number | null;
}

export interface LinkedMac {
  id: string;
  /** The Mac's own name, "Oleks’s Mac"; empty when the server can't read it. */
  label: string;
  online: boolean;
  last_seen: string | null;
  shares: MacShare[];
}

// ── Reading ──────────────────────────────────────────────────────────────────────────────────

/** One line of text from outside: no line breaks, no invisible characters that turn the words around it. */
export const oneLine = (v: unknown): string =>
  typeof v === 'string'
    ? v
        .replace(/[\u200e\u200f\u202a-\u202e\u2066-\u2069]/g, '')
        .replace(/[\s\u0000-\u001f\u007f-\u009f]+/g, ' ')
        .trim()
    : '';

const STATES: readonly ShareState[] = ['ready', 'starting', 'failed', 'stopped', 'offline'];

export function parseMacs(raw: unknown): LinkedMac[] {
  if (!Array.isArray(raw)) return [];
  return raw.flatMap((d): LinkedMac[] => {
    if (!d || typeof d !== 'object' || typeof d.id !== 'string' || !d.id) return [];
    const shares = (Array.isArray(d.shares) ? d.shares : []).flatMap((s: Record<string, unknown> | null): MacShare[] => {
      if (!s || typeof s !== 'object' || typeof s.server_id !== 'string' || !s.server_id) return [];
      const state = STATES.includes(s.state as ShareState) ? (s.state as ShareState) : 'offline';
      return [
        {
          server_id: s.server_id,
          name: oneLine(s.name),
          state: s.shared === false ? 'stopped' : state,
          // Anything unknown reads as the careful one.
          approval: s.approval === 'bot' ? 'bot' : 'ask',
          tool_count: typeof s.tool_count === 'number' && s.tool_count > 0 ? s.tool_count : null,
        },
      ];
    });
    return [{ id: d.id, label: oneLine(d.label), online: d.online === true, last_seen: typeof d.last_seen === 'string' ? d.last_seen : null, shares }];
  });
}

/** Saves how bots may use one share. Asks the person to confirm it's them when the server wants that. */
export async function setShareApproval(serverId: string, approval: ShareApproval, send: (url: string, init?: RequestInit) => Promise<Response> = (u, i) => personFetch(u, i)): Promise<void> {
  const res = await send(`/api/device-link/shares/${encodeURIComponent(serverId)}`, {
    method: 'PUT',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ approval }),
  });
  if (res.ok) return;
  const err = await res.json().then((b) => (b as { error?: unknown } | null)?.error, () => null);
  throw new Error(typeof err === 'string' && err ? err : `Something went wrong (HTTP ${res.status}).`);
}

// ── The shared list ──────────────────────────────────────────────────────────────────────────

/**
 * Null: not read yet, or not this person's to see. Only the signed-in person gets the list, so anybody else who looks
 * at the space has no Mac section and no error. The request is quiet: it never opens "Confirm it's you" by itself.
 */
let macs: LinkedMac[] | null = null;
/** Every server a Mac shared since the app opened: none of them belongs in Connected, also while one is being removed. */
let everShared: ReadonlySet<string> = new Set();
let snapshot: { macs: LinkedMac[] | null; everShared: ReadonlySet<string> } = { macs, everShared };
let stale = true;
let seq = 0;
let reading: Promise<LinkedMac[] | null> | null = null;
const listeners = new Set<() => void>();

const put = (next: LinkedMac[] | null) => {
  macs = next;
  const ids = (next ?? []).flatMap((m) => m.shares.map((s) => s.server_id));
  if (ids.some((id) => !everShared.has(id))) everShared = new Set([...everShared, ...ids]);
  snapshot = { macs, everShared };
  listeners.forEach((l) => l());
};

const onSignedIn = () => void macsStore.refresh();

export const macsStore = {
  get: () => snapshot,
  subscribe: (l: () => void) => {
    if (!listeners.size && typeof window !== 'undefined') window.addEventListener(PERSON_SIGNED_IN_EVENT, onSignedIn);
    listeners.add(l);
    return () => {
      listeners.delete(l);
      if (listeners.size) return;
      // Nobody looks, so changes are no longer followed: the next one who does reads again.
      stale = true;
      if (typeof window !== 'undefined') window.removeEventListener(PERSON_SIGNED_IN_EVENT, onSignedIn);
    };
  },
  /** Reads the list again. The newest read wins; a server that didn't answer keeps the last list. */
  refresh: (): Promise<LinkedMac[] | null> => {
    const mine = ++seq;
    stale = false;
    const run = (async () => {
      try {
        const res = await fetch('/api/device-link/devices', { cache: 'no-store', kwntQuiet: true } as RequestInit);
        // 401 and 403: somebody else's Macs. 404: a kwant from before this.
        const next = res.ok ? parseMacs(await res.json()) : res.status < 500 ? null : macs;
        if (mine === seq) put(next);
      } catch {
        if (mine === seq) stale = true;
      } finally {
        if (mine === seq) reading = null;
      }
      return macs;
    })();
    reading = run;
    return run;
  },
  /** The list for somebody who starts looking: what is there when it is followed, else a read. */
  ensure: (): Promise<LinkedMac[] | null> => reading ?? (stale ? macsStore.refresh() : Promise.resolve(macs)),
  /** `device_link_changed`, or the live connection came back: read again if anything on screen shows a Mac. */
  changed: () => {
    if (listeners.size) void macsStore.refresh();
    else stale = true;
  },
  /** Tests. */
  reset: () => {
    seq += 1;
    reading = null;
    stale = true;
    everShared = new Set();
    put(null);
  },
};

/** The Macs, followed while the caller is on screen. `fixed`: a list from a test or a screenshot. */
export function useMacs(fixed?: LinkedMac[] | null): { macs: LinkedMac[] | null; everShared: ReadonlySet<string> } {
  const live = useSyncExternalStore(macsStore.subscribe, macsStore.get, macsStore.get);
  useEffect(() => {
    if (fixed === undefined) void macsStore.ensure();
  }, [fixed === undefined]); // eslint-disable-line react-hooks/exhaustive-deps
  return useMemo(() => (fixed === undefined ? live : { macs: fixed, everShared: new Set((fixed ?? []).flatMap((m) => m.shares.map((s) => s.server_id))) }), [fixed, live]);
}

/** The share behind a tool server, or null when no Mac runs it. */
export const shareOf = (list: LinkedMac[] | null, serverId: string): { mac: LinkedMac; share: MacShare } | null => {
  for (const mac of list ?? []) {
    const share = mac.shares.find((s) => s.server_id === serverId);
    if (share) return { mac, share };
  }
  return null;
};

/**
 * The Mac an approval card names is offline now. The card's own `online` is from when it was made, so the list decides.
 * By id; a card from before ids goes by its name, and only when one Mac has that name. Unknown: not offline.
 */
export function macIsOffline(list: LinkedMac[] | null, device: { id: string | null; label: string }): boolean {
  if (!list) return false;
  if (device.id) return list.find((m) => m.id === device.id)?.online === false;
  const named = list.filter((m) => m.label === device.label);
  return named.length === 1 && !named[0].online;
}

// ── The words ────────────────────────────────────────────────────────────────────────────────

/** A share's name as people read it: the Mac app sends "Roblox_Studio" for "Roblox Studio". */
export const readableName = (name: string): string => oneLine(name.replace(/_/g, ' ')) || 'MCP server';
/** Inside a sentence: "Roblox Studio on Oleks’s Mac", "… on your Mac". */
export const macName = (label: string): string => oneLine(label) || 'your Mac';
/** At the start of one: "Your Mac is offline." */
export const MacName = (label: string): string => oneLine(label) || 'Your Mac';

/** "Offline, last seen today at 9:40 PM", "… yesterday at 9:40 PM", "… on Dec 3 at 9:40 PM"; "Offline" when it never was. */
export function offlineText(lastSeen: string | null, now: number = Date.now(), locale?: string): string {
  const d = lastSeen ? new Date(lastSeen) : null;
  if (!d || Number.isNaN(d.getTime())) return 'Offline';
  const today = new Date(now);
  const daysAgo = (n: number) => new Date(today.getFullYear(), today.getMonth(), today.getDate() - n).toDateString() === d.toDateString();
  const day = daysAgo(0) ? 'today' : daysAgo(1) ? 'yesterday' : `on ${dateText(d, { locale, year: d.getFullYear() !== today.getFullYear() })}`;
  return `Offline, last seen ${day} at ${timeText(d, { locale })}`;
}

/** The second line of a share's row. */
export function shareText(share: Pick<MacShare, 'state' | 'approval' | 'tool_count'>): string {
  if (share.state === 'starting') return 'Starting on your Mac…';
  if (share.state === 'failed') return 'Didn’t start on your Mac. Open Share in kwant’s menu there to see why.';
  if (share.state === 'stopped') return 'Turned off on your Mac. Turn it on there to use it again.';
  const tools = share.tool_count ? `${share.tool_count} ${share.tool_count === 1 ? 'tool' : 'tools'}. ` : '';
  return tools + (share.approval === 'bot' ? 'Each bot’s own approval setting decides.' : 'Bots ask you first, unless you chose Always allow.');
}

// ── /?plugins=<server id> ────────────────────────────────────────────────────────────────────
// The Mac app's Choose bots opens this address. The page takes the server once it is on screen; one at a time, used once.

let wanted: string | null = null;
export const wantServerBots = (serverId: string): void => {
  wanted = serverId;
};
export const takeWantedServer = (): string | null => {
  const id = wanted;
  wanted = null;
  return id;
};
