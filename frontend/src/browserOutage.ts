// browser-outage-self-heals BR-01/BR-06 (Pixel, Dec 7 2026). Design: autonomy/browser-outage-self-heals/design/design.md.
// When kwant's own bot browser stops answering, kwant brings it back by itself, so the browser panel says so once,
// calmly (amber, role=status, no button), and never asks the person to fix kwant.
import { useEffect, useState } from 'react';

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
