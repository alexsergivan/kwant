/**
 * cb1b memory-tidy-card: the client for Vega's nightly memory tidy (#1772) and the words the card uses.
 * API: autonomy/memory-tidy-while-idle/impl.md, "What the card needs from the API". Design:
 * autonomy/memory-tidy-card/design.md. Every sentence the server sends (a skipped tidy, a refused Undo, a failed
 * run) is shown as the server wrote it; only its first letter and its full stop are added here.
 */

export interface TidyNote {
  id: string;
  text: string;
}

export interface TidyMerged {
  kept_id: string;
  removed_ids: string[];
  text: string;
  before: TidyNote[];
}

export interface TidyRemoved extends TidyNote {
  why: string;
}

export interface TidyDisagreeSide extends TidyNote {
  fact_id?: string;
  /** Not sent by #1772; MemoryPanel's You/Bot badge shows only when it is. */
  source?: 'user' | 'agent';
}

export interface TidyDisagreeing {
  a: TidyDisagreeSide;
  b: TidyDisagreeSide;
  why: string;
  dispute_id?: string | null;
}

export type TidyStatus = 'applied' | 'rejected' | 'failed' | 'undone';

export interface TidyRun {
  id: string;
  kwant_id: string;
  trigger: 'night' | 'now' | string;
  status: TidyStatus | string;
  error: string | null;
  memories_before: number;
  memories_after: number;
  changes: { merged?: TidyMerged[]; removed?: TidyRemoved[]; disagreeing?: TidyDisagreeing[] };
  started_at: string;
  finished_at: string | null;
  undone_at: string | null;
  can_undo: boolean;
}

export interface TidyState {
  enabled: boolean;
  min_memories: number;
  memories: number;
  running: boolean;
  runs: TidyRun[];
}

export type TidySkip = 'off' | 'busy' | 'no_budget' | 'too_few' | 'nothing_new' | 'running';

/** What a POST answered: ok, or the status and the server's own sentence (and `skipped` on a refused run). */
export type TidyAnswer = { ok: true } | { ok: false; status: number; error: string | null; skipped?: TidySkip | string };

const enc = encodeURIComponent;

async function post(url: string): Promise<TidyAnswer> {
  let res: Response;
  try {
    res = await fetch(url, { method: 'POST' });
  } catch {
    return { ok: false, status: 0, error: null };
  }
  if (res.ok) return { ok: true };
  let error: string | null = null;
  let skipped: string | undefined;
  try {
    const data = await res.json();
    if (data && typeof data.error === 'string' && data.error) error = data.error;
    if (data && typeof data.skipped === 'string') skipped = data.skipped;
  } catch {
    // no JSON body
  }
  return { ok: false, status: res.status, error, skipped };
}

/** Accepts only the shape impl.md promises; anything else (an older server, a 403, HTML) is null, and the card hides. */
export function parseTidyState(data: unknown): TidyState | null {
  if (!data || typeof data !== 'object') return null;
  const d = data as Record<string, unknown>;
  if (typeof d.enabled !== 'boolean' || typeof d.memories !== 'number' || typeof d.min_memories !== 'number' || !Array.isArray(d.runs)) return null;
  const runs = d.runs.filter(
    (r): r is TidyRun =>
      !!r &&
      typeof r === 'object' &&
      typeof (r as TidyRun).id === 'string' &&
      typeof (r as TidyRun).status === 'string' &&
      typeof (r as TidyRun).memories_before === 'number' &&
      typeof (r as TidyRun).memories_after === 'number',
  );
  return {
    enabled: d.enabled,
    min_memories: d.min_memories,
    memories: d.memories,
    running: d.running === true,
    runs: runs.map((r) => ({ ...r, changes: r.changes && typeof r.changes === 'object' ? r.changes : {} })),
  };
}

export const memoryTidyApi = {
  /** null on any refusal or error: the card then draws nothing and the Memory tab is as before. */
  get: async (kwantId: string): Promise<TidyState | null> => {
    try {
      const res = await fetch(`/api/kwants/${enc(kwantId)}/memory-tidy`);
      if (!res.ok) return null;
      return parseTidyState(await res.json());
    } catch {
      return null;
    }
  },
  run: (kwantId: string) => post(`/api/kwants/${enc(kwantId)}/memory-tidy/run`),
  undo: (kwantId: string, runId: string) => post(`/api/kwants/${enc(kwantId)}/memory-tidy/${enc(runId)}/undo`),
};

export const listOf = <K extends keyof TidyRun['changes']>(run: TidyRun, k: K): NonNullable<TidyRun['changes'][K]> =>
  (Array.isArray(run.changes?.[k]) ? run.changes[k] : []) as NonNullable<TidyRun['changes'][K]>;

/** What the card draws (design.md, "Where it goes"). */
export type TidyDraw = 'nothing' | 'quiet' | 'card';
export function tidyDraw(s: TidyState | null): TidyDraw {
  if (!s) return 'nothing';
  if (s.runs.length > 0) return 'card';
  if (s.running) return 'quiet';
  return s.enabled && s.memories >= s.min_memories ? 'quiet' : 'nothing';
}

export type TidyLook = 'applied' | 'undone' | 'failed';
export function tidyLook(run: TidyRun): TidyLook {
  if (run.status === 'undone') return 'undone';
  if (run.status === 'applied') return 'applied';
  return 'failed';
}

const at = (iso: string | null | undefined): Date | null => {
  if (!iso) return null;
  const d = new Date(iso);
  return Number.isNaN(d.getTime()) ? null : d;
};

const sameDay = (a: Date, b: Date) => a.getFullYear() === b.getFullYear() && a.getMonth() === b.getMonth() && a.getDate() === b.getDate();

/** `last night` (yesterday from 18:00 or today before 06:00), `today` (later today), else `on Dec 7`; local time. */
export type TidyWhen = { kind: 'night' } | { kind: 'today' } | { kind: 'day'; day: string };
export function tidyWhen(iso: string | null | undefined, now: Date = new Date()): TidyWhen {
  const d = at(iso);
  if (!d) return { kind: 'today' };
  const yesterday = new Date(now.getFullYear(), now.getMonth(), now.getDate() - 1);
  if (sameDay(d, now)) return d.getHours() < 6 ? { kind: 'night' } : { kind: 'today' };
  if (sameDay(d, yesterday) && d.getHours() >= 18) return { kind: 'night' };
  return { kind: 'day', day: d.toLocaleDateString('en-US', { month: 'short', day: 'numeric' }) };
}

/** "last night" / "today" / "on Dec 7", after a title. */
export const whenWords = (w: TidyWhen) => (w.kind === 'night' ? 'last night' : w.kind === 'today' ? 'today' : `on ${w.day}`);

/** "Last night’s tidy" / "Today’s tidy" / "The tidy on Dec 7", at the start of a sentence. */
export const whenTidy = (w: TidyWhen) => (w.kind === 'night' ? 'Last night’s tidy' : w.kind === 'today' ? 'Today’s tidy' : `The tidy on ${w.day}`);

/** "last night’s tidy" / "today’s tidy" / "the tidy from Dec 7", inside a question. */
export const whenTidyInline = (w: TidyWhen) => (w.kind === 'night' ? 'last night’s tidy' : w.kind === 'today' ? 'today’s tidy' : `the tidy from ${w.day}`);

/** `3:04 AM`, local. */
export function clock(iso: string | null | undefined): string {
  const d = at(iso);
  return d ? d.toLocaleTimeString('en-US', { hour: 'numeric', minute: '2-digit' }) : '';
}

/** `Dec 7, 3:02 AM`, local. */
export function dayClock(iso: string | null | undefined): string {
  const d = at(iso);
  return d ? `${d.toLocaleDateString('en-US', { month: 'short', day: 'numeric' })}, ${clock(iso)}` : '';
}

/** The server's sentence as a sentence: first letter up, a full stop when it has none. Words unchanged. */
export function asSentence(s: string): string {
  const t = s.trim();
  if (!t) return t;
  const up = t.charAt(0).toUpperCase() + t.slice(1);
  return /[.!?…]$/.test(up) ? up : `${up}.`;
}

/** A failed run's summary: the server's reason, then ", so nothing changed." unless it already says so. */
export function failedSummary(error: string | null | undefined): string {
  const t = (error ?? '').trim().replace(/[.\s]+$/, '');
  if (!t) return 'Nothing changed.';
  if (/nothing (changed|was)/i.test(t)) return asSentence(t);
  return asSentence(`${t}, so nothing changed`);
}

/** An older failed run's row: `Didn’t run: {error}. Nothing changed.` */
export function failedRow(error: string | null | undefined): string {
  const t = (error ?? '').trim().replace(/[.\s]+$/, '');
  if (!t) return 'Didn’t run. Nothing changed.';
  return /nothing (changed|was)/i.test(t) ? `Didn’t run: ${t}.` : `Didn’t run: ${t}. Nothing changed.`;
}

/** A refused Undo names the note as `(id)`; the id when it is one of the notes the bot has now. */
export function noteNamedIn(sentence: string | null | undefined, ids: ReadonlySet<string>): string | null {
  if (!sentence) return null;
  for (const m of sentence.matchAll(/\(([^()\s]+)\)/g)) if (ids.has(m[1])) return m[1];
  return null;
}

export const COULDNT_START = 'Couldn’t start the tidy. Try again in a moment.';
export const POLL_MS = 3000;

/** After "Decide in the Truth Ledger": once the board shows the dispute, bring it to the middle and glow it once. */
export function scrollToDispute(disputeId: string, timeoutMs = 6000): () => void {
  const sel = `[data-dispute="${CSS.escape(disputeId)}"]`;
  const started = Date.now();
  let timer: ReturnType<typeof setTimeout> | null = null;
  const tick = () => {
    const el = document.querySelector<HTMLElement>(sel);
    if (el) {
      el.scrollIntoView({ block: 'center' });
      // The bot dialog just closed, so focus would fall to body: land keyboard and screen-reader users here.
      if (!el.hasAttribute('tabindex')) el.setAttribute('tabindex', '-1');
      el.focus({ preventScroll: true });
      el.classList.add('kw-flash');
      setTimeout(() => el.classList.remove('kw-flash'), 2400);
      timer = null;
      return;
    }
    if (Date.now() - started < timeoutMs) timer = setTimeout(tick, 120);
  };
  timer = setTimeout(tick, 0);
  return () => {
    if (timer) clearTimeout(timer);
  };
}
