/**
 * #1815 offline-and-timer: whether the live connection to kwant (the event stream) is up, as the person sees it.
 *
 * - `online`: nothing shows.
 * - `offline`: the stream has failed for `graceMs` (about 3 s) without coming back: one quiet "Offline ·
 *   reconnecting…" bar. The browser keeps reconnecting by itself, so there is nothing for the person to do.
 * - `back`: the stream opened again after the bar showed: "Back online" for `backMs`, then `online`.
 *
 * A blip shorter than the grace never shows anything, and repeated errors while offline never start the clock
 * again, so the bar shows once per outage.
 */
export type ConnectionState = 'online' | 'offline' | 'back';

export const OFFLINE_GRACE_MS = 3000;
export const BACK_ONLINE_MS = 2500;

export interface ConnectionWatch {
  /** The stream reported an error (EventSource onerror). */
  error(): void;
  /** The stream is open (EventSource onopen). */
  open(): void;
  /** Stops the timers; nothing is reported after this. */
  dispose(): void;
}

interface Timers {
  set: (fn: () => void, ms: number) => unknown;
  clear: (id: unknown) => void;
}

const browserTimers: Timers = {
  set: (fn, ms) => setTimeout(fn, ms),
  clear: (id) => clearTimeout(id as ReturnType<typeof setTimeout>),
};

export function watchConnection(
  onChange: (state: ConnectionState) => void,
  { graceMs = OFFLINE_GRACE_MS, backMs = BACK_ONLINE_MS, timers = browserTimers }: { graceMs?: number; backMs?: number; timers?: Timers } = {},
): ConnectionWatch {
  let state: ConnectionState = 'online';
  let grace: unknown = null;
  let back: unknown = null;
  let done = false;
  const go = (next: ConnectionState) => {
    if (done || next === state) return;
    state = next;
    onChange(next);
  };
  const stop = (id: unknown) => {
    if (id !== null) timers.clear(id);
    return null;
  };
  return {
    error() {
      if (done) return;
      back = stop(back);
      if (state === 'back') go('online');
      if (state === 'offline' || grace !== null) return;
      grace = timers.set(() => {
        grace = null;
        go('offline');
      }, graceMs);
    },
    open() {
      if (done) return;
      grace = stop(grace);
      if (state !== 'offline') return;
      go('back');
      back = timers.set(() => {
        back = null;
        go('online');
      }, backMs);
    },
    dispose() {
      done = true;
      grace = stop(grace);
      back = stop(back);
    },
  };
}

/** The running turn's start in the open chat, from the server: the turn the live steps belong to, else its earliest. */
export function openTurnSince(
  turns: Readonly<Record<string, { turn_id: string; context_id: string; state: string; since?: string }>>,
  ctx: string | null | undefined,
  liveTurnId?: string | null,
): string | null {
  if (!ctx) return null;
  const mine = liveTurnId ? turns[liveTurnId] : undefined;
  if (mine && mine.context_id === ctx && mine.state === 'running' && mine.since) return mine.since;
  let first: string | null = null;
  for (const t of Object.values(turns)) {
    if (t.context_id !== ctx || t.state !== 'running' || !t.since) continue;
    if (first === null || t.since < first) first = t.since;
  }
  return first;
}
