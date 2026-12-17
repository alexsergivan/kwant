// "New" stickers: shown for NEW_DAYS after the release that brought the thing, or until the person uses it,
// whichever comes first. The release date is the "date" of that version's bundled What's new entry
// (src/whatsnew/<version>.json); a version without one shows nothing. "Used" is stored per browser in
// localStorage; a missing or blocked storage just shows nothing.
//
// What actually draws (#1802, `showsNew`): only a sticker on a navigation item, only for a release newer than
// the one this install started at (the server's first_version), and only one at a time, the newest that is due.

import { whatsNewFor } from './whatsNewContent';
import { compareVersions } from './whatsNewSheet';

export type NewId = 'home-team' | 'home-assistant' | 'frameworks' | 'pocket-apps' | 'new-pocket-app' | 'dev-map' | 'space-move';

/** How long a sticker lasts after its release date, by the device clock. */
export const NEW_DAYS = 14;

/** The release each sticker came in. A new id brings its own version, which needs a dated What's new entry. */
const NEW_SINCE: Record<NewId, string> = {
  'home-team': '0.9.21',
  'home-assistant': '0.9.21',
  frameworks: '0.10.3',
  'pocket-apps': '0.10.3',
  'new-pocket-app': '0.10.3',
  'dev-map': '0.10.9',
  'space-move': '0.12.0',
};

export const NEW_IDS = Object.keys(NEW_SINCE) as NewId[];


/** Stickers that sit on a navigation item: the sidebar's Pocket apps row and the Dev desk's Map tab. Only these
 * ever draw. A "New" anywhere else (a menu row, a settings heading, a template card, a list row) doesn't point
 * at a place to go, and next to the rest it made a pile (#1802). Its id stays so "used" still clears for good. */
export const NEW_ON_NAV: ReadonlySet<NewId> = new Set<NewId>(['pocket-apps', 'dev-map']);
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

/** Still to be shown: within NEW_DAYS of its release and not used yet. With no usable storage it stays hidden rather than nagging every visit. */
export function isNewThing(id: NewId, store: KeyValueStore | null = defaultStore(), now: number = clock()): boolean {
  const until = newUntil(id);
  if (until === null || !(now < until)) return false;
  if (!store) return false;
  try {
    return store.getItem(newKey(id)) === null;
  } catch {
    return false;
  }
}

const listeners = new Set<() => void>();
const notify = () => listeners.forEach((l) => l());

/** The version this install first started at (the space's first_version). `undefined`: nobody said (tests,
 * a component rendered on its own), so the dates alone decide. `null`: the app is still loading it, so nothing
 * draws yet; a fresh install never flashes a sticker before it knows it's fresh. */
let installedAt: string | null | undefined;
export const setFirstVersion = (v: string | null | undefined) => {
  if (v === installedAt) return;
  installedAt = v;
  notify();
};

/** Came after this install started: a fresh install starts at the current version, so nothing it shipped with is "New".
 * An upgrade that never recorded its start reads "0.0.0" (older than everything). */
export function afterInstall(id: NewId, firstVersion: string | null | undefined = installedAt): boolean {
  if (firstVersion === undefined) return true;
  if (firstVersion === null) return false;
  return compareVersions(NEW_SINCE[id], firstVersion) > 0;
}

const due = (id: NewId, store: KeyValueStore | null, now: number, firstVersion: string | null | undefined) =>
  NEW_ON_NAV.has(id) && afterInstall(id, firstVersion) && isNewThing(id, store, now);

/** The one sticker allowed to draw: the newest due one (by release; NEW_IDS order breaks a tie), or null. */
export function newOwner(store: KeyValueStore | null = defaultStore(), now: number = clock(), firstVersion: string | null | undefined = installedAt): NewId | null {
  let best: NewId | null = null;
  for (const id of NEW_IDS) {
    if (!due(id, store, now, firstVersion)) continue;
    if (best === null || compareVersions(NEW_SINCE[id], NEW_SINCE[best]) > 0) best = id;
  }
  return best;
}

/** Draws now: due by its own rules and the one sticker on screen. If the newest due one isn't mounted, nothing draws. */
export function showsNew(id: NewId, store: KeyValueStore | null = defaultStore(), now: number = clock(), firstVersion: string | null | undefined = installedAt): boolean {
  return newOwner(store, now, firstVersion) === id;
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
  notify();
}
