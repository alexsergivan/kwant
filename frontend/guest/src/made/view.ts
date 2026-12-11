// pa12 P2: one viewer's view of a `made` pocket (pa12/plan.md section 1), read defensively into the page's own shape.
// The box filters every collection by its read rule before it sends anything (made::view), so this file never decides
// who may see what: a collection arrives either with `rows` (the ones this viewer may see) or as a `count` only, and a
// count is drawn as a count, never as guessed rows. Junk is dropped, never drawn. The contract is
// autonomy/pocket-apps/pa12/P2/blocks.md.

/** The box's currency for money (made/money.rs `currency`), formatted the way the Split kit does (split/view.ts `money`).
 * A local copy: importing the Split kit's view would pull it into a chunk every phone loads. */
export interface Currency {
  code: string;
  symbol: string;
  minor: number;
  after: boolean;
}
export type Surface = 'phone' | 'screen' | 'remote';
export type Value = string | number | boolean;
export interface Row {
  id: string;
  owner: string | null;
  mine: boolean;
  values: Record<string, Value>;
}
export interface Collection {
  rows?: Row[];
  count: number;
  locked: boolean;
  /** Only for a collection a `vote` action counts: value -> ballots, worked out on the box. */
  tally?: Record<string, number>;
}
export interface Player {
  id: string;
  name: string;
  avatar: string;
}
export interface Field {
  name: string;
  type: 'text' | 'int' | 'choice' | 'bool' | 'money' | 'people';
  label: string;
  max?: number;
  min?: number;
  of?: string[];
  /** money only: the field's currency code as the spec gives it (EUR when it names none). */
  currency?: string;
}
export type Block =
  | { type: 'say'; text: string | null; big: boolean }
  | { type: 'form'; into: string; label: string | null; noun: [string, string]; action: 'put' | 'answer' | 'split_add'; fields: Field[]; submit: string; done: string }
  | { type: 'list'; from: string; label: string | null; show: string[]; empty: string; noun: [string, string]; take_back: boolean }
  | { type: 'board'; from: string; label: string | null; noun: [string, string]; show: string; vote: string; empty: string }
  | { type: 'timer'; label: string }
  | { type: 'scores'; top: number }
  | { type: 'turn' }
  | { type: 'reveal'; secret: string; show: string; label: string; hidden: string | null }
  | { type: 'money'; label: string | null };
/**
 * pa12-money: `view.money`, only when the spec has `actions.split` (contract: pa12/money/impl.md and
 * pa12/money-undo/impl.md "## Contract"). Every amount comes with the box's own text; the page never adds one up.
 */
export interface MoneyLine {
  from: string;
  from_name: string;
  to: string;
  to_name: string;
  cents: number;
  text: string;
}
export interface MoneyView {
  currency: Currency;
  total: number;
  total_text: string;
  balances: { id: string; name: string; net: number; net_text: string }[];
  settle: MoneyLine[];
  square: boolean;
  payments: { id: string; from: string; to: string; cents: number; text: string; by: string; mine: boolean }[];
  payments_count: number;
  /** Guests only: their share of each of the newest costs, by the cost row's id, in whole cents. */
  my_shares: Record<string, number> | null;
}
export interface MadeView {
  title: string;
  words: Record<string, string>;
  blocks: Block[];
  collections: Record<string, Collection>;
  revealed: Record<string, Record<string, Value>[]>;
  step: { index: number; of: number; say: string | null } | null;
  timer: { ends_at: number | null; seconds: number; running: boolean } | null;
  turn: { player: string; next: string | null } | null;
  scores: { player: string; points: number; rank: number | null }[] | null;
  players: Player[];
  money: MoneyView | null;
  /** The host's buttons the box allows now (remote only), like the quiz remote's `host.can`. */
  can: string[];
  me: string | null;
  /** The box's clock when it sent this view (ms), so a countdown runs on the box's time, not the phone's. */
  now: number | null;
  version: string;
  /** pa12 P1 (contract, P1/impl.md): the surfaces whose live version has bot-written code (`view.app.custom`). */
  custom: ('phone' | 'screen')[];
  /** Who the strip names: the host's first name (`view.app.by`), and whether a bot made it or a file brought it. */
  by: string | null;
  from: 'bot' | 'file';
  /** made-frame-guards: the live version's documents are from before kwant's prelude said hello (`view.app.no_hello`). */
  noHello: boolean;
  ended: boolean;
}

type Obj = Record<string, unknown>;
const obj = (x: unknown): Obj | undefined => (x && typeof x === 'object' && !Array.isArray(x) ? (x as Obj) : undefined);
const str = (x: unknown, max = 400): string | undefined => (typeof x === 'string' && x.trim() ? [...x].slice(0, max).join('') : undefined);
const int = (x: unknown): number | undefined => (typeof x === 'number' && Number.isFinite(x) ? Math.trunc(x) : undefined);
const arr = (x: unknown): unknown[] => (Array.isArray(x) ? x : []);
const NAME = /^[a-z][a-z0-9_]{0,31}$/;
const name = (x: unknown): string | undefined => (typeof x === 'string' && NAME.test(x) ? x : undefined);
const time = (x: unknown): number | undefined => {
  const t = typeof x === 'string' ? Date.parse(x) : NaN;
  return Number.isFinite(t) ? t : undefined;
};
const value = (x: unknown): Value | undefined => (typeof x === 'string' ? [...x].slice(0, 400).join('') : typeof x === 'number' && Number.isFinite(x) ? x : typeof x === 'boolean' ? x : undefined);
const values = (x: unknown): Record<string, Value> => {
  const out: Record<string, Value> = {};
  for (const [k, v] of Object.entries(obj(x) ?? {})) {
    const val = value(v);
    if (name(k) && val !== undefined) out[k] = val;
  }
  return out;
};

export const MAX_BLOCKS = 12;
/** The author's heading for a block (`label`), shown as written; with none the block has no heading (never the key). */
const label = (x: unknown): string | null => str(x, 60) ?? null;
/** `noun: [one, many]`, for counts like "3 books in". */
function noun(x: unknown): [string, string] {
  const n = arr(x).map((s) => str(s, 30));
  return [n[0] ?? 'entry', n[1] ?? n[0] ?? 'entries'];
}
const EUR: Currency = { code: 'EUR', symbol: '€', minor: 2, after: false };
function currencyFrom(x: unknown): Currency {
  const c = obj(x);
  const minor = c?.minor;
  if (!c || typeof c.code !== 'string' || typeof c.symbol !== 'string' || typeof minor !== 'number' || !Number.isInteger(minor) || minor < 0 || minor > 3) return EUR;
  return { code: c.code, symbol: c.symbol, minor, after: c.after === true };
}
/** Whole cents as the box writes them ("€12.50", "1,250 Kč"): only formatted, never worked out. */
export function fmt(cents: number, cur: Currency): string {
  const scale = 10 ** cur.minor;
  const c = Math.abs(cents);
  const whole = Math.floor(c / scale).toString().replace(/\B(?=(\d{3})+(?!\d))/g, ',');
  const n = cur.minor > 0 ? `${whole}.${String(c % scale).padStart(cur.minor, '0')}` : whole;
  return (cents < 0 ? '−' : '') + (cur.after ? n + cur.symbol : cur.symbol + n);
}

const FIELD_TYPES = ['text', 'int', 'choice', 'bool', 'money', 'people'];
const CODE = /^[A-Z]{3}$/;

function field(x: unknown): Field | undefined {
  const f = obj(x);
  const n = name(f?.name);
  const t = f?.type;
  if (!f || !n || typeof t !== 'string' || !FIELD_TYPES.includes(t)) return undefined;
  const of = arr(f.of).map((o) => str(o, 60)).filter((o): o is string => !!o).slice(0, 12);
  if (t === 'choice' && of.length < 2) return undefined;
  const currency = t === 'money' && typeof f.currency === 'string' && CODE.test(f.currency) ? f.currency : undefined;
  return { name: n, type: t as Field['type'], label: str(f.label, 60) ?? n, max: int(f.max), min: int(f.min), ...(t === 'choice' ? { of } : {}), ...(currency ? { currency } : {}) };
}

/** One block from the spec's `screens.<surface>.blocks`; an unknown or broken block gives undefined and is skipped. */
export function blockFrom(x: unknown): Block | undefined {
  const b = obj(x);
  switch (b?.type) {
    case 'say': {
      // `from: "step"` shows the current step's line (steps[].say) instead of fixed text.
      const text = str(b.text, 280);
      return text || b.from === 'step' ? { type: 'say', text: text ?? null, big: b.size === 'big' } : undefined;
    }
    case 'form': {
      const into = name(b.into);
      const fields = arr(b.fields).map(field).filter((f): f is Field => !!f).slice(0, 6);
      if (!into || !fields.length) return undefined;
      const action = b.action === 'answer' || b.action === 'split_add' ? b.action : 'put';
      return { type: 'form', into, label: label(b.label), noun: noun(b.noun), action, fields, submit: str(b.submit, 30) ?? 'Send', done: str(b.done, 120) ?? 'Sent.' };
    }
    case 'list': {
      const from = name(b.from);
      const show = arr(b.show).map(name).filter((s): s is string => !!s).slice(0, 3);
      if (!from || !show.length) return undefined;
      return { type: 'list', from, label: label(b.label), show, empty: str(b.empty, 120) ?? 'Nothing here yet.', noun: noun(b.noun), take_back: b.take_back === true };
    }
    case 'board': {
      const from = name(b.from);
      const show = name(b.show);
      const vote = name(b.vote);
      return from && show && vote ? { type: 'board', from, label: label(b.label), noun: noun(b.noun), show, vote, empty: str(b.empty, 120) ?? 'Nothing to vote on yet.' } : undefined;
    }
    case 'timer':
      return { type: 'timer', label: str(b.label, 60) ?? 'Time left' };
    case 'scores':
      return { type: 'scores', top: Math.min(Math.max(int(b.top) ?? 10, 1), 60) };
    case 'turn':
      return { type: 'turn' };
    case 'reveal': {
      const secret = name(b.secret);
      const show = name(b.show);
      if (!secret || !show) return undefined;
      return { type: 'reveal', secret, show, label: str(b.label, 60) ?? 'The answers', hidden: str(b.hidden, 120) ?? null };
    }
    case 'money':
      return { type: 'money', label: label(b.label) };
    default:
      return undefined;
  }
}

/** `view.money` read defensively: a line or a payment missing a part is dropped, never guessed. */
export function moneyFrom(x: unknown): MoneyView | null {
  const m = obj(x);
  if (!m) return null;
  const cents = (y: unknown): number | undefined => (typeof y === 'number' && Number.isSafeInteger(y) ? y : undefined);
  const balances = arr(m.balances)
    .map((y) => {
      const b = obj(y);
      const id = str(b?.id, 64);
      const n = str(b?.name, 40);
      const net = cents(b?.net);
      const t = str(b?.net_text, 40);
      return id && n && net !== undefined && t ? { id, name: n, net, net_text: t } : undefined;
    })
    .filter((b): b is MoneyView['balances'][number] => !!b);
  const settle = arr(m.settle)
    .map((y): MoneyLine | undefined => {
      const l = obj(y);
      const from = str(l?.from, 64);
      const to = str(l?.to, 64);
      const c = cents(l?.cents);
      const t = str(l?.text, 40);
      return from && to && c !== undefined && c > 0 && t ? { from, to, cents: c, text: t, from_name: str(l?.from_name, 40) ?? 'Someone', to_name: str(l?.to_name, 40) ?? 'Someone' } : undefined;
    })
    .filter((l): l is MoneyLine => !!l);
  const payments = arr(m.payments)
    .map((y) => {
      const p = obj(y);
      const id = str(p?.id, 64);
      const from = str(p?.from, 64);
      const to = str(p?.to, 64);
      const c = cents(p?.cents);
      const t = str(p?.text, 40);
      return id && from && to && c !== undefined && t ? { id, from, to, cents: c, text: t, by: str(p?.by, 64) ?? '', mine: p?.mine === true } : undefined;
    })
    .filter((p): p is MoneyView['payments'][number] => !!p);
  const total = cents(m.total);
  const total_text = str(m.total_text, 40);
  if (total === undefined || !total_text) return null;
  const sh = obj(m.my_shares);
  const my_shares = sh ? Object.fromEntries(Object.entries(sh).filter(([k, v]) => str(k, 64) && cents(v) !== undefined).map(([k, v]) => [k, v as number])) : null;
  const count = cents(m.payments_count);
  return {
    currency: currencyFrom(m.currency),
    total,
    total_text,
    balances,
    settle,
    square: m.square === true,
    payments,
    payments_count: count !== undefined && count >= payments.length ? count : payments.length,
    my_shares,
  };
}

function rowFrom(x: unknown): Row | undefined {
  const r = obj(x);
  const id = str(r?.id, 64);
  if (!r || !id) return undefined;
  return { id, owner: str(r.owner, 64) ?? null, mine: r.mine === true, values: values(r.values) };
}

function collectionFrom(x: unknown): Collection | undefined {
  const c = obj(x);
  if (!c) return undefined;
  const locked = c.locked === true;
  const t = obj(c.tally);
  const tally = t ? Object.fromEntries(Object.entries(t).filter(([k, v]) => str(k, 64) && int(v) !== undefined && (v as number) >= 0).map(([k, v]) => [k, v as number])) : undefined;
  if (Array.isArray(c.rows)) {
    const rows = c.rows.map(rowFrom).filter((r): r is Row => !!r);
    // A long `everyone` list comes as the newest rows plus the full count (plan section 5): the count is the box's.
    const count = int(c.count);
    return { rows, count: count !== undefined && count >= rows.length ? count : rows.length, locked, ...(tally ? { tally } : {}) };
  }
  const count = int(c.count);
  return count !== undefined && count >= 0 ? { count, locked, ...(tally ? { tally } : {}) } : undefined;
}

/** A pocket/1 state for a made pocket into a MadeView; anything that isn't one gives undefined. */
export function madeFrom(json: unknown): { view: MadeView; version?: number } | undefined {
  const s = obj(json);
  const v = obj(s?.view);
  const p = obj(s?.pocket);
  if (!s || !v || (p && p.kit !== 'made')) return undefined;
  const app = obj(v.app);
  const collections: Record<string, Collection> = {};
  for (const [k, c] of Object.entries(obj(v.collections) ?? {})) {
    const col = name(k) && collectionFrom(c);
    if (col) collections[k] = col;
  }
  const revealed: MadeView['revealed'] = {};
  for (const [k, items] of Object.entries(obj(v.revealed) ?? {})) if (name(k)) revealed[k] = arr(items).map(values).filter((x) => Object.keys(x).length);
  const st = obj(v.step);
  const tm = obj(v.timer);
  const tu = obj(v.turn);
  const words: Record<string, string> = {};
  for (const [k, w] of Object.entries(obj(v.words) ?? {})) {
    const t = name(k) && str(w, 120);
    if (t) words[k] = t;
  }
  const players = arr(v.players)
    .map((x) => {
      const q = obj(x);
      const id = str(q?.id, 64);
      const n = str(q?.name, 40);
      return id && n ? { id, name: n, avatar: str(q?.avatar, 20) ?? 'antenna' } : undefined;
    })
    .filter((x): x is Player => !!x);
  const scores = Array.isArray(v.scores)
    ? v.scores
        .map((x) => {
          const q = obj(x);
          const player = str(q?.player, 64);
          const points = int(q?.points);
          const rank = int(q?.rank);
          // `rank` (proposed for L2) lets equal points share a place; without it the place is the row's position.
          return player && points !== undefined ? { player, points, rank: rank !== undefined && rank > 0 ? rank : null } : undefined;
        })
        .filter((x): x is { player: string; points: number; rank: number | null } => !!x)
    : null;
  const me = str(obj(s.me)?.id, 64) ?? null;
  const view: MadeView = {
    title: str(v.title, 80) ?? str(p?.title, 80) ?? 'Pocket app',
    words,
    blocks: arr(app?.blocks).map(blockFrom).filter((b): b is Block => !!b).slice(0, MAX_BLOCKS),
    collections,
    revealed,
    step: st && int(st.index) !== undefined && int(st.of) !== undefined ? { index: int(st.index)!, of: int(st.of)!, say: str(st.say, 200) ?? null } : null,
    timer: tm && int(tm.seconds) !== undefined ? { ends_at: time(tm.ends_at) ?? null, seconds: Math.max(0, int(tm.seconds)!), running: tm.running === true && time(tm.ends_at) !== undefined } : null,
    turn: tu && str(tu.player, 64) ? { player: str(tu.player, 64)!, next: str(tu.next, 64) ?? null } : null,
    scores,
    players,
    money: moneyFrom(v.money),
    can: arr(v.can).filter((c): c is string => typeof c === 'string'),
    me,
    now: time(v.now) ?? null,
    // L5 sends the live version as a number (src/pocket/mod.rs `json!({ "version": v })`); P2's fake sends a string.
    version: str(app?.version, 40) ?? (int(app?.version) !== undefined && int(app?.version)! > 0 ? String(int(app?.version)) : ''),
    custom: (['phone', 'screen'] as const).filter((x) => arr(app?.custom).includes(x)),
    by: str(app?.by, 40) ?? null,
    from: app?.from === 'file' ? 'file' : 'bot',
    noHello: app?.no_hello === true,
    ended: p?.state === 'ended',
  };
  return { view, version: int(s.version) };
}

export const who = (v: MadeView, id: string | null | undefined): Player | undefined => (id ? v.players.find((p) => p.id === id) : undefined);

/** Seconds left on the box's timer, on the box's clock: `skew` is the box's now minus this device's when the view came. */
export function secondsLeft(t: MadeView['timer'], nowMs: number, skew = 0): number | null {
  if (!t) return null;
  if (!t.running || t.ends_at === null) return t.seconds;
  return Math.max(0, Math.ceil((t.ends_at - (nowMs + skew)) / 1000));
}

export const clock = (s: number): string => `${Math.floor(s / 60)}:${String(s % 60).padStart(2, '0')}`;
