// new-look-layers 3 (build-list row 3, decision 3): the sidebar's right-aligned counts, only from real server data.
// Routines: the space's enabled routines (GET /api/routines). Mission board: `open_missions_now` on
// GET /api/missions/insights (null while the board is off). Channels: `unread` on GET /api/channels (Lin, #2064).
// A server without the field, an error or 0 shows no count.
import { useEffect, useState } from 'react';
import { continuityApi } from './continuity';
import { missionsApi } from './missions';

/** A count worth drawing, or null (no data, bad data, or nothing to count). */
export function shownCount(n: unknown): number | null {
  return typeof n === 'number' && Number.isFinite(n) && n > 0 ? Math.floor(n) : null;
}

/** "99+" past 99, as the other sidebar numbers. */
export function countText(n: number): string {
  return n > 99 ? '99+' : String(n);
}

/** Active routines: the enabled ones in the list, or null when the list isn't a list. */
export function activeRoutines(list: unknown): number | null {
  return Array.isArray(list) ? shownCount(list.filter((r) => !!r && (r as { enabled?: unknown }).enabled === true).length) : null;
}

/** Open missions from the insights object, or null (an older server, or the board is off). */
export function openMissions(insights: unknown): number | null {
  return insights && typeof insights === 'object' ? shownCount((insights as { open_missions_now?: unknown }).open_missions_now) : null;
}

/** A channel's unread bot messages, or null when the server doesn't say. */
export function channelUnread(c: { unread?: unknown }): number | null {
  return shownCount(c.unread);
}

export interface SidebarCounts {
  routines: number | null;
  missions: number | null;
}

/**
 * Loads the two page counts for a space: on a space switch, when `refresh` changes (App passes the open page, so
 * coming back from the board or Routines reloads), and when the window gets focus again. No polling.
 */
export function useSidebarCounts(spaceId: string, want: { routines: boolean; missions: boolean }, refresh: unknown): SidebarCounts {
  const [counts, setCounts] = useState<SidebarCounts & { space: string }>({ space: spaceId, routines: null, missions: null });
  const [focusTick, setFocusTick] = useState(0);
  useEffect(() => {
    const onFocus = () => setFocusTick((t) => t + 1);
    window.addEventListener('focus', onFocus);
    return () => window.removeEventListener('focus', onFocus);
  }, []);
  useEffect(() => {
    let live = true;
    const r = want.routines ? continuityApi.routines().then(activeRoutines, () => null) : Promise.resolve(null);
    const m = want.missions ? missionsApi.insights().then(openMissions, () => null) : Promise.resolve(null);
    void Promise.all([r, m]).then(([routines, missions]) => {
      if (live) setCounts({ space: spaceId, routines, missions });
    });
    return () => {
      live = false;
    };
  }, [spaceId, want.routines, want.missions, refresh, focusTick]);
  // A space switch never shows the old space's numbers while the new ones load.
  return counts.space === spaceId ? counts : { routines: null, missions: null };
}
