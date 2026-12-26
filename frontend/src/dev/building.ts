// df6b frameworks-building-tab (Iris): the Dev desk's Building tab. Reads Juno's per-team changes list
// (stage-engine #1499, stage-gates #1511: GET /api/teams/:id/changes, person-only, newest first) for every
// coding team of the space, and says, per change, which step it is on, who is on it and where it waits for
// the person. Design: autonomy/frameworks-design/design.md §3 (Mira).
//
// The app never moves a step or decides a gate here: every status, file and test result is the server's.
// "Who" per step comes from the team's hats (df2) and the Framework's step roles, the same rule as the
// server's own `wearer` (stage_engine.rs); the API has no per-step bot yet (impl.md "For Juno").

import { personFetch } from '../auth';
import type { Framework, Hat } from '../frameworks';

/** The server's five, plus 'unconfirmed': display only, never parsed. On an ended change (closed_at set) a step the
 * server left `waiting` (tests failed, or no proof: stage_engine.rs end()) can no longer be answered, so the card
 * shows it as not confirmed instead of waiting for you (see shownChange). */
export type StepStatus = 'done' | 'now' | 'waiting' | 'skipped' | 'upcoming' | 'unconfirmed';
const STATUSES: StepStatus[] = ['done', 'now', 'waiting', 'skipped', 'upcoming'];

export interface ChangeStep {
  id: string;
  label: string;
  status: StepStatus;
  file_path: string | null;
  file_url: string | null;
  gate_id: string | null;
}

export interface Change {
  change_id: string;
  title: string;
  team_id: string;
  lead_bot_id: string;
  branch: string | null;
  framework_id: string;
  path: string;
  created_at: string;
  pr_number: number | null;
  tests_passed: boolean | null;
  steps: ChangeStep[];
  fallback_reason: string | null;
  closed_at: string | null;
  /** The gate's question id (its Needs-you card in the team chat), when a step waits for the person. */
  gate_id: string | null;
  /** What waits, in the server's words, when it isn't an approval: a review that still found things. */
  gate_line: string | null;
}

const str = (v: unknown): string | null => (typeof v === 'string' && v.trim() ? v : null);

/** Only http(s) links ever reach an href. */
const safeUrl = (v: unknown): string | null => {
  const s = str(v);
  if (!s) return null;
  try {
    const u = new URL(s);
    return u.protocol === 'https:' || u.protocol === 'http:' ? u.href : null;
  } catch {
    return null;
  }
};

function parseStep(raw: unknown): ChangeStep | null {
  if (!raw || typeof raw !== 'object') return null;
  const s = raw as Record<string, unknown>;
  const id = str(s.id);
  if (!id || !STATUSES.includes(s.status as StepStatus)) return null;
  return {
    id,
    label: str(s.label) ?? id,
    status: s.status as StepStatus,
    file_path: str(s.file_path),
    file_url: safeUrl(s.file_url),
    gate_id: str(s.gate_id),
  };
}

/** One change, or null when its shape is wrong (no id, no title, no steps, or a step the app can't read). */
export function parseChange(raw: unknown): Change | null {
  if (!raw || typeof raw !== 'object') return null;
  const c = raw as Record<string, unknown>;
  const change_id = str(c.change_id);
  const title = str(c.title);
  const team_id = str(c.team_id);
  if (!change_id || !title || !team_id || !Array.isArray(c.steps) || !c.steps.length) return null;
  const steps = c.steps.map(parseStep);
  if (steps.some((s) => !s)) return null;
  const gate = c.gate && typeof c.gate === 'object' ? (c.gate as Record<string, unknown>) : null;
  const pr = c.pr_number;
  return {
    change_id,
    title,
    team_id,
    lead_bot_id: str(c.lead_bot_id) ?? '',
    branch: str(c.branch),
    framework_id: str(c.framework_id) ?? 'kwant',
    path: str(c.path) ?? 'all',
    created_at: str(c.created_at) ?? '',
    pr_number: typeof pr === 'number' && Number.isInteger(pr) && pr > 0 ? pr : null,
    // The holo sticker needs a real check: only a literal true counts.
    tests_passed: c.tests_passed === true ? true : c.tests_passed === false ? false : null,
    steps: steps as ChangeStep[],
    fallback_reason: str(c.fallback_reason),
    closed_at: str(c.closed_at),
    gate_line: gate && str(gate.tab_line),
    gate_id: (gate && str(gate.gate_id)) ?? (steps as ChangeStep[]).find((s) => s.gate_id)?.gate_id ?? null,
  };
}

export function parseChanges(raw: unknown): Change[] {
  if (!Array.isArray(raw)) throw new Error('The steps came back in a shape this app doesn’t know.');
  return raw.map(parseChange).filter((c): c is Change => !!c);
}

// ---------------------------------------------------------------------------
// What the card shows

export type ChangeState = 'waiting' | 'building' | 'done' | 'ended';

/** Closed first: a closed change with a step left `waiting` ended without that step confirmed ('ended'; nothing
 * for the person to answer), else it is done. An open change waits when a step waits for the person, is done
 * when no step is left to do, else it is building. */
export function changeState(c: Change): ChangeState {
  if (c.closed_at) return c.steps.some((s) => s.status === 'waiting') ? 'ended' : 'done';
  if (c.steps.some((s) => s.status === 'waiting')) return 'waiting';
  if (!c.steps.some((s) => s.status === 'now' || s.status === 'upcoming')) return 'done';
  return 'building';
}

/** The step an ended change stopped at (the one the server left `waiting`). */
export const endedStep = (c: Change): ChangeStep | null => (c.closed_at ? c.steps.find((s) => s.status === 'waiting') ?? null : null);

/** What the strip draws: on an ended change a `waiting` step shows as 'unconfirmed' (neutral, no amber). */
export function shownChange(c: Change): Change {
  if (changeState(c) !== 'ended') return c;
  return { ...c, steps: c.steps.map((s) => (s.status === 'waiting' ? { ...s, status: 'unconfirmed' as const } : s)) };
}

/** design.md §3: the Tested sticker only when the review step's test check passed (`tests_passed: true`). */
export const earnsTested = (c: Change): boolean => c.tests_passed === true;

/** The step the card points at: on an ended change's shown copy the unconfirmed one (later steps are `skipped`,
 *  so the last reached would name the wrong step), else the waiting one, else the one in progress, else the last reached. */
export function currentIndex(c: Change): number {
  const u = c.steps.findIndex((s) => s.status === 'unconfirmed');
  if (u >= 0) return u;
  const w = c.steps.findIndex((s) => s.status === 'waiting');
  if (w >= 0) return w;
  const n = c.steps.findIndex((s) => s.status === 'now');
  if (n >= 0) return n;
  return furthestReached(c);
}

/** The last step that isn't upcoming (connectors are accent up to here, hairline after). -1 when none. */
export function furthestReached(c: Change): number {
  for (let i = c.steps.length - 1; i >= 0; i--) if (c.steps[i].status !== 'upcoming') return i;
  return -1;
}

const STATUS_WORDS: Record<StepStatus, string> = {
  done: 'done',
  now: 'in progress',
  waiting: 'waiting for you',
  skipped: 'skipped',
  upcoming: 'not started',
  unconfirmed: 'not confirmed',
};
/** "PRD, waiting for you" (design.md §3, one aria-label per node). */
export const stepAria = (s: ChangeStep): string => `${s.label}, ${STATUS_WORDS[s.status]}`;

/** "BMad Method · All steps", "BMad Method · Fewer steps", or the Framework's own name. The name comes from
 * GET /api/frameworks; until that list is read (or for a Framework it doesn't have) there is no chip. */
export function frameworkChip(c: Change, list: Framework[] | null): string | null {
  const f = list?.find((x) => x.id === c.framework_id);
  if (!f) return null;
  // Only a Framework with two paths names the path (design.md §6: kwant default teams see no path).
  if (!f.short_steps?.length) return f.name;
  return `${f.name} · ${c.path === 'fewer' ? 'Fewer steps' : 'All steps'}`;
}

export interface BotName {
  id: string;
  name: string;
  avatar?: string;
}

/** Who wears a step, the server's rule: the bots whose hat has the step's role, else the lead. */
export function stepWearers(c: Change, stepId: string, framework: Framework | undefined, hats: Hat[] | undefined): string[] {
  const role = framework?.steps.find((s) => s.id === stepId)?.role_id;
  const ids = role ? (hats ?? []).filter((h) => h.role_ids.includes(role)).map((h) => h.bot_id) : [];
  return ids.length ? ids : c.lead_bot_id ? [c.lead_bot_id] : [];
}

/** The one bot on a step now: the first that isn't the lead, else the lead (stage_engine.rs `wearer`). */
export function stepDoer(c: Change, stepId: string, framework: Framework | undefined, hats: Hat[] | undefined): string | null {
  const ids = stepWearers(c, stepId, framework, hats);
  return ids.find((id) => id !== c.lead_bot_id) ?? ids[0] ?? null;
}

/** "Pip and Bea", "Otto, Pip and Bea". */
export const joinNames = (names: string[]): string =>
  names.length <= 1 ? names.join('') : `${names.slice(0, -1).join(', ')} and ${names[names.length - 1]}`;

/** The strip's sub-line under a step (design.md §3 table). */
export function stepSub(s: ChangeStep, names: { doer: string | null; wearers: string[] }): string {
  switch (s.status) {
    case 'now':
      return names.doer ? `${names.doer} is on it` : 'In progress';
    case 'waiting':
      return 'Waiting for you';
    case 'skipped':
      return 'Skipped';
    case 'unconfirmed':
      return 'Not confirmed';
    default:
      return joinNames(names.wearers);
  }
}

/** "Done · 6 steps, 1 skipped": what the steps say, counted as listed (phone strip on a finished card). */
export function doneLine(c: Change): string {
  const skipped = c.steps.filter((s) => s.status === 'skipped').length;
  const done = c.steps.length - skipped;
  return `${done} ${done === 1 ? 'step' : 'steps'}${skipped ? `, ${skipped} skipped` : ''}`;
}

/** Open = not closed (closed_at null) and a step still to do. The tab count, and the ones that wait for the
 * person (amber). A closed change never counts, whatever its steps say. */
export function buildingCounts(changes: Change[] | null): { open: number; waiting: number } {
  const open = (changes ?? []).filter((c) => c.closed_at == null && changeState(c) !== 'done');
  return { open: open.length, waiting: open.filter((c) => changeState(c) === 'waiting').length };
}

/** "09:41" today, "Yesterday", else "Nov 30". Local time, 24-hour. */
export function changeTime(iso: string, now: number = Date.now()): string {
  const t = Date.parse(iso);
  if (!Number.isFinite(t)) return '';
  const d = new Date(t);
  const today = new Date(now);
  const day = (x: Date) => new Date(x.getFullYear(), x.getMonth(), x.getDate()).getTime();
  const diff = Math.round((day(today) - day(d)) / 86_400_000);
  if (diff <= 0) return `${String(d.getHours()).padStart(2, '0')}:${String(d.getMinutes()).padStart(2, '0')}`;
  if (diff === 1) return 'Yesterday';
  return d.toLocaleDateString('en-US', { month: 'short', day: 'numeric' });
}

/** "@web-team" from "Web team", for the empty state's hint. */
export const teamHandle = (name: string): string =>
  `@${name
    .trim()
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, '-')
    .replace(/^-+|-+$/g, '')}`;

// ---------------------------------------------------------------------------
// One shared list per space: the tab and the sidebar row read the same changes.

export interface BuildingTeam {
  id: string;
  name: string;
  /** The team's hats under its Framework (df2 team payload). */
  hats?: Hat[];
}

export interface BuildingData {
  changes: Change[] | null;
  loading: boolean;
  error: string | null;
  /** Every team answered 404 (a server before df3a): the tab doesn't show. */
  missing: boolean;
}

const EMPTY: BuildingData = { changes: null, loading: false, error: null, missing: false };
const data = new Map<string, BuildingData>();
const listeners = new Set<() => void>();
const inflight = new Map<string, Promise<void>>();

function set(space: string, patch: Partial<BuildingData>) {
  data.set(space, { ...(data.get(space) ?? EMPTY), ...patch });
  listeners.forEach((l) => l());
}

class HttpError extends Error {
  constructor(readonly status: number) {
    super(`HTTP ${status}`);
  }
}

async function teamChanges(team: string, send: typeof fetch): Promise<Change[]> {
  const res = await send(`/api/teams/${encodeURIComponent(team)}/changes`, { cache: 'no-store' });
  if (!res.ok) throw new HttpError(res.status);
  return parseChanges(await res.json());
}

const byNewest = (a: Change, b: Change) => (Date.parse(b.created_at) || 0) - (Date.parse(a.created_at) || 0);

export const buildingStore = {
  get: (space: string): BuildingData => data.get(space) ?? EMPTY,
  subscribe(l: () => void) {
    listeners.add(l);
    return () => void listeners.delete(l);
  },
  /** Reads every coding team's changes; concurrent calls share one round. */
  load(space: string, teams: BuildingTeam[], send: typeof fetch = (u, i) => personFetch(u as string, i)): Promise<void> {
    const key = `${space}\u0000${teams.map((t) => t.id).join(',')}`;
    const running = inflight.get(key);
    if (running) return running;
    if (!teams.length) {
      set(space, { changes: [], loading: false, error: null, missing: false });
      return Promise.resolve();
    }
    set(space, { loading: true });
    const p = Promise.allSettled(teams.map((t) => teamChanges(t.id, send)))
      .then((rs) => {
        const ok = rs.filter((r): r is PromiseFulfilledResult<Change[]> => r.status === 'fulfilled');
        const failed = rs.filter((r): r is PromiseRejectedResult => r.status === 'rejected');
        // A team the server doesn't know (deleted since) is 404 too: only all-404 means "no route".
        const missing = !ok.length && failed.every((r) => r.reason instanceof HttpError && r.reason.status === 404);
        const changes = ok.flatMap((r) => r.value).sort(byNewest);
        const real = failed.filter((r) => !(r.reason instanceof HttpError && r.reason.status === 404));
        set(space, {
          changes: missing ? null : changes,
          loading: false,
          missing,
          error: real.length ? 'Can’t read the steps' : null,
        });
      })
      .finally(() => inflight.delete(key));
    inflight.set(key, p);
    return p;
  },
  /** Tests and shots. */
  _set: (space: string, patch: Partial<BuildingData>) => set(space, patch),
  _reset() {
    data.clear();
    inflight.clear();
  },
};
