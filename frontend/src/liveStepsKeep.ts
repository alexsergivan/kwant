import { useLayoutEffect, useRef, useState, type MutableRefObject } from 'react';

/**
 * live-steps-keep-open: the running turn's "Steps" toggle, kept by ChatView for that turn. The live row changes form
 * while the bot works (the steps card while it waits on the person, the working scene once it works or writes), and
 * each form is a fresh component; reading `open` from here, whichever form is mounted shows what the person chose.
 * `focused` carries the toggle's focus across that swap and on to the landed reply.
 */
export interface LiveStepsKeep {
  open: boolean;
  setOpen: (open: boolean) => void;
  /** Set when a live toggle leaves the page while it has focus; the next toggle (or the landed reply) takes it. */
  focused: MutableRefObject<boolean>;
}

/** Focus was lost to the page (the focused element left), so moving it takes nothing from the person. */
export const focusLost = (): boolean => !document.activeElement || document.activeElement === document.body;

/** The open state and toggle ref for a live steps toggle; without `keep` it is the component's own, as before. */
export function useLiveStepsToggle(keep: LiveStepsKeep | undefined) {
  const [own, setOwn] = useState(false);
  const ref = useRef<HTMLButtonElement>(null);
  const focused = keep?.focused;
  useLayoutEffect(() => {
    if (!focused) return;
    if (focused.current && ref.current && focusLost()) ref.current.focus({ preventScroll: true });
    focused.current = false;
    // Runs before React removes this row's DOM, so the toggle still has focus if the person was on it.
    return () => {
      focused.current = !!ref.current && document.activeElement === ref.current;
    };
  }, [focused]);
  const open = keep ? keep.open : own;
  const toggle = () => (keep ? keep.setOpen(!keep.open) : setOwn((o) => !o));
  return { open, toggle, ref };
}
