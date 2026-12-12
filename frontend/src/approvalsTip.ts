// Lighter approvals, part 4 (Oleks, 2026-12-05; plan: autonomy/lighter-approvals/plan.md). A space made
// before "Ask only when risky" became the default has no approvals choice saved and still asks before every
// step. Upgrading never loosens that on its own, so after the person allows 3 cards there in one day, the chat
// offers the switch once, with Not now. The count is kept on this device (allows are answered here); the
// "no choice made" fact comes from the server (`approvals_chosen: false`). An older server that doesn't send it
// never shows the tip.

export const TIP_KEY = 'kw.approvalsTip.v1';
/** Allows in one local day before the tip shows. */
export const TIP_ALLOWS = 3;

type Store = Pick<Storage, 'getItem' | 'setItem'>;
interface Row {
  day: string;
  allows: number;
  /** Answered (switched or Not now): never again in this space. */
  closed?: true;
}

const ls = (): Store | null => {
  try {
    return typeof localStorage === 'undefined' ? null : localStorage;
  } catch {
    return null;
  }
};

/** The person's local day, "2026-12-05". */
export function localDay(now: number): string {
  const d = new Date(now);
  const p = (n: number) => String(n).padStart(2, '0');
  return `${d.getFullYear()}-${p(d.getMonth() + 1)}-${p(d.getDate())}`;
}

function read(store: Store | null): Record<string, Row> | null {
  if (!store) return null;
  try {
    const raw = store.getItem(TIP_KEY);
    if (!raw) return {};
    const v = JSON.parse(raw);
    return v && typeof v === 'object' && !Array.isArray(v) ? (v as Record<string, Row>) : {};
  } catch (e) {
    // Unreadable JSON starts again; a store that refuses to be read is no store.
    return e instanceof SyntaxError ? {} : null;
  }
}

function write(store: Store | null, all: Record<string, Row>): boolean {
  try {
    store?.setItem(TIP_KEY, JSON.stringify(all));
    return !!store;
  } catch {
    return false;
  }
}

/** Counts one allowed card in this space today; returns today's count (0 when nothing can be kept). */
export function recordAllow(spaceId: string, now: number = Date.now(), store: Store | null = ls()): number {
  const all = read(store);
  if (!all) return 0;
  const day = localDay(now);
  const prev = all[spaceId];
  const row: Row = prev && prev.day === day ? { ...prev, allows: (Number(prev.allows) || 0) + 1 } : { day, allows: 1, ...(prev?.closed ? { closed: true } : {}) };
  all[spaceId] = row;
  return write(store, all) ? row.allows : 0;
}

/** True when this space should offer "Ask only when risky" now. */
export function tipDue(
  space: { id: string; approvals?: string; approvals_chosen?: boolean } | null | undefined,
  now: number = Date.now(),
  store: Store | null = ls(),
): boolean {
  if (!space || space.approvals !== 'ask' || space.approvals_chosen !== false) return false;
  const row = read(store)?.[space.id];
  return !!row && !row.closed && row.day === localDay(now) && row.allows >= TIP_ALLOWS;
}

/** Today's count in this space, for the tip's words. */
export function allowsToday(spaceId: string, now: number = Date.now(), store: Store | null = ls()): number {
  const row = read(store)?.[spaceId];
  return row && row.day === localDay(now) ? Number(row.allows) || 0 : 0;
}

/** Switched or Not now: the tip never shows again in this space. */
export function closeTip(spaceId: string, store: Store | null = ls()): void {
  const all = read(store);
  if (!all) return;
  all[spaceId] = { ...(all[spaceId] ?? { day: '', allows: 0 }), closed: true };
  write(store, all);
}
