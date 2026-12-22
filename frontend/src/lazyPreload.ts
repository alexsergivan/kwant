// lazy-preload: a lazy panel whose chunk can be fetched before it is first opened.
//
// React 19 holds a Suspense reveal until 300 ms after its fallback shows, so a panel that suspends on its first open
// shows up ~0.2 s late. Fetching the chunk early isn't enough on its own: a click renders synchronously, and React.lazy
// still suspends once on a promise that has already resolved. So once the chunk is in, the panel renders the loaded
// component directly and never suspends.
//
// Warm-up runs in two ways, neither touching the first load: every panel once the app is idle after first paint
// (`preloadPanelsWhenIdle`, skipped under Save-Data), and one panel when the pointer or focus reaches a control marked
// `data-preload="<name>"` (always, since the person is about to open it). A panel that cannot open for most people
// (Move space outside the desktop app, the Dev desk Map with Dev mode off) passes `idle`, and the idle warm-up skips
// it while that says no; hover and focus on its opener still fetch it.
import { createElement, lazy, useState, type ComponentProps, type ComponentType } from 'react';

// eslint-disable-next-line @typescript-eslint/no-explicit-any -- the same bound React.lazy uses
type AnyComponent = ComponentType<any>;
export type Preloadable<T extends AnyComponent> = T & { preload: () => Promise<unknown> };

export interface PreloadOptions {
  /** Asked when the idle warm-up reaches this panel: false skips it there (default: warm it). */
  idle?: () => boolean;
}

const panels = new Map<string, { warm: () => Promise<unknown>; idle?: () => boolean }>();

/** React.lazy, plus `.preload()`; `name` lets a `data-preload` control warm it up. */
export function lazyPreload<T extends AnyComponent>(
  name: string,
  load: () => Promise<{ default: T }>,
  opts: PreloadOptions = {},
): Preloadable<T> {
  let loaded: T | null = null;
  let pending: Promise<{ default: T }> | null = null;
  const preload = () =>
    (pending ??= load().then(
      (m) => ((loaded = m.default), m),
      (e) => {
        pending = null; // a failed fetch can be tried again by the next warm-up or by opening it
        throw e;
      },
    ));
  const Lazy = lazy(preload);
  function Panel(props: ComponentProps<T>) {
    // Pinned on mount: swapping Lazy for the loaded component later would remount the panel and lose its state.
    const [C] = useState<AnyComponent>(() => loaded ?? Lazy);
    return createElement(C, props);
  }
  Panel.displayName = `Preloadable(${name})`;
  const quiet = () => preload().catch(() => undefined);
  panels.set(name, { warm: quiet, idle: opts.idle });
  return Object.assign(Panel, { preload: quiet }) as unknown as Preloadable<T>;
}

/** The named panel's chunk, fetched now (pointer or focus is on its opener). */
export function preloadPanel(name: string): void {
  void panels.get(name)?.warm();
}

const saveData = (): boolean =>
  typeof navigator !== 'undefined' && !!(navigator as Navigator & { connection?: { saveData?: boolean } }).connection?.saveData;

let idleStarted = false;

/** fn when the browser is next idle, at the latest after 1.5 s (setTimeout where requestIdleCallback is missing). */
function afterIdle(fn: () => void): () => void {
  const w = window as Window & { requestIdleCallback?: (cb: () => void, o?: { timeout: number }) => number; cancelIdleCallback?: (id: number) => void };
  if (w.requestIdleCallback) {
    const id = w.requestIdleCallback(fn, { timeout: 1500 });
    return () => w.cancelIdleCallback?.(id);
  }
  const t = setTimeout(fn, 500);
  return () => clearTimeout(t);
}
const FIRST = ['settings', 'search', 'newBot'];

/** Once per page: after first paint, when the browser is idle, fetch every registered panel's chunk one after another
 *  (a panel whose `idle()` says no when its turn comes is left for its opener). */
export function preloadPanelsWhenIdle(): () => void {
  if (idleStarted || saveData()) return () => undefined;
  return afterIdle(() => {
    idleStarted = true;
    // The panels opened most go first, so a quick click after load is the likeliest to find its chunk ready.
    const order = [...FIRST.filter((n) => panels.has(n)), ...[...panels.keys()].filter((n) => !FIRST.includes(n))];
    const step = (name: string) => () => {
      const p = panels.get(name);
      return p && (p.idle?.() ?? true) ? p.warm() : undefined;
    };
    void order.reduce<Promise<unknown>>((prev, name) => prev.then(step(name)), Promise.resolve());
  });
}

// No `instanceof Element`: a test page may have no global Element (see escape.ts), and this listener sees every event.
const onWarm = (e: Event): void => {
  const t = e.target as Element | null;
  const el = typeof t?.closest === 'function' ? t.closest<HTMLElement>('[data-preload]') : null;
  if (el?.dataset.preload) for (const name of el.dataset.preload.split(' ')) preloadPanel(name);
};

if (typeof document !== 'undefined') {
  document.addEventListener('pointerover', onWarm, { passive: true });
  document.addEventListener('focusin', onWarm);
}
