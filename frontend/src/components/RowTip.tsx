import React, { useEffect, useLayoutEffect, useRef, useState } from 'react';
import { createPortal } from 'react-dom';
import { menuOpenBeside, placeRowTip } from '../rowTip';

/** The one open tooltip of the sidebar's rows: 300 ms after hover, at once on keyboard focus, never on a phone or a tap. */
export function useRowTip(phone: boolean) {
  const [open, setOpen] = useState<{ id: string; row: HTMLElement } | null>(null);
  const timer = useRef<number | null>(null);
  const touch = useRef(false);
  const stop = () => {
    if (timer.current) window.clearTimeout(timer.current);
    timer.current = null;
  };
  const hide = () => {
    stop();
    setOpen(null);
  };
  const show = (id: string, row: HTMLElement, delay: number) => {
    stop();
    if (phone) return;
    const now = () => {
      if (!menuOpenBeside(row)) setOpen({ id, row });
    };
    if (delay) timer.current = window.setTimeout(now, delay);
    else now();
  };
  useEffect(() => stop, []);
  // The row lost its sentence (or left) while its tooltip was open: forget it, so that the next sentence doesn't open one
  // with nobody on the row.
  useEffect(() => {
    if (open && !document.querySelector('[data-row-tip]')) setOpen(null);
  });
  return {
    open,
    hide,
    /** For the row. A tap also sends the browser's made-up mouse events, which would leave the tooltip over the chat. */
    hover: (id: string | undefined) => ({
      onPointerEnter: (e: React.PointerEvent) => {
        touch.current = e.pointerType === 'touch';
      },
      onMouseEnter: (e: React.MouseEvent<HTMLElement>) => {
        if (id && !touch.current) show(id, e.currentTarget, 300);
      },
      onMouseLeave: hide,
    }),
    /** For the row's button. */
    focus: (id: string | undefined) => ({
      onFocus: (e: React.FocusEvent<HTMLElement>) => {
        if (id && e.currentTarget.matches?.(':focus-visible')) show(id, e.currentTarget.parentElement!, 0);
      },
      onBlur: hide,
    }),
  };
}

/**
 * The drawn tooltip. It stands in <body>, since the row has a layer of its own (.kw-raise) and the list fades at its
 * bottom, so inside the row the chat covers it. A screen reader never meets it: the row keeps the same words, hidden,
 * and its button is described by those.
 */
export const RowTip: React.FC<{ row: HTMLElement; head?: string; line?: string; overDrawer: boolean; onClose: () => void }> = ({ row, head, line, overDrawer, onClose }) => {
  const box = useRef<HTMLDivElement>(null);
  const [at, setAt] = useState<{ top: number; left: number } | null>(null);
  const place = () => {
    const { width, height } = box.current!.getBoundingClientRect();
    const next = placeRowTip(row.getBoundingClientRect(), { width, height }, { width: window.innerWidth, height: window.innerHeight });
    setAt((was) => (was && was.top === next.top && was.left === next.left ? was : next));
  };
  // After every render: the words or the row's place in the list may have changed
  useLayoutEffect(place);
  const now = useRef({ place, onClose });
  now.current = { place, onClose };
  useEffect(() => {
    const close = () => now.current.onClose();
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') close();
    };
    // Only a scroll that moves the row: a chat that follows its reply scrolls all the time
    const onScroll = (e: Event) => {
      if ((e.target as Node).contains(row)) close();
    };
    const onResize = () => now.current.place();
    // Tab to a row out of view scrolls it into view, and that scroll is reported before the next frame
    const frame = requestAnimationFrame(() => {
      now.current.place();
      document.addEventListener('scroll', onScroll, true);
    });
    const menus = new MutationObserver(() => {
      if (menuOpenBeside(row)) close();
    });
    menus.observe(document.body, { childList: true, subtree: true });
    document.addEventListener('keydown', onKey, true);
    window.addEventListener('resize', onResize);
    return () => {
      cancelAnimationFrame(frame);
      menus.disconnect();
      document.removeEventListener('scroll', onScroll, true);
      document.removeEventListener('keydown', onKey, true);
      window.removeEventListener('resize', onResize);
    };
  }, [row]);
  return createPortal(
    <div
      ref={box}
      data-row-tip=""
      aria-hidden="true"
      style={at ?? { top: 0, left: 0, visibility: 'hidden' }}
      className={`fixed ${overDrawer ? 'z-50' : 'z-40'} max-w-[320px] rounded-lg border border-hairline-strong bg-surface-overlay px-2.5 py-2 text-meta shadow-float pointer-events-none kw-tip-in`}
    >
      <span className="block text-zinc-400">{head}</span>
      <span className="block text-zinc-100 break-words whitespace-normal">{line}</span>
    </div>,
    document.body,
  );
};
