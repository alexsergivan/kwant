/**
 * One plain-words map for server and driver errors (errors-said-once, Dec 7 2026).
 *
 * Raw text ("database is locked", "HTTP 500", a driver's log line, a card id) is never the headline: it goes behind
 * Show details. The table is mockup-kit/MESSAGES.md "Copy table (raw → plain)"; keep the two in step.
 *
 *   const p = plainError(err, { what: 'approve', unchanged: 'Nothing was approved.' });
 *   <Message tone={p.tone} head={p.head} why={p.why} details={p.raw} action={p.retry ? … : undefined} />
 */

export type PlainTone = 'bad' | 'warn' | 'info';

export interface PlainError {
  /** bad: the person must act (a retry); warn: kwant is handling it (no button); info: plain news (no button). */
  tone: PlainTone;
  /** Short, says what didn't happen. Never raw text. */
  head: string;
  /** One line of plain cause, or nothing. */
  why?: string;
  /** The raw server or driver text, for Show details only. Undefined when it adds nothing. */
  raw?: string;
  /** Whether a retry button makes sense (false while kwant restarts, or when the thing is already answered/gone). */
  retry: boolean;
  /** A stable key for the problem (dedupe, data-problem). */
  kind: PlainKind;
}

export type PlainKind =
  | 'db-busy'
  | 'restarting'
  | 'server-error'
  | 'disk-full'
  | 'checker-down'
  | 'already-answered'
  | 'gone'
  | 'driver'
  | 'offline'
  | 'no-access'
  | 'other';

export interface PlainContext {
  /** The verb phrase, as in "Couldn’t {what}.": "approve", "send your message", "save the bot". */
  what: string;
  /** What stayed as it was, said after the cause: "Nothing was approved." */
  unchanged?: string;
  /** For driver failures: "The {check} couldn’t run." Default "check". */
  check?: string;
  /** Where the words show. A toast has no Show details, so its reason never points there. Default 'block'. */
  surface?: 'block' | 'toast';
}

/** The text and HTTP status of anything thrown or returned: an Error (with a `status`), a Response body, a string. */
export function rawOf(err: unknown): { text: string; status?: number } {
  if (err == null) return { text: '' };
  if (typeof err === 'string') return { text: err.trim() };
  if (typeof err === 'object') {
    const o = err as { message?: unknown; error?: unknown; status?: unknown };
    const text = (typeof o.message === 'string' ? o.message : typeof o.error === 'string' ? o.error : '').trim();
    // Call sites throw new Error(`HTTP ${res.status}`) with no .status, so read it from the text then.
    // Only "HTTP 503" or a bare "503" (F7): "500 files changed" is a sentence, not a status.
    const fromText = /^(?:HTTP\s+)?([45]\d\d)$/i.exec(text);
    const status = typeof o.status === 'number' ? o.status : fromText ? Number(fromText[1]) : undefined;
    return { text, status };
  }
  return { text: String(err).trim() };
}

const ID_RE = /\b(?:pp|t|card|task|msg|run)[_-][0-9a-f]{6,}\b/gi;
/** Text that reads like code, a log line or an id rather than a sentence a person would say. */
function looksRaw(text: string): boolean {
  if (!text) return true;
  if (text.length > 140) return true;
  if (ID_RE.test(text)) {
    ID_RE.lastIndex = 0;
    return true;
  }
  return (
    /HTTP \d{3}|Cannot read|is not a function|is not defined|\bundefined\b|\bnull\b|\b[45]\d\d\b|Execution failed|at [\w.$<>]+ \(|\bstack\b|::|[{}[\]]|errno|ECONN|ENOENT|EACCES|panicked|Traceback|0x[0-9a-f]+/i.test(
      text,
    ) ||
    // starts lower case (a driver string like "database is locked"), or is cut mid-word.
    /^[a-z]/.test(text) ||
    /[A-Za-z]…$/.test(text)
  );
}

const sentence = (s: string) => {
  const t = s.trim();
  if (!t) return t;
  return /[.!?…]$/.test(t) ? t : `${t}.`;
};

/** Maps a raw error to the kit's plain words. Pure: same input, same output. */
export function plainError(err: unknown, ctx: PlainContext): PlainError {
  const { text, status } = rawOf(err);
  const low = text.toLowerCase();
  const failed = `Couldn’t ${ctx.what}.`;
  const unchanged = ctx.unchanged ? ` ${sentence(ctx.unchanged)}` : '';
  const raw = text || (status ? `HTTP ${status}` : undefined);

  if (/database is locked|database is busy|sqlite_busy/.test(low)) {
    return { kind: 'db-busy', tone: 'bad', head: failed, why: `kwant’s database was busy.${unchanged}`, raw, retry: true };
  }
  // 502/504 too: a deploy behind a proxy answers 502 while kwant comes back (Iris qa-pr2 F5).
  if (/kwant is restarting|restarting|service unavailable|bad gateway|gateway time-?out/.test(low) || status === 502 || status === 503 || status === 504) {
    return { kind: 'restarting', tone: 'warn', head: 'kwant is restarting.', why: 'This comes back by itself.', raw, retry: false };
  }
  if (/disk is full|no space left|disk full|enospc/.test(low)) {
    return { kind: 'disk-full', tone: 'bad', head: `Couldn’t ${ctx.what}: the disk kwant runs on is full.`, why: ctx.unchanged ? sentence(ctx.unchanged) : undefined, raw, retry: true };
  }
  if (/verifier is not running|checker is not running|verifier isn.t running/.test(low)) {
    return { kind: 'checker-down', tone: 'bad', head: 'The checker isn’t running, so the checks couldn’t start.', raw, retry: true };
  }
  if (/already answered|already resolved|already decided/.test(low) || (status === 409 && /answer|resolv|decid/.test(low))) {
    return { kind: 'already-answered', tone: 'info', head: 'Already answered.', raw, retry: false };
  }
  // Only the thing itself being gone ("Task not found."), not a tool that is missing ("Executable not found in PATH: git").
  if (status === 404 || status === 410 || /no longer exists|is gone/.test(low) || /^(?:[\w-]+ ){0,2}not found\.?$/i.test(text)) {
    return { kind: 'gone', tone: 'info', head: 'This one is gone.', raw, retry: false };
  }
  if (/^execution failed/i.test(text) || /\bdriver\b/.test(low)) {
    return { kind: 'driver', tone: 'bad', head: `The ${ctx.check ?? 'check'} couldn’t run.`, why: ctx.unchanged ? sentence(ctx.unchanged) : undefined, raw, retry: true };
  }
  // Only the browser's own fetch failures; a code bug (TypeError "Cannot read properties…") or "Pike is offline" is not the network.
  if (/^(?:typeerror: )?(?:failed to fetch|networkerror\b|network error|load failed)|err_internet/.test(low)) {
    return { kind: 'offline', tone: 'bad', head: failed, why: `kwant didn’t answer. Check the connection.${unchanged}`, raw, retry: true };
  }
  if (status === 401 || status === 403) {
    return { kind: 'no-access', tone: 'bad', head: failed, why: `kwant needs your access token again.${unchanged}`, raw, retry: true };
  }
  if ((status !== undefined && status >= 500) || /something went wrong|internal server error|http 5\d\d/.test(low)) {
    return { kind: 'server-error', tone: 'bad', head: failed, why: `kwant hit an error.${ctx.surface === 'toast' ? '' : ' Show details has the log line.'}${unchanged}`, raw, retry: true };
  }
  // Anything else: a server sentence written for people stays as the reason; anything raw goes behind Show details.
  if (text && !looksRaw(text)) {
    return { kind: 'other', tone: 'bad', head: failed, why: `${sentence(text)}${unchanged}`, retry: true };
  }
  return { kind: 'other', tone: 'bad', head: failed, why: ctx.unchanged ? sentence(ctx.unchanged) : undefined, raw, retry: true };
}

/** The headline and reason as one line, for a toast or a chip's title. */
export function plainLine(p: Pick<PlainError, 'head' | 'why'>): string {
  return p.why ? `${p.head} ${p.why}` : p.head;
}

/** At most 60 characters of what someone wrote, for quoting it in a line. */
const shortQuote = (text: string) => {
  const c = [...text];
  return c.length > 60 ? `${c.slice(0, 59).join('').trimEnd()}…` : text;
};

/**
 * A message that didn't go (errors-said-once PX-01/11/13): "Not sent to Pike" + why + "Your text is kept.".
 * The composer keeps the text, so the words say so; the one action is "Send again" (only when `retry`).
 * `question`: it isn't in the box, because other text is there. Then "Send again" is the only place it's kept, so the
 * words name what it sends, and a restart has the button too.
 */
export function notSentTo(err: unknown, to: string, question?: string): PlainError {
  const kept = question === undefined ? 'Your text is kept.' : `Send again sends “${shortQuote(question)}”.`;
  const p = plainError(err, { what: `send to ${to}`, unchanged: kept });
  if (p.kind === 'restarting') {
    if (question === undefined) return { ...p, why: `This comes back by itself. ${kept}` };
    return { ...p, tone: 'bad', head: `Not sent to ${to}`, why: `kwant is restarting. ${kept}`, retry: true };
  }
  if (p.kind === 'already-answered' || p.kind === 'gone') return p;
  if (p.kind === 'disk-full') return { ...p, head: `Not sent to ${to}`, why: `The disk kwant runs on is full. ${kept}` };
  return { ...p, head: `Not sent to ${to}`, why: p.why ?? kept };
}

/** The same, in one line: for an earlier question that is still held after something else was sent. */
export const stillNotSent = (question: string) => `Not sent: “${shortQuote(question)}”`;
