// Reads that end: a screen that asks the server for a list says so when no answer comes, instead of loading for good.

type Fetch = typeof fetch;

/** How long a screen waits for a list before it says the list didn't load. */
export const READ_LIMIT_MS = 15_000;

/** What `readWithin` fails with when the limit ran out, so a caller can tell it from an answer that failed. */
export class NoAnswerInTime extends Error {}

/**
 * One read, its answer's text included, that fails when it isn't done after `ms`. Only for reads: a change may have
 * worked although no answer came. An answer after the limit is dropped. When `left` aborts (the page is gone), the
 * request and the timer stop and the promise stays open, because nobody is there to tell.
 */
export function readWithin<T>(send: Fetch, ms: number, left: AbortSignal, read: (send: Fetch) => Promise<T>): Promise<T> {
  return new Promise((resolve, reject) => {
    // Not AbortSignal.timeout: it needs Safari 16, and the Mac app also runs on macOS 11.
    const request = new AbortController();
    const stop = () => {
      clearTimeout(timer);
      left.removeEventListener('abort', leave);
    };
    const leave = () => {
      stop();
      request.abort();
    };
    const timer = setTimeout(() => {
      reject(new NoAnswerInTime('No answer in time'));
      leave();
    }, ms);
    left.addEventListener('abort', leave);
    read((url, init) => send(url, { ...init, signal: request.signal })).then(
      (got) => {
        if (left.aborted) return;
        stop();
        resolve(got);
      },
      (e) => {
        if (left.aborted) return;
        stop();
        reject(e);
      },
    );
  });
}
