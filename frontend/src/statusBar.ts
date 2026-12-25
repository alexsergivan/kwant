// new-look-statusbar (C2): the 28 px bar at the bottom of the desktop window. Pure helpers and the one store of
// live numbers; StatusBar.tsx only draws them. Design: autonomy/new-look/mockups/2 row 4 (statusbar-*-1440).
// Data: Vega's `turn_usage` event (#1585, autonomy/new-look-model-data/impl.md §2) and `turns[].live` in
// GET /api/turns for a turn that loads mid-way. Nothing here computes a number the server didn't send: the bar
// only formats them, and a number the server left out is a cell the bar leaves out (never 0 or "—").
import { compactTokens, formatCost } from './modelUsage';
import { formatClock } from './activity';
import type { BannerView } from './appUpdate';
import { FAMILY_OF, parsePick, type EngineId, type RunsOn } from './engines';
import { STATUS_WORD, type StatusKind, type StatusLineValue } from './statusLine';

/** One `turn_usage` payload: the newest numbers of a running turn, per attempt. */
export interface LiveUsage {
  kwant_id: string;
  turn_id: string;
  context_id: string | null;
  thread_id: string | null;
  model: string | null;
  model_name: string | null;
  input_tokens: number;
  fresh_input_tokens: number;
  cache_read_tokens: number;
  cache_write_tokens: number;
  output_tokens: number;
  model_calls: number;
  tool_calls: number;
  context_tokens: number;
  context_window: number | null;
  context_pct: number | null;
  cost_usd: number | null;
  cost_basis: 'provider' | 'catalog' | null;
  output_tps: number | null;
  elapsed_ms: number;
  /** run-cost-live (#2212): the nearest limit this turn counts against; null when none is set (the key is left out). */
  limit: TurnLimit | null;
}

/** Which limit: the bot's month budget, today's spending stop, or the goal's token budget. */
export type LimitKind = 'bot_month' | 'space_day' | 'goal';
/** `turn_usage.limit` / `turns[].live.limit`. Used values include the running turn; a cap is null when that limit has none. */
export interface TurnLimit {
  kind: LimitKind;
  used_usd: number | null;
  cap_usd: number | null;
  used_tokens: number | null;
  cap_tokens: number | null;
  /** Whole percent, rounded down by the server; passes 100 after a Continue past a stop. */
  pct: number;
  /** UTC RFC3339: month start or day end. Null for a goal. */
  resets_at: string | null;
}

const count = (v: unknown): number => (typeof v === 'number' && Number.isFinite(v) && v >= 0 ? v : 0);
const maybe = (v: unknown): number | null => (typeof v === 'number' && Number.isFinite(v) && v >= 0 ? v : null);
const text = (v: unknown): string | null => (typeof v === 'string' && v ? v : null);

/** A `limit` object, or null when it is missing or isn't one (an unknown kind, no percent). */
export function parseLimit(x: unknown): TurnLimit | null {
  if (!x || typeof x !== 'object') return null;
  const o = x as Record<string, unknown>;
  const kind = o.kind === 'bot_month' || o.kind === 'space_day' || o.kind === 'goal' ? o.kind : null;
  const pct = maybe(o.pct);
  if (!kind || pct == null) return null;
  const cap_usd = maybe(o.cap_usd) || null;
  const cap_tokens = maybe(o.cap_tokens) || null;
  return {
    kind,
    used_usd: maybe(o.used_usd),
    cap_usd,
    used_tokens: maybe(o.used_tokens),
    cap_tokens,
    pct: Math.floor(pct),
    resets_at: text(o.resets_at),
  };
}

/** A `turn_usage` payload, or null when it isn't one (no bot or turn id). */
export function parseLiveUsage(x: unknown): LiveUsage | null {
  if (!x || typeof x !== 'object') return null;
  const o = x as Record<string, unknown>;
  const kwant = text(o.kwant_id);
  const turn = text(o.turn_id);
  if (!kwant || !turn) return null;
  const cost = maybe(o.cost_usd);
  const basis = o.cost_basis === 'provider' || o.cost_basis === 'catalog' ? o.cost_basis : null;
  return {
    kwant_id: kwant,
    turn_id: turn,
    context_id: text(o.context_id),
    thread_id: text(o.thread_id),
    model: text(o.model),
    model_name: text(o.model_name),
    input_tokens: count(o.input_tokens),
    fresh_input_tokens: count(o.fresh_input_tokens),
    cache_read_tokens: count(o.cache_read_tokens),
    cache_write_tokens: count(o.cache_write_tokens),
    output_tokens: count(o.output_tokens),
    model_calls: count(o.model_calls),
    tool_calls: count(o.tool_calls),
    context_tokens: count(o.context_tokens),
    context_window: maybe(o.context_window) || null,
    context_pct: maybe(o.context_pct),
    cost_usd: cost,
    cost_basis: cost == null ? null : basis,
    output_tps: maybe(o.output_tps) || null,
    elapsed_ms: count(o.elapsed_ms),
    limit: parseLimit(o.limit),
  };
}

// ---------------------------------------------------------------- the store

type Listener = () => void;
/** Newest numbers per chat (context id), kept after the turn ends so the bar can show the last reply. */
const byContext = new Map<string, LiveUsage>();
const listeners = new Set<Listener>();
let version = 0;
const notify = () => {
  version++;
  listeners.forEach((l) => l());
};
const keyOf = (u: LiveUsage) => u.context_id ?? u.thread_id ?? u.kwant_id;

/** Per chat: the newest turn seen in it and the run (attempt) it is on, kept for every chat, open or not (Rigel F5). */
const runOf = new Map<string, { turn: string; key: string }>();
/** What each chat's newest turn ran on and for which bot: the bot list's `last_ran_on` is the bot's newest reply in any chat. */
const chatRun = new Map<string, { bot: string | null; run: RunsOn }>();
export const chatRunOf = (contextId: string | null | undefined): { bot: string | null; run: RunsOn } | null => (contextId ? (chatRun.get(contextId) ?? null) : null);
/** Turns a newer turn has replaced in their chat: their late numbers are ignored. Only ids, kept to the last 500. */
const replaced = new Set<string>();
/** The chat's newest turn is now `turn`: the one before it is replaced. True when it changed. */
function moveTo(ctx: string, turn: string): boolean {
  const prev = runOf.get(ctx);
  if (prev?.turn === turn) return false;
  if (prev) {
    replaced.add(prev.turn);
    if (replaced.size > 500) replaced.delete(replaced.values().next().value as string);
  }
  runOf.set(ctx, { turn, key: '' });
  chatRun.delete(ctx);
  return true;
}
const ctxOfEvent = (o: Record<string, unknown>): string | null => text(o.context_id) ?? text(o.thread_id) ?? text(o.kwant_id);

/** A `turn_usage` event came in. A newer turn in the same chat replaces the older one's numbers. */
export function noteTurnUsage(data: unknown): void {
  const u = parseLiveUsage(data);
  if (!u) return;
  if (replaced.has(u.turn_id)) return; // a late event from a turn that has since been replaced
  // A turn whose start was missed (Rigel F6): its numbers make it the chat's newest turn.
  moveTo(keyOf(u), u.turn_id);
  byContext.set(keyOf(u), u);
  notify();
}

/** Drops a chat's numbers when they belong to another turn, or to an attempt this turn has moved off. */
function dropUnless(ctx: string, turn: string, sameAttempt: boolean): void {
  const u = byContext.get(ctx);
  if (u && (u.turn_id !== turn || !sameAttempt)) {
    byContext.delete(ctx);
    notify();
  }
}

/** `turn_started` in any chat: an earlier turn's numbers there are gone, even when that turn sends none (F4/F5). */
export function noteTurnStartedUsage(data: unknown): void {
  if (!data || typeof data !== 'object') return;
  const o = data as Record<string, unknown>;
  const ctx = ctxOfEvent(o);
  const turn = text(o.turn_id);
  if (!ctx || !turn) return;
  moveTo(ctx, turn);
  dropUnless(ctx, turn, true);
}

/** `turn_runs_on` in any chat: a failover keeps the turn id, so the attempt it left takes its numbers with it. */
export function noteRunsOnUsage(data: unknown): void {
  if (!data || typeof data !== 'object') return;
  const o = data as Record<string, unknown>;
  const ctx = ctxOfEvent(o);
  const turn = text(o.turn_id);
  const engine = text(o.engine);
  if (!ctx || !turn || !engine) return;
  const key = attemptKey({ engine, model: text(o.model), picked_by: text(o.picked_by) });
  const prev = moveTo(ctx, turn) ? undefined : runOf.get(ctx);
  runOf.set(ctx, { turn, key });
  chatRun.set(ctx, { bot: text(o.kwant_id), run: { engine, family: text(o.family), model: text(o.model), model_label: text(o.model_label), picked_by: text(o.picked_by), live: true } });
  dropUnless(ctx, turn, !prev || !prev.key || prev.key === key);
}

/** GET /api/turns after a (re)connect: each running turn's newest numbers (`turns[].live`), when it sent any. */
export function seedTurnUsage(list: ReadonlyArray<{ live?: unknown; context_id?: string | null }> | undefined): void {
  let changed = false;
  // Turns may have run unseen: until the next one starts, the bot list's `last_ran_on` knows better.
  chatRun.clear();
  for (const t of list ?? []) {
    const u = parseLiveUsage(t?.live);
    if (!u) continue;
    if (!u.context_id && t.context_id) u.context_id = t.context_id;
    const prev = byContext.get(keyOf(u));
    // The event stream may already have something newer for the same turn.
    if (prev && prev.turn_id === u.turn_id && prev.elapsed_ms > u.elapsed_ms) continue;
    if (replaced.has(u.turn_id)) continue;
    moveTo(keyOf(u), u.turn_id); // Rigel F6: the re-read turn is the chat's newest, so its live events count
    byContext.set(keyOf(u), u);
    changed = true;
  }
  if (changed) notify();
}

export const usageForContext = (contextId: string | null | undefined): LiveUsage | null => (contextId ? (byContext.get(contextId) ?? null) : null);
export const usageVersion = (): number => version;
export function subscribeUsage(l: Listener): () => void {
  listeners.add(l);
  return () => void listeners.delete(l);
}
/** Tests and a space switch. */
export function resetUsage(): void {
  byContext.clear();
  runOf.clear();
  chatRun.clear();
  replaced.clear();
  notify();
}

// ---------------------------------------------------------------- the nearest limit (run-cost-live-bar)

/** Words after the percent, per kind. Never "space": the daily stop is one setting for all spaces (decision.md 4). */
export const LIMIT_WORDS: Readonly<Record<LimitKind, { of: string; over: string; title: string }>> = {
  bot_month: { of: 'of this month', over: 'over this month’s budget', title: 'This month’s budget' },
  space_day: { of: 'of today’s limit', over: 'over today’s limit', title: 'Today’s limit' },
  goal: { of: 'of the goal’s budget', over: 'over the goal’s budget', title: 'The goal’s budget' },
};
/** On the collapsed bar from this percent; below it the limit is only in the expanded bar (brief default, Mira may move it). */
export const LIMIT_SHOW_PCT = 50;
/** Warning colour from this percent, where kwant already posts its 80% note. */
export const LIMIT_WARN_PCT = 80;

export const limitOver = (l: Pick<TurnLimit, 'pct'>): boolean => l.pct > 100;
export const limitOnBar = (l: Pick<TurnLimit, 'pct'> | null | undefined): boolean => !!l && l.pct >= LIMIT_SHOW_PCT;
export const limitWarn = (l: Pick<TurnLimit, 'pct'> | null | undefined): boolean => !!l && l.pct >= LIMIT_WARN_PCT;

/** The value and the words: { value: "80%", words: " of this month" }, or { value: "over", words: " this month’s budget" }. */
export function limitParts(l: Pick<TurnLimit, 'kind' | 'pct'>): { value: string; words: string } {
  const w = LIMIT_WORDS[l.kind];
  return limitOver(l) ? { value: 'over', words: w.over.slice(4) } : { value: `${l.pct}%`, words: ` ${w.of}` };
}
/** "80% of this month", "over this month’s budget". */
export const limitText = (l: Pick<TurnLimit, 'kind' | 'pct'>): string => {
  const p = limitParts(l);
  return `${p.value}${p.words}`;
};

/** "When it starts over" in the person's own time zone (the runtime's, unless a test passes one). */
export function resetsText(iso: string | null, timeZone?: string): string | null {
  if (!iso) return null;
  const d = new Date(iso);
  if (Number.isNaN(d.getTime())) return null;
  const opts: Intl.DateTimeFormatOptions = { weekday: 'short', month: 'short', day: 'numeric', hour: 'numeric', minute: '2-digit', timeZone };
  try {
    return d.toLocaleString(undefined, opts);
  } catch {
    return d.toLocaleString(undefined, { ...opts, timeZone: undefined });
  }
}

/** Dollars against a cap: always cents ("$0.80 of $1.00"), so the two figures line up. */
const money = (v: number): string => (v === 0 || v >= 0.01 ? `$${v.toFixed(2)}` : (formatCost(v) ?? '$0.00'));

export interface LimitRow {
  label: string;
  value: string;
}
/** The full detail: used and cap in each unit that has a cap, then when it starts over. A null cap's row is left out. */
export function limitRows(l: TurnLimit, timeZone?: string): LimitRow[] {
  const rows: LimitRow[] = [];
  if (l.cap_usd != null) rows.push({ label: 'Spent', value: `${money(l.used_usd ?? 0)} of ${money(l.cap_usd)}` });
  if (l.cap_tokens != null) rows.push({ label: 'Tokens', value: `${compactTokens(l.used_tokens ?? 0)} of ${compactTokens(l.cap_tokens)}` });
  const r = resetsText(l.resets_at, timeZone);
  if (r) rows.push({ label: 'Starts over', value: r });
  return rows;
}
/** One line for the hover card and screen readers: "This month’s budget: 80%. Spent $0.80 of $1.00. Starts over Fri, Jan 1, 12:00 AM." */
export function limitSummary(l: TurnLimit, timeZone?: string): string {
  const head = `${LIMIT_WORDS[l.kind].title}: ${limitOver(l) ? `over, ${l.pct}%` : `${l.pct}%`}.`;
  return [head, ...limitRows(l, timeZone).map((r) => `${r.label} ${r.value}.`)].join(' ');
}

// ---------------------------------------------------------------- the line

export interface BarInput {
  bot: string;
  /** The model in plain words. Running: what the turn runs on. Resting: what the bot is set to (restingModel). */
  model: string | null;
  /** Lowercase words after "<Bot> is" (workingLabel), or null when the bot isn't working. */
  action: string | null;
  running: boolean;
  /** This turn's numbers, or the last reply's when resting; null for engines that send none (Codex, Grok CLI). */
  usage: LiveUsage | null;
  /** ms since the running turn started; null when resting. */
  elapsedMs: number | null;
  /** statusbar-reads-row: the chat header's status from the bot's attention row (App's headAttention), said by the
   *  resting action cell in its own word and kind. Never derived here: row, header and bar read one value. */
  status?: StatusLineValue;
}

export type CellKey = 'bot' | 'model' | 'action' | 'tools' | 'speed' | 'tokens' | 'context' | 'cost' | 'elapsed';
/** A piece of a cell: values are drawn ink and medium weight, the words around them muted (Mira M1). */
export interface CellPart {
  text: string;
  value?: boolean;
}
export interface Cell {
  key: CellKey;
  text: string;
  parts: CellPart[];
  /** Read by screen readers in the bar's label, in plain words. */
  spoken: string;
  /** The cost cell while the nearest limit is at 80% or more: its limit words take the warning colour. */
  warn?: boolean;
  /** The cost cell while the turn runs at 50% or more of its nearest limit: that limit, drawn after the cost. */
  limit?: TurnLimit;
  /** The cost cell: the cost's own text, without the limit ("≈ $0.42"); null when only the limit shows. */
  cost?: string | null;
  /** The action cell: its status kind, for the icon and tone (working or waiting while running; at rest the header's). */
  kind?: StatusKind;
}

const cap = (t: string) => (t ? t.charAt(0).toUpperCase() + t.slice(1) : t);
const plural = (n: number, one: string, many = `${one}s`) => `${n} ${n === 1 ? one : many}`;

/** "1.2 s"-style figures stay as the server sent them: one decimal for speed, whole percent for context. */
export const speedText = (tps: number): string => `${tps >= 100 ? Math.round(tps) : +tps.toFixed(1)} tok/s`;
export const percentText = (pct: number): string => `${pct > 0 && pct < 1 ? '<1' : Math.round(pct)}%`;

/** The cost as the bar writes it: "≈ $0.08" when it's the catalog's list price, not what the engine reported. */
export function costText(u: Pick<LiveUsage, 'cost_usd' | 'cost_basis'> | null): string | null {
  if (!u || u.cost_usd == null) return null;
  const c = formatCost(u.cost_usd);
  if (!c) return null;
  return u.cost_basis === 'catalog' ? `≈ ${c}` : c;
}

/** "240k of 1M"; null without a window. */
export function contextOf(u: Pick<LiveUsage, 'context_tokens' | 'context_window'> | null): string | null {
  if (!u?.context_window) return null;
  return `${compactTokens(u.context_tokens)} of ${compactTokens(u.context_window)}`;
}

/**
 * The collapsed line, left to right: bot · model · action · tools · tok/s · in/out · context % · cost · elapsed.
 * A cell with nothing to say is left out. While resting, the speed and elapsed cells go (they are live figures)
 * and the rest are the last reply's.
 */
export function barCells(i: BarInput): Cell[] {
  const cell = (key: CellKey, parts: CellPart[], spoken: string): Cell => ({
    key,
    parts,
    text: parts.map((p) => p.text).join(''),
    spoken,
  });
  const word = (t: string): CellPart => ({ text: t });
  const val = (t: string): CellPart => ({ text: t, value: true });
  const out: Cell[] = [cell('bot', [word(i.bot)], i.bot)];
  if (i.model) out.push(cell('model', [word(i.model)], `on ${i.model}`));
  // statusbar-reads-row: a running turn says its live action; at rest the cell says the header's status (Waiting for
  // you, Done, Stuck, To review…), or Standing by when nothing waits.
  const rest = i.status ?? { kind: 'standing' as const };
  const action = i.running ? cap(i.action ?? 'working on it') : rest.word ?? STATUS_WORD[rest.kind];
  const kind: StatusKind = i.running ? (/^waiting for/.test(i.action ?? '') ? 'waiting' : 'working') : rest.kind;
  out.push({ ...cell('action', [word(action)], action), kind });
  const u = i.usage;
  if (u) {
    if (u.tool_calls > 0) out.push(cell('tools', [val(String(u.tool_calls)), word(u.tool_calls === 1 ? ' call' : ' calls')], plural(u.tool_calls, 'tool call')));
    if (i.running && u.output_tps) {
      const s = speedText(u.output_tps);
      out.push(cell('speed', [val(s.replace(' tok/s', '')), word(' tok/s')], s.replace('tok/s', 'tokens a second')));
    }
    if (u.input_tokens > 0 || u.output_tokens > 0)
      out.push(
        cell(
          'tokens',
          [word('in '), val(compactTokens(u.input_tokens)), word(' · out '), val(compactTokens(u.output_tokens))],
          `${compactTokens(u.input_tokens)} tokens in, ${compactTokens(u.output_tokens)} out`,
        ),
      );
    if (u.context_pct != null) out.push(cell('context', [word('context '), val(percentText(u.context_pct))], `context ${percentText(u.context_pct)} full`));
    const cost = costText(u);
    // run-cost-live-bar: while the turn runs, the nearest limit joins the cost from 50% ("≈ $0.42 · 80% of this month").
    const lim = i.running && limitOnBar(u.limit) ? u.limit : null;
    const limParts: CellPart[] = lim ? [val(limitParts(lim).value), word(limitParts(lim).words)] : [];
    const costSpoken = cost ? (u.cost_basis === 'catalog' ? `about ${cost.slice(2)} at list price` : cost) : '';
    if (cost || lim) {
      const parts = cost ? [val(cost), ...(lim ? [word(' · '), ...limParts] : [])] : limParts;
      const c = cell('cost', parts, [costSpoken, lim ? limitText(lim) : ''].filter(Boolean).join(', '));
      c.cost = cost;
      if (lim) c.limit = lim;
      if (lim && limitWarn(lim)) c.warn = true;
      out.push(c);
    }
  }
  if (i.running && i.elapsedMs != null) out.push(cell('elapsed', [val(formatClock(i.elapsedMs))], `running ${formatClock(i.elapsedMs)}`));
  return out;
}

/** Cells that hold numbers: only these get tabular figures (a hyphen in a model name widens under tabular-nums). */
export const NUMBER_CELLS: ReadonlySet<CellKey> = new Set<CellKey>(['tools', 'speed', 'tokens', 'context', 'cost', 'elapsed']);

/** What the bar's name says after its visible cells: that resting numbers are the last reply's, then what Enter does. */
export const barLabelTail = (cells: readonly Cell[], open: boolean, resting = false): string =>
  `${resting && cells.some((c) => NUMBER_CELLS.has(c.key)) ? ', last reply' : ''}. ${open ? 'Hide details' : 'Show details'}`;

/**
 * The bar's accessible name, as the button builds it from its content: the visible text, cell by cell in the same
 * order with commas between (WCAG 2.5.3, so a speech-control user can say what they see), then barLabelTail.
 * The button has no aria-label; this is the same string, for tests.
 */
export const barLabel = (cells: readonly Cell[], open: boolean, resting = false): string => `${cells.map((c) => c.text).join(', ')}${barLabelTail(cells, open, resting)}`;

// ---------------------------------------------------------------- what the bot is set to (statusbar-picked-model)

/** Claude Code's aliases and dated ids name the same model: "opus" is "claude-opus-5-5", "x-20260901" is "x". */
function sameModel(a: string, b: string): boolean {
  const [x, y] = [a, b].map((s) => s.toLowerCase().replace(/-\d{8}$/, ''));
  if (x === y) return true;
  const alias = (short: string, long: string) => /^(opus|sonnet|haiku|fable)$/.test(short) && long.split('-').includes(short);
  return alias(x, y) || alias(y, x);
}

/** Whether a reply ran on what the bot is set to. Auto is never "something else": whatever ran is what kwant picked. */
export function ranOnPick(preferred: string | null | undefined, run: RunsOn | null): boolean {
  const pick = parsePick(preferred);
  if (!run || pick.family === 'auto') return true;
  if (pick.family && (run.family || FAMILY_OF[run.engine as EngineId]) !== pick.family) return false;
  return !pick.model || !run.model || sameModel(pick.model, run.model);
}

export interface Resting {
  /** The model cell. */
  model: string;
  /** The last reply here ran on something else than the bot's choice, or was another bot's: its numbers aren't this model's. */
  other: boolean;
  /** Then: what it ran on, for the drawer's "Last reply". */
  ranOn: string | null;
}

/**
 * The bar at rest names the bot's choice, in the Model chip's words (`chip`), never the AI of its last reply: after
 * a switch that reads as the wrong AI. Auto names the last reply's model too, and says that it is the last reply's.
 * `last` is the bot's newest reply anywhere; `here` is this chat's newest turn, when this window saw it.
 * On kwant Cloud (`oneName`) every AI has the one name, so there is no "last reply" part and no model is named.
 */
export function restingModel(i: {
  bot: { id: string; preferred_model?: string | null };
  chip: string;
  last: RunsOn | null;
  here: { bot: string | null; run: RunsOn } | null;
  usage: LiveUsage | null;
  /** A run's model in the chip's words (modelPick.ts runModelName): one name everywhere (settings-model-name-match). */
  name: (run: RunsOn) => string;
  /** kwant Cloud: what the AI is called whichever model ran (hosted.ts aiNameHere). */
  oneName?: string | null;
}): Resting {
  const others = i.here?.bot ? i.here.bot !== i.bot.id : !!i.usage && i.usage.kwant_id !== i.bot.id;
  // Another bot's reply this window didn't see start: only its numbers say what it ran on.
  const seen = i.here?.run ?? null;
  // The saved reply says which model wrote it; the start this window saw only knew the pick.
  const saved = !others && seen && i.last?.reported_model && i.last.engine === seen.engine && i.last.model === seen.model ? i.last : null;
  const run = saved ?? seen ?? (others ? null : i.last);
  const other = others || !ranOnPick(i.bot.preferred_model, run);
  const ranOn = !other ? null : run ? i.name(run) : (i.usage?.model_name ?? null);
  if (i.oneName) return { model: i.oneName, other, ranOn: ranOn && i.oneName };
  if (parsePick(i.bot.preferred_model).family !== 'auto') return { model: i.chip, other, ranOn };
  const mine = others ? i.last : run;
  return { model: mine ? `${i.chip} · last reply: ${i.name(mine)}` : i.chip, other, ranOn };
}

// ---------------------------------------------------------------- which attempt the numbers belong to

/**
 * A failover keeps the turn id but moves the turn to another engine or model, and the new attempt's first
 * `turn_usage` comes later (or never, for Codex and Grok CLI). So numbers are tied to the run they arrived under:
 * engine, model and how it was picked. `at` is left out, because the bot list's `last_ran_on` restamps it.
 */
export const attemptKey = (r: { engine: string; model?: string | null; picked_by?: string | null } | null | undefined): string => (r ? `${r.engine}|${r.model ?? ''}|${r.picked_by ?? ''}` : '');

export interface AttemptTag {
  usage: LiveUsage | null;
  key: string;
  /** The newest turn seen running in this chat: numbers from an older turn never show after it (Rigel F4). */
  turn: string | null;
  ctx: string;
}

export const NO_TAG: AttemptTag = { usage: null, key: '', turn: null, ctx: '' };

/**
 * Picks the chat's numbers to show. They must belong to the newest turn seen running here (so a Codex turn that
 * sent none doesn't bring back the Claude turn's numbers at rest), and to the run they arrived under (so a failover
 * drops the attempt it left). New numbers take the current run's key; numbers that arrived before the run was
 * known (a reload mid-turn) adopt the first run that shows up. Another chat starts over.
 */
export function tagAttempt(prev: AttemptTag, stored: LiveUsage | null, runKey: string, turnId: string | null = null, ctx = ''): { tag: AttemptTag; usage: LiveUsage | null } {
  let tag = prev.ctx === ctx ? prev : { ...NO_TAG, ctx };
  if (turnId && tag.turn !== turnId) tag = { ...tag, turn: turnId };
  const mine = stored && (!tag.turn || stored.turn_id === tag.turn) ? stored : null;
  if (mine !== tag.usage) tag = { ...tag, usage: mine, key: runKey };
  else if (!tag.key && runKey) tag = { ...tag, key: runKey };
  const same = !tag.key || !runKey || tag.key === runKey;
  return { tag, usage: same ? mine : null };
}

/** Engines that never send `turn_usage` (model-data impl.md): the drawer says so instead of promising numbers. */
export const NO_USAGE_ENGINES: Readonly<Record<string, string>> = {
  codex: 'Codex',
  grok: 'Grok',
};

// ---------------------------------------------------------------- the drawer

/** Tool calls by name from the turn's steps, most first (ties keep their first-seen order). */
export function toolsByName(steps: ReadonlyArray<{ kind: string; tool?: string; title: string }> | null | undefined): Array<{ name: string; calls: number }> {
  const seen = new Map<string, number>();
  for (const s of steps ?? []) {
    if (s.kind !== 'tool') continue;
    const name = (s.tool ?? '').trim();
    if (!name) continue;
    seen.set(name, (seen.get(name) ?? 0) + 1);
  }
  return [...seen.entries()].map(([name, calls]) => ({ name, calls })).sort((a, b) => b.calls - a.calls);
}

/** Engines that run on a subscription (the CLIs): a catalog cost is what the tokens would cost on the API. */
export const isCliEngine = (engine: string | null | undefined): boolean => engine === 'claude' || engine === 'codex' || engine === 'grok';

/** The line under a catalog cost. Provider costs need none. */
export function costNote(u: Pick<LiveUsage, 'cost_basis'> | null, engine: string | null | undefined): string | null {
  if (u?.cost_basis !== 'catalog') return null;
  return isCliEngine(engine) ? 'At API prices; your plan may cover it' : 'Estimate at list price';
}

/** Today's cost for every bot, from GET /api/usage/daily rows (UTC days); null when no row reported a cost. */
export function todayCost(rows: ReadonlyArray<{ day: string; cost_usd?: number | null }> | null | undefined, now: Date = new Date()): number | null {
  const day = now.toISOString().slice(0, 10);
  let sum: number | null = null;
  for (const r of rows ?? []) {
    if (r.day !== day || r.cost_usd == null || !Number.isFinite(r.cost_usd)) continue;
    sum = (sum ?? 0) + r.cost_usd;
  }
  return sum;
}

/** "This month · limit $20" for the bot's budget row; plain "This month" without a dollar limit. */
export function monthLabel(b: { budget_usd: number } | null | undefined): string {
  return b && b.budget_usd > 0 ? `This month · limit ${formatCost(b.budget_usd)}` : 'This month';
}

// ---------------------------------------------------------------- the update chip

/** The right-hand chip's words for the app update (what used to be the banner at the top of the window). */
export function updateChipText(v: BannerView): string {
  switch (v.kind) {
    case 'available':
      return `kwant ${v.version} is ready`;
    case 'downloading':
      return `Downloading kwant ${v.version}${v.progress != null ? ` ${Math.round(v.progress * 100)}%` : ''}`;
    case 'restarting':
      return 'Restarting…';
    case 'error':
      return `kwant ${v.version} didn’t install`;
    case 'updated':
      return `Updated to kwant ${v.version}`;
  }
}

// ---------------------------------------------------------------- open or closed, per device

const OPEN_KEY = 'kw.statusbar.open';
export function readOpen(s: Pick<Storage, 'getItem'> | null = typeof localStorage === 'undefined' ? null : localStorage): boolean {
  try {
    return s?.getItem(OPEN_KEY) === '1';
  } catch {
    return false;
  }
}
export function saveOpen(open: boolean, s: Pick<Storage, 'setItem'> | null = typeof localStorage === 'undefined' ? null : localStorage): void {
  try {
    s?.setItem(OPEN_KEY, open ? '1' : '0');
  } catch {
    /* private mode: it just isn't remembered */
  }
}
