// new-look-shell B1 (audit.md §4 Side): the left sidebar is resizable, and its width is remembered per space on
// this device. Bad or missing values fall back to the default, so a broken store never hides the sidebar.

export const SIDEBAR_MIN = 216;
export const SIDEBAR_MAX = 420;
export const SIDEBAR_DEFAULT = 256;
/** One arrow-key press on the resize handle. */
export const SIDEBAR_STEP = 16;

const KEY = (spaceId: string) => `kw.sidebar.width.${spaceId}`;
type Store = Pick<Storage, 'getItem' | 'setItem' | 'removeItem'> | undefined;
const local = (): Store => {
  try {
    return globalThis.localStorage;
  } catch {
    return undefined;
  }
};

export const clampSidebarWidth = (w: number): number =>
  Number.isFinite(w) ? Math.round(Math.min(SIDEBAR_MAX, Math.max(SIDEBAR_MIN, w))) : SIDEBAR_DEFAULT;

export function readSidebarWidth(spaceId: string, store: Store = local()): number {
  try {
    const raw = store?.getItem(KEY(spaceId));
    if (raw == null || raw === '') return SIDEBAR_DEFAULT;
    const n = Number(raw);
    return Number.isFinite(n) ? clampSidebarWidth(n) : SIDEBAR_DEFAULT;
  } catch {
    return SIDEBAR_DEFAULT;
  }
}

/** Saves the width; the default is stored as "no value", so a reset follows a future default. */
export function saveSidebarWidth(spaceId: string, w: number, store: Store = local()): number {
  const v = clampSidebarWidth(w);
  try {
    if (v === SIDEBAR_DEFAULT) store?.removeItem(KEY(spaceId));
    else store?.setItem(KEY(spaceId), String(v));
  } catch {
    /* private mode: the width still applies until reload */
  }
  return v;
}
