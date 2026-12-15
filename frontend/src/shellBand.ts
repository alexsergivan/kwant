// new-look-layers 1b (direction.md "1024 px and 390 px behaviour", build-list.md PR 1b): which width band the desktop
// shell is in. Each band lays out the sidebar and the Panel differently:
//  - wide   (1280 and up): sidebar docked, Panel beside main.
//  - mid    (1024 to 1279): opening the Panel folds the sidebar; Show sidebar opens it as a drawer over main.
//  - narrow (768 to 1023): the sidebar is folded; the Panel is a floating sheet over main.
//  - phone  (under 768): the phone layout.
import { useEffect, useState } from 'react';

export type ShellBand = 'wide' | 'mid' | 'narrow' | 'phone';

export const WIDE_QUERY = '(min-width: 1280px)';
export const MID_QUERY = '(min-width: 1024px)';
export const DESK_QUERY = '(min-width: 768px)';
/** The Panel floats over main as a sheet below this width (down to where the phone's bottom sheet takes over, 640). */
export const PANEL_SHEET_QUERY = '(max-width: 1023px)';

/** The rail capsule and the narrowest the main sheet gets beside the Panel at 1024 to 1279. */
export const RAIL_W = 56;
export const MAIN_MIN = 560;
/** The drawer's width (the sidebar's default). */
export const DRAWER_W = 248;

export function bandFor(width: number): ShellBand {
  if (width >= 1280) return 'wide';
  if (width >= 1024) return 'mid';
  if (width >= 768) return 'narrow';
  return 'phone';
}

/** The shell gap at a window width (look.json > shell: 8 from 1280, 6 from 768, 0 under). */
export function gapFor(width: number): number {
  return width >= 1280 ? 8 : width >= 768 ? 6 : 0;
}

function current(): ShellBand {
  if (typeof window === 'undefined') return 'wide';
  const m = (q: string) => !!window.matchMedia?.(q).matches;
  if (!window.matchMedia) return bandFor(window.innerWidth || 1280);
  return m(WIDE_QUERY) ? 'wide' : m(MID_QUERY) ? 'mid' : m(DESK_QUERY) ? 'narrow' : 'phone';
}

export function useShellBand(): ShellBand {
  const [band, setBand] = useState<ShellBand>(current);
  useEffect(() => {
    if (typeof window === 'undefined' || !window.matchMedia) return;
    const qs = [WIDE_QUERY, MID_QUERY, DESK_QUERY].map((q) => window.matchMedia(q));
    const on = () => setBand(current());
    qs.forEach((q) => q.addEventListener?.('change', on));
    on();
    return () => qs.forEach((q) => q.removeEventListener?.('change', on));
  }, []);
  return band;
}
