// a-big-temp-folder-says-so: a chat's working files (what its bot downloaded or made there) fill the disk, and only
// the person clears them. The server says which chats, how big and how much is free; the words are made here (Mira's
// words.md). One list per open space, read by the app, so the Needs you number has it while the Inbox is closed.
import { useCallback, useEffect, useSyncExternalStore } from 'react';
import { channelLabel, threadLabel } from './continuity';
import { sizeLine } from './spaceMove';

export interface WorkFilesRow {
  chat: string;
  kind: 'thread' | 'main' | 'channel';
  /** Null for a channel, and for a thread whose bot is gone. */
  kwant_id: string | null;
  name: string | null;
  /** `big`: over 5 GB on a healthy disk. `disk`: less than 5 GB free. */
  case: 'big' | 'disk';
  size: number;
  free: number;
  /** `waiting`: the person pressed, and the server clears after the bot's turn. */
  state: 'open' | 'waiting';
  /** A clear that waited for a turn didn't work. */
  failed: 'left' | 'drive' | null;
}

export interface ClearAnswer {
  result: 'cleared' | 'empty' | 'waiting' | 'left' | 'drive';
  size: number;
  free: number;
}

/** `silent`: kwant gave no answer. */
export type ClearFailure = 'left' | 'drive' | 'silent';

/** One row as the page shows it: the server's, and what became of a press here. */
export interface WorkFilesItem {
  row: WorkFilesRow;
  step: 'open' | 'clearing' | 'waiting' | 'cleared' | 'empty';
  failure: ClearFailure | null;
  /** For `cleared`: what was really deleted, and what is free now. */
  size: number;
  free: number;
}

/** The person has decided: nothing to press, and it doesn't count. */
export const isDecided = (i: WorkFilesItem): boolean => i.step === 'waiting' || i.step === 'cleared' || i.step === 'empty';
/** It waits on the person. From the press on it doesn't; a clear that fails brings it back. */
export const waitsOnYou = (i: WorkFilesItem): boolean => i.step === 'open';

// ---------------------------------------------------------------- the words

const GB = 1_000_000_000;
/** Below this the disk counts as full. */
const NO_SPACE = 100_000_000;
type Names = Readonly<Record<string, string>>;

/** Who the files belong to, at the start of a sentence, as its owner, and inside a sentence. */
function whoOf(r: WorkFilesRow, names: Names): { Who: string; Whose: string; who: string } {
  if (r.kind === 'channel') return { Who: 'The bots', Whose: 'The bots’', who: 'the bots' };
  const bot = botOf(r, names);
  return bot ? { Who: bot, Whose: `${bot}’s`, who: bot } : { Who: 'A bot', Whose: 'A bot’s', who: 'a bot' };
}

export const botOf = (r: WorkFilesRow, names: Names): string | undefined => (r.kwant_id && names[r.kwant_id]) || undefined;

/** Which chat it is: "Nova · Weekly report", "Nova · Main chat", "#general". */
export function chatName(r: WorkFilesRow, names: Names): string {
  if (r.kind === 'channel') return r.name ? channelLabel(r.name.replace(/^#/, '')) : 'Channel';
  return threadLabel(botOf(r, names), r.kind === 'main' ? 'Main chat' : r.name);
}

export function statusText(i: WorkFilesItem, names: Names): string {
  switch (i.step) {
    case 'cleared':
      return `Cleared ${sizeLine(i.size)}`;
    case 'empty':
      return 'Already cleared';
    case 'waiting':
      return `Waiting for ${whoOf(i.row, names).who} to finish`;
    default:
      return i.row.case === 'disk' ? 'Disk almost full' : 'Taking up a lot of space';
  }
}

/** The row's sentence, or null when the status line says it all. */
export function sentenceText(i: WorkFilesItem, names: Names): string | null {
  const { Who, Whose } = whoOf(i.row, names);
  switch (i.step) {
    case 'empty':
      return null;
    case 'waiting':
      return `${Who} may still need these files, so kwant clears them right after.`;
    case 'cleared':
      if (i.row.case === 'big') return 'The chat is still there, with the files shared in it.';
      if (i.free < NO_SPACE) return 'kwant still has no disk space left.';
      return `kwant ${i.free < 5 * GB ? 'still has only' : 'now has'} ${sizeLine(i.free)} of disk space left.`;
    default: {
      const take = `${Whose} working files from this chat take up ${sizeLine(i.row.size)}.`;
      if (i.row.case === 'big') return take;
      return `${i.row.free < NO_SPACE ? 'kwant has no disk space left.' : `kwant has only ${sizeLine(i.row.free)} of disk space left.`} ${take}`;
    }
  }
}

/** What they are, and what clearing costs. */
export function lossText(r: WorkFilesRow, names: Names): string {
  const { Who, who } = whoOf(r, names);
  return `${Who} downloaded or made these while working. If you clear them, ${who} may have to do some of that again. Your own files and files shared in this chat stay.`;
}

export function failureText(i: WorkFilesItem, names: Names): string | null {
  switch (i.failure) {
    case 'left':
      return 'That didn’t work, so some or all of these files are still there. Try again in a minute.';
    case 'drive':
      return `There’s a drive connected among these files, so kwant deleted nothing. Ask ${i.row.kind === 'channel' ? 'a bot in this chat' : whoOf(i.row, names).who} to disconnect it, then try again.`;
    case 'silent':
      return 'kwant didn’t answer. Try again in a minute.';
    default:
      return null;
  }
}

// ---------------------------------------------------------------- the API

const bytes = (x: unknown): number | null => (typeof x === 'number' && Number.isFinite(x) && x >= 0 ? x : null);
const oneOf = <T extends string>(x: unknown, all: readonly T[]): T | null => (all.includes(x as T) ? (x as T) : null);

function parseRow(x: unknown): WorkFilesRow | null {
  const o = (x ?? {}) as Record<string, unknown>;
  const kind = oneOf(o.kind, ['thread', 'main', 'channel']);
  const why = oneOf(o.case, ['big', 'disk']);
  const state = oneOf(o.state, ['open', 'waiting']);
  const size = bytes(o.size);
  const free = bytes(o.free);
  if (typeof o.chat !== 'string' || !o.chat || !kind || !why || !state || size === null || free === null) return null;
  const text = (v: unknown) => (typeof v === 'string' && v ? v : null);
  return { chat: o.chat, kind, kwant_id: text(o.kwant_id), name: text(o.name), case: why, size, free, state, failed: oneOf(o.failed, ['left', 'drive']) };
}

export function parseWorkFiles(x: unknown): WorkFilesRow[] | null {
  const rows = (x as { rows?: unknown } | null)?.rows;
  return Array.isArray(rows) ? rows.map(parseRow).filter((r): r is WorkFilesRow => !!r) : null;
}

export function parseClear(x: unknown): ClearAnswer | null {
  const o = (x ?? {}) as Record<string, unknown>;
  const result = oneOf(o.result, ['cleared', 'empty', 'waiting', 'left', 'drive']);
  return result && { result, size: bytes(o.size) ?? 0, free: bytes(o.free) ?? 0 };
}

type Fetch = typeof fetch;
const url = (space: string) => `/api/spaces/${encodeURIComponent(space)}/work-files`;

/** The open rows, or null when they can't be read (an older server too). */
async function readRows(send: Fetch, space: string): Promise<WorkFilesRow[] | null> {
  try {
    const r = await send(url(space), { cache: 'no-store' });
    return r.ok ? parseWorkFiles(await r.json()) : null;
  } catch {
    return null;
  }
}

/** Clears one chat's working files. A gateway's error, or something that isn't kwant's answer, is no answer. */
async function sendClear(send: Fetch, space: string, chat: string): Promise<ClearAnswer | ClearFailure> {
  try {
    const r = await send(`${url(space)}/${encodeURIComponent(chat)}/clear`, { method: 'POST', cache: 'no-store' });
    if (!r.ok) return r.status >= 502 && r.status <= 504 ? 'silent' : 'left';
    return parseClear(await r.json()) ?? 'silent';
  } catch {
    return 'silent';
  }
}

// ---------------------------------------------------------------- the open space's rows, shared

/** What became of a press here. `clearing`, `cleared` and `empty` keep the row even when the list no longer has it. */
type Press = { step: 'clearing' | 'cleared' | 'empty' | 'failed'; row: WorkFilesRow; failure: ClearFailure | null; size: number; free: number };

const NONE: readonly WorkFilesItem[] = [];
const listeners = new Set<() => void>();
let send: Fetch = (...a) => fetch(...a);
let space: string | null = null;
let rows: WorkFilesRow[] = [];
let presses = new Map<string, Press>();
let items: readonly WorkFilesItem[] = NONE;
// Reads are numbered: one that began before a newer one landed, or before a clear was answered, is out of date.
let begun = 0;
let landed = 0;
/** How many Inbox pages show the rows. */
let open = 0;

function publish() {
  const pressed = [...presses.values()].filter((p) => p.step !== 'failed' && !rows.some((r) => r.chat === p.row.chat)).map((p) => p.row);
  items = [...rows, ...pressed]
    .map((row): WorkFilesItem => {
      const p = presses.get(row.chat);
      if (p && p.step !== 'failed') return { row, step: p.step, failure: null, size: p.size, free: p.free };
      return { row, step: row.state, failure: row.state === 'open' ? (p?.failure ?? row.failed) : null, size: row.size, free: row.free };
    })
    .sort((a, b) => b.row.size - a.row.size);
  for (const fn of [...listeners]) fn();
}

/** A fresh list: the server is right about every row, except one whose clear hasn't been answered. */
function take(list: WorkFilesRow[]) {
  rows = list;
  for (const [chat, p] of presses) {
    const row = list.find((r) => r.chat === chat);
    if (p.step === 'clearing') {
      if (row) p.row = row;
    } else if (p.step === 'failed' ? row?.state !== 'open' : row) presses.delete(chat);
  }
  publish();
}

function put(row: WorkFilesRow) {
  rows = [...rows.filter((r) => r.chat !== row.chat), row];
}

export const workFilesStore = {
  subscribe(fn: () => void): () => void {
    listeners.add(fn);
    return () => listeners.delete(fn);
  },
  items: (spaceId: string): readonly WorkFilesItem[] => (spaceId === space ? items : NONE),
  /** How many rows wait on the person. */
  waiting: (spaceId: string): number => workFilesStore.items(spaceId).filter(waitsOnYou).length,
  /** The app shows this space now (null: none). */
  show(spaceId: string | null): Promise<void> {
    if (spaceId !== space) {
      space = spaceId;
      rows = [];
      presses = new Map();
      landed = begun;
      publish();
    }
    return workFilesStore.refresh();
  },
  async refresh(): Promise<void> {
    if (!space) return;
    const n = ++begun;
    const list = await readRows(send, space);
    if (n <= landed || !list) return;
    landed = n;
    take(list);
  },
  /** The Inbox opened with the rows on it. The returned call ends the visit: what was cleared in it goes. */
  visit(): () => void {
    open += 1;
    void workFilesStore.refresh();
    return () => {
      open -= 1;
      // The Inbox moves its strips when its list fills or empties: the same visit, so look once that is done.
      queueMicrotask(() => {
        if (open > 0) return;
        for (const [chat, p] of presses) if (p.step === 'cleared' || p.step === 'empty') presses.delete(chat);
        publish();
      });
    };
  },
  async clear(chat: string): Promise<void> {
    const at = space;
    const item = items.find((i) => i.row.chat === chat);
    if (!at || !item || item.step !== 'open') return;
    const press: Press = { step: 'clearing', row: item.row, failure: null, size: 0, free: 0 };
    presses.set(chat, press);
    publish();
    const answer = await sendClear(send, at, chat);
    if (presses.get(chat) !== press) return; // another space is open
    landed = begun;
    const row = press.row;
    if (typeof answer === 'string') {
      put(row);
      presses.set(chat, { ...press, step: 'failed', failure: answer });
    } else if (answer.result === 'waiting') {
      put({ ...row, state: 'waiting', failed: null });
      presses.delete(chat);
    } else if (answer.result === 'left' || answer.result === 'drive') {
      put({ ...row, size: answer.size || row.size, free: answer.free });
      presses.set(chat, { ...press, step: 'failed', failure: answer.result });
    } else {
      rows = rows.filter((r) => r.chat !== chat);
      const step = answer.result === 'cleared' && answer.size > 0 ? 'cleared' : 'empty';
      // Nobody is looking: it is simply gone on the next visit.
      if (open > 0) presses.set(chat, { ...press, row, step, size: answer.size, free: answer.free });
      else presses.delete(chat);
    }
    publish();
    await workFilesStore.refresh();
  },
  /** Tests: forget everything, and use `f` from now on. */
  reset(f?: Fetch) {
    if (f) send = f;
    space = null;
    rows = [];
    presses = new Map();
    landed = begun;
    publish();
  },
};

export function useWorkFiles(spaceId: string): readonly WorkFilesItem[] {
  const get = useCallback(() => workFilesStore.items(spaceId), [spaceId]);
  return useSyncExternalStore(workFilesStore.subscribe, get, get);
}

/** The app's own read, on every page. Only a change of the number renders the app again. */
export function useWorkFilesWaiting(spaceId: string): number {
  useEffect(() => {
    void workFilesStore.show(spaceId);
    return () => void workFilesStore.show(null);
  }, [spaceId]);
  const get = useCallback(() => workFilesStore.waiting(spaceId), [spaceId]);
  return useSyncExternalStore(workFilesStore.subscribe, get, get);
}
