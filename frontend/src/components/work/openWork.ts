// work-transparency slice 1: anything that wants the Work tab (See plan in the strip, "N steps planned  See plan"
// under a reply) calls openWork(). ChatView opens the Panel on Work (desktop) or the Work sheet (phone).
export const OPEN_WORK_EVENT = 'kw:open-work';

export function openWork(): void {
  if (typeof window === 'undefined') return;
  window.dispatchEvent(new CustomEvent(OPEN_WORK_EVENT));
}

/** Listen for openWork(); returns the unsubscribe. */
export function onOpenWork(fn: () => void): () => void {
  if (typeof window === 'undefined') return () => {};
  window.addEventListener(OPEN_WORK_EVENT, fn);
  return () => window.removeEventListener(OPEN_WORK_EVENT, fn);
}
