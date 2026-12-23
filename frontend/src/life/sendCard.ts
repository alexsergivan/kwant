// kwant Life G1o (onboarding spec §5.7.5): the draft a Prep card can send, as `GET /api/life/sends/:id` answers it,
// the calls behind Send, Undo and Back to draft, and the words around them. Everything in a draft comes from outside, so
// it is read strictly here (a half-read draft is no draft, never one with an address missing) and drawn as plain text.
import { PersonCancelledError, personFetch } from '../auth';
import { SAFE_ID } from './prepCard';
import type { PrepCard } from './prepTypes';

export type SendState = 'draft' | 'held' | 'sending' | 'sent' | 'failed' | 'unknown' | 'expired' | 'cancelled';
/** life_sends.kind on the server. (`email.send` is the playbook's word for the step, never a draft's kind.) */
export type SendKind = 'email.new' | 'email.reply' | 'calendar.invite';

export interface SendEvent {
  title: string;
  start: string;
  end: string;
  tz: string | null;
  place: string | null;
  guests: string[];
}

export interface SendView {
  id: string;
  kind: SendKind;
  state: SendState;
  /** What the person said yes to: sent back with the Send tap, so another text can never go out on this tap. */
  hash: string;
  to: string[];
  cc: string[];
  subject: string;
  body: string;
  event: SendEvent | null;
  recipients: { addr: string; new_to_you: boolean }[];
  /** How many addresses the server left out. It never says which. */
  dropped: number;
  route: 'gmail' | 'calendar' | 'none';
  send_at: string | null;
  result: string | null;
  check_sent_first: boolean;
}

const STATES: readonly string[] = ['draft', 'held', 'sending', 'sent', 'failed', 'unknown', 'expired', 'cancelled'];
const KINDS: readonly string[] = ['email.new', 'email.reply', 'calendar.invite'];

const obj = (x: unknown): Record<string, unknown> | null => (x && typeof x === 'object' && !Array.isArray(x) ? (x as Record<string, unknown>) : null);
const addrs = (x: unknown): string[] | null => (Array.isArray(x) && x.every((a) => typeof a === 'string' && a.trim() !== '') ? (x as string[]) : null);
const str = (x: unknown): string | null => (typeof x === 'string' ? x : null);

/** The draft, or null when any part of it can't be read: then the card shows no Send at all. */
export function parseSend(raw: unknown): SendView | null {
  const r = obj(raw);
  if (!r) return null;
  const to = addrs(r.to);
  const cc = addrs(r.cc);
  const id = str(r.id);
  const hash = str(r.hash);
  const subject = str(r.subject);
  const body = str(r.body);
  if (!to || !cc || !id || !SAFE_ID.test(id) || !hash || subject === null || body === null) return null;
  if (!KINDS.includes(r.kind as string) || !STATES.includes(r.state as string)) return null;
  let event: SendEvent | null = null;
  if (r.kind === 'calendar.invite') {
    const e = obj(r.event);
    const guests = addrs(e?.guests);
    const title = str(e?.title);
    const start = str(e?.start);
    const end = str(e?.end);
    if (!e || !guests || title === null || !start || !end) return null;
    event = { title, start, end, tz: str(e.tz), place: str(e.place), guests };
  }
  const recipients = (Array.isArray(r.recipients) ? r.recipients : []).flatMap((x) => {
    const p = obj(x);
    return p && typeof p.addr === 'string' ? [{ addr: p.addr, new_to_you: p.new_to_you === true }] : [];
  });
  return {
    id,
    hash,
    to,
    cc,
    subject,
    body,
    event,
    recipients,
    kind: r.kind as SendKind,
    state: r.state as SendState,
    dropped: typeof r.dropped === 'number' && r.dropped > 0 ? Math.floor(r.dropped) : 0,
    route: r.route === 'gmail' || r.route === 'calendar' ? r.route : 'none',
    send_at: str(r.send_at),
    result: str(r.result),
    check_sent_first: r.check_sent_first === true,
  };
}

/** Every address this goes to, in the order the card lists them. */
export const everyone = (v: SendView): string[] => (v.event ? v.event.guests : [...v.to, ...v.cc]);

export const isNew = (v: SendView, addr: string): boolean => v.recipients.some((r) => r.new_to_you && r.addr.toLowerCase() === addr.toLowerCase());

/** The id of the draft on this card, from the line of its send step, or null. */
export function sendIdOf(card: PrepCard): string | null {
  if (card.kind === 'parked') return null;
  const id = (card.lines ?? []).map((l) => l.send_id).find((x) => typeof x === 'string' && SAFE_ID.test(x));
  return id ?? null;
}

/**
 * The card shows its draft while there is something to send or to say about it. Never on a card that is done, gone
 * or turned off, and not while a question on the card still waits for its answer.
 */
export function showsSend(card: PrepCard): boolean {
  if (!sendIdOf(card)) return false;
  if (card.state === 'accepted' || card.state === 'doing') return true;
  return card.state === 'ready' && !card.needs && !(card.uncertain ?? []).length;
}

// ── The calls ───────────────────────────────────────────────────────────────────────────────────

export class SendError extends Error {
  constructor(
    /** 0 when nothing answered. */
    readonly status: number,
    /** The server's code ("changed", "too_late"), "network" or "person". Never shown. */
    readonly code: string,
  ) {
    super(code);
  }
}

const path = (id: string, verb = '') => {
  if (!SAFE_ID.test(id)) throw new SendError(400, 'bad_id');
  return `/api/life/sends/${id}${verb}`;
};

async function call(method: string, url: string, body?: unknown, headers: Record<string, string> = {}): Promise<Response> {
  let res: Response;
  try {
    res = await personFetch(url, {
      method,
      cache: 'no-store',
      headers: body === undefined ? headers : { 'Content-Type': 'application/json', ...headers },
      body: body === undefined ? undefined : JSON.stringify(body),
    });
  } catch (e) {
    throw e instanceof PersonCancelledError ? new SendError(401, 'person') : new SendError(0, 'network');
  }
  if (res.ok) return res;
  const d = obj(await res.json().catch(() => null));
  throw new SendError(res.status, typeof d?.code === 'string' ? d.code : '');
}

const json = async (res: Response) => obj(await res.json().catch(() => null)) ?? {};

/** How far this device's clock is off the server's, in ms. Under 2 s is noise (the header has whole seconds). */
export function clockSkew(date: string | null | undefined, now = Date.now()): number {
  const t = date ? Date.parse(date) : NaN;
  const off = Number.isFinite(t) ? t - now : 0;
  return Math.abs(off) > 2000 ? off : 0;
}

const draftId = async (res: Response): Promise<string | null> => {
  const id = (await json(res)).draft_id;
  return typeof id === 'string' && SAFE_ID.test(id) ? id : null;
};

export const sendApi = {
  async read(id: string): Promise<{ view: SendView; skew: number }> {
    const res = await call('GET', path(id));
    const view = parseSend(await json(res));
    if (!view) throw new SendError(res.status, 'unreadable');
    return { view, skew: clockSkew(res.headers?.get?.('date')) };
  },
  /** The person's one tap: the hash of the text on screen and the version of the card on screen. */
  async approve(id: string, hash: string, version: number): Promise<string | null> {
    const d = await json(await call('POST', path(id, '/approve'), { hash }, { 'X-Life-Version': String(version) }));
    return d.state === 'held' && typeof d.send_at === 'string' ? d.send_at : null;
  },
  undo: async (id: string) => draftId(await call('POST', path(id, '/undo'), {})),
  again: async (id: string) => draftId(await call('POST', path(id, '/again'), {})),
  /** The stored email as a link for the person's own mail app, or null when it is anything but a mailto: link. */
  async mailto(id: string): Promise<string | null> {
    const href = (await json(await call('GET', path(id, '/mailto')))).href;
    return typeof href === 'string' && /^mailto:/i.test(href) ? href : null;
  },
  ics: async (id: string): Promise<Blob> => (await call('GET', path(id, '/event.ics'))).blob(),
};

// ── The words ───────────────────────────────────────────────────────────────────────────────────

/** "ana@example.com and 2 more": a short name for the group; the card lists every address in full right above. */
export function whoText(v: SendView): string {
  const all = everyone(v);
  return all.length > 1 ? `${all[0]} and ${all.length - 1} more` : (all[0] ?? '');
}

/** "Mon, May 4, 8:00 PM to 10:00 PM", in the event's own time zone, naming it when it isn't the reader's. */
export function whenText(e: SendEvent, now = new Date()): string {
  const start = new Date(e.start);
  const end = new Date(e.end);
  const raw = `${e.start} to ${e.end}`;
  if (Number.isNaN(start.getTime()) || Number.isNaN(end.getTime())) return raw;
  const say = (timeZone?: string) => {
    const f = (d: Date, o: Intl.DateTimeFormatOptions) => new Intl.DateTimeFormat(undefined, { ...o, timeZone }).format(d);
    const year = f(start, { year: 'numeric' }) !== f(now, { year: 'numeric' }) ? ({ year: 'numeric' } as const) : {};
    const day = (d: Date) => f(d, { weekday: 'short', month: 'short', day: 'numeric', ...year });
    const time = (d: Date) => f(d, { hour: 'numeric', minute: '2-digit' });
    return `${day(start)}, ${time(start)} to ${day(end) === day(start) ? '' : `${day(end)}, `}${time(end)}`;
  };
  try {
    const own = say(e.tz ?? undefined);
    if (!e.tz || own === say()) return own;
    return `${own} (${e.tz.split('/').pop()!.replace(/_/g, ' ')} time)`;
  } catch {
    return raw; // A time zone this browser doesn't know: the stored times, never a wrong one.
  }
}

/** Nothing left, and nothing is lost. */
export const kept = (v: SendView) => (v.event ? 'No invite went out. It’s all still here.' : 'Nothing went out. Your message is still here.');

/** Why it didn't go out, in our words. The server's own line only picks which. */
export function failedText(v: SendView): { head: string; why: string; reconnect: boolean; file: boolean } {
  const line = v.result ?? '';
  const invite = !!v.event;
  // Where the heading already says it didn't go out, the line under it doesn't say it again.
  const here = invite ? 'It’s all still here.' : 'Your message is still here.';
  if (/can.t write to your Google Calendar/i.test(line)) return { head: 'I can’t add to your Google Calendar yet', why: kept(v), reconnect: true, file: true };
  if (/reconnect your Google account/i.test(line)) return { head: SAY.reconnect, why: kept(v), reconnect: true, file: false };
  if (/Google refused it/i.test(line)) return { head: 'Google wouldn’t take it', why: `${kept(v)} Have a look at the addresses first.`, reconnect: false, file: false };
  if (/waited too long/i.test(line)) return { head: 'It waited too long, so I didn’t send it', why: here, reconnect: false, file: false };
  return { head: 'That didn’t go out', why: here, reconnect: false, file: false };
}

export const checkFirst = (v: SendView) => (v.event ? 'Check your calendar before sending again.' : 'Check your Sent folder before sending again.');

export const SAY = {
  changedCard: 'This card changed. Here’s how it looks now.',
  changedDraft: 'The draft changed. Have another look before you send it.',
  undone: 'It didn’t go out. It’s a draft again.',
  /** The Send tap also started the card's other steps, and Undo doesn't take those back. */
  undoneOthers: 'It didn’t go out. It’s a draft again. The other steps still go ahead.',
  /** The step has nothing left to send, so the server made no new draft. */
  undoneOnly: 'It didn’t go out.',
  /** Said for a sign-in that ran out, and for Google turned off, removed or on another account: the server answers the same. */
  reconnect: 'Reconnect Google to send this',
  tooLate: 'Too late to undo. I’m checking if it went out.',
  wentOut: 'It already went out.',
  undoLost: 'Undo didn’t get through. Tap it again.',
  sendLost: 'That didn’t get through, and nothing went out. Tap Send again.',
  againLost: 'That didn’t get through. Tap it again.',
  person: 'Nothing went out. I need to know it’s you first.',
  lost: 'I lost the connection, so I can’t tell yet if it went out.',
  mailOpen: 'It’s open in your mail app. It goes out when you send it there.',
  mailFailed: 'I couldn’t open your mail app. Try again.',
  fileSaved: 'The calendar file is saved. Open it to add the event.',
  fileFailed: 'I couldn’t make the calendar file. Try again.',
  stillOld: 'I couldn’t make a new draft yet. Try again in a minute.',
} as const;
