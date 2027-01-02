// away-p1b-move-ui: moving a space to the person's own kwant server, from the Mac app (Mira's p1-design, the
// p1b contract). The Mac's own kwant does the talking to the server; this file only calls its 127.0.0.1 routes,
// never a server URL, and never sees the server's session.
//
// What waits for P1c, so nothing here offers it: key sealing (keys are listed, never sent), moving back, and the
// Mac showing the moved space live from the server.

import { LINK_SPENT } from './auth';
import { inDesktopApp } from './externalLinks';
import { markNewSeen } from './whatsNew';

// ---- Shapes (p1b-contract.md) ----

export interface MoveServer {
  id: string;
  url: string;
  name: string;
  version: string;
  reachable: boolean;
  signed_in: boolean;
  added_at: string;
  last_ok_at: string | null;
}

export interface MoveCounts {
  bots: number;
  threads: number;
  messages: number;
  memories: number;
  routines: number;
  skills: number;
  teams: number;
  channels: number;
  files: number;
  file_bytes: number;
}

export interface MoveProblem {
  code: 'unreachable' | 'signed_out' | 'too_old' | 'name_clash' | 'space_moved' | 'archived' | string;
  error: string;
  server_version?: string;
  mac_version?: string;
}

export interface MovePreview {
  header: {
    format: number;
    kwant_version: string;
    source: { space_id: string; name: string; icon: string; color: string | null; approvals?: string };
    counts: MoveCounts;
    left_behind: {
      keys: { kind: string; name: string }[];
      tables: { llm_profiles: number; mcp_servers: number };
      folders: { path: string; why: string }[];
      files: string[];
    };
  };
  server: MoveServer;
  problems: MoveProblem[];
  running: { kwant_id: string; name: string }[];
}

export type MoveState = 'none' | 'waiting' | 'pausing' | 'uploading' | 'checking' | 'done' | 'failed' | 'stopped';

export interface MoveJobError {
  code: string;
  error: string;
  at?: MoveState;
  files_done_bytes?: number;
  files_total_bytes?: number;
  server_version?: string;
  mac_version?: string;
}

export interface MoveStatus {
  state: MoveState;
  move_id: string | null;
  server: { id: string; name: string; url: string } | null;
  started_at: string | null;
  /** The bots it waits for, in the same shape as `MovePreview.running`. */
  waiting_for: { kwant_id: string; name: string }[];
  rows_sent: boolean;
  files_done_bytes: number;
  files_total_bytes: number;
  counts: Partial<MoveCounts> | null;
  server_space_id: string | null;
  error: MoveJobError | null;
}

/** A refused call: `error` is ready to show, `code` picks Mira's copy, `extra` keeps the other fields. */
export class MoveError extends Error {
  constructor(message: string, readonly code: string, readonly status: number, readonly extra: Record<string, unknown> = {}) {
    super(message);
    this.name = 'MoveError';
  }
}

// ---- Routes (all on this Mac's kwant) ----

async function call<T>(method: string, url: string, body?: unknown): Promise<T> {
  const res = await fetch(url, {
    method,
    headers: body === undefined ? undefined : { 'Content-Type': 'application/json' },
    body: body === undefined ? undefined : JSON.stringify(body),
  });
  const text = await res.text();
  let data: unknown = null;
  try {
    data = text ? JSON.parse(text) : null;
  } catch {
    data = null;
  }
  if (!res.ok) {
    const d = (data && typeof data === 'object' ? data : {}) as Record<string, unknown>;
    const message = typeof d.error === 'string' && d.error ? d.error : `That didn't work (${res.status}). Try again.`;
    throw new MoveError(message, typeof d.code === 'string' ? d.code : 'internal', res.status, d);
  }
  return data as T;
}

const spacePath = (spaceId: string, tail: string) => `/api/spaces/${encodeURIComponent(spaceId)}/move/${tail}`;

export const moveApi = {
  /** The route answers `{ servers: [...] }` (contract §Servers; space_move_relay.rs list_servers). */
  listServers: () => call<{ servers?: MoveServer[] } | null>('GET', '/api/move/servers').then((d) => (Array.isArray(d?.servers) ? d.servers : [])),
  /** `url` only when the link was a bare code. */
  addServer: (link: string, url?: string) => call<MoveServer>('POST', '/api/move/servers', url ? { link, url } : { link }),
  forgetServer: (id: string) => call<void>('DELETE', `/api/move/servers/${encodeURIComponent(id)}`),
  /** `name`: the name the copy would have there (checked for `name_clash`; contract change, Lin 3057de28). */
  preview: (spaceId: string, serverId: string, name?: string) =>
    call<MovePreview>('GET', `${spacePath(spaceId, 'preview')}?server=${encodeURIComponent(serverId)}${name ? `&name=${encodeURIComponent(name)}` : ''}`),
  start: (spaceId: string, body: { server: string; name?: string; when_idle: boolean }) =>
    call<{ move_id: string }>('POST', spacePath(spaceId, 'start'), body),
  now: (spaceId: string) => call<void>('POST', spacePath(spaceId, 'now')),
  stop: (spaceId: string) => call<void>('POST', spacePath(spaceId, 'stop')),
  status: (spaceId: string) => call<MoveStatus>('GET', spacePath(spaceId, 'status')),
};

// ---- Words ----

/** The server's name as the person reads it: its own name, else the URL's host. */
export function serverName(s: { name?: string | null; url?: string | null } | null | undefined): string {
  if (s?.name && s.name.trim()) return s.name.trim();
  return hostOf(s?.url) || 'your server';
}

/** `https://home-mini.example.net:8443/` → `home-mini.example.net`. */
export function hostOf(url: string | null | undefined): string {
  if (!url) return '';
  try {
    return new URL(url).hostname;
  } catch {
    return url.replace(/^[a-z]+:\/\//i, '').split(/[/:?#]/)[0] ?? '';
  }
}

/** The phone's name for its own server: the first label of the host ("home-mini" for home-mini.example.net). */
export function shortHost(hostname: string): string {
  if (!hostname) return 'this server';
  if (/^\d+(\.\d+){3}$/.test(hostname) || hostname.includes(':')) return hostname;
  return hostname.split('.')[0] || hostname;
}

/** Step 1's radio meta: only the facts we have. */
export function serverLine(s: MoveServer): string {
  const parts = [`kwant ${s.version}`];
  if (!s.signed_in) parts.push('signed out');
  else parts.push(s.reachable ? 'reachable' : 'not answering');
  return parts.join(', ');
}

/** The server for a moved space: the one this Mac signed in to at that URL, else a name made from the URL. */
export function serverForUrl(servers: MoveServer[], url: string): { name: string; server: MoveServer | null } {
  const norm = (u: string) => u.replace(/\/+$/, '').toLowerCase();
  const server = servers.find((s) => norm(s.url) === norm(url)) ?? null;
  return { name: server ? serverName(server) : hostOf(url) || 'your server', server };
}

const plural = (n: number, one: string, many = `${one}s`) => `${n.toLocaleString('en-US')} ${n === 1 ? one : many}`;

/** "{140} of {240} MB": whole MB, one decimal under 10 MB so a small space still moves visibly. */
export function mbProgress(done: number, total: number): string {
  const t = Math.max(0, total);
  const d = Math.min(Math.max(0, done), t || Math.max(0, done));
  const small = t < 10_000_000;
  const f = (b: number) => (small ? (Math.round(b / 100_000) / 10).toString() : Math.round(b / 1_000_000).toLocaleString('en-US'));
  return `${f(d)} of ${f(t)} MB`;
}

/** Step 2's size meta: "240 MB", "1.2 GB", "800 KB". */
export function sizeLine(bytes: number): string {
  if (bytes >= 1_000_000_000) return `${(Math.round(bytes / 100_000_000) / 10).toString()} GB`;
  if (bytes >= 1_000_000) return `${Math.round(bytes / 1_000_000).toLocaleString('en-US')} MB`;
  if (bytes > 0) return `${Math.max(1, Math.round(bytes / 1000))} KB`;
  return 'no files';
}

/** The second half of LINK_SPENT points at the sign-in screen, which isn't here. */
export const LINK_SPENT_HERE = `${LINK_SPENT.replace(/\s*Sign in another way below\.\s*$/, '')} On the server, run \`kwnt signin-link\` for a new one.`;

/** Copy for a refused "Add a server" (inline under the link field). */
export function addServerErrorCopy(e: { code?: string; message?: string; error?: string }): string {
  switch (e.code) {
    case 'bad_link':
      return "That isn't a sign-in link. Copy the whole link your server printed, starting with https://.";
    case 'unreachable':
      return "Can't reach that address. Check the link and that the server is on.";
    case 'not_kwant':
      return "That address answers, but it isn't a kwant server. Check the link.";
    case 'link_used':
      return LINK_SPENT_HERE;
    case 'link_wrong':
      return "That server didn't accept the code. On the server, run `kwnt signin-link` for a new link.";
    default:
      return e.error || e.message || "Couldn't add that server. Try again.";
  }
}

export interface MoveWords {
  server: string;
  space: string;
}

/** The link itself is wrong, not the adding of it: only then its field is marked. */
export const isLinkMistake = (e: unknown) => e instanceof MoveError && ['bad_link', 'unreachable', 'not_kwant', 'link_used', 'link_wrong'].includes(e.code);

/** Copy for one of `preview.problems` (step 1, inline; Continue stays off). */
export function problemCopy(p: MoveProblem, w: MoveWords): string {
  switch (p.code) {
    case 'too_old':
      return `${w.server} runs kwant ${p.server_version ?? 'an older version'}. Update it to ${p.mac_version ?? 'this version'} or newer, then try again.`;
    case 'name_clash':
      return `${w.server} already has a space called ${w.space}. Rename one of them first.`;
    case 'unreachable':
      return `Can't reach ${w.server}. Check that it's on and online, then try again.`;
    case 'signed_out':
      return `This Mac isn't signed in to ${w.server} any more. Add it again with a new sign-in link.`;
    case 'space_moved':
      return `${w.space} already runs on a server.`;
    case 'archived':
      return `${w.space} is archived. Restore it first, then move it.`;
    case 'too_big':
      return `${w.space} is too big for ${w.server}.${p.error ? ` ${p.error}` : ''}`;
    default:
      return p.error || `${w.space} can't move to ${w.server} right now.`;
  }
}

/** A name clash can be fixed here: the person types another name for the server's copy. */
export const fixableHere = (p: MoveProblem) => p.code === 'name_clash';

/** Screen 10's failed row: what stopped, and what it means. Never red: nothing is broken. */
export function failureCopy(status: Pick<MoveStatus, 'state' | 'error'>, w: MoveWords): { title: string; meta: string | null } {
  if (status.state === 'stopped') return { title: 'You stopped the move', meta: null };
  const e = status.error;
  switch (e?.code) {
    case 'unreachable':
      return {
        title:
          e.files_total_bytes && e.files_total_bytes > 0
            ? `${w.server} stopped answering at ${mbProgress(e.files_done_bytes ?? 0, e.files_total_bytes)}`
            : `${w.server} stopped answering`,
        meta: 'Its internet or power may have dropped.',
      };
    case 'signed_out':
      return { title: `${w.server} signed this Mac out`, meta: 'Add the server again with a new sign-in link, then try again.' };
    case 'interrupted':
      return { title: 'The app closed during the move', meta: 'Keep the app open and this Mac awake until the move is done.' };
    case 'count_mismatch':
      return { title: `${w.server} didn't get everything`, meta: 'The check after the copy found a difference, so the space stayed here.' };
    case 'changed_since_archive':
      return { title: `${w.space} changed during the move`, meta: 'Something new arrived while it was copying. Try again.' };
    case 'bad_archive':
      return { title: `${w.server} couldn't read the copy`, meta: 'Try again. If it happens again, update kwant on both.' };
    case 'too_big':
      return { title: `${w.space} is too big for ${w.server}`, meta: e.error || null };
    case 'too_old':
      return { title: problemCopy({ code: 'too_old', error: e.error, server_version: e.server_version, mac_version: e.mac_version }, w), meta: null };
    case 'name_clash':
      return { title: problemCopy({ code: 'name_clash', error: e.error }, w), meta: null };
    default:
      return { title: 'The move hit a problem on this Mac', meta: e?.error || null };
  }
}

// ---- Steps and the checklist ----

export type MoveStep = 1 | 2 | 3 | 4 | 'stopped';

/** Where the dialog stands for a job state. `none` starts at step 1. */
export function stepForState(state: MoveState): MoveStep {
  switch (state) {
    case 'waiting':
    case 'pausing':
    case 'uploading':
    case 'checking':
      return 3;
    case 'done':
      return 4;
    case 'failed':
    case 'stopped':
      return 'stopped';
    default:
      return 1;
  }
}

/** A job that should bring the dialog back when its space is opened. */
export const isLiveOrFresh = (s: MoveStatus | null | undefined) => !!s && s.state !== 'none';

export type Mark = 'done' | 'working' | 'waiting' | 'failed';

export interface ChecklistRow {
  key: 'paused' | 'rows' | 'files' | 'keys' | 'routines';
  label: string;
  meta: string | null;
  mark: Mark;
  /** 0..1 for the files bar. */
  progress?: number;
}

const ORDER: ChecklistRow['key'][] = ['paused', 'rows', 'files', 'keys', 'routines'];

/** How far the job got: the index of the row that is (or was) working. */
function reached(state: MoveState, rowsSent: boolean, at?: MoveState): number {
  const s = state === 'failed' || state === 'stopped' ? at ?? (rowsSent ? 'uploading' : 'pausing') : state;
  switch (s) {
    case 'none':
    case 'waiting':
    case 'pausing':
      return 0;
    case 'uploading':
      return rowsSent ? 2 : 1;
    case 'checking':
      return 4;
    case 'done':
      return 5;
    default:
      return 0;
  }
}

/** Step 3's five rows (four when the space has no keys) with their marks. */
export function checklist(status: MoveStatus, w: MoveWords & { keys: number }): ChecklistRow[] {
  const at = reached(status.state, status.rows_sent, status.error?.at);
  const failed = status.state === 'failed' || status.state === 'stopped';
  const total = status.files_total_bytes;
  const done = status.files_done_bytes;
  const rows: ChecklistRow[] = [];
  for (const key of ORDER) {
    if (key === 'keys' && w.keys <= 0) continue;
    // P1b sends no keys (the row says where they go), so the row is done once the files are
    const i = ORDER.indexOf(key);
    let mark: Mark = at > i ? 'done' : at === i ? 'working' : 'waiting';
    if (failed && mark === 'working') mark = 'failed';
    const row: ChecklistRow = { key, label: '', meta: null, mark };
    if (key === 'paused') {
      row.label = 'Paused here';
      const who = status.waiting_for.map((b) => b.name).filter(Boolean);
      if (status.state === 'waiting' && who.length) row.meta = `${listNames(who)} ${who.length === 1 ? 'is' : 'are'} finishing a task first`;
    } else if (key === 'rows') {
      row.label = 'Bots, chats and memory';
    } else if (key === 'files') {
      row.label = 'Files';
      if (total > 0) {
        row.meta = mbProgress(mark === 'done' ? total : done, total);
        row.progress = mark === 'done' ? 1 : Math.min(1, Math.max(0, done / total));
      } else if (mark === 'done') row.meta = 'No files';
    } else if (key === 'keys') {
      row.label = `${plural(w.keys, 'key')}: you'll enter ${w.keys === 1 ? 'it' : 'them'} on ${w.server}`;
    } else {
      row.label = `Routines start on ${w.server}`;
    }
    rows.push(row);
  }
  return rows;
}

/** "Fay", "Fay and Ben", "Fay, Ben and Dana". */
export function listNames(names: string[]): string {
  if (names.length <= 1) return names[0] ?? '';
  return `${names.slice(0, -1).join(', ')} and ${names[names.length - 1]}`;
}

/** "About a minute left." from how fast the files went so far; null before there's anything to go on. */
export function timeLeft(status: MoveStatus, now = Date.now()): string | null {
  if (status.state !== 'uploading' || !status.rows_sent || !status.started_at) return null;
  const total = status.files_total_bytes;
  const done = status.files_done_bytes;
  if (total <= 0 || done <= 0 || done >= total) return null;
  const elapsed = (now - Date.parse(status.started_at)) / 1000;
  if (!(elapsed > 2)) return null;
  const left = (elapsed * (total - done)) / done;
  if (left < 45) return 'Less than a minute left.';
  if (left < 90) return 'About a minute left.';
  return `About ${Math.round(left / 60)} minutes left.`;
}

// ---- Done ----

/** The one holo "Checked" is earned only by the count check: state done, and the server's counts came back. */
export function earnedChecked(status: Pick<MoveStatus, 'state' | 'counts'> | null | undefined): boolean {
  if (!status || status.state !== 'done' || !status.counts) return false;
  const c = status.counts;
  return [c.bots, c.messages, c.routines].every((n) => typeof n === 'number' && Number.isFinite(n));
}

/** "Checked on home-mini: 7 bots, 1,204 messages and 5 routines match." */
export function checkedLine(counts: Partial<MoveCounts>, server: string): string {
  return `Checked on ${server}: ${plural(counts.bots ?? 0, 'bot')}, ${plural(counts.messages ?? 0, 'message')} and ${plural(counts.routines ?? 0, 'routine')} match.`;
}

/** P1b's honest line for Done and the popover (the Mac can't show it live from the server until P1c). */
export const keepsWorkingLine = (w: MoveWords) => `${w.space} keeps working on ${w.server}, even with this Mac off. Open it there to chat with its bots.`;

/** The moved space's composer, off. */
export const movedPlaceholder = (w: MoveWords) => `${w.space} runs on ${w.server} now. Open it there to send.`;

/** "tomorrow at 9:00", "today at 18:30", "Sun 15 Mar at 9:00" in the person's own time zone. */
export function whenLine(iso: string, now = new Date()): string {
  const t = new Date(iso);
  if (Number.isNaN(t.getTime())) return '';
  const time = t.toLocaleTimeString('en-GB', { hour: 'numeric', minute: '2-digit' });
  const day = (d: Date) => new Date(d.getFullYear(), d.getMonth(), d.getDate()).getTime();
  const diff = Math.round((day(t) - day(now)) / 86_400_000);
  if (diff === 0) return `today at ${time}`;
  if (diff === 1) return `tomorrow at ${time}`;
  const date = t.toLocaleDateString('en-GB', { weekday: 'short', day: 'numeric', month: 'short' }).replace(',', '');
  return `${date} at ${time}`;
}

/** "Dec 5, 18:40" for the popover's Moved row. */
export function movedAtLine(iso: string): string {
  const t = new Date(iso);
  if (Number.isNaN(t.getTime())) return '';
  const date = t.toLocaleDateString('en-US', { month: 'short', day: 'numeric' });
  const time = t.toLocaleTimeString('en-GB', { hour: '2-digit', minute: '2-digit' });
  return `${date}, ${time}`;
}

/** The soonest enabled routine, for "Next run". */
export function nextRoutine<R extends { name: string; enabled: boolean; next_run_at: string | null }>(routines: R[]): R | null {
  let best: R | null = null;
  for (const r of routines) {
    if (!r.enabled || !r.next_run_at) continue;
    if (!best || Date.parse(r.next_run_at) < Date.parse(best.next_run_at as string)) best = r;
  }
  return best;
}

/** Done's "Left to do": one row for the saved keys to enter again, and one generic row for AI accounts when engines stay here.
 *  Plain lines: Done's one primary "Open on {server}" does the opening. */
export interface LeftToDo {
  key: string;
  title: string;
  meta: string | null;
}

export function leftToDo(preview: MovePreview | null, server: string): LeftToDo[] {
  if (!preview) return [];
  const lb = preview.header.left_behind;
  const out: LeftToDo[] = [];
  if (lb.tables.llm_profiles > 0) {
    out.push({ key: 'engines', title: `Sign in to your AI accounts on ${server}`, meta: 'Until then, bots that use them wait and say so.' });
  }
  const names = lb.keys.map((k) => k.name);
  if (names.length === 1) {
    out.push({ key: 'keys', title: `Enter your ${names[0]} on ${server}`, meta: null });
  } else if (names.length > 1) {
    out.push({ key: 'keys', title: `Enter ${names.length} saved keys on ${server}`, meta: listNames(names) });
  }
  return out;
}

// ---- The one-time tip (Routines History) ----

const TIP_NOTES = [/^Ran late: kwant wasn't running at /, /^Ran late: this computer was asleep at /, /^Skipped: kwant wasn't running at /];

/** P0's "kwant wasn't running / this Mac was asleep / skipped" notes. Never G2's budget note. */
export function isAwayNote(note: string | null | undefined): boolean {
  if (!note) return false;
  if (/paused at its monthly budget/.test(note)) return false;
  return TIP_NOTES.some((re) => re.test(note));
}

/** The first time a note names: "9:00" from "… wasn't running at 9:00 on Sun 15 Mar (…)". */
export function noteTime(note: string): string | null {
  const m = /\bat (\d{1,2}:\d{2})/.exec(note);
  return m ? m[1] : null;
}

export const tipKey = (spaceId: string) => `kwant:move-tip:${spaceId}`;

type Store = Pick<Storage, 'getItem' | 'setItem'>;
const defaultStore = (): Store | null => {
  try {
    return typeof localStorage !== 'undefined' ? localStorage : null;
  } catch {
    return null;
  }
};

export function tipDismissed(spaceId: string, store: Store | null = defaultStore()): boolean {
  try {
    return store?.getItem(tipKey(spaceId)) === '1';
  } catch {
    return false;
  }
}

export function dismissTip(spaceId: string, store: Store | null = defaultStore()): void {
  try {
    store?.setItem(tipKey(spaceId), '1');
  } catch {
    // storage off: the tip comes back next time, which is harmless
  }
}

/** Show the tip? Mac app only, the space still runs here, not dismissed for it, and the run's note is P0's. */
export function shouldShowTip(o: {
  spaceId: string;
  moved: unknown;
  note: string | null | undefined;
  desktop?: boolean;
  store?: Store | null;
}): boolean {
  const desktop = o.desktop ?? inDesktopApp();
  if (!desktop || o.moved) return false;
  if (!isAwayNote(o.note)) return false;
  return !tipDismissed(o.spaceId, o.store === undefined ? defaultStore() : o.store);
}

/** The newest run whose note earns the tip (runs come newest first), or null. */
export function tipRunId<R extends { id: string; note?: string | null }>(runs: R[]): string | null {
  return runs.find((r) => isAwayNote(r.note))?.id ?? null;
}

// ---- The dialog's open state, shared by the menu, the tip and the app shell ----

export interface MoveDialogState {
  spaceId: string;
  /** From the tip: dismisses it for good. */
  from: 'menu' | 'tip' | 'reopen';
}

let dialog: MoveDialogState | null = null;
const listeners = new Set<() => void>();

export const moveDialog = {
  get: () => dialog,
  subscribe: (l: () => void) => {
    listeners.add(l);
    return () => listeners.delete(l);
  },
  open: (s: MoveDialogState) => {
    if (s.from === 'tip') dismissTip(s.spaceId);
    if (s.from !== 'reopen') markNewSeen('space-move');
    dialog = s;
    listeners.forEach((l) => l());
  },
  close: () => {
    dialog = null;
    listeners.forEach((l) => l());
  },
};

// ---- A move started here comes back when its space is opened, until its end was seen ----

const moveKey = (spaceId: string) => `kwant:move-seen:${spaceId}`;

/** Started a move: its end (Done or stopped) still has to be seen. */
export function rememberMove(spaceId: string, moveId: string, store: Store | null = defaultStore()): void {
  try {
    store?.setItem(moveKey(spaceId), moveId);
  } catch {
    // storage off: a live move still reopens; only an ended one won't
  }
}

/** The person saw the move's end (closed Done or the stopped screen). */
export function forgetMove(spaceId: string, store: Store | null = defaultStore()): void {
  try {
    store?.setItem(moveKey(spaceId), '');
  } catch {
    // nothing to do
  }
}

/** Open the dialog for this status when its space is opened? A live move always; an ended one only if this Mac
 * started it and its end wasn't seen yet. */
export function shouldReopen(spaceId: string, s: Pick<MoveStatus, 'state' | 'move_id'> | null, store: Store | null = defaultStore()): boolean {
  if (!s || s.state === 'none') return false;
  if (stepForState(s.state) === 3) return true;
  let unseen: string | null = null;
  try {
    unseen = store?.getItem(moveKey(spaceId)) ?? null;
  } catch {
    unseen = null;
  }
  return !!unseen && !!s.move_id && unseen === s.move_id;
}
