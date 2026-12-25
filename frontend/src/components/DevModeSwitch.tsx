// What the rest of the app reads about Dev mode: whether it's on (useDevModeOn, useDevMode), the notes shown
// after it flips, the </> badge on a space and the hard hat on a bot. It is turned on and off in
// Settings › This space (DevModeSettings); the header switch that lived here went with 0.9.8.

import React, { useEffect, useState, useSyncExternalStore } from 'react';
import { X } from 'lucide-react';
import { DevModeState, approvalsWord, devStore } from '../devMode';

/** Whether Dev mode is on in a space (the open one when no id is given), live. */
export function useDevModeOn(space?: string | null): boolean {
  return useSyncExternalStore(
    devStore.subscribe,
    () => devStore.isOn(space === undefined ? devStore.current() : space),
    () => false,
  );
}

export function useDevMode(space: string | null | undefined): DevModeState | null {
  return useSyncExternalStore(devStore.subscribe, () => devStore.get(space), () => null);
}

/**
 * The flip note under the space header (style v2 §10). On reads `HEAD → dev` + "Dev mode is on for
 * {space}." (the autodetect build shows the on toast instead). Off (flow copy §7) reads `HEAD → main`
 * + the 0.7.0 text, with Turn back on (F8), one press. role=status, 10 s or until dismissed; the
 * timer pauses while the pointer is over it or focus is inside it.
 */
export const DevFlipNote: React.FC<{ on: boolean; space?: string; approvals?: string; onDismiss: () => void; ms?: number; onTurnBackOn?: () => Promise<unknown> }> = ({
  on,
  space,
  approvals,
  onDismiss,
  ms = 10_000,
  onTurnBackOn,
}) => {
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [held, setHeld] = useState(false);
  useEffect(() => {
    if (busy || error || held) return undefined;
    const t = setTimeout(onDismiss, ms);
    return () => clearTimeout(t);
  }, [onDismiss, ms, busy, error, held]);
  const back = () => {
    if (!onTurnBackOn || busy) return;
    setBusy(true);
    setError(null);
    onTurnBackOn().then(onDismiss, (e: unknown) => {
      setBusy(false);
      setError(e instanceof Error ? e.message : 'Dev mode couldn’t be turned back on.');
    });
  };
  return (
    <div
      role="status"
      data-dev-flip-note={on ? 'on' : 'off'}
      {...(on ? {} : { 'data-dev-off-note': '' })}
      onPointerEnter={() => setHeld(true)}
      onPointerLeave={() => setHeld(false)}
      onFocus={() => setHeld(true)}
      onBlur={(e) => {
        if (!e.currentTarget.contains(e.relatedTarget as Node | null)) setHeld(false);
      }}
      className="kw-dv-note mt-1.5 flex items-start gap-2 rounded-xl border border-ink/14 bg-surface-overlay px-2.5 py-2 text-meta text-zinc-200 shadow-raised"
    >
      <div className="min-w-0 flex-1 leading-snug">
        <p>
          <span className="font-mono font-semibold text-sky-300 whitespace-nowrap">{on ? 'HEAD → dev' : 'HEAD → main'}</span>
          {on && <span className="dv-caret" aria-hidden="true" />}{' '}
          {on ? (
            `Dev mode is on for ${space ?? 'this space'}.`
          ) : (
            <>
              <strong className="font-semibold text-zinc-100">Dev mode is off.</strong> Reviews, the ship gate and the production floor stopped. Approvals stay on {approvalsWord(approvals)}. What
              landed keeps its history.
            </>
          )}
        </p>
        {!on && onTurnBackOn && (
          <button
            type="button"
            onClick={back}
            aria-disabled={busy || undefined}
            data-dev-turn-back-on
            className="mt-1.5 inline-flex items-center min-h-[44px] sm:min-h-[28px] -ml-1 px-2 rounded-lg text-meta font-semibold text-sky-300 hover:bg-sky-500/10 aria-disabled:opacity-60 focus-visible:outline focus-visible:outline-2 focus-visible:outline-sky-400"
          >
            {busy ? 'Turning on…' : 'Turn back on'}
          </button>
        )}
        {error && <p className="mt-1 text-bad">{error}</p>}
      </div>
      <button type="button" onClick={onDismiss} aria-label="Dismiss" className="-m-1 p-1 shrink-0 rounded text-zinc-400 hover:text-zinc-100 focus-visible:outline focus-visible:outline-2 focus-visible:outline-sky-400">
        <X size={13} aria-hidden="true" />
      </button>
    </div>
  );
};

/** The turned-off note (kept for callers): the flip note's off side. */
export const DevOffNote: React.FC<{ approvals?: string; onDismiss: () => void; ms?: number; onTurnBackOn?: () => Promise<unknown> }> = (p) => <DevFlipNote on={false} {...p} />;

/** The </> badge with its caret on a space tile; `behind` is the surface it sits on. */
export const DevBadge: React.FC<{ behind?: string }> = ({ behind }) => (
  <span className="kw-dev-badge" aria-hidden="true" data-dev-badge style={behind ? ({ ['--kw-dev-behind' as string]: behind } as React.CSSProperties) : undefined}>
    &lt;/&gt;
    <span className="kw-dev-caret" />
  </span>
);

/** The hard hat: 10×8 pixels, zinc-100 with a 2 px sky-400 ridge. */
const HAT: Array<[number, number, number, string]> = [
  [3, 0, 4, 'rgb(var(--kw-zinc-100))'],
  [2, 1, 6, 'rgb(var(--kw-zinc-100))'],
  [1, 2, 8, 'rgb(var(--kw-zinc-100))'],
  [1, 3, 8, 'rgb(var(--kw-zinc-100))'],
  [1, 4, 8, 'rgb(var(--kw-zinc-100))'],
  [0, 5, 10, 'rgb(var(--kw-zinc-100))'],
  [0, 6, 10, 'rgb(var(--kw-zinc-100))'],
  [4, 0, 2, 'rgb(var(--kw-accent-rgb))'],
  [4, 1, 2, 'rgb(var(--kw-accent-rgb))'],
  [4, 2, 2, 'rgb(var(--kw-accent-rgb))'],
  [4, 3, 2, 'rgb(var(--kw-accent-rgb))'],
  [4, 4, 2, 'rgb(var(--kw-accent-rgb))'],
];

export const HardHat: React.FC = () => (
  <span className="kw-dev-hat" title="Working under Dev mode rules" data-dev-hat>
    <svg width="10" height="8" viewBox="0 0 10 8" aria-hidden="true" style={{ shapeRendering: 'crispEdges' }}>
      {HAT.map(([x, y, w, fill], i) => (
        <rect key={i} x={x} y={y} width={w} height={1} style={{ fill }} />
      ))}
    </svg>
    <span className="sr-only">Working under Dev mode rules</span>
  </span>
);
