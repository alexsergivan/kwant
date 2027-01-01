import { READ_LIMIT_MS, readWithin } from './readWithin';

/**
 * #1815 offline-and-timer: whether the live connection to kwant (the event stream) is up, as the person sees it.
 *
 * - `online`: nothing shows.
 * - `offline`: the stream has failed for `graceMs` (about 3 s) without coming back: one quiet "Offline ·
 *   reconnecting…" bar. `keepStreamOpen` keeps reconnecting by itself, so there is nothing for the person to do.
 * - `waiting`: the same, but kwant answers the sign-in check, so only the stream is held back (a proxy that collects
 *   it). Send works, and one quiet line says that live updates are waiting. It goes away when the stream is live.
 * - `back`: the stream opened again after the bar showed: "Back online" for `backMs`, then `online`.
 *
 * A blip shorter than the grace never shows anything, and repeated errors while offline never start the clock
 * again, so the bar shows once per outage. `offline` and `waiting` change into each other only after the same grace, so
 * one failed check, or the moment between an answer and the stream opening, never flickers.
 */
export type ConnectionState = 'online' | 'offline' | 'waiting' | 'back';

export const OFFLINE_GRACE_MS = 3000;
export const BACK_ONLINE_MS = 2500;

export interface ConnectionWatch {
  /** The stream reported an error (EventSource onerror). */
  error(): void;
  /** The stream is open and live. */
  open(): void;
  /** While the stream isn't open: whether kwant answered just now. It counts until the next answer or an open stream. */
  reach(answered: boolean): void;
  /** Whether the `waiting` line shows now. */
  waiting(): boolean;
  /** Stops the timers; nothing is reported after this. */
  dispose(): void;
}

interface Timers {
  set: (fn: () => void, ms: number) => unknown;
  clear: (id: unknown) => void;
}

const browserTimers: Timers = {
  set: (fn, ms) => setTimeout(fn, ms),
  clear: (id) => clearTimeout(id as ReturnType<typeof setTimeout>),
};

export function watchConnection(
  onChange: (state: ConnectionState) => void,
  { graceMs = OFFLINE_GRACE_MS, backMs = BACK_ONLINE_MS, timers = browserTimers }: { graceMs?: number; backMs?: number; timers?: Timers } = {},
): ConnectionWatch {
  let state: ConnectionState = 'online';
  let grace: unknown = null;
  let back: unknown = null;
  let done = false;
  let reachable = false;
  const go = (next: ConnectionState) => {
    if (done || next === state) return;
    state = next;
    onChange(next);
  };
  const stop = (id: unknown) => {
    if (id !== null) timers.clear(id);
    return null;
  };
  const down = () => state === 'offline' || state === 'waiting';
  const startGrace = () => {
    if (grace !== null) return;
    grace = timers.set(() => {
      grace = null;
      go(reachable ? 'waiting' : 'offline');
    }, graceMs);
  };
  return {
    error() {
      if (done) return;
      back = stop(back);
      if (state === 'back') go('online');
      if (!down()) startGrace();
    },
    reach(answered) {
      if (done) return;
      reachable = answered;
      if (!down()) return;
      if (answered === (state === 'waiting')) grace = stop(grace);
      else startGrace();
    },
    waiting: () => state === 'waiting',
    open() {
      if (done) return;
      grace = stop(grace);
      reachable = false;
      // Send worked all along, so there is nothing to be "back" from.
      if (state === 'waiting') go('online');
      if (state !== 'offline') return;
      go('back');
      back = timers.set(() => {
        back = null;
        go('online');
      }, backMs);
    },
    dispose() {
      done = true;
      grace = stop(grace);
      back = stop(back);
    },
  };
}

/**
 * QA F1/F2 (#2321): keeps the event stream open by reopening it ourselves after every error.
 *
 * A browser gives up on an EventSource for good after a non-200 answer (a reverse proxy's 502 while kwant restarts),
 * and otherwise waits its own fixed time before retrying (Chromium 3 s, Firefox 5 s), the same length as the
 * offline grace. So on each error the stream is closed and a new one opened after `delays` (1 s, then longer), and a
 * blip reconnects well inside the grace. Before each new stream `signedIn()` asks the server whether this browser
 * is still signed in; when it is not (a 401 or 403 on the stream, signed out from another device), `onSignedOut`
 * runs once and nothing reopens, so the sign-in screen takes over instead of a stuck "reconnecting…".
 *
 * A stream that has neither opened nor failed after `OPEN_LIMIT_MS` counts as an error too: a browser fires no event
 * while it waits for the answer.
 *
 * With `onReach`, a stream that takes long to open is not the only sign of life: while it opens, the sign-in check is
 * asked every `CHECK_MS`, sooner after no answer, and `onReach` hears each answer.
 *
 * long-reply-behind-two-nginx: a proxy that collects the stream passes on full buffers only, so a longer reply opens it
 * halfway and the rest stays behind. So, also with `onReach` only:
 * - After a stream was slow to open, or while `held()`, an open stream isn't proof. The checks go on and `onOpen` waits
 *   until an `alive` (the server's event after 15 quiet seconds) comes on time: see `ALIVE_GAP_MS`.
 * - An open stream that falls silent for `QUIET_MS` is an error when it has sent an `alive` before. When it hasn't, the
 *   server may be an older one without that event, so the stream stays and only the checks start again. On that server
 *   nothing would ever end them, so after `CALM_MS` without a reply (`busy()`) they come every `CALM_CHECK_MS` only.
 * A stream that opens at once and is live asks nothing.
 */
export const RECONNECT_DELAYS_MS = [1000, 2000, 4000, 5000];

/**
 * How long a new stream may take to open. Well over 15 s on purpose: the server sends its first keep-alive after 15 s,
 * and some proxies (Vite's in `npm run dev`) pass nothing on before that, so a healthy stream can take that long.
 */
export const OPEN_LIMIT_MS = 30_000;

/** How often the sign-in check is asked while a stream is still opening, or open but not known to be live. */
export const CHECK_MS = 5000;

/**
 * long-reply-checks-know-an-older-server: how long nothing may run or wait before the checks on an open stream that has
 * never sent an `alive` slow down. Behind a proxy those checks bring the replies, so a follow-up soon after one isn't late.
 */
export const CALM_MS = 180_000;

/** How often those checks are asked then. A reply that starts brings `CHECK_MS` back at its next beat. */
export const CALM_CHECK_MS = 60_000;

/** How long an open stream may bring nothing at all: clearly more than two signs of life, which come every 15 s. */
export const QUIET_MS = 40_000;

/**
 * The server sends `alive` only after 15 s without anything else. One that comes sooner after the stream opened, or
 * after anything else on it, waited in a proxy's buffer and proves nothing.
 */
export const ALIVE_GAP_MS = 10_000;

/** A timer this late means the page slept or its timers were slowed: the stream gets one more round to be heard. */
const LATE_MS = 5000;
/** In that round a hidden tab's timers, run once a minute, are not late. */
const SLOWED_MS = 60_000;

export interface StreamLike {
  onopen: ((ev: Event) => unknown) | null;
  onerror: ((ev: Event) => unknown) | null;
  addEventListener?(type: string, heard: (ev: Event) => unknown): void;
  close(): void;
}

export interface KeptStream {
  /** Closes the stream, stops reopening it, and stops a sign-in check that is still running. */
  dispose(): void;
}

/** 'out' only when the server says so; anything else (no answer, a 502) is 'unknown' and the stream is tried again. */
export type SignInCheck = 'in' | 'out' | 'unknown';

export function keepStreamOpen({
  open,
  onOpen,
  onError,
  signedIn = async () => 'unknown',
  onSignedOut = () => undefined,
  onReach,
  held = () => false,
  busy = () => true,
  delays = RECONNECT_DELAYS_MS,
  timers = browserTimers,
  clock = () => Date.now(),
}: {
  open: () => StreamLike;
  /** The stream is open and, when that was in doubt, known to be live. */
  onOpen: () => void;
  onError: () => void;
  /** Must always settle: the stream is only reopened after it. `left` aborts on dispose. */
  signedIn?: (left: AbortSignal) => Promise<SignInCheck>;
  onSignedOut?: () => void;
  /** Whether kwant answered the sign-in check just now ('in'), while the stream isn't open or not known to be live. */
  onReach?: (answered: boolean) => void;
  /** Whether the person was told that live updates are held back. */
  held?: () => boolean;
  /** Whether a reply runs or waits, as far as the app knows. Without it the checks never slow down. */
  busy?: () => boolean;
  delays?: readonly number[];
  timers?: Timers;
  clock?: () => number;
}): KeptStream {
  let failures = 0;
  let done = false;
  let retry: unknown = null;
  let opening: unknown = null;
  let beat: unknown = null;
  let quiet: unknown = null;
  /** kwant answered while a stream was still opening, and none has been live since. */
  let slow = false;
  let asked = 0;
  let heard = 0;
  let stream: StreamLike | null = null;
  const left = new AbortController();
  const stopOpening = () => {
    if (opening !== null) timers.clear(opening);
    opening = null;
    if (beat !== null) timers.clear(beat);
    beat = null;
    if (quiet !== null) timers.clear(quiet);
    quiet = null;
  };
  /** Asks the sign-in check. Signed out ends it all; else `then` runs, and `onReach` unless a newer answer came first. */
  const ask = (then: (state: SignInCheck) => void) => {
    const n = ++asked;
    signedIn(left.signal)
      .catch((): SignInCheck => 'unknown')
      .then((state) => {
        if (done) return;
        if (n > heard) {
          heard = n;
          if (state === 'out') {
            done = true;
            stopOpening();
            if (retry !== null) timers.clear(retry);
            retry = null;
            stream?.close();
            stream = null;
            onSignedOut();
            return;
          }
          onReach?.(state === 'in');
        }
        then(state);
      });
  };
  /** `last`: what the check said just before. No answer is asked again soon, so one failed check shows nothing. */
  const start = (last: SignInCheck = 'in') => {
    if (done) return;
    const s = open();
    stream = s;
    let opened = false;
    /** The checks are running: the stream isn't open, or not known to be live. */
    let doubt = !!onReach;
    let signs = false;
    let lastAt = 0;
    let calmSince = clock();
    let askedAt = 0;
    const live = () => {
      if (beat !== null) timers.clear(beat);
      beat = null;
      doubt = false;
      slow = false;
      heard = asked; // a check still on its way says nothing about a live stream
      onOpen();
    };
    s.onopen = () => {
      if (done || stream !== s) return;
      if (opening !== null) timers.clear(opening);
      opening = null;
      opened = true;
      lastAt = clock();
      failures = 0;
      if (!onReach || !(slow || held())) live();
    };
    const fail = () => {
      if (done || stream !== s) return;
      stopOpening();
      s.close();
      stream = null;
      onError();
      const wait = delays[Math.min(failures, delays.length - 1)];
      failures += 1;
      retry = timers.set(() => {
        retry = null;
        ask(start);
      }, wait);
    };
    s.onerror = () => {
      const asking = doubt && !done && stream === s;
      fail();
      // The network may just have gone: ask now, not after the wait, so Send stops as fast as after any drop.
      if (asking) ask(() => undefined);
    };
    opening = timers.set(fail, OPEN_LIMIT_MS);
    /** Something came: from now on silence counts. `again`: the round after a timer that came much too late. */
    const listenOn = (again = false) => {
      if (quiet !== null) timers.clear(quiet);
      const due = clock() + QUIET_MS;
      quiet = timers.set(() => {
        quiet = null;
        if (clock() - due > (again ? SLOWED_MS : LATE_MS)) listenOn(true);
        else if (signs) fail();
        else if (!doubt) {
          doubt = true;
          calmSince = clock();
          listen(0);
        }
      }, QUIET_MS);
    };
    const came = (alive: boolean) => {
      if (done || stream !== s || !opened) return;
      const gap = clock() - lastAt;
      lastAt = clock();
      signs ||= alive;
      listenOn();
      if (alive && doubt && gap >= ALIVE_GAP_MS) live();
    };
    if (onReach) {
      s.addEventListener?.('message', () => came(false));
      s.addEventListener?.('alive', () => came(true));
    }
    /** This beat asks nothing: all has been calm for a while and the last check is recent. */
    const calm = () => {
      const at = clock();
      if (!opened || signs || held() || busy()) calmSince = at;
      return at - calmSince >= CALM_MS && Math.abs(at - askedAt) < CALM_CHECK_MS;
    };
    /** `silent`: how many checks in a row got no answer. */
    const listen = (silent: number) => {
      const wait = silent ? delays[Math.min(silent, delays.length) - 1] : CHECK_MS;
      beat = timers.set(() => {
        beat = null;
        if (!silent && calm()) return listen(0);
        askedAt = clock();
        ask((state) => {
          if (stream !== s || !doubt) return;
          if (!opened && state === 'in') slow = true;
          listen(state === 'in' ? 0 : silent + 1);
        });
      }, wait);
    };
    if (onReach) listen(last === 'in' ? 0 : 1);
  };
  start();
  return {
    dispose() {
      done = true;
      left.abort();
      stopOpening();
      if (retry !== null) timers.clear(retry);
      retry = null;
      stream?.close();
      stream = null;
    },
  };
}

/**
 * Whether this browser is still signed in, from /api/auth/status (not guarded, so it answers when signed out). It ends
 * after 15 s, the answer's text included: no answer in time is 'unknown', never 'out', so the stream is tried again.
 */
export async function streamSignInCheck(
  send: typeof fetch = (...a) => fetch(...a),
  left: AbortSignal = new AbortController().signal,
): Promise<SignInCheck> {
  try {
    return await readWithin(send, READ_LIMIT_MS, left, async (get): Promise<SignInCheck> => {
      const res = await get('/api/auth/status', { cache: 'no-store' });
      if (res.status === 401 || res.status === 403) return 'out';
      if (!res.ok) return 'unknown';
      const s = (await res.json()) as { auth_required?: unknown; authenticated?: unknown };
      return s.auth_required === true && s.authenticated === false ? 'out' : 'in';
    });
  } catch {
    return 'unknown';
  }
}

/** The running turn's start in the open chat, from the server: the turn the live steps belong to, else its earliest. */
export function openTurnSince(
  turns: Readonly<Record<string, { turn_id: string; context_id: string; state: string; since?: string }>>,
  ctx: string | null | undefined,
  liveTurnId?: string | null,
): string | null {
  if (!ctx) return null;
  const mine = liveTurnId ? turns[liveTurnId] : undefined;
  if (mine && mine.context_id === ctx && mine.state === 'running' && mine.since) return mine.since;
  let first: string | null = null;
  for (const t of Object.values(turns)) {
    if (t.context_id !== ctx || t.state !== 'running' || !t.since) continue;
    if (first === null || t.since < first) first = t.since;
  }
  return first;
}
