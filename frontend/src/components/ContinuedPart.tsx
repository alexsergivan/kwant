// one-ask-one-reply F2 (#1808) and F3 (#1809), Mira's D1.
// ContinuedPart: kwant's check made a bot add to a reply it already sent; the extra text sits in the same bubble under
// a hairline, headed "Continued after kwant’s check" (plus "Why" when the server says why). No second avatar or time.
// GuessChip: a reply's "[check]" mark, as a plain "Guess · check this" chip (never holo: a guess is the opposite of earned).
import React, { useEffect, useId, useRef, useState } from 'react';
import { CornerDownRight, Eye } from 'lucide-react';
import { GUESS_TITLE } from '../workingGroup';

export const CONTINUED_HEAD = 'Continued after kwant’s check';

/** The head line alone: under a folded part, and on a continuation shown as its own reply (first reply not loaded). */
export const ContinuedHead: React.FC<{ reason?: string | null }> = ({ reason }) => {
  const [open, setOpen] = useState(false);
  const id = useId();
  const box = useRef<HTMLSpanElement>(null);
  useEffect(() => {
    if (!open) return;
    const close = (e: Event) => {
      if (e instanceof KeyboardEvent ? e.key === 'Escape' : !box.current?.contains(e.target as Node)) setOpen(false);
    };
    document.addEventListener('keydown', close);
    document.addEventListener('pointerdown', close);
    return () => {
      document.removeEventListener('keydown', close);
      document.removeEventListener('pointerdown', close);
    };
  }, [open]);
  return (
    <p className="flex items-center gap-1.5 text-meta text-muted" data-continued-head="">
      <CornerDownRight size={12} aria-hidden="true" className="shrink-0" />
      <span>{CONTINUED_HEAD}</span>
      {reason && (
        <span ref={box} className="relative inline-flex">
          <button
            type="button"
            aria-expanded={open}
            aria-controls={id}
            onClick={() => setOpen(!open)}
            className="ml-1 rounded text-accent-ink underline underline-offset-2 hover:text-accent-hover focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-focus"
          >
            Why
          </button>
          {open && (
            <span
              id={id}
              role="note"
              className="absolute left-0 top-full z-20 mt-1.5 w-max max-w-[min(18rem,calc(100vw-3rem))] rounded-xl bg-surface-overlay px-3 py-2 text-meta text-ink2 shadow-float ring-1 ring-inset ring-hairline"
              data-continued-why=""
            >
              {reason}
            </span>
          )}
        </span>
      )}
    </p>
  );
};

/** A continuation folded into its first reply's bubble. */
export const ContinuedPart: React.FC<{ id: string; reason?: string | null; children: React.ReactNode }> = ({ id, reason, children }) => (
  <div className="mt-3 border-t border-hairline pt-3" data-continued-part={id}>
    <ContinuedHead reason={reason} />
    <div className="mt-1.5">{children}</div>
  </div>
);

/** "Guess · check this": selects the guessed words before it (the text since the last stop or comma). */
export const GuessChip: React.FC = () => {
  const ref = useRef<HTMLButtonElement>(null);
  const select = () => {
    // The chip may sit in a nowrap span with the stop after it; the guessed words are then that span's sibling.
    const el = ref.current;
    const prev = el?.previousElementSibling ?? (el?.parentElement?.classList.contains('whitespace-nowrap') ? el.parentElement.previousElementSibling : null);
    if (!prev || !prev.hasAttribute('data-guess')) return;
    const sel = window.getSelection?.();
    if (!sel) return;
    const range = document.createRange();
    range.selectNodeContents(prev);
    sel.removeAllRanges();
    sel.addRange(range);
  };
  return (
    <button
      ref={ref}
      type="button"
      title={GUESS_TITLE}
      aria-label={GUESS_TITLE}
      onClick={select}
      data-compact=""
      className="kws-hit ml-1 inline-flex h-5 items-center gap-1.5 whitespace-nowrap rounded-full border border-control-edge px-2 align-[-0.2em] text-meta leading-none text-ink2 hover:bg-surface-overlay focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-focus"
      data-guess-chip=""
    >
      <Eye size={12} aria-hidden="true" className="shrink-0 text-warn" />
      <span>Guess</span>
      <span aria-hidden="true" className="h-2.5 border-l border-hairline-strong" />
      <span>check this</span>
    </button>
  );
};
