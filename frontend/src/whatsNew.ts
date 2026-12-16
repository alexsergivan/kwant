// "New" stickers: shown for NEW_DAYS after the release that brought the thing, or until the person uses it,
// whichever comes first. The release date is the "date" of that version's bundled What's new entry
// (src/whatsnew/<version>.json); a version without one shows nothing. "Used" is stored per browser in
// localStorage; a missing or blocked storage just shows nothing.

import { whatsNewFor } from './whatsNewContent';
import { compareVersions } from './whatsNewSheet';

export const NEW_VERSION = '0.6.9';
export type NewId = 'mention' | 'home-team' | 'home-assistant' | 'frameworks' | 'pocket-apps' | 'new-pocket-app' | 'dev-map' | 'space-move';

/** How long a sticker lasts after its release date, by the device clock. */
export const NEW_DAYS = 14;

/** The release each sticker came in. A new id brings its own version, which needs a dated What's new entry. */
const NEW_SINCE: Record<NewId, string> = {
  mention: NEW_VERSION,
  'home-team': '0.9.21',
  'home-assistant': '0.9.21',
  frameworks: '0.10.3',
  'pocket-apps': '0.10.3',
  'new-pocket-app': '0.10.3',
  'dev-map': '0.10.9',
  'space-move': '0.12.0',
};

export const NEW_IDS = Object.keys(NEW_SINCE) as NewId[];
export const newSince = (id: NewId): string => NEW_SINCE[id];

export interface KeyValueStore {
  getItem(k: string): string | null;
  setItem(k: string, v: string): void;
}

export const newKey = (id: NewId, version = NEW_SINCE[id]) => `kwant:new:${version}:${id}`;

let clock: () => number = () => Date.now();
/** Tests pin "now" here; null puts the device clock back. */
export const setNewClock = (now: (() => number) | null) => {
  clock = now ?? (() => Date.now());
};

/** When the sticker retires (ms, local midnight NEW_DAYS after the release date), or null when the release has no dated entry. */
export function newUntil(id: NewId): number | null {
  const m = /^(\d{4})-(\d{2})-(\d{2})$/.exec(whatsNewFor(NEW_SINCE[id])?.date ?? '');
  if (!m) return null;
  const t = new Date(Number(m[1]), Number(m[2]) - 1, Number(m[3]) + NEW_DAYS).getTime();
  return Number.isNaN(t) ? null : t;
}

const defaultStore = (): KeyValueStore | null => {
  try {
    return typeof localStorage === 'undefined' ? null : localStorage;
  } catch {
    return null;
  }
};

const listeners = new Set<() => void>();

let installedAt: string | null = null;
/** The version this install first started at (the space's first_version). Null while unknown. */
export const setFirstVersion = (v: string | null) => {
  if (v === installedAt) return;
  installedAt = v;
  listeners.forEach((l) => l());
};

/** Still to be shown: within NEW_DAYS of its release, newer than the install and not used yet. With no usable storage it stays hidden rather than nagging every visit. */
export function isNewThing(id: NewId, store: KeyValueStore | null = defaultStore(), now: number = clock(), firstVersion: string | null = installedAt): boolean {
  // On a fresh install everything is new, so a feature that was already there when kwant was installed gets no sticker.
  if (firstVersion && compareVersions(NEW_SINCE[id], firstVersion) <= 0) return false;
  const until = newUntil(id);
  if (until === null || !(now < until)) return false;
  if (!store) return false;
  try {
    return store.getItem(newKey(id)) === null;
  } catch {
    return false;
  }
}

export const subscribeNew = (l: () => void) => {
  listeners.add(l);
  return () => void listeners.delete(l);
};

/** The person used it: hide its sticker everywhere, for good. */
export function markNewSeen(id: NewId, store: KeyValueStore | null = defaultStore()): void {
  if (!store) return;
  try {
    if (store.getItem(newKey(id)) !== null) return;
    store.setItem(newKey(id), '1');
  } catch {
    return;
  }
  listeners.forEach((l) => l());
}

// At most one sticker on screen: every mounted sticker that would show registers here, and only the
// newest one (by its release; NEW_IDS order breaks a tie) is drawn. The others wait their turn.
const mounted = new Map<NewId, number>();
const rank = (id: NewId) => [NEW_SINCE[id], NEW_IDS.indexOf(id)] as const;

/** A sticker that would show mounted (true) or went (false). */
export function holdNewSlot(id: NewId, on: boolean): void {
  const n = (mounted.get(id) ?? 0) + (on ? 1 : -1);
  if (n > 0) mounted.set(id, n);
  else mounted.delete(id);
  listeners.forEach((l) => l());
}

/** The one sticker allowed on screen now, or null. */
export function newSlotOwner(): NewId | null {
  let best: NewId | null = null;
  for (const id of mounted.keys()) {
    if (best === null) best = id;
    else {
      const [va, ia] = rank(id);
      const [vb, ib] = rank(best);
      const c = compareVersions(va, vb);
      if (c > 0 || (c === 0 && ia < ib)) best = id;
    }
  }
  return best;
}
