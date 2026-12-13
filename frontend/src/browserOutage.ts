// browser-outage-self-heals BR-01/BR-06 (Pixel, Dec 7 2026). Design: autonomy/browser-outage-self-heals/design/design.md.
// When kwant's own bot browser stops answering, kwant brings it back by itself, so the browser panel says so once,
// calmly (amber, role=status, no button), and never asks the person to fix kwant.

// browser-outage-self-heals BR-03 (Iris, Dec 7; design autonomy/browser-outage-self-heals/design/design.md, "Iris: cards").
// A run or hand-off that stopped because the bot browser was down is never a Needs-you item while it is still down:
// no strip entry, no count, no Stuck chip. The bot's own row (and the routine's) says "Waiting for the browser" instead.
// Once the browser answers again, the item comes back as one "Stopped" ask with Run again (design 02). Kept apart by
// the server's cause mark only (Lin's browser-outage-cause slot, contract in brief.md), never by the item's words.
import { useEffect, useState } from 'react';
import type { AwayItem, AwayResponse, AwaySection } from './away';

/** The block shows only once the browser has been down this long (about 2 failed checks), so a quick reconnect never flickers. */
export const OUTAGE_SHOW_AFTER_MS = 10_000;
/** After this long the why says kwant keeps trying. Same tone: it never turns red. */
export const OUTAGE_LONG_AFTER_MS = 15 * 60_000;

/**
 * The server's words for "nothing answers at the browser's address" (VM mode), old and new. Busy, reconnecting,
 * held by the person and bot busy are other causes with their own paths, so they never match here.
 */
const UNREACHABLE: RegExp[] = [
  /browser service unavailable/i, // BROWSER_UNREACHABLE_VIEW (live view)
  /sandbox browser is unavailable/i, // unavailable_reason() (status and screenshot)
  /could not reach the sandbox browser/i, // the app's own fallback when the screenshot call throws
  /browser stopped answering/i, // Kit's new view text (BR-04)
  /kwant['’]s own browser is down/i, // BROWSER_DOWN_RETRY (bot text), if an older server or leftover path sends it
  /\bBROWSER_UNREACHABLE\b/, // a code, if the server sends one
];
const OTHER_CAUSE = /isn't responding|overloaded|reconnecting|another window|finishing a step|pages? (?:are|is) full/i;

/** Old canned advice, not a reason: it never goes into Show details (it says "Docker", "host", "Try Restart browser"). */
const CANNED =
  /browser service unavailable|sandbox browser is unavailable|could not reach the sandbox browser|stopped answering|starting it again by itself|kwant['’]s own browser is down/i;

export function isBrowserOutage(error: string | null | undefined, opts: { local?: boolean } = {}): boolean {
  if (!error || opts.local) return false;
  if (OTHER_CAUSE.test(error)) return false;
  return UNREACHABLE.some((re) => re.test(error));
}

export interface OutageCopy {
  head: string;
  why: string;
  details: string[];
}

/** Down since and restart count come from the server when it keeps them; without them details show only a real reason. */
export function outageCopy(
  bot: string | null | undefined,
  opts: { long?: boolean; raw?: string | null; downSince?: string | null; restarts?: number | null } = {},
): OutageCopy {
  const name = bot?.trim();
  const head = name ? `${name}’s browser stopped answering` : 'The team’s browser stopped answering';
  const why = opts.long ? 'kwant keeps trying. Browser steps wait until it answers.' : 'kwant is starting it again by itself. Nothing to do here.';
  const details: string[] = [];
  if (opts.downSince) details.push(`Down since ${opts.downSince}`);
  const raw = opts.raw?.trim();
  if (raw && !CANNED.test(raw)) details.push(raw);
  if (opts.restarts && opts.restarts > 0) details.push(`kwant restarted it ${opts.restarts} ${opts.restarts === 1 ? 'time' : 'times'}`);
  return { head, why, details };
}

/** Whether the block shows yet, and whether the browser has been down long enough for the longer why. */
export function outageStage(downForMs: number | null): { show: boolean; long: boolean } {
  if (downForMs == null) return { show: false, long: false };
  return { show: downForMs >= OUTAGE_SHOW_AFTER_MS, long: downForMs >= OUTAGE_LONG_AFTER_MS };
}

/**
 * A gap this short doesn't end the outage. Each reconnect opens the socket (which clears the error) before the server
 * says "unavailable" again and closes it, every 1–10 s; without this the 10 s count would restart on every retry.
 */
export const OUTAGE_GAP_MS = 15_000;

/**
 * Tracks one outage from when the panel first saw it. `back` (the browser answers) ends it at once: the block goes,
 * no toast. A short gap between retries doesn't. Ticks only to cross the 10 s and 15 min marks, not every second.
 */
export function useBrowserOutage(down: boolean, back: boolean, now: () => number = Date.now): { show: boolean; long: boolean; pending: boolean } {
  const [since, setSince] = useState<number | null>(null);
  const [, setTick] = useState(0);
  useEffect(() => {
    if (down) {
      setSince((s) => s ?? now());
      return;
    }
    if (back) {
      setSince(null);
      return;
    }
    const t = window.setTimeout(() => setSince(null), OUTAGE_GAP_MS);
    return () => window.clearTimeout(t);
  }, [down, back, now]);
  useEffect(() => {
    if (since == null) return;
    const left = [OUTAGE_SHOW_AFTER_MS, OUTAGE_LONG_AFTER_MS].map((at) => since + at - now()).filter((ms) => ms > 0);
    const timers = left.map((ms) => window.setTimeout(() => setTick((n) => n + 1), ms + 50));
    return () => timers.forEach((t) => window.clearTimeout(t));
  }, [since, now]);
  const stage = outageStage(since != null && !back ? now() - since : null);
  // `pending`: an outage is being counted but the block isn't due yet (the pane stays dark, nothing new)
  return { ...stage, pending: since != null && !back && !stage.show };
}


/** `BROWSER_DOWN_CAUSE` in src/sandbox/service.rs. */
export const BROWSER_DOWN_CAUSE = 'browser_down';

/** The status word on the bot's and the routine's own row while it waits (--kw-warn, not live). */
export const WAITING_FOR_BROWSER = 'Waiting for the browser';

/** The strip's hint once the browser is back and kwant didn't resume the run (Mira's copy, design 02). */
export const OUTAGE_STOPPED_HINT = 'It stopped while the browser was down. Run again starts the routine again now.';

type Marked = Pick<AwayItem, 'cause'> & { browser_down_since?: string | null };

/** Stopped by a browser outage (the server's mark), whether or not the browser is back yet. */
export const stoppedByOutage = (item: Marked): boolean => item.cause === BROWSER_DOWN_CAUSE;

/** Stopped by an outage that is still going on: the browser hasn't answered since. */
export const waitsForBrowser = (item: Marked): boolean =>
  stoppedByOutage(item) && typeof item.browser_down_since === 'string' && item.browser_down_since.trim() !== '';

const SECTIONS: AwaySection[] = ['waiting', 'failed', 'finished'];

/**
 * Takes the items still waiting for the browser out of every section (so the strip, the Inbox, the sidebar's
 * attention rows and the badges never show them) and lists them in `browser_waiting`. The unseen counts drop by the
 * ones the person hadn't seen; nothing else changes. An item without the mark passes through as today.
 */
export function withoutBrowserWaits(r: AwayResponse): AwayResponse {
  const held: AwayItem[] = [];
  const seenAt = Date.parse(r.last_seen ?? r.since ?? '') || 0;
  const unseen = (i: AwayItem) => (Date.parse(i.timestamp) || 0) > seenAt;
  let waitingOff = 0;
  let totalOff = 0;
  const out = { ...r } as AwayResponse;
  for (const key of SECTIONS) {
    const list = Array.isArray(r[key]) ? r[key] : [];
    const keep = list.filter((i) => {
      if (!waitsForBrowser(i)) return true;
      held.push(i);
      if (unseen(i)) {
        totalOff += 1;
        if (key === 'waiting') waitingOff += 1;
      }
      return false;
    });
    out[key] = keep;
  }
  if (!held.length) return { ...r, browser_waiting: [] };
  const u = r.unseen ?? { waiting: 0, finished: 0, failed: 0, total: 0 };
  const failedOff = held.filter((i) => r.failed?.includes(i) && unseen(i)).length;
  const finishedOff = held.filter((i) => r.finished?.includes(i) && unseen(i)).length;
  out.unseen = {
    waiting: Math.max(0, u.waiting - waitingOff),
    failed: Math.max(0, u.failed - failedOff),
    finished: Math.max(0, u.finished - finishedOff),
    total: Math.max(0, u.total - totalOff),
  };
  out.browser_waiting = held;
  return out;
}

export interface BrowserWaits {
  /** Bots with a run or hand-off waiting for the browser. */
  bots: ReadonlySet<string>;
  /** Routines whose run waits for the browser. */
  routines: ReadonlySet<string>;
  /**
   * Mira D1 (#1846): routines whose newest run the outage stopped and the browser is back. Their row says an amber
   * "Stopped", the strip's word for the same run, instead of the rose Failed badge. Cleared once the item goes (Done,
   * clear it) or a newer run of that routine is in the list.
   */
  stopped: ReadonlySet<string>;
}

export function browserWaits(items: readonly AwayItem[]): BrowserWaits {
  const bots = new Set<string>();
  const routines = new Set<string>();
  const newest = new Map<string, AwayItem>();
  const ts = (i: AwayItem) => Date.parse(i.timestamp) || 0;
  for (const i of items) {
    const rid = typeof i.routine_id === 'string' && i.routine_id ? i.routine_id : null;
    if (rid) {
      const had = newest.get(rid);
      if (!had || ts(i) > ts(had)) newest.set(rid, i);
    }
    if (!waitsForBrowser(i)) continue;
    if (i.kwant_id) bots.add(i.kwant_id);
    if (rid) routines.add(rid);
  }
  const stopped = new Set<string>();
  for (const [rid, i] of newest) if (stoppedByOutage(i) && !waitsForBrowser(i) && i.status !== 'ok') stopped.add(rid);
  return { bots, routines, stopped };
}

/**
 * Whether a `sandbox_status` event says the browser came back (or went down): its `down_since` changed for that
 * team. `last` keeps each team's previous value; an event without the field (older server) changes nothing.
 */
export function downSinceFlipped(last: Map<string, string | null>, team: string, data: unknown): boolean {
  if (!data || typeof data !== 'object' || !('down_since' in data)) return false;
  const raw = (data as { down_since?: unknown }).down_since;
  const now = typeof raw === 'string' && raw ? raw : null;
  const had = last.has(team) ? last.get(team)! : undefined;
  last.set(team, now);
  return had === undefined ? now !== null : (had === null) !== (now === null);
}
