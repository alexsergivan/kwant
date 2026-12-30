// routine-run-again (Mira's routine-for-a-week pass, fix 2): a failed routine run gets one Run again button in
// Needs you and in its Inbox row, and the routine_failed toast opens the routine. Pure, so node tests cover it.
import type { AwayItem } from './away';
import { continuityApi, type NotifyEvent, type Routine, type RoutineRun } from './continuity';
import { waitsFor } from './routineRow';
import { isWaitingRun } from './spendStop';

/** The run statuses that leave a routine run in Needs you (`FAILED_RUNS`, src/db/away.rs). */
const FAILED: ReadonlySet<string> = new Set(['error', 'incomplete', 'needs_you']);

/**
 * The routine a failed run's Run again starts: its `routine_id` (Vega's #1114). Null for a run that didn't fail,
 * for any other kind, and on an older server that leaves the field out; then no button shows.
 */
export function runAgainId(item: Pick<AwayItem, 'kind' | 'status'> & { routine_id?: unknown }): string | null {
  if (item.kind !== 'routine_run' || !FAILED.has(item.status)) return null;
  return typeof item.routine_id === 'string' && item.routine_id.trim() ? item.routine_id : null;
}

export type RunAgainResult = 'started' | 'skipped';

/** Run again: the same call as Routines' Run now. The item leaves Needs you on its own once the run starts. */
export async function runAgain(
  item: Pick<AwayItem, 'kind' | 'status'> & { routine_id?: unknown },
  run: (id: string) => Promise<Pick<RoutineRun, 'status'>> = continuityApi.runRoutine,
): Promise<RunAgainResult> {
  const id = runAgainId(item);
  if (!id) throw new Error('this run has no routine to run again');
  const r = await run(id);
  return r && r.status === 'skipped' ? 'skipped' : 'started';
}

/**
 * waiting-routine-looks-waiting: a `routine_failed` notice about a routine that waits for a sign-in or a key
 * (`Routine "<name>" is waiting`, src/server/sign_in_hold.rs). Nothing failed, and Run now can't work yet.
 */
export const isWaitingTitle = (title: string | null | undefined): boolean => /^Routine "[\s\S]*" is waiting$/.test((title ?? '').trim());

/**
 * A notice's title without its space. With several active spaces the server puts `<space> · ` in front
 * (`send_notification`, src/server/continuity.rs); with one it sends `space_name` but leaves the title alone. Only the
 * notice's own space name comes off, once: names can contain " · ", so the title is never split there. The server
 * flattens whitespace in the title, not in `space_name`.
 */
function titleInSpace(n: Pick<NotifyEvent, 'title' | 'space_name'>): string {
  const title = (n.title ?? '').trim();
  const lead = `${(n.space_name ?? '').trim().replace(/\s+/g, ' ')} · `;
  return title.startsWith(lead) ? title.slice(lead.length) : title;
}

/** What tells a waiting routine's notice from a failed one's. */
type RoutineNotice = Pick<NotifyEvent, 'title' | 'space_name' | 'routine_id' | 'waiting_for'>;

/** The routine the notice names by id; null from an older server. */
const idInNotice = (n: Pick<NotifyEvent, 'routine_id'>): string | null => (typeof n.routine_id === 'string' && n.routine_id ? n.routine_id : null);

/**
 * Whether a `routine_failed` notice is about a routine that waits: `waiting_for` says so. A server that names the
 * routine by id would have sent it, so the title only counts on an older one, which sends neither.
 */
export const isWaitingNotice = (n: RoutineNotice): boolean => !!waitsFor(n) || (!idInNotice(n) && isWaitingTitle(titleInSpace(n)));

/** An in-app notice's tone: red only for a routine that failed, the amber clock for one that waits. */
export const noticeTone = (n: Pick<NotifyEvent, 'kind'> & RoutineNotice): 'bad' | 'warn' | 'news' =>
  n.kind !== 'routine_failed' ? 'news' : isWaitingNotice(n) ? 'warn' : 'bad';

/**
 * The routine a `routine_failed` notice from an older server is about. It carries no routine id, so: its bot, and the name in
 * its title (`Routine "<name>" failed`, src/server/scheduler.rs, or `… is waiting`). Two of that bot's routines with
 * the same name: the one whose last run failed (or, for a waiting title, waits), newest first. Null when none matches
 * (Routines then opens unfocused).
 */
export function routineOfNotice(n: Pick<NotifyEvent, 'kwant_id' | 'title' | 'space_name'>, routines: Routine[]): string | null {
  const title = titleInSpace(n);
  const m = /^Routine "([\s\S]*)" (?:failed|is waiting)$/.exec(title);
  if (!m) return null;
  const hits = namedOnBot(n.kwant_id, m[1], routines);
  if (hits.length < 2) return hits[0]?.id ?? null;
  const waiting = isWaitingTitle(title);
  const meant = (r: Routine) => Number(waiting ? isWaitingRun(r.last_status, r.last_error) : r.last_status === 'error' || r.last_status === 'incomplete');
  return [...hits].sort((a, b) => meant(b) - meant(a) || ran(b) - ran(a))[0].id;
}

const ran = (r: Routine) => (r.last_run_at ? Date.parse(r.last_run_at) || 0 : 0);
/** The matching rule a notice and a chat row share: that bot's routines with that exact name. */
const namedOnBot = (kwantId: string | null | undefined, name: string, routines: Routine[]) =>
  routines.filter((r) => r.kwant_id === kwantId && r.name === name);

/** Where a routine's chat row is: a bot's chat (its id), or a channel when no single bot is known. */
export interface RoutinePlace {
  kwantId?: string | null;
  channelId?: string | null;
}

/**
 * routine-row-opens-history: the routine a chat row ("Routine · <name>") is about. The message carries no routine id,
 * so: the chat's bot plus the name (as routineOfNotice); two of that bot's routines with one name, the one that ran
 * last. In a channel, the name among that channel's routines, only when exactly one matches. Null otherwise.
 */
export function routineByName(place: RoutinePlace, name: string, routines: Routine[]): string | null {
  if (!name) return null;
  if (place.kwantId) {
    const hits = namedOnBot(place.kwantId, name, routines);
    if (hits.length < 2) return hits[0]?.id ?? null;
    return [...hits].sort((a, b) => ran(b) - ran(a))[0].id;
  }
  if (place.channelId) {
    const hits = routines.filter((r) => r.channel_id === place.channelId && r.name === name);
    return hits.length === 1 ? hits[0].id : null;
  }
  return null;
}

/** What the toast's Open routine does: Routines opens at once, then focuses the routine once it is found. */
export interface OpenRoutineDeps {
  routines: () => Promise<Routine[]>;
  /** Space settings › Routines, unfocused. */
  openRoutines: () => void;
  /** Focus that routine's row (scroll, highlight, History open): on Run now (`run`) or on History (`history`). */
  focusRoutine: (id: string, mode: 'run' | 'history') => void;
}

/** The notice's own routine id decides; without one (an older server), the name in its title. */
export async function openFailedRoutine(n: Pick<NotifyEvent, 'kwant_id'> & RoutineNotice, deps: OpenRoutineDeps): Promise<string | null> {
  deps.openRoutines();
  let id = idInNotice(n);
  try {
    id ??= routineOfNotice(n, await deps.routines());
  } catch {
    // The list didn't load: Routines stays open, unfocused.
  }
  if (id) deps.focusRoutine(id, isWaitingNotice(n) ? 'history' : 'run');
  return id;
}

/** The chat row's History: Routines opens at once, then that routine with its History open, once it is found. */
export async function openRoutineHistory(place: RoutinePlace, name: string, deps: OpenRoutineDeps): Promise<string | null> {
  deps.openRoutines();
  let id: string | null = null;
  try {
    id = routineByName(place, name, await deps.routines());
  } catch {
    // The list didn't load: Routines stays open, unfocused.
  }
  if (id) deps.focusRoutine(id, 'history');
  return id;
}

/** The routine_failed toast's one button (it stays silent: no sound for this toast). */
export const failedRoutineToastAction = (onClick: () => void) => ({ label: 'Open routine', onClick });
