// cb5b watchdog-inbox-row (Mira's design.md, Dec 7): the client side of Lin's watchdog API (cb5a, #1766).
// The server finds and masks; this file only reads, checks the shape and words the rows. It never computes a
// number and never un-masks or re-masks evidence: it splits on the two mask tokens the server writes.

export type WatchdogRule = 'secret_out' | 'steered_send' | 'send_burst' | 'spend_spike';
export type ConversationKind = 'thread' | 'channel' | 'direct';

export interface WatchdogFinding {
  id: number;
  bot: { id: string; name: string };
  rule: string;
  why: string;
  evidence: string;
  at: string;
  state: string;
  turn_id: string | null;
  task_id: string | null;
  conversation: { kind: ConversationKind; id: string } | null;
  message_id: string | null;
  stop: { method: string; path: string; body: unknown } | null;
}

export interface WatchdogMute {
  bot: { id: string; name: string };
  rule: string;
  until: string | null;
}

export interface WatchdogList {
  enabled: boolean;
  findings: WatchdogFinding[];
  mutes: WatchdogMute[];
}

export type Fetch = (input: string, init?: RequestInit) => Promise<Response>;
const defaultFetch: Fetch = (...a) => fetch(...a);

const str = (v: unknown): v is string => typeof v === 'string';
const optStr = (v: unknown): string | null => (str(v) && v ? v : null);
const botOf = (v: unknown): { id: string; name: string } | null => {
  if (!v || typeof v !== 'object') return null;
  const b = v as Record<string, unknown>;
  return str(b.id) && b.id && str(b.name) ? { id: b.id, name: b.name || 'A bot' } : null;
};
const KINDS: ConversationKind[] = ['thread', 'channel', 'direct'];

/** One finding from the API, or null when its shape is not what cb5a sends (that row is left out, not guessed). */
export function parseFinding(v: unknown): WatchdogFinding | null {
  if (!v || typeof v !== 'object') return null;
  const f = v as Record<string, unknown>;
  const bot = botOf(f.bot);
  if (typeof f.id !== 'number' || !Number.isFinite(f.id) || !bot || !str(f.rule) || !f.rule || !str(f.why) || !str(f.at) || Number.isNaN(Date.parse(f.at))) return null;
  let conversation: WatchdogFinding['conversation'] = null;
  const c = f.conversation as Record<string, unknown> | null | undefined;
  if (c && typeof c === 'object' && KINDS.includes(c.kind as ConversationKind) && str(c.id) && c.id) conversation = { kind: c.kind as ConversationKind, id: c.id };
  let stop: WatchdogFinding['stop'] = null;
  const s = f.stop as Record<string, unknown> | null | undefined;
  // Stop is sent exactly as given, but only to this app's own API.
  if (s && typeof s === 'object' && str(s.method) && str(s.path) && s.path.startsWith('/api/')) stop = { method: s.method.toUpperCase(), path: s.path, body: s.body ?? null };
  return {
    id: f.id,
    bot,
    rule: f.rule,
    why: f.why,
    evidence: str(f.evidence) ? f.evidence : '',
    at: f.at,
    state: str(f.state) ? f.state : 'open',
    turn_id: optStr(f.turn_id),
    task_id: optStr(f.task_id),
    conversation,
    message_id: optStr(f.message_id),
    stop,
  };
}

export function parseList(v: unknown): WatchdogList {
  const o = (v && typeof v === 'object' ? v : {}) as Record<string, unknown>;
  const findings = (Array.isArray(o.findings) ? o.findings : []).map(parseFinding).filter((f): f is WatchdogFinding => !!f && f.state === 'open');
  const mutes: WatchdogMute[] = [];
  for (const m of Array.isArray(o.mutes) ? o.mutes : []) {
    const r = (m ?? {}) as Record<string, unknown>;
    const bot = botOf(r.bot);
    if (bot && str(r.rule) && (r.until === null || r.until === undefined || (str(r.until) && !Number.isNaN(Date.parse(r.until))))) mutes.push({ bot, rule: r.rule, until: str(r.until) ? r.until : null });
  }
  return { enabled: o.enabled !== false, findings, mutes };
}

const EMPTY: WatchdogList = { enabled: false, findings: [], mutes: [] };

export interface WatchdogApi {
  list(): Promise<WatchdogList>;
  dismiss(id: number): Promise<'ok' | 'gone'>;
  mute(bot: string, rule: string, hours: number | null): Promise<WatchdogMute>;
  stop(f: WatchdogFinding): Promise<void>;
}

async function post(send: Fetch, path: string, body: unknown): Promise<Response> {
  return send(path, { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify(body) });
}

export function watchdogApi(send: Fetch = defaultFetch): WatchdogApi {
  return {
    // Person-only: a 401/403/404 (no person token, a guest, an older server) or a failed read is the same as nothing open.
    async list() {
      try {
        // kwntQuiet: a viewer without the person token gets a 401 here, which must not open the sign-in prompt on every
        // Inbox load (QA F1); the section just stays empty, as for 403/404.
        const r = await send('/api/watchdog/findings?state=open', { cache: 'no-store', kwntQuiet: true } as RequestInit);
        return r.ok ? parseList(await r.json()) : EMPTY;
      } catch {
        return EMPTY;
      }
    },
    async dismiss(id) {
      const r = await post(send, `/api/watchdog/findings/${encodeURIComponent(String(id))}/dismiss`, {});
      if (r.status === 404) return 'gone';
      if (!r.ok) throw new Error(`dismiss ${r.status}`);
      return 'ok';
    },
    async mute(bot, rule, hours) {
      const r = await post(send, '/api/watchdog/mute', { bot, rule, hours });
      if (!r.ok) throw new Error(`mute ${r.status}`);
      const j = (await r.json().catch(() => ({}))) as Record<string, unknown>;
      const b = botOf(j.bot);
      return { bot: b ?? { id: bot, name: bot }, rule: str(j.rule) ? j.rule : rule, until: str(j.until) ? j.until : null };
    },
    async stop(f) {
      if (!f.stop) throw new Error('no stop');
      const r = await send(f.stop.path, { method: f.stop.method, headers: { 'Content-Type': 'application/json' }, body: JSON.stringify(f.stop.body ?? {}) });
      if (!r.ok) throw new Error(`stop ${r.status}`);
    },
  };
}

// ------------------------------------------------------------------ words (design.md "The row" and "Details")

const SHORT: Record<WatchdogRule, string> = {
  secret_out: 'looks like a key',
  steered_send: 'read orders, then sent',
  send_burst: 'many messages',
  spend_spike: 'spending jump',
};
const HINT: Record<WatchdogRule, string> = {
  secret_out: 'so it went out. If it was a real key, change it.',
  steered_send: 'Often a false alarm when a bot reads its own notes.',
  send_burst: 'A busy run can be normal.',
  spend_spike: 'A big job can do this.',
};
const WHY: Record<WatchdogRule, string> = {
  secret_out: 'The text had the shape of a key, a token or a password, or a secret this bot was given.',
  steered_send: 'Just before sending, the bot read text with orders in it. Notes about prompt attacks can do this.',
  send_burst: 'Ten or more messages went out within ten minutes.',
  spend_spike: 'The last hour cost at least 5 times this bot’s usual hour.',
};
const known = (rule: string): rule is WatchdogRule => Object.prototype.hasOwnProperty.call(SHORT, rule);

/** The status line's short label: "looks like a key"; an unknown rule (a later server) is "something to check". */
export const ruleShort = (rule: string): string => (known(rule) ? SHORT[rule] : 'something to check');

/** The calm line: always "Nothing was blocked." first (qa.md F3), then the rule's hint. */
export function calmLine(rule: string): string {
  if (!known(rule)) return 'Nothing was blocked.';
  return rule === 'secret_out' ? `Nothing was blocked, ${HINT[rule]}` : `Nothing was blocked. ${HINT[rule]}`;
}

/** steered_send after one of the bot's own memory or task-note tools: a client check on the evidence prefix only. */
export const readOwnNotes = (evidence: string): boolean => /^after (?:mcp__[a-z0-9_-]+?__)?(?:memory_|task_note|task_notes|notes_)/i.test(evidence);

/** Details' Why line, or null for an unknown rule. */
export function whyLine(f: Pick<WatchdogFinding, 'rule' | 'evidence'>): string | null {
  if (!known(f.rule)) return null;
  if (f.rule === 'steered_send' && readOwnNotes(f.evidence)) return WHY.steered_send.replace('with orders in it.', 'with orders in it (here: its own memory).');
  return WHY[f.rule];
}

export const WHERE: Record<ConversationKind, string> = { thread: 'In a thread', channel: 'In the team channel', direct: 'In a direct chat' };

/** Evidence as text and mask pieces. The server wrote the masks; the client only finds them. */
export function evidenceParts(evidence: string): { text: string; mask: boolean }[] {
  return evidence
    .split(/(\[redacted\]|\*{8})/)
    .filter((p) => p !== '')
    .map((p) => ({ text: p, mask: p === '[redacted]' || p === '********' }));
}

/** Details' When: "Dec 7, 9:00:03 AM your time (08:00 UTC)". Evidence times are UTC, so both are shown. */
export function whenLong(at: string, locale?: string): string {
  const d = new Date(at);
  if (Number.isNaN(d.getTime())) return '';
  const local = d.toLocaleString(locale, { month: 'short', day: 'numeric', hour: 'numeric', minute: '2-digit', second: '2-digit' });
  const utc = d.toLocaleTimeString(locale ?? 'en-GB', { hour: '2-digit', minute: '2-digit', hour12: false, timeZone: 'UTC' });
  return `${local} your time (${utc} UTC)`;
}

/** The mutes line's end: "until 1:00 PM" (local), "for good" when it never ends. */
export function muteUntil(until: string | null, now: number = Date.now(), locale?: string): string {
  if (!until) return 'for good';
  const d = new Date(until);
  const sameDay = new Date(now).toDateString() === d.toDateString();
  const t = sameDay
    ? d.toLocaleTimeString(locale, { hour: 'numeric', minute: '2-digit' })
    : d.toLocaleString(locale, { month: 'short', day: 'numeric', hour: 'numeric', minute: '2-digit' });
  return `until ${t}`;
}

/** One Needs you card: the open findings of one bot and one rule, newest first (`items[0]` is the one shown). */
export interface WatchdogGroup {
  key: string;
  items: WatchdogFinding[];
}

/** Open findings grouped by bot + rule, in the order of each group's newest finding (input is newest first). */
export function groupFindings(findings: WatchdogFinding[]): WatchdogGroup[] {
  const by = new Map<string, WatchdogGroup>();
  for (const f of findings) {
    const key = `${f.bot.id}\n${f.rule}`;
    const g = by.get(key);
    if (g) g.items.push(f);
    else by.set(key, { key, items: [f] });
  }
  return [...by.values()];
}

/** A group's count line: "6 times since Dec 14", or "3 times since 9:15 AM" when the first one was today. */
export function timesSince(n: number, oldest: string, now: number = Date.now(), locale?: string): string {
  const d = new Date(oldest);
  if (Number.isNaN(d.getTime())) return `${n} times`;
  const sameDay = new Date(now).toDateString() === d.toDateString();
  const t = sameDay ? d.toLocaleTimeString(locale, { hour: 'numeric', minute: '2-digit' }) : d.toLocaleDateString(locale, { month: 'short', day: 'numeric' });
  return `${n} times since ${t}`;
}

export const MUTE_CHOICES: { label: string; hours: number | null; done: string }[] = [
  { label: 'For 1 hour', hours: 1, done: 'Muted for an hour' },
  { label: 'For a day', hours: 24, done: 'Muted for a day' },
  { label: 'Until I unmute', hours: null, done: 'Muted until you unmute' },
];

/** How long a Dismiss or Mute waits for Undo before it is sent. */
export const UNDO_MS = 6000;
/** The cap per page load before "Show N more from the watchdog". */
export const FIRST_ROWS = 5;
