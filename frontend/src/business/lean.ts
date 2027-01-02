// Buttons marked data-magnetic lean toward the mouse, their label a little further (business.css draws it).
const VARS = ['--bz-mx', '--bz-my', '--bz-mx2', '--bz-my2'];

/** The page's pointermove handler: leans the button under the mouse and lets go of any other. */
export function lean(e: { target: EventTarget | null; currentTarget: Element; pointerType: string; clientX: number; clientY: number }) {
  const t = e.pointerType === 'mouse' ? (e.target as Element | null)?.closest<HTMLElement>('[data-magnetic]') : null;
  e.currentTarget.querySelectorAll<HTMLElement>('[data-magnetic][style*="--bz-mx"]').forEach((b) => {
    if (b !== t) VARS.forEach((v) => b.style.removeProperty(v));
  });
  if (!t) return;
  const r = t.getBoundingClientRect();
  const dx = (e.clientX - (r.left + r.width / 2)) / (r.width / 2);
  const dy = (e.clientY - (r.top + r.height / 2)) / (r.height / 2);
  [dx * 3, dy * 2, dx * 2, dy * 1.5].forEach((v, i) => t.style.setProperty(VARS[i], `${v.toFixed(1)}px`));
}
