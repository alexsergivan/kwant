// yes-once-for-the-same-update: a standing yes in the chat with Take back beside it, on the closed card it came from and
// on the line where kwant answered for the person. Quiet like ToolNoteLine: no card, no badge.
import React, { useEffect, useRef, useState } from 'react';
import { CheckCheck, Loader2, Undo2 } from 'lucide-react';
import { alwaysAllowedApi } from '../alwaysAllowed';
import { StandingYes, StandingYesUsed, endedText, givenText, hasEnded, takeBackLabel, takenBackText, usedText } from '../standingYes';

interface Shown {
  /** Taken back, here or anywhere else. */
  off: boolean;
  /** Taken back with this very button. */
  here: boolean;
  ended: boolean;
}

/** One tap takes it back, without an "are you sure": it only makes the bots ask again. */
const StandingYesNote: React.FC<{ yes: StandingYes; now: number; className?: string; say: (s: Shown) => React.ReactNode }> = ({ yes, now, className = '', say }) => {
  const [state, setState] = useState<'idle' | 'busy' | 'done' | 'failed'>('idle');
  const textRef = useRef<HTMLParagraphElement>(null);
  const off = yes.taken_back || state === 'done';
  const shown = { off, here: off && (state === 'done' || state === 'busy'), ended: hasEnded(yes, now) };
  // The button goes with the tap: its keyboard focus moves to the sentence that says so, which also reads it out
  useEffect(() => {
    if (shown.here) textRef.current?.focus({ preventScroll: true });
  }, [shown.here]);

  const takeBack = async () => {
    if (state === 'busy') return;
    setState('busy');
    try {
      await alwaysAllowedApi.takeBack(yes.kwant_id, yes.id);
      setState('done');
    } catch {
      setState('failed');
    }
  };

  const Icon = shown.here ? Undo2 : CheckCheck;
  return (
    <div className={`flex items-start gap-2 text-meta leading-snug text-zinc-400 ${className}`} data-standing-yes={off ? 'off' : shown.ended ? 'ended' : 'on'}>
      <Icon size={13} className="mt-[3px] shrink-0" aria-hidden="true" />
      <div className="min-w-0 flex flex-wrap items-center gap-x-2">
        <p ref={textRef} tabIndex={-1} className="min-w-0 break-words focus:outline-none">
          {say(shown)}
        </p>
        {!off && !shown.ended && (
          <button
            type="button"
            onClick={takeBack}
            disabled={state === 'busy'}
            aria-label={takeBackLabel(yes)}
            className="inline-flex items-center gap-1.5 min-h-[44px] sm:min-h-[24px] sm:-my-1 px-1 -mx-1 font-medium text-zinc-200 underline-offset-2 hover:underline disabled:opacity-60 rounded focus-visible:outline focus-visible:outline-2 focus-visible:outline-sky-500"
            data-standing-take-back=""
          >
            {state === 'busy' && <Loader2 size={12} className="animate-spin motion-reduce:animate-none" aria-hidden="true" />}
            Take back
          </button>
        )}
        {!off && state === 'failed' && (
          <span role="alert" className="basis-full text-bad">
            Couldn’t take that back. Try again.
          </span>
        )}
      </div>
    </div>
  );
};

/** On the closed card, under "You picked …". */
export const StandingYesOnCard: React.FC<{ yes: StandingYes; now: number }> = ({ yes, now }) => (
  <StandingYesNote yes={yes} now={now} className="basis-full" say={({ off, ended }) => (off ? takenBackText(yes) : ended ? endedText(yes) : givenText(yes))} />
);

/** The line where the card would have been. Taken back elsewhere, it keeps its words and loses the button. */
export const StandingYesLine: React.FC<{ meta: StandingYesUsed; text: string; messageId?: string; flash?: boolean; now?: number }> = ({ meta, text, messageId, flash = false, now = Date.now() }) => {
  const line = usedText(text, meta.standing, now);
  const named = !!meta.bot && line.startsWith(`${meta.bot} `);
  return (
    <div data-message-id={messageId} className={`pl-11 pr-4 py-1 rounded-lg ${flash ? 'bg-sky-500/10' : ''}`} data-standing-yes-line="">
      <StandingYesNote
        yes={meta.standing}
        now={now}
        say={({ here }) =>
          here ? (
            `${takenBackText(meta.standing)} This update had already gone ahead.`
          ) : named ? (
            <>
              <span className="text-zinc-200">{meta.bot}</span>
              {line.slice(meta.bot.length)}
            </>
          ) : (
            line
          )
        }
      />
    </div>
  );
};
