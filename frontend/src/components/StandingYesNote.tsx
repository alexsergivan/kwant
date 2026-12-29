// yes-once-for-the-same-update: a standing yes in the chat with Take back beside it, on the closed card it came from and
// on the line where kwant answered for the person. Quiet like ToolNoteLine: no card, no badge.
import React, { useEffect, useId, useLayoutEffect, useRef, useState } from 'react';
import { CheckCheck, ChevronDown, Loader2, Undo2 } from 'lucide-react';
import { alwaysAllowedApi } from '../alwaysAllowed';
import { Question, questionsApi } from '../questions';
import { StandingYes, StandingYesUsed, askedText, endedText, givenText, hasEnded, seeQuestionLabel, takeBackLabel, takenBackText, usedText } from '../standingYes';
import { useMoreBelow } from './ScrollRow';

interface Shown {
  /** Taken back, here or anywhere else. */
  off: boolean;
  /** Taken back with this very button. */
  here: boolean;
  ended: boolean;
}

const BUTTON =
  'inline-flex items-center gap-1.5 min-h-[44px] sm:min-h-[24px] sm:-my-1 px-1 -ml-1 font-medium text-zinc-200 underline-offset-2 hover:underline disabled:opacity-60 rounded focus-visible:outline focus-visible:outline-2 focus-visible:outline-sky-500';

/** The bot's question as plain text, and the choice kwant took. A long one scrolls in its own box. */
const Asked: React.FC<{ bot: string; q: Question }> = ({ bot, q }) => {
  const box = useRef<HTMLQuoteElement>(null);
  const [scrolls, setScrolls] = useState(false);
  useLayoutEffect(() => {
    const el = box.current;
    if (!el) return;
    const measure = () => setScrolls(el.scrollHeight > el.clientHeight + 1);
    measure();
    const ro = typeof ResizeObserver === 'undefined' ? null : new ResizeObserver(measure);
    ro?.observe(el);
    return () => ro?.disconnect();
  }, []);
  // Its cut can fall between two lines and look like the end: the fade says there is more
  useMoreBelow(box);
  return (
    <>
      <p>{askedText(bot)}</p>
      <blockquote
        ref={box}
        tabIndex={scrolls ? 0 : undefined}
        role={scrolls ? 'group' : undefined}
        aria-label={scrolls ? askedText(bot) : undefined}
        className="kw-fade-bottom mt-1 max-h-[200px] overflow-y-auto border-l-2 border-hairline-strong py-1 pl-2 pr-2 text-zinc-300 whitespace-pre-wrap break-words [overflow-wrap:anywhere] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-sky-500"
        data-asked-question=""
      >
        {q.question}
      </blockquote>
      {q.answer && (
        <p className="mt-1 whitespace-pre-wrap [overflow-wrap:anywhere]" data-asked-answer="">
          kwant answered: <span className="text-zinc-300">{q.answer}</span>
        </p>
      )}
    </>
  );
};

type Load = { is: 'none' | 'loading' | 'failed' | 'gone' } | { is: 'here'; q: Question };

/** The question kwant answered, and the bot that asked it. */
interface Answered {
  id: string;
  bot: string;
}

/**
 * What the bot had asked, read on the tap. It stays after Take back and after the 30 days: that is when one wants to look.
 * The button and what it opens come apart, because Take back's error goes between them.
 */
function useSeeQuestion(asked: Answered | null, yes: StandingYes): { button: React.ReactNode; opened: React.ReactNode } {
  const panel = useId();
  const ref = useRef<HTMLButtonElement>(null);
  const [open, setOpen] = useState(false);
  const [load, setLoad] = useState<Load>({ is: 'none' });

  if (!asked) return { button: null, opened: null };
  const { id, bot } = asked;

  const read = async () => {
    setLoad({ is: 'loading' });
    try {
      const { question } = await questionsApi.get(id);
      setLoad({ is: 'here', q: question });
    } catch (e) {
      setLoad({ is: (e as { status?: unknown }).status === 404 ? 'gone' : 'failed' });
    }
  };
  const toggle = () => {
    // A closed question doesn't change: once is enough
    if (!open && load.is !== 'here' && load.is !== 'loading') void read();
    setOpen(!open);
  };

  return {
    button: (
      <button ref={ref} type="button" onClick={toggle} aria-expanded={open} aria-controls={open ? panel : undefined} aria-label={seeQuestionLabel(bot, yes)} className={BUTTON} data-see-question="">
        See the question
        <ChevronDown size={12} className={open ? 'rotate-180' : undefined} aria-hidden="true" />
      </button>
    ),
    opened: open && (
      <div id={panel} className="basis-full min-w-0 pb-1 sm:pt-1.5" data-asked={load.is}>
        {load.is === 'here' && <Asked bot={bot} q={load.q} />}
        <p role="status" className="flex items-center gap-1.5 empty:hidden">
          {load.is === 'loading' && (
            <>
              <Loader2 size={12} className="animate-spin motion-reduce:animate-none" aria-hidden="true" />
              Loading the question…
            </>
          )}
          {load.is === 'gone' && 'This question isn’t there any more.'}
        </p>
        {load.is === 'failed' && (
          <div className="flex flex-wrap items-center gap-x-2">
            <span role="alert" className="text-bad">
              Couldn’t load the question.
            </span>
            <button
              type="button"
              onClick={() => {
                // This button goes with the tap: the keyboard stays on the one that opened it
                ref.current?.focus({ preventScroll: true });
                void read();
              }}
              className={BUTTON}
              data-asked-again=""
            >
              Try again
            </button>
          </div>
        )}
      </div>
    ),
  };
}

/** One tap takes it back, without an "are you sure": it only makes the bots ask again. */
const StandingYesNote: React.FC<{ yes: StandingYes; now: number; className?: string; asked?: Answered | null; say: (s: Shown) => React.ReactNode }> = ({ yes, now, className = '', asked = null, say }) => {
  const [state, setState] = useState<'idle' | 'busy' | 'done' | 'failed'>('idle');
  const textRef = useRef<HTMLParagraphElement>(null);
  const see = useSeeQuestion(asked, yes);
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

  const canTakeBack = !off && !shown.ended;
  const Icon = shown.here ? Undo2 : CheckCheck;
  return (
    <div className={`flex items-start gap-2 text-meta leading-snug text-zinc-400 ${className}`} data-standing-yes={off ? 'off' : shown.ended ? 'ended' : 'on'}>
      <Icon size={13} className="mt-[3px] shrink-0" aria-hidden="true" />
      <div className="min-w-0 flex flex-wrap items-center gap-x-2">
        <p ref={textRef} tabIndex={-1} className="min-w-0 break-words focus:outline-none">
          {say(shown)}
        </p>
        {/* One wrapper: the two move to the next row together */}
        {(canTakeBack || see.button) && (
          <div className="flex flex-wrap items-center gap-x-3">
            {canTakeBack && (
              <button type="button" onClick={takeBack} disabled={state === 'busy'} aria-label={takeBackLabel(yes)} className={BUTTON} data-standing-take-back="">
                {state === 'busy' && <Loader2 size={12} className="animate-spin motion-reduce:animate-none" aria-hidden="true" />}
                Take back
              </button>
            )}
            {see.button}
          </div>
        )}
        {!off && state === 'failed' && (
          <span role="alert" className={`basis-full text-bad ${asked ? 'max-sm:mb-1.5' : ''}`}>
            Couldn’t take that back. Try again.
          </span>
        )}
        {see.opened}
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
        asked={meta.question_id ? { id: meta.question_id, bot: meta.bot } : null}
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
