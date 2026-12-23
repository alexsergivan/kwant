// screen-control-s4b: which bot uses this Mac's screen now, from the server's `screen_session` and
// `screen_session_ended` events and its list of running sessions, and the person's Stop. Pure state and two calls, apart from the strip that
// draws them. The list (GET /api/screen, #2689) is read when the page loads or reconnects; between reads the events tell.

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
  /** While the server's list is on its way: what was heard since it was asked for, which is newer than the list. */
  reading: Heard | null;
}
interface Heard {
  /** Turns that used the screen or ended, also ones this page didn't hold. */
  turns: ReadonlyArray<string>;
  /** Bots whose every session ended (Stop, a switch turned off). */
  bots: ReadonlyArray<string>;
}
export const NO_SCREEN_USE: ScreenUse = { sessions: [], stopped: {}, over: [], reading: null };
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
/** This turn is over, also when this page didn't hold it: an update that comes late must not show its strip. */
const endTurn = (u: ScreenUse, turnId: string): ScreenUse => {
  const v = endSessions(u, (s) => s.turnId === turnId);
  return v.over.includes(turnId) ? v : { ...v, over: [...v.over, turnId].slice(-OVER_KEPT) };
};

const heardTurn = (u: ScreenUse, turnId: string | null): ScreenUse =>
  u.reading && turnId ? { ...u, reading: { ...u.reading, turns: [...u.reading.turns, turnId] } } : u;
const heardBot = (u: ScreenUse, botId: string): ScreenUse => (u.reading ? { ...u, reading: { ...u.reading, bots: [...u.reading.bots, botId] } } : u);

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
    return { ...heardTurn(u, turnId), sessions: [...u.sessions.filter((x) => x.turnId !== turnId), s], stopped: withoutNote(u, botId) };
  }
  if (type === 'screen_session_ended' || type === 'ScreenSessionEnded') {
    const botId = text(d.agent_id);
    if (!botId) return u;
    const turnId = text(d.turn_id);
    const cleared = names(d.cleared_grants);
    if (d.reason === 'finished') {
      const v = turnId ? endTurn(heardTurn(u, turnId), turnId) : endSessions(heardBot(u, botId), (s) => s.botId === botId);
      // Only a run that was cut short clears an "Always allow". While the bot's next run uses the screen, its strip stands there
      return cleared.length === 0 || turnsOf(v, botId).length > 0 ? v : stop(v, botId, true, cleared);
    }
    const stopped = stop(heardBot(u, botId), botId, false, cleared);
    return turnId ? endTurn(stopped, turnId) : stopped;
  }
  if (type === 'turn_ended' || type === 'TurnEnded') {
    const turnId = text(d.turn_id);
    return turnId ? endTurn(heardTurn(u, turnId), turnId) : u;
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
/** After the connection dropped, a session whose turn this page doesn't follow may have ended unheard. Not in `over`: the list may still have it. */
export const connectionBack = (u: ScreenUse, turns: Readonly<Record<string, unknown>>): ScreenUse => {
  const sessions = u.sessions.filter((s) => s.turnId in turns);
  return sessions.length === u.sessions.length ? u : { ...u, sessions };
};

/** The running sessions as the server lists them; null when it doesn't say (an older server, an error): not known, not "none". */
export async function fetchSessions(): Promise<unknown[] | null> {
  try {
    const res = await fetch('/api/screen', { cache: 'no-store' });
    const list = res.ok ? obj(await res.json()).sessions : null;
    return Array.isArray(list) ? list : null;
  } catch {
    return null;
  }
}
/** The list was asked for: from now on, what is heard is newer than it. */
export const sessionsAsked = (u: ScreenUse): ScreenUse => ({ ...u, reading: { turns: [], bots: [] } });
/** The list is here. It says what runs, except for a turn or a bot heard of since it was asked for. */
export function sessionsRead(u: ScreenUse, list: unknown[] | null): ScreenUse {
  const heard = u.reading;
  const done: ScreenUse = { ...u, reading: null };
  if (!heard || !list) return done;
  const newer = u.sessions.filter((s) => heard.turns.includes(s.turnId));
  const older = list.filter((entry) => {
    const d = obj(entry);
    return !heard.turns.includes(String(d.turn_id)) && !heard.bots.includes(String(d.agent_id));
  });
  const listed = older.reduce<ScreenUse>((v, entry) => applyScreenEvent(v, 'screen_session', entry), { ...done, sessions: [] });
  return { ...listed, sessions: [...listed.sessions, ...newer] };
}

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
/** This bot's turns that use the screen now: the ones a Stop is for. */
export const turnsOf = (u: ScreenUse, botId: string): string[] => u.sessions.flatMap((s) => (s.botId === botId ? s.turnId : []));
/** Stop's answer, in case its event never came: the strip goes, and the note stays or comes. `pressed`: the turns Stop was for. */
export function applyStopAnswer(u: ScreenUse, botId: string, a: StopAnswer, pressed: string[]): ScreenUse {
  if (!a.ok) return u;
  // The bot's next turn already uses the screen: its strip and Stop stay
  if (turnsOf(u, botId).some((t) => !pressed.includes(t))) return endSessions(u, (s) => pressed.includes(s.turnId));
  const v = heardBot(u, botId);
  if (!a.stopped && a.cleared.length === 0) return endSessions(v, (s) => s.botId === botId);
  return stop(v, botId, a.stopped, a.cleared);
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
