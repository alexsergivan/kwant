import React, { useEffect, useRef, useState } from 'react';
import { Check, Hand, Hourglass, LogIn } from 'lucide-react';
import { useFocusAfterRender } from '../focusAfterRender';
import type { PutAway, SignInEndsItem } from '../signInEnds';

const btn = 'kw-focus inline-flex items-center justify-center gap-1.5 min-h-[36px] max-sm:min-h-11 px-3 rounded-lg text-meta font-semibold transition-colors';

/**
 * sign-in-ends-soon: Needs you asks for a new Claude sign-in while the person is at the computer, before bots stop.
 * Built like the Spending stop's row. "Not now" leaves one quiet line for this visit, and the count drops at once.
 */
export const SignInEndsNeedsYou: React.FC<{
  item: SignInEndsItem | null;
  onSignIn: (accountId: string) => void;
  onPutAway: (put: PutAway) => void;
  /** Needs you opened with the item on it: a sign-in done in a terminal since then clears it. */
  onOpened?: () => void;
  /** 1 while it waits on the person, for the page's Needs you count. */
  onWaiting?: (n: number) => void;
}> = ({ item, onSignIn, onPutAway, onOpened, onWaiting }) => {
  const [line, setLine] = useState<string | null>(null);
  const lineRef = useRef<HTMLParagraphElement>(null);
  const focusAfterRender = useFocusAfterRender();
  const openedWith = useRef(item ? onOpened : undefined);
  useEffect(() => {
    openedWith.current?.();
  }, []);
  const waitingN = item ? 1 : 0;
  useEffect(() => {
    onWaiting?.(waitingN);
    return () => onWaiting?.(0);
  }, [waitingN, onWaiting]);
  if (!item && !line) return null;

  const notNow = item?.notNow;
  const tile = (tone: string) => (
    <span aria-hidden="true" className={`mt-0.5 inline-flex h-8 w-8 shrink-0 items-center justify-center rounded-xl ${tone}`}>
      <Hourglass size={16} />
    </span>
  );
  return (
    // Only the quiet line left: the block drops data-needs-you, so the all-clear line can come back.
    <section aria-labelledby="needs-sign-in-h" data-needs-sign-in data-needs-you={item ? '' : undefined} className="space-y-2">
      <h3 id="needs-sign-in-h" className="sr-only">
        Needs you: Claude sign-in
      </h3>
      {line && (
        <div className="kw-card opacity-80" data-sign-in-put-away>
          <div className="flex items-start gap-3 p-4">
            {tile('bg-zinc-800 text-zinc-400')}
            <div className="min-w-0 flex-1">
              <p className="text-meta font-semibold text-zinc-300">Claude sign-in</p>
              <p ref={lineRef} tabIndex={-1} role="status" className="kw-focus mt-0.5 flex items-center gap-1 rounded text-meta font-semibold text-zinc-300">
                <Check size={12} strokeWidth={2.25} className="shrink-0 text-ok" aria-hidden="true" />
                {line}
              </p>
            </div>
          </div>
        </div>
      )}
      {item && (
        <div className="kw-card" data-row-card>
          <div className="flex items-start gap-3 p-4">
            {tile('bg-warn-soft text-warn')}
            <div className="min-w-0 flex-1">
              <p className="text-meta font-semibold text-zinc-300">Claude sign-in</p>
              <p className="mt-0.5 flex items-center gap-1 text-meta font-semibold text-warn" data-row-status>
                <Hand size={12} strokeWidth={2.25} aria-hidden="true" />
                {item.status}
              </p>
              <p id="needs-sign-in-text" className="mt-1.5 text-ui text-zinc-100 break-words" data-row-sentence>
                {item.text}
              </p>
              <p className="mt-0.5 text-meta text-zinc-400">{item.sub}</p>
            </div>
          </div>
          <div className="flex flex-wrap items-center gap-2 px-4 pb-4 sm:pl-[60px]">
            <button type="button" aria-describedby="needs-sign-in-text" className={`${btn} bg-sky-600 text-white hover:bg-sky-700`} onClick={() => onSignIn(item.accountId)}>
              <LogIn size={13} aria-hidden="true" />
              Sign in again
            </button>
            {notNow && (
              <button
                type="button"
                aria-describedby="needs-sign-in-text"
                className={`${btn} border border-zinc-700 text-zinc-300 hover:bg-zinc-800`}
                onClick={() => {
                  onPutAway(notNow.put);
                  setLine(notNow.line);
                  focusAfterRender(() => lineRef.current);
                }}
              >
                Not now
              </button>
            )}
          </div>
        </div>
      )}
    </section>
  );
};
