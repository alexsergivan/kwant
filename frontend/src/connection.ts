// #1815: whether the app can reach kwant, from its live event stream. A drop shows "Offline · reconnecting…"
// only after OFFLINE_AFTER_MS, so a quick reconnect never flickers; "Back online" shows for BACK_FOR_MS after.
import { useEffect, useRef, useState, useSyncExternalStore } from 'react';

export const OFFLINE_AFTER_MS = 3000;
export const BACK_FOR_MS = 3000;

export type Connection = 'online' | 'offline' | 'back';

let droppedAt: number | null = null;
const listeners = new Set<() => void>();
const tell = () => listeners.forEach((l) => l());
const subscribe = (l: () => void) => {
  listeners.add(l);
  return () => void listeners.delete(l);
};

/** The event stream failed; the browser keeps trying by itself. */
export function connectionDropped(now = Date.now()): void {
  if (droppedAt !== null) return;
  droppedAt = now;
  tell();
}

/** The event stream is open again. */
export function connectionOpen(): void {
  if (droppedAt === null) return;
  droppedAt = null;
  tell();
}

export const droppedSince = () => droppedAt;

/** What to show, given when the stream dropped (null: it is open) and when it last came back. */
export function connectionState(dropped: number | null, backAt: number | null, now: number): Connection {
  if (dropped !== null) return now - dropped >= OFFLINE_AFTER_MS ? 'offline' : 'online';
  return backAt !== null && now - backAt < BACK_FOR_MS ? 'back' : 'online';
}

/** The connection as the person should see it. Ticks only to cross the 3 s marks. */
export function useConnection(): Connection {
  const dropped = useSyncExternalStore(subscribe, droppedSince, () => null);
  const [backAt, setBackAt] = useState<number | null>(null);
  const [, tick] = useState(0);
  // Only a drop that was shown as offline says "Back online".
  const wasOffline = useRef(false);
  const state = connectionState(dropped, backAt, Date.now());
  if (state === 'offline') wasOffline.current = true;
  useEffect(() => {
    if (dropped !== null) {
      const wait = dropped + OFFLINE_AFTER_MS - Date.now();
      if (wait <= 0) return;
      const t = window.setTimeout(() => tick((n) => n + 1), wait);
      return () => window.clearTimeout(t);
    }
    if (!wasOffline.current) return;
    wasOffline.current = false;
    setBackAt(Date.now());
    const t = window.setTimeout(() => setBackAt(null), BACK_FOR_MS);
    return () => window.clearTimeout(t);
  }, [dropped]);
  return state;
}
