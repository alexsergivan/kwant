import { useEffect, useState } from 'react';
import { LOW_QUERY } from './layout';
import { LOW_HEIGHTS } from './lowHeights';

/** Whether a media query matches, kept in sync with resizes and rotation. */
export function useMedia(query: string): boolean {
  const [matches, setMatches] = useState(() => typeof window !== 'undefined' && !!window.matchMedia?.(query).matches);
  useEffect(() => {
    const mq = window.matchMedia?.(query);
    if (!mq) return;
    const on = () => setMatches(mq.matches);
    on();
    mq.addEventListener?.('change', on);
    return () => mq.removeEventListener?.('change', on);
  }, [query]);
  return matches;
}

const coveredHeights = () => (typeof document === 'undefined' ? null : document.documentElement.getAttribute('data-kw-covered'));

/** Whether under 400 px are in view: the window is that low, or a keyboard covers it (the mark of trackAppHeight, pwa.ts).
 *  As in tailwind.config.js, only the mark counts while it is there. */
export function useLowView(): boolean {
  const low = useMedia(LOW_QUERY);
  const [covered, setCovered] = useState(coveredHeights);
  useEffect(() => {
    if (typeof MutationObserver === 'undefined') return;
    const on = () => setCovered(coveredHeights());
    on();
    const seen = new MutationObserver(on);
    seen.observe(document.documentElement, { attributes: true, attributeFilter: ['data-kw-covered'] });
    return () => seen.disconnect();
  }, []);
  return covered === null ? low : covered.split(' ').includes(String(LOW_HEIGHTS.chat));
}
