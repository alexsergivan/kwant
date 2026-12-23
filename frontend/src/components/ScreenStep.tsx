// screen-control-s4b: the parts of an approval card for a step on this Mac's screen (screenAct.ts has the words).
import React, { useId, useLayoutEffect, useRef, useState } from 'react';
import { AppWindow, Lock } from 'lucide-react';
import { partText, screenBox, screenFacts, secretLine, type Part, type ScreenStep, type Words } from '../screenAct';

export const ScreenWords: React.FC<{ words: Words[] }> = ({ words }) => (
  <>
    {words.map((w, i) =>
      w.strong ? (
        <strong key={i} className="font-semibold text-zinc-50 [overflow-wrap:anywhere]">
          {w.t}
        </strong>
      ) : (
        <React.Fragment key={i}>{w.t}</React.Fragment>
      ),
    )}
  </>
);

export const ScreenFacts: React.FC<{ step: ScreenStep; bot: string | null }> = ({ step, bot }) => (
  <dl className="mt-2 space-y-1" data-approval-facts="">
    {screenFacts(step, bot).map(([k, v]) => (
      <div key={k} className="flex gap-2 text-ui leading-snug min-w-0">
        <dt className="shrink-0 w-[4.25rem] text-muted">{k}</dt>
        <dd className="min-w-0 text-ink break-words [overflow-wrap:anywhere]">
          {k === 'App' && <AppWindow size={14} className="inline mr-1.5 -mt-0.5 text-muted" aria-hidden="true" />}
          {v}
        </dd>
      </div>
    ))}
  </dl>
);

/** Six lines of 18 px and the box's own padding; anything longer waits behind "Show all". */
const CLOSED = 'max-h-[7.75rem] overflow-hidden';
const looksLong = (t: string) => t.length > 240 || t.split('\n').length > 6;

/** A tab, or characters nobody would see. The line can break after a tab, as after the real one. */
const Mark: React.FC<{ part: Exclude<Part, string> }> = ({ part }) =>
  'tab' in part ? (
    <>
      <span role="img" aria-label="tab" data-screen-mark="" className="text-muted">
        {partText(part)}
      </span>{' '}
    </>
  ) : (
    <span data-screen-mark="" className="mx-0.5 box-decoration-clone rounded border border-zinc-700 px-1 font-sans text-warn">
      {partText(part)}
    </span>
  );

/** What it types, whole and readable before the person says yes; a secret shows its length and nothing else. */
export const ScreenBox: React.FC<{ step: ScreenStep }> = ({ step }) => {
  const secret = secretLine(step);
  const box = screenBox(step);
  const text = box?.parts.map(partText).join('') ?? '';
  const [open, setOpen] = useState(false);
  const [long, setLong] = useState(() => looksLong(text));
  const ref = useRef<HTMLPreElement>(null);
  const id = useId();
  useLayoutEffect(() => {
    if (open || !text) return;
    const measure = () => {
      const el = ref.current;
      // Not laid out (hidden, or no browser): keep the guess from the text
      setLong(el && el.clientHeight > 0 ? el.scrollHeight > el.clientHeight + 1 : looksLong(text));
    };
    measure();
    window.addEventListener('resize', measure);
    return () => window.removeEventListener('resize', measure);
  }, [text, open]);

  if (secret) {
    return (
      <p data-screen-secret="" className="mt-2 flex items-center gap-1.5 rounded-md border border-zinc-800 bg-zinc-950/70 p-2 text-meta leading-normal text-zinc-300">
        <Lock size={12} className="shrink-0" aria-hidden="true" />
        {secret}
      </p>
    );
  }
  if (!box) return null;
  return (
    <div className="mt-2" data-screen-box="">
      <pre
        ref={ref}
        id={id}
        aria-label={box.label}
        className={`font-mono text-meta leading-normal whitespace-pre-wrap break-words [overflow-wrap:anywhere] rounded-md border border-zinc-800 bg-zinc-950/70 p-2 text-zinc-100 ${open ? '' : CLOSED}`}
      >
        {box.parts.map((p, i) => (
          <React.Fragment key={i}>{typeof p === 'string' ? p : <Mark part={p} />}</React.Fragment>
        ))}
      </pre>
      {long && (
        <button
          type="button"
          aria-expanded={open}
          aria-controls={id}
          onClick={() => setOpen((o) => !o)}
          data-screen-show-all=""
          className="-ml-2 inline-flex items-center min-h-[44px] sm:min-h-[32px] px-2 rounded-lg text-ui text-muted hover:text-zinc-100 focus-visible:outline focus-visible:outline-2 focus-visible:outline-accent-ink"
        >
          {open ? 'Show less' : 'Show all'}
        </button>
      )}
    </div>
  );
};
