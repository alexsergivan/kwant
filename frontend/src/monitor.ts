// new-look-monitor B2a (audit.md §4 Monitor): what the "N working · View" pill and its popover list. One row per bot
// in this space with a running turn, from the same busy lines and the same needs-you set the sidebar uses
// (chatsTab.workingIds), so the pill, the bot rows and the phone Chats "Working" section always agree. A bot that
// waits on the person is not listed: it is in Needs you. Nor is one parked on a usage limit: it has no turn to stop.
import { workingIds } from './chatsTab';

export interface MonitorTurn {
  turn_id: string;
  kwant_id: string;
  context_id: string;
  thread_id: string | null;
  state: 'queued' | 'running';
  since?: string;
}

export interface MonitorRow<K> {
  kwant: K;
  /** The sidebar's busy line ("Working on #launch"). */
  line: string;
  /** Its longer form, for the tooltip, when there is one. */
  title?: string;
  /** The turn Open goes to and Stop stops: the bot's running turn, else its oldest one. */
  turn: MonitorTurn | null;
  /** When that turn started (ms), when the server said. */
  since: number | null;
}

export function monitorRows<K extends { id: string; name: string }>(
  kwants: K[],
  busy: Readonly<Record<string, string>>,
  titles: Readonly<Record<string, string>>,
  needs: ReadonlySet<string>,
  turns: readonly MonitorTurn[],
): MonitorRow<K>[] {
  return workingIds(kwants, busy as Record<string, string>, needs as Set<string>).map((k) => {
    const mine = turns
      .filter((t) => t.kwant_id === k.id)
      .sort((a, b) => (a.state === b.state ? (a.since ?? '').localeCompare(b.since ?? '') : a.state === 'running' ? -1 : 1));
    const turn = mine[0] ?? null;
    const at = turn?.since ? Date.parse(turn.since) : NaN;
    const title = titles[k.id];
    return { kwant: k, line: busy[k.id], title: title && title !== busy[k.id] ? title : undefined, turn, since: Number.isFinite(at) ? at : null };
  });
}

/** The pill's words: "1 working · View". */
export const monitorPillLabel = (n: number) => `${n} working`;
