/** Puts text on the clipboard. True only when the browser says it did; false when it refused (a denied
 *  permission) or offers no way to copy. Callers say "Copied" or "Couldn't copy" from this. Call it straight
 *  from the click, with nothing awaited before it: without a clipboard it only works while the click runs. */
export async function copyText(text: string): Promise<boolean> {
  const clip = typeof navigator !== 'undefined' ? navigator.clipboard : undefined;
  if (!clip || typeof clip.writeText !== 'function') return copyBySelecting(text);
  try {
    await clip.writeText(text);
    return true;
  } catch {
    return false;
  }
}

/** The older way, for a page at a plain http address, where the browser gives no clipboard: select the text in an
 *  unseen field and run the browser's own Copy. Focus and the person's selection go back to where they were. */
function copyBySelecting(text: string): boolean {
  if (typeof document === 'undefined') return false;
  const had = document.activeElement as HTMLElement | null;
  const picked = document.getSelection();
  const ranges = picked ? Array.from({ length: picked.rangeCount }, (_, i) => picked.getRangeAt(i)) : [];
  const area = document.createElement('textarea');
  area.value = text;
  // Read-only, so a phone doesn't open its keyboard; 16 px, so iOS doesn't zoom in on it.
  area.readOnly = true;
  area.setAttribute('aria-hidden', 'true');
  Object.assign(area.style, { position: 'fixed', top: '0', left: '0', opacity: '0', fontSize: '16px' });
  try {
    document.body.appendChild(area);
    area.focus({ preventScroll: true });
    area.select();
    return document.execCommand('copy');
  } catch {
    return false;
  } finally {
    area.remove();
    const pick = () => {
      if (!picked || !ranges.length) return;
      picked.removeAllRanges();
      ranges.forEach((r) => picked.addRange(r));
    };
    // Focus first: in Firefox, and in WebKit after Enter, moving it clears what is selected on the page.
    // A text field keeps its own cursor and selection, which come back with the focus, so there it goes last.
    const inField = had?.tagName === 'INPUT' || had?.tagName === 'TEXTAREA';
    if (inField) pick();
    had?.focus?.({ preventScroll: true });
    if (!inField) pick();
  }
}
