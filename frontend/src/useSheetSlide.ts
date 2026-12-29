// A phone sheet with a handle closes when it is slid down. The result goes to its SheetHandle and is spread on its
// header, never on what scrolls: a slide inside the list only scrolls it.
// A slide never closes what Escape would keep open, nor a sheet with text typed into any of its fields: people also
// slide down to put the keyboard away.
import { type PointerEvent as ReactPointerEvent, type RefObject, useCallback, useEffect, useRef } from 'react';
import { slideKeeps } from './escape';

/** Let go this far down, or a quarter of the sheet if that is less, and it closes. */
const FAR = 96;
/** A flick closes it sooner: at least this far, and this fast (px per ms) over the last moments before the finger leaves.
 *  As fast a flick back up means no, however far down the sheet is. */
const FLICK_FAR = 24;
const FLICK_SPEED = 0.4;
const FLICK_MS = 100;
const LEAVE_MS = 180;
const BACK_MS = 200;
/** A close that left the sheet where it is: it comes back after this long. */
const STAYED_MS = 500;
const PRESSABLE = 'button, a[href], input, textarea, select, label, summary, [role="button"], [role="menu"]';

type Point = { at: number; y: number };
/** How fast a finger that leaves at `at` was going down (up is below 0). A slow phone reports few points, so the start is read between two. */
function speedAt(path: Point[], at: number): number {
  const start = at - FLICK_MS;
  const i = path.findIndex((p) => p.at >= start);
  if (i < 0) return 0; // It has rested since.
  const [a, b] = [path[i - 1], path[i]];
  const from = a ? { at: start, y: a.y + ((b.y - a.y) * (start - a.at)) / (b.at - a.at) } : b;
  return (path[path.length - 1].y - from.y) / Math.max(1, at - from.at);
}

const still = () => document.documentElement.dataset.motion === 'reduce' || !!window.matchMedia?.('(prefers-reduced-motion: reduce)').matches;

export type SheetSlide = { onPointerDown: (e: ReactPointerEvent<HTMLElement>) => void; 'data-sheet-grab': '' } | undefined;

/**
 * `on`: the sheet is open and lies at the bottom of a phone. `close` is the sheet's own close: it runs once, after the
 * sheet has left the screen (`data-sheet-leaving` until then), and has to take the sheet away. `canClose`: false while
 * it wouldn't, such as during a save; the sheet then goes back.
 */
export function useSheetSlide(sheetRef: RefObject<HTMLElement | null>, on: boolean, close: () => void, canClose?: () => boolean): SheetSlide {
  const latest = useRef({ close, canClose });
  latest.current = { close, canClose };
  /** Ends the slide under way, and forgets a close that hasn't run yet. */
  const stop = useRef<(() => void) | null>(null);

  useEffect(() => () => stop.current?.(), [on]);

  const onPointerDown = useCallback(
    (e: ReactPointerEvent<HTMLElement>) => {
      const sheet = sheetRef.current;
      if (!sheet || stop.current || !e.isPrimary || e.button !== 0) return;
      const pressed = (e.target as Element).closest(PRESSABLE);
      if (pressed && pressed !== sheet && sheet.contains(pressed)) return;
      const { pointerId: id, clientY: from } = e;
      const events = new AbortController();
      const listen = { capture: true, signal: events.signal };
      let down = 0;
      const path: Point[] = [{ at: e.timeStamp, y: from }];
      let timer = 0;

      // Straight on the element: the list inside is long, and drawing it again for every move would stutter.
      const place = (px: number, transition = 'none') => {
        sheet.style.transition = transition;
        sheet.style.transform = `translateY(${px}px)`;
      };
      const settle = () => {
        stop.current = null;
        events.abort();
        window.clearTimeout(timer);
        sheet.removeAttribute('data-sheet-leaving');
        // In its place at once, also where its own class would animate the way there.
        sheet.style.transition = 'none';
        sheet.style.transform = '';
        void sheet.offsetHeight;
        sheet.style.transition = '';
      };
      const back = () => {
        settle();
        if (!down || still()) return;
        // From where the finger left it, back up.
        sheet.animate?.([{ transform: `translateY(${down}px)` }, { transform: 'none' }], { duration: BACK_MS, easing: 'ease-out' });
      };
      const leave = () => {
        events.abort();
        down = sheet.offsetHeight;
        const ms = still() ? 0 : LEAVE_MS;
        if (ms) {
          sheet.setAttribute('data-sheet-leaving', '');
          place(down, `transform ${ms}ms ease-out`);
        }
        // Never in the same moment as the finger leaves: its click would land on what is behind the sheet.
        timer = window.setTimeout(() => {
          latest.current.close();
          timer = window.setTimeout(back, STAYED_MS);
        }, ms);
      };

      e.currentTarget.setPointerCapture?.(id);
      // Still coming in, or on its way back: it is in its place from here on.
      sheet.getAnimations?.().forEach((a) => a.cancel());
      stop.current = settle;

      window.addEventListener('pointermove', (m) => {
        if (m.pointerId !== id) return;
        path.push({ at: m.timeStamp, y: m.clientY });
        down = Math.max(0, m.clientY - from);
        place(down);
      }, listen);
      window.addEventListener('pointerup', (u) => {
        if (u.pointerId !== id) return;
        const speed = speedAt(path, u.timeStamp);
        const far = down > Math.min(FAR, sheet.offsetHeight / 4) || (down >= FLICK_FAR && speed >= FLICK_SPEED);
        if (far && speed > -FLICK_SPEED && !slideKeeps(sheet) && latest.current.canClose?.() !== false) leave();
        else back();
      }, listen);
      // A second finger, a pointer that is taken away, a phone that is turned: back in its place, never stuck halfway.
      for (const gone of ['pointerdown', 'pointercancel', 'lostpointercapture', 'resize']) window.addEventListener(gone, back, listen);
    },
    [sheetRef],
  );

  return on ? { onPointerDown, 'data-sheet-grab': '' } : undefined;
}
