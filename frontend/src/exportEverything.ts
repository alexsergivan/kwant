// Settings › Export everything: the person's whole kwant as one download (POST /api/export/everything).
//
// The passphrase only ever goes into the request's body: never into an address, a log, an error or browser storage.
// The server's answer can break off half way, and not every browser notices: WebKit can take a closed connection
// for a normal end. So the page asks for an end mark, and a file counts as whole only when the mark says so.
import { downloadName } from './imports';
import { PersonCancelledError, personFetch } from './auth';

export const EXPORT_EVERYTHING_URL = '/api/export/everything';
const FEWEST = 8;
const MOST = 1024;

/** The server's own sentences, so the person reads the same words whoever finds the problem. */
export const PASSPHRASE_TEXT = {
  missing: 'Choose a passphrase, or say that you want the file without one.',
  short: `Use a passphrase of at least ${FEWEST} characters.`,
  long: `Use a passphrase of at most ${MOST} characters.`,
  oneLine: 'Use a passphrase on one line, without tabs.',
  different: 'The two passphrases are not the same.',
} as const;

export const EXPORT_TEXT = {
  unreachable: 'Couldn’t reach kwant, so nothing was exported. Check your connection and try again.',
  failed: 'The export didn’t work, and nothing was saved. Try again in a moment.',
  notYou: 'Nothing was exported. Only you can do this: confirm it’s you, then try again.',
  broken: 'The export stopped before it was done, and nothing was saved. Try again.',
} as const;

/** One form for an accent, however the keyboard types it. The server locks the file with this form too. */
const oneForm = (p: string) => p.normalize('NFC');

/** What's wrong with a new passphrase, or null. Counted like the server does: in characters, spaces included. */
export function passphraseProblem(p: string): string | null {
  if (!p) return PASSPHRASE_TEXT.missing;
  const count = [...oneForm(p)].length;
  if (count < FEWEST) return PASSPHRASE_TEXT.short;
  if (count > MOST) return PASSPHRASE_TEXT.long;
  return /\p{Cc}/u.test(p) ? PASSPHRASE_TEXT.oneLine : null;
}

export const samePassphrase = (a: string, b: string) => oneForm(a) === oneForm(b);

/** A sentence for the person. */
export class ExportEverythingError extends Error {}

/** `received` is null while kwant prepares the file, then the bytes that have arrived. */
export type ExportProgress = (received: number | null) => void;

/** The name the server gave the file. Anything else isn't the export: a sign-in page of a proxy, say. */
const FILE_NAME = { locked: /^kwant-[\d-]+\.tar\.age$/, open: /^kwant-[\d-]+\.tar$/ };

/**
 * Exports everything and saves the file; resolves with its name once all of it has arrived. `passphrase` null is a
 * file without one. Rejects with an `ExportEverythingError`, or with the signal's reason after a stop; nothing is
 * saved then.
 */
export async function exportEverything(passphrase: string | null, signal: AbortSignal, onProgress: ExportProgress): Promise<string> {
  // A stop also has to end the wait for "Confirm it's you", which knows nothing of the signal.
  const stopped = new Promise<never>((_, reject) => signal.addEventListener('abort', () => reject(signal.reason), { once: true }));
  return Promise.race([stopped, run(passphrase, signal, onProgress)]);
}

/** The server's last line, sent only after the whole file: how many bytes came before it. */
const END_MARK = /\nkwant-export-complete:(\d+)\n$/;
const LONGEST_MARK = 64;

/** The file without its end mark, or null when the mark is missing or counts other bytes than arrived. */
async function wholeFile(answer: Blob): Promise<Blob | null> {
  const mark = END_MARK.exec(await answer.slice(-LONGEST_MARK).text());
  if (!mark) return null;
  const size = answer.size - mark[0].length;
  return Number(mark[1]) === size ? answer.slice(0, size) : null;
}

async function run(passphrase: string | null, signal: AbortSignal, onProgress: ExportProgress): Promise<string> {
  onProgress(null);
  let res: Response;
  try {
    res = await personFetch(EXPORT_EVERYTHING_URL, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ ...(passphrase === null ? { no_passphrase: true } : { passphrase }), end_mark: true }),
      signal,
    });
  } catch (e) {
    throw new ExportEverythingError(e instanceof PersonCancelledError ? EXPORT_TEXT.notYou : EXPORT_TEXT.unreachable);
  }
  if (!res.ok) {
    const said = (await res.json().catch(() => null))?.error;
    throw new ExportEverythingError(typeof said === 'string' && said ? said : EXPORT_TEXT.failed);
  }
  const name = downloadName(res.headers.get('content-disposition'), '');
  if (!res.body || !(passphrase === null ? FILE_NAME.open : FILE_NAME.locked).test(name)) {
    void res.body?.cancel().catch(() => {});
    throw new ExportEverythingError(EXPORT_TEXT.failed);
  }
  let received = 0;
  onProgress(received);
  const counted = res.body.pipeThrough(
    new TransformStream<Uint8Array<ArrayBuffer>, Uint8Array<ArrayBuffer>>({
      transform(piece, out) {
        received += piece.byteLength;
        onProgress(received);
        out.enqueue(piece);
      },
    }),
  );
  const file = await new Response(counted).blob().then(wholeFile).catch(() => null);
  signal.throwIfAborted();
  if (!file) throw new ExportEverythingError(EXPORT_TEXT.broken);
  save(file, name);
  return name;
}

function save(blob: Blob, name: string): void {
  const href = URL.createObjectURL(blob);
  const a = document.createElement('a');
  a.href = href;
  a.download = name;
  document.body.appendChild(a);
  a.click();
  a.remove();
  // A big file takes the browser a while to write
  setTimeout(() => URL.revokeObjectURL(href), 60_000);
}

/** What opens the file on another computer. The name is one `FILE_NAME` let through, so it is safe in a shell. */
export const restoreCommand = (name: string) => `KWNT_DATA_DIR=<empty folder> kwnt restore ${name}`;

/** And what starts kwant on it: a plain start opens ~/.kwnt, which is empty there. */
export const START_COMMAND = 'KWNT_DATA_DIR=<empty folder> kwnt serve';
