// browser-outage-self-heals BR-03 (Iris, Dec 7; design autonomy/browser-outage-self-heals/design/design.md, "Iris: cards").
// A run or hand-off that stopped because the bot browser was down is never a Needs-you item while it is still down:
// no strip entry, no count, no Stuck chip. The bot's own row (and the routine's) says "Waiting for the browser" instead.
// Once the browser answers again, the item comes back as one "Stopped" ask with Run again (design 02). Kept apart by
// the server's cause mark only (Lin's browser-outage-cause slot, contract in brief.md), never by the item's words.
import type { AwayItem, AwayResponse, AwaySection } from './away';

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
