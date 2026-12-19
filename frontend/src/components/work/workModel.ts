// work-transparency slice 1: turn plan items and the turn's activity into what the Work tab shows. Pure, no React.
import type { ActivityStep } from '../../activity';
import { liveLines as liveLinesOf, type WorkLiveLine } from './liveLines';
import type { PlanStatus, WorkCounts, WorkJob, WorkPlan, WorkPlanItem, WorkState, WorkStep, WorkView } from './types';

const PLAN_STATUSES: PlanStatus[] = ['pending', 'in_progress', 'completed', 'dropped'];
/** The server caps a job at 50 items of 160 characters; the client keeps the same caps, whatever arrives. */
export const PLAN_CAP = 50;
export const TEXT_CAP = 160;
/** Without a plan, the path lists at most this many of the steps done so far (newest kept). */
export const NO_PLAN_STEPS = 12;

/** Plain one-line text: no control characters, no runs of spaces, at most TEXT_CAP characters. */
export function plainLine(v: unknown): string {
  if (typeof v !== 'string') return '';
  // eslint-disable-next-line no-control-regex
  const one = v.replace(/[\u0000-\u001f\u007f]+/g, ' ').replace(/\s+/g, ' ').trim();
  return one.length > TEXT_CAP ? `${one.slice(0, TEXT_CAP - 1).trimEnd()}…` : one;
}

/** Plan items from the wire, kept in the order given (the bot may move items: never sort). Junk is dropped. */
export function parsePlanItems(raw: unknown): WorkPlanItem[] {
  const list = Array.isArray(raw) ? raw : raw && typeof raw === 'object' && Array.isArray((raw as { items?: unknown }).items) ? (raw as { items: unknown[] }).items : [];
  const out: WorkPlanItem[] = [];
  const seen = new Set<string>();
  for (const r of list) {
    if (out.length >= PLAN_CAP) break;
    if (!r || typeof r !== 'object') continue;
    const o = r as Record<string, unknown>;
    const id = typeof o.id === 'string' ? o.id : '';
    const text = plainLine(o.text);
    if (!id || !text || seen.has(id)) continue;
    seen.add(id);
    const active = plainLine(o.active_text);
    out.push({
      id,
      n: typeof o.n === 'number' && Number.isFinite(o.n) ? o.n : out.length + 1,
      text,
      ...(active ? { active_text: active } : {}),
      status: PLAN_STATUSES.includes(o.status as PlanStatus) ? (o.status as PlanStatus) : 'pending',
      updated_at: typeof o.updated_at === 'string' ? o.updated_at : undefined,
      message_id: typeof o.message_id === 'string' ? o.message_id : undefined,
    });
  }
  return out;
}

/**
 * The contract's plan object (`activity.plan`), or null: no plan key, an unknown version, or no usable items all
 * read as "no plan", so the tab never invents steps. Counts are recomputed from the items when they disagree.
 */
export function parsePlan(raw: unknown): WorkPlan | null {
  if (!raw || typeof raw !== 'object' || Array.isArray(raw)) return null;
  const o = raw as Record<string, unknown>;
  if (o.v !== 1) return null;
  const items = parsePlanItems(o.items);
  const live = items.filter((p) => p.status !== 'dropped');
  if (!live.length) return null;
  const done = live.filter((p) => p.status === 'completed').length;
  const cur = typeof o.current === 'string' && live.some((p) => p.id === o.current && p.status === 'in_progress') ? (o.current as string) : null;
  return {
    v: 1,
    source: typeof o.source === 'string' ? o.source : undefined,
    updatedAt: typeof o.updated_at === 'string' ? o.updated_at : undefined,
    total: live.length,
    done,
    current: cur ?? live.find((p) => p.status === 'in_progress')?.id ?? null,
    truncated: typeof o.truncated === 'number' && o.truncated > 0 ? o.truncated : 0,
    items,
  };
}

/** Step N of M (s1-contract.md): N is the current item's place among non-dropped ones, else `done`. */
export function planCounts(plan: WorkPlan): WorkCounts {
  const live = plan.items.filter((p) => p.status !== 'dropped');
  const at = plan.current ? live.findIndex((p) => p.id === plan.current) : -1;
  const n = at >= 0 ? at + 1 : plan.done;
  const after = at >= 0 ? live.slice(at + 1) : live;
  const next = after.find((p) => p.status === 'pending')?.text ?? null;
  return { n, m: plan.total, next };
}

export interface WorkInput {
  loading?: boolean;
  error?: { request: string; status: string } | null;
  job?: WorkJob | null;
  /** The bot's plan for this job (parsePlan), or null when its engine shared none. */
  plan?: WorkPlan | null;
  /** The current (or last) turn's activity steps. */
  activity?: readonly ActivityStep[] | null;
  /** A turn is running now. */
  running?: boolean;
  /** The person stopped the job. */
  stopped?: boolean;
  /** A kwant check on a step failed (slice 3 fills this; fixtures and tests use it now). */
  checkFailed?: { stepId: string; note: string } | null;
  /** The reply that holds this job's steps. */
  messageId?: string;
}

const isLive = (s: ActivityStep) => s.kind !== 'thinking' && s.kind !== 'approval' && s.kind !== 'question';

/** The Now step's live lines (Iris's liveLines.ts: safe words, never a raw command), newest two, oldest first. */
export function liveLines(activity: readonly ActivityStep[] | null | undefined): WorkLiveLine[] {
  return liveLinesOf({ turnId: '', steps: [...(activity ?? [])], thinking: {} });
}

/** One live line as one plain line of text ("Editing parser.rs"). */
export const liveText = (l: WorkLiveLine) => (l.code ? `${l.verb} ${l.code}` : l.verb);

export function workView(input: WorkInput): WorkView {
  if (input.loading) return { state: 'loading', steps: [] };
  if (input.error) return { state: 'error', steps: [], error: input.error };
  const plan = input.plan ?? null;
  const activity = input.activity ?? [];
  const job = input.job ?? undefined;
  if (!plan && !activity.some(isLive)) return { state: 'empty', steps: [], job };

  if (!plan) {
    // No plan: what it did so far, honestly, and nothing about what comes next.
    const shown = activity.filter(isLive).slice(-NO_PLAN_STEPS);
    const steps: WorkStep[] = shown.map((s) => ({
      id: s.id,
      text: plainLine(s.title),
      status: s.status === 'running' || s.status === 'waiting' ? (input.running ? 'now' : 'done') : s.status === 'failed' ? 'failed' : s.status === 'stopped' ? 'next' : 'done',
      // The step the person stopped was not finished: never a Done tick (Mira A.2, B1).
      ...(s.status === 'stopped' ? { note: 'Stopped here' } : {}),
      startedAt: s.started_at,
      messageId: input.messageId,
    }));
    // No live lines here: without a plan the path rows already are the activity steps (Mira, B4: say it once).
    return { state: input.stopped ? 'stopped' : 'no_plan', job, steps, running: !!input.running };
  }

  // Given order, dropped items hidden (they are not counted either).
  const items = plan.items.filter((p) => p.status !== 'dropped');
  const steps: WorkStep[] = items.map((p) => {
    const base = { id: p.id, text: p.text, messageId: p.message_id ?? input.messageId };
    if (p.status === 'completed') return { ...base, status: 'done' as const };
    if (input.stopped) return { ...base, status: 'next' as const };
    // A turn that ended with the plan open: nothing is being worked on, so no step is drawn as Now (paused).
    if (p.id === plan.current && input.running) return { ...base, text: input.running && p.active_text ? p.active_text : p.text, status: 'now' as const, startedAt: p.updated_at };
    return { ...base, status: 'next' as const };
  });
  // No current item while a turn runs (Codex todo_list): Now comes from the live steps, never from a guessed item.
  const live = input.running ? liveLines(activity) : [];
  if (input.running && !input.stopped && !plan.current && live.length) {
    const firstOpen = steps.findIndex((s) => s.status === 'next');
    const now: WorkStep = { id: 'live', text: liveText(live[live.length - 1]), status: 'now', messageId: input.messageId };
    steps.splice(firstOpen >= 0 ? firstOpen : steps.length, 0, now);
  }
  if (input.checkFailed) {
    const s = steps.find((x) => x.id === input.checkFailed!.stepId);
    if (s) {
      s.status = 'failed';
      s.note = plainLine(input.checkFailed.note);
    }
  }
  const allDone = plan.done >= plan.total;
  const state: WorkState = input.stopped
    ? 'stopped'
    : steps.some((s) => s.status === 'failed')
      ? 'failed'
      : allDone && !input.running
        ? 'finished'
        : input.running
          ? 'working'
          : 'paused';
  return {
    state,
    // Slice 1 never receives a kwant check, so holo can only show on a finished job a later slice marks checked.
    job: state === 'finished' ? job : job ? { ...job, checked: false } : undefined,
    steps,
    running: !!input.running,
    live: input.running ? live : undefined,
    counts: planCounts(plan),
    planUpdatedAt: plan.updatedAt,
  };
}

/** For the strip's second line (Iris): "Step N of M" and the next step's title. Null without a plan. */
export function stepCounts(view: WorkView): WorkCounts | null {
  return view.counts ?? null;
}

/**
 * "Step 4 of 7", "Last job: 7 of 7 steps done", "7 steps planned", "3 steps so far", "You stopped it at step 3 of 5",
 * "You stopped it after 3 steps", "Paused at step 4 of 7". The header adds the clock for stopped and paused, and
 * "finished 29 h ago" for the last job (WorkTab).
 */
export function stepLine(view: WorkView): string {
  if (view.state === 'stopped' && !view.counts) {
    const k = view.steps.length;
    return `You stopped it after ${k} ${k === 1 ? 'step' : 'steps'}`;
  }
  if (view.state === 'no_plan') {
    const k = view.steps.length;
    return `${k} ${k === 1 ? 'step' : 'steps'} so far`;
  }
  const c = view.counts;
  if (!c) return '';
  // No turn runs: the last job, quietly, never the current one (F12). WorkTab adds "finished 29 h ago".
  if (view.state === 'finished') return `Last job: ${c.m} of ${c.m} steps done`;
  if (view.state === 'stopped') return `You stopped it at step ${Math.max(c.n, 1)} of ${c.m}`;
  if (view.state === 'paused' && c.n > 0) return `Paused at step ${Math.min(c.n, c.m)} of ${c.m}`;
  if (c.n >= c.m) return `Step ${c.m} of ${c.m}`;
  if (c.n === 0) return `${c.m} ${c.m === 1 ? 'step' : 'steps'} planned`;
  return `Step ${c.n} of ${c.m}`;
}
