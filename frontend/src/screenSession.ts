// screen-control-s4b: which bot uses this Mac's screen now, from the server's `screen_session` and
// `screen_session_ended` events, and the person's Stop. Pure state and one call, apart from the strip that draws them.
// The server has no route that reads a running session, so after a page load a strip shows from the next event on.

/** One turn's use of the screen, as the server last told it. */
export interface ScreenSession {
  botId: string;
  turnId: string;
  apps: string[];
  actions: number;
  /** A card waits for the person before the next click or typing. */
  waiting: boolean;
}
/** What the note says after a Stop or a switch turned off. */
export interface ScreenStopped {
  /** This page saw the bot use the screen, or the server said so: its run stopped too. */
  runStopped: boolean;
  /** Apps whose "Always allow in …" is gone. */
  cleared: string[];
}
export interface ScreenUse {
  /** By turn, in the order they last changed. */
  sessions: ReadonlyArray<ScreenSession>;
  /** By bot, until its next turn starts. */
  stopped: Readonly<Record<string, ScreenStopped>>;
  /** Turns that are over, so a late event can't bring their strip back. */
  over: ReadonlyArray<string>;
}
export const NO_SCREEN_USE: ScreenUse = { sessions: [], stopped: {}, over: [] };
const OVER_KEPT = 50;

const text = (v: unknown): string | null => (typeof v === 'string' && v.trim() ? v : null);
const names = (v: unknown): string[] => (Array.isArray(v) ? v.flatMap((x) => text(x)?.trim() ?? []) : []);
const obj = (v: unknown): Record<string, unknown> => (v && typeof v === 'object' && !Array.isArray(v) ? (v as Record<string, unknown>) : {});

const withoutNote = (u: ScreenUse, botId: string): ScreenUse['stopped'] => {
  if (!(botId in u.stopped)) return u.stopped;
  const { [botId]: _gone, ...rest } = u.stopped;
  return rest;
};
const endSessions = (u: ScreenUse, ends: (s: ScreenSession) => boolean): ScreenUse => {
  const gone = u.sessions.filter(ends);
  if (gone.length === 0) return u;
  return { ...u, sessions: u.sessions.filter((s) => !ends(s)), over: [...u.over, ...gone.map((s) => s.turnId)].slice(-OVER_KEPT) };
};

function stop(u: ScreenUse, botId: string, wasUsing: boolean, cleared: string[]): ScreenUse {
  const next = endSessions(u, (s) => s.botId === botId);
  const runStopped = wasUsing || next !== u;
  // The event and the answer to Stop tell the same end: the second one never takes words away
  const had = u.stopped[botId];
  if (!runStopped && cleared.length === 0) return next;
  return {
    ...next,
    stopped: { ...next.stopped, [botId]: { runStopped: runStopped || !!had?.runStopped, cleared: cleared.length ? cleared : (had?.cleared ?? []) } },
  };
}

/** One server event; anything it doesn't know, or can't read, leaves the state as it was. */
export function applyScreenEvent(u: ScreenUse, type: unknown, data: unknown): ScreenUse {
  const d = obj(data);
  if (type === 'screen_session' || type === 'ScreenSession') {
    const botId = text(d.agent_id);
    const turnId = text(d.turn_id);
    if (!botId || !turnId || u.over.includes(turnId)) return u;
    const actions = typeof d.actions === 'number' && Number.isInteger(d.actions) && d.actions >= 0 ? d.actions : 0;
    const s: ScreenSession = { botId, turnId, apps: names(d.apps), actions, waiting: d.waiting === true };
    return { ...u, sessions: [...u.sessions.filter((x) => x.turnId !== turnId), s], stopped: withoutNote(u, botId) };
  }
  if (type === 'screen_session_ended' || type === 'ScreenSessionEnded') {
    const botId = text(d.agent_id);
    if (!botId) return u;
    const turnId = text(d.turn_id);
    if (d.reason === 'finished') return endSessions(u, (s) => s.botId === botId && (!turnId || s.turnId === turnId));
    return stop(u, botId, false, names(d.cleared_grants));
  }
  if (type === 'turn_ended' || type === 'TurnEnded') {
    const turnId = text(d.turn_id);
    return turnId ? endSessions(u, (s) => s.turnId === turnId) : u;
  }
  if (type === 'turn_started' || type === 'TurnStarted') {
    const botId = text(d.kwant_id);
    return botId && botId in u.stopped ? { ...u, stopped: withoutNote(u, botId) } : u;
  }
  return u;
}

/** After the server's list of turns was read: `before` are the turns this page held, `now` the ones that still run. */
export const turnsRead = (u: ScreenUse, before: Readonly<Record<string, unknown>>, now: Readonly<Record<string, unknown>>): ScreenUse =>
  endSessions(u, (s) => s.turnId in before && !(s.turnId in now));
/** After the connection dropped, a session whose turn this page doesn't follow may have ended unheard. */
export const connectionBack = (u: ScreenUse, turns: Readonly<Record<string, unknown>>): ScreenUse => endSessions(u, (s) => !(s.turnId in turns));

export type StopAnswer = { ok: true; stopped: boolean; cleared: string[] } | { ok: false };
/** How long Stop waits for its answer before the person may press again. */
export const STOP_WAIT_MS = 15_000;

/** Takes the screen from this bot now. */
export async function stopScreen(botId: string): Promise<StopAnswer> {
  const giveUp = new AbortController();
  const timer = setTimeout(() => giveUp.abort(), STOP_WAIT_MS);
  try {
    const res = await fetch('/api/screen/stop', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ agent_id: botId }),
      signal: giveUp.signal,
    });
    const d = res.ok ? obj(await res.json()) : {};
    return d.ok === true ? { ok: true, stopped: d.stopped === true, cleared: names(d.cleared_grants) } : { ok: false };
  } catch {
    return { ok: false };
  } finally {
    clearTimeout(timer);
  }
}
/** Stop's answer, in case its event never came: the strip goes, and the note stays or comes. */
export function applyStopAnswer(u: ScreenUse, botId: string, a: StopAnswer): ScreenUse {
  if (!a.ok) return u;
  if (!a.stopped && a.cleared.length === 0) return endSessions(u, (s) => s.botId === botId);
  return stop(u, botId, a.stopped, a.cleared);
}

const NAMES_SHOWN = 3;
const list = (all: string[]): string => {
  const parts = all.length > NAMES_SHOWN + 1 ? [...all.slice(0, NAMES_SHOWN), `${all.length - NAMES_SHOWN} more`] : all;
  return parts.length === 1 ? parts[0] : `${parts.slice(0, -1).join(', ')} and ${parts[parts.length - 1]}`;
};
/** "TextEdit and Safari, 5 actions. Waiting for you." */
export function sessionLine(s: ScreenSession): string {
  const done = s.actions === 0 ? 'no actions yet' : `${s.actions} ${s.actions === 1 ? 'action' : 'actions'}`;
  const head = s.apps.length ? `${list(s.apps)}, ${done}.` : `${done.charAt(0).toUpperCase()}${done.slice(1)}.`;
  return s.waiting ? `${head} Waiting for you.` : head;
}
export const STOPPED_HEAD = 'Screen control stopped.';
/** What follows the head; empty when there is nothing more to say. */
export function stoppedLine(n: ScreenStopped, bot: string): string {
  const grants =
    n.cleared.length === 0 ? '' : n.cleared.length === 1 ? `“Always allow in ${n.cleared[0]}” is cleared` : `“Always allow” is cleared for ${list(n.cleared)}`;
  if (n.runStopped) return `${bot}’s run stopped too${grants && `, and ${grants}`}.`;
  return grants && `${bot}’s ${grants}.`;
}
export const stopFailedLine = (bot: string) => `Couldn’t stop ${bot}, so ${bot} may still be using your screen. Press Stop again.`;
