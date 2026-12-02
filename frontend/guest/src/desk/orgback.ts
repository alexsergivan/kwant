// santa-desk-come-back: the organizer link, kept on the organizer's own phone. A make desk forgets the chat (and the
// ready card in it) 1 day after the last message, but the Secret Santa lives on. When this phone shows the organizer
// step, the desk keeps `{code, organizer_url, delete_on}` in localStorage (the outbox's guarded store) until the Santa's
// delete day, so the desk's join screen can offer the way back. Nothing here is ever sent anywhere.
import type { Store } from './outbox';
import type { SantaCard } from './view';

export interface OrgBack {
  code: string;
  organizer_url: string;
  delete_on: string;
}

const KEY = 'kw-santa-org:';
const DAY = /^\d{4}-\d{2}-\d{2}$/;

/** The phone's own calendar day, "YYYY-MM-DD". */
const today = (now: number): string => {
  const d = new Date(now);
  return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, '0')}-${String(d.getDate()).padStart(2, '0')}`;
};

/** Only an organizer link as the card had it: https, or a `/p/` path on this host, with `#host=`. */
const orgUrl = (x: unknown): string | undefined => {
  if (typeof x !== 'string' || !x.includes('#host=')) return undefined;
  try {
    const rel = x.startsWith('/p/') && !x.startsWith('/p//');
    const u = new URL(x, rel ? globalThis.location?.origin : undefined);
    return (u.protocol === 'https:' || (rel && u.protocol === 'http:')) && !u.username && !u.password && u.pathname.startsWith('/p/') ? u.href : undefined;
  } catch {
    return undefined;
  }
};

/** Keeps the newest organizer card for this desk. A card without a delete day isn't kept: there'd be no end to it. */
export function keepOrg(store: Store | null | undefined, desk: string, c: SantaCard | undefined, now: number): void {
  if (!store || !c?.organizer_url || !c.delete_on || c.delete_on < today(now)) return;
  const v: OrgBack = { code: c.code, organizer_url: c.organizer_url, delete_on: c.delete_on };
  try {
    if (store.getItem(KEY + desk) !== JSON.stringify(v)) store.setItem(KEY + desk, JSON.stringify(v));
  } catch {
    /* private mode or full: nothing kept */
  }
}

/** This desk's kept organizer link while the Santa is still there (its delete day included); a past one is dropped. */
export function readOrg(store: Store | null | undefined, desk: string, now: number): OrgBack | null {
  let raw: string | null = null;
  try {
    raw = store?.getItem(KEY + desk) ?? null;
  } catch {
    return null;
  }
  if (!raw) return null;
  let o: Partial<OrgBack> | null = null;
  try {
    o = JSON.parse(raw) as Partial<OrgBack>;
  } catch {
    /* unreadable: dropped below */
  }
  const url = orgUrl(o?.organizer_url);
  const ok = o && typeof o.code === 'string' && url && typeof o.delete_on === 'string' && DAY.test(o.delete_on) && o.delete_on >= today(now);
  if (ok) return { code: o!.code!, organizer_url: url!, delete_on: o!.delete_on! };
  try {
    store?.removeItem?.(KEY + desk);
  } catch {
    /* nothing to do */
  }
  return null;
}
