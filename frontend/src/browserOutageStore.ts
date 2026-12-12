// BR-03: the list of bots and routines waiting for the browser (and, Mira D1, routines it stopped once it's back), set by App from each /api/away fetch and read by the
// sidebar and the Routines panel, so neither needs new props. Kept apart from browserOutage.ts so that stays pure.
import { useSyncExternalStore } from 'react';
import type { AwayItem } from './away';
import { browserWaits, type BrowserWaits } from './browserOutage';

const EMPTY: BrowserWaits = { bots: new Set(), routines: new Set(), stopped: new Set() };
let current: BrowserWaits = EMPTY;
const listeners = new Set<() => void>();

export function setBrowserWaits(items: readonly AwayItem[]): void {
  const next = items.length ? browserWaits(items) : EMPTY;
  const same = (a: ReadonlySet<string>, b: ReadonlySet<string>) => a.size === b.size && [...a].every((x) => b.has(x));
  if (same(next.bots, current.bots) && same(next.routines, current.routines) && same(next.stopped, current.stopped)) return;
  current = next;
  for (const l of listeners) l();
}

const subscribe = (l: () => void) => {
  listeners.add(l);
  return () => listeners.delete(l);
};

export const useBrowserWaits = (): BrowserWaits => useSyncExternalStore(subscribe, () => current, () => current);
