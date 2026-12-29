// work-transparency slice 1 (design.md §3, 01-dev-ticket-390): the phone's Work sheet and its header button.
// Full height minus 64, rounded top, a grab handle, "Work" and a 44 px close. Esc or the close puts focus back on
// the header button.
import React, { useEffect, useId, useRef } from 'react';
import { Route, X } from 'lucide-react';
import { focusTargets } from '../../escape';
import { trapFocusTarget } from '../../imports';
import { useSheetSlide } from '../../useSheetSlide';
import { SheetHandle } from '../SheetHandle';

export interface WorkButtonProps {
  open: boolean;
  onClick: () => void;
  /** Amber when the job waits on the person (slice 2 fills it). */
  needsYou?: boolean;
  buttonRef?: React.Ref<HTMLButtonElement>;
}

/** The phone layout's Work button (lucide route; shown below 768 px) with a visible "Work" caption, sized like its
 *  neighbours Edit and Browser (ChatView's headPhone): below 640 px it stacks into a 44 x 44 target, from 640 to 767 px
 *  it is the same short pill they are (work-tab-labels N2, A1). */
export const WorkButton: React.FC<WorkButtonProps> = ({ open, onClick, buttonRef }) => (
  <button
    ref={buttonRef}
    type="button"
    onClick={onClick}
    aria-label="Work"
    aria-haspopup="dialog"
    aria-expanded={open}
    title="Work: what the bot is doing and what comes next"
    data-work-button=""
    className="kw-head-btn max-sm:flex-col max-sm:gap-0.5 max-sm:h-11 max-sm:min-w-11 max-sm:px-1 shrink-0 flex items-center justify-center gap-1.5 px-2.5 py-1 rounded-lg text-meta font-medium text-zinc-200 bg-ink/[0.04] hover:bg-ink/[0.09] hover:text-zinc-50 border border-hairline-strong transition-colors motion-reduce:transition-none cursor-pointer focus-visible:outline focus-visible:outline-2 focus-visible:outline-focus"
  >
    <Route size={12} className="text-zinc-400" aria-hidden="true" />
    <span className="max-sm:leading-3" data-head-caption="">
      Work
    </span>
  </button>
);

export interface WorkSheetProps {
  open: boolean;
  onClose: () => void;
  /** Where focus goes on close: the header's Work button. */
  returnFocus?: React.RefObject<HTMLButtonElement | null>;
  children: React.ReactNode;
}

export const WorkSheet: React.FC<WorkSheetProps> = ({ open, onClose, returnFocus, children }) => {
  const closeRef = useRef<HTMLButtonElement>(null);
  const sheetRef = useRef<HTMLElement>(null);
  const titleId = useId();

  useEffect(() => {
    if (open) closeRef.current?.focus();
  }, [open]);

  const close = () => {
    onClose();
    returnFocus?.current?.focus();
  };
  const slide = useSheetSlide(sheetRef, open, close);
  if (!open) return null;
  return (
    <>
      <div aria-hidden="true" className="fixed inset-0 z-[60] bg-scrim" onClick={close} data-work-scrim="" />
      <section
        ref={sheetRef}
        role="dialog"
        aria-modal="true"
        aria-labelledby={titleId}
        data-work-sheet=""
        onKeyDown={(e) => {
          // aria-modal: Tab and Shift+Tab cycle inside the sheet, never into the chat behind the scrim.
          if (e.key === 'Tab' && sheetRef.current) {
            const all = focusTargets(sheetRef.current, document.activeElement);
            const to = trapFocusTarget(all.length, all.indexOf(document.activeElement as HTMLElement), e.shiftKey);
            if (to !== null) {
              e.preventDefault();
              all[to].focus();
            }
            return;
          }
          // Esc inside the tab already went back to the chat (WorkTab prevents default); anywhere else it closes.
          if (e.key === 'Escape' && !e.defaultPrevented) {
            e.preventDefault();
            close();
          }
        }}
        className="fixed inset-x-0 bottom-0 top-16 z-[61] flex flex-col bg-panel rounded-t-[var(--kw-r-lg)] shadow-panel border-t border-hairline"
      >
        <SheetHandle slide={slide} />
        <div {...slide} className="flex items-center justify-between pl-4 pr-1 h-14 shrink-0">
          <h2 id={titleId} className="text-body font-semibold text-ink">
            Work
          </h2>
          <button
            ref={closeRef}
            type="button"
            onClick={close}
            aria-label="Close Work"
            data-work-sheet-close=""
            className="w-11 h-11 inline-flex items-center justify-center rounded-lg text-ink2 hover:text-ink hover:bg-ink/[0.06] cursor-pointer focus-visible:outline focus-visible:outline-2 focus-visible:outline-focus"
          >
            <X size={20} aria-hidden="true" />
          </button>
        </div>
        <div className="flex-1 min-h-0 flex flex-col pb-[env(safe-area-inset-bottom)]">{children}</div>
      </section>
    </>
  );
};
