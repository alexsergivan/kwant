// one-ask-one-reply (#1808, #1809; Mira's D1 in autonomy/ux-polish-1818/design.md). Pure helpers, the components only draw them.
// F1: several bots working in one chat get one row each, keyed by turn id (not one speaker per chat).
// F2: a reply kwant's delivery check continued folds under the reply it continues.
// F3: a "[check]" mark in a reply is drawn as a small "Guess · check this" chip.
import type { LiveActivity } from './activity';
import type { TrackedTurn, TurnMap } from './threads';
import { turnsIn } from './threads';
import { waitingOn, workingLabel } from './workingStrip';
import { botsNamed } from './atNames';

// ---------------------------------------------------------------------------
// F1: one row per running bot

export interface WorkingRow {
  turnId: string;
  kwantId: string;
  name: string;
  /** What follows the name: "is reading producthunt.com", "is waiting in line". The strip's own words. */
  doing: string;
  queued: boolean;
  /** The person's words that started it, when the chat shows them; null when it can't be told. */
  ask: string | null;
  /** When the turn started (server time when known), ms. */
  startedAt: number;
  /** Its live steps, for the row opened in place. */
  live: LiveActivity | null;
}

/** Up to this many rows show; the rest wait behind "Show N more". */
export const WORKING_ROWS_SHOWN = 4;

interface AskSource {
  sender_role: string;
  text: string;
  created_at?: string | null;
}

/**
 * The person's message a bot's turn answers, for the row's quote: the newest message of the person's that names the
 * bot (@Name), sent no later than the turn started (5 s of clock slack). Null when none does: no guessing who asked.
 */
export function askOf(messages: readonly AskSource[], name: string, startedAt: number): string | null {
  if (!name) return null;
  const tag = new RegExp(`@${name.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')}(?![\\w-])`, 'gi');
  for (let i = messages.length - 1; i >= 0; i--) {
    const m = messages[i];
    if (m.sender_role !== 'user') continue;
    const [found] = botsNamed(m.text, [name], tag, /\w/);
    if (!found) continue;
    const at = Date.parse(m.created_at ?? '');
    if (Number.isFinite(at) && at > startedAt + 5_000) continue;
    const words = (m.text.slice(0, found.start) + m.text.slice(found.end)).replace(/\s+/g, ' ').trim();
    return words || null;
  }
  return null;
}

/**
 * The open chat's working rows, oldest first (the order they started in). Left out: a decide-first consult (its own
 * line says that), and a turn waiting for the person (a question, a browser or Tools step, an approval), which
 * WorkingStrip's one "needs you" line already says, so it is said once.
 */
export function workingRows(
  turns: TurnMap,
  activity: Readonly<Record<string, LiveActivity | undefined>>,
  ctx: string,
  opts: {
    nameOf: (kwantId: string) => string | undefined;
    awaiting?: ReadonlySet<string>;
    messages?: readonly AskSource[];
    now?: number;
  },
): WorkingRow[] {
  const now = opts.now ?? Date.now();
  const rows: WorkingRow[] = [];
  for (const t of turnsIn(turns, ctx) as TrackedTurn[]) {
    if (t.purpose === 'decide') continue;
    if (opts.awaiting?.has(t.turn_id)) continue;
    const queued = t.state === 'queued';
    const live = activity[t.turn_id] ?? null;
    if (!queued && waitingOn({ live }) === 'approval') continue;
    const name = opts.nameOf(t.kwant_id) ?? '';
    const since = Date.parse(t.since ?? '');
    const startedAt = Number.isFinite(since) ? since : now;
    rows.push({
      turnId: t.turn_id,
      kwantId: t.kwant_id,
      name,
      doing: `is ${workingLabel({ live, queued })}`,
      queued,
      ask: opts.messages ? askOf(opts.messages, name, startedAt) : null,
      startedAt,
      live,
    });
  }
  return rows;
}

/** The group card only takes over with 2 or more; one bot keeps its own working scene (D1). */
export const showsGroup = (rows: readonly WorkingRow[] | null | undefined): rows is WorkingRow[] => (rows?.length ?? 0) >= 2;

// ---------------------------------------------------------------------------
// F2: a continuation folds under the reply it continues

export interface Continuation {
  /** The first reply's message id. */
  of: string;
  /** Why kwant's check asked for more, when the server says. */
  reason: string | null;
}

/**
 * A message's continuation tag: `meta.continues` (the one-ask-one-reply server part, S2), or `continuation_of`
 * (the name in Mira's design). A string id only; anything else is not a continuation.
 */
export function continuationOf(meta: string | null | undefined): Continuation | null {
  if (!meta) return null;
  let o: unknown;
  try {
    o = JSON.parse(meta);
  } catch {
    return null;
  }
  if (!o || typeof o !== 'object') return null;
  const r = o as Record<string, unknown>;
  const of = typeof r.continues === 'string' && r.continues ? r.continues : typeof r.continuation_of === 'string' && r.continuation_of ? r.continuation_of : null;
  if (!of) return null;
  const reason = typeof r.continue_reason === 'string' && r.continue_reason.trim() ? r.continue_reason.trim() : null;
  return { of, reason };
}

/**
 * Takes continuations out of the list and hangs them on the reply they continue (in order). A continuation whose first
 * reply isn't in the list (not loaded, or deleted) stays where it is, as a normal reply with the same head line.
 */
export function foldContinuations<M extends { id: string; sender_role: string; meta?: string | null }>(
  messages: readonly M[],
): { list: M[]; under: Map<string, M[]>; loose: Set<string> } {
  const ids = new Set(messages.map((m) => m.id));
  const under = new Map<string, M[]>();
  const loose = new Set<string>();
  const list: M[] = [];
  for (const m of messages) {
    const c = m.sender_role === 'kwant' ? continuationOf(m.meta) : null;
    if (!c) {
      list.push(m);
      continue;
    }
    // A chain (a continuation of a continuation) lands on the first reply.
    let root = c.of;
    for (let hops = 0; hops < 5; hops++) {
      const parent = messages.find((x) => x.id === root);
      const up = parent && parent.sender_role === 'kwant' ? continuationOf(parent.meta) : null;
      if (!up || !ids.has(up.of)) break;
      root = up.of;
    }
    if (ids.has(root) && root !== m.id) {
      under.set(root, [...(under.get(root) ?? []), m]);
    } else {
      loose.add(m.id);
      list.push(m);
    }
  }
  return { list, under, loose };
}

// ---------------------------------------------------------------------------
// F3: "[check]" as a chip

export const GUESS_TITLE = 'Writer marked this as a guess. Check it before you use it.';

const CHECK = /\s?\[check\]/gi;

/** Splits a text run on "[check]": strings and `null` where a chip goes (the space before the mark goes with it). */
export function splitGuess(text: string): (string | null)[] {
  if (!/\[check\]/i.test(text)) return [text];
  const out: (string | null)[] = [];
  let last = 0;
  for (const m of text.matchAll(CHECK)) {
    const at = m.index ?? 0;
    if (at > last) out.push(text.slice(last, at));
    out.push(null);
    last = at + m[0].length;
  }
  if (last < text.length) out.push(text.slice(last));
  return out;
}

// ---------------------------------------------------------------------------
// F1 Stop: one row's Stop ends only that turn. The server's cancel_chat matches turn_id first.

export const STOP_TURN_URL = '/api/chat/cancel';

/** The request a row's Stop sends: exactly `{ turn_id }`, nothing that could widen it to the whole chat. */
export function stopTurnRequest(turnId: string): { url: string; init: { method: 'POST'; headers: Record<string, string>; body: string } } {
  return {
    url: STOP_TURN_URL,
    init: { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify({ turn_id: turnId }) },
  };
}

type FetchLike = (url: string, init: { method: string; headers: Record<string, string>; body: string }) => Promise<{ ok: boolean; status: number }>;

/** Sends one row's Stop; throws on a failed request so the caller can clear "Stopping…" and say it once. */
export async function cancelTurn(turnId: string, fetchImpl: FetchLike): Promise<void> {
  const { url, init } = stopTurnRequest(turnId);
  const res = await fetchImpl(url, init);
  if (!res.ok) throw new Error(`HTTP ${res.status}`);
}

/** "Stop all N": the listed rows not already stopping, in list order. */
export function stopAllTargets(rows: readonly WorkingRow[], stopping?: ReadonlySet<string>): WorkingRow[] {
  return rows.filter((r) => !stopping?.has(r.turnId));
}
