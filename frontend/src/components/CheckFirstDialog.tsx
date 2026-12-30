import React, { useEffect, useRef, useState } from 'react';
import { hostChecks, type CheckAsk } from '../checkFirst';
import { useEscapeLayer } from '../escape';

const BTN = 'min-h-[44px] sm:min-h-[36px] flex-1 sm:flex-none rounded-lg px-4 text-ui focus-visible:outline focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-sky-300';

interface Props {
  question: string;
  onAnswer: (again: boolean) => void;
  /** What doing it again could mean, and the button that does. A chat's Retry by default. */
  why?: string;
  again?: string;
}

/** Retry met something the person should check first: that question, then Send again (or `again`) or Not now. */
export const CheckFirstDialog: React.FC<Props> = ({ question, onAnswer, why = 'If it went out, sending your message again could do it twice.', again = 'Send again' }) => {
  const ref = useRef<HTMLDivElement>(null);
  const notNow = useRef<HTMLButtonElement>(null);
  useEscapeLayer(ref, true, () => onAnswer(false), { modal: true });
  useEffect(() => notNow.current?.focus(), []);
  return (
    <div className="fixed inset-0 z-[75] grid grid-cols-[minmax(0,1fr)] place-items-center bg-scrim p-4">
      <div ref={ref} role="alertdialog" aria-modal="true" aria-labelledby="check-first-title" aria-describedby="check-first-text check-first-why" tabIndex={-1} data-check-first className="w-full max-w-[420px] max-h-full overflow-y-auto rounded-2xl border border-hairline-strong bg-surface-overlay p-5 shadow-raised outline-none">
        <p className="text-ui leading-5 text-zinc-100 [overflow-wrap:anywhere]">
          <strong id="check-first-title" className="font-semibold">Check this first:</strong> <span id="check-first-text">{question}</span>
        </p>
        <p id="check-first-why" className="mt-2 text-ui leading-5 text-zinc-300">{why}</p>
        <div className="mt-4 flex justify-end gap-2">
          <button ref={notNow} type="button" onClick={() => onAnswer(false)} className={`${BTN} border border-hairline-strong text-zinc-100 hover:bg-ink/5`} data-not-now>Not now</button>
          <button type="button" onClick={() => onAnswer(true)} className={`${BTN} border border-warn/40 bg-warn/15 font-medium text-warn hover:bg-warn/25`} data-send-again>{again}</button>
        </div>
      </div>
    </div>
  );
};

/**
 * Shows what `rerunTask` asks about a task, one question at a time. It goes on the app once, over every page. When it
 * goes away with a question open, that is Not now.
 */
export const CheckFirstHost: React.FC = () => {
  const [asks, setAsks] = useState<CheckAsk[]>([]);
  const open = useRef(asks);
  open.current = asks;
  useEffect(() => {
    const leave = hostChecks((ask) => setAsks((list) => [...list, ask]));
    return () => {
      leave();
      open.current.forEach((ask) => ask.answer(false));
    };
  }, []);
  const ask = asks[0];
  if (!ask) return null;
  return (
    <CheckFirstDialog
      key={ask.id}
      question={ask.question}
      why="If it went through, running the task again could do it twice."
      again="Run again"
      onAnswer={(again) => {
        setAsks((list) => list.filter((a) => a !== ask));
        ask.answer(again);
      }}
    />
  );
};
