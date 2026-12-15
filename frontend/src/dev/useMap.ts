// The Map tab's data hook, apart from MapTab.tsx so the Dev desk can read the map while the tab's UI (MapPanel)
// loads lazily with its own chunk (ui-perf budget, #1595).

import { useEffect, useSyncExternalStore } from 'react';
import { mapStore, type MapData } from './map';

/** App re-sends the `dev_card` SSE as this window event (DevDesk's DEV_CARD_EVENT; repeated to keep the import one-way). */
const DEV_CARD_EVENT = 'kwant:dev-card';
/** While a map is being drawn, read it again this often, on top of every dev card event (no tight loop). */
export const DRAWING_REREAD_MS = 20_000;

export interface MapBot {
  id: string;
  name: string;
  role?: string | null;
}

/** The map of one repo; reads again on dev card events and, while drawing, every 20 s. */
export function useMap(space: string, repo: string | null, on: boolean): MapData {
  const data = useSyncExternalStore(mapStore.subscribe, () => mapStore.get(space, repo), () => mapStore.get(space, repo));
  useEffect(() => {
    if (on) void mapStore.load(space, repo);
  }, [space, repo, on]);
  useEffect(() => {
    if (!on) return undefined;
    const onCard = (e: Event) => {
      const id = (e as CustomEvent<{ space_id?: string } | undefined>).detail?.space_id;
      if (!id || id === space) void mapStore.load(space, repo);
    };
    window.addEventListener(DEV_CARD_EVENT, onCard);
    return () => window.removeEventListener(DEV_CARD_EVENT, onCard);
  }, [space, repo, on]);
  const drawing = data.asked || data.map?.stale?.kind === 'drawing';
  useEffect(() => {
    if (!on || !drawing) return undefined;
    const t = window.setInterval(() => void mapStore.load(space, repo), DRAWING_REREAD_MS);
    return () => window.clearInterval(t);
  }, [space, repo, on, drawing]);
  return data;
}
