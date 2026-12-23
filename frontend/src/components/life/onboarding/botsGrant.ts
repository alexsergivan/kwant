// "My bots may use it too" (Mira 7, Lin's #2574). The tick is on only when the server says so: it is read from
// `GET /api/life/sources` when the step opens, and a change shows nothing until its answer is back. A second sign-in for
// the bots leaves it off while kwant asks every few seconds whether that sign-in is finished.
import { useCallback, useEffect, useRef, useState } from 'react';
import { LifeApiError } from '../../../life/settings';
import { BOTS_FAILED, botsFailed, botsKeepWaiting, onboardingSource, type BotsAnswer, type BotsSeen } from '../../../life/onboarding';

const ASK_MS = 3000;
const ASK_FOR_MS = 10 * 60 * 1000;
const WAITING = 'Finish signing in for your bots. It’s off until then.';

export interface BotsRow {
  /** False hides the tick: this server or this app doesn't offer it. */
  offered: boolean;
  on: boolean;
  busy: boolean;
  /** The bots' own sign-in is open in another tab. */
  waiting: { url: string | null } | null;
  /** Said under the tick. */
  note: string | null;
}
const OFF: BotsRow = { offered: true, on: false, busy: false, waiting: null, note: null };

/**
 * A row after the list is read again, which also happens when another app connects. The list only knows saved grants, so
 * a change still being answered or a sign-in still open keeps its lines, unless the list says that sign-in is finished.
 */
export function seenRow(old: BotsRow | undefined, seen: BotsSeen | undefined): BotsRow {
  if (!seen) return { ...OFF, offered: false };
  if (old?.busy || (old?.waiting && seen.offered && !seen.on)) return old;
  return { ...OFF, ...seen, note: old && !old.waiting && old.on === seen.on ? old.note : null };
}

export interface BotsGrants {
  load: 'loading' | 'bad' | 'ok';
  row: (sourceId: string) => BotsRow;
  set: (sourceId: string, on: boolean) => Promise<void>;
  reload: () => void;
}

/** `ids` are the connected Composio sources on screen; `onStale` reloads the tiles when the server has lost one. */
export function useBotsGrants(spaceId: string, ids: string[], onStale: () => void): BotsGrants {
  const [load, setLoad] = useState<BotsGrants['load']>('loading');
  const [rows, setRows] = useState<Record<string, BotsRow>>({});
  const [again, setAgain] = useState(0);
  // Each change gets a number: an answer to an older one (a slow list, a poll after Cancel) is dropped.
  const turn = useRef<Record<string, number>>({});
  const timers = useRef<Record<string, number>>({});
  const alive = useRef(true);
  const stale = useRef(onStale);
  stale.current = onStale;

  useEffect(() => {
    alive.current = true;
    return () => {
      alive.current = false;
      Object.values(timers.current).forEach((t) => window.clearTimeout(t));
    };
  }, []);

  const key = [...ids].sort().join(' ');
  useEffect(() => {
    if (!key) return;
    let live = true;
    const before = { ...turn.current };
    setLoad((l) => (l === 'ok' ? l : 'loading'));
    onboardingSource.botsSeen(spaceId).then(
      (seen) => {
        if (!live) return;
        setRows((m) => {
          const n = { ...m };
          for (const id of key.split(' ')) if (turn.current[id] === before[id]) n[id] = seenRow(m[id], seen[id]);
          return n;
        });
        setLoad('ok');
      },
      () => live && setLoad('bad'),
    );
    return () => {
      live = false;
    };
  }, [spaceId, key, again]);

  const put = (id: string, patch: Partial<BotsRow>) => setRows((m) => ({ ...m, [id]: { ...(m[id] ?? OFF), ...patch } }));

  const waitFor = (id: string, mine: number, since: number) => {
    timers.current[id] = window.setTimeout(async () => {
      const current = () => alive.current && turn.current[id] === mine;
      if (!current()) return;
      if (Date.now() - since > ASK_FOR_MS) {
        put(id, { waiting: null, note: 'I stopped waiting for that sign-in. Tick it to start again.' });
        return;
      }
      try {
        const r = await onboardingSource.bots(spaceId, id, true, true);
        if (!current()) return;
        if (r.state !== 'waiting') return void put(id, { on: r.on, waiting: null, note: r.message ?? (r.on ? null : BOTS_FAILED) });
      } catch (e) {
        if (!current()) return;
        if (!botsKeepWaiting(e)) return void put(id, { on: false, waiting: null, note: botsFailed(true, e) });
      }
      waitFor(id, mine, since);
    }, ASK_MS);
  };

  const set = async (id: string, on: boolean) => {
    const mine = (turn.current[id] ?? 0) + 1;
    turn.current[id] = mine;
    window.clearTimeout(timers.current[id]);
    put(id, { busy: true, note: null });
    let r: BotsAnswer;
    try {
      r = await onboardingSource.bots(spaceId, id, on);
    } catch (e) {
      if (!alive.current || turn.current[id] !== mine) return;
      const reason = e instanceof LifeApiError ? e.reason : null;
      // Turning on failed: off. Turning off failed: what was on stays on; a sign-in never finished was never on.
      setRows((m) => {
        const old = m[id] ?? OFF;
        const still = !on && old.on;
        return { ...m, [id]: { ...old, offered: reason !== 'not_offered', on: still, busy: false, waiting: null, note: botsFailed(!still, e) } };
      });
      if (reason === 'not_found') stale.current();
      return;
    }
    if (!alive.current || turn.current[id] !== mine) return;
    if (on && r.state === 'waiting') {
      put(id, { on: false, busy: false, waiting: { url: r.url }, note: r.message ?? WAITING });
      const w = r.url ? window.open(r.url, '_blank') : null;
      if (w) w.opener = null;
      waitFor(id, mine, Date.now());
      return;
    }
    put(id, { on: r.on, busy: false, waiting: null, note: r.message ?? (on && !r.on ? BOTS_FAILED : null) });
  };

  const row = (id: string): BotsRow => rows[id] ?? { ...OFF, busy: true };
  const reload = useCallback(() => setAgain((n) => n + 1), []);
  return { load, row, set, reload };
}
