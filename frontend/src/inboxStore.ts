// 0.9.0 V1: the Inbox store. One module-level store for Inbox › New: the last GET /api/inbox answer,
// the selected item, where the person came from (the back crumb), the status notice, and the Approve all
// run. The run lives here, not in a component, so it keeps going when the person leaves the page.
//
// Nothing here decides what is safe to approve: `one_tap`, `batchable` and `batch` come from the server.
// The client only ever calls verify with the verdict id the server sent.

import { useSyncExternalStore } from 'react';
import { AwayItem, AwayResponse, AwaySection, awayApi, sortAwaySection } from './away';
import { HeldStatus, InboxError, InboxGroup, InboxItem, InboxResponse, ReviewItem, cmpSortKey, filesText, inboxApi, isBeingChecked, isRechecking, isReview, opensInPane } from './api/inbox';
import { olderCount } from './doneAway';

export type Crumb = 'board' | 'dev' | null;

export type BatchRowStatus = 'waiting' | 'approving' | 'approved' | 'came_back' | 'error' | 'stopped';

export interface BatchRow {
  id: string;
  task_id: string;
  title: string;
  kwant_id: string;
  kwant_name: string;
  status: BatchRowStatus;
  /** "README.md changed after its check" (came back). */
  note?: string;
  /** IN-08: an error row's raw server text, for the summary's Show details only (the row shows a chip). */
  raw?: string;
}

export interface BatchRun {
  rows: BatchRow[];
  /** Index being approved; -1 when finished. */
  current: number;
  running: boolean;
  stopRequested: boolean;
  /** Set when a sign-in or network error stopped the run. */
  halted: string | null;
}

export interface InboxNotice {
  text: string;
  tone: 'ok' | 'info' | 'error';
}

export interface InboxState {
  data: InboxResponse | null;
  loading: boolean;
  error: string | null;
  /** The item (or 'batch') open in the pane. */
  selectedId: string | null;
  crumb: Crumb;
  notice: InboxNotice | null;
  /** Item id with an inline Approve or Check again in flight. */
  busy: string | null;
  batch: BatchRun | null;
  /** True when /api/inbox isn't there and the list was built from /api/away. */
  fromAway: boolean;
  /** Window start kept from the first load, so refreshes keep the same list. */
  since: string | null;
  /**
   * An item asked for (`?item=`, or Review in Inbox) that isn't open yet. Nothing else opens by itself while it is
   * set: it goes when the item is found, when the person picks something, or when they leave the page.
   */
  pendingKey: string | null;
  /** Where the search for `pendingKey` stands, once there is a list to look in. */
  lookup: Lookup | null;
  /** The page chose what is open (the first item, or the next one after an approve), not the person. */
  byRule: boolean;
  /** needs-you-one-count R3: the Older results row, expanded in place. */
  older: OlderState;
}

/** An item that was asked for: being looked for, not in the Inbox, only a row of the list that doesn't open in the
 *  pane (a failed hand-off), or the lists couldn't be read. */
export type Lookup = 'looking' | 'missing' | 'row' | 'failed';

/** R3: review items over 14 days old, fetched once per page load by `?older=1` when the row first opens. */
export interface OlderState {
  open: boolean;
  /** null until the first fetch lands. */
  items: InboxItem[] | null;
  loading: boolean;
  error: string | null;
  /** How many rows are listed (25 at a time). */
  shown: number;
}

export const OLDER_STEP = 25;
const olderInitial = (): OlderState => ({ open: false, items: null, loading: false, error: null, shown: OLDER_STEP });

const initial = (): InboxState => ({
  data: null,
  loading: false,
  error: null,
  selectedId: null,
  crumb: null,
  notice: null,
  busy: null,
  batch: null,
  fromAway: false,
  since: null,
  pendingKey: null,
  lookup: null,
  byRule: false,
  older: olderInitial(),
});

let state: InboxState = initial();
const listeners = new Set<() => void>();

function set(patch: Partial<InboxState> | ((s: InboxState) => Partial<InboxState>)) {
  const p = typeof patch === 'function' ? patch(state) : patch;
  state = { ...state, ...p };
  listeners.forEach((l) => l());
}

export const inboxStore = {
  get: () => state,
  subscribe(l: () => void) {
    listeners.add(l);
    return () => listeners.delete(l);
  },
  /** Merges a change into the state (the page's own question and approval actions use it). */
  patch(p: Partial<InboxState>) {
    set(p);
  },
  /** Tests and screenshots only. */
  reset(over: Partial<InboxState> = {}) {
    opened = confirming = null;
    state = { ...initial(), ...over };
    listeners.forEach((l) => l());
  },
};

export function useInbox(): InboxState {
  return useSyncExternalStore(inboxStore.subscribe, inboxStore.get, inboxStore.get);
}

// ---- Loading ----

const AWAY_GROUP: Record<AwaySection, InboxGroup> = { waiting: 'waiting_on_you', failed: 'failed_or_stuck', finished: 'finished' };
const GROUP_RANK: Record<InboxGroup, number> = { waiting_on_you: 1, failed_or_stuck: 2, to_review: 3, finished: 4 };

/** Older servers have no /api/inbox: the same three sections from /api/away, in today's order. */
export function inboxFromAway(a: AwayResponse): InboxResponse {
  const items: InboxItem[] = [];
  for (const sec of ['waiting', 'failed', 'finished'] as AwaySection[]) {
    sortAwaySection(sec, a[sec], a.last_seen).forEach((i: AwayItem, n) => {
      const group = AWAY_GROUP[sec];
      items.push({ ...i, group, sort_key: [GROUP_RANK[group], 0, n, i.kwant_name, i.id] });
    });
  }
  return {
    now: a.now,
    since: a.since,
    last_seen: a.last_seen,
    counts: { waiting_on_you: a.waiting.length, failed_or_stuck: a.failed.length, to_review: 0, finished: a.finished.length },
    items,
    batch: null,
  };
}

let loadSeq = 0;
/** The load the list on screen came from, and the last one that failed. */
let dataSeq = 0;
let failedSeq = 0;
/** Overridable for screenshots and tests. */
export const inboxSource: { get: (since?: string) => Promise<InboxResponse | { away: AwayResponse }> } = {
  async get(since) {
    try {
      return await inboxApi.get(since);
    } catch (e) {
      if (e instanceof InboxError && e.status === 404) return { away: await awayApi.get(since) };
      throw e;
    }
  },
};

/** Loads (or refreshes) the list. Keeps the last good list on screen when it fails. */
export async function loadInbox(): Promise<InboxResponse | null> {
  const seq = ++loadSeq;
  set({ loading: true });
  try {
    const got = await inboxSource.get(state.since ?? undefined);
    if (seq !== loadSeq) return state.data;
    const fromAway = 'away' in got;
    const data = fromAway ? inboxFromAway(got.away) : (got as InboxResponse);
    dataSeq = seq;
    set((s) => {
      const next = withLocal(data, s, seq);
      return { data: next, loading: false, error: null, fromAway, since: s.since ?? data.since, ...stillThere(next, seq) };
    });
    return state.data;
  } catch (e) {
    if (seq !== loadSeq) return state.data;
    failedSeq = seq;
    set({ loading: false, error: e instanceof Error ? e.message : 'Something went wrong.' });
    return null;
  }
}

/**
 * Refresh: closes the Older row and re-reads the list (and its count); the Older list loads again on open. With one of
 * its results open in the pane it is re-read now, so that result stays open. An item not found is looked for again.
 */
export function refreshInbox(): Promise<InboxResponse | null> {
  olderSeq++;
  if (state.older.items?.some((i) => i.id === state.selectedId)) {
    set((s) => ({ older: { ...olderInitial(), items: s.older.items } }));
    void loadOlder();
  } else set({ older: olderInitial() });
  askedNow();
  return loadInbox();
}

// ---- R3: Older results ----

let olderSeq = 0;
let olderDataSeq = 0;
let olderFailedSeq = 0;
/** Overridable for screenshots and tests. */
export const olderSource: { get: () => Promise<InboxResponse> } = { get: () => inboxApi.older() };

/** Loads the Older list (newest first). Keeps the row open; an error shows Try again. */
export async function loadOlder(): Promise<void> {
  const seq = ++olderSeq;
  set((s) => ({ older: { ...s.older, loading: true, error: null } }));
  try {
    const got = await olderSource.get();
    if (seq !== olderSeq) return;
    // `?older=1` lists everything plus the older reviews, each with `older: true`; without that flag, the
    // reviews the default list doesn't already have.
    const all = Array.isArray(got?.items) ? got.items.filter((i) => i && i.group === 'to_review') : [];
    const flagged = all.some((i) => typeof i.older === 'boolean');
    const listed = new Set((state.data?.items ?? []).map((i) => i.id));
    const items = all.filter((i) => (flagged ? i.older === true : !listed.has(i.id)));
    items.sort((a, b) => Date.parse(b.timestamp) - Date.parse(a.timestamp));
    olderDataSeq = seq;
    set((s) => ({ older: { ...s.older, items, loading: false, error: null } }));
  } catch (e) {
    if (seq !== olderSeq) return;
    olderFailedSeq = seq;
    set((s) => ({ older: { ...s.older, loading: false, error: e instanceof Error ? e.message : 'Something went wrong.' } }));
  }
}

/** Opens or closes the Older row; the first open fetches the list. */
export function toggleOlder(): void {
  const o = state.older;
  if (o.open) {
    set({ older: { ...o, open: false } });
    return;
  }
  set({ older: { ...o, open: true } });
  if (o.items === null && !o.loading) void loadOlder();
}

/** Show 25 more. */
export function showMoreOlder(): void {
  set((s) => ({ older: { ...s.older, shown: s.older.shown + OLDER_STEP } }));
}

/**
 * Items whose approve was refused because files changed after the check, kept as the client saw them until the
 * server says more: it moved the item itself, sent a new verdict, or says it is checking again (part A).
 */
const cameBack = new Map<string, InboxItem>();
const original = new Map<string, InboxItem>();
/** The newest load number when each local copy was made: a load started after it saw the server's answer. */
const cameBackSeq = new Map<string, number>();

/** True when the server's copy has moved on from the refused approve, so the local one goes. */
function serverMovedOn(local: InboxItem, server: InboxItem, fresh = false): boolean {
  if (server.group === 'failed_or_stuck') return true;
  if (!isReview(local) || !isReview(server)) return true;
  if (server.verdict.id !== local.verdict.id) return true;
  // "Checking again": the local copy keeps the changed files while the server still says `rechecking`. Every way a
  // re-check ends clears that flag, including a failed fresh snapshot that keeps the old verdict id, so a load
  // started after the 409 without it ends the overlay (approve-clears-itself part A).
  if (local.stale?.rechecking) return fresh && server.rechecking !== true;
  return !!server.stale || server.rechecking === true;
}

function withLocal(data: InboxResponse, s: InboxState, seq = 0): InboxResponse {
  let items = data.items;
  for (const [id, item] of cameBack) {
    // A batch item may be only in batch_items; one the server no longer lists at all keeps its local row (as before).
    const server = items.find((i) => i.id === id) ?? data.batch_items?.find((i) => i.id === id);
    if (server && serverMovedOn(item, server, seq > (cameBackSeq.get(id) ?? Infinity))) {
      cameBack.delete(id);
      original.delete(id);
      cameBackSeq.delete(id);
      continue;
    }
    items = [...items.filter((i) => i.id !== id), item];
  }
  // While a run is going, its items stay out of the queue rows (the card shows them).
  const running = s.batch?.running ? new Set(s.batch.rows.map((r) => r.id)) : null;
  const batchIds = data.batch?.ids ?? [];
  if (running) items = items.filter((i) => !running.has(i.id) || i.group === 'failed_or_stuck');
  return { ...data, items: [...items].sort(cmpSortKey), batch: data.batch && batchIds.length ? data.batch : running ? s.data?.batch ?? null : data.batch };
}

// ---- Selection and crumb ----

/** Opens `id`. `byRule`: the page chose it (the first item, or the next one), not the person. Ends any search. */
export function select(id: string | null, byRule = false) {
  opened = confirming = null;
  set({ selectedId: id, pendingKey: null, lookup: null, byRule });
}

/** The newest loads when the item was asked for: only an answer to a later one can say it isn't there. */
let askedAt = 0;
let olderAskedAt = 0;
function askedNow() {
  askedAt = loadSeq;
  olderAskedAt = olderSeq;
}

/** An item opened from the list as it was: the page's own load may say it is gone. `confirming` waits for that load. */
let opened: { id: string; key: string } | null = null;
let confirming: { id: string; key: string; after: number } | null = null;

/** Asks for an item the list doesn't have (yet). Nothing is open until it is found. */
export function askFor(key: string, byRule = false) {
  askedNow();
  // The Older row stays closed until the item is found there: the pane says how the search goes, once.
  set((s) => ({ pendingKey: key, lookup: null, selectedId: null, byRule, older: { ...s.older, open: false } }));
}

/**
 * Opens an item by its id or task id, from a deep link or another page. It is selected as soon as the
 * list has it; `crumb` says which page the back crumb returns to.
 */
export function openItem(key: string, crumb: Crumb = null) {
  const found = itemToOpen(state.data, key);
  if (found) {
    select(found.id);
    opened = { id: found.id, key };
  } else askFor(key);
  set({ crumb });
}

/**
 * Looks for the item asked for: in the list, then once in the older results. Found, it opens, with its Older row in
 * sight. Not found, `lookup` says so and nothing opens. Returns true when it is now selected.
 */
export function resolvePending(): boolean {
  const key = state.pendingKey;
  if (!key || !state.data) return false;
  const found = itemToOpen(state.data, key);
  if (found) {
    // Found in the list from before: the load on its way still says whether it is there, as for `openItem`.
    if (dataSeq <= askedAt && !state.byRule) confirming = { id: found.id, key, after: askedAt };
    const { older } = state;
    const at = state.data.items.some((i) => i.id === found.id) ? -1 : (older.items ?? []).findIndex((i) => i.id === found.id);
    set({
      pendingKey: null,
      lookup: null,
      selectedId: found.id,
      ...(at >= 0 ? { older: { ...older, open: true, shown: Math.max(older.shown, Math.ceil((at + 1) / OLDER_STEP) * OLDER_STEP) } } : {}),
    });
    return true;
  }
  const at = lookOn();
  const lookup = at === 'missing' && findItem(state.data, key) ? 'row' : at;
  // The address had the page's own pick, not something the person asked for: the page picks again.
  if (state.byRule && lookup !== 'looking') set({ pendingKey: null, lookup: null });
  else if (lookup !== state.lookup) set({ lookup });
  return false;
}

/** The next step of the search, started when it isn't running yet. */
function lookOn(): Lookup {
  if (dataSeq <= askedAt) {
    if (state.loading) return 'looking';
    if (failedSeq > askedAt) return 'failed';
    void loadInbox();
    return 'looking';
  }
  if (state.byRule || state.fromAway || olderCount(state.data) === 0 || olderDataSeq > olderAskedAt) return 'missing';
  if (state.older.loading) return 'looking';
  if (olderFailedSeq > olderAskedAt) return 'failed';
  void loadOlder();
  return 'looking';
}

/** Try again, after the lists couldn't be read. */
export function lookAgain() {
  askedNow();
  set({ lookup: 'looking' });
  resolvePending();
}

/** The page opened: its first load also says whether an item opened from the old list is still there. */
export function arriveInbox(): Promise<InboxResponse | null> {
  if (opened) confirming = { ...opened, after: loadSeq };
  opened = null;
  return loadInbox();
}

/** The open item is what the address asks for. */
export function openedFromAddress(key: string) {
  opened = { id: key, key };
}

/** An item opened from the old list that the new one doesn't have is looked for, like any other that isn't there. */
function stillThere(data: InboxResponse, seq: number): Partial<InboxState> {
  const c = confirming;
  if (!c || seq <= c.after) return {};
  confirming = null;
  if (state.selectedId !== c.id || itemToOpen(data, c.id)) return {};
  askedAt = c.after;
  olderAskedAt = olderSeq;
  return { pendingKey: c.key, lookup: null, selectedId: null };
}

let leaving: ReturnType<typeof setTimeout> | undefined;
/** The page is on screen: call what it returns when it goes. A search ends there, unless the page is back at once. */
export function inboxOnScreen(): () => void {
  clearTimeout(leaving);
  return () => {
    leaving = setTimeout(() => {
      opened = confirming = null;
      if (state.pendingKey) set({ pendingKey: null, lookup: null, crumb: null });
    }, 0);
  };
}

export function setCrumb(c: Crumb) {
  set({ crumb: c });
}

export function setNotice(n: InboxNotice | null) {
  set({ notice: n });
}

/** The item for `?item=`: its id, or its task id (the Mission board and Dev desk know only the task). */
export function findItem(data: InboxResponse | null, key: string | null): InboxItem | null {
  if (!data || !key) return null;
  const all = [...data.items, ...(data.batch_items ?? []), ...(state.older.items ?? [])];
  // A task can have a stopped or failed row of its own as well: its review comes first.
  return all.find((i) => i.id === key) ?? all.find((i) => i.task_id === key && isReview(i)) ?? all.find((i) => i.task_id === key) ?? null;
}

/** The same, when the pane can show it. */
function itemToOpen(data: InboxResponse | null, key: string): InboxItem | null {
  const found = findItem(data, key);
  return opensInPane(found) ? found : null;
}

/** The review item for a task, for the Mission board card and drawer. */
export function reviewForTask(taskId: string): ReviewItem | null {
  const d = state.data;
  if (!d) return null;
  const i = [...d.items, ...(d.batch_items ?? [])].find((x) => x.task_id === taskId);
  return isReview(i) ? i : null;
}

/** The batch's items, in queue order: the server's list when it sends one, else what the queue has. */
export function batchItems(data: InboxResponse | null): InboxItem[] {
  if (!data?.batch) return [];
  const pool = [...(data.batch_items ?? []), ...data.items];
  return data.batch.ids
    .map((id) => pool.find((i) => i.id === id))
    .filter((i): i is InboxItem => !!i)
    // no verdict, no batch (D7), even if the server sent it; nor while it's being checked again
    .filter((i) => !isReview(i) || (i.verdict.result !== 'none' && !isBeingChecked(i) && !isRechecking(i)));
}

// ---- Approve ----

/** "main.go and 2 more changed after its check": at most two files by name (approve-clears-itself part B 3). */
export function staleNote(paths: string[]): string {
  if (!paths.length) return 'Files changed after its check';
  return `${filesText(paths)} changed after its check`;
}

/**
 * approve-clears-itself part B: an approve refused because files changed after the check, written into the list's
 * copy of the item until the server says more. The server leaves the task in Review, so no words here say it went
 * anywhere else. While kwant checks again by itself (`rechecking`) the item stays where it is, out of Needs you;
 * without that (an older server) the person has to press Check again, so it waits in Needs you.
 * There is no status line for it: the item's own pane (or its row, from an inline Approve) says it, once.
 */
export function comeBack(item: InboxItem, paths: string[], rechecking = false) {
  // The server's own copy, from before any local change: where the item goes back to while kwant checks again.
  const own = original.get(item.id) ?? item;
  original.set(item.id, own);
  const at = new Date().toISOString();
  const back: InboxItem = rechecking
    ? { ...own, stale: { paths, at, rechecking: true }, one_tap: false, batchable: false }
    : { ...own, group: 'failed_or_stuck', sort_key: [2, 0, Date.now(), own.kwant_name, own.id], stale: { paths, at }, one_tap: false, batchable: false };
  cameBack.set(item.id, back);
  cameBackSeq.set(item.id, loadSeq);
  set((s) => (s.data ? { data: { ...s.data, items: [...s.data.items.filter((i) => i.id !== item.id), back].sort(cmpSortKey) } } : {}));
}

/** Check again started: the item goes back where the server has it and says kwant is checking again. */
function recheckStarted(item: InboxItem) {
  const paths = isReview(item) && item.stale ? item.stale.paths : [];
  comeBack(item, paths, true);
}

/** The server has the final word (a newer verdict, or Check again found nothing changed): drop the local copy. */
export function settleLocal(id: string) {
  const own = original.get(id);
  cameBack.delete(id);
  original.delete(id);
  cameBackSeq.delete(id);
  if (own) set((s) => (s.data ? { data: { ...s.data, items: [...s.data.items.filter((i) => i.id !== id), own].sort(cmpSortKey) } } : {}));
}

/**
 * V1-3: a held action the pane just denied or allowed, written into the list's copy of the item so the row's
 * "N held" drops at once instead of on the next load. The next load replaces it with the server's word.
 */
export function markHeld(itemId: string, approvalId: string, status: Exclude<HeldStatus, 'pending'>) {
  const at = new Date().toISOString();
  const patch = (i: InboxItem): InboxItem =>
    i.id === itemId && isReview(i) ? { ...i, held_actions: i.held_actions.map((h) => (h.approval_id === approvalId ? { ...h, status, resolved_at: h.resolved_at ?? at } : h)) } : i;
  set((s) => (s.data ? { data: { ...s.data, items: s.data.items.map(patch), batch_items: s.data.batch_items?.map(patch) } } : {}));
}

function dropItem(id: string) {
  set((s) => {
    if (!s.data) return {};
    const items = s.data.items.filter((i) => i.id !== id);
    // R3: an Older row approved from its list leaves it, and the row's count goes down by one.
    const wasOlder = !!s.older.items?.some((i) => i.id === id);
    if (!wasOlder) return { data: { ...s.data, items } };
    const n = s.data.counts.to_review_older;
    const counts = typeof n === 'number' ? { ...s.data.counts, to_review_older: Math.max(0, n - 1) } : s.data.counts;
    return { data: { ...s.data, items, counts }, older: { ...s.older, items: s.older.items!.filter((i) => i.id !== id) } };
  });
}

/** R3: an Older row the detail pane approved, sent back or rolled back leaves the open Older list at once, and
 *  the Older count goes down by one. The reload that follows never re-reads that list, so nothing else would.
 *  Other rows are left to the reload, as before. */
export function leaveInbox(id: string): void {
  if (state.older.items?.some((i) => i.id === id)) dropItem(id);
}

/** The next item after `id` in queue order, to open once `id` leaves. An Older row's next is the next Older row. */
export function nextAfter(data: InboxResponse | null, id: string): string | null {
  if (!data) return null;
  const olderRows = state.older.items ?? [];
  if (!data.items.some((i) => i.id === id) && olderRows.some((i) => i.id === id)) {
    const at = olderRows.findIndex((i) => i.id === id);
    const near = olderRows[at + 1] ?? olderRows[at - 1];
    return near ? near.id : null;
  }
  const rows = data.items;
  const at = rows.findIndex((i) => i.id === id);
  const after = rows.slice(at + 1).find((i) => isReview(i)) ?? rows.slice(0, Math.max(0, at)).reverse().find((i) => isReview(i));
  return after ? after.id : data.batch ? 'batch' : null;
}

/** Inline Approve on a one-tap row. */
export async function approveOne(item: InboxItem): Promise<void> {
  if (!isReview(item) || state.busy) return;
  const title = item.title;
  set({ busy: item.id, notice: null });
  try {
    await inboxApi.verify(item.task_id, item.verdict.id);
    const next = state.selectedId === item.id ? nextAfter(state.data, item.id) : state.selectedId;
    dropItem(item.id);
    set({ busy: null, ...(next === state.selectedId ? {} : { selectedId: next, byRule: true }), notice: { text: `Approved: “${title}”.`, tone: 'ok' } });
  } catch (e) {
    if (e instanceof InboxError && e.stale) {
      comeBack(item, e.paths, e.rechecking);
      // Part B 1: said once, on the item's own row (and its pane when opened); no status line repeats it.
      set({ busy: null });
    } else if (e instanceof InboxError && e.superseded) {
      // The re-check already finished: the next load shows the newer verdict; nothing to say.
      settleLocal(item.id);
      set({ busy: null });
      void loadInbox();
    } else {
      const why = e instanceof Error ? e.message : 'Something went wrong';
      set({ busy: null, notice: { text: `Couldn’t approve “${title}”. ${why}. Nothing was approved.`, tone: 'error' } });
    }
  }
  void loadInbox();
}

/** "Check again" on an item that failed freshness: kwant takes a fresh look; it comes back with a new verdict. */
export async function checkAgain(item: InboxItem): Promise<void> {
  if (!item.task_id || state.busy) return;
  set({ busy: item.id, notice: null });
  try {
    const r = await inboxApi.runChecks(item.task_id);
    // The row and the pane say it's being checked again, only when a re-check really started (Juno, part A);
    // otherwise the reply is final and the next load shows it. No status line repeats either.
    if (r?.rechecking === true) recheckStarted(item);
    else settleLocal(item.id);
    set({ busy: null });
  } catch (e) {
    set({ busy: null, notice: { text: `Couldn’t start the checks for “${item.title}”. ${e instanceof Error ? e.message : ''}`.trim(), tone: 'error' } });
  }
  void loadInbox();
}

// ---- Approve all ----

/** Starts Approve all. One verify at a time, in queue order; keeps going if the page unmounts. */
export async function approveAll(): Promise<void> {
  const items = batchItems(state.data).filter(isReview);
  if (items.length >= BATCH_MIN) await startBatch(items);
}

/** "Try again" in a finished run's summary: what failed or was left, even a single one (then it has its own row, no card). */
export async function retryBatch(): Promise<void> {
  if (state.batch?.running) return;
  const again = new Set((state.batch?.rows ?? []).filter((r) => !isSettled(r)).map((r) => r.id));
  const own = (state.data?.items ?? []).filter((i) => isReview(i) && i.batchable && !isBeingChecked(i) && !isRechecking(i));
  const items = [...batchItems(state.data), ...own].filter(isReview).filter((i) => again.delete(i.id));
  if (!items.length) return;
  // A single one leaves its own row for the card while it runs, so the row's Approve can't send it as well.
  const alone = own.filter((i) => items.includes(i as ReviewItem));
  if (alone.length) {
    set((s) => {
      const d = s.data!;
      const ids = [...(d.batch?.ids ?? []), ...alone.map((i) => i.id)];
      return { data: { ...d, items: d.items.filter((i) => !alone.includes(i)), batch: { ids, count: ids.length }, batch_items: [...(d.batch_items ?? []), ...alone] } };
    });
  }
  await startBatch(items);
}

async function startBatch(items: ReviewItem[]): Promise<void> {
  if (state.batch?.running) return;
  const rows: BatchRow[] = items.map((i) => ({ id: i.id, task_id: i.task_id, title: i.title, kwant_id: i.kwant_id, kwant_name: i.kwant_name, status: 'waiting' }));
  set({ batch: { rows, current: 0, running: true, stopRequested: false, halted: null }, notice: null, selectedId: state.selectedId ?? 'batch', pendingKey: null, lookup: null });
  await runBatch(items);
}

/** Finishes the current item, then leaves the rest in To review. */
export function stopAfterThisOne() {
  set((s) => (s.batch?.running ? { batch: { ...s.batch, stopRequested: true } } : {}));
}

function patchRow(idx: number, patch: Partial<BatchRow>, run: Partial<BatchRun> = {}) {
  set((s) => {
    if (!s.batch) return {};
    const rows = s.batch.rows.map((r, i) => (i === idx ? { ...r, ...patch } : r));
    return { batch: { ...s.batch, ...run, rows } };
  });
}

/** The fewest items the server draws as the Low risk card (BATCH_MIN in src/server/inbox.rs); fewer are plain rows. */
const BATCH_MIN = 2;
const isSettled = (r: BatchRow) => r.status === 'approved' || r.status === 'came_back';

/**
 * The list a finished run leaves until the server's next answer replaces it, in the shape the server would send:
 * what the run settled is no longer offered, what failed or was left still is (one alone as its own row). An item
 * that got a newer verdict while the run went on is the server's new offer, so it stays.
 */
function afterRun(data: InboxResponse, ran: ReviewItem[], rows: BatchRow[]): InboxResponse {
  let items = data.items;
  const left = new Map(batchItems(data).map((i) => [i.id, i]));
  ran.forEach((item, n) => {
    const listed = items.find((i) => i.id === item.id);
    const now = left.get(item.id) ?? listed;
    if (isReview(now) && now.verdict.id !== item.verdict.id) return;
    if (!isSettled(rows[n])) {
      left.set(item.id, now ?? item);
      return;
    }
    left.delete(item.id);
    if (rows[n].status === 'approved') items = items.filter((i) => i.id !== item.id);
    // It came back: its own row, not approvable from the list.
    else if (!listed) items = [...items, cameBack.get(item.id) ?? { ...item, one_tap: false, batchable: false }];
  });
  const rest = [...left.values()].sort(cmpSortKey);
  const card = rest.length >= BATCH_MIN;
  if (!card) items = [...items.filter((i) => !left.has(i.id)), ...rest];
  return { ...data, items: [...items].sort(cmpSortKey), batch: card ? { ids: rest.map((i) => i.id), count: rest.length } : null, batch_items: card ? rest : [] };
}

async function runBatch(items: ReviewItem[]) {
  for (let i = 0; i < items.length; i++) {
    const b = state.batch;
    if (!b) return;
    if (b.stopRequested) {
      set((s) => ({ batch: s.batch && { ...s.batch, rows: s.batch.rows.map((r, n) => (n >= i && r.status === 'waiting' ? { ...r, status: 'stopped' } : r)) } }));
      break;
    }
    const item = items[i];
    patchRow(i, { status: 'approving' }, { current: i });
    try {
      await inboxApi.verify(item.task_id, item.verdict.id);
      patchRow(i, { status: 'approved' });
      announce(`Approved: “${item.title}”.`);
    } catch (e) {
      if (e instanceof InboxError && e.stale) {
        comeBack(item, e.paths, e.rechecking);
        patchRow(i, { status: 'came_back', note: e.rechecking ? `${staleNote(e.paths)} · being checked again` : `${staleNote(e.paths)} · Check again in Needs you` });
        announce(`“${item.title}” wasn’t approved: files changed after its check.`);
        continue;
      }
      if (e instanceof InboxError && e.superseded) {
        patchRow(i, { status: 'came_back', note: 'It has a newer check: open it to look' });
        announce(`“${item.title}” wasn’t approved: it has a newer check.`);
        continue;
      }
      const status = e instanceof InboxError ? e.status : 0;
      // IN-08: the cause is said once, in the batch summary; the row only gets a "Not approved" chip.
      const raw = e instanceof Error ? e.message : String(e ?? '');
      patchRow(i, { status: 'error', raw: raw || (status ? `HTTP ${status}` : undefined) });
      if (status === 0 || status === 401 || status === 403) {
        // Every next call would fail the same way: stop, and leave the rest in To review.
        set((s) => ({
          batch: s.batch && {
            ...s.batch,
            halted: status === 0 ? 'The server didn’t answer, so the batch stopped.' : 'You need to sign in again, so the batch stopped.',
            rows: s.batch.rows.map((r, n) => (n > i && r.status === 'waiting' ? { ...r, status: 'stopped' } : r)),
          },
        }));
        break;
      }
    }
  }
  const done = state.batch;
  if (done) {
    const ok = done.rows.filter((r) => r.status === 'approved').length;
    const back = done.rows.filter((r) => r.status === 'came_back').length;
    const left = done.rows.filter((r) => r.status === 'stopped').length;
    const failed = done.rows.filter((r) => r.status === 'error').length;
    const parts = [`Approved ${ok} of ${done.rows.length}`];
    if (back) parts.push(`${back} came back`);
    if (left) parts.push(`${left} left in To review`);
    // IN-08: a failure is said once, by the batch summary (BatchPane). No second notice, and never green for 0.
    const notice = failed || done.halted ? null : { text: `${parts.join(' · ')}.`, tone: back || ok === 0 ? ('info' as const) : ('ok' as const) };
    // One update: the card must not offer again what this run just approved while the new list is on its way.
    set((s) => ({ batch: { ...done, running: false, current: -1, stopRequested: false }, notice, data: s.data && afterRun(s.data, items, done.rows) }));
  }
  await loadInbox();
}

function announce(text: string) {
  set({ notice: { text, tone: 'info' } });
}

/** Clears a finished run's rows (the card goes back to whatever the server sends). */
export function clearBatch() {
  if (state.batch?.running) return;
  set({ batch: null });
}


/**
 * How other pages reach the Inbox. App sets `go` (show Inbox › New); while it is unset (tests, a page
 * mounted on its own) the Mission board and Dev desk keep their old review buttons.
 */
export const inboxNav: { go: ((crumb: Crumb) => void) | null } = { go: null };

/** The Mission board's Review button and the Dev desk's Review in Inbox: open the task's item, with a crumb back. */
export function openReview(taskId: string, crumb: Crumb): void {
  openItem(taskId, crumb);
  inboxNav.go?.(crumb);
}

/** The review item whose PR is this one (the Dev desk card knows the PR, not the task). */
export function reviewForPr(url: string | null | undefined, number: number | null | undefined): ReviewItem | null {
  const d = state.data;
  if (!d || (!url && number == null)) return null;
  const norm = (u: string) => u.replace(/\/+$/, '').toLowerCase();
  const all = [...d.items, ...(d.batch_items ?? [])].filter(isReview);
  return all.find((i) => !!url && !!i.evidence.pr?.url && norm(i.evidence.pr.url) === norm(url)) ?? null;
}
