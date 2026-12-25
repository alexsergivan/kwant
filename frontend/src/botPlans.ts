// kg6a guide-plan-card: a bot's plan (several changes on one card, one Apply and one Undo all) and
// its "This one's yours" steps. Contract: docs/bot-actions.md "Plans (kg3a)" and "The guide's own
// actions (kg3b)". Every number shown comes from the server's meta (done, total) or is a count of
// its own step rows; nothing here works anything out about the changes themselves.
import { parseMetaObject } from './questions';
import { ApiError, call } from './botActions';

export type BotPlanStatus = 'proposed' | 'applying' | 'applied' | 'undoing' | 'undone' | 'declined';
const PLAN_STATUSES: BotPlanStatus[] = ['proposed', 'applying', 'applied', 'undoing', 'undone', 'declined'];

export type YoursNeed = 'key' | 'sign_in' | 'payment' | 'email' | 'notify_token';
const NEEDS: YoursNeed[] = ['key', 'sign_in', 'payment', 'email', 'notify_token'];

/** One step of a plan: a change (its own bot_actions row), a destructive request, or the person's own step. */
export interface BotPlanStep {
  id: string;
  step: number;
  action: string;
  target_kind: string;
  target_id: string | null;
  summary: string;
  /** A change: pending | applied | undone | confirmed | declined. A yours step: yours | done | declined. */
  status: string;
  needs_confirmation: boolean;
  /** A destructive step: it asks on its own pending card and Apply never runs it. */
  own_card: boolean;
  can_undo: boolean;
  /** Why a step was declined at Apply (what its tool said). */
  reason: string | null;
  // yours steps only
  need: YoursNeed | null;
  what: string | null;
  why: string | null;
  screen_id: string | null;
  control_id: string | null;
  note: string | null;
}

/** `meta` of a plan card (`kind: "bot_plan"`). */
export interface BotPlanMeta {
  kind: 'bot_plan';
  plan_id: string;
  kwant_id: string | null;
  summary: string;
  status: BotPlanStatus;
  steps: BotPlanStep[];
  /** Steps Apply has run (applied or declined); never counts yours or own-card steps. */
  done: number;
  /** Steps Apply runs; never counts yours or own-card steps. */
  total: number;
  can_apply: boolean;
  can_undo: boolean;
  yours_left: number;
  created_at: string | null;
  resolved_at: string | null;
}

/** One line of an apply or Undo all reply. */
export interface PlanStepResult {
  id: string;
  step: number | null;
  action: string;
  summary: string;
  status: string;
  reason: string | null;
}

const str = (v: unknown): string | null => (typeof v === 'string' && v ? v : null);
const count = (v: unknown): number => (typeof v === 'number' && Number.isFinite(v) && v >= 0 ? Math.floor(v) : 0);

function parseStep(raw: unknown, i: number): BotPlanStep | null {
  if (!raw || typeof raw !== 'object' || Array.isArray(raw)) return null;
  const s = raw as Record<string, unknown>;
  const id = str(s.id);
  if (!id) return null;
  const action = str(s.action) ?? '';
  const yours = action === 'yours';
  const status = str(s.status) ?? 'pending';
  return {
    id,
    step: typeof s.step === 'number' && s.step > 0 ? s.step : i + 1,
    action,
    target_kind: str(s.target_kind) ?? '',
    target_id: str(s.target_id),
    summary: str(s.summary) ?? '',
    status,
    needs_confirmation: s.needs_confirmation === true && status === 'pending',
    own_card: s.own_card === true && !yours,
    can_undo: s.can_undo === true && status === 'applied' && !yours,
    reason: str(s.reason),
    need: yours && NEEDS.includes(s.need as YoursNeed) ? (s.need as YoursNeed) : null,
    what: yours ? str(s.what) : null,
    why: yours ? str(s.why) : null,
    screen_id: yours ? str(s.screen_id) : null,
    control_id: yours ? str(s.control_id) : null,
    note: yours ? str(s.note) : null,
  };
}

export function parseBotPlanMeta(raw: unknown): BotPlanMeta | null {
  const m = parseMetaObject(raw);
  if (!m || m.kind !== 'bot_plan') return null;
  const id = str(m.plan_id);
  if (!id || !Array.isArray(m.steps)) return null;
  const status = PLAN_STATUSES.includes(m.status as BotPlanStatus) ? (m.status as BotPlanStatus) : null;
  if (!status) return null;
  const steps = m.steps.map(parseStep);
  // A step the client can't read means the card can't say what Apply would do: fall back to the text.
  if (steps.some((s) => !s)) return null;
  const total = count(m.total);
  return {
    kind: 'bot_plan',
    plan_id: id,
    kwant_id: str(m.kwant_id),
    summary: str(m.summary) ?? '',
    status,
    steps: (steps as BotPlanStep[]).slice().sort((a, b) => a.step - b.step),
    done: Math.min(count(m.done), total),
    total,
    // A finished plan never offers buttons, whatever the flags say.
    can_apply: m.can_apply === true && status === 'proposed',
    can_undo: m.can_undo === true && status === 'applied',
    yours_left: count(m.yours_left),
    created_at: str(m.created_at),
    resolved_at: str(m.resolved_at),
  };
}

const FINAL: BotPlanStatus[] = ['undone', 'declined'];

/** Whether `next` may replace `prev`: a finished plan never goes back, and nothing goes back to proposed. */
function mayReplace(prev: BotPlanMeta, next: BotPlanMeta): boolean {
  if (FINAL.includes(prev.status)) return false;
  if (next.status === 'proposed' && prev.status !== 'proposed') return false;
  return true;
}

/** A yours step done by the person stays done when an older card says it still waits. */
function keepDone(prev: BotPlanMeta, next: BotPlanMeta): BotPlanMeta {
  const was = new Set(prev.steps.filter((s) => s.action === 'yours' && s.status === 'done').map((s) => s.id));
  if (!was.size || !next.steps.some((s) => was.has(s.id) && s.status === 'yours')) return next;
  const steps = next.steps.map((s) => (was.has(s.id) && s.status === 'yours' ? prev.steps.find((p) => p.id === s.id)! : s));
  return { ...next, steps, yours_left: steps.filter((s) => s.action === 'yours' && s.status === 'yours').length };
}

/** Card state: the live card (newer) over the message's meta, unless it would take a finished plan back. */
export function botPlanView(meta: BotPlanMeta, live?: BotPlanMeta | null): BotPlanMeta {
  if (!live || live.plan_id !== meta.plan_id) return meta;
  return mayReplace(meta, live) ? keepDone(meta, live) : meta;
}

/**
 * Keeps the latest plan card per plan: from a `bot_action_updated` whose `action.plan` is set (one
 * per step while it applies or undoes), from a plan route's reply (`{plan, results}` or the card).
 */
export function applyBotPlan(map: Record<string, BotPlanMeta>, raw: unknown): Record<string, BotPlanMeta> {
  const card = parseBotPlanMeta(raw);
  if (!card) return map;
  const prev = map[card.plan_id];
  if (prev && !mayReplace(prev, card)) return map;
  return { ...map, [card.plan_id]: prev ? keepDone(prev, card) : card };
}

/** The plan card a reply or event carries: `{plan}` (apply, undo, a step event's action) or the card itself. */
export function planOf(reply: unknown): unknown {
  if (reply && typeof reply === 'object' && !Array.isArray(reply) && 'plan' in reply) return (reply as { plan: unknown }).plan;
  return reply;
}

export function planResults(reply: unknown): PlanStepResult[] {
  const r = reply && typeof reply === 'object' ? (reply as { results?: unknown }).results : null;
  if (!Array.isArray(r)) return [];
  return r
    .filter((x): x is Record<string, unknown> => !!x && typeof x === 'object')
    .map((x) => ({
      id: str(x.id) ?? '',
      step: typeof x.step === 'number' ? x.step : null,
      action: str(x.action) ?? '',
      summary: str(x.summary) ?? '',
      status: str(x.status) ?? '',
      reason: str(x.reason),
    }));
}

// ---------------------------------------------------------------------------
// What the card reads

export const isYours = (s: BotPlanStep) => s.action === 'yours';
/** The rows of the plan's list: every change and every destructive request, in step order. */
export const planRows = (m: BotPlanMeta) => m.steps.filter((s) => !isYours(s));
export const yoursSteps = (m: BotPlanMeta) => m.steps.filter(isYours);
/** Steps Apply runs (the ones `done` and `total` count). */
const safeSteps = (m: BotPlanMeta) => m.steps.filter((s) => !isYours(s) && !s.own_card);
/** Safe steps Apply tried and its tool refused, each with what the tool said. */
export const failedSteps = (m: BotPlanMeta) => safeSteps(m).filter((s) => s.status === 'declined' && !!s.reason);
/** Safe steps that went through (applied, or since undone on their own). */
export const madeSteps = (m: BotPlanMeta) => safeSteps(m).filter((s) => s.status === 'applied' || s.status === 'undone' || s.status === 'confirmed');
/** How many Undo all would put back. */
/** Apply finished but every step it ran was declined: the card must not read as success. */
export const nothingMade = (m: BotPlanMeta) => madeSteps(m).length === 0 && failedSteps(m).length > 0;
export const undoableSteps = (m: BotPlanMeta) => safeSteps(m).filter((s) => s.can_undo);

export const things = (n: number) => `${n} ${n === 1 ? 'thing' : 'things'}`;

export type RowState = 'todo' | 'done' | 'current' | 'waiting' | 'undone' | 'failed' | 'stays' | 'own' | 'own_done' | 'not_done';

/** One row's state on the card: what its icon and text alternative say. */
export function rowState(m: BotPlanMeta, s: BotPlanStep, opts: { busy?: 'apply' | 'undo' | null } = {}): RowState {
  if (s.own_card) return s.status === 'pending' ? 'own' : 'own_done';
  const applying = m.status === 'applying' || (opts.busy === 'apply' && m.status === 'proposed');
  const undoing = m.status === 'undoing' || (opts.busy === 'undo' && m.status === 'applied');
  if (s.status === 'declined') return s.reason ? 'failed' : 'not_done';
  if (s.status === 'undone') return 'undone';
  if (applying) {
    if (s.status !== 'pending') return 'done';
    const next = safeSteps(m).find((x) => x.status === 'pending');
    return next?.id === s.id ? 'current' : 'waiting';
  }
  if (undoing) {
    // Undo all goes newest first: the newest step that can still go back is the one going now.
    const can = undoableSteps(m);
    const going = can[can.length - 1];
    return going?.id === s.id ? 'current' : 'done';
  }
  if (m.status === 'proposed') return 'todo';
  if (m.status === 'undone' && s.status === 'applied') return 'stays';
  return s.status === 'applied' || s.status === 'confirmed' ? 'done' : 'todo';
}

export const ROW_ALT: Record<RowState, string> = {
  todo: 'to do',
  done: 'done',
  current: 'setting up',
  waiting: 'waiting',
  undone: 'undone',
  failed: 'not done',
  stays: 'stays',
  own: 'needs your OK',
  own_done: 'decided on its own card',
  not_done: 'not done',
};

/** Plain words for the kind of thing a row changes (the key column). */
export const KIND_WORDS: Record<string, string> = {
  routine: 'Routine',
  bot: 'Bot',
  team: 'Team',
  channel: 'Channel',
  space: 'Space',
  settings: 'Setting',
  pocket: 'Pocket app',
  profile: 'Account',
};

/** Where the person does a yours step, in the app's real labels. */
export const NEED_WHERE: Record<YoursNeed, string> = {
  key: 'Settings › This space › Apps & accounts',
  sign_in: 'Settings › This space › Apps & accounts',
  payment: 'The provider’s own page, in your browser',
  email: 'Your own email, as a draft you send',
  notify_token: 'Settings › All spaces › Notifications',
};

/** The button the person taps once they've done their step. */
export const NEED_DONE: Record<YoursNeed, string> = {
  key: 'I added it',
  sign_in: 'I signed in',
  payment: 'I paid',
  email: 'I sent it',
  notify_token: 'I added it',
};

/** The server's Undo all refusal when a newer change touched one of the plan's things (kg3a). */
export const isUndoConflict = (err: unknown) => err instanceof ApiError && err.status === 409 && /^Something changed after this/i.test(err.message);

const enc = encodeURIComponent;

export const botPlansApi = {
  get: (id: string) => call<unknown>('GET', `/api/bot-plans/${enc(id)}`),
  apply: (id: string) => call<unknown>('POST', `/api/bot-plans/${enc(id)}/apply`),
  undo: (id: string) => call<unknown>('POST', `/api/bot-plans/${enc(id)}/undo`),
  decline: (id: string) => call<unknown>('POST', `/api/bot-plans/${enc(id)}/decline`),
  stepDone: (id: string, step: number) => call<unknown>('POST', `/api/bot-plans/${enc(id)}/steps/${step}/done`),
};

// ---------------------------------------------------------------------------
// Header and status line

export type PlanBusy = 'apply' | 'undo' | 'decline' | null;
export type PlanTone = 'info' | 'work' | 'ok' | 'off';
const cap = (s: string) => (s ? s.charAt(0).toUpperCase() + s.slice(1) : s);
const stop = (s: string) => s.trim().replace(/[.!]+$/, '');

/** What the card shows now: a tapped Apply or Undo all reads as running until the server says more. */
export function shownStatus(m: BotPlanMeta, busy: PlanBusy): BotPlanStatus {
  if (busy === 'apply' && m.status === 'proposed') return 'applying';
  if (busy === 'undo' && m.status === 'applied') return 'undoing';
  return m.status;
}

/** How many things the plan is about: what Apply runs, or its rows when Apply runs none of them. */
const planSize = (m: BotPlanMeta) => m.total || planRows(m).length;

export function planHeader(m: BotPlanMeta, bot: string, busy: PlanBusy = null): string {
  const n = planSize(m);
  switch (shownStatus(m, busy)) {
    case 'proposed':
      return `${bot} wants to set up ${things(n)}`;
    case 'applying':
      return `${bot} is setting up ${things(n)}`;
    case 'undoing':
      return `${bot} is undoing ${things(undoableSteps(m).length || n)}`;
    case 'declined':
      return `${bot} wanted to set up ${things(n)}`;
    default:
      if (nothingMade(m)) return `${bot} couldn’t set up ${n === 1 ? 'the one thing' : `any of the ${n} things`}`;
      return `${bot} set up ${things(madeSteps(m).length)}`;
  }
}

/**
 * A step Apply did only in part: the part of its answer meant for the person. What comes before it
 * tells the bot what was saved. The words are `settings_update`'s (src/server/bot_actions.rs).
 */
export function notAllSaved(reason: string | null): string | null {
  const at = reason?.indexOf('Not everything was saved: ') ?? -1;
  return at < 0 ? null : reason!.slice(at);
}

/** The status line, from the meta and (for what stays after Undo all) the last reply's results. */
export function planStatus(m: BotPlanMeta, busy: PlanBusy = null, results: PlanStepResult[] = []): { label: string; tone: PlanTone } {
  const n = planSize(m);
  switch (shownStatus(m, busy)) {
    case 'proposed':
      return {
        label: m.total === 0 ? 'Nothing changes on this card. Each change asks you on its own card.' : n === 1 ? 'Nothing changes until you tap. Undo takes it back.' : `Nothing changes until you tap. One Undo takes back all ${n}.`,
        tone: 'info',
      };
    case 'applying':
      return { label: `Setting up ${m.done} of ${m.total}… Undo all comes back when it’s finished.`, tone: 'work' };
    case 'undoing':
      return { label: 'Putting it all back, newest first…', tone: 'work' };
    case 'declined':
      return { label: 'Declined. Nothing changed.', tone: 'off' };
    case 'undone': {
      const back = m.steps.filter((s) => !isYours(s) && !s.own_card && s.status === 'undone').length;
      const stays = planRows(m).filter((s) => rowState(m, s) === 'stays');
      if (!stays.length) return { label: back === 1 ? 'Undone. It’s back the way it was.' : `Undone. All ${back} are back the way they were.`, tone: 'off' };
      const named = stays.map((s) => {
        const why = results.find((r) => r.id === s.id && r.reason)?.reason;
        return why ? `${cap(stop(s.summary))}: ${stop(why)}.` : `${cap(stop(s.summary))} stays.`;
      });
      return { label: `Undone. ${back} ${back === 1 ? 'is' : 'are'} back the way ${back === 1 ? 'it was' : 'they were'}. ${named.join(' ')}`, tone: 'off' };
    }
    default: {
      const made = madeSteps(m).length;
      const failed = failedSteps(m);
      const lead = `Done. ${made} of ${m.total}.`;
      // Only a clean "Done. N of N." reads as success; anything that didn't go through is info.
      if (!made && failed.length) return { label: 'Nothing went through. Each row says why.', tone: 'info' };
      if (failed.length === 1) return { label: `${lead} One didn’t go through: ${stop(failed[0].reason!)}.`, tone: 'info' };
      if (failed.length > 1) return { label: `${lead} ${failed.length} didn’t go through; each one says why.`, tone: 'info' };
      return { label: lead, tone: 'ok' };
    }
  }
}

/** A yours step's status line: what still works without it. */
export function yoursStatus(m: BotPlanMeta, s: BotPlanStep, bot: string): { label: string; tone: PlanTone } {
  if (s.status === 'done') return { label: s.note ?? `Done, by you. Nothing for ${bot} to undo.`, tone: 'ok' };
  if (s.status === 'declined' || m.status === 'declined') return { label: 'Declined with the plan. Nothing to do.', tone: 'off' };
  if (m.status === 'undone') return { label: 'The plan was undone, so this isn’t needed now.', tone: 'off' };
  if (m.status === 'proposed') return { label: 'Set it all up leaves this one to you. The rest works without it.', tone: 'info' };
  const made = madeSteps(m).filter((x) => x.status === 'applied').length;
  return { label: made ? `The other ${made} are done and work without it.` : 'Nothing else waits for this.', tone: 'info' };
}

/** Whether the person can still mark a yours step done (the server answers 409 otherwise). */
export const yoursOpen = (m: BotPlanMeta, s: BotPlanStep) => s.status === 'yours' && ['proposed', 'applying', 'applied'].includes(m.status);
