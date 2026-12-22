// finished-seen-survives-reload: when the person last opened each bot's chat, kept per space in this browser, so a
// Done item they already opened doesn't come back as unread after a reload. App.tsx's `openedAt` starts from
// loadOpenedAt and is saved with saveOpenedAt on change; chatsTab.ts's attentionRows reads it as before.
// No storage, a bad value or a full store all mean today's behaviour: an empty map, nothing thrown.

import type { KeyValueStore } from './whatsNew';

export const OPENED_AT_DAYS = 7;
const KEEP_MS = OPENED_AT_DAYS * 24 * 60 * 60 * 1000;

export const openedAtKey = (spaceId: string) => `kwant:opened-at:${spaceId}`;

const defaultStore = (): KeyValueStore | null => {
  try {
    return typeof localStorage === 'undefined' ? null : localStorage;
  } catch {
    return null;
  }
};

/** Only bot id -> time entries no older than OPENED_AT_DAYS; anything else is left out. */
function clean(raw: unknown, now: number): Record<string, number> {
  const out: Record<string, number> = {};
  if (!raw || typeof raw !== 'object' || Array.isArray(raw)) return out;
  for (const [id, t] of Object.entries(raw as Record<string, unknown>)) {
    if (!id || typeof t !== 'number' || !Number.isFinite(t) || t <= 0) continue;
    if (now - t > KEEP_MS) continue;
    out[id] = t;
  }
  return out;
}

function read(store: KeyValueStore, spaceId: string, now: number): Record<string, number> {
  try {
    const s = store.getItem(openedAtKey(spaceId));
    return s ? clean(JSON.parse(s), now) : {};
  } catch {
    return {};
  }
}

/** The saved map for this space, entries over OPENED_AT_DAYS old dropped; `{}` when there is none or it can't be read. */
export function loadOpenedAt(spaceId: string, store: KeyValueStore | null = defaultStore(), now: number = Date.now()): Record<string, number> {
  return store ? read(store, spaceId, now) : {};
}

/** Saves the map for this space. Each bot keeps the later of the saved and the given time, so another tab of the same
 * space never moves a time back; entries over OPENED_AT_DAYS old are dropped. Fails quietly. */
export function saveOpenedAt(spaceId: string, map: Record<string, number>, store: KeyValueStore | null = defaultStore(), now: number = Date.now()): void {
  if (!store) return;
  try {
    const merged = read(store, spaceId, now);
    for (const [id, t] of Object.entries(clean(map, now))) merged[id] = Math.max(merged[id] ?? 0, t);
    store.setItem(openedAtKey(spaceId), JSON.stringify(merged));
  } catch {
    // Storage full or blocked: the in-memory map still works for this visit.
  }
}
