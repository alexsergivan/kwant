// kwant Life F2: what the Prep card draws, worked out from a PrepCard (spec.md §5.1), and its actions (§5.2).
// Pure helpers, so the card component stays layout only and the rules (no fact without a source) are testable.
import { PersonCancelledError, personFetch } from '../auth';
import type { LinePart, LifeKind, NotNowUntil, ParkedBody, PrepCard, PrepFact, PrepLine, PrepQuote, PrepState, PrepUncertain, StepState } from './prepTypes';

/** A fact has a source only when its signal_id is a non-empty string (plan §9: zero facts without a source). */
export const hasSource = (f: Pick<PrepFact, 'signal_id'> | Pick<PrepQuote, 'signal_id'> | null | undefined): boolean =>
  !!f && typeof f.signal_id === 'string' && f.signal_id.trim() !== '';

/** A line's parts ready to draw, or null when the line leans on a fact with no source (then the line is left off). */
export type LineBit =
  | { t: 'text'; text: string }
  | { t: 'fact'; text: string; strong: boolean; uncertain: boolean; sayUnsure?: boolean }
  /** F5: "check this link yourself" under an address that is not a link. */
  | { t: 'check'; text: string }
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
      out.push({ t: 'fact', text: f.value, strong: !!p.strong, uncertain: !!f.uncertain, sayUnsure: !!p.say_unsure });
    } else if (p && typeof p === 'object' && 'url' in p) {
      const f = byKey.get(p.url);
      if (!f || !hasSource(f)) return null;
      const u = outsideUrl(f);
      if (u.link) out.push({ t: 'link', text: u.text, href: u.link });
      else out.push({ t: 'text', text: u.text }, { t: 'check', text: 'check this link yourself' });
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

/**
 * F5: an address fact (sub.cancel_url) as the card shows it. A link to its page, named by its host, only when the
 * fact is sure (the server marks it uncertain unless the quote and the sender's DMARC pass and the host is the
 * sender's own, spec §13.3) and it is https/http. Otherwise the address as plain text, without the scheme.
 */
export function outsideUrl(f: Pick<PrepFact, 'value' | 'uncertain'>): { text: string; link: string | null } {
  const raw = String(f.value ?? '').trim();
  const bare = raw.replace(/^[a-z][a-z0-9+.-]*:\/\//i, '');
  if (f.uncertain || !/^https?:\/\//i.test(raw)) return { text: bare, link: null };
  try {
    const u = new URL(raw);
    if (u.username || u.password) return { text: bare, link: null };
    return { text: u.hostname, link: u.href };
  } catch {
    return { text: bare, link: null };
  }
}

/** F5: one fact from anywhere on the card, only when sourced. */
export function cardFact(card: PrepCard, key: string): PrepFact | null {
  for (const l of card.lines ?? []) for (const f of Array.isArray(l.facts) ? l.facts : []) if (f.key === key && hasSource(f)) return f;
  return null;
}

/** F5: a sure cancel page for the Cancel page button, or null (then there is no button). */
export function cancelPage(card: PrepCard): string | null {
  if (card.kind !== 'renewal') return null;
  const f = cardFact(card, 'sub.cancel_url');
  return f ? outsideUrl(f).link : null;
}

/**
 * F5: a return card asks "When did it arrive?" instead of showing a date when the return-by date is not computed
 * from two quoted values (spec §13.3: never guessed). Then the question and its date field are the whole card.
 */
export function asksArrival(card: PrepCard): boolean {
  if (card.kind !== 'return_by') return false;
  if ((card.uncertain ?? []).some((u) => u && u.input === 'date')) return true;
  const facts = (card.lines ?? []).flatMap((l) => (Array.isArray(l.facts) ? l.facts : []));
  return facts.some((f) => (f.key === 'order.return_by' || f.key === 'order.delivered_on') && (f.uncertain || !hasSource(f)));
}

/** F5: Walk there, Maps on foot (spec §13.3 maps.link walking). Only with a sourced pin in range; never from a guess. */
export function walkUrl(card: PrepCard): string | null {
  const a = cardFact(card, 'car.lat')?.value.trim() ?? '';
  const o = cardFact(card, 'car.lon')?.value.trim() ?? '';
  if (!a || !o) return null;
  const lat = Number(a);
  const lon = Number(o);
  if (!Number.isFinite(lat) || !Number.isFinite(lon) || Math.abs(lat) > 90 || Math.abs(lon) > 180) return null;
  return `https://www.google.com/maps/dir/?api=1&destination=${lat},${lon}&travelmode=walking`;
}

/** F5: the person's own Done, per kind (spec §13.3). kwant never cancels or returns anything itself. */
export const KIND_DONE: Partial<Record<LifeKind, string>> = {
  renewal: 'Cancelled it',
  return_by: 'Returned it',
  parked: 'Found my car',
};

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

const counted = (a: PrepCard['after_yes'] | undefined): string[] =>
  a ? [a.calendar ? plural(a.calendar, 'calendar item', 'calendar items') : '', a.reminders ? plural(a.reminders, 'reminder', 'reminders') : '', a.pockets ? plural(a.pockets, 'note', 'notes') : ''].filter(Boolean) : [];
const andList = (bits: string[]): string => (bits.length < 2 ? (bits[0] ?? '') : `${bits.slice(0, -1).join(', ')} and ${bits[bits.length - 1]}`);

/** "After your yes: 6 calendar items and 3 reminders. Nothing is sent or bought." from after_yes counts (never computed anew). */
export function afterYesText(a: PrepCard['after_yes'] | undefined): { what: string; safe: string } {
  const c = a ?? { calendar: 0, reminders: 0, pockets: 0, sends: 0, spends: 0 };
  const what = andList(counted(a)) || 'nothing changes yet';
  const safe =
    c.sends || c.spends
      ? `${[c.sends ? plural(c.sends, 'thing asks', 'things ask') : '', c.spends ? plural(c.spends, 'purchase asks', 'purchases ask') : ''].filter(Boolean).join(', ')} you first.`
      : 'Nothing is sent or bought.';
  return { what, safe };
}

/** Short lines after the yes ("6 calendar items and 3 reminders"). */
export function acceptedCounts(a: PrepCard['after_yes'] | undefined): string {
  return andList(counted(a));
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
  renewal: 'accent',
  return_by: 'working',
  parked: 'ok',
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

/** The server's Moment states as the card's. One this app doesn't know has no buttons to offer, so it isn't on Today. */
const STATES: Record<string, PrepState> = {
  noticed: 'noticed',
  preparing: 'preparing',
  ready: 'ready',
  needs_you: 'ready', // the card's `needs` says what's missing
  accepted: 'accepted',
  doing: 'doing',
  done: 'done',
  snoozed: 'snoozed',
  never: 'never',
};
/** The server's step states (life_steps.state) as the card's own. */
const STEPS: Record<string, StepState> = { pending: 'todo', running: 'now', doing: 'now', undone: 'todo' };

/**
 * The server's card as the Prep card reads it: `changed` comes as words plus `changed_receipt_id`, a line's icon as
 * `line_icon`, its plain words as `text`, a chip with no space before it, and states under the server's own names. A line
 * the person left out isn't on the card anymore. A card already in our shape stays as it is.
 */
export function cardFrom(raw: object): PrepCard {
  const c = raw as Omit<PrepCard, 'changed' | 'state'> & { state?: string; changed?: PrepCard['changed'] | string; changed_receipt_id?: string | null };
  const changed = typeof c.changed === 'string' ? (c.changed.trim() ? { text: c.changed, receipt_id: c.changed_receipt_id ?? undefined } : null) : (c.changed ?? null);
  const list = (Array.isArray(c.lines) ? c.lines : []) as (Omit<PrepLine, 'state'> & { state: string; line_icon?: string; text?: string })[];
  const lines = list.filter((l) => l.state !== 'left_out').map((line) => {
    const l = { ...line, state: STEPS[line.state] ?? (line.state as StepState) };
    const spaced = (p: LinePart, i: number, all: LinePart[]): LinePart[] => {
      const before = all[i - 1];
      return p && typeof p === 'object' && 'pill' in p && i > 0 && !(typeof before === 'string' && /\s$/.test(before)) ? [' ', p] : [p];
    };
    // The plain words carry fact values too, so a line that leans on an unsourced fact gets no label from them.
    const label = l.label ?? (lineBits(l) ? l.text || undefined : undefined);
    return { ...l, icon: l.icon ?? l.line_icon, label, parts: Array.isArray(l.parts) ? l.parts.flatMap(spaced) : l.parts };
  });
  // An older server sends no state: Today lists only cards that wait.
  return { ...c, state: c.state === undefined ? 'ready' : (STATES[c.state] ?? 'gone'), changed, lines };
}

/** The questions a card still waits on that are answered with a tap or a few words. */
export const openQuestions = (card: PrepCard): PrepUncertain[] => (card.uncertain ?? []).filter((u) => u && Array.isArray(u.options) && u.options.length > 0);

/** "Which one is right: 14:05 or 14:55?" The server's own question; without one, the same words from its options. */
export function questionText(u: PrepUncertain): string {
  if (u.question?.trim()) return u.question.trim();
  const o = u.options;
  return o.length === 1 ? `Is ${o[0]} right?` : `Which one is right: ${o.slice(0, -1).join(', ')} or ${o[o.length - 1]}?`;
}

async function call(method: string, url: string, body?: unknown, opts: CallOptions = {}): Promise<PrepCard | null> {
  // `body` undefined sends no body at all (POST /done takes none, spec §13.3).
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
  if (res.ok) return data && typeof data === 'object' && 'moment_id' in data ? cardFrom(data) : null;
  const d = data && typeof data === 'object' ? (data as Record<string, unknown>) : {};
  if (res.status === 409) {
    const v = typeof d.current_version === 'number' ? d.current_version : null;
    // "state": the card is past the point where this can be done, and the server says why in its own words.
    const why = d.code === 'state' && typeof d.error === 'string' ? d.error.trim() : '';
    throw new LifeError(409, why || 'This card changed while you looked. Here is the new one.', v);
  }
  throw new LifeError(res.status, typeof d.error === 'string' && d.error ? d.error : 'That didn’t work. Nothing changed.');
}

const idOk = (id: string) => {
  if (!SAFE_ID.test(id)) throw new LifeError(400, 'That card can’t be changed here.');
  return id;
};

export const lifeApi = {
  /** The card as the server has it now. */
  read: (id: string) => call('GET', `/api/life/moments/${idOk(id)}`),
  accept: (id: string, version: number, leftOut: string[], opts?: CallOptions) =>
    call('POST', `/api/life/moments/${idOk(id)}/accept`, { version, left_out: leftOut }, opts),
  change: (id: string, text: string) => call('POST', `/api/life/moments/${idOk(id)}/change`, { text }),
  notNow: (id: string, until: NotNowUntil, opts?: CallOptions) => call('POST', `/api/life/moments/${idOk(id)}/not-now`, { until }, opts),
  fact: (id: string, key: string, value: string) => call('PATCH', `/api/life/moments/${idOk(id)}/facts`, { key, value }),
  done: (id: string) => call('POST', `/api/life/moments/${idOk(id)}/done`),
  /** I parked here (spec §13.3): person-only; the server makes it `accepted` at once. */
  parked: (body: ParkedBody) => call('POST', '/api/life/parked', body),
  undo: (receiptId: string) => call('POST', `/api/life/receipts/${idOk(receiptId)}/undo`, {}),
};
