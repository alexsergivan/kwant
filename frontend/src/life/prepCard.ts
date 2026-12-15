// kwant Life F2: what the Prep card draws, worked out from a PrepCard (spec.md §5.1), and its actions (§5.2).
// Pure helpers, so the card component stays layout only and the rules (no fact without a source) are testable.
import { PersonCancelledError, personFetch } from '../auth';
import type { LinePart, LifeKind, NotNowUntil, PrepCard, PrepFact, PrepLine, PrepQuote } from './prepTypes';

/** A fact has a source only when its signal_id is a non-empty string (plan §9: zero facts without a source). */
export const hasSource = (f: Pick<PrepFact, 'signal_id'> | Pick<PrepQuote, 'signal_id'> | null | undefined): boolean =>
  !!f && typeof f.signal_id === 'string' && f.signal_id.trim() !== '';

/** A line's parts ready to draw, or null when the line leans on a fact with no source (then the line is left off). */
export type LineBit =
  | { t: 'text'; text: string }
  | { t: 'fact'; text: string; strong: boolean; uncertain: boolean }
  | { t: 'ok'; text: string }
  | { t: 'pill'; text: string; tone: string }
  | { t: 'link'; text: string; href: string };

const SAFE_HREF = /^(https?:|mailto:|geo:|maps:)/i;

export function lineBits(line: PrepLine): LineBit[] | null {
  const facts = Array.isArray(line.facts) ? line.facts : [];
  const byKey = new Map(facts.map((f) => [f.key, f] as const));
  // Any unsourced fact on the line takes the whole line off: half a line about an unsourced hotel still claims it.
  if (facts.some((f) => !hasSource(f))) return null;
  const parts: LinePart[] | undefined = Array.isArray(line.parts) ? line.parts : undefined;
  if (!parts) {
    if (!facts.length) return null;
    return facts.map((f, i) => ({ t: 'fact', text: (i ? ', ' : '') + f.value, strong: false, uncertain: !!f.uncertain }) as LineBit);
  }
  const out: LineBit[] = [];
  for (const p of parts) {
    if (typeof p === 'string') out.push({ t: 'text', text: p });
    else if (p && typeof p === 'object' && 'fact' in p) {
      const f = byKey.get(p.fact);
      if (!f || !hasSource(f)) return null;
      out.push({ t: 'fact', text: f.value, strong: !!p.strong, uncertain: !!f.uncertain });
    } else if (p && typeof p === 'object' && 'ok' in p) out.push({ t: 'ok', text: String(p.ok) });
    else if (p && typeof p === 'object' && 'pill' in p) out.push({ t: 'pill', text: String(p.pill), tone: p.tone ?? 'draft' });
    else if (p && typeof p === 'object' && 'link' in p) {
      // Only plain outside links; anything else (javascript:, data:) is drawn as text.
      if (typeof p.href === 'string' && SAFE_HREF.test(p.href)) out.push({ t: 'link', text: String(p.link), href: p.href });
      else out.push({ t: 'text', text: String(p.link) });
    }
  }
  return out;
}

/** The text of a line, for labels and the step list. */
export const lineText = (line: PrepLine): string => {
  const bits = lineBits(line);
  return bits ? bits.map((b) => b.text).join('').trim() : '';
};

/** Lines the card may show: every fact on them has a source. */
export const shownLines = (card: PrepCard): PrepLine[] => (card.lines ?? []).filter((l) => lineBits(l) !== null);

/** Quotes kept only when sourced (a quote with an explicit empty signal_id is dropped; one without the field is kwant's own). */
export const shownQuotes = (qs: PrepQuote[] | undefined): PrepQuote[] =>
  (qs ?? []).filter((q) => q && typeof q.text === 'string' && (q.signal_id === undefined || hasSource(q)));

const plural = (n: number, one: string, many: string) => `${n} ${n === 1 ? one : many}`;

/** "After your yes: 6 calendar items and 3 reminders. Nothing is sent or bought." from after_yes counts (never computed anew). */
export function afterYesText(a: PrepCard['after_yes'] | undefined): { what: string; safe: string } {
  const c = a ?? { calendar: 0, reminders: 0, pockets: 0, sends: 0, spends: 0 };
  const bits: string[] = [];
  if (c.calendar) bits.push(plural(c.calendar, 'calendar item', 'calendar items'));
  if (c.reminders) bits.push(plural(c.reminders, 'reminder', 'reminders'));
  if (c.pockets) bits.push(plural(c.pockets, 'note', 'notes'));
  const what = bits.length === 0 ? 'nothing changes yet' : bits.length === 1 ? bits[0] : `${bits.slice(0, -1).join(', ')} and ${bits[bits.length - 1]}`;
  const safe =
    c.sends || c.spends
      ? `${[c.sends ? plural(c.sends, 'thing asks', 'things ask') : '', c.spends ? plural(c.spends, 'purchase asks', 'purchases ask') : ''].filter(Boolean).join(', ')} you first.`
      : 'Nothing is sent or bought.';
  return { what, safe };
}

/** Short lines after the yes ("6 calendar items, 3 reminders"). */
export function acceptedCounts(a: PrepCard['after_yes'] | undefined): string {
  const c = a ?? { calendar: 0, reminders: 0, pockets: 0, sends: 0, spends: 0 };
  return [c.calendar && plural(c.calendar, 'calendar item', 'calendar items'), c.reminders && plural(c.reminders, 'reminder', 'reminders'), c.pockets && plural(c.pockets, 'note', 'notes')]
    .filter(Boolean)
    .join(', ');
}

/** What "Never" turns off, per kind (the Not now menu and the Why sheet). */
export const KIND_NEVER: Record<LifeKind, string> = {
  trip: 'Never prepare trips',
  birthday_mine: 'Never prepare my birthday',
  birthday_theirs: 'Never prepare birthdays',
  appointment: 'Never prepare appointments',
  renewal: 'Never prepare renewals',
  return_by: 'Never prepare returns',
  parked: 'Never prepare parking',
};

/** The kind's tile tone (design.md: t-trip working, t-bday bad, t-appt ok, t-gift warn). */
export const KIND_TONE: Record<LifeKind, 'working' | 'bad' | 'ok' | 'warn' | 'accent'> = {
  trip: 'working',
  birthday_mine: 'bad',
  birthday_theirs: 'bad',
  appointment: 'ok',
  renewal: 'warn',
  return_by: 'warn',
  parked: 'accent',
};

/** A plain word for the kind, used in labels ("Trip card"). */
export const KIND_WORD: Record<LifeKind, string> = {
  trip: 'Trip',
  birthday_mine: 'Birthday',
  birthday_theirs: 'Birthday',
  appointment: 'Appointment',
  renewal: 'Renewal',
  return_by: 'Return',
  parked: 'Parking',
};

/** The helper's avatar role when the card doesn't say (design.md: Nomad research, Confetti designer, Tempo tech_lead). */
export const KIND_HELPER: Record<LifeKind, { name: string; role: string }> = {
  trip: { name: 'Nomad', role: 'research' },
  birthday_mine: { name: 'Confetti', role: 'designer' },
  birthday_theirs: { name: 'Confetti', role: 'designer' },
  appointment: { name: 'Tempo', role: 'tech_lead' },
  renewal: { name: 'Tempo', role: 'tech_lead' },
  return_by: { name: 'Tempo', role: 'tech_lead' },
  parked: { name: 'Tempo', role: 'tech_lead' },
};

/** Valid ids for action paths (spec §5.2). Anything else is never put into a URL. */
export const SAFE_ID = /^[a-z0-9_-]{1,64}$/;

export class LifeError extends Error {
  constructor(
    readonly status: number,
    message: string,
    /** 409: the version the server has now. */
    readonly currentVersion: number | null = null,
  ) {
    super(message);
  }
}

/** Browsers refuse a keepalive request whose body is over 64 KB; stay well under it. */
const KEEPALIVE_MAX = 60_000;

export interface CallOptions {
  /** The page is hiding or closing: let the request outlive it (a held action sent on pagehide). */
  keepalive?: boolean;
}

async function call(method: string, url: string, body?: unknown, opts: CallOptions = {}): Promise<PrepCard | null> {
  let res: Response;
  try {
    const json = body === undefined ? undefined : JSON.stringify(body);
    res = await personFetch(url, {
      method,
      cache: 'no-store',
      headers: json === undefined ? undefined : { 'Content-Type': 'application/json' },
      body: json,
      ...(opts.keepalive && (json?.length ?? 0) < KEEPALIVE_MAX ? { keepalive: true } : {}),
    });
  } catch (e) {
    if (e instanceof PersonCancelledError) throw new LifeError(401, e.message);
    throw new LifeError(0, 'kwant didn’t answer. Nothing changed.');
  }
  const data = await res.json().catch(() => null);
  if (res.ok) return data && typeof data === 'object' && 'moment_id' in data ? (data as PrepCard) : null;
  const d = data && typeof data === 'object' ? (data as Record<string, unknown>) : {};
  if (res.status === 409) {
    const v = typeof d.current_version === 'number' ? d.current_version : null;
    throw new LifeError(409, 'This card changed while you looked. Here is the new one.', v);
  }
  throw new LifeError(res.status, typeof d.error === 'string' && d.error ? d.error : 'That didn’t work. Nothing changed.');
}

const idOk = (id: string) => {
  if (!SAFE_ID.test(id)) throw new LifeError(400, 'That card can’t be changed here.');
  return id;
};

export const lifeApi = {
  accept: (id: string, version: number, leftOut: string[], opts?: CallOptions) =>
    call('POST', `/api/life/moments/${idOk(id)}/accept`, { version, left_out: leftOut }, opts),
  change: (id: string, text: string) => call('POST', `/api/life/moments/${idOk(id)}/change`, { text }),
  notNow: (id: string, until: NotNowUntil, opts?: CallOptions) => call('POST', `/api/life/moments/${idOk(id)}/not-now`, { until }, opts),
  fact: (id: string, key: string, value: string) => call('PATCH', `/api/life/moments/${idOk(id)}/facts`, { key, value }),
  done: (id: string) => call('POST', `/api/life/moments/${idOk(id)}/done`, {}),
  undo: (receiptId: string) => call('POST', `/api/life/receipts/${idOk(receiptId)}/undo`, {}),
};
