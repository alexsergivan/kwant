// 36e: Settings › All spaces › "Find a setting". Rows are marked `data-setting-row`, the blocks
// that hold them `data-settings-section`. Words typed hide (data-find-hidden) every row whose
// label and hint don't hold all of them, and every block left with none; empty words show all again.
// The page wrappers' own `hidden` belongs to React and is never touched here.
// kwant Cloud (H2, spec §8.3): rows marked `data-hosted-hidden` are the server's to set. On Cloud they aren't rendered;
// should one ever be, search never finds it (hosted = true).

const SKIP = 'option, datalist, select, script, style, [data-find-skip]';

/** A row's words: its labels and hints, not the choices inside its pickers (the zone list has hundreds). */
export function rowText(el: Element): string {
  let out = '';
  const walk = (n: Node) => {
    if (n.nodeType === 3) out += ' ' + n.nodeValue;
    else if (n.nodeType === 1 && !(n as Element).matches(SKIP)) n.childNodes.forEach(walk);
  };
  walk(el);
  return norm(out);
}

const norm = (s: string) => s.toLowerCase().replace(/[’‘]/g, "'").replace(/\s+/g, ' ').trim();

/** Whether every typed word starts a word in the row ("me" finds "me", not the "me" in "Home"). */
export function rowMatches(text: string, words: string): boolean {
  // Apostrophes drop on both sides, so "dont" and "don't" find each other.
  const want = norm(words).replace(/'/g, '').split(' ').filter(Boolean);
  const toks = norm(text).replace(/'/g, '').split(/[^\p{L}\p{N}]+/u);
  return want.every((w) => toks.some((t) => t.startsWith(w)));
}

/** Applies the words under `root`; returns how many rows show (0 with no rows marked). */
export function filterSettingRows(root: Element, words: string, hosted = false): number {
  const on = norm(words) !== '';
  let shown = 0;
  root.querySelectorAll('[data-setting-row]').forEach((row) => {
    const locked = hosted && !!row.closest('[data-hosted-hidden]');
    const hit = !locked && (!on || rowMatches(rowText(row), words));
    row.toggleAttribute('data-find-hidden', !hit);
    if (hit) shown++;
  });
  root.querySelectorAll('[data-settings-section]').forEach((sec) => {
    const any = (!on && !hosted) || !!sec.querySelector('[data-setting-row]:not([data-find-hidden])') || (!on && !sec.querySelector('[data-setting-row]'));
    sec.toggleAttribute('data-find-hidden', !any);
    // A match inside the closed "For developers" opens it, so the row can be seen.
    if (on && any && sec instanceof HTMLDetailsElement) sec.open = true;
  });
  return shown;
}
