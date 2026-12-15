import React, { useId, useLayoutEffect, useRef, useState } from 'react';
import { ChevronDown } from 'lucide-react';

/** user-messages-read-well (#1811): a message bubble taller than FOLD_PX shows its first FOLD_PX until opened.
 *  One only a little taller (under FOLD_SLACK more) shows whole: hiding a few lines behind a button helps nobody. */
export const FOLD_PX = 400;
export const FOLD_SLACK = 80;

/** True when content this tall folds. */
export const bubbleFolds = (height: number) => height > FOLD_PX + FOLD_SLACK;

/** True when `el` sits wholly inside the folded box's clear part: above the 3rem fade at its bottom, and the box not
 *  scrolled (a browser can scroll an overflow-hidden box to reach focus, which would hide the top instead). */
function inView(el: Element, box: HTMLElement) {
  if (box.scrollTop > 0) return false;
  const rem = parseFloat(getComputedStyle(document.documentElement).fontSize) || 16;
  const b = box.getBoundingClientRect();
  const r = el.getBoundingClientRect();
  return r.top >= b.top && r.bottom <= b.bottom - 3 * rem;
}

export function BubbleFold({ children }: { children: React.ReactNode }) {
  const id = useId();
  const box = useRef<HTMLDivElement>(null);
  const toggle = useRef<HTMLButtonElement>(null);
  const [tall, setTall] = useState(false);
  const [open, setOpen] = useState(false);
  const folding = useRef(false);

  useLayoutEffect(() => {
    const el = box.current;
    if (!el) return;
    // scrollHeight is the whole content's height even while it is clipped; a new width (a rotated phone) re-measures.
    const measure = () => setTall(bubbleFolds(el.scrollHeight));
    measure();
    const ro = typeof ResizeObserver === 'undefined' ? null : new ResizeObserver(measure);
    ro?.observe(el);
    if (el.firstElementChild) ro?.observe(el.firstElementChild);
    return () => ro?.disconnect();
  }, []);

  // Folding a paste you read to its end removes its height above the button: bring the button back into view.
  useLayoutEffect(() => {
    if (!folding.current) return;
    folding.current = false;
    toggle.current?.scrollIntoView?.({ block: 'nearest' });
  }, [open]);

  const folded = tall && !open;
  return (
    <>
      <div
        ref={box}
        id={id}
        data-bubble-fold={tall ? (open ? 'open' : 'folded') : undefined}
        // A link or Copy past the fold is still a tab stop: reaching it opens the bubble, so focus is never hidden (WCAG 2.4.11).
        // One already in view (a Copy you click in the first 400 px) leaves it folded (bubble-fold-copy-stays-folded).
        onFocus={(e) => {
          if (folded && !inView(e.target, e.currentTarget)) setOpen(true);
        }}
        className={folded ? 'max-h-[25rem] overflow-hidden [mask-image:linear-gradient(to_bottom,black_calc(100%_-_3rem),transparent)] [-webkit-mask-image:linear-gradient(to_bottom,black_calc(100%_-_3rem),transparent)]' : undefined}
      >
        <div>{children}</div>
      </div>
      {tall && (
        <button
          type="button"
          ref={toggle}
          aria-expanded={open}
          aria-controls={id}
          data-bubble-fold-toggle=""
          onClick={() => {
            folding.current = open;
            setOpen(!open);
          }}
          className="mt-1 -mb-1 inline-flex min-h-[44px] sm:min-h-[32px] items-center gap-1.5 rounded-md px-2 -mx-2 text-meta font-medium text-sky-300 hover:text-sky-200 focus-visible:outline focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-sky-400"
        >
          <ChevronDown size={14} aria-hidden="true" className={open ? 'rotate-180' : undefined} />
          {open ? 'Show less' : 'Show all'}
        </button>
      )}
    </>
  );
}
