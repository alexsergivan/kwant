import { useCallback, useRef, useState, type MutableRefObject } from 'react';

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
  const el = useRef<HTMLButtonElement | null>(null);
  const focused = keep?.focused;
  // A callback ref, not an unmount cleanup: the toggle can leave while its row stays (the scene keeps showing once the
  // turn's steps are gone). React detaches it before removing the button, so it still has focus if the person was on it.
  const ref = useCallback(
    (node: HTMLButtonElement | null) => {
      if (node) {
        el.current = node;
        if (focused?.current && focusLost()) node.focus({ preventScroll: true });
        if (focused) focused.current = false;
        return;
      }
      if (focused) focused.current = !!el.current && document.activeElement === el.current;
      el.current = null;
    },
    [focused],
  );
  const open = keep ? keep.open : own;
  const toggle = () => (keep ? keep.setOpen(!keep.open) : setOwn((o) => !o));
  return { open, toggle, ref };
}
