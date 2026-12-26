/**
 * task-retry-asks-first: Retry and Unblock on a task whose last step may have gone through. The server answers 409
 * `check_first` with a question, but only when asked with `?ask_first=1`; the app shows the question
 * (`CheckFirstHost`, once per app), and on "Run again" sends the same request without it. One helper for every place
 * that starts a task again.
 */

/** What `rerunTask` gives back when the person said Not now: nothing was sent, and nothing needs saying. */
export const NOT_NOW = 'not_now';

/** The question in a refused request (an `AwayError` or a `MissionError`), or null when it failed for another reason. */
export function checkQuestion(err: unknown): string | null {
  const e = err as { code?: unknown; body?: { question?: unknown } | null } | null | undefined;
  const question = e?.code === 'check_first' ? e.body?.question : null;
  return typeof question === 'string' && question ? question : null;
}

export interface CheckAsk {
  id: number;
  question: string;
  answer: (again: boolean) => void;
}

let asked = 0;
let host: ((ask: CheckAsk) => void) | null = null;

/** The dialog that asks. Returns the cleanup. */
export function hostChecks(show: (ask: CheckAsk) => void): () => void {
  host = show;
  return () => {
    if (host === show) host = null;
  };
}

/**
 * Starts a task again with `send`, asking the person first when the server says so. With no dialog on screen to ask in,
 * the refusal stands: it is thrown like any other.
 */
export async function rerunTask<T>(send: (askFirst: boolean) => Promise<T>): Promise<T | typeof NOT_NOW> {
  try {
    return await send(true);
  } catch (err) {
    const question = checkQuestion(err);
    const show = host;
    if (!question || !show) throw err;
    const again = await new Promise<boolean>((answer) => show({ id: ++asked, question, answer }));
    return again ? send(false) : NOT_NOW;
  }
}
