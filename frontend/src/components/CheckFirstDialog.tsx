import React, { useEffect, useRef } from 'react';
import { useEscapeLayer } from '../escape';

const BTN = 'min-h-[44px] sm:min-h-[36px] flex-1 sm:flex-none rounded-lg px-4 text-ui focus-visible:outline focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-sky-300';

/** Retry met a question that asks the person to check a step first: that question, then Send again or Not now. */
export const CheckFirstDialog: React.FC<{ question: string; onAnswer: (again: boolean) => void }> = ({ question, onAnswer }) => {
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
        <p id="check-first-why" className="mt-2 text-ui leading-5 text-zinc-300">If it went out, sending your message again could do it twice.</p>
        <div className="mt-4 flex justify-end gap-2">
          <button ref={notNow} type="button" onClick={() => onAnswer(false)} className={`${BTN} border border-hairline-strong text-zinc-100 hover:bg-ink/5`} data-not-now>Not now</button>
          <button type="button" onClick={() => onAnswer(true)} className={`${BTN} border border-warn/40 bg-warn/15 font-medium text-warn hover:bg-warn/25`} data-send-again>Send again</button>
        </div>
      </div>
    </div>
  );
};
