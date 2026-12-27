// chat-header-title-keeps-room: the chat's name keeps its room. The header measures itself and gives way in seven
// steps (styles/headerFit.css says what each one hides), stopping at the first where the name fits. The step is
// `data-fit` on the header, so nothing re-renders and a focused button stays the same element. Phones (under 640 px)
// have no step: their header is laid out for them already.
import { useLayoutEffect, useRef, type RefObject } from 'react';
import { SM_QUERY } from './layout';

/** 7: the last resort. */
const LAST_STEP = 7;
/** From this step the buttons are icons. Losing their words costs more than losing the end of a long name. */
const ICON_STEP = 5;
/** The whole name, but at least 160 px and at most 240 px; 120 px once the buttons are icons. */
const NAME = { least: 160, most: 240, icons: 120 };
/** A badge that shortens before the name does ([data-head-shrinks], the "Working on …" one) counts as this wide. */
const SHORT_BADGE = 96;
/** The h2's gap (gap-2). */
const BADGE_GAP = 8;

/** Sent on the header when its step changed, so an open Running now list follows the pill. */
export const HEAD_FIT_EVENT = 'kw-head-fit';

/** The room the title's box needs at a step: the name, plus the badges beside it. */
export function titleNeeds(step: number, name: number, badges: number[]): number {
  const beside = badges.reduce((sum, w) => sum + BADGE_GAP + w, 0);
  const [least, most] = step < ICON_STEP ? [NAME.least, NAME.most] : [NAME.icons, NAME.icons];
  return Math.max(least, Math.min(name, most) + beside);
}

/** Puts the header on the first step where the name has its room. The header's width doesn't depend on the step, so the
 *  same width and content always end on the same one. */
export function fitHeader(header: HTMLElement): void {
  if (!window.matchMedia?.(SM_QUERY).matches) return void delete header.dataset.fit;
  const box = header.querySelector<HTMLElement>('[data-head-title]');
  const name = box?.querySelector<HTMLElement>('[data-head-name]');
  if (!box || !name || !header.clientWidth) return; // hidden (Hide chat): it is measured when it shows again
  const was = header.dataset.fit;
  const badges = [...name.parentElement!.children].filter((e): e is HTMLElement => e !== name);
  for (let step = 0; step <= LAST_STEP; step++) {
    header.dataset.fit = String(step);
    const widths = badges.map((b) => (b.hasAttribute('data-head-shrinks') ? SHORT_BADGE : b.offsetWidth));
    // + 1: both widths are rounded, and half a pixel short already shows as "…".
    if (box.clientWidth >= titleNeeds(step, name.scrollWidth + 1, widths)) break;
  }
  if (header.dataset.fit !== was) header.dispatchEvent(new Event(HEAD_FIT_EVENT));
}

/** What the header holds, as text: when it changes, the header is measured again. No layout is read here. */
function contentOf(header: HTMLElement): string {
  const pill = header.querySelector('[data-monitor-pill]');
  const parts = [...header.querySelectorAll('[data-head-name], [data-head-name] ~ *, [data-fit-repo], .kw-head-btn')].map((e) => e.textContent);
  return JSON.stringify([header.childElementCount, pill?.getAttribute('data-monitor-pill'), header.querySelector('[data-fit-faces]')?.childElementCount, ...parts]);
}

export function useHeaderFit(ref: RefObject<HTMLElement | null>): void {
  const seen = useRef('');
  // After every render, but it only measures when something in the header changed.
  useLayoutEffect(() => {
    const header = ref.current;
    if (!header) return;
    const now = contentOf(header);
    if (seen.current === now) return;
    seen.current = now;
    fitHeader(header);
  });
  useLayoutEffect(() => {
    const header = ref.current;
    if (!header) return;
    const fit = () => fitHeader(header);
    // Its width; and its height, which is in rem, so a new text size shows here too.
    const size = typeof ResizeObserver === 'undefined' ? null : new ResizeObserver(fit);
    size?.observe(header);
    document.fonts?.addEventListener?.('loadingdone', fit);
    return () => {
      size?.disconnect();
      document.fonts?.removeEventListener?.('loadingdone', fit);
    };
  }, [ref]);
}
