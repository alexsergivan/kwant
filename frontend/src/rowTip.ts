// Where a sidebar row's tooltip goes, and what it steps aside for (components/RowTip.tsx draws it).

/** Between the row and the tooltip, and between the tooltip and the window's edges. */
const GAP = 8;
/** The tooltip's widest (320) and its gap: with less than this on the right of the row, it goes below. */
export const ROOM_RIGHT = 328;

type Box = { top: number; right: number; bottom: number; left: number };
type Size = { width: number; height: number };

/** Right of the row, tops level; with no room there below it, left edges level; and above when below doesn't fit. */
export function placeRowTip(row: Box, tip: Size, win: Size): { top: number; left: number } {
  const lowest = win.height - GAP - tip.height;
  if (win.width - row.right >= ROOM_RIGHT) return { top: Math.max(GAP, Math.min(row.top, lowest)), left: row.right + GAP };
  const below = row.bottom + GAP;
  const top = below <= lowest ? below : row.top - GAP - tip.height;
  return { top: Math.max(GAP, Math.min(top, lowest)), left: Math.max(GAP, Math.min(row.left, win.width - GAP - tip.width)) };
}

/** A menu or a dialog is open. One the row itself stands in doesn't count. */
export function menuOpenBeside(row: Element): boolean {
  return [...document.querySelectorAll('[role="menu"], [aria-modal="true"], [role="alertdialog"], dialog[open]')].some((m) => !m.contains(row));
}
