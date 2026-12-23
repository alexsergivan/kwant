// kwant Life F1: is Life on in this space, the Today read, and the `life` events on the space stream (spec §5.3).
// Until Vega's S2 switch API exists, the switch reads as off with no network call, so nobody sees Today yet.
// Tests and the screenshot harness replace `lifeSwitchSource.get` and `todaySource.get` to show the fixture.

import { useEffect, useState, useSyncExternalStore } from 'react';
import { personFetch } from '../auth';
import type { LifeEvent, LifeTodayResponse } from './types';
import { todayFrom } from './today';
import { lifeApi, lifeSettingsSource } from './settings';

type Listener = () => void;

const switches = new Map<string, boolean>();
const switchListeners = new Set<Listener>();
const eventListeners = new Set<(e: LifeEvent) => void>();

/** Where the switch comes from: S2's GET /api/spaces/:id/life once `lifeApi.ready` (F3); until then Life is off, no call. */
export const lifeSwitchSource = {
  get: async (space: string): Promise<{ on: boolean }> => (lifeApi.ready ? { on: (await lifeSettingsSource.get(space)).on } : { on: false }),
};

/** Where the Today read comes from (spec §5.1). */
export const todaySource = {
  get: async (space: string): Promise<LifeTodayResponse> => {
    const res = await personFetch(`/api/life/today?space=${encodeURIComponent(space)}`);
    if (!res.ok) throw new Error(`life today ${res.status}`);
    return todayFrom((await res.json()) as LifeTodayResponse);
  },
};

export const lifeStore = {
  isOn: (space: string | null | undefined): boolean => !!(space && switches.get(space)),
  setOn(space: string, on: boolean) {
    if (switches.get(space) === on) return;
    switches.set(space, on);
    switchListeners.forEach((l) => l());
  },
  /** Reads the switch once per space; a failure keeps Life off. */
  async load(space: string) {
    try {
      const { on } = await lifeSwitchSource.get(space);
      lifeStore.setOn(space, !!on);
    } catch {
      lifeStore.setOn(space, false);
    }
  },
  /** A `life` event from the space stream: flip the switch if it says so, then tell Today to refetch. */
  event(e: LifeEvent) {
    if (typeof e.on === 'boolean') lifeStore.setOn(e.space_id, e.on);
    eventListeners.forEach((l) => l(e));
  },
  subscribe(l: Listener) {
    switchListeners.add(l);
    return () => void switchListeners.delete(l);
  },
  onEvent(l: (e: LifeEvent) => void) {
    eventListeners.add(l);
    return () => void eventListeners.delete(l);
  },
  /** Tests only. */
  _reset() {
    switches.clear();
    switchListeners.clear();
    eventListeners.clear();
  },
};

/** True only once the switch says Life is on in this space. */
export function useLifeOn(space: string | null | undefined): boolean {
  useEffect(() => {
    if (space) void lifeStore.load(space);
  }, [space]);
  return useSyncExternalStore(lifeStore.subscribe, () => lifeStore.isOn(space), () => false);
}

/** Calls `fn` for each `life` event in this space (the SSE hook). */
export function useLifeEvents(space: string | null | undefined, fn: (e: LifeEvent) => void) {
  const [ref] = useState(() => ({ fn }));
  ref.fn = fn;
  useEffect(() => {
    if (!space) return;
    return lifeStore.onEvent((e) => {
      if (e.space_id === space) ref.fn(e);
    });
  }, [space, ref]);
}

/** Parses a raw SSE payload for `case 'life'`; null when it isn't one. */
export function lifeEventOf(data: unknown): LifeEvent | null {
  if (!data || typeof data !== 'object') return null;
  const d = data as Record<string, unknown>;
  const space = d.space_id;
  if (typeof space !== 'string' || !space) return null;
  return {
    space_id: space,
    moment_id: typeof d.moment_id === 'string' ? d.moment_id : null,
    state: typeof d.state === 'string' ? (d.state as LifeEvent['state']) : null,
    on: typeof d.on === 'boolean' ? d.on : undefined,
  };
}
