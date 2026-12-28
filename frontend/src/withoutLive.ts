/**
 * send-works-without-live-updates: the open chat while kwant answers but the event stream isn't live. A sent message's
 * answer, the bot's steps and its questions come over that stream, so `read()` fetches them instead. `keepStreamOpen`
 * calls it (through `onReach`) about every 5 s, once a minute when nothing has run for a while on an open stream that
 * never showed it is live, and never while the stream is known to be live.
 */

/** Every how many reads the chat and the cards are read even when nothing seems to run. */
export const FULL_READ_EVERY = 3;

/** After this long without a read (the slow checks, a sleep) the next one is full, so a short reply isn't missed. */
export const FULL_READ_AFTER_MS = 30_000;

export interface WithoutLive {
  read(): Promise<void>;
  /** A read is running, so a message sent now may be missing from its list. */
  reading(): boolean;
}

export function readWithoutLive({
  busy,
  sending,
  readChat,
  readTurns,
  readCards,
  clock = () => Date.now(),
}: {
  /** A reply runs or waits in the open chat, or a message sent there hasn't been read back yet. */
  busy: () => boolean;
  /** A message is on its way to the server: a list read now may miss it, so this read is skipped. */
  sending: () => boolean;
  readChat: () => Promise<unknown>;
  readTurns: () => Promise<unknown>;
  /** The turns, and the approvals, questions and steps that wait for the person. */
  readCards: () => Promise<unknown>;
  clock?: () => number;
}): WithoutLive {
  let reading = false;
  let n = 0;
  let last = clock();
  return {
    reading: () => reading,
    async read() {
      if (reading || sending()) return;
      reading = true;
      try {
        const full = n++ % FULL_READ_EVERY === 0 || clock() - last >= FULL_READ_AFTER_MS;
        last = clock();
        const was = busy();
        if (was || full) await readChat();
        await (full ? readCards() : readTurns());
        // The turn ended between the two reads: its reply is saved now.
        if (was && !busy() && !sending()) await readChat();
      } catch {
        // The next answer reads again.
      } finally {
        reading = false;
      }
    },
  };
}
